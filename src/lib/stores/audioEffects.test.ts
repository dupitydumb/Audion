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

describe('audioEffects store (Wave 4)', () => {
    beforeEach(() => {
        vi.resetModules();
        const ls = makeLocalStorage();
        vi.stubGlobal('window', { localStorage: ls });
        vi.stubGlobal('localStorage', ls);
    });

    it('initializes with neutral defaults and clamps speed and balance bounds', async () => {
        const { audioEffects, DEFAULT_AUDIO_EFFECTS } = await import('./audioEffects');

        expect(get(audioEffects)).toEqual(DEFAULT_AUDIO_EFFECTS);

        // Speed clamping [0.5, 2.0] and 0.05 step rounding
        audioEffects.setSpeed(3.5);
        expect(get(audioEffects).speed).toBe(2.0);
        audioEffects.setSpeed(0.1);
        expect(get(audioEffects).speed).toBe(0.5);
        audioEffects.setSpeed(1.25);
        expect(get(audioEffects).speed).toBe(1.25);

        // Balance clamping [-1, 1] and center snap deadzone (< 0.03 -> 0)
        audioEffects.setBalance(-2.5);
        expect(get(audioEffects).balance).toBe(-1);
        audioEffects.setBalance(1.8);
        expect(get(audioEffects).balance).toBe(1);
        audioEffects.setBalance(0.02);
        expect(get(audioEffects).balance).toBe(0);
        audioEffects.setBalance(-0.45);
        expect(get(audioEffects).balance).toBe(-0.45);

        // Toggles
        audioEffects.setPreservePitch(false);
        audioEffects.setMonoDownmix(true);
        expect(get(audioEffects)).toEqual({
            speed: 1.25,
            preservePitch: false,
            balance: -0.45,
            monoDownmix: true,
        });

        // Reset restores defaults
        audioEffects.reset();
        expect(get(audioEffects)).toEqual(DEFAULT_AUDIO_EFFECTS);
    });

    it('persists state across reloads and recovers from corrupt localStorage', async () => {
        const mod1 = await import('./audioEffects');
        mod1.audioEffects.setSpeed(1.5);
        mod1.audioEffects.setMonoDownmix(true);
        mod1.audioEffects.setBalance(0.3);

        vi.resetModules();
        const mod2 = await import('./audioEffects');
        expect(get(mod2.audioEffects)).toEqual({
            speed: 1.5,
            preservePitch: true,
            balance: 0.3,
            monoDownmix: true,
        });

        localStorage.setItem('audion_audio_effects_v1', '{broken-json');
        vi.resetModules();
        const mod3 = await import('./audioEffects');
        expect(get(mod3.audioEffects)).toEqual(mod3.DEFAULT_AUDIO_EFFECTS);
    });
});
