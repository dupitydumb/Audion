import { describe, it, expect, beforeEach, vi } from 'vitest';
import { get } from 'svelte/store';

function makeLocalStorage() {
    const data = new Map<string, string>();
    return {
        get length() { return data.size; },
        key(i: number) { return Array.from(data.keys())[i] ?? null; },
        getItem(k: string) { return data.has(k) ? data.get(k)! : null; },
        setItem(k: string, v: string) { data.set(k, String(v)); },
        removeItem(k: string) { data.delete(k); },
        clear() { data.clear(); },
    };
}

describe('view navigation for Wave 1 & Wave 4 views', () => {
    beforeEach(() => {
        vi.resetModules();
        const ls = makeLocalStorage();
        vi.stubGlobal('window', { localStorage: ls });
        vi.stubGlobal('localStorage', ls);
    });

    it('navigates to folders, genres, smart-playlist-detail, and radio views with back/forward history', async () => {
        const {
            currentView,
            goToFolders,
            goToGenres,
            goToSmartPlaylistDetail,
            goToRadio,
            goBack,
            goForward,
        } = await import('./view');

        goToFolders();
        expect(get(currentView)).toEqual({ type: 'folders' });

        goToGenres();
        expect(get(currentView)).toEqual({ type: 'genres' });

        goToSmartPlaylistDetail('builtin-lossless');
        expect(get(currentView)).toEqual({ type: 'smart-playlist-detail', smartPlaylistId: 'builtin-lossless' });

        goToRadio();
        expect(get(currentView)).toEqual({ type: 'radio' });

        goBack();
        expect(get(currentView)).toEqual({ type: 'smart-playlist-detail', smartPlaylistId: 'builtin-lossless' });

        goBack();
        expect(get(currentView)).toEqual({ type: 'genres' });

        goForward();
        expect(get(currentView)).toEqual({ type: 'smart-playlist-detail', smartPlaylistId: 'builtin-lossless' });
    });
});
