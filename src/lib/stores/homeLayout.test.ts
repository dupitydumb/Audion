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

describe('homeLayout store', () => {
    beforeEach(() => {
        vi.resetModules();
        const ls = makeLocalStorage();
        vi.stubGlobal('window', { localStorage: ls });
        vi.stubGlobal('localStorage', ls);
    });

    it('includes dailyMixes visible by default right after quickplay', async () => {
        const { homeLayout } = await import('./homeLayout');
        const sections = get(homeLayout);
        const qpIdx = sections.findIndex((s) => s.id === 'quickplay');
        const dmIdx = sections.findIndex((s) => s.id === 'dailyMixes');

        expect(dmIdx).toBeGreaterThan(-1);
        expect(dmIdx).toBe(qpIdx + 1);
        expect(sections[dmIdx].visible).toBe(true);
    });

    it('inserts dailyMixes after quickplay when migrating legacy saved home layout', async () => {
        const legacy = [
            { id: 'pinned', visible: true },
            { id: 'quickplay', visible: true },
            { id: 'recent', visible: true },
            { id: 'charts', visible: false },
        ];
        localStorage.setItem('audion_home_layout_v1', JSON.stringify(legacy));

        const { homeLayout } = await import('./homeLayout');
        const sections = get(homeLayout);
        const ids = sections.map((s) => s.id);

        expect(ids.indexOf('dailyMixes')).toBe(ids.indexOf('quickplay') + 1);
        expect(sections.find((s) => s.id === 'dailyMixes')?.visible).toBe(true);
        expect(sections.find((s) => s.id === 'charts')?.visible).toBe(false);
    });

    it('toggles and reorders dailyMixes cleanly', async () => {
        const { homeLayout, toggleSection, reorderSection } = await import('./homeLayout');

        toggleSection('dailyMixes');
        expect(get(homeLayout).find((s) => s.id === 'dailyMixes')?.visible).toBe(false);

        const fromIdx = get(homeLayout).findIndex((s) => s.id === 'dailyMixes');
        reorderSection(fromIdx, 0);
        expect(get(homeLayout)[0].id).toBe('dailyMixes');
    });
});
