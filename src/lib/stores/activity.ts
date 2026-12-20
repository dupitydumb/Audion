// Activity store - manages play history and activity data
import { writable, get } from 'svelte/store';
import { recordPlay, getTopTracks, getTopAlbums, getRecentlyPlayed, getTopArtists, getStatsSummary, getContinueListening, getRecentlyAddedAlbums, type Track, type Album, type TrackWithCount, type AlbumWithCount, type ArtistWithCount, type StatsSummary } from '$lib/api/tauri';

export const topTracks = writable<TrackWithCount[]>([]);
export const topAlbums = writable<AlbumWithCount[]>([]);
export const topArtists = writable<ArtistWithCount[]>([]);
export const recentlyPlayed = writable<Track[]>([]);
export const continueListening = writable<Track[]>([]);
export const recentlyAddedAlbums = writable<Album[]>([]);
export const statsSummary = writable<StatsSummary | null>(null);
export const isLoadingActivity = writable<boolean>(false);
export const activityError = writable<string | null>(null);

export interface RecentPlayContext {
    type: 'playlist' | 'album' | 'artist';
    id?: number;
    name: string;
    playedAt: number;
}

const RECENT_CONTEXTS_KEY = 'audion_recent_play_contexts';
const MAX_RECENT_CONTEXTS = 15;

function loadStoredRecentContexts(): RecentPlayContext[] {
    if (typeof localStorage === 'undefined') return [];
    try {
        const raw = localStorage.getItem(RECENT_CONTEXTS_KEY);
        if (!raw) return [];
        const parsed = JSON.parse(raw);
        return Array.isArray(parsed) ? parsed : [];
    } catch {
        return [];
    }
}

export const recentPlayContexts = writable<RecentPlayContext[]>(loadStoredRecentContexts());

export function recordRecentPlayContext(ctx: {
    type: 'playlist' | 'album' | 'artist';
    playlistId?: number;
    albumId?: number;
    artistName?: string;
    displayName?: string;
}): void {
    const id = ctx.type === 'playlist' ? ctx.playlistId : ctx.type === 'album' ? ctx.albumId : undefined;
    const name = (ctx.displayName || ctx.artistName || '').trim();
    if (ctx.type !== 'artist' && (typeof id !== 'number' || !Number.isFinite(id))) return;
    if (ctx.type === 'artist' && !name) return;

    recentPlayContexts.update((list) => {
        const filtered = list.filter((item) => {
            if (item.type !== ctx.type) return true;
            if (ctx.type === 'artist') return item.name !== name;
            return item.id !== id;
        });
        const next: RecentPlayContext[] = [
            { type: ctx.type, id, name: name || (ctx.type === 'playlist' ? 'Playlist' : 'Album'), playedAt: Date.now() },
            ...filtered,
        ].slice(0, MAX_RECENT_CONTEXTS);
        if (typeof localStorage !== 'undefined') {
            try {
                localStorage.setItem(RECENT_CONTEXTS_KEY, JSON.stringify(next));
            } catch {
                // ignore storage quota errors
            }
        }
        return next;
    });
}

// Record a play event for a track
export async function recordTrackPlay(trackId: number, albumId: number | null, durationPlayed: number): Promise<void> {
    // Only record for valid positive library track IDs
    if (typeof trackId !== 'number' || !Number.isFinite(trackId) || trackId <= 0) {
        return;
    }

    try {
        await recordPlay(trackId, albumId, durationPlayed);
    } catch (error) {
        console.error('[Activity] Failed to record play:', error);
    }
}

// Load activity data (top tracks, top albums, recently played)
export async function loadActivityData(): Promise<void> {
    if (get(isLoadingActivity)) return;

    isLoadingActivity.set(true);
    activityError.set(null);
    try {
        const [topT, topA, topArt, recent, stats, contList, recAdd] = await Promise.all([
            getTopTracks(50),
            getTopAlbums(20),
            getTopArtists(20),
            getRecentlyPlayed(20),
            getStatsSummary(),
            getContinueListening(20),
            getRecentlyAddedAlbums(20),
        ]);
        topTracks.set(topT);
        topAlbums.set(topA);
        topArtists.set(topArt);
        recentlyPlayed.set(recent);
        statsSummary.set(stats);
        continueListening.set(contList);
        recentlyAddedAlbums.set(recAdd);
    } catch (error) {
        console.error('[Activity] Failed to load activity data:', error);
        activityError.set(error instanceof Error ? error.message : String(error));
    } finally {
        isLoadingActivity.set(false);
    }
}

// Refresh just recently played (lightweight)
export async function refreshRecentlyPlayed(): Promise<void> {
    try {
        const recent = await getRecentlyPlayed(20);
        recentlyPlayed.set(recent);
    } catch (error) {
        console.error('[Activity] Failed to refresh recently played:', error);
    }
}

// Clear all activity data (e.g. when switching accounts/servers)
export function clearActivityData(): void {
    topTracks.set([]);
    topAlbums.set([]);
    topArtists.set([]);
    recentlyPlayed.set([]);
    continueListening.set([]);
    recentlyAddedAlbums.set([]);
    statsSummary.set(null);
    activityError.set(null);
    recentPlayContexts.set([]);
    if (typeof localStorage !== 'undefined') {
        try {
            localStorage.removeItem(RECENT_CONTEXTS_KEY);
        } catch {
            // ignore
        }
    }
}
