<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, onDestroy } from "svelte";
  import { get } from "svelte/store";
  import { appSettings } from "$lib/stores/settings";
  import {
    theme,
    applyBackground,
    isSkinStudioOpen,
    closeSkinStudio,
  } from "$lib/stores/theme";
  import { applyEffect } from "$lib/services/effect-overlay";
  import { applySkinCss } from "$lib/services/skin-css";
  import { hydrateCustomFonts } from "$lib/services/custom-fonts";
  import { cleanupPlayer, initAudioBackend, currentTrack } from "$lib/stores/player";
  import {
    migrateCoversToFiles,
    isAndroid,
    isTauri,
    ensureAudioPermission,
    openAppSettings,
    initPlatformDetection,
    getIsLinux,
    listen,
  } from "$lib/api/tauri";
  import {
    initMobileDetection,
    isMobile,
    isIOSPlatform,
    useDesktopTitleBar,
    mobileSearchOpen,
    dispatchBackHandlers,
  } from "$lib/stores/mobile";
  import { edgeSwipeBack } from "$lib/actions/edgeSwipeBack";
  import { initDpadNavigation } from "$lib/utils/dpadNavigation";
  import { initAndroidNotification } from "$lib/services/android-notification";
  import { initConsoleCapture } from "$lib/services/console-capture";
  import { loadLikedTracks } from "$lib/stores/liked";
  import { updateTrackCoverPath } from "$lib/stores/library";
  import {
    goBack,
    goToArtistDetail,
    navigationHistory,
    currentView,
    cacheLastViewForNextLaunch,
  } from "$lib/stores/view";
  import {
    isFullScreen,
    closeFullScreen,
    isQueueVisible,
    contextMenu,
    isMiniPlayer,
    setMiniPlayer,
    isStatsForNerdsOpen,
    isStatsWrappedOpen,
    shareSongTrack,
    closeShareSongModal,
    shareCollectionTarget,
    closeShareCollectionModal,
    entityInfoTarget,
    closeEntityInfoModal,
  } from "$lib/stores/ui";
  import {
    confirmDialogStore,
    closeConfirmDialog,
    promptDialogStore,
    closePromptDialog,
  } from "$lib/stores/dialogs";
  import { pluginDrawerOpen } from "$lib/stores/plugin-drawer";
  import { searchQuery, clearSearch } from "$lib/stores/search";
  import { pluginStore } from "$lib/stores/plugin-store";
  import ConfirmDialog from "$lib/components/ConfirmDialog.svelte";
  import PromptDialog from "$lib/components/PromptDialog.svelte";
  import LazyComponent from "$lib/components/common/LazyComponent.svelte";
  import { IS_PLAYSTORE, showLoginModal, showUpgradeModal } from "$lib/stores/sync";
  const loadStatsForNerdsModal = () => import("$lib/components/StatsForNerdsModal.svelte");
  const loadSongCardModal = () => import("$lib/components/SongCardModal.svelte");
  const loadCollectionCardModal = () => import("$lib/components/CollectionCardModal.svelte");
  const loadEntityInfoModal = () => import("$lib/components/EntityInfoModal.svelte");
  const loadLoginModal = () => import("$lib/components/LoginModal.svelte");
  const loadUpgradeModal = () => import("$lib/components/UpgradeModal.svelte");
  const loadSkinStudioModal = () => import("$lib/components/settings/SkinStudioModal.svelte");
  import ErrorBoundary from "$lib/components/ErrorBoundary.svelte";
  import TitleBar from "$lib/components/TitleBar.svelte";
  import LinuxResizeHandles from "$lib/components/LinuxResizeHandles.svelte";
  import ProgressiveScanStatus from "$lib/components/ProgressiveScanStatus.svelte";
  import SyncProgressOverlay from "$lib/components/SyncProgressOverlay.svelte";
  import TrialStatusStrip from "$lib/components/TrialStatusStrip.svelte";

  import { initSync, destroySync } from "$lib/stores/sync";
  import { initSubsonic } from "$lib/stores/subsonic";
  import { browser } from "$app/environment";
  import { onNavigate } from "$app/navigation";
  import { setupI18n } from "$lib/i18n";
  import { _, isLoading, locale } from "svelte-i18n";
  import "@fontsource-variable/inter";
  import "../app.css";
  import MobileMiniPlayer from "$lib/components/MobileMiniPlayer.svelte";

  // initialize i18n synchronously
  // during this component's construction and before any template evaluates
  // not inside onMount, it crashes the whole render
  // guarded by `browser` since localStorage isn't available during SSR
  if (browser) {
    const savedLang = localStorage.getItem("audion_language");
    setupI18n(savedLang || undefined);
  }

  let handleVisibilityChange: (() => void) | null = null;
  let cleanupDpadNavigation: (() => void) | null = null;
  let unlistenRequestLastView: (() => void) | null = null;
  let migrationPhase: "loading" | "success" | "errors" | "failed" = "loading";
  let migrationTracks = 0;
  let migrationAlbums = 0;
  let migrationErrorCount = 0;
  let unlistenGoToArtist: (() => void) | null = null;
  let unlistenCoverCached: (() => void) | null = null;
  let migrationStatus = "";
  let showMigrationBanner = false;
  let showPermissionBanner = false;
  let permissionDenied = false;

  // Re-apply background, effects, and skin CSS whenever theme config changes
  $: if (browser) {
    applyBackground($theme.background);
    applyEffect($theme.customJs, $theme.accentColor, $theme.allowCustomJs);
    applySkinCss($theme.customCss);
  }

  $: hasMobileMiniPlayer = Boolean($isMobile && $currentTrack && !$isFullScreen);
  $: if (browser) {
    document.body.classList.toggle("has-mini-player", hasMobileMiniPlayer);
  }

  // Page transitions via View Transitions API
  // data-page-transition attr on <html> is set by applyAnimationVars
  // CSS keyframes in app.css respond to that attribute
  onNavigate((navigation) => {
    if (!browser || !('startViewTransition' in document)) return;
    if (getIsLinux()) return; // startViewTransition crashes Linux WebKit
    const mode = document.documentElement.getAttribute('data-page-transition') ?? 'fade';
    if (mode === 'none') return;
    return new Promise((resolve) => {
      (document as any).startViewTransition(async () => {
        resolve();
        await navigation.complete;
      });
    });
  });

  $: {
    if ($locale) {
      if (migrationPhase === "loading") {
        migrationStatus = $_("app.migratingCovers");
      } else if (migrationPhase === "success") {
        migrationStatus = $_("app.migrationSuccess", {
          values: { tracks: migrationTracks, albums: migrationAlbums },
        });
      } else if (migrationPhase === "errors") {
        migrationStatus = $_("app.migrationErrors", {
          values: { count: migrationErrorCount },
        });
      } else {
        migrationStatus = $_("app.migrationFailed");
      }
    }
  }

  // =========================================================================
  // ANDROID BACK BUTTON HANDLER
  // =========================================================================
  // Called from native Android (MainActivity.kt) via evaluateJavascript().
  // Dismisses overlays first, then navigates back through view history.
  // Returns true if handled, false if at root (so native side can minimize).
  // =========================================================================
  function setupAndroidBackHandler() {
    (window as any).__audionHandleBack = (): boolean => {
      // 1. Dismiss highest-priority confirmation / prompt dialogs
      if (get(confirmDialogStore).visible) {
        closeConfirmDialog(false);
        return true;
      }

      if (get(promptDialogStore).visible) {
        closePromptDialog(null);
        return true;
      }

      // 2. Close context menu if open
      const ctx = get(contextMenu);
      if (ctx.visible) {
        contextMenu.set({ ...ctx, visible: false });
        return true;
      }

      // 3. Dispatch component-registered LIFO back handlers (sheets, lyrics, discover stack, modals, etc.)
      if (dispatchBackHandlers()) {
        return true;
      }

      // 4. Close global modals / overlays
      if (get(isStatsForNerdsOpen)) {
        isStatsForNerdsOpen.set(false);
        return true;
      }

      if (get(isSkinStudioOpen)) {
        closeSkinStudio();
        return true;
      }

      if (get(isStatsWrappedOpen)) {
        isStatsWrappedOpen.set(false);
        return true;
      }

      // 5. Close queue panel
      if (get(isQueueVisible)) {
        isQueueVisible.set(false);
        return true;
      }

      // 6. Close full-screen player
      if (get(isFullScreen)) {
        closeFullScreen();
        return true;
      }

      // 7. Close plugin actions drawer
      if (get(pluginDrawerOpen)) {
        pluginDrawerOpen.set(false);
        return true;
      }

      // 8. Close mobile search / active search query
      if (get(mobileSearchOpen) || get(searchQuery).trim().length > 0) {
        mobileSearchOpen.set(false);
        clearSearch();
        return true;
      }

      // 9. Navigate back through view history
      const nav = get(navigationHistory);
      if (nav.canGoBack) {
        goBack();
        return true;
      }

      // 10. At root — return false so native side minimizes the app
      return false;
    };
  }

  function cleanupAndroidBackHandler() {
    delete (window as any).__audionHandleBack;
  }

  onMount(async () => {
    // Suppress benign Chromium ResizeObserver loop warning during Android minimize/resize
    const ignoreResizeObserverLoop = (e: ErrorEvent) => {
      if (e.message && e.message.includes("ResizeObserver loop")) {
        e.stopImmediatePropagation();
        e.preventDefault();
      }
    };
    window.addEventListener("error", ignoreResizeObserverLoop, true);

    theme.initialize();
    void hydrateCustomFonts();
    appSettings.initialize();

    // Detect platform early for Linux-specific fixes (asset:// -> file://)
    await initPlatformDetection();

    initMobileDetection();
    cleanupDpadNavigation = initDpadNavigation();
    await initAudioBackend();

    // tray artist click => focus window + navigate to artist detail
    listen<string>("tray://go-to-artist", ({ payload: artist }) => {
      if (artist) goToArtistDetail(artist);
    })
      .then((unlisten) => {
        unlistenGoToArtist = unlisten;
      })
      .catch(() => { });

    // listen for background cover caching events and update cover paths reactively
    listen<{ trackId: number; coverPath: string }>("track:cover_cached", (event) => {
      if (event.payload?.trackId && event.payload?.coverPath) {
        updateTrackCoverPath(event.payload.trackId, event.payload.coverPath);
        const cur = get(currentTrack);
        if (cur && cur.id === event.payload.trackId && cur.track_cover_path !== event.payload.coverPath) {
          currentTrack.update((t) =>
            t && t.id === event.payload.trackId
              ? { ...t, track_cover_path: event.payload.coverPath }
              : t
          );
        }
      }
    })
      .then((unlisten) => {
        unlistenCoverCached = unlisten;
      })
      .catch(() => { });

    // backend asks the frontend to react right before it actually closes the window
    // see CloseRequested in lib.rs
    // cache the current view to localStorage
    // view.ts's getInitialView reads on the next launch
    // once we are done, we call confirm_close to let the close actually go through
    listen("app://request-last-view", async () => {
      try {
        // Leave PiP before closing: the window-state plugin persists the
        // current geometry on exit, and a saved island-sized window would
        // reopen as the normal layout squeezed into a 396x56 frame.
        if (get(isMiniPlayer)) {
          await setMiniPlayer(false);
        }
        const view = get(currentView);
        cacheLastViewForNextLaunch(view);
        await invoke("confirm_close");
      } catch (error) {
        console.error("[App] Failed to save last view on close:", error);
      }
    })
      .then((unlisten) => {
        unlistenRequestLastView = unlisten;
      })
      .catch(() => { });

    // Load liked tracks from database
    loadLikedTracks();

    // Initialize sync state (auth check, event listeners)
    initSync();

    // Load Subsonic config from app-data disk into store
    await initSubsonic();

    // forward console output into the backend's unified log file
    // (no-ops outside Tauri)
    initConsoleCapture();

    // Initialize Android-specific features
    if (isAndroid() && isTauri()) {
      setupAndroidBackHandler();
      await checkAndroidPermissions();
      initAndroidNotification();
    }

    const migrationStart = performance.now();

    // Run cover migration if needed
    await runCoverMigration();

    console.log(
      `  [LAYOUT] Cover migration: ${(performance.now() - migrationStart).toFixed(2)}ms`,
    );

    // handle page visibility & window minimize
    const { initWindowVisibilityTracking } = await import("$lib/stores/offstage");
    const stopVisibilityTracking = initWindowVisibilityTracking();

    handleVisibilityChange = () => {
      if (document.hidden) {
        // Tab hidden - we could pause here if desired
        // But DON'T call cleanupPlayer() - too aggressive
      }
      void stopVisibilityTracking;
    };

    document.addEventListener("visibilitychange", handleVisibilityChange);
  });

  async function checkAndroidPermissions() {
    console.log("[PERMISSIONS] Checking Android audio permissions...");
    const granted = await ensureAudioPermission();

    if (!granted) {
      console.warn("[PERMISSIONS] Audio permission not granted");
      showPermissionBanner = true;
      permissionDenied = true;
    } else {
      console.log("[PERMISSIONS] Audio permission granted");
      showPermissionBanner = false;
      permissionDenied = false;
    }
  }

  async function handleOpenSettings() {
    await openAppSettings();
    // Re-check after returning from settings
    setTimeout(async () => {
      await checkAndroidPermissions();
    }, 1000);
  }

  async function runCoverMigration() {
    const migrated = localStorage.getItem("covers_migrated");

    if (migrated !== "true") {
      try {
        showMigrationBanner = true;
        migrationPhase = "loading";
        console.log("[MIGRATION FRONTEND] Starting migration...");

        const result = await migrateCoversToFiles();

        console.log("[MIGRATION FRONTEND] Migration result:", result);
        console.log("[MIGRATION FRONTEND] Total:", result.total);
        console.log("[MIGRATION FRONTEND] Processed:", result.processed);
        console.log(
          "[MIGRATION FRONTEND] Tracks migrated:",
          result.tracks_migrated,
        );
        console.log(
          "[MIGRATION FRONTEND] Albums migrated:",
          result.albums_migrated,
        );
        console.log("[MIGRATION FRONTEND] Errors:", result.errors.length);

        if (result.errors.length > 0) {
          console.error("[MIGRATION FRONTEND] Errors encountered:");
          result.errors.forEach((error, i) => {
            console.error(`[MIGRATION FRONTEND]   ${i + 1}. ${error}`);
          });
        }

        if (result.errors.length === 0) {
          localStorage.setItem("covers_migrated", "true");
          migrationTracks = result.tracks_migrated;
          migrationAlbums = result.albums_migrated;
          migrationPhase = "success";
          console.log("[MIGRATION FRONTEND] Migration completed successfully!");

          setTimeout(() => {
            showMigrationBanner = false;
          }, 3000);
        } else {
          console.error("[MIGRATION FRONTEND] Migration completed with errors");
          migrationErrorCount = result.errors.length;
          migrationPhase = "errors";

          setTimeout(() => {
            showMigrationBanner = false;
          }, 5000);
        }
      } catch (error) {
        console.error("[MIGRATION FRONTEND] Migration failed:", error);
        migrationPhase = "failed";

        setTimeout(() => {
          showMigrationBanner = false;
        }, 5000);
      }
    } else {
      console.log(
        "[MIGRATION FRONTEND] Migration already completed (skipping)",
      );
    }
  }

  // Cleanup on component unmount
  onDestroy(() => {
    console.log("[App] Cleaning up on unmount");

    // Remove visibility change listener
    if (handleVisibilityChange) {
      document.removeEventListener("visibilitychange", handleVisibilityChange);
    }

    // cleanup the backend's current view request
    if (unlistenRequestLastView) {
      unlistenRequestLastView();
    }

    // cleanup the tray artist click listener
    if (unlistenGoToArtist) {
      unlistenGoToArtist();
    }

    if (unlistenCoverCached) {
      unlistenCoverCached();
    }

    if (cleanupDpadNavigation) {
      cleanupDpadNavigation();
    }

    // Cleanup Android back handler & body class
    cleanupAndroidBackHandler();
    if (browser) {
      document.body.classList.remove("has-mini-player");
    }

    // Cleanup player resources
    cleanupPlayer();

    // Cleanup sync event listeners
    destroySync();
  });

  // Cleanup on hot reload (development only)
  if (import.meta.hot) {
    import.meta.hot.dispose(() => {
      console.log("[App] Cleaning up on hot reload");
      cleanupPlayer();
      const runtime = pluginStore.getRuntime();
      if (runtime) {
        for (const plugin of runtime.getLoadedPlugins()) {
            runtime.unloadPlugin(plugin.manifest.name);
        }
      }
    });
  }
</script>

<svelte:head>
  {#if $isMiniPlayer}
    <style>
      html, body, #audion-bg-layer, #audion-effect-layer, .app-content {
        background: transparent !important;
        background-color: transparent !important;
        box-shadow: none !important;
        border: none !important;
        outline: none !important;
        overflow: hidden !important;
      }
      #audion-bg-layer, #audion-effect-layer {
        display: none !important;
        opacity: 0 !important;
        visibility: hidden !important;
      }
    </style>
  {/if}
</svelte:head>

<!-- Persistent background and effect layers - unconditionally mounted so theme works regardless of i18n load timing -->
<div
  id="audion-bg-layer"
  aria-hidden="true"
  style="display:none"
></div>

<canvas
  id="audion-effect-layer"
  aria-hidden="true"
  style="display:none"
></canvas>

{#if !$isLoading && $locale}
{#if $useDesktopTitleBar && !$isMiniPlayer}
  <TitleBar />
  <LinuxResizeHandles />
{/if}
<ConfirmDialog />
<PromptDialog />
<ProgressiveScanStatus />
<SyncProgressOverlay />
{#if !IS_PLAYSTORE}<TrialStatusStrip />{/if}
{#if $showLoginModal}<LazyComponent cacheKey="LoginModal" loader={loadLoginModal} />{/if}
{#if !IS_PLAYSTORE && $showUpgradeModal}<LazyComponent cacheKey="UpgradeModal" loader={loadUpgradeModal} />{/if}
{#if $isSkinStudioOpen}<LazyComponent cacheKey="SkinStudioModal" loader={loadSkinStudioModal} />{/if}

{#if showMigrationBanner}
  <div class="migration-banner" class:with-titlebar={$useDesktopTitleBar && !$isMiniPlayer}>
    <div class="migration-content">
      {#if migrationPhase === "success"}
        <span class="success-icon"></span>
      {:else if migrationPhase === "errors" || migrationPhase === "failed"}
        <span class="error-icon"></span>
      {:else}
        <span class="loading-icon">⏳</span>
      {/if}
      <span class="migration-text">{migrationStatus}</span>
    </div>
  </div>
{/if}

{#if showPermissionBanner}
  <div class="permission-banner" class:with-titlebar={$useDesktopTitleBar && !$isMiniPlayer}>
    <div class="permission-content">
      <span class="permission-icon">🎵</span>
      <span class="permission-text">
        {#if permissionDenied}
          {$_("app.audioPermissionRequired")}
        {:else}
          {$_("app.requestingAudioPermission")}
        {/if}
      </span>
      {#if permissionDenied}
        <button class="permission-button" on:click={handleOpenSettings}>
          {$_("common.openSettings")}
        </button>
      {/if}
    </div>
  </div>
{/if}

<a href="#main-content" class="skip-link">{$_("app.skipToMainContent")}</a>

<div
  class="app-content"
  class:mobile={$isMobile}
  class:has-titlebar={$useDesktopTitleBar}
  class:pip={$isMiniPlayer}
  class:has-mini-player={$isMobile && $currentTrack && !$isFullScreen}
  class:fullscreen-recessed={$isMobile && $isFullScreen}
  id="main-content"
  use:edgeSwipeBack={{
    enabled:
      $isMobile &&
      $isIOSPlatform &&
      $navigationHistory.canGoBack &&
      !$isFullScreen &&
      !$isQueueVisible &&
      !$contextMenu.visible &&
      !$pluginDrawerOpen &&
      !$mobileSearchOpen,
    onBack: () => {
      if (!dispatchBackHandlers()) goBack();
    },
  }}
>
  <slot />
</div>

{#if $isMobile && $currentTrack && !$isFullScreen}
  <ErrorBoundary compact label="mini player">
    <MobileMiniPlayer />
  </ErrorBoundary>
{/if}

{#if $isStatsForNerdsOpen}
  <ErrorBoundary modal label="stats modal" onClose={() => isStatsForNerdsOpen.set(false)}>
    <LazyComponent
      cacheKey="StatsForNerdsModal"
      loader={loadStatsForNerdsModal}
      props={{ open: $isStatsForNerdsOpen, onClose: () => isStatsForNerdsOpen.set(false) }}
    />
  </ErrorBoundary>
{/if}
{#if $shareSongTrack !== null}
  <ErrorBoundary modal label="share song modal" onClose={closeShareSongModal}>
    <LazyComponent
      cacheKey="SongCardModal"
      loader={loadSongCardModal}
      props={{ open: true, track: $shareSongTrack, onClose: closeShareSongModal }}
    />
  </ErrorBoundary>
{/if}
{#if $shareCollectionTarget !== null}
  <ErrorBoundary modal label="share collection modal" onClose={closeShareCollectionModal}>
    <LazyComponent
      cacheKey="CollectionCardModal"
      loader={loadCollectionCardModal}
      props={{ target: $shareCollectionTarget, onClose: closeShareCollectionModal }}
    />
  </ErrorBoundary>
{/if}
{#if $entityInfoTarget !== null}
  <ErrorBoundary modal label="entity info modal" onClose={closeEntityInfoModal}>
    <LazyComponent
      cacheKey="EntityInfoModal"
      loader={loadEntityInfoModal}
      props={{ target: $entityInfoTarget, onClose: closeEntityInfoModal }}
    />
  </ErrorBoundary>
{/if}
{/if}

<style>
  #audion-bg-layer {
    position: fixed;
    inset: 0;
    z-index: -1;
    pointer-events: none;
    transition: opacity 400ms ease;
    overflow: hidden;
  }

  #audion-effect-layer {
    position: fixed;
    inset: 0;
    z-index: 0;
    pointer-events: none;
    width: 100vw;
    height: 100dvh;
  }

  .app-content {
    padding-top: 48px; /* Height of TitleBar */
    height: 100dvh;
    width: 100%;
    overflow: hidden; /* Prevent body scroll if content handles it, otherwise auto */
  }

  .app-content.mobile {
    transform-origin: center top;
    transition:
      transform 380ms var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1)),
      border-radius 380ms var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1)),
      opacity 280ms ease;
    will-change: transform, opacity;
  }

  .app-content.mobile.fullscreen-recessed {
    transform: scale(0.94);
    border-radius: 18px;
    opacity: 0.72;
  }

  :global(html.reduced-effects) .app-content.mobile,
  :global(html.reduced-effects) .app-content.mobile.fullscreen-recessed {
    transform: none;
    border-radius: 0;
    opacity: 1;
    transition: none;
    will-change: auto;
  }

  @media (prefers-reduced-motion: reduce) {
    .app-content.mobile,
    .app-content.mobile.fullscreen-recessed {
      transform: none !important;
      border-radius: 0 !important;
      opacity: 1 !important;
      transition: none !important;
    }
  }

  .migration-banner {
    position: fixed;
    top: var(--safe-area-top, 0px);
    left: var(--safe-area-left, 0px);
    right: var(--safe-area-right, 0px);
    background: linear-gradient(135deg, #667eea 0%, #764ba2 100%);
    color: white;
    padding: 0.75rem 1rem;
    text-align: center;
    z-index: var(--z-toast, 6000);
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.1);
    animation: slideDown 0.3s ease-out;
  }

  .migration-banner.with-titlebar {
    top: calc(48px + var(--safe-area-top, 0px));
  }

  @keyframes slideDown {
    from {
      transform: translateY(-100%);
      opacity: 0;
    }
    to {
      transform: translateY(0);
      opacity: 1;
    }
  }

  .migration-content {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 0.5rem;
  }

  .success-icon {
    color: #4ade80;
    font-size: 1.2rem;
    font-weight: bold;
  }

  .error-icon {
    color: #fbbf24;
    font-size: 1.2rem;
  }

  .loading-icon {
    font-size: 1.2rem;
    animation: pulse 1.5s ease-in-out infinite;
  }

  @keyframes pulse {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.5;
    }
  }

  .migration-text {
    font-size: 0.9rem;
    font-weight: 500;
  }

  .app-content.mobile {
    padding-top: var(--safe-area-top, 0px);
    padding-right: var(--safe-area-right, 0px);
    /* single bottom clearance driven by --bottom-chrome-inset (updates when .has-mini-player is active) */
    padding-bottom: var(--bottom-chrome-inset, calc(var(--mobile-nav-height, 56px) + var(--safe-area-bottom, 0px)));
    padding-left: var(--safe-area-left, 0px);
  }

  /* hybrid: mobile page layout, but the desktop title bar is still mounted
     above it => keep its 48px height instead of the plain mobile safe-area
     padding */
  .app-content.mobile.has-titlebar {
    padding-top: calc(48px + var(--safe-area-top, 0px));
  }

  /* PIP mode: no title bar, no padding, fully transparent */
  .app-content.pip {
    padding: 0;
    background: transparent !important;
    background-color: transparent !important;
  }

  /* Permission Banner Styles */
  .permission-banner {
    position: fixed;
    top: var(--safe-area-top, 0px);
    left: var(--safe-area-left, 0px);
    right: var(--safe-area-right, 0px);
    background: linear-gradient(135deg, #f59e0b 0%, #d97706 100%);
    color: white;
    padding: 0.75rem 1rem;
    text-align: center;
    z-index: var(--z-toast, 6000);
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.15);
    animation: slideDown 0.3s ease-out;
  }

  .permission-banner.with-titlebar {
    top: calc(48px + var(--safe-area-top, 0px));
  }

  .permission-content {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .permission-icon {
    font-size: 1.2rem;
  }

  .permission-text {
    font-size: 0.9rem;
    font-weight: 500;
  }

  .permission-button {
    background: rgba(255, 255, 255, 0.2);
    border: 1px solid rgba(255, 255, 255, 0.4);
    color: white;
    padding: 0.4rem 0.8rem;
    border-radius: 6px;
    font-size: 0.85rem;
    font-weight: 500;
    cursor: pointer;
    transition: background 0.2s ease;
  }

  .permission-button:hover {
    background: rgba(255, 255, 255, 0.3);
  }

  .permission-button:active {
    background: rgba(255, 255, 255, 0.4);
  }

  /* album art morph between the mini PlayerBar and FullScreenPlayer
     View-transition pseudo elements render outside any component's scope,
     so these rules must be :global */
  :global(::view-transition-group(player-album-art)) {
    animation-duration: 440ms;
    animation-timing-function: var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1));
  }

  /* audion icon morph from startup loading screen into the sidebar
  (see +page.svelte's withViewTransition call around the isLoading flip)
  only present on desktop layouts, since sidebar isn't rendered on mobile */
  :global(::view-transition-group(app-logo-icon)),
  :global(::view-transition-group(app-logo-text)) {
    animation-duration: 440ms;
    animation-timing-function: var(--ease-apple-sheet, cubic-bezier(0.32, 0.72, 0, 1));
  }

  /* browser's default page level crossfade (everything without its own
     view-transition-name) */
  :global(::view-transition-group(root)) {
    animation-duration: 450ms;
  }

  :global(::view-transition-old(root)),
  :global(::view-transition-new(root)) {
    animation-duration: 450ms;
  }
</style>
