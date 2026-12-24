import { writable, get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';

export type SmartRuleField =
    | 'title'
    | 'artist'
    | 'album'
    | 'genre'
    | 'year'
    | 'format'
    | 'lossless'
    | 'duration'
    | 'bitrate'
    | 'liked'
    | 'source_type'
    | 'path';

export type SmartRuleOperator =
    | 'contains'
    | 'not_contains'
    | 'equals'
    | 'not_equals'
    | 'gt'
    | 'gte'
    | 'lt'
    | 'lte'
    | 'is_true'
    | 'is_false';

export interface SmartPlaylistRule {
    id: string;
    field: SmartRuleField;
    operator: SmartRuleOperator;
    value: string;
}

export type SmartSortBy = 'title' | 'artist' | 'album' | 'duration' | 'date_added' | 'year';

export interface SmartPlaylist {
    id: string;
    name: string;
    description?: string;
    icon?: string;
    matchMode: 'all' | 'any';
    rules: SmartPlaylistRule[];
    sortBy: SmartSortBy;
    sortDir: 'asc' | 'desc';
    limit?: number | null;
    builtin?: boolean;
    createdAt: number;
    updatedAt: number;
}

const STORAGE_KEY = 'audion_smart_playlists_v1';
const LOSSLESS_FORMATS = new Set(['flac', 'wav', 'alac', 'aiff', 'aif', 'dsf', 'dff', 'ape', 'wv', 'pcm']);

function makeId(prefix = 'sp'): string {
    return `${prefix}_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
}

export const BUILTIN_SMART_PLAYLISTS: SmartPlaylist[] = [
    {
        id: 'builtin-lossless',
        name: 'Hi-Res & Lossless',
        description: 'All FLAC, WAV, ALAC, and lossless tracks in your library',
        icon: 'sparkles',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'lossless', operator: 'is_true', value: '' }],
        sortBy: 'artist',
        sortDir: 'asc',
        limit: null,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-recent',
        name: 'Recently Added',
        description: 'The 50 newest tracks added to your library',
        icon: 'clock',
        matchMode: 'all',
        rules: [],
        sortBy: 'date_added',
        sortDir: 'desc',
        limit: 50,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-long-mixes',
        name: 'Long Tracks & Mixes',
        description: 'Tracks 10 minutes or longer (DJ sets, podcasts, live recordings)',
        icon: 'timer',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'duration', operator: 'gte', value: '600' }],
        sortBy: 'duration',
        sortDir: 'desc',
        limit: null,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-liked-lossless',
        name: 'Liked Lossless',
        description: 'Your favorite tracks available in lossless quality',
        icon: 'heart-filled',
        matchMode: 'all',
        rules: [
            { id: 'r1', field: 'liked', operator: 'is_true', value: '' },
            { id: 'r2', field: 'lossless', operator: 'is_true', value: '' },
        ],
        sortBy: 'title',
        sortDir: 'asc',
        limit: null,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-quick-hits',
        name: 'Quick Hits (< 3 min)',
        description: 'Short tracks under 3 minutes for quick sessions',
        icon: 'zap',
        matchMode: 'all',
        rules: [
            { id: 'r1', field: 'duration', operator: 'gt', value: '30' },
            { id: 'r2', field: 'duration', operator: 'lte', value: '180' },
        ],
        sortBy: 'title',
        sortDir: 'asc',
        limit: 100,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
];

const _trackYearCache = new WeakMap<Track, number | null>();

export function extractTrackYear(track: Track): number | null {
    if (_trackYearCache.has(track)) {
        return _trackYearCache.get(track) ?? null;
    }
    let result: number | null = null;
    if (track.metadata_json) {
        try {
            const meta = JSON.parse(track.metadata_json) as Record<string, unknown>;
            const raw = meta.year ?? meta.date ?? meta.YEAR ?? meta.DATE ?? meta.originaldate;
            if (typeof raw === 'number' && raw >= 1000 && raw <= 2999) {
                result = raw;
            } else if (typeof raw === 'string') {
                const match = raw.match(/\b(19\d{2}|20\d{2}|21\d{2})\b/);
                if (match) result = parseInt(match[1], 10);
            }
        } catch {
            // Ignore malformed metadata_json
        }
    }
    _trackYearCache.set(track, result);
    return result;
}

export function isTrackLossless(track: Track): boolean {
    const fmt = (track.format || '').trim().toLowerCase();
    if (fmt && LOSSLESS_FORMATS.has(fmt)) return true;
    const ext = (track.path || '').split('.').pop()?.toLowerCase() || '';
    return LOSSLESS_FORMATS.has(ext);
}

function matchRule(track: Track, rule: SmartPlaylistRule, likedIds: Set<number>): boolean {
    const val = (rule.value || '').trim().toLowerCase();

    switch (rule.field) {
        case 'lossless': {
            const lossless = isTrackLossless(track);
            return rule.operator === 'is_false' ? !lossless : lossless;
        }
        case 'liked': {
            const liked = likedIds.has(track.id);
            return rule.operator === 'is_false' ? !liked : liked;
        }
        case 'duration':
        case 'bitrate':
        case 'year': {
            const numTarget = Number(rule.value);
            if (!Number.isFinite(numTarget)) return true;
            const actual =
                rule.field === 'duration'
                    ? (track.duration ?? 0)
                    : rule.field === 'bitrate'
                      ? (track.bitrate ?? 0)
                      : (extractTrackYear(track) ?? 0);
            if (rule.field === 'year' && actual === 0) return false;
            switch (rule.operator) {
                case 'equals': return actual === numTarget;
                case 'not_equals': return actual !== numTarget;
                case 'gt': return actual > numTarget;
                case 'gte': return actual >= numTarget;
                case 'lt': return actual < numTarget;
                case 'lte': return actual <= numTarget;
                default: return actual >= numTarget;
            }
        }
        default: {
            const rawField =
                rule.field === 'title'
                    ? (track.title || '')
                    : rule.field === 'artist'
                      ? (track.artist || '')
                      : rule.field === 'album'
                        ? (track.album || '')
                        : rule.field === 'genre'
                          ? (track.genre || '')
                          : rule.field === 'format'
                            ? (track.format || track.path.split('.').pop() || '')
                            : rule.field === 'source_type'
                              ? (track.source_type || 'local')
                              : (track.path || '');
            const actual = rawField.toLowerCase();
            switch (rule.operator) {
                case 'contains': return val === '' ? true : actual.includes(val);
                case 'not_contains': return val === '' ? true : !actual.includes(val);
                case 'equals': return actual === val;
                case 'not_equals': return actual !== val;
                default: return actual.includes(val);
            }
        }
    }
}

export function evaluateSmartPlaylist(
    playlist: SmartPlaylist,
    allTracks: Track[],
    likedIds: Set<number>,
): Track[] {
    const filtered = allTracks.filter((track) => {
        if (!playlist.rules || playlist.rules.length === 0) return true;
        if (playlist.matchMode === 'any') {
            return playlist.rules.some((r) => matchRule(track, r, likedIds));
        }
        return playlist.rules.every((r) => matchRule(track, r, likedIds));
    });

    const dir = playlist.sortDir === 'desc' ? -1 : 1;
    const sorted = [...filtered].sort((a, b) => {
        switch (playlist.sortBy) {
            case 'artist':
                return (a.artist || '').localeCompare(b.artist || '') * dir;
            case 'album':
                return (a.album || '').localeCompare(b.album || '') * dir;
            case 'duration':
                return ((a.duration ?? 0) - (b.duration ?? 0)) * dir;
            case 'date_added':
                return (a.date_added || '').localeCompare(b.date_added || '') * dir;
            case 'year':
                return ((extractTrackYear(a) ?? 0) - (extractTrackYear(b) ?? 0)) * dir;
            case 'title':
            default:
                return (a.title || '').localeCompare(b.title || '') * dir;
        }
    });

    if (playlist.limit && playlist.limit > 0) {
        return sorted.slice(0, playlist.limit);
    }
    return sorted;
}

/** Allocation-free track count for Smart Playlist shelves (skips array copy & sorting). */
export function countSmartPlaylist(
    playlist: SmartPlaylist,
    allTracks: Track[],
    likedIds: Set<number>,
): number {
    const limit = playlist.limit && playlist.limit > 0 ? playlist.limit : Infinity;
    const rules = playlist.rules;
    if (!rules || rules.length === 0) {
        return Math.min(allTracks.length, limit);
    }
    let count = 0;
    const anyMode = playlist.matchMode === 'any';
    for (let i = 0; i < allTracks.length; i++) {
        const track = allTracks[i];
        const matched = anyMode
            ? rules.some((r) => matchRule(track, r, likedIds))
            : rules.every((r) => matchRule(track, r, likedIds));
        if (matched) {
            count++;
            if (count >= limit) return limit;
        }
    }
    return count;
}

function loadCustomPlaylists(): SmartPlaylist[] {
    if (typeof window === 'undefined') return [];
    try {
        const raw = localStorage.getItem(STORAGE_KEY);
        if (!raw) return [];
        const parsed = JSON.parse(raw);
        if (!Array.isArray(parsed)) return [];
        return parsed.filter((p) => p && typeof p.id === 'string' && typeof p.name === 'string');
    } catch {
        return [];
    }
}

function persistCustomPlaylists(list: SmartPlaylist[]): void {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(list));
    } catch (err) {
        console.warn('[SmartPlaylists] Failed to persist:', err);
    }
}

function createSmartPlaylistsStore() {
    const initial = [...BUILTIN_SMART_PLAYLISTS, ...loadCustomPlaylists()];
    const { subscribe, set, update } = writable<SmartPlaylist[]>(initial);

    function saveAll(next: SmartPlaylist[]) {
        const customOnly = next.filter((p) => !p.builtin);
        persistCustomPlaylists(customOnly);
        set([...BUILTIN_SMART_PLAYLISTS, ...customOnly]);
    }

    return {
        subscribe,
        create(input: Omit<SmartPlaylist, 'id' | 'createdAt' | 'updatedAt' | 'builtin'>): SmartPlaylist {
            const now = Date.now();
            const created: SmartPlaylist = {
                ...input,
                id: makeId('sp'),
                builtin: false,
                createdAt: now,
                updatedAt: now,
            };
            const current = get({ subscribe });
            saveAll([...current, created]);
            return created;
        },
        update(id: string, patch: Partial<Omit<SmartPlaylist, 'id' | 'builtin' | 'createdAt'>>): void {
            const current = get({ subscribe });
            const next = current.map((p) =>
                p.id === id && !p.builtin ? { ...p, ...patch, updatedAt: Date.now() } : p,
            );
            saveAll(next);
        },
        remove(id: string): void {
            const current = get({ subscribe });
            saveAll(current.filter((p) => p.id !== id || p.builtin));
        },
        getById(id: string): SmartPlaylist | undefined {
            return get({ subscribe }).find((p) => p.id === id);
        },
        exportCustom(): SmartPlaylist[] {
            return get({ subscribe }).filter((p) => !p.builtin);
        },
        importCustom(items: SmartPlaylist[], replace = false): number {
            if (!Array.isArray(items)) return 0;
            const valid = items
                .filter((p) => p && typeof p.name === 'string' && Array.isArray(p.rules))
                .map((p) => ({
                    ...p,
                    id: p.id && !p.id.startsWith('builtin-') ? p.id : makeId('sp'),
                    builtin: false,
                    updatedAt: Date.now(),
                }));
            const existing = replace ? [] : get({ subscribe }).filter((p) => !p.builtin);
            const map = new Map<string, SmartPlaylist>();
            for (const p of existing) map.set(p.id, p);
            for (const p of valid) map.set(p.id, p);
            saveAll([...BUILTIN_SMART_PLAYLISTS, ...Array.from(map.values())]);
            return valid.length;
        },
    };
}

export const smartPlaylists = createSmartPlaylistsStore();

export const SMART_RULE_FIELDS: { id: SmartRuleField; label: string; kind: 'text' | 'number' | 'boolean' }[] = [
    { id: 'genre', label: 'Genre', kind: 'text' },
    { id: 'artist', label: 'Artist', kind: 'text' },
    { id: 'album', label: 'Album', kind: 'text' },
    { id: 'title', label: 'Title', kind: 'text' },
    { id: 'year', label: 'Year', kind: 'number' },
    { id: 'format', label: 'Audio Format (flac, mp3...)', kind: 'text' },
    { id: 'lossless', label: 'Lossless Audio', kind: 'boolean' },
    { id: 'liked', label: 'Liked Song', kind: 'boolean' },
    { id: 'duration', label: 'Duration (seconds)', kind: 'number' },
    { id: 'bitrate', label: 'Bitrate (kbps)', kind: 'number' },
    { id: 'source_type', label: 'Source (local, subsonic...)', kind: 'text' },
    { id: 'path', label: 'Folder / File Path', kind: 'text' },
];
