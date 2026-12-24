import { describe, it, expect } from 'vitest';
import {
    parseMetadataJson,
    parseTrackMetadata,
    buildExternalMetadataJson,
    getTrackGenre,
    getTrackYear,
    formatSampleRate,
    formatBitDepth,
    formatChannels,
    formatFileSize,
    formatAudioSpecPill,
    formatMetadataKey,
} from './metadata';
import type { Track } from '$lib/api/tauri';

describe('metadata utils', () => {
    it('parses standard, custom, rating, lyrics, and _tech fields', () => {
        const raw = JSON.stringify({
            TrackTitle: 'Nightcall',
            TrackArtist: 'Kavinsky',
            Genre: 'Synthwave; Electronic',
            RecordingDate: '2010-04-02',
            Bpm: '91',
            InitialKey: 'Am',
            Rating: '5',
            EVENT: 'Summer Sonic 2024',
            OCCASION: 'Night Drive',
            Lyrics: 'I am giving you a nightcall...',
            _tech: {
                sample_rate: 96000,
                bit_depth: 24,
                channels: 2,
                file_size: 48234496,
                tag_types: ['Vorbis Comments'],
            },
        });

        const parsed = parseMetadataJson(raw);
        expect(parsed.rating).toBe(5);
        expect(parsed.genre).toBe('Synthwave; Electronic');
        expect(parsed.year).toBe('2010');
        expect(parsed.bpm).toBe('91');
        expect(parsed.initialKey).toBe('Am');
        expect(parsed.lyrics).toBe('I am giving you a nightcall...');
        expect(parsed.tech?.sample_rate).toBe(96000);
        expect(parsed.tech?.bit_depth).toBe(24);
        expect(parsed.customEntries.map((e) => e.key)).toEqual(['EVENT', 'OCCASION']);
        expect(parsed.customEntries[0].label).toBe('Event');
        expect(parsed.entries.some((e) => e.key === '_tech')).toBe(false);
        expect(parsed.entries.some((e) => e.key === 'Lyrics')).toBe(false);
    });

    it('formats audio technical values cleanly', () => {
        expect(formatSampleRate(44100)).toBe('44.1 kHz');
        expect(formatSampleRate(96000)).toBe('96 kHz');
        expect(formatBitDepth(24)).toBe('24-bit');
        expect(formatChannels(2)).toBe('Stereo');
        expect(formatChannels(6)).toBe('5.1 Surround');
        expect(formatFileSize(1048576 * 12.5)).toBe('12.5 MB');
        expect(formatAudioSpecPill({ bit_depth: 24, sample_rate: 96000 })).toBe('24-bit / 96 kHz');
        expect(formatMetadataKey('DYNAMIC_RANGE')).toBe('Dynamic Range');
    });

    it('handles empty or malformed JSON gracefully', () => {
        expect(parseMetadataJson(null).entries).toEqual([]);
        expect(parseMetadataJson('{bad json').rating).toBeNull();
    });

    it('normalizes lowercase and array plugin metadata keys for genre and year', () => {
        const parsed = parseMetadataJson(
            JSON.stringify({
                genres: ['Indie Pop', 'Dream Pop'],
                release_date: '2023-09-15',
            }),
        );
        expect(parsed.genre).toBe('Indie Pop; Dream Pop');
        expect(parsed.year).toBe('2023');

        const parsedSingle = parseMetadataJson(
            JSON.stringify({
                genre: 'Electronic',
                year: 2021,
            }),
        );
        expect(parsedSingle.genre).toBe('Electronic');
        expect(parsedSingle.year).toBe('2021');
    });

    it('falls back to track.genre and builds external metadata_json cleanly', () => {
        const metadataJson = buildExternalMetadataJson({
            genres: ['Synthwave', 'Retrowave'],
            release_date: '2020-05-01',
        });
        expect(metadataJson).toBeTruthy();

        const streamTrack = {
            id: -42,
            path: 'plugin://tidal/123',
            title: 'Sunset',
            artist: 'The Midnight',
            album: 'Endless Summer',
            track_number: 1,
            duration: 240,
            album_id: null,
            genre: 'Synthwave',
            metadata_json: metadataJson ?? null,
        } as Track;

        expect(getTrackGenre(streamTrack)).toBe('Synthwave; Retrowave');
        expect(getTrackYear(streamTrack)).toBe('2020');

        const genreOnlyTrack = {
            ...streamTrack,
            metadata_json: null,
        } as Track;
        expect(parseTrackMetadata(genreOnlyTrack).genre).toBe('Synthwave');
        expect(getTrackGenre(genreOnlyTrack)).toBe('Synthwave');
    });
});
