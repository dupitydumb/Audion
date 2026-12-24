<script lang="ts">
    import { onMount, onDestroy } from 'svelte';
    import { _ } from 'svelte-i18n';
    import { tracks, trackCount, loadMoreTracks } from '$lib/stores/library';
    import { playTracks, addToQueue } from '$lib/stores/player';
    import { addToast } from '$lib/stores/toast';
    import { contextMenu } from '$lib/stores/ui';
    import { folderBrowserTrail, goToSettings } from '$lib/stores/view';
    import { getMusicFolders, isTauri } from '$lib/api/tauri';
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
        shuffleArray,
        type FolderNode,
    } from '$lib/utils/folderTree';

    let includeDownloaded = false;
    let registeredRoots: string[] = [];
    let filterText = '';
    let hydratingRemaining = false;
    let destroyed = false;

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
    });

    onDestroy(() => {
        destroyed = true;
    });

    $: downloadedExternalCount = $tracks.filter(
        (t) => t.source_type && t.source_type !== 'local' && Boolean(t.local_src),
    ).length;

    // Memoize folder tree builds against track list / option changes (FB-17)
    let _cachedTreeSig = '';
    let _cachedTree: FolderNode | null = null;
    $: rootLabel = $_('sidebar.folders', { default: 'Folders' });
    $: folderTree = (() => {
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

    $: hiddenRemoteCount = Math.max(0, $tracks.length - folderTree.totalTracks);

    $: resolved = resolveTrailNode(folderTree, $folderBrowserTrail);
    $: currentNode = resolved.node;
    $: breadcrumbNodes = (() => {
        const nodes: FolderNode[] = [];
        let cursor = folderTree;
        for (const key of resolved.validTrail) {
            const next = cursor.subfolders.get(key);
            if (!next) break;
            nodes.push(next);
            cursor = next;
        }
        return nodes;
    })();

    $: childFolders = sortSubfolders(currentNode).filter(
        (f) => !filterText.trim() || f.name.toLowerCase().includes(filterText.trim().toLowerCase()),
    );

    $: directTracks = sortFolderTracks(
        currentNode.tracks.filter((t) => {
            if (!filterText.trim()) return true;
            const q = filterText.trim().toLowerCase();
            return (
                (t.title || '').toLowerCase().includes(q) ||
                (t.artist || '').toLowerCase().includes(q) ||
                (t.album || '').toLowerCase().includes(q)
            );
        }),
    );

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

    function openFolderContextMenu(e: MouseEvent, node: FolderNode) {
        e.preventDefault();
        e.stopPropagation();
        const all = collectRecursiveTracks(node);
        const items = buildFolderContextMenu({
            name: node.name,
            fsPath: node.fsPath,
            tracks: all,
            onPlay: () => playFolder(node, false),
            onShuffle: () => playFolder(node, true),
            onAddToQueue: () => queueFolder(node),
            t: (key, opts) => $_(key, opts as any),
        });
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items,
        });
    }

    function playFolder(node: FolderNode, shuffle = false) {
        const all = collectRecursiveTracks(node);
        if (all.length === 0) return;
        const list = shuffle ? shuffleArray(all) : all;
        playTracks(list, 0, {
            type: 'library',
            displayName: node.name,
        });
    }

    function queueFolder(node: FolderNode) {
        const all = collectRecursiveTracks(node);
        if (all.length === 0) return;
        addToQueue(all);
        addToast(
            $_('folders.addedToQueue', {
                values: { count: all.length, name: node.name },
                default: `Added ${all.length} track${all.length === 1 ? '' : 's'} from "${node.name}" to queue`,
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
                        values: { count: currentNode.totalTracks },
                        default: `${currentNode.totalTracks} track${currentNode.totalTracks === 1 ? '' : 's'}`,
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
                {#if currentNode.totalTracks > 0}
                    <button class="action-btn primary" on:click={() => playFolder(currentNode, false)}>
                        <Icon name="play" size={14} />
                        <span>{$_('common.playAll', { default: 'Play All' })}</span>
                    </button>
                    <button class="action-btn" on:click={() => playFolder(currentNode, true)}>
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
                    <span>{folderTree.name}</span>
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
                {#if hydratingRemaining && $trackCount > $tracks.length}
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

    {#if folderTree.totalTracks === 0}
        {#if $tracks.length > 0}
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
                <div class="folder-grid">
                    {#each childFolders as folder (folder.path)}
                        <div
                            class="folder-card"
                            role="button"
                            tabindex="0"
                            on:click={() => openFolder(folder.key)}
                            on:contextmenu={(e) => openFolderContextMenu(e, folder)}
                            on:keydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); openFolder(folder.key); } }}
                        >
                            <div class="folder-icon">
                                <Icon name="folder" size={22} />
                            </div>
                            <div class="folder-info">
                                <span class="folder-name" title={folder.name}>{folder.name}</span>
                                <span class="folder-meta">
                                    {$_('folders.trackCount', {
                                        values: { count: folder.totalTracks },
                                        default: `${folder.totalTracks} track${folder.totalTracks === 1 ? '' : 's'}`,
                                    })}
                                    {#if folder.subfolders.size > 0}
                                        · {$_('folders.subfolderCount', {
                                            values: { count: folder.subfolders.size },
                                            default: `${folder.subfolders.size} subfolder${folder.subfolders.size === 1 ? '' : 's'}`,
                                        })}
                                    {/if}
                                </span>
                            </div>
                            <div class="folder-card-actions">
                                <button
                                    class="icon-pill"
                                    title={$_('folders.playFolder', { default: 'Play folder' })}
                                    on:click|stopPropagation={() => playFolder(folder, false)}
                                >
                                    <Icon name="play" size={14} />
                                </button>
                                <button
                                    class="icon-pill"
                                    title={$_('folders.addFolderToQueue', { default: 'Add folder to queue' })}
                                    on:click|stopPropagation={() => queueFolder(folder)}
                                >
                                    <Icon name="queue-add" size={14} />
                                </button>
                                <button
                                    class="icon-pill"
                                    title={$_('common.moreOptions', { default: 'More options' })}
                                    on:click|stopPropagation={(e) => openFolderContextMenu(e, folder)}
                                >
                                    <Icon name="more-vertical" size={14} />
                                </button>
                            </div>
                        </div>
                    {/each}
                </div>
            {/if}

            {#if directTracks.length > 0}
                <div class="tracks-section">
                    <div class="section-label">
                        {$_('folders.tracksIn', {
                            values: { name: currentNode.name },
                            default: `Tracks in ${currentNode.name}`,
                        })}
                    </div>
                    <TrackList tracks={directTracks} showAlbum={true} />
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
    }

    .folder-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
        gap: 10px;
    }

    .folder-card {
        content-visibility: auto;
        contain-intrinsic-size: auto 66px;
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 12px 14px;
        border-radius: var(--radius-md, 10px);
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        cursor: pointer;
        transition: background 0.15s ease, border-color 0.15s ease;
    }

    .folder-card:hover {
        background: var(--bg-highlight);
        border-color: var(--accent-primary);
    }

    .folder-icon {
        width: 40px;
        height: 40px;
        border-radius: 8px;
        background: var(--accent-subtle);
        color: var(--accent-primary);
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
    }

    .folder-info {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 2px;
    }

    .folder-name {
        font-size: 0.92rem;
        font-weight: 600;
        color: var(--text-primary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    .folder-meta {
        font-size: 0.78rem;
        color: var(--text-secondary);
    }

    .folder-card-actions {
        display: flex;
        gap: 4px;
    }

    .icon-pill {
        width: 28px;
        height: 28px;
        border-radius: 50%;
        border: none;
        background: var(--bg-elevated);
        color: var(--text-primary);
        display: flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
    }

    .icon-pill:hover {
        background: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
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

    @media (max-width: 768px) {
        .folder-browser {
            padding: 12px 14px 96px;
        }
        .folder-grid {
            grid-template-columns: 1fr;
        }
    }
</style>
