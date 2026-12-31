<script lang="ts">
    import { _ } from "svelte-i18n";
    import { mobileSearchOpen, isWideMobile, isTV } from "$lib/stores/mobile";
    import {
        currentView,
        goToHome,
        goToLibraryAll,
        goToTracks,
        goToAlbums,
        goToArtists,
        goToPlaylists,
        goToPlugins,
        goToDiscover,
    } from "$lib/stores/view";
    import { clearSearch } from "$lib/stores/search";
    import { currentTrack } from "$lib/stores/player";
    import { uiSlotManager } from "$lib/plugins/ui-slots";
    import { onMount, tick } from "svelte";
    import { hapticSelection } from "$lib/utils/haptics";
    import Icon from "$lib/components/Icon.svelte";

    type MobileTab = "home" | "library" | "discover" | "plugins";

    let navEl: HTMLElement | null = null;
    let pluginSlot: HTMLDivElement;
    let pillStyle = "";

    // Track which library sub-view was last active
    let lastLibraryView: "library-all" | "tracks" | "albums" | "artists" | "playlists" =
        "library-all";

    $: {
        const type = $currentView.type;
        if (
            type === "library-all" ||
            type === "tracks" ||
            type === "albums" ||
            type === "artists" ||
            type === "playlists"
        ) {
            lastLibraryView = type as typeof lastLibraryView;
        }
    }

    // Derive active tab from current state
    $: activeTab = deriveActiveTab($currentView.type);
    $: activeTabIndex = activeTab === "home" ? 0 : activeTab === "library" ? 1 : activeTab === "discover" ? 2 : activeTab === "plugins" ? 3 : -1;

    function deriveActiveTab(viewType: string): MobileTab | null {
        if (viewType === "home") return "home";
        if (
            viewType === "discover" ||
            viewType === "listenbrainz" ||
            viewType === "daily-mix-detail"
        ) {
            return "discover";
        }
        if (viewType === "plugins") return "plugins";
        if (viewType === "settings") return null;
        if (
            viewType === "library-all" ||
            viewType === "tracks" ||
            viewType === "tracks-multiselect" ||
            viewType === "albums" ||
            viewType === "album-detail" ||
            viewType === "artists" ||
            viewType === "artist-detail" ||
            viewType === "playlists" ||
            viewType === "playlist-detail" ||
            viewType === "liked-songs" ||
            viewType === "subsonic" ||
            viewType === "subsonic-album" ||
            viewType === "subsonic-artist"
        ) {
            return "library";
        }
        return null;
    }

    function scrollActiveViewToTop() {
        if (typeof document === "undefined") return;
        const candidates = document.querySelectorAll<HTMLElement>(
            ".mobile-home, .library-all, .view-content, .track-list-container, .app-content.mobile, .discover-panel-scroll, .daily-mix-detail"
        );
        for (const el of candidates) {
            if (el.scrollTop > 0) {
                el.scrollTo({ top: 0, behavior: "smooth" });
            }
        }
    }

    function updatePillBounds() {
        if (!navEl || activeTabIndex < 0) {
            pillStyle = "";
            return;
        }
        const activeBtn = navEl.querySelector<HTMLElement>("button.nav-item.active");
        if (!activeBtn) {
            pillStyle = "";
            return;
        }
        const isRail = $isWideMobile || $isTV;
        if (isRail) {
            pillStyle = `transform: translate3d(8px, ${activeBtn.offsetTop}px, 0); width: calc(100% - 16px); height: ${activeBtn.offsetHeight}px;`;
        } else {
            pillStyle = `transform: translate3d(${activeBtn.offsetLeft}px, 0, 0); width: ${activeBtn.offsetWidth}px; height: 3px;`;
        }
    }

    $: {
        void activeTabIndex;
        void $isWideMobile;
        void $isTV;
        void tick().then(updatePillBounds);
    }

    function handleTabClick(tab: MobileTab) {
        hapticSelection();

        // Active-tab re-tap shortcut: pop nested view to tab root, or scroll to top
        if (activeTab === tab && !$mobileSearchOpen) {
            if (tab === "library" && $currentView.type !== "library-all") {
                lastLibraryView = "library-all";
                goToLibraryAll();
                return;
            }
            scrollActiveViewToTop();
            return;
        }

        // Close search when switching tabs
        mobileSearchOpen.set(false);
        clearSearch();

        switch (tab) {
            case "home":
                goToHome();
                break;
            case "library":
                // Return to last active library sub-view
                switch (lastLibraryView) {
                    case "library-all":
                        goToLibraryAll();
                        break;
                    case "albums":
                        goToAlbums();
                        break;
                    case "artists":
                        goToArtists();
                        break;
                    case "playlists":
                        goToPlaylists();
                        break;
                    default:
                        goToTracks();
                        break;
                }
                break;
            case "plugins":
                goToPlugins();
                break;
            case "discover":
                goToDiscover();
                break;
        }
    }

    function handleNavKeydown(e: KeyboardEvent) {
        const isRail = $isWideMobile || $isTV;
        const prevKey = isRail ? "ArrowUp" : "ArrowLeft";
        const nextKey = isRail ? "ArrowDown" : "ArrowRight";
        if (e.key !== prevKey && e.key !== nextKey) return;
        const nav = e.currentTarget as HTMLElement | null;
        if (!nav) return;
        const buttons = Array.from(nav.querySelectorAll<HTMLButtonElement>("button.nav-item"));
        const currentIndex = buttons.indexOf(document.activeElement as HTMLButtonElement);
        if (currentIndex === -1) return;
        e.preventDefault();
        const delta = e.key === nextKey ? 1 : -1;
        const nextIndex = (currentIndex + delta + buttons.length) % buttons.length;
        buttons[nextIndex]?.focus();
    }

    onMount(() => {
        if (pluginSlot) {
            uiSlotManager.registerContainer("mobile:bottomnav", pluginSlot);
        }
        updatePillBounds();
        const resizeObs = typeof ResizeObserver !== "undefined" ? new ResizeObserver(updatePillBounds) : null;
        if (navEl && resizeObs) resizeObs.observe(navEl);
        const mutationObs = typeof MutationObserver !== "undefined" && pluginSlot
            ? new MutationObserver(updatePillBounds)
            : null;
        if (pluginSlot && mutationObs) {
            mutationObs.observe(pluginSlot, { childList: true, attributes: true });
        }
        return () => {
            resizeObs?.disconnect();
            mutationObs?.disconnect();
            uiSlotManager.unregisterContainer("mobile:bottomnav");
        };
    });
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<nav
    class="bottom-nav"
    aria-label="Primary navigation"
    class:has-player={!!$currentTrack}
    bind:this={navEl}
    style="--active-tab-idx: {activeTabIndex};"
    on:keydown={handleNavKeydown}
>
    {#if activeTabIndex >= 0}
        <div class="active-pill-slider" style={pillStyle} aria-hidden="true"></div>
    {/if}
    <button
        type="button"
        class="nav-item"
        class:active={activeTab === "home"}
        aria-current={activeTab === "home" ? "page" : undefined}
        on:click={() => handleTabClick("home")}
    >
        <Icon name="home" size={24} className="nav-icon" />
        <span>{$_('sidebar.home')}</span>
    </button>

    <button
        type="button"
        class="nav-item"
        class:active={activeTab === "library"}
        aria-current={activeTab === "library" ? "page" : undefined}
        on:click={() => handleTabClick("library")}
    >
        <Icon name="library" size={24} className="nav-icon" />
        <span>{$_('sidebar.library')}</span>
    </button>

    <button
        type="button"
        class="nav-item"
        class:active={activeTab === "discover"}
        aria-current={activeTab === "discover" ? "page" : undefined}
        on:click={() => handleTabClick("discover")}
    >
        <Icon name="compass" size={24} className="nav-icon" />
        <span>{$_('sidebar.discover')}</span>
    </button>

    <button
        type="button"
        class="nav-item"
        class:active={activeTab === "plugins"}
        aria-current={activeTab === "plugins" ? "page" : undefined}
        on:click={() => handleTabClick("plugins")}
    >
        <Icon name="plugin" size={24} className="nav-icon" />
        <span>{$_('sidebar.plugins')}</span>
    </button>

    <!-- Plugin slot for bottom nav extensions -->
    <div class="plugin-slot" bind:this={pluginSlot}></div>
</nav>

<style>
    .bottom-nav {
        position: fixed;
        bottom: 0;
        left: 0;
        right: 0;
        width: 100%;
        height: calc(var(--mobile-nav-height, 56px) + var(--safe-area-bottom, 0px));
        background: var(--chrome-surface, color-mix(in srgb, var(--bg-base) 88%, transparent));
        backdrop-filter: var(--chrome-blur, blur(20px) saturate(165%));
        -webkit-backdrop-filter: var(--chrome-blur, blur(20px) saturate(165%));
        border-top: 1px solid var(--chrome-border-top, var(--border-subtle));
        box-shadow: var(--chrome-shadow, var(--shadow-md));
        display: flex;
        justify-content: stretch;
        align-items: flex-start;
        padding-top: 4px;
        padding-left: var(--tv-overscan-x, var(--safe-area-left, 0px));
        padding-right: var(--tv-overscan-x, var(--safe-area-right, 0px));
        padding-bottom: var(--safe-area-bottom, 0px);
        z-index: var(--z-bottom-nav, 1000);
        -webkit-tap-highlight-color: transparent;
        user-select: none;
    }

    .active-pill-slider {
        position: absolute;
        top: 0;
        left: 0;
        width: calc((100% - var(--tv-overscan-x, var(--safe-area-left, 0px)) - var(--tv-overscan-x, var(--safe-area-right, 0px))) / 4);
        height: 3px;
        display: flex;
        justify-content: center;
        align-items: flex-start;
        z-index: 2;
        pointer-events: none;
        transform: translate3d(calc(var(--active-tab-idx, 0) * 100%), 0, 0);
        transition: transform 0.30s var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1));
    }

    :global(html.layout-wide-mobile) .bottom-nav,
    :global(html.layout-tv) .bottom-nav {
        top: 0;
        left: 0;
        right: auto;
        bottom: 0;
        width: var(--mobile-rail-width, 88px);
        height: auto;
        flex-direction: column;
        justify-content: flex-start;
        align-items: stretch;
        gap: 12px;
        padding-top: calc(var(--spacing-lg, 24px) + var(--safe-area-top, 0px));
        padding-left: var(--safe-area-left, 0px);
        padding-right: 0;
        padding-bottom: calc(var(--spacing-md, 16px) + var(--safe-area-bottom, 0px));
        border-top: none;
        border-right: 1px solid var(--border-subtle);
        border-radius: 0;
    }

    :global(html.layout-tv) .bottom-nav {
        width: var(--mobile-rail-width, 96px);
    }

    :global(html.layout-wide-mobile) .bottom-nav.has-player,
    :global(html.layout-tv) .bottom-nav.has-player {
        bottom: calc(var(--wide-player-height, 80px) + var(--safe-area-bottom, 0px));
    }

    :global(html.layout-tv) .bottom-nav.has-player {
        bottom: calc(var(--wide-player-height, 88px) + var(--safe-area-bottom, 0px));
    }

    :global(html.layout-wide-mobile) .active-pill-slider,
    :global(html.layout-tv) .active-pill-slider {
        top: 0;
        left: 0;
        width: calc(100% - 16px);
        height: 56px;
    }

    :global(html.layout-wide-mobile) .active-pill-slider::after,
    :global(html.layout-tv) .active-pill-slider::after {
        width: 100%;
        height: 100%;
        border-radius: var(--radius-md, 10px);
        background: color-mix(in srgb, var(--accent-primary) 14%, transparent);
        box-shadow: none;
    }

    :global(html.layout-wide-mobile) .nav-item,
    :global(html.layout-tv) .nav-item {
        flex: 0 0 56px;
        width: 100%;
        height: 56px;
        min-height: 56px;
        padding: 6px 8px;
        gap: 4px;
        z-index: 1;
    }

    .active-pill-slider::after {
        content: "";
        width: 28px;
        height: 3px;
        background: var(--accent-primary);
        border-radius: 0 0 9999px 9999px;
        box-shadow: 0 2px 10px color-mix(in srgb, var(--accent-primary) 55%, transparent);
    }

    @media (prefers-reduced-motion: reduce) {
        .active-pill-slider {
            transition: none !important;
        }
    }

    .nav-item {
        position: relative;
        flex: 1 1 0;
        min-width: 0;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        text-align: center;
        font-size: var(--font-size-xs, 12px);
        font-weight: var(--font-weight-medium);
        gap: 3px;
        padding: 4px 6px;
        border-radius: var(--radius-sm);
        transition: transform 140ms cubic-bezier(0.34, 1.56, 0.64, 1), color 150ms ease;
        background: none;
        border: none;
        cursor: pointer;
        min-height: 48px;
        -webkit-tap-highlight-color: transparent;
    }

    .nav-item span {
        display: block;
        max-width: 100%;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        line-height: 1.2;
    }

    .nav-item:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: -2px;
        color: var(--text-primary);
    }

    .nav-item:active {
        transform: scale(0.90);
    }

    .nav-item.active {
        color: var(--accent-primary);
        font-weight: var(--font-weight-semibold);
    }

    .nav-item.active :global(.nav-icon) {
        color: var(--accent-primary);
    }

    .bottom-nav :global(.nav-icon) {
        display: block;
        width: 24px;
        height: 24px;
    }

    .plugin-slot {
        display: none; /* Hidden by default, plugins can override */
    }
</style>
