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
});
