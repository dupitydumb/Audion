<script lang="ts">
  import { _ } from "svelte-i18n";
  import { appSettings } from "$lib/stores/settings";
  import { audioChain } from "$lib/stores/audioChain";
  import { onMount } from "svelte";
  import { getPlayerNativeAudioUsed } from "$lib/stores/player/playback";
  import { isNativeAudioAvailable } from "$lib/services/native-audio";
  import {
    audioGetCacheStats,
    audioClearCache,
    audioSetCacheLimit,
    type AudioCacheStats,
  } from "$lib/api/tauri";
  import { addToast } from "$lib/stores/toast";
  import { confirm } from "$lib/stores/dialogs";
  import SettingRow from "./SettingRow.svelte";
  import SettingToggle from "./SettingToggle.svelte";

  export let open: boolean = true;

  let cacheStats: AudioCacheStats | null = null;
  let clearingCache = false;
  let nativeAvailable = getPlayerNativeAudioUsed();

  onMount(async () => {
    nativeAvailable = await isNativeAudioAvailable();
  });

  $: if (open) {
    refreshCacheStats();
  }

  async function refreshCacheStats() {
    try {
      cacheStats = await audioGetCacheStats();
    } catch {
      cacheStats = null;
    }
  }

  function formatCacheBytes(bytes: number): string {
    if (!bytes) return "0 MB";
    const mb = bytes / (1024 * 1024);
    return mb >= 1024 ? `${(mb / 1024).toFixed(2)} GB` : `${mb.toFixed(1)} MB`;
  }

  async function handleCacheLimitChange(e: Event) {
    const val = Number((e.currentTarget as HTMLSelectElement).value);
    appSettings.setAudioCacheMaxMb(val);
    try {
      await audioSetCacheLimit(val);
      await refreshCacheStats();
    } catch (err) {
      addToast(`Failed to update cache limit: ${err}`, "error");
    }
  }

  async function handleClearCache() {
    const ok = await confirm(
      "Clear cached tracks? Unpinned cached audio files will be removed.",
      { title: "Clear Audio Cache", confirmLabel: "Clear", danger: true },
    );
    if (!ok) return;
    clearingCache = true;
    try {
      const res = await audioClearCache();
      addToast(`Cleared ${res.removed_count} cached track(s)`, "success");
      await refreshCacheStats();
    } catch (err) {
      addToast(`Failed to clear cache: ${err}`, "error");
    } finally {
      clearingCache = false;
    }
  }

  $: isNativeSelected =
    $appSettings.audioBackend === "native" ||
    ($appSettings.audioBackend === "auto" && nativeAvailable);
  $: dspBypassedByExclusive =
    isNativeSelected &&
    $appSettings.exclusiveMode &&
    $audioChain?.verdict === "BitPerfect";
</script>

<section class="settings-section" aria-labelledby="playback-heading">
  <div class="settings-card">
    <SettingRow
      id="setting-autoplay"
      label={$_('settings.autoplay', { default: 'Autoplay' })}
      description={$_('settings.autoplayDesc', { default: 'Automatically queue similar music when your playback queue ends.' })}
    >
      <SettingToggle
        checked={$appSettings.autoplay}
        label={$_('settings.toggleAutoplay', { default: 'Toggle Autoplay' })}
        on:change={(e) => appSettings.setAutoplay(e.detail)}
      />
    </SettingRow>

    <SettingRow
      id="setting-smart-shuffle"
      label={$_('settings.smartShuffle', { default: 'Smart Shuffle' })}
      description={$_('settings.smartShuffleDesc', { default: 'Favor tracks you like and finish, and avoid recent repeats or often-skipped songs.' })}
    >
      <SettingToggle
        checked={$appSettings.smartShuffle}
        label={$_('settings.toggleSmartShuffle', { default: 'Toggle Smart Shuffle' })}
        on:change={(e) => appSettings.setSmartShuffle(e.detail)}
      />
    </SettingRow>

    {#if isNativeSelected && $appSettings.crossfadeSeconds > 0}      <SettingRow        id="setting-crossfade-curve"        label={$_('settings.crossfadeCurve', { default: 'Crossfade Curve' })}        description={$_('settings.crossfadeCurveDesc', { default: 'Shape of the volume envelope during crossfades' })}        disabled={dspBypassedByExclusive}        disabledReason="Bypassed while Exclusive DAC Mode is active (bit-perfect)"      >        <select          class="setting-select"          value={$appSettings.crossfadeCurve}          on:change={(e) => {            appSettings.setCrossfadeCurve(e.currentTarget.value);          }}          disabled={dspBypassedByExclusive}          aria-label={$_('settings.crossfadeCurve', { default: 'Crossfade Curve' })}        >          <option value="linear">{$_('settings.crossfadeCurveLinear', { default: 'Linear' })}</option>          <option value="log">{$_('settings.crossfadeCurveLog', { default: 'Logarithmic' })}</option>          <option value="s-curve">{$_('settings.crossfadeCurveSCurve', { default: 'S-Curve' })}</option>        </select>      </SettingRow>    {/if}

    {#if isNativeSelected}
      <SettingRow
        id="setting-pause-disconnect"
        label="Pause on Output Disconnect"
        description="Automatically pause playback when your active DAC or headphones disconnect."
      >
        <SettingToggle
          checked={$appSettings.pauseOnDisconnect}
          label="Toggle Pause on Output Disconnect"
          on:change={(e) => appSettings.setPauseOnDisconnect(e.detail)}
        />
      </SettingRow>
    {/if}

    <SettingRow
      id="setting-crossfade"
      label={$_('settings.crossfade', { default: 'Crossfade' })}
      description={$_('settings.crossfadeDesc', { default: 'Fade out smoothly as the next track begins.' })}
      disabled={dspBypassedByExclusive}
      disabledReason="Bypassed while Exclusive DAC Mode is active (bit-perfect)"
      controlLayout="stack"
    >
      <div class="setting-slider-row">
        <input
          type="range"
          min="0"
          max="12"
          step="1"
          class="setting-slider"
          disabled={dspBypassedByExclusive}
          value={$appSettings.crossfadeSeconds}
          on:input={(e) => {
            const val = parseInt(e.currentTarget.value, 10);
            appSettings.setCrossfadeSeconds(val);
          }}
          aria-label={$_('settings.crossfadeDuration', { default: 'Crossfade duration' })}
        />
        <span class="slider-value-display">
          {$appSettings.crossfadeSeconds === 0 ? $_('settings.off', { default: 'Off' }) : `${$appSettings.crossfadeSeconds} s`}
        </span>
      </div>
    </SettingRow>

    {#if isNativeSelected && $appSettings.crossfadeSeconds > 0}      <SettingRow        id="setting-crossfade-curve"        label={$_('settings.crossfadeCurve', { default: 'Crossfade Curve' })}        description={$_('settings.crossfadeCurveDesc', { default: 'Shape of the volume envelope during crossfades' })}        disabled={dspBypassedByExclusive}        disabledReason="Bypassed while Exclusive DAC Mode is active (bit-perfect)"      >        <select          class="setting-select"          value={$appSettings.crossfadeCurve}          on:change={(e) => {            appSettings.setCrossfadeCurve(e.currentTarget.value);          }}          disabled={dspBypassedByExclusive}          aria-label={$_('settings.crossfadeCurve', { default: 'Crossfade Curve' })}        >          <option value="linear">{$_('settings.crossfadeCurveLinear', { default: 'Linear' })}</option>          <option value="log">{$_('settings.crossfadeCurveLog', { default: 'Logarithmic' })}</option>          <option value="s-curve">{$_('settings.crossfadeCurveSCurve', { default: 'S-Curve' })}</option>        </select>      </SettingRow>    {/if}

    {#if isNativeSelected}
      <SettingRow
        id="setting-skip-silence"
        label="Skip Silence"
        description="Automatically trims dead-air intro and outro silence (< -60 dBFS RMS) while preserving artistic mid-song pauses."
        disabled={dspBypassedByExclusive}
        disabledReason="Bypassed while Exclusive DAC Mode is active (bit-perfect)"
      >
        <SettingToggle
          checked={$appSettings.skipSilence}
          label="Toggle Skip Silence"
          disabled={dspBypassedByExclusive}
          on:change={(e) => appSettings.setSkipSilence(e.detail)}
        />
      </SettingRow>

      <SettingRow
        id="setting-automix"
        label="Automix (Smart Bass Handoff)"
        description="Swaps sub-bass (< 150 Hz) at the midpoint to prevent muddy low-end clash during crossfades."
        disabled={dspBypassedByExclusive || $appSettings.crossfadeSeconds === 0}
        disabledReason={dspBypassedByExclusive
          ? 'Bypassed while Exclusive DAC Mode is active (bit-perfect)'
          : 'Requires Crossfade > 0s to take effect'}
      >
        <SettingToggle
          checked={$appSettings.automixEnabled}
          label="Toggle Automix Bass Handoff"
          disabled={dspBypassedByExclusive || $appSettings.crossfadeSeconds === 0}
          on:change={(e) => appSettings.setAutomix(e.detail)}
        />
      </SettingRow>
    {/if}

    <SettingRow
      id="setting-audio-cache"
      label={$_('settings.audioCacheLimit', { default: 'Stream & Server Audio Cache' })}
      description={cacheStats
        ? `Using ${formatCacheBytes(cacheStats.total_bytes)} (${cacheStats.entry_count} cached track${cacheStats.entry_count === 1 ? '' : 's'})`
        : 'Maximum disk space for cached streams before oldest unpinned tracks are evicted.'}
      controlLayout="stack"
    >
      <div class="cache-controls">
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
          on:click={handleClearCache}
          disabled={clearingCache}
        >
          {clearingCache ? $_('settings.clearing', { default: 'Clearing...' }) : $_('settings.clearCache', { default: 'Clear' })}
        </button>
      </div>
    </SettingRow>
  </div>
</section>

<style>
  .settings-section {
    margin-bottom: var(--spacing-md, 16px);
  }

  .settings-card {
    background-color: var(--bg-surface);
    border-radius: var(--radius-lg, 12px);
    border: 1px solid var(--border-color);
    padding: 0;
    display: flex;
    flex-direction: column;
    overflow: visible;
  }

  .cache-controls {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  :global(html.layout-mobile) .cache-controls {
    width: 100%;
    flex-wrap: nowrap;
  }

  :global(html.layout-mobile) .cache-controls .setting-select {
    flex: 1 1 0;
    min-width: 0;
    min-height: 44px;
  }

  :global(html.layout-mobile) .cache-controls .btn-secondary {
    min-height: 44px;
    padding: 0 18px;
    flex-shrink: 0;
  }
</style>
