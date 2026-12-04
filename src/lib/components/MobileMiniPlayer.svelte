<script lang="ts">
  import { _ } from "svelte-i18n";
  import { get } from "svelte/store";
  import { fly } from "svelte/transition";
  import { artCrossfadeIn, artCrossfadeOut, isReducedMotion } from "$lib/motion";
  import ArtistLinks from "$lib/components/ArtistLinks.svelte";
  import { goToArtistDetail } from "$lib/stores/view";
  import {
    currentTrack,
    isPlaying,
    isTrackLoading,
    togglePlay,
    nextTrack,
    previousTrack,
    progress,
    currentTime,
    duration,
    bufferedProgress,
    seek,
    volume,
    setVolume,
    isStreaming,
  } from "$lib/stores/player";
  import { likedTrackIds, toggleLike } from "$lib/stores/liked";
  import { openFullScreen } from "$lib/stores/ui";
  import { isWideMobile, isTV } from "$lib/stores/mobile";
  import { formatDuration, getAlbum } from "$lib/api/tauri";
  import { resolveTrackCover } from "$lib/stores/library";
  import { customArtworks } from "$lib/stores/customArtwork";
  import Icon from "$lib/components/Icon.svelte";

  let albumArt: string | null = null;
  let imageLoadFailed = false;

  $: isCurrentLiked = $currentTrack
    ? $likedTrackIds.has($currentTrack.id)
    : false;

  $: isLive = $currentTrack
    ? $currentTrack.source_type === "radio" ||
      (isStreaming($currentTrack) &&
        (!$currentTrack.duration || $currentTrack.duration === 0) &&
        (!$duration || $duration === 0 || !isFinite($duration)))
    : false;

  $: if ($currentTrack) {
    loadTrackCover($currentTrack, $customArtworks);
  } else {
    albumArt = null;
    imageLoadFailed = false;
  }

  async function loadTrackCover(track: any, _customs?: unknown) {
    imageLoadFailed = false;

    try {
      let src = resolveTrackCover(track);
      // album art not cached yet => fetch the album and retry
      if (!src && track.album_id) {
        const album = await getAlbum(track.album_id);
        if ($currentTrack?.id !== track.id) return;
        src = resolveTrackCover(track, album);
      }
      albumArt = src;
    } catch (err) {
      console.error("Failed to load album cover in MobileMiniPlayer:", err);
      albumArt = null;
    }
  }

  function handleOpenPlayer() {
    openFullScreen();
  }

  function handleLike(e: Event) {
    e.stopPropagation();
    if ($currentTrack) {
      toggleLike($currentTrack.id);
    }
  }

  function handlePlayPause(e: Event) {
    e.stopPropagation();
    togglePlay();
  }

  function handlePrevious(e: Event) {
    e.stopPropagation();
    previousTrack();
  }

  function handleNext(e: Event) {
    e.stopPropagation();
    nextTrack();
  }

  // Wide-layout seekable progress bar state
  let seekBarElement: HTMLDivElement;
  let isSeeking = false;
  let isDraggingSeek = false;
  let seekStartSecs = 0;
  let seekPos = 0;

  $: displayProgress = isSeeking ? seekPos : $progress;
  $: displayCurrentTime = isSeeking ? seekPos * ($duration || 0) : $currentTime;

  function updateSeekFromClientX(clientX: number) {
    if (!seekBarElement) return;
    const rect = seekBarElement.getBoundingClientRect();
    if (rect.width <= 0) return;
    seekPos = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
  }

  function handleSeekStart(e: PointerEvent) {
    e.stopPropagation();
    if (!seekBarElement || isLive) return;
    if (!$currentTrack || !$duration || $duration <= 0) return;
    if (isDraggingSeek) return;
    isSeeking = true;
    isDraggingSeek = true;
    seekStartSecs = get(currentTime);
    try {
      (e.currentTarget as HTMLElement)?.setPointerCapture(e.pointerId);
    } catch {}
    updateSeekFromClientX(e.clientX);
  }

  function handleSeekMove(e: PointerEvent) {
    if (!isDraggingSeek) return;
    updateSeekFromClientX(e.clientX);
  }

  async function handleSeekEnd(e?: PointerEvent) {
    if (!isDraggingSeek) return;
    if (e) {
      try {
        (e.currentTarget as HTMLElement)?.releasePointerCapture(e.pointerId);
      } catch {}
    }
    isDraggingSeek = false;
    const targetPos = seekPos;
    const startSecs = seekStartSecs;
    currentTime.set(targetPos * $duration);
    try {
      await seek(targetPos, startSecs);
    } finally {
      isSeeking = false;
    }
  }

  function handleSeekKey(e: KeyboardEvent) {
    if (!$currentTrack || !$duration || $duration <= 0 || isLive) return;
    if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
      e.preventDefault();
      e.stopPropagation();
      const step = 5 / $duration;
      const base = isSeeking ? seekPos : get(progress);
      const nextPos = Math.max(
        0,
        Math.min(1, base + (e.key === "ArrowRight" ? step : -step))
      );
      seek(nextPos);
    }
  }

  // Wide-layout volume & mute state
  let volumeBarElement: HTMLDivElement;
  let isVolumeChanging = false;
  let lastNonZeroVolume = 0.7;

  $: if ($volume >= 0.05) {
    lastNonZeroVolume = $volume;
  }

  function toggleMute(e: Event) {
    e.stopPropagation();
    if ($volume > 0) {
      if ($volume >= 0.05) {
        lastNonZeroVolume = $volume;
      }
      setVolume(0);
    } else {
      setVolume(lastNonZeroVolume >= 0.05 ? lastNonZeroVolume : 0.7);
    }
  }

  function updateVolumeFromClientX(clientX: number) {
    if (!volumeBarElement) return;
    const rect = volumeBarElement.getBoundingClientRect();
    if (rect.width <= 0) return;
    const pos = (clientX - rect.left) / rect.width;
    setVolume(Math.max(0, Math.min(1, pos)));
  }

  function handleVolumeStart(e: PointerEvent) {
    e.stopPropagation();
    if (isVolumeChanging) return;
    isVolumeChanging = true;
    try {
      (e.currentTarget as HTMLElement)?.setPointerCapture(e.pointerId);
    } catch {}
    updateVolumeFromClientX(e.clientX);
  }

  function handleVolumeMove(e: PointerEvent) {
    if (!isVolumeChanging) return;
    updateVolumeFromClientX(e.clientX);
  }

  function handleVolumeEnd(e?: PointerEvent) {
    if (!isVolumeChanging) return;
    if (e) {
      try {
        (e.currentTarget as HTMLElement)?.releasePointerCapture(e.pointerId);
      } catch {}
    }
    isVolumeChanging = false;
  }

  function handleVolumeKey(e: KeyboardEvent) {
    const step = 0.05;
    if (e.key === "ArrowRight" || e.key === "ArrowUp") {
      e.preventDefault();
      e.stopPropagation();
      setVolume(Math.min(1, $volume + step));
    } else if (e.key === "ArrowLeft" || e.key === "ArrowDown") {
      e.preventDefault();
      e.stopPropagation();
      setVolume(Math.max(0, $volume - step));
    }
  }

  // Touch gesture tracking (Swipe up to expand, swipe left/right to skip)
  let touchStartX = 0;
  let touchStartY = 0;
  let touchStartTime = 0;
  let dragX = 0;
  let dragY = 0;
  let rawDx = 0;
  let rawDy = 0;
  let isDragging = false;
  let swipeAxis: "x" | "y" | null = null;

  function handleTouchStart(e: TouchEvent) {
    if (e.touches.length !== 1) return;
    touchStartX = e.touches[0].clientX;
    touchStartY = e.touches[0].clientY;
    touchStartTime = Date.now();
    dragX = 0;
    dragY = 0;
    rawDx = 0;
    rawDy = 0;
    swipeAxis = null;
    isDragging = true;
  }

  let dragRafId: number | null = null;
  let pendingDragX = 0;
  let pendingDragY = 0;

  function cancelDragRaf() {
    if (dragRafId !== null) {
      cancelAnimationFrame(dragRafId);
      dragRafId = null;
    }
  }

  function scheduleDragUpdate(nextX: number, nextY: number) {
    pendingDragX = nextX;
    pendingDragY = nextY;
    if (dragRafId !== null) return;
    dragRafId = requestAnimationFrame(() => {
      dragRafId = null;
      if (!isDragging) return;
      dragX = pendingDragX;
      dragY = pendingDragY;
    });
  }

  function handleTouchMove(e: TouchEvent) {
    if (!isDragging || e.touches.length !== 1) return;
    const currentX = e.touches[0].clientX;
    const currentY = e.touches[0].clientY;
    const dx = currentX - touchStartX;
    const dy = currentY - touchStartY;

    if (swipeAxis === null) {
      if (Math.abs(dx) < 6 && Math.abs(dy) < 6) return;
      swipeAxis = Math.abs(dx) > Math.abs(dy) ? "x" : "y";
    }

    rawDx = dx;
    rawDy = dy;

    if (swipeAxis === "x") {
      // Visual horizontal drag feedback with soft damping
      scheduleDragUpdate(Math.max(-120, Math.min(120, dx * 0.55)), 0);
    } else {
      // Upwards pull only
      scheduleDragUpdate(0, Math.min(0, dy * 0.35));
    }
  }

  function handleTouchEnd() {
    if (!isDragging) return;
    cancelDragRaf();
    isDragging = false;
    const elapsed = Date.now() - touchStartTime;
    const finalDx = rawDx;
    const finalDy = rawDy;
    const axis = swipeAxis;
    dragX = 0;
    dragY = 0;
    rawDx = 0;
    rawDy = 0;
    swipeAxis = null;

    // Swipe Up => Expand full player
    if (axis === "y" && (finalDy < -40 || (finalDy < -25 && elapsed < 250))) {
      handleOpenPlayer();
      return;
    }

    // Horizontal Swipe => Next / Previous track
    if (axis === "x" && Math.abs(finalDx) > 50 && Math.abs(finalDx) > Math.abs(finalDy)) {
      if (finalDx < 0) {
        nextTrack();
      } else {
        previousTrack();
      }
    }
  }

  function handleTouchCancel() {
    cancelDragRaf();
    isDragging = false;
    dragX = 0;
    dragY = 0;
    rawDx = 0;
    rawDy = 0;
    swipeAxis = null;
  }
</script>

{#if $currentTrack}
  <div
    class="mobile-mini-player"
    class:dragging={isDragging}
    on:click={handleOpenPlayer}
    on:touchstart={handleTouchStart}
    on:touchmove={handleTouchMove}
    on:touchend={handleTouchEnd}
    on:touchcancel={handleTouchCancel}
    on:keydown={(e) => {
      if (e.target !== e.currentTarget) return;
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        handleOpenPlayer();
      }
    }}
    style={dragX !== 0 || dragY !== 0 ? `transform: translate3d(${dragX}px, ${dragY}px, 0);${swipeAxis === 'x' ? ` opacity: ${Math.max(0.55, 1 - Math.abs(dragX) / 220)};` : ''}` : ""}
    role="button"
    tabindex="0"
    aria-label={$_('player.openFullPlayer')}
    transition:fly={{ y: 50, duration: isReducedMotion() ? 0 : 250 }}
  >
    <!-- Display-only 2px hairline progress indicator at the top -->
    <div class="mini-progress-bar" class:loading={$isTrackLoading} aria-hidden="true">
      {#if isLive}
        <div class="mini-progress-fill live"></div>
      {:else}
        {#if $bufferedProgress > 0 && (($currentTrack && isStreaming($currentTrack)) || $bufferedProgress < 1)}
          <div
            class="mini-progress-buffered"
            style="width: {Math.min(100, Math.max(0, $bufferedProgress * 100))}%"
          ></div>
        {/if}
        <div class="mini-progress-fill" style="width: {$progress * 100}%"></div>
      {/if}
    </div>

    <div class="mini-player-content">
      <div class="track-info-group">
        <div class="mini-cover">
          {#key $currentTrack?.id}
            <div class="mini-cover-inner" in:artCrossfadeIn out:artCrossfadeOut>
              {#if albumArt && !imageLoadFailed}
                <img
                  src={albumArt}
                  alt="Cover art"
                  on:error={() => (imageLoadFailed = true)}
                />
              {:else}
                <div class="cover-placeholder">
                  <Icon name="music" size={16} />
                </div>
              {/if}
            </div>
          {/key}
        </div>
        <div class="track-text">
          <div class="track-title-row">
            <span class="track-title truncate">{$currentTrack.title || $_('player.unknownTitle')}</span>
            {#if isLive}
              <span class="live-badge">{$_('player.live')}</span>
            {/if}
          </div>
          {#if $isWideMobile || $isTV}
            <ArtistLinks
              artist={$currentTrack.artist}
              artists={$currentTrack.artists}
              compact
              tapMenu
              chipClass="track-artist truncate"
              on:select={(e) => goToArtistDetail(e.detail)}
            />
          {:else}
            <span class="track-artist truncate">{$currentTrack.artist || $_('player.unknownArtist')}</span>
          {/if}
        </div>
      </div>

      <div class="mini-controls">
        <button
          type="button"
          class="control-btn prev-btn"
          on:click={handlePrevious}
          aria-label={$_('player.previous')}
        >
          <Icon name="skip-back" size={20} />
        </button>

        <button
          type="button"
          class="control-btn like-btn"
          class:liked={isCurrentLiked}
          on:click={handleLike}
          aria-label={isCurrentLiked ? $_('player.removeFromLiked') : $_('player.addToLiked')}
        >
          <Icon name={isCurrentLiked ? "heart-filled" : "heart"} size={19} />
        </button>

        <button
          type="button"
          class="control-btn play-pause-btn"
          class:loading={$isTrackLoading}
          on:click={handlePlayPause}
          aria-label={$isPlaying ? $_('common.pause') : $_('common.play')}
          aria-busy={$isTrackLoading}
        >
          {#if $isTrackLoading}
            <span class="mini-play-spinner" aria-hidden="true"></span>
          {:else if $isPlaying}
            <Icon name="pause" size={20} />
          {:else}
            <Icon name="play" size={20} />
          {/if}
        </button>

        <button
          type="button"
          class="control-btn next-btn"
          on:click={handleNext}
          aria-label={$_('player.next')}
        >
          <Icon name="skip-forward" size={20} />
        </button>
      </div>

      <div
        class="wide-player-right"
        on:click|stopPropagation
        on:touchstart|stopPropagation
        role="presentation"
      >
        <div class="wide-progress-group">
          {#if isLive}
            <span class="live-badge">{$_('player.live')}</span>
            <div class="wide-slider-track">
              <div class="wide-slider-fill live"></div>
            </div>
            <span class="wide-time">{formatDuration($currentTime)}</span>
          {:else}
            <span class="wide-time">{formatDuration(displayCurrentTime)}</span>
            <div
              class="wide-slider wide-seek-bar"
              class:dragging={isSeeking}
              bind:this={seekBarElement}
              on:click|stopPropagation
              on:touchstart|stopPropagation
              on:pointerdown={handleSeekStart}
              on:pointermove={handleSeekMove}
              on:pointerup={handleSeekEnd}
              on:pointercancel={handleSeekEnd}
              on:keydown={handleSeekKey}
              role="slider"
              aria-label={$_('player.seek')}
              aria-valuenow={Math.round(displayProgress * 100)}
              aria-valuemin="0"
              aria-valuemax="100"
              tabindex="0"
            >
              <div class="wide-slider-track">
                <div
                  class="wide-slider-fill"
                  style="width: {displayProgress * 100}%"
                ></div>
              </div>
              <div
                class="wide-slider-thumb"
                style="left: {displayProgress * 100}%"
              ></div>
            </div>
            <span class="wide-time">{formatDuration($duration)}</span>
          {/if}
        </div>

        <div class="wide-volume-group">
          <button
            type="button"
            class="control-btn mute-btn"
            on:click={toggleMute}
            aria-label={$volume > 0 ? $_('player.mute') : $_('player.unmute')}
            title={$volume > 0 ? $_('player.mute') : $_('player.unmute')}
          >
            <Icon name={$volume === 0 ? "volume-x" : $volume < 0.5 ? "volume-1" : "volume-2"} size={20} />
          </button>
          <div
            class="wide-slider wide-volume-bar"
            class:dragging={isVolumeChanging}
            bind:this={volumeBarElement}
            on:click|stopPropagation
            on:touchstart|stopPropagation
            on:pointerdown={handleVolumeStart}
            on:pointermove={handleVolumeMove}
            on:pointerup={handleVolumeEnd}
            on:pointercancel={handleVolumeEnd}
            on:keydown={handleVolumeKey}
            role="slider"
            aria-label="Volume"
            aria-valuenow={Math.round($volume * 100)}
            aria-valuemin="0"
            aria-valuemax="100"
            tabindex="0"
          >
            <div class="wide-slider-track">
              <div
                class="wide-slider-fill"
                style="width: {$volume * 100}%"
              ></div>
            </div>
            <div
              class="wide-slider-thumb"
              style="left: {$volume * 100}%"
            ></div>
          </div>
        </div>
      </div>
    </div>
  </div>
{/if}

<style>
  .mobile-mini-player {
    position: fixed;
    bottom: calc(var(--mobile-nav-height, 64px) + var(--mobile-mini-player-gap, 8px) + var(--safe-area-bottom, 0px));
    left: calc(var(--spacing-sm) + var(--tv-overscan-x, var(--safe-area-left, 0px)));
    right: calc(var(--spacing-sm) + var(--tv-overscan-x, var(--safe-area-right, 0px)));
    height: var(--mobile-mini-player-height, 64px);
    background: color-mix(in srgb, var(--player-bg, var(--bg-elevated)) 88%, transparent);
    color: var(--player-text, var(--text-on-player, var(--text-primary)));
    backdrop-filter: blur(28px) saturate(190%);
    -webkit-backdrop-filter: blur(28px) saturate(190%);
    border: 1px solid var(--border-subtle, color-mix(in srgb, var(--text-primary) 10%, transparent));
    border-radius: var(--radius-lg, 14px);
    box-shadow: var(--shadow-lg);
    z-index: var(--z-mini-player, 900);
    overflow: hidden;
    display: flex;
    flex-direction: column;
    justify-content: center;
    transition: background-color var(--transition-normal), transform 0.32s var(--ease-spring-smooth, cubic-bezier(0.16, 1, 0.3, 1));
    cursor: pointer;
    touch-action: pan-y;
    -webkit-tap-highlight-color: transparent;
  }

  .mobile-mini-player.dragging {
    transition: none;
    will-change: transform;
  }

  :global(html.platform-android) .mobile-mini-player {
    background: color-mix(in srgb, var(--player-bg, var(--bg-elevated)) 96%, transparent);
    backdrop-filter: none;
    -webkit-backdrop-filter: none;
  }

  .mobile-mini-player:focus-visible {
    outline: 2px solid var(--accent-primary);
    outline-offset: 2px;
  }

  .mobile-mini-player:active {
    background: color-mix(in srgb, var(--player-bg, var(--bg-surface)) 94%, transparent);
  }

  .mini-progress-bar {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    height: 2px;
    background: var(--border-subtle, color-mix(in srgb, var(--text-primary) 10%, transparent));
    pointer-events: none;
    z-index: 2;
    overflow: hidden;
  }

  .mini-progress-bar.loading::after {
    content: "";
    position: absolute;
    inset: 0;
    background: linear-gradient(
      90deg,
      transparent 0%,
      color-mix(in srgb, var(--accent-primary) 70%, transparent) 50%,
      transparent 100%
    );
    animation: mini-loading-shimmer 1.1s ease-in-out infinite;
  }

  .mini-play-spinner {
    width: 18px;
    height: 18px;
    border: 2px solid currentColor;
    border-top-color: transparent;
    border-radius: 50%;
    animation: mini-spin 0.7s linear infinite;
  }

  @keyframes mini-spin {
    to {
      transform: rotate(360deg);
    }
  }

  @keyframes mini-loading-shimmer {
    0% {
      transform: translateX(-100%);
    }
    100% {
      transform: translateX(100%);
    }
  }

  .mini-progress-buffered {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    background: color-mix(in srgb, var(--text-primary) 26%, transparent);
    transition: width 180ms linear;
    border-radius: 0 2px 2px 0;
    pointer-events: none;
  }

  .mini-progress-fill {
    position: relative;
    height: 100%;
    background: var(--accent-primary);
    transition: width 100ms linear;
    border-radius: 0 2px 2px 0;
  }

  .mini-progress-fill.live {
    width: 100%;
    background: linear-gradient(
      90deg,
      var(--error-color, #e53935),
      var(--accent-warning, #ff7043),
      var(--error-color, #e53935)
    );
    background-size: 200% 100%;
    animation: mini-live-shimmer 3s ease-in-out infinite;
  }

  @keyframes mini-live-shimmer {
    0% {
      background-position: 0% 50%;
    }
    50% {
      background-position: 100% 50%;
    }
    100% {
      background-position: 0% 50%;
    }
  }

  .mini-player-content {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 var(--spacing-sm) 0 var(--spacing-md);
    height: 100%;
    gap: var(--spacing-xs);
  }

  .track-info-group {
    display: flex;
    align-items: center;
    gap: var(--spacing-sm);
    min-width: 0;
    flex: 1;
  }

  .mini-cover {
    position: relative;
    width: 40px;
    height: 40px;
    border-radius: var(--radius-sm);
    overflow: hidden;
    flex-shrink: 0;
    background: var(--bg-surface);
    box-shadow: var(--shadow-sm);
  }

  .mini-cover-inner {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }

  .mini-cover img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .cover-placeholder {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-subdued);
  }

  .track-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
  }

  .track-title-row {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .track-title {
    font-size: 0.9375rem;
    font-weight: var(--font-weight-semibold);
    color: var(--player-text, var(--text-on-player, var(--text-primary)));
    min-width: 0;
  }

  .live-badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font-size: 0.6rem;
    font-weight: var(--font-weight-bold);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    padding: 1px 5px;
    border-radius: var(--radius-sm);
    background: var(--error-color, #e53935);
    color: var(--text-on-accent, #ffffff);
    flex-shrink: 0;
  }

  :global(.mobile-mini-player .track-artist) {
    font-size: 0.8125rem;
    color: color-mix(in srgb, var(--player-text, var(--text-on-player, var(--text-secondary))) 78%, transparent);
    margin-top: 1px;
  }

  :global(html.layout-wide-mobile .mobile-mini-player .artist-chip),
  :global(html.layout-tv .mobile-mini-player .artist-chip),
  :global(html.layout-wide-mobile .mobile-mini-player .artist-links-ellipsis.tappable),
  :global(html.layout-tv .mobile-mini-player .artist-links-ellipsis.tappable) {
    min-height: 44px;
    padding: 10px 4px;
    margin: -10px -4px;
  }

  .mini-controls {
    display: flex;
    align-items: center;
    gap: 0;
    flex-shrink: 0;
  }

  .control-btn {
    background: none;
    border: none;
    color: var(--player-text, var(--text-on-player, var(--text-primary)));
    min-width: 44px;
    min-height: 44px;
    width: 44px;
    height: 44px;
    padding: 0;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border-radius: var(--radius-full);
    transition: transform 0.16s var(--ease-spring-snappy, cubic-bezier(0.34, 1.56, 0.64, 1)),
                background-color var(--transition-fast),
                color var(--transition-fast);
  }

  .control-btn:active {
    transform: scale(0.88);
  }

  .control-btn.like-btn {
    color: color-mix(in srgb, var(--player-text, var(--text-on-player, var(--text-secondary))) 75%, transparent);
  }

  .control-btn.like-btn.liked {
    color: var(--accent-primary, #e53935);
    animation: heartPop 0.32s var(--ease-spring-snappy, cubic-bezier(0.34, 1.56, 0.64, 1));
  }

  .control-btn.like-btn.liked {
    color: var(--accent-primary);
  }

  .control-btn:focus-visible {
    outline: 2px solid var(--accent-primary);
    outline-offset: 1px;
    background: var(--surface-subtle-hover, color-mix(in srgb, var(--player-text, var(--text-primary)) 12%, transparent));
  }

  .prev-btn {
    display: none;
  }

  .wide-player-right {
    display: none;
  }

  :global(html.layout-wide-mobile) .mobile-mini-player,
  :global(html.layout-tv) .mobile-mini-player {
    left: 0;
    right: 0;
    bottom: 0;
    max-width: none;
    width: 100%;
    height: calc(var(--wide-player-height, 80px) + var(--safe-area-bottom, 0px));
    border-radius: 0;
    border-left: none;
    border-right: none;
    border-bottom: none;
    padding-bottom: var(--safe-area-bottom, 0px);
    z-index: calc(var(--z-bottom-nav, 1000) + 1);
  }

  :global(html.layout-wide-mobile) .mini-progress-bar,
  :global(html.layout-tv) .mini-progress-bar {
    display: none;
  }

  :global(html.layout-wide-mobile) .mini-player-content,
  :global(html.layout-tv) .mini-player-content {
    display: grid;
    grid-template-columns: minmax(200px, 1fr) auto minmax(220px, 1fr);
    gap: var(--spacing-md, 16px);
    padding: 0 calc(var(--spacing-lg, 20px) + var(--tv-overscan-x, var(--safe-area-right, 0px))) 0 calc(var(--spacing-lg, 20px) + var(--tv-overscan-x, var(--safe-area-left, 0px)));
  }

  :global(html.layout-wide-mobile) .mini-cover {
    width: 56px;
    height: 56px;
  }

  :global(html.layout-tv) .mini-cover {
    width: 64px;
    height: 64px;
  }

  :global(html.layout-wide-mobile) .mini-controls,
  :global(html.layout-tv) .mini-controls {
    gap: var(--spacing-xs, 4px);
    justify-self: center;
  }

  :global(html.layout-wide-mobile) .prev-btn,
  :global(html.layout-tv) .prev-btn {
    display: inline-flex;
    order: 1;
  }

  :global(html.layout-wide-mobile) .play-pause-btn,
  :global(html.layout-tv) .play-pause-btn {
    order: 2;
  }

  :global(html.layout-wide-mobile) .next-btn,
  :global(html.layout-tv) .next-btn {
    order: 3;
  }

  :global(html.layout-wide-mobile) .like-btn,
  :global(html.layout-tv) .like-btn {
    order: 4;
  }

  :global(html.layout-wide-mobile) .wide-player-right,
  :global(html.layout-tv) .wide-player-right {
    display: flex;
    align-items: center;
    gap: var(--spacing-md, 16px);
    min-width: 0;
    width: 100%;
    justify-self: end;
  }

  .wide-progress-group {
    display: flex;
    align-items: center;
    gap: var(--spacing-xs, 6px);
    flex: 1;
    min-width: 120px;
  }

  .wide-time {
    font-size: var(--font-size-xs, 0.75rem);
    font-variant-numeric: tabular-nums;
    color: color-mix(in srgb, var(--player-text, var(--text-on-player, var(--text-secondary))) 75%, transparent);
    min-width: 34px;
    text-align: center;
    flex-shrink: 0;
    user-select: none;
  }

  .wide-volume-group {
    display: flex;
    align-items: center;
    gap: var(--spacing-xs, 4px);
    flex-shrink: 0;
  }

  .wide-slider {
    position: relative;
    height: 44px;
    min-height: 44px;
    display: flex;
    align-items: center;
    cursor: pointer;
    touch-action: none;
    flex: 1;
    border-radius: var(--radius-sm, 4px);
  }

  .wide-volume-bar {
    flex: 0 0 88px;
    width: 88px;
  }

  .wide-slider:focus-visible {
    outline: 2px solid var(--accent-primary);
    outline-offset: 2px;
  }

  .wide-slider-track {
    position: relative;
    width: 100%;
    height: 4px;
    background: color-mix(in srgb, var(--player-text, var(--text-primary)) 20%, transparent);
    border-radius: 999px;
    overflow: hidden;
  }

  .wide-slider-fill {
    height: 100%;
    background: var(--accent-primary);
    border-radius: 999px;
  }

  .wide-slider-fill.live {
    width: 100%;
    background: linear-gradient(
      90deg,
      var(--error-color, #e53935),
      var(--accent-warning, #ff7043),
      var(--error-color, #e53935)
    );
    background-size: 200% 100%;
    animation: mini-live-shimmer 3s ease-in-out infinite;
  }

  .wide-slider-thumb {
    position: absolute;
    top: 50%;
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--player-text, var(--text-primary));
    box-shadow: var(--shadow-sm);
    transform: translate(-50%, -50%) scale(0.85);
    opacity: 0;
    transition: opacity 0.15s ease, transform 0.15s ease;
    pointer-events: none;
  }

  .wide-slider:hover .wide-slider-thumb,
  .wide-slider:focus-visible .wide-slider-thumb,
  .wide-slider.dragging .wide-slider-thumb {
    opacity: 1;
    transform: translate(-50%, -50%) scale(1);
  }

  :global(html.layout-tv) .control-btn {
    min-width: 48px;
    min-height: 48px;
    width: 48px;
    height: 48px;
  }

  .control-btn:active {
    background: var(--surface-subtle-hover, color-mix(in srgb, var(--player-text, var(--text-primary)) 12%, transparent));
    transform: scale(0.92);
  }

  @media (hover: hover) and (pointer: fine) {
    .mobile-mini-player:hover {
      background: color-mix(in srgb, var(--player-bg, var(--bg-surface)) 92%, transparent);
    }

    .control-btn:hover {
      background: var(--surface-subtle, color-mix(in srgb, var(--player-text, var(--text-primary)) 8%, transparent));
    }
  }

  .truncate {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  @media (prefers-reduced-motion: reduce) {
    .mobile-mini-player,
    .control-btn {
      transition: none;
    }
    .control-btn.like-btn.liked {
      animation: none;
    }
  }
</style>
