<script lang="ts">
  import { get } from "svelte/store";
  import { _ } from "svelte-i18n";
  import { crossfade, fade, fly, scale } from "svelte/transition";
  import { cubicInOut, cubicOut } from "svelte/easing";
  import {
    appleSheetEase,
    artCrossfadeIn,
    artCrossfadeOut,
    desktopFullScreenFallback,
    fullScreenSheetIn,
    fullScreenSheetOut,
    iconPopTransition,
    isReducedMotion,
  } from "$lib/motion";

  const [sendArt, receiveArt] = crossfade({
    duration: (d) =>
      isReducedMotion() ? 0 : Math.min(360, Math.max(240, Math.round(Math.sqrt(d) * 18))),
    easing: appleSheetEase,
    fallback(node) {
      if (isReducedMotion()) return { duration: 0 };
      return scale(node, {
        start: 0.94,
        opacity: 0,
        duration: 240,
        easing: appleSheetEase,
      });
    },
  });
  import { flip } from "svelte/animate";
  import {
    isFullScreen,
    toggleFullScreen,
    isQueueVisible,
    toggleQueue,
    contextMenu,
    nativeTransitionActive,
    isStatsForNerdsOpen,
  } from "$lib/stores/ui";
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
    isStreaming,
    seek,
    shuffle,
    repeat,
    toggleShuffle,
    cycleRepeat,
    playbackContext,
  } from "$lib/stores/player";
  import { isMobile, isCompactLandscape, isWideMobile, isCompactPhone, lowPowerVisuals, registerBackHandler } from "$lib/stores/mobile";
  import { fullscreenLayout, type FullscreenBlockId } from "$lib/stores/fullscreenLayout";
  import { theme } from "$lib/stores/theme";
  import { hapticImpact, hapticSelection } from "$lib/utils/haptics";
  import { lyricsVisible, toggleLyrics, lyricsRenderMode } from "$lib/stores/lyrics";
  import { goToArtistDetail, goToAlbumDetail, goToSettings } from "$lib/stores/view";
  import ArtistLinks from "$lib/components/ArtistLinks.svelte";
  import MarqueeText from "$lib/components/MarqueeText.svelte";
  import {
    lyricsData,
    lyricsLoading,
    availableSources,
    selectedSource,
    fetchLyricsForTrack,
    switchLyricsSource,
    activeLine,
    wordSyncState,
    getLineSyncState,
    lyricsScriptInfo,
    lyricsRomanizationEnabled,
    lyricsRomanizationLoading,
    toggleLyricsRomanization,
    type LineSyncState,
  } from "$lib/stores/lyrics";
  import { LYRICS_SOURCES } from "$lib/lyrics";
  import { formatDuration, getIsLinux } from "$lib/api/tauri";
  import { resolveTrackCover } from "$lib/stores/library";
  import { customArtworks } from "$lib/stores/customArtwork";
  import { onMount, onDestroy, tick } from "svelte";
  import { gestureGuard, isGestureGuarded } from "$lib/utils/gestureGuard";
  import { isBackgroundFrozen } from "$lib/stores/offstage";
  import { likedTrackIds, toggleLike } from "$lib/stores/liked";
  import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
  import { buildTrackContextMenu } from "$lib/menus/contextMenus";
  import { addToast } from "$lib/stores/toast";
  import QueuePanel from "../QueuePanel.svelte";
  import ConnectPanel from "../ConnectPanel.svelte";
  import MetadataModal from "../MetadataModal.svelte";
  import { wsStore } from "$lib/stores/websocket";
  import MeshGradientBg from "../MeshGradientBg.svelte";
  import MeshBackgroundSettings from "./MeshBackgroundSettings.svelte";
  import FullScreenMobileBottomSheet from "./FullScreenMobileBottomSheet.svelte";
  import FullScreenPlaybackControls from "./FullScreenPlaybackControls.svelte";
  import LyricsView from "../LyricsView.svelte";
  import LyricCardModal from "../LyricCardModal.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import AudioQualityBadge from "$lib/components/AudioQualityBadge.svelte";
  import StarRating from "$lib/components/StarRating.svelte";
  import { appSettings } from "$lib/stores/settings";
  import { setTrackRating } from "$lib/api/tauri";
  import { patchTrackInStore } from "$lib/stores/library";
  import { parseTrackMetadata } from "$lib/utils/metadata";

  let showMeshSettings = false;
  let meshSettingsInitialTab: "background" | "layout" = "background";
  let showLyricCardModal = false;
  let showMetadataModal = false;

  $: mobileOrder = Object.fromEntries(
    $fullscreenLayout.mobileBlocks.map((b, i) => [b.id, i + 1])
  ) as Record<FullscreenBlockId, number>;
  $: mobileVisible = Object.fromEntries(
    $fullscreenLayout.mobileBlocks.map((b) => [b.id, b.visible])
  ) as Record<FullscreenBlockId, boolean>;
  $: isVinylShape = $theme.surface?.coverShape === "vinyl";

  let showConnectPanel = false;
  let showMobileMenu = false;
  $: connectedDevices = $wsStore.devices.length;
  $: isCurrentLiked = $currentTrack ? $likedTrackIds.has($currentTrack.id) : false;
  $: currentParsedMeta = parseTrackMetadata($currentTrack);
  let savingFsRating = false;

  async function handleFsRatingChange(next: number | null) {
    if (!$currentTrack || savingFsRating) return;
    savingFsRating = true;
    try {
      const tr = $currentTrack;
      const isLocal =
        (!tr.source_type || tr.source_type === "local") &&
        !tr.path.startsWith("http://") &&
        !tr.path.startsWith("https://");
      const updated = await setTrackRating(
        tr.id,
        next,
        isLocal && $appSettings.writeMetadataToFile,
      );
      patchTrackInStore(updated);
      if ($currentTrack && $currentTrack.id === updated.id) {
        currentTrack.set({ ...$currentTrack, ...updated });
      }
    } catch (err) {
      console.error("[FullScreenPlayer] Failed to update rating:", err);
    } finally {
      savingFsRating = false;
    }
  }
  $: sourceTitle =
    $playbackContext?.displayName ||
    $currentTrack?.album ||
    $_('player.nowPlaying');

  let albumArt: string | null = null;
  let isSeeking = false;
  let seekPos = 0;
  let seekStartSecs = 0;
  let isAndroid = false;
  let isLinux = false;

  $: displayProgress = isSeeking ? seekPos : $progress;
  $: displayCurrentTime = isSeeking ? seekPos * ($duration || 0) : $currentTime;

  // mobile lyrics live inside this view; leaving it must not leave the
  // desktop-style side panel open behind the main layout
  let prevFullScreen = $isFullScreen;
  $: {
    if (prevFullScreen && !$isFullScreen && $isMobile) lyricsVisible.set(false);
    prevFullScreen = $isFullScreen;
  }
  let desktopArtWrapperEl: HTMLDivElement | null = null;
  $: if (desktopArtWrapperEl) {
    desktopArtWrapperEl.style.viewTransitionName = ($isFullScreen && !isLinux) ? 'player-album-art' : 'none';
  }

  /*
   * pinning a fixed dark palette here (via the same 'style' prop used for sizing)
   * guarantees contrast regardless of app theme
   * since fullscreen's background is always black
   */
  const lyricsDarkPalette =
    "--text-primary: #ffffff; " +
    "--lyrics-active: #ffffff; " +
    "--lyrics-active-future: rgba(255, 255, 255, 0.52); " +
    "--text-secondary: rgba(255, 255, 255, 0.76); " +
    "--text-subdued: rgba(255, 255, 255, 0.48); " +
    "--lyrics-inactive: rgba(255, 255, 255, 0.36); " +
    "--lyrics-near: rgba(255, 255, 255, 0.78); " +
    "--lyrics-mid: rgba(255, 255, 255, 0.6); " +
    "--lyrics-far: rgba(255, 255, 255, 0.42); " +
    "--lyrics-past-near: rgba(255, 255, 255, 0.56); " +
    "--lyrics-past-mid: rgba(255, 255, 255, 0.42); " +
    "--lyrics-past-far: rgba(255, 255, 255, 0.3);";
  function getWordPercentage(
    lineIdx: number,
    wordIdx: number,
    currentActiveLine: number,
    ws: LineSyncState,
  ): number {
    if (lineIdx < currentActiveLine) return 100;
    if (lineIdx > currentActiveLine) return 0;
    if (wordIdx < ws.activeWordIdx) return 100;
    if (wordIdx === ws.activeWordIdx) return ws.wordProgress;
    return 0;
  }

  // Load album art (shared resolver
  // re-runs when custom artwork changes)
  $: if ($currentTrack) {
    void $customArtworks;
    albumArt = resolveTrackCover($currentTrack);
  } else {
    albumArt = null;
  }

  // --- Unified pointer-based seeking ---
  function getSeekPosFromPointer(e: PointerEvent): number {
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
    seekPos = getSeekPosFromPointer(e);
  }

  function handleSeekPointerMove(e: PointerEvent) {
    if (!isSeeking) return;
    seekPos = getSeekPosFromPointer(e);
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

  async function handleMobileSourceSelect(sourceId: string) {
    if ($lyricsData?.source === sourceId) return;
    selectedSource.set(sourceId);
    await switchLyricsSource(sourceId);
  }

  // --- Tab Management ---
  let activeTab: "lyrics" | "queue" = "lyrics";

  const SEEK_STEP = 0.05;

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

  // --- Context Menu Management ---
  function showTrackMenu(
    e: MouseEvent | PointerEvent,
    onlyAddToPlaylist = false,
  ) {
    const track = $currentTrack;
    if (!track) return;

    e.preventDefault();
    e.stopPropagation();

    contextMenu.set({
      visible: true,
      x: e.clientX,
      y: e.clientY,
      items: buildTrackContextMenu({
        track,
        trackIndex: 0,
        sortedTracks: [],
        isUnavailable: false,
        variant: onlyAddToPlaylist ? 'playlist-only' : 'player',
        onAfterDelete: toggleFullScreen,
        onShareLyricCard: $lyricsData?.lines?.length ? () => (showLyricCardModal = true) : undefined,
        t: $_,
      }),
    });
  }

  function handleMobileLyricsToggle() {
    const openingLyrics = !$lyricsVisible;

    if (openingLyrics && $isQueueVisible) {
      toggleQueue();

      if (isAndroid) {
        requestAnimationFrame(() => {
          toggleLyrics();
        });
        return;
      }
    }

    toggleLyrics();
  }

  function handleMobileQueueToggle() {
    const openingQueue = !$isQueueVisible;

    if (openingQueue && $lyricsVisible) {
      lyricsVisible.set(false);

      if (isAndroid) {
        requestAnimationFrame(() => {
          toggleQueue();
        });
        return;
      }
    }

    toggleQueue();
  }

  function openEqualizerSettings() {
    try {
      localStorage.setItem("audion_settings_open_tab", "sound");
    } catch {}
    toggleFullScreen();
    goToSettings();
  }

  let unregisterConnectBack: (() => void) | null = null;
  $: if (showConnectPanel && !unregisterConnectBack) {
    unregisterConnectBack = registerBackHandler(() => {
      showConnectPanel = false;
      return true;
    });
  } else if (!showConnectPanel && unregisterConnectBack) {
    unregisterConnectBack();
    unregisterConnectBack = null;
  }

  onMount(() => {
    isLinux = getIsLinux();
    isAndroid =
      typeof navigator !== "undefined" && /android/i.test(navigator.userAgent);

    // No global listeners needed; pointer events are attached to the element.
    return () => {};
  });

  // --- Interactive Drag-to-Dismiss with Velocity Tracking & Spring Physics ---
  let sheetTranslateY = 0;
  let isDismissDragging = false;
  let isDismissAnimating = false;
  let dismissedByDrag = false;
  let dismissTouchStartY = 0;
  let dismissTouchStartX = 0;
  let touchHistory: Array<{ y: number; time: number }> = [];
  let springRafId: number | null = null;
  let dismissRafId: number | null = null;
  let pendingSheetY = 0;

  // --- Horizontal Artwork Swipe-to-Skip ---
  let artSwipeX = 0;
  let isArtSwiping = false;
  let artSwipeLocked: "horizontal" | "vertical" | null = null;
  let artSwipeStartX = 0;
  let artSwipeStartY = 0;
  let artSwipeHistory: Array<{ x: number; time: number }> = [];
  let artSwipeReady = false;
  let artSwipeContainerWidth = 300;

  $: dragProgress = sheetTranslateY > 0
    ? Math.min(1, sheetTranslateY / (typeof window !== "undefined" ? Math.max(320, window.innerHeight * 0.72) : 520))
    : 0;
  $: mobileSheetRadius = Math.round(dragProgress * 26);
  $: mobileScrimOpacity = Math.max(0, 1 - dragProgress * 0.92);

  function handleArtTouchStart(e: TouchEvent) {
    if (e.touches.length !== 1 || isDismissAnimating) return;
    const el = e.currentTarget as HTMLElement | null;
    artSwipeContainerWidth = el?.clientWidth || 300;
    artSwipeStartX = e.touches[0].clientX;
    artSwipeStartY = e.touches[0].clientY;
    artSwipeHistory = [{ x: artSwipeStartX, time: performance.now() }];
    artSwipeLocked = null;
    artSwipeReady = false;
    isArtSwiping = true;
  }

  function handleArtTouchMove(e: TouchEvent) {
    if (!isArtSwiping || e.touches.length !== 1) return;
    const currentX = e.touches[0].clientX;
    const currentY = e.touches[0].clientY;
    const dx = currentX - artSwipeStartX;
    const dy = currentY - artSwipeStartY;

    if (artSwipeLocked === null) {
      if (Math.abs(dx) < 8 && Math.abs(dy) < 8) return;
      if (Math.abs(dx) > Math.abs(dy) * 1.15) {
        artSwipeLocked = "horizontal";
        // Cancel any vertical dismiss drag that started at the same touch
        isDismissDragging = false;
        sheetTranslateY = 0;
      } else {
        artSwipeLocked = "vertical";
        isArtSwiping = false;
        artSwipeX = 0;
        return;
      }
    }

    if (artSwipeLocked !== "horizontal") return;
    e.stopPropagation();
    if (e.cancelable) e.preventDefault();

    const now = performance.now();
    artSwipeHistory.push({ x: currentX, time: now });
    if (artSwipeHistory.length > 8) artSwipeHistory.shift();

    const maxDrag = Math.min(140, artSwipeContainerWidth * 0.45);
    artSwipeX = Math.max(-maxDrag, Math.min(maxDrag, dx * 0.85));

    const threshold = Math.max(48, artSwipeContainerWidth * 0.18);
    const nowReady = Math.abs(artSwipeX) >= threshold;
    if (nowReady && !artSwipeReady) {
      artSwipeReady = true;
      hapticImpact("light");
    } else if (!nowReady && artSwipeReady) {
      artSwipeReady = false;
    }
  }

  function handleArtTouchEnd(e: TouchEvent) {
    if (!isArtSwiping) return;
    const wasHorizontal = artSwipeLocked === "horizontal";
    isArtSwiping = false;
    artSwipeLocked = null;

    if (!wasHorizontal) {
      artSwipeX = 0;
      artSwipeReady = false;
      return;
    }

    e.stopPropagation();
    const now = performance.now();
    const recent = artSwipeHistory.filter((pt) => now - pt.time < 120);
    let vx = 0;
    if (recent.length >= 2) {
      const first = recent[0];
      const last = recent[recent.length - 1];
      const dt = last.time - first.time;
      if (dt > 8) vx = (last.x - first.x) / dt;
    }

    const threshold = Math.max(48, artSwipeContainerWidth * 0.18);
    const shouldSkip =
      Math.abs(artSwipeX) >= threshold ||
      (Math.abs(vx) > 0.42 && Math.abs(artSwipeX) > 20);

    if (shouldSkip) {
      if (!artSwipeReady) hapticImpact("light");
      if (artSwipeX < 0) {
        nextTrack();
      } else {
        previousTrack();
      }
    }

    artSwipeX = 0;
    artSwipeReady = false;
  }

  function cancelSpringAnimation() {
    if (dismissRafId !== null) {
      cancelAnimationFrame(dismissRafId);
      dismissRafId = null;
    }
    if (springRafId !== null) {
      cancelAnimationFrame(springRafId);
      springRafId = null;
    }
    isDismissAnimating = false;
  }

  function handleMobileTouchStart(e: TouchEvent) {
    if (e.touches.length !== 1 || isDismissAnimating) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest('[role="slider"], .progress-bar, .volume-bar, .mobile-lyrics-wrapper, .lyrics-content, .mesh-settings-panel, .queue-panel, input, textarea, select')) {
      return;
    }
    let scrollEl: HTMLElement | null = target;
    while (scrollEl && scrollEl !== e.currentTarget) {
      const style = getComputedStyle(scrollEl);
      if ((style.overflowY === "auto" || style.overflowY === "scroll") && scrollEl.scrollHeight > scrollEl.clientHeight + 1 && scrollEl.scrollTop > 1) {
        return;
      }
      scrollEl = scrollEl.parentElement;
    }
    cancelSpringAnimation();
    dismissedByDrag = false;
    dismissTouchStartY = e.touches[0].clientY;
    dismissTouchStartX = e.touches[0].clientX;
    touchHistory = [{ y: dismissTouchStartY, time: performance.now() }];
    isDismissDragging = true;
  }

  function handleMobileTouchMove(e: TouchEvent) {
    if (!isDismissDragging || e.touches.length !== 1) return;
    if (isGestureGuarded(e)) {
      if (dismissRafId !== null) {
        cancelAnimationFrame(dismissRafId);
        dismissRafId = null;
      }
      isDismissDragging = false;
      sheetTranslateY = 0;
      return;
    }
    const currentY = e.touches[0].clientY;
    const currentX = e.touches[0].clientX;
    const dy = currentY - dismissTouchStartY;
    const dx = currentX - dismissTouchStartX;

    // If gesture direction is primarily horizontal or within touch slop, don't hijack
    if (sheetTranslateY === 0 && pendingSheetY === 0 && (Math.abs(dx) > Math.abs(dy) || Math.abs(dy) < 6)) {
      return;
    }

    // Track touch velocity history (keep samples within ~120ms)
    const now = performance.now();
    touchHistory.push({ y: currentY, time: now });
    if (touchHistory.length > 8) touchHistory.shift();

    pendingSheetY = dy > 0 ? dy : dy * 0.22;
    if (dismissRafId === null) {
      dismissRafId = requestAnimationFrame(() => {
        dismissRafId = null;
        if (isDismissDragging) {
          sheetTranslateY = pendingSheetY;
        }
      });
    }
  }

  function handleMobileTouchEnd() {
    if (!isDismissDragging) return;
    if (dismissRafId !== null) {
      cancelAnimationFrame(dismissRafId);
      dismissRafId = null;
      sheetTranslateY = pendingSheetY;
    }
    pendingSheetY = 0;
    isDismissDragging = false;

    // Calculate exit velocity in px/ms
    const now = performance.now();
    const recentTouches = touchHistory.filter((t) => now - t.time < 120);
    let velocityY = 0;
    if (recentTouches.length >= 2) {
      const first = recentTouches[0];
      const last = recentTouches[recentTouches.length - 1];
      const dt = last.time - first.time;
      if (dt > 8) {
        velocityY = (last.y - first.y) / dt; // px per ms
      }
    }

    const thresholdDist =
      typeof window !== "undefined"
        ? Math.min(180, window.innerHeight * 0.22)
        : 140;
    const thresholdVel = 0.55; // px/ms (~550px/s flick)

    // Dismiss condition: pulled past threshold distance OR flicked downwards with speed
    if (
      sheetTranslateY > thresholdDist ||
      (velocityY > thresholdVel && sheetTranslateY > 25)
    ) {
      hapticImpact("light");
      animateDismiss(velocityY);
    } else {
      runSpringSnapBack(sheetTranslateY, velocityY);
    }
  }

  function animateDismiss(initialVelocity: number) {
    cancelSpringAnimation();
    isDismissAnimating = true;
    const targetY =
      typeof window !== "undefined" ? window.innerHeight + 60 : 900;
    let pos = sheetTranslateY;
    let speed = Math.max(900, Math.min(3000, initialVelocity * 1000));
    const gravity = 3400; // px/s^2 acceleration downwards
    let lastTime = performance.now();

    function step(now: number) {
      const dt = Math.min((now - lastTime) / 1000, 0.032);
      lastTime = now;
      speed += gravity * dt;
      pos += speed * dt;
      sheetTranslateY = pos;

      if (pos >= targetY) {
        isDismissAnimating = false;
        springRafId = null;
        dismissedByDrag = true;
        toggleFullScreen();
        return;
      }

      springRafId = requestAnimationFrame(step);
    }

    springRafId = requestAnimationFrame(step);
  }

  function runSpringSnapBack(initialPos: number, initialVelocity: number) {
    cancelSpringAnimation();
    isDismissAnimating = true;
    let pos = initialPos;
    let vel = initialVelocity * 1000; // px/s
    const stiffness = 280; // spring constant
    const damping = 26; // damping factor
    const mass = 1;
    let lastTime = performance.now();

    function step(now: number) {
      const dt = Math.min((now - lastTime) / 1000, 0.032);
      lastTime = now;

      const springForce = -stiffness * pos;
      const dampingForce = -damping * vel;
      const totalForce = springForce + dampingForce;
      const acc = totalForce / mass;

      vel += acc * dt;
      pos += vel * dt;
      sheetTranslateY = pos;

      if (Math.abs(pos) < 0.5 && Math.abs(vel) < 8) {
        sheetTranslateY = 0;
        isDismissAnimating = false;
        springRafId = null;
        return;
      }

      springRafId = requestAnimationFrame(step);
    }

    springRafId = requestAnimationFrame(step);
  }

  onDestroy(() => {
    cancelSpringAnimation();
    if (unregisterConnectBack) {
      unregisterConnectBack();
      unregisterConnectBack = null;
    }
  });

  $: if ($isFullScreen) {
    sheetTranslateY = 0;
    dismissedByDrag = false;
  } else {
    if (showMeshSettings) showMeshSettings = false;
    if (showMobileMenu) showMobileMenu = false;
    if (showConnectPanel) showConnectPanel = false;
    if (showLyricCardModal) showLyricCardModal = false;
    if (showMetadataModal) showMetadataModal = false;
  }
</script>

{#if $isFullScreen}
  <div
    class="fullscreen-player"
    class:mobile-mode={$isMobile}
    class:reduced-effects-player={$lowPowerVisuals && $isMobile}
    transition:desktopFullScreenFallback={{
      disabled: $isMobile || $nativeTransitionActive || dismissedByDrag,
      lowPower: $lowPowerVisuals,
    }}
  >
    {#if $isMobile}
      <div
        class="mobile-dismiss-scrim"
        style="opacity: {mobileScrimOpacity};"
        aria-hidden="true"
      ></div>
    {:else}
      <!-- Animated blurred background (Desktop) -->
      <MeshGradientBg lite={$lowPowerVisuals} />
      <div class="backdrop-layer"></div>
    {/if}


    {#if showMeshSettings}
      <MeshBackgroundSettings
        initialTab={meshSettingsInitialTab}
        onClose={() => (showMeshSettings = false)}
      />
    {/if}

    {#if $isMobile}
      <!-- Mobile interactive player sheet container with full-surface spring-dismiss physics -->
      <div
        class="mobile-player-container"
        class:is-dragging={isDismissDragging || isDismissAnimating}
        style={sheetTranslateY !== 0
          ? `transform: translate3d(0, ${sheetTranslateY}px, 0);`
          : ""}
        in:fullScreenSheetIn={{
          disabled: $nativeTransitionActive,
          lowPower: $lowPowerVisuals,
        }}
        out:fullScreenSheetOut={{
          disabled: $nativeTransitionActive || dismissedByDrag,
          lowPower: $lowPowerVisuals,
        }}
        on:touchstart={handleMobileTouchStart}
        on:touchmove={handleMobileTouchMove}
        on:touchend={handleMobileTouchEnd}
        on:touchcancel={handleMobileTouchEnd}
      >
        <!-- Full-surface animated background moves WITH the draggable player sheet -->
        <MeshGradientBg lite={$lowPowerVisuals && $isMobile} />
        <div class="backdrop-layer"></div>
        <!-- Mobile header zone with drag pill -->
        <div class="mobile-header-zone">
        <div class="mobile-drag-pill" aria-hidden="true"></div>
        <div class="mobile-header">
          <button
            type="button"
            class="chevron-btn header-back-btn"
            on:click={toggleFullScreen}
            aria-label={$_('common.close')}
          >
            <Icon name="chevron-down" size={26} />
          </button>
          <span class="now-playing-label" title={sourceTitle}>{sourceTitle}</span>
          <div class="mobile-header-actions">
            {#if !$isWideMobile && $fullscreenLayout.mobileDockPlacement === "header"}
              <button
                type="button"
                class="chevron-btn header-queue-btn"
                class:active={$lyricsVisible}
                aria-pressed={$lyricsVisible}
                on:click={() => {
                  hapticSelection();
                  handleMobileLyricsToggle();
                }}
                aria-label={$_('player.lyrics')}
              >
                <Icon name="lyrics" size={20} />
              </button>
              <button
                type="button"
                class="chevron-btn header-queue-btn"
                class:active={$isQueueVisible}
                aria-pressed={$isQueueVisible}
                on:click={() => {
                  hapticSelection();
                  handleMobileQueueToggle();
                }}
                aria-label={$_('player.queue')}
              >
                <Icon name="queue" size={20} />
              </button>
            {:else if $isWideMobile}
              <button
                type="button"
                class="chevron-btn header-queue-btn"
                class:active={$isQueueVisible}
                aria-pressed={$isQueueVisible}
                on:click={() => {
                  hapticSelection();
                  handleMobileQueueToggle();
                }}
                aria-label={$_('player.queue')}
              >
                <Icon name="queue" size={20} />
              </button>
            {/if}
            <button
              type="button"
              class="chevron-btn more-btn header-more-btn"
              on:click={() => (showMobileMenu = !showMobileMenu)}
              aria-label="More options"
            >
              <Icon name="more-vertical" size={20} />
              {#if connectedDevices > 0}
                <span class="device-dot" aria-hidden="true"></span>
              {/if}
            </button>
          </div>
        </div>
      </div>

      <div
        class="player-content mobile-view"
        class:compact-landscape={$isCompactLandscape}
        class:wide-mobile={$isWideMobile}
        class:wide-pane-right={$isWideMobile && $fullscreenLayout.desktopPaneOrder === "player-right"}
        class:mobile-align-center={$fullscreenLayout.mobileAlignment === "center" && !$isCompactLandscape && !$isWideMobile}
        class:art-size-small={$fullscreenLayout.mobileArtworkSize === "small"}
        class:art-size-large={$fullscreenLayout.mobileArtworkSize === "large"}
        class:has-compact-lyrics={!$lyricsVisible && !$isCompactLandscape && !$isWideMobile && mobileVisible.lyricsPreview && Boolean($lyricsData?.lines)}
        class:lyrics-mode={$lyricsVisible && !$isCompactLandscape && !$isWideMobile}
      >
        {#if $lyricsVisible && !$isCompactLandscape && !$isWideMobile}
          <!-- Sticky Mini Track Header for Portrait Full-Lyrics Mode -->
          <div
            class="mobile-mini-header"
            role="button"
            tabindex="0"
            aria-label={$_('common.close')}
            on:click={handleMobileLyricsToggle}
            on:keydown={(e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                handleMobileLyricsToggle();
              }
            }}
            in:fly={{
              y: $lowPowerVisuals ? -8 : -16,
              duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 150 : 260),
              easing: cubicOut,
            }}
            out:fly={{
              y: $lowPowerVisuals ? -6 : -14,
              duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 120 : 180),
              easing: cubicOut,
            }}
          >
            <div
              class="mini-header-art"
              in:receiveArt={{ key: "mobile-fs-art" }}
              out:sendArt={{ key: "mobile-fs-art" }}
            >
              {#if albumArt && !$failedImageUrls.has(albumArt)}
                <img
                  src={albumArt}
                  alt=""
                  decoding="async"
                  on:load={() => clearImageFailed(albumArt)}
                  on:error={() => markImageFailed(albumArt)}
                />
              {:else}
                <div class="mini-header-art-placeholder">
                  <Icon name="music" size={18} />
                </div>
              {/if}
            </div>
            <div class="mini-header-meta">
              <span class="mini-header-title">{$currentTrack?.title || $_('player.unknownTitle')}</span>
              <span class="mini-header-artist">{$currentTrack?.artist || $_('common.unknownArtist')}</span>
            </div>
            <button
              type="button"
              class="mobile-like-btn mini-header-like"
              class:liked={isCurrentLiked}
              on:click|stopPropagation={() => {
                if ($currentTrack) {
                  hapticSelection();
                  toggleLike($currentTrack.id);
                }
              }}
              aria-label={isCurrentLiked ? $_('player.removeFromLiked') : $_('player.addToLiked')}
            >
              <Icon name={isCurrentLiked ? "heart-filled" : "heart"} size={20} />
            </button>
          </div>
        {/if}
        {#if (!$lyricsVisible && mobileVisible.artwork) || $isCompactLandscape || $isWideMobile}
          <div
            class="art-container"
            class:playing={$isPlaying}
            class:vinyl-spin={isVinylShape && $isPlaying && !$theme.animation.reducedMotion}
            class:art-swiping={isArtSwiping && artSwipeLocked === "horizontal"}
            style={`${!$isCompactLandscape && !$isWideMobile ? `order: ${mobileOrder.artwork}; ` : ""}${artSwipeX !== 0
              ? `transform: translate3d(${artSwipeX}px, 0, 0) rotate(${(artSwipeX * 0.025).toFixed(2)}deg) scale(${$isPlaying ? 1 : 0.90});`
              : ""}`}
            on:touchstart={handleArtTouchStart}
            on:touchmove={handleArtTouchMove}
            on:touchend={handleArtTouchEnd}
            on:touchcancel={handleArtTouchEnd}
            in:receiveArt={{ key: "mobile-fs-art" }}
            out:sendArt={{ key: "mobile-fs-art" }}
          >
            {#if artSwipeX < -18}
              <div class="art-swipe-hint right" class:ready={artSwipeReady} aria-hidden="true">
                <Icon name="skip-forward" size={22} />
              </div>
            {:else if artSwipeX > 18}
              <div class="art-swipe-hint left" class:ready={artSwipeReady} aria-hidden="true">
                <Icon name="skip-back" size={22} />
              </div>
            {/if}
            {#if albumArt && !$failedImageUrls.has(albumArt)}
              {#key albumArt}
                <img
                  src={albumArt}
                  alt="Album Art"
                  decoding="async"
                  class="art-flip"
                  in:artCrossfadeIn
                  out:artCrossfadeOut
                  on:load={() => clearImageFailed(albumArt)}
                  on:error={() => markImageFailed(albumArt)}
                />
              {/key}
            {:else}
              <div class="art-placeholder">
                <Icon name="music" size={64} />
              </div>
            {/if}
          </div>
        {/if}

        {#if (!$lyricsVisible && mobileVisible.trackInfo) || $isWideMobile}
          <div
            class="track-info"
            style={!$isCompactLandscape && !$isWideMobile ? `order: ${mobileOrder.trackInfo};` : ""}
            in:fly={{
              y: $lowPowerVisuals ? 6 : 12,
              duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 150 : 260),
              easing: cubicOut,
            }}
            out:fade={{
              duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 110 : 180),
            }}
          >
            <div class="track-title-row">
              <div class="track-title-meta">
                <MarqueeText
                  trigger="always"
                  pauseOnHover="reset"
                  resetKey={$currentTrack?.id}
                  containerClass="mobile-title-marquee"
                >
                  <h1 class="track-title">
                    {$currentTrack?.title || $_('player.unknownTitle')}
                  </h1>
                </MarqueeText>
                {#if ($isCompactLandscape || $isWideMobile) && mobileVisible.qualityRating}
                  <div class="quality-badge-wrapper mobile-quality-badge">
                    <AudioQualityBadge variant="compact" />
                    {#if $currentTrack && $currentTrack.id > 0 && currentParsedMeta.rating}
                      <span class="fs-mobile-rating">
                        <StarRating rating={currentParsedMeta.rating} readonly compact size={11} />
                      </span>
                    {/if}
                  </div>
                {/if}
              </div>
              <button
                type="button"
                class="mobile-like-btn"
                class:liked={isCurrentLiked}
                on:click={() => {
                  if ($currentTrack) {
                    hapticSelection();
                    toggleLike($currentTrack.id);
                  }
                }}
                aria-label={isCurrentLiked ? $_('player.removeFromLiked') : $_('player.addToLiked')}
              >
                <Icon name={isCurrentLiked ? "heart-filled" : "heart"} size={22} />
              </button>
            </div>
            <ArtistLinks
              artist={$currentTrack?.artist || $_('common.unknownArtist')}
              artists={$currentTrack?.artists}
              chipClass="track-artist"
              on:select={(e) => {
                toggleFullScreen();
                goToArtistDetail(e.detail);
              }}
            />
            {#if $currentTrack?.album}
              {#if $currentTrack?.album_id}
                <button
                  class="track-album"
                  on:click={() => {
                    if ($currentTrack?.album_id) {
                      toggleFullScreen();
                      goToAlbumDetail($currentTrack.album_id);
                    }
                  }}
                >
                  {$currentTrack.album}
                </button>
              {:else}
                <span class="track-album track-album--static">
                  {$currentTrack.album}
                </span>
              {/if}
            {/if}
          </div>
        {/if}

        {#if !$lyricsVisible && !$isCompactLandscape && !$isWideMobile && mobileVisible.qualityRating}
          <div
            class="quality-badge-wrapper mobile-quality-badge mobile-quality-block"
            style={`order: ${mobileOrder.qualityRating};`}
          >
            <AudioQualityBadge variant="compact" />
            {#if $currentTrack && $currentTrack.id > 0}
              <span class="fs-mobile-rating">
                <StarRating
                  rating={currentParsedMeta.rating}
                  compact
                  size={13}
                  disabled={savingFsRating}
                  onChange={handleFsRatingChange}
                />
              </span>
            {/if}
          </div>
        {/if}
        {#if $lyricsVisible || $isWideMobile}
          <!-- In-place Lyrics for Mobile with nested gesture guard -->
          <div
            class="mobile-lyrics-wrapper"
            use:gestureGuard={{ direction: 'vertical', bubbleAtEdges: false, scrollSelector: '.lyrics-content' }}
            in:fly={{
              y: $lowPowerVisuals ? 10 : 28,
              duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 160 : 300),
              easing: cubicOut,
            }}
            out:fly={{
              y: $lowPowerVisuals ? 8 : 22,
              duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 120 : 220),
              easing: cubicOut,
            }}
          >
            {#if $lyricsLoading && !($lyricsData?.lines && $lyricsData.lines.length > 0)}
              <div class="no-lyrics">
                <p>{$_('lyrics.searching')}</p>
              </div>
            {:else if $lyricsData?.lines && $lyricsData.lines.length > 0}
              <LyricsView
                transparent
                reducedMotion={$lowPowerVisuals}
                style={($lowPowerVisuals
                  ? "--lyrics-content-padding: 0.75rem 0; --lyrics-font-size: 1.15rem; --lyrics-active-font-size: 1.45rem; --lyrics-line-padding: 0.5rem 0; --label-beam-max-width: 180px;"
                  : $isWideMobile
                    ? "--lyrics-content-padding: 1.5rem 0; --lyrics-font-size: clamp(1.25rem, 2.2vh, 1.75rem); --lyrics-active-font-size: clamp(1.5rem, 2.7vh, 2.1rem); --lyrics-line-padding: 0.7rem 0; --label-beam-max-width: 220px;"
                    : "--lyrics-content-padding: 1.5rem 0 12vh; --lyrics-font-size: 1.2rem; --lyrics-active-font-size: 1.5rem; --lyrics-line-padding: 0.65rem 0; --label-beam-max-width: 195px;")
                  + " " + lyricsDarkPalette}
              />
            {:else}
              <div class="no-lyrics">
                <p>{$_('lyrics.unavailable')}</p>
                <button
                  type="button"
                  class="mobile-lyrics-retry-btn"
                  on:click={() => fetchLyricsForTrack()}
                  disabled={$lyricsLoading}
                >
                  <Icon name="refresh" size={14} />
                  <span>{$_('common.retry', { default: 'Retry' })}</span>
                </button>
              </div>
            {/if}
            {#if LYRICS_SOURCES.length > 1 || $availableSources.includes('embedded') || $availableSources.includes('user') || ($lyricsData?.lines?.length && $lyricsScriptInfo.canRomanize)}
              <div class="mobile-lyrics-source-bar" role="toolbar" aria-label={$_('player.lyrics')}>
                {#if $lyricsData?.lines && $lyricsData.lines.length > 0 && $lyricsScriptInfo.canRomanize}
                  <button
                    type="button"
                    class="mobile-source-pill romanize-pill"
                    class:active={$lyricsRomanizationEnabled}
                    class:loading={$lyricsRomanizationLoading}
                    aria-pressed={$lyricsRomanizationEnabled}
                    aria-busy={$lyricsRomanizationLoading}
                    aria-label={$_('lyrics.romanize', { default: 'Romanize lyrics' })}
                    title={$_('lyrics.romanize', { default: 'Romanize lyrics' })}
                    on:click={toggleLyricsRomanization}
                  >
                    <span aria-hidden="true">{$lyricsScriptInfo.badge ?? 'Aa'}</span>
                  </button>
                {/if}
                {#if $availableSources.includes('user')}
                  <button
                    type="button"
                    class="mobile-source-pill"
                    class:active={$lyricsData?.source === 'user'}
                    on:click={() => handleMobileSourceSelect('user')}
                  >
                    {$_('lyrics.imported')}
                  </button>
                {/if}
                {#if $availableSources.includes('embedded')}
                  <button
                    type="button"
                    class="mobile-source-pill"
                    class:active={$lyricsData?.source === 'embedded'}
                    on:click={() => handleMobileSourceSelect('embedded')}
                  >
                    {$_('lyrics.embedded')}
                  </button>
                {/if}
                {#each LYRICS_SOURCES as source}
                  <button
                    type="button"
                    class="mobile-source-pill"
                    class:active={$lyricsData?.source === source.id}
                    on:click={() => handleMobileSourceSelect(source.id)}
                  >
                    {source.label}
                  </button>
                {/each}
                <button
                  type="button"
                  class="mobile-source-pill retry-pill"
                  on:click={() => fetchLyricsForTrack()}
                  disabled={$lyricsLoading}
                  aria-label="Retry lyrics"
                  title="Retry lyrics"
                >
                  <Icon name="refresh" size={12} />
                </button>
              </div>
            {/if}
          </div>
        {/if}

        {#if !$lyricsVisible || $isWideMobile}
        <div
          class="player-controls"
          class:portrait-reorder={!$isCompactLandscape && !$isWideMobile}
          in:fly={{
            y: $lowPowerVisuals ? 6 : 12,
            duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 150 : 260),
            easing: cubicOut,
          }}
          out:fade={{
            duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 110 : 180),
          }}
        >
          {#if mobileVisible.scrubber || $isCompactLandscape || $isWideMobile}
          <div
            class="progress-bar-container mobile-scrubber-stack"
            style={!$isCompactLandscape && !$isWideMobile ? `order: ${mobileOrder.scrubber};` : ""}
          >
            <div
              class="progress-bar hairline-scrubber"
              class:active-seeking={isSeeking}
              on:pointerdown={handleSeekPointerDown}
              on:pointermove={handleSeekPointerMove}
              on:pointerup={handleSeekPointerUp}
              on:pointercancel={handleSeekPointerUp}
              on:keydown={handleSeekKeydown}
              role="slider"
              aria-label="Seek"
              aria-valuenow={Math.round(displayProgress * 100)}
              aria-valuemin="0"
              aria-valuemax="100"
              tabindex="0"
            >
              {#if isSeeking && $duration > 0}
                <div
                  class="scrubber-tooltip"
                  style="left: clamp(28px, {displayProgress * 100}%, calc(100% - 28px));"
                >
                  {formatDuration(displayCurrentTime)}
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
                class="progress-thumb"
                style="left: {displayProgress * 100}%"
              ></div>
            </div>
            <div class="scrubber-meta-row">
              <span class="time elapsed" class:seeking={isSeeking}>{formatDuration(displayCurrentTime)}</span>
              <span class="time total">{formatDuration($duration)}</span>
            </div>
          </div>
          {/if}

          <div
            class="buttons"
            style={!$isCompactLandscape && !$isWideMobile ? `order: ${mobileOrder.controls};` : ""}
          >
            <button
              type="button"
              class="icon-btn shuffle-repeat"
              class:active={$shuffle}
              on:click={() => { hapticSelection(); toggleShuffle(); }}
              aria-label={$_('player.shuffle')}
            >
              {#key $shuffle}
                <span class="icon-pop" in:iconPopTransition>
                  <Icon name="shuffle" size={22} />
                </span>
              {/key}
            </button>
            <button
              type="button"
              class="icon-btn large"
              on:click={() => { hapticImpact('light'); previousTrack(); }}
              aria-label={$_('player.previous')}
            >
              <Icon name="skip-back" size={32} fill="currentColor" />
            </button>
            <button
              type="button"
              class="play-btn large"
              class:loading={$isTrackLoading}
              on:click={() => { hapticSelection(); togglePlay(); }}
              aria-label={$isPlaying ? $_('common.pause') : $_('common.play')}
              aria-busy={$isTrackLoading}
            >
              {#if $isTrackLoading}
                <span class="fs-play-spinner" aria-hidden="true"></span>
              {:else if $isPlaying}
                <Icon name="pause" size={36} fill="currentColor" />
              {:else}
                <Icon name="play" size={36} fill="currentColor" />
              {/if}
            </button>
            <button
              type="button"
              class="icon-btn large"
              on:click={() => { hapticImpact('light'); nextTrack(); }}
              aria-label={$_('player.next')}
            >
              <Icon name="skip-forward" size={32} fill="currentColor" />
            </button>
            <button
              type="button"
              class="icon-btn shuffle-repeat"
              class:active={$repeat !== "none"}
              on:click={() => { hapticSelection(); cycleRepeat(); }}
              aria-label="Repeat"
            >
              {#key $repeat}
                <span class="icon-pop" in:iconPopTransition>
                  <Icon name={$repeat === "one" ? "repeat-1" : "repeat"} size={22} />
                </span>
              {/key}
            </button>
          </div>
        </div>
        {/if}

        {#if $lyricsVisible && !$isCompactLandscape && !$isWideMobile}
          <!-- Compact Playback Controls for Portrait Full-Lyrics Mode -->
          <div
            class="mobile-compact-controls"
            in:fly={{
              y: $lowPowerVisuals ? 10 : 24,
              duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 160 : 280),
              easing: cubicOut,
            }}
            out:fly={{
              y: $lowPowerVisuals ? 8 : 18,
              duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 120 : 200),
              easing: cubicOut,
            }}
          >
            <div class="progress-bar-container mobile-scrubber-stack compact-scrubber">
              <div
                class="progress-bar hairline-scrubber"
                class:active-seeking={isSeeking}
                on:pointerdown={handleSeekPointerDown}
                on:pointermove={handleSeekPointerMove}
                on:pointerup={handleSeekPointerUp}
                on:pointercancel={handleSeekPointerUp}
                on:keydown={handleSeekKeydown}
                role="slider"
                aria-label="Seek"
                aria-valuenow={Math.round(displayProgress * 100)}
                aria-valuemin="0"
                aria-valuemax="100"
                tabindex="0"
              >
                {#if isSeeking && $duration > 0}
                  <div
                    class="scrubber-tooltip"
                    style="left: clamp(28px, {displayProgress * 100}%, calc(100% - 28px));"
                  >
                    {formatDuration(displayCurrentTime)}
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
                  class="progress-thumb"
                  style="left: {displayProgress * 100}%"
                ></div>
              </div>
              <div class="scrubber-meta-row compact-meta-row">
                <span class="time elapsed" class:seeking={isSeeking}>{formatDuration(displayCurrentTime)}</span>
                <span class="time total">{formatDuration($duration)}</span>
              </div>
            </div>
            <div class="compact-transport-buttons">
              <button
                type="button"
                class="icon-btn compact-skip-btn"
                on:click={() => { hapticImpact('light'); previousTrack(); }}
                aria-label={$_('player.previous')}
              >
                <Icon name="skip-back" size={24} fill="currentColor" />
              </button>
              <button
                type="button"
                class="play-btn compact-play-btn"
                class:loading={$isTrackLoading}
                on:click={() => { hapticSelection(); togglePlay(); }}
                aria-label={$isPlaying ? $_('common.pause') : $_('common.play')}
                aria-busy={$isTrackLoading}
              >
                {#if $isTrackLoading}
                  <span class="fs-play-spinner compact-spinner" aria-hidden="true"></span>
                {:else if $isPlaying}
                  <Icon name="pause" size={22} fill="currentColor" />
                {:else}
                  <Icon name="play" size={22} fill="currentColor" />
                {/if}
              </button>
              <button
                type="button"
                class="icon-btn compact-skip-btn"
                on:click={() => { hapticImpact('light'); nextTrack(); }}
                aria-label={$_('player.next')}
              >
                <Icon name="skip-forward" size={24} fill="currentColor" />
              </button>
            </div>
          </div>
        {/if}

        {#if !$lyricsVisible && !$isCompactLandscape && !$isWideMobile && mobileVisible.lyricsPreview && $lyricsData?.lines}
          <!-- svelte-ignore a11y-click-events-have-key-events -->
          <div
            class="compact-lyrics-mobile"
            style={`order: ${mobileOrder.lyricsPreview};`}
            role="button"
            tabindex="0"
            aria-label={$_('player.showLyrics')}
            on:click={handleMobileLyricsToggle}
            on:keydown={(e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                handleMobileLyricsToggle();
              }
            }}
            in:fly={{
              y: $lowPowerVisuals ? 8 : 16,
              duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 150 : 260),
              easing: cubicOut,
            }}
            out:fade={{
              duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 110 : 180),
            }}
          >
            <div class="compact-lyrics-header">
              <span class="compact-lyrics-label">{$_('player.lyrics')}</span>
              <span class="compact-lyrics-expand" aria-hidden="true">
                <Icon name="maximize-2" size={13} />
              </span>
            </div>
            <div class="compact-lyrics-lines">
              {#each [$activeLine - 1, $activeLine, $activeLine + 1].filter((idx) => idx >= 0 && idx < $lyricsData.lines.length) as lineIdx (lineIdx)}
                {@const line = $lyricsData.lines[lineIdx]}
                {@const isCurrent = lineIdx === $activeLine}
                {@const hasWordSync = line.words && line.words.length > 0}
                <div
                  class="compact-line"
                  class:current={isCurrent}
                  class:dimmed={!isCurrent}
                  animate:flip={{ duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 150 : 280) }}
                  in:fly={{
                    y: $lowPowerVisuals ? 6 : 18,
                    duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 160 : 280),
                  }}
                  out:fly={{
                    y: $lowPowerVisuals ? -6 : -18,
                    duration: isReducedMotion() ? 0 : ($lowPowerVisuals ? 140 : 260),
                  }}
                >
                  {#if isCurrent && hasWordSync && line.words}
                    {#each line.words as word, wordIdx}
                      {@const wordProgress = getWordPercentage(
                        lineIdx,
                        wordIdx,
                        $activeLine,
                        getLineSyncState($wordSyncState, lineIdx),
                      )}
                      <span
                        class="lyric-word"
                        style="--word-progress: {wordProgress}%;"
                        >{word.word}</span
                      >
                      {#if wordIdx < line.words.length - 1}{" "}{/if}
                    {/each}
                  {:else}
                    {line.text}
                  {/if}
                </div>
              {/each}
            </div>
          </div>
        {/if}
      </div>

      {#if !$isWideMobile && $fullscreenLayout.mobileDockPlacement === "bottom"}
        <!-- Thumb-Zone Bottom Action Bar -->
        <div class="mobile-bottom-dock" class:compact-dock={$isCompactLandscape}>
          <div class="mobile-bottom-dock-inner">
            <button
              type="button"
              class="dock-action-btn"
              class:active={$lyricsVisible}
              aria-pressed={$lyricsVisible}
              on:click={() => {
                hapticSelection();
                handleMobileLyricsToggle();
              }}
              aria-label={$_('player.lyrics')}
            >
              <span class="dock-icon-wrap">
                <Icon name="lyrics" size={20} />
              </span>
              <span class="dock-label">{$_('player.lyrics')}</span>
              {#if $lyricsVisible}
                <span class="dock-active-indicator" aria-hidden="true"></span>
              {/if}
            </button>

            <button
              type="button"
              class="dock-action-btn"
              class:active={$isQueueVisible}
              aria-pressed={$isQueueVisible}
              on:click={() => {
                hapticSelection();
                handleMobileQueueToggle();
              }}
              aria-label={$_('player.queue')}
            >
              <span class="dock-icon-wrap">
                <Icon name="queue" size={20} />
              </span>
              <span class="dock-label">{$_('player.queue')}</span>
              {#if $isQueueVisible}
                <span class="dock-active-indicator" aria-hidden="true"></span>
              {/if}
            </button>
          </div>
        </div>
      {/if}
    </div>
    {:else}
      <!-- Desktop layout (enhanced 2-column) -->
      <div class="desktop-container">
        <!-- Header action buttons (top right) -->
        <div class="desktop-top-actions">
          <button
            class="desktop-close-btn"
            class:active={showMeshSettings}
            on:click={(e) => {
              e.stopPropagation();
              meshSettingsInitialTab = "background";
              showMeshSettings = !showMeshSettings;
            }}
            aria-label="Fullscreen appearance and layout settings"
            aria-pressed={showMeshSettings}
            title="Customize Fullscreen"
          >
            <Icon name="settings" size={18} />
          </button>
          <button
            class="desktop-close-btn"
            class:active={$isStatsForNerdsOpen}
            on:click={(e) => { e.stopPropagation(); isStatsForNerdsOpen.update(v => !v); }}
            aria-label="Stats for Nerds"
            aria-pressed={$isStatsForNerdsOpen}
            title="Stats for Nerds (Ctrl+I)"
          >
            <Icon name="activity" size={19} />
          </button>
          <button
            class="desktop-close-btn"
            on:click={toggleFullScreen}
            aria-label="Close FullScreen"
            title={$_('common.close')}
          >
            <Icon name="x" size={22} />
          </button>
        </div>

        <div
          class="desktop-content"
          class:pane-right={$fullscreenLayout.desktopPaneOrder === "player-right"}
          class:pane-centered={$fullscreenLayout.desktopPaneOrder === "centered"}
        >
          <!-- Player Pane: Reorderable & toggleable blocks -->
          <div
            class="desktop-left"
            class:align-left={$fullscreenLayout.desktopAlignment === "left"}
            class:align-center={$fullscreenLayout.desktopAlignment === "center"}
            class:art-size-small={$fullscreenLayout.desktopArtworkSize === "small"}
            class:art-size-large={$fullscreenLayout.desktopArtworkSize === "large"}
          >
            {#each $fullscreenLayout.desktopBlocks as block (block.id)}
              {#if block.visible}
                {#if block.id === "artwork"}
                  <div class="desktop-art-section">
                    <div
                      class="desktop-art-wrapper shadow-lg"
                      class:vinyl-spin={isVinylShape && $isPlaying && !$theme.animation.reducedMotion}
                      bind:this={desktopArtWrapperEl}
                    >
                      {#if albumArt && !$failedImageUrls.has(albumArt)}
                        <img
                          src={albumArt}
                          alt="Album Art"
                          decoding="async"
                          on:load={() => clearImageFailed(albumArt)}
                          on:error={() => markImageFailed(albumArt)}
                        />
                      {:else}
                        <div class="art-placeholder large">
                          <Icon name="music" size={128} />
                        </div>
                      {/if}
                    </div>
                  </div>
                {:else if block.id === "trackInfo"}
                  <div class="desktop-track-details">
                    <div class="track-info-header">
                      <MarqueeText trigger="always" pauseOnHover="reset" resetKey={$currentTrack?.id} containerClass="title-marquee">
                        <h1 class="desktop-title">
                          {$currentTrack?.title || $_('player.unknownTitle')}
                        </h1>
                      </MarqueeText>
                    </div>

                    <ArtistLinks
                      artist={$currentTrack?.artist || $_('common.unknownArtist')}
                      artists={$currentTrack?.artists}
                      chipClass="desktop-subtitle"
                      wrapClass="artist-marquee"
                      marquee
                      marqueeTrigger="always"
                      resetKey={$currentTrack?.id}
                      on:select={(e) => {
                        toggleFullScreen();
                        goToArtistDetail(e.detail);
                      }}
                    />

                    {#if $currentTrack?.album}
                      {#if $currentTrack?.album_id}
                        <button
                          class="desktop-album-context"
                          on:click={() => {
                            $currentTrack?.album_id &&
                              (toggleFullScreen(),
                              goToAlbumDetail($currentTrack.album_id));
                          }}
                        >
                          {$currentTrack.album}
                        </button>
                      {:else}
                        <span class="desktop-album-context desktop-album-context--static">
                          {$currentTrack.album}
                        </span>
                      {/if}
                    {/if}
                  </div>
                {:else if block.id === "qualityRating"}
                  <div class="quality-badge-wrapper desktop-quality-badge desktop-block-slot">
                    <AudioQualityBadge variant="full" />
                    {#if $currentTrack && $currentTrack.id > 0}
                      <div class="fs-rating-wrap">
                        <StarRating
                          rating={currentParsedMeta.rating}
                          size={15}
                          disabled={savingFsRating}
                          onChange={handleFsRatingChange}
                        />
                      </div>
                    {/if}
                  </div>
                {:else if block.id === "actions"}
                  <div class="action-buttons desktop-block-slot">
                    <button
                      class="action-btn"
                      class:active={$currentTrack
                        ? $likedTrackIds.has($currentTrack.id)
                        : false}
                      on:click={() => $currentTrack && toggleLike($currentTrack.id)}
                      aria-label="Like"
                      title={isCurrentLiked ? $_('player.removeFromLiked') : $_('player.addToLiked')}
                    >
                      {#if $currentTrack && $likedTrackIds.has($currentTrack.id)}
                        <Icon name="heart-filled" size={24} />
                      {:else}
                        <Icon name="heart" size={24} />
                      {/if}
                    </button>
                    <button
                      class="action-btn"
                      on:click={(e) => showTrackMenu(e, true)}
                      aria-label="Add to Playlist"
                      title={$_('contextMenu.addToPlaylist')}
                    >
                      <Icon name="plus" size={24} />
                    </button>
                    <button
                      class="action-btn"
                      on:click={(e) => showTrackMenu(e)}
                      aria-label="More Options"
                      title="More Options"
                    >
                      <Icon name="more-horizontal" size={24} />
                    </button>
                    <button
                      class="action-btn connect-btn"
                      class:active={connectedDevices > 0}
                      on:click={() => (showConnectPanel = !showConnectPanel)}
                      aria-label="Connect"
                      title={$_('connect.title')}
                    >
                      <Icon name="connect" size={24} />
                      {#if connectedDevices > 0}
                        <div class="device-dot"></div>
                      {/if}
                    </button>
                  </div>
                {:else if block.id === "scrubber"}
                  <FullScreenPlaybackControls part="scrubber" />
                {:else if block.id === "controls"}
                  <FullScreenPlaybackControls part="controls" />
                {:else if block.id === "lyricsPreview" && $lyricsData?.lines?.length}
                  <div class="desktop-lyrics-preview desktop-block-slot">
                    {#each [$activeLine - 1, $activeLine, $activeLine + 1].filter((idx) => idx >= 0 && idx < $lyricsData.lines.length) as lineIdx (lineIdx)}
                      <div class="desktop-lyrics-preview-line" class:current={lineIdx === $activeLine}>
                        {$lyricsData.lines[lineIdx]?.text}
                      </div>
                    {/each}
                  </div>
                {/if}
              {/if}
            {/each}
          </div>

          <!-- Right Area: Tabbed Content (Lyrics/Queue) -->
          {#if $fullscreenLayout.desktopPaneOrder !== "centered"}
          <div class="desktop-right">
            <div
              class="desktop-right-header"
              class:header-centered={$lyricsRenderMode === "dynamic" && activeTab === "lyrics"}
            >
              <div class="tab-switcher">
                <button
                  class="tab-btn"
                  class:active={activeTab === "lyrics"}
                  on:click={() => (activeTab = "lyrics")}>{$_('player.lyrics')}</button
                >
                <button
                  class="tab-btn"
                  class:active={activeTab === "queue"}
                  on:click={() => (activeTab = "queue")}>{$_('player.queue')}</button
                >
              </div>
              {#if activeTab === "lyrics" && $lyricsData?.lines && $lyricsData.lines.length > 0 && $lyricsScriptInfo.canRomanize}
                <button
                  type="button"
                  class="fs-romanize-btn"
                  class:active={$lyricsRomanizationEnabled}
                  class:loading={$lyricsRomanizationLoading}
                  aria-pressed={$lyricsRomanizationEnabled}
                  aria-busy={$lyricsRomanizationLoading}
                  aria-label={$_('lyrics.romanize', { default: 'Romanize lyrics' })}
                  title={$_('lyrics.romanize', { default: 'Romanize lyrics' })}
                  on:click={toggleLyricsRomanization}
                >
                  <span aria-hidden="true">{$lyricsScriptInfo.badge ?? 'Aa'}</span>
                </button>
              {/if}
            </div>

            <div class="tab-content-wrapper">
              {#if activeTab === "lyrics"}
                <div class="desktop-lyrics-container" in:fade>
                  {#if $lyricsData?.lines && $lyricsData.lines.length > 0}
                    <LyricsView
                      transparent
                      reducedMotion={isAndroid}
                      style={`--lyrics-content-padding: ${$lyricsRenderMode === "dynamic" ? "2rem 1.5rem" : "2rem 2.5rem 2rem 0.25rem"}; --lyrics-font-size: clamp(22px, 2.5vh, 34px); --lyrics-active-font-size: clamp(25px, 2.9vh, 40px); --lyrics-line-padding: 0.75rem 0; --label-beam-max-width: 230px; ` + lyricsDarkPalette}
                    />
                  {:else}
                    <div class="no-lyrics-desktop">
                      <p>{$_('lyrics.unavailableTrack')}</p>
                    </div>
                  {/if}
                </div>
              {:else if activeTab === "queue"}
                <div class="desktop-queue-container" in:fade>
                  <QueuePanel hideheader={true} forceVisible={true} />
                </div>
              {/if}
            </div>
          </div>
          {/if}
        </div>
      </div>
    {/if}
  </div>
{/if}

{#if $isFullScreen && $isMobile && showMobileMenu}
  <FullScreenMobileBottomSheet
    bind:showMobileMenu
    bind:showConnectPanel
    on:trackInfo={() => {
      showMobileMenu = false;
      showMetadataModal = true;
    }}
    on:equalizer={openEqualizerSettings}
    on:lyricCard={() => {
      showMobileMenu = false;
      showLyricCardModal = true;
    }}
    on:customizeLayout={() => {
      showMobileMenu = false;
      meshSettingsInitialTab = "layout";
      showMeshSettings = true;
    }}
    {albumArt}
  />
{/if}

{#if $isFullScreen && showLyricCardModal}
  <LyricCardModal
    bind:open={showLyricCardModal}
    onClose={() => (showLyricCardModal = false)}
  />
{/if}

{#if showMetadataModal && $currentTrack}
  <MetadataModal
    track={$currentTrack}
    onClose={() => (showMetadataModal = false)}
  />
{/if}

{#if showConnectPanel}
  <ConnectPanel on:close={() => (showConnectPanel = false)} />
{/if}

<style>
  .fullscreen-player {
    --fs-text: #ffffff;
    --fs-text-muted: rgba(255, 255, 255, 0.72);
    --fs-text-subdued: rgba(255, 255, 255, 0.45);
    --fs-surface: rgba(255, 255, 255, 0.1);
    --fs-surface-hover: rgba(255, 255, 255, 0.18);

    position: fixed;
    inset: 0;
    z-index: var(--z-fullscreen, 2000);
    background-color: #000000;
    color: var(--fs-text);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .fullscreen-player.mobile-mode {
    --fs-text: #ffffff;
    --fs-text-muted: rgba(255, 255, 255, 0.74);
    --fs-text-subdued: rgba(255, 255, 255, 0.48);
    --fs-surface: rgba(255, 255, 255, 0.08);
    --fs-surface-hover: rgba(255, 255, 255, 0.16);
    --fs-border: rgba(255, 255, 255, 0.10);
    background-color: transparent;
  }

  .mobile-dismiss-scrim {
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.72);
    z-index: 1;
    pointer-events: none;
    transition: opacity 0.08s linear;
  }

  .desktop-top-actions {
    position: absolute;
    top: 20px;
    right: 20px;
    display: flex;
    align-items: center;
    gap: 8px;
    z-index: 100;
  }

  /* Animated blurred background */
  .backdrop-layer {
    position: absolute;
    inset: 0;
    background:
      radial-gradient(ellipse at 20% 50%, rgba(0, 0, 0, 0.15) 0%, transparent 60%),
      radial-gradient(ellipse at 80% 20%, rgba(0, 0, 0, 0.1) 0%, transparent 50%),
      linear-gradient(to bottom, rgba(10, 10, 10, 0.3) 0%, rgba(10, 10, 10, 0.85) 100%);
    z-index: 1;
    pointer-events: none;
  }

  .mobile-player-container .backdrop-layer {
    background: linear-gradient(
      to bottom,
      rgba(8, 8, 10, 0.08) 0%,
      rgba(8, 8, 10, 0.20) 52%,
      rgba(8, 8, 10, 0.46) 100%
    );
  }

  /* Shared UI Elements */
  .art-placeholder {
    width: 100%;
    height: 100%;
    background-color: rgba(255, 255, 255, 0.05);
    display: flex;
    align-items: center;
    justify-content: center;
    color: rgba(255, 255, 255, 0.3);
  }

  /* Desktop Redesign Styles */
  .desktop-container {
    flex: 1;
    display: flex;
    flex-direction: column;
    padding: 1.5rem 4rem;
    position: relative;
    z-index: 10;
    height: 100%;
    overflow: hidden;
  }

  .desktop-close-btn {
    width: 40px;
    height: 40px;
    border-radius: 50%;
    background: rgba(255, 255, 255, 0.11);
    border: 1px solid rgba(255, 255, 255, 0.14);
    box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.12);
    display: flex;
    align-items: center;
    justify-content: center;
    color: rgba(255, 255, 255, 0.86);
    cursor: pointer;
    transition: background-color 0.18s ease, border-color 0.18s ease, color 0.18s ease, transform 0.18s ease;
  }

  .desktop-close-btn:hover {
    background: rgba(255, 255, 255, 0.2);
    border-color: rgba(255, 255, 255, 0.24);
    color: #fff;
    transform: scale(1.06);
  }

  .desktop-close-btn.active {
    background: rgba(255, 255, 255, 0.24);
    border-color: rgba(255, 255, 255, 0.34);
    color: #fff;
  }

  .desktop-content {
    flex: 1;
    display: grid;
    grid-template-columns: minmax(360px, 440px) 1fr;
    gap: clamp(2.5rem, 5vw, 5rem);
    align-items: center;
    max-width: 1800px;
    margin: 0 auto;
    width: 100%;
    height: 100%;
    overflow: hidden;
  }

  .desktop-left {
    display: flex;
    flex-direction: column;
    justify-content: safe center;
    align-items: center;
    max-height: 100%;
    gap: clamp(0.85rem, 1.9vh, 1.4rem);
    padding: 0.75rem 0 0.75rem 24px;
    width: 100%;
  }

  /* Each section in the left panel shares the same max-width for uniformity */
  .desktop-track-details,
  .desktop-playback-area {
    width: 100%;
    max-width: 440px;
  }

  .desktop-art-section {
    width: 100%;
    max-width: clamp(270px, 37vh, 380px);
    aspect-ratio: 1;
    position: relative;
    flex-shrink: 0;
    margin-bottom: 4px;
  }

  .desktop-art-wrapper {
    width: 100%;
    height: 100%;
    border-radius: var(--cover-radius, 14px);
    overflow: hidden;
    background: var(--bg-surface);
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.58), 0 6px 20px rgba(0, 0, 0, 0.34);
  }

  /* Custom Fullscreen Layout Overrides (Desktop + Mobile + Vinyl Spin) */
  .desktop-content.pane-right {
    grid-template-columns: 1fr minmax(360px, 440px);
  }
  .desktop-content.pane-right .desktop-left {
    order: 2;
    padding-left: 0;
    padding-right: 24px;
  }
  .desktop-content.pane-right .desktop-right {
    order: 1;
  }
  .desktop-content.pane-centered {
    grid-template-columns: minmax(340px, 520px);
    justify-content: center;
  }
  .desktop-content.pane-centered .desktop-left {
    padding-left: 0;
    justify-content: center;
  }

  .desktop-left {
    overflow-y: auto;
    scrollbar-width: none;
  }
  .desktop-left::-webkit-scrollbar {
    display: none;
  }

  .desktop-left.align-left {
    align-items: flex-start;
  }
  .desktop-left.align-left .desktop-track-details,
  .desktop-left.align-left .track-info-header,
  .desktop-left.align-left .desktop-quality-badge,
  .desktop-left.align-left .action-buttons {
    align-items: flex-start;
    justify-content: flex-start;
    text-align: left;
  }
  .desktop-left.align-center {
    align-items: center;
  }
  .desktop-left.align-center .desktop-track-details,
  .desktop-left.align-center .desktop-lyrics-preview {
    align-items: center;
    text-align: center;
  }
  .desktop-left.align-center .track-info-header,
  .desktop-left.align-center .desktop-quality-badge,
  .desktop-left.align-center .action-buttons {
    justify-content: center;
  }
  .desktop-left.align-center .desktop-album-context {
    text-align: center;
  }
  .desktop-left.art-size-small .desktop-art-section {
    max-width: clamp(190px, 25vh, 250px);
    margin-bottom: 2px;
  }
  .desktop-left.art-size-large .desktop-art-section {
    max-width: clamp(320px, 47vh, 460px);
  }

  .desktop-block-slot {
    width: 100%;
    max-width: 440px;
  }

  .desktop-lyrics-preview {
    padding: 10px 14px;
    border-radius: var(--radius-md, 10px);
    background: rgba(255, 255, 255, 0.07);
    border: 1px solid rgba(255, 255, 255, 0.09);
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-family: var(--font-lyrics, var(--font-ui));
  }
  .desktop-lyrics-preview-line {
    font-size: calc(0.88rem * var(--lyrics-scale, 1));
    color: rgba(255, 255, 255, 0.48);
    line-height: 1.4;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .desktop-lyrics-preview-line.current {
    font-size: calc(0.98rem * var(--lyrics-scale, 1));
    font-weight: 700;
    color: #ffffff;
  }

  /* Mobile customizable portrait layout helpers */
  .mobile-view .player-controls.portrait-reorder {
    display: contents;
  }
  .mobile-quality-block {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }
  .mobile-view.mobile-align-center .track-info,
  .mobile-view.mobile-align-center .track-title-meta,
  .mobile-view.mobile-align-center .compact-lyrics-mobile {
    align-items: center;
    text-align: center;
  }
  .mobile-view.mobile-align-center .track-title-row,
  .mobile-view.mobile-align-center .mobile-quality-block {
    justify-content: center;
  }
  .mobile-view.wide-pane-right {
    direction: rtl;
  }
  .mobile-view.wide-pane-right > * {
    direction: ltr;
  }

  /* Cover shape & vinyl spin on fullscreen artwork */
  :global(html[data-cover-shape="vinyl"]) .desktop-art-wrapper,
  :global(html[data-cover-shape="vinyl"]) .mobile-view .art-container {
    border-radius: 50% !important;
  }
  :global(html[data-cover-shape="square"]) .desktop-art-wrapper,
  :global(html[data-cover-shape="square"]) .mobile-view .art-container {
    border-radius: 0px !important;
  }
  :global(html[data-cover-shape="circle"]) .desktop-art-wrapper,
  :global(html[data-cover-shape="circle"]) .mobile-view .art-container {
    border-radius: 50% !important;
  }

  .vinyl-spin img {
    animation: fs-vinyl-spin 18s linear infinite;
  }

  @keyframes fs-vinyl-spin {
    from { transform: rotate(0deg); }
    to { transform: rotate(360deg); }
  }

  :global(html[data-reduced-motion="true"]) .vinyl-spin img {
    animation: none;
  }

  @media (prefers-reduced-motion: reduce) {
    .vinyl-spin img {
      animation: none;
    }
  }

  .desktop-art-wrapper img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .desktop-track-details {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-bottom: 2px;
  }

  .fullscreen-player :global(.title-marquee) {
    width: 100%;
    flex: none;
  }

  .desktop-album-context {
    margin: 0.15rem 0 0;
    font-size: 0.95rem;
    line-height: var(--line-height-tight);
    color: rgba(255, 255, 255, 0.64);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    background: none;
    border: none;
    padding: 0;
    text-align: left;
    cursor: pointer;
    transition: color 0.15s ease;
  }

  .desktop-album-context:hover {
    color: #fff;
  }

  .desktop-album-context--static {
    display: block;
    cursor: default;
  }

  .desktop-album-context--static:hover {
    color: rgba(255, 255, 255, 0.64);
  }

  .quality-badge-wrapper {
    display: flex;
    align-items: center;
  }

  .desktop-quality-badge {
    gap: 10px;
    margin-top: 0;
    margin-bottom: 0;
  }

  .mobile-quality-badge :global(.audio-quality-badge) {
    background: rgba(255, 255, 255, 0.1);
    border-color: rgba(255, 255, 255, 0.16);
    color: rgba(255, 255, 255, 0.86);
  }

  .mobile-quality-badge :global(.audio-quality-badge.clickable:hover) {
    background: rgba(255, 255, 255, 0.16);
    border-color: rgba(255, 255, 255, 0.28);
    color: #ffffff;
  }

  .mobile-view .track-title-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--spacing-sm);
    width: 100%;
  }

  .track-info-header {
    display: flex;
    align-items: flex-start;
    justify-content: flex-start;
    width: 100%;
    gap: 0.5rem;
  }

  .desktop-title {
    font-size: 2.5rem;
    font-weight: 800;
    margin: 0;
    letter-spacing: -0.02em;
    color: #fff;
    white-space: nowrap;
  }

  .fullscreen-player :global(.desktop-subtitle) {
    font-size: 1.25rem;
    color: rgba(255, 255, 255, 0.6);
    background: none;
    border: none;
    padding: 0;
    cursor: pointer;
    transition: color 0.2s;
    text-align: left;
    white-space: nowrap;
    display: block;
    width: max-content;
  }

  .fullscreen-player :global(.desktop-subtitle:hover) {
    color: #fff;
  }

  /* Marquee Styles */
  .fullscreen-player :global(.title-marquee),
  .fullscreen-player :global(.artist-marquee) {
    flex: 1;
    position: relative;
    mask-image: linear-gradient(
      to right,
      black 0%,
      black 95%,
      transparent 100%
    );
    -webkit-mask-image: linear-gradient(
      to right,
      black 0%,
      black 95%,
      transparent 100%
    );
  }

  .fullscreen-player :global(.artist-marquee) {
    margin-top: 0.25rem;
  }

  .action-buttons {
    display: flex;
    gap: 12px;
    flex-shrink: 0;
    margin-top: 2px;
    justify-content: flex-start;
  }

  .action-btn {
    width: 46px;
    height: 46px;
    border-radius: 50%;
    background: rgba(255, 255, 255, 0.08);
    color: rgba(255, 255, 255, 0.7);
    display: flex;
    align-items: center;
    justify-content: center;
    border: none;
    cursor: pointer;
    transition: background-color 0.2s var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1)), border-color 0.2s var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1)), color 0.2s var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1)), opacity 0.2s var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1)), transform 0.2s var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1));
  }

  .action-btn :global(svg) {
    width: 22px;
    height: 22px;
  }

  .action-btn:hover {
    background: rgba(255, 255, 255, 0.15);
    color: #fff;
    transform: translateY(-2px);
  }

  .action-btn.active {
    color: #ffffff;
    background: rgba(255, 255, 255, 0.22);
  }

  @media (max-height: 900px) {
    .desktop-left {
      gap: clamp(0.65rem, 1.5vh, 1rem);
      padding-top: 0.4rem;
      padding-bottom: 0.4rem;
    }

    .desktop-title {
      font-size: clamp(1.85rem, 3.6vh, 2.35rem);
    }

    .fullscreen-player :global(.desktop-subtitle) {
      font-size: 1.08rem;
    }
  }

  /* Right column styles (Tabs & Content) */
  .desktop-right {
    height: 100%;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    max-height: 100%;
    min-width: 0;
  }

  .desktop-right-header {
    display: flex;
    align-items: center;
    gap: 10px;
    align-self: flex-start;
    margin-bottom: 1.25rem;
  }

  .desktop-right-header.header-centered {
    align-self: center;
  }

  .tab-switcher {
    display: flex;
    gap: 2px;
    background: rgba(255, 255, 255, 0.1);
    border: 1px solid rgba(255, 255, 255, 0.12);
    box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.1);
    padding: 3px;
    border-radius: 999px;
  }

  .fs-romanize-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    height: 34px;
    min-width: 42px;
    padding: 0 12px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.45);
    background: rgba(255, 255, 255, 0.08);
    color: rgba(255, 255, 255, 0.88);
    font-size: 0.78rem;
    font-weight: 700;
    letter-spacing: 0.02em;
    cursor: pointer;
    flex-shrink: 0;
    transition: background-color 0.2s ease, border-color 0.2s ease, color 0.2s ease, opacity 0.2s ease;
  }

  .fs-romanize-btn:hover:not(.active) {
    background: rgba(255, 255, 255, 0.16);
    border-color: rgba(255, 255, 255, 0.7);
    color: #ffffff;
  }

  .fs-romanize-btn.active {
    background: #ffffff;
    border-color: #ffffff;
    color: #111113;
  }

  .fs-romanize-btn.loading {
    opacity: 0.75;
    cursor: progress;
  }

  .fs-romanize-btn:focus-visible {
    outline: 2px solid #ffffff;
    outline-offset: 2px;
  }

  .tab-btn {
    background: none;
    border: none;
    color: rgba(255, 255, 255, 0.5);
    padding: 0.4rem 1.1rem;
    border-radius: 999px;
    font-weight: var(--font-weight-semibold);
    font-size: 0.88rem;
    cursor: pointer;
    position: relative;
    transition: color 0.2s ease, background 0.2s ease;
  }

  .tab-btn:hover {
    color: rgba(255, 255, 255, 0.8);
  }

  .tab-btn.active {
    background: rgba(255, 255, 255, 0.14);
    color: #fff;
  }

  .tab-content-wrapper {
    flex: 1;
    overflow: hidden;
    position: relative;
    border-radius: 24px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    justify-content: center;
  }

  /*
   * lyrics rendering (proximity grading, word/syllable sync, alignment,
   * section labels, scrolling) now lives in LyricsView.svelte
   * this is just a sizing wrapper around it
   */
  .desktop-lyrics-container {
    height: 100%;
    width: 100%;
    display: flex;
    flex-direction: column;
  }

  .no-lyrics-desktop {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    height: 100%;
    color: rgba(255, 255, 255, 0.2);
    font-size: 1.25rem;
    gap: 1rem;
  }

  /* Queue Content Styling */
  .desktop-queue-container {
    height: 100%;
    overflow: hidden;
    background: rgba(255, 255, 255, 0.03);
    border-radius: 20px;
    border: 1px solid rgba(255, 255, 255, 0.06);
    display: flex;
    flex-direction: column;
  }

  /* Deeply integrated QueuePanel overrides */
  :global(.desktop-queue-container .queue-panel) {
    background: transparent !important;
    border: none !important;
    width: 100% !important;
    max-width: none !important;
    height: 100% !important;
    position: relative !important;
    inset: auto !important;
    box-shadow: none !important;
    z-index: 1 !important;
    top: 0 !important;
  }

  :global(.desktop-queue-container .queue-content) {
    padding: 1.5rem !important;
  }

  /* Mobile View Fixes */
  .mobile-player-container {
    width: 100%;
    height: 100%;
    display: flex;
    flex-direction: column;
    position: relative;
    z-index: 10;
    touch-action: pan-y;
    background-color: #000000;
    overflow: hidden;
    box-shadow: 0 -12px 40px rgba(0, 0, 0, 0.55);
  }

  .mobile-player-container.is-dragging {
    border-top-left-radius: 24px;
    border-top-right-radius: 24px;
    will-change: transform;
  }

  .mobile-header-zone {
    width: 100%;
    flex-shrink: 0;
    z-index: 100;
    touch-action: pan-y;
  }

  .mobile-drag-pill {
    width: 36px;
    height: 4px;
    background: var(--fs-surface-hover);
    border-radius: 2px;
    margin: calc(var(--safe-area-top, 0px) + 8px) auto 0;
  }

  .mobile-header {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: center;
    gap: 8px;
    padding: 0.25rem calc(8px + var(--safe-area-right, 0px)) 0.25rem calc(8px + var(--safe-area-left, 0px));
    z-index: 100;
  }

  .header-back-btn {
    justify-self: start;
  }

  .mobile-header-actions {
    justify-self: end;
    display: inline-flex;
    align-items: center;
    gap: 2px;
  }

  .chevron-btn.header-queue-btn.active {
    color: var(--accent-primary);
  }

  .chevron-btn {
    background: none;
    border: none;
    color: var(--fs-text);
    cursor: pointer;
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border-radius: var(--radius-full);
    padding: 0;
    flex-shrink: 0;
  }

  .chevron-btn.header-back-btn,
  .chevron-btn.header-queue-btn,
  .chevron-btn.header-more-btn {
    width: 48px;
    height: 48px;
    min-width: 48px;
    min-height: 48px;
  }

  .now-playing-label {
    flex: 1;
    text-align: center;
    text-transform: uppercase;
    font-size: 0.72rem;
    font-weight: var(--font-weight-bold);
    letter-spacing: 0.08em;
    color: var(--fs-text-muted);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .player-content.mobile-view {
    position: relative;
    flex: 1;
    min-height: 0;
    width: 100%;
    max-width: 520px;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    justify-content: safe center;
    padding: 0.25rem calc(20px + var(--safe-area-right, 0px)) 0.5rem calc(20px + var(--safe-area-left, 0px));
    gap: clamp(0.6rem, 1.6dvh, 1.15rem);
    z-index: 10;
    overflow-x: hidden;
    overflow-y: auto;
    scrollbar-width: none;
  }

  .player-content.mobile-view::-webkit-scrollbar {
    display: none;
  }

  .player-content.mobile-view.has-compact-lyrics {
    gap: clamp(0.35rem, 1.05dvh, 0.75rem);
    padding-bottom: clamp(10px, 1.4dvh, 16px);
  }

  .player-content.mobile-view.has-compact-lyrics .art-container {
    width: min(100%, 28dvh);
  }

  @media (max-height: 700px) {
    .player-content.mobile-view.has-compact-lyrics .art-container {
      width: min(100%, 23dvh);
    }
  }

  .player-content.mobile-view.lyrics-mode {
    justify-content: flex-start;
    gap: 0.5rem;
    padding-bottom: 0;
    overflow-y: hidden;
  }

  /* Keep outgoing elements out of flex flow during portrait player <-> lyrics transitions */
  .player-content.mobile-view.lyrics-mode > .art-container,
  .player-content.mobile-view.lyrics-mode > .track-info,
  .player-content.mobile-view.lyrics-mode > .player-controls,
  .player-content.mobile-view.lyrics-mode > .compact-lyrics-mobile {
    position: absolute;
    left: calc(20px + var(--safe-area-left, 0px));
    right: calc(20px + var(--safe-area-right, 0px));
    pointer-events: none;
  }

  .player-content.mobile-view.lyrics-mode > .art-container {
    top: 4%;
    margin: 0 auto;
  }

  .player-content.mobile-view.lyrics-mode > .track-info {
    top: 52%;
  }

  .player-content.mobile-view.lyrics-mode > .player-controls {
    bottom: 120px;
  }

  .player-content.mobile-view.lyrics-mode > .compact-lyrics-mobile {
    bottom: 12px;
  }

  .player-content.mobile-view:not(.compact-landscape):not(.wide-mobile):not(.lyrics-mode) > .mobile-mini-header {
    position: absolute;
    top: 0.25rem;
    left: calc(20px + var(--safe-area-left, 0px));
    right: calc(20px + var(--safe-area-right, 0px));
    pointer-events: none;
    z-index: 15;
  }

  .player-content.mobile-view:not(.compact-landscape):not(.wide-mobile):not(.lyrics-mode) > .mobile-lyrics-wrapper {
    position: absolute;
    top: 68px;
    bottom: 132px;
    left: calc(20px + var(--safe-area-left, 0px));
    right: calc(20px + var(--safe-area-right, 0px));
    pointer-events: none;
    z-index: 15;
  }

  .player-content.mobile-view:not(.compact-landscape):not(.wide-mobile):not(.lyrics-mode) > .mobile-compact-controls {
    position: absolute;
    bottom: 0.5rem;
    left: calc(20px + var(--safe-area-left, 0px));
    right: calc(20px + var(--safe-area-right, 0px));
    pointer-events: none;
    z-index: 15;
  }

  .player-content.mobile-view.compact-landscape {
    display: grid;
    grid-template-columns: minmax(150px, 38%) 1fr;
    grid-template-rows: auto auto;
    align-content: center;
    align-items: center;
    column-gap: 1.5rem;
    row-gap: 0.5rem;
    max-width: 860px;
    overflow-y: hidden;
  }

  .player-content.mobile-view.compact-landscape .art-container {
    grid-column: 1;
    grid-row: 1 / 3;
    width: min(100%, 52dvh, 240px);
    margin: 0 auto;
  }

  .player-content.mobile-view.compact-landscape .track-info {
    grid-column: 2;
    grid-row: 1;
    align-self: end;
  }

  .player-content.mobile-view.compact-landscape .player-controls {
    grid-column: 2;
    grid-row: 2;
    align-self: start;
  }

  .player-content.mobile-view.compact-landscape .mobile-lyrics-wrapper {
    grid-column: 2;
    grid-row: 1 / 3;
    height: 100%;
    min-height: 0;
    max-height: 100%;
  }

  .player-content.mobile-view.wide-mobile {
    display: grid;
    grid-template-columns: minmax(260px, 42%) 1fr;
    grid-template-rows: minmax(0, 1fr) auto auto auto minmax(0, 1fr);
    align-items: center;
    column-gap: clamp(1.75rem, 3.5vw, 3.5rem);
    row-gap: 0.85rem;
    max-width: 1120px;
    overflow: hidden;
    padding: 0.5rem calc(clamp(1.25rem, 3vw, 3rem) + var(--safe-area-right, 0px)) calc(12px + var(--safe-area-bottom, 0px)) calc(clamp(1.25rem, 3vw, 3rem) + var(--safe-area-left, 0px));
  }

  .player-content.mobile-view.wide-mobile .art-container {
    grid-column: 1;
    grid-row: 2;
    width: min(100%, 40dvh, 360px);
    height: auto;
    margin: 0 auto;
  }

  .player-content.mobile-view.wide-mobile .track-info {
    grid-column: 1;
    grid-row: 3;
  }

  .player-content.mobile-view.wide-mobile .player-controls {
    grid-column: 1;
    grid-row: 4;
  }

  .player-content.mobile-view.wide-mobile .mobile-lyrics-wrapper {
    grid-column: 2;
    grid-row: 1 / 6;
    height: 100%;
    min-height: 0;
    max-height: 100%;
  }

  :global(html.layout-wide-mobile) .mobile-header {
    width: 100%;
    max-width: 1120px;
    margin: 0 auto;
    padding: 0.5rem calc(clamp(1.25rem, 3vw, 3rem) + var(--safe-area-right, 0px)) 0.5rem calc(clamp(1.25rem, 3vw, 3rem) + var(--safe-area-left, 0px));
  }

  :global(html.layout-compact-landscape) .mobile-drag-pill {
    margin-top: calc(var(--safe-area-top, 0px) + 4px);
  }

  :global(html.layout-compact-landscape) .mobile-header {
    width: 100%;
    max-width: 860px;
    margin: 0 auto;
    padding: 0 calc(12px + var(--safe-area-right, 0px)) 0 calc(12px + var(--safe-area-left, 0px));
  }

  @media (min-width: 768px) {
    .player-content.mobile-view:not(.compact-landscape):not(.wide-mobile) {
      max-width: 580px;
      gap: clamp(0.85rem, 2dvh, 1.5rem);
    }

    :global(html.layout-mobile:not(.layout-compact-landscape):not(.layout-wide-mobile)) .mobile-header {
      width: 100%;
      max-width: 620px;
      margin: 0 auto;
    }
  }

  .chevron-btn:focus-visible,
  .mobile-like-btn:focus-visible,
  .mobile-view .icon-btn:focus-visible,
  .mobile-view .play-btn.large:focus-visible,
  .mobile-view .progress-bar:focus-visible {
    outline: 2px solid var(--accent-primary);
    outline-offset: 2px;
  }

  .mobile-view .art-container {
    position: relative;
    width: min(100%, 40dvh);
    aspect-ratio: 1;
    border-radius: var(--cover-radius, 18px);
    overflow: hidden;
    margin: 0 auto;
    flex-shrink: 0;
    box-shadow: 0 14px 28px -8px rgba(0, 0, 0, 0.45);
    border: 1px solid var(--fs-border);
    transform: scale(0.90);
    transition: transform 0.42s var(--ease-spring-gentle, cubic-bezier(0.22, 1.12, 0.36, 1)),
                box-shadow 0.42s ease;
    will-change: transform, box-shadow;
  }

  @media (max-height: 700px) {
    .mobile-view:not(.compact-landscape):not(.wide-mobile) .art-container {
      width: min(100%, 34dvh);
    }
  }

  /* Explicit mobile artwork size overrides (higher specificity than base & compact-lyrics rules) */
  .player-content.mobile-view:not(.compact-landscape):not(.wide-mobile).art-size-small .art-container {
    width: min(62vw, 24dvh);
    max-width: 220px;
    max-height: 24dvh;
  }
  .player-content.mobile-view:not(.compact-landscape):not(.wide-mobile).has-compact-lyrics.art-size-small .art-container {
    width: min(54vw, 20dvh);
    max-width: 190px;
    max-height: 20dvh;
  }
  .player-content.mobile-view:not(.compact-landscape):not(.wide-mobile).art-size-large .art-container {
    width: min(92vw, 48dvh);
    max-width: 400px;
    max-height: 48dvh;
  }
  .player-content.mobile-view:not(.compact-landscape):not(.wide-mobile).has-compact-lyrics.art-size-large .art-container {
    width: min(84vw, 36dvh);
    max-width: 340px;
    max-height: 36dvh;
  }

  .mobile-view .art-container.playing {
    transform: scale(1);
    box-shadow: 0 22px 52px -10px rgba(0, 0, 0, 0.75);
  }

  .mobile-view .art-container.art-swiping {
    transition: none;
    will-change: transform;
  }

  .art-swipe-hint {
    position: absolute;
    top: 50%;
    transform: translateY(-50%);
    z-index: 12;
    width: 44px;
    height: 44px;
    border-radius: 50%;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgba(14, 14, 18, 0.72);
    color: rgba(255, 255, 255, 0.85);
    border: 1px solid rgba(255, 255, 255, 0.16);
    pointer-events: none;
    transition: background 140ms ease, transform 140ms ease;
  }

  .art-swipe-hint.left {
    left: 14px;
  }

  .art-swipe-hint.right {
    right: 14px;
  }

  .art-swipe-hint.ready {
    background: var(--accent-primary);
    color: var(--text-on-accent, #ffffff);
    border-color: var(--accent-primary);
    transform: translateY(-50%) scale(1.08);
  }

  @media (prefers-reduced-motion: reduce) {
    .mobile-view .art-container,
    .mobile-view .art-container.playing {
      transform: none !important;
      transition: none !important;
    }
  }

  .mobile-view .art-container img,
  .mobile-view .art-container .art-placeholder {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .mobile-view .track-info {
    text-align: left;
    flex-shrink: 0;
  }

  .mobile-view .track-title-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--spacing-sm);
    width: 100%;
  }

  .mobile-view .track-title-meta {
    display: flex;
    align-items: center;
    gap: var(--spacing-sm);
    min-width: 0;
    flex: 1;
  }

  .mobile-view :global(.mobile-title-marquee) {
    flex: 0 1 auto;
    min-width: 0;
  }

  .mobile-quality-badge {
    flex-shrink: 0;
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .desktop-quality-badge {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
  }

  .fs-rating-wrap,
  .fs-mobile-rating {
    display: inline-flex;
    align-items: center;
  }

  .mobile-view .track-title {
    white-space: nowrap;
    font-size: clamp(1.3rem, 2.8dvh, 1.65rem);
    font-weight: 800;
    letter-spacing: -0.02em;
    margin-bottom: 0.15rem;
    color: var(--fs-text);
  }

  .mobile-like-btn {
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
    border-radius: var(--radius-full);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: var(--fs-text-muted);
    background: none;
    border: none;
    cursor: pointer;
    flex-shrink: 0;
    padding: 0;
    transition: transform var(--transition-fast), color var(--transition-fast);
  }

  .mobile-like-btn.liked {
    color: var(--accent-primary);
    animation: heartPop 0.32s var(--ease-spring-snappy, cubic-bezier(0.34, 1.56, 0.64, 1));
  }

  .mobile-like-btn:active {
    transform: scale(0.9);
  }

  .mobile-view :global(.track-artist) {
    font-size: 0.975rem;
    color: var(--fs-text-muted);
    background: none;
    border: none;
    min-height: 44px;
    padding: 4px;
    margin: -6px -4px;
    display: inline-flex;
    align-items: center;
  }

  .mobile-view .track-album {
    display: block;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 0.9rem;
    color: var(--fs-text-subdued);
    background: none;
    border: none;
    min-height: 44px;
    line-height: 44px;
    padding: 0 4px;
    margin: -8px -4px 0;
    cursor: pointer;
    text-align: left;
  }

  .mobile-view .track-album--static {
    display: block;
    cursor: default;
  }

  .mobile-view .player-controls {
    width: 100%;
    flex-shrink: 0;
  }

  .mobile-view .mobile-scrubber-stack {
    display: flex;
    flex-direction: column;
    gap: 0;
    margin-bottom: 0.65rem;
    width: 100%;
  }

  .mobile-view .progress-bar {
    width: 100%;
    height: 44px; /* 44dp touch hit area for effortless scrubbing */
    min-height: 44px;
    background: transparent;
    border-radius: 9999px;
    position: relative;
    display: flex;
    align-items: center;
    cursor: pointer;
    touch-action: none;
  }

  .mobile-view .scrubber-tooltip {
    position: absolute;
    top: -24px;
    transform: translateX(-50%);
    background: rgba(16, 16, 20, 0.94);
    color: var(--fs-text);
    padding: 3px 8px;
    border-radius: 6px;
    font-size: 0.72rem;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
    border: 1px solid var(--fs-border);
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.45);
    pointer-events: none;
    white-space: nowrap;
    z-index: 15;
  }

  .mobile-view .progress-buffered {
    position: absolute;
    top: 0;
    left: 0;
    bottom: 0;
    width: 100%;
    transform-origin: left center;
    background: rgba(255, 255, 255, 0.24);
    border-radius: 9999px;
    pointer-events: none;
    transition: transform 150ms linear;
  }

  .mobile-view .scrubber-meta-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-top: -2px;
    min-height: 20px;
  }

  .mobile-view .progress-track {
    width: 100%;
    height: 4px; /* hairline minimalist rest state */
    background: var(--fs-surface-hover);
    border-radius: 9999px;
    overflow: hidden;
    position: relative;
    transition: height 180ms cubic-bezier(0.2, 0.8, 0.2, 1);
  }

  .mobile-view .automix-cue-zone {
    position: absolute;
    right: 0;
    top: 0;
    bottom: 0;
    background: linear-gradient(to right, transparent, color-mix(in srgb, var(--accent-primary) 42%, transparent));
    border-left: 1.5px solid color-mix(in srgb, var(--accent-primary) 80%, #ffffff);
    pointer-events: none;
    border-radius: 0 9999px 9999px 0;
  }

  .mobile-view .progress-track.loading::after {
    content: "";
    position: absolute;
    inset: 0;
    background: linear-gradient(
      90deg,
      transparent 0%,
      color-mix(in srgb, var(--accent-primary) 65%, transparent) 50%,
      transparent 100%
    );
    animation: fs-loading-shimmer 1.15s ease-in-out infinite;
  }

  .fs-play-spinner {
    width: 28px;
    height: 28px;
    border: 3px solid currentColor;
    border-top-color: transparent;
    border-radius: 50%;
    animation: fs-spin 0.7s linear infinite;
  }

  @keyframes fs-spin {
    to {
      transform: rotate(360deg);
    }
  }

  @keyframes fs-loading-shimmer {
    0% {
      transform: translateX(-100%);
    }
    100% {
      transform: translateX(100%);
    }
  }

  .mobile-view .progress-bar.active-seeking .progress-track {
    height: 7px; /* reactive expansion on touch/scrub */
  }

  .mobile-view .progress-fill {
    width: 100%;
    height: 100%;
    transform-origin: left center;
    background: linear-gradient(
      90deg,
      var(--accent-primary) 0%,
      color-mix(in srgb, var(--accent-primary) 70%, var(--fs-text)) 50%,
      var(--accent-primary) 100%
    );
    border-radius: 9999px;
    position: relative;
    overflow: hidden;
    transition: transform 100ms linear;
  }

  .mobile-view .progress-bar.active-seeking .progress-fill {
    transition: none;
  }

  .mobile-view .progress-shimmer {
    position: absolute;
    inset: 0;
    background: linear-gradient(
      90deg,
      transparent 0%,
      rgba(255, 255, 255, 0.28) 50%,
      transparent 100%
    );
    animation: shimmer-sheen 3.2s infinite linear;
  }

  @keyframes shimmer-sheen {
    0% {
      transform: translate3d(-100%, 0, 0);
    }
    100% {
      transform: translate3d(100%, 0, 0);
    }
  }

  .mobile-view .progress-thumb {
    position: absolute;
    width: 14px;
    height: 14px;
    background: var(--fs-text);
    border-radius: 50%;
    transform: translateX(-50%) scale(1);
    top: 50%;
    margin-top: -7px;
    box-shadow: 0 0 10px rgba(0, 0, 0, 0.5), 0 0 8px var(--accent-primary);
    transition: transform 180ms var(--ease-spring-snappy, cubic-bezier(0.34, 1.56, 0.64, 1));
    opacity: 1;
    pointer-events: none;
  }

  .mobile-view .progress-bar.active-seeking .progress-thumb {
    transform: translateX(-50%) scale(1.42);
    box-shadow: 0 0 14px rgba(0, 0, 0, 0.6), 0 0 12px var(--accent-primary);
  }

  .mobile-view .time {
    font-size: var(--font-size-xs);
    font-variant-numeric: tabular-nums;
    letter-spacing: -0.01em;
    color: var(--fs-text-muted);
    min-width: 36px;
    transition: color 160ms ease;
  }

  .mobile-view .time.elapsed {
    justify-self: start;
  }

  .mobile-view .time.total {
    justify-self: end;
    text-align: right;
  }

  .mobile-view .time.elapsed.seeking {
    color: var(--fs-text);
  }

  .mobile-view .buttons {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
  }

  .mobile-view .icon-btn {
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
    color: var(--fs-text-muted);
    transition: transform var(--transition-fast) var(--ease-spring-snappy),
                opacity var(--transition-fast),
                color var(--transition-fast);
  }

  .mobile-view .icon-btn:active {
    transform: scale(0.88);
    opacity: 0.78;
  }

  .mobile-view .icon-pop {
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .mobile-view .icon-btn.large {
    width: 48px;
    height: 48px;
    min-width: 48px;
    min-height: 48px;
    color: var(--fs-text);
  }

  .mobile-view .icon-btn.active {
    color: var(--accent-primary);
  }

  .mobile-view .shuffle-repeat {
    position: relative;
  }


  .mobile-view .play-btn.large {
    width: 64px;
    height: 64px;
    background: var(--fs-text);
    color: #000000;
    border-radius: 50%;
    display: flex;
    align-items: center;
    justify-content: center;
    transition: transform 0.16s var(--ease-spring-snappy, cubic-bezier(0.34, 1.56, 0.64, 1)),
                background-color var(--transition-fast);
  }

  .mobile-view .play-btn.large:active {
    transform: scale(0.90);
  }

  .chevron-btn.more-btn {
    position: relative;
  }

  .chevron-btn.more-btn .device-dot {
    position: absolute;
    top: 9px;
    right: 9px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--accent-primary);
  }

  .mobile-mini-header {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    padding: 8px 10px;
    border-radius: 14px;
    background: var(--fs-surface);
    border: 1px solid var(--fs-border);
    cursor: pointer;
    flex-shrink: 0;
  }

  .mini-header-art {
    width: 44px;
    height: 44px;
    border-radius: 8px;
    overflow: hidden;
    flex-shrink: 0;
    background: rgba(255, 255, 255, 0.06);
  }

  .mini-header-art img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .mini-header-art-placeholder {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--fs-text-subdued);
  }

  .mini-header-meta {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .mini-header-title {
    font-size: 0.95rem;
    font-weight: 700;
    color: var(--fs-text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .mini-header-artist {
    font-size: 0.8rem;
    color: var(--fs-text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .mobile-compact-controls {
    width: 100%;
    flex-shrink: 0;
    padding: 2px 0 6px;
    border-top: 1px solid var(--fs-border);
  }

  .mobile-compact-controls .compact-scrubber {
    margin-bottom: 2px;
  }

  .compact-transport-buttons {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 28px;
  }

  .mobile-view .icon-btn.compact-skip-btn {
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
    color: var(--fs-text);
  }

  .mobile-view .play-btn.compact-play-btn {
    width: 48px;
    height: 48px;
    min-width: 48px;
    min-height: 48px;
    background: var(--fs-text);
    color: #000000;
    border-radius: 50%;
    display: flex;
    align-items: center;
    justify-content: center;
    border: none;
    cursor: pointer;
    transition: transform 0.16s var(--ease-spring-snappy, cubic-bezier(0.34, 1.56, 0.64, 1));
  }

  .mobile-view .play-btn.compact-play-btn:active {
    transform: scale(0.9);
  }

  .compact-spinner {
    width: 20px;
    height: 20px;
    border-width: 2.5px;
  }

  :global(.player-content.mobile-view.lyrics-mode .mobile-lyrics-wrapper .lyrics-content) {
    mask-image: linear-gradient(to bottom, transparent 0%, #000 6%, #000 90%, transparent 100%);
    -webkit-mask-image: linear-gradient(to bottom, transparent 0%, #000 6%, #000 90%, transparent 100%);
  }

  .mobile-bottom-dock {
    width: 100%;
    flex-shrink: 0;
    z-index: 20;
    padding: 8px calc(20px + var(--safe-area-right, 0px)) calc(10px + var(--safe-area-bottom, 0px)) calc(20px + var(--safe-area-left, 0px));
  }

  .mobile-bottom-dock.compact-dock {
    padding-top: 2px;
    padding-bottom: calc(6px + var(--safe-area-bottom, 0px));
  }

  .mobile-bottom-dock-inner {
    max-width: 360px;
    margin: 0 auto;
    display: grid;
    grid-template-columns: repeat(2, 1fr);
    align-items: center;
    gap: 8px;
  }

  .dock-action-btn {
    position: relative;
    min-height: 44px;
    padding: 6px 8px;
    border-radius: 12px;
    border: none;
    background: transparent;
    color: var(--fs-text-muted);
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 3px;
    cursor: pointer;
    transition: color 150ms ease, background 150ms ease, transform 150ms ease;
  }

  .mobile-bottom-dock.compact-dock .dock-action-btn {
    flex-direction: row;
    gap: 6px;
  }

  .dock-action-btn:active {
    transform: scale(0.94);
  }

  .dock-action-btn.active {
    color: var(--accent-primary);
    background: rgba(255, 255, 255, 0.06);
  }

  .dock-action-btn:focus-visible,
  .mobile-mini-header:focus-visible,
  .compact-lyrics-mobile:focus-visible {
    outline: 2px solid var(--accent-primary);
    outline-offset: 2px;
  }

  .dock-icon-wrap {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .dock-label {
    font-size: 0.7rem;
    font-weight: 600;
    letter-spacing: 0.01em;
  }

  .dock-active-indicator {
    position: absolute;
    bottom: 2px;
    width: 16px;
    height: 2.5px;
    border-radius: 9999px;
    background: var(--accent-primary);
  }

  .mobile-lyrics-wrapper {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    overflow: hidden;
    margin: 0;
  }

  .no-lyrics {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    color: var(--fs-text-subdued);
    text-align: center;
  }

  .mobile-lyrics-retry-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-height: 44px;
    gap: 6px;
    padding: 8px 16px;
    border-radius: var(--radius-full, 9999px);
    background: var(--fs-surface, rgba(255, 255, 255, 0.12));
    color: var(--fs-text, #ffffff);
    border: 1px solid var(--fs-border, rgba(255, 255, 255, 0.16));
    font-size: 0.82rem;
    font-weight: 600;
    cursor: pointer;
  }

  .mobile-lyrics-source-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 0 4px;
    overflow-x: auto;
    scrollbar-width: none;
    flex-shrink: 0;
  }

  .mobile-lyrics-source-bar::-webkit-scrollbar {
    display: none;
  }

  .mobile-source-pill {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    padding: 0 14px;
    min-height: 44px;
    min-width: 44px;
    border-radius: var(--radius-full, 9999px);
    border: 1px solid var(--fs-border, rgba(255, 255, 255, 0.16));
    background: var(--fs-surface, rgba(255, 255, 255, 0.08));
    color: var(--fs-text-muted, rgba(255, 255, 255, 0.78));
    font-size: 0.78rem;
    font-weight: 600;
    white-space: nowrap;
    cursor: pointer;
    flex-shrink: 0;
  }

  .mobile-source-pill.active {
    background: var(--accent-primary);
    border-color: var(--accent-primary);
    color: var(--text-on-accent, #ffffff);
  }

  .mobile-source-pill.romanize-pill {
    font-weight: 700;
    letter-spacing: 0.02em;
    border-color: rgba(255, 255, 255, 0.45);
  }

  .mobile-source-pill.romanize-pill.loading {
    opacity: 0.75;
    cursor: progress;
  }

  .mobile-source-pill:focus-visible {
    outline: 2px solid #ffffff;
    outline-offset: 2px;
  }

  .mobile-source-pill.retry-pill {
    padding: 0 12px;
  }

  .compact-lyrics-mobile {
    width: 100%;
    min-height: 76px;
    max-height: 104px;
    height: auto;
    flex-shrink: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 12px;
    margin-bottom: 2px;
    border-radius: 14px;
    background: var(--fs-surface);
    border: 1px solid var(--fs-border);
    color: var(--fs-text);
    text-align: left;
    line-height: 1.35;
    overflow: hidden;
    cursor: pointer;
    transition: background 150ms ease;
  }

  .compact-lyrics-mobile:active {
    background: var(--fs-surface-hover);
  }

  .compact-lyrics-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-shrink: 0;
  }

  .compact-lyrics-label {
    font-size: 0.68rem;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--fs-text-muted);
  }

  .compact-lyrics-expand {
    color: var(--fs-text-subdued);
    display: inline-flex;
    align-items: center;
  }

  .compact-lyrics-lines {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    justify-content: center;
    overflow: hidden;
    overflow-wrap: break-word;
    word-break: break-word;
  }

  .compact-line {
    transition: opacity var(--transition-normal), transform var(--transition-normal);
  }

  .compact-line.current {
    font-size: 1.05rem;
    font-weight: var(--font-weight-bold);
    color: var(--fs-text);
    opacity: 1;
    margin: 2px 0;
    display: -webkit-box;
    line-clamp: 2;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .compact-line.dimmed {
    font-size: 0.85rem;
    font-weight: var(--font-weight-medium);
    opacity: 0.55;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }


  .lyric-word {
    position: relative;
    display: inline-block;
    background-clip: text;
    -webkit-background-clip: text;
    -webkit-text-fill-color: transparent;
    color: transparent;
    background-image: linear-gradient(
      to right,
      #ffffff 0%,
      #ffffff calc(var(--word-progress, 0%) - 4%),
      rgba(255, 255, 255, 0.2) calc(var(--word-progress, 0%) + 4%),
      rgba(255, 255, 255, 0.2) 100%
    );
    transition: text-shadow 0.2s ease;
  }

  @media (prefers-reduced-motion: reduce) {
    .lyric-word {
      animation: none !important;
      transition: none !important;
    }
  }

  /*
   * Reduced-effects fallback (low-power devices or user-enabled reduced motion)
   */
  .fullscreen-player.reduced-effects-player :global(.title-marquee),
  .fullscreen-player.reduced-effects-player :global(.artist-marquee) {
    mask-image: none;
    -webkit-mask-image: none;
  }

  .fullscreen-player.reduced-effects-player .compact-line {
    transition: opacity 0.2s ease;
  }

  .fullscreen-player.reduced-effects-player .mobile-lyrics-wrapper {
    margin-top: 0;
    padding-bottom: 0.5rem;
  }
</style>
