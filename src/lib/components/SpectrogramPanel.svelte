<script lang="ts">
  import { tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { _ } from "svelte-i18n";
  import Icon from "$lib/components/Icon.svelte";

  export let trackPath: string | null = null;
  export let isStream: boolean = false;
  /** True when the Tauri backend is available (the command decodes the file itself, independent of the playback backend). */
  export let available: boolean = false;

  interface SpectrogramData {
    width: number;
    height: number;
    sample_rate: number;
    nyquist_hz: number;
    duration_secs: number;
    min_db: number;
    max_db: number;
    estimated_cutoff_hz: number | null;
    bins: number[];
  }

  let data: SpectrogramData | null = null;
  let loading = false;
  let error: string | null = null;
  let loadedForPath: string | null = null;
  let canvasEl: HTMLCanvasElement | null = null;

  let hoverInfo: { xPct: number; yPct: number; label: string } | null = null;

  // Reset only when the track actually changes. Keying on loading/loadedForPath
  // would wipe a fresh error the moment `loading` flips back to false.
  let lastTrackPath = trackPath;
  $: if (trackPath !== lastTrackPath) {
    lastTrackPath = trackPath;
    data = null;
    error = null;
    hoverInfo = null;
    loadedForPath = null;
  }

  $: canAnalyze = Boolean(available && !isStream && trackPath);

  $: cutoffRatio =
    data && data.estimated_cutoff_hz && data.nyquist_hz > 0
      ? data.estimated_cutoff_hz / data.nyquist_hz
      : null;

  // Many genuine CD-era masters low-pass near 20 kHz, so only flag a shelf below
  // ~19 kHz on 44.1/48 kHz files. For hi-res files, content that stops at or below
  // the CD band (~23 kHz) suggests an upsampled source.
  $: cutoffFlagHz = data ? (data.nyquist_hz <= 24000 ? 19000 : 23000) : 0;
  $: hasNotableCutoff =
    data !== null && data.estimated_cutoff_hz !== null && data.estimated_cutoff_hz < cutoffFlagHz;

  function formatKhz(hz: number): string {
    const khz = hz / 1000;
    return khz >= 10 ? `${khz.toFixed(1)} kHz` : `${khz.toFixed(2)} kHz`;
  }

  function formatTime(sec: number): string {
    if (!Number.isFinite(sec) || sec <= 0) return "0:00";
    const m = Math.floor(sec / 60);
    const s = Math.floor(sec % 60);
    return `${m}:${s.toString().padStart(2, "0")}`;
  }

  // Smooth Spek-inspired perceptual heatmap LUT (256 RGBA entries)
  const LUT: Uint8ClampedArray = (() => {
    const stops: Array<[number, number, number, number]> = [
      [0.0, 10, 10, 14],
      [0.2, 22, 24, 62],
      [0.42, 18, 92, 132],
      [0.64, 34, 174, 142],
      [0.82, 232, 186, 62],
      [0.94, 244, 118, 62],
      [1.0, 255, 248, 240],
    ];
    const table = new Uint8ClampedArray(256 * 4);
    for (let i = 0; i < 256; i++) {
      const t = i / 255;
      let a = stops[0];
      let b = stops[stops.length - 1];
      for (let s = 0; s < stops.length - 1; s++) {
        if (t >= stops[s][0] && t <= stops[s + 1][0]) {
          a = stops[s];
          b = stops[s + 1];
          break;
        }
      }
      const span = Math.max(1e-6, b[0] - a[0]);
      const f = (t - a[0]) / span;
      const base = i * 4;
      table[base] = Math.round(a[1] + (b[1] - a[1]) * f);
      table[base + 1] = Math.round(a[2] + (b[2] - a[2]) * f);
      table[base + 2] = Math.round(a[3] + (b[3] - a[3]) * f);
      table[base + 3] = 255;
    }
    return table;
  })();

  function drawSpectrogram(spec: SpectrogramData) {
    if (!canvasEl) return;
    canvasEl.width = spec.width;
    canvasEl.height = spec.height;
    const ctx = canvasEl.getContext("2d");
    if (!ctx) return;

    const image = ctx.createImageData(spec.width, spec.height);
    const pixels = image.data;

    for (let row = 0; row < spec.height; row++) {
      // Flip vertically so 0 Hz is at the bottom and Nyquist is at the top.
      const canvasY = spec.height - 1 - row;
      const srcRowOffset = row * spec.width;
      const dstRowOffset = canvasY * spec.width;
      for (let col = 0; col < spec.width; col++) {
        const val = spec.bins[srcRowOffset + col] ?? 0;
        const lutIdx = val * 4;
        const pxIdx = (dstRowOffset + col) * 4;
        pixels[pxIdx] = LUT[lutIdx];
        pixels[pxIdx + 1] = LUT[lutIdx + 1];
        pixels[pxIdx + 2] = LUT[lutIdx + 2];
        pixels[pxIdx + 3] = 255;
      }
    }

    ctx.putImageData(image, 0, 0);
  }

  async function runAnalysis() {
    if (!canAnalyze || !trackPath || loading) return;
    const targetPath = trackPath;
    loading = true;
    error = null;
    hoverInfo = null;

    try {
      const result = await invoke<SpectrogramData>("generate_track_spectrogram", {
        path: targetPath,
        width: 256,
        height: 128,
      });
      // Ignore stale result if the user switched tracks while analyzing.
      if (trackPath !== targetPath) return;
      data = result;
      loadedForPath = targetPath;
      await tick();
      drawSpectrogram(result);
    } catch (err) {
      if (trackPath !== targetPath) return;
      error = err instanceof Error ? err.message : String(err);
    } finally {
      loading = false;
    }
  }

  function handlePointerMove(e: PointerEvent) {
    if (!data || !canvasEl) return;
    const rect = canvasEl.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;

    const xFrac = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    const yFrac = Math.max(0, Math.min(1, (e.clientY - rect.top) / rect.height));
    const col = Math.min(data.width - 1, Math.floor(xFrac * data.width));
    const row = Math.min(data.height - 1, Math.floor((1 - yFrac) * data.height));

    const val = data.bins[row * data.width + col] ?? 0;
    const db = data.min_db + (val / 255) * (data.max_db - data.min_db);
    const freqHz = (row / Math.max(1, data.height - 1)) * data.nyquist_hz;
    const timeSec = xFrac * data.duration_secs;

    hoverInfo = {
      xPct: xFrac * 100,
      yPct: yFrac * 100,
      label: `${formatTime(timeSec)} · ${formatKhz(freqHz)} · ${db.toFixed(0)} dB`,
    };
  }

  function buildFreqTicks(nyquistHz: number): Array<{ label: string; topPct: number }> {
    const candidates = [0, 8000, 16000, 20000, 24000, 32000, 48000];
    const ticks: Array<{ label: string; topPct: number }> = [];
    for (const hz of candidates) {
      if (hz > nyquistHz) continue;
      // Avoid crowding near the Nyquist top label.
      if (hz > 0 && nyquistHz - hz < nyquistHz * 0.08) continue;
      ticks.push({
        label: hz === 0 ? "0" : `${hz / 1000}k`,
        topPct: (1 - hz / nyquistHz) * 100,
      });
    }
    ticks.push({
      label: `${Math.round(nyquistHz / 100) / 10}k`,
      topPct: 0,
    });
    return ticks;
  }
</script>

<section class="spec-panel" aria-label={$_("stats.spectrogramTitle", { default: "Spectrogram" })}>
  <div class="spec-header">
    <span class="spec-heading">{$_("stats.spectrogramTitle", { default: "Spectrogram" })}</span>
    {#if canAnalyze}
      <button
        type="button"
        class="btn-spec-run"
        disabled={loading}
        on:click|stopPropagation={runAnalysis}
      >
        {#if loading}
          <Icon name="refresh-cw" size={12} className="spin" />
          <span>{$_("stats.spectrogramAnalyzing", { default: "Analyzing…" })}</span>
        {:else if data}
          <Icon name="refresh-cw" size={12} />
          <span>{$_("stats.spectrogramRerun", { default: "Re-run" })}</span>
        {:else}
          <Icon name="activity" size={12} />
          <span>{$_("stats.spectrogramInspect", { default: "Inspect Spectrum" })}</span>
        {/if}
      </button>
    {/if}
  </div>

  {#if !canAnalyze}
    <p class="spec-hint">
      {isStream
        ? $_("stats.spectrogramStreamNote", { default: "Available for local audio files only." })
        : $_("stats.spectrogramNativeNote", { default: "Available in the desktop app only." })}
    </p>
  {:else if error}
    <p class="spec-error">{error}</p>
  {:else if data}
    <div class="spec-chart">
      <div class="spec-y-axis" aria-hidden="true">
        {#each buildFreqTicks(data.nyquist_hz) as tickItem}
          <span class="y-tick" style="top: {tickItem.topPct}%;">{tickItem.label}</span>
        {/each}
      </div>

      <div
        class="spec-canvas-wrap"
        on:pointermove={handlePointerMove}
        on:pointerleave={() => (hoverInfo = null)}
        role="img"
        aria-label="Audio frequency spectrogram from 0 Hz to {formatKhz(data.nyquist_hz)}"
      >
        <canvas bind:this={canvasEl} class="spec-canvas"></canvas>

        {#if hasNotableCutoff && cutoffRatio !== null}
          <div
            class="cutoff-line"
            style="top: {(1 - cutoffRatio) * 100}%;"
            aria-hidden="true"
          ></div>
        {/if}

        {#if hoverInfo}
          <div
            class="spec-tooltip"
            style="left: clamp(56px, {hoverInfo.xPct}%, calc(100% - 56px));"
          >
            {hoverInfo.label}
          </div>
        {/if}
      </div>

      <div class="spec-x-axis" aria-hidden="true">
        <span>0:00</span>
        <span>{formatTime(data.duration_secs / 2)}</span>
        <span>{formatTime(data.duration_secs)}</span>
      </div>
    </div>

    <p class="spec-summary" class:warn={hasNotableCutoff}>
      {#if data.estimated_cutoff_hz && hasNotableCutoff}
        {$_("stats.spectrogramCutoff", {
          values: { freq: formatKhz(data.estimated_cutoff_hz) },
          default: `Possible cutoff near ${formatKhz(data.estimated_cutoff_hz)}. Some genuine masters naturally roll off early.`,
        })}
      {:else if data.estimated_cutoff_hz}
        {$_("stats.spectrogramFull", {
          values: { freq: formatKhz(data.estimated_cutoff_hz) },
          default: `Energy extends to ~${formatKhz(data.estimated_cutoff_hz)}.`,
        })}
      {:else}
        {$_("stats.spectrogramQuiet", { default: "Track is too quiet to estimate a frequency cutoff." })}
      {/if}
    </p>
  {:else if !loading}
    <p class="spec-hint">
      {$_("stats.spectrogramHint", {
        default: "Check the frequency spectrum up to Nyquist to spot lossy cutoffs in FLAC/WAV files.",
      })}
    </p>
  {/if}
</section>

<style>
  .spec-panel {
    background: var(--bg-surface);
    border-radius: var(--radius-md, 10px);
    padding: 11px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .spec-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .spec-heading {
    font-size: 0.68rem;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--text-subdued);
  }

  .btn-spec-run {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    background: var(--bg-highlight);
    border: none;
    border-radius: var(--radius-full, 999px);
    color: var(--text-primary);
    font-size: 0.7rem;
    font-weight: 600;
    padding: 5px 10px;
    cursor: pointer;
    transition: background-color 0.15s ease;
  }

  .btn-spec-run:hover:not(:disabled) {
    background: var(--surface-subtle-hover, var(--bg-elevated));
  }

  .btn-spec-run:disabled {
    opacity: 0.6;
    cursor: wait;
  }

  .spec-hint {
    margin: 0;
    font-size: 0.73rem;
    line-height: 1.4;
    color: var(--text-subdued);
  }

  .spec-error {
    margin: 0;
    font-size: 0.73rem;
    line-height: 1.4;
    color: var(--error-color, #ef4444);
  }

  .spec-chart {
    display: grid;
    grid-template-columns: 30px minmax(0, 1fr);
    grid-template-rows: 136px auto;
    column-gap: 6px;
    row-gap: 4px;
  }

  .spec-y-axis {
    position: relative;
    grid-column: 1;
    grid-row: 1;
  }

  .y-tick {
    position: absolute;
    right: 0;
    transform: translateY(-50%);
    font-size: 0.62rem;
    color: var(--text-subdued);
    font-variant-numeric: tabular-nums;
    line-height: 1;
    white-space: nowrap;
  }

  .spec-canvas-wrap {
    position: relative;
    grid-column: 2;
    grid-row: 1;
    border-radius: 6px;
    overflow: hidden;
    background: #0a0a0e;
    cursor: crosshair;
  }

  .spec-canvas {
    width: 100%;
    height: 100%;
    display: block;
    image-rendering: pixelated;
  }

  .cutoff-line {
    position: absolute;
    left: 0;
    right: 0;
    border-top: 1px dashed rgba(255, 255, 255, 0.65);
    pointer-events: none;
  }

  .spec-tooltip {
    position: absolute;
    top: 6px;
    transform: translateX(-50%);
    padding: 3px 7px;
    border-radius: 5px;
    background: rgba(10, 10, 14, 0.86);
    color: #ffffff;
    font-size: 0.65rem;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    pointer-events: none;
  }

  .spec-x-axis {
    grid-column: 2;
    grid-row: 2;
    display: flex;
    justify-content: space-between;
    font-size: 0.62rem;
    color: var(--text-subdued);
    font-variant-numeric: tabular-nums;
  }

  .spec-summary {
    margin: 0;
    font-size: 0.72rem;
    line-height: 1.4;
    color: var(--text-secondary);
    font-variant-numeric: tabular-nums;
  }

  .spec-summary.warn {
    color: var(--accent-warning, #f59e0b);
  }

  :global(:root[data-theme="light"]) .spec-summary.warn {
    color: #b45309;
  }

  :global(html.layout-mobile) .btn-spec-run {
    min-height: 44px;
    padding: 6px 12px;
  }

  @media (min-width: 768px) and (min-height: 541px) {
    .spec-chart {
      grid-template-rows: 156px auto;
    }
  }

  @media (orientation: landscape) and (max-height: 540px) {
    .spec-chart {
      grid-template-rows: 112px auto;
    }
  }
</style>
