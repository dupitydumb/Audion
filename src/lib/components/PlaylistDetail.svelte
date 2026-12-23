<script lang="ts">
    import { _ } from "svelte-i18n";
    import { onMount } from "svelte";
    import type { Track, Playlist } from "$lib/api/tauri";
    import {
        getPlaylistTracks,
        deletePlaylist,
        renamePlaylist,
        exportPlaylistZip,
        formatDuration,
    } from "$lib/api/tauri";
    import { confirm } from "$lib/stores/dialogs";
    import { pinnedItems } from "$lib/stores/pinned";
    import { contextMenu } from "$lib/stores/ui";
    import { buildPlaylistContextMenu } from "$lib/menus/contextMenus";
    import { playTracks, addToQueue, currentPlaylistId, isPlaying, togglePlay } from "$lib/stores/player";
    import EmptyState from "./EmptyState.svelte";
    import { goToPlaylists, goToTracksMultiSelect, activeHeroKey } from "$lib/stores/view";
    import { isMobile, registerBackHandler } from "$lib/stores/mobile";
    import { longpress } from "$lib/actions/longpress";
    import { loadPlaylists, playlists, playlistPendingTracks, drainPendingTracks } from "$lib/stores/library";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
    import { multiSelect } from "$lib/stores/multiselect";
    import TrackList from "./track-list/TrackList.svelte";
    import {
        playlistCovers,
        setPlaylistCover,
        removePlaylistCover,
    } from "$lib/stores/playlistCovers";
    import {
        canDownload,
        downloadTracks,
        hasDownloadableTracks,
        needsDownloadLocation,
        showDownloadResult,
        type DownloadProgress,
    } from "$lib/services/downloadService";
    import { addToast } from "$lib/stores/toast";
    import Icon from "$lib/components/Icon.svelte";

    export let playlistId: number;

    let playlist: Playlist | null = null;
    let tracks: Track[] = [];
    let loading = true;
    let isEditing = false;
    let editName = "";
    let coverInput: HTMLInputElement;
    let coverHovered = false;
    let headerElement: HTMLElement | undefined = undefined;
    let isScrolledPastHero = false;

    $: isThisPlaylistPlaying = $isPlaying && $currentPlaylistId === playlistId;

    function handlePlayPause() {
        if (isThisPlaylistPlaying) {
            togglePlay();
        } else {
            handlePlayAll();
        }
    }

    function handleScroll(e: Event) {
        const target = e.currentTarget as HTMLElement;
        if (target && typeof target.scrollTop === "number") {
            const heroHeight = headerElement ? Math.max(120, headerElement.offsetHeight - 56) : 180;
            isScrolledPastHero = target.scrollTop >= heroHeight;
        }
    }

    function handleCoverTap() {
        if (!$isMobile || !playlist) return;
        coverInput?.click();
    }

    // in-place selection of this playlist's own tracks
    // (separate from MultiSelectTrackView's "add to playlist" flow)
    // batch operations are handled via the context menu, not here
    let selectModeActive = false;

    function enterSelectMode() {
        multiSelect.clearSelections();
        selectModeActive = true;
    }

    function exitSelectMode() {
        selectModeActive = false;
        multiSelect.clearSelections();
    }

    function handleWindowKeydown(e: KeyboardEvent) {
        if (e.key === "Escape" && selectModeActive) {
            exitSelectMode();
        }
    }

    function initialsFromName(name: string) {
        if (!name) return "PL";
        const parts = name.trim().split(/\s+/);
        const picked = parts.slice(0, 2).map((p) => p[0]?.toUpperCase() ?? "");
        return picked.join("") || name.slice(0, 2).toUpperCase();
    }

    function hashToColor(str: string) {
        let h = 0;
        for (let i = 0; i < str.length; i++)
            h = (h << 5) - h + str.charCodeAt(i);
        const hue = Math.abs(h) % 360;
        return `hsl(${hue} 30% 30%)`;
    }

    function generateSvgCover(name: string, size = 512) {
        const initials = initialsFromName(name);
        const bg = hashToColor(name || "playlist");
        const svg =
            `<svg xmlns='http://www.w3.org/2000/svg' width='${size}' height='${size}' viewBox='0 0 ${size} ${size}'>` +
            `<rect width='100%' height='100%' fill='${bg}'/>` +
            `<text x='50%' y='50%' dominant-baseline='middle' text-anchor='middle' font-family='Inter, system-ui, sans-serif' font-size='${Math.floor(size / 3)}' fill='white' font-weight='700'>${initials}</text>` +
            `</svg>`;
        return `data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(svg)))}`;
    }

    // Drain any tracks that were dropped onto this playlist while it was active
    // it reads and clears in one update
    // so multiple rapid drops won't double append
    $: if ($playlistPendingTracks[playlistId]?.length) {
        tracks = [...tracks, ...drainPendingTracks(playlistId)];
    }

    // Reactive cover source - updates instantly when playlistCovers changes
    $: coverSrc = (() => {
        if (!playlist) return generateSvgCover("Playlist");
        
        // 1. Check local session/custom cover overrides
        const custom = $playlistCovers && $playlistCovers[playlist.id];
        if (custom) return custom;
        
        // 2. Check database cover URL
        if (playlist.cover_url) return playlist.cover_url;
        
        // 3. Fallback to generated SVG
        return generateSvgCover(playlist.name || "Playlist");
    })();

    $: hasCustomCover =
        playlist && $playlistCovers && !!$playlistCovers[playlist.id];

    function handleCoverFile(e: Event) {
        const input = e.target as HTMLInputElement;
        const file = input?.files?.[0];
        if (!file || !playlist) return;
        const reader = new FileReader();
        reader.onload = () => {
            const result = reader.result as string;
            if (result && playlist) {
                setPlaylistCover(playlist.id, result);
                // Cover will update automatically via reactive statement
            }
        };
        reader.readAsDataURL(file);
        // Reset input to allow selecting the same file again
        input.value = "";
    }

    async function handleRemoveCover() {
        if (!playlist) return;

        if (
            !(await confirm(
                $_("playlist.removeCoverConfirm", { values: { name: playlist.name } }),
                {
                    title: $_("playlist.removeCoverTitle"),
                    confirmLabel: $_("playlist.remove"),
                    danger: true,
                },
            ))
        )
            return;

        removePlaylistCover(playlist.id);
        // Cover will update automatically to SVG via reactive statement
    }

    $: totalDuration = tracks.reduce((sum, t) => sum + (t.duration || 0), 0);
    $: playlist = $playlists.find((p) => p.id === playlistId) || null;

    // Download state
    let isDownloading = false;
    let downloadProgress = "";

    // Check if we have downloadable tracks that are NOT yet downloaded
    $: downloadableTracks = tracks.filter((t) => {
        // Must be downloadable (streaming source) AND not have a local_src yet
        return hasDownloadableTracks([t]) && !t.local_src;
    });

    $: hasDownloadable = downloadableTracks.length > 0;

    // Check if everything that CAN be downloaded IS downloaded
    $: allDownloaded =
        tracks.length > 0 &&
        tracks.every((t) => {
            // If it's local, it's downloaded.
            if (!t.source_type || t.source_type === "local") return true;
            // If it's streaming, it must have local_src
            return !!t.local_src;
        });

    function formatBytes(bytes: number): string {
        if (bytes === 0) return "0 B";
        const k = 1024;
        const sizes = ["B", "KB", "MB", "GB"];
        const i = Math.floor(Math.log(bytes) / Math.log(k));
        return parseFloat((bytes / Math.pow(k, i)).toFixed(1)) + " " + sizes[i];
    }

    async function handleDownloadAll() {
        if (isDownloading) return;

        if (needsDownloadLocation()) {
            addToast(
                $_("playlist.configureDownloadLocation"),
                "error",
            );
            return;
        }

        isDownloading = true;
        downloadProgress = $_("playlist.downloadStarting");

        try {
            const result = await downloadTracks(
                tracks,
                (progress: DownloadProgress) => {
                    const current = progress.current;
                    const total = progress.total;

                    if (progress.bytesTotal) {
                        const currentMB = formatBytes(
                            progress.bytesCurrent || 0,
                        );
                        const totalMB = formatBytes(progress.bytesTotal);
                        downloadProgress = `${current}/${total} (${currentMB}/${totalMB})`;
                    } else {
                        downloadProgress = `${current}/${total}`;
                    }
                },
            );

            showDownloadResult(result);
            // Refresh playlist tracks to update local_src status
            loadPlaylistData();
        } catch (error) {
            console.error("Download failed:", error);
            addToast(
                $_("playlist.downloadFailed"),
                "error",
            );
        } finally {
            isDownloading = false;
            downloadProgress = "";
        }
    }

    async function loadPlaylistData() {
        loading = true;
        try {
            tracks = await getPlaylistTracks(playlistId);
        } catch (error) {
            console.error("Failed to load playlist:", error);
        } finally {
            loading = false;
        }
    }

    function handleShufflePlay() {
        if (tracks.length === 0 || !playlist) return;
        const randomIndex = Math.floor(Math.random() * tracks.length);
        playTracks(tracks, randomIndex, {
            type: "playlist",
            playlistId,
            displayName: playlist.name,
        }, { shuffle: true });
    }

    function handlePlayAll() {
        if (tracks.length > 0) {
            playTracks(tracks, 0, {
                type: "playlist",
                playlistId: playlistId,
                displayName: playlist?.name ?? "Playlist",
            }, { shuffle: false });
        }
    }

    function handleAddSongs() {
        goToTracksMultiSelect(playlistId);
    }

    async function handleDelete() {
        if (
            !(await confirm(
                $_("playlist.deleteConfirm", { values: { name: playlist?.name } }),
                {
                    title: $_("playlist.deletePlaylist"),
                    confirmLabel: $_("playlist.delete"),
                    danger: true,
                },
            ))
        )
            return;

        try {
            await deletePlaylist(playlistId);
            await loadPlaylists();
            goToPlaylists();
        } catch (error) {
            console.error("Failed to delete playlist:", error);
        }
    }

    function startEditing() {
        editName = playlist?.name || "";
        isEditing = true;
    }

    async function handleRename() {
        if (!editName.trim() || !playlist) return;

        try {
            await renamePlaylist(playlistId, editName.trim());
            await loadPlaylists();
            isEditing = false;
        } catch (error) {
            console.error("Failed to rename playlist:", error);
        }
    }

    function handleKeyDown(e: KeyboardEvent) {
        if (e.key === "Enter") {
            handleRename();
        } else if (e.key === "Escape") {
            isEditing = false;
        }
    }

    // in select mode, Add to Queue / Export to Zip in the header menu 
    // scope to the current selection; everything else (Play, rename, delete...)
    // always stays scoped to the whole playlist
    function getSelectedTracks(): Track[] | undefined {
        if (!selectModeActive) return undefined;
        return tracks.filter((t) => $multiSelect.selectedTrackIds.has(t.id));
    }

    function handleHeaderContextMenu(e: MouseEvent) {
        e.preventDefault();
        if (!playlist) return;
        const selectedTracks = getSelectedTracks();
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildPlaylistContextMenu({
                playlist,
                tracks,
                selectedTracks,
                variant: "detail",
                onPlay: handlePlayAll,
                onAddToQueue: () => {
                    const targets = selectedTracks ?? tracks;
                    if (targets.length > 0) addToQueue(targets);
                },
                onRename: startEditing,
                onDelete: handleDelete,
                onExportZip: () => handleExportZip(selectedTracks),
                onRemoveCover: hasCustomCover ? handleRemoveCover : undefined,
                coverInput,
                t: $_,
            }),
        });
    }

    function openHeaderMenu(e: MouseEvent) {
        handleHeaderContextMenu(e);
    }

    onMount(() => {
        loadPlaylistData();
        const unregisterBack = registerBackHandler(() => {
            if (menuOpen) {
                closeMenu();
                return true;
            }
            if (isEditing) {
                isEditing = false;
                return true;
            }
            if (selectModeActive) {
                exitSelectMode();
                return true;
            }
            return false;
        });
        return unregisterBack;
    });

    // Reload when playlistId changes
    $: playlistId, loadPlaylistData();

    let menuOpen = false;
    let menuTriggerEl: HTMLButtonElement;

    function toggleMenu() {
        menuOpen = !menuOpen;
    }

    function closeMenu() {
        if (!menuOpen) return;
        menuOpen = false;
        // return focus to the trigger so keyboard users don't lose their place
        menuTriggerEl?.focus();
    }

    function handleMenuKeydown(e: KeyboardEvent) {
        if (!menuOpen) return;
        if (e.key === 'Escape') {
            e.stopPropagation();
            closeMenu();
        }
    }

    async function handleExportZip(selected?: Track[]) {
        closeMenu();
        if (!playlist) return;
        // select mode active with nothing selected => nothing to export
        if (selected && selected.length === 0) return;
        const trackIds = selected?.map((t) => t.id);

        try {
            addToast($_("playlist.exporting"), "info");

            const result = await exportPlaylistZip(playlistId, playlist.name, trackIds);
            if (!result) return; // user cancelled

            const skipped_count = result.skipped_count;
            const exported = result.track_count - skipped_count;
            const skippedMsg = skipped_count > 0
                ? ` (${$_("playlist.exportedSkipped", { values: { count: skipped_count } })})`
                : "";
            addToast(
                `${$_("playlist.exportedTracks", { values: { count: exported } })}${skippedMsg}`,
                "success",
            );
        } catch (e) {
            addToast($_("playlist.exportFailed", { values: { error: String(e) } }), "error");
        }
    }
</script>

<svelte:window on:keydown={handleWindowKeydown} />

<div class="playlist-detail" on:scroll={handleScroll}>
    {#if loading}
        <div class="loading">
            <div class="spinner"></div>
            <span
                >{$_("playlist.loading")}</span
            >
        </div>
    {:else if playlist}
        <!-- Sticky 56px Top Bar -->
        <div
            class="sticky-top-bar"
            class:scrolled={isScrolledPastHero}
            aria-label="Playlist navigation and actions"
        >
            <div class="sticky-left">
                <button
                    class="top-bar-btn"
                    on:click={goToPlaylists}
                    aria-label={$_("playlist.backToPlaylists")}
                    title={$_("playlist.backToPlaylists")}
                >
                    <Icon name="arrow-left" size={22} />
                </button>
                <span class="sticky-title" class:revealed={isScrolledPastHero}>
                    {playlist.name}
                </span>
            </div>
            <div class="sticky-right">
                <button
                    class="sticky-play-btn"
                    class:revealed={isScrolledPastHero}
                    on:click={handlePlayPause}
                    disabled={tracks.length === 0}
                    aria-label={isThisPlaylistPlaying ? $_("common.pause") : $_("common.play")}
                >
                    <Icon name={isThisPlaylistPlaying ? "pause" : "play"} size={18} />
                </button>
                <div class="menu-wrapper" role="presentation" on:keydown={handleMenuKeydown}>
                    <button
                        class="top-bar-btn"
                        on:click|stopPropagation={(e) => ($isMobile ? openHeaderMenu(e) : toggleMenu())}
                        title={$_("playlist.moreOptions")}
                        bind:this={menuTriggerEl}
                        aria-haspopup="menu"
                        aria-expanded={menuOpen}
                        aria-label={$_("playlist.moreOptions")}
                    >
                        <Icon name={$isMobile ? "more-vertical" : "more-horizontal"} size={20} />
                    </button>

                    {#if menuOpen}
                        <div class="menu-backdrop" role="presentation" on:click={closeMenu}></div>
                        <div class="dropdown-menu" role="menu">
                            <button class="dropdown-item" role="menuitem" on:click={() => { closeMenu(); startEditing(); }}>
                                <Icon name="edit" size={16} />
                                {$_('contextMenu.rename')}
                            </button>
                            <button class="dropdown-item" role="menuitem" on:click={() => { closeMenu(); coverInput?.click(); }}>
                                <Icon name="image" size={16} />
                                {hasCustomCover ? $_('playlist.changeCoverLabel') : $_('playlist.addCoverTooltip')}
                            </button>
                            {#if hasCustomCover}
                                <button class="dropdown-item danger" role="menuitem" on:click={() => { closeMenu(); handleRemoveCover(); }}>
                                    <Icon name="trash" size={16} />
                                    {$_('playlist.removeCoverTitle')}
                                </button>
                            {/if}
                            <button class="dropdown-item" role="menuitem" on:click={() => handleExportZip(getSelectedTracks())}>
                                <Icon name="folder" size={16} />
                                {$_('contextMenu.exportToZip')}
                            </button>
                            <div class="dropdown-separator"></div>
                            <button class="dropdown-item danger" role="menuitem" on:click={() => { closeMenu(); handleDelete(); }}>
                                <Icon name="trash" size={16} />
                                {$_('contextMenu.deletePlaylist')}
                            </button>
                        </div>
                    {/if}
                </div>
            </div>
        </div>

        <header
            class="playlist-header"
            on:contextmenu={handleHeaderContextMenu}
            use:longpress={{
                onLongPress: ({ clientX, clientY }) =>
                    handleHeaderContextMenu(
                        new MouseEvent("contextmenu", {
                            clientX,
                            clientY,
                            bubbles: true,
                            cancelable: true,
                        }),
                    ),
            }}
            role="region"
            aria-label="Playlist header"
            bind:this={headerElement}
        >
            <div
                class="playlist-cover"
                style:view-transition-name={$activeHeroKey === `playlist:${playlistId}` ? "active-hero-art" : "none"}
                on:mouseenter={() => (coverHovered = true)}
                on:mouseleave={() => (coverHovered = false)}
                on:click={handleCoverTap}
                role="button"
                tabindex="0"
                aria-label={hasCustomCover ? $_("playlist.changeCoverTooltip") : $_("playlist.addCoverTooltip")}
                on:keydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); coverInput?.click(); } }}
            >
                {#if coverSrc && !$failedImageUrls.has(coverSrc)}
                    <img
                        src={coverSrc}
                        alt={$_("playlist.coverAlt")}
                        class="cover-image"
                        on:load={() => clearImageFailed(coverSrc)}
                        on:error={() => markImageFailed(coverSrc)}
                    />
                {:else}
                    <img
                        src={generateSvgCover(playlist?.name || "Playlist")}
                        alt={$_("playlist.coverAlt")}
                        class="cover-image"
                    />
                {/if}
                <input
                    type="file"
                    accept="image/*"
                    bind:this={coverInput}
                    on:change={(e) => handleCoverFile(e)}
                    style="display:none"
                />
                {#if coverHovered || $isMobile}
                    <div class="cover-overlay" class:mobile-visible={$isMobile}>
                        {#if hasCustomCover}
                            <button
                                class="cover-overlay-btn cover-delete-btn"
                                on:click|stopPropagation={handleRemoveCover}
                                title={$_("playlist.removeCoverTooltip")}
                                aria-label={$_("playlist.removeCoverTooltip")}
                            >
                                <Icon name="trash" size={20} />
                            </button>
                        {/if}
                        <button
                            class="cover-overlay-btn cover-add-btn"
                            on:click|stopPropagation={() => coverInput?.click()}
                            title={hasCustomCover
                                ? $_("playlist.changeCoverTooltip")
                                : $_("playlist.addCoverTooltip")}
                            aria-label={hasCustomCover
                                ? $_("playlist.changeCoverTooltip")
                                : $_("playlist.addCoverTooltip")}
                        >
                            {#if hasCustomCover}
                                <Icon name="edit" size={20} />
                            {:else}
                                <Icon name="plus" size={20} />
                            {/if}
                        </button>
                    </div>
                {/if}
            </div>
            <div class="playlist-info">
                <span class="playlist-type" title={playlist.folder_path ?? undefined}>
                    {#if playlist.folder_path}
                        <Icon name="folder" size={12} />
                    {/if}
                    {$_("common.playlist")}
                </span>
                {#if isEditing}
                    <input
                        type="text"
                        bind:value={editName}
                        on:keydown={handleKeyDown}
                        on:blur={handleRename}
                        class="edit-input"
                        autofocus
                    />
                {:else}
                    <div class="playlist-title-row">
                        <h1 class="playlist-title" on:dblclick={startEditing}>
                            {playlist.name}
                        </h1>
                        {#if $isMobile}
                            <button
                                type="button"
                                class="title-edit-btn"
                                on:click={startEditing}
                                aria-label={$_("contextMenu.rename")}
                            >
                                <Icon name="edit" size={16} />
                            </button>
                        {/if}
                    </div>
                {/if}
                <div class="playlist-meta">
                    <span
                        >{$_("playlist.songsCount", { values: { count: tracks.length } })}</span
                    >
                    <span class="separator">•</span>
                    <span>{formatDuration(totalDuration)}</span>
                </div>
                <div class="playlist-actions">
                    {#if $isMobile}
                        <div class="mobile-action-left">
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click={handleShufflePlay}
                                disabled={tracks.length === 0}
                                aria-label={$_("liked.shuffle")}
                                title={$_("liked.shuffle")}
                            >
                                <Icon name="shuffle" size={20} />
                            </button>
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click={handleAddSongs}
                                aria-label={$_("playlist.addSongs")}
                                title={$_("playlist.addSongs")}
                            >
                                <Icon name="plus" size={20} />
                            </button>
                            {#if tracks.length > 0}
                                <button
                                    type="button"
                                    class="mobile-icon-action"
                                    class:active={selectModeActive}
                                    on:click={() => selectModeActive ? exitSelectMode() : enterSelectMode()}
                                    aria-label={$_("trackList.select", { default: "Select" })}
                                    title={$_("trackList.select", { default: "Select" })}
                                >
                                    <Icon name="check-circle" size={20} />
                                </button>
                            {/if}
                            {#if hasDownloadable || allDownloaded}
                                <button
                                    type="button"
                                    class="mobile-icon-action"
                                    class:downloaded={allDownloaded}
                                    on:click={handleDownloadAll}
                                    disabled={isDownloading || allDownloaded}
                                    aria-label={allDownloaded ? $_("album.downloaded") : $_("album.download")}
                                    title={allDownloaded ? $_("album.downloaded") : $_("album.download")}
                                >
                                    {#if isDownloading}
                                        <div class="spinner-sm"></div>
                                    {:else}
                                        <Icon name="download" size={20} />
                                    {/if}
                                </button>
                            {/if}
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click|stopPropagation={openHeaderMenu}
                                aria-label={$_("playlist.moreOptions")}
                                title={$_("playlist.moreOptions")}
                            >
                                <Icon name="more-vertical" size={20} />
                            </button>
                        </div>
                        <button
                            type="button"
                            class="mobile-fab-play"
                            on:click={handlePlayPause}
                            disabled={tracks.length === 0}
                            aria-label={isThisPlaylistPlaying ? $_("common.pause") : $_("common.play")}
                            title={isThisPlaylistPlaying ? $_("common.pause") : $_("common.play")}
                        >
                            <Icon name={isThisPlaylistPlaying ? "pause" : "play"} size={24} />
                        </button>
                    {:else}
                        <button
                            class="btn-primary play-all-btn"
                            on:click={handlePlayAll}
                            disabled={tracks.length === 0}
                        >
                            <Icon name="play" size={24} />
                            {$_("common.play")}
                        </button>

                        <button
                            class="btn-primary add-songs-btn"
                            on:click={handleAddSongs}
                        >
                            <Icon name="plus" size={24} />
                            {$_("playlist.addSongs")}
                        </button>

                        {#if hasDownloadable || allDownloaded}
                            <button
                                class="btn-secondary download-btn"
                                on:click={handleDownloadAll}
                                disabled={isDownloading ||
                                    (!hasDownloadable && !allDownloaded) ||
                                    allDownloaded}
                                class:downloaded={allDownloaded}
                            >
                                {#if isDownloading}
                                    <div class="spinner-sm"></div>
                                    <span>{downloadProgress}</span>
                                {:else if allDownloaded}
                                    <Icon name="download" size={24} />
                                    <span
                                        >{$_("album.downloaded")}</span
                                    >
                                {:else}
                                    <Icon name="download" size={24} />
                                    <span
                                        >{$_("album.download")}</span
                                    >
                                {/if}
                            </button>
                        {/if}
                    {/if}
                </div>
            </div>
        </header>

        <div class="playlist-tracks">
            {#if tracks.length > 0}
                <TrackList
                    {tracks}
                    showAlbum={false}
                    {playlistId}
                    externalScroll={true}
                    multiSelectMode={selectModeActive}
                    allowMultiSelectEntry={!selectModeActive}
                    onEnterMultiSelect={enterSelectMode}
                    onExitMultiSelect={exitSelectMode}
                    playbackContext={{
                        type: "playlist",
                        playlistId,
                        displayName: playlist?.name,
                    }}
                />
            {:else}
                <EmptyState
                    icon="music"
                    title={$_("playlist.emptyTitle")}
                    description={$_("playlist.emptyDescription")}
                    actionLabel={$_("playlist.addSongs")}
                    onAction={handleAddSongs}
                />
            {/if}
        </div>
    {:else}
        <div class="not-found">
            <h2>{$_("playlist.notFound")}</h2>
            <button class="btn-secondary" on:click={goToPlaylists}
                >{$_("playlist.backToPlaylists")}</button
            >
        </div>
    {/if}
</div>

<style>
    .playlist-detail {
        display: flex;
        flex-direction: column;
        height: 100%;
        overflow-y: auto;
        overflow-x: hidden;
        -webkit-overflow-scrolling: touch;
        overscroll-behavior-y: contain;
        position: relative;
    }

    .loading,
    .not-found {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        height: 100%;
        gap: var(--spacing-md);
        color: var(--text-secondary);
    }

    .spinner {
        width: 32px;
        height: 32px;
        border: 3px solid var(--bg-highlight);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: spin 1s linear infinite;
    }

    @keyframes spin {
        to {
            transform: rotate(360deg);
        }
    }

    .sticky-top-bar {
        position: sticky;
        top: 0;
        z-index: var(--z-sticky, 100);
        display: flex;
        align-items: center;
        justify-content: space-between;
        height: 56px;
        margin-bottom: -56px;
        padding: 0 var(--spacing-sm);
        background: transparent;
        border-bottom: 1px solid transparent;
        transition: background-color 0.22s ease, border-color 0.22s ease;
        flex-shrink: 0;
    }

    .sticky-top-bar.scrolled {
        background: color-mix(in srgb, var(--bg-base) 90%, transparent);
        backdrop-filter: blur(18px);
        -webkit-backdrop-filter: blur(18px);
        border-bottom-color: var(--border-subtle, var(--border-color));
    }

    :global(html.platform-android) .sticky-top-bar.scrolled {
        background: color-mix(in srgb, var(--bg-base) 96%, transparent);
        backdrop-filter: none;
        -webkit-backdrop-filter: none;
    }

    .sticky-left,
    .sticky-right {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
    }

    .sticky-left {
        min-width: 0;
        flex: 1;
    }

    .top-bar-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        background: color-mix(in srgb, var(--bg-elevated) 72%, transparent);
        color: var(--text-primary);
        display: flex;
        align-items: center;
        justify-content: center;
        border: none;
        cursor: pointer;
        flex-shrink: 0;
        transition: background-color var(--transition-fast);
    }

    .sticky-top-bar.scrolled .top-bar-btn {
        background: transparent;
    }

    .top-bar-btn:hover {
        background: var(--surface-subtle-hover, rgba(255, 255, 255, 0.12));
    }

    .sticky-title {
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        opacity: 0;
        transition: opacity 0.2s ease;
        padding: 0 var(--spacing-xs);
    }

    .sticky-title.revealed {
        opacity: 1;
    }

    .sticky-play-btn {
        width: 40px;
        height: 40px;
        min-width: 40px;
        min-height: 40px;
        border-radius: var(--radius-full);
        background: var(--accent-primary);
        color: var(--text-on-accent, #fff);
        display: flex;
        align-items: center;
        justify-content: center;
        border: none;
        cursor: pointer;
        flex-shrink: 0;
        opacity: 0;
        pointer-events: none;
        transition: opacity 0.2s ease, transform var(--transition-fast);
    }

    .sticky-play-btn.revealed {
        opacity: 1;
        pointer-events: auto;
    }

    .playlist-header {
        display: flex;
        gap: var(--spacing-lg);
        padding: calc(56px + var(--spacing-md)) var(--spacing-lg) var(--spacing-lg);
        background: linear-gradient(
            180deg,
            var(--bg-surface) 0%,
            var(--bg-base) 100%
        );
        position: relative;
        flex-shrink: 0;
    }

    .menu-wrapper {
        position: relative;
    }

    .menu-backdrop {
        position: fixed;
        inset: 0;
        z-index: 20;
    }

    .dropdown-menu {
        position: absolute;
        top: calc(100% + 6px);
        right: 0;
        z-index: 30;
        min-width: 180px;
        background-color: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        box-shadow: var(--shadow-lg);
        padding: var(--spacing-xs) 0;
        display: flex;
        flex-direction: column;
        transform-origin: top right;
        animation: popoverIn 0.18s var(--ease-spring-smooth, cubic-bezier(0.16, 1, 0.3, 1));
    }

    .dropdown-item {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        padding: var(--spacing-sm) var(--spacing-md);
        min-height: 44px;
        font-size: 0.9rem;
        color: var(--text-secondary);
        background: none;
        border: none;
        text-align: left;
        cursor: pointer;
        transition: background-color var(--transition-fast), color var(--transition-fast);
        width: 100%;
    }

    .dropdown-item:hover {
        background-color: var(--bg-elevated);
        color: var(--text-primary);
    }

    .dropdown-item.danger {
        color: var(--error-color, #f15e6c);
    }

    .dropdown-item.danger:hover {
        background-color: rgba(241, 94, 108, 0.1);
        color: var(--error-color, #f15e6c);
    }

    .dropdown-separator {
        height: 1px;
        background-color: var(--border-color);
        margin: var(--spacing-xs) 0;
    }

    .playlist-cover {
        width: 232px;
        height: 232px;
        border-radius: var(--radius-sm);
        background: linear-gradient(
            135deg,
            var(--bg-highlight) 0%,
            var(--bg-surface) 100%
        );
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
        color: var(--text-subdued);
        box-shadow: var(--shadow-lg);
        position: relative;
        overflow: hidden;
        cursor: pointer;
    }

    .cover-image {
        width: 100%;
        height: 100%;
        object-fit: cover;
        display: block;
        transition: transform 0.3s ease;
    }

    .playlist-cover:hover .cover-image {
        transform: scale(1.05);
    }

    .cover-overlay {
        position: absolute;
        inset: 0;
        background: linear-gradient(
            to top,
            rgba(0, 0, 0, 0.7) 0%,
            rgba(0, 0, 0, 0.3) 50%,
            rgba(0, 0, 0, 0) 100%
        );
        display: flex;
        align-items: flex-end;
        justify-content: space-between;
        padding: var(--spacing-sm);
        opacity: 0;
        animation: fadeIn 0.2s ease forwards;
    }

    @keyframes fadeIn {
        to {
            opacity: 1;
        }
    }

    .cover-overlay.mobile-visible {
        background: linear-gradient(
            to top,
            rgba(0, 0, 0, 0.55) 0%,
            transparent 55%
        );
        opacity: 1;
        animation: none;
    }

    .cover-overlay-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        background-color: rgba(0, 0, 0, 0.65);
        backdrop-filter: blur(8px);
        display: flex;
        align-items: center;
        justify-content: center;
        color: white;
        transition: background-color var(--transition-fast), border-color var(--transition-fast), color var(--transition-fast), opacity var(--transition-fast), transform var(--transition-fast);
        border: 1px solid rgba(255, 255, 255, 0.15);
    }

    .playlist-title-row {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        max-width: 100%;
    }

    .title-edit-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-secondary);
        flex-shrink: 0;
    }

    .title-edit-btn:active {
        background-color: var(--surface-subtle-hover, rgba(255, 255, 255, 0.12));
        color: var(--text-primary);
    }

    .cover-overlay-btn:hover {
        background-color: rgba(0, 0, 0, 0.8);
        transform: scale(1.1);
        border-color: rgba(255, 255, 255, 0.2);
    }

    .cover-delete-btn:hover {
        background-color: rgba(241, 94, 108, 0.8);
        border-color: rgba(241, 94, 108, 0.4);
    }

    .cover-add-btn:hover {
        background-color: var(--accent-primary);
        border-color: var(--accent-primary);
    }

    .playlist-info {
        display: flex;
        flex-direction: column;
        justify-content: flex-end;
        align-items: flex-start;
        min-width: 0;
        flex: 1;
    }

    .playlist-type {
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        text-transform: uppercase;
        color: var(--text-primary);
    }

    .playlist-title {
        font-size: 3rem;
        font-weight: var(--font-weight-bold);
        line-height: 1.1;
        margin: var(--spacing-sm) 0;
        color: var(--text-primary);
        cursor: text;
    }

    .edit-input {
        font-size: 3rem;
        font-weight: var(--font-weight-bold);
        background-color: var(--bg-surface);
        border: 2px solid var(--accent-primary);
        border-radius: var(--radius-sm);
        padding: var(--spacing-xs) var(--spacing-sm);
        margin: var(--spacing-sm) 0;
        width: 100%;
    }

    .playlist-meta {
        display: flex;
        flex-direction: row;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--spacing-sm);
        font-size: var(--font-size-base);
        color: var(--text-secondary);
        margin-bottom: var(--spacing-lg);
    }

    .separator {
        color: var(--text-subdued);
    }

    .playlist-actions {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
    }

    .play-all-btn,
    .add-songs-btn {
        font-size: var(--font-size-md);
        padding: var(--spacing-sm) var(--spacing-xl);
    }

    .playlist-tracks {
        flex: 1 0 auto;
    }

    .empty-state {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        height: 100%;
        gap: var(--spacing-sm);
        color: var(--text-subdued);
        text-align: center;
    }

    .empty-state h3 {
        font-size: 1.25rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .empty-state p {
        font-size: var(--font-size-base);
    }

    .btn-secondary.downloaded {
        border-color: var(--accent-primary);
        color: var(--accent-primary);
        cursor: default;
    }

    .btn-secondary.downloaded:hover {
        transform: none;
    }

    .spinner-sm {
        width: 16px;
        height: 16px;
        border: 2px solid var(--bg-highlight);
        border-top-color: var(--text-primary);
        border-radius: 50%;
        animation: spin 1s linear infinite;
    }

    /* ── Mobile ── */
    .playlist-header {
        -webkit-touch-callout: none;
    }

    :global(html.layout-mobile) .playlist-header {
        flex-direction: column;
        align-items: stretch;
        text-align: left;
        padding: calc(56px + var(--spacing-xs)) var(--spacing-md) var(--spacing-sm);
        gap: var(--spacing-md);
    }

    :global(html.layout-mobile) .playlist-cover {
        width: 180px;
        height: 180px;
        align-self: center;
        box-shadow: var(--shadow-lg);
    }

    :global(html.layout-mobile) .playlist-info {
        align-items: flex-start;
        width: 100%;
    }

    :global(html.layout-mobile) .playlist-type {
        display: none;
    }

    :global(html.layout-mobile) .playlist-title-row {
        justify-content: flex-start;
        width: 100%;
    }

    :global(html.layout-mobile) .playlist-title {
        font-size: 1.375rem;
        line-height: 1.2;
        word-break: break-word;
    }

    :global(html.layout-mobile) .edit-input {
        font-size: 1.375rem;
        text-align: left;
    }

    :global(html.layout-mobile) .playlist-meta {
        flex-wrap: wrap;
        justify-content: flex-start;
        margin-bottom: var(--spacing-sm);
    }

    :global(html.layout-mobile) .playlist-actions {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-sm);
        width: 100%;
    }

    .mobile-action-left {
        display: flex;
        align-items: center;
        gap: 4px;
    }

    .mobile-icon-action {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        background: transparent;
        border: none;
        color: var(--text-secondary);
        cursor: pointer;
        -webkit-tap-highlight-color: transparent;
    }

    .mobile-icon-action:disabled {
        opacity: 0.4;
        cursor: not-allowed;
    }

    .mobile-icon-action:active:not(:disabled) {
        background: var(--surface-subtle-hover);
        color: var(--text-primary);
    }

    .mobile-icon-action.active,
    .mobile-icon-action.downloaded {
        color: var(--accent-primary);
    }

    .mobile-fab-play {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 48px;
        height: 48px;
        min-width: 48px;
        min-height: 48px;
        border-radius: var(--radius-full);
        background: var(--accent-primary);
        color: var(--text-on-accent, #000000);
        border: none;
        cursor: pointer;
        box-shadow: var(--shadow-md);
        flex-shrink: 0;
    }

    .mobile-fab-play:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    .mobile-fab-play:active:not(:disabled) {
        transform: scale(0.95);
    }

    :global(html.layout-mobile) .playlist-tracks {
        padding-bottom: calc(var(--bottom-chrome-inset, 0px) + var(--safe-area-bottom, 0px));
    }

    :global(html.layout-mobile) .sticky-play-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }
</style>