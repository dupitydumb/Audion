import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

vi.mock('$lib/stores/equalizer', () => ({
    equalizer: {
        subscribe: (fn: (v: unknown) => void) => {
            fn({ enabled: false, preamp: 0, bands: [] });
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
    }

    addEventListener(event: string, cb: () => void) {
        const list = this.listeners.get(event) ?? [];
        list.push(cb);
        this.listeners.set(event, list);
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
        mod.html5Stop();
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

        // Preloading/swapping remote streams into WebKit <audio> must be skipped on iOS Tauri
        await html5Preload('https://example.com/next.m4a', 99, null);
        expect(await html5SwapPreload(99, 0.8)).toBe(false);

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
});
