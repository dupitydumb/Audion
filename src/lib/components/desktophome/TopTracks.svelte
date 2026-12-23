<script lang="ts">
    import { formatDuration, type Track } from "$lib/api/tauri";
    import type { TrackWithCount } from "$lib/api/tauri";
    import { playTracks, togglePlay } from "$lib/stores/player";
    import { contextMenu } from "$lib/stores/ui";
    import { buildTrackContextMenu, isTrackUnavailable } from "$lib/menus/contextMenus";
    import { getTrackAlbumCover } from "$lib/stores/library";
    import { goToArtistDetail, goToAlbumDetail } from "$lib/stores/view";
    import { _ } from "svelte-i18n";
    import Icon from "$lib/components/Icon.svelte";
    import { failedImageUrls, markImageFailed } from "$lib/utils/imageRetry";

    export let topTracks: TrackWithCount[];
    export let playingTrackId: number | null;
    export let pausedTrackId: number | null;
    export let playing: boolean;

    $: topTrackList = topTracks.map(t => t.track);
    $: maxPlayCount = Math.max(1, ...topTracks.slice(0, 10).map(t => t.play_count || 0));

    function playTopTrack(track: Track, index: number) {
        playTracks(topTrackList, index);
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

    function trackContextMenu(track: Track, index: number, trackList: Track[], e: MouseEvent) {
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
                surface: "home",
                t: $_,
            }),
        });
    }
</script>

<section class="home-section">
    <h2 class="section-title">{$_('home.yourTopSongs')}</h2>
    <div class="top-tracks-list">
        {#each topTracks.slice(0, 10) as { track, play_count }, i}
            {@const isNowPlaying = playingTrackId === track.id && playing}
            {@const isPaused = pausedTrackId === track.id}
            <div
                class="top-track-row"
                class:now-playing={isNowPlaying}
                class:paused={isPaused}
                style="--play-ratio: {Math.max(4, Math.round((play_count / maxPlayCount) * 100))}%;"
                role="button"
                tabindex="0"
                on:click={(e) => handleContainerClick(e, () => playTopTrack(track, i))}
                on:keydown={(e) => handleKeyActivate(e, () => playTopTrack(track, i))}
                on:contextmenu={(e) => trackContextMenu(track, i, topTrackList, e)}
            >
                <span class="top-track-bar" aria-hidden="true"></span>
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
                    {#if getTrackAlbumCover(track.id) && !$failedImageUrls.has(getTrackAlbumCover(track.id) || '')}
                        <img src={getTrackAlbumCover(track.id)} alt={track.title} loading="lazy" decoding="async" on:error={() => markImageFailed(getTrackAlbumCover(track.id))} />
                    {:else}
                        <div class="top-track-art-placeholder">
                        <Icon name="music" size={16} />
                        </div>
                    {/if}
                    <span class="top-track-play-overlay" aria-hidden="true">
                        <Icon name={isNowPlaying ? "pause" : "play"} size={14} />
                    </span>
                </div>
                <div class="top-track-info">
                    <span class="top-track-title" class:accent={isNowPlaying || isPaused}>{track.title || $_('common.unknown')}</span>
                    <button
                        class="top-track-artist link"
                        on:click|stopPropagation={() => goToArtistDetail(track.artist || "")}
                        title={$_('contextMenu.goToArtist')}
                    >
                        {track.artist || $_('common.unknown')}
                    </button>
                </div>
                <span class="top-track-plays">{$_('home.playsCount', { values: { count: play_count } })}</span>
                <span class="top-track-duration">{formatDuration(track.duration)}</span>
            </div>
        {/each}
    </div>
</section>

<style>
    .home-section {
        margin-bottom: 8px;
        container: top-tracks-chart / inline-size;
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

    @container top-tracks-chart (inline-size >= 700px) {
        .top-tracks-list {
            grid-template-columns: repeat(2, minmax(0, 1fr));
            column-gap: 20px;
            row-gap: 4px;
        }
    }

    .top-track-row {
        position: relative;
        overflow: clip;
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

    .top-track-bar {
        position: absolute;
        left: 0;
        top: 0;
        bottom: 0;
        width: var(--play-ratio, 0%);
        background: var(--surface-subtle);
        pointer-events: none;
        z-index: 0;
        border-radius: var(--radius-md, 8px);
        transition: width 0.3s ease;
    }

    .top-track-row > :not(.top-track-bar) {
        position: relative;
        z-index: 1;
    }

    .top-track-row:hover {
        background: var(--bg-highlight);
    }

    .top-track-row.now-playing,
    .top-track-row.paused {
        background: var(--accent-subtle);
    }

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
    .top-track-row.paused .top-track-rank {
        color: var(--text-primary);
    }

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
        position: relative;
        width: 40px;
        height: 40px;
        border-radius: 4px;
        overflow: hidden;
        flex-shrink: 0;
    }

    .top-track-play-overlay {
        position: absolute;
        inset: 0;
        display: flex;
        align-items: center;
        justify-content: center;
        background: rgba(0, 0, 0, 0.52);
        color: #ffffff;
        opacity: 0;
        transition: opacity 0.15s ease;
    }

    .top-track-row:hover .top-track-play-overlay,
    .top-track-row:focus-visible .top-track-play-overlay,
    .top-track-row.now-playing .top-track-play-overlay {
        opacity: 1;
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
        overflow: hidden;
        text-overflow: ellipsis;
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

    .top-track-duration {
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
        width: 48px;
        text-align: right;
        flex-shrink: 0;
    }
</style>
