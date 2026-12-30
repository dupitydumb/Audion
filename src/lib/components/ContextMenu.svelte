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
      flipSubmenuLeft = adjustedX + rect.width + 210 > innerWidth;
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
            flipSubmenuLeft = rect.right + 210 > window.innerWidth;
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

    $: hasSubmenu = $contextMenu.items.some((item) => !isSeparator(item) && Boolean(item.submenu));
</script>

<svelte:window on:keydown={handleKeydown} />

{#if $contextMenu.visible}
    <!-- svelte-ignore a11y-click-events-have-key-events -->
    <div
        class="context-menu-backdrop"
        class:mobile-menu-backdrop={$isMobile}
        on:click={() => $isMobile && closeMenu()}
        transition:modalBackdropTransition
        role="presentation"
    >
        {#key $isMobile ? "mobile" : `${$contextMenu.x}-${$contextMenu.y}`}
        <div
            class="context-menu"
            class:mobile-menu-sheet={$isMobile}
            class:scrollable={!$isMobile && !hasSubmenu}
            role="menu"
            tabindex="-1"
            bind:this={menuElement}
            use:sheetDragDismiss={{ enabled: $isMobile, onClose: closeMenu }}
            on:click|stopPropagation
            on:keydown|stopPropagation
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
                    <span class="menu-chevron" aria-hidden="true">
                        <Icon
                            name={$isMobile && activeSubmenu === item.label ? "chevron-down" : "chevron-right"}
                            size={$isMobile ? 18 : 14}
                        />
                    </span>
                    {#if activeSubmenu === item.label}
                        <div
                            class="submenu"
                            class:flip-left={flipSubmenuLeft}
                            class:flip-up={flipSubmenuUp}
                            in:submenuIn
                            out:submenuOut
                        >
                            {#each item.submenu as subitem}
                                {#if subitem.type === 'separator'}
                                    <div class="menu-separator"></div>
                                {:else}
                                    <button
                                        class="menu-item"
                                        class:danger={subitem.danger}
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
    </div>
{/if}

<style>
    .context-menu-backdrop:not(.mobile-menu-backdrop) {
        position: fixed;
        inset: 0;
        pointer-events: none;
        z-index: calc(var(--z-modal, 4000) + 10);
    }

    .context-menu {
        position: fixed;
        pointer-events: auto;
        background-color: color-mix(in srgb, var(--bg-elevated) 92%, transparent);
        backdrop-filter: blur(18px);
        -webkit-backdrop-filter: blur(18px);
        border: 1px solid color-mix(in srgb, var(--border-color) 85%, transparent);
        border-radius: var(--radius-lg, 12px);
        padding: 6px;
        min-width: 196px;
        box-shadow: 0 12px 32px rgba(0, 0, 0, 0.36), 0 2px 8px rgba(0, 0, 0, 0.2);
        z-index: calc(var(--z-modal, 4000) + 10);
        display: flex;
        flex-direction: column;
        transform-origin: top left;
    }

    .context-menu.scrollable {
        max-width: 300px;
        max-height: min(320px, calc(100dvh - 24px));
        overflow-y: auto;
        overscroll-behavior: contain;
    }

    .context-menu.scrollable .menu-item,
    .context-menu.scrollable .menu-separator,
    .submenu .menu-item,
    .submenu .menu-separator {
        flex-shrink: 0;
    }

    .context-menu.scrollable .menu-item-label {
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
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

    .menu-chevron {
        flex-shrink: 0;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        transition: color var(--transition-fast), transform var(--transition-fast);
    }

    .menu-item.has-submenu:hover,
    .menu-item.has-submenu.active {
        background-color: var(--bg-highlight);
    }

    .menu-item.has-submenu.active .menu-chevron {
        color: var(--accent-primary);
        transform: translateX(1px);
    }

    .submenu {
        position: absolute;
        left: calc(100% + 6px);
        top: -6px;
        min-width: 200px;
        max-width: 300px;
        max-height: min(320px, calc(100dvh - 24px));
        overflow-y: auto;
        background-color: color-mix(in srgb, var(--bg-elevated) 94%, transparent);
        backdrop-filter: blur(18px);
        -webkit-backdrop-filter: blur(18px);
        border: 1px solid color-mix(in srgb, var(--border-color) 85%, transparent);
        border-radius: var(--radius-lg, 12px);
        padding: 6px;
        box-shadow: 0 12px 32px rgba(0, 0, 0, 0.36), 0 2px 8px rgba(0, 0, 0, 0.2);
        display: flex;
        flex-direction: column;
    }

    /* Invisible hover bridge across the 6px gap so diagonal pointer travel stays open */
    .submenu::before {
        content: "";
        position: absolute;
        top: 0;
        bottom: 0;
        left: -10px;
        width: 10px;
    }

    .submenu.flip-left {
        left: auto;
        right: calc(100% + 6px);
    }

    .submenu.flip-left::before {
        left: auto;
        right: -10px;
    }

    .submenu.flip-up {
        top: auto;
        bottom: -6px;
    }

    .submenu .menu-item-label {
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    /* ── Mobile (uses shared .mobile-menu-backdrop / .mobile-menu-sheet from app.css) ── */
    :global(html.layout-mobile) .context-menu.mobile-menu-sheet {
        min-width: 0;
        max-width: min(560px, 100%);
        padding: 0 max(var(--spacing-sm), var(--safe-area-right, 0px)) calc(16px + var(--safe-area-bottom, 0px)) max(var(--spacing-sm), var(--safe-area-left, 0px));
    }

    @media (min-width: 768px) and (min-height: 541px) {
        :global(html.layout-mobile) .context-menu.mobile-menu-sheet {
            max-width: min(460px, 100%);
            padding: 0 var(--spacing-sm) 12px;
        }
    }

    @media (orientation: landscape) and (max-height: 540px) {
        :global(html.layout-mobile) .context-menu.mobile-menu-sheet {
            padding: 0 var(--spacing-sm) calc(10px + var(--safe-area-bottom, 0px));
        }

        :global(html.layout-mobile) .menu-item,
        :global(html.layout-mobile) .menu-item.has-submenu {
            min-height: 42px;
            padding: 8px 12px;
            font-size: var(--font-size-base);
        }

        :global(html.layout-mobile) .submenu {
            max-height: 180px;
        }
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

    :global(html.layout-mobile) .menu-item.has-submenu.active {
        background-color: color-mix(in srgb, var(--surface-subtle, var(--bg-surface)) 72%, transparent);
    }

    :global(html.layout-mobile) .menu-item.has-submenu.active .menu-chevron {
        color: var(--accent-primary);
        transform: none;
    }

    :global(html.layout-mobile) .submenu {
        position: static;
        width: auto;
        min-width: 0;
        max-width: none;
        flex-basis: calc(100% - 14px);
        margin: 6px 0 4px 14px;
        padding: 4px 6px;
        border: none;
        border-left: 2px solid color-mix(in srgb, var(--accent-primary) 45%, var(--border-color));
        border-radius: 0 var(--radius-md) var(--radius-md) 0;
        background-color: color-mix(in srgb, var(--bg-surface) 72%, transparent);
        backdrop-filter: none;
        -webkit-backdrop-filter: none;
        box-shadow: none;
        max-height: 260px;
        overflow-y: auto;
        overscroll-behavior: contain;
    }

    :global(html.layout-mobile) .submenu::before {
        content: none;
    }

    :global(html.layout-mobile) .submenu .menu-item-label {
        white-space: normal;
        overflow: visible;
        text-overflow: clip;
    }
</style>
