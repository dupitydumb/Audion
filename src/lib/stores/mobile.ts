import { writable, derived, get } from 'svelte/store';
import { fly, scale } from 'svelte/transition';
import { isMiniPlayer } from '$lib/stores/ui';
import { isAndroid, isIOS } from '$lib/api/tauri';

/**
 * Responsive screen-size & mobile detection engine.
 * Combines live viewport dimensions (innerWidth/innerHeight + visualViewport),
 * orientation, pointer capability, and OS platform detection (Tauri plugin-os / UA).
 * Users can override layout mode via Settings > Appearance (persisted across restarts).
 */

const MOBILE_BREAKPOINT = 768;
const COMPACT_PHONE_BREAKPOINT = 400;
const PHONE_BREAKPOINT = 680;
const TABLET_BREAKPOINT = 1024;
const LAYOUT_OVERRIDE_STORAGE_KEY = 'audion:layout-override';

export type LayoutOverride = 'auto' | 'mobile' | 'desktop' | 'hybrid';
export type ScreenTier = 'compact-phone' | 'phone' | 'tablet' | 'desktop' | 'tv';

export interface ViewportMetrics {
    width: number;
    height: number;
    dpr: number;
}

export function appleSpring(t: number): number {
    if (t <= 0) return 0;
    if (t >= 1) return 1;
    return 1 - Math.exp(-8.5 * t) * Math.cos(7.5 * t);
}

export function modalSheetTransition(node: Element) {
    if (typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) {
        return { duration: 0 };
    }
    if (get(isMobile)) {
        return fly(node, { y: 320, duration: 320, opacity: 1, easing: appleSpring });
    }
    return scale(node, { duration: 220, start: 0.95, easing: appleSpring });
}

// Core state: is the viewport narrow (mobile-sized)?
export const isMobileViewport = writable(
    typeof window !== 'undefined' && window.innerWidth > 0 && window.innerWidth < MOBILE_BREAKPOINT
);

function readViewportMetrics(): ViewportMetrics {
    if (typeof window === 'undefined') {
        return { width: 0, height: 0, dpr: 1 };
    }
    const vv = window.visualViewport;
    const width = Math.round(vv?.width && vv.width > 0 ? vv.width : window.innerWidth);
    const height = Math.round(vv?.height && vv.height > 0 ? vv.height : window.innerHeight);
    const dpr = typeof window.devicePixelRatio === 'number' && window.devicePixelRatio > 0
        ? window.devicePixelRatio
        : 1;
    return { width, height, dpr };
}

export const viewportSize = writable<ViewportMetrics>(readViewportMetrics());

export const hasCoarsePointer = writable<boolean>(
    typeof window !== 'undefined' && typeof window.matchMedia === 'function'
        ? window.matchMedia('(pointer: coarse)').matches
        : false
);

export const isLandscape = derived(
    viewportSize,
    ({ width, height }) => width > height && width > 0
);

// Is the sidebar drawer open on mobile?
export const isMobileSidebarOpen = writable(false);

export function detectIsMobileSync(): boolean {
    if (typeof navigator === 'undefined') return false;
    const ua = navigator.userAgent.toLowerCase();
    return /android|iphone|ipad|ipod|mobile/i.test(ua);
}

// Platform detection (initialized synchronously via UA, refined via Tauri plugin-os)
export const isMobilePlatform = writable(detectIsMobileSync());
export const isAndroidPlatform = writable(isAndroid());
export const isIOSPlatform = writable(isIOS());

const REDUCED_EFFECTS_STORAGE_KEY = 'audion:reduced-effects';

function detectLowPowerVisualsDefault(): boolean {
    if (typeof window === 'undefined') return false;
    try {
        const stored = localStorage.getItem(REDUCED_EFFECTS_STORAGE_KEY);
        if (stored === '1' || stored === 'true') return true;
        if (stored === '0' || stored === 'false') return false;
    } catch {
        // ignore storage errors
    }
    if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) {
        return true;
    }
    // Only default to reduced effects on low-core mobile devices (<= 4 logical cores)
    if (typeof navigator !== 'undefined' && typeof navigator.hardwareConcurrency === 'number') {
        return detectIsMobileSync() && navigator.hardwareConcurrency <= 4;
    }
    return false;
}

export const lowPowerVisuals = writable<boolean>(detectLowPowerVisualsDefault());

export function setLowPowerVisuals(enabled: boolean): void {
    lowPowerVisuals.set(enabled);
    if (typeof window !== 'undefined') {
        try {
            localStorage.setItem(REDUCED_EFFECTS_STORAGE_KEY, enabled ? '1' : '0');
        } catch {
            // ignore storage errors
        }
    }
}

function loadLayoutOverride(): LayoutOverride {
    if (typeof window === 'undefined') return 'auto';
    try {
        const raw = localStorage.getItem(LAYOUT_OVERRIDE_STORAGE_KEY);
        if (raw === 'auto' || raw === 'mobile' || raw === 'desktop' || raw === 'hybrid') {
            return raw;
        }
    } catch {
        // ignore read failures
    }
    return 'auto';
}

function createLayoutOverrideStore() {
    const store = writable<LayoutOverride>(loadLayoutOverride());
    const { subscribe, set } = store;

    function setAndPersist(value: LayoutOverride) {
        set(value);
        if (typeof window !== 'undefined') {
            try {
                if (value === 'auto') {
                    localStorage.removeItem(LAYOUT_OVERRIDE_STORAGE_KEY);
                } else {
                    localStorage.setItem(LAYOUT_OVERRIDE_STORAGE_KEY, value);
                }
            } catch {
                // ignore write failures
            }
        }
    }

    return {
        subscribe,
        set: setAndPersist,
        reset: () => setAndPersist('auto'),
    };
}

// user-configurable override: 'auto' (OS-detected), 'mobile', 'desktop', or
// 'hybrid' (mobile page layout + the desktop title bar)
// Settings > Appearance > Layout
export const layoutOverride = createLayoutOverrideStore();

// combined: layout is decided by override when set; in 'auto' mode it responds to
// live viewport width (< 768px switches to mobile layout even on desktop/split-screen)
// while keeping mobile OS tablets in mobile/wide-mobile mode unless overridden to desktop.
// Exception: never switch to mobile layout while PIP mini player is active
// (Tauri resizes the window to ~360px for PIP, which is unrelated to layout mode).
export const isMobile = derived(
    [layoutOverride, isMobilePlatform, viewportSize, isMiniPlayer],
    ([$override, $platform, { width }, $pip]) => {
        if ($pip) return false;
        if ($override === 'mobile' || $override === 'hybrid') return true;
        if ($override === 'desktop') return false;
        if (width > 0 && width < MOBILE_BREAKPOINT) return true;
        return $platform;
    }
);

// title-bar-only decision: whether TitleBar.svelte should render its desktop chrome
// instead of the mobile bar (hamburger + collapsible search)
// desktop and hybrid both want the desktop bar; mobile wants the mobile bar
// auto follows real platform detection so desktop OS window controls stay accessible even when resized narrow
// pip forces the desktop bar too
export const useDesktopTitleBar = derived(
    [layoutOverride, isMobilePlatform, isMiniPlayer],
    ([$override, $platform, $pip]) => {
        if ($pip) return true;
        if ($override === 'desktop' || $override === 'hybrid') return true;
        if ($override === 'mobile') return false;
        return !$platform;
    }
);

export const isCompactLandscape = derived(
    [isMobile, isLandscape, viewportSize],
    ([$mobile, $landscape, { height }]) => $mobile && $landscape && height > 0 && height <= 540
);

export const isWideMobile = derived(
    [isMobile, isLandscape, viewportSize],
    ([$mobile, $landscape, { width, height }]) => $mobile && $landscape && width >= MOBILE_BREAKPOINT && height > 540
);

export function detectIsTVSync(): boolean {
    if (typeof navigator === 'undefined') return false;
    const ua = navigator.userAgent.toLowerCase();
    return /tv|leanback|aft|bravia|shield|mibox|chromecast|android tv/i.test(ua);
}

export const isTVPlatform = writable(detectIsTVSync());

export const isTV = derived(
    [isTVPlatform, isMobile, isLandscape, viewportSize, hasCoarsePointer],
    ([$tvPlatform, $mobile, $landscape, { width, height }, $coarse]) => {
        if ($tvPlatform) return true;
        if (!$mobile || !$landscape || width < 960 || height <= 540) return false;
        if (!$coarse && typeof window !== 'undefined' && window.matchMedia?.('(pointer: fine)').matches) {
            return false;
        }
        return true;
    }
);

export function classifyScreenTier(
    width: number,
    height: number,
    isTvResolved: boolean
): ScreenTier {
    if (isTvResolved) return 'tv';
    if (width <= 0) return 'desktop';
    if (width < COMPACT_PHONE_BREAKPOINT) return 'compact-phone';
    if (width < PHONE_BREAKPOINT) return 'phone';
    if (width < TABLET_BREAKPOINT) return 'tablet';
    return 'desktop';
}

export const screenTier = derived(
    [viewportSize, isTV],
    ([{ width, height }, $tv]) => classifyScreenTier(width, height, $tv)
);

export const isCompactPhone = derived(screenTier, ($tier) => $tier === 'compact-phone');
export const isTablet = derived(screenTier, ($tier) => $tier === 'tablet');

// auto-close the mobile sidebar drawer whenever layout leaves mobile mode
// (platform change, override change, or PIP engaging)
isMobile.subscribe(($mobile) => {
    if (!$mobile) {
        isMobileSidebarOpen.set(false);
    }
});

// reflect the resolved layout on <html> as a class, so CSS (including
// @media blocks in component styles) can key off the same override-aware,
// OS-based decision instead of independently re-deriving "mobile" from
// window size
let nativeOsDetected = false;

function applyPlatformDomClasses(android: boolean, ios: boolean) {
    if (typeof document !== 'undefined') {
        document.documentElement.classList.toggle('platform-android', android);
        document.documentElement.classList.toggle('platform-ios', ios);
    }
}

export function syncPlatformClasses(): { android: boolean; ios: boolean } {
    const android = nativeOsDetected ? get(isAndroidPlatform) : isAndroid();
    const ios = !android && (nativeOsDetected ? get(isIOSPlatform) : isIOS());
    isAndroidPlatform.set(android);
    isIOSPlatform.set(ios);
    applyPlatformDomClasses(android, ios);
    return { android, ios };
}

export function syncAndroidPlatformClass(): boolean {
    return syncPlatformClasses().android;
}

if (typeof document !== 'undefined') {
    syncPlatformClasses();
    lowPowerVisuals.subscribe(($lowPower) => {
        document.documentElement.classList.toggle('reduced-effects', $lowPower);
    });
    isMobile.subscribe(($mobile) => {
        const root = document.documentElement;
        root.classList.toggle('layout-mobile', $mobile);
        root.classList.toggle('layout-desktop', !$mobile);
    });
    isLandscape.subscribe(($landscape) => {
        document.documentElement.classList.toggle('layout-landscape', $landscape);
    });
    isCompactLandscape.subscribe(($compact) => {
        document.documentElement.classList.toggle('layout-compact-landscape', $compact);
    });
    isWideMobile.subscribe(($wide) => {
        document.documentElement.classList.toggle('layout-wide-mobile', $wide);
    });
    isTV.subscribe(($tv) => {
        document.documentElement.classList.toggle('layout-tv', $tv);
    });
    screenTier.subscribe(($tier) => {
        const root = document.documentElement;
        if (typeof root.setAttribute === 'function') {
            root.setAttribute('data-screen-tier', $tier);
        }
        root.classList.toggle('tier-compact-phone', $tier === 'compact-phone');
        root.classList.toggle('tier-phone', $tier === 'phone');
        root.classList.toggle('tier-tablet', $tier === 'tablet');
        root.classList.toggle('tier-desktop', $tier === 'desktop');
        root.classList.toggle('tier-tv', $tier === 'tv');
    });
}

export const DESKTOP_MIN_WIDTH = 800;
export const DESKTOP_MIN_HEIGHT = 500;
export const MOBILE_MIN_WIDTH = 360;
export const MOBILE_MIN_HEIGHT = 480;

export async function applyWindowSizeLimits(override: LayoutOverride) {
    if (typeof window === 'undefined') return;
    try {
        const { isTauri } = await import('$lib/api/tauri');
        if (!isTauri()) return;
        const { isMiniPlayer } = await import('$lib/stores/ui');
        if (get(isMiniPlayer)) return; // Never override PIP window limits

        const { getCurrentWindow, LogicalSize } = await import('@tauri-apps/api/window');
        const appWindow = getCurrentWindow();

        // Only lock desktop minimum width when the user explicitly forces 'desktop' mode;
        // in 'auto' mode allow shrinking narrow so responsive mobile/tablet layout activates smoothly.
        const forceDesktopBounds = override === 'desktop';

        if (forceDesktopBounds) {
            await appWindow.setMinSize(new LogicalSize(DESKTOP_MIN_WIDTH, DESKTOP_MIN_HEIGHT));

            const size = await appWindow.innerSize();
            const factor = await appWindow.scaleFactor();
            const currentW = size.width / factor;
            const currentH = size.height / factor;

            if (currentW < DESKTOP_MIN_WIDTH || currentH < DESKTOP_MIN_HEIGHT) {
                await appWindow.setSize(new LogicalSize(
                    Math.max(currentW, DESKTOP_MIN_WIDTH),
                    Math.max(currentH, DESKTOP_MIN_HEIGHT)
                ));
            }
        } else {
            await appWindow.setMinSize(new LogicalSize(MOBILE_MIN_WIDTH, MOBILE_MIN_HEIGHT));
        }
    } catch {
        // Ignored outside Tauri / unsupported platforms
    }
}

// enforce desktop min-size when desktop override is active
layoutOverride.subscribe((val) => {
    void applyWindowSizeLimits(val);
});

let mediaQuery: MediaQueryList | null = null;
let pointerMediaQuery: MediaQueryList | null = null;
let viewportDetectionBound = false;

export function initMobileDetection() {
    // 1. Live viewport, visualViewport, orientation, and pointer listeners
    if (typeof window !== 'undefined' && !viewportDetectionBound) {
        viewportDetectionBound = true;
        let rafId: number | null = null;

        const flushViewport = () => {
            rafId = null;
            const metrics = readViewportMetrics();
            viewportSize.set(metrics);
            isMobileViewport.set(metrics.width > 0 && metrics.width < MOBILE_BREAKPOINT);
        };

        const scheduleViewportUpdate = () => {
            if (typeof requestAnimationFrame === 'function') {
                if (rafId !== null) return;
                rafId = requestAnimationFrame(flushViewport);
            } else {
                flushViewport();
            }
        };

        flushViewport();
        window.addEventListener('resize', scheduleViewportUpdate, { passive: true });
        window.addEventListener('orientationchange', scheduleViewportUpdate, { passive: true });
        window.visualViewport?.addEventListener('resize', scheduleViewportUpdate, { passive: true });

        if (typeof window.matchMedia === 'function') {
            mediaQuery = window.matchMedia(`(max-width: ${MOBILE_BREAKPOINT - 1}px)`);
            isMobileViewport.set(mediaQuery.matches);
            mediaQuery.addEventListener('change', (e: MediaQueryListEvent) => {
                isMobileViewport.set(e.matches);
                scheduleViewportUpdate();
            });

            pointerMediaQuery = window.matchMedia('(pointer: coarse)');
            hasCoarsePointer.set(pointerMediaQuery.matches);
            pointerMediaQuery.addEventListener('change', (e: MediaQueryListEvent) => {
                hasCoarsePointer.set(e.matches);
            });
        }
    }

    // 2. Tauri platform detection
    detectMobilePlatform();

    // 3. Enforce window size limits for layout override
    void applyWindowSizeLimits(get(layoutOverride));
}

async function detectMobilePlatform() {
    let isMob = detectIsMobileSync();
    let android = isAndroid();
    let ios = !android && isIOS();
    try {
        // Check if we're on Android/iOS via Tauri
        const { type } = await import('@tauri-apps/plugin-os');
        const osType = type();
        if (osType === 'android') {
            isMob = true;
            android = true;
            ios = false;
            nativeOsDetected = true;
        } else if (osType === 'ios') {
            isMob = true;
            android = false;
            ios = true;
            nativeOsDetected = true;
        } else {
            isMob = false;
            android = false;
            ios = false;
            nativeOsDetected = true;
        }
    } catch {
        // plugin-os not available, fall back to user agent
    }

    isAndroidPlatform.set(android);
    isIOSPlatform.set(ios);
    isMobilePlatform.set(isMob);
    applyPlatformDomClasses(android, ios);
    void applyWindowSizeLimits(get(layoutOverride));
}

export function toggleMobileSidebar() {
    isMobileSidebarOpen.update(v => !v);
}

export function closeMobileSidebar() {
    isMobileSidebarOpen.set(false);
}

export function openMobileSidebar() {
    isMobileSidebarOpen.set(true);
}

// Mobile search state (for top-bar / unified search)
export const mobileSearchOpen = writable(false);

export type BackHandler = () => boolean;
const backHandlers: BackHandler[] = [];

/**
 * Register a hardware-back handler on a LIFO stack.
 * Most recently registered handlers execute first; returning `true` consumes the back event.
 * Returns an unregister function.
 */
export function registerBackHandler(handler: BackHandler): () => void {
    backHandlers.push(handler);
    return () => {
        const idx = backHandlers.lastIndexOf(handler);
        if (idx !== -1) {
            backHandlers.splice(idx, 1);
        }
    };
}

/**
 * Run registered back handlers in LIFO order.
 * Returns `true` if any handler consumed the back press.
 */
export function dispatchBackHandlers(): boolean {
    const snapshot = [...backHandlers];
    for (let i = snapshot.length - 1; i >= 0; i--) {
        const handler = snapshot[i];
        if (!backHandlers.includes(handler)) continue;
        try {
            if (handler()) {
                return true;
            }
        } catch (err) {
            console.error('[Mobile] Back handler threw:', err);
        }
    }
    return false;
}
