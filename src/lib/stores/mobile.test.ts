import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { get } from 'svelte/store';

const mockIsAndroid = vi.fn(() => false);
const mockIsIOS = vi.fn(() => false);

vi.mock('$lib/api/tauri', () => ({
    isAndroid: () => mockIsAndroid(),
    isIOS: () => mockIsIOS(),
}));

const mockIsMiniPlayer = vi.hoisted(() => ({ current: null as any }));

vi.mock('$lib/stores/ui', async () => {
    const { writable } = await import('svelte/store');
    const store = writable(false);
    mockIsMiniPlayer.current = store;
    return {
        isMiniPlayer: store,
    };
});

describe('mobile store platform classes and responsive screen tiers', () => {
    let classes = new Set<string>();
    let attrs: Record<string, string> = {};

    beforeEach(() => {
        classes = new Set<string>();
        attrs = {};
        mockIsAndroid.mockReturnValue(false);
        mockIsIOS.mockReturnValue(false);
        mockIsMiniPlayer.current?.set(false);
        vi.stubGlobal('document', {
            documentElement: {
                setAttribute: (k: string, v: string) => {
                    attrs[k] = v;
                },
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
            innerWidth: 1440,
            innerHeight: 900,
            devicePixelRatio: 1,
            addEventListener: vi.fn(),
            matchMedia: vi.fn(() => ({
                matches: false,
                addEventListener: vi.fn(),
            })),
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
        expect(classes.has('platform-ios')).toBe(false);

        mockIsAndroid.mockReturnValue(false);
        expect(syncAndroidPlatformClass()).toBe(false);
        expect(classes.has('platform-android')).toBe(false);
    });

    it('toggles platform-ios on <html> based on isIOS()', async () => {
        mockIsIOS.mockReturnValue(true);
        const { syncPlatformClasses } = await import('./mobile');

        syncPlatformClasses();
        expect(classes.has('platform-ios')).toBe(true);
        expect(classes.has('platform-android')).toBe(false);

        mockIsIOS.mockReturnValue(false);
        syncPlatformClasses();
        expect(classes.has('platform-ios')).toBe(false);
    });

    it('classifies screen tiers accurately across phone, tablet, desktop, and TV', async () => {
        const { classifyScreenTier, viewportSize, screenTier, isCompactPhone, isTablet } = await import('./mobile');

        expect(classifyScreenTier(375, 667, false)).toBe('compact-phone');
        expect(classifyScreenTier(430, 932, false)).toBe('phone');
        expect(classifyScreenTier(820, 1180, false)).toBe('tablet');
        expect(classifyScreenTier(1440, 900, false)).toBe('desktop');
        expect(classifyScreenTier(1920, 1080, true)).toBe('tv');

        viewportSize.set({ width: 375, height: 667, dpr: 2 });
        expect(get(screenTier)).toBe('compact-phone');
        expect(get(isCompactPhone)).toBe(true);
        expect(attrs['data-screen-tier']).toBe('compact-phone');
        expect(classes.has('tier-compact-phone')).toBe(true);

        viewportSize.set({ width: 820, height: 1180, dpr: 2 });
        expect(get(screenTier)).toBe('tablet');
        expect(get(isTablet)).toBe(true);
        expect(classes.has('tier-tablet')).toBe(true);
    });

    it('switches to mobile layout on narrow desktop windows in auto mode while respecting overrides and PiP', async () => {
        const { viewportSize, isMobile, isMobilePlatform, layoutOverride } = await import('./mobile');

        isMobilePlatform.set(false);
        layoutOverride.set('auto');

        viewportSize.set({ width: 1280, height: 800, dpr: 1 });
        expect(get(isMobile)).toBe(false);

        viewportSize.set({ width: 620, height: 800, dpr: 1 });
        expect(get(isMobile)).toBe(true);

        // PiP must never trigger mobile layout even at 360px
        mockIsMiniPlayer.current.set(true);
        expect(get(isMobile)).toBe(false);
        mockIsMiniPlayer.current.set(false);

        // Explicit desktop override locks desktop even when narrow
        layoutOverride.set('desktop');
        expect(get(isMobile)).toBe(false);

        // Explicit mobile override locks mobile even when wide
        viewportSize.set({ width: 1440, height: 900, dpr: 1 });
        layoutOverride.set('mobile');
        expect(get(isMobile)).toBe(true);
    });
});
