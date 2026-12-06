<script lang="ts">
    import type { StatsSummary } from "$lib/api/tauri";
    import { goToArtistDetail } from "$lib/stores/view";
    import { isStatsWrappedOpen } from "$lib/stores/ui";
    import { formatListeningTime } from "$lib/stores/home";
    import { _ } from "svelte-i18n";
    import Icon from "$lib/components/Icon.svelte";

    export let statsSummary: StatsSummary;
</script>

<section class="stats-widget-section">
    <div class="stats-grid">
        <button type="button" class="stat-card link-card" on:click={() => isStatsWrappedOpen.set(true)}>
            <div class="stat-icon">
                <Icon name="bar-chart-2" size={22} />
            </div>
            <div class="stat-info">
                <span class="stat-value">{statsSummary.total_plays}</span>
                <span class="stat-label">{$_('home.stats.plays')}</span>
            </div>
        </button>
        <button type="button" class="stat-card link-card" on:click={() => isStatsWrappedOpen.set(true)}>
            <div class="stat-icon">
                <Icon name="clock" size={22} />
            </div>
            <div class="stat-info">
                <span class="stat-value">{formatListeningTime(statsSummary.total_duration_seconds)}</span>
                <span class="stat-label">{$_('home.stats.timePlayed')}</span>
            </div>
        </button>
        {#if statsSummary.top_artist}
            <div
                class="stat-card link-card"
                on:click={() => statsSummary.top_artist && goToArtistDetail(statsSummary.top_artist)}
                role="button"
                tabindex="0"
                on:keydown={(e) => e.key === 'Enter' && statsSummary.top_artist && goToArtistDetail(statsSummary.top_artist)}
            >
                <div class="stat-icon">
                    <Icon name="star" size={24} />
                </div>
                <div class="stat-info">
                    <span class="stat-value">{statsSummary.top_artist}</span>
                    <span class="stat-label">{$_('home.stats.topArtist')}</span>
                </div>
            </div>
        {/if}
    </div>
</section>

<style>
    .stats-widget-section {
        margin-bottom: 8px;
    }

    .stats-grid {
        display: grid;
        grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
        gap: 16px;
    }

    .stat-card {
        display: flex;
        align-items: center;
        gap: 14px;
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: 12px;
        padding: 14px 18px;
        text-align: left;
        color: inherit;
        transition: background-color 0.2s ease, border-color 0.2s ease;
    }

    .stat-card:hover {
        background: var(--bg-surface);
        border-color: var(--text-subdued);
    }

    .stat-card.link-card {
        cursor: pointer;
    }

    .stat-card.link-card:hover {
        border-color: var(--accent-primary, #1db954);
    }

    .stat-icon {
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-secondary);
        flex-shrink: 0;
    }

    .stat-info {
        display: flex;
        flex-direction: column;
        min-width: 0;
    }

    .stat-value {
        font-size: 1.25rem;
        font-weight: 800;
        color: var(--text-primary);
        font-variant-numeric: tabular-nums;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .stat-label {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
        font-weight: 500;
    }

    :global(html.layout-mobile) .stats-grid {
        grid-template-columns: repeat(3, minmax(0, 1fr));
        gap: 8px;
    }

    :global(html.layout-mobile) .stat-card {
        flex-direction: column;
        align-items: flex-start;
        gap: 6px;
        padding: 10px 12px;
    }

    :global(html.layout-mobile) .stat-info {
        width: 100%;
    }

    :global(html.layout-mobile) .stat-value {
        font-size: 1rem;
    }
</style>
