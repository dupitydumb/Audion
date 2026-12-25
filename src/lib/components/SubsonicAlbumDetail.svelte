<script lang="ts">
  import { onMount } from 'svelte';
  import { _ } from 'svelte-i18n';
  import Icon from '$lib/components/Icon.svelte';
  import TrackList from '$lib/components/track-list/TrackList.svelte';
  import {
    subsonicGetAlbum,
    subsonicGetCoverUrl,
  } from '$lib/stores/subsonic';
  import { subsonicSongToTrack } from '$lib/services/subsonic-track-mapper';
  import { compareTrackNumber } from '$lib/utils/sort';
  import { playTracks } from '$lib/stores/player';
  import { goBack, goToArtistDetail, activeHeroKey } from '$lib/stores/view';
  import { downloadTracks, needsDownloadLocation } from '$lib/services/downloadService';
  import { addToast } from '$lib/stores/toast';
  import { failedImageUrls, markImageFailed, clearImageFailed } from '$lib/utils/imageRetry';
  import type { Track } from '$lib/api/tauri';

  export let id: string | undefined;
  export let name: string | undefined = undefined;

  let tracks: Track[] = [];
  let albumName = name ?? '';
  let albumArtist = '';
  let coverUrl: string | null = null;
  let loading = true;
  let error = '';

  $: totalDuration = tracks.reduce((sum, t) => sum + (t.duration ?? 0), 0);

  function formatTotal(secs: number): string {
    const h = Math.floor(secs / 3600);
    const m = Math.floor((secs % 3600) / 60);
    const s = Math.floor(secs % 60);
    if (h > 0) return `${h}h ${m}m`;
    if (m > 0) return `${m}m ${s}s`;
    return `${s}s`;
  }

  onMount(() => { if (id) load(id); });

  async function load(albumId: string) {
    loading = true;
    error = '';
    try {
      const album = await subsonicGetAlbum(albumId);
      albumName = album.name ?? name ?? '';
      albumArtist = album.artist ?? '';

      // Cover art (500px for crisp HiDPI hero rendering)
      if (album.cover_art) {
        try { coverUrl = await subsonicGetCoverUrl(album.cover_art, 500); } catch {}
      }

      // Map using credential-free subsonic:// URIs resolved fresh on playback
      const songs = album.songs ?? [];
      tracks = songs
        .map((s) =>
          subsonicSongToTrack(
            s,
            `subsonic://${s.id}`,
            s.cover_art ? `subsonic-cover://${s.cover_art}` : coverUrl,
          )
        )
        .sort((a, b) => compareTrackNumber(a, b, 'asc'));
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  let downloadingAlbum = false;

  function playAll() {
    if (tracks.length) playTracks(tracks, 0);
  }

  function shuffleAll() {
    if (!tracks.length) return;
    const shuffled = [...tracks].sort(() => Math.random() - 0.5);
    playTracks(shuffled, 0);
  }

  async function downloadAlbum() {
    if (!tracks.length || downloadingAlbum) return;
    if (needsDownloadLocation()) {
      addToast($_('contextMenu.configureDownloadLocation', { default: 'Please configure a download folder in Settings' }), 'error');
      return;
    }
    downloadingAlbum = true;
    addToast(`Downloading ${tracks.length} tracks...`, 'info');
    try {
      const result = await downloadTracks(tracks);
      addToast(`Downloaded ${result.success} of ${tracks.length} tracks`, result.failed.length > 0 ? 'warning' : 'success');
    } catch (err) {
      console.error('[SubsonicAlbumDetail] downloadAlbum failed:', err);
      addToast('Failed to download album', 'error');
    } finally {
      downloadingAlbum = false;
    }
  }
</script>

<div class="album-detail">
  <!-- Header -->
  <div class="detail-header">
    <button class="back-btn" on:click={goBack} aria-label="Back">
      <Icon name="arrow-left" size={18} />
    </button>

    <div
      class="header-art"
      style:view-transition-name={$activeHeroKey === `subsonic-album:${id}` ? 'active-hero-art' : 'none'}
    >
      {#if coverUrl && !$failedImageUrls.has(coverUrl)}
        <img
          src={coverUrl}
          alt={albumName}
          class="cover-img"
          on:load={() => clearImageFailed(coverUrl)}
          on:error={() => markImageFailed(coverUrl)}
        />
      {:else}
        <div class="cover-placeholder">
          <Icon name="disc" size={48} />
        </div>
      {/if}
    </div>

    <div class="header-meta">
      <p class="meta-type">{$_('subsonic.album', { default: 'Album' })}</p>
      <h1 class="meta-title">{albumName}</h1>
      {#if albumArtist}
        <button type="button" class="meta-artist-link" on:click={() => goToArtistDetail(albumArtist)}>
          {albumArtist}
        </button>
      {/if}
      <p class="meta-info">
        {$_('subsonic.tracksCount', { values: { count: tracks.length }, default: '{count} tracks' })}
        {#if totalDuration} · {formatTotal(totalDuration)}{/if}
      </p>
      <div class="header-actions">
        <button class="play-all-btn" on:click={playAll} disabled={loading || tracks.length === 0}>
          <Icon name="play" size={16} />
          {$_('subsonic.playAll', { default: 'Play All' })}
        </button>
        <button class="secondary-action-btn" on:click={shuffleAll} disabled={loading || tracks.length === 0} aria-label={$_('common.shuffle', { default: 'Shuffle' })}>
          <Icon name="shuffle" size={16} />
          {$_('common.shuffle', { default: 'Shuffle' })}
        </button>
        <button class="secondary-action-btn icon-only" on:click={downloadAlbum} disabled={loading || tracks.length === 0 || downloadingAlbum} title={$_('contextMenu.download', { default: 'Download Album' })} aria-label={$_('contextMenu.download', { default: 'Download Album' })}>
          <Icon name="download" size={17} />
        </button>
      </div>
    </div>
  </div>

  <!-- Track list -->
  <div class="track-section">
    {#if loading}
      <div class="skeleton-list" aria-busy="true">
        {#each Array(6) as _}
          <div class="skeleton-row">
            <div class="skeleton-num"></div>
            <div class="skeleton-lines">
              <div class="skeleton-title"></div>
              <div class="skeleton-sub"></div>
            </div>
          </div>
        {/each}
      </div>
    {:else if error}
      <div class="error-msg">
        <Icon name="alert-circle" size={15} />
        {error}
      </div>
    {:else if tracks.length === 0}
      <div class="empty-msg">{$_('subsonic.noTracksInAlbum', { default: 'No tracks in this album.' })}</div>
    {:else}
      <TrackList
        {tracks}
        showAlbum={false}
        scrollKey="subsonic-album-{id}"
        sortKey="subsonic-album:{id}"
        hiddenSortFields={['date_added']}
      />
    {/if}
  </div>
</div>

<style>
  .album-detail {
    display: flex;
    flex-direction: column;
    height: 100%;
    max-width: 100%;
    overflow: hidden;
    background: var(--bg-base, var(--bg-primary));
    color: var(--text-primary);
  }

  /* ── Header ── */
  .detail-header {
    display: flex;
    align-items: flex-end;
    gap: 20px;
    padding: 20px 24px 16px;
    background: linear-gradient(180deg, color-mix(in srgb, var(--accent-primary) 16%, var(--bg-elevated)) 0%, var(--bg-base, var(--bg-primary)) 100%);
    flex-shrink: 0;
  }

  .back-btn {
    background: none;
    border: none;
    cursor: pointer;
    color: var(--text-secondary);
    display: flex;
    align-items: center;
    justify-content: center;
    width: 36px;
    height: 36px;
    border-radius: 50%;
    transition: color 0.15s, background 0.15s;
    flex-shrink: 0;
    align-self: flex-start;
    margin-top: 4px;
  }
  .back-btn:hover { color: var(--text-primary); background: var(--bg-elevated); }

  .header-art {
    width: 160px;
    height: 160px;
    flex-shrink: 0;
    border-radius: 8px;
    overflow: hidden;
    box-shadow: 0 8px 24px rgba(0,0,0,0.3);
  }

  .cover-img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .cover-placeholder {
    width: 100%;
    height: 100%;
    background: var(--bg-elevated);
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-secondary);
  }

  .header-meta {
    flex: 1;
    min-width: 0;
    padding-bottom: 4px;
  }

  .meta-type {
    font-size: 0.7rem;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-secondary);
    margin: 0 0 6px;
  }

  .meta-title {
    font-size: 1.75rem;
    font-weight: 800;
    margin: 0 0 6px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    line-height: 1.2;
  }

  .meta-info {
    font-size: 0.8rem;
    color: var(--text-secondary);
    opacity: 0.7;
    margin: 0 0 14px;
  }

  .header-actions {
    display: flex;
    gap: 10px;
  }

  .meta-artist-link {
    background: none;
    border: none;
    padding: 0;
    margin: 0 0 4px;
    color: var(--text-secondary);
    font-size: 0.95rem;
    font-weight: 600;
    cursor: pointer;
    text-align: left;
    transition: color 0.15s;
  }
  .meta-artist-link:hover { color: var(--text-primary); text-decoration: underline; }

  .secondary-action-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: 36px;
    padding: 8px 16px;
    background: var(--bg-surface);
    color: var(--text-primary);
    border: 1px solid var(--border-subtle, var(--border-color));
    border-radius: 24px;
    font-size: 0.85rem;
    font-weight: 600;
    cursor: pointer;
    transition: background 0.15s, transform 0.1s;
  }
  .secondary-action-btn.icon-only {
    width: 38px;
    padding: 0;
  }
  .secondary-action-btn:hover:not(:disabled) { background: var(--bg-highlight); }
  .secondary-action-btn:disabled { opacity: 0.4; cursor: default; }

  .skeleton-list { padding: 12px 20px; display: flex; flex-direction: column; gap: 12px; }
  .skeleton-row { display: flex; align-items: center; gap: 14px; height: 48px; }
  .skeleton-num { width: 22px; height: 14px; border-radius: 4px; background: var(--bg-surface); }
  .skeleton-lines { flex: 1; display: flex; flex-direction: column; gap: 6px; }
  .skeleton-title { width: 48%; height: 14px; border-radius: 4px; background: var(--bg-surface); }
  .skeleton-sub { width: 28%; height: 11px; border-radius: 4px; background: var(--bg-surface); opacity: 0.7; }

  .play-all-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 20px;
    background: var(--accent-primary);
    color: var(--text-on-accent, #000000);
    border: none;
    border-radius: 24px;
    font-size: 0.875rem;
    font-weight: 700;
    cursor: pointer;
    transition: opacity 0.15s, transform 0.1s;
  }
  .play-all-btn:hover:not(:disabled) { opacity: 0.9; transform: scale(1.02); }
  .play-all-btn:disabled { opacity: 0.4; cursor: default; }

  /* ── Track list ── */
  .track-section {
    flex: 1;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .empty-msg {
    padding: 32px 16px;
    color: var(--text-secondary);
    font-size: 0.875rem;
    text-align: center;
  }

  .error-msg {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 16px;
    color: var(--error-color, #ff6b6b);
    font-size: 0.875rem;
  }

  :global(html.layout-mobile) .detail-header {
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 8px;
    padding: 12px 16px;
    position: relative;
  }

  :global(html.layout-mobile) .back-btn {
    position: absolute;
    top: 8px;
    left: 8px;
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
    justify-content: center;
    margin-top: 0;
  }

  :global(html.layout-mobile) .header-art {
    width: 148px;
    height: 148px;
    margin-top: 4px;
  }

  :global(html.layout-mobile) .header-meta {
    width: 100%;
  }

  :global(html.layout-mobile) .meta-title {
    font-size: 1.25rem;
    white-space: normal;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }

  :global(html.layout-mobile) .meta-info {
    margin: 0 0 10px;
  }

  :global(html.layout-mobile) .header-actions {
    justify-content: center;
    width: 100%;
  }

  :global(html.layout-mobile) .play-all-btn {
    min-height: 44px;
    padding: 10px 24px;
  }
  :global(html.layout-mobile) .secondary-action-btn {
    min-height: 44px;
  }
  :global(html.layout-mobile) .secondary-action-btn.icon-only {
    width: 44px;
    min-width: 44px;
  }
</style>
