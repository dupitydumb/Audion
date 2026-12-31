<script lang="ts">
    import { _ } from "svelte-i18n";
    import { onMount } from "svelte";
    import {
        fetchListenbrainzRecommendations,
        type LbRecommendation,
        type OfflineDailyMix,
        type Track,
    } from "$lib/api/tauri";
    import { appSettings } from "$lib/stores/settings";
    import { playTrack } from "$lib/stores/player";
    import {
        getFullTrack,
        tracks as libraryTracks,
        getTrackAlbumCover,
    } from "$lib/stores/library";
    import {
        goToSettings,
        goToArtistDetail,
        goToDiscover,
        goToDailyMixDetail,
        activeHeroKey,
    } from "$lib/stores/view";
    import { isMobile } from "$lib/stores/mobile";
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
    import MediaCard from "$lib/components/MediaCard.svelte";
    import EmptyState from "$lib/components/EmptyState.svelte";
    import Icon from "$lib/components/Icon.svelte";

    export let mode: "mixes" | "listenbrainz" | "all" = "all";
    export let embedded = false;

    type LoadState = "idle" | "loading" | "done" | "error" | "not-configured";

    let recs: LbRecommendation[] = [];
    let state: LoadState = "idle";
    let errorMessage = "";
    let lbLoadedOnce = false;

    $: showMixes = mode === "mixes" || mode === "all";
    $: showListenBrainz = mode === "listenbrainz" || mode === "all";

    $: scanPercent =
        $audioAnalysisProgress && $audioAnalysisProgress.total > 0
            ? Math.min(
                  100,
                  Math.round(
                      ($audioAnalysisProgress.done / $audioAnalysisProgress.total) * 100,
                  ),
              )
            : 0;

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
            ],
        });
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

    async function loadListenBrainz() {
        if (!$appSettings.listenBrainzEnabled || !$appSettings.listenBrainzTokenSet) {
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

    async function handlePlayRec(rec: LbRecommendation) {
        if (rec.local_track_id !== null) {
            const track = await getFullTrack(rec.local_track_id);
            if (track) {
                playTrack(track);
                return;
            }
        }
        const query = rec.artist_name
            ? `${rec.track_name} ${rec.artist_name}`
            : rec.track_name;
        goToDiscover(query, "search");
    }

    function handleArtistClick(artistName: string) {
        if (artistName) {
            goToArtistDetail(artistName);
        }
    }

    onMount(async () => {
        if (showMixes) {
            await initAudioAnalysisListeners();
            await loadOfflineDailyMixes();
        }
        if (showListenBrainz && !lbLoadedOnce) {
            lbLoadedOnce = true;
            await loadListenBrainz();
        }
    });
</script>

<div class="discover-panel-scroll" class:embedded>
    {#if showMixes}
        <section class="panel-section" aria-label={$_("discover.tabDailyMixes", { default: "Daily Mixes" })}>
            <div class="panel-toolbar">
                <div class="toolbar-copy">
                    {#if !embedded}
                        <h2>{$_("discover.tabDailyMixes", { default: "Daily Mixes" })}</h2>
                    {/if}
                    <p class="toolbar-subtitle">
                        {$_("recs.offlineSubtitle", {
                            default: "Acoustic mood mixes built locally from your library",
                        })}
                    </p>
                </div>
                <div class="toolbar-actions">
                    {#if $audioAnalysisStats.available && $audioAnalysisStats.total_local > 0 && !($audioAnalysisStats.is_scanning || $audioAnalysisProgress)}
                        {#if $audioAnalysisStats.unanalyzed_count > 0}
                            <button
                                type="button"
                                class="btn-secondary"
                                on:click={() => startAudioAnalysisScan(false)}
                            >
                                <Icon name="radio" size={15} />
                                <span>
                                    {$_("recs.analyzeRemaining", {
                                        values: { count: $audioAnalysisStats.unanalyzed_count },
                                        default: `Analyze ${$audioAnalysisStats.unanalyzed_count} remaining`,
                                    })}
                                </span>
                            </button>
                        {:else}
                            <button
                                type="button"
                                class="btn-secondary"
                                on:click={() => startAudioAnalysisScan(true)}
                            >
                                <Icon name="refresh" size={15} />
                                <span>{$_("settings.audioAnalysisRescanAll", { default: "Re-analyze All" })}</span>
                            </button>
                        {/if}
                    {/if}
                    <button
                        type="button"
                        class="btn-secondary"
                        on:click={() => loadOfflineDailyMixes()}
                        aria-label={$_("recs.refresh", { default: "Refresh" })}
                    >
                        <Icon name="refresh" size={15} />
                        <span>{$_("recs.refresh", { default: "Refresh" })}</span>
                    </button>
                </div>
            </div>

            {#if $audioAnalysisStats.is_scanning || $audioAnalysisProgress}
                <div class="analysis-strip">
                    <div class="analysis-strip-info">
                        <span class="analysis-strip-title">
                            {$_("recs.analyzingLibrary", { default: "Analyzing local library audio..." })}
                        </span>
                        <span class="analysis-strip-meta">
                            {#if $audioAnalysisProgress}
                                {$audioAnalysisProgress.done}/{$audioAnalysisProgress.total} ({scanPercent}%) · {$audioAnalysisProgress.current_title}
                            {:else}
                                {$audioAnalysisStats.analyzed_count}/{$audioAnalysisStats.total_local}
                            {/if}
                        </span>
                        <div
                            class="analysis-progress-track"
                            role="progressbar"
                            aria-label={$_("recs.analyzingLibrary", { default: "Analyzing local library audio..." })}
                            aria-valuemin="0"
                            aria-valuemax="100"
                            aria-valuenow={scanPercent}
                        >
                            <div class="analysis-progress-fill" style="width: {scanPercent}%;"></div>
                        </div>
                    </div>
                    <button
                        type="button"
                        class="btn-secondary"
                        on:click={() => stopAudioAnalysisScan()}
                    >
                        {$_("common.cancel", { default: "Cancel" })}
                    </button>
                </div>
            {/if}

            {#if !$audioAnalysisStats.available}
                <EmptyState
                    icon="info"
                    title={$_("recs.offlineUnavailableTitle", { default: "Offline analysis unavailable" })}
                    description={$_("recs.offlineUnavailableDesc", { default: "This build was compiled without the offline audio analysis engine." })}
                />
            {:else if $offlineMixesLoading && $offlineDailyMixes.length === 0}
                <div class="loading-box">
                    <div class="spinner"></div>
                    <p>{$_("recs.buildingMixes", { default: "Building offline mood mixes..." })}</p>
                </div>
            {:else if $offlineMixesError}
                <EmptyState
                    icon="alert-circle"
                    title={$_("recs.errorTitle")}
                    description={$offlineMixesError}
                    actionLabel={$_("common.tryAgain")}
                    onAction={() => loadOfflineDailyMixes()}
                />
            {:else if $offlineDailyMixes.length === 0}
                <EmptyState
                    icon="radio"
                    title={$_("recs.offlineEmptyTitle", { default: "Analyze your library for Offline Daily Mixes" })}
                    description={$_("recs.offlineEmptyDesc", {
                        values: {
                            analyzed: $audioAnalysisStats.analyzed_count,
                            total: $audioAnalysisStats.total_local,
                        },
                        default: `${$audioAnalysisStats.analyzed_count} of ${$audioAnalysisStats.total_local} local tracks analyzed. At least 4 analyzed tracks are needed to group mood mixes and power Track Radio.`,
                    })}
                    actionLabel={$audioAnalysisStats.total_local > 0 && !$audioAnalysisStats.is_scanning
                        ? $_("recs.analyzeLibraryAction", { default: "Analyze Local Library" })
                        : ""}
                    onAction={$audioAnalysisStats.total_local > 0
                        ? () => startAudioAnalysisScan(false)
                        : null}
                />
            {:else if $isMobile}
                <div class="mobile-mixes-grid">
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
                <div class="playlist-card-grid" role="list">
                    {#each $offlineDailyMixes as mix, idx (mix.id)}
                        {@const mixTracks = resolveMixTracks(mix, $libraryTracks)}
                        {@const covers = getMixCovers(mixTracks, $failedImageUrls)}
                        {@const artistsSummary = summarizeArtists(mixTracks)}
                        {@const metaParts = [
                            `${mixTracks.length} ${$_("common.tracks", { default: "tracks" })}`,
                            mix.avg_bpm ? `${Math.round(mix.avg_bpm)} BPM` : null,
                        ].filter(Boolean).join(" · ")}
                        <div
                            class="playlist-card-cell"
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
                                secondaryText={artistsSummary || metaParts}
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
                </div>
            {/if}
        </section>
    {/if}

    {#if showListenBrainz}
        <section class="panel-section" aria-label={$_("discover.tabListenBrainz", { default: "ListenBrainz" })}>
            <div class="panel-toolbar">
                <div class="toolbar-copy">
                    {#if !embedded}
                        <h2>{$_("discover.tabListenBrainz", { default: "ListenBrainz" })}</h2>
                    {/if}
                    <p class="toolbar-subtitle">{$_("recs.subtitle")}</p>
                </div>
                <div class="toolbar-actions">
                    <button
                        type="button"
                        class="btn-secondary"
                        on:click={loadListenBrainz}
                        aria-label={$_("recs.refresh", { default: "Refresh" })}
                    >
                        <Icon name="refresh" size={15} />
                        <span>{$_("recs.refresh", { default: "Refresh" })}</span>
                    </button>
                </div>
            </div>

            {#if state === "idle" || state === "loading"}
                <div class="loading-box">
                    <div class="spinner"></div>
                    <p>{$_("recs.fetching")}</p>
                </div>
            {:else if state === "not-configured"}
                <EmptyState
                    icon="sparkles"
                    title={$_("recs.notConfiguredTitle")}
                    description={$_("recs.notConfiguredDesc")}
                    actionLabel={$_("common.openSettings")}
                    onAction={goToSettings}
                />
            {:else if state === "error"}
                <EmptyState
                    icon="alert-circle"
                    title={$_("recs.errorTitle")}
                    description={errorMessage}
                    actionLabel={$_("common.tryAgain")}
                    onAction={loadListenBrainz}
                />
            {:else if state === "done" && recs.length === 0}
                <EmptyState
                    icon="music"
                    title={$_("recs.emptyTitle")}
                    description={$_("recs.emptyDesc")}
                    actionLabel={$_("recs.checkAgain")}
                    onAction={loadListenBrainz}
                >
                    <a
                        slot="secondary"
                        class="btn-secondary lb-ext-link"
                        href="https://listenbrainz.org"
                        target="_blank"
                        rel="noreferrer"
                    >
                        {$_("recs.viewOnListenBrainz")}
                    </a>
                </EmptyState>
            {:else if state === "done"}
                <div class="lb-track-list" role="list">
                    {#each recs as rec, i (`${rec.recording_mbid || `${rec.artist_name}-${rec.track_name}`}-${i}`)}
                        <div class="lb-track-row" role="listitem">
                            <button
                                type="button"
                                class="lb-row-play"
                                on:click={() => handlePlayRec(rec)}
                                aria-label={rec.local_track_id !== null
                                    ? `${$_("common.play", { default: "Play" })} ${rec.track_name}`
                                    : `${$_("common.search", { default: "Search" })} ${rec.track_name}`}
                            >
                                <span class="lb-index">{i + 1}</span>
                                <span class="lb-play-icon" aria-hidden="true">
                                    <Icon name={rec.local_track_id !== null ? "play" : "search"} size={15} />
                                </span>
                            </button>

                            <div class="lb-row-main">
                                <button
                                    type="button"
                                    class="lb-title-btn"
                                    on:click={() => handlePlayRec(rec)}
                                    title={rec.track_name}
                                >
                                    {rec.track_name}
                                </button>
                                <div class="lb-subline">
                                    <button
                                        type="button"
                                        class="lb-artist-btn"
                                        on:click={() => handleArtistClick(rec.artist_name)}
                                    >
                                        {rec.artist_name}
                                    </button>
                                    {#if rec.release_name}
                                        <span class="lb-sep">·</span>
                                        <span class="lb-album">{rec.release_name}</span>
                                    {/if}
                                </div>
                            </div>

                            <div class="lb-row-meta">
                                {#if rec.local_track_id !== null}
                                    <span class="lb-badge matched">
                                        <Icon name="check" size={12} />
                                        <span>{$_("discover.inLibrary", { default: "In Library" })}</span>
                                    </span>
                                {:else}
                                    <span class="lb-badge">
                                        {$_("discover.tabSearch", { default: "Search" })}
                                    </span>
                                {/if}
                            </div>
                        </div>
                    {/each}
                </div>
            {/if}
        </section>
    {/if}
</div>

<style>
    .discover-panel-scroll {
        flex: 1;
        height: 100%;
        overflow-y: auto;
        overflow-x: hidden;
        padding: var(--spacing-md) var(--spacing-xl) var(--spacing-xl);
        display: flex;
        flex-direction: column;
        gap: var(--spacing-lg);
    }

    .panel-section {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-md);
        flex: 1;
    }

    .panel-toolbar {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-md);
        flex-wrap: wrap;
    }

    .toolbar-copy {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
    }

    .toolbar-copy h2 {
        margin: 0;
        font-size: var(--font-size-xl);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
    }

    .toolbar-subtitle {
        margin: 0;
        font-size: var(--font-size-sm);
        color: var(--text-secondary);
    }

    .toolbar-actions {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        flex-wrap: wrap;
    }

    .analysis-strip {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-md);
        flex-wrap: wrap;
        padding: 12px 16px;
        border-radius: var(--radius-md);
        background: var(--bg-elevated);
        border: 1px solid var(--border-subtle, var(--border-color));
    }

    .analysis-strip-info {
        display: flex;
        flex-direction: column;
        gap: 4px;
        flex: 1;
        min-width: 200px;
    }

    .analysis-strip-title {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .analysis-strip-meta {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
        font-variant-numeric: tabular-nums;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .analysis-progress-track {
        height: 6px;
        width: 100%;
        max-width: 420px;
        border-radius: var(--radius-full);
        background: var(--bg-highlight);
        overflow: hidden;
        margin-top: 2px;
    }

    .analysis-progress-fill {
        height: 100%;
        background: var(--accent-primary);
        transition: width 160ms ease;
    }

    /* Native Audion MediaCard playlist grid */
    .playlist-card-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(175px, 1fr));
        gap: var(--spacing-md);
    }

    .playlist-card-cell {
        min-width: 0;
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

    /* Mobile 2-column playlist grid matching MobileHome .album-shelf-card */
    .mobile-mixes-grid {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 12px;
        padding-bottom: var(--bottom-chrome-inset, 84px);
    }

    .album-shelf-card {
        background-color: var(--bg-elevated);
        border: 1px solid color-mix(in srgb, var(--border-color) 40%, transparent);
        border-radius: var(--radius-md);
        padding: 10px;
        transition: background-color 0.2s ease;
        cursor: pointer;
        text-align: left;
        color: var(--text-primary);
        min-width: 0;
        -webkit-tap-highlight-color: transparent;
    }

    .album-shelf-card:active {
        background-color: var(--bg-highlight);
    }

    .album-shelf-card:focus-visible,
    .card-play-btn:focus-visible,
    .lb-row-play:focus-visible,
    .lb-title-btn:focus-visible,
    .lb-artist-btn:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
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

    /* Loading state */
    .loading-box {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: var(--spacing-md);
        padding: var(--spacing-xl);
        min-height: 220px;
        color: var(--text-secondary);
    }

    .spinner {
        width: 30px;
        height: 30px;
        border: 3px solid var(--bg-highlight);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: spin 0.8s linear infinite;
    }

    @keyframes spin {
        to {
            transform: rotate(360deg);
        }
    }

    /* ListenBrainz track rows styled like Audion TrackList / Discover rows */
    .lb-ext-link {
        text-decoration: none;
    }

    .lb-track-list {
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .lb-track-row {
        display: grid;
        grid-template-columns: 44px minmax(0, 1fr) auto;
        align-items: center;
        gap: var(--spacing-sm);
        padding: 8px 12px;
        border-radius: var(--radius-md);
        transition: background-color var(--transition-fast);
    }

    .lb-track-row:hover {
        background: var(--bg-surface);
    }

    .lb-row-play {
        width: 36px;
        height: 36px;
        border-radius: var(--radius-full);
        border: none;
        background: transparent;
        color: var(--text-subdued);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        position: relative;
    }

    .lb-play-icon {
        display: none;
        color: var(--text-primary);
    }

    .lb-track-row:hover .lb-index,
    .lb-row-play:focus-visible .lb-index {
        display: none;
    }

    .lb-track-row:hover .lb-play-icon,
    .lb-row-play:focus-visible .lb-play-icon {
        display: inline-flex;
    }

    .lb-index {
        font-size: var(--font-size-sm);
        font-variant-numeric: tabular-nums;
    }

    .lb-row-main {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
    }

    .lb-title-btn {
        all: unset;
        cursor: pointer;
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        text-align: left;
    }

    .lb-title-btn:hover {
        text-decoration: underline;
    }

    .lb-subline {
        display: flex;
        align-items: center;
        gap: 6px;
        min-width: 0;
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
    }

    .lb-artist-btn {
        all: unset;
        cursor: pointer;
        color: var(--text-secondary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        max-width: 45%;
    }

    .lb-artist-btn:hover {
        color: var(--text-primary);
        text-decoration: underline;
    }

    .lb-sep {
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .lb-album {
        color: var(--text-subdued);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        min-width: 0;
    }

    .lb-row-meta {
        display: flex;
        align-items: center;
        flex-shrink: 0;
    }

    .lb-badge {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        padding: 3px 10px;
        border-radius: var(--radius-full);
        background: var(--bg-elevated);
        border: 1px solid var(--border-subtle, var(--border-color));
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-medium);
        color: var(--text-secondary);
    }

    .lb-badge.matched {
        background: var(--accent-subtle);
        border-color: transparent;
        color: var(--accent-primary);
    }

    :global(html.layout-mobile) .discover-panel-scroll {
        padding: var(--spacing-sm) var(--spacing-md) var(--spacing-lg);
    }

    :global(html.layout-mobile) .lb-row-play {
        width: 44px;
        height: 44px;
    }

    :global(html.layout-mobile) .lb-track-row {
        padding: 8px 6px;
    }

    @media (max-width: 768px) {
        .discover-panel-scroll {
            padding: var(--spacing-md);
        }
    }
</style>
