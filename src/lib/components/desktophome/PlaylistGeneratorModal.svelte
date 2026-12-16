<script lang="ts">
    import { createEventDispatcher, onDestroy } from "svelte";
    import { _ } from "svelte-i18n";
    import type { Track } from "$lib/api/tauri";
    import { formatDuration } from "$lib/api/tauri";
    import { tracks as libraryTracks, getTrackAlbumCover } from "$lib/stores/library";
    import { playTracks, addToQueue } from "$lib/stores/player";
    import { addToast } from "$lib/stores/toast";
    import { portal } from "$lib/actions/portal";
    import { isMobile, registerBackHandler } from "$lib/stores/mobile";
    import {
        modalBackdropTransition,
        responsiveModalInTransition,
        responsiveModalOutTransition,
    } from "$lib/motion";
    import {
        playlistGenerators,
        generatePlaylistTracks,
        getGeneratorDefaultParams,
        generatorNeedsInput,
        saveTracksAsPlaylist,
        type RegisteredPlaylistGenerator,
    } from "$lib/plugins/playlist-generators";
    import Icon from "$lib/components/Icon.svelte";

    export let initialGeneratorKey: string | null = null;

    const dispatch = createEventDispatcher<{ close: void }>();

    const CUSTOM_MODE = "__custom__";

    let selectedKey: string =
        initialGeneratorKey ||
        ($playlistGenerators[0]?.key ?? CUSTOM_MODE);

    let formParams: Record<string, any> = {};
    let suggestedTracks: Track[] = [];
    let playlistName = "";
    let trackSearchQuery = "";
    let isGenerating = false;
    let isSaving = false;
    let hasGenerated = false;
    let errorMessage = "";
    let activeGenSeq = 0;

    let unregisterBack: (() => void) | null = null;
    if ($isMobile) {
        unregisterBack = registerBackHandler(() => {
            dispatch("close");
            return true;
        });
    }

    onDestroy(() => {
        unregisterBack?.();
    });

    $: groupedGenerators = Array.from(
        $playlistGenerators.reduce((map, gen) => {
            const list = map.get(gen.pluginName) || [];
            list.push(gen);
            map.set(gen.pluginName, list);
            return map;
        }, new Map<string, RegisteredPlaylistGenerator[]>())
    );

    $: selectedGenerator =
        selectedKey === CUSTOM_MODE
            ? null
            : ($playlistGenerators.find((g) => g.key === selectedKey) ?? null);

    $: schemaEntries = Object.entries<any>(
        selectedGenerator?.paramsSchema?.properties ?? {}
    );

    let lastInitializedKey: string | null = null;
    $: if (selectedKey !== lastInitializedKey) {
        lastInitializedKey = selectedKey;
        hasGenerated = false;
        errorMessage = "";
        if (selectedGenerator) {
            formParams = getGeneratorDefaultParams(selectedGenerator.paramsSchema);
            playlistName = selectedGenerator.name;
            if (!generatorNeedsInput(selectedGenerator.paramsSchema)) {
                void runGeneration(selectedGenerator, formParams);
            } else {
                suggestedTracks = [];
            }
        } else {
            formParams = {};
            playlistName = $_("home.customMixDefaultName");
        }
    }

    $: searchResults = trackSearchQuery.trim()
        ? $libraryTracks
              .filter((t) => {
                  const q = trackSearchQuery.trim().toLowerCase();
                  return (
                      (t.title || "").toLowerCase().includes(q) ||
                      (t.artist || "").toLowerCase().includes(q) ||
                      (t.album || "").toLowerCase().includes(q)
                  );
              })
              .slice(0, 12)
        : [];

    function handleKeydown(e: KeyboardEvent) {
        if (e.key === "Escape") {
            e.preventDefault();
            dispatch("close");
        }
    }

    function selectGenerator(key: string) {
        selectedKey = key;
    }

    async function runGeneration(
        generator: RegisteredPlaylistGenerator,
        params: Record<string, any>
    ) {
        const seq = ++activeGenSeq;
        isGenerating = true;
        errorMessage = "";
        try {
            const { tracks } = await generatePlaylistTracks(generator.key, params);
            if (seq !== activeGenSeq) return;
            suggestedTracks = tracks;
            hasGenerated = true;
            if (tracks.length === 0) {
                errorMessage = $_("home.generatorNoMatches");
            }
        } catch (err) {
            if (seq !== activeGenSeq) return;
            errorMessage =
                err instanceof Error ? err.message : "Failed to generate playlist";
        } finally {
            if (seq === activeGenSeq) {
                isGenerating = false;
            }
        }
    }

    function handleGenerate() {
        if (!selectedGenerator) return;
        void runGeneration(selectedGenerator, formParams);
    }

    function addManualTrack(track: Track) {
        if (suggestedTracks.some((t) => t.id === track.id)) return;
        suggestedTracks = [...suggestedTracks, track];
    }

    function removeSuggestedTrack(index: number) {
        suggestedTracks = suggestedTracks.filter((_, i) => i !== index);
    }

    function handlePlayAll() {
        if (suggestedTracks.length === 0) return;
        playTracks(suggestedTracks, 0, {
            type: "playlist",
            displayName:
                playlistName.trim() ||
                selectedGenerator?.name ||
                "Dynamic Playlist",
        });
        dispatch("close");
    }

    function handleAddToQueue() {
        if (suggestedTracks.length === 0) return;
        addToQueue(suggestedTracks);
        addToast(
            $_("home.addedTracksToQueue", {
                values: { count: suggestedTracks.length },
            }),
            "success"
        );
    }

    async function handleSavePlaylist() {
        if (suggestedTracks.length === 0 || isSaving) return;
        const targetName =
            playlistName.trim() ||
            selectedGenerator?.name ||
            "Custom Mix";
        isSaving = true;
        errorMessage = "";
        try {
            const { addedCount } = await saveTracksAsPlaylist(
                targetName,
                suggestedTracks,
                selectedGenerator?.coverUrl
            );
            addToast(
                $_("home.savedGeneratedPlaylist", {
                    values: { name: targetName, count: addedCount },
                }),
                "success"
            );
            dispatch("close");
        } catch (err) {
            errorMessage =
                err instanceof Error ? err.message : "Failed to save playlist";
        } finally {
            isSaving = false;
        }
    }

    function getTrackCover(track: Track): string | null {
        if (track.id > 0) {
            return getTrackAlbumCover(track.id) || track.cover_url || null;
        }
        return track.cover_url || null;
    }
</script>

<svelte:window on:keydown={handleKeydown} />

<div
    use:portal
    class="generator-overlay"
    class:mobile-menu-backdrop={$isMobile}
    transition:modalBackdropTransition
    role="presentation"
    on:click|self={() => dispatch("close")}
>
    <div
        class="generator-modal"
        class:mobile-menu-sheet={$isMobile}
        in:responsiveModalInTransition
        out:responsiveModalOutTransition
        role="dialog"
        aria-modal="true"
        aria-label={$_("home.createSuggestionTitle")}
    >
        {#if $isMobile}
            <div class="sheet-handle-zone" aria-hidden="true">
                <div class="sheet-handle"></div>
            </div>
        {/if}

        <div class="modal-header">
            <div class="modal-title-group">
                <Icon name="sparkles" size={20} />
                <h3>{$_("home.createSuggestionTitle")}</h3>
            </div>
            <button
                type="button"
                class="close-btn"
                on:click={() => dispatch("close")}
                aria-label={$_("common.close")}
            >
                <Icon name="x" size={18} />
            </button>
        </div>

        <div class="modal-body">
            <div class="generator-switcher">
                {#if $playlistGenerators.length > 0}
                    <select
                        class="field-input generator-select"
                        aria-label="Select playlist generator"
                        value={selectedKey === CUSTOM_MODE ? "" : selectedKey}
                        on:change={(e) => {
                            if (e.currentTarget.value) {
                                selectGenerator(e.currentTarget.value);
                            }
                        }}
                    >
                        {#if selectedKey === CUSTOM_MODE}
                            <option value="" disabled>Select a generator...</option>
                        {/if}
                        {#each groupedGenerators as [pluginName, gens] (pluginName)}
                            <optgroup label={pluginName}>
                                {#each gens as gen (gen.key)}
                                    <option value={gen.key}>{gen.name}</option>
                                {/each}
                            </optgroup>
                        {/each}
                    </select>
                {/if}
                <button
                    type="button"
                    class="gen-chip"
                    class:active={selectedKey === CUSTOM_MODE}
                    on:click={() => selectGenerator(CUSTOM_MODE)}
                >
                    <Icon name="plus" size={14} />
                    <span>{$_("home.customMixTab")}</span>
                </button>
            </div>

            {#if selectedGenerator}
                <div class="generator-panel">
                    <div class="generator-meta">
                        <p class="generator-desc">{selectedGenerator.description}</p>
                        <span class="plugin-badge">{selectedGenerator.pluginName}</span>
                    </div>

                    {#if schemaEntries.length > 0}
                        <div class="params-grid">
                            {#each schemaEntries as [key, prop] (key)}
                                <div class="param-field" class:param-checkbox={prop.type === "boolean"}>
                                    {#if prop.type === "boolean"}
                                        <label class="checkbox-label">
                                            <input
                                                type="checkbox"
                                                checked={Boolean(formParams[key])}
                                                on:change={(e) => {
                                                    formParams = {
                                                        ...formParams,
                                                        [key]: e.currentTarget.checked,
                                                    };
                                                }}
                                            />
                                            <span>{prop.title || key}</span>
                                        </label>
                                    {:else}
                                        <label class="field-label" for={`gen-param-${key}`}>
                                            {prop.title || key}
                                        </label>
                                        {#if Array.isArray(prop.enum)}
                                            <select
                                                id={`gen-param-${key}`}
                                                class="field-input"
                                                value={formParams[key] ?? ""}
                                                on:change={(e) => {
                                                    formParams = {
                                                        ...formParams,
                                                        [key]: e.currentTarget.value,
                                                    };
                                                }}
                                            >
                                                {#each prop.enum as opt}
                                                    <option value={opt}>{opt}</option>
                                                {/each}
                                            </select>
                                        {:else if prop.type === "number" || prop.type === "integer"}
                                            <input
                                                id={`gen-param-${key}`}
                                                class="field-input"
                                                type="number"
                                                min={prop.minimum}
                                                max={prop.maximum}
                                                step={prop.maximum && prop.maximum <= 1 ? 0.1 : 1}
                                                value={formParams[key] ?? ""}
                                                on:input={(e) => {
                                                    const raw = e.currentTarget.value;
                                                    formParams = {
                                                        ...formParams,
                                                        [key]: raw === "" ? undefined : Number(raw),
                                                    };
                                                }}
                                            />
                                        {:else}
                                            <input
                                                id={`gen-param-${key}`}
                                                class="field-input"
                                                type="text"
                                                placeholder={prop.placeholder || ""}
                                                value={formParams[key] ?? ""}
                                                on:input={(e) => {
                                                    formParams = {
                                                        ...formParams,
                                                        [key]: e.currentTarget.value,
                                                    };
                                                }}
                                            />
                                        {/if}
                                    {/if}
                                </div>
                            {/each}
                        </div>
                    {/if}

                    <div class="generate-action-row">
                        <button
                            type="button"
                            class="btn-primary"
                            disabled={isGenerating}
                            on:click={handleGenerate}
                        >
                            <Icon name="sparkles" size={16} />
                            <span>
                                {isGenerating
                                    ? $_("home.generating")
                                    : hasGenerated
                                      ? $_("home.regenerate")
                                      : $_("home.generateSuggestions")}
                            </span>
                        </button>
                    </div>
                </div>
            {/if}

            {#if errorMessage}
                <div class="status-banner" role="status">{errorMessage}</div>
            {/if}

            <div class="manual-add-section">
                <label class="field-label" for="manual-track-search">
                    {$_("home.addOwnTrackSuggestion")}
                </label>
                <input
                    id="manual-track-search"
                    class="field-input"
                    type="text"
                    bind:value={trackSearchQuery}
                    placeholder={$_("home.searchLibraryToAdd")}
                />
                {#if searchResults.length > 0}
                    <div class="search-results-list">
                        {#each searchResults as track (track.id)}
                            {@const alreadyAdded = suggestedTracks.some((t) => t.id === track.id)}
                            <div class="track-row compact">
                                <div class="track-row-info">
                                    <span class="track-row-title">{track.title}</span>
                                    <span class="track-row-artist">{track.artist}</span>
                                </div>
                                <button
                                    type="button"
                                    class="btn-ghost-sm"
                                    disabled={alreadyAdded}
                                    on:click={() => addManualTrack(track)}
                                >
                                    <Icon name={alreadyAdded ? "check" : "plus"} size={14} />
                                    <span>
                                        {alreadyAdded ? $_("common.added") : $_("common.add")}
                                    </span>
                                </button>
                            </div>
                        {/each}
                    </div>
                {/if}
            </div>

            <div class="preview-section">
                <div class="preview-header">
                    <span class="field-label">
                        {$_("home.suggestedTracksCount", {
                            values: { count: suggestedTracks.length },
                        })}
                    </span>
                    {#if suggestedTracks.length > 0}
                        <button
                            type="button"
                            class="text-action-btn"
                            on:click={() => (suggestedTracks = [])}
                        >
                            {$_("common.clear")}
                        </button>
                    {/if}
                </div>

                {#if isGenerating && suggestedTracks.length === 0}
                    <div class="empty-preview">{$_("home.generating")}</div>
                {:else if suggestedTracks.length === 0}
                    <div class="empty-preview">
                        {$_("home.emptySuggestionsHint")}
                    </div>
                {:else}
                    <div class="preview-list">
                        {#each suggestedTracks as track, i (`${track.id}:${i}`)}
                            {@const cover = getTrackCover(track)}
                            <div class="track-row">
                                <span class="track-index">{i + 1}</span>
                                <div class="track-thumb">
                                    {#if cover}
                                        <img src={cover} alt={track.title} loading="lazy" />
                                    {:else}
                                        <Icon name="music" size={14} />
                                    {/if}
                                </div>
                                <div class="track-row-info">
                                    <span class="track-row-title">{track.title}</span>
                                    <span class="track-row-artist">{track.artist}</span>
                                </div>
                                <span class="track-duration">
                                    {track.duration ? formatDuration(track.duration) : ""}
                                </span>
                                <button
                                    type="button"
                                    class="remove-track-btn"
                                    aria-label={$_("common.remove")}
                                    on:click={() => removeSuggestedTrack(i)}
                                >
                                    <Icon name="x" size={14} />
                                </button>
                            </div>
                        {/each}
                    </div>
                {/if}
            </div>
        </div>

        <div class="modal-footer">
            <input
                class="field-input playlist-name-input"
                type="text"
                bind:value={playlistName}
                placeholder={$_("playlists.playlistNamePlaceholder")}
                aria-label="Playlist name"
            />
            <div class="footer-actions">
                <button
                    type="button"
                    class="btn-secondary"
                    disabled={suggestedTracks.length === 0}
                    on:click={handleAddToQueue}
                >
                    <Icon name="list-music" size={15} />
                    <span>{$_("contextMenu.addToQueue")}</span>
                </button>
                <button
                    type="button"
                    class="btn-secondary"
                    disabled={suggestedTracks.length === 0 || isSaving}
                    on:click={handleSavePlaylist}
                >
                    <Icon name="plus" size={15} />
                    <span>
                        {isSaving ? $_("common.saving") : $_("home.savePlaylist")}
                    </span>
                </button>
                <button
                    type="button"
                    class="btn-primary"
                    disabled={suggestedTracks.length === 0}
                    on:click={handlePlayAll}
                >
                    <Icon name="play" size={15} />
                    <span>{$_("common.play")}</span>
                </button>
            </div>
        </div>
    </div>
</div>

<style>
    .generator-overlay {
        position: fixed;
        inset: 0;
        display: flex;
        align-items: center;
        justify-content: center;
        padding: calc(var(--spacing-md) + var(--safe-area-top, 0px)) var(--spacing-md)
            calc(var(--spacing-md) + var(--safe-area-bottom, 0px));
        background: var(--backdrop-modal);
        backdrop-filter: blur(6px);
        z-index: var(--z-modal);
    }

    .generator-modal {
        width: 640px;
        max-width: 100%;
        max-height: min(88dvh, 760px);
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-xl);
        box-shadow: var(--shadow-lg);
        display: flex;
        flex-direction: column;
        overflow: hidden;
    }

    .sheet-handle-zone {
        display: flex;
        justify-content: center;
        padding: var(--spacing-sm) 0 var(--spacing-xs);
    }

    .sheet-handle {
        width: 36px;
        height: 4px;
        border-radius: var(--radius-full);
        background: var(--border-color);
    }

    .modal-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: var(--spacing-md) var(--spacing-lg);
        border-bottom: 1px solid var(--border-color);
    }

    .modal-title-group {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        color: var(--accent-primary);
    }

    .modal-title-group h3 {
        margin: 0;
        font-size: var(--font-size-lg);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
    }

    .close-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 36px;
        height: 36px;
        border-radius: var(--radius-md);
        background: transparent;
        border: none;
        color: var(--text-secondary);
        cursor: pointer;
        transition: background-color var(--transition-fast), color var(--transition-fast);
    }

    .close-btn:hover {
        background: var(--bg-highlight);
        color: var(--text-primary);
    }

    .modal-body {
        flex: 1 1 auto;
        min-height: 0;
        overflow-y: auto;
        padding: var(--spacing-md) var(--spacing-lg);
        display: flex;
        flex-direction: column;
        gap: var(--spacing-md);
    }

    .generator-switcher {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        flex-wrap: wrap;
    }

    .generator-select {
        flex: 1 1 240px;
    }

    .gen-chip {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
        padding: var(--spacing-xs) var(--spacing-md);
        min-height: 36px;
        border-radius: var(--radius-full);
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-medium);
        cursor: pointer;
        flex-shrink: 0;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast);
    }

    .gen-chip:hover {
        background: var(--bg-highlight);
        color: var(--text-primary);
    }

    .gen-chip.active {
        background: var(--accent-subtle);
        border-color: var(--accent-primary);
        color: var(--text-primary);
        font-weight: var(--font-weight-semibold);
    }

    .generator-panel {
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-lg);
        padding: var(--spacing-md);
        display: flex;
        flex-direction: column;
        gap: var(--spacing-md);
    }

    .generator-meta {
        display: flex;
        align-items: flex-start;
        justify-content: space-between;
        gap: var(--spacing-sm);
    }

    .generator-desc {
        margin: 0;
        font-size: var(--font-size-sm);
        color: var(--text-secondary);
        line-height: 1.4;
    }

    .plugin-badge {
        flex-shrink: 0;
        padding: 2px var(--spacing-sm);
        border-radius: var(--radius-full);
        background: var(--surface-subtle);
        color: var(--text-subdued);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-medium);
    }

    .params-grid {
        display: grid;
        grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
        gap: var(--spacing-sm);
    }

    .param-field {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
    }

    .param-checkbox {
        justify-content: flex-end;
    }

    .checkbox-label {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-sm);
        font-size: var(--font-size-sm);
        color: var(--text-primary);
        cursor: pointer;
        min-height: 36px;
    }

    .field-label {
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        color: var(--text-secondary);
    }

    .field-input {
        width: 100%;
        box-sizing: border-box;
        padding: var(--spacing-sm) var(--spacing-md);
        border-radius: var(--radius-md);
        background: var(--bg-base);
        border: 1px solid var(--border-color);
        color: var(--text-primary);
        font-size: var(--font-size-sm);
        font-family: inherit;
    }

    .generate-action-row {
        display: flex;
        justify-content: flex-end;
    }

    .status-banner {
        padding: var(--spacing-sm) var(--spacing-md);
        border-radius: var(--radius-md);
        background: var(--surface-subtle);
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        font-size: var(--font-size-sm);
    }

    .manual-add-section,
    .preview-section {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
    }

    .search-results-list,
    .preview-list {
        display: flex;
        flex-direction: column;
        gap: 4px;
        max-height: 220px;
        overflow-y: auto;
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        padding: var(--spacing-xs);
        background: var(--bg-surface);
    }

    .preview-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
    }

    .text-action-btn {
        background: transparent;
        border: none;
        color: var(--text-subdued);
        font-size: var(--font-size-xs);
        cursor: pointer;
        padding: var(--spacing-xs);
    }

    .text-action-btn:hover {
        color: var(--text-primary);
    }

    .empty-preview {
        padding: var(--spacing-md);
        border: 1px dashed var(--border-color);
        border-radius: var(--radius-md);
        text-align: center;
        color: var(--text-subdued);
        font-size: var(--font-size-sm);
    }

    .track-row {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        padding: var(--spacing-xs) var(--spacing-sm);
        border-radius: var(--radius-sm);
    }

    .track-row:hover {
        background: var(--bg-highlight);
    }

    .track-index {
        width: 20px;
        text-align: center;
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .track-thumb {
        width: 32px;
        height: 32px;
        border-radius: var(--radius-sm);
        background: var(--bg-highlight);
        display: flex;
        align-items: center;
        justify-content: center;
        overflow: hidden;
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .track-thumb img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .track-row-info {
        flex: 1 1 auto;
        min-width: 0;
        display: flex;
        flex-direction: column;
    }

    .track-row-title {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-medium);
        color: var(--text-primary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .track-row-artist {
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .track-duration {
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .remove-track-btn,
    .btn-ghost-sm {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
        background: transparent;
        border: 1px solid transparent;
        border-radius: var(--radius-sm);
        color: var(--text-secondary);
        padding: var(--spacing-xs) var(--spacing-sm);
        font-size: var(--font-size-xs);
        cursor: pointer;
        flex-shrink: 0;
    }

    .remove-track-btn:hover,
    .btn-ghost-sm:hover:not(:disabled) {
        background: var(--surface-subtle-hover);
        color: var(--text-primary);
    }

    .btn-ghost-sm:disabled {
        opacity: 0.5;
        cursor: default;
    }

    .modal-footer {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--spacing-sm);
        padding: var(--spacing-md) var(--spacing-lg);
        border-top: 1px solid var(--border-color);
        background: var(--bg-surface);
    }

    .playlist-name-input {
        flex: 1 1 180px;
    }

    .footer-actions {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        flex-wrap: wrap;
    }

    .btn-primary,
    .btn-secondary {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        gap: var(--spacing-xs);
        padding: var(--spacing-sm) var(--spacing-md);
        min-height: 36px;
        border-radius: var(--radius-full);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        transition: opacity var(--transition-fast), background-color var(--transition-fast);
    }

    .btn-primary {
        background: var(--accent-primary);
        border: 1px solid var(--accent-primary);
        color: var(--text-on-accent);
    }

    .btn-secondary {
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        color: var(--text-primary);
    }

    .btn-primary:hover:not(:disabled),
    .btn-secondary:hover:not(:disabled) {
        opacity: 0.9;
    }

    .btn-primary:disabled,
    .btn-secondary:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    button:focus-visible,
    input:focus-visible,
    select:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: var(--radius-sm);
    }

    :global(html.layout-mobile) .generator-modal.mobile-menu-sheet {
        width: 100%;
        max-height: 88dvh;
        border-radius: var(--radius-xl) var(--radius-xl) 0 0;
    }

    :global(html.layout-mobile) .close-btn,
    :global(html.layout-mobile) .btn-primary,
    :global(html.layout-mobile) .btn-secondary {
        min-height: 44px;
    }
</style>
