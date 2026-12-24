import { describe, it, expect, beforeEach, vi } from 'vitest';
import { get } from 'svelte/store';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

function createMemoryStorage() {
    const map = new Map<string, string>();
    return {
        getItem: (key: string) => (map.has(key) ? map.get(key)! : null),
        setItem: (key: string, value: string) => {
            map.set(key, String(value));
        },
        removeItem: (key: string) => {
            map.delete(key);
        },
        clear: () => map.clear(),
    };
}

describe('fullscreenLayout & meshSettings stores', () => {
    beforeEach(() => {
        vi.resetModules();
        const ls = createMemoryStorage();
        vi.stubGlobal('localStorage', ls);
        vi.stubGlobal('window', { localStorage: ls });
    });

    it('applies all 4 fullscreen presets and resets cleanly to default', async () => {
        const mod = await import('./fullscreenLayout');

        expect(get(mod.fullscreenLayout).preset).toBe('default');
        expect(get(mod.fullscreenLayout).desktopPaneOrder).toBe('player-left');

        mod.applyFullscreenPreset('artwork-focus');
        let st = get(mod.fullscreenLayout);
        expect(st.preset).toBe('artwork-focus');
        expect(st.desktopPaneOrder).toBe('centered');
        expect(st.desktopArtworkSize).toBe('large');
        expect(st.mobileArtworkSize).toBe('large');
        expect(st.mobileAlignment).toBe('center');
        expect(st.mobileDockPlacement).toBe('header');

        mod.applyFullscreenPreset('lyrics-focus');
        st = get(mod.fullscreenLayout);
        expect(st.preset).toBe('lyrics-focus');
        expect(st.desktopPaneOrder).toBe('player-right');
        expect(st.desktopArtworkSize).toBe('small');
        expect(st.mobileArtworkSize).toBe('small');

        mod.applyFullscreenPreset('thumb-first');
        st = get(mod.fullscreenLayout);
        expect(st.preset).toBe('thumb-first');
        expect(st.mobileBlocks[st.mobileBlocks.length - 1].id).toBe('scrubber');

        mod.resetFullscreenLayout();
        expect(get(mod.fullscreenLayout).preset).toBe('default');
    });

    it('updates desktop and mobile alignment, artwork size, pane order, and dock placement independently', async () => {
        const mod = await import('./fullscreenLayout');

        mod.setDesktopPaneOrder('player-right');
        mod.setDesktopAlignment('left');
        mod.setMobileAlignment('center');
        mod.setArtworkSize('desktop', 'large');
        mod.setArtworkSize('mobile', 'small');
        mod.setMobileDockPlacement('header');

        const st = get(mod.fullscreenLayout);
        expect(st.preset).toBe('custom');
        expect(st.desktopPaneOrder).toBe('player-right');
        expect(st.desktopAlignment).toBe('left');
        expect(st.mobileAlignment).toBe('center');
        expect(st.desktopArtworkSize).toBe('large');
        expect(st.mobileArtworkSize).toBe('small');
        expect(st.mobileDockPlacement).toBe('header');
    });

    it('reorders and toggles blocks while keeping playback controls always visible', async () => {
        const mod = await import('./fullscreenLayout');

        const beforeFirst = get(mod.fullscreenLayout).mobileBlocks[0].id;
        const beforeSecond = get(mod.fullscreenLayout).mobileBlocks[1].id;
        mod.reorderFullscreenBlock('mobile', 0, 1);

        expect(get(mod.fullscreenLayout).mobileBlocks[0].id).toBe(beforeSecond);
        expect(get(mod.fullscreenLayout).mobileBlocks[1].id).toBe(beforeFirst);

        // Toggle artwork off
        mod.toggleFullscreenBlock('mobile', 'artwork');
        expect(get(mod.fullscreenLayout).mobileBlocks.find((b) => b.id === 'artwork')?.visible).toBe(false);

        // Controls cannot be hidden
        mod.toggleFullscreenBlock('mobile', 'controls');
        expect(get(mod.fullscreenLayout).mobileBlocks.find((b) => b.id === 'controls')?.visible).toBe(true);

        // Direct setFullscreenBlocks also enforces controls visibility
        mod.setFullscreenBlocks('desktop', [{ id: 'controls', visible: false }]);
        expect(get(mod.fullscreenLayout).desktopBlocks.find((b) => b.id === 'controls')?.visible).toBe(true);
    });

    it('persists and recovers fullscreenLayout from localStorage', async () => {
        localStorage.setItem(
            'audion_fullscreen_layout_v1',
            JSON.stringify({
                preset: 'custom',
                desktopPaneOrder: 'centered',
                desktopAlignment: 'left',
                desktopArtworkSize: 'small',
                mobileAlignment: 'center',
                mobileArtworkSize: 'large',
                mobileDockPlacement: 'header',
                desktopBlocks: [{ id: 'controls', visible: false }],
                mobileBlocks: [{ id: 'artwork', visible: false }],
            }),
        );

        const mod = await import('./fullscreenLayout');
        const st = get(mod.fullscreenLayout);
        expect(st.desktopPaneOrder).toBe('centered');
        expect(st.mobileArtworkSize).toBe('large');
        expect(st.desktopBlocks.find((b) => b.id === 'controls')?.visible).toBe(true);
        expect(st.mobileBlocks.find((b) => b.id === 'artwork')?.visible).toBe(false);
        expect(st.mobileBlocks.length).toBe(mod.DEFAULT_MOBILE_BLOCKS.length);
    });

    it('persists and resets meshSettings including colorMode', async () => {
        const { meshSettings, DEFAULT_MESH_SETTINGS } = await import('./meshSettings');

        meshSettings.update((s) => ({
            ...s,
            enabled: false,
            blur: 80,
            colorMode: 'dark',
            speed: 1.75,
        }));

        const saved = JSON.parse(localStorage.getItem('audion:mesh-settings') || '{}');
        expect(saved.enabled).toBe(false);
        expect(saved.blur).toBe(80);
        expect(saved.colorMode).toBe('dark');

        meshSettings.reset();
        expect(get(meshSettings)).toEqual(DEFAULT_MESH_SETTINGS);
    });

    it('wires alignment, monotonic artwork sizes, cover-radius, and reduced-motion vinyl spin in FullScreenPlayer.svelte', () => {
        const src = readFileSync(
            resolve(process.cwd(), 'src/lib/components/fullscreen/FullScreenPlayer.svelte'),
            'utf8',
        );

        // Desktop alignment bindings
        expect(src).toContain('class:align-center={$fullscreenLayout.desktopAlignment === "center"}');
        expect(src).toContain('.desktop-left.align-center .desktop-track-details');

        // Mobile artwork size bindings not overridden by $isCompactPhone
        expect(src).toContain('class:art-size-small={$fullscreenLayout.mobileArtworkSize === "small"}');
        expect(src).toContain('class:art-size-large={$fullscreenLayout.mobileArtworkSize === "large"}');
        expect(src).toContain('.player-content.mobile-view:not(.compact-landscape):not(.wide-mobile).has-compact-lyrics.art-size-large .art-container');

        // Mobile cover radius uses theme token
        expect(src).toContain('border-radius: var(--cover-radius, 18px);');

        // Vinyl spin respects in-app reduced motion
        expect(src).toContain(':global(html[data-reduced-motion="true"]) .vinyl-spin img');
    });
});
