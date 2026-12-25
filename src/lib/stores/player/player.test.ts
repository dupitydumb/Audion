import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get } from 'svelte/store';

// ── Mocks for Tauri / native / html5 / library / plugins ────────────────────
const mocks = vi.hoisted(() => ({
    nativeAudioPlay: vi.fn().mockResolvedValue(undefined),
    nativeAudioPreload: vi.fn().mockResolvedValue(undefined),
    nativeAudioStop: vi.fn().mockResolvedValue(undefined),
    nativeAudioSetVolume: vi.fn().mockResolvedValue(undefined),
    nativeAudioSeek: vi.fn().mockResolvedValue(undefined),
    nativeAudioSetEq: vi.fn().mockResolvedValue(undefined),
    nativeAudioSetReplayGainEnabled: vi.fn().mockResolvedValue(undefined),
    nativeAudioSetCrossfadeSeconds: vi.fn().mockResolvedValue(undefined),
    nativeAudioSetRepeatOne: vi.fn().mockResolvedValue(undefined),
    nativeAudioRegisterStreamHeaders: vi.fn().mockResolvedValue(undefined),
    html5Play: vi.fn().mockResolvedValue(undefined),
    html5Stop: vi.fn(),
    html5SwapPreload: vi.fn().mockResolvedValue(false),
    html5Preload: vi.fn().mockResolvedValue(undefined),
    html5SetVolume: vi.fn(),
    html5SetReplayGainEnabled: vi.fn(),
    audioGetStreamUrl: vi.fn(),
    audioResolvePath: vi.fn(),
    audioSetCacheLimit: vi.fn().mockResolvedValue(undefined),
    getFullTrack: vi.fn().mockResolvedValue(null),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn().mockResolvedValue(null) }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));

vi.mock('$lib/api/tauri', () => ({
    getAudioSrc: (p: string) => p,
    getTrackCoverSrc: () => null,
    audioResolvePath: mocks.audioResolvePath,
    audioGetStreamUrl: mocks.audioGetStreamUrl,
    audioSetCacheLimit: mocks.audioSetCacheLimit,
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
    nativeAudioPreload: mocks.nativeAudioPreload,
    nativeAudioPause: vi.fn().mockResolvedValue(undefined),
    nativeAudioResume: vi.fn().mockResolvedValue(undefined),
    nativeAudioStop: mocks.nativeAudioStop,
    nativeAudioSetVolume: mocks.nativeAudioSetVolume,
    nativeAudioSeek: mocks.nativeAudioSeek,
    nativeAudioSetEq: mocks.nativeAudioSetEq,
    nativeAudioSetReplayGainEnabled: mocks.nativeAudioSetReplayGainEnabled,
    nativeAudioSetCrossfadeSeconds: mocks.nativeAudioSetCrossfadeSeconds,
    nativeAudioSetRepeatOne: mocks.nativeAudioSetRepeatOne,
    nativeAudioRegisterStreamHeaders: mocks.nativeAudioRegisterStreamHeaders,
}));

vi.mock('$lib/services/html5-audio', () => ({
    html5Play: mocks.html5Play,
    html5Pause: vi.fn(),
    html5Resume: vi.fn().mockResolvedValue(undefined),
    html5Stop: mocks.html5Stop,
    html5Seek: vi.fn(),
    html5SetVolume: mocks.html5SetVolume,
    html5SetReplayGainEnabled: mocks.html5SetReplayGainEnabled,
    html5SetTrackReplayGain: vi.fn(),
    html5SwapPreload: mocks.html5SwapPreload,
    html5Preload: mocks.html5Preload,
    html5StartCrossfade: vi.fn().mockResolvedValue(false),
    isIosAvPlayerActive: vi.fn().mockReturnValue(false),
}));

vi.mock('$lib/stores/library', async () => {
    const { writable } = await import('svelte/store');
    return {
        tracks: writable([]),
        getFullTrack: mocks.getFullTrack,
        updateTrackCover: vi.fn(),
        updateTrackAudioInfoInMemory: vi.fn(),
        resolveTrackCover: vi.fn().mockReturnValue(null),
    };
});

vi.mock('$lib/stores/toast', () => ({ addToast: vi.fn() }));
vi.mock('$lib/stores/replayGain', () => ({ resolveTrackReplayGainDb: () => null }));
vi.mock('$lib/stores/customArtwork', () => ({ hasCustomArtworkForTrack: () => false }));
vi.mock('$lib/services/cover-fetcher', () => ({ fetchTrackCover: vi.fn().mockResolvedValue(null) }));
vi.mock('$lib/stores/activity', () => ({ recordTrackPlay: vi.fn() }));
vi.mock('$lib/stores/websocket', async () => {
    const { writable } = await import('svelte/store');
    return {
        activeRemoteDevice: writable(null),
        wsStore: { send: vi.fn() },
    };
});
vi.mock('$lib/stores/plugin-store', () => ({
    pluginStore: { getRuntime: () => null },
}));
vi.mock('$lib/plugins/providers', () => ({
    globalProviders: {
        getStreamProvider: () => null,
        getAllStreamProviders: () => [],
        resolveStream: vi.fn(),
        resolveTrackStream: vi.fn(),
    },
}));
vi.mock('./media-session', () => ({
    updateMediaSessionMetadata: vi.fn().mockResolvedValue(undefined),
    updateMediaSessionPlaybackState: vi.fn(),
    updateMediaSessionPosition: vi.fn(),
    updateSmtcMetadata: vi.fn().mockResolvedValue(undefined),
    updateSmtcPlaybackState: vi.fn(),
}));
vi.mock('./reckoning', () => ({
    _startReckoning: vi.fn(),
    _stopReckoning: vi.fn(),
    _correctReckoning: vi.fn(),
    _startHtml5Ticker: vi.fn(),
    _stopHtml5Ticker: vi.fn(),
    resetCrossfadeFlags: vi.fn(),
    registerHtml5CrossfadeCallback: vi.fn(),
}));

vi.mock('./player', async () => {
    let handler: ((d: any) => void) | null = null;
    return {
        registerPlayerDirectiveHandler: vi.fn((fn: (d: any) => void) => { handler = fn; }),
        emitTestDirective: (d: any) => handler?.(d),
        playerSyncQueue: vi.fn().mockResolvedValue(undefined),
        playerAdvance: vi.fn().mockResolvedValue(undefined),
        playerSetCurrent: vi.fn().mockResolvedValue(undefined),
        playerNativeStarted: vi.fn().mockResolvedValue(undefined),
        playerHtml5CrossfadeCommitted: vi.fn().mockResolvedValue(undefined),
        playerHtml5Ended: vi.fn().mockResolvedValue(undefined),
    };
});

import {
    classifyAudioPath,
    isStreaming,
    queue,
    queueIndex,
    userQueueCount,
    shuffle,
    shuffledIndices,
    shuffledIndex,
    repeat,
    activeBackend,
    currentTrack,
    isPlaying,
    isTrackLoading,
} from './stores';
import { _advanceQueueIndex } from './queue';
import {
    playTrack,
    playTracks,
    toggleShuffle,
    playFromQueue,
    dismissPlayer,
    fallbackCurrentTrackToHtml5,
    setPlayerNativeAudioUsed,
    trySkipOnPlaybackError,
    resetPlaybackErrorSkipCount,
    onNativeStreamReady,
    isAwaitingNativeStreamReady,
    retryCurrentStreamTrackOnNative,
    getStreamFallbackStats,
    resetStreamFallbackStats,
} from './playback';
import * as playerBridge from './player';
import * as iosAudio from '$lib/services/ios-audio';
import { pluginStore } from '$lib/stores/plugin-store';
import { globalProviders } from '$lib/plugins/providers';
import type { Track } from '$lib/api/tauri';

function makeTrack(overrides: Partial<Track> & { id: number }): Track {
    return {
        title: `Track ${overrides.id}`,
        artist: 'Artist',
        album: 'Album',
        path: `/music/track_${overrides.id}.flac`,
        duration: 180,
        ...overrides,
    } as Track;
}

describe('stores: classifyAudioPath & isStreaming', () => {
    it('classifies local URIs, streams, blobs, and custom schemes accurately', () => {
        expect(classifyAudioPath('/music/song.flac')).toBe('local');
        expect(classifyAudioPath('C:\\Music\\song.mp3')).toBe('local');
        expect(classifyAudioPath('file:///music/song.flac')).toBe('local');
        expect(classifyAudioPath('asset://localhost/song.flac')).toBe('local');
        expect(classifyAudioPath('tauri://localhost/song.flac')).toBe('local');
        expect(classifyAudioPath('https://example.com/stream.mp3')).toBe('stream');
        expect(classifyAudioPath('http://127.0.0.1:8080/track')).toBe('stream');
        expect(classifyAudioPath('blob:http://localhost/123')).toBe('blob');
        expect(classifyAudioPath('tidal://track/999')).toBe('custom-scheme');
    });

    it('detects streaming vs local tracks properly', () => {
        expect(isStreaming(makeTrack({ id: 1, path: '/music/a.flac' }))).toBe(false);
        expect(isStreaming(makeTrack({ id: 2, path: 'file:///music/a.flac', source_type: 'plugin' as any }))).toBe(false);
        expect(isStreaming(makeTrack({ id: 3, path: 'music/3.flac', source_type: 'server' as any }))).toBe(false);
        expect(isStreaming(makeTrack({ id: 4, path: 'https://cdn.example.com/4.mp3' }))).toBe(true);
        expect(isStreaming(makeTrack({ id: 5, path: 'tidal://5', source_type: 'tidal' as any }))).toBe(true);
        expect(isStreaming(makeTrack({ id: 6, path: 'tidal://6', source_type: 'tidal' as any, local_src: '/cache/6.flac' }))).toBe(false);
    });
});

describe('queue: _advanceQueueIndex', () => {
    beforeEach(() => {
        queue.set([makeTrack({ id: 1 }), makeTrack({ id: 2 }), makeTrack({ id: 3 })]);
        queueIndex.set(0);
        userQueueCount.set(0);
        shuffle.set(false);
        shuffledIndices.set([]);
        shuffledIndex.set(0);
        repeat.set('none');
    });

    it('advances sequentially and respects repeat modes without mutating on dry=true', () => {
        expect(_advanceQueueIndex(true)).toBe(1);
        expect(get(queueIndex)).toBe(0);

        queueIndex.set(2);
        expect(_advanceQueueIndex(false)).toBeNull();

        repeat.set('all');
        expect(_advanceQueueIndex(false)).toBe(0);
    });

    it('follows shuffledIndices when shuffle is active and decrements userQueueCount on dry=false', () => {
        shuffle.set(true);
        shuffledIndices.set([2, 0, 1]);
        shuffledIndex.set(0);
        userQueueCount.set(1);

        expect(_advanceQueueIndex(false)).toBe(0);
        expect(get(shuffledIndex)).toBe(1);
        expect(get(userQueueCount)).toBe(0);
    });
});

describe('playback: rapid skipping, mixed routing & stale local_src recovery', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        setPlayerNativeAudioUsed(true);
        activeBackend.set('none');
        isPlaying.set(false);
        currentTrack.set(null);
    });

    it('cancels slow stream track when user rapidly skips to a local track', async () => {
        const slowResolver: { fn: ((url: string) => void) | null } = { fn: null };
        mocks.audioGetStreamUrl.mockImplementationOnce(
            () => new Promise<string>(res => { slowResolver.fn = res; }),
        );

        const slowServerTrack = makeTrack({
            id: 10,
            path: 'music/10.mp3',
            source_type: 'server' as any,
        });
        const fastLocalTrack = makeTrack({
            id: 11,
            path: 'file:///music/11.flac',
        });

        const slowPromise = playTrack(slowServerTrack);
        // Let slowServerTrack reach audioGetStreamUrl before skipping to fastLocalTrack
        while (!slowResolver.fn) {
            await new Promise(r => setTimeout(r, 0));
        }

        const fastPromise = playTrack(fastLocalTrack);
        await fastPromise;

        // Now the slow stream URL resolves late — must NOT hijack playback
        slowResolver.fn('https://server.local/api/tracks/10/stream?token=abc');
        await slowPromise;

        expect(get(currentTrack)?.id).toBe(11);
        expect(get(activeBackend)).toBe('native');
        expect(mocks.nativeAudioPlay).toHaveBeenCalledWith('file:///music/11.flac', 11, null);
        expect(mocks.html5Play).not.toHaveBeenCalled();
    });

    it('retries without stale local_src when cached local file fails to open', async () => {
        mocks.nativeAudioPlay
            .mockRejectedValueOnce(new Error('No such file or directory'))
            .mockResolvedValueOnce(undefined);
        mocks.audioResolvePath.mockResolvedValueOnce('/cache/redownloaded_12.flac');

        const serverTrackWithStaleCache = makeTrack({
            id: 12,
            path: 'music/12.flac',
            source_type: 'server' as any,
            local_src: '/missing/cache/12.flac',
        });

        // Turn off streamServerTracks so native resolves via audioResolvePath
        const { appSettings } = await import('$lib/stores/settings');
        appSettings.setStreamServerTracks(false);

        await playTrack(serverTrackWithStaleCache);

        expect(mocks.audioResolvePath).toHaveBeenCalledWith('music/12.flac', 12);
        expect(mocks.nativeAudioPlay).toHaveBeenLastCalledWith('/cache/redownloaded_12.flac', 12, null);
        expect(get(isPlaying)).toBe(true);
    });

    it('stops active audio backend on QueueExhausted when repeat is off and autoplay is off', async () => {
        await playTrack(makeTrack({ id: 20, path: '/music/last.flac' }));
        expect(get(activeBackend)).toBe('native');
        expect(get(isPlaying)).toBe(true);

        const playerBridge = await import('./player') as any;
        playerBridge.emitTestDirective({ type: 'QueueExhausted' });

        expect(mocks.nativeAudioStop).toHaveBeenCalled();
        expect(get(activeBackend)).toBe('none');
        expect(get(isPlaying)).toBe(false);
    });

    it('routes progressive HTTP, live radio, and HLS .m3u8 streams to nativeAudioPlay while keeping DASH .mpd and blob on html5Play', async () => {
        const httpTrack: Track = {
            id: 30,
            path: 'https://cdn.example.com/tracks/30.m4a',
            title: 'Stream 30',
            artist: 'Artist 30',
            album: 'Album 30',
            track_number: 1,
            disc_number: 1,
            duration: 200,
            album_id: 30,
            format: 'AAC',
            bitrate: 256,
            cover_url: null,
        };

        await playTrack(httpTrack);
        expect(mocks.nativeAudioPlay).toHaveBeenCalledWith(
            'https://cdn.example.com/tracks/30.m4a',
            30,
            null,
        );
        expect(get(activeBackend)).toBe('native');

        mocks.nativeAudioPlay.mockClear();
        mocks.html5Play.mockClear();

        const radioTrack: Track = {
            ...httpTrack,
            id: 31,
            path: 'https://radio.example.com/live',
            source_type: 'radio',
        };
        await playTrack(radioTrack);
        expect(mocks.nativeAudioPlay).toHaveBeenCalledWith(
            'https://radio.example.com/live',
            31,
            null,
        );
        expect(mocks.html5Play).not.toHaveBeenCalled();
        expect(get(activeBackend)).toBe('native');

        mocks.nativeAudioPlay.mockClear();
        mocks.html5Play.mockClear();

        const hlsTrack: Track = {
            ...httpTrack,
            id: 32,
            path: 'https://cdn.example.com/stream/playlist.m3u8',
        };
        await playTrack(hlsTrack);
        expect(mocks.nativeAudioPlay).toHaveBeenCalledWith(
            'https://cdn.example.com/stream/playlist.m3u8',
            32,
            null,
        );
        expect(mocks.html5Play).not.toHaveBeenCalled();
        expect(get(activeBackend)).toBe('native');

        mocks.nativeAudioPlay.mockClear();
        mocks.html5Play.mockClear();

        const dashTrack: Track = {
            ...httpTrack,
            id: 33,
            path: 'https://cdn.example.com/stream/manifest.mpd',
            format: 'DASH',
        };
        await playTrack(dashTrack);
        expect(mocks.html5Play).toHaveBeenCalled();
        expect(mocks.nativeAudioPlay).not.toHaveBeenCalled();
        expect(get(activeBackend)).toBe('html5');
    });

    it('fallbackCurrentTrackToHtml5 plays full stream_url rather than 30s preview path', async () => {
        setPlayerNativeAudioUsed(true);
        const fullUrl = 'https://rr1---sn-example.googlevideo.com/videoplayback?dur=218';
        const previewUrl = 'https://audio-ssl.itunes.apple.com/itunes-assets/preview.m4a';
        const track: Track = {
            ...makeTrack({ id: 40 }),
            path: previewUrl,
            source_type: 'itunes',
            stream_url: fullUrl,
        } as any;

        currentTrack.set(track);
        activeBackend.set('native');

        const ok = await fallbackCurrentTrackToHtml5(track);
        expect(ok).toBe(true);
        expect(get(activeBackend)).toBe('html5');
        expect(mocks.nativeAudioStop).toHaveBeenCalled();
        expect(mocks.html5Play).toHaveBeenCalledWith(fullUrl, expect.any(Number), 0, null);
    });

    it('NativeNaturalEnd invokes playTrack and playerNativeStarted for streaming tracks, then recovers native after HTML5 fallback', async () => {
        setPlayerNativeAudioUsed(true);
        const trackA: Track = {
            ...makeTrack({ id: 50 }),
            path: 'https://stream.example.com/track-a.m4a',
            source_type: 'youtube',
        };
        const trackB: Track = {
            ...makeTrack({ id: 51 }),
            path: 'https://stream.example.com/track-b.m4a',
            source_type: 'youtube',
        };

        queue.set([trackA, trackB]);
        queueIndex.set(0);

        await playTrack(trackA);
        expect(get(activeBackend)).toBe('native');

        // Simulate native codec failure -> HTML5 fallback on trackA
        const ok = await fallbackCurrentTrackToHtml5(trackA);
        expect(ok).toBe(true);
        expect(get(activeBackend)).toBe('html5');

        mocks.nativeAudioPlay.mockClear();
        (playerBridge.playerNativeStarted as any).mockClear();

        // Simulate NativeNaturalEnd advancing to streaming trackB
        (playerBridge as any).emitTestDirective({
            type: 'Advance',
            data: {
                generation: 7,
                reason: 'native_natural_end',
                track: { id: trackB.id, path: trackB.path, duration_secs: 180, is_streaming: true },
                queue_index: 1,
                shuffled_index: null,
            },
        });

        await new Promise(resolve => setTimeout(resolve, 25));

        expect(get(currentTrack)?.id).toBe(trackB.id);
        expect(mocks.nativeAudioPlay).toHaveBeenCalledWith(trackB.path, trackB.id, null);
        expect(get(activeBackend)).toBe('native');
        expect(playerBridge.playerNativeStarted).toHaveBeenCalledWith(7, trackB.id);
    });

    it('never passes unresolved custom-scheme URLs (e.g. soundcloud://) into html5Preload', async () => {
        setPlayerNativeAudioUsed(true);
        mocks.html5Preload.mockClear();

        const currentDashTrack: Track = {
            ...makeTrack({ id: 60 }),
            path: 'https://playback.media-streaming.example.com/t1/manifest.mpd',
            format: 'DASH',
            source_type: 'soundcloud',
        };
        const nextUnplayableTrack: Track = {
            ...makeTrack({ id: 61 }),
            path: 'soundcloud://760294024',
            source_type: 'soundcloud',
            external_id: '760294024',
        };

        queue.set([currentDashTrack, nextUnplayableTrack]);
        queueIndex.set(0);

        await playTrack(currentDashTrack);
        await new Promise(resolve => setTimeout(resolve, 25));

        expect(get(activeBackend)).toBe('html5');
        expect(mocks.html5Preload).not.toHaveBeenCalled();
    });

    it('never plays 30s cdnt-preview.dzcdn.net Deezer preview URLs via native or html5', async () => {
        setPlayerNativeAudioUsed(true);
        mocks.nativeAudioPlay.mockClear();
        mocks.html5Play.mockClear();

        const deezerPreviewUrl = 'https://cdnt-preview.dzcdn.net/api/1/1/e/c/1/0/ec17b034b8b25f5b9d51d467874316db.mp3?hdnea=exp=1';
        const trackA: Track = {
            ...makeTrack({ id: -4874907 }),
            path: deezerPreviewUrl,
            source_type: 'deezer',
            external_id: '67238734',
            stream_url: deezerPreviewUrl,
        } as any;
        const fallbackTrack: Track = {
            ...makeTrack({ id: 71 }),
            path: '/music/fallback.flac',
        };

        queue.set([trackA, fallbackTrack]);
        queueIndex.set(0);

        await playTrack(trackA);

        expect(mocks.nativeAudioPlay).not.toHaveBeenCalledWith(deezerPreviewUrl, expect.anything(), expect.anything());
        expect(mocks.html5Play).not.toHaveBeenCalledWith(deezerPreviewUrl, expect.anything(), expect.anything(), expect.anything());
    });

    it('updates placeholder STREAM format and populates stream bitrate from plugin resolveStream', async () => {
        setPlayerNativeAudioUsed(true);
        (globalProviders.resolveStream as any).mockResolvedValueOnce({
            url: 'https://rr1---sn.googlevideo.com/videoplayback?mime=audio%2Fmp4',
            format: 'aac',
            bitrate: 129,
        });

        const ytTrack: Track = {
            ...makeTrack({ id: 80 }),
            path: 'youtube-music://dQw4w9WgXcQ',
            source_type: 'youtube-music',
            external_id: 'dQw4w9WgXcQ',
            format: 'STREAM',
        };

        queue.set([ytTrack]);
        queueIndex.set(0);

        await playTrack(ytTrack);

        const updated = get(currentTrack);
        expect(updated?.format).toBe('AAC');
        expect(updated?.bitrate).toBe(129);
    });

    it('normalizes legacy bps bitrate and format on pre-resolved plugin stream tracks', async () => {
        setPlayerNativeAudioUsed(true);
        const directTrack: Track = {
            ...makeTrack({ id: -81 }),
            path: 'jiosaavn://abc123',
            source_type: 'jiosaavn',
            external_id: 'abc123',
            stream_url: 'https://aac.saavncdn.com/song_320.mp4',
            format: 'm4a',
            bitrate: 320000,
        } as any;

        await playTrack(directTrack);

        const updated = get(currentTrack);
        expect(updated?.format).toBe('AAC');
        expect(updated?.bitrate).toBe(320);
    });

    it('trySkipOnPlaybackError respects repeat=one without throwing ReferenceError and skips on multi-track queue', () => {
        resetPlaybackErrorSkipCount();
        const t1 = makeTrack({ id: 90, path: 'https://cdn.example.com/1.m4a' });
        const t2 = makeTrack({ id: 91, path: 'https://cdn.example.com/2.m4a' });
        queue.set([t1, t2]);
        queueIndex.set(0);

        repeat.set('one');
        expect(trySkipOnPlaybackError('unsupported feature: aac: aac too complex')).toBe(false);

        repeat.set('none');
        expect(trySkipOnPlaybackError('unsupported feature: aac: aac too complex')).toBe(true);
    });

    it('routes HE-AAC YouTube streams directly to HTML5 without nativeAudioPlay', async () => {
        setPlayerNativeAudioUsed(true);
        mocks.nativeAudioPlay.mockClear();
        mocks.html5Play.mockClear();

        const heAudioTrack: Track = {
            ...makeTrack({ id: 92 }),
            path: 'https://rr3---sn.googlevideo.com/videoplayback?itag=18&xtags=heaudio%3Dtrue&mime=video%2Fmp4&c=ANDROID',
            format: 'AAC',
            bitrate: 78,
        };

        await playTrack(heAudioTrack);

        expect(mocks.nativeAudioPlay).not.toHaveBeenCalled();
        expect(mocks.html5Play).toHaveBeenCalledWith(heAudioTrack.path, expect.any(Number), 0, null);
        expect(get(activeBackend)).toBe('html5');
    });

    it('routes muxed AAC-LC video/mp4 YouTube streams through nativeAudioPlay', async () => {
        setPlayerNativeAudioUsed(true);
        mocks.nativeAudioPlay.mockClear();
        mocks.html5Play.mockClear();

        const muxedAacTrack: Track = {
            ...makeTrack({ id: 93 }),
            path: 'https://rr3---sn.googlevideo.com/videoplayback?itag=18&mime=video%2Fmp4&c=ANDROID',
            format: 'AAC',
            bitrate: 96,
        };

        await playTrack(muxedAacTrack);

        expect(mocks.nativeAudioPlay).toHaveBeenCalledWith(
            muxedAacTrack.path,
            muxedAacTrack.id,
            null,
        );
        expect(mocks.html5Play).not.toHaveBeenCalled();
        expect(get(activeBackend)).toBe('native');
    });

    it('still routes audio-only HE-AAC streams to HTML5', async () => {
        setPlayerNativeAudioUsed(true);
        mocks.nativeAudioPlay.mockClear();
        mocks.html5Play.mockClear();

        const heAacAudioTrack: Track = {
            ...makeTrack({ id: 94 }),
            path: 'https://rr3---sn.googlevideo.com/videoplayback?itag=139&mime=audio%2Fmp4',
            format: 'AAC',
            bitrate: 48,
        };

        await playTrack(heAacAudioTrack);

        expect(mocks.nativeAudioPlay).not.toHaveBeenCalled();
        expect(mocks.html5Play).toHaveBeenCalledWith(heAacAudioTrack.path, expect.any(Number), 0, null);
        expect(get(activeBackend)).toBe('html5');
    });

    it('preloads muxed AAC-LC plugin streams natively', async () => {
        setPlayerNativeAudioUsed(true);
        mocks.nativeAudioPreload.mockClear();

        const local = makeTrack({ id: 95, path: '/music/current.flac' });
        const streamUrl = 'https://rr3---sn.googlevideo.com/videoplayback?itag=18&mime=video%2Fmp4&c=ANDROID';
        const nextStream = makeTrack({
            id: 96,
            path: 'youtube://next',
            source_type: 'youtube' as any,
            external_id: 'next',
            stream_url: streamUrl,
        } as any);

        queue.set([local, nextStream]);
        queueIndex.set(0);
        shuffle.set(false);
        shuffledIndices.set([]);
        shuffledIndex.set(0);
        userQueueCount.set(0);
        repeat.set('none');

        await playTrack(local);
        await new Promise(r => setTimeout(r, 25));

        expect(mocks.nativeAudioPreload).toHaveBeenCalledWith(
            streamUrl,
            nextStream.id,
            null,
            expect.any(Number),
        );
    });

    it('advances UI without restarting playback when iOS AVQueuePlayer already auto-advanced, and keeps preferHttp on iOS', async () => {
        vi.spyOn(iosAudio, 'detectIsIOS').mockResolvedValue(true);
        const resolveStreamInfo = vi.fn().mockResolvedValue({
            url: 'https://rr1---sn.googlevideo.com/next?itag=18&mime=video%2Fmp4',
            format: 'aac',
            bitrate: 96,
        });
        vi.spyOn(pluginStore, 'getRuntime').mockReturnValue({
            streamResolvers: new Map([['youtube', vi.fn()]]),
            resolveStreamInfo,
        } as any);

        const track1 = makeTrack({
            id: 301,
            path: 'youtube://abc1',
            source_type: 'youtube',
            external_id: 'abc1',
            stream_url: 'https://rr1---sn.googlevideo.com/one?itag=18&mime=video%2Fmp4',
        } as any);
        const track2 = makeTrack({
            id: 302,
            path: 'youtube://abc2',
            source_type: 'youtube',
            external_id: 'abc2',
        });

        queue.set([track1, track2]);
        queueIndex.set(0);
        currentTrack.set(track1);
        activeBackend.set('html5');

        vi.spyOn(iosAudio, 'iosAudioConsumeAutoAdvanced').mockReturnValueOnce(true);
        mocks.html5Play.mockClear();
        mocks.html5Preload.mockClear();

        (playerBridge as any).emitTestDirective({
            type: 'Advance',
            data: {
                generation: 2,
                reason: 'html5_natural_end',
                track: { id: 302, path: track2.path, duration_secs: 180, is_streaming: true },
                queue_index: 1,
            },
        });

        await new Promise(r => setTimeout(r, 10));

        expect(get(currentTrack)?.id).toBe(302);
        expect(mocks.html5Play).not.toHaveBeenCalled();
        expect(resolveStreamInfo).not.toHaveBeenCalledWith(
            expect.anything(),
            expect.anything(),
            expect.objectContaining({ preferHttp: false }),
        );

        mocks.html5Play.mockRejectedValueOnce(new Error('expired url'));
        const track2WithStaleUrl: Track = {
            ...track2,
            stream_url: 'https://rr1---sn.googlevideo.com/stale',
        } as any;
        currentTrack.set(track2WithStaleUrl);
        await fallbackCurrentTrackToHtml5(track2WithStaleUrl);
        expect(resolveStreamInfo).toHaveBeenCalledWith(
            'youtube',
            'abc2',
            expect.objectContaining({ preferHttp: true, forceRefresh: true }),
        );

        vi.restoreAllMocks();
    });

    it('dismissPlayer stops active backend and clears currentTrack without tearing down listeners', async () => {
        const track = makeTrack({ id: 401, path: '/music/paused.flac' });
        queue.set([track]);
        queueIndex.set(0);
        await playTrack(track);

        expect(get(currentTrack)?.id).toBe(401);
        expect(get(isPlaying)).toBe(true);
        mocks.nativeAudioStop.mockClear();

        dismissPlayer();

        expect(get(currentTrack)).toBeNull();
        expect(get(isPlaying)).toBe(false);
        expect(get(activeBackend)).toBe('none');
        expect(mocks.nativeAudioStop).toHaveBeenCalledTimes(1);

        // Subsequent playback still works cleanly
        const next = makeTrack({ id: 402, path: '/music/resumed.flac' });
        await playTrack(next);
        expect(get(currentTrack)?.id).toBe(402);
        expect(get(isPlaying)).toBe(true);
    });

    it('returns to native playback on html5_natural_end when unified native is enabled', async () => {
        vi.spyOn(iosAudio, 'detectIsIOS').mockResolvedValue(false);
        setPlayerNativeAudioUsed(true);

        const html5Track = makeTrack({
            id: 501,
            path: 'https://rr3---sn.googlevideo.com/videoplayback?itag=18&xtags=heaudio%3Dtrue&mime=video%2Fmp4',
        });
        const nextNativeStream = makeTrack({
            id: 502,
            path: 'https://rr3---sn.googlevideo.com/videoplayback?itag=18&mime=video%2Fmp4',
        });

        queue.set([html5Track, nextNativeStream]);
        queueIndex.set(0);
        currentTrack.set(html5Track);
        activeBackend.set('html5');

        mocks.html5Preload.mockClear();
        mocks.nativeAudioPlay.mockClear();

        (playerBridge as any).emitTestDirective({
            type: 'Advance',
            data: {
                generation: 3,
                reason: 'html5_natural_end',
                track: { id: 502, path: nextNativeStream.path, duration_secs: 180, is_streaming: true },
                queue_index: 1,
            },
        });

        await new Promise(r => setTimeout(r, 20));

        expect(get(currentTrack)?.id).toBe(502);
        expect(mocks.nativeAudioPlay).toHaveBeenCalledWith(nextNativeStream.path, 502, null);
        expect(get(activeBackend)).toBe('native');
        expect(mocks.html5Preload).not.toHaveBeenCalled();

        vi.restoreAllMocks();
    });

    it('does not preload next track onto HTML5 on desktop when unified native is enabled', async () => {
        vi.spyOn(iosAudio, 'detectIsIOS').mockResolvedValue(false);
        setPlayerNativeAudioUsed(true);

        const html5Track = makeTrack({
            id: 503,
            path: 'https://rr3---sn.googlevideo.com/videoplayback?itag=18&xtags=heaudio%3Dtrue&mime=video%2Fmp4',
        });
        const nextTrackObj = makeTrack({
            id: 504,
            path: 'https://rr3---sn.googlevideo.com/videoplayback?itag=18&mime=video%2Fmp4',
        });

        queue.set([html5Track, nextTrackObj]);
        queueIndex.set(0);
        mocks.html5Preload.mockClear();

        await playTrack(html5Track);
        await new Promise(r => setTimeout(r, 20));

        expect(get(activeBackend)).toBe('html5');
        expect(mocks.html5Preload).not.toHaveBeenCalled();

        vi.restoreAllMocks();
    });

    it('keeps isTrackLoading true for native HTTP streams until onNativeStreamReady fires', async () => {
        setPlayerNativeAudioUsed(true);
        const streamTrack = makeTrack({
            id: 505,
            path: 'https://rr3---sn.googlevideo.com/videoplayback?itag=18&mime=video%2Fmp4',
        });

        queue.set([streamTrack]);
        queueIndex.set(0);

        await playTrack(streamTrack);

        expect(get(activeBackend)).toBe('native');
        expect(isAwaitingNativeStreamReady()).toBe(true);
        expect(get(isTrackLoading)).toBe(true);

        onNativeStreamReady(0);

        expect(isAwaitingNativeStreamReady()).toBe(false);
        expect(get(isTrackLoading)).toBe(false);
    });

    it('registers plugin stream headers before nativeAudioPlay', async () => {
        setPlayerNativeAudioUsed(true);
        resetStreamFallbackStats();
        mocks.nativeAudioRegisterStreamHeaders.mockClear();
        mocks.nativeAudioPlay.mockClear();
        mocks.html5Play.mockClear();

        const resolvedUrl = 'https://rr1---sn.googlevideo.com/videoplayback?itag=140&mime=audio%2Fmp4&c=WEB_REMIX';
        const headers = { 'User-Agent': 'Mozilla/5.0 Chrome/133.0.0.0', Referer: 'https://music.youtube.com/' };
        const resolveStreamInfo = vi.fn().mockResolvedValue({ url: resolvedUrl, headers, format: 'aac', bitrate: 128 });
        vi.spyOn(pluginStore, 'getRuntime').mockReturnValue({ resolveStreamInfo } as any);

        const ytTrack = makeTrack({
            id: 601,
            path: 'youtube-music://vid601',
            source_type: 'youtube-music',
            external_id: 'vid601',
        });

        await playTrack(ytTrack);

        expect(mocks.nativeAudioRegisterStreamHeaders).toHaveBeenCalledWith(resolvedUrl, headers);
        expect(mocks.nativeAudioPlay).toHaveBeenCalledWith(resolvedUrl, 601, null);
        expect(mocks.html5Play).not.toHaveBeenCalled();
        expect(get(activeBackend)).toBe('native');
        expect(Object.keys(getStreamFallbackStats().counts)).toHaveLength(0);

        vi.restoreAllMocks();
    });

    it('re-resolves with forceRefresh and retries native once before HTML5 when nativeAudioPlay throws', async () => {
        setPlayerNativeAudioUsed(true);
        resetStreamFallbackStats();
        mocks.nativeAudioRegisterStreamHeaders.mockClear();
        mocks.nativeAudioPlay.mockReset();
        mocks.html5Play.mockClear();

        const staleUrl = 'https://rr1---sn.googlevideo.com/videoplayback?itag=140&mime=audio%2Fmp4&c=ANDROID_VR';
        const freshUrl = 'https://rr2---sn.googlevideo.com/videoplayback?itag=251&mime=audio%2Fwebm&c=WEB_REMIX';
        const freshHeaders = { 'User-Agent': 'Mozilla/5.0 Chrome/133.0.0.0' };

        mocks.nativeAudioPlay
            .mockRejectedValueOnce(new Error('HTTP 403 Forbidden'))
            .mockResolvedValueOnce(undefined);

        const resolveStreamInfo = vi.fn().mockImplementation((_src: string, _id: string, opts?: any) => {
            if (opts?.forceRefresh) {
                return Promise.resolve({ url: freshUrl, headers: freshHeaders, format: 'opus', bitrate: 160 });
            }
            return Promise.resolve({ url: staleUrl, headers: { 'User-Agent': 'VR/1.0' }, format: 'aac', bitrate: 128 });
        });
        vi.spyOn(pluginStore, 'getRuntime').mockReturnValue({ resolveStreamInfo } as any);

        const ytTrack = makeTrack({
            id: 602,
            path: 'youtube-music://vid602',
            source_type: 'youtube-music',
            external_id: 'vid602',
        });

        await playTrack(ytTrack);

        expect(resolveStreamInfo).toHaveBeenCalledTimes(2);
        expect(resolveStreamInfo.mock.calls[1][2]).toMatchObject({ preferHttp: true, forceRefresh: true });
        expect(mocks.nativeAudioPlay).toHaveBeenCalledTimes(2);
        expect(mocks.nativeAudioPlay).toHaveBeenLastCalledWith(freshUrl, 602, null);
        expect(mocks.nativeAudioRegisterStreamHeaders).toHaveBeenLastCalledWith(freshUrl, freshHeaders);
        expect(mocks.html5Play).not.toHaveBeenCalled();
        expect(get(activeBackend)).toBe('native');
        expect(Object.keys(getStreamFallbackStats().counts)).toHaveLength(0);

        mocks.nativeAudioPlay.mockResolvedValue(undefined);
        vi.restoreAllMocks();
    });

    it('falls back to HTML5 and records diagnostics when native fails twice', async () => {
        setPlayerNativeAudioUsed(true);
        resetStreamFallbackStats();
        mocks.nativeAudioPlay.mockReset();
        mocks.html5Play.mockClear();

        const url1 = 'https://rr1---sn.googlevideo.com/videoplayback?itag=140&mime=audio%2Fmp4&c=ANDROID_VR';
        const url2 = 'https://rr2---sn.googlevideo.com/videoplayback?itag=140&mime=audio%2Fmp4&c=WEB_REMIX';

        mocks.nativeAudioPlay
            .mockRejectedValueOnce(new Error('HTTP 403 first'))
            .mockRejectedValueOnce(new Error('HTTP 403 second'));

        const resolveStreamInfo = vi.fn()
            .mockResolvedValueOnce({ url: url1, headers: { 'User-Agent': 'UA1' } })
            .mockResolvedValueOnce({ url: url2, headers: { 'User-Agent': 'UA2' } });
        vi.spyOn(pluginStore, 'getRuntime').mockReturnValue({ resolveStreamInfo } as any);

        const ytTrack = makeTrack({
            id: 603,
            path: 'youtube-music://vid603',
            source_type: 'youtube-music',
            external_id: 'vid603',
        });

        await playTrack(ytTrack);

        expect(mocks.nativeAudioPlay).toHaveBeenCalledTimes(2);
        expect(mocks.html5Play).toHaveBeenCalledTimes(1);
        expect(mocks.html5Play.mock.calls[0][0]).toBe(url2);
        expect(get(activeBackend)).toBe('html5');
        const stats = getStreamFallbackStats();
        expect(stats.counts['native-throw']).toBe(1);
        expect(stats.recent[0]).toMatchObject({
            reason: 'native-throw',
            sourceType: 'youtube-music',
            client: 'WEB_REMIX',
            itag: '140',
        });

        mocks.nativeAudioPlay.mockResolvedValue(undefined);
        vi.restoreAllMocks();
    });

    it('retryCurrentStreamTrackOnNative retries async stream errors at most once per track session', async () => {
        setPlayerNativeAudioUsed(true);
        resetStreamFallbackStats();
        mocks.nativeAudioPlay.mockClear();
        mocks.nativeAudioRegisterStreamHeaders.mockClear();

        const initialUrl = 'https://rr1---sn.googlevideo.com/videoplayback?itag=140&mime=audio%2Fmp4&c=ANDROID_VR';
        const retryUrl = 'https://rr2---sn.googlevideo.com/videoplayback?itag=140&mime=audio%2Fmp4&c=TVHTML5';
        const retryHeaders = { 'User-Agent': 'Mozilla/5.0 (ChromiumStylePlatform) Cobalt/Version' };

        const resolveStreamInfo = vi.fn()
            .mockResolvedValueOnce({ url: initialUrl })
            .mockResolvedValueOnce({ url: retryUrl, headers: retryHeaders });
        vi.spyOn(pluginStore, 'getRuntime').mockReturnValue({ resolveStreamInfo } as any);

        const ytTrack = makeTrack({
            id: 604,
            path: 'youtube-music://vid604',
            source_type: 'youtube-music',
            external_id: 'vid604',
        });

        await playTrack(ytTrack);
        expect(get(activeBackend)).toBe('native');

        const cur = get(currentTrack)!;
        const firstRetry = await retryCurrentStreamTrackOnNative(cur, 'Failed to open HTTP stream: 403');
        expect(firstRetry).toBe(true);
        expect(resolveStreamInfo).toHaveBeenLastCalledWith(
            'youtube-music',
            'vid604',
            expect.objectContaining({
                forceRefresh: true,
                failedUrl: initialUrl,
                excludeClient: 'ANDROID_VR',
            }),
        );
        expect(mocks.nativeAudioRegisterStreamHeaders).toHaveBeenLastCalledWith(retryUrl, retryHeaders);
        expect(mocks.nativeAudioPlay).toHaveBeenLastCalledWith(retryUrl, 604, null);

        // Guarded: second async error on the same track session must not loop
        const secondRetry = await retryCurrentStreamTrackOnNative(cur, 'Failed to open HTTP stream: 403');
        expect(secondRetry).toBe(false);

        vi.restoreAllMocks();
    });

    it('forwards forceRefresh, failedUrl, and excludeClient through resolveTrackStream for itunes query-handoff tracks', async () => {
        setPlayerNativeAudioUsed(true);
        resetStreamFallbackStats();
        mocks.nativeAudioPlay.mockClear();
        mocks.nativeAudioPlay.mockResolvedValue(undefined);
        mocks.nativeAudioRegisterStreamHeaders.mockClear();

        const initialUrl = 'https://rr3---sn.googlevideo.com/videoplayback?itag=140&mime=audio%2Fmp4&c=ANDROID_VR';
        const retryUrl = 'https://rr2---sn.googlevideo.com/videoplayback?itag=140&mime=audio%2Fmp4&c=TVHTML5';
        const retryHeaders = { 'User-Agent': 'Mozilla/5.0 (ChromiumStylePlatform) Cobalt/Version' };

        const resolveTrackStream = vi.fn()
            .mockResolvedValueOnce({ url: initialUrl, isFullStream: true })
            .mockResolvedValueOnce({ url: retryUrl, headers: retryHeaders, isFullStream: true });
        vi.spyOn(globalProviders, 'getAllStreamProviders').mockReturnValue([{ id: 'youtube-music', name: 'YTM' } as any]);
        vi.spyOn(globalProviders, 'resolveTrackStream').mockImplementation(resolveTrackStream as any);
        vi.spyOn(pluginStore, 'getRuntime').mockReturnValue(null);

        try {
            const itunesTrack = makeTrack({
                id: 605,
                path: 'itunes://558',
                source_type: 'itunes',
                external_id: '558',
                title: 'Notion',
                artist: 'The Rare Occasions',
            });

            await playTrack(itunesTrack);
            expect(get(activeBackend)).toBe('native');

            const cur = get(currentTrack)!;
            const retried = await retryCurrentStreamTrackOnNative(cur, 'Failed to probe stream');
            expect(retried).toBe(true);
            expect(resolveTrackStream).toHaveBeenLastCalledWith(
                expect.objectContaining({ id: 605 }),
                undefined,
                expect.objectContaining({
                    forceRefresh: true,
                    failedUrl: initialUrl,
                    excludeClient: 'ANDROID_VR',
                }),
            );
            expect(mocks.nativeAudioRegisterStreamHeaders).toHaveBeenLastCalledWith(retryUrl, retryHeaders);
            expect(mocks.nativeAudioPlay).toHaveBeenLastCalledWith(retryUrl, 605, null);
        } finally {
            vi.restoreAllMocks();
        }
    });

    it('bounds consecutive error-triggered skips into async native streams and resets on stream readiness', async () => {
        setPlayerNativeAudioUsed(true);
        resetPlaybackErrorSkipCount();
        mocks.nativeAudioPlay.mockResolvedValue(undefined);

        const t1 = makeTrack({ id: 701, path: 'https://cdn.example.com/1.m4a', source_type: 'youtube', external_id: 'v1' });
        const t2 = makeTrack({ id: 702, path: 'https://cdn.example.com/2.m4a', source_type: 'youtube', external_id: 'v2' });
        const t3 = makeTrack({ id: 703, path: 'https://cdn.example.com/3.m4a', source_type: 'youtube', external_id: 'v3' });
        const t4 = makeTrack({ id: 704, path: 'https://cdn.example.com/4.m4a', source_type: 'youtube', external_id: 'v4' });
        queue.set([t1, t2, t3, t4]);
        queueIndex.set(0);

        await playTrack(t1);
        expect(isAwaitingNativeStreamReady()).toBe(true);

        // Skip 1 (t1 -> t2): error-triggered playTrack must NOT reset _errorSkipCount while stream readiness is unconfirmed
        expect(trySkipOnPlaybackError('HTTP 403 Forbidden')).toBe(true);
        await playTrack(t2, false, 0, 'next');

        // Skip 2 (t2 -> t3)
        expect(trySkipOnPlaybackError('HTTP 403 Forbidden')).toBe(true);
        await playTrack(t3, false, 0, 'next');

        // Third consecutive error halts instead of skipping infinitely
        expect(trySkipOnPlaybackError('HTTP 403 Forbidden')).toBe(false);
        expect(get(isPlaying)).toBe(false);
        expect(get(activeBackend)).toBe('none');

        // Once native stream confirms readiness, counter resets so future errors can skip again
        await playTrack(t4);
        onNativeStreamReady(0);
        expect(trySkipOnPlaybackError('HTTP 403 Forbidden')).toBe(true);
    });
});

describe('queue & shuffle consistency', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        setPlayerNativeAudioUsed(false);
        activeBackend.set('none');
        isPlaying.set(false);
        currentTrack.set(null);
        queue.set([]);
        queueIndex.set(0);
        userQueueCount.set(0);
        shuffle.set(false);
        shuffledIndices.set([]);
        shuffledIndex.set(0);
        repeat.set('none');
    });

    it('playTracks with shuffle: true populates full shuffledIndices and anchors startIndex at 0', () => {
        const tracks = [1, 2, 3, 4, 5].map(id => makeTrack({ id }));
        // Simulate stale 1-track shuffle state from an earlier single-track queue
        shuffledIndices.set([0]);
        shuffledIndex.set(0);

        playTracks(tracks, 2, undefined, { shuffle: true });

        expect(get(shuffle)).toBe(true);
        expect(get(queue)).toHaveLength(5);
        expect(get(queueIndex)).toBe(2);
        expect(get(shuffledIndex)).toBe(0);

        const sIndices = get(shuffledIndices);
        expect(sIndices).toHaveLength(5);
        expect(sIndices[0]).toBe(2);
        expect([...sIndices].sort((a, b) => a - b)).toEqual([0, 1, 2, 3, 4]);
        expect(playerBridge.playerSyncQueue).toHaveBeenCalledWith(
            expect.objectContaining({
                shuffle: true,
                shuffledIndices: sIndices,
                shuffledIndex: 0,
            }),
        );
    });

    it('toggleShuffle anchors current track at index 0 and preserves priority userQueueCount tracks', () => {
        const tracks = [10, 20, 30, 40, 50].map(id => makeTrack({ id }));
        queue.set(tracks);
        queueIndex.set(2);
        userQueueCount.set(1); // index 3 is priority next

        toggleShuffle();

        expect(get(shuffle)).toBe(true);
        expect(get(shuffledIndex)).toBe(0);
        const sIndices = get(shuffledIndices);
        expect(sIndices).toHaveLength(5);
        expect(sIndices[0]).toBe(2);
        expect(sIndices[1]).toBe(3);
        expect([...sIndices].sort((a, b) => a - b)).toEqual([0, 1, 2, 3, 4]);
    });

    it('playFromQueue updates userQueueCount using shuffledIndices positions in shuffle mode', () => {
        const tracks = [1, 2, 3, 4].map(id => makeTrack({ id }));
        queue.set(tracks);
        shuffle.set(true);
        shuffledIndices.set([3, 1, 0, 2]);
        shuffledIndex.set(0);
        queueIndex.set(3);
        userQueueCount.set(2); // indices 1 and 0 are priority upcoming

        playFromQueue(0); // 2nd priority track in shuffled order (shufPos 2)

        expect(get(userQueueCount)).toBe(0);
    });
});
