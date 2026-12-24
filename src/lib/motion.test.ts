import { describe, it, expect, beforeEach, vi } from 'vitest';

vi.mock('$lib/stores/palette', async () => {
    const { writable } = await import('svelte/store');
    return { albumPalette: writable(null) };
});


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

function stubBrowserEnv(osReducedMotion = false) {
    const ls = makeLocalStorage();
    const attrs = new Map<string, string>();
    const styles = new Map<string, string>();

    const documentElement = {
        setAttribute: (k: string, v: string) => attrs.set(k, v),
        getAttribute: (k: string) => attrs.get(k) ?? null,
        classList: {
            add: vi.fn(),
            remove: vi.fn(),
            toggle: vi.fn(),
        },
        style: {
            setProperty: (k: string, v: string) => styles.set(k, v),
            getPropertyValue: (k: string) => styles.get(k) ?? '',
            removeProperty: (k: string) => styles.delete(k),
        },
    };

    vi.stubGlobal('localStorage', ls);
    vi.stubGlobal('window', {
        localStorage: ls,
        innerWidth: 390,
        innerHeight: 844,
        matchMedia: vi.fn((query: string) => ({
            matches: query.includes('prefers-reduced-motion') ? osReducedMotion : false,
            media: query,
            addEventListener: vi.fn(),
            removeEventListener: vi.fn(),
            addListener: vi.fn(),
            removeListener: vi.fn(),
        })),
        getComputedStyle: vi.fn(() => ({ transform: 'none' })),
    });
    vi.stubGlobal('document', {
        documentElement,
        head: { appendChild: vi.fn() },
        getElementById: vi.fn(() => null),
        createElement: vi.fn(() => ({ style: {}, setAttribute: vi.fn() })),
    });

    return { attrs, styles };
}

const dummyNode = {} as Element;

describe('Apple Music Motion Engine & Settings Integration', () => {
    beforeEach(() => {
        vi.resetModules();
        vi.restoreAllMocks();
        stubBrowserEnv(false);
    });

    it('evaluates appleSheetEase curve smoothly with fast iOS acceleration and exact endpoints', async () => {
        const { appleSheetEase } = await import('./motion');

        expect(appleSheetEase(0)).toBe(0);
        expect(appleSheetEase(1)).toBe(1);
        expect(appleSheetEase(-0.2)).toBe(0);
        expect(appleSheetEase(1.5)).toBe(1);

        // cubic-bezier(0.32, 0.72, 0, 1) rises rapidly early and settles monotonically
        const q1 = appleSheetEase(0.25);
        const q2 = appleSheetEase(0.5);
        const q3 = appleSheetEase(0.75);
        expect(q1).toBeGreaterThan(0.5);
        expect(q2).toBeGreaterThan(q1);
        expect(q3).toBeGreaterThan(q2);
        expect(q3).toBeLessThan(1);
    });

    it('honors Settings -> Reduced motion toggle and OS prefers-reduced-motion across all transitions', async () => {
        const { theme } = await import('$lib/stores/theme');
        const motion = await import('./motion');

        expect(motion.isReducedMotion()).toBe(false);
        expect(motion.scaleDuration(360)).toBe(360);

        // Enable in-app Reduced Motion via Settings store
        theme.setAnimation({ reducedMotion: true });
        expect(motion.isReducedMotion()).toBe(true);
        expect(motion.scaleDuration(360)).toBe(0);
        expect(motion.getPageTransitionMode()).toBe('none');

        expect(motion.applePageIn(dummyNode, { isMobile: true, direction: 'forward', kind: 'push' }).duration).toBe(0);
        expect(motion.applePageOut(dummyNode, { isMobile: true, direction: 'forward', kind: 'push' }).duration).toBe(0);
        expect(motion.sheetInTransition(dummyNode).duration).toBe(0);
        expect(motion.sheetOutTransition(dummyNode).duration).toBe(0);
        expect(motion.fullScreenSheetIn(dummyNode).duration).toBe(0);
        expect(motion.fullScreenSheetOut(dummyNode).duration).toBe(0);
        expect(motion.modalBackdropTransition(dummyNode).duration).toBe(0);
        expect(motion.toastInTransition(dummyNode).duration).toBe(0);

        // Disable in-app toggle, test OS prefers-reduced-motion: reduce
        vi.resetModules();
        stubBrowserEnv(true);
        const motionOs = await import('./motion');
        expect(motionOs.isReducedMotion()).toBe(true);
        expect(motionOs.scaleDuration(360)).toBe(0);
    });

    it('scales all transition durations by Settings -> Transition speed (fast / normal / slow)', async () => {
        const { theme } = await import('$lib/stores/theme');
        const motion = await import('./motion');

        theme.setAnimation({ reducedMotion: false, pageTransition: 'slide', transitionSpeed: 'normal' });
        expect(motion.scaleDuration(360)).toBe(360);
        expect(motion.applePageIn(dummyNode, { isMobile: true, direction: 'forward', kind: 'push' }).duration).toBe(360);
        expect(motion.sheetInTransition(dummyNode).duration).toBe(340);
        expect(motion.fullScreenSheetIn(dummyNode).duration).toBe(380);

        theme.setAnimation({ transitionSpeed: 'fast' });
        expect(motion.scaleDuration(360)).toBe(180);
        expect(motion.applePageIn(dummyNode, { isMobile: true, direction: 'forward', kind: 'push' }).duration).toBe(180);
        expect(motion.sheetInTransition(dummyNode).duration).toBe(170);
        expect(motion.fullScreenSheetIn(dummyNode).duration).toBe(190);

        theme.setAnimation({ transitionSpeed: 'slow' });
        expect(motion.scaleDuration(360)).toBe(648);
        expect(motion.applePageIn(dummyNode, { isMobile: true, direction: 'forward', kind: 'push' }).duration).toBe(648);
        expect(motion.sheetInTransition(dummyNode).duration).toBe(612);
        expect(motion.fullScreenSheetIn(dummyNode).duration).toBe(684);
    });

    it('renders Apple Music iOS full-width push & 30% parallax pop on mobile when pageTransition is slide', async () => {
        const { theme } = await import('$lib/stores/theme');
        const { applePageIn, applePageOut } = await import('./motion');

        theme.setAnimation({ reducedMotion: false, pageTransition: 'slide', transitionSpeed: 'normal' });

        // Forward Push: incoming slides 100% -> 0% on top (z-index: 2) with left-edge shadow
        const pushIn = applePageIn(dummyNode, { isMobile: true, direction: 'forward', kind: 'push' });
        expect(pushIn.duration).toBe(360);
        expect(pushIn.css!(0, 1)).toContain('z-index: 2');
        expect(pushIn.css!(0, 1)).toContain('translate3d(100.00%, 0, 0)');
        expect(pushIn.css!(0, 1)).not.toContain('box-shadow:');
        expect(pushIn.css!(0, 1)).not.toContain('filter:');
        expect(pushIn.css!(1, 0)).toContain('translate3d(0.00%, 0, 0)');

        // Forward Push: outgoing parent recedes 0% -> -30% underneath (z-index: 1) with dimming
        const pushOut = applePageOut(dummyNode, { isMobile: true, direction: 'forward', kind: 'push' });
        expect(pushOut.duration).toBe(360);
        expect(pushOut.css!(1, 0)).toContain('z-index: 1');
        expect(pushOut.css!(1, 0)).toContain('translate3d(0.00%, 0, 0)');
        expect(pushOut.css!(1, 0)).toContain('opacity: 1.000');
        expect(pushOut.css!(0, 1)).toContain('translate3d(-30.00%, 0, 0)');
        expect(pushOut.css!(0, 1)).toContain('opacity: 0.840');

        // Back Pop: outgoing top view glides 0% -> 100% on top (z-index: 2)
        const popOut = applePageOut(dummyNode, { isMobile: true, direction: 'back', kind: 'push' });
        expect(popOut.duration).toBe(340);
        expect(popOut.css!(1, 0)).toContain('z-index: 2');
        expect(popOut.css!(1, 0)).toContain('translate3d(0.00%, 0, 0)');
        expect(popOut.css!(0, 1)).toContain('translate3d(100.00%, 0, 0)');

        // Back Pop: incoming parent returns -30% -> 0% underneath (z-index: 1), brightening back to 1.0
        const popIn = applePageIn(dummyNode, { isMobile: true, direction: 'back', kind: 'push' });
        expect(popIn.duration).toBe(340);
        expect(popIn.css!(0, 1)).toContain('z-index: 1');
        expect(popIn.css!(0, 1)).toContain('translate3d(-30.00%, 0, 0)');
        expect(popIn.css!(0, 1)).toContain('opacity: 0.840');
        expect(popIn.css!(1, 0)).toContain('translate3d(0.00%, 0, 0)');
        expect(popIn.css!(1, 0)).toContain('opacity: 1.000');
    });

    it('uses crisp cross-dissolve for mobile peer tabs and directional glide for library subtabs', async () => {
        const { theme } = await import('$lib/stores/theme');
        const { applePageIn, applePageOut } = await import('./motion');

        theme.setAnimation({ reducedMotion: false, pageTransition: 'slide', transitionSpeed: 'normal' });

        // Peer bottom tabs: cross-dissolve + micro-settle (no horizontal slide)
        const peerIn = applePageIn(dummyNode, { isMobile: true, kind: 'peer' });
        expect(peerIn.duration).toBe(200);
        expect(peerIn.css!(0, 1)).toContain('opacity: 0.000');
        expect(peerIn.css!(0, 1)).toContain('scale(0.9920)');
        expect(peerIn.css!(0, 1)).not.toContain('translate3d(');

        // Library subtabs: directional ±28% slide
        const subRight = applePageIn(dummyNode, { isMobile: true, kind: 'subtab', delta: 1 });
        const subLeft = applePageIn(dummyNode, { isMobile: true, kind: 'subtab', delta: -1 });
        expect(subRight.css!(0, 1)).toContain('translate3d(28.00%, 0, 0)');
        expect(subLeft.css!(0, 1)).toContain('translate3d(-28.00%, 0, 0)');

        const subOut = applePageOut(dummyNode, { isMobile: true, kind: 'subtab', delta: 1 });
        expect(subOut.css!(0, 1)).toContain('translate3d(-24.00%, 0, 0)');
    });

    it('respects Settings -> Page transition modes: none, fade, and scale', async () => {
        const { theme } = await import('$lib/stores/theme');
        const { applePageIn, applePageOut } = await import('./motion');

        theme.setAnimation({ reducedMotion: false, pageTransition: 'none', transitionSpeed: 'normal' });
        expect(applePageIn(dummyNode, { isMobile: true, kind: 'push' }).duration).toBe(0);
        expect(applePageOut(dummyNode, { isMobile: true, kind: 'push' }).duration).toBe(0);

        theme.setAnimation({ pageTransition: 'fade' });
        const fadeIn = applePageIn(dummyNode, { isMobile: true, kind: 'push' });
        expect(fadeIn.duration).toBe(210);
        expect(fadeIn.css!(0.5, 0.5)).toBe('opacity: 0.500;');

        theme.setAnimation({ pageTransition: 'scale' });
        const scaleIn = applePageIn(dummyNode, { isMobile: true, direction: 'forward', kind: 'push' });
        const scaleBackIn = applePageIn(dummyNode, { isMobile: true, direction: 'back', kind: 'push' });
        expect(scaleIn.duration).toBe(280);
        expect(scaleIn.css!(0, 1)).toContain('scale(0.9550)');
        expect(scaleBackIn.css!(0, 1)).toContain('scale(1.0350)');
    });

    it('applies DOM attributes and Apple sheet CSS tokens in applyAnimationVars', async () => {
        const { attrs, styles } = stubBrowserEnv(false);
        const { applyAnimationVars } = await import('$lib/stores/theme');

        applyAnimationVars({
            reducedMotion: false,
            pageTransition: 'slide',
            playerVisualization: 'bars',
            hoverScale: true,
            accentPulse: true,
            transitionSpeed: 'fast',
        });

        expect(attrs.get('data-reduced-motion')).toBe('false');
        expect(attrs.get('data-transition-speed')).toBe('fast');
        expect(attrs.get('data-page-transition')).toBe('slide');
        expect(styles.get('--transition-normal')).toBe('120ms var(--ease-apple-sheet)');
        expect(styles.get('--dur-enter')).toBe('160ms');

        applyAnimationVars({
            reducedMotion: true,
            pageTransition: 'slide',
            playerVisualization: 'bars',
            hoverScale: true,
            accentPulse: true,
            transitionSpeed: 'normal',
        });

        expect(attrs.get('data-reduced-motion')).toBe('true');
        expect(attrs.get('data-page-transition')).toBe('none');
        expect(styles.get('--transition-normal')).toBe('0ms');
        expect(styles.get('--dur-enter')).toBe('0ms');
        expect(styles.get('--hover-scale-enabled')).toBe('0');
    });
});
