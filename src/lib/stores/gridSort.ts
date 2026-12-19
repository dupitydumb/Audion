// Persisted sort state for ArtistGrid and AlbumGrid.
// Keeps the chosen sort order across page/tab switches and app restarts.

export type ArtistSortMode = 'default' | 'name-asc' | 'name-desc' | 'tracks-desc' | 'recent-modified';
export type AlbumSortMode = 'default' | 'name-asc' | 'name-desc' | 'artist-asc' | 'recent-modified';

const ARTIST_STORAGE_KEY = 'audion.artist_grid.sort.v1';
const ALBUM_STORAGE_KEY = 'audion.album_grid.sort.v1';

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
    'recent-modified',
];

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

export function getArtistGridSort(): ArtistSortMode {
    return readPersistedMode(ARTIST_STORAGE_KEY, ARTIST_MODES, 'default');
}

export function setArtistGridSort(mode: ArtistSortMode): void {
    writePersistedMode(ARTIST_STORAGE_KEY, mode);
}

export function getAlbumGridSort(): AlbumSortMode {
    return readPersistedMode(ALBUM_STORAGE_KEY, ALBUM_MODES, 'default');
}

export function setAlbumGridSort(mode: AlbumSortMode): void {
    writePersistedMode(ALBUM_STORAGE_KEY, mode);
}
