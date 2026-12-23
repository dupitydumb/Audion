import { get } from 'svelte/store';
import { fetchAllLatestCharts, type ChartData } from '$lib/api/audion-api';
import { appSettings } from '$lib/stores/settings';
import type { Album, AlbumWithCount, Track } from '$lib/api/tauri';
import type { RecentPlayContext } from '$lib/stores/activity';

const CHART_CACHE_TTL_MS = 10 * 60 * 1000;

let cachedCharts: ChartData[] | null = null;
let cachedAt = 0;
let inFlightCharts: Promise<ChartData[]> | null = null;

/**
 * Fetches latest music charts with an in-memory TTL cache and in-flight
 * deduplication so switching tabs back to Home avoids redundant requests.
 */
export async function getCachedCharts(force = false): Promise<ChartData[]> {
    if (get(appSettings).offlineMode) {
        return [];
    }
    const now = Date.now();
    if (!force && cachedCharts !== null && now - cachedAt < CHART_CACHE_TTL_MS) {
        return cachedCharts;
    }

    if (inFlightCharts && !force) {
        return inFlightCharts;
    }

    const request = fetchAllLatestCharts()
        .then((result) => {
            cachedCharts = result;
            cachedAt = Date.now();
            return result;
        })
        .finally(() => {
            if (inFlightCharts === request) {
                inFlightCharts = null;
            }
        });

    inFlightCharts = request;
    return request;
}

/** Clears the cached Home charts response (intended for tests or manual reload). */
export function clearChartsCache(): void {
    cachedCharts = null;
    cachedAt = 0;
    inFlightCharts = null;
}

/** Returns the i18n greeting key matching the local hour. */
export function getHomeGreetingKey(date = new Date()): 'goodMorning' | 'goodAfternoon' | 'goodEvening' {
    const hour = date.getHours();
    if (hour < 12) return 'goodMorning';
    if (hour < 18) return 'goodAfternoon';
    return 'goodEvening';
}

/** Formats accumulated playback seconds cleanly (`45m`, `2h`, `2h 15m`). */
export function formatListeningTime(totalSeconds: number): string {
    if (!Number.isFinite(totalSeconds) || totalSeconds <= 0) return '0m';
    const totalMinutes = Math.round(totalSeconds / 60);
    if (totalMinutes < 60) return `${totalMinutes}m`;
    const hours = Math.floor(totalMinutes / 60);
    const minutes = totalMinutes % 60;
    return minutes > 0 ? `${hours}h ${minutes}m` : `${hours}h`;
}

/**
 * Selects up to `limit` unique albums for Quick Play, prioritizing most-played
 * albums and filling any remaining slots from the library list.
 */
export function selectQuickPlayAlbums(
    topAlbums: AlbumWithCount[],
    libraryAlbums: Album[],
    limit = 6
): Album[] {
    const picked: Album[] = [];
    const seen = new Set<number>();

    for (const entry of topAlbums) {
        if (picked.length >= limit) break;
        if (entry?.album && !seen.has(entry.album.id)) {
            seen.add(entry.album.id);
            picked.push(entry.album);
        }
    }

    for (const album of libraryAlbums) {
        if (picked.length >= limit) break;
        if (!seen.has(album.id)) {
            seen.add(album.id);
            picked.push(album);
        }
    }

    return picked;
}

/**
 * Removes albums already shown in Quick Play from Recently Added when enough
 * additional albums exist, preventing duplicate covers right below Quick Play.
 */
export function dedupeRecentlyAddedAlbums(
    recentlyAdded: Album[],
    quickPlayAlbums: Album[]
): Album[] {
    if (recentlyAdded.length === 0 || quickPlayAlbums.length === 0) {
        return recentlyAdded;
    }
    const quickIds = new Set(quickPlayAlbums.map((a) => a.id));
    const filtered = recentlyAdded.filter((a) => !quickIds.has(a.id));
    return filtered.length > 0 ? filtered : recentlyAdded;
}

export interface SpotlightAlbumResult {
    album: Album;
    reason: 'nowPlaying' | 'recentlyPlayed' | 'featured';
}

/**
 * Picks a single featured album for the Home spotlight hero in priority order:
 * currently playing album, most recently played album context, top-played album,
 * then first album in the library.
 */
export function selectSpotlightAlbum(params: {
    currentAlbumId: number | null;
    recentPlayContexts: RecentPlayContext[];
    topAlbums: AlbumWithCount[];
    libraryAlbums: Album[];
}): SpotlightAlbumResult | null {
    const { currentAlbumId, recentPlayContexts, topAlbums, libraryAlbums } = params;
    if (libraryAlbums.length === 0 && topAlbums.length === 0) return null;

    const byId = new Map<number, Album>();
    for (const album of libraryAlbums) {
        if (album && !byId.has(album.id)) byId.set(album.id, album);
    }
    for (const entry of topAlbums) {
        if (entry?.album && !byId.has(entry.album.id)) byId.set(entry.album.id, entry.album);
    }

    if (typeof currentAlbumId === 'number' && byId.has(currentAlbumId)) {
        return { album: byId.get(currentAlbumId)!, reason: 'nowPlaying' };
    }

    for (const ctx of recentPlayContexts) {
        if (ctx.type === 'album' && typeof ctx.id === 'number' && byId.has(ctx.id)) {
            return { album: byId.get(ctx.id)!, reason: 'recentlyPlayed' };
        }
    }

    if (topAlbums.length > 0 && topAlbums[0]?.album) {
        return { album: topAlbums[0].album, reason: 'featured' };
    }

    return libraryAlbums[0] ? { album: libraryAlbums[0], reason: 'featured' } : null;
}

/**
 * Builds the compact right-hand spotlight track list from recent/continue history,
 * deduplicating by track ID and excluding tracks from the featured spotlight album.
 */
export function selectPickUpNextTracks(
    recentlyPlayed: Track[],
    continueListening: Track[],
    excludedAlbumId: number | null,
    limit = 4
): Track[] {
    const picked: Track[] = [];
    const seen = new Set<number>();
    const combined = [...recentlyPlayed, ...continueListening];

    for (const track of combined) {
        if (picked.length >= limit) break;
        if (!track || seen.has(track.id)) continue;
        if (excludedAlbumId !== null && track.album_id === excludedAlbumId) continue;
        seen.add(track.id);
        picked.push(track);
    }

    return picked;
}

/**
 * Extracts the dominant uppercase audio format label (e.g. FLAC, MP3, OPUS)
 * from a list of tracks, or null when no format metadata is present.
 */
export function getPrimaryFormatLabel(tracks: Track[]): string | null {
    if (!tracks || tracks.length === 0) return null;
    const counts = new Map<string, number>();

    for (const track of tracks) {
        const raw = track.format?.trim();
        if (!raw) continue;
        const normalized = raw.replace(/^\./, '').toUpperCase();
        if (!normalized) continue;
        counts.set(normalized, (counts.get(normalized) ?? 0) + 1);
    }

    if (counts.size === 0) return null;
    let bestFormat: string | null = null;
    let bestCount = 0;
    for (const [fmt, count] of counts) {
        if (count > bestCount) {
            bestFormat = fmt;
            bestCount = count;
        }
    }
    return bestFormat;
}

/**
 * Joins only present real album metadata values with a middot separator.
 */
export function formatAlbumMeta(params: {
    trackCount?: number | null;
    totalDurationSec?: number | null;
    format?: string | null;
    trackLabel?: string | null;
}): string {
    const parts: string[] = [];
    if (params.trackLabel) {
        parts.push(params.trackLabel);
    } else if (typeof params.trackCount === 'number' && params.trackCount > 0) {
        parts.push(`${params.trackCount} ${params.trackCount === 1 ? 'track' : 'tracks'}`);
    }
    if (typeof params.totalDurationSec === 'number' && params.totalDurationSec > 0) {
        parts.push(formatListeningTime(params.totalDurationSec));
    }
    if (params.format && params.format.trim()) {
        parts.push(params.format.trim().toUpperCase());
    }
    return parts.join(' · ');
}
