<script lang="ts">
    import { isMobilePlatform } from "$lib/stores/mobile";
  import { onMount, onDestroy } from "svelte";
  import { meshColors } from "$lib/stores/palette";
  import { meshSettings } from "$lib/stores/meshSettings";
  import { isPlaying } from "$lib/stores/player";
  import { isWindowHidden } from "$lib/stores/offstage";

  export let lite = false; // pass true for reduced-effects / low-power path

  let canvas: HTMLCanvasElement;
  let worker: Worker;
  let unsubColors: () => void;
  let unsubSettings: () => void;
  let unsubPlaying: () => void;
  let initialized = false;
  let fallbackTriggered = false;

  $: effectiveLite = lite || fallbackTriggered;

  onMount(() => {
    if (effectiveLite) return; // skip worker/canvas entirely on lite path

    if (
      !canvas ||
      typeof canvas.transferControlToOffscreen !== "function" ||
      typeof Worker === "undefined"
    ) {
      fallbackTriggered = true;
      return;
    }

    try {
      worker = new Worker(new URL("./mesh-worker.ts", import.meta.url), {
        type: "module",
      });

      const offscreen = canvas.transferControlToOffscreen();
      const s = $meshSettings;
      worker.postMessage(
        {
          type: "init",
          maxFps: $isMobilePlatform ? (lite ? 12 : 15) : 20,
          canvas: offscreen,
          colors: $meshColors,
          speed: s.speed,
          quality: s.quality,
          enabled: s.enabled,
          spread: s.spread,
          sharpness: s.sharpness,
        },
        [offscreen],
      );
      initialized = true;
    } catch {
      worker?.terminate();
      fallbackTriggered = true;
      return;
    }

    unsubColors = meshColors.subscribe((colors) => {
      worker.postMessage({ type: "colors", colors });
    });

    unsubSettings = meshSettings.subscribe((settings) => {
      if (!initialized) return;
      worker.postMessage({
        type: "settings",
        speed: settings.speed,
        quality: settings.quality,
        enabled: settings.enabled,
        spread: settings.spread,
        sharpness: settings.sharpness,
      });
    });

    unsubPlaying = isPlaying.subscribe((playing) => {
      if (!initialized) return;
      worker.postMessage({ type: "playback", playing });
    });

    handleVisibility = () => {
      if (!initialized || !worker) return;
      worker.postMessage({ type: "visibility", visible: !document.hidden && !$isWindowHidden });
    };
    document.addEventListener("visibilitychange", handleVisibility);
    unsubHidden = isWindowHidden.subscribe(() => {
      handleVisibility?.();
    });
  });

  let handleVisibility: (() => void) | null = null;
  let unsubHidden: (() => void) | null = null;

  onDestroy(() => {
    if (handleVisibility) {
      document.removeEventListener("visibilitychange", handleVisibility);
    }
    unsubHidden?.();
    unsubColors?.();
    unsubSettings?.();
    unsubPlaying?.();
    worker?.terminate();
  });

  // Lite / fallback mode: static gradient driven by CSS custom properties
  $: liteStyle = effectiveLite
    ? `--c0:${$meshColors[0]};--c1:${$meshColors[1]};--c2:${$meshColors[2]};--c3:${$meshColors[3]}`
    : "";

  $: effectiveBlur = $isMobilePlatform
    ? Math.min($meshSettings.blur, 32)
    : Math.min($meshSettings.blur, 60);

  $: canvasStyle = $meshSettings.enabled
    ? `filter: blur(${effectiveBlur}px) saturate(${$meshSettings.saturation}); opacity: ${$meshSettings.opacity};`
    : `opacity: 0;`;
</script>

{#if effectiveLite}
  {#if $meshSettings.enabled}
    <div class="mesh-fallback" class:paused={!$isPlaying} style={liteStyle}></div>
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
  }

  .mesh-fallback {
    position: absolute;
    inset: -15%;
    width: 130%;
    height: 130%;
    opacity: 0.45;
    transition: background 0.6s ease;
    animation: meshSway 18s ease-in-out infinite alternate;
    will-change: transform;
    background:
      radial-gradient(circle at 20% 25%, var(--c0, #0a0a0a) 0%, transparent 60%),
      radial-gradient(circle at 80% 25%, var(--c1, #0a0a0a) 0%, transparent 60%),
      radial-gradient(circle at 20% 80%, var(--c2, #0a0a0a) 0%, transparent 60%),
      radial-gradient(circle at 80% 80%, var(--c3, #0a0a0a) 0%, transparent 60%),
      #0a0a0a;
  }

  .mesh-fallback.paused {
    animation-play-state: paused;
  }

  :global(html.reduced-effects) .mesh-fallback {
    animation: none !important;
    inset: 0;
    width: 100%;
    height: 100%;
  }

  @media (prefers-reduced-motion: reduce) {
    .mesh-fallback {
      animation: none !important;
      inset: 0;
      width: 100%;
      height: 100%;
    }
  }
</style>