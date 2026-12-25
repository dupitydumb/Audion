<script lang="ts">
  import { _ } from "svelte-i18n";
  import type { Artist } from "$lib/api/tauri";
  import { goToArtistDetail, goToSettings, activeHeroKey } from "$lib/stores/view";
  import { isMobile } from "$lib/stores/mobile";
  import Icon from "$lib/components/Icon.svelte";
  import {
    currentArtistName,
    isPlaying,
    playTracks,
    togglePlay,
  } from "$lib/stores/player";
  import { getTracksByArtist } from "$lib/api/tauri";
  import { contextMenu } from "$lib/stores/ui";
  import VirtualizedGrid from "./Virtualizedgrid.svelte";
  import MediaCard from "./MediaCard.svelte";
  import { onDestroy } from "svelte";
  import { saveScroll, getScroll } from "$lib/stores/scrollMemory";
  import { pinnedItems, isPinned } from "$lib/stores/pinned";
  import {
    getArtistGridSort,
    setArtistGridSort,
    type ArtistSortMode,
  } from "$lib/stores/gridSort";
  import { sortArtists } from "$lib/utils/sort";
  import { buildArtistContextMenu } from "$lib/menus/contextMenus";
  import {
    artistPictureCache,
    getCachedArtistPicture,
    resolveArtistPicture,
    resolveArtistPictureFallback,
  } from "$lib/plugins/artist-picture";
  import { coverFallbackUrls, requestCoverFallback } from "$lib/plugins/cover-fallback";
  import { failedImageUrls, markImageFailed } from "$lib/utils/imageRetry";

  let currentScrollTop = getScroll("artists");

  export let artists: Artist[] = [];
  export let externalScroll: boolean = false;
  export let disablePinSorting: boolean = false;
  export let sortKey: string = "library";
  export let persistSort: boolean = true;
  export let hideLocalOnlySorts: boolean = false;
  export let getPictureUrl: ((artist: Artist) => string | null) | undefined = undefined;
  export let getSecondaryText: ((artist: Artist) => string) | undefined = undefined;
  export let onArtistClick: ((artist: Artist, e: MouseEvent) => void) | undefined = undefined;
  export let onArtistPlay: ((artist: Artist) => void) | undefined = undefined;
  export let onArtistContextMenu: ((artist: Artist, e: MouseEvent) => void) | undefined = undefined;

  // Playback state
  $: playingArtistName = $currentArtistName;
  $: playing = $isPlaying;
  $: pausedArtistName = !playing ? playingArtistName : null;

  // Sort state (scoped per view, optionally persisted)
  let lastSortKey = sortKey;
  let artistSortMode: ArtistSortMode = persistSort ? getArtistGridSort(sortKey) : "default";
  if (hideLocalOnlySorts && (artistSortMode === "tracks-desc" || artistSortMode === "recent-modified")) {
    artistSortMode = "default";
  }

  $: if (sortKey !== lastSortKey) {
    lastSortKey = sortKey;
    const next = persistSort ? getArtistGridSort(sortKey) : "default";
    artistSortMode =
      hideLocalOnlySorts && (next === "tracks-desc" || next === "recent-modified")
        ? "default"
        : next;
  }

  function updateArtistSortMode(mode: ArtistSortMode) {
    artistSortMode = mode;
    if (persistSort) setArtistGridSort(mode, sortKey);
  }

  function artistSortLabel(mode: ArtistSortMode): string {
    switch (mode) {
      case "name-asc": return $_("trackList.sortTitleAZ", { default: "Name (A-Z)" });
      case "name-desc": return $_("trackList.sortTitleZA", { default: "Name (Z-A)" });
      case "tracks-desc": return $_("artist.mostSongs", { default: "Most Songs" });
      case "recent-modified": return $_("sort.recentlyModified", { default: "Recently Modified" });
      default: return $_("trackList.sort", { default: "Sort" });
    }
  }

  function openArtistSortMenu(e: MouseEvent) {
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    contextMenu.set({
      visible: true,
      x: Math.max(8, rect.right - 170),
      y: rect.bottom + 6,
      items: [
        { label: $_("trackList.defaultOrder", { default: "Default" }), icon: artistSortMode === "default" ? "check" : "list-music", action: () => updateArtistSortMode("default") },
        { label: $_("trackList.sortTitleAZ", { default: "Name (A-Z)" }), icon: artistSortMode === "name-asc" ? "check" : "arrow-up", action: () => updateArtistSortMode("name-asc") },
        { label: $_("trackList.sortTitleZA", { default: "Name (Z-A)" }), icon: artistSortMode === "name-desc" ? "check" : "arrow-down", action: () => updateArtistSortMode("name-desc") },
        ...(!hideLocalOnlySorts
          ? [
              { label: $_("artist.mostSongs", { default: "Most Songs" }), icon: artistSortMode === "tracks-desc" ? "check" : "music", action: () => updateArtistSortMode("tracks-desc") },
              { label: $_("sort.recentlyModified", { default: "Recently Modified" }), icon: artistSortMode === "recent-modified" ? "check" : "clock", action: () => updateArtistSortMode("recent-modified") },
            ]
          : []),
      ],
    });
  }

  // Sorting/Pinning logic
  $: sortedArtists = (() => {
    const list = sortArtists(artists, artistSortMode);
    if (disablePinSorting) return list;
    return list.sort((a, b) => {
      const aPinned = isPinned("artist", a.name, $pinnedItems);
      const bPinned = isPinned("artist", b.name, $pinnedItems);
      if (aPinned && !bPinned) return -1;
      if (!aPinned && bPinned) return 1;
      return 0;
    });
  })();

  // Picture resolution backed by the shared reactive cache
  let requestedArtists = new Set<string>();
  const CONCURRENCY = 5;

  let currentRunId = 0;

  async function resolveArtistPictures(artistList: Artist[]) {
    const runId = ++currentRunId;
    const unresolved = artistList.filter(
      (a) => !requestedArtists.has(a.name) && !getCachedArtistPicture(a.name),
    );
    if (unresolved.length === 0) return;

    for (const a of unresolved) requestedArtists.add(a.name);

    try {
      for (let i = 0; i < unresolved.length; i += CONCURRENCY) {
        if (runId !== currentRunId) return;
        const chunk = unresolved.slice(i, i + CONCURRENCY);
        await Promise.all(chunk.map((artist) => resolveArtistPicture(artist.name)));
      }
    } catch (err) {
      console.error("Failed to resolve artist pictures:", err);
    }
  }

  $: if (!getPictureUrl) resolveArtistPictures(artists);

  function handleImageError(artistName: string, failedUrl: string) {
    markImageFailed(failedUrl);
    if (getPictureUrl) {
      void requestCoverFallback(failedUrl, { type: "artist", artist: artistName });
    } else {
      void resolveArtistPictureFallback(artistName, failedUrl);
    }
  }

  // Playback
  async function playArtist(artist: Artist) {
    if (onArtistPlay) {
      onArtistPlay(artist);
      return;
    }
    if (pausedArtistName === artist.name) {
      togglePlay();
      return;
    }
    if (playingArtistName === artist.name && playing) return;
    try {
      const tracks = await getTracksByArtist(artist.name);
      if (tracks.length > 0) {
        playTracks(tracks, 0, {
          type: "artist",
          artistName: artist.name,
          displayName: artist.name,
        });
      }
    } catch (err) {
      console.error("Failed to load tracks for artist:", err);
    }
  }

  // Click
  function handleArtistClick(artist: Artist, e: MouseEvent) {
    // The play button inside MediaCard
    if ((e.target as HTMLElement).closest("[data-mediacard-play]")) return;
    if (onArtistClick) {
      onArtistClick(artist, e);
      return;
    }
    goToArtistDetail(artist.name);
  }

  function handleArtistContextMenu(artist: Artist, e: MouseEvent) {
    if (onArtistContextMenu) {
      onArtistContextMenu(artist, e);
      return;
    }
    contextMenu.set({
      visible: true,
      x: e.clientX,
      y: e.clientY,
      items: buildArtistContextMenu({
        artist,
        showPlay: true,
        onPlay: playArtist,
        t: $_,
      }),
    });
  }

  function getArtistInitial(name: string): string {
    return name.charAt(0).toUpperCase();
  }

  $: emptyState = {
    icon: "users",
    title: $_("artist.noArtistsFound"),
    description: $_("artist.emptyHint"),
    actionLabel: $_("settings.addFolder", { default: "Add Music Folder" }),
    onAction: () => goToSettings(),
  };

  onDestroy(() => {
    saveScroll("artists", currentScrollTop);
    currentRunId++;
    requestedArtists.clear();
  });
</script>

{#if !externalScroll && artists.length > 0}
  <div class="mobile-grid-toolbar">
    <span class="mobile-grid-count">{artists.length} {$_("sidebar.artists")}</span>
    <button
      type="button"
      class="mobile-grid-sort-btn"
      class:active={artistSortMode !== "default"}
      on:click|stopPropagation={openArtistSortMenu}
    >
      <Icon name="arrow-up-down" size={16} />
      <span>{artistSortLabel(artistSortMode)}</span>
    </button>
  </div>
{/if}

<VirtualizedGrid
  items={sortedArtists}
  {externalScroll}
  bind:currentScrollTop
  initialScrollTop={currentScrollTop}
  getItemKey={(artist: Artist) => artist.name}
  onItemClick={handleArtistClick}
  onItemContextMenu={handleArtistContextMenu}
  emptyStateConfig={emptyState}
  cardWidthDesktop={200}
  cardHeightDesktop={240}
  let:item={artist}
>
  {@const rawPictureUrl = getPictureUrl ? getPictureUrl(artist) : getCachedArtistPicture(artist.name, $artistPictureCache)}
  {@const pictureUrl = rawPictureUrl ? ($coverFallbackUrls[rawPictureUrl] || rawPictureUrl) : null}
  {@const isNowPlaying = playingArtistName === artist.name && playing}
  {@const isPaused = pausedArtistName === artist.name}

  <MediaCard
    {isNowPlaying}
    {isPaused}
    isPinned={!disablePinSorting && isPinned("artist", artist.name, $pinnedItems)}
    coverTransitionName={$activeHeroKey === `artist:${artist.name}` ? "active-hero-art" : ""}
    playTooltip={$_("common.playArtist")}
    resumeTooltip={$_("common.resumeArtist")}
    pauseTooltip={$_("common.pause")}
    ariaLabel={artist.name}
    primaryText={artist.name}
    secondaryText={getSecondaryText ? getSecondaryText(artist) : `${$_('artist.albums', { values: { count: artist.album_count } })} • ${$_('artist.songs', { values: { count: artist.track_count } })}`}
    variant="round"
    coverBackground="linear-gradient(135deg, var(--accent-primary) 0%, var(--bg-surface) 100%)"
    on:play={() => playArtist(artist)}
    on:pause={togglePlay}
  >
    <svelte:fragment slot="cover">
      {#if pictureUrl && !$failedImageUrls.has(pictureUrl)}
        <img
          src={pictureUrl}
          alt={artist.name}
          loading="lazy"
          decoding="async"
          on:error={() => handleImageError(artist.name, pictureUrl)}
        />
      {:else}
        <span class="artist-initial" aria-hidden="true">
          {getArtistInitial(artist.name)}
        </span>
      {/if}
    </svelte:fragment>
  </MediaCard>
</VirtualizedGrid>

<style>
  .artist-initial {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 3rem;
    font-weight: var(--font-weight-bold);
    color: var(--text-primary);
  }

  :global(html.layout-mobile) .artist-initial {
    font-size: 2rem;
  }

  .mobile-grid-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--spacing-sm) var(--spacing-md);
    margin-bottom: var(--spacing-xs);
    border-bottom: 1px solid var(--border-subtle, rgba(255, 255, 255, 0.06));
    min-height: 44px;
    flex-shrink: 0;
  }

  .mobile-grid-count {
    font-size: var(--font-size-xs);
    color: var(--text-secondary);
    font-weight: var(--font-weight-medium);
  }

  .mobile-grid-sort-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 32px;
    padding: 0 12px;
    border-radius: var(--radius-md);
    background: var(--bg-surface);
    color: var(--text-primary);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-semibold);
    border: 1px solid transparent;
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .mobile-grid-sort-btn:hover {
    background: var(--bg-highlight);
    border-color: rgba(255, 255, 255, 0.08);
  }

  :global(html.layout-mobile) .mobile-grid-sort-btn {
    min-height: 44px;
    border-radius: var(--radius-full);
  }

  .mobile-grid-sort-btn.active {
    color: var(--accent-primary);
    background: var(--accent-subtle);
  }
</style>
