<script lang="ts">
  import { _ } from "svelte-i18n";
  import type { Artist } from "$lib/api/tauri";
  import { goToArtistDetail, activeHeroKey } from "$lib/stores/view";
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
  import { buildArtistContextMenu } from "$lib/menus/contextMenus";
  import { resolveArtistPicture } from "$lib/plugins/artist-picture";

  let currentScrollTop = getScroll("artists");

  export let artists: Artist[] = [];
  export let externalScroll: boolean = false;
  export let disablePinSorting: boolean = false;
  export let getPictureUrl: ((artist: Artist) => string | null) | undefined = undefined;
  export let getSecondaryText: ((artist: Artist) => string) | undefined = undefined;
  export let onArtistClick: ((artist: Artist, e: MouseEvent) => void) | undefined = undefined;
  export let onArtistPlay: ((artist: Artist) => void) | undefined = undefined;
  export let onArtistContextMenu: ((artist: Artist, e: MouseEvent) => void) | undefined = undefined;

  // Playback state
  $: playingArtistName = $currentArtistName;
  $: playing = $isPlaying;
  $: pausedArtistName = !playing ? playingArtistName : null;

  // Sorting/Pinning logic
  $: sortedArtists = disablePinSorting
    ? artists
    : [...artists].sort((a, b) => {
        const aPinned = isPinned("artist", a.name, $pinnedItems);
        const bPinned = isPinned("artist", b.name, $pinnedItems);
        if (aPinned && !bPinned) return -1;
        if (!aPinned && bPinned) return 1;
        return 0; // Maintain original order if both same
      });

  // Picture
  let resolvedPictures = new Map<string, string | null>();
  let failedImages = new Set<string>();
  const MAX_FAILED_IMAGES = 200;
  const CONCURRENCY = 5;

  let currentRunId = 0;

  async function resolveArtistPictures(artistList: Artist[]) {
    const runId = ++currentRunId;
    const unresolved = artistList.filter((a) => !resolvedPictures.has(a.name));
    if (unresolved.length === 0) return;

    try {
      for (let i = 0; i < unresolved.length; i += CONCURRENCY) {
        if (runId !== currentRunId) return;
        const chunk = unresolved.slice(i, i + CONCURRENCY);
        await Promise.all(
          chunk.map(async (artist) => {
            const url = await fetchArtistPicture(artist.name);
            if (runId !== currentRunId) return;
            resolvedPictures.set(artist.name, url);
          }),
        );
        resolvedPictures = resolvedPictures;
      }
    } catch (err) {
      console.error("Failed to resolve artist pictures:", err);
    }
  }

  async function fetchArtistPicture(
    artistName: string,
  ): Promise<string | null> {
    return resolveArtistPicture(artistName);
  }

  $: if (!getPictureUrl) resolveArtistPictures(artists);

  function handleImageError(e: Event) {
    const img = e.target as HTMLImageElement;
    if (failedImages.size >= MAX_FAILED_IMAGES) {
      const toKeep = Array.from(failedImages).slice(-MAX_FAILED_IMAGES / 2);
      failedImages.clear();
      toKeep.forEach((s) => failedImages.add(s));
    }
    failedImages.add(img.src);
    failedImages = failedImages;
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
  };

  onDestroy(() => {
    saveScroll("artists", currentScrollTop);
    currentRunId++;
    resolvedPictures.clear();
    failedImages.clear();
  });
</script>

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
  {@const pictureUrl = getPictureUrl ? getPictureUrl(artist) : (resolvedPictures.get(artist.name) ?? null)}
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
    coverBackground="linear-gradient(135deg, var(--accent-primary) 0%, #1a1a1a 100%)"
    on:play={() => playArtist(artist)}
    on:pause={togglePlay}
  >
    <svelte:fragment slot="cover">
      {#if pictureUrl && !failedImages.has(pictureUrl)}
        <img
          src={pictureUrl}
          alt={artist.name}
          loading="lazy"
          decoding="async"
          on:error={handleImageError}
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
</style>
