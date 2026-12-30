<script context="module" lang="ts">
  let activeTrackListCount = 0;
</script>

<script lang="ts">
  import type { Track } from "$lib/api/tauri";
  import { failedImageUrls, markImageFailed } from "$lib/utils/imageRetry";
  import { coverFallbackUrls, requestCoverFallback } from "$lib/plugins/cover-fallback";
  import { longpress } from "$lib/actions/longpress";
  import {
    formatDuration,
    getAlbumArtSrc,
    reorderPlaylistTracks,
  } from "$lib/api/tauri";
  import {
    playTracks,
    togglePlay,
    currentTrack,
    isPlaying,
    addToQueue,
    type PlaybackContext,
  } from "$lib/stores/player";
  import { contextMenu, isFullScreen } from "$lib/stores/ui";
  import {
    albums,
    playlists,
    loadPlaylists,
    resolveTrackCover,
    loadMoreTracks,
    loadAllTracks,
    tracks as libraryTracks,
    trackCount,
  } from "$lib/stores/library";
  import { get } from "svelte/store";
  import { appSettings } from "$lib/stores/settings";
  import { isInputElement, isShortcutsHelpVisible } from "$lib/stores/shortcuts";
  import { customArtworks } from "$lib/stores/customArtwork";
  import { pluginStore } from "$lib/stores/plugin-store";
  import { addToast } from "$lib/stores/toast";
  import { isOnline } from "$lib/stores/network";
  import { onDestroy, onMount, tick } from "svelte";
  import { fade } from "svelte/transition";
  import { multiSelect } from "$lib/stores/multiselect";
  import { trackSelectionStore } from "$lib/stores/trackSelectionStore";
  import { isMobile, isTV, registerBackHandler } from "$lib/stores/mobile";
  import { goToSettings } from "$lib/stores/view";
  import { saveScroll, getScroll } from "$lib/stores/scrollMemory";
  import {
    getTrackListSort,
    setTrackListSort,
    trackListSortVersion,
    type TrackListSortField,
  } from "$lib/stores/trackListSort";
  import { sortTracks } from "$lib/utils/sort";
  import MetadataModal from "$lib/components/MetadataModal.svelte";
  import EmptyState from "$lib/components/EmptyState.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import { _, locale } from "svelte-i18n";
  import { buildTrackContextMenu, isTrackUnavailable } from "$lib/menus/contextMenus";
  import type { PluginMenuSurface } from "$lib/plugins/context-menu";
  import { providersStore } from "$lib/plugins/providers";
  import TrackListHeader from "./TrackListHeader.svelte";
  import TrackListRow from "./TrackListRow.svelte";
  import { hapticImpact } from "$lib/utils/haptics";
  import { getTrackRating, getTrackYear, getTrackGenre } from "$lib/utils/metadata";

  // MetadataModal state
  let metadataModalTrack: Track | null = null;

  export let scrollKey: string | null = null;
  // Optional explicit sort-memory scope. Defaults to scrollKey, then "default".
  export let sortKey: string | null = null;
  // Set false for relevance-ranked search/discover or smart playlists so persisted
  // sort never silently overrides their default order.
  export let persistSort: boolean = true;
  export let hiddenSortFields: TrackListSortField[] = [];

  export let tracks: Track[] = [];
  // export let title = ""; // unused
  export let showAlbum: boolean = true;
  export let isTidalAvailable: boolean = true;
  export let playbackContext: PlaybackContext | undefined = undefined;
  export let playlistId: number | null = null;
  export let multiSelectMode: boolean = false;
  export let allowMultiSelectEntry: boolean = false;
  export let onEnterMultiSelect: (() => void) | undefined = undefined;
  export let onExitMultiSelect: (() => void) | undefined = undefined;
  export let showMobileActionBar: boolean = true;
  export let externalScroll: boolean = false;
  export let queueTracks: Track[] | null = null; // New prop for unified queue context
  export let showToolbar: boolean = true;
  export let onPlayTrack: ((track: Track, index: number, sortedTracks: Track[]) => void) | undefined = undefined;
  export let onGoToAlbum: ((track: Track) => void) | undefined = undefined;
  export let onGoToArtist: ((artistName: string, track: Track) => void) | undefined = undefined;
  export let onSaveTrack: ((track: Track) => void) | undefined = undefined;
  export let isTrackSaved: ((track: Track) => boolean) | undefined = undefined;
  export let savingTrackKey: string | null = null;
  export let menuSurface: PluginMenuSurface = 'library';

  let localSelectMode = false;
  $: effectiveMultiSelectMode = multiSelectMode || localSelectMode;

  // Virtual scrolling configuration
  // must match the row height in css (desktop 50px, html.layout-mobile 60px)
  // a wrong value => rows jump every time the visible window shifts
  const DESKTOP_ROW_HEIGHT = 50;
  const DESKTOP_DETAILS_ROW_HEIGHT = 68;
  const MOBILE_ROW_HEIGHT = 60;
  $: rowHeight = $isMobile
    ? MOBILE_ROW_HEIGHT
    : showAdvancedMetadata
      ? DESKTOP_DETAILS_ROW_HEIGHT
      : DESKTOP_ROW_HEIGHT;
  const OVERSCAN = 5; // Extra rows to render above/below viewport

  let containerHeight = 600; // Will be calculated from container
  let scrollTop = 0;
  let scrollbarWidth = 0;
  let containerElement: HTMLDivElement;
  let rootElement: HTMLDivElement;
  let scrollParent: HTMLElement | null = null;
  let resizeObserver: ResizeObserver | undefined;
  let unregisterBack: (() => void) | null = null;

  // Cache structures
  const trackAlbumArtCache = new Map<number, string | null>();
  let albumMap = new Map<number, any>();

  // 1: Track albums by reference, not just length
  let lastAlbumsRef = $albums;
  $: {
    if ($albums !== lastAlbumsRef) {
      albumMap = new Map($albums.map((a) => [a.id, a]));
      lastAlbumsRef = $albums;
      trackAlbumArtCache.clear();
    }
  }

  // custom artwork changed (set/removed) => drop cached covers so rows re-resolve
  $: {
    void $customArtworks;
    trackAlbumArtCache.clear();
  }

  // 2: Pre-compute playing track ID
  $: playingTrackId = $currentTrack?.id ?? null;

  // Mobile view mode: determines layout on small screens
  // 'album' = numbered list, no covers | 'playlist' = covers + info | 'library' = covers + full info
  $: mobileViewMode =
    !showAlbum && playbackContext?.type === "album"
      ? "album"
      : playbackContext?.type === "playlist"
        ? "playlist"
        : "library";

  // 3: Memoize availability check results via local cache wrapping the imported helper
  // cache is invalidated below when runtime or network state changes
  const availabilityCache = new Map<number, boolean>();

  function getCachedUnavailable(track: Track): boolean {
    if (availabilityCache.has(track.id)) return availabilityCache.get(track.id)!;
    const result = isTrackUnavailable(track);
    if (availabilityCache.size >= 500) availabilityCache.clear(); availabilityCache.set(track.id, result);
    return result;
  }

  // Clear availability cache when dependencies change (including plugin store and providers store)
  // references $pluginStore to ensure reactivity when store state changes (e.g. init -> loaded)
  $: runtime = $pluginStore && pluginStore.getRuntime();
  $: activeProviders = $providersStore;
  $: {
    // Watch all relevant dependencies
    const _ = runtime;
    const __ = activeProviders;
    if ($isOnline !== undefined || isTidalAvailable !== undefined || activeProviders !== undefined) {
      availabilityCache.clear();
    }
  }

  function isLocalTrack(track: Track): boolean {
    return !track.source_type || track.source_type === "local";
  }

  let localOnly = false;
  let hasLocalTracks = false;
  let hasRemoteTracks = false;
  $: {
    hasLocalTracks = false;
    hasRemoteTracks = false;
    for (const t of tracks) {
      if (isLocalTrack(t)) hasLocalTracks = true;
      else hasRemoteTracks = true;
      if (hasLocalTracks && hasRemoteTracks) break;
    }
  }
  $: hasMixedSources = hasLocalTracks && hasRemoteTracks;
  $: localOnlyActive = hasMixedSources && localOnly;
  $: filteredTracks = localOnlyActive ? tracks.filter(isLocalTrack) : tracks;

  function setLocalOnly(value: boolean) {
    if (localOnly === value) return;
    localOnly = value;
    trackSelectionStore.resetAnchor();
  }

  // When tracks prop changes, evict cache entries whose cover_url changed
  // (Subsonic loads covers async — track objects are replaced with updated cover_url)
  let lastTracksRef = tracks;
  $: {
    if (tracks !== lastTracksRef) {
      for (const t of tracks) {
        if (t.cover_url && trackAlbumArtCache.get(t.id) !== t.cover_url) {
          trackAlbumArtCache.delete(t.id);
        }
      }
      lastTracksRef = tracks;
    }
  }

  // Sorting state
  type SortField = TrackListSortField;

  // Stable scope for the persisted sort: explicit key > scroll memory key >
  // playlist/album/artist identity > a shared default for ad-hoc lists.
  function sortScopeForCurrentList(): string {
    if (sortKey) return sortKey;
    if (scrollKey) return scrollKey;
    if (playlistId != null) return `playlist:${playlistId}`;
    if (playbackContext) {
      switch (playbackContext.type) {
        case "album":
          return `album:${playbackContext.albumId ?? playbackContext.displayName ?? ""}`;
        case "playlist":
          return `playlist:${playbackContext.playlistId ?? playbackContext.displayName ?? ""}`;
        case "artist":
          return `artist:${playbackContext.artistName ?? playbackContext.displayName ?? ""}`;
      }
    }
    return "default";
  }

  const initialSortScope = sortScopeForCurrentList();
  const initialSort = persistSort
    ? getTrackListSort(initialSortScope)
    : { field: null as SortField, direction: "asc" as const };
  $: sortScope = sortScopeForCurrentList();
  let sortField: SortField = initialSort.field;
  let sortDirection: "asc" | "desc" = initialSort.direction;
  let lastSortScope = initialSortScope;
  let lastSortVersion = $trackListSortVersion;
  let showAdvancedMetadata = false;

  // Restore the scope's saved sort when the same component instance is reused
  // for a different list (e.g. navigating between subsonic albums).
  $: if (sortScope !== lastSortScope) {
    lastSortScope = sortScope;
    if (persistSort) {
      const saved = getTrackListSort(sortScope);
      sortField = saved.field;
      sortDirection = saved.direction;
    } else {
      sortField = null;
      sortDirection = "asc";
    }
  }

  // Sync sibling TrackList instances sharing the same sortScope (e.g., multi-disc albums)
  $: if (persistSort && $trackListSortVersion !== lastSortVersion) {
    lastSortVersion = $trackListSortVersion;
    const saved = getTrackListSort(sortScope);
    if (saved.field !== sortField || saved.direction !== sortDirection) {
      sortField = saved.field;
      sortDirection = saved.direction;
    }
  }

  // When sorting the paginated main library track list, ensure all batches are loaded
  $: if (sortField !== null && scrollKey === "tracks") {
    void loadAllTracks();
  }

  function persistSortState() {
    if (!persistSort) return;
    setTrackListSort(sortScope, {
      field: sortField,
      direction: sortDirection,
    });
  }

  function toggleSort(field: SortField) {
    if (sortField === field) {
      if (sortDirection === "asc") {
        sortDirection = "desc";
      } else {
        sortField = null;
        sortDirection = "asc";
      }
    } else {
      sortField = field;
      // Default to descending for date_added, rating, year, and bitrate
      sortDirection =
        field === "date_added" ||
        field === "rating" ||
        field === "year" ||
        field === "bitrate"
          ? "desc"
          : "asc";
    }
    trackSelectionStore.resetAnchor();
    persistSortState();
  }

  // Optimized sorting with memoization
  let lastSortField: SortField = null;
  let lastSortDirection: "asc" | "desc" = "asc";
  let lastFilteredTracks: Track[] = [];
  let cachedSortedTracks: Track[] = [];

  $: {
    // Only re-sort if sort params or tracks actually changed
    if (
      sortField !== lastSortField ||
      sortDirection !== lastSortDirection ||
      filteredTracks !== lastFilteredTracks
    ) {
      if (sortField !== lastSortField || sortDirection !== lastSortDirection) {
        trackSelectionStore.resetAnchor();
      }
      cachedSortedTracks = sortTracks(filteredTracks, sortField, sortDirection);

      lastSortField = sortField;
      lastSortDirection = sortDirection;
      lastFilteredTracks = filteredTracks;
    }
  }

  $: sortedTracks = cachedSortedTracks;

  // 4: Build track index map
  let trackIndexMap = new Map<number, number>();
  $: {
    trackIndexMap = new Map(
      sortedTracks.map((track, index) => [track.id, index]),
    );
  }

  // Batch virtual scroll calculations
  let virtualScrollState = {
    totalHeight: 0,
    startIndex: 0,
    endIndex: 0,
    offsetY: 0,
    visibleTracks: [] as Track[],
  };

  // primitives => dependants only re-run when the value actually changes,
  // not on every scroll event
  $: rangeStart = Math.max(0, Math.floor(scrollTop / rowHeight) - OVERSCAN);
  $: rangeEnd = Math.min(
    sortedTracks.length,
    Math.ceil((scrollTop + containerHeight) / rowHeight) + OVERSCAN,
  );

  $: virtualScrollState = {
    totalHeight: sortedTracks.length * rowHeight,
    startIndex: rangeStart,
    endIndex: rangeEnd,
    offsetY: rangeStart * rowHeight,
    visibleTracks: sortedTracks.slice(rangeStart, rangeEnd),
  };

  // Infinite scroll: when virtual scroll nears the bottom of loaded tracks,
  // fetch the next paginated batch from the backend.
  $: {
    if (
      virtualScrollState.endIndex >= sortedTracks.length - 10 &&
      sortedTracks.length > 0
    ) {
      loadMoreTracks();
    }
  }

  // 5: Pre-compute album art, availability, and date for visible tracks
  type TrackWithMetadata = {
    track: Track;
    albumArt: string | null;
    unavailable: boolean;
    formattedDate: string;
  };

  // Date format cache — keyed by raw date_added string, invalidated on locale change
  const dateFormatCache = new Map<string, string>();
  $: {
    // Bust cache when locale changes so re-renders pick up new format
    const _loc = $locale;
    dateFormatCache.clear();
  }

  function getCachedFormattedDate(dateAdded?: string | null): string {
    if (!dateAdded) return $_('common.unknown');
    if (dateFormatCache.has(dateAdded)) return dateFormatCache.get(dateAdded)!;
    const result = formatDateAdded(dateAdded);
    if (dateFormatCache.size >= 500) dateFormatCache.clear(); dateFormatCache.set(dateAdded, result);
    return result;
  }

  $: visibleTracksWithMetadata = virtualScrollState.visibleTracks.map(
    (track) => {
      // Re-evaluate when runtime or custom artwork changes
      const _ = runtime;
      const _custom = $customArtworks;
      return {
        track,
        albumArt: getTrackAlbumArt(track),
        unavailable: getCachedUnavailable(track),
        formattedDate: getCachedFormattedDate(track.date_added),
      };
    },
  ) as TrackWithMetadata[];

  function handleScroll(e: Event) {
    if (externalScroll) return;
    const target = e.target as HTMLElement;
    scrollTop = target.scrollTop;
  }

  function findScrollParent(el: HTMLElement | null): HTMLElement | null {
    let cur = el?.parentElement ?? null;
    while (cur) {
      const style = window.getComputedStyle(cur);
      if (style.overflowY === "auto" || style.overflowY === "scroll") {
        return cur;
      }
      cur = cur.parentElement;
    }
    return null;
  }

  let externalMetricsRaf: number | null = null;
  function scheduleExternalMetrics() {
    if (externalMetricsRaf !== null) return;
    externalMetricsRaf = requestAnimationFrame(() => {
      externalMetricsRaf = null;
      updateExternalMetrics();
    });
  }

  function updateExternalMetrics() {
    if (!externalScroll || !containerElement) return;
    if (!scrollParent) {
      scrollParent = findScrollParent(containerElement);
    }
    if (!scrollParent) {
      containerHeight = containerElement.clientHeight || window.innerHeight;
      scrollTop = 0;
      return;
    }
    const parentRect = scrollParent.getBoundingClientRect();
    const bodyRect = containerElement.getBoundingClientRect();
    const visibleTop = Math.max(0, parentRect.top - bodyRect.top);
    const visibleBottom = Math.max(0, Math.min(bodyRect.height, parentRect.bottom - bodyRect.top));
    scrollTop = visibleTop;
    containerHeight = Math.max(0, visibleBottom - visibleTop);
  }

  $: if (externalScroll && (sortedTracks.length >= 0 || rowHeight > 0)) {
    tick().then(updateExternalMetrics);
  }

  // Measure container height on mount
  onMount(() => {
    activeTrackListCount++;

    unregisterBack = registerBackHandler(() => {
      if (localSelectMode) {
        exitMobileSelect();
        return true;
      }
      return false;
    });

    // 5: Load playlists once on mount to avoid race conditions
    if ($playlists.length === 0) {
      loadPlaylists();
    }

    if (containerElement) {
      const updateHeight = () => {
        if (!containerElement) return;
        if (externalScroll) {
          updateExternalMetrics();
          return;
        }
        containerHeight = containerElement.clientHeight;
        scrollbarWidth = Math.max(
          0,
          containerElement.offsetWidth - containerElement.clientWidth,
        );
      };

      if (externalScroll) {
        scrollParent = findScrollParent(containerElement);
        scrollParent?.addEventListener("scroll", scheduleExternalMetrics, { passive: true });
      }

      updateHeight();

      if (scrollKey) {
        const saved = getScroll(scrollKey);
        if (saved > 0) {
          if (externalScroll && scrollParent) {
            scrollParent.scrollTop = saved;
            updateExternalMetrics();
          } else if (containerElement) {
            containerElement.scrollTop = saved;
          }
        }
      }

      if (typeof ResizeObserver !== 'undefined') {
        resizeObserver = new ResizeObserver(updateHeight);
        resizeObserver.observe(containerElement);
        if (externalScroll && scrollParent) {
          resizeObserver.observe(scrollParent);
        }
      } else {
        window.addEventListener("resize", updateHeight);
        cleanupWindowResize = () => window.removeEventListener("resize", updateHeight);
      }
    }
  });

  // Cleanup for drag and resize listeners to prevent memory leaks
  let cleanupDragListeners: (() => void) | null = null;
  let cleanupWindowResize: (() => void) | null = null;

  // Cleanup on destroy
  onDestroy(() => {
    unregisterBack?.();
    unregisterBack = null;
    if (localSelectMode) {
      multiSelect.clearSelections();
    }
    activeTrackListCount = Math.max(0, activeTrackListCount - 1);
    if (activeTrackListCount === 0) {
      trackSelectionStore.clearSelections();
    }
    if (scrollKey) {
      saveScroll(scrollKey, externalScroll && scrollParent ? scrollParent.scrollTop : scrollTop);
    }
    scrollParent?.removeEventListener("scroll", scheduleExternalMetrics);
      if (externalMetricsRaf !== null) { cancelAnimationFrame(externalMetricsRaf); externalMetricsRaf = null; }
    scrollParent = null;
    trackAlbumArtCache.clear();
    albumMap.clear();
    availabilityCache.clear();
    dateFormatCache.clear();

    resizeObserver?.disconnect();
    resizeObserver = undefined;
    if (cleanupWindowResize) {
      cleanupWindowResize();
      cleanupWindowResize = null;
    }

    // Clean up drag listeners if component unmounts during drag
    if (cleanupDragListeners) {
      cleanupDragListeners();
    }

    // Clean up swipe timer
    if (swipeResetTimer) {
      clearTimeout(swipeResetTimer);
    }
    if (justSwipedTimer) {
      clearTimeout(justSwipedTimer);
    }
  });

  // Cached cover lookup - resolution itself lives in the shared resolver
  function getTrackAlbumArt(track: Track): string | null {
    if (trackAlbumArtCache.has(track.id)) {
      return trackAlbumArtCache.get(track.id) ?? null;
    }

    const album = track.album_id ? albumMap.get(track.album_id) : null;
    const result = resolveTrackCover(track, album);

    if (trackAlbumArtCache.size >= 500) trackAlbumArtCache.clear(); trackAlbumArtCache.set(track.id, result);
    return result;
  }

  function playTrackAtIndex(trackIndex: number, trackId: number) {
    const track = sortedTracks[trackIndex];
    if (!track || getCachedUnavailable(track)) return;

    trackSelectionStore.selectSingle(trackId, trackIndex);

    if (onPlayTrack) {
      onPlayTrack(track, trackIndex, sortedTracks);
      return;
    }

    if (queueTracks) {
      const activeQueue =
        sortField !== null
          ? sortTracks(localOnlyActive ? queueTracks.filter(isLocalTrack) : queueTracks, sortField, sortDirection)
          : localOnlyActive
            ? queueTracks.filter(isLocalTrack)
            : queueTracks;
      const globalIndex = activeQueue.findIndex((t) => t.id === trackId);
      if (globalIndex !== -1) {
        playTracks(activeQueue, globalIndex, playbackContext);
        return;
      }
    }
    playTracks(sortedTracks, trackIndex, playbackContext);
  }

  function openTrackContextMenu(
    clientX: number,
    clientY: number,
    track: Track,
    trackIndex: number,
  ) {
    const selectedIds = effectiveMultiSelectMode
      ? $multiSelect.selectedTrackIds
      : $trackSelectionStore.selectedTrackIds;
    const isTargetSelected = selectedIds.has(track.id);

    let selectedTracks: Track[] | undefined;
    if (isTargetSelected && selectedIds.size > 1) {
      selectedTracks = sortedTracks.filter((t) => selectedIds.has(t.id));
    } else if (!isTargetSelected && !effectiveMultiSelectMode) {
      trackSelectionStore.selectSingle(track.id, trackIndex);
    }

    contextMenu.set({
      visible: true,
      x: clientX,
      y: clientY,
      items: buildTrackContextMenu({
        track,
        trackIndex,
        sortedTracks,
        isUnavailable: getCachedUnavailable(track),
        variant: 'full',
        surface: menuSurface,
        playlistId,
        queueTracks,
        playbackContext,
        isTidalAvailable,
        selectedTracks,
        t: $_,
        onMetadataOpen: (t) => { metadataModalTrack = t; },
        onArtworkCacheInvalidate: (id) => { trackAlbumArtCache.delete(id); },
        onAvailabilityCacheInvalidate: (id) => { availabilityCache.delete(id); },
        onGoToAlbum,
        onGoToArtist,
        onTracksUpdated: (updated) => {
          tracks = updated;
          trackSelectionStore.clearSelections();
          if (effectiveMultiSelectMode) {
            multiSelect.clearSelections();
          }
        },
      }),
    });
  }

  function handleRowMoreClick(e: MouseEvent, track: Track, index: number) {
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    openTrackContextMenu(rect.left, rect.bottom, track, index);
  }

  function handleMobilePlayAll() {
    const list =
      !localOnlyActive && queueTracks && queueTracks.length > 0
        ? (sortField !== null ? sortTracks(queueTracks, sortField, sortDirection) : queueTracks)
        : sortedTracks;
    const playable = list.filter((t) => !getCachedUnavailable(t));
    if (playable.length === 0) return;
    const startIdx = list.findIndex((t) => t.id === playable[0].id);
    playTracks(list, startIdx >= 0 ? startIdx : 0, playbackContext, { shuffle: false });
  }

  function handleMobileShuffleAll() {
    const list =
      !localOnlyActive && queueTracks && queueTracks.length > 0
        ? (sortField !== null ? sortTracks(queueTracks, sortField, sortDirection) : queueTracks)
        : sortedTracks;
    const playable = list.filter((t) => !getCachedUnavailable(t));
    if (playable.length === 0) return;
    const randomTrack = playable[Math.floor(Math.random() * playable.length)];
    const startIdx = list.findIndex((t) => t.id === randomTrack.id);
    playTracks(list, startIdx >= 0 ? startIdx : 0, playbackContext, { shuffle: true });
  }

  function sortFieldLabel(field: SortField): string {
    switch (field) {
      case "title":
        return $_("trackList.title");
      case "track_number":
        return "#";
      case "artist":
        return $_("sidebar.artists");
      case "album":
        return $_("trackList.album");
      case "duration":
        return $_("trackList.duration");
      case "date_added":
        return $_("trackList.dateAdded");
      case "rating":
        return $_("metadata.field.Rating", { default: "Rating" });
      case "year":
        return $_("metadata.field.Year", { default: "Year" });
      case "genre":
        return $_("metadata.field.Genre", { default: "Genre" });
      case "bitrate":
        return $_("metadata.bitrate", { default: "Bitrate" });
      default:
        return $_("trackList.sort", { default: "Sort" });
    }
  }

  function openMobileSortMenu(e: MouseEvent) {
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const hidden = new Set<SortField>(hiddenSortFields);
    if (onSaveTrack) hidden.add("date_added");
    const allFields: { field: SortField; label: string }[] = [
      ...(!showAlbum ? [{ field: "track_number" as SortField, label: "#" }] : []),
      { field: "title", label: $_("trackList.title") },
      { field: "artist", label: $_("sidebar.artists") },
      ...(showAlbum ? [{ field: "album" as SortField, label: $_("trackList.album") }] : []),
      { field: "rating", label: $_("metadata.field.Rating", { default: "Rating" }) },
      { field: "year", label: $_("metadata.field.Year", { default: "Year" }) },
      { field: "genre", label: $_("metadata.field.Genre", { default: "Genre" }) },
      { field: "bitrate", label: $_("metadata.bitrate", { default: "Bitrate" }) },
      { field: "duration", label: $_("trackList.duration") },
      { field: "date_added", label: $_("trackList.dateAdded") },
    ];
    const fields = allFields.filter((f) => !hidden.has(f.field));
    contextMenu.set({
      visible: true,
      x: rect.left,
      y: rect.bottom,
      items: [
        {
          label: $_("trackList.sortDefault", { default: "Default order" }),
          icon: sortField === null ? "check" : undefined,
          action: () => {
            sortField = null;
            sortDirection = "asc";
            trackSelectionStore.resetAnchor();
            persistSortState();
          },
        },
        { type: "separator" },
        ...fields.map(({ field, label }) => ({
          label,
          icon:
            sortField === field
              ? sortDirection === "asc"
                ? "arrow-up"
                : "arrow-down"
              : undefined,
          action: () => toggleSort(field),
        })),
        ...(hasMixedSources
          ? [
              { type: "separator" as const },
              {
                label: $_("trackList.localOnly", { default: "Local only" }),
                icon: localOnlyActive ? "check" : "folder",
                action: () => setLocalOnly(!localOnlyActive),
              },
            ]
          : []),
      ],
    });
  }

  function enterMobileSelect() {
    if (onEnterMultiSelect) {
      onEnterMultiSelect();
    } else {
      multiSelect.clearSelections();
      localSelectMode = true;
    }
  }

  function exitMobileSelect() {
    if (onExitMultiSelect) {
      onExitMultiSelect();
    } else {
      localSelectMode = false;
      multiSelect.clearSelections();
    }
  }

  function openMobileBulkActions(e: MouseEvent) {
    const selectedIds = $multiSelect.selectedTrackIds;
    const selected = sortedTracks.filter((t) => selectedIds.has(t.id));
    if (selected.length === 0) return;
    const firstIdx = trackIndexMap.get(selected[0].id) ?? 0;
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    openTrackContextMenu(rect.left, rect.bottom, selected[0], firstIdx);
  }

  // Event delegation
  function handleBodyClick(e: MouseEvent) {
    if (justSwiped) return;
    const targetEl = e.target as HTMLElement;
    if (targetEl.closest(".drag-handle, .row-more-btn, .row-save-btn, .track-artist, .col-album-cell")) {
      return;
    }

    const row = targetEl.closest(".track-row") as HTMLElement | null;
    if (!row) {
      if (!effectiveMultiSelectMode) {
        trackSelectionStore.clearSelections();
      }
      return;
    }

    const trackId = parseInt(row.getAttribute("data-track-id") || "0");

    // In multi-select mode, clicking toggles selection
    if (effectiveMultiSelectMode) {
      multiSelect.toggleTrack(trackId);
      return;
    }

    const trackIndex = trackIndexMap.get(trackId);
    if (trackIndex === undefined) return;

    const track = sortedTracks[trackIndex];
    if (!track) return;

    // On mobile, single-tap on a track row plays immediately (do not require double-tap).
    // On desktop, clicking directly on play icon / hover play / cover play overlay plays.
    const isPlayAction = !!targetEl.closest(".hover-play, .cover-play-overlay");
    if (isPlayAction || $isMobile) {
      playTrackAtIndex(trackIndex, trackId);
      return;
    }

    // Desktop OS table selection
    if (e.shiftKey) {
      trackSelectionStore.selectRange(trackIndex, sortedTracks, e.ctrlKey || e.metaKey);
    } else if (e.ctrlKey || e.metaKey) {
      trackSelectionStore.toggleTrack(trackId, trackIndex);
    } else {
      trackSelectionStore.selectSingle(trackId, trackIndex);
    }

    row.focus();
  }

  function handleBodyDoubleClick(e: MouseEvent) {
    if ($isMobile || effectiveMultiSelectMode) return;
    const targetEl = e.target as HTMLElement;
    if (targetEl.closest(".drag-handle, .row-more-btn, .row-save-btn, .track-artist, .col-album-cell")) {
      return;
    }
    const row = targetEl.closest(".track-row");
    if (!row) return;

    const trackId = parseInt(row.getAttribute("data-track-id") || "0");
    const trackIndex = trackIndexMap.get(trackId);

    if (trackIndex === undefined) return;
    playTrackAtIndex(trackIndex, trackId);
  }

  async function handleBodyContextMenu(e: MouseEvent) {
    const row = (e.target as HTMLElement).closest(".track-row");
    if (!row) return;

    e.preventDefault();

    const trackId = parseInt(row.getAttribute("data-track-id") || "0");
    const trackIndex = trackIndexMap.get(trackId);

    if (trackIndex === undefined) return;

    const track = sortedTracks[trackIndex];
    if (!track) return;

    openTrackContextMenu(e.clientX, e.clientY, track, trackIndex);
  }

  function handleBodyLongPress({
    clientX,
    clientY,
    target,
  }: {
    clientX: number;
    clientY: number;
    target: EventTarget | null;
  }) {
    if (effectiveMultiSelectMode || isDragging) return;
    const el = target instanceof HTMLElement ? target : null;
    if (!el || el.closest(".drag-handle, .track-overflow-btn, .row-more-btn, .row-save-btn")) return;

    const row = el.closest(".track-row");
    if (!row) return;

    const trackId = parseInt(row.getAttribute("data-track-id") || "0");
    const trackIndex = trackIndexMap.get(trackId);
    if (trackIndex === undefined) return;

    const track = sortedTracks[trackIndex];
    if (!track) return;

    // Cancel any in-progress horizontal swipe when long-press triggers
    if (swipingRow) {
      swipingRow.classList.remove("swiping", "swipe-queue-ready");
      if (swipingInner) swipingInner.style.transform = "";
      swipingRow = null;
      swipingInner = null;
    }
    swipeTrackId = null;
    swipeDeltaX = 0;

    openTrackContextMenu(clientX, clientY, track, trackIndex);
  }

  function handleImageError(albumArt: string, track: Track) {
    markImageFailed(albumArt);
    void requestCoverFallback(albumArt, {
      type: "track",
      title: track.title,
      artist: track.artist,
      album: track.album,
    });
  }

  // ── Drag and drop for playlist reordering ──
  let draggedIndex: number | null = null;
  let dragOverIndex: number | null = null;
  let isDragging = false;
  let dragGhost: HTMLElement | null = null;
  let dragGrabOffsetY = 0;
  let dragGhostBaseTop = 0;
  let dragGhostOffsetY = 0;
  let dragRowHeight = 48;

  /** Per-row translateY in px, keyed by actual track index. */
  let dragShifts: Record<number, number> = {};

  function computeShifts(dragged: number, over: number | null): Record<number, number> {
    if (over === null) return {};
    const shifts: Record<number, number> = {};
    const dir = over > dragged ? 1 : -1; // dragging down (+1) or up (-1)
    const lo = Math.min(dragged, over);
    const hi = Math.max(dragged, over);
    for (let i = lo; i <= hi; i++) {
      if (i === dragged) continue;
      shifts[i] = dir > 0 ? -dragRowHeight : dragRowHeight;
    }
    return shifts;
  }

  function createGhost(sourceRow: HTMLElement, clientY: number): HTMLElement {
    const rect = sourceRow.getBoundingClientRect();
    dragRowHeight = rect.height;
    dragGrabOffsetY = clientY - rect.top;
    dragGhostBaseTop = rect.top;
    dragGhostOffsetY = 0;

    const ghost = sourceRow.cloneNode(true) as HTMLElement;
    ghost.classList.remove("dragging", "drag-over", "playing", "selected");
    ghost.style.cssText = [
      `position: fixed`,
      `top: ${rect.top}px`,
      `left: ${rect.left}px`,
      `width: ${rect.width}px`,
      `height: ${rect.height}px`,
      `pointer-events: none`,
      `z-index: 9999`,
      `opacity: 0.95`,
      `border-radius: var(--radius-md, 8px)`,
      `box-shadow: 0 8px 32px rgba(0,0,0,0.45), 0 2px 8px rgba(0,0,0,0.25)`,
      `transform: translate3d(0, 0, 0) rotate(1.5deg) scale(1.02)`,
      `transform-origin: center center`,
      `background: var(--bg-highlight)`,
      `transition: none`,
      `will-change: transform`,
    ].join('; ');
    document.body.appendChild(ghost);
    return ghost;
  }

  function handlePointerDown(e: PointerEvent, actualIndex: number) {
    if (!playlistId) return;
    if (sortField !== null) {
      addToast(
        $_("trackList.resetSortToReorder", {
          default: "Reset sort to Default order to drag-reorder playlist tracks",
        }),
        "info",
      );
      return;
    }

    e.preventDefault();
    e.stopPropagation();
    e.stopImmediatePropagation();

    const handle = e.currentTarget as HTMLElement;
    handle.setPointerCapture(e.pointerId);

    // Find the track-row ancestor to clone
    const row = handle.closest('.track-row') as HTMLElement | null;
    if (row) dragGhost = createGhost(row, e.clientY);

    isDragging = true;
    draggedIndex = actualIndex;
    dragOverIndex = null;
    dragShifts = {};

    window.addEventListener("pointermove", handlePointerMove);
    window.addEventListener("pointerup", handlePointerUp);

    cleanupDragListeners = () => {
      window.removeEventListener("pointermove", handlePointerMove);
      window.removeEventListener("pointerup", handlePointerUp);
    };
  }

  function handlePointerMove(e: PointerEvent) {
    if (!isDragging || draggedIndex === null || !playlistId) return;

    // Move ghost
    if (dragGhost) {
      dragGhostOffsetY = e.clientY - dragGrabOffsetY - dragGhostBaseTop;
      dragGhost.style.transform = `translate3d(0, ${dragGhostOffsetY}px, 0) rotate(1.5deg) scale(1.02)`;
    }

    // Compute target index from pointer position relative to the scroll container.
    // This avoids unreliable DOM hit-testing with z-stacked/clipped elements.
    let newOver: number | null = null;
    if (containerElement) {
      const rect = containerElement.getBoundingClientRect();
      // pointer Y relative to the list content (account for scroll)
      const relY = e.clientY - rect.top + containerElement.scrollTop;
      const idx = Math.floor(relY / rowHeight);
      const clamped = Math.max(0, Math.min(sortedTracks.length - 1, idx));
      if (clamped !== draggedIndex) newOver = clamped;
    }

    if (newOver !== dragOverIndex) {
      dragOverIndex = newOver;
      dragShifts = computeShifts(draggedIndex, dragOverIndex);
    }
  }

  async function handlePointerUp() {
    // Fade out ghost
    if (dragGhost) {
      dragGhost.style.transition = 'opacity 120ms ease, transform 120ms ease';
      dragGhost.style.opacity = '0';
      dragGhost.style.transform = `translate3d(0, ${dragGhostOffsetY}px, 0) scale(0.96)`;
      const g = dragGhost;
      setTimeout(() => g.remove(), 130);
      dragGhost = null;
    }

    if (
      isDragging &&
      draggedIndex !== null &&
      dragOverIndex !== null &&
      draggedIndex !== dragOverIndex &&
      playlistId &&
      sortField === null
    ) {
      try {
        await reorderPlaylistTracks(playlistId, draggedIndex, dragOverIndex);
        // Reorder on sortedTracks (what the user sees), then update the source prop.
        // sortedTracks === tracks when no sort is active (common for playlists).
        const newTracks = [...sortedTracks];
        const [removed] = newTracks.splice(draggedIndex, 1);
        newTracks.splice(dragOverIndex, 0, removed);
        tracks = newTracks;
        addToast($_('trackList.tracksReordered'), "success");
      } catch (error) {
        console.error("Failed to reorder tracks:", error);
        addToast($_('trackList.reorderTracksFailed', { values: { error: String(error) } }), "error");
      }
    }

    isDragging = false;
    draggedIndex = null;
    dragOverIndex = null;
    dragShifts = {};

    if (cleanupDragListeners) {
      cleanupDragListeners();
      cleanupDragListeners = null;
    }
  }

  // ── Swipe-to-queue (mobile only) ──
  let swipeStartX = 0;
  let swipeStartY = 0;
  let swipeDeltaX = 0;
  let swipingRow: HTMLElement | null = null;
  let swipingInner: HTMLElement | null = null;
  let swipeTrackId: number | null = null;
  let swipeCommitted = false;
  let swipeReadyHapticSent = false;
  let justSwiped = false;
  let justSwipedTimer: ReturnType<typeof setTimeout> | null = null;
  const SWIPE_THRESHOLD = 80; // px to trigger add-to-queue
  const SWIPE_MAX = 120;
  let swipeResetTimer: ReturnType<typeof setTimeout> | null = null;

  function handleSwipeTouchStart(e: TouchEvent) {
    if (!$isMobile || effectiveMultiSelectMode) return;
    // Don't swipe on drag handles or overflow button
    if ((e.target as HTMLElement).closest(".drag-handle, .row-more-btn, .row-save-btn")) return;

    const touch = e.touches[0];
    swipeStartX = touch.clientX;
    swipeStartY = touch.clientY;
    swipeDeltaX = 0;
    swipeCommitted = false;
    swipeReadyHapticSent = false;

    const row = (e.target as HTMLElement).closest(".track-row") as HTMLElement | null;
    if (row) {
      swipingRow = row;
      swipingInner = row.querySelector(".track-row-inner") as HTMLElement | null;
      swipeTrackId = parseInt(row.getAttribute("data-track-id") || "0");
    }
  }

  let swipeRafId: number | null = null;
  let pendingSwipeX = 0;

  function flushSwipeTransform() {
    swipeRafId = null;
    if (swipingInner) {
      swipingInner.style.transition = "none";
      swipingInner.style.transform = pendingSwipeX === 0 ? "" : `translate3d(${pendingSwipeX}px, 0, 0)`;
    }
  }

  function handleSwipeTouchMove(e: TouchEvent) {
    if (!swipingRow || swipeCommitted) return;

    const touch = e.touches[0];
    const dx = touch.clientX - swipeStartX;
    const dy = touch.clientY - swipeStartY;

    // If vertical movement is dominant, cancel swipe (allow scroll)
    if (Math.abs(dy) > Math.abs(dx) && Math.abs(dx) < 15) {
      if (swipingInner) {
        swipingInner.style.transform = "";
        swipingInner.style.transition = "";
      }
      swipingRow.classList.remove("swiping", "swipe-queue-ready");
      swipingRow = null;
      swipingInner = null;
      return;
    }

    // Only right-swipe
    if (dx < 0) {
      swipeDeltaX = 0;
      swipeReadyHapticSent = false;
      if (swipingInner) swipingInner.style.transform = "";
      swipingRow.classList.remove("swipe-queue-ready");
      return;
    }

    // Prevent vertical scroll while swiping
    e.preventDefault();

    swipeDeltaX = Math.min(dx, SWIPE_MAX);
    swipingRow.classList.add("swiping");
    pendingSwipeX = swipeDeltaX;
    if (swipeRafId === null) {
      swipeRafId = requestAnimationFrame(flushSwipeTransform);
    }

    // Visual & haptic feedback when crossing threshold
    if (swipeDeltaX >= SWIPE_THRESHOLD) {
      if (!swipeReadyHapticSent) {
        swipeReadyHapticSent = true;
        hapticImpact("light");
      }
      swipingRow.classList.add("swipe-queue-ready");
    } else {
      swipeReadyHapticSent = false;
      swipingRow.classList.remove("swipe-queue-ready");
    }
  }

  function handleSwipeTouchEnd() {
    if (swipeRafId !== null) {
      cancelAnimationFrame(swipeRafId);
      swipeRafId = null;
    }
    if (!swipingRow) return;

    const row = swipingRow;
    const inner = swipingInner;
    const trackId = swipeTrackId;

    if (swipeDeltaX > 10) {
      justSwiped = true;
      if (justSwipedTimer) clearTimeout(justSwipedTimer);
      justSwipedTimer = setTimeout(() => {
        justSwiped = false;
      }, 120);
    }

    if (swipeDeltaX >= SWIPE_THRESHOLD && trackId) {
      swipeCommitted = true;
      row.classList.add("swipe-queue-added", "swipe-animating");
      row.classList.remove("swipe-queue-ready");

      // Find track and add to queue
      const trackIndex = trackIndexMap.get(trackId);
      if (trackIndex !== undefined) {
        const track = sortedTracks[trackIndex];
        if (track) {
          addToQueue([track]);
          addToast($_('trackList.addedToQueueWithTitle', { values: { title: track.title } }), "success");
        }
      }

      // Animate back after short delay
      swipeResetTimer = setTimeout(() => {
        if (inner) {
          inner.style.transition = "transform 0.25s ease";
          inner.style.transform = "";
        }
        row.classList.remove("swipe-queue-added", "swiping");
        setTimeout(() => row.classList.remove("swipe-animating"), 260);
      }, 400);
    } else {
      // Snap back
      row.classList.add("swipe-animating");
      if (inner) {
        inner.style.transition = "transform 0.25s ease";
        inner.style.transform = "";
      }
      row.classList.remove("swipe-queue-ready", "swiping");
      setTimeout(() => row.classList.remove("swipe-animating"), 260);
    }

    swipingRow = null;
    swipingInner = null;
    swipeTrackId = null;
    swipeDeltaX = 0;
  }



  function formatDateAdded(dateAdded?: string | null): string {
    if (!dateAdded) return $_('common.unknown');

    const raw = dateAdded.trim();
    const isoLike = raw.replace(" ", "T").replace(/([+-]\d{2})(\d{2})$/, "$1:$2");
    const parsed = new Date(isoLike);
    if (!isNaN(parsed.getTime())) return parsed.toLocaleDateString();

    // Fallback for plain sqlite datetime (YYYY-MM-DD HH:MM:SS)
    const match = raw.match(/^(\d{4})-(\d{2})-(\d{2})/);
    if (match) {
      const [, y, m, d] = match;
      const fallback = new Date(Number(y), Number(m) - 1, Number(d));
      return isNaN(fallback.getTime())
        ? `${y}-${m}-${d}`
        : fallback.toLocaleDateString();
    }

    return raw;
  }

  // ── Alphabetical jump ───────────────────────────────────────────────────
  // With "Alphabetical jump" on (keyboard shortcuts modal) and the list sorted by title, artist
  // or album, typing a letter scrolls to the first track in the list that starts with it.
  const JUMP_SORT_FIELDS = new Set<SortField>(["title", "artist", "album"]);
  let jumpInFlight = false;

  function jumpValue(track: Track): string {
    const raw =
      sortField === "title"
        ? track.title
        : sortField === "artist"
          ? track.artist
          : track.album;
    // same normalisation the sort itself uses (lower-cased), minus leading spaces
    return (raw || "").toLowerCase().trimStart();
  }

  function findFirstStartingWith(char: string): number {
    for (let i = 0; i < sortedTracks.length; i++) {
      if (jumpValue(sortedTracks[i]).startsWith(char)) return i;
    }
    return -1;
  }

  // the main library list is loaded in batches; a letter may sit in a batch that isn't loaded yet
  function canLoadMoreLibrary(): boolean {
    const library = get(libraryTracks);
    return (tracks === library || scrollKey === "tracks") && library.length < get(trackCount);
  }

  // ── Jump indicator: an A–Z strip on the right with a bubble for the jumped-to letter ──
  const JUMP_STRIP_LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ".split("");
  const JUMP_BUBBLE_MS = 800; // how long the letter bubble stays
  const JUMP_STRIP_IDLE_MS = 1600; // the strip goes away this long after the last key press

  let jumpStripVisible = false;
  let jumpBubbleVisible = false;
  let jumpLetter = "";
  let jumpLetterIndex = -1; // position in the strip; -1 for letters outside A–Z (e.g. Cyrillic)
  let jumpMatched = true;
  let jumpBubbleTimer: ReturnType<typeof setTimeout> | undefined;
  let jumpStripTimer: ReturnType<typeof setTimeout> | undefined;

  function showJumpIndicator(char: string) {
    jumpLetter = char.toUpperCase();
    jumpLetterIndex = JUMP_STRIP_LETTERS.indexOf(jumpLetter);
    jumpMatched = true;
    jumpStripVisible = true;
    jumpBubbleVisible = true;

    // every key press restarts both timers: bubble fades first, strip after a quiet period
    clearTimeout(jumpBubbleTimer);
    clearTimeout(jumpStripTimer);
    jumpBubbleTimer = setTimeout(() => (jumpBubbleVisible = false), JUMP_BUBBLE_MS);
    jumpStripTimer = setTimeout(() => (jumpStripVisible = false), JUMP_STRIP_IDLE_MS);
  }

  onDestroy(() => {
    clearTimeout(jumpBubbleTimer);
    clearTimeout(jumpStripTimer);
  });

  function scrollToIndex(index: number) {
    if (!containerElement) return;
    if (externalScroll && scrollParent) {
      const parentRect = scrollParent.getBoundingClientRect();
      const bodyRect = containerElement.getBoundingClientRect();
      const bodyTopInParent = bodyRect.top - parentRect.top + scrollParent.scrollTop;
      scrollParent.scrollTop = bodyTopInParent + index * rowHeight;
      return;
    }
    containerElement.scrollTop = index * rowHeight;
  }

  let scrubberEl: HTMLElement | null = null;
  let lastScrubLetter = "";

  async function jumpToLetter(char: string) {
    if (jumpInFlight) return;
    const normalized = char.toLowerCase();
    showJumpIndicator(normalized);

    jumpInFlight = true;
    try {
      let index = findFirstStartingWith(normalized);

      // not in what's loaded: keep loading library batches until found or none are left
      let busyRetries = 0;
      while (index === -1 && canLoadMoreLibrary()) {
        const loaded = await loadMoreTracks();
        if (!loaded) {
          if (++busyRetries > 20) break;
          await new Promise((resolve) => setTimeout(resolve, 100));
          continue;
        }
        busyRetries = 0;
        await tick();
        index = findFirstStartingWith(normalized);
      }

      if (index !== -1) {
        scrollToIndex(index);
        trackSelectionStore.setFocusedIndex(index);
      } else if (jumpLetter === normalized.toUpperCase()) {
        jumpMatched = false;
      }
    } finally {
      jumpInFlight = false;
    }
  }

  function handleScrubberTouch(e: TouchEvent) {
    if (!scrubberEl || e.touches.length === 0) return;
    e.preventDefault();
    const rect = scrubberEl.getBoundingClientRect();
    if (rect.height <= 0) return;
    const relY = Math.max(0, Math.min(rect.height - 1, e.touches[0].clientY - rect.top));
    const idx = Math.min(
      JUMP_STRIP_LETTERS.length - 1,
      Math.floor((relY / rect.height) * JUMP_STRIP_LETTERS.length),
    );
    const letter = JUMP_STRIP_LETTERS[idx];
    if (letter && letter !== lastScrubLetter) {
      lastScrubLetter = letter;
      jumpToLetter(letter);
    }
  }

  function handleScrubberTouchEnd() {
    lastScrubLetter = "";
  }

  async function handleAlphabeticalJump(e: KeyboardEvent) {
    const settings = get(appSettings);
    if (!settings.alphabeticalJump || !settings.shortcutsEnabled) return;

    // bare letters only (Alt + letter etc. stay shortcuts), ignore key-repeat
    if (e.ctrlKey || e.altKey || e.metaKey || e.shiftKey || e.repeat || e.defaultPrevented) return;
    if (!/^\p{L}$/u.test(e.key)) return;

    // only when the order the user sees is alphabetical
    if (!sortField || !JUMP_SORT_FIELDS.has(sortField)) return;

    // not while typing, in a dialog/overlay, or when this list isn't the one on screen
    if (isInputElement(e.target)) return;
    if (get(isShortcutsHelpVisible) || get(isFullScreen) || metadataModalTrack) return;
    if (!containerElement || containerElement.getClientRects().length === 0) return;
    if (jumpInFlight) return;

    e.preventDefault();
    await jumpToLetter(e.key);
  }

  function ensureIndexVisible(index: number) {
    if (!containerElement) return;
    if (externalScroll && scrollParent) {
      const parentRect = scrollParent.getBoundingClientRect();
      const bodyRect = containerElement.getBoundingClientRect();
      const bodyTopInParent = bodyRect.top - parentRect.top + scrollParent.scrollTop;
      const itemTop = bodyTopInParent + index * rowHeight;
      const itemBottom = itemTop + rowHeight;
      const viewTop = scrollParent.scrollTop;
      const viewBottom = viewTop + scrollParent.clientHeight;
      if (itemTop < viewTop) {
        scrollParent.scrollTop = itemTop;
      } else if (itemBottom > viewBottom) {
        scrollParent.scrollTop = itemBottom - scrollParent.clientHeight;
      }
      return;
    }
    const itemTop = index * rowHeight;
    const itemBottom = itemTop + rowHeight;
    const viewTop = containerElement.scrollTop;
    const viewBottom = viewTop + containerHeight;

    if (itemTop < viewTop) {
      containerElement.scrollTop = itemTop;
    } else if (itemBottom > viewBottom) {
      containerElement.scrollTop = itemBottom - containerHeight;
    }
  }

  async function focusRowByIndex(index: number) {
    ensureIndexVisible(index);
    await tick();
    if (!containerElement) return;
    const rowEl = containerElement.querySelector(`[data-track-index="${index}"]`) as HTMLElement | null;
    if (rowEl) {
      rowEl.focus();
    }
  }

  async function handleTableKeydown(e: KeyboardEvent) {
    if (isInputElement(e.target)) return;
    if (get(isShortcutsHelpVisible) || get(isFullScreen) || metadataModalTrack) return;
    if (!containerElement || containerElement.getClientRects().length === 0) return;

    const isInsideList = !!rootElement && (rootElement.contains(document.activeElement) || rootElement.contains(e.target as Node));
    if (!isInsideList) return;

    // Ctrl / Cmd + A: Select all currently loaded/displayed tracks
    if ((e.ctrlKey || e.metaKey) && (e.key === "a" || e.key === "A")) {
      e.preventDefault();
      if (effectiveMultiSelectMode) {
        multiSelect.selectAll(sortedTracks.map((t) => t.id));
      } else {
        trackSelectionStore.selectAll(sortedTracks.map((t) => t.id));
      }
      return;
    }

    const targetEl = e.target as HTMLElement | null;
    const isInteractiveChild = !!targetEl?.closest("button, [role='checkbox'], a");
    if (isInteractiveChild && (e.key === " " || e.code === "Space" || e.key === "Enter")) {
      return;
    }

    const activeEl = document.activeElement as HTMLElement | null;
    const activeRow = activeEl?.closest(".track-row") as HTMLElement | null;
    const activeRowAttr = activeRow?.getAttribute("data-track-index");
    const activeRowIndex = activeRowAttr !== null && activeRowAttr !== undefined && activeRowAttr !== ""
      ? parseInt(activeRowAttr, 10)
      : null;

    const currentState = trackSelectionStore.getState();
    const currentFocused =
      currentState.focusedIndex !== null
        ? currentState.focusedIndex
        : (activeRowIndex !== null && !Number.isNaN(activeRowIndex) ? activeRowIndex : null);

    // D-Pad Left/Right between track row, save button (if enabled), and overflow menu button on mobile/TV
    if (($isMobile || $isTV) && !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey && activeRow) {
      const saveBtn = activeRow.querySelector<HTMLButtonElement>(".row-save-btn:not(:disabled)");
      const moreBtn = activeRow.querySelector<HTMLButtonElement>(".row-more-btn");
      const inSave = !!activeEl?.closest(".row-save-btn");
      const inMore = !!activeEl?.closest(".row-more-btn");

      if (e.key === "ArrowRight") {
        if (!inSave && !inMore) {
          const target = saveBtn || moreBtn;
          if (target) {
            e.preventDefault();
            target.focus();
            return;
          }
        } else if (inSave && moreBtn) {
          e.preventDefault();
          moreBtn.focus();
          return;
        }
      } else if (e.key === "ArrowLeft") {
        if (inMore) {
          e.preventDefault();
          (saveBtn || activeRow).focus();
          return;
        } else if (inSave) {
          e.preventDefault();
          activeRow.focus();
          return;
        }
      }
    }

    // Spacebar: Play/Pause or toggle
    if (e.key === " " || e.code === "Space") {
      if (isInsideList) {
        e.preventDefault();
        e.stopPropagation();
        if (currentFocused !== null && currentFocused >= 0 && currentFocused < sortedTracks.length) {
          const focusedTrack = sortedTracks[currentFocused];
          if (focusedTrack) {
            if ($currentTrack?.id === focusedTrack.id) {
              togglePlay();
            } else {
              if (onPlayTrack) {
                onPlayTrack(focusedTrack, currentFocused, sortedTracks);
                return;
              }
              if (queueTracks) {
                const globalIndex = queueTracks.findIndex((t) => t.id === focusedTrack.id);
                if (globalIndex !== -1) {
                  playTracks(queueTracks, globalIndex, playbackContext);
                  return;
                }
              }
              playTracks(sortedTracks, currentFocused, playbackContext);
            }
            return;
          }
        }
        togglePlay();
        return;
      }
    }

    // Enter: Start playback of selected/focused track in queue context
    if (e.key === "Enter") {
      if (isInsideList && currentFocused !== null && currentFocused >= 0 && currentFocused < sortedTracks.length) {
        const focusedTrack = sortedTracks[currentFocused];
        if (focusedTrack && !getCachedUnavailable(focusedTrack)) {
          e.preventDefault();
          if (onPlayTrack) {
            onPlayTrack(focusedTrack, currentFocused, sortedTracks);
            return;
          }
          if (queueTracks) {
            const globalIndex = queueTracks.findIndex((t) => t.id === focusedTrack.id);
            if (globalIndex !== -1) {
              playTracks(queueTracks, globalIndex, playbackContext);
              return;
            }
          }
          playTracks(sortedTracks, currentFocused, playbackContext);
          return;
        }
      }
    }

    // Escape: Clear selection
    if (e.key === "Escape") {
      if (currentState.selectedTrackIds.size > 0) {
        e.preventDefault();
        trackSelectionStore.clearSelections();
        return;
      }
    }

    // Arrow navigation & page navigation
    if (e.key === "ArrowDown" || e.key === "ArrowUp" || e.key === "Home" || e.key === "End" || e.key === "PageDown" || e.key === "PageUp") {
      if (!isInsideList) return;
      if (sortedTracks.length === 0) return;

      // Allow D-Pad spatial navigation to exit list at top/bottom boundaries
      if ($isMobile || $isTV) {
        if (e.key === "ArrowUp" && (currentFocused === 0 || !activeRow)) {
          return;
        }
        if (e.key === "ArrowDown" && currentFocused === sortedTracks.length - 1) {
          return;
        }
      }

      e.preventDefault();
      let nextIndex = currentFocused ?? 0;
      const pageSize = Math.max(1, Math.floor(containerHeight / rowHeight));

      if (e.key === "ArrowDown") {
        nextIndex = currentFocused === null ? 0 : Math.min(sortedTracks.length - 1, currentFocused + 1);
      } else if (e.key === "ArrowUp") {
        nextIndex = currentFocused === null ? 0 : Math.max(0, currentFocused - 1);
      } else if (e.key === "Home") {
        nextIndex = 0;
      } else if (e.key === "End") {
        nextIndex = sortedTracks.length - 1;
      } else if (e.key === "PageDown") {
        nextIndex = Math.min(sortedTracks.length - 1, (currentFocused ?? 0) + pageSize);
      } else if (e.key === "PageUp") {
        nextIndex = Math.max(0, (currentFocused ?? 0) - pageSize);
      }

      if (e.shiftKey) {
        trackSelectionStore.selectRange(nextIndex, sortedTracks, e.ctrlKey || e.metaKey);
      } else if (e.ctrlKey || e.metaKey) {
        trackSelectionStore.setFocusedIndex(nextIndex);
      } else {
        trackSelectionStore.selectSingle(sortedTracks[nextIndex].id, nextIndex);
      }

      await focusRowByIndex(nextIndex);
      return;
    }

    await handleAlphabeticalJump(e);
  }
</script>

<svelte:window on:keydown={handleTableKeydown} />

{#if metadataModalTrack}
  <MetadataModal
    track={metadataModalTrack}
    onClose={() => {
      metadataModalTrack = null;
    }}
  />
{/if}

<div class="track-list" class:external-scroll={externalScroll} bind:this={rootElement}>
  {#if !$isMobile && (showToolbar || hasMixedSources)}
    <div class="list-toolbar" class:has-source-filter={hasMixedSources}>
      {#if hasMixedSources}
        <div
          class="source-filter"
          role="group"
          aria-label={$_('trackList.sourceFilter', { default: 'Track source filter' })}
        >
          <button
            type="button"
            class="source-filter-btn"
            class:active={!localOnlyActive}
            aria-pressed={!localOnlyActive}
            on:click={() => setLocalOnly(false)}
          >
            {$_('common.all', { default: 'All' })}
          </button>
          <button
            type="button"
            class="source-filter-btn"
            class:active={localOnlyActive}
            aria-pressed={localOnlyActive}
            on:click={() => setLocalOnly(true)}
          >
            <Icon name="folder" size={12} />
            <span>{$_('trackList.localOnly', { default: 'Local' })}</span>
          </button>
        </div>
      {/if}
      {#if showToolbar}
        <div class="toolbar-right">
          <span class="toolbar-hint"
            >{showAdvancedMetadata
              ? $_('trackList.detailsShown')
              : $_('trackList.minimalView')}</span
          >
          <button
            type="button"
            class="advanced-toggle"
            title={$_('trackList.sort', { default: 'Sort' })}
            on:click|stopPropagation={openMobileSortMenu}
          >
            {sortField ? `${sortFieldLabel(sortField)} ${sortDirection === 'asc' ? '▲' : '▼'}` : $_('trackList.sort', { default: 'Sort' })}
          </button>
          <button
            class="advanced-toggle"
            title={$_('trackList.toggleMetadataTitle')}
            on:click={() => {
              showAdvancedMetadata = !showAdvancedMetadata;
            }}
          >
            {showAdvancedMetadata ? $_('trackList.hideDetails') : $_('trackList.showDetails')}
          </button>
        </div>
      {/if}
    </div>
  {:else if showMobileActionBar && sortedTracks.length > 0}
    <div class="mobile-track-bar">
      {#if effectiveMultiSelectMode}
        <span class="mobile-select-count">
          {$_("playlist.selectedCount", { values: { count: $multiSelect.selectedTrackIds.size } })}
        </span>
        <div class="mobile-bar-actions">
          <button
            type="button"
            class="mobile-bar-btn"
            on:click={() => {
              if ($multiSelect.selectedTrackIds.size === sortedTracks.length) {
                multiSelect.clearSelections();
              } else {
                multiSelect.selectAll(sortedTracks.map((t) => t.id));
              }
            }}
          >
            {$multiSelect.selectedTrackIds.size === sortedTracks.length ? $_("playlist.clearAll") : $_("playlist.selectAll")}
          </button>
          <button
            type="button"
            class="mobile-bar-btn"
            disabled={$multiSelect.selectedTrackIds.size === 0}
            on:click|stopPropagation={openMobileBulkActions}
          >
            <Icon name="more-vertical" size={16} />
            <span>{$_("common.actions", { default: "Actions" })}</span>
          </button>
          <button
            type="button"
            class="mobile-bar-btn primary-pill"
            on:click={exitMobileSelect}
          >
            {$_("shortcuts.doneEditing", { default: "Done" })}
          </button>
        </div>
      {:else}
        <div class="mobile-bar-actions">
          <button
            type="button"
            class="mobile-bar-btn primary-pill"
            on:click={handleMobilePlayAll}
          >
            <Icon name="play" size={16} />
            <span>{$_("artist.playAll")}</span>
          </button>
          <button
            type="button"
            class="mobile-bar-btn"
            on:click={handleMobileShuffleAll}
          >
            <Icon name="shuffle" size={16} />
            <span>{$_("liked.shuffle")}</span>
          </button>
        </div>
        <div class="mobile-bar-actions">
          <button
            type="button"
            class="mobile-bar-btn"
            class:active={sortField !== null || localOnlyActive}
            on:click|stopPropagation={openMobileSortMenu}
          >
            <Icon name="arrow-up-down" size={16} />
            <span>
              {#if localOnlyActive && sortField}
                {sortFieldLabel(sortField)} · {$_("trackList.localOnlyShort", { default: "Local" })}
              {:else if localOnlyActive}
                {$_("trackList.localOnlyShort", { default: "Local" })}
              {:else if sortField}
                {sortFieldLabel(sortField)}
              {:else}
                {$_("trackList.sort", { default: "Sort" })}
              {/if}
            </span>
          </button>
          <button
            type="button"
            class="mobile-bar-btn"
            on:click={enterMobileSelect}
          >
            <Icon name="check-circle" size={16} />
            <span>{$_("trackList.select", { default: "Select" })}</span>
          </button>
        </div>
      {/if}
    </div>
  {/if}

  <!-- Header stays fixed -->
  <TrackListHeader
    multiSelectMode={effectiveMultiSelectMode}
    {showAlbum}
    {playlistId}
    {scrollbarWidth}
    {sortedTracks}
    {sortField}
    {sortDirection}
    {toggleSort}
    {allowMultiSelectEntry}
    {onEnterMultiSelect}
    hasSaveAction={!!onSaveTrack}
  />

  <!-- Virtualized scrolling container -->
  {#if sortedTracks.length > 0}
    <!-- Event delegation - handlers on container instead of each row -->
    <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
    <div
      class="list-body"
      class:no-album={!showAlbum}
      class:with-drag={playlistId !== null && !effectiveMultiSelectMode}
      class:multiselect={effectiveMultiSelectMode}
      class:mobile-album={mobileViewMode === "album"}
      class:mobile-playlist={mobileViewMode === "playlist"}
      class:mobile-library={mobileViewMode === "library"}
      class:has-save-action={!!onSaveTrack}
      class:is-dragging={isDragging}
      on:scroll={handleScroll}
      on:click={handleBodyClick}
      on:dblclick={handleBodyDoubleClick}
      on:contextmenu={handleBodyContextMenu}
      use:longpress={{ onLongPress: handleBodyLongPress }}
      on:touchstart={handleSwipeTouchStart}
      on:touchmove={handleSwipeTouchMove}
      on:touchend={handleSwipeTouchEnd}
      on:touchcancel={handleSwipeTouchEnd}
      bind:this={containerElement}
    >
      <div
        class="virtual-spacer"
        style="height: {virtualScrollState.totalHeight}px;"
      >
        <div
          class="virtual-content"
          style="top: 0; transform: translate3d(0, {Math.round(virtualScrollState.offsetY)}px, 0);"
        >
          {#each visibleTracksWithMetadata as { track, albumArt, unavailable, formattedDate }, index (`${track.id}-${virtualScrollState.startIndex + index}`)}
            {@const actualIndex = virtualScrollState.startIndex + index}
            {@const effectiveAlbumArt = albumArt ? ($coverFallbackUrls[albumArt] || albumArt) : null}
            {@const isSelected = effectiveMultiSelectMode ? $multiSelect.selectedTrackIds.has(track.id) : $trackSelectionStore.selectedTrackIds.has(track.id)}
            {@const isFocused = $trackSelectionStore.focusedIndex === actualIndex}
            <TrackListRow
              {track}
              albumArt={effectiveAlbumArt}
              {unavailable}
              {formattedDate}
              {actualIndex}
              {isSelected}
              {isFocused}
              {showAlbum}
              {playlistId}
              multiSelectMode={effectiveMultiSelectMode}
              {playingTrackId}
              isPlaying={$isPlaying}
              failedImages={$failedImageUrls}
              {showAdvancedMetadata}
              isDragging={draggedIndex === actualIndex}
              isDragOver={dragOverIndex === actualIndex}
              dragShift={isDragging ? (dragShifts[actualIndex] ?? 0) : 0}
              onPointerDown={handlePointerDown}
              onImageError={handleImageError}
              onMoreClick={handleRowMoreClick}
              {onSaveTrack}
              isSaved={isTrackSaved ? isTrackSaved(track) : false}
              isSaving={savingTrackKey !== null && (track.external_id === savingTrackKey || String(track.id) === savingTrackKey)}
            />
          {/each}
        </div>
      </div>
    </div>
  {:else}
    <div class="list-body">
      <div class="empty-state-wrapper">
        <EmptyState
          icon="music"
          title={$_('trackList.noTracksFound')}
          description={$_('trackList.addFolderToGetStarted')}
          actionLabel={playlistId === null ? $_('settings.addFolder', { default: 'Add Music Folder' }) : ''}
          onAction={playlistId === null ? () => goToSettings() : null}
        />
      </div>
    </div>
  {/if}

  <!-- Alphabetical jump indicator (purely visual) -->
  {#if !$isMobile}
    <div
      class="jump-strip"
      class:visible={jumpStripVisible}
      style="right: {scrollbarWidth + 8}px;"
      aria-hidden="true"
    >
      {#each JUMP_STRIP_LETTERS as letter, i}
        <span class="jump-cell">
          <span class="jump-glyph" class:active={jumpStripVisible && i === jumpLetterIndex}>{letter}</span>
          {#if jumpBubbleVisible && i === jumpLetterIndex}
            <span class="jump-bubble" class:nomatch={!jumpMatched} transition:fade={{ duration: 180 }}>{letter}</span>
          {/if}
        </span>
      {/each}
      <!-- letters outside A–Z (e.g. Cyrillic) have no cell: show the bubble beside the strip centre -->
      {#if jumpBubbleVisible && jumpLetterIndex === -1}
        <span class="jump-bubble jump-bubble-free" class:nomatch={!jumpMatched} transition:fade={{ duration: 180 }}>{jumpLetter}</span>
      {/if}
    </div>
  {:else if sortedTracks.length > 20 && sortField && JUMP_SORT_FIELDS.has(sortField) && !externalScroll}
    <div
      class="mobile-alpha-scrubber"
      bind:this={scrubberEl}
      on:touchstart={handleScrubberTouch}
      on:touchmove={handleScrubberTouch}
      on:touchend={handleScrubberTouchEnd}
      on:touchcancel={handleScrubberTouchEnd}
      aria-label={$_('trackList.alphabeticalScrubber', { default: 'Alphabetical fast scroll' })}
    >
      {#each JUMP_STRIP_LETTERS as letter, i}
        <span class="scrubber-letter" class:active={jumpBubbleVisible && i === jumpLetterIndex}>{letter}</span>
      {/each}
      {#if jumpBubbleVisible && jumpLetterIndex >= 0}
        <span
          class="jump-bubble mobile-scrubber-bubble"
          class:nomatch={!jumpMatched}
          style="top: {((jumpLetterIndex + 0.5) / JUMP_STRIP_LETTERS.length) * 100}%;"
          transition:fade={{ duration: 150 }}
        >
          {jumpLetter}
        </span>
      {/if}
    </div>
  {/if}
</div>

<style>
  .track-list {
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow: hidden;
    position: relative; /* anchors the jump strip */
  }

  .track-list.external-scroll {
    height: auto;
    overflow: visible;
  }

  .track-list.external-scroll .list-body {
    flex: none;
    overflow: visible;
  }

  .mobile-track-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: var(--spacing-sm);
    padding: var(--spacing-xs) var(--spacing-md);
    min-height: 48px;
    flex-shrink: 0;
  }

  .mobile-bar-actions {
    display: flex;
    align-items: center;
    gap: var(--spacing-xs);
    flex-shrink: 0;
  }

  .mobile-select-count {
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-semibold);
    color: var(--accent-primary);
    white-space: nowrap;
  }

  .mobile-bar-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: 44px;
    min-width: 44px;
    padding: 0 12px;
    border-radius: var(--radius-full);
    background-color: var(--surface-subtle, rgba(255, 255, 255, 0.08));
    color: var(--text-primary);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-semibold);
    white-space: nowrap;
    transition: background-color var(--transition-fast);
  }

  .mobile-bar-btn:active:not(:disabled) {
    background-color: var(--surface-subtle-hover, rgba(255, 255, 255, 0.14));
  }

  .mobile-bar-btn.active {
    color: var(--accent-primary);
    background-color: var(--accent-subtle);
  }

  .mobile-bar-btn.primary-pill {
    background-color: var(--accent-primary);
    color: var(--text-on-accent, #fff);
    padding: 0 16px;
  }

  /* alphabetical jump indicator */
  .jump-strip {
    position: absolute;
    top: 50%;
    transform: translateY(-50%);
    height: min(390px, calc(100% - 96px));
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    align-items: center;
    padding: 2px 0;
    pointer-events: none;
    z-index: 20;
    opacity: 0;
    transition: opacity 0.3s ease;
  }

  .jump-strip.visible {
    opacity: 1;
    transition-duration: 0.15s;
  }

  .jump-cell {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 14px;
    flex: 1 1 0;
    min-height: 0;
  }

  .jump-glyph {
    display: block;
    color: var(--text-secondary);
    opacity: 0.75;
    font-size: 10px;
    line-height: 1;
    font-weight: 500;
    transition: transform 0.15s ease, opacity 0.15s ease, color 0.15s ease;
  }

  .jump-glyph.active {
    color: var(--accent-primary);
    opacity: 1;
    font-weight: 700;
    transform: scale(1.6);
  }

  .jump-bubble {
    position: absolute;
    right: calc(100% + 10px);
    top: 50%;
    transform: translateY(-50%);
    min-width: 28px;
    height: 28px;
    padding: 0 6px;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    justify-content: center;
    background: #fff;
    color: #000;
    border-radius: 6px;
    font-size: 16px;
    font-weight: 700;
    line-height: 1;
    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.35);
  }

  .jump-bubble.nomatch {
    background: rgba(255, 255, 255, 0.55);
  }

  /* letters with no strip cell (non A–Z) */
  .jump-bubble-free {
    top: 50%;
  }

  @media (prefers-reduced-motion: reduce) {
    .jump-glyph {
      transition: none;
    }
  }

  .list-toolbar {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: 10px;
    padding: 6px var(--spacing-md) 0;
  }

  .list-toolbar.has-source-filter {
    justify-content: space-between;
  }

  .toolbar-right {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-left: auto;
  }

  .source-filter {
    display: inline-flex;
    align-items: center;
    padding: 2px;
    gap: 2px;
    border-radius: var(--radius-full, 9999px);
    background: var(--bg-highlight, rgba(255, 255, 255, 0.06));
    border: 1px solid var(--border-subtle, var(--border-color));
  }

  .source-filter-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 3px 10px;
    border-radius: var(--radius-full, 9999px);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-medium);
    color: var(--text-secondary);
    background: transparent;
    border: none;
    cursor: pointer;
    transition: background-color var(--transition-fast), color var(--transition-fast);
  }

  .source-filter-btn:hover:not(.active) {
    color: var(--text-primary);
  }

  .source-filter-btn.active {
    background: var(--bg-elevated, var(--bg-base));
    color: var(--text-primary);
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.2);
  }

  .toolbar-hint {
    font-size: 0.72rem;
    color: var(--text-subdued);
  }

  .advanced-toggle {
    background: transparent;
    border: 1px solid var(--border-color);
    color: var(--text-secondary);
    border-radius: var(--radius-sm);
    padding: 2px 8px;
    font-size: var(--font-size-xs);
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
  }

  .advanced-toggle:hover {
    color: var(--text-primary);
    border-color: var(--text-secondary);
  }

  :global(.list-header) {
    display: grid;
    grid-template-columns: 40px 1fr 1fr 80px 140px;
    gap: var(--spacing-md);
    padding: var(--spacing-sm) var(--spacing-md);
    padding-right: calc(var(--spacing-md) + var(--scrollbar-width, 0px));
    padding-left: var(--spacing-lg);
    border-bottom: 1px solid var(--border-color);
    font-size: 0.78rem;
    font-weight: var(--font-weight-medium);
    text-transform: uppercase;
    letter-spacing: 0.1em;
    line-height: 1.1;
    color: var(--text-subdued);
    background-color: var(--bg-base);
    z-index: 10;
    flex-shrink: 0;
  }

  :global(.list-header.with-drag) { grid-template-columns: 32px 40px 1fr 1fr 80px 140px; }
  :global(.list-header.no-album) { grid-template-columns: 40px 1fr 80px 140px; }
  :global(.list-header.no-album.with-drag) { grid-template-columns: 32px 40px 1fr 80px 140px; }
  :global(.list-header.multiselect) { grid-template-columns: 40px 40px 1fr 1fr 80px 140px; }
  :global(.list-header.multiselect.no-album) { grid-template-columns: 40px 40px 1fr 80px 140px; }
  :global(.list-header.has-save-action) { grid-template-columns: 40px 1fr 1fr 80px 64px; }
  :global(.list-header.has-save-action.with-drag) { grid-template-columns: 32px 40px 1fr 1fr 80px 64px; }
  :global(.list-header.has-save-action.no-album) { grid-template-columns: 40px 1fr 80px 64px; }
  :global(.list-header.has-save-action.no-album.with-drag) { grid-template-columns: 32px 40px 1fr 80px 64px; }
  :global(.list-header.has-save-action.multiselect) { grid-template-columns: 40px 40px 1fr 1fr 80px 64px; }
  :global(.list-header.has-save-action.multiselect.no-album) { grid-template-columns: 40px 40px 1fr 80px 64px; }

  :global(.col-header) {
    background: none; border: none; padding: 0; font: inherit; color: inherit;
    text-transform: inherit; letter-spacing: inherit; cursor: default;
    display: flex; align-items: center; gap: 4px;
    transition: color var(--transition-fast); user-select: none;
    justify-self: stretch; width: 100%;
    font-size: inherit; font-weight: inherit; line-height: inherit;
  }
  :global(.col-header.sortable) { cursor: pointer; }
  :global(.col-header.sortable:hover) { color: var(--text-primary); }
  :global(.col-header.col-drag) { cursor: default; }
  :global(.col-header.col-num) { justify-content: center; }
  :global(.col-header.col-artist) { justify-content: flex-start; padding-left: 36px; }
  :global(.col-header.col-album) { justify-content: flex-start; }
  :global(.col-header.col-duration) { justify-content: flex-end; }
  :global(.col-header.col-date-added) { justify-content: flex-end; }
  :global(.col-header.col-checkbox) { display: flex; align-items: center; justify-content: center; }
  :global(.sort-icon) { color: var(--accent-primary); font-size: var(--font-size-xs); }

  /* pan-y => vertical scroll stays on the compositor, only horizontal swipes reach the touch handlers */
  .list-body { flex: 1; overflow-y: auto; overflow-x: hidden; position: relative; overscroll-behavior-y: contain; touch-action: pan-y; -webkit-touch-callout: none; }
  .virtual-spacer { position: relative; width: 100%; }
  .virtual-content { position: absolute; top: 0; left: 0; right: 0; }

  :global(.track-row-inner) {
    display: contents;
  }

  :global(.track-row) {
    display: grid;
    grid-template-columns: 40px 1fr 1fr 80px 140px;
    gap: var(--spacing-md);
    padding: 6px var(--spacing-md);
    padding-left: var(--spacing-lg);
    align-items: center;
    border-radius: var(--radius-md);
    transition: background-color var(--transition-fast),
                transform 120ms var(--ease-spring-snappy);
    width: 100%; text-align: left; height: 50px; box-sizing: border-box;
  }
  :global(.track-row:active:not(.dragging):not(.unavailable)) {
    transform: scaleX(0.995) scaleY(0.97);
    transform-origin: left center;
  }
  :global(.track-row.has-details) { height: 68px; }
  .list-body.with-drag :global(.track-row) { grid-template-columns: 32px 40px 1fr 1fr 80px 140px; }
  .list-body.no-album :global(.track-row) { grid-template-columns: 40px 1fr 80px 140px; }
  .list-body.no-album.with-drag :global(.track-row) { grid-template-columns: 32px 40px 1fr 80px 140px; }
  .list-body.multiselect :global(.track-row) { grid-template-columns: 40px 40px 1fr 1fr 80px 140px; }
  .list-body.multiselect.no-album :global(.track-row) { grid-template-columns: 40px 40px 1fr 80px 140px; }
  .list-body.has-save-action :global(.track-row) { grid-template-columns: 40px 1fr 1fr 80px 64px; }
  .list-body.has-save-action.with-drag :global(.track-row) { grid-template-columns: 32px 40px 1fr 1fr 80px 64px; }
  .list-body.has-save-action.no-album :global(.track-row) { grid-template-columns: 40px 1fr 80px 64px; }
  .list-body.has-save-action.no-album.with-drag :global(.track-row) { grid-template-columns: 32px 40px 1fr 80px 64px; }
  .list-body.has-save-action.multiselect :global(.track-row) { grid-template-columns: 40px 40px 1fr 1fr 80px 64px; }
  .list-body.has-save-action.multiselect.no-album :global(.track-row) { grid-template-columns: 40px 40px 1fr 80px 64px; }

  :global(.track-row.selected) { background-color: rgba(var(--accent-primary-rgb, 29, 185, 84), 0.16); }
  :global(.track-row.selected:hover) { background-color: rgba(var(--accent-primary-rgb, 29, 185, 84), 0.22); }
  :global(.track-row.selected.playing) { background-color: rgba(var(--accent-primary-rgb, 29, 185, 84), 0.26); }
  :global(.track-row.focused),
  :global(.track-row:focus-visible) {
    outline: 1px solid var(--accent-primary, #1db954);
    outline-offset: -1px;
  }
  :global(.track-row:hover) { background-color: rgba(255, 255, 255, 0.1); cursor: pointer; }
  :global(.track-row.playing) { background-color: var(--bg-surface); }
  :global(.track-row.playing .track-name) { color: var(--accent-primary); }
  :global(.track-row.dragging) { opacity: 0; background: transparent; pointer-events: none; }
  /* Smooth shift during drag — only while is-dragging to avoid layout transitions elsewhere */
  .list-body.is-dragging :global(.track-row:not(.dragging)) {
    transition: transform 160ms cubic-bezier(0.25, 0.46, 0.45, 0.94);
  }
  :global(.track-row.unavailable) { opacity: 0.5; cursor: not-allowed; }
  :global(.track-row.unavailable:hover) { background-color: transparent; }

  :global(.drag-handle) {
    display: flex; align-items: center; justify-content: center;
    width: 24px; height: 24px; color: var(--text-subdued); cursor: grab; opacity: 0;
    transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast); flex-shrink: 0;
    user-select: none; -webkit-user-select: none; touch-action: none;
  }
  :global(.track-row:hover .drag-handle) { opacity: 1; }
  :global(.drag-handle:hover) { color: var(--text-primary); background-color: rgba(255,255,255,0.1); border-radius: var(--radius-sm); }
  :global(.drag-handle:active) { cursor: grabbing; background-color: rgba(255,255,255,0.15); }

  :global(.col-num) { position: relative; display: flex; align-items: center; justify-content: center; text-align: center; color: var(--text-subdued); font-size: var(--font-size-base); }
  :global(.track-row:hover .col-num:not(:has(.playing-icon))) { color: var(--text-primary); }
  :global(.track-index), :global(.hover-play) { transition: opacity var(--transition-fast); }
  :global(.hover-play) { position: absolute; opacity: 0; color: var(--text-primary); font-size: 0.82rem; line-height: 1; }
  :global(.track-row:hover .track-index) { opacity: 0; }
  :global(.track-row:hover .hover-play) { opacity: 1; }
  :global(.track-row.unavailable:hover .hover-play), :global(.track-row.unavailable:hover .track-index) { opacity: 1; }

  :global(.col-cover) { display: flex; align-items: center; justify-content: center; }
  :global(.track-row .cover-image) { width: 40px; height: 40px; border-radius: var(--radius-sm); object-fit: cover; }
  :global(.track-row .cover-placeholder) { width: 40px; height: 40px; border-radius: var(--radius-sm); background-color: var(--bg-highlight); display: flex; align-items: center; justify-content: center; color: var(--text-subdued); }
  :global(.track-row .cover-wrapper) { position: relative; width: 40px; height: 40px; }
  :global(.cover-play-overlay) { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; background-color: rgba(0,0,0,0.6); border-radius: var(--radius-sm); opacity: 0; transition: opacity var(--transition-fast); color: var(--text-primary); }
  :global(.track-row:hover .cover-play-overlay) { opacity: 1; }
  :global(.track-row.playing .cover-play-overlay) { opacity: 0; }

  :global(.playing-icon) { color: var(--accent-primary); animation: pulse 1.5s ease-in-out infinite; }
  @keyframes pulse { 0%, 100% { opacity: 1; } 50% { opacity: 0.5; } }

  :global(.col-title) { display: flex; flex-direction: column; min-width: 0; justify-content: center; gap: 1px; height: 100%; padding-top: 1.5px; }
  :global(.col-artist) { display: flex; align-items: center; min-width: 0; gap: 8px; }
  :global(.artist-thumb) { display: flex; align-items: center; justify-content: center; width: 28px; height: 28px; flex-shrink: 0; }
  :global(.cover-image-small) { width: 28px; height: 28px; border-radius: 6px; object-fit: cover; }
  :global(.cover-placeholder-small) { width: 28px; height: 28px; border-radius: 6px; background-color: var(--bg-highlight); color: var(--text-subdued); display: flex; align-items: center; justify-content: center; }
  :global(.artist-meta) { display: flex; flex-direction: column; justify-content: center; flex: 1; min-width: 0; gap: 2px; }
  :global(.title-row) { display: flex; align-items: center; gap: var(--spacing-sm); min-width: 0; }
  :global(.track-name) { font-size: 0.9375rem; font-weight: var(--font-weight-medium); color: var(--text-primary); line-height: var(--line-height-tight); margin: 0; }

  :global(.quality-tag) { font-size: 0.6rem; font-weight: var(--font-weight-bold); padding: 2px 6px; border-radius: var(--radius-sm); background-color: var(--bg-highlight); color: var(--text-secondary); border: 1px solid var(--border-color); white-space: nowrap; flex-shrink: 0; opacity: 0.7; transition: opacity var(--transition-fast); }
  :global(.track-row:hover .quality-tag) { opacity: 1; }
  :global(.quality-tag.high-quality) { color: var(--accent-primary); border-color: var(--accent-primary); background-color: color-mix(in srgb, var(--accent-primary), transparent 85%); }

  :global(.track-artist) { font-size: var(--font-size-sm); color: var(--text-subdued); background: none; border: none; padding: 0; margin: 0; text-align: left; max-width: fit-content; line-height: var(--line-height-tight); min-height: 0; }
  :global(.track-artist:hover:not(:disabled)) { color: var(--text-primary); text-decoration: underline; cursor: pointer; }
  :global(.media-metadata) {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin-top: 2px;
    min-width: 0;
    overflow: hidden;
  }
  :global(.meta-chip) {
    font-size: 0.65rem;
    line-height: 1.2;
    padding: 1px 6px;
    border-radius: var(--radius-sm, 4px);
    background: var(--surface-subtle, var(--bg-highlight));
    border: 1px solid var(--border-subtle, var(--border-color));
    color: var(--text-subdued);
    white-space: nowrap;
    flex-shrink: 0;
  }

  :global(.col-album-cell) { font-size: var(--font-size-base); color: var(--text-secondary); background: none; border: none; padding: 0; width: 100%; justify-self: stretch; text-align: left; line-height: var(--line-height-tight); }
  :global(.col-album-cell:hover:not(:disabled)) { color: var(--text-primary); text-decoration: underline; cursor: pointer; }
  :global(.col-duration) { text-align: right; font-size: var(--font-size-base); color: var(--text-subdued); display: flex; align-items: center; justify-content: flex-end; }
  :global(.col-date-added) { text-align: right; font-size: var(--font-size-sm); color: var(--text-subdued); display: flex; align-items: center; justify-content: flex-end; }
  :global(.row-save-btn) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 30px;
    height: 30px;
    min-width: 30px;
    min-height: 30px;
    border-radius: var(--radius-full);
    border: none;
    background: transparent;
    color: var(--text-subdued);
    cursor: pointer;
    transition: color var(--transition-fast), background-color var(--transition-fast);
  }
  :global(.row-save-btn:hover:not(:disabled)) {
    color: var(--text-primary);
    background-color: var(--bg-highlight, rgba(255, 255, 255, 0.08));
  }
  :global(.row-save-btn.saved) {
    color: var(--accent-primary);
    cursor: default;
  }
  :global(.row-save-btn:disabled:not(.saved)) {
    cursor: wait;
    opacity: 0.7;
  }
  :global(.row-save-btn:focus-visible) {
    outline: 2px solid var(--accent-primary);
    outline-offset: 2px;
  }
  :global(.row-save-spinner) {
    width: 14px;
    height: 14px;
    border: 2px solid rgba(255, 255, 255, 0.25);
    border-top-color: var(--accent-primary);
    border-radius: 50%;
    animation: row-save-spin 0.7s linear infinite;
  }
  @keyframes row-save-spin {
    to { transform: rotate(360deg); }
  }
  :global(html.layout-mobile .mobile-row-actions) {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 0;
    margin-right: -4px;
  }
  :global(html.layout-mobile .row-save-btn) {
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
  }
  :global(html.layout-mobile .mobile-row-actions .row-more-btn) {
    width: 44px;
    min-width: 44px;
  }
  :global(html.layout-mobile .row-save-btn:active:not(:disabled)) {
    background-color: var(--surface-subtle, rgba(255, 255, 255, 0.08));
    color: var(--text-primary);
  }



  :global(.downloaded-icon) { color: var(--accent-primary); display: flex; align-items: center; margin-left: var(--spacing-xs); flex-shrink: 0; }
  :global(.truncate) { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  :global(.col-checkbox) { display: flex; align-items: center; justify-content: center; cursor: pointer; }
  :global(.col-drag.selectable) { display: flex; align-items: center; justify-content: center; }
  :global(.enter-select-checkbox) {
    opacity: 0;
    pointer-events: none;
    cursor: pointer;
    transition: opacity var(--transition-fast);
  }
  :global(.list-header:hover .enter-select-checkbox),
  :global(.enter-select-checkbox:focus-visible) {
    opacity: 1;
    pointer-events: auto;
  }
  :global(.custom-checkbox) { width: 20px; height: 20px; border: 2px solid var(--border-color); border-radius: var(--radius-sm); display: flex; align-items: center; justify-content: center; transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast); background-color: transparent; position: relative; }
  :global(.custom-checkbox:hover) { border-color: var(--accent-primary); background-color: rgba(var(--accent-primary-rgb, 29, 185, 84), 0.1); }
  :global(.custom-checkbox.checked) { background-color: var(--accent-primary); border-color: var(--accent-primary); }
  :global(.custom-checkbox.indeterminate) { background-color: var(--accent-primary); border-color: var(--accent-primary); }
  :global(.custom-checkbox svg) { color: var(--text-on-accent, #fff); }
  :global(.custom-checkbox .indeterminate-dash) { width: 10px; height: 2px; border-radius: 1px; background-color: var(--text-on-accent, #fff); }

  :global(.equalizer-bars) {
    display: flex;
    align-items: flex-end;
    justify-content: center;
    gap: 2px;
    height: 14px;
    width: 14px;
    margin: 0 auto;
  }
  :global(.eq-bar) {
    width: 2.5px;
    height: 100%;
    background-color: var(--accent-primary);
    border-radius: 1px;
    transform-origin: bottom;
    will-change: transform;
    animation: eq-bounce 1.1s ease-in-out infinite;
  }
  :global(.eq-bar:nth-child(1)) { animation-delay: 0s; }
  :global(.eq-bar:nth-child(2)) { animation-delay: 0.2s; }
  :global(.eq-bar:nth-child(3)) { animation-delay: 0.4s; }
  :global(.eq-bar:nth-child(4)) { animation-delay: 0.6s; }

  :global(html.layout-mobile) .list-toolbar { display: none; }
  :global(html.layout-mobile .list-header) { display: none; }
  :global(html.layout-mobile .quality-tag) { display: none; }
  :global(html.layout-mobile .cover-play-overlay) { display: none; }
  :global(html.layout-mobile .drag-handle) {
    opacity: 1;
    width: 44px;
    min-width: 44px;
    height: 44px;
    min-height: 44px;
  }
  :global(html.layout-mobile .col-checkbox) {
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
  }
  :global(html.layout-mobile .row-more-btn) {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
    border-radius: var(--radius-full);
    color: var(--text-subdued);
    flex-shrink: 0;
  }
  :global(html.layout-mobile .row-more-btn:active) {
    background-color: var(--surface-subtle, rgba(255, 255, 255, 0.08));
    color: var(--text-primary);
  }
  :global(html.layout-mobile .track-name-marquee) {
    min-width: 0;
    flex: 0 1 auto;
  }
  :global(html.layout-mobile .track-row) {
    display: block;
    position: relative;
    overflow: hidden;
    padding: 0;
    height: 60px;
    min-height: 60px;
  }
  :global(html.layout-mobile .track-row-inner) {
    display: grid;
    grid-template-columns: 48px 1fr auto 44px;
    gap: var(--spacing-sm);
    padding: var(--spacing-xs) var(--spacing-xs) var(--spacing-xs) var(--spacing-sm);
    align-items: center;
    width: 100%;
    height: 100%;
    box-sizing: border-box;
    position: relative;
    z-index: 1;
    border-radius: var(--radius-md);
    background-color: transparent;
    transition: transform 0.16s var(--ease-spring-snappy, cubic-bezier(0.34, 1.56, 0.64, 1)),
                background-color var(--transition-fast);
  }
  :global(html.layout-mobile .track-row:active .track-row-inner) {
    transform: scale(0.985);
  }
  :global(html.layout-mobile .track-row.swiping .track-row-inner),
  :global(html.layout-mobile .track-row.swipe-animating .track-row-inner) {
    background-color: var(--bg-base);
  }
  :global(html.layout-mobile .track-row.playing .track-row-inner) {
    background-color: var(--bg-surface);
  }
  :global(html.layout-mobile .track-row.selected .track-row-inner) {
    background-color: color-mix(in srgb, var(--accent-primary) 16%, transparent);
  }
  :global(html.layout-mobile .track-row.selected.playing .track-row-inner) {
    background-color: color-mix(in srgb, var(--accent-primary) 26%, transparent);
  }

  :global(html.layout-mobile) .list-body.mobile-album :global(.track-row-inner) { grid-template-columns: 32px 1fr auto 44px; padding-left: var(--spacing-sm); }
  :global(html.layout-mobile) .list-body.mobile-album :global(.col-num) { display: flex; align-items: center; justify-content: center; font-size: 0.9375rem; color: var(--text-subdued); }
  :global(html.layout-mobile) .list-body.mobile-album :global(.track-row.playing .col-num) { color: var(--accent-primary); }
  :global(html.layout-mobile) .list-body.mobile-album :global(.col-cover) { display: none; }
  :global(html.layout-mobile) .list-body.mobile-album :global(.col-album-cell) { display: none; }
  :global(html.layout-mobile) .list-body.mobile-album :global(.equalizer-bars) { display: flex; align-items: flex-end; justify-content: center; gap: 2px; height: 16px; width: 16px; }
  :global(html.layout-mobile) .list-body.mobile-album :global(.playing-icon) { display: none; }
  :global(html.layout-mobile .eq-bar) { width: 3px; height: 100%; background-color: var(--accent-primary); border-radius: 1px; transform-origin: bottom; will-change: transform; animation: eq-bounce 1.2s ease-in-out infinite; }
  :global(html.layout-mobile .eq-bar:nth-child(1)) { animation-delay: 0s; }
  :global(html.layout-mobile .eq-bar:nth-child(2)) { animation-delay: 0.2s; }
  :global(html.layout-mobile .eq-bar:nth-child(3)) { animation-delay: 0.4s; }
  :global(html.layout-mobile .eq-bar:nth-child(4)) { animation-delay: 0.6s; }
  @keyframes eq-bounce { 0%, 100% { transform: scaleY(0.2); } 50% { transform: scaleY(1); } }
  :global(html.layout-mobile) .list-body.mobile-album :global(.track-name) { font-size: 0.9375rem; font-weight: var(--font-weight-semibold); color: var(--text-primary); white-space: nowrap; flex-shrink: 0; }
  :global(html.layout-mobile) .list-body.mobile-album :global(.track-artist) { font-size: var(--font-size-xs); color: var(--text-subdued); }
  :global(html.layout-mobile) .list-body.mobile-album :global(.col-duration) { font-size: var(--font-size-xs); color: var(--text-subdued); }
  :global(html.layout-mobile) .list-body.mobile-album.with-drag :global(.track-row-inner) { grid-template-columns: 44px 32px 1fr auto 44px; }
  :global(html.layout-mobile) .list-body.mobile-album.multiselect :global(.track-row-inner) { grid-template-columns: 44px 32px 1fr auto 44px; }

  :global(html.layout-mobile) .list-body.mobile-playlist :global(.track-row-inner) { grid-template-columns: 48px 1fr auto 44px; padding-left: var(--spacing-sm); }
  :global(html.layout-mobile) .list-body.mobile-playlist :global(.col-num) { display: none; }
  :global(html.layout-mobile) .list-body.mobile-playlist :global(.col-album-cell) { display: none; }
  :global(html.layout-mobile) .list-body.mobile-playlist :global(.cover-wrapper), :global(html.layout-mobile) .list-body.mobile-playlist :global(.cover-image), :global(html.layout-mobile) .list-body.mobile-playlist :global(.cover-placeholder) { width: 48px; height: 48px; border-radius: var(--radius-sm); }
  :global(html.layout-mobile) .list-body.mobile-playlist :global(.col-cover) { justify-content: flex-start; align-items: center; }
  :global(html.layout-mobile) .list-body.mobile-playlist :global(.col-title) { padding-top: 0; justify-content: center; }
  :global(html.layout-mobile) .list-body.mobile-playlist :global(.track-name) { font-size: 0.9375rem; font-weight: var(--font-weight-semibold); color: var(--text-primary); white-space: nowrap; flex-shrink: 0; }
  :global(html.layout-mobile) .list-body.mobile-playlist :global(.track-artist) { font-size: var(--font-size-xs); color: var(--text-subdued); margin-top: 0; }
  :global(html.layout-mobile) .list-body.mobile-playlist :global(.col-duration) { font-size: var(--font-size-xs); color: var(--text-subdued); }
  :global(html.layout-mobile) .list-body.mobile-playlist.with-drag :global(.track-row-inner) { grid-template-columns: 44px 48px 1fr auto 44px; }
  :global(html.layout-mobile) .list-body.mobile-playlist.multiselect :global(.track-row-inner) { grid-template-columns: 44px 48px 1fr auto 44px; }

  :global(html.layout-mobile) .list-body.mobile-library :global(.track-row-inner) { grid-template-columns: 48px 1fr auto 44px; padding-left: var(--spacing-sm); }
  :global(html.layout-mobile) .list-body.mobile-library :global(.col-num) { display: none; }
  :global(html.layout-mobile) .list-body.mobile-library :global(.col-album-cell) { display: none; }
  :global(html.layout-mobile) .list-body.mobile-library :global(.cover-wrapper), :global(html.layout-mobile) .list-body.mobile-library :global(.cover-image), :global(html.layout-mobile) .list-body.mobile-library :global(.cover-placeholder) { width: 48px; height: 48px; border-radius: var(--radius-sm); }
  :global(html.layout-mobile) .list-body.mobile-library :global(.col-cover) { justify-content: flex-start; align-items: center; }
  :global(html.layout-mobile) .list-body.mobile-library :global(.col-title) { padding-top: 0; justify-content: center; }
  :global(html.layout-mobile) .list-body.mobile-library :global(.track-name) { font-size: 0.9375rem; font-weight: var(--font-weight-semibold); color: var(--text-primary); white-space: nowrap; flex-shrink: 0; }
  :global(html.layout-mobile) .list-body.mobile-library :global(.track-artist) { font-size: var(--font-size-xs); color: var(--text-subdued); margin-top: 2px; }
  :global(html.layout-mobile) .list-body.mobile-library :global(.col-duration) { font-size: var(--font-size-xs); color: var(--text-subdued); }
  :global(html.layout-mobile) .list-body.mobile-library.with-drag :global(.track-row-inner) { grid-template-columns: 44px 48px 1fr auto 44px; }
  :global(html.layout-mobile) .list-body.mobile-library.multiselect :global(.track-row-inner),
  :global(html.layout-mobile) .list-body.mobile-library.multiselect.no-album :global(.track-row-inner) { grid-template-columns: 44px 48px 1fr auto 44px; }

  :global(html.layout-mobile .track-row.playing .track-name) { color: var(--accent-primary); }
  :global(html.layout-mobile .track-row.playing .col-num) { color: var(--accent-primary); }
  :global(html.layout-mobile .mobile-subtitle-row) {
    display: flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    margin-top: 2px;
  }
  :global(html.layout-mobile .mobile-subtitle-row .track-artist) { margin-top: 0; }
  :global(html.layout-mobile .downloaded-icon) {
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background-color: var(--accent-primary);
    color: var(--text-on-accent, #000000);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    margin-left: 0;
    flex-shrink: 0;
  }
  :global(html.layout-mobile .downloaded-icon svg) { width: 9px; height: 9px; }
  :global(html.layout-mobile .local-file-icon) {
    color: var(--text-subdued);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    opacity: 0.85;
  }
  :global(html.layout-mobile .local-file-icon svg) { width: 11px; height: 11px; }

  :global(html.layout-mobile .track-row.swiping .track-row-inner) { will-change: transform; }
  :global(html.layout-mobile .swipe-bg) {
    position: absolute;
    inset: 0;
    border-radius: var(--radius-md);
    display: flex;
    align-items: center;
    padding-left: 16px;
    background-color: transparent;
    color: var(--accent-primary);
    opacity: 0;
    pointer-events: none;
    z-index: 0;
    transition: opacity 0.15s ease, background-color 0.15s ease;
  }
  :global(html.layout-mobile .swipe-bg .swipe-icon-check) { display: none; }
  :global(html.layout-mobile .track-row.swiping .swipe-bg) {
    opacity: 0.7;
    background-color: color-mix(in srgb, var(--accent-primary), transparent 88%);
  }
  :global(html.layout-mobile .track-row.swipe-queue-ready .swipe-bg) {
    opacity: 1;
    background-color: color-mix(in srgb, var(--accent-primary), transparent 78%);
  }
  :global(html.layout-mobile .track-row.swipe-queue-added .swipe-bg) {
    opacity: 1;
    background-color: color-mix(in srgb, var(--accent-primary), transparent 65%);
  }
  :global(html.layout-mobile .track-row.swipe-queue-added .swipe-bg .swipe-icon-plus) { display: none; }
  :global(html.layout-tv) .mobile-track-bar {
    padding-left: max(var(--spacing-md), var(--tv-overscan-x, 16px));
    padding-right: max(var(--spacing-md), var(--tv-overscan-x, 16px));
  }

  :global(html.layout-tv) .list-body {
    padding-left: var(--tv-overscan-x, 0px);
    padding-right: var(--tv-overscan-x, 0px);
  }

  :global(html.layout-tv .track-row:focus-visible),
  :global(html.layout-tv .track-row.focused) {
    outline: 2px solid var(--accent-primary);
    outline-offset: -2px;
  }

  :global(html.layout-mobile .row-more-btn:focus-visible) {
    outline: 2px solid var(--accent-primary);
    outline-offset: -2px;
    background-color: var(--surface-subtle, rgba(255, 255, 255, 0.08));
    color: var(--text-primary);
  }

  :global(html.layout-wide-mobile .quality-tag),
  :global(html.layout-tv .quality-tag) {
    display: inline-flex;
  }

  :global(html.layout-wide-mobile) .list-body.mobile-playlist:not(.no-album) :global(.col-album-cell),
  :global(html.layout-tv) .list-body.mobile-playlist:not(.no-album) :global(.col-album-cell),
  :global(html.layout-wide-mobile) .list-body.mobile-library:not(.no-album) :global(.col-album-cell),
  :global(html.layout-tv) .list-body.mobile-library:not(.no-album) :global(.col-album-cell) {
    display: block;
  }

  :global(html.layout-wide-mobile) .list-body.mobile-playlist:not(.no-album) :global(.track-row-inner),
  :global(html.layout-tv) .list-body.mobile-playlist:not(.no-album) :global(.track-row-inner),
  :global(html.layout-wide-mobile) .list-body.mobile-library:not(.no-album) :global(.track-row-inner),
  :global(html.layout-tv) .list-body.mobile-library:not(.no-album) :global(.track-row-inner) {
    grid-template-columns: 48px minmax(0, 1.4fr) minmax(0, 1fr) auto 44px;
  }

  :global(html.layout-wide-mobile) .list-body.mobile-playlist.with-drag:not(.no-album) :global(.track-row-inner),
  :global(html.layout-tv) .list-body.mobile-playlist.with-drag:not(.no-album) :global(.track-row-inner),
  :global(html.layout-wide-mobile) .list-body.mobile-library.with-drag:not(.no-album) :global(.track-row-inner),
  :global(html.layout-tv) .list-body.mobile-library.with-drag:not(.no-album) :global(.track-row-inner) {
    grid-template-columns: 44px 48px minmax(0, 1.4fr) minmax(0, 1fr) auto 44px;
  }

  .mobile-alpha-scrubber {
    position: absolute;
    right: 2px;
    top: 56px;
    bottom: 8px;
    width: 24px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: space-between;
    padding: 4px 0;
    z-index: 25;
    touch-action: none;
    user-select: none;
    -webkit-user-select: none;
  }

  .scrubber-letter {
    font-size: 9px;
    line-height: 1;
    font-weight: 600;
    color: var(--text-subdued);
    pointer-events: none;
    transition: color 0.12s ease, transform 0.12s ease;
  }

  .scrubber-letter.active {
    color: var(--accent-primary);
    transform: scale(1.35);
    font-weight: 700;
  }

  .mobile-scrubber-bubble {
    right: 34px;
    min-width: 40px;
    height: 40px;
    font-size: 20px;
    border-radius: var(--radius-md);
    pointer-events: none;
  }

  :global(html.layout-wide-mobile) .list-body.mobile-playlist.multiselect:not(.no-album) :global(.track-row-inner),
  :global(html.layout-tv) .list-body.mobile-playlist.multiselect:not(.no-album) :global(.track-row-inner),
  :global(html.layout-wide-mobile) .list-body.mobile-library.multiselect:not(.no-album) :global(.track-row-inner),
  :global(html.layout-tv) .list-body.mobile-library.multiselect:not(.no-album) :global(.track-row-inner) {
    grid-template-columns: 44px 48px minmax(0, 1.4fr) minmax(0, 1fr) auto 44px;
  }

  /* Save-action column overrides (placed last so they win over base mobile/wide/TV grids) */
  :global(html.layout-mobile) .list-body.mobile-album.has-save-action :global(.track-row-inner) {
    grid-template-columns: 32px 1fr auto auto;
  }
  :global(html.layout-mobile) .list-body.mobile-album.has-save-action.with-drag :global(.track-row-inner),
  :global(html.layout-mobile) .list-body.mobile-album.has-save-action.multiselect :global(.track-row-inner) {
    grid-template-columns: 44px 32px 1fr auto auto;
  }
  :global(html.layout-mobile) .list-body.mobile-playlist.has-save-action :global(.track-row-inner),
  :global(html.layout-mobile) .list-body.mobile-library.has-save-action :global(.track-row-inner) {
    grid-template-columns: 48px 1fr auto auto;
  }
  :global(html.layout-mobile) .list-body.mobile-playlist.has-save-action.with-drag :global(.track-row-inner),
  :global(html.layout-mobile) .list-body.mobile-playlist.has-save-action.multiselect :global(.track-row-inner),
  :global(html.layout-mobile) .list-body.mobile-library.has-save-action.with-drag :global(.track-row-inner),
  :global(html.layout-mobile) .list-body.mobile-library.has-save-action.multiselect :global(.track-row-inner),
  :global(html.layout-mobile) .list-body.mobile-library.has-save-action.multiselect.no-album :global(.track-row-inner) {
    grid-template-columns: 44px 48px 1fr auto auto;
  }
  :global(html.layout-wide-mobile) .list-body.mobile-playlist.has-save-action:not(.no-album) :global(.track-row-inner),
  :global(html.layout-tv) .list-body.mobile-playlist.has-save-action:not(.no-album) :global(.track-row-inner),
  :global(html.layout-wide-mobile) .list-body.mobile-library.has-save-action:not(.no-album) :global(.track-row-inner),
  :global(html.layout-tv) .list-body.mobile-library.has-save-action:not(.no-album) :global(.track-row-inner) {
    grid-template-columns: 48px minmax(0, 1.4fr) minmax(0, 1fr) auto auto;
  }
  :global(html.layout-wide-mobile) .list-body.mobile-playlist.has-save-action.with-drag:not(.no-album) :global(.track-row-inner),
  :global(html.layout-tv) .list-body.mobile-playlist.has-save-action.with-drag:not(.no-album) :global(.track-row-inner),
  :global(html.layout-wide-mobile) .list-body.mobile-library.has-save-action.with-drag:not(.no-album) :global(.track-row-inner),
  :global(html.layout-tv) .list-body.mobile-library.has-save-action.with-drag:not(.no-album) :global(.track-row-inner),
  :global(html.layout-wide-mobile) .list-body.mobile-playlist.has-save-action.multiselect:not(.no-album) :global(.track-row-inner),
  :global(html.layout-tv) .list-body.mobile-playlist.has-save-action.multiselect:not(.no-album) :global(.track-row-inner),
  :global(html.layout-wide-mobile) .list-body.mobile-library.has-save-action.multiselect:not(.no-album) :global(.track-row-inner),
  :global(html.layout-tv) .list-body.mobile-library.has-save-action.multiselect:not(.no-album) :global(.track-row-inner) {
    grid-template-columns: 44px 48px minmax(0, 1.4fr) minmax(0, 1fr) auto auto;
  }
  :global(html.layout-mobile .row-save-btn:focus-visible) {
    outline: 2px solid var(--accent-primary);
    outline-offset: -2px;
    background-color: var(--surface-subtle, rgba(255, 255, 255, 0.08));
    color: var(--text-primary);
  }

  :global(html.layout-mobile .track-row.swipe-queue-added .swipe-bg .swipe-icon-check) { display: inline-flex; }
</style>
