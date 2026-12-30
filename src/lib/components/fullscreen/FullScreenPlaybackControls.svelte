<script lang="ts">
  import { get } from "svelte/store";
  import { iconPopTransition } from "$lib/motion";
  import {
    progress,
    currentTime,
    duration,
    bufferedProgress,
    currentTrack,
    isStreaming,
    shuffle,
    repeat,
    isPlaying,
    isTrackLoading,
    volume,
    toggleShuffle,
    previousTrack,
    togglePlay,
    nextTrack,
    cycleRepeat,
    seek,
    setVolume,
  } from "$lib/stores/player";
  import Icon from "$lib/components/Icon.svelte";
  import { formatDuration } from "$lib/api/tauri";
  import { appSettings } from "$lib/stores/settings";

  export let part: "all" | "scrubber" | "controls" = "all";

  let isSeeking = false;
  let seekPos = 0;
  let seekStartSecs = 0;
  let isScrubberHovered = false;
  let hoverRatio = 0;

  $: displayProgress = isSeeking ? seekPos : $progress;
  $: displayCurrentTime = isSeeking ? seekPos * ($duration || 0) : $currentTime;
  $: displayHoverRatio = isSeeking ? seekPos : hoverRatio;
  $: hoverTime = displayHoverRatio * ($duration || 0);
  $: showScrubberTooltip = (isScrubberHovered || isSeeking) && ($duration > 0);

  function getPosFromPointer(e: PointerEvent | MouseEvent): number {
    const bar = e.currentTarget as HTMLDivElement;
    const rect = bar.getBoundingClientRect();
    if (rect.width <= 0) return 0;
    return Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
  }

  function handleSeekPointerDown(e: PointerEvent) {
    if (e.button !== 0) return; // primary button only
    if (!$currentTrack || !$duration || $duration <= 0) return;
    isSeeking = true;
    seekStartSecs = get(currentTime);
    try {
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    } catch {}
    seekPos = getPosFromPointer(e);
    hoverRatio = seekPos;
  }

  function handleSeekPointerMove(e: PointerEvent) {
    const pos = getPosFromPointer(e);
    hoverRatio = pos;
    if (isSeeking) {
      seekPos = pos;
    }
  }

  function handleSeekPointerUp(e: PointerEvent) {
    if (!isSeeking) return;
    isSeeking = false;
    try {
      (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
    } catch {}
    if (e.type === "pointerup" && $duration > 0) {
      const targetPos = seekPos;
      currentTime.set(targetPos * $duration);
      void seek(targetPos, seekStartSecs);
    }
  }

  let lastNonZeroVolume = 0.7;
  $: if ($volume >= 0.05) {
    lastNonZeroVolume = $volume;
  }

  function toggleMute() {
    if ($volume > 0) {
      if ($volume >= 0.05) {
        lastNonZeroVolume = $volume;
      }
      setVolume(0);
    } else {
      setVolume(lastNonZeroVolume >= 0.05 ? lastNonZeroVolume : 0.7);
    }
  }

  let isVolumeSeeking = false;

  function handleVolumePointerDown(e: PointerEvent) {
    if (e.button !== 0) return; // primary button only
    isVolumeSeeking = true;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    handleVolumePointerMove(e);
  }

  function handleVolumePointerMove(e: PointerEvent) {
    if (!isVolumeSeeking) return;
    const bar = e.currentTarget as HTMLDivElement;
    const rect = bar.getBoundingClientRect();
    const pos = (e.clientX - rect.left) / rect.width;
    setVolume(Math.max(0, Math.min(1, pos)));
  }

  function handleVolumePointerUp(e: PointerEvent) {
    if (isVolumeSeeking) {
      isVolumeSeeking = false;
      try {
        (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
      } catch {}
    }
  }

  const SEEK_STEP = 0.05;
  const VOLUME_STEP = 0.05;

  function handleSeekKeydown(e: KeyboardEvent) {
    const current = get(progress);
    if (e.key === "ArrowRight" || e.key === "ArrowUp") {
      e.preventDefault();
      seek(Math.min(1, current + SEEK_STEP));
    } else if (e.key === "ArrowLeft" || e.key === "ArrowDown") {
      e.preventDefault();
      seek(Math.max(0, current - SEEK_STEP));
    } else if (e.key === "Home") {
      e.preventDefault();
      seek(0);
    } else if (e.key === "End") {
      e.preventDefault();
      seek(1);
    }
  }

  function handleVolumeKeydown(e: KeyboardEvent) {
    const current = get(volume);
    if (e.key === "ArrowRight" || e.key === "ArrowUp") {
      e.preventDefault();
      setVolume(Math.min(1, current + VOLUME_STEP));
    } else if (e.key === "ArrowLeft" || e.key === "ArrowDown") {
      e.preventDefault();
      setVolume(Math.max(0, current - VOLUME_STEP));
    } else if (e.key === "Home") {
      e.preventDefault();
      setVolume(0);
    } else if (e.key === "End") {
      e.preventDefault();
      setVolume(1);
    }
  }
</script>

<div class="desktop-playback-area" class:part-only={part !== "all"}>
  {#if part === "all" || part === "scrubber"}
  <div class="desktop-progress-container">
    <div
      class="desktop-progress-bar"
      class:active-seeking={isSeeking}
      on:pointerdown={handleSeekPointerDown}
      on:pointermove={handleSeekPointerMove}
      on:pointerup={handleSeekPointerUp}
      on:pointercancel={handleSeekPointerUp}
      on:pointerenter={() => (isScrubberHovered = true)}
      on:pointerleave={() => (isScrubberHovered = false)}
      on:keydown={handleSeekKeydown}
      role="slider"
      aria-label="Seek track"
      aria-valuenow={Math.round(displayProgress * 100)}
      aria-valuemin="0"
      aria-valuemax="100"
      tabindex="0"
    >
      {#if showScrubberTooltip}
        <div
          class="scrubber-tooltip"
          style="left: clamp(28px, {displayHoverRatio * 100}%, calc(100% - 28px));"
        >
          {formatDuration(hoverTime)}
        </div>
      {/if}
      <div class="progress-track" class:loading={$isTrackLoading}>
        {#if $bufferedProgress > 0 && (($currentTrack && isStreaming($currentTrack)) || $bufferedProgress < 1)}
          <div
            class="progress-buffered"
            style="transform: scaleX({Math.min(1, Math.max(0, $bufferedProgress))})"
          ></div>
        {/if}
        <div
          class="progress-fill"
          style="transform: scaleX({Math.min(1, Math.max(0, displayProgress))})"
        >
          {#if $isPlaying}<div class="progress-shimmer"></div>{/if}
        </div>
        {#if $duration > 15 && $appSettings?.crossfadeSeconds > 0}
          {@const automixPct = Math.min(30, ($appSettings.crossfadeSeconds / $duration) * 100)}
          <div
            class="automix-cue-zone"
            style="width: {automixPct}%;"
            title="Automix Handoff Zone ({$appSettings.crossfadeSeconds}s)"
          ></div>
        {/if}
      </div>
      <div
        class="progress-thumb-rail"
        style="transform: translate3d({Math.min(1, Math.max(0, displayProgress)) * 100}%, 0, 0)"
      >
        <div class="progress-thumb-dot"></div>
      </div>
    </div>
    <div class="time-row">
      <span>{formatDuration(displayCurrentTime)}</span>
      <span>{formatDuration($duration)}</span>
    </div>
  </div>
  {/if}

  {#if part === "all" || part === "controls"}
  <div class="desktop-controls">
    <button
      class="control-btn"
      class:track-active={$shuffle}
      on:click={toggleShuffle}
      title="Shuffle"
      aria-label="Shuffle"
    >
      {#key $shuffle}
        <span class="icon-pop" in:iconPopTransition>
          <Icon name="shuffle" size={18} />
        </span>
      {/key}
    </button>
    <button
      class="control-btn secondary"
      on:click={previousTrack}
      title="Previous"
      aria-label="Previous"
    >
      <Icon name="skip-back" size={22} fill="currentColor" />
    </button>
    <button
      class="control-btn play-pause-main"
      on:click={togglePlay}
      title={$isPlaying ? "Pause" : "Play"}
      aria-label={$isPlaying ? "Pause" : "Play"}
    >
      <Icon name={$isPlaying ? "pause" : "play"} size={32} fill="currentColor" />
    </button>
    <button
      class="control-btn secondary"
      on:click={nextTrack}
      title="Next"
      aria-label="Next"
    >
      <Icon name="skip-forward" size={22} fill="currentColor" />
    </button>
    <button
      class="control-btn"
      class:track-active={$repeat !== "none"}
      on:click={cycleRepeat}
      title="Repeat"
      aria-label="Repeat"
    >
      {#key $repeat}
        <span class="icon-pop" in:iconPopTransition>
          <Icon name={$repeat === "one" ? "repeat-1" : "repeat"} size={18} />
        </span>
      {/key}
    </button>
  </div>

  <div class="desktop-volume-row">
    <button
      class="volume-mute-btn"
      on:click={toggleMute}
      title={$volume > 0 ? "Mute" : "Unmute"}
      aria-label={$volume > 0 ? "Mute" : "Unmute"}
    >
      <Icon
        name={$volume === 0 ? "volume-x" : $volume < 0.5 ? "volume-1" : "volume-2"}
        size={18}
        className="volume-icon"
      />
    </button>
    <div
      class="volume-bar"
      on:pointerdown={handleVolumePointerDown}
      on:pointermove={handleVolumePointerMove}
      on:pointerup={handleVolumePointerUp}
      on:pointercancel={handleVolumePointerUp}
      on:keydown={handleVolumeKeydown}
      role="slider"
      aria-label="Volume"
      aria-valuenow={Math.round($volume * 100)}
      aria-valuemin="0"
      aria-valuemax="100"
      tabindex="0"
    >
      <div class="volume-track">
        <div class="volume-fill" style="width: {$volume * 100}%"></div>
      </div>
      <div class="volume-thumb" style="left: {$volume * 100}%"></div>
    </div>
  </div>
  {/if}
</div>

<style>
  .desktop-playback-area {
    display: flex;
    flex-direction: column;
    width: 100%;
  }

  .desktop-progress-container {
    margin-bottom: 1rem;
    width: 100%;
  }

  .desktop-progress-bar {
    width: 100%;
    height: 24px;
    display: flex;
    align-items: center;
    position: relative;
    cursor: pointer;
    touch-action: none;
    margin-bottom: 0.4rem;
  }

  .scrubber-tooltip {
    position: absolute;
    bottom: calc(100% + 6px);
    transform: translateX(-50%);
    background: var(--bg-elevated, rgba(24, 24, 24, 0.95));
    color: var(--text-primary, #ffffff);
    border: 1px solid var(--border-color, rgba(255, 255, 255, 0.12));
    padding: 3px 8px;
    border-radius: var(--radius-sm, 6px);
    font-size: 0.72rem;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    pointer-events: none;
    white-space: nowrap;
    box-shadow: var(--shadow-md, 0 4px 12px rgba(0, 0, 0, 0.35));
    z-index: 10;
  }

  .progress-track {
    width: 100%;
    height: 4px;
    background: var(--fs-surface-hover, rgba(255, 255, 255, 0.2));
    overflow: hidden;
    border-radius: 9999px;
    position: relative;
    transition: height 180ms cubic-bezier(0.2, 0.8, 0.2, 1);
  }

  .automix-cue-zone {
    position: absolute;
    right: 0;
    top: 0;
    bottom: 0;
    background: linear-gradient(to right, transparent, color-mix(in srgb, var(--accent-primary) 42%, transparent));
    border-left: 1.5px solid color-mix(in srgb, var(--accent-primary) 80%, #ffffff);
    pointer-events: none;
    border-radius: 0 9999px 9999px 0;
  }

  .desktop-progress-bar:hover .progress-track,
  .desktop-progress-bar.active-seeking .progress-track {
    height: 8px;
  }

  .progress-buffered {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    width: 100%;
    transform-origin: left center;
    background: color-mix(in srgb, var(--fs-text, var(--text-primary, #ffffff)) 28%, transparent);
    border-radius: 9999px;
    pointer-events: none;
    transition: transform 180ms linear;
  }

  .progress-track.loading::after {
    content: "";
    position: absolute;
    inset: 0;
    background: linear-gradient(
      90deg,
      transparent 0%,
      color-mix(in srgb, var(--accent-primary) 65%, transparent) 50%,
      transparent 100%
    );
    animation: fs-desktop-loading-shimmer 1.15s ease-in-out infinite;
  }

  .progress-fill {
    width: 100%;
    height: 100%;
    transform-origin: left center;
    background: var(--fs-text, rgba(255, 255, 255, 0.94));
    border-radius: 9999px;
    position: relative;
    overflow: hidden;
    transition: transform 100ms linear;
  }

  .desktop-progress-bar.active-seeking .progress-fill {
    transition: none;
  }

  .progress-shimmer {
    position: absolute;
    inset: 0;
    background: linear-gradient(
      90deg,
      transparent 0%,
      rgba(255, 255, 255, 0.28) 50%,
      transparent 100%
    );
    will-change: transform;
    contain: strict;
    animation: fs-desktop-shimmer-sheen 3.2s infinite linear;
  }

  @keyframes fs-desktop-shimmer-sheen {
    0% {
      transform: translate3d(-100%, 0, 0);
    }
    100% {
      transform: translate3d(100%, 0, 0);
    }
  }

  @keyframes fs-desktop-loading-shimmer {
    0% {
      transform: translateX(-100%);
    }
    100% {
      transform: translateX(100%);
    }
  }

  .progress-thumb-rail {
    position: absolute;
    inset: 0;
    pointer-events: none;
    will-change: transform;
  }

  .desktop-progress-bar:not(.active-seeking) .progress-thumb-rail {
    transition: transform 100ms linear;
  }

  .progress-thumb-dot {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--fs-text, #ffffff);
    position: absolute;
    left: 0;
    top: 50%;
    transform: translate(-50%, -50%) scale(0.92);
    pointer-events: none;
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.45);
    transition: transform 180ms var(--ease-spring-snappy, cubic-bezier(0.34, 1.56, 0.64, 1)),
                box-shadow 180ms ease;
  }

  .desktop-progress-bar:hover .progress-thumb-dot,
  .desktop-progress-bar.active-seeking .progress-thumb-dot {
    box-shadow: 0 2px 12px rgba(0, 0, 0, 0.55), 0 0 0 4px rgba(255, 255, 255, 0.16);
    transform: translate(-50%, -50%) scale(1.25);
  }

  .time-row {
    display: flex;
    justify-content: space-between;
    font-size: 0.8rem;
    color: var(--fs-text-subdued, rgba(255, 255, 255, 0.45));
    font-weight: 600;
    letter-spacing: 0.05em;
  }

  .desktop-controls {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 28px;
    margin-bottom: 0.6rem;
  }

  .control-btn {
    background: none;
    border: none;
    color: var(--fs-text-subdued, rgba(255, 255, 255, 0.45));
    cursor: pointer;
    transition: transform 150ms var(--ease-spring-snappy), opacity 150ms ease, color 0.2s;
    display: flex;
    align-items: center;
    justify-content: center;
    position: relative;
    width: 44px;
    height: 44px;
  }

  .control-btn:hover {
    color: var(--fs-text, #ffffff);
    transform: scale(1.1);
  }

  .control-btn:active {
    transform: scale(0.88);
    opacity: 0.78;
  }

  .icon-pop {
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .control-btn.secondary {
    color: var(--fs-text-muted, rgba(255, 255, 255, 0.75));
  }

  .control-btn.play-pause-main {
    width: 56px;
    height: 56px;
    background: var(--fs-text, #ffffff);
    color: #000000;
    border-radius: 50%;
  }

  .control-btn.play-pause-main:hover {
    transform: scale(1.08);
  }

  .control-btn.play-pause-main:active {
    transform: scale(0.92);
    opacity: 0.9;
  }

  .control-btn.track-active {
    color: var(--fs-text, #ffffff);
  }

  .control-btn.track-active::after {
    content: "";
    position: absolute;
    bottom: 4px;
    left: 50%;
    transform: translateX(-50%);
    width: 4px;
    height: 4px;
    border-radius: 50%;
    background: var(--fs-text, #ffffff);
  }


  .desktop-volume-row {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    width: 100%;
    max-width: 280px;
    margin: 0.5rem auto 0;
    opacity: 0.72;
    transition: opacity 0.25s ease;
  }

  .desktop-volume-row:hover {
    opacity: 1;
  }

  :global(.volume-icon),
  .volume-mute-btn :global(svg) {
    color: var(--fs-text-muted, rgba(255, 255, 255, 0.7));
    flex-shrink: 0;
  }

  .volume-mute-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    background: none;
    border: none;
    padding: 0;
    min-width: 36px;
    min-height: 36px;
    flex-shrink: 0;
    cursor: pointer;
  }

  /* same as the main playerbar's volume-bar */
  .volume-bar {
    flex: 1;
    height: 24px;
    display: flex;
    align-items: center;
    position: relative;
    cursor: pointer;
    touch-action: none;
  }

  .volume-track {
    width: 100%;
    height: 4px;
    background-color: var(--fs-surface, rgba(255, 255, 255, 0.18));
    border-radius: 9999px;
    overflow: hidden;
  }

  .volume-fill {
    height: 100%;
    background-color: var(--fs-text, #ffffff);
    border-radius: 1.5px;
  }

  .volume-thumb {
    position: absolute;
    width: 12px;
    height: 12px;
    background-color: var(--fs-text, #ffffff);
    border-radius: 50%;
    transform: translateX(-50%) scale(0);
    transition: transform 0.2s;
    top: 50%;
    margin-top: -6px;
  }

  .volume-bar:hover .volume-thumb {
    transform: translateX(-50%) scale(1);
  }
</style>