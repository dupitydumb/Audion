<script lang="ts">
    import { onMount } from 'svelte';
    import {
        radioFavorites,
        fetchTopRadioStations,
        searchRadioStations,
        radioStationToTrack,
        getRadioStationCompatibility,
        sortStationsByCompatibility,
        type RadioStation,
    } from '$lib/stores/radio';
    import { playTracks, currentTrack, isPlaying, togglePlay } from '$lib/stores/player';
    import { addToast } from '$lib/stores/toast';
    import Icon from '$lib/components/Icon.svelte';

    let tab: 'discover' | 'favorites' = 'discover';
    let stations: RadioStation[] = [];
    let loading = false;
    let errorMsg = '';
    let searchQuery = '';
    let activeTag = '';

    const QUICK_TAGS = ['lofi', 'jazz', 'classical', 'electronic', 'rock', 'chill', 'indie', 'pop', 'news', 'ambient'];

    onMount(() => {
        loadTop();
    });

    async function loadTop() {
        loading = true;
        errorMsg = '';
        activeTag = '';
        try {
            stations = sortStationsByCompatibility(await fetchTopRadioStations(40));
        } catch (err) {
            errorMsg = err instanceof Error ? err.message : 'Failed to load radio stations';
        } finally {
            loading = false;
        }
    }

    async function handleSearch() {
        const q = searchQuery.trim();
        if (!q && !activeTag) {
            await loadTop();
            return;
        }
        loading = true;
        errorMsg = '';
        try {
            stations = sortStationsByCompatibility(await searchRadioStations({
                name: q || undefined,
                tag: activeTag || undefined,
                limit: 40,
            }));
        } catch (err) {
            errorMsg = err instanceof Error ? err.message : 'Search failed';
        } finally {
            loading = false;
        }
    }

    function selectTag(tag: string) {
        activeTag = activeTag === tag ? '' : tag;
        tab = 'discover';
        handleSearch();
    }

    function playStation(station: RadioStation) {
        const compat = getRadioStationCompatibility(station);
        if (!compat.compatible && compat.reason) {
            addToast(compat.reason, 'info', 4000);
        }
        const track = radioStationToTrack(station);
        if ($currentTrack?.external_id === track.external_id) {
            togglePlay();
            return;
        }
        playTracks([track], 0, {
            type: 'library',
            displayName: station.name || 'Internet Radio',
        });
    }

    function handleToggleFav(station: RadioStation) {
        const added = radioFavorites.toggle(station);
        addToast(added ? `Saved "${station.name}" to Radio Favorites` : `Removed "${station.name}"`, 'info', 2200);
    }

    $: displayedStations = tab === 'favorites' ? $radioFavorites : stations;
    $: favSet = new Set($radioFavorites.map((s) => s.stationuuid));
</script>

<div class="radio-browser">
    <div class="radio-header">
        <div class="header-left">
            <div class="title-row">
                <Icon name="radio" size={24} />
                <h1>Internet Radio</h1>
            </div>
            <div class="tab-pills">
                <button class="pill" class:active={tab === 'discover'} on:click={() => (tab = 'discover')}>
                    <Icon name="globe" size={14} />
                    <span>Directory</span>
                </button>
                <button class="pill" class:active={tab === 'favorites'} on:click={() => (tab = 'favorites')}>
                    <Icon name="heart-filled" size={14} />
                    <span>Favorites ({$radioFavorites.length})</span>
                </button>
            </div>
        </div>

        <form class="search-form" on:submit|preventDefault={handleSearch}>
            <Icon name="search" size={15} />
            <input
                type="text"
                placeholder="Search stations (e.g. SomaFM, BBC, Lofi)..."
                bind:value={searchQuery}
                spellcheck="false"
            />
            <button type="submit" class="search-btn">Search</button>
        </form>
    </div>

    {#if tab === 'discover'}
        <div class="tag-strip">
            {#each QUICK_TAGS as tag}
                <button
                    class="tag-chip"
                    class:active={activeTag === tag}
                    on:click={() => selectTag(tag)}
                >
                    #{tag}
                </button>
            {/each}
        </div>
    {/if}

    {#if loading}
        <div class="state-msg">Loading live radio stations...</div>
    {:else if errorMsg}
        <div class="state-msg error">
            <span>{errorMsg}</span>
            <button class="retry-btn" on:click={loadTop}>Retry</button>
        </div>
    {:else if displayedStations.length === 0}
        <div class="state-msg">
            {tab === 'favorites'
                ? 'No favorite radio stations yet. Heart any station in the directory to save it here.'
                : 'No stations found. Try another search term or genre tag.'}
        </div>
    {:else}
        <div class="station-grid">
            {#each displayedStations as station (station.stationuuid)}
                {@const isCurrent = $currentTrack?.external_id === `radio:${station.stationuuid}`}
                <div class="station-card" class:playing={isCurrent}>
                    <div class="station-art">
                        {#if station.favicon}
                            <img src={station.favicon} alt="" loading="lazy" on:error={(e) => ((e.currentTarget as HTMLImageElement).style.display = 'none')} />
                        {/if}
                        <Icon name="radio" size={20} />
                    </div>
                    <div class="station-info">
                        <span class="station-name" title={station.name}>{station.name}</span>
                        <span class="station-meta">
                            {[station.countrycode || station.country, station.codec, station.bitrate ? `${station.bitrate}k` : ''].filter(Boolean).join(' · ')}
                        </span>
                    </div>
                    <div class="station-actions">
                        <button
                            class="icon-btn"
                            class:fav={favSet.has(station.stationuuid)}
                            on:click={() => handleToggleFav(station)}
                            title={favSet.has(station.stationuuid) ? 'Remove from favorites' : 'Save to favorites'}
                        >
                            <Icon name={favSet.has(station.stationuuid) ? 'heart-filled' : 'heart'} size={15} />
                        </button>
                        <button class="play-btn" on:click={() => playStation(station)} title="Play station">
                            <Icon name={isCurrent && $isPlaying ? 'pause' : 'play'} size={15} />
                        </button>
                    </div>
                </div>
            {/each}
        </div>
    {/if}
</div>

<style>
    .radio-browser {
        display: flex;
        flex-direction: column;
        height: 100%;
        min-height: 0;
        padding: 16px 24px 24px;
        gap: 16px;
        overflow-y: auto;
    }

    .radio-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        flex-wrap: wrap;
    }

    .header-left {
        display: flex;
        align-items: center;
        gap: 14px;
        flex-wrap: wrap;
    }

    .title-row {
        display: flex;
        align-items: center;
        gap: 8px;
        color: var(--accent-primary, #1db954);
    }

    .title-row h1 {
        margin: 0;
        font-size: 1.55rem;
        color: var(--text-primary);
    }

    .tab-pills {
        display: inline-flex;
        gap: 4px;
        padding: 4px;
        border-radius: 999px;
        background: var(--bg-surface, rgba(255, 255, 255, 0.05));
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
    }

    .pill {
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

    .pill.active {
        background: var(--accent-primary, #1db954);
        color: #000;
    }

    .search-form {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 5px 6px 5px 12px;
        border-radius: 999px;
        background: var(--bg-surface, rgba(255, 255, 255, 0.06));
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.1));
        color: var(--text-secondary);
    }

    .search-form input {
        background: transparent;
        border: none;
        outline: none;
        color: var(--text-primary);
        font-size: 0.85rem;
        width: 220px;
    }

    .search-btn {
        padding: 6px 12px;
        border-radius: 999px;
        border: none;
        background: var(--accent-primary, #1db954);
        color: #000;
        font-size: 0.8rem;
        font-weight: 700;
        cursor: pointer;
    }

    .tag-strip {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
    }

    .tag-chip {
        padding: 5px 11px;
        border-radius: 999px;
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.09));
        background: var(--bg-surface, rgba(255, 255, 255, 0.04));
        color: var(--text-secondary);
        font-size: 0.78rem;
        cursor: pointer;
    }

    .tag-chip.active,
    .tag-chip:hover {
        background: rgba(29, 185, 84, 0.16);
        border-color: var(--accent-primary, #1db954);
        color: var(--text-primary);
    }

    .station-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
        gap: 10px;
    }

    .station-card {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 12px;
        border-radius: 12px;
        background: var(--bg-surface, rgba(255, 255, 255, 0.04));
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.07));
    }

    .station-card.playing {
        border-color: var(--accent-primary, #1db954);
        background: rgba(29, 185, 84, 0.1);
    }

    .station-art {
        position: relative;
        width: 44px;
        height: 44px;
        border-radius: 10px;
        background: rgba(255, 255, 255, 0.07);
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-secondary);
        overflow: hidden;
        flex-shrink: 0;
    }

    .station-art img {
        position: absolute;
        inset: 0;
        width: 100%;
        height: 100%;
        object-fit: cover;
        background: #141418;
    }

    .station-info {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .station-name {
        font-size: 0.9rem;
        font-weight: 600;
        color: var(--text-primary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .station-meta {
        font-size: 0.76rem;
        color: var(--text-secondary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .station-actions {
        display: flex;
        align-items: center;
        gap: 6px;
    }

    .icon-btn {
        background: transparent;
        border: none;
        color: var(--text-secondary);
        cursor: pointer;
        padding: 6px;
        display: inline-flex;
    }

    .icon-btn.fav {
        color: var(--accent-primary, #1db954);
    }

    .play-btn {
        width: 34px;
        height: 34px;
        border-radius: 50%;
        border: none;
        background: var(--accent-primary, #1db954);
        color: #000;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
    }

    .state-msg {
        padding: 40px 20px;
        text-align: center;
        color: var(--text-secondary);
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 10px;
    }

    .state-msg.error {
        color: #f87171;
    }

    .retry-btn {
        padding: 6px 14px;
        border-radius: 999px;
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.15));
        background: var(--bg-surface, rgba(255, 255, 255, 0.08));
        color: var(--text-primary);
        cursor: pointer;
    }

    @media (max-width: 768px) {
        .radio-browser {
            padding: 12px 14px 96px;
        }
        .search-form input {
            width: 150px;
        }
        .station-grid {
            grid-template-columns: 1fr;
        }
    }
</style>
