<script lang="ts">
    import { _ } from "svelte-i18n";
    import type { Album } from "$lib/api/tauri";
    import { goToAlbumDetail, goToArtistDetail, goToSettings, activeHeroKey } from "$lib/stores/view";
    import { isMobile } from "$lib/stores/mobile";
    import ArtistLinks from "./ArtistLinks.svelte";
    import {
        getAlbumCoverFromTracks,
        loadMoreAlbums,
        loadAllAlbums,
        resolveAlbumArtist,
        tracks as libraryTracks,
    } from "$lib/stores/library";

    function getAlbumArtist(album: Album, fallback: string, _trackCount: number): string {
        return resolveAlbumArtist(album, undefined, fallback);
    }

    // Derive release year per album from its library tracks' metadata
    $: albumYearMap = (() => {
        const map = new Map<number, string>();
        for (const t of $libraryTracks) {
            if (t.album_id != null && !map.has(t.album_id)) {
                const y = getTrackYear(t);
                if (y) map.set(t.album_id, y);
            }
        }
        return map;
    })();
    import { contextMenu } from "$lib/stores/ui";
    import { getTracksByAlbum } from "$lib/api/tauri";
    import {
        playTracks,
        currentAlbumId,
        isPlaying,
        togglePlay,
    } from "$lib/stores/player";
    import VirtualizedGrid from "./Virtualizedgrid.svelte";
    import MediaCard from "./MediaCard.svelte";
    import { onDestroy } from "svelte";
    import { saveScroll, getScroll } from "$lib/stores/scrollMemory";
    import { pinnedItems, isPinned } from "$lib/stores/pinned";
    import {
        getAlbumGridSort,
        setAlbumGridSort,
        type AlbumSortMode,
    } from "$lib/stores/gridSort";
    import { sortAlbums } from "$lib/utils/sort";
    import { buildAlbumContextMenu } from "$lib/menus/contextMenus";
    import Icon from "$lib/components/Icon.svelte";
    import { failedImageUrls, markImageFailed } from "$lib/utils/imageRetry";
    import { coverFallbackUrls, requestCoverFallback } from "$lib/plugins/cover-fallback";
    import { thumbnailUrlMap, resolveGridThumbnailSrc } from "$lib/stores/thumbnails";
    import { getTrackYear } from "$lib/utils/metadata";

    let currentScrollTop = getScroll("albums");

    onDestroy(() => {
        saveScroll("albums", currentScrollTop);
    });

    export let albums: Album[] = [];
    export let externalScroll: boolean = false;
    export let disableLoadMore: boolean = false;
    export let disablePinSorting: boolean = false;
    export let sortKey: string = "library";
    export let persistSort: boolean = true;
    export let hideRecentModified: boolean = false;
    export let getCoverUrl: ((album: Album) => string | null) | undefined = undefined;
    export let onAlbumClick: ((album: Album, e: MouseEvent) => void) | undefined = undefined;
    export let onAlbumPlay: ((album: Album) => void) | undefined = undefined;
    export let onAlbumContextMenu: ((album: Album, e: MouseEvent) => void) | undefined = undefined;
    export let onArtistClick: ((artistName: string) => void) | undefined = undefined;

    // Playback state
    $: playingAlbumId = $currentAlbumId;
    $: playing = $isPlaying;
    $: pausedAlbumId = !playing ? playingAlbumId : null;

    // Sort state (scoped per view, optionally persisted)
    let lastSortKey = sortKey;
    let albumSortMode: AlbumSortMode = persistSort ? getAlbumGridSort(sortKey) : "default";
    if (hideRecentModified && albumSortMode === "recent-modified") {
        albumSortMode = "default";
    }

    $: if (sortKey !== lastSortKey) {
        lastSortKey = sortKey;
        const next = persistSort ? getAlbumGridSort(sortKey) : "default";
        albumSortMode = hideRecentModified && next === "recent-modified" ? "default" : next;
    }

    // Load all paginated albums when sorting the main library grid
    $: if (albumSortMode !== "default" && !disableLoadMore) {
        void loadAllAlbums();
    }

    function updateAlbumSortMode(mode: AlbumSortMode) {
        albumSortMode = mode;
        if (persistSort) setAlbumGridSort(mode, sortKey);
    }

    function albumSortLabel(mode: AlbumSortMode): string {
        switch (mode) {
            case "name-asc": return $_("trackList.sortTitleAZ", { default: "Name (A-Z)" });
            case "name-desc": return $_("trackList.sortTitleZA", { default: "Name (Z-A)" });
            case "artist-asc": return $_("trackList.artistAZ", { default: "Artist (A-Z)" });
            case "artist-desc": return $_("trackList.artistZA", { default: "Artist (Z-A)" });
            case "recent-modified": return $_("sort.recentlyModified", { default: "Recently Modified" });
            default: return $_("trackList.sort", { default: "Sort" });
        }
    }

    function openAlbumSortMenu(e: MouseEvent) {
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        contextMenu.set({
            visible: true,
            x: Math.max(8, rect.right - 170),
            y: rect.bottom + 6,
            items: [
                { label: $_("trackList.defaultOrder", { default: "Default" }), icon: albumSortMode === "default" ? "check" : "list-music", action: () => updateAlbumSortMode("default") },
                { label: $_("trackList.sortTitleAZ", { default: "Name (A-Z)" }), icon: albumSortMode === "name-asc" ? "check" : "arrow-up", action: () => updateAlbumSortMode("name-asc") },
                { label: $_("trackList.sortTitleZA", { default: "Name (Z-A)" }), icon: albumSortMode === "name-desc" ? "check" : "arrow-down", action: () => updateAlbumSortMode("name-desc") },
                { label: $_("trackList.artistAZ", { default: "Artist (A-Z)" }), icon: albumSortMode === "artist-asc" ? "check" : "user", action: () => updateAlbumSortMode("artist-asc") },
                { label: $_("trackList.artistZA", { default: "Artist (Z-A)" }), icon: albumSortMode === "artist-desc" ? "check" : "user", action: () => updateAlbumSortMode("artist-desc") },
                ...(!hideRecentModified
                    ? [{ label: $_("sort.recentlyModified", { default: "Recently Modified" }), icon: albumSortMode === "recent-modified" ? "check" : "clock", action: () => updateAlbumSortMode("recent-modified") }]
                    : []),
            ],
        });
    }

    // Sorting/Pinning logic
    $: sortedAlbums = (() => {
        const list = sortAlbums(albums, albumSortMode);
        if (disablePinSorting) return list;
        return list.sort((a, b) => {
            const aPinned = isPinned("album", a.id, $pinnedItems);
            const bPinned = isPinned("album", b.id, $pinnedItems);
            if (aPinned && !bPinned) return -1;
            if (!aPinned && bPinned) return 1;
            return 0;
        });
    })();

    function handleImageError(album: Album, failedUrl: string) {
        markImageFailed(failedUrl);
        void requestCoverFallback(failedUrl, {
            type: "album",
            album: album.name,
            artist: album.artist,
        });
    }

    // Playback
    async function playAlbum(album: Album) {
        if (onAlbumPlay) {
            onAlbumPlay(album);
            return;
        }
        if (pausedAlbumId === album.id) {
            togglePlay();
            return;
        }
        if (playingAlbumId === album.id && playing) return;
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
            console.error("Failed to load tracks for album:", err);
        }
    }

    // Navigation
    function handleAlbumClick(album: Album, e: MouseEvent) {
        if ((e.target as HTMLElement).closest("[data-mediacard-play]")) return;
        if (onAlbumClick) {
            onAlbumClick(album, e);
            return;
        }
        goToAlbumDetail(album.id);
    }

    function handleAlbumContextMenu(album: Album, e: MouseEvent) {
        if (onAlbumContextMenu) {
            onAlbumContextMenu(album, e);
            return;
        }
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildAlbumContextMenu({
                album,
                showPlay: true,
                showDelete: true,
                onPlay: playAlbum,
                t: $_,
            }),
        });
    }

    async function handleLoadMore(): Promise<boolean> {
        if (disableLoadMore) return false;
        return await loadMoreAlbums();
    }

    $: emptyState = {
        icon: "disc-3",
        title: $_("album.noAlbumsFound"),
        description: $_("album.emptyHint"),
        actionLabel: $_("settings.addFolder", { default: "Add Music Folder" }),
        onAction: () => goToSettings(),
    };
</script>

{#if !externalScroll && albums.length > 0}
    <div class="mobile-grid-toolbar">
        <span class="mobile-grid-count">{albums.length} {$_("sidebar.albums")}</span>
        <button
            type="button"
            class="mobile-grid-sort-btn"
            class:active={albumSortMode !== "default"}
            on:click|stopPropagation={openAlbumSortMenu}
        >
            <Icon name="arrow-up-down" size={16} />
            <span>{albumSortLabel(albumSortMode)}</span>
        </button>
    </div>
{/if}

<VirtualizedGrid
    items={sortedAlbums}
    {externalScroll}
    bind:currentScrollTop
    initialScrollTop={currentScrollTop}
    onItemClick={handleAlbumClick}
    onItemContextMenu={handleAlbumContextMenu}
    onLoadMore={handleLoadMore}
    emptyStateConfig={emptyState}
    let:item={album}
>
    {@const rawCover = getCoverUrl ? getCoverUrl(album) : getAlbumCoverFromTracks(album.id)}
    {@const resolvedCover = rawCover ? ($coverFallbackUrls[rawCover] || rawCover) : null}
    {@const cover = !getCoverUrl && album.art_path ? resolveGridThumbnailSrc(album.art_path, resolvedCover, $thumbnailUrlMap) : resolvedCover}
    {@const isNowPlaying = playingAlbumId === album.id && playing}
    {@const isPaused = pausedAlbumId === album.id}

    <MediaCard
        {isNowPlaying}
        {isPaused}
        isPinned={!disablePinSorting && isPinned("album", album.id, $pinnedItems)}
        coverTransitionName={$activeHeroKey === `album:${album.id}` ? "active-hero-art" : ""}
        playTooltip={$_("common.playAlbum")}
        resumeTooltip={$_("common.resumeAlbum")}
        pauseTooltip={$_("common.pause")}
        ariaLabel={album.name}
        primaryText={album.name}
        on:play={() => playAlbum(album)}
        on:pause={togglePlay}
    >
        <svelte:fragment slot="secondary" let:isActive>
            {@const resolvedArtist = getAlbumArtist(album, $_("common.unknownArtist"), $libraryTracks.length)}
            {@const albumYear = albumYearMap.get(album.id)}
            {#if $isMobile}
                <span class="text-inner">{albumYear ? `${resolvedArtist} • ${albumYear}` : resolvedArtist}</span>
            {:else}
                <span class="album-card-secondary">
                    <ArtistLinks
                        artist={resolvedArtist}
                        artists={album.artists}
                        chipClass="text-inner secondary-link"
                        marquee
                        marqueeTrigger="external"
                        marqueeActive={isActive}
                        resetKey={album.id}
                        on:select={(e) => {
                            if (onArtistClick) onArtistClick(e.detail);
                            else goToArtistDetail(e.detail);
                        }}
                    />
                    {#if albumYear}
                        <span class="album-year-sep" aria-hidden="true">•</span>
                        <span class="album-year">{albumYear}</span>
                    {/if}
                </span>
            {/if}
        </svelte:fragment>
        <svelte:fragment slot="cover">
            {#if cover && !$failedImageUrls.has(cover)}
                <img
                    src={cover}
                    alt={album.name}
                    loading="lazy"
                    decoding="async"
                    on:error={() => handleImageError(album, cover)}
                />
            {:else}
                <div class="placeholder">
                    <Icon name="disc" size={48} />
                </div>
            {/if}
        </svelte:fragment>
    </MediaCard>
</VirtualizedGrid>

<style>
    .placeholder {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        background: linear-gradient(
            135deg,
            var(--bg-surface) 0%,
            var(--bg-highlight) 100%
        );
    }

    .mobile-grid-toolbar {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: var(--spacing-sm) var(--spacing-md);
        margin-bottom: var(--spacing-xs);
        border-bottom: 1px solid var(--border-subtle, rgba(255, 255, 255, 0.06));
        min-height: 44px;
        flex-shrink: 0;
    }

    .mobile-grid-count {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
        font-weight: var(--font-weight-medium);
    }

    .mobile-grid-sort-btn {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        min-height: 32px;
        padding: 0 12px;
        border-radius: var(--radius-md);
        background: var(--bg-surface);
        color: var(--text-primary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        border: 1px solid transparent;
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast);
    }

    .mobile-grid-sort-btn:hover {
        background: var(--bg-highlight);
        border-color: rgba(255, 255, 255, 0.08);
    }

    :global(html.layout-mobile) .mobile-grid-sort-btn {
        min-height: 44px;
        border-radius: var(--radius-full);
    }

    .mobile-grid-sort-btn.active {
        color: var(--accent-primary);
        background: var(--accent-subtle);
    }
    .album-card-secondary {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        min-width: 0;
        max-width: 100%;
    }

    .album-year-sep,
    .album-year {
        flex-shrink: 0;
        color: var(--text-subdued);
        font-size: inherit;
    }
</style>
