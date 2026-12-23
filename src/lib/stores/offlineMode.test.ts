import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { get } from 'svelte/store';

const mockInvoke = vi.fn();
const mockFetch = vi.fn();

vi.mock('@tauri-apps/api/core', () => ({
    invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock('$lib/stores/customArtwork', () => ({
    hasCustomArtworkForTrack: () => false,
}));

vi.mock('$lib/stores/websocket', () => ({
    wsStore: {
        disconnect: vi.fn(),
    },
}));

describe('offline mode and update/provider network gating', () => {
    const storage = new Map<string, string>();

    beforeEach(() => {
        storage.clear();
        mockInvoke.mockReset();
        mockFetch.mockReset();
        vi.stubGlobal('window', {});
        vi.stubGlobal('fetch', mockFetch);
        vi.stubGlobal('localStorage', {
            getItem: (key: string) => storage.get(key) ?? null,
            setItem: (key: string, value: string) => {
                storage.set(key, value);
            },
            removeItem: (key: string) => {
                storage.delete(key);
            },
        });
    });

    afterEach(() => {
        vi.unstubAllGlobals();
        vi.resetModules();
    });

    it('defaults checkUpdatesOnStartup=true and offlineMode=false and persists changes', async () => {
        const { appSettings } = await import('./settings');
        expect(get(appSettings).checkUpdatesOnStartup).toBe(true);
        expect(get(appSettings).offlineMode).toBe(false);

        appSettings.setCheckUpdatesOnStartup(false);
        appSettings.setOfflineMode(true);

        expect(get(appSettings).checkUpdatesOnStartup).toBe(false);
        expect(get(appSettings).offlineMode).toBe(true);

        const saved = JSON.parse(storage.get('audion_settings') || '{}');
        expect(saved.checkUpdatesOnStartup).toBe(false);
        expect(saved.offlineMode).toBe(true);
    });

    it('blocks audion-api charts and telemetry requests in offline mode', async () => {
        const { appSettings } = await import('./settings');
        const { fetchAllLatestCharts, fetchPluginStats, pingPluginInstall } = await import('$lib/api/audion-api');
        const { getCachedCharts, clearChartsCache } = await import('./home');

        clearChartsCache();
        appSettings.setOfflineMode(true);

        expect(await fetchAllLatestCharts()).toEqual([]);
        expect(await getCachedCharts()).toEqual([]);
        expect(await fetchPluginStats()).toEqual([]);
        await pingPluginInstall('example-plugin');

        expect(mockFetch).not.toHaveBeenCalled();
    });

    it('blocks GitHub update checks and cover lookups in offline mode', async () => {
        const { appSettings } = await import('./settings');
        const { updates } = await import('./updates');
        const { fetchTrackCover } = await import('$lib/services/cover-fetcher');

        appSettings.setOfflineMode(true);

        await updates.checkUpdate();
        const cover = await fetchTrackCover({
            id: 1,
            path: '/music/test.flac',
            title: 'Test',
            artist: 'Artist',
            album: 'Album',
        } as any);

        expect(cover).toBeNull();
        expect(mockInvoke).not.toHaveBeenCalled();
        expect(mockFetch).not.toHaveBeenCalled();
    });

    it('tracks MusicBrainz enabled state via globalProviders.isProviderEnabled', async () => {
        const { globalProviders } = await import('$lib/plugins/providers');
        expect(globalProviders.isProviderEnabled('metadata', 'musicbrainz')).toBe(true);

        globalProviders.setProviderEnabled('metadata', 'musicbrainz', false);
        expect(globalProviders.isProviderEnabled('metadata', 'musicbrainz')).toBe(false);

        globalProviders.setProviderEnabled('metadata', 'musicbrainz', true);
        expect(globalProviders.isProviderEnabled('metadata', 'musicbrainz')).toBe(true);
    });
});
