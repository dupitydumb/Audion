<script lang="ts">
  import { _ } from "svelte-i18n";
  import { appSettings } from "$lib/stores/settings";
  import { equalizer, deviceProfiles } from "$lib/stores/equalizer";
  import {
    replayGainStats,
    replayGainProgress,
    refreshReplayGainData,
    startReplayGainScan,
    stopReplayGainScan,
  } from "$lib/stores/replayGain";
  import {
    audioAnalysisStats,
    audioAnalysisProgress,
    initAudioAnalysisListeners,
    refreshAudioAnalysisStats,
    startAudioAnalysisScan,
    stopAudioAnalysisScan,
  } from "$lib/stores/audioAnalysis";
  import { addToast } from "$lib/stores/toast";
  import {
    nativeAudioStop,
    nativeAudioSetReplayGainEnabled,
    nativeAudioSetLimiterEnabled,
    nativeAudioListDevices,
    nativeAudioGetDeviceInfo,
    nativeAudioSetOutputDevice,
    nativeAudioGetTelemetry,
    type DeviceList,
    type AudioDeviceInfo,
  } from "$lib/services/native-audio";
  import { getAudioExclusiveCapability, type ExclusiveCapability, type AudioTelemetry } from "$lib/api/tauri";
  import { html5SetReplayGainEnabled } from "$lib/services/html5-audio";
  import { isStatsForNerdsOpen } from "$lib/stores/ui";
  import Icon from "$lib/components/Icon.svelte";
  import { onMount } from "svelte";
  import { createEventDispatcher } from "svelte";
  import SettingRow from "./SettingRow.svelte";
  import SettingToggle from "./SettingToggle.svelte";

  export let open: boolean = true;
  $: void open;
  const dispatch = createEventDispatcher();

  // Audio Backend state (unified native rodio engine by default; optional HTML5 compatibility fallback)
  let initialCompatibilityMode = $appSettings.audioBackend === 'html5';
  let showRefreshNotice = false;
  $: compatibilityMode = $appSettings.audioBackend === 'html5';
  $: showRefreshNotice = compatibilityMode !== initialCompatibilityMode;
  $: outputDeviceDisabled = compatibilityMode;

  // Exclusive DAC mode
  let exclusiveCapability: ExclusiveCapability | null = null;
  let telemetry: AudioTelemetry | null = null;
  let exclusiveBusy = false;
  let exclusiveError: string | null = null;
  $: exclusiveUnsupported = exclusiveCapability !== null && !exclusiveCapability.supported;
  $: isRateMatchMode = exclusiveCapability?.mode === 'rate_match';
  $: isAndroidBitPerfect = exclusiveCapability?.backend === 'android-bit-perfect';
  $: exclusiveDisabled = outputDeviceDisabled || exclusiveUnsupported || exclusiveBusy;
  $: dspBypassedByExclusive =
    !outputDeviceDisabled &&
    $appSettings.exclusiveMode &&
    !exclusiveUnsupported &&
    !exclusiveError &&
    !(telemetry && !telemetry.exclusive_active && !telemetry.rate_match_active && !telemetry.exclusive_suspended);
  $: exclusiveLabel = isRateMatchMode ? 'USB DAC Sample-Rate Matching' : 'Exclusive DAC Mode';
  $: exclusiveDescription = exclusiveUnsupported
    ? (exclusiveCapability?.reason ?? 'Not supported on this platform.')
    : isRateMatchMode
      ? 'Non-exclusive (iOS system mixer remains active). Requests the track\'s native sample rate on connected USB DACs to avoid software resampling, and bypasses EQ, limiter, ReplayGain, crossfade and automix while active.'
      : isAndroidBitPerfect
        ? 'Bit-perfect USB DAC output on Android 14+. Bypasses Android\'s system mixer, DSP (EQ, limiter, ReplayGain, crossfade, automix), and system volume scaling while active; use in-app or DAC volume control.'
        : 'Exclusive device access, no DSP, no resample. Disables EQ, limiter, ReplayGain, crossfade and automix while active; software volume still applies. Other apps cannot use the device.';

  async function refreshTelemetry() {
    if (outputDeviceDisabled) return;
    try {
      telemetry = await nativeAudioGetTelemetry();
    } catch {
      // ignore when native backend isn't active
    }
  }

  async function handleToggleExclusive(enabled: boolean) {
    if (exclusiveBusy) return;
    exclusiveBusy = true;
    exclusiveError = null;
    const ok = await appSettings.setExclusiveMode(enabled);
    if (!ok) {
      exclusiveError = 'The output device refused exclusive access. Output stays shared.';
    }
    await refreshTelemetry();
    exclusiveBusy = false;
  }

  let deviceList: DeviceList | null = null;
  let isLoadingDevices = false;
  let deviceDropdownOpen = false;
  let deviceDropdownRef: HTMLDivElement | null = null;
  let infoPopoverDevice: AudioDeviceInfo | null = null;

  // Stored preference is a device id (e.g. "wasapi:{0.0.0.00000000}.{...}") — show its name
  $: selectedDevice = deviceList?.devices.find((d) => d.id === $appSettings.outputDevice) ?? null;
  $: outputDeviceLabel = selectedDevice?.extended[0] ?? selectedDevice?.name ?? $appSettings.outputDevice;

  function handleDeviceDropdownToggle() {
    if (outputDeviceDisabled) return;
    deviceDropdownOpen = !deviceDropdownOpen;
    if (deviceDropdownOpen) {
      handleLoadDevices();
    } else {
      infoPopoverDevice = null;
    }
  }

  function handleDeviceSelect(device: AudioDeviceInfo | null) {
    const requestedId = device?.id ?? null;
    const currentId = $appSettings.outputDevice ?? null;
    if (requestedId === currentId) {
      deviceDropdownOpen = false;
      infoPopoverDevice = null;
      return;
    }
    handleSetOutputDevice(requestedId);
    deviceDropdownOpen = false;
    infoPopoverDevice = null;
  }

  function handleDeviceDropdownKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      deviceDropdownOpen = false;
      infoPopoverDevice = null;
    }
  }

  function handleDeviceDropdownOutside(e: MouseEvent) {
    if (deviceDropdownRef && !deviceDropdownRef.contains(e.target as Node)) {
      deviceDropdownOpen = false;
      infoPopoverDevice = null;
    }
  }

  async function handleLoadDevices() {
    if (isLoadingDevices) return;
    isLoadingDevices = true;
    try {
      deviceList = await nativeAudioListDevices();
    } catch (e) {
      console.warn('[AudioSection] Failed to list devices:', e);
    } finally {
      isLoadingDevices = false;
    }
  }

  async function handleSetOutputDevice(deviceId: string | null) {
    try {
      await nativeAudioSetOutputDevice(deviceId);
      appSettings.setOutputDevice(deviceId);
      if (deviceId) {
        deviceProfiles.applyForDevice(deviceId);
      }
      await refreshTelemetry();
    } catch (e) {
      console.warn('[AudioSection] Failed to set output device:', e);
    }
  }

  function handleSaveDeviceProfile() {
    const devId = telemetry?.output_device_id ?? $appSettings.outputDevice ?? 'default';
    const devName = telemetry?.output_device ?? outputDeviceLabel ?? 'System default';
    deviceProfiles.saveCurrentForDevice(devId, devName);
    addToast(`Saved EQ profile for '${devName}'`, 'success', 3000);
  }

  function handleToggleReplayGain(checked: boolean) {
    appSettings.setReplayGainEnabled(checked);
    html5SetReplayGainEnabled(checked);
    if (!outputDeviceDisabled) {
      nativeAudioSetReplayGainEnabled(checked).catch(e => {
        console.warn('[AudioSection] Failed to set replay gain:', e);
      });
    }
  }

  function handleToggleLimiter(checked: boolean) {
    appSettings.setLimiterEnabled(checked);
    if ($appSettings.audioBackend !== 'html5') {
      nativeAudioSetLimiterEnabled(checked).catch(e => {
        console.warn('[AudioSection] Failed to set limiter:', e);
      });
    }
  }

  function handleRefresh() {
    window.location.reload();
  }

  function handleInfoClick(e: Event | undefined, device: AudioDeviceInfo) {
    if (e && 'stopPropagation' in e) e.stopPropagation();
    if (infoPopoverDevice?.id === device.id) {
      infoPopoverDevice = null;
    } else {
      infoPopoverDevice = device;
    }
  }

  function getDeviceIcon(device: AudioDeviceInfo): 'speaker' | 'headphone' {
    const type = device.device_type.toLowerCase();
    const name = device.name.toLowerCase();
    if (type.includes('headphone') || type.includes('headset') || name.includes('headphone') || name.includes('headset')) {
      return 'headphone';
    }
    return 'speaker';
  }

  onMount(async () => {
    if (!outputDeviceDisabled) {
      try {
        deviceList = await nativeAudioGetDeviceInfo();
      } catch (e) {
        console.warn('[AudioSection] Failed to load cached device info:', e);
      }
      await refreshTelemetry();
    }
    try {
      exclusiveCapability = await getAudioExclusiveCapability();
    } catch (e) {
      console.warn('[AudioSection] Failed to read exclusive capability:', e);
    }
    refreshReplayGainData().catch(() => {});
    initAudioAnalysisListeners().catch(() => {});
    refreshAudioAnalysisStats().catch(() => {});
  });
</script>

<svelte:window on:mousedown={handleDeviceDropdownOutside} />

<section class="settings-section" aria-labelledby="audio-heading">
  <div class="settings-card">
    <!-- 1. Output Device -->
    <SettingRow
      id="setting-output-device"
      label={$_('settings.outputDevice', { default: 'Output device' })}
      description={$_('settings.outputDeviceDesc', { default: 'Choose speakers, headphones, or external sound card.' })}
      disabled={outputDeviceDisabled}
      disabledReason="Requires Native or Rodio driver"
      controlLayout="stack"
    >
      <div class="device-dropdown-wrap" bind:this={deviceDropdownRef}>
        <button
          type="button"
          class="device-dropdown-trigger"
          class:open={deviceDropdownOpen}
          on:click={handleDeviceDropdownToggle}
          disabled={outputDeviceDisabled}
          aria-expanded={deviceDropdownOpen}
          aria-label={$_('settings.outputDevice', { default: 'Output device' })}
        >
          <span class="device-dropdown-label" title={$appSettings.outputDevice ?? undefined}>
            {#if outputDeviceLabel}
              {(outputDeviceLabel.length > 28) ? outputDeviceLabel.slice(0, 28) + '...' : outputDeviceLabel}
            {:else}
              {$_('settings.defaultDevice', { default: 'System default' })}
            {/if}
          </span>
          <span class="device-dropdown-chevron" class:rotated={deviceDropdownOpen}>
            <Icon name="chevron-down" size={12} />
          </span>
        </button>

        {#if deviceDropdownOpen}
          <div class="device-dropdown-menu" on:keydown={handleDeviceDropdownKeydown} role="listbox" tabindex="-1">
            {#if isLoadingDevices}
              <div class="device-dropdown-item loading-item">
                <Icon name="loader" size="sm" />
                <span>{$_('settings.loadingDevices', { default: 'Scanning audio devices...' })}</span>
              </div>
            {:else if deviceList && deviceList.devices && deviceList.devices.length > 0}
              <div
                class="device-dropdown-item"
                class:selected={!$appSettings.outputDevice}
                role="option"
                aria-selected={!$appSettings.outputDevice}
                tabindex="0"
                on:click={() => handleDeviceSelect(null)}
                on:keydown={(e) => { if (e.key === 'Enter' || e.key === ' ') handleDeviceSelect(null); }}
              >
                <Icon name="speaker" size="xs" />
                <span class="device-item-name">{$_('settings.systemDefault', { default: 'System default' })}</span>
              </div>
              {#each deviceList.devices as device, i (`${device.id}-${i}`)}
                <div
                  class="device-dropdown-item"
                  class:selected={$appSettings.outputDevice === device.id}
                  role="option"
                  aria-selected={$appSettings.outputDevice === device.id}
                  tabindex="0"
                  on:click={() => handleDeviceSelect(device)}
                  on:keydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); handleDeviceSelect(device); } }}
                >
                  <Icon name={getDeviceIcon(device)} size="xs" />
                  <span class="device-item-name">{device.extended[0] ?? device.name}</span>
                  {#if device.dac_badge}
                    <span class="device-dac-badge" class:is-dac={device.is_external_dac}>{device.dac_badge}</span>
                  {/if}
                  <span
                    class="device-info-pill"
                    class:active={infoPopoverDevice?.id === device.id}
                    on:click={(e) => handleInfoClick(e, device)}
                    role="button"
                    tabindex="0"
                    aria-label="Device information"
                    on:keydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); e.stopPropagation(); handleInfoClick(e, device); } }}
                  >i</span>
                  {#if infoPopoverDevice?.id === device.id}
                    <div class="device-info-popover" role="tooltip">
                      <div class="device-info-primary">{device.extended[0] ?? device.name}</div>
                      {#if device.driver}<div class="device-info-row"><span class="device-info-label">Driver</span><span>{device.driver}</span></div>{/if}
                      <div class="device-info-row"><span class="device-info-label">Interface</span><span>{device.interface_type}</span></div>
                      <div class="device-info-row"><span class="device-info-label">Type</span><span>{device.device_type}</span></div>
                    </div>
                  {/if}
                </div>
              {/each}
            {:else}
              <div class="device-dropdown-item empty-item">
                <span>{$_('settings.noDevices', { default: 'No devices found' })}</span>
              </div>
            {/if}
          </div>
        {/if}
      </div>
    </SettingRow>

    <!-- 2b. Exclusive DAC Mode / iOS Rate-Match -->
    <SettingRow
      id="setting-exclusive-mode"
      label={exclusiveLabel}
      description={exclusiveDescription}
      disabled={exclusiveDisabled}
      disabledReason={outputDeviceDisabled ? 'Requires Native or Rodio driver' : exclusiveCapability?.reason ?? undefined}
      controlLayout={isRateMatchMode || !!(exclusiveError || telemetry?.exclusive_error) ? 'stack' : 'inline'}
    >
      <div class="exclusive-control">
        {#if isRateMatchMode}
          <span class="device-dac-badge">Non-exclusive</span>
        {/if}
        <SettingToggle
          checked={$appSettings.exclusiveMode}
          label={`Toggle ${exclusiveLabel}`}
          disabled={exclusiveDisabled}
          on:change={(e) => handleToggleExclusive(e.detail)}
        />
        {#if exclusiveError || telemetry?.exclusive_error}
          <span class="exclusive-error">{exclusiveError ?? telemetry?.exclusive_error}</span>
        {/if}
      </div>
    </SettingRow>

    {#if telemetry && !outputDeviceDisabled}
      <div class="real-output-status" class:is-warning={telemetry.output_fallback_active || telemetry.exclusive_suspended}>
        <div class="real-output-line">
          <span class="real-output-label">Actual Output:</span>
          <strong>{telemetry.output_device}</strong>
          <span class="real-output-meta">
            • {(telemetry.device_sample_rate / 1000).toFixed(1).replace(/\.0$/, '')} kHz / {telemetry.device_channels}ch
            • {telemetry.exclusive_active
              ? 'Exclusive (Bit-Perfect)'
              : telemetry.rate_match_active
                ? 'Rate-Matched (Shared iOS Mixer)'
                : telemetry.exclusive_suspended
                  ? 'Suspended (Shared)'
                  : 'Shared'}
          </span>
          {#if telemetry.is_external_dac}
            <span class="device-dac-badge is-dac">External DAC</span>
          {/if}
        </div>
        {#if telemetry.output_fallback_active && telemetry.output_fallback_reason}
          <div class="real-output-warning">{telemetry.output_fallback_reason}</div>
        {/if}
      </div>
    {/if}

    {#if !outputDeviceDisabled}
      <SettingRow
        id="setting-auto-switch-dac"
        label="Auto-Switch to External DAC"
        description="Automatically switch output and apply saved EQ profile when a USB/external DAC is connected."
      >
        <SettingToggle
          checked={$appSettings.autoSwitchDac}
          label="Toggle Auto-Switch to External DAC"
          on:change={(e) => appSettings.setAutoSwitchDac(e.detail)}
        />
      </SettingRow>
    {/if}

    <!-- 4. ReplayGain -->
    <SettingRow
      id="setting-replay-gain"
      label={$_('settings.replayGain', { default: 'ReplayGain' })}
      description={$_('settings.replayGainDesc', { default: 'Normalizes track volume so loud and quiet songs sound consistent.' })}
      disabled={dspBypassedByExclusive}
      disabledReason="Bypassed while Exclusive DAC Mode is active (bit-perfect)"
    >
      <SettingToggle
        checked={$appSettings.replayGainEnabled}
        label={$_('settings.toggleReplayGain', { default: 'Toggle ReplayGain' })}
        disabled={dspBypassedByExclusive}
        on:change={(e) => handleToggleReplayGain(e.detail)}
      />
    </SettingRow>

    {#if $appSettings.replayGainEnabled}
      <SettingRow
        id="setting-replay-gain-mode"
        label="ReplayGain Mode"
        description="Choose per-track normalization or album-level dynamics preservation."
        controlLayout="stack"
      >
        <div class="segmented-pill">
          <button type="button" class="segment-btn" class:active={$appSettings.replayGainMode === 'track'} on:click={() => appSettings.setReplayGainMode('track')}>Track</button>
          <button type="button" class="segment-btn" class:active={$appSettings.replayGainMode === 'album'} on:click={() => appSettings.setReplayGainMode('album')}>Album</button>
          <button type="button" class="segment-btn" class:active={$appSettings.replayGainMode === 'smart'} on:click={() => appSettings.setReplayGainMode('smart')}>Smart</button>
        </div>
      </SettingRow>

      <SettingRow
        id="setting-replay-gain-preamp"
        label="ReplayGain Preamp & Clipping"
        description="Adjust target loudness (-6 to +6 dB) and prevent positive gain from clipping."
        controlLayout="stack"
      >
        <div class="rg-controls-col">
          <div class="setting-slider-row">
            <input
              type="range"
              min="-6"
              max="6"
              step="0.5"
              class="setting-slider"
              value={$appSettings.replayGainPreampDb}
              on:input={(e) => appSettings.setReplayGainPreampDb(parseFloat(e.currentTarget.value))}
              aria-label="ReplayGain Preamp dB"
            />
            <span class="slider-value-display">
              {$appSettings.replayGainPreampDb >= 0 ? '+' : ''}{$appSettings.replayGainPreampDb.toFixed(1)} dB
            </span>
          </div>
          <div class="rg-scan-row">
            <span class="rg-stats-text">
              {$replayGainStats.scanned_count}/{$replayGainStats.total_local} scanned
            </span>
            {#if $replayGainStats.is_scanning || $replayGainProgress}
              <button type="button" class="btn-customize-eq" on:click={() => stopReplayGainScan()}>
                Cancel ({$replayGainProgress ? `${$replayGainProgress.done}/${$replayGainProgress.total}` : '...'})
              </button>
            {:else}
              <button type="button" class="btn-customize-eq" on:click={() => startReplayGainScan('library', { rescan: false })}>
                Scan Unscanned
              </button>
              <button type="button" class="btn-customize-eq" on:click={() => startReplayGainScan('library', { rescan: true })}>
                Rescan All
              </button>
            {/if}
          </div>
        </div>
      </SettingRow>
    {/if}

    <!-- 4b. Offline Audio Analysis (bliss-audio) -->
    {#if $audioAnalysisStats.available}
      <SettingRow
        id="setting-audio-analysis"
        label={$_('settings.audioAnalysis', { default: 'Acoustic Audio Analysis' })}
        description={$_('settings.audioAnalysisDesc', { default: 'Analyzes tempo, energy, brightness, and harmony offline for Track Radio, Daily Mixes, and acoustic Smart Playlists.' })}
        controlLayout="stack"
      >
        <div class="rg-scan-row">
          <span class="rg-stats-text">
            {$audioAnalysisStats.analyzed_count}/{$audioAnalysisStats.total_local} {$_('settings.audioAnalysisAnalyzed', { default: 'analyzed' })}
            {#if $audioAnalysisProgress?.current_title}
              · {$audioAnalysisProgress.current_title}
            {/if}
          </span>
          {#if $audioAnalysisStats.is_scanning || $audioAnalysisProgress}
            <button type="button" class="btn-customize-eq" on:click={() => stopAudioAnalysisScan()}>
              {$_('common.cancel', { default: 'Cancel' })} ({$audioAnalysisProgress ? `${$audioAnalysisProgress.done}/${$audioAnalysisProgress.total}` : '...'})
            </button>
          {:else}
            <button type="button" class="btn-customize-eq" on:click={() => startAudioAnalysisScan(false)}>
              {$_('settings.audioAnalysisScanNew', { default: 'Analyze Library' })}
            </button>
            <button type="button" class="btn-customize-eq" on:click={() => startAudioAnalysisScan(true)}>
              {$_('settings.audioAnalysisRescanAll', { default: 'Re-analyze All' })}
            </button>
          {/if}
        </div>
      </SettingRow>
    {/if}

    <!-- 5. Safety Limiter -->
    {#if $appSettings.audioBackend !== 'html5'}
      <SettingRow
        id="setting-limiter"
        label={$_('settings.limiter', { default: 'Safety Limiter' })}
        description={$_('settings.limiterDesc', { default: 'Prevents clipping and distortion from volume boosts and EQ gains.' })}
        disabled={dspBypassedByExclusive}
        disabledReason="Bypassed while Exclusive DAC Mode is active (bit-perfect)"
      >
        <SettingToggle
          checked={$appSettings.limiterEnabled}
          label={$_('settings.toggleLimiter', { default: 'Toggle Safety Limiter' })}
          disabled={dspBypassedByExclusive}
          on:change={(e) => handleToggleLimiter(e.detail)}
        />
      </SettingRow>
    {/if}

    <!-- 6. Equalizer -->
    <SettingRow
      id="setting-equalizer"
      label={$_('settings.equalizer', { default: 'Equalizer' })}
      description={$_('settings.equalizerDesc', { default: 'Fine-tune audio frequencies across customizable frequency bands.' })}
      disabled={dspBypassedByExclusive}
      disabledReason="Bypassed while Exclusive DAC Mode is active (bit-perfect)"
      controlLayout="stack"
    >
      <div class="eq-control-group">
        {#if !outputDeviceDisabled}
          <button
            type="button"
            class="btn-customize-eq"
            disabled={dspBypassedByExclusive}
            on:click={handleSaveDeviceProfile}
            title="Save current EQ preset and preamp for the active output device"
          >
            <span>Save for Device</span>
          </button>
        {/if}
        <button
          type="button"
          class="btn-customize-eq"
          disabled={dspBypassedByExclusive}
          on:click={() => dispatch('openEqEditor')}
        >
          <Icon name="sliders" size={14} />
          <span>{$_('settings.customizeEqualizer', { default: 'Configure' })}</span>
        </button>
        <SettingToggle
          checked={$equalizer.enabled}
          label={$_('settings.toggleEqualizer', { default: 'Toggle Equalizer' })}
          disabled={dspBypassedByExclusive}
          on:change={(e) => equalizer.setEnabled(e.detail)}
        />
      </div>
    </SettingRow>

    <SettingRow
      id="setting-audion-chain"
      label={$_('audionChain.title', { default: 'Audion Chain' })}
      description={$_('audionChain.subtitle', { default: 'Inspect the live audio signal path and bit-perfect verdict.' })}
    >
      <button
        type="button"
        class="refresh-btn"
        on:click={() => isStatsForNerdsOpen.set(true)}
      >
        {$_('audionChain.openButton', { default: 'Inspect Chain' })}
      </button>
    </SettingRow>

    <SettingRow
      id="setting-compatibility-mode"
      label={$_('settings.compatibilityMode', { default: 'Compatibility mode (HTML5 fallback)' })}
      description={$_('settings.compatibilityModeDesc', { default: 'Force WebView HTML5 audio instead of the native engine. Disables exclusive DAC mode, output device selection, skip silence, automix, safety limiter, and stream caching.' })}
    >
      <div class="driver-control-wrap">
        <SettingToggle
          checked={compatibilityMode}
          label={$_('settings.compatibilityMode', { default: 'Compatibility mode (HTML5 fallback)' })}
          on:change={(e) => appSettings.setAudioBackend(e.detail ? 'html5' : 'auto')}
        />
        {#if showRefreshNotice}
          <div class="refresh-notice">
            <Icon name="info" size="xs" />
            <span>{$_('settings.restartRequired', { default: 'Restart required' })}</span>
            <button type="button" class="refresh-btn" on:click={handleRefresh}>
              <Icon name="refresh" size="sm" />
              <span>{$_('settings.refresh', { default: 'Reload' })}</span>
            </button>
          </div>
        {/if}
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

  .driver-control-wrap {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 6px;
  }

  .segmented-pill {
    display: inline-flex;
    padding: 3px;
    background: var(--bg-base);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md, 8px);
    gap: 2px;
  }

  .segment-btn {
    padding: 5px 12px;
    font-size: 13px;
    font-weight: 500;
    color: var(--text-secondary);
    background: transparent;
    border: none;
    border-radius: 6px;
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
  }

  .segment-btn:hover {
    color: var(--text-primary);
  }

  .segment-btn.active {
    background: var(--bg-elevated);
    color: var(--text-primary);
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.2);
  }

  .refresh-notice {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--text-subdued);
  }

  .refresh-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 8px;
    background: var(--bg-highlight);
    border: 1px solid var(--border-color);
    border-radius: 4px;
    color: var(--text-primary);
    font-size: 11px;
    cursor: pointer;
  }

  .device-dropdown-wrap {
    position: relative;
    width: 220px;
  }

  .exclusive-control {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: 8px;
    max-width: 100%;
  }

  .exclusive-error {
    color: var(--danger-text, #e5484d);
    font-size: 11px;
    max-width: min(260px, 100%);
    overflow-wrap: break-word;
    text-align: right;
  }

  :global(html.layout-mobile) .exclusive-control {
    justify-content: flex-start;
  }

  :global(html.layout-mobile) .exclusive-error {
    flex-basis: 100%;
    max-width: 100%;
    text-align: left;
  }

  .device-dropdown-trigger {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    height: 36px;
    padding: 0 12px;
    background: var(--bg-base);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-sm, 6px);
    color: var(--text-primary);
    font-size: 13px;
    cursor: pointer;
    transition: border-color var(--transition-fast);
  }

  .device-dropdown-trigger:hover:not(:disabled),
  .device-dropdown-trigger.open {
    border-color: var(--accent-primary);
  }

  .device-dropdown-trigger:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .device-dropdown-label {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    text-align: left;
  }

  .device-dropdown-chevron {
    color: var(--text-subdued);
    transition: transform var(--transition-fast);
    display: flex;
    align-items: center;
  }

  .device-dropdown-chevron.rotated {
    transform: rotate(180deg);
  }

  .device-dropdown-menu {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    right: 0;
    background: var(--bg-elevated);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md, 8px);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.4);
    max-height: 240px;
    overflow-y: auto;
    z-index: 100;
    padding: 4px;
  }

  .device-dropdown-item {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 10px;
    border-radius: 4px;
    font-size: 13px;
    color: var(--text-secondary);
    cursor: pointer;
    transition: background-color var(--transition-fast), color var(--transition-fast);
    position: relative;
  }

  .device-dropdown-item:hover,
  .device-dropdown-item:focus {
    background: var(--bg-highlight);
    color: var(--text-primary);
    outline: none;
  }

  .device-dropdown-item.selected {
    color: var(--accent-primary);
    font-weight: 500;
  }

  .device-item-name {
    flex: 1;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .device-info-pill {
    font-size: 11px;
    font-style: italic;
    width: 16px;
    height: 16px;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 50%;
    background: var(--bg-surface);
    color: var(--text-subdued);
    border: 1px solid var(--border-color);
  }

  .device-info-popover {
    position: absolute;
    right: 0;
    top: calc(100% + 4px);
    width: 240px;
    background: var(--bg-surface);
    border: 1px solid var(--border-color);
    border-radius: 6px;
    padding: 8px 10px;
    box-shadow: 0 4px 14px rgba(0, 0, 0, 0.3);
    z-index: 150;
    font-size: 11px;
    color: var(--text-secondary);
  }

  .device-info-primary {
    font-weight: 600;
    color: var(--text-primary);
    margin-bottom: 4px;
  }

  .device-info-row {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    padding: 2px 0;
  }

  .real-output-status {
    margin: 8px 16px;
    padding: 10px 12px;
    border-radius: var(--radius-sm, 8px);
    background: var(--bg-base);
    border: 1px solid var(--border-color);
    font-size: 12px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .real-output-status.is-warning {
    border-color: #f59e0b;
    background: rgba(245, 158, 11, 0.08);
  }

  .real-output-line {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    color: var(--text-primary);
  }

  .real-output-label {
    color: var(--text-secondary);
  }

  .real-output-meta {
    color: var(--text-secondary);
  }

  .real-output-warning {
    color: #fbbf24;
    font-weight: 500;
  }

  .rg-controls-col {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 8px;
  }

  .rg-scan-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }

  .rg-stats-text {
    font-size: 12px;
    color: var(--text-secondary);
  }

  .eq-control-group {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .btn-customize-eq {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 6px 12px;
    min-height: 34px;
    background: var(--bg-elevated);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: var(--radius-md, 8px);
    color: var(--text-primary);
    font-size: 0.8125rem;
    font-weight: 500;
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .btn-customize-eq:hover:not(:disabled) {
    background: var(--bg-highlight);
    border-color: rgba(255, 255, 255, 0.16);
  }

  .btn-customize-eq:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  :global(html.layout-mobile) .rg-controls-col {
    width: 100%;
    align-items: stretch;
  }

  :global(html.layout-mobile) .eq-control-group {
    width: 100%;
    flex-wrap: wrap;
    justify-content: space-between;
  }

  :global(html.layout-mobile) .btn-customize-eq,
  :global(html.layout-mobile) .refresh-btn {
    min-height: 44px;
    padding: 0 14px;
    font-size: 0.8125rem;
  }

  :global(html.layout-mobile) .device-dropdown-trigger {
    height: 44px;
    font-size: 0.9375rem;
  }
</style>
