<script lang="ts">
    import {
        syncStatus,
        syncProgress,
        isLoggedIn,
        isSupporter,
        isSyncing,
        triggerSync,
        showLoginModal,
        openSubscribePortal,
        customServerStatus,
    } from "$lib/stores/sync";
    import { confirm } from "$lib/stores/dialogs";
    import { isOnline } from "$lib/stores/network";
    import { addToast } from "$lib/stores/toast";
    import Icon from "$lib/components/Icon.svelte";
    import { _, locale } from "svelte-i18n";
    import { readable } from "svelte/store";

    /** Icon pixel size. Sidebar uses 16, mobile top bars pass 20–22. */
    export let size = 16;
    /**
     * "sidebar" is the compact header chip; "mobile" matches the 40px touch
     * targets in the mobile top bars.
     */
    export let variant: "sidebar" | "mobile" = "sidebar";

    // Relative labels ("2m ago") must age even when no status event arrives.
    const clock = readable(Date.now(), (set) => {
        const id = setInterval(() => set(Date.now()), 30_000);
        return () => clearInterval(id);
    });

    $: offline = $isLoggedIn && !$isOnline;

    async function handleClick() {
        if (!$isLoggedIn) {
            showLoginModal.set(true);
            return;
        }
        if (!$isOnline) {
            addToast(
                $_("syncStatus.offlineHint", {
                    default: "You're offline — changes will sync when you're back online.",
                }),
                "info",
            );
            return;
        }
        if ($syncStatus.last_error) {
            const isLimitError = /limit exceeded/i.test($syncStatus.last_error);
            if (isLimitError && !$isSupporter && !$customServerStatus.connected) {
                const shouldUpgrade = await confirm(
                    $_("settings.limitExceededDesc", {
                        default: "Your free cloud sync plan is limited to 100 tracks and 3 playlists. Upgrade on the web to keep syncing across devices.",
                    }),
                    {
                        title: $_("settings.limitExceeded", { default: "Sync Limit Reached" }),
                        confirmLabel: $_("settings.upgradeOnWeb", { default: "Upgrade on Web" }),
                        cancelLabel: $_("common.close", { default: "Close" }),
                    },
                );
                if (shouldUpgrade) {
                    try {
                        await openSubscribePortal();
                    } catch (err) {
                        addToast(String(err), "error");
                    }
                }
                return;
            }
            addToast(
                formatSyncError($syncStatus.last_error) ||
                    $_("syncStatus.syncError", { default: "Sync failed" }),
                "error",
            );
        }
        triggerSync();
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

    function formatSyncError(error: string | null): string {
        if (!error) return "";
        try {
            if (error.includes("{") && error.includes("}")) {
                const jsonStart = error.indexOf("{");
                const jsonEnd = error.lastIndexOf("}") + 1;
                const jsonStr = error.substring(jsonStart, jsonEnd);
                const parsed = JSON.parse(jsonStr);
                if (parsed.details) return parsed.details;
                if (parsed.error) return parsed.error;
            }
        } catch (e) { /* ignore */ }
        return error.replace(/Request failed: \d+ [^—]+ — /, "");
    }

    $: progressPercent =
        $syncProgress.total > 0
            ? Math.round(($syncProgress.current / $syncProgress.total) * 100)
            : 0;

    $: lastSyncLabel = formatLastSync($syncStatus.last_sync_at, $locale, $_, $clock);

    $: pendingText =
        $syncStatus.pending_changes > 0
            ? $_("syncStatus.pendingCount", {
                  values: { count: $syncStatus.pending_changes },
              })
            : "";

    $: pendingLabel = $syncStatus.pending_changes > 99 ? "99+" : String($syncStatus.pending_changes);

    $: statusTitle = (() => {
        if (!$isLoggedIn) {
            return $_("syncStatus.signInToSync");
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
        if ($syncStatus.last_error) parts.push(formatSyncError($syncStatus.last_error));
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
    class:has-error={!!$syncStatus.last_error}
    on:click={handleClick}
    title={statusTitle}
    aria-label={statusTitle}
>
    {#if !$isLoggedIn}
        <!-- Cloud off icon (not logged in) -->
        <Icon name="cloud-off" size={size} className="icon cloud-off" />
    {:else if offline}
        <!-- Logged in but the device has no connection -->
        <Icon name="cloud-off" size={size} className="icon offline" />
        {#if $syncStatus.pending_changes > 0}
            <span class="badge">{pendingLabel}</span>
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
    {:else if $syncStatus.last_error}
        <!-- Error icon, with pending count when changes are queued behind it -->
        <Icon name="alert-circle" size={size} className="icon error" />
        {#if $syncStatus.pending_changes > 0}
            <span class="badge error-badge">{pendingLabel}</span>
        {/if}
    {:else if $syncStatus.pending_changes > 0}
        <!-- Pending changes dot -->
        <Icon name="sync" size={size} className="icon pending" />
        <span class="badge">{pendingLabel}</span>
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
        width: 40px;
        height: 40px;
        padding: 8px;
        border-radius: var(--radius-full, 9999px);
    }

    .sync-status :global(.icon) {
        width: 15px; /* Slightly smaller for elegance */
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
        animation: spin 1s linear infinite, glow-pulse 2s ease-in-out infinite;
        color: var(--accent-primary) !important;
    }

    @keyframes spin {
        from { transform: rotate(0deg); }
        to { transform: rotate(360deg); }
    }

    @keyframes glow-pulse {
        0%, 100% { filter: drop-shadow(0 0 1px var(--accent-primary)); opacity: 0.8; }
        50% { filter: drop-shadow(0 0 4px var(--accent-primary)); opacity: 1; }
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
        top: 1px;
        right: 1px;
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
