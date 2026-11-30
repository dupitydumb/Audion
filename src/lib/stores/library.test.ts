import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';

const mockGetLibrary = vi.fn();
const mockGetLibrarySummary = vi.fn();
const mockGetPlaylists = vi.fn();
const mockGetPlaylistTrackCounts = vi.fn();
const mockGetTracksPaginated = vi.fn();
const mockGetAlbumsPaginated = vi.fn();

vi.mock('$lib/api/tauri', () => ({
    getLibrary: (...args: unknown[]) => mockGetLibrary(...args),
    getLibrarySummary: (...args: unknown[]) => mockGetLibrarySummary(...args),
    getPlaylists: (...args: unknown[]) => mockGetPlaylists(...args),
    getPlaylistTracks: vi.fn().mockResolvedValue([]),
    getPlaylistTrackCounts: (...args: unknown[]) => mockGetPlaylistTrackCounts(...args),
    getAlbumCoverSrc: vi.fn((cover?: string | null) => cover ?? null),
    getAlbumArtSrc: vi.fn((art?: string | null) => art ?? null),
    getTracksPaginated: (...args: unknown[]) => mockGetTracksPaginated(...args),
    getAlbumsPaginated: (...args: unknown[]) => mockGetAlbumsPaginated(...args),
    searchLibrary: vi.fn().mockResolvedValue({ tracks: [], albums: [], artists: [] }),
    convertFileSrc: vi.fn((p: string) => p),
}));

vi.mock('./customArtwork', () => ({
    customArtworks: { subscribe: (fn: (v: Record<string, string>) => void) => { fn({}); return () => {}; } },
    getCustomArtworkSync: vi.fn(() => null),
    notifyCoverChange: vi.fn(),
}));

vi.mock('./playlistCovers', () => ({
    playlistCovers: { subscribe: (fn: (v: Record<number, string>) => void) => { fn({}); return () => {}; } },
    getPlaylistCoverSync: vi.fn(() => null),
}));

function makeTrack(id: number, overrides: Partial<Track> = {}): Track {
    return {
        id,
        path: `/music/track-${id}.flac`,
        title: `Track ${id}`,
        artist: 'Artist A',
        album: 'Album A',
        track_number: id,
        disc_number: 1,
        duration: 180,
        album_id: 1,
        format: 'FLAC',
        bitrate: 900,
        cover_url: null,
        ...overrides,
    };
}

describe('library store performance optimizations', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        mockGetLibrarySummary.mockResolvedValue({
            track_count: 2,
            album_count: 1,
            artists: [{ name: 'Artist A', track_count: 2, album_count: 1 }],
        });
        mockGetTracksPaginated.mockResolvedValue([
            makeTrack(1),
            makeTrack(2, { format: null, bitrate: null }),
        ]);
        mockGetAlbumsPaginated.mockResolvedValue([
            { id: 1, name: 'Album A', artist: 'Artist A', art_data: null },
        ]);
        mockGetPlaylists.mockResolvedValue([]);
        mockGetPlaylistTrackCounts.mockResolvedValue({});
    });

    it('loadLibrary uses getLibrarySummary instead of full getLibrary dump', async () => {
        const lib = await import('./library');
        await lib.loadLibrary();

        expect(mockGetLibrarySummary).toHaveBeenCalledTimes(1);
        expect(mockGetLibrary).not.toHaveBeenCalled();
        expect(get(lib.trackCount)).toBe(2);
        expect(get(lib.albumCount)).toBe(1);
        expect(get(lib.artists)).toHaveLength(1);
        expect(get(lib.tracks)).toHaveLength(2);
    });

    it('updateTrackDurationInMemory updates only when changed and preserves reference on miss/no-op', async () => {
        const lib = await import('./library');
        await lib.loadLibrary();

        const beforeRef = get(lib.tracks);

        // Missing track ID should be a no-op
        lib.updateTrackDurationInMemory(999, 240);
        expect(get(lib.tracks)).toBe(beforeRef);

        // Same duration should be a no-op
        lib.updateTrackDurationInMemory(1, 180);
        expect(get(lib.tracks)).toBe(beforeRef);

        // Changed duration updates the target track only
        lib.updateTrackDurationInMemory(1, 215);
        const after = get(lib.tracks);
        expect(after).not.toBe(beforeRef);
        expect(after[0].duration).toBe(215);
        expect(after[1]).toBe(beforeRef[1]);
    });

    it('updateTrackAudioInfoInMemory updates only changed format/bitrate and preserves reference on no-op', async () => {
        const lib = await import('./library');
        await lib.loadLibrary();

        const beforeRef = get(lib.tracks);

        lib.updateTrackAudioInfoInMemory(999, 'OPUS', 128);
        expect(get(lib.tracks)).toBe(beforeRef);

        lib.updateTrackAudioInfoInMemory(1, 'FLAC', 900);
        expect(get(lib.tracks)).toBe(beforeRef);

        lib.updateTrackAudioInfoInMemory(2, 'OPUS', 160);
        const after = get(lib.tracks);
        expect(after).not.toBe(beforeRef);
        expect(after[1].format).toBe('OPUS');
        expect(after[1].bitrate).toBe(160);
        expect(after[0]).toBe(beforeRef[0]);
    });

    it('removeTracksByIds removes deleted tracks and decrements trackCount', async () => {
        const lib = await import('./library');
        await lib.loadLibrary();

        expect(get(lib.tracks)).toHaveLength(2);
        expect(get(lib.trackCount)).toBe(2);

        lib.removeTracksByIds([1]);
        const remaining = get(lib.tracks);
        expect(remaining).toHaveLength(1);
        expect(remaining[0].id).toBe(2);
        expect(get(lib.trackCount)).toBe(1);
    });
});
