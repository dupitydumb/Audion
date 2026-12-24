<script lang="ts">
    import { createEventDispatcher } from 'svelte';
    import {
        updateTrackMetadata,
        rescanMusic,
        isTauri,
        type Track,
        type TrackMetadataUpdatePayload,
    } from '$lib/api/tauri';
    import { loadLibrary } from '$lib/stores/library';
    import { isMobilePlatform } from '$lib/stores/mobile';
    import { appSettings } from '$lib/stores/settings';
    import { addToast } from '$lib/stores/toast';
    import { extractTrackYear } from '$lib/stores/smartPlaylists';
    import { getTrackGenre } from '$lib/utils/metadata';
    import BaseModal from '$lib/components/ui/BaseModal.svelte';
    import Icon from '$lib/components/Icon.svelte';

    export let open = false;
    export let selectedTracks: Track[] = [];

    const dispatch = createEventDispatcher<{ close: void; done: void }>();

    let activeTab: 'tags' | 'organize' = 'tags';

    // Batch Tag fields (empty = keep existing)
    let artistInput = '';
    let albumInput = '';
    let genreInput = '';
    let yearInput = '';
    let coverUrlInput = '';
    let writeToFile = false;
    let isSaving = false;
    let cancelRequested = false;
    let progressCurrent = 0;
    let progressTotal = 0;
    let failedItems: Array<{ title: string; error: string }> = [];
    let showFailedDetails = false;
    let wasOpen = false;

    // Pattern File Auto-Organizer
    let rootDir = '';
    let pattern = '{Artist}/{Year} - {Album}/{Track} - {Title}';
    const PATTERN_PRESETS = [
        { label: 'Artist / Year - Album / Track - Title', value: '{Artist}/{Year} - {Album}/{Track} - {Title}' },
        { label: 'Artist / Album / Track - Title', value: '{Artist}/{Album}/{Track} - {Title}' },
        { label: 'Genre / Artist / Track - Title', value: '{Genre}/{Artist}/{Track} - {Title}' },
        { label: 'Flat: Artist - Title', value: '{Artist} - {Title}' },
    ];
    let isOrganizing = false;

    $: if (open && !wasOpen) {
        wasOpen = true;
        artistInput = '';
        albumInput = '';
        genreInput = '';
        yearInput = '';
        coverUrlInput = '';
        writeToFile = $appSettings.writeMetadataToFile;
        cancelRequested = false;
        progressCurrent = 0;
        progressTotal = 0;
        failedItems = [];
        showFailedDetails = false;
        // Infer common root directory from first local track
        const firstLocal = selectedTracks.find((t) => (!t.source_type || t.source_type === 'local') && t.path);
        if (firstLocal && !rootDir) {
            const norm = firstLocal.path.replace(/\\/g, '/');
            const parts = norm.split('/');
            rootDir = parts.length > 3 ? parts.slice(0, -2).join('/') : parts.slice(0, -1).join('/');
        }
    } else if (!open && wasOpen) {
        wasOpen = false;
    }

    function commonValue(getter: (t: Track) => string): string {
        if (selectedTracks.length === 0) return '';
        const first = getter(selectedTracks[0]);
        return selectedTracks.every((t) => getter(t) === first) ? first : '<Mixed values — leave blank to keep>';
    }

    $: artistPlaceholder = commonValue((t) => t.artist || '');
    $: albumPlaceholder = commonValue((t) => t.album || '');
    $: genrePlaceholder = commonValue((t) => getTrackGenre(t) || '');
    $: externalSelectedCount = selectedTracks.length - localSelected.length;
    $: yearPlaceholder = commonValue((t) => String(extractTrackYear(t) ?? ''));

    async function handleApplyBatchTags() {
        if (selectedTracks.length === 0 || isSaving) return;
        const hasAnyChange = Boolean(
            artistInput.trim() || albumInput.trim() || genreInput.trim() || yearInput.trim() || coverUrlInput.trim(),
        );
        if (!hasAnyChange) {
            addToast('Enter at least one field to update', 'info');
            return;
        }

        isSaving = true;
        cancelRequested = false;
        progressCurrent = 0;
        progressTotal = selectedTracks.length;
        failedItems = [];
        showFailedDetails = false;
        let success = 0;
        let skipped = 0;

        for (const track of selectedTracks) {
            if (cancelRequested) {
                skipped = selectedTracks.length - progressCurrent;
                break;
            }
            if (track.id <= 0) {
                failedItems = [
                    ...failedItems,
                    { title: track.title || 'Untitled', error: 'Track is not saved in library' },
                ];
                progressCurrent++;
                continue;
            }
            try {
                let existingMeta: Record<string, unknown> = {};
                if (track.metadata_json) {
                    try {
                        existingMeta = JSON.parse(track.metadata_json) as Record<string, unknown>;
                    } catch {
                        existingMeta = {};
                    }
                }
                let metaTouched = false;
                if (genreInput.trim()) {
                    existingMeta.Genre = genreInput.trim();
                    metaTouched = true;
                }
                if (yearInput.trim()) {
                    existingMeta.Year = yearInput.trim();
                    existingMeta.RecordingDate = yearInput.trim();
                    metaTouched = true;
                }

                const payload: TrackMetadataUpdatePayload = {};
                if (artistInput.trim()) payload.artist = artistInput.trim();
                if (albumInput.trim()) payload.album = albumInput.trim();
                if (coverUrlInput.trim()) payload.cover_url = coverUrlInput.trim();
                if (metaTouched) payload.metadata_json = JSON.stringify(existingMeta);

                const trackIsLocal =
                    (!track.source_type || track.source_type === 'local') &&
                    Boolean(track.path) &&
                    !/^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(track.path);

                await updateTrackMetadata(track.id, payload, trackIsLocal && writeToFile);
                success++;
            } catch (err) {
                console.warn('[BatchTag] Failed to update track:', track.id, err);
                failedItems = [
                    ...failedItems,
                    {
                        title: track.title || `Track #${track.id}`,
                        error: err instanceof Error ? err.message : String(err),
                    },
                ];
            } finally {
                progressCurrent++;
            }
        }

        await loadLibrary();
        isSaving = false;
        const failed = failedItems.length;
        if (cancelRequested) {
            addToast(`Cancelled after ${success} updated (${skipped} skipped${failed ? `, ${failed} failed` : ''})`, 'info');
        } else if (failed === 0) {
            addToast(
                writeToFile && localSelected.length > 0
                    ? `Updated ${success} track${success === 1 ? '' : 's'} (wrote tags to ${localSelected.length} local file${localSelected.length === 1 ? '' : 's'})`
                    : `Updated metadata for ${success} track${success === 1 ? '' : 's'} in library`,
                'success',
            );
            dispatch('done');
            dispatch('close');
        } else {
            addToast(`Updated ${success} tracks (${failed} failed)`, 'error');
        }
    }

    function sanitizeSegment(str: string): string {
        return str
            .replace(/[<>:"/\\|?*\x00-\x1F]/g, '_')
            .replace(/\s+/g, ' ')
            .trim()
            .replace(/\.+$/, '') || 'Unknown';
    }

    function computeTargetPath(track: Track, baseDir: string, pat: string): string {
        const normOld = track.path.replace(/\\/g, '/');
        const ext = normOld.includes('.') ? normOld.slice(normOld.lastIndexOf('.')) : '';
        const year = extractTrackYear(track);
        const trackNum = track.track_number ? String(track.track_number).padStart(2, '0') : '00';
        const rendered = pat
            .replace(/\{Artist\}/gi, sanitizeSegment(track.artist || 'Unknown Artist'))
            .replace(/\{Album\}/gi, sanitizeSegment(track.album || 'Unknown Album'))
            .replace(/\{Title\}/gi, sanitizeSegment(track.title || 'Untitled'))
            .replace(/\{Genre\}/gi, sanitizeSegment(track.genre || 'Unknown Genre'))
            .replace(/\{Year\}/gi, year ? String(year) : '0000')
            .replace(/\{Track(?::02)?\}/gi, trackNum);
        const cleanBase = baseDir.replace(/\\/g, '/').replace(/\/+$/, '');
        const cleanRel = rendered.replace(/^\/+/, '');
        return `${cleanBase}/${cleanRel}${ext}`;
    }

    $: canAutoOrganize = isTauri() && !$isMobilePlatform;
    $: if (!canAutoOrganize && activeTab === 'organize') activeTab = 'tags';
    $: localSelected = selectedTracks.filter((t) => (!t.source_type || t.source_type === 'local') && t.path);

    $: organizePreview = localSelected.map((t) => {
        const oldPath = t.path.replace(/\\/g, '/');
        const newPath = computeTargetPath(t, rootDir || '.', pattern);
        return { track: t, oldPath, newPath, changed: oldPath !== newPath };
    });

    async function handleExecuteOrganize() {
        if (!canAutoOrganize) {
            addToast('File auto-organization is only available in the Audion desktop app', 'error');
            return;
        }
        const toMove = organizePreview.filter((item) => item.changed);
        if (toMove.length === 0) {
            addToast('All selected files already match this pattern', 'info');
            return;
        }
        isOrganizing = true;
        progressCurrent = 0;
        progressTotal = toMove.length;
        let moved = 0;
        let failed = 0;

        try {
            const { mkdir, rename } = await import('@tauri-apps/plugin-fs');
            for (const item of toMove) {
                try {
                    const targetDir = item.newPath.slice(0, item.newPath.lastIndexOf('/'));
                    if (targetDir) {
                        await mkdir(targetDir, { recursive: true });
                    }
                    await rename(item.oldPath, item.newPath);
                    moved++;
                } catch (err) {
                    console.warn('[AutoOrganize] Move failed:', item.oldPath, '->', item.newPath, err);
                    failed++;
                } finally {
                    progressCurrent++;
                }
            }
            if (moved > 0) {
                await rescanMusic();
                await loadLibrary();
            }
            addToast(
                failed === 0
                    ? `Organized ${moved} file${moved === 1 ? '' : 's'} and refreshed library`
                    : `Organized ${moved} files (${failed} failed — check folder permissions)`,
                failed === 0 ? 'success' : 'error',
            );
            if (failed === 0) {
                dispatch('done');
                dispatch('close');
            }
        } catch (err) {
            addToast(`Auto-organize failed: ${err instanceof Error ? err.message : String(err)}`, 'error');
        } finally {
            isOrganizing = false;
        }
    }
</script>

<BaseModal
    {open}
    maxWidth="680px"
    ariaLabel="Batch Tag Editor and Auto-Organizer"
    canClose={!isSaving && !isOrganizing}
    on:close={() => dispatch('close')}
>
    <div slot="header" class="bm-title">
        <Icon name="tag" size={18} />
        <h2>Batch Edit ({selectedTracks.length} track{selectedTracks.length === 1 ? '' : 's'})</h2>
    </div>

    <div slot="subheader" class="bm-tabs" role="tablist">
                <button
                    class="bm-tab"
                    class:active={activeTab === 'tags'}
                    on:click={() => (activeTab = 'tags')}
                    role="tab"
                    aria-selected={activeTab === 'tags'}
                >
                    <Icon name="edit" size={14} />
                    <span>Batch Tag Editor</span>
                </button>
                {#if canAutoOrganize}
                <button
                    class="bm-tab"
                    class:active={activeTab === 'organize'}
                    on:click={() => (activeTab = 'organize')}
                    role="tab"
                    aria-selected={activeTab === 'organize'}
                >
                    <Icon name="folder" size={14} />
                    <span>Pattern Auto-Organizer</span>
                </button>
                {/if}
            </div>

            <div class="bm-body">
                {#if activeTab === 'tags'}
                    <p class="hint">
                        Leave any field blank to keep each track's existing value.
                        {#if externalSelectedCount > 0}
                            Selection includes <strong>{localSelected.length}</strong> local and <strong>{externalSelectedCount}</strong> external/streaming track{externalSelectedCount === 1 ? '' : 's'} (DB-only).
                        {/if}
                    </p>
                    {#if localSelected.length > 0}
                        <label class="write-file-toggle">
                            <input type="checkbox" bind:checked={writeToFile} disabled={isSaving} />
                            <span>Also write tags to audio files on disk ({localSelected.length} local)</span>
                        </label>
                    {/if}
                    <div class="form-grid">
                        <div class="field">
                            <label for="bm-artist">Artist</label>
                            <input id="bm-artist" type="text" bind:value={artistInput} placeholder={artistPlaceholder || 'Keep existing'} />
                        </div>
                        <div class="field">
                            <label for="bm-album">Album</label>
                            <input id="bm-album" type="text" bind:value={albumInput} placeholder={albumPlaceholder || 'Keep existing'} />
                        </div>
                        <div class="field">
                            <label for="bm-genre">Genre</label>
                            <input id="bm-genre" type="text" bind:value={genreInput} placeholder={genrePlaceholder || 'Keep existing'} />
                        </div>
                        <div class="field">
                            <label for="bm-year">Year</label>
                            <input id="bm-year" type="text" bind:value={yearInput} placeholder={yearPlaceholder || 'e.g. 2024'} />
                        </div>
                        <div class="field full">
                            <label for="bm-cover">Cover Image URL (optional)</label>
                            <input id="bm-cover" type="text" bind:value={coverUrlInput} placeholder="https://... (leave blank to keep)" />
                        </div>
                    </div>
                {:else}
                    <p class="hint">
                        Dry-run preview before moving files on disk. Supported tokens: <code>{'{Artist}'}</code>, <code>{'{Album}'}</code>, <code>{'{Year}'}</code>, <code>{'{Genre}'}</code>, <code>{'{Track}'}</code>, <code>{'{Title}'}</code>.
                    </p>
                    <div class="form-grid">
                        <div class="field full">
                            <label for="bm-root">Target Root Folder</label>
                            <input id="bm-root" type="text" bind:value={rootDir} placeholder="/path/to/Music" />
                        </div>
                        <div class="field full">
                            <label for="bm-pattern">Naming Pattern</label>
                            <input id="bm-pattern" type="text" bind:value={pattern} />
                            <div class="preset-chips">
                                {#each PATTERN_PRESETS as p}
                                    <button type="button" class="chip" on:click={() => (pattern = p.value)}>
                                        {p.label}
                                    </button>
                                {/each}
                            </div>
                        </div>
                    </div>

                    <div class="diff-list">
                        <div class="diff-header">
                            Dry-Run Preview ({organizePreview.filter((x) => x.changed).length} of {organizePreview.length} will move)
                        </div>
                        {#each organizePreview.slice(0, 25) as item (item.track.id)}
                            <div class="diff-row" class:unchanged={!item.changed}>
                                <div class="diff-old" title={item.oldPath}>− {item.oldPath}</div>
                                <div class="diff-new" title={item.newPath}>+ {item.newPath}</div>
                            </div>
                        {/each}
                        {#if organizePreview.length > 25}
                            <div class="diff-more">...and {organizePreview.length - 25} more files</div>
                        {/if}
                    </div>
                {/if}

                {#if isSaving || isOrganizing}
                    <div class="progress-bar-wrap">
                        <div class="progress-bar-fill" style="width: {progressTotal ? Math.round((progressCurrent / progressTotal) * 100) : 0}%"></div>
                    </div>
                    <span class="progress-text">Processing {progressCurrent} / {progressTotal}...</span>
                {/if}

                {#if failedItems.length > 0 && !isSaving}
                    <div class="failed-box">
                        <button
                            type="button"
                            class="failed-toggle"
                            on:click={() => (showFailedDetails = !showFailedDetails)}
                        >
                            <span>{failedItems.length} track{failedItems.length === 1 ? '' : 's'} failed to update</span>
                            <Icon name={showFailedDetails ? 'chevron-up' : 'chevron-down'} size={14} />
                        </button>
                        {#if showFailedDetails}
                            <ul class="failed-list">
                                {#each failedItems as f}
                                    <li><strong>{f.title}</strong>: {f.error}</li>
                                {/each}
                            </ul>
                        {/if}
                    </div>
                {/if}
            </div>

    <svelte:fragment slot="footer">
        {#if isSaving}
            <button class="btn-secondary" on:click={() => (cancelRequested = true)} disabled={cancelRequested}>
                {cancelRequested ? 'Stopping...' : 'Stop Batch'}
            </button>
        {:else}
            <button class="btn-secondary" on:click={() => dispatch('close')} disabled={isOrganizing}>
                Cancel
            </button>
        {/if}
        {#if activeTab === 'tags'}
            <button class="btn-primary" on:click={handleApplyBatchTags} disabled={isSaving || selectedTracks.length === 0}>
                <Icon name="check" size={15} />
                <span>{isSaving ? 'Saving...' : `Apply to ${selectedTracks.length} Tracks`}</span>
            </button>
        {:else}
            <button
                class="btn-primary"
                on:click={handleExecuteOrganize}
                disabled={isOrganizing || organizePreview.filter((x) => x.changed).length === 0}
            >
                <Icon name="folder" size={15} />
                <span>{isOrganizing ? 'Moving...' : `Organize ${organizePreview.filter((x) => x.changed).length} Files`}</span>
            </button>
        {/if}
    </svelte:fragment>
</BaseModal>

<style>
    .bm-title {
        display: flex;
        align-items: center;
        gap: 8px;
        color: var(--accent-primary);
    }

    .bm-title h2 {
        margin: 0;
        font-size: 1.05rem;
        color: var(--text-primary);
    }

    .bm-tabs {
        display: flex;
        gap: 6px;
        padding: 10px 20px 0;
        border-bottom: 1px solid var(--border-color);
    }

    .bm-tab {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 8px 14px;
        border: none;
        border-bottom: 2px solid transparent;
        background: transparent;
        color: var(--text-secondary);
        font-size: 0.85rem;
        font-weight: 600;
        cursor: pointer;
    }

    .bm-tab.active {
        color: var(--accent-primary);
        border-bottom-color: var(--accent-primary);
    }

    .bm-body {
        display: flex;
        flex-direction: column;
        gap: 14px;
    }

    .write-file-toggle {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        font-size: 0.82rem;
        color: var(--text-primary);
        cursor: pointer;
    }

    .failed-box {
        border: 1px solid rgba(248, 113, 113, 0.35);
        background: rgba(248, 113, 113, 0.08);
        border-radius: 8px;
        padding: 8px 10px;
    }

    .failed-toggle {
        width: 100%;
        display: flex;
        align-items: center;
        justify-content: space-between;
        background: transparent;
        border: none;
        color: #f87171;
        font-size: 0.82rem;
        font-weight: 600;
        cursor: pointer;
        padding: 0;
    }

    .failed-list {
        margin: 8px 0 0;
        padding-left: 16px;
        font-size: 0.76rem;
        color: var(--text-secondary);
        max-height: 120px;
        overflow-y: auto;
    }

    .hint {
        margin: 0;
        font-size: 0.82rem;
        color: var(--text-secondary);
    }

    .form-grid {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: 12px;
    }

    .field {
        display: flex;
        flex-direction: column;
        gap: 5px;
    }

    .field.full {
        grid-column: 1 / -1;
    }

    label {
        font-size: 0.78rem;
        font-weight: 600;
        color: var(--text-secondary);
    }

    input {
        padding: 8px 10px;
        border-radius: 8px;
        border: 1px solid var(--border-color);
        background: var(--bg-surface);
        color: var(--text-primary);
        font-size: 0.86rem;
    }

    .preset-chips {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
        margin-top: 4px;
    }

    .chip {
        padding: 4px 9px;
        border-radius: 999px;
        border: 1px solid var(--border-color);
        background: var(--bg-surface);
        color: var(--text-secondary);
        font-size: 0.74rem;
        cursor: pointer;
    }

    .chip:hover {
        color: var(--text-primary);
        border-color: var(--accent-primary);
    }

    .diff-list {
        border: 1px solid var(--border-color);
        border-radius: 10px;
        overflow: hidden;
        max-height: 220px;
        overflow-y: auto;
        font-family: monospace;
        font-size: 0.74rem;
    }

    .diff-header {
        padding: 8px 12px;
        background: var(--bg-surface);
        font-family: inherit;
        font-weight: 600;
        color: var(--text-secondary);
    }

    .diff-row {
        padding: 7px 12px;
        border-top: 1px solid var(--border-color);
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .diff-row.unchanged {
        opacity: 0.5;
    }

    .diff-old {
        color: #f87171;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .diff-new {
        color: #4ade80;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .diff-more {
        padding: 8px 12px;
        color: var(--text-secondary);
        text-align: center;
    }

    .progress-bar-wrap {
        height: 6px;
        border-radius: 999px;
        background: var(--surface-subtle);
        overflow: hidden;
    }

    .progress-bar-fill {
        height: 100%;
        background: var(--accent-primary);
        transition: width 0.15s ease;
    }

    .progress-text {
        font-size: 0.78rem;
        color: var(--text-secondary);
    }

    .btn-secondary,
    .btn-primary {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 8px 16px;
        border-radius: 999px;
        font-size: 0.85rem;
        font-weight: 600;
        cursor: pointer;
        border: none;
    }

    .btn-secondary {
        background: var(--bg-surface);
        color: var(--text-primary);
    }

    .btn-primary {
        background: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
    }

    .btn-primary:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    @media (max-width: 640px) {
        .form-grid {
            grid-template-columns: 1fr;
        }
    }
</style>
