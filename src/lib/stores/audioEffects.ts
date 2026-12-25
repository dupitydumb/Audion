import { writable } from 'svelte/store';
import { shouldUseNativeAudio, nativeAudioSetEffects } from '$lib/services/native-audio';

export interface AudioEffectsState {
    speed: number;          // 0.5 .. 2.0 (default 1.0)
    preservePitch: boolean; // default true
    balance: number;        // -1.0 (L) .. 0 (C) .. +1.0 (R)
    monoDownmix: boolean;   // default false
}

const STORAGE_KEY = 'audion_audio_effects_v1';

export const DEFAULT_AUDIO_EFFECTS: AudioEffectsState = {
    speed: 1.0,
    preservePitch: true,
    balance: 0,
    monoDownmix: false,
};

function clamp(v: number, min: number, max: number): number {
    return Math.min(max, Math.max(min, v));
}

function loadState(): AudioEffectsState {
    if (typeof window === 'undefined') return { ...DEFAULT_AUDIO_EFFECTS };
    try {
        const raw = localStorage.getItem(STORAGE_KEY);
        if (!raw) return { ...DEFAULT_AUDIO_EFFECTS };
        const parsed = JSON.parse(raw) as Partial<AudioEffectsState>;
        return {
            speed: typeof parsed.speed === 'number' ? clamp(Math.round(parsed.speed * 100) / 100, 0.5, 2.0) : 1.0,
            preservePitch: typeof parsed.preservePitch === 'boolean' ? parsed.preservePitch : true,
            balance: typeof parsed.balance === 'number' ? clamp(Math.round(parsed.balance * 100) / 100, -1, 1) : 0,
            monoDownmix: typeof parsed.monoDownmix === 'boolean' ? parsed.monoDownmix : false,
        };
    } catch {
        return { ...DEFAULT_AUDIO_EFFECTS };
    }
}

function saveState(state: AudioEffectsState): void {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
    } catch {
        // ignore storage errors
    }
}

function syncNativeAudioEffects(state: AudioEffectsState): void {
    shouldUseNativeAudio()
        .then((useNative) => {
            if (!useNative) return;
            return nativeAudioSetEffects({
                speed: state.speed,
                balance: state.balance,
                monoDownmix: state.monoDownmix,
            });
        })
        .catch(() => {
            // ignore non-Tauri or startup races
        });
}

function createAudioEffectsStore() {
    const { subscribe, set, update } = writable<AudioEffectsState>(loadState());

    function apply(fn: (s: AudioEffectsState) => AudioEffectsState) {
        update((cur) => {
            const next = fn(cur);
            saveState(next);
            syncNativeAudioEffects(next);
            return next;
        });
    }

    return {
        subscribe,
        setSpeed(speed: number) {
            const clamped = clamp(Math.round(speed * 20) / 20, 0.5, 2.0);
            apply((s) => ({ ...s, speed: clamped }));
        },
        setPreservePitch(preservePitch: boolean) {
            apply((s) => ({ ...s, preservePitch }));
        },
        setBalance(balance: number) {
            const clamped = clamp(Math.round(balance * 100) / 100, -1, 1);
            apply((s) => ({ ...s, balance: Math.abs(clamped) < 0.03 ? 0 : clamped }));
        },
        setMonoDownmix(monoDownmix: boolean) {
            apply((s) => ({ ...s, monoDownmix }));
        },
        reset() {
            const next = { ...DEFAULT_AUDIO_EFFECTS };
            saveState(next);
            set(next);
            syncNativeAudioEffects(next);
        },
    };
}

export const audioEffects = createAudioEffectsStore();
