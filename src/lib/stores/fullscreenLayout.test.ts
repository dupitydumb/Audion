import { describe, it, expect, beforeEach, vi } from 'vitest';
import { get } from 'svelte/store';

describe('fullscreenLayout store', () => {
    const storage = new Map<string, string>();

    beforeEach(() => {
        storage.clear();
        vi.stubGlobal('window', {});
        vi.stubGlobal('localStorage', {
            getItem: (k: string) => storage.get(k) ?? null,
            setItem: (k: string, v: string) => storage.set(k, v),
            removeItem: (k: string) => storage.delete(k),
        });
        vi.resetModules();
    });

    it('applies presets, reorders blocks, and keeps playback controls visible', async () => {
        const mod = await import('./fullscreenLayout');

        expect(get(mod.fullscreenLayout).preset).toBe('default');

        mod.applyFullscreenPreset('lyrics-focus');
        expect(get(mod.fullscreenLayout).desktopPaneOrder).toBe('player-right');
        expect(get(mod.fullscreenLayout).mobileBlocks[0].id).toBe('trackInfo');

        // Reorder mobile blocks
        mod.reorderFullscreenBlock('mobile', 0, 2);
        expect(get(mod.fullscreenLayout).preset).toBe('custom');
        expect(get(mod.fullscreenLayout).mobileBlocks[2].id).toBe('trackInfo');

        // Toggling qualityRating off works, but controls cannot be hidden
        mod.toggleFullscreenBlock('mobile', 'qualityRating');
        expect(
            get(mod.fullscreenLayout).mobileBlocks.find((b) => b.id === 'qualityRating')?.visible
        ).toBe(false);

        mod.toggleFullscreenBlock('mobile', 'controls');
        expect(
            get(mod.fullscreenLayout).mobileBlocks.find((b) => b.id === 'controls')?.visible
        ).toBe(true);
    });

    it('merges newly introduced block IDs when loading older stored layouts', async () => {
        storage.set(
            'audion_fullscreen_layout_v1',
            JSON.stringify({
                preset: 'custom',
                desktopPaneOrder: 'centered',
                desktopBlocks: [
                    { id: 'trackInfo', visible: true },
                    { id: 'controls', visible: false }, // should be forced visible
                ],
                mobileBlocks: [{ id: 'artwork', visible: true }],
            })
        );

        const mod = await import('./fullscreenLayout');
        const state = get(mod.fullscreenLayout);
        expect(state.desktopPaneOrder).toBe('centered');
        expect(state.desktopBlocks[0].id).toBe('trackInfo');
        expect(state.desktopBlocks.find((b) => b.id === 'controls')?.visible).toBe(true);
        expect(state.desktopBlocks.length).toBe(mod.DEFAULT_DESKTOP_BLOCKS.length);
        expect(state.mobileBlocks.length).toBe(mod.DEFAULT_MOBILE_BLOCKS.length);
    });
});
