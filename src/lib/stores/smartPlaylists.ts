import { writable, get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import { getTrackGenre, getTrackYear } from '$lib/utils/metadata';
import { compareTracks } from '$lib/utils/sort';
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
    | 'path'
    // Date
    | 'date_added'
    // Track / metadata_json tags
    | 'has_cover'
    | 'track_number'
    | 'disc_number'
    | 'bpm'
    | 'composer'
    | 'key'
    | 'mood'
    | 'comment'
    | 'rating'
    // Backend signal fields
    | 'play_count'
    | 'avg_completion'
    | 'last_played_secs_ago'
    | 'liked_at'
    | 'file_size'
    | 'mtime'
    | 'has_replay_gain'
    | 'replay_gain_track_db'
    | 'has_mbid'
    | 'is_cue_track'
    | 'cache_pinned'
    // Acoustic analysis fields (bliss-audio)
    | 'has_audio_analysis'
    | 'analyzed_bpm'
    | 'acoustic_energy'
    | 'acoustic_brightness'
    | 'acoustic_noisiness'
    | 'acoustic_valence'
    // Cross-playlist
    | 'in_playlist'
    | 'not_in_playlist';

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
    | 'is_false'
    | 'starts_with'
    | 'ends_with'
    | 'is_empty'
    | 'is_not_empty'
    | 'between'
    | 'within_days'
    | 'older_than_days'
    | 'before'
    | 'after'
    | 'matches_regex';

export type SmartMatchMode = 'all' | 'any' | 'none';
export type SmartLimitUnit = 'tracks' | 'minutes' | 'mb';
export type SmartShuffleMode = 'uniform' | 'favor_unplayed' | 'favor_liked' | 'favor_recent';

export interface SmartPlaylistRule {
    id: string;
    field: SmartRuleField;
    operator: SmartRuleOperator;
    value: string;
    value2?: string;
}

export interface SmartPlaylistRuleGroup {
    id: string;
    match: SmartMatchMode;
    rules: SmartRuleNode[];
}

export type SmartRuleNode = SmartPlaylistRule | SmartPlaylistRuleGroup;

export function isRuleGroup(node: SmartRuleNode): node is SmartPlaylistRuleGroup {
    return typeof node === 'object' && node !== null && 'rules' in node && Array.isArray((node as SmartPlaylistRuleGroup).rules);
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
    | 'play_count'
    | 'last_played_secs_ago'
    | 'analyzed_bpm'
    | 'acoustic_energy'
    | 'sonic_similarity'
    | 'random';

export interface SmartPlaylist {
    id: string;
    name: string;
    description?: string;
    icon?: string;
    /** Legacy v1 match mode (kept in sync for backwards compatibility). */
    matchMode: 'all' | 'any';
    /** Optional v2 match mode supporting 'none'. */
    match?: SmartMatchMode;
    /** Legacy v1 flat rules (kept in sync for backwards compatibility). */
    rules: SmartPlaylistRule[];
    /** Optional v2 nested rule group tree. */
    group?: SmartPlaylistRuleGroup;
    sortBy: SmartSortBy;
    sortDir: 'asc' | 'desc';
    limit?: number | null;
    limitUnit?: SmartLimitUnit;
    shuffleMode?: SmartShuffleMode;
    shuffleSeed?: number;
    /** Optional seed track ID used when sortBy === 'sonic_similarity'. */
    sonicSeedTrackId?: number | null;
    builtin?: boolean;
    createdAt: number;
    updatedAt: number;
}

/** Matches Rust `src-tauri/src/commands/smart_playlists.rs` `SmartPlaylistSignal` (snake_case). */
export interface SmartPlaylistSignal {
    track_id: number;
    play_count: number;
    avg_completion: number | null;
    last_played_secs_ago: number | null;
    liked_at: number | null;
    file_size: number | null;
    mtime: number | null;
    replay_gain_track_db: number | null;
    has_mbid: boolean;
    is_cue_track: boolean;
    cache_pinned: boolean;
    has_audio_analysis?: boolean;
    analyzed_bpm?: number | null;
    acoustic_energy?: number | null;
    acoustic_brightness?: number | null;
    acoustic_noisiness?: number | null;
    acoustic_valence?: number | null;
}

export interface SmartEvaluateOptions {
    signals?: Record<number, SmartPlaylistSignal>;
    sonicSimilarityScores?: Record<number, number>;
    playlistTrackSets?: Record<number, Set<number>>;
    nowMs?: number;
}

const STORAGE_KEY = 'audion_smart_playlists_v1';
const HIDDEN_PRESETS_KEY = 'audion_hidden_smart_presets_v1';
const MAX_REGEX_LENGTH = 128;
const DAY_MS = 86_400_000;
const DAY_SECS = 86_400;
const LOSSLESS_FORMATS = new Set(['flac', 'wav', 'alac', 'aiff', 'aif', 'dsf', 'dff', 'ape', 'wv', 'pcm']);

const SIGNAL_FIELDS = new Set<SmartRuleField>([
    'play_count',
    'avg_completion',
    'last_played_secs_ago',
    'liked_at',
    'file_size',
    'mtime',
    'has_replay_gain',
    'replay_gain_track_db',
    'has_mbid',
    'is_cue_track',
    'cache_pinned',
    'has_audio_analysis',
    'analyzed_bpm',
    'acoustic_energy',
    'acoustic_brightness',
    'acoustic_noisiness',
    'acoustic_valence',
    'bpm',
]);

const VALID_OPS = new Set<string>([
    'contains',
    'not_contains',
    'equals',
    'not_equals',
    'gt',
    'gte',
    'lt',
    'lte',
    'is_true',
    'is_false',
    'starts_with',
    'ends_with',
    'is_empty',
    'is_not_empty',
    'between',
    'within_days',
    'older_than_days',
    'before',
    'after',
    'matches_regex',
]);

const VALID_SORTS = new Set<string>([
    'title',
    'artist',
    'album',
    'duration',
    'date_added',
    'year',
    'bitrate',
    'source_type',
    'play_count',
    'last_played_secs_ago',
    'analyzed_bpm',
    'acoustic_energy',
    'sonic_similarity',
    'random',
]);

const VALID_LIMIT_UNITS = new Set<string>(['tracks', 'minutes', 'mb']);
const VALID_SHUFFLE_MODES = new Set<string>(['uniform', 'favor_unplayed', 'favor_liked', 'favor_recent']);
const VALID_MATCH_MODES = new Set<string>(['all', 'any', 'none']);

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
    {
        id: 'builtin-never-played',
        name: 'Never Played',
        description: 'Tracks in your library with zero plays yet',
        icon: 'sparkles',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'play_count', operator: 'equals', value: '0' }],
        sortBy: 'date_added',
        sortDir: 'desc',
        limit: null,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-most-played',
        name: 'Most Played',
        description: 'Your top 50 most played tracks of all time',
        icon: 'flame',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'play_count', operator: 'gte', value: '1' }],
        sortBy: 'play_count',
        sortDir: 'desc',
        limit: 50,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-rediscover',
        name: 'Rediscover (90+ days)',
        description: 'Songs you have not played in over 90 days',
        icon: 'history',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'last_played_secs_ago', operator: 'older_than_days', value: '90' }],
        sortBy: 'random',
        sortDir: 'asc',
        limit: 50,
        shuffleMode: 'favor_liked',
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-liked-this-month',
        name: 'Liked This Month',
        description: 'Tracks you liked in the last 30 days',
        icon: 'heart-filled',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'liked_at', operator: 'within_days', value: '30' }],
        sortBy: 'date_added',
        sortDir: 'desc',
        limit: null,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-missing-cover',
        name: 'Missing Cover Art',
        description: 'Tracks without embedded or cached cover artwork',
        icon: 'image',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'has_cover', operator: 'is_false', value: '' }],
        sortBy: 'artist',
        sortDir: 'asc',
        limit: null,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-missing-genre',
        name: 'Missing Genre',
        description: 'Tracks that do not have a genre tag yet',
        icon: 'tag',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'genre', operator: 'is_empty', value: '' }],
        sortBy: 'artist',
        sortDir: 'asc',
        limit: null,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-90s-classics',
        name: '90s Classics',
        description: 'Tracks released between 1990 and 1999',
        icon: 'disc',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'year', operator: 'between', value: '1990', value2: '1999' }],
        sortBy: 'artist',
        sortDir: 'asc',
        limit: null,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-commute-45',
        name: '45-Min Commute',
        description: 'Offline-ready shuffle capped at 45 minutes',
        icon: 'headphones',
        matchMode: 'all',
        rules: [{ id: 'r1', field: 'offline_ready', operator: 'is_true', value: '' }],
        sortBy: 'random',
        sortDir: 'asc',
        limit: 45,
        limitUnit: 'minutes',
        shuffleMode: 'favor_liked',
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-high-energy-workout',
        name: 'High-Energy Mix',
        description: 'Fast, punchy local tracks detected by offline audio analysis',
        icon: 'zap',
        matchMode: 'all',
        rules: [
            { id: 'r1', field: 'acoustic_energy', operator: 'gte', value: '62' },
            { id: 'r2', field: 'analyzed_bpm', operator: 'gte', value: '115' },
        ],
        sortBy: 'acoustic_energy',
        sortDir: 'desc',
        limit: 40,
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
    {
        id: 'builtin-chill-mellow',
        name: 'Chill & Mellow',
        description: 'Warm, relaxed local tracks with lower energy and softer timbre',
        icon: 'moon',
        matchMode: 'all',
        rules: [
            { id: 'r1', field: 'has_audio_analysis', operator: 'is_true', value: '' },
            { id: 'r2', field: 'acoustic_energy', operator: 'lte', value: '50' },
            { id: 'r3', field: 'acoustic_brightness', operator: 'lte', value: '55' },
        ],
        sortBy: 'random',
        sortDir: 'asc',
        limit: 40,
        shuffleMode: 'favor_unplayed',
        builtin: true,
        createdAt: 0,
        updatedAt: 0,
    },
];

const _trackYearCache = new WeakMap<Track, number | null>();
const _trackMetaCache = new WeakMap<Track, Record<string, unknown> | null>();

const URI_SCHEME_RE = /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//;

function getParsedMetadata(track: Track): Record<string, unknown> | null {
    if (_trackMetaCache.has(track)) {
        return _trackMetaCache.get(track) ?? null;
    }
    let parsed: Record<string, unknown> | null = null;
    if (track.metadata_json) {
        try {
            const raw = JSON.parse(track.metadata_json);
            if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
                parsed = raw as Record<string, unknown>;
            }
        } catch {
            // Ignore malformed metadata_json
        }
    }
    _trackMetaCache.set(track, parsed);
    return parsed;
}

function getMetadataValue(track: Track, keys: string[]): unknown {
    const meta = getParsedMetadata(track);
    if (!meta) return undefined;
    for (const k of keys) {
        if (meta[k] !== undefined && meta[k] !== null) return meta[k];
    }
    const lowerSet = new Set(keys.map((k) => k.toLowerCase()));
    for (const [mk, mv] of Object.entries(meta)) {
        if (lowerSet.has(mk.toLowerCase()) && mv !== undefined && mv !== null) {
            return mv;
        }
    }
    return undefined;
}

function getMetadataString(track: Track, keys: string[]): string {
    const v = getMetadataValue(track, keys);
    if (v === undefined || v === null) return '';
    return String(v).trim();
}

function getMetadataNumber(track: Track, keys: string[]): number | null {
    const v = getMetadataValue(track, keys);
    if (v === undefined || v === null || v === '') return null;
    const n = typeof v === 'number' ? v : Number(String(v).trim());
    return Number.isFinite(n) ? n : null;
}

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
    if (result === null) {
        const raw = getMetadataValue(track, [
            'Year',
            'RecordingDate',
            'OriginalDate',
            'year',
            'date',
            'YEAR',
            'DATE',
            'originaldate',
        ]);
        if (typeof raw === 'number' && raw >= 1000 && raw <= 2999) {
            result = raw;
        } else if (typeof raw === 'string') {
            const match = raw.match(/\b(19\d{2}|20\d{2}|21\d{2})\b/);
            if (match) result = parseInt(match[1], 10);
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

export function hasTrackCover(track: Track): boolean {
    return Boolean(
        (track.track_cover_path && track.track_cover_path.trim().length > 0) ||
            (track.cover_url && track.cover_url.trim().length > 0) ||
            (track.track_cover && track.track_cover.trim().length > 0),
    );
}

function parseEpochMs(raw: string | number | null | undefined): number | null {
    if (raw === null || raw === undefined || raw === '') return null;
    if (typeof raw === 'number') {
        if (!Number.isFinite(raw) || raw <= 0) return null;
        // Treat values below 1e12 as Unix seconds and convert to ms.
        return raw < 1e12 ? raw * 1000 : raw;
    }
    const trimmed = String(raw).trim();
    if (!trimmed) return null;
    if (/^\d+(\.\d+)?$/.test(trimmed)) {
        const num = Number(trimmed);
        if (!Number.isFinite(num) || num <= 0) return null;
        return num < 1e12 ? num * 1000 : num;
    }
    const parsed = Date.parse(trimmed);
    return Number.isFinite(parsed) ? parsed : null;
}

function parseBetweenBounds(rule: SmartPlaylistRule): [string, string] | null {
    if (rule.value2 !== undefined && rule.value2 !== null && rule.value2 !== '') {
        return [String(rule.value).trim(), String(rule.value2).trim()];
    }
    const raw = String(rule.value ?? '').trim();
    const commaIdx = raw.indexOf(',');
    if (commaIdx === -1) return null;
    const minStr = raw.slice(0, commaIdx).trim();
    const maxStr = raw.slice(commaIdx + 1).trim();
    if (!minStr || !maxStr) return null;
    return [minStr, maxStr];
}

function compileSafeRegex(pattern: string): RegExp | null {
    if (!pattern || pattern.length > MAX_REGEX_LENGTH) return null;
    try {
        return new RegExp(pattern, 'i');
    } catch {
        return null;
    }
}

function getNumericComparison(actual: number, target: number, op: SmartRuleOperator): boolean {
    switch (op) {
        case 'equals': return actual === target;
        case 'not_equals': return actual !== target;
        case 'gt': return actual > target;
        case 'gte': return actual >= target;
        case 'lt': return actual < target;
        case 'lte': return actual <= target;
        default: return actual >= target;
    }
}

function matchTextValue(candidate: string, val: string, op: SmartRuleOperator, regex: RegExp | null): boolean {
    const actual = candidate.toLowerCase();
    switch (op) {
        case 'contains': return val === '' ? true : actual.includes(val);
        case 'not_contains': return val === '' ? true : !actual.includes(val);
        case 'equals': return actual === val;
        case 'not_equals': return actual !== val;
        case 'starts_with': return val === '' ? true : actual.startsWith(val);
        case 'ends_with': return val === '' ? true : actual.endsWith(val);
        case 'is_empty': return actual.trim().length === 0;
        case 'is_not_empty': return actual.trim().length > 0;
        case 'matches_regex': return regex ? regex.test(candidate) : false;
        default: return actual.includes(val);
    }
}

function matchArtistText(track: Track, val: string, op: SmartRuleOperator, regex: RegExp | null): boolean {
    const primary = track.artist || '';
    const extra = Array.isArray(track.artists) ? track.artists.filter((a) => typeof a === 'string' && a.trim().length > 0) : [];
    const candidates = extra.length > 0 ? [primary, ...extra] : [primary];

    if (op === 'not_contains' || op === 'not_equals') {
        return candidates.every((c) => matchTextValue(c, val, op, regex));
    }
    if (op === 'is_empty') {
        return candidates.every((c) => c.trim().length === 0);
    }
    if (op === 'is_not_empty') {
        return candidates.some((c) => c.trim().length > 0);
    }
    return candidates.some((c) => matchTextValue(c, val, op, regex));
}

function getTrackNumericField(
    track: Track,
    field: SmartRuleField,
    signals: Record<number, SmartPlaylistSignal>,
): number | null {
    const sig = signals[track.id];
    switch (field) {
        case 'duration': return track.duration ?? null;
        case 'bitrate': return track.bitrate ?? null;
        case 'year': return extractTrackYear(track);
        case 'track_number': return track.track_number ?? null;
        case 'disc_number': return track.disc_number ?? null;
        case 'bpm': return getMetadataNumber(track, ['bpm', 'TBPM', 'tempo']) ?? sig?.analyzed_bpm ?? null;
        case 'analyzed_bpm': return sig?.analyzed_bpm ?? null;
        case 'acoustic_energy': return sig?.acoustic_energy ?? null;
        case 'acoustic_brightness': return sig?.acoustic_brightness ?? null;
        case 'acoustic_noisiness': return sig?.acoustic_noisiness ?? null;
        case 'acoustic_valence': return sig?.acoustic_valence ?? null;
        case 'rating': return getMetadataNumber(track, ['rating', 'POPM', 'stars']);
        case 'play_count': return sig ? sig.play_count : 0;
        case 'avg_completion': return sig?.avg_completion ?? null;
        case 'last_played_secs_ago': return sig?.last_played_secs_ago ?? null;
        case 'file_size': return sig?.file_size ?? null;
        case 'replay_gain_track_db': return sig?.replay_gain_track_db ?? null;
        default: return null;
    }
}

function getTrackDateMs(
    track: Track,
    field: 'date_added' | 'liked_at' | 'mtime',
    signals: Record<number, SmartPlaylistSignal>,
): number | null {
    const sig = signals[track.id];
    switch (field) {
        case 'date_added': return parseEpochMs(track.date_added);
        case 'liked_at': return parseEpochMs(sig?.liked_at);
        case 'mtime': return parseEpochMs(sig?.mtime);
    }
}

function getTrackTextField(track: Track, field: SmartRuleField): string {
    switch (field) {
        case 'title': return track.title || '';
        case 'artist': return track.artist || '';
        case 'album': return track.album || '';
        case 'genre': return getTrackGenre(track) || '';
        case 'format': return getTrackFormatNormalized(track);
        case 'source_type': return track.source_type || 'local';
        case 'composer': return getMetadataString(track, ['composer', 'TCOM']);
        case 'key': return getMetadataString(track, ['key', 'initialkey', 'initial_key', 'TKEY']);
        case 'mood': return getMetadataString(track, ['mood', 'TMOO']);
        case 'comment': return getMetadataString(track, ['comment', 'COMM', 'description']);
        case 'path':
        default: return track.local_src || track.path || '';
    }
}

type CompiledRule = (track: Track) => boolean;

function compileRule(
    rule: SmartPlaylistRule,
    likedIds: Set<number>,
    signals: Record<number, SmartPlaylistSignal>,
    playlistTrackSets: Record<number, Set<number>>,
    nowMs: number,
): CompiledRule {
    const val = (rule.value || '').trim().toLowerCase();
    const op = rule.operator;

    switch (rule.field) {
        case 'lossless': {
            const wantFalse = op === 'is_false';
            return (track) => (wantFalse ? !isTrackLossless(track) : isTrackLossless(track));
        }
        case 'liked': {
            const wantFalse = op === 'is_false';
            return (track) => {
                const liked = likedIds.has(track.id);
                return wantFalse ? !liked : liked;
            };
        }
        case 'offline_ready': {
            const wantFalse = op === 'is_false';
            return (track) => (wantFalse ? !isTrackOfflineReady(track) : isTrackOfflineReady(track));
        }
        case 'is_local': {
            const wantFalse = op === 'is_false';
            return (track) => (wantFalse ? !isTrackLocal(track) : isTrackLocal(track));
        }
        case 'has_cover': {
            const wantFalse = op === 'is_false';
            return (track) => (wantFalse ? !hasTrackCover(track) : hasTrackCover(track));
        }
        case 'has_replay_gain': {
            const wantFalse = op === 'is_false';
            return (track) => {
                const hasRg = signals[track.id]?.replay_gain_track_db !== null && signals[track.id]?.replay_gain_track_db !== undefined;
                return wantFalse ? !hasRg : hasRg;
            };
        }
        case 'has_mbid': {
            const wantFalse = op === 'is_false';
            return (track) => {
                const has = Boolean(signals[track.id]?.has_mbid);
                return wantFalse ? !has : has;
            };
        }
        case 'is_cue_track': {
            const wantFalse = op === 'is_false';
            return (track) => {
                const isCue = Boolean(signals[track.id]?.is_cue_track);
                return wantFalse ? !isCue : isCue;
            };
        }
        case 'cache_pinned': {
            const wantFalse = op === 'is_false';
            return (track) => {
                const pinned = Boolean(signals[track.id]?.cache_pinned);
                return wantFalse ? !pinned : pinned;
            };
        }
        case 'has_audio_analysis': {
            const wantFalse = op === 'is_false';
            return (track) => {
                const analyzed = Boolean(signals[track.id]?.has_audio_analysis);
                return wantFalse ? !analyzed : analyzed;
            };
        }
        case 'in_playlist':
        case 'not_in_playlist': {
            const playlistId = Number(rule.value);
            if (!Number.isFinite(playlistId)) return () => false;
            const set = playlistTrackSets[playlistId];
            const negate = rule.field === 'not_in_playlist' || op === 'is_false' || op === 'not_equals';
            return (track) => {
                const inSet = Boolean(set && set.has(track.id));
                return negate ? !inSet : inSet;
            };
        }
        case 'date_added':
        case 'liked_at':
        case 'mtime': {
            const field = rule.field;
            if (op === 'is_empty') {
                return (track) => getTrackDateMs(track, field, signals) === null;
            }
            if (op === 'is_not_empty') {
                return (track) => getTrackDateMs(track, field, signals) !== null;
            }
            if (op === 'within_days' || op === 'older_than_days') {
                const days = Number(rule.value);
                if (!Number.isFinite(days) || days < 0) return () => true;
                const cutoffMs = nowMs - days * DAY_MS;
                return (track) => {
                    const ts = getTrackDateMs(track, field, signals);
                    if (ts === null) return false;
                    return op === 'within_days' ? ts >= cutoffMs : ts < cutoffMs;
                };
            }
            if (op === 'between') {
                const bounds = parseBetweenBounds(rule);
                if (!bounds) return () => true;
                const minMs = parseEpochMs(bounds[0]);
                const maxMs = parseEpochMs(bounds[1]);
                if (minMs === null || maxMs === null) return () => true;
                const lo = Math.min(minMs, maxMs);
                const hi = Math.max(minMs, maxMs);
                return (track) => {
                    const ts = getTrackDateMs(track, field, signals);
                    return ts !== null && ts >= lo && ts <= hi;
                };
            }
            const targetMs = parseEpochMs(rule.value);
            if (targetMs === null) return () => true;
            return (track) => {
                const ts = getTrackDateMs(track, field, signals);
                if (ts === null) return false;
                if (op === 'before' || op === 'lt') return ts < targetMs;
                if (op === 'lte') return ts <= targetMs;
                if (op === 'after' || op === 'gt') return ts > targetMs;
                if (op === 'gte') return ts >= targetMs;
                if (op === 'equals') return ts === targetMs;
                if (op === 'not_equals') return ts !== targetMs;
                return ts >= targetMs;
            };
        }
        case 'last_played_secs_ago': {
            if (op === 'is_empty') {
                return (track) => (signals[track.id]?.last_played_secs_ago ?? null) === null;
            }
            if (op === 'is_not_empty') {
                return (track) => (signals[track.id]?.last_played_secs_ago ?? null) !== null;
            }
            if (op === 'within_days' || op === 'older_than_days') {
                const days = Number(rule.value);
                if (!Number.isFinite(days) || days < 0) return () => true;
                const thresholdSecs = days * DAY_SECS;
                return (track) => {
                    const secs = signals[track.id]?.last_played_secs_ago ?? null;
                    if (secs === null) return false;
                    return op === 'within_days' ? secs <= thresholdSecs : secs > thresholdSecs;
                };
            }
            if (op === 'between') {
                const bounds = parseBetweenBounds(rule);
                if (!bounds) return () => true;
                const a = Number(bounds[0]);
                const b = Number(bounds[1]);
                if (!Number.isFinite(a) || !Number.isFinite(b)) return () => true;
                const lo = Math.min(a, b);
                const hi = Math.max(a, b);
                return (track) => {
                    const secs = signals[track.id]?.last_played_secs_ago ?? null;
                    return secs !== null && secs >= lo && secs <= hi;
                };
            }
            const numTarget = Number(rule.value);
            if (!Number.isFinite(numTarget)) return () => true;
            return (track) => {
                const secs = signals[track.id]?.last_played_secs_ago ?? null;
                if (secs === null) return false;
                return getNumericComparison(secs, numTarget, op);
            };
        }
        case 'duration':
        case 'bitrate':
        case 'year':
        case 'track_number':
        case 'disc_number':
        case 'bpm':
        case 'analyzed_bpm':
        case 'acoustic_energy':
        case 'acoustic_brightness':
        case 'acoustic_noisiness':
        case 'acoustic_valence':
        case 'rating':
        case 'play_count':
        case 'avg_completion':
        case 'file_size':
        case 'replay_gain_track_db': {
            const field = rule.field;
            const allowZero =
                field === 'play_count' ||
                field === 'replay_gain_track_db' ||
                field === 'avg_completion' ||
                field === 'acoustic_energy' ||
                field === 'acoustic_brightness' ||
                field === 'acoustic_noisiness' ||
                field === 'acoustic_valence';
            if (op === 'is_empty') {
                return (track) => {
                    const actual = getTrackNumericField(track, field, signals);
                    return actual === null || (!allowZero && actual <= 0);
                };
            }
            if (op === 'is_not_empty') {
                return (track) => {
                    const actual = getTrackNumericField(track, field, signals);
                    return actual !== null && (allowZero || actual > 0);
                };
            }
            if (op === 'between') {
                const bounds = parseBetweenBounds(rule);
                if (!bounds) return () => true;
                const a = Number(bounds[0]);
                const b = Number(bounds[1]);
                if (!Number.isFinite(a) || !Number.isFinite(b)) return () => true;
                const lo = Math.min(a, b);
                const hi = Math.max(a, b);
                return (track) => {
                    const actual = getTrackNumericField(track, field, signals);
                    if (actual === null || (!allowZero && actual <= 0)) return false;
                    return actual >= lo && actual <= hi;
                };
            }
            const numTarget = Number(rule.value);
            if (!Number.isFinite(numTarget)) return () => true;
            return (track) => {
                const actual = getTrackNumericField(track, field, signals);
                // Unknown/missing numeric metadata (0 or null, common on remote streams) must not match numeric bounds
                if (actual === null || (!allowZero && actual <= 0)) return false;
                return getNumericComparison(actual, numTarget, op);
            };
        }
        case 'artist': {
            const regex = op === 'matches_regex' ? compileSafeRegex(rule.value || '') : null;
            return (track) => matchArtistText(track, val, op, regex);
        }
        default: {
            const field = rule.field;
            const regex = op === 'matches_regex' ? compileSafeRegex(rule.value || '') : null;
            return (track) => matchTextValue(getTrackTextField(track, field), val, op, regex);
        }
    }
}

function compileGroup(
    group: SmartPlaylistRuleGroup,
    likedIds: Set<number>,
    signals: Record<number, SmartPlaylistSignal>,
    playlistTrackSets: Record<number, Set<number>>,
    nowMs: number,
): CompiledRule {
    if (!group.rules || group.rules.length === 0) {
        return group.match === 'none' ? () => true : () => true;
    }
    const compiled = group.rules.map((node) =>
        isRuleGroup(node)
            ? compileGroup(node, likedIds, signals, playlistTrackSets, nowMs)
            : compileRule(node, likedIds, signals, playlistTrackSets, nowMs),
    );
    if (group.match === 'any') {
        return (track) => compiled.some((fn) => fn(track));
    }
    if (group.match === 'none') {
        return (track) => !compiled.some((fn) => fn(track));
    }
    return (track) => compiled.every((fn) => fn(track));
}

function compilePlaylistMatcher(
    playlist: SmartPlaylist,
    likedIds: Set<number>,
    options?: SmartEvaluateOptions,
): CompiledRule {
    const signals = options?.signals ?? {};
    const playlistTrackSets = options?.playlistTrackSets ?? {};
    const nowMs = options?.nowMs ?? Date.now();

    if (playlist.group) {
        return compileGroup(playlist.group, likedIds, signals, playlistTrackSets, nowMs);
    }
    if (!playlist.rules || playlist.rules.length === 0) return () => true;
    const matchMode: SmartMatchMode = playlist.match ?? playlist.matchMode ?? 'all';
    const compiled = playlist.rules.map((r) =>
        compileRule(r, likedIds, signals, playlistTrackSets, nowMs),
    );
    if (matchMode === 'any') {
        return (track) => compiled.some((fn) => fn(track));
    }
    if (matchMode === 'none') {
        return (track) => !compiled.some((fn) => fn(track));
    }
    return (track) => compiled.every((fn) => fn(track));
}

/** Deterministic Mulberry32 PRNG. */
function createSeededRng(seed: number): () => number {
    let a = seed >>> 0;
    return () => {
        a = (a + 0x6d2b79f5) >>> 0;
        let t = Math.imul(a ^ (a >>> 15), 1 | a);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}

function getShuffleWeight(
    track: Track,
    mode: SmartShuffleMode,
    likedIds: Set<number>,
    signals: Record<number, SmartPlaylistSignal>,
    nowMs: number,
): number {
    switch (mode) {
        case 'favor_unplayed': {
            const plays = signals[track.id]?.play_count ?? 0;
            return plays === 0 ? 4 : 1 / (1 + Math.log2(plays + 1));
        }
        case 'favor_liked':
            return likedIds.has(track.id) ? 3.5 : 1;
        case 'favor_recent': {
            const added = parseEpochMs(track.date_added);
            if (added === null) return 1;
            const ageDays = Math.max(0, (nowMs - added) / DAY_MS);
            if (ageDays <= 30) return 3;
            if (ageDays <= 90) return 2;
            return 1;
        }
        case 'uniform':
        default:
            return 1;
    }
}

function shuffleWithOptions(
    tracks: Track[],
    playlist: SmartPlaylist,
    likedIds: Set<number>,
    options?: SmartEvaluateOptions,
): Track[] {
    if (tracks.length <= 1) return [...tracks];
    const mode: SmartShuffleMode = playlist.shuffleMode ?? 'uniform';
    const hasSeed = typeof playlist.shuffleSeed === 'number' && Number.isFinite(playlist.shuffleSeed);

    if (mode === 'uniform' && !hasSeed) {
        return shuffleArray(tracks);
    }

    const rng = hasSeed ? createSeededRng(playlist.shuffleSeed!) : Math.random;

    if (mode === 'uniform') {
        const out = [...tracks];
        for (let i = out.length - 1; i > 0; i--) {
            const j = Math.floor(rng() * (i + 1));
            [out[i], out[j]] = [out[j], out[i]];
        }
        return out;
    }

    // Efraimidis-Spirakis weighted random permutation
    const signals = options?.signals ?? {};
    const nowMs = options?.nowMs ?? Date.now();
    const keyed = tracks.map((track) => {
        const w = Math.max(0.01, getShuffleWeight(track, mode, likedIds, signals, nowMs));
        const u = Math.max(1e-12, rng());
        return { track, key: Math.log(u) / w };
    });
    keyed.sort((a, b) => b.key - a.key);
    return keyed.map((k) => k.track);
}

function applyLimit(
    ordered: Track[],
    limit: number | null | undefined,
    unit: SmartLimitUnit = 'tracks',
    signals: Record<number, SmartPlaylistSignal> = {},
): Track[] {
    if (!limit || limit <= 0) return ordered;
    if (unit === 'tracks') {
        return ordered.slice(0, limit);
    }
    const maxVal = unit === 'minutes' ? limit * 60 : limit * 1024 * 1024;
    let total = 0;
    const out: Track[] = [];
    for (const track of ordered) {
        const amount =
            unit === 'minutes'
                ? Math.max(0, track.duration ?? 0)
                : Math.max(0, signals[track.id]?.file_size ?? 0);
        if (out.length > 0 && total + amount > maxVal) {
            break;
        }
        if (total + amount <= maxVal || out.length === 0) {
            out.push(track);
            total += amount;
        }
    }
    return out;
}

export function evaluateSmartPlaylist(
    playlist: SmartPlaylist,
    allTracks: Track[],
    likedIds: Set<number>,
    options?: SmartEvaluateOptions,
): Track[] {
    const matcher = compilePlaylistMatcher(playlist, likedIds, options);
    const filtered = allTracks.filter(matcher);
    const signals = options?.signals ?? {};

    let ordered: Track[];
    if (playlist.sortBy === 'random') {
        ordered = shuffleWithOptions(filtered, playlist, likedIds, options);
    } else if (playlist.sortBy === 'play_count') {
        const dir = playlist.sortDir === 'desc' ? -1 : 1;
        ordered = [...filtered].sort((a, b) => {
            const pa = signals[a.id]?.play_count ?? 0;
            const pb = signals[b.id]?.play_count ?? 0;
            return (pa - pb) * dir;
        });
    } else if (playlist.sortBy === 'last_played_secs_ago') {
        const dir = playlist.sortDir === 'desc' ? -1 : 1;
        ordered = [...filtered].sort((a, b) => {
            const la = signals[a.id]?.last_played_secs_ago ?? Number.POSITIVE_INFINITY;
            const lb = signals[b.id]?.last_played_secs_ago ?? Number.POSITIVE_INFINITY;
            return (la - lb) * dir;
        });
    } else if (playlist.sortBy === 'analyzed_bpm') {
        const dir = playlist.sortDir === 'desc' ? -1 : 1;
        ordered = [...filtered].sort((a, b) => {
            const ba = signals[a.id]?.analyzed_bpm ?? (dir > 0 ? Number.POSITIVE_INFINITY : Number.NEGATIVE_INFINITY);
            const bb = signals[b.id]?.analyzed_bpm ?? (dir > 0 ? Number.POSITIVE_INFINITY : Number.NEGATIVE_INFINITY);
            return (ba - bb) * dir;
        });
    } else if (playlist.sortBy === 'acoustic_energy') {
        const dir = playlist.sortDir === 'desc' ? -1 : 1;
        ordered = [...filtered].sort((a, b) => {
            const ea = signals[a.id]?.acoustic_energy ?? (dir > 0 ? Number.POSITIVE_INFINITY : Number.NEGATIVE_INFINITY);
            const eb = signals[b.id]?.acoustic_energy ?? (dir > 0 ? Number.POSITIVE_INFINITY : Number.NEGATIVE_INFINITY);
            return (ea - eb) * dir;
        });
    } else if (playlist.sortBy === 'sonic_similarity') {
        const scores = options?.sonicSimilarityScores ?? {};
        const dir = playlist.sortDir === 'asc' ? 1 : -1;
        ordered = [...filtered].sort((a, b) => {
            const sa = scores[a.id] ?? -1;
            const sb = scores[b.id] ?? -1;
            return (sa - sb) * dir;
        });
    } else {
        const field = playlist.sortBy ?? 'title';
        const dir = playlist.sortDir === 'desc' ? 'desc' : 'asc';
        ordered = [...filtered].sort((a, b) => compareTracks(a, b, field, dir));
    }

    return applyLimit(ordered, playlist.limit, playlist.limitUnit ?? 'tracks', signals);
}

/** Allocation-free track count for Smart Playlist shelves (skips array copy & sorting for track limits). */
export function countSmartPlaylist(
    playlist: SmartPlaylist,
    allTracks: Track[],
    likedIds: Set<number>,
    options?: SmartEvaluateOptions,
): number {
    const unit = playlist.limitUnit ?? 'tracks';
    if (unit !== 'tracks' && playlist.limit && playlist.limit > 0) {
        return evaluateSmartPlaylist(playlist, allTracks, likedIds, options).length;
    }

    const limit = playlist.limit && playlist.limit > 0 ? playlist.limit : Infinity;
    const hasGroup = Boolean(playlist.group && playlist.group.rules.length > 0);
    const hasFlat = Boolean(playlist.rules && playlist.rules.length > 0);
    if (!hasGroup && !hasFlat) {
        return Math.min(allTracks.length, limit);
    }
    const matcher = compilePlaylistMatcher(playlist, likedIds, options);
    let count = 0;
    for (let i = 0; i < allTracks.length; i++) {
        if (matcher(allTracks[i])) {
            count++;
            if (count >= limit) return limit;
        }
    }
    return count;
}

function nodeUsesSignals(node: SmartRuleNode): boolean {
    if (isRuleGroup(node)) {
        return node.rules.some(nodeUsesSignals);
    }
    return SIGNAL_FIELDS.has(node.field);
}

export function playlistUsesSignals(playlist: SmartPlaylist): boolean {
    if (
        playlist.sortBy === 'play_count' ||
        playlist.sortBy === 'last_played_secs_ago' ||
        playlist.sortBy === 'analyzed_bpm' ||
        playlist.sortBy === 'acoustic_energy' ||
        playlist.sortBy === 'sonic_similarity' ||
        playlist.limitUnit === 'mb' ||
        playlist.shuffleMode === 'favor_unplayed'
    ) {
        return true;
    }
    if (playlist.group) {
        return nodeUsesSignals(playlist.group);
    }
    return Array.isArray(playlist.rules) && playlist.rules.some((r) => SIGNAL_FIELDS.has(r.field));
}

export function migrateSmartPlaylistToV2(playlist: SmartPlaylist): SmartPlaylist {
    if (playlist.group) return playlist;
    const mode: SmartMatchMode = playlist.match ?? playlist.matchMode ?? 'all';
    const flatRules = Array.isArray(playlist.rules) ? playlist.rules.map((r) => ({ ...r })) : [];
    return {
        ...playlist,
        match: mode,
        matchMode: mode === 'none' ? 'all' : mode,
        rules: flatRules,
        group: {
            id: makeId('grp'),
            match: mode,
            rules: flatRules,
        },
        limitUnit: playlist.limitUnit ?? 'tracks',
        shuffleMode: playlist.shuffleMode ?? 'uniform',
    };
}

function flattenDirectRules(group: SmartPlaylistRuleGroup): SmartPlaylistRule[] {
    const out: SmartPlaylistRule[] = [];
    for (const node of group.rules) {
        if (!isRuleGroup(node)) out.push(node);
    }
    return out;
}

function sanitizeRuleNode(
    node: unknown,
    validFields: Set<string>,
    idx: number,
): SmartRuleNode | null {
    if (!node || typeof node !== 'object') return null;
    const obj = node as Record<string, unknown>;
    if (Array.isArray(obj.rules)) {
        const match: SmartMatchMode =
            typeof obj.match === 'string' && VALID_MATCH_MODES.has(obj.match)
                ? (obj.match as SmartMatchMode)
                : 'all';
        const children: SmartRuleNode[] = [];
        for (let i = 0; i < obj.rules.length; i++) {
            const cleaned = sanitizeRuleNode(obj.rules[i], validFields, i);
            if (cleaned) children.push(cleaned);
        }
        return {
            id: typeof obj.id === 'string' && obj.id ? obj.id : makeId(`grp${idx}`),
            match,
            rules: children,
        };
    }
    if (
        typeof obj.field === 'string' &&
        validFields.has(obj.field) &&
        typeof obj.operator === 'string' &&
        VALID_OPS.has(obj.operator)
    ) {
        const cleaned: SmartPlaylistRule = {
            id: typeof obj.id === 'string' && obj.id ? obj.id : makeId(`r${idx}`),
            field: obj.field as SmartRuleField,
            operator: obj.operator as SmartRuleOperator,
            value: typeof obj.value === 'string' ? obj.value : String(obj.value ?? ''),
        };
        if (obj.value2 !== undefined && obj.value2 !== null && obj.value2 !== '') {
            cleaned.value2 = typeof obj.value2 === 'string' ? obj.value2 : String(obj.value2);
        }
        return cleaned;
    }
    return null;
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

function loadHiddenPresetIds(): Set<string> {
    if (typeof window === 'undefined') return new Set();
    try {
        const raw = localStorage.getItem(HIDDEN_PRESETS_KEY);
        if (!raw) return new Set();
        const parsed = JSON.parse(raw);
        if (!Array.isArray(parsed)) return new Set();
        return new Set(parsed.filter((id): id is string => typeof id === 'string'));
    } catch {
        return new Set();
    }
}

function persistHiddenPresetIds(ids: Set<string>): void {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(HIDDEN_PRESETS_KEY, JSON.stringify(Array.from(ids)));
    } catch (err) {
        console.warn('[SmartPlaylists] Failed to persist hidden presets:', err);
    }
}

export const smartPlaylistSignals = writable<Record<number, SmartPlaylistSignal>>({});
export const hiddenBuiltInIds = writable<Set<string>>(loadHiddenPresetIds());

function createSmartPlaylistsStore() {
    let customPlaylists: SmartPlaylist[] = loadCustomPlaylists();
    const initialHidden = get(hiddenBuiltInIds);
    const { subscribe, set } = writable<SmartPlaylist[]>([
        ...BUILTIN_SMART_PLAYLISTS.filter((p) => !initialHidden.has(p.id)),
        ...customPlaylists,
    ]);

    function emit() {
        const hidden = get(hiddenBuiltInIds);
        set([
            ...BUILTIN_SMART_PLAYLISTS.filter((p) => !hidden.has(p.id)),
            ...customPlaylists,
        ]);
    }

    function saveCustom(nextCustom: SmartPlaylist[]) {
        customPlaylists = nextCustom.filter((p) => !p.builtin);
        persistCustomPlaylists(customPlaylists);
        emit();
    }

    function saveHidden(nextHidden: Set<string>) {
        persistHiddenPresetIds(nextHidden);
        hiddenBuiltInIds.set(nextHidden);
        emit();
    }

    return {
        subscribe,
        create(input: Omit<SmartPlaylist, 'id' | 'createdAt' | 'updatedAt' | 'builtin'>): SmartPlaylist {
            const now = Date.now();
            const group = input.group;
            const match: SmartMatchMode = group?.match ?? input.match ?? input.matchMode ?? 'all';
            const rules = group ? flattenDirectRules(group) : input.rules;
            const created: SmartPlaylist = {
                ...input,
                matchMode: match === 'none' ? 'all' : match,
                match,
                rules,
                id: makeId('sp'),
                builtin: false,
                createdAt: now,
                updatedAt: now,
            };
            saveCustom([...customPlaylists, created]);
            return created;
        },
        update(id: string, patch: Partial<Omit<SmartPlaylist, 'id' | 'builtin' | 'createdAt'>>): void {
            const next = customPlaylists.map((p) => {
                if (p.id !== id || p.builtin) return p;
                const merged: SmartPlaylist = { ...p, ...patch, updatedAt: Date.now() };
                if (patch.group) {
                    merged.match = patch.group.match;
                    merged.matchMode = patch.group.match === 'none' ? 'all' : patch.group.match;
                    merged.rules = flattenDirectRules(patch.group);
                } else if (patch.rules || patch.matchMode || patch.match) {
                    const mode = patch.match ?? patch.matchMode ?? merged.match ?? merged.matchMode;
                    merged.match = mode;
                    merged.matchMode = mode === 'none' ? 'all' : mode;
                    if (merged.group) {
                        merged.group = { ...merged.group, match: mode, rules: merged.rules };
                    }
                }
                return merged;
            });
            saveCustom(next);
        },
        remove(id: string): void {
            saveCustom(customPlaylists.filter((p) => p.id !== id || p.builtin));
        },
        getById(id: string): SmartPlaylist | undefined {
            return get({ subscribe }).find((p) => p.id === id);
        },
        duplicateSmartPlaylist(id: string): SmartPlaylist | null {
            const source =
                BUILTIN_SMART_PLAYLISTS.find((p) => p.id === id) ??
                customPlaylists.find((p) => p.id === id);
            if (!source) return null;
            const clone = JSON.parse(JSON.stringify(source)) as SmartPlaylist;
            const now = Date.now();
            const created: SmartPlaylist = {
                ...clone,
                id: makeId('sp'),
                name: `${source.name} (Copy)`,
                builtin: false,
                createdAt: now,
                updatedAt: now,
            };
            saveCustom([...customPlaylists, created]);
            return created;
        },
        reshuffleSmartPlaylist(id: string): number | null {
            const target = customPlaylists.find((p) => p.id === id);
            if (!target) return null;
            const nextSeed = Math.floor(Math.random() * 0x7fffffff) + 1;
            const next = customPlaylists.map((p) =>
                p.id === id ? { ...p, shuffleSeed: nextSeed, updatedAt: Date.now() } : p,
            );
            saveCustom(next);
            return nextSeed;
        },
        hideBuiltInPreset(id: string): void {
            if (!BUILTIN_SMART_PLAYLISTS.some((p) => p.id === id)) return;
            const next = new Set(get(hiddenBuiltInIds));
            next.add(id);
            saveHidden(next);
        },
        restoreBuiltInPreset(id: string): void {
            const next = new Set(get(hiddenBuiltInIds));
            if (!next.delete(id)) return;
            saveHidden(next);
        },
        restoreAllBuiltInPresets(): void {
            if (get(hiddenBuiltInIds).size === 0) return;
            saveHidden(new Set());
        },
        exportCustom(): SmartPlaylist[] {
            return customPlaylists.filter((p) => !p.builtin);
        },
        importCustom(items: SmartPlaylist[], replace = false): number {
            if (!Array.isArray(items)) return 0;
            const validFields = new Set<string>(SMART_RULE_FIELDS.map((f) => f.id));
            const valid = items
                .filter(
                    (p) =>
                        p &&
                        typeof p.name === 'string' &&
                        p.name.trim().length > 0 &&
                        (Array.isArray(p.rules) || (p.group && Array.isArray(p.group.rules))),
                )
                .map((p) => {
                    const sanitizedRules: SmartPlaylistRule[] = (Array.isArray(p.rules) ? p.rules : [])
                        .map((r, idx) => sanitizeRuleNode(r, validFields, idx))
                        .filter((r): r is SmartPlaylistRule => r !== null && !isRuleGroup(r));
                    const sanitizedGroup = p.group
                        ? (sanitizeRuleNode(p.group, validFields, 0) as SmartPlaylistRuleGroup | null)
                        : undefined;
                    const parsedLimit =
                        typeof p.limit === 'number' && Number.isFinite(p.limit) && p.limit > 0
                            ? Math.floor(p.limit)
                            : null;
                    const matchMode: 'all' | 'any' = p.matchMode === 'any' ? 'any' : 'all';
                    const match: SmartMatchMode =
                        sanitizedGroup?.match ??
                        (typeof p.match === 'string' && VALID_MATCH_MODES.has(p.match)
                            ? (p.match as SmartMatchMode)
                            : matchMode);
                    return {
                        id: typeof p.id === 'string' && p.id && !p.id.startsWith('builtin-') ? p.id : makeId('sp'),
                        name: p.name.trim(),
                        description: typeof p.description === 'string' ? p.description : undefined,
                        icon: typeof p.icon === 'string' ? p.icon : 'sparkles',
                        matchMode: match === 'none' ? 'all' : match,
                        match,
                        rules: sanitizedRules,
                        ...(sanitizedGroup ? { group: sanitizedGroup } : {}),
                        sortBy: VALID_SORTS.has(p.sortBy) ? p.sortBy : ('title' as const),
                        sortDir: p.sortDir === 'desc' ? ('desc' as const) : ('asc' as const),
                        limit: parsedLimit,
                        limitUnit:
                            typeof p.limitUnit === 'string' && VALID_LIMIT_UNITS.has(p.limitUnit)
                                ? (p.limitUnit as SmartLimitUnit)
                                : undefined,
                        shuffleMode:
                            typeof p.shuffleMode === 'string' && VALID_SHUFFLE_MODES.has(p.shuffleMode)
                                ? (p.shuffleMode as SmartShuffleMode)
                                : undefined,
                        shuffleSeed:
                            typeof p.shuffleSeed === 'number' && Number.isFinite(p.shuffleSeed)
                                ? Math.floor(p.shuffleSeed)
                                : undefined,
                        sonicSeedTrackId:
                            typeof p.sonicSeedTrackId === 'number' && Number.isFinite(p.sonicSeedTrackId)
                                ? Math.floor(p.sonicSeedTrackId)
                                : null,
                        builtin: false,
                        createdAt: typeof p.createdAt === 'number' ? p.createdAt : Date.now(),
                        updatedAt: Date.now(),
                    };
                });
            const existing = replace ? [] : customPlaylists.filter((p) => !p.builtin);
            const map = new Map<string, SmartPlaylist>();
            for (const p of existing) map.set(p.id, p);
            for (const p of valid) map.set(p.id, p);
            saveCustom(Array.from(map.values()));
            return valid.length;
        },
    };
}

export const smartPlaylists = createSmartPlaylistsStore();

export const hideBuiltInPreset = (id: string) => smartPlaylists.hideBuiltInPreset(id);
export const restoreBuiltInPreset = (id: string) => smartPlaylists.restoreBuiltInPreset(id);
export const restoreAllBuiltInPresets = () => smartPlaylists.restoreAllBuiltInPresets();
export const duplicateSmartPlaylist = (id: string) => smartPlaylists.duplicateSmartPlaylist(id);
export const reshuffleSmartPlaylist = (id: string) => smartPlaylists.reshuffleSmartPlaylist(id);

export const SMART_RULE_FIELDS: { id: SmartRuleField; label: string; kind: 'text' | 'number' | 'boolean' | 'date' | 'playlist' }[] = [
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
    // Date
    { id: 'date_added', label: 'Date Added', kind: 'date' },
    // Track / metadata_json tags
    { id: 'has_cover', label: 'Has Cover Art', kind: 'boolean' },
    { id: 'track_number', label: 'Track Number', kind: 'number' },
    { id: 'disc_number', label: 'Disc Number', kind: 'number' },
    { id: 'bpm', label: 'BPM / Tempo', kind: 'number' },
    { id: 'composer', label: 'Composer', kind: 'text' },
    { id: 'key', label: 'Musical Key', kind: 'text' },
    { id: 'mood', label: 'Mood', kind: 'text' },
    { id: 'comment', label: 'Comment', kind: 'text' },
    { id: 'rating', label: 'Rating', kind: 'number' },
    // Signal fields
    { id: 'play_count', label: 'Play Count', kind: 'number' },
    { id: 'avg_completion', label: 'Avg Completion (0–1)', kind: 'number' },
    { id: 'last_played_secs_ago', label: 'Last Played', kind: 'date' },
    { id: 'liked_at', label: 'Liked Date', kind: 'date' },
    { id: 'file_size', label: 'File Size (bytes)', kind: 'number' },
    { id: 'mtime', label: 'File Modified Date', kind: 'date' },
    { id: 'has_replay_gain', label: 'Has ReplayGain', kind: 'boolean' },
    { id: 'replay_gain_track_db', label: 'ReplayGain Track (dB)', kind: 'number' },
    { id: 'has_mbid', label: 'Has MusicBrainz ID', kind: 'boolean' },
    { id: 'is_cue_track', label: 'CUE Sheet Track', kind: 'boolean' },
    { id: 'cache_pinned', label: 'Cache Pinned', kind: 'boolean' },
    // Acoustic analysis fields
    { id: 'has_audio_analysis', label: 'Has Audio Analysis', kind: 'boolean' },
    { id: 'analyzed_bpm', label: 'Analyzed BPM', kind: 'number' },
    { id: 'acoustic_energy', label: 'Acoustic Energy (0-100)', kind: 'number' },
    { id: 'acoustic_brightness', label: 'Acoustic Brightness (0-100)', kind: 'number' },
    { id: 'acoustic_noisiness', label: 'Acoustic Texture / Noisiness (0-100)', kind: 'number' },
    { id: 'acoustic_valence', label: 'Harmonic Mood / Valence (0-100)', kind: 'number' },
    // Cross-playlist
    { id: 'in_playlist', label: 'In Playlist', kind: 'playlist' },
    { id: 'not_in_playlist', label: 'Not In Playlist', kind: 'playlist' },
];
