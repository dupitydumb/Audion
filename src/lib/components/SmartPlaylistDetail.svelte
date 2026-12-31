<script lang="ts">
    import { _ } from 'svelte-i18n';
    import { tracks, loadPlaylists } from '$lib/stores/library';
    import { likedTrackIds } from '$lib/stores/liked';
    import {
        smartPlaylists,
        smartPlaylistSignals,
        evaluateSmartPlaylist,
        isTrackOfflineReady,
        playlistUsesSignals,
        reshuffleSmartPlaylist,
        duplicateSmartPlaylist,
        type SmartPlaylistSignal,
    } from '$lib/stores/smartPlaylists';
    import { playTracks, addToQueue } from '$lib/stores/player';
    import { appSettings } from '$lib/stores/settings';
    import { goToPlaylists, goToPlaylistDetail, goToSmartPlaylistDetail } from '$lib/stores/view';
    import { invoke } from '@tauri-apps/api/core';
    import { isMobile } from '$lib/stores/mobile';
    import { confirm, prompt } from '$lib/stores/dialogs';
    import { addToast } from '$lib/stores/toast';
    import { createPlaylist, formatDuration, getSonicSimilarityScores } from '$lib/api/tauri';
    import { addTracksListToPlaylist } from '$lib/menus/contextMenus';
    import { canDownload, downloadTracks } from '$lib/services/downloadService';
    import { shuffleArray } from '$lib/utils/folderTree';
    import TrackList from './track-list/TrackList.svelte';
    import SmartPlaylistModal from './SmartPlaylistModal.svelte';
    import Icon from '$lib/components/Icon.svelte';
    import { generatePlaylistCover } from '$lib/utils/playlistCover';

    export let smartPlaylistId: string;

    let editOpen = false;
    let savingStatic = false;
    let downloadingUncached = false;
    let headerElement: HTMLElement | undefined = undefined;
    let isScrolledPastHero = false;
    let loadingSignals = false;
    let lastSignalTrackCount = -1;
    let sonicSimilarityScores: Record<number, number> = {};
    let lastSonicSeedId: number | null = null;

    $: playlist = $smartPlaylists.find((p) => p.id === smartPlaylistId) ?? null;
    $: if (
        playlist?.sortBy === 'sonic_similarity' &&
        playlist.sonicSeedTrackId &&
        playlist.sonicSeedTrackId !== lastSonicSeedId &&
        typeof window !== 'undefined' &&
        '__TAURI_INTERNALS__' in window
    ) {
        lastSonicSeedId = playlist.sonicSeedTrackId;
        getSonicSimilarityScores([playlist.sonicSeedTrackId])
            .then((scores) => {
                sonicSimilarityScores = scores;
            })
            .catch(() => {
                sonicSimilarityScores = {};
            });
    } else if (!playlist || playlist.sortBy !== 'sonic_similarity' || !playlist.sonicSeedTrackId) {
        if (lastSonicSeedId !== null) {
            lastSonicSeedId = null;
            sonicSimilarityScores = {};
        }
    }
    $: matchedTracks = playlist
        ? evaluateSmartPlaylist(playlist, $tracks, $likedTrackIds, {
              signals: $smartPlaylistSignals,
              sonicSimilarityScores,
          })
        : [];
    $: totalDuration = matchedTracks.reduce((sum, t) => sum + (t.duration || 0), 0);
    $: downloadableTracks = matchedTracks.filter((t) => canDownload(t));
    $: uncachedInOfflineCount = $appSettings.offlineMode
        ? matchedTracks.filter((t) => !isTrackOfflineReady(t)).length
        : 0;
    $: limitLabel = playlist?.limit
        ? playlist.limitUnit === 'minutes'
            ? $_('smartPlaylists.limitMinutes', { values: { count: playlist.limit }, default: `${playlist.limit} min limit` })
            : playlist.limitUnit === 'mb'
              ? $_('smartPlaylists.limitMb', { values: { count: playlist.limit }, default: `${playlist.limit} MB limit` })
              : $_('smartPlaylists.limitTracks', { values: { count: playlist.limit }, default: `Limit: ${playlist.limit}` })
        : null;

    $: if (playlist && playlistUsesSignals(playlist) && $tracks.length > 0 && $tracks.length !== lastSignalTrackCount && !loadingSignals) {
        void loadSignalsForLibrary($tracks.map((t) => t.id));
    }

    async function loadSignalsForLibrary(trackIds: number[]) {
        if (typeof window === 'undefined' || !('__TAURI_INTERNALS__' in window) || trackIds.length === 0) {
            return;
        }
        loadingSignals = true;
        try {
            const rows = await invoke<SmartPlaylistSignal[]>('get_smart_playlist_signals', { trackIds });
            if (Array.isArray(rows) && rows.length > 0) {
                smartPlaylistSignals.update((prev) => {
                    const next = { ...prev };
                    for (const row of rows) {
                        next[row.track_id] = row;
                    }
                    return next;
                });
            }
            lastSignalTrackCount = trackIds.length;
        } catch (err) {
            console.warn('[SmartPlaylistDetail] Failed to load track signals:', err);
        } finally {
            loadingSignals = false;
        }
    }

    function handleReshuffle() {
        if (!playlist || playlist.builtin || playlist.sortBy !== 'random') return;
        const seed = reshuffleSmartPlaylist(playlist.id);
        if (seed !== null) {
            addToast($_('smartPlaylists.reshuffled', { default: 'Playlist reshuffled' }), 'info');
        }
    }

    function handleDuplicate() {
        if (!playlist) return;
        const copy = duplicateSmartPlaylist(playlist.id);
        if (!copy) return;
        addToast($_('smartPlaylists.createdCopy', { values: { name: copy.name }, default: `Created "${copy.name}"` }), 'success');
        goToSmartPlaylistDetail(copy.id);
    }

    function handleScroll(e: Event) {
        const target = e.currentTarget as HTMLElement;
        if (target && typeof target.scrollTop === 'number') {
            const heroHeight = headerElement ? Math.max(120, headerElement.offsetHeight - 56) : 180;
            isScrolledPastHero = target.scrollTop >= heroHeight;
        }
    }

    function handlePlay(shuffle = false) {
        if (!playlist || matchedTracks.length === 0) return;
        const list = shuffle ? shuffleArray(matchedTracks) : matchedTracks;
        playTracks(list, 0, {
            type: 'library',
            displayName: playlist.name,
        });
    }

    async function handleSaveAsStaticPlaylist() {
        if (!playlist || matchedTracks.length === 0 || savingStatic) return;
        const targetName = await prompt($_('smartPlaylists.saveStaticPrompt', { default: 'Enter a name for the static playlist:' }), {
            title: $_('smartPlaylists.saveStaticTitle', { default: 'Save as Static Playlist' }),
            initialValue: playlist.name,
            confirmLabel: $_('smartPlaylists.saveStaticConfirm', { default: 'Create Playlist' }),
        });
        if (!targetName || !targetName.trim()) return;
        savingStatic = true;
        try {
            const newId = await createPlaylist(targetName.trim());
            await addTracksListToPlaylist(newId, matchedTracks, targetName.trim());
            await loadPlaylists();
            goToPlaylistDetail(newId, targetName.trim());
        } catch (err) {
            console.error('[SmartPlaylistDetail] Failed to save static playlist:', err);
            addToast($_('smartPlaylists.saveStaticFailed', { default: 'Failed to create static playlist' }), 'error');
        } finally {
            savingStatic = false;
        }
    }

    async function handleDownloadUncached() {
        if (downloadableTracks.length === 0 || downloadingUncached) return;
        downloadingUncached = true;
        try {
            await downloadTracks(downloadableTracks);
        } finally {
            downloadingUncached = false;
        }
    }

    function handleQueue() {
        if (!playlist || matchedTracks.length === 0) return;
        addToQueue(matchedTracks);
        addToast($_('smartPlaylists.addedToQueue', { values: { count: matchedTracks.length }, default: `Added ${matchedTracks.length} tracks to queue` }), 'success');
    }

    async function handleDelete() {
        if (!playlist || playlist.builtin) return;
        const ok = await confirm($_('smartPlaylists.deleteConfirm', { values: { name: playlist.name }, default: `Delete smart playlist "${playlist.name}"?` }), {
            title: $_('smartPlaylists.deleteTitle', { default: 'Delete Smart Playlist' }),
            confirmLabel: $_('smartPlaylists.delete', { default: 'Delete' }),
            danger: true,
        });
        if (!ok) return;
        smartPlaylists.remove(playlist.id);
        goToPlaylists();
    }
</script>

<div class="smart-detail" on:scroll={handleScroll}>
    {#if !playlist}
        <div class="not-found">
            <p>{$_('smartPlaylists.notFound', { default: 'Smart playlist not found.' })}</p>
            <button class="btn-secondary" on:click={goToPlaylists}>{$_('smartPlaylists.backToPlaylists', { default: 'Back to Playlists' })}</button>
        </div>
    {:else}
        <div
            class="sticky-top-bar"
            class:scrolled={isScrolledPastHero}
            aria-label={$_('smartPlaylists.navAriaLabel', { default: 'Smart playlist navigation and actions' })}
        >
            <div class="sticky-left">
                <button
                    class="top-bar-btn"
                    on:click={goToPlaylists}
                    aria-label={$_('smartPlaylists.backToPlaylists', { default: 'Back to Playlists' })}
                    title={$_('smartPlaylists.backToPlaylists', { default: 'Back to Playlists' })}
                >
                    <Icon name="arrow-left" size={22} />
                </button>
                <span class="sticky-title" class:revealed={isScrolledPastHero}>
                    {playlist.name}
                </span>
            </div>
            <div class="sticky-right">
                <button
                    class="sticky-play-btn"
                    class:revealed={isScrolledPastHero}
                    on:click={() => handlePlay(false)}
                    disabled={matchedTracks.length === 0}
                    aria-label={$_('smartPlaylists.play', { default: 'Play' })}
                    title={$_('smartPlaylists.play', { default: 'Play' })}
                >
                    <Icon name="play" size={18} fill="currentColor" />
                </button>
                {#if !playlist.builtin}
                    <button
                        class="top-bar-btn"
                        on:click={() => (editOpen = true)}
                        aria-label={$_('smartPlaylists.editRules', { default: 'Edit Rules' })}
                        title={$_('smartPlaylists.editRules', { default: 'Edit Rules' })}
                    >
                        <Icon name="edit" size={20} />
                    </button>
                {/if}
            </div>
        </div>

        <header class="hero-header" bind:this={headerElement}>
            <div class="hero-cover" style:view-transition-name="active-hero-art">
                <img
                    src={generatePlaylistCover(playlist.name, { seed: playlist.id, size: 512 })}
                    alt={playlist.name}
                    class="cover-image"
                />
            </div>
            <div class="hero-info">
                <span class="hero-type">
                    <Icon name="sparkles" size={12} />
                    <span>{$_('smartPlaylists.singular', { default: 'Smart Playlist' })} · {playlist.matchMode === 'all' ? $_('smartPlaylists.matchAll', { default: 'Match All' }) : $_('smartPlaylists.matchAny', { default: 'Match Any' })}</span>
                </span>
                <h1 class="hero-title">{playlist.name}</h1>
                {#if playlist.description}
                    <p class="hero-desc">{playlist.description}</p>
                {/if}
                <div class="hero-meta">
                    <span>{$_('smartPlaylists.songCount', { values: { count: matchedTracks.length }, default: `${matchedTracks.length} ${matchedTracks.length === 1 ? 'song' : 'songs'}` })}</span>
                    <span class="separator">•</span>
                    <span>{formatDuration(totalDuration)}</span>
                </div>
                <div class="rule-pills">
                    {#if playlist.rules.length === 0}
                        <span class="rule-pill">{$_('smartPlaylists.allLibraryTracks', { default: 'All Library Tracks' })}</span>
                    {:else}
                        {#each playlist.rules as r (r.id)}
                            <span class="rule-pill">
                                {r.field} {r.operator.replace('_', ' ')} {r.value}
                            </span>
                        {/each}
                    {/if}
                    {#if limitLabel}
                        <span class="rule-pill">{limitLabel}</span>
                    {/if}
                </div>
                <div class="hero-actions">
                    {#if $isMobile}
                        <div class="mobile-action-left">
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click={() => handlePlay(true)}
                                disabled={matchedTracks.length === 0}
                                aria-label={$_('smartPlaylists.shuffle', { default: 'Shuffle' })}
                                title={$_('smartPlaylists.shuffle', { default: 'Shuffle' })}
                            >
                                <Icon name="shuffle" size={20} />
                            </button>
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click={handleQueue}
                                disabled={matchedTracks.length === 0}
                                aria-label={$_('smartPlaylists.addToQueue', { default: 'Add to Queue' })}
                                title={$_('smartPlaylists.addToQueue', { default: 'Add to Queue' })}
                            >
                                <Icon name="queue-add" size={20} />
                            </button>
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click={handleSaveAsStaticPlaylist}
                                disabled={matchedTracks.length === 0 || savingStatic}
                                aria-label={$_('smartPlaylists.saveAsPlaylist', { default: 'Save as Playlist' })}
                                title={$_('smartPlaylists.saveAsPlaylist', { default: 'Save as Playlist' })}
                            >
                                <Icon name="playlist" size={20} />
                            </button>
                            {#if downloadableTracks.length > 0 && !$appSettings.offlineMode}
                                <button
                                    type="button"
                                    class="mobile-icon-action"
                                    on:click={handleDownloadUncached}
                                    disabled={downloadingUncached}
                                    aria-label={$_('smartPlaylists.download', { default: 'Download' })}
                                    title={$_('smartPlaylists.downloadHint', { default: 'Download uncached streaming tracks for offline playback' })}
                                >
                                    <Icon name="download" size={20} />
                                </button>
                            {/if}
                            {#if playlist.sortBy === 'random' && !playlist.builtin}
                                <button
                                    type="button"
                                    class="mobile-icon-action"
                                    on:click={handleReshuffle}
                                    disabled={matchedTracks.length === 0}
                                    aria-label={$_('smartPlaylists.reshuffle', { default: 'Reshuffle' })}
                                    title={$_('smartPlaylists.reshuffle', { default: 'Reshuffle' })}
                                >
                                    <Icon name="shuffle" size={20} />
                                </button>
                            {/if}
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click={handleDuplicate}
                                aria-label={playlist.builtin ? $_('smartPlaylists.customize', { default: 'Customize' }) : $_('smartPlaylists.duplicate', { default: 'Duplicate' })}
                                title={playlist.builtin ? $_('smartPlaylists.customizeHint', { default: 'Customize as an editable smart playlist copy' }) : $_('smartPlaylists.duplicateHint', { default: 'Duplicate this smart playlist' })}
                            >
                                <Icon name="copy" size={20} />
                            </button>
                            {#if !playlist.builtin}
                                <button
                                    type="button"
                                    class="mobile-icon-action"
                                    on:click={() => (editOpen = true)}
                                    aria-label={$_('smartPlaylists.editRules', { default: 'Edit Rules' })}
                                    title={$_('smartPlaylists.editRules', { default: 'Edit Rules' })}
                                >
                                    <Icon name="edit" size={20} />
                                </button>
                                <button
                                    type="button"
                                    class="mobile-icon-action danger"
                                    on:click={handleDelete}
                                    aria-label={$_('smartPlaylists.delete', { default: 'Delete' })}
                                    title={$_('smartPlaylists.delete', { default: 'Delete' })}
                                >
                                    <Icon name="trash" size={20} />
                                </button>
                            {/if}
                        </div>
                        <button
                            type="button"
                            class="mobile-fab-play"
                            on:click={() => handlePlay(false)}
                            disabled={matchedTracks.length === 0}
                            aria-label={$_('smartPlaylists.play', { default: 'Play' })}
                            title={$_('smartPlaylists.play', { default: 'Play' })}
                        >
                            <Icon name="play" size={24} fill="currentColor" />
                        </button>
                    {:else}
                        <button
                            class="btn-primary play-all-btn"
                            on:click={() => handlePlay(false)}
                            disabled={matchedTracks.length === 0}
                        >
                            <Icon name="play" size={20} fill="currentColor" />
                            <span>{$_('smartPlaylists.play', { default: 'Play' })}</span>
                        </button>
                        <button
                            class="btn-secondary"
                            on:click={() => handlePlay(true)}
                            disabled={matchedTracks.length === 0}
                        >
                            <Icon name="shuffle" size={16} />
                            <span>{$_('smartPlaylists.shuffle', { default: 'Shuffle' })}</span>
                        </button>
                        <button
                            class="btn-secondary"
                            on:click={handleQueue}
                            disabled={matchedTracks.length === 0}
                        >
                            <Icon name="queue-add" size={16} />
                            <span>{$_('smartPlaylists.queue', { default: 'Queue' })}</span>
                        </button>
                        <button
                            class="btn-secondary"
                            on:click={handleSaveAsStaticPlaylist}
                            disabled={matchedTracks.length === 0 || savingStatic}
                            title={$_('smartPlaylists.saveStaticHint', { default: 'Create a regular playlist from the current matching tracks' })}
                        >
                            <Icon name="playlist" size={16} />
                            <span>{savingStatic ? $_('smartPlaylists.saving', { default: 'Saving...' }) : $_('smartPlaylists.saveAsPlaylist', { default: 'Save as Playlist' })}</span>
                        </button>
                        {#if downloadableTracks.length > 0 && !$appSettings.offlineMode}
                            <button
                                class="btn-secondary"
                                on:click={handleDownloadUncached}
                                disabled={downloadingUncached}
                                title={$_('smartPlaylists.downloadHint', { default: 'Download uncached streaming tracks for offline playback' })}
                            >
                                <Icon name="download" size={16} />
                                <span>{$_('smartPlaylists.downloadCount', { values: { count: downloadableTracks.length }, default: `Download (${downloadableTracks.length})` })}</span>
                            </button>
                        {/if}
                        {#if playlist.sortBy === 'random' && !playlist.builtin}
                            <button
                                class="btn-secondary"
                                on:click={handleReshuffle}
                                disabled={matchedTracks.length === 0}
                                title={$_('smartPlaylists.reshuffleHint', { default: 'Generate a new shuffle order' })}
                            >
                                <Icon name="shuffle" size={16} />
                                <span>{$_('smartPlaylists.reshuffle', { default: 'Reshuffle' })}</span>
                            </button>
                        {/if}
                        <button
                            class="btn-secondary"
                            on:click={handleDuplicate}
                            title={playlist.builtin ? $_('smartPlaylists.customizeHint', { default: 'Customize as an editable smart playlist copy' }) : $_('smartPlaylists.duplicateHint', { default: 'Duplicate this smart playlist' })}
                        >
                            <Icon name="copy" size={16} />
                            <span>{playlist.builtin ? $_('smartPlaylists.customize', { default: 'Customize' }) : $_('smartPlaylists.duplicate', { default: 'Duplicate' })}</span>
                        </button>
                        {#if !playlist.builtin}
                            <button class="btn-secondary" on:click={() => (editOpen = true)}>
                                <Icon name="edit" size={16} />
                                <span>{$_('smartPlaylists.editRules', { default: 'Edit Rules' })}</span>
                            </button>
                            <button class="btn-secondary danger" on:click={handleDelete}>
                                <Icon name="trash" size={16} />
                                <span>{$_('smartPlaylists.delete', { default: 'Delete' })}</span>
                            </button>
                        {/if}
                    {/if}
                </div>
            </div>
        </header>

        {#if uncachedInOfflineCount > 0}
            <div class="offline-banner">
                <Icon name="wifi-off" size={14} />
                <span>
                    {$_('smartPlaylists.offlineBanner', {
                        values: { count: uncachedInOfflineCount },
                        default: `Offline Mode active — ${uncachedInOfflineCount} streaming track${uncachedInOfflineCount === 1 ? '' : 's'} in this playlist ${uncachedInOfflineCount === 1 ? 'is' : 'are'} not cached locally.`,
                    })}
                </span>
            </div>
        {/if}

        <div class="track-wrap">
            <TrackList
                tracks={matchedTracks}
                showAlbum={true}
                sortKey={`smart-playlist:${smartPlaylistId}`}
                persistSort={false}
                externalScroll={true}
            />
        </div>

        <SmartPlaylistModal
            open={editOpen}
            editing={playlist}
            on:close={() => (editOpen = false)}
        />
    {/if}
</div>

<style>
    .smart-detail {
        display: flex;
        flex-direction: column;
        height: 100%;
        overflow-y: auto;
        overflow-x: hidden;
        -webkit-overflow-scrolling: touch;
        overscroll-behavior-y: contain;
        position: relative;
    }

    .not-found {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        height: 100%;
        gap: var(--spacing-md);
        color: var(--text-secondary);
        padding: var(--spacing-xl);
        text-align: center;
    }

    .sticky-top-bar {
        position: sticky;
        top: 0;
        z-index: var(--z-sticky, 100);
        display: flex;
        align-items: center;
        justify-content: space-between;
        height: 56px;
        margin-bottom: -56px;
        padding: 0 var(--spacing-sm);
        background: transparent;
        border-bottom: 1px solid transparent;
        transition: background-color 0.22s ease, border-color 0.22s ease;
        flex-shrink: 0;
    }

    .sticky-top-bar.scrolled {
        background: color-mix(in srgb, var(--bg-base) 90%, transparent);
        backdrop-filter: blur(18px);
        -webkit-backdrop-filter: blur(18px);
        border-bottom-color: var(--border-subtle, var(--border-color));
    }

    :global(html.platform-android) .sticky-top-bar.scrolled {
        background: color-mix(in srgb, var(--bg-base) 96%, transparent);
        backdrop-filter: none;
        -webkit-backdrop-filter: none;
    }

    .sticky-left,
    .sticky-right {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
    }

    .sticky-left {
        min-width: 0;
        flex: 1;
    }

    .top-bar-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        background: color-mix(in srgb, var(--bg-elevated) 72%, transparent);
        color: var(--text-primary);
        display: flex;
        align-items: center;
        justify-content: center;
        border: none;
        cursor: pointer;
        flex-shrink: 0;
        transition: background-color var(--transition-fast);
    }

    .sticky-top-bar.scrolled .top-bar-btn {
        background: transparent;
    }

    .top-bar-btn:hover {
        background: var(--surface-subtle-hover);
    }

    .sticky-title {
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        opacity: 0;
        transition: opacity 0.2s ease;
        padding: 0 var(--spacing-xs);
    }

    .sticky-title.revealed {
        opacity: 1;
    }

    .sticky-play-btn {
        width: 40px;
        height: 40px;
        min-width: 40px;
        min-height: 40px;
        border-radius: var(--radius-full);
        background: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
        display: flex;
        align-items: center;
        justify-content: center;
        border: none;
        cursor: pointer;
        flex-shrink: 0;
        opacity: 0;
        pointer-events: none;
        transition: opacity 0.2s ease, transform var(--transition-fast);
    }

    .sticky-play-btn.revealed {
        opacity: 1;
        pointer-events: auto;
    }

    .sticky-play-btn:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    .hero-header {
        display: flex;
        gap: var(--spacing-lg);
        padding: calc(56px + var(--spacing-md)) var(--spacing-lg) var(--spacing-lg);
        background: linear-gradient(
            180deg,
            var(--bg-surface) 0%,
            var(--bg-base) 100%
        );
        position: relative;
        flex-shrink: 0;
    }

    .hero-cover {
        width: 232px;
        height: 232px;
        border-radius: var(--radius-sm);
        background: linear-gradient(
            135deg,
            var(--bg-highlight) 0%,
            var(--bg-surface) 100%
        );
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
        box-shadow: var(--shadow-lg);
        overflow: hidden;
    }

    .cover-image {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .hero-info {
        display: flex;
        flex-direction: column;
        justify-content: flex-end;
        align-items: flex-start;
        min-width: 0;
        flex: 1;
    }

    .hero-type {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        text-transform: uppercase;
        letter-spacing: 0.04em;
        color: var(--accent-primary);
    }

    .hero-title {
        font-size: 3rem;
        font-weight: var(--font-weight-bold);
        line-height: 1.1;
        margin: var(--spacing-sm) 0;
        color: var(--text-primary);
        word-break: break-word;
    }

    .hero-desc {
        margin: 0 0 var(--spacing-sm);
        font-size: var(--font-size-base);
        color: var(--text-secondary);
    }

    .hero-meta {
        display: flex;
        flex-direction: row;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--spacing-sm);
        font-size: var(--font-size-base);
        color: var(--text-secondary);
        margin-bottom: var(--spacing-sm);
    }

    .separator {
        color: var(--text-subdued);
    }

    .rule-pills {
        display: flex;
        flex-wrap: wrap;
        gap: var(--spacing-xs);
        margin-bottom: var(--spacing-lg);
    }

    .rule-pill {
        padding: 3px var(--spacing-sm);
        border-radius: var(--radius-full);
        background: var(--bg-elevated);
        border: 1px solid var(--border-subtle, var(--border-color));
        color: var(--text-secondary);
        font-size: var(--font-size-xs);
        font-family: var(--font-mono);
    }

    .hero-actions {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        flex-wrap: wrap;
    }

    .play-all-btn {
        font-size: var(--font-size-md);
        padding: var(--spacing-sm) var(--spacing-xl);
    }

    .hero-actions :global(.btn-primary:disabled),
    .hero-actions :global(.btn-secondary:disabled) {
        opacity: 0.45;
        cursor: not-allowed;
        transform: none;
    }

    .hero-actions :global(.btn-secondary.danger:hover:not(:disabled)) {
        border-color: var(--error-color);
        color: var(--error-color);
    }

    .offline-banner {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        margin: 0 var(--spacing-lg) var(--spacing-md);
        padding: var(--spacing-sm) var(--spacing-md);
        border-radius: var(--radius-md);
        background: var(--bg-elevated);
        border: 1px solid var(--border-subtle, var(--border-color));
        color: var(--text-secondary);
        font-size: var(--font-size-sm);
        flex-shrink: 0;
    }

    .track-wrap {
        flex: 1 0 auto;
    }

    /* ── Mobile ── */
    :global(html.layout-mobile) .hero-header {
        flex-direction: column;
        align-items: stretch;
        text-align: left;
        padding: calc(56px + var(--spacing-xs)) var(--spacing-md) var(--spacing-sm);
        gap: var(--spacing-md);
    }

    :global(html.layout-mobile) .hero-cover {
        width: 180px;
        height: 180px;
        align-self: center;
        box-shadow: var(--shadow-lg);
    }

    :global(html.layout-mobile) .hero-info {
        align-items: flex-start;
        width: 100%;
    }

    :global(html.layout-mobile) .hero-title {
        font-size: 1.375rem;
        line-height: 1.2;
    }

    :global(html.layout-mobile) .hero-meta {
        margin-bottom: var(--spacing-xs);
    }

    :global(html.layout-mobile) .rule-pills {
        margin-bottom: var(--spacing-sm);
    }

    :global(html.layout-mobile) .hero-actions {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-sm);
        width: 100%;
        flex-wrap: nowrap;
    }

    .mobile-action-left {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        min-width: 0;
        flex-wrap: wrap;
    }

    .mobile-icon-action {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        background: transparent;
        border: none;
        color: var(--text-secondary);
        cursor: pointer;
        -webkit-tap-highlight-color: transparent;
        transition: background-color var(--transition-fast), color var(--transition-fast);
    }

    .mobile-icon-action:disabled {
        opacity: 0.4;
        cursor: not-allowed;
    }

    .mobile-icon-action:active:not(:disabled) {
        background: var(--surface-subtle-hover);
        color: var(--text-primary);
    }

    .mobile-icon-action.danger:hover:not(:disabled),
    .mobile-icon-action.danger:active:not(:disabled) {
        color: var(--error-color);
    }

    .mobile-fab-play {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 48px;
        height: 48px;
        min-width: 48px;
        min-height: 48px;
        border-radius: var(--radius-full);
        background: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
        border: none;
        cursor: pointer;
        box-shadow: var(--shadow-md);
        flex-shrink: 0;
        transition: transform var(--transition-fast);
    }

    .mobile-fab-play:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    .mobile-fab-play:active:not(:disabled) {
        transform: scale(0.95);
    }

    :global(html.layout-mobile) .offline-banner {
        margin: 0 var(--spacing-md) var(--spacing-sm);
    }

    :global(html.layout-mobile) .track-wrap {
        padding-bottom: var(--bottom-chrome-inset, 84px);
    }

    :global(html.layout-mobile) .sticky-play-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }
</style>
