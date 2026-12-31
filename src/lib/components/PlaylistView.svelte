<script lang="ts">
    import { _ } from "svelte-i18n";
    import { playlists, playlistTrackCounts, loadPlaylists } from "$lib/stores/library";
    import { isMobile } from "$lib/stores/mobile";
    import { goToPlaylistDetail, goToSmartPlaylistDetail, activeHeroKey } from "$lib/stores/view";
    import { tracks as libraryTracks } from "$lib/stores/library";
    import { likedTrackIds } from "$lib/stores/liked";
    import {
        smartPlaylists,
        smartPlaylistSignals,
        hiddenBuiltInIds,
        countSmartPlaylist,
        evaluateSmartPlaylist,
        playlistUsesSignals,
        duplicateSmartPlaylist,
        hideBuiltInPreset,
        restoreAllBuiltInPresets,
        type SmartPlaylist,
        type SmartPlaylistSignal,
    } from "$lib/stores/smartPlaylists";
    import { invoke } from "@tauri-apps/api/core";
    import { addToast } from "$lib/stores/toast";
    import { generatePlaylistCover } from "$lib/utils/playlistCover";
    import SmartPlaylistModal from "./SmartPlaylistModal.svelte";
    import type { Playlist } from "$lib/api/tauri";
    import {
        createPlaylist,
        getPlaylistTracks,
        deletePlaylist,
        renamePlaylist,
        beginFolderImport,
        pickFolder,
        getSonicSimilarityScores,
    } from "$lib/api/tauri";
    import { playlistCovers } from "$lib/stores/playlistCovers";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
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
    import {
        getPlaylistGridSort,
        setPlaylistGridSort,
        type PlaylistSortMode,
    } from "$lib/stores/gridSort";
    import { sortPlaylists } from "$lib/utils/sort";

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
    function generateSvgCover(name: string, size = 512, seed?: string | number): string {
        return generatePlaylistCover(name || "Playlist", { size, seed: seed ?? name });
    }

    let editingSmartPlaylist: SmartPlaylist | null = null;
    let smartImportInput: HTMLInputElement | undefined = undefined;
    let loadingSmartSignals = false;
    let lastSmartSignalTrackCount = -1;

    $: if (
        $smartPlaylists.some(playlistUsesSignals) &&
        $libraryTracks.length > 0 &&
        $libraryTracks.length !== lastSmartSignalTrackCount &&
        !loadingSmartSignals
    ) {
        void loadSmartShelfSignals($libraryTracks.map((t) => t.id));
    }

    async function loadSmartShelfSignals(trackIds: number[]) {
        if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window) || trackIds.length === 0) {
            return;
        }
        loadingSmartSignals = true;
        try {
            const rows = await invoke<SmartPlaylistSignal[]>("get_smart_playlist_signals", { trackIds });
            if (Array.isArray(rows) && rows.length > 0) {
                smartPlaylistSignals.update((prev) => {
                    const next = { ...prev };
                    for (const row of rows) {
                        next[row.track_id] = row;
                    }
                    return next;
                });
            }
            lastSmartSignalTrackCount = trackIds.length;
        } catch (err) {
            console.warn("[PlaylistView] Failed to load smart playlist signals:", err);
        } finally {
            loadingSmartSignals = false;
        }
    }

    function handleExportSmartPlaylists() {
        const custom = smartPlaylists.exportCustom();
        if (custom.length === 0) {
            addToast($_("smartPlaylists.noCustomToExport", { default: "No custom smart playlists to export" }), "info");
            return;
        }
        const blob = new Blob([JSON.stringify(custom, null, 2)], { type: "application/json" });
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = "audion-smart-playlists.json";
        a.click();
        URL.revokeObjectURL(url);
        addToast($_("smartPlaylists.exported", { values: { count: custom.length }, default: `Exported ${custom.length} smart playlist${custom.length === 1 ? "" : "s"}` }), "success");
    }

    async function handleImportSmartPlaylistsFile(e: Event) {
        const input = e.currentTarget as HTMLInputElement;
        const file = input?.files?.[0];
        if (!file) return;
        try {
            const text = await file.text();
            const parsed = JSON.parse(text);
            const list = Array.isArray(parsed) ? parsed : Array.isArray(parsed?.smartPlaylists) ? parsed.smartPlaylists : [];
            const count = smartPlaylists.importCustom(list, false);
            if (count > 0) {
                addToast($_("smartPlaylists.imported", { values: { count }, default: `Imported ${count} smart playlist${count === 1 ? "" : "s"}` }), "success");
            } else {
                addToast($_("smartPlaylists.importNoneFound", { default: "No valid smart playlists found in file" }), "error");
            }
        } catch (err) {
            console.error("[PlaylistView] Failed to import smart playlists:", err);
            addToast($_("smartPlaylists.importFailed", { default: "Failed to import smart playlists JSON" }), "error");
        } finally {
            input.value = "";
        }
    }

    async function evaluateForAction(sp: SmartPlaylist) {
        let sonicSimilarityScores: Record<number, number> | undefined;
        if (sp.sortBy === "sonic_similarity" && sp.sonicSeedTrackId) {
            try {
                sonicSimilarityScores = await getSonicSimilarityScores([sp.sonicSeedTrackId]);
            } catch {
                // Non-fatal fallback
            }
        }
        return evaluateSmartPlaylist(sp, $libraryTracks, $likedTrackIds, {
            signals: $smartPlaylistSignals,
            sonicSimilarityScores,
        });
    }

    async function handlePlaySmartPlaylist(sp: SmartPlaylist) {
        const matched = await evaluateForAction(sp);
        if (matched.length === 0) return;
        playTracks(matched, 0, {
            type: "library",
            displayName: sp.name,
        });
    }

    async function handleAddSmartPlaylistToQueue(sp: SmartPlaylist) {
        const matched = await evaluateForAction(sp);
        if (matched.length > 0) addToQueue(matched);
    }

    async function handleDeleteSmartPlaylist(sp: SmartPlaylist) {
        if (sp.builtin) return;
        const ok = await confirm($_("smartPlaylists.deleteConfirm", { values: { name: sp.name }, default: `Delete smart playlist "${sp.name}"?` }), {
            title: $_("smartPlaylists.deleteTitle", { default: "Delete Smart Playlist" }),
            confirmLabel: $_("smartPlaylists.delete", { default: "Delete" }),
            danger: true,
        });
        if (ok) smartPlaylists.remove(sp.id);
    }

    function handleSmartPlaylistContextMenu(sp: SmartPlaylist, e: MouseEvent) {
        e.preventDefault();
        const items: any[] = [
            {
                label: $_("common.play", { default: "Play" }),
                icon: "play",
                action: () => handlePlaySmartPlaylist(sp),
            },
            {
                label: $_("common.addToQueue", { default: "Add to Queue" }),
                icon: "queue-add",
                action: () => handleAddSmartPlaylistToQueue(sp),
            },
            { type: "separator" },
            {
                label: sp.builtin
                    ? $_("smartPlaylists.customizeCopy", { default: "Customize Copy" })
                    : $_("smartPlaylists.duplicate", { default: "Duplicate" }),
                icon: "copy",
                action: () => {
                    const copy = duplicateSmartPlaylist(sp.id);
                    if (copy) goToSmartPlaylistDetail(copy.id);
                },
            },
        ];
        if (sp.builtin) {
            items.push({
                label: $_("smartPlaylists.hidePreset", { default: "Hide Preset" }),
                icon: "eye-off",
                action: () => hideBuiltInPreset(sp.id),
            });
        } else {
            items.push(
                { type: "separator" },
                {
                    label: $_("smartPlaylists.editRules", { default: "Edit Rules" }),
                    icon: "edit",
                    action: () => {
                        editingSmartPlaylist = sp;
                        showSmartModal = true;
                    },
                },
                {
                    label: $_("smartPlaylists.delete", { default: "Delete" }),
                    icon: "trash",
                    danger: true,
                    action: () => handleDeleteSmartPlaylist(sp),
                },
            );
        }
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items,
        });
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
            map.set(sp.id, countSmartPlaylist(sp, $libraryTracks, $likedTrackIds, { signals: $smartPlaylistSignals }));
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

    // Sorting (persisted across page navigation)
    let playlistSortMode: PlaylistSortMode = getPlaylistGridSort("library");

    function updatePlaylistSortMode(mode: PlaylistSortMode) {
        playlistSortMode = mode;
        setPlaylistGridSort(mode, "library");
    }

    function playlistSortLabel(mode: PlaylistSortMode): string {
        switch (mode) {
            case "name-asc": return $_("trackList.sortTitleAZ", { default: "Name (A-Z)" });
            case "name-desc": return $_("trackList.sortTitleZA", { default: "Name (Z-A)" });
            case "tracks-desc": return $_("artist.mostSongs", { default: "Most Songs" });
            case "recent-created": return $_("sort.recentlyCreated", { default: "Recently Created" });
            default: return $_("trackList.sort", { default: "Sort" });
        }
    }

    function openPlaylistSortMenu(e: MouseEvent) {
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        contextMenu.set({
            visible: true,
            x: Math.max(8, rect.right - 170),
            y: rect.bottom + 6,
            items: [
                { label: $_("trackList.defaultOrder", { default: "Default" }), icon: playlistSortMode === "default" ? "check" : "list-music", action: () => updatePlaylistSortMode("default") },
                { label: $_("trackList.sortTitleAZ", { default: "Name (A-Z)" }), icon: playlistSortMode === "name-asc" ? "check" : "arrow-up", action: () => updatePlaylistSortMode("name-asc") },
                { label: $_("trackList.sortTitleZA", { default: "Name (Z-A)" }), icon: playlistSortMode === "name-desc" ? "check" : "arrow-down", action: () => updatePlaylistSortMode("name-desc") },
                { label: $_("artist.mostSongs", { default: "Most Songs" }), icon: playlistSortMode === "tracks-desc" ? "check" : "music", action: () => updatePlaylistSortMode("tracks-desc") },
                { label: $_("sort.recentlyCreated", { default: "Recently Created" }), icon: playlistSortMode === "recent-created" ? "check" : "clock", action: () => updatePlaylistSortMode("recent-created") },
            ],
        });
    }

    $: sortedPlaylists = sortPlaylists($playlists, playlistSortMode, $playlistTrackCounts).sort((a, b) => {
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
            {#if $playlists.length > 1}
                <button
                    type="button"
                    class="btn-secondary"
                    on:click|stopPropagation={openPlaylistSortMenu}
                    aria-haspopup="menu"
                    title={$_("trackList.sort", { default: "Sort" })}
                >
                    <Icon name="arrow-up-down" size={16} />
                    <span>{playlistSortLabel(playlistSortMode)}</span>
                </button>
            {/if}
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

    {#if $smartPlaylists.length > 0 || $hiddenBuiltInIds.size > 0}
        <section class="smart-shelf" aria-label={$_("smartPlaylists.title", { default: "Smart Playlists" })}>
            <div class="smart-shelf-header">
                <span class="smart-shelf-title">
                    <Icon name="sparkles" size={15} />
                    <span>{$_("smartPlaylists.title", { default: "Smart Playlists" })}</span>
                </span>
                <div class="smart-shelf-actions">
                    {#if $hiddenBuiltInIds.size > 0}
                        <button
                            type="button"
                            class="btn-secondary smart-new-btn"
                            on:click={restoreAllBuiltInPresets}
                            title={$_("smartPlaylists.restoreHiddenHint", { default: "Restore hidden built-in presets" })}
                        >
                            <Icon name="rotate-ccw" size={14} />
                            <span>{$_("smartPlaylists.restoreHidden", { values: { count: $hiddenBuiltInIds.size }, default: `Restore hidden (${$hiddenBuiltInIds.size})` })}</span>
                        </button>
                    {/if}
                    <input
                        type="file"
                        accept=".json,application/json"
                        bind:this={smartImportInput}
                        on:change={handleImportSmartPlaylistsFile}
                        style="display: none;"
                    />
                    <button
                        type="button"
                        class="btn-secondary smart-new-btn"
                        on:click={() => smartImportInput?.click()}
                        title={$_("smartPlaylists.importHint", { default: "Import smart playlists from JSON" })}
                    >
                        <Icon name="upload" size={14} />
                        <span>{$_("smartPlaylists.import", { default: "Import" })}</span>
                    </button>
                    <button
                        type="button"
                        class="btn-secondary smart-new-btn"
                        on:click={handleExportSmartPlaylists}
                        title={$_("smartPlaylists.exportHint", { default: "Export custom smart playlists to JSON" })}
                    >
                        <Icon name="download" size={14} />
                        <span>{$_("smartPlaylists.export", { default: "Export" })}</span>
                    </button>
                    <button
                        type="button"
                        class="btn-secondary smart-new-btn"
                        on:click={() => {
                            editingSmartPlaylist = null;
                            showSmartModal = true;
                        }}
                    >
                        <Icon name="plus" size={14} />
                        <span>{$_("smartPlaylists.new", { default: "New Smart Playlist" })}</span>
                    </button>
                </div>
            </div>
            <div class="smart-cards-row">
                {#each $smartPlaylists as sp (sp.id)}
                    {@const count = smartPlaylistCounts.get(sp.id) ?? 0}
                    <!-- svelte-ignore a11y_no_static_element_interactions -->
                    <div
                        class="smart-card-slot"
                        on:contextmenu={(e) => handleSmartPlaylistContextMenu(sp, e)}
                    >
                        <MediaCard
                            playTooltip={$_("common.playPlaylist")}
                            resumeTooltip={$_("common.resumePlaylist")}
                            pauseTooltip={$_("common.pause")}
                            ariaLabel={sp.name}
                            primaryText={sp.name}
                            secondaryText={`${count} ${count === 1 ? $_("common.song", { default: "song" }) : $_("common.songs", { default: "songs" })}`}
                            on:click={() => goToSmartPlaylistDetail(sp.id)}
                            on:play={() => handlePlaySmartPlaylist(sp)}
                            on:pause={togglePlay}
                        >
                            <svelte:fragment slot="cover">
                                <img
                                    src={generatePlaylistCover(sp.name, { seed: sp.id, size: 512 })}
                                    alt={sp.name}
                                    loading="lazy"
                                    decoding="async"
                                />
                            </svelte:fragment>
                        </MediaCard>
                    </div>
                {/each}
            </div>
        </section>
    {/if}

    <SmartPlaylistModal
        open={showSmartModal}
        editing={editingSmartPlaylist}
        on:close={() => {
            showSmartModal = false;
            editingSmartPlaylist = null;
        }}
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

    {#if $smartPlaylists.length > 0 && sortedPlaylists.length > 0}
        <div class="playlists-section-header">
            <span class="smart-shelf-title">
                <Icon name="list-music" size={15} />
                <span>{$_("sidebar.playlists")}</span>
            </span>
        </div>
    {/if}

    <VirtualizedGrid
        items={sortedPlaylists}
        bind:currentScrollTop
        initialScrollTop={currentScrollTop}
        externalScroll={true}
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
                    <img
                        src={generatePlaylistCover(playlist.name || "Playlist", { seed: playlist.id, size: 512 })}
                        alt={playlist.name}
                        loading="lazy"
                        decoding="async"
                    />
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
        overflow-y: auto;
        overflow-x: hidden;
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
        margin: 0 0 var(--spacing-sm);
        padding: 0 var(--spacing-md);
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
        flex-shrink: 0;
    }
    .playlists-section-header {
        padding: var(--spacing-md) var(--spacing-md) 0;
        display: flex;
        align-items: center;
        justify-content: space-between;
        flex-shrink: 0;
    }
    .smart-shelf-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-sm);
        flex-wrap: wrap;
    }
    .smart-shelf-actions {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        flex-wrap: wrap;
    }
    .smart-shelf-title {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-bold);
        text-transform: uppercase;
        letter-spacing: 0.06em;
        color: var(--text-secondary);
    }
    .smart-new-btn {
        padding: var(--spacing-xs) var(--spacing-md);
        font-size: var(--font-size-sm);
        gap: var(--spacing-xs);
        white-space: nowrap;
    }
    .smart-cards-row {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
        gap: var(--spacing-lg);
    }
    .smart-card-slot {
        min-width: 0;
    }
    :global(html.layout-mobile) .smart-cards-row {
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: var(--spacing-sm);
    }
</style>
