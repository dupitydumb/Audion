import { describe, it, expect, vi } from 'vitest';
import type { Track } from '$lib/api/tauri';
import type { MetadataProvider } from '$lib/plugins/providers';
import {
    normalizePluginEnrichFields,
    scorePluginTrackMatch,
    enrichTrackWithProviders,
    enrichAlbumWithProviders,
    enrichArtistWithProviders,
} from './enricher';

vi.mock('$lib/api/tauri', () => ({
    lookupTrackMetadataAll: vi.fn(async () => ({
        found: true,
        providers_matched: ['MusicBrainz'],
        fields: {
            Label: { value: 'Record Makers', source: 'MusicBrainz' },
        },
        cover_url: null,
    })),
    getReleaseMbInfo: vi.fn(async () => ({
        mbid: 'mb-rel-1',
        year: '2013',
        country: 'FR',
        label: 'Record Makers',
        release_type: 'Album',
    })),
    getArtistMusicBrainzInfo: vi.fn(async () => ({
        mbid: 'mb-art-1',
        name: 'Kavinsky',
        disambiguation: 'French synthwave musician',
        genres: ['Synthwave', 'Electronic'],
        wikipedia_url: 'https://en.wikipedia.org/wiki/Kavinsky',
        bio: 'Vincent Belorgey, known professionally as Kavinsky.',
    })),
    proxyFetch: vi.fn(async () => ({ status: 404, headers: {}, body: '' })),
}));

const sampleTrack: Track = {
    id: 1,
    path: '/music/nightcall.flac',
    title: 'Nightcall',
    artist: 'Kavinsky',
    album: 'OutRun',
    track_number: 1,
    duration: 258,
    album_id: 1,
    format: 'FLAC',
    bitrate: 1000,
    metadata_json: null,
};

describe('plugin metadata enricher service', () => {
    it('normalizes enrichTrack fields and custom tags cleanly', () => {
        const res = normalizePluginEnrichFields({
            title: 'Nightcall',
            genre: ['Synthwave', 'Electronic'],
            bpm: 91,
            initial_key: 'Am',
            mood: 'Dark',
            explicit: true,
            tags: {
                EVENT: 'Drive Soundtrack',
                _internal: 'skip me',
            },
        });

        expect(res.fields.Genre).toBe('Synthwave; Electronic');
        expect(res.fields.Bpm).toBe('91');
        expect(res.fields.InitialKey).toBe('Am');
        expect(res.fields.Mood).toBe('Dark');
        expect(res.fields.ParentalAdvisory).toBe('Explicit');
        expect(res.fields.EVENT).toBe('Drive Soundtrack');
        expect(res.fields._internal).toBeUndefined();
    });

    it('scores fuzzy matches accurately', () => {
        expect(scorePluginTrackMatch('Kavinsky', 'Nightcall', 'Kavinsky', 'Nightcall (Remastered)')).toBeGreaterThanOrEqual(40);
        expect(scorePluginTrackMatch('Kavinsky', 'Nightcall', 'Other Artist', 'Unrelated')).toBeLessThan(0);
    });

    it('merges built-in providers with plugin enrichTrack and search fallback', async () => {
        const enrichPlugin: MetadataProvider = {
            id: 'vgmdb-enricher',
            name: 'VGMdb',
            search: async () => ({}),
            enrichTrack: async () => ({
                mood: 'Atmospheric',
                initial_key: 'Am',
                tags: { EVENT: 'Live 2024' },
            }),
        };

        const searchPlugin: MetadataProvider = {
            id: 'tidal-meta',
            name: 'Tidal',
            search: async () => ({
                tracks: [
                    {
                        id: 't-1',
                        title: 'Nightcall',
                        artist: 'Kavinsky',
                        album: 'OutRun',
                        isrc: 'FRZ111000010',
                    },
                ],
            }),
        };

        const merged = await enrichTrackWithProviders(sampleTrack, {
            builtInProviders: ['musicbrainz'],
            includePlugins: true,
            pluginProvidersOverride: [enrichPlugin, searchPlugin],
        });

        expect(merged.found).toBe(true);
        expect(merged.providers_matched).toEqual(['MusicBrainz', 'VGMdb', 'Tidal']);
        expect(merged.fields.Label).toEqual({ value: 'Record Makers', source: 'MusicBrainz' });
        expect(merged.fields.Mood).toEqual({ value: 'Atmospheric', source: 'VGMdb' });
        expect(merged.fields.EVENT).toEqual({ value: 'Live 2024', source: 'VGMdb' });
        expect(merged.fields.Isrc).toEqual({ value: 'FRZ111000010', source: 'Tidal' });
    });

    it('enriches albums and artists across built-in and plugin providers', async () => {
        const plugin: MetadataProvider = {
            id: 'custom-meta',
            name: 'CustomDB',
            search: async () => ({}),
            enrichAlbum: async () => ({
                style: 'Outrun',
                tags: { EDITION: 'Deluxe' },
            }),
            enrichArtist: async () => ({
                country: 'France',
                tags: { SCENE: 'French Touch' },
            }),
        };

        const albumRes = await enrichAlbumWithProviders(
            { id: 10, name: 'OutRun', artist: 'Kavinsky', art_data: null, art_path: null },
            'Kavinsky',
            { builtInProviders: ['musicbrainz'], includePlugins: true, pluginProvidersOverride: [plugin] },
        );
        expect(albumRes.found).toBe(true);
        expect(albumRes.fields.Label).toEqual({ value: 'Record Makers', source: 'MusicBrainz' });
        expect(albumRes.fields.STYLE).toEqual({ value: 'Outrun', source: 'CustomDB' });
        expect(albumRes.fields.EDITION).toEqual({ value: 'Deluxe', source: 'CustomDB' });

        const artistRes = await enrichArtistWithProviders('Kavinsky', {
            builtInProviders: ['musicbrainz'],
            includePlugins: true,
            pluginProvidersOverride: [plugin],
        });
        expect(artistRes.found).toBe(true);
        expect(artistRes.fields.Genre).toEqual({ value: 'Synthwave; Electronic', source: 'MusicBrainz' });
        expect(artistRes.fields.ReleaseCountry).toEqual({ value: 'France', source: 'CustomDB' });
        expect(artistRes.fields.SCENE).toEqual({ value: 'French Touch', source: 'CustomDB' });
    });

    it('enriches non-local plugin tracks, propagates cover_url, and isolates failing plugins (ME-02, ME-13)', async () => {
        const externalTrack: Track = {
            ...sampleTrack,
            id: -42,
            path: 'youtube-music://MV_3Dpw-BRY',
            source_type: 'youtube-music',
            external_id: 'MV_3Dpw-BRY',
            cover_url: null,
        };

        const brokenPlugin: MetadataProvider = {
            id: 'broken-enricher',
            name: 'BrokenDB',
            search: async () => {
                throw new Error('503 Service Unavailable');
            },
            enrichTrack: async () => {
                throw new Error('Plugin timeout');
            },
        };

        const coverPlugin: MetadataProvider = {
            id: 'cover-enricher',
            name: 'CoverDB',
            search: async () => ({}),
            enrichTrack: async () => ({
                bpm: 91,
                cover_url: 'https://cdn.example.com/outrun-hq.jpg',
                label: 'Should Not Overwrite Built-In',
            }),
        };

        const merged = await enrichTrackWithProviders(externalTrack, {
            builtInProviders: ['musicbrainz'],
            includePlugins: true,
            pluginProvidersOverride: [brokenPlugin, coverPlugin],
        });

        expect(merged.found).toBe(true);
        // Built-in provider Label wins over plugin Label (first-writer priority)
        expect(merged.fields.Label).toEqual({ value: 'Record Makers', source: 'MusicBrainz' });
        // Plugin fills missing BPM & cover_url even when another plugin throws
        expect(merged.fields.Bpm).toEqual({ value: '91', source: 'CoverDB' });
        expect(merged.cover_url).toBe('https://cdn.example.com/outrun-hq.jpg');
    });
});
