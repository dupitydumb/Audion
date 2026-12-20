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
        recentlyPlayed,
        continueListening,
        recentlyAddedAlbums,
        statsSummary,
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
    } from "$lib/stores/home";
    import { _, locale } from "svelte-i18n";
    import { pinnedItems } from "$lib/stores/pinned";
    import { playlistCovers } from "$lib/stores/playlistCovers";
    import { homeLayout } from "$lib/stores/homeLayout";
    import { buildAlbumContextMenu, buildTrackContextMenu, isTrackUnavailable } from "$lib/menus/contextMenus";
    import QuickPlayGrid from "./desktophome/QuickPlayGrid.svelte";
    import StatsWidget from "./desktophome/StatsWidget.svelte";
    import CustomizeMenu from "./desktophome/CustomizeMenu.svelte";
    import TopTracks from "./desktophome/TopTracks.svelte";
    import TopAlbums from "./desktophome/TopAlbums.svelte";
    import ChartsSection from "./desktophome/ChartsSection.svelte";
    import Icon from "$lib/components/Icon.svelte";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";

    let homeEl: HTMLDivElement;
    let scrollRestored = false;
    let currentScrollTop = 0;

    onDestroy(() => {
        saveScroll("home", currentScrollTop);
    });

    $: currentMonthName = new Intl.DateTimeFormat($locale || 'en', { month: 'long' }).format(new Date());

    $: greetingKey = getHomeGreetingKey();

    let showCustomizeMenu = false;

    let charts: ChartData[] = [];
    let loadingCharts = false;
    let chartsLoaded = false;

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

    $: if (chartsSectionVisible && !$appSettings.offlineMode && !chartsLoaded) {
        void loadChartsIfEnabled();
    }

    onMount(async () => {
        loadActivityData();
        const saved = getScroll("home");
        if (saved > 0 && homeEl) {
            homeEl.scrollTop = saved;
        }
        scrollRestored = true;
        await loadChartsIfEnabled();
    });

    // Playback state
    $: playingAlbumId = $currentAlbumId;
    $: playingTrackId = $currentTrackId;
    $: playing = $isPlaying;
    $: pausedAlbumId = !playing ? playingAlbumId : null;
    $: pausedTrackId = !playing ? playingTrackId : null;

    // Derived lists
    $: quickPlayAlbums = selectQuickPlayAlbums($topAlbums, $libraryAlbums, 6);
    $: displayAddedAlbums = dedupeRecentlyAddedAlbums($recentlyAddedAlbums, quickPlayAlbums);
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
    style="visibility: {scrollRestored || getScroll('home') === 0
        ? 'visible'
        : 'hidden'};"
    on:scroll={(e) => {
        currentScrollTop = (e.target as HTMLElement).scrollTop;
    }}
>
    <!-- Greeting -->
    <header class="home-header">
        <h1 class="greeting">{$_(`home.${greetingKey}`)}</h1>
        <div class="home-header-actions">
            <button
                class="customize-home-btn"
                disabled={$isScanning}
                on:click={handleAddFolder}
                aria-label={$_('sidebar.addMusicFolder')}
            >
                <Icon name="folder" size={18} />
                <span>{$_('sidebar.addMusicFolder')}</span>
            </button>
            {#if !isLibraryEmpty}
                <button
                    class="customize-home-btn"
                    disabled={$isScanning}
                    on:click={handleRescan}
                    aria-label={$_('settings.rescan', { default: 'Rescan' })}
                >
                    <Icon name="refresh" size={16} className={$isScanning ? 'home-spin-icon' : ''} />
                    <span>{$isScanning ? $_('common.scanning') : $_('settings.rescan', { default: 'Rescan' })}</span>
                </button>
            {/if}
            <button
                class="recap-launch-btn"
                on:click={() => isStatsWrappedOpen.set(true)}
                aria-label={$_('home.recap', { values: { month: currentMonthName } })}
            >
                <Icon name="star" size={18} />
                <span>{$_('home.recap', { values: { month: currentMonthName } })}</span>
            </button>
            <button
                class="customize-home-btn"
                on:click={() => showCustomizeMenu = !showCustomizeMenu}
                aria-label="Customize Home Layout"
            >
                <Icon name="sliders" size={18} />
                <span>{$_('home.customize')}</span>
            </button>
        </div>
    </header>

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
                    <button class="quick-chip" on:click={goToListenBrainz}>
                        <Icon name="sparkles" size={16} />
                        <span>{$_('sidebar.recommendations')}</span>
                    </button>
                {/if}
            </div>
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
                    <section class="home-section">
                        <h2 class="section-title">{$_('home.pinned')}</h2>
                        <div class="carousel-row">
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
                        </div>
                    </section>
                {/if}
            {:else if section.id === 'quickplay'}
                {#if quickPlayAlbums.length > 0}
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
                    <section class="home-section">
                        <h2 class="section-title">{$_('home.jumpBackIn')}</h2>
                        <div class="carousel-row">
                            {#each $recentlyPlayed.slice(0, 10) as track, i}
                                {@const isNowPlaying =
                                    playingTrackId === track.id && playing}
                                {@const isPaused = pausedTrackId === track.id}
                                <div
                                    class="carousel-card-wrapper"
                                    role="listitem"
                                    on:contextmenu={(e) =>
                                        trackContextMenu(
                                            track,
                                            i,
                                            $recentlyPlayed.slice(0, 10),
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
                        </div>
                    </section>
                {/if}
            {:else if section.id === 'continue'}
                <!-- Continue Listening -->
                {#if $continueListening.length > 0}
                    <section class="home-section">
                        <h2 class="section-title">{$_('home.continueListening')}</h2>
                        <div class="carousel-row">
                            {#each $continueListening.slice(0, 10) as track, i}
                                {@const isNowPlaying = playingTrackId === track.id && playing}
                                {@const isPaused = pausedTrackId === track.id}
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
                            {/each}
                        </div>
                    </section>
                {/if}
            {:else if section.id === 'added'}
                <!-- Recently Added Albums -->
                {#if displayAddedAlbums.length > 0}
                    <section class="home-section">
                        <h2 class="section-title">{$_('home.recentlyAdded')}</h2>
                        <div class="carousel-row">
                            {#each displayAddedAlbums.slice(0, 10) as album}
                                {@const isNowPlaying = playingAlbumId === album.id && playing}
                                {@const isPaused = pausedAlbumId === album.id}
                                <div class="carousel-card-wrapper" role="listitem">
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
                        </div>
                    </section>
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
        padding: 24px 32px;
        overflow-y: auto;
        overflow-x: hidden;
        height: 100%;
        display: flex;
        flex-direction: column;
        gap: 24px;
    }



    .home-header {
        display: flex;
        justify-content: space-between;
        align-items: center;
        margin-bottom: 8px;
    }

    .home-header-actions {
        display: flex;
        align-items: center;
        gap: 12px;
    }

    .greeting {
        font-size: 2rem;
        font-weight: 800;
        color: var(--text-primary);
        letter-spacing: -0.02em;
    }

    .recap-launch-btn, .customize-home-btn {
        display: flex;
        align-items: center;
        gap: 8px;
        background: rgba(255, 255, 255, 0.08);
        border: 1px solid rgba(255, 255, 255, 0.1);
        padding: 8px 16px;
        border-radius: 20px;
        color: var(--text-primary);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        transition: all 0.2s ease;
    }

    .recap-launch-btn:hover, .customize-home-btn:hover {
        background: rgba(255, 255, 255, 0.12);
        transform: translateY(-1px);
        border-color: var(--accent-primary);
    }

    .recap-launch-btn :global(svg), .customize-home-btn :global(svg) {
        color: var(--accent-primary);
    }

    :global(.home-spin-icon) {
        animation: homeSpin 0.85s linear infinite;
    }

    .recap-launch-btn:disabled, .customize-home-btn:disabled {
        opacity: 0.55;
        cursor: wait;
    }





    /* ── Quick Play Grid ── */


    /* Section */
    .home-section {
        margin-bottom: 32px;
    }

    .section-title {
        font-size: 1.4rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin: 0 0 16px 0;
    }

    /* Carousel Row */
    .carousel-row {
        display: flex;
        gap: 16px;
        overflow-x: auto;
        overscroll-behavior-x: contain;
        padding-bottom: 8px;
        scrollbar-width: thin;
        scrollbar-color: rgba(255, 255, 255, 0.2) transparent;
    }

    .carousel-row::-webkit-scrollbar {
        height: 6px;
    }
    .carousel-row::-webkit-scrollbar-track {
        background: transparent;
        border-radius: 3px;
    }
    .carousel-row::-webkit-scrollbar-thumb {
        background: rgba(255, 255, 255, 0.2);
        border-radius: 3px;
    }
    .carousel-row::-webkit-scrollbar-thumb:hover {
        background: rgba(255, 255, 255, 0.35);
    }

    .carousel-card-wrapper {
        width: 160px;
        flex-shrink: 0;
    }

    .cover-placeholder {
        width: 100%;
        height: 100%;
        background: var(--surface-elevated, rgba(255, 255, 255, 0.06));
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
        height: 36px;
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

    .empty-home-scanning {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 12px;
        min-height: 240px;
        color: var(--accent-primary);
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