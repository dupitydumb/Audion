<script lang="ts">
  import { _ } from "svelte-i18n";
  import { authState, isLoggedIn, isSupporter, isOnTrial, trialDaysLeft, showLoginModal, loginModalMode, logout, customServerStatus, disconnectCustomServer, serverStats, refreshServerStats, triggerServerScan } from "$lib/stores/sync";
  import { addToast } from "$lib/stores/toast";
  import { appSettings } from "$lib/stores/settings";
  import { slide } from "svelte/transition";
  import { createEventDispatcher } from "svelte";
  import Icon from "$lib/components/Icon.svelte";

  export let open: boolean = false;
  const dispatch = createEventDispatcher();

  $: accountDisplayName =
    $authState.name?.trim() ||
    ($authState.email ? $authState.email.split("@")[0] : "User");
  $: accountEmail = $authState.email || "No email";
  $: accountInitial = (accountDisplayName || "U").charAt(0).toUpperCase();

  import { confirm } from "$lib/stores/dialogs";

  let scanningServer = false;
  $: if (open && $customServerStatus.connected && !$serverStats) {
    refreshServerStats();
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
    <div class="settings-card">
        {#if $customServerStatus.connected}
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
            <div style="display: flex; gap: 8px; flex-wrap: wrap;">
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
            <button
              class="toggle-btn"
              class:active={$appSettings.streamServerTracks}
              on:click={() => appSettings.setStreamServerTracks(!$appSettings.streamServerTracks)}
              role="switch"
              aria-checked={$appSettings.streamServerTracks}
              aria-label={$_('settings.toggleStreamServerTracks', { default: 'Toggle Stream Server Tracks' })}
            >
              <div class="toggle-handle"></div>
            </button>
          </div>
        {:else if $isLoggedIn}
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
              <span class="setting-title">{accountDisplayName}</span>
              <span class="setting-description">{accountEmail}</span>
              <span class="setting-description">
                {#if $isOnTrial}
                  {$_('settings.trialPlan', { default: '7-Day Free Trial' })} &bull; {$trialDaysLeft} {$_('settings.daysLeft', { default: 'days left' })}
                {:else if $isSupporter}
                  {$_('settings.supporterUntil')}
                  {#if $authState.supporter_until}
                    {formatSupporterUntil($authState.supporter_until)}
                  {:else}
                    {$_('settings.activeSubscription')}
                  {/if}
                {:else}
                  {$_('settings.freePlan')}
                {/if}
              </span>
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

          <div class="docker-guide-banner">
            <div class="docker-guide-icon">
              <Icon name="globe" size={24} />
            </div>
            <div class="docker-guide-info">
              <span class="setting-title" style="margin: 0; font-size: 0.9375rem;">{$_('settings.runOwnServer')}</span>
              <span class="setting-description" style="margin: 2px 0 6px 0; font-size: 0.8125rem;">
                {$_('settings.runOwnServerDesc')}
              </span>
              <a
                href="https://github.com/dupitydumb/audion-server-docker"
                target="_blank"
                rel="noreferrer"
                class="docker-guide-link"
              >
                {$_('settings.dockerSetupGuide')}
                <Icon name="external-link" size={12} className="" />
              </a>
            </div>
          </div>
        {/if}
      </div>
    </div>
</section>
