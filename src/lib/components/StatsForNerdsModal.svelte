<script lang="ts">
    import { addToast } from "$lib/stores/toast";
    import { modalLifecycle } from "$lib/actions/modalLifecycle";
  import { onDestroy } from "svelte";
  import { slide } from "svelte/transition";
  import { _ } from "svelte-i18n";
  import { isMobile } from "$lib/stores/mobile";
  import {
    modalBackdropTransition,
    responsiveModalInTransition,
    responsiveModalOutTransition,
  } from "$lib/motion";
  import { isTauri } from "$lib/api/tauri";
  import {
    audioChain,
    audioTelemetry,
    startTelemetryPolling,
    stopTelemetryPolling,
  } from "$lib/stores/audioChain";
  import {
    buildAdvisorTips,
    buildDiagnosticsText,
    buildVerdictPresentation,
    formatBytes,
    formatHzShort,
  } from "$lib/services/stats-advisor";
  import { navigateToAudioSetting } from "$lib/stores/settingsNavigation";
  import { normalizeStreamBitrateKbps, normalizeStreamFormat } from "$lib/services/stream-format";
  import { appSettings } from "$lib/stores/settings";
  import { currentTrack, activeBackend, currentTime, duration } from "$lib/stores/player";
  import { equalizer } from "$lib/stores/equalizer";
  import { isStatsForNerdsOpen } from "$lib/stores/ui";
  import Icon from "$lib/components/Icon.svelte";
  import { sheetDragDismiss } from "$lib/actions/sheetDrag";
  import { portal } from "$lib/actions/portal";
  import AudionChain from "$lib/components/AudionChain.svelte";
  import SpectrogramPanel from "$lib/components/SpectrogramPanel.svelte";
  import { providerTelemetryStore, globalProviders, type ProviderTelemetryEntry } from "$lib/plugins/providers";

  export let open: boolean = false;
  export let onClose: () => void = () => {
    open = false;
    isStatsForNerdsOpen.set(false);
  };

  const TECH_EXPANDED_KEY = "audion_stats_tech_expanded";

  let activeTab: "audio" | "providers" = "audio";
  let pingingKey: string | null = null;
  let isPingingAll = false;
  let copied = false;
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  let techExpanded = false;
  let expandAllStages = false;
  if (typeof localStorage !== "undefined") {
    try {
      techExpanded = localStorage.getItem(TECH_EXPANDED_KEY) === "true";
    } catch {}
  }

  function toggleTechExpanded() {
    techExpanded = !techExpanded;
    try {
      localStorage.setItem(TECH_EXPANDED_KEY, String(techExpanded));
    } catch {}
  }

  function handleClose() {
    open = false;
    isStatsForNerdsOpen.set(false);
    onClose();
  }

  function handleBackdropClick(e: MouseEvent) {
    if (e.target === e.currentTarget) {
      handleClose();
    }
  }

  async function handlePing(item: ProviderTelemetryEntry) {
    const key = `${item.type}-${item.id}`;
    if (pingingKey) return;
    pingingKey = key;
    try {
      await globalProviders.pingProvider(item.type, item.id);
    } catch (err) {
      console.warn(`[StatsForNerds] Failed to ping provider '${item.id}':`, err);
    } finally {
      pingingKey = null;
    }
  }

  async function handlePingAll() {
    if (isPingingAll) return;
    isPingingAll = true;
    try {
      const items = $providerTelemetryStore;
      await Promise.allSettled(
        items.map((item) => globalProviders.pingProvider(item.type, item.id)),
      );
    } finally {
      isPingingAll = false;
    }
  }

  $: if (open && activeTab === "audio") {
    startTelemetryPolling(1000);
  } else {
    stopTelemetryPolling();
  }

  onDestroy(() => {
    stopTelemetryPolling();
    if (copyTimer) clearTimeout(copyTimer);
  });

  function formatTime(sec: number): string {
    if (!sec || isNaN(sec) || sec <= 0) return "0:00";
    const m = Math.floor(sec / 60);
    const s = Math.floor(sec % 60);
    return `${m}:${s.toString().padStart(2, "0")}`;
  }

  function handleKeydown(e: KeyboardEvent) {
    if (!open) return;
    if (e.key === "Escape") {
      e.preventDefault();
      handleClose();
    }
  }

  const BACKEND_LABELS: Record<string, string> = {
    native: "Native Rust (Rodio / Symphonia)",
    html5: "WebView HTML5 / WebAudio",
    remote: "Remote Device",
    none: "Idle",
  };
  $: backendLabel = BACKEND_LABELS[$activeBackend] ?? $activeBackend;

  $: t = $audioTelemetry;
  $: track = $currentTrack;
  $: isNative = $activeBackend === "native" && isTauri();

  $: resolvedCodec = (() => {
    if (isNative && t?.codec && t.codec !== "None") {
      return t.codec.toUpperCase();
    }
    if (track?.format) {
      return (normalizeStreamFormat(track.format) || track.format).toUpperCase();
    }
    return track ? "UNKNOWN" : "—";
  })();

  $: isLosslessCodec = (() => {
    const c = resolvedCodec.toLowerCase();
    return (
      c.includes("flac") ||
      c.includes("alac") ||
      c.includes("wav") ||
      c.includes("pcm") ||
      c.includes("aiff") ||
      c.includes("wv") ||
      c.includes("ape") ||
      c.includes("dsd")
    );
  })();

  $: resolvedContainer = (() => {
    const c = t?.container_format;
    if (!c) return null;
    if (c.toUpperCase() === resolvedCodec) return null;
    return c;
  })();

  $: resolvedSampleRateHz = isNative && t?.sample_rate ? t.sample_rate : null;
  $: resolvedBitDepth = isNative && t?.bit_depth && t.bit_depth > 0 ? t.bit_depth : null;

  $: resolvedBitrateKbps = (() => {
    if (isNative && t?.bitrate_kbps && t.bitrate_kbps > 0) {
      return t.bitrate_kbps;
    }
    if (track?.bitrate) {
      return normalizeStreamBitrateKbps(track.bitrate, track.format) ?? null;
    }
    return null;
  })();

  $: isStreamSource = (() => {
    if (isNative && t?.source_kind) return t.source_kind === "stream";
    if (!track?.path) return false;
    return (
      track.path.startsWith("http://") ||
      track.path.startsWith("https://") ||
      track.path.includes("://")
    );
  })();

  $: formattedSize = isNative ? formatBytes(t?.file_size_bytes) : null;
  $: bufferPct =
    isNative && isStreamSource && t?.buffer_ratio !== undefined && t?.buffer_ratio !== null
      ? Math.max(0, Math.min(100, Math.round(t.buffer_ratio * 100)))
      : null;

  $: outputDeviceLabel = (() => {
    if (!isNative) return "System / WebAudio";
    if (t?.output_device) return t.output_device;
    return "System Default";
  })();

  $: outputModeLabel = (() => {
    if (!isNative) return "Shared";
    if (t?.exclusive_active) return "Exclusive";
    if (t?.rate_match_active) return "Rate-Matched";
    if (t?.exclusive_suspended) return "Suspended (Shared)";
    return "Shared";
  })();

  $: dacBadge = isNative ? t?.dac_badge ?? (t?.is_external_dac ? "DAC" : null) : null;

  $: totalDurationSec = (() => {
    if ($duration && $duration > 0) return $duration;
    if (track?.duration) {
      return track.duration > 1000 ? Math.round(track.duration / 1000) : track.duration;
    }
    return 0;
  })();

  $: advisorCtx = {
    chain: $audioChain,
    telemetry: t,
    track,
    isMobile: $isMobile,
    isTauri: isTauri(),
    backend: $activeBackend,
  };

  $: verdict = buildVerdictPresentation(advisorCtx);
  $: advisorTips = buildAdvisorTips(advisorCtx);

  async function handleCopyDiagnostics() {
    if (!track) return;
    const text = buildDiagnosticsText({
      verdict,
      trackTitle: track.title || "Unknown Title",
      trackArtist: track.artist || "Unknown Artist",
      codec: resolvedCodec,
      container: resolvedContainer,
      sampleRateHz: resolvedSampleRateHz,
      bitDepth: resolvedBitDepth,
      bitrateKbps: resolvedBitrateKbps,
      channels: t?.channel_layout ?? null,
      sourceLabel: isStreamSource
        ? `Stream${t?.stream_host ? ` (${t.stream_host})` : ""}${bufferPct !== null ? ` · ${bufferPct}% buffered` : ""}`
        : `Local File${formattedSize ? ` (${formattedSize})` : ""}`,
      outputDevice: outputDeviceLabel,
      dacBadge,
      outputMode: outputModeLabel,
      backendLabel,
      tips: advisorTips,
    });
    try {
      await navigator.clipboard.writeText(text);
      copied = true;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => {
        copied = false;
      }, 1800);
    } catch {
      addToast("Could not copy stats to clipboard", "error");
    }
  }
</script>

<svelte:window on:keydown={handleKeydown} />

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="stats-hud-backdrop"
    class:mobile-menu-backdrop={$isMobile}
    use:portal
    on:click={handleBackdropClick}
    transition:modalBackdropTransition
  >
    <div
      class="stats-hud-card"
      class:mobile-menu-sheet={$isMobile}
      use:sheetDragDismiss={{ enabled: $isMobile, onClose: handleClose }}
      on:click|stopPropagation
      in:responsiveModalInTransition
      out:responsiveModalOutTransition
      role="dialog" use:modalLifecycle={{ trapFocus: false, restoreFocus: true }}
      aria-modal="true"
      aria-label={$_("stats.title", { default: "Stats for Nerds" })}
    >
      {#if $isMobile}
        <div class="sheet-handle-zone" aria-hidden="true">
          <div class="sheet-handle"></div>
        </div>
      {/if}

      <!-- Header -->
      <div class="hud-header">
        <div class="hud-title-group">
          <span class="hud-title">{$_("stats.title", { default: "Stats for Nerds" })}</span>
          {#if track}
            <span
              class="hud-track-subtitle truncate"
              title={[track.artist, track.title].filter(Boolean).join(" — ") || track.path}
            >
              {[track.artist, track.title].filter(Boolean).join(" — ") || track.path}
            </span>
          {/if}
        </div>
        <div class="hud-header-actions">
          {#if track}
            <button
              type="button"
              class="btn-hud-copy"
              class:is-copied={copied}
              on:click|stopPropagation={handleCopyDiagnostics}
              title={$_("stats.copyDiagnostics", { default: "Copy diagnostics" })}
              aria-label={$_("stats.copyDiagnostics", { default: "Copy diagnostics" })}
            >
              <Icon name={copied ? "check" : "copy"} size={14} />
              <span>{copied ? $_("stats.copied", { default: "Copied" }) : ""}</span>
            </button>
          {/if}
          <button
            type="button"
            class="btn-hud-close"
            on:click|stopPropagation={handleClose}
            aria-label="Close Stats HUD"
            title="Close (Esc)"
          >
            <Icon name="x" size={16} />
          </button>
        </div>
      </div>

      <!-- Tab Switcher -->
      <div class="hud-tabs-wrap">
        <div class="hud-tabs" role="tablist">
          <button
            type="button"
            role="tab"
            id="tab-audio"
            aria-selected={activeTab === "audio"}
            aria-controls="panel-audio"
            class="hud-tab"
            class:active={activeTab === "audio"}
            on:click|stopPropagation={() => (activeTab = "audio")}
          >
            <Icon name="activity" size={13} />
            <span>{$_("stats.tabAudio", { default: "Audio & Signal" })}</span>
          </button>
          <button
            type="button"
            role="tab"
            id="tab-providers"
            aria-selected={activeTab === "providers"}
            aria-controls="panel-providers"
            class="hud-tab"
            class:active={activeTab === "providers"}
            on:click|stopPropagation={() => (activeTab = "providers")}
          >
            <Icon name="radio" size={12} />
            <span>{$_("stats.tabProviders", { default: "Providers" })} ({$providerTelemetryStore.length})</span>
          </button>
        </div>
      </div>

      <!-- Tab Panel 1: Audio & Signal -->
      {#if activeTab === "audio"}
        <div id="panel-audio" role="tabpanel" aria-labelledby="tab-audio" class="hud-body">
          {#if !track}
            <div class="hud-empty">
              <Icon name="music" size={24} />
              <span class="empty-title">{$_("stats.emptyTitle", { default: "No track playing" })}</span>
              <small>{$_("stats.emptyDesc", { default: "Play any local track or stream to inspect live quality, buffering, and hardware signal path." })}</small>
              <button
                type="button"
                class="btn-empty-settings"
                on:click|stopPropagation={() =>
                  navigateToAudioSetting({ tab: "sound", targetElementId: "setting-output-device" })}
              >
                <span>{$_("stats.openAudioSettings", { default: "Open Audio Settings" })}</span>
                <Icon name="arrow-right" size={13} />
              </button>
            </div>
          {:else}
            <!-- 1. Plain-English Verdict Hero -->
            <section class="verdict-hero tone-{verdict.tone}" aria-label="Audio Quality Verdict">
              <div class="verdict-badge-row">
                <span class="verdict-tag tone-{verdict.tone}">
                  <span aria-hidden="true">{verdict.glyph}</span>
                  <span>{$_(verdict.labelKey, { default: verdict.defaultLabel })}</span>
                </span>
                {#if dacBadge}
                  <span class="hardware-badge">{dacBadge}</span>
                {/if}
              </div>
              <p class="verdict-summary">
                {$_(verdict.summaryKey, { values: verdict.summaryValues, default: verdict.defaultSummary })}
              </p>
            </section>

            <!-- 2. At-a-Glance Track & Stream Strip -->
            <section class="spec-grid" aria-label="Track and Stream Specifications">
              <div class="spec-cell">
                <span class="spec-label">{$_("stats.specFormatCodec", { default: "Format & Codec" })}</span>
                <div class="spec-value">
                  <span class="num-strong">{resolvedCodec}</span>
                  <span class="unit-muted">
                    {isLosslessCodec ? "Lossless" : "Lossy"}{resolvedContainer ? ` · ${resolvedContainer}` : ""}
                  </span>
                </div>
              </div>

              <div class="spec-cell">
                <span class="spec-label">{$_("stats.specResolution", { default: "Resolution & Bitrate" })}</span>
                <div class="spec-value tabular">
                  {#if resolvedSampleRateHz}
                    <span class="num-strong">{formatHzShort(resolvedSampleRateHz)}</span>
                    {#if resolvedBitDepth}
                      <span class="unit-muted">· {resolvedBitDepth}-bit</span>
                    {/if}
                    {#if resolvedBitrateKbps}
                      <span class="unit-muted">· {resolvedBitrateKbps.toLocaleString()} kbps</span>
                    {/if}
                  {:else if resolvedBitrateKbps}
                    <span class="num-strong">{resolvedBitrateKbps.toLocaleString()}</span>
                    <span class="unit-muted">kbps</span>
                  {:else}
                    <span class="unit-muted">—</span>
                  {/if}
                </div>
              </div>

              <div class="spec-cell">
                <span class="spec-label">{$_("stats.specSource", { default: "Source & Stream" })}</span>
                <div class="spec-value tabular">
                  {#if isStreamSource}
                    <span class="num-strong">{$_("stats.remoteStream", { default: "Remote Stream" })}</span>
                    {#if bufferPct !== null}
                      <span class="unit-muted">· {$_("stats.buffered", { values: { pct: bufferPct }, default: `${bufferPct}% Buffered` })}</span>
                    {/if}
                    {#if t?.stream_host}
                      <span class="unit-muted spec-subline truncate">{t.stream_host}</span>
                    {/if}
                    {#if bufferPct !== null}
                      <div
                        class="buffer-meter"
                        role="progressbar"
                        aria-label={$_("stats.streamBuffer", { default: "Stream buffer" })}
                        aria-valuemin={0}
                        aria-valuemax={100}
                        aria-valuenow={bufferPct}
                      >
                        <div
                          class="buffer-meter-fill"
                          class:complete={bufferPct >= 100}
                          style="width: {bufferPct}%"
                        ></div>
                      </div>
                    {/if}
                  {:else}
                    <span class="num-strong">{$_("stats.localFile", { default: "Local File" })}</span>
                    {#if formattedSize}
                      <span class="unit-muted">· {formattedSize}</span>
                    {/if}
                  {/if}
                </div>
              </div>

              <div class="spec-cell">
                <span class="spec-label">{$_("stats.specOutput", { default: "Output Hardware" })}</span>
                <div class="spec-value">
                  <span class="num-strong truncate" title={outputDeviceLabel}>{outputDeviceLabel}</span>
                  <span class="unit-muted">· {outputModeLabel}</span>
                </div>
              </div>
            </section>

            <!-- 3. Visual Signal Chain (File -> Output) -->
            <section class="chain-section" aria-label={$_("stats.signalChainHeading", { default: "Signal Chain" })}>
              <div class="chain-section-header">
                <div class="section-micro-header">
                  {$_("stats.signalChainHeading", { default: "Signal Chain" })}
                </div>
                {#if $audioChain.active && $audioChain.stages.length > 0}
                  <button
                    type="button"
                    class="btn-chain-expand"
                    on:click|stopPropagation={() => (expandAllStages = !expandAllStages)}
                  >
                    {expandAllStages
                      ? $_("stats.collapseAll", { default: "Collapse" })
                      : $_("stats.expandAll", { default: "Expand all" })}
                  </button>
                {/if}
              </div>
              <AudionChain compact={true} expandAll={expandAllStages} />
            </section>

            <!-- 4. On-Demand Spectrogram (Spek-style lossless check) -->
            <SpectrogramPanel
              trackPath={track?.path ?? null}
              isStream={isStreamSource}
              available={isTauri()}
            />

            {#if !isNative}
              <div class="parity-note">
                {$_("stats.html5ParityNote", {
                  default: "Hardware-level telemetry (exclusive access, decoded bit depth, and resampler ratio) requires the Native Rust engine.",
                })}
              </div>
            {:else if $isMobile}
              <div class="parity-note">
                {$_("stats.mobileExclusiveNote", {
                  default: "Direct hardware Exclusive Mode is desktop-only; mobile playback uses the OS audio session.",
                })}
              </div>
            {/if}

            <!-- 5. Progressive Disclosure: Raw Engine & Stream Details -->
            <section class="tech-disclosure">
              <button
                type="button"
                class="tech-toggle"
                aria-expanded={techExpanded}
                on:click|stopPropagation={toggleTechExpanded}
              >
                <span class="tech-chevron" class:open={techExpanded} aria-hidden="true">
                  <Icon name="chevron-right" size={13} />
                </span>
                <span>{$_("stats.engineDetailsHeading", { default: "Engine & Stream Details" })}</span>
              </button>

              {#if techExpanded}
                <div class="tech-panel" transition:slide={{ duration: 170 }}>
                  <div class="engine-table" aria-label="Live Engine and Stream Diagnostics">
                    <div class="engine-row">
                      <span class="engine-key">{$_("stats.backendLabel", { default: "Audio Backend" })}</span>
                      <span class="engine-val">{backendLabel}</span>
                    </div>
                    {#if isNative && t}
                      <div class="engine-row">
                        <span class="engine-key">{$_("stats.hardwareFormatLabel", { default: "Output Format" })}</span>
                        <span class="engine-val tabular">
                          {formatHzShort(t.device_sample_rate)}
                          {(t.exclusive_active || t.rate_match_active) && t.exclusive_format
                            ? ` · ${t.exclusive_format}`
                            : t.shared_format
                              ? ` · ${t.shared_format}`
                              : ""}
                        </span>
                      </div>
                      <div class="engine-row">
                        <span class="engine-key">{$_("stats.resamplerLabel", { default: "Resampler" })}</span>
                        <span class="engine-val tabular">
                          {#if t.resampler_active}
                            Rubato ({formatHzShort(t.sample_rate)} → {formatHzShort(t.device_sample_rate)})
                          {:else}
                            Bypassed (1:1)
                          {/if}
                        </span>
                      </div>
                      <div class="engine-row">
                        <span class="engine-key">{$_("stats.channelsLabel", { default: "Channel Layout" })}</span>
                        <span class="engine-val tabular">{t.channel_layout ?? `${t.channels} ch`}</span>
                      </div>
                      <div class="engine-row">
                        <span class="engine-key">{$_("stats.replayGainLabel", { default: "ReplayGain" })}</span>
                        <span class="engine-val tabular">
                          {#if t.replay_gain_enabled && t.replay_gain_db !== null}
                            {t.replay_gain_db > 0 ? "+" : ""}{t.replay_gain_db.toFixed(1)} dB
                          {:else if t.replay_gain_enabled}
                            Armed (No tag)
                          {:else}
                            Off
                          {/if}
                        </span>
                      </div>
                      <div class="engine-row">
                        <span class="engine-key">{$_("stats.equalizerLabel", { default: "Equalizer" })}</span>
                        <span class="engine-val tabular">
                          {#if t.eq_active}
                            {t.eq_active_band_count ?? 0} bands · {(t.eq_preamp_db ?? 0) > 0 ? "+" : ""}{(t.eq_preamp_db ?? 0).toFixed(1)} dB
                          {:else if t.eq_enabled}
                            Flat
                          {:else}
                            Off
                          {/if}
                        </span>
                      </div>
                      <div class="engine-row">
                        <span class="engine-key">{$_("stats.limiterLabel", { default: "Safety Limiter" })}</span>
                        <span class="engine-val">{t.limiter_enabled ? "On" : "Off"}</span>
                      </div>
                      <div class="engine-row">
                        <span class="engine-key">{$_("stats.transitionsLabel", { default: "Transitions & DSP" })}</span>
                        <span class="engine-val tabular">
                          {[
                            t.crossfade_seconds ? `Crossfade ${t.crossfade_seconds}s` : null,
                            t.skip_silence_enabled ? "Skip Silence" : null,
                            t.automix_enabled ? "Automix" : null,
                          ]
                            .filter(Boolean)
                            .join(" · ") || "None"}
                        </span>
                      </div>
                    {:else}
                      <div class="engine-row">
                        <span class="engine-key">{$_("stats.equalizerLabel", { default: "Equalizer" })}</span>
                        <span class="engine-val">{$equalizer.enabled ? "WebAudio EQ" : "Off"}</span>
                      </div>
                      <div class="engine-row">
                        <span class="engine-key">{$_("stats.transitionsLabel", { default: "Transitions & DSP" })}</span>
                        <span class="engine-val tabular">
                          {$appSettings.crossfadeSeconds > 0 ? `Crossfade ${$appSettings.crossfadeSeconds}s` : "None"}
                        </span>
                      </div>
                    {/if}
                    <div class="engine-row">
                      <span class="engine-key">{$_("stats.positionLabel", { default: "Live Position" })}</span>
                      <span class="engine-val tabular">
                        {formatTime($currentTime)} / {formatTime(totalDurationSec)}
                        {bufferPct !== null ? ` · ${bufferPct}% buf` : ""}
                      </span>
                    </div>
                  </div>
                </div>
              {/if}
            </section>
          {/if}
        </div>
      {:else}
        <!-- Tab Panel 2: Providers Matrix -->
        <div id="panel-providers" role="tabpanel" aria-labelledby="tab-providers" class="hud-body providers-body">
          <div class="providers-toolbar">
            <span class="providers-count-label">
              {$providerTelemetryStore.length} {$providerTelemetryStore.length === 1 ? "Provider" : "Providers"} Registered
            </span>
            <button
              type="button"
              class="btn-ping-all"
              disabled={isPingingAll || $providerTelemetryStore.length === 0}
              on:click|stopPropagation={handlePingAll}
              title="Ping all registered providers to check live connectivity"
            >
              <Icon name="refresh-cw" size={11} className={isPingingAll ? "spin" : ""} />
              <span>{isPingingAll ? "Pinging..." : "Ping All"}</span>
            </button>
          </div>

          {#if $providerTelemetryStore.length === 0}
            <div class="hud-empty">
              <Icon name="radio" size={24} />
              <span>No modular providers active</span>
              <small>Installed plugins can register Stream, Metadata & Lyrics providers.</small>
            </div>
          {:else}
            <div class="provider-matrix-list">
              {#each $providerTelemetryStore as provider (`${provider.type}-${provider.id}`)}
                <div class="provider-matrix-card">
                  <div class="provider-card-top">
                    <div class="provider-card-name-group">
                      <span class="provider-status-dot status-{provider.status}" title="Status: {provider.status}"></span>
                      <span class="provider-name truncate">{provider.name}</span>
                      <span class="provider-type-tag type-{provider.type}">{provider.type}</span>
                    </div>
                    <button
                      type="button"
                      class="btn-ping"
                      title="Ping '{provider.name}' to test live response latency"
                      aria-label="Ping {provider.name}"
                      disabled={pingingKey === `${provider.type}-${provider.id}` || isPingingAll}
                      on:click|stopPropagation={() => handlePing(provider)}
                    >
                      <Icon name="refresh-cw" size={11} className={pingingKey === `${provider.type}-${provider.id}` ? "spin" : ""} />
                    </button>
                  </div>

                  <div class="provider-card-stats">
                    <div class="provider-stat-col">
                      <span class="stat-micro-label">Latency</span>
                      <span class="stat-micro-val tabular">
                        {#if provider.lastLatencyMs !== null}
                          <span
                            class="latency-pill"
                            class:fast={provider.lastLatencyMs < 400}
                            class:med={provider.lastLatencyMs >= 400 && provider.lastLatencyMs < 1200}
                            class:slow={provider.lastLatencyMs >= 1200}
                          >
                            {provider.lastLatencyMs} ms
                          </span>
                        {:else}
                          <span class="text-subdued">—</span>
                        {/if}
                      </span>
                    </div>
                    <div class="provider-stat-col">
                      <span class="stat-micro-label">Avg Latency</span>
                      <span class="stat-micro-val tabular">
                        {provider.avgLatencyMs !== null ? `${provider.avgLatencyMs} ms` : "—"}
                      </span>
                    </div>
                    <div class="provider-stat-col">
                      <span class="stat-micro-label">Success Rate</span>
                      <span class="stat-micro-val tabular">
                        {#if provider.totalRequests > 0}
                          {Math.round((provider.successCount / provider.totalRequests) * 100)}% ({provider.totalRequests})
                        {:else}
                          <span class="text-subdued">Idle</span>
                        {/if}
                      </span>
                    </div>
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </div>
      {/if}

      <!-- Footer Shortcut Hint (Desktop only) -->
      <div class="hud-footer">
        <span><kbd>Ctrl</kbd>+<kbd>I</kbd> to toggle · <kbd>Esc</kbd> to close</span>
      </div>
    </div>
  </div>
{/if}

<style>
  .stats-hud-backdrop {
    position: fixed;
    inset: 0;
    z-index: var(--z-modal, 4000);
    background: var(--backdrop-modal);
    backdrop-filter: var(--modal-backdrop-blur, blur(6px));
    -webkit-backdrop-filter: var(--modal-backdrop-blur, blur(6px));
    display: flex;
    justify-content: center;
    align-items: center;
    padding: calc(16px + var(--safe-area-top, 0px)) 16px calc(16px + var(--safe-area-bottom, 0px));
    pointer-events: auto;
  }

  .stats-hud-card {
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle, var(--border-color));
    border-radius: var(--radius-lg, 14px);
    box-shadow: var(--shadow-lg);
    color: var(--text-primary);
    font-family: inherit;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    max-width: 480px;
    width: min(480px, 100%);
    max-height: min(86dvh, 760px);
    pointer-events: auto;
  }

  .hud-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    padding: 18px 20px 12px;
    flex-shrink: 0;
    min-width: 0;
  }

  .hud-title-group {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    min-width: 0;
    flex: 1;
  }

  .hud-title {
    font-size: 1.05rem;
    font-weight: var(--font-weight-bold, 700);
    letter-spacing: -0.015em;
    color: var(--text-primary);
  }

  .hud-track-subtitle {
    font-size: 0.78rem;
    color: var(--text-secondary);
    width: 100%;
    max-width: 100%;
  }

  .hud-header-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }

  .btn-hud-copy {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    background: var(--bg-surface);
    border: 1px solid transparent;
    color: var(--text-secondary);
    cursor: pointer;
    height: 32px;
    padding: 0 10px;
    border-radius: var(--radius-full, 999px);
    font-size: 0.74rem;
    font-weight: 600;
    transition: background-color 0.15s ease, color 0.15s ease, border-color 0.15s ease;
  }

  .btn-hud-copy:hover {
    color: var(--text-primary);
    background: var(--surface-subtle-hover, var(--bg-highlight));
  }

  .btn-hud-copy.is-copied {
    color: var(--accent-success, var(--accent-primary));
    border-color: color-mix(in srgb, var(--accent-success, var(--accent-primary)) 30%, transparent);
    background: color-mix(in srgb, var(--accent-success, var(--accent-primary)) 12%, transparent);
  }

  .btn-hud-close {
    background: var(--bg-surface);
    border: none;
    color: var(--text-secondary);
    cursor: pointer;
    width: 32px;
    height: 32px;
    border-radius: var(--radius-full, 999px);
    display: flex;
    align-items: center;
    justify-content: center;
    transition: background-color 0.15s ease, color 0.15s ease, transform 0.15s ease;
    padding: 0;
  }

  .btn-hud-close:hover {
    color: var(--text-primary);
    background: var(--surface-subtle-hover, var(--bg-highlight));
  }

  .btn-hud-close:active {
    transform: scale(0.92);
  }

  /* Segmented pill tabs matching Audion style */
  .hud-tabs-wrap {
    padding: 0 20px 12px;
    flex-shrink: 0;
  }

  .hud-tabs {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 4px;
    padding: 4px;
    background: var(--bg-surface);
    border-radius: var(--radius-full, 999px);
  }

  .hud-tab {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    background: transparent;
    border: none;
    border-radius: var(--radius-full, 999px);
    padding: 7px 12px;
    font-size: 0.78rem;
    font-weight: 600;
    color: var(--text-secondary);
    cursor: pointer;
    transition: color 0.15s ease, background-color 0.15s ease, box-shadow 0.15s ease;
  }

  .hud-tab:hover {
    color: var(--text-primary);
  }

  .hud-tab.active {
    color: var(--text-primary);
    background: var(--bg-highlight);
    box-shadow: 0 1px 4px rgba(0, 0, 0, 0.2);
  }

  .hud-body {
    padding: 2px 20px 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    font-size: 0.8rem;
    overflow-y: auto;
    overscroll-behavior: contain;
    min-height: 0;
  }

  .hud-body > * {
    flex-shrink: 0;
  }

  .tabular {
    font-family: inherit;
    font-variant-numeric: tabular-nums;
  }

  /* 1. Verdict Hero */
  .verdict-hero {
    --verdict-tone: var(--text-secondary);
    background: color-mix(in srgb, var(--verdict-tone) 9%, var(--bg-surface));
    border: 1px solid color-mix(in srgb, var(--verdict-tone) 22%, transparent);
    border-radius: var(--radius-md, 10px);
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .verdict-hero.tone-bit_perfect {
    --verdict-tone: var(--accent-success, var(--accent-primary));
  }

  .verdict-hero.tone-lossless {
    --verdict-tone: var(--accent-primary);
  }

  .verdict-hero.tone-processed {
    --verdict-tone: var(--accent-warning, #f59e0b);
  }

  .verdict-hero.tone-warning {
    --verdict-tone: var(--error-color, #ef4444);
  }

  :global(:root[data-theme="light"]) .verdict-hero.tone-processed {
    --verdict-tone: #b45309;
  }

  :global(:root[data-theme="light"]) .verdict-hero.tone-warning {
    --verdict-tone: #b91c1c;
  }

  .verdict-badge-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .verdict-tag {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 0.9rem;
    font-weight: 700;
    letter-spacing: -0.01em;
    color: var(--verdict-tone);
  }

  .hardware-badge {
    font-size: 0.65rem;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    padding: 3px 8px;
    border-radius: var(--radius-full, 999px);
    background: color-mix(in srgb, var(--accent-primary) 16%, transparent);
    color: var(--accent-primary);
  }

  .verdict-summary {
    margin: 0;
    font-size: 0.78rem;
    line-height: 1.45;
    color: var(--text-secondary);
  }

  /* 2. Specification Grid (soft inset cards, no crosshair borders) */
  .spec-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }

  .spec-cell {
    padding: 11px 12px;
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    background: var(--bg-surface);
    border-radius: var(--radius-md, 10px);
  }

  .spec-label {
    font-size: 0.66rem;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--text-subdued);
  }

  .spec-value {
    font-size: 0.8rem;
    line-height: 1.35;
    color: var(--text-primary);
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px;
    min-width: 0;
  }

  .num-strong {
    font-weight: 650;
    color: var(--text-primary);
    min-width: 0;
    max-width: 100%;
  }

  .unit-muted {
    font-size: 0.73rem;
    color: var(--text-secondary);
  }

  .spec-subline {
    width: 100%;
    font-size: 0.7rem;
  }

  .buffer-meter {
    width: 100%;
    height: 3px;
    border-radius: var(--radius-full, 999px);
    background: color-mix(in srgb, var(--text-subdued) 22%, transparent);
    overflow: hidden;
    margin-top: 3px;
  }

  .buffer-meter-fill {
    height: 100%;
    border-radius: inherit;
    background: var(--accent-primary);
    transition: width 0.25s ease;
  }

  .buffer-meter-fill.complete {
    background: var(--accent-success, var(--accent-primary));
  }

  /* 3. Signal Chain Header */
  .section-micro-header {
    font-size: 0.68rem;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--text-subdued);
    padding: 0 2px;
  }

  .chain-section-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .btn-chain-expand {
    background: var(--bg-surface);
    border: none;
    color: var(--text-secondary);
    font-size: 0.7rem;
    font-weight: 600;
    padding: 4px 10px;
    border-radius: var(--radius-full, 999px);
    cursor: pointer;
    transition: color 0.15s ease, background-color 0.15s ease;
  }

  .btn-chain-expand:hover {
    color: var(--text-primary);
    background: var(--surface-subtle-hover, var(--bg-highlight));
  }

  .parity-note {
    font-size: 0.74rem;
    line-height: 1.45;
    color: var(--text-secondary);
    padding: 10px 12px;
    background: var(--bg-surface);
    border-radius: var(--radius-md, 10px);
  }

  /* 4. Technical Disclosure */
  .tech-disclosure {
    display: flex;
    flex-direction: column;
    border-radius: var(--radius-md, 10px);
    background: var(--bg-surface);
    overflow: hidden;
  }

  .tech-toggle {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 11px 14px;
    background: transparent;
    border: none;
    color: var(--text-primary);
    font-size: 0.8rem;
    font-weight: 600;
    cursor: pointer;
    text-align: left;
    transition: background-color 0.15s ease;
  }

  .tech-toggle:hover {
    background: var(--surface-subtle-hover, var(--bg-highlight));
  }

  .tech-chevron {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: var(--text-secondary);
    transition: transform 0.16s ease, color 0.16s ease;
    flex-shrink: 0;
  }

  .tech-chevron.open {
    transform: rotate(90deg);
    color: var(--accent-primary);
  }

  .chain-section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .tech-panel {
    padding: 0 14px 12px;
    display: flex;
    flex-direction: column;
  }

  .engine-table {
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--border-subtle, var(--border-color));
    padding-top: 4px;
  }

  .engine-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    padding: 7px 0;
    border-bottom: 1px solid color-mix(in srgb, var(--border-subtle, var(--border-color)) 55%, transparent);
  }

  .engine-row:last-child {
    border-bottom: none;
    padding-bottom: 2px;
  }

  .engine-key {
    font-size: 0.75rem;
    color: var(--text-secondary);
    white-space: nowrap;
  }

  .engine-val {
    font-size: 0.75rem;
    font-weight: 500;
    color: var(--text-primary);
    text-align: right;
    min-width: 0;
  }

  /* Empty State */
  .hud-empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 28px 16px;
    color: var(--text-secondary);
    font-size: 0.84rem;
    text-align: center;
    background: var(--bg-surface);
    border-radius: var(--radius-md, 10px);
  }

  .empty-title {
    font-weight: 600;
    color: var(--text-primary);
  }

  .hud-empty small {
    font-size: 0.76rem;
    color: var(--text-subdued);
    max-width: 290px;
    line-height: 1.45;
  }

  .btn-empty-settings {
    margin-top: 6px;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    background: var(--accent-primary);
    border: none;
    border-radius: var(--radius-full, 999px);
    color: var(--text-on-accent, #ffffff);
    font-size: 0.78rem;
    font-weight: 600;
    padding: 8px 16px;
    cursor: pointer;
    transition: filter 0.15s ease, transform 0.12s ease;
  }

  .btn-empty-settings:hover {
    filter: brightness(1.08);
  }

  .btn-empty-settings:active {
    transform: scale(0.97);
  }

  /* Providers Matrix */
  .providers-body {
    max-height: 420px;
  }

  .providers-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 2px 4px;
  }

  .providers-count-label {
    font-size: 0.72rem;
    color: var(--text-secondary);
    font-weight: 600;
  }

  .btn-ping-all {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    background: var(--bg-surface);
    border: none;
    border-radius: var(--radius-full, 999px);
    color: var(--text-primary);
    font-size: 0.72rem;
    font-weight: 600;
    padding: 6px 12px;
    cursor: pointer;
    transition: background-color 0.15s ease;
  }

  .btn-ping-all:hover:not(:disabled) {
    background: var(--surface-subtle-hover, var(--bg-highlight));
  }

  .btn-ping-all:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .truncate {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .provider-matrix-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .provider-matrix-card {
    background: var(--bg-surface);
    border-radius: var(--radius-md, 10px);
    padding: 12px 14px;
    transition: background-color 0.15s ease;
  }

  .provider-card-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-bottom: 10px;
  }

  .provider-card-name-group {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
  }

  .provider-status-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex-shrink: 0;
  }

  .provider-status-dot.status-healthy {
    background: var(--accent-success, var(--accent-primary));
  }

  .provider-status-dot.status-degraded {
    background: var(--accent-warning, #f59e0b);
  }

  .provider-status-dot.status-offline {
    background: var(--error-color, #dc2626);
  }

  .provider-status-dot.status-idle {
    background: var(--text-subdued);
  }

  .provider-name {
    font-size: 0.82rem;
    font-weight: 600;
    color: var(--text-primary);
  }

  .provider-type-tag {
    font-size: 0.62rem;
    font-weight: 700;
    text-transform: uppercase;
    padding: 2px 7px;
    border-radius: var(--radius-full, 999px);
    letter-spacing: 0.04em;
    background: color-mix(in srgb, var(--accent-primary) 14%, transparent);
    color: var(--accent-primary);
    flex-shrink: 0;
  }

  .btn-ping {
    background: var(--bg-highlight);
    border: none;
    border-radius: var(--radius-full, 999px);
    color: var(--text-secondary);
    width: 28px;
    height: 28px;
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    transition: background-color 0.15s ease, color 0.15s ease;
  }

  .btn-ping:hover:not(:disabled) {
    background: var(--surface-subtle-hover, var(--bg-elevated));
    color: var(--text-primary);
  }

  .btn-ping:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  :global(.spin) {
    animation: spin 1s linear infinite;
  }

  @keyframes spin {
    from { transform: rotate(0deg); }
    to { transform: rotate(360deg); }
  }

  .provider-card-stats {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 8px;
    padding-top: 8px;
    border-top: 1px solid color-mix(in srgb, var(--border-subtle, var(--border-color)) 55%, transparent);
  }

  .provider-stat-col {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .stat-micro-label {
    font-size: 0.64rem;
    text-transform: uppercase;
    color: var(--text-subdued);
    letter-spacing: 0.04em;
  }

  .stat-micro-val {
    font-size: 0.76rem;
    font-weight: 500;
    color: var(--text-primary);
  }

  .latency-pill {
    font-weight: 600;
  }

  .latency-pill.fast {
    color: var(--accent-success, var(--accent-primary));
  }

  .latency-pill.med {
    color: var(--accent-warning, #f59e0b);
  }

  :global(:root[data-theme="light"]) .latency-pill.med {
    color: #b45309;
  }

  .latency-pill.slow {
    color: var(--error-color, #dc2626);
  }

  .text-subdued {
    color: var(--text-subdued);
  }

  .hud-footer {
    padding: 8px 20px 12px;
    font-size: 0.7rem;
    color: var(--text-subdued);
    text-align: center;
    flex-shrink: 0;
  }

  kbd {
    background: var(--bg-surface);
    color: var(--text-secondary);
    padding: 1px 5px;
    border-radius: 4px;
    font-size: 0.65rem;
    font-family: inherit;
  }

  /* Mobile: uses shared .mobile-menu-backdrop / .mobile-menu-sheet from app.css */
  :global(html.layout-mobile) .stats-hud-card.mobile-menu-sheet {
    max-width: min(560px, 100%);
    width: 100%;
    padding-bottom: 0;
  }

  :global(html.layout-mobile) .hud-header {
    padding: 4px 16px 12px;
  }

  :global(html.layout-mobile) .hud-tabs-wrap {
    padding: 0 16px 12px;
  }

  :global(html.layout-mobile) .btn-hud-close,
  :global(html.layout-mobile) .btn-hud-copy {
    min-width: 44px;
    min-height: 44px;
  }

  :global(html.layout-mobile) .hud-tab {
    min-height: 44px;
    font-size: 0.8125rem;
  }

  :global(html.layout-mobile) .hud-body {
    padding: 2px 16px calc(18px + var(--safe-area-bottom, 0px));
    gap: 12px;
    font-size: 0.8125rem;
  }

  :global(html.layout-mobile) .providers-body {
    max-height: none;
  }

  :global(html.layout-mobile) .btn-chain-expand,
  :global(html.layout-mobile) .tech-toggle,
  :global(html.layout-mobile) .btn-empty-settings {
    min-height: 44px;
  }

  :global(html.layout-mobile) .btn-ping-all {
    min-height: 44px;
    padding: 6px 14px;
    font-size: 0.75rem;
  }

  :global(html.layout-mobile) .btn-ping {
    min-width: 44px;
    min-height: 44px;
  }

  :global(html.layout-mobile) .hud-footer {
    display: none;
  }

  @media (min-width: 768px) and (min-height: 541px) {
    .stats-hud-card {
      max-width: 560px;
      width: min(560px, 100%);
    }

    :global(html.layout-mobile) .stats-hud-card.mobile-menu-sheet {
      max-width: min(600px, 100%);
      max-height: min(84dvh, 720px);
    }

    :global(html.layout-mobile) .hud-header {
      padding: 6px 20px 12px;
    }

    :global(html.layout-mobile) .hud-tabs-wrap {
      padding: 0 20px 12px;
    }

    :global(html.layout-mobile) .hud-body {
      padding: 2px 20px 18px;
    }
  }

  @media (orientation: landscape) and (max-height: 540px) {
    .stats-hud-backdrop {
      padding: max(8px, var(--safe-area-top, 0px)) max(16px, var(--safe-area-right, 0px)) max(8px, var(--safe-area-bottom, 0px)) max(16px, var(--safe-area-left, 0px));
    }

    .stats-hud-card {
      max-height: 92dvh;
    }

    .hud-header {
      padding: 10px 16px 8px;
    }

    .hud-tabs-wrap {
      padding: 0 16px 8px;
    }

    .hud-body {
      padding: 2px 16px 12px;
      gap: 10px;
    }

    :global(html.layout-mobile) .hud-header {
      padding: 4px 16px 8px;
    }

    :global(html.layout-mobile) .hud-tabs-wrap {
      padding: 0 16px 8px;
    }

    :global(html.layout-mobile) .hud-tab {
      min-height: 40px;
    }

    :global(html.layout-mobile) .hud-body {
      padding: 2px 16px calc(12px + var(--safe-area-bottom, 0px));
      gap: 10px;
    }
  }
</style>
