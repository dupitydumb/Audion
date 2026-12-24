import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { get } from 'svelte/store';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { streamFallbackManager } from './streamFallbackManager';
import { writable } from 'svelte/store';
vi.mock('$lib/stores/palette', () => ({ albumPalette: writable(null), prewarmPalette: vi.fn(), extractPalette: vi.fn() }));
vi.mock('$lib/stores/mobile', () => ({
    detectIsMobileSync: () => false,
    isMobilePlatform: writable(false),
    isWideMobile: writable(false),
    isTV: writable(false),
}));
import {
    queue,
    queueIndex as currentIndex,
    shuffle as isShuffled,
    shuffledIndices,
    shuffledIndex,
    currentTime,
    duration,
    isPlaying,
    currentTrack,
} from './stores';
import { addToQueue, removeFromQueue, reorderQueue, clearUpcoming } from './queue';
import { _startReckoning, _stopReckoning, _correctReckoning } from './reckoning';
import './index';
import { updateMediaSessionPosition } from './media-session';
import {
    html5Play,
    html5Stop,
    html5Seek,
    html5SetVolume,
    html5SetCallbacks,
    html5GetState,
    html5Cleanup,
} from '../../services/html5-audio';

function makeTrack(id: number, title = `Track ${id}`): any {
    return {
        id,
        path: `/music/track-${id}.mp3`,
        title,
        artist: 'Test Artist',
        album: 'Test Album',
        duration: 180,
    };
}

class ControlledMockAudio {
    static instances: ControlledMockAudio[] = [];
    src = '';
    crossOrigin: string | null = null;
    preload = '';
    volume = 1;
    currentTime = 0;
    duration = 120;
    paused = true;
    ended = false;
    readyState = 4;
    error: any = null;
    private listeners = new Map<string, Set<EventListener>>();

    constructor() {
        ControlledMockAudio.instances.push(this);
    }

    addEventListener(type: string, fn: EventListener) {
        if (!this.listeners.has(type)) this.listeners.set(type, new Set());
        this.listeners.get(type)!.add(fn);
    }

    removeEventListener(type: string, fn: EventListener) {
        this.listeners.get(type)?.delete(fn);
    }

    dispatchEvent(event: Event) {
        for (const fn of this.listeners.get(event.type) ?? []) {
            fn(event);
        }
        return true;
    }

    listenerCount(type: string): number {
        return this.listeners.get(type)?.size ?? 0;
    }

    private attrs = new Map<string, string>();
    getAttribute(name: string) { return this.attrs.get(name) ?? (name === 'src' ? this.src : null); }
    removeAttribute(name: string) { this.attrs.delete(name); if (name === 'crossorigin') this.crossOrigin = null; if (name === 'src') this.src = ''; }
    setAttribute(name: string, val: string) { this.attrs.set(name, val); if (name === 'crossorigin') this.crossOrigin = val; if (name === 'src') this.src = val; }
    load() {}

    async play() {
        this.paused = false;
        this.dispatchEvent(new Event('play'));
    }

    pause() {
        this.paused = true;
        this.dispatchEvent(new Event('pause'));
    }
}

describe('Audio Playback Audit Mitigations (FE-01 .. FE-18)', () => {
    beforeEach(() => {
        streamFallbackManager.reset(101, 'https://stream.example.com/101');
        streamFallbackManager.reset(102, 'https://stream.example.com/102');
        queue.set([]);
        currentIndex.set(-1);
        isShuffled.set(false);
        shuffledIndices.set([]);
        shuffledIndex.set(0);
        currentTime.set(0);
        duration.set(0);
        isPlaying.set(false);
        currentTrack.set(null);
        ControlledMockAudio.instances = [];
        const storage = new Map<string, string>();
        (globalThis as any).localStorage = {
            getItem: (k: string) => storage.get(k) ?? null,
            setItem: (k: string, v: string) => { storage.set(k, String(v)); },
            removeItem: (k: string) => { storage.delete(k); },
            clear: () => { storage.clear(); },
        };
        (globalThis as any).window = globalThis;
        (globalThis as any).document = {
            createElement: (tag: string) => (tag === 'audio' ? new ControlledMockAudio() : {}),
            visibilityState: 'visible',
        };
        (globalThis as any).requestAnimationFrame = vi.fn(() => 1);
        (globalThis as any).cancelAnimationFrame = vi.fn();
    });

    afterEach(() => {
        vi.useRealTimers();
        html5Cleanup();
    });

    describe('FE-01: AbortSignal & superseded playback session cancellation', () => {
        it('aborts tryWithFallback immediately when AbortSignal fires during backoff sleep', async () => {
            vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
            const controller = new AbortController();
            const primaryFn = vi.fn().mockRejectedValue(new Error('network error'));
            const fallbackFn = vi.fn().mockResolvedValue('should-not-run');

            const promise = streamFallbackManager.tryWithFallback(
                101,
                'https://stream.example.com/101',
                primaryFn,
                fallbackFn,
                controller.signal
            );
            const expectation = expect(promise).rejects.toThrow('Session aborted');

            // Abort mid-backoff (at 200ms of 1000ms sleep)
            await vi.advanceTimersByTimeAsync(200);
            controller.abort();
            await expectation;

            expect(primaryFn).toHaveBeenCalledTimes(1);
            expect(fallbackFn).not.toHaveBeenCalled();
        });

        it('treats AbortError and superseded-session messages as non-retryable', () => {
            expect(streamFallbackManager.isRetryableError('Session aborted')).toBe(false);
            expect(streamFallbackManager.isRetryableError('AbortError: superseded')).toBe(false);
            expect(
                streamFallbackManager.isRetryableError('configureNativePlaybackAfterStart returned false')
            ).toBe(false);
        });

        it('aborts tryWithProviderCascade immediately when AbortSignal is already aborted', async () => {
            const controller = new AbortController();
            controller.abort();
            const p1 = vi.fn().mockResolvedValue('ok');
            const p2 = vi.fn().mockResolvedValue('ok2');

            await expect(
                streamFallbackManager.tryWithProviderCascade(102, 'https://stream.example.com/102', [p1, p2], {
                    signal: controller.signal,
                })
            ).rejects.toThrow('Session aborted');
            expect(p1).not.toHaveBeenCalled();
            expect(p2).not.toHaveBeenCalled();
        });
    });

    describe('FE-09: No double-sleep in tryWithFallback backoff loop', () => {
        it('sleeps exactly once per retry tier (1s, 2s, 4s) without extra recursive cooldown', async () => {
            vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
            const primaryFn = vi.fn().mockRejectedValue(new Error('timeout'));
            const fallbackFn = vi.fn().mockRejectedValue(new Error('fallback timeout'));

            const promise = streamFallbackManager.tryWithFallback(
                101,
                'https://stream.example.com/101',
                primaryFn,
                fallbackFn
            );
            const expectation = expect(promise).rejects.toThrow('fallback timeout');

            await vi.advanceTimersByTimeAsync(1000);
            expect(fallbackFn).toHaveBeenCalledTimes(1);
            await vi.advanceTimersByTimeAsync(2000);
            expect(fallbackFn).toHaveBeenCalledTimes(2);
            await vi.advanceTimersByTimeAsync(4000);
            expect(fallbackFn).toHaveBeenCalledTimes(3);
            await expectation;
        });
    });

    describe('FE-02, FE-03, FE-04, FE-08, FE-15: HTML5 Audio safety, seek clamping, and cleanup', () => {
        it('guards html5Seek against NaN, Infinity, negative, and >1 ratios (FE-08)', async () => {
            const origAudio = (globalThis as any).Audio;
            (globalThis as any).Audio = ControlledMockAudio;
            try {
                await html5Play('https://cdn.example.com/song.mp3', 0.8, 0, null);
                const audio = ControlledMockAudio.instances[0];
                audio.duration = 200;

                html5Seek(0.5);
                expect(audio.currentTime).toBe(100);

                // NaN & Infinity must not corrupt currentTime
                html5Seek(Number.NaN);
                expect(audio.currentTime).toBe(100);

                html5Seek(Number.POSITIVE_INFINITY);
                expect(audio.currentTime).toBe(100);

                // Negative clamps to 0, >1 clamps to duration
                html5Seek(-0.5);
                expect(audio.currentTime).toBe(0);

                html5Seek(2.5);
                expect(audio.currentTime).toBe(200);
            } finally {
                (globalThis as any).Audio = origAudio;
            }
        });

        it('clamps html5SetVolume to [0, 1] and ignores non-finite values', async () => {
            const origAudio = (globalThis as any).Audio;
            (globalThis as any).Audio = ControlledMockAudio;
            try {
                await html5Play('https://cdn.example.com/song.mp3', 0.5, 0, null);
                const audio = ControlledMockAudio.instances[0];

                html5SetVolume(1.8);
                expect(audio.volume).toBeLessThanOrEqual(1);
                html5SetVolume(-0.4);
                expect(audio.volume).toBeGreaterThanOrEqual(0);
                html5SetVolume(Number.NaN);
                expect(Number.isFinite(audio.volume)).toBe(true);
            } finally {
                (globalThis as any).Audio = origAudio;
            }
        });

        it('detaches Audio event listeners and resets state cleanly on html5Stop/html5Cleanup (FE-02, FE-15)', async () => {
            const origAudio = (globalThis as any).Audio;
            (globalThis as any).Audio = ControlledMockAudio;
            try {
                const onEnded = vi.fn();
                html5SetCallbacks({ onEnded, onPlayStateChange: vi.fn(), onTimeUpdate: vi.fn(), onError: vi.fn() });
                await html5Play('https://cdn.example.com/song.mp3', 0.7, 0, null);
                const audio = ControlledMockAudio.instances[0];

                html5Stop();
                expect(audio.paused).toBe(true);
                expect(html5GetState().isPlaying).toBe(false);

                // Firing ended on stopped/cleaned element must not trigger phantom advance
                audio.dispatchEvent(new Event('ended'));
                expect(onEnded).not.toHaveBeenCalled();
            } finally {
                (globalThis as any).Audio = origAudio;
            }
        });
    });

    describe('FE-06 & FE-07: Media Session position clamping & non-finite guards', () => {
        it('clamps position <= duration and skips setPositionState on invalid/non-finite duration', () => {
            const setPositionState = vi.fn();
            const origNavigator = globalThis.navigator;
            Object.defineProperty(globalThis, 'navigator', {
                value: { mediaSession: { setPositionState } },
                configurable: true,
            });
            try {
                // Invalid duration (NaN / 0) should not call setPositionState
                duration.set(0);
                currentTime.set(10);
                updateMediaSessionPosition();
                expect(setPositionState).not.toHaveBeenCalled();

                duration.set(Number.NaN);
                currentTime.set(10);
                updateMediaSessionPosition();
                expect(setPositionState).not.toHaveBeenCalled();

                // Position > duration must be clamped to duration
                duration.set(120);
                currentTime.set(150);
                updateMediaSessionPosition();
                expect(setPositionState).toHaveBeenCalledTimes(1);
                expect(setPositionState).toHaveBeenCalledWith(
                    expect.objectContaining({
                        duration: 120,
                        position: 120,
                    })
                );

                // Negative position clamped to 0
                setPositionState.mockClear();
                currentTime.set(-5);
                updateMediaSessionPosition();
                expect(setPositionState).toHaveBeenCalledWith(
                    expect.objectContaining({
                        duration: 120,
                        position: 0,
                    })
                );
            } finally {
                Object.defineProperty(globalThis, 'navigator', {
                    value: origNavigator,
                    configurable: true,
                });
            }
        });
    });

    describe('FE-13: Reckoning guards against NaN / negative timestamps', () => {
        it('does not corrupt currentTime when _startReckoning or _correctReckoning receives NaN or negative values', () => {
            duration.set(180);
            _startReckoning(Number.NaN);
            expect(Number.isFinite(get(currentTime))).toBe(true);
            expect(get(currentTime)).toBeGreaterThanOrEqual(0);

            _correctReckoning(-12);
            expect(get(currentTime)).toBeGreaterThanOrEqual(0);

            _stopReckoning(Number.NaN);
            expect(Number.isFinite(get(currentTime))).toBe(true);
        });
    });

    describe('FE-16 & FE-17: Queue shuffle integrity on add/remove/reorder', () => {
        it('keeps shuffledIndices synchronized and in-bounds when removing and reordering tracks', () => {
            const tracks = [makeTrack(1), makeTrack(2), makeTrack(3), makeTrack(4)];
            queue.set(tracks);
            currentIndex.set(1);
            isShuffled.set(true);
            shuffledIndices.set([1, 3, 0, 2]);
            shuffledIndex.set(0);

            // Remove an upcoming track (index 2)
            removeFromQueue(2);
            const qAfterRemove = get(queue);
            const shAfterRemove = get(shuffledIndices);
            expect(qAfterRemove.length).toBe(3);
            expect(shAfterRemove.length).toBe(3);
            expect(new Set(shAfterRemove).size).toBe(3);
            for (const idx of shAfterRemove) {
                expect(idx).toBeGreaterThanOrEqual(0);
                expect(idx).toBeLessThan(qAfterRemove.length);
            }

            // Reorder remaining tracks
            reorderQueue(0, 2);
            const shAfterReorder = get(shuffledIndices);
            expect(shAfterReorder.length).toBe(3);
            expect(new Set(shAfterReorder).size).toBe(3);
            for (const idx of shAfterReorder) {
                expect(idx).toBeGreaterThanOrEqual(0);
                expect(idx).toBeLessThan(3);
            }

            // Add new track while shuffled
            addToQueue([makeTrack(5)]);
            const qAfterAdd = get(queue);
            const shAfterAdd = get(shuffledIndices);
            expect(qAfterAdd.length).toBe(4);
            expect(shAfterAdd.length).toBe(4);
            expect(new Set(shAfterAdd).size).toBe(4);

            // Clear upcoming preserves only current track cleanly
            clearUpcoming();
            expect(get(queue).length).toBeGreaterThanOrEqual(1);
            expect(get(currentIndex)).toBeGreaterThanOrEqual(0);
            expect(get(currentIndex)).toBeLessThan(get(queue).length);
        });
    });

    describe('FE-05, FE-10, FE-11, FE-12, FE-18: Source-level invariants in playback.ts & backend.ts', () => {
        it('verifies AbortController session wiring and non-finite guards are present in playback.ts and backend.ts', () => {
            const playbackSrc = readFileSync(resolve(__dirname, 'playback.ts'), 'utf8');
            const backendSrc = readFileSync(resolve(__dirname, 'backend.ts'), 'utf8');

            // FE-01 / FE-05: AbortController cancellation wired into playback sessions
            expect(playbackSrc).toMatch(/AbortController/);
            // FE-10 / FE-11: Finite guards on seek/position updates
            expect(playbackSrc).toMatch(/Number\.isFinite/);
            // FE-12 / FE-18: Guarded backend event handling
            expect(backendSrc).toMatch(/Number\.isFinite|isFinite/);
        });
    });
});
