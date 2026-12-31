<script lang="ts">
    import { onMount, onDestroy } from 'svelte';
    import { _ } from 'svelte-i18n';
    import { tracks, trackCount, loadMoreTracks, getTrackAlbumCover } from '$lib/stores/library';
    import { playTracks, addToQueue } from '$lib/stores/player';
    import { addToast } from '$lib/stores/toast';
    import { contextMenu } from '$lib/stores/ui';
    import { folderBrowserTrail, goToSettings } from '$lib/stores/view';
    import { failedImageUrls, markImageFailed, clearImageFailed } from '$lib/utils/imageRetry';
    import {
        getMusicFolders,
        getFolderChildren,
        getFolderTracksRecursive,
        isTauri,
        type FolderChildrenResult,
        type Track,
    } from '$lib/api/tauri';
    import { buildFolderContextMenu } from '$lib/menus/contextMenus';
    import TrackList from './track-list/TrackList.svelte';
    import Icon from '$lib/components/Icon.svelte';
    import EmptyState from './EmptyState.svelte';
    import {
        buildFolderTree,
        resolveTrailNode,
        sortSubfolders,
        sortFolderTracks,
        collectRecursiveTracks,
        compareNatural,
        shuffleArray,
        type FolderNode,
    } from '$lib/utils/folderTree';

    interface DisplayFolderCard {
        name: string;
        key: string;
        path: string;
        fsPath: string;
        totalTracks: number;
        subfolderCount: number;
        /** Only populated in in-memory fallback mode */
        node?: FolderNode;
    }

    interface DisplayBreadcrumb {
        name: string;
        key: string;
        path: string;
        fsPath: string;
    }

    let includeDownloaded = false;
    let registeredRoots: string[] = [];
    let filterText = '';
    let hydratingRemaining = false;
    let destroyed = false;

    // Backend SQLite query state (avoids hydrating the entire library into JS RAM)
    let useBackendSql = isTauri();
    let backendData: FolderChildrenResult | null = null;
    let backendLoading = false;
    let querySeq = 0;

    async function loadBackendFolder(trail: string[], includeDl: boolean) {
        if (!useBackendSql || destroyed) return;
        const seq = ++querySeq;
        backendLoading = true;
        try {
            const res = await getFolderChildren(trail, includeDl);
            if (destroyed || seq !== querySeq) return;
            backendData = res;
        } catch (err) {
            if (destroyed || seq !== querySeq) return;
            console.warn('[FolderBrowser] Backend SQLite folder query failed, falling back to in-memory tree:', err);
            useBackendSql = false;
            backendData = null;
            if ($trackCount > 0 && $tracks.length < $trackCount) {
                void hydrateAllTracksForFolders();
            }
        } finally {
            if (seq === querySeq) {
                backendLoading = false;
            }
        }
    }

    async function hydrateAllTracksForFolders() {
        if (hydratingRemaining) return;
        hydratingRemaining = true;
        try {
            let guard = 0;
            while (!destroyed && $trackCount > 0 && $tracks.length < $trackCount && guard < 100) {
                guard++;
                const loaded = await loadMoreTracks();
                if (!loaded) break;
            }
        } finally {
            hydratingRemaining = false;
        }
    }

    onMount(async () => {
        if (!useBackendSql) {
            if (isTauri()) {
                try {
                    registeredRoots = await getMusicFolders();
                } catch {
                    registeredRoots = [];
                }
            }
            if ($trackCount > 0 && $tracks.length < $trackCount) {
                void hydrateAllTracksForFolders();
            }
        }
    });

    onDestroy(() => {
        destroyed = true;
    });

    // Trigger lightweight SQLite query whenever trail, toggle, or library size changes
    $: if (useBackendSql) {
        void $trackCount;
        void loadBackendFolder($folderBrowserTrail, includeDownloaded);
    }

    $: downloadedExternalCount = useBackendSql
        ? (backendData?.downloaded_external_count ?? 0)
        : $tracks.filter(
            (t) => t.source_type && t.source_type !== 'local' && Boolean(t.local_src),
        ).length;

    // In-memory fallback tree (only built when NOT using SQLite backend)
    let _cachedTreeSig = '';
    let _cachedTree: FolderNode | null = null;
    $: rootLabel = $_('sidebar.folders', { default: 'Folders' });
    $: folderTree = (() => {
        if (useBackendSql) {
            return {
                name: rootLabel,
                key: '',
                path: '',
                fsPath: '',
                subfolders: new Map<string, FolderNode>(),
                tracks: [],
                totalTracks: 0,
            } as FolderNode;
        }
        const list = $tracks;
        const first = list[0];
        const last = list[list.length - 1];
        const sig = [
            list.length,
            first?.id ?? 0,
            last?.id ?? 0,
            last?.path ?? '',
            includeDownloaded ? '1' : '0',
            registeredRoots.join('|'),
            rootLabel,
        ].join('::');
        if (_cachedTree && _cachedTreeSig === sig) {
            return _cachedTree;
        }
        _cachedTreeSig = sig;
        _cachedTree = buildFolderTree(list, {
            includeDownloaded,
            registeredRoots,
            rootName: rootLabel,
        });
        return _cachedTree;
    })();

    $: resolved = useBackendSql
        ? { node: folderTree, validTrail: backendData?.valid_trail ?? $folderBrowserTrail }
        : resolveTrailNode(folderTree, $folderBrowserTrail);

    $: currentNode = resolved.node;

    $: totalLibraryTracks = useBackendSql
        ? (backendData?.total_library_tracks ?? $trackCount)
        : $tracks.length;

    $: libraryLocalTracks = useBackendSql
        ? (backendData?.library_local_tracks ?? 0)
        : folderTree.totalTracks;

    $: currentTotalTracks = useBackendSql
        ? (backendData?.total_tracks ?? 0)
        : currentNode.totalTracks;

    $: currentDisplayName = useBackendSql
        ? (backendData?.breadcrumbs.length ? backendData.current_name : rootLabel)
        : currentNode.name;

    $: hiddenRemoteCount = useBackendSql
        ? (backendData?.hidden_remote_count ?? 0)
        : Math.max(0, $tracks.length - folderTree.totalTracks);

    $: breadcrumbNodes = ((): DisplayBreadcrumb[] => {
        if (useBackendSql) {
            return (backendData?.breadcrumbs ?? []).map((b) => ({
                name: b.name,
                key: b.key,
                path: b.path,
                fsPath: b.fs_path,
            }));
        }
        const nodes: DisplayBreadcrumb[] = [];
        let cursor = folderTree;
        for (const key of resolved.validTrail) {
            const next = cursor.subfolders.get(key);
            if (!next) break;
            nodes.push({
                name: next.name,
                key: next.key,
                path: next.path,
                fsPath: next.fsPath,
            });
            cursor = next;
        }
        return nodes;
    })();

    $: childFolders = ((): DisplayFolderCard[] => {
        const q = filterText.trim().toLowerCase();
        if (useBackendSql) {
            const list = (backendData?.subfolders ?? []).map((f) => ({
                name: f.name,
                key: f.key,
                path: f.path,
                fsPath: f.fs_path,
                totalTracks: f.total_tracks,
                subfolderCount: f.subfolder_count,
            }));
            list.sort((a, b) => compareNatural(a.name, b.name));
            return q ? list.filter((f) => f.name.toLowerCase().includes(q)) : list;
        }
        return sortSubfolders(currentNode)
            .filter((f) => !q || f.name.toLowerCase().includes(q))
            .map((f) => ({
                name: f.name,
                key: f.key,
                path: f.path,
                fsPath: f.fsPath,
                totalTracks: f.totalTracks,
                subfolderCount: f.subfolders.size,
                node: f,
            }));
    })();

    function normalizeDirPath(raw: string): string {
        return raw.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
    }

    // Resolve one representative album cover per visible subfolder from loaded tracks
    $: folderCovers = ((): Record<string, string> => {
        const result: Record<string, string> = {};
        if (childFolders.length === 0 || $tracks.length === 0) return result;

        const pending: Array<{ pathKey: string; prefix: string }> = [];
        for (const f of childFolders) {
            const norm = normalizeDirPath(f.fsPath || f.path);
            if (norm) pending.push({ pathKey: f.path, prefix: `${norm}/` });
        }
        if (pending.length === 0) return result;

        for (const tr of $tracks) {
            if (pending.length === 0) break;
            const rawPath = tr.local_src || tr.path;
            if (!rawPath) continue;
            const normTrack = rawPath.replace(/\\/g, '/').toLowerCase();
            for (let i = pending.length - 1; i >= 0; i--) {
                if (normTrack.startsWith(pending[i].prefix)) {
                    const cover = getTrackAlbumCover(tr.id);
                    if (cover && !$failedImageUrls.has(cover)) {
                        result[pending[i].pathKey] = cover;
                        pending.splice(i, 1);
                    }
                }
            }
        }
        return result;
    })();

    $: directTracks = ((): Track[] => {
        const source = useBackendSql ? (backendData?.tracks ?? []) : currentNode.tracks;
        const q = filterText.trim().toLowerCase();
        const filtered = q
            ? source.filter(
                (t) =>
                    (t.title || '').toLowerCase().includes(q) ||
                    (t.artist || '').toLowerCase().includes(q) ||
                    (t.album || '').toLowerCase().includes(q),
            )
            : source;
        return sortFolderTracks(filtered);
    })();

    function openFolder(key: string) {
        folderBrowserTrail.set([...resolved.validTrail, key]);
        filterText = '';
    }

    function goUpOneLevel() {
        if (resolved.validTrail.length === 0) return;
        folderBrowserTrail.set(resolved.validTrail.slice(0, -1));
        filterText = '';
    }

    function jumpToBreadcrumb(index: number) {
        folderBrowserTrail.set(index < 0 ? [] : resolved.validTrail.slice(0, index + 1));
        filterText = '';
    }

    async function resolveTracksForTarget(targetTrail: string[], fallbackNode?: FolderNode): Promise<Track[]> {
        if (useBackendSql) {
            try {
                const fetched = await getFolderTracksRecursive(targetTrail, includeDownloaded);
                return sortFolderTracks(fetched);
            } catch (err) {
                console.error('[FolderBrowser] Failed to fetch recursive folder tracks:', err);
                return [];
            }
        }
        return fallbackNode ? collectRecursiveTracks(fallbackNode) : [];
    }

    async function openFolderContextMenu(e: MouseEvent, folder: DisplayFolderCard) {
        e.preventDefault();
        e.stopPropagation();
        const x = e.clientX;
        const y = e.clientY;
        const targetTrail = [...resolved.validTrail, folder.key];
        const all = await resolveTracksForTarget(targetTrail, folder.node);
        const items = buildFolderContextMenu({
            name: folder.name,
            fsPath: folder.fsPath,
            tracks: all,
            onPlay: () => void playTarget(targetTrail, folder.name, false, folder.node, all),
            onShuffle: () => void playTarget(targetTrail, folder.name, true, folder.node, all),
            onAddToQueue: () => void queueTarget(targetTrail, folder.name, folder.node, all),
            t: (key, opts) => $_(key, opts as any),
        });
        contextMenu.set({
            visible: true,
            x,
            y,
            items,
        });
    }

    async function playTarget(
        targetTrail: string[],
        displayName: string,
        shuffle = false,
        fallbackNode?: FolderNode,
        preloaded?: Track[],
    ) {
        const all = preloaded ?? (await resolveTracksForTarget(targetTrail, fallbackNode));
        if (all.length === 0) return;
        const list = shuffle ? shuffleArray(all) : all;
        playTracks(list, 0, {
            type: 'library',
            displayName,
        });
    }

    async function queueTarget(
        targetTrail: string[],
        displayName: string,
        fallbackNode?: FolderNode,
        preloaded?: Track[],
    ) {
        const all = preloaded ?? (await resolveTracksForTarget(targetTrail, fallbackNode));
        if (all.length === 0) return;
        addToQueue(all);
        addToast(
            $_('folders.addedToQueue', {
                values: { count: all.length, name: displayName },
                default: `Added ${all.length} track${all.length === 1 ? '' : 's'} from "${displayName}" to queue`,
            }),
            'success',
        );
    }
</script>

<div class="folder-browser">
    <div class="browser-header">
        <div class="header-top">
            <div class="title-block">
                <h1>{$_('sidebar.folders', { default: 'Folders' })}</h1>
                <span class="subtitle">
                    {$_('folders.trackCount', {
                        values: { count: currentTotalTracks },
                        default: `${currentTotalTracks} track${currentTotalTracks === 1 ? '' : 's'}`,
                    })}
                    {#if childFolders.length > 0}
                        · {$_('folders.folderCount', {
                            values: { count: childFolders.length },
                            default: `${childFolders.length} folder${childFolders.length === 1 ? '' : 's'}`,
                        })}
                    {/if}
                </span>
            </div>
            <div class="header-actions">
                <div class="search-box">
                    <Icon name="search" size={14} />
                    <input
                        type="text"
                        placeholder={$_('folders.filterPlaceholder', { default: 'Filter folder...' })}
                        bind:value={filterText}
                        spellcheck="false"
                    />
                    {#if filterText}
                        <button
                            class="clear-btn"
                            on:click={() => (filterText = '')}
                            aria-label={$_('common.clear', { default: 'Clear filter' })}
                        >
                            <Icon name="x" size={13} />
                        </button>
                    {/if}
                </div>
                {#if currentTotalTracks > 0}
                    <button
                        class="action-btn primary"
                        on:click={() => void playTarget(resolved.validTrail, currentDisplayName, false, currentNode)}
                    >
                        <Icon name="play" size={14} />
                        <span>{$_('common.playAll', { default: 'Play All' })}</span>
                    </button>
                    <button
                        class="action-btn"
                        on:click={() => void playTarget(resolved.validTrail, currentDisplayName, true, currentNode)}
                    >
                        <Icon name="shuffle" size={14} />
                        <span>{$_('common.shuffle', { default: 'Shuffle' })}</span>
                    </button>
                {/if}
            </div>
        </div>

        <div class="subbar-row">
            <nav class="breadcrumbs" aria-label={$_('folders.breadcrumbLabel', { default: 'Folder path' })}>
                {#if breadcrumbNodes.length > 0}
                    <button
                        class="crumb up-btn"
                        on:click={goUpOneLevel}
                        title={$_('folders.upOneLevel', { default: 'Up one folder' })}
                    >
                        <Icon name="arrow-left" size={13} />
                        <span>{$_('folders.up', { default: 'Up' })}</span>
                    </button>
                {/if}
                <button
                    class="crumb"
                    class:active={breadcrumbNodes.length === 0}
                    on:click={() => jumpToBreadcrumb(-1)}
                >
                    <Icon name="folder" size={14} />
                    <span>{rootLabel}</span>
                </button>
            {#each breadcrumbNodes as segNode, idx (segNode.path)}
                <span class="crumb-sep"><Icon name="chevron-right" size={13} /></span>
                <button
                    class="crumb"
                    class:active={idx === breadcrumbNodes.length - 1}
                    on:click={() => jumpToBreadcrumb(idx)}
                >
                    <span>{segNode.name}</span>
                </button>
            {/each}
            </nav>

            <div class="subbar-meta">
                {#if !useBackendSql && hydratingRemaining && $trackCount > $tracks.length}
                    <span class="remote-pill">
                        {$_('folders.loadingLibrary', {
                            values: { loaded: $tracks.length, total: $trackCount },
                            default: `Loading folders (${$tracks.length} / ${$trackCount})...`,
                        })}
                    </span>
                {/if}
                {#if downloadedExternalCount > 0}
                    <label class="downloaded-toggle">
                        <input type="checkbox" bind:checked={includeDownloaded} />
                        <span>
                            {$_('folders.includeDownloaded', {
                                values: { count: downloadedExternalCount },
                                default: `Include downloaded (${downloadedExternalCount})`,
                            })}
                        </span>
                    </label>
                {/if}
                {#if hiddenRemoteCount > 0}
                    <span
                        class="remote-pill"
                        title={$_('folders.remoteHiddenHint', {
                            default: 'Streaming tracks without local files are hidden in Folder view',
                        })}
                    >
                        {$_('folders.remoteHidden', {
                            values: { count: hiddenRemoteCount },
                            default: `${hiddenRemoteCount} streaming track${hiddenRemoteCount === 1 ? '' : 's'} not shown`,
                        })}
                    </span>
                {/if}
            </div>
        </div>
    </div>

    {#if useBackendSql && backendLoading && !backendData}
        <div class="empty-filter">
            {$_('folders.loadingLibrarySimple', { default: 'Loading folders...' })}
        </div>
    {:else if libraryLocalTracks === 0}
        {#if totalLibraryTracks > 0}
            <EmptyState
                icon="folder"
                title={$_('folders.externalOnlyTitle', { default: 'Only streaming tracks in library' })}
                description={$_('folders.externalOnlyDescription', {
                    default: 'Folders browse local audio files on your device. Add a local music folder in Settings or enable downloaded tracks.',
                })}
                actionLabel={downloadedExternalCount > 0 && !includeDownloaded
                    ? $_('folders.showDownloadedAction', { default: 'Show Downloaded Tracks' })
                    : $_('folders.openSettingsAction', { default: 'Open Settings' })}
                onAction={() => {
                    if (downloadedExternalCount > 0 && !includeDownloaded) {
                        includeDownloaded = true;
                    } else {
                        goToSettings();
                    }
                }}
            />
        {:else}
            <EmptyState
                icon="folder"
                title={$_('folders.emptyTitle', { default: 'No local folders found' })}
                description={$_('folders.emptyDescription', {
                    default: 'Add a local music folder in Settings to browse your library by directory hierarchy.',
                })}
                actionLabel={$_('folders.openSettingsAction', { default: 'Open Settings' })}
                onAction={goToSettings}
            />
        {/if}
    {:else}
        <div class="browser-content">
            {#if childFolders.length > 0}
                <div class="folder-grid" role="list">
                    {#each childFolders as folder (folder.path)}
                        {@const coverSrc = folderCovers[folder.path] || null}
                        <article
                            class="folder-card"
                            role="listitem"
                            on:contextmenu={(e) => void openFolderContextMenu(e, folder)}
                        >
                            <div class="folder-thumb" class:has-cover={Boolean(coverSrc)} aria-hidden="true">
                                {#if coverSrc}
                                    <img
                                        src={coverSrc}
                                        alt=""
                                        loading="lazy"
                                        decoding="async"
                                        on:load={() => clearImageFailed(coverSrc)}
                                        on:error={() => markImageFailed(coverSrc)}
                                    />
                                    <span class="folder-thumb-badge">
                                        <Icon name="folder" size={11} />
                                    </span>
                                {:else}
                                    <span class="folder-tab-lip"></span>
                                    <Icon name="folder" size={22} />
                                {/if}
                            </div>

                            <div class="folder-info">
                                <h3 class="folder-title-heading">
                                    <button
                                        type="button"
                                        class="folder-primary-btn"
                                        title={folder.name}
                                        on:click={() => openFolder(folder.key)}
                                    >
                                        {folder.name}
                                    </button>
                                </h3>
                                <p class="folder-meta">
                                    {$_('folders.trackCount', {
                                        values: { count: folder.totalTracks },
                                        default: `${folder.totalTracks} track${folder.totalTracks === 1 ? '' : 's'}`,
                                    })}
                                    {#if folder.subfolderCount > 0}
                                        · {$_('folders.subfolderCount', {
                                            values: { count: folder.subfolderCount },
                                            default: `${folder.subfolderCount} subfolder${folder.subfolderCount === 1 ? '' : 's'}`,
                                        })}
                                    {/if}
                                </p>
                            </div>

                            <span class="folder-chevron" aria-hidden="true">
                                <Icon name="chevron-right" size={16} />
                            </span>

                            <div class="folder-card-actions">
                                <button
                                    type="button"
                                    class="icon-pill play-pill"
                                    aria-label={`${$_('folders.playFolder', { default: 'Play folder' })} ${folder.name}`}
                                    title={$_('folders.playFolder', { default: 'Play folder' })}
                                    on:click={() => void playTarget([...resolved.validTrail, folder.key], folder.name, false, folder.node)}
                                >
                                    <Icon name="play" size={14} fill="currentColor" />
                                </button>
                                <button
                                    type="button"
                                    class="icon-pill"
                                    aria-label={`${$_('folders.addFolderToQueue', { default: 'Add folder to queue' })} ${folder.name}`}
                                    title={$_('folders.addFolderToQueue', { default: 'Add folder to queue' })}
                                    on:click={() => void queueTarget([...resolved.validTrail, folder.key], folder.name, folder.node)}
                                >
                                    <Icon name="queue-add" size={14} />
                                </button>
                                <button
                                    type="button"
                                    class="icon-pill"
                                    aria-label={`${$_('common.moreOptions', { default: 'More options' })} ${folder.name}`}
                                    title={$_('common.moreOptions', { default: 'More options' })}
                                    on:click={(e) => void openFolderContextMenu(e, folder)}
                                >
                                    <Icon name="more-vertical" size={14} />
                                </button>
                            </div>
                        </article>
                    {/each}
                </div>
            {/if}

            {#if directTracks.length > 0}
                <div class="tracks-section">
                    <div class="section-label">
                        {$_('folders.tracksIn', {
                            values: { name: currentDisplayName },
                            default: `Tracks in ${currentDisplayName}`,
                        })}
                    </div>
                    <TrackList tracks={directTracks} showAlbum={true} externalScroll={true} sortKey="folders" />
                </div>
            {:else if childFolders.length === 0}
                <div class="empty-filter">
                    {$_('folders.noFilterMatch', {
                        values: { query: filterText },
                        default: `No folders or tracks match "${filterText}".`,
                    })}
                </div>
            {/if}
        </div>
    {/if}
</div>

<style>
    .folder-browser {
        display: flex;
        flex-direction: column;
        height: 100%;
        min-height: 0;
        padding: 16px 24px 24px;
        gap: 16px;
        overflow-y: auto;
    }

    .browser-header {
        display: flex;
        flex-direction: column;
        gap: 12px;
        flex-shrink: 0;
    }

    .header-top {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 12px;
        flex-wrap: wrap;
    }

    .title-block h1 {
        margin: 0;
        font-size: 1.6rem;
        font-weight: 700;
        color: var(--text-primary);
    }

    .subtitle {
        font-size: 0.85rem;
        color: var(--text-secondary);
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
        border-radius: var(--radius-md, 8px);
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

    .clear-btn {
        background: transparent;
        border: none;
        color: var(--text-secondary);
        cursor: pointer;
        padding: 2px;
        display: flex;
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

    .subbar-row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 10px;
        flex-wrap: wrap;
    }

    .subbar-meta {
        display: flex;
        align-items: center;
        gap: 10px;
        flex-wrap: wrap;
    }

    .downloaded-toggle {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        font-size: 0.78rem;
        color: var(--text-secondary);
        cursor: pointer;
    }

    .remote-pill {
        font-size: 0.74rem;
        color: var(--text-subdued);
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        padding: 3px 9px;
        border-radius: 999px;
    }

    .breadcrumbs {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 4px;
        padding: 6px 10px;
        border-radius: var(--radius-md, 8px);
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
    }

    .crumb {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        padding: 4px 8px;
        border-radius: 6px;
        border: none;
        background: transparent;
        color: var(--text-secondary);
        font-size: 0.84rem;
        cursor: pointer;
    }

    .crumb:hover,
    .crumb.active {
        color: var(--text-primary);
        background: var(--bg-highlight);
        font-weight: 600;
    }

    .crumb-sep {
        color: var(--text-subdued);
        display: inline-flex;
    }

    .browser-content {
        display: flex;
        flex-direction: column;
        gap: 20px;
        flex-shrink: 0;
    }

    .folder-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(268px, 1fr));
        gap: 12px;
    }

    .folder-card {
        position: relative;
        content-visibility: auto;
        contain-intrinsic-size: auto 74px;
        display: flex;
        align-items: center;
        gap: 14px;
        min-height: 74px;
        padding: 12px 14px;
        border-radius: var(--radius-lg, 12px);
        background: var(--bg-elevated);
        border: 1px solid var(--border-subtle, var(--border-color));
        overflow: hidden;
        transition: background-color 0.16s ease, border-color 0.16s ease;
    }

    .folder-card:hover,
    .folder-card:focus-within {
        background: var(--bg-surface);
        border-color: color-mix(in srgb, var(--accent-primary) 50%, var(--border-color));
    }

    .folder-card:has(.folder-primary-btn:focus-visible) {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    .folder-thumb {
        position: relative;
        width: 48px;
        height: 48px;
        border-radius: var(--radius-md, 8px);
        background: var(--accent-subtle);
        color: var(--accent-primary);
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
        overflow: hidden;
        border: 1px solid color-mix(in srgb, var(--border-color) 45%, transparent);
    }

    .folder-thumb.has-cover {
        background: var(--bg-highlight);
    }

    .folder-thumb img {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
    }

    .folder-tab-lip {
        position: absolute;
        top: 0;
        left: 0;
        width: 22px;
        height: 4px;
        border-bottom-right-radius: 4px;
        background: color-mix(in srgb, var(--accent-primary) 55%, transparent);
    }

    .folder-thumb-badge {
        position: absolute;
        right: 3px;
        bottom: 3px;
        width: 18px;
        height: 18px;
        border-radius: 5px;
        background: rgba(18, 18, 22, 0.84);
        color: #ffffff;
        display: inline-flex;
        align-items: center;
        justify-content: center;
    }

    .folder-info {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 3px;
    }

    .folder-title-heading {
        margin: 0;
        font-size: 0.95rem;
        font-weight: 600;
        line-height: 1.25;
        color: var(--text-primary);
        min-width: 0;
    }

    .folder-primary-btn {
        all: unset;
        cursor: pointer;
        display: block;
        width: 100%;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        color: inherit;
    }

    .folder-primary-btn::after {
        content: "";
        position: absolute;
        inset: 0;
    }

    .folder-primary-btn:focus-visible {
        outline: none;
    }

    .folder-meta {
        margin: 0;
        font-size: 0.8rem;
        line-height: 1.25;
        color: var(--text-secondary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        font-variant-numeric: tabular-nums;
    }

    .folder-chevron {
        color: var(--text-subdued);
        display: inline-flex;
        align-items: center;
        flex-shrink: 0;
        transition: opacity 0.14s ease, transform 0.14s ease;
    }

    .folder-card-actions {
        position: absolute;
        right: 0;
        top: 0;
        bottom: 0;
        z-index: 1;
        display: flex;
        align-items: center;
        gap: 6px;
        padding: 0 12px 0 28px;
        background: linear-gradient(
            90deg,
            transparent 0%,
            var(--bg-surface) 26%,
            var(--bg-surface) 100%
        );
        opacity: 0;
        pointer-events: none;
        transform: translateX(6px);
        transition: opacity 0.15s ease, transform 0.15s ease;
    }

    .folder-card:hover .folder-card-actions,
    .folder-card:focus-within .folder-card-actions {
        opacity: 1;
        pointer-events: auto;
        transform: translateX(0);
    }

    .folder-card:hover .folder-chevron,
    .folder-card:focus-within .folder-chevron {
        opacity: 0;
    }

    .icon-pill {
        width: 32px;
        height: 32px;
        border-radius: 50%;
        border: 1px solid var(--border-subtle, var(--border-color));
        background: var(--bg-elevated);
        color: var(--text-primary);
        display: inline-flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        transition: background-color 0.14s ease, border-color 0.14s ease, color 0.14s ease, transform 0.12s ease;
    }

    .icon-pill.play-pill {
        background: var(--accent-primary);
        border-color: transparent;
        color: var(--text-on-accent, #ffffff);
    }

    .icon-pill:hover {
        background: var(--bg-highlight);
        border-color: var(--text-subdued);
    }

    .icon-pill.play-pill:hover {
        background: var(--accent-hover, var(--accent-primary));
        border-color: transparent;
        transform: scale(1.05);
    }

    .icon-pill:focus-visible,
    .crumb:focus-visible,
    .action-btn:focus-visible {
        outline: 2px solid var(--accent-hover, var(--accent-primary));
        outline-offset: 2px;
    }

    .section-label {
        font-size: 0.8rem;
        font-weight: 700;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        color: var(--text-secondary);
        margin-bottom: 8px;
    }

    .empty-filter {
        padding: 32px;
        text-align: center;
        color: var(--text-secondary);
        font-size: 0.9rem;
    }

    @media (hover: none), (pointer: coarse), (max-width: 768px) {
        .folder-browser {
            padding: 12px 14px 96px;
        }
        .folder-grid {
            grid-template-columns: 1fr;
            gap: 10px;
        }
        .folder-chevron {
            display: none;
        }
        .folder-card-actions {
            position: relative;
            right: auto;
            top: auto;
            bottom: auto;
            padding: 0;
            background: none;
            opacity: 1;
            pointer-events: auto;
            transform: none;
            flex-shrink: 0;
        }
        .icon-pill {
            width: 44px;
            height: 44px;
            min-width: 44px;
            min-height: 44px;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .folder-card,
        .folder-chevron,
        .folder-card-actions,
        .icon-pill {
            transition: none;
        }
    }
</style>
