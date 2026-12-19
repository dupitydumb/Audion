<script lang="ts">
    import {
        isScanning,
        scanMode,
        scanProgress,
        scanPercentage,
        estimatedTimeRemaining,
        elapsedTime,
        tracksAdded,
        tracksUpdated,
        tracksDuplicates,
        tracksFailed
    } from '$lib/stores/progressiveScan';
    import { trackCount } from '$lib/stores/library';
    import { isMobile } from '$lib/stores/mobile';
    import { isMiniPlayer } from '$lib/stores/ui';
    import { fade, fly } from 'svelte/transition';
    import { _ } from 'svelte-i18n';

    let minimized = false;

    $: if (!$isScanning) {
        minimized = false;
    }

    $: progress = $scanProgress;
    $: percentage = $scanPercentage;
    $: eta = $estimatedTimeRemaining;
    $: loaded = $trackCount;
    $: elapsed = $elapsedTime;
    $: added = $tracksAdded;
    $: updated = $tracksUpdated;
    $: duplicates = $tracksDuplicates;
    $: failed = $tracksFailed;
    $: title = $scanMode === 'folder'
        ? $_('scanStatus.importingFolder')
        : $_('scanStatus.scanningLibrary');
    $: hasCounts = added > 0 || updated > 0 || duplicates > 0 || failed > 0;
</script>

{#if $isScanning}
    <aside
        class="scan-overlay"
        class:mobile={$isMobile}
        class:mini-player={$isMiniPlayer}
        class:minimized={minimized || $isMiniPlayer}
        aria-live="polite"
        aria-label={title}
        in:fly={{ y: 16, duration: 220 }}
        out:fade={{ duration: 160 }}
    >
        <div class="scan-card">
            <div class="scan-header">
                <div class="scan-title-group">
                    <div class="spinner" aria-hidden="true"></div>
                    <div class="scan-title-text">
                        <div class="scan-title">{title}</div>
                        {#if (minimized || $isMiniPlayer) && progress}
                            <div class="scan-compact-meta">
                                {progress.current.toLocaleString()} / {progress.total.toLocaleString()}
                                {#if loaded > 0}
                                    · {$_('scanStatus.tracksReady', { values: { count: loaded.toLocaleString() } })}
                                {/if}
                            </div>
                        {/if}
                    </div>
                </div>

                <div class="scan-header-actions">
                    {#if progress}
                        <span class="scan-percent">{percentage}%</span>
                    {/if}
                    {#if !$isMiniPlayer}
                        <button
                            type="button"
                            class="scan-toggle-btn"
                            on:click={() => (minimized = !minimized)}
                            aria-label={minimized
                                ? $_('scanStatus.expand', { default: 'Expand scan details' })
                                : $_('scanStatus.minimize', { default: 'Minimize scan details' })}
                            aria-expanded={!minimized}
                        >
                            <svg
                                width="14"
                                height="14"
                                viewBox="0 0 24 24"
                                fill="none"
                                stroke="currentColor"
                                stroke-width="2.2"
                                stroke-linecap="round"
                                stroke-linejoin="round"
                                class:rotated={minimized}
                            >
                                <polyline points="6 9 12 15 18 9" />
                            </svg>
                        </button>
                    {/if}
                </div>
            </div>

            {#if !minimized && !$isMiniPlayer}
                <div class="scan-body">
                    <div class="scan-details">
                        {#if progress}
                            <span class="progress-text">
                                {$_('scanStatus.filesProgress', {
                                    values: {
                                        current: progress.current.toLocaleString(),
                                        total: progress.total.toLocaleString()
                                    }
                                })}
                            </span>
                            {#if eta}
                                <span class="meta-sep">·</span>
                                <span class="eta-text">{$_('scanStatus.etaRemaining', { values: { eta } })}</span>
                            {/if}
                            {#if elapsed}
                                <span class="meta-sep elapsed-sep">·</span>
                                <span class="elapsed-text">{$_('scanStatus.elapsed', { values: { elapsed } })}</span>
                            {/if}
                        {:else}
                            <span class="progress-text">
                                {$_('scanStatus.discoveringFiles', { default: 'Discovering audio files...' })}
                            </span>
                        {/if}
                    </div>

                    <div class="scan-footer-row">
                        <span class="tracks-loaded" class:pulsing={loaded > 0}>
                            ✓ {$_('scanStatus.tracksReady', { values: { count: loaded.toLocaleString() } })}
                        </span>
                        {#if progress}
                            <span class="batch-info">
                                {$_('scanStatus.batchInfo', {
                                    values: { batch: progress.current_batch, size: progress.batch_size }
                                })}
                            </span>
                        {/if}
                    </div>

                    {#if hasCounts}
                        <div class="scan-counts">
                            {#if added > 0}
                                <span class="count-item added">+{$_('scanStatus.tracksAdded', { values: { count: added } })}</span>
                            {/if}
                            {#if updated > 0}
                                <span class="count-item updated">↻ {$_('scanStatus.tracksUpdated', { values: { count: updated } })}</span>
                            {/if}
                            {#if duplicates > 0}
                                <span class="count-item duplicates">⧉ {$_('scanStatus.tracksDuplicates', { values: { count: duplicates } })}</span>
                            {/if}
                            {#if failed > 0}
                                <span class="count-item failed">✕ {$_('scanStatus.tracksFailed', { values: { count: failed } })}</span>
                            {/if}
                        </div>
                    {/if}
                </div>
            {/if}

            <div class="progress-track" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={progress ? percentage : undefined}>
                {#if progress}
                    <div class="progress-fill" style="width: {percentage}%"></div>
                {:else}
                    <div class="progress-indeterminate"></div>
                {/if}
            </div>
        </div>
    </aside>
{/if}

<style>
    .scan-overlay {
        position: fixed;
        bottom: calc(var(--player-height, 96px) + 16px);
        right: 20px;
        width: min(380px, calc(100vw - 40px));
        z-index: var(--z-toast, 1100);
        pointer-events: none;
    }

    .scan-overlay.mobile {
        bottom: calc(var(--bottom-chrome-inset, 64px) + 12px);
        left: calc(12px + var(--safe-area-left, 0px));
        right: calc(12px + var(--safe-area-right, 0px));
        width: auto;
        max-width: 460px;
        margin-left: auto;
    }

    .scan-overlay.mini-player {
        bottom: 10px;
        left: 10px;
        right: 10px;
        width: auto;
    }

    :global(html.layout-tv) .scan-overlay {
        bottom: calc(var(--player-height, 96px) + 20px);
        right: max(20px, var(--tv-overscan-x, 24px));
    }

    .scan-card {
        pointer-events: auto;
        background: color-mix(in srgb, var(--bg-elevated) 92%, transparent);
        backdrop-filter: blur(16px);
        -webkit-backdrop-filter: blur(16px);
        border: 1px solid var(--border-subtle, var(--border-color));
        border-radius: var(--radius-lg, 12px);
        box-shadow: var(--shadow-lg, 0 8px 24px rgba(0, 0, 0, 0.35));
        overflow: hidden;
        padding: 12px 14px 10px;
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .scan-overlay.minimized .scan-card {
        padding: 9px 12px 8px;
        gap: 6px;
    }

    .scan-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 10px;
    }

    .scan-title-group {
        display: flex;
        align-items: center;
        gap: 10px;
        min-width: 0;
        flex: 1;
    }

    .spinner {
        width: 16px;
        height: 16px;
        flex-shrink: 0;
        border: 2px solid color-mix(in srgb, var(--text-subdued) 45%, transparent);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: spin 0.8s linear infinite;
    }

    @keyframes spin {
        to { transform: rotate(360deg); }
    }

    .scan-title-text {
        min-width: 0;
        flex: 1;
    }

    .scan-title {
        font-weight: var(--font-weight-semibold, 600);
        color: var(--text-primary);
        font-size: 13px;
        line-height: 1.25;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .scan-compact-meta {
        font-size: 11px;
        color: var(--text-secondary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        margin-top: 1px;
    }

    .scan-header-actions {
        display: flex;
        align-items: center;
        gap: 6px;
        flex-shrink: 0;
    }

    .scan-percent {
        font-size: 12px;
        font-weight: var(--font-weight-semibold, 600);
        font-variant-numeric: tabular-nums;
        color: var(--accent-primary);
    }

    .scan-toggle-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 26px;
        height: 26px;
        border: none;
        border-radius: var(--radius-sm, 6px);
        background: transparent;
        color: var(--text-secondary);
        cursor: pointer;
        transition: background-color 0.15s ease, color 0.15s ease;
    }

    .scan-toggle-btn:hover {
        background: color-mix(in srgb, var(--text-primary) 8%, transparent);
        color: var(--text-primary);
    }

    .scan-toggle-btn svg {
        transition: transform 0.18s ease;
    }

    .scan-toggle-btn svg.rotated {
        transform: rotate(180deg);
    }

    .scan-body {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .scan-details {
        font-size: 12px;
        color: var(--text-secondary);
        display: flex;
        align-items: center;
        gap: 5px;
        flex-wrap: wrap;
        line-height: 1.3;
    }

    .progress-text {
        font-weight: var(--font-weight-medium, 500);
        font-variant-numeric: tabular-nums;
    }

    .meta-sep {
        color: var(--text-subdued);
    }

    .eta-text {
        color: var(--accent-primary);
        font-weight: var(--font-weight-medium, 500);
        font-variant-numeric: tabular-nums;
    }

    .elapsed-text {
        color: var(--text-subdued);
        font-variant-numeric: tabular-nums;
    }

    .scan-footer-row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
        flex-wrap: wrap;
    }

    .tracks-loaded {
        font-size: 12px;
        color: var(--accent-primary);
        font-weight: var(--font-weight-semibold, 600);
        font-variant-numeric: tabular-nums;
    }

    .tracks-loaded.pulsing {
        animation: pulse 2s ease-in-out infinite;
    }

    @keyframes pulse {
        0%, 100% { opacity: 1; }
        50% { opacity: 0.72; }
    }

    .batch-info {
        font-size: 11px;
        color: var(--text-subdued);
        font-variant-numeric: tabular-nums;
    }

    .scan-counts {
        display: flex;
        gap: 6px;
        font-size: 11px;
        flex-wrap: wrap;
    }

    .count-item {
        padding: 2px 6px;
        border-radius: 4px;
        font-weight: var(--font-weight-medium, 500);
        font-variant-numeric: tabular-nums;
    }

    .count-item.added {
        color: var(--success-text, #1ed760);
        background: var(--success-bg, rgba(30, 215, 96, 0.12));
    }

    .count-item.updated {
        color: var(--info-text, #3b82f6);
        background: var(--info-bg, rgba(59, 130, 246, 0.12));
    }

    .count-item.duplicates {
        color: var(--warning-text, #f59e0b);
        background: var(--warning-bg, rgba(245, 158, 11, 0.12));
    }

    .count-item.failed {
        color: var(--error-text, #ef4444);
        background: var(--error-bg, rgba(239, 68, 68, 0.12));
    }

    .progress-track {
        position: relative;
        height: 4px;
        border-radius: 999px;
        background: color-mix(in srgb, var(--text-primary) 10%, transparent);
        overflow: hidden;
    }

    .progress-fill {
        height: 100%;
        border-radius: 999px;
        background: linear-gradient(90deg, var(--accent-primary), var(--accent-light, #1ed760));
        transition: width 0.25s ease;
    }

    .progress-indeterminate {
        position: absolute;
        inset: 0;
        width: 40%;
        border-radius: 999px;
        background: linear-gradient(90deg, transparent, var(--accent-primary), transparent);
        animation: indeterminate 1.2s ease-in-out infinite;
    }

    @keyframes indeterminate {
        0% { transform: translateX(-100%); }
        100% { transform: translateX(350%); }
    }

    @media (max-width: 380px) {
        .elapsed-text,
        .elapsed-sep,
        .batch-info {
            display: none;
        }
    }

    @media (max-height: 540px) {
        .scan-overlay.mobile .scan-counts,
        .scan-overlay.mobile .batch-info {
            display: none;
        }
    }
</style>
