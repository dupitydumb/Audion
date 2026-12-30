<script lang="ts">
  // Centralized marquee component with 3 trigger modes:
  // 1. hover (default): scrolls while pointer is over this element, eases back to start on leave
  // 2. external: parent controls start/stop via `active` prop
  // 3. always: scrolls continuously when overflowing (`pauseOnHover`: reset | freeze | none)

  import { onMount, onDestroy, tick as svelteTick } from "svelte";
  import { isWindowHidden, isBackgroundFrozen } from "$lib/stores/offstage";

  /** scroll speed in px/second */
  export let speed = 40;
  /** brief initial pause (ms) before scrolling starts so the start of the title is readable */
  export let pauseMs = 500;
  /** empty space (px) between the end of one copy and the start of the next */
  export let gap = 48;
  /** hover , external , always */
  export let trigger: "hover" | "external" | "always" = "hover";
  /** only used when trigger=external: parent controlled start/stop */
  export let active = false;
  /** only used when trigger=always: what a direct hover on it does */
  export let pauseOnHover: "reset" | "freeze" | "none" = "reset";
  /** optional key (e.g. track.id) to reset scroll position when content changes */
  export let resetKey: unknown = undefined;

  export let containerClass = "";
  export let contentClass = "";

  /** when true, smoothly ease offset back to 0 on exit instead of snapping */
  export let exitAnimation = true;

  let containerEl: HTMLDivElement;
  let copyEl: HTMLDivElement;
  let containerWidth = 0;
  let contentWidth = 0;
  let offset = 0;
  let localHovering = false;
  let rafId: number | null = null;
  let phase: "pause-start" | "scrolling" = "pause-start";
  let phaseStart = 0;
  let lastResetKey: unknown = resetKey;
  let lastActive = active;
  let frozenSince: number | null = null;
  let isReturning = false;
  let returnTimer: ReturnType<typeof setTimeout> | null = null;

  const RETURN_MS = 260;

  function prefersReducedMotion(): boolean {
    return typeof window !== "undefined" &&
      window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches;
  }

  function clearReturnTimer() {
    if (returnTimer !== null) {
      clearTimeout(returnTimer);
      returnTimer = null;
    }
  }

  $: loopDistance = contentWidth + gap;
  $: overflowing = contentWidth > containerWidth + 1;
  $: showEdgeFade = overflowing && offset > 1;

  $: if (resetKey !== lastResetKey) {
    lastResetKey = resetKey;
    clearReturnTimer();
    isReturning = false;
    resetAnimation();
    void svelteTick().then(() => {
      measure();
      if (trigger === "always" || (trigger === "external" && active)) {
        startLoop();
      }
    });
  }

  $: if (trigger === "external" && active !== lastActive) {
    lastActive = active;
    if (active) {
      clearReturnTimer();
      isReturning = false;
      measure();
      resetAnimation();
      startLoop();
    } else {
      easeBackOrSnap();
    }
  }

  function measure() {
    if (containerEl) containerWidth = containerEl.clientWidth;
    if (copyEl) contentWidth = copyEl.clientWidth;
  }

  function resetAnimation() {
    phase = "pause-start";
    offset = 0;
    phaseStart = 0;
    frozenSince = null;
  }

  let pauseDelayTimer: ReturnType<typeof setTimeout> | null = null;

  function clearPauseDelayTimer() {
    if (pauseDelayTimer !== null) {
      clearTimeout(pauseDelayTimer);
      pauseDelayTimer = null;
    }
  }

  function stopLoop() {
    clearPauseDelayTimer();
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
  }

  function startLoop() {
    if (prefersReducedMotion() || $isWindowHidden || $isBackgroundFrozen) return;
    if (rafId === null) {
      rafId = requestAnimationFrame(tick);
    }
  }

  function easeBackOrSnap() {
    stopLoop();
    clearReturnTimer();
    if (exitAnimation && overflowing && offset > 2) {
      isReturning = true;
      requestAnimationFrame(() => {
        offset = 0;
      });
      returnTimer = setTimeout(() => {
        returnTimer = null;
        isReturning = false;
        resetAnimation();
      }, RETURN_MS);
    } else {
      isReturning = false;
      resetAnimation();
    }
  }

  function tick(now: number) {
    if (!overflowing || prefersReducedMotion() || $isWindowHidden || $isBackgroundFrozen) {
      if (!overflowing || prefersReducedMotion()) {
        offset = 0;
        resetAnimation();
      }
      rafId = null;
      return;
    }

    const shouldFreeze =
      localHovering &&
      trigger === "always" &&
      pauseOnHover === "freeze";

    if (shouldFreeze) {
      if (frozenSince === null) frozenSince = now;
      rafId = requestAnimationFrame(tick);
      return;
    }

    if (frozenSince !== null) {
      phaseStart += now - frozenSince;
      frozenSince = null;
    }

    if (trigger === "always" && localHovering && pauseOnHover === "reset") {
      offset = 0;
      phase = "pause-start";
      phaseStart = now;
      rafId = requestAnimationFrame(tick);
      return;
    }

    if (phaseStart === 0) phaseStart = now;
    const elapsed = now - phaseStart;

    if (phase === "pause-start") {
      offset = 0;
      const remaining = pauseMs - elapsed;
      if (remaining <= 0) {
        phase = "scrolling";
        phaseStart = now;
      } else {
        // Sleep until pause finishes instead of spinning rAF at 60fps during idle pause
        rafId = null;
        clearPauseDelayTimer();
        pauseDelayTimer = setTimeout(() => {
          pauseDelayTimer = null;
          if (!overflowing || prefersReducedMotion() || $isWindowHidden || $isBackgroundFrozen) return;
          phase = "scrolling";
          phaseStart = performance.now();
          startLoop();
        }, remaining);
        return;
      }
    } else {
      const dist = (elapsed / 1000) * speed;
      offset = loopDistance > 0 ? dist % loopDistance : 0;
    }

    rafId = requestAnimationFrame(tick);
  }

  function handlePointerEnter(e: PointerEvent) {
    if (e.pointerType === "touch") return;
    localHovering = true;
    if (trigger === "hover") {
      clearReturnTimer();
      isReturning = false;
      measure();
      if (overflowing) {
        resetAnimation();
        startLoop();
      }
    }
  }

  function handlePointerLeave(e: PointerEvent) {
    if (e.pointerType === "touch") return;
    localHovering = false;
    if (trigger === "hover") {
      easeBackOrSnap();
    }
  }

  let resizeObserver: ResizeObserver | null = null;

  onMount(() => {
    if (typeof ResizeObserver !== "undefined") {
      resizeObserver = new ResizeObserver(() => {
        measure();
        if (overflowing && (trigger === "always" || (trigger === "external" && active))) {
          startLoop();
        }
      });
      if (containerEl) resizeObserver.observe(containerEl);
      if (copyEl) resizeObserver.observe(copyEl);
    }
    if (trigger === "always") {
      measure();
      requestAnimationFrame(() => {
        measure();
        requestAnimationFrame(measure);
      });
      startLoop();
    } else if (trigger === "external" && active) {
      measure();
      startLoop();
    }
  });

  $: if ($isWindowHidden || $isBackgroundFrozen) {
    stopLoop();
  } else if (overflowing && (trigger === "always" || (trigger === "external" && active))) {
    startLoop();
  }

  onDestroy(() => {
    stopLoop();
    clearReturnTimer();
    resizeObserver?.disconnect();
  });
</script>

<div
  class="marquee-viewport {containerClass}"
  class:edge-fade={showEdgeFade}
  role="presentation"
  bind:this={containerEl}
  on:pointerenter={handlePointerEnter}
  on:pointerleave={handlePointerLeave}
>
  <div
    class="marquee-track {contentClass}"
    class:is-returning={isReturning}
    style="transform: translate3d(-{offset}px, 0, 0)"
  >
    <div class="marquee-copy" bind:this={copyEl}>
      <slot />
    </div>
    {#if overflowing}
      <div class="marquee-gap" style="width: {gap}px"></div>
      <div class="marquee-copy" aria-hidden="true" inert>
        <slot />
      </div>
    {/if}
  </div>
</div>

<style>
  .marquee-viewport {
    overflow: hidden;
    min-width: 0;
    max-width: 100%;
  }

  .marquee-viewport.edge-fade {
    -webkit-mask-image: linear-gradient(
      to right,
      transparent 0%,
      black 10px,
      black calc(100% - 14px),
      transparent 100%
    );
    mask-image: linear-gradient(
      to right,
      transparent 0%,
      black 10px,
      black calc(100% - 14px),
      transparent 100%
    );
  }

  .marquee-track {
    display: inline-flex;
    align-items: baseline;
    width: max-content;
    white-space: nowrap;
    will-change: transform;
  }

  .marquee-track.is-returning {
    transition: transform 260ms cubic-bezier(0.16, 1, 0.3, 1);
  }

  .marquee-copy {
    display: inline-flex;
    align-items: baseline;
    white-space: nowrap;
    flex-shrink: 0;
  }

  .marquee-gap {
    flex-shrink: 0;
  }
</style>
