<script lang="ts">
    import { _ } from "svelte-i18n";
    import { onMount, onDestroy } from "svelte";
    import { fly, fade } from "svelte/transition";
    import { pluginDrawerOpen } from "$lib/stores/plugin-drawer";
    import { uiSlotManager } from "$lib/plugins/ui-slots";
    import { isMobile, registerBackHandler, appleSpring } from "$lib/stores/mobile";
    import {
        isReducedMotion,
        sheetInTransition,
        sheetOutTransition,
    } from "$lib/motion";
    import { sheetDragDismiss } from "$lib/actions/sheetDrag";
    import Icon from "$lib/components/Icon.svelte";

    let slotContainer: HTMLDivElement;
    let drawerEl: HTMLDivElement;
    let hasContent = false;
    let unregisterBackHandler: (() => void) | null = null;

    function drawerInTransition(node: Element) {
        if (isReducedMotion()) return { duration: 0 };
        if ($isMobile) {
            return sheetInTransition(node);
        }
        return fly(node, { x: 320, duration: 300, opacity: 1, easing: appleSpring });
    }

    function drawerOutTransition(node: Element) {
        if (isReducedMotion()) return { duration: 0 };
        if ($isMobile) {
            return sheetOutTransition(node);
        }
        return fly(node, { x: 320, duration: 220, opacity: 1, easing: appleSpring });
    }

    function close() {
        pluginDrawerOpen.set(false);
    }

    function handleKeydown(e: KeyboardEvent) {
        if (e.key === "Escape") close();
    }

    function registerSlot(node: HTMLElement) {
        uiSlotManager.registerContainer("playerbar:menu", node);
        return {
            destroy() {
                uiSlotManager.unregisterContainer("playerbar:menu");
            },
        };
    }

    // Reactively check if there are slot items
    $: hasContent =
        $pluginDrawerOpen &&
        uiSlotManager.getSlotContent("playerbar:menu").length > 0;

    // Lock body scroll while open
    $: if (typeof document !== "undefined") {
        document.body.style.overflow = $pluginDrawerOpen ? "hidden" : "";
    }

    $: if ($pluginDrawerOpen) {
        if (!unregisterBackHandler) {
            unregisterBackHandler = registerBackHandler(() => {
                close();
                return true;
            });
        }
    } else if (unregisterBackHandler) {
        unregisterBackHandler();
        unregisterBackHandler = null;
    }

    onMount(() => {
        window.addEventListener("keydown", handleKeydown);
        return () => window.removeEventListener("keydown", handleKeydown);
    });

    onDestroy(() => {
        if (unregisterBackHandler) {
            unregisterBackHandler();
            unregisterBackHandler = null;
        }
    });
</script>

{#if $pluginDrawerOpen}
    <!-- Backdrop -->
    <div
        class="drawer-backdrop"
        on:click={close}
        on:keydown={(e) => e.key === "Enter" && close()}
        role="button"
        tabindex="-1"
        aria-label="Close plugin actions"
        transition:fade={{ duration: 200 }}
    ></div>

    <!-- Drawer panel -->
    <div
        class="plugin-drawer"
        bind:this={drawerEl}
        use:sheetDragDismiss={{ enabled: $isMobile, onClose: close }}
        role="dialog"
        aria-modal="true"
        aria-label="Plugin Actions"
        in:drawerInTransition
        out:drawerOutTransition
    >
        <div class="drawer-drag-handle sheet-handle-zone" aria-hidden="true"></div>
        <div class="drawer-header">
            <div class="drawer-title-row">
                <Icon name="plugin" size={18} className="drawer-icon" />
                <h2 class="drawer-title">{$_('pluginDrawer.title')}</h2>
            </div>
            <button
                class="close-btn"
                on:click={close}
                title={$_('pluginDrawer.closeTitle')}
                aria-label="Close"
            >
                <Icon name="x" size={20} />
            </button>
        </div>

        <div class="drawer-body">
            <!-- Slot container — plugins inject their UI here -->
            <div
                class="slot-container"
                use:registerSlot
                bind:this={slotContainer}
            ></div>

            <!-- Empty state -->
            {#if uiSlotManager.getSlotContent("playerbar:menu").length === 0}
                <div class="empty-state">
                    <Icon name="plugin" size={40} className="empty-icon" />
                    <p class="empty-title">{$_('pluginDrawer.noActions')}</p>
                    <p class="empty-sub">
                        {$_('pluginDrawer.noActionsHint')}
                    </p>
                </div>
            {/if}
        </div>
    </div>
{/if}

<style>
    .drawer-backdrop {
        position: fixed;
        inset: 0;
        background: rgba(0, 0, 0, 0.55);
        backdrop-filter: blur(2px);
        -webkit-backdrop-filter: blur(2px);
        z-index: calc(var(--z-drawer, 1200) - 10);
        cursor: pointer;
    }

    .plugin-drawer {
        position: fixed;
        top: 0;
        right: 0;
        bottom: 0;
        width: 320px;
        max-width: 90vw;
        background-color: var(--bg-surface);
        border-left: 1px solid var(--border-color);
        box-shadow: -8px 0 32px rgba(0, 0, 0, 0.4);
        z-index: var(--z-drawer, 1200);
        display: flex;
        flex-direction: column;
        overflow: hidden;
    }

    .drawer-drag-handle {
        display: none;
    }

    .drawer-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: calc(20px + var(--safe-area-top, 0px)) var(--spacing-lg, 20px) 16px;
        border-bottom: 1px solid var(--border-color);
        flex-shrink: 0;
        gap: var(--spacing-md, 12px);
    }

    .drawer-title-row {
        display: flex;
        align-items: center;
        gap: 10px;
        min-width: 0;
    }

    .drawer-title-row :global(.drawer-icon) {
        color: var(--accent-primary);
        flex-shrink: 0;
    }

    .drawer-title {
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin: 0;
        letter-spacing: -0.01em;
    }

    .close-btn {
        width: 32px;
        height: 32px;
        border-radius: var(--radius-sm, 6px);
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-secondary);
        background: transparent;
        border: none;
        cursor: pointer;
        transition: background-color 0.15s, border-color 0.15s, color 0.15s, opacity 0.15s, transform 0.15s;
        flex-shrink: 0;
    }

    .close-btn:hover {
        color: var(--text-primary);
        background-color: var(--bg-highlight);
    }

    .drawer-body {
        flex: 1;
        overflow-y: auto;
        overscroll-behavior: contain;
        padding: var(--spacing-md, 12px);
        -webkit-overflow-scrolling: touch;
    }

    .slot-container {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs, 6px);
    }

    /* Slot items from plugins should fill width nicely */
    .slot-container :global(*) {
        width: 100%;
    }

    .empty-state {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        padding: 48px var(--spacing-lg, 20px);
        gap: var(--spacing-sm, 8px);
        text-align: center;
    }

    .empty-state :global(.empty-icon) {
        color: var(--text-subdued);
        opacity: 0.4;
        margin-bottom: 8px;
    }

    .empty-title {
        font-size: 0.9375rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-secondary);
        margin: 0;
    }

    .empty-sub {
        font-size: var(--font-size-sm);
        color: var(--text-subdued);
        margin: 0;
        max-width: 220px;
        line-height: var(--line-height-normal);
    }

    /* Mobile: slide up from bottom instead */
    :global(html.layout-mobile) .plugin-drawer {
        top: auto;
        right: 0;
        left: 0;
        bottom: 0;
        width: 100%;
        max-width: 100%;
        border-left: none;
        border-top: 1px solid var(--border-color);
        border-radius: var(--radius-lg, 12px) var(--radius-lg, 12px) 0 0;
        max-height: 75dvh;
        padding-bottom: var(--safe-area-bottom, 0px);
        box-shadow: 0 -8px 32px rgba(0, 0, 0, 0.4);
        transition: transform 0.32s var(--ease-spring-smooth, cubic-bezier(0.16, 1, 0.3, 1));
    }

    :global(html.layout-mobile) .drawer-drag-handle {
        display: block;
        width: 36px;
        height: 4px;
        border-radius: 2px;
        background: var(--bg-highlight);
        margin: 8px auto 0;
        flex-shrink: 0;
    }

    :global(html.layout-mobile) .drawer-header {
        padding: 10px var(--spacing-md, 16px) 12px;
    }

    :global(html.layout-mobile) .close-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }

    :global(html.layout-mobile) .drawer-body {
        padding-bottom: calc(var(--spacing-md, 12px) + var(--safe-area-bottom, 0px));
    }

    :global(html.layout-mobile) .slot-container :global(button),
    :global(html.layout-mobile) .slot-container :global(a) {
        min-height: 44px;
    }
</style>
