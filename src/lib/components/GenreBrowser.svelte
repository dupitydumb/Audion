<script lang="ts">
    import { _ } from 'svelte-i18n';
    import { tracks } from '$lib/stores/library';
    import { playTracks, addToQueue } from '$lib/stores/player';
    import { extractTrackYear } from '$lib/stores/smartPlaylists';
    import { getTrackGenre } from '$lib/utils/metadata';
    import { addToast } from '$lib/stores/toast';
    import { contextMenu } from '$lib/stores/ui';
    import { generatePlaylistCover } from '$lib/utils/playlistCover';
    import MediaCard from './MediaCard.svelte';
    import TrackList from './track-list/TrackList.svelte';
    import Icon from '$lib/components/Icon.svelte';
    import EmptyState from './EmptyState.svelte';
    import type { Track } from '$lib/api/tauri';

    type BrowseMode = 'genres' | 'years';
    let mode: BrowseMode = 'genres';
    let selectedBucket: string | null = null;
    let searchText = '';

    interface Bucket {
        key: string;
        label: string;
        tracks: Track[];
    }

    $: genreBuckets = mode !== 'genres' ? [] : (() => {
        const map = new Map<string, Track[]>();
        for (const t of $tracks) {
            const raw = (getTrackGenre(t) || '').trim();
            if (!raw) {
                const list = map.get('Unknown Genre') ?? [];
                list.push(t);
                map.set('Unknown Genre', list);
                continue;
            }
            const parts = raw.split(/[;,/|]/).map((s) => s.trim()).filter(Boolean);
            for (const g of parts.length > 0 ? parts : ['Unknown Genre']) {
                const list = map.get(g) ?? [];
                list.push(t);
                map.set(g, list);
            }
        }
        return Array.from(map.entries())
            .map(([key, list]): Bucket => ({ key, label: key, tracks: list }))
            .sort((a, b) => b.tracks.length - a.tracks.length || a.label.localeCompare(b.label));
    })();

    $: yearBuckets = mode !== 'years' ? [] : (() => {
        const map = new Map<string, Track[]>();
        for (const t of $tracks) {
            const y = extractTrackYear(t);
            const key = y ? String(y) : 'Unknown Year';
            const list = map.get(key) ?? [];
            list.push(t);
            map.set(key, list);
        }
        return Array.from(map.entries())
            .map(([key, list]): Bucket => ({ key, label: key, tracks: list }))
            .sort((a, b) => {
                if (a.key === 'Unknown Year') return 1;
                if (b.key === 'Unknown Year') return -1;
                return Number(b.key) - Number(a.key);
            });
    })();

    $: activeBuckets = (mode === 'genres' ? genreBuckets : yearBuckets).filter(
        (b) => !searchText.trim() || b.label.toLowerCase().includes(searchText.trim().toLowerCase()),
    );

    $: currentBucket = selectedBucket
        ? (mode === 'genres' ? genreBuckets : yearBuckets).find((b) => b.key === selectedBucket) ?? null
        : null;

    function switchMode(next: BrowseMode) {
        mode = next;
        selectedBucket = null;
        searchText = '';
    }

    function playBucket(bucket: Bucket, shuffle = false) {
        if (bucket.tracks.length === 0) return;
        const list = shuffle ? [...bucket.tracks].sort(() => Math.random() - 0.5) : bucket.tracks;
        playTracks(list, 0, {
            type: 'library',
            displayName: bucket.label,
        });
    }

    function queueBucket(bucket: Bucket) {
        if (bucket.tracks.length === 0) return;
        addToQueue(bucket.tracks);
        addToast(`Added ${bucket.tracks.length} tracks from ${bucket.label} to queue`, 'success');
    }

    function handleBucketContextMenu(bucket: Bucket, e: MouseEvent) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: [
                {
                    label: $_('common.play', { default: 'Play' }),
                    icon: 'play',
                    action: () => playBucket(bucket, false),
                },
                {
                    label: $_('common.shuffle', { default: 'Shuffle' }),
                    icon: 'shuffle',
                    action: () => playBucket(bucket, true),
                },
                {
                    label: $_('common.addToQueue', { default: 'Add to Queue' }),
                    icon: 'queue-add',
                    action: () => queueBucket(bucket),
                },
            ],
        });
    }
</script>

<div class="genre-browser">
    <div class="browser-header">
        <div class="header-left">
            {#if currentBucket}
                <button class="back-btn" on:click={() => (selectedBucket = null)} aria-label="Back">
                    <Icon name="arrow-left" size={16} />
                    <span>All {mode === 'genres' ? 'Genres' : 'Years'}</span>
                </button>
                <img
                    class="detail-cover"
                    src={generatePlaylistCover(currentBucket.label, { seed: `${mode}:${currentBucket.key}`, size: 256 })}
                    alt={currentBucket.label}
                />
                <div class="detail-title-wrap">
                    <h1>{currentBucket.label}</h1>
                    <span class="subtitle">
                        {currentBucket.tracks.length}
                        {currentBucket.tracks.length === 1 ? $_('common.song', { default: 'song' }) : $_('common.songs', { default: 'songs' })}
                    </span>
                </div>
            {:else}
                <h1>Genres & Years</h1>
                <div class="mode-pills" role="tablist">
                    <button
                        class="mode-pill"
                        class:active={mode === 'genres'}
                        on:click={() => switchMode('genres')}
                        role="tab"
                        aria-selected={mode === 'genres'}
                    >
                        <Icon name="tag" size={14} />
                        <span>{mode === 'genres' ? `Genres (${genreBuckets.length})` : 'Genres'}</span>
                    </button>
                    <button
                        class="mode-pill"
                        class:active={mode === 'years'}
                        on:click={() => switchMode('years')}
                        role="tab"
                        aria-selected={mode === 'years'}
                    >
                        <Icon name="clock" size={14} />
                        <span>{mode === 'years' ? `Years (${yearBuckets.length})` : 'Years'}</span>
                    </button>
                </div>
            {/if}
        </div>

        <div class="header-actions">
            {#if currentBucket}
                <button class="action-btn primary" on:click={() => playBucket(currentBucket, false)}>
                    <Icon name="play" size={14} />
                    <span>Play</span>
                </button>
                <button class="action-btn" on:click={() => playBucket(currentBucket, true)}>
                    <Icon name="shuffle" size={14} />
                    <span>Shuffle</span>
                </button>
                <button class="action-btn" on:click={() => queueBucket(currentBucket)}>
                    <Icon name="queue-add" size={14} />
                    <span>Queue</span>
                </button>
            {:else}
                <div class="search-box">
                    <Icon name="search" size={14} />
                    <input
                        type="text"
                        placeholder={mode === 'genres' ? 'Search genres...' : 'Search years...'}
                        bind:value={searchText}
                        spellcheck="false"
                    />
                </div>
            {/if}
        </div>
    </div>

    {#if $tracks.length === 0}
        <EmptyState
            icon="tag"
            title="No tracks in library"
            description="Scan your music folders to browse tracks by genre and release year."
        />
    {:else if currentBucket}
        <div class="track-wrap">
            <TrackList tracks={currentBucket.tracks} showAlbum={true} sortKey={`genre:${mode}:${currentBucket.key}`} />
        </div>
    {:else}
        <div class="bucket-grid">
            {#each activeBuckets as bucket (bucket.key)}
                <!-- svelte-ignore a11y_no_static_element_interactions -->
                <div
                    class="bucket-card-slot"
                    on:contextmenu={(e) => handleBucketContextMenu(bucket, e)}
                >
                    <MediaCard
                        playTooltip={`Play ${bucket.label}`}
                        resumeTooltip={`Resume ${bucket.label}`}
                        pauseTooltip={$_('common.pause', { default: 'Pause' })}
                        ariaLabel={bucket.label}
                        primaryText={bucket.label}
                        secondaryText={`${bucket.tracks.length} ${bucket.tracks.length === 1 ? $_('common.song', { default: 'song' }) : $_('common.songs', { default: 'songs' })}`}
                        on:click={() => (selectedBucket = bucket.key)}
                        on:play={() => playBucket(bucket, false)}
                    >
                        <svelte:fragment slot="cover">
                            <img
                                src={generatePlaylistCover(bucket.label, { seed: `${mode}:${bucket.key}`, size: 512 })}
                                alt={bucket.label}
                                loading="lazy"
                                decoding="async"
                            />
                        </svelte:fragment>
                    </MediaCard>
                </div>
            {/each}
        </div>
    {/if}
</div>

<style>
    .genre-browser {
        display: flex;
        flex-direction: column;
        height: 100%;
        min-height: 0;
        padding: 16px 24px 24px;
        gap: 18px;
        overflow-y: auto;
        overflow-x: hidden;
    }

    .browser-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        flex-wrap: wrap;
        flex-shrink: 0;
    }

    .header-left {
        display: flex;
        align-items: center;
        gap: 12px;
        flex-wrap: wrap;
    }

    .header-left h1 {
        margin: 0;
        font-size: 1.6rem;
        font-weight: 700;
        color: var(--text-primary);
    }

    .detail-cover {
        width: 56px;
        height: 56px;
        border-radius: var(--radius-sm, 8px);
        object-fit: cover;
        box-shadow: var(--shadow-md);
        flex-shrink: 0;
    }

    .detail-title-wrap {
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .subtitle {
        font-size: 0.85rem;
        color: var(--text-secondary);
    }

    .mode-pills {
        display: inline-flex;
        gap: 6px;
        padding: 4px;
        border-radius: 999px;
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
    }

    .mode-pill {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 6px 12px;
        border-radius: 999px;
        border: none;
        background: transparent;
        color: var(--text-secondary);
        font-size: 0.82rem;
        font-weight: 600;
        cursor: pointer;
    }

    .mode-pill.active {
        background: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
    }

    .back-btn {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 6px 10px;
        border-radius: 8px;
        border: 1px solid var(--border-color);
        background: var(--bg-surface);
        color: var(--text-primary);
        font-size: 0.82rem;
        cursor: pointer;
    }

    .header-actions {
        display: flex;
        align-items: center;
        gap: 8px;
        flex-wrap: wrap;
    }

    .search-box {
        display: flex;
        align-items: center;
        gap: 6px;
        padding: 6px 10px;
        border-radius: 8px;
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
    }

    .search-box input {
        background: transparent;
        border: none;
        outline: none;
        color: var(--text-primary);
        font-size: 0.85rem;
        width: 150px;
    }

    .action-btn {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 7px 14px;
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

    .bucket-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
        gap: 24px;
    }

    .bucket-card-slot {
        min-width: 0;
        content-visibility: auto;
        contain-intrinsic-size: 180px 260px;
    }

    .track-wrap {
        flex: 1;
        min-height: 0;
    }

    :global(html.layout-mobile) .bucket-grid {
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 12px;
    }

    :global(html.layout-mobile) .bucket-card-slot {
        contain-intrinsic-size: 150px 210px;
    }

    @media (max-width: 768px) {
        .genre-browser {
            padding: 12px 14px 96px;
        }
        .bucket-grid {
            grid-template-columns: repeat(2, minmax(0, 1fr));
            gap: 12px;
        }
    }
</style>
