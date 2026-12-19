<script lang="ts">
  import { _ } from "svelte-i18n";
  import { authState, isLoggedIn, isSupporter, isOnTrial, trialDaysLeft, showLoginModal, loginModalMode, logout, openSubscribePortal, refreshSupporterStatus, customServerStatus, disconnectCustomServer, serverStats, refreshServerStats, triggerServerScan } from "$lib/stores/sync";
  import { audioGetCacheStats, audioClearCache, audioSetCacheLimit, type AudioCacheStats } from "$lib/api/tauri";
  import { addToast } from "$lib/stores/toast";
  import { appSettings } from "$lib/stores/settings";
  import { slide } from "svelte/transition";
  import { createEventDispatcher } from "svelte";
  import Icon from "$lib/components/Icon.svelte";
  import SettingToggle from "./SettingToggle.svelte";

  export let open: boolean = false;
  const dispatch = createEventDispatcher();

  $: accountDisplayName =
    $authState.name?.trim() ||
    ($authState.email ? $authState.email.split("@")[0] : "User");
  $: accountEmail = $authState.email || "No email";
  $: accountInitial = (accountDisplayName || "U").charAt(0).toUpperCase();

  import { confirm } from "$lib/stores/dialogs";

  let scanningServer = false;
  let cacheStats: AudioCacheStats | null = null;
  let clearingCache = false;
  let refreshingStatus = false;
  let openingPortal = false;

  async function handleOpenSubscribePortal() {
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

  async function handleRefreshSupporterStatus() {
    if (refreshingStatus) return;
    refreshingStatus = true;
    try {
      await refreshSupporterStatus();
      addToast($_("settings.statusRefreshed", { default: "Supporter status updated" }), "info");
    } catch (err) {
      addToast(String(err), "error");
    } finally {
      refreshingStatus = false;
    }
  }
  $: if (open && $customServerStatus.connected && !$serverStats) {
    refreshServerStats();
  }
  $: if (open && $customServerStatus.connected && !cacheStats) {
    refreshCacheStats();
  }

  async function refreshCacheStats() {
    try {
      cacheStats = await audioGetCacheStats();
    } catch (_) {
      cacheStats = null;
    }
  }

  async function handleCacheLimitChange(e: Event) {
    const val = Number((e.currentTarget as HTMLSelectElement).value);
    appSettings.setAudioCacheMaxMb(val);
    try {
      await audioSetCacheLimit(val);
      await refreshCacheStats();
    } catch (err) {
      addToast(err instanceof Error ? err.message : String(err), 'error');
    }
  }

  async function handleClearAudioCache() {
    if (clearingCache) return;
    clearingCache = true;
    try {
      const res = await audioClearCache();
      addToast(
        $_('settings.audioCacheCleared', {
          values: { count: res.removed_count, size: formatBytes(res.freed_bytes) },
          default: `Cleared ${res.removed_count} cached tracks (${formatBytes(res.freed_bytes)})`,
        }),
        'success',
      );
      await refreshCacheStats();
    } catch (err) {
      addToast(err instanceof Error ? err.message : String(err), 'error');
    } finally {
      clearingCache = false;
    }
  }

  function formatBytes(bytes: number): string {
    if (!bytes) return "0 B";
    const units = ["B", "KB", "MB", "GB", "TB"];
    const i = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
    return `${(bytes / Math.pow(1024, i)).toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
  }

  async function handleRescanServer() {
    if (scanningServer) return;
    scanningServer = true;
    try {
      await triggerServerScan();
      addToast($_('settings.serverScanStarted', { default: 'Server library scan started' }), 'success');
      setTimeout(() => refreshServerStats(), 3000);
    } catch (e) {
      addToast(e instanceof Error ? e.message : String(e), 'error');
    } finally {
      scanningServer = false;
    }
  }

  function formatSupporterUntil(ts: number | null): string {
    if (ts === null) return $_('settings.activeSubscription');
    const d = new Date(ts);
    return d.toLocaleDateString(undefined, {
      year: "numeric",
      month: "long",
      day: "numeric",
    });
  }
</script>

<section class="settings-section" aria-labelledby="account-heading">
  <div class="section-body">
    {#if $customServerStatus.connected}
      <div class="settings-card">
          <div class="account-profile-row" id="setting-custom-server">
            <div class="avatar avatar-placeholder">S</div>
            <div class="account-details">
              <span class="setting-title">{$_('settings.selfHostedServer')}</span>
              <span class="setting-description">{$_('settings.urlLabel')} {$customServerStatus.url}</span>
              <span class="setting-description">{$_('settings.userLabel')} {$customServerStatus.user || $_('common.unknown')}</span>
              {#if $serverStats}
                <span class="setting-description">
                  {$serverStats.total_tracks} tracks · {$serverStats.total_albums} albums · {formatBytes($serverStats.total_size_bytes)}
                </span>
              {/if}
            </div>
            <div class="server-profile-actions">
              <button
                class="btn-outline-compact"
                disabled={scanningServer}
                on:click={handleRescanServer}
              >{scanningServer ? $_('common.scanning', { default: 'Scanning...' }) : $_('settings.rescanServer', { default: 'Rescan Library' })}</button>
              <button
                class="btn-outline-compact"
                on:click={async () => {
                  const ok = await confirm(
                    $_('settings.disconnectServerConfirm'),
                    { title: $_('settings.disconnectServerTitle') },
                  );
                  if (ok) disconnectCustomServer();
                }}
                aria-label={$_('settings.disconnectServerTitle')}
              >{$_('settings.disconnect')}</button>
            </div>
          </div>

          <div class="divider"></div>

          <div class="toggle-container">
            <div class="toggle-info">
              <span class="setting-title">{$_('settings.streamServerTracks')}</span>
              <span class="setting-description">{$_('settings.streamServerTracksDesc')}</span>
              <span class="setting-description" style="color: var(--accent-warning, #ffae42); margin-top: 4px;">
                {$_('settings.streamHtml5Warning')}
              </span>
            </div>
            <SettingToggle
              checked={$appSettings.streamServerTracks}
              label={$_('settings.toggleStreamServerTracks', { default: 'Toggle Stream Server Tracks' })}
              on:change={(e) => appSettings.setStreamServerTracks(e.detail)}
            />
          </div>

          <div class="divider"></div>

          <div class="server-cache-row">
            <div class="toggle-info">
              <span class="setting-title">{$_('settings.audioCacheLimit', { default: 'Audio cache limit' })}</span>
              <span class="setting-description">
                {#if cacheStats}
                  {$_('settings.audioCacheUsage', {
                    values: {
                      size: formatBytes(cacheStats.total_bytes),
                      count: cacheStats.entry_count,
                    },
                    default: `Using ${formatBytes(cacheStats.total_bytes)} (${cacheStats.entry_count} cached tracks)`,
                  })}
                {:else}
                  {$_('settings.audioCacheLimitDesc', {
                    default: 'Maximum disk space for cached server tracks before oldest tracks are evicted.',
                  })}
                {/if}
              </span>
            </div>
            <div class="server-cache-controls">
              <select
                class="setting-select"
                value={$appSettings.audioCacheMaxMb}
                on:change={handleCacheLimitChange}
                aria-label={$_('settings.audioCacheLimit', { default: 'Audio cache limit' })}
              >
                <option value={512}>512 MB</option>
                <option value={1024}>1 GB</option>
                <option value={2048}>2 GB</option>
                <option value={5120}>5 GB</option>
                <option value={10240}>10 GB</option>
                <option value={0}>{$_('settings.unlimited', { default: 'Unlimited' })}</option>
              </select>
              <button
                class="btn-secondary"
                on:click={handleClearAudioCache}
                disabled={clearingCache}
              >
                {clearingCache ? $_('settings.clearing', { default: 'Clearing...' }) : $_('settings.clearCache', { default: 'Clear' })}
              </button>
            </div>
          </div>
      </div>
    {:else if $isLoggedIn}
      <div class="settings-card">
          <div class="account-profile-row" id="setting-account-profile">
            {#if $authState.avatar_url}
              <img
                src={$authState.avatar_url}
                alt="Profile"
                class="avatar"
                referrerpolicy="no-referrer"
                crossorigin="anonymous"
              />
            {:else}
              <div class="avatar avatar-placeholder">{accountInitial}</div>
            {/if}
            <div class="account-details">
              <div class="account-name-row">
                <span class="setting-title">{accountDisplayName}</span>
                {#if $isOnTrial}
                  <span class="account-tier-badge trial">
                    {$_('settings.trialBadge', { default: 'TRIAL' })}
                  </span>
                {:else if $isSupporter}
                  <span class="account-tier-badge pro">
                    {$_('settings.proBadge', { default: 'PRO' })}
                  </span>
                {:else}
                  <span class="account-tier-badge free">
                    {$_('settings.freeBadge', { default: 'FREE' })}
                  </span>
                {/if}
              </div>
              <span class="setting-description">{accountEmail}</span>
            </div>
            <button
              class="btn-outline-compact"
              on:click={async () => {
                const ok = await confirm(
                  $_('settings.logoutConfirm', { default: 'Are you sure you want to log out? Unsynced changes will be lost.' }),
                  { title: $_('settings.logout') },
                );
                if (ok) logout();
              }}
              aria-label={$_('settings.logout')}
            >{$_('settings.logout')}</button>
          </div>

          <div class="account-plan-strip" class:is-pro={$isSupporter && !$isOnTrial} class:is-trial={$isOnTrial}>
            <div class="plan-strip-main">
              <span class="plan-strip-icon" aria-hidden="true">
                <Icon name={$isOnTrial ? "clock" : $isSupporter ? "check-circle" : "cloud"} size={16} />
              </span>
              <div class="plan-strip-text">
                <span class="plan-strip-title">
                  {#if $isOnTrial}
                    {$_('settings.trialPlan', { default: '7-Day Free Trial' })} &middot; {$trialDaysLeft} {$_('settings.daysLeft', { default: 'days left' })}
                  {:else if $isSupporter}
                    {$_('settings.proPlanTitle', { default: 'Audion Pro' })} &middot;
                    {#if $authState.supporter_until}
                      {$_('settings.supporterUntil')} {formatSupporterUntil($authState.supporter_until)}
                    {:else}
                      {$_('settings.activeSubscription')}
                    {/if}
                  {:else}
                    {$_('settings.freePlan')}
                  {/if}
                </span>
                <span class="plan-strip-sub">
                  {#if $isSupporter}
                    {$_('settings.proPlanDesc', { default: 'Unlimited tracks, playlists, and cloud sync across devices.' })}
                  {:else}
                    {$_('settings.freePlanDesc', { default: 'Up to 100 tracks and 3 playlists synced.' })}
                  {/if}
                </span>
              </div>
            </div>
            <div class="plan-strip-actions">
              <button
                type="button"
                class={$isSupporter && !$isOnTrial ? "btn-outline-compact" : "btn-primary-compact account-upgrade-btn"}
                disabled={openingPortal}
                on:click={handleOpenSubscribePortal}
              >
                <Icon name="external-link" size={13} />
                <span>
                  {$isSupporter && !$isOnTrial
                    ? $_('settings.manageSupportWeb', { default: 'Manage Support' })
                    : $_('settings.upgradeOnWeb', { default: 'Upgrade on Web' })}
                </span>
              </button>
              <button
                type="button"
                class="btn-outline-compact btn-icon-label"
                disabled={refreshingStatus}
                on:click={handleRefreshSupporterStatus}
                aria-label={$_('settings.refreshStatus', { default: 'Refresh Status' })}
              >
                <Icon name="refresh-cw" size={13} className={refreshingStatus ? 'spin' : ''} />
                <span>
                  {refreshingStatus
                    ? $_('settings.refreshingStatus', { default: 'Refreshing...' })
                    : $_('settings.refreshStatus', { default: 'Refresh' })}
                </span>
              </button>
            </div>
          </div>
      </div>
    {:else}
      <div class="account-options-grid">
        <div class="account-option-card" id="setting-account-profile">
          <div class="option-header">
            <div class="option-icon accent">
              <Icon name="cloud" size="lg" />
            </div>
            <div class="option-title-group" style="display: flex; align-items: center; justify-content: space-between; width: 100%; gap: var(--spacing-sm);">
              <h3 class="option-title">{$_('settings.cloudSync')}</h3>
              <span class="pill-badge accent" style="white-space: nowrap; font-size: 0.6875rem;">{$_('auth.cloudSyncBadge', { default: '7-Day Trial' })}</span>
            </div>
          </div>
          <p class="option-description">
            {$_('settings.cloudSyncDesc')}
          </p>
          <button
            class="btn-outline-compact btn-full-width"
            style="margin-top: auto;"
            on:click={() => { loginModalMode.set("oauth"); showLoginModal.set(true); }}
            aria-label={$_('settings.signInWithOauth', { default: 'Sign in with Google / GitHub' })}
          >{$_('settings.signInWithOauth', { default: 'Sign in with Google / GitHub' })}</button>
        </div>

        <div class="account-option-card" id="setting-custom-server">
          <div class="option-header">
            <div class="option-icon">
              <Icon name="server" size="lg" />
            </div>
            <div class="option-title-group" style="display: flex; align-items: center; justify-content: space-between; width: 100%; gap: var(--spacing-sm);">
              <h3 class="option-title">{$_('settings.customServer')}</h3>
              <span class="pill-badge" style="white-space: nowrap; font-size: 0.6875rem;">{$_('auth.selfHostedBadge', { default: 'Self-Hosted' })}</span>
            </div>
          </div>
          <p class="option-description">
            {$_('settings.customServerDesc')}
          </p>
          <button
            class="btn-outline-compact btn-full-width"
            style="margin-top: auto;"
            on:click={() => { loginModalMode.set("custom_server"); showLoginModal.set(true); }}
            aria-label={$_('settings.connectServer')}
          >{$_('settings.connectServer')}</button>
        </div>
      </div>

      <div class="settings-footer-link-row">
        <span>{$_('settings.runOwnServer', { default: 'Run your own Audion Server' })}</span>
        <a
          href="https://github.com/dupitydumb/audion-server-docker"
          target="_blank"
          rel="noreferrer"
        >
          <span>{$_('settings.dockerSetupGuide')}</span>
          <Icon name="external-link" size={13} />
        </a>
      </div>
    {/if}
  </div>
</section>

<style>
  .account-name-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .account-tier-badge {
    display: inline-flex;
    align-items: center;
    padding: 1px 6px;
    border-radius: var(--radius-sm, 4px);
    font-size: 0.6875rem;
    font-weight: 700;
    letter-spacing: 0.06em;
    line-height: 1.4;
    font-variant-numeric: tabular-nums;
  }

  .account-tier-badge.pro {
    background: color-mix(in srgb, var(--accent-primary) 12%, transparent);
    color: var(--accent-primary);
    border: 1px solid color-mix(in srgb, var(--accent-primary) 32%, transparent);
  }

  .account-tier-badge.trial {
    background: color-mix(in srgb, var(--accent-warning, #ffae42) 12%, transparent);
    color: var(--accent-warning, #ffae42);
    border: 1px solid color-mix(in srgb, var(--accent-warning, #ffae42) 32%, transparent);
  }

  .account-tier-badge.free {
    background: var(--surface-subtle);
    color: var(--text-subdued);
    border: 1px solid var(--border-subtle);
  }

  .account-plan-strip {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
    margin-top: 14px;
    padding-top: 14px;
    border-top: 1px solid var(--border-subtle);
  }

  .plan-strip-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    flex-shrink: 0;
  }

  .plan-strip-actions > .btn-outline-compact,
  .plan-strip-actions > .account-upgrade-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .account-upgrade-btn {
    border: none;
    cursor: pointer;
    padding: 7px 14px;
    font-size: 0.8125rem;
  }

  .account-upgrade-btn:disabled {
    opacity: 0.65;
    cursor: wait;
  }

  .plan-strip-main {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    min-width: 0;
    flex: 1 1 240px;
  }

  .plan-strip-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border-radius: var(--radius-sm, 4px);
    background: var(--surface-subtle);
    color: var(--text-secondary);
    flex-shrink: 0;
    margin-top: 1px;
  }

  .account-plan-strip.is-pro .plan-strip-icon {
    background: color-mix(in srgb, var(--accent-primary) 12%, transparent);
    color: var(--accent-primary);
  }

  .account-plan-strip.is-trial .plan-strip-icon {
    background: color-mix(in srgb, var(--accent-warning, #ffae42) 12%, transparent);
    color: var(--accent-warning, #ffae42);
  }

  .plan-strip-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .plan-strip-title {
    font-size: 0.8125rem;
    font-weight: 600;
    color: var(--text-primary);
    font-variant-numeric: tabular-nums;
  }

  .plan-strip-sub {
    font-size: 0.75rem;
    color: var(--text-subdued);
    line-height: 1.4;
  }

  :global(.spin) {
    animation: account-spin 0.9s linear infinite;
  }

  @keyframes account-spin {
    from { transform: rotate(0deg); }
    to { transform: rotate(360deg); }
  }

  :global(html.layout-mobile) .plan-strip-actions {
    width: 100%;
  }

  :global(html.layout-mobile) .plan-strip-actions > .btn-outline-compact,
  :global(html.layout-mobile) .plan-strip-actions > .account-upgrade-btn {
    flex: 1 1 130px;
    min-height: 44px;
    justify-content: center;
  }

  .server-profile-actions {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }

  .server-cache-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--spacing-md);
    width: 100%;
  }

  .server-cache-controls {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  :global(html.layout-mobile) .account-profile-row {
    flex-wrap: wrap;
    gap: 12px;
  }

  :global(html.layout-mobile) .account-profile-row > .btn-outline-compact,
  :global(html.layout-mobile) .server-profile-actions {
    width: 100%;
  }

  :global(html.layout-mobile) .server-profile-actions > .btn-outline-compact {
    flex: 1 1 130px;
  }

  :global(html.layout-mobile) .server-cache-row {
    flex-direction: column;
    align-items: stretch;
    gap: 10px;
  }

  :global(html.layout-mobile) .server-cache-controls {
    width: 100%;
  }

  :global(html.layout-mobile) .server-cache-controls .setting-select {
    flex: 1 1 0;
    min-width: 0;
    min-height: 44px;
  }

  :global(html.layout-mobile) .server-cache-controls .btn-secondary {
    min-height: 44px;
    padding: 0 18px;
  }
</style>
