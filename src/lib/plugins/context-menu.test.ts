import { describe, it, expect, beforeEach, vi } from 'vitest';

const addToastMock = vi.fn();

vi.mock('$lib/stores/toast', () => ({
    addToast: (...args: any[]) => addToastMock(...args),
}));

vi.mock('$lib/stores/mobile', async () => {
    const { readable } = await import('svelte/store');
    return {
        isMobile: readable(false),
    };
});

import {
    PluginContextMenuManager,
    mergePluginContextMenuItems,
    pluginContextMenuManager,
} from './context-menu';
import type { Track, Album } from '$lib/api/tauri';
import type { ContextMenuItem } from '$lib/stores/ui';

function makeTrack(overrides: Partial<Track> = {}): Track {
    return {
        id: 1,
        path: '/music/song.mp3',
        title: 'Test Song',
        artist: 'Test Artist',
        album: 'Test Album',
        duration: 180,
        ...overrides,
    } as Track;
}

function makeAlbum(overrides: Partial<Album> = {}): Album {
    return {
        id: 10,
        name: 'Test Album',
        artist: 'Test Artist',
        ...overrides,
    } as Album;
}

describe('PluginContextMenuManager', () => {
    let manager: PluginContextMenuManager;

    beforeEach(() => {
        manager = new PluginContextMenuManager();
        pluginContextMenuManager.clearAll();
        addToastMock.mockReset();
    });

    it('orders deterministically by priority, plugin name, and item id', () => {
        manager.registerItem('Beta', { target: 'track', id: 'b1', label: 'Beta 1', priority: 20, action: () => {} });
        manager.registerItem('Alpha', { target: 'track', id: 'a2', label: 'Alpha 2', priority: 20, action: () => {} });
        manager.registerItem('Alpha', { target: 'track', id: 'a1', label: 'Alpha 1', priority: 20, action: () => {} });
        manager.registerItem('Gamma', { target: 'track', id: 'g1', label: 'Gamma First', priority: 5, action: () => {} });

        // 4 items -> grouped: Alpha (2 items) becomes submenu, Gamma & Beta stay inline
        const items = manager.getMenuItems('track', {
            track: makeTrack(),
            getTracks: async () => [],
            surface: 'library',
            isMobile: false,
        });

        expect(items.map((i) => (i.type === 'separator' ? '---' : i.label))).toEqual([
            'Alpha',
            'Gamma First',
            'Beta 1',
        ]);
        const alphaGroup = items[0];
        if (alphaGroup.type !== 'separator') {
            expect(alphaGroup.submenu?.map((s) => (s.type === 'separator' ? '---' : s.label))).toEqual([
                'Alpha 1',
                'Alpha 2',
            ]);
        }
    });

    it('keeps up to 3 items inline and groups beyond 3 with overflow cap', () => {
        manager.registerItem('P1', { target: 'track', id: 'i1', label: 'One', priority: 1, action: () => {} });
        manager.registerItem('P2', { target: 'track', id: 'i2', label: 'Two', priority: 2, action: () => {} });
        manager.registerItem('P3', { target: 'track', id: 'i3', label: 'Three', priority: 3, action: () => {} });

        let items = manager.getMenuItems('track', {
            track: makeTrack(),
            getTracks: async () => [],
            surface: 'library',
            isMobile: false,
        });
        expect(items).toHaveLength(3);
        expect(items.every((i) => i.type !== 'separator' && !i.submenu)).toBe(true);

        // Add 3 more single-item plugins (total 6 > 5 top-level cap)
        manager.registerItem('P4', { target: 'track', id: 'i4', label: 'Four', priority: 4, action: () => {} });
        manager.registerItem('P5', { target: 'track', id: 'i5', label: 'Five', priority: 5, action: () => {} });
        manager.registerItem('P6', { target: 'track', id: 'i6', label: 'Six', priority: 6, action: () => {} });

        items = manager.getMenuItems('track', {
            track: makeTrack(),
            getTracks: async () => [],
            surface: 'library',
            isMobile: false,
        });
        expect(items).toHaveLength(5);
        const overflow = items[4];
        expect(overflow.type !== 'separator' && overflow.label).toBe('More plugins');
        if (overflow.type !== 'separator') {
            expect(overflow.submenu?.map((s) => (s.type === 'separator' ? '---' : s.label))).toEqual(['Five', 'Six']);
        }
    });

    it('filters by target, surface, multi-select, and when()', () => {
        manager.registerItem('P1', {
            target: ['track', 'album'],
            id: 'local-only',
            label: 'Local Only',
            surfaces: ['library', 'discover'],
            when: (ctx) => ctx.target === 'album' || ctx.track?.source_type === 'local',
            action: () => {},
        });
        manager.registerItem('P1', {
            target: 'track',
            id: 'multi-ok',
            label: 'Multi Action',
            multi: true,
            action: () => {},
        });

        // Stream track on library -> only multi-ok
        expect(
            manager.getMenuItems('track', {
                track: makeTrack({ source_type: 'youtube' }),
                getTracks: async () => [],
                surface: 'library',
            }).map((i) => (i.type === 'separator' ? '' : i.label)),
        ).toEqual(['Multi Action']);

        // Local track on queue surface -> local-only filtered by surface
        expect(
            manager.getMenuItems('track', {
                track: makeTrack({ source_type: 'local' }),
                getTracks: async () => [],
                surface: 'queue',
            }).map((i) => (i.type === 'separator' ? '' : i.label)),
        ).toEqual(['Multi Action']);

        // Multi-select -> only multi: true items
        expect(
            manager.getMenuItems('track', {
                track: makeTrack({ source_type: 'local' }),
                selectedTracks: [makeTrack({ id: 1 }), makeTrack({ id: 2 })],
                getTracks: async () => [],
                surface: 'library',
            }).map((i) => (i.type === 'separator' ? '' : i.label)),
        ).toEqual(['Multi Action']);

        // Album target -> local-only matches
        expect(
            manager.getMenuItems('album', {
                album: makeAlbum(),
                getTracks: async () => [],
                surface: 'discover',
            }).map((i) => (i.type === 'separator' ? '' : i.label)),
        ).toEqual(['Local Only']);
    });

    it('isolates errors in when(), submenu(), and action() and passes frozen context', async () => {
        let receivedFrozen = false;
        manager.registerItem('Broken', {
            target: 'track',
            id: 'bad-when',
            label: 'Bad When',
            when: () => { throw new Error('when boom'); },
            action: () => {},
        });
        manager.registerItem('Broken', {
            target: 'track',
            id: 'bad-submenu',
            label: 'Bad Submenu',
            submenu: () => { throw new Error('submenu boom'); },
        });
        manager.registerItem('Good', {
            target: 'track',
            id: 'throws-async',
            label: 'Async Fail',
            action: async (ctx) => {
                receivedFrozen = Object.isFrozen(ctx) && Object.isFrozen(ctx.track);
                throw new Error('async failure');
            },
        });

        const items = manager.getMenuItems('track', {
            track: makeTrack(),
            getTracks: async () => [makeTrack()],
            surface: 'library',
        });

        expect(items).toHaveLength(1);
        const first = items[0];
        expect(first.type !== 'separator' && first.label).toBe('Async Fail');

        if (first.type !== 'separator' && first.action) {
            first.action();
            await new Promise((r) => setTimeout(r, 0));
        }
        expect(receivedFrozen).toBe(true);
        expect(addToastMock).toHaveBeenCalledWith('Good: async failure', 'error');
    });

    it('hides items when plugin is disabled and removes them on unload', () => {
        manager.registerItem('YTM', { target: 'playlist', id: 'radio', label: 'Playlist Radio', action: () => {} });
        manager.registerItem('YTM', { target: 'liked', id: 'liked-radio', label: 'Liked Radio', action: () => {} });

        const ctx = { getTracks: async () => [], surface: 'library' as const };
        expect(manager.getMenuItems('playlist', ctx)).toHaveLength(1);
        expect(manager.getMenuItems('liked', ctx)).toHaveLength(1);

        manager.setPluginEnabled('YTM', false);
        expect(manager.getMenuItems('playlist', ctx)).toHaveLength(0);

        manager.setPluginEnabled('YTM', true);
        expect(manager.getMenuItems('playlist', ctx)).toHaveLength(1);

        manager.removePluginItems('YTM');
        expect(manager.getMenuItems('playlist', ctx)).toHaveLength(0);
        expect(manager.getRegisteredPlugins()).toEqual([]);
    });

    it('mergePluginContextMenuItems inserts before trailing danger group without double separators', () => {
        pluginContextMenuManager.registerItem('YTM', {
            target: 'track',
            id: 'radio',
            label: 'Play Song Radio',
            icon: 'radio',
            action: () => {},
        });

        const baseWithDelete: ContextMenuItem[] = [
            { label: 'Play', action: () => {} },
            { label: 'Add to Queue', action: () => {} },
            { type: 'separator' },
            { label: 'Delete', danger: true, action: () => {} },
        ];

        const merged = mergePluginContextMenuItems(baseWithDelete, 'track', {
            track: makeTrack(),
            getTracks: async () => [],
            surface: 'library',
        });

        expect(merged.map((i) => (i.type === 'separator' ? '---' : i.label))).toEqual([
            'Play',
            'Add to Queue',
            '---',
            'Play Song Radio',
            '---',
            'Delete',
        ]);

        const baseNoDanger: ContextMenuItem[] = [
            { label: 'Play', action: () => {} },
        ];
        const mergedEnd = mergePluginContextMenuItems(baseNoDanger, 'track', {
            track: makeTrack(),
            getTracks: async () => [],
            surface: 'home',
        });
        expect(mergedEnd.map((i) => (i.type === 'separator' ? '---' : i.label))).toEqual([
            'Play',
            '---',
            'Play Song Radio',
        ]);
    });
});
