<script lang="ts">
  import { createEventDispatcher } from "svelte";
  import { slide } from "svelte/transition";
  import { _ } from "svelte-i18n";
  import Icon from "$lib/components/Icon.svelte";
  import SettingToggle from "./SettingToggle.svelte";
  import {
    subsonicConfig,
    subsonicConnected,
    saveSubsonicConfig,
    testSubsonicConnection,
  } from "$lib/stores/subsonic";

  export let open: boolean = false;
  const dispatch = createEventDispatcher();

  // Local form state — synced from store on mount / store update
  let url = $subsonicConfig.url;
  let username = $subsonicConfig.username;
  let password = ''; // never returned from backend; user must re-enter to change
  let enabled = $subsonicConfig.enabled;

  // Re-sync if store changes externally (e.g. initSubsonic on startup)
  // Removed: reactive block was overwriting unsaved user input mid-type

  let testing = false;
  let saving = false;
  let result: { ok: boolean; message: string } | null = null;

  async function handleTest() {
    testing = true;
    result = null;
    try {
      const user = await testSubsonicConnection(url, username, password);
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

  async function handleSave() {
    saving = true;
    result = null;
    try {
      await saveSubsonicConfig(url, username, password, enabled);
      result = { ok: true, message: $_('settings.configSaved', { default: "Configuration saved" }) };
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
        // Persist the disabled state immediately
        await saveSubsonicConfig(url, username, password, false);
      }
    } catch (err: unknown) {
      enabled = prev; // revert on error
      result = { ok: false, message: String(err) };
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
              autocomplete="current-password"
            />
          </div>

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

          <!-- Actions -->
          <div class="subsonic-actions">
            <button
              class="btn-outline-compact"
              on:click={handleTest}
              disabled={testing || !url || !username || !password}
              aria-label={$_('settings.testConnectionAria', { default: 'Test server connection' })}
            >
              {testing ? $_('settings.testing', { default: 'Testing…' }) : $_('settings.testConnection', { default: 'Test Connection' })}
            </button>
            <button
              class="btn-outline-compact"
              on:click={handleSave}
              disabled={saving || !url || !username || !password}
              aria-label={$_('settings.saveSubsonicAria', { default: 'Save Subsonic configuration' })}
            >
              {saving ? $_('settings.saving', { default: 'Saving…' }) : $_('settings.save', { default: 'Save' })}
            </button>
          </div>
        {/if}

      </div>
    </div>
</section>

<style>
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

  :global(html.layout-mobile) .subsonic-actions .btn-outline-compact {
    flex: 1 1 130px;
  }
</style>
