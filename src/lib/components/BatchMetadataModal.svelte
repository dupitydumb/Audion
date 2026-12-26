<script lang="ts">
    import { createEventDispatcher } from 'svelte';
    import {
        updateTrackMetadata,
        rescanMusic,
        isTauri,
        fingerprintAndIdentifyTrack,
        lookupTrackMetadataAll,
        organizeTrackFile,
        type Track,
        type TrackMetadataUpdatePayload,
        type MultiProviderEnrichment,
    } from '$lib/api/tauri';
    import { loadLibrary } from '$lib/stores/library';
    import { isMobilePlatform } from '$lib/stores/mobile';
    import { appSettings } from '$lib/stores/settings';
    import { addToast } from '$lib/stores/toast';
    import { extractTrackYear } from '$lib/stores/smartPlaylists';
    import { getTrackGenre } from '$lib/utils/metadata';
    import {
        ORGANIZER_PATTERN_PRESETS,
        buildOrganizePlan,
        groupTrackIndicesByFolder,
        pickClusterReleaseId,
        isMovableLocalTrack,
    } from '$lib/utils/fileOrganizer';
    import BaseModal from '$lib/components/ui/BaseModal.svelte';
    import Icon from '$lib/components/Icon.svelte';

    export let open = false;
    export let selectedTracks: Track[] = [];

    const dispatch = createEventDispatcher<{ close: void; done: void }>();

    let activeTab: 'tags' | 'autotag' | 'organize' = 'tags';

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

    // Auto-Tag (AcoustID + Multi-Provider Enricher) state
    type AutoTagMode = 'fingerprint' | 'text';
    interface AutoTagItem {
        track: Track;
        status: 'pending' | 'matched' | 'nomatch' | 'error';
        selected: boolean;
        score: number | null;
        providers: string[];
        enrichment: MultiProviderEnrichment | null;
        error?: string;
    }
    let autoTagMode: AutoTagMode = 'fingerprint';
    let clusterByFolder = true;
    let isAutoTagging = false;
    let autoTagResults: AutoTagItem[] = [];

    // Pattern File Auto-Organizer
    let rootDir = '';
    let pattern = ORGANIZER_PATTERN_PRESETS[0].value;
    let autoResolveCollisions = false;
    let moveSidecars = true;
    let pruneEmptyDirs = true;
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
        autoTagResults = [];
        isAutoTagging = false;
        // Default to text lookup if user has not configured an AcoustID key yet
        autoTagMode = $appSettings.acoustIdApiKey?.trim() ? 'fingerprint' : 'text';
        // Infer common root directory from first local track
        const firstLocal = selectedTracks.find((t) => isTrackLocal(t));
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

    $: isBusy = isSaving || isOrganizing || isAutoTagging;
    $: artistPlaceholder = commonValue((t) => t.artist || '');
    $: albumPlaceholder = commonValue((t) => t.album || '');
    $: genrePlaceholder = commonValue((t) => getTrackGenre(t) || '');
    $: externalSelectedCount = selectedTracks.length - localSelected.length;
    $: yearPlaceholder = commonValue((t) => String(extractTrackYear(t) ?? ''));
    $: enabledBuiltInEnrichers = (
        ['musicbrainz', 'deezer', 'itunes', 'discogs'] as const
    ).filter((id) => $appSettings.metadataEnricherProviders?.[id] !== false);
    $: matchedSelectedCount = autoTagResults.filter((r) => r.status === 'matched' && r.selected).length;

    function isTrackLocal(track: Track): boolean {
        return isMovableLocalTrack(track);
    }

    function trackDisplayLabel(track: Track): string {
        if (track.title?.trim()) {
            return track.artist?.trim() ? `${track.artist} — ${track.title}` : track.title;
        }
        const norm = (track.path || '').replace(/\\/g, '/');
        return norm.slice(norm.lastIndexOf('/') + 1) || `Track #${track.id}`;
    }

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

                await updateTrackMetadata(track.id, payload, isTrackLocal(track) && writeToFile);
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

    // ── Batch Auto-Tag (AcoustID Fingerprinting + Multi-Provider Enricher) ───

    async function handleScanAutoTag() {
        if (isAutoTagging || selectedTracks.length === 0) return;
        if ($appSettings.offlineMode) {
            addToast('Auto-Tag is unavailable in Offline Mode', 'info');
            return;
        }
        const apiKey = $appSettings.acoustIdApiKey?.trim() || '';
        if (autoTagMode === 'fingerprint' && !apiKey) {
            addToast('Add a free AcoustID API key in Settings → Storage & Metadata, or switch to Text Lookup', 'info');
            return;
        }

        isAutoTagging = true;
        cancelRequested = false;
        progressCurrent = 0;
        progressTotal = selectedTracks.length;
        autoTagResults = selectedTracks.map((track) => ({
            track,
            status: 'pending',
            selected: false,
            score: null,
            providers: [],
            enrichment: null,
        }));

        const folderGroups = clusterByFolder
            ? groupTrackIndicesByFolder(selectedTracks)
            : new Map([['__all__', selectedTracks.map((_, i) => i)]]);

        let matchedCount = 0;

        for (const indices of folderGroups.values()) {
            const folderCandidateReleases: string[][] = [];

            for (const idx of indices) {
                if (cancelRequested) break;
                const track = selectedTracks[idx];
                try {
                    if (autoTagMode === 'fingerprint') {
                        if (!isTrackLocal(track)) {
                            autoTagResults[idx] = {
                                ...autoTagResults[idx],
                                status: 'error',
                                error: 'Audio fingerprinting requires a local file',
                            };
                            autoTagResults = autoTagResults;
                            progressCurrent++;
                            continue;
                        }
                        const preferredRelease = clusterByFolder
                            ? pickClusterReleaseId(folderCandidateReleases)
                            : null;
                        const res = await fingerprintAndIdentifyTrack(
                            track.path,
                            apiKey,
                            track.duration ? Math.round(track.duration) : null,
                            preferredRelease,
                            enabledBuiltInEnrichers,
                        );
                        if (res.candidate_release_ids.length > 0) {
                            folderCandidateReleases.push(res.candidate_release_ids);
                        }
                        if (res.found && res.enrichment.found) {
                            autoTagResults[idx] = {
                                track,
                                status: 'matched',
                                selected: true,
                                score: res.score,
                                providers: res.enrichment.providers_matched,
                                enrichment: res.enrichment,
                            };
                            matchedCount++;
                        } else {
                            autoTagResults[idx] = {
                                ...autoTagResults[idx],
                                status: 'nomatch',
                                selected: false,
                            };
                        }
                    } else {
                        const artist = track.artist?.trim() || '';
                        const title = track.title?.trim() || '';
                        if (!artist || !title) {
                            autoTagResults[idx] = {
                                ...autoTagResults[idx],
                                status: 'error',
                                error: 'Missing Artist or Title (use AcoustID Fingerprint mode)',
                            };
                            autoTagResults = autoTagResults;
                            progressCurrent++;
                            continue;
                        }
                        const res = await lookupTrackMetadataAll(
                            artist,
                            title,
                            track.album ?? null,
                            enabledBuiltInEnrichers,
                        );
                        if (res.found) {
                            autoTagResults[idx] = {
                                track,
                                status: 'matched',
                                selected: true,
                                score: null,
                                providers: res.providers_matched,
                                enrichment: res,
                            };
                            matchedCount++;
                        } else {
                            autoTagResults[idx] = {
                                ...autoTagResults[idx],
                                status: 'nomatch',
                                selected: false,
                            };
                        }
                    }
                } catch (err) {
                    autoTagResults[idx] = {
                        ...autoTagResults[idx],
                        status: 'error',
                        selected: false,
                        error: err instanceof Error ? err.message : String(err),
                    };
                } finally {
                    autoTagResults = autoTagResults;
                    progressCurrent++;
                }
            }
            if (cancelRequested) break;
        }

        isAutoTagging = false;
        addToast(
            cancelRequested
                ? `Stopped scan (${matchedCount} matched so far)`
                : `Matched ${matchedCount} of ${selectedTracks.length} track${selectedTracks.length === 1 ? '' : 's'}`,
            matchedCount > 0 ? 'success' : 'info',
        );
    }

    async function handleApplyAutoTagResults() {
        const toApply = autoTagResults.filter((r) => r.status === 'matched' && r.selected && r.enrichment);
        if (toApply.length === 0 || isSaving) return;

        isSaving = true;
        cancelRequested = false;
        progressCurrent = 0;
        progressTotal = toApply.length;
        failedItems = [];
        showFailedDetails = false;
        let applied = 0;

        for (const item of toApply) {
            if (cancelRequested) break;
            const track = item.track;
            const enr = item.enrichment!;
            if (track.id <= 0) {
                failedItems = [
                    ...failedItems,
                    { title: trackDisplayLabel(track), error: 'Track is not saved in library' },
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

                const payload: TrackMetadataUpdatePayload = {};
                let metaTouched = false;

                for (const [key, field] of Object.entries(enr.fields)) {
                    if (key === 'Rating' || key === 'AcoustIdFingerprint') continue;
                    const val = field?.value?.trim();
                    if (!val) continue;
                    if (key === 'title') {
                        payload.title = val;
                    } else if (key === 'artist') {
                        payload.artist = val;
                    } else if (key === 'album') {
                        payload.album = val;
                    } else if (key === 'track_number') {
                        const n = parseInt(val, 10);
                        if (!Number.isNaN(n) && n > 0) payload.track_number = n;
                    } else if (key === 'disc_number') {
                        const n = parseInt(val, 10);
                        if (!Number.isNaN(n) && n > 0) payload.disc_number = n;
                    } else {
                        existingMeta[key] = val;
                        metaTouched = true;
                    }
                }
                if (enr.cover_url?.trim()) {
                    payload.cover_url = enr.cover_url.trim();
                }
                if (metaTouched) {
                    payload.metadata_json = JSON.stringify(existingMeta);
                }

                await updateTrackMetadata(track.id, payload, isTrackLocal(track) && writeToFile);
                applied++;
            } catch (err) {
                failedItems = [
                    ...failedItems,
                    {
                        title: trackDisplayLabel(track),
                        error: err instanceof Error ? err.message : String(err),
                    },
                ];
            } finally {
                progressCurrent++;
            }
        }

        await loadLibrary();
        isSaving = false;
        if (failedItems.length === 0) {
            addToast(
                writeToFile
                    ? `Auto-tagged ${applied} track${applied === 1 ? '' : 's'} and wrote tags to disk`
                    : `Auto-tagged ${applied} track${applied === 1 ? '' : 's'} in library`,
                'success',
            );
            dispatch('done');
            if (!canAutoOrganize) {
                dispatch('close');
            }
        } else {
            addToast(`Auto-tagged ${applied} tracks (${failedItems.length} failed)`, 'error');
        }
    }

    // ── Pattern Auto-Organizer (Desktop) ─────────────────────────────────────

    $: canAutoOrganize = isTauri() && !$isMobilePlatform;
    $: if (!canAutoOrganize && activeTab === 'organize') activeTab = 'tags';
    $: localSelected = selectedTracks.filter((t) => isTrackLocal(t));
    $: organizePlan = buildOrganizePlan(localSelected, rootDir || '.', pattern, autoResolveCollisions);

    async function handleExecuteOrganize() {
        if (!canAutoOrganize) {
            addToast('File auto-organization is only available in the Audion desktop app', 'error');
            return;
        }
        if (organizePlan.collisionCount > 0) {
            addToast('Resolve filename collisions (or enable auto-numbering) before organizing', 'error');
            return;
        }
        const toMove = organizePlan.items.filter((item) => item.changed);
        if (toMove.length === 0) {
            addToast('All selected files already match this pattern', 'info');
            return;
        }
        isOrganizing = true;
        cancelRequested = false;
        progressCurrent = 0;
        progressTotal = toMove.length;
        failedItems = [];
        showFailedDetails = false;
        let moved = 0;
        let sidecarCount = 0;
        let prunedCount = 0;

        try {
            for (const item of toMove) {
                if (cancelRequested) break;
                try {
                    const res = await organizeTrackFile(
                        item.oldPath,
                        item.newPath,
                        rootDir || '.',
                        moveSidecars,
                        pruneEmptyDirs,
                    );
                    if (res.moved) moved++;
                    sidecarCount += res.sidecars_moved.length;
                    prunedCount += res.pruned_dirs;
                } catch (err) {
                    console.warn('[AutoOrganize] Move failed:', item.oldPath, '->', item.newPath, err);
                    failedItems = [
                        ...failedItems,
                        {
                            title: trackDisplayLabel(item.track),
                            error: err instanceof Error ? err.message : String(err),
                        },
                    ];
                } finally {
                    progressCurrent++;
                }
            }
            if (moved > 0) {
                await rescanMusic();
                await loadLibrary();
            }
            const extras: string[] = [];
            if (sidecarCount > 0) extras.push(`${sidecarCount} sidecar${sidecarCount === 1 ? '' : 's'}`);
            if (prunedCount > 0) extras.push(`${prunedCount} empty folder${prunedCount === 1 ? '' : 's'} cleaned`);
            const suffix = extras.length > 0 ? ` (${extras.join(', ')})` : '';
            addToast(
                failedItems.length === 0
                    ? `Organized ${moved} file${moved === 1 ? '' : 's'}${suffix}`
                    : `Organized ${moved} files (${failedItems.length} failed)`,
                failedItems.length === 0 ? 'success' : 'error',
            );
            if (failedItems.length === 0) {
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
    maxWidth="740px"
    ariaLabel="Batch Tag Editor, Auto-Tagger, and Auto-Organizer"
    canClose={!isBusy}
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
            disabled={isBusy}
            role="tab"
            aria-selected={activeTab === 'tags'}
        >
            <Icon name="edit" size={14} />
            <span>Batch Tags</span>
        </button>
        <button
            class="bm-tab"
            class:active={activeTab === 'autotag'}
            on:click={() => (activeTab = 'autotag')}
            disabled={isBusy}
            role="tab"
            aria-selected={activeTab === 'autotag'}
        >
            <Icon name="activity" size={14} />
            <span>Auto-Tag (AcoustID)</span>
        </button>
        {#if canAutoOrganize}
            <button
                class="bm-tab"
                class:active={activeTab === 'organize'}
                on:click={() => (activeTab = 'organize')}
                disabled={isBusy}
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
        {:else if activeTab === 'autotag'}
            <p class="hint">
                Identify untagged or messy songs in batch via Chromaprint audio fingerprinting (AcoustID → MusicBrainz + enrichers) or text lookup. Review matches before applying.
            </p>
            <div class="autotag-controls">
                <div class="mode-pills">
                    <button
                        type="button"
                        class="chip"
                        class:active={autoTagMode === 'fingerprint'}
                        disabled={isBusy}
                        on:click={() => (autoTagMode = 'fingerprint')}
                    >
                        Audio Fingerprint (AcoustID)
                    </button>
                    <button
                        type="button"
                        class="chip"
                        class:active={autoTagMode === 'text'}
                        disabled={isBusy}
                        on:click={() => (autoTagMode = 'text')}
                    >
                        Text Lookup (No Key)
                    </button>
                </div>
                <div class="toggle-stack">
                    {#if autoTagMode === 'fingerprint'}
                        <label class="write-file-toggle">
                            <input type="checkbox" bind:checked={clusterByFolder} disabled={isBusy} />
                            <span>Cluster tracks by folder (match shared MusicBrainz album release)</span>
                        </label>
                    {/if}
                    {#if localSelected.length > 0}
                        <label class="write-file-toggle">
                            <input type="checkbox" bind:checked={writeToFile} disabled={isBusy} />
                            <span>Write matched tags into audio files on disk ({localSelected.length} local)</span>
                        </label>
                    {/if}
                </div>
            </div>

            {#if autoTagMode === 'fingerprint' && !$appSettings.acoustIdApiKey?.trim()}
                <div class="warn-banner">
                    <Icon name="alert-triangle" size={15} />
                    <span>Add a free AcoustID client key in <strong>Settings → Storage &amp; Metadata</strong> to enable audio fingerprinting, or switch to <strong>Text Lookup</strong>.</span>
                </div>
            {/if}

            {#if autoTagResults.length > 0}
                <div class="autotag-list">
                    <div class="diff-header">
                        Match Preview ({autoTagResults.filter((r) => r.status === 'matched').length} matched of {autoTagResults.length})
                    </div>
                    {#each autoTagResults as item (item.track.id)}
                        <div class="autotag-row" class:dim={item.status === 'nomatch' || item.status === 'error'}>
                            {#if item.status === 'matched'}
                                <input type="checkbox" bind:checked={item.selected} disabled={isBusy} />
                            {:else}
                                <span class="status-dot" class:err={item.status === 'error'}></span>
                            {/if}
                            <div class="autotag-info">
                                <div class="autotag-orig">{trackDisplayLabel(item.track)}</div>
                                {#if item.status === 'matched' && item.enrichment}
                                    <div class="autotag-match">
                                        → <strong>{item.enrichment.fields.artist?.value || item.track.artist || 'Unknown'}</strong>
                                        — {item.enrichment.fields.title?.value || item.track.title || 'Untitled'}
                                        {#if item.enrichment.fields.album?.value}
                                            <span class="autotag-album">({item.enrichment.fields.album.value})</span>
                                        {/if}
                                    </div>
                                    <div class="autotag-badges">
                                        {#if item.score !== null}
                                            <span class="mini-badge score">{Math.round(item.score * 100)}%</span>
                                        {/if}
                                        {#each item.providers as prov}
                                            <span class="mini-badge">{prov}</span>
                                        {/each}
                                    </div>
                                {:else if item.status === 'pending'}
                                    <div class="autotag-sub">Waiting…</div>
                                {:else if item.status === 'nomatch'}
                                    <div class="autotag-sub">No match found</div>
                                {:else if item.status === 'error'}
                                    <div class="autotag-sub err-text">{item.error}</div>
                                {/if}
                            </div>
                        </div>
                    {/each}
                </div>
            {/if}
        {:else}
            <p class="hint">
                Dry-run preview before moving files on disk. Tokens: <code>{'{AlbumArtist}'}</code>, <code>{'{Artist}'}</code>, <code>{'{Album}'}</code>, <code>{'{Year}'}</code>, <code>{'{Disc}'}</code>, <code>{'{Track}'}</code>, <code>{'{Title}'}</code>, <code>{'{Genre}'}</code>, <code>{'{Format}'}</code>, <code>{'{Label}'}</code>. Wrap optional parts in <code>[...]</code>.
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
                        {#each ORGANIZER_PATTERN_PRESETS as p}
                            <button type="button" class="chip" on:click={() => (pattern = p.value)}>
                                {p.label}
                            </button>
                        {/each}
                    </div>
                </div>
            </div>

            <div class="toggle-stack">
                <label class="write-file-toggle">
                    <input type="checkbox" bind:checked={moveSidecars} disabled={isOrganizing} />
                    <span>Move matching <code>.lrc</code> / <code>.txt</code> lyrics sidecar files</span>
                </label>
                <label class="write-file-toggle">
                    <input type="checkbox" bind:checked={pruneEmptyDirs} disabled={isOrganizing} />
                    <span>Remove empty source folders after moving</span>
                </label>
                <label class="write-file-toggle">
                    <input type="checkbox" bind:checked={autoResolveCollisions} disabled={isOrganizing} />
                    <span>Auto-number duplicate target filenames <code>(2)</code></span>
                </label>
            </div>

            {#if organizePlan.collisionCount > 0}
                <div class="warn-banner">
                    <Icon name="alert-triangle" size={15} />
                    <span>{organizePlan.collisionCount} files resolve to duplicate target paths. Adjust your pattern or enable auto-numbering before organizing.</span>
                </div>
            {/if}

            <div class="diff-list">
                <div class="diff-header">
                    Dry-Run Preview ({organizePlan.moveCount} of {organizePlan.items.length} will move)
                </div>
                {#each organizePlan.items.slice(0, 25) as item (item.track.id)}
                    <div class="diff-row" class:unchanged={!item.changed} class:collision={item.hasCollision}>
                        <div class="diff-old" title={item.oldPath}>− {item.oldPath}</div>
                        <div class="diff-new" title={item.newPath}>+ {item.newPath}</div>
                    </div>
                {/each}
                {#if organizePlan.items.length > 25}
                    <div class="diff-more">...and {organizePlan.items.length - 25} more files</div>
                {/if}
            </div>
        {/if}

        {#if isBusy}
            <div class="progress-bar-wrap">
                <div class="progress-bar-fill" style="width: {progressTotal ? Math.round((progressCurrent / progressTotal) * 100) : 0}%"></div>
            </div>
            <span class="progress-text">Processing {progressCurrent} / {progressTotal}...</span>
        {/if}

        {#if failedItems.length > 0 && !isBusy}
            <div class="failed-box">
                <button
                    type="button"
                    class="failed-toggle"
                    on:click={() => (showFailedDetails = !showFailedDetails)}
                >
                    <span>{failedItems.length} track{failedItems.length === 1 ? '' : 's'} failed</span>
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
        {#if isBusy}
            <button class="btn-secondary" on:click={() => (cancelRequested = true)} disabled={cancelRequested}>
                {cancelRequested ? 'Stopping...' : 'Stop'}
            </button>
        {:else}
            <button class="btn-secondary" on:click={() => dispatch('close')}>
                Cancel
            </button>
        {/if}

        {#if activeTab === 'tags'}
            <button class="btn-primary" on:click={handleApplyBatchTags} disabled={isBusy || selectedTracks.length === 0}>
                <Icon name="check" size={15} />
                <span>{isSaving ? 'Saving...' : `Apply to ${selectedTracks.length} Tracks`}</span>
            </button>
        {:else if activeTab === 'autotag'}
            <button
                class="btn-secondary"
                on:click={handleScanAutoTag}
                disabled={isBusy || selectedTracks.length === 0 || $appSettings.offlineMode}
            >
                <Icon name={isAutoTagging ? 'loader' : 'sparkles'} size={15} />
                <span>{isAutoTagging ? 'Scanning...' : autoTagResults.length > 0 ? 'Rescan' : `Scan ${selectedTracks.length} Tracks`}</span>
            </button>
            <button
                class="btn-primary"
                on:click={handleApplyAutoTagResults}
                disabled={isBusy || matchedSelectedCount === 0}
            >
                <Icon name="check" size={15} />
                <span>{isSaving ? 'Applying...' : `Apply ${matchedSelectedCount} Matched`}</span>
            </button>
        {:else}
            <button
                class="btn-primary"
                on:click={handleExecuteOrganize}
                disabled={isBusy || organizePlan.moveCount === 0 || organizePlan.collisionCount > 0}
            >
                <Icon name="folder" size={15} />
                <span>{isOrganizing ? 'Moving...' : `Organize ${organizePlan.moveCount} Files`}</span>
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
        overflow-x: auto;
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
        white-space: nowrap;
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

    .toggle-stack {
        display: flex;
        flex-direction: column;
        gap: 6px;
    }

    .autotag-controls {
        display: flex;
        flex-direction: column;
        gap: 10px;
    }

    .mode-pills {
        display: flex;
        flex-wrap: wrap;
        gap: 8px;
    }

    .warn-banner {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 8px 12px;
        border-radius: 8px;
        border: 1px solid rgba(251, 191, 36, 0.4);
        background: rgba(251, 191, 36, 0.1);
        color: #fbbf24;
        font-size: 0.8rem;
    }

    .autotag-list {
        border: 1px solid var(--border-color);
        border-radius: 10px;
        overflow: hidden;
        max-height: 250px;
        overflow-y: auto;
    }

    .autotag-row {
        display: flex;
        align-items: flex-start;
        gap: 10px;
        padding: 8px 12px;
        border-top: 1px solid var(--border-color);
        font-size: 0.8rem;
    }

    .autotag-row.dim {
        opacity: 0.6;
    }

    .status-dot {
        width: 10px;
        height: 10px;
        border-radius: 50%;
        background: var(--text-secondary);
        margin-top: 5px;
        flex-shrink: 0;
    }

    .status-dot.err {
        background: #f87171;
    }

    .autotag-info {
        display: flex;
        flex-direction: column;
        gap: 3px;
        min-width: 0;
        flex: 1;
    }

    .autotag-orig {
        color: var(--text-secondary);
        font-size: 0.76rem;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .autotag-match {
        color: var(--text-primary);
    }

    .autotag-album {
        color: var(--text-secondary);
    }

    .autotag-badges {
        display: flex;
        flex-wrap: wrap;
        gap: 5px;
        margin-top: 2px;
    }

    .mini-badge {
        padding: 1px 7px;
        border-radius: 999px;
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        font-size: 0.7rem;
    }

    .mini-badge.score {
        border-color: rgba(74, 222, 128, 0.4);
        color: #4ade80;
    }

    .autotag-sub {
        font-size: 0.75rem;
        color: var(--text-secondary);
    }

    .err-text {
        color: #f87171;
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

    input[type='text'] {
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

    .chip:hover,
    .chip.active {
        color: var(--text-primary);
        border-color: var(--accent-primary);
    }

    .chip.active {
        background: rgba(108, 92, 231, 0.16);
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

    .diff-row.collision {
        background: rgba(251, 191, 36, 0.12);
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

    .btn-primary:disabled,
    .btn-secondary:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    @media (max-width: 640px) {
        .form-grid {
            grid-template-columns: 1fr;
        }
    }
</style>
