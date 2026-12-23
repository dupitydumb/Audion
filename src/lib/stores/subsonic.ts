// Subsonic integration store
// Credentials stored in app-data JSON via Rust — never in localStorage or SQLite.

import { writable, derived, get } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { isTauri, listen, type Track } from '$lib/api/tauri';
import { appSettings } from '$lib/stores/settings';

// ── Types ─────────────────────────────────────────────────────────────────────

export interface SubsonicConfig {
    url: string;
    username: string;
    /** password is never returned from the backend; use password_set to show indicator */
    password_set: boolean;
    enabled: boolean;
    auto_sync?: boolean;
    max_bitrate?: number | null;
    last_sync_at?: string | null;
}

export interface SubsonicSyncResult {
    tracks_synced: number;
    albums_synced: number;
    playlists_synced: number;
    starred_synced: number;
    tracks_removed: number;
    synced_at: string;
}

export interface SubsonicSyncProgress {
    phase: string;
    done: number;
    total: number;
}

export interface SubsonicUser {
    username: string;
    server_version: string | null;
}

export interface SubsonicArtist {
    id: string;
    name: string;
    album_count: number | null;
    cover_art: string | null;
}

export interface SubsonicSong {
    id: string;
    title: string;
    artist: string | null;
    album: string | null;
    duration: number | null;
    cover_art: string | null;
    track: number | null;
    disc_number?: number | null;
    year?: number | null;
    suffix?: string | null;
    bit_rate?: number | null;
}

export interface SubsonicAlbum {
    id: string;
    name: string;
    artist: string | null;
    cover_art: string | null;
    songs: SubsonicSong[];
}

export interface SubsonicPlaylist {
    id: string;
    name: string;
    song_count: number | null;
    cover_art: string | null;
}

export interface SubsonicSearchResult {
    artists: SubsonicArtist[];
    songs: SubsonicSong[];
}

export interface SubsonicAlbumSummary {
    id: string;
    name: string;
    artist: string | null;
    artist_id: string | null;
    song_count: number | null;
    duration: number | null;
    cover_art: string | null;
    year: number | null;
}

export interface SubsonicArtistDetail {
    id: string;
    name: string;
    cover_art: string | null;
    album_count: number | null;
    albums: SubsonicAlbumSummary[];
}

export interface SubsonicStarred {
    songs: SubsonicSong[];
    albums: SubsonicAlbumSummary[];
    artists: SubsonicArtist[];
}

// ── Stores ────────────────────────────────────────────────────────────────────

const defaultConfig: SubsonicConfig = {
    url: '',
    username: '',
    password_set: false,
    enabled: false,
    auto_sync: true,
    max_bitrate: null,
    last_sync_at: null,
};

export const subsonicConfig = writable<SubsonicConfig>(defaultConfig);

/** true when Subsonic is enabled and a URL is configured */
export const subsonicConnected = derived(
    subsonicConfig,
    ($c) => $c.enabled && $c.url.length > 0,
);

export type LibrarySourceFilter = 'all' | 'local' | 'subsonic';
export const librarySourceFilter = writable<LibrarySourceFilter>('all');

export function filterTracksBySource<T extends { source_type?: string | null }>(
    list: T[],
    filter: LibrarySourceFilter,
): T[] {
    if (filter === 'all') return list;
    if (filter === 'subsonic') return list.filter((t) => t.source_type === 'subsonic');
    return list.filter((t) => t.source_type !== 'subsonic');
}

export function filterAlbumsBySource<
    A extends { id: number },
    T extends { album_id?: number | null; source_type?: string | null },
>(albumList: A[], trackList: T[], filter: LibrarySourceFilter): A[] {
    if (filter === 'all') return albumList;
    const matchingAlbumIds = new Set<number>();
    for (const t of trackList) {
        if (t.album_id == null) continue;
        const isSub = t.source_type === 'subsonic';
        if ((filter === 'subsonic' && isSub) || (filter === 'local' && !isSub)) {
            matchingAlbumIds.add(t.album_id);
        }
    }
    return albumList.filter((a) => matchingAlbumIds.has(a.id));
}

export function filterArtistsBySource<
    R extends { name: string },
    T extends { artist?: string | null; artists?: string[]; source_type?: string | null },
>(artistList: R[], trackList: T[], filter: LibrarySourceFilter): R[] {
    if (filter === 'all') return artistList;
    const matchingNames = new Set<string>();
    for (const t of trackList) {
        const isSub = t.source_type === 'subsonic';
        if ((filter === 'subsonic' && isSub) || (filter === 'local' && !isSub)) {
            if (t.artists && t.artists.length > 0) {
                for (const name of t.artists) {
                    const n = name.trim().toLowerCase();
                    if (n) matchingNames.add(n);
                }
            } else if (t.artist) {
                const n = t.artist.trim().toLowerCase();
                if (n) matchingNames.add(n);
            }
        }
    }
    return artistList.filter((a) => matchingNames.has(a.name.trim().toLowerCase()));
}

export const subsonicSyncing = writable<boolean>(false);
export const subsonicSyncProgress = writable<SubsonicSyncProgress | null>(null);
export const subsonicLastSyncResult = writable<SubsonicSyncResult | null>(null);
/** Maps local SQLite playlist ID -> Subsonic server playlist ID */
export const subsonicPlaylistMappings = writable<Map<number, string>>(new Map());
/** Resolved cover data URLs for subsonic-cover:// URIs not yet on disk */
export const subsonicCoverCache = writable<Map<string, string>>(new Map());

const _coverInFlight = new Set<string>();
let _syncUnlistenProgress: (() => void) | null = null;
let _coversUnlisten: (() => void) | null = null;

// ── Init ──────────────────────────────────────────────────────────────────────

export async function initSubsonic(): Promise<void> {
    if (!isTauri()) return;
    try {
        const config = await invoke<SubsonicConfig>('subsonic_get_config');
        subsonicConfig.set(config);
        await loadSubsonicPlaylistMappings();

        if (!_coversUnlisten) {
            _coversUnlisten = await listen<number>('subsonic://covers-updated', async () => {
                try {
                    const { loadLibrary } = await import('$lib/stores/library');
                    await loadLibrary();
                } catch {}
            });
        }

        if (config.enabled && config.url && config.auto_sync !== false && !get(appSettings).offlineMode) {
            void syncSubsonicLibrary({ silent: true });
        }
    } catch (err) {
        console.error('[Subsonic] Failed to load config:', err);
    }
}

// ── Config actions ────────────────────────────────────────────────────────────

export async function saveSubsonicConfig(
    url: string,
    username: string,
    password: string,
    enabled: boolean,
    autoSync?: boolean,
    maxBitrate?: number | null,
): Promise<void> {
    if (!isTauri()) return;
    const prev = get(subsonicConfig);
    await invoke('subsonic_save_config', {
        url,
        username,
        password,
        enabled,
        autoSync: autoSync ?? prev.auto_sync ?? true,
        maxBitrate: maxBitrate === undefined ? (prev.max_bitrate ?? 0) : (maxBitrate ?? 0),
    });
    const updated = await invoke<SubsonicConfig>('subsonic_get_config');
    subsonicConfig.set(updated);
}

export async function testSubsonicConnection(
    url: string,
    username: string,
    password: string,
): Promise<SubsonicUser> {
    return invoke<SubsonicUser>('subsonic_test_connection', { url, username, password });
}

// ── Browse / search ───────────────────────────────────────────────────────────

export async function subsonicGetIndexes(): Promise<SubsonicArtist[]> {
    return invoke<SubsonicArtist[]>('subsonic_get_indexes');
}

export async function subsonicSearch(
    query: string,
    songCount?: number,
): Promise<SubsonicSearchResult> {
    return invoke<SubsonicSearchResult>('subsonic_search', {
        query,
        songCount: songCount ?? null,
    });
}

export async function subsonicGetAlbum(id: string): Promise<SubsonicAlbum> {
    return invoke<SubsonicAlbum>('subsonic_get_album', { id });
}

export async function subsonicGetPlaylists(): Promise<SubsonicPlaylist[]> {
    return invoke<SubsonicPlaylist[]>('subsonic_get_playlists');
}

export async function subsonicGetPlaylist(id: string): Promise<SubsonicSong[]> {
    return invoke<SubsonicSong[]>('subsonic_get_playlist', { id });
}

// ── Playback ──────────────────────────────────────────────────────────────────

export async function subsonicGetStreamUrl(id: string): Promise<string> {
    return invoke<string>('subsonic_get_stream_url', { id });
}

export async function subsonicGetStreamUrls(ids: string[]): Promise<string[]> {
    return invoke<string[]>('subsonic_get_stream_urls', { ids });
}

export async function subsonicGetCoverUrl(id: string, size?: number): Promise<string> {
    return invoke<string>('subsonic_get_cover_url', { id, size: size ?? null });
}

/** Scrobble a track play. Non-fatal — never throws, logs warning on failure. */
export async function subsonicScrobble(id: string, submission: boolean): Promise<void> {
    try {
        await invoke('subsonic_scrobble', { id, submission });
    } catch (err) {
        console.warn('[Subsonic] Scrobble failed (non-fatal):', err);
    }
}

// ── Additional browsing ───────────────────────────────────────────────────────

export async function subsonicGetArtist(id: string): Promise<SubsonicArtistDetail> {
    return invoke<SubsonicArtistDetail>('subsonic_get_artist', { id });
}

/** listType: newest | frequent | recent | starred | random | alphabeticalByName | alphabeticalByArtist | byGenre | byYear */
export async function subsonicGetAlbumList(
    listType: string,
    size?: number,
    offset?: number,
    genre?: string,
    fromYear?: number,
    toYear?: number,
): Promise<SubsonicAlbumSummary[]> {
    return invoke<SubsonicAlbumSummary[]>('subsonic_get_album_list', {
        listType,
        size: size ?? null,
        offset: offset ?? null,
        genre: genre ?? null,
        fromYear: fromYear ?? null,
        toYear: toYear ?? null,
    });
}

export async function subsonicGetRandomSongs(
    size?: number,
    genre?: string,
    fromYear?: number,
    toYear?: number,
): Promise<SubsonicSong[]> {
    return invoke<SubsonicSong[]>('subsonic_get_random_songs', {
        size: size ?? null,
        genre: genre ?? null,
        fromYear: fromYear ?? null,
        toYear: toYear ?? null,
    });
}

/** Pass one of songId, albumId, or artistId. */
export async function subsonicStar(
    songId?: string,
    albumId?: string,
    artistId?: string,
): Promise<void> {
    return invoke('subsonic_star', {
        songId: songId ?? null,
        albumId: albumId ?? null,
        artistId: artistId ?? null,
    });
}

export async function subsonicUnstar(
    songId?: string,
    albumId?: string,
    artistId?: string,
): Promise<void> {
    return invoke('subsonic_unstar', {
        songId: songId ?? null,
        albumId: albumId ?? null,
        artistId: artistId ?? null,
    });
}

export async function subsonicGetStarred(): Promise<SubsonicStarred> {
    return invoke<SubsonicStarred>('subsonic_get_starred');
}

export async function subsonicCreatePlaylist(
    name: string,
    songIds?: string[],
): Promise<SubsonicPlaylist> {
    return invoke<SubsonicPlaylist>('subsonic_create_playlist', {
        name,
        songIds: songIds ?? [],
    });
}

export async function subsonicUpdatePlaylist(
    playlistId: string,
    name?: string,
    songIdsToAdd?: string[],
    songIndexesToRemove?: number[],
): Promise<void> {
    return invoke('subsonic_update_playlist', {
        playlistId,
        name: name ?? null,
        songIdsToAdd: songIdsToAdd ?? [],
        songIndexesToRemove: songIndexesToRemove ?? [],
    });
}

export async function subsonicDeletePlaylist(id: string): Promise<void> {
    return invoke('subsonic_delete_playlist', { id });
}

// ── Native SQLite Sync & URI Resolution ───────────────────────────────────────

let _playlistMappingsLoaded = false;

export async function loadSubsonicPlaylistMappings(): Promise<Map<number, string>> {
    if (!isTauri()) return new Map();
    try {
        const raw = await invoke<Record<string, string>>('subsonic_get_playlist_mappings');
        const map = new Map<number, string>();
        for (const [k, v] of Object.entries(raw || {})) {
            const num = Number(k);
            if (Number.isFinite(num) && v) map.set(num, v);
        }
        subsonicPlaylistMappings.set(map);
        _playlistMappingsLoaded = true;
        return map;
    } catch (err) {
        console.warn('[Subsonic] Failed to load playlist mappings:', err);
        return new Map();
    }
}

export async function syncSubsonicLibrary(opts: { silent?: boolean } = {}): Promise<SubsonicSyncResult | null> {
    if (!isTauri() || get(subsonicSyncing)) return null;
    const cfg = get(subsonicConfig);
    if (!cfg.enabled || !cfg.url) return null;

    subsonicSyncing.set(true);
    subsonicSyncProgress.set({ phase: 'albums', done: 0, total: 0 });
    try {
        if (_syncUnlistenProgress) {
            _syncUnlistenProgress();
            _syncUnlistenProgress = null;
        }
        _syncUnlistenProgress = await listen<SubsonicSyncProgress>('subsonic://sync-progress', (ev) => {
            subsonicSyncProgress.set(ev.payload);
        });

        const res = await invoke<SubsonicSyncResult>('subsonic_sync_library');
        subsonicLastSyncResult.set(res);
        subsonicConfig.update((c) => ({ ...c, last_sync_at: res.synced_at }));

        await loadSubsonicPlaylistMappings();
        const { loadLibrary, loadPlaylists } = await import('$lib/stores/library');
        const { loadLikedTracks } = await import('$lib/stores/liked');
        await Promise.all([loadLibrary(), loadPlaylists(), loadLikedTracks()]);

        if (!opts.silent) {
            const { addToast } = await import('$lib/stores/toast');
            addToast(
                `Synced ${res.tracks_synced} tracks across ${res.albums_synced} albums from Subsonic`,
                'success',
            );
        }
        return res;
    } catch (err) {
        console.error('[Subsonic] Sync failed:', err);
        if (!opts.silent) {
            const { addToast } = await import('$lib/stores/toast');
            addToast(`Subsonic sync failed: ${err instanceof Error ? err.message : String(err)}`, 'error');
        }
        return null;
    } finally {
        if (_syncUnlistenProgress) {
            _syncUnlistenProgress();
            _syncUnlistenProgress = null;
        }
        subsonicSyncing.set(false);
        subsonicSyncProgress.set(null);
    }
}

export async function purgeSubsonicLibrary(keepDownloaded = true): Promise<number> {
    if (!isTauri()) return 0;
    const removed = await invoke<number>('subsonic_purge_library', { keepDownloaded });
    subsonicPlaylistMappings.set(new Map());
    _playlistMappingsLoaded = false;
    subsonicCoverCache.set(new Map());
    const { loadLibrary, loadPlaylists } = await import('$lib/stores/library');
    const { loadLikedTracks } = await import('$lib/stores/liked');
    await Promise.all([loadLibrary(), loadPlaylists(), loadLikedTracks()]);
    return removed;
}

/** Extract Subsonic song ID from `subsonic://<id>` URI or `track.external_id`. */
export function extractSubsonicSongId(track: Pick<Track, 'path' | 'external_id' | 'source_type'>): string | null {
    if (track.path?.startsWith('subsonic://')) {
        return track.path.slice('subsonic://'.length);
    }
    if (track.source_type === 'subsonic' && track.external_id) {
        return track.external_id;
    }
    return null;
}

/** Resolve a fresh authenticated stream URL for a Subsonic track when needed. */
export async function resolveSubsonicStreamUrl(
    track: Pick<Track, 'path' | 'external_id' | 'source_type'>,
): Promise<string> {
    const songId = extractSubsonicSongId(track);
    if (!songId) {
        if (track.path && /^https?:\/\//i.test(track.path)) return track.path;
        throw new Error('Missing Subsonic song ID');
    }
    return subsonicGetStreamUrl(songId);
}

/**
 * Resolve `subsonic-cover://<id>` synchronously from in-memory cache and kick off
 * a deduplicated background fetch+disk cache when not yet loaded.
 */
export function resolveSubsonicCoverUri(coverUri: string, albumId?: number | null): string | null {
    if (!coverUri || !coverUri.startsWith('subsonic-cover://')) return coverUri || null;
    const cached = get(subsonicCoverCache).get(coverUri);
    if (cached) return cached;

    if (isTauri() && !_coverInFlight.has(coverUri) && get(subsonicConnected)) {
        _coverInFlight.add(coverUri);
        invoke<string>('subsonic_fetch_cover_data', {
            coverId: coverUri,
            albumId: albumId ?? null,
        })
            .then((dataUrl) => {
                if (dataUrl) {
                    subsonicCoverCache.update((m) => {
                        const next = new Map(m);
                        next.set(coverUri, dataUrl);
                        return next;
                    });
                }
            })
            .catch(() => {})
            .finally(() => {
                _coverInFlight.delete(coverUri);
            });
    }
    return null;
}

/** Sync playlist membership/metadata edits back to Subsonic if this playlist is server-mapped. */
export async function syncPlaylistChangeToSubsonic(
    action:
        | { type: 'add'; playlistId: number; externalSongId: string }
        | { type: 'remove'; playlistId: number; trackIndex: number }
        | { type: 'rename'; playlistId: number; name: string }
        | { type: 'delete'; playlistId: number },
): Promise<void> {
    if (!isTauri() || !get(subsonicConnected)) return;
    let map = get(subsonicPlaylistMappings);
    if (map.size === 0 && !_playlistMappingsLoaded) {
        map = await loadSubsonicPlaylistMappings();
    }
    const serverPlaylistId = map.get(action.playlistId);
    if (!serverPlaylistId) return;

    try {
        if (action.type === 'add') {
            await subsonicUpdatePlaylist(serverPlaylistId, undefined, [action.externalSongId], []);
        } else if (action.type === 'remove') {
            await subsonicUpdatePlaylist(serverPlaylistId, undefined, [], [action.trackIndex]);
        } else if (action.type === 'rename') {
            await subsonicUpdatePlaylist(serverPlaylistId, action.name);
        } else if (action.type === 'delete') {
            await subsonicDeletePlaylist(serverPlaylistId);
            _playlistMappingsLoaded = true;
            subsonicPlaylistMappings.update((m) => {
                const next = new Map(m);
                next.delete(action.playlistId);
                return next;
            });
        }
    } catch (err) {
        console.warn('[Subsonic] Two-way playlist sync failed (non-fatal):', err);
    }
}
