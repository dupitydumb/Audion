import { describe, it, expect, beforeEach, vi } from 'vitest';
import { writable } from 'svelte/store';

const mocks = vi.hoisted(() => ({
    invoke: vi.fn(),
    getFullAlbum: vi.fn(),
    resolveSubsonicCoverUri: vi.fn(),
    getCustomArtworkSync: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({
    invoke: mocks.invoke,
}));

vi.mock('$lib/api/tauri', async (importOriginal) => {
    const actual = await importOriginal<typeof import('$lib/api/tauri')>();
    return {
        ...actual,
        convertFileSrc: (p: string) => `asset://${p}`,
        isTauri: () => true,
        isAndroid: () => false,
        isIOS: () => false,
        listen: vi.fn().mockResolvedValue(() => {}),
        initWindowsThumbar: vi.fn().mockResolvedValue(false),
        updateWindowsThumbarState: vi.fn().mockResolvedValue(undefined),
        audioSetCacheLimit: vi.fn().mockResolvedValue(undefined),
    };
});

vi.mock('$lib/stores/mobile', () => ({
    detectIsMobileSync: () => false,
    isMobilePlatform: writable(false),
    isWideMobile: writable(false),
    isTV: writable(false),
}));

vi.mock('$lib/services/ios-audio', () => ({
    isIOSSync: () => false,
}));

vi.mock('$lib/stores/library', () => ({
    getAlbumCoverFromTracks: vi.fn().mockReturnValue(null),
    getFullAlbum: mocks.getFullAlbum,
    resolveTrackCover: vi.fn().mockReturnValue(null),
}));

vi.mock('$lib/stores/customArtwork', () => ({
    customArtworks: writable({}),
    getCustomArtworkSync: mocks.getCustomArtworkSync,
}));

vi.mock('$lib/stores/subsonic', () => ({
    resolveSubsonicCoverUri: mocks.resolveSubsonicCoverUri,
}));

vi.mock('$lib/stores/websocket', () => ({
    activeRemoteDevice: writable(null),
}));

vi.mock('./remote', () => ({
    throttledRemoteCommand: vi.fn(),
}));

vi.mock('./stores', () => ({
    currentTrack: writable(null),
    currentTime: writable(0),
    duration: writable(215),
    isPlaying: writable(true),
    activeBackend: writable('native'),
    volume: writable(1),
}));

vi.mock('$lib/services/html5-audio', () => ({
    html5Seek: vi.fn(),
}));

vi.mock('$lib/services/native-audio', () => ({
    nativeAudioSeek: vi.fn().mockResolvedValue(undefined),
}));

import { updateSmtcMetadata } from './media-session';
import { duration, isPlaying } from './stores';

describe('updateSmtcMetadata cover resolution', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        duration.set(215);
        isPlaying.set(true);
        mocks.invoke.mockResolvedValue(undefined);
        mocks.getFullAlbum.mockReturnValue(null);
        mocks.resolveSubsonicCoverUri.mockReturnValue(null);
        mocks.getCustomArtworkSync.mockReturnValue(null);
    });

    it('passes raw local track_cover_path without webview asset:// conversion', async () => {
        await updateSmtcMetadata({
            id: 1,
            path: 'C:\\Music\\track.flac',
            title: 'Song',
            artist: 'Artist',
            album: 'Album',
            album_id: 10,
            track_cover_path: 'C:\\Users\\My Music\\Audion\\covers\\track_1.jpg',
        } as any);

        expect(mocks.invoke).toHaveBeenCalledWith('smtc_set_metadata', {
            title: 'Song',
            artist: 'Artist',
            album: 'Album',
            durationSecs: 215,
            coverUrl: 'C:\\Users\\My Music\\Audion\\covers\\track_1.jpg',
            direction: null,
        });
    });

    it('falls back to album art_path when track has no direct cover', async () => {
        mocks.getFullAlbum.mockReturnValue({
            id: 42,
            name: 'Album',
            art_path: 'C:\\Users\\My Music\\Audion\\covers\\album_42.jpg',
        });

        await updateSmtcMetadata({
            id: 2,
            path: 'C:\\Music\\track2.flac',
            title: 'Song 2',
            artist: 'Artist',
            album: 'Album',
            album_id: 42,
            track_cover_path: null,
            cover_url: null,
        } as any);

        expect(mocks.invoke).toHaveBeenCalledWith(
            'smtc_set_metadata',
            expect.objectContaining({
                coverUrl: 'C:\\Users\\My Music\\Audion\\covers\\album_42.jpg',
            }),
        );
    });

    it('does not leak unresolved subsonic-cover:// URIs to SMTC', async () => {
        mocks.resolveSubsonicCoverUri.mockReturnValue(null);

        await updateSmtcMetadata({
            id: 3,
            path: 'subsonic://song-3',
            title: 'Subsonic Song',
            artist: 'Artist',
            album: 'Album',
            album_id: 50,
            track_cover_path: null,
            cover_url: 'subsonic-cover://cov-99',
        } as any);

        expect(mocks.resolveSubsonicCoverUri).toHaveBeenCalledWith('subsonic-cover://cov-99', 50);
        expect(mocks.invoke).toHaveBeenCalledWith(
            'smtc_set_metadata',
            expect.objectContaining({
                coverUrl: null,
            }),
        );
    });

    it('writes resolved subsonic-cover:// data URI to a temp file for SMTC', async () => {
        mocks.resolveSubsonicCoverUri.mockReturnValue('data:image/jpeg;base64,AAAA');
        mocks.invoke.mockImplementation(async (cmd: string) => {
            if (cmd === 'save_notification_image') return 'C:\\Temp\\audion_cover.jpg';
            return undefined;
        });

        await updateSmtcMetadata({
            id: 4,
            path: 'subsonic://song-4',
            title: 'Subsonic Cached',
            artist: 'Artist',
            album: 'Album',
            album_id: 51,
            track_cover_path: null,
            cover_url: 'subsonic-cover://cov-100',
        } as any);

        expect(mocks.invoke).toHaveBeenCalledWith('save_notification_image', {
            dataUri: 'data:image/jpeg;base64,AAAA',
        });
        expect(mocks.invoke).toHaveBeenCalledWith(
            'smtc_set_metadata',
            expect.objectContaining({
                coverUrl: 'C:\\Temp\\audion_cover.jpg',
            }),
        );
    });

    it('writes embedded base64 track_cover to a temp file when track_cover_path is absent', async () => {
        mocks.invoke.mockImplementation(async (cmd: string) => {
            if (cmd === 'save_notification_image') return 'C:\\Temp\\embedded.jpg';
            return undefined;
        });

        await updateSmtcMetadata({
            id: 5,
            path: 'C:\\Music\\track5.mp3',
            title: 'Embedded Cover',
            artist: 'Artist',
            album: 'Album',
            track_cover_path: null,
            track_cover: '/9j/4AAQSkZJRg==',
        } as any);

        expect(mocks.invoke).toHaveBeenCalledWith('save_notification_image', {
            dataUri: 'data:image/jpeg;base64,/9j/4AAQSkZJRg==',
        });
        expect(mocks.invoke).toHaveBeenCalledWith(
            'smtc_set_metadata',
            expect.objectContaining({
                coverUrl: 'C:\\Temp\\embedded.jpg',
            }),
        );
    });
});
