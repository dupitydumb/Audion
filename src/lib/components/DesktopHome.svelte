<script lang="ts">
    import { onMount } from "svelte";
    import { formatDuration, type Track, type Album, type Playlist, getPlaylistTracks, getTracksByAlbum } from "$lib/api/tauri";
    import {
        addAndScanMusicFolder,
        rescanLibraryFromHome,
    } from "$lib/stores/homeLibraryActions";
    import ArtistLinks from "$lib/components/ArtistLinks.svelte";
    import {
        playTracks,
        currentAlbumId,
        currentTrackId,
        currentPlaylistId,
        isPlaying,
        togglePlay,
    } from "$lib/stores/player";
    import { contextMenu } from "$lib/stores/ui";
    import {
        tracks as libraryTracks,
        albums as libraryAlbums,
        playlists as libraryPlaylists,
        getAlbumCoverFromTracks,
        getTrackAlbumCover,
    } from "$lib/stores/library";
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
    import { goToAlbumDetail, goToArtistDetail, goToPlaylistDetail, goToSubsonic, goToListenBrainz, activeHeroKey } from "$lib/stores/view";
    import { isStatsWrappedOpen } from "$lib/stores/ui";
    import { isScanning } from "$lib/stores/progressiveScan";
    import { subsonicConnected } from "$lib/stores/subsonic";
    import { appSettings } from "$lib/stores/settings";
    import MediaCard from "./MediaCard.svelte";
    import EmptyState from "./EmptyState.svelte";
    import { onDestroy } from "svelte";
    import { saveScroll, getScroll } from "$lib/stores/scrollMemory";
    import type { ChartData } from "$lib/api/audion-api";
    import {
        getCachedCharts,
        getHomeGreetingKey,
        selectQuickPlayAlbums,
        dedupeRecentlyAddedAlbums,
        selectSpotlightAlbum,
        selectPickUpNextTracks,
    } from "$lib/stores/home";
    import { _, locale } from "svelte-i18n";
    import { pinnedItems } from "$lib/stores/pinned";
    import { playlistCovers } from "$lib/stores/playlistCovers";
    import { homeLayout, homePreset } from "$lib/stores/homeLayout";
    import { buildAlbumContextMenu, buildTrackContextMenu, isTrackUnavailable } from "$lib/menus/contextMenus";
    import QuickPlayGrid from "./desktophome/QuickPlayGrid.svelte";
    import HomeSpotlight from "./desktophome/HomeSpotlight.svelte";
    import HomeShelf from "./desktophome/HomeShelf.svelte";
    import TopArtistsStrip from "./desktophome/TopArtistsStrip.svelte";
    import StatsPulseStrip from "./desktophome/StatsPulseStrip.svelte";
    import StatsWidget from "./desktophome/StatsWidget.svelte";
    import CustomizeMenu from "./desktophome/CustomizeMenu.svelte";
    import TopTracks from "./desktophome/TopTracks.svelte";
    import TopAlbums from "./desktophome/TopAlbums.svelte";
    import ChartsSection from "./desktophome/ChartsSection.svelte";
    import Icon from "$lib/components/Icon.svelte";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";

    let homeEl: HTMLDivElement;
    let currentScrollTop = 0;
    let deferredLoadTimer: ReturnType<typeof setTimeout> | null = null;

    function restoreHomeScroll(node: HTMLElement) {
        const saved = getScroll("home");
        if (saved > 0) {
            node.scrollTop = saved;
        }
    }

    onDestroy(() => {
        if (deferredLoadTimer) clearTimeout(deferredLoadTimer);
        saveScroll("home", currentScrollTop);
    });

    $: currentMonthName = new Intl.DateTimeFormat($locale || 'en', { month: 'long' }).format(new Date());

    $: greetingKey = getHomeGreetingKey();

    let showCustomizeMenu = false;

    let charts: ChartData[] = [];
    let loadingCharts = false;
    let chartsLoaded = false;
    let homeSettled = false;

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

    onMount(() => {
        deferredLoadTimer = setTimeout(() => {
            deferredLoadTimer = null;
            homeSettled = true;
            loadActivityData();
            void loadChartsIfEnabled();
        }, 180);
    });

    // Playback state
    $: playingAlbumId = $currentAlbumId;
    $: playingTrackId = $currentTrackId;
    $: playing = $isPlaying;
    $: pausedAlbumId = !playing ? playingAlbumId : null;
    $: pausedTrackId = !playing ? playingTrackId : null;

    // Derived lists
    $: quickPlayAlbums = selectQuickPlayAlbums($topAlbums, $libraryAlbums, 6);
    $: spotlight = selectSpotlightAlbum({
        currentAlbumId: playingAlbumId,
        recentPlayContexts: $recentPlayContexts,
        topAlbums: $topAlbums,
        libraryAlbums: $libraryAlbums,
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
    $: isLibraryEmpty = $libraryTracks.length === 0 && $libraryAlbums.length === 0;

    $: topTrackList = $topTracks.map((t) => t.track);

    // Pinned Items
    $: pinnedAlbums = $pinnedItems.albums
        .map(id => $libraryAlbums.find(a => a.id === id))
        .filter((a): a is Album => !!a);

    $: pinnedPlaylists = $pinnedItems.playlists
        .map(id => $libraryPlaylists.find(p => p.id === id))
        .filter((p): p is Playlist => !!p);

    $: pinnedItemsList = [
        ...pinnedAlbums.map(album => ({ type: 'album' as const, id: album.id, data: album })),
        ...pinnedPlaylists.map(playlist => ({ type: 'playlist' as const, id: playlist.id, data: playlist }))
    ];

    async function playPlaylist(playlist: Playlist) {
        if ($currentPlaylistId === playlist.id && $isPlaying) {
            togglePlay();
            return;
        }
        try {
            const tracks = await getPlaylistTracks(playlist.id);
            if (tracks.length > 0) {
                playTracks(tracks, 0, {
                    type: "playlist",
                    playlistId: playlist.id,
                    displayName: playlist.name,
                });
            }
        } catch (err) {
            console.error("Failed to play playlist:", err);
        }
    }

    function initialsFromName(name: string): string {
        if (!name) return "PL";
        const parts = name.trim().split(/\s+/);
        return (
            parts
                .slice(0, 2)
                .map((p) => p[0]?.toUpperCase() ?? "")
                .join("") || name.slice(0, 2).toUpperCase()
        );
    }

    function hashToColor(str: string): string {
        let h = 0;
        for (let i = 0; i < str.length; i++)
            h = (h << 5) - h + str.charCodeAt(i);
        return `hsl(${Math.abs(h) % 360} 30% 30%)`;
    }

    function generateSvgCover(name: string, size = 512): string {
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
        return (
            $playlistCovers?.[playlist.id] ??
            playlist.cover_url ??
            generateSvgCover(playlist.name || "Playlist", 512)
        );
    }

    // Quick-play card: play button clicks play the album,
    // clicks anywhere else on the card navigate to album detail.
    async function playAlbum(album: Album) {
        if (playingAlbumId === album.id) {
            togglePlay();
            return;
        }
        try {
            const tracks = await getTracksByAlbum(album.id);
            if (tracks.length > 0) {
                playTracks(tracks, 0, {
                    type: "album",
                    albumId: album.id,
                    displayName: album.name,
                });
            }
        } catch (err) {
            console.error("Failed to play album:", err);
        }
    }

    function playRecentTrack(track: Track, index: number) {
        playTracks($recentlyPlayed, index);
    }

    function playContinueListeningTrack(track: Track, index: number) {
        playTracks($continueListening, index);
    }

    function playTopTrack(track: Track, index: number) {
        playTracks(topTrackList, index);
    }


    // Interaction helpers
    function handleContainerClick(e: MouseEvent, callback: () => void) {
        if (
            (e.target as HTMLElement).closest(".link") ||
            (e.target as HTMLElement).closest("button")
        )
            return;
        callback();
    }

    function handleKeyActivate(e: KeyboardEvent, action: () => void) {
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            action();
        }
    }

    async function handleAddFolder() {
        await addAndScanMusicFolder($_);
    }

    async function handleRescan() {
        await rescanLibraryFromHome($_);
    }

    function albumContextMenu(album: Album, e: MouseEvent) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildAlbumContextMenu({
                album,
                showPlay: true,
                showGoToArtist: true,
                showPin: false,
                surface: "home",
                onPlay: playAlbum,
                t: $_,
            }),
        });
    }

    function trackContextMenu(
        track: Track,
        index: number,
        trackList: Track[],
        e: MouseEvent,
    ) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildTrackContextMenu({
                track,
                trackIndex: index,
                sortedTracks: trackList,
                isUnavailable: isTrackUnavailable(track),
                variant: "home",
                t: $_,
            }),
        });
    }
</script>

<div
    class="desktop-home"
    bind:this={homeEl}
    use:restoreHomeScroll
    on:scroll={(e) => {
        currentScrollTop = (e.target as HTMLElement).scrollTop;
    }}
>
    <!-- Greeting -->
    <header class="home-header">
        <h1 class="greeting">{$_(`home.${greetingKey}`)}</h1>
        <div class="home-header-actions">
            <button
                type="button"
                class="header-action-quiet"
                disabled={$isScanning}
                on:click={handleAddFolder}
                title={$_('sidebar.addMusicFolder')}
                aria-label={$_('sidebar.addMusicFolder')}
            >
                <Icon name="folder" size={16} />
                <span class="action-label">{$_('sidebar.addMusicFolder')}</span>
            </button>
            {#if !isLibraryEmpty}
                <button
                    type="button"
                    class="header-action-quiet"
                    disabled={$isScanning}
                    on:click={handleRescan}
                    title={$_('settings.rescan', { default: 'Rescan' })}
                    aria-label={$_('settings.rescan', { default: 'Rescan' })}
                >
                    <Icon name="refresh" size={16} className={$isScanning ? 'home-spin-icon' : ''} />
                    <span class="action-label">{$isScanning ? $_('common.scanning') : $_('settings.rescan', { default: 'Rescan' })}</span>
                </button>
            {/if}
            <button
                type="button"
                class="recap-launch-btn"
                on:click={() => isStatsWrappedOpen.set(true)}
                aria-label={$_('home.recap', { values: { month: currentMonthName } })}
            >
                <Icon name="bar-chart-2" size={16} />
                <span>{$_('home.recap', { values: { month: currentMonthName } })}</span>
            </button>
            <button
                type="button"
                class="header-action-quiet"
                on:click={() => showCustomizeMenu = !showCustomizeMenu}
                title={$_('home.customize')}
                aria-label="Customize Home Layout"
            >
                <Icon name="sliders" size={16} />
                <span class="action-label">{$_('home.customize')}</span>
            </button>
        </div>
    </header>

    {#if !isLibraryEmpty && $statsSummary && $statsSummary.total_plays > 0}
        <StatsPulseStrip statsSummary={$statsSummary} />
    {/if}

    {#if showCustomizeMenu}
        <CustomizeMenu on:close={() => showCustomizeMenu = false} />
    {/if}

    {#if isLibraryEmpty && pinnedItemsList.length === 0}
        {#if $isScanning}
            <div class="empty-home-scanning">
                <span class="empty-scan-spinner"></span>
                <span>{$_('common.scanningMusic')}</span>
            </div>
        {:else}
            <EmptyState
                icon="folder"
                title={$_('home.welcomeTitle')}
                description={$_('home.welcomeDescription')}
                actionLabel={$_('sidebar.addMusicFolder')}
                onAction={handleAddFolder}
            />
        {/if}
    {:else}
        {#if $subsonicConnected || ($appSettings.listenBrainzEnabled && $appSettings.listenBrainzTokenSet)}
            <div class="quick-access-chips">
                {#if $subsonicConnected}
                    <button class="quick-chip" on:click={goToSubsonic}>
                        <Icon name="radio" size={16} />
                        <span>{$_('sidebar.subsonic', { default: 'Subsonic' })}</span>
                    </button>
                {/if}
                {#if $appSettings.listenBrainzEnabled && $appSettings.listenBrainzTokenSet}
                    <button type="button" class="quick-chip" on:click={goToListenBrainz}>
                        <Icon name="compass" size={16} />
                        <span>{$_('sidebar.recommendations')}</span>
                    </button>
                {/if}
            </div>
        {/if}

        {#if $activityError}
            <div class="activity-status-banner error" role="alert">
                <Icon name="alert-circle" size={16} />
                <span>{$_('home.activityError', { default: 'Could not load listening history.' })}</span>
                <button type="button" class="status-retry-btn" on:click={() => loadActivityData()}>
                    {$_('common.retry', { default: 'Retry' })}
                </button>
            </div>
        {:else if $isLoadingActivity && $recentlyPlayed.length === 0 && $topAlbums.length === 0}
            <p class="activity-loading-note" role="status">
                {$_('home.loadingActivity', { default: 'Loading your listening history...' })}
            </p>
        {/if}

    {#each $homeLayout as section (section.id)}
        {#if section.visible}
            {#if section.id === 'stats'}
                {#if $statsSummary && $statsSummary.total_plays > 0}
                    <StatsWidget statsSummary={$statsSummary} />
                {/if}
            {:else if section.id === 'pinned'}
                <!-- Pinned Items -->
                {#if pinnedItemsList.length > 0}
                    <HomeShelf title={$_('home.pinned')} gap="16px">
                        {#each pinnedItemsList as item}
                            {@const isAlbum = item.type === 'album'}
                            {@const isNowPlaying = isAlbum
                                ? playingAlbumId === item.id && playing
                                : $currentPlaylistId === item.id && playing}
                            {@const isPaused = isAlbum
                                ? pausedAlbumId === item.id
                                : $currentPlaylistId === item.id && !playing}
                            <div class="carousel-card-wrapper" role="listitem">
                                <MediaCard
                                    {isNowPlaying}
                                    {isPaused}
                                    isPinned={true}
                                    coverTransitionName={$activeHeroKey === (isAlbum ? `album:${item.id}` : `playlist:${item.id}`) ? "active-hero-art" : ""}
                                    playTooltip={isAlbum ? $_('common.playAlbum') : $_('common.playPlaylist')}
                                    resumeTooltip={isAlbum ? $_('common.resumeAlbum') : $_('common.resumePlaylist')}
                                    pauseTooltip={$_('common.pause')}
                                    primaryText={item.data.name}
                                    ariaLabel={item.data.name}
                                    on:play={() => isAlbum ? playAlbum(item.data) : playPlaylist(item.data)}
                                    on:pause={togglePlay}
                                    on:click={() => isAlbum ? goToAlbumDetail(item.id) : goToPlaylistDetail(item.id, item.data.name)}
                                >
                                    <svelte:fragment slot="secondary" let:isActive>
                                        {#if isAlbum}
                                            <ArtistLinks
                                                artist={item.data.artist || $_('common.unknownArtist')}
                                                artists={item.data.artists}
                                                chipClass="text-inner secondary-link"
                                                marquee
                                                marqueeTrigger="external"
                                                marqueeActive={isActive}
                                                resetKey={item.id}
                                                on:select={(e) => goToArtistDetail(e.detail)}
                                            />
                                        {:else}
                                            {$_('common.playlist')}
                                        {/if}
                                    </svelte:fragment>
                                    <svelte:fragment slot="cover">
                                        {#if isAlbum}
                                            {@const albumCover = getAlbumCoverFromTracks(item.id)}
                                            {#if albumCover && !$failedImageUrls.has(albumCover)}
                                                <img
                                                    src={albumCover}
                                                    alt={item.data.name}
                                                    loading="lazy"
                                                    decoding="async"
                                                    on:load={() => clearImageFailed(albumCover)}
                                                    on:error={() => markImageFailed(albumCover)}
                                                />
                                            {:else}
                                                <div class="cover-placeholder">
                                                    <Icon name="disc" size={24} />
                                                </div>
                                            {/if}
                                        {:else}
                                            {@const plCover = getPlaylistCover(item.data)}
                                            {#if plCover && !$failedImageUrls.has(plCover)}
                                                <img
                                                    src={plCover}
                                                    alt={item.data.name}
                                                    loading="lazy"
                                                    decoding="async"
                                                    on:load={() => clearImageFailed(plCover)}
                                                    on:error={() => markImageFailed(plCover)}
                                                />
                                            {:else}
                                                <img
                                                    src={generateSvgCover(item.data.name || "Playlist", 512)}
                                                    alt={item.data.name}
                                                    loading="lazy"
                                                    decoding="async"
                                                />
                                            {/if}
                                        {/if}
                                    </svelte:fragment>
                                </MediaCard>
                            </div>
                        {/each}
                    </HomeShelf>
                {/if}
            {:else if section.id === 'quickplay'}
                {#if $homePreset === 'editorial' && spotlight}
                    <HomeSpotlight
                        {spotlight}
                        pickUpNext={pickUpNextTracks}
                        {playingAlbumId}
                        {pausedAlbumId}
                        {playingTrackId}
                        {pausedTrackId}
                        {playing}
                        onPlayAlbum={playAlbum}
                        onPlayTrack={(track, index, list) => playTracks(list, index)}
                        onAlbumContextMenu={albumContextMenu}
                        onTrackContextMenu={trackContextMenu}
                    />
                {:else if quickPlayAlbums.length > 0}
                    <QuickPlayGrid
                        albums={quickPlayAlbums}
                        {playingAlbumId}
                        {playing}
                        {pausedAlbumId}
                        {playAlbum}
                        {albumContextMenu}
                    />
                {/if}
            {:else if section.id === 'recent'}
                <!-- Recently Played -->
                {#if $recentlyPlayed.length > 0}
                    <HomeShelf title={$_('home.recentlyPlayed')} gap="14px">
                        {#each $recentlyPlayed.slice(0, 12) as track, i}
                            {@const isNowPlaying = playingTrackId === track.id && playing}
                            {@const isPaused = pausedTrackId === track.id}
                            <div
                                class="carousel-card-wrapper"
                                class:compact-card={$homePreset === 'editorial'}
                                role="listitem"
                                on:contextmenu={(e) =>
                                    trackContextMenu(
                                        track,
                                        i,
                                        $recentlyPlayed.slice(0, 12),
                                        e,
                                    )}
                            >
                                <MediaCard
                                    {isNowPlaying}
                                    {isPaused}
                                    playTooltip={$_('common.play')}
                                    resumeTooltip={$_('common.resume')}
                                    pauseTooltip={$_('common.pause')}
                                    primaryText={track.title || $_('common.unknown')}
                                    ariaLabel={track.title || $_('common.unknown')}
                                    on:play={() => playRecentTrack(track, i)}
                                    on:pause={togglePlay}
                                >
                                    <svelte:fragment slot="secondary" let:isActive>
                                        <ArtistLinks
                                            artist={track.artist || $_('common.unknown')}
                                            artists={track.artists}
                                            chipClass="text-inner secondary-link"
                                            marquee
                                            marqueeTrigger="external"
                                            marqueeActive={isActive}
                                            resetKey={track.id}
                                            on:select={(e) => goToArtistDetail(e.detail)}
                                        />
                                    </svelte:fragment>
                                    <svelte:fragment slot="cover">
                                        {@const trackCover = getTrackAlbumCover(track.id)}
                                        {#if trackCover && !$failedImageUrls.has(trackCover)}
                                            <img
                                                src={trackCover}
                                                alt={track.title}
                                                loading="lazy"
                                                decoding="async"
                                                on:load={() => clearImageFailed(trackCover)}
                                                on:error={() => markImageFailed(trackCover)}
                                            />
                                        {:else}
                                            <div class="cover-placeholder">
                                                <Icon name="music" size={24} />
                                            </div>
                                        {/if}
                                    </svelte:fragment>
                                </MediaCard>
                            </div>
                        {/each}
                    </HomeShelf>
                {/if}
            {:else if section.id === 'continue'}
                <!-- Continue Listening -->
                {#if $continueListening.length > 0}
                    <HomeShelf title={$_('home.continueListening')} gap="14px">
                        {#each $continueListening.slice(0, 10) as track, i}
                            {@const isNowPlaying = playingTrackId === track.id && playing}
                            {@const isPaused = pausedTrackId === track.id}
                            {#if $homePreset === 'editorial'}
                                {@const trackCover = getTrackAlbumCover(track.id)}
                                <div
                                    class="resume-strip-card"
                                    class:is-active={isNowPlaying || isPaused}
                                    role="button"
                                    tabindex="0"
                                    aria-label={track.album || track.title || $_('common.unknownTrack')}
                                    on:click={(e) => handleContainerClick(e, () => playContinueListeningTrack(track, i))}
                                    on:keydown={(e) => handleKeyActivate(e, () => playContinueListeningTrack(track, i))}
                                    on:contextmenu={(e) =>
                                        trackContextMenu(
                                            track,
                                            i,
                                            $continueListening.slice(0, 10),
                                            e,
                                        )}
                                >
                                    <div class="resume-art">
                                        {#if trackCover && !$failedImageUrls.has(trackCover)}
                                            <img
                                                src={trackCover}
                                                alt={track.album || track.title}
                                                loading="lazy"
                                                decoding="async"
                                                on:load={() => clearImageFailed(trackCover)}
                                                on:error={() => markImageFailed(trackCover)}
                                            />
                                        {:else}
                                            <div class="cover-placeholder">
                                                <Icon name="music" size={18} />
                                            </div>
                                        {/if}
                                        <span class="resume-play-overlay" aria-hidden="true">
                                            <Icon name={isNowPlaying ? "pause" : "play"} size={16} />
                                        </span>
                                    </div>
                                    <div class="resume-meta">
                                        <span class="resume-title">{track.album || $_('common.unknownAlbum')}</span>
                                        <span class="resume-subtitle">{track.title || $_('common.unknownTrack')}</span>
                                        {#if track.duration}
                                            <span class="resume-duration">{formatDuration(track.duration)}</span>
                                        {/if}
                                    </div>
                                </div>
                            {:else}
                                <div
                                    class="carousel-card-wrapper"
                                    role="listitem"
                                    on:contextmenu={(e) =>
                                        trackContextMenu(
                                            track,
                                            i,
                                            $continueListening.slice(0, 10),
                                            e,
                                        )}
                                >
                                    <MediaCard
                                        {isNowPlaying}
                                        {isPaused}
                                        playTooltip={$_('common.play')}
                                        resumeTooltip={$_('common.resume')}
                                        pauseTooltip={$_('common.pause')}
                                        primaryText={track.album || $_('common.unknownAlbum')}
                                        secondaryText={track.title || $_('common.unknownTrack')}
                                        ariaLabel={track.album || "Unknown Album"}
                                        on:play={() => playContinueListeningTrack(track, i)}
                                        on:pause={togglePlay}
                                        on:click={() => track.album_id && goToAlbumDetail(track.album_id)}
                                    >
                                        <svelte:fragment slot="cover">
                                            {@const trackCover = getTrackAlbumCover(track.id)}
                                            {#if trackCover && !$failedImageUrls.has(trackCover)}
                                                <img
                                                    src={trackCover}
                                                    alt={track.album}
                                                    loading="lazy"
                                                    decoding="async"
                                                    on:load={() => clearImageFailed(trackCover)}
                                                    on:error={() => markImageFailed(trackCover)}
                                                />
                                            {:else}
                                                <div class="cover-placeholder">
                                                    <Icon name="music" size={24} />
                                                </div>
                                            {/if}
                                        </svelte:fragment>
                                    </MediaCard>
                                </div>
                            {/if}
                        {/each}
                    </HomeShelf>
                {/if}
            {:else if section.id === 'added'}
                <!-- Recently Added Albums -->
                {#if displayAddedAlbums.length > 0}
                    <HomeShelf title={$_('home.recentlyAdded')} gap="18px">
                        {#each displayAddedAlbums.slice(0, 12) as album}
                            {@const isNowPlaying = playingAlbumId === album.id && playing}
                            {@const isPaused = pausedAlbumId === album.id}
                            <div
                                class="carousel-card-wrapper"
                                class:editorial-card={$homePreset === 'editorial'}
                                role="listitem"
                                on:contextmenu={(e) => albumContextMenu(album, e)}
                            >
                                <MediaCard
                                    {isNowPlaying}
                                    {isPaused}
                                    playTooltip={$_('common.play')}
                                    resumeTooltip={$_('common.resume')}
                                    pauseTooltip={$_('common.pause')}
                                    primaryText={album.name}
                                    ariaLabel={album.name}
                                    on:play={() => playAlbum(album)}
                                    on:pause={togglePlay}
                                    on:click={() => goToAlbumDetail(album.id)}
                                >
                                    <svelte:fragment slot="secondary" let:isActive>
                                        <ArtistLinks
                                            artist={album.artist || $_('common.unknownArtist')}
                                            artists={album.artists}
                                            chipClass="text-inner secondary-link"
                                            marquee
                                            marqueeTrigger="external"
                                            marqueeActive={isActive}
                                            resetKey={album.id}
                                            on:select={(e) => goToArtistDetail(e.detail)}
                                        />
                                    </svelte:fragment>
                                    <svelte:fragment slot="cover">
                                        {@const albumCover = getAlbumCoverFromTracks(album.id)}
                                        {#if albumCover && !$failedImageUrls.has(albumCover)}
                                            <img
                                                src={albumCover}
                                                alt={album.name}
                                                loading="lazy"
                                                decoding="async"
                                                on:load={() => clearImageFailed(albumCover)}
                                                on:error={() => markImageFailed(albumCover)}
                                            />
                                        {:else}
                                            <div class="cover-placeholder">
                                                <Icon name="disc" size={24} />
                                            </div>
                                        {/if}
                                    </svelte:fragment>
                                </MediaCard>
                            </div>
                        {/each}
                    </HomeShelf>
                {/if}
            {:else if section.id === 'topArtists'}
                {#if $topArtists.length > 0}
                    <TopArtistsStrip artists={$topArtists} />
                {/if}
            {:else if section.id === 'topTracks'}
                {#if $topTracks.length > 0}
                    <TopTracks
                        topTracks={$topTracks}
                        {playingTrackId}
                        {pausedTrackId}
                        {playing}
                    />
                {/if}
            {:else if section.id === 'topAlbums'}
                {#if $topAlbums.length > 0}
                    <TopAlbums
                        topAlbums={$topAlbums}
                        {playingAlbumId}
                        {pausedAlbumId}
                        {playing}
                    />
                {/if}
            {:else if section.id === 'charts'}
                {#if !loadingCharts && charts.length > 0}
                    <ChartsSection
                        {charts}
                        {playingTrackId}
                        {playing}
                    />
                {/if}
            {/if}
        {/if}
    {/each}
    {/if}
</div>

<style>
    .desktop-home {
        container: home-main / inline-size;
        padding: clamp(18px, 2.2cqi, 28px) clamp(18px, 3cqi, 36px) 36px;
        overflow-y: auto;
        overflow-x: hidden;
        height: 100%;
        display: flex;
        flex-direction: column;
        gap: clamp(20px, 2.5cqi, 28px);
        min-inline-size: 0;
    }

    .home-header {
        display: flex;
        flex-wrap: wrap;
        justify-content: space-between;
        align-items: center;
        gap: 12px 16px;
    }

    .home-header-actions {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 6px;
    }

    .greeting {
        margin: 0;
        font-size: clamp(1.5rem, 1.05rem + 1.4vw, 2.15rem);
        font-weight: 800;
        color: var(--text-primary);
        letter-spacing: -0.025em;
        line-height: 1.15;
        text-wrap: balance;
    }

    .header-action-quiet {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        min-block-size: 36px;
        padding: 0 11px;
        border-radius: var(--radius-md, 8px);
        border: 1px solid transparent;
        background: transparent;
        color: var(--text-secondary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-medium);
        cursor: pointer;
        transition: background-color var(--transition-fast), color var(--transition-fast);
    }

    .header-action-quiet:hover:not(:disabled) {
        background: var(--surface-subtle);
        color: var(--text-primary);
    }

    .recap-launch-btn {
        display: inline-flex;
        align-items: center;
        gap: 7px;
        min-block-size: 36px;
        padding: 0 14px;
        border-radius: var(--radius-md, 8px);
        background: var(--bg-surface);
        border: 1px solid var(--border-subtle, var(--border-color));
        color: var(--text-primary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast);
    }

    .recap-launch-btn:hover:not(:disabled) {
        background: var(--bg-highlight);
        border-color: var(--accent-primary);
    }

    .recap-launch-btn :global(svg) {
        color: var(--accent-primary);
    }

    .header-action-quiet:focus-visible,
    .recap-launch-btn:focus-visible,
    .quick-chip:focus-visible,
    .status-retry-btn:focus-visible,
    .resume-strip-card:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    :global(.home-spin-icon) {
        animation: homeSpin 0.85s linear infinite;
    }

    .recap-launch-btn:disabled,
    .header-action-quiet:disabled {
        opacity: 0.55;
        cursor: wait;
    }

    @container home-main (inline-size < 780px) {
        .header-action-quiet .action-label {
            display: none;
        }

        .header-action-quiet {
            width: 36px;
            padding: 0;
            justify-content: center;
        }
    }

    /* Card scale variations across shelves (RHYTHM 3) */
    .carousel-card-wrapper {
        width: 164px;
        flex-shrink: 0;
        scroll-snap-align: start;
    }

    .carousel-card-wrapper.compact-card {
        width: 148px;
    }

    .carousel-card-wrapper.editorial-card {
        width: 196px;
    }

    /* Distinct slim horizontal resume cards for Continue Listening */
    .resume-strip-card {
        flex: 0 0 264px;
        scroll-snap-align: start;
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 10px;
        border-radius: var(--radius-lg, 12px);
        background: var(--bg-surface);
        border: 1px solid var(--border-subtle, var(--border-color));
        cursor: pointer;
        min-inline-size: 0;
        transition: background-color var(--transition-fast), border-color var(--transition-fast);
    }

    .resume-strip-card:hover {
        background: var(--bg-highlight);
    }

    .resume-strip-card.is-active {
        background: var(--accent-subtle);
        border-color: color-mix(in srgb, var(--accent-primary) 45%, transparent);
    }

    .resume-art {
        position: relative;
        width: 56px;
        height: 56px;
        border-radius: var(--radius-md, 8px);
        overflow: clip;
        background: var(--bg-elevated);
        flex-shrink: 0;
    }

    .resume-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .resume-play-overlay {
        position: absolute;
        inset: 0;
        background: rgba(0, 0, 0, 0.45);
        color: #ffffff;
        display: flex;
        align-items: center;
        justify-content: center;
        opacity: 0;
        transition: opacity var(--transition-fast);
    }

    .resume-strip-card:hover .resume-play-overlay,
    .resume-strip-card:focus-visible .resume-play-overlay,
    .resume-strip-card.is-active .resume-play-overlay {
        opacity: 1;
    }

    .resume-meta {
        flex: 1;
        min-inline-size: 0;
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .resume-title {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .resume-subtitle {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .resume-duration {
        font-size: 0.72rem;
        color: var(--text-subdued);
        font-variant-numeric: tabular-nums;
    }

    .cover-placeholder {
        width: 100%;
        height: 100%;
        background: var(--surface-elevated, var(--bg-surface));
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
    }

    .quick-access-chips {
        display: flex;
        flex-wrap: wrap;
        gap: 8px;
    }

    .quick-chip {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        min-block-size: 36px;
        padding: 0 14px;
        border-radius: var(--radius-full);
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        color: var(--text-primary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        transition: background-color 0.15s ease, border-color 0.15s ease;
    }

    .quick-chip:hover {
        background: var(--bg-highlight);
        border-color: var(--accent-primary);
    }

    .activity-status-banner {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 10px;
        padding: 10px 14px;
        border-radius: var(--radius-md, 8px);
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
        min-block-size: 32px;
        padding: 0 12px;
        border-radius: var(--radius-md, 8px);
        border: 1px solid var(--border-subtle, var(--border-color));
        background: var(--bg-elevated);
        color: var(--text-primary);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
    }

    .status-retry-btn:hover {
        background: var(--bg-highlight);
    }

    .activity-loading-note {
        margin: 0;
        font-size: var(--font-size-sm);
        color: var(--text-subdued);
    }

    .empty-home-scanning {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 12px;
        min-height: 240px;
        color: var(--text-primary);
        font-weight: var(--font-weight-medium);
    }

    .empty-scan-spinner {
        width: 22px;
        height: 22px;
        border: 2.5px solid color-mix(in srgb, var(--accent-primary), transparent 70%);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: homeSpin 0.8s linear infinite;
    }

    @keyframes homeSpin {
        to { transform: rotate(360deg); }
    }
</style>