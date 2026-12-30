<script lang="ts">
  import { isMobilePlatform } from "$lib/stores/mobile";
  import { onMount, onDestroy } from "svelte";
  import { meshColors } from "$lib/stores/palette";
  import { meshSettings } from "$lib/stores/meshSettings";
  import { isPlaying } from "$lib/stores/player";
  import { isWindowHidden } from "$lib/stores/offstage";

  export let lite = false; // pass true for reduced-effects / low-power path

  let canvas: HTMLCanvasElement | null = null;
  let worker: Worker | null = null;
  let unsubColors: (() => void) | null = null;
  let unsubSettings: (() => void) | null = null;
  let unsubPlaying: (() => void) | null = null;
  let unsubHidden: (() => void) | null = null;
  let handleVisibility: (() => void) | null = null;
  let mounted = false;
  let initialized = false;
  let fallbackTriggered = false;
  let isDocHidden = typeof document !== "undefined" ? document.hidden : false;

  // Use GPU-composited multi-orb renderer on mobile, lite mode, or when OffscreenCanvas/Worker fails.
  $: useGpuOrbs = $isMobilePlatform || lite || fallbackTriggered;

  function teardownWorker() {
    unsubColors?.();
    unsubSettings?.();
    unsubPlaying?.();
    unsubColors = null;
    unsubSettings = null;
    unsubPlaying = null;
    if (worker) {
      worker.onerror = null;
      worker.onmessageerror = null;
      worker.terminate();
      worker = null;
    }
    initialized = false;
  }

  function initWorker(canvasEl: HTMLCanvasElement) {
    if (initialized || useGpuOrbs) return;

    if (
      typeof canvasEl.transferControlToOffscreen !== "function" ||
      typeof Worker === "undefined"
    ) {
      fallbackTriggered = true;
      return;
    }

    try {
      const nextWorker = new Worker(new URL("./mesh-worker.ts", import.meta.url), {
        type: "module",
      });

      nextWorker.onerror = () => {
        teardownWorker();
        fallbackTriggered = true;
      };
      nextWorker.onmessageerror = () => {
        teardownWorker();
        fallbackTriggered = true;
      };

      const offscreen = canvasEl.transferControlToOffscreen();
      const s = $meshSettings;
      nextWorker.postMessage(
        {
          type: "init",
          maxFps: 20,
          canvas: offscreen,
          colors: $meshColors,
          speed: s.speed,
          quality: s.quality,
          enabled: s.enabled,
          spread: s.spread,
          sharpness: s.sharpness,
          blur: s.blur,
          saturation: s.saturation,
          playing: $isPlaying,
          visible: !isDocHidden && !$isWindowHidden,
        },
        [offscreen],
      );

      worker = nextWorker;
      initialized = true;
    } catch {
      teardownWorker();
      fallbackTriggered = true;
      return;
    }

    unsubColors = meshColors.subscribe((colors) => {
      worker?.postMessage({ type: "colors", colors });
    });

    unsubSettings = meshSettings.subscribe((settings) => {
      if (!initialized || !worker) return;
      worker.postMessage({
        type: "settings",
        speed: settings.speed,
        quality: settings.quality,
        enabled: settings.enabled,
        spread: settings.spread,
        sharpness: settings.sharpness,
        blur: settings.blur,
        saturation: settings.saturation,
      });
    });

    unsubPlaying = isPlaying.subscribe((playing) => {
      if (!initialized || !worker) return;
      worker.postMessage({ type: "playback", playing });
    });
  }

  onMount(() => {
    mounted = true;

    handleVisibility = () => {
      isDocHidden = document.hidden;
      if (initialized && worker) {
        worker.postMessage({
          type: "visibility",
          visible: !isDocHidden && !$isWindowHidden,
        });
      }
    };
    document.addEventListener("visibilitychange", handleVisibility);
    unsubHidden = isWindowHidden.subscribe(() => {
      handleVisibility?.();
    });
  });

  // Reactively initialize or tear down the desktop OffscreenCanvas worker when lite/canvas changes.
  $: if (mounted) {
    if (useGpuOrbs) {
      if (initialized || worker) teardownWorker();
    } else if (canvas && !initialized) {
      initWorker(canvas);
    }
  }

  onDestroy(() => {
    mounted = false;
    if (handleVisibility) {
      document.removeEventListener("visibilitychange", handleVisibility);
    }
    unsubHidden?.();
    teardownWorker();
  });

  // GPU-composited multi-orb mode: honors speed, spread, sharpness, blur, opacity, saturation, and enabled.
  $: orbBaseDuration = Number(
    Math.max(4, 11 / Math.max(0.25, $meshSettings.speed)).toFixed(2),
  );
  $: orbSpreadScale = Number(
    Math.max(0.25, $meshSettings.spread / 0.22).toFixed(3),
  );
  $: orbSharpNorm = Math.min(1, Math.max(0, ($meshSettings.sharpness - 1.5) / 6.5));
  $: orbCoreStop = Math.round(4 + orbSharpNorm * 20);
  $: orbMidStop = Math.round(48 - orbSharpNorm * 10);
  $: orbOuterStop = Math.round(98 - orbSharpNorm * 14);
  $: orbBlur = $isMobilePlatform
    ? Math.min(Math.round($meshSettings.blur * 0.65), 34)
    : Math.min($meshSettings.blur, 48);
  $: orbStageStyle = useGpuOrbs
    ? `--mesh-base-dur:${orbBaseDuration}s;--mesh-spread:${orbSpreadScale};--orb-core-stop:${orbCoreStop}%;--orb-mid-stop:${orbMidStop}%;--orb-outer-stop:${orbOuterStop}%;--mesh-blur:${orbBlur}px;--mesh-sat:${$meshSettings.saturation};opacity:${$meshSettings.opacity};`
    : "";

  // Blur and saturation are baked into the low-res OffscreenCanvas buffer in mesh-worker.ts,
  // avoiding a full-viewport 20fps CSS Gaussian blur pass on the GPU while preserving the same look.
  $: canvasStyle = $meshSettings.enabled
    ? `opacity: ${$meshSettings.opacity};`
    : `opacity: 0;`;
</script>

{#if useGpuOrbs}
  {#if $meshSettings.enabled}
    <div
      class="mesh-orbs"
      class:is-hidden={isDocHidden || $isWindowHidden}
      style={orbStageStyle}
      aria-hidden="true"
    >
      <div class="mesh-orb orb-0" style={`--orb-color:${$meshColors[0] ?? "#1a1a2e"};`}></div>
      <div class="mesh-orb orb-1" style={`--orb-color:${$meshColors[1] ?? "#16213e"};`}></div>
      <div class="mesh-orb orb-2" style={`--orb-color:${$meshColors[2] ?? "#0f3460"};`}></div>
      <div class="mesh-orb orb-3" style={`--orb-color:${$meshColors[3] ?? "#241934"};`}></div>
    </div>
  {/if}
{:else}
  <canvas bind:this={canvas} class="mesh-canvas" style={canvasStyle}></canvas>
{/if}

<style>
  .mesh-canvas {
    position: absolute;
    inset: -12%;
    width: 124%;
    height: 124%;
    image-rendering: auto;
    transform: translateZ(0);
  }

  .mesh-orbs {
    position: absolute;
    inset: -10%;
    width: 120%;
    height: 120%;
    overflow: hidden;
    background: #0a0a0a;
    pointer-events: none;
    contain: strict;
    filter: blur(var(--mesh-blur, 28px)) saturate(var(--mesh-sat, 1.4));
    transition: opacity 0.25s ease;
  }

  .mesh-orb {
    position: absolute;
    width: 92%;
    height: 78%;
    /* ellipse closest-side guarantees alpha reaches 0 before the box edge, eliminating hard curved clip lines */
    background: radial-gradient(
      ellipse closest-side at 50% 50%,
      var(--orb-color, #16161a) 0%,
      var(--orb-color, #16161a) var(--orb-core-stop, 10%),
      color-mix(in srgb, var(--orb-color, #16161a) 42%, transparent) var(--orb-mid-stop, 46%),
      color-mix(in srgb, var(--orb-color, #16161a) 10%, transparent) calc(var(--orb-outer-stop, 94%) - 14%),
      transparent var(--orb-outer-stop, 94%)
    );
    will-change: transform;
    transform: translate3d(0, 0, 0);
    transition: background 0.6s ease;
  }

  .orb-0 {
    top: -14%;
    left: -18%;
    animation: meshOrb0 calc(var(--mesh-base-dur, 11s) * 1) ease-in-out infinite;
    animation-delay: -1.5s;
  }

  .orb-1 {
    top: -10%;
    right: -18%;
    animation: meshOrb1 calc(var(--mesh-base-dur, 11s) * 1.27) ease-in-out infinite;
    animation-delay: -4.2s;
  }

  .orb-2 {
    bottom: -14%;
    left: -16%;
    animation: meshOrb2 calc(var(--mesh-base-dur, 11s) * 1.49) ease-in-out infinite;
    animation-delay: -7.1s;
  }

  .orb-3 {
    bottom: -12%;
    right: -16%;
    animation: meshOrb3 calc(var(--mesh-base-dur, 11s) * 1.15) ease-in-out infinite;
    animation-delay: -2.8s;
  }

  @keyframes meshOrb0 {
    0%, 100% {
      transform: translate3d(0%, 0%, 0) scale(1);
    }
    33% {
      transform: translate3d(
        calc(38% * var(--mesh-spread, 1)),
        calc(26% * var(--mesh-spread, 1)),
        0
      ) scale(1.16);
    }
    66% {
      transform: translate3d(
        calc(10% * var(--mesh-spread, 1)),
        calc(44% * var(--mesh-spread, 1)),
        0
      ) scale(0.94);
    }
  }

  @keyframes meshOrb1 {
    0%, 100% {
      transform: translate3d(0%, 0%, 0) scale(1.04);
    }
    35% {
      transform: translate3d(
        calc(-36% * var(--mesh-spread, 1)),
        calc(34% * var(--mesh-spread, 1)),
        0
      ) scale(1.14);
    }
    70% {
      transform: translate3d(
        calc(-12% * var(--mesh-spread, 1)),
        calc(14% * var(--mesh-spread, 1)),
        0
      ) scale(0.92);
    }
  }

  @keyframes meshOrb2 {
    0%, 100% {
      transform: translate3d(0%, 0%, 0) scale(0.98);
    }
    38% {
      transform: translate3d(
        calc(34% * var(--mesh-spread, 1)),
        calc(-34% * var(--mesh-spread, 1)),
        0
      ) scale(1.18);
    }
    72% {
      transform: translate3d(
        calc(16% * var(--mesh-spread, 1)),
        calc(-12% * var(--mesh-spread, 1)),
        0
      ) scale(0.94);
    }
  }

  @keyframes meshOrb3 {
    0%, 100% {
      transform: translate3d(0%, 0%, 0) scale(1.02);
    }
    32% {
      transform: translate3d(
        calc(-38% * var(--mesh-spread, 1)),
        calc(-26% * var(--mesh-spread, 1)),
        0
      ) scale(1.12);
    }
    68% {
      transform: translate3d(
        calc(-14% * var(--mesh-spread, 1)),
        calc(-42% * var(--mesh-spread, 1)),
        0
      ) scale(0.96);
    }
  }

  .mesh-orbs.is-hidden .mesh-orb {
    animation-play-state: paused;
  }

  /* Under reduced-effects, skip the expensive container blur while keeping lightweight GPU orb motion. */
  :global(html.reduced-effects) .mesh-orbs {
    filter: saturate(var(--mesh-sat, 1.4));
  }

  @media (prefers-reduced-motion: reduce) {
    .mesh-orb {
      animation: none !important;
      transform: translate3d(0, 0, 0) !important;
    }
  }
</style>