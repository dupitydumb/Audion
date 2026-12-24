<script lang="ts">
  import { _ } from "svelte-i18n";
  import { createEventDispatcher, onDestroy } from "svelte";
  import { fly, slide } from "svelte/transition";
  import {
    modalBackdropTransition,
    sheetInTransition,
    sheetOutTransition,
    isReducedMotion,
  } from "$lib/motion";
  import { sheetDragDismiss } from "$lib/actions/sheetDrag";
  import { get } from "svelte/store";
  import { currentTrack, addToQueue } from "$lib/stores/player";
  import { toggleFullScreen, isStatsForNerdsOpen, openShareSongModal } from "$lib/stores/ui";
  import { lyricsData } from "$lib/stores/lyrics";
  import { likedTrackIds, toggleLike } from "$lib/stores/liked";
  import { playlists, albums, adjustPlaylistTrackCount } from "$lib/stores/library";
  import { addToast } from "$lib/stores/toast";
  import { wsStore } from "$lib/stores/websocket";
  import { goToArtistDetail, goToAlbumDetail } from "$lib/stores/view";
  import { registerBackHandler } from "$lib/stores/mobile";
  import { hapticSelection } from "$lib/utils/haptics";
  import { formatArtists } from "$lib/utils/artists";
  import Icon from "$lib/components/Icon.svelte";
  import AudioQualityBadge from "$lib/components/AudioQualityBadge.svelte";
  import {
    sleepTimerActive,
    sleepTimerLastDurationMinutes,
    sleepTimerRemainingMs,
    sleepTimerMode,
    sleepTimerFadeEnabled,
    SLEEP_TIMER_PRESETS,
    startSleepTimer,
    startSleepTimerEndOfTrack,
    stopSleepTimer,
    toggleSleepTimerFade,
  } from "$lib/stores/sleepTimer";
  import { addTrackToPlaylist } from "$lib/api/tauri";
  import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";

  export let showMobileMenu = false;
  export let showConnectPanel = false;
  export let albumArt: string | null = null;

  const dispatch = createEventDispatcher<{ trackInfo: void; equalizer: void; lyricCard: void; customizeLayout: void }>();

  type SheetSection = 'playlist' | 'share' | 'artist' | 'timer';
  let openSection: SheetSection | null = null;

  function toggleSection(section: SheetSection) {
    openSection = openSection === section ? null : section;
  }

  $: connectedDevices = $wsStore.devices.length;
  $: isCurrentLiked = $currentTrack ? $likedTrackIds.has($currentTrack.id) : false;
  $: artistNames =
    $currentTrack?.artists && $currentTrack.artists.length > 0
      ? $currentTrack.artists
      : $currentTrack?.artist
        ? [$currentTrack.artist]
        : [];
  $: hasLyrics = Boolean($lyricsData?.lines?.length);

  let unregisterBack: (() => void) | null = null;
  $: if (showMobileMenu && !unregisterBack) {
    unregisterBack = registerBackHandler(() => {
      if (openSection !== null) {
        openSection = null;
        return true;
      }
      showMobileMenu = false;
      return true;
    });
  } else if (!showMobileMenu && unregisterBack) {
    unregisterBack();
    unregisterBack = null;
  }

  onDestroy(() => {
    if (unregisterBack) {
      unregisterBack();
      unregisterBack = null;
    }
  });

  function resolveAlbumId(track = $currentTrack): number | null {
    if (!track) return null;
    if (track.album_id != null) return track.album_id;
    if (!track.album) return null;

    const albumName = track.album.trim().toLowerCase();
    const trackArtist = track.artist?.trim().toLowerCase();
    const allAlbums = get(albums);
    const matched =
      allAlbums.find(
        (a) =>
          a.name.trim().toLowerCase() === albumName &&
          trackArtist &&
          a.artist?.trim().toLowerCase() === trackArtist,
      ) || allAlbums.find((a) => a.name.trim().toLowerCase() === albumName);
    return matched?.id ?? null;
  }

  $: targetAlbumId = resolveAlbumId($currentTrack);

  async function handleAddToPlaylist(playlistId: number, playlistName: string) {
    const track = $currentTrack;
    if (!track) return;
    try {
      await addTrackToPlaylist(playlistId, track.id);
      adjustPlaylistTrackCount(playlistId, 1);
      addToast($_('player.addedToPlaylist', { values: { name: playlistName } }), "success");
      showMobileMenu = false;
    } catch (error) {
      console.error("Failed to add track to playlist:", error);
      addToast($_('player.addToPlaylistFailed'), "error");
    }
  }
</script>

<!-- svelte-ignore a11y-click-events-have-key-events -->
<div
  class="mobile-menu-backdrop"
  on:click={() => (showMobileMenu = false)}
  transition:modalBackdropTransition
  role="presentation"
>
  <!-- svelte-ignore a11y-click-events-have-key-events -->
  <div
    class="mobile-menu-sheet"
    use:sheetDragDismiss={{ enabled: showMobileMenu, onClose: () => (showMobileMenu = false) }}
    on:click|stopPropagation
    in:sheetInTransition
    out:sheetOutTransition
    role="dialog"
    aria-modal="true"
    tabindex="-1"
  >
    <div class="sheet-handle-zone">
      <div class="sheet-handle" aria-hidden="true"></div>
    </div>

    {#if $currentTrack}
      <div class="sheet-track-info">
        {#key $currentTrack.id}
          {#if albumArt && !$failedImageUrls.has(albumArt)}
            <img
              class="sheet-art"
              in:fly={{ x: 20, duration: isReducedMotion() ? 0 : 250 }}
              src={albumArt}
              alt="Cover"
              on:load={() => clearImageFailed(albumArt)}
              on:error={() => markImageFailed(albumArt)}
            />
          {:else}
            <div class="sheet-art sheet-art-placeholder" in:fly={{ x: 20, duration: isReducedMotion() ? 0 : 250 }}>
              <Icon name="music" size={20} />
            </div>
          {/if}
        {/key}
        <div class="sheet-track-details">
          <div class="sheet-track-title-row">
            <span class="sheet-track-title">{$currentTrack.title || $_('player.unknownTitle')}</span>
            <AudioQualityBadge variant="compact" />
          </div>
          <span class="sheet-track-artist">{formatArtists($currentTrack.artists) || $currentTrack.artist || $_('common.unknownArtist')}</span>
        </div>
      </div>
    {/if}

    <div class="sheet-divider"></div>

    <!-- Inline Like / Unlike -->
    {#if $currentTrack}
      <button
        type="button"
        class="sheet-item"
        class:liked={isCurrentLiked}
        on:click={() => {
          if ($currentTrack) {
            hapticSelection();
            toggleLike($currentTrack.id);
          }
        }}
      >
        <Icon name={isCurrentLiked ? "heart-filled" : "heart"} size={22} />
        <span>{isCurrentLiked ? $_('contextMenu.unlike') : $_('contextMenu.like')}</span>
      </button>
    {/if}

    <!-- Inline Add to Queue -->
    {#if $currentTrack}
      <button
        type="button"
        class="sheet-item"
        on:click={() => {
          if ($currentTrack) {
            addToQueue([$currentTrack]);
            addToast($_('player.addedToQueue'), "success");
            showMobileMenu = false;
          }
        }}
      >
        <Icon name="queue" size={22} />
        <span>{$_('contextMenu.addToQueue')}</span>
      </button>
    {/if}

    <!-- Inline Add to Playlist -->
    <button
      type="button"
      class="sheet-item"
      aria-expanded={openSection === 'playlist'}
      on:click={() => toggleSection('playlist')}
    >
      <Icon name="list-music" size={22} />
      <span>{$_('contextMenu.addToPlaylist')}</span>
      <span class="sheet-chevron" class:expanded={openSection === 'playlist'}>
        <Icon name="chevron-right" size={18} />
      </span>
    </button>

    {#if openSection === 'playlist'}
      <div class="sheet-accordion-list" transition:slide={{ duration: isReducedMotion() ? 0 : 180 }}>
        {#if $playlists.length === 0}
          <div class="sheet-accordion-empty">{$_('contextMenu.noPlaylists')}</div>
        {:else}
          {#each $playlists as playlist (playlist.id)}
            <button
              type="button"
              class="sheet-accordion-item"
              on:click={() => handleAddToPlaylist(playlist.id, playlist.name)}
            >
              <Icon name="plus" size={16} />
              <span>{playlist.name}</span>
            </button>
          {/each}
        {/if}
      </div>
    {/if}

    <div class="sheet-divider"></div>

    <!-- Share (dropdown when both Song Card and Lyric Card are available) -->
    {#if $currentTrack}
      {#if hasLyrics}
        <button
          type="button"
          class="sheet-item"
          aria-expanded={openSection === 'share'}
          on:click={() => toggleSection('share')}
        >
          <Icon name="share" size={22} />
          <span>{$_('common.share', { default: 'Share' })}</span>
          <span class="sheet-chevron" class:expanded={openSection === 'share'}>
            <Icon name="chevron-right" size={18} />
          </span>
        </button>

        {#if openSection === 'share'}
          <div class="sheet-accordion-list" transition:slide={{ duration: isReducedMotion() ? 0 : 180 }}>
            <button
              type="button"
              class="sheet-accordion-item"
              on:click={() => { showMobileMenu = false; if ($currentTrack) openShareSongModal($currentTrack); }}
            >
              <Icon name="share" size={16} />
              <span>{$_('player.shareSongCard', { default: 'Share Song Card' })}</span>
            </button>
            <button
              type="button"
              class="sheet-accordion-item"
              on:click={() => { showMobileMenu = false; dispatch('lyricCard'); }}
            >
              <Icon name="lyrics" size={16} />
              <span>{$_('lyrics.shareCard', { default: 'Share Lyric Card' })}</span>
            </button>
          </div>
        {/if}
      {:else}
        <button
          type="button"
          class="sheet-item"
          on:click={() => { showMobileMenu = false; if ($currentTrack) openShareSongModal($currentTrack); }}
        >
          <Icon name="share" size={22} />
          <span>{$_('player.shareSongCard', { default: 'Share Song Card' })}</span>
        </button>
      {/if}
    {/if}

    <!-- Go to Artist (dropdown for multi-artist tracks) -->
    {#if artistNames.length > 1}
      <button
        type="button"
        class="sheet-item"
        aria-expanded={openSection === 'artist'}
        on:click={() => toggleSection('artist')}
      >
        <Icon name="user" size={22} />
        <span>{$_('contextMenu.goToArtist')}</span>
        <span class="sheet-chevron" class:expanded={openSection === 'artist'}>
          <Icon name="chevron-right" size={18} />
        </span>
      </button>

      {#if openSection === 'artist'}
        <div class="sheet-accordion-list" transition:slide={{ duration: isReducedMotion() ? 0 : 180 }}>
          {#each artistNames as artistName, i (`${artistName}-${i}`)}
            <button
              type="button"
              class="sheet-accordion-item"
              on:click={() => {
                showMobileMenu = false;
                toggleFullScreen();
                goToArtistDetail(artistName);
              }}
            >
              <Icon name="user" size={16} />
              <span>{artistName}</span>
            </button>
          {/each}
        </div>
      {/if}
    {:else if artistNames.length === 1}
      <button
        type="button"
        class="sheet-item"
        on:click={() => {
          showMobileMenu = false;
          toggleFullScreen();
          goToArtistDetail(artistNames[0]);
        }}
      >
        <Icon name="user" size={22} />
        <span>{$_('contextMenu.goToArtist')}</span>
      </button>
    {/if}

    <!-- Go to Album -->
    {#if targetAlbumId}
      <button
        type="button"
        class="sheet-item"
        on:click={() => {
          showMobileMenu = false;
          toggleFullScreen();
          if (targetAlbumId) goToAlbumDetail(targetAlbumId);
        }}
      >
        <Icon name="disc" size={22} />
        <span>{$_('contextMenu.goToAlbum')}</span>
      </button>
    {/if}

    <div class="sheet-divider"></div>

    <!-- Sleep Timer (collapsible dropdown matching Add to Playlist) -->
    <button
      type="button"
      class="sheet-item"
      aria-expanded={openSection === 'timer'}
      on:click={() => toggleSection('timer')}
    >
      <Icon name="moon" size={22} />
      <span>{$_('player.sleepTimer')}</span>
      {#if $sleepTimerActive}
        <span class="sheet-timer-badge">
          {$_('player.minutesLeft', { values: { minutes: Math.ceil($sleepTimerRemainingMs / 60000) } })}
        </span>
      {/if}
      <span class="sheet-chevron" class:expanded={openSection === 'timer'}>
        <Icon name="chevron-right" size={18} />
      </span>
    </button>

    {#if openSection === 'timer'}
      <div class="sheet-accordion-panel" transition:slide={{ duration: isReducedMotion() ? 0 : 180 }}>
        <div class="sheet-timer-presets">
          {#each SLEEP_TIMER_PRESETS as minutes}
            <button
              type="button"
              class="sheet-timer-btn"
              class:active={$sleepTimerMode === 'duration' && $sleepTimerLastDurationMinutes === minutes}
              on:click={() => { hapticSelection(); startSleepTimer(minutes); showMobileMenu = false; }}
            >
              {minutes}m
            </button>
          {/each}
          <button
            type="button"
            class="sheet-timer-btn end-track-btn"
            class:active={$sleepTimerMode === 'end_of_track'}
            on:click={() => { hapticSelection(); startSleepTimerEndOfTrack(); showMobileMenu = false; }}
          >
            {$_('player.endOfTrack')}
          </button>
          {#if $sleepTimerActive}
            <button
              type="button"
              class="sheet-timer-btn cancel"
              on:click={() => { hapticSelection(); stopSleepTimer(); showMobileMenu = false; }}
            >
              {$_('common.cancel')}
            </button>
          {/if}
        </div>
        <button
          type="button"
          class="sheet-timer-fade-toggle"
          class:active={$sleepTimerFadeEnabled}
          on:click={() => { hapticSelection(); toggleSleepTimerFade(); }}
        >
          <Icon name="volume-2" size={14} />
          <span class="sheet-timer-fade-label">{$_('player.sleepTimerFade')}</span>
          <span class="sheet-timer-fade-pill">{$sleepTimerFadeEnabled ? 'ON' : 'OFF'}</span>
        </button>
      </div>
    {/if}

    <!-- Connect to Device -->
    <button
      type="button"
      class="sheet-item"
      on:click={() => { showMobileMenu = false; showConnectPanel = true; }}
    >
      <Icon name="connect" size={22} />
      <span>{$_('connect.connectToDevice')}</span>
      {#if connectedDevices > 0}
        <span class="sheet-connected-badge">{connectedDevices}</span>
      {/if}
    </button>

    <!-- Equalizer -->
    <button
      type="button"
      class="sheet-item"
      on:click={() => { showMobileMenu = false; dispatch('equalizer'); }}
    >
      <Icon name="sliders" size={22} />
      <span>{$_('settings.equalizer')}</span>
    </button>

    <!-- Customize Fullscreen Layout -->
    <button
      type="button"
      class="sheet-item"
      on:click={() => { showMobileMenu = false; dispatch('customizeLayout'); }}
    >
      <Icon name="grid" size={22} />
      <span>{$_('settings.customizeFullscreenLayout', { default: 'Customize Layout' })}</span>
    </button>

    <div class="sheet-divider"></div>

    <!-- Track Info -->
    {#if $currentTrack}
      <button
        type="button"
        class="sheet-item"
        on:click={() => dispatch('trackInfo')}
      >
        <Icon name="file-text" size={22} />
        <span>{$_('contextMenu.showMoreInfo')}</span>
      </button>
    {/if}

    <!-- Stats for Nerds (Audio Telemetry HUD) -->
    <button
      type="button"
      class="sheet-item"
      on:click={() => { showMobileMenu = false; isStatsForNerdsOpen.set(true); }}
    >
      <Icon name="info" size={22} />
      <span>{$_('player.statsForNerds') || "Audio Pipeline (Stats for Nerds)"}</span>
    </button>
  </div>
</div>

<style>
  .sheet-track-info {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 4px 20px 12px;
  }

  .sheet-art {
    width: 44px;
    height: 44px;
    border-radius: 6px;
    object-fit: cover;
    flex-shrink: 0;
  }

  .sheet-art-placeholder {
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--bg-surface);
    color: var(--text-subdued);
    width: 44px;
    height: 44px;
    border-radius: 6px;
    flex-shrink: 0;
  }

  .sheet-track-details {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .sheet-track-title-row {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .sheet-track-title {
    font-size: 0.95rem;
    font-weight: 600;
    color: var(--text-primary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .sheet-track-artist {
    font-size: 0.8rem;
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    margin-top: 2px;
  }

  .sheet-divider {
    height: 1px;
    background: var(--border-subtle, var(--border-color));
    margin: 0 20px 4px;
  }

  .sheet-item {
    display: flex;
    align-items: center;
    gap: 14px;
    width: 100%;
    min-height: 48px;
    padding: 12px 20px;
    background: none;
    border: none;
    color: var(--text-primary);
    font-size: 0.95rem;
    cursor: pointer;
    -webkit-tap-highlight-color: transparent;
    transition: background 0.15s ease;
  }

  .sheet-item:active {
    background: var(--surface-subtle-hover, var(--bg-surface));
  }

  .sheet-item[aria-expanded="true"] {
    background: color-mix(in srgb, var(--surface-subtle, var(--bg-surface)) 72%, transparent);
  }

  .sheet-item[aria-expanded="true"] .sheet-chevron {
    color: var(--accent-primary);
  }

  .sheet-item :global(svg) {
    color: var(--text-secondary);
    flex-shrink: 0;
  }

  .sheet-item.liked :global(svg) {
    color: var(--accent-primary);
  }

  .sheet-item span {
    flex: 1;
    text-align: left;
  }

  .sheet-item .sheet-chevron {
    flex: 0 0 auto;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    transition: transform 180ms cubic-bezier(0.2, 0.8, 0.2, 1);
  }

  .sheet-item .sheet-chevron.expanded {
    transform: rotate(90deg);
  }

  @media (prefers-reduced-motion: reduce) {
    .sheet-item .sheet-chevron {
      transition: none;
    }
  }

  .sheet-accordion-list {
    display: flex;
    flex-direction: column;
    margin: 2px 20px 8px 34px;
    padding: 4px 6px;
    border-left: 2px solid color-mix(in srgb, var(--accent-primary) 45%, var(--border-color));
    border-radius: 0 var(--radius-md) var(--radius-md) 0;
    background: color-mix(in srgb, var(--surface-subtle, var(--bg-surface)) 65%, transparent);
    max-height: 220px;
    overflow-y: auto;
  }

  .sheet-accordion-item {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 44px;
    padding: 8px 14px;
    background: none;
    border: none;
    color: var(--text-primary);
    font-size: 0.9rem;
    text-align: left;
    cursor: pointer;
    border-radius: var(--radius-md);
  }

  .sheet-accordion-item:active {
    background: var(--surface-subtle-hover, var(--bg-surface));
  }

  .sheet-accordion-item :global(svg) {
    color: var(--text-secondary);
    flex-shrink: 0;
  }

  .sheet-accordion-item span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .sheet-accordion-empty {
    padding: 10px 14px;
    font-size: 0.85rem;
    color: var(--text-subdued);
  }

  .sheet-accordion-panel {
    margin: 2px 20px 8px 34px;
    padding: 10px 12px;
    border-left: 2px solid color-mix(in srgb, var(--accent-primary) 45%, var(--border-color));
    border-radius: 0 var(--radius-md) var(--radius-md) 0;
    background: color-mix(in srgb, var(--surface-subtle, var(--bg-surface)) 65%, transparent);
  }

  .sheet-connected-badge {
    background: var(--accent-primary);
    color: var(--text-on-accent, #ffffff);
    font-size: 0.7rem;
    font-weight: 700;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }

  .sheet-item .sheet-timer-badge {
    flex: 0 0 auto;
    font-size: 0.75rem;
    font-weight: 600;
    color: var(--accent-primary);
    white-space: nowrap;
  }

  .sheet-timer-presets {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .sheet-timer-btn:focus-visible {
    outline: 2px solid var(--accent-primary);
    outline-offset: 2px;
  }

  .sheet-timer-btn {
    min-height: 44px;
    padding: 8px 16px;
    border-radius: 22px;
    border: 1px solid var(--border-subtle, var(--border-color));
    background: var(--surface-subtle, var(--bg-surface));
    color: var(--text-secondary);
    font-size: 0.84rem;
    font-weight: 500;
    cursor: pointer;
    -webkit-tap-highlight-color: transparent;
    transition: background-color 0.15s ease, border-color 0.15s ease, color 0.15s ease;
    outline: none;
  }

  .sheet-timer-btn:active {
    background: var(--surface-subtle-hover, var(--bg-highlight));
  }

  .sheet-timer-btn.active {
    background: var(--accent-primary);
    border-color: var(--accent-primary);
    color: var(--text-on-accent, #ffffff);
    font-weight: 600;
  }

  .sheet-timer-btn.cancel {
    border-color: var(--error-color, #e53935);
    color: var(--error-color, #e53935);
  }

  .sheet-timer-fade-toggle {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 10px 0 0;
    padding: 8px 12px;
    min-height: 44px;
    width: 100%;
    border-radius: var(--radius-md);
    border: 1px solid var(--border-subtle, var(--border-color));
    background: var(--surface-subtle, var(--bg-surface));
    color: var(--text-secondary);
    font-size: 0.84rem;
    font-weight: 500;
    cursor: pointer;
    -webkit-tap-highlight-color: transparent;
    transition: background-color 0.15s ease, border-color 0.15s ease, color 0.15s ease;
  }

  .sheet-timer-fade-toggle.active {
    border-color: color-mix(in srgb, var(--accent-primary) 50%, transparent);
    color: var(--text-primary);
  }

  .sheet-timer-fade-label {
    flex: 1;
    text-align: left;
  }

  .sheet-timer-fade-pill {
    font-size: 0.72rem;
    font-weight: 700;
    padding: 2px 8px;
    border-radius: var(--radius-full);
    background: var(--bg-highlight);
    color: var(--text-subdued);
  }

  .sheet-timer-fade-toggle.active .sheet-timer-fade-pill {
    background: var(--accent-primary);
    color: var(--text-on-accent, #ffffff);
  }

  @media (orientation: landscape) and (max-height: 540px) {
    .sheet-track-info {
      padding: 2px 16px 8px;
    }

    .sheet-art,
    .sheet-art-placeholder {
      width: 38px;
      height: 38px;
    }

    .sheet-item {
      min-height: 44px;
      padding: 8px 16px;
      font-size: 0.9rem;
    }

    .sheet-accordion-list {
      margin: 2px 16px 6px 28px;
      max-height: 160px;
    }

    .sheet-accordion-panel {
      margin: 2px 16px 6px 28px;
      padding: 8px 10px;
    }

    .sheet-timer-btn,
    .sheet-timer-fade-toggle {
      min-height: 44px;
    }
  }
</style>
