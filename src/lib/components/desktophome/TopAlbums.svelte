<script lang="ts">
    import type { Album } from "$lib/api/tauri";
    import type { AlbumWithCount } from "$lib/api/tauri";
    import { playTracks, togglePlay } from "$lib/stores/player";
    import { getTracksByAlbum } from "$lib/api/tauri";
    import { contextMenu } from "$lib/stores/ui";
    import { buildAlbumContextMenu } from "$lib/menus/contextMenus";
    import { getAlbumCoverFromTracks } from "$lib/stores/library";
    import { goToArtistDetail, goToAlbumDetail } from "$lib/stores/view";
    import ArtistLinks from "$lib/components/ArtistLinks.svelte";
    import MarqueeText from "$lib/components/MarqueeText.svelte";
    import Icon from "$lib/components/Icon.svelte";
    import { failedImageUrls, markImageFailed } from "$lib/utils/imageRetry";
    import { _ } from "svelte-i18n";

    export let topAlbums: AlbumWithCount[];
    export let playingAlbumId: number | null;
    export let pausedAlbumId: number | null;
    export let playing: boolean;

    let hoveredAlbumId: number | null = null;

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

    function albumContextMenu(album: Album, e: MouseEvent) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildAlbumContextMenu({
                album,
                showGoToArtist: true,
                showPin: false,
                showChangeArtwork: false,
                surface: "home",
                onPlay: playAlbum,
                t: $_,
            }),
        });
    }

    function handleContainerClick(e: MouseEvent, callback: () => void) {
        if (
            (e.target as HTMLElement).closest(".link") ||
            (e.target as HTMLElement).closest("button")
        ) return;
        callback();
    }

    function handleKeyActivate(e: KeyboardEvent, action: () => void) {
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            action();
        }
    }
</script>

<section class="home-section">
    <h2 class="section-title">{$_('home.mostPlayedAlbums')}</h2>
    <div class="top-tracks-list">
        {#each topAlbums.slice(0, 10) as { album, play_count }, i}
            {@const isNowPlaying = playingAlbumId === album.id && playing}
            {@const isPaused = pausedAlbumId === album.id}
            <div
                class="top-track-row"
                class:now-playing={isNowPlaying}
                class:paused={isPaused}
                role="button"
                tabindex="0"
                on:click={(e) => handleContainerClick(e, () => goToAlbumDetail(album.id))}
                on:keydown={(e) => handleKeyActivate(e, () => goToAlbumDetail(album.id))}
                on:contextmenu={(e) => albumContextMenu(album, e)}
                on:mouseenter={() => (hoveredAlbumId = album.id)}
                on:mouseleave={() => (hoveredAlbumId = null)}
            >
                <span class="top-track-rank">
                    {#if isNowPlaying}
                        <span class="equalizer" aria-label="Now playing">
                            <span class="bar"></span>
                            <span class="bar"></span>
                            <span class="bar"></span>
                        </span>
                    {:else}
                        {i + 1}
                    {/if}
                </span>
                <div class="top-track-art">
                    {#if getAlbumCoverFromTracks(album.id) && !$failedImageUrls.has(getAlbumCoverFromTracks(album.id) || '')}
                        <img src={getAlbumCoverFromTracks(album.id)} alt={album.name} loading="lazy" decoding="async" on:error={() => markImageFailed(getAlbumCoverFromTracks(album.id))} />
                    {:else}
                        <div class="top-track-art-placeholder">
                            <Icon name="disc" size={16} />
                        </div>
                    {/if}
                </div>
                <div class="top-track-info">
                    <MarqueeText
                        trigger="external"
                        active={hoveredAlbumId === album.id}
                        resetKey={album.id}
                        containerClass="top-track-title-track"
                    >
                        <span class="top-track-title" class:accent={isNowPlaying || isPaused}>{album.name}</span>
                    </MarqueeText>
                    <span class="top-track-artist">
                        <ArtistLinks
                            artist={album.artist || $_('common.unknownArtist')}
                            artists={album.artists}
                            chipClass="link"
                            chipTitle={$_('contextMenu.goToArtist')}
                            marquee
                            marqueeTrigger="external"
                            marqueeActive={hoveredAlbumId === album.id}
                            resetKey={album.id}
                            on:select={(e) => goToArtistDetail(e.detail)}
                        />
                    </span>
                </div>
                <span class="top-track-plays">{$_('home.playsCount', { values: { count: play_count } })}</span>
            </div>
        {/each}
    </div>
</section>

<style>
    .home-section {
        margin-bottom: 8px;
        container: top-albums-chart / inline-size;
        min-inline-size: 0;
    }

    .section-title {
        font-size: clamp(1.15rem, 0.95rem + 0.5vw, 1.375rem);
        font-weight: var(--font-weight-bold);
        letter-spacing: -0.015em;
        color: var(--text-primary);
        margin: 0 0 14px 0;
        text-wrap: balance;
    }

    .top-tracks-list {
        display: grid;
        grid-template-columns: 1fr;
        gap: 4px;
    }

    @container top-albums-chart (inline-size >= 700px) {
        .top-tracks-list {
            grid-template-columns: repeat(2, minmax(0, 1fr));
            column-gap: 20px;
            row-gap: 4px;
        }
    }

    .top-track-row {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 8px 12px;
        min-block-size: 54px;
        border: none;
        background: transparent;
        cursor: pointer;
        border-radius: var(--radius-md, 8px);
        transition: background-color var(--transition-fast);
        text-align: left;
        width: 100%;
        min-inline-size: 0;
    }

    .top-track-row:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    .top-track-row:hover {
        background: var(--bg-highlight);
    }

    .top-track-row.now-playing,
    .top-track-row.paused { background: var(--accent-subtle); }

    .top-track-row.now-playing:hover,
    .top-track-row.paused:hover {
        background: var(--accent-subtle);
    }

    .top-track-rank {
        width: 24px;
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        color: var(--text-subdued);
        text-align: center;
        flex-shrink: 0;
        font-family: inherit;
        font-variant-numeric: tabular-nums;
        display: flex;
        align-items: center;
        justify-content: center;
    }

    .top-track-row:hover .top-track-rank,
    .top-track-row.now-playing .top-track-rank,
    .top-track-row.paused .top-track-rank { color: var(--text-primary); }

    .equalizer {
        display: flex;
        align-items: flex-end;
        gap: 2px;
        height: 16px;
    }

    .equalizer .bar {
        width: 3px;
        background-color: var(--accent-primary);
        border-radius: 2px;
        animation: equalizer 0.8s ease-in-out infinite;
    }

    .equalizer .bar:nth-child(2) { animation-delay: 0.2s; }
    .equalizer .bar:nth-child(3) { animation-delay: 0.4s; }

    @keyframes equalizer {
        0%, 100% { height: 4px; }
        50% { height: 14px; }
    }

    .top-track-art {
        width: 40px;
        height: 40px;
        border-radius: 4px;
        overflow: hidden;
        flex-shrink: 0;
    }

    .top-track-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .top-track-art-placeholder {
        width: 100%;
        height: 100%;
        background: var(--bg-surface);
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
    }

    .top-track-info {
        display: flex;
        flex-direction: column;
        min-width: 0;
        flex: 1;
    }

    .top-track-title {
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-medium);
        color: var(--text-primary);
        white-space: nowrap;
        flex-shrink: 0;
    }

    .top-track-title.accent {
        color: var(--text-primary);
        font-weight: var(--font-weight-semibold, 600);
    }

    .top-track-artist {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        background: none;
        border: none;
        padding: 0;
        text-align: left;
        cursor: pointer;
    }

    .top-track-artist.link:hover {
        text-decoration: underline;
        color: var(--text-primary);
    }

    .top-track-plays {
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
        flex-shrink: 0;
    }
</style>
