<script lang="ts">
  import { _ } from "svelte-i18n";
  import { appSettings } from "$lib/stores/settings";
  import { globalProviders, providerTelemetryStore } from "$lib/plugins/providers";
  import { addToast } from "$lib/stores/toast";
  import SettingRow from "./SettingRow.svelte";
  import SettingToggle from "./SettingToggle.svelte";
  import AdvancedGroup from "./AdvancedGroup.svelte";

  export let open: boolean = true;

  // Get current settings
  $: cascadeEnabled = $appSettings.cascadeEnabled;
  $: maxRetries = $appSettings.cascadeMaxRetriesPerProvider;
  $: skipDegraded = $appSettings.cascadeSkipDegradedProviders;
  $: skipOffline = $appSettings.cascadeSkipOfflineProviders;
  $: errorRateThreshold = $appSettings.cascadeErrorRateThreshold;
  $: continueMetadataOnSuccess = $appSettings.cascadeContinueMetadataOnSuccess;

  // Track advanced state
  let advancedOpen = false;

  // Get telemetry for status summary
  $: telemetry = $providerTelemetryStore;

  // Helper to format error rate as percentage
  function formatErrorRate(rate: number): string {
    return `${Math.round(rate * 100)}%`;
  }

  // Validate error rate threshold (0.0-1.0)
  function handleErrorRateChange(e: Event) {
    const val = parseFloat((e.currentTarget as HTMLInputElement).value);
    if (!isNaN(val)) {
      appSettings.setCascadeErrorRateThreshold(val);
    }
  }

  // Sync the cascade config with ProviderRegistry when settings change
  function syncCascadeConfig() {
    globalProviders.setCascadeConfig({
      enabled: cascadeEnabled,
      maxRetriesPerProvider: maxRetries,
      skipDegradedProviders: skipDegraded,
      skipOfflineProviders: skipOffline,
      errorRateThreshold: errorRateThreshold,
      continueMetadataCascadeOnSuccess: continueMetadataOnSuccess,
    });
  }

  // Sync on mount and when settings change
  import { onMount } from "svelte";
  onMount(() => {
    syncCascadeConfig();
  });

  // Reactive sync
  $: {
    if (cascadeEnabled !== undefined && maxRetries !== undefined) {
      syncCascadeConfig();
    }
  }

  // Count provider statuses for summary
  $: statusCounts = (() => {
    const counts = { healthy: 0, degraded: 0, offline: 0, idle: 0 };
    for (const entry of telemetry) {
      if (entry.status === 'healthy') counts.healthy++;
      else if (entry.status === 'degraded') counts.degraded++;
      else if (entry.status === 'offline') counts.offline++;
      else if (entry.status === 'idle') counts.idle++;
    }
    return counts;
  })();
</script>

<section class="settings-section" aria-labelledby="cascade-heading">
  <div class="section-header-row">
    <h2 class="settings-section-title" id="cascade-heading">
      {$_('settings.cascade', { default: 'Provider Cascade' })}
    </h2>
    <p class="settings-section-desc">
      {$_('settings.cascadeSubtitle', { default: 'Configure automatic failover and retry behavior across stream, metadata, and lyrics providers' })}
    </p>
  </div>

  <div class="settings-card">
    <!-- Master Enable Toggle -->
    <SettingRow
      id="setting-cascade-enabled"
      label={$_('settings.cascadeEnabledTitle', { default: 'Enable Provider Cascade' })}
      description={$_('settings.cascadeEnabledDesc', {
        default: 'When enabled, Audion will automatically retry failed providers and cascade to the next available provider in the priority order.',
      })}
    >
      <SettingToggle
        checked={cascadeEnabled}
        label={$_('settings.cascadeEnabledToggleLabel', { default: 'Toggle provider cascade' })}
        on:change={(e) => appSettings.setCascadeEnabled(e.detail)}
      />
    </SettingRow>

    <!-- Max Retries Per Provider -->
    <SettingRow
      id="setting-cascade-max-retries"
      label={$_('settings.cascadeMaxRetriesTitle', { default: 'Max Retries Per Provider' })}
      description={$_('settings.cascadeMaxRetriesDesc', {
        default: 'Number of retry attempts per provider before cascading to the next provider (1-10). Higher values increase resilience but may delay playback.',
      })}
      controlLayout="stack"
    >
      <div class="cascade-slider-row">
        <input
          type="range"
          min="1"
          max="10"
          step="1"
          class="cascade-slider"
          value={maxRetries}
          on:input={(e) => appSettings.setCascadeMaxRetriesPerProvider(parseInt(e.currentTarget.value, 10))}
          aria-label={$_('settings.cascadeMaxRetriesLabel', { default: 'Max retries per provider' })}
        />
        <span class="slider-value-display">
          {maxRetries}
        </span>
      </div>
    </SettingRow>

    <!-- Skip Degraded Providers -->
    <SettingRow
      id="setting-cascade-skip-degraded"
      label={$_('settings.cascadeSkipDegradedTitle', { default: 'Skip Degraded Providers' })}
      description={$_('settings.cascadeSkipDegradedDesc', {
        default: 'Skip providers with high error rates (degraded status) during cascade. Degraded providers have an error rate above the threshold.',
      })}
      disabled={!cascadeEnabled}
    >
      <SettingToggle
        checked={skipDegraded}
        label={$_('settings.cascadeSkipDegradedToggleLabel', { default: 'Toggle skip degraded providers' })}
        disabled={!cascadeEnabled}
        on:change={(e) => appSettings.setCascadeSkipDegradedProviders(e.detail)}
      />
    </SettingRow>

    <!-- Skip Offline Providers -->
    <SettingRow
      id="setting-cascade-skip-offline"
      label={$_('settings.cascadeSkipOfflineTitle', { default: 'Skip Offline Providers' })}
      description={$_('settings.cascadeSkipOfflineDesc', {
        default: 'Skip providers that are completely offline (consecutive failures with no successes).',
      })}
      disabled={!cascadeEnabled}
    >
      <SettingToggle
        checked={skipOffline}
        label={$_('settings.cascadeSkipOfflineToggleLabel', { default: 'Toggle skip offline providers' })}
        disabled={!cascadeEnabled}
        on:change={(e) => appSettings.setCascadeSkipOfflineProviders(e.detail)}
      />
    </SettingRow>

    <!-- Advanced Section -->
    <div class="cascade-advanced-wrap">
      <AdvancedGroup bind:open={advancedOpen} title={$_('settings.advanced', { default: 'Advanced' })}>
        <div class="advanced-card">
          <!-- Error Rate Threshold -->
          <SettingRow
            id="setting-cascade-error-rate"
            label={$_('settings.cascadeErrorRateTitle', { default: 'Error Rate Threshold' })}
            description={$_('settings.cascadeErrorRateDesc', {
              default: 'Providers with an error rate above this threshold (0.0-1.0) are considered degraded and skipped during cascade when "Skip Degraded Providers" is enabled.',
            })}
            disabled={!cascadeEnabled}
            controlLayout="stack"
          >
            <div class="cascade-slider-row">
              <input
                type="range"
                min="0"
                max="1"
                step="0.05"
                class="cascade-slider"
                value={errorRateThreshold}
                on:input={handleErrorRateChange}
                disabled={!cascadeEnabled}
                aria-label={$_('settings.cascadeErrorRateLabel', { default: 'Error rate threshold' })}
              />
              <span class="slider-value-display">
                {formatErrorRate(errorRateThreshold)}
              </span>
            </div>
          </SettingRow>

          <!-- Continue Metadata Cascade on Success -->
          <SettingRow
            id="setting-cascade-continue-metadata"
            label={$_('settings.cascadeContinueMetadataTitle', { default: 'Continue Metadata Cascade on Success' })}
            description={$_('settings.cascadeContinueMetadataDesc', {
              default: 'When enabled, metadata searches will continue querying additional providers even after finding results, merging data from multiple sources. When disabled (default), metadata cascade stops at the first successful provider.',
            })}
            disabled={!cascadeEnabled}
          >
            <SettingToggle
              checked={continueMetadataOnSuccess}
              label={$_('settings.cascadeContinueMetadataToggleLabel', { default: 'Toggle continue metadata cascade on success' })}
              disabled={!cascadeEnabled}
              on:change={(e) => appSettings.setCascadeContinueMetadataOnSuccess(e.detail)}
            />
          </SettingRow>

          <!-- Provider Status Summary -->
          <div class="setting-row cascade-status-row">
            <div class="setting-row-info">
              <span class="setting-row-label">
                {$_('settings.cascadeProviderStatusTitle', { default: 'Provider Status Summary' })}
              </span>
              <span class="setting-row-desc">
                {$_('settings.cascadeProviderStatusDesc', {
                  default: 'Current health status of registered providers based on telemetry.',
                })}
              </span>
            </div>
            <div class="cascade-status-summary">
              <span class="status-badge healthy" title={$_('settings.cascadeStatusHealthy', { default: 'Healthy' })}>
                {$_('settings.cascadeStatusHealthy', { default: 'Healthy' })}: {statusCounts.healthy}
              </span>
              <span class="status-badge degraded" title={$_('settings.cascadeStatusDegraded', { default: 'Degraded' })}>
                {$_('settings.cascadeStatusDegraded', { default: 'Degraded' })}: {statusCounts.degraded}
              </span>
              <span class="status-badge offline" title={$_('settings.cascadeStatusOffline', { default: 'Offline' })}>
                {$_('settings.cascadeStatusOffline', { default: 'Offline' })}: {statusCounts.offline}
              </span>
              <span class="status-badge idle" title={$_('settings.cascadeStatusIdle', { default: 'Idle' })}>
                {$_('settings.cascadeStatusIdle', { default: 'Idle' })}: {statusCounts.idle}
              </span>
            </div>
          </SettingRow>
        </div>
      </AdvancedGroup>
    </div>
  </div>
</section>

<style>
  .settings-section {
    margin-bottom: var(--spacing-md, 16px);
  }

  .section-header-row {
    margin-bottom: 12px;
  }

  .settings-section-title {
    font-size: 16px;
    font-weight: 600;
    color: var(--text-primary);
    margin: 0 0 3px 0;
    letter-spacing: -0.01em;
  }

  .settings-section-desc {
    font-size: 13px;
    color: var(--text-secondary);
    margin: 0;
    line-height: 1.4;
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

  .cascade-slider-row {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    max-width: 320px;
  }

  .cascade-slider {
    flex: 1;
    min-width: 0;
    height: 6px;
    -webkit-appearance: none;
    appearance: none;
    background: var(--bg-base);
    border-radius: 3px;
    outline: none;
    cursor: pointer;
  }

  .cascade-slider::-webkit-slider-thumb {
    -webkit-appearance: none;
    appearance: none;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    background: var(--accent-primary);
    cursor: pointer;
    transition: transform 0.1s ease;
  }

  .cascade-slider::-webkit-slider-thumb:hover {
    transform: scale(1.2);
  }

  .cascade-slider::-moz-range-thumb {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    background: var(--accent-primary);
    border: none;
    cursor: pointer;
  }

  .cascade-slider:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .slider-value-display {
    font-size: 14px;
    font-weight: 600;
    color: var(--text-primary);
    min-width: 36px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .cascade-advanced-wrap {
    padding: 12px 16px 16px;
    border-top: 1px solid var(--border-color);
    background: var(--surface-subtle, rgba(128, 128, 128, 0.08));
  }

  .advanced-card {
    background-color: var(--bg-base);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md, 8px);
    overflow: hidden;
    margin-top: 8px;
  }

  .cascade-status-summary {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }

  .status-badge {
    display: inline-flex;
    align-items: center;
    padding: 4px 10px;
    border-radius: var(--radius-full, 9999px);
    font-size: 12px;
    font-weight: 500;
    white-space: nowrap;
  }

  .status-badge.healthy {
    background: rgba(74, 222, 128, 0.15);
    color: #4ade80;
    border: 1px solid rgba(74, 222, 128, 0.3);
  }

  .status-badge.degraded {
    background: rgba(251, 191, 36, 0.15);
    color: #fbbf24;
    border: 1px solid rgba(251, 191, 36, 0.3);
  }

  .status-badge.offline {
    background: rgba(239, 68, 68, 0.15);
    color: #ef4444;
    border: 1px solid rgba(239, 68, 68, 0.3);
  }

  .status-badge.idle {
    background: rgba(156, 163, 175, 0.15);
    color: #9ca3af;
    border: 1px solid rgba(156, 163, 175, 0.3);
  }

  :global(html.layout-mobile) .cascade-slider-row {
    width: 100%;
    max-width: none;
  }

  :global(html.layout-mobile) .cascade-status-summary {
    width: 100%;
    justify-content: flex-start;
  }

  :global(html.layout-mobile) .status-badge {
    flex: 1 0 auto;
    justify-content: center;
    min-width: 0;
  }
</style>