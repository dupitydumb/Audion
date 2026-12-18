export interface SheetDragOptions {
  enabled: boolean;
  onClose: () => void;
}

/**
 * Svelte action enabling vertical drag-to-dismiss (and subtle upward rubber-banding)
 * on mobile bottom sheets with `.sheet-handle-zone`.
 */
export function sheetDragDismiss(node: HTMLElement, initialOptions: SheetDragOptions) {
  let options = initialOptions;
  let startY = 0;
  let startX = 0;
  let startTime = 0;
  let dragY = 0;
  let active = false;
  let fromHandle = false;
  let lockedAxis: 'vertical' | 'horizontal' | null = null;
  let rafId: number | null = null;
  let pendingY = 0;
  let activeScrollableChild: HTMLElement | null = null;

  function findScrollableAncestor(target: HTMLElement | null): HTMLElement | null {
    let el: HTMLElement | null = target;
    while (el && el !== node) {
      const style = window.getComputedStyle(el);
      const oy = style.overflowY;
      if ((oy === 'auto' || oy === 'scroll' || oy === 'overlay') && el.scrollHeight > el.clientHeight + 1) {
        return el;
      }
      el = el.parentElement;
    }
    return null;
  }

  function cancelPendingFrame() {
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
  }

  function applyTransform(y: number, animate: boolean) {
    cancelPendingFrame();
    node.style.transition = animate ? 'transform 0.22s cubic-bezier(0.32, 0.72, 0, 1)' : 'none';
    node.style.transform = y === 0 ? '' : `translate3d(0, ${y}px, 0)`;
    if (y === 0) {
      node.style.willChange = '';
    }
  }

  function scheduleTransform(y: number) {
    pendingY = y;
    if (rafId !== null) return;
    rafId = requestAnimationFrame(() => {
      rafId = null;
      if (!active) return;
      node.style.transition = 'none';
      node.style.transform = pendingY === 0 ? '' : `translate3d(0, ${pendingY}px, 0)`;
    });
  }

  function reset() {
    cancelPendingFrame();
    active = false;
    fromHandle = false;
    lockedAxis = null;
    dragY = 0;
    applyTransform(0, true);
  }

  function onTouchStart(e: TouchEvent) {
    if (!options.enabled || e.touches.length !== 1) return;
    const target = e.target as HTMLElement | null;
    fromHandle = Boolean(target?.closest('.sheet-handle-zone, .sheet-handle'));

    // Outside the handle, only allow drag-down when both sheet and any nested scrollable container are at top
    activeScrollableChild = findScrollableAncestor(target);
    if (!fromHandle && (node.scrollTop > 1 || (activeScrollableChild && activeScrollableChild.scrollTop > 1))) {
      activeScrollableChild = null;
      return;
    }

    startY = e.touches[0].clientY;
    startX = e.touches[0].clientX;
    startTime = performance.now();
    dragY = 0;
    lockedAxis = null;
    active = true;
    node.style.transition = 'none';
    node.style.willChange = 'transform';
  }

  function onTouchMove(e: TouchEvent) {
    if (!options.enabled || !active || e.touches.length !== 1) return;

    const dy = e.touches[0].clientY - startY;
    const dx = e.touches[0].clientX - startX;

    if (lockedAxis === null) {
      if (Math.abs(dx) < 5 && Math.abs(dy) < 5) return;
      if (Math.abs(dx) > Math.abs(dy)) {
        lockedAxis = 'horizontal';
        active = false;
        return;
      }
      if (!fromHandle && dy < 0) {
        // Let normal upward content scroll proceed inside the sheet body
        active = false;
        return;
      }
      lockedAxis = 'vertical';
    }

    if (lockedAxis !== 'vertical') return;

    if (!fromHandle && (node.scrollTop > 1 || (activeScrollableChild && activeScrollableChild.scrollTop > 1))) {
      activeScrollableChild = null;
      reset();
      return;
    }

    // Prevent iOS WKWebView rubber-band / scroll hijacking while dragging the sheet
    if (e.cancelable) e.preventDefault();

    // Dragging down moves 1:1; dragging up from the handle gives subtle rubber-band feedback
    dragY = dy >= 0 ? dy : Math.max(-20, dy * 0.2);
    scheduleTransform(dragY);
  }

  function onTouchEnd() {
    if (!active) return;
    cancelPendingFrame();
    const elapsed = Math.max(1, performance.now() - startTime);
    const velocity = dragY / elapsed;

    if (dragY > 75 || (dragY > 28 && velocity > 0.45)) {
      active = false;
      fromHandle = false;
      lockedAxis = null;
      // Leave current translate3d in place so sheetOutTransition continues seamlessly without a 1-frame snap-back
      node.style.transition = 'none';
      node.style.transform = `translate3d(0, ${dragY}px, 0)`;
      dragY = 0;
      options.onClose();
      return;
    }

    reset();
  }

  node.addEventListener('touchstart', onTouchStart, { passive: true });
  node.addEventListener('touchmove', onTouchMove, { passive: false });
  node.addEventListener('touchend', onTouchEnd, { passive: true });
  node.addEventListener('touchcancel', onTouchEnd, { passive: true });

  return {
    update(newOptions: SheetDragOptions) {
      options = newOptions;
      if (!options.enabled) reset();
    },
    destroy() {
      cancelPendingFrame();
      node.style.willChange = '';
      node.removeEventListener('touchstart', onTouchStart);
      node.removeEventListener('touchmove', onTouchMove);
      node.removeEventListener('touchend', onTouchEnd);
      node.removeEventListener('touchcancel', onTouchEnd);
    },
  };
}
