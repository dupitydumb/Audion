<script lang="ts">
  import { _ } from "svelte-i18n";
  import { onDestroy, tick } from "svelte";
  import { get } from "svelte/store";
  import { cubicOut } from "svelte/easing";
  import { fly, type TransitionConfig } from "svelte/transition";
  import { isReducedMotion, scaleDuration, appleSheetEase } from "$lib/motion";
  import { appleSpring } from "$lib/stores/mobile";
  import {
    computeTouchVelocity,
    evaluateHorizontalSwipe,
    evaluateVerticalGesture,
    applyRubberBandDrag,
    type TouchVelocitySample,
  } from "$lib/components/mini-player-gestures";
  import ArtistLinks from "$lib/components/ArtistLinks.svelte";
  import { goToArtistDetail } from "$lib/stores/view";
  import {
    currentTrack,
    queueIndex,
    isPlaying,
    isTrackLoading,
    togglePlay,
    dismissPlayer,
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
  import FeatureHint from "$lib/components/FeatureHint.svelte";
  import { dismissHint } from "$lib/stores/onboarding";
  import { hapticImpact, hapticSelection } from "$lib/utils/haptics";
  import { failedImageUrls, markImageFailed } from "$lib/utils/imageRetry";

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
      hapticSelection();
      toggleLike($currentTrack.id);
    }
  }

  function handlePlayPause(e: Event) {
    e.stopPropagation();
    hapticSelection();
    togglePlay();
  }

  function handlePrevious(e: Event) {
    e.stopPropagation();
    setPendingSlideDir(1, 0);
    previousTrack();
  }

  function handleNext(e: Event) {
    e.stopPropagation();
    setPendingSlideDir(-1, 0);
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

  // Touch gesture tracking & carousel / spring-dismiss physics
  let miniPlayerEl: HTMLDivElement | undefined;
  let touchStartX = 0;
  let touchStartY = 0;
  let dragX = 0;
  let dragY = 0;
  let rawDx = 0;
  let rawDy = 0;
  let isDragging = false;
  let isAnimatingGesture = false;
  let dismissedByDrag = false;
  let swipeAxis: "x" | "y" | null = null;
  let xSamples: TouchVelocitySample[] = [];
  let ySamples: TouchVelocitySample[] = [];
  let dragRafId: number | null = null;
  let springRafId: number | null = null;
  let pendingDragX = 0;
  let pendingDragY = 0;
  let swipeReadyHapticSent = false;

  // Track transition state: -1 = next (slide left), +1 = prev (slide right), 0 = none
  let slideDir: -1 | 0 | 1 = 0;
  let outgoingStartX = 0;
  let slideDirResetTimer: ReturnType<typeof setTimeout> | null = null;
  let lastTrackId: number | null = $currentTrack?.id ?? null;
  let lastQueueIdx = $queueIndex;
  let hasMountedTrack = Boolean($currentTrack);

  function setPendingSlideDir(dir: -1 | 1, startX = 0) {
    slideDir = dir;
    outgoingStartX = startX;
    if (slideDirResetTimer) clearTimeout(slideDirResetTimer);
    slideDirResetTimer = setTimeout(() => {
      slideDir = 0;
      outgoingStartX = 0;
      slideDirResetTimer = null;
    }, 400);
  }

  $: canDismissBySwipe = Boolean(!$isWideMobile && !$isTV && !$isPlaying && !$isTrackLoading);

  $: {
    const curId = $currentTrack?.id ?? null;
    const curIdx = $queueIndex;
    if (curId !== lastTrackId) {
      if (hasMountedTrack && curId !== null && slideDir === 0) {
        if (curIdx > lastQueueIdx) slideDir = -1;
        else if (curIdx < lastQueueIdx) slideDir = 1;
      }
      hasMountedTrack = curId !== null;
      lastTrackId = curId;
      lastQueueIdx = curIdx;
      if (slideDir !== 0) {
        if (slideDirResetTimer) {
          clearTimeout(slideDirResetTimer);
          slideDirResetTimer = null;
        }
        tick().then(() => {
          slideDir = 0;
          outgoingStartX = 0;
        });
      }
    } else if (curIdx !== lastQueueIdx) {
      lastQueueIdx = curIdx;
    }
  }

  function trackSlideIn(node: Element): TransitionConfig {
    if (isReducedMotion() || slideDir === 0) return { duration: 0 };
    const width = miniPlayerEl?.clientWidth ? Math.min(220, miniPlayerEl.clientWidth * 0.45) : 140;
    const startX = slideDir < 0 ? width : -width;
    return {
      duration: scaleDuration(280),
      easing: appleSheetEase,
      css: (t) => {
        const x = (1 - t) * startX;
        const opacity = Math.min(1, t * 1.45);
        return `transform: translate3d(${x}px, 0, 0); opacity: ${opacity};`;
      },
    };
  }

  function trackSlideOut(node: Element): TransitionConfig {
    if (isReducedMotion() || slideDir === 0) return { duration: 0 };
    const startX = outgoingStartX;
    const width = miniPlayerEl?.clientWidth ? Math.min(220, miniPlayerEl.clientWidth * 0.45) : 140;
    const endX = slideDir < 0 ? -width : width;
    if (node instanceof HTMLElement) {
      node.style.position = "absolute";
      node.style.inset = "0";
      node.style.transform = "";
    }
    return {
      duration: scaleDuration(185),
      easing: appleSheetEase,
      css: (t) => {
        const progress = 1 - t;
        const x = startX + (endX - startX) * progress;
        return `transform: translate3d(${x}px, 0, 0); opacity: ${Math.max(0, t)};`;
      },
    };
  }

  function cancelDragRaf() {
    if (dragRafId !== null) {
      cancelAnimationFrame(dragRafId);
      dragRafId = null;
    }
  }

  function cancelSpringRaf() {
    if (springRafId !== null) {
      cancelAnimationFrame(springRafId);
      springRafId = null;
    }
    isAnimatingGesture = false;
  }

  function runSpringSnapBack(initX: number, initY: number, velX = 0, velY = 0) {
    cancelSpringRaf();
    if (isReducedMotion() || (Math.abs(initX) < 0.5 && Math.abs(initY) < 0.5)) {
      dragX = 0;
      dragY = 0;
      swipeAxis = null;
      return;
    }
    isAnimatingGesture = true;
    let posX = initX;
    let posY = initY;
    let vx = velX * 1000;
    let vy = velY * 1000;
    const stiffness = 320;
    const damping = 28;
    let lastTime = performance.now();

    function step(now: number) {
      const dt = Math.min((now - lastTime) / 1000, 0.032);
      lastTime = now;

      const ax = -stiffness * posX - damping * vx;
      const ay = -stiffness * posY - damping * vy;
      vx += ax * dt;
      vy += ay * dt;
      posX += vx * dt;
      posY += vy * dt;

      if (Math.abs(posX) < 0.5 && Math.abs(vx) < 8 && Math.abs(posY) < 0.5 && Math.abs(vy) < 8) {
        dragX = 0;
        dragY = 0;
        swipeAxis = null;
        isAnimatingGesture = false;
        springRafId = null;
        return;
      }

      dragX = posX;
      dragY = posY;
      springRafId = requestAnimationFrame(step);
    }

    springRafId = requestAnimationFrame(step);
  }

  function animateDismissDown(initY: number, velY: number) {
    cancelSpringRaf();
    if (isReducedMotion()) {
      dismissedByDrag = true;
      dragX = 0;
      dragY = 0;
      swipeAxis = null;
      dismissPlayer();
      return;
    }
    isAnimatingGesture = true;
    swipeAxis = "y";
    let posY = initY;
    let speed = Math.max(460, Math.min(1800, velY * 1000));
    const accel = 2400;
    const targetY = 76;
    let lastTime = performance.now();

    function step(now: number) {
      const dt = Math.min((now - lastTime) / 1000, 0.032);
      lastTime = now;
      speed += accel * dt;
      posY += speed * dt;
      dragY = posY;

      if (posY >= targetY) {
        isAnimatingGesture = false;
        springRafId = null;
        dismissedByDrag = true;
        dragX = 0;
        dragY = 0;
        swipeAxis = null;
        dismissPlayer();
        return;
      }

      springRafId = requestAnimationFrame(step);
    }

    springRafId = requestAnimationFrame(step);
  }

  function handleTouchStart(e: TouchEvent) {
    if (e.touches.length !== 1) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest('.mini-controls, .wide-player-right, [role="slider"]')) {
      return;
    }
    cancelSpringRaf();
    cancelDragRaf();
    dismissedByDrag = false;
    touchStartX = e.touches[0].clientX;
    touchStartY = e.touches[0].clientY;
    const now = performance.now();
    xSamples = [{ pos: touchStartX, time: now }];
    ySamples = [{ pos: touchStartY, time: now }];
    dragX = 0;
    dragY = 0;
    rawDx = 0;
    rawDy = 0;
    swipeAxis = null;
    swipeReadyHapticSent = false;
    isDragging = true;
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
    const now = performance.now();

    if (swipeAxis === "x") {
      xSamples.push({ pos: currentX, time: now });
      if (xSamples.length > 8) xSamples.shift();
      const maxPull = miniPlayerEl?.clientWidth ? Math.min(130, miniPlayerEl.clientWidth * 0.42) : 110;
      scheduleDragUpdate(Math.max(-maxPull, Math.min(maxPull, dx * 0.85)), 0);
    } else {
      ySamples.push({ pos: currentY, time: now });
      if (ySamples.length > 8) ySamples.shift();
      if (dy < 0) {
        scheduleDragUpdate(0, Math.max(-28, dy * 0.35));
      } else if (canDismissBySwipe) {
        scheduleDragUpdate(0, Math.min(84, dy * 0.85));
      } else {
        scheduleDragUpdate(0, applyRubberBandDrag(dy));
      }
    }
  }

  function handleTouchEnd() {
    if (!isDragging) return;
    cancelDragRaf();
    dragX = pendingDragX;
    dragY = pendingDragY;
    isDragging = false;

    const now = performance.now();
    const finalDx = rawDx;
    const finalDy = rawDy;
    const curDragX = dragX;
    const curDragY = dragY;
    const axis = swipeAxis;
    const vx = computeTouchVelocity(xSamples, now);
    const vy = computeTouchVelocity(ySamples, now);
    rawDx = 0;
    rawDy = 0;
    xSamples = [];
    ySamples = [];

    if (axis === "y") {
      const action = evaluateVerticalGesture(finalDy, vy, canDismissBySwipe);
      if (action === "expand") {
        dismissHint("mobile-mini-gestures");
        dragX = 0;
        dragY = 0;
        swipeAxis = null;
        handleOpenPlayer();
        return;
      }
      if (action === "dismiss") {
        dismissHint("mobile-mini-gestures");
        hapticImpact("light");
        animateDismissDown(curDragY, vy);
        return;
      }
      runSpringSnapBack(0, curDragY, 0, vy);
      return;
    }

    if (axis === "x") {
      const containerWidth = miniPlayerEl?.clientWidth || 320;
      const skip = evaluateHorizontalSwipe(finalDx, vx, containerWidth);
      if (skip === "next") {
        dismissHint("mobile-mini-gestures");
        if (!swipeReadyHapticSent) hapticImpact("light");
        swipeReadyHapticSent = false;
        setPendingSlideDir(-1, curDragX);
        dragX = 0;
        dragY = 0;
        swipeAxis = null;
        nextTrack();
        return;
      }
      if (skip === "prev") {
        dismissHint("mobile-mini-gestures");
        if (!swipeReadyHapticSent) hapticImpact("light");
        swipeReadyHapticSent = false;
        setPendingSlideDir(1, curDragX);
        dragX = 0;
        dragY = 0;
        swipeAxis = null;
        previousTrack();
        return;
      }
      swipeReadyHapticSent = false;
      runSpringSnapBack(curDragX, 0, vx, 0);
      return;
    }

    dragX = 0;
    dragY = 0;
    swipeAxis = null;
  }

  function handleTouchCancel() {
    cancelDragRaf();
    isDragging = false;
    rawDx = 0;
    rawDy = 0;
    pendingDragX = 0;
    pendingDragY = 0;
    xSamples = [];
    ySamples = [];
    if (dragX !== 0 || dragY !== 0) {
      runSpringSnapBack(dragX, dragY);
    } else {
      swipeAxis = null;
    }
  }

  onDestroy(() => {
    cancelDragRaf();
    cancelSpringRaf();
    if (slideDirResetTimer) {
      clearTimeout(slideDirResetTimer);
      slideDirResetTimer = null;
    }
  });

  $: outerBarStyle = (() => {
    if (swipeAxis === "y" && dragY > 0) {
      if (canDismissBySwipe) {
        const opacity = Math.max(0.12, 1 - dragY / 88);
        const scale = 1 - Math.min(0.05, dragY / 1500);
        return `transform: translate3d(0, ${dragY}px, 0) scale(${scale}); opacity: ${opacity};`;
      }
      return `transform: translate3d(0, ${dragY}px, 0);`;
    }
    if (swipeAxis === "y" && dragY < 0) {
      return `transform: translate3d(0, ${dragY}px, 0);`;
    }
    if (swipeAxis === "x" && dragX !== 0) {
      const edgeNudge = Math.max(-5, Math.min(5, dragX * 0.06));
      return `transform: translate3d(${edgeNudge}px, 0, 0);`;
    }
    return "";
  })();

  $: trackDragStyle =
    swipeAxis === "x" && dragX !== 0
      ? `transform: translate3d(${dragX}px, 0, 0); opacity: ${Math.max(0.55, 1 - Math.abs(dragX) / 200)};`
      : "";

  $: horizontalSwipeReady =
    swipeAxis === "x" &&
    Math.abs(rawDx) >= Math.max(48, (miniPlayerEl?.clientWidth || 320) * 0.18);

  $: if (isDragging && horizontalSwipeReady && !swipeReadyHapticSent) {
    swipeReadyHapticSent = true;
    hapticImpact("light");
  } else if (!horizontalSwipeReady) {
    swipeReadyHapticSent = false;
  }
</script>

{#if $currentTrack}
  <div
    class="mobile-mini-player"
    class:dragging={isDragging || isAnimatingGesture}
    bind:this={miniPlayerEl}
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
    style={outerBarStyle}
    role="button"
    tabindex="0"
    aria-label={$_('player.openFullPlayer')}
    in:fly={{ y: 50, duration: scaleDuration(250), easing: appleSheetEase }}
    out:fly={{ y: dismissedByDrag ? 0 : 50, duration: dismissedByDrag ? 0 : scaleDuration(200), easing: appleSheetEase }}
  >
    <FeatureHint
      id="mobile-mini-gestures"
      icon="info"
      text={$_("onboarding.miniPlayerGestures", {
        default: "Swipe left/right to skip • Swipe up for fullscreen",
      })}
      show={Boolean($currentTrack) && !$isWideMobile}
    />
    <!-- Display-only 2px hairline progress indicator at the top -->
    <div class="mini-progress-bar" class:loading={$isTrackLoading} aria-hidden="true">
      {#if isLive}
        <div class="mini-progress-fill live"></div>
      {:else}
        {#if $bufferedProgress > 0 && (($currentTrack && isStreaming($currentTrack)) || $bufferedProgress < 1)}
          <div
            class="mini-progress-buffered"
            style="transform: scaleX({Math.min(1, Math.max(0, $bufferedProgress))})"
          ></div>
        {/if}
        <div class="mini-progress-fill" style="transform: scaleX({Math.min(1, Math.max(0, $progress))})"></div>
      {/if}
    </div>

    <div class="mini-player-content">
      <div class="track-carousel">
        {#if swipeAxis === "x" && Math.abs(dragX) > 12}
          <div
            class="swipe-direction-hint"
            class:left={dragX > 0}
            class:right={dragX < 0}
            class:ready={horizontalSwipeReady}
            style="opacity: {Math.min(1, Math.abs(dragX) / 56)}"
            aria-hidden="true"
          >
            <Icon name={dragX < 0 ? "skip-forward" : "skip-back"} size={18} />
          </div>
        {/if}
        {#key $currentTrack?.id}
          <div
            class="track-info-group"
            style={trackDragStyle}
            in:trackSlideIn
            out:trackSlideOut
          >
            <div class="mini-cover">
              <div class="mini-cover-inner">
                {#if albumArt && !$failedImageUrls.has(albumArt)}
                  <img
                    src={albumArt}
                    alt="Cover art"
                    on:error={() => markImageFailed(albumArt)}
                  />
                {:else}
                  <div class="cover-placeholder">
                    <Icon name="music" size={16} />
                  </div>
                {/if}
              </div>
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
        {/key}
      </div>

      <div class="mini-controls">
        <button
          type="button"
          class="control-btn prev-btn"
          on:click={handlePrevious}
          aria-label={$_('player.previous')}
        >
          <Icon name="skip-back" size={20} fill="currentColor" />
        </button>

        <button
          type="button"
          class="control-btn like-btn"
          class:liked={isCurrentLiked}
          on:click={handleLike}
          aria-label={isCurrentLiked ? $_('player.removeFromLiked') : $_('player.addToLiked')}
        >
          <Icon name={isCurrentLiked ? "heart-filled" : "heart"} size={20} />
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
            <Icon name="pause" size={20} fill="currentColor" />
          {:else}
            <Icon name="play" size={20} fill="currentColor" />
          {/if}
        </button>

        <button
          type="button"
          class="control-btn next-btn"
          on:click={handleNext}
          aria-label={$_('player.next')}
        >
          <Icon name="skip-forward" size={20} fill="currentColor" />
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
  .mobile-mini-player:active:not(.dragging) {
    transform: scale(0.975);
  }

  .mobile-mini-player {
    position: fixed;
    bottom: calc(var(--mobile-nav-height, 56px) + var(--mobile-mini-player-gap, 6px) + var(--safe-area-bottom, 0px));
    left: calc(var(--spacing-sm) + var(--tv-overscan-x, var(--safe-area-left, 0px)));
    right: calc(var(--spacing-sm) + var(--tv-overscan-x, var(--safe-area-right, 0px)));
    height: var(--mobile-mini-player-height, 58px);
    background: var(--chrome-surface, color-mix(in srgb, var(--player-bg, var(--bg-elevated)) 88%, transparent));
    color: var(--player-text, var(--text-on-player, var(--text-primary)));
    backdrop-filter: var(--chrome-blur, blur(28px) saturate(190%));
    -webkit-backdrop-filter: var(--chrome-blur, blur(28px) saturate(190%));
    border: 1px solid var(--chrome-border-top, var(--border-subtle, color-mix(in srgb, var(--text-primary) 10%, transparent)));
    border-radius: var(--radius-lg, 14px);
    box-shadow: var(--chrome-shadow, var(--shadow-lg));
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
    width: 100%;
    transform-origin: left center;
    background: color-mix(in srgb, var(--text-primary) 26%, transparent);
    transition: transform 180ms linear;
    border-radius: 0 2px 2px 0;
    pointer-events: none;
  }

  .mini-progress-fill {
    position: relative;
    width: 100%;
    height: 100%;
    transform-origin: left center;
    background: var(--accent-primary);
    transition: transform 100ms linear;
    border-radius: 0 2px 2px 0;
  }

  .mini-progress-fill.live {
    width: 100%;
    transform: none !important;
    background: var(--error-color, #e53935);
    overflow: hidden;
  }

  .mini-progress-fill.live::after {
    content: "";
    position: absolute;
    inset: 0;
    background: linear-gradient(
      90deg,
      transparent 0%,
      var(--accent-warning, #ff7043) 50%,
      transparent 100%
    );
    animation: mini-live-shimmer 2.4s ease-in-out infinite;
  }

  @keyframes mini-live-shimmer {
    0% {
      transform: translate3d(-100%, 0, 0);
    }
    100% {
      transform: translate3d(100%, 0, 0);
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

  .track-carousel {
    position: relative;
    display: flex;
    align-items: center;
    min-width: 0;
    flex: 1;
    height: 100%;
    overflow: hidden;
  }

  .track-info-group {
    display: flex;
    align-items: center;
    gap: var(--spacing-sm);
    min-width: 0;
    width: 100%;
    will-change: transform, opacity;
  }

  .swipe-direction-hint {
    position: absolute;
    top: 50%;
    transform: translateY(-50%) scale(0.86);
    width: 30px;
    height: 30px;
    border-radius: var(--radius-full);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: var(--text-secondary);
    background: color-mix(in srgb, var(--player-text, var(--text-primary)) 10%, transparent);
    pointer-events: none;
    transition: transform 0.16s var(--ease-spring-snappy, cubic-bezier(0.34, 1.56, 0.64, 1)),
                color 0.16s ease,
                background-color 0.16s ease;
  }

  .swipe-direction-hint.left {
    left: 2px;
  }

  .swipe-direction-hint.right {
    right: 4px;
  }

  .swipe-direction-hint.ready {
    transform: translateY(-50%) scale(1.04);
    color: var(--accent-primary);
    background: color-mix(in srgb, var(--accent-primary) 18%, transparent);
  }

  .mini-cover {
    position: relative;
    width: 40px;
    height: 40px;
    border-radius: var(--cover-radius, var(--radius-sm));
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
    font-size: 0.6875rem;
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
  :global(html.layout-tv .mobile-mini-player .artist-chip) {
    min-height: 44px;
    padding: 10px 0;
    margin: -10px 0;
  }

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
    color: var(--accent-primary);
    animation: heartPop 0.32s var(--ease-spring-snappy, cubic-bezier(0.34, 1.56, 0.64, 1));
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
    position: relative;
    width: 100%;
    overflow: hidden;
    background: var(--error-color, #e53935);
  }

  .wide-slider-fill.live::after {
    content: "";
    position: absolute;
    inset: 0;
    background: linear-gradient(
      90deg,
      transparent 0%,
      var(--accent-warning, #ff7043) 50%,
      transparent 100%
    );
    animation: mini-live-shimmer 2.4s ease-in-out infinite;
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
    .control-btn,
    .swipe-direction-hint,
    .track-info-group {
      transition: none;
    }
    .control-btn.like-btn.liked {
      animation: none;
    }
  }
</style>
