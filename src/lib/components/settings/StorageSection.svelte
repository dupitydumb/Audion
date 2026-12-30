<script lang="ts">
  import { formatBytes as formatBytesUtil, formatDurationMs as formatTime } from "$lib/utils/format";
  import { _ } from "svelte-i18n";
  import { appSettings, type MetadataEnricherProviderId } from "$lib/stores/settings";
  import {
    pickFolder,
    addFolder,
    rescanMusic,
    syncCoverPathsFromFiles,
    mergeDuplicateCovers,
    clearFetchedCovers,
    scanFolder,
    removeFolder,
    getMusicFolders,
    refreshLibraryMetadata,
    isAndroid,
    hasAndroidAllFilesAccess,
    requestAndroidAllFilesAccess,
    type MergeCoverResult,
    type MetadataRefreshProgress,
  } from "$lib/api/tauri";
  import { loadLibrary, purgeFetchedCovers } from "$lib/stores/library";
  import { stripFetchedCoversFromPlayer } from "$lib/stores/player";
  import { progressiveScan } from "$lib/stores/progressiveScan";
  import { confirm } from "$lib/stores/dialogs";
  import { onMount, onDestroy } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { slide } from "svelte/transition";
  import { createEventDispatcher } from "svelte";
  import Icon from "$lib/components/Icon.svelte";
  import SettingToggle from "./SettingToggle.svelte";
  import AdvancedGroup from "./AdvancedGroup.svelte";
  import { openLanTransferModal } from "$lib/stores/transfer";
  import { addToast } from "$lib/stores/toast";
  import { isMobile } from "$lib/stores/mobile";
  import {
    exportBackupToFile,
    parseBackupText,
    restoreBackupPayload,
    type AudionBackupPayload,
    type BackupPreview,
  } from "$lib/services/backup";

  let backupInputEl: HTMLInputElement | null = null;
  let isExportingBackup = false;
  let isRestoringBackup = false;
  let pendingBackupPayload: AudionBackupPayload | null = null;
  let pendingBackupPreview: BackupPreview | null = null;
  let restoreSettingsAndDsp = true;
  let restoreSmartPlaylists = true;
  let restorePlaylistsAndLikes = true;

  async function handleExportBackup() {
    if (isExportingBackup) return;
    isExportingBackup = true;
    try {
      const res = await exportBackupToFile($isMobile);
      if (res) {
        const kb = (res.sizeBytes / 1024).toFixed(1);
        if (res.method === "share") {
          addToast(`Shared backup "${res.fileName}" (${kb} KB)`, "success", 4000);
        } else if (res.method === "clipboard") {
          addToast(`Copied backup JSON to clipboard (${kb} KB)`, "success", 4000);
        } else {
          addToast(`Exported backup "${res.fileName}" (${kb} KB)`, "success", 4000);
        }
      }
    } catch (err) {
      addToast(`Backup export failed: ${err instanceof Error ? err.message : String(err)}`, "error", 4500);
    } finally {
      isExportingBackup = false;
    }
  }

  async function handleBackupFileChange(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const { payload, preview } = parseBackupText(text);
      pendingBackupPayload = payload;
      pendingBackupPreview = preview;
      restoreSettingsAndDsp = true;
      restoreSmartPlaylists = true;
      restorePlaylistsAndLikes = true;
    } catch (err) {
      addToast(`Invalid backup file: ${err instanceof Error ? err.message : String(err)}`, "error", 4500);
      pendingBackupPayload = null;
      pendingBackupPreview = null;
    } finally {
      input.value = "";
    }
  }

  async function handleConfirmRestore() {
    if (!pendingBackupPayload || isRestoringBackup) return;
    isRestoringBackup = true;
    try {
      const res = await restoreBackupPayload(pendingBackupPayload, {
        restoreSettingsAndDsp,
        restoreSmartPlaylists,
        restorePlaylistsAndLikes,
      });
      pendingBackupPayload = null;
      pendingBackupPreview = null;
      addToast(
        `Restored ${res.restoredKeys} setting keys, ${res.restoredSmartPlaylists} smart playlists, ${res.restoredPlaylists} playlists, ${res.restoredLikes} likes. Reload app to apply all UI settings.`,
        "success",
        5500,
      );
    } catch (err) {
      addToast(`Restore failed: ${err instanceof Error ? err.message : String(err)}`, "error", 4500);
    } finally {
      isRestoringBackup = false;
    }
  }

  export let open: boolean = false;
  $: void open;
  export let sectionFilter: "all" | "folders" | "metadata" = "all";
  export let metadataAdvancedOpen: boolean = false;
  const dispatch = createEventDispatcher();

  interface MigrationProgressUpdate {
    current: number;
    total: number;
    current_batch: number;
    batch_size: number;
    estimated_time_remaining_ms: number;
    tracks_migrated: number;
    albums_migrated: number;
  }

  interface MergeProgressUpdate {
    current_album: number;
    total_albums: number;
    covers_merged: number;
    space_saved_bytes: number;
    estimated_time_remaining_ms: number;
  }

  async function handleSetDownloadLocation() {
    try {
      const path = await pickFolder();
      if (path) appSettings.setDownloadLocation(path);
    } catch (error) {
      console.error("Failed to select download location:", error);
    }
  }

  // ---------------------------------------------------------------------
  // desktop/android multi folder library state
  // ---------------------------------------------------------------------
  let musicFolders: string[] = [];
  let isLoadingFolders = false;
  let isAddingFolder = false;
  let isRescanningAll = false;
  let folderListMessage = "";
  let folderListSuccess = false;
  // per folder busy state, keyed by folder path, so each row can show its
  // own Rescanning.../Removing... state independently of the others
  let busyFolders: Record<string, "rescanning" | "removing"> = {};

  // true while any of the 4 folder actions (add, rescan-one, remove-one, rescan-all) is in flight
  // running two of these concurrently isn't safe
  $: anyFolderActionBusy =
    isAddingFolder || isRescanningAll || Object.keys(busyFolders).length > 0;

  async function refreshMusicFolders() {
    isLoadingFolders = true;
    try {
      musicFolders = await getMusicFolders();
    } catch (error) {
      console.error("Failed to load music folders:", error);
    } finally {
      isLoadingFolders = false;
    }
  }

  const onAndroid = isAndroid();
  let allFilesAccessGranted = onAndroid ? hasAndroidAllFilesAccess() : true;

  function refreshAllFilesAccess() {
    if (!onAndroid) return;
    allFilesAccessGranted = hasAndroidAllFilesAccess();
  }

  function formatScanResultMessage(
    result: { tracks_added: number; tracks_updated: number; tracks_duplicates: number; tracks_failed: number; tracks_deleted: number },
    addedMessage: string,
    noChangeMessage: string,
  ): string {
    const parts: string[] = [];
    if (result.tracks_added > 0) parts.push(`${result.tracks_added} added`);
    if (result.tracks_updated > 0) parts.push(`${result.tracks_updated} updated`);
    if (result.tracks_duplicates > 0) parts.push(`${result.tracks_duplicates} duplicates skipped`);
    if (result.tracks_failed > 0) parts.push(`${result.tracks_failed} failed`);
    if (result.tracks_deleted > 0) parts.push(`${result.tracks_deleted} removed`);
    return parts.length > 0 ? `${addedMessage}: ${parts.join(", ")}` : noChangeMessage;
  }

  async function handleAddMusicFolder() {
    if (anyFolderActionBusy) return;
    folderListMessage = "";
    try {
      const path = await pickFolder();
      if (!path) return;

      if (path.startsWith("content://")) {
        folderListSuccess = false;
        folderListMessage = $_('settings.folderUriNotSupported', { default: "Folder URI is not supported yet. Please pick a local Music folder path." });
        return;
      }

      isAddingFolder = true;

      await addFolder(path);
      // attach progress listeners before invoking the scan
      // don't clear the existing library data since only a single folder is scanned
      await progressiveScan.startScan(false);
      // only scan the newly added folder, not the whole library
      const result = await scanFolder(path);
      await refreshMusicFolders();
      await loadLibrary();

      const noTracksHint =
        onAndroid && !allFilesAccessGranted && result.tracks_added === 0 && result.tracks_updated === 0 && result.tracks_duplicates === 0
          ? $_('settings.folderAddedNoTracksNomedia', { default: 'Folder added, but no tracks were found. If this folder has a .nomedia file, enable All Files Access below and rescan.' })
          : $_('settings.folderAddedNoTracks', { default: "Folder added. No tracks found." });

      folderListSuccess = true;
      folderListMessage = formatScanResultMessage(
        result,
        $_('settings.folderAdded', { default: "Folder added" }),
        noTracksHint,
      );
    } catch (error) {
      folderListSuccess = false;
      folderListMessage = $_('settings.folderAddFailed', { values: { error: String(error) }, default: `Failed to add folder: ${error}` });
      console.error("Failed to add music folder:", error);
    } finally {
      isAddingFolder = false;
      setTimeout(() => {
        folderListMessage = "";
      }, 5000);
    }
  }

  async function handleRescanFolder(path: string) {
    if (anyFolderActionBusy) return;
    folderListMessage = "";
    busyFolders = { ...busyFolders, [path]: "rescanning" };

    try {
      // attach listeners first, don't clear the library
      await progressiveScan.startScan(false);
      const result = await scanFolder(path);
      await loadLibrary();

      const noChangesHint =
        onAndroid && !allFilesAccessGranted && result.tracks_added === 0 && result.tracks_updated === 0 && result.tracks_duplicates === 0
          ? $_('settings.folderRescannedNoTracksNomedia', { default: 'No tracks found. If this folder has a .nomedia file, enable All Files Access below and rescan.' })
          : $_('settings.folderRescannedNoChanges', { default: "Folder rescanned. No changes detected." });

      folderListSuccess = true;
      folderListMessage = formatScanResultMessage(
        result,
        $_('settings.folderRescanned', { default: "Folder rescanned" }),
        noChangesHint,
      );
    } catch (error) {
      folderListSuccess = false;
      folderListMessage = $_('settings.folderRescanFailed', { values: { error: String(error) }, default: `Failed to rescan folder: ${error}` });
      console.error("Failed to rescan folder:", path, error);
    } finally {
      const { [path]: _removed, ...rest } = busyFolders;
      busyFolders = rest;
      setTimeout(() => {
        folderListMessage = "";
      }, 5000);
    }
  }

  async function handleRemoveMusicFolder(path: string) {
    if (anyFolderActionBusy) return;

    const ok = await confirm(
      $_('settings.removeFolderConfirm', { values: { path }, default: `Remove "${path}" from your library? Tracks from this folder will be deleted from the database (the files on disk are not affected).` }),
      { title: $_('settings.removeFolder', { default: "Remove Folder" }), danger: true },
    );
    if (!ok) return;

    folderListMessage = "";
    busyFolders = { ...busyFolders, [path]: "removing" };

    try {
      const tracksRemoved = await removeFolder(path);
      await refreshMusicFolders();
      await loadLibrary();

      folderListSuccess = true;
      folderListMessage =
        tracksRemoved > 0
          ? $_('settings.folderRemovedWithCount', { values: { count: tracksRemoved }, default: `Folder removed, ${tracksRemoved} track(s) deleted from library.` })
          : $_('settings.folderRemoved', { default: "Folder removed." });
    } catch (error) {
      folderListSuccess = false;
      folderListMessage = $_('settings.folderRemoveFailed', { values: { error: String(error) }, default: `Failed to remove folder: ${error}` });
      console.error("Failed to remove folder:", path, error);
    } finally {
      const { [path]: _removed, ...rest } = busyFolders;
      busyFolders = rest;
      setTimeout(() => {
        folderListMessage = "";
      }, 5000);
    }
  }

  async function handleRescanAllFolders() {
    if (anyFolderActionBusy) return;
    isRescanningAll = true;
    folderListMessage = "";

    try {
      // full rescan: clear existing library data so the progress banner shows a clean repopulation
      await progressiveScan.startScan(true);
      const result = await rescanMusic();
      await loadLibrary();

      const noChangesHint =
        onAndroid && !allFilesAccessGranted && result.tracks_added === 0 && result.tracks_updated === 0 && result.tracks_duplicates === 0
          ? $_('settings.folderRescannedNoTracksNomedia', { default: 'No tracks found. If this folder has a .nomedia file, enable All Files Access below and rescan.' })
          : "Rescanned all folders. No changes detected.";

      folderListSuccess = true;
      folderListMessage = formatScanResultMessage(
        result,
        "Rescanned all folders",
        noChangesHint,
      );
    } catch (error) {
      folderListSuccess = false;
      folderListMessage = `Failed to rescan folders: ${error}`;
      console.error("Failed to rescan all folders:", error);
      // startScan(true) already cleared the library store for the "clean
      // repopulation" banner; reload from the db so the ui doesn't get
      // stuck showing an empty library after a failed rescan
      try {
        await loadLibrary();
      } catch (reloadError) {
        console.error("Failed to reload library after rescan failure:", reloadError);
      }
    } finally {
      isRescanningAll = false;
      setTimeout(() => {
        folderListMessage = "";
      }, 5000);
    }
  }

  let isSyncingCovers = false;
  let syncMessage = "";
  let syncSuccess = false;
  let syncProgress: MigrationProgressUpdate | null = null;
  let syncPercentage = 0;

  let isMergingCovers = false;
  let mergeMessage = "";
  let mergeSuccess = false;
  let mergeProgress: MergeProgressUpdate | null = null;
  let mergePercentage = 0;

  let isRefreshingMetadata = false;
  let metadataRefreshMessage = "";
  let metadataRefreshSuccess = false;
  let metadataRefreshProgress: MetadataRefreshProgress | null = null;

  let unlistenSync: UnlistenFn | null = null;
  let unlistenMerge: UnlistenFn | null = null;
  let unlistenMetadataRefresh: UnlistenFn | null = null;

  onMount(async () => {
    // load registered music folders
    refreshMusicFolders();
    refreshAllFilesAccess();
    window.addEventListener("focus", refreshAllFilesAccess);
    document.addEventListener("visibilitychange", refreshAllFilesAccess);

    unlistenSync = await listen("migration-batch-ready", (event) => {
      const data = event.payload as { progress: MigrationProgressUpdate };
      syncProgress = data.progress;
      if (syncProgress && syncProgress.total > 0) {
        syncPercentage = Math.round((syncProgress.current / syncProgress.total) * 100);
      }
    });
    unlistenMerge = await listen("merge-batch-ready", (event) => {
      const data = event.payload as { progress: MergeProgressUpdate };
      mergeProgress = data.progress;
      if (mergeProgress && mergeProgress.total_albums > 0) {
        mergePercentage = Math.round((mergeProgress.current_album / mergeProgress.total_albums) * 100);
      }
    });
    unlistenMetadataRefresh = await listen("metadata-refresh-progress", (event) => {
      metadataRefreshProgress = event.payload as MetadataRefreshProgress;
    });
  });

  onDestroy(() => {
    window.removeEventListener("focus", refreshAllFilesAccess);
    document.removeEventListener("visibilitychange", refreshAllFilesAccess);
    if (unlistenSync) unlistenSync();
    if (unlistenMerge) unlistenMerge();
    if (unlistenMetadataRefresh) unlistenMetadataRefresh();
  });

  const ENRICHER_PROVIDER_META: Array<{
    id: MetadataEnricherProviderId;
    name: string;
    nameKey?: string;
    descKey: string;
    defaultDesc: string;
  }> = [
    {
      id: "musicbrainz",
      name: "MusicBrainz",
      descKey: "settings.enricherProviderMusicBrainzDesc",
      defaultDesc: "Canonical title, album artist, label, catalog #, country, ISRC, MBIDs",
    },
    {
      id: "deezer",
      name: "Deezer",
      descKey: "settings.enricherProviderDeezerDesc",
      defaultDesc: "BPM, ISRC, release date, explicit flag, track & disc position",
    },
    {
      id: "itunes",
      name: "iTunes",
      descKey: "settings.enricherProviderItunesDesc",
      defaultDesc: "Primary genre, year, track & disc totals, country, explicit flag",
    },
    {
      id: "discogs",
      name: "Discogs",
      descKey: "settings.enricherProviderDiscogsDesc",
      defaultDesc: "Subgenres/styles, barcode, media type, credits, optional community rating",
    },
    {
      id: "plugins",
      name: "Installed Metadata Plugins",
      nameKey: "settings.enricherProviderPluginsName",
      descKey: "settings.enricherProviderPluginsDesc",
      defaultDesc: "Query enabled Metadata Catalog Provider plugins from Extensions (in priority order)",
    },
  ];

  async function handleRefreshAllMetadata() {
    if (isRefreshingMetadata) return;
    isRefreshingMetadata = true;
    metadataRefreshMessage = "";
    metadataRefreshSuccess = false;
    metadataRefreshProgress = null;
    try {
      const result = await refreshLibraryMetadata();
      await loadLibrary();
      metadataRefreshSuccess = result.failed === 0;
      metadataRefreshMessage =
        result.failed === 0
          ? $_('settings.refreshMetadataDone', {
              values: { updated: result.updated },
              default: `Refreshed full metadata for ${result.updated} track(s).`,
            })
          : $_('settings.refreshMetadataDoneWithErrors', {
              values: { updated: result.updated, failed: result.failed },
              default: `Refreshed ${result.updated} track(s), ${result.failed} failed.`,
            });
    } catch (error) {
      metadataRefreshSuccess = false;
      metadataRefreshMessage = `Failed to refresh metadata: ${error}`;
      console.error("[Settings] Refresh metadata failed:", error);
    } finally {
      isRefreshingMetadata = false;
      metadataRefreshProgress = null;
      setTimeout(() => {
        metadataRefreshMessage = "";
      }, 6000);
    }
  }

  const formatBytes = (bytes: number): string => formatBytesUtil(bytes, 2);

  async function handleSyncCovers() {
    isSyncingCovers = true;
    syncMessage = "";
    syncSuccess = false;
    syncProgress = null;
    syncPercentage = 0;
    try {
      console.log("[Settings] Starting cover sync...");
      const result = await syncCoverPathsFromFiles();
      console.log("[Settings] Sync result:", result);
      syncProgress = null;
      syncPercentage = 0;
      if (result.tracks_migrated === 0 && result.albums_migrated === 0 && result.errors.length === 0) {
        syncSuccess = true;
        syncMessage = `✓ No cover files found to sync.`;
      } else if (result.errors.length === 0) {
        syncSuccess = true;
        syncMessage = `✓ Successfully synced ${result.tracks_migrated} track covers and ${result.albums_migrated} album covers`;
        console.log("[Settings] Reloading library...");
        await loadLibrary();
        console.log("[Settings] Library reloaded");
      } else {
        syncSuccess = false;
        syncMessage = `Synced ${result.tracks_migrated} tracks, ${result.albums_migrated} albums with ${result.errors.length} errors. Check console.`;
        console.error("[Settings] Sync errors:", result.errors);
      }
    } catch (error) {
      syncSuccess = false;
      syncMessage = `Failed to sync covers: ${error}`;
      console.error("[Settings] Sync failed:", error);
      syncProgress = null;
      syncPercentage = 0;
    } finally {
      isSyncingCovers = false;
      setTimeout(() => { syncMessage = ""; }, 5000);
    }
  }

  let isClearingFetched = false;
  let clearFetchedMessage = "";
  let clearFetchedSuccess = false;

  async function handleClearFetchedCovers() {
    if (isClearingFetched) return;

    const ok = await confirm(
      $_('settings.clearFetchedCoversConfirm', { default: 'Remove all covers that were fetched online? Covers from your music files and ones you set yourself are not affected.' }),
      { title: $_('settings.clearFetchedCovers', { default: 'Clear fetched covers' }), danger: true },
    );
    if (!ok) return;

    isClearingFetched = true;
    clearFetchedMessage = "";
    try {
      const clearedIds = await clearFetchedCovers();
      purgeFetchedCovers(clearedIds);
      stripFetchedCoversFromPlayer(clearedIds);

      clearFetchedSuccess = true;
      clearFetchedMessage =
        clearedIds.length > 0
          ? $_('settings.clearFetchedCoversDone', { values: { count: clearedIds.length }, default: `Cleared ${clearedIds.length} fetched cover(s).` })
          : $_('settings.clearFetchedCoversNone', { default: 'No fetched covers to clear.' });
    } catch (error) {
      clearFetchedSuccess = false;
      clearFetchedMessage = $_('settings.clearFetchedCoversFailed', { values: { error: String(error) }, default: `Failed to clear fetched covers: ${error}` });
      console.error("[Settings] Failed to clear fetched covers:", error);
    } finally {
      isClearingFetched = false;
      setTimeout(() => { clearFetchedMessage = ""; }, 6000);
    }
  }

  async function handleMergeDuplicateCovers() {
    isMergingCovers = true;
    mergeMessage = "";
    mergeSuccess = false;
    mergeProgress = null;
    mergePercentage = 0;
    try {
      console.log("[Settings] Starting cover merge...");
      const result = await mergeDuplicateCovers();
      console.log("[Settings] Merge result:", result);
      mergeProgress = null;
      mergePercentage = 0;
      if (result.covers_merged === 0 && result.errors.length === 0) {
        mergeSuccess = true;
        mergeMessage = `✓ No duplicate covers found. All album covers are unique.`;
      } else if (result.errors.length === 0) {
        mergeSuccess = true;
        const spaceSavedMB = (result.space_saved_bytes / (1024 * 1024)).toFixed(2);
        mergeMessage = `✓ Successfully merged ${result.covers_merged} duplicate covers across ${result.albums_processed} albums. Saved ${spaceSavedMB} MB of disk space.`;
        console.log("[Settings] Reloading library...");
        await loadLibrary();
        console.log("[Settings] Library reloaded");
      } else {
        mergeSuccess = false;
        const spaceSavedMB = (result.space_saved_bytes / (1024 * 1024)).toFixed(2);
        mergeMessage = `⚠ Merged ${result.covers_merged} covers (saved ${spaceSavedMB} MB) with ${result.errors.length} errors. Check console.`;
        console.error("[Settings] Merge errors:", result.errors);
      }
    } catch (error) {
      mergeSuccess = false;
      mergeMessage = `✗ Failed to merge covers: ${error}`;
      console.error("[Settings] Merge failed:", error);
      mergeProgress = null;
      mergePercentage = 0;
    } finally {
      isMergingCovers = false;
      setTimeout(() => { mergeMessage = ""; }, 8000);
    }
  }
</script>

<section class="settings-section" aria-labelledby="storage-heading">
  <div class="section-header-row">
    <h2 class="settings-section-title" id="storage-heading">
      {sectionFilter === 'metadata'
        ? $_('settings.metadataAndCovers', { default: 'Tags, Metadata & Cover Art' })
        : $_('settings.storage', { default: 'Music Folders' })}
    </h2>
    <p class="settings-section-desc">
      {sectionFilter === 'metadata'
        ? $_('settings.metadataManagementDesc', { default: 'Read full embedded tags, custom fields, ratings, and cover artwork' })
        : $_('settings.storageSubtitle', { default: 'Manage music folders, cover art cache, and downloads' })}
    </p>
  </div>
  <div class="section-body">
    <div class="settings-card">
        {#if sectionFilter !== 'metadata'}
        <div class="inner-section" id="setting-lan-transfer">
          <div class="folder-section-header">
            <div>
              <span class="setting-title">{$_('transfer.title')}</span>
              <div class="setting-description">{$_('transfer.settingsDesc')}</div>
            </div>
            <button class="selector-btn" on:click={() => openLanTransferModal("receive")}>
              <Icon name="wifi" size={14} />
              <span>{$_('transfer.openTransfer')}</span>
            </button>
          </div>
        </div>

        <div class="divider"></div>

        <div class="inner-section" id="setting-download-location">
          <span class="setting-title">{$_('settings.downloadLocation')}</span>
          <div class="path-selector">
            <div class="setting-description path-display" style="margin-top: 0;" title={$appSettings.downloadLocation || $_('settings.noDownloadLocation')}>
              {$appSettings.downloadLocation || $_('settings.noDownloadLocation')}
            </div>
            <button class="selector-btn" on:click={handleSetDownloadLocation} aria-label={$_('settings.change')}>
              <Icon name="folder" size={14} />
              <span>{$_('settings.change')}</span>
            </button>
          </div>
        </div>

        <div class="divider"></div>

        <div class="inner-section" id="setting-music-folders">
          <div class="folder-section-header">
            <span class="setting-title">{$_('settings.musicFolders', { default: 'Music folders' })}</span>
            <button
              class="btn-folder-action primary"
              on:click={handleAddMusicFolder}
              disabled={anyFolderActionBusy}
              aria-label={$_('settings.addFolder', { default: 'Add folder' })}
            >
              {isAddingFolder ? $_('settings.adding', { default: 'Adding...' }) : $_('settings.addFolder', { default: 'Add folder' })}
            </button>
          </div>
          <span class="setting-description">{$_('settings.musicFoldersDesc', { default: 'Folders included when scanning your library' })}</span>
          <span class="setting-description" style="margin-top: 4px;">{$_('settings.multiArtistTaggingHint', { default: 'Tracks with multiple artists (e.g. "Artist A & Artist B") are split automatically. In places with limited space, only the first-listed artist is shown - tag your files with the primary artist first for the best results.' })}</span>

          {#if isLoadingFolders}
            <span class="setting-description" style="margin-top: 8px;">{$_('settings.loading', { default: 'Loading...' })}</span>
          {:else if musicFolders.length === 0}
            <span class="setting-description" style="margin-top: 8px;">{$_('settings.noMusicFolders', { default: 'No folders added yet' })}</span>
          {:else}
            <ul class="folder-list">
              {#each musicFolders as path, i (`${path}-${i}`)}
                <li class="folder-item">
                  <span class="folder-item-path" title={path}>{path}</span>
                  <div class="folder-item-actions">
                    <button
                      class="btn-folder-action"
                      on:click={() => handleRescanFolder(path)}
                      disabled={anyFolderActionBusy}
                    >
                      {busyFolders[path] === 'rescanning' ? $_('settings.rescanning', { default: 'Rescanning...' }) : $_('settings.rescan', { default: 'Rescan' })}
                    </button>
                    <button
                      class="btn-folder-action danger"
                      on:click={() => handleRemoveMusicFolder(path)}
                      disabled={anyFolderActionBusy}
                    >
                      {busyFolders[path] === 'removing' ? $_('settings.removing', { default: 'Removing...' }) : $_('settings.remove', { default: 'Remove' })}
                    </button>
                  </div>
                </li>
              {/each}
            </ul>
            <div class="button-group-row" style="margin-top: 8px;">
              <button class="btn-outline-compact" on:click={handleRescanAllFolders} disabled={anyFolderActionBusy}>
                {isRescanningAll ? $_('settings.rescanning', { default: 'Rescanning...' }) : $_('settings.rescanAll', { default: 'Rescan all' })}
              </button>
            </div>
          {/if}

          {#if folderListMessage}
            <div class="sync-message {folderListSuccess ? 'success' : 'error'}">{folderListMessage}</div>
          {/if}

          {#if onAndroid}
            <div class="toggle-container" style="margin-top: 12px; padding-top: 12px; border-top: 1px solid var(--border-subtle);" id="setting-android-all-files-access">
              <div class="toggle-info">
                <span class="setting-title">
                  {$_('settings.allFilesAccessTitle', { default: 'All Files Access (.nomedia folders)' })}
                </span>
                <span class="setting-description">
                  {allFilesAccessGranted
                    ? $_('settings.allFilesAccessGrantedDesc', { default: 'Granted. Audion can scan folders containing .nomedia files and external storage.' })
                    : $_('settings.allFilesAccessDesc', { default: 'Required on Android 11+ to discover audio inside folders with a .nomedia file.' })}
                </span>
              </div>
              <button
                class="btn-folder-action"
                class:primary={!allFilesAccessGranted}
                on:click={requestAndroidAllFilesAccess}
              >
                {allFilesAccessGranted
                  ? $_('settings.allFilesAccessManage', { default: 'Manage' })
                  : $_('settings.allFilesAccessGrant', { default: 'Grant Access' })}
              </button>
            </div>
          {/if}
        </div>

        {/if}

        {#if sectionFilter !== 'folders'}
        {#if sectionFilter === 'all'}
          <div class="divider"></div>
        {/if}
        <AdvancedGroup
          alwaysOpen={sectionFilter === 'metadata'}
          bind:open={metadataAdvancedOpen}
          title={$_('settings.metadataAndCovers', { default: 'Tags, Metadata & Cover Art' })}
        >
        <!-- Metadata & Tags section -->
        <div class="card-title-group compact" id="setting-metadata-management">
          <h3 class="setting-title">{$_('settings.metadataManagement', { default: 'Tags & Metadata' })}</h3>
          <span class="setting-description">{$_('settings.metadataManagementDesc', { default: 'Read full embedded tags, custom fields, ratings, and audio specs' })}</span>
        </div>

        <div class="toggle-container" id="setting-write-metadata-to-file">
          <div class="toggle-info">
            <span class="setting-title">{$_('settings.writeMetadataToFileTitle', { default: 'Write tag & rating edits to audio files' })}</span>
            <span class="setting-description">
              {$_('settings.writeMetadataToFileDesc', {
                default: 'When enabled, edits and star ratings on local tracks are also saved into embedded file tags (POPM / RATING / Vorbis / TXXX / MP4).',
              })}
            </span>
          </div>
          <SettingToggle
            checked={$appSettings.writeMetadataToFile}
            label={$_('settings.writeMetadataToFileToggleLabel', { default: 'Toggle writing metadata to local audio files' })}
            on:change={(e) => appSettings.setWriteMetadataToFile(e.detail)}
          />
        </div>

        <div class="divider"></div>

        <!-- Online metadata enricher master + per-provider gate -->
        <div class="toggle-container" id="setting-metadata-enricher">
          <div class="toggle-info">
            <span class="setting-title">{$_('settings.metadataEnricherTitle', { default: 'Online metadata enrichment' })}</span>
            <span class="setting-description">
              {$_('settings.metadataEnricherDesc', {
                default: 'Allow Track Properties to look up missing tags on demand from free public music databases (no API keys required).',
              })}
            </span>
          </div>
          <SettingToggle
            checked={$appSettings.metadataEnricherEnabled}
            label={$_('settings.metadataEnricherToggleLabel', { default: 'Toggle online metadata enrichment' })}
            on:change={(e) => appSettings.setMetadataEnricherEnabled(e.detail)}
          />
        </div>

        {#if $appSettings.metadataEnricherEnabled}
          <div class="enricher-providers-list" transition:slide={{ duration: 160 }}>
            {#each ENRICHER_PROVIDER_META as prov (prov.id)}
              <div class="enricher-provider-row">
                <div class="toggle-info">
                  <span class="enricher-provider-name">
                    {prov.nameKey ? $_(prov.nameKey, { default: prov.name }) : prov.name}
                  </span>
                  <span class="setting-description">{$_(prov.descKey, { default: prov.defaultDesc })}</span>
                </div>
                <SettingToggle
                  checked={$appSettings.metadataEnricherProviders?.[prov.id] !== false}
                  label={`${prov.name}`}
                  on:change={(e) => appSettings.setMetadataEnricherProvider(prov.id, e.detail)}
                />
              </div>
            {/each}
            <div class="enricher-provider-row acoustid-key-row">
              <div class="toggle-info">
                <span class="enricher-provider-name">
                  {$_('settings.acoustIdApiKeyTitle', { default: 'AcoustID Audio Fingerprinting API Key' })}
                </span>
                <span class="setting-description">
                  {$_('settings.acoustIdApiKeyDesc', {
                    default: 'Identify nameless or untagged songs by audio waveform. Get a free client key at acoustid.org/new-application.',
                  })}
                </span>
              </div>
              <input
                type="password"
                class="acoustid-key-input"
                placeholder="Paste AcoustID client key"
                value={$appSettings.acoustIdApiKey}
                on:input={(e) => appSettings.setAcoustIdApiKey(e.currentTarget.value)}
                aria-label="AcoustID API Key"
              />
            </div>
          </div>
        {/if}

        <div class="divider"></div>

        <div class="toggle-container" id="setting-refresh-metadata">
          <div class="toggle-info">
            <span class="setting-title">{$_('settings.refreshMetadataTitle', { default: 'Refresh all track metadata' })}</span>
            <span class="setting-description">
              {$_('settings.refreshMetadataDesc', {
                default: 'Re-read all standard tags, custom fields, ratings, and technical audio properties from local files without affecting likes, playlists, or play history.',
              })}
            </span>
          </div>
          <button class="btn-outline-compact" on:click={handleRefreshAllMetadata} disabled={isRefreshingMetadata}>
            {#if isRefreshingMetadata && metadataRefreshProgress && metadataRefreshProgress.total > 0}
              {metadataRefreshProgress.current} / {metadataRefreshProgress.total}
            {:else if isRefreshingMetadata}
              {$_('settings.refreshingMetadata', { default: 'Refreshing...' })}
            {:else}
              {$_('settings.refreshMetadataBtn', { default: 'Refresh Metadata' })}
            {/if}
          </button>
        </div>

        {#if metadataRefreshMessage}
          <div class="sync-message {metadataRefreshSuccess ? 'success' : 'error'}">{metadataRefreshMessage}</div>
        {/if}

        <div class="divider"></div>

        <div class="card-title-group compact" id="setting-cover-management">
          <h3 class="setting-title">{$_('settings.coverManagement')}</h3>
          <span class="setting-description">{$_('settings.coverManagementDesc')}</span>
        </div>

        <!-- online cover auto-fetch toggle -->
        <div class="toggle-container" id="setting-cover-auto-fetch">
          <div class="toggle-info">
            <span class="setting-title">{$_('settings.coverAutoFetchTitle', { default: 'Auto-fetch missing covers online' })}</span>
            <span class="setting-description">
              {$_('settings.coverAutoFetchDesc', {
                default: 'When a track has no embedded cover, look one up online as it plays. Turn off to only use covers from your files or ones you set yourself.',
              })}
            </span>
          </div>
          <SettingToggle
            checked={$appSettings.coverAutoFetch}
            label={$_('settings.coverAutoFetchToggleLabel', { default: 'Toggle automatic cover fetching' })}
            on:change={(e) => appSettings.setCoverAutoFetch(e.detail)}
          />
        </div>

        <div class="divider"></div>

        <!-- clear covers that were fetched online -->
        <div class="toggle-container" id="setting-clear-fetched-covers">
          <div class="toggle-info">
            <span class="setting-title">{$_('settings.clearFetchedCovers', { default: 'Clear fetched covers' })}</span>
            <span class="setting-description">
              {$_('settings.clearFetchedCoversDesc', {
                default: 'Remove every cover that was downloaded online. Covers from your files and ones you set yourself are kept.',
              })}
            </span>
          </div>
          <button class="btn-outline-compact" on:click={handleClearFetchedCovers} disabled={isClearingFetched}>
            {isClearingFetched ? $_('settings.clearing', { default: 'Clearing...' }) : $_('settings.clear', { default: 'Clear' })}
          </button>
        </div>

        {#if clearFetchedMessage}
          <div class="sync-message {clearFetchedSuccess ? 'success' : 'error'}">{clearFetchedMessage}</div>
        {/if}

        <div class="divider"></div>

        <div class="button-group-row">
          <button class="btn-outline-compact" on:click={handleSyncCovers} disabled={isSyncingCovers}>
            {isSyncingCovers ? $_('settings.syncing') : $_('settings.syncCovers')}
          </button>
          <button class="btn-outline-compact" on:click={handleMergeDuplicateCovers} disabled={isMergingCovers}>
            {isMergingCovers ? $_('settings.merging') : $_('settings.mergeDuplicates')}
          </button>
        </div>

        {#if isSyncingCovers || isMergingCovers}
          <div class="divider"></div>
          <div class="progress-notice-inline">
            <span class="setting-description animate-pulse">{$_('settings.processingCovers')}</span>
          </div>
        {/if}
        </AdvancedGroup>
        {/if}

        {#if sectionFilter !== 'metadata'}
          <div class="divider"></div>
          <div class="card-title-group compact" id="setting-local-backup">
            <h3 class="setting-title">Local Backup &amp; Restore</h3>
            <span class="setting-description">
              Export or restore a versioned .audionbackup.json snapshot containing your settings, EQ presets, device profiles, smart playlists, saved queues, radio favorites, playlists, and likes.
            </span>
          </div>

          <div class="button-group-row">
            <button class="btn-outline-compact" on:click={handleExportBackup} disabled={isExportingBackup}>
              <Icon name="download" size={14} />
              <span>{isExportingBackup ? 'Exporting...' : 'Export Backup (.json)'}</span>
            </button>
            <button class="btn-outline-compact" on:click={() => backupInputEl?.click()} disabled={isRestoringBackup}>
              <Icon name="upload" size={14} />
              <span>Restore from Backup...</span>
            </button>
            <input
              bind:this={backupInputEl}
              type="file"
              accept=".json,application/json"
              style="display: none;"
              on:change={handleBackupFileChange}
            />
          </div>

          {#if pendingBackupPreview}
            <div class="backup-preview-box">
              <div class="backup-preview-header">
                <strong>Backup Dry-Run Preview (Schema v{pendingBackupPreview.schemaVersion})</strong>
                <span class="setting-description">Created {new Date(pendingBackupPreview.createdAt).toLocaleString()}</span>
              </div>
              <div class="backup-stats-grid">
                <span>{pendingBackupPreview.settingsKeysCount} setting/DSP keys</span>
                <span>{pendingBackupPreview.deviceProfilesCount} device profiles</span>
                <span>{pendingBackupPreview.smartPlaylistsCount} smart playlists</span>
                <span>{pendingBackupPreview.savedQueuesCount} saved queues</span>
                <span>{pendingBackupPreview.radioFavoritesCount} radio favorites</span>
                <span>{pendingBackupPreview.playlistsCount} playlists · {pendingBackupPreview.likedTracksCount} likes</span>
              </div>
              <div class="backup-checkboxes">
                <label><input type="checkbox" bind:checked={restoreSettingsAndDsp} /> Restore Settings, EQ &amp; Device Profiles</label>
                <label><input type="checkbox" bind:checked={restoreSmartPlaylists} /> Restore Smart Playlists</label>
                <label><input type="checkbox" bind:checked={restorePlaylistsAndLikes} /> Restore Playlists &amp; Liked Songs (matched by path)</label>
              </div>
              <div class="button-group-row">
                <button class="btn-folder-action primary" on:click={handleConfirmRestore} disabled={isRestoringBackup}>
                  {isRestoringBackup ? 'Restoring...' : 'Restore Selected'}
                </button>
                <button
                  class="btn-outline-compact"
                  on:click={() => { pendingBackupPayload = null; pendingBackupPreview = null; }}
                  disabled={isRestoringBackup}
                >
                  Cancel
                </button>
              </div>
            </div>
          {/if}
        {/if}
      </div>
    </div>
</section>

<style>
  :global(html.layout-mobile) .folder-item {
    flex-direction: column;
    align-items: stretch;
    gap: 8px;
    padding: 10px 0;
  }

  :global(html.layout-mobile) .folder-item-path {
    white-space: normal;
    word-break: break-all;
  }

  :global(html.layout-mobile) .folder-item-actions {
    width: 100%;
    justify-content: flex-end;
  }

  :global(html.layout-mobile) .button-group-row {
    flex-wrap: wrap;
    gap: 8px;
  }

  :global(html.layout-mobile) .button-group-row .btn-outline-compact {
    flex: 1 1 140px;
  }

  .enricher-providers-list {
    display: flex;
    flex-direction: column;
    margin-top: 4px;
    padding: 14px 16px;
    border-radius: var(--radius-md);
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle, var(--border-color));
  }

  .enricher-provider-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 10px 0;
  }

  .enricher-provider-row:first-child {
    padding-top: 2px;
  }

  .enricher-provider-row:last-child {
    padding-bottom: 2px;
  }

  .enricher-provider-row + .enricher-provider-row {
    border-top: 1px solid var(--border-subtle, var(--border-color));
  }

  .enricher-provider-name {
    font-size: 0.85rem;
    font-weight: var(--font-weight-semibold);
    color: var(--text-primary);
  }

  :global(#setting-metadata-management),
  :global(#setting-cover-management) {
    gap: 4px;
    padding-top: 2px;
  }
  .backup-preview-box {
    margin-top: 10px;
    padding: 12px 14px;
    border-radius: var(--radius-md);
    background: var(--bg-surface);
    border: 1px solid var(--accent-primary);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .backup-preview-header {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .backup-stats-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: 6px;
    font-size: 0.78rem;
    color: var(--text-secondary);
  }
  .backup-checkboxes {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 0.82rem;
    color: var(--text-primary);
  }
  .backup-checkboxes label {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    cursor: pointer;
  }

  .acoustid-key-row {
    flex-direction: column;
    align-items: stretch;
    gap: 10px;
  }
  .acoustid-key-input {
    width: 100%;
    max-width: 420px;
    padding: 9px 12px;
    border-radius: 8px;
    border: 1px solid var(--border-color);
    background: var(--bg-elevated, var(--bg-surface));
    color: var(--text-primary);
    font-size: 0.82rem;
    font-family: inherit;
    box-sizing: border-box;
  }
  .acoustid-key-input:focus {
    outline: none;
    border-color: var(--accent-primary);
  }
</style>
