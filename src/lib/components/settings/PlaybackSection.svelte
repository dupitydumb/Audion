<script lang="ts">
  import { _ } from "svelte-i18n";
  import { appSettings } from "$lib/stores/settings";
  import { audioChain } from "$lib/stores/audioChain";
  import { getPlayerNativeAudioUsed } from "$lib/stores/player/playback";
  import SettingRow from "./SettingRow.svelte";
  import SettingToggle from "./SettingToggle.svelte";

  export let open: boolean = true;

  $: isNativeSelected =
    $appSettings.audioBackend === "native" ||
    ($appSettings.audioBackend === "auto" && getPlayerNativeAudioUsed());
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
    >
      <div class="crossfade-control">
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
  </div>
</section>

<style>
  .settings-section {
    margin-bottom: var(--spacing-md, 16px);
  }

  .settings-card {
    background-color: var(--bg-surface);
    border-radius: var(--radius-md, 8px);
    border: 1px solid var(--border-color);
    padding: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .crossfade-control {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .setting-slider {
    width: 140px;
    height: 6px;
    border-radius: 3px;
    appearance: none;
    background: var(--bg-highlight);
    outline: none;
    cursor: pointer;
  }

  .setting-slider::-webkit-slider-thumb {
    appearance: none;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--accent-primary);
    cursor: pointer;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.4);
  }

  .slider-value-display {
    font-size: 13px;
    font-weight: 500;
    color: var(--text-primary);
    min-width: 32px;
    text-align: right;
  }
</style>
