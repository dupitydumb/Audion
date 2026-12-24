import { describe, it, expect, beforeEach, vi } from 'vitest';
import { get } from 'svelte/store';

function makeLocalStorage() {
    const data = new Map<string, string>();
    return {
        get length() { return data.size; },
        key(i: number) { return Array.from(data.keys())[i] ?? null; },
        getItem(k: string) { return data.has(k) ? data.get(k)! : null; },
        setItem(k: string, v: string) { data.set(k, String(v)); },
        removeItem(k: string) { data.delete(k); },
        clear() { data.clear(); },
    };
}

describe('resumePosition store (Wave 4)', () => {
    beforeEach(() => {
        vi.resetModules();
        const ls = makeLocalStorage();
        vi.stubGlobal('window', { localStorage: ls });
        vi.stubGlobal('localStorage', ls);
    });

    it('ignores short tracks below threshold and records long tracks within safe window', async () => {
        const { resumePosition } = await import('./resumePosition');

        // Default threshold is 900s (15 min)
        resumePosition.record('short-song', 120, 240, true);
        expect(resumePosition.getSavedPosition('short-song', 240)).toBe(0);

        // Long podcast (3600s) at 420s -> saved
        resumePosition.record('podcast-1', 420.8, 3600, true);
        expect(resumePosition.getSavedPosition('podcast-1', 3600)).toBe(420);

        // Near start (< 10s) clears existing bookmark
        resumePosition.record('podcast-1', 5, 3600, true);
        expect(resumePosition.getSavedPosition('podcast-1', 3600)).toBe(0);

        // Save again, then near end (>= 96%) clears existing bookmark
        resumePosition.record('podcast-1', 1800, 3600, true);
        expect(resumePosition.getSavedPosition('podcast-1', 3600)).toBe(1800);
        resumePosition.record('podcast-1', 3500, 3600, true);
        expect(resumePosition.getSavedPosition('podcast-1', 3600)).toBe(0);
    });

    it('respects enabled toggle, configurable threshold, clearTrack, and clearAll', async () => {
        const { resumePosition } = await import('./resumePosition');

        resumePosition.setMinDurationSeconds(300); // 5 min
        resumePosition.record('mix-1', 150, 400, true);
        expect(resumePosition.getSavedPosition('mix-1', 400)).toBe(150);

        resumePosition.setEnabled(false);
        expect(resumePosition.getSavedPosition('mix-1', 400)).toBe(0);

        resumePosition.setEnabled(true);
        expect(resumePosition.getSavedPosition('mix-1', 400)).toBe(150);

        resumePosition.clearTrack('mix-1');
        expect(resumePosition.getSavedPosition('mix-1', 400)).toBe(0);

        resumePosition.record('a', 100, 500, true);
        resumePosition.record('b', 200, 500, true);
        resumePosition.clearAll();
        expect(Object.keys(get(resumePosition).positions)).toHaveLength(0);
    });

    it('prunes oldest entries beyond MAX_ENTRIES (100)', async () => {
        const { resumePosition } = await import('./resumePosition');
        resumePosition.setMinDurationSeconds(60);

        let fakeNow = 1_000_000;
        const nowSpy = vi.spyOn(Date, 'now').mockImplementation(() => (fakeNow += 1000));

        for (let i = 0; i < 110; i++) {
            resumePosition.record(`track-${i}`, 120, 600, true);
        }

        const keys = Object.keys(get(resumePosition).positions);
        expect(keys).toHaveLength(100);
        expect(keys).not.toContain('track-0');
        expect(keys).toContain('track-109');

        nowSpy.mockRestore();
    });
});
