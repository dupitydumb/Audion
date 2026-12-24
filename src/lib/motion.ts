import { get } from "svelte/store";
import { fade, fly, scale, type TransitionConfig } from "svelte/transition";
import { backOut, cubicOut } from "svelte/easing";
import { isMobile, appleSpring } from "$lib/stores/mobile";

export const MOTION_DURATION = {
  instant: 100,
  fast: 150,
  exit: 150,
  normal: 220,
  enter: 240,
  sheetEnter: 340,
  sheetExit: 240,
  fullSheetEnter: 380,
  fullSheetExit: 280,
} as const;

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

export function isReducedMotion(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

const NO_MOTION: TransitionConfig = { duration: 0 };

/** Backdrop fade shared by all modals, dialogs, and sheets. */
export function modalBackdropTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fade(node, { duration: MOTION_DURATION.fast, easing: cubicOut });
}

/** Centered dialog/modal scale entrance & exit (desktop & mobile dialogs). */
export function modalBoxTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return scale(node, {
    start: 0.95,
    opacity: 0,
    duration: MOTION_DURATION.normal,
    easing: appleSpring,
  });
}

/** Responsive modal: bottom sheet on mobile, centered spring scale on desktop. */
export function responsiveModalTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  if (get(isMobile)) {
    return fly(node, {
      y: 320,
      duration: MOTION_DURATION.sheetEnter,
      opacity: 1,
      easing: appleSpring,
    });
  }
  return modalBoxTransition(node);
}

/** Asymmetric responsive modal enter/exit: spring sheet up + fast cubicOut down on mobile, scale on desktop. */
export function responsiveModalInTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return get(isMobile) ? sheetInTransition(node) : modalBoxTransition(node);
}

export function responsiveModalOutTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return get(isMobile) ? sheetOutTransition(node) : modalBoxTransition(node);
}

function getCurrentTranslateY(node: Element): number {
  if (typeof window === "undefined" || !(node instanceof HTMLElement)) return 0;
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
  const height = node instanceof HTMLElement ? node.offsetHeight : 0;
  const distance = Math.max(320, height || 480);
  return {
    duration: MOTION_DURATION.sheetEnter,
    easing: appleSheetEase,
    css: (t) => `transform: translate3d(0, ${(1 - t) * distance}px, 0);`,
  };
}

export function sheetOutTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  const startY = Math.max(0, getCurrentTranslateY(node));
  const height = node instanceof HTMLElement ? node.offsetHeight : 0;
  const endY = Math.max(360, (height || 480) + 24);
  if (node instanceof HTMLElement) {
    node.style.transition = "none";
    node.style.transform = "";
  }
  const remaining = Math.max(1, endY - startY);
  const ratio = Math.min(1, remaining / endY);
  return {
    duration: Math.max(120, Math.round(MOTION_DURATION.sheetExit * ratio)),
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
  const height = node instanceof HTMLElement && node.offsetHeight > 0 ? node.offsetHeight : vh;
  return {
    duration: params?.lowPower ? 220 : MOTION_DURATION.fullSheetEnter,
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
  const endY = Math.max(vh, node instanceof HTMLElement ? node.offsetHeight : vh);
  if (node instanceof HTMLElement) {
    node.style.transition = "none";
    node.style.transform = "";
  }
  const remaining = Math.max(1, endY - startY);
  const ratio = Math.min(1, remaining / endY);
  const baseDur = params?.lowPower ? 180 : MOTION_DURATION.fullSheetExit;
  return {
    duration: Math.max(140, Math.round(baseDur * ratio)),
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
    duration: params?.lowPower ? 160 : 260,
    easing: appleSheetEase,
  });
}

/** Popover / dropdown / context-menu entrance & exit. */
export function popoverInTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return scale(node, {
    start: 0.94,
    opacity: 0,
    duration: MOTION_DURATION.fast,
    easing: appleSpring,
  });
}

export function popoverOutTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fade(node, {
    duration: MOTION_DURATION.instant,
    easing: cubicOut,
  });
}

/** Nested submenu slide-in & fade-out. */
export function submenuInTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fly(node, {
    x: -6,
    duration: MOTION_DURATION.fast,
    opacity: 0,
    easing: cubicOut,
  });
}

export function submenuOutTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fade(node, { duration: MOTION_DURATION.instant });
}

/** State-change icon pop (shuffle, repeat, clear-search). */
export function iconPopTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return scale(node, {
    start: 0.72,
    opacity: 0,
    duration: MOTION_DURATION.fast,
    easing: backOut,
  });
}

/** Album art crossfade in/out. */
export function artCrossfadeIn(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fade(node, {
    duration: 180,
    easing: cubicOut,
  });
}

export function artCrossfadeOut(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fade(node, { duration: MOTION_DURATION.exit });
}

/** Toast entrance & exit. */
export function toastInTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fly(node, {
    y: 24,
    duration: MOTION_DURATION.enter,
    opacity: 0,
    easing: cubicOut,
  });
}

export function toastOutTransition(node: Element): TransitionConfig {
  if (isReducedMotion()) return NO_MOTION;
  return fade(node, { duration: MOTION_DURATION.exit });
}

/** Shared flip parameters for list/toast reordering. */
export function getFlipMotion() {
  return { duration: isReducedMotion() ? 0 : 200, easing: cubicOut };
}

export const FLIP_MOTION = {
  duration: 200,
  easing: cubicOut,
} as const;
