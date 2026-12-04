/**
 * Moves a fixed-position overlay/modal element to `document.body` so ancestor
 * transforms, `contain`, or `overflow: hidden` cannot trap its `z-index`
 * beneath global chrome such as `MobileMiniPlayer` or `MobileBottomNav`.
 */
export function portal(node: HTMLElement) {
  if (typeof document === 'undefined') return {};

  document.body.appendChild(node);

  return {
    destroy() {
      if (node.parentNode) {
        node.parentNode.removeChild(node);
      }
    },
  };
}
