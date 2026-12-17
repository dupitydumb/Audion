import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get, writable } from 'svelte/store';

const mocks = vi.hoisted(() => {
    const store = new Map<string, string>();
    const storageMock = {
        getItem: (k: string) => store.get(k) ?? null,
        setItem: (k: string, v: string) => { store.set(k, String(v)); },
        removeItem: (k: string) => { store.delete(k); },
        clear: () => { store.clear(); },
    };
    Object.defineProperty(globalThis, 'localStorage', {
        value: storageMock,
        configurable: true,
        writable: true,
    });
    return {
        nativeAudioSetVolume: vi.fn().mockResolvedValue(undefined),
        html5SetVolume: vi.fn(),
        wsSend: vi.fn(),
    };
});

const platformMocks = vi.hoisted(() => ({
    isMobilePlatform: null as any,
    isWideMobile: null as any,
    isTV: null as any,
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn().mockResolvedValue(null) }));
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
    submitListenbrainzListen: vi.fn().mockResolvedValue(undefined),
    submitLastfmNowPlaying: vi.fn().mockResolvedValue(undefined),
    submitLastfmScrobble: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('$lib/services/native-audio', () => ({
    shouldUseNativeAudio: () => true,
    nativeAudioPlay: vi.fn().mockResolvedValue(undefined),
    nativeAudioPreload: vi.fn().mockResolvedValue(undefined),
    nativeAudioPause: vi.fn().mockResolvedValue(undefined),
    nativeAudioResume: vi.fn().mockResolvedValue(undefined),
    nativeAudioStop: vi.fn().mockResolvedValue(undefined),
    nativeAudioSetVolume: mocks.nativeAudioSetVolume,
    nativeAudioSeek: vi.fn().mockResolvedValue(undefined),
    nativeAudioSetEq: vi.fn().mockResolvedValue(undefined),
    nativeAudioSetReplayGainEnabled: vi.fn().mockResolvedValue(undefined),
    nativeAudioSetCrossfadeSeconds: vi.fn().mockResolvedValue(undefined),
    nativeAudioSetRepeatOne: vi.fn().mockResolvedValue(undefined),
    nativeAudioRegisterStreamHeaders: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('$lib/services/html5-audio', () => ({
    html5SetCallbacks: vi.fn(),
    html5Play: vi.fn().mockResolvedValue(undefined),
    html5Pause: vi.fn(),
    html5Resume: vi.fn(),
    html5Stop: vi.fn(),
    html5Seek: vi.fn(),
    html5SetVolume: mocks.html5SetVolume,
    html5SwapPreload: vi.fn().mockResolvedValue(false),
    html5Preload: vi.fn().mockResolvedValue(undefined),
    html5StartCrossfade: vi.fn().mockResolvedValue(false),
    html5SetReplayGainEnabled: vi.fn(),
    html5SetTrackReplayGain: vi.fn(),
    html5Cleanup: vi.fn(),
    isIosAvPlayerActive: () => false,
}));

vi.mock('$lib/services/ios-audio', () => ({
    detectIsIOS: vi.fn().mockResolvedValue(false),
    iosAudioClearNext: vi.fn(),
    iosAudioConsumeAutoAdvanced: vi.fn().mockReturnValue(null),
}));

vi.mock('$lib/stores/mobile', () => {
    const isMobilePlatform = writable(true);
    const isWideMobile = writable(false);
    const isTV = writable(false);
    platformMocks.isMobilePlatform = isMobilePlatform;
    platformMocks.isWideMobile = isWideMobile;
    platformMocks.isTV = isTV;
    return {
        detectIsMobileSync: () => true,
        isMobilePlatform,
        isWideMobile,
        isTV,
    };
});

vi.mock('$lib/stores/websocket', () => {
    const activeRemoteDevice = writable<string | null>(null);
    return {
        activeRemoteDevice,
        wsStore: {
            subscribe: writable({ connected: true, devices: [], statusText: '' }).subscribe,
            send: mocks.wsSend,
            connect: vi.fn(),
            disconnect: vi.fn(),
            onMessage: () => () => {},
            getDeviceId: () => 'phone-1',
        },
    };
});

import {
    activeBackend,
    volume,
    localVolume,
    setVolume,
    sliderToAudioVolume,
} from './index';
import { handleRemotePlayerState, exitRemoteSession } from './remote';
import { activeRemoteDevice } from '$lib/stores/websocket';
import { initializeFromPersistedState } from '$lib/stores/persist';

describe('remote volume isolation and mobile device media volume', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        platformMocks.isMobilePlatform.set(true);
        platformMocks.isWideMobile.set(false);
        platformMocks.isTV.set(false);
        activeBackend.set('none');
        activeRemoteDevice.set(null);
        localVolume.set(1.0);
        volume.set(1.0);
        if (typeof localStorage !== 'undefined') {
            localStorage.clear();
        }
    });

    it('does not overwrite localVolume when remote player_state reports volume 0', () => {
        activeBackend.set('remote');
        activeRemoteDevice.set('desktop-1');

        handleRemotePlayerState({
            deviceId: 'desktop-1',
            isPlaying: true,
            currentTime: 10,
            duration: 180,
            volume: 0,
            shuffle: false,
            repeat: 'none',
            track: null,
        });

        expect(get(volume)).toBe(0);
        expect(get(localVolume)).toBe(1.0);
    });

    it('does not overwrite localVolume when sending remote volume command', async () => {
        activeBackend.set('remote');
        activeRemoteDevice.set('desktop-1');

        await setVolume(0);

        expect(mocks.wsSend).toHaveBeenCalledWith('remote_command', {
            targetDeviceId: 'desktop-1',
            command: 'volume',
            data: { volume: 0 },
        });
        expect(get(localVolume)).toBe(1.0);
    });

    it('restores unity gain (1.0) on mobile phone when disconnecting from remote session', () => {
        activeBackend.set('remote');
        activeRemoteDevice.set('desktop-1');
        volume.set(0);

        exitRemoteSession();

        expect(get(activeBackend)).toBe('none');
        expect(get(activeRemoteDevice)).toBeNull();
        expect(get(localVolume)).toBe(1.0);
        expect(get(volume)).toBe(1.0);
        expect(mocks.html5SetVolume).toHaveBeenCalledWith(1.0);
        expect(mocks.nativeAudioSetVolume).toHaveBeenCalledWith(1.0);
    });

    it('restores desktop localVolume instead of 1.0 when disconnecting on desktop', () => {
        platformMocks.isMobilePlatform.set(false);
        localVolume.set(0.65);
        activeBackend.set('remote');
        activeRemoteDevice.set('other-desktop');
        volume.set(0);

        exitRemoteSession();

        expect(get(volume)).toBe(0.65);
        expect(get(localVolume)).toBe(0.65);
        expect(mocks.html5SetVolume).toHaveBeenCalledWith(sliderToAudioVolume(0.65));
        expect(mocks.nativeAudioSetVolume).toHaveBeenCalledWith(sliderToAudioVolume(0.65));
    });

    it('heals previously persisted volume: 0 on mobile phone startup', () => {
        localStorage.setItem(
            'rlist_player_state',
            JSON.stringify({
                volume: 0,
                lyricsVisible: false,
                queue: [],
                queueIndex: 0,
                userQueueCount: 0,
                shuffle: false,
                repeat: 'none',
                shuffledIndices: [],
                shuffledIndex: 0,
                playbackContext: null,
                currentTrack: null,
                currentTime: 0,
                wasPlaying: false,
            })
        );

        initializeFromPersistedState();

        expect(get(localVolume)).toBe(1.0);
        expect(get(volume)).toBe(1.0);
    });
});
