<script lang="ts">
    import { contextMenu, type ContextMenuItem } from "$lib/stores/ui";
    import { onMount, onDestroy, tick } from "svelte";
    import { isMobile, registerBackHandler } from "$lib/stores/mobile";
    import { slide } from "svelte/transition";
    import { cubicOut } from "svelte/easing";
    import {
        isReducedMotion,
        MOTION_DURATION,
        modalBackdropTransition,
        popoverInTransition,
        popoverOutTransition,
        sheetInTransition,
        sheetOutTransition,
        submenuInTransition,
        submenuOutTransition,
    } from "$lib/motion";

    function sheetIn(node: Element) {
        return $isMobile ? sheetInTransition(node) : popoverInTransition(node);
    }

    function sheetOut(node: Element) {
        return $isMobile ? sheetOutTransition(node) : popoverOutTransition(node);
    }

    function submenuIn(node: Element) {
        if (isReducedMotion()) return { duration: 0 };
        return $isMobile
            ? slide(node, { duration: MOTION_DURATION.fast, easing: cubicOut })
            : submenuInTransition(node);
    }

    function submenuOut(node: Element) {
        if (isReducedMotion()) return { duration: 0 };
        return $isMobile
            ? slide(node, { duration: MOTION_DURATION.instant, easing: cubicOut })
            : submenuOutTransition(node);
    }
    import Icon from "$lib/components/Icon.svelte";
    import { sheetDragDismiss } from "$lib/actions/sheetDrag";
    import { hapticSelection } from "$lib/utils/haptics";

    let menuElement: HTMLDivElement;
    let activeSubmenu: string | null = null;
    let adjustedX = 0;
    let adjustedY = 0;
    let flipSubmenuLeft = false;
    let flipSubmenuUp = false;

    let unregisterBack: (() => void) | null = null;
    $: if ($contextMenu.visible && !unregisterBack) {
        unregisterBack = registerBackHandler(() => {
            closeMenu();
            return true;
        });
    } else if (!$contextMenu.visible && unregisterBack) {
        unregisterBack();
        unregisterBack = null;
    }

    // Reactively update position when menu becomes visible or coordinates change
    $: if (
        $contextMenu.visible &&
        $contextMenu.x !== undefined &&
        $contextMenu.y !== undefined
    ) {
        updatePosition();
    }

    async function updatePosition() {
      const { x, y } = $contextMenu;
      adjustedX = Math.max(8, x ?? 0);
      adjustedY = Math.max(8, y ?? 0);
      await tick();
      if (!menuElement) return;
  
      const { innerWidth, innerHeight } = window;
      const rect = menuElement.getBoundingClientRect();
  
      let newX = x + rect.width > innerWidth ? innerWidth - rect.width - 8 : x;
      let newY = y + rect.height > innerHeight ? innerHeight - rect.height - 8 : y;
  
      adjustedX = Math.max(8, newX);
      adjustedY = Math.max(8, newY);
      flipSubmenuLeft = adjustedX + rect.width + 180 > innerWidth;
    }

    // Close on click outside
    function handleClickOutside(event: MouseEvent) {
      if ($contextMenu.visible && menuElement && !menuElement.contains(event.target as Node)) {
        closeMenu();
      }
    }

    // Close on any click (item selection)
    function handleItemClick(action: () => void) {
        if ($isMobile) hapticSelection();
        action();
        closeMenu();
    }

    function closeMenu() {
        contextMenu.update((m) => ({ ...m, visible: false }));
        activeSubmenu = null;
    }

    function handleSubmenuHover(label: string | null, itemEl?: HTMLElement | null) {
        activeSubmenu = label;
        if (label && itemEl && !$isMobile) {
            const rect = itemEl.getBoundingClientRect();
            flipSubmenuLeft = rect.right + 180 > window.innerWidth;
            flipSubmenuUp = rect.top + 220 > window.innerHeight && rect.bottom > 220;
        } else if (!label) {
            flipSubmenuUp = false;
        }
    }

    function handleKeydown(e: KeyboardEvent) {
        if ($contextMenu.visible && e.key === "Escape") {
            e.preventDefault();
            closeMenu();
        }
    }
  
    onMount(() => {
        window.addEventListener("click", handleClickOutside);
        return () => window.removeEventListener("click", handleClickOutside);
    });

    onDestroy(() => {
        if (unregisterBack) {
            unregisterBack();
            unregisterBack = null;
        }
    });
  
    function isSeparator(item: ContextMenuItem | { type: "separator" }): item is { type: "separator" } {
      return item.type === "separator";
    }
</script>

<svelte:window on:keydown={handleKeydown} />

{#if $contextMenu.visible}
    <!-- Backdrop for mobile -->
    {#if $isMobile}
        <!-- svelte-ignore a11y-click-events-have-key-events -->
        <div
            class="context-menu-backdrop"
            class:mobile-menu-backdrop={$isMobile}
            on:click={closeMenu}
            transition:modalBackdropTransition
            role="presentation"
        ></div>
    {/if}

    {#key $isMobile ? "mobile" : `${$contextMenu.x}-${$contextMenu.y}`}
    <div
        class="context-menu"
        class:mobile-menu-sheet={$isMobile}
        bind:this={menuElement}
        use:sheetDragDismiss={{ enabled: $isMobile, onClose: closeMenu }}
        style={$isMobile
            ? undefined
            : `top: ${adjustedY}px; left: ${adjustedX}px;`}
        in:sheetIn
        out:sheetOut
    >
        {#if $isMobile}
            <div class="sheet-handle-zone" aria-hidden="true">
                <div class="sheet-handle"></div>
            </div>
        {/if}

        {#each $contextMenu.items as item}
            {#if isSeparator(item)}
                <div class="menu-separator"></div>
            {:else if item.submenu}
                <div
                    class="menu-item has-submenu"
                    class:active={activeSubmenu === item.label}
                    on:mouseenter={(e) =>
                        !$isMobile && handleSubmenuHover(item.label, e.currentTarget)}
                    on:mouseleave={() => !$isMobile && handleSubmenuHover(null)}    
                    on:click={() =>
                        $isMobile &&
                        handleSubmenuHover(
                            item.label === activeSubmenu ? null : item.label,
                        )}
                    on:keydown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                            e.preventDefault();
                            handleSubmenuHover(
                                item.label === activeSubmenu ? null : item.label,
                            );
                        }
                    }}
                    role="menuitem"
                    tabindex="0"
                >
                    <span class="menu-item-icon">
                        {#if item.icon}
                            <Icon name={item.icon} size={$isMobile ? 20 : 14} />
                        {/if}
                    </span>
                    <span class="menu-item-label">{item.label}</span>
                    <Icon
                        name={$isMobile && activeSubmenu === item.label ? "chevron-down" : "chevron-right"}
                        size={$isMobile ? 18 : 14}
                    />
                    {#if activeSubmenu === item.label}
                        <div
                            class="submenu"
                            class:flip-left={flipSubmenuLeft}
                            class:flip-up={flipSubmenuUp}
                            in:submenuIn
                            out:submenuOut
                        >
                            {#each item.submenu as subitem}
                                {#if subitem.type !== 'separator'}
                                    <button
                                        class="menu-item"
                                        class:disabled={subitem.disabled}
                                        disabled={subitem.disabled}
                                        on:click|stopPropagation={() =>
                                            !subitem.disabled &&
                                            subitem.action &&
                                            handleItemClick(subitem.action)}
                                    >
                                        <span class="menu-item-icon">
                                            {#if subitem.icon}
                                                <Icon name={subitem.icon} size={$isMobile ? 20 : 14} />
                                            {/if}
                                        </span>
                                        <span class="menu-item-label">{subitem.label}</span>
                                    </button>
                                {/if}
                            {/each}
                        </div>
                    {/if}
                </div>
            {:else}
                <button
                    class="menu-item"
                    class:danger={item.danger}
                    class:disabled={item.disabled}
                    disabled={item.disabled}
                    on:click|stopPropagation={() =>
                        !item.disabled &&
                        item.action &&
                        handleItemClick(item.action)}
                >
                    <span class="menu-item-icon">
                        {#if item.icon}
                            <Icon name={item.icon} size={$isMobile ? 20 : 14} />
                        {/if}
                    </span>
                    <span class="menu-item-label">{item.label}</span>
                </button>
            {/if}
        {/each}
    </div>
    {/key}
{/if}

<style>
    .context-menu {
        position: fixed;
        background-color: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        padding: var(--spacing-xs);
        min-width: 160px;
        box-shadow: var(--shadow-lg);
        z-index: var(--z-sheet, 3000);
        display: flex;
        flex-direction: column;
        transform-origin: top left;
    }

    .menu-item {
        text-align: left;
        padding: var(--spacing-sm) var(--spacing-md);
        font-size: var(--font-size-base);
        color: var(--text-primary);
        border-radius: var(--radius-sm);
        transition: background-color var(--transition-fast);
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        width: 100%;
    }

    .menu-item-icon {
        width: 14px;
        flex-shrink: 0;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
    }

    .menu-item-label {
        flex: 1;
        min-width: 0;
        overflow-wrap: anywhere;
    }

    .menu-item:hover {
        background-color: var(--bg-highlight);
    }

    .menu-item.danger {
        color: var(--error-color);
    }

    .menu-item.danger:hover {
        background-color: rgba(241, 94, 108, 0.1);
    }

    .menu-item.disabled {
        color: var(--text-subdued);
        cursor: not-allowed;
    }

    .menu-item.disabled:hover {
        background-color: transparent;
    }

    .menu-separator {
        height: 1px;
        background-color: var(--border-color);
        margin: var(--spacing-xs) 0;
    }

    .menu-item.has-submenu {
        display: flex;
        align-items: center;
        justify-content: space-between;
        position: relative;
        cursor: default;
        padding: var(--spacing-sm) var(--spacing-md);
        font-size: var(--font-size-base);
        color: var(--text-primary);
        border-radius: var(--radius-sm);
        transition: background-color var(--transition-fast);
        gap: var(--spacing-sm);
        width: 100%;
    }

    .menu-item.has-submenu:hover,
    .menu-item.has-submenu.active {
        background-color: var(--bg-highlight);
    }

    .submenu {
        position: absolute;
        left: 100%;
        top: 0;
        min-width: 160px;
        max-height: 300px;
        overflow-y: auto;
        background-color: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        padding: var(--spacing-xs);
        box-shadow: var(--shadow-lg);
        display: flex;
        flex-direction: column;
    }

    .submenu.flip-left {
        left: auto;
        right: 100%;
    }

    .submenu.flip-up {
        top: auto;
        bottom: 0;
    }

    /* ── Mobile (uses shared .mobile-menu-backdrop / .mobile-menu-sheet from app.css) ── */
    :global(html.layout-mobile) .context-menu.mobile-menu-sheet {
        position: fixed;
        bottom: 0;
        left: 0;
        right: 0;
        top: auto;
        margin: 0 auto;
        min-width: 0;
        max-width: min(560px, 100vw);
        padding: 0 max(var(--spacing-sm), var(--safe-area-right, 0px)) calc(16px + var(--safe-area-bottom, 0px)) max(var(--spacing-sm), var(--safe-area-left, 0px));
    }

    :global(html.layout-mobile) .menu-item,
    :global(html.layout-mobile) .menu-item.has-submenu {
        padding: var(--spacing-md);
        font-size: var(--font-size-md);
        min-height: 48px;
        flex-shrink: 0;
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
        border-radius: var(--radius-md);
        transition: background-color var(--transition-fast),
                    transform 120ms var(--ease-spring-snappy);
    }

    :global(html.layout-mobile) .menu-separator {
        flex-shrink: 0;
    }

    :global(html.layout-mobile) .menu-item:active {
        transform: scale(0.98);
    }

    :global(html.layout-mobile) .menu-item.has-submenu {
        flex-wrap: wrap;
    }

    :global(html.layout-mobile) .menu-item-icon {
        width: 22px;
    }

    :global(html.layout-mobile) .submenu {
        position: static;
        width: 100%;
        flex-basis: 100%;
        margin-top: var(--spacing-xs);
        margin-left: 0;
        padding: 0 0 0 var(--spacing-md);
        border: none;
        background-color: transparent;
        box-shadow: none;
        max-height: 260px;
        overflow-y: auto;
        overscroll-behavior: contain;
    }
</style>
