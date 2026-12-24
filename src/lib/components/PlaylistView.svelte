<script lang="ts">
    import { _ } from "svelte-i18n";
    import { playlists, playlistTrackCounts, loadPlaylists } from "$lib/stores/library";
    import { isMobile } from "$lib/stores/mobile";
    import { goToPlaylistDetail, goToSmartPlaylistDetail, activeHeroKey } from "$lib/stores/view";
    import { tracks as libraryTracks } from "$lib/stores/library";
    import { likedTrackIds } from "$lib/stores/liked";
    import { smartPlaylists, countSmartPlaylist } from "$lib/stores/smartPlaylists";
    import SmartPlaylistModal from "./SmartPlaylistModal.svelte";
    import type { Playlist } from "$lib/api/tauri";
    import {
        createPlaylist,
        getPlaylistTracks,
        deletePlaylist,
        renamePlaylist,
        beginFolderImport,
        pickFolder,
    } from "$lib/api/tauri";
    import { playlistCovers } from "$lib/stores/playlistCovers";
    import { failedImageUrls, markImageFailed } from "$lib/utils/imageRetry";
    import { contextMenu } from "$lib/stores/ui";
    import { buildPlaylistContextMenu } from "$lib/menus/contextMenus";
    import { confirm } from "$lib/stores/dialogs";
    import {
        playTracks,
        addToQueue,
        currentPlaylistId,
        isPlaying,
        togglePlay,
    } from "$lib/stores/player";
    import type { Writable } from "svelte/store";
    import {
        pinnedItems,
        isPinned,
    } from "$lib/stores/pinned";
    import VirtualizedGrid from "./Virtualizedgrid.svelte";
    import MediaCard from "./MediaCard.svelte";
    import PlaylistImportModal from "./PlaylistImportModal.svelte";
    import { onDestroy } from "svelte";
    import { saveScroll, getScroll } from "$lib/stores/scrollMemory";
    import { progressiveScan } from "$lib/stores/progressiveScan";
    import Icon from "$lib/components/Icon.svelte";

    let currentScrollTop = getScroll("playlists");

    onDestroy(() => {
        saveScroll("playlists", currentScrollTop);
    });


    // playlistCovers
    const typedPlaylistCovers: Writable<Record<string, string>> =
        playlistCovers;

    // Playback state
    $: playingPlaylistId = $currentPlaylistId;
    $: playing = $isPlaying;
    $: pausedPlaylistId = !playing ? playingPlaylistId : null;

    async function handlePlayPlaylist(id: number) {
        if (pausedPlaylistId === id) {
            togglePlay();
            return;
        }
        if (playingPlaylistId === id && playing) return;
        try {
            const tracks = await getPlaylistTracks(id);
            if (tracks.length > 0) {
                const playlist = $playlists.find((p) => p.id === id);
                playTracks(tracks, 0, {
                    type: "playlist",
                    playlistId: id,
                    displayName: playlist?.name ?? "Playlist",
                });
            }
        } catch (err) {
            console.error("Failed to play playlist:", err);
        }
    }

    async function handleAddToQueue(id: number) {
        try {
            const tracks = await getPlaylistTracks(id);
            if (tracks.length > 0) addToQueue(tracks);
        } catch (err) {
            console.error("Failed to add playlist to queue:", err);
        }
    }

    async function handleDeletePlaylist(id: number, name: string) {
        if (
            !(await confirm(
                $_("playlists.deleteConfirm", { values: { name } }),
                {
                    title: $_("playlists.deletePlaylist"),
                    confirmLabel: $_("playlists.delete"),
                    danger: true,
                },
            ))
        )
            return;
        try {
            await deletePlaylist(id);
            await loadPlaylists();
        } catch (err) {
            console.error("Failed to delete playlist:", err);
        }
    }

    // Rename
    let renamingPlaylist: Playlist | null = null;
    let renameValue = "";
    let isRenaming = false;

    function startRename(playlist: Playlist) {
        renamingPlaylist = playlist;
        renameValue = playlist.name;
    }

    function cancelRename() {
        renamingPlaylist = null;
        renameValue = "";
    }

    async function commitRename() {
        if (!renamingPlaylist || !renameValue.trim()) return;
        if (renameValue.trim() === renamingPlaylist.name) {
            cancelRename();
            return;
        }
        isRenaming = true;
        try {
            await renamePlaylist(renamingPlaylist.id, renameValue.trim());
            await loadPlaylists();
            cancelRename();
        } catch (err) {
            console.error("Failed to rename playlist:", err);
        } finally {
            isRenaming = false;
        }
    }

    function handleRenameKeyDown(e: KeyboardEvent) {
        if (e.key === "Enter") commitRename();
        else if (e.key === "Escape") cancelRename();
    }

    // Navigation
    function handlePlaylistClick(playlist: Playlist, e: MouseEvent) {
        if ((e.target as HTMLElement).closest("[data-mediacard-play]")) return;
        goToPlaylistDetail(playlist.id, playlist.name);
    }

    function handlePlaylistContextMenu(playlist: Playlist, e: MouseEvent) {
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildPlaylistContextMenu({
                playlist,
                variant: "grid",
                onPlay: () => handlePlayPlaylist(playlist.id),
                onAddToQueue: () => handleAddToQueue(playlist.id),
                onRename: () => startRename(playlist),
                onDelete: () => handleDeletePlaylist(playlist.id, playlist.name),
                t: $_,
            }),
        });
    }

    // Cover helpers
    function initialsFromName(name: string): string {
        if (!name) return "PL";
        const parts = name.trim().split(/\s+/);
        return (
            parts
                .slice(0, 2)
                .map((p) => p[0]?.toUpperCase() ?? "")
                .join("") || name.slice(0, 2).toUpperCase()
        );
    }

    function hashToColor(str: string): string {
        let h = 0;
        for (let i = 0; i < str.length; i++)
            h = (h << 5) - h + str.charCodeAt(i);
        return `hsl(${Math.abs(h) % 360} 30% 30%)`;
    }

    function generateSvgCover(name: string, size = 512): string {
        const initials = initialsFromName(name);
        const bg = hashToColor(name || "playlist");
        const svg =
            `<svg xmlns='http://www.w3.org/2000/svg' width='${size}' height='${size}' viewBox='0 0 ${size} ${size}'>` +
            `<rect width='100%' height='100%' fill='${bg}'/>` +
            `<text x='50%' y='50%' dominant-baseline='middle' text-anchor='middle' font-family='Inter, system-ui, sans-serif' font-size='${Math.floor(size / 3)}' fill='white' font-weight='700'>${initials}</text>` +
            `</svg>`;
        return `data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(svg)))}`;
    }

    function getCoverSrc(playlist: Playlist): string | null {
        return (
            $typedPlaylistCovers?.[playlist.id] ??
            playlist.cover_url ??
            null
        );
    }

    // Handle image error - fallback to generated cover
    function handleImageError(e: Event, playlist: Playlist) {
        const img = e.target as HTMLImageElement;
        img.src = generateSvgCover(playlist.name || "Playlist", 512);
    }

    // Create playlist form
    let newPlaylistName = "";
    let isCreating = false;
    let showCreateForm = false;
    let showSmartModal = false;

    $: smartPlaylistCounts = (() => {
        const map = new Map<string, number>();
        for (const sp of $smartPlaylists) {
            map.set(sp.id, countSmartPlaylist(sp, $libraryTracks, $likedTrackIds));
        }
        return map;
    })();

    async function handleCreatePlaylist() {
        if (!newPlaylistName.trim()) return;

        isCreating = true;
        try {
            await createPlaylist(newPlaylistName.trim());
            await loadPlaylists();
            newPlaylistName = "";
            showCreateForm = false;
        } catch (err) {
            console.error("Failed to create playlist:", err);
        } finally {
            isCreating = false;
        }
    }

    function handleCreateKeyDown(e: KeyboardEvent) {
        if (e.key === "Enter") {
            handleCreatePlaylist();
        } else if (e.key === "Escape") {
            showCreateForm = false;
            newPlaylistName = "";
        }
    }

    async function handleImportFolder() {
        try {
            const path = await pickFolder();
            if (!path) return;

            // 1. Register listeners before the backend can fire events
            await progressiveScan.prepareImport();

            // 2. invoke the backend
            const playlistId = await beginFolderImport(path);

            // 3. playlist ID into store state (listeners already live)
            await progressiveScan.startImport(playlistId);

            // Wait for scan to finish, with a timeout in case the
            // complete event is never received (e.g. backend crash, reload mid-scan).
            await new Promise<void>((resolve) => {
                const TIMEOUT_MS = 5 * 60 * 1000; // 5 minutes

                const timer = setTimeout(() => {
                    console.warn('[handleImportFolder] Scan completion timed out — forcing resolution');
                    unsub();
                    resolve();
                }, TIMEOUT_MS);

                const unsub = progressiveScan.subscribe(state => {
                    if (!state.isScanning) {
                        clearTimeout(timer);
                        unsub();
                        resolve();
                    }
                });
            });

            await loadPlaylists();
        } catch (err) {
            console.error('Failed to import folder as playlist:', err);
        } finally {
            progressiveScan.reset();
        }
    }

    let showImportModal = false;

    function handlePlaylistImported(e: CustomEvent<{ playlistId: number; name: string; trackCount: number }>) {
        loadPlaylists();
        goToPlaylistDetail(e.detail.playlistId, e.detail.name);
    }

    // Sorting
    $: sortedPlaylists = [...$playlists].sort((a, b) => {
        const aPinned = isPinned("playlist", a.id, $pinnedItems);
        const bPinned = isPinned("playlist", b.id, $pinnedItems);
        if (aPinned && !bPinned) return -1;
        if (!aPinned && bPinned) return 1;
        return 0;
    });

    function openMobileImportMenu(e: MouseEvent) {
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        contextMenu.set({
            visible: true,
            x: rect.left,
            y: rect.bottom + 6,
            items: [
                {
                    label: $_("playlists.importPlaylist", { default: "Import Playlist" }),
                    icon: "upload",
                    action: () => {
                        showImportModal = true;
                    },
                },
                {
                    label: $_("playlists.importFolder"),
                    icon: "folder",
                    action: () => {
                        handleImportFolder();
                    },
                },
            ],
        });
    }

    $: emptyState = {
        icon: "list-music",
        title: $_("playlists.emptyTitle"),
        description: $_("playlists.emptyDescription"),
        actionLabel: $_("playlists.newPlaylist"),
        onAction: () => {
            showCreateForm = true;
        },
    };
</script>

<div class="playlist-view">
    <header class="view-header">
        <h1>{$_("sidebar.playlists")}</h1>
        <div class="header-actions">
            {#if $isMobile}
                <button
                    class="btn-primary"
                    on:click={() => (showCreateForm = !showCreateForm)}
                    aria-expanded={showCreateForm}
                    aria-controls="create-form"
                >
                    <Icon name="plus" size={20} />
                    {$_("playlists.newPlaylist")}
                </button>
                <button
                    class="btn-secondary"
                    on:click|stopPropagation={openMobileImportMenu}
                    aria-haspopup="menu"
                >
                    <Icon name="upload" size={20} />
                    {$_("common.import", { default: "Import" })}
                </button>
            {:else}
                <button
                    class="btn-secondary"
                    on:click={() => (showImportModal = true)}
                    title={$_("playlists.importPlaylistHint", { default: "Import .m3u, .m3u8, JSON or text playlist" })}
                >
                    <Icon name="upload" size={20} />
                    {$_("playlists.importPlaylist", { default: "Import Playlist" })}
                </button>
                <button
                    class="btn-secondary"
                    on:click={handleImportFolder}
                >
                    <Icon name="folder" size={20} />
                    {$_("playlists.importFolder")}
                </button>
                <button
                    class="btn-primary"
                    on:click={() => (showCreateForm = !showCreateForm)}
                    aria-expanded={showCreateForm}
                    aria-controls="create-form"
                >
                    <Icon name="plus" size={20} />
                    {$_("playlists.newPlaylist")}
                </button>
            {/if}
        </div>
    </header>

    {#if $smartPlaylists.length > 0}
        <section class="smart-shelf" aria-label="Smart Playlists">
            <div class="smart-shelf-header">
                <span class="smart-shelf-title">
                    <Icon name="sparkles" size={15} />
                    <span>Smart Playlists</span>
                </span>
                <button type="button" class="smart-new-btn" on:click={() => (showSmartModal = true)}>
                    <Icon name="plus" size={14} />
                    <span>New Smart Playlist</span>
                </button>
            </div>
            <div class="smart-cards-row">
                {#each $smartPlaylists as sp (sp.id)}
                    {@const count = smartPlaylistCounts.get(sp.id) ?? 0}
                    <button
                        type="button"
                        class="smart-card"
                        on:click={() => goToSmartPlaylistDetail(sp.id)}
                    >
                        <span class="smart-card-icon"><Icon name={sp.icon || 'sparkles'} size={18} /></span>
                        <span class="smart-card-info">
                            <span class="smart-card-name">{sp.name}</span>
                            <span class="smart-card-count">{count} track{count === 1 ? '' : 's'}</span>
                        </span>
                    </button>
                {/each}
            </div>
        </section>
    {/if}

    <SmartPlaylistModal
        open={showSmartModal}
        on:close={() => (showSmartModal = false)}
        on:saved={(e) => goToSmartPlaylistDetail(e.detail.id)}
    />

    {#if showCreateForm}
        <div
            class="create-form animate-slide-up"
            id="create-form"
            role="form"
            aria-label="Create new playlist"
        >
            <input
                type="text"
                bind:value={newPlaylistName}
                on:keydown={handleCreateKeyDown}
                placeholder={$_("playlists.playlistNamePlaceholder")}
                aria-label="Playlist name"
            />
            <div class="create-form-actions">
                <button
                    class="btn-primary"
                    on:click={handleCreatePlaylist}
                    disabled={isCreating || !newPlaylistName.trim()}
                >
                    {isCreating
                        ? $_("playlists.creating")
                        : $_("common.create")}
                </button>
                <button
                    class="btn-secondary"
                    on:click={() => {
                        showCreateForm = false;
                        newPlaylistName = "";
                    }}
                >
                    {$_("common.cancel")}
                </button>
            </div>
        </div>
    {/if}

    {#if renamingPlaylist}
        <div
            class="create-form animate-slide-up"
            role="form"
            aria-label="Rename playlist"
        >
            <span class="rename-label"
                >{$_("playlists.renaming", { values: { name: renamingPlaylist.name } })}</span
            >
            <input
                type="text"
                bind:value={renameValue}
                on:keydown={handleRenameKeyDown}
                placeholder={$_("playlists.newNamePlaceholder")}
                aria-label="New playlist name"
            />
            <div class="create-form-actions">
                <button
                    class="btn-primary"
                    on:click={commitRename}
                    disabled={isRenaming || !renameValue.trim()}
                >
                    {isRenaming
                        ? $_("common.saving")
                        : $_("common.rename")}
                </button>
                <button class="btn-secondary" on:click={cancelRename}
                    >{$_("common.cancel")}</button
                >
            </div>
        </div>
    {/if}

    <VirtualizedGrid
        items={sortedPlaylists}
        bind:currentScrollTop
        initialScrollTop={currentScrollTop}
        onItemClick={handlePlaylistClick}
        onItemContextMenu={handlePlaylistContextMenu}
        emptyStateConfig={emptyState}
        let:item={playlist}
    >
        {@const cover = getCoverSrc(playlist)}
        {@const isNowPlaying = playingPlaylistId === playlist.id && playing}
        {@const isPaused = pausedPlaylistId === playlist.id}
        {@const pCount = $playlistTrackCounts[playlist.id]}

        <MediaCard
            {isNowPlaying}
            {isPaused}
            isPinned={isPinned("playlist", playlist.id, $pinnedItems)}
            coverTransitionName={$activeHeroKey === `playlist:${playlist.id}` ? "active-hero-art" : ""}
            playTooltip={$_("common.playPlaylist")}
            resumeTooltip={$_("common.resumePlaylist")}
            pauseTooltip={$_("common.pause")}
            ariaLabel={playlist.name}
            primaryText={playlist.name}
            secondaryText={pCount !== undefined ? `${pCount} ${pCount === 1 ? $_("common.song", { default: "song" }) : $_("common.songs", { default: "songs" })}` : $_("common.playlist")}
            on:play={() => handlePlayPlaylist(playlist.id)}
            on:pause={togglePlay}
        >
            <svelte:fragment slot="cover">
                {#if cover && !$failedImageUrls.has(cover)}
                    <img
                        src={cover}
                        alt={playlist.name}
                        loading="lazy"
                        decoding="async"
                        on:load={() => clearImageFailed(cover)}
                        on:error={() => markImageFailed(cover)}
                    />
                {:else}
                    <div
                        class="playlist-initials-cover"
                        style="background-color: {hashToColor(playlist.name || 'playlist')}"
                        aria-hidden="true"
                    >
                        {initialsFromName(playlist.name || "Playlist")}
                    </div>
                {/if}
            </svelte:fragment>
        </MediaCard>
    </VirtualizedGrid>

    <PlaylistImportModal bind:open={showImportModal} on:imported={handlePlaylistImported} />
</div>

<style>
    .playlist-view {
        display: flex;
        flex-direction: column;
        height: 100%;
        padding: 0;
    }

    .view-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: var(--spacing-lg) var(--spacing-md);
        flex-shrink: 0;
        gap: var(--spacing-sm);
    }

    .view-header h1 {
        font-size: 2rem;
        font-weight: var(--font-weight-bold);
    }

    .header-actions {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        flex-wrap: wrap;
    }

    .header-actions .btn-secondary,
    .header-actions .btn-primary {
        white-space: nowrap;
        flex-shrink: 0;
    }

    /* Mobile: hide the big heading => the pill tabs above already show
       which library view is active
       push the remaining
       actions (import/create) to the right since h1 no longer anchors the
       space between layout */
    :global(html.layout-mobile) .view-header h1 {
        display: none;
    }

    :global(html.layout-mobile) .view-header {
        justify-content: flex-start;
        padding: var(--spacing-sm) var(--spacing-md) 0;
    }

    :global(html.layout-mobile) .header-actions {
        width: 100%;
        gap: var(--spacing-sm);
        flex-wrap: wrap;
        justify-content: flex-start;
    }

    :global(html.layout-mobile) .header-actions::-webkit-scrollbar {
        display: none;
    }

    :global(html.layout-mobile) .header-actions .btn-secondary,
    :global(html.layout-mobile) .header-actions .btn-primary {
        min-height: 44px;
        padding: var(--spacing-xs) var(--spacing-md);
        font-size: var(--font-size-sm);
    }

    .create-form {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        margin: var(--spacing-sm) var(--spacing-md) 0;
        padding: var(--spacing-md);
        background-color: var(--bg-elevated);
        border-radius: var(--radius-md);
        flex-shrink: 0;
    }

    .create-form-actions {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        flex-shrink: 0;
    }

    :global(html.layout-mobile) .create-form {
        flex-direction: column;
        align-items: stretch;
    }

    :global(html.layout-mobile) .create-form input {
        width: 100%;
        min-height: 44px;
    }

    :global(html.layout-mobile) .create-form-actions {
        width: 100%;
    }

    :global(html.layout-mobile) .create-form-actions button {
        flex: 1;
        min-height: 44px;
    }

    .create-form input {
        flex: 1;
        padding: var(--spacing-sm) var(--spacing-md);
        background-color: var(--bg-surface);
        border-radius: var(--radius-sm);
        border: 1px solid var(--border-color);
        color: var(--text-primary);
    }

    .create-form input:focus {
        outline: none;
        border-color: var(--accent-primary);
    }

    .rename-label {
        font-size: var(--font-size-base);
        color: var(--text-secondary);
        white-space: nowrap;
        flex-shrink: 0;
    }

    :global(html.layout-mobile) .rename-label {
        display: none;
    }
    .smart-shelf {
        margin: 0 0 18px;
        display: flex;
        flex-direction: column;
        gap: 10px;
    }
    .smart-shelf-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
    }
    .smart-shelf-title {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        font-size: 0.82rem;
        font-weight: 700;
        text-transform: uppercase;
        letter-spacing: 0.06em;
        color: var(--text-secondary);
    }
    .smart-new-btn {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 6px 12px;
        border-radius: var(--radius-full, 9999px);
        border: 1px solid var(--border-color);
        background: var(--bg-elevated);
        color: var(--text-primary);
        font-size: 0.8rem;
        font-weight: 600;
        cursor: pointer;
        transition: background-color var(--transition-fast), border-color var(--transition-fast);
    }
    .smart-new-btn:hover {
        background: var(--bg-surface);
        border-color: var(--accent-primary);
    }
    .smart-cards-row {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(195px, 1fr));
        gap: var(--spacing-sm, 10px);
    }
    :global(html.layout-mobile) .smart-cards-row {
        display: flex;
        overflow-x: auto;
        padding-bottom: 4px;
        scrollbar-width: none;
    }
    :global(html.layout-mobile) .smart-cards-row::-webkit-scrollbar {
        display: none;
    }
    .smart-card {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 12px 14px;
        border-radius: var(--radius-lg, 12px);
        border: 1px solid var(--border-color);
        background: var(--bg-elevated);
        color: var(--text-primary);
        cursor: pointer;
        flex-shrink: 0;
        min-width: 185px;
        text-align: left;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), transform var(--transition-fast);
    }
    .smart-card:hover {
        border-color: color-mix(in srgb, var(--accent-primary) 45%, var(--border-color));
        background: var(--bg-surface);
        transform: translateY(-1px);
    }
    .smart-card-icon {
        width: 38px;
        height: 38px;
        border-radius: var(--radius-md, 8px);
        background: var(--accent-subtle);
        color: var(--accent-primary);
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
    }
    .smart-card-info {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
    }
    .smart-card-name {
        font-size: 0.88rem;
        font-weight: 600;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }
    .smart-card-count {
        font-size: 0.75rem;
        color: var(--text-secondary);
    }
    .playlist-initials-cover {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: #ffffff;
        font-size: 2.5rem;
        font-weight: 700;
        letter-spacing: 0.02em;
        user-select: none;
    }
</style>
