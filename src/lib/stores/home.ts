import { get } from 'svelte/store';
import { fetchAllLatestCharts, type ChartData } from '$lib/api/audion-api';
import { appSettings } from '$lib/stores/settings';
import type { Album, AlbumWithCount } from '$lib/api/tauri';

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
