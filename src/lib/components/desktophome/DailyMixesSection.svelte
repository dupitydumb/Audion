<script lang="ts">
    import { onMount } from "svelte";
    import { _ } from "svelte-i18n";
    import type { OfflineDailyMix, Track } from "$lib/api/tauri";
    import { tracks as libraryTracks, getTrackAlbumCover } from "$lib/stores/library";
    import { goToDailyMixes, goToDailyMixDetail, activeHeroKey } from "$lib/stores/view";
    import { contextMenu } from "$lib/stores/ui";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
    import { generatePlaylistCover } from "$lib/utils/playlistCover";
    import { longpress } from "$lib/actions/longpress";
    import {
        audioAnalysisStats,
        audioAnalysisProgress,
        offlineDailyMixes,
        offlineMixesLoading,
        offlineMixesError,
        initAudioAnalysisListeners,
        loadOfflineDailyMixes,
        startAudioAnalysisScan,
        stopAudioAnalysisScan,
        playOfflineDailyMix,
        resolveMixTracks,
    } from "$lib/stores/audioAnalysis";
    import HomeShelf from "./HomeShelf.svelte";
    import MediaCard from "$lib/components/MediaCard.svelte";
    import Icon from "$lib/components/Icon.svelte";

    export let variant: "desktop" | "mobile" = "desktop";

    onMount(() => {
        void (async () => {
            await initAudioAnalysisListeners();
            if ($offlineDailyMixes.length === 0 && !$offlineMixesLoading) {
                await loadOfflineDailyMixes();
            }
        })();
    });

    $: scanPercent =
        $audioAnalysisProgress && $audioAnalysisProgress.total > 0
            ? Math.min(
                  100,
                  Math.round(($audioAnalysisProgress.done / $audioAnalysisProgress.total) * 100),
              )
            : 0;

    $: isScanningAudio = Boolean($audioAnalysisStats.is_scanning || $audioAnalysisProgress);

    $: hasLocalLibraryForMixes =
        $audioAnalysisStats.total_local >= 4 ||
        $libraryTracks.filter((t) => !t.source_type || t.source_type === "local").length >= 4;

    $: shouldRenderSection =
        $audioAnalysisStats.available &&
        ($offlineDailyMixes.length > 0 ||
            isScanningAudio ||
            $offlineMixesLoading ||
            Boolean($offlineMixesError) ||
            hasLocalLibraryForMixes);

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

    function summarizeArtists(resolved: Track[]): string {
        const seen = new Set<string>();
        const names: string[] = [];
        for (const tr of resolved) {
            const artist = (tr.artist || "").trim();
            if (artist && !seen.has(artist.toLowerCase())) {
                seen.add(artist.toLowerCase());
                names.push(artist);
                if (names.length >= 3) break;
            }
        }
        return names.join(", ");
    }

    function openMixDetail(mix: OfflineDailyMix) {
        goToDailyMixDetail(mix.id, mix.title);
    }

    function handleMobileCardClick(e: MouseEvent, mix: OfflineDailyMix) {
        if ((e.target as HTMLElement).closest("button")) return;
        openMixDetail(mix);
    }

    function handleMobileCardKeydown(e: KeyboardEvent, mix: OfflineDailyMix) {
        if (e.target !== e.currentTarget) return;
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            openMixDetail(mix);
        }
    }

    function openMixContextMenu(mix: OfflineDailyMix, x: number, y: number) {
        contextMenu.set({
            visible: true,
            x,
            y,
            items: [
                {
                    label: $_("home.openMix", { default: "View Tracklist" }),
                    icon: "list",
                    action: () => openMixDetail(mix),
                },
                {
                    label: $_("common.play", { default: "Play" }),
                    icon: "play",
                    action: () => {
                        playOfflineDailyMix(mix, false);
                    },
                },
                {
                    label: $_("contextMenu.addToQueue", { default: "Add to Queue" }),
                    icon: "queue-add",
                    action: () => {
                        playOfflineDailyMix(mix, true);
                    },
                },
                { type: "separator" },
                {
                    label: $_("home.openInDiscover", { default: "Open in Discover" }),
                    icon: "compass",
                    action: () => goToDailyMixes(),
                },
            ],
        });
    }
</script>

{#if shouldRenderSection}
    {#if variant === "desktop"}
        <div class="daily-mixes-desktop">
            {#if $offlineDailyMixes.length > 0}
                <HomeShelf
                    title={$_("home.dailyMixesTitle", { default: "Daily Mixes" })}
                    subtitle={$_("home.dailyMixesSubtitle", { default: "Built offline from your local library" })}
                    gap="16px"
                    sectionId="home-daily-mixes"
                >
                    <button
                        slot="header-action"
                        type="button"
                        class="see-all-btn"
                        on:click={goToDailyMixes}
                    >
                        {$_("common.seeAll", { default: "See all" })}
                    </button>

                    {#each $offlineDailyMixes as mix, idx (mix.id)}
                        {@const mixTracks = resolveMixTracks(mix, $libraryTracks)}
                        {@const covers = getMixCovers(mixTracks, $failedImageUrls)}
                        {@const artistsSummary = summarizeArtists(mixTracks)}
                        {@const secondary = artistsSummary || `${mixTracks.length} ${$_("common.tracks", { default: "tracks" })}`}
                        <div
                            class="carousel-card-wrapper"
                            role="listitem"
                            on:contextmenu|preventDefault={(e) =>
                                openMixContextMenu(mix, e.clientX, e.clientY)}
                        >
                            <MediaCard
                                coverTransitionName={$activeHeroKey === `daily-mix:${mix.id}` ? "active-hero-art" : ""}
                                playTooltip={$_("common.playPlaylist", { default: "Play playlist" })}
                                resumeTooltip={$_("common.resumePlaylist", { default: "Resume playlist" })}
                                pauseTooltip={$_("common.pause", { default: "Pause" })}
                                primaryText={mix.title}
                                secondaryText={secondary}
                                ariaLabel={`${mix.title} - ${$_("recs.dailyMixLabel", { values: { number: idx + 1 }, default: `Daily Mix ${idx + 1}` })}`}
                                on:play={() => playOfflineDailyMix(mix, false)}
                                on:click={() => openMixDetail(mix)}
                            >
                                <svelte:fragment slot="cover">
                                    {#if covers.length >= 4}
                                        <div class="mix-collage">
                                            {#each covers as src (src)}
                                                <img
                                                    {src}
                                                    alt=""
                                                    loading="lazy"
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
                                            loading="lazy"
                                            decoding="async"
                                            on:load={() => clearImageFailed(covers[0])}
                                            on:error={() => markImageFailed(covers[0])}
                                        />
                                    {:else}
                                        <img
                                            src={generatePlaylistCover(mix.title, { seed: mix.id, size: 512 })}
                                            alt={mix.title}
                                            loading="lazy"
                                            decoding="async"
                                        />
                                    {/if}
                                </svelte:fragment>
                            </MediaCard>
                        </div>
                    {/each}
                </HomeShelf>
            {:else}
                <section class="mix-state-section" aria-label={$_("home.dailyMixesTitle", { default: "Daily Mixes" })}>
                    <div class="mix-state-header">
                        <div>
                            <h2 class="mix-section-heading">
                                {$_("home.dailyMixesTitle", { default: "Daily Mixes" })}
                            </h2>
                            <p class="mix-section-subtitle">
                                {$_("home.dailyMixesSubtitle", { default: "Built offline from your local library" })}
                            </p>
                        </div>
                        <button type="button" class="see-all-btn" on:click={goToDailyMixes}>
                            {$_("common.seeAll", { default: "See all" })}
                        </button>
                    </div>

                    {#if isScanningAudio}
                        <div class="mix-banner">
                            <div class="mix-banner-copy">
                                <span class="mix-banner-title">
                                    {$_("recs.analyzingLibrary", { default: "Analyzing local library audio..." })}
                                </span>
                                <span class="mix-banner-meta">
                                    {#if $audioAnalysisProgress}
                                        {$audioAnalysisProgress.done}/{$audioAnalysisProgress.total} ({scanPercent}%) · {$audioAnalysisProgress.current_title}
                                    {:else}
                                        {$audioAnalysisStats.analyzed_count}/{$audioAnalysisStats.total_local}
                                    {/if}
                                </span>
                                <div
                                    class="mix-progress-track"
                                    role="progressbar"
                                    aria-label={$_("recs.analyzingLibrary", { default: "Analyzing local library audio..." })}
                                    aria-valuemin="0"
                                    aria-valuemax="100"
                                    aria-valuenow={scanPercent}
                                >
                                    <div class="mix-progress-fill" style="width: {scanPercent}%;"></div>
                                </div>
                            </div>
                            <button
                                type="button"
                                class="mix-secondary-btn"
                                on:click={() => stopAudioAnalysisScan()}
                            >
                                {$_("common.cancel", { default: "Cancel" })}
                            </button>
                        </div>
                    {:else if $offlineMixesLoading}
                        <div class="mix-banner">
                            <span class="mix-banner-meta">
                                {$_("recs.buildingMixes", { default: "Building offline mood mixes..." })}
                            </span>
                        </div>
                    {:else if $offlineMixesError}
                        <div class="mix-banner error" role="alert">
                            <div class="mix-banner-copy">
                                <span class="mix-banner-title">{$_("recs.errorTitle", { default: "Could not load mixes" })}</span>
                                <span class="mix-banner-meta">{$offlineMixesError}</span>
                            </div>
                            <button
                                type="button"
                                class="mix-secondary-btn"
                                on:click={() => loadOfflineDailyMixes()}
                            >
                                {$_("common.retry", { default: "Retry" })}
                            </button>
                        </div>
                    {:else}
                        <div class="mix-banner">
                            <div class="mix-banner-copy">
                                <span class="mix-banner-title">
                                    {$_("home.dailyMixesEmptyHint", { default: "Analyze your local tracks to generate offline Daily Mixes" })}
                                </span>
                                <span class="mix-banner-meta">
                                    {$audioAnalysisStats.analyzed_count}/{$audioAnalysisStats.total_local} {$_("settings.audioAnalysisAnalyzed", { default: "analyzed" })}
                                </span>
                            </div>
                            <button
                                type="button"
                                class="mix-primary-action-btn"
                                on:click={() => startAudioAnalysisScan(false)}
                            >
                                <Icon name="radio" size={15} />
                                <span>{$_("recs.analyzeLibraryAction", { default: "Analyze Local Library" })}</span>
                            </button>
                        </div>
                    {/if}
                </section>
            {/if}
        </div>
    {:else}
        <section
            class="mobile-mix-section"
            aria-label={$_("home.dailyMixesTitle", { default: "Daily Mixes" })}
        >
            <div class="mobile-mix-header">
                <h2 class="mobile-section-title">
                    {$_("home.dailyMixesTitle", { default: "Daily Mixes" })}
                </h2>
                <button type="button" class="mobile-see-all-btn" on:click={goToDailyMixes}>
                    {$_("common.seeAll", { default: "See all" })}
                </button>
            </div>

            {#if $offlineDailyMixes.length > 0}
                <div class="mobile-mix-track">
                    {#each $offlineDailyMixes as mix (mix.id)}
                        {@const mixTracks = resolveMixTracks(mix, $libraryTracks)}
                        {@const covers = getMixCovers(mixTracks, $failedImageUrls)}
                        {@const artistsSummary = summarizeArtists(mixTracks)}
                        <div
                            class="album-shelf-card"
                            role="button"
                            tabindex="0"
                            aria-label={mix.title}
                            use:longpress={{
                                onLongPress: ({ clientX, clientY }) =>
                                    openMixContextMenu(mix, clientX, clientY),
                            }}
                            on:click={(e) => handleMobileCardClick(e, mix)}
                            on:keydown={(e) => handleMobileCardKeydown(e, mix)}
                        >
                            <div
                                class="card-art"
                                style:view-transition-name={$activeHeroKey === `daily-mix:${mix.id}` ? "active-hero-art" : "none"}
                            >
                                {#if covers.length >= 4}
                                    <div class="mix-collage">
                                        {#each covers as src (src)}
                                            <img
                                                {src}
                                                alt=""
                                                loading="lazy"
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
                                        loading="lazy"
                                        decoding="async"
                                        on:load={() => clearImageFailed(covers[0])}
                                        on:error={() => markImageFailed(covers[0])}
                                    />
                                {:else}
                                    <img
                                        src={generatePlaylistCover(mix.title, { seed: mix.id, size: 256 })}
                                        alt={mix.title}
                                        loading="lazy"
                                        decoding="async"
                                    />
                                {/if}
                                <button
                                    type="button"
                                    class="card-play-btn"
                                    aria-label={`${$_("common.play", { default: "Play" })} ${mix.title}`}
                                    on:click|stopPropagation={() => playOfflineDailyMix(mix, false)}
                                >
                                    <Icon name="play" size={18} />
                                </button>
                            </div>
                            <span class="card-title truncate-text">{mix.title}</span>
                            <span class="card-subtitle truncate-text">
                                {artistsSummary || `${mixTracks.length} ${$_("common.tracks", { default: "tracks" })}`}
                            </span>
                        </div>
                    {/each}
                </div>
            {:else}
                <div class="mobile-mix-state-pad">
                    {#if isScanningAudio}
                        <div class="mix-banner mobile">
                            <div class="mix-banner-copy">
                                <span class="mix-banner-title">
                                    {$_("recs.analyzingLibrary", { default: "Analyzing local library audio..." })}
                                </span>
                                <span class="mix-banner-meta">
                                    {#if $audioAnalysisProgress}
                                        {$audioAnalysisProgress.done}/{$audioAnalysisProgress.total} ({scanPercent}%)
                                    {:else}
                                        {$audioAnalysisStats.analyzed_count}/{$audioAnalysisStats.total_local}
                                    {/if}
                                </span>
                                <div
                                    class="mix-progress-track"
                                    role="progressbar"
                                    aria-label={$_("recs.analyzingLibrary", { default: "Analyzing local library audio..." })}
                                    aria-valuemin="0"
                                    aria-valuemax="100"
                                    aria-valuenow={scanPercent}
                                >
                                    <div class="mix-progress-fill" style="width: {scanPercent}%;"></div>
                                </div>
                            </div>
                            <button
                                type="button"
                                class="mix-secondary-btn mobile"
                                on:click={() => stopAudioAnalysisScan()}
                            >
                                {$_("common.cancel", { default: "Cancel" })}
                            </button>
                        </div>
                    {:else if $offlineMixesLoading}
                        <div class="mix-banner mobile">
                            <span class="mix-banner-meta">
                                {$_("recs.buildingMixes", { default: "Building offline mood mixes..." })}
                            </span>
                        </div>
                    {:else if $offlineMixesError}
                        <div class="mix-banner mobile error" role="alert">
                            <div class="mix-banner-copy">
                                <span class="mix-banner-title">{$_("recs.errorTitle", { default: "Could not load mixes" })}</span>
                                <span class="mix-banner-meta">{$offlineMixesError}</span>
                            </div>
                            <button
                                type="button"
                                class="mix-secondary-btn mobile"
                                on:click={() => loadOfflineDailyMixes()}
                            >
                                {$_("common.retry", { default: "Retry" })}
                            </button>
                        </div>
                    {:else}
                        <div class="mix-banner mobile">
                            <div class="mix-banner-copy">
                                <span class="mix-banner-title">
                                    {$_("home.dailyMixesEmptyHint", { default: "Analyze your local tracks to generate offline Daily Mixes" })}
                                </span>
                                <span class="mix-banner-meta">
                                    {$audioAnalysisStats.analyzed_count}/{$audioAnalysisStats.total_local} {$_("settings.audioAnalysisAnalyzed", { default: "analyzed" })}
                                </span>
                            </div>
                            <button
                                type="button"
                                class="mix-primary-action-btn mobile"
                                on:click={() => startAudioAnalysisScan(false)}
                            >
                                <Icon name="radio" size={15} />
                                <span>{$_("recs.analyzeLibraryAction", { default: "Analyze Local Library" })}</span>
                            </button>
                        </div>
                    {/if}
                </div>
            {/if}
        </section>
    {/if}
{/if}

<style>
    .daily-mixes-desktop {
        min-inline-size: 0;
    }

    .carousel-card-wrapper {
        width: 164px;
        flex-shrink: 0;
        scroll-snap-align: start;
    }

    .mix-collage {
        display: grid;
        grid-template-columns: repeat(2, 1fr);
        grid-template-rows: repeat(2, 1fr);
        width: 100%;
        height: 100%;
    }

    .mix-collage img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .see-all-btn,
    .mobile-see-all-btn {
        background: transparent;
        border: 1px solid transparent;
        border-radius: var(--radius-md, 8px);
        color: var(--text-secondary);
        font-size: var(--font-size-sm, 0.85rem);
        font-weight: var(--font-weight-semibold, 600);
        padding: 6px 10px;
        min-height: 32px;
        cursor: pointer;
        transition: color var(--transition-fast), background-color var(--transition-fast);
    }

    .see-all-btn:hover,
    .mobile-see-all-btn:hover {
        color: var(--text-primary);
        background: var(--bg-surface);
    }

    .mobile-see-all-btn {
        min-height: 44px;
        padding: 8px 12px;
    }

    .see-all-btn:focus-visible,
    .mobile-see-all-btn:focus-visible,
    .mix-primary-action-btn:focus-visible,
    .mix-secondary-btn:focus-visible,
    .album-shelf-card:focus-visible,
    .card-play-btn:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    /* Mobile playlist card matching MobileHome .album-shelf-card */
    .album-shelf-card {
        flex: 0 0 auto;
        width: 148px;
        scroll-snap-align: start;
        background-color: var(--bg-elevated);
        border: 1px solid color-mix(in srgb, var(--border-color) 40%, transparent);
        border-radius: var(--radius-md);
        padding: 10px;
        transition: background-color 0.2s ease;
        cursor: pointer;
        text-align: left;
        color: var(--text-primary);
        -webkit-tap-highlight-color: transparent;
    }

    .album-shelf-card:active {
        background-color: var(--bg-highlight);
    }

    .card-art {
        width: 100%;
        aspect-ratio: 1;
        border-radius: var(--radius-sm);
        overflow: hidden;
        background-color: var(--bg-highlight);
        margin-bottom: 8px;
        position: relative;
    }

    .card-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .card-play-btn {
        position: absolute;
        bottom: 6px;
        right: 6px;
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: 50%;
        border: none;
        background-color: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
        display: flex;
        align-items: center;
        justify-content: center;
        opacity: 0.94;
        cursor: pointer;
        box-shadow: var(--shadow-md);
        transition: transform 0.15s ease;
    }

    .card-play-btn:active {
        transform: scale(0.94);
    }

    .card-title {
        display: block;
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        margin-bottom: 2px;
    }

    .card-subtitle {
        display: block;
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
    }

    .truncate-text {
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    /* Setup / scanning / error states */
    .mix-state-section {
        display: flex;
        flex-direction: column;
        gap: 12px;
    }

    .mix-state-header {
        display: flex;
        align-items: flex-end;
        justify-content: space-between;
        gap: 12px;
    }

    .mix-section-heading {
        margin: 0;
        font-size: clamp(1.15rem, 0.95rem + 0.5vw, 1.375rem);
        font-weight: var(--font-weight-bold, 700);
        letter-spacing: -0.015em;
        color: var(--text-primary);
    }

    .mix-section-subtitle {
        margin: 2px 0 0;
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
    }

    .mix-banner {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 14px;
        flex-wrap: wrap;
        padding: 14px 16px;
        border-radius: var(--radius-lg, 12px);
        background: var(--bg-elevated);
        border: 1px solid var(--border-subtle, var(--border-color));
    }

    .mix-banner.error {
        border-color: color-mix(in srgb, var(--error-color, #ef4444) 55%, var(--border-color));
    }

    .mix-banner-copy {
        display: flex;
        flex-direction: column;
        gap: 4px;
        flex: 1;
        min-inline-size: 200px;
    }

    .mix-banner-title {
        font-size: 0.9rem;
        font-weight: 600;
        color: var(--text-primary);
    }

    .mix-banner-meta {
        font-size: 0.8rem;
        color: var(--text-secondary);
        font-variant-numeric: tabular-nums;
    }

    .mix-progress-track {
        width: 100%;
        max-width: 360px;
        height: 6px;
        margin-top: 4px;
        border-radius: 999px;
        background: var(--bg-highlight);
        overflow: hidden;
    }

    .mix-progress-fill {
        height: 100%;
        background: var(--accent-primary);
        transition: width 150ms ease;
    }

    .mix-primary-action-btn,
    .mix-secondary-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 7px;
        min-height: 36px;
        padding: 0 14px;
        border-radius: var(--radius-md, 8px);
        font-size: 0.84rem;
        font-weight: 600;
        cursor: pointer;
        flex-shrink: 0;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), opacity var(--transition-fast);
    }

    .mix-primary-action-btn {
        background: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
        border: 1px solid transparent;
    }

    .mix-primary-action-btn:hover {
        opacity: 0.92;
    }

    .mix-secondary-btn {
        background: var(--bg-surface);
        color: var(--text-primary);
        border: 1px solid var(--border-subtle, var(--border-color));
    }

    .mix-secondary-btn:hover {
        background: var(--bg-highlight);
    }

    .mix-primary-action-btn.mobile,
    .mix-secondary-btn.mobile {
        min-height: 44px;
        padding: 0 16px;
    }

    /* Mobile shelf layout */
    .mobile-mix-section {
        margin-bottom: var(--spacing-lg, 20px);
    }

    .mobile-mix-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: 0 var(--home-pad-x, 16px) var(--spacing-xs, 8px);
        gap: 8px;
    }

    .mobile-section-title {
        margin: 0;
        font-size: 1.15rem;
        font-weight: var(--font-weight-bold, 700);
        letter-spacing: -0.015em;
        color: var(--text-primary);
    }

    .mobile-mix-track {
        display: flex;
        align-items: stretch;
        gap: 12px;
        overflow-x: auto;
        overscroll-behavior-x: contain;
        scroll-snap-type: x proximity;
        padding: 2px var(--home-pad-x, 16px) 8px;
        scrollbar-width: none;
        -webkit-overflow-scrolling: touch;
    }

    .mobile-mix-track::-webkit-scrollbar {
        display: none;
    }

    .mobile-mix-state-pad {
        padding: 0 var(--home-pad-x, 16px);
    }

    @media (prefers-reduced-motion: reduce) {
        .album-shelf-card,
        .card-play-btn,
        .mix-progress-fill {
            transition: none;
        }
    }
</style>
