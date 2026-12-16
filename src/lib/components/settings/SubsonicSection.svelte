<script lang="ts">
  import { createEventDispatcher } from "svelte";
  import { _ } from "svelte-i18n";
  import Icon from "$lib/components/Icon.svelte";
  import SettingToggle from "./SettingToggle.svelte";
  import { tracks as libraryTracks } from "$lib/stores/library";
  import {
    subsonicConfig,
    subsonicConnected,
    subsonicSyncing,
    subsonicSyncProgress,
    saveSubsonicConfig,
    testSubsonicConnection,
    syncSubsonicLibrary,
    purgeSubsonicLibrary,
  } from "$lib/stores/subsonic";

  export let open: boolean = false;
  const dispatch = createEventDispatcher();
  void open;
  void dispatch;

  // Local form state
  let url = $subsonicConfig.url;
  let username = $subsonicConfig.username;
  let password = ''; // never returned from backend; leave blank to keep saved password
  let enabled = $subsonicConfig.enabled;
  let autoSync = $subsonicConfig.auto_sync ?? true;
  let maxBitrate: number = $subsonicConfig.max_bitrate ?? 0;

  let editingCredentials = !$subsonicConnected;
  let dirty = false;

  let testing = false;
  let saving = false;
  let purging = false;
  let result: { ok: boolean; message: string } | null = null;

  // Sync local form fields with backend store when user hasn't modified inputs yet
  $: if (!dirty) {
    url = $subsonicConfig.url;
    username = $subsonicConfig.username;
    enabled = $subsonicConfig.enabled;
    autoSync = $subsonicConfig.auto_sync ?? true;
    maxBitrate = $subsonicConfig.max_bitrate ?? 0;
  }

  $: syncedTrackCount = $libraryTracks.filter((t) => t.source_type === "subsonic").length;

  $: serverHostLabel = (() => {
    const raw = $subsonicConfig.url;
    if (!raw) return "";
    try {
      return new URL(raw).host || raw;
    } catch {
      return raw;
    }
  })();

  $: lastSyncLabel = (() => {
    const raw = $subsonicConfig.last_sync_at;
    if (!raw) return "Not synced yet";
    const d = new Date(raw);
    if (Number.isNaN(d.getTime())) return "Synced";
    return `Last synced ${d.toLocaleDateString()} ${d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
  })();

  $: canTestOrSave =
    url.trim().length > 0 &&
    username.trim().length > 0 &&
    (password.length > 0 || $subsonicConfig.password_set);

  async function handleTest() {
    testing = true;
    result = null;
    try {
      const targetUrl = (editingCredentials || !$subsonicConnected ? url : $subsonicConfig.url).trim();
      const targetUser = (editingCredentials || !$subsonicConnected ? username : $subsonicConfig.username).trim();
      const user = await testSubsonicConnection(targetUrl, targetUser, password);
      result = {
        ok: true,
        message: $_('settings.connectedAsUser', {
          values: { user: user.username, version: user.server_version ? ` · server v${user.server_version}` : "" },
          default: `Connected as ${user.username}${user.server_version ? ` · server v${user.server_version}` : ""}`
        }),
      };
    } catch (err: unknown) {
      result = { ok: false, message: String(err) };
    } finally {
      testing = false;
    }
  }

  async function persistPreferences(successMessage?: string) {
    if (!$subsonicConnected) return;
    saving = true;
    try {
      await saveSubsonicConfig(
        $subsonicConfig.url,
        $subsonicConfig.username,
        '',
        true,
        autoSync,
        maxBitrate > 0 ? maxBitrate : null,
      );
      if (successMessage) {
        result = { ok: true, message: successMessage };
      }
    } catch (err: unknown) {
      result = { ok: false, message: String(err) };
    } finally {
      saving = false;
    }
  }

  async function handleSave() {
    saving = true;
    result = null;
    try {
      await saveSubsonicConfig(
        url.trim(),
        username.trim(),
        password,
        enabled,
        autoSync,
        maxBitrate > 0 ? maxBitrate : null,
      );
      dirty = false;
      password = '';
      editingCredentials = false;
      result = { ok: true, message: $_('settings.configSaved', { default: "Configuration saved" }) };
      if (enabled && url.trim()) {
        void syncSubsonicLibrary();
      }
    } catch (err: unknown) {
      result = { ok: false, message: String(err) };
    } finally {
      saving = false;
    }
  }

  async function handleToggleEnabled() {
    const prev = enabled;
    enabled = !enabled;
    result = null;
    try {
      if (!enabled) {
        await saveSubsonicConfig(
          ($subsonicConfig.url || url).trim(),
          ($subsonicConfig.username || username).trim(),
          password,
          false,
          autoSync,
          maxBitrate > 0 ? maxBitrate : null,
        );
        dirty = false;
        await purgeSubsonicLibrary(true);
      } else {
        if ($subsonicConfig.url && $subsonicConfig.username && $subsonicConfig.password_set) {
          await saveSubsonicConfig(
            $subsonicConfig.url,
            $subsonicConfig.username,
            '',
            true,
            autoSync,
            maxBitrate > 0 ? maxBitrate : null,
          );
          editingCredentials = false;
          void syncSubsonicLibrary();
        } else {
          editingCredentials = true;
        }
      }
    } catch (err: unknown) {
      enabled = prev;
      result = { ok: false, message: String(err) };
    }
  }

  async function handleBitrateChange() {
    dirty = false;
    if ($subsonicConnected) {
      const label = maxBitrate > 0 ? `${maxBitrate} kbps` : 'Original (Raw)';
      await persistPreferences(`Streaming quality saved: ${label}`);
    }
  }

  async function handleAutoSyncToggle() {
    autoSync = !autoSync;
    dirty = false;
    if ($subsonicConnected) {
      await persistPreferences(autoSync ? 'Auto-sync enabled' : 'Auto-sync disabled');
    }
  }

  async function handlePurge() {
    purging = true;
    result = null;
    try {
      const removed = await purgeSubsonicLibrary(true);
      result = { ok: true, message: `Cleared ${removed} cached server tracks (offline downloads kept)` };
    } catch (err: unknown) {
      result = { ok: false, message: String(err) };
    } finally {
      purging = false;
    }
  }
</script>

<section class="settings-section" aria-labelledby="subsonic-heading">
  <div class="section-header-row">
    <h2 class="settings-section-title" id="subsonic-heading">{$_('settings.subsonicServer', { default: 'Subsonic & Navidrome' })}</h2>
    <p class="settings-section-desc">{$_('settings.subsonicSubtitle', { default: 'Stream music from a remote Subsonic or Navidrome server' })}</p>
  </div>
  <div class="section-body">
    <div class="settings-card" id="setting-subsonic">

        <!-- Enable toggle -->
        <div class="toggle-container">
          <div class="toggle-info">
            <span class="setting-title">{$_('settings.enableSubsonic', { default: 'Enable Subsonic Integration' })}</span>
            <span class="setting-description">
              {$_('settings.enableSubsonicDesc', { default: 'Connect to any Subsonic-compatible server and browse or stream your music library directly in Audion.' })}
            </span>
          </div>
          <SettingToggle
            checked={enabled}
            label={$_('settings.toggleSubsonic', { default: 'Toggle Subsonic integration' })}
            on:change={() => handleToggleEnabled()}
          />
        </div>

        {#if enabled}
          <div class="divider"></div>

          <!-- Connected Server & Account Summary Card -->
          {#if $subsonicConnected}
            <div class="connected-account-card">
              <div class="connected-account-main">
                <div class="connected-avatar" aria-hidden="true">
                  <Icon name="server" size={18} />
                </div>
                <div class="connected-info">
                  <div class="connected-primary">
                    <span class="status-dot" aria-hidden="true"></span>
                    <span class="connected-user">{$subsonicConfig.username}</span>
                    <span class="connected-host">@ {serverHostLabel}</span>
                  </div>
                  <div class="connected-meta">
                    <span>{syncedTrackCount.toLocaleString()} tracks synced</span>
                    <span aria-hidden="true">·</span>
                    <span>
                      {#if $subsonicSyncing && $subsonicSyncProgress}
                        Syncing {$subsonicSyncProgress.done}{$subsonicSyncProgress.total ? `/${$subsonicSyncProgress.total}` : ""}
                      {:else if $subsonicSyncing}
                        Syncing…
                      {:else}
                        {lastSyncLabel}
                      {/if}
                    </span>
                  </div>
                </div>
              </div>

              <div class="connected-actions">
                <button
                  type="button"
                  class="btn-outline-compact"
                  on:click={() => void syncSubsonicLibrary()}
                  disabled={$subsonicSyncing}
                >
                  <Icon name="refresh-cw" size={14} />
                  <span>{$subsonicSyncing ? 'Syncing…' : 'Sync Now'}</span>
                </button>
                <button
                  type="button"
                  class="btn-outline-compact"
                  on:click={handleTest}
                  disabled={testing}
                >
                  <span>{testing ? $_('settings.testing', { default: 'Testing…' }) : $_('settings.testConnection', { default: 'Test Connection' })}</span>
                </button>
                <button
                  type="button"
                  class="btn-outline-compact"
                  on:click={() => (editingCredentials = !editingCredentials)}
                >
                  <Icon name="edit" size={14} />
                  <span>{editingCredentials ? 'Hide Server Info' : 'Edit Server'}</span>
                </button>
              </div>
            </div>
          {/if}

          <!-- Server Credentials Form (open when configuring new server or editing existing) -->
          {#if !$subsonicConnected || editingCredentials}
            <div class="credentials-panel">
              <!-- Server URL -->
              <div class="subsonic-field">
                <label class="setting-title" for="subsonic-url">{$_('settings.serverUrl', { default: 'Server URL' })}</label>
                <span class="setting-description">
                  {$_('settings.serverUrlDesc', { default: 'Include port if needed, e.g. https://music.example.com or http://192.168.1.10:4533' })}
                </span>
                <input
                  id="subsonic-url"
                  class="subsonic-input"
                  type="url"
                  placeholder="https://your-server.com"
                  bind:value={url}
                  on:input={() => (dirty = true)}
                  autocomplete="off"
                  spellcheck="false"
                />
              </div>

              <!-- Username -->
              <div class="subsonic-field">
                <label class="setting-title" for="subsonic-username">{$_('settings.username', { default: 'Username' })}</label>
                <input
                  id="subsonic-username"
                  class="subsonic-input"
                  type="text"
                  placeholder="admin"
                  bind:value={username}
                  on:input={() => (dirty = true)}
                  autocomplete="username"
                />
              </div>

              <!-- Password -->
              <div class="subsonic-field">
                <label class="setting-title" for="subsonic-password">{$_('settings.password', { default: 'Password' })}</label>
                <input
                  id="subsonic-password"
                  class="subsonic-input"
                  type="password"
                  placeholder={$subsonicConfig.password_set ? $_('settings.passwordSaved', { default: 'Leave blank to keep saved password' }) : '••••••••'}
                  bind:value={password}
                  on:input={() => (dirty = true)}
                  autocomplete="current-password"
                />
              </div>

              <!-- Actions -->
              <div class="subsonic-actions">
                <button
                  class="btn-outline-compact"
                  on:click={handleTest}
                  disabled={testing || !canTestOrSave}
                  aria-label={$_('settings.testConnectionAria', { default: 'Test server connection' })}
                >
                  {testing ? $_('settings.testing', { default: 'Testing…' }) : $_('settings.testConnection', { default: 'Test Connection' })}
                </button>
                <button
                  class="btn-outline-compact"
                  on:click={handleSave}
                  disabled={saving || !canTestOrSave}
                  aria-label={$_('settings.saveSubsonicAria', { default: 'Save Subsonic configuration' })}
                >
                  {saving ? $_('settings.saving', { default: 'Saving…' }) : $_('settings.save', { default: 'Save' })}
                </button>
              </div>
            </div>
          {/if}

          <!-- Result banner -->
          {#if result}
            <div
              class="subsonic-banner"
              class:success={result.ok}
              class:error={!result.ok}
              role="status"
              aria-live="polite"
            >
              <Icon name={result.ok ? "check-circle" : "alert-circle"} size={15} />
              <span>{result.message}</span>
            </div>
          {/if}

          <div class="divider"></div>

          <!-- Streaming Quality & Auto-Sync (auto-save when connected) -->
          <div class="subsonic-field">
            <label class="setting-title" for="subsonic-bitrate">Streaming Quality</label>
            <span class="setting-description">Choose original files or server transcoding to save mobile bandwidth</span>
            <select
              id="subsonic-bitrate"
              class="subsonic-input"
              bind:value={maxBitrate}
              on:change={handleBitrateChange}
            >
              <option value={0}>Original (Raw)</option>
              <option value={320}>320 kbps</option>
              <option value={192}>192 kbps</option>
              <option value={128}>128 kbps</option>
            </select>
          </div>

          <div class="toggle-container" style="margin-top: 14px;">
            <div class="toggle-info">
              <span class="setting-title">Auto-Sync Library on Startup</span>
              <span class="setting-description">
                Keep your Subsonic tracks, albums, playlists, and starred favorites merged into your native library automatically.
              </span>
            </div>
            <SettingToggle
              checked={autoSync}
              label="Toggle Subsonic auto-sync"
              on:change={handleAutoSyncToggle}
            />
          </div>

          <div class="subsonic-actions" style="margin-top: 12px;">
            <button
              class="btn-outline-compact"
              on:click={handlePurge}
              disabled={purging || $subsonicSyncing}
            >
              {purging ? 'Clearing…' : 'Clear Cached Server Data'}
            </button>
          </div>
        {/if}

      </div>
    </div>
</section>

<style>
  .connected-account-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 12px 14px;
    margin-top: 12px;
    border-radius: 10px;
    background: color-mix(in srgb, var(--accent-primary, #1db954) 8%, var(--bg-elevated));
    border: 1px solid color-mix(in srgb, var(--accent-primary, #1db954) 30%, var(--border-color));
  }

  .connected-account-main {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }

  .connected-avatar {
    width: 38px;
    height: 38px;
    border-radius: 10px;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    background: color-mix(in srgb, var(--accent-primary, #1db954) 16%, transparent);
    color: var(--accent-primary, #1db954);
  }

  .connected-info {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .connected-primary {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    font-size: 0.92rem;
    font-weight: 700;
    color: var(--text-primary);
  }

  .status-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex-shrink: 0;
    background: var(--accent-primary, #1db954);
  }

  .connected-user {
    color: var(--text-primary);
  }

  .connected-host {
    color: var(--text-secondary);
    font-weight: 500;
    font-size: 0.84rem;
    word-break: break-all;
  }

  .connected-meta {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    font-size: 0.78rem;
    color: var(--text-secondary);
  }

  .connected-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .connected-actions .btn-outline-compact {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .credentials-panel {
    margin-top: 6px;
  }

  .subsonic-field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: 12px;
  }

  .subsonic-input {
    width: 100%;
    padding: 8px 10px;
    border: 1px solid var(--border-color);
    border-radius: 6px;
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 0.875rem;
    outline: none;
    box-sizing: border-box;
    transition: border-color 0.15s;
  }

  .subsonic-input:focus {
    border-color: var(--accent-primary, #1db954);
  }

  .subsonic-actions {
    display: flex;
    gap: 8px;
    margin-top: 14px;
    flex-wrap: wrap;
  }

  .subsonic-banner {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    border-radius: 6px;
    font-size: 0.8125rem;
    margin-top: 10px;
  }

  .subsonic-banner.success {
    background: color-mix(in srgb, var(--accent-primary, #1db954) 15%, transparent);
    color: var(--accent-primary, #1db954);
  }

  .subsonic-banner.error {
    background: color-mix(in srgb, #ff6b6b 15%, transparent);
    color: #ff6b6b;
  }

  :global(html.layout-mobile) .subsonic-input {
    min-height: 44px;
    font-size: 1rem;
    padding: 10px 12px;
  }

  :global(html.layout-mobile) .subsonic-actions .btn-outline-compact,
  :global(html.layout-mobile) .connected-actions .btn-outline-compact {
    flex: 1 1 130px;
    min-height: 44px;
    justify-content: center;
  }
</style>
