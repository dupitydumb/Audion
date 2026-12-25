// Persisted sort state for ArtistGrid, AlbumGrid, and PlaylistView.
// Supports optional per-view scopes so library sorts never leak into Discover or detail pages.

export type ArtistSortMode = 'default' | 'name-asc' | 'name-desc' | 'tracks-desc' | 'recent-modified';
export type AlbumSortMode = 'default' | 'name-asc' | 'name-desc' | 'artist-asc' | 'artist-desc' | 'recent-modified';
export type PlaylistSortMode = 'default' | 'name-asc' | 'name-desc' | 'tracks-desc' | 'recent-created';

const ARTIST_STORAGE_KEY = 'audion.artist_grid.sort.v1';
const ALBUM_STORAGE_KEY = 'audion.album_grid.sort.v1';
const PLAYLIST_STORAGE_KEY = 'audion.playlist_grid.sort.v1';

const ARTIST_MODES: readonly ArtistSortMode[] = [
    'default',
    'name-asc',
    'name-desc',
    'tracks-desc',
    'recent-modified',
];

const ALBUM_MODES: readonly AlbumSortMode[] = [
    'default',
    'name-asc',
    'name-desc',
    'artist-asc',
    'artist-desc',
    'recent-modified',
];

const PLAYLIST_MODES: readonly PlaylistSortMode[] = [
    'default',
    'name-asc',
    'name-desc',
    'tracks-desc',
    'recent-created',
];

function scopedKey(baseKey: string, scope?: string): string {
    if (!scope || scope === 'default' || scope === 'library') return baseKey;
    return `${baseKey}:${scope}`;
}

function readPersistedMode<T extends string>(key: string, valid: readonly T[], fallback: T): T {
    if (typeof window === 'undefined') return fallback;
    try {
        const raw = window.localStorage.getItem(key);
        if (raw && valid.includes(raw as T)) {
            return raw as T;
        }
    } catch {
        // ignore storage read failures
    }
    return fallback;
}

function writePersistedMode(key: string, value: string): void {
    if (typeof window === 'undefined') return;
    try {
        window.localStorage.setItem(key, value);
    } catch {
        // ignore storage write failures
    }
}

export function getArtistGridSort(scope?: string): ArtistSortMode {
    return readPersistedMode(scopedKey(ARTIST_STORAGE_KEY, scope), ARTIST_MODES, 'default');
}

export function setArtistGridSort(mode: ArtistSortMode, scope?: string): void {
    writePersistedMode(scopedKey(ARTIST_STORAGE_KEY, scope), mode);
}

export function getAlbumGridSort(scope?: string): AlbumSortMode {
    return readPersistedMode(scopedKey(ALBUM_STORAGE_KEY, scope), ALBUM_MODES, 'default');
}

export function setAlbumGridSort(mode: AlbumSortMode, scope?: string): void {
    writePersistedMode(scopedKey(ALBUM_STORAGE_KEY, scope), mode);
}

export function getPlaylistGridSort(scope?: string): PlaylistSortMode {
    return readPersistedMode(scopedKey(PLAYLIST_STORAGE_KEY, scope), PLAYLIST_MODES, 'default');
}

export function setPlaylistGridSort(mode: PlaylistSortMode, scope?: string): void {
    writePersistedMode(scopedKey(PLAYLIST_STORAGE_KEY, scope), mode);
}
