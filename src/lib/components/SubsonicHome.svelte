<script lang="ts">
    import { onMount, onDestroy } from "svelte";
    import { _ } from "svelte-i18n";
    import Icon from "$lib/components/Icon.svelte";
    import MediaCard from "$lib/components/MediaCard.svelte";
    import TrackList from "$lib/components/track-list/TrackList.svelte";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
    import {
        subsonicConfig,
        subsonicConnected,
        subsonicSyncing,
        subsonicSyncProgress,
        subsonicCoverCache,
        subsonicPlaylistMappings,
        librarySourceFilter,
        syncSubsonicLibrary,
        subsonicGetAlbumList,
        subsonicGetAlbum,
        subsonicGetRandomSongs,
        subsonicSearch,
        resolveSubsonicCoverUri,
        type SubsonicAlbumSummary,
        type SubsonicArtist,
        type SubsonicSong,
    } from "$lib/stores/subsonic";
    import { subsonicSongToTrack } from "$lib/services/subsonic-track-mapper";
    import {
        tracks as libraryTracks,
        albums as libraryAlbums,
        playlists as libraryPlaylists,
        playlistTrackCounts,
        getAlbumCoverFromTracks,
    } from "$lib/stores/library";
    import { playTracks, currentTrack, isPlaying, togglePlay } from "$lib/stores/player";
    import {
        goToTracks,
        goToAlbums,
        goToArtists,
        goToPlaylists,
        goToAlbumDetail,
        goToArtistDetail,
        goToPlaylistDetail,
        goToSettings,
        goToSubsonicAlbum,
        goToSubsonicArtist,
        activeHeroKey,
    } from "$lib/stores/view";
    import type { Track, Album } from "$lib/api/tauri";

    type HubTab = "discover" | "mix" | "search";
    let activeTab: HubTab = "discover";

    let recentAlbums: SubsonicAlbumSummary[] = [];
    let frequentAlbums: SubsonicAlbumSummary[] = [];
    let newestAlbums: SubsonicAlbumSummary[] = [];
    let loadingDiscover = true;
    let discoverError = "";

    let mixTracks: Track[] = [];
    let mixLoading = false;

    let searchInput = "";
    let searchArtists: SubsonicArtist[] = [];
    let searchTracks: Track[] = [];
    let searchLoading = false;
    let searchTimer: ReturnType<typeof setTimeout> | null = null;

    $: subsonicTracksCount = $libraryTracks.filter((t) => t.source_type === "subsonic").length;
    $: serverHostLabel = (() => {
        try {
            return new URL($subsonicConfig.url).host;
        } catch {
            return $subsonicConfig.url || "Subsonic";
        }
    })();

    $: syncedByExternalId = (() => {
        const map = new Map<string, Track>();
        for (const t of $libraryTracks) {
            if (t.source_type === "subsonic" && t.external_id) {
                map.set(t.external_id, t);
            }
        }
        return map;
    })();

    $: syncedAlbumsByKey = (() => {
        const map = new Map<string, Album>();
        for (const a of $libraryAlbums) {
            const nameKey = a.name.trim().toLowerCase();
            if (!map.has(nameKey)) map.set(nameKey, a);
        }
        return map;
    })();

    $: serverPlaylists = $libraryPlaylists.filter((p) => $subsonicPlaylistMappings.has(p.id));

    $: lastSyncedLabel = (() => {
        const raw = $subsonicConfig.last_sync_at;
        if (!raw) return "Not synced yet";
        const d = new Date(raw);
        if (Number.isNaN(d.getTime())) return "Synced";
        return `Synced ${d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
    })();

    onMount(() => {
        if ($subsonicConnected) {
            void loadDiscover();
        } else {
            loadingDiscover = false;
        }
    });

    onDestroy(() => {
        if (searchTimer) clearTimeout(searchTimer);
    });

    function mapSong(song: SubsonicSong): Track {
        const synced = syncedByExternalId.get(song.id);
        if (synced) return synced;
        const cov = song.cover_art ? `subsonic-cover://${song.cover_art}` : null;
        return subsonicSongToTrack(song, `subsonic://${song.id}`, cov);
    }

    function getSummaryCover(alb: SubsonicAlbumSummary, cacheMap: Map<string, string>): string | null {
        const synced = syncedAlbumsByKey.get(alb.name.trim().toLowerCase());
        if (synced) {
            const diskCover = getAlbumCoverFromTracks(synced.id);
            if (diskCover) return diskCover;
        }
        if (!alb.cover_art) return null;
        const uri = `subsonic-cover://${alb.cover_art}`;
        return cacheMap.get(uri) ?? resolveSubsonicCoverUri(uri, synced?.id ?? null);
    }

    function getPlaylistThumb(coverUrl: string | null | undefined, cacheMap: Map<string, string>): string | null {
        if (!coverUrl) return null;
        if (coverUrl.startsWith("subsonic-cover://")) {
            return cacheMap.get(coverUrl) ?? resolveSubsonicCoverUri(coverUrl);
        }
        return coverUrl;
    }

    async function loadDiscover() {
        loadingDiscover = true;
        discoverError = "";
        try {
            const [rec, freq, newst] = await Promise.all([
                subsonicGetAlbumList("recent", 12),
                subsonicGetAlbumList("frequent", 12),
                subsonicGetAlbumList("newest", 12),
            ]);
            recentAlbums = rec;
            frequentAlbums = freq;
            newestAlbums = newst;
        } catch (err) {
            discoverError = err instanceof Error ? err.message : String(err);
        } finally {
            loadingDiscover = false;
        }
    }

    async function loadRadioMix() {
        activeTab = "mix";
        if (mixLoading) return;
        mixLoading = true;
        try {
            const raw = await subsonicGetRandomSongs(40);
            mixTracks = raw.map(mapSong);
        } catch (err) {
            discoverError = err instanceof Error ? err.message : String(err);
        } finally {
            mixLoading = false;
        }
    }

    function handleSearchInput() {
        if (searchTimer) clearTimeout(searchTimer);
        const q = searchInput.trim();
        if (!q) {
            searchArtists = [];
            searchTracks = [];
            return;
        }
        activeTab = "search";
        searchTimer = setTimeout(() => void runServerSearch(q), 260);
    }

    async function runServerSearch(q: string) {
        searchLoading = true;
        try {
            const res = await subsonicSearch(q, 35);
            searchArtists = res.artists ?? [];
            searchTracks = (res.songs ?? []).map(mapSong);
        } catch (err) {
            console.warn("[SubsonicHome] Search failed:", err);
        } finally {
            searchLoading = false;
        }
    }

    function openAlbum(alb: SubsonicAlbumSummary) {
        const synced = syncedAlbumsByKey.get(alb.name.trim().toLowerCase());
        if (synced) {
            activeHeroKey.set(`album:${synced.id}`);
            goToAlbumDetail(synced.id);
        } else {
            activeHeroKey.set(`subsonic-album:${alb.id}`);
            goToSubsonicAlbum(alb.id, alb.name);
        }
    }

    async function playServerAlbum(alb: SubsonicAlbumSummary) {
        try {
            const full = await subsonicGetAlbum(alb.id);
            const list = (full.songs ?? []).map(mapSong);
            if (list.length > 0) {
                playTracks(list, 0);
            }
        } catch (err) {
            console.warn("[SubsonicHome] Failed to play album:", err);
        }
    }

    function openArtist(artist: SubsonicArtist) {
        goToArtistDetail(artist.name);
        void goToSubsonicArtist;
    }

    function jumpToNativeView(target: "tracks" | "albums" | "artists" | "playlists") {
        librarySourceFilter.set("subsonic");
        if (target === "tracks") goToTracks();
        else if (target === "albums") goToAlbums();
        else if (target === "artists") goToArtists();
        else goToPlaylists();
    }

    async function handleManualSync() {
        await syncSubsonicLibrary();
        if (activeTab === "discover") {
            void loadDiscover();
        }
    }
</script>

<div class="subsonic-hub">
    <!-- Hub Header -->
    <header class="hub-header">
        <div class="hub-title-block">
            <div class="server-pill">
                <span class="status-dot" class:online={$subsonicConnected}></span>
                <span>{serverHostLabel}</span>
            </div>
            <h1>{$_("sidebar.subsonic", { default: "Subsonic" })}</h1>
            <p class="hub-subtitle">
                {subsonicTracksCount.toLocaleString()} tracks synced · {lastSyncedLabel}
            </p>
        </div>

        <div class="hub-actions">
            <button
                type="button"
                class="hub-btn primary"
                disabled={$subsonicSyncing || !$subsonicConnected}
                on:click={handleManualSync}
            >
                <span class:spin={$subsonicSyncing}>
                    <Icon name="refresh-cw" size={15} />
                </span>
                <span>
                    {#if $subsonicSyncing && $subsonicSyncProgress}
                        Syncing {$subsonicSyncProgress.done}{$subsonicSyncProgress.total ? `/${$subsonicSyncProgress.total}` : ""}
                    {:else if $subsonicSyncing}
                        Syncing…
                    {:else}
                        Sync Library
                    {/if}
                </span>
            </button>
            <button type="button" class="hub-btn" on:click={goToSettings} aria-label="Subsonic settings">
                <Icon name="settings" size={16} />
            </button>
        </div>
    </header>

    <!-- Native Library Quick-Jump Bar + Server Tabs -->
    <div class="hub-toolbar">
        <div class="hub-tabs" role="tablist">
            <button
                type="button"
                role="tab"
                class="hub-tab"
                class:active={activeTab === "discover"}
                aria-selected={activeTab === "discover"}
                on:click={() => (activeTab = "discover")}
            >
                <Icon name="compass" size={15} />
                <span>Highlights</span>
            </button>
            <button
                type="button"
                role="tab"
                class="hub-tab"
                class:active={activeTab === "mix"}
                aria-selected={activeTab === "mix"}
                on:click={loadRadioMix}
            >
                <Icon name="shuffle" size={15} />
                <span>Server Mix</span>
            </button>
            <button
                type="button"
                role="tab"
                class="hub-tab"
                class:active={activeTab === "search"}
                aria-selected={activeTab === "search"}
                on:click={() => (activeTab = "search")}
            >
                <Icon name="search" size={15} />
                <span>Server Search</span>
            </button>
        </div>

        <div class="native-jump-row">
            <button type="button" class="jump-chip" on:click={() => jumpToNativeView("tracks")}>
                <Icon name="music" size={13} />
                <span>All Songs</span>
            </button>
            <button type="button" class="jump-chip" on:click={() => jumpToNativeView("albums")}>
                <Icon name="disc" size={13} />
                <span>Albums</span>
            </button>
            <button type="button" class="jump-chip" on:click={() => jumpToNativeView("artists")}>
                <Icon name="user" size={13} />
                <span>Artists</span>
            </button>
            <button type="button" class="jump-chip" on:click={() => jumpToNativeView("playlists")}>
                <Icon name="list-music" size={13} />
                <span>Playlists</span>
            </button>
        </div>
    </div>

    <!-- Main Scroll Content -->
    <div class="hub-content">
        {#if !$subsonicConnected}
            <div class="hub-empty">
                <Icon name="server" size={36} />
                <p>Subsonic is not connected. Configure your server in Settings.</p>
                <button type="button" class="hub-btn primary" on:click={goToSettings}>
                    Open Settings
                </button>
            </div>
        {:else if activeTab === "discover"}
            {#if discoverError}
                <div class="hub-error">
                    <Icon name="alert-circle" size={16} />
                    <span>{discoverError}</span>
                </div>
            {/if}

            {#if serverPlaylists.length > 0}
                <section class="hub-section">
                    <div class="section-head">
                        <h2>Server Playlists</h2>
                        <button type="button" class="text-link" on:click={() => jumpToNativeView("playlists")}>
                            See all
                        </button>
                    </div>
                    <div class="shelf-row">
                        {#each serverPlaylists as pl, i (`${pl.id}-${i}`)}
                            {@const thumb = getPlaylistThumb(pl.cover_url, $subsonicCoverCache)}
                            {@const count = $playlistTrackCounts[pl.id] ?? 0}
                            <div class="shelf-card">
                                <MediaCard
                                    primaryText={pl.name}
                                    secondaryText={`${count} ${count === 1 ? "track" : "tracks"}`}
                                    on:click={() => goToPlaylistDetail(pl.id, pl.name)}
                                    on:play={() => goToPlaylistDetail(pl.id, pl.name)}
                                >
                                    <svelte:fragment slot="cover">
                                        {#if thumb && !$failedImageUrls.has(thumb)}
                                            <img
                                                src={thumb}
                                                alt={pl.name}
                                                loading="lazy"
                                                decoding="async"
                                                on:load={() => clearImageFailed(thumb)}
                                                on:error={() => markImageFailed(thumb)}
                                            />
                                        {:else}
                                            <div class="card-placeholder">
                                                <Icon name="list-music" size={38} />
                                            </div>
                                        {/if}
                                    </svelte:fragment>
                                </MediaCard>
                            </div>
                        {/each}
                    </div>
                </section>
            {/if}

            {#each [
                { title: "Recently Played", items: recentAlbums },
                { title: "Most Played", items: frequentAlbums },
                { title: "Newly Added", items: newestAlbums },
            ] as shelf (shelf.title)}
                {#if loadingDiscover && shelf.items.length === 0}
                    <section class="hub-section">
                        <div class="section-head">
                            <h2>{shelf.title}</h2>
                        </div>
                        <div class="loading-row">Loading…</div>
                    </section>
                {:else if shelf.items.length > 0}
                    <section class="hub-section">
                        <div class="section-head">
                            <h2>{shelf.title}</h2>
                        </div>
                        <div class="shelf-row">
                            {#each shelf.items as alb, i (`${alb.id}-${i}`)}
                                {@const cover = getSummaryCover(alb, $subsonicCoverCache)}
                                {@const matchesCurrent = !!$currentTrack?.album && $currentTrack.album.trim().toLowerCase() === alb.name.trim().toLowerCase()}
                                <div class="shelf-card">
                                    <MediaCard
                                        isNowPlaying={matchesCurrent && $isPlaying}
                                        isPaused={matchesCurrent && !$isPlaying}
                                        primaryText={alb.name}
                                        secondaryText={alb.artist || $_("common.unknownArtist")}
                                        on:click={() => openAlbum(alb)}
                                        on:play={() => playServerAlbum(alb)}
                                        on:pause={togglePlay}
                                    >
                                        <svelte:fragment slot="cover">
                                            {#if cover && !$failedImageUrls.has(cover)}
                                                <img
                                                    src={cover}
                                                    alt={alb.name}
                                                    loading="lazy"
                                                    decoding="async"
                                                    on:load={() => clearImageFailed(cover)}
                                                    on:error={() => markImageFailed(cover)}
                                                />
                                            {:else}
                                                <div class="card-placeholder">
                                                    <Icon name="disc" size={38} />
                                                </div>
                                            {/if}
                                        </svelte:fragment>
                                    </MediaCard>
                                </div>
                            {/each}
                        </div>
                    </section>
                {/if}
            {/each}
        {:else if activeTab === "mix"}
            <div class="mix-header">
                <div class="mix-meta">
                    <h2>Instant Server Mix</h2>
                    <p>40 shuffled songs straight from your Subsonic library</p>
                </div>
                <div class="mix-actions">
                    <button
                        type="button"
                        class="hub-btn primary"
                        disabled={mixTracks.length === 0}
                        on:click={() => playTracks(mixTracks, 0)}
                    >
                        <Icon name="play" size={14} />
                        <span>Play Mix</span>
                    </button>
                    <button type="button" class="hub-btn" on:click={loadRadioMix} aria-label="New mix">
                        <Icon name="refresh-cw" size={14} />
                    </button>
                </div>
            </div>
            {#if mixLoading}
                <div class="loading-row">Building mix…</div>
            {:else if mixTracks.length === 0}
                <div class="hub-empty">No random tracks returned by server.</div>
            {:else}
                <div class="tracklist-wrap">
                    <TrackList tracks={mixTracks} showAlbum={true} scrollKey="subsonic-mix" sortKey="subsonic-mix" hiddenSortFields={['date_added']} />
                </div>
            {/if}
        {:else if activeTab === "search"}
            <div class="server-search-bar">
                <Icon name="search" size={16} />
                <input
                    type="search"
                    placeholder="Search Subsonic artists & songs…"
                    bind:value={searchInput}
                    on:input={handleSearchInput}
                />
            </div>

            {#if searchLoading}
                <div class="loading-row">Searching server…</div>
            {:else if !searchInput.trim()}
                <div class="hub-empty">
                    <Icon name="search" size={32} />
                    <p>Search directly on your Subsonic server, or use Audion's global search bar for synced tracks.</p>
                </div>
            {:else}
                {#if searchArtists.length > 0}
                    <section class="hub-section">
                        <div class="section-head">
                            <h2>Artists</h2>
                        </div>
                        <div class="artist-chip-row">
                            {#each searchArtists as art, i (`${art.id}-${i}`)}
                                <button
                                    type="button"
                                    class="artist-chip"
                                    on:click={() => openArtist(art)}
                                >
                                    <Icon name="user" size={14} />
                                    <span>{art.name}</span>
                                </button>
                            {/each}
                        </div>
                    </section>
                {/if}
                {#if searchTracks.length > 0}
                    <div class="tracklist-wrap">
                        <TrackList tracks={searchTracks} showAlbum={true} scrollKey="subsonic-search" sortKey="subsonic-search" persistSort={false} hiddenSortFields={['date_added']} />
                    </div>
                {:else if searchArtists.length === 0}
                    <div class="hub-empty">No matching items on Subsonic server.</div>
                {/if}
            {/if}
        {/if}
    </div>
</div>

<style>
    .subsonic-hub {
        display: flex;
        flex-direction: column;
        height: 100%;
        min-height: 0;
        background: var(--bg-base, var(--bg-primary));
        color: var(--text-primary);
    }

    .hub-header {
        display: flex;
        align-items: flex-end;
        justify-content: space-between;
        gap: 16px;
        padding: 20px 20px 14px;
        flex-wrap: wrap;
        background: linear-gradient(
            to bottom,
            color-mix(in srgb, var(--accent-primary) 10%, var(--bg-elevated)),
            var(--bg-base, var(--bg-primary))
        );
    }

    .hub-title-block h1 {
        margin: 4px 0 2px;
        font-size: 1.75rem;
        font-weight: 800;
        letter-spacing: -0.02em;
    }

    .server-pill {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        font-size: 0.72rem;
        font-weight: 700;
        text-transform: uppercase;
        letter-spacing: 0.05em;
        color: var(--text-secondary);
    }

    .status-dot {
        width: 7px;
        height: 7px;
        border-radius: 50%;
        background: var(--text-subdued);
    }

    .status-dot.online {
        background: var(--accent-primary);
        box-shadow: 0 0 8px color-mix(in srgb, var(--accent-primary) 60%, transparent);
    }

    .hub-subtitle {
        margin: 0;
        font-size: 0.82rem;
        color: var(--text-secondary);
    }

    .hub-actions {
        display: flex;
        align-items: center;
        gap: 8px;
    }

    .hub-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 7px;
        min-height: 36px;
        padding: 0 14px;
        border-radius: var(--radius-full);
        border: 1px solid var(--border-color);
        background: var(--bg-elevated);
        color: var(--text-primary);
        font-size: 0.82rem;
        font-weight: 600;
        cursor: pointer;
        transition: filter 0.15s ease, background-color 0.15s ease;
    }

    .hub-btn:hover:not(:disabled) {
        background: var(--surface-subtle-hover, var(--bg-highlight));
    }

    .hub-btn.primary {
        background: var(--accent-primary);
        color: var(--text-on-accent, #000000);
        border-color: transparent;
    }

    .hub-btn:disabled {
        opacity: 0.55;
        cursor: default;
    }

    .spin {
        display: inline-flex;
        animation: spinIcon 1s linear infinite;
    }

    @keyframes spinIcon {
        to {
            transform: rotate(360deg);
        }
    }

    .hub-toolbar {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        padding: 0 20px 12px;
        border-bottom: 1px solid var(--border-color);
        flex-wrap: wrap;
        flex-shrink: 0;
    }

    .hub-tabs {
        display: flex;
        align-items: center;
        gap: 6px;
    }

    .hub-tab {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        min-height: 36px;
        padding: 6px 14px;
        border-radius: var(--radius-full);
        border: none;
        background: transparent;
        color: var(--text-secondary);
        font-size: 0.84rem;
        font-weight: 600;
        cursor: pointer;
    }

    .hub-tab:hover {
        color: var(--text-primary);
    }

    .hub-tab.active {
        background: var(--bg-highlight, var(--bg-elevated));
        color: var(--text-primary);
    }

    .native-jump-row {
        display: flex;
        align-items: center;
        gap: 6px;
        flex-wrap: wrap;
    }

    .jump-chip {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        min-height: 30px;
        padding: 4px 10px;
        border-radius: var(--radius-full);
        border: 1px solid var(--border-color);
        background: transparent;
        color: var(--text-secondary);
        font-size: 0.76rem;
        font-weight: 600;
        cursor: pointer;
    }

    .jump-chip:hover {
        color: var(--text-primary);
        border-color: var(--accent-primary);
    }

    .hub-content {
        flex: 1;
        min-height: 0;
        overflow-y: auto;
        padding: 16px 20px 24px;
        display: flex;
        flex-direction: column;
        gap: 22px;
    }

    .hub-section {
        display: flex;
        flex-direction: column;
        gap: 10px;
    }

    .section-head {
        display: flex;
        align-items: center;
        justify-content: space-between;
    }

    .section-head h2 {
        margin: 0;
        font-size: 1.08rem;
        font-weight: 700;
    }

    .text-link {
        background: none;
        border: none;
        color: var(--accent-primary);
        font-size: 0.8rem;
        font-weight: 600;
        cursor: pointer;
    }

    .shelf-row {
        display: flex;
        gap: 14px;
        overflow-x: auto;
        padding-bottom: 6px;
        scrollbar-width: thin;
    }

    .shelf-card {
        flex: 0 0 162px;
        width: 162px;
    }

    .card-placeholder {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        background: linear-gradient(135deg, var(--bg-surface) 0%, var(--bg-highlight) 100%);
    }

    .mix-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        flex-wrap: wrap;
    }

    .mix-meta h2 {
        margin: 0 0 2px;
        font-size: 1.08rem;
    }

    .mix-meta p {
        margin: 0;
        font-size: 0.8rem;
        color: var(--text-secondary);
    }

    .mix-actions {
        display: flex;
        align-items: center;
        gap: 8px;
    }

    .tracklist-wrap {
        flex: 1;
        min-height: 320px;
        display: flex;
        flex-direction: column;
    }

    .server-search-bar {
        display: flex;
        align-items: center;
        gap: 10px;
        padding: 0 14px;
        min-height: 44px;
        border-radius: 12px;
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        flex-shrink: 0;
    }

    .server-search-bar input {
        flex: 1;
        min-width: 0;
        border: none;
        background: transparent;
        color: var(--text-primary);
        font-size: 0.92rem;
        outline: none;
    }

    .artist-chip-row {
        display: flex;
        flex-wrap: wrap;
        gap: 8px;
    }

    .artist-chip {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        min-height: 36px;
        padding: 6px 12px;
        border-radius: var(--radius-full);
        border: 1px solid var(--border-color);
        background: var(--bg-elevated);
        color: var(--text-primary);
        font-size: 0.82rem;
        font-weight: 600;
        cursor: pointer;
    }

    .hub-error {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 10px 14px;
        border-radius: 10px;
        background: color-mix(in srgb, #ff6b6b 14%, transparent);
        color: #ff6b6b;
        font-size: 0.84rem;
    }

    .loading-row,
    .hub-empty {
        padding: 28px 16px;
        text-align: center;
        color: var(--text-secondary);
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 10px;
        font-size: 0.88rem;
    }

    :global(html.layout-mobile) .hub-header,
    :global(html.layout-mobile) .hub-toolbar,
    :global(html.layout-mobile) .hub-content {
        padding-left: 14px;
        padding-right: 14px;
    }

    :global(html.layout-mobile) .hub-toolbar {
        flex-wrap: nowrap;
        overflow-x: auto;
        scrollbar-width: none;
        -webkit-overflow-scrolling: touch;
    }
    :global(html.layout-mobile) .hub-toolbar::-webkit-scrollbar {
        display: none;
    }

    :global(html.layout-mobile) .hub-btn,
    :global(html.layout-mobile) .hub-tab,
    :global(html.layout-mobile) .jump-chip,
    :global(html.layout-mobile) .artist-chip {
        min-height: 44px;
    }

    :global(html.layout-mobile) .shelf-card {
        flex: 0 0 144px;
        width: 144px;
    }
</style>
