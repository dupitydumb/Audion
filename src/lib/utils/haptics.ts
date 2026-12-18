/**
 * Lightweight cross-platform haptic feedback helper for mobile touch interactions.
 * Attempts Tauri's native haptics plugin when present at runtime and gracefully
 * falls back to Web Vibration API on Android / supported mobile webviews.
 */

export type HapticImpactStyle = 'light' | 'medium' | 'heavy';

function prefersReducedMotion(): boolean {
  if (typeof window === 'undefined') return false;
  return window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
}

function invokeTauriHaptic(command: string, payload?: Record<string, unknown>): boolean {
  if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window)) {
    return false;
  }
  const internals = (window as unknown as {
    __TAURI_INTERNALS__?: { invoke?: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> };
  }).__TAURI_INTERNALS__;
  if (typeof internals?.invoke !== 'function') {
    return false;
  }
  try {
    void internals.invoke(command, payload).catch(() => {
      // Haptics plugin not registered in this native build — silently ignore
    });
    return true;
  } catch {
    return false;
  }
}

function vibrateFallback(pattern: number | number[]): void {
  if (typeof navigator === 'undefined' || typeof navigator.vibrate !== 'function') {
    return;
  }
  try {
    navigator.vibrate(pattern);
  } catch {
    // Ignore restricted/unsupported vibration calls
  }
}

export function hapticImpact(style: HapticImpactStyle = 'light'): void {
  if (prefersReducedMotion()) return;
  const duration = style === 'heavy' ? 18 : style === 'medium' ? 12 : 7;
  const attemptedNative = invokeTauriHaptic('plugin:haptics|impact_feedback', { style });
  if (!attemptedNative) {
    vibrateFallback(duration);
  } else {
    // Also trigger ultra-brief vibration fallback on Android WebView if plugin isn't installed
    if (typeof navigator !== 'undefined' && /android/i.test(navigator.userAgent)) {
      vibrateFallback(duration);
    }
  }
}

export function hapticSelection(): void {
  if (prefersReducedMotion()) return;
  const attemptedNative = invokeTauriHaptic('plugin:haptics|selection_feedback');
  if (!attemptedNative) {
    vibrateFallback(5);
  } else if (typeof navigator !== 'undefined' && /android/i.test(navigator.userAgent)) {
    vibrateFallback(5);
  }
}
