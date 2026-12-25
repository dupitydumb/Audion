// Unified, locale-aware, source-agnostic sorting utilities for Audion.
// Works identically across local SQLite tracks, Subsonic streams, and external plugins.

import type { Album, Artist, Playlist, Track } from '$lib/api/tauri';
import type { TrackListSortField } from '$lib/stores/trackListSort';
import type { AlbumSortMode, ArtistSortMode, PlaylistSortMode } from '$lib/stores/gridSort';
import { getTrackGenre, getTrackRating, getTrackYear } from '$lib/utils/metadata';

export type SortDirection = 'asc' | 'desc';
export type ExtendedTrackSortField = Exclude<TrackListSortField, null> | 'source_type';

const naturalCollator = new Intl.Collator(undefined, {
    numeric: true,
    sensitivity: 'base',
});

/** Locale-aware natural string comparison (case-insensitive, "Track 2" < "Track 10"). */
export function compareNatural(a: string, b: string): number {
    return naturalCollator.compare(a, b);
}

/**
 * Parse a timestamp string or epoch number into unix milliseconds.
 * Supports:
 * - Unix ms (`>= 1e11`) or unix seconds (`> 0 && < 1e11`)
 * - ISO-8601 (`2026-01-15T10:00:00Z`, `2026-01-15T10:00:00+0700`)
 * - SQLite datetime (`2026-01-15 10:00:00`, treated as UTC like SQLite CURRENT_TIMESTAMP)
 */
export function parseTimestampMs(raw: string | number | null | undefined): number | null {
    if (raw === null || raw === undefined) return null;
    if (typeof raw === 'number') {
        if (!Number.isFinite(raw) || raw <= 0) return null;
        return raw < 1e11 ? Math.round(raw * 1000) : raw;
    }
    const trimmed = raw.trim();
    if (!trimmed) return null;

    if (/^\d+(\.\d+)?$/.test(trimmed)) {
        const num = Number(trimmed);
        if (!Number.isFinite(num) || num <= 0) return null;
        return num < 1e11 ? Math.round(num * 1000) : num;
    }

    // Normalize SQLite "YYYY-MM-DD HH:MM:SS" to UTC ISO-8601 when no timezone offset is present
    let isoLike = trimmed.replace(' ', 'T').replace(/([+-]\d{2})(\d{2})$/, '$1:$2');
    if (/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(:\d{2}(\.\d+)?)?$/.test(isoLike)) {
        isoLike += 'Z';
    }
    const parsed = Date.parse(isoLike);
    if (!Number.isNaN(parsed)) return parsed;

    const match = trimmed.match(/^(\d{4})-(\d{2})-(\d{2})/);
    if (match) {
        const [, y, m, d] = match;
        const fallback = Date.UTC(Number(y), Number(m) - 1, Number(d));
        return Number.isNaN(fallback) ? null : fallback;
    }
    return null;
}

/**
 * Compare two nullable/optional strings.
 * Empty / missing strings always sink to the bottom regardless of asc/desc.
 */
export function compareNullableString(
    a: string | null | undefined,
    b: string | null | undefined,
    dir: SortDirection = 'asc',
): number {
    const sa = (a ?? '').trim();
    const sb = (b ?? '').trim();
    const aEmpty = sa.length === 0;
    const bEmpty = sb.length === 0;
    if (aEmpty && bEmpty) return 0;
    if (aEmpty) return 1;
    if (bEmpty) return -1;
    const cmp = compareNatural(sa, sb);
    return dir === 'asc' ? cmp : -cmp;
}

/**
 * Compare two nullable/optional numbers.
 * Missing (null/undefined/NaN, or `<= 0` when `treatZeroAsMissing` is true)
 * always sink to the bottom regardless of asc/desc.
 */
export function compareNullableNumber(
    a: number | null | undefined,
    b: number | null | undefined,
    dir: SortDirection = 'asc',
    treatZeroAsMissing = false,
): number {
    const aMissing =
        a === null || a === undefined || !Number.isFinite(a) || (treatZeroAsMissing && a <= 0);
    const bMissing =
        b === null || b === undefined || !Number.isFinite(b) || (treatZeroAsMissing && b <= 0);
    if (aMissing && bMissing) return 0;
    if (aMissing) return 1;
    if (bMissing) return -1;
    const cmp = (a as number) - (b as number);
    return dir === 'asc' ? cmp : -cmp;
}

function extractNumericYear(track: Track): number | null {
    const raw = getTrackYear(track);
    if (!raw) return null;
    const match = raw.match(/\b(1[5-9]\d{2}|20\d{2}|21\d{2})\b/);
    if (match) return parseInt(match[1], 10);
    const num = Number(raw);
    return Number.isFinite(num) && num > 0 ? num : null;
}

/** Disc-aware track number comparison; tracks without track_number sink to the bottom. */
export function compareTrackNumber(
    a: Track,
    b: Track,
    dir: SortDirection = 'asc',
): number {
    const aHas = a.track_number !== null && a.track_number !== undefined && a.track_number > 0;
    const bHas = b.track_number !== null && b.track_number !== undefined && b.track_number > 0;
    if (!aHas && !bHas) return compareNullableString(a.title, b.title, 'asc');
    if (!aHas) return 1;
    if (!bHas) return -1;

    const discA = a.disc_number && a.disc_number > 0 ? a.disc_number : 1;
    const discB = b.disc_number && b.disc_number > 0 ? b.disc_number : 1;
    const discCmp = discA - discB;
    if (discCmp !== 0) return dir === 'asc' ? discCmp : -discCmp;

    const numCmp = (a.track_number as number) - (b.track_number as number);
    if (numCmp !== 0) return dir === 'asc' ? numCmp : -numCmp;

    return compareNullableString(a.title, b.title, 'asc');
}

function tieBreakAlbumTrack(a: Track, b: Track): number {
    return (
        compareNullableString(a.album, b.album, 'asc') ||
        compareTrackNumber(a, b, 'asc') ||
        compareNullableString(a.title, b.title, 'asc')
    );
}

function tieBreakLibraryDefault(a: Track, b: Track): number {
    return (
        compareNullableString(a.artist, b.artist, 'asc') ||
        compareNullableString(a.album, b.album, 'asc') ||
        compareTrackNumber(a, b, 'asc') ||
        compareNullableString(a.title, b.title, 'asc')
    );
}

/** Unified deterministic track comparator across all local, Subsonic, and plugin tracks. */
export function compareTracks(
    a: Track,
    b: Track,
    field: ExtendedTrackSortField,
    direction: SortDirection = 'asc',
): number {
    switch (field) {
        case 'title':
            return (
                compareNullableString(a.title, b.title, direction) ||
                compareNullableString(a.artist, b.artist, 'asc') ||
                compareNullableString(a.album, b.album, 'asc')
            );
        case 'track_number':
            return compareTrackNumber(a, b, direction);
        case 'artist':
            return (
                compareNullableString(a.artist, b.artist, direction) ||
                tieBreakAlbumTrack(a, b)
            );
        case 'album':
            return (
                compareNullableString(a.album, b.album, direction) ||
                compareTrackNumber(a, b, 'asc') ||
                compareNullableString(a.title, b.title, 'asc')
            );
        case 'duration':
            return (
                compareNullableNumber(a.duration, b.duration, direction, true) ||
                compareNullableString(a.title, b.title, 'asc')
            );
        case 'date_added':
            return (
                compareNullableNumber(
                    parseTimestampMs(a.date_added),
                    parseTimestampMs(b.date_added),
                    direction,
                    true,
                ) || tieBreakLibraryDefault(a, b)
            );
        case 'rating':
            return (
                compareNullableNumber(getTrackRating(a), getTrackRating(b), direction, true) ||
                tieBreakLibraryDefault(a, b)
            );
        case 'year':
            return (
                compareNullableNumber(extractNumericYear(a), extractNumericYear(b), direction, true) ||
                tieBreakLibraryDefault(a, b)
            );
        case 'genre':
            return (
                compareNullableString(getTrackGenre(a), getTrackGenre(b), direction) ||
                tieBreakLibraryDefault(a, b)
            );
        case 'bitrate':
            return (
                compareNullableNumber(a.bitrate, b.bitrate, direction, true) ||
                tieBreakLibraryDefault(a, b)
            );
        case 'source_type':
            return (
                compareNullableString(a.source_type || 'local', b.source_type || 'local', direction) ||
                tieBreakLibraryDefault(a, b)
            );
    }
}

export function sortTracks(
    tracks: Track[],
    field: TrackListSortField,
    direction: SortDirection = 'asc',
): Track[] {
    if (!field) return tracks;
    return [...tracks].sort((a, b) => compareTracks(a, b, field, direction));
}

export function sortAlbums(albums: Album[], mode: AlbumSortMode): Album[] {
    const list = [...albums];
    switch (mode) {
        case 'name-asc':
            return list.sort(
                (a, b) =>
                    compareNullableString(a.name, b.name, 'asc') ||
                    compareNullableString(a.artist, b.artist, 'asc'),
            );
        case 'name-desc':
            return list.sort(
                (a, b) =>
                    compareNullableString(a.name, b.name, 'desc') ||
                    compareNullableString(a.artist, b.artist, 'asc'),
            );
        case 'artist-asc':
            return list.sort(
                (a, b) =>
                    compareNullableString(a.artist, b.artist, 'asc') ||
                    compareNullableString(a.name, b.name, 'asc'),
            );
        case 'artist-desc':
            return list.sort(
                (a, b) =>
                    compareNullableString(a.artist, b.artist, 'desc') ||
                    compareNullableString(a.name, b.name, 'asc'),
            );
        case 'recent-modified':
            return list.sort(
                (a, b) =>
                    compareNullableNumber(a.last_modified, b.last_modified, 'desc', true) ||
                    compareNullableString(a.name, b.name, 'asc'),
            );
        case 'default':
        default:
            return list;
    }
}

export function sortArtists(artists: Artist[], mode: ArtistSortMode): Artist[] {
    const list = [...artists];
    switch (mode) {
        case 'name-asc':
            return list.sort((a, b) => compareNullableString(a.name, b.name, 'asc'));
        case 'name-desc':
            return list.sort((a, b) => compareNullableString(a.name, b.name, 'desc'));
        case 'tracks-desc':
            return list.sort(
                (a, b) =>
                    compareNullableNumber(a.track_count, b.track_count, 'desc', false) ||
                    compareNullableString(a.name, b.name, 'asc'),
            );
        case 'recent-modified':
            return list.sort(
                (a, b) =>
                    compareNullableNumber(a.last_modified, b.last_modified, 'desc', true) ||
                    compareNullableString(a.name, b.name, 'asc'),
            );
        case 'default':
        default:
            return list;
    }
}

export function sortPlaylists(
    playlists: Playlist[],
    mode: PlaylistSortMode,
    trackCounts?: Record<number, number> | Map<number, number>,
): Playlist[] {
    const getCount = (id: number): number => {
        if (!trackCounts) return 0;
        if (trackCounts instanceof Map) return trackCounts.get(id) ?? 0;
        return trackCounts[id] ?? 0;
    };

    const list = [...playlists];
    switch (mode) {
        case 'name-asc':
            return list.sort((a, b) => compareNullableString(a.name, b.name, 'asc'));
        case 'name-desc':
            return list.sort((a, b) => compareNullableString(a.name, b.name, 'desc'));
        case 'tracks-desc':
            return list.sort(
                (a, b) =>
                    compareNullableNumber(getCount(a.id), getCount(b.id), 'desc', false) ||
                    compareNullableString(a.name, b.name, 'asc'),
            );
        case 'recent-created':
            return list.sort(
                (a, b) =>
                    compareNullableNumber(
                        parseTimestampMs(a.created_at),
                        parseTimestampMs(b.created_at),
                        'desc',
                        true,
                    ) || compareNullableString(a.name, b.name, 'asc'),
            );
        case 'default':
        default:
            return list;
    }
}
