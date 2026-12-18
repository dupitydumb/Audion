import { hapticImpact } from '$lib/utils/haptics';

export interface LongPressOptions {
  /** Called when a single-finger hold completes without moving past threshold. */
  onLongPress: (detail: { clientX: number; clientY: number; target: EventTarget | null }) => void;
  /** Hold duration in milliseconds (default 480ms). */
  duration?: number;
  /** Movement tolerance in pixels before cancelling (default 10px). */
  moveThreshold?: number;
  /** Set false to temporarily disable without detaching listeners. */
  enabled?: boolean;
}

/**
 * Reusable touch long-press action for mobile context menus.
 * Cancels if the user scrolls/swipes (> moveThreshold) or releases early,
 * and swallows the trailing synthetic click after a long-press triggers.
 */
export function longpress(node: HTMLElement, options: LongPressOptions) {
  let opts = options;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let startX = 0;
  let startY = 0;
  let triggered = false;

  function clearTimer() {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  }

  function handleTouchStart(e: TouchEvent) {
    if (opts.enabled === false) return;
    if (e.touches.length !== 1) {
      clearTimer();
      return;
    }

    const touch = e.touches[0];
    startX = touch.clientX;
    startY = touch.clientY;
    triggered = false;
    const target = e.target;
    const duration = opts.duration ?? 480;

    clearTimer();
    timer = setTimeout(() => {
      timer = null;
      triggered = true;
      hapticImpact('medium');
      opts.onLongPress({
        clientX: startX,
        clientY: startY,
        target,
      });
    }, duration);
  }

  function handleTouchMove(e: TouchEvent) {
    if (timer === null || e.touches.length !== 1) return;
    const touch = e.touches[0];
    const threshold = opts.moveThreshold ?? 10;
    const dx = Math.abs(touch.clientX - startX);
    const dy = Math.abs(touch.clientY - startY);
    if (dx > threshold || dy > threshold) {
      clearTimer();
    }
  }

  function handleTouchEnd() {
    clearTimer();
  }

  function handleClickCapture(e: MouseEvent) {
    if (triggered) {
      triggered = false;
      e.preventDefault();
      e.stopPropagation();
    }
  }

  node.addEventListener("touchstart", handleTouchStart, { passive: true });
  node.addEventListener("touchmove", handleTouchMove, { passive: true });
  node.addEventListener("touchend", handleTouchEnd, { passive: true });
  node.addEventListener("touchcancel", handleTouchEnd, { passive: true });
  node.addEventListener("click", handleClickCapture, true);

  return {
    update(newOptions: LongPressOptions) {
      opts = newOptions;
      if (opts.enabled === false) {
        clearTimer();
      }
    },
    destroy() {
      clearTimer();
      node.removeEventListener("touchstart", handleTouchStart);
      node.removeEventListener("touchmove", handleTouchMove);
      node.removeEventListener("touchend", handleTouchEnd);
      node.removeEventListener("touchcancel", handleTouchEnd);
      node.removeEventListener("click", handleClickCapture, true);
    },
  };
}
