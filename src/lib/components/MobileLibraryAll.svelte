<script lang="ts">
    import { _ } from "svelte-i18n";
    import Icon from "$lib/components/Icon.svelte";
    import EmptyState from "$lib/components/EmptyState.svelte";
    import {
        tracks,
        albums,
        artists,
        playlists,
        getAlbumCoverFromTracks,
        resolveAlbumArtist,
        resolveTrackCover,
    } from "$lib/stores/library";
    import { likedTrackIds } from "$lib/stores/liked";
    import { pinnedItems } from "$lib/stores/pinned";
    import { recentlyPlayed, recentPlayContexts } from "$lib/stores/activity";
    import { playlistCovers } from "$lib/stores/playlistCovers";
    import {
        artistPictureCache,
        getCachedArtistPicture,
        resolveArtistPicture,
    } from "$lib/plugins/artist-picture";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
    import { playTracks, currentTrack } from "$lib/stores/player";
    import { appSettings } from "$lib/stores/settings";
    import {
        goToTracks,
        goToAlbums,
        goToArtists,
        goToPlaylists,
        goToFolders,
        goToGenres,
        goToRadio,
        goToLikedSongs,
        goToAlbumDetail,
        goToArtistDetail,
        goToPlaylistDetail,
        goToSettings,
    } from "$lib/stores/view";
    import type { Track, Album, Playlist } from "$lib/api/tauri";

    // Resolve pinned items to real entities so nothing stale or missing is shown
    $: pinnedPlaylists = ($pinnedItems.playlists || [])
        .map((id) => $playlists.find((p) => p.id === id))
        .filter((p): p is Playlist => !!p);

    $: pinnedAlbums = ($pinnedItems.albums || [])
        .map((id) => $albums.find((a) => a.id === id))
        .filter((a): a is Album => !!a);

    $: pinnedArtists = ($pinnedItems.artists || [])
        .map((name) => $artists.find((a) => a.name === name))
        .filter((a): a is NonNullable<typeof a> => !!a);

    let requestedArtistPics = new Set<string>();

    function ensureArtistPic(name: string) {
        if (!requestedArtistPics.has(name) && !getCachedArtistPicture(name)) {
            requestedArtistPics.add(name);
            queueMicrotask(() => {
                void resolveArtistPicture(name);
            });
        }
    }

    $: pinnedArtists.forEach((a) => ensureArtistPic(a.name));
    $: recentCollections.forEach((item) => {
        if (item.type === "artist") ensureArtistPic(item.title);
    });
    $: hasPinned =
        pinnedPlaylists.length > 0 ||
        pinnedAlbums.length > 0 ||
        pinnedArtists.length > 0;

    // Resolve recent playlists, albums, and artists played in this or previous sessions
    $: recentCollections = $recentPlayContexts
        .map((ctx) => {
            if (ctx.type === "playlist" && ctx.id !== undefined) {
                const pl = $playlists.find((p) => p.id === ctx.id);
                if (!pl) return null;
                return {
                    key: `playlist:${pl.id}`,
                    type: "playlist" as const,
                    title: pl.name,
                    subtitle: $_("common.playlist"),
                    cover: $playlistCovers[pl.id] ?? pl.cover_url ?? null,
                    round: false,
                    onClick: () => goToPlaylistDetail(pl.id, pl.name),
                };
            }
            if (ctx.type === "album" && ctx.id !== undefined) {
                const alb = $albums.find((a) => a.id === ctx.id);
                if (!alb) return null;
                return {
                    key: `album:${alb.id}`,
                    type: "album" as const,
                    title: alb.name,
                    subtitle: `${$_("album.type")} · ${resolveAlbumArtist(alb, $tracks, $_("common.unknownArtist"))}`,
                    cover: getAlbumCoverFromTracks(alb.id),
                    round: false,
                    onClick: () => goToAlbumDetail(alb.id),
                };
            }
            if (ctx.type === "artist") {
                const art = $artists.find((a) => a.name === ctx.name);
                if (!art) return null;
                return {
                    key: `artist:${art.name}`,
                    type: "artist" as const,
                    title: art.name,
                    subtitle: $_("artist.type"),
                    cover: getCachedArtistPicture(art.name, $artistPictureCache),
                    round: true,
                    onClick: () => goToArtistDetail(art.name),
                };
            }
            return null;
        })
        .filter((x): x is NonNullable<typeof x> => !!x)
        .slice(0, 6);

    // Deduplicate recently played tracks and cap at 6 rows
    $: recentTracks = (() => {
        const seen = new Set<number>();
        const out: Track[] = [];
        for (const t of $recentlyPlayed) {
            if (!seen.has(t.id)) {
                seen.add(t.id);
                out.push(t);
                if (out.length >= 6) break;
            }
        }
        return out;
    })();

    $: hasRecentSection = recentCollections.length > 0 || recentTracks.length > 0;

    $: isEmptyLibrary = $tracks.length === 0 && $playlists.length === 0;

    function playRecentAt(index: number) {
        if (recentTracks.length === 0) return;
        playTracks(recentTracks, index);
    }
</script>

<div class="library-all">
    {#if isEmptyLibrary}
        <EmptyState
            icon="music"
            title={$_("trackList.noTracksFound")}
            description={$_("trackList.addFolderToGetStarted")}
            actionLabel={$_("settings.addFolder", { default: "Add Music Folder" })}
            onAction={() => goToSettings()}
        />
    {:else}
        <section class="lib-section">
            <button
                type="button"
                class="collection-row liked-row"
                on:click={goToLikedSongs}
            >
                <span class="row-thumb liked-thumb" aria-hidden="true">
                    <Icon name="heart-filled" size={22} />
                </span>
                <span class="row-meta">
                    <span class="row-title">{$_("sidebar.likedSongs")}</span>
                    <span class="row-sub">
                        {$likedTrackIds.size} {$likedTrackIds.size === 1 ? $_("common.song", { default: "song" }) : $_("common.songs", { default: "songs" })}
                    </span>
                </span>
                <Icon name="chevron-right" size={18} className="row-chevron" />
            </button>

            {#if hasPinned}
                {#each pinnedPlaylists as playlist (playlist.id)}
                    {@const cover = $playlistCovers[playlist.id] ?? playlist.cover_url}
                    <button
                        type="button"
                        class="collection-row"
                        on:click={() => goToPlaylistDetail(playlist.id, playlist.name)}
                    >
                        <span class="row-thumb">
                            {#if cover && !$failedImageUrls.has(cover)}
                                <img
                                    src={cover}
                                    alt={playlist.name}
                                    loading="lazy" decoding="async"
                                    on:load={() => clearImageFailed(cover)}
                                    on:error={() => markImageFailed(cover)}
                                />
                            {:else}
                                <Icon name="list-music" size={20} />
                            {/if}
                        </span>
                        <span class="row-meta">
                            <span class="row-title">{playlist.name}</span>
                            <span class="row-sub">
                                <Icon name="pin" size={11} /> {$_("common.playlist")}
                            </span>
                        </span>
                        <Icon name="chevron-right" size={18} className="row-chevron" />
                    </button>
                {/each}

                {#each pinnedAlbums as album (album.id)}
                    {@const cover = getAlbumCoverFromTracks(album.id)}
                    <button
                        type="button"
                        class="collection-row"
                        on:click={() => goToAlbumDetail(album.id)}
                    >
                        <span class="row-thumb">
                            {#if cover && !$failedImageUrls.has(cover)}
                                <img
                                    src={cover}
                                    alt={album.name}
                                    loading="lazy" decoding="async"
                                    on:load={() => clearImageFailed(cover)}
                                    on:error={() => markImageFailed(cover)}
                                />
                            {:else}
                                <Icon name="disc" size={20} />
                            {/if}
                        </span>
                        <span class="row-meta">
                            <span class="row-title">{album.name}</span>
                            <span class="row-sub">
                                <Icon name="pin" size={11} /> {resolveAlbumArtist(album, $tracks, $_("common.unknownArtist"))}
                            </span>
                        </span>
                        <Icon name="chevron-right" size={18} className="row-chevron" />
                    </button>
                {/each}

                {#each pinnedArtists as artist, i (`${artist.name}-${i}`)}
                    {@const artistPic = getCachedArtistPicture(artist.name, $artistPictureCache)}
                    <button
                        type="button"
                        class="collection-row"
                        on:click={() => goToArtistDetail(artist.name)}
                    >
                        <span class="row-thumb round">
                            {#if artistPic && !$failedImageUrls.has(artistPic)}
                                <img
                                    src={artistPic}
                                    alt={artist.name}
                                    loading="lazy" decoding="async"
                                    on:error={() => markImageFailed(artistPic)}
                                />
                            {:else}
                                <span class="artist-initial">{artist.name.charAt(0).toUpperCase()}</span>
                            {/if}
                        </span>
                        <span class="row-meta">
                            <span class="row-title">{artist.name}</span>
                            <span class="row-sub">
                                <Icon name="pin" size={11} /> {$_("artist.type")}
                            </span>
                        </span>
                        <Icon name="chevron-right" size={18} className="row-chevron" />
                    </button>
                {/each}
            {/if}
        </section>

        {#if hasRecentSection}
            <section class="lib-section">
                <div class="section-header">
                    <h2>{$_("home.recentlyPlayed", { default: "Recently Played" })}</h2>
                    <button type="button" class="section-link" on:click={goToTracks}>
                        {$_("common.seeAll", { default: "See all" })}
                    </button>
                </div>
                <div class="recent-list">
                    {#each recentCollections as item (item.key)}
                        <button
                            type="button"
                            class="collection-row"
                            on:click={item.onClick}
                        >
                            <span class="row-thumb" class:round={item.round}>
                                {#if item.cover && !$failedImageUrls.has(item.cover)}
                                    <img
                                        src={item.cover}
                                        alt={item.title}
                                        loading="lazy" decoding="async"
                                        on:error={() => markImageFailed(item.cover)}
                                    />
                                {:else if item.type === "artist"}
                                    <span class="artist-initial">{item.title.charAt(0).toUpperCase()}</span>
                                {:else if item.type === "playlist"}
                                    <Icon name="list-music" size={20} />
                                {:else}
                                    <Icon name="disc" size={20} />
                                {/if}
                            </span>
                            <span class="row-meta">
                                <span class="row-title">{item.title}</span>
                                <span class="row-sub">{item.subtitle}</span>
                            </span>
                            <Icon name="chevron-right" size={18} className="row-chevron" />
                        </button>
                    {/each}
                    {#each recentTracks as track, i (`${track.id}-${i}`)}
                        {@const cover = resolveTrackCover(track)}
                        <button
                            type="button"
                            class="collection-row"
                            class:active={$currentTrack?.id === track.id}
                            on:click={() => playRecentAt(i)}
                        >
                            <span class="row-thumb">
                                {#if cover && !$failedImageUrls.has(cover)}
                                    <img
                                        src={cover}
                                        alt={track.title}
                                        loading="lazy" decoding="async"
                                        on:load={() => clearImageFailed(cover)}
                                        on:error={() => markImageFailed(cover)}
                                    />
                                {:else}
                                    <Icon name="music" size={20} />
                                {/if}
                            </span>
                            <span class="row-meta">
                                <span class="row-title">{track.title || $_("player.unknownTitle")}</span>
                                <span class="row-sub">{track.artist || $_("common.unknownArtist")}</span>
                            </span>
                        </button>
                    {/each}
                </div>
            </section>
        {/if}

        <section class="lib-section">
            <div class="section-header">
                <h2>{$_("sidebar.library")}</h2>
            </div>
            <button type="button" class="collection-row" on:click={goToTracks}>
                <span class="row-thumb" aria-hidden="true"><Icon name="music" size={20} /></span>
                <span class="row-meta">
                    <span class="row-title">{$_("sidebar.allTracks")}</span>
                    <span class="row-sub">{$tracks.length}</span>
                </span>
                <Icon name="chevron-right" size={18} className="row-chevron" />
            </button>
            <button type="button" class="collection-row" on:click={goToAlbums}>
                <span class="row-thumb" aria-hidden="true"><Icon name="disc" size={20} /></span>
                <span class="row-meta">
                    <span class="row-title">{$_("sidebar.albums")}</span>
                    <span class="row-sub">{$albums.length}</span>
                </span>
                <Icon name="chevron-right" size={18} className="row-chevron" />
            </button>
            <button type="button" class="collection-row" on:click={goToArtists}>
                <span class="row-thumb" aria-hidden="true"><Icon name="users" size={20} /></span>
                <span class="row-meta">
                    <span class="row-title">{$_("sidebar.artists")}</span>
                    <span class="row-sub">{$artists.length}</span>
                </span>
                <Icon name="chevron-right" size={18} className="row-chevron" />
            </button>
            <button type="button" class="collection-row" on:click={goToPlaylists}>
                <span class="row-thumb" aria-hidden="true"><Icon name="list-music" size={20} /></span>
                <span class="row-meta">
                    <span class="row-title">{$_("sidebar.playlists")}</span>
                    <span class="row-sub">{$playlists.length}</span>
                </span>
                <Icon name="chevron-right" size={18} className="row-chevron" />
            </button>
            <button type="button" class="collection-row" on:click={goToFolders}>
                <span class="row-thumb" aria-hidden="true"><Icon name="folder" size={20} /></span>
                <span class="row-meta">
                    <span class="row-title">Folders</span>
                    <span class="row-sub">Browse directory hierarchy</span>
                </span>
                <Icon name="chevron-right" size={18} className="row-chevron" />
            </button>
            <button type="button" class="collection-row" on:click={goToGenres}>
                <span class="row-thumb" aria-hidden="true"><Icon name="tag" size={20} /></span>
                <span class="row-meta">
                    <span class="row-title">Genres &amp; Years</span>
                    <span class="row-sub">Browse by tag &amp; release year</span>
                </span>
                <Icon name="chevron-right" size={18} className="row-chevron" />
            </button>
            {#if $appSettings.radioEnabled}
            <button type="button" class="collection-row" on:click={goToRadio}>
                <span class="row-thumb" aria-hidden="true"><Icon name="radio" size={20} /></span>
                <span class="row-meta">
                    <span class="row-title">Internet Radio</span>
                    <span class="row-sub">Live stations directory</span>
                </span>
                <Icon name="chevron-right" size={18} className="row-chevron" />
            </button>
            {/if}
        </section>
    {/if}
</div>

<style>
    .library-all {
        height: 100%;
        overflow-y: auto;
        overflow-x: hidden;
        -webkit-overflow-scrolling: touch;
        padding: var(--spacing-sm) var(--spacing-md) var(--spacing-lg);
        display: flex;
        flex-direction: column;
        gap: var(--spacing-md);
    }

    .lib-section {
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .section-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: var(--spacing-xs) 2px;
    }

    .section-header h2 {
        margin: 0;
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
    }

    .section-link {
        min-height: 44px;
        padding: 0 8px;
        background: none;
        border: none;
        color: var(--accent-primary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
    }

    .recent-list {
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .collection-row {
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
        width: 100%;
        min-height: 56px;
        padding: 6px 8px;
        border: none;
        border-radius: var(--radius-md);
        background: transparent;
        color: var(--text-primary);
        text-align: left;
        cursor: pointer;
        transition: background-color var(--transition-fast);
        -webkit-tap-highlight-color: transparent;
    }

    .collection-row:active {
        background-color: var(--surface-subtle-hover);
    }

    .collection-row.active .row-title {
        color: var(--accent-primary);
    }

    .row-thumb {
        width: 48px;
        height: 48px;
        border-radius: var(--radius-sm);
        background-color: var(--bg-elevated);
        color: var(--text-secondary);
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
        overflow: hidden;
    }

    .row-thumb.round {
        border-radius: var(--radius-full);
    }

    .row-thumb img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .liked-thumb {
        background: linear-gradient(135deg, var(--accent-primary) 0%, color-mix(in srgb, var(--accent-primary) 55%, #121212) 100%);
        color: var(--text-on-accent, #ffffff);
    }

    .artist-initial {
        font-size: 1.125rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
    }

    .row-meta {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .row-title {
        font-size: 0.9375rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .row-sub {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    :global(.row-chevron) {
        color: var(--text-subdued);
        flex-shrink: 0;
    }
</style>
