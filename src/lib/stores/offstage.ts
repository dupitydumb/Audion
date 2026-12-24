import { writable, derived } from 'svelte/store';
import { isFullScreen } from './ui';

/**
 * Manual override for background freeze state.
 * null = auto-follow FullScreenPlayer / window-hidden state.
 */
export const manualBackgroundFrozen = writable<boolean | null>(null);

/**
 * True whenever the document is hidden (tab/webview occluded or hidden to tray)
 * or the native Tauri window is minimized.
 */
export const isWindowHidden = writable<boolean>(false);

/**
 * Derived store that evaluates to true whenever FullScreenPlayer is open,
 * the window is minimized/hidden, or manually frozen. This signals offstage
 * components—such as audio visualizers, tickers, marquee loops, and canvas
 * renderers—to suspend execution, eliminating unnecessary GPU/CPU draw calls.
 */
export const isBackgroundFrozen = derived(
  [isFullScreen, manualBackgroundFrozen, isWindowHidden],
  ([$isFullScreen, $manual, $isWindowHidden]) => {
    if ($manual !== null) return $manual;
    return $isFullScreen || $isWindowHidden;
  }
);

let _trackingInitialized = false;
let _unlistenTauriResize: (() => void) | null = null;
let _unsubClassSync: (() => void) | null = null;
let _winMinimized = false;

function updateHiddenState(): void {
  const docHidden = typeof document !== 'undefined' ? document.hidden : false;
  isWindowHidden.set(docHidden || _winMinimized);
}

/**
 * Initialize window minimize & document visibility tracking once on app mount.
 * Toggles `html.window-frozen` so infinite CSS animations pause when minimized.
 */
export function initWindowVisibilityTracking(): () => void {
  if (typeof document === 'undefined') return () => {};
  if (_trackingInitialized) {
    return () => {};
  }
  _trackingInitialized = true;

  _unsubClassSync = isWindowHidden.subscribe((hidden) => {
    document.documentElement?.classList.toggle('window-frozen', hidden);
  });

  const onVisibilityChange = () => {
    updateHiddenState();
  };
  document.addEventListener('visibilitychange', onVisibilityChange);
  updateHiddenState();

  if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
    import('@tauri-apps/api/window')
      .then(async ({ getCurrentWindow }) => {
        const win = getCurrentWindow();
        try {
          _winMinimized = await win.isMinimized();
          updateHiddenState();
        } catch {
          // ignore
        }
        try {
          let resizeTimer: ReturnType<typeof setTimeout> | null = null;
          _unlistenTauriResize = await win.onResized(() => {
            if (resizeTimer !== null) clearTimeout(resizeTimer);
            resizeTimer = setTimeout(async () => {
              resizeTimer = null;
              try {
                const minimized = await win.isMinimized();
                if (minimized !== _winMinimized) {
                  _winMinimized = minimized;
                  updateHiddenState();
                }
              } catch {
                // ignore
              }
            }, 150);
          });
        } catch {
          // ignore
        }
      })
      .catch(() => {
        // Not running in a Tauri window
      });
  }

  return () => {
    document.removeEventListener('visibilitychange', onVisibilityChange);
    _unlistenTauriResize?.();
    _unlistenTauriResize = null;
    _unsubClassSync?.();
    _unsubClassSync = null;
    _trackingInitialized = false;
  };
}

/**
 * Manually set the background freeze state (e.g. for modal sheets or tests).
 */
export function setBackgroundFrozen(frozen: boolean): void {
  manualBackgroundFrozen.set(frozen);
}

/**
 * Reset manual freeze override back to tracking isFullScreen.
 */
export function resetBackgroundFrozen(): void {
  manualBackgroundFrozen.set(null);
}

export default isBackgroundFrozen;
