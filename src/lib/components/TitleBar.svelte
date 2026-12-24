<script lang="ts">
    import { focusOnMount } from "$lib/actions/focusOnMount";
    import { _ } from "svelte-i18n";
    import { onMount } from "svelte";
    import { getCurrentWindow } from "@tauri-apps/api/window";
    import { listen } from "@tauri-apps/api/event";
    import { goBack, goForward, navigationHistory } from "$lib/stores/view";
    import {
        searchQuery,
        clearSearch,
        clearSuspendedSearch,
        searchResults,
        SEARCH_LIMIT,
        addQueryToHistory,
        searchHistory,
    } from "$lib/stores/search";
    import SearchHistoryDropdown from "./SearchHistoryDropdown.svelte";
    import { useDesktopTitleBar, toggleMobileSidebar } from "$lib/stores/mobile";
    import { appSettings } from "$lib/stores/settings";
    import MenuBar from "./MenuBar.svelte";
    import Breadcrumbs from "./Breadcrumbs.svelte";
    import Icon from "$lib/components/Icon.svelte";
    import { iconPopTransition } from "$lib/motion";

    const appWindow = getCurrentWindow();
    let isMaximized = false;
    let unlistenQuit: (() => void) | null = null;

    function minimize() {
        appWindow.minimize();
    }

    function minimizeToTray() {
        appWindow.hide();
    }

    async function toggleMaximize() {
        await appWindow.toggleMaximize();
        isMaximized = await appWindow.isMaximized();
    }

    function close() {
        if ($appSettings.closeToTray) {
            appWindow.hide();
        } else {
            appWindow.close();
        }
    }

    let searchInput = "";
    let searchInputEl: HTMLInputElement;
    let searchHistoryRef: SearchHistoryDropdown | null = null;
    let searchFocused = false;
    $: showHistory = searchFocused && $searchQuery.trim() === "" && $searchHistory.length > 0;

    let canGoBack = false;
    let canGoForward = false;
    let mobileSearchOpen = false;

    function handleSearchInput(e: Event) {
        const target = e.target as HTMLInputElement;
        searchInput = target.value;
        searchQuery.set(searchInput);
    }

    function handleClearSearch() {
        searchInput = "";
        clearSuspendedSearch();
        clearSearch();
        searchInputEl?.focus();
    }

    function handleSearchCommit() {
        const q = searchInput.trim();
        if (q) addQueryToHistory(q);
    }

    function handleKeydown(e: KeyboardEvent) {
        if (showHistory && searchHistoryRef?.handleInputKeydown(e)) {
            return;
        }
        if (e.key === "Escape") {
            handleClearSearch();
            searchInputEl?.blur();
        }
        if (e.key === "Enter") handleSearchCommit();
    }

    function handleGlobalKeydown(e: KeyboardEvent) {
        // Ignore if active element is an input or textarea (except for specific shortcuts)
        const tagName = document.activeElement?.tagName.toLowerCase();
        const isInput = tagName === "input" || tagName === "textarea";

        if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
            e.preventDefault();
            searchInputEl?.focus();
            searchInputEl?.select();
        }

        if (e.altKey && e.key === "ArrowLeft") {
            e.preventDefault();
            goBack();
        }

        if (e.altKey && e.key === "ArrowRight") {
            e.preventDefault();
            goForward();
        }
    }

    onMount(() => {
        // Initial maximize state
        appWindow.isMaximized().then((m) => (isMaximized = m));

        // MPRIS/macOS quit event from smtc.rs=> route through close so
        // closeToTray preference is respected
        listen("app://quit-requested", () => close()).then((f) => { unlistenQuit = f; });

        // Listen for resize to update maximize state
        let _resizeTimer: ReturnType<typeof setTimeout> | null = null;
        const unlistenResize = appWindow.onResized(() => {
            // Debounce rapid resize events to avoid triggering reactive loops
            if (_resizeTimer) clearTimeout(_resizeTimer);
            _resizeTimer = setTimeout(async () => {
                try {
                    isMaximized = await appWindow.isMaximized();
                } catch (e) {
                    console.warn("[TitleBar] Failed to get maximize state:", e);
                }
                _resizeTimer = null;
            }, 120);
        });

        const unsubscribeSearch = searchQuery.subscribe((value) => {
            if (value === "" && searchInput !== "") {
                searchInput = "";
            } else if (value !== "" && value !== searchInput && !searchFocused) {
                searchInput = value;
            }
        });

        const unsubscribeNav = navigationHistory.subscribe((history) => {
            canGoBack = history.canGoBack;
            canGoForward = history.canGoForward;
        });

        window.addEventListener("keydown", handleGlobalKeydown);

        return () => {
            unsubscribeSearch();
            unsubscribeNav();
            window.removeEventListener("keydown", handleGlobalKeydown);
            unlistenResize.then((f) => f());
            unlistenQuit?.();
            if (_resizeTimer) {
                clearTimeout(_resizeTimer);
                _resizeTimer = null;
            }
        };
    });
</script>

<div class="titlebar" class:mobile={!$useDesktopTitleBar}>
    <div class="titlebar-left">
        <div class="left-controls">
            <!-- Mobile: Hamburger menu (not shown in hybrid => desktop bar handles nav) -->
            {#if !$useDesktopTitleBar}
                <button
                    class="nav-btn hamburger-btn"
                    on:click={toggleMobileSidebar}
                    aria-label="Open menu"
                >
                    <Icon name="list" size={20} />
                </button>
            {:else}
                <!-- Desktop: Menu Dropdown -->
                <MenuBar />
            {/if}

            <!-- Navigation (desktop bar only) -->
            {#if $useDesktopTitleBar}
                <div class="nav-group">
                    <button
                        class="nav-btn"
                        on:click={goBack}
                        disabled={!canGoBack}
                        title={$_('nav.goBack')}
                        aria-label="Go Back"
                    >
                        <Icon name="chevron-left" size={16} />
                    </button>
                    <button
                        class="nav-btn"
                        on:click={goForward}
                        disabled={!canGoForward}
                        title={$_('nav.goForward')}
                        aria-label="Go Forward"
                    >
                        <Icon name="chevron-right" size={16} />
                    </button>
                </div>

                <!-- Breadcrumbs -->
                <div class="breadcrumbs-wrapper">
                    <Breadcrumbs />
                </div>
            {/if}
        </div>
        <!-- Left Drag Region (desktop bar only) -->
        {#if $useDesktopTitleBar}
            <div
                class="drag-region"
                role="presentation"
                data-tauri-drag-region
                on:dblclick={toggleMaximize}
            ></div>
        {/if}
    </div>

    <!-- Center Search Bar -->
    {#if !$useDesktopTitleBar}
        <!-- Mobile: search icon toggle or expanded search -->
        <div class="titlebar-center mobile-center">
            {#if mobileSearchOpen}
                <div class="search-input-wrapper mobile-search">
                    <Icon name="search" size={18} className="search-icon" />
                    <input
                        type="text"
                        inputmode="search"
                        enterkeyhint="search"
                        class="search-input"
                        placeholder={$_('common.searchMusic', { default: 'Search tracks, artists, albums...' })}
                        bind:value={searchInput}
                        bind:this={searchInputEl}
                        on:input={handleSearchInput}
                        on:keydown={handleKeydown}
                        spellcheck="false"
                        use:focusOnMount
                    />
                    <button
                        class="clear-search"
                        on:click={() => {
                            handleClearSearch();
                            mobileSearchOpen = false;
                        }}
                        title={$_('nav.closeSearch')}
                    >
                        <Icon name="x" size={16} />
                    </button>
                </div>
            {:else}
                <span class="mobile-title">Audion</span>
                <button
                    class="nav-btn search-toggle-btn"
                    on:click={() => (mobileSearchOpen = true)}
                    aria-label="Open search"
                >
                    <Icon name="search" size={20} />
                </button>
            {/if}
        </div>
    {:else}
        <div class="titlebar-center">
            <div
                class="search-wrapper-outer"
                on:focusin={() => (searchFocused = true)}
                on:focusout={(e) => {
                    if (!(e.relatedTarget instanceof Node) || !e.currentTarget.contains(e.relatedTarget)) {
                        searchFocused = false;
                    }
                }}
            >
            <div class="search-input-wrapper">
                <Icon name="search" size={18} className="search-icon" />
                <input
                    type="text"
                    inputmode="search"
                    enterkeyhint="search"
                    class="search-input"
                    placeholder={$_('common.searchMusic', { default: 'Search tracks, artists, albums...' })}
                    bind:value={searchInput}
                    bind:this={searchInputEl}
                    on:input={handleSearchInput}
                    on:keydown={handleKeydown}
                    spellcheck="false"
                    title={$_('nav.searchShortcutHint')}
                />
                {#if searchInput}
                    {#if $searchResults.hasResults}
                        {@const totalResults =
                            $searchResults.tracks.length +
                            $searchResults.albums.length +
                            $searchResults.artists.length +
                            $searchResults.playlists.length}
                        {@const isCapped =
                            $searchResults.tracks.length >= SEARCH_LIMIT ||
                            $searchResults.albums.length >= SEARCH_LIMIT ||
                            $searchResults.artists.length >= SEARCH_LIMIT ||
                            $searchResults.playlists.length >= SEARCH_LIMIT}
                        <span class="search-count" transition:iconPopTransition>
                            {$_('nav.resultsCount', { values: { count: isCapped ? `${totalResults}+` : totalResults } })}
                        </span>
                    {/if}
                    <button
                        class="clear-search"
                        transition:iconPopTransition
                        on:click={handleClearSearch}
                        title={$_('nav.clearSearchHint')}
                    >
                        <Icon name="x" size={16} />
                    </button>
                {/if}
            </div>
            {#if showHistory}
                <SearchHistoryDropdown
                    bind:this={searchHistoryRef}
                    onSelectQuery={(q) => {
                        searchInput = q;
                        searchQuery.set(q);
                        searchFocused = false;
                    }}
                    onClose={() => { searchFocused = false; }}
                />
            {/if}
            </div>
        </div>
    {/if}

    <div class="titlebar-right">
        <!-- Right Drag Region (desktop bar only) -->
        {#if $useDesktopTitleBar}
            <div
                class="drag-region"
                role="presentation"
                data-tauri-drag-region
                on:dblclick={toggleMaximize}
            ></div>
            <div class="window-controls">
                <button
                    class="win-btn"
                    on:click={minimizeToTray}
                    aria-label="Minimize to tray"
                    title={$_('nav.minimizeToTray')}
                >
                    <svg
                        width="10"
                        height="10"
                        viewBox="0 0 10 10"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="1"
                        stroke-linecap="round"
                    >
                        <path d="M1.5 6.5v2h7v-2" />
                        <path d="M5 1.5v5M3 4.5l2 2 2-2" />
                    </svg>
                </button>
                <button
                    class="win-btn"
                    on:click={minimize}
                    aria-label="Minimize"
                >
                    <svg
                        width="10"
                        height="1"
                        viewBox="0 0 10 1"
                        fill="currentColor"
                        ><rect width="10" height="1" rx="0.5" /></svg
                    >
                </button>
                <button
                    class="win-btn"
                    on:click={toggleMaximize}
                    aria-label="Maximize"
                >
                    {#if isMaximized}
                        <svg
                            width="10"
                            height="10"
                            viewBox="0 0 10 10"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1"
                            ><rect
                                x="1.5"
                                y="1.5"
                                width="7"
                                height="7"
                                rx="1"
                                transform="rotate(180 5 5)"
                            />
                            <path d="M3 3v-2h6v6h-2" stroke-width="1" />
                        </svg>
                    {:else}
                        <svg
                            width="10"
                            height="10"
                            viewBox="0 0 10 10"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1"
                            ><rect
                                x="1.5"
                                y="1.5"
                                width="7"
                                height="7"
                                rx="1"
                            /></svg
                        >
                    {/if}
                </button>
                <button
                    class="win-btn close-btn"
                    on:click={close}
                    aria-label="Close"
                >
                    <svg
                        width="10"
                        height="10"
                        viewBox="0 0 10 10"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="1.2"
                        stroke-linecap="round"
                        ><path d="M1 1l8 8M9 1L1 9" /></svg
                    >
                </button>
            </div>
        {/if}
    </div>
</div>

<style>
    .titlebar {
        height: 48px;
        background: color-mix(in srgb, var(--bg-base) 82%, transparent);
        backdrop-filter: var(--chrome-blur, blur(18px) saturate(160%));
        -webkit-backdrop-filter: var(--chrome-blur, blur(18px) saturate(160%));
        display: grid;
        grid-template-columns: 1fr auto 1fr;
        align-items: center;
        position: fixed;
        top: 0;
        left: 0;
        right: 0;
        z-index: 50;
        border-bottom: 1px solid var(--border-subtle, var(--border-color));
        user-select: none;
        -webkit-user-select: none;
    }

    .titlebar-left {
        display: flex;
        align-items: center;
        height: 100%;
        min-width: 0;
        overflow: visible;
    }

    .titlebar-right {
        display: flex;
        align-items: center;
        height: 100%;
        min-width: 0;
        overflow: hidden;
        justify-content: flex-end;
    }

    .titlebar-center {
        display: flex;
        align-items: center;
        justify-content: center;
        height: 100%;
        width: clamp(180px, 42vw, 504px);
        max-width: 100%;
        padding: 0 12px;
        position: relative;
        z-index: 52;
    }

    .left-controls {
        display: flex;
        align-items: center;
        padding-left: 8px;
        height: 100%;
        min-width: 0;
        flex-shrink: 1;
        z-index: 51;
        /* Ensure it sits above drag region if needed, but drag region is separate sibing */
    }

    .nav-group {
        display: flex;
        align-items: center;
        flex-shrink: 0;
        margin-left: 4px;
        margin-right: 8px; /* Spacing for breadcrumbs */
    }

    .nav-btn {
        display: flex;
        align-items: center;
        justify-content: center;
        width: 32px;
        height: 32px;
        border-radius: 4px;
        color: var(--text-secondary);
        background: transparent;
        border: none;
        cursor: pointer;
        transition: background-color 0.15s ease, color 0.15s ease, transform 0.14s var(--ease-spring-snappy, cubic-bezier(0.34, 1.56, 0.64, 1));
        user-select: none;
        -webkit-user-select: none;
    }

    .nav-btn:hover:not(:disabled) {
        background-color: var(--bg-highlight);
        color: var(--text-primary);
    }

    .nav-btn:active:not(:disabled) {
        transform: scale(0.9);
    }

    .nav-btn:disabled {
        opacity: 0.3;
        cursor: not-allowed;
    }

    .breadcrumbs-wrapper {
        display: flex;
        align-items: center;
        border-left: 1px solid var(--border-color);
        height: 20px; /* Separator height */
        padding-left: 4px;
        flex: 1 1 auto;
        min-width: 0;
        overflow: hidden;
    }

    @media (max-width: 780px) {
        .breadcrumbs-wrapper {
            display: none;
        }
    }

    /* Drag Regions */
    .drag-region {
        flex: 1 1 8px;
        height: 100%;
        min-width: 8px;
        cursor: grab;
    }

    /* Search Bar */
    .search-wrapper-outer {
        position: relative;
        display: flex;
        flex: 1;
        min-width: 0;
        max-width: 480px;
    }

    .search-input-wrapper {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        background-color: var(--bg-elevated);
        border-radius: var(--radius-md);
        padding: 0 12px;
        height: 32px;
        width: 100%;
        transition:
            background-color 0.2s,
            border-color 0.2s,
            box-shadow 0.2s;
        border: 1px solid var(--border-subtle, var(--border-color));
    }

    .search-input-wrapper:focus-within {
        background-color: var(--bg-surface);
        border-color: var(--accent-primary);
        box-shadow: 0 0 0 1px var(--accent-subtle);
    }

    .search-input-wrapper :global(.search-icon) {
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .search-input {
        flex: 1;
        background: none;
        border: none;
        outline: none;
        color: var(--text-primary);
        font-size: var(--font-size-base);
        min-width: 0;
        height: 100%;
        user-select: text;
        -webkit-user-select: text;
    }

    .search-input::placeholder {
        color: var(--text-subdued);
    }

    .search-count {
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
        white-space: nowrap;
        margin-right: 4px;
    }

    .clear-search {
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        transition: background-color 0.2s var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1)), border-color 0.2s var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1)), color 0.2s var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1)), opacity 0.2s var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1)), transform 0.2s var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1));
        flex-shrink: 0;
        background: none;
        border: none;
        cursor: pointer;
        padding: 0;
        transform: scale(0.9);
        opacity: 0.7;
    }

    .clear-search:hover {
        color: var(--text-primary);
        transform: scale(1);
        opacity: 1;
    }

    .window-controls {
        display: flex;
        height: 100%;
        flex-shrink: 0;
        z-index: 51;
    }

    .win-btn {
        width: 46px;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-secondary);
        background: transparent;
        border: none;
        cursor: pointer;
        transition:
            background-color 0.2s,
            color 0.2s;
        user-select: none;
        -webkit-user-select: none;
    }

    .win-btn:hover {
        background-color: var(--bg-highlight);
        color: var(--text-primary);
    }

    .win-btn:active {
        opacity: 0.75;
    }

    .close-btn:hover {
        background-color: #e81123;
        color: white;
    }

    /* Mobile styles */
    .titlebar.mobile {
        grid-template-columns: auto 1fr auto;
        height: 48px;
        padding: 0 var(--spacing-sm);
    }

    .hamburger-btn {
        min-width: 44px;
        min-height: 44px;
    }

    .mobile-center {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: var(--spacing-sm);
        padding: 0 var(--spacing-sm);
    }

    .mobile-title {
        font-size: 1.1rem;
        font-weight: var(--font-weight-bold);
        color: var(--accent-primary);
        flex: 1;
        text-align: center;
        user-select: none;
        -webkit-user-select: none;
    }

    .search-toggle-btn {
        min-width: 44px;
        min-height: 44px;
    }

    .mobile-search {
        width: 100%;
    }
</style>