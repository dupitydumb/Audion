import { describe, it, expect, beforeEach, vi } from 'vitest';
import { get } from 'svelte/store';
import type { RadioStation } from './radio';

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

const sampleStation: RadioStation = {
    stationuuid: 'uuid-lofi-1',
    name: 'Lofi Beats Radio',
    url: 'https://stream.example.com/lofi.mp3',
    url_resolved: 'https://cdn.example.com/lofi.mp3',
    favicon: 'https://cdn.example.com/icon.png',
    tags: 'lofi,chill,beats,study',
    country: 'Japan',
    countrycode: 'JP',
    language: 'english',
    codec: 'MP3',
    bitrate: 192,
    votes: 1200,
};

describe('radio store & Radio Browser client (Wave 4)', () => {
    beforeEach(() => {
        vi.resetModules();
        vi.restoreAllMocks();
        const ls = makeLocalStorage();
        vi.stubGlobal('window', { localStorage: ls });
        vi.stubGlobal('localStorage', ls);
    });

    it('converts a RadioStation to a deterministic Track with resolved stream URL and metadata', async () => {
        const { radioStationToTrack } = await import('./radio');

        const t1 = radioStationToTrack(sampleStation);
        const t2 = radioStationToTrack(sampleStation);

        expect(t1.id).toBe(t2.id);
        expect(t1.path).toBe('https://cdn.example.com/lofi.mp3');
        expect(t1.title).toBe('Lofi Beats Radio');
        expect(t1.artist).toBe('Japan · MP3 · 192 kbps');
        expect(t1.album).toBe('lofi, chill, beats');
        expect(t1.genre).toBe('lofi');
        expect(t1.source_type).toBe('url');
        expect(t1.external_id).toBe('radio:uuid-lofi-1');
    });

    it('toggles and persists favorite stations', async () => {
        const { radioFavorites } = await import('./radio');

        expect(radioFavorites.isFavorite(sampleStation.stationuuid)).toBe(false);
        expect(radioFavorites.toggle(sampleStation)).toBe(true);
        expect(radioFavorites.isFavorite(sampleStation.stationuuid)).toBe(true);
        expect(get(radioFavorites)).toHaveLength(1);

        // Reload from localStorage
        vi.resetModules();
        const reloaded = await import('./radio');
        expect(reloaded.radioFavorites.isFavorite(sampleStation.stationuuid)).toBe(true);

        // Toggle off
        expect(reloaded.radioFavorites.toggle(sampleStation)).toBe(false);
        expect(get(reloaded.radioFavorites)).toHaveLength(0);
    });

    it('fails over across Radio Browser mirrors and filters out stations without URLs', async () => {
        const fetchMock = vi.fn()
            .mockRejectedValueOnce(new Error('Mirror 1 down'))
            .mockResolvedValueOnce({
                ok: true,
                json: async () => [
                    sampleStation,
                    { ...sampleStation, stationuuid: 'broken', url: '', url_resolved: '' },
                ],
            });
        vi.stubGlobal('fetch', fetchMock);

        const { fetchTopRadioStations, searchRadioStations } = await import('./radio');

        const top = await fetchTopRadioStations(20);
        expect(fetchMock).toHaveBeenCalledTimes(2);
        expect(top).toHaveLength(1);
        expect(top[0].stationuuid).toBe('uuid-lofi-1');

        fetchMock.mockResolvedValueOnce({
            ok: true,
            json: async () => [sampleStation],
        });
        const results = await searchRadioStations({ name: 'Lofi', tag: 'chill', limit: 10 });
        expect(results).toHaveLength(1);
        const lastUrl = String(fetchMock.mock.calls[2][0]);
        expect(lastUrl).toContain('/stations/search?');
        expect(lastUrl).toContain('name=Lofi');
        expect(lastUrl).toContain('tag=chill');
        expect(lastUrl).toContain('limit=10');
    });

    it('throws a clean error when all Radio Browser mirrors fail', async () => {
        vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('Network offline')));
        const { fetchTopRadioStations } = await import('./radio');

        await expect(fetchTopRadioStations(10)).rejects.toThrow('Network offline');
    });
});

describe('radio platform compatibility', () => {
    const httpMp3 = {
        stationuuid: 'u-http',
        name: 'HTTP Station',
        url: 'http://stream.example.com/live.mp3',
        url_resolved: 'http://stream.example.com/live.mp3',
        favicon: '',
        tags: 'pop',
        country: 'US',
        countrycode: 'US',
        language: 'english',
        codec: 'MP3',
        bitrate: 128,
        votes: 10,
    };
    const httpsOgg = {
        ...httpMp3,
        stationuuid: 'u-ogg',
        name: 'OGG Station',
        url: 'https://stream.example.com/live.ogg',
        url_resolved: 'https://stream.example.com/live.ogg',
        codec: 'OGG',
    };
    const httpsAac = {
        ...httpMp3,
        stationuuid: 'u-aac',
        name: 'AAC Station',
        url: 'https://stream.example.com/live.aac',
        url_resolved: 'https://stream.example.com/live.aac',
        codec: 'AAC',
    };

    it('flags HTTP streams on HTTPS pages and OGG/FLAC streams on iOS', async () => {
        const { getRadioStationCompatibility } = await import('./radio');
        expect(getRadioStationCompatibility(httpMp3, { httpsPage: true, isIOS: false }).isInsecureHttp).toBe(true);
        expect(getRadioStationCompatibility(httpMp3, { httpsPage: false, isIOS: false }).compatible).toBe(true);
        expect(getRadioStationCompatibility(httpsOgg, { httpsPage: true, isIOS: true }).isUnsupportedIosCodec).toBe(true);
        expect(getRadioStationCompatibility(httpsAac, { httpsPage: true, isIOS: true }).compatible).toBe(true);
    });

    it('sorts compatible stations ahead of incompatible ones', async () => {
        const { sortStationsByCompatibility } = await import('./radio');
        const sorted = sortStationsByCompatibility([httpMp3, httpsOgg, httpsAac], { httpsPage: true, isIOS: true });
        expect(sorted[0].stationuuid).toBe('u-aac');
    });

    it('gates Internet Radio behind appSettings.radioEnabled (disabled by default)', async () => {
        const { readFileSync } = await import('node:fs');
        const { resolve } = await import('node:path');
        const settingsSrc = readFileSync(resolve(process.cwd(), 'src/lib/stores/settings.ts'), 'utf8');
        const generalSrc = readFileSync(resolve(process.cwd(), 'src/lib/components/settings/GeneralSection.svelte'), 'utf8');
        const sidebarSrc = readFileSync(resolve(process.cwd(), 'src/lib/components/Sidebar.svelte'), 'utf8');
        const mobileLibSrc = readFileSync(resolve(process.cwd(), 'src/lib/components/MobileLibraryAll.svelte'), 'utf8');
        const mainViewSrc = readFileSync(resolve(process.cwd(), 'src/lib/components/MainView.svelte'), 'utf8');

        expect(settingsSrc).toContain('radioEnabled: false');
        expect(settingsSrc).toContain('setRadioEnabled(enabled: boolean)');
        expect(generalSrc).toContain('id="setting-radio-enabled"');
        expect(generalSrc).toContain('appSettings.setRadioEnabled');
        expect(sidebarSrc).toContain('{#if $appSettings.radioEnabled}');
        expect(mobileLibSrc).toContain('{#if $appSettings.radioEnabled}');
        expect(mainViewSrc).toContain('$currentView.type === "radio" && $appSettings.radioEnabled');
    });
});
