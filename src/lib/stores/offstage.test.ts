import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { get } from 'svelte/store';

vi.mock('./ui', async () => {
    const { writable } = await import('svelte/store');
    return {
        isFullScreen: writable(false),
        isMiniPlayer: writable(false),
    };
});

vi.mock('$lib/stores/settings', async () => {
    const { writable } = await import('svelte/store');
    return {
        appSettings: writable({ crossfadeSeconds: 0, replayGainEnabled: false }),
    };
});

vi.mock('$lib/services/html5-audio', () => ({
    html5GetState: vi.fn(() => ({ position: 0, duration: 180 })),
    html5SetReplayGainEnabled: vi.fn(),
}));

describe('offstage window-hidden freeze & reckoning throttling', () => {
    let rafCallbacks: Array<(t: number) => void> = [];
    let rafMock: ReturnType<typeof vi.fn>;
    let cancelRafMock: ReturnType<typeof vi.fn>;

    beforeEach(() => {
        rafCallbacks = [];
        let nextId = 1;
        rafMock = vi.fn((cb: (t: number) => void) => {
            rafCallbacks.push(cb);
            return nextId++;
        });
        cancelRafMock = vi.fn();
        vi.stubGlobal('requestAnimationFrame', rafMock);
        vi.stubGlobal('cancelAnimationFrame', cancelRafMock);
    });

    afterEach(() => {
        vi.unstubAllGlobals();
        vi.resetModules();
    });

    it('isBackgroundFrozen follows isWindowHidden unless manually overridden', async () => {
        const offstage = await import('./offstage');

        offstage.resetBackgroundFrozen();
        offstage.isWindowHidden.set(false);
        expect(get(offstage.isBackgroundFrozen)).toBe(false);

        offstage.isWindowHidden.set(true);
        expect(get(offstage.isBackgroundFrozen)).toBe(true);

        offstage.setBackgroundFrozen(false);
        expect(get(offstage.isBackgroundFrozen)).toBe(false);

        offstage.resetBackgroundFrozen();
        expect(get(offstage.isBackgroundFrozen)).toBe(true);
        offstage.isWindowHidden.set(false);
    });

    it('reckoning pauses rAF while isWindowHidden is true and resumes + snaps on restore', async () => {
        const offstage = await import('./offstage');
        const stores = await import('./player/stores');
        const reckoning = await import('./player/reckoning');

        stores.duration.set(200);
        stores.isPlaying.set(true);
        offstage.isWindowHidden.set(false);

        reckoning._startReckoning(10);
        expect(rafMock).toHaveBeenCalledTimes(1);

        // Minimizing / hiding cancels active rAF
        offstage.isWindowHidden.set(true);
        expect(cancelRafMock).toHaveBeenCalled();

        const callsWhileHidden = rafMock.mock.calls.length;
        // Restoring snaps currentTime and restarts rAF
        offstage.isWindowHidden.set(false);
        expect(rafMock.mock.calls.length).toBeGreaterThan(callsWhileHidden);

        reckoning._stopReckoning();
    });
});
