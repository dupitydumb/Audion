<script lang="ts">
  import { onMount } from 'svelte';
  import { _ } from 'svelte-i18n';
  import Icon from '$lib/components/Icon.svelte';
  import { subsonicGetArtist, subsonicGetCoverUrl } from '$lib/stores/subsonic';
  import { goBack, goToSubsonicAlbum } from '$lib/stores/view';
  import { failedImageUrls, markImageFailed, clearImageFailed } from '$lib/utils/imageRetry';
  import type { SubsonicAlbumSummary } from '$lib/stores/subsonic';
  import { contextMenu } from '$lib/stores/ui';
  import { compareNatural, compareNullableNumber } from '$lib/utils/sort';

  export let id: string | undefined;
  export let name: string | undefined = undefined;

  let artistName = name ?? '';
  let albums: SubsonicAlbumSummary[] = [];
  let albumCovers = new Map<string, string | null>();
  let loading = true;
  let error = '';
  type SubsonicArtistAlbumSort = 'default' | 'name-asc' | 'name-desc' | 'year-desc' | 'year-asc';
  let albumSort: SubsonicArtistAlbumSort = 'default';

  function albumSortLabel(mode: SubsonicArtistAlbumSort): string {
    switch (mode) {
      case 'name-asc': return $_('trackList.sortTitleAZ', { default: 'Name (A-Z)' });
      case 'name-desc': return $_('trackList.sortTitleZA', { default: 'Name (Z-A)' });
      case 'year-desc': return $_('sort.yearNewest', { default: 'Year (Newest)' });
      case 'year-asc': return $_('sort.yearOldest', { default: 'Year (Oldest)' });
      default: return $_('trackList.sort', { default: 'Sort' });
    }
  }

  function openSortMenu(e: MouseEvent) {
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    contextMenu.set({
      visible: true,
      x: Math.max(8, rect.right - 170),
      y: rect.bottom + 6,
      items: [
        { label: $_('trackList.defaultOrder', { default: 'Default' }), icon: albumSort === 'default' ? 'check' : 'list-music', action: () => { albumSort = 'default'; } },
        { label: $_('trackList.sortTitleAZ', { default: 'Name (A-Z)' }), icon: albumSort === 'name-asc' ? 'check' : 'arrow-up', action: () => { albumSort = 'name-asc'; } },
        { label: $_('trackList.sortTitleZA', { default: 'Name (Z-A)' }), icon: albumSort === 'name-desc' ? 'check' : 'arrow-down', action: () => { albumSort = 'name-desc'; } },
        { label: $_('sort.yearNewest', { default: 'Year (Newest)' }), icon: albumSort === 'year-desc' ? 'check' : 'calendar', action: () => { albumSort = 'year-desc'; } },
        { label: $_('sort.yearOldest', { default: 'Year (Oldest)' }), icon: albumSort === 'year-asc' ? 'check' : 'calendar', action: () => { albumSort = 'year-asc'; } },
      ],
    });
  }

  $: sortedAlbums = (() => {
    const list = [...albums];
    switch (albumSort) {
      case 'name-asc':
        return list.sort((a, b) => compareNatural(a.name || '', b.name || ''));
      case 'name-desc':
        return list.sort((a, b) => compareNatural(b.name || '', a.name || ''));
      case 'year-desc':
        return list.sort((a, b) => compareNullableNumber(a.year, b.year, 'desc', true) || compareNatural(a.name || '', b.name || ''));
      case 'year-asc':
        return list.sort((a, b) => compareNullableNumber(a.year, b.year, 'asc', true) || compareNatural(a.name || '', b.name || ''));
      default:
        return list;
    }
  })();

  onMount(() => { if (id) load(id); });

  async function load(artistId: string) {
    loading = true;
    error = '';
    try {
      const detail = await subsonicGetArtist(artistId);
      artistName = detail.name ?? name ?? '';
      albums = detail.albums ?? [];
      loadCovers();
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  async function loadCovers() {
    const batch = 20;
    for (let i = 0; i < albums.length; i += batch) {
      const slice = albums.slice(i, i + batch);
      await Promise.allSettled(
        slice.map(async a => {
          if (!a.cover_art) return;
          try {
            const url = await subsonicGetCoverUrl(a.cover_art, 400);
            albumCovers.set(a.id, url);
            albumCovers = new Map(albumCovers);
          } catch {}
        })
      );
    }
  }
</script>

<div class="artist-detail">
  <!-- Header -->
  <div class="detail-header">
    <button class="back-btn" on:click={goBack} aria-label="Back">
      <Icon name="arrow-left" size={18} />
    </button>
    <div class="header-meta">
      <p class="meta-type">{$_('subsonic.artist', { default: 'Artist' })}</p>
      <h1 class="meta-title">{artistName}</h1>
      {#if !loading}
        <p class="meta-info">{$_('subsonic.albumsCount', { values: { count: albums.length }, default: '{count} albums' })}</p>
      {/if}
    </div>
  </div>

  <!-- Albums -->
  <div class="content">
    {#if loading}
      <div class="album-grid" aria-busy="true">
        {#each Array(6) as _}
          <div class="album-skeleton">
            <div class="skeleton-cover"></div>
            <div class="skeleton-line"></div>
            <div class="skeleton-line short"></div>
          </div>
        {/each}
      </div>
    {:else if error}
      <div class="error-msg">
        <Icon name="alert-circle" size={15} />
        {error}
      </div>
    {:else if albums.length === 0}
      <div class="empty-msg">{$_('subsonic.noAlbumsFound', { default: 'No albums found.' })}</div>
    {:else}
      <div class="section-heading-row" style="display:flex;align-items:center;justify-content:space-between;gap:12px;margin-bottom:12px;">
        <h2 class="section-heading" style="margin:0;">{$_('subsonic.albums', { default: 'Albums' })}</h2>
        {#if albums.length > 1}
          <button
            type="button"
            class="sort-btn"
            style="display:inline-flex;align-items:center;gap:6px;padding:6px 12px;border-radius:999px;border:1px solid var(--border-color);background:var(--bg-surface);color:var(--text-primary);font-size:0.82rem;cursor:pointer;"
            on:click|stopPropagation={openSortMenu}
          >
            <Icon name="arrow-up-down" size={14} />
            <span>{albumSortLabel(albumSort)}</span>
          </button>
        {/if}
      </div>
      <div class="album-grid">
        {#each sortedAlbums as album, i (`${album.id}-${i}`)}
          {@const albumCover = albumCovers.get(album.id)}
          <button
            class="album-card"
            on:click={() => goToSubsonicAlbum(album.id, album.name)}
          >
            <div class="card-cover">
              {#if albumCover && !$failedImageUrls.has(albumCover)}
                <img
                  src={albumCover}
                  alt={album.name}
                  class="cover-img"
                  loading="lazy"
                  decoding="async"
                  on:load={() => clearImageFailed(albumCover)}
                  on:error={() => markImageFailed(albumCover)}
                />
              {:else}
                <div class="cover-placeholder">
                  <Icon name="disc" size={32} />
                </div>
              {/if}
              <div class="card-play-overlay">
                <Icon name="play" size={20} />
              </div>
            </div>
            <div class="card-info">
              <span class="card-title">{album.name}</span>
              {#if album.year}
                <span class="card-year">{album.year}</span>
              {/if}
              {#if album.song_count}
                <span class="card-sub">{$_('subsonic.tracksCount', { values: { count: album.song_count }, default: '{count} tracks' })}</span>
              {/if}
            </div>
          </button>
        {/each}
      </div>
    {/if}
  </div>
</div>

<style>
  .artist-detail {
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
    align-items: center;
    gap: 16px;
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
  }

  .album-skeleton { display: flex; flex-direction: column; gap: 8px; }
  .skeleton-cover { width: 100%; aspect-ratio: 1; border-radius: var(--radius-md, 10px); background: var(--bg-surface); }
  .skeleton-line { height: 13px; width: 78%; border-radius: 4px; background: var(--bg-surface); }
  .skeleton-line.short { width: 45%; opacity: 0.7; }
  .back-btn:hover { color: var(--text-primary); background: var(--bg-elevated); }

  .header-meta { flex: 1; min-width: 0; }

  .meta-type {
    font-size: 0.7rem;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-secondary);
    margin: 0 0 4px;
  }

  .meta-title {
    font-size: 1.75rem;
    font-weight: 800;
    margin: 0 0 4px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    line-height: 1.2;
  }

  .meta-info {
    font-size: 0.8rem;
    color: var(--text-secondary);
    opacity: 0.7;
    margin: 0;
  }

  /* ── Content ── */
  .content {
    flex: 1;
    overflow-y: auto;
    padding: 0 16px 16px;
  }

  .section-heading {
    font-size: 1.1rem;
    font-weight: 700;
    margin: 8px 0 16px;
  }

  .empty-msg {
    padding: 32px 0;
    color: var(--text-secondary);
    font-size: 0.875rem;
    text-align: center;
  }

  .error-msg {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 16px 0;
    color: var(--error-color, #ff6b6b);
    font-size: 0.875rem;
  }

  /* ── Album grid ── */
  .album-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
    gap: 16px;
  }

  .album-card {
    background: none;
    border: none;
    cursor: pointer;
    text-align: left;
    padding: 0;
    width: 100%;
    min-width: 0;
    border-radius: 8px;
    transition: transform 0.15s;
  }
  .album-card:hover { transform: translateY(-2px); }
  .album-card:hover .card-play-overlay { opacity: 1; }

  .card-cover {
    position: relative;
    width: 100%;
    aspect-ratio: 1;
    border-radius: 6px;
    overflow: hidden;
    background: var(--bg-elevated);
    margin-bottom: 8px;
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
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-secondary);
  }

  .card-play-overlay {
    position: absolute;
    inset: 0;
    background: rgba(0,0,0,0.4);
    display: flex;
    align-items: center;
    justify-content: center;
    opacity: 0;
    transition: opacity 0.15s;
    color: #fff;
    border-radius: 6px;
  }

  .card-info {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 0 2px;
    min-width: 0;
  }

  .card-title {
    font-size: 0.8125rem;
    font-weight: 600;
    color: var(--text-primary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .card-year, .card-sub {
    font-size: 0.75rem;
    color: var(--text-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  :global(html.layout-mobile) .detail-header {
    padding: 12px 12px 14px;
    gap: 10px;
  }

  :global(html.layout-mobile) .back-btn {
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
    justify-content: center;
  }

  :global(html.layout-mobile) .meta-title {
    font-size: 1.35rem;
    white-space: normal;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }

  :global(html.layout-mobile) .content {
    padding: 0 12px var(--spacing-lg, 24px);
  }
  :global(html.layout-mobile) .album-card:active {
    transform: scale(0.96);
  }

  :global(html.layout-mobile) .album-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }

  @media (hover: none), (pointer: coarse) {
    .album-card:hover {
      transform: none;
    }

    .album-card:hover .card-play-overlay {
      opacity: 0;
    }
  }
</style>
