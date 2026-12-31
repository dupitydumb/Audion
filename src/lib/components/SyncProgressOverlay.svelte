<script lang="ts">
    import { onDestroy } from "svelte";
    import { syncProgress, isSyncing } from "$lib/stores/sync";
    import { fade, fly } from "svelte/transition";
    import { isMobile } from "$lib/stores/mobile";
    import { _ } from "svelte-i18n";
    import Icon from "$lib/components/Icon.svelte";

    // Delay showing the floating card slightly so quick (<250ms) delta syncs don't flicker.
    const SHOW_DELAY_MS = 250;
    let delayedVisible = false;
    let showTimer: ReturnType<typeof setTimeout> | null = null;

    $: shouldShow = $isSyncing && $syncProgress.phase !== "";
    $: {
        if (shouldShow) {
            if (!delayedVisible && !showTimer) {
                showTimer = setTimeout(() => {
                    showTimer = null;
                    delayedVisible = true;
                }, SHOW_DELAY_MS);
            }
        } else {
            if (showTimer) {
                clearTimeout(showTimer);
                showTimer = null;
            }
            delayedVisible = false;
        }
    }

    onDestroy(() => {
        if (showTimer) {
            clearTimeout(showTimer);
            showTimer = null;
        }
    });

    $: isDeterminate = $syncProgress.total > 0;
    $: progressPercent = isDeterminate
        ? Math.min(100, Math.round(($syncProgress.current / $syncProgress.total) * 100))
        : 0;

    function getPhaseLabel(phase: string): string {
        switch (phase) {
            case "push":
                return $_("syncOverlay.pushing");
            case "pull":
                return $_("syncOverlay.pulling");
            case "sync":
                return $_("syncOverlay.synchronizing");
            case "history":
                return $_("syncOverlay.history", { default: "Syncing listening history..." });
            case "auth":
                return $_("syncOverlay.authenticating");
            case "done":
                return $_("syncOverlay.complete", { default: "Sync complete" });
            default:
                return $_("syncOverlay.cloudSyncing");
        }
    }

    $: phaseLabel = getPhaseLabel($syncProgress.phase);
    $: detailMessage = $syncProgress.message && $syncProgress.message !== phaseLabel
        ? $syncProgress.message
        : "";
</script>

{#if delayedVisible && shouldShow}
    <div
        class="sync-toast"
        class:mobile={$isMobile}
        role="status"
        in:fly={{ y: 20, duration: 250 }}
        out:fade={{ duration: 180 }}
    >
        <div class="sync-card">
            <div class="sync-main">
                <div class="loader" aria-hidden="true">
                    <Icon name="loader" size={22} />
                </div>

                <div class="content">
                    <span class="label">{phaseLabel}</span>
                    {#if detailMessage}
                        <span class="detail">{detailMessage}</span>
                    {/if}
                    <div class="progress-wrapper">
                        {#if isDeterminate}
                            <progress
                                class="sync-progress-bar"
                                value={progressPercent}
                                max="100"
                                aria-label={phaseLabel}
                            ></progress>
                            <span class="percent">{progressPercent}%</span>
                        {:else}
                            <progress
                                class="sync-progress-bar"
                                aria-label={phaseLabel}
                            ></progress>
                        {/if}
                    </div>
                </div>
            </div>
        </div>
    </div>
{/if}

<style>
    .sync-toast {
        position: fixed;
        bottom: calc(var(--player-height, 96px) + 24px);
        left: 24px;
        z-index: var(--z-toast, 6000);
        pointer-events: none;
    }

    .sync-toast.mobile {
        bottom: calc(var(--bottom-chrome-inset, 64px) + 12px);
        left: calc(16px + var(--safe-area-left, 0px));
        right: calc(16px + var(--safe-area-right, 0px));
    }

    .sync-card {
        background: color-mix(in srgb, var(--bg-elevated) 92%, transparent);
        backdrop-filter: blur(12px);
        -webkit-backdrop-filter: blur(12px);
        border: 1px solid var(--border-subtle);
        border-radius: var(--radius-lg, 12px);
        padding: 12px 16px;
        box-shadow: var(--shadow-lg);
        min-width: 248px;
        max-width: 340px;
        pointer-events: auto;
    }

    .sync-toast.mobile .sync-card {
        max-width: none;
    }

    .sync-main {
        display: flex;
        align-items: center;
        gap: 14px;
    }

    .loader {
        width: 22px;
        height: 22px;
        color: var(--accent-primary);
        animation: spin 1s linear infinite;
        flex-shrink: 0;
        display: flex;
        align-items: center;
        justify-content: center;
    }

    @keyframes spin {
        from { transform: rotate(0deg); }
        to { transform: rotate(360deg); }
    }

    .content {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 4px;
    }

    .label {
        font-size: 0.85rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        letter-spacing: -0.01em;
    }

    .detail {
        font-size: 0.75rem;
        color: var(--text-secondary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .progress-wrapper {
        display: flex;
        align-items: center;
        gap: 10px;
        margin-top: 2px;
    }

    /* Native <progress> with custom determinate + indeterminate track/fill styling */
    .sync-progress-bar {
        appearance: none;
        -webkit-appearance: none;
        border: 0 solid;
        overflow: clip;
        container-type: inline-size;
        flex: 1;
        inline-size: 100%;
        block-size: 4px;
        --progress-bar-radius: 999px;
        --progress-bar-indeterminate-size: 32%;
        --progress-bar-indeterminate-animation-duration: 1.5s;
        border-radius: var(--progress-bar-radius);
        background: var(--surface-subtle-hover);
    }

    .sync-progress-bar:indeterminate {
        --progress-bar-animation: var(
            --progress-bar-indeterminate-animation,
            sync-progress-indeterminate var(--progress-bar-indeterminate-animation-duration) infinite linear
        );
    }

    .sync-progress-bar:dir(rtl) {
        --progress-bar-indeterminate-animation: sync-progress-indeterminate var(--progress-bar-indeterminate-animation-duration) infinite linear reverse;
    }

    .sync-progress-bar::-webkit-progress-bar {
        background: transparent;
    }

    .sync-progress-bar::-webkit-progress-value {
        background: var(--accent-primary);
        border-radius: var(--progress-bar-radius);
        transition: inline-size 0.3s ease;
        animation: var(--progress-bar-animation, revert-rule);
    }

    .sync-progress-bar::-moz-progress-bar {
        background: var(--accent-primary);
        border-radius: var(--progress-bar-radius);
        transition: inline-size 0.3s ease;
        animation: var(--progress-bar-animation, revert-rule);
    }

    @keyframes sync-progress-indeterminate {
        from, to {
            inline-size: var(--progress-bar-indeterminate-size);
            margin-right: auto;
        }
        from { translate: -100%; }
        to { translate: 100cqi; }
    }

    .percent {
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-bold);
        color: var(--text-secondary);
        font-variant-numeric: tabular-nums;
        min-width: 32px;
        text-align: right;
    }

    @media (prefers-reduced-motion: reduce) {
        .loader {
            animation: none;
        }

        .sync-progress-bar {
            --progress-bar-indeterminate-animation-duration: 10s;
        }
    }
</style>
