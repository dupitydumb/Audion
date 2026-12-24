<script context="module" lang="ts">
    import { _ } from "svelte-i18n";
    export type SectionKey = "tracks" | "albums" | "artists" | "playlists";
</script>

<script lang="ts">
    import { onMount, onDestroy } from "svelte";
    import {
        searchResults,
        searchLoading,
        searchQuery,
        SEARCH_LIMIT,
        suspendSearchForDetail,
        addItemToHistory,
        startSearchLiveSync,
        stopSearchLiveSync,
    } from "$lib/stores/search";
    import {
        currentView,
        goToAlbumDetail,
        goToArtistDetail,
        goToPlaylistDetail,
        activeHeroKey,
    } from "$lib/stores/view";
    import { playTracks, addToQueue } from "$lib/stores/player";
    import ArtistLinks from "$lib/components/ArtistLinks.svelte";
    import MetadataModal from "$lib/components/MetadataModal.svelte";
    let metadataModalTrack: Track | null = null;
    import {
        formatDuration,
        getPlaylistTracks,
        getTracksByAlbum,
        getTracksByArtist,
        deletePlaylist,
        type Album,
        type Artist,
        type Playlist,
        type Track,
    } from "$lib/api/tauri";
    import {
        albums,
        loadPlaylists,
        getAlbumCoverFromTracks,
        resolveTrackCover,
    } from "$lib/stores/library";
    import { customArtworks } from "$lib/stores/customArtwork";
    import { contextMenu } from "$lib/stores/ui";
    import { confirm } from "$lib/stores/dialogs";
    import { isMobile } from "$lib/stores/mobile";
    import { longpress } from "$lib/actions/longpress";
    import { playlistCovers } from "$lib/stores/playlistCovers";
    import { buildTrackContextMenu, buildAlbumContextMenu, buildArtistContextMenu, buildPlaylistContextMenu, isTrackUnavailable } from "$lib/menus/contextMenus";
    import {
        artistPictureCache,
        getCachedArtistPicture,
        resolveArtistPicture,
    } from "$lib/plugins/artist-picture";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";

    import EmptyState from "./EmptyState.svelte";
    import Icon from "$lib/components/Icon.svelte";

    // live re-search on watcher events while this component (the
    // search results view) is actually mounted/visible - see search.ts
    onMount(() => {
        void startSearchLiveSync();
    });
    onDestroy(() => {
        stopSearchLiveSync();
    });

    // Props from MainView
    export let sectionOrder: SectionKey[];
    export let activeFilter: "all" | SectionKey = "all";

    // per-section visible counts (reset when search results or filter change)
    let visibleTracks = 6;
    let visibleAlbums = 8;
    let visibleArtists = 8;
    let visiblePlaylists = 8;
    let lastResetSignature = "";
    let resultsRootEl: HTMLDivElement;

    $: resetSignature = `${$searchResults.query}|${activeFilter}`;
    $: if (resetSignature !== lastResetSignature) {
        lastResetSignature = resetSignature;
        resetVisible();
    }

    function resetVisible() {
        const isAll = activeFilter === "all";
        visibleTracks = isAll ? 6 : 25;
        visibleAlbums = isAll ? 8 : 16;
        visibleArtists = isAll ? 8 : 16;
        visiblePlaylists = isAll ? 8 : 16;
    }

    // Helper functions for playlist covers
    function initialsFromName(name: string) {
        if (!name) return "PL";
        const parts = name.trim().split(/\s+/);
        const picked = parts.slice(0, 2).map((p) => p[0]?.toUpperCase() ?? "");
        return picked.join("") || name.slice(0, 2).toUpperCase();
    }

    function hashToColor(str: string) {
        let h = 0;
        for (let i = 0; i < str.length; i++)
            h = (h << 5) - h + str.charCodeAt(i);
        const hue = Math.abs(h) % 360;
        return `hsl(${hue} 30% 30%)`;
    }

    function generateSvgCover(name: string, size = 512) {
        const initials = initialsFromName(name);
        const bg = hashToColor(name || "playlist");
        const svg =
            `<svg xmlns='http://www.w3.org/2000/svg' width='${size}' height='${size}' viewBox='0 0 ${size} ${size}'>` +
            `<rect width='100%' height='100%' fill='${bg}'/>` +
            `<text x='50%' y='50%' dominant-baseline='middle' text-anchor='middle' font-family='Inter, system-ui, sans-serif' font-size='${Math.floor(size / 3)}' fill='white' font-weight='700'>${initials}</text>` +
            `</svg>`;
        return `data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(svg)))}`;
    }

    function getPlaylistCover(playlist: {
        id: number;
        name: string;
        cover_url?: string | null;
    }): string {
        const custom = $playlistCovers && $playlistCovers[playlist.id];
        if (custom) return custom;
        if (playlist.cover_url) return playlist.cover_url;
        return generateSvgCover(playlist.name || "Playlist");
    }

    // Create album map for track art lookup
    $: albumMap = new Map($albums.map((a) => [a.id, a]));

    // Get track art via the shared resolver
    // reassigned so the template re-renders when
    // custom artwork or the album list changes
    $: getTrackArt = (track: {
        id: number;
        track_cover_path?: string | null;
        track_cover?: string | null;
        cover_url?: string | null;
        album_id?: number | null;
    }): string | null => {
        void $customArtworks;
        return resolveTrackCover(
            track,
            track.album_id ? albumMap.get(track.album_id) : null,
        );
    };

    // get album cover (reassigned so custom artwork changes re-render)
    $: getAlbumCover = (album: {
        id: number;
        art_path?: string | null;
        art_data?: string | null;
    }): string | null => {
        void $customArtworks;
        if (
            album.art_path &&
            (album.art_path.startsWith("http://") ||
                album.art_path.startsWith("https://"))
        ) {
            return album.art_path;
        }
        return getAlbumCoverFromTracks(album.id);
    };

    // Compute the strongest match for the Top Result card when showing "All"
    type TopResult =
        | { kind: "artist"; item: Artist }
        | { kind: "album"; item: Album }
        | { kind: "playlist"; item: Playlist }
        | { kind: "track"; item: Track; trackIndex: number };

    function scoreMatch(label: string | null | undefined, q: string, bonus: number): number {
        const text = (label || "").trim().toLowerCase();
        if (!text || !q) return 0;
        if (text === q) return 100 + bonus;
        if (text.startsWith(q)) return 60 + bonus;
        if (text.includes(q)) return 30 + bonus;
        return 0;
    }

    $: topResult = ((): TopResult | null => {
        if (activeFilter !== "all" || !$searchResults.hasResults) return null;
        const q = $searchQuery.trim().toLowerCase();
        let bestScore = -1;
        let bestResult: TopResult | null = null;

        const consider = (score: number, result: TopResult) => {
            if (score > bestScore) {
                bestScore = score;
                bestResult = result;
            }
        };

        if ($searchResults.artists.length > 0) {
            const first = $searchResults.artists[0];
            consider(scoreMatch(first.name, q, 3) || 5, { kind: "artist", item: first });
        }
        if ($searchResults.albums.length > 0) {
            const first = $searchResults.albums[0];
            consider(scoreMatch(first.name, q, 2) || 4, { kind: "album", item: first });
        }
        if ($searchResults.playlists?.length > 0) {
            const first = $searchResults.playlists[0];
            consider(scoreMatch(first.name, q, 1) || 3, { kind: "playlist", item: first });
        }
        if ($searchResults.tracks.length > 0) {
            const first = $searchResults.tracks[0];
            consider(scoreMatch(first.title, q, 0) || 6, {
                kind: "track",
                item: first,
                trackIndex: 0,
            });
        }

        return bestResult;
    })();

    $: visibleSections =
        activeFilter === "all"
            ? sectionOrder
            : sectionOrder.filter((key) => key === activeFilter);

    $: showTopResultWithTracks =
        activeFilter === "all" && topResult !== null && $searchResults.tracks.length > 0;

    function formatCount(count: number): string {
        return count >= SEARCH_LIMIT ? `${count}+` : String(count);
    }

    function handleTrackClick(index: number) {
        const track = $searchResults.tracks[index];
        if (track) {
            addItemToHistory({ type: "track", id: track.id });
        }
        playTracks($searchResults.tracks, index);
    }

    function handleAlbumClick(albumId: number) {
        const album = $searchResults.albums.find((a) => a.id === albumId);
        if (album) {
            addItemToHistory({ type: "album", id: album.id });
        }
        suspendSearchForDetail($currentView);
        goToAlbumDetail(albumId);
    }

    function handleArtistClick(artistName: string) {
        if (artistName) {
            addItemToHistory({ type: "artist", name: artistName });
        }
        suspendSearchForDetail($currentView);
        goToArtistDetail(artistName);
    }

    function handlePlaylistClick(playlistId: number, name: string) {
        addItemToHistory({ type: "playlist", id: playlistId });
        suspendSearchForDetail($currentView);
        goToPlaylistDetail(playlistId, name);
    }

    function handleCardKeydown(e: KeyboardEvent, action: () => void) {
        if (e.target !== e.currentTarget) return;
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            action();
        }
    }

    function handleResultsKeydown(e: KeyboardEvent) {
        if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
        const target = e.target as HTMLElement | null;
        if (target?.tagName === "INPUT" || target?.tagName === "TEXTAREA") return;
        if (!resultsRootEl) return;

        const items = Array.from(
            resultsRootEl.querySelectorAll<HTMLElement>("[data-search-item]"),
        );
        if (items.length === 0) return;

        const currentIndex = target
            ? items.findIndex((el) => el === target || el.contains(target))
            : -1;
        e.preventDefault();

        const nextIndex =
            e.key === "ArrowDown"
                ? currentIndex < 0
                    ? 0
                    : Math.min(items.length - 1, currentIndex + 1)
                : currentIndex <= 0
                  ? 0
                  : currentIndex - 1;
        items[nextIndex]?.focus();
    }

    let requestedArtistPics = new Set<string>();

    function ensureArtistPictures(artistList: Artist[]) {
        for (const artist of artistList) {
            if (
                !requestedArtistPics.has(artist.name) &&
                !getCachedArtistPicture(artist.name)
            ) {
                requestedArtistPics.add(artist.name);
                void resolveArtistPicture(artist.name);
            }
        }
    }

    $: if ($searchResults.artists.length > 0) {
        ensureArtistPictures($searchResults.artists.slice(0, visibleArtists));
    }

    function handleArtistImageError(e: Event) {
        const img = e.target as HTMLImageElement;
        markImageFailed(img.currentSrc || img.src);
    }

    function getArtistInitial(name: string): string {
        return name.charAt(0).toUpperCase();
    }

    function handleTrackContextMenu(
        e: MouseEvent,
        track: Track,
        index: number,
        anchorRect?: DOMRect,
    ) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: anchorRect ? anchorRect.left : e.clientX,
            y: anchorRect ? anchorRect.bottom : e.clientY,
            items: buildTrackContextMenu({
                track,
                trackIndex: index,
                sortedTracks: $searchResults.tracks,
                isUnavailable: isTrackUnavailable(track),
                variant: "full",
                surface: "search",
                onMetadataOpen: (tr) => {
                    metadataModalTrack = tr;
                },
                t: $_,
            }),
        });
    }

    function openTrackMore(e: MouseEvent, track: Track, index: number) {
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        handleTrackContextMenu(e, track, index, rect);
    }

    async function handlePlayAlbum(album: Album) {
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

    async function handlePlayArtist(artist: Artist) {
        try {
            const tracks = await getTracksByArtist(artist.name);
            if (tracks.length > 0) {
                playTracks(tracks, 0, {
                    type: "artist",
                    artistName: artist.name,
                    displayName: artist.name,
                });
            }
        } catch (err) {
            console.error("Failed to play artist:", err);
        }
    }

    async function handlePlayPlaylist(playlist: Playlist) {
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

    async function handleAddPlaylistToQueue(playlist: Playlist) {
        try {
            const tracks = await getPlaylistTracks(playlist.id);
            if (tracks.length > 0) addToQueue(tracks);
        } catch (err) {
            console.error("Failed to add playlist to queue:", err);
        }
    }

    async function handleDeletePlaylist(playlist: Playlist) {
        if (
            !(await confirm(
                $_("playlists.deleteConfirm", { values: { name: playlist.name } }),
                {
                    title: $_("playlists.deletePlaylist"),
                    confirmLabel: $_("playlists.delete"),
                    danger: true,
                },
            ))
        ) {
            return;
        }
        try {
            await deletePlaylist(playlist.id);
            await loadPlaylists();
        } catch (err) {
            console.error("Failed to delete playlist:", err);
        }
    }

    function handlePlaylistContextMenu(
        e: MouseEvent,
        playlist: Playlist,
        anchorRect?: DOMRect,
    ) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: anchorRect ? anchorRect.left : e.clientX,
            y: anchorRect ? anchorRect.bottom : e.clientY,
            items: buildPlaylistContextMenu({
                playlist,
                variant: "grid",
                surface: "search",
                onPlay: () => handlePlayPlaylist(playlist),
                onAddToQueue: () => handleAddPlaylistToQueue(playlist),
                onDelete: () => handleDeletePlaylist(playlist),
                t: $_,
            }),
        });
    }

    function openPlaylistMore(e: MouseEvent, playlist: Playlist) {
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        handlePlaylistContextMenu(e, playlist, rect);
    }

    function handleAlbumContextMenu(
        e: MouseEvent,
        album: Album,
        anchorRect?: DOMRect,
    ) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: anchorRect ? anchorRect.left : e.clientX,
            y: anchorRect ? anchorRect.bottom : e.clientY,
            items: buildAlbumContextMenu({
                album,
                showPlay: false,
                showPin: true,
                showGoToArtist: true,
                showDelete: true,
                surface: "search",
                t: $_,
            }),
        });
    }

    function openAlbumMore(e: MouseEvent, album: Album) {
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        handleAlbumContextMenu(e, album, rect);
    }

    function handleArtistContextMenu(
        e: MouseEvent,
        artist: Artist,
        anchorRect?: DOMRect,
    ) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: anchorRect ? anchorRect.left : e.clientX,
            y: anchorRect ? anchorRect.bottom : e.clientY,
            items: buildArtistContextMenu({
                artist,
                showPlay: false,
                surface: "search",
                t: $_,
            }),
        });
    }

    function openArtistMore(e: MouseEvent, artist: Artist) {
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        handleArtistContextMenu(e, artist, rect);
    }

    function handleTopResultOpen(result: TopResult) {
        if (result.kind === "artist") handleArtistClick(result.item.name);
        else if (result.kind === "album") handleAlbumClick(result.item.id);
        else if (result.kind === "playlist") handlePlaylistClick(result.item.id, result.item.name);
        else handleTrackClick(result.trackIndex);
    }

    function handleTopResultPlay(result: TopResult) {
        if (result.kind === "artist") void handlePlayArtist(result.item);
        else if (result.kind === "album") void handlePlayAlbum(result.item);
        else if (result.kind === "playlist") void handlePlayPlaylist(result.item);
        else handleTrackClick(result.trackIndex);
    }
</script>

<!-- svelte-ignore a11y-no-static-element-interactions -->
<div
    class="search-results"
    class:is-all-view={activeFilter === "all"}
    bind:this={resultsRootEl}
    on:keydown={handleResultsKeydown}
>
    {#if $searchLoading && !$searchResults.hasResults}
        <div class="search-loading" role="status" aria-live="polite">
            <span class="search-spinner" aria-hidden="true"></span>
            <span>{$_("search.searching", { default: "Searching…" })}</span>
        </div>
    {:else if !$searchLoading && !$searchResults.hasResults && $searchQuery.trim()}
        <EmptyState
            icon="search"
            title={$_("main.noResultsFound")}
            description={$_("main.noResultsHint")}
        />
    {:else}
        {#if showTopResultWithTracks && topResult}
            {@const tr = topResult}
            <section class="top-hero-grid">
                <div class="top-result-col">
                    <h2 class="section-heading">
                        {$_("search.topResult", { default: "Top result" })}
                    </h2>
                    <div
                        class="top-result-card"
                        role="button"
                        tabindex="0"
                        data-search-item
                        on:click={() => handleTopResultOpen(tr)}
                        on:keydown={(e) =>
                            handleCardKeydown(e, () => handleTopResultOpen(tr))}
                    >
                        <div class="top-result-art" class:round={tr.kind === "artist"}>
                            {#if tr.kind === "artist"}
                                {@const pic = getCachedArtistPicture(tr.item.name, $artistPictureCache)}
                                <div class="artist-avatar lg">
                                    {#if pic && !$failedImageUrls.has(pic)}
                                        <img
                                            src={pic}
                                            alt={tr.item.name}
                                            decoding="async"
                                            on:error={handleArtistImageError}
                                        />
                                    {:else}
                                        <span class="artist-initial">
                                            {getArtistInitial(tr.item.name)}
                                        </span>
                                    {/if}
                                </div>
                            {:else if tr.kind === "album"}
                                {@const cover = getAlbumCover(tr.item)}
                                {#if cover && !$failedImageUrls.has(cover)}
                                    <img
                                        src={cover}
                                        alt={tr.item.name}
                                        decoding="async"
                                        on:load={() => clearImageFailed(cover)}
                                        on:error={() => markImageFailed(cover)}
                                    />
                                {:else}
                                    <div class="art-placeholder">
                                        <Icon name="disc" size={32} />
                                    </div>
                                {/if}
                            {:else if tr.kind === "playlist"}
                                {@const plCover = getPlaylistCover(tr.item)}
                                {#if plCover && !$failedImageUrls.has(plCover)}
                                    <img
                                        src={plCover}
                                        alt={tr.item.name}
                                        decoding="async"
                                        on:load={() => clearImageFailed(plCover)}
                                        on:error={() => markImageFailed(plCover)}
                                    />
                                {:else}
                                    <img
                                        src={generateSvgCover(tr.item.name || "Playlist", 512)}
                                        alt={tr.item.name}
                                        decoding="async"
                                    />
                                {/if}
                            {:else}
                                {@const cover = getTrackArt(tr.item)}
                                {#if cover && !$failedImageUrls.has(cover)}
                                    <img
                                        src={cover}
                                        alt=""
                                        decoding="async"
                                        on:load={() => clearImageFailed(cover)}
                                        on:error={() => markImageFailed(cover)}
                                    />
                                {:else}
                                    <div class="art-placeholder">
                                        <Icon name="music" size={32} />
                                    </div>
                                {/if}
                            {/if}
                        </div>

                        <div class="top-result-meta">
                            <span class="top-result-title truncate">
                                {tr.kind === "track"
                                    ? tr.item.title || $_("player.unknownTitle")
                                    : tr.item.name}
                            </span>
                            <div class="top-result-sub">
                                <span class="top-result-badge">
                                    {#if tr.kind === "artist"}
                                        {$_("artist.type", { default: "Artist" })}
                                    {:else if tr.kind === "album"}
                                        {$_("album.type", { default: "Album" })}
                                    {:else if tr.kind === "playlist"}
                                        {$_("common.playlist", { default: "Playlist" })}
                                    {:else}
                                        {$_("common.track", { default: "Track" })}
                                    {/if}
                                </span>
                                {#if tr.kind === "track"}
                                    <span class="top-result-detail truncate">
                                        {tr.item.artist || $_("common.unknownArtist")}
                                    </span>
                                {:else if tr.kind === "album"}
                                    <span class="top-result-detail truncate">
                                        {tr.item.artist}
                                    </span>
                                {:else if tr.kind === "artist"}
                                    <span class="top-result-detail truncate">
                                        {$_("artist.songs", {
                                            values: { count: tr.item.track_count },
                                        })}
                                    </span>
                                {/if}
                            </div>
                        </div>

                        <button
                            type="button"
                            class="top-result-play"
                            aria-label={$_("common.play", { default: "Play" })}
                            on:click|stopPropagation={() => handleTopResultPlay(tr)}
                        >
                            <Icon name="play" size={20} fill="currentColor" />
                        </button>
                    </div>
                </div>

                <div class="top-tracks-col">
                    <h2 class="section-heading">
                        <span>{$_("common.tracks")}</span>
                        <span class="section-count">
                            {formatCount($searchResults.tracks.length)}
                        </span>
                    </h2>
                    <div class="tracks-list">
                        {#each $searchResults.tracks.slice(0, visibleTracks) as track, index (`${track.id}-${index}`)}
                            {@const albumArt = getTrackArt(track)}
                            <div
                                class="track-item"
                                role="button"
                                tabindex="0"
                                data-search-item
                                on:click={() => handleTrackClick(index)}
                                on:keydown={(e) =>
                                    handleCardKeydown(e, () =>
                                        handleTrackClick(index),
                                    )}
                                on:contextmenu={(e) =>
                                    handleTrackContextMenu(e, track, index)}
                                use:longpress={{
                                    onLongPress: ({ clientX, clientY }) =>
                                        handleTrackContextMenu(
                                            new MouseEvent("contextmenu", {
                                                clientX,
                                                clientY,
                                                bubbles: true,
                                                cancelable: true,
                                            }),
                                            track,
                                            index,
                                        ),
                                }}
                            >
                                <div class="track-art">
                                    {#if albumArt && !$failedImageUrls.has(albumArt)}
                                        <img
                                            src={albumArt}
                                            alt=""
                                            loading="lazy"
                                            decoding="async"
                                            on:load={() => clearImageFailed(albumArt)}
                                            on:error={() => markImageFailed(albumArt)}
                                        />
                                    {:else}
                                        <div class="art-placeholder">
                                            <Icon name="music" size={16} />
                                        </div>
                                    {/if}
                                    <span class="track-play-overlay" aria-hidden="true">
                                        <Icon name="play" size={16} fill="currentColor" />
                                    </span>
                                </div>
                                <div class="track-info">
                                    <span class="track-title truncate">
                                        {track.title || $_("player.unknownTitle")}
                                    </span>
                                    <div class="track-artist-row">
                                        <ArtistLinks
                                            artist={track.artist || $_("common.unknownArtist")}
                                            artists={track.artists}
                                            chipClass="track-artist truncate link-text"
                                            on:select={(e) => handleArtistClick(e.detail)}
                                        />
                                    </div>
                                </div>
                                <button
                                    type="button"
                                    class="track-album truncate"
                                    on:click|stopPropagation={() =>
                                        track.album_id && handleAlbumClick(track.album_id)}
                                    disabled={!track.album_id}
                                >
                                    {track.album || "-"}
                                </button>
                                <span class="track-duration">
                                    {formatDuration(track.duration)}
                                </span>
                                {#if $isMobile}
                                    <button
                                        type="button"
                                        class="row-more-btn"
                                        aria-label={$_("playlist.moreOptions")}
                                        on:click|stopPropagation={(e) =>
                                            openTrackMore(e, track, index)}
                                    >
                                        <Icon name="more-vertical" size={20} />
                                    </button>
                                {/if}
                            </div>
                        {/each}
                    </div>
                    {#if $searchResults.tracks.length > visibleTracks}
                        <button
                            type="button"
                            class="load-more"
                            on:click={() => (visibleTracks += 10)}
                        >
                            {$_("search.loadMore", {
                                values: {
                                    count: $searchResults.tracks.length - visibleTracks,
                                },
                                default: `Load more (${$searchResults.tracks.length - visibleTracks} left)`,
                            })}
                        </button>
                    {/if}
                </div>
            </section>
        {/if}

        {#each visibleSections as key (key)}
            {#if key === "tracks" && $searchResults.tracks.length > 0 && !showTopResultWithTracks}
                <section class="result-section">
                    <h2 class="section-heading">
                        <span>{$_("common.tracks")}</span>
                        <span class="section-count">
                            {formatCount($searchResults.tracks.length)}
                        </span>
                    </h2>
                    <div class="tracks-list">
                        {#each $searchResults.tracks.slice(0, visibleTracks) as track, index (`${track.id}-${index}`)}
                            {@const albumArt = getTrackArt(track)}
                            <div
                                class="track-item"
                                role="button"
                                tabindex="0"
                                data-search-item
                                on:click={() => handleTrackClick(index)}
                                on:keydown={(e) =>
                                    handleCardKeydown(e, () =>
                                        handleTrackClick(index),
                                    )}
                                on:contextmenu={(e) =>
                                    handleTrackContextMenu(e, track, index)}
                                use:longpress={{
                                    onLongPress: ({ clientX, clientY }) =>
                                        handleTrackContextMenu(
                                            new MouseEvent("contextmenu", {
                                                clientX,
                                                clientY,
                                                bubbles: true,
                                                cancelable: true,
                                            }),
                                            track,
                                            index,
                                        ),
                                }}
                            >
                                <div class="track-art">
                                    {#if albumArt && !$failedImageUrls.has(albumArt)}
                                        <img
                                            src={albumArt}
                                            alt=""
                                            loading="lazy"
                                            decoding="async"
                                            on:load={() => clearImageFailed(albumArt)}
                                            on:error={() => markImageFailed(albumArt)}
                                        />
                                    {:else}
                                        <div class="art-placeholder">
                                            <Icon name="music" size={16} />
                                        </div>
                                    {/if}
                                    <span class="track-play-overlay" aria-hidden="true">
                                        <Icon name="play" size={16} fill="currentColor" />
                                    </span>
                                </div>
                                <div class="track-info">
                                    <span class="track-title truncate">
                                        {track.title || $_("player.unknownTitle")}
                                    </span>
                                    <div class="track-artist-row">
                                        <ArtistLinks
                                            artist={track.artist || $_("common.unknownArtist")}
                                            artists={track.artists}
                                            chipClass="track-artist truncate link-text"
                                            on:select={(e) => handleArtistClick(e.detail)}
                                        />
                                    </div>
                                </div>
                                <button
                                    type="button"
                                    class="track-album truncate"
                                    on:click|stopPropagation={() =>
                                        track.album_id && handleAlbumClick(track.album_id)}
                                    disabled={!track.album_id}
                                >
                                    {track.album || "-"}
                                </button>
                                <span class="track-duration">
                                    {formatDuration(track.duration)}
                                </span>
                                {#if $isMobile}
                                    <button
                                        type="button"
                                        class="row-more-btn"
                                        aria-label={$_("playlist.moreOptions")}
                                        on:click|stopPropagation={(e) =>
                                            openTrackMore(e, track, index)}
                                    >
                                        <Icon name="more-vertical" size={20} />
                                    </button>
                                {/if}
                            </div>
                        {/each}
                    </div>
                    {#if $searchResults.tracks.length > visibleTracks}
                        <button
                            type="button"
                            class="load-more"
                            on:click={() => (visibleTracks += 15)}
                        >
                            {$_("search.loadMore", {
                                values: {
                                    count: $searchResults.tracks.length - visibleTracks,
                                },
                                default: `Load more (${$searchResults.tracks.length - visibleTracks} left)`,
                            })}
                        </button>
                    {/if}
                </section>

            {:else if key === "albums" && $searchResults.albums.length > 0}
                <section class="result-section">
                    <h2 class="section-heading">
                        <span>{$_("sidebar.albums")}</span>
                        <span class="section-count">
                            {formatCount($searchResults.albums.length)}
                        </span>
                    </h2>
                    <div class="albums-grid">
                        {#each $searchResults.albums.slice(0, visibleAlbums) as album, i (`${album.id}-${i}`)}
                            {@const coverSrc = getAlbumCover(album)}
                            <div
                                class="album-card"
                                role="button"
                                tabindex="0"
                                data-search-item
                                on:click={() => handleAlbumClick(album.id)}
                                on:keydown={(e) =>
                                    handleCardKeydown(e, () =>
                                        handleAlbumClick(album.id),
                                    )}
                                on:contextmenu={(e) =>
                                    handleAlbumContextMenu(e, album)}
                                use:longpress={{
                                    onLongPress: ({ clientX, clientY }) =>
                                        handleAlbumContextMenu(
                                            new MouseEvent("contextmenu", {
                                                clientX,
                                                clientY,
                                                bubbles: true,
                                                cancelable: true,
                                            }),
                                            album,
                                        ),
                                }}
                            >
                                <div
                                    class="album-art"
                                    style:view-transition-name={$activeHeroKey === `album:${album.id}` ? "active-hero-art" : "none"}
                                >
                                    {#if coverSrc && !$failedImageUrls.has(coverSrc)}
                                        <img
                                            src={coverSrc}
                                            alt={album.name}
                                            loading="lazy"
                                            decoding="async"
                                            on:load={() => clearImageFailed(coverSrc)}
                                            on:error={() => markImageFailed(coverSrc)}
                                        />
                                    {:else}
                                        <div class="art-placeholder">
                                            <Icon name="disc" size={32} />
                                        </div>
                                    {/if}
                                    {#if !$isMobile}
                                        <button
                                            type="button"
                                            class="card-play-btn"
                                            aria-label={$_("common.play", { default: "Play" })}
                                            on:click|stopPropagation={() => handlePlayAlbum(album)}
                                        >
                                            <Icon name="play" size={18} fill="currentColor" />
                                        </button>
                                    {/if}
                                </div>
                                <div class="album-info">
                                    <div class="card-text-col">
                                        <span class="album-name truncate">{album.name}</span>
                                        <div class="album-artist truncate">
                                            <ArtistLinks
                                                artist={album.artist}
                                                artists={album.artists}
                                                chipClass="link-text truncate"
                                                on:select={(e) => handleArtistClick(e.detail)}
                                            />
                                        </div>
                                    </div>
                                    {#if $isMobile}
                                        <button
                                            type="button"
                                            class="card-more-btn"
                                            aria-label={$_("playlist.moreOptions")}
                                            on:click|stopPropagation={(e) => openAlbumMore(e, album)}
                                        >
                                            <Icon name="more-vertical" size={18} />
                                        </button>
                                    {/if}
                                </div>
                            </div>
                        {/each}
                    </div>
                    {#if $searchResults.albums.length > visibleAlbums}
                        <button
                            type="button"
                            class="load-more"
                            on:click={() => (visibleAlbums += 8)}
                        >
                            {$_("search.loadMore", {
                                values: {
                                    count: $searchResults.albums.length - visibleAlbums,
                                },
                                default: `Load more (${$searchResults.albums.length - visibleAlbums} left)`,
                            })}
                        </button>
                    {/if}
                </section>

            {:else if key === "artists" && $searchResults.artists.length > 0}
                <section class="result-section">
                    <h2 class="section-heading">
                        <span>{$_("sidebar.artists")}</span>
                        <span class="section-count">
                            {formatCount($searchResults.artists.length)}
                        </span>
                    </h2>
                    <div class="artists-grid">
                        {#each $searchResults.artists.slice(0, visibleArtists) as artist, i (`${artist.name}-${i}`)}
                            {@const pic = getCachedArtistPicture(artist.name, $artistPictureCache)}
                            <div
                                class="artist-card"
                                role="button"
                                tabindex="0"
                                data-search-item
                                on:click={() => handleArtistClick(artist.name)}
                                on:keydown={(e) =>
                                    handleCardKeydown(e, () =>
                                        handleArtistClick(artist.name),
                                    )}
                                on:contextmenu={(e) =>
                                    handleArtistContextMenu(e, artist)}
                                use:longpress={{
                                    onLongPress: ({ clientX, clientY }) =>
                                        handleArtistContextMenu(
                                            new MouseEvent("contextmenu", {
                                                clientX,
                                                clientY,
                                                bubbles: true,
                                                cancelable: true,
                                            }),
                                            artist,
                                        ),
                                }}
                            >
                                {#if $isMobile}
                                    <button
                                        type="button"
                                        class="card-more-btn artist-more-overlay"
                                        aria-label={$_("playlist.moreOptions")}
                                        on:click|stopPropagation={(e) =>
                                            openArtistMore(e, artist)}
                                    >
                                        <Icon name="more-vertical" size={18} />
                                    </button>
                                {/if}
                                <div class="artist-avatar-wrap">
                                    <div
                                        class="artist-avatar"
                                        style:view-transition-name={$activeHeroKey === `artist:${artist.name}` ? "active-hero-art" : "none"}
                                    >
                                        {#if pic && !$failedImageUrls.has(pic)}
                                            <img
                                                src={pic}
                                                alt={artist.name}
                                                loading="lazy"
                                                decoding="async"
                                                on:error={handleArtistImageError}
                                            />
                                        {:else}
                                            <span class="artist-initial">
                                                {getArtistInitial(artist.name)}
                                            </span>
                                        {/if}
                                    </div>
                                    {#if !$isMobile}
                                        <button
                                            type="button"
                                            class="card-play-btn"
                                            aria-label={$_("common.play", { default: "Play" })}
                                            on:click|stopPropagation={() => handlePlayArtist(artist)}
                                        >
                                            <Icon name="play" size={18} fill="currentColor" />
                                        </button>
                                    {/if}
                                </div>
                                <div class="artist-info">
                                    <span class="artist-name truncate">{artist.name}</span>
                                    <span class="artist-meta truncate">
                                        {$_("artist.albums", {
                                            values: { count: artist.album_count },
                                        })}
                                        •
                                        {$_("artist.songs", {
                                            values: { count: artist.track_count },
                                        })}
                                    </span>
                                </div>
                            </div>
                        {/each}
                    </div>
                    {#if $searchResults.artists.length > visibleArtists}
                        <button
                            type="button"
                            class="load-more"
                            on:click={() => (visibleArtists += 8)}
                        >
                            {$_("search.loadMore", {
                                values: {
                                    count: $searchResults.artists.length - visibleArtists,
                                },
                                default: `Load more (${$searchResults.artists.length - visibleArtists} left)`,
                            })}
                        </button>
                    {/if}
                </section>

            {:else if key === "playlists" && $searchResults.playlists?.length > 0}
                <section class="result-section">
                    <h2 class="section-heading">
                        <span>{$_("sidebar.playlists")}</span>
                        <span class="section-count">
                            {formatCount($searchResults.playlists.length)}
                        </span>
                    </h2>
                    <div class="playlists-grid">
                        {#each $searchResults.playlists.slice(0, visiblePlaylists) as playlist, i (`${playlist.id}-${i}`)}
                            {@const coverSrc = getPlaylistCover(playlist)}
                            <div
                                class="playlist-card"
                                role="button"
                                tabindex="0"
                                data-search-item
                                on:click={() =>
                                    handlePlaylistClick(playlist.id, playlist.name)}
                                on:keydown={(e) =>
                                    handleCardKeydown(e, () =>
                                        handlePlaylistClick(playlist.id, playlist.name),
                                    )}
                                on:contextmenu={(e) =>
                                    handlePlaylistContextMenu(e, playlist)}
                                use:longpress={{
                                    onLongPress: ({ clientX, clientY }) =>
                                        handlePlaylistContextMenu(
                                            new MouseEvent("contextmenu", {
                                                clientX,
                                                clientY,
                                                bubbles: true,
                                                cancelable: true,
                                            }),
                                            playlist,
                                        ),
                                }}
                            >
                                <div
                                    class="playlist-cover"
                                    style:view-transition-name={$activeHeroKey === `playlist:${playlist.id}` ? "active-hero-art" : "none"}
                                >
                                    {#if coverSrc && !$failedImageUrls.has(coverSrc)}
                                        <img
                                            src={coverSrc}
                                            alt={playlist.name}
                                            loading="lazy"
                                            decoding="async"
                                            on:load={() => clearImageFailed(coverSrc)}
                                            on:error={() => markImageFailed(coverSrc)}
                                        />
                                    {:else}
                                        <img
                                            src={generateSvgCover(playlist.name || "Playlist", 512)}
                                            alt={playlist.name}
                                            loading="lazy"
                                            decoding="async"
                                        />
                                    {/if}
                                    {#if !$isMobile}
                                        <button
                                            type="button"
                                            class="card-play-btn"
                                            aria-label={$_("common.play", { default: "Play" })}
                                            on:click|stopPropagation={() =>
                                                handlePlayPlaylist(playlist)}
                                        >
                                            <Icon name="play" size={18} fill="currentColor" />
                                        </button>
                                    {/if}
                                </div>
                                <div class="playlist-info">
                                    <span class="playlist-name truncate">
                                        {playlist.name}
                                    </span>
                                    {#if $isMobile}
                                        <button
                                            type="button"
                                            class="card-more-btn"
                                            aria-label={$_("playlist.moreOptions")}
                                            on:click|stopPropagation={(e) =>
                                                openPlaylistMore(e, playlist)}
                                        >
                                            <Icon name="more-vertical" size={18} />
                                        </button>
                                    {/if}
                                </div>
                            </div>
                        {/each}
                    </div>
                    {#if $searchResults.playlists.length > visiblePlaylists}
                        <button
                            type="button"
                            class="load-more"
                            on:click={() => (visiblePlaylists += 8)}
                        >
                            {$_("search.loadMore", {
                                values: {
                                    count: $searchResults.playlists.length - visiblePlaylists,
                                },
                                default: `Load more (${$searchResults.playlists.length - visiblePlaylists} left)`,
                            })}
                        </button>
                    {/if}
                </section>
            {/if}
        {/each}
    {/if}
</div>

{#if metadataModalTrack}
    <MetadataModal
        track={metadataModalTrack}
        onClose={() => {
            metadataModalTrack = null;
        }}
    />
{/if}

<style>
    .search-results {
        padding: var(--spacing-md);
    }

    .result-section {
        margin-bottom: var(--spacing-xl);
    }

    /* Loading state */
    .search-loading {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        padding: var(--spacing-xl) var(--spacing-sm);
        color: var(--text-secondary);
        font-size: var(--font-size-base);
    }

    .search-spinner {
        width: 18px;
        height: 18px;
        border: 2px solid var(--border-color);
        border-top-color: var(--accent-primary);
        border-radius: var(--radius-full);
        animation: searchSpin 0.7s linear infinite;
        flex-shrink: 0;
    }

    @keyframes searchSpin {
        to {
            transform: rotate(360deg);
        }
    }

    /* Plain section headings (clearly distinct from interactive header filter chips) */
    .section-heading {
        display: flex;
        align-items: baseline;
        gap: var(--spacing-sm);
        font-size: 1.15rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin-bottom: var(--spacing-md);
        letter-spacing: -0.01em;
    }

    .section-count {
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        color: var(--text-subdued);
        font-variant-numeric: tabular-nums;
    }

    /* Top result + top tracks hero */
    .top-hero-grid {
        display: grid;
        grid-template-columns: minmax(250px, 340px) minmax(0, 1fr);
        gap: var(--spacing-lg);
        margin-bottom: var(--spacing-xl);
        align-items: start;
    }

    .top-result-col,
    .top-tracks-col {
        min-width: 0;
    }

    .top-result-card {
        position: relative;
        display: flex;
        flex-direction: column;
        gap: var(--spacing-md);
        padding: var(--spacing-md);
        border-radius: var(--radius-lg);
        background-color: var(--bg-elevated);
        border: 1px solid var(--border-subtle);
        cursor: pointer;
        transition:
            background-color var(--transition-fast),
            border-color var(--transition-fast),
            transform 120ms var(--ease-spring-snappy);
        -webkit-touch-callout: none;
    }

    .top-result-card:hover {
        background-color: var(--bg-surface);
        border-color: var(--border-color);
    }

    .top-result-card:active {
        transform: scale(0.99);
    }

    .top-result-card:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    .top-result-art {
        width: 92px;
        height: 92px;
        border-radius: var(--radius-md);
        overflow: hidden;
        flex-shrink: 0;
        box-shadow: var(--shadow-md);
    }

    .top-result-art.round {
        border-radius: var(--radius-full);
    }

    .top-result-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .top-result-meta {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
        min-width: 0;
        padding-right: 52px;
    }

    .top-result-title {
        font-size: 1.35rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        line-height: 1.2;
    }

    .top-result-sub {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        min-width: 0;
    }

    .top-result-badge {
        flex-shrink: 0;
        padding: 2px 8px;
        border-radius: var(--radius-full);
        background-color: var(--bg-surface);
        color: var(--text-primary);
        font-size: 0.7rem;
        font-weight: var(--font-weight-semibold);
        text-transform: uppercase;
        letter-spacing: 0.04em;
    }

    .top-result-detail {
        font-size: var(--font-size-sm);
        color: var(--text-secondary);
        min-width: 0;
    }

    .top-result-play {
        position: absolute;
        right: var(--spacing-md);
        bottom: var(--spacing-md);
        width: 44px;
        height: 44px;
        border-radius: var(--radius-full);
        background-color: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
        display: flex;
        align-items: center;
        justify-content: center;
        box-shadow: var(--shadow-md);
        opacity: 0;
        transform: translateY(4px);
        transition:
            opacity var(--transition-fast),
            transform var(--transition-fast),
            background-color var(--transition-fast);
    }

    .top-result-card:hover .top-result-play,
    .top-result-card:focus-within .top-result-play {
        opacity: 1;
        transform: translateY(0);
    }

    .top-result-play:hover {
        background-color: var(--accent-hover);
        transform: scale(1.06);
    }

    /* Tracks List */
    .tracks-list {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
    }

    .track-item {
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
        padding: var(--spacing-sm);
        border-radius: var(--radius-sm);
        transition:
            background-color var(--transition-fast),
            transform 120ms var(--ease-spring-snappy);
        text-align: left;
        cursor: pointer;
        -webkit-touch-callout: none;
    }

    .track-item:hover {
        background-color: var(--bg-elevated);
    }

    .track-item:active {
        transform: scale(0.985);
    }

    .track-item:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: -2px;
    }

    .track-art {
        position: relative;
        width: 40px;
        height: 40px;
        border-radius: var(--radius-xs);
        overflow: hidden;
        flex-shrink: 0;
    }

    .track-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .track-play-overlay {
        position: absolute;
        inset: 0;
        display: flex;
        align-items: center;
        justify-content: center;
        background: rgba(0, 0, 0, 0.52);
        color: #ffffff;
        opacity: 0;
        transition: opacity var(--transition-fast);
        pointer-events: none;
    }

    .track-item:hover .track-play-overlay,
    .track-item:focus-visible .track-play-overlay {
        opacity: 1;
    }

    .art-placeholder {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        background-color: var(--bg-surface);
        color: var(--text-subdued);
    }

    .track-info {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
        flex: 1 1 0;
    }

    .track-title {
        display: block;
        font-size: 0.9375rem;
        font-weight: var(--font-weight-medium);
        color: var(--text-primary);
        min-width: 0;
    }

    .track-artist-row {
        min-width: 0;
        overflow: hidden;
    }

    .track-artist-row :global(.artist-links-full) {
        display: flex;
        max-width: 100%;
        overflow: hidden;
    }

    .track-artist-row :global(.track-artist) {
        font-size: var(--font-size-sm);
        color: var(--text-secondary);
    }

    .track-album {
        flex: 0.8 1 0;
        min-width: 0;
        font-size: 0.875rem;
        color: var(--text-secondary);
        background: none;
        border: none;
        padding: 0;
        text-align: left;
        line-height: 1.2;
        cursor: pointer;
    }

    .track-album:hover:not(:disabled) {
        color: var(--text-primary);
        text-decoration: underline;
    }

    .track-album:disabled {
        cursor: default;
    }

    .track-duration {
        flex-shrink: 0;
        font-size: 0.875rem;
        color: var(--text-subdued);
        min-width: 40px;
        text-align: right;
        font-variant-numeric: tabular-nums;
    }

    /* Card quick-play overlay button (desktop) */
    .card-play-btn {
        position: absolute;
        right: 8px;
        bottom: 8px;
        width: 40px;
        height: 40px;
        border-radius: var(--radius-full);
        background-color: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
        display: flex;
        align-items: center;
        justify-content: center;
        box-shadow: var(--shadow-md);
        opacity: 0;
        transform: translateY(6px);
        transition:
            opacity var(--transition-fast),
            transform var(--transition-fast),
            background-color var(--transition-fast);
    }

    .album-card:hover .card-play-btn,
    .album-card:focus-within .card-play-btn,
    .artist-card:hover .card-play-btn,
    .artist-card:focus-within .card-play-btn,
    .playlist-card:hover .card-play-btn,
    .playlist-card:focus-within .card-play-btn {
        opacity: 1;
        transform: translateY(0);
    }

    .card-play-btn:hover {
        background-color: var(--accent-hover);
        transform: scale(1.06);
    }

    .row-more-btn,
    .card-more-btn {
        display: flex;
        align-items: center;
        justify-content: center;
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .row-more-btn:active,
    .card-more-btn:active {
        background-color: var(--surface-subtle-hover, rgba(255, 255, 255, 0.12));
        color: var(--text-primary);
    }

    .load-more {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        margin-top: var(--spacing-md);
        padding: 8px 16px;
        min-height: 36px;
        border-radius: var(--radius-full);
        background-color: var(--bg-elevated);
        border: 1px solid var(--border-color);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-medium);
        color: var(--text-secondary);
        cursor: pointer;
        transition:
            background-color var(--transition-fast),
            color var(--transition-fast),
            border-color var(--transition-fast);
    }

    .load-more:hover {
        background-color: var(--bg-surface);
        color: var(--text-primary);
        border-color: var(--text-subdued);
    }

    /* Albums, Artists, Playlists Grids */
    .albums-grid,
    .artists-grid,
    .playlists-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(156px, 1fr));
        gap: var(--spacing-md);
    }

    .album-card,
    .playlist-card {
        background-color: var(--bg-elevated);
        border-radius: var(--radius-md);
        padding: var(--spacing-sm);
        transition:
            background-color var(--transition-normal),
            transform var(--transition-fast);
        text-align: left;
        cursor: pointer;
        min-width: 0;
        -webkit-touch-callout: none;
    }

    .album-card:hover,
    .artist-card:hover,
    .playlist-card:hover {
        background-color: var(--bg-surface);
    }

    .album-card:focus-visible,
    .artist-card:focus-visible,
    .playlist-card:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: -2px;
        background-color: var(--bg-surface);
    }

    :global(html.layout-tv) .album-card:focus-visible,
    :global(html.layout-tv) .artist-card:focus-visible,
    :global(html.layout-tv) .playlist-card:focus-visible {
        transform: scale(1.03);
    }

    .load-more:focus-visible,
    .track-album:focus-visible,
    .row-more-btn:focus-visible,
    .card-more-btn:focus-visible,
    .search-results :global(.link-text:focus-visible) {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    .album-art,
    .playlist-cover {
        position: relative;
        width: 100%;
        aspect-ratio: 1;
        border-radius: var(--radius-sm);
        overflow: hidden;
        margin-bottom: var(--spacing-sm);
    }

    .album-art img,
    .playlist-cover img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .album-info,
    .playlist-info {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-xs);
        min-width: 0;
    }

    .card-text-col {
        display: flex;
        flex-direction: column;
        gap: 2px;
        flex: 1;
        min-width: 0;
    }

    .album-name,
    .playlist-name,
    .artist-name {
        display: block;
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        min-width: 0;
    }

    .playlist-name {
        flex: 1;
    }

    .album-artist {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
        min-width: 0;
    }

    .album-artist :global(.artist-links-full) {
        display: flex;
        max-width: 100%;
        overflow: hidden;
    }

    /* Artists Grid */
    .artist-card {
        position: relative;
        background-color: var(--bg-elevated);
        border-radius: var(--radius-md);
        padding: var(--spacing-sm);
        transition:
            background-color var(--transition-normal),
            transform var(--transition-fast);
        text-align: center;
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: var(--spacing-sm);
        cursor: pointer;
        min-width: 0;
        -webkit-touch-callout: none;
    }

    .artist-more-overlay {
        position: absolute;
        top: 2px;
        right: 2px;
        z-index: 2;
        background-color: color-mix(in srgb, var(--bg-elevated) 72%, transparent);
        backdrop-filter: blur(8px);
        -webkit-backdrop-filter: blur(8px);
    }

    .artist-avatar-wrap {
        position: relative;
        width: 100%;
    }

    .artist-avatar {
        width: 100%;
        aspect-ratio: 1;
        border-radius: var(--radius-full);
        background: linear-gradient(
            135deg,
            var(--accent-primary) 0%,
            #1a1a1a 100%
        );
        display: flex;
        align-items: center;
        justify-content: center;
        overflow: hidden;
        box-shadow: var(--shadow-md);
    }

    .artist-avatar img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .artist-avatar.lg {
        width: 92px;
        height: 92px;
        aspect-ratio: 1;
    }

    .artist-initial {
        font-size: 2.5rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
    }

    .artist-avatar.lg .artist-initial {
        font-size: 2rem;
    }

    .artist-info {
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 2px;
        width: 100%;
        min-width: 0;
        padding: 0 2px;
    }

    .artist-meta {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
        max-width: 100%;
    }

    .truncate {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .search-results :global(.link-text) {
        background: none;
        border: none;
        padding: 0;
        text-align: left;
        cursor: pointer;
        color: var(--text-secondary);
        max-width: fit-content;
    }

    .search-results :global(.link-text:hover) {
        text-decoration: underline;
        color: var(--text-primary);
    }

    /* Collapse Top Result hero cleanly on narrower desktop panes */
    @media (max-width: 860px) {
        .top-hero-grid {
            grid-template-columns: minmax(0, 1fr);
            gap: var(--spacing-lg);
        }
    }

    /* Mobile layout & touch optimizations */
    :global(html.layout-mobile) .search-results {
        padding: var(--spacing-sm) var(--spacing-md)
            calc(var(--spacing-lg) + var(--bottom-chrome-inset, 0px) + var(--safe-area-bottom, 0px));
        overflow-x: hidden;
    }

    :global(html.layout-mobile) .top-hero-grid {
        grid-template-columns: minmax(0, 1fr);
        gap: var(--spacing-lg);
    }

    :global(html.layout-mobile) .top-result-card {
        flex-direction: row;
        align-items: center;
        gap: var(--spacing-sm);
        padding: var(--spacing-sm) var(--spacing-md);
    }

    :global(html.layout-mobile) .top-result-art,
    :global(html.layout-mobile) .artist-avatar.lg {
        width: 60px;
        height: 60px;
    }

    :global(html.layout-mobile) .top-result-meta {
        flex: 1;
        padding-right: 0;
    }

    :global(html.layout-mobile) .top-result-title {
        font-size: 1.05rem;
    }

    :global(html.layout-mobile) .top-result-play {
        position: static;
        flex-shrink: 0;
        opacity: 1;
        transform: none;
    }

    :global(html.layout-mobile) .track-album,
    :global(html.layout-mobile) .track-duration,
    :global(html.layout-mobile) .track-play-overlay {
        display: none;
    }

    :global(html.layout-mobile) .track-item {
        gap: var(--spacing-sm);
        padding: var(--spacing-xs) 0 var(--spacing-xs) var(--spacing-xs);
        min-height: 56px;
    }

    :global(html.layout-mobile) .albums-grid,
    :global(html.layout-mobile) .artists-grid,
    :global(html.layout-mobile) .playlists-grid {
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 12px;
    }

    /* On "All" view on mobile, render card sections as fast horizontal snap carousels */
    :global(html.layout-mobile) .search-results.is-all-view .albums-grid,
    :global(html.layout-mobile) .search-results.is-all-view .artists-grid,
    :global(html.layout-mobile) .search-results.is-all-view .playlists-grid {
        display: flex;
        overflow-x: auto;
        scroll-snap-type: x proximity;
        scrollbar-width: none;
        -webkit-overflow-scrolling: touch;
        padding-bottom: 4px;
    }

    :global(html.layout-mobile) .search-results.is-all-view .albums-grid::-webkit-scrollbar,
    :global(html.layout-mobile) .search-results.is-all-view .artists-grid::-webkit-scrollbar,
    :global(html.layout-mobile) .search-results.is-all-view .playlists-grid::-webkit-scrollbar {
        display: none;
    }

    :global(html.layout-mobile) .search-results.is-all-view .album-card,
    :global(html.layout-mobile) .search-results.is-all-view .artist-card,
    :global(html.layout-mobile) .search-results.is-all-view .playlist-card {
        flex: 0 0 144px;
        scroll-snap-align: start;
    }

    :global(html.layout-mobile) .album-info,
    :global(html.layout-mobile) .playlist-info {
        margin-right: -8px;
    }

    :global(html.layout-mobile) .artist-card {
        padding: var(--spacing-sm);
    }

    :global(html.layout-mobile) .artist-initial {
        font-size: 2rem;
    }

    :global(html.layout-mobile) .load-more {
        min-height: 44px;
        width: 100%;
    }

    :global(html.layout-wide-mobile) .albums-grid,
    :global(html.layout-wide-mobile) .artists-grid,
    :global(html.layout-wide-mobile) .playlists-grid {
        grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
        gap: var(--spacing-md);
    }

    :global(html.layout-tv) .albums-grid,
    :global(html.layout-tv) .artists-grid,
    :global(html.layout-tv) .playlists-grid {
        grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
        gap: var(--spacing-lg);
    }

    :global(html.layout-wide-mobile) .track-album,
    :global(html.layout-tv) .track-album,
    :global(html.layout-wide-mobile) .track-duration,
    :global(html.layout-tv) .track-duration {
        display: block;
    }

    :global(html.layout-tv) .search-results {
        padding-left: max(var(--spacing-xl), var(--tv-overscan-x, 24px));
        padding-right: max(var(--spacing-xl), var(--tv-overscan-x, 24px));
    }
</style>
