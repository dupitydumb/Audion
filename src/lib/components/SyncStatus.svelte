<script lang="ts">
    import {
        syncStatus,
        syncProgress,
        nextRetryAt,
        isLoggedIn,
        isSupporter,
        isSyncing,
        triggerSync,
        retryFailedChanges,
        showLoginModal,
        openUpgradeModal,
        customServerStatus,
        formatSyncError,
        isLimitSyncError,
    } from "$lib/stores/sync";
    import { isOnline } from "$lib/stores/network";
    import { appSettings } from "$lib/stores/settings";
    import { addToast } from "$lib/stores/toast";
    import Icon from "$lib/components/Icon.svelte";
    import { _, locale } from "svelte-i18n";
    import { readable, get } from "svelte/store";

    /** Icon pixel size. Sidebar uses 16, mobile top bars pass 20-22. */
    export let size = 16;
    /**
     * "sidebar" is the compact header chip; "mobile" matches the 40px touch
     * targets in the mobile top bars.
     */
    export let variant: "sidebar" | "mobile" = "sidebar";

    // Relative labels ("2m ago") and retry countdowns age even when no status event arrives.
    const clock = readable(Date.now(), (set) => {
        const id = setInterval(() => set(Date.now()), 5_000);
        return () => clearInterval(id);
    });

    $: offlineMode = $isLoggedIn && Boolean($appSettings.offlineMode);
    $: offline = $isLoggedIn && (!$isOnline || offlineMode);
    $: hasFailed = $syncStatus.failed_changes > 0;
    $: hasError = Boolean($syncStatus.last_error) || hasFailed;

    function formatCountdown(targetMs: number | null, nowMs: number): string {
        if (!targetMs) return "";
        const secs = Math.max(1, Math.ceil((targetMs - nowMs) / 1000));
        if (secs < 60) return `${secs}s`;
        const mins = Math.ceil(secs / 60);
        return `${mins}m`;
    }

    async function handleClick() {
        if (!$isLoggedIn) {
            showLoginModal.set(true);
            return;
        }
        if (offlineMode) {
            addToast(
                $_("syncStatus.offlineModeHint", {
                    default: "Offline mode is enabled. Turn it off in Settings to sync.",
                }),
                "info",
            );
            return;
        }
        if (!$isOnline) {
            addToast(
                $_("syncStatus.offlineHint", {
                    default: "You're offline. Changes will sync when you're back online.",
                }),
                "info",
            );
            return;
        }
        if ($isSyncing) {
            return;
        }
        if ($syncStatus.last_error && isLimitSyncError($syncStatus.last_error)) {
            if (!$isSupporter && !$customServerStatus.connected) {
                openUpgradeModal("limit");
                return;
            }
        }

        if (hasFailed) {
            await retryFailedChanges();
        } else {
            await triggerSync();
        }

        const latestError = get(syncStatus).last_error;
        if (latestError) {
            addToast(
                formatSyncError(latestError) ||
                    $_("syncStatus.syncError", { default: "Sync failed" }),
                "error",
            );
        }
    }

    // Format the last sync time as relative (e.g., "2m ago")
    function formatLastSync(
        timestamp: string | null,
        currentLocale: string | null | undefined,
        t: typeof $_,
        nowMs: number,
    ): string {
        if (!timestamp) return t("syncStatus.never");

        const date = new Date(timestamp);
        const seconds = Math.floor(date.getTime() / 1000);
        if (isNaN(seconds)) return t("syncStatus.never");

        const now = Math.floor(nowMs / 1000);
        const diff = now - seconds;

        if (diff < 60) return t("syncStatus.justNow");
        if (diff < 3600) return t("syncStatus.minutesAgo", { values: { minutes: Math.floor(diff / 60) } });
        if (diff < 86400) return t("syncStatus.hoursAgo", { values: { hours: Math.floor(diff / 3600) } });

        return new Intl.DateTimeFormat(currentLocale || undefined, {
            day: "2-digit",
            month: "2-digit",
            year: "numeric",
        }).format(date);
    }

    $: progressPercent =
        $syncProgress.total > 0
            ? Math.min(100, Math.round(($syncProgress.current / $syncProgress.total) * 100))
            : 0;

    $: lastSyncLabel = formatLastSync($syncStatus.last_sync_at, $locale, $_, $clock);

    $: pendingText =
        $syncStatus.pending_changes > 0
            ? $_("syncStatus.pendingCount", {
                  values: { count: $syncStatus.pending_changes },
              })
            : "";

    $: failedText =
        $syncStatus.failed_changes > 0
            ? $_("syncStatus.failedCount", {
                  values: { count: $syncStatus.failed_changes },
                  default: `${$syncStatus.failed_changes} failed`,
              })
            : "";

    $: retryCountdown = formatCountdown($nextRetryAt, $clock);

    $: badgeCount = hasFailed ? $syncStatus.failed_changes : $syncStatus.pending_changes;
    $: badgeLabel = badgeCount > 99 ? "99+" : String(badgeCount);

    $: statusTitle = (() => {
        if (!$isLoggedIn) {
            return $_("syncStatus.signInToSync");
        }
        if (offlineMode) {
            const parts = [
                $_("syncStatus.offlineMode", { default: "Offline mode" }),
                $_("syncStatus.offlineModeHint", {
                    default: "Offline mode is enabled. Turn it off in Settings to sync.",
                }),
            ];
            if (pendingText) parts.push(pendingText);
            return parts.join(" • ");
        }
        if (offline) {
            const parts = [
                $_("syncStatus.offline", { default: "Offline" }),
                $_("syncStatus.offlineShort", {
                    default: "changes will sync when you're back online",
                }),
            ];
            if (pendingText) parts.push(pendingText);
            return parts.join(" • ");
        }
        if ($isSyncing) {
            return $syncProgress.message || $_("syncOverlay.synchronizing");
        }
        const parts = [
            $_("syncStatus.lastSynced", { values: { time: lastSyncLabel } }),
        ];
        if (pendingText) parts.push(pendingText);
        if (failedText) parts.push(failedText);
        if ($syncStatus.last_error) parts.push(formatSyncError($syncStatus.last_error));
        if (retryCountdown) {
            parts.push(
                $_("syncStatus.retryingIn", {
                    values: { time: retryCountdown },
                    default: `Retrying in ${retryCountdown}`,
                }),
            );
        }
        return parts.join(" • ");
    })();
</script>

<button
    type="button"
    class="sync-status"
    class:mobile={variant === "mobile"}
    class:logged-in={$isLoggedIn}
    class:syncing={$isSyncing}
    class:offline
    class:has-error={hasError}
    on:click={handleClick}
    title={statusTitle}
    aria-label={statusTitle}
    aria-busy={$isSyncing}
>
    {#if !$isLoggedIn}
        <!-- Cloud off icon (not logged in) -->
        <Icon name="cloud-off" size={size} className="icon cloud-off" />
    {:else if offline}
        <!-- Logged in but offline or in offline mode -->
        <Icon name="cloud-off" size={size} className="icon offline" />
        {#if $syncStatus.pending_changes > 0}
            <span class="badge">{badgeLabel}</span>
        {/if}
    {:else if $isSyncing}
        <!-- Spinning sync icon + progress text -->
        <Icon name="sync" size={size} spin={true} className="icon spinning" />
        {#if $syncProgress.message}
            <span class="progress-text">
                {#if $syncProgress.total > 0}
                    {progressPercent}%
                {:else}
                    …
                {/if}
            </span>
        {/if}
    {:else if hasError}
        <!-- Error icon, with failed/pending count badge when changes are queued -->
        <Icon name="alert-circle" size={size} className="icon error" />
        {#if badgeCount > 0}
            <span class="badge error-badge">{badgeLabel}</span>
        {/if}
    {:else if $syncStatus.pending_changes > 0}
        <!-- Pending changes indicator -->
        <Icon name="sync" size={size} className="icon pending" />
        <span class="badge">{badgeLabel}</span>
    {:else}
        <!-- Synced (check) icon -->
        <Icon name="check-circle" size={size} className="icon synced" />
    {/if}
</button>

<style>
    .sync-status {
        display: flex;
        align-items: center;
        justify-content: center;
        position: relative;
        cursor: pointer;
        padding: 6px;
        border: none;
        border-radius: 8px;
        background: transparent;
        color: inherit;
        font: inherit;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
        -webkit-tap-highlight-color: transparent;
    }

    .sync-status:hover {
        background: var(--bg-highlight);
    }

    .sync-status:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    .sync-status.mobile {
        min-width: 44px;
        min-height: 44px;
        padding: 8px;
        border-radius: var(--radius-full, 9999px);
    }

    .sync-status :global(.icon) {
        width: 15px;
        height: 15px;
        color: var(--text-subdued);
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
    }

    .sync-status.mobile :global(.icon) {
        width: 22px;
        height: 22px;
    }

    .sync-status:hover :global(.icon) {
        color: var(--text-secondary);
    }

    .sync-status :global(.icon.synced) {
        color: var(--accent-primary);
    }

    .sync-status :global(.icon.error) {
        color: var(--error-color);
    }

    .sync-status :global(.icon.pending) {
        color: var(--accent-warning, #ffae42);
    }

    .sync-status :global(.icon.cloud-off) {
        color: var(--text-subdued);
    }

    .sync-status :global(.icon.offline) {
        color: var(--text-subdued);
        opacity: 0.6;
    }

    .sync-status :global(.spinning) {
        animation: spin 1s linear infinite;
        color: var(--accent-primary) !important;
    }

    @keyframes spin {
        from { transform: rotate(0deg); }
        to { transform: rotate(360deg); }
    }

    .badge {
        position: absolute;
        top: 0px;
        right: 0px;
        background: var(--accent-warning, #ffae42);
        color: #000;
        font-size: 8px;
        font-weight: 800;
        min-width: 13px;
        height: 13px;
        border-radius: var(--radius-full);
        display: flex;
        align-items: center;
        justify-content: center;
        padding: 0 3px;
        line-height: 1;
        box-shadow: 0 0 0 2px var(--bg-base);
    }

    .sync-status.mobile .badge {
        top: 2px;
        right: 2px;
    }

    .badge.error-badge {
        background: var(--error-color);
        color: #fff;
    }

    .progress-text {
        font-size: 10px;
        font-weight: var(--font-weight-bold);
        color: var(--accent-primary);
        margin-left: 6px;
        white-space: nowrap;
        min-width: 28px;
        text-align: center;
        font-variant-numeric: tabular-nums;
        letter-spacing: -0.02em;
    }

    @media (prefers-reduced-motion: reduce) {
        .sync-status :global(.spinning) {
            animation: none;
        }
    }
</style>
