<script lang="ts">
    import { _ } from "svelte-i18n";
    import { onMount } from "svelte";
    import { fade, fly } from "svelte/transition";
    import {
        fetchListenbrainzRecommendations,
        type LbRecommendation,
    } from "$lib/api/tauri";
    import { appSettings } from "$lib/stores/settings";
    import { playTrack } from "$lib/stores/player";
    import { getFullTrack } from "$lib/stores/library";
    import {
        goToSettings,
        goToArtistDetail,
        goToDiscover,
    } from "$lib/stores/view";
    import Icon from "$lib/components/Icon.svelte";

    type LoadState = "idle" | "loading" | "done" | "error" | "not-configured";

    let recs: LbRecommendation[] = [];
    let state: LoadState = "idle";
    let errorMessage = "";

    async function load() {
        if (!$appSettings.listenBrainzEnabled) {
            state = "not-configured";
            return;
        }
        if (!$appSettings.listenBrainzTokenSet) {
            state = "not-configured";
            return;
        }
        state = "loading";
        try {
            recs = await fetchListenbrainzRecommendations(50);
            state = "done";
        } catch (e) {
            errorMessage = String(e);
            state = "error";
        }
    }

    async function handlePlay(rec: LbRecommendation) {
        if (!rec.local_track_id) {
            handleDiscoverSearch(rec);
            return;
        }
        try {
            const track = await getFullTrack(rec.local_track_id);
            if (track) await playTrack(track);
        } catch (e) {
            console.error("[Recommendations] Play failed:", e);
        }
    }

    function handleArtistClick(name: string) {
        goToArtistDetail(name);
    }

    function handleDiscoverSearch(rec: LbRecommendation) {
        const query = `${rec.artist_name} ${rec.track_name}`;
        goToDiscover(query);
    }

    // Format score as a percentage-like indicator (0–1 → "★★★★☆" stars etc.)
    function scoreLabel(score: number | null): string {
        if (score == null) return "";
        const pct = Math.round(score * 100);
        return `${pct}%`;
    }

    onMount(load);
</script>

<div class="rec-view">
    <header class="view-header">
        <h1>{$_("sidebar.discover")}</h1>
        <p class="subtitle">
            {$_("recs.subtitle")}
        </p>
        {#if state === "done"}
            <button
                class="refresh-btn"
                on:click={load}
                aria-label="Refresh recommendations"
            >
                <Icon name="refresh" size={18} />
                {$_("recs.refresh")}
            </button>
        {/if}
    </header>

    <div class="rec-content">
        {#if state === "idle" || state === "loading"}
            <div class="state-card" in:fade>
                <div class="spinner"></div>
                <p>
                    {$_("recs.fetching")}
                </p>
            </div>
        {:else if state === "not-configured"}
            <div class="state-card" in:fade>
                <Icon name="info" size={48} />
                <h3>
                    {$_("recs.notConfiguredTitle")}
                </h3>
                <p>
                    {$_("recs.notConfiguredDesc")}
                </p>
                <button class="action-btn" on:click={goToSettings}
                    >{$_("common.openSettings")}</button
                >
            </div>
        {:else if state === "error"}
            <div class="state-card error" in:fade>
                <Icon name="alert-circle" size={48} />
                <h3>
                    {$_("recs.errorTitle")}
                </h3>
                <p>{errorMessage}</p>
                <button class="action-btn" on:click={load}
                    >{$_("common.tryAgain")}</button
                >
            </div>
        {:else if state === "done" && recs.length === 0}
            <div class="state-card" in:fade>
                <Icon name="music" size={56} />
                <h3>
                    {$_("recs.emptyTitle")}
                </h3>
                <p>
                    {$_("recs.emptyDesc")}
                </p>
                <div class="empty-actions">
                    <button class="action-btn" on:click={load}
                        >{$_("recs.checkAgain")}</button
                    >
                    <a
                        class="action-link"
                        href="https://listenbrainz.org"
                        target="_blank"
                        rel="noreferrer"
                        >{$_("recs.viewOnListenBrainz")}</a
                    >
                </div>
            </div>
        {:else if state === "done"}
            <div class="rec-grid">
                {#each recs as rec, i (`${rec.recording_mbid || `${rec.artist_name}-${rec.track_name}`}-${i}`)}
                    <div
                        class="rec-card"
                        class:matched={rec.local_track_id !== null}
                        in:fly={{ y: 20, delay: Math.min(i * 40, 600) }}
                        role="button"
                        tabindex="0"
                        on:click={() => handlePlay(rec)}
                        on:keydown={(e) => e.key === "Enter" && handlePlay(rec)}
                    >
                        <div class="rec-cover">
                            <Icon name="music" size={28} />
                        </div>

                        <div class="rec-meta">
                            <div class="rec-title" title={rec.track_name}>
                                {rec.track_name}
                            </div>
                            <div
                                class="rec-artist"
                                role="link"
                                tabindex="0"
                                on:click|stopPropagation={() =>
                                    handleArtistClick(rec.artist_name)}
                                on:keydown={(e) =>
                                    e.key === "Enter" &&
                                    handleArtistClick(rec.artist_name)}
                            >
                                {rec.artist_name}
                            </div>
                            {#if rec.release_name}
                                <div class="rec-album">{rec.release_name}</div>
                            {/if}
                        </div>

                        <div class="rec-right">
                            {#if rec.score != null}
                                <span class="rec-score"
                                    >{scoreLabel(rec.score)}</span
                                >
                            {/if}
                            {#if rec.local_track_id !== null}
                                <button
                                    class="play-btn"
                                    on:click|stopPropagation={() =>
                                        handlePlay(rec)}
                                    aria-label="Play {rec.track_name}"
                                >
                                    <Icon name="play" size={16} />
                                </button>
                            {:else}
                                <span
                                    class="not-in-library"
                                    title={$_("recs.searchInDiscover")}
                                >
                                    <Icon name="search" size={14} />
                                </span>
                            {/if}
                        </div>
                    </div>
                {/each}
            </div>
        {/if}
    </div>
</div>

<style>
    .rec-view {
        display: flex;
        flex-direction: column;
        height: 100%;
        max-width: 100%;
        overflow: hidden;
    }

    .view-header {
        padding: var(--spacing-xl)
            var(--spacing-xl) var(--spacing-md);
        border-bottom: 1px solid var(--border-color);
        display: flex;
        align-items: baseline;
        gap: var(--spacing-lg);
        flex-wrap: wrap;
    }

    .view-header h1 {
        font-size: var(--font-size-3xl);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin: 0;
    }

    .subtitle {
        font-size: var(--font-size-base);
        color: var(--text-secondary);
        flex: 1;
    }

    .refresh-btn {
        display: flex;
        align-items: center;
        gap: 6px;
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        padding: 6px 14px;
        border-radius: var(--radius-md);
        font-size: var(--font-size-base);
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
    }

    .refresh-btn:hover {
        color: var(--text-primary);
        border-color: var(--accent-primary);
    }

    .rec-content {
        flex: 1;
        overflow-y: auto;
        padding: var(--spacing-lg) var(--spacing-xl);
    }

    /* State cards */
    .state-card {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: var(--spacing-md);
        padding: 48px var(--spacing-xl);
        text-align: center;
        color: var(--text-secondary);
        min-height: 300px;
    }

    .empty-actions {
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
        flex-wrap: wrap;
        justify-content: center;
        margin-top: var(--spacing-sm);
    }

    .action-link {
        font-size: var(--font-size-base);
        color: var(--text-secondary);
        text-decoration: none;
    }

    .action-link:hover {
        color: var(--accent-primary);
        text-decoration: underline;
    }

    .state-card h3 {
        font-size: var(--font-size-lg);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin: 0;
    }

    .state-card p {
        max-width: 380px;
        line-height: 1.6;
        margin: 0;
    }

    .state-card.error :global(svg) {
        color: var(--error-color);
    }

    .action-btn {
        background: var(--accent-primary);
        color: var(--text-on-accent, #000);
        border: none;
        padding: 10px 24px;
        border-radius: var(--radius-lg);
        font-weight: var(--font-weight-bold);
        cursor: pointer;
        font-size: var(--font-size-base);
        margin-top: var(--spacing-sm);
        transition: opacity var(--transition-fast);
    }

    .action-btn:hover {
        opacity: 0.85;
    }

    /* Spinner */
    .spinner {
        width: 40px;
        height: 40px;
        border: 3px solid var(--border-color);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: spin 0.8s linear infinite;
    }

    @keyframes spin {
        to {
            transform: rotate(360deg);
        }
    }

    /* Grid */
    .rec-grid {
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .rec-card {
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
        padding: var(--spacing-sm) var(--spacing-md);
        border-radius: var(--radius-md);
        cursor: pointer;
        transition: background var(--transition-fast);
        outline: none;
    }

    .rec-card:hover,
    .rec-card:focus-visible {
        background: var(--bg-elevated);
    }

    .rec-card:not(.matched) {
        opacity: 0.55;
    }

    .rec-card:not(.matched):hover {
        opacity: 0.75;
    }

    .rec-cover {
        width: 44px;
        height: 44px;
        background: var(--bg-elevated);
        border-radius: var(--radius-sm);
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
        color: var(--text-tertiary);
    }

    .matched .rec-cover {
        background: var(--accent-subtle);
        color: var(--accent-primary);
    }

    .rec-meta {
        flex: 1;
        min-width: 0;
    }

    .rec-title {
        font-weight: var(--font-weight-semibold);
        font-size: var(--font-size-base);
        color: var(--text-primary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .rec-artist {
        font-size: var(--font-size-sm);
        color: var(--text-secondary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        display: inline-block;
        max-width: 100%;
        cursor: pointer;
        transition: color var(--transition-fast);
    }

    .rec-artist:hover {
        color: var(--accent-primary);
        text-decoration: underline;
    }

    .rec-album {
        font-size: var(--font-size-xs);
        color: var(--text-tertiary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .rec-right {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        flex-shrink: 0;
    }

    .rec-score {
        font-size: var(--font-size-xs);
        color: var(--text-tertiary);
        min-width: 32px;
        text-align: right;
    }

    .play-btn {
        background: var(--accent-primary);
        color: var(--text-on-accent, #000);
        border: none;
        width: 32px;
        height: 32px;
        border-radius: 50%;
        display: flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        opacity: 0;
        transition: opacity var(--transition-fast);
    }

    .rec-card:hover .play-btn,
    .rec-card:focus-visible .play-btn {
        opacity: 1;
    }

    .not-in-library {
        color: var(--text-tertiary);
        display: flex;
        align-items: center;
    }

    /* ── Mobile ── */
    :global(html.layout-mobile) .view-header {
        padding: var(--spacing-md);
        gap: var(--spacing-xs) var(--spacing-sm);
        align-items: center;
        justify-content: space-between;
    }

    :global(html.layout-mobile) .view-header h1 {
        font-size: var(--font-size-2xl);
        order: 1;
        flex: 1;
        min-width: 0;
    }

    :global(html.layout-mobile) .refresh-btn {
        min-height: 44px;
        padding: 8px 14px;
        order: 2;
    }

    :global(html.layout-mobile) .subtitle {
        flex-basis: 100%;
        order: 3;
        margin: 0;
        font-size: var(--font-size-sm);
    }

    :global(html.layout-mobile) .rec-content {
        padding: var(--spacing-sm) var(--spacing-md) calc(var(--spacing-lg) + var(--safe-area-bottom, 0px));
    }

    :global(html.layout-mobile) .rec-card {
        min-height: 58px;
        padding: 10px 12px;
    }

    :global(html.layout-mobile) .action-btn {
        min-height: 44px;
    }

    :global(html.layout-mobile) .action-link {
        min-height: 44px;
        display: inline-flex;
        align-items: center;
        padding: 0 12px;
    }

    :global(html.layout-mobile) .not-in-library {
        width: 44px;
        height: 44px;
        justify-content: center;
    }

    :global(html.layout-mobile) .play-btn {
        opacity: 1;
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }

    @media (hover: none), (pointer: coarse) {
        .play-btn {
            opacity: 1;
        }
    }
</style>
