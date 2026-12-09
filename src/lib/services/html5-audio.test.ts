import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

const eqMockState = vi.hoisted(() => ({ enabled: false, preamp: 0, bands: [] }));

vi.mock('$lib/stores/equalizer', () => ({
    equalizer: {
        subscribe: (fn: (v: unknown) => void) => {
            fn(eqMockState);
            return () => {};
        },
        onStructureChange: vi.fn(),
    },
}));

vi.mock('$lib/stores/toast', () => ({
    addToast: vi.fn(),
}));

vi.mock('$lib/stores/settings', () => ({
    appSettings: {
        subscribe: (fn: (v: unknown) => void) => {
            fn({ volumeNormalization: false, exclusiveMode: false });
            return () => {};
        },
    },
}));

const mockIsTauri = vi.fn(() => false);
const mockDetectIsIOS = vi.fn(async () => false);
const mockIosAudioPlayUrl = vi.fn(async (..._args: unknown[]) => {});
const mockIosAudioPreloadNext = vi.fn();
const mockIosAudioClearNext = vi.fn();
const mockIosAudioPause = vi.fn();
const mockIosAudioResume = vi.fn();
const mockIosAudioStop = vi.fn();
const mockIosAudioSeek = vi.fn();
const mockIosAudioSetVolume = vi.fn();
const mockIosAudioGetState = vi.fn(() => ({ position: 12, duration: 120 }));

vi.mock('$lib/api/tauri', () => ({
    isTauri: () => mockIsTauri(),
}));

vi.mock('$lib/services/ios-audio', () => ({
    detectIsIOS: () => mockDetectIsIOS(),
    isIOSSync: () => false,
    iosAudioPlayUrl: (...args: unknown[]) => mockIosAudioPlayUrl(...args),
    iosAudioPreloadNext: (...args: unknown[]) => mockIosAudioPreloadNext(...args),
    iosAudioClearNext: () => mockIosAudioClearNext(),
    iosAudioPause: () => mockIosAudioPause(),
    iosAudioResume: () => mockIosAudioResume(),
    iosAudioStop: () => mockIosAudioStop(),
    iosAudioSeek: (p: number) => mockIosAudioSeek(p),
    iosAudioSetVolume: (v: number) => mockIosAudioSetVolume(v),
    iosAudioGetState: () => mockIosAudioGetState(),
}));

class MockAudio {
    src = '';
    paused = true;
    volume = 1;
    currentTime = 0;
    duration = 120;
    crossOrigin: string | null = null;
    disableRemotePlayback = false;
    private attrs = new Map<string, string>();
    private listeners = new Map<string, Array<() => void>>();

    setAttribute(name: string, value: string) {
        this.attrs.set(name, value);
        if (name === 'src') this.src = value;
    }

    getAttribute(name: string): string | null {
        if (name === 'src') return this.attrs.get('src') ?? (this.src || null);
        return this.attrs.get(name) ?? null;
    }

    removeAttribute(name: string) {
        this.attrs.delete(name);
        if (name === 'src') this.src = '';
        if (name === 'crossorigin') this.crossOrigin = null;
    }

    addEventListener(event: string, cb: () => void) {
        const list = this.listeners.get(event) ?? [];
        list.push(cb);
        this.listeners.set(event, list);
    }

    emit(event: string) {
        for (const cb of this.listeners.get(event) ?? []) {
            (cb as (e: Event) => void)({ target: this } as unknown as Event);
        }
    }

    pause() {
        this.paused = true;
    }

    load() {}

    async play() {
        this.paused = false;
        this.attrs.set('src', this.src);
    }
}

describe('html5-audio raw blob URL lifecycle', () => {
    let revokeSpy: ReturnType<typeof vi.fn>;

    beforeEach(async () => {
        vi.stubGlobal('window', globalThis);
        vi.stubGlobal('Audio', MockAudio);
        const mod = await import('./html5-audio');
        mod.html5Cleanup();
        revokeSpy = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
    });

    afterEach(() => {
        revokeSpy.mockRestore();
        vi.unstubAllGlobals();
    });

    it('revokes tracked raw blob URLs on html5Stop and only revokes once', async () => {
        const { html5RegisterRawBlobUrl, html5Play, html5Stop } = await import('./html5-audio');

        html5RegisterRawBlobUrl('blob:track-1');
        await html5Play('blob:track-1', 0.8);
        expect(revokeSpy).not.toHaveBeenCalled();

        html5Stop();
        expect(revokeSpy).toHaveBeenCalledTimes(1);
        expect(revokeSpy).toHaveBeenCalledWith('blob:track-1');

        // Second stop should not re-revoke already-cleaned URL
        html5Stop();
        expect(revokeSpy).toHaveBeenCalledTimes(1);
    });

    it('revokes previous raw blob URL when switching to a non-blob stream', async () => {
        const { html5RegisterRawBlobUrl, html5Play, html5Stop } = await import('./html5-audio');

        html5RegisterRawBlobUrl('blob:track-2');
        await html5Play('blob:track-2', 0.7);
        expect(revokeSpy).not.toHaveBeenCalled();

        await html5Play('https://example.com/audio.mp3', 0.7);
        expect(revokeSpy).toHaveBeenCalledTimes(1);
        expect(revokeSpy).toHaveBeenCalledWith('blob:track-2');

        // Stopping an HTTP stream should not call revokeObjectURL again
        html5Stop();
        expect(revokeSpy).toHaveBeenCalledTimes(1);
    });

    it('delegates HTTP/HTTPS streams to native iOS AVPlayer on iOS Tauri', async () => {
        mockIsTauri.mockReturnValue(true);
        mockDetectIsIOS.mockResolvedValue(true);
        vi.clearAllMocks();

        const {
            html5Play,
            html5Preload,
            html5SwapPreload,
            html5Pause,
            html5Resume,
            html5Seek,
            html5SetVolume,
            html5GetState,
            html5Stop,
            html5Cleanup,
            isIosAvPlayerActive,
        } = await import('./html5-audio');

        await html5Play('https://rr1---sn-example.googlevideo.com/videoplayback', 0.8, 15);
        expect(isIosAvPlayerActive()).toBe(true);
        expect(mockIosAudioPlayUrl).toHaveBeenCalledTimes(1);
        expect(mockIosAudioPlayUrl.mock.calls[0][0]).toBe('https://rr1---sn-example.googlevideo.com/videoplayback');
        expect(mockIosAudioPlayUrl.mock.calls[0][1]).toBe(0.8);
        expect(mockIosAudioPlayUrl.mock.calls[0][2]).toBe(15);

        // Preloading remote streams queues onto native iOS AVQueuePlayer (never WebKit <audio>)
        await html5Preload('https://example.com/next.m4a', 99, null, {
            title: 'Next Song',
            artist: 'Artist',
        });
        expect(mockIosAudioPreloadNext).toHaveBeenCalledWith(
            99,
            'https://example.com/next.m4a',
            { title: 'Next Song', artist: 'Artist' },
        );
        // Blob URLs must never preload or swap into WebKit <audio> on iOS Tauri
        await html5Preload('blob:https://tauri.localhost/stale-blob', 100, null);
        expect(mockIosAudioClearNext).toHaveBeenCalled();
        expect(await html5SwapPreload(99, 0.8)).toBe(false);
        expect(await html5SwapPreload(100, 0.8)).toBe(false);

        expect(html5GetState()).toEqual({ position: 12, duration: 120, isPlaying: true });

        html5Pause();
        expect(mockIosAudioPause).toHaveBeenCalledTimes(1);
        expect(html5GetState().isPlaying).toBe(false);

        await html5Resume();
        expect(mockIosAudioResume).toHaveBeenCalledTimes(1);
        expect(html5GetState().isPlaying).toBe(true);

        html5Seek(0.5);
        expect(mockIosAudioSeek).toHaveBeenCalledWith(60);

        html5SetVolume(0.4);
        expect(mockIosAudioSetVolume).toHaveBeenCalledWith(0.4);

        html5Stop();
        expect(mockIosAudioStop).toHaveBeenCalledTimes(1);
        expect(isIosAvPlayerActive()).toBe(false);

        // Cleanup should also stop an active iOS AVPlayer session
        await html5Play('https://rr1---sn-example.googlevideo.com/second', 0.8, 0);
        expect(isIosAvPlayerActive()).toBe(true);
        html5Cleanup();
        expect(isIosAvPlayerActive()).toBe(false);
        expect(mockIosAudioStop).toHaveBeenCalledTimes(2);

        mockIsTauri.mockReturnValue(false);
        mockDetectIsIOS.mockResolvedValue(false);
    });

    it('plays VOD fMP4 HLS playlists via MediaSource when native HLS is unsupported', async () => {
        const appendedBuffers: Uint8Array[] = [];
        let createdSourceMime = '';
        let mediaSourceEnded = false;

        class MockSourceBuffer {
            mode = 'segments';
            updating = false;
            timestampOffset = 0;
            private listeners = new Map<string, Array<() => void>>();

            addEventListener(ev: string, cb: () => void) {
                const list = this.listeners.get(ev) ?? [];
                list.push(cb);
                this.listeners.set(ev, list);
            }

            removeEventListener(ev: string, cb: () => void) {
                this.listeners.set(ev, (this.listeners.get(ev) ?? []).filter(fn => fn !== cb));
            }

            appendBuffer(buf: ArrayBuffer) {
                appendedBuffers.push(new Uint8Array(buf));
                queueMicrotask(() => {
                    for (const fn of this.listeners.get('updateend') ?? []) fn();
                });
            }
        }

        class MockMediaSource {
            readyState: 'open' | 'ended' = 'open';
            duration = NaN;
            private listeners = new Map<string, Array<() => void>>();

            static isTypeSupported(mime: string) {
                return mime.includes('audio/mp4');
            }

            addEventListener(ev: string, cb: () => void) {
                const list = this.listeners.get(ev) ?? [];
                list.push(cb);
                this.listeners.set(ev, list);
                if (ev === 'sourceopen') {
                    queueMicrotask(() => cb());
                }
            }

            removeEventListener(ev: string, cb: () => void) {
                this.listeners.set(ev, (this.listeners.get(ev) ?? []).filter(fn => fn !== cb));
            }

            addSourceBuffer(mime: string) {
                createdSourceMime = mime;
                return new MockSourceBuffer();
            }

            endOfStream() {
                this.readyState = 'ended';
                mediaSourceEnded = true;
            }
        }

        class HlsCapableMockAudio extends MockAudio {
            removeEventListener() {}
            canPlayType() {
                return '';
            }
        }

        vi.stubGlobal('Audio', HlsCapableMockAudio);
        vi.stubGlobal('MediaSource', MockMediaSource);
        const createObjectUrlSpy = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:hls-mse-1');

        const playlistUrl = 'https://playback.media-streaming.soundcloud.cloud/track-1/aac_96k/playlist.m3u8?expires=123';
        const m3u8Text = [
            '#EXTM3U',
            '#EXT-X-VERSION:7',
            '#EXT-X-MAP:URI="https://cdn.example.com/init.mp4"',
            '#EXTINF:10.0,',
            'https://cdn.example.com/data000.m4s',
            '#EXTINF:12.0,',
            'https://cdn.example.com/data001.m4s',
            '#EXT-X-ENDLIST',
        ].join('\n');

        const fetchSpy = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input: RequestInfo | URL) => {
            const u = String(input);
            if (u === playlistUrl) {
                return new Response(m3u8Text, { status: 200 });
            }
            if (u.endsWith('init.mp4')) {
                return new Response(new Uint8Array([1, 2, 3]), { status: 200 });
            }
            if (u.endsWith('data000.m4s')) {
                return new Response(new Uint8Array([4, 5]), { status: 200 });
            }
            if (u.endsWith('data001.m4s')) {
                return new Response(new Uint8Array([6, 7]), { status: 200 });
            }
            return new Response('', { status: 404 });
        });

        try {
            const { html5Play, html5Stop } = await import('./html5-audio');
            await html5Play(playlistUrl, 0.75);
            // Allow background lookahead pump to append segment 1 and seal stream
            await new Promise((r) => setTimeout(r, 25));

            expect(createdSourceMime).toContain('audio/mp4');
            expect(appendedBuffers.length).toBeGreaterThanOrEqual(2);
            expect(mediaSourceEnded).toBe(true);

            html5Stop();
            expect(revokeSpy).toHaveBeenCalledWith('blob:hls-mse-1');
        } finally {
            fetchSpy.mockRestore();
            createObjectUrlSpy.mockRestore();
        }
    });

    it('skips html5Preload cleanly for unresolved custom schemes and unsupported HLS playlists', async () => {
        const assignedSrcs: string[] = [];

        class PreloadMockAudio extends MockAudio {
            override load() {
                if (this.src) assignedSrcs.push(this.src);
            }
            canPlayType() {
                return '';
            }
        }

        vi.stubGlobal('Audio', PreloadMockAudio);
        const hlsUrl = 'https://playback.media-streaming.soundcloud.cloud/track-2/aac_96k/playlist.m3u8';
        const fetchSpy = vi.spyOn(globalThis, 'fetch').mockResolvedValue(
            new Response('#EXTM3U\n#EXT-X-VERSION:7\n#EXTINF:10,\nhttps://cdn.example.com/seg0.m4s\n', { status: 200 }),
        );

        try {
            const { html5Preload, html5Stop } = await import('./html5-audio');

            await html5Preload('soundcloud://760294024', 61, null);
            await html5Preload(hlsUrl, 62, null);

            expect(assignedSrcs).toEqual([]);
            html5Stop();
        } finally {
            fetchSpy.mockRestore();
        }
    });

    it('bypasses WebAudio graph and plays directly when AudioContext stays suspended', async () => {
        eqMockState.enabled = true;
        const createMediaElementSource = vi.fn();
        let lastAudio = null as MockAudio | null;

        class DirectCheckMockAudio extends MockAudio {
            constructor() {
                super();
                lastAudio = this;
            }
        }
        class SuspendedAudioContext {
            state = 'suspended';
            destination = {};
            createMediaElementSource = createMediaElementSource;
            createGain() {
                return { gain: { value: 1, cancelScheduledValues() {}, setTargetAtTime() {} }, connect() {}, disconnect() {} };
            }
            createAnalyser() {
                return { fftSize: 256, smoothingTimeConstant: 0.8, connect() {}, disconnect() {}, context: this };
            }
            async resume() {}
            async close() {}
        }

        vi.stubGlobal('Audio', DirectCheckMockAudio);
        vi.stubGlobal('AudioContext', SuspendedAudioContext);
        try {
            const { html5Play, html5Cleanup } = await import('./html5-audio');
            await html5Play('https://stream.example.com/suspended-eq.mp4', 0.8);

            expect(createMediaElementSource).not.toHaveBeenCalled();
            expect(lastAudio?.crossOrigin).toBeNull();
            expect(lastAudio?.paused).toBe(false);
            html5Cleanup();
        } finally {
            eqMockState.enabled = false;
        }
    });

    it('retries direct playback without crossOrigin when CORS play fails', async () => {
        eqMockState.enabled = true;
        const attempts: Array<{ crossOrigin: string | null; src: string }> = [];
        let createdSource = false;

        class CorsFailOnceMockAudio extends MockAudio {
            override async play() {
                attempts.push({ crossOrigin: this.crossOrigin, src: this.src });
                if (this.crossOrigin === 'anonymous') {
                    throw new DOMException('Format error', 'NotSupportedError');
                }
                return super.play();
            }
        }
        class RunningAudioContext {
            state = 'running';
            currentTime = 0;
            sampleRate = 48000;
            destination = {};
            createMediaElementSource() {
                createdSource = true;
                return { connect() {}, disconnect() {} };
            }
            createGain() {
                return { gain: { value: 1, cancelScheduledValues() {}, setTargetAtTime() {} }, connect() {}, disconnect() {} };
            }
            createAnalyser() {
                return { fftSize: 256, smoothingTimeConstant: 0.8, connect() {}, disconnect() {}, context: this };
            }
            async resume() {}
            async close() {}
        }

        vi.stubGlobal('Audio', CorsFailOnceMockAudio);
        vi.stubGlobal('AudioContext', RunningAudioContext);
        try {
            const { html5Play, html5Cleanup } = await import('./html5-audio');
            await html5Play('https://cors-retry.example.com/videoplayback?itag=18', 0.8);

            expect(createdSource).toBe(true);
            expect(attempts).toHaveLength(2);
            expect(attempts[0].crossOrigin).toBe('anonymous');
            expect(attempts[1].crossOrigin).toBeNull();
            html5Cleanup();
        } finally {
            eqMockState.enabled = false;
        }
    });

    it('bypasses EQ up front for known CORS-hostile hosts (googlevideo)', async () => {
        eqMockState.enabled = true;
        let createdSource = false;
        let lastAudio = null as MockAudio | null;

        class KnownHostileMockAudio extends MockAudio {
            constructor() {
                super();
                lastAudio = this;
            }
        }
        class RunningAudioContext {
            state = 'running';
            currentTime = 0;
            sampleRate = 48000;
            destination = {};
            createMediaElementSource() {
                createdSource = true;
                return { connect() {}, disconnect() {} };
            }
            createGain() {
                return { gain: { value: 1, cancelScheduledValues() {}, setTargetAtTime() {} }, connect() {}, disconnect() {} };
            }
            createAnalyser() {
                return { fftSize: 256, smoothingTimeConstant: 0.8, connect() {}, disconnect() {}, context: this };
            }
            async resume() {}
            async close() {}
        }

        vi.stubGlobal('Audio', KnownHostileMockAudio);
        vi.stubGlobal('AudioContext', RunningAudioContext);
        try {
            const { html5Play, html5Cleanup } = await import('./html5-audio');
            await html5Play('https://rr5---sn-abc.googlevideo.com/videoplayback?itag=18', 0.8);

            expect(createdSource).toBe(false);
            expect(lastAudio?.crossOrigin).toBeNull();
            expect(lastAudio?.paused).toBe(false);
            html5Cleanup();
        } finally {
            eqMockState.enabled = false;
        }
    });

    it('retries preload without CORS when an unknown host blocks anonymous requests', async () => {
        eqMockState.enabled = true;
        const created: Array<MockAudio> = [];

        class CorsFailPreloadMockAudio extends MockAudio {
            constructor() {
                super();
                created.push(this);
            }
            override load() {
                // Chromium surfaces a CORS rejection as a media error; simulate it
                // only for the anonymous attempt so the retry can succeed.
                if (this.crossOrigin === 'anonymous' && this.src) {
                    this.emit('error');
                }
            }
        }

        vi.stubGlobal('Audio', CorsFailPreloadMockAudio);
        try {
            const { html5Preload, html5Cleanup } = await import('./html5-audio');
            await html5Preload('https://preload-cors.example.com/stream.mp4', 42, null);
            await new Promise((r) => setTimeout(r, 10));

            expect(created.length).toBe(2);
            expect(created[0].crossOrigin).toBe('anonymous');
            expect(created[1].crossOrigin).toBeNull();
            expect(created[1].src).toBe('https://preload-cors.example.com/stream.mp4');
            html5Cleanup();
        } finally {
            eqMockState.enabled = false;
        }
    });
});
