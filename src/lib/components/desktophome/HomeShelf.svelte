<script lang="ts">
    import { onMount, onDestroy, afterUpdate } from "svelte";
    import Icon from "$lib/components/Icon.svelte";

    export let title: string;
    export let subtitle: string = "";
    export let gap: string = "16px";
    export let showControls: boolean = true;
    export let compact: boolean = false;
    export let sectionId: string = "";

    let trackEl: HTMLDivElement | null = null;
    let prevBtnEl: HTMLButtonElement | null = null;
    let nextBtnEl: HTMLButtonElement | null = null;
    let canScrollPrev = false;
    let canScrollNext = false;
    let settleTimer: ReturnType<typeof setTimeout> | null = null;
    let resizeObserver: ResizeObserver | null = null;
    let boundsRaf: number | null = null;
    let tracksScrollControls = false;

    function scheduleScrollBounds() {
        if (!tracksScrollControls || boundsRaf !== null) return;
        boundsRaf = requestAnimationFrame(() => {
            boundsRaf = null;
            updateScrollBounds();
        });
    }

    function updateScrollBounds() {
        if (!trackEl || !tracksScrollControls) return;
        const maxScroll = Math.max(0, trackEl.scrollWidth - trackEl.clientWidth);
        const prevDisabledBefore = !canScrollPrev;
        const nextDisabledBefore = !canScrollNext;
        canScrollPrev = trackEl.scrollLeft > 4;
        canScrollNext = trackEl.scrollLeft < maxScroll - 4;

        if (
            !prevDisabledBefore &&
            !canScrollPrev &&
            document.activeElement === prevBtnEl &&
            canScrollNext
        ) {
            nextBtnEl?.focus();
        } else if (
            !nextDisabledBefore &&
            !canScrollNext &&
            document.activeElement === nextBtnEl &&
            canScrollPrev
        ) {
            prevBtnEl?.focus();
        }
    }

    function handleScroll() {
        if (!tracksScrollControls || "onscrollend" in window) return;
        if (settleTimer) clearTimeout(settleTimer);
        settleTimer = setTimeout(scheduleScrollBounds, 120);
    }

    function scrollShelf(direction: -1 | 1) {
        if (!trackEl) return;
        const step = Math.max(220, Math.round(trackEl.clientWidth * 0.78));
        const prefersReduced =
            typeof window !== "undefined" &&
            window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
        trackEl.scrollBy({
            left: direction * step,
            behavior: prefersReduced ? "auto" : "smooth",
        });
    }

    onMount(() => {
        tracksScrollControls =
            showControls &&
            typeof window !== "undefined" &&
            !window.matchMedia?.("(pointer: coarse)").matches;
        if (!tracksScrollControls) return;
        scheduleScrollBounds();
        if (trackEl && typeof ResizeObserver !== "undefined") {
            resizeObserver = new ResizeObserver(scheduleScrollBounds);
            resizeObserver.observe(trackEl);
        }
    });

    afterUpdate(() => {
        scheduleScrollBounds();
    });

    onDestroy(() => {
        if (settleTimer) clearTimeout(settleTimer);
        if (boundsRaf !== null) cancelAnimationFrame(boundsRaf);
        resizeObserver?.disconnect();
    });
</script>

<section
    class="home-shelf"
    class:compact
    id={sectionId || undefined}
    aria-roledescription="carousel"
    aria-label={title}
>
    <div class="shelf-header">
        <div class="shelf-title-group">
            <h2 class="shelf-title">{title}</h2>
            {#if subtitle}
                <p class="shelf-subtitle">{subtitle}</p>
            {/if}
        </div>
        <div class="shelf-header-right">
            <slot name="header-action" />
            {#if showControls && (canScrollPrev || canScrollNext)}
                <div class="shelf-controls">
                    <button
                        type="button"
                        class="shelf-nav-btn"
                        bind:this={prevBtnEl}
                        disabled={!canScrollPrev}
                        on:click={() => scrollShelf(-1)}
                        aria-label={`Scroll ${title} left`}
                    >
                        <Icon name="chevron-left" size={16} />
                    </button>
                    <button
                        type="button"
                        class="shelf-nav-btn"
                        bind:this={nextBtnEl}
                        disabled={!canScrollNext}
                        on:click={() => scrollShelf(1)}
                        aria-label={`Scroll ${title} right`}
                    >
                        <Icon name="chevron-right" size={16} />
                    </button>
                </div>
            {/if}
        </div>
    </div>

    <div
        class="shelf-track"
        style="--shelf-gap: {gap};"
        role="group"
        aria-label={title}
        bind:this={trackEl}
        on:scroll={handleScroll}
        on:scrollend={updateScrollBounds}
    >
        <slot />
    </div>
</section>

<style>
    .home-shelf {
        display: flex;
        flex-direction: column;
        gap: 14px;
        min-inline-size: 0;
    }

    .shelf-header {
        display: flex;
        align-items: flex-end;
        justify-content: space-between;
        gap: 12px;
        min-inline-size: 0;
    }

    .shelf-title-group {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-inline-size: 0;
    }

    .shelf-title {
        margin: 0;
        font-size: clamp(1.15rem, 0.95rem + 0.5vw, 1.375rem);
        font-weight: var(--font-weight-bold, 700);
        letter-spacing: -0.015em;
        color: var(--text-primary);
        text-wrap: balance;
    }

    .home-shelf.compact .shelf-title {
        font-size: 1.25rem;
        letter-spacing: -0.02em;
    }

    :global(html.layout-tv) .home-shelf.compact .shelf-title {
        font-size: 1.4rem;
    }

    .shelf-subtitle {
        margin: 0;
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
        text-wrap: pretty;
    }

    .shelf-header-right {
        display: inline-flex;
        align-items: center;
        gap: 10px;
        flex-shrink: 0;
    }

    .shelf-controls {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        flex-shrink: 0;
    }

    .shelf-nav-btn {
        width: 28px;
        height: 28px;
        min-width: 28px;
        min-height: 28px;
        border-radius: var(--radius-full);
        border: 1px solid var(--border-subtle, var(--border-color));
        background: var(--bg-surface);
        color: var(--text-primary);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        touch-action: manipulation;
        transition: background-color var(--transition-fast), border-color var(--transition-fast);
    }

    .shelf-nav-btn:hover:not(:disabled) {
        background: var(--bg-highlight);
        border-color: var(--text-subdued);
    }

    .shelf-nav-btn:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    .shelf-nav-btn:disabled {
        opacity: 0.35;
        cursor: default;
    }

    .shelf-track {
        display: flex;
        align-items: stretch;
        gap: var(--shelf-gap, 16px);
        overflow-x: auto;
        overscroll-behavior-x: contain;
        scroll-snap-type: x proximity;
        padding-block: 2px 8px;
        scrollbar-width: none;
        -webkit-overflow-scrolling: touch;
    }

    .shelf-track::-webkit-scrollbar {
        display: none;
    }

    @media (prefers-reduced-motion: no-preference) {
        .shelf-track {
            scroll-behavior: smooth;
        }
    }

    @media (hover: hover) and (pointer: fine) {
        .shelf-track {
            scrollbar-width: thin;
            scrollbar-color: transparent transparent;
        }

        .home-shelf:hover .shelf-track {
            scrollbar-color: var(--bg-highlight) transparent;
        }
    }

    @media (pointer: coarse) {
        .shelf-header-right {
        display: inline-flex;
        align-items: center;
        gap: 10px;
        flex-shrink: 0;
    }

    .shelf-controls {
            display: none;
        }
    }
</style>
