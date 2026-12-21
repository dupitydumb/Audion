<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { currentTrack, activeBackend, isPlaying } from "$lib/stores/player";
  import { isStatsForNerdsOpen } from "$lib/stores/ui";
  import { audioChain, initAudioChainListener } from "$lib/stores/audioChain";
  import { normalizeStreamBitrateKbps, normalizeStreamFormat } from "$lib/services/stream-format";
  import {
    isTauri,
    getAudioTelemetry,
    type AudioTelemetry,
    type Track,
  } from "$lib/api/tauri";
  import Icon from "$lib/components/Icon.svelte";
  import { seenHints, dismissHint } from "$lib/stores/onboarding";
  import { parseTrackMetadata } from "$lib/utils/metadata";

  export let track: Track | null = null;
  export let variant: "compact" | "pill" | "full" = "pill";
  export let clickable: boolean = true;
  export let className: string = "";

  let telemetry: AudioTelemetry | null = null;
  let lastTrackId: number | null = null;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;

  let wasPlaying = false;

  $: activeTrack = track || $currentTrack;

  $: if (activeTrack && activeTrack.id !== lastTrackId) {
    lastTrackId = activeTrack.id;
    telemetry = null;
    triggerTelemetryFetch();
  }

  // Query telemetry on track transition or when playback starts (paused -> playing)
  $: if ($isPlaying && !wasPlaying && activeTrack) {
    wasPlaying = true;
    if (!telemetry || isBlankCodec(telemetry?.codec)) {
      triggerTelemetryFetch();
    }
  } else if (!$isPlaying) {
    wasPlaying = false;
  }

  function triggerTelemetryFetch() {
    if (retryTimer) clearTimeout(retryTimer);
    refreshTelemetry(0);
  }

  async function refreshTelemetry(retryCount = 0) {
    if (!isTauri()) return;
    try {
      const data = await getAudioTelemetry();
      if (data) {
        telemetry = data;
        // If telemetry returned default/idle state ("None" or blank), retry shortly while track is starting
        if (isBlankCodec(data.codec) && retryCount < 5) {
          retryTimer = setTimeout(
            () => {
              refreshTelemetry(retryCount + 1);
            },
            150 * (retryCount + 1),
          );
        }
      }
    } catch {
      if (retryCount < 3) {
        retryTimer = setTimeout(() => {
          refreshTelemetry(retryCount + 1);
        }, 250);
      }
    }
  }

  $: if ($audioChain.active && $audioChain.backend === "native" && $activeBackend !== "html5") {
    refreshTelemetry(0);
  }

  onMount(() => {
    initAudioChainListener();
    refreshTelemetry();
  });

  onDestroy(() => {
    if (retryTimer) clearTimeout(retryTimer);
  });

  const EMPTY_CODECS = new Set(["", "NONE", "NULL", "UNKNOWN", "UNDEFINED"]);
  const LOSSLESS_CODECS = new Set([
    "FLAC",
    "ALAC",
    "WAV",
    "AIFF",
    "DSD",
    "PCM",
  ]);

  function isBlankCodec(val?: string | null): boolean {
    if (!val) return true;
    return EMPTY_CODECS.has(val.trim().toUpperCase());
  }

  function cleanCodec(val?: string | null): string {
    if (!val) return "";
    const upper = val.trim().toUpperCase();
    return EMPTY_CODECS.has(upper) ? "" : upper;
  }

  function getExtFromPath(path?: string | null): string {
    if (!path) return "";
    const clean = path.split("?")[0].split("#")[0];
    const match = clean.match(/\.([a-zA-Z0-9]+)$/);
    return match ? match[1].toUpperCase() : "";
  }

  $: isHtml5 = $activeBackend === "html5" && !track;
  $: effectiveTelemetry = isHtml5 ? null : telemetry;

  $: tCodec = cleanCodec(effectiveTelemetry?.codec);
  $: trackFormat = cleanCodec(normalizeStreamFormat(activeTrack?.format) || activeTrack?.format);
  $: pathExt = getExtFromPath(activeTrack?.path || activeTrack?.local_src);
  $: trackBitrateKbps = normalizeStreamBitrateKbps(activeTrack?.bitrate, tCodec || trackFormat || activeTrack?.format);

  // Normalize codec and distinguish ALAC from generic M4A / AAC
  $: codec = (() => {
    if (tCodec === "ALAC" || trackFormat === "ALAC" || pathExt === "ALAC")
      return "ALAC";
    if (tCodec === "FLAC" || trackFormat === "FLAC" || pathExt === "FLAC")
      return "FLAC";
    if (
      tCodec === "WAV" ||
      trackFormat === "WAV" ||
      pathExt === "WAV" ||
      tCodec.includes("PCM")
    )
      return "WAV";
    if (
      tCodec === "AIFF" ||
      trackFormat === "AIFF" ||
      pathExt === "AIFF" ||
      pathExt === "AIF"
    )
      return "AIFF";
    if (
      tCodec === "DSD" ||
      trackFormat === "DSD" ||
      pathExt === "DSF" ||
      pathExt === "DFF"
    )
      return "DSD";
    if (tCodec === "OPUS" || trackFormat === "OPUS" || pathExt === "OPUS")
      return "Opus";
    if (tCodec === "MP3" || trackFormat === "MP3" || pathExt === "MP3")
      return "MP3";
    if (tCodec === "OGG" || trackFormat === "OGG" || pathExt === "OGG")
      return "Vorbis";

    // Handle M4A container (could be ALAC or AAC)
    if (tCodec === "AAC / ALAC" || trackFormat === "M4A" || pathExt === "M4A") {
      // If telemetry reports bit_depth (e.g. 16 or 24) or bit rate is lossless (> 450 kbps)
      if (
        (effectiveTelemetry?.bit_depth && effectiveTelemetry.bit_depth > 0) ||
        (trackBitrateKbps && trackBitrateKbps > 450)
      ) {
        return "ALAC";
      }
      return "AAC";
    }

    const candidate = tCodec || trackFormat || pathExt;
    return candidate;
  })();

  $: hasCodec = !!codec && !EMPTY_CODECS.has(codec);

  $: parsedTech = parseTrackMetadata(activeTrack).tech;
  $: bitDepth = effectiveTelemetry?.bit_depth ?? parsedTech?.bit_depth ?? null;
  $: sampleRate = effectiveTelemetry?.sample_rate ?? parsedTech?.sample_rate ?? null;

  $: isHiRes =
    (sampleRate !== null && sampleRate > 48000) ||
    (bitDepth !== null && bitDepth >= 24);
  $: isLossless = isHiRes || LOSSLESS_CODECS.has(codec);
  $: hasInfo = isLossless || hasCodec || !!trackBitrateKbps;

  $: badgeTier = isHiRes ? "hires" : isLossless ? "lossless" : "standard";

  $: mainLabel = isHiRes
    ? "Hi-Res"
    : isLossless
      ? "Lossless"
      : hasCodec
        ? codec
        : "Stream";

  $: detailText = isHiRes
    ? `${bitDepth ? `${bitDepth}-bit/` : ""}${sampleRate ? `${Math.round(sampleRate / 1000)}kHz` : ""}`.replace(/\/$/, "")
    : isLossless
      ? bitDepth
        ? `${bitDepth}-bit`
        : codec
      : trackBitrateKbps
        ? `${trackBitrateKbps}k`
        : hasCodec
          ? codec
          : "Audio";

  function handleClick(e: MouseEvent) {
    if (!clickable) return;
    e.stopPropagation();
    dismissHint("audio-chain-badge");
    isStatsForNerdsOpen.update((v) => !v);
  }
</script>

{#if activeTrack && hasInfo}
  <button
    type="button"
    class="audio-quality-badge tier-{badgeTier} variant-{variant} {className}"
    class:clickable
    class:has-chain-hint={clickable && isLossless && !$seenHints.includes("audio-chain-badge")}
    on:click={handleClick}
    title={clickable
      ? "Audio Quality (Click for Audion Chain)"
      : "Audio Quality"}
    aria-label="Audio Quality Specs"
  >
    <span class="badge-title">{mainLabel}</span>

    {#if variant !== "compact" && detailText}
      <span class="badge-separator">·</span>
      <span class="badge-detail">{detailText}</span>
    {/if}

    {#if clickable && variant === "full"}
      <Icon name="info" size={12} className="badge-info-icon" />
    {/if}
  </button>
{/if}

<style>
  .audio-quality-badge {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 7px;
    border-radius: var(--radius-full, 9999px);
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    white-space: nowrap;
    border: 1px solid rgba(255, 255, 255, 0.12);
    background: rgba(255, 255, 255, 0.06);
    color: var(--text-secondary, rgba(255, 255, 255, 0.75));
    transition: background-color var(--transition-fast, 150ms ease), border-color var(--transition-fast, 150ms ease), color var(--transition-fast, 150ms ease), opacity var(--transition-fast, 150ms ease), transform var(--transition-fast, 150ms ease);
    cursor: default;
    user-select: none;
    -webkit-tap-highlight-color: transparent;
    line-height: 1.3;
  }

  .audio-quality-badge.clickable {
    cursor: pointer;
  }

  .audio-quality-badge.clickable:hover {
    background: rgba(255, 255, 255, 0.12);
    border-color: rgba(255, 255, 255, 0.25);
    color: var(--text-primary, #ffffff);
    transform: translateY(-0.5px);
  }

  .audio-quality-badge.clickable:active {
    transform: scale(0.96);
  }

  /* Compact variant (e.g. for PlayerBar / MobileMiniPlayer) */
  .variant-compact {
    padding: 2px 7px;
    font-size: 9px;
    line-height: 1.2;
    border-radius: var(--radius-full, 9999px);
    letter-spacing: 0.04em;
  }

  /* Full variant (e.g. FullScreenPlayer) */
  .variant-full {
    padding: 3px 9px;
    font-size: 11px;
    border-radius: var(--radius-full, 9999px);
    background: rgba(255, 255, 255, 0.1);
    border-color: rgba(255, 255, 255, 0.16);
    color: rgba(255, 255, 255, 0.86);
    backdrop-filter: blur(12px);
    -webkit-backdrop-filter: blur(12px);
  }

  .variant-full.clickable:hover {
    background: rgba(255, 255, 255, 0.16);
    border-color: rgba(255, 255, 255, 0.28);
    color: #ffffff;
  }

  /* Tier-specific styling — keep full variant translucent over fullscreen art */
  .tier-hires:not(.variant-full),
  .tier-lossless:not(.variant-full) {
    background: var(--bg-elevated);
    border-color: color-mix(in srgb, var(--text-primary) 18%, transparent);
    color: var(--text-primary);
  }

  .tier-standard:not(.variant-full) {
    background: var(--bg-elevated);
    border-color: var(--border-color);
    color: var(--text-subdued);
  }

  .variant-full.tier-hires,
  .variant-full.tier-lossless {
    border-color: rgba(255, 255, 255, 0.24);
    color: rgba(255, 255, 255, 0.95);
  }

  .badge-separator {
    opacity: 0.4;
    margin: 0 1px;
  }

  .badge-detail {
    font-weight: 500;
    opacity: 0.85;
    text-transform: none;
    letter-spacing: normal;
  }

  :global(.badge-info-icon) {
    opacity: 0.6;
    margin-left: 2px;
  }

  .audio-quality-badge:hover :global(.badge-info-icon) {
    opacity: 1;
  }

  .audio-quality-badge.has-chain-hint {
    position: relative;
  }

  .audio-quality-badge.has-chain-hint::after {
    content: "";
    position: absolute;
    top: -2px;
    right: -2px;
    width: 6px;
    height: 6px;
    border-radius: var(--radius-full, 9999px);
    background: var(--accent-primary);
    box-shadow: 0 0 0 1.5px var(--bg-base);
    pointer-events: none;
  }
</style>
