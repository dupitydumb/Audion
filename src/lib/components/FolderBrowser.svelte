<script lang="ts">
    import { tracks } from '$lib/stores/library';
    import { playTracks, addToQueue } from '$lib/stores/player';
    import { addToast } from '$lib/stores/toast';
    import TrackList from './track-list/TrackList.svelte';
    import Icon from '$lib/components/Icon.svelte';
    import EmptyState from './EmptyState.svelte';
    import type { Track } from '$lib/api/tauri';

    interface FolderNode {
        name: string;
        path: string;
        subfolders: Map<string, FolderNode>;
        tracks: Track[];
        totalTracks: number;
    }

    function normalizePath(raw: string): string {
        return raw.replace(/\\/g, '/').replace(/\/+/g, '/');
    }

    function getDirectorySegments(filePath: string): string[] {
        const norm = normalizePath(filePath);
        const lastSlash = norm.lastIndexOf('/');
        if (lastSlash <= 0) return ['Root'];
        const dir = norm.slice(0, lastSlash);
        return dir.split('/').filter(Boolean);
    }

    // Build virtual folder tree from all local tracks
    $: localTracks = $tracks.filter((t) => !t.source_type || t.source_type === 'local');

    $: folderTree = (() => {
        const root: FolderNode = {
            name: 'Folders',
            path: '',
            subfolders: new Map(),
            tracks: [],
            totalTracks: 0,
        };

        for (const t of localTracks) {
            if (!t.path) continue;
            const segs = getDirectorySegments(t.path);
            let node = root;
            node.totalTracks++;
            let accPath = '';
            for (const seg of segs) {
                accPath = accPath ? `${accPath}/${seg}` : seg;
                let child = node.subfolders.get(seg);
                if (!child) {
                    child = {
                        name: seg,
                        path: accPath,
                        subfolders: new Map(),
                        tracks: [],
                        totalTracks: 0,
                    };
                    node.subfolders.set(seg, child);
                }
                child.totalTracks++;
                node = child;
            }
            node.tracks.push(t);
        }

        // Collapse single-child root chains (e.g. /Users/name/Music -> start directly at Music)
        let effectiveRoot = root;
        while (effectiveRoot.tracks.length === 0 && effectiveRoot.subfolders.size === 1) {
            const onlyChild = Array.from(effectiveRoot.subfolders.values())[0];
            effectiveRoot = onlyChild;
        }
        return effectiveRoot;
    })();

    let currentTrail: string[] = [];
    let filterText = '';

    $: currentNode = (() => {
        let node = folderTree;
        const validTrail: string[] = [];
        for (const seg of currentTrail) {
            const next = node.subfolders.get(seg);
            if (!next) break;
            node = next;
            validTrail.push(seg);
        }
        return node;
    })();

    $: childFolders = Array.from(currentNode.subfolders.values())
        .filter((f) => !filterText.trim() || f.name.toLowerCase().includes(filterText.trim().toLowerCase()))
        .sort((a, b) => a.name.localeCompare(b.name));

    $: directTracks = currentNode.tracks
        .filter((t) => {
            if (!filterText.trim()) return true;
            const q = filterText.trim().toLowerCase();
            return (
                (t.title || '').toLowerCase().includes(q) ||
                (t.artist || '').toLowerCase().includes(q) ||
                (t.album || '').toLowerCase().includes(q)
            );
        })
        .sort((a, b) => (a.path || '').localeCompare(b.path || ''));

    function collectRecursiveTracks(node: FolderNode): Track[] {
        const out = [...node.tracks];
        for (const child of Array.from(node.subfolders.values()).sort((a, b) => a.name.localeCompare(b.name))) {
            out.push(...collectRecursiveTracks(child));
        }
        return out;
    }

    function openFolder(name: string) {
        currentTrail = [...currentTrail, name];
        filterText = '';
    }

    function jumpToBreadcrumb(index: number) {
        currentTrail = index < 0 ? [] : currentTrail.slice(0, index + 1);
        filterText = '';
    }

    function playFolder(node: FolderNode, shuffle = false) {
        const all = collectRecursiveTracks(node);
        if (all.length === 0) return;
        const list = shuffle ? [...all].sort(() => Math.random() - 0.5) : all;
        playTracks(list, 0, {
            type: 'library',
            displayName: node.name,
        });
    }

    function queueFolder(node: FolderNode) {
        const all = collectRecursiveTracks(node);
        if (all.length === 0) return;
        addToQueue(all);
        addToast(`Added ${all.length} track${all.length === 1 ? '' : 's'} from "${node.name}" to queue`, 'success');
    }
</script>

<div class="folder-browser">
    <div class="browser-header">
        <div class="header-top">
            <div class="title-block">
                <h1>Folders</h1>
                <span class="subtitle">
                    {currentNode.totalTracks} track{currentNode.totalTracks === 1 ? '' : 's'}
                    {#if childFolders.length > 0}
                        · {childFolders.length} folder{childFolders.length === 1 ? '' : 's'}
                    {/if}
                </span>
            </div>
            <div class="header-actions">
                <div class="search-box">
                    <Icon name="search" size={14} />
                    <input
                        type="text"
                        placeholder="Filter folder..."
                        bind:value={filterText}
                        spellcheck="false"
                    />
                    {#if filterText}
                        <button class="clear-btn" on:click={() => (filterText = '')} aria-label="Clear filter">
                            <Icon name="x" size={13} />
                        </button>
                    {/if}
                </div>
                {#if currentNode.totalTracks > 0}
                    <button class="action-btn primary" on:click={() => playFolder(currentNode, false)}>
                        <Icon name="play" size={14} />
                        <span>Play All</span>
                    </button>
                    <button class="action-btn" on:click={() => playFolder(currentNode, true)}>
                        <Icon name="shuffle" size={14} />
                        <span>Shuffle</span>
                    </button>
                {/if}
            </div>
        </div>

        <nav class="breadcrumbs" aria-label="Folder path">
            <button
                class="crumb"
                class:active={currentTrail.length === 0}
                on:click={() => jumpToBreadcrumb(-1)}
            >
                <Icon name="folder" size={14} />
                <span>{folderTree.name}</span>
            </button>
            {#each currentTrail as seg, idx}
                <span class="crumb-sep"><Icon name="chevron-right" size={13} /></span>
                <button
                    class="crumb"
                    class:active={idx === currentTrail.length - 1}
                    on:click={() => jumpToBreadcrumb(idx)}
                >
                    <span>{seg}</span>
                </button>
            {/each}
        </nav>
    </div>

    {#if localTracks.length === 0}
        <EmptyState
            icon="folder"
            title="No local folders found"
            description="Add a local music folder in Settings to browse your library by directory hierarchy."
        />
    {:else}
        <div class="browser-content">
            {#if childFolders.length > 0}
                <div class="folder-grid">
                    {#each childFolders as folder (folder.path)}
                        <div
                            class="folder-card"
                            role="button"
                            tabindex="0"
                            on:click={() => openFolder(folder.name)}
                            on:keydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); openFolder(folder.name); } }}
                        >
                            <div class="folder-icon">
                                <Icon name="folder" size={22} />
                            </div>
                            <div class="folder-info">
                                <span class="folder-name" title={folder.name}>{folder.name}</span>
                                <span class="folder-meta">
                                    {folder.totalTracks} track{folder.totalTracks === 1 ? '' : 's'}
                                    {#if folder.subfolders.size > 0}
                                        · {folder.subfolders.size} subfolder{folder.subfolders.size === 1 ? '' : 's'}
                                    {/if}
                                </span>
                            </div>
                            <div class="folder-card-actions">
                                <button
                                    class="icon-pill"
                                    title="Play folder"
                                    on:click|stopPropagation={() => playFolder(folder, false)}
                                >
                                    <Icon name="play" size={14} />
                                </button>
                                <button
                                    class="icon-pill"
                                    title="Add folder to queue"
                                    on:click|stopPropagation={() => queueFolder(folder)}
                                >
                                    <Icon name="queue-add" size={14} />
                                </button>
                            </div>
                        </div>
                    {/each}
                </div>
            {/if}

            {#if directTracks.length > 0}
                <div class="tracks-section">
                    <div class="section-label">Tracks in {currentNode.name}</div>
                    <TrackList tracks={directTracks} showAlbum={true} />
                </div>
            {:else if childFolders.length === 0}
                <div class="empty-filter">No folders or tracks match "{filterText}".</div>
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

    .breadcrumbs {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: 4px;
        padding: 6px 10px;
        border-radius: var(--radius-md, 8px);
        background: var(--bg-surface, rgba(255, 255, 255, 0.04));
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.06));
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
        background: var(--bg-highlight, rgba(255, 255, 255, 0.08));
        font-weight: 600;
    }

    .crumb-sep {
        color: var(--text-subdued, rgba(255, 255, 255, 0.4));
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
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 12px 14px;
        border-radius: var(--radius-md, 10px);
        background: var(--bg-surface, rgba(255, 255, 255, 0.04));
        border: 1px solid var(--border-color, rgba(255, 255, 255, 0.07));
        cursor: pointer;
        transition: background 0.15s ease, border-color 0.15s ease;
    }

    .folder-card:hover {
        background: var(--bg-highlight, rgba(255, 255, 255, 0.08));
        border-color: var(--accent-primary, #1db954);
    }

    .folder-icon {
        width: 40px;
        height: 40px;
        border-radius: 8px;
        background: rgba(29, 185, 84, 0.14);
        color: var(--accent-primary, #1db954);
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
        background: var(--bg-elevated, rgba(255, 255, 255, 0.08));
        color: var(--text-primary);
        display: flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
    }

    .icon-pill:hover {
        background: var(--accent-primary, #1db954);
        color: #000;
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
