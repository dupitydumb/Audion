import { writable, get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import { getTrackGenre, getTrackYear } from '$lib/utils/metadata';
import { shuffleArray } from '$lib/utils/folderTree';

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
    | 'offline_ready'
    | 'is_local'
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

export type SmartSortBy =
    | 'title'
    | 'artist'
    | 'album'
    | 'duration'
    | 'date_added'
    | 'year'
    | 'bitrate'
    | 'source_type'
    | 'random';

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
    {
        id: 'builtin-offline-ready',
        name: 'Offline-Ready',
        description: 'All local files and downloaded tracks playable without internet',
        icon: 'download',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'offline_ready', operator: 'is_true', value: '' }],
        sortBy: 'artist',
        sortDir: 'asc',
        limit: null,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-local-only',
        name: 'Local Library Only',
        description: 'Tracks stored directly in your local music folders',
        icon: 'folder',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'is_local', operator: 'is_true', value: '' }],
        sortBy: 'artist',
        sortDir: 'asc',
        limit: null,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-streaming-cloud',
        name: 'Streaming & Cloud',
        description: 'Tracks from Subsonic and streaming plugins',
        icon: 'globe',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'is_local', operator: 'is_false', value: '' }],
        sortBy: 'date_added',
        sortDir: 'desc',
        limit: null,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
];

const _trackYearCache = new WeakMap<Track, number | null>();

const URI_SCHEME_RE = /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//;

export function extractTrackYear(track: Track): number | null {
    if (_trackYearCache.has(track)) {
        return _trackYearCache.get(track) ?? null;
    }
    let result: number | null = null;
    const yearStr = getTrackYear(track);
    if (yearStr) {
        const match = yearStr.match(/\b(19\d{2}|20\d{2}|21\d{2})\b/);
        if (match) result = parseInt(match[1], 10);
    }
    if (result === null && track.metadata_json) {
        try {
            const meta = JSON.parse(track.metadata_json) as Record<string, unknown>;
            const raw =
                meta.Year ??
                meta.RecordingDate ??
                meta.OriginalDate ??
                meta.year ??
                meta.date ??
                meta.YEAR ??
                meta.DATE ??
                meta.originaldate;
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

export function getTrackFormatNormalized(track: Track): string {
    const explicit = (track.format || '').trim().toLowerCase();
    if (explicit) return explicit;
    const rawPath = (track.local_src || track.path || '').trim();
    if (rawPath && !URI_SCHEME_RE.test(rawPath)) {
        const clean = rawPath.split(/[?#]/)[0];
        const base = clean.split(/[\\/]/).pop() || '';
        const dotIdx = base.lastIndexOf('.');
        if (dotIdx > 0 && dotIdx < base.length - 1) {
            return base.slice(dotIdx + 1).toLowerCase();
        }
    }
    if (track.source_type && track.source_type !== 'local') {
        return 'stream';
    }
    return '';
}

export function isTrackLossless(track: Track): boolean {
    const fmt = getTrackFormatNormalized(track);
    return Boolean(fmt && LOSSLESS_FORMATS.has(fmt));
}

export function isTrackLocal(track: Track): boolean {
    if (track.source_type && track.source_type !== 'local') return false;
    const p = (track.path || '').trim();
    return Boolean(p) && !URI_SCHEME_RE.test(p);
}

export function isTrackOfflineReady(track: Track): boolean {
    if (isTrackLocal(track)) return true;
    return Boolean(track.local_src && track.local_src.trim().length > 0);
}

type CompiledRule = (track: Track) => boolean;

function compileRule(rule: SmartPlaylistRule, likedIds: Set<number>): CompiledRule {
    const val = (rule.value || '').trim().toLowerCase();

    switch (rule.field) {
        case 'lossless': {
            const wantFalse = rule.operator === 'is_false';
            return (track) => (wantFalse ? !isTrackLossless(track) : isTrackLossless(track));
        }
        case 'liked': {
            const wantFalse = rule.operator === 'is_false';
            return (track) => {
                const liked = likedIds.has(track.id);
                return wantFalse ? !liked : liked;
            };
        }
        case 'offline_ready': {
            const wantFalse = rule.operator === 'is_false';
            return (track) => (wantFalse ? !isTrackOfflineReady(track) : isTrackOfflineReady(track));
        }
        case 'is_local': {
            const wantFalse = rule.operator === 'is_false';
            return (track) => (wantFalse ? !isTrackLocal(track) : isTrackLocal(track));
        }
        case 'duration':
        case 'bitrate':
        case 'year': {
            const numTarget = Number(rule.value);
            if (!Number.isFinite(numTarget)) return () => true;
            const field = rule.field;
            const op = rule.operator;
            return (track) => {
                const actual =
                    field === 'duration'
                        ? (track.duration ?? 0)
                        : field === 'bitrate'
                          ? (track.bitrate ?? 0)
                          : (extractTrackYear(track) ?? 0);
                // Unknown/missing numeric metadata (0 or null, common on remote streams) must not match numeric bounds
                if (actual <= 0) return false;
                switch (op) {
                    case 'equals': return actual === numTarget;
                    case 'not_equals': return actual !== numTarget;
                    case 'gt': return actual > numTarget;
                    case 'gte': return actual >= numTarget;
                    case 'lt': return actual < numTarget;
                    case 'lte': return actual <= numTarget;
                    default: return actual >= numTarget;
                }
            };
        }
        default: {
            const field = rule.field;
            const op = rule.operator;
            return (track) => {
                const rawField =
                    field === 'title'
                        ? (track.title || '')
                        : field === 'artist'
                          ? (track.artist || '')
                          : field === 'album'
                            ? (track.album || '')
                            : field === 'genre'
                              ? (getTrackGenre(track) || '')
                              : field === 'format'
                                ? getTrackFormatNormalized(track)
                                : field === 'source_type'
                                  ? (track.source_type || 'local')
                                  : (track.local_src || track.path || '');
                const actual = rawField.toLowerCase();
                switch (op) {
                    case 'contains': return val === '' ? true : actual.includes(val);
                    case 'not_contains': return val === '' ? true : !actual.includes(val);
                    case 'equals': return actual === val;
                    case 'not_equals': return actual !== val;
                    default: return actual.includes(val);
                }
            };
        }
    }
}

function compilePlaylistMatcher(playlist: SmartPlaylist, likedIds: Set<number>): CompiledRule {
    if (!playlist.rules || playlist.rules.length === 0) return () => true;
    const compiled = playlist.rules.map((r) => compileRule(r, likedIds));
    if (playlist.matchMode === 'any') {
        return (track) => compiled.some((fn) => fn(track));
    }
    return (track) => compiled.every((fn) => fn(track));
}

export function evaluateSmartPlaylist(
    playlist: SmartPlaylist,
    allTracks: Track[],
    likedIds: Set<number>,
): Track[] {
    const matcher = compilePlaylistMatcher(playlist, likedIds);
    const filtered = allTracks.filter(matcher);

    let ordered: Track[];
    if (playlist.sortBy === 'random') {
        ordered = shuffleArray(filtered);
    } else {
        const dir = playlist.sortDir === 'desc' ? -1 : 1;
        ordered = [...filtered].sort((a, b) => {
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
                case 'bitrate':
                    return ((a.bitrate ?? 0) - (b.bitrate ?? 0)) * dir;
                case 'source_type':
                    return (a.source_type || 'local').localeCompare(b.source_type || 'local') * dir;
                case 'title':
                default:
                    return (a.title || '').localeCompare(b.title || '') * dir;
            }
        });
    }

    if (playlist.limit && playlist.limit > 0) {
        return ordered.slice(0, playlist.limit);
    }
    return ordered;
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
    const matcher = compilePlaylistMatcher(playlist, likedIds);
    let count = 0;
    for (let i = 0; i < allTracks.length; i++) {
        if (matcher(allTracks[i])) {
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
            const validFields = new Set<string>(SMART_RULE_FIELDS.map((f) => f.id));
            const validOps = new Set<string>([
                'contains', 'not_contains', 'equals', 'not_equals',
                'gt', 'gte', 'lt', 'lte', 'is_true', 'is_false',
            ]);
            const validSorts = new Set<string>(['title', 'artist', 'album', 'duration', 'date_added', 'year', 'bitrate', 'source_type', 'random']);
            const valid = items
                .filter((p) => p && typeof p.name === 'string' && p.name.trim().length > 0 && Array.isArray(p.rules))
                .map((p) => {
                    const sanitizedRules: SmartPlaylistRule[] = p.rules
                        .filter(
                            (r) =>
                                r &&
                                typeof r.field === 'string' &&
                                validFields.has(r.field) &&
                                typeof r.operator === 'string' &&
                                validOps.has(r.operator),
                        )
                        .map((r, idx) => ({
                            id: typeof r.id === 'string' && r.id ? r.id : makeId(`r${idx}`),
                            field: r.field,
                            operator: r.operator,
                            value: typeof r.value === 'string' ? r.value : String(r.value ?? ''),
                        }));
                    const parsedLimit =
                        typeof p.limit === 'number' && Number.isFinite(p.limit) && p.limit > 0
                            ? Math.floor(p.limit)
                            : null;
                    return {
                        id: typeof p.id === 'string' && p.id && !p.id.startsWith('builtin-') ? p.id : makeId('sp'),
                        name: p.name.trim(),
                        description: typeof p.description === 'string' ? p.description : undefined,
                        icon: typeof p.icon === 'string' ? p.icon : 'sparkles',
                        matchMode: p.matchMode === 'any' ? ('any' as const) : ('all' as const),
                        rules: sanitizedRules,
                        sortBy: validSorts.has(p.sortBy) ? p.sortBy : ('title' as const),
                        sortDir: p.sortDir === 'desc' ? ('desc' as const) : ('asc' as const),
                        limit: parsedLimit,
                        builtin: false,
                        createdAt: typeof p.createdAt === 'number' ? p.createdAt : Date.now(),
                        updatedAt: Date.now(),
                    };
                });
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
    { id: 'offline_ready', label: 'Offline-Ready (Local or Downloaded)', kind: 'boolean' },
    { id: 'is_local', label: 'Local File Only', kind: 'boolean' },
    { id: 'path', label: 'Folder / File Path', kind: 'text' },
];
