<script lang="ts">
  import { createEventDispatcher } from 'svelte';
  import { _ } from 'svelte-i18n';
  import { isMobile } from '$lib/stores/mobile';
  import {
    equalizer,
    customEqPresets,
    BUILTIN_PRESETS,
    formatFreqLabel,
    MIN_FREQ,
    MAX_FREQ,
    MIN_GAIN,
    MAX_GAIN,
    MIN_PREAMP_DB,
    MAX_PREAMP_DB,
    MAX_BANDS,
    type FilterType,
  } from '$lib/stores/equalizer';
  import EqResponseCurve from './EqResponseCurve.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import { addToast } from '$lib/stores/toast';
  import { portal } from '$lib/actions/portal';
  import { isTauri } from '$lib/api/tauri';
  import { searchAutoEqProfiles, type AutoEqProfile, type HeadphoneFormFactor } from '$lib/data/autoeq-presets';

  let autoEqInput: HTMLInputElement | null = null;

  async function handleExportAutoEq() {
    const content = equalizer.exportAutoEqText();
    const rawName = $equalizer.currentPreset || 'audion-eq';
    const safeName = rawName.replace(/[^a-z0-9_-]+/gi, '-').replace(/^-+|-+$/g, '') || 'audion-eq';
    const fileName = `${safeName}.txt`;

    if (isTauri() && !$isMobile) {
      try {
        const { save } = await import('@tauri-apps/plugin-dialog');
        const { writeTextFile } = await import('@tauri-apps/plugin-fs');
        const path = await save({
          defaultPath: fileName,
          filters: [{ name: 'AutoEQ / Text', extensions: ['txt'] }],
        });
        if (!path) return;
        await writeTextFile(path, content);
        addToast(`Exported EQ preset to ${fileName}`, 'success', 3000);
        return;
      } catch (err) {
        console.warn('[Equalizer] Tauri export failed, falling back to browser download:', err);
      }
    }

    if ($isMobile && typeof navigator !== 'undefined' && typeof navigator.share === 'function' && typeof File !== 'undefined') {
      try {
        const file = new File([content], fileName, { type: 'text/plain;charset=utf-8' });
        const canShareFiles = typeof navigator.canShare === 'function' ? navigator.canShare({ files: [file] }) : true;
        if (canShareFiles) {
          await navigator.share({ title: rawName, files: [file] });
          addToast(`Shared ${fileName}`, 'success', 3000);
          return;
        }
      } catch (err) {
        if (err instanceof Error && err.name === 'AbortError') return;
      }
    }

    try {
      const blob = new Blob([content], { type: 'text/plain;charset=utf-8' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = fileName;
      document.body.appendChild(a);
      a.click();
      document.body.removeChild(a);
      URL.revokeObjectURL(url);
      addToast(`Exported ${fileName}`, 'success', 3000);
    } catch {
      try {
        await navigator.clipboard.writeText(content);
        addToast('Copied AutoEQ preset to clipboard', 'success', 3000);
      } catch (err) {
        addToast(`Export failed: ${err instanceof Error ? err.message : String(err)}`, 'error');
      }
    }
  }

  async function handleAutoEqFileChange(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const baseName = file.name.replace(/\.[^.]+$/, '') || 'AutoEQ Import';
      const res = equalizer.importAutoEqText(text, baseName);
      addToast(`Imported '${res.name}' (${res.appliedBands} bands, preamp ${res.preampDb >= 0 ? '+' : ''}${res.preampDb.toFixed(1)} dB)`, 'success', 4000);
    } catch (err) {
      addToast(`AutoEQ import failed: ${err instanceof Error ? err.message : String(err)}`, 'error', 4500);
    } finally {
      input.value = '';
    }
  }

  $: allPresets = [...BUILTIN_PRESETS, ...$customEqPresets];

  const dispatch = createEventDispatcher<{ back: void }>();

  let selectedBandIndex: number | null = null;
  let savePresetOpen = false;
  let savePresetName = '';
  let autoEqBrowserOpen = false;
  let autoEqQuery = '';
  let autoEqTypeFilter: HeadphoneFormFactor | 'All' = 'All';
  const AUTOEQ_TYPES: (HeadphoneFormFactor | 'All')[] = ['All', 'IEM', 'Over-Ear', 'TWS', 'On-Ear'];

  $: filteredAutoEq = autoEqBrowserOpen ? searchAutoEqProfiles(autoEqQuery, autoEqTypeFilter) : [];

  function applyBundledAutoEq(profile: AutoEqProfile) {
    const typeMap: Record<string, string> = {
      peaking: 'PK',
      lowShelf: 'LSC',
      highShelf: 'HSC',
      lowPass: 'LP',
      highPass: 'HP',
      bandPass: 'BP',
      notch: 'NO',
      allPass: 'AP',
    };
    const lines = [`Preamp: ${profile.preampDb.toFixed(1)} dB`];
    profile.bands.forEach((band, idx) => {
      const code = typeMap[band.filterType] || 'PK';
      lines.push(`Filter ${idx + 1}: ON ${code} Fc ${Math.round(band.frequency)} Hz Gain ${band.gain.toFixed(1)} dB Q ${band.q.toFixed(2)}`);
    });
    const label = `${profile.brand} ${profile.model}`;
    const res = equalizer.importAutoEqText(lines.join('\n'), label);
    selectedBandIndex = null;
    addToast(`Applied AutoEQ "${res.name}" (${res.appliedBands} bands, preamp ${res.preampDb.toFixed(1)} dB)`, 'success', 3500);
  }

  $: FILTER_TYPE_LABELS = {
    peaking: $_('settings.eqFilterPeak'),
    lowShelf: $_('settings.eqFilterLowShelf'),
    highShelf: $_('settings.eqFilterHighShelf'),
    lowPass: $_('settings.eqFilterLowPass'),
    highPass: $_('settings.eqFilterHighPass'),
    bandPass: $_('settings.eqFilterBandPass'),
    notch: $_('settings.eqFilterNotch'),
    allPass: $_('settings.eqFilterAllPass'),
  } as Record<FilterType, string>;

  $: FILTER_TYPE_GROUPS = [
    { label: $_('settings.eqGroupGain'), types: ['peaking', 'lowShelf', 'highShelf'] as FilterType[] },
    { label: $_('settings.eqGroupFilter'), types: ['lowPass', 'highPass', 'bandPass', 'notch', 'allPass'] as FilterType[] },
  ];
  const GAINLESS_FILTERS = new Set<FilterType>(['lowPass', 'highPass', 'bandPass', 'notch', 'allPass']);

  function formatGain(g: number): string {
    const r = Math.round(g * 10) / 10;
    return `${r > 0 ? '+' : ''}${r.toFixed(1)} dB`;
  }

  function selectBand(i: number) {
    selectedBandIndex = selectedBandIndex === i ? null : i;
  }

  function addBand() {
    const newIndex = equalizer.addBand(1000);
    if (newIndex >= 0) selectedBandIndex = newIndex;
  }

  function removeSelectedBand() {
    if (selectedBandIndex === null) return;
    equalizer.removeBand(selectedBandIndex);
    selectedBandIndex = null;
  }

  function openSavePreset() {
    savePresetName = '';
    savePresetOpen = true;
  }

  function confirmSavePreset() {
    if (!savePresetName.trim()) return;
    equalizer.saveCurrentAsPreset(savePresetName.trim());
    savePresetOpen = false;
  }
</script>

<div class="eq-editor">
  {#if !$isMobile}
    <div class="eq-editor-topbar">
      <button class="eq-back-btn" on:click={() => dispatch('back')} aria-label={$_('settings.backToAudio')}>
        <Icon name="arrow-left" size={16} />
        <span>{$_('settings.backToAudio', { default: 'Back to Sound' })}</span>
      </button>
    </div>
  {/if}

  <div class="eq-editor-body">
    <div class="eq-graph-header">
      <span class="eq-graph-title">{$_('settings.equalizer')}</span>
      <button
        class="toggle-btn"
        class:active={$equalizer.enabled}
        on:click={() => equalizer.setEnabled(!$equalizer.enabled)}
        role="switch"
        aria-checked={$equalizer.enabled}
        aria-label={$_('settings.equalizer')}
      >
        <div class="toggle-handle"></div>
      </button>
    </div>

    <EqResponseCurve bind:selectedBandIndex on:select={(e) => selectedBandIndex = e.detail} />

    {#if $equalizer.bands.length > 0}
      <div class="eq-band-chips" role="listbox" aria-label="Equalizer bands">
        {#each $equalizer.bands as band, i (i)}
          {@const gainless = GAINLESS_FILTERS.has(band.filterType)}
          <button
            type="button"
            class="eq-band-chip"
            class:active={selectedBandIndex === i}
            class:bypassed={!band.enabled}
            role="option"
            aria-selected={selectedBandIndex === i}
            on:click={() => selectBand(i)}
          >
            <span class="eq-chip-freq">{formatFreqLabel(band.frequency)} Hz</span>
            <span class="eq-chip-gain">
              {gainless ? FILTER_TYPE_LABELS[band.filterType] : formatGain(band.gain)}
            </span>
          </button>
        {/each}
      </div>
    {/if}

    <div class="eq-editor-toolbar">
      <div class="eq-editor-toolbar-actions">
        <button class="btn-secondary-small" on:click={addBand} disabled={$equalizer.bands.length >= MAX_BANDS}>
          <Icon name="plus" size={13} />
          <span>{$_('settings.eqAddBand')}</span>
        </button>
        <button
          class="btn-secondary-small"
          class:active={autoEqBrowserOpen}
          on:click={() => (autoEqBrowserOpen = !autoEqBrowserOpen)}
        >
          <Icon name="headphones" size={13} />
          <span>AutoEQ DB</span>
        </button>
        <button class="btn-secondary-small" on:click={() => autoEqInput?.click()}>
          <Icon name="upload" size={13} />
          <span>Import AutoEQ (.txt)</span>
        </button>
        <button class="btn-secondary-small" on:click={handleExportAutoEq} disabled={$equalizer.bands.length === 0}>
          <Icon name="download" size={13} />
          <span>Export (.txt)</span>
        </button>
      </div>
      <input
        bind:this={autoEqInput}
        type="file"
        accept=".txt,text/plain"
        style="display: none;"
        on:change={handleAutoEqFileChange}
      />
      <span class="eq-band-count">{$_('settings.eqBandSlash', { values: { count: $equalizer.bands.length, max: MAX_BANDS } })}</span>
    </div>

    {#if autoEqBrowserOpen}
      <div class="autoeq-db-panel" role="region" aria-label="Headphone AutoEQ Database">
        <div class="autoeq-db-top">
          <div class="autoeq-search">
            <Icon name="search" size={14} />
            <input
              type="text"
              placeholder="Search headphone or IEM (e.g. HD 600, XM5, Chu II, AirPods)..."
              bind:value={autoEqQuery}
              spellcheck="false"
            />
            {#if autoEqQuery}
              <button type="button" class="btn-text-small" on:click={() => (autoEqQuery = '')} aria-label="Clear">
                <Icon name="x" size={13} />
              </button>
            {/if}
          </div>
          <div class="autoeq-type-chips">
            {#each AUTOEQ_TYPES as t}
              <button
                type="button"
                class="preset-pill"
                class:active={autoEqTypeFilter === t}
                on:click={() => (autoEqTypeFilter = t)}
              >
                {t}
              </button>
            {/each}
          </div>
        </div>
        <div class="autoeq-list">
          {#if filteredAutoEq.length === 0}
            <span class="eq-preamp-hint">No matching headphone profiles found.</span>
          {:else}
            {#each filteredAutoEq as prof (prof.id)}
              <div class="autoeq-row">
                <div class="autoeq-row-info">
                  <span class="autoeq-row-name">{prof.brand} {prof.model}</span>
                  <span class="autoeq-row-meta">{prof.type} · {prof.target} · {prof.bands.length} bands · {prof.preampDb.toFixed(1)} dB</span>
                </div>
                <button type="button" class="btn-secondary-small" on:click={() => applyBundledAutoEq(prof)}>
                  Apply
                </button>
              </div>
            {/each}
          {/if}
        </div>
      </div>
    {/if}

    {#if selectedBandIndex !== null && $equalizer.bands[selectedBandIndex]}
      {@const selBand = $equalizer.bands[selectedBandIndex]}
      {@const gainless = GAINLESS_FILTERS.has(selBand.filterType)}
      <div class="eq-band-detail" role="region" aria-label="Band detail">
        <div class="eq-band-detail-header">
          <div class="eq-detail-title-group">
            <span class="setting-title">{formatFreqLabel(selBand.frequency)} Hz</span>
            <span class="eq-detail-subtitle">
              {FILTER_TYPE_LABELS[selBand.filterType]} · Q {selBand.q.toFixed(2)}
              {#if !gainless} · {formatGain(selBand.gain)}{/if}
            </span>
          </div>
          <div class="eq-detail-header-actions">
            <button class="btn-text-small" on:click={removeSelectedBand} title={$_('settings.remove')}>{$_('settings.remove')}</button>
            <button
              class="toggle-btn toggle-btn-sm"
              class:active={selBand.enabled}
              on:click={() => equalizer.setBandEnabled(selectedBandIndex!, !selBand.enabled)}
              role="switch"
              aria-checked={selBand.enabled}
              title={selBand.enabled ? $_('settings.eqBypassBand') : $_('settings.eqEnableBand')}
            >
              <div class="toggle-handle"></div>
            </button>
            <button class="btn-text-small" on:click={() => selectedBandIndex = null} aria-label={$_('settings.close')}><Icon name="x" size={14} /></button>
          </div>
        </div>

        <div class="eq-band-detail-row">
          <label class="eq-detail-label" for="eq-freq-{selectedBandIndex}">
            {$_('settings.eqFrequency')}
            <span class="eq-q-value">{formatFreqLabel(selBand.frequency)} Hz</span>
          </label>
          <input
            id="eq-freq-{selectedBandIndex}"
            type="range"
            class="eq-q-slider"
            min={Math.log10(MIN_FREQ)}
            max={Math.log10(MAX_FREQ)}
            step="0.001"
            value={Math.log10(selBand.frequency)}
            on:input={(e) => equalizer.setBandFrequency(selectedBandIndex!, Math.pow(10, parseFloat(e.currentTarget.value)))}
            aria-label={$_('settings.eqFrequency')}
          />
        </div>

        {#if !gainless}
          <div class="eq-band-detail-row">
            <label class="eq-detail-label" for="eq-gain-{selectedBandIndex}">
              {$_('settings.eqGain')}
              <span class="eq-q-value">{formatGain(selBand.gain)}</span>
            </label>
            <input
              id="eq-gain-{selectedBandIndex}"
              type="range"
              class="eq-q-slider"
              min={MIN_GAIN}
              max={MAX_GAIN}
              step="0.1"
              value={selBand.gain}
              on:input={(e) => equalizer.setBandGain(selectedBandIndex!, parseFloat(e.currentTarget.value))}
              aria-label={$_('settings.eqGain')}
            />
          </div>
        {/if}

        <div class="eq-band-detail-row">
          <span class="eq-detail-label">{$_('settings.eqFilterType')}</span>
          <div class="eq-filter-type-grid" role="group" aria-label={$_('settings.eqFilterType')}>
            {#each FILTER_TYPE_GROUPS as group}
              <div class="eq-filter-group">
                <span class="eq-filter-group-label">{group.label}</span>
                <div class="segmented-pill eq-filter-pill">
                  {#each group.types as ft}
                    <button
                      class="segment-btn eq-segment-sm"
                      class:active={selBand.filterType === ft}
                      on:click={() => equalizer.setBandFilterType(selectedBandIndex!, ft)}
                      aria-pressed={selBand.filterType === ft}
                    >
                      {FILTER_TYPE_LABELS[ft]}
                    </button>
                  {/each}
                </div>
              </div>
            {/each}
          </div>
        </div>

        <div class="eq-band-detail-row">
          <label class="eq-detail-label" for="eq-q-{selectedBandIndex}">
            {$_('settings.eqQFactor')}
            <span class="eq-q-value">{selBand.q.toFixed(2)}</span>
          </label>
          <input
            id="eq-q-{selectedBandIndex}"
            type="range"
            class="eq-q-slider"
            min="0.1"
            max="10"
            step="0.01"
            value={selBand.q}
            on:input={(e) => equalizer.setBandQ(selectedBandIndex!, parseFloat(e.currentTarget.value))}
            aria-label={$_('settings.eqQFactor')}
          />
        </div>
      </div>
    {/if}

    <div class="eq-band-detail-row eq-preamp-row">
      <label class="eq-detail-label" for="eq-preamp">
        {$_('settings.eqPreamp')}
        <span class="eq-q-value">{$equalizer.preampDb > 0 ? '+' : ''}{$equalizer.preampDb.toFixed(1)} dB</span>
      </label>
      <input
        id="eq-preamp"
        type="range"
        class="eq-q-slider"
        min={MIN_PREAMP_DB}
        max={MAX_PREAMP_DB}
        step="0.5"
        value={$equalizer.preampDb}
        on:input={(e) => equalizer.setPreampDb(parseFloat(e.currentTarget.value))}
        aria-label={$_('settings.eqPreamp')}
      />
      <p class="eq-preamp-hint">{$_('settings.eqPreampHint')}</p>
    </div>

    <div class="eq-presets">
      <div class="eq-presets-header">
        <span class="eq-presets-label">{$_('settings.presets')}</span>
        <button class="btn-text-small" on:click={openSavePreset}>{$_('settings.eqSavePreset')}</button>
      </div>
      <div class="eq-preset-pills">
        {#each allPresets as preset, i (`${preset.builtIn ? 'b' : 'c'}:${preset.name}:${i}`)}
          <div class="preset-pill-wrap">
            <button
              class="preset-pill"
              class:active={$equalizer.currentPreset === preset.name}
              on:click={() => { equalizer.applyPreset(preset.name); selectedBandIndex = null; }}
              title={preset.name}
            >
              {preset.name}
            </button>
            {#if !preset.builtIn}
              <button
                class="preset-delete-btn"
                on:click={() => equalizer.deleteCustomPreset(preset.name)}
                title={$_('settings.eqDeletePreset')}
                aria-label="{$_('settings.eqDeletePreset')} {preset.name}"
              ><Icon name="x" size={12} /></button>
            {/if}
          </div>
        {/each}
      </div>
    </div>
  </div>
</div>

{#if savePresetOpen}
  <div
    class="eq-modal-backdrop"
    use:portal
    role="button"
    tabindex="0"
    aria-label={$_('settings.close')}
    on:click={() => savePresetOpen = false}
    on:keydown={(e) => e.key === 'Escape' && (savePresetOpen = false)}
  >
    <div
      class="eq-modal"
      role="dialog"
      tabindex="-1"
      aria-modal="true"
      aria-label={$_('settings.eqSavePresetTitle')}
      on:click|stopPropagation
      on:keydown|stopPropagation={(e) => e.key === 'Escape' && (savePresetOpen = false)}
    >
      <span class="setting-title">{$_('settings.eqSavePresetTitle')}</span>
      <input
        type="text"
        class="eq-preset-name-input"
        placeholder={$_('settings.eqPresetNamePlaceholder')}
        bind:value={savePresetName}
        on:keydown={(e) => e.key === 'Enter' && confirmSavePreset()}
      />
      <div class="eq-modal-actions">
        <button class="btn-text-small" on:click={() => savePresetOpen = false}>{$_('settings.cancel')}</button>
        <button class="btn-secondary-small" on:click={confirmSavePreset} disabled={!savePresetName.trim()}>{$_('settings.save')}</button>
      </div>
    </div>
  </div>
{/if}
<style>
  .autoeq-db-panel {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    border-radius: 10px;
    background: var(--bg-surface, rgba(255, 255, 255, 0.04));
    border: 1px solid var(--border-color, rgba(255, 255, 255, 0.1));
    margin-bottom: 10px;
  }
  .autoeq-db-top {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .autoeq-search {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border-radius: 8px;
    background: var(--bg-elevated, rgba(255, 255, 255, 0.05));
    border: 1px solid var(--border-color, rgba(255, 255, 255, 0.1));
    color: var(--text-secondary);
  }
  .autoeq-search input {
    flex: 1;
    background: transparent;
    border: none;
    outline: none;
    color: var(--text-primary);
    font-size: 0.84rem;
  }
  .autoeq-type-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .autoeq-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 220px;
    overflow-y: auto;
  }
  .autoeq-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 10px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.03);
    border: 1px solid rgba(255, 255, 255, 0.06);
  }
  .autoeq-row-info {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .autoeq-row-name {
    font-size: 0.85rem;
    font-weight: 600;
    color: var(--text-primary);
  }
  .autoeq-row-meta {
    font-size: 0.74rem;
    color: var(--text-secondary);
  }
</style>
