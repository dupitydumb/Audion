<script lang="ts">
    import {
        IS_PLAYSTORE,
        authState,
        customServerStatus,
        isLoggedIn,
        isOnTrial,
        isSupporter,
        isSyncing,
        openUpgradeModal,
        syncStatus,
        trialDaysLeft,
    } from "$lib/stores/sync";
    import { trackCount, playlists } from "$lib/stores/library";
    import { isMiniPlayer } from "$lib/stores/ui";
    import { isMobile } from "$lib/stores/mobile";
    import Icon from "$lib/components/Icon.svelte";
    import { _ } from "svelte-i18n";
    import { fade, fly } from "svelte/transition";

    const DISMISS_KEY = "audion_sync_nudge_dismissed";
    const VALUE_TRACK_MILESTONE = 100;
    const VALUE_PLAYLIST_MILESTONE = 3;

    let dismissedKey: string | null = loadDismissedKey();

    function loadDismissedKey(): string | null {
        try {
            return localStorage.getItem(DISMISS_KEY);
        } catch {
            return null;
        }
    }

    function dismiss(key: string) {
        dismissedKey = key;
        try {
            localStorage.setItem(DISMISS_KEY, key);
        } catch {
            // Storage may be unavailable in restricted contexts
        }
    }

    function handleUpgrade() {
        const context =
            nudgeKind === "limit"
                ? "limit"
                : nudgeKind === "value"
                  ? "value"
                  : "trial";
        openUpgradeModal(context);
    }

    $: isLimitError = Boolean(
        $syncStatus.last_error && /limit exceeded/i.test($syncStatus.last_error),
    );
    $: trialEndingSoon =
        $isOnTrial && $trialDaysLeft >= 0 && $trialDaysLeft <= 2;
    $: trialExpired =
        !$isSupporter &&
        $authState.trial_started_at !== null &&
        $trialDaysLeft === 0;
    $: isPaidSupporter = $isSupporter && !$isOnTrial;
    $: hasSyncedValueMilestone =
        !isPaidSupporter &&
        Boolean($syncStatus.last_sync_at) &&
        !$syncStatus.last_error &&
        ($trackCount >= VALUE_TRACK_MILESTONE ||
            $playlists.length >= VALUE_PLAYLIST_MILESTONE);

    $: nudgeKind = (() => {
        if (IS_PLAYSTORE || !$isLoggedIn || $customServerStatus.connected || $isMiniPlayer) {
            return null;
        }
        if (!$isSupporter && isLimitError) return "limit";
        if (trialEndingSoon) return "ending";
        if (trialExpired) return "expired";
        if (hasSyncedValueMilestone) return "value";
        return null;
    })();

    $: nudgeKey = nudgeKind
        ? nudgeKind === "ending"
            ? `ending:${$trialDaysLeft}`
            : nudgeKind === "value"
              ? "value:v1"
              : nudgeKind
        : null;

    $: visible = Boolean(
        nudgeKind && nudgeKey && dismissedKey !== nudgeKey && !$isSyncing,
    );

    $: message = (() => {
        if (nudgeKind === "limit") {
            return $_("syncNudge.limitReached", {
                default: "Free sync limit reached — upgrade to keep syncing.",
            });
        }
        if (nudgeKind === "ending") {
            return $trialDaysLeft <= 1
                ? $_("syncNudge.trialEndingToday", {
                      default: "Your cloud sync trial ends soon.",
                  })
                : $_("syncNudge.trialEndingDays", {
                      values: { days: $trialDaysLeft },
                      default: `${$trialDaysLeft} days left in your cloud sync trial.`,
                  });
        }
        if (nudgeKind === "value") {
            return $_("syncNudge.valueMilestone", {
                values: { tracks: $trackCount },
                default: `${$trackCount} tracks synced in Audion Cloud — lock in unlimited sync from $2.49/mo.`,
            });
        }
        return $_("syncNudge.trialExpired", {
            default: "Your trial ended. Upgrade to keep unlimited cloud sync.",
        });
    })();

    $: ctaLabel =
        nudgeKind === "value"
            ? $_("syncNudge.viewPlans", { default: "View Plans" })
            : $_("settings.upgradeOnWeb", { default: "Upgrade" });

    $: iconName =
        nudgeKind === "value"
            ? "sparkles"
            : nudgeKind === "ending"
              ? "clock"
              : "alert-circle";
</script>

{#if visible && nudgeKey}
    <aside
        class="trial-strip"
        class:mobile={$isMobile}
        class:is-warning={nudgeKind === "limit" || nudgeKind === "expired"}
        class:is-value={nudgeKind === "value"}
        role="status"
        aria-live="polite"
        in:fly={{ y: 16, duration: 220 }}
        out:fade={{ duration: 150 }}
    >
        <div class="trial-strip-card">
            <span class="trial-strip-icon" aria-hidden="true">
                <Icon name={iconName} size={16} />
            </span>
            <span class="trial-strip-message">{message}</span>
            <button
                type="button"
                class="trial-strip-cta"
                on:click={handleUpgrade}
            >
                {ctaLabel}
            </button>
            <button
                type="button"
                class="trial-strip-dismiss"
                on:click={() => dismiss(nudgeKey)}
                aria-label={$_("common.close", { default: "Dismiss" })}
                title={$_("common.close", { default: "Dismiss" })}
            >
                <Icon name="x" size={14} />
            </button>
        </div>
    </aside>
{/if}

<style>
    .trial-strip {
        position: fixed;
        bottom: calc(var(--player-height, 96px) + 16px);
        left: 24px;
        z-index: var(--z-toast, 6000);
        pointer-events: none;
    }

    .trial-strip.mobile {
        bottom: calc(var(--bottom-chrome-inset, 64px) + 12px);
        left: calc(12px + var(--safe-area-left, 0px));
        right: calc(12px + var(--safe-area-right, 0px));
    }

    .trial-strip-card {
        display: flex;
        align-items: center;
        gap: 10px;
        max-width: 460px;
        padding: 10px 10px 10px 12px;
        border-radius: var(--radius-lg, 12px);
        background: color-mix(in srgb, var(--bg-elevated) 92%, transparent);
        backdrop-filter: blur(16px);
        -webkit-backdrop-filter: blur(16px);
        border: 1px solid var(--border-subtle);
        box-shadow: var(--shadow-lg);
        pointer-events: auto;
    }

    .trial-strip.is-warning .trial-strip-card {
        border-color: color-mix(in srgb, var(--accent-warning, #ffae42) 40%, var(--border-subtle));
    }

    .trial-strip.is-value .trial-strip-card {
        border-color: color-mix(in srgb, var(--accent-primary) 42%, var(--border-subtle));
    }

    .trial-strip.mobile .trial-strip-card {
        max-width: none;
    }

    .trial-strip-icon {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        color: var(--accent-warning, #ffae42);
        flex-shrink: 0;
    }

    .trial-strip.is-value .trial-strip-icon {
        color: var(--accent-primary);
    }

    .trial-strip-message {
        font-size: 0.8125rem;
        line-height: 1.35;
        color: var(--text-primary);
        min-width: 0;
        flex: 1 1 auto;
    }

    .trial-strip-cta {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        padding: 6px 12px;
        border: none;
        border-radius: var(--radius-md, 8px);
        background: var(--accent-primary);
        color: var(--text-on-accent, #000);
        font-size: 0.75rem;
        font-weight: 700;
        cursor: pointer;
        white-space: nowrap;
        flex-shrink: 0;
        transition: background-color 0.15s ease, opacity 0.15s ease;
    }

    .trial-strip-cta:hover {
        background: var(--accent-hover);
    }

    .trial-strip-cta:focus-visible,
    .trial-strip-dismiss:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    .trial-strip-dismiss {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 28px;
        height: 28px;
        padding: 0;
        border: none;
        border-radius: var(--radius-sm, 6px);
        background: transparent;
        color: var(--text-subdued);
        cursor: pointer;
        flex-shrink: 0;
    }

    .trial-strip-dismiss:hover {
        background: var(--bg-highlight);
        color: var(--text-primary);
    }

    :global(html.layout-mobile) .trial-strip-cta {
        min-height: 44px;
        padding: 0 14px;
    }

    :global(html.layout-mobile) .trial-strip-dismiss {
        min-width: 44px;
        min-height: 44px;
    }
</style>
