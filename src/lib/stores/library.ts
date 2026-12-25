// Library store - manages music library state
import { writable, derived, get } from 'svelte/store';
import type { Track, Album, Artist, Playlist, ScanBatchEvent } from '$lib/api/tauri';
import { getLibrary, getLibrarySummary, getPlaylists, getPlaylistTracks, getPlaylistTrackCounts, getAlbumCoverSrc, getAlbumArtSrc, getTracksPaginated, getAlbumsPaginated, searchLibrary, convertFileSrc } from '$lib/api/tauri';
import { customArtworks, getCustomArtworkSync, notifyCoverChange } from './customArtwork';
import { playlistCovers, getPlaylistCoverSync } from './playlistCovers';
import { resolveSubsonicCoverUri } from './subsonic';

// BLOB URL CONVERSION
/**
 * Convert base64 data URI to Blob URL for better performance and shorter URLs
 */
function convertBase64ToBlobUrl(base64: string): string {
    // If it's already a URL or not base64, return as-is
    if (!base64 || base64.startsWith('http') || base64.startsWith('blob:')) {
        return base64;
    }

    // If it's not a data URI, assume it needs the header
    let dataUri = base64;
    if (!base64.startsWith('data:image')) {
        // Detect image type from base64 header
        if (base64.startsWith('/9j/')) {
            dataUri = `data:image/jpeg;base64,${base64}`;
        } else if (base64.startsWith('iVBOR')) {
            dataUri = `data:image/png;base64,${base64}`;
        } else {
            dataUri = `data:image/jpeg;base64,${base64}`;
        }
    }

    try {
        const [header, data] = dataUri.split(',');
        const mime = header.match(/:(.*?);/)?.[1] || 'image/jpeg';
        const binary = atob(data);
        const array = new Uint8Array(binary.length);
        for (let i = 0; i < binary.length; i++) {
            array[i] = binary.charCodeAt(i);
        }
        const blob = new Blob([array], { type: mime });
        const blobUrl = URL.createObjectURL(blob);

        // Track the blob URL for cleanup
        createdBlobUrls.add(blobUrl);

        return blobUrl;
    } catch (e) {
        console.error('[Library] Failed to convert base64 to blob URL:', e);
        return base64; // Fallback to original
    }
}

// Track created blob URLs for cleanup
const createdBlobUrls = new Set<string>();

/**
 * Revoke a blob URL and remove from tracking
 */
function revokeBlobUrl(url: string | null | undefined): void {
    if (!url || !url.startsWith('blob:')) return;

    try {
        URL.revokeObjectURL(url);
        createdBlobUrls.delete(url);
    } catch (e) {
        // blob URL may already be revoked, ignore error
    }
}

// CONFIGURATION
const CACHE_CONFIG = {
    MAX_METADATA_CACHE: 100000,   // Increased for metadata
    MAX_ALBUM_ART_CACHE: 1000,    // Increased for better ux 
    TRACK_BATCH_SIZE: 1000,       // Paginated fetch size
    ENABLE_SMART_LOADING: true,
    MAX_TRACK_COVER_CACHE: 2000,  // Added limit
};

// LRU CACHE
class LRUCache<K, V> {
    private cache = new Map<K, { value: V; timestamp: number }>();
    private maxSize: number;
    private onEvict?: (key: K, value: V) => void;

    constructor(maxSize: number, options?: { onEvict?: (key: K, value: V) => void }) {
        this.maxSize = maxSize;
        this.onEvict = options?.onEvict;
    }

    get(key: K): V | undefined {
        const entry = this.cache.get(key);
        if (!entry) return undefined;
        entry.timestamp = Date.now();
        // Re-insert to move to end of insertion order (MRU)
        this.cache.delete(key);
        this.cache.set(key, entry);
        return entry.value;
    }

    set(key: K, value: V): void {
        // Evict old value if replacing existing key
        if (this.cache.has(key)) {
            const old = this.cache.get(key);
            if (old && this.onEvict) {
                this.onEvict(key, old.value);
            }
        }

        if (this.cache.size >= this.maxSize && !this.cache.has(key)) {
            this.evictOldest();
        }
        this.cache.set(key, { value, timestamp: Date.now() });
    }

    has(key: K): boolean {
        return this.cache.has(key);
    }

    delete(key: K): boolean {
        const entry = this.cache.get(key);
        if (entry && this.onEvict) {
            this.onEvict(key, entry.value);
        }
        return this.cache.delete(key);
    }

    clear(): void {
        // Call onEvict for all entries before clearing
        if (this.onEvict) {
            this.cache.forEach((entry, key) => {
                this.onEvict!(key, entry.value);
            });
        }
        this.cache.clear();
    }

    private evictOldest(): void {
        const oldestKey = this.cache.keys().next().value;
        if (oldestKey !== undefined) {
            const entry = this.cache.get(oldestKey);
            if (entry && this.onEvict) {
                this.onEvict(oldestKey, entry.value);
            }
            this.cache.delete(oldestKey);
        }
    }

    get size(): number {
        return this.cache.size;
    }
}

// LIGHTWEIGHT DATA STRUCTURES
/**
 * Lightweight track metadata (without heavy base64 album art)
 * Uses Omit to automatically derive from Track, ensuring type safety
 */
type TrackMetadata = Omit<Track, 'track_cover'>;

// same for albums
type AlbumMetadata = Omit<Album, 'art_data'> & {
    has_art: boolean; // Additional field to track if art exists
};

// INTERNAL STORAGE
// Metadata caches (lightweight)
const trackMetadataCache = new LRUCache<number, TrackMetadata>(CACHE_CONFIG.MAX_METADATA_CACHE);
const albumMetadataCache = new LRUCache<number, AlbumMetadata>(CACHE_CONFIG.MAX_METADATA_CACHE);

// Album art cache (separate, heavy data)
const albumArtCache = new LRUCache<number, string>(CACHE_CONFIG.MAX_ALBUM_ART_CACHE, {
    onEvict: (albumId, url) => {
        revokeBlobUrl(url);
    }
});

// Track cover cache (for tracks with embedded covers)
const trackCoverCache = new LRUCache<number, string>(CACHE_CONFIG.MAX_TRACK_COVER_CACHE, {
    onEvict: (trackId, url) => {
        revokeBlobUrl(url);
        rawTrackCoverMap.delete(trackId);
    }
});
const rawTrackCoverMap = new Map<number, string>();

// Full object cache (for recently accessed items)
const fullTrackCache = new LRUCache<number, Track>(1000);
const fullAlbumCache = new LRUCache<number, Album>(200);

// Track ID to Album ID mapping (for album cover lookups)
const trackToAlbumMap = new Map<number, number>();

// Album ID to Track IDs mapping (for finding tracks in an album)
const albumToTracksMap = new Map<number, number[]>();

// SVELTE STORES
// Main stores (now contain ALL items but as lightweight metadata)
export const tracks = writable<Track[]>([]);

// Album store
export const albums = writable<Album[]>([]);

// Artist store
export const artists = writable<Artist[]>([]);

// Playlist store
export const playlists = writable<Playlist[]>([]);

// track count per playlist, keyed by playlist id
// shared source every component (Sidebar, PlaylistView grid etc)
// populated in bulk by loadPlaylists 
// mutations that add/remove/move a single track should call adjustPlaylistTrackCount
// directly instead of re fetching everything
export const playlistTrackCounts = writable<Record<number, number>>({});

/**
 * fetch track counts for every playlist currently in the playlists store
 * called once from loadPlaylists
 * don't call after every single track mutation
 * use adjustPlaylistTrackCount for that instead
 *
 * skipped entirely when the set of playlist ids
 * hasn't changed since the last successful fetch (e.g. a rename or a
 * playlist-metadata-only reload)
 * any real track mutation goes through adjustPlaylistTrackCount instead
 *
 * generation token guards against a slower call finishing after a
 * newer one (or after adjustPlaylistTrackCount/setPlaylistTrackCount
 * landed while this was in flight) and clobbering fresher state
 */
let _trackCountsGeneration = 0;
let _lastCountedPlaylistIds = '';
async function loadPlaylistTrackCounts(playlistList: Playlist[]): Promise<void> {
    const ids = playlistList.map(p => p.id).sort((a, b) => a - b);
    const idsKey = ids.join(',');
    if (idsKey === _lastCountedPlaylistIds) return;

    const generation = ++_trackCountsGeneration;
    let fetched: Record<number, number>;
    try {
        fetched = await getPlaylistTrackCounts(ids);
    } catch (error) {
        console.error('[Library] Failed to get playlist track counts:', error);
        return;
    }
    // a newer call started (or finished) while we were fetching =>
    // don't stomp on more recent state with this stale result
    if (generation !== _trackCountsGeneration) return;

    // playlists absent from the response have zero tracks
    const counts: Record<number, number> = {};
    for (const id of ids) counts[id] = fetched[id] ?? 0;

    _lastCountedPlaylistIds = idsKey;
    playlistTrackCounts.set(counts);
}

/**
 * adjust a playlist's track count in memory, no refetch
 * call this after a backend mutation succeeds (add/remove/move a track)
 * so every subscriber (sidebar etc) updates instantly
 */
export function adjustPlaylistTrackCount(playlistId: number, delta: number): void {
    playlistTrackCounts.update(counts => ({
        ...counts,
        [playlistId]: Math.max(0, (counts[playlistId] ?? 0) + delta),
    }));
}

/**
 * set a playlist's track count to an exact value in memory, no refetch
 * use when a new playlist is created or a bulk operation lands
 */
export function setPlaylistTrackCount(playlistId: number, count: number): void {
    playlistTrackCounts.update(counts => ({ ...counts, [playlistId]: count }));
}

// Map of playlistId . tracks pending UI insertion after a drag-drop.
// arrive before the reactive in PlaylistDetail drains them.
export const playlistPendingTracks = writable<Record<number, Track[]>>({});

export function pushPendingTrack(playlistId: number, track: Track): void {
    playlistPendingTracks.update(map => {
        const existing = map[playlistId] ?? [];
        return { ...map, [playlistId]: [...existing, track] };
    });
}

export function drainPendingTracks(playlistId: number): Track[] {
    let drained: Track[] = [];
    playlistPendingTracks.update(map => {
        drained = map[playlistId] ?? [];
        const { [playlistId]: _, ...rest } = map;
        return rest;
    });
    return drained;
}

// Loading state
export const isLoading = writable(false);

// Error state
export const lastError = writable<string | null>(null);

// Counts (derived from metadata cache, not array length)
let totalTrackCount = 0;
let totalAlbumCount = 0;
let totalArtistCount = 0;

export const trackCount = writable(0);
export const albumCount = writable(0);
export const artistCount = writable(0);

// HELPER FUNCTIONS
/**
 * Strip heavy data from track (remove base64 album art)
 */
function stripTrackHeavyData(track: Track): TrackMetadata {
    const { track_cover, ...metadata } = track;
    return metadata;
}

/**
 * Strip heavy data from album
 */
function stripAlbumHeavyData(album: Album): AlbumMetadata {
    const { art_data, ...metadata } = album;
    return {
        ...metadata,
        has_art: !!art_data,
    };
}

/**
 * Reconstruct track from metadata + cached heavy data
 */
function reconstructTrack(metadata: TrackMetadata): Track {
    const track_cover = trackCoverCache.get(metadata.id) || null;

    return {
        ...metadata,
        track_cover,
    } as Track;
}

/**
 * Reconstruct album from metadata + cached art
 */
function reconstructAlbum(metadata: AlbumMetadata): Album {
    const art_data = albumArtCache.get(metadata.id) || null;

    return {
        ...metadata,
        art_data,
    } as Album;
}

// ingestTracks — caches metadata, populates maps
// returns lightweight Track[] to push into the store.
// Called by loadLibrary (initial batch), loadMoreTracks (pagination),
// and can be called by the progressive scan too.
function ingestTracks(incoming: Track[]): Track[] {
    const lightweight: Track[] = [];

    incoming.forEach(track => {
        // Cache metadata
        const metadata = stripTrackHeavyData(track);
        trackMetadataCache.set(track.id, metadata);

        // Priority 1: Use filesystem path (fastest, no JS overhead)
        if (track.track_cover_path) {
            const oldUrl = trackCoverCache.get(track.id);
            if (oldUrl && oldUrl.startsWith('blob:')) {
                revokeBlobUrl(oldUrl);
            }
            const url = convertFileSrc(track.track_cover_path);
            trackCoverCache.set(track.id, url);
            rawTrackCoverMap.delete(track.id);
        }
        // Priority 2: Use base64 (fallback, expensive)
        else if (track.track_cover) {
            const fingerprint = `${track.track_cover.length}:${track.track_cover.slice(0, 16)}`;
            const currentRaw = rawTrackCoverMap.get(track.id);
            if (currentRaw !== fingerprint || !trackCoverCache.has(track.id)) {
                const oldUrl = trackCoverCache.get(track.id);
                if (oldUrl && oldUrl.startsWith('blob:')) {
                    revokeBlobUrl(oldUrl);
                }
                const blobUrl = convertBase64ToBlobUrl(track.track_cover);
                trackCoverCache.set(track.id, blobUrl);
                rawTrackCoverMap.set(track.id, fingerprint);
            }
        }

        // Build bidirectional album ↔ track mapping (deduplicated)
        if (track.album_id) {
            trackToAlbumMap.set(track.id, track.album_id);

            let list = albumToTracksMap.get(track.album_id);
            if (!list) {
                list = [];
                albumToTracksMap.set(track.album_id, list);
            }
            if (!list.includes(track.id)) {
                list.push(track.id);
            }
        }

        // Lightweight copy for the store 
        lightweight.push({
            ...metadata,
            track_cover: null,
        } as Track);
    });

    return lightweight;
}


/**
 * Add a single track to the library (handles metadata caching and store update)
 */
export function addTrackToLibrary(track: Track): void {
    const [lightweight] = ingestTracks([track]);

    let isNew = false;
    // Update store
    tracks.update(current => {
        // Find if track already exists (by ID)
        const index = current.findIndex(t => t.id === track.id);
        if (index >= 0) {
            const updated = [...current];
            updated[index] = lightweight;
            return updated;
        }
        isNew = true;
        // Prepend new tracks to the top so they are visible immediately
        return [lightweight, ...current];
    });

    // Update count if it was new
    if (isNew) {
        trackCount.update(n => n + 1);
    }
}

/**
 * Add a single external/discovered track to all in-memory stores.
 * Updates tracks, albums, artists stores, caches cover art, and maintains relations.
 */
export function addExternalTrackToLibrary(track: Track): void {
    // 1. Add track to tracks store and caches
    addTrackToLibrary(track);

    // 2. Cache cover for track and album if available
    if (track.cover_url) {
        trackCoverCache.set(track.id, track.cover_url);
        if (track.album_id) {
            albumArtCache.set(track.album_id, track.cover_url);
        }
    }

    // 3. Upsert album if we have an album_id and album name
    if (track.album_id && track.album) {
        let isNewAlbum = false;
        albums.update(current => {
            const exists = current.some(a => a.id === track.album_id);
            if (exists) return current;
            isNewAlbum = true;
            const newAlbum: Album = {
                id: track.album_id!,
                name: track.album!,
                artist: track.artist || null,
                art_data: null,
                art_path: null,
                artists: track.artists ?? (track.artist ? [track.artist] : []),
            };
            const meta = stripAlbumHeavyData(newAlbum);
            albumMetadataCache.set(track.album_id!, meta);
            return [...current, newAlbum];
        });
        if (isNewAlbum) {
            albumCount.update(n => n + 1);
        }

        // Keep bidirectional maps in sync
        trackToAlbumMap.set(track.id, track.album_id);
        if (!albumToTracksMap.has(track.album_id)) {
            albumToTracksMap.set(track.album_id, []);
        }
        const tList = albumToTracksMap.get(track.album_id)!;
        if (!tList.includes(track.id)) {
            tList.push(track.id);
        }
    }

    // 4. Upsert artist in artists store
    if (track.artist) {
        artists.update(current => {
            const idx = current.findIndex(
                a => a.name.toLowerCase() === track.artist!.toLowerCase()
            );
            if (idx >= 0) {
                const updated = [...current];
                const existing = updated[idx];
                updated[idx] = {
                    ...existing,
                    track_count: existing.track_count + 1,
                    album_count: track.album_id
                        ? Math.max(existing.album_count, 1)
                        : existing.album_count,
                };
                return updated;
            }
            artistCount.update(n => n + 1);
            return [...current, {
                name: track.artist!,
                track_count: 1,
                album_count: track.album_id ? 1 : 0,
            }];
        });
    }
}


/**
 * Update a track's cover URL in the library (metadata, cache, and store)
 */
export function updateTrackCover(trackId: number, coverUrl: string): void {
    // 1. Update metadata cache
    const metadata = trackMetadataCache.get(trackId);
    if (metadata) {
        trackMetadataCache.set(trackId, {
            ...metadata,
            cover_url: coverUrl
        });
    }

    // 2. Update track cover cache (blob URL or external URL)
    trackCoverCache.set(trackId, coverUrl);

    // 3. Update reactive store
    tracks.update(current => {
        const index = current.findIndex(t => t.id === trackId);
        if (index >= 0) {
            const updated = [...current];
            updated[index] = {
                ...updated[index],
                cover_url: coverUrl,
                track_cover: null // Ensure we don't use old embedded cover if it exists
            } as Track;
            return updated;
        }
        return current;
    });

    // 4. Clear full track cache to force reconstruction
    fullTrackCache.delete(trackId);
}

/**
 * Update a track's local cover file path in the library (metadata, cache, and store)
 */
export function updateTrackCoverPath(trackId: number, coverPath: string): void {
    const metadata = trackMetadataCache.get(trackId);
    if (metadata) {
        trackMetadataCache.set(trackId, {
            ...metadata,
            track_cover_path: coverPath
        });
    }

    tracks.update(current => {
        const index = current.findIndex(t => t.id === trackId);
        if (index >= 0) {
            const updated = [...current];
            updated[index] = {
                ...updated[index],
                track_cover_path: coverPath
            } as Track;
            return updated;
        }
        return current;
    });

    fullTrackCache.delete(trackId);
}


/**
 * drop fetched covers for the given tracks from every frontend cache and the library store
 * call after the backend has cleared them (clearFetchedCovers)
 * the tracks involved have no cover of their own, so whatever sits in trackCoverCache for them is the fetched URL
 * loadLibrary() does not evict trackCoverCache, which is why this is needed
 */
export function purgeFetchedCovers(trackIds: number[]): void {
    if (trackIds.length === 0) return;
    const idSet = new Set(trackIds);

    for (const id of trackIds) {
        const metadata = trackMetadataCache.get(id);
        if (metadata) {
            trackMetadataCache.set(id, { ...metadata, cover_url: null });
        }
        trackCoverCache.delete(id);
        fullTrackCache.delete(id);
    }

    tracks.update(current =>
        current.map(t => (idSet.has(t.id) ? ({ ...t, cover_url: null } as Track) : t))
    );

    // make every cover surface re-resolve
    notifyCoverChange();
}

// ingestAlbums — caches album metadata and album art separately
// Returns lightweight Album[] for the store
function ingestAlbums(incoming: Album[]): Album[] {
    const lightweight: Album[] = [];

    incoming.forEach(album => {
        const metadata = stripAlbumHeavyData(album);
        albumMetadataCache.set(album.id, metadata);

        if (album.art_path) {
            const url = convertFileSrc(album.art_path);
            albumArtCache.set(album.id, url);
        } else if (album.art_data) {
            const blobUrl = convertBase64ToBlobUrl(album.art_data);
            albumArtCache.set(album.id, blobUrl);
        }

        lightweight.push({
            ...metadata,
            art_data: null,
        } as Album);
    });

    return lightweight;
}

// DATA ACCESS APIS (for components)
/**
 * Get full track with heavy data (for playback)
 * @param trackId - The track ID
 * @param preferBase64 - If true, converts blob URLs back to base64 data URIs (for plugins/exports)
 */
export async function getFullTrack(trackId: number, preferBase64: boolean = false): Promise<Track | null> {
    // Check full cache first (but only if not requesting base64)
    if (!preferBase64) {
        const cached = fullTrackCache.get(trackId);
        if (cached) return cached;
    }

    // Reconstruct from metadata + caches
    const metadata = trackMetadataCache.get(trackId);
    if (!metadata) return null;

    let track = reconstructTrack(metadata);

    // Convert blob URL to base64 data URI if requested
    if (preferBase64 && track.track_cover && track.track_cover.startsWith('blob:')) {
        try {
            const response = await fetch(track.track_cover);
            const blob = await response.blob();
            const dataUri = await new Promise<string>((resolve, reject) => {
                const reader = new FileReader();
                reader.onloadend = () => resolve(reader.result as string);
                reader.onerror = reject;
                reader.readAsDataURL(blob);
            });
            track = { ...track, track_cover: dataUri };
        } catch (error) {
            console.error('[Library] Failed to convert blob URL to data URI:', error);
            // Keep the blob URL as fallback
        }
    }

    // Only cache if not base64 version (to avoid caching duplicates)
    if (!preferBase64) {
        fullTrackCache.set(trackId, track);
    }

    return track;
}

/**
 * Synchronously get a track from memory caches (O(1))
 * Does NOT fetch from disk or network.
 */
export function getTrackByIdSync(trackId: number): Track | null {
    // Check full cache first
    const cached = fullTrackCache.get(trackId);
    if (cached) return cached;

    // Check metadata cache
    const metadata = trackMetadataCache.get(trackId);
    if (!metadata) return null;

    return reconstructTrack(metadata);
}

/**
 * Get full album with art data
 */
export function getFullAlbum(albumId: number): Album | null {
    // Check full cache first
    const cached = fullAlbumCache.get(albumId);
    if (cached) return cached;

    // Reconstruct from metadata + art cache
    const metadata = albumMetadataCache.get(albumId);
    if (!metadata) return null;

    const album = reconstructAlbum(metadata);
    fullAlbumCache.set(albumId, album);
    return album;
}

/**
 * Get track cover art (for TrackList)
 */
export function getTrackCover(trackId: number): string | null {
    // Priority: Custom artwork -> trackCoverCache
    const custom = getCustomArtworkSync(get(customArtworks), 'track', trackId);
    if (custom) return custom;

    return trackCoverCache.get(trackId) || null;
}

/**
 * Get album art (for AlbumGrid)
 */
export function getAlbumArt(albumId: number): string | null {
    // Priority: Custom artwork -> albumArtCache
    const custom = getCustomArtworkSync(get(customArtworks), 'album', albumId);
    if (custom) return custom;

    return albumArtCache.get(albumId) || null;
}

/** the minimum a track needs for cover resolution (satisfied by Track and TrackMetadata) */
export type CoverTrackLike = Pick<Track, 'id'> &
    Partial<Pick<Track, 'album_id' | 'track_cover_path' | 'track_cover' | 'cover_url'>>;

/**
 * single source for deciding "which cover does this track show"
 * every UI surface (lists, players, queue, search, media session, ...) must go through here
 *
 * priority:
 *   1. custom track artwork (user override)
 *   2. custom album artwork (user override)
 *   3. track's own cover (file path -> base64 -> cached/blob)
 *   4. external / fetched cover URL
 *   5. album art (cache first, then the optional 'album' object for callers that already hold it)
 *
 * reads the stores synchronously via get()
 * a Svelte caller should reference $customArtworks in its reactive statement to re-render
 */
export function resolveTrackCover(track: CoverTrackLike | null | undefined, album?: Album | null): string | null {
    if (!track) return null;

    const customs = get(customArtworks);

    // 1. Custom track artwork
    const customTrack = getCustomArtworkSync(customs, 'track', track.id);
    if (customTrack) return customTrack;

    // 2. custom album artwork
    if (track.album_id) {
        const customAlbum = getCustomArtworkSync(customs, 'album', track.album_id);
        if (customAlbum) return customAlbum;
    }

    // 3. track's own cover
    if (track.track_cover_path) return convertFileSrc(track.track_cover_path);
    if (track.track_cover) return getAlbumArtSrc(track.track_cover, false);
    const cachedTrackCover = trackCoverCache.get(track.id);
    if (cachedTrackCover) return cachedTrackCover;

    // 4. external / fetched cover URL (resolve `subsonic-cover://` safely without tokens in DB)
    if (track.cover_url) {
        if (track.cover_url.startsWith('subsonic-cover://')) {
            const subCov = resolveSubsonicCoverUri(track.cover_url, track.album_id);
            if (subCov) return subCov;
        } else {
            return track.cover_url;
        }
    }

    // 5. album art
    if (track.album_id) {
        const cachedAlbumArt = albumArtCache.get(track.album_id);
        if (cachedAlbumArt) return cachedAlbumArt;
    }
    if (album) return getAlbumCoverSrc(album) ?? (album.art_data ? getAlbumArtSrc(album.art_data) : null);

    return null;
}

/**
 * get album cover for a track by id
 * (cache-backed wrapper around resolveTrackCover)
 */
export function getTrackAlbumCover(trackId: number): string | null {
    const metadata = trackMetadataCache.get(trackId);
    if (!metadata) return null;
    return resolveTrackCover(metadata);
}

// Priority: album art cache → album metadata art_path → first track cover
export function getAlbumCoverFromTracks(albumId: number): string | null {
    // Priority 0: Custom album artwork
    const customAlbum = getCustomArtworkSync(get(customArtworks), 'album', albumId);
    if (customAlbum) return customAlbum;

    // Priority 1: albumArtCache (now populated by ingestAlbums)
    const cachedArt = albumArtCache.get(albumId);
    if (cachedArt) return cachedArt;

    // Priority 2: track cover fallback for mid-scan state
    const trackIds = albumToTracksMap.get(albumId);
    if (!trackIds || trackIds.length === 0) return null;

    // Find first track with cover
    for (const trackId of trackIds) {
        const cover = getTrackAlbumCover(trackId);
        if (cover) return cover;
    }

    return null;
}

/**
 * Batch get tracks (for player queue, etc.)
 * @param trackIds - Array of track IDs
 * @param preferBase64 - If true, returns tracks with base64 data URIs instead of blob URLs
 */
export async function getFullTracks(trackIds: number[], preferBase64: boolean = false): Promise<Track[]> {
    const tracks = await Promise.all(
        trackIds.map(id => getFullTrack(id, preferBase64))
    );
    return tracks.filter((t): t is Track => t !== null);
}

// LOADING FUNCTIONS
/**
 * Load library: artists in full, first paginated batch of tracks and albums.
 * Additional items arrive via loadMoreTracks() and loadMoreAlbums().
 */
export async function loadLibrary(): Promise<void> {
    isLoading.set(true);
    lastError.set(null);

    try {
        console.time('[Library] IPC load initial');
        const [summary, initialTracks, initialAlbums] = await Promise.all([
            getLibrarySummary(),
            getTracksPaginated(CACHE_CONFIG.TRACK_BATCH_SIZE, 0),
            getAlbumsPaginated(CACHE_CONFIG.TRACK_BATCH_SIZE, 0)  // Paginated albums
        ]);

        console.timeEnd('[Library] IPC load initial');

        totalTrackCount = summary.track_count;
        totalAlbumCount = summary.album_count;
        totalArtistCount = summary.artists.length;

        trackCount.set(totalTrackCount);
        albumCount.set(totalAlbumCount);
        artistCount.set(totalArtistCount);

        // tracks (first batch)
        const lightTracks = ingestTracks(initialTracks);

        // albums (first batch)
        const lightAlbums = ingestAlbums(initialAlbums);

        // commit to stores
        albums.set(lightAlbums);
        artists.set(summary.artists);
        tracks.set(lightTracks);

    } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        lastError.set(message);
        console.error('[Library] Failed to load library:', error);
    } finally {
        isLoading.set(false);
    }
}

/**
 * Load next paginated batch of tracks and append to the store.
 * Returns true if new tracks were appended, false if already at the end.
 */
export async function loadMoreTracks(): Promise<boolean> {
    if (get(isLoading)) return false;

    const currentTracks = get(tracks);
    const offset = currentTracks.length;

    // If we've already loaded everything, don't bother
    if (offset >= get(trackCount) && get(trackCount) > 0) return false;

    isLoading.set(true);
    try {
        const newTracks = await getTracksPaginated(CACHE_CONFIG.TRACK_BATCH_SIZE, offset);
        if (newTracks.length === 0) return false;

        // Same ingestion path as loadLibrary -caches + maps stay consistent
        const lightTracks = ingestTracks(newTracks);
        tracks.update(current => [...current, ...lightTracks]);
        return true;
    } catch (error) {
        console.error('[Library] Failed to load more tracks:', error);
        return false;
    } finally {
        isLoading.set(false);
    }
}

/**
 * Load next paginated batch of albums and append to the store.
 * Returns true if new albums were appended, false if already at the end.
 */
export async function loadMoreAlbums(): Promise<boolean> {
    if (get(isLoading)) return false;

    const currentAlbums = get(albums);
    const offset = currentAlbums.length;

    // Already have everything
    if (offset >= get(albumCount) && get(albumCount) > 0) return false;

    isLoading.set(true);
    try {
        const newAlbums = await getAlbumsPaginated(CACHE_CONFIG.TRACK_BATCH_SIZE, offset);
        if (newAlbums.length === 0) return false;

        // Same ingestion path as loadLibrary -caches + maps
        const lightAlbums = ingestAlbums(newAlbums);
        albums.update(current => [...current, ...lightAlbums]);
        return true;
    } catch (error) {
        console.error('[Library] Failed to load more albums:', error);
        return false;
    } finally {
        isLoading.set(false);
    }
}

let _loadingAllTracks = false;
/**
 * Ensure every paginated track batch is loaded in memory so client-side sorting
 * covers the entire library (local + synced Subsonic/plugin tracks), not only page 1.
 */
export async function loadAllTracks(): Promise<void> {
    if (_loadingAllTracks) return;
    const total = get(trackCount);
    if (total <= 0 || get(tracks).length >= total) return;
    _loadingAllTracks = true;
    try {
        while (get(tracks).length < get(trackCount)) {
            const loaded = await loadMoreTracks();
            if (!loaded) break;
        }
    } finally {
        _loadingAllTracks = false;
    }
}

let _loadingAllAlbums = false;
/**
 * Ensure every paginated album batch is loaded in memory before sorting the full Albums grid.
 */
export async function loadAllAlbums(): Promise<void> {
    if (_loadingAllAlbums) return;
    const total = get(albumCount);
    if (total <= 0 || get(albums).length >= total) return;
    _loadingAllAlbums = true;
    try {
        while (get(albums).length < get(albumCount)) {
            const loaded = await loadMoreAlbums();
            if (!loaded) break;
        }
    } finally {
        _loadingAllAlbums = false;
    }
}

/**
 * Search library using backend FTS5.
 * Replaces the tracks store with search results (does not affect pagination state).
 */
export async function searchInLibrary(query: string): Promise<void> {
    if (!query || query.trim().length < 2) {
        // Cleared. reload the normal paginated view
        loadLibrary();
        return;
    }

    isLoading.set(true);
    try {
        const results = await searchLibrary(query, 100, 0);
        // Search results go through the same ingestion
        const lightResults = ingestTracks(results.tracks);
        tracks.set(lightResults);
        // trackCount intentionally not updated. pagination logic uses it for
        // "have we loaded everything?" checks which don't apply during search.
    } catch (error) {
        console.error('[Library] Search failed:', error);
    } finally {
        isLoading.set(false);
    }
}

/**
 * Ingest a progressive scan batch
 * Appends the new tracks to the store 
 */
export function ingestScanBatch(event: ScanBatchEvent): void {
    const lightTracks = ingestTracks(event.tracks);
    tracks.update(current => [...current, ...lightTracks]);

    // Update the running total so the UI can show progress
    trackCount.set(event.progress.total);
}

/**
 * merge tracks touched by the live watcher / startup reconciliation pass into the library store
 * a watcher batch's progress.total is only that batch's own size, not the library's total
 * so trackCount is recomputed from the merged store instead of taken from the event
 * also dedupes: a watcher batch can update a track that's already in the store
 */
export function ingestWatcherBatch(event: ScanBatchEvent): void {
    if (event.tracks.length === 0) return;

    const lightTracks = ingestTracks(event.tracks);
    const incomingIds = new Set(lightTracks.map(t => t.id));

    tracks.update(existing => {
        const deduped = existing.filter(t => !incomingIds.has(t.id));
        return [...deduped, ...lightTracks];
    });

    if (event.progress.tracks_added > 0) {
        trackCount.update(c => c + event.progress.tracks_added);
    }
}

/**
 * remove tracks (by id)
 * that the live watcher / startup reconciliation pass determined are gone from disk
 */
export function removeTracksByIds(ids: number[]): void {
    if (ids.length === 0) return;
    const idSet = new Set(ids);

    for (const id of ids) {
        trackMetadataCache.delete(id);
        const cover = trackCoverCache.get(id);
        if (cover && cover.startsWith('blob:')) revokeBlobUrl(cover);
        trackCoverCache.delete(id);
        rawTrackCoverMap.delete(id);
        fullTrackCache.delete(id);
        const albumId = trackToAlbumMap.get(id);
        if (albumId !== undefined) {
            trackToAlbumMap.delete(id);
            const albumTracks = albumToTracksMap.get(albumId);
            if (albumTracks) {
                const filtered = albumTracks.filter(tid => !idSet.has(tid));
                if (filtered.length === 0) albumToTracksMap.delete(albumId);
                else albumToTracksMap.set(albumId, filtered);
            }
        }
    }

    tracks.update(existing => {
        return existing.filter(t => !idSet.has(t.id));
    });

    trackCount.update(c => Math.max(0, c - ids.length));
}

export function updateTrackDurationInMemory(trackId: number, durationSecs: number): void {
    tracks.update(existing => {
        const idx = existing.findIndex(t => t.id === trackId);
        if (idx === -1 || existing[idx].duration === durationSecs) return existing;
        const copy = existing.slice();
        copy[idx] = { ...copy[idx], duration: durationSecs };
        return copy;
    });
}

export function updateTrackAudioInfoInMemory(
    trackId: number,
    format?: string | null,
    bitrate?: number | null,
): void {
    tracks.update(existing => {
        const idx = existing.findIndex(t => t.id === trackId);
        if (idx === -1) return existing;
        const cur = existing[idx];
        const nextFormat = cur.format || format || cur.format;
        const nextBitrate = cur.bitrate || bitrate || cur.bitrate;
        if (nextFormat === cur.format && nextBitrate === cur.bitrate) return existing;
        const copy = existing.slice();
        copy[idx] = { ...cur, format: nextFormat, bitrate: nextBitrate };
        return copy;
    });
}

/**
 * Load only albums and artists (tracks already populated).
 */
export async function loadAlbumsAndArtists(): Promise<void> {
    try {
        const library = await getLibrary();

        // Use ingestAlbums to cache album art
        const lightAlbums = ingestAlbums(library.albums);

        albums.set(lightAlbums);
        albumCount.set(library.albums.length);

        artists.set(library.artists);
        artistCount.set(library.artists.length);
    } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        lastError.set(message);
        console.error('[Library] Failed to load albums/artists:', error);
    }
}

// PLAYLISTS
export async function loadPlaylists(): Promise<void> {
    try {
        const playlistList = await getPlaylists();
        playlists.set(playlistList);
        // fire and forget 
        // counts arrive slightly after the list itself
        loadPlaylistTrackCounts(playlistList);
    } catch (error) {
        console.error('Failed to load playlists:', error);
    }
}

// REFRESH & CLEAR
export async function refreshAll(): Promise<void> {
    await Promise.all([loadLibrary(), loadPlaylists()]);
}

// Clear library data (for cache clearing)
export async function clearLibrary(): Promise<void> {
    tracks.set([]);
    albums.set([]);
    artists.set([]);
    playlists.set([]);
    playlistTrackCounts.set({});
    _lastCountedPlaylistIds = '';
    lastError.set(null);

    // Revoke all blob URLs before clearing caches
    createdBlobUrls.forEach(url => {
        try {
            URL.revokeObjectURL(url);
        } catch (e) {
            // already revoked, ignore
        }
    });
    createdBlobUrls.clear();

    // Clear all caches (will trigger onEvict callbacks which also revoke)
    trackMetadataCache.clear();
    albumMetadataCache.clear();
    albumArtCache.clear();  // Triggers revokeBlobUrl via onEvict
    trackCoverCache.clear(); // Triggers revokeBlobUrl via onEvict
    fullTrackCache.clear();
    fullAlbumCache.clear();
    trackToAlbumMap.clear();
    albumToTracksMap.clear();

    totalTrackCount = 0;
    totalAlbumCount = 0;
    totalArtistCount = 0;

    trackCount.set(0);
    albumCount.set(0);
    artistCount.set(0);
}

// Blob URL lifecycle is managed by LRU onEvict callbacks and clearLibrary().
// No periodic cleanup interval needed — eviction is O(1) at set() time.
export function startBlobUrlCleanup(): void { /* ponytail: stub kept for API compat */ }
export function stopBlobUrlCleanup(): void { /* ponytail: stub kept for API compat */ }

/**
 * Patch a single updated track in-place across the reactive tracks store and caches
 * for instant UI updates (e.g. rating changes, tag edits, single-track reload).
 */
export function patchTrackInStore(updatedTrack: Track): void {
    trackMetadataCache.set(updatedTrack.id, {
        ...trackMetadataCache.get(updatedTrack.id),
        ...updatedTrack,
    });
    if (fullTrackCache.has(updatedTrack.id)) {
        fullTrackCache.set(updatedTrack.id, {
            ...fullTrackCache.get(updatedTrack.id)!,
            ...updatedTrack,
        });
    }
    tracks.update((list) => {
        const idx = list.findIndex((t) => t.id === updatedTrack.id);
        if (idx === -1) return list;
        const next = list.slice();
        next[idx] = { ...list[idx], ...updatedTrack };
        return next;
    });
}

/**
 * Resolve an album's display artist, falling back from album.artist -> album.artists ->
 * matching track artist (O(1) via albumToTracksMap when allTracks is omitted) -> fallback.
 */
export function resolveAlbumArtist(album: Album, allTracks?: Track[], fallback = ''): string {
    if (album.artist && album.artist.trim()) return album.artist.trim();
    if (album.artists && album.artists.length > 0) {
        const joined = album.artists.map((s) => s.trim()).filter(Boolean).join(', ');
        if (joined) return joined;
    }
    if (allTracks) {
        const sampleTrack = allTracks.find(
            (t) =>
                t.album_id === album.id &&
                ((t.artist && t.artist.trim()) || (t.artists && t.artists.length > 0)),
        );
        if (sampleTrack?.artist?.trim()) return sampleTrack.artist.trim();
        if (sampleTrack?.artists && sampleTrack.artists.length > 0) {
            const joined = sampleTrack.artists.map((s) => s.trim()).filter(Boolean).join(', ');
            if (joined) return joined;
        }
    } else {
        const trackIds = albumToTracksMap.get(album.id);
        if (trackIds) {
            for (const tid of trackIds) {
                const t = trackMetadataCache.get(tid);
                if (t?.artist?.trim()) return t.artist.trim();
                if (t?.artists && t.artists.length > 0) {
                    const joined = t.artists.map((s) => s.trim()).filter(Boolean).join(', ');
                    if (joined) return joined;
                }
            }
        }
    }
    return fallback;
}

// CACHE STATS
export function getCacheStats() {
    return {
        metadata: {
            tracks: trackMetadataCache.size,
            albums: albumMetadataCache.size,
        },
        heavyData: {
            albumArt: albumArtCache.size,
            trackCovers: trackCoverCache.size,
        },
        fullObjects: {
            tracks: fullTrackCache.size,
            albums: fullAlbumCache.size,
        },
        mappings: {
            trackToAlbum: trackToAlbumMap.size,
            albumToTracks: albumToTracksMap.size,
        },
        blobUrls: {
            tracked: createdBlobUrls.size,
        },
        totals: {
            tracks: totalTrackCount,
            albums: totalAlbumCount,
            artists: totalArtistCount,
        },
    };
}