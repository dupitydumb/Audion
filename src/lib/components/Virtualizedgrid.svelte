<script lang="ts" generics="T">
    import { onMount, onDestroy, tick } from 'svelte';
    import { longpress } from '$lib/actions/longpress';
    import { isMobile, screenTier } from '$lib/stores/mobile';
    import { theme } from '$lib/stores/theme';
    import Icon from '$lib/components/Icon.svelte';
    import SkeletonCard from '$lib/components/common/SkeletonCard.svelte';

    // Generic type T
    type Item = T;

    // Props
    export let items: Item[] = [];
    export let loading: boolean = false;
    export let skeletonCount: number = 12;
    export let skeletonVariant: 'square' | 'round' = 'square';
    export let getItemKey: (item: Item) => string | number = (item: any) => item.id;
    export let onItemClick: ((item: Item, event: MouseEvent) => void) | undefined = undefined;
    export let onItemContextMenu: ((item: Item, event: MouseEvent) => void) | undefined = undefined;
    export let emptyStateConfig: {
        icon: string;
        title: string;
        description: string;
        actionLabel?: string;
        onAction?: () => void;
    } | undefined = undefined;

    // Virtual scrolling configuration
    export let cardWidthDesktop = 180;
    export let cardWidthMobile = 150;
    export let gridGapDesktop = 24;
    export let gridGapMobile = 12;
    export let cardHeightDesktop = 260;
    export let cardHeightMobile = 210;
    export let overscan = 2;
    export let padding = 'var(--spacing-md)';
    // Force a fixed column count when containerWidth < columnsBreakpoint (0 = disabled)
    export let columnsBreakpoint = 0;
    export let columnsBelow = 2;

    // Infinite scroll
    export let onLoadMore: (() => Promise<boolean>) | undefined = undefined;
    export let hasMore = true;

    // Scroll Memory
    export let initialScrollTop = 0;
    export let currentScrollTop = 0; // bind:currentScrollTop
    export let externalScroll = false;

    let scrollRestored = false;

    // Responsive values
    let containerWidth = 800;
    let containerHeight = 600;
    let scrollTop = 0;
    let containerElement: HTMLDivElement;
    let scrollParent: HTMLElement | null = null;

    $: isMobileView = $isMobile || $screenTier === 'compact-phone' || $screenTier === 'phone' || (containerWidth > 0 && containerWidth < 600);
    $: densityFactor =
        $theme.surface?.gridDensity === 'compact'
            ? 0.82
            : $theme.surface?.gridDensity === 'large'
              ? 1.24
              : 1;
    $: gapFactor =
        $theme.surface?.gridDensity === 'compact'
            ? 0.78
            : $theme.surface?.gridDensity === 'large'
              ? 1.15
              : 1;
    $: cardWidth = Math.max(96, Math.round((isMobileView ? cardWidthMobile : cardWidthDesktop) * densityFactor));
    $: gridGap = Math.max(8, Math.round((isMobileView ? gridGapMobile : gridGapDesktop) * gapFactor));
    $: cardHeight = Math.max(150, Math.round((isMobileView ? cardHeightMobile : cardHeightDesktop) * (densityFactor > 1 ? 1.12 : densityFactor < 1 ? 0.9 : 1)));

    // Validate dimensions
    $: {
        if (cardHeight <= 0) console.error('[VirtualizedGrid] Invalid cardHeight:', cardHeight);
        if (cardWidth <= 0) console.error('[VirtualizedGrid] Invalid cardWidth:', cardWidth);
        if (containerWidth <= 0 || containerHeight <= 0)
            console.error('[VirtualizedGrid] Invalid container dimensions:', { containerWidth, containerHeight });
    }

    // Calculate columns based on container width & grid density preference
    $: autoColumns = Math.max(1, Math.floor((containerWidth + gridGap) / (cardWidth + gridGap)));
    $: effectiveBreakpoint = columnsBreakpoint > 0 ? columnsBreakpoint : ($isMobile ? 600 : 0);
    $: mobileDensityCols =
        $theme.surface?.gridDensity === 'compact'
            ? ($screenTier === 'compact-phone' ? 2 : 3)
            : $theme.surface?.gridDensity === 'large'
              ? 2
              : 2;
    $: effectiveColumnsBelow = columnsBreakpoint > 0 ? columnsBelow : mobileDensityCols;
    $: columns = (effectiveBreakpoint > 0 && containerWidth < effectiveBreakpoint) ? effectiveColumnsBelow : autoColumns;

    // Dynamic width of cards to fit cleanly on whole pixels without subpixel blur
    $: dynamicCardWidth = columns > 0 ? Math.floor((containerWidth - (columns - 1) * gridGap) / columns) : cardWidth;

    // Dynamically scale card height so 1:1 square cover + meta labels stay proportional
    $: dynamicCardHeight = Math.max(cardHeight, Math.round(dynamicCardWidth + (isMobileView ? 60 : 76)));

    // Each row is dynamicCardHeight + gridGap
    $: ROW_HEIGHT = dynamicCardHeight > 0 ? dynamicCardHeight + gridGap : 1;

    // Group items into rows
    type ItemRow = {
        rowIndex: number;
        items: Item[];
    };

    // index map
    let itemIndexMap = new Map<string, number>();
    let lastItemsReference: Item[] | undefined = undefined;
    
    $: {
        // Only rebuild if items reference actually changed
        if (items !== lastItemsReference) {
            lastItemsReference = items;
            const newMap = new Map<string, number>();

            for (let i = 0; i < items.length; i++) {
                try {
                    newMap.set(String(getItemKey(items[i])), i);
                } catch (err) {
                    console.error('[VirtualizedGrid] getItemKey failed at index', i, err);
                    newMap.set(`fallback-${i}`, i);
                }
            }
            
            itemIndexMap = newMap;
        }
    }

    let virtualScrollState = {
        totalHeight: 0,
        startRow: 0,
        endRow: 0,
        offsetY: 0,
        visibleRows: [] as any[],
    };

    let visibleItems: { item: T; index: number; key: string | number }[] = [];

    // virtual scrolling
    $: {
        const totalRows = Math.ceil(items.length / columns);
        const totalHeight = totalRows * ROW_HEIGHT;
        
        const startRow = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - overscan);
        const endRow = Math.min(totalRows, Math.ceil((scrollTop + containerHeight) / ROW_HEIGHT) + overscan);
        
        const startIndex = startRow * columns;
        const endIndex = Math.min(items.length, endRow * columns);
        
        const list: typeof visibleItems = [];
        for (let i = startIndex; i < endIndex; i++) {
            const item = items[i];
            if (item) {
                list.push({
                    item,
                    index: i,
                    key: getItemKey(item),
                });
            }
        }
        visibleItems = list;
        virtualScrollState = { totalHeight, startRow, endRow, offsetY: 0, visibleRows: [] };
    }

    // Shared event delegation (one listener for the whole grid)
    function resolveItem(e: MouseEvent): Item | null {
        let el = e.target as HTMLElement | null;
        while (el && el !== containerElement) {
            const idxAttr = el.getAttribute('data-item-index');
            if (idxAttr !== null) {
                const idx = Number(idxAttr);
                if (Number.isInteger(idx) && idx >= 0 && idx < items.length) {
                    return items[idx] ?? null;
                }
            }
            const key = el.getAttribute('data-item-key');
            if (key !== null) {
                const idx = itemIndexMap.get(key);
                if (idx !== undefined) return items[idx] ?? null;
                console.warn('[VirtualizedGrid] Key not found in index map:', key);
                return null;
            }
            el = el.parentElement;
        }
        return null;
    }

    function handleBodyClick(e: MouseEvent) {
        if (!onItemClick) return;
        const item = resolveItem(e);
        if (item) {
            try { onItemClick(item, e); }
            catch (err) { console.error('[VirtualizedGrid] onItemClick error:', err); }
        }
    }

    function handleBodyContextMenu(e: MouseEvent) {
        if (!onItemContextMenu) return;
        const item = resolveItem(e);
        if (item) {
            e.preventDefault();
            try { onItemContextMenu(item, e); }
            catch (err) { console.error('[VirtualizedGrid] onItemContextMenu error:', err); }
        }
    }

    function handleBodyLongPress({
        clientX,
        clientY,
        target,
    }: {
        clientX: number;
        clientY: number;
        target: EventTarget | null;
    }) {
        if (!onItemContextMenu) return;
        const el = target instanceof HTMLElement ? target : null;
        if (!el) return;
        const item = resolveItem({ target: el } as unknown as MouseEvent);
        if (item) {
            const syntheticEvent = new MouseEvent('contextmenu', {
                clientX,
                clientY,
                bubbles: true,
                cancelable: true,
            });
            try { onItemContextMenu(item, syntheticEvent); }
            catch (err) { console.error('[VirtualizedGrid] onItemContextMenu longpress error:', err); }
        }
    }

    function handleScroll(e: Event) {
        if (externalScroll) return;
        scrollTop = (e.target as HTMLElement).scrollTop;
        currentScrollTop = scrollTop;
    }

    function findScrollParent(el: HTMLElement | null): HTMLElement | null {
        let cur = el?.parentElement ?? null;
        while (cur) {
            const style = window.getComputedStyle(cur);
            if (style.overflowY === 'auto' || style.overflowY === 'scroll') {
                return cur;
            }
            cur = cur.parentElement;
        }
        return null;
    }

    let externalMetricsRaf: number | null = null;
    function scheduleExternalMetrics() {
        if (externalMetricsRaf !== null) return;
        externalMetricsRaf = requestAnimationFrame(() => {
            externalMetricsRaf = null;
            updateExternalMetrics();
        });
    }

    function updateExternalMetrics() {
        if (!externalScroll || !containerElement) return;
        if (!scrollParent) {
            scrollParent = findScrollParent(containerElement);
        }
        if (!scrollParent) {
            containerHeight = containerElement.clientHeight || window.innerHeight;
            scrollTop = 0;
            return;
        }
        const parentRect = scrollParent.getBoundingClientRect();
        const bodyRect = containerElement.getBoundingClientRect();
        const visibleTop = Math.max(0, parentRect.top - bodyRect.top);
        const visibleBottom = Math.max(0, Math.min(bodyRect.height, parentRect.bottom - bodyRect.top));
        scrollTop = visibleTop;
        containerHeight = Math.max(0, visibleBottom - visibleTop);
        currentScrollTop = scrollParent.scrollTop;
    }

    $: if (externalScroll && items.length >= 0) {
        tick().then(updateExternalMetrics);
    }

    // Infinite scroll
    let isLoadingMore = false;

    async function loadMoreIfNeeded() {
        if (!onLoadMore || isLoadingMore || !hasMore) return;
        if (scrollTop + containerHeight < virtualScrollState.totalHeight * 0.8) return;
        isLoadingMore = true;
        try {
            hasMore = await onLoadMore();
        } catch (err) {
            console.error('[VirtualizedGrid] loadMore error:', err);
        } finally {
            isLoadingMore = false;
        }
    }

    $: if (scrollTop > 0) loadMoreIfNeeded();

    // ResizeObserver
    let resizeObserver: ResizeObserver | undefined;

    let allowStagger = true;
    let staggerTimer: ReturnType<typeof setTimeout> | null = null;

    onMount(() => {
        staggerTimer = setTimeout(() => {
            allowStagger = false;
        }, 550);
        if (!containerElement) return;

        const update = () => {
            if (!containerElement) return;
            const style = window.getComputedStyle(containerElement);
            const paddingLeft = style ? parseFloat(style.paddingLeft) || 0 : 0;
            const paddingRight = style ? parseFloat(style.paddingRight) || 0 : 0;
            containerWidth = Math.max(0, containerElement.clientWidth - paddingLeft - paddingRight);
            if (externalScroll) {
                updateExternalMetrics();
            } else {
                containerHeight = Math.max(0, containerElement.clientHeight);
            }
        };

        if (externalScroll) {
            scrollParent = findScrollParent(containerElement);
            scrollParent?.addEventListener('scroll', scheduleExternalMetrics, { passive: true });
        }

        update();

        if (initialScrollTop > 0) {
            if (externalScroll && scrollParent) {
                scrollParent.scrollTop = initialScrollTop;
                updateExternalMetrics();
            } else {
                containerElement.scrollTop = initialScrollTop;
            }
        }
        scrollRestored = true;

        if (typeof ResizeObserver !== 'undefined') {
            resizeObserver = new ResizeObserver(update);
            resizeObserver.observe(containerElement);
            if (externalScroll && scrollParent) {
                resizeObserver.observe(scrollParent);
            }
        } else {
            window.addEventListener('resize', update);
            return () => window.removeEventListener('resize', update);
        }
    });

    onDestroy(() => {
        scrollParent?.removeEventListener('scroll', scheduleExternalMetrics);
        if (externalMetricsRaf !== null) { cancelAnimationFrame(externalMetricsRaf); externalMetricsRaf = null; }
        scrollParent = null;
        if (staggerTimer) { clearTimeout(staggerTimer); staggerTimer = null; }
        resizeObserver?.disconnect();
        resizeObserver = undefined;
        itemIndexMap.clear();
        containerElement = undefined as any;
    });
</script>

{#if loading}
    <div
        class="virtualized-grid-container skeleton-grid-container"
        style="padding: {padding};"
    >
        <div
            class="skeleton-grid-layout"
            style="
                display: grid;
                grid-template-columns: repeat({columns}, 1fr);
                gap: {gridGap}px;
                width: 100%;
            "
        >
            {#each Array(skeletonCount) as _}
                <div style="height: {dynamicCardHeight}px;">
                    <SkeletonCard variant={skeletonVariant} />
                </div>
            {/each}
        </div>
    </div>
{:else if items.length > 0}
    <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
    <div
        class="virtualized-grid-container"
        class:external-scroll={externalScroll}
        style="padding: {padding}; visibility: {scrollRestored || initialScrollTop === 0 ? 'visible' : 'hidden'};"
        on:scroll={handleScroll}
        on:click={handleBodyClick}
        on:contextmenu={handleBodyContextMenu}
        use:longpress={{ onLongPress: handleBodyLongPress }}
        bind:this={containerElement}
    >
        <div
            class="virtual-spacer"
            style="height: {virtualScrollState.totalHeight}px;"
        >
            <div class="virtual-content">
                {#each visibleItems as {item, index, key} (`${key}-${index}`)}
                    {@const row = Math.floor(index / columns)}
                    {@const col = index % columns}
                    {@const top = Math.round(row * ROW_HEIGHT)}
                    {@const left = Math.round(col * (dynamicCardWidth + gridGap))}
                    <div
                        class="grid-card"
                        data-item-key={key}
                        data-item-index={index}
                        style="
                            position: absolute;
                            top: 0;
                            left: 0;
                            width: {dynamicCardWidth}px;
                            height: {dynamicCardHeight}px;
                            transform: translate3d({left}px, {top}px, 0);
                            --stagger-delay: {Math.min((row + col) * 32, 240)}ms;
                        "
                    >
                        <div class="grid-card-inner" class:stagger-enter={allowStagger && index < 12}>
                            <slot {item} />
                        </div>
                    </div>
                {/each}
            </div>
        </div>
    </div>
{:else if emptyStateConfig}
    <div class="empty-state">
        {#if emptyStateConfig.icon && emptyStateConfig.icon.includes('<svg')}
            {@html emptyStateConfig.icon}
        {:else if emptyStateConfig.icon}
            <Icon name={emptyStateConfig.icon} size={48} />
        {/if}
        <h3>{emptyStateConfig.title}</h3>
        <p>{emptyStateConfig.description}</p>
        {#if emptyStateConfig.actionLabel && emptyStateConfig.onAction}
            <button type="button" class="empty-action" on:click={emptyStateConfig.onAction}>
                {emptyStateConfig.actionLabel}
            </button>
        {/if}
    </div>
{/if}

<style>
    .virtualized-grid-container {
        height: 100%;
        overflow-y: auto;
        overflow-x: hidden;
        position: relative;
        scroll-behavior: auto;
        -webkit-overflow-scrolling: touch;
        overscroll-behavior-y: contain;
        -webkit-touch-callout: none;
    }

    .virtualized-grid-container.external-scroll {
        height: auto;
        overflow: visible;
    }

    .skeleton-grid-container {
        overflow: hidden;
    }

    .virtual-spacer {
        position: relative;
        width: 100%;
    }

    .virtual-content {
        position: absolute;
        top: 0;
        left: 0;
        right: 0;
    }

    .grid-card {
        cursor: pointer;
        box-sizing: border-box;
        overflow: visible;
        display: flex;
        flex-direction: column;
        will-change: transform;
    }

    .grid-card-inner {
        width: 100%;
        height: 100%;
        display: flex;
        flex-direction: column;
    }

    .grid-card-inner.stagger-enter {
        animation: cardWaveIn 0.36s var(--ease-spring-smooth, cubic-bezier(0.16, 1, 0.3, 1)) both;
        animation-delay: var(--stagger-delay, 0ms);
    }

    @keyframes cardWaveIn {
        from {
            opacity: 0;
            transform: translate3d(0, 16px, 0) scale(0.97);
        }
        to {
            opacity: 1;
            transform: translate3d(0, 0, 0) scale(1);
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .grid-card-inner.stagger-enter {
            animation: none !important;
        }
    }

    .empty-state {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        padding: var(--spacing-xl);
        color: var(--text-subdued);
        text-align: center;
        gap: var(--spacing-sm);
        height: 100%;
    }

    .empty-state h3 {
        font-size: 1.25rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .empty-state p {
        font-size: var(--font-size-base);
    }

    .empty-state :global(svg) {
        width: 48px;
        height: 48px;
        fill: currentColor;
    }

    .empty-action {
        margin-top: var(--spacing-sm);
        min-height: 44px;
        padding: var(--spacing-sm) var(--spacing-lg);
        border-radius: var(--radius-full);
        background: var(--accent-primary);
        color: var(--text-on-accent, #000000);
        font-weight: var(--font-weight-semibold);
        font-size: var(--font-size-base);
        border: none;
        cursor: pointer;
        transition: transform var(--transition-fast), opacity var(--transition-fast);
    }

    .empty-action:active {
        transform: scale(0.97);
    }
</style>