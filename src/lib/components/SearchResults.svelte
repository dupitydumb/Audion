<script context="module" lang="ts">
    import { _ } from "svelte-i18n";
    export type SectionKey = "tracks" | "albums" | "artists" | "playlists";
</script>

<script lang="ts">
    import { onMount, onDestroy } from "svelte";
    import {
        searchResults,
        searchQuery,
        clearSearch,
        addItemToHistory,
        startSearchLiveSync,
        stopSearchLiveSync,
    } from "$lib/stores/search";
    import {
        goToAlbumDetail,
        goToArtistDetail,
        goToPlaylistDetail,
        activeHeroKey,
    } from "$lib/stores/view";
    import { playTracks, addToQueue } from "$lib/stores/player";
    import ArtistLinks from "$lib/components/ArtistLinks.svelte";
    import MarqueeText from "$lib/components/MarqueeText.svelte";
    import {
        formatDuration,
        getPlaylistTracks,
        deletePlaylist,
        type Playlist,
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
    import {
        buildTrackContextMenu,
        buildAlbumContextMenu,
        buildArtistContextMenu,
        buildPlaylistContextMenu,
        isTrackUnavailable,
    } from "$lib/menus/contextMenus";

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
    export let hiddenSections: Set<SectionKey>;

    // per-section visible counts (reset when search results change)
    let visibleTracks = 10;
    let visibleAlbums = 6;
    let visibleArtists = 6;
    let visiblePlaylists = 6;
    let hoveredTrackIndex: number | null = null;
    let hoveredAlbumId: number | null = null;

    $: $searchResults, resetVisible();
    function resetVisible() {
        visibleTracks = 10;
        visibleAlbums = 6;
        visibleArtists = 6;
        visiblePlaylists = 6;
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

    function getPlaylistCover(playlist: { id: number; name: string }): string {
        const custom = $playlistCovers && $playlistCovers[playlist.id];
        if (custom) return custom;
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
        return resolveTrackCover(track, track.album_id ? albumMap.get(track.album_id) : null);
    };

    // get album cover (reassigned so custom artwork changes re-render)
    $: getAlbumCover = (album: {
        id: number;
        art_path?: string | null;
        art_data?: string | null;
    }): string | null => {
        void $customArtworks;
        if (album.art_path && (album.art_path.startsWith('http://') || album.art_path.startsWith('https://'))) {
            return album.art_path;
        }
        return getAlbumCoverFromTracks(album.id);
    };

    function handleTrackClick(index: number) {
        const track = $searchResults.tracks[index];
        if (track) {
            // id only
            // title/artist/art are resolved live from library.ts's stores by resolvedSearchHistory
            addItemToHistory({ type: 'track', id: track.id });
        }
        playTracks($searchResults.tracks, index);
    }

    function handleAlbumClick(albumId: number) {
        const album = $searchResults.albums.find(a => a.id === albumId);
        if (album) {
            addItemToHistory({ type: 'album', id: album.id });
        }
        clearSearch();
        goToAlbumDetail(albumId);
    }

    function handleArtistClick(artistName: string) {
        clearSearch();
        goToArtistDetail(artistName);
    }

    function handleCardKeydown(e: KeyboardEvent, action: () => void) {
        if (e.target !== e.currentTarget) return;
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            action();
        }
    }

    function handlePlaylistClick(playlistId: number, name: string) {
        addItemToHistory({ type: 'playlist', id: playlistId });
        clearSearch();
        goToPlaylistDetail(playlistId, name);
    }

    function getArtistInitial(name: string): string {
        return name.charAt(0).toUpperCase();
    }

    function handleTrackContextMenu(
        e: MouseEvent,
        track: any,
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
                variant: 'full',
                t: $_,
            }),
        });
    }

    function openTrackMore(e: MouseEvent, track: any, index: number) {
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        handleTrackContextMenu(e, track, index, rect);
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
                variant: 'grid',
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

    function handleAlbumContextMenu(e: MouseEvent, album: any) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildAlbumContextMenu({
                album,
                showPlay: false,
                showPin: true,
                showGoToArtist: true,
                showDelete: true,
                t: $_,
            }),
        });
    }

    function handleArtistContextMenu(e: MouseEvent, artist: any) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildArtistContextMenu({
                artist,
                showPlay: false,
                t: $_,
            }),
        });
    }
</script>

<div class="search-results">
    {#if !$searchResults.hasResults && $searchQuery}
        <EmptyState
            icon="search"
            title={$_("main.noResultsFound")}
            description={$_("main.noResultsHint")}
        />
    {:else}
        {#each sectionOrder as key (key)}
            {#if !hiddenSections.has(key)}
                {#if key === "tracks" && $searchResults.tracks.length > 0}
                    <section class="result-section">
                        <h2 class="section-title">
                            <span class="section-pill pill-inactive">
                                <span class="pill-label">{$_("common.tracks")}</span>
                                <span class="pill-count">{$searchResults.tracks.length}</span>
                            </span>
                        </h2>
                        <div class="tracks-list">
                            {#each $searchResults.tracks.slice(0, visibleTracks) as track, index}
                                {@const albumArt = getTrackArt(track)}
                                <div
                                    class="track-item"
                                    role="button"
                                    tabindex="0"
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
                                    on:mouseenter={() => (hoveredTrackIndex = index)}
                                    on:mouseleave={() => (hoveredTrackIndex = null)}
                                    on:focusin={() => (hoveredTrackIndex = index)}
                                    on:focusout={() => (hoveredTrackIndex = null)}
                                >
                                    <div class="track-art">
                                        {#if albumArt}
                                            <img
                                                src={albumArt}
                                                alt=""
                                                loading="lazy"
                                                decoding="async"
                                            />
                                        {:else}
                                            <div class="art-placeholder">
                                                <Icon name="music" size={16} />
                                            </div>
                                        {/if}
                                    </div>
                                    <div class="track-info">
                                        <MarqueeText
                                            trigger="external"
                                            active={hoveredTrackIndex === index}
                                            resetKey={track.id}
                                            containerClass="track-title-track"
                                        >
                                            <span class="track-title"
                                                >{track.title || $_("player.unknownTitle")}</span
                                            >
                                        </MarqueeText>
                                        <ArtistLinks
                                            artist={track.artist || $_("common.unknownArtist")}
                                            artists={track.artists}
                                            chipClass="track-artist truncate link-text"
                                            marquee
                                            marqueeTrigger="external"
                                            marqueeActive={hoveredTrackIndex === index}
                                            resetKey={track.id}
                                            on:select={(e) => handleArtistClick(e.detail)}
                                        />
                                    </div>
                                    <button
                                        class="track-album truncate"
                                        on:click|stopPropagation={() =>
                                            track.album_id && handleAlbumClick(track.album_id)}
                                        disabled={!track.album_id}
                                        >{track.album || "-"}</button
                                    >
                                    <span class="track-duration"
                                        >{formatDuration(track.duration)}</span
                                    >
                                    {#if $isMobile}
                                        <button
                                            type="button"
                                            class="row-more-btn"
                                            aria-label={$_("playlist.moreOptions")}
                                            on:click|stopPropagation={(e) => openTrackMore(e, track, index)}
                                        >
                                            <Icon name="more-vertical" size={20} />
                                        </button>
                                    {/if}
                                </div>
                            {/each}
                            {#if $searchResults.tracks.length > visibleTracks}
                                <button class="load-more" on:click={() => visibleTracks += 10}>
                                    {$_('search.loadMore', { values: { count: $searchResults.tracks.length - visibleTracks }, default: `Load more (${$searchResults.tracks.length - visibleTracks} left)` })}
                                </button>
                            {/if}
                        </div>
                    </section>

                {:else if key === "albums" && $searchResults.albums.length > 0}
                    <section class="result-section">
                        <h2 class="section-title">
                            <span class="section-pill pill-inactive">
                                <span class="pill-label">{$_("sidebar.albums")}</span>
                                <span class="pill-count">{$searchResults.albums.length}</span>
                            </span>
                        </h2>
                        <div class="albums-grid">
                            {#each $searchResults.albums.slice(0, visibleAlbums) as album}
                                {@const coverSrc = getAlbumCover(album)}
                                <div
                                    class="album-card"
                                    role="button"
                                    tabindex="0"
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
                                    on:mouseenter={() => (hoveredAlbumId = album.id)}
                                    on:mouseleave={() => (hoveredAlbumId = null)}
                                    on:focusin={() => (hoveredAlbumId = album.id)}
                                    on:focusout={() => (hoveredAlbumId = null)}
                                >
                                    <div
                                        class="album-art"
                                        style:view-transition-name={$activeHeroKey === `album:${album.id}` ? "active-hero-art" : "none"}
                                    >
                                        {#if coverSrc}
                                            <img
                                                src={coverSrc}
                                                alt={album.name}
                                                loading="lazy"
                                                decoding="async"
                                            />
                                        {:else}
                                            <div class="art-placeholder">
                                                <Icon name="disc" size={32} />
                                            </div>
                                        {/if}
                                    </div>
                                    <div class="album-info">
                                        <MarqueeText
                                            trigger="external"
                                            active={hoveredAlbumId === album.id}
                                            resetKey={album.id}
                                            containerClass="album-name-track"
                                        >
                                            <span class="album-name">{album.name}</span>
                                        </MarqueeText>
                                        <span class="album-artist truncate">
                                            <ArtistLinks
                                                artist={album.artist}
                                                artists={album.artists}
                                                chipClass="link-text"
                                                marquee
                                                marqueeTrigger="external"
                                                marqueeActive={hoveredAlbumId === album.id}
                                                resetKey={album.id}
                                                on:select={(e) => handleArtistClick(e.detail)}
                                            />
                                        </span>
                                    </div>
                                </div>
                            {/each}
                        </div>
                        {#if $searchResults.albums.length > visibleAlbums}
                            <button class="load-more" on:click={() => visibleAlbums += 6}>
                                {$_('search.loadMore', { values: { count: $searchResults.albums.length - visibleAlbums }, default: `Load more (${$searchResults.albums.length - visibleAlbums} left)` })}
                            </button>
                        {/if}
                    </section>

                {:else if key === "artists" && $searchResults.artists.length > 0}
                    <section class="result-section">
                        <h2 class="section-title">
                            <span class="section-pill pill-inactive">
                                <span class="pill-label">{$_("sidebar.artists")}</span>
                                <span class="pill-count">{$searchResults.artists.length}</span>
                            </span>
                        </h2>
                        <div class="artists-grid">
                            {#each $searchResults.artists.slice(0, visibleArtists) as artist}
                                <button
                                    class="artist-card"
                                    on:click={() => handleArtistClick(artist.name)}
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
                                    <div
                                        class="artist-avatar"
                                        style:view-transition-name={$activeHeroKey === `artist:${artist.name}` ? "active-hero-art" : "none"}
                                    >
                                        <span class="artist-initial"
                                            >{getArtistInitial(artist.name)}</span
                                        >
                                    </div>
                                    <div class="artist-info">
                                        <span class="artist-name truncate"
                                            >{artist.name}</span
                                        >
                                        <span class="artist-meta"
                                            >{$_("artist.albums", { values: {
                                                    count: artist.album_count,
                                                } })}
                                            •
                                            {$_("artist.songs", { values: {
                                                    count: artist.track_count,
                                                } })}</span
                                        >
                                    </div>
                                </button>
                            {/each}
                        </div>
                        {#if $searchResults.artists.length > visibleArtists}
                            <button class="load-more" on:click={() => visibleArtists += 6}>
                                {$_('search.loadMore', { values: { count: $searchResults.artists.length - visibleArtists }, default: `Load more (${$searchResults.artists.length - visibleArtists} left)` })}
                            </button>
                        {/if}
                    </section>

                {:else if key === "playlists" && $searchResults.playlists?.length > 0}
                    <section class="result-section">
                        <h2 class="section-title">
                            <span class="section-pill pill-inactive">
                                <span class="pill-label">{$_("sidebar.playlists")}</span>
                                <span class="pill-count">{$searchResults.playlists.length}</span>
                            </span>
                        </h2>
                        <div class="playlists-grid">
                            {#each $searchResults.playlists.slice(0, visiblePlaylists) as playlist}
                                {@const coverSrc = getPlaylistCover(playlist)}
                                <div
                                    class="playlist-card"
                                    role="button"
                                    tabindex="0"
                                    on:click={() => handlePlaylistClick(playlist.id, playlist.name)}
                                    on:keydown={(e) =>
                                        handleCardKeydown(e, () =>
                                            handlePlaylistClick(playlist.id, playlist.name),
                                        )}
                                    on:contextmenu={(e) => handlePlaylistContextMenu(e, playlist)}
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
                                        <img
                                            src={coverSrc}
                                            alt={playlist.name}
                                            loading="lazy"
                                            decoding="async"
                                        />
                                    </div>
                                    <div class="playlist-info">
                                        <span class="playlist-name truncate"
                                            >{playlist.name}</span
                                        >
                                        {#if $isMobile}
                                            <button
                                                type="button"
                                                class="card-more-btn"
                                                aria-label={$_("playlist.moreOptions")}
                                                on:click|stopPropagation={(e) => openPlaylistMore(e, playlist)}
                                            >
                                                <Icon name="more-vertical" size={18} />
                                            </button>
                                        {/if}
                                    </div>
                                </div>
                            {/each}
                        </div>
                        {#if $searchResults.playlists.length > visiblePlaylists}
                            <button class="load-more" on:click={() => visiblePlaylists += 6}>
                                {$_('search.loadMore', { values: { count: $searchResults.playlists.length - visiblePlaylists }, default: `Load more (${$searchResults.playlists.length - visiblePlaylists} left)` })}
                            </button>
                        {/if}
                    </section>
                {/if}
            {/if}
        {/each}
    {/if}
</div>

<style>
    .search-results {
        padding: var(--spacing-md);
    }

    .no-results {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        padding: var(--spacing-xl);
        color: var(--text-subdued);
        text-align: center;
        gap: var(--spacing-sm);
    }

    .no-results h3 {
        font-size: 1.25rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .no-results p {
        font-size: var(--font-size-base);
    }

    .result-section {
        margin-bottom: var(--spacing-xl);
    }

    .section-title {
        font-size: 1.25rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin-bottom: var(--spacing-md);
    }

    /* Section pill badge (themed) */
    .section-pill {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
        padding: var(--spacing-xs) var(--spacing-sm);
        border-radius: var(--radius-full, 999px);
        background: var(--bg-surface);
        color: var(--text-secondary);
        border: 1px solid var(--border-color);
        font-weight: var(--font-weight-semibold);
        cursor: default;
        -webkit-appearance: none;
        -moz-appearance: none;
        appearance: none;
        transition: background-color var(--transition-fast), color var(--transition-fast), box-shadow var(--transition-fast);
        font-size: 0.95rem;
    }

    .section-pill:focus,
    .section-pill:hover {
        background: var(--bg-elevated);
        color: var(--text-primary);
        outline: none;
    }

    .section-pill.pill-active {
        background: linear-gradient(90deg, var(--accent-primary), var(--accent-secondary, var(--accent-primary)));
        color: var(--text-on-accent, #fff);
        border-color: transparent;
        box-shadow: var(--shadow-sm);
    }

    .pill-label {
        display: inline-block;
        line-height: 1;
    }

    .pill-count {
        display: inline-block;
        min-width: 24px;
        padding: var(--spacing-xs) var(--spacing-xs);
        border-radius: var(--radius-full);
        background: var(--bg-elevated);
        color: var(--text-secondary);
        font-size: 0.8rem;
        text-align: center;
        font-weight: var(--font-weight-bold);
    }

    /* Remove native inner focus indicator / arrow on some browsers */
    .section-pill::-webkit-focus-inner {
        border: 0;
        padding: 0;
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
        transition: background-color var(--transition-fast),
                    transform 120ms var(--ease-spring-snappy);
        text-align: left;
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
        gap: var(--spacing-xs);
        min-width: 0;
        flex: 1 1 0;
    }

    .track-title {
        font-size: 0.9375rem;
        font-weight: var(--font-weight-medium);
        color: var(--text-primary);
        white-space: nowrap;
        flex-shrink: 0;
    }

    .track-artist {
        font-size: var(--font-size-sm);
        color: var(--text-secondary);
    }

    .track-album {
        flex: 1 1 0;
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
        cursor: pointer;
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
    }

    :global(html.layout-mobile) .track-album {
        display: none;
    }

    :global(html.layout-mobile) .track-item {
        gap: var(--spacing-sm);
        padding: var(--spacing-xs) var(--spacing-xs) var(--spacing-xs) var(--spacing-sm);
        min-height: 56px;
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
        display: block;
        background: none;
        border: none;
        padding: var(--spacing-sm);
        font-size: var(--font-size-base);
        color: var(--text-subdued);
        cursor: pointer;
        text-align: left;
    }

    .load-more:hover {
        color: var(--text-secondary);
    }

    /* Albums Grid */
    .albums-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
        gap: var(--spacing-md);
    }

    .album-card {
        background-color: var(--bg-elevated);
        border-radius: var(--radius-md);
        padding: var(--spacing-sm);
        transition: background-color var(--transition-normal), transform var(--transition-fast);
        text-align: left;
        -webkit-touch-callout: none;
    }

    .album-card:hover {
        background-color: var(--bg-surface);
    }

    .album-card:focus-visible,
    .artist-card:focus-visible,
    .playlist-card:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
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
    .link-text:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    .album-art {
        width: 100%;
        aspect-ratio: 1;
        border-radius: var(--radius-sm);
        overflow: hidden;
        margin-bottom: var(--spacing-sm);
    }

    .album-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .album-info {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
    }

    .album-name {
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        white-space: nowrap;
        flex-shrink: 0;
    }

    .album-artist {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
    }

    /* Artists Grid */
    .artists-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
        gap: var(--spacing-md);
    }

    .artist-card {
        background-color: var(--bg-elevated);
        border-radius: var(--radius-md);
        padding: var(--spacing-md);
        transition: background-color var(--transition-normal);
        text-align: center;
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: var(--spacing-sm);
        -webkit-touch-callout: none;
    }

    .artist-card:hover {
        background-color: var(--bg-surface);
    }

    .artist-avatar {
        width: 80px;
        height: 80px;
        border-radius: var(--radius-full);
        background: linear-gradient(
            135deg,
            var(--accent-primary) 0%,
            #1a1a1a 100%
        );
        display: flex;
        align-items: center;
        justify-content: center;
        box-shadow: var(--shadow-md);
    }

    .artist-initial {
        font-size: 2rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
    }

    .artist-info {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
        width: 100%;
    }

    .artist-name {
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .artist-meta {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
    }

    .truncate {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    /* Playlists Grid */
    .playlists-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
        gap: var(--spacing-md);
    }

    .playlist-card {
        background-color: var(--bg-elevated);
        border-radius: var(--radius-md);
        padding: var(--spacing-sm);
        transition: background-color var(--transition-normal);
        text-align: left;
        cursor: pointer;
        -webkit-touch-callout: none;
    }

    .playlist-card:hover {
        background-color: var(--bg-surface);
    }

    .playlist-cover {
        width: 100%;
        aspect-ratio: 1;
        border-radius: var(--radius-sm);
        overflow: hidden;
        margin-bottom: var(--spacing-sm);
    }

    .playlist-cover img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .playlist-info {
        display: flex;
        flex-direction: row;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-xs);
        width: 100%;
        min-width: 0;
    }

    .playlist-name {
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        flex: 1;
        min-width: 0;
    }

    :global(html.layout-mobile) .search-results {
        padding: var(--spacing-sm) var(--spacing-md) calc(var(--spacing-lg) + var(--bottom-chrome-inset, 0px) + var(--safe-area-bottom, 0px));
        overflow-x: hidden;
    }

    :global(html.layout-mobile) .albums-grid,
    :global(html.layout-mobile) .artists-grid,
    :global(html.layout-mobile) .playlists-grid {
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 12px;
    }

    :global(html.layout-mobile) .artist-card {
        padding: var(--spacing-sm);
    }

    :global(html.layout-mobile) .artist-avatar {
        width: 64px;
        height: 64px;
    }

    :global(html.layout-mobile) .load-more {
        min-height: 44px;
        display: inline-flex;
        align-items: center;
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
    :global(html.layout-tv) .track-album {
        display: block;
    }

    :global(html.layout-tv) .search-results {
        padding-left: max(var(--spacing-xl), var(--tv-overscan-x, 24px));
        padding-right: max(var(--spacing-xl), var(--tv-overscan-x, 24px));
    }
    .link-text {
        background: none;
        border: none;
        padding: 0;
        text-align: left;
        cursor: pointer;
        color: var(--text-secondary);
        max-width: fit-content;
    }

    .link-text:hover {
        text-decoration: underline;
        color: var(--text-primary);
    }
</style>
