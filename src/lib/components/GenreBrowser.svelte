<script lang="ts">
    import { tracks } from '$lib/stores/library';
    import { playTracks, addToQueue } from '$lib/stores/player';
    import { extractTrackYear } from '$lib/stores/smartPlaylists';
    import { addToast } from '$lib/stores/toast';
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
        color: string;
    }

    function bucketColor(label: string): string {
        let h = 0;
        for (let i = 0; i < label.length; i++) h = (h << 5) - h + label.charCodeAt(i);
        return `hsl(${Math.abs(h) % 360} 42% 28%)`;
    }

    $: genreBuckets = (() => {
        const map = new Map<string, Track[]>();
        for (const t of $tracks) {
            const raw = (t.genre || '').trim();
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
            .map(([key, list]): Bucket => ({ key, label: key, tracks: list, color: bucketColor(key) }))
            .sort((a, b) => b.tracks.length - a.tracks.length || a.label.localeCompare(b.label));
    })();

    $: yearBuckets = (() => {
        const map = new Map<string, Track[]>();
        for (const t of $tracks) {
            const y = extractTrackYear(t);
            const key = y ? String(y) : 'Unknown Year';
            const list = map.get(key) ?? [];
            list.push(t);
            map.set(key, list);
        }
        return Array.from(map.entries())
            .map(([key, list]): Bucket => ({ key, label: key, tracks: list, color: bucketColor(key) }))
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
</script>

<div class="genre-browser">
    <div class="browser-header">
        <div class="header-left">
            {#if currentBucket}
                <button class="back-btn" on:click={() => (selectedBucket = null)} aria-label="Back">
                    <Icon name="arrow-left" size={16} />
                    <span>All {mode === 'genres' ? 'Genres' : 'Years'}</span>
                </button>
                <h1>{currentBucket.label}</h1>
                <span class="subtitle">{currentBucket.tracks.length} track{currentBucket.tracks.length === 1 ? '' : 's'}</span>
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
                        <span>Genres ({genreBuckets.length})</span>
                    </button>
                    <button
                        class="mode-pill"
                        class:active={mode === 'years'}
                        on:click={() => switchMode('years')}
                        role="tab"
                        aria-selected={mode === 'years'}
                    >
                        <Icon name="clock" size={14} />
                        <span>Years ({yearBuckets.length})</span>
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
            <TrackList tracks={currentBucket.tracks} showAlbum={true} />
        </div>
    {:else}
        <div class="bucket-grid">
            {#each activeBuckets as bucket (bucket.key)}
                <div
                    class="bucket-card"
                    style="--bucket-bg: {bucket.color}"
                    role="button"
                    tabindex="0"
                    on:click={() => (selectedBucket = bucket.key)}
                    on:keydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); selectedBucket = bucket.key; } }}
                >
                    <div class="bucket-body">
                        <span class="bucket-title">{bucket.label}</span>
                        <span class="bucket-count">{bucket.tracks.length} track{bucket.tracks.length === 1 ? '' : 's'}</span>
                    </div>
                    <button
                        class="bucket-play"
                        title="Play {bucket.label}"
                        on:click|stopPropagation={() => playBucket(bucket, false)}
                    >
                        <Icon name="play" size={15} />
                    </button>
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
    }

    .browser-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        flex-wrap: wrap;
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

    .subtitle {
        font-size: 0.85rem;
        color: var(--text-secondary);
    }

    .mode-pills {
        display: inline-flex;
        gap: 6px;
        padding: 4px;
        border-radius: 999px;
        background: var(--bg-surface, rgba(255, 255, 255, 0.05));
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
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
        background: var(--accent-primary, #1db954);
        color: #000;
    }

    .back-btn {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 6px 10px;
        border-radius: 8px;
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.1));
        background: var(--bg-surface, rgba(255, 255, 255, 0.05));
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
        background: var(--bg-surface, rgba(255, 255, 255, 0.05));
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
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
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.1));
        background: var(--bg-surface, rgba(255, 255, 255, 0.06));
        color: var(--text-primary);
        font-size: 0.84rem;
        font-weight: 600;
        cursor: pointer;
    }

    .action-btn.primary {
        background: var(--accent-primary, #1db954);
        border-color: transparent;
        color: #000;
    }

    .bucket-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(185px, 1fr));
        gap: 12px;
    }

    .bucket-card {
        position: relative;
        display: flex;
        align-items: flex-end;
        justify-content: space-between;
        min-height: 92px;
        padding: 14px 16px;
        border-radius: 12px;
        background: linear-gradient(135deg, var(--bucket-bg), rgba(18, 18, 22, 0.92));
        border: 1px solid rgba(255, 255, 255, 0.08);
        cursor: pointer;
        transition: transform 0.15s ease, border-color 0.15s ease;
    }

    .bucket-card:hover {
        transform: translateY(-2px);
        border-color: rgba(255, 255, 255, 0.25);
    }

    .bucket-body {
        display: flex;
        flex-direction: column;
        gap: 4px;
        min-width: 0;
    }

    .bucket-title {
        font-size: 1rem;
        font-weight: 700;
        color: #fff;
        word-break: break-word;
    }

    .bucket-count {
        font-size: 0.78rem;
        color: rgba(255, 255, 255, 0.75);
    }

    .bucket-play {
        width: 34px;
        height: 34px;
        border-radius: 50%;
        border: none;
        background: rgba(0, 0, 0, 0.45);
        color: #fff;
        display: flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        flex-shrink: 0;
    }

    .bucket-play:hover {
        background: var(--accent-primary, #1db954);
        color: #000;
    }

    .track-wrap {
        flex: 1;
        min-height: 0;
    }

    @media (max-width: 768px) {
        .genre-browser {
            padding: 12px 14px 96px;
        }
        .bucket-grid {
            grid-template-columns: repeat(2, 1fr);
        }
    }
</style>
