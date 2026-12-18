import { hapticImpact } from '$lib/utils/haptics';

export interface EdgeSwipeBackOptions {
  /** Enable interactive left-edge swipe back (e.g. iOS mobile when history can go back). */
  enabled: boolean;
  /** Width of the left-edge activation zone in pixels (default 24px). */
  edgeWidth?: number;
  /** Called when the user commits the swipe-back gesture. */
  onBack: () => void;
}

/**
 * Interactive iOS-style left-edge swipe-back gesture action.
 * Tracks horizontal drags starting within `edgeWidth` px of the left viewport edge,
 * applies compositor-only translate3d + subtle edge shadow, and commits `onBack()`
 * when dragged past 35% of viewport width or released with velocity > 0.45 px/ms.
 */
export function edgeSwipeBack(node: HTMLElement, initialOptions: EdgeSwipeBackOptions) {
  let options = initialOptions;
  let tracking = false;
  let lockedAxis: 'horizontal' | 'vertical' | null = null;
  let startX = 0;
  let startY = 0;
  let lastX = 0;
  let lastTime = 0;
  let velocityX = 0;
  let dragX = 0;
  let crossedThreshold = false;
  let rafId: number | null = null;
  let pendingX = 0;

  function cancelFrame() {
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
  }

  function applyTransform(x: number, animate: boolean) {
    cancelFrame();
    node.style.transition = animate
      ? 'transform 0.26s cubic-bezier(0.22, 1, 0.36, 1), box-shadow 0.26s ease'
      : 'none';
    if (x <= 0) {
      node.style.transform = '';
      node.style.boxShadow = '';
      node.style.willChange = '';
    } else {
      node.style.transform = `translate3d(${x}px, 0, 0)`;
      node.style.boxShadow = '-8px 0 28px rgba(0, 0, 0, 0.36)';
    }
  }

  function scheduleTransform(x: number) {
    pendingX = x;
    if (rafId !== null) return;
    rafId = requestAnimationFrame(() => {
      rafId = null;
      if (!tracking) return;
      node.style.transition = 'none';
      node.style.transform = `translate3d(${pendingX}px, 0, 0)`;
      node.style.boxShadow = '-8px 0 28px rgba(0, 0, 0, 0.36)';
    });
  }

  function reset(animate: boolean) {
    tracking = false;
    lockedAxis = null;
    dragX = 0;
    velocityX = 0;
    crossedThreshold = false;
    applyTransform(0, animate);
  }

  function onTouchStart(e: TouchEvent) {
    if (!options.enabled || e.touches.length !== 1) return;
    const touch = e.touches[0];
    const edgeWidth = options.edgeWidth ?? 24;
    if (touch.clientX > edgeWidth) return;

    startX = touch.clientX;
    startY = touch.clientY;
    lastX = startX;
    lastTime = performance.now();
    velocityX = 0;
    dragX = 0;
    lockedAxis = null;
    crossedThreshold = false;
    tracking = true;
    node.style.willChange = 'transform';
  }

  function onTouchMove(e: TouchEvent) {
    if (!options.enabled || !tracking || e.touches.length !== 1) return;
    const touch = e.touches[0];
    const dx = touch.clientX - startX;
    const dy = touch.clientY - startY;

    if (lockedAxis === null) {
      if (Math.abs(dx) < 8 && Math.abs(dy) < 8) return;
      if (Math.abs(dy) > Math.abs(dx) || dx < 0) {
        lockedAxis = 'vertical';
        tracking = false;
        node.style.willChange = '';
        return;
      }
      lockedAxis = 'horizontal';
    }

    if (lockedAxis !== 'horizontal') return;
    if (e.cancelable) e.preventDefault();

    const now = performance.now();
    const dt = Math.max(1, now - lastTime);
    const instantVelocity = (touch.clientX - lastX) / dt;
    velocityX = velocityX * 0.4 + instantVelocity * 0.6;
    lastX = touch.clientX;
    lastTime = now;

    const vw = window.innerWidth || 390;
    dragX = Math.max(0, Math.min(vw, dx));

    const threshold = vw * 0.35;
    if (dragX >= threshold && !crossedThreshold) {
      crossedThreshold = true;
      hapticImpact('light');
    } else if (dragX < threshold && crossedThreshold) {
      crossedThreshold = false;
    }

    scheduleTransform(dragX);
  }

  function onTouchEnd() {
    if (!tracking) return;
    const vw = window.innerWidth || 390;
    const shouldCommit =
      lockedAxis === 'horizontal' && (dragX >= vw * 0.35 || (dragX > 48 && velocityX > 0.45));

    if (shouldCommit) {
      if (!crossedThreshold) {
        hapticImpact('light');
      }
      reset(false);
      options.onBack();
    } else {
      reset(true);
    }
  }

  node.addEventListener('touchstart', onTouchStart, { passive: true });
  node.addEventListener('touchmove', onTouchMove, { passive: false });
  node.addEventListener('touchend', onTouchEnd, { passive: true });
  node.addEventListener('touchcancel', onTouchEnd, { passive: true });

  return {
    update(newOptions: EdgeSwipeBackOptions) {
      options = newOptions;
      if (!options.enabled && tracking) {
        reset(false);
      }
    },
    destroy() {
      reset(false);
      node.removeEventListener('touchstart', onTouchStart);
      node.removeEventListener('touchmove', onTouchMove);
      node.removeEventListener('touchend', onTouchEnd);
      node.removeEventListener('touchcancel', onTouchEnd);
    },
  };
}
