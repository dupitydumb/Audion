import { writable, get } from 'svelte/store';

const STORAGE_KEY = 'audion_seen_hints';

function loadSeenHints(): string[] {
    if (typeof window === 'undefined') return [];
    try {
        const raw = localStorage.getItem(STORAGE_KEY);
        if (!raw) return [];
        const parsed: unknown = JSON.parse(raw);
        return Array.isArray(parsed)
            ? parsed.filter((item): item is string => typeof item === 'string')
            : [];
    } catch {
        return [];
    }
}

function saveSeenHints(hints: string[]): void {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(hints));
    } catch {
        // Storage may be unavailable in restricted contexts
    }
}

export const seenHints = writable<string[]>(loadSeenHints());

export function hasSeenHint(id: string): boolean {
    return get(seenHints).includes(id);
}

export function dismissHint(id: string): void {
    seenHints.update((current) => {
        if (current.includes(id)) return current;
        const next = [...current, id];
        saveSeenHints(next);
        return next;
    });
}

export function resetAllHints(): void {
    seenHints.set([]);
    saveSeenHints([]);
}
