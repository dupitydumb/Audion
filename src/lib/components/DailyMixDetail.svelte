<script lang="ts">
    import { onMount } from "svelte";
    import { _ } from "svelte-i18n";
    import { tracks, loadPlaylists, getTrackAlbumCover } from "$lib/stores/library";
    import {
        offlineDailyMixes,
        offlineMixesLoading,
        loadOfflineDailyMixes,
        resolveMixTracks,
        playOfflineDailyMix,
    } from "$lib/stores/audioAnalysis";
    import { playTracks, addToQueue } from "$lib/stores/player";
    import { goBack, goToDailyMixes, goToPlaylistDetail } from "$lib/stores/view";
    import { isMobile } from "$lib/stores/mobile";
    import { prompt } from "$lib/stores/dialogs";
    import { addToast } from "$lib/stores/toast";
    import { createPlaylist, formatDuration, type Track } from "$lib/api/tauri";
    import { addTracksListToPlaylist } from "$lib/menus/contextMenus";
    import { shuffleArray } from "$lib/utils/folderTree";
    import { generatePlaylistCover } from "$lib/utils/playlistCover";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
    import TrackList from "./track-list/TrackList.svelte";
    import Icon from "$lib/components/Icon.svelte";

    export let dailyMixId: string;

    let savingStatic = false;
    let headerElement: HTMLElement | undefined = undefined;
    let isScrolledPastHero = false;

    onMount(() => {
        if ($offlineDailyMixes.length === 0 && !$offlineMixesLoading) {
            void loadOfflineDailyMixes();
        }
    });

    function resolveMixIndex(mixes: typeof $offlineDailyMixes, id: string): number {
        const exact = mixes.findIndex((m) => m.id === id);
        if (exact >= 0) return exact;
        // Fall back to slot suffix (e.g. daily-mix-20450-2 -> index 1) after midnight UTC rollover
        const match = /^daily-mix-\d+-(\d+)$/.exec(id);
        if (match) {
            const slotIdx = Number(match[1]) - 1;
            if (slotIdx >= 0 && slotIdx < mixes.length) return slotIdx;
        }
        return -1;
    }

    $: mixIndex = resolveMixIndex($offlineDailyMixes, dailyMixId);
    $: mix = mixIndex >= 0 ? $offlineDailyMixes[mixIndex] : null;
    $: mixTracks = mix ? resolveMixTracks(mix, $tracks) : [];
    $: totalDuration = mixTracks.reduce((sum, t) => sum + (t.duration || 0), 0);

    function getMixCovers(resolved: Track[], failed: Set<string>): string[] {
        const covers: string[] = [];
        const seen = new Set<string>();
        for (const tr of resolved) {
            const url = getTrackAlbumCover(tr.id);
            if (!url || seen.has(url) || failed.has(url)) continue;
            seen.add(url);
            covers.push(url);
            if (covers.length >= 4) break;
        }
        return covers;
    }

    $: covers = getMixCovers(mixTracks, $failedImageUrls);
    $: fallbackCover = mix
        ? generatePlaylistCover(mix.title, { seed: mix.id, size: 512 })
        : "";

    function handleScroll(e: Event) {
        const target = e.currentTarget as HTMLElement;
        if (target && typeof target.scrollTop === "number") {
            const heroHeight = headerElement
                ? Math.max(120, headerElement.offsetHeight - 56)
                : 180;
            isScrolledPastHero = target.scrollTop >= heroHeight;
        }
    }

    function handlePlay(shuffle = false) {
        if (!mix || mixTracks.length === 0) return;
        if (!shuffle) {
            playOfflineDailyMix(mix, false);
            return;
        }
        const shuffled = shuffleArray(mixTracks);
        playTracks(shuffled, 0, {
            type: "library",
            displayName: mix.title,
        });
    }

    function handleQueue() {
        if (!mix || mixTracks.length === 0) return;
        addToQueue(mixTracks);
        addToast(
            $_("smartPlaylists.addedToQueue", {
                values: { count: mixTracks.length },
                default: `Added ${mixTracks.length} tracks to queue`,
            }),
            "success",
        );
    }

    async function handleSaveAsStaticPlaylist() {
        if (!mix || mixTracks.length === 0 || savingStatic) return;
        const targetName = await prompt(
            $_("smartPlaylists.saveStaticPrompt", {
                default: "Enter a name for the static playlist:",
            }),
            {
                title: $_("smartPlaylists.saveStaticTitle", {
                    default: "Save as Static Playlist",
                }),
                initialValue: mix.title,
                confirmLabel: $_("smartPlaylists.saveStaticConfirm", {
                    default: "Create Playlist",
                }),
            },
        );
        if (!targetName || !targetName.trim()) return;
        savingStatic = true;
        try {
            const newId = await createPlaylist(targetName.trim());
            await addTracksListToPlaylist(newId, mixTracks, targetName.trim());
            await loadPlaylists();
            goToPlaylistDetail(newId, targetName.trim());
        } catch (err) {
            console.error("[DailyMixDetail] Failed to save static playlist:", err);
            addToast(
                $_("smartPlaylists.saveStaticFailed", {
                    default: "Failed to create static playlist",
                }),
                "error",
            );
        } finally {
            savingStatic = false;
        }
    }
</script>

<div class="daily-mix-detail" on:scroll={handleScroll}>
    {#if $offlineMixesLoading && !mix}
        <div class="not-found">
            <p>{$_("recs.buildingMixes", { default: "Building offline mood mixes..." })}</p>
        </div>
    {:else if !mix}
        <div class="not-found">
            <p>{$_("home.dailyMixNotFound", { default: "Daily Mix not found." })}</p>
            <button type="button" class="btn-secondary" on:click={goToDailyMixes}>
                {$_("discover.tabDailyMixes", { default: "Daily Mixes" })}
            </button>
        </div>
    {:else}
        <div
            class="sticky-top-bar"
            class:scrolled={isScrolledPastHero}
            aria-label={$_("home.dailyMixesTitle", { default: "Daily Mixes" })}
        >
            <div class="sticky-left">
                <button
                    type="button"
                    class="top-bar-btn"
                    on:click={goBack}
                    aria-label={$_("common.back", { default: "Back" })}
                    title={$_("common.back", { default: "Back" })}
                >
                    <Icon name="arrow-left" size={22} />
                </button>
                <span class="sticky-title" class:revealed={isScrolledPastHero}>
                    {mix.title}
                </span>
            </div>
            <div class="sticky-right">
                <button
                    type="button"
                    class="sticky-play-btn"
                    class:revealed={isScrolledPastHero}
                    on:click={() => handlePlay(false)}
                    disabled={mixTracks.length === 0}
                    aria-label={$_("common.play", { default: "Play" })}
                    title={$_("common.play", { default: "Play" })}
                >
                    <Icon name="play" size={18} fill="currentColor" />
                </button>
            </div>
        </div>

        <header class="hero-header" bind:this={headerElement}>
            <div class="hero-cover" style:view-transition-name="active-hero-art">
                {#if covers.length >= 4}
                    <div class="cover-collage">
                        {#each covers as src (src)}
                            <img
                                {src}
                                alt=""
                                class="collage-image"
                                decoding="async"
                                on:load={() => clearImageFailed(src)}
                                on:error={() => markImageFailed(src)}
                            />
                        {/each}
                    </div>
                {:else if covers.length > 0}
                    <img
                        src={covers[0]}
                        alt={mix.title}
                        class="cover-image"
                        decoding="async"
                        on:load={() => clearImageFailed(covers[0])}
                        on:error={() => markImageFailed(covers[0])}
                    />
                {:else}
                    <img
                        src={fallbackCover}
                        alt={mix.title}
                        class="cover-image"
                    />
                {/if}
            </div>
            <div class="hero-info">
                <span class="hero-type">
                    <Icon name="radio" size={12} />
                    <span>
                        {$_("recs.dailyMixLabel", {
                            values: { number: mixIndex + 1 },
                            default: `Daily Mix ${mixIndex + 1}`,
                        })}
                    </span>
                </span>
                <h1 class="hero-title">{mix.title}</h1>
                {#if mix.subtitle}
                    <p class="hero-desc">{mix.subtitle}</p>
                {/if}
                <div class="hero-meta">
                    <span>
                        {$_("smartPlaylists.songCount", {
                            values: { count: mixTracks.length },
                            default: `${mixTracks.length} ${mixTracks.length === 1 ? "song" : "songs"}`,
                        })}
                    </span>
                    <span class="separator">•</span>
                    <span>{formatDuration(totalDuration)}</span>
                    {#if mix.avg_bpm}
                        <span class="separator">•</span>
                        <span>{Math.round(mix.avg_bpm)} BPM</span>
                    {/if}
                </div>
                {#if mix.mood_tags.length > 0}
                    <div class="mood-pills">
                        {#each mix.mood_tags as tag}
                            <span class="mood-pill">{tag}</span>
                        {/each}
                    </div>
                {/if}
                <div class="hero-actions">
                    {#if $isMobile}
                        <div class="mobile-action-left">
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click={() => handlePlay(true)}
                                disabled={mixTracks.length === 0}
                                aria-label={$_("smartPlaylists.shuffle", { default: "Shuffle" })}
                                title={$_("smartPlaylists.shuffle", { default: "Shuffle" })}
                            >
                                <Icon name="shuffle" size={20} />
                            </button>
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click={handleQueue}
                                disabled={mixTracks.length === 0}
                                aria-label={$_("smartPlaylists.addToQueue", { default: "Add to Queue" })}
                                title={$_("smartPlaylists.addToQueue", { default: "Add to Queue" })}
                            >
                                <Icon name="queue-add" size={20} />
                            </button>
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click={handleSaveAsStaticPlaylist}
                                disabled={mixTracks.length === 0 || savingStatic}
                                aria-label={$_("smartPlaylists.saveAsPlaylist", { default: "Save as Playlist" })}
                                title={$_("smartPlaylists.saveAsPlaylist", { default: "Save as Playlist" })}
                            >
                                <Icon name="playlist" size={20} />
                            </button>
                        </div>
                        <button
                            type="button"
                            class="mobile-fab-play"
                            on:click={() => handlePlay(false)}
                            disabled={mixTracks.length === 0}
                            aria-label={$_("common.play", { default: "Play" })}
                            title={$_("common.play", { default: "Play" })}
                        >
                            <Icon name="play" size={24} fill="currentColor" />
                        </button>
                    {:else}
                        <button
                            type="button"
                            class="btn-primary play-all-btn"
                            on:click={() => handlePlay(false)}
                            disabled={mixTracks.length === 0}
                        >
                            <Icon name="play" size={20} fill="currentColor" />
                            <span>{$_("common.play", { default: "Play" })}</span>
                        </button>
                        <button
                            type="button"
                            class="btn-secondary"
                            on:click={() => handlePlay(true)}
                            disabled={mixTracks.length === 0}
                        >
                            <Icon name="shuffle" size={16} />
                            <span>{$_("smartPlaylists.shuffle", { default: "Shuffle" })}</span>
                        </button>
                        <button
                            type="button"
                            class="btn-secondary"
                            on:click={handleQueue}
                            disabled={mixTracks.length === 0}
                        >
                            <Icon name="queue-add" size={16} />
                            <span>{$_("smartPlaylists.queue", { default: "Queue" })}</span>
                        </button>
                        <button
                            type="button"
                            class="btn-secondary"
                            on:click={handleSaveAsStaticPlaylist}
                            disabled={mixTracks.length === 0 || savingStatic}
                            title={$_("smartPlaylists.saveStaticHint", {
                                default: "Create a regular playlist from the current matching tracks",
                            })}
                        >
                            <Icon name="playlist" size={16} />
                            <span>
                                {savingStatic
                                    ? $_("smartPlaylists.saving", { default: "Saving..." })
                                    : $_("smartPlaylists.saveAsPlaylist", { default: "Save as Playlist" })}
                            </span>
                        </button>
                    {/if}
                </div>
            </div>
        </header>

        <div class="track-wrap">
            <TrackList
                tracks={mixTracks}
                showAlbum={true}
                sortKey={`daily-mix:${dailyMixId}`}
                persistSort={false}
                externalScroll={true}
            />
        </div>
    {/if}
</div>

<style>
    .daily-mix-detail {
        display: flex;
        flex-direction: column;
        height: 100%;
        overflow-y: auto;
        overflow-x: hidden;
        -webkit-overflow-scrolling: touch;
        overscroll-behavior-y: contain;
        position: relative;
    }

    .not-found {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        height: 100%;
        gap: var(--spacing-md);
        color: var(--text-secondary);
        padding: var(--spacing-xl);
        text-align: center;
    }

    .sticky-top-bar {
        position: sticky;
        top: 0;
        z-index: var(--z-sticky, 100);
        display: flex;
        align-items: center;
        justify-content: space-between;
        height: 56px;
        margin-bottom: -56px;
        padding: 0 var(--spacing-sm);
        background: transparent;
        border-bottom: 1px solid transparent;
        transition: background-color 0.22s ease, border-color 0.22s ease;
        flex-shrink: 0;
    }

    .sticky-top-bar.scrolled {
        background: color-mix(in srgb, var(--bg-base) 90%, transparent);
        backdrop-filter: blur(18px);
        -webkit-backdrop-filter: blur(18px);
        border-bottom-color: var(--border-subtle, var(--border-color));
    }

    :global(html.platform-android) .sticky-top-bar.scrolled {
        background: color-mix(in srgb, var(--bg-base) 96%, transparent);
        backdrop-filter: none;
        -webkit-backdrop-filter: none;
    }

    .sticky-left,
    .sticky-right {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
    }

    .sticky-left {
        min-width: 0;
        flex: 1;
    }

    .top-bar-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        background: color-mix(in srgb, var(--bg-elevated) 72%, transparent);
        color: var(--text-primary);
        display: flex;
        align-items: center;
        justify-content: center;
        border: none;
        cursor: pointer;
        flex-shrink: 0;
        transition: background-color var(--transition-fast);
    }

    .sticky-top-bar.scrolled .top-bar-btn {
        background: transparent;
    }

    .top-bar-btn:hover {
        background: var(--surface-subtle-hover);
    }

    .top-bar-btn:focus-visible,
    .sticky-play-btn:focus-visible,
    .mobile-icon-action:focus-visible,
    .mobile-fab-play:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    .sticky-title {
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        opacity: 0;
        transition: opacity 0.2s ease;
        padding: 0 var(--spacing-xs);
    }

    .sticky-title.revealed {
        opacity: 1;
    }

    .sticky-play-btn {
        width: 40px;
        height: 40px;
        min-width: 40px;
        min-height: 40px;
        border-radius: var(--radius-full);
        background: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
        display: flex;
        align-items: center;
        justify-content: center;
        border: none;
        cursor: pointer;
        flex-shrink: 0;
        opacity: 0;
        pointer-events: none;
        transition: opacity 0.2s ease, transform var(--transition-fast);
    }

    .sticky-play-btn.revealed {
        opacity: 1;
        pointer-events: auto;
    }

    .sticky-play-btn:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    .hero-header {
        display: flex;
        gap: var(--spacing-lg);
        padding: calc(56px + var(--spacing-md)) var(--spacing-lg) var(--spacing-lg);
        background: linear-gradient(
            180deg,
            var(--bg-surface) 0%,
            var(--bg-base) 100%
        );
        position: relative;
        flex-shrink: 0;
    }

    .hero-cover {
        width: 232px;
        height: 232px;
        border-radius: var(--radius-sm);
        background: linear-gradient(
            135deg,
            var(--bg-highlight) 0%,
            var(--bg-surface) 100%
        );
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
        box-shadow: var(--shadow-lg);
        overflow: hidden;
    }

    .cover-collage {
        display: grid;
        grid-template-columns: repeat(2, 1fr);
        grid-template-rows: repeat(2, 1fr);
        width: 100%;
        height: 100%;
    }

    .cover-image,
    .collage-image {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .hero-info {
        display: flex;
        flex-direction: column;
        justify-content: flex-end;
        align-items: flex-start;
        min-width: 0;
        flex: 1;
    }

    .hero-type {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        text-transform: uppercase;
        letter-spacing: 0.04em;
        color: var(--accent-primary);
    }

    .hero-title {
        font-size: 3rem;
        font-weight: var(--font-weight-bold);
        line-height: 1.1;
        margin: var(--spacing-sm) 0;
        color: var(--text-primary);
        word-break: break-word;
    }

    .hero-desc {
        margin: 0 0 var(--spacing-sm);
        font-size: var(--font-size-base);
        color: var(--text-secondary);
    }

    .hero-meta {
        display: flex;
        flex-direction: row;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--spacing-sm);
        font-size: var(--font-size-base);
        color: var(--text-secondary);
        margin-bottom: var(--spacing-sm);
    }

    .separator {
        color: var(--text-subdued);
    }

    .mood-pills {
        display: flex;
        flex-wrap: wrap;
        gap: var(--spacing-xs);
        margin-bottom: var(--spacing-lg);
    }

    .mood-pill {
        padding: 3px var(--spacing-sm);
        border-radius: var(--radius-full);
        background: var(--bg-elevated);
        border: 1px solid var(--border-subtle, var(--border-color));
        color: var(--text-secondary);
        font-size: var(--font-size-xs);
    }

    .hero-actions {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        flex-wrap: wrap;
    }

    .play-all-btn {
        font-size: var(--font-size-md);
        padding: var(--spacing-sm) var(--spacing-xl);
    }

    .hero-actions :global(.btn-primary:disabled),
    .hero-actions :global(.btn-secondary:disabled) {
        opacity: 0.45;
        cursor: not-allowed;
        transform: none;
    }

    .track-wrap {
        flex: 1 0 auto;
    }

    /* Mobile layout */
    :global(html.layout-mobile) .hero-header {
        flex-direction: column;
        align-items: stretch;
        text-align: left;
        padding: calc(56px + var(--spacing-xs)) var(--spacing-md) var(--spacing-sm);
        gap: var(--spacing-md);
    }

    :global(html.layout-mobile) .hero-cover {
        width: 180px;
        height: 180px;
        align-self: center;
        box-shadow: var(--shadow-lg);
    }

    :global(html.layout-mobile) .hero-info {
        align-items: flex-start;
        width: 100%;
    }

    :global(html.layout-mobile) .hero-title {
        font-size: 1.375rem;
        line-height: 1.2;
    }

    :global(html.layout-mobile) .hero-meta {
        margin-bottom: var(--spacing-xs);
    }

    :global(html.layout-mobile) .mood-pills {
        margin-bottom: var(--spacing-sm);
    }

    :global(html.layout-mobile) .hero-actions {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-sm);
        width: 100%;
        flex-wrap: nowrap;
    }

    .mobile-action-left {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        min-width: 0;
        flex-wrap: wrap;
    }

    .mobile-icon-action {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        background: transparent;
        border: none;
        color: var(--text-secondary);
        cursor: pointer;
        -webkit-tap-highlight-color: transparent;
        transition: background-color var(--transition-fast), color var(--transition-fast);
    }

    .mobile-icon-action:disabled {
        opacity: 0.4;
        cursor: not-allowed;
    }

    .mobile-icon-action:active:not(:disabled) {
        background: var(--surface-subtle-hover);
        color: var(--text-primary);
    }

    .mobile-fab-play {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 48px;
        height: 48px;
        min-width: 48px;
        min-height: 48px;
        border-radius: var(--radius-full);
        background: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
        border: none;
        cursor: pointer;
        box-shadow: var(--shadow-md);
        flex-shrink: 0;
        transition: transform var(--transition-fast);
    }

    .mobile-fab-play:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    .mobile-fab-play:active:not(:disabled) {
        transform: scale(0.95);
    }

    :global(html.layout-mobile) .track-wrap {
        padding-bottom: var(--bottom-chrome-inset, 84px);
    }

    :global(html.layout-mobile) .sticky-play-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }
</style>
