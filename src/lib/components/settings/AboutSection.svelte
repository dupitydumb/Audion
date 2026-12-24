<script lang="ts">
  import { _ } from "svelte-i18n";
  import { supportsOta, otaState, otaEnabled, setOtaEnabled, startOtaDownload, installOtaNow, deferOtaInstallToClose, skipOtaVersion, type PendingUpdateNotes } from "$lib/stores/otaUpdate";
  import { updates } from "$lib/stores/updates";
  import UpdatePopup from "../UpdatePopup.svelte";
  import { appSettings } from "$lib/stores/settings";
  import { slide } from "svelte/transition";
  import { createEventDispatcher, onDestroy } from "svelte";
  import Icon from "$lib/components/Icon.svelte";
  import SettingToggle from "./SettingToggle.svelte";
  import { exportLogFile } from "$lib/api/tauri";
  import { formatAppVersionLabel } from "$lib/version";
  import { openSubscribePortal } from "$lib/stores/sync";
  import { resetAllHints } from "$lib/stores/onboarding";
  import { addToast } from "$lib/stores/toast";

  export let open: boolean = true;
  $: void open;
  const dispatch = createEventDispatcher();

  let showUpdatePopup = false;
  let updatePopupMode: "github" | "ota" = "github";
  let updatePopupRelease: any = null;

  let exportingLogs = false;
  let logExportMessage = "";
  let logExportSuccess = false;
  let openingSupportPortal = false;
  let copiedVersion = false;

  async function handleOpenSupportPortal() {
    if (openingSupportPortal) return;
    openingSupportPortal = true;
    try {
      await openSubscribePortal();
    } catch (err) {
      addToast(String(err), "error");
    } finally {
      openingSupportPortal = false;
    }
  }
  let copyTimer: ReturnType<typeof setTimeout> | null = null;
  onDestroy(() => {
    if (copyTimer) {
      clearTimeout(copyTimer);
      copyTimer = null;
    }
  });
  const versionLabel = formatAppVersionLabel();

  async function handleCopyVersion() {
    try {
      await navigator.clipboard.writeText(versionLabel);
      copiedVersion = true;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => {
        copiedVersion = false;
        copyTimer = null;
      }, 2000);
    } catch {
      // Clipboard may be unavailable in restricted contexts
    }
  }

  async function handleExportLogs() {
    if (exportingLogs) return;
    exportingLogs = true;
    logExportMessage = "";

    try {
      const saved = await exportLogFile();
      if (saved) {
        logExportSuccess = true;
        logExportMessage = $_('settings.exportLogsSuccess', { default: 'Logs exported successfully' });
      }
    } catch (error) {
      logExportSuccess = false;
      logExportMessage = $_('settings.exportLogsFailed', { values: { error: String(error) }, default: `Failed to export logs: ${error}` });
      console.error("Failed to export log file:", error);
    } finally {
      exportingLogs = false;
      setTimeout(() => { logExportMessage = ""; }, 5000);
    }
  }

  function otaNotesToRelease(notes: PendingUpdateNotes | null) {
    if (!notes) return null;
    return {
      tag_name: notes.version,
      name: `Version ${notes.version}`,
      body: notes.body ?? null,
      published_at: notes.date ?? "",
      assets: [],
    };
  }
</script>

<section class="settings-section" aria-labelledby="about-heading">
  <div class="section-body">
    <!-- About App Card -->
    <div class="settings-card" id="setting-about-app">
        <div class="about-row">
          <div class="app-logo-sm">Audion</div>
          <div class="about-details">
            <div class="about-version-line">
              <span class="setting-title" style="font-size: 1.1rem; font-weight: 700;">Audion</span>
              <button
                type="button"
                class="about-version-pill"
                class:copied={copiedVersion}
                on:click={handleCopyVersion}
                title={copiedVersion ? $_('common.copied', { default: 'Copied!' }) : $_('settings.copyVersion', { default: 'Copy version & build ID' })}
              >
                {copiedVersion ? $_('common.copied', { default: 'Copied!' }) : versionLabel}
              </button>
            </div>
            <span class="setting-description">{$_('settings.modernPlayerDesc', { default: 'Modern, high-performance music player with native audio engine, synced karaoke lyrics, and cloud synchronization.' })}</span>
          </div>
        </div>

        <div class="divider"></div>
        <div class="toggle-container" id="setting-check-updates">
          <div class="toggle-info">
            <span class="setting-title">{$_('settings.checkUpdatesOnStartup', { default: 'Check for updates on startup' })}</span>
            <span class="setting-description">{$_('settings.checkUpdatesOnStartupDesc', { default: 'Check for new Audion releases and enabled plugin updates when the app launches' })}</span>
          </div>
          <SettingToggle
            checked={$appSettings.checkUpdatesOnStartup}
            disabled={$appSettings.offlineMode}
            label={$_('settings.checkUpdatesOnStartup', { default: 'Check for updates on startup' })}
            on:change={(e) => appSettings.setCheckUpdatesOnStartup(e.detail)}
          />
        </div>

        {#if supportsOta()}
          <div class="divider"></div>
          <div class="toggle-container">
            <div class="toggle-info">
              <span class="setting-title">{$_('settings.otaEnabled', { default: 'Automatic background updates' })}</span>
              <span class="setting-description">{$_('settings.otaEnabledDesc', { default: 'Download and install updates seamlessly over the air' })}</span>
            </div>
            <SettingToggle
              checked={$otaEnabled}
              disabled={!$appSettings.checkUpdatesOnStartup || $appSettings.offlineMode}
              label={$_('settings.otaEnabled', { default: 'Automatic updates' })}
              on:change={(e) => setOtaEnabled(e.detail)}
            />
          </div>
        {/if}

        {#if $otaState.phase === "ready"}
          <div class="restart-notice" style="margin-top: 12px;">
            <div class="restart-notice-text">
              <span class="setting-title" style="color: var(--accent-primary)">{$_('settings.restartRequired', { default: 'Update Ready' })}</span>
              <span class="setting-description">{$_('settings.restartRequiredDesc', { values: { version: $otaState.notes?.version ?? '' }, default: `Audion ${$otaState.notes?.version ?? ''} has been downloaded and is ready to install.` })}</span>
            </div>
            <button
              class="btn-restart-compact"
              on:click={() => {
                updatePopupRelease = otaNotesToRelease($otaState.notes);
                updatePopupMode = "ota";
                showUpdatePopup = true;
              }}
            >{$_('settings.restartToUpdate', { default: 'Restart to Update' })}</button>
          </div>
        {:else if $otaState.phase === "downloading"}
          <div class="restart-notice" style="margin-top: 12px;">
            <div class="restart-notice-text">
              <span class="setting-title">{$_('updatePopup.downloading', { default: 'Downloading update...' })}</span>
              <span class="setting-description">{$otaState.progress}%</span>
            </div>
          </div>
        {:else if $otaState.phase === "available"}
          <button
            class="btn-green-compact"
            on:click={() => {
              updatePopupRelease = otaNotesToRelease($otaState.notes);
              updatePopupMode = "ota";
              showUpdatePopup = true;
            }}
            style="margin-top: var(--spacing-sm)"
          >{$_('settings.updateAvailable', { default: 'Update available' })}</button>
        {:else if $updates.hasUpdate}
          <button
            class="btn-green-compact"
            on:click={() => {
              updatePopupRelease = $updates.latestRelease;
              updatePopupMode = "github";
              showUpdatePopup = true;
            }}
            style="margin-top: var(--spacing-sm)"
          >{$_('settings.updateAvailable', { default: 'Update available' })}</button>
        {/if}

        <div class="divider"></div>

        <div class="toggle-container" id="setting-export-logs">
          <div class="toggle-info">
            <span class="setting-title">{$_('settings.exportLogs', { default: 'Diagnostic logs' })}</span>
            <span class="setting-description">{$_('settings.exportLogsDesc', { default: 'Save application log files for debugging and issue reporting' })}</span>
          </div>
          <button class="btn-outline-compact" on:click={handleExportLogs} disabled={exportingLogs}>
            <Icon name="download" size={13} />
            <span>{exportingLogs ? $_('settings.exportLogsInProgress', { default: 'Exporting...' }) : $_('settings.exportLogsAction', { default: 'Export Logs' })}</span>
          </button>
        </div>
        {#if logExportMessage}
          <span class="setting-description" style="color: {logExportSuccess ? 'var(--accent-primary)' : 'var(--error-color)'}; margin-top: 6px; display: block;">
            {logExportMessage}
          </span>
        {/if}
      </div>

      <!-- Single Consolidated Support & Community Section -->
      <div class="settings-card support-card-premium" id="setting-support-audion" style="margin-top: var(--spacing-md);">
        <div class="premium-card-badge">{$_('settings.support', { default: 'Support' })}</div>
        <div class="support-content">
          <div class="support-text">
            <h3 class="support-title">{$_('settings.supportAudion', { default: 'Support Audion Development' })}</h3>
            <p class="support-description">
              {$_('settings.supportDesc', { default: 'Audion is built with care as open software. Your support helps cover server infrastructure, lyrics APIs, and active development.' })}
            </p>
          </div>
          <div class="support-icon-large">
            <Icon name="heart" size={32} />
          </div>
        </div>

        <div class="support-grid">
          <button
            type="button"
            class="support-platform-card polar"
            disabled={openingSupportPortal}
            on:click={handleOpenSupportPortal}
          >
            <span class="platform-name">{$_('settings.polarTitle', { default: 'Web Checkout (Polar)' })}</span>
            <span class="platform-tag">{$_('settings.polarTag', { default: 'Monthly, Yearly, or One-Time Donation' })}</span>
          </button>
          <a
            href="https://ko-fi.com/N4N5UMNR1"
            target="_blank"
            rel="noreferrer"
            class="support-platform-card kofi"
          >
            <span class="platform-name">Ko-fi</span>
            <span class="platform-tag">{$_('settings.kofiTag', { default: 'One-time & Membership' })}</span>
          </a>
          <a
            href="https://www.patreon.com/AudionPlayer"
            target="_blank"
            rel="noreferrer"
            class="support-platform-card patreon"
          >
            <span class="platform-name">Patreon</span>
            <span class="platform-tag">{$_('settings.patreonTag', { default: 'Supporter Benefits' })}</span>
          </a>
        </div>

        <div class="divider"></div>

        <span class="setting-title" style="font-size: 0.875rem;">{$_('settings.playerBarButtons', { default: 'Player Bar Buttons' })}</span>
        <span class="setting-description">{$_('settings.playerBarButtonsDesc', { default: 'Toggle quick access community and support buttons shown in the player bar' })}</span>

        <div style="margin-top: 10px; display: flex; flex-direction: column; gap: 12px;">
          <div class="toggle-container compact-toggle">
            <div class="toggle-info">
              <span class="setting-title" style="font-size: 0.875rem;">{$_('settings.kofiButton', { default: 'Ko-fi button' })}</span>
            </div>
            <SettingToggle
              checked={$appSettings.showKofi}
              label={$_('settings.toggleKofiButton', { default: 'Toggle Ko-fi Button' })}
              on:change={(e) => appSettings.setShowKofi(e.detail)}
            />
          </div>

          <div class="toggle-container compact-toggle">
            <div class="toggle-info">
              <span class="setting-title" style="font-size: 0.875rem;">{$_('settings.patreonButton', { default: 'Patreon button' })}</span>
            </div>
            <SettingToggle
              checked={$appSettings.showPatreon}
              label={$_('settings.togglePatreonButton', { default: 'Toggle Patreon Button' })}
              on:change={(e) => appSettings.setShowPatreon(e.detail)}
            />
          </div>

          <div class="toggle-container compact-toggle">
            <div class="toggle-info">
              <span class="setting-title" style="font-size: 0.875rem;">{$_('settings.discordButton', { default: 'Discord button' })}</span>
            </div>
            <SettingToggle
              checked={$appSettings.showDiscord}
              label={$_('settings.toggleDiscordButton', { default: 'Toggle Discord Button' })}
              on:change={(e) => appSettings.setShowDiscord(e.detail)}
            />
          </div>

          <div class="toggle-container compact-toggle">
            <div class="toggle-info">
              <span class="setting-title" style="font-size: 0.875rem;">{$_('settings.resonateButton', { default: 'Resonate button' })}</span>
            </div>
            <SettingToggle
              checked={$appSettings.showResonate}
              label={$_('settings.toggleResonateButton', { default: 'Toggle Resonate Button' })}
              on:change={(e) => appSettings.setShowResonate(e.detail)}
            />
          </div>
        </div>

        <div class="divider"></div>

        <span class="setting-title" style="font-size: 0.875rem;">{$_('settings.communityLinks', { default: 'Community & Resources' })}</span>
        <div class="support-links-row" style="margin-top: 8px; gap: 8px;">
          <a href="https://discord.gg/27XRVQsBd9" target="_blank" rel="noreferrer" class="btn-outline-compact">
            <Icon name="message-circle" size={13} />
            <span>{$_('settings.openDiscord', { default: 'Discord Server' })}</span>
          </a>
          <a href="https://resonate.audionplayer.com?ref=audion" target="_blank" rel="noreferrer" class="btn-outline-compact">
            <Icon name="radio" size={13} />
            <span>{$_('settings.openResonate', { default: 'Resonate Playlists' })}</span>
          </a>
          <a href="https://github.com/dupitydumb/Audion" target="_blank" rel="noreferrer" class="btn-outline-compact">
            <Icon name="github" size={13} />
            <span>{$_('settings.openGithub', { default: 'GitHub & Issues' })}</span>
          </a>
          <a href="https://github.com/dupitydumb/audion-server-docker" target="_blank" rel="noreferrer" class="btn-outline-compact">
            <Icon name="server" size={13} />
            <span>{$_('settings.dockerSetupGuide', { default: 'Docker Server' })}</span>
          </a>
          <button
            type="button"
            class="btn-outline-compact"
            on:click={() => {
              resetAllHints();
              addToast($_('onboarding.tipsReset', { default: 'Quick tips reset. They will appear as you explore.' }), 'info');
            }}
          >
            <Icon name="refresh-cw" size={13} />
            <span>{$_('onboarding.showTipsAgain', { default: 'Show Quick Tips Again' })}</span>
          </button>
        </div>
      </div>
    </div>
</section>

{#if showUpdatePopup && updatePopupRelease}
  <UpdatePopup
    release={updatePopupRelease}
    mode={updatePopupMode}
    otaPhase={$otaState.phase === "downloading" || $otaState.phase === "ready" ? $otaState.phase : "available"}
    otaProgress={$otaState.progress}
    on:close={() => (showUpdatePopup = false)}
    on:download={() => startOtaDownload()}
    on:skip={() => { skipOtaVersion(); showUpdatePopup = false; }}
    on:restart={() => installOtaNow()}
    on:later={() => deferOtaInstallToClose()}
  />
{/if}
