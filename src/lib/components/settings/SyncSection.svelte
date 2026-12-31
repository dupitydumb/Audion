<script lang="ts">
  import { _ } from "svelte-i18n";
  import { readable } from "svelte/store";
  import {
    IS_PLAYSTORE,
    syncStatus,
    syncProgress,
    nextRetryAt,
    isSyncing,
    triggerSync,
    retryFailedChanges,
    discardFailedChanges,
    forceFullSync,
    isLoggedIn,
    isSupporter,
    isOnTrial,
    openUpgradeModal,
    formatSyncError,
    isLimitSyncError,
  } from "$lib/stores/sync";
  import { isOnline } from "$lib/stores/network";
  import { appSettings } from "$lib/stores/settings";
  import { trackCount, playlists } from "$lib/stores/library";
  import Icon from "$lib/components/Icon.svelte";

  export let open: boolean = false;
  $: void open;

  // Keep relative timestamps and retry countdowns live while Settings is open.
  const clock = readable(Date.now(), (set) => {
    const id = setInterval(() => set(Date.now()), 5_000);
    return () => clearInterval(id);
  });

  let discardingFailed = false;

  function handleUpgradeClick() {
    openUpgradeModal(isLimitError ? "limit" : $isOnTrial ? "trial" : "general");
  }

  async function handleDiscardFailed() {
    if (discardingFailed) return;
    discardingFailed = true;
    try {
      await discardFailedChanges();
    } finally {
      discardingFailed = false;
    }
  }

  $: isUnlimitedTier = $isSupporter || $isOnTrial;
  $: isLimitError = isLimitSyncError($syncStatus.last_error);
  $: offlineMode = Boolean($appSettings.offlineMode);
  $: isOffline = !$isOnline || offlineMode;
  $: hasFailed = $syncStatus.failed_changes > 0;
  $: libraryProgress = isUnlimitedTier ? 100 : Math.min(($trackCount / 100) * 100, 100);
  $: playlistProgress = isUnlimitedTier ? 100 : Math.min(($playlists.length / 3) * 100, 100);

  $: syncProgressDeterminate = $syncProgress.total > 0;
  $: syncProgressPercent = syncProgressDeterminate
    ? Math.min(100, Math.round(($syncProgress.current / $syncProgress.total) * 100))
    : 0;

  function formatCountdown(targetMs: number | null, nowMs: number): string {
    if (!targetMs) return "";
    const secs = Math.max(1, Math.ceil((targetMs - nowMs) / 1000));
    if (secs < 60) return `${secs}s`;
    const mins = Math.ceil(secs / 60);
    return `${mins}m`;
  }

  $: retryCountdown = formatCountdown($nextRetryAt, $clock);

  $: cadenceLabel = (() => {
    if (offlineMode) return $_("settings.syncOfflineMode", { default: "Offline mode" });
    if (!$isOnline) return $_("syncStatus.offline", { default: "Offline" });
    if (retryCountdown) {
      return $_("settings.syncRetryingIn", {
        values: { time: retryCountdown },
        default: `Retrying in ${retryCountdown}`,
      });
    }
    return $_("settings.syncRealtime", { default: "Real-time" });
  })();

  function formatLastSynced(isoString: string | null, nowMs: number): string {
    if (!isoString) return $_("syncSection.notSyncedYet");
    try {
      const date = new Date(isoString);
      const diffMs = nowMs - date.getTime();
      if (isNaN(diffMs)) return $_("syncSection.notSyncedYet");
      const diffSec = Math.floor(diffMs / 1000);
      const diffMin = Math.floor(diffSec / 60);
      const diffHour = Math.floor(diffMin / 60);
      if (diffSec < 60) return $_("syncStatus.justNow");
      if (diffMin < 60) return $_("syncStatus.minutesAgo", { values: { minutes: diffMin } });
      if (diffHour < 24) return $_("syncStatus.hoursAgo", { values: { hours: diffHour } });
      const day = String(date.getDate()).padStart(2, "0");
      const month = String(date.getMonth() + 1).padStart(2, "0");
      const year = date.getFullYear();
      return `${day}/${month}/${year}`;
    } catch {
      return isoString;
    }
  }

  $: lastSyncedLabel = formatLastSynced($syncStatus.last_sync_at, $clock);
</script>

<section class="settings-section" aria-labelledby="sync-heading">
  <div class="section-header-row">
    <h2 class="settings-section-title" id="sync-heading">{$_('settings.sync', { default: 'Cloud Sync' })}</h2>
    <p class="settings-section-desc">{$_('settings.syncSubtitle', { default: 'Synchronize playlists, favorites, and listening stats' })}</p>
  </div>
  <div class="section-body">
    <div class="settings-card">
      <div class="sync-status-header">
        <div class="sync-status-info">
          <div class="sync-status-title-row">
            <span
              class="sync-status-dot"
              class:is-syncing={$isSyncing}
              class:is-offline={!$isSyncing && isOffline}
              class:is-error={!$isSyncing && !isOffline && (Boolean($syncStatus.last_error) || hasFailed)}
              class:is-pending={!$isSyncing && !isOffline && !$syncStatus.last_error && !hasFailed && $syncStatus.pending_changes > 0}
              aria-hidden="true"
            ></span>
            <h3 class="setting-title">{$_('settings.libraryStatus')}</h3>
            <span class="sync-cadence-note">{cadenceLabel}</span>
          </div>
          <span class="setting-description sync-status-meta" role="status">
            {#if $isSyncing}
              {$syncProgress.message || $_('settings.syncingTracks')}
            {:else if offlineMode}
              {$_('syncStatus.offlineModeHint', { default: 'Offline mode is enabled. Turn it off in Settings to sync.' })}
            {:else if !$isOnline}
              {$_('syncStatus.offlineHint', { default: "You're offline. Changes will sync when you're back online." })}
            {:else}
              {$_('settings.synced')} {lastSyncedLabel}
              {#if $syncStatus.pending_changes > 0}
                &middot; {$syncStatus.pending_changes} {$_('settings.pending')}
              {/if}
            {/if}
          </span>
        </div>

        <div class="sync-actions-group">
          <button
            type="button"
            class="btn-outline-compact sync-trigger-btn"
            on:click={() => triggerSync()}
            disabled={$isSyncing || isOffline}
            aria-label={$_('settings.syncNow')}
          >
            <Icon name="refresh-cw" size={14} className={$isSyncing ? 'spin' : ''} />
            <span>{$isSyncing ? $_('settings.syncing') : $_('settings.syncNow')}</span>
          </button>

          <button
            type="button"
            class="btn-outline-compact sync-resync-btn"
            on:click={() => forceFullSync()}
            disabled={$isSyncing || isOffline}
            title={$_('settings.syncFullResync', { default: 'Full resync' })}
          >
            <span>{$_('settings.syncFullResync', { default: 'Full resync' })}</span>
          </button>
        </div>
      </div>

      {#if $isSyncing}
        <div class="sync-inline-progress">
          {#if syncProgressDeterminate}
            <progress
              class="sync-inline-bar"
              value={syncProgressPercent}
              max="100"
              aria-label={$syncProgress.message || $_('settings.syncingTracks')}
            ></progress>
            <span class="sync-inline-percent">{syncProgressPercent}%</span>
          {:else}
            <progress
              class="sync-inline-bar"
              aria-label={$syncProgress.message || $_('settings.syncingTracks')}
            ></progress>
          {/if}
        </div>
      {/if}

      <div class="divider"></div>

      {#if isUnlimitedTier}
        <div class="sync-stats-grid" role="group" aria-label={$_('settings.usageLimits', { default: 'Usage Limits' })}>
          <div class="sync-stat-cell">
            <span class="sync-stat-label">{$_('common.tracks')}</span>
            <div class="sync-stat-value-row">
              <span class="sync-stat-value">{$trackCount.toLocaleString()}</span>
              <span class="sync-stat-cap">{$_('settings.unlimited', { default: 'Unlimited' })}</span>
            </div>
          </div>
          <div class="sync-stat-cell">
            <span class="sync-stat-label">{$_('sidebar.playlists')}</span>
            <div class="sync-stat-value-row">
              <span class="sync-stat-value">{$playlists.length.toLocaleString()}</span>
              <span class="sync-stat-cap">{$_('settings.unlimited', { default: 'Unlimited' })}</span>
            </div>
          </div>
        </div>
      {:else}
        <div class="tier-limits" role="group" aria-label={$_('settings.usageLimits', { default: 'Usage Limits' })}>
          <div class="tier-limit-item">
            <div class="limit-header">
              <span id="limit-label-music" class="sync-stat-label">{$_('common.tracks')}</span>
              <span class="sync-quota-value" class:is-near={libraryProgress >= 85} class:is-full={libraryProgress >= 100}>
                {$trackCount} / 100
              </span>
            </div>
            <div class="limit-bar-thick-wrap" role="progressbar" aria-valuenow={$trackCount} aria-valuemin="0" aria-valuemax={100} aria-labelledby="limit-label-music">
              <div
                class="limit-bar-thick"
                class:is-near={libraryProgress >= 85 && libraryProgress < 100}
                class:is-full={libraryProgress >= 100}
                style="width: {libraryProgress}%"
              ></div>
            </div>
          </div>

          <div class="tier-limit-item">
            <div class="limit-header">
              <span id="limit-label-playlists" class="sync-stat-label">{$_('sidebar.playlists')}</span>
              <span class="sync-quota-value" class:is-near={playlistProgress >= 85} class:is-full={playlistProgress >= 100}>
                {$playlists.length} / 3
              </span>
            </div>
            <div class="limit-bar-thick-wrap" role="progressbar" aria-valuenow={$playlists.length} aria-valuemin="0" aria-valuemax={3} aria-labelledby="limit-label-playlists">
              <div
                class="limit-bar-thick"
                class:is-near={playlistProgress >= 85 && playlistProgress < 100}
                class:is-full={playlistProgress >= 100}
                style="width: {playlistProgress}%"
              ></div>
            </div>
          </div>
        </div>
      {/if}

      {#if hasFailed}
        <div class="sync-error-banner sync-failed-banner" role="alert">
          <div class="error-content">
            <Icon name="alert-circle" size="lg" className="error-icon" />
            <div class="error-text">
              <span class="error-message">
                {$_('settings.syncFailedCount', {
                  values: { count: $syncStatus.failed_changes },
                  default: `${$syncStatus.failed_changes} changes could not be synced after multiple retries.`,
                })}
              </span>
              <div class="error-actions failed-actions">
                <button
                  type="button"
                  class="btn-outline-compact"
                  disabled={$isSyncing || isOffline}
                  on:click={() => retryFailedChanges()}
                >
                  <Icon name="refresh-cw" size={14} />
                  <span>{$_('settings.syncRetryFailed', { default: 'Retry failed' })}</span>
                </button>
                <button
                  type="button"
                  class="btn-outline-compact danger-btn"
                  disabled={$isSyncing || discardingFailed}
                  on:click={handleDiscardFailed}
                >
                  <span>{$_('settings.syncDiscardFailed', { default: 'Discard' })}</span>
                </button>
              </div>
            </div>
          </div>
        </div>
      {/if}

      {#if $syncStatus.last_error}
        <div class="sync-error-banner" role="alert">
          <div class="error-content">
            <Icon name="alert-circle" size="lg" className="error-icon" />
            <div class="error-text">
              <span class="error-message">
                {#if isLimitError}
                  {$_('settings.limitExceeded')}
                {:else}
                  {formatSyncError($syncStatus.last_error)}
                {/if}
              </span>
              {#if isLimitError}
                <p class="error-hint">
                  {$_('settings.limitExceededDesc')}
                </p>
                {#if !IS_PLAYSTORE && $isLoggedIn && !$isSupporter}
                  <div class="error-actions">
                    <button
                      type="button"
                      class="btn-primary-compact sync-upgrade-btn"
                      on:click={handleUpgradeClick}
                    >
                      <Icon name="external-link" size={14} />
                      <span>{$_('settings.upgradeOnWeb', { default: 'Upgrade on Web' })}</span>
                    </button>
                  </div>
                {/if}
              {/if}
            </div>
          </div>
        </div>
      {/if}
    </div>
  </div>
</section>

<style>
  .sync-status-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    width: 100%;
  }

  .sync-status-info {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }

  .sync-status-title-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .sync-status-dot {
    width: 8px;
    height: 8px;
    border-radius: var(--radius-full);
    background: var(--accent-primary);
    flex-shrink: 0;
  }

  .sync-status-dot.is-syncing {
    background: var(--accent-primary);
    animation: sync-dot-pulse 1.2s ease-in-out infinite;
  }

  .sync-status-dot.is-offline {
    background: var(--text-subdued);
  }

  .sync-status-dot.is-pending {
    background: var(--accent-warning, #ffae42);
  }

  .sync-status-dot.is-error {
    background: var(--accent-error, #f15e6c);
  }

  @keyframes sync-dot-pulse {
    0%, 100% { opacity: 1; }
    50% { opacity: 0.35; }
  }

  .sync-cadence-note {
    font-size: 0.75rem;
    color: var(--text-subdued);
    font-variant-numeric: tabular-nums;
  }

  .sync-status-meta {
    font-variant-numeric: tabular-nums;
  }

  .sync-actions-group {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .sync-trigger-btn,
  .sync-resync-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }

  .sync-inline-progress {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 10px;
    width: 100%;
  }

  .sync-inline-bar {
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

  .sync-inline-bar:indeterminate {
    --progress-bar-animation: var(
      --progress-bar-indeterminate-animation,
      sync-section-indeterminate var(--progress-bar-indeterminate-animation-duration) infinite linear
    );
  }

  .sync-inline-bar:dir(rtl) {
    --progress-bar-indeterminate-animation: sync-section-indeterminate var(--progress-bar-indeterminate-animation-duration) infinite linear reverse;
  }

  .sync-inline-bar::-webkit-progress-bar {
    background: transparent;
  }

  .sync-inline-bar::-webkit-progress-value {
    background: var(--accent-primary);
    border-radius: var(--progress-bar-radius);
    transition: inline-size 0.3s ease;
    animation: var(--progress-bar-animation, revert-rule);
  }

  .sync-inline-bar::-moz-progress-bar {
    background: var(--accent-primary);
    border-radius: var(--progress-bar-radius);
    transition: inline-size 0.3s ease;
    animation: var(--progress-bar-animation, revert-rule);
  }

  @keyframes sync-section-indeterminate {
    from, to {
      inline-size: var(--progress-bar-indeterminate-size);
      margin-right: auto;
    }
    from { translate: -100%; }
    to { translate: 100cqi; }
  }

  .sync-inline-percent {
    font-size: 0.75rem;
    font-weight: 600;
    color: var(--text-secondary);
    font-variant-numeric: tabular-nums;
    min-width: 32px;
    text-align: right;
  }

  .sync-stats-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
    width: 100%;
  }

  .sync-stat-cell {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 10px 12px;
    border-radius: var(--radius-md, 8px);
    background: var(--surface-subtle);
    border: 1px solid var(--border-subtle);
  }

  .sync-stat-label {
    font-size: 0.75rem;
    color: var(--text-subdued);
    font-weight: 500;
  }

  .sync-stat-value-row {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
  }

  .sync-stat-value,
  .sync-quota-value {
    font-size: 0.9375rem;
    font-weight: 600;
    color: var(--text-primary);
    font-variant-numeric: tabular-nums;
  }

  .sync-quota-value {
    font-size: 0.75rem;
  }

  .sync-quota-value.is-near {
    color: var(--accent-warning, #ffae42);
  }

  .sync-quota-value.is-full {
    color: var(--accent-error, #f15e6c);
  }

  .sync-stat-cap {
    font-size: 0.75rem;
    color: var(--text-subdued);
  }

  .limit-bar-thick.is-near {
    background: var(--accent-warning, #ffae42);
  }

  .limit-bar-thick.is-full {
    background: var(--accent-error, #f15e6c);
  }

  .error-actions {
    margin-top: 10px;
  }

  .failed-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .failed-actions button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .danger-btn {
    color: var(--accent-error, #f15e6c);
  }

  .sync-upgrade-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: none;
    cursor: pointer;
    padding: 8px 14px;
    font-size: 0.8125rem;
  }

  :global(html.layout-mobile) .sync-upgrade-btn {
    width: 100%;
    min-height: 44px;
    justify-content: center;
  }

  :global(html.layout-mobile) .sync-status-header {
    flex-direction: column;
    align-items: stretch;
  }

  :global(html.layout-mobile) .sync-actions-group {
    width: 100%;
    flex-direction: column;
  }

  :global(html.layout-mobile) .sync-trigger-btn,
  :global(html.layout-mobile) .sync-resync-btn,
  :global(html.layout-mobile) .failed-actions button {
    width: 100%;
    min-height: 44px;
    justify-content: center;
  }

  @media (max-width: 340px) {
    .sync-stats-grid {
      grid-template-columns: 1fr;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .sync-status-dot.is-syncing {
      animation: none;
    }

    .sync-inline-bar {
      --progress-bar-indeterminate-animation-duration: 10s;
    }
  }
</style>
