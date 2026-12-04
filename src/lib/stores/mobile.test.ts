import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

const mockIsAndroid = vi.fn(() => false);

vi.mock('$lib/api/tauri', () => ({
    isAndroid: () => mockIsAndroid(),
}));

vi.mock('$lib/stores/ui', async () => {
    const { writable } = await import('svelte/store');
    return {
        isMiniPlayer: writable(false),
    };
});

describe('mobile store Android platform class', () => {
    let classes = new Set<string>();

    beforeEach(() => {
        classes = new Set<string>();
        vi.stubGlobal('document', {
            documentElement: {
                classList: {
                    toggle: (cls: string, force?: boolean) => {
                        if (force === undefined) {
                            if (classes.has(cls)) {
                                classes.delete(cls);
                                return false;
                            }
                            classes.add(cls);
                            return true;
                        }
                        if (force) classes.add(cls);
                        else classes.delete(cls);
                        return force;
                    },
                },
            },
        });
        vi.stubGlobal('window', {
            innerWidth: 412,
            innerHeight: 915,
            addEventListener: vi.fn(),
        });
    });

    afterEach(() => {
        vi.unstubAllGlobals();
        vi.resetModules();
    });

    it('toggles platform-android on <html> based on isAndroid()', async () => {
        mockIsAndroid.mockReturnValue(true);
        const { syncAndroidPlatformClass } = await import('./mobile');

        expect(syncAndroidPlatformClass()).toBe(true);
        expect(classes.has('platform-android')).toBe(true);

        mockIsAndroid.mockReturnValue(false);
        expect(syncAndroidPlatformClass()).toBe(false);
        expect(classes.has('platform-android')).toBe(false);
    });
});
