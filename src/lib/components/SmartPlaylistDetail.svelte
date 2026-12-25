<script lang="ts">
    import { tracks, loadPlaylists } from '$lib/stores/library';
    import { likedTrackIds } from '$lib/stores/liked';
    import { smartPlaylists, evaluateSmartPlaylist, isTrackOfflineReady } from '$lib/stores/smartPlaylists';
    import { playTracks, addToQueue } from '$lib/stores/player';
    import { appSettings } from '$lib/stores/settings';
    import { goToPlaylists, goToPlaylistDetail } from '$lib/stores/view';
    import { confirm, prompt } from '$lib/stores/dialogs';
    import { addToast } from '$lib/stores/toast';
    import { createPlaylist } from '$lib/api/tauri';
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

    $: playlist = $smartPlaylists.find((p) => p.id === smartPlaylistId) ?? null;
    $: matchedTracks = playlist ? evaluateSmartPlaylist(playlist, $tracks, $likedTrackIds) : [];
    $: downloadableTracks = matchedTracks.filter((t) => canDownload(t));
    $: uncachedInOfflineCount = $appSettings.offlineMode
        ? matchedTracks.filter((t) => !isTrackOfflineReady(t)).length
        : 0;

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
        const targetName = await prompt('Enter a name for the static playlist:', {
            title: 'Save as Static Playlist',
            initialValue: playlist.name,
            confirmLabel: 'Create Playlist',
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
            addToast('Failed to create static playlist', 'error');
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
        addToast(`Added ${matchedTracks.length} tracks to queue`, 'success');
    }

    async function handleDelete() {
        if (!playlist || playlist.builtin) return;
        const ok = await confirm(`Delete smart playlist "${playlist.name}"?`, {
            title: 'Delete Smart Playlist',
            confirmLabel: 'Delete',
            danger: true,
        });
        if (!ok) return;
        smartPlaylists.remove(playlist.id);
        goToPlaylists();
    }
</script>

<div class="smart-detail">
    {#if !playlist}
        <div class="not-found">
            <p>Smart playlist not found.</p>
            <button class="action-btn" on:click={goToPlaylists}>Back to Playlists</button>
        </div>
    {:else}
        <div class="detail-hero">
            <button class="back-btn" on:click={goToPlaylists}>
                <Icon name="arrow-left" size={15} />
                <span>Playlists</span>
            </button>

            <div class="hero-main">
                <div class="hero-cover">
                    <img
                        src={generatePlaylistCover(playlist.name, { seed: playlist.id, size: 512 })}
                        alt={playlist.name}
                    />
                </div>
                <div class="hero-meta">
                    <span class="badge">SMART PLAYLIST · {playlist.matchMode === 'all' ? 'MATCH ALL' : 'MATCH ANY'}</span>
                    <h1>{playlist.name}</h1>
                    {#if playlist.description}
                        <p class="desc">{playlist.description}</p>
                    {/if}
                    <div class="rule-pills">
                        {#if playlist.rules.length === 0}
                            <span class="rule-pill">All Library Tracks</span>
                        {:else}
                            {#each playlist.rules as r (r.id)}
                                <span class="rule-pill">
                                    {r.field} {r.operator.replace('_', ' ')} {r.value}
                                </span>
                            {/each}
                        {/if}
                        {#if playlist.limit}
                            <span class="rule-pill">Limit: {playlist.limit}</span>
                        {/if}
                    </div>
                </div>
            </div>

            <div class="hero-actions">
                <button class="action-btn primary" on:click={() => handlePlay(false)} disabled={matchedTracks.length === 0}>
                    <Icon name="play" size={15} />
                    <span>Play ({matchedTracks.length})</span>
                </button>
                <button class="action-btn" on:click={() => handlePlay(true)} disabled={matchedTracks.length === 0}>
                    <Icon name="shuffle" size={15} />
                    <span>Shuffle</span>
                </button>
                <button class="action-btn" on:click={handleQueue} disabled={matchedTracks.length === 0}>
                    <Icon name="queue-add" size={15} />
                    <span>Queue</span>
                </button>
                <button
                    class="action-btn"
                    on:click={handleSaveAsStaticPlaylist}
                    disabled={matchedTracks.length === 0 || savingStatic}
                    title="Create a regular playlist from the current matching tracks"
                >
                    <Icon name="playlist" size={14} />
                    <span>{savingStatic ? 'Saving...' : 'Save as Playlist'}</span>
                </button>
                {#if downloadableTracks.length > 0 && !$appSettings.offlineMode}
                    <button
                        class="action-btn"
                        on:click={handleDownloadUncached}
                        disabled={downloadingUncached}
                        title="Download uncached streaming tracks for offline playback"
                    >
                        <Icon name="download" size={14} />
                        <span>Download ({downloadableTracks.length})</span>
                    </button>
                {/if}
                {#if !playlist.builtin}
                    <button class="action-btn" on:click={() => (editOpen = true)}>
                        <Icon name="edit" size={14} />
                        <span>Edit Rules</span>
                    </button>
                    <button class="action-btn danger" on:click={handleDelete}>
                        <Icon name="trash" size={14} />
                        <span>Delete</span>
                    </button>
                {/if}
            </div>
        </div>

        {#if uncachedInOfflineCount > 0}
            <div class="offline-banner">
                <Icon name="wifi-off" size={14} />
                <span>
                    Offline Mode active — {uncachedInOfflineCount} streaming track{uncachedInOfflineCount === 1 ? '' : 's'} in this playlist {uncachedInOfflineCount === 1 ? 'is' : 'are'} not cached locally.
                </span>
            </div>
        {/if}

        <div class="track-wrap">
            <TrackList tracks={matchedTracks} showAlbum={true} sortKey={`smart-playlist:${smartPlaylistId}`} persistSort={false} />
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
        min-height: 0;
        padding: 16px 24px 24px;
        gap: 18px;
        overflow-y: auto;
    }

    .detail-hero {
        display: flex;
        flex-direction: column;
        gap: 14px;
        padding: 18px;
        border-radius: 14px;
        background: linear-gradient(135deg, var(--accent-subtle), var(--bg-elevated));
        border: 1px solid var(--border-color);
    }

    .back-btn {
        align-self: flex-start;
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 5px 10px;
        border-radius: 8px;
        border: 1px solid var(--border-color);
        background: transparent;
        color: var(--text-secondary);
        font-size: 0.82rem;
        cursor: pointer;
    }

    .hero-main {
        display: flex;
        align-items: center;
        gap: 16px;
        flex-wrap: wrap;
    }

    .hero-cover {
        width: 144px;
        height: 144px;
        border-radius: var(--radius-md, 12px);
        overflow: hidden;
        box-shadow: var(--shadow-lg);
        flex-shrink: 0;
        background: var(--bg-surface);
    }
    .hero-cover img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }
    :global(html.layout-mobile) .hero-cover {
        width: 108px;
        height: 108px;
    }

    .hero-meta {
        flex: 1;
        min-width: 200px;
    }

    .badge {
        font-size: 0.7rem;
        font-weight: 700;
        letter-spacing: 0.08em;
        color: var(--accent-primary);
    }

    .hero-meta h1 {
        margin: 4px 0 4px;
        font-size: 1.55rem;
        color: var(--text-primary);
    }

    .desc {
        margin: 0 0 8px;
        font-size: 0.86rem;
        color: var(--text-secondary);
    }

    .rule-pills {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
    }

    .rule-pill {
        padding: 3px 9px;
        border-radius: 999px;
        background: var(--bg-surface);
        color: var(--text-secondary);
        font-size: 0.75rem;
        font-family: monospace;
    }

    .offline-banner {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 9px 14px;
        border-radius: 10px;
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        font-size: 0.82rem;
    }

    .hero-actions {
        display: flex;
        align-items: center;
        gap: 8px;
        flex-wrap: wrap;
    }

    .action-btn {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 8px 15px;
        border-radius: 999px;
        border: 1px solid var(--border-color);
        background: var(--bg-surface);
        color: var(--text-primary);
        font-size: 0.84rem;
        font-weight: 600;
        cursor: pointer;
    }

    .action-btn.primary {
        background: var(--accent-primary);
        border-color: transparent;
        color: var(--text-on-accent, #ffffff);
    }

    .action-btn.danger:hover {
        border-color: #f87171;
        color: #f87171;
    }

    .action-btn:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    .track-wrap {
        flex: 1;
        min-height: 0;
    }

    .not-found {
        padding: 40px;
        text-align: center;
        color: var(--text-secondary);
    }

    @media (max-width: 768px) {
        .smart-detail {
            padding: 12px 14px 96px;
        }
    }
</style>
