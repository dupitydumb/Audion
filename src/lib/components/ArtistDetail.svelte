<script lang="ts">
    import { onMount } from "svelte";
    import { fly } from "svelte/transition";
    import { cubicOut } from "svelte/easing";
    import { get } from "svelte/store";
    import { appSettings } from "$lib/stores/settings";
    import { globalProviders, type MetadataArtistItem } from "$lib/plugins/providers";
    import { getTrackGenre, getTrackYear } from "$lib/utils/metadata";
    import { failedImageUrls, markImageFailed } from "$lib/utils/imageRetry";
    import type { Album, Track } from "$lib/api/tauri";
    import {
        getAlbumsByArtist,
        getTracksByArtist,
        formatDuration,
        getArtistMusicBrainzInfo,
        getSimilarArtistsMb,
        getArtistDiscographyMb,
        type MbArtistInfo,
        type MbSimilarArtist,
        type MbDiscographyItem,
    } from "$lib/api/tauri";
    import { playTracks, currentTrack, isPlaying, togglePlay } from "$lib/stores/player";
    import {
        goToArtists,
        goToAlbumDetail,
        goToArtistDetail,
        goBack,
        navigationHistory,
        activeHeroKey,
    } from "$lib/stores/view";
    import AlbumGrid from "./AlbumGrid.svelte";
    import TrackList from "./track-list/TrackList.svelte";
    import MediaCard from "./MediaCard.svelte";
    import SkeletonCard from "$lib/components/common/SkeletonCard.svelte";
    import { extractPalette } from "$lib/stores/palette";
    import { likedTrackIds, toggleLikeTrack } from "$lib/stores/liked";
    import { getAlbumCoverFromTracks } from "$lib/stores/library";
    import {
        downloadTracks,
        hasDownloadableTracks,
        needsDownloadLocation,
        showDownloadResult,
        type DownloadProgress,
    } from "$lib/services/downloadService";
    import { addToast } from "$lib/stores/toast";
    import { contextMenu } from "$lib/stores/ui";
    import {
        addTracksListToPlaylist,
        buildAddToPlaylistMenuItems,
        buildArtistContextMenu,
    } from "$lib/menus/contextMenus";
    import {
        artistPictureCache,
        getCachedArtistPicture,
        resolveArtistPicture,
        resolveArtistPictureFallback,
    } from "$lib/plugins/artist-picture";
    import { _, locale } from "svelte-i18n";
    import { isMobile } from "$lib/stores/mobile";
    import { longpress } from "$lib/actions/longpress";
    import Icon from "$lib/components/Icon.svelte";
    import EmptyState from "./EmptyState.svelte";

    export let artistName: string;

    let albums: Album[] = [];
    let tracks: Track[] = [];
    let loading = true;
    let loadError: string | null = null;
    type ArtistTab = "albums" | "tracks" | "about";
    const TAB_ORDER: Record<ArtistTab, number> = {
        albums: 0,
        tracks: 1,
        about: 2,
    };
    let activeTab: ArtistTab = "albums";
    let tabDirection = 1;

    // External/plugin artist metadata (complements MusicBrainz + local library metadata)
    let externalArtistMeta: MetadataArtistItem | null = null;
    let externalMetaSource: string | null = null;
    let externalMetaLoading = false;
    let externalMetaFetched = false;
    let aboutRequestId = 0;

    // MusicBrainz artist info
    let mbInfo: MbArtistInfo | null = null;
    let mbLoading = false;
    let mbError: string | null = null;
    let mbFetched = false;

    // Similar artists from MB
    let similarArtists: MbSimilarArtist[] = [];
    let similarLoading = false;
    let similarFetched = false;

    // MusicBrainz discography
    let discography: MbDiscographyItem[] = [];
    let discoLoading = false;
    let discoFetched = false;
    let showAllDiscoTypes = false;
    let failedCovers = new Set<string>();

    const DISCO_PRIMARY = ["album", "single"];

    function discoTypeClass(rt: string): string {
        const l = rt.toLowerCase();
        if (l === "album") return "rt-album";
        if (l === "single") return "rt-single";
        if (l === "ep") return "rt-ep";
        if (l === "live") return "rt-live";
        if (l === "compilation") return "rt-compilation";
        if (l === "soundtrack") return "rt-soundtrack";
        if (l === "remix") return "rt-remix";
        return "rt-other";
    }

    $: filteredDisco = showAllDiscoTypes
        ? discography
        : discography.filter((d) =>
              DISCO_PRIMARY.includes(d.release_type.toLowerCase()),
          );
    $: hiddenDiscoCount = discography.length - filteredDisco.length;

    function handleCoverError(mbid: string) {
        failedCovers.add(mbid);
        failedCovers = failedCovers; // trigger reactivity
    }

    function canUseMusicBrainz(): boolean {
        return !get(appSettings).offlineMode && globalProviders.isProviderEnabled("metadata", "musicbrainz");
    }

    async function loadMbInfo() {
        if (mbFetched || mbLoading || !canUseMusicBrainz()) return;
        mbLoading = true;
        mbError = null;
        try {
            mbInfo = await getArtistMusicBrainzInfo(artistName);
        } catch (e: any) {
            mbError = e?.toString?.() || "Failed to load artist info";
        } finally {
            mbLoading = false;
            mbFetched = true;
        }
    }

    async function loadSimilarArtists() {
        if (similarFetched || similarLoading || !canUseMusicBrainz()) return;
        similarLoading = true;
        try {
            similarArtists = await getSimilarArtistsMb(artistName);
        } catch (e) {
            console.warn("[ArtistDetail] Similar artists fetch failed:", e);
        } finally {
            similarLoading = false;
            similarFetched = true;
        }
    }

    async function loadDiscography() {
        if (discoFetched || discoLoading || !canUseMusicBrainz()) return;
        discoLoading = true;
        try {
            discography = await getArtistDiscographyMb(artistName);
        } catch (e) {
            console.warn("[ArtistDetail] Discography fetch failed:", e);
        } finally {
            discoLoading = false;
            discoFetched = true;
        }
    }

    function formatSourceLabel(sourceType?: string | null): string {
        if (!sourceType || sourceType === "local") return "Local Library";
        const normalized = sourceType.trim().toLowerCase();
        if (normalized === "subsonic" || normalized === "navidrome") return "Subsonic";
        if (normalized === "youtube" || normalized === "ytmusic") return "YouTube";
        if (normalized === "spotify") return "Spotify";
        if (normalized === "tidal") return "Tidal";
        if (normalized === "jellyfin") return "Jellyfin";
        return sourceType.charAt(0).toUpperCase() + sourceType.slice(1);
    }

    $: localArtistMeta = (() => {
        const genreMap = new Map<string, string>();
        const years: number[] = [];
        const sourceLabels = new Set<string>();
        const streamSourceIds = new Set<string>();

        for (const t of tracks) {
            const g = getTrackGenre(t);
            if (g) {
                for (const part of g.split(/[;,/|]/)) {
                    const clean = part.trim();
                    if (clean && !genreMap.has(clean.toLowerCase())) {
                        genreMap.set(clean.toLowerCase(), clean);
                    }
                }
            }
            const y = getTrackYear(t);
            if (y) {
                const parsedYear = parseInt(y, 10);
                if (!Number.isNaN(parsedYear)) years.push(parsedYear);
            }
            const st = t.source_type && t.source_type !== "local" ? t.source_type : null;
            sourceLabels.add(formatSourceLabel(st));
            if (st) streamSourceIds.add(st.toLowerCase());
        }

        years.sort((a, b) => a - b);
        const yearSpan =
            years.length === 0
                ? null
                : years[0] === years[years.length - 1]
                  ? String(years[0])
                  : `${years[0]} – ${years[years.length - 1]}`;

        return {
            genres: Array.from(genreMap.values()),
            yearSpan,
            sources: Array.from(sourceLabels),
            streamSourceIds: Array.from(streamSourceIds),
        };
    })();

    $: mergedAboutGenres = (() => {
        const seen = new Map<string, string>();
        const add = (list?: string[] | null) => {
            if (!list) return;
            for (const g of list) {
                const clean = String(g || "").trim();
                if (clean && !seen.has(clean.toLowerCase())) {
                    seen.set(clean.toLowerCase(), clean);
                }
            }
        };
        add(mbInfo?.genres);
        add(externalArtistMeta?.genres);
        add(localArtistMeta.genres);
        return Array.from(seen.values());
    })();

    $: mergedAboutBio = mbInfo?.bio || externalArtistMeta?.bio || null;
    $: mergedAboutWikiUrl = mbInfo?.wikipedia_url || externalArtistMeta?.wikipedia_url || null;
    $: mergedAboutDisambiguation = mbInfo?.disambiguation || externalArtistMeta?.disambiguation || null;
    $: mergedAboutCountry = externalArtistMeta?.country || null;
    $: mergedAboutYears = externalArtistMeta?.active_years || localArtistMeta.yearSpan || null;
    $: hasAnyAboutOverview =
        tracks.length > 0 ||
        albums.length > 0 ||
        Boolean(mergedAboutCountry) ||
        Boolean(mergedAboutYears);
    $: hasAnyAboutDetails =
        hasAnyAboutOverview ||
        mergedAboutGenres.length > 0 ||
        Boolean(mergedAboutBio) ||
        Boolean(mergedAboutWikiUrl) ||
        Boolean(mergedAboutDisambiguation);
    $: aboutAttributionSources = [
        ...(localArtistMeta.sources.length > 0 ? localArtistMeta.sources : []),
        ...(mbInfo ? ["MusicBrainz"] : []),
        ...(externalMetaSource ? [externalMetaSource] : []),
    ];

    async function loadExternalArtistMeta() {
        if (externalMetaFetched || externalMetaLoading || get(appSettings).offlineMode) return;
        const providers = globalProviders
            .getAllMetadataProviders()
            .filter((p) => p.id !== "musicbrainz");
        if (providers.length === 0) {
            externalMetaFetched = true;
            return;
        }

        const reqId = aboutRequestId;
        const targetName = artistName;
        const preferredIds = new Set(localArtistMeta.streamSourceIds);
        const orderedProviders = [...providers].sort((a, b) => {
            const aMatch = preferredIds.has(a.id.toLowerCase()) ? 0 : 1;
            const bMatch = preferredIds.has(b.id.toLowerCase()) ? 0 : 1;
            return aMatch - bMatch;
        });

        externalMetaLoading = true;
        try {
            const lowerTarget = targetName.trim().toLowerCase();
            for (const provider of orderedProviders) {
                try {
                    let candidate: MetadataArtistItem | null = null;
                    if (provider.enrichArtist) {
                        const enriched = await provider.enrichArtist({ name: targetName });
                        if (enriched) {
                            candidate = {
                                id: enriched.id || targetName,
                                name: enriched.name || targetName,
                                bio: enriched.bio,
                                genres: enriched.genres,
                                country: enriched.country,
                                active_years: enriched.active_years,
                                disambiguation: enriched.disambiguation,
                                wikipedia_url: enriched.wikipedia_url,
                                provider_id: provider.id,
                            };
                        }
                    }
                    if (!candidate && provider.search) {
                        const res = await provider.search(targetName, "artist");
                        const list = res?.artists ?? [];
                        const best =
                            list.find((a) => a.name?.trim().toLowerCase() === lowerTarget) ||
                            list[0];
                        if (best) {
                            if (provider.getArtist && best.id) {
                                try {
                                    const full = await provider.getArtist(best.id);
                                    candidate = full || best;
                                } catch {
                                    candidate = best;
                                }
                            } else {
                                candidate = best;
                            }
                        }
                    }

                    const hasUsefulInfo = Boolean(
                        candidate &&
                            (candidate.bio ||
                                (candidate.genres && candidate.genres.length > 0) ||
                                candidate.country ||
                                candidate.active_years ||
                                candidate.disambiguation ||
                                candidate.wikipedia_url),
                    );
                    if (hasUsefulInfo && reqId === aboutRequestId) {
                        externalArtistMeta = candidate;
                        externalMetaSource = provider.name || provider.id;
                        break;
                    }
                } catch (err) {
                    console.warn(`[ArtistDetail] External metadata provider "${provider.id}" failed:`, err);
                }
            }
        } finally {
            if (reqId === aboutRequestId) {
                externalMetaLoading = false;
                externalMetaFetched = true;
            }
        }
    }

    function selectTab(next: ArtistTab) {
        if (next === activeTab) return;
        tabDirection = TAB_ORDER[next] > TAB_ORDER[activeTab] ? 1 : -1;
        activeTab = next;
        if (next === "about") {
            loadMbInfo();
            loadExternalArtistMeta();
            loadSimilarArtists();
            loadDiscography();
        }
    }

    $: totalDuration = tracks.reduce((sum, t) => sum + (t.duration || 0), 0);

    function handleBack() {
        if ($navigationHistory.canGoBack) {
            goBack();
        } else {
            goToArtists();
        }
    }

    function retryMbInfo() {
        mbFetched = false;
        loadMbInfo();
    }

    async function loadArtistData() {
        loading = true;
        loadError = null;
        try {
            const [albumData, trackData] = await Promise.all([
                getAlbumsByArtist(artistName),
                getTracksByArtist(artistName),
            ]);
            albums = albumData;
            tracks = trackData;
        } catch (error: any) {
            console.error("Failed to load artist:", error);
            loadError = error?.message || error?.toString?.() || $_("common.error", { default: "Failed to load artist" });
        } finally {
            loading = false;
        }
    }

    function handleShufflePlay() {
        if (tracks.length === 0) return;
        const randomIndex = Math.floor(Math.random() * tracks.length);
        playTracks(tracks, randomIndex, {
            type: "artist",
            artistName,
            displayName: artistName,
        }, { shuffle: true });
    }

    function handlePlayAll() {
        if (tracks.length > 0) {
            playTracks(tracks, 0, {
                type: "artist",
                artistName: artistName,
                displayName: artistName,
            }, { shuffle: false });
        }
    }

    function getArtistInitial(name: string): string {
        return name.charAt(0).toUpperCase();
    }

    // Download state
    let isDownloading = false;
    let downloadProgress = "";

    // Artist picture handling (reads shared reactive cache synchronously)
    let failedImage = false;
    let requestedSimilarPics = new Set<string>();
    $: artistPictureUrl = getCachedArtistPicture(artistName, $artistPictureCache);

    async function getArtistPicture(name: string) {
        if (!name) return;
        if (getCachedArtistPicture(name)) return;
        try {
            await resolveArtistPicture(name);
        } catch (error) {
            console.log(
                "[ArtistDetail] Failed to fetch artist picture:",
                error,
            );
        }
    }

    $: if (similarArtists.length > 0) {
        for (const a of similarArtists) {
            if (!requestedSimilarPics.has(a.name) && !getCachedArtistPicture(a.name)) {
                requestedSimilarPics.add(a.name);
                void resolveArtistPicture(a.name);
            }
        }
    }

    function handleImageError() {
        failedImage = true;
    }

    onMount(() => {
        loadArtistData();
        void getArtistPicture(artistName);
    });

    // Reload when artistName changes
    $: if (artistName) {
        failedImage = false;
        loadArtistData();
        void getArtistPicture(artistName);
        // Reset About metadata so it gets re-fetched for the new artist
        aboutRequestId += 1;
        mbInfo = null;
        mbFetched = false;
        mbError = null;
        externalArtistMeta = null;
        externalMetaSource = null;
        externalMetaFetched = false;
        externalMetaLoading = false;
        similarArtists = [];
        similarFetched = false;
        discography = [];
        discoFetched = false;
        showAllDiscoTypes = false;
        failedCovers = new Set();
        heroAccentColor = null;
        heroIsLight = false;
        if (activeTab === "about") {
            loadMbInfo();
            loadExternalArtistMeta();
            loadSimilarArtists();
            loadDiscography();
        }
    }

    $: hasDownloadable = hasDownloadableTracks(tracks);

    async function handleDownloadAll() {
        if (isDownloading) return;

        if (needsDownloadLocation()) {
            addToast(
                "Please configure a download location in Settings first",
                "error",
            );
            return;
        }

        isDownloading = true;
        downloadProgress = "Starting...";

        try {
            const result = await downloadTracks(
                tracks,
                (progress: DownloadProgress) => {
                    downloadProgress = `${progress.current}/${progress.total}`;
                },
            );

            showDownloadResult(result);
        } catch (error) {
            console.error("Download failed:", error);
            addToast("Download failed unexpectedly", "error");
        } finally {
            isDownloading = false;
            downloadProgress = "";
        }
    }

    function handleContextMenu(e: MouseEvent, anchorRect?: DOMRect) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: anchorRect ? anchorRect.left : e.clientX,
            y: anchorRect ? anchorRect.bottom : e.clientY,
            items: buildArtistContextMenu({
                artist: { name: artistName },
                showPlay: true,
                onPlay: handlePlayAll,
                getTracks: async () => tracks,
                t: $_,
            }),
        });
    }

    function openHeaderMenu(e: MouseEvent) {
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        handleContextMenu(e, rect);
    }

    function openAddToPlaylistMenu(e: MouseEvent) {
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        contextMenu.set({
            visible: true,
            x: rect.left,
            y: rect.bottom + 4,
            items: buildAddToPlaylistMenuItems($_, async (pid) => {
                try {
                    await addTracksListToPlaylist(pid, tracks, artistName);
                } catch (err) {
                    console.error("[ArtistDetail] addArtistToPlaylist failed:", err);
                    addToast("Failed to add artist to playlist", "error");
                }
            }),
        });
    }

    // Dynamic Ambient Hero Banner Palette
    let heroAccentColor: string | null = null;
    let heroIsLight = false;
    let heroPaletteRequestId = 0;

    function checkIsLight(hex: string, lum?: number): boolean {
        if (typeof lum === "number") {
            return lum > 0.45;
        }
        const clean = hex.replace("#", "");
        if (clean.length !== 6) return false;
        const r = parseInt(clean.slice(0, 2), 16) / 255;
        const g = parseInt(clean.slice(2, 4), 16) / 255;
        const b = parseInt(clean.slice(4, 6), 16) / 255;
        const toLinear = (c: number) => c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
        const l = 0.2126 * toLinear(r) + 0.7152 * toLinear(g) + 0.0722 * toLinear(b);
        return l > 0.45;
    }

    $: artistCoverUrl =
        artistPictureUrl && !failedImage
            ? artistPictureUrl
            : albums.length > 0
              ? getAlbumCoverFromTracks(albums[0].id)
              : null;

    async function updateHeroPalette(coverUrl: string | null) {
        const thisRequestId = ++heroPaletteRequestId;
        const fallbackAlbumCover =
            albums.length > 0 ? getAlbumCoverFromTracks(albums[0].id) : null;
        if (!coverUrl && !fallbackAlbumCover) {
            heroAccentColor = null;
            heroIsLight = false;
            return;
        }
        try {
            let palette = coverUrl ? await extractPalette(coverUrl) : null;
            if (thisRequestId !== heroPaletteRequestId) return;
            if ((!palette || palette.length === 0) && fallbackAlbumCover && fallbackAlbumCover !== coverUrl) {
                palette = await extractPalette(fallbackAlbumCover);
                if (thisRequestId !== heroPaletteRequestId) return;
            }
            if (palette && palette.length > 0) {
                heroAccentColor = palette[0].hex;
                heroIsLight = checkIsLight(palette[0].hex, palette[0].luminance) || !palette[0].isDark;
            } else {
                heroAccentColor = null;
                heroIsLight = false;
            }
        } catch (e) {
            if (thisRequestId !== heroPaletteRequestId) return;
            console.warn("[ArtistDetail] extractPalette failed:", e);
            heroAccentColor = null;
            heroIsLight = false;
        }
    }

    $: updateHeroPalette(artistCoverUrl);

    // Sticky Action Toolbar on Scroll
    let headerElement: HTMLElement | undefined = undefined;
    let isScrolledPastHero = false;

    function handleScroll(e: Event) {
        const target = e.currentTarget as HTMLElement;
        if (target && typeof target.scrollTop === "number") {
            const heroHeight = headerElement ? Math.max(120, headerElement.offsetHeight - 56) : 180;
            isScrolledPastHero = target.scrollTop >= heroHeight;
        }
    }

    $: isThisArtistPlaying =
        $isPlaying && tracks.some((t) => t.id === $currentTrack?.id);

    function handlePlayPause() {
        if (isThisArtistPlaying) {
            togglePlay();
        } else {
            handlePlayAll();
        }
    }

    $: isArtistLiked =
        tracks.length > 0 && tracks.every((t) => $likedTrackIds.has(t.id));

    async function handleToggleLike() {
        if (tracks.length === 0) return;
        const shouldLike = !isArtistLiked;
        for (const t of tracks) {
            if ($likedTrackIds.has(t.id) !== shouldLike) {
                await toggleLikeTrack(t);
            }
        }
    }
</script>

<div class="artist-detail" on:scroll={handleScroll}>
    {#if loading}
        <div class="artist-skeleton" aria-busy="true" aria-label={$_('artist.loading')}>
            <header class="artist-header skeleton-hero">
                <div class="skeleton-avatar-box">
                    <div class="shimmer-wave"></div>
                </div>
                <div class="skeleton-hero-info">
                    <div class="skeleton-badge shimmer-box"></div>
                    <div class="skeleton-title shimmer-box"></div>
                    <div class="skeleton-meta shimmer-box"></div>
                    <div class="skeleton-actions">
                        <div class="skeleton-btn shimmer-box"></div>
                    </div>
                </div>
            </header>
            <div class="skeleton-tabs">
                <div class="skeleton-tab shimmer-box"></div>
                <div class="skeleton-tab shimmer-box"></div>
                <div class="skeleton-tab shimmer-box"></div>
            </div>
            <div class="skeleton-cards-grid">
                {#each Array(8) as _}
                    <SkeletonCard variant="square" />
                {/each}
            </div>
        </div>
    {:else if loadError}
        <EmptyState
            icon="alert-circle"
            title={$_("artist.loadError", { default: "Failed to load artist" })}
            description={loadError}
            actionLabel={$_("common.retry", { default: "Retry" })}
            onAction={loadArtistData}
        />
    {:else}
        <!-- Sticky 56px Top Bar -->
        <div
            class="sticky-action-bar"
            class:visible={isScrolledPastHero}
            aria-label="Artist navigation and actions"
        >
            <div class="sticky-left">
                <button
                    class="top-bar-btn"
                    on:click={handleBack}
                    aria-label={$_("common.back")}
                    title={$_("common.back")}
                >
                    <Icon name="arrow-left" size={22} />
                </button>
                <div class="sticky-meta" class:revealed={isScrolledPastHero}>
                    <span class="sticky-title">{artistName}</span>
                </div>
            </div>
            <div class="sticky-right">
                <button
                    class="top-bar-btn sticky-reveal"
                    class:revealed={isScrolledPastHero}
                    class:liked={isArtistLiked}
                    on:click={handleToggleLike}
                    aria-label={isArtistLiked ? $_("liked.unlike") : $_("liked.like")}
                    title={isArtistLiked ? $_("liked.unlike") : $_("liked.like")}
                >
                    <Icon name={isArtistLiked ? "heart-filled" : "heart"} size={18} />
                </button>
                <button
                    class="sticky-play-btn sticky-reveal"
                    class:revealed={isScrolledPastHero}
                    on:click={handlePlayPause}
                    aria-label={isThisArtistPlaying ? $_("common.pause") : $_("artist.playAll")}
                    title={isThisArtistPlaying ? $_("common.pause") : $_("artist.playAll")}
                >
                    <Icon name={isThisArtistPlaying ? "pause" : "play"} size={18} fill="currentColor" />
                </button>
                <button
                    class="top-bar-btn"
                    on:click|stopPropagation={openHeaderMenu}
                    aria-label={$_("common.more")}
                    title={$_("common.more")}
                >
                    <Icon name={$isMobile ? "more-vertical" : "more-horizontal"} size={20} />
                </button>
            </div>
        </div>

        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <header
            class="artist-header"
            class:light-hero={heroIsLight}
            style="--hero-accent-color: {heroAccentColor || 'var(--bg-surface)'};"
            on:contextmenu={handleContextMenu}
            use:longpress={{
                onLongPress: ({ clientX, clientY }) =>
                    handleContextMenu(
                        new MouseEvent("contextmenu", {
                            clientX,
                            clientY,
                            bubbles: true,
                            cancelable: true,
                        }),
                    ),
            }}
            bind:this={headerElement}
        >
            <div
                class="artist-avatar"
                style:view-transition-name={$activeHeroKey === `artist:${artistName}` ? "active-hero-art" : "none"}
            >
                {#if artistPictureUrl && !failedImage && !$failedImageUrls.has(artistPictureUrl)}
                    <img
                        src={artistPictureUrl}
                        alt={artistName}
                        class="artist-picture"
                        on:error={() => {
                            markImageFailed(artistPictureUrl);
                            void resolveArtistPictureFallback(artistName, artistPictureUrl);
                        }}
                    />
                {:else}
                    <span class="artist-initial"
                        >{getArtistInitial(artistName)}</span
                    >
                {/if}
            </div>
            <div class="artist-info">
                <span class="artist-type">{$_('artist.type')}</span>
                <h1 class="artist-name">{artistName}</h1>
                <div class="artist-meta">
                    <span>{$_('artist.albums', { values: { count: albums.length } })}</span>
                    <span class="separator">•</span>
                    <span>{$_('artist.songs', { values: { count: tracks.length } })}</span>
                    <span class="separator">•</span>
                    <span>{formatDuration(totalDuration)}</span>
                </div>
                <div class="artist-actions">
                    {#if $isMobile}
                        <div class="mobile-action-left">
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click={handleShufflePlay}
                                disabled={tracks.length === 0}
                                aria-label={$_("liked.shuffle")}
                                title={$_("liked.shuffle")}
                            >
                                <Icon name="shuffle" size={20} />
                            </button>
                            <button
                                type="button"
                                class="mobile-icon-action"
                                class:liked={isArtistLiked}
                                on:click={handleToggleLike}
                                aria-label={isArtistLiked ? $_("liked.unlike") : $_("liked.like")}
                                title={isArtistLiked ? $_("liked.unlike") : $_("liked.like")}
                            >
                                <Icon name={isArtistLiked ? "heart-filled" : "heart"} size={20} />
                            </button>
                            {#if hasDownloadable}
                                <button
                                    type="button"
                                    class="mobile-icon-action"
                                    on:click={handleDownloadAll}
                                    disabled={isDownloading}
                                    aria-label={$_("artist.downloadAll")}
                                    title={$_("artist.downloadAll")}
                                >
                                    {#if isDownloading}
                                        <div class="spinner-sm"></div>
                                    {:else}
                                        <Icon name="download" size={20} />
                                    {/if}
                                </button>
                            {/if}
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click|stopPropagation={openHeaderMenu}
                                aria-label={$_("common.more")}
                                title={$_("common.more")}
                            >
                                <Icon name="more-vertical" size={20} />
                            </button>
                        </div>
                        <button
                            type="button"
                            class="mobile-fab-play"
                            on:click={handlePlayPause}
                            disabled={tracks.length === 0}
                            aria-label={isThisArtistPlaying ? $_("common.pause") : $_("artist.playAll")}
                            title={isThisArtistPlaying ? $_("common.pause") : $_("artist.playAll")}
                        >
                            <Icon name={isThisArtistPlaying ? "pause" : "play"} size={24} fill="currentColor" />
                        </button>
                    {:else}
                        <button
                            class="btn-primary play-all-btn"
                            on:click={handlePlayAll}
                            disabled={tracks.length === 0}
                        >
                            <Icon name="play" size={24} fill="currentColor" />
                            {$_('artist.playAll')}
                        </button>

                        <button
                            type="button"
                            class="btn-secondary"
                            on:click|stopPropagation={openAddToPlaylistMenu}
                            disabled={tracks.length === 0}
                            title={$_('contextMenu.addToPlaylist', { default: 'Add to Playlist' })}
                        >
                            <Icon name="list-music" size={18} />
                            <span>{$_('contextMenu.addToPlaylist', { default: 'Add to Playlist' })}</span>
                        </button>

                        {#if hasDownloadable}
                            <button
                                class="btn-secondary download-btn"
                                on:click={handleDownloadAll}
                                disabled={isDownloading}
                            >
                                {#if isDownloading}
                                    <div class="spinner-sm"></div>
                                    <span>{downloadProgress}</span>
                                {:else}
                                    <Icon name="download" size={24} />
                                    <span>{$_('artist.downloadAll')}</span>
                                {/if}
                            </button>
                        {/if}

                        <button
                            type="button"
                            class="btn-icon-more"
                            on:click|stopPropagation={openHeaderMenu}
                            aria-label={$_('common.more')}
                            title={$_('common.more')}
                        >
                            <Icon name="more-vertical" size={18} />
                        </button>
                    {/if}
                </div>
            </div>
        </header>

        <div class="tabs" role="tablist">
            <button
                class="tab"
                role="tab"
                aria-selected={activeTab === "albums"}
                class:active={activeTab === "albums"}
                on:click={() => selectTab("albums")}
            >
                {$_('artist.tabAlbums')}
            </button>
            <button
                class="tab"
                role="tab"
                aria-selected={activeTab === "tracks"}
                class:active={activeTab === "tracks"}
                on:click={() => selectTab("tracks")}
            >
                {$_('artist.tabTracks')}
            </button>
            <button
                class="tab"
                role="tab"
                aria-selected={activeTab === "about"}
                class:active={activeTab === "about"}
                on:click={() => selectTab("about")}
            >
                {$_('artist.tabAbout')}
            </button>
        </div>

        <div class="artist-content">
            {#if activeTab === "albums"}
                <div
                    class="artist-tab-pane"
                    in:fly={{ x: tabDirection * 24, duration: 200, easing: cubicOut }}
                >
                    {#if albums.length === 0}
                        <EmptyState
                            icon="disc"
                            title={$_("albums.emptyTitle", { default: "No albums found" })}
                        />
                    {:else}
                        <AlbumGrid {albums} externalScroll={true} />
                    {/if}
                </div>
            {:else if activeTab === "tracks"}
                <div
                    class="artist-tab-pane"
                    in:fly={{ x: tabDirection * 24, duration: 200, easing: cubicOut }}
                >
                    {#if tracks.length === 0}
                        <EmptyState
                            icon="music"
                            title={$_("tracks.emptyTitle", { default: "No tracks found" })}
                        />
                    {:else}
                        <TrackList
                            {tracks}
                            showAlbum={true}
                            externalScroll={true}
                            playbackContext={{
                                type: "artist",
                                artistName,
                                displayName: artistName,
                            }}
                        />
                    {/if}
                </div>
            {:else}
                <!-- About tab: Local + External/Stream + MusicBrainz metadata -->
                <div
                    class="about-panel artist-tab-pane"
                    in:fly={{ x: tabDirection * 24, duration: 200, easing: cubicOut }}
                >
                    {#if hasAnyAboutOverview}
                        <section class="about-section">
                            <h3 class="about-heading">{$_('artist.overview', { default: 'Overview' })}</h3>
                            <div class="about-facts-grid">
                                {#if localArtistMeta.sources.length > 0}
                                    <div class="about-fact-card">
                                        <span class="fact-label">{$_('common.source', { default: 'Source' })}</span>
                                        <span class="fact-value">{localArtistMeta.sources.join(" • ")}</span>
                                    </div>
                                {/if}
                                {#if mergedAboutYears}
                                    <div class="about-fact-card">
                                        <span class="fact-label">{$_('common.years', { default: 'Years' })}</span>
                                        <span class="fact-value">{mergedAboutYears}</span>
                                    </div>
                                {/if}
                                {#if mergedAboutCountry}
                                    <div class="about-fact-card">
                                        <span class="fact-label">{$_('common.country', { default: 'Country' })}</span>
                                        <span class="fact-value">{mergedAboutCountry}</span>
                                    </div>
                                {/if}
                                <div class="about-fact-card">
                                    <span class="fact-label">{$_('artist.tabAlbums')}</span>
                                    <span class="fact-value">{albums.length}</span>
                                </div>
                                <div class="about-fact-card">
                                    <span class="fact-label">{$_('artist.tabTracks')}</span>
                                    <span class="fact-value">{tracks.length}</span>
                                </div>
                                {#if totalDuration > 0}
                                    <div class="about-fact-card">
                                        <span class="fact-label">{$_('common.duration', { default: 'Duration' })}</span>
                                        <span class="fact-value">{formatDuration(totalDuration)}</span>
                                    </div>
                                {/if}
                            </div>
                        </section>
                    {/if}

                    {#if mergedAboutGenres.length > 0}
                        <section class="about-section">
                            <h3 class="about-heading">{$_('artist.genres')}</h3>
                            <div class="genre-pills">
                                {#each mergedAboutGenres as genre}
                                    <span class="genre-pill">{genre}</span>
                                {/each}
                            </div>
                        </section>
                    {/if}

                    {#if mbLoading || externalMetaLoading}
                        <div class="about-loading">
                            <div class="spinner"></div>
                            <span>{$_('artist.lookingUp')}</span>
                        </div>
                    {:else if mbError && !mergedAboutBio && !externalArtistMeta}
                        <EmptyState
                            icon="alert-circle"
                            title={$_("artist.loadError", { default: "Failed to load artist info" })}
                            description={mbError}
                            actionLabel={$_("common.retry", { default: "Retry" })}
                            onAction={retryMbInfo}
                        />
                    {:else if mergedAboutBio || mergedAboutWikiUrl || mergedAboutDisambiguation}
                        {#if mergedAboutBio}
                            <section class="about-section">
                                <h3 class="about-heading">{$_('artist.about')}</h3>
                                <p class="about-bio">{mergedAboutBio}</p>
                            </section>
                        {/if}

                        {#if mergedAboutWikiUrl}
                            <a
                                class="wiki-link"
                                href={mergedAboutWikiUrl}
                                target="_blank"
                                rel="noopener noreferrer"
                            >
                                <Icon name="external-link" size={16} />
                                {$_('artist.readOnWikipedia')}
                            </a>
                        {/if}

                        {#if mergedAboutDisambiguation}
                            <p class="about-disambiguation">
                                ({mergedAboutDisambiguation})
                            </p>
                        {/if}
                    {:else if !hasAnyAboutDetails}
                        <EmptyState
                            icon="user"
                            title={$_('artist.noInfoFound')}
                        />
                    {/if}

                    {#if aboutAttributionSources.length > 0}
                        <p class="mb-attribution">
                            {aboutAttributionSources.join(" • ")}
                        </p>
                    {/if}

                    <!-- ── Similar / Related Artists ── -->
                    <section class="about-section">
                        <h3 class="about-heading">{$_('artist.relatedArtists')}</h3>
                        {#if similarLoading}
                            <div class="about-loading">
                                <div class="spinner"></div>
                                <span>{$_('artist.lookingUpRelated')}</span>
                            </div>
                        {:else if similarArtists.length > 0}
                            <div class="similar-list">
                                {#each similarArtists as a}
                                    {@const simPic = getCachedArtistPicture(a.name, $artistPictureCache)}
                                    <MediaCard
                                        variant="round"
                                        primaryText={a.name}
                                        secondaryText={a.relation_type}
                                        isPinned={false}
                                        on:click={() =>
                                            goToArtistDetail(a.name)}
                                    >
                                        <svelte:fragment slot="cover">
                                            {#if simPic && !$failedImageUrls.has(simPic)}
                                                <img
                                                    src={simPic}
                                                    alt={a.name}
                                                    loading="lazy"
                                                    decoding="async"
                                                    on:error={() => {
                                                        markImageFailed(simPic);
                                                        void resolveArtistPictureFallback(a.name, simPic);
                                                    }}
                                                />
                                            {:else}
                                                <div class="artist-initial-sm">
                                                    {a.name.charAt(0).toUpperCase()}
                                                </div>
                                            {/if}
                                        </svelte:fragment>
                                        <svelte:fragment slot="extra-info">
                                            {#if a.in_library}
                                                <span
                                                    class="in-library-dot"
                                                    title="In your library"
                                                    >•</span
                                                >
                                            {/if}
                                        </svelte:fragment>
                                    </MediaCard>
                                {/each}
                            </div>
                        {:else if similarFetched}
                            <p class="about-empty-sm">
                                {$_('artist.noRelatedFound')}
                            </p>
                        {/if}
                    </section>

                    <!-- ── Discography ── -->
                    <section class="about-section">
                        <div class="disco-section-header">
                            <h3 class="about-heading">
                                {$_('artist.discography')}
                            </h3>
                            {#if discoFetched && (hiddenDiscoCount > 0 || showAllDiscoTypes)}
                                <button
                                    class="disco-toggle-btn"
                                    on:click={() =>
                                        (showAllDiscoTypes =
                                            !showAllDiscoTypes)}
                                >
                                    {showAllDiscoTypes
                                        ? $_('artist.albumsAndSingles')
                                        : $_('artist.showAll', { values: { count: discography.length } })}
                                </button>
                            {/if}
                        </div>
                        {#if discoLoading}
                            <div class="disco-grid">
                                {#each Array(6) as _}
                                    <SkeletonCard variant="square" />
                                {/each}
                            </div>
                        {:else if filteredDisco.length > 0}
                            <div class="disco-grid">
                                {#each filteredDisco as item, i (`${item.mbid || item.title}-${i}`)}
                                    <MediaCard
                                        primaryText={item.title}
                                        secondaryText={item.year
                                            ? `${item.release_type} • ${item.year}`
                                            : item.release_type}
                                        ariaLabel={item.title}
                                    >
                                        <svelte:fragment slot="cover">
                                            {#if item.cover_url && !failedCovers.has(item.mbid) && !$failedImageUrls.has(item.cover_url)}
                                                <img
                                                    class="disco-cover"
                                                    src={item.cover_url}
                                                    alt={item.title}
                                                    loading="lazy"
                                                    decoding="async"
                                                    on:error={() => markImageFailed(item.cover_url)}
                                                />
                                            {:else}
                                                <div
                                                    class="disco-cover-placeholder {discoTypeClass(
                                                        item.release_type,
                                                    )}"
                                                >
                                                    {#if item.release_type.toLowerCase() === "album"}
                                                        <Icon name="disc" size={28} />
                                                    {:else if item.release_type.toLowerCase() === "single"}
                                                        <Icon name="music" size={28} />
                                                    {:else if item.release_type.toLowerCase() === "ep"}
                                                        <Icon name="disc" size={28} />
                                                    {:else if item.release_type.toLowerCase() === "live"}
                                                        <Icon name="mic-2" size={28} />
                                                    {:else if item.release_type.toLowerCase() === "compilation"}
                                                        <Icon name="library" size={28} />
                                                    {:else if item.release_type.toLowerCase() === "soundtrack"}
                                                        <Icon name="disc-3" size={28} />
                                                    {:else}
                                                        <Icon name="disc" size={28} />
                                                    {/if}
                                                </div>
                                            {/if}
                                        </svelte:fragment>
                                    </MediaCard>
                                {/each}
                            </div>
                        {:else if discoFetched}
                            <p class="about-empty-sm">{$_('artist.noDiscography')}</p>
                        {/if}
                    </section>
                </div>
            {/if}
        </div>
    {/if}
</div>

<style>
    .artist-detail {
        display: flex;
        flex-direction: column;
        height: 100%;
        overflow-y: auto;
        overflow-x: hidden;
        -webkit-overflow-scrolling: touch;
        overscroll-behavior-y: contain;
        position: relative;
    }

    .loading {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        height: 100%;
        gap: var(--spacing-md);
        color: var(--text-secondary);
    }

    .spinner {
        width: 32px;
        height: 32px;
        border: 3px solid var(--bg-highlight);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: spin 1s linear infinite;
    }

    @keyframes spin {
        to {
            transform: rotate(360deg);
        }
    }

    .artist-header {
        position: relative;
        display: flex;
        gap: var(--spacing-lg);
        padding: calc(56px + var(--spacing-md)) var(--spacing-lg) var(--spacing-lg);
        background: linear-gradient(
            180deg,
            color-mix(in srgb, var(--hero-accent-color, var(--bg-surface)) 74%, var(--bg-surface) 26%) 0%,
            color-mix(in srgb, var(--hero-accent-color, var(--bg-surface)) 36%, var(--bg-base) 64%) 58%,
            var(--bg-base) 100%
        );
        overflow: hidden;
        transition: background 0.4s ease;
        flex-shrink: 0;
    }

    .artist-header > * {
        position: relative;
        z-index: 2;
    }

    .artist-header::before {
        content: "";
        position: absolute;
        inset: 0;
        pointer-events: none;
        background: radial-gradient(
            circle at 22% 35%,
            color-mix(in srgb, var(--hero-accent-color, transparent) 60%, transparent) 0%,
            transparent 72%
        );
        opacity: 0.95;
        transition: opacity 0.4s ease;
    }

    .artist-header::after {
        content: "";
        position: absolute;
        inset: 0;
        pointer-events: none;
        background: linear-gradient(
            180deg,
            rgba(0, 0, 0, 0.28) 0%,
            rgba(0, 0, 0, 0.52) 100%
        );
        opacity: 0;
        transition: opacity 0.4s ease;
        z-index: 1;
    }

    .artist-header.light-hero::after {
        opacity: 1;
    }

    /* ── Sticky Action Toolbar on Scroll (56px) ── */
    .sticky-action-bar {
        position: sticky;
        top: 0;
        z-index: var(--z-sticky, 100);
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: 0 var(--spacing-sm);
        height: 56px;
        margin-bottom: -56px;
        background: transparent;
        border-bottom: 1px solid transparent;
        transition: background-color 0.22s ease,
                    border-color 0.22s ease;
        flex-shrink: 0;
    }

    .sticky-action-bar.visible {
        background: color-mix(in srgb, var(--bg-base) 90%, transparent);
        backdrop-filter: blur(18px);
        -webkit-backdrop-filter: blur(18px);
        border-bottom-color: var(--border-subtle, var(--border-color));
    }

    :global(html.platform-android) .sticky-action-bar.visible {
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
        transition: background-color var(--transition-fast), color var(--transition-fast);
    }

    .sticky-action-bar.visible .top-bar-btn {
        background: transparent;
    }

    .top-bar-btn:hover {
        background: var(--surface-subtle-hover, rgba(255, 255, 255, 0.12));
    }

    .top-bar-btn.liked {
        color: var(--accent-primary);
    }

    .sticky-reveal {
        opacity: 0;
        pointer-events: none;
        transition: opacity 0.2s ease, transform var(--transition-fast);
    }

    .sticky-reveal.revealed {
        opacity: 1;
        pointer-events: auto;
    }

    .sticky-play-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        background: var(--accent-primary);
        color: var(--text-on-accent, #fff);
        display: flex;
        align-items: center;
        justify-content: center;
        border: none;
        cursor: pointer;
        flex-shrink: 0;
        transition: transform var(--transition-fast), opacity 0.2s ease;
    }

    .sticky-play-btn:hover {
        transform: scale(1.06);
        filter: brightness(1.1);
    }

    .top-bar-btn:focus-visible,
    .sticky-play-btn:focus-visible,
    .artist-detail button:focus-visible,
    .wiki-link:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    .sticky-meta {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        min-width: 0;
        overflow: hidden;
        white-space: nowrap;
        text-overflow: ellipsis;
        opacity: 0;
        transition: opacity 0.2s ease;
        padding: 0 var(--spacing-xs);
    }

    .sticky-meta.revealed {
        opacity: 1;
    }

    .sticky-title {
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        overflow: hidden;
        text-overflow: ellipsis;
    }

    /* ── Skeleton Shimmer Loader ── */
    .artist-skeleton {
        display: flex;
        flex-direction: column;
        height: 100%;
        width: 100%;
        overflow: hidden;
    }

    .skeleton-hero {
        background: linear-gradient(180deg, rgba(255, 255, 255, 0.04) 0%, var(--bg-base) 100%);
        pointer-events: none;
    }

    .skeleton-avatar-box {
        width: 200px;
        height: 200px;
        border-radius: var(--radius-full);
        background: var(--surface-subtle);
        position: relative;
        overflow: hidden;
        flex-shrink: 0;
    }

    .skeleton-hero-info {
        display: flex;
        flex-direction: column;
        justify-content: flex-end;
        gap: var(--spacing-md);
        flex: 1;
        min-width: 0;
    }

    .skeleton-badge {
        width: 60px;
        height: 14px;
        border-radius: var(--radius-sm);
    }

    .skeleton-title {
        width: 50%;
        max-width: 350px;
        height: 40px;
        border-radius: var(--radius-sm);
    }

    .skeleton-meta {
        width: 35%;
        max-width: 240px;
        height: 18px;
        border-radius: var(--radius-sm);
    }

    .skeleton-actions {
        display: flex;
        gap: var(--spacing-md);
        margin-top: var(--spacing-sm);
    }

    .skeleton-btn {
        width: 110px;
        height: 40px;
        border-radius: var(--radius-full);
    }

    .skeleton-tabs {
        display: flex;
        gap: var(--spacing-md);
        padding: var(--spacing-md);
        border-bottom: 1px solid var(--border-color);
    }

    .skeleton-tab {
        width: 80px;
        height: 24px;
        border-radius: var(--radius-sm);
    }

    .skeleton-cards-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
        gap: var(--spacing-lg);
        padding: var(--spacing-lg);
        overflow-y: auto;
        flex: 1;
    }

    .shimmer-box {
        position: relative;
        overflow: hidden;
        background: var(--surface-subtle);
    }

    .shimmer-box::after,
    .skeleton-avatar-box .shimmer-wave {
        content: "";
        position: absolute;
        inset: 0;
        transform: translateX(-100%);
        background: linear-gradient(
            90deg,
            transparent 0%,
            rgba(255, 255, 255, 0.04) 30%,
            rgba(255, 255, 255, 0.12) 50%,
            rgba(255, 255, 255, 0.04) 70%,
            transparent 100%
        );
        animation: skeleton-shimmer 1.8s var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1)) infinite;
    }

    @keyframes skeleton-shimmer {
        0% { transform: translateX(-100%); }
        100% { transform: translateX(100%); }
    }

    .artist-header {
        position: relative;
    }

    .back-btn {
        position: absolute;
        top: var(--spacing-md);
        left: var(--spacing-md);
        width: 32px;
        height: 32px;
        border-radius: var(--radius-full);
        background-color: rgba(0, 0, 0, 0.5);
        color: var(--text-primary);
        display: flex;
        align-items: center;
        justify-content: center;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
    }

    .back-btn:hover {
        background-color: rgba(0, 0, 0, 0.7);
        transform: scale(1.1);
    }

    .artist-avatar {
        width: 200px;
        height: 200px;
        border-radius: var(--radius-full);
        background: linear-gradient(
            135deg,
            var(--accent-primary) 0%,
            var(--bg-surface) 100%
        );
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
        box-shadow: var(--shadow-lg);
    }

    .artist-initial {
        font-size: 4rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
    }

    .artist-picture {
        width: 100%;
        height: 100%;
        object-fit: cover;
        border-radius: var(--radius-full);
    }

    .artist-info {
        display: flex;
        flex-direction: column;
        justify-content: flex-end;
        align-items: flex-start;
        min-width: 0;
        flex: 1;
    }

    .artist-type {
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        text-transform: uppercase;
        color: var(--text-primary);
    }

    .artist-name {
        font-size: 3rem;
        font-weight: var(--font-weight-bold);
        line-height: 1.1;
        margin: var(--spacing-sm) 0;
        color: var(--text-primary);
    }

    .artist-meta {
        display: flex;
        flex-direction: row;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--spacing-sm);
        font-size: var(--font-size-base);
        color: var(--text-secondary);
        margin-bottom: var(--spacing-lg);
    }

    .separator {
        color: var(--text-subdued);
    }

    .artist-actions {
        display: flex;
        gap: var(--spacing-md);
    }

    .play-all-btn {
        font-size: var(--font-size-md);
        padding: var(--spacing-sm) var(--spacing-xl);
    }

    .tabs {
        display: flex;
        gap: var(--spacing-md);
        padding: 0 var(--spacing-md);
        border-bottom: 1px solid var(--border-color);
        background: var(--bg-base);
        position: sticky;
        top: 56px;
        z-index: calc(var(--z-sticky, 100) - 1);
        flex-shrink: 0;
    }

    .tab {
        padding: var(--spacing-md);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-semibold);
        color: var(--text-secondary);
        border-bottom: 2px solid transparent;
        margin-bottom: -1px;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
    }

    .tab:hover {
        color: var(--text-primary);
    }

    .tab.active {
        color: var(--text-primary);
        border-bottom-color: var(--accent-primary);
    }

    .artist-content {
        flex: 1 0 auto;
    }

    .btn-secondary {
        background-color: transparent;
        border: 1px solid var(--border-color);
        color: var(--text-primary);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
        padding: var(--spacing-sm) var(--spacing-xl);
        border-radius: var(--radius-full);
        font-size: var(--font-size-md);
    }

    .btn-secondary:hover:not(:disabled) {
        border-color: var(--text-primary);
        transform: scale(1.05);
    }

    .btn-secondary:disabled {
        opacity: 0.7;
        cursor: not-allowed;
    }

    .btn-icon-more {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 40px;
        height: 40px;
        border-radius: var(--radius-full);
        background: transparent;
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), transform var(--transition-fast);
    }

    .btn-icon-more:hover {
        color: var(--text-primary);
        border-color: var(--text-primary);
        background: var(--bg-highlight);
    }

    .artist-tab-pane {
        width: 100%;
        min-height: 0;
    }

    .about-facts-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
        gap: var(--spacing-sm);
    }

    .about-fact-card {
        display: flex;
        flex-direction: column;
        gap: 4px;
        padding: var(--spacing-sm) var(--spacing-md);
        border-radius: var(--radius-md);
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
    }

    .fact-label {
        font-size: 0.7rem;
        font-weight: var(--font-weight-semibold);
        text-transform: uppercase;
        letter-spacing: 0.08em;
        color: var(--text-subdued);
    }

    .fact-value {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .spinner-sm {
        width: 16px;
        height: 16px;
        border: 2px solid var(--bg-highlight);
        border-top-color: var(--text-primary);
        border-radius: 50%;
        animation: spin 1s linear infinite;
    }

    /* ── About / MusicBrainz panel ── */
    .about-panel {
        padding: var(--spacing-lg);
        display: flex;
        flex-direction: column;
        gap: var(--spacing-lg);
    }

    .about-loading {
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
        color: var(--text-secondary);
        padding: var(--spacing-xl) 0;
    }

    .about-error {
        color: var(--accent-error);
        font-size: var(--font-size-base);
    }

    .about-section {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
    }

    .about-heading {
        font-size: 0.7rem;
        font-weight: var(--font-weight-bold);
        text-transform: uppercase;
        letter-spacing: 2px;
        color: var(--text-subdued);
        margin: 0;
    }

    .genre-pills {
        display: flex;
        flex-wrap: wrap;
        gap: var(--spacing-sm);
    }

    .genre-pill {
        background: rgb(var(--accent-primary-rgb, 30 215 96) / 0.12);
        border: 1px solid rgb(var(--accent-primary-rgb, 30 215 96) / 0.3);
        color: var(--accent-primary);
        padding: var(--spacing-xs) var(--spacing-md);
        border-radius: var(--radius-full);
        font-size: 0.8rem;
        font-weight: var(--font-weight-semibold);
    }

    .about-bio {
        font-size: 0.9rem;
        line-height: 1.7;
        color: var(--text-secondary);
        margin: 0;
    }

    .wiki-link {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
        font-size: 0.8rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-secondary);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-full);
        padding: var(--spacing-xs) var(--spacing-md);
        width: fit-content;
        text-decoration: none;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
    }

    .wiki-link:hover {
        color: var(--text-primary);
        border-color: var(--text-primary);
    }

    .about-disambiguation {
        font-size: 0.8rem;
        color: var(--text-subdued);
        font-style: italic;
        margin: 0;
    }

    .mb-attribution {
        font-size: 0.65rem;
        color: var(--text-subdued);
        text-transform: uppercase;
        letter-spacing: 1px;
        opacity: 0.5;
        margin: 0;
    }

    .about-empty {
        color: var(--text-secondary);
        font-size: var(--font-size-base);
        padding: var(--spacing-xl) 0;
    }

    .about-empty-sm {
        font-size: 0.8rem;
        color: var(--text-subdued);
        margin: 0;
    }

    /* ── Similar artists ── */
    .similar-list {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
        gap: var(--spacing-sm);
    }

    .artist-initial-sm {
        position: absolute;
        inset: 0;
        display: flex;
        align-items: center;
        justify-content: center;
        font-size: 2rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        background: var(--bg-highlight);
    }

    .in-library-dot {
        color: var(--accent-primary);
        font-size: 1.2rem;
        line-height: 1;
        flex-shrink: 0;
    }

    /* ── Discography ── */
    .disco-section-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        margin-bottom: var(--spacing-sm);
    }

    .disco-section-header .about-heading {
        margin-bottom: 0;
    }

    .disco-toggle-btn {
        background: var(--bg-highlight);
        color: var(--text-secondary);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-full);
        padding: var(--spacing-xs) var(--spacing-md);
        font-size: 0.72rem;
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
        white-space: nowrap;
    }

    .disco-toggle-btn:hover {
        background: var(--accent-subtle);
        color: var(--accent-primary);
        border-color: var(--accent-primary);
    }

    .disco-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
        gap: var(--spacing-sm);
    }

    .disco-cover-wrap {
        width: 100%;
        aspect-ratio: 1;
        overflow: hidden;
        background: var(--bg-surface);
    }

    .disco-cover {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .disco-cover-placeholder {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        background: var(--bg-surface);
    }

    .disco-cover-placeholder.rt-album {
        color: #3b82f6;
        background: rgba(59, 130, 246, 0.08);
    }
    .disco-cover-placeholder.rt-single {
        color: #22c55e;
        background: rgba(34, 197, 94, 0.08);
    }
    .disco-cover-placeholder.rt-ep {
        color: #a855f7;
        background: rgba(168, 85, 247, 0.08);
    }
    .disco-cover-placeholder.rt-live {
        color: #ef4444;
        background: rgba(239, 68, 68, 0.08);
    }
    .disco-cover-placeholder.rt-compilation {
        color: #f59e0b;
        background: rgba(245, 158, 11, 0.08);
    }
    .disco-cover-placeholder.rt-soundtrack {
        color: #ec4899;
        background: rgba(236, 72, 153, 0.08);
    }
    .disco-cover-placeholder.rt-remix {
        color: #06b6d4;
        background: rgba(6, 182, 212, 0.08);
    }
    .disco-cover-placeholder.rt-other {
        color: #6b7280;
        background: rgba(107, 114, 128, 0.08);
    }

    /* ── Mobile ── */
    :global(html.layout-mobile) .artist-header {
        flex-direction: column;
        align-items: stretch;
        text-align: left;
        padding: calc(56px + var(--spacing-xs)) var(--spacing-md) var(--spacing-sm);
        gap: var(--spacing-md);
    }

    .artist-header {
        -webkit-touch-callout: none;
    }

    :global(html.layout-mobile) .skeleton-cards-grid,
    :global(html.layout-mobile) .similar-list,
    :global(html.layout-mobile) .disco-grid {
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: var(--spacing-sm);
    }

    :global(html.layout-wide-mobile) .similar-list,
    :global(html.layout-wide-mobile) .disco-grid {
        grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    }

    :global(html.layout-mobile) .skeleton-cards-grid {
        padding: var(--spacing-md);
    }

    :global(html.layout-mobile) .artist-avatar {
        width: 112px;
        height: 112px;
        align-self: center;
    }

    :global(html.layout-mobile) .artist-initial {
        font-size: 2.25rem;
    }

    :global(html.layout-mobile) .artist-info {
        align-items: flex-start;
        width: 100%;
    }

    :global(html.layout-mobile) .artist-type {
        display: none;
    }

    :global(html.layout-mobile) .artist-name {
        font-size: 1.375rem;
        line-height: 1.2;
        word-break: break-word;
    }

    :global(html.layout-mobile) .artist-meta {
        flex-wrap: wrap;
        justify-content: flex-start;
        margin-bottom: var(--spacing-sm);
    }

    :global(html.layout-mobile) .artist-actions {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-sm);
        width: 100%;
    }

    .mobile-action-left {
        display: flex;
        align-items: center;
        gap: 4px;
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
    }

    .mobile-icon-action:disabled {
        opacity: 0.4;
        cursor: not-allowed;
    }

    .mobile-icon-action:active:not(:disabled) {
        background: var(--surface-subtle-hover);
        color: var(--text-primary);
    }

    .mobile-icon-action.liked {
        color: var(--accent-primary);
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
        color: var(--text-on-accent, #000000);
        border: none;
        cursor: pointer;
        box-shadow: var(--shadow-md);
        flex-shrink: 0;
    }

    .mobile-fab-play:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    .mobile-fab-play:active:not(:disabled) {
        transform: scale(0.95);
    }

    :global(html.layout-mobile) .tabs {
        overflow-x: auto;
        -webkit-overflow-scrolling: touch;
        justify-content: flex-start;
        gap: 4px;
        padding: 0 var(--spacing-md);
        border-bottom: 1px solid var(--border-subtle);
        scrollbar-width: none;
    }

    :global(html.layout-mobile) .tabs::-webkit-scrollbar {
        display: none;
    }

    :global(html.layout-mobile) .artist-content {
        padding-bottom: var(--spacing-lg);
    }

    :global(html.layout-mobile) .about-panel {
        padding: var(--spacing-md);
    }

    :global(html.layout-mobile) .tab {
        position: relative;
        min-height: 44px;
        height: 44px;
        padding: 0 12px;
        white-space: nowrap;
        flex-shrink: 0;
    }

    :global(html.layout-mobile) .sticky-play-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }

    :global(html.layout-mobile) .disco-toggle-btn,
    :global(html.layout-mobile) .wiki-link {
        min-height: 44px;
        display: inline-flex;
        align-items: center;
    }
</style>
