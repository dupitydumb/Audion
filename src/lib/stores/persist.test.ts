import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get, writable } from 'svelte/store';

const mocks = vi.hoisted(() => {
    const store = new Map<string, string>();
    const localStorageMock = {
        getItem: (k: string) => store.get(k) ?? null,
        setItem: (k: string, v: string) => { store.set(k, String(v)); },
        removeItem: (k: string) => { store.delete(k); },
        clear: () => { store.clear(); },
    };
    Object.defineProperty(globalThis, 'localStorage', {
        value: localStorageMock,
        configurable: true,
        writable: true,
    });
    if (typeof (globalThis as any).window === 'undefined') {
        Object.defineProperty(globalThis, 'window', {
            value: { localStorage: localStorageMock },
            configurable: true,
            writable: true,
        });
    }
    return {
        invoke: vi.fn().mockResolvedValue(null),
        html5Play: vi.fn().mockResolvedValue(undefined),
        html5Resume: vi.fn().mockResolvedValue(undefined),
        html5Preload: vi.fn().mockResolvedValue(undefined),
        html5Stop: vi.fn(),
        nativeAudioPlay: vi.fn().mockResolvedValue(undefined),
        nativeAudioStop: vi.fn().mockResolvedValue(undefined),
        nativeAudioSetVolume: vi.fn().mockResolvedValue(undefined),
        nativeAudioSetEq: vi.fn().mockResolvedValue(undefined),
        nativeAudioSeek: vi.fn().mockResolvedValue(undefined),
    };
});

vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));

vi.mock('$lib/api/tauri', () => ({
    getAudioSrc: (p: string) => p,
    getTrackCoverSrc: () => null,
    audioResolvePath: vi.fn(),
    audioGetStreamUrl: vi.fn(),
    audioSetCacheLimit: vi.fn().mockResolvedValue(undefined),
    updateTrackAudioInfo: vi.fn().mockResolvedValue(undefined),
    convertFileSrc: (p: string) => `asset://${p}`,
    getTracksByAlbum: vi.fn().mockResolvedValue([]),
    isTauri: () => true,
    isAndroid: () => false,
    isIOS: () => false,
    submitListenbrainzListen: vi.fn().mockResolvedValue(undefined),
    submitLastfmNowPlaying: vi.fn().mockResolvedValue(undefined),
    submitLastfmScrobble: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('$lib/services/native-audio', () => ({
    nativeAudioPlay: mocks.nativeAudioPlay,
    nativeAudioPreload: vi.fn().mockResolvedValue(undefined),
    nativeAudioPause: vi.fn().mockResolvedValue(undefined),
    nativeAudioResume: vi.fn().mockResolvedValue(undefined),
    nativeAudioStop: mocks.nativeAudioStop,
    nativeAudioSetVolume: mocks.nativeAudioSetVolume,
    nativeAudioSeek: mocks.nativeAudioSeek,
    nativeAudioSetEq: mocks.nativeAudioSetEq,
    nativeAudioSetReplayGainEnabled: vi.fn().mockResolvedValue(undefined),
    nativeAudioSetCrossfadeSeconds: vi.fn().mockResolvedValue(undefined),
    nativeAudioSetRepeatOne: vi.fn().mockResolvedValue(undefined),
    nativeAudioRegisterStreamHeaders: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('$lib/services/html5-audio', () => ({
    html5Play: mocks.html5Play,
    html5Pause: vi.fn(),
    html5Resume: mocks.html5Resume,
    html5Stop: mocks.html5Stop,
    html5Seek: vi.fn(),
    html5SetVolume: vi.fn(),
    html5SetReplayGainEnabled: vi.fn(),
    html5SetTrackReplayGain: vi.fn(),
    html5SwapPreload: vi.fn().mockResolvedValue(false),
    html5Preload: mocks.html5Preload,
    html5StartCrossfade: vi.fn().mockResolvedValue(false),
    isIosAvPlayerActive: vi.fn().mockReturnValue(false),
}));

vi.mock('$lib/services/ios-audio', () => ({
    detectIsIOS: vi.fn().mockResolvedValue(false),
    isIOSSync: vi.fn().mockReturnValue(false),
    iosAudioClearNext: vi.fn(),
    iosAudioConsumeAutoAdvanced: vi.fn().mockReturnValue(false),
}));

vi.mock('$lib/stores/library', () => ({
    tracks: writable([]),
    getFullTrack: vi.fn().mockResolvedValue(null),
    getFullAlbum: vi.fn().mockReturnValue(null),
    updateTrackCover: vi.fn(),
    updateTrackAudioInfoInMemory: vi.fn(),
    resolveTrackCover: vi.fn().mockReturnValue(null),
    getAlbumCoverFromTracks: vi.fn().mockReturnValue(null),
}));

vi.mock('$lib/stores/mobile', () => ({
    detectIsMobileSync: () => true,
    isMobilePlatform: writable(true),
    isWideMobile: writable(false),
    isTV: writable(false),
}));

vi.mock('$lib/stores/toast', () => ({ addToast: vi.fn() }));
vi.mock('$lib/stores/replayGain', () => ({ resolveTrackReplayGainDb: () => null }));
vi.mock('$lib/stores/customArtwork', () => ({
    customArtworks: writable({}),
    getCustomArtworkSync: () => null,
    hasCustomArtworkForTrack: () => false,
}));
vi.mock('$lib/services/cover-fetcher', () => ({ fetchTrackCover: vi.fn().mockResolvedValue(null) }));
vi.mock('$lib/stores/activity', () => ({ recordTrackPlay: vi.fn(), recordRecentPlayContext: vi.fn() }));
vi.mock('$lib/stores/websocket', () => ({
    activeRemoteDevice: writable(null),
    wsStore: { send: vi.fn() },
}));
vi.mock('$lib/stores/plugin-store', () => ({ pluginStore: { getRuntime: () => null } }));
vi.mock('$lib/plugins/providers', () => ({
    globalProviders: {
        getStreamProvider: () => null,
        getAllStreamProviders: () => [],
        resolveStream: vi.fn().mockResolvedValue(null),
        resolveTrackStream: vi.fn().mockResolvedValue(null),
    },
}));

import { initializeFromPersistedState } from './persist';
import {
    activeBackend,
    currentTrack,
    currentTime,
    duration,
    queue,
    queueIndex,
    repeat,
    shuffle,
    shuffledIndices,
    shuffledIndex,
    resume,
} from './player';

function makeTrack(id: number, overrides: Record<string, any> = {}) {
    return {
        id,
        path: `/music/track-${id}.flac`,
        title: `Track ${id}`,
        artist: 'Artist',
        album: 'Album',
        duration: 180,
        ...overrides,
    } as any;
}

describe('persisted queue restoration and resume', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        localStorage.clear();
        activeBackend.set('none');
        currentTrack.set(null);
        currentTime.set(0);
        duration.set(0);
        queue.set([]);
        queueIndex.set(0);
        repeat.set('none');
        shuffle.set(false);
        shuffledIndices.set([]);
        shuffledIndex.set(0);
    });

    it('syncs the restored queue to Rust player.rs and clamps stale queueIndex', () => {
        const tracks = [makeTrack(1), makeTrack(2), makeTrack(3)];
        localStorage.setItem(
            'rlist_player_state',
            JSON.stringify({
                volume: 1,
                lyricsVisible: false,
                queue: tracks,
                queueIndex: 10,
                userQueueCount: 0,
                shuffle: false,
                repeat: 'all',
                shuffledIndices: [],
                shuffledIndex: 0,
                playbackContext: null,
                currentTime: 42,
                duration: 180,
                lastTrack: tracks[1],
            }),
        );

        initializeFromPersistedState();

        expect(get(queueIndex)).toBe(2);
        expect(get(currentTrack)?.id).toBe(3);
        expect(mocks.invoke).toHaveBeenCalledWith('player_sync_queue', {
            tracks: tracks.map(t => ({
                id: t.id,
                path: t.path,
                duration_secs: t.duration,
                is_streaming: false,
            })),
            index: 2,
            repeat: 'all',
            shuffle: false,
            shuffledIndices: [],
            shuffledIndex: 0,
        });
    });

    it('re-syncs the queue before restarting playback when resuming with activeBackend=none', async () => {
        const tracks = [makeTrack(1), makeTrack(2)];
        queue.set(tracks);
        queueIndex.set(0);
        currentTrack.set(tracks[0]);
        currentTime.set(30);
        duration.set(180);
        activeBackend.set('none');

        await resume();

        expect(mocks.invoke).toHaveBeenCalledWith('player_sync_queue', expect.objectContaining({
            index: 0,
            tracks: expect.arrayContaining([
                expect.objectContaining({ id: 1 }),
                expect.objectContaining({ id: 2 }),
            ]),
        }));
    });

    it('refreshes next-track preload when resuming an active html5/AVPlayer stream', async () => {
        const t1 = makeTrack(1, { path: 'https://cdn.example.com/1.m4a', source_type: 'plugin' });
        const t2 = makeTrack(2, { path: 'https://cdn.example.com/2.m4a', source_type: 'plugin' });
        queue.set([t1, t2]);
        queueIndex.set(0);
        currentTrack.set(t1);
        currentTime.set(30);
        duration.set(180);
        activeBackend.set('html5');

        await resume();
        await Promise.resolve();
        await Promise.resolve();

        expect(mocks.html5Resume).toHaveBeenCalledTimes(1);
        expect(mocks.html5Preload).toHaveBeenCalledWith(
            'https://cdn.example.com/2.m4a',
            2,
            null,
        );
    });
});
