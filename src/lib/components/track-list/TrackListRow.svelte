<script lang="ts">
  import { _ } from "svelte-i18n";
  import { setTrackRating, type Track } from "$lib/api/tauri";
  import ArtistLinks from "$lib/components/ArtistLinks.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import MarqueeText from "$lib/components/MarqueeText.svelte";
  import StarRating from "$lib/components/StarRating.svelte";
  import { formatDuration } from "$lib/api/tauri";
  import { isMobile } from "$lib/stores/mobile";
  import { isTrackLoading, currentTrack } from "$lib/stores/player";
  import { patchTrackInStore } from "$lib/stores/library";
  import { appSettings } from "$lib/stores/settings";
  import { multiSelect } from "$lib/stores/multiselect";
  import { trackSelectionStore } from "$lib/stores/trackSelectionStore";
  import { goToArtistDetail, goToAlbumDetail } from "$lib/stores/view";
  import { likedTrackIds } from "$lib/stores/liked";
  import { openTrackAddToPlaylistMenu, toggleTrackLikeSafe } from "$lib/menus/contextMenus";
  import { parseTrackMetadata, formatAudioSpecPill } from "$lib/utils/metadata";

  export let track: Track;
  export let albumArt: string | null = null;
  export let unavailable = false;
  export let actualIndex: number;
  export let isSelected = false;
  export let isFocused = false;
  export let showAlbum = true;
  export let playlistId: number | null = null;
  export let multiSelectMode = false;
  export let playingTrackId: number | null = null;
  export let isPlaying = false;
  export let failedImages: Set<string>;
  export let showAdvancedMetadata = false;

  export let isDragging = false;
  export let isDragOver = false;
  export let dragShift = 0;

  export let onPointerDown: (e: PointerEvent, index: number) => void;
  export let onImageError: (art: string, track: Track) => void;
  export let onMoreClick: ((e: MouseEvent, track: Track, index: number) => void) | undefined = undefined;
  export let onSaveTrack: ((track: Track) => void) | undefined = undefined;
  export let isSaved = false;
  export let isSaving = false;
  export let formattedDate: string = '';

  /** row's own hover state, used to drive marquee start/stop for the
   *  artist chips in this row (see ArtistLinks marqueeTrigger=external */
  let rowHovered = false;
  let savingRowRating = false;

  $: isMobilePlaying = $isMobile && playingTrackId === track.id && isPlaying;
  $: isLiked = track.id > 0 && $likedTrackIds.has(track.id);
  $: parsedMeta = parseTrackMetadata(track);

  function handleQuickAddToPlaylist(e: MouseEvent) {
    e.stopPropagation();
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    openTrackAddToPlaylistMenu(track, rect.left, rect.bottom + 4, $_);
  }

  function handleQuickToggleLike(e: MouseEvent) {
    e.stopPropagation();
    void toggleTrackLikeSafe(track);
  }
  $: audioSpecPill = formatAudioSpecPill(parsedMeta.tech);

  async function handleRowRating(next: number | null) {
    if (savingRowRating) return;
    savingRowRating = true;
    try {
      const isLocal =
        (!track.source_type || track.source_type === "local") &&
        !track.path.startsWith("http://") &&
        !track.path.startsWith("https://");
      const updated = await setTrackRating(
        track.id,
        next,
        isLocal && $appSettings.writeMetadataToFile,
      );
      patchTrackInStore(updated);
      if ($currentTrack && $currentTrack.id === updated.id) {
        currentTrack.set({ ...$currentTrack, ...updated });
      }
    } catch (err) {
      console.error("[TrackListRow] Failed to update rating:", err);
    } finally {
      savingRowRating = false;
    }
  }

  function handleArtistSelect(name: string) {
    if (name) {
      goToArtistDetail(name);
    }
  }

  function handleAlbumClick(e: MouseEvent) {
    e.stopPropagation();
    if (track && track.album_id) {
      goToAlbumDetail(track.album_id);
    }
  }

  function handleDragStart(e: DragEvent) {
    // If dragging the reorder drag handle, let pointerdown handle it
    if ((e.target as HTMLElement)?.closest(".drag-handle")) {
      e.preventDefault();
      return;
    }
    if (!e.dataTransfer) return;
    let trackIds: number[];
    if (multiSelectMode && $multiSelect.selectedTrackIds.has(track.id)) {
      trackIds = Array.from($multiSelect.selectedTrackIds);
    } else if ($trackSelectionStore.selectedTrackIds.has(track.id)) {
      trackIds = Array.from($trackSelectionStore.selectedTrackIds);
    } else {
      trackIds = [track.id];
    }
    const payload = JSON.stringify({ trackIds });
    e.dataTransfer.setData("application/json", payload);
    e.dataTransfer.setData("text/plain", JSON.stringify(trackIds));
    e.dataTransfer.effectAllowed = "copy";
  }
</script>

<div
  class="track-row"
  class:playing={playingTrackId === track.id}
  class:unavailable
  class:dragging={isDragging}
  class:drag-over={isDragOver}
  class:selected={isSelected}
  class:focused={isFocused}
  class:has-details={showAdvancedMetadata && !$isMobile}
  data-track-id={track.id}
  data-track-index={actualIndex}
  role="button"
  aria-pressed={isSelected}
  tabindex={isFocused ? 0 : (actualIndex === 0 ? 0 : -1)}
  style={dragShift !== 0 ? `transform: translateY(${dragShift}px)` : undefined}
  draggable={!$isMobile}
  on:dragstart={handleDragStart}
  on:mouseenter={() => (rowHovered = true)}
  on:mouseleave={() => (rowHovered = false)}
>
  {#if $isMobile}
    <div class="swipe-bg" aria-hidden="true">
      <span class="swipe-icon swipe-icon-plus"><Icon name="plus" size={20} /></span>
      <span class="swipe-icon swipe-icon-check"><Icon name="check" size={20} /></span>
    </div>
  {/if}
  <div class="track-row-inner">
  {#if multiSelectMode}
    <div
      class="col-checkbox"
      on:click|stopPropagation={() => multiSelect.toggleTrack(track.id)}
      on:keydown|stopPropagation={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          multiSelect.toggleTrack(track.id);
        }
      }}
      role="checkbox"
      aria-checked={isSelected}
      tabindex="0"
    >
      <div class="custom-checkbox" class:checked={isSelected}>
        {#if isSelected}
          <Icon name="check" size={14} />
        {/if}
      </div>
    </div>
  {/if}
  {#if playlistId !== null && !multiSelectMode}
    <div
      class="drag-handle"
      on:pointerdown={(e) => onPointerDown(e, actualIndex)}
      on:click|stopPropagation
      on:keydown|stopPropagation
      on:dblclick|stopPropagation
      title={$_('player.dragToReorder')}
      aria-label={$_('player.dragToReorder')}
      role="button"
      tabindex="-1"
    >
      <Icon name="drag-handle" size={16} />
    </div>
  {/if}
  <span class="col-num">
    {#if playingTrackId === track.id && $isTrackLoading}
      <span class="row-loading-spinner" aria-hidden="true"></span>
    {:else if playingTrackId === track.id && isPlaying}
      <span class="equalizer-bars">
        <span class="eq-bar"></span>
        <span class="eq-bar"></span>
        <span class="eq-bar"></span>
        <span class="eq-bar"></span>
      </span>
    {:else}
      <span class="track-index">{actualIndex + 1}</span>
      <span class="hover-play" aria-hidden="true"><Icon name="play" size={14} fill="currentColor" /></span>
    {/if}
  </span>

  {#if $isMobile}
    <span class="col-cover">
      <div class="cover-wrapper">
        {#if albumArt && !failedImages.has(albumArt)}
          <img
            src={albumArt}
            alt="Album cover"
            class="cover-image"
            loading="lazy"
            decoding="async"
            on:error={() => onImageError(albumArt, track)}
          />
        {:else}
          <div class="cover-placeholder">
            <Icon name="music" size={16} />
          </div>
        {/if}
        <div class="cover-play-overlay">
          <Icon name="play" size={18} />
        </div>
      </div>
    </span>
    <div class="col-title">
      <div class="title-row">
        <MarqueeText
          trigger="external"
          active={isMobilePlaying}
          pauseOnHover="none"
          resetKey={track.id}
          containerClass="track-name-marquee"
        >
          <span class="track-name"
            >{track.title || $_('player.unknownTitle')}</span
          >
        </MarqueeText>

        {#if track.format}
          {@const formatUpper = track.format.toUpperCase()}
          {@const displayFormat =
            formatUpper.includes("HI_RES") ||
            formatUpper.includes("HIRES")
              ? "HI-RES"
              : formatUpper.includes("LOSSLESS")
                ? "LOSSLESS"
                : formatUpper.replace("MPEG", "MP3")}
          <span
            class="quality-tag"
            class:high-quality={formatUpper.includes("FLAC") ||
              formatUpper.includes("WAV") ||
              formatUpper.includes("HI_RES") ||
              formatUpper.includes("HIRES") ||
              (track.bitrate && track.bitrate >= 320)}
          >
            {displayFormat}
          </span>
        {/if}
      </div>
      <div class="mobile-subtitle-row">
        {#if !track.source_type || track.source_type === "local"}
          <span class="local-file-icon" title="Local">
            <Icon name={$isMobile ? "smartphone" : "hard-drive"} size={12} strokeWidth={2} />
          </span>
        {:else if track.local_src}
          <span class="downloaded-icon" title={$_('album.downloaded')}>
            <Icon name="downloaded" size={12} strokeWidth={2} />
          </span>
        {/if}
        <span class="track-artist truncate">
          {track.artist || $_('common.unknownArtist')}
        </span>
        {#if parsedMeta.rating}
          <span class="mobile-row-rating" aria-label={`${parsedMeta.rating}/5`}>
            <StarRating rating={parsedMeta.rating} readonly compact size={10} />
          </span>
        {/if}
      </div>
    </div>
  {:else}
    <div class="col-artist">
      <span class="artist-thumb">
        {#if albumArt && !failedImages.has(albumArt)}
          <img
            src={albumArt}
            alt="Album cover"
            class="cover-image-small"
            loading="lazy"
            decoding="async"
            on:error={() => onImageError(albumArt, track)}
          />
        {:else}
          <span class="cover-placeholder-small">
            <Icon name="music" size={12} />
          </span>
        {/if}
      </span>
      <div class="artist-meta">
        <div class="desktop-title-line">
          <span class="track-name truncate"
            >{track.title || $_('player.unknownTitle')}</span
          >
          {#if !showAdvancedMetadata && parsedMeta.rating}
            <span class="row-rating-pill" title={`${parsedMeta.rating} / 5`}>
              <StarRating rating={parsedMeta.rating} readonly compact size={11} />
            </span>
          {/if}
        </div>
        <ArtistLinks
          artist={track.artist || $_('common.unknownArtist')}
          artists={track.artists}
          chipClass="track-artist truncate"
          marquee
          marqueeTrigger="external"
          marqueeActive={rowHovered}
          resetKey={track.id}
          on:select={(e) => handleArtistSelect(e.detail)}
        />
        {#if showAdvancedMetadata}
          <div class="media-metadata">
            <span class="meta-chip">{track.format ? track.format.toUpperCase() : (track.source_type && track.source_type !== "local" ? $_('trackList.streamFormat', { default: 'STREAM' }) : $_('trackList.unknownFormat'))}</span>
            {#if audioSpecPill}
              <span class="meta-chip">{audioSpecPill}</span>
            {/if}
            {#if track.bitrate}
              <span class="meta-chip">{track.bitrate} kbps</span>
            {/if}
            {#if parsedMeta.genre}
              <span class="meta-chip">{parsedMeta.genre}</span>
            {/if}
            {#if parsedMeta.year}
              <span class="meta-chip">{parsedMeta.year}</span>
            {/if}
            {#if track.source_type && track.source_type !== "local"}
              <span class="meta-chip">{track.source_type}</span>
            {/if}
            <span class="meta-rating-inline" on:click|stopPropagation on:dblclick|stopPropagation role="presentation">
              <StarRating
                rating={parsedMeta.rating}
                compact
                size={12}
                disabled={savingRowRating}
                onChange={handleRowRating}
              />
            </span>
          </div>
        {/if}
      </div>
      {#if !multiSelectMode}
        <div
          class="desktop-title-actions"
          class:visible={rowHovered}
          on:click|stopPropagation
          on:dblclick|stopPropagation
          role="presentation"
        >
          <button
            type="button"
            class="title-hover-action-btn"
            title={$_("contextMenu.addToPlaylist")}
            aria-label={$_("contextMenu.addToPlaylist")}
            on:click={handleQuickAddToPlaylist}
          >
            <Icon name="list-music" size={15} />
          </button>
          <button
            type="button"
            class="title-hover-action-btn"
            class:liked={isLiked}
            title={isLiked ? $_("liked.unlike") : $_("liked.like")}
            aria-label={isLiked ? $_("liked.unlike") : $_("liked.like")}
            on:click={handleQuickToggleLike}
          >
            <Icon name={isLiked ? "heart-filled" : "heart"} size={15} />
          </button>
        </div>
      {/if}
    </div>
  {/if}
  {#if showAlbum}
    <button
      class="col-album-cell truncate"
      on:click={handleAlbumClick}
      disabled={!track.album_id}>{track.album || "-"}</button
    >
  {/if}
  <span class="col-duration">{formatDuration(track.duration)}</span>
  {#if !$isMobile}
    <span class="col-date-added">
      {#if onSaveTrack}
        <button
          type="button"
          class="row-save-btn"
          class:saved={isSaved}
          disabled={isSaved || isSaving}
          title={isSaved ? $_('discover.inLibrary', { default: 'In Library' }) : $_('contextMenu.saveToLibrary', { default: 'Save to Library' })}
          aria-label={isSaved ? $_('discover.inLibrary', { default: 'In Library' }) : $_('contextMenu.saveToLibrary', { default: 'Save to Library' })}
          on:click|stopPropagation={() => onSaveTrack?.(track)}
          on:dblclick|stopPropagation
        >
          {#if isSaving}
            <span class="row-save-spinner" aria-hidden="true"></span>
          {:else if isSaved}
            <Icon name="check" size={16} />
          {:else}
            <Icon name="plus" size={16} />
          {/if}
        </button>
      {:else}
        {formattedDate}
      {/if}
    </span>
  {:else if onSaveTrack}
    <div class="mobile-row-actions">
      <button
        type="button"
        class="row-save-btn"
        class:saved={isSaved}
        disabled={isSaved || isSaving}
        title={isSaved ? $_('discover.inLibrary', { default: 'In Library' }) : $_('contextMenu.saveToLibrary', { default: 'Save to Library' })}
        aria-label={isSaved ? $_('discover.inLibrary', { default: 'In Library' }) : $_('contextMenu.saveToLibrary', { default: 'Save to Library' })}
        on:click|stopPropagation={() => onSaveTrack?.(track)}
        on:dblclick|stopPropagation
      >
        {#if isSaving}
          <span class="row-save-spinner" aria-hidden="true"></span>
        {:else if isSaved}
          <Icon name="check" size={18} />
        {:else}
          <Icon name="plus" size={18} />
        {/if}
      </button>
      <button
        type="button"
        class="row-more-btn"
        aria-label={$_('playlist.moreOptions')}
        on:click|stopPropagation={(e) => onMoreClick?.(e, track, actualIndex)}
      >
        <Icon name="more-vertical" size={20} />
      </button>
    </div>
  {:else}
    <button
      type="button"
      class="row-more-btn"
      aria-label={$_('playlist.moreOptions')}
      on:click|stopPropagation={(e) => onMoreClick?.(e, track, actualIndex)}
    >
      <Icon name="more-vertical" size={20} />
    </button>
  {/if}
  </div>
</div>

<style>
  .row-loading-spinner {
    width: 14px;
    height: 14px;
    border: 2px solid var(--accent-primary);
    border-top-color: transparent;
    border-radius: 50%;
    display: inline-block;
    animation: row-spin 0.7s linear infinite;
  }

  @keyframes row-spin {
    to {
      transform: rotate(360deg);
    }
  }

  .desktop-title-line {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .row-rating-pill,
  .mobile-row-rating {
    display: inline-flex;
    align-items: center;
    flex-shrink: 0;
    opacity: 0.9;
  }

  .desktop-title-actions {
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
    padding-left: 8px;
    opacity: 0;
    pointer-events: none;
    transition: opacity var(--transition-fast);
  }

  .desktop-title-actions.visible,
  .track-row:hover .desktop-title-actions,
  .track-row:focus-within .desktop-title-actions {
    opacity: 1;
    pointer-events: auto;
  }

  .title-hover-action-btn {
    width: 28px;
    height: 28px;
    border-radius: var(--radius-full);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: var(--text-secondary);
    background: transparent;
    border: none;
    cursor: pointer;
    transition: color var(--transition-fast), background-color var(--transition-fast), transform var(--transition-fast);
  }

  .title-hover-action-btn:hover {
    color: var(--text-primary);
    background-color: var(--bg-highlight);
    transform: scale(1.06);
  }

  .title-hover-action-btn.liked {
    color: var(--accent-primary);
  }

  .meta-rating-inline {
    display: inline-flex;
    align-items: center;
    margin-left: 2px;
  }
</style>
