<script lang="ts">
    import { _ } from "svelte-i18n";
    import { onMount } from "svelte";
    import TrackList from "./track-list/TrackList.svelte";
    import { tracks as allTracks } from "$lib/stores/library";
    import { multiSelect } from "$lib/stores/multiselect";
    import { goToPlaylistDetail } from "$lib/stores/view";
    import { loadPlaylists, playlists } from "$lib/stores/library";
    import { addTracksToPlaylist } from "$lib/services/playlistHelpers";
    import { addToast } from "$lib/stores/toast";
    import { isMobile, registerBackHandler } from "$lib/stores/mobile";
    import { searchQuery, clearSearch } from "$lib/stores/search";
    import Icon from "$lib/components/Icon.svelte";
    import BatchMetadataModal from "./BatchMetadataModal.svelte";

    export let playlistId: number;

    $: playlist = $playlists.find((p) => p.id === playlistId);
    $: selectedCount = $multiSelect.selectedTrackIds.size;

    let isAdding = false;
    let batchEditOpen = false;
    $: selectedTrackObjects = $allTracks.filter((t) => $multiSelect.selectedTrackIds.has(t.id));

    // Mobile search for filtering tracks
    let filterInput = '';
    let filterTimer: ReturnType<typeof setTimeout>;
    $: filteredTracks = filterInput.trim()
        ? $allTracks.filter(t =>
            t.title?.toLowerCase().includes(filterInput.toLowerCase()) ||
            t.artist?.toLowerCase().includes(filterInput.toLowerCase()) ||
            t.album?.toLowerCase().includes(filterInput.toLowerCase())
          )
        : $allTracks;

    function handleFilterInput() {
        // No-op: reactive binding handles it
    }

    function clearFilter() {
        filterInput = '';
    }

    onMount(() => {
        // Activate multi-select mode
        multiSelect.activate(playlistId);
        const unregisterBack = registerBackHandler(() => {
            handleCancel();
            return true;
        });

        return () => {
            // Cleanup on unmount
            unregisterBack();
            multiSelect.deactivate();
        };
    });

    function handleCancel() {
        multiSelect.deactivate();
        goToPlaylistDetail(playlistId, playlist?.name ?? '');
    }

    async function handleAddToPlaylist() {
        if (selectedCount === 0) {
            addToast(
                $_("playlist.selectAtLeastOne"),
                "error",
            );
            return;
        }

        isAdding = true;

        try {
            const trackIds = Array.from($multiSelect.selectedTrackIds);
            const result = await addTracksToPlaylist(playlistId, trackIds);

            if (result.success > 0) {
                addToast(
                    $_("playlist.addedTracks", { values: {
                            count: result.success,
                        } }),
                    "success"
                );
            }

            if (result.failed > 0) {
                addToast(
                    $_("playlist.failedTracks", { values: {
                            count: result.failed,
                        } }),
                    "error"
                );
            }

            // Reload playlists to update the UI
            await loadPlaylists();

            // Return to playlist detail
            multiSelect.deactivate();
            goToPlaylistDetail(playlistId, playlist?.name ?? '');
        } catch (error) {
            console.error("Failed to add tracks:", error);
            addToast(
                $_("playlist.addTracksFailed"),
                "error",
            );
        } finally {
            isAdding = false;
        }
    }

    function handleSelectAll() {
        multiSelect.selectAll(filteredTracks.map(t => t.id));
    }

    function handleClearAll() {
        multiSelect.clearSelections();
    }
</script>

<div class="multiselect-container" class:mobile={$isMobile}>
    <!-- Mobile: sticky header with title, search, and selection info -->
    {#if $isMobile}
        <div class="mobile-header">
            <div class="mobile-header-top">
                <button class="mobile-back-btn" on:click={handleCancel} aria-label="Go back">
                    <Icon name="arrow-left" size={24} />
                </button>
                <div class="mobile-header-info">
                    <h3 class="mobile-title">
                        {$_("playlist.addTo")}
                        <span class="playlist-highlight"
                            >{playlist?.name ||
                                $_("common.playlist")}</span
                        >
                    </h3>
                    <span class="mobile-subtitle">
                        {#if selectedCount > 0}
                            {$_("playlist.selectedCount", { values: { count: selectedCount } })}
                        {:else}
                            {$_("playlist.tapToSelect")}
                        {/if}
                    </span>
                </div>
                <div class="mobile-header-actions">
                    {#if selectedCount > 0}
                        <button class="mobile-text-btn" on:click={handleClearAll}
                            >{$_("common.clear")}</button
                        >
                    {:else}
                        <button class="mobile-text-btn" on:click={handleSelectAll}
                            >{$_("common.all")}</button
                        >
                    {/if}
                </div>
            </div>
            <div class="mobile-filter-bar">
                <Icon name="search" size={18} className="filter-icon" />
                <input
                    type="text"
                    class="filter-input"
                    placeholder={$_("playlist.filterTracksPlaceholder")}
                    bind:value={filterInput}
                    on:input={handleFilterInput}
                    spellcheck="false"
                />
                {#if filterInput}
                    <button class="filter-clear" on:click={clearFilter} aria-label="Clear filter">
                        <Icon name="x" size={18} />
                    </button>
                {/if}
            </div>
        </div>
    {/if}

    <div class="tracklist-container">
        <TrackList 
            tracks={filteredTracks} 
            showAlbum={!$isMobile}
            multiSelectMode={true}
            showMobileActionBar={false}
            sortKey="tracks-multiselect"
            persistSort={false}
        />
    </div>

    <!-- Desktop: bottom action bar -->
    {#if !$isMobile}
    <div class="action-bar">
        <div class="action-bar-content">
            <div class="left-section">
                <h3 class="playlist-name">
                    {$_("playlist.addTo")}
                    <span class="playlist-highlight"
                        >{playlist?.name ||
                            $_("common.playlist")}</span
                    >
                </h3>
                <div class="selection-info">
                    {#if selectedCount > 0}
                        <span class="selected-count">
                            <Icon name="check" size={16} />
                            {$_("playlist.tracksSelected", { values: {
                                    count: selectedCount,
                                } })}
                        </span>
                        <button class="text-btn" on:click={handleClearAll}>
                            {$_("playlist.clearAll")}
                        </button>
                    {:else}
                        <span class="no-selection"
                            >{$_("playlist.noTracksSelected")}</span
                        >
                        <button class="text-btn" on:click={handleSelectAll}>
                            {$_("playlist.selectAll")}
                        </button>
                    {/if}
                </div>
            </div>
            <div class="action-buttons">
                <button 
                    class="btn-secondary" 
                    on:click={() => (batchEditOpen = true)}
                    disabled={selectedCount === 0 || isAdding}
                    title="Batch edit tags or auto-organize files for selected tracks"
                >
                    <Icon name="tag" size={16} />
                    Batch Edit / Organize
                </button>
                <button 
                    class="btn-secondary" 
                    on:click={handleCancel}
                    disabled={isAdding}
                >
                    {$_("common.cancel")}
                </button>
                <button 
                    class="btn-primary" 
                    on:click={handleAddToPlaylist}
                    disabled={selectedCount === 0 || isAdding}
                >
                    {#if isAdding}
                        <div class="spinner-sm"></div>
                        {$_("playlist.adding")}
                    {:else}
                        <Icon name="plus" size={20} />
                        {$_("contextMenu.addToPlaylist")}
                    {/if}
                </button>
            </div>
        </div>
    </div>
    {/if}

    <BatchMetadataModal
        open={batchEditOpen}
        selectedTracks={selectedTrackObjects}
        on:close={() => (batchEditOpen = false)}
    />

    <!-- Mobile: floating add button -->
    {#if $isMobile}
        <div class="mobile-fab-container">
            <button 
                class="mobile-fab"
                on:click={handleAddToPlaylist}
                disabled={selectedCount === 0 || isAdding}
            >
                {#if isAdding}
                    <div class="spinner-sm"></div>
                {:else}
                    <Icon name="check" size={24} />
                {/if}
                <span
                    >{isAdding
                        ? $_("playlist.adding")
                        : selectedCount > 0
                          ? $_("playlist.addSongsButton", {
                                values: { count: selectedCount },
                            })
                          : $_("playlist.addSongs")}</span
                >
            </button>
        </div>
    {/if}
</div>

<style>
    .multiselect-container {
        display: flex;
        flex-direction: column;
        height: 100%;
        background-color: var(--bg-base);
    }

    .tracklist-container {
        flex: 1;
        overflow: hidden;
        min-height: 0;
    }

    /* ===== Desktop action bar ===== */
    .action-bar {
        border-top: 1px solid var(--border-color);
        background: linear-gradient(
            180deg,
            var(--bg-elevated) 0%,
            var(--bg-surface) 100%
        );
        padding: var(--spacing-lg);
        box-shadow: 0 -4px 12px rgba(0, 0, 0, 0.15);
    }

    .action-bar-content {
        display: flex;
        align-items: center;
        justify-content: space-between;
        max-width: 1400px;
        margin: 0 auto;
        gap: var(--spacing-xl);
    }

    .left-section {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
        flex: 1;
        min-width: 0;
    }

    .playlist-name {
        font-size: 1.125rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        margin: 0;
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
    }

    .playlist-highlight {
        color: var(--accent-primary);
        font-weight: var(--font-weight-bold);
    }

    .selection-info {
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
        font-size: var(--font-size-base);
    }

    .selected-count {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        color: var(--accent-primary);
        font-weight: var(--font-weight-semibold);
    }

    .selected-count :global(svg) {
        flex-shrink: 0;
    }

    .no-selection {
        color: var(--text-subdued);
    }

    .text-btn {
        background: none;
        border: none;
        color: var(--text-secondary);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-medium);
        cursor: pointer;
        padding: 0;
        text-decoration: underline;
        transition: color var(--transition-fast);
    }

    .text-btn:hover {
        color: var(--text-primary);
    }

    .action-buttons {
        display: flex;
        gap: var(--spacing-sm);
        align-items: center;
        flex-shrink: 0;
    }

    .btn-secondary,
    .btn-primary {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        padding: var(--spacing-sm) var(--spacing-lg);
        border-radius: var(--radius-full);
        font-size: 0.9375rem;
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
        white-space: nowrap;
    }

    .btn-secondary {
        background-color: transparent;
        border: 1px solid var(--border-color);
        color: var(--text-primary);
    }

    .btn-secondary:hover:not(:disabled) {
        border-color: var(--text-primary);
        background-color: var(--bg-highlight);
    }

    .btn-primary {
        background-color: var(--accent-primary);
        border: none;
        color: var(--text-on-accent, #fff);
    }

    .btn-primary:hover:not(:disabled) {
        background-color: var(--accent-hover);
        transform: scale(1.02);
    }

    .btn-primary:disabled,
    .btn-secondary:disabled {
        opacity: 0.5;
        cursor: not-allowed;
        transform: none;
    }

    .btn-primary :global(svg) {
        flex-shrink: 0;
    }

    .spinner-sm {
        width: 16px;
        height: 16px;
        border: 2px solid rgba(255, 255, 255, 0.3);
        border-top-color: white;
        border-radius: 50%;
        animation: spin 0.8s linear infinite;
        flex-shrink: 0;
    }

    @keyframes spin {
        to {
            transform: rotate(360deg);
        }
    }

    /* ===== Mobile styles ===== */
    .mobile-header {
        flex-shrink: 0;
        background-color: var(--bg-base);
        border-bottom: 1px solid var(--border-color);
    }

    .mobile-header-top {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        padding: var(--spacing-sm) var(--spacing-sm) 0;
    }

    .mobile-back-btn {
        display: flex;
        align-items: center;
        justify-content: center;
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        color: var(--text-primary);
        flex-shrink: 0;
        -webkit-tap-highlight-color: transparent;
    }

    .mobile-back-btn:active {
        background-color: rgba(255, 255, 255, 0.1);
    }

    .mobile-header-info {
        flex: 1;
        min-width: 0;
    }

    .mobile-title {
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        margin: 0;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .mobile-subtitle {
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
    }

    .mobile-header-actions {
        flex-shrink: 0;
    }

    .mobile-text-btn {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        color: var(--accent-primary);
        padding: var(--spacing-xs) var(--spacing-md);
        min-height: 44px;
        min-width: 44px;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        border-radius: var(--radius-full);
        -webkit-tap-highlight-color: transparent;
    }

    .mobile-text-btn:active {
        background-color: color-mix(in srgb, var(--accent-primary), transparent 85%);
    }

    .mobile-filter-bar {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        margin: var(--spacing-sm) var(--spacing-sm) var(--spacing-sm);
        background-color: var(--bg-elevated);
        border-radius: var(--radius-md);
        padding: 0 var(--spacing-xs) 0 var(--spacing-md);
        height: 44px;
        min-height: 44px;
    }

    .mobile-filter-bar:focus-within {
        box-shadow: 0 0 0 2px var(--accent-primary);
    }

    .mobile-filter-bar :global(.filter-icon) {
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .filter-input {
        flex: 1;
        background: none;
        border: none;
        outline: none;
        color: var(--text-primary);
        font-size: var(--font-size-sm);
        min-width: 0;
        height: 100%;
        user-select: text;
        -webkit-user-select: text;
    }

    .filter-input::placeholder {
        color: var(--text-subdued);
    }

    .filter-clear {
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        padding: 0;
        width: 44px;
        height: 44px;
        min-height: 44px;
        min-width: 44px;
        flex-shrink: 0;
        border-radius: var(--radius-full);
    }

    .filter-clear:active {
        color: var(--text-primary);
    }

    .multiselect-container.mobile .tracklist-container :global(.list-body) {
        padding-bottom: 84px;
    }

    /* Mobile floating action button */
    .mobile-fab-container {
        position: fixed;
        bottom: calc(var(--bottom-chrome-inset, 76px) + 12px);
        left: var(--spacing-md);
        right: var(--spacing-md);
        z-index: var(--z-toast, 6000);
        pointer-events: none;
    }

    .mobile-fab {
        width: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        gap: var(--spacing-sm);
        height: 52px;
        border-radius: var(--radius-full);
        background-color: var(--accent-primary);
        color: var(--text-on-accent, #fff);
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-bold);
        border: none;
        box-shadow: 0 4px 20px color-mix(in srgb, var(--accent-primary), transparent 60%), 0 2px 8px rgba(0, 0, 0, 0.3);
        pointer-events: auto;
        -webkit-tap-highlight-color: transparent;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
    }

    .mobile-fab:active:not(:disabled) {
        transform: scale(0.97);
        background-color: var(--accent-hover);
    }

    .mobile-fab:disabled {
        opacity: 0.4;
        cursor: not-allowed;
        box-shadow: none;
    }

    .mobile-fab :global(svg) {
        flex-shrink: 0;
    }

    /* Mobile: pad the tracklist bottom so last items aren't behind the FAB */
    .multiselect-container.mobile .tracklist-container {
        padding-bottom: 0;
    }

    .multiselect-container.mobile .tracklist-container :global(.list-body) {
        padding-bottom: 84px;
    }
</style>