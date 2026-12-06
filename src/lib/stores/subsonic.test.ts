import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

const mockInvoke = vi.fn();

vi.mock('@tauri-apps/api/core', () => ({
    invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock('$lib/api/tauri', async (importOriginal) => {
    const actual = await importOriginal<typeof import('$lib/api/tauri')>();
    return {
        ...actual,
        isTauri: () => true,
        listen: vi.fn(async () => () => {}),
    };
});

vi.mock('$lib/stores/library', () => ({
    loadLibrary: vi.fn(),
    tracks: { subscribe: vi.fn(() => () => {}) },
}));

vi.mock('$lib/stores/plugin-store', () => ({
    pluginStore: { getRuntime: () => null },
}));

vi.mock('$lib/stores/settings', () => ({
    appSettings: { subscribe: vi.fn(() => () => {}) },
}));

vi.mock('$lib/stores/mobile', () => ({
    isMobilePlatform: { subscribe: vi.fn(() => () => {}) },
}));

vi.mock('$lib/stores/toast', () => ({
    addToast: vi.fn(),
}));

vi.mock('$lib/lyrics', () => ({
    lyricsManager: { fetchLyrics: vi.fn() },
}));

import {
    filterTracksBySource,
    filterAlbumsBySource,
    filterArtistsBySource,
    extractSubsonicSongId,
    subsonicConfig,
    subsonicPlaylistMappings,
    syncPlaylistChangeToSubsonic,
} from './subsonic';
import { canDownload } from '$lib/services/downloadService';

describe('subsonic native library helpers', () => {
    beforeEach(() => {
        mockInvoke.mockReset();
        subsonicConfig.set({
            url: 'https://music.example.com',
            username: 'alice',
            password_set: true,
            enabled: true,
            auto_sync: true,
            max_bitrate: null,
            last_sync_at: null,
        });
        subsonicPlaylistMappings.set(new Map([[42, 'sub-pl-9']]));
    });

    it('filters tracks by source (all / local / subsonic)', () => {
        const list = [
            { id: 1, source_type: 'local' },
            { id: 2, source_type: 'subsonic' },
            { id: 3, source_type: null },
            { id: 4, source_type: 'subsonic' },
        ];

        expect(filterTracksBySource(list, 'all')).toHaveLength(4);
        expect(filterTracksBySource(list, 'local').map((t) => t.id)).toEqual([1, 3]);
        expect(filterTracksBySource(list, 'subsonic').map((t) => t.id)).toEqual([2, 4]);
    });

    it('filters albums by linked track source_type', () => {
        const albumList = [
            { id: 10, name: 'LocalLP' },
            { id: 20, name: 'RemoteLP' },
            { id: 30, name: 'HybridLP' },
            { id: 40, name: 'EmptyLP' },
        ];
        const trackList = [
            { album_id: 10, source_type: 'local' },
            { album_id: 20, source_type: 'subsonic' },
            { album_id: 30, source_type: 'local' },
            { album_id: 30, source_type: 'subsonic' },
        ];

        expect(filterAlbumsBySource(albumList, trackList, 'all').map((a) => a.id)).toEqual([10, 20, 30, 40]);
        expect(filterAlbumsBySource(albumList, trackList, 'local').map((a) => a.id)).toEqual([10, 30]);
        expect(filterAlbumsBySource(albumList, trackList, 'subsonic').map((a) => a.id)).toEqual([20, 30]);
    });

    it('filters artists across multi-artist and fallback string fields', () => {
        const artistList = [
            { name: 'Local Act' },
            { name: 'Subsonic Act' },
            { name: 'Collab Guest' },
        ];
        const trackList = [
            { artist: 'Local Act', source_type: 'local' },
            { artist: 'Subsonic Act', artists: ['Subsonic Act', 'Collab Guest'], source_type: 'subsonic' },
        ];

        expect(filterArtistsBySource(artistList, trackList, 'local').map((a) => a.name)).toEqual(['Local Act']);
        expect(filterArtistsBySource(artistList, trackList, 'subsonic').map((a) => a.name)).toEqual([
            'Subsonic Act',
            'Collab Guest',
        ]);
    });

    it('extracts Subsonic song IDs from subsonic:// URIs and external_id', () => {
        expect(
            extractSubsonicSongId({
                path: 'subsonic://song-123',
                external_id: 'song-123',
                source_type: 'subsonic',
            }),
        ).toBe('song-123');

        expect(
            extractSubsonicSongId({
                path: 'https://old.example/rest/stream.view?id=abc',
                external_id: 'abc',
                source_type: 'subsonic',
            }),
        ).toBe('abc');

        expect(
            extractSubsonicSongId({
                path: '/music/song.flac',
                external_id: null,
                source_type: 'local',
            }),
        ).toBeNull();
    });

    it('treats Subsonic tracks without local_src as downloadable', () => {
        expect(
            canDownload({
                id: 1,
                path: 'subsonic://s1',
                title: 'Remote Song',
                artist: 'Artist',
                album: 'Album',
                track_number: 1,
                duration: 200,
                album_id: 10,
                format: 'FLAC',
                bitrate: 1000,
                source_type: 'subsonic',
                external_id: 's1',
            }),
        ).toBe(true);

        expect(
            canDownload({
                id: 1,
                path: 'subsonic://s1',
                local_src: '/downloads/Remote Song.flac',
                title: 'Remote Song',
                artist: 'Artist',
                album: 'Album',
                track_number: 1,
                duration: 200,
                album_id: 10,
                format: 'FLAC',
                bitrate: 1000,
                source_type: 'subsonic',
                external_id: 's1',
            }),
        ).toBe(false);
    });

    it('mirrors mapped playlist mutations to Subsonic and ignores local playlists', async () => {
        mockInvoke.mockResolvedValue(undefined);

        await syncPlaylistChangeToSubsonic({ type: 'add', playlistId: 42, externalSongId: 'song-9' });
        expect(mockInvoke).toHaveBeenCalledWith('subsonic_update_playlist', {
            playlistId: 'sub-pl-9',
            name: null,
            songIdsToAdd: ['song-9'],
            songIndexesToRemove: [],
        });

        await syncPlaylistChangeToSubsonic({ type: 'rename', playlistId: 42, name: 'Late Night' });
        expect(mockInvoke).toHaveBeenCalledWith('subsonic_update_playlist', {
            playlistId: 'sub-pl-9',
            name: 'Late Night',
            songIdsToAdd: [],
            songIndexesToRemove: [],
        });

        await syncPlaylistChangeToSubsonic({ type: 'delete', playlistId: 42 });
        expect(mockInvoke).toHaveBeenCalledWith('subsonic_delete_playlist', { id: 'sub-pl-9' });
        expect(get(subsonicPlaylistMappings).has(42)).toBe(false);

        mockInvoke.mockClear();
        await syncPlaylistChangeToSubsonic({ type: 'rename', playlistId: 999, name: 'Local Only' });
        expect(mockInvoke).not.toHaveBeenCalled();
    });
});
