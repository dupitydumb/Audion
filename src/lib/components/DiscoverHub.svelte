<script lang="ts">
    import { _ } from "svelte-i18n";
    import { currentView, type DiscoverTab } from "$lib/stores/view";
    import MbDiscover from "./MbDiscover.svelte";
    import Recommendations from "./Recommendations.svelte";
    import Icon from "$lib/components/Icon.svelte";

    const TAB_ORDER: DiscoverTab[] = ["search", "mixes", "listenbrainz"];

    let activeTab: DiscoverTab = resolveInitialTab($currentView);
    let lastSyncedSignature = "";
    let tabButtons: Record<DiscoverTab, HTMLButtonElement | null> = {
        search: null,
        mixes: null,
        listenbrainz: null,
    };

    // Track which tabs have been visited so ListenBrainz only fetches on demand
    let visitedTabs = new Set<DiscoverTab>([activeTab]);

    function resolveInitialTab(view: typeof $currentView): DiscoverTab {
        if (view.type === "listenbrainz") return "listenbrainz";
        if (view.query) return "search";
        if (view.discoverTab && TAB_ORDER.includes(view.discoverTab)) {
            return view.discoverTab;
        }
        return "search";
    }

    $: {
        const sig = `${$currentView.type}|${$currentView.discoverTab ?? ""}|${$currentView.query ?? ""}`;
        if (sig !== lastSyncedSignature) {
            lastSyncedSignature = sig;
            if ($currentView.type === "discover" || $currentView.type === "listenbrainz") {
                const next = resolveInitialTab($currentView);
                activeTab = next;
                if (!visitedTabs.has(next)) {
                    visitedTabs = new Set([...visitedTabs, next]);
                }
            }
        }
    }

    function selectTab(next: DiscoverTab, focus = false) {
        activeTab = next;
        if (!visitedTabs.has(next)) {
            visitedTabs = new Set([...visitedTabs, next]);
        }
        if (focus) {
            tabButtons[next]?.focus();
        }
    }

    function handleTabKeydown(event: KeyboardEvent) {
        const idx = TAB_ORDER.indexOf(activeTab);
        if (event.key === "ArrowRight") {
            event.preventDefault();
            selectTab(TAB_ORDER[(idx + 1) % TAB_ORDER.length], true);
        } else if (event.key === "ArrowLeft") {
            event.preventDefault();
            selectTab(TAB_ORDER[(idx - 1 + TAB_ORDER.length) % TAB_ORDER.length], true);
        } else if (event.key === "Home") {
            event.preventDefault();
            selectTab(TAB_ORDER[0], true);
        } else if (event.key === "End") {
            event.preventDefault();
            selectTab(TAB_ORDER[TAB_ORDER.length - 1], true);
        }
    }
</script>

<div class="discover-hub">
    <header class="hub-header">
        <div class="hub-title-row">
            <h1>{$_("sidebar.discover")}</h1>
        </div>
        <div
            class="hub-tablist"
            role="tablist"
            aria-label={$_("sidebar.discover")}
        >
            <button
                type="button"
                id="discover-hub-tab-search"
                role="tab"
                class="hub-tab"
                aria-selected={activeTab === "search"}
                tabindex={activeTab === "search" ? 0 : -1}
                bind:this={tabButtons.search}
                on:click={() => selectTab("search")}
                on:keydown={handleTabKeydown}
            >
                <Icon name="search" size={16} />
                <span>{$_("discover.tabSearch", { default: "Search" })}</span>
            </button>
            <button
                type="button"
                id="discover-hub-tab-mixes"
                role="tab"
                class="hub-tab"
                aria-selected={activeTab === "mixes"}
                tabindex={activeTab === "mixes" ? 0 : -1}
                bind:this={tabButtons.mixes}
                on:click={() => selectTab("mixes")}
                on:keydown={handleTabKeydown}
            >
                <Icon name="radio" size={16} />
                <span>{$_("discover.tabDailyMixes", { default: "Daily Mixes" })}</span>
            </button>
            <button
                type="button"
                id="discover-hub-tab-lb"
                role="tab"
                class="hub-tab"
                aria-selected={activeTab === "listenbrainz"}
                tabindex={activeTab === "listenbrainz" ? 0 : -1}
                bind:this={tabButtons.listenbrainz}
                on:click={() => selectTab("listenbrainz")}
                on:keydown={handleTabKeydown}
            >
                <Icon name="sparkles" size={16} />
                <span>{$_("discover.tabListenBrainz", { default: "ListenBrainz" })}</span>
            </button>
        </div>
    </header>

    <div class="hub-body">
        <div
            class="hub-panel"
            role="tabpanel"
            aria-labelledby="discover-hub-tab-search"
            hidden={activeTab !== "search"}
        >
            <div class="hub-panel-inner">
                <MbDiscover embedded={true} isActive={activeTab === "search"} />
            </div>
        </div>

        <div
            class="hub-panel"
            role="tabpanel"
            aria-labelledby="discover-hub-tab-mixes"
            hidden={activeTab !== "mixes"}
        >
            <div class="hub-panel-inner">
                {#if visitedTabs.has("mixes")}
                    <Recommendations mode="mixes" embedded={true} />
                {/if}
            </div>
        </div>

        <div
            class="hub-panel"
            role="tabpanel"
            aria-labelledby="discover-hub-tab-lb"
            hidden={activeTab !== "listenbrainz"}
        >
            <div class="hub-panel-inner">
                {#if visitedTabs.has("listenbrainz")}
                    <Recommendations mode="listenbrainz" embedded={true} />
                {/if}
            </div>
        </div>
    </div>
</div>

<style>
    .discover-hub {
        display: flex;
        flex-direction: column;
        height: 100%;
        width: 100%;
        overflow: hidden;
        background: transparent;
    }

    .hub-header {
        flex-shrink: 0;
        padding: var(--spacing-lg) var(--spacing-xl) 0;
        border-bottom: 1px solid var(--border-subtle, var(--border-color));
        background: transparent;
    }

    .hub-title-row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-md);
        margin-bottom: var(--spacing-sm);
    }

    .hub-header h1 {
        margin: 0;
        font-size: var(--font-size-3xl, 1.85rem);
        font-weight: var(--font-weight-bold, 700);
        letter-spacing: -0.01em;
        color: var(--text-primary);
    }

    .hub-tablist {
        display: flex;
        align-items: center;
        gap: var(--spacing-lg);
        overflow-x: auto;
        scrollbar-width: none;
    }

    .hub-tablist::-webkit-scrollbar {
        display: none;
    }

    .hub-tab {
        position: relative;
        flex: none;
        display: inline-flex;
        align-items: center;
        gap: 8px;
        min-height: 44px;
        padding: 10px 4px 12px;
        background: transparent;
        border: none;
        color: var(--text-secondary);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        white-space: nowrap;
        transition: color var(--transition-fast);
    }

    .hub-tab:hover {
        color: var(--text-primary);
    }

    .hub-tab[aria-selected="true"] {
        color: var(--text-primary);
    }

    .hub-tab[aria-selected="true"]::after {
        content: "";
        position: absolute;
        inset: auto 0 0;
        border-block-end: 3px solid var(--accent-primary);
    }

    .hub-tab:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: -2px;
        border-radius: var(--radius-sm);
    }

    .hub-body {
        flex: 1;
        min-height: 0;
        position: relative;
        display: flex;
        flex-direction: column;
    }

    .hub-panel {
        flex: 1;
        min-height: 0;
        display: flex;
        flex-direction: column;
    }

    .hub-panel[hidden] {
        display: none;
    }

    .hub-panel-inner {
        flex: 1;
        min-height: 0;
        display: flex;
        flex-direction: column;
        overflow: hidden;
    }

    :global(html.layout-mobile) .hub-header {
        padding: var(--spacing-sm) var(--spacing-md) 0;
    }

    :global(html.layout-mobile) .hub-title-row {
        display: none;
    }

    :global(html.layout-mobile) .hub-tablist {
        gap: var(--spacing-md);
    }

    @media (max-width: 768px) {
        .hub-header {
            padding: var(--spacing-md) var(--spacing-md) 0;
        }
    }
</style>
