<script lang="ts">
    import { _ } from "svelte-i18n";
    import type { Album, Track } from "$lib/api/tauri";
    import { formatDuration, getTracksByAlbum } from "$lib/api/tauri";
    import { getAlbumCoverFromTracks, getTrackAlbumCover } from "$lib/stores/library";
    import { customArtworks } from "$lib/stores/customArtwork";
    import { togglePlay } from "$lib/stores/player";
    import { formatAlbumMeta, getPrimaryFormatLabel, type SpotlightAlbumResult } from "$lib/stores/home";
    import { goToAlbumDetail, goToArtistDetail, activeHeroKey } from "$lib/stores/view";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
    import { longpress } from "$lib/actions/longpress";
    import ArtistLinks from "$lib/components/ArtistLinks.svelte";
    import Icon from "$lib/components/Icon.svelte";

    export let spotlight: SpotlightAlbumResult;
    export let pickUpNext: Track[] = [];
    export let playingAlbumId: number | null = null;
    export let pausedAlbumId: number | null = null;
    export let playingTrackId: number | null = null;
    export let pausedTrackId: number | null = null;
    export let playing: boolean = false;
    export let onPlayAlbum: (album: Album) => void;
    export let onPlayTrack: (track: Track, index: number, list: Track[]) => void;
    export let onAlbumContextMenu: (album: Album, e: MouseEvent) => void;
    export let onTrackContextMenu: (track: Track, index: number, list: Track[], e: MouseEvent) => void;
    export let onAlbumLongPress: ((album: Album, clientX: number, clientY: number) => void) | undefined = undefined;
    export let onTrackLongPress: ((track: Track, index: number, list: Track[], clientX: number, clientY: number) => void) | undefined = undefined;

    let loadedAlbumId: number | null = null;
    let albumMetaLine = "";
    let metaReqSeq = 0;

    async function loadAlbumMeta(album: Album) {
        const seq = ++metaReqSeq;
        loadedAlbumId = album.id;
        albumMetaLine = "";
        try {
            const tracks = await getTracksByAlbum(album.id);
            if (seq !== metaReqSeq) return;
            const totalDurationSec = tracks.reduce((sum, t) => sum + (t.duration || 0), 0);
            const format = getPrimaryFormatLabel(tracks);
            albumMetaLine = formatAlbumMeta({
                trackCount: tracks.length,
                totalDurationSec,
                format,
                trackLabel:
                    tracks.length === 1
                        ? $_("home.spotlight.singleTrack", { default: "1 track" })
                        : tracks.length > 1
                          ? $_("home.spotlight.tracksCount", {
                                values: { count: tracks.length },
                                default: `${tracks.length} tracks`,
                            })
                          : null,
            });
        } catch {
            if (seq === metaReqSeq) albumMetaLine = "";
        }
    }

    $: if (spotlight?.album && spotlight.album.id !== loadedAlbumId) {
        void loadAlbumMeta(spotlight.album);
    }

    $: album = spotlight.album;
    $: albumCover = (() => {
        void $customArtworks;
        return getAlbumCoverFromTracks(album.id);
    })();
    $: getPickCover = (trackId: number) => {
        void $customArtworks;
        return getTrackAlbumCover(trackId);
    };
    $: isAlbumNowPlaying = playingAlbumId === album.id && playing;
    $: isAlbumPaused = pausedAlbumId === album.id;

    function handlePickActivate(track: Track, index: number, list: Track[]) {
        if (playingTrackId === track.id) {
            togglePlay();
            return;
        }
        onPlayTrack(track, index, list);
    }

    $: reasonLabel =
        spotlight.reason === "nowPlaying"
            ? $_("home.spotlight.nowPlaying", { default: "Now Playing" })
            : spotlight.reason === "recentlyPlayed"
              ? $_("home.spotlight.recentlyPlayed", { default: "Last Played" })
              : $_("home.spotlight.featured", { default: "Featured" });

    function handleRowKey(e: KeyboardEvent, action: () => void) {
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            action();
        }
    }
</script>

<div class="spotlight-shell">
    <div class="spotlight-grid" class:single-col={pickUpNext.length === 0}>
        <!-- Featured Album Card -->
        <article
            class="spotlight-hero"
            aria-label={album.name}
            on:contextmenu={(e) => onAlbumContextMenu(album, e)}
            use:longpress={{
                onLongPress: ({ clientX, clientY }) =>
                    onAlbumLongPress?.(album, clientX, clientY),
            }}
        >
            <button
                type="button"
                class="spotlight-cover"
                style:view-transition-name={$activeHeroKey === `album:${album.id}` ? "active-hero-art" : "none"}
                aria-label={album.name}
                on:click={() => goToAlbumDetail(album.id)}
            >
                {#if albumCover && !$failedImageUrls.has(albumCover)}
                    <img
                        src={albumCover}
                        alt={album.name}
                        loading="eager"
                        decoding="async"
                        on:load={() => clearImageFailed(albumCover)}
                        on:error={() => markImageFailed(albumCover)}
                    />
                {:else}
                    <div class="spotlight-cover-fallback">
                        <Icon name="disc" size={32} />
                    </div>
                {/if}
            </button>

            <div class="spotlight-details">
                <header class="spotlight-header">
                    <span class="spotlight-eyebrow" class:is-playing={isAlbumNowPlaying}>
                        {#if isAlbumNowPlaying}
                            <span class="eq-mini" aria-hidden="true">
                                <span></span><span></span><span></span>
                            </span>
                        {/if}
                        {reasonLabel}
                    </span>
                    <h2 class="spotlight-title">{album.name}</h2>
                    <div class="spotlight-artist">
                        <ArtistLinks
                            artist={album.artist || $_("common.unknownArtist")}
                            artists={album.artists}
                            chipClass="spotlight-artist-link"
                            on:select={(e) => goToArtistDetail(e.detail)}
                        />
                    </div>
                </header>

                <p class="spotlight-meta" aria-hidden={!albumMetaLine}>
                    {albumMetaLine || "\u00a0"}
                </p>

                <footer class="spotlight-actions">
                    <button
                        type="button"
                        class="btn-spotlight-primary"
                        on:click={() => onPlayAlbum(album)}
                    >
                        <Icon name={isAlbumNowPlaying ? "pause" : "play"} size={16} />
                        <span>
                            {isAlbumNowPlaying
                                ? $_("common.pause")
                                : isAlbumPaused
                                  ? $_("home.spotlight.resumeAlbum", { default: "Resume album" })
                                  : $_("home.spotlight.playAlbum", { default: "Play album" })}
                        </span>
                    </button>
                    <button
                        type="button"
                        class="btn-spotlight-secondary"
                        on:click={() => goToAlbumDetail(album.id)}
                    >
                        <span>{$_("home.spotlight.openAlbum", { default: "Open album" })}</span>
                    </button>
                </footer>
            </div>
        </article>

        <!-- Compact Pick-Up-Next List -->
        {#if pickUpNext.length > 0}
            <section class="spotlight-queue" aria-label={$_("home.spotlight.upNext", { default: "Pick up where you left off" })}>
                <h3 class="spotlight-queue-heading">
                    {$_("home.spotlight.upNext", { default: "Pick up where you left off" })}
                </h3>
                <div class="spotlight-queue-list">
                    {#each pickUpNext as track, i (`${track.id}-${i}`)}
                        {@const trackCover = getPickCover(track.id)}
                        {@const isNowPlaying = playingTrackId === track.id && playing}
                        {@const isPaused = pausedTrackId === track.id}
                        <div
                            class="queue-pick-row"
                            class:is-active={isNowPlaying || isPaused}
                            role="button"
                            tabindex="0"
                            on:click={() => handlePickActivate(track, i, pickUpNext)}
                            on:keydown={(e) => handleRowKey(e, () => handlePickActivate(track, i, pickUpNext))}
                            on:contextmenu={(e) => onTrackContextMenu(track, i, pickUpNext, e)}
                            use:longpress={{
                                onLongPress: ({ clientX, clientY }) =>
                                    onTrackLongPress?.(track, i, pickUpNext, clientX, clientY),
                            }}
                        >
                            <div class="pick-art">
                                {#if trackCover && !$failedImageUrls.has(trackCover)}
                                    <img
                                        src={trackCover}
                                        alt={track.title || ""}
                                        loading="lazy"
                                        decoding="async"
                                        on:load={() => clearImageFailed(trackCover)}
                                        on:error={() => markImageFailed(trackCover)}
                                    />
                                {:else}
                                    <div class="pick-art-fallback">
                                        <Icon name="music" size={16} />
                                    </div>
                                {/if}
                                <span class="pick-play-overlay" aria-hidden="true">
                                    <Icon name={isNowPlaying ? "pause" : "play"} size={14} />
                                </span>
                            </div>
                            <div class="pick-text">
                                <span class="pick-title">{track.title || $_("common.unknown")}</span>
                                <span class="pick-artist">{track.artist || $_("common.unknownArtist")}</span>
                            </div>
                            <span class="pick-duration">{formatDuration(track.duration)}</span>
                        </div>
                    {/each}
                </div>
            </section>
        {/if}
    </div>
</div>

<style>
    .spotlight-shell {
        container: spotlight / inline-size;
        min-inline-size: 0;
    }

    .spotlight-grid {
        display: grid;
        grid-template-columns: 1fr;
        gap: 16px;
        min-inline-size: 0;
    }

    .spotlight-hero {
        background: var(--bg-elevated);
        border: 1px solid var(--border-subtle, var(--border-color));
        border-radius: var(--radius-lg, 12px);
        padding: 16px;
        display: grid;
        grid-template-columns: 96px minmax(0, 1fr);
        gap: 16px;
        align-items: center;
        min-inline-size: 0;
    }

    .spotlight-cover {
        width: 100%;
        aspect-ratio: 1;
        padding: 0;
        border: none;
        border-radius: var(--radius-md, 8px);
        overflow: clip;
        background: var(--bg-surface);
        box-shadow: var(--shadow-md);
        cursor: pointer;
        display: block;
    }

    .spotlight-cover:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    .spotlight-cover img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .spotlight-cover-fallback {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
    }

    .spotlight-details {
        display: flex;
        flex-direction: column;
        gap: 8px;
        min-inline-size: 0;
    }

    .spotlight-header {
        display: flex;
        flex-direction: column;
        gap: 3px;
        min-inline-size: 0;
    }

    .spotlight-eyebrow {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold, 600);
        color: var(--text-subdued);
    }

    .spotlight-eyebrow.is-playing {
        color: var(--text-primary);
    }

    .eq-mini {
        display: inline-flex;
        align-items: flex-end;
        gap: 2px;
        height: 10px;
    }

    .eq-mini span {
        width: 2px;
        height: 100%;
        background: var(--accent-primary);
        border-radius: 1px;
    }

    .eq-mini span:nth-child(1) { height: 55%; }
    .eq-mini span:nth-child(2) { height: 100%; }
    .eq-mini span:nth-child(3) { height: 70%; }

    .spotlight-title {
        margin: 0;
        font-size: clamp(1.15rem, 0.95rem + 1vw, 1.65rem);
        font-weight: 800;
        line-height: 1.15;
        letter-spacing: -0.02em;
        color: var(--text-primary);
        text-wrap: balance;
        overflow-wrap: break-word;
        display: -webkit-box;
        -webkit-line-clamp: 2;
        -webkit-box-orient: vertical;
        line-clamp: 2;
        overflow: clip;
    }

    .spotlight-artist {
        font-size: var(--font-size-base);
        color: var(--text-secondary);
        min-inline-size: 0;
    }

    :global(.spotlight-artist-link) {
        color: var(--text-secondary);
        font-weight: var(--font-weight-medium, 500);
    }

    :global(.spotlight-artist-link:hover) {
        color: var(--text-primary);
        text-decoration: underline;
    }

    .spotlight-meta {
        margin: 0;
        min-height: 1.25em;
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
        font-variant-numeric: tabular-nums;
    }

    .spotlight-actions {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 8px;
        margin-block-start: 2px;
    }

    .btn-spotlight-primary {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: 8px;
        min-block-size: 40px;
        padding: 0 18px;
        border: none;
        border-radius: var(--radius-md, 8px);
        background: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold, 600);
        cursor: pointer;
        touch-action: manipulation;
        transition: background-color var(--transition-fast), transform 100ms ease;
    }

    .btn-spotlight-primary:hover {
        background: var(--accent-hover, var(--accent-primary));
    }

    .btn-spotlight-primary:active {
        transform: scale(0.98);
    }

    .btn-spotlight-secondary {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        min-block-size: 40px;
        padding: 0 14px;
        border: 1px solid var(--border-subtle, var(--border-color));
        border-radius: var(--radius-md, 8px);
        background: var(--bg-surface);
        color: var(--text-primary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-medium, 500);
        cursor: pointer;
        touch-action: manipulation;
        transition: background-color var(--transition-fast);
    }

    .btn-spotlight-secondary:hover {
        background: var(--bg-highlight);
    }

    .btn-spotlight-primary:focus-visible,
    .btn-spotlight-secondary:focus-visible,
    .queue-pick-row:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    .spotlight-queue {
        background: var(--bg-surface);
        border: 1px solid var(--border-subtle, var(--border-color));
        border-radius: var(--radius-lg, 12px);
        padding: 14px;
        display: flex;
        flex-direction: column;
        gap: 8px;
        min-inline-size: 0;
    }

    .spotlight-queue-heading {
        margin: 0 0 2px;
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold, 600);
        color: var(--text-subdued);
        text-wrap: balance;
    }

    .spotlight-queue-list {
        display: flex;
        flex-direction: column;
        gap: 4px;
        min-inline-size: 0;
    }

    .queue-pick-row {
        display: flex;
        align-items: center;
        gap: 12px;
        min-block-size: 52px;
        padding: 6px 8px;
        border-radius: var(--radius-md, 8px);
        cursor: pointer;
        min-inline-size: 0;
        transition: background-color var(--transition-fast);
    }

    .queue-pick-row:hover {
        background: var(--bg-highlight);
    }

    .queue-pick-row.is-active {
        background: var(--accent-subtle);
    }

    .pick-art {
        position: relative;
        width: 40px;
        height: 40px;
        border-radius: var(--radius-sm, 6px);
        overflow: clip;
        background: var(--bg-elevated);
        flex-shrink: 0;
    }

    .pick-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .pick-art-fallback {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
    }

    .pick-play-overlay {
        position: absolute;
        inset: 0;
        background: rgba(0, 0, 0, 0.48);
        color: #ffffff;
        display: flex;
        align-items: center;
        justify-content: center;
        opacity: 0;
        transition: opacity var(--transition-fast);
    }

    .queue-pick-row:hover .pick-play-overlay,
    .queue-pick-row:focus-visible .pick-play-overlay,
    .queue-pick-row.is-active .pick-play-overlay {
        opacity: 1;
    }

    .pick-text {
        flex: 1;
        min-inline-size: 0;
        display: flex;
        flex-direction: column;
        gap: 1px;
    }

    .pick-title {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold, 600);
        color: var(--text-primary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .pick-artist {
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .pick-duration {
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
        font-variant-numeric: tabular-nums;
        flex-shrink: 0;
    }

    /* Phone compact hero */
    @container spotlight (inline-size < 460px) {
        .spotlight-hero {
            grid-template-columns: 84px minmax(0, 1fr);
            padding: 14px;
            gap: 12px;
        }

        .spotlight-actions {
            gap: 6px;
        }

        .btn-spotlight-primary {
            padding: 0 14px;
        }

        .btn-spotlight-secondary {
            padding: 0 12px;
        }
    }

    /* Tablet / small laptop intermediate state */
    @container spotlight (inline-size >= 520px) {
        .spotlight-hero {
            grid-template-columns: 148px minmax(0, 1fr);
            padding: 20px;
            gap: 20px;
        }

        .spotlight-queue-list {
            display: grid;
            grid-template-columns: repeat(2, minmax(0, 1fr));
            gap: 6px;
        }
    }

    /* Wide desktop: side-by-side hero split */
    @container spotlight (inline-size >= 780px) {
        .spotlight-grid:not(.single-col) {
            grid-template-columns: minmax(0, 1.32fr) minmax(270px, 1fr);
            gap: 18px;
            align-items: stretch;
        }

        .spotlight-hero {
            grid-template-columns: 176px minmax(0, 1fr);
            padding: 24px;
            gap: 24px;
        }

        .spotlight-queue-list {
            display: flex;
            flex-direction: column;
            gap: 4px;
        }
    }

    @media (pointer: coarse) {
        .btn-spotlight-primary,
        .btn-spotlight-secondary {
            min-block-size: 44px;
        }

        .queue-pick-row {
            min-block-size: 56px;
        }
    }
</style>
