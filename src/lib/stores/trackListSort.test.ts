import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';

const STORAGE_KEY = 'audion.tracklist.sort.v1';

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

describe('trackListSort', () => {
    it('returns natural order for unknown scopes', async () => {
        const { getTrackListSort, DEFAULT_TRACKLIST_SORT } = await import('./trackListSort');
        expect(getTrackListSort('tracks')).toEqual(DEFAULT_TRACKLIST_SORT);
    });

    it('persists sort state per scope and restores it after a reload', async () => {
        const { getTrackListSort, setTrackListSort } = await import('./trackListSort');
        setTrackListSort('tracks', { field: 'date_added', direction: 'desc' });

        expect(getTrackListSort('tracks')).toEqual({ field: 'date_added', direction: 'desc' });
        expect(getTrackListSort('liked-songs')).toEqual({ field: null, direction: 'asc' });

        // Simulate an app restart: a fresh module reads localStorage.
        vi.resetModules();
        const reloaded = await import('./trackListSort');
        expect(reloaded.getTrackListSort('tracks')).toEqual({
            field: 'date_added',
            direction: 'desc',
        });
    });

    it('ignores corrupt or invalid persisted state', async () => {
        storage.setItem(STORAGE_KEY, '{not json');
        let mod = await import('./trackListSort');
        expect(mod.getTrackListSort('tracks').field).toBeNull();

        vi.resetModules();
        storage.setItem(
            STORAGE_KEY,
            JSON.stringify({
                tracks: { field: 'bogus', direction: 'asc' },
                liked: { field: 'title', direction: 'sideways' },
            }),
        );
        mod = await import('./trackListSort');
        expect(mod.getTrackListSort('tracks').field).toBeNull();
        expect(mod.getTrackListSort('liked').field).toBeNull();
    });
});
