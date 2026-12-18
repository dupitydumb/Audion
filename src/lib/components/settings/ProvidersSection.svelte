<script lang="ts">
  import { _ } from "svelte-i18n";
  import Icon from "$lib/components/Icon.svelte";
  import SettingToggle from "./SettingToggle.svelte";
  import { providersStore, globalProviders, providerTelemetryStore, type ProviderItemEntry, type CascadeConfig, type CascadeOptions, type ProviderTelemetryEntry } from "$lib/plugins/providers";
  import { addToast } from "$lib/stores/toast";
  import { goToPlugins } from "$lib/stores/view";
  import { pluginStore } from "$lib/stores/plugin-store";
  import { getCapabilityLabel, humanizeIdentifier, type Translate } from "$lib/plugins/categories";
  import { appSettings } from "$lib/stores/settings";
  import SettingRow from "./SettingRow.svelte";
  import AdvancedGroup from "./AdvancedGroup.svelte";
  import { onMount } from "svelte";

  type ProviderType = "stream" | "metadata" | "lyrics";

  const SECTIONS: {
    type: ProviderType;
    icon: string;
    title: string;
    desc: string;
    emptyTitle: string;
    emptyHint: string;
  }[] = [
    {
      type: "stream",
      icon: "radio",
      title: "Audio Stream Providers",
      desc: "Resolves full-length playback streams. Priority #1 is tried first, with automatic fallback.",
      emptyTitle: "No audio stream providers registered",
      emptyHint: "Add an audio stream provider plugin or media server to play catalog tracks.",
    },
    {
      type: "metadata",
      icon: "search",
      title: "Metadata Catalog Providers",
      desc: "Searches remote catalogs for artwork, album details, and artist discovery.",
      emptyTitle: "No metadata catalog providers registered",
      emptyHint: "Install a metadata plugin to enable remote catalog searches.",
    },
    {
      type: "lyrics",
      icon: "mic-2",
      title: "Synchronized Lyrics Providers",
      desc: "Retrieves timestamped LRC lines and syllable karaoke tokens for active playback.",
      emptyTitle: "No lyrics providers registered",
      emptyHint: "Install a lyrics plugin to fetch synced lyrics automatically.",
    },
  ];

  $: providers = $providersStore;

  $: providersByType = {
    stream: providers.filter((p) => p.type === "stream").sort((a, b) => a.priority - b.priority),
    metadata: providers.filter((p) => p.type === "metadata").sort((a, b) => a.priority - b.priority),
    lyrics: providers.filter((p) => p.type === "lyrics").sort((a, b) => a.priority - b.priority),
  };

  const tr: Translate = (key, fallback) => $_(key, { default: fallback });

  // Provider owners arrive as display name, safe_name, or folder name.
  function ownerDisplay(owner: string): string {
    const match = $pluginStore.installed.find(
      (p) => p.folder_name === owner || p.manifest.safe_name === owner || p.name === owner
    );
    return match?.manifest.name ?? humanizeIdentifier(owner || "system");
  }

  function listFor(type: ProviderType, all: ProviderItemEntry[] = providers): ProviderItemEntry[] {
    return providersByType[type] || all.filter((p) => p.type === type).sort((a, b) => a.priority - b.priority);
  }

  function toggleProvider(type: ProviderType, id: string, current: boolean) {
    globalProviders.setProviderEnabled(type, id, !current);
    addToast(`${humanizeIdentifier(id)} ${!current ? "enabled" : "disabled"}`, "info");
  }

  function movePriority(type: ProviderType, id: string, direction: "up" | "down") {
    globalProviders.moveProviderPriority(type, id, direction);
  }

  function resetPriorities(type: ProviderType) {
    globalProviders.resetPriorities(type);
    addToast(`Reset ${getCapabilityLabel(type, tr)} provider priorities`, "info");
  }

  // Cascade configuration state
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
  onMount(() => {
    syncCascadeConfig();
  });

  // Reactive sync
  $: {
    if (cascadeEnabled !== undefined && maxRetries !== undefined) {
      syncCascadeConfig();
    }
  }

  // Index telemetry by provider ID for reactive lookups in the template
  $: telemetryById = new Map(telemetry.map((t) => [t.id, t]));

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

<section class="settings-section">
  {#if providers.length === 0}
    <div class="settings-card providers-empty">
      <Icon name="plugin" size={40} />
      <h3>No providers yet</h3>
      <p>Providers come from installed plugins. Head to the Plugin Manager to install one.</p>
      <button class="btn-primary" on:click={goToPlugins}>Browse Plugins</button>
    </div>
  {:else}
    {#each SECTIONS as section (section.type)}
      {@const list = listFor(section.type, providers)}
      <div class="provider-category" id={`setting-providers-${section.type}`}>
        <div class="category-header">
          <div class="category-title-group">
            <Icon name={section.icon} size={16} />
            <div>
              <h3>{section.title} ({list.length})</h3>
              <span class="category-desc">{section.desc}</span>
            </div>
          </div>
          {#if list.length > 1}
            <button class="btn-outline-compact btn-reset-order" on:click={() => resetPriorities(section.type)}>
              Reset Order
            </button>
          {/if}
        </div>

        {#if list.length === 0}
          <div class="category-empty">
            <p>{section.emptyTitle}</p>
            <span>{section.emptyHint}</span>
          </div>
        {:else}
          <div class="settings-card">
            {#each list as prov, idx (prov.id)}
              {@const tel = telemetryById.get(prov.id)}
              <div class="provider-row" class:disabled={!prov.enabled}>
                <div class="provider-info">
                  <div class="toggle-container">
                    <div class="provider-text">
                      <div class="provider-name-row">
                        <span class="provider-rank">#{idx + 1}</span>
                        <span class="setting-title">{prov.name}</span>
                        <span class="pill-badge" title={prov.ownerPlugin}>{ownerDisplay(prov.ownerPlugin)}</span>
                      </div>
                      {#if prov.description}
                        <p class="setting-description">{prov.description}</p>
                      {/if}
                    </div>
                    <SettingToggle
                      checked={prov.enabled}
                      label={`${prov.enabled ? "Disable" : "Enable"} ${prov.name}`}
                      on:change={() => toggleProvider(section.type, prov.id, prov.enabled)}
                    />
                  </div>
                </div>
                <div class="provider-actions">
                  <span class="provider-id-tag" title={prov.id}
                    >{getCapabilityLabel(section.type, tr)}</span
                  >
                  <div class="provider-status-badges">
                    {#if tel}
                      <span
                        class="status-badge {tel.status}"
                        title={`${tel.status} (${tel.totalRequests} requests, ${Math.round((tel.errorCount / (tel.successCount + tel.errorCount || 1)) * 100)}% errors)`}
                      >
                        <span class="status-dot" aria-hidden="true"></span>
                        <span>{tel.status}</span>
                      </span>
                    {:else}
                      <span class="status-badge idle" title="No telemetry data">
                        <span class="status-dot" aria-hidden="true"></span>
                        <span>Idle</span>
                      </span>
                    {/if}
                  </div>
                  <div class="priority-reorder-btns">
                    <button
                      class="icon-btn-sm"
                      disabled={idx === 0}
                      title="Increase priority"
                      aria-label="Increase priority"
                      on:click={() => movePriority(section.type, prov.id, "up")}
                    >
                      <Icon name="chevron-up" size={14} />
                    </button>
                    <button
                      class="icon-btn-sm"
                      disabled={idx === list.length - 1}
                      title="Decrease priority"
                      aria-label="Decrease priority"
                      on:click={() => movePriority(section.type, prov.id, "down")}
                    >
                      <Icon name="chevron-down" size={14} />
                    </button>
                  </div>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {/each}

    <!-- Cascade Configuration (Advanced) -->
    <div class="provider-category cascade-config-category" id="setting-providers-cascade">
    <div class="category-header">
      <div class="category-title-group">
        <Icon name="activity" size={16} />
        <div>
          <h3>{$_('settings.cascade', { default: 'Provider Cascade' })} ({$_('settings.advanced', { default: 'Advanced' })})</h3>
          <span class="category-desc">{$_('settings.cascadeSubtitle', { default: 'Configure automatic failover and retry behavior across stream, metadata, and lyrics providers' })}</span>
        </div>
      </div>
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
      >
        <SettingToggle
          checked={skipDegraded}
          label={$_('settings.cascadeSkipDegradedToggleLabel', { default: 'Toggle skip degraded providers' })}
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
      >
        <SettingToggle
          checked={skipOffline}
          label={$_('settings.cascadeSkipOfflineToggleLabel', { default: 'Toggle skip offline providers' })}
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
            >
              <SettingToggle
                checked={continueMetadataOnSuccess}
                label={$_('settings.cascadeContinueMetadataToggleLabel', { default: 'Toggle continue metadata cascade on success' })}
                on:change={(e) => appSettings.setCascadeContinueMetadataOnSuccess(e.detail)}
              />
            </SettingRow>

            <!-- Provider Status Summary -->
            <SettingRow
              id="setting-cascade-provider-status"
              label={$_('settings.cascadeProviderStatusTitle', { default: 'Provider Status Summary' })}
              description={$_('settings.cascadeProviderStatusDesc', {
                default: 'Current health status of registered providers based on telemetry.',
              })}
            >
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
          </AdvancedGroup>
        </div>
      </div>
    </div>
  {/if}
</section>

<style>
  .settings-card {
    padding: 0;
    gap: 0;
  }

  .providers-empty {
    align-items: center;
    text-align: center;
    gap: var(--spacing-sm);
    color: var(--text-secondary);
  }

  .providers-empty h3 {
    margin: 0;
    font-size: var(--font-size-base);
    color: var(--text-primary);
  }

  .providers-empty p {
    margin: 0;
    font-size: var(--font-size-sm);
    max-width: 40ch;
  }

  .provider-category {
    margin-bottom: var(--spacing-lg);
  }

  .provider-category:last-child {
    margin-bottom: 0;
  }

  .category-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--spacing-md);
    margin-bottom: var(--spacing-sm);
  }

  .category-title-group {
    display: flex;
    align-items: center;
    gap: var(--spacing-sm);
    color: var(--text-subdued);
  }

  .category-title-group h3 {
    margin: 0;
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-semibold);
    color: var(--text-primary);
  }

  .category-desc {
    font-size: var(--font-size-xs);
    color: var(--text-subdued);
  }

  .btn-reset-order {
    flex-shrink: 0;
  }

  .category-empty {
    border: 1px solid var(--border-color);
    background: var(--bg-surface);
    border-radius: var(--radius-lg, 12px);
    padding: var(--spacing-lg);
    text-align: center;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .category-empty p {
    margin: 0;
    font-size: var(--font-size-sm);
    color: var(--text-primary);
  }

  .category-empty span {
    font-size: var(--font-size-xs);
    color: var(--text-subdued);
  }

  .provider-row {
    display: flex;
    align-items: center;
    gap: var(--spacing-md);
    padding: var(--spacing-md);
    border-bottom: 1px solid var(--border-color);
  }

  .provider-row:last-child {
    border-bottom: none;
  }

  .provider-row.disabled .provider-text {
    opacity: 0.5;
  }

  .provider-info {
    flex: 1;
    min-width: 0;
  }

  .provider-text {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .provider-name-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--spacing-xs) var(--spacing-sm);
  }

  .provider-rank {
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
    color: var(--text-subdued);
    font-family: monospace;
  }

  .provider-actions {
    display: flex;
    align-items: center;
    gap: var(--spacing-sm);
    flex-shrink: 0;
  }

  .provider-id-tag {
    font-size: var(--font-size-xs);
    color: var(--text-subdued);
    background: var(--surface-subtle, rgba(255, 255, 255, 0.04));
    padding: 1px 6px;
    border-radius: var(--radius-sm);
  }

  .provider-status-badges {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-right: var(--spacing-sm);
  }

  .provider-status-badges .status-badge {
    font-size: 11px;
    padding: 2px 8px;
    min-width: auto;
    text-transform: capitalize;
  }

  .status-dot {
    width: 6px;
    height: 6px;
    border-radius: var(--radius-full, 9999px);
    background: currentColor;
    flex-shrink: 0;
  }

  .priority-reorder-btns {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .icon-btn-sm {
    background: transparent;
    border: 1px solid var(--border-color);
    color: var(--text-subdued);
    padding: 4px 6px;
    border-radius: var(--radius-sm);
    display: flex;
    align-items: center;
    justify-content: center;
    transition: color var(--transition-fast), background-color var(--transition-fast),
      border-color var(--transition-fast);
  }

  .icon-btn-sm:hover:not(:disabled) {
    color: var(--text-primary);
    background: var(--surface-subtle-hover, rgba(255, 255, 255, 0.08));
    border-color: var(--text-subdued);
  }

  .icon-btn-sm:disabled {
    opacity: 0.25;
    cursor: not-allowed;
  }

  :global(html.layout-mobile) .category-header {
    flex-direction: column;
    align-items: flex-start;
    gap: var(--spacing-sm);
  }

  :global(html.layout-mobile) .btn-reset-order {
    min-height: 44px;
  }

  :global(html.layout-mobile) .provider-row {
    flex-direction: column;
    align-items: stretch;
    gap: var(--spacing-sm);
  }

  :global(html.layout-mobile) .provider-actions {
    width: 100%;
    justify-content: space-between;
  }

  :global(html.layout-mobile) .icon-btn-sm {
    min-width: 44px;
    min-height: 44px;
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
    gap: 5px;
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
