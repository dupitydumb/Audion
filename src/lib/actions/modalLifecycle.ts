import { registerBackHandler } from '$lib/stores/mobile';

export interface ModalLifecycleOptions {
    /** Trap Tab / Shift+Tab focus within the modal element. Defaults to true. */
    trapFocus?: boolean;
    /** Restore focus to the element that was active before mount. Defaults to true. */
    restoreFocus?: boolean;
    /** Optional Escape-key / Android-back callback. When provided, handles dismissal and stops propagation. */
    onEscape?: () => void;
    /** Set false to temporarily suppress Escape / back dismissal (e.g. mid-install). */
    canClose?: boolean;
    /** Register Android hardware back handler when onEscape is provided. Defaults to true. */
    handleBack?: boolean;
}

const FOCUSABLE_SELECTOR = [
    'a[href]',
    'button:not([disabled])',
    'input:not([disabled]):not([type="hidden"])',
    'select:not([disabled])',
    'textarea:not([disabled])',
    '[tabindex]:not([tabindex="-1"])',
].join(', ');

/**
 * Shared Svelte action for modal dialogs:
 * - Captures and restores `document.activeElement` on close (UX-05)
 * - Traps Tab / Shift+Tab focus within the dialog (UX-03 / UX-04)
 * - Optionally handles Escape key dismissal (UX-03 / UX-04)
 */
export function modalLifecycle(node: HTMLElement, initialOptions: ModalLifecycleOptions = {}) {
    let options: ModalLifecycleOptions = {
        trapFocus: true,
        restoreFocus: true,
        canClose: true,
        ...initialOptions,
    };

    const previousFocus =
        typeof document !== 'undefined' && document.activeElement instanceof HTMLElement
            ? document.activeElement
            : null;

    if (!node.hasAttribute('tabindex')) {
        node.setAttribute('tabindex', '-1');
    }

    function getFocusable(): HTMLElement[] {
        return Array.from(node.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
            (el) => el.offsetParent !== null || el.getClientRects().length > 0
        );
    }

    // Move initial focus inside dialog if focus is still outside
    queueMicrotask(() => {
        if (typeof document === 'undefined') return;
        if (!node.contains(document.activeElement)) {
            const focusables = getFocusable();
            (focusables[0] ?? node).focus({ preventScroll: true });
        }
    });

    function handleKeydown(e: KeyboardEvent) {
        if (e.key === 'Escape' && options.onEscape && options.canClose !== false) {
            e.preventDefault();
            e.stopPropagation();
            options.onEscape();
            return;
        }

        if (e.key === 'Tab' && options.trapFocus !== false) {
            const focusables = getFocusable();
            if (focusables.length === 0) {
                e.preventDefault();
                node.focus({ preventScroll: true });
                return;
            }
            const first = focusables[0];
            const last = focusables[focusables.length - 1];
            const active = document.activeElement;

            if (e.shiftKey) {
                if (active === first || !node.contains(active)) {
                    e.preventDefault();
                    last.focus();
                }
            } else {
                if (active === last || !node.contains(active)) {
                    e.preventDefault();
                    first.focus();
                }
            }
        }
    }

    window.addEventListener('keydown', handleKeydown, true);

    let unregisterBack: (() => void) | null = null;
    function syncBackHandler() {
        const shouldHandleBack = Boolean(options.onEscape) && options.handleBack !== false;
        if (shouldHandleBack && !unregisterBack) {
            unregisterBack = registerBackHandler(() => {
                if (options.canClose === false) return true;
                options.onEscape?.();
                return true;
            });
        } else if (!shouldHandleBack && unregisterBack) {
            unregisterBack();
            unregisterBack = null;
        }
    }
    syncBackHandler();

    return {
        update(nextOptions: ModalLifecycleOptions = {}) {
            options = {
                trapFocus: true,
                restoreFocus: true,
                canClose: true,
                ...nextOptions,
            };
            syncBackHandler();
        },
        destroy() {
            window.removeEventListener('keydown', handleKeydown, true);
            unregisterBack?.();
            unregisterBack = null;
            if (
                options.restoreFocus !== false &&
                previousFocus &&
                previousFocus.isConnected
            ) {
                queueMicrotask(() => {
                    try {
                        previousFocus.focus({ preventScroll: true });
                    } catch {
                        // ignore focus restoration failures on detached elements
                    }
                });
            }
        },
    };
}
