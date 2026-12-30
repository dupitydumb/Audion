<script lang="ts">
  import { _ } from "svelte-i18n";
  import { onMount } from "svelte";
  import { get } from "svelte/store";
  import "../app.css";
  import Sidebar from "$lib/components/Sidebar.svelte";
  import MainView from "$lib/components/MainView.svelte";
  import PlayerBar from "$lib/components/PlayerBar.svelte";
  import LyricsPanel from "$lib/components/LyricsPanel.svelte";
  import RightInspectorDock from "$lib/components/inspector/RightInspectorDock.svelte";
  import LazyComponent from "$lib/components/common/LazyComponent.svelte";
  import ContextMenu from "$lib/components/ContextMenu.svelte";
  import { initLanTransferListeners, closeLanTransferModal, lanTransferModal } from "$lib/stores/transfer";
  import QueuePanel from "$lib/components/QueuePanel.svelte";
  import KeyboardShortcuts from "$lib/components/KeyboardShortcuts.svelte";
  import KeyboardShortcutsHelp from "$lib/components/KeyboardShortcutsHelp.svelte";
  const loadFullScreenPlayer = () => import("$lib/components/fullscreen/FullScreenPlayer.svelte");
  const loadLanTransferModal = () => import("$lib/components/LanTransferModal.svelte");
  const loadBatchMetadataModal = () => import("$lib/components/BatchMetadataModal.svelte");
  const loadMiniPlayer = () => import("$lib/components/MiniPlayer.svelte");
  const loadStatsWrapped = () => import("$lib/components/StatsWrapped.svelte");
  const loadPluginUpdateDialog = () => import("$lib/components/PluginUpdateDialog.svelte");
  import ErrorBoundary from "$lib/components/ErrorBoundary.svelte";

  import { loadLibrary, loadPlaylists, getTrackByIdSync } from "$lib/stores/library";
  import { startLibraryWatcherSync } from "$lib/stores/libraryWatcher";
  import ToastContainer from "$lib/components/ToastContainer.svelte";
  import { isTauri, getIsLinux } from "$lib/api/tauri";
  import { invoke } from "@tauri-apps/api/core";
  import {
    initializeFromPersistedState,
    setupAutoSave,
  } from "$lib/stores/persist";
  import { playTrack, playFromQueue, queue, openAssociatedFile, dispatchSmtcEvent } from "$lib/stores/player";
  import { theme } from "$lib/stores/theme";
  import {
    isMiniPlayer,
    isFullScreen,
    withViewTransition,
    isStatsWrappedOpen,
    appBootTransitionActive,
    closeFullScreen,
    isQueueVisible,
    contextMenu,
    batchMetadataModal,
    closeBatchMetadataModal,
  } from "$lib/stores/ui";
  import { lyricsVisible } from "$lib/stores/lyrics";
  import { pluginDrawerOpen } from "$lib/stores/plugin-drawer";
  import { pluginStore } from "$lib/stores/plugin-store";
  import { appSettings } from "$lib/stores/settings";
  import { isMobile } from "$lib/stores/mobile";
  import MobileBottomNav from "$lib/components/MobileBottomNav.svelte";
  import PluginDrawer from "$lib/components/PluginDrawer.svelte";

  let isLoading = true;
  let notInTauri = false;
  let fullScreenMounted = false;
  $: if ($isFullScreen) fullScreenMounted = true;

  function handleContextMenu(e: MouseEvent) {
    if (!$appSettings.developerMode) {
      e.preventDefault();
    }
  }

  // startup page is now resolved synchronously in view.ts's getInitialView
  // runs at module-load time (before any component mounts) 
  // by reading appSettings.startupPage and, for last-visited, a localStorage cache
  // kept fresh on every app close.
  // see view.ts and +layout.svelte's app://request-last-view handler
  // currentView is already correct by the time MainView mounts

  onMount(async () => {
    // check for a jump-list cold-start deep link before restoring persisted playback state
    // it stashes the track id (get_pending_play_track) we resolve it here
    let pendingJumpListTrackId: number | null = null;
    if (isTauri()) {
      initLanTransferListeners();
      try {
        const pendingId = await invoke<string | null>("get_pending_play_track");
        if (pendingId) {
          const parsed = Number(pendingId);
          if (parsed && !isNaN(parsed)) pendingJumpListTrackId = parsed;
        }
      } catch (error) {
        console.error("[Player] Failed to check pending play-track:", error);
      }
    }

    // Initialize persisted state (volume, lyrics visibility, etc.)
    initializeFromPersistedState(pendingJumpListTrackId);
    setupAutoSave();

    // check for a cold start file association open
    // stashed the same way as the jump list track above, for the same cold start race
    if (isTauri()) {
      initLanTransferListeners();
      try {
        const pendingFile = await invoke<string | null>("get_pending_open_file");
        if (pendingFile) {
          void openAssociatedFile(pendingFile);
        }
      } catch (error) {
        console.error("[Player] Failed to check pending open-file:", error);
      }
    }

    // Check if we're in Tauri environment
    if (!isTauri()) {
      notInTauri = true;
      isLoading = false;
      return;
    }

    try {
      const dataLoadStart = performance.now();
      await Promise.all([loadLibrary(), loadPlaylists()]);

      // start listening for the backend's live filesystem watcher
      void startLibraryWatcherSync();

      if (pendingJumpListTrackId !== null) {
        const track = getTrackByIdSync(pendingJumpListTrackId);
        if (track) {
          // jump list entries come from the queue itself
          const idxInQueue = get(queue).findIndex((t) => t.id === pendingJumpListTrackId);
          if (idxInQueue !== -1) {
            playFromQueue(idxInQueue);
          } else {
            void playTrack(track);
          }
        } else {
          console.warn(
            "[Player] cold-start jump-list track not found in library:",
            pendingJumpListTrackId,
          );
        }
      }

      // check for a cold start cli playback flag
      // (--play/--next/etc e.g. from the .desktop file's quick actions)
      // stashed by PendingCliAction
      // see cli.rs. deliberately checked here
      if (isTauri()) {
        try {
          const pendingCliAction = await invoke<{ type: string; data?: any } | null>(
            "get_pending_cli_action",
          );
          if (pendingCliAction) {
            dispatchSmtcEvent(pendingCliAction);
          }
        } catch (error) {
          console.error("[Player] Failed to check pending cli action:", error);
        }
      }
    } catch (error) {
      console.error("Failed to load library:", error);
    } finally {
      // morph the loading screen logo into the sidebar's logo
      // see app-logo-icon/app-logo-text view-transition-name below
      // and the group rules in +layout.svelte
      // sidebar (the morph target) doesn't render on mobile so disabled here
      if (get(isMobile) || getIsLinux()) {
        isLoading = false;
        appBootTransitionActive.set(false);
      } else {
        const bootTransition = withViewTransition(() => {
          isLoading = false;
        }, 'app-boot-logo');
        // once this one time morph has actually played out, drop the view-transition-name
        // so it isn't swept into later, unrelated transitions
        if (bootTransition) {
          bootTransition.finished
            .catch(() => {})
            .finally(() => appBootTransitionActive.set(false));
        } else {
          appBootTransitionActive.set(false);
        }
      }

      // Lazy load plugins- reduce startup time
      requestIdleCallback(() => {
        const pluginLoadStart = performance.now();
        console.log("  [PLUGINS] Starting lazy load...");

        pluginStore
          .init()
          .then(() => {
            console.log(
              `  [PLUGINS] Loaded in background: ${(performance.now() - pluginLoadStart).toFixed(2)}ms`,
            );
          })
          .catch((error) => {
            console.error("[PLUGINS] Failed to load:", error);
          });
      });
    }
  });
</script>

<svelte:window on:contextmenu={handleContextMenu} />

<div class="app-container" class:pip={$isMiniPlayer}>
  {#if notInTauri}
    <div class="loading-screen">
      <div class="logo">
        <img src="/logo.png" alt={$_('app.logoAlt', { default: 'Audion Logo' })} width="48" height="48" />
        <span>Audion</span>
      </div>
      <p
        style="color: var(--text-primary); font-size: 1.1rem; margin-top: 1rem;"
      >
        🖥️ {$_('app.tauriRequired')}
      </p>
      <p>{$_('app.tauriRequiredDesc')}</p>
      <p style="opacity: 0.7; font-size: 0.8rem;">
        {$_('app.tauriRunHint')} <code
          >npm run tauri dev</code
        >
      </p>
    </div>
  {:else if isLoading}
    <div class="loading-screen">
      <div class="logo">
        <img
          src="/logo.png"
          alt={$_('app.logoAlt', { default: 'Audion Logo' })}
          width="48"
          height="48"
          style="view-transition-name: app-logo-icon;"
        />
        <span style="view-transition-name: app-logo-text;">Audion</span>
      </div>
      <div class="loading-spinner"></div>
      <p>{$_('app.loadingLibrary')}</p>
    </div>
  {:else}
    {#if $isMiniPlayer}
      <ErrorBoundary label="mini player">
        <LazyComponent cacheKey="MiniPlayer" loader={loadMiniPlayer} />
      </ErrorBoundary>
    {:else if $isMobile}
      <!-- ========= MOBILE LAYOUT (Spotify-like) ========= -->
      <div class="mobile-layout">
        <div class="mobile-content">
          <MainView />
        </div>
      </div>

      <MobileBottomNav />

      <ErrorBoundary modal label="full screen player" onClose={closeFullScreen}>
        {#if fullScreenMounted}<LazyComponent cacheKey="FullScreenPlayer" loader={loadFullScreenPlayer} />{/if}
      </ErrorBoundary>
      <ErrorBoundary
        modal
        label="menu"
        onClose={() => contextMenu.set({ visible: false, x: 0, y: 0, items: [] })}
      >
        <ContextMenu />
      </ErrorBoundary>
      <ErrorBoundary modal label="queue" onClose={() => isQueueVisible.set(false)}>
        <QueuePanel />
      </ErrorBoundary>
      <ErrorBoundary modal label="lyrics" onClose={() => lyricsVisible.set(false)}>
        <LyricsPanel />
      </ErrorBoundary>
    {:else}
      <!-- ========= DESKTOP LAYOUT ========= -->
      <div class="app-layout" class:fs-obscured={$isFullScreen}>
        <ErrorBoundary compact label="sidebar">
          <Sidebar />
        </ErrorBoundary>
        <MainView />
        <ErrorBoundary compact label="inspector panel">
          <RightInspectorDock />
        </ErrorBoundary>
        <ErrorBoundary modal label="full screen player" onClose={closeFullScreen}>
          {#if fullScreenMounted}<LazyComponent cacheKey="FullScreenPlayer" loader={loadFullScreenPlayer} />{/if}
        </ErrorBoundary>
        <ErrorBoundary
          modal
          label="menu"
          onClose={() => contextMenu.set({ visible: false, x: 0, y: 0, items: [] })}
        >
          <ContextMenu />
        </ErrorBoundary>
      </div>
      <ErrorBoundary compact label="player bar">
        <PlayerBar />
      </ErrorBoundary>
    {/if}

    {#if !$isMiniPlayer}
      <KeyboardShortcuts />
      <KeyboardShortcutsHelp />
      <ErrorBoundary modal label="plugin drawer" onClose={() => pluginDrawerOpen.set(false)}>
        <PluginDrawer />
      </ErrorBoundary>
      <ToastContainer />
      <ErrorBoundary modal label="LAN transfer" onClose={closeLanTransferModal}>
        {#if $lanTransferModal.open}<LazyComponent cacheKey="LanTransferModal" loader={loadLanTransferModal} />{/if}
      </ErrorBoundary>
      <ErrorBoundary modal label="batch metadata" onClose={closeBatchMetadataModal}>
        {#if $batchMetadataModal.open}
          <LazyComponent
            cacheKey="BatchMetadataModal"
            loader={loadBatchMetadataModal}
            props={{ open: $batchMetadataModal.open, selectedTracks: $batchMetadataModal.tracks }}
            on:close={closeBatchMetadataModal}
          />
        {/if}
      </ErrorBoundary>
      {#if $pluginStore.pendingUpdates.length > 0}
        <ErrorBoundary modal label="plugin updates" onClose={() => pluginStore.clearPendingUpdates()}>
          <LazyComponent
            cacheKey="PluginUpdateDialog"
            loader={loadPluginUpdateDialog}
            on:close={() => pluginStore.clearPendingUpdates()}
          />
        </ErrorBoundary>
      {/if}

      <ErrorBoundary modal label="recap" onClose={() => isStatsWrappedOpen.set(false)}>
        {#if $isStatsWrappedOpen}
          <LazyComponent
            cacheKey="StatsWrapped"
            loader={loadStatsWrapped}
            props={{ show: $isStatsWrappedOpen, onClose: () => isStatsWrappedOpen.set(false) }}
          />
        {/if}
      </ErrorBoundary>
    {/if}
  {/if}
</div>

<style>
  .app-container {
    width: 100%;
    height: 100%;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background-color: var(--bg-base);
  }

  /* In PIP mode the window is just 380×148px — make the container
     transparent so only the MiniPlayer card (position:fixed inset:0) shows */
  .app-container.pip {
    background: transparent;
  }

  .loading-screen {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--spacing-lg);
  }

  .logo {
    display: flex;
    align-items: center;
    gap: var(--spacing-sm);
    color: var(--accent-primary);
    font-size: 2rem;
    font-weight: 700;
  }

  .loading-spinner {
    width: 40px;
    height: 40px;
    border: 3px solid var(--bg-highlight);
    border-top-color: var(--accent-primary);
    border-radius: 50%;
    animation: spin 1s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .loading-screen p {
    color: var(--text-secondary);
    font-size: 0.875rem;
  }

  .app-layout {
    flex: 1;
    min-height: 0;
    display: flex;
    overflow: hidden;
  }

  /* Pause obscured background list animations while FullScreenPlayer covers the desktop shell */
  .app-layout.fs-obscured :global(.eq-bar),
  .app-layout.fs-obscured :global(.playing-icon) {
    animation-play-state: paused !important;
  }

  /* ========= MOBILE LAYOUT ========= */
  .mobile-layout {
    flex: 1;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background-color: var(--bg-base);
  }

  :global(html.layout-wide-mobile) .mobile-layout,
  :global(html.layout-tv) .mobile-layout {
    padding-left: var(--mobile-rail-width, 88px);
  }

  .mobile-content {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
    overflow: hidden;
  }
</style>
