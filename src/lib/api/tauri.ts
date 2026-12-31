// Tauri API bindings for Rlist

// Check if we're running in Tauri environment
export function isTauri(): boolean {
    return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

// Check if running on Android
export function isAndroid(): boolean {
    return typeof navigator !== 'undefined' && /android/i.test(navigator.userAgent);
}

// Check if running on iOS / iPadOS
export function isIOS(): boolean {
    if (typeof navigator === 'undefined') return false;
    const ua = navigator.userAgent;
    if (/iphone|ipad|ipod/i.test(ua)) return true;
    // iPadOS 13+ reports Macintosh in UA with multi-touch support
    return navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1;
}

// =============================================================================
// LINUX PLATFORM DETECTION
// =============================================================================
// WebKitGTK on Linux has issues with asset:// protocol for media playback.
// We detect Linux and use file:// URLs instead for audio sources.
// =============================================================================
let isLinuxPlatform: boolean | null = null;
let isWindowsPlatform: boolean | null = null;

async function detectLinux(): Promise<boolean> {
    if (isLinuxPlatform !== null) return isLinuxPlatform;

    if (!isTauri()) {
        isLinuxPlatform = false;
        return false;
    }

    try {
        const { platform } = await import('@tauri-apps/plugin-os');
        const os = await platform();
        isLinuxPlatform = os === 'linux';
    } catch {
        // Fallback to navigator.platform
        isLinuxPlatform = typeof navigator !== 'undefined' &&
            navigator.platform.toLowerCase().includes('linux');
    }
    return isLinuxPlatform;
}

async function detectWindows(): Promise<boolean> {
    if (isWindowsPlatform !== null) return isWindowsPlatform;

    if (!isTauri()) {
        isWindowsPlatform = false;
        return false;
    }

    try {
        const { platform } = await import('@tauri-apps/plugin-os');
        const os = await platform();
        isWindowsPlatform = os === 'windows';
    } catch {
        isWindowsPlatform = typeof navigator !== 'undefined' &&
            navigator.userAgent.toLowerCase().includes('windows');
    }
    return isWindowsPlatform;
}

export function isWindows(): boolean {
    if (isWindowsPlatform !== null) return isWindowsPlatform;
    return typeof navigator !== 'undefined' &&
        navigator.userAgent.toLowerCase().includes('windows');
}

// Initialize platform detection early - call this on app startup
export async function initPlatformDetection(): Promise<void> {
    await detectLinux();
    await detectWindows();
}

// getter for cached linux detection result
// returns false until initPlatformDetection has resolved at least once
// used to scope linux only workarounds (e.g. custom window resize handles)
export function getIsLinux(): boolean {
    return isLinuxPlatform === true;
}

export async function initWindowsThumbar(): Promise<boolean> {
    if (!isTauri()) return false;
    const onWindows = await detectWindows();
    if (!onWindows) return false;

    return await invoke<boolean>('windows_init_thumbar');
}

export async function updateWindowsThumbarState(isPlaying: boolean): Promise<void> {
    if (!isTauri()) return;
    const onWindows = await detectWindows();
    if (!onWindows) return;

    await invoke('windows_update_thumbar_state', { isPlaying });
}

// Dynamic imports to avoid SSR issues
let invokeFunc: typeof import('@tauri-apps/api/core').invoke | null = null;
let openFunc: typeof import('@tauri-apps/plugin-dialog').open | null = null;
let saveFunc: typeof import('@tauri-apps/plugin-dialog').save | null = null;
let convertFileSrcFunc: typeof import('@tauri-apps/api/core').convertFileSrc | null = null;
let listenFunc: typeof import('@tauri-apps/api/event').listen | null = null;

async function ensureTauriLoaded() {
    if (!isTauri()) {
        throw new Error('Not running in Tauri environment');
    }
    if (!invokeFunc) {
        const core = await import('@tauri-apps/api/core');
        invokeFunc = core.invoke;
        convertFileSrcFunc = core.convertFileSrc;
    }
    if (!openFunc) {
        const dialog = await import('@tauri-apps/plugin-dialog');
        openFunc = dialog.open;
        saveFunc = dialog.save;
    }
    if (!listenFunc) {
        const event = await import('@tauri-apps/api/event');
        listenFunc = event.listen;
    }
}

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
    await ensureTauriLoaded();
    try {
        const result = await invokeFunc!(cmd, args);
        return result as T;
    } catch (e) {
        console.error(`[Tauri] invoke ERROR: ${cmd}`, e);
        throw e;
    }
}

// Convert file path to asset:// URL for WebView
// Note: For audio on Linux, use getAudioSrc() which returns file:// URLs
export function convertFileSrc(filePath: string): string {
    if (!convertFileSrcFunc) {
        throw new Error('Tauri not loaded');
    }
    return convertFileSrcFunc(filePath);
}

// Event listener helper — used by the progressive scan pipeline
// to receive scan-batch-ready and scan-complete events
export async function listen<T>(event: string, handler: (event: { payload: T }) => void): Promise<() => void> {
    await ensureTauriLoaded();
    const unlisten = await listenFunc!(event, handler);
    return unlisten;
}

// Types
export interface Track {
    id: number;
    path: string;
    title: string | null;
    artist: string | null;
    /**
     * individual artist names split from (e.g. Dua Lipa & Drake =>
     * [Dua Lipa, Drake]), in original order
     * artist` is still the raw display string and is unaffected.
     * may be an empty array for data paths the backend hasn't wired up yet
     * see formatArtists in artists.ts
     */
    artists?: string[];
    album: string | null;
    track_number: number | null;
    duration: number | null;
    album_id: number | null;
    format: string | null;
    bitrate: number | null;
    cover_url?: string | null;  // For streaming services (Tidal, etc.)
    track_cover?: string | null; // old - Track's embedded cover (base64)
    track_cover_path?: string | null; // File path to cover image
    source_type?: string | null;  // 'local', 'tidal', 'url'
    external_id?: string | null;  // Source-specific ID
    local_src?: string | null; // Local file path for offline playback
    disc_number?: number | null;
    genre?: string | null;
    metadata_json?: string | null;
    date_added?: string | null;
}

export interface Album {
    id: number;
    name: string;
    artist: string | null;
    /**
     * individual album artist names split from artist, in original order
     * may be an empty array for data paths the backend hasn't wired up yet
     */
    artists?: string[];
    art_data?: string | null; // old - base64 album art
    art_path?: string | null; // File path to album art
    last_modified?: number | null;
}

export interface Artist {
    name: string;
    track_count: number;
    album_count: number;
    last_modified?: number | null;
}

export interface UserInfo {
    id: string;
    username: string;
    role: string;
    listenbrainz_token?: string | null;
}

export interface Playlist {
    id: number;
    name: string;
    created_at: string | null;
    folder_path?: string | null;
    cover_url?: string | null;
}

export interface Library {
    tracks: Track[];
    albums: Album[];
    artists: Artist[];
}

export interface ScanResult {
    tracks_added: number;
    tracks_updated: number;
    tracks_duplicates: number;
    tracks_failed: number;
    tracks_deleted: number;
    errors: string[];
}

// Progressive scan types
export interface ScanProgress {
    current: number;
    total: number;
    current_batch: number;
    batch_size: number;
    estimated_time_remaining_ms: number;
    tracks_added: number;
    tracks_updated: number;
    tracks_duplicates: number;
    tracks_failed: number;
}

export interface ScanBatchEvent {
    tracks: Track[];
    progress: ScanProgress;
}

export interface MigrationProgress {
    total: number;
    processed: number;
    tracks_migrated: number;
    albums_migrated: number;
    errors: string[];
}

export interface MergeCoverResult {
    covers_merged: number;
    space_saved_bytes: number;
    albums_processed: number;
    errors: string[];
}

// Library commands
export async function scanMusic(paths: string[]): Promise<ScanResult> {
    return await invoke('scan_music', { paths });
}

export async function addFolder(path: string): Promise<void> {
    return await invoke('add_folder', { path });
}

export async function setSingleMusicFolder(path: string): Promise<void> {
    return await invoke('set_single_music_folder', { path });
}

export async function rescanMusic(): Promise<ScanResult> {
    return await invoke('rescan_music');
}

/**
 * scan a single folder for new/updated/removed tracks
 *  safe to call repeatedly on a folder that
 * already has tracks in the db => existing tracks are updated
 * emits scan-batch-ready / scan-complete events
 */
export async function scanFolder(folderPath: string): Promise<ScanResult> {
    return await invoke('scan_folder', { folderPath });
}

/**
 * remove a registered music folder and delete all tracks under it
 * deletes from db , local files untouched
 * returns the number of tracks removed
 */
export async function removeFolder(path: string): Promise<number> {
    return await invoke('remove_folder', { path });
}

export async function getDefaultMusicDirs(): Promise<string[]> {
    return await invoke('get_default_music_dirs');
}

export async function getMusicFolders(): Promise<string[]> {
    return await invoke('get_music_folders');
}

export interface FolderChildEntry {
    name: string;
    key: string;
    path: string;
    fs_path: string;
    total_tracks: number;
    subfolder_count: number;
}

export interface FolderBreadcrumb {
    name: string;
    key: string;
    path: string;
    fs_path: string;
}

export interface FolderChildrenResult {
    valid_trail: string[];
    breadcrumbs: FolderBreadcrumb[];
    current_name: string;
    current_fs_path: string;
    subfolders: FolderChildEntry[];
    tracks: Track[];
    total_tracks: number;
    library_local_tracks: number;
    hidden_remote_count: number;
    downloaded_external_count: number;
    total_library_tracks: number;
}

export async function getFolderChildren(
    trail: string[],
    includeDownloaded = false,
): Promise<FolderChildrenResult> {
    return await invoke('get_folder_children', { trail, includeDownloaded });
}

export async function getFolderTracksRecursive(
    trail: string[],
    includeDownloaded = false,
): Promise<Track[]> {
    return await invoke('get_folder_tracks_recursive', { trail, includeDownloaded });
}

/** ordered artist name delimiter rules. index 0 = highest priority */
export interface ArtistSplitRules {
    delimiters: string[];
}

export type AlbumArtistMode = 'tag_if_present' | 'first_track';

export async function getArtistSplitRules(): Promise<ArtistSplitRules> {
    return await invoke('get_artist_split_rules');
}

/** saves new delimiter rules. call resplitAllArtists afterward to apply them to the existing library without a full rescan */
export async function setArtistSplitRules(rules: ArtistSplitRules): Promise<void> {
    return await invoke('set_artist_split_rules', { rules });
}

export async function getAlbumArtistMode(): Promise<AlbumArtistMode> {
    return await invoke('get_album_artist_mode');
}

/** existing albums keep whatever artist was assigned at scan time, rescan to reapply this mode to them */
export async function setAlbumArtistMode(mode: AlbumArtistMode): Promise<void> {
    return await invoke('set_album_artist_mode', { mode });
}

/** re derives track_artists for the whole library using the currently active split rules
 * returns the number of tracks re derived */
export async function resplitAllArtists(): Promise<number> {
    return await invoke('resplit_all_artists');
}

export interface LibrarySummary {
    track_count: number;
    album_count: number;
    artists: Artist[];
}

export async function getLibrarySummary(): Promise<LibrarySummary> {
    return await invoke('get_library_summary');
}

export async function getLibrary(): Promise<Library> {
    return await invoke('get_library');
}

export async function getTracksPaginated(limit: number, offset: number): Promise<Track[]> {
    return await invoke('get_tracks_paginated', { limit, offset });
}

export async function getAlbumsPaginated(limit: number, offset: number): Promise<Album[]> {
    return await invoke<Album[]>("get_albums_paginated", { limit, offset });
}

export interface SearchResults {
    tracks: Track[];
    albums: Album[];
    artists: Artist[];
    playlists?: Playlist[]; // optional: local Tauri search returns it; custom-server search does not
}

export async function searchLibrary(query: string, limit: number, offset: number): Promise<SearchResults> {
    return await invoke('search_library', { query, limit, offset });
}

export async function getTracksByAlbum(albumId: number): Promise<Track[]> {
    return await invoke('get_tracks_by_album', { albumId });
}

export async function getTracksByArtist(artist: string): Promise<Track[]> {
    return await invoke('get_tracks_by_artist', { artist });
}

export async function getAlbum(albumId: number): Promise<Album | null> {
    return await invoke('get_album', { albumId });
}

export async function getAlbumsByArtist(artist: string): Promise<Album[]> {
    return await invoke('get_albums_by_artist', { artist });
}

export interface ExternalTrackInput {
    title: string;
    artist: string;
    album?: string;
    duration?: number;
    cover_url?: string;
    source_type: string;  // e.g., 'tidal', 'url'
    external_id: string;  // Source-specific ID
    format?: string;
    bitrate?: number;
    stream_url?: string;
    track_number?: number;
    disc_number?: number;
    musicbrainz_recording_id?: string;
    genre?: string;
    year?: string | number;
    metadata_json?: string;
}

export async function addExternalTrack(track: ExternalTrackInput): Promise<number> {
    return await invoke('add_external_track', { track });
}

export async function getTrackById(trackId: number): Promise<Track | null> {
    return await invoke('get_track_by_id', { trackId });
}

export async function updateTrackDuration(trackId: number, duration: number): Promise<void> {
    if (!isTauri()) return;
    await invoke('update_track_duration', { trackId, duration: Math.round(duration) });
}

export async function updateTrackAudioInfo(
    trackId: number,
    format?: string | null,
    bitrate?: number | null,
): Promise<void> {
    if (!isTauri()) return;
    await invoke('update_track_audio_info', {
        trackId,
        format: format ?? null,
        bitrate: bitrate != null ? Math.round(bitrate) : null,
    });
}

export async function deleteTrack(trackId: number, deleteFile: boolean = true): Promise<boolean> {
    return await invoke('delete_track', { trackId, deleteFile });
}

export async function deleteAlbum(albumId: number, deleteFiles: boolean = true): Promise<boolean> {
    return await invoke('delete_album', { albumId, deleteFiles });
}

export async function resetDatabase(): Promise<void> {
    return await invoke('reset_database');
}

// Cover Loading Commands

// Migrate all existing base64 covers to file-based storage
// This is a one-time thing that should be run after upgrading
export async function migrateCoversToFiles(): Promise<MigrationProgress> {
    return await invoke('migrate_covers_to_files');
}


// Get the file path for a single track's cover
// Returns null if no cover exists
export async function getTrackCoverPath(trackId: number): Promise<string | null> {
    return await invoke('get_track_cover_path', { trackId });
}

// Get cover paths for multiple tracks in a single batch operation
// Returns a map of trackId -> coverPath
export async function getBatchCoverPaths(trackIds: number[]): Promise<Record<number, string>> {
    return await invoke('get_batch_cover_paths', { trackIds });
}

export async function importAudioBytes(filename: string, base64Data: string, overwrite: boolean): Promise<Track | 'duplicate' | string> {
    try {
        return await invoke<Track>('import_audio_bytes', { filename, base64_data: base64Data, overwrite });
    } catch (e: any) {
        if (typeof e === 'string' && e === 'duplicate') return 'duplicate';
        return e?.toString?.() || 'error';
    }
}

// Get the file path for an album's art
// Returns null if no art exists
export async function getAlbumArtPath(albumId: number): Promise<string | null> {
    return await invoke('get_album_art_path', { albumId });
}

// Convert a file path to an asset URL for browser use
// (This is mostly handled on the frontend via convertFileSrc)
export async function getCoverAsAssetUrl(filePath: string): Promise<string> {
    return await invoke('get_cover_as_asset_url', { filePath });
}

// Preload covers for better performance
// Currently not used, but could implement backend caching in the future
export async function preloadCovers(trackIds: number[]): Promise<void> {
    return await invoke('preload_covers', { trackIds });
}

// Clean up orphaned cover files (covers without corresponding tracks/albums)
// Returns the number of files deleted
export async function cleanupOrphanedCoverFiles(): Promise<number> {
    return await invoke('cleanup_orphaned_cover_files');
}

/**
 * remove every cover that was auto-fetched online
 * (not covers from files, streaming services or ones the user set)
 * returns the ids of the tracks that were cleared
 */
export async function clearFetchedCovers(): Promise<number[]> {
    return await invoke('clear_fetched_covers');
}

// Clear all base64 cover data from the database after successful migration
// imp -Only run this after verifying all covers have been migrated
export async function clearBase64Covers(): Promise<number> {
    return await invoke('clear_base64_covers');
}

// Helper Functions for Cover Display
// Get the cover source URL for a track
// Handles both file paths and base64 data
// Priority: file path > base64 > null
export function getTrackCoverSrc(track: Track): string | null {
    // Priority 1: File path (new system)
    if (track.track_cover_path) {
        return convertFileSrc(track.track_cover_path);
    }

    // Priority 2: Base64 data - old
    if (track.track_cover) {
        return getAlbumArtSrc(track.track_cover, false);
    }

    // Priority 3: Cover URL (for streaming services)
    if (track.cover_url) {
        return track.cover_url;
    }

    return null;
}

// Get the album art source URL
// Handles both file paths and base64 data
// Priority: file path > base64 > null
export async function getCoverThumbnailsBatch(
    filePaths: string[],
    maxDim = 300,
): Promise<Record<string, string>> {
    if (filePaths.length === 0) return {};
    return await invoke('get_cover_thumbnails_batch', { filePaths, maxDim });
}

export function getAlbumCoverSrc(album: Album): string | null {
    // Priority 1: File path (new system)
    if (album.art_path) {
        return convertFileSrc(album.art_path);
    }

    // Priority 2: Base64 data - old
    if (album.art_data) {
        return getAlbumArtSrc(album.art_data, false);
    }

    return null;
}

/**
 * Convert album art data or path to a displayable URL
 * @param artDataOrPath - Either base64 string or file path
 * @param isPath - Whether the input is a file path (true) or base64 (false)
 */
export function getAlbumArtSrc(artDataOrPath: string | null, isPath: boolean = false): string | null {
    if (!artDataOrPath) return null;

    // If it's already a URL (HTTP, asset, blob, or data URI), return it as is
    if (artDataOrPath.startsWith('http') || 
        artDataOrPath.startsWith('asset:') || 
        artDataOrPath.startsWith('blob:') || 
        artDataOrPath.startsWith('data:')) {
        return artDataOrPath;
    }

    // If it's a file path, convert to asset URL
    if (isPath) {
        return convertFileSrc(artDataOrPath);
    }

    // Otherwise treat as base64
    // Detect image type from base64 header
    if (artDataOrPath.startsWith('/9j/')) {
        return `data:image/jpeg;base64,${artDataOrPath}`;
    } else if (artDataOrPath.startsWith('iVBOR')) {
        return `data:image/png;base64,${artDataOrPath}`;
    }
    // Default to JPEG
    return `data:image/jpeg;base64,${artDataOrPath}`;
}

export async function mergeDuplicateCovers(): Promise<MergeCoverResult> {
    return await invoke('merge_duplicate_covers');
}


// Playlist commands

export async function createPlaylist(name: string, coverUrl?: string | null): Promise<number> {
    return await invoke('create_playlist', { name, coverUrl });
}

export async function getPlaylists(): Promise<Playlist[]> {
    return await invoke('get_playlists');
}

export async function getPlaylistTracks(playlistId: number): Promise<Track[]> {
    return await invoke('get_playlist_tracks', { playlistId });
}

/** batched track counts for the given playlist ids
 * playlists with zero tracks are absent from the returned map */
export async function getPlaylistTrackCounts(playlistIds: number[]): Promise<Record<number, number>> {
    return await invoke('get_playlist_track_counts', { playlistIds });
}

export async function addTrackToPlaylist(playlistId: number, trackId: number): Promise<void> {
    await invoke('add_track_to_playlist', { playlistId, trackId });
    try {
        const { syncPlaylistChangeToSubsonic } = await import('$lib/stores/subsonic');
        const track = await getTrackById(trackId);
        if (track?.source_type === 'subsonic' && track.external_id) {
            void syncPlaylistChangeToSubsonic({
                type: 'add',
                playlistId,
                externalSongId: track.external_id,
            });
        }
    } catch {}
}

export async function removeTrackFromPlaylist(playlistId: number, trackId: number): Promise<void> {
    let trackIndex = -1;
    try {
        const currentTracks = await getPlaylistTracks(playlistId);
        trackIndex = currentTracks.findIndex((t) => t.id === trackId);
    } catch {}
    await invoke('remove_track_from_playlist', { playlistId, trackId });
    if (trackIndex >= 0) {
        try {
            const { syncPlaylistChangeToSubsonic } = await import('$lib/stores/subsonic');
            void syncPlaylistChangeToSubsonic({
                type: 'remove',
                playlistId,
                trackIndex,
            });
        } catch {}
    }
}

export async function deletePlaylist(playlistId: number): Promise<void> {
    await invoke('delete_playlist', { playlistId });
    try {
        const { syncPlaylistChangeToSubsonic } = await import('$lib/stores/subsonic');
        void syncPlaylistChangeToSubsonic({ type: 'delete', playlistId });
    } catch {}
}

export async function renamePlaylist(playlistId: number, newName: string): Promise<void> {
    await invoke('rename_playlist', { playlistId, newName });
    try {
        const { syncPlaylistChangeToSubsonic } = await import('$lib/stores/subsonic');
        void syncPlaylistChangeToSubsonic({ type: 'rename', playlistId, name: newName });
    } catch {}
}

export async function reorderPlaylistTracks(playlistId: number, fromIndex: number, toIndex: number): Promise<void> {
    return await invoke('reorder_playlist_tracks', { playlistId, fromIndex, toIndex });
}

export interface ExportPlaylistResult {
    track_count: number;
    skipped_count: number;
}

/**
 * shared picker + invoke logic for ZIP exports
 *
 * @param defaultName  suggested filename shown in the save dialog (e.g. My Playlist.zip)
 * @param title        desktop dialog title
 * @param cmd          tauri command to invoke (e.g. export_playlist_zip)
 * @param cmdArgs      extra args forwarded to the command alongside destPath
 */
async function exportZip(
    defaultName: string,
    title: string,
    cmd: string,
    cmdArgs: Record<string, unknown> = {},
): Promise<ExportPlaylistResult | null> {
    if (isAndroid()) {
        // 1: show picker first => user chooses destination before compression starts
        const uri = await saveFile({
            platform: 'android',
            defaultPath: defaultName,
            mimeType: 'application/zip',
        });
        if (!uri) return null;

        // 2: compress into the app cache dir
        const tempPath = await invoke<string>('get_export_temp_path', { name: defaultName });
        const result = await invoke<ExportPlaylistResult>(cmd, { ...cmdArgs, destPath: tempPath });

        // 3: copy finished zip to the user-picked URI (kotlin cleans up tempPath either way)
        const ok = await commitAndroidSave(tempPath, uri);
        if (!ok) {
            // distinct from user cancelled: the compression succeeded but
            // the final copy to the picked URI failed, so surface this as a
            // real error
            throw new Error('Failed to copy exported file to the selected location');
        }

        return result;
    }

    // desktop: picker returns the real path, write directly there
    const destPath = await saveFile({
        platform: 'desktop',
        title,
        defaultPath: defaultName,
        filters: [{ name: 'ZIP Archive', extensions: ['zip'] }],
    });
    if (!destPath) return null;
    return await invoke(cmd, { ...cmdArgs, destPath });
}

/**
 * export the currently active log file
 * (backend + forwarded console output,
 * see console-capture.ts)
 * to a user-picked location
 *
 * returns false if the user cancelled, throws on a real failure.
 */
export async function exportLogFile(): Promise<boolean> {
    const defaultName = `audion-log-${new Date().toISOString().slice(0, 10)}.txt`;

    if (isAndroid()) {
        const uri = await saveFile({
            platform: 'android',
            defaultPath: defaultName,
            mimeType: 'text/plain',
        });
        if (!uri) return false;

        const tempPath = await invoke<string>('get_export_temp_path', { name: defaultName });
        await invoke('export_log_file', { destPath: tempPath });

        const ok = await commitAndroidSave(tempPath, uri);
        if (!ok) {
            throw new Error('Failed to copy log file to the selected location');
        }
        return true;
    }

    const destPath = await saveFile({
        platform: 'desktop',
        title: 'Export log file',
        defaultPath: defaultName,
        filters: [{ name: 'Text File', extensions: ['txt', 'log'] }],
    });
    if (!destPath) return false;

    await invoke('export_log_file', { destPath });
    return true;
}

export async function readRecentLogs(maxLines: number = 400): Promise<string[]> {
    if (!isTauri()) return [];
    return await invoke<string[]>('read_recent_logs', { maxLines });
}

export async function clearLogFile(): Promise<void> {
    if (!isTauri()) return;
    await invoke('clear_log_file');
}

export async function exportPlaylistZip(
    playlistId: number,
    playlistName = 'playlist',
    trackIds?: number[],
): Promise<ExportPlaylistResult | null> {
    return exportZip(
        `${playlistName}.zip`,
        'Export playlist as ZIP',
        'export_playlist_zip',
        // omit trackIds entirely for a full export
        // so the backend takes its normal whole playlist path
        trackIds && trackIds.length > 0 ? { playlistId, trackIds } : { playlistId },
    );
}

export async function exportLikedSongsZip(): Promise<ExportPlaylistResult | null> {
    return exportZip(
        'Liked Songs.zip',
        'Export Liked Songs as ZIP',
        'export_liked_songs_zip',
    );
}

export async function beginFolderImport(folderPath: string): Promise<number> {
    return await invoke('begin_folder_import', { folderPath });
}


// Activity commands (liked tracks + play history)

export interface TrackWithCount {
    track: Track;
    play_count: number;
}

export interface AlbumWithCount {
    album: Album;
    play_count: number;
}

export interface ArtistWithCount {
    artist: String;
    play_count: number;
}

export interface StatsSummary {
    total_plays: number;
    total_duration_seconds: number;
    top_artist: string | null;
    top_genre: string | null;
}

export type StatsRange = '7d' | '30d' | 'year' | 'all';

export interface DailyPlayCount {
    day: string;
    plays: number;
}

export interface ListeningInsights {
    range: StatsRange;
    total_plays: number;
    total_duration_seconds: number;
    prev_plays: number;
    prev_duration_seconds: number;
    top_artist: string | null;
    top_artist_plays: number;
    top_artists: ArtistWithCount[];
    daily_counts: DailyPlayCount[];
    hourly_counts: number[];
    streak_days: number;
    unique_artists: number;
    new_artists_count: number;
}

export async function likeTrack(trackId: number): Promise<void> {
    return await invoke('like_track', { trackId });
}

export async function unlikeTrack(trackId: number): Promise<void> {
    return await invoke('unlike_track', { trackId });
}

export async function isTrackLiked(trackId: number): Promise<boolean> {
    return await invoke('is_track_liked', { trackId });
}

export async function getLikedTrackIds(): Promise<number[]> {
    return await invoke('get_liked_track_ids');
}

export async function getLikedTracks(): Promise<Track[]> {
    return await invoke('get_liked_tracks');
}

export async function recordPlay(trackId: number, albumId: number | null, durationPlayed: number): Promise<void> {
    return await invoke('record_play', { trackId, albumId, durationPlayed });
}

export async function getTopTracks(limit: number): Promise<TrackWithCount[]> {
    return await invoke('get_top_tracks', { limit });
}

export async function getTopAlbums(limit: number): Promise<AlbumWithCount[]> {
    return await invoke('get_top_albums', { limit });
}

export async function getRecentlyPlayed(limit: number): Promise<Track[]> {
    return await invoke('get_recently_played', { limit });
}

export async function getTopArtists(limit: number): Promise<ArtistWithCount[]> {
    return await invoke('get_top_artists', { limit });
}

export async function getStatsSummary(): Promise<StatsSummary> {
    return await invoke('get_stats_summary');
}

export async function getListeningInsights(range: StatsRange = '30d'): Promise<ListeningInsights> {
    if (!isTauri()) {
        return {
            range,
            total_plays: 0,
            total_duration_seconds: 0,
            prev_plays: 0,
            prev_duration_seconds: 0,
            top_artist: null,
            top_artist_plays: 0,
            top_artists: [],
            daily_counts: [],
            hourly_counts: Array(24).fill(0),
            streak_days: 0,
            unique_artists: 0,
            new_artists_count: 0,
        };
    }
    return await invoke('get_listening_insights', { range });
}

export async function getContinueListening(limit: number): Promise<Track[]> {
    return await invoke('get_continue_listening', { limit });
}

export async function getRecentlyAddedAlbums(limit: number): Promise<Album[]> {
    return await invoke('get_recently_added_albums', { limit });
}


// File dialog

async function _pickFolderDesktop(): Promise<string | null> {
    await ensureTauriLoaded();
    const selected = await openFunc!({
        directory: true,
        multiple: false,
        title: 'Select Music Folder',
    });
    if (!selected) return null;
    return typeof selected === "string" ? selected : (selected as string[])[0] ?? null;
}

let androidFolderPickInFlight: Promise<string | null> | null = null;

async function _pickFolderAndroid(): Promise<string | null> {
    if (androidFolderPickInFlight) return androidFolderPickInFlight;

    androidFolderPickInFlight = new Promise<string | null>((resolve) => {
        const finish = (pickedPath: string | null) => {
            delete (window as any).__onAndroidFolderPicked;
            androidFolderPickInFlight = null;
            resolve(pickedPath);
        };

        (window as any).__onAndroidFolderPicked = (pickedPath: string | null) => {
            finish(pickedPath);
        };

        const picker = (window as any).AndroidFolderPicker;
        if (picker?.pickFolder) {
            picker.pickFolder();
            return;
        }

        // Fallback if native bridge is unavailable
        delete (window as any).__onAndroidFolderPicked;
        _pickFolderDesktop().then(finish).catch(() => finish(null));
    });

    return androidFolderPickInFlight;
}

export async function pickFolder(): Promise<string | null> {
    if (isAndroid()) return _pickFolderAndroid();
    const { detectIsIOS } = await import('$lib/services/ios-audio');
    if (await detectIsIOS()) {
        return await invoke<string | null>('ios_pick_folder');
    }
    return _pickFolderDesktop();
}

export function hasAndroidAllFilesAccess(): boolean {
    if (!isAndroid()) return true;
    const picker = (window as any).AndroidFolderPicker;
    if (typeof picker?.hasAllFilesAccess === 'function') {
        try {
            return Boolean(picker.hasAllFilesAccess());
        } catch {
            return false;
        }
    }
    return false;
}

export function requestAndroidAllFilesAccess(): void {
    if (!isAndroid()) return;
    const picker = (window as any).AndroidFolderPicker;
    if (typeof picker?.requestAllFilesAccess === 'function') {
        picker.requestAllFilesAccess();
    }
}

// save file dialog

/**
 * platform discriminated save-file options
 *
 * desktop: the OS picker returns a real filesystem path the caller writes to directly
 *
 * android: SAF does not expose a writable path.saveFile only shows the picker and
 *   returns a content:// URI representing the user's chosen destination. caller
 *   must then do the actual work (e.g. compress the zip) and call `ommitAndroidSave
 *   to copy the finished file into that URI
 *
 * platform discriminant is required so TypeScript can enforce that
 * mimeType is always provided on android at the call site
 */
export type SaveFileOptions =
    | {
          platform: 'desktop';
          title?: string;
          defaultPath?: string;
          filters?: { name: string; extensions: string[] }[];
      }
    | {
          platform: 'android';
          /** suggested filename shown in the SAF picker */
          defaultPath?: string;
          /** MIME type shown to the SAF picker */
          mimeType: string;
      };

async function _saveFileDesktop(
    options: Extract<SaveFileOptions, { platform: 'desktop' }>,
): Promise<string | null> {
    await ensureTauriLoaded();
    const selected = await saveFunc!({
        title: options.title,
        defaultPath: options.defaultPath,
        filters: options.filters,
    });
    return selected ?? null;
}

// serialize all Android native save/commit calls through
// this queue so only one round-trip to native code is ever in flight
let _androidSaveQueue: Promise<unknown> = Promise.resolve();
function _queueAndroidNativeCall<T>(fn: () => Promise<T>): Promise<T> {
    const run = () => fn();
    const result = _androidSaveQueue.then(run, run);
    _androidSaveQueue = result.then(
        () => undefined,
        () => undefined,
    );
    return result;
}

function _saveFileAndroid(
    options: Extract<SaveFileOptions, { platform: 'android' }>,
): Promise<string | null> {
    return _queueAndroidNativeCall(() => new Promise<string | null>((resolve) => {
        const finish = (uri: string | null) => {
            delete (window as any).__onAndroidFileSaved;
            resolve(uri);
        };

        (window as any).__onAndroidFileSaved = (uri: string | null) => finish(uri);

        const saver = (window as any).AndroidFileSaver;
        if (saver?.saveFile) {
            saver.saveFile(options.defaultPath ?? 'file', options.mimeType);
            return;
        }

        // native bridge unavailable
        delete (window as any).__onAndroidFileSaved;
        resolve(null);
    }));
}

/**
 * show the platform save-file picker and return the destination
 *
 *  desktop: returns the chosen filesystem path.write your file there directly
 *  android: returns a content:// URI. show the picker first, do
 *   (compression, rendering, etc) then call `commitAndroidSave(tempPath, uri)
 *   to copy the finished file in
 *
 * returns null if the user cancelled
 */
export async function saveFile(options: SaveFileOptions): Promise<string | null> {
    if (options.platform === 'android') {
        return _saveFileAndroid(options);
    }
    return _saveFileDesktop(options);
}

/**
 * android only => copy a finished temp file into the content:// URI returned by
 * saveFile => call this after work is done (compression, rendering, etc)
 * kotlin cleans up tempPath regardless of success or failure
 *
 * returns true on success, false if the copy failed
 */
export function commitAndroidSave(tempPath: string, uri: string): Promise<boolean> {
    return _queueAndroidNativeCall(() => new Promise<boolean>((resolve) => {
        const finish = (ok: boolean) => {
            delete (window as any).__onAndroidFileCopied;
            resolve(ok);
        };

        (window as any).__onAndroidFileCopied = (ok: boolean) => finish(ok);

        const saver = (window as any).AndroidFileSaver;
        if (saver?.copyTempToUri) {
            saver.copyTempToUri(tempPath, uri);
            return;
        }

        delete (window as any).__onAndroidFileCopied;
        resolve(false);
    }));
}

// Ensure the correct path for downloaded files
export async function getDownloadPath(): Promise<string> {
    try {
        if (!isTauri()) {
            throw new Error('Not running in Tauri environment');
        }

        // Get the default download directory from Tauri
        const downloadPath = await invoke<string>('get_download_path');
        if (!downloadPath) {
            throw new Error('Failed to retrieve download path');
        }

        return downloadPath;
    } catch (error) {
        console.error('Error retrieving download path:', error);
        throw new Error('Unable to determine download path. Please check your configuration.');
    }
}

// Initialize player - load Tauri APIs
export async function initializePlayer(): Promise<void> {
    await ensureTauriLoaded();
}

// Convert local file path to URL for playback
// On Linux, WebKitGTK doesn't handle asset:// for media, so we use file:// instead
export async function getAudioSrc(filePath: string): Promise<string> {
    await ensureTauriLoaded();

    // Linux fix: use file:// protocol instead of asset:// for WebKitGTK compatibility
    const onLinux = await detectLinux();
    if (onLinux) {
        return `file://${filePath}`;
    }

    return convertFileSrcFunc!(filePath);
}

// Format duration from seconds to MM:SS
export function formatDuration(seconds: number | null): string {
    if (seconds === null || seconds === undefined) return '--:--';
    const h = Math.floor(seconds / 3600);
    const m = Math.floor((seconds % 3600) / 60);
    const s = Math.floor(seconds % 60);

    if (h > 0) {
        return `${h}:${m.toString().padStart(2, '0')}:${s.toString().padStart(2, '0')}`;
    }
    return `${m}:${s.toString().padStart(2, '0')}`;
}

export async function syncCoverPathsFromFiles(): Promise<MigrationProgress> {
    return await invoke('sync_cover_paths_from_files');
}

// Android Permission Helpers
export interface PermissionStatus {
    status: 'granted' | 'prompt' | 'prompt-with-rationale' | 'requesting';
    permission?: string;
}

// Check if audio permission is granted on Android
export async function checkAudioPermission(): Promise<PermissionStatus> {
    if (!isAndroid() || !isTauri()) {
        return { status: 'granted' }; // Not on Android, permission not needed
    }

    try {
        await ensureTauriLoaded();
        return await invokeFunc!('plugin:permissions|check_audio_permission');
    } catch (error) {
        console.error('[Permissions] Failed to check audio permission:', error);
        // Assume granted if plugin not available (older builds)
        return { status: 'granted' };
    }
}

// Request audio permission on Android
export async function requestAudioPermission(): Promise<PermissionStatus> {
    if (!isAndroid() || !isTauri()) {
        return { status: 'granted' }; // Not on Android, permission not needed
    }

    try {
        await ensureTauriLoaded();
        return await invokeFunc!('plugin:permissions|request_audio_permission');
    } catch (error) {
        console.error('[Permissions] Failed to request audio permission:', error);
        return { status: 'prompt' };
    }
}

// Open app settings (for when permission is permanently denied)
export async function openAppSettings(): Promise<boolean> {
    if (!isAndroid() || !isTauri()) {
        return false;
    }

    try {
        await ensureTauriLoaded();
        const result = await invokeFunc!<{ success: boolean }>('plugin:permissions|open_app_settings');
        return result.success;
    } catch (error) {
        console.error('[Permissions] Failed to open app settings:', error);
        return false;
    }
}

// Check and request audio permission with retry logic
export async function ensureAudioPermission(): Promise<boolean> {
    if (!isAndroid() || !isTauri()) {
        return true; // Not on Android, permission not needed
    }

    // First check current status
    let status = await checkAudioPermission();
    console.log('[Permissions] Current audio permission status:', status.status);

    if (status.status === 'granted') {
        return true;
    }

    // Request permission
    await requestAudioPermission();

    // Wait a bit for the system dialog and re-check
    await new Promise(resolve => setTimeout(resolve, 500));

    // Re-check status after request
    status = await checkAudioPermission();
    console.log('[Permissions] Audio permission status after request:', status.status);

    return status.status === 'granted';
}

// Check if storage permission is granted on Android
export async function checkStoragePermission(): Promise<{ status: 'granted' | 'prompt' | 'prompt-with-rationale' | 'requesting'; permission?: string }> {
    if (!isAndroid() || !isTauri()) {
        return { status: 'granted' }; // Not on Android, permission not needed
    }

    try {
        await ensureTauriLoaded();
        return await invokeFunc!('plugin:permissions|check_storage_permission');
    } catch (error) {
        console.error('[Permissions] Failed to check storage permission:', error);
        // Assume granted if plugin not available (older builds)
        return { status: 'granted' };
    }
}

// Request storage permission on Android
export async function requestStoragePermission(): Promise<{ status: 'granted' | 'opened' | 'requesting' }> {
    if (!isAndroid() || !isTauri()) {
        return { status: 'granted' }; // Not on Android, permission not needed
    }

    try {
        await ensureTauriLoaded();
        return await invokeFunc!('plugin:permissions|request_storage_permission');
    } catch (error) {
        console.error('[Permissions] Failed to request storage permission:', error);
        return { status: 'requesting' };
    }
}

// Check and request storage permission with retry logic
export async function ensureStoragePermission(): Promise<boolean> {
    if (!isAndroid() || !isTauri()) {
        return true; // Not on Android, permission not needed
    }

    // First check current status
    const status = await checkStoragePermission();
    console.log('[Permissions] Current storage permission status:', status);

    if (status.status === 'granted') {
        return true;
    }

    // Request permission
    const req = await requestStoragePermission();
    console.log('[Permissions] Storage permission request result:', req);

    // In some flows permission is granted immediately
    if (req.status === 'granted') {
        return true;
    }

    // For older Android, wait a bit for the system dialog and re-check
    await new Promise(resolve => setTimeout(resolve, 500));

    // Re-check status after request
    const recheck = await checkStoragePermission();
    console.log('[Permissions] Storage permission status after request:', recheck);

    return recheck.status === 'granted';
}

// Updated downloadTrack function to ensure permission request is triggered
export async function downloadTrack(trackId: number): Promise<void> {
    try {
        if (!isTauri()) {
            throw new Error('Not running in Tauri environment');
        }

        // Ensure storage permissions are granted on Android
        if (isAndroid()) {
            console.log('Ensuring storage permissions...');
            const granted = await ensureStoragePermission();
            if (!granted) {
                throw new Error('Storage permission not granted. Cannot proceed with download.');
            }
        }

        // Get the download path
        const downloadPath = await getDownloadPath();
        console.log(`Download path: ${downloadPath}`);

        // Attempt to download the track
        await invoke('download_track', { trackId, downloadPath });
        console.log(`Track ${trackId} downloaded successfully to ${downloadPath}.`);
    } catch (error) {
        console.error(`Failed to download track ${trackId}:`, error);

        // Display a user-friendly error message
        if (isAndroid()) {
            alert('Failed to download track. Please check your storage permissions and try again.');
        } else {
            alert('Failed to download track.');
        }
    }
}

// Import a single audio file with duplicate detection and overwrite/skip logic
export async function importAudioFile(filePath: string, overwrite: boolean): Promise<Track | 'duplicate' | string> {
    try {
        return await invoke<Track>('import_audio_file', { filePath, overwrite });
    } catch (e: any) {
        if (typeof e === 'string' && e === 'duplicate') return 'duplicate';
        return e?.toString?.() || 'error';
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// ListenBrainz commands
// ─────────────────────────────────────────────────────────────────────────────

/** Store or clear the ListenBrainz user token (written to app-data file). */
export async function setListenbrainzToken(token: string | null): Promise<void> {
    return await invoke('set_listenbrainz_token', { token });
}

/** Returns `true` if a token file currently exists. */
export async function getListenbrainzTokenSet(): Promise<boolean> {
    return await invoke('get_listenbrainz_token_set');
}

/** Retrieve the currently stored ListenBrainz token. */
export async function getListenbrainzToken(): Promise<string | null> {
    return await invoke('get_listenbrainz_token');
}

/** Remove the stored token. */
export async function deleteListenbrainzToken(): Promise<void> {
    return await invoke('delete_listenbrainz_token');
}

/**
 * Validate a token with the ListenBrainz API.
 * Resolves with the username on success, rejects with an error message otherwise.
 */
export async function verifyListenbrainzToken(token: string): Promise<string> {
    return await invoke('verify_listenbrainz_token', { token });
}

/**
 * Submit a single listen or a "playing_now" notification.
 * Fire-and-forget safe — always resolves; errors are logged server-side.
 */
export async function submitListenbrainzListen(
    artist: string,
    title: string,
    album?: string | null,
    durationSecs?: number | null,
    nowPlaying = false,
): Promise<void> {
    return await invoke('submit_listenbrainz_listen', {
        artist,
        title,
        album: album ?? null,
        durationSecs: durationSecs ?? null,
        nowPlaying,
    });
}

export interface LbRecommendation {
    recording_mbid: string | null;
    artist_name: string;
    track_name: string;
    release_name: string | null;
    score: number | null;
    /** Local track ID if a match was found in the library, otherwise null. */
    local_track_id: number | null;
}

/** Fetch personalised recording recommendations from ListenBrainz CF. */
export async function fetchListenbrainzRecommendations(limit = 50): Promise<LbRecommendation[]> {
    return await invoke('fetch_listenbrainz_recommendations', { limit });
}

// =============================================================================
// LAST.FM
// =============================================================================

export interface LastFmStatus {
    connected: boolean;
    username: string | null;
}

/** Get the browser authorization URL for Last.fm web authentication. */
export async function getLastfmAuthUrl(): Promise<string> {
    return await invoke('get_lastfm_auth_url');
}

/** Complete authorization by exchanging auth token for session key. Returns username. */
export async function completeLastfmAuth(token: string): Promise<string> {
    return await invoke('complete_lastfm_auth', { token });
}

/** Get current Last.fm connection status. */
export async function getLastfmStatus(): Promise<LastFmStatus> {
    return await invoke('get_lastfm_status');
}

/** Disconnect Last.fm session. */
export async function disconnectLastfm(): Promise<void> {
    return await invoke('disconnect_lastfm');
}

/** Submit currently playing track to Last.fm. */
export async function submitLastfmNowPlaying(
    artist: string,
    title: string,
    album?: string | null,
    durationSecs?: number | null,
): Promise<void> {
    return await invoke('submit_lastfm_now_playing', {
        artist,
        title,
        album: album ?? null,
        durationSecs: durationSecs ?? null,
    });
}

/** Submit a scrobble to Last.fm. */
export async function submitLastfmScrobble(
    artist: string,
    title: string,
    album?: string | null,
    durationSecs?: number | null,
    timestamp?: number | null,
): Promise<void> {
    return await invoke('submit_lastfm_scrobble', {
        artist,
        title,
        album: album ?? null,
        durationSecs: durationSecs ?? null,
        timestamp: timestamp ?? null,
    });
}

/** Replay any offline cached scrobbles when connection is restored. Returns replayed count. */
export async function replayCachedScrobbles(): Promise<number> {
    return await invoke('replay_cached_scrobbles');
}

// =============================================================================
// AUDIO TELEMETRY ("Stats for Nerds")
// =============================================================================

export interface AudioTelemetry {
    path: string | null;
    codec: string;
    bit_depth: number | null;
    sample_rate: number;
    channels: number;
    device_sample_rate: number;
    device_channels: number;
    resampler_active: boolean;
    output_device: string;
    output_device_id: string | null;
    requested_output_device: string | null;
    output_fallback_active: boolean;
    output_fallback_reason: string | null;
    is_external_dac: boolean;
    replay_gain_db: number | null;
    limiter_enabled: boolean;
    /** user preference only; never proof that the stream is exclusive */
    exclusive_requested: boolean;
    /** verified: the negotiated stream is genuinely exclusive */
    exclusive_active: boolean;
    exclusive_mode_kind?: 'exclusive' | 'rate_match' | string | null;
    rate_match_active?: boolean;
    exclusive_supported: boolean;
    /** was exclusive, DAC handed back after pause */
    exclusive_suspended: boolean;
    exclusive_backend: string | null;
    exclusive_format: string | null;
    exclusive_error: string | null;
    shared_backend?: string | null;
    shared_format?: string | null;
    eq_enabled?: boolean;
    eq_active?: boolean;
    replay_gain_enabled?: boolean;
    skip_silence_enabled?: boolean;
    automix_enabled?: boolean;
    automix_intensity?: number;
    crossfade_seconds?: number;
    crossfade_active?: boolean;
    volume?: number;
    source_kind?: 'local' | 'stream' | string;
    container_format?: string | null;
    bitrate_kbps?: number | null;
    file_size_bytes?: number | null;
    stream_host?: string | null;
    buffer_ratio?: number | null;
    dac_badge?: string | null;
    eq_active_band_count?: number;
    eq_preamp_db?: number;
    channel_layout?: string | null;
}

/** Get live audio engine telemetry. */
export async function getAudioTelemetry(): Promise<AudioTelemetry> {
    return await invoke('audio_get_telemetry');
}

export interface ExclusiveStatus {
    requested: boolean;
    active: boolean;
    mode_kind?: 'exclusive' | 'rate_match' | string | null;
    rate_match_active?: boolean;
    supported: boolean;
    suspended: boolean;
    backend: string | null;
    sample_rate: number;
    channels: number;
    format: string | null;
    reason: string | null;
}

export interface ExclusiveCapability {
    supported: boolean;
    mode: 'exclusive' | 'rate_match' | 'unsupported' | string;
    backend: string | null;
    reason: string | null;
}

/** Enable/disable exclusive output. Rejects when the device refuses the stream. */
export async function setAudioExclusiveMode(enabled: boolean): Promise<ExclusiveStatus> {
    return await invoke('audio_set_exclusive_mode', { enabled });
}

export async function getAudioExclusiveCapability(): Promise<ExclusiveCapability> {
    return await invoke('audio_exclusive_capability');
}

export interface TrackReplayGain {
    track_id: number;
    track_db: number | null;
    track_peak: number | null;
    album_db: number | null;
    album_peak: number | null;
}

export interface ReplayGainStats {
    total_local: number;
    scanned_count: number;
    unscanned_count: number;
    is_scanning: boolean;
}

export async function getReplayGainStats(): Promise<ReplayGainStats> {
    return await invoke('get_replay_gain_stats');
}

export async function getReplayGainMap(): Promise<Record<number, TrackReplayGain>> {
    return await invoke('get_replay_gain_map');
}

export async function scanReplayGain(
    scope: 'library' | 'album' | 'tracks',
    options: { trackIds?: number[]; albumId?: number; rescan?: boolean } = {}
): Promise<number> {
    return await invoke('scan_replay_gain', {
        scope,
        trackIds: options.trackIds ?? null,
        albumId: options.albumId ?? null,
        rescan: options.rescan ?? false,
    });
}

export async function cancelReplayGainScan(): Promise<void> {
    return await invoke('cancel_replay_gain_scan');
}

// =============================================================================
// OFFLINE AUDIO ANALYSIS, TRACK RADIO & DAILY MIXES (bliss-audio)
// =============================================================================

export interface AudioAnalysisStats {
    available: boolean;
    total_local: number;
    analyzed_count: number;
    unanalyzed_count: number;
    is_scanning: boolean;
}

export interface TrackAudioFeatureSummary {
    track_id: number;
    tempo_bpm: number | null;
    energy: number;
    brightness: number;
    noisiness: number;
    valence: number;
}

export interface RadioTrackEntry {
    track_id: number;
    similarity: number;
    source?: 'acoustic' | 'metadata';
    tempo_bpm: number | null;
    energy: number;
    brightness: number;
    valence: number;
}

export interface TrackRadioResult {
    seed_track_ids: number[];
    mode: string;
    acoustic_count?: number;
    fallback_count?: number;
    tracks: RadioTrackEntry[];
    resolved_tracks?: Track[];
}

export interface OfflineDailyMix {
    id: string;
    title: string;
    subtitle: string;
    mood_tags: string[];
    track_ids: number[];
    resolved_tracks?: Track[];
    seed_count: number;
    avg_bpm: number | null;
    avg_energy: number;
    avg_brightness: number;
    avg_valence: number;
}

export interface OfflineDailyMixesResponse {
    available: boolean;
    total_local: number;
    analyzed_count: number;
    unanalyzed_count?: number;
    mixes: OfflineDailyMix[];
}

export async function getAudioAnalysisStats(): Promise<AudioAnalysisStats> {
    return await invoke('get_audio_analysis_stats');
}

export async function scanAudioAnalysis(rescan = false): Promise<number> {
    return await invoke('scan_audio_analysis', { rescan });
}

export async function cancelAudioAnalysisScan(): Promise<void> {
    return await invoke('cancel_audio_analysis_scan');
}

export async function analyzeSingleTrack(trackId: number): Promise<TrackAudioFeatureSummary> {
    return await invoke('analyze_single_track', { trackId });
}

export async function generateTrackRadio(
    seedTrackIds: number[],
    options: { limit?: number; mode?: 'flow' | 'closest' } = {}
): Promise<TrackRadioResult> {
    return await invoke('generate_track_radio', {
        seedTrackIds,
        limit: options.limit ?? 30,
        mode: options.mode ?? 'flow',
    });
}

export async function getSonicSimilarityScores(
    seedTrackIds: number[]
): Promise<Record<number, number>> {
    return await invoke('get_sonic_similarity_scores', { seedTrackIds });
}

export async function getOfflineDailyMixes(
    options: { maxMixes?: number; tracksPerMix?: number; seedDay?: number } = {}
): Promise<OfflineDailyMixesResponse> {
    return await invoke('get_offline_daily_mixes', {
        maxMixes: options.maxMixes ?? 4,
        tracksPerMix: options.tracksPerMix ?? 20,
        seedDay: options.seedDay ?? null,
    });
}

// =============================================================================
// MUSICBRAINZ
// =============================================================================

/** Rich artist metadata returned by the MusicBrainz lookup. */
export interface MbArtistInfo {
    mbid: string | null;
    name: string;
    /** Extra text disambiguating artists with the same name, e.g. "UK band". */
    disambiguation: string | null;
    /** Up to 5 genre names sorted by community vote count. */
    genres: string[];
    /** English Wikipedia URL if available. */
    wikipedia_url: string | null;
    /** First paragraph bio from the Wikipedia article. */
    bio: string | null;
}

/**
 * Fetch MusicBrainz metadata for a single artist by name.
 * Makes 2 MB requests + optional Wikipedia fetch (rate-limited server-side).
 */
export async function getArtistMusicBrainzInfo(artistName: string): Promise<MbArtistInfo> {
    return await invoke('get_artist_musicbrainz_info', { artistName });
}

/**
 * Aggregate genre data from the user's most-played artists via MusicBrainz.
 * Returns up to 5 `[genre, count]` pairs sorted by frequency.
 * `artistLimit` controls how many top artists to query (default 5, max 10).
 */
export async function getTopGenresFromMb(artistLimit = 5): Promise<[string, number][]> {
    return await invoke('get_top_genres_from_mb', { artistLimit });
}

/** Result of enriching a local track with MusicBrainz recording data. */
export interface MbTrackEnrichment {
    mbid: string | null;
    genre: string | null;
    /** ISRC codes (International Standard Recording Codes) for this recording. */
    isrcs: string[];
}

/** Release metadata from MusicBrainz (label, year, country, release type). */
export interface MbReleaseInfo {
    mbid: string | null;
    year: string | null;
    country: string | null;
    label: string | null;
    /** e.g. "Album", "EP", "Single", "Live", "Compilation" */
    release_type: string | null;
}

/** An artist related to the queried artist on MusicBrainz. */
export interface MbSimilarArtist {
    name: string;
    /** MB relation type e.g. "member of band", "collaboration". */
    relation_type: string;
    /** True when this artist has at least one track in the local library. */
    in_library: boolean;
}

/** A release group from an artist's MusicBrainz discography. */
export interface MbDiscographyItem {
    /** MusicBrainz Release Group ID (UUID). */
    mbid: string;
    title: string;
    year: string | null;
    /** e.g. "Album", "EP", "Single", "Live" */
    release_type: string;
    /** Cover Art Archive URL (250px front cover). May 404 if no art exists. */
    cover_url: string;
}

export interface MbRichEnrichment {
    found: boolean;
    title: string | null;
    artist: string | null;
    album: string | null;
    album_artist: string | null;
    year: string | null;
    release_date: string | null;
    genre: string | null;
    label: string | null;
    catalog_number: string | null;
    country: string | null;
    track_number: number | null;
    track_total: number | null;
    disc_number: number | null;
    isrc: string | null;
    mb_recording_id: string | null;
    mb_release_id: string | null;
    mb_artist_id: string | null;
}

export interface TrackMetadataUpdatePayload {
    title?: string;
    artist?: string;
    album?: string | null;
    track_number?: number | null;
    disc_number?: number | null;
    duration?: number | null;
    cover_url?: string | null;
    metadata_json?: string | null;
    removed_keys?: string[];
}

export interface MetadataRefreshProgress {
    current: number;
    total: number;
    updated: number;
    failed: number;
}

export interface MetadataRefreshResult {
    total: number;
    updated: number;
    failed: number;
}

/**
 * Update a track's metadata in SQLite and optionally write all standard/custom tags
 * and ratings back to the local audio file.
 */
export async function updateTrackMetadata(
    trackId: number,
    metadata: TrackMetadataUpdatePayload,
    writeToFile = false,
): Promise<Track> {
    return await invoke('update_track_metadata', { trackId, metadata, writeToFile });
}

/**
 * Set or clear a track's 1-5 star rating in SQLite (and optionally write to local audio file
 * or sync to Subsonic).
 */
export async function setTrackRating(
    trackId: number,
    rating: number | null,
    writeToFile = false,
): Promise<Track> {
    return await invoke('set_track_rating', { trackId, rating, writeToFile });
}

/**
 * Re-extract full embedded tags, custom fields, ratings, and technical audio properties
 * from disk for a single local track.
 */
export async function reextractTrackMetadata(trackId: number): Promise<Track> {
    return await invoke('reextract_track_metadata', { trackId });
}

/**
 * Background re-extraction of full metadata for all local tracks without touching
 * likes, playlists, play history, or artwork.
 */
export async function refreshLibraryMetadata(): Promise<MetadataRefreshResult> {
    return await invoke('refresh_library_metadata');
}

export interface EnrichedField {
    value: string;
    source: string;
}

export interface MultiProviderEnrichment {
    found: boolean;
    providers_matched: string[];
    fields: Record<string, EnrichedField>;
    cover_url: string | null;
}

/**
 * Non-destructive multi-provider metadata lookup across MusicBrainz, Deezer, iTunes, and Discogs
 * (all free, no API keys required).
 */
export interface AcoustIdIdentifyResult {
    found: boolean;
    /** AcoustID match confidence score in [0.0, 1.0]. */
    score: number;
    acoustid: string | null;
    fingerprint: string;
    duration_secs: number;
    mb_recording_id: string | null;
    candidate_release_ids: string[];
    enrichment: MultiProviderEnrichment;
}

/**
 * Compute a Chromaprint audio fingerprint in Rust, identify the track via AcoustID,
 * and enrich canonical metadata from MusicBrainz + enabled secondary providers.
 * Works even on completely untagged / nameless local audio files.
 */
export async function fingerprintAndIdentifyTrack(
    path: string,
    apiKey: string,
    durationSecs?: number | null,
    preferredReleaseId?: string | null,
    enabledProviders?: string[],
): Promise<AcoustIdIdentifyResult> {
    return await invoke('fingerprint_and_identify_track', {
        path,
        apiKey,
        durationSecs: durationSecs ?? null,
        preferredReleaseId: preferredReleaseId ?? null,
        enabledProviders: enabledProviders ?? null,
    });
}

export interface OrganizeFileResult {
    moved: boolean;
    sidecars_moved: string[];
    pruned_dirs: number;
}

/**
 * Safely move a local audio file to its organized destination, optionally moving
 * matching `.lrc`/`.txt` sidecars and pruning empty source folders inside `rootDir`.
 */
export async function organizeTrackFile(
    oldPath: string,
    newPath: string,
    rootDir: string,
    moveSidecars = true,
    pruneEmptyDirs = true,
): Promise<OrganizeFileResult> {
    return await invoke('organize_track_file', {
        oldPath,
        newPath,
        rootDir,
        moveSidecars,
        pruneEmptyDirs,
    });
}

export async function lookupTrackMetadataAll(
    artist: string,
    title: string,
    album?: string | null,
    enabledProviders?: string[],
): Promise<MultiProviderEnrichment> {
    return await invoke('lookup_track_metadata_all', {
        artist,
        title,
        album: album ?? null,
        enabledProviders: enabledProviders ?? null,
    });
}

/**
 * Non-destructive MusicBrainz lookup returning rich recording + release tags for preview.
 */
export async function lookupTrackMetadataMb(
    artist: string,
    title: string,
    album?: string | null,
): Promise<MbRichEnrichment> {
    return await invoke('lookup_track_metadata_mb', {
        artist,
        title,
        album: album ?? null,
    });
}

/**
 * Enrich a local track with MusicBrainz recording data.
 * Writes MBID + genre back to the local DB and returns ISRC codes.
 */
export async function enrichTrackMetadataMb(
    trackId: number,
    artist: string,
    title: string,
): Promise<MbTrackEnrichment> {
    return await invoke('enrich_track_metadata_mb', { trackId, artist, title });
}

/**
 * Fetch release info (label, year, country, type) for an album from MusicBrainz.
 */
export async function getReleaseMbInfo(
    albumName: string,
    artistName: string,
): Promise<MbReleaseInfo> {
    return await invoke('get_release_mb_info', { albumName, artistName });
}

/**
 * Find artists related to `artistName` on MusicBrainz.
 * Each result includes whether the artist is present in the local library.
 */
export async function getSimilarArtistsMb(artistName: string): Promise<MbSimilarArtist[]> {
    return await invoke('get_similar_artists_mb', { artistName });
}

/**
 * Fetch the full MusicBrainz discography (release groups) for an artist,
 * sorted newest-first.
 */
export async function getArtistDiscographyMb(artistName: string): Promise<MbDiscographyItem[]> {
    return await invoke('get_artist_discography_mb', { artistName });
}

// ── MusicBrainz Discovery Search ─────────────────────────────────────────────

/** A single artist result from a MusicBrainz discovery search. */
export interface MbDiscoverArtist {
    mbid: string;
    name: string;
    disambiguation: string | null;
    artist_type: string | null;
    country: string | null;
    genres: string[];
    active_years: string | null;
}

/** A single release-group result from a MusicBrainz discovery search. */
export interface MbDiscoverRelease {
    mbid: string;
    title: string;
    artist_name: string;
    artist_mbid: string | null;
    release_type: string;
    year: string | null;
    country: string | null;
    genres: string[];
}

/**
 * Search MusicBrainz for artists matching a free-text query.
 * Returns up to `limit` results (default 15, max 25).
 */
export async function searchArtistsMb(query: string, limit?: number): Promise<MbDiscoverArtist[]> {
    return await invoke('search_artists_mb', { query, limit });
}

/**
 * Search MusicBrainz for release groups (albums / EPs / singles)
 * matching a free-text query. Returns up to `limit` results.
 */
export async function searchReleasesMb(query: string, limit?: number): Promise<MbDiscoverRelease[]> {
    return await invoke('search_releases_mb', { query, limit });
}

/** A single track from a MusicBrainz release. */
export interface MbTrack {
    mbid: string;
    title: string;
    artist: string;
    duration_ms: number | null;
    track_number: number;
    disc_number: number;
}

/** Fetch all tracks for a given release-group MBID. */
export async function getReleaseGroupTracksMb(rgMbid: string): Promise<MbTrack[]> {
    return await invoke('get_release_group_tracks_mb', { rgMbid });
}

/** Fetch top tracks for an artist by MBID. */
export async function getArtistTopTracksMb(artistMbid: string): Promise<MbTrack[]> {
    return await invoke('get_artist_top_tracks_mb', { artistMbid });
}

// ─────────────────────────────────────────────────────────────────────────────
// Network & Utility Commands
// ─────────────────────────────────────────────────────────────────────────────

/**
 * Proxy fetch command - makes HTTP requests from the Rust backend to bypass CORS.
 */
export async function proxyFetch(url: string, method?: string, headers?: Record<string, string>, body?: string): Promise<any> {
    return await invoke('proxy_fetch', { request: { url, method, headers, body } });
}

/**
 * Fetch binary data as a base64 string from the Rust backend (bypasses CORS).
 */
export async function proxyFetchBytes(url: string): Promise<string> {
    return await invoke('proxy_fetch_bytes', { url });
}

/**
 * Save a base64-encoded image to the user's gallery or download folder.
 */
export async function saveImageToGallery(base64Data: string, filename: string): Promise<string> {
    return await invoke('save_image_to_gallery', { base64Data, filename });
}

/**
 * Resolve a remote server audio path to a local cache path.
 */
export async function audioResolvePath(path: string, trackId?: number | null): Promise<string> {
    return await invoke('audio_resolve_path', { path, trackId });
}

/**
 * Get direct authenticated streaming URL for a server track.
 */
export async function audioGetStreamUrl(path: string, trackId?: number | null): Promise<string> {
    return await invoke('audio_get_stream_url', { path, trackId });
}

export interface AudioCacheStats {
    total_bytes: number;
    entry_count: number;
    max_mb: number;
}

export interface AudioCacheClearResult {
    removed_count: number;
    freed_bytes: number;
}

export async function audioGetCacheStats(): Promise<AudioCacheStats> {
    if (!isTauri()) return { total_bytes: 0, entry_count: 0, max_mb: 2048 };
    return await invoke('audio_get_cache_stats');
}

export async function audioClearCache(): Promise<AudioCacheClearResult> {
    if (!isTauri()) return { removed_count: 0, freed_bytes: 0 };
    return await invoke('audio_clear_cache');
}

export async function audioSetCacheLimit(maxMb: number): Promise<void> {
    if (!isTauri()) return;
    await invoke('audio_set_cache_limit', { maxMb });
}

// ====================================================================
// autostart (launch on startup) => desktop only
// ====================================================================

/**
 * whether the app is currently registered to launch on system startup.
 * always resolves to false on android
 */
export async function getAutostartEnabled(): Promise<boolean> {
    if (isAndroid()) return false;
    return await invoke('get_autostart_enabled');
}

/**
 * enable or disable launch on system startup(desktop only))
 */
export async function setAutostartEnabled(enabled: boolean): Promise<void> {
    if (isAndroid()) return;
    return await invoke('set_autostart_enabled', { enabled });
}

// ====================================================================
// Skins & Theme Management (AppData/skins)
// ====================================================================

export interface LocalSkinInfo {
    id: string;
    name: string;
    author?: string;
    description?: string;
    version: number;
    path: string;
    is_folder: boolean;
    accent_color: string;
    preview_colors: string[];
    has_css: boolean;
    has_effect: boolean;
    schemes_count: number;
    schemes: string[];
    raw_package: string;
}

export async function getSkinsDir(): Promise<string> {
    if (!isTauri()) return 'Local AppData/skins';
    return await invoke<string>('get_skins_dir');
}

export async function openSkinsDir(): Promise<void> {
    if (!isTauri()) return;
    return await invoke<void>('open_skins_dir');
}

export async function listLocalSkins(): Promise<LocalSkinInfo[]> {
    if (!isTauri()) return [];
    return await invoke<LocalSkinInfo[]>('list_local_skins');
}

export async function deleteLocalSkin(path: string): Promise<boolean> {
    if (!isTauri()) return false;
    return await invoke<boolean>('delete_local_skin', { path });
}

export async function saveLocalSkin(filename: string, content: string): Promise<string> {
    if (!isTauri()) return '';
    return await invoke<string>('save_local_skin', { filename, content });
}
