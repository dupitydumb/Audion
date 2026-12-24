import { get } from "svelte/store";
import { fade, fly, scale, type TransitionConfig } from "svelte/transition";
import { backOut, cubicOut } from "svelte/easing";
import { isMobile, appleSpring } from "$lib/stores/mobile";
import type { PageTransition, TransitionSpeed } from "$lib/stores/theme";

export const MOTION_DURATION = {
  instant: 100,
  fast: 150,
  exit: 150,
  normal: 220,
  enter: 240,
  peerIn: 200,
  peerOut: 160,
  subtabIn: 240,
  subtabOut: 200,
  pushIn: 360,
  pushOut: 360,
  popIn: 340,
  popOut: 340,
  sheetEnter: 340,
  sheetExit: 240,
  fullSheetEnter: 380,
  fullSheetExit: 280,
} as const;

export const TRANSITION_SPEED_MULTIPLIER: Record<TransitionSpeed, number> = {
  slow: 1.8,
  normal: 1,
  fast: 0.5,
};

/** Exact evaluator for Apple's signature iOS sheet/navigation curve: cubic-bezier(0.32, 0.72, 0, 1). */
export function appleSheetEase(t: number): number {
  if (t <= 0) return 0;
  if (t >= 1) return 1;
  const x1 = 0.32, y1 = 0.72, x2 = 0.0, y2 = 1.0;
  const cx = 3 * x1;
  const bx = 3 * (x2 - x1) - cx;
  const ax = 1 - cx - bx;
  const cy = 3 * y1;
  const by = 3 * (y2 - y1) - cy;
  const ay = 1 - cy - by;
  let u = t;
  for (let i = 0; i < 6; i++) {
    const x = ((ax * u + bx) * u + cx) * u - t;
    if (Math.abs(x) < 1e-4) break;
    const dx = (3 * ax * u + 2 * bx) * u + cx;
    if (Math.abs(dx) < 1e-6) break;
    u = Math.max(0, Math.min(1, u - x / dx));
  }
  return ((ay * u + by) * u + cy) * u;
}

interface SyncedMotionSettings {
  reducedMotion: boolean;
  pageTransition: PageTransition;
  transitionSpeed: TransitionSpeed;
}

let syncedMotion: SyncedMotionSettings = {
  reducedMotion: false,
  pageTransition: "slide",
  transitionSpeed: "normal",
};

/**
 * Syncs Settings -> Appearance -> Motion preferences into the motion engine.
 * Called automatically by `applyAnimationVars` in theme.ts whenever settings load or change.
 */
export function syncMotionSettings(cfg: Partial<SyncedMotionSettings>): void {
  syncedMotion = {
    reducedMotion: typeof cfg.reducedMotion === "boolean" ? cfg.reducedMotion : syncedMotion.reducedMotion,
    pageTransition:
      cfg.pageTransition === "fade" ||
      cfg.pageTransition === "slide" ||
      cfg.pageTransition === "scale" ||
      cfg.pageTransition === "none"
        ? cfg.pageTransition
        : syncedMotion.pageTransition,
    transitionSpeed:
      cfg.transitionSpeed === "fast" ||
      cfg.transitionSpeed === "normal" ||
      cfg.transitionSpeed === "slow"
        ? cfg.transitionSpeed
        : syncedMotion.transitionSpeed,
  };
}

/**
 * Returns true when EITHER the in-app Settings -> Appearance -> Reduced motion toggle
 * OR the OS `prefers-reduced-motion: reduce` media query is active.
 */
export function isReducedMotion(): boolean {
  if (syncedMotion.reducedMotion) return true;
  if (typeof document !== "undefined" && document.documentElement?.getAttribute?.("data-reduced-motion") === "true") {
    return true;
  }
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/** Returns the active transition speed multiplier from Settings -> Appearance -> Transition speed. */
export function getTransitionSpeedMultiplier(): number {
  const domSpeed =
    typeof document !== "undefined"
      ? (document.documentElement?.getAttribute?.("data-transition-speed") as TransitionSpeed | null)
      : null;
  const speed = domSpeed && domSpeed in TRANSITION_SPEED_MULTIPLIER ? domSpeed : syncedMotion.transitionSpeed;
  return TRANSITION_SPEED_MULTIPLIER[speed] ?? 1;
}

/** Scales a base duration (ms) by the user's Transition speed setting, returning 0 when Reduced motion is on. */
export function scaleDuration(baseMs: number, minMs = 60): number {
  if (isReducedMotion() || baseMs <= 0) return 0;
  return Math.max(minMs, Math.round(baseMs * getTransitionSpeedMultiplier()));
}

/** Returns the active page transition mode from Settings, coerced to 'none' when Reduced motion is on. */
export function getPageTransitionMode(): PageTransition {
  if (isReducedMotion()) return "none";
  const domMode =
    typeof document !== "undefined"
      ? document.documentElement?.getAttribute?.("data-page-transition")
      : null;
  if (domMode === "fade" || domMode === "slide" || domMode === "scale" || domMode === "none") {
    return domMode;
  }
  return syncedMotion.pageTransition;
}

const NO_MOTION: TransitionConfig = { duration: 0 };

// =============================================================================
// APPLE MUSIC PAGE TRANSITIONS (Mobile + Desktop, Settings-Aware)
// =============================================================================

export type PageTransitionKind = "push" | "peer" | "subtab";

export interface ApplePageTransitionParams {
  isMobile?: boolean;
  direction?: "forward" | "back";
  kind?: PageTransitionKind;
  delta?: number;
  mode?: PageTransition;
}

function resolvePageParams(params?: ApplePageTransitionParams) {
  const mobile = params?.isMobile ?? get(isMobile);
  const direction = params?.direction ?? "forward";
  const kind: PageTransitionKind = params?.kind ?? "push";
  const delta = (params?.delta ?? 1) >= 0 ? 1 : -1;
  const mode: PageTransition = isReducedMotion()
    ? "none"
    : (params?.mode ?? getPageTransitionMode());
  return { mobile, direction, kind, delta, mode };
}

/**
 * Apple Music-inspired incoming page transition.
 * Honors Settings -> Appearance -> Page transition (slide / fade / scale / none),
 * Transition speed (fast / normal / slow), and Reduced motion.
 */
export function applePageIn(
  _node: Element,
  params?: ApplePageTransitionParams
): TransitionConfig {
  const { mobile, direction, kind, delta, mode } = resolvePageParams(params);
  if (mode === "none") return NO_MOTION;

  if (mode === "fade") {
    return {
      duration: scaleDuration(mobile ? 210 : 200),
      easing: appleSheetEase,
      css: (t) => `opacity: ${t.toFixed(3)};`,
    };
  }

  if (mode === "scale") {
    const back = direction === "back";
    return {
      duration: scaleDuration(mobile ? 280 : 230),
      easing: appleSheetEase,
      css: (t) => {
        const s = back ? 1.035 - 0.035 * t : 0.955 + 0.045 * t;
        return `opacity: ${t.toFixed(3)}; transform: scale(${s.toFixed(4)}) translateZ(0);`;
      },
    };
  }

  // mode === 'slide'
  if (!mobile) {
    const back = direction === "back";
    return {
      duration: scaleDuration(220),
      easing: appleSheetEase,
      css: (t) => {
        const y = back ? 0 : 10 * (1 - t);
        const s = back ? 1 + 0.012 * (1 - t) : 0.988 + 0.012 * t;
        return `opacity: ${t.toFixed(3)}; transform: translate3d(0, ${y.toFixed(1)}px, 0) scale(${s.toFixed(4)});`;
      },
    };
  }

  // Mobile Peer Tab Switch (Apple Music bottom tab bar): crisp cross-dissolve + micro-settle
  if (kind === "peer") {
    return {
      duration: scaleDuration(MOTION_DURATION.peerIn),
      easing: appleSheetEase,
      css: (t) => {
        const s = 0.992 + 0.008 * t;
        return `opacity: ${t.toFixed(3)}; transform: scale(${s.toFixed(4)}) translateZ(0);`;
      },
    };
  }

  // Mobile Library Sub-Tab Switch: directional horizontal glide
  if (kind === "subtab") {
    const startPct = delta > 0 ? 28 : -28;
    return {
      duration: scaleDuration(MOTION_DURATION.subtabIn),
      easing: appleSheetEase,
      css: (t) => {
        const x = (1 - t) * startPct;
        const op = 0.35 + 0.65 * t;
        return `opacity: ${op.toFixed(3)}; transform: translate3d(${x.toFixed(2)}%, 0, 0);`;
      },
    };
  }

  // Mobile Push / Pop (Apple Music UINavigationController):
  // Forward push: new view glides full-width 100% -> 0% on top (opaque) with subtle left-edge shadow
  // Back pop: parent view glides back from -30% -> 0% underneath, brightening from 0.84 -> 1.0
  const isBack = direction === "back";
  if (isBack) {
    return {
      duration: scaleDuration(MOTION_DURATION.popIn),
      easing: appleSheetEase,
      css: (t) => {
        const x = -30 * (1 - t);
        const bright = 0.84 + 0.16 * t;
        return `z-index: 1; transform: translate3d(${x.toFixed(2)}%, 0, 0); filter: brightness(${bright.toFixed(3)});`;
      },
    };
  }

  return {
    duration: scaleDuration(MOTION_DURATION.pushIn),
    easing: appleSheetEase,
    css: (t) => {
      const x = 100 * (1 - t);
      const shadowAlpha = 0.34 * (1 - t * 0.65);
      return `z-index: 2; transform: translate3d(${x.toFixed(2)}%, 0, 0); box-shadow: -14px 0 36px rgba(0, 0, 0, ${shadowAlpha.toFixed(3)});`;
    },
  };
}

/**
 * Apple Music-inspired outgoing page transition.
 * Pairs seamlessly with `applePageIn` using iOS parallax and z-index layering.
 */
export function applePageOut(
  _node: Element,
  params?: ApplePageTransitionParams
): TransitionConfig {
  const { mobile, direction, kind, delta, mode } = resolvePageParams(params);
  if (mode === "none") return NO_MOTION;

  if (mode === "fade") {
    return {
      duration: scaleDuration(mobile ? 170 : 150),
      easing: appleSheetEase,
      css: (t) => `opacity: ${t.toFixed(3)};`,
    };
  }

  if (mode === "scale") {
    const back = direction === "back";
    return {
      duration: scaleDuration(mobile ? 220 : 160),
      easing: appleSheetEase,
      css: (t) => {
        const progress = 1 - t;
        const s = back ? 1 - 0.045 * progress : 1 + 0.03 * progress;
        return `opacity: ${t.toFixed(3)}; transform: scale(${s.toFixed(4)}) translateZ(0);`;
      },
    };
  }

  // mode === 'slide'
  if (!mobile) {
    const back = direction === "back";
    return {
      duration: scaleDuration(140),
      easing: appleSheetEase,
      css: (t) => {
        const progress = 1 - t;
        const y = back ? 8 * progress : 0;
        const s = back ? 1 - 0.015 * progress : 1 - 0.01 * progress;
        return `opacity: ${t.toFixed(3)}; transform: translate3d(0, ${y.toFixed(1)}px, 0) scale(${s.toFixed(4)});`;
      },
    };
  }

  // Mobile Peer Tab Switch
  if (kind === "peer") {
    return {
      duration: scaleDuration(MOTION_DURATION.peerOut),
      easing: appleSheetEase,
      css: (t) => `opacity: ${t.toFixed(3)};`,
    };
  }

  // Mobile Library Sub-Tab Switch
  if (kind === "subtab") {
    const endPct = delta > 0 ? -24 : 24;
    return {
      duration: scaleDuration(MOTION_DURATION.subtabOut),
      easing: appleSheetEase,
      css: (t) => {
        const x = (1 - t) * endPct;
        return `opacity: ${t.toFixed(3)}; transform: translate3d(${x.toFixed(2)}%, 0, 0);`;
      },
    };
  }

  // Mobile Push / Pop:
  // Forward push: outgoing parent recedes 0% -> -30% underneath with dimming 1.0 -> 0.84
  // Back pop: outgoing top view glides off 0% -> 100% on top with left-edge shadow
  const isBack = direction === "back";
  if (isBack) {
    return {
      duration: scaleDuration(MOTION_DURATION.popOut),
      easing: appleSheetEase,
      css: (t) => {
        const x = 100 * (1 - t);
        const shadowAlpha = 0.34 * t;
        return `z-index: 2; transform: translate3d(${x.toFixed(2)}%, 0, 0); box-shadow: -14px 0 36px rgba(0, 0, 0, ${shadowAlpha.toFixed(3)});`;
      },
    };
  }

  return {
    duration: scaleDuration(MOTION_DURATION.pushOut),
    easing: appleSheetEase,
    css: (t) => {
      const x = -30 * (1 - t);
      const bright = 0.84 + 0.16 * t;
      return `z-index: 1; transform: translate3d(${x.toFixed(2)}%, 0, 0); filter: brightness(${bright.toFixed(3)});`;
    },
  };
}

// =============================================================================
// SHEETS, MODALS, POPOVERS & MICRO-INTERACTIONS (Settings-Aware)
// =============================================================================

/** Backdrop fade shared by all modals, dialogs, and sheets. */
export function modalBackdropTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fade(node, { duration: scaleDuration(MOTION_DURATION.fast), easing: cubicOut });
}

/** Centered dialog/modal scale entrance & exit (desktop & mobile dialogs). */
export function modalBoxTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return scale(node, {
    start: 0.95,
    opacity: 0,
    duration: scaleDuration(MOTION_DURATION.normal),
    easing: appleSpring,
  });
}

/** Responsive modal: bottom sheet on mobile, centered spring scale on desktop. */
export function responsiveModalTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  if (get(isMobile)) {
    return fly(node, {
      y: 320,
      duration: scaleDuration(MOTION_DURATION.sheetEnter),
      opacity: 1,
      easing: appleSpring,
    });
  }
  return modalBoxTransition(node);
}

/** Asymmetric responsive modal enter/exit: spring sheet up + fast sheet down on mobile, scale on desktop. */
export function responsiveModalInTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return get(isMobile) ? sheetInTransition(node) : modalBoxTransition(node);
}

export function responsiveModalOutTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return get(isMobile) ? sheetOutTransition(node) : modalBoxTransition(node);
}

function getCurrentTranslateY(node: Element): number {
  if (typeof window === "undefined" || !((typeof HTMLElement !== "undefined" && node instanceof HTMLElement))) return 0;
  const tf = window.getComputedStyle(node).transform;
  if (!tf || tf === "none") return 0;
  try {
    if (typeof DOMMatrixReadOnly !== "undefined") {
      return new DOMMatrixReadOnly(tf).m42;
    }
  } catch {
    // Fallback below
  }
  const match = tf.match(/matrix\(([^)]+)\)/);
  if (match) {
    const parts = match[1].split(",");
    return parseFloat(parts[5] || "0") || 0;
  }
  return 0;
}

/** Mobile bottom-sheet enter/exit (ContextMenu mobile, FullScreenMobileBottomSheet). */
export function sheetInTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  const height = (typeof HTMLElement !== "undefined" && node instanceof HTMLElement) ? node.offsetHeight : 0;
  const distance = Math.max(320, height || 480);
  return {
    duration: scaleDuration(MOTION_DURATION.sheetEnter),
    easing: appleSheetEase,
    css: (t) => `transform: translate3d(0, ${(1 - t) * distance}px, 0);`,
  };
}

export function sheetOutTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  const startY = Math.max(0, getCurrentTranslateY(node));
  const height = (typeof HTMLElement !== "undefined" && node instanceof HTMLElement) ? node.offsetHeight : 0;
  const endY = Math.max(360, (height || 480) + 24);
  if ((typeof HTMLElement !== "undefined" && node instanceof HTMLElement)) {
    node.style.transition = "none";
    node.style.transform = "";
  }
  const remaining = Math.max(1, endY - startY);
  const ratio = Math.min(1, remaining / endY);
  return {
    duration: scaleDuration(Math.max(120, Math.round(MOTION_DURATION.sheetExit * ratio))),
    easing: appleSheetEase,
    css: (t) => {
      const y = startY + (1 - t) * remaining;
      return `transform: translate3d(0, ${y}px, 0);`;
    },
  };
}

/** Full-viewport Apple Music-style Now Playing sheet entrance & exit on mobile. */
export function fullScreenSheetIn(
  node: Element,
  params?: { disabled?: boolean; lowPower?: boolean }
): TransitionConfig {
  if (params?.disabled || isReducedMotion()) return NO_MOTION;
  const vh = typeof window !== "undefined" ? window.innerHeight : 840;
  const height = (typeof HTMLElement !== "undefined" && node instanceof HTMLElement) && node.offsetHeight > 0 ? node.offsetHeight : vh;
  return {
    duration: scaleDuration(params?.lowPower ? 220 : MOTION_DURATION.fullSheetEnter),
    easing: appleSheetEase,
    css: (t) => `transform: translate3d(0, ${((1 - t) * height).toFixed(1)}px, 0);`,
  };
}

export function fullScreenSheetOut(
  node: Element,
  params?: { disabled?: boolean; lowPower?: boolean }
): TransitionConfig {
  if (params?.disabled || isReducedMotion()) return NO_MOTION;
  const startY = Math.max(0, getCurrentTranslateY(node));
  const vh = typeof window !== "undefined" ? window.innerHeight : 840;
  const endY = Math.max(vh, (typeof HTMLElement !== "undefined" && node instanceof HTMLElement) ? node.offsetHeight : vh);
  if ((typeof HTMLElement !== "undefined" && node instanceof HTMLElement)) {
    node.style.transition = "none";
    node.style.transform = "";
  }
  const remaining = Math.max(1, endY - startY);
  const ratio = Math.min(1, remaining / endY);
  const baseDur = params?.lowPower ? 180 : MOTION_DURATION.fullSheetExit;
  return {
    duration: scaleDuration(Math.max(140, Math.round(baseDur * ratio))),
    easing: appleSheetEase,
    css: (t) => {
      const y = startY + (1 - t) * remaining;
      return `transform: translate3d(0, ${y.toFixed(1)}px, 0);`;
    },
  };
}

/** Smooth scale-fade fallback for desktop fullscreen when View Transitions are unavailable (e.g. Linux). */
export function desktopFullScreenFallback(
  node: Element,
  params?: { disabled?: boolean; lowPower?: boolean }
): TransitionConfig {
  if (params?.disabled || isReducedMotion()) return NO_MOTION;
  return scale(node, {
    start: 0.96,
    opacity: 0,
    duration: scaleDuration(params?.lowPower ? 160 : 260),
    easing: appleSheetEase,
  });
}

/** Popover / dropdown / context-menu entrance & exit. */
export function popoverInTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return scale(node, {
    start: 0.94,
    opacity: 0,
    duration: scaleDuration(MOTION_DURATION.fast),
    easing: appleSpring,
  });
}

export function popoverOutTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fade(node, {
    duration: scaleDuration(MOTION_DURATION.instant),
    easing: cubicOut,
  });
}

/** Nested submenu slide-in & fade-out. */
export function submenuInTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fly(node, {
    x: -6,
    duration: scaleDuration(MOTION_DURATION.fast),
    opacity: 0,
    easing: cubicOut,
  });
}

export function submenuOutTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fade(node, { duration: scaleDuration(MOTION_DURATION.instant) });
}

/** State-change icon pop (shuffle, repeat, clear-search). */
export function iconPopTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return scale(node, {
    start: 0.72,
    opacity: 0,
    duration: scaleDuration(MOTION_DURATION.fast),
    easing: backOut,
  });
}

/** Album art crossfade in/out. */
export function artCrossfadeIn(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fade(node, {
    duration: scaleDuration(180),
    easing: cubicOut,
  });
}

export function artCrossfadeOut(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fade(node, { duration: scaleDuration(MOTION_DURATION.exit) });
}

/** Toast entrance & exit. */
export function toastInTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fly(node, {
    y: 24,
    duration: scaleDuration(MOTION_DURATION.enter),
    opacity: 0,
    easing: appleSheetEase,
  });
}

export function toastOutTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fade(node, { duration: scaleDuration(MOTION_DURATION.exit) });
}

/** Shared flip parameters for list/toast reordering. */
export function getFlipMotion() {
  return { duration: scaleDuration(200), easing: appleSheetEase };
}

export const FLIP_MOTION = {
  duration: 200,
  easing: cubicOut,
} as const;
