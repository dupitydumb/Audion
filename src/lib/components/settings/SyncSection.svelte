<script lang="ts">
  import { _ } from "svelte-i18n";
  import { syncStatus, isSyncing, triggerSync, isLoggedIn, isSupporter, isOnTrial, openSubscribePortal } from "$lib/stores/sync";
  import { addToast } from "$lib/stores/toast";
  import { trackCount, playlists } from "$lib/stores/library";
  import { slide } from "svelte/transition";
  import { createEventDispatcher } from "svelte";
  import Icon from "$lib/components/Icon.svelte";

  export let open: boolean = false;
  const dispatch = createEventDispatcher();

  let openingPortal = false;

  async function handleUpgradeClick() {
    if (openingPortal) return;
    openingPortal = true;
    try {
      await openSubscribePortal();
    } catch (err) {
      addToast(String(err), "error");
    } finally {
      openingPortal = false;
    }
  }

  $: isUnlimitedTier = $isSupporter || $isOnTrial;
  $: isLimitError = Boolean($syncStatus.last_error && /limit exceeded/i.test($syncStatus.last_error));
  $: libraryProgress = isUnlimitedTier ? 100 : Math.min(($trackCount / 100) * 100, 100);
  $: playlistProgress = isUnlimitedTier ? 100 : Math.min(($playlists.length / 3) * 100, 100);

  function formatTime(ms: number): string {
    if (!ms || ms === 0) return "0s";
    const seconds = Math.floor(ms / 1000);
    if (seconds < 60) return `${seconds}s`;
    const minutes = Math.floor(seconds / 60);
    const remainingSeconds = seconds % 60;
    if (remainingSeconds === 0) return `${minutes}m`;
    return `${minutes}m ${remainingSeconds}s`;
  }

  function formatLastSynced(isoString: string | null): string {
    if (!isoString) return $_('syncSection.notSyncedYet');
    try {
      const date = new Date(isoString);
      const now = new Date();
      const diffMs = now.getTime() - date.getTime();
      const diffSec = Math.floor(diffMs / 1000);
      const diffMin = Math.floor(diffSec / 60);
      const diffHour = Math.floor(diffMin / 60);
      if (diffSec < 60) return $_('syncStatus.justNow');
      if (diffMin < 60) return $_('syncStatus.minutesAgo', { values: { minutes: diffMin } });
      if (diffHour < 24) return $_('syncStatus.hoursAgo', { values: { hours: diffHour } });
      const day = String(date.getDate()).padStart(2, "0");
      const month = String(date.getMonth() + 1).padStart(2, "0");
      const year = date.getFullYear();
      return `${day}/${month}/${year}`;
    } catch (e) {
      console.error("Failed to format last sync date:", e);
      return isoString;
    }
  }

  const formatLastSyncedRelative = formatLastSynced;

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
    } catch (e) {
      console.warn("Failed to parse sync error JSON:", e);
    }
    return error.replace(/Request failed: \d+ [^—]+ — /, "");
  }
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
              class:is-error={Boolean($syncStatus.last_error)}
              class:is-pending={!$isSyncing && !$syncStatus.last_error && $syncStatus.pending_changes > 0}
              aria-hidden="true"
            ></span>
            <h3 class="setting-title">{$_('settings.libraryStatus')}</h3>
            <span class="sync-cadence-note">{$_('settings.autoEvery12h')}</span>
          </div>
          <span class="setting-description sync-status-meta" aria-live="polite">
            {#if $isSyncing}
              {$_('settings.syncingTracks')}
            {:else}
              {$_('settings.synced')} {formatLastSyncedRelative($syncStatus.last_sync_at)}
              {#if $syncStatus.pending_changes > 0}
                &middot; {$syncStatus.pending_changes} {$_('settings.pending')}
              {/if}
            {/if}
          </span>
        </div>

        <button
          type="button"
          class="btn-outline-compact sync-trigger-btn"
          on:click={() => triggerSync()}
          disabled={$isSyncing}
          aria-label={$_('settings.syncNow')}
        >
          <Icon name="refresh-cw" size={14} className={$isSyncing ? 'spin' : ''} />
          <span>{$isSyncing ? $_('settings.syncing') : $_('settings.syncNow')}</span>
        </button>
      </div>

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

      {#if $syncStatus.last_error}
        <div class="sync-error-banner">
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
                {#if $isLoggedIn && !$isSupporter}
                  <div class="error-actions">
                    <button
                      type="button"
                      class="btn-primary-compact sync-upgrade-btn"
                      disabled={openingPortal}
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

  .sync-trigger-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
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

  .sync-upgrade-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: none;
    cursor: pointer;
    padding: 8px 14px;
    font-size: 0.8125rem;
  }

  .sync-upgrade-btn:disabled {
    opacity: 0.65;
    cursor: wait;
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

  :global(html.layout-mobile) .sync-trigger-btn {
    width: 100%;
    min-height: 44px;
    justify-content: center;
  }

  @media (max-width: 340px) {
    .sync-stats-grid {
      grid-template-columns: 1fr;
    }
  }
</style>
