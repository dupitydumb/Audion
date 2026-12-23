<script lang="ts">
    import { onMount } from "svelte";
    import type { ListeningInsights, StatsRange, StatsSummary } from "$lib/api/tauri";
    import { getListeningInsights } from "$lib/api/tauri";
    import { goToArtistDetail } from "$lib/stores/view";
    import { isStatsWrappedOpen } from "$lib/stores/ui";
    import { formatListeningTime } from "$lib/stores/home";
    import { topAlbums } from "$lib/stores/activity";
    import { getAlbumCoverFromTracks } from "$lib/stores/library";
    import { _ } from "svelte-i18n";
    import Icon from "$lib/components/Icon.svelte";
    import { failedImageUrls, markImageFailed } from "$lib/utils/imageRetry";

    export let statsSummary: StatsSummary;

    const RANGES: { id: StatsRange; label: string; shortLabel: string; days: number | null }[] = [
        { id: "7d", label: "Last 7 days", shortLabel: "7 days", days: 7 },
        { id: "30d", label: "Last 30 days", shortLabel: "30 days", days: 30 },
        { id: "year", label: "Past year", shortLabel: "Year", days: 365 },
        { id: "all", label: "All time", shortLabel: "All time", days: null },
    ];

    let selectedRange: StatsRange = "30d";
    let insights: ListeningInsights | null = null;
    let loadingInsights = false;
    let requestSeq = 0;

    async function loadRange(range: StatsRange) {
        selectedRange = range;
        const seq = ++requestSeq;
        loadingInsights = true;
        try {
            const res = await getListeningInsights(range);
            if (seq === requestSeq) {
                insights = res;
            }
        } catch (err) {
            console.warn("[StatsWidget] Failed to load insights:", err);
        } finally {
            if (seq === requestSeq) {
                loadingInsights = false;
            }
        }
    }

    onMount(() => {
        void loadRange(selectedRange);
    });

    function hashHue(input: string | null | undefined, fallbackHue: number): number {
        if (!input) return fallbackHue;
        let h = 2166136261;
        for (let i = 0; i < input.length; i++) {
            h ^= input.charCodeAt(i);
            h = Math.imul(h, 16777619);
        }
        return Math.abs(h) % 360;
    }

    function formatDelta(current: number, previous: number, rangeId: StatsRange): { text: string; positive: boolean } | null {
        if (rangeId === "all" || previous <= 0) return null;
        const pct = Math.round(((current - previous) / previous) * 100);
        if (pct === 0) return { text: `0% vs prev ${rangeId === "7d" ? "7d" : rangeId === "30d" ? "30d" : "yr"}`, positive: true };
        const sign = pct > 0 ? "+" : "";
        const suffix = rangeId === "7d" ? "7d" : rangeId === "30d" ? "30d" : "yr";
        return { text: `${sign}${pct}% vs prev ${suffix}`, positive: pct > 0 };
    }

    function buildSparklinePoints(values: number[], width = 120, height = 28): string {
        if (values.length === 0) return "";
        if (values.length === 1) return `0,${height / 2} ${width},${height / 2}`;
        const max = Math.max(1, ...values);
        const padY = 3;
        const usableH = height - padY * 2;
        return values
            .map((v, i) => {
                const x = (i / (values.length - 1)) * width;
                const y = height - padY - (v / max) * usableH;
                return `${x.toFixed(1)},${y.toFixed(1)}`;
            })
            .join(" ");
    }

    function formatHourLabel(hour: number): string {
        const h12 = hour % 12 === 0 ? 12 : hour % 12;
        const ampm = hour < 12 ? "AM" : "PM";
        return `${h12} ${ampm}`;
    }

    $: activeRangeMeta = RANGES.find((r) => r.id === selectedRange) ?? RANGES[1];
    $: totalPlays = insights ? insights.total_plays : statsSummary.total_plays;
    $: totalDurationSec = insights ? insights.total_duration_seconds : statsSummary.total_duration_seconds;
    $: topArtistName = insights ? insights.top_artist : statsSummary.top_artist;
    $: topArtistPlays = insights ? insights.top_artist_plays : 0;
    $: topArtistSharePct = totalPlays > 0 && topArtistPlays > 0 ? Math.round((topArtistPlays / totalPlays) * 100) : 0;

    $: playsDelta = insights ? formatDelta(insights.total_plays, insights.prev_plays, selectedRange) : null;
    $: timeDelta = insights ? formatDelta(insights.total_duration_seconds, insights.prev_duration_seconds, selectedRange) : null;

    $: dailySeries = insights?.daily_counts.map((d) => d.plays) ?? [];
    $: sparklinePoints = buildSparklinePoints(dailySeries);

    $: artistHue = hashHue(topArtistName, 265);
    $: driftDurationSec = Math.max(
        13,
        Math.min(22, 22 - Math.round(Math.log10(Math.max(1, totalPlays)) * 2.5))
    );

    $: topArtistMatch = (() => {
        const target = topArtistName?.trim().toLowerCase();
        if (!target || !$topAlbums.length) return null;
        return $topAlbums.find((a) => a.album.artist?.trim().toLowerCase() === target) ?? null;
    })();
    $: topArtistCover = topArtistMatch ? getAlbumCoverFromTracks(topArtistMatch.album.id) : null;

    $: hourlyCounts = insights?.hourly_counts ?? Array(24).fill(0);
    $: maxHourPlays = Math.max(1, ...hourlyCounts);
    $: peakHour = (() => {
        let bestH = 0;
        let bestV = -1;
        hourlyCounts.forEach((v, h) => {
            if (v > bestV) {
                bestV = v;
                bestH = h;
            }
        });
        return bestV > 0 ? bestH : null;
    })();

    $: topArtistsList = insights?.top_artists ?? [];
    $: maxTopArtistPlays = Math.max(1, ...topArtistsList.map((a) => a.play_count));

    $: avgPerDay = (() => {
        if (!insights) return null;
        const divisor = activeRangeMeta.days ?? Math.max(1, insights.daily_counts.length);
        const val = totalPlays / Math.max(1, divisor);
        return val >= 10 ? Math.round(val).toString() : val.toFixed(1);
    })();
</script>

<section
    class="stats-widget-section"
    class:loading={loadingInsights}
    style="--artist-hue: {artistHue}; --drift-duration: {driftDurationSec}s;"
>
    <!-- Top Range Selector -->
    <div class="stats-toolbar">
        <div class="range-segmented" role="tablist" aria-label="Stats time range">
            {#each RANGES as r}
                <button
                    type="button"
                    role="tab"
                    aria-selected={selectedRange === r.id}
                    class="range-pill"
                    class:active={selectedRange === r.id}
                    on:click={() => loadRange(r.id)}
                >
                    {r.shortLabel}
                </button>
            {/each}
        </div>
        <button type="button" class="wrapped-link-btn" on:click={() => isStatsWrappedOpen.set(true)}>
            <Icon name="sparkles" size={14} />
            <span>Wrapped</span>
        </button>
    </div>

    <!-- Bento Top Row: 2 Flat Stat Cards + 1 Hero Top Artist Card -->
    <div class="stats-bento-grid">
        <button type="button" class="stat-card link-card" on:click={() => isStatsWrappedOpen.set(true)}>
            <div class="stat-card-top">
                <span class="stat-label">{activeRangeMeta.label} · {$_('home.stats.plays')}</span>
                <span class="stat-icon">
                    <Icon name="bar-chart-2" size={16} />
                </span>
            </div>
            <div class="stat-hero-row">
                <span class="stat-value">{totalPlays.toLocaleString()}</span>
                {#if playsDelta}
                    <span class="stat-delta" class:positive={playsDelta.positive} class:negative={!playsDelta.positive}>
                        {playsDelta.text}
                    </span>
                {/if}
            </div>
            {#if sparklinePoints}
                <svg class="stat-sparkline" viewBox="0 0 120 28" preserveAspectRatio="none" aria-hidden="true">
                    <polyline fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" points={sparklinePoints} />
                </svg>
            {/if}
        </button>

        <button type="button" class="stat-card link-card" on:click={() => isStatsWrappedOpen.set(true)}>
            <div class="stat-card-top">
                <span class="stat-label">{activeRangeMeta.label} · {$_('home.stats.timePlayed')}</span>
                <span class="stat-icon">
                    <Icon name="clock" size={16} />
                </span>
            </div>
            <div class="stat-hero-row">
                <span class="stat-value">{formatListeningTime(totalDurationSec)}</span>
                {#if timeDelta}
                    <span class="stat-delta" class:positive={timeDelta.positive} class:negative={!timeDelta.positive}>
                        {timeDelta.text}
                    </span>
                {/if}
            </div>
            {#if sparklinePoints}
                <svg class="stat-sparkline" viewBox="0 0 120 28" preserveAspectRatio="none" aria-hidden="true">
                    <polyline fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" points={sparklinePoints} />
                </svg>
            {/if}
        </button>

        {#if topArtistName}
            <button
                type="button"
                class="stat-card link-card artist-hero-card"
                on:click={() => topArtistName && goToArtistDetail(topArtistName)}
            >
                <span class="stat-bg-mesh artist-mesh" aria-hidden="true"></span>
                {#if topArtistCover && !$failedImageUrls.has(topArtistCover)}
                    <img src={topArtistCover} alt="" class="stat-bg-art" aria-hidden="true" on:error={() => markImageFailed(topArtistCover)} />
                {/if}
                <div class="stat-card-top">
                    <span class="stat-label">{$_('home.stats.topArtist')}</span>
                    <span class="stat-icon">
                        <Icon name="star" size={16} />
                    </span>
                </div>
                <div class="artist-hero-body">
                    <span class="artist-hero-name">{topArtistName}</span>
                    <span class="artist-hero-meta">
                        {#if topArtistPlays > 0}
                            {topArtistPlays} {topArtistPlays === 1 ? 'play' : 'plays'} · {topArtistSharePct}% of listening
                        {:else}
                            {$_('home.stats.mostListened', { default: 'Most listened artist' })}
                        {/if}
                    </span>
                </div>
            </button>
        {/if}
    </div>

    <!-- Visualizations & Fun Stats -->
    {#if insights && totalPlays > 0}
        <div class="insights-panels">
            <div class="insight-card">
                <div class="insight-card-header">
                    <span class="insight-title">Listening by hour</span>
                    {#if peakHour !== null}
                        <span class="insight-subtitle">Peak around {formatHourLabel(peakHour)}</span>
                    {/if}
                </div>
                <div class="hourly-chart" role="img" aria-label="Listening activity by hour of day">
                    {#each hourlyCounts as count, h}
                        {@const pct = count > 0 ? Math.max(8, Math.round((count / maxHourPlays) * 100)) : 4}
                        <div class="hour-bar-col" title="{formatHourLabel(h)}: {count} plays">
                            <span
                                class="hour-bar"
                                class:peak={peakHour === h}
                                class:empty={count === 0}
                                style="height: {pct}%;"
                            ></span>
                        </div>
                    {/each}
                </div>
                <div class="hourly-axis">
                    <span>12 AM</span>
                    <span>6 AM</span>
                    <span>12 PM</span>
                    <span>6 PM</span>
                    <span>11 PM</span>
                </div>
            </div>

            {#if topArtistsList.length > 0}
                <div class="insight-card">
                    <div class="insight-card-header">
                        <span class="insight-title">Top artists</span>
                        <span class="insight-subtitle">{activeRangeMeta.shortLabel}</span>
                    </div>
                    <div class="artist-bars">
                        {#each topArtistsList as item, idx}
                            {@const barPct = Math.max(6, Math.round((item.play_count / maxTopArtistPlays) * 100))}
                            <button
                                type="button"
                                class="artist-bar-row"
                                on:click={() => goToArtistDetail(String(item.artist))}
                            >
                                <span class="artist-bar-fill" style="width: {barPct}%;" aria-hidden="true"></span>
                                <span class="artist-bar-rank">{idx + 1}</span>
                                <span class="artist-bar-name">{item.artist}</span>
                                <span class="artist-bar-count">{item.play_count}</span>
                            </button>
                        {/each}
                    </div>
                </div>
            {/if}
        </div>

        <div class="fun-stats-strip">
            <div class="fun-stat-pill">
                <span class="fun-stat-label">Streak</span>
                <span class="fun-stat-val">{insights.streak_days} {insights.streak_days === 1 ? 'day' : 'days'}</span>
            </div>
            {#if avgPerDay !== null}
                <div class="fun-stat-pill">
                    <span class="fun-stat-label">Avg / day</span>
                    <span class="fun-stat-val">{avgPerDay} plays</span>
                </div>
            {/if}
            {#if peakHour !== null}
                <div class="fun-stat-pill">
                    <span class="fun-stat-label">Most active</span>
                    <span class="fun-stat-val">{formatHourLabel(peakHour)}</span>
                </div>
            {/if}
            <div class="fun-stat-pill">
                <span class="fun-stat-label">Unique artists</span>
                <span class="fun-stat-val">{insights.unique_artists}</span>
            </div>
            <div class="fun-stat-pill">
                <span class="fun-stat-label">New discovered</span>
                <span class="fun-stat-val">{insights.new_artists_count}</span>
            </div>
        </div>
    {/if}
</section>

<style>
    .stats-widget-section {
        display: flex;
        flex-direction: column;
        gap: 14px;
        margin-bottom: 12px;
        transition: opacity 0.2s ease;
    }

    .stats-widget-section.loading {
        opacity: 0.78;
    }

    .stats-toolbar {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        flex-wrap: wrap;
    }

    .range-segmented {
        display: inline-flex;
        align-items: center;
        padding: 3px;
        background: var(--bg-surface);
        border: 1px solid rgba(255, 255, 255, 0.06);
        border-radius: var(--radius-md);
        gap: 2px;
    }

    .range-pill {
        padding: 6px 12px;
        min-height: 30px;
        border: none;
        border-radius: 6px;
        background: transparent;
        color: var(--text-secondary);
        font-size: 0.78rem;
        font-weight: 500;
        cursor: pointer;
        transition: background-color 0.15s ease, color 0.15s ease;
        white-space: nowrap;
    }

    .range-pill:hover:not(.active) {
        color: var(--text-primary);
        background: rgba(255, 255, 255, 0.04);
    }

    .range-pill.active {
        background: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
        font-weight: 600;
    }

    .wrapped-link-btn {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 6px 12px;
        min-height: 32px;
        border-radius: var(--radius-md);
        background: var(--bg-surface);
        border: 1px solid transparent;
        color: var(--text-secondary);
        font-size: 0.78rem;
        font-weight: 500;
        cursor: pointer;
        transition: background-color 0.15s ease, color 0.15s ease, border-color 0.15s ease;
    }

    .wrapped-link-btn:hover {
        background: var(--bg-highlight);
        color: var(--text-primary);
        border-color: rgba(255, 255, 255, 0.08);
    }

    .stats-bento-grid {
        display: grid;
        grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) minmax(0, 1.35fr);
        gap: 14px;
    }

    .stat-card {
        position: relative;
        overflow: hidden;
        display: flex;
        flex-direction: column;
        justify-content: space-between;
        gap: 10px;
        min-width: 0;
        min-height: 124px;
        background: var(--bg-surface);
        border: 1px solid transparent;
        border-radius: var(--radius-md);
        padding: 16px 18px;
        text-align: left;
        color: inherit;
        transition: background-color 0.2s ease, border-color 0.2s ease;
    }

    .stat-card.link-card {
        cursor: pointer;
    }

    .stat-card:hover,
    .stat-card:focus-visible {
        background: var(--bg-highlight);
        border-color: rgba(255, 255, 255, 0.08);
        outline: none;
    }

    .stat-card.link-card:hover,
    .stat-card.link-card:focus-visible {
        border-color: var(--accent-primary, #6c5ce7);
    }

    .stat-card-top {
        position: relative;
        z-index: 1;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
        width: 100%;
    }

    .stat-label {
        font-size: 0.75rem;
        color: var(--text-subdued);
        font-weight: 500;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .stat-icon {
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .stat-hero-row {
        position: relative;
        z-index: 1;
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        flex-wrap: wrap;
        gap: 8px;
    }

    .stat-value {
        font-size: 2.125rem;
        line-height: 1.05;
        font-weight: 800;
        color: var(--text-primary);
        font-variant-numeric: tabular-nums;
        letter-spacing: -0.02em;
    }

    .stat-delta {
        font-size: 0.72rem;
        font-weight: 600;
        font-variant-numeric: tabular-nums;
    }

    .stat-delta.positive {
        color: #4ade80;
    }

    .stat-delta.negative {
        color: #f87171;
    }

    .stat-sparkline {
        position: relative;
        z-index: 1;
        width: 100%;
        height: 26px;
        color: var(--accent-primary, #6c5ce7);
        opacity: 0.85;
    }

    /* Hero card only: animated mesh + masked cover */
    .artist-hero-body {
        position: relative;
        z-index: 1;
        display: flex;
        flex-direction: column;
        gap: 4px;
        min-width: 0;
    }

    .artist-hero-name {
        font-size: 1.5rem;
        line-height: 1.15;
        font-weight: 800;
        color: var(--text-primary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .artist-hero-meta {
        font-size: 0.78rem;
        color: var(--text-secondary);
        font-weight: 500;
    }

    .stat-bg-mesh.artist-mesh {
        position: absolute;
        inset: -40%;
        pointer-events: none;
        z-index: 0;
        opacity: 0.22;
        background:
            radial-gradient(circle at 75% 30%, hsl(var(--artist-hue, 265), 75%, 60%) 0%, transparent 55%),
            radial-gradient(circle at 20% 75%, var(--accent-primary, #6c5ce7) 0%, transparent 55%);
        animation: statMeshDrift var(--drift-duration, 18s) ease-in-out infinite alternate;
        transition: opacity 0.25s ease;
    }

    .stat-bg-art {
        position: absolute;
        right: -6px;
        top: 0;
        bottom: 0;
        width: 48%;
        height: 100%;
        object-fit: cover;
        opacity: 0.22;
        pointer-events: none;
        z-index: 0;
        mask-image: linear-gradient(to left, rgba(0, 0, 0, 0.92), transparent);
        -webkit-mask-image: linear-gradient(to left, rgba(0, 0, 0, 0.92), transparent);
        animation: statArtFloat 16s ease-in-out infinite alternate;
        transition: opacity 0.25s ease;
    }

    .artist-hero-card:hover .stat-bg-mesh,
    .artist-hero-card:focus-visible .stat-bg-mesh {
        opacity: 0.3;
    }

    .artist-hero-card:hover .stat-bg-art,
    .artist-hero-card:focus-visible .stat-bg-art {
        opacity: 0.32;
    }

    @keyframes statMeshDrift {
        0% { transform: translate3d(-4%, -3%, 0) scale(1); }
        100% { transform: translate3d(5%, 4%, 0) scale(1.08); }
    }

    @keyframes statArtFloat {
        0% { transform: scale(1) translate3d(0, 0, 0); }
        100% { transform: scale(1.06) translate3d(-4px, 0, 0); }
    }

    @media (prefers-reduced-motion: reduce) {
        .stat-bg-mesh,
        .stat-bg-art {
            animation: none;
        }
    }

    /* Visualizations */
    .insights-panels {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 14px;
    }

    .insight-card {
        background: var(--bg-surface);
        border: 1px solid transparent;
        border-radius: var(--radius-md);
        padding: 14px 16px;
        display: flex;
        flex-direction: column;
        gap: 12px;
        min-width: 0;
        transition: border-color 0.2s ease;
    }

    .insight-card:hover {
        border-color: rgba(255, 255, 255, 0.08);
    }

    .insight-card-header {
        display: flex;
        align-items: baseline;
        justify-content: space-between;
        gap: 8px;
    }

    .insight-title {
        font-size: 0.85rem;
        font-weight: 600;
        color: var(--text-primary);
    }

    .insight-subtitle {
        font-size: 0.72rem;
        color: var(--text-subdued);
    }

    .hourly-chart {
        display: grid;
        grid-template-columns: repeat(24, minmax(0, 1fr));
        align-items: end;
        gap: 3px;
        height: 68px;
    }

    .hour-bar-col {
        height: 100%;
        display: flex;
        align-items: flex-end;
    }

    .hour-bar {
        width: 100%;
        border-radius: 2px 2px 0 0;
        background: rgba(255, 255, 255, 0.16);
        transition: height 0.25s ease, background-color 0.15s ease;
    }

    .hour-bar.empty {
        background: rgba(255, 255, 255, 0.05);
    }

    .hour-bar.peak {
        background: var(--accent-primary, #6c5ce7);
    }

    .hourly-axis {
        display: flex;
        justify-content: space-between;
        font-size: 0.65rem;
        color: var(--text-subdued);
    }

    .artist-bars {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .artist-bar-row {
        position: relative;
        overflow: hidden;
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 6px 10px;
        border: none;
        border-radius: 6px;
        background: rgba(255, 255, 255, 0.03);
        color: var(--text-primary);
        cursor: pointer;
        text-align: left;
        transition: background-color 0.15s ease;
    }

    .artist-bar-row:hover {
        background: var(--bg-highlight);
    }

    .artist-bar-fill {
        position: absolute;
        left: 0;
        top: 0;
        bottom: 0;
        background: var(--accent-subtle);
        pointer-events: none;
        z-index: 0;
    }

    .artist-bar-rank,
    .artist-bar-name,
    .artist-bar-count {
        position: relative;
        z-index: 1;
    }

    .artist-bar-rank {
        width: 16px;
        font-size: 0.72rem;
        color: var(--text-subdued);
        font-variant-numeric: tabular-nums;
    }

    .artist-bar-name {
        flex: 1;
        min-width: 0;
        font-size: 0.8rem;
        font-weight: 500;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .artist-bar-count {
        font-size: 0.75rem;
        color: var(--text-secondary);
        font-variant-numeric: tabular-nums;
    }

    /* Fun stats strip */
    .fun-stats-strip {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 8px;
    }

    .fun-stat-pill {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 6px 12px;
        border-radius: var(--radius-md);
        background: var(--bg-surface);
        font-size: 0.75rem;
    }

    .fun-stat-label {
        color: var(--text-subdued);
    }

    .fun-stat-val {
        color: var(--text-primary);
        font-weight: 600;
        font-variant-numeric: tabular-nums;
    }

    @media (max-width: 900px) {
        .stats-bento-grid {
            grid-template-columns: repeat(2, minmax(0, 1fr));
        }

        .artist-hero-card {
            grid-column: 1 / -1;
        }

        .insights-panels {
            grid-template-columns: 1fr;
        }
    }

    :global(html.layout-mobile) .stats-bento-grid {
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 10px;
    }

    :global(html.layout-mobile) .artist-hero-card {
        grid-column: 1 / -1;
        min-height: 100px;
    }

    :global(html.layout-mobile) .stat-value {
        font-size: 1.65rem;
    }

    :global(html.layout-mobile) .insights-panels {
        grid-template-columns: 1fr;
        gap: 10px;
    }

    :global(html.layout-mobile) .range-segmented {
        max-width: 100%;
        overflow-x: auto;
        scrollbar-width: none;
    }

    :global(html.layout-mobile) .range-segmented::-webkit-scrollbar {
        display: none;
    }

    :global(html.layout-mobile) .range-pill {
        min-height: 36px;
        padding: 6px 10px;
    }
</style>
