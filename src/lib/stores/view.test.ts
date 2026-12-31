import { describe, it, expect, beforeEach, vi } from 'vitest';
import { get } from 'svelte/store';

vi.mock('./settings', async () => {
    const { writable } = await import('svelte/store');
    return {
        appSettings: writable({ startupPage: 'home' }),
    };
});

describe('view store Discover routing', () => {
    beforeEach(() => {
        vi.resetModules();
    });

    it('routes Discover tabs (search, mixes, listenbrainz) and preserves history', async () => {
        const {
            currentView,
            goToDiscover,
            goToDailyMixes,
            goToListenBrainz,
            goToDailyMixDetail,
            goBack,
        } = await import('./view');

        goToDiscover();
        expect(get(currentView)).toEqual({ type: 'discover', query: undefined, discoverTab: undefined });

        goToDailyMixes();
        expect(get(currentView)).toEqual({ type: 'discover', discoverTab: 'mixes' });

        goToListenBrainz();
        expect(get(currentView)).toEqual({ type: 'discover', discoverTab: 'listenbrainz' });

        // Passing a search query forces the search tab
        goToDiscover('Daft Punk', 'mixes');
        expect(get(currentView)).toEqual({ type: 'discover', query: 'Daft Punk', discoverTab: 'search' });

        goToDailyMixDetail('daily-mix-1', 'High-Energy Pulse');
        expect(get(currentView)).toEqual({
            type: 'daily-mix-detail',
            dailyMixId: 'daily-mix-1',
            name: 'High-Energy Pulse',
        });

        goBack();
        expect(get(currentView)).toEqual({ type: 'discover', query: 'Daft Punk', discoverTab: 'search' });

        goBack();
        expect(get(currentView)).toEqual({ type: 'discover', discoverTab: 'listenbrainz' });
    });
});
