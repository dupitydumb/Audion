import { writable } from 'svelte/store';

const STORAGE_KEY = 'audion_home_layout_v1';
const PRESET_STORAGE_KEY = 'audion_home_preset_v1';

export type HomePreset = 'editorial' | 'classic';

export interface HomeSection {
    id: string;
    visible: boolean;
}

const defaultLayout: HomeSection[] = [
    { id: 'stats', visible: false },
    { id: 'pinned', visible: true },
    { id: 'quickplay', visible: true },
    { id: 'dailyMixes', visible: true },
    { id: 'recent', visible: true },
    { id: 'continue', visible: true },
    { id: 'added', visible: true },
    { id: 'topArtists', visible: true },
    { id: 'topTracks', visible: true },
    { id: 'topAlbums', visible: true },
    { id: 'charts', visible: true }
];

function loadPresetFromStorage(): HomePreset {
    if (typeof window === 'undefined') return 'editorial';
    try {
        const raw = localStorage.getItem(PRESET_STORAGE_KEY);
        return raw === 'classic' ? 'classic' : 'editorial';
    } catch {
        return 'editorial';
    }
}

export const homePreset = writable<HomePreset>(loadPresetFromStorage());

homePreset.subscribe((value) => {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(PRESET_STORAGE_KEY, value);
    } catch (e) {
        console.error('[homeLayout] failed to save preset:', e);
    }
});

export function setHomePreset(preset: HomePreset) {
    homePreset.set(preset);
}

function loadFromStorage(): HomeSection[] {
    if (typeof window === 'undefined') return defaultLayout;
    try {
        const raw = localStorage.getItem(STORAGE_KEY);
        if (!raw) return defaultLayout;
        const parsed = JSON.parse(raw);
        // Ensure any newly added sections are inserted near their default position if missing
        const merged: HomeSection[] = [...parsed];
        defaultLayout.forEach((defSec, defIdx) => {
            if (merged.some((s) => s.id === defSec.id)) return;
            const prevDefault = defIdx > 0 ? defaultLayout[defIdx - 1] : null;
            const anchorIdx = prevDefault
                ? merged.findIndex((s) => s.id === prevDefault.id)
                : -1;
            if (anchorIdx >= 0) {
                merged.splice(anchorIdx + 1, 0, { ...defSec });
            } else {
                merged.push({ ...defSec });
            }
        });
        return merged;
    } catch (e) {
        console.error('[homeLayout] failed to load:', e);
        return defaultLayout;
    }
}

function saveToStorage(state: HomeSection[]) {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
    } catch (e) {
        console.error('[homeLayout] failed to save:', e);
    }
}

const initial = loadFromStorage();
export const homeLayout = writable<HomeSection[]>(initial);

homeLayout.subscribe((v) => saveToStorage(v));

export function toggleSection(id: string) {
    homeLayout.update((state) => {
        return state.map(s => s.id === id ? { ...s, visible: !s.visible } : s);
    });
}

export function reorderSection(fromIndex: number, toIndex: number) {
    homeLayout.update((state) => {
        const result = [...state];
        const [removed] = result.splice(fromIndex, 1);
        result.splice(toIndex, 0, removed);
        return result;
    });
}
