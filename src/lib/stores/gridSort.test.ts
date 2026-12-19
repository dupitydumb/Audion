import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';

function makeStorage() {
    const data = new Map<string, string>();
    return {
        data,
        getItem: (key: string) => data.get(key) ?? null,
        setItem: (key: string, value: string) => {
            data.set(key, value);
        },
        removeItem: (key: string) => {
            data.delete(key);
        },
        clear: () => data.clear(),
    };
}

let storage: ReturnType<typeof makeStorage>;

beforeEach(() => {
    storage = makeStorage();
    vi.resetModules();
    vi.stubGlobal('window', { localStorage: storage });
});

afterEach(() => {
    vi.unstubAllGlobals();
});

describe('gridSort', () => {
    it('defaults to default sort mode when nothing is persisted', async () => {
        const { getArtistGridSort, getAlbumGridSort } = await import('./gridSort');
        expect(getArtistGridSort()).toBe('default');
        expect(getAlbumGridSort()).toBe('default');
    });

    it('persists artist and album sort modes including recent-modified across reloads', async () => {
        const {
            getArtistGridSort,
            setArtistGridSort,
            getAlbumGridSort,
            setAlbumGridSort,
        } = await import('./gridSort');

        setArtistGridSort('recent-modified');
        setAlbumGridSort('name-desc');

        expect(getArtistGridSort()).toBe('recent-modified');
        expect(getAlbumGridSort()).toBe('name-desc');

        vi.resetModules();
        const reloaded = await import('./gridSort');
        expect(reloaded.getArtistGridSort()).toBe('recent-modified');
        expect(reloaded.getAlbumGridSort()).toBe('name-desc');
    });

    it('falls back to default for invalid persisted values', async () => {
        storage.setItem('audion.artist_grid.sort.v1', 'bogus');
        storage.setItem('audion.album_grid.sort.v1', 'tracks-desc');

        const { getArtistGridSort, getAlbumGridSort } = await import('./gridSort');
        expect(getArtistGridSort()).toBe('default');
        expect(getAlbumGridSort()).toBe('default');
    });
});
