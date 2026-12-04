<script lang="ts">
    import { onMount } from "svelte";
    import {
        tracks,
        albums,
        artists,
        getAlbumCoverFromTracks,
        getTrackAlbumCover,
        loadAlbumsAndArtists,
        loadPlaylists,
    } from "$lib/stores/library";
    import {
        pickFolder,
        addFolder,
        rescanMusic,
        isAndroid,
        type Album,
        type Artist,
        type Track,
    } from "$lib/api/tauri";
    import { playTracks } from "$lib/stores/player";
    import {
        goToAlbumDetail,
        goToArtistDetail,
        activeHeroKey,
        goToSettings,
        goToLikedSongs,
        goToSubsonic,
        goToListenBrainz,
    } from "$lib/stores/view";
    import { isStatsWrappedOpen } from "$lib/stores/ui";
    import { progressiveScan, isScanning } from "$lib/stores/progressiveScan";
    import { addToast } from "$lib/stores/toast";
    import { useDesktopTitleBar, isTV } from "$lib/stores/mobile";
    import { subsonicConnected } from "$lib/stores/subsonic";
    import { customArtworks } from "$lib/stores/customArtwork";
    import { appSettings } from "$lib/stores/settings";
    import { pluginDrawerOpen } from "$lib/stores/plugin-drawer";
    import { getLikedTracks } from "$lib/api/tauri";
    import ArtistLinks from "$lib/components/ArtistLinks.svelte";
    import { likedTrackIds } from "$lib/stores/liked";
    import {
        topTracks,
        topAlbums,
        recentlyPlayed,
        loadActivityData,
        isLoadingActivity,
    } from "$lib/stores/activity";
    import { fetchAllLatestCharts, type ChartData, type AudionApiTrack } from "$lib/api/audion-api";
    import { _, locale } from "svelte-i18n";
    import EmptyState from "./EmptyState.svelte";
    import Icon from "$lib/components/Icon.svelte";

    $: currentMonthName = new Intl.DateTimeFormat($locale || 'en', { month: 'long' }).format(new Date());

    let charts: ChartData[] = [];
    let loadingCharts = true;

    onMount(async () => {
        loadActivityData();
        
        try {
            charts = await fetchAllLatestCharts();
        } finally {
            loadingCharts = false;
        }
    });

    function getGreetingKey(): string {
        const hour = new Date().getHours();
        if (hour < 12) return "goodMorning";
        if (hour < 18) return "goodAfternoon";
        return "goodEvening";
    }

    // Recently added tracks (first 20)
    $: recentTracks = $tracks.slice(0, 20);

    // Albums for display (first 20)
    $: displayAlbums = $albums.slice(0, 20);

    // Artists for display (first 20)
    $: displayArtists = $artists.slice(0, 20);

    // Quick play grid - top albums or first 6 library albums
    $: quickPlayAlbums =
        $topAlbums.length > 0
            ? $topAlbums.slice(0, 6).map((ta) => ta.album)
            : $albums.slice(0, 6);

    // reassigned so the template re-renders when custom artwork changes
    $: getAlbumArt = (album: Album): string | null => {
        void $customArtworks;
        return getAlbumCoverFromTracks(album.id);
    };

    $: getTrackArt = (track: Track): string | null => {
        void $customArtworks;
        return getTrackAlbumCover(track.id);
    };

    function handlePlayTrack(index: number) {
        playTracks(recentTracks, index);
    }

    // Liked tracks
    let likedTracks: Track[] = [];

    $: if ($likedTrackIds) {
        loadLiked();
    }

    async function loadLiked() {
        try {
            const all = await getLikedTracks();
            // Show recent likes first (reverse) and limit to 20
            likedTracks = [...all].reverse().slice(0, 20);
        } catch (e) {
            console.error("Failed to load liked tracks", e);
        }
    }

    function handlePlayLiked(index: number) {
        playTracks(likedTracks, index);
    }

    function handlePlayRecentlyPlayed(index: number) {
        playTracks($recentlyPlayed, index);
    }

    function handlePlayTopTrack(index: number) {
        const trackList = $topTracks.map((t) => t.track);
        playTracks(trackList, index);
    }

    function playApiTrack(apiTrack: AudionApiTrack, chartItems: AudionApiTrack[]) {
        const tracks = chartItems.map(t => ({
            id: t.id,
            title: t.title,
            artist: t.artist,
            album: t.album || '',
            album_id: null,
            duration: (t.durationMs || 0) / 1000,
            path: t.tidalId ? `tidal://${t.tidalId}` : '',
            cover_url: t.coverUrl,
            source_type: 'tidal',
            external_id: t.tidalId
        } as unknown as Track));

        const index = chartItems.findIndex(t => t.id === apiTrack.id);
        playTracks(tracks, index);
    }

    function handleKeydown(e: KeyboardEvent, callback: () => void) {
        if (e.target !== e.currentTarget) return;
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            callback();
        }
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
        try {
            const path = await pickFolder();

            if (!path) {
                return;
            }

            if (path.startsWith("content://")) {
                addToast(
                    $_('home.folderUriUnsupported'),
                    "error",
                );
                return;
            }

            await addFolder(path);
            await progressiveScan.startScan(true);

            const result = await rescanMusic();

            if (result.errors.length > 0) {
                console.warn("Scan errors:", result.errors);
            }

            await loadAlbumsAndArtists();
            await loadPlaylists();

            const parts = [];
            if (result.tracks_added > 0)
                parts.push(
                    $_("scanStatus.tracksAdded", {
                        values: { count: result.tracks_added },
                    }),
                );
            if (result.tracks_updated > 0)
                parts.push(
                    $_("scanStatus.tracksUpdated", {
                        values: { count: result.tracks_updated },
                    }),
                );
            if (result.tracks_duplicates > 0)
                parts.push(
                    $_("scanStatus.tracksDuplicates", {
                        values: { count: result.tracks_duplicates },
                    }),
                );
            if (result.tracks_failed > 0)
                parts.push(
                    $_("scanStatus.tracksFailed", {
                        values: { count: result.tracks_failed },
                    }),
                );
            if (result.tracks_deleted > 0)
                parts.push(
                    $_("scanStatus.tracksDeleted", {
                        values: { count: result.tracks_deleted },
                    }),
                );

            const message =
                parts.length > 0
                    ? $_('menu.scanComplete', { values: { parts: parts.join(", ") } })
                    : $_('home.scanCompleteNoTracks');

            addToast(
                message,
                result.tracks_failed > 0 ? "warning" : "success",
                result.tracks_failed > 0 ? 7000 : 4000,
            );
        } catch (error) {
            console.error("Scan failed:", error);
            addToast(
                $_('sidebar.scanFailed'),
                "error",
            );
        } finally {
            progressiveScan.reset();
        }
    }
    function handleContainerClick(e: MouseEvent, callback: () => void) {
        const target = e.target as HTMLElement;
        if (target.closest(".link") || target.closest("button")) {
            return;
        }
        callback();
    }
</script>

<div class="mobile-home" use:syncTvArtistTabindex={$isTV}>
    <!-- Header with greeting + settings gear -->
    <header class="home-header">
        <h1>{$_(`home.${getGreetingKey()}`)}</h1>
        <div class="header-actions">
            {#if $isScanning}
                <div class="scanning-indicator">
                    <div class="scanning-spinner"></div>
                    <span>{$_('common.scanning')}</span>
                </div>
            {:else}
                <button
                    class="add-music-btn"
                    on:click={handleAddFolder}
                    title={$_('sidebar.addMusicFolder')}
                    aria-label={$_('sidebar.addMusicFolder')}
                >
                    <Icon name="folder" size={22} />
                </button>
            {/if}
            <button
                class="settings-btn"
                on:click={() => pluginDrawerOpen.set(true)}
                title={$_('nav.actions')}
                aria-label={$_('nav.actions')}
            >
                <Icon name="zap" size={22} />
            </button>
            {#if $useDesktopTitleBar}
                <button
                    class="settings-btn"
                    on:click={goToSettings}
                    title={$_('sidebar.settings')}
                    aria-label={$_('sidebar.settings')}
                >
                    <Icon name="settings" size={22} />
                </button>
            {/if}
        </div>
    </header>

    <!-- Quick access chips for Subsonic & ListenBrainz when configured -->
    {#if $subsonicConnected || ($appSettings.listenBrainzEnabled && $appSettings.listenBrainzTokenSet)}
        <div class="quick-access-chips">
            {#if $subsonicConnected}
                <button class="quick-chip" on:click={goToSubsonic}>
                    <Icon name="radio" size={18} />
                    <span>{$_('sidebar.subsonic', { default: 'Subsonic' })}</span>
                </button>
            {/if}
            {#if $appSettings.listenBrainzEnabled && $appSettings.listenBrainzTokenSet}
                <button class="quick-chip" on:click={goToListenBrainz}>
                    <Icon name="sparkles" size={18} />
                    <span>{$_('sidebar.recommendations')}</span>
                </button>
            {/if}
        </div>
    {/if}

    <div class="home-highlights">
    <!-- Liked Songs Banner -->
    <div class="liked-songs-banner-container">
        <button class="liked-songs-banner" on:click={goToLikedSongs}>
            <div class="liked-banner-content">
                <div class="liked-banner-icon">
                    <Icon name="heart-filled" size={24} />
                </div>
                <div class="liked-banner-text">
                    <span class="liked-banner-title">{$_('sidebar.likedSongs')}</span>
                    <span class="liked-banner-subtitle"
                        >{$_('liked.songsCount', { values: { count: $likedTrackIds.size } })}</span
                    >
                </div>
            </div>
        </button>
    </div>

    <!-- Top Track Hero Section -->
    {#if $topTracks.length > 0}
        <section class="hero-section">
            <div
                class="hero-card"
                role="button"
                tabindex="0"
                aria-label={$topTracks[0].track.title}
                on:click={(e) =>
                    handleContainerClick(e, () => handlePlayTopTrack(0))}
                on:keydown={(e) =>
                    handleKeydown(e, () => handlePlayTopTrack(0))}
            >
                <div class="hero-background">
                    {#if getTrackArt($topTracks[0].track)}
                        <img
                            src={getTrackArt($topTracks[0].track)}
                            alt=""
                            class="bg-blur"
                        />
                    {/if}
                    <div class="hero-overlay"></div>
                </div>

                <div class="hero-content">
                    <div class="hero-tag">{$_('home.topTrackBadge')}</div>
                    <div class="hero-main-info">
                        <div class="hero-art-container">
                            {#if getTrackArt($topTracks[0].track)}
                                <img
                                    src={getTrackArt($topTracks[0].track)}
                                    alt={$topTracks[0].track.title}
                                />
                            {:else}
                                <div class="art-placeholder">
                                    <Icon name="music" size={32} />
                                </div>
                            {/if}
                        </div>
                        <div class="hero-text">
                            <h2 class="hero-title truncate-text">
                                {$topTracks[0].track.title}
                            </h2>
                            <p class="hero-artist truncate-text">
                                <ArtistLinks
                                    artist={$topTracks[0].track.artist}
                                    artists={$topTracks[0].track.artists}
                                    compact
                                    tapMenu
                                    on:select={(e) => goToArtistDetail(e.detail)}
                                />
                            </p>
                        </div>
                    </div>
                    <div class="hero-stats">
                        <span class="play-stat"
                            >{$topTracks[0].play_count} PLAYS</span
                        >
                        <div class="hero-play-btn">
                            <Icon name="play" size={24} />
                        </div>
                    </div>
                </div>
            </div>
        </section>
    {/if}
    </div>

    <!-- Quick Play Grid (Spotify-style 2-column compact cards) -->
    {#if quickPlayAlbums.length > 0}
        <div class="quick-play-grid">
            {#each quickPlayAlbums as album}
                <button
                    class="quick-play-card"
                    on:click={() => goToAlbumDetail(album.id)}
                >
                    <div
                        class="quick-play-art"
                        style:view-transition-name={$activeHeroKey === `album:${album.id}` ? "active-hero-art" : "none"}
                    >
                        {#if getAlbumArt(album)}
                            <img src={getAlbumArt(album)} alt={album.name} />
                        {:else}
                            <div class="art-placeholder-sm">
                                <Icon name="disc" size={16} />
                            </div>
                        {/if}
                    </div>
                    <span class="quick-play-name truncate-text"
                        >{album.name}</span
                    >
                </button>
            {/each}
        </div>
    {/if}

    <!-- Wrapped Recap Card (Portrait/Premium style) -->
    <div class="recap-card-container">
        <button
            class="recap-card"
            on:click={() => isStatsWrappedOpen.set(true)}
        >
            <div class="recap-card-content">
                <span class="recap-label">{$_('home.monthly')}</span>
                <h2 class="recap-title">{$_('home.recap', { values: { month: currentMonthName } })}</h2>
                <p class="recap-text">{$_('home.recapTeaser')}</p>
                <div class="recap-pill">{$_('home.viewRecap')}</div>
            </div>
            <div class="recap-card-decor" aria-hidden="true">
                <svg
                    viewBox="0 0 100 100"
                    fill="none"
                    xmlns="http://www.w3.org/2000/svg"
                >
                    <circle
                        cx="80"
                        cy="20"
                        r="40"
                        fill="currentColor"
                        fill-opacity="0.35"
                    />
                    <circle
                        cx="20"
                        cy="80"
                        r="30"
                        fill="currentColor"
                        fill-opacity="0.15"
                    />
                </svg>
            </div>
        </button>
    </div>

    <!-- Jump Back In (Recently Played - Wide Cards) -->
    {#if $recentlyPlayed.length > 0}
        <section class="carousel-section wide-cards">
            <h2 class="section-title">{$_('home.jumpBackIn')}</h2>
            <div class="carousel-container">
                {#each $recentlyPlayed as track, i}
                    <div
                        class="wide-card"
                        role="button"
                        tabindex="0"
                        aria-label={track.title || "Unknown"}
                        on:click={(e) =>
                            handleContainerClick(e, () =>
                                handlePlayRecentlyPlayed(i),
                            )}
                        on:keydown={(e) =>
                            handleKeydown(e, () => handlePlayRecentlyPlayed(i))}
                    >
                        <div class="wide-card-art">
                            {#if getTrackArt(track)}
                                <img
                                    src={getTrackArt(track)}
                                    alt={track.title}
                                />
                            {:else}
                                <div class="art-placeholder-sm">
                                    <Icon name="music" size={20} />
                                </div>
                            {/if}
                        </div>
                        <div class="wide-card-info">
                            <span class="card-title truncate-text"
                                >{track.title || "Unknown"}</span
                            >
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

    <!-- Your Top Songs (List View) -->
    {#if $topTracks.length > 0}
        <section class="list-section">
            <h2 class="section-title">{$_('home.yourTopSongs')}</h2>
            <div class="top-songs-list">
                {#each $topTracks.slice(0, 4) as { track, play_count }, i}
                    <div
                        class="top-song-item"
                        role="button"
                        tabindex="0"
                        aria-label={track.title || "Unknown"}
                        on:click={(e) =>
                            handleContainerClick(e, () =>
                                handlePlayTopTrack(i),
                            )}
                        on:keydown={(e) =>
                            handleKeydown(e, () => handlePlayTopTrack(i))}
                    >
                        <div class="song-rank">{i + 1}</div>
                        <div class="song-art">
                            {#if getTrackArt(track)}
                                <img
                                    src={getTrackArt(track)}
                                    alt={track.title}
                                />
                            {:else}
                                <div class="art-placeholder-xs">
                                    <Icon name="music" size={16} />
                                </div>
                            {/if}
                        </div>
                        <div class="song-info">
                            <span class="song-title truncate-text"
                                >{track.title || "Unknown"}</span
                            >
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

    <!-- Most Played Albums (List View) -->
    {#if $topAlbums.length > 0}
        <section class="list-section">
            <h2 class="section-title">{$_('home.mostPlayedAlbums')}</h2>
            <div class="top-songs-list">
                {#each $topAlbums.slice(0, 4) as { album, play_count }, i}
                    <div
                        class="top-song-item"
                        role="button"
                        tabindex="0"
                        aria-label={album.name}
                        on:click={(e) =>
                            handleContainerClick(e, () =>
                                goToAlbumDetail(album.id),
                            )}
                        on:keydown={(e) =>
                            handleKeydown(e, () => goToAlbumDetail(album.id))}
                    >
                        <div class="song-rank">{i + 1}</div>
                        <div
                            class="song-art"
                            style:view-transition-name={$activeHeroKey === `album:${album.id}` ? "active-hero-art" : "none"}
                        >
                            {#if getAlbumArt(album)}
                                <img
                                    src={getAlbumArt(album)}
                                    alt={album.name}
                                />
                            {:else}
                                <div class="art-placeholder-xs">
                                    <Icon name="disc" size={16} />
                                </div>
                            {/if}
                        </div>
                        <div class="song-info">
                            <span class="song-title truncate-text"
                                >{album.name}</span
                            >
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

    <!-- Recently Added -->
    {#if recentTracks.length > 0}
        <section class="carousel-section">
            <h2 class="section-title">{$_('home.recentlyAdded')}</h2>
            <div class="carousel-container">
                {#each recentTracks as track, i}
                    <div
                        class="spotify-card"
                        role="button"
                        tabindex="0"
                        aria-label={track.title || "Unknown"}
                        on:click={(e) =>
                            handleContainerClick(e, () => handlePlayTrack(i))}
                        on:keydown={(e) =>
                            handleKeydown(e, () => handlePlayTrack(i))}
                    >
                        <div class="card-art">
                            {#if getTrackArt(track)}
                                <img
                                    src={getTrackArt(track)}
                                    alt={track.title}
                                />
                            {:else}
                                <div class="art-placeholder">
                                    <Icon name="music" size={24} />
                                </div>
                            {/if}
                            <div class="card-play-btn">
                                <Icon name="play" size={20} />
                            </div>
                        </div>
                        <span class="card-title truncate-text"
                            >{track.title || "Unknown"}</span
                        >
                        <span class="card-subtitle truncate-text link">
                            <ArtistLinks
                                artist={track.artist}
                                artists={track.artists}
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

    <!-- Music Charts Carousel -->
    {#if loadingCharts}
        <section class="carousel-section charts-section" aria-busy="true" aria-label={$_('home.musicCharts')}>
            <h2 class="section-title">{$_('home.musicCharts')}</h2>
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
            <h2 class="section-title">{$_('home.musicCharts')}</h2>
            <div class="carousel-container">
                {#each charts as chart}
                    <div class="chart-card">
                        <div class="chart-card-header">
                            <h3>{chart.displayName}</h3>
                        </div>
                        <div class="chart-card-items">
                            {#if chart.items}
                                {#each chart.items.slice(0, 3) as item}
                                    <div 
                                        class="chart-mini-row" 
                                        role="button"
                                        tabindex="0"
                                        aria-label={`${item.title} - ${item.artist}`}
                                        on:click={(e) => handleContainerClick(e, () => playApiTrack(item, chart.items))}
                                        on:keydown={(e) => handleKeydown(e, () => playApiTrack(item, chart.items))}
                                    >
                                        <div class="mini-art">
                                            {#if item.coverUrl}
                                                <img src={item.coverUrl} alt={item.title} />
                                            {:else}
                                                <div class="mini-art-placeholder">
                                                    <Icon name="music" size={20} />
                                                </div>
                                            {/if}
                                        </div>
                                        <div class="mini-info">
                                            <span class="mini-title truncate-text">{item.title}</span>
                                            <span class="mini-artist truncate-text">{item.artist}</span>
                                        </div>
                                        <div class="mini-play">
                                            <Icon name="play" size={16} />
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

    <!-- Empty state if no content -->
    {#if $tracks.length === 0 && $albums.length === 0}
        {#if $isScanning}
            <div class="empty-home">
                <div class="empty-scanning">
                    <div class="scanning-spinner large"></div>
                    <span>{$_('common.scanningMusic')}</span>
                </div>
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
        padding-bottom: calc(var(--spacing-lg) + var(--bottom-chrome-inset, 0px) + var(--safe-area-bottom, 0px));
    }

    .home-highlights {
        display: contents;
    }

    .home-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: var(--spacing-lg)
            var(--home-pad-x) var(--spacing-md);
    }

    .home-header h1 {
        font-size: 1.5rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
    }

    .header-actions {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
    }

    .add-music-btn {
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
        transition: all var(--transition-fast);
        -webkit-tap-highlight-color: transparent;
    }

    .add-music-btn:hover {
        color: var(--text-primary);
        background-color: var(--surface-subtle-hover);
    }

    .add-music-btn:active {
        color: var(--accent-primary);
    }

    .scanning-indicator {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        color: var(--accent-primary);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-medium);
        padding: 0 var(--spacing-sm);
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
        to {
            transform: rotate(360deg);
        }
    }

    .settings-btn {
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
        transition: all var(--transition-fast);
        -webkit-tap-highlight-color: transparent;
    }

    .settings-btn:hover {
        color: var(--text-primary);
        background-color: var(--surface-subtle-hover);
    }

    /* ===== Quick Access Chips (Subsonic / ListenBrainz) ===== */
    .quick-access-chips {
        display: flex;
        flex-wrap: wrap;
        gap: var(--spacing-sm);
        padding: 0 var(--home-pad-x) var(--spacing-md);
    }

    .quick-chip {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        min-height: 44px;
        padding: 8px 16px;
        border-radius: var(--radius-full);
        background-color: var(--surface-subtle);
        border: 1px solid var(--border-subtle);
        color: var(--text-primary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        transition: background-color var(--transition-fast);
        -webkit-tap-highlight-color: transparent;
    }

    .quick-chip:hover,
    .quick-chip:focus-visible,
    .quick-chip:active {
        background-color: var(--surface-subtle-hover);
    }

    /* ===== Liked Songs Banner ===== */
    .liked-songs-banner-container {
        padding: 0 var(--home-pad-x) var(--spacing-lg);
    }

    .liked-songs-banner {
        width: 100%;
        display: flex;
        align-items: center;
        background: linear-gradient(135deg, #450af5, #8e44ad);
        border-radius: var(--radius-md);
        padding: var(--spacing-md);
        border: none;
        cursor: pointer;
        text-align: left;
        color: white;
        transition: transform 0.2s ease, filter 0.2s ease;
        -webkit-tap-highlight-color: transparent;
        box-shadow: 0 4px 12px rgba(0, 0, 0, 0.2);
    }

    .liked-songs-banner:hover,
    .liked-songs-banner:focus-visible {
        filter: brightness(1.08);
    }

    .liked-songs-banner:active {
        transform: scale(0.98);
    }

    .liked-banner-content {
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
    }

    .liked-banner-icon {
        width: 48px;
        height: 48px;
        background-color: rgba(255, 255, 255, 0.2);
        border-radius: var(--radius-sm);
        display: flex;
        align-items: center;
        justify-content: center;
        color: white;
    }

    .liked-banner-text {
        display: flex;
        flex-direction: column;
    }

    .liked-banner-title {
        font-size: 1.1rem;
        font-weight: var(--font-weight-bold);
        line-height: var(--line-height-tight);
    }

    .liked-banner-subtitle {
        font-size: 0.8rem;
        opacity: 0.8;
        font-weight: var(--font-weight-medium);
    }

    /* ===== Quick Play Grid (Spotify 2-col compact cards) ===== */
    .quick-play-grid {
        display: grid;
        grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
        gap: 8px;
        padding: 0 var(--home-pad-x) var(--spacing-lg);
    }

    .quick-play-card {
        display: flex;
        align-items: center;
        gap: 8px;
        background-color: var(--surface-subtle);
        border: 1px solid var(--border-subtle);
        border-radius: var(--radius-sm);
        overflow: hidden;
        height: 56px;
        cursor: pointer;
        transition: background-color 0.2s ease;
        padding: 0;
        text-align: left;
        color: var(--text-primary);
        -webkit-tap-highlight-color: transparent;
    }

    .quick-play-card:hover,
    .quick-play-card:focus-visible,
    .quick-play-card:active {
        background-color: var(--surface-subtle-hover);
    }

    .quick-play-art {
        width: 56px;
        height: 56px;
        flex-shrink: 0;
        overflow: hidden;
    }

    .quick-play-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .quick-play-name {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        padding-right: 8px;
        flex: 1;
        min-width: 0;
    }

    /* ===== Carousel Section ===== */
    .carousel-section {
        margin-bottom: var(--spacing-lg);
    }

    .section-title {
        font-size: 1.25rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        padding: 0 var(--home-pad-x);
        margin-bottom: var(--spacing-sm);
    }

    .carousel-container {
        display: flex;
        overflow-x: auto;
        gap: 12px;
        padding: 4px var(--home-pad-x) var(--spacing-md);
        scroll-padding-inline: var(--home-pad-x);
        scroll-snap-type: x mandatory;
        -webkit-overflow-scrolling: touch;
        scrollbar-width: none;
    }

    .carousel-container::-webkit-scrollbar {
        display: none;
    }

    /* ===== Spotify Card ===== */
    .spotify-card {
        flex: 0 0 auto;
        width: 150px;
        scroll-snap-align: start;
        background-color: var(--bg-elevated);
        border-radius: var(--radius-md);
        padding: 12px;
        transition: background-color 0.3s ease;
        cursor: pointer;
        border: none;
        text-align: left;
        color: var(--text-primary);
        -webkit-tap-highlight-color: transparent;
    }

    .spotify-card:hover,
    .spotify-card:focus-visible,
    .spotify-card:active {
        background-color: var(--bg-surface);
    }

    .card-art {
        width: 100%;
        aspect-ratio: 1;
        border-radius: var(--radius-sm);
        overflow: hidden;
        background-color: var(--bg-surface);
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
        bottom: 8px;
        right: 8px;
        width: 44px;
        height: 44px;
        border-radius: 50%;
        background-color: var(--accent-primary);
        color: var(--text-on-accent, #000000);
        display: flex;
        align-items: center;
        justify-content: center;
        opacity: 0;
        transform: translateY(8px);
        transition: all 0.3s ease;
        box-shadow: var(--shadow-md);
    }

    .spotify-card:hover .card-play-btn,
    .spotify-card:focus-visible .card-play-btn,
    .spotify-card:active .card-play-btn {
        opacity: 1;
        transform: translateY(0);
    }

    @media (hover: none), (pointer: coarse) {
        .card-play-btn {
            opacity: 0.92;
            transform: translateY(0);
        }
    }

    .art-placeholder {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        background-color: var(--bg-surface);
    }

    .art-placeholder-sm {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        background-color: var(--bg-surface);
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

    /* ===== Empty State ===== */
    .empty-home {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        padding: var(--spacing-xl);
        gap: var(--spacing-md);
        color: var(--text-subdued);
        text-align: center;
        min-height: 300px;
    }

    .empty-home h2 {
        font-size: 1.25rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .empty-home p {
        font-size: var(--font-size-base);
        color: var(--text-secondary);
    }

    .empty-scanning {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        margin-top: var(--spacing-lg);
        color: var(--accent-primary);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-medium);
    }

    .link {
        background: none;
        border: none;
        padding: 0;
        text-align: left;
        cursor: pointer;
        color: var(--text-secondary);
        max-width: fit-content;
    }

    /* ===== New Wide Card Style ===== */
    .wide-card {
        flex: 0 0 auto;
        width: 240px;
        scroll-snap-align: start;
        background-color: var(--bg-elevated);
        border-radius: var(--radius-md);
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 8px;
        transition: background-color 0.2s ease;
        -webkit-tap-highlight-color: transparent;
    }

    .wide-card:hover,
    .wide-card:focus-visible {
        background-color: var(--bg-surface);
    }

    .wide-card:active {
        background-color: var(--bg-surface);
        transform: scale(0.98);
    }

    .wide-card-art {
        width: 64px;
        height: 64px;
        border-radius: var(--radius-sm);
        overflow: hidden;
        flex-shrink: 0;
        background-color: var(--bg-surface);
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

    /* ===== New Top Songs List Style ===== */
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
        border-radius: var(--radius-sm);
        cursor: pointer;
        transition: background-color 0.2s ease;
        -webkit-tap-highlight-color: transparent;
    }

    .top-song-item:hover,
    .top-song-item:focus-visible,
    .top-song-item:active {
        background-color: var(--surface-subtle-hover);
    }

    .song-rank {
        width: 24px;
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-bold);
        color: var(--text-subdued);
        text-align: center;
    }

    .song-art {
        width: 48px;
        height: 48px;
        border-radius: 4px;
        overflow: hidden;
        flex-shrink: 0;
        background-color: var(--bg-surface);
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
        font-size: var(--font-size-sm);
        color: var(--text-secondary);
    }

    .song-count {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        color: var(--accent-primary);
        opacity: 0.8;
    }

    .art-placeholder-xs {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        background-color: var(--bg-surface);
    }

    /* ===== New Hero Card Style ===== */
    .hero-section {
        padding: 0 var(--home-pad-x) var(--spacing-lg);
    }

    .hero-card {
        position: relative;
        width: 100%;
        height: 180px;
        border-radius: var(--radius-lg);
        overflow: hidden;
        background-color: var(--bg-elevated);
        display: flex;
        flex-direction: column;
        justify-content: flex-end;
        padding: var(--spacing-md);
        box-shadow: 0 8px 24px rgba(0, 0, 0, 0.4);
        border: none;
        cursor: pointer;
        transition: transform 0.2s ease, filter 0.2s ease;
        -webkit-tap-highlight-color: transparent;
    }

    .hero-card:hover,
    .hero-card:focus-visible {
        filter: brightness(1.06);
    }

    .hero-card:active {
        transform: scale(0.98);
    }

    /* ===== Recap Card Style ===== */
    .recap-card-container {
        padding: 0 var(--home-pad-x) var(--spacing-lg);
    }

    .recap-card {
        position: relative;
        width: 100%;
        min-height: 152px;
        background: linear-gradient(
            135deg,
            color-mix(in srgb, var(--accent-primary) 22%, var(--bg-elevated)) 0%,
            var(--bg-surface) 100%
        );
        border-radius: var(--radius-lg);
        padding: 20px 22px;
        border: 1px solid color-mix(in srgb, var(--accent-primary) 32%, var(--border-color));
        overflow: hidden;
        display: flex;
        flex-direction: column;
        justify-content: center;
        text-align: left;
        cursor: pointer;
        box-shadow: var(--shadow-md);
        transition: transform 0.2s var(--ease-spring-smooth, cubic-bezier(0.16, 1, 0.3, 1)), filter 0.2s ease;
        -webkit-tap-highlight-color: transparent;
    }

    .recap-card:hover,
    .recap-card:focus-visible {
        filter: brightness(1.06);
    }

    .recap-card:active {
        transform: scale(0.98);
    }

    .recap-card-content {
        position: relative;
        z-index: 2;
    }

    .recap-label {
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        color: var(--accent-primary);
        margin-bottom: 4px;
        display: block;
    }

    .recap-title {
        font-size: 1.375rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin: 0 0 6px 0;
        line-height: 1.15;
    }

    .recap-text {
        font-size: var(--font-size-base);
        color: var(--text-secondary);
        margin: 0 0 14px 0;
        max-width: 82%;
    }

    .recap-pill {
        background: var(--accent-primary);
        color: var(--text-on-accent, #000000);
        padding: 7px 16px;
        border-radius: var(--radius-full);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-bold);
        width: fit-content;
    }

    .recap-card-decor {
        position: absolute;
        top: -20px;
        right: -20px;
        width: 140px;
        height: 140px;
        opacity: 0.12;
        z-index: 1;
        color: var(--accent-primary);
    }

    .hero-background {
        position: absolute;
        top: 0;
        left: 0;
        width: 100%;
        height: 100%;
        z-index: 0;
    }

    .bg-blur {
        width: 100%;
        height: 100%;
        object-fit: cover;
        filter: blur(20px) brightness(0.6);
        transform: scale(1.2);
    }

    .hero-overlay {
        position: absolute;
        top: 0;
        left: 0;
        width: 100%;
        height: 100%;
        background: linear-gradient(
            to bottom,
            transparent 0%,
            rgba(0, 0, 0, 0.8) 100%
        );
        z-index: 1;
    }

    .hero-content {
        position: relative;
        z-index: 2;
        width: 100%;
        display: flex;
        flex-direction: column;
        gap: 12px;
    }

    .hero-tag {
        font-size: 0.65rem;
        font-weight: 800;
        letter-spacing: 0.1em;
        color: var(--accent-primary);
        background-color: color-mix(in srgb, var(--accent-primary), transparent 90%);
        padding: 2px 8px;
        border-radius: var(--radius-full);
        width: fit-content;
    }

    .hero-main-info {
        display: flex;
        align-items: center;
        gap: 12px;
    }

    .hero-art-container {
        width: 64px;
        height: 64px;
        border-radius: var(--radius-sm);
        overflow: hidden;
        box-shadow: 0 4px 12px rgba(0, 0, 0, 0.3);
        flex-shrink: 0;
    }

    .hero-art-container img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .hero-text {
        flex: 1;
        min-width: 0;
    }

    .hero-title {
        font-size: 1.25rem;
        font-weight: 800;
        color: white;
        margin: 0;
        line-height: var(--line-height-tight);
    }

    .hero-artist {
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-semibold);
        color: rgba(255, 255, 255, 0.8);
        margin: 4px 0 0;
    }

    .hero-stats {
        display: flex;
        align-items: center;
        justify-content: space-between;
    }

    .play-stat {
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-bold);
        color: rgba(255, 255, 255, 0.6);
    }

    .hero-play-btn {
        width: 44px;
        height: 44px;
        border-radius: 50%;
        background-color: var(--accent-primary);
        color: var(--text-on-accent, #000000);
        display: flex;
        align-items: center;
        justify-content: center;
        box-shadow: var(--shadow-sm);
    }

    .link:hover {
        text-decoration: underline;
        color: var(--text-primary);
    }

    /* ── Mobile Charts Styles ── */
    .charts-section {
        margin-top: 8px;
    }

    .chart-card {
        width: 280px;
        background: var(--surface-subtle);
        border-radius: var(--radius-lg);
        padding: 16px;
        flex-shrink: 0;
        display: flex;
        flex-direction: column;
        gap: 12px;
        border: 1px solid var(--border-subtle);
    }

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
        background: linear-gradient(
            90deg,
            transparent 0%,
            rgba(255, 255, 255, 0.07) 50%,
            transparent 100%
        );
        animation: chart-shimmer 1.4s infinite;
    }

    @keyframes chart-shimmer {
        from { transform: translateX(-100%); }
        to { transform: translateX(100%); }
    }

    .chart-card-header h3 {
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-bold);
        margin: 0;
        color: var(--text-primary);
    }

    .chart-card-items {
        display: flex;
        flex-direction: column;
        gap: 10px;
    }

    .chart-mini-row {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 4px;
        border-radius: var(--radius-sm);
        cursor: pointer;
        transition: background-color 0.2s ease;
    }

    .chart-mini-row:hover,
    .chart-mini-row:focus-visible {
        background-color: var(--surface-subtle-hover);
    }

    .chart-mini-row:active {
        opacity: 0.7;
    }

    .add-music-btn:focus-visible,
    .settings-btn:focus-visible,
    .quick-chip:focus-visible,
    .liked-songs-banner:focus-visible,
    .quick-play-card:focus-visible,
    .spotify-card:focus-visible,
    .wide-card:focus-visible,
    .top-song-item:focus-visible,
    .hero-card:focus-visible,
    .recap-card:focus-visible,
    .chart-mini-row:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    .mini-art {
        width: 48px;
        height: 48px;
        border-radius: 4px;
        overflow: hidden;
        background: var(--bg-elevated);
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

    /* ===== Landscape Tablet & Smart TV Overrides ===== */
    :global(html.layout-wide-mobile) .mobile-home {
        --home-pad-x: 24px;
    }

    :global(html.layout-tv) .mobile-home {
        --home-pad-x: var(--tv-overscan-x, 24px);
    }

    :global(html.layout-wide-mobile) .home-highlights,
    :global(html.layout-tv) .home-highlights {
        display: grid;
        grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
        gap: var(--spacing-md);
        padding: 0 var(--home-pad-x) var(--spacing-lg);
        align-items: stretch;
    }

    :global(html.layout-wide-mobile) .home-highlights .liked-songs-banner-container,
    :global(html.layout-wide-mobile) .home-highlights .hero-section,
    :global(html.layout-tv) .home-highlights .liked-songs-banner-container,
    :global(html.layout-tv) .home-highlights .hero-section {
        padding: 0;
    }

    :global(html.layout-wide-mobile) .home-highlights .liked-songs-banner,
    :global(html.layout-tv) .home-highlights .liked-songs-banner {
        height: 100%;
    }

    :global(html.layout-wide-mobile) .quick-play-grid {
        grid-template-columns: repeat(3, minmax(0, 1fr));
        gap: 10px;
    }

    :global(html.layout-tv) .quick-play-grid {
        grid-template-columns: repeat(3, minmax(0, 1fr));
        gap: 12px;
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

    :global(html.layout-tv) .hero-card {
        height: 210px;
    }

    :global(html.layout-tv) .carousel-container {
        scroll-snap-type: x proximity;
        gap: 16px;
    }

    :global(html.layout-tv) .spotify-card {
        width: 180px;
    }

    :global(html.layout-tv) .wide-card {
        width: 280px;
    }

    :global(html.layout-tv) .chart-card {
        width: 320px;
    }
</style>
