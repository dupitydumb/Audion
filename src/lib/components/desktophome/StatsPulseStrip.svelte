<script lang="ts">
    import type { StatsSummary } from "$lib/api/tauri";
    import { formatListeningTime } from "$lib/stores/home";
    import { goToArtistDetail } from "$lib/stores/view";
    import { _ } from "svelte-i18n";

    export let statsSummary: StatsSummary;

    $: hasPlays = statsSummary && statsSummary.total_plays > 0;
</script>

{#if hasPlays}
    <div class="stats-pulse-strip" aria-label="Listening summary">
        <span class="pulse-metric">
            <strong>{statsSummary.total_plays.toLocaleString()}</strong>
            <span>{$_("home.stats.plays")}</span>
        </span>
        <span class="pulse-sep" aria-hidden="true">·</span>
        <span class="pulse-metric">
            <strong>{formatListeningTime(statsSummary.total_duration_seconds)}</strong>
            <span>{$_("home.stats.timePlayed")}</span>
        </span>
        {#if statsSummary.top_artist}
            <span class="pulse-sep" aria-hidden="true">·</span>
            <button
                type="button"
                class="pulse-link"
                on:click={() => statsSummary.top_artist && goToArtistDetail(statsSummary.top_artist)}
            >
                <span class="pulse-label">{$_("home.stats.topArtist")}:</span>
                <strong>{statsSummary.top_artist}</strong>
            </button>
        {/if}
    </div>
{/if}

<style>
    .stats-pulse-strip {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 6px 10px;
        font-size: var(--font-size-sm);
        color: var(--text-secondary);
        font-variant-numeric: tabular-nums;
    }

    .pulse-metric {
        display: inline-flex;
        align-items: baseline;
        gap: 4px;
    }

    .pulse-metric strong,
    .pulse-link strong {
        font-weight: var(--font-weight-semibold, 600);
        color: var(--text-primary);
    }

    .pulse-sep {
        color: var(--text-subdued);
        user-select: none;
    }

    .pulse-link {
        background: none;
        border: none;
        padding: 4px 2px;
        margin: -4px -2px;
        font: inherit;
        color: var(--text-secondary);
        cursor: pointer;
        border-radius: var(--radius-sm);
        display: inline-flex;
        align-items: baseline;
        gap: 4px;
        transition: color var(--transition-fast);
    }

    .pulse-label {
        color: var(--text-subdued);
    }

    .pulse-link:hover strong {
        color: var(--accent-hover, var(--accent-primary));
    }

    .pulse-link:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    @media (pointer: coarse) {
        .pulse-link {
            min-height: 44px;
            align-items: center;
            padding-inline: 4px;
        }
    }
</style>
