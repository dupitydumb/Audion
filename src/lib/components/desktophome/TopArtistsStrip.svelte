<script lang="ts">
    import type { ArtistWithCount } from "$lib/api/tauri";
    import { goToArtistDetail } from "$lib/stores/view";
    import { artistPictureCache, getCachedArtistPicture } from "$lib/plugins/artist-picture";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
    import { _ } from "svelte-i18n";
    import HomeShelf from "$lib/components/desktophome/HomeShelf.svelte";

    export let artists: ArtistWithCount[] = [];
    export let compact: boolean = false;

    function getInitial(name: string): string {
        const trimmed = (name || "").trim();
        if (!trimmed) return "?";
        return trimmed.charAt(0).toUpperCase();
    }

    $: getArtistPic = (name: string): string | null => {
        void $artistPictureCache;
        return getCachedArtistPicture(name) || null;
    };
</script>

{#if artists.length > 0}
    <HomeShelf
        title={$_("home.sections.topArtists", { default: "Top Artists" })}
        gap={compact ? "14px" : "20px"}
        showControls={!compact}
        {compact}
    >
        {#each artists.slice(0, 12) as entry (String(entry.artist))}
            {@const artistName = String(entry.artist)}
            {@const pic = getArtistPic(artistName)}
            <button
                type="button"
                class="artist-chip-card"
                class:compact
                on:click={() => goToArtistDetail(artistName)}
                aria-label={`${artistName}, ${$_("home.playsCount", { values: { count: entry.play_count } })}`}
            >
                <span class="artist-avatar">
                    {#if pic && !$failedImageUrls.has(pic)}
                        <img
                            src={pic}
                            alt={artistName}
                            loading="lazy"
                            decoding="async"
                            on:load={() => clearImageFailed(pic)}
                            on:error={() => markImageFailed(pic)}
                        />
                    {:else}
                        <span class="artist-initial" aria-hidden="true">
                            {getInitial(artistName)}
                        </span>
                    {/if}
                </span>
                <span class="artist-name">{artistName}</span>
                <span class="artist-plays">
                    {$_("home.playsCount", { values: { count: entry.play_count } })}
                </span>
            </button>
        {/each}
    </HomeShelf>
{/if}

<style>
    .artist-chip-card {
        flex: 0 0 116px;
        width: 116px;
        scroll-snap-align: start;
        background: none;
        border: none;
        padding: 4px;
        border-radius: var(--radius-lg);
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: flex-start;
        text-align: center;
        gap: 6px;
        cursor: pointer;
        color: var(--text-primary);
        touch-action: manipulation;
        transition: background-color var(--transition-fast);
    }

    .artist-chip-card.compact {
        flex: 0 0 92px;
        width: 92px;
    }

    .artist-chip-card:hover {
        background: var(--surface-subtle);
    }

    .artist-chip-card:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    .artist-avatar {
        width: 108px;
        height: 108px;
        flex-shrink: 0;
        border-radius: var(--radius-full);
        overflow: clip;
        background: var(--bg-surface);
        border: 1px solid var(--border-subtle, var(--border-color));
        display: flex;
        align-items: center;
        justify-content: center;
    }

    .artist-chip-card.compact .artist-avatar {
        width: 84px;
        height: 84px;
    }

    .artist-avatar img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .artist-initial {
        font-size: clamp(1.4rem, 1.1rem + 0.8vw, 1.9rem);
        font-weight: var(--font-weight-bold, 700);
        color: var(--text-secondary);
        user-select: none;
        line-height: 1;
    }

    .artist-name {
        width: 100%;
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold, 600);
        line-height: 1.3;
        color: var(--text-primary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .artist-plays {
        width: 100%;
        font-size: var(--font-size-xs);
        line-height: 1.25;
        color: var(--text-subdued);
        font-variant-numeric: tabular-nums;
        margin-block-start: -3px;
    }
</style>
