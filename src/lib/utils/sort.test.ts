import { describe, it, expect } from 'vitest';
import type { Album, Artist, Playlist, Track } from '$lib/api/tauri';
import {
    compareNatural,
    parseTimestampMs,
    sortAlbums,
    sortArtists,
    sortPlaylists,
    sortTracks,
} from './sort';

function makeTrack(overrides: Partial<Track>): Track {
    return {
        id: 1,
        path: '/music/test.flac',
        title: 'Test',
        artist: 'Artist',
        album: 'Album',
        track_number: 1,
        disc_number: 1,
        duration: 180,
        album_id: 1,
        format: 'FLAC',
        bitrate: 900,
        source_type: 'local',
        date_added: '2026-01-10 12:00:00',
        ...overrides,
    };
}

describe('sort utilities', () => {
    it('compares strings naturally with numeric awareness', () => {
        expect(compareNatural('Track 2', 'Track 10')).toBeLessThan(0);
        expect(compareNatural('alpha', 'Alpha')).toBe(0);
    });

    it('parses SQLite datetime, ISO-8601, and unix timestamps consistently', () => {
        const sqliteTs = parseTimestampMs('2026-01-15 10:00:00');
        const isoTs = parseTimestampMs('2026-01-15T10:00:00Z');
        const isoLater = parseTimestampMs('2026-01-15T10:00:01.000Z');
        expect(sqliteTs).toBe(isoTs);
        expect(isoLater!).toBeGreaterThan(sqliteTs!);
        expect(parseTimestampMs('')).toBeNull();
        expect(parseTimestampMs(null)).toBeNull();
    });

    it('sorts track_number by disc_number first and sinks missing track numbers (never using synthetic IDs)', () => {
        const tracks = [
            makeTrack({ id: 2_000_000_005, title: 'No Number Subsonic', track_number: null, disc_number: null, source_type: 'subsonic' }),
            makeTrack({ id: -1000001, title: 'No Number Plugin', track_number: null, disc_number: null, source_type: 'tidal' }),
            makeTrack({ id: 3, title: 'Disc 2 Track 1', disc_number: 2, track_number: 1 }),
            makeTrack({ id: 2, title: 'Disc 1 Track 2', disc_number: 1, track_number: 2 }),
            makeTrack({ id: 1, title: 'Disc 1 Track 1', disc_number: 1, track_number: 1 }),
        ];

        const asc = sortTracks(tracks, 'track_number', 'asc');
        expect(asc.map((t) => t.title)).toEqual([
            'Disc 1 Track 1',
            'Disc 1 Track 2',
            'Disc 2 Track 1',
            'No Number Plugin',
            'No Number Subsonic',
        ]);

        const desc = sortTracks(tracks, 'track_number', 'desc');
        expect(desc.map((t) => t.title)).toEqual([
            'Disc 2 Track 1',
            'Disc 1 Track 2',
            'Disc 1 Track 1',
            'No Number Plugin',
            'No Number Subsonic',
        ]);
    });

    it('sinks missing/null values to the bottom in both asc and desc for date_added and bitrate', () => {
        const tracks = [
            makeTrack({ id: 1, title: 'No Date', date_added: null, bitrate: null }),
            makeTrack({ id: 2, title: 'Older SQLite', date_added: '2026-01-10 08:00:00', bitrate: 320 }),
            makeTrack({ id: 3, title: 'Newer ISO', date_added: '2026-01-10T09:00:00Z', bitrate: 1411 }),
        ];

        expect(sortTracks(tracks, 'date_added', 'desc').map((t) => t.title)).toEqual([
            'Newer ISO',
            'Older SQLite',
            'No Date',
        ]);
        expect(sortTracks(tracks, 'date_added', 'asc').map((t) => t.title)).toEqual([
            'Older SQLite',
            'Newer ISO',
            'No Date',
        ]);
        expect(sortTracks(tracks, 'bitrate', 'asc').map((t) => t.title)).toEqual([
            'Older SQLite',
            'Newer ISO',
            'No Date',
        ]);
    });

    it('applies deterministic tie-breakers when sorting by artist', () => {
        const tracks = [
            makeTrack({ id: 1, artist: 'Daft Punk', album: 'Discovery', disc_number: 1, track_number: 2, title: 'Aerodynamic' }),
            makeTrack({ id: 2, artist: 'Daft Punk', album: 'Discovery', disc_number: 1, track_number: 1, title: 'One More Time' }),
            makeTrack({ id: 3, artist: 'Air', album: 'Moon Safari', disc_number: 1, track_number: 1, title: 'La Femme' }),
        ];

        expect(sortTracks(tracks, 'artist', 'asc').map((t) => t.title)).toEqual([
            'La Femme',
            'One More Time',
            'Aerodynamic',
        ]);
    });

    it('sorts albums, artists, and playlists naturally and sinks missing timestamps', () => {
        const albums: Album[] = [
            { id: 1, name: 'Album 10', artist: 'Beta', art_data: null, last_modified: null },
            { id: 2, name: 'Album 2', artist: 'Alpha', art_data: null, last_modified: 2000 },
            { id: 3, name: 'Album 1', artist: null, art_data: null, last_modified: 5000 },
        ];
        expect(sortAlbums(albums, 'name-asc').map((a) => a.name)).toEqual(['Album 1', 'Album 2', 'Album 10']);
        expect(sortAlbums(albums, 'artist-asc').map((a) => a.name)).toEqual(['Album 2', 'Album 10', 'Album 1']);
        expect(sortAlbums(albums, 'recent-modified').map((a) => a.name)).toEqual(['Album 1', 'Album 2', 'Album 10']);

        const artists: Artist[] = [
            { name: 'Artist 10', track_count: 5, album_count: 1, last_modified: 100 },
            { name: 'Artist 2', track_count: 20, album_count: 2, last_modified: null },
        ];
        expect(sortArtists(artists, 'name-asc').map((a) => a.name)).toEqual(['Artist 2', 'Artist 10']);
        expect(sortArtists(artists, 'tracks-desc').map((a) => a.name)).toEqual(['Artist 2', 'Artist 10']);
        expect(sortArtists(artists, 'recent-modified').map((a) => a.name)).toEqual(['Artist 10', 'Artist 2']);

        const playlists: Playlist[] = [
            { id: 1, name: 'Mix 10', created_at: '2026-01-01 00:00:00' },
            { id: 2, name: 'Mix 2', created_at: '2026-02-01T00:00:00Z' },
        ];
        expect(sortPlaylists(playlists, 'name-asc').map((p) => p.name)).toEqual(['Mix 2', 'Mix 10']);
        expect(sortPlaylists(playlists, 'tracks-desc', { 1: 50, 2: 10 }).map((p) => p.name)).toEqual(['Mix 10', 'Mix 2']);
        expect(sortPlaylists(playlists, 'recent-created').map((p) => p.name)).toEqual(['Mix 2', 'Mix 10']);
    });
});
