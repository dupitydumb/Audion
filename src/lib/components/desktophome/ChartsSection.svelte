<script lang="ts">
    import type { ChartData, AudionApiTrack } from "$lib/api/audion-api";
    import type { Track } from "$lib/api/tauri";
    import { playTracks } from "$lib/stores/player";
    import { _ } from "svelte-i18n";
    import Icon from "$lib/components/Icon.svelte";
    import { failedImageUrls, markImageFailed } from "$lib/utils/imageRetry";

    export let charts: ChartData[];
    export let playingTrackId: number | string | null;
    export let playing: boolean;

    let expandedCharts: Record<string, boolean> = {};

    function toggleChartExpanded(key: string) {
        expandedCharts = { ...expandedCharts, [key]: !expandedCharts[key] };
    }

    function playApiTrack(apiTrack: AudionApiTrack, chartItems: AudionApiTrack[]) {
        const tracks = chartItems.map(t => ({
            id: t.id,
            title: t.title,
            artist: t.artist,
            album: t.album || '',
            album_id: null,
            duration: (t.durationMs || 0) / 1000,
            path: t.tidalId ? `tidal://${t.tidalId}` : '',
            cover_url: t.coverUrl,
            source_type: 'tidal',
            external_id: t.tidalId
        } as unknown as Track));

        const index = chartItems.findIndex(t => t.id === apiTrack.id);
        playTracks(tracks, index);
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

<div class="charts-container">
    {#each charts as chart}
        {@const chartKey = chart.type || chart.displayName}
        {@const isExpanded = !!expandedCharts[chartKey]}
        <section class="home-section chart-section">
            <div class="section-header">
                <h2 class="section-title">{chart.displayName}</h2>
                {#if chart.items && chart.items.length > 5}
                    <button
                        type="button"
                        class="view-all-link"
                        on:click={() => toggleChartExpanded(chartKey)}
                    >
                        {isExpanded ? $_('common.showLess', { default: 'Show Less' }) : $_('home.viewAll')}
                    </button>
                {/if}
            </div>
            <div class="chart-list">
                {#if chart.items}
                    {#each isExpanded ? chart.items : chart.items.slice(0, 5) as item, i}
                        {@const isNowPlaying = String(playingTrackId) === String(item.id) && playing}
                        <div
                            class="chart-row"
                            class:active={isNowPlaying}
                            role="button"
                            tabindex="0"
                            on:click={(e) => handleContainerClick(e, () => playApiTrack(item, chart.items))}
                            on:keydown={(e) => handleKeyActivate(e, () => playApiTrack(item, chart.items))}
                        >
                            <span class="chart-rank">{i + 1}</span>
                            <div class="chart-art">
                                {#if item.coverUrl && !$failedImageUrls.has(item.coverUrl)}
                                    <img
                                        src={item.coverUrl}
                                        alt={item.title}
                                        loading="lazy"
                                        decoding="async"
                                        on:error={() => markImageFailed(item.coverUrl)}
                                    />
                                {:else}
                                    <div class="art-placeholder">
                                        <Icon name="music" size={16} />
                                    </div>
                                {/if}
                            </div>
                            <div class="chart-info">
                                <span class="chart-title">{item.title}</span>
                                <span class="chart-artist">{item.artist}</span>
                            </div>
                            {#if isNowPlaying}
                                <div class="playing-indicator">
                                    <div class="bar"></div>
                                    <div class="bar"></div>
                                    <div class="bar"></div>
                                </div>
                            {/if}
                        </div>
                    {/each}
                {/if}
            </div>
        </section>
    {/each}
</div>

<style>
    .charts-container {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
        gap: 24px;
        margin-top: 32px;
    }

    .chart-section {
        background: var(--bg-elevated);
        padding: 20px;
        border-radius: 12px;
        border: 1px solid var(--border-color);
    }

    .home-section {
        margin-bottom: 32px;
    }

    .section-header {
        display: flex;
        justify-content: space-between;
        align-items: center;
        margin-bottom: 16px;
    }

    .section-title {
        font-size: clamp(1.15rem, 0.95rem + 0.5vw, 1.375rem);
        font-weight: var(--font-weight-bold);
        letter-spacing: -0.015em;
        color: var(--text-primary);
        margin: 0 0 14px 0;
        text-wrap: balance;
    }

    .view-all-link {
        background: none;
        border: none;
        color: var(--text-subdued);
        font-size: 0.8rem;
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
    }

    .view-all-link:hover {
        color: var(--text-primary);
        text-decoration: underline;
    }

    .chart-list {
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .chart-row {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 8px;
        border-radius: 6px;
        cursor: pointer;
        transition: background 0.2s;
    }

    .chart-row:hover {
        background: rgba(255, 255, 255, 0.07);
    }

    .chart-row.active {
        background: color-mix(in srgb, var(--accent-primary) 14%, transparent);
    }

    .chart-rank {
        width: 20px;
        font-size: 0.9rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-subdued);
        text-align: center;
    }

    .chart-art {
        width: 40px;
        height: 40px;
        border-radius: 4px;
        overflow: hidden;
        background: var(--bg-elevated);
    }

    .chart-art img {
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
        font-size: 1.2rem;
    }

    .chart-info {
        display: flex;
        flex-direction: column;
        flex: 1;
        min-width: 0;
    }

    .chart-title {
        font-size: 0.9rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .chart-artist {
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .playing-indicator {
        display: flex;
        align-items: flex-end;
        gap: 2px;
        height: 12px;
    }

    .playing-indicator .bar {
        width: 2px;
        height: 100%;
        background: var(--accent-primary);
        animation: eq 0.8s infinite ease-in-out;
    }

    @keyframes eq {
        0%, 100% { height: 30%; }
        50% { height: 100%; }
    }
</style>
