<script lang="ts">
    import { onMount, onDestroy } from "svelte";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
    import { artistPictureCache, getCachedArtistPicture } from "$lib/plugins/artist-picture";
    import {
        tracks,
        albums,
        playlists as libraryPlaylists,
        getAlbumCoverFromTracks,
        getTrackAlbumCover,
    } from "$lib/stores/library";
    import {
        getTracksByAlbum,
        getPlaylistTracks,
        type Album,
        type Playlist,
        type Track,
    } from "$lib/api/tauri";
    import {
        addAndScanMusicFolder,
        rescanLibraryFromHome,
    } from "$lib/stores/homeLibraryActions";
    import {
        playTracks,
        currentAlbumId,
        currentTrackId,
        currentPlaylistId,
        isPlaying,
        togglePlay,
    } from "$lib/stores/player";
    import {
        goToAlbumDetail,
        goToArtistDetail,
        goToPlaylistDetail,
        activeHeroKey,
        goToSettings,
        goToLikedSongs,
        goToSubsonic,
        goToListenBrainz,
    } from "$lib/stores/view";
    import { contextMenu, isStatsWrappedOpen } from "$lib/stores/ui";
    import { isScanning } from "$lib/stores/progressiveScan";
    import { isTV, mobileSearchOpen } from "$lib/stores/mobile";
    import { subsonicConnected } from "$lib/stores/subsonic";
    import { customArtworks } from "$lib/stores/customArtwork";
    import { appSettings } from "$lib/stores/settings";
    import { pluginDrawerOpen } from "$lib/stores/plugin-drawer";
    import { dismissHint } from "$lib/stores/onboarding";
    import { uiSlotManager } from "$lib/plugins/ui-slots";
    import { hapticImpact, hapticSelection } from "$lib/utils/haptics";
    import { likedTrackIds } from "$lib/stores/liked";
    import { pinnedItems } from "$lib/stores/pinned";
    import { playlistCovers } from "$lib/stores/playlistCovers";
    import { homeLayout, homePreset } from "$lib/stores/homeLayout";
    import {
        topTracks,
        topAlbums,
        topArtists,
        recentlyPlayed,
        continueListening,
        recentlyAddedAlbums,
        statsSummary,
        recentPlayContexts,
        isLoadingActivity,
        activityError,
        loadActivityData,
    } from "$lib/stores/activity";
    import {
        getCachedCharts,
        getHomeGreetingKey,
        selectQuickPlayAlbums,
        dedupeRecentlyAddedAlbums,
        selectSpotlightAlbum,
        selectPickUpNextTracks,
    } from "$lib/stores/home";
    import type { ChartData, AudionApiTrack } from "$lib/api/audion-api";
    import { buildAlbumContextMenu, buildTrackContextMenu, isTrackUnavailable } from "$lib/menus/contextMenus";
    import { longpress } from "$lib/actions/longpress";
    import ArtistLinks from "$lib/components/ArtistLinks.svelte";
    import HomeSpotlight from "$lib/components/desktophome/HomeSpotlight.svelte";
    import StatsPulseStrip from "$lib/components/desktophome/StatsPulseStrip.svelte";
    import StatsWidget from "$lib/components/desktophome/StatsWidget.svelte";
    import CustomizeMenu from "$lib/components/desktophome/CustomizeMenu.svelte";
    import EmptyState from "./EmptyState.svelte";
    import SyncStatus from "./SyncStatus.svelte";
    import Icon from "$lib/components/Icon.svelte";
    import { _, locale } from "svelte-i18n";

    $: currentMonthName = new Intl.DateTimeFormat($locale || "en", { month: "long" }).format(new Date());
    $: greetingKey = getHomeGreetingKey();

    let showCustomizeMenu = false;
    let charts: ChartData[] = [];
    let loadingCharts = false;
    let chartsLoaded = false;
    let homeSettled = false;
    let expandedCharts: Record<string, boolean> = {};

    $: chartsSectionVisible = $homeLayout.some((s) => s.id === "charts" && s.visible);

    async function loadChartsIfEnabled() {
        if ($appSettings.offlineMode || !chartsSectionVisible) {
            loadingCharts = false;
            return;
        }
        if (chartsLoaded || loadingCharts) return;
        loadingCharts = true;
        try {
            charts = await getCachedCharts();
            chartsLoaded = true;
        } finally {
            loadingCharts = false;
        }
    }

    $: if (homeSettled && chartsSectionVisible && !$appSettings.offlineMode && !chartsLoaded) {
        void loadChartsIfEnabled();
    }
    let hasPluginActions = false;

    // Pull-to-refresh rescan gesture state
    let homeScrollEl: HTMLDivElement | null = null;
    let ptrStartY = 0;
    let ptrPull = 0;
    let ptrActive = false;
    let ptrReady = false;

    function handlePtrStart(e: TouchEvent) {
        if ($isScanning || e.touches.length !== 1) return;
        if (homeScrollEl && homeScrollEl.scrollTop > 1) return;
        ptrStartY = e.touches[0].clientY;
        ptrPull = 0;
        ptrReady = false;
        ptrActive = true;
    }

    function handlePtrMove(e: TouchEvent) {
        if (!ptrActive || e.touches.length !== 1) return;
        if (homeScrollEl && homeScrollEl.scrollTop > 1) {
            ptrActive = false;
            ptrPull = 0;
            return;
        }
        const dy = e.touches[0].clientY - ptrStartY;
        if (dy <= 6) {
            ptrPull = 0;
            return;
        }
        ptrPull = Math.min(76, dy * 0.45);
        const nowReady = ptrPull >= 52;
        if (nowReady && !ptrReady) {
            ptrReady = true;
            hapticImpact("light");
        } else if (!nowReady && ptrReady) {
            ptrReady = false;
        }
    }

    function handlePtrEnd() {
        if (!ptrActive) return;
        const trigger = ptrReady && !$isScanning;
        ptrActive = false;
        ptrReady = false;
        ptrPull = 0;
        if (trigger) {
            void handleRescan();
        }
    }

    function openHomeLibraryMenu(e: MouseEvent) {
        hapticSelection();
        const items: import("$lib/stores/ui").ContextMenuItem[] = [];

        if (!isLibraryEmpty) {
            items.push({
                label: $_("home.customize", { default: "Customize Home" }),
                icon: "sliders",
                action: () => {
                    showCustomizeMenu = true;
                },
            });
        }

        if (hasPluginActions) {
            items.push({
                label: $_("nav.actions", { default: "Actions" }),
                icon: "zap",
                action: () => {
                    dismissHint("plugin-drawer");
                    pluginDrawerOpen.set(true);
                },
            });
        }

        if (items.length > 0) {
            items.push({ type: "separator" });
        }

        items.push({
            label: $_("settings.addFolder", { default: "Add Music Folder" }),
            icon: "folder",
            disabled: $isScanning,
            action: () => {
                void handleAddFolder();
            },
        });

        if (!isLibraryEmpty) {
            items.push({
                label: $isScanning
                    ? $_("common.scanning")
                    : $_("settings.rescan", { default: "Rescan Library" }),
                icon: "refresh",
                disabled: $isScanning,
                action: () => {
                    void handleRescan();
                },
            });
        }

        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items,
        });
    }

    let deferredLoadTimer: ReturnType<typeof setTimeout> | null = null;

    onMount(() => {
        hasPluginActions = uiSlotManager.getSlotContent("playerbar:menu").length > 0;
        deferredLoadTimer = setTimeout(() => {
            deferredLoadTimer = null;
            homeSettled = true;
            loadActivityData();
            void loadChartsIfEnabled();
        }, 200);
    });

    onDestroy(() => {
        if (deferredLoadTimer) clearTimeout(deferredLoadTimer);
    });

    $: playingAlbumId = $currentAlbumId;
    $: playingTrackId = $currentTrackId;
    $: playing = $isPlaying;
    $: pausedAlbumId = !playing ? playingAlbumId : null;
    $: pausedTrackId = !playing ? playingTrackId : null;

    $: quickPlayAlbums = selectQuickPlayAlbums($topAlbums, $albums, 6);
    $: spotlight = selectSpotlightAlbum({
        currentAlbumId: playingAlbumId,
        recentPlayContexts: $recentPlayContexts,
        topAlbums: $topAlbums,
        libraryAlbums: $albums,
    });
    $: pickUpNextTracks = selectPickUpNextTracks(
        $recentlyPlayed,
        $continueListening,
        spotlight?.album.id ?? null,
        4,
    );
    $: displayAddedAlbums = dedupeRecentlyAddedAlbums(
        $recentlyAddedAlbums,
        $homePreset === "editorial" && spotlight ? [spotlight.album] : quickPlayAlbums,
    );
    $: topTrackList = $topTracks.map((t) => t.track);

    $: pinnedAlbums = $pinnedItems.albums
        .map((id) => $albums.find((a) => a.id === id))
        .filter((a): a is Album => !!a);

    $: pinnedPlaylists = $pinnedItems.playlists
        .map((id) => $libraryPlaylists.find((p) => p.id === id))
        .filter((p): p is Playlist => !!p);

    $: pinnedItemsList = [
        ...pinnedAlbums.map((album) => ({ type: "album" as const, id: album.id, data: album })),
        ...pinnedPlaylists.map((playlist) => ({ type: "playlist" as const, id: playlist.id, data: playlist })),
    ];

    $: isLibraryEmpty = $tracks.length === 0 && $albums.length === 0 && pinnedItemsList.length === 0;

    // Reassign reactive getters so custom artwork updates re-render images immediately
    $: getAlbumArt = (album: Album): string | null => {
        void $customArtworks;
        return getAlbumCoverFromTracks(album.id);
    };

    $: getTrackArt = (track: Track): string | null => {
        void $customArtworks;
        return getTrackAlbumCover(track.id);
    };

    $: getArtistPic = (name: string): string | null => {
        void $artistPictureCache;
        return getCachedArtistPicture(name) || null;
    };

    function getArtistInitial(name: string): string {
        const trimmed = (name || "").trim();
        return trimmed ? trimmed.charAt(0).toUpperCase() : "?";
    }

    function initialsFromName(name: string): string {
        if (!name) return "PL";
        const parts = name.trim().split(/\s+/);
        return parts.slice(0, 2).map((p) => p[0]?.toUpperCase() ?? "").join("") || name.slice(0, 2).toUpperCase();
    }

    function hashToColor(str: string): string {
        let h = 0;
        for (let i = 0; i < str.length; i++) h = (h << 5) - h + str.charCodeAt(i);
        return `hsl(${Math.abs(h) % 360} 30% 30%)`;
    }

    function generateSvgCover(name: string, size = 256): string {
        const initials = initialsFromName(name);
        const bg = hashToColor(name || "playlist");
        const svg =
            `<svg xmlns='http://www.w3.org/2000/svg' width='${size}' height='${size}' viewBox='0 0 ${size} ${size}'>` +
            `<rect width='100%' height='100%' fill='${bg}'/>` +
            `<text x='50%' y='50%' dominant-baseline='middle' text-anchor='middle' font-family='Inter, system-ui, sans-serif' font-size='${Math.floor(size / 3)}' fill='white' font-weight='700'>${initials}</text>` +
            `</svg>`;
        return `data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(svg)))}`;
    }

    function getPlaylistCover(playlist: Playlist): string {
        return $playlistCovers?.[playlist.id] ?? playlist.cover_url ?? generateSvgCover(playlist.name || "Playlist");
    }

    async function playAlbum(album: Album) {
        if (playingAlbumId === album.id) {
            togglePlay();
            return;
        }
        try {
            const albumTracks = await getTracksByAlbum(album.id);
            if (albumTracks.length > 0) {
                playTracks(albumTracks, 0, {
                    type: "album",
                    albumId: album.id,
                    displayName: album.name,
                });
            }
        } catch (err) {
            console.error("Failed to play album:", err);
        }
    }

    async function playPlaylist(playlist: Playlist) {
        if ($currentPlaylistId === playlist.id && $isPlaying) {
            togglePlay();
            return;
        }
        try {
            const playlistTracks = await getPlaylistTracks(playlist.id);
            if (playlistTracks.length > 0) {
                playTracks(playlistTracks, 0, {
                    type: "playlist",
                    playlistId: playlist.id,
                    displayName: playlist.name,
                });
            }
        } catch (err) {
            console.error("Failed to play playlist:", err);
        }
    }

    function handlePlayRecentlyPlayed(index: number) {
        playTracks($recentlyPlayed, index);
    }

    function handlePlayContinueListening(index: number) {
        playTracks($continueListening, index);
    }

    function handlePlayTopTrack(index: number) {
        playTracks(topTrackList, index);
    }

    function playApiTrack(apiTrack: AudionApiTrack, chartItems: AudionApiTrack[]) {
        const mappedTracks = chartItems.map((t) => ({
            id: t.id,
            title: t.title,
            artist: t.artist,
            album: t.album || "",
            album_id: null,
            duration: (t.durationMs || 0) / 1000,
            path: t.tidalId ? `tidal://${t.tidalId}` : "",
            cover_url: t.coverUrl,
            source_type: "tidal",
            external_id: t.tidalId,
        } as unknown as Track));

        const index = chartItems.findIndex((t) => t.id === apiTrack.id);
        playTracks(mappedTracks, index);
    }

    function toggleChartExpanded(key: string) {
        expandedCharts = { ...expandedCharts, [key]: !expandedCharts[key] };
    }

    function openAlbumMenu(album: Album, x: number, y: number) {
        contextMenu.set({
            visible: true,
            x,
            y,
            items: buildAlbumContextMenu({
                album,
                showPlay: true,
                showGoToArtist: true,
                showPin: true,
                surface: "home",
                onPlay: playAlbum,
                t: $_,
            }),
        });
    }

    function openTrackMenu(track: Track, index: number, list: Track[], x: number, y: number) {
        contextMenu.set({
            visible: true,
            x,
            y,
            items: buildTrackContextMenu({
                track,
                trackIndex: index,
                sortedTracks: list,
                isUnavailable: isTrackUnavailable(track),
                variant: "home",
                t: $_,
            }),
        });
    }

    function handleKeydown(e: KeyboardEvent, callback: () => void) {
        if (e.target !== e.currentTarget) return;
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            callback();
        }
    }

    function handleContainerClick(e: MouseEvent, callback: () => void) {
        const target = e.target as HTMLElement;
        if (target.closest(".link") || target.closest("button")) {
            return;
        }
        callback();
    }

    function syncTvArtistTabindex(node: HTMLElement, tv: boolean) {
        let observer: MutationObserver | null = null;

        const apply = (isTvMode: boolean) => {
            const chips = node.querySelectorAll<HTMLElement>(
                '[role="button"] .artist-chip, [role="button"] .artist-tap-more'
            );
            for (const el of chips) {
                if (isTvMode) {
                    el.setAttribute("tabindex", "-1");
                } else if (el.classList.contains("artist-tap-more")) {
                    el.setAttribute("tabindex", "0");
                } else {
                    el.removeAttribute("tabindex");
                }
            }
        };

        const setup = (isTvMode: boolean) => {
            observer?.disconnect();
            observer = null;
            apply(isTvMode);
            if (isTvMode) {
                observer = new MutationObserver(() => apply(true));
                observer.observe(node, { childList: true, subtree: true });
            }
        };

        setup(tv);

        return {
            update(nextTv: boolean) {
                setup(nextTv);
            },
            destroy() {
                observer?.disconnect();
            },
        };
    }

    async function handleAddFolder() {
        await addAndScanMusicFolder($_);
    }

    async function handleRescan() {
        await rescanLibraryFromHome($_);
    }
</script>

<div
    class="mobile-home"
    bind:this={homeScrollEl}
    use:syncTvArtistTabindex={$isTV}
    on:touchstart|passive={handlePtrStart}
    on:touchmove|passive={handlePtrMove}
    on:touchend|passive={handlePtrEnd}
    on:touchcancel|passive={handlePtrEnd}
>
    {#if ptrPull > 8}
        <div
            class="ptr-indicator"
            class:ready={ptrReady}
            style="height: {ptrPull}px; opacity: {Math.min(1, ptrPull / 48)};"
            aria-hidden="true"
        >
            <span class="ptr-icon" style="transform: rotate({Math.round(ptrPull * 3.2)}deg);">
                <Icon name="refresh" size={16} />
            </span>
            <span>{ptrReady ? $_("settings.rescan", { default: "Release to rescan" }) : $_("common.pullToRefresh", { default: "Pull to rescan" })}</span>
        </div>
    {/if}

    <!-- Top Greeting + Search, Actions, Customize, Settings -->
    <header class="home-header">
        <h1>{$_(`home.${greetingKey}`)}</h1>
        <div class="header-actions">
            {#if $isScanning}
                <div class="scanning-indicator">
                    <div class="scanning-spinner"></div>
                    <span>{$_("common.scanning")}</span>
                </div>
            {/if}
            <SyncStatus variant="mobile" size={20} />
            <button
                type="button"
                class="header-icon-btn"
                on:click={() => {
                    hapticSelection();
                    mobileSearchOpen.set(true);
                }}
                title={$_("common.search")}
                aria-label={$_("common.search")}
            >
                <Icon name="search" size={20} />
            </button>
            <button
                type="button"
                class="header-icon-btn"
                on:click={goToSettings}
                title={$_("sidebar.settings")}
                aria-label={$_("sidebar.settings")}
            >
                <Icon name="settings" size={20} />
            </button>
            {#if !isLibraryEmpty || hasPluginActions}
                <button
                    type="button"
                    class="header-icon-btn"
                    on:click|stopPropagation={openHomeLibraryMenu}
                    title={$_("common.more", { default: "Library actions" })}
                    aria-label={$_("common.more", { default: "Library actions" })}
                >
                    <Icon name="more-vertical" size={20} />
                </button>
            {/if}
        </div>
    </header>

    {#if showCustomizeMenu}
        <CustomizeMenu on:close={() => (showCustomizeMenu = false)} />
    {/if}

    {#if isLibraryEmpty}
        {#if $isScanning}
            <div class="empty-home">
                <div class="empty-scanning">
                    <div class="scanning-spinner large"></div>
                    <span>{$_("common.scanningMusic")}</span>
                </div>
            </div>
        {:else}
            <EmptyState
                icon="folder"
                title={$_("home.welcomeTitle")}
                description={$_("home.welcomeDescription")}
                actionLabel={$_("sidebar.addMusicFolder")}
                onAction={handleAddFolder}
            />
        {/if}
    {:else}
        <!-- Single-Row Listening Shortcut Strip (Liked Songs, Recap, Subsonic, ListenBrainz) -->
        <div class="quick-access-chips" aria-label="Quick shortcuts">
            <button type="button" class="quick-chip" on:click={goToLikedSongs}>
                <span class="chip-icon accent">
                    <Icon name="heart-filled" size={16} />
                </span>
                <span>{$_("sidebar.likedSongs")}</span>
                {#if $likedTrackIds.size > 0}
                    <span class="chip-count">{$likedTrackIds.size}</span>
                {/if}
            </button>

            <button type="button" class="quick-chip" on:click={() => isStatsWrappedOpen.set(true)}>
                <span class="chip-icon">
                    <Icon name="bar-chart-2" size={16} />
                </span>
                <span>{$_("home.recap", { values: { month: currentMonthName } })}</span>
            </button>

            {#if $subsonicConnected}
                <button type="button" class="quick-chip" on:click={goToSubsonic}>
                    <span class="chip-icon">
                        <Icon name="radio" size={16} />
                    </span>
                    <span>{$_("sidebar.subsonic", { default: "Subsonic" })}</span>
                </button>
            {/if}

            {#if $appSettings.listenBrainzEnabled && $appSettings.listenBrainzTokenSet}
                <button type="button" class="quick-chip" on:click={goToListenBrainz}>
                    <span class="chip-icon">
                        <Icon name="compass" size={16} />
                    </span>
                    <span>{$_("sidebar.recommendations")}</span>
                </button>
            {/if}
        </div>

        {#if $statsSummary && $statsSummary.total_plays > 0}
            <div class="home-section-pad pulse-pad">
                <StatsPulseStrip statsSummary={$statsSummary} />
            </div>
        {/if}

        {#if $activityError}
            <div class="home-section-pad">
                <div class="activity-status-banner error" role="alert">
                    <Icon name="alert-circle" size={16} />
                    <span>{$_("home.activityError", { default: "Could not load listening history." })}</span>
                    <button type="button" class="status-retry-btn" on:click={() => loadActivityData()}>
                        {$_("common.retry", { default: "Retry" })}
                    </button>
                </div>
            </div>
        {:else if $isLoadingActivity && $recentlyPlayed.length === 0 && $topAlbums.length === 0}
            <p class="activity-loading-note home-section-pad" role="status">
                {$_("home.loadingActivity", { default: "Loading your listening history..." })}
            </p>
        {/if}

        <!-- Customizable Home Sections (shared order/visibility with Desktop) -->
        {#each $homeLayout as section (section.id)}
            {#if section.visible}
                {#if section.id === "stats"}
                    {#if $statsSummary && $statsSummary.total_plays > 0}
                        <div class="home-section-pad">
                            <StatsWidget statsSummary={$statsSummary} />
                        </div>
                    {/if}
                {:else if section.id === "pinned"}
                    {#if pinnedItemsList.length > 0}
                        <section class="carousel-section">
                            <h2 class="section-title">{$_("home.pinned")}</h2>
                            <div class="carousel-container">
                                {#each pinnedItemsList as item (item.type + ":" + item.id)}
                                    {@const isAlbum = item.type === "album"}
                                    {@const isNowPlaying = isAlbum
                                        ? playingAlbumId === item.id && playing
                                        : $currentPlaylistId === item.id && playing}
                                    {@const isPaused = isAlbum
                                        ? pausedAlbumId === item.id
                                        : $currentPlaylistId === item.id && !playing}
                                    <div
                                        class="album-shelf-card"
                                        role="button"
                                        tabindex="0"
                                        aria-label={item.data.name}
                                        use:longpress={{
                                            onLongPress: ({ clientX, clientY }) =>
                                                isAlbum && openAlbumMenu(item.data, clientX, clientY),
                                        }}
                                        on:click={(e) =>
                                            handleContainerClick(e, () =>
                                                isAlbum
                                                    ? goToAlbumDetail(item.id)
                                                    : goToPlaylistDetail(item.id, item.data.name),
                                            )}
                                        on:keydown={(e) =>
                                            handleKeydown(e, () =>
                                                isAlbum
                                                    ? goToAlbumDetail(item.id)
                                                    : goToPlaylistDetail(item.id, item.data.name),
                                            )}
                                    >
                                        <div
                                            class="card-art"
                                            style:view-transition-name={$activeHeroKey === (isAlbum ? `album:${item.id}` : `playlist:${item.id}`) ? "active-hero-art" : "none"}
                                        >
                                            {#if isAlbum}
                                                {@const albumArt = getAlbumArt(item.data)}
                                                {#if albumArt && !$failedImageUrls.has(albumArt)}
                                                    <img src={albumArt} alt={item.data.name} loading="lazy" decoding="async" on:error={() => markImageFailed(albumArt)} />
                                                {:else}
                                                    <div class="art-placeholder">
                                                        <Icon name="disc" size={24} />
                                                    </div>
                                                {/if}
                                            {:else}
                                                {@const plCover = getPlaylistCover(item.data)}
                                                <img
                                                    src={$failedImageUrls.has(plCover) ? generateSvgCover(item.data.name || "Playlist", 256) : plCover}
                                                    alt={item.data.name}
                                                    loading="lazy"
                                                    decoding="async"
                                                    on:error={() => markImageFailed(plCover)}
                                                />
                                            {/if}
                                            <button
                                                type="button"
                                                class="card-play-btn"
                                                class:active={isNowPlaying || isPaused}
                                                aria-label={isNowPlaying ? $_("common.pause") : $_("common.play")}
                                                on:click|stopPropagation={() =>
                                                    isAlbum ? playAlbum(item.data) : playPlaylist(item.data)}
                                            >
                                                <Icon name={isNowPlaying ? "pause" : "play"} size={18} />
                                            </button>
                                        </div>
                                        <span class="card-title truncate-text" class:accent={isNowPlaying || isPaused}>{item.data.name}</span>
                                        <span class="card-subtitle truncate-text">
                                            {#if isAlbum}
                                                <ArtistLinks
                                                    artist={item.data.artist || $_("common.unknownArtist")}
                                                    artists={item.data.artists}
                                                    compact
                                                    tapMenu
                                                    on:select={(e) => goToArtistDetail(e.detail)}
                                                />
                                            {:else}
                                                {$_("common.playlist")}
                                            {/if}
                                        </span>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "quickplay"}
                    {#if $homePreset === "editorial" && spotlight}
                        <div class="home-section-pad">
                            <HomeSpotlight
                                {spotlight}
                                pickUpNext={pickUpNextTracks}
                                {playingAlbumId}
                                {pausedAlbumId}
                                {playingTrackId}
                                {pausedTrackId}
                                {playing}
                                onPlayAlbum={playAlbum}
                                onPlayTrack={(_track, index, list) => playTracks(list, index)}
                                onAlbumContextMenu={(album, e) => {
                                    e.preventDefault();
                                    openAlbumMenu(album, e.clientX, e.clientY);
                                }}
                                onTrackContextMenu={(track, index, list, e) => {
                                    e.preventDefault();
                                    openTrackMenu(track, index, list, e.clientX, e.clientY);
                                }}
                                onAlbumLongPress={(album, x, y) => openAlbumMenu(album, x, y)}
                                onTrackLongPress={(track, index, list, x, y) => openTrackMenu(track, index, list, x, y)}
                            />
                        </div>
                    {:else if quickPlayAlbums.length > 0}
                        <div class="quick-play-grid">
                            {#each quickPlayAlbums as album (album.id)}
                                {@const isNowPlaying = playingAlbumId === album.id && playing}
                                {@const isPaused = pausedAlbumId === album.id}
                                <div
                                    class="quick-play-card"
                                    class:now-playing={isNowPlaying}
                                    class:paused={isPaused}
                                    role="button"
                                    tabindex="0"
                                    aria-label={album.name}
                                    use:longpress={{
                                        onLongPress: ({ clientX, clientY }) => openAlbumMenu(album, clientX, clientY),
                                    }}
                                    on:click={(e) => handleContainerClick(e, () => goToAlbumDetail(album.id))}
                                    on:keydown={(e) => handleKeydown(e, () => goToAlbumDetail(album.id))}
                                >
                                        <button
                                            type="button"
                                            class="quick-play-art"
                                            style:view-transition-name={$activeHeroKey === `album:${album.id}` ? "active-hero-art" : "none"}
                                            aria-label={isNowPlaying ? $_("common.pause") : $_("common.play")}
                                            on:click|stopPropagation={() => playAlbum(album)}
                                        >
                                            {#if getAlbumArt(album) && !$failedImageUrls.has(getAlbumArt(album) || '')}
                                                <img src={getAlbumArt(album)} alt={album.name} loading="lazy" decoding="async" on:error={() => markImageFailed(getAlbumArt(album))} />
                                            {:else}
                                                <div class="art-placeholder-sm">
                                                    <Icon name="disc" size={16} />
                                                </div>
                                            {/if}
                                        <span class="quick-play-overlay" class:visible={isNowPlaying || isPaused} aria-hidden="true">
                                            <Icon name={isNowPlaying ? "pause" : "play"} size={14} />
                                        </span>
                                    </button>
                                    <span class="quick-play-name truncate-text" class:accent={isNowPlaying || isPaused}>
                                        {album.name}
                                    </span>
                                </div>
                            {/each}
                        </div>
                    {/if}
                {:else if section.id === "recent"}
                    {#if $recentlyPlayed.length > 0}
                        <section class="carousel-section wide-cards">
                            <h2 class="section-title">{$_("home.recentlyPlayed")}</h2>
                            <div class="carousel-container">
                                {#each $recentlyPlayed.slice(0, 12) as track, i (`${track.id}-${i}`)}
                                    {@const isNowPlaying = playingTrackId === track.id && playing}
                                    {@const isPaused = pausedTrackId === track.id}
                                    <div
                                        class="wide-card"
                                        class:active={isNowPlaying || isPaused}
                                        role="button"
                                        tabindex="0"
                                        aria-label={track.title || "Unknown"}
                                        use:longpress={{
                                            onLongPress: ({ clientX, clientY }) =>
                                                openTrackMenu(track, i, $recentlyPlayed.slice(0, 12), clientX, clientY),
                                        }}
                                        on:click={(e) => handleContainerClick(e, () => handlePlayRecentlyPlayed(i))}
                                        on:keydown={(e) => handleKeydown(e, () => handlePlayRecentlyPlayed(i))}
                                    >
                                        <div class="wide-card-art">
                                            {#if getTrackArt(track) && !$failedImageUrls.has(getTrackArt(track) || '')}
                                                <img src={getTrackArt(track)} alt={track.title} loading="lazy" decoding="async" on:error={() => markImageFailed(getTrackArt(track))} />
                                            {:else}
                                                <div class="art-placeholder-sm">
                                                    <Icon name="music" size={20} />
                                                </div>
                                            {/if}
                                        </div>
                                        <div class="wide-card-info">
                                            <span class="card-title truncate-text" class:accent={isNowPlaying || isPaused}>
                                                {track.title || "Unknown"}
                                            </span>
                                            <span class="card-subtitle truncate-text">
                                                <ArtistLinks
                                                    artist={track.artist}
                                                    artists={track.artists}
                                                    compact
                                                    tapMenu
                                                    on:select={(e) => goToArtistDetail(e.detail)}
                                                />
                                            </span>
                                        </div>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "continue"}
                    {#if $continueListening.length > 0}
                        <section class="carousel-section wide-cards">
                            <h2 class="section-title">{$_("home.continueListening")}</h2>
                            <div class="carousel-container">
                                {#each $continueListening.slice(0, 10) as track, i (`${track.id}-${i}`)}
                                    {@const isNowPlaying = playingTrackId === track.id && playing}
                                    {@const isPaused = pausedTrackId === track.id}
                                    <div
                                        class="wide-card"
                                        class:active={isNowPlaying || isPaused}
                                        role="button"
                                        tabindex="0"
                                        aria-label={track.album || track.title || "Unknown"}
                                        use:longpress={{
                                            onLongPress: ({ clientX, clientY }) =>
                                                openTrackMenu(track, i, $continueListening.slice(0, 10), clientX, clientY),
                                        }}
                                        on:click={(e) =>
                                            handleContainerClick(e, () => handlePlayContinueListening(i))}
                                        on:keydown={(e) =>
                                            handleKeydown(e, () => handlePlayContinueListening(i))}
                                    >
                                        <div class="wide-card-art">
                                            {#if getTrackArt(track) && !$failedImageUrls.has(getTrackArt(track) || '')}
                                                <img src={getTrackArt(track)} alt={track.album || track.title} loading="lazy" decoding="async" on:error={() => markImageFailed(getTrackArt(track))} />
                                            {:else}
                                                <div class="art-placeholder-sm">
                                                    <Icon name="music" size={20} />
                                                </div>
                                            {/if}
                                        </div>
                                        <div class="wide-card-info">
                                            <span class="card-title truncate-text" class:accent={isNowPlaying || isPaused}>
                                                {track.album || track.title || "Unknown"}
                                            </span>
                                            <span class="card-subtitle truncate-text">
                                                {track.title || track.artist || ""}
                                            </span>
                                        </div>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "added"}
                    {#if displayAddedAlbums.length > 0}
                        <section class="carousel-section">
                            <h2 class="section-title">{$_("home.recentlyAdded")}</h2>
                            <div class="carousel-container">
                                {#each displayAddedAlbums.slice(0, 16) as album (album.id)}
                                    {@const isNowPlaying = playingAlbumId === album.id && playing}
                                    {@const isPaused = pausedAlbumId === album.id}
                                    <div
                                        class="album-shelf-card"
                                        role="button"
                                        tabindex="0"
                                        aria-label={album.name}
                                        use:longpress={{
                                            onLongPress: ({ clientX, clientY }) => openAlbumMenu(album, clientX, clientY),
                                        }}
                                        on:click={(e) => handleContainerClick(e, () => goToAlbumDetail(album.id))}
                                        on:keydown={(e) => handleKeydown(e, () => goToAlbumDetail(album.id))}
                                    >
                                        <div
                                            class="card-art"
                                            style:view-transition-name={$activeHeroKey === `album:${album.id}` ? "active-hero-art" : "none"}
                                        >
                                            {#if getAlbumArt(album) && !$failedImageUrls.has(getAlbumArt(album) || '')}
                                                <img src={getAlbumArt(album)} alt={album.name} loading="lazy" decoding="async" on:error={() => markImageFailed(getAlbumArt(album))} />
                                            {:else}
                                                <div class="art-placeholder">
                                                    <Icon name="disc" size={24} />
                                                </div>
                                            {/if}
                                            <button
                                                type="button"
                                                class="card-play-btn"
                                                class:active={isNowPlaying || isPaused}
                                                aria-label={isNowPlaying ? $_("common.pause") : $_("common.play")}
                                                on:click|stopPropagation={() => playAlbum(album)}
                                            >
                                                <Icon name={isNowPlaying ? "pause" : "play"} size={18} />
                                            </button>
                                        </div>
                                        <span class="card-title truncate-text" class:accent={isNowPlaying || isPaused}>{album.name}</span>
                                        <span class="card-subtitle truncate-text link">
                                            <ArtistLinks
                                                artist={album.artist || $_("common.unknownArtist")}
                                                artists={album.artists}
                                                compact
                                                tapMenu
                                                on:select={(e) => goToArtistDetail(e.detail)}
                                            />
                                        </span>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "topArtists"}
                    {#if $topArtists.length > 0}
                        <section class="carousel-section">
                            <h2 class="section-title">{$_("home.sections.topArtists", { default: "Top Artists" })}</h2>
                            <div class="carousel-container">
                                {#each $topArtists.slice(0, 12) as entry (String(entry.artist))}
                                    {@const artistName = String(entry.artist)}
                                    {@const pic = getArtistPic(artistName)}
                                    <button
                                        type="button"
                                        class="mobile-artist-card"
                                        on:click={() => goToArtistDetail(artistName)}
                                        aria-label={`${artistName}, ${$_("home.playsCount", { values: { count: entry.play_count } })}`}
                                    >
                                        <span class="mobile-artist-avatar">
                                            {#if pic && !$failedImageUrls.has(pic)}
                                                <img
                                                    src={pic}
                                                    alt={artistName}
                                                    loading="lazy"
                                                    decoding="async"
                                                    on:load={() => clearImageFailed(pic)}
                                                    on:error={() => markImageFailed(pic)}
                                                />
                                            {:else}
                                                <span class="mobile-artist-initial" aria-hidden="true">
                                                    {getArtistInitial(artistName)}
                                                </span>
                                            {/if}
                                        </span>
                                        <span class="mobile-artist-name truncate-text">{artistName}</span>
                                        <span class="mobile-artist-plays">
                                            {$_("home.playsCount", { values: { count: entry.play_count } })}
                                        </span>
                                    </button>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "topTracks"}
                    {#if $topTracks.length > 0}
                        <section class="list-section">
                            <h2 class="section-title">{$_("home.yourTopSongs")}</h2>
                            <div class="top-songs-list">
                                {#each $topTracks.slice(0, 5) as { track, play_count }, i (`${track.id}-${i}`)}
                                    {@const isNowPlaying = playingTrackId === track.id && playing}
                                    {@const isPaused = pausedTrackId === track.id}
                                    <div
                                        class="top-song-item"
                                        class:active={isNowPlaying || isPaused}
                                        role="button"
                                        tabindex="0"
                                        aria-label={track.title || "Unknown"}
                                        use:longpress={{
                                            onLongPress: ({ clientX, clientY }) =>
                                                openTrackMenu(track, i, topTrackList.slice(0, 5), clientX, clientY),
                                        }}
                                        on:click={(e) => handleContainerClick(e, () => handlePlayTopTrack(i))}
                                        on:keydown={(e) => handleKeydown(e, () => handlePlayTopTrack(i))}
                                    >
                                        <div class="song-rank" class:accent={isNowPlaying || isPaused}>{i + 1}</div>
                                        <div class="song-art">
                                            {#if getTrackArt(track) && !$failedImageUrls.has(getTrackArt(track) || '')}
                                                <img src={getTrackArt(track)} alt={track.title} loading="lazy" decoding="async" on:error={() => markImageFailed(getTrackArt(track))} />
                                            {:else}
                                                <div class="art-placeholder-xs">
                                                    <Icon name="music" size={16} />
                                                </div>
                                            {/if}
                                        </div>
                                        <div class="song-info">
                                            <span class="song-title truncate-text" class:accent={isNowPlaying || isPaused}>
                                                {track.title || "Unknown"}
                                            </span>
                                            <span class="song-subtitle truncate-text">
                                                <ArtistLinks
                                                    artist={track.artist}
                                                    artists={track.artists}
                                                    compact
                                                    tapMenu
                                                    on:select={(e) => goToArtistDetail(e.detail)}
                                                />
                                            </span>
                                        </div>
                                        <div class="song-count">{play_count}</div>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "topAlbums"}
                    {#if $topAlbums.length > 0}
                        <section class="list-section">
                            <h2 class="section-title">{$_("home.mostPlayedAlbums")}</h2>
                            <div class="top-songs-list">
                                {#each $topAlbums.slice(0, 5) as { album, play_count }, i (`${album.id}-${i}`)}
                                    {@const isNowPlaying = playingAlbumId === album.id && playing}
                                    {@const isPaused = pausedAlbumId === album.id}
                                    <div
                                        class="top-song-item"
                                        class:active={isNowPlaying || isPaused}
                                        role="button"
                                        tabindex="0"
                                        aria-label={album.name}
                                        use:longpress={{
                                            onLongPress: ({ clientX, clientY }) => openAlbumMenu(album, clientX, clientY),
                                        }}
                                        on:click={(e) => handleContainerClick(e, () => goToAlbumDetail(album.id))}
                                        on:keydown={(e) => handleKeydown(e, () => goToAlbumDetail(album.id))}
                                    >
                                        <div class="song-rank" class:accent={isNowPlaying || isPaused}>{i + 1}</div>
                                        <div
                                            class="song-art"
                                            style:view-transition-name={$activeHeroKey === `album:${album.id}` ? "active-hero-art" : "none"}
                                        >
                                            {#if getAlbumArt(album) && !$failedImageUrls.has(getAlbumArt(album) || '')}
                                                <img src={getAlbumArt(album)} alt={album.name} loading="lazy" decoding="async" on:error={() => markImageFailed(getAlbumArt(album))} />
                                            {:else}
                                                <div class="art-placeholder-xs">
                                                    <Icon name="disc" size={16} />
                                                </div>
                                            {/if}
                                        </div>
                                        <div class="song-info">
                                            <span class="song-title truncate-text" class:accent={isNowPlaying || isPaused}>
                                                {album.name}
                                            </span>
                                            <span class="song-subtitle truncate-text">
                                                <ArtistLinks
                                                    artist={album.artist}
                                                    artists={album.artists}
                                                    compact
                                                    tapMenu
                                                    on:select={(e) => goToArtistDetail(e.detail)}
                                                />
                                            </span>
                                        </div>
                                        <div class="song-count">{play_count}</div>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "charts"}
                    {#if loadingCharts}
                        <section class="carousel-section charts-section" aria-busy="true" aria-label={$_("home.musicCharts")}>
                            <h2 class="section-title">{$_("home.musicCharts")}</h2>
                            <div class="carousel-container">
                                {#each Array(2) as _}
                                    <div class="chart-card chart-card-skeleton">
                                        <div class="chart-card-header">
                                            <div class="chart-skeleton-title shimmer-box"></div>
                                        </div>
                                        <div class="chart-card-items">
                                            {#each Array(3) as _}
                                                <div class="chart-mini-row">
                                                    <div class="mini-art shimmer-box"></div>
                                                    <div class="mini-info">
                                                        <div class="chart-skeleton-line shimmer-box"></div>
                                                        <div class="chart-skeleton-line short shimmer-box"></div>
                                                    </div>
                                                </div>
                                            {/each}
                                        </div>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {:else if charts.length > 0}
                        <section class="carousel-section charts-section">
                            <h2 class="section-title">{$_("home.musicCharts")}</h2>
                            <div class="carousel-container">
                                {#each charts as chart, i (`${chart.type || chart.displayName}-${i}`)}
                                    {@const chartKey = chart.type || chart.displayName}
                                    {@const isExpanded = !!expandedCharts[chartKey]}
                                    <div class="chart-card">
                                        <div class="chart-card-header">
                                            <h3>{chart.displayName}</h3>
                                            {#if chart.items && chart.items.length > 3}
                                                <button
                                                    type="button"
                                                    class="chart-expand-btn"
                                                    on:click={() => toggleChartExpanded(chartKey)}
                                                >
                                                    {isExpanded ? $_("common.showLess", { default: "Less" }) : $_("home.viewAll")}
                                                </button>
                                            {/if}
                                        </div>
                                        <div class="chart-card-items">
                                            {#if chart.items}
                                                {#each isExpanded ? chart.items.slice(0, 10) : chart.items.slice(0, 3) as item, itemIdx (`${item.id}-${itemIdx}`)}
                                                    {@const isNowPlaying = String(playingTrackId) === String(item.id) && playing}
                                                    <div
                                                        class="chart-mini-row"
                                                        class:active={isNowPlaying}
                                                        role="button"
                                                        tabindex="0"
                                                        aria-label={`${item.title} - ${item.artist}`}
                                                        on:click={(e) => handleContainerClick(e, () => playApiTrack(item, chart.items))}
                                                        on:keydown={(e) => handleKeydown(e, () => playApiTrack(item, chart.items))}
                                                    >
                                                        <div class="mini-art">
                                                            {#if item.coverUrl && !$failedImageUrls.has(item.coverUrl)}
                                                                <img
                                                                    src={item.coverUrl}
                                                                    alt={item.title}
                                                                    loading="lazy"
                                                                    decoding="async"
                                                                    on:error={() => markImageFailed(item.coverUrl)}
                                                                />
                                                            {:else}
                                                                <div class="mini-art-placeholder">
                                                                    <Icon name="music" size={18} />
                                                                </div>
                                                            {/if}
                                                        </div>
                                                        <div class="mini-info">
                                                            <span class="mini-title truncate-text" class:accent={isNowPlaying}>{item.title}</span>
                                                            <span class="mini-artist truncate-text">{item.artist}</span>
                                                        </div>
                                                        <div class="mini-play" class:accent={isNowPlaying}>
                                                            <Icon name={isNowPlaying ? "pause" : "play"} size={15} />
                                                        </div>
                                                    </div>
                                                {/each}
                                            {/if}
                                        </div>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {/if}
            {/if}
        {/each}
    {/if}
</div>

<style>
    .mobile-home {
        --home-pad-x: var(--spacing-md);
        flex: 1;
        overflow-y: auto;
        overflow-x: hidden;
        background-color: var(--bg-base);
        -webkit-overflow-scrolling: touch;
        -webkit-tap-highlight-color: transparent;
        user-select: none;
        scroll-padding-block: 16px;
        padding-bottom: var(--spacing-lg);
    }

    .ptr-indicator {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 8px;
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        color: var(--text-subdued);
        overflow: hidden;
    }

    .ptr-indicator.ready {
        color: var(--accent-primary);
    }

    .ptr-icon {
        display: inline-flex;
        align-items: center;
        justify-content: center;
    }

    .home-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: var(--spacing-md) var(--home-pad-x) var(--spacing-sm);
        gap: 8px;
    }

    .home-header h1 {
        font-size: clamp(1.1875rem, 5vw, 1.5rem);
        font-weight: var(--font-weight-bold);
        letter-spacing: -0.025em;
        color: var(--text-primary);
        margin: 0;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .header-actions {
        display: flex;
        align-items: center;
        gap: 0;
        flex-shrink: 0;
    }

    .header-icon-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-secondary);
        background: none;
        border: none;
        cursor: pointer;
        transition: background-color var(--transition-fast), color var(--transition-fast);
        -webkit-tap-highlight-color: transparent;
    }

    .header-icon-btn:hover,
    .header-icon-btn:active {
        color: var(--text-primary);
        background-color: var(--surface-subtle-hover);
    }

    .scanning-indicator {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        color: var(--accent-primary);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-medium);
        padding: 0 var(--spacing-xs);
    }

    .scanning-spinner {
        width: 16px;
        height: 16px;
        border: 2px solid color-mix(in srgb, var(--accent-primary), transparent 70%);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: spin 0.8s linear infinite;
    }

    .scanning-spinner.large {
        width: 24px;
        height: 24px;
        border-width: 3px;
    }

    @keyframes spin {
        to { transform: rotate(360deg); }
    }

    /* ===== Single-Row Horizontal Listening Shortcut Strip ===== */
    .quick-access-chips {
        display: flex;
        flex-wrap: nowrap;
        overflow-x: auto;
        align-items: center;
        gap: 8px;
        padding: 2px var(--home-pad-x) var(--spacing-md);
        scrollbar-width: none;
        -webkit-overflow-scrolling: touch;
    }

    .quick-access-chips::-webkit-scrollbar {
        display: none;
    }

    .quick-chip {
        flex: 0 0 auto;
        display: inline-flex;
        align-items: center;
        gap: 7px;
        min-height: 44px;
        padding: 8px 14px;
        border-radius: var(--radius-full);
        background-color: var(--bg-surface);
        border: 1px solid color-mix(in srgb, var(--border-color) 60%, transparent);
        color: var(--text-primary);
        font-size: 0.84rem;
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        white-space: nowrap;
        transition: background-color var(--transition-fast), border-color var(--transition-fast);
        -webkit-tap-highlight-color: transparent;
    }

    .quick-chip:active {
        background-color: var(--bg-highlight);
    }

    .chip-icon {
        display: inline-flex;
        align-items: center;
        color: var(--text-secondary);
    }

    .chip-icon.spinning :global(svg) {
        animation: spin 0.85s linear infinite;
    }

    .quick-chip:disabled {
        opacity: 0.55;
        cursor: wait;
    }

    .chip-icon.accent {
        color: var(--accent-primary);
    }

    .chip-count {
        font-size: 0.72rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-secondary);
        font-variant-numeric: tabular-nums;
        background: var(--bg-highlight);
        padding: 1px 7px;
        border-radius: var(--radius-full);
    }

    .home-section-pad {
        padding: 0 var(--home-pad-x) var(--spacing-md);
    }

    /* ===== Quick Play Grid (2-col compact cards) ===== */
    .quick-play-grid {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 8px;
        padding: 0 var(--home-pad-x) var(--spacing-lg);
    }

    .quick-play-card {
        display: flex;
        align-items: center;
        gap: 10px;
        background-color: var(--bg-surface);
        border: 1px solid color-mix(in srgb, var(--border-color) 45%, transparent);
        border-radius: var(--radius-md);
        overflow: hidden;
        height: 56px;
        cursor: pointer;
        transition: background-color 0.2s ease, border-color 0.2s ease;
        padding: 0;
        text-align: left;
        color: var(--text-primary);
        -webkit-tap-highlight-color: transparent;
    }

    .quick-play-card:active {
        background-color: var(--bg-highlight);
    }

    .quick-play-card.now-playing,
    .quick-play-card.paused {
        border-color: color-mix(in srgb, var(--accent-primary) 50%, var(--border-color));
    }

    .quick-play-art {
        position: relative;
        width: 56px;
        height: 56px;
        flex-shrink: 0;
        overflow: hidden;
        border: none;
        padding: 0;
        background: var(--bg-highlight);
        cursor: pointer;
        display: flex;
        align-items: center;
        justify-content: center;
        color: inherit;
    }

    .quick-play-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .quick-play-overlay {
        position: absolute;
        inset: 0;
        display: flex;
        align-items: center;
        justify-content: center;
        background: rgba(0, 0, 0, 0.45);
        color: #ffffff;
        opacity: 0;
        transition: opacity 0.15s ease;
    }

    .quick-play-overlay.visible,
    .quick-play-art:hover .quick-play-overlay {
        opacity: 1;
    }

    .quick-play-name {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        padding-right: 10px;
        flex: 1;
        min-width: 0;
    }

    .accent {
        color: var(--accent-primary);
    }

    /* ===== Carousel Section ===== */
    .carousel-section {
        margin-bottom: var(--spacing-lg);
    }

    .section-title {
        font-size: 1.25rem;
        font-weight: var(--font-weight-bold);
        letter-spacing: -0.02em;
        color: var(--text-primary);
        padding: 0 var(--home-pad-x);
        margin: 0 0 var(--spacing-sm);
    }

    .carousel-container {
        display: flex;
        overflow-x: auto;
        gap: 12px;
        padding: 2px var(--home-pad-x) var(--spacing-sm);
        scroll-padding-inline: var(--home-pad-x);
        scroll-snap-type: x mandatory;
        -webkit-overflow-scrolling: touch;
        scrollbar-width: none;
    }

    .carousel-container::-webkit-scrollbar {
        display: none;
    }

    /* ===== Mobile Top Artists Strip ===== */
    .mobile-artist-card {
        flex: 0 0 92px;
        width: 92px;
        scroll-snap-align: start;
        background: none;
        border: none;
        padding: 4px;
        border-radius: var(--radius-lg);
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: flex-start;
        text-align: center;
        gap: 6px;
        cursor: pointer;
        color: var(--text-primary);
        -webkit-tap-highlight-color: transparent;
    }

    .mobile-artist-card:active {
        background: var(--surface-subtle);
    }

    .mobile-artist-card:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    .mobile-artist-avatar {
        width: 84px;
        height: 84px;
        flex-shrink: 0;
        border-radius: var(--radius-full);
        overflow: clip;
        background: var(--bg-surface);
        border: 1px solid var(--border-subtle, var(--border-color));
        display: flex;
        align-items: center;
        justify-content: center;
    }

    .mobile-artist-avatar img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .mobile-artist-initial {
        font-size: 1.4rem;
        font-weight: var(--font-weight-bold, 700);
        color: var(--text-secondary);
        line-height: 1;
        user-select: none;
    }

    .mobile-artist-name {
        width: 100%;
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold, 600);
        line-height: 1.3;
        color: var(--text-primary);
    }

    .mobile-artist-plays {
        width: 100%;
        font-size: var(--font-size-xs);
        line-height: 1.25;
        color: var(--text-subdued);
        font-variant-numeric: tabular-nums;
        margin-block-start: -3px;
    }

    /* ===== Album / Pinned Card ===== */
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

    .art-placeholder,
    .art-placeholder-sm,
    .art-placeholder-xs {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        background-color: var(--bg-highlight);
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

    /* ===== Wide Card Style (Recently Played / Continue Listening) ===== */
    .wide-card {
        flex: 0 0 auto;
        width: 240px;
        scroll-snap-align: start;
        background-color: var(--bg-elevated);
        border: 1px solid color-mix(in srgb, var(--border-color) 40%, transparent);
        border-radius: var(--radius-md);
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 8px;
        transition: background-color 0.2s ease, border-color 0.2s ease;
        -webkit-tap-highlight-color: transparent;
    }

    .wide-card.active {
        border-color: color-mix(in srgb, var(--accent-primary) 50%, var(--border-color));
    }

    .wide-card:active {
        background-color: var(--bg-highlight);
    }

    .wide-card-art {
        width: 58px;
        height: 58px;
        border-radius: var(--radius-sm);
        overflow: hidden;
        flex-shrink: 0;
        background-color: var(--bg-highlight);
    }

    .wide-card-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .wide-card-info {
        flex: 1;
        min-width: 0;
    }

    /* ===== Ranked List Section ===== */
    .list-section {
        margin-bottom: var(--spacing-lg);
    }

    .top-songs-list {
        display: flex;
        flex-direction: column;
        padding: 0 var(--home-pad-x);
        gap: 4px;
    }

    .top-song-item {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 8px;
        border-radius: var(--radius-md);
        cursor: pointer;
        transition: background-color 0.18s ease;
        -webkit-tap-highlight-color: transparent;
    }

    .top-song-item.active {
        background-color: color-mix(in srgb, var(--accent-primary) 10%, transparent);
    }

    .top-song-item:active {
        background-color: var(--bg-highlight);
    }

    .song-rank {
        width: 24px;
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-bold);
        color: var(--text-subdued);
        text-align: center;
        font-variant-numeric: tabular-nums;
    }

    .song-art {
        width: 48px;
        height: 48px;
        border-radius: 6px;
        overflow: hidden;
        flex-shrink: 0;
        background-color: var(--bg-highlight);
    }

    .song-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .song-info {
        flex: 1;
        min-width: 0;
    }

    .song-title {
        display: block;
        font-size: 0.9375rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .song-subtitle {
        display: block;
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
    }

    .song-count {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        color: var(--accent-primary);
        font-variant-numeric: tabular-nums;
    }

    /* ===== Charts Carousel ===== */
    .chart-card {
        width: 280px;
        background: var(--bg-elevated);
        border: 1px solid color-mix(in srgb, var(--border-color) 45%, transparent);
        border-radius: var(--radius-lg);
        padding: 14px;
        flex-shrink: 0;
        display: flex;
        flex-direction: column;
        gap: 12px;
    }

    .chart-card-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
    }

    .chart-card-header h3 {
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-bold);
        margin: 0;
        color: var(--text-primary);
    }

    .chart-expand-btn {
        background: none;
        border: none;
        padding: 6px 10px;
        min-height: 44px;
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        color: var(--accent-primary);
        cursor: pointer;
    }

    .chart-card-items {
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .chart-mini-row {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 6px;
        border-radius: var(--radius-sm);
        cursor: pointer;
        transition: background-color 0.2s ease;
    }

    .chart-mini-row.active {
        background-color: color-mix(in srgb, var(--accent-primary) 12%, transparent);
    }

    .chart-mini-row:active {
        background-color: var(--bg-highlight);
    }

    .mini-art {
        width: 44px;
        height: 44px;
        border-radius: 6px;
        overflow: hidden;
        background: var(--bg-highlight);
        flex-shrink: 0;
    }

    .mini-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .mini-art-placeholder {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
    }

    .mini-info {
        display: flex;
        flex-direction: column;
        flex: 1;
        min-width: 0;
    }

    .mini-title {
        font-size: 0.85rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .mini-artist {
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
    }

    .mini-play {
        color: var(--text-subdued);
    }

    .mini-play.accent {
        color: var(--accent-primary);
    }

    /* Skeleton Loader */
    .chart-skeleton-title {
        width: 140px;
        height: 18px;
        border-radius: var(--radius-sm);
    }

    .chart-skeleton-line {
        height: 12px;
        width: 80%;
        border-radius: var(--radius-sm);
    }

    .chart-skeleton-line.short {
        width: 55%;
        margin-top: 6px;
    }

    .shimmer-box {
        position: relative;
        overflow: hidden;
        background: var(--surface-subtle-hover);
    }

    .shimmer-box::after {
        content: "";
        position: absolute;
        inset: 0;
        background: linear-gradient(90deg, transparent 0%, rgba(255, 255, 255, 0.07) 50%, transparent 100%);
        animation: chart-shimmer 1.4s infinite;
    }

    @keyframes chart-shimmer {
        from { transform: translateX(-100%); }
        to { transform: translateX(100%); }
    }

    .empty-home {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        padding: var(--spacing-xl);
        min-height: 300px;
    }

    .empty-scanning {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        color: var(--accent-primary);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-medium);
    }

    .header-icon-btn:focus-visible,
    .quick-chip:focus-visible,
    .quick-play-card:focus-visible,
    .album-shelf-card:focus-visible,
    .wide-card:focus-visible,
    .top-song-item:focus-visible,
    .chart-mini-row:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    /* ===== Landscape Tablet & Smart TV Overrides ===== */
    :global(html.layout-wide-mobile) .mobile-home {
        --home-pad-x: 24px;
    }

    :global(html.layout-tv) .mobile-home {
        --home-pad-x: var(--tv-overscan-x, 24px);
    }

    :global(html.layout-wide-mobile) .quick-play-grid,
    :global(html.layout-tv) .quick-play-grid {
        grid-template-columns: repeat(3, minmax(0, 1fr));
        gap: 10px;
    }

    :global(html.layout-tv) .quick-play-card {
        height: 64px;
    }

    :global(html.layout-tv) .quick-play-art {
        width: 64px;
        height: 64px;
    }

    :global(html.layout-wide-mobile) .top-songs-list,
    :global(html.layout-tv) .top-songs-list {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 8px 16px;
    }

    :global(html.layout-tv) .home-header h1 {
        font-size: 2rem;
    }

    :global(html.layout-tv) .section-title {
        font-size: 1.4rem;
    }

    .pulse-pad {
        margin-top: -6px;
        margin-bottom: 4px;
    }

    .activity-status-banner {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 10px;
        padding: 10px 14px;
        border-radius: var(--radius-md);
        background: var(--bg-surface);
        border: 1px solid color-mix(in srgb, var(--error-color) 40%, var(--border-color));
        color: var(--text-primary);
        font-size: var(--font-size-sm);
    }

    .activity-status-banner.error :global(svg) {
        color: var(--error-color);
        flex-shrink: 0;
    }

    .status-retry-btn {
        margin-inline-start: auto;
        min-height: 44px;
        padding: 0 14px;
        border-radius: var(--radius-md);
        border: 1px solid var(--border-subtle, var(--border-color));
        background: var(--bg-elevated);
        color: var(--text-primary);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
    }

    .activity-loading-note {
        margin: 0;
        font-size: var(--font-size-sm);
        color: var(--text-subdued);
    }

    /* ===== Intermediate Tablet Portrait & Landscape ===== */
    @media (min-width: 640px) {
        .album-shelf-card {
            width: 168px;
        }

        .wide-card {
            width: 260px;
        }
    }

    :global(html.layout-tv) .album-shelf-card {
        width: 180px;
    }

    :global(html.layout-tv) .wide-card {
        width: 280px;
    }

    :global(html.layout-tv) .chart-card {
        width: 320px;
    }
</style>
