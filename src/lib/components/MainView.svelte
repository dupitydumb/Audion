<script lang="ts">
    import { _ } from "svelte-i18n";
    import {
        currentView,
        goToHome,
        goToLibraryAll,
        goToTracks,
        goToAlbums,
        goToArtists,
        goToPlaylists,
        goToLikedSongs,
        goToSettings,
        goBack,
        navigationHistory,
        navDirection,
        type ViewState,
    } from "$lib/stores/view";
    import {
        tracks,
        albums,
        artists,
        addTrackToLibrary,
        pushPendingTrack,
    } from "$lib/stores/library";
    import { isScanning } from "$lib/stores/progressiveScan";
    import {
        searchQuery,
        searchResults,
        SEARCH_LIMIT,
        clearSearch,
        restoreSuspendedSearch,
        clearSuspendedSearch,
        addQueryToHistory,
        searchHistory,
    } from "$lib/stores/search";
    import SearchHistoryDropdown from "./SearchHistoryDropdown.svelte";
    import ErrorBoundary from "./ErrorBoundary.svelte";
    import { isMobile, useDesktopTitleBar, mobileSearchOpen } from "$lib/stores/mobile";
    import MobileHome from "./MobileHome.svelte";
    import MobileLibraryAll from "./MobileLibraryAll.svelte";
    import DesktopHome from "./DesktopHome.svelte";
    import LikedSongs from "./LikedSongs.svelte";
    import EmptyState from "./EmptyState.svelte";
    import SyncStatus from "./SyncStatus.svelte";

    import TrackList from "./track-list/TrackList.svelte";
    import AlbumGrid from "./AlbumGrid.svelte";
    import AlbumDetail from "./AlbumDetail.svelte";
    import ArtistGrid from "./ArtistGrid.svelte";
    import ArtistDetail from "./ArtistDetail.svelte";
    import PlaylistView from "./PlaylistView.svelte";
    import PlaylistDetail from "./PlaylistDetail.svelte";
    import MultiSelectTrackView from "./MultiSelectTrackView.svelte";
    import SearchResults from "./SearchResults.svelte";

    import PluginManager from "./PluginManager.svelte";
    import Settings from "./Settings.svelte";
    import Recommendations from "./Recommendations.svelte";
    import MbDiscover from "./MbDiscover.svelte";
    import SubsonicHome from "./SubsonicHome.svelte";
    import SubsonicAlbumDetail from "./SubsonicAlbumDetail.svelte";
    import SubsonicArtistDetail from "./SubsonicArtistDetail.svelte";
    import Icon from "$lib/components/Icon.svelte";
    import {
        subsonicConnected,
        librarySourceFilter,
        filterTracksBySource,
        filterAlbumsBySource,
        filterArtistsBySource,
        type LibrarySourceFilter,
    } from "$lib/stores/subsonic";

    const sourceFilterOptions: { id: LibrarySourceFilter; label: string }[] = [
        { id: "all", label: "All" },
        { id: "local", label: "Local" },
        { id: "subsonic", label: "Subsonic" },
    ];

    $: effectiveSourceFilter = ($subsonicConnected
        ? $librarySourceFilter
        : "all") as LibrarySourceFilter;
    $: filteredTracks = filterTracksBySource($tracks, effectiveSourceFilter);
    $: filteredAlbums = filterAlbumsBySource($albums, $tracks, effectiveSourceFilter);
    $: filteredArtists = filterArtistsBySource($artists, $tracks, effectiveSourceFilter);

    import { tick, onMount, onDestroy } from "svelte";
    import { fade, fly } from "svelte/transition";
    import { isReducedMotion } from "$lib/motion";
    import { cubicOut } from "svelte/easing";
    import { hapticSelection } from "$lib/utils/haptics";

    let activeTransitionCount = 0;
    let isViewTransitioning = false;
    let transitionSafetyTimer: ReturnType<typeof setTimeout> | null = null;

    function syncTransitionClass(active: boolean) {
        isViewTransitioning = active;
        if (typeof document !== "undefined") {
            document.documentElement.classList.toggle("view-transitioning", active);
        }
    }

    function handleViewTransitionStart() {
        activeTransitionCount++;
        syncTransitionClass(true);
        if (transitionSafetyTimer) clearTimeout(transitionSafetyTimer);
        transitionSafetyTimer = setTimeout(() => {
            activeTransitionCount = 0;
            syncTransitionClass(false);
        }, 400);
    }

    function handleViewTransitionEnd() {
        activeTransitionCount = Math.max(0, activeTransitionCount - 1);
        if (activeTransitionCount === 0) {
            if (transitionSafetyTimer) {
                clearTimeout(transitionSafetyTimer);
                transitionSafetyTimer = null;
            }
            syncTransitionClass(false);
        }
    }

    onDestroy(() => {
        if (transitionSafetyTimer) clearTimeout(transitionSafetyTimer);
        syncTransitionClass(false);
    });

    const PEER_TAB_VIEWS = new Set(["home", "library-all", "discover", "plugins"]);
    const LIBRARY_SUBTABS = ["library-all", "tracks", "albums", "artists", "playlists"] as const;
    type LibrarySubtab = (typeof LIBRARY_SUBTABS)[number];

    let lastViewType: string = $currentView.type;
    let mobileTransitionMode: "crossfade" | "subtab" | "push" = "crossfade";
    let subtabDelta = 1;

    $: if ($currentView.type !== lastViewType) {
        const prev = lastViewType;
        const next = $currentView.type;
        const prevLibIdx = LIBRARY_SUBTABS.indexOf(prev as LibrarySubtab);
        const nextLibIdx = LIBRARY_SUBTABS.indexOf(next as LibrarySubtab);
        if (prevLibIdx !== -1 && nextLibIdx !== -1) {
            mobileTransitionMode = "subtab";
            subtabDelta = nextLibIdx >= prevLibIdx ? 1 : -1;
        } else if (PEER_TAB_VIEWS.has(prev) && PEER_TAB_VIEWS.has(next)) {
            mobileTransitionMode = "crossfade";
        } else {
            mobileTransitionMode = "push";
        }
        lastViewType = next;
    }

    function desktopDepth(
        _node: Element,
        { duration, isOut, back }: { duration: number; isOut: boolean; back: boolean }
    ) {
        return {
            duration,
            easing: cubicOut,
            css: (t: number) => {
                // t goes 0 -> 1 on in, 1 -> 0 on out
                const progress = isOut ? 1 - t : t;
                const y = isOut
                    ? (back ? 8 * progress : 0)
                    : (back ? 0 : 10 * (1 - t));
                const s = isOut
                    ? (back ? 1 - 0.015 * progress : 1 - 0.01 * progress)
                    : (back ? 1 + 0.012 * (1 - t) : 0.985 + 0.015 * t);
                return `opacity: ${t}; transform: translate3d(0, ${y}px, 0) scale(${s});`;
            },
        };
    }

    function mobileCrossfade(
        _node: Element,
        { duration, isOut }: { duration: number; isOut: boolean }
    ) {
        return {
            duration,
            easing: cubicOut,
            css: (t: number) => {
                const s = isOut ? 1 : 0.988 + 0.012 * t;
                return `opacity: ${t}; transform: translate3d(0, 0, 0) scale(${s});`;
            },
        };
    }

    function mobileSlide(
        _node: Element,
        { duration, x }: { duration: number; x: number }
    ) {
        return {
            duration,
            easing: cubicOut,
            css: (t: number) => `opacity: ${t}; transform: translate3d(${(1 - t) * x}px, 0, 0);`,
        };
    }

    function pageIn(node: Element) {
        if (isReducedMotion()) return { duration: 0 };
        if (!$isMobile) {
            return desktopDepth(node, { duration: 220, isOut: false, back: $navDirection === "back" });
        }
        if (mobileTransitionMode === "crossfade") {
            return mobileCrossfade(node, { duration: 180, isOut: false });
        }
        if (mobileTransitionMode === "subtab") {
            return mobileSlide(node, { x: subtabDelta > 0 ? 40 : -40, duration: 210 });
        }
        return mobileSlide(node, {
            x: $navDirection === "back" ? -32 : 48,
            duration: 240,
        });
    }

    function pageOut(node: Element) {
        if (isReducedMotion()) return { duration: 0 };
        if (!$isMobile) {
            return desktopDepth(node, { duration: 140, isOut: true, back: $navDirection === "back" });
        }
        if (mobileTransitionMode === "crossfade") {
            return mobileCrossfade(node, { duration: 130, isOut: true });
        }
        if (mobileTransitionMode === "subtab") {
            return mobileSlide(node, { x: subtabDelta > 0 ? -24 : 24, duration: 160 });
        }
        return mobileSlide(node, {
            x: $navDirection === "back" ? 48 : -32,
            duration: 190,
        });
    }
    import { getCurrentWebview } from "@tauri-apps/api/webview";

    import { confirm } from "$lib/stores/dialogs";
    import { addToast } from "$lib/stores/toast";
    import { isDragging, dragCounter, isDraggingLyrics } from "$lib/stores/dnd";
    import { importLyricsContent } from "$lib/stores/lyrics";
    import { get } from "svelte/store";
    import {
        addTrackToPlaylist,
        importAudioFile,
        importAudioBytes,
        type Track,
    } from "$lib/api/tauri";

    import type { SectionKey } from "./SearchResults.svelte";

    $: isSearching = $searchQuery.trim().length > 0;
    $: isLibraryView = ["library-all", "tracks", "albums", "artists", "playlists"].includes(
        $currentView.type,
    );

    // clear or restore search on navigation (only when the view actually changes)
    let _prevView = $currentView;
    let mobileTopBarHidden = false;
    let lastObservedScrollTop = 0;

    $: if ($currentView !== _prevView) {
        const nextView = $currentView;
        _prevView = nextView;
        mobileTopBarHidden = false;
        lastObservedScrollTop = 0;
        if ($navDirection === "back") {
            const restored = restoreSuspendedSearch(nextView);
            if (restored !== null) {
                mobileSearchInput = restored;
                if ($isMobile) mobileSearchOpen.set(true);
            } else {
                if (isSearching) clearSearch();
                if ($mobileSearchOpen) mobileSearchOpen.set(false);
            }
        } else {
            const isDetail = ["album-detail", "artist-detail", "playlist-detail"].includes(nextView.type);
            if (!isDetail) {
                clearSuspendedSearch();
            }
            if (isSearching) clearSearch();
            if ($mobileSearchOpen) mobileSearchOpen.set(false);
        }
    }

    $: if ($mobileSearchOpen || isSearching) {
        mobileTopBarHidden = false;
        tick().then(() => mobileSearchInputEl?.focus());
    }

    function handleMobileContentScroll(e: Event) {
        if (!$isMobile || !isLibraryView || $mobileSearchOpen || isSearching) return;
        const target = e.target as HTMLElement | null;
        if (!target || target.scrollHeight <= target.clientHeight + 48) return;
        const st = target.scrollTop;
        const delta = st - lastObservedScrollTop;
        if (st <= 16) {
            mobileTopBarHidden = false;
        } else if (delta > 10 && st > 56) {
            mobileTopBarHidden = true;
        } else if (delta < -8) {
            mobileTopBarHidden = false;
        }
        lastObservedScrollTop = st;
    }

    // Horizontal swipe navigation between Library sub-tabs
    let libSwipeStartX = 0;
    let libSwipeStartY = 0;
    let libSwipeStartTime = 0;
    let libSwipeActive = false;

    function navigateLibrarySubtab(tab: LibrarySubtab) {
        switch (tab) {
            case "library-all":
                goToLibraryAll();
                break;
            case "tracks":
                goToTracks();
                break;
            case "albums":
                goToAlbums();
                break;
            case "artists":
                goToArtists();
                break;
            case "playlists":
                goToPlaylists();
                break;
        }
    }

    function handleLibrarySwipeStart(e: TouchEvent) {
        if (!$isMobile || !isLibraryView || isSearching || $mobileSearchOpen || e.touches.length !== 1) return;
        const target = e.target as HTMLElement | null;
        // Yield to iOS left-edge back zone, TrackList swipe-to-queue rows, sliders, and horizontal carousels
        if (e.touches[0].clientX <= 24) return;
        if (target?.closest('.track-row, .carousel-container, .mobile-library-tabs, [role="slider"]')) return;
        libSwipeStartX = e.touches[0].clientX;
        libSwipeStartY = e.touches[0].clientY;
        libSwipeStartTime = performance.now();
        libSwipeActive = true;
    }

    function handleLibrarySwipeEnd(e: TouchEvent) {
        if (!libSwipeActive || e.changedTouches.length === 0) return;
        libSwipeActive = false;
        const touch = e.changedTouches[0];
        const dx = touch.clientX - libSwipeStartX;
        const dy = touch.clientY - libSwipeStartY;
        const dt = Math.max(1, performance.now() - libSwipeStartTime);
        const velocity = Math.abs(dx) / dt;

        if (Math.abs(dx) < Math.abs(dy) * 1.45) return;
        if (Math.abs(dx) < 56 && !(Math.abs(dx) > 28 && velocity > 0.45)) return;

        const currentIdx = LIBRARY_SUBTABS.indexOf($currentView.type as LibrarySubtab);
        if (currentIdx === -1) return;
        const nextIdx = dx < 0 ? currentIdx + 1 : currentIdx - 1;
        if (nextIdx >= 0 && nextIdx < LIBRARY_SUBTABS.length) {
            hapticSelection();
            navigateLibrarySubtab(LIBRARY_SUBTABS[nextIdx]);
        }
    }

    $: showMobileBack =
        $navigationHistory.canGoBack &&
        ($currentView.type === "settings" ||
            $currentView.type === "listenbrainz" ||
            $currentView.type === "subsonic" ||
            $currentView.type === "subsonic-album" ||
            $currentView.type === "subsonic-artist");

    $: mobileTopTitle = (() => {
        if (isSearching) return $_("main.searchResults");
        switch ($currentView.type) {
            case "home":
                return "Audion";
            case "library-all":
            case "tracks":
            case "albums":
            case "artists":
            case "playlists":
                return $_("sidebar.library");
            case "discover":
                return $_("sidebar.discover");
            case "plugins":
                return $_("sidebar.plugins");
            case "settings":
                return $_("sidebar.settings");
            case "liked-songs":
                return $_("sidebar.likedSongs");
            case "listenbrainz":
                return $_("sidebar.recommendations");
            case "subsonic":
            case "subsonic-album":
            case "subsonic-artist":
                return $_("sidebar.subsonic", { default: "Subsonic" });
            case "album-detail":
                return $_("album.type");
            case "artist-detail":
                return $currentView.name || $_("artist.type");
            case "playlist-detail":
                return $currentView.name || $_("common.playlist");
            case "tracks-multiselect":
                return $_("trackList.selectTracks");
            default:
                return "Audion";
        }
    })();
    let dropTargetPlaylist: ViewState | null = null;

    let sectionLabels: Record<SectionKey, string>;
    $: sectionLabels = {
        tracks: $_("common.tracks"),
        albums: $_("sidebar.albums"),
        artists: $_("sidebar.artists"),
        playlists: $_("sidebar.playlists"),
    };

    let sectionOrder: SectionKey[] = [
        "tracks",
        "albums",
        "artists",
        "playlists",
    ];
    let activeSearchFilter: "all" | SectionKey = "all";
    let lastSearchQueryForFilter = "";

    $: {
        const trimmed = $searchQuery.trim();
        if (trimmed !== lastSearchQueryForFilter) {
            lastSearchQueryForFilter = trimmed;
            if (activeSearchFilter !== "all") activeSearchFilter = "all";
        }
    }

    function selectSearchFilter(filter: "all" | SectionKey) {
        activeSearchFilter = activeSearchFilter === filter && filter !== "all" ? "all" : filter;
    }

    // Mobile search bar state
    let mobileSearchInput = "";
    let mobileSearchInputEl: HTMLInputElement;
    let mobileHistoryRef: SearchHistoryDropdown | null = null;
    let mobileSearchFocused = false;
    $: showMobileHistory = mobileSearchFocused && mobileSearchInput.trim() === "" && $searchHistory.length > 0;

    function handleMobileSearchInput() {
        searchQuery.set(mobileSearchInput);
    }

    function openMobileSearch() {
        mobileSearchOpen.set(true);
        tick().then(() => mobileSearchInputEl?.focus());
    }

    function clearMobileSearchInput() {
        mobileSearchInput = "";
        clearSuspendedSearch();
        clearSearch();
        tick().then(() => mobileSearchInputEl?.focus());
    }

    function closeMobileSearch() {
        mobileSearchOpen.set(false);
        mobileSearchInput = "";
        clearSuspendedSearch();
        clearSearch();
    }

    $: if (!$mobileSearchOpen && $searchQuery === "" && mobileSearchInput !== "") {
        mobileSearchInput = "";
    }

    $: if ($mobileSearchOpen && mobileSearchInputEl) {
        tick().then(() => mobileSearchInputEl?.focus());
    }

    // Drag & Drop logic
    // isDragging and dragCounter are shared via $lib/stores/dnd
    // so LyricsPanel can read them and show its own overlay.
    let dropError = "";

    // keep in sync with SUPPORTED_EXTENSIONS in src-tauri/src/scanner/walker.rs
    const AUDIO_EXTENSIONS = new Set([
        "mp3", "mp2", "mp1",
        "flac", "alac", "wav", "wave", "aiff", "aif", "aifc", "afc", "caf",
        "ogg", "oga", "opus",
        "m4a", "m4b", "m4p", "m4r", "mp4", "mov",
        "aac",
        "mka", "webm",
    ]);
    const LYRICS_EXTENSIONS = new Set(["lrc", "ttml", "xml", "srt"]);
    const AUDIO_FORMATS_LABEL = [...AUDIO_EXTENSIONS]
        .map((ext) => ext.toUpperCase())
        .join(", ");

    function getExt(name: string): string {
        return name.split(".").pop()?.toLowerCase() ?? "";
    }

    function isAudioFile(file: File) {
        return (
            file.type.startsWith("audio/") ||
            AUDIO_EXTENSIONS.has(getExt(file.name))
        );
    }

    async function maybeAddToPlaylist(track: Track) {
        const view = get(currentView);
        if (view.type !== "playlist-detail" || !view.id) return;
        try {
            await addTrackToPlaylist(view.id, track.id);
            pushPendingTrack(view.id, track);
        } catch (e) {
            console.warn("[DND] addTrackToPlaylist failed", e);
        }
    }

    async function handleDrop(event: any) {
        try {
            if (event && typeof event.preventDefault === "function")
                event.preventDefault();
        } catch (e) {}

        isDragging.set(false);
        dragCounter.set(0);
        dropError = "";
        dropTargetPlaylist = null;

        // Normalize files: support DataTransferFile (File objects) and synthetic { name, path } objects
        let incomingFiles: any[] = [];
        try {
            if (event?.dataTransfer?.files) {
                // FileList or Array-like
                incomingFiles = Array.from(event.dataTransfer.files as any);
            } else if (Array.isArray(event?.dataTransfer?.files)) {
                incomingFiles = event.dataTransfer.files;
            } else if (Array.isArray(event?.dataTransfer)) {
                incomingFiles = event.dataTransfer;
            } else if (event?.dataTransfer && event.dataTransfer.paths) {
                incomingFiles = event.dataTransfer.paths.map((p: string) => ({
                    name: p.split(/[\\\/]/).pop(),
                    path: p,
                }));
            } else if (event?.dataTransfer && event.dataTransfer.filesPaths) {
                incomingFiles = event.dataTransfer.filesPaths.map(
                    (p: string) => ({ name: p.split(/[\\\/]/).pop(), path: p }),
                );
            } else if (Array.isArray(event)) {
                incomingFiles = event;
            } else if (event?.payload?.paths) {
                incomingFiles = event.payload.paths.map((p: string) => ({
                    name: p.split(/[\\\/]/).pop(),
                    path: p,
                }));
            }
        } catch (e) {
            console.warn("Failed to normalize drop payload", e);
        }

        if (!incomingFiles.length) {
            dropError = $_("main.noAudioFilesDetected");
            return;
        }

        for (const file of incomingFiles) {
            // Extension check .it catch unsupported files before hitting the backend
            const fileName: string =
                (file as any).name ?? (file as any).path ?? "";
            if (fileName) {
                const ext = getExt(fileName);
                if (LYRICS_EXTENSIONS.has(ext)) {
                    addToast(
                        $_("main.dropLyricsHint"),
                        "error",
                    );
                    continue;
                }
                if (!isAudioFile(file as File) && !AUDIO_EXTENSIONS.has(ext)) {
                    addToast(
                        `${$_("main.unsupportedFileType")} (${AUDIO_FORMATS_LABEL}).`,
                        "error",
                    );
                    continue;
                }
            }

            // If file is a plain path object
            const maybePath: string | undefined =
                (file as any).path ||
                (file as any).filesystemPath ||
                ((file as any).name && /[:\\/]/.test((file as any).name)
                    ? (file as any).name
                    : undefined);

            if (maybePath) {
                // Use backend import by path
                try {
                    console.log("[DND] importing by path:", maybePath);
                    const result = await importAudioFile(maybePath, false);
                    if (result === "duplicate") {
                        const overwrite = await confirm(
                            $_("main.fileExistsOverwrite", { values: { name: (file as any).name } }),
                            {
                                confirmLabel: $_("main.overwrite"),
                                cancelLabel: $_("main.skip"),
                            },
                        );
                        if (overwrite) {
                            const r2 = await importAudioFile(maybePath, true);
                            if (typeof r2 === "object") {
                                console.log(
                                    "Imported (webview, overwritten)",
                                    r2.title,
                                );
                                addTrackToLibrary(r2);
                                await maybeAddToPlaylist(r2);
                            } else {
                                dropError = $_("main.importFailed", { values: {
                                        name:
                                            (file as any).name || maybePath,
                                        error: String(r2),
                                    } });
                            }
                        }
                    } else if (typeof result === "object") {
                        console.log("Imported (webview)", result.title);
                        addTrackToLibrary(result);
                        await maybeAddToPlaylist(result);
                    } else {
                        dropError = $_("main.importFailed", { values: {
                                name: (file as any).name || maybePath,
                                error: String(result),
                            } });
                    }
                } catch (e) {
                    dropError = $_("main.importFailed", { values: {
                            name: (file as any).name || maybePath,
                            error: String(e),
                        } });
                }
            } else if ((file as any).arrayBuffer) {
                // Browser File: read bytes and call importAudioBytes
                try {
                    const arrayBuffer = await (file as File).arrayBuffer();
                    const bytes = new Uint8Array(arrayBuffer);
                    let binary = "";
                    for (let i = 0; i < bytes.length; i++)
                        binary += String.fromCharCode(bytes[i]);
                    const base64Data = btoa(binary);
                    const result = await importAudioBytes(
                        (file as any).name || "unknown",
                        base64Data,
                        false,
                    );
                    if (result === "duplicate") {
                        const overwrite = await confirm(
                            $_("main.fileExistsOverwrite", { values: { name: (file as any).name } }),
                            {
                                confirmLabel: $_("main.overwrite"),
                                cancelLabel: $_("main.skip"),
                            },
                        );
                        if (overwrite) {
                            const r2 = await importAudioBytes(
                                (file as any).name || "unknown",
                                base64Data,
                                true,
                            );
                            if (typeof r2 === "object") {
                                console.log(
                                    "Imported bytes (overwritten)",
                                    r2.title,
                                );
                                addTrackToLibrary(r2);
                                await maybeAddToPlaylist(r2);
                            } else {
                                dropError = $_("main.importFailed", { values: {
                                        name: (file as any).name,
                                        error: String(r2),
                                    } });
                            }
                        }
                    } else if (typeof result === "object") {
                        console.log("Imported bytes", result.title);
                        addTrackToLibrary(result);
                        await maybeAddToPlaylist(result);
                    } else {
                        dropError = $_("main.importFailed", { values: { name: (file as any).name, error: String(result) } });
                    }
                } catch (e) {
                    dropError = $_("main.readFailed", { values: { name: (file as any).name, error: String(e) } });
                }
            } else {
                console.warn("Unsupported drop item", file);
            }
        }
    }

    function hasFiles(dt: DataTransfer | null | undefined) {
        try {
            if (!dt) return false;
            const types = dt.types as any;
            if (!types) return false;
            for (let i = 0; i < types.length; i++) {
                const t = String(types[i] || "").toLowerCase();
                if (
                    t === "files" ||
                    t === "application/x-moz-file" ||
                    t === "file"
                )
                    return true;
            }
        } catch (e) {
            // ignore
        }
        return false;
    }

    // Add native capture-phase listeners to help when webview swallows events
    onMount(() => {
        const isOverLyricsPanel = (e: DragEvent): boolean =>
            e.target instanceof Element &&
            e.target.closest(".lyrics-panel") !== null;

        const nativeEnter = (e: DragEvent) => {
            if (isOverLyricsPanel(e)) return;
            try {
                if (hasFiles(e.dataTransfer)) {
                    e.preventDefault();
                    handleDragEnter(e);
                }
            } catch (err) {}
        };
        const nativeOver = (e: DragEvent) => {
            if (isOverLyricsPanel(e)) return;
            try {
                if (hasFiles(e.dataTransfer)) {
                    e.preventDefault();
                    handleDragOver(e);
                    e.dataTransfer!.dropEffect = "copy";
                }
            } catch (err) {}
        };
        const nativeLeave = (e: DragEvent) => {
            if (isOverLyricsPanel(e)) return;
            try {
                if (hasFiles(e.dataTransfer)) {
                    e.preventDefault();
                    handleDragLeave(e);
                }
            } catch (err) {}
        };
        const nativeDrop = (e: DragEvent) => {
            if (isOverLyricsPanel(e)) return;
            try {
                if (hasFiles(e.dataTransfer)) {
                    e.preventDefault();
                    handleDrop(e);
                }
            } catch (err) {}
        };

        window.addEventListener("dragenter", nativeEnter, true);
        window.addEventListener("dragover", nativeOver, true);
        window.addEventListener("dragleave", nativeLeave, true);
        window.addEventListener("drop", nativeDrop, true);

        // Register Tauri webview drag-drop event listener (desktop webview)
        let unlistenWebview: (() => void) | null = null;

        (async () => {
            try {
                const webview = await getCurrentWebview();
                unlistenWebview = await webview.onDragDropEvent(
                    async (event) => {
                        console.log(
                            "[DND] webview onDragDropEvent",
                            event.payload.type,
                            event.payload,
                        );
                        const p: any = event.payload;
                        if (p.type === "enter") {
                            dragCounter.update((n) => {
                                if (n === 0) {
                                    const view = get(currentView);
                                    dropTargetPlaylist =
                                        view.type === "playlist-detail"
                                            ? view
                                            : null;
                                }
                                return n + 1;
                            });
                            // Filenames available on enter in Tauri . detect lyrics early
                            const enterPaths: string[] = p.paths || [];
                            isDraggingLyrics.set(
                                enterPaths.length > 0 &&
                                    enterPaths.every((fp) =>
                                        LYRICS_EXTENSIONS.has(getExt(fp)),
                                    ),
                            );
                            isDragging.set(true);
                        } else if (p.type === "over") {
                            isDragging.set(true);
                        } else if (p.type === "drop") {
                            isDragging.set(false);
                            isDraggingLyrics.set(false);
                            dragCounter.set(0);
                            dropTargetPlaylist = null;
                            const paths: string[] = p.paths || [];
                            for (const fp of paths) {
                                const fpExt = getExt(fp);
                                if (LYRICS_EXTENSIONS.has(fpExt)) {
                                    try {
                                        const { invoke } = await import(
                                            "@tauri-apps/api/core"
                                        );
                                        const content = await invoke<string>(
                                            "read_lyrics_file",
                                            { path: fp },
                                        );
                                        const fmt: "lrc" | "ttml" | "srt" =
                                            fpExt === "ttml" || fpExt === "xml"
                                                ? "ttml"
                                                : fpExt === "srt"
                                                  ? "srt"
                                                  : "lrc";
                                        await importLyricsContent(content, fmt);
                                    } catch (e) {
                                        console.error(
                                            "[DND] lyrics import failed",
                                            fp,
                                            e,
                                        );
                                        addToast(
                                            $_("main.lyricsImportFailed"),
                                            "error",
                                        );
                                    }
                                    continue;
                                }
                                try {
                                    console.log("[DND] webview drop path:", fp);
                                    const result = await importAudioFile(
                                        fp,
                                        false,
                                    );
                                    if (result === "duplicate") {
                                        const name =
                                            fp.split(/[\\\/]/).pop() || fp;
                                        const overwrite = await confirm(
                                            $_("main.fileExistsOverwrite", { values: { name } }),
                                            {
                                                confirmLabel: $_(
                                                    "main.overwrite"),
                                                cancelLabel: $_("main.skip"),
                                            },
                                        );
                                        if (overwrite) {
                                            const r2 = await importAudioFile(
                                                fp,
                                                true,
                                            );
                                            if (typeof r2 === "object") {
                                                console.log(
                                                    "Imported (webview, overwritten)",
                                                    r2.title,
                                                );
                                                addTrackToLibrary(r2);
                                                await maybeAddToPlaylist(r2);
                                            }
                                        }
                                    } else if (typeof result === "object") {
                                        console.log(
                                            "Imported (webview)",
                                            result.title,
                                        );
                                        addTrackToLibrary(result);
                                        await maybeAddToPlaylist(result);
                                    } else {
                                        console.warn(
                                            "Import result",
                                            result,
                                            fp,
                                        );
                                    }
                                } catch (e) {
                                    console.error(
                                        "[DND] importAudioFile failed for",
                                        fp,
                                        e,
                                    );
                                }
                            }
                        } else {
                            // cancel
                            isDragging.set(false);
                            isDraggingLyrics.set(false);
                            dragCounter.set(0);
                            dropTargetPlaylist = null;
                        }
                    },
                );
            } catch (e) {
                console.warn(
                    "[DND] getCurrentWebview.onDragDropEvent not available",
                    e,
                );
            }
        })();

        return () => {
            window.removeEventListener("dragenter", nativeEnter, true);
            window.removeEventListener("dragover", nativeOver, true);
            window.removeEventListener("dragleave", nativeLeave, true);
            window.removeEventListener("drop", nativeDrop, true);
            if (unlistenWebview) {
                try {
                    unlistenWebview();
                } catch (e) {}
            }
        };
    });

    function handleDragOver(event: DragEvent) {
        if (!hasFiles(event.dataTransfer)) return;
        event.preventDefault();
        isDragging.set(true);
    }

    function handleDragEnter(event: DragEvent) {
        if (!hasFiles(event.dataTransfer)) return;
        event.preventDefault();
        dragCounter.update((n) => {
            if (n === 0) {
                const view = get(currentView);
                dropTargetPlaylist =
                    view.type === "playlist-detail" ? view : null;
            }
            return n + 1;
        });
        isDragging.set(true);
    }

    function handleDragLeave(event: DragEvent) {
        if (!hasFiles(event.dataTransfer)) return;
        event.preventDefault();
        dragCounter.update((n) => {
            const next = n - 1;
            if (next <= 0) isDragging.set(false);
            return next <= 0 ? 0 : next;
        });
    }
</script>

<svelte:window
    on:dragenter={handleDragEnter}
    on:dragover={handleDragOver}
    on:dragleave={handleDragLeave}
    on:drop={handleDrop}
/>

<main
    class="main-view"
    class:library-collapsible={$isMobile && !$useDesktopTitleBar && isLibraryView && !$mobileSearchOpen && !isSearching}
    class:library-top-bar-collapsed={mobileTopBarHidden && isLibraryView && !$mobileSearchOpen && !isSearching}
    on:dragover={handleDragOver}
    on:dragenter={handleDragEnter}
    on:dragleave={handleDragLeave}
    on:drop={handleDrop}
>
    {#if $isDragging}
        <div class="drop-overlay" transition:fade={{ duration: 200 }}>
            <div
                class="drop-content"
                in:fly={{ y: 20, duration: 400, delay: 100 }}
            >
                {#if $isDraggingLyrics}
                    <div class="drop-icon">
                        <Icon name="music" size={40} />
                    </div>
                    <div class="drop-text">
                        {$_("main.dropLyricsFile")}
                    </div>
                    <div class="drop-subtext">.lrc · .ttml · .srt</div>
                {:else}
                    <div class="drop-icon">
                        <Icon name="upload" size={40} />
                    </div>
                    {#if dropTargetPlaylist}
                        <div class="drop-text">
                            {$_("main.dropAddToPlaylist", { values: { name: dropTargetPlaylist.name } })}
                        </div>
                        <div class="drop-subtext">
                            {$_("main.dropAddToLibraryHint")}
                        </div>
                    {:else}
                        <div class="drop-text">
                            {$_("main.dropMusicHere")}
                        </div>
                        <div class="drop-subtext">
                            MP3, FLAC, M4A, WAV, OGG, OPUS, AIFF, ALAC, AAC and more
                        </div>
                    {/if}
                {/if}
            </div>
        </div>
    {/if}

    {#if dropError}
        <div class="drop-error" transition:fly={{ y: -20, duration: 300 }}>
            <div class="error-icon">
                <Icon name="alert-circle" size={24} />
            </div>
            <div class="error-message">{dropError}</div>
            <button
                class="error-close"
                on:click={() => (dropError = "")}
                aria-label="Close error"
            >
                <Icon name="x" size={18} />
            </button>
        </div>
    {/if}

    <!-- Mobile: Consistent top bar across views (Search toggle + Settings gear) -->
    {#if $isMobile && !$useDesktopTitleBar && (!["settings", "home", "album-detail", "artist-detail", "liked-songs", "playlist-detail"].includes($currentView.type) || $mobileSearchOpen || isSearching)}
        <header
            class="mobile-top-bar"
            class:collapsed={mobileTopBarHidden && isLibraryView && !$mobileSearchOpen && !isSearching}
            class:search-active={$mobileSearchOpen || isSearching}
        >
            {#if $mobileSearchOpen || isSearching}
                <div
                    class="mobile-search-wrapper"
                    on:focusin={() => (mobileSearchFocused = true)}
                    on:focusout={(e) => {
                        if (!(e.relatedTarget instanceof Node) || !e.currentTarget.contains(e.relatedTarget)) {
                            mobileSearchFocused = false;
                        }
                    }}
                >
                    <div class="mobile-search-row">
                        <button
                            class="mobile-top-btn"
                            on:click={closeMobileSearch}
                            aria-label={$_("nav.closeSearch")}
                            title={$_("nav.closeSearch")}
                        >
                            <Icon name="arrow-left" size={22} />
                        </button>
                        <div class="mobile-search-bar">
                            <Icon name="search" size={18} className="search-icon" />
                            <input
                                type="text"
                                inputmode="search"
                                enterkeyhint="search"
                                class="search-input"
                                placeholder={$_("main.searchPlaceholder")}
                                bind:value={mobileSearchInput}
                                bind:this={mobileSearchInputEl}
                                on:input={handleMobileSearchInput}
                                on:keydown={(e) => {
                                    if (showMobileHistory && mobileHistoryRef?.handleInputKeydown(e)) return;
                                    if (e.key === "Escape") closeMobileSearch();
                                    if (e.key === "Enter" && mobileSearchInput.trim()) addQueryToHistory(mobileSearchInput.trim());
                                }}
                                spellcheck="false"
                            />
                            {#if mobileSearchInput}
                                <button
                                    class="search-clear"
                                    on:click={clearMobileSearchInput}
                                    aria-label={$_("common.clear")}
                                >
                                    <Icon name="x" size={18} />
                                </button>
                            {/if}
                        </div>
                    </div>
                    {#if showMobileHistory}
                        <SearchHistoryDropdown
                            bind:this={mobileHistoryRef}
                            onSelectQuery={(q) => {
                                mobileSearchInput = q;
                                searchQuery.set(q);
                                mobileSearchFocused = false;
                            }}
                            onClose={() => { mobileSearchFocused = false; }}
                        />
                    {/if}
                </div>
            {:else}
                <div class="mobile-top-left">
                    {#if showMobileBack}
                        <button
                            class="mobile-top-btn"
                            on:click={goBack}
                            aria-label={$_("common.back")}
                            title={$_("common.back")}
                        >
                            <Icon name="arrow-left" size={22} />
                        </button>
                    {/if}
                    <span class="mobile-top-title truncate">{mobileTopTitle}</span>
                </div>
                <div class="mobile-top-actions">
                    <SyncStatus variant="mobile" size={22} />
                    <button
                        class="mobile-top-btn"
                        on:click={openMobileSearch}
                        aria-label={$_("common.search")}
                        title={$_("common.search")}
                    >
                        <Icon name="search" size={22} />
                    </button>
                    <button
                        class="mobile-top-btn"
                        class:active={$currentView.type === "settings"}
                        on:click={() => {
                            if ($currentView.type !== "settings") {
                                closeMobileSearch();
                                goToSettings();
                            }
                        }}
                        aria-label={$_("sidebar.settings")}
                        title={$_("sidebar.settings")}
                    >
                        <Icon name="settings" size={22} />
                    </button>
                </div>
            {/if}
        </header>
    {/if}

    <!-- Mobile: Sticky library sub-tabs -->
    {#if $isMobile && isLibraryView && !isSearching}
        <div class="mobile-library-tabs-wrapper">
            <div class="mobile-library-tabs">
                <button
                    class="lib-tab"
                    class:active={$currentView.type === "library-all"}
                    on:click={goToLibraryAll}
                >
                    {$_("common.all", { default: "All" })}
                </button>
                <button
                    class="lib-tab"
                    class:active={$currentView.type === "tracks"}
                    on:click={goToTracks}
                >
                    {$_("common.tracks", { default: "Tracks" })}
                </button>
                <button
                    class="lib-tab"
                    class:active={$currentView.type === "albums"}
                    on:click={goToAlbums}
                >
                    {$_("sidebar.albums")}
                </button>
                <button
                    class="lib-tab"
                    class:active={$currentView.type === "artists"}
                    on:click={goToArtists}
                >
                    {$_("sidebar.artists")}
                </button>
                <button
                    class="lib-tab"
                    class:active={$currentView.type === "playlists"}
                    on:click={goToPlaylists}
                >
                    {$_("sidebar.playlists")}
                </button>
            </div>
        </div>
    {/if}

    <div
        class="view-transition-container"
        on:scroll|capture={handleMobileContentScroll}
        on:touchstart|passive={handleLibrarySwipeStart}
        on:touchend|passive={handleLibrarySwipeEnd}
    >
        {#key `${$currentView.type}:${$currentView.id ?? ""}:${$currentView.name ?? ""}:${$currentView.subsonicId ?? ""}:${isSearching}`}
            <div
                class="transition-wrapper"
                class:is-transitioning={isViewTransitioning}
                in:pageIn
                out:pageOut
                on:introstart={handleViewTransitionStart}
                on:introend={handleViewTransitionEnd}
                on:outrostart={handleViewTransitionStart}
                on:outroend={handleViewTransitionEnd}
            >
                <ErrorBoundary
                    label={isSearching ? "search results" : $currentView.type}
                    onHome={() => {
                        if (isSearching) clearSearch();
                        goToHome();
                    }}
                >
                {#if isSearching}
                    <div class="view-container">
                        <header class="view-header search-view-header">
                            <h1>
                                {$_("main.searchResults")}
                            </h1>
                            {#if $searchResults.hasResults}
                                {@const totalCount =
                                    $searchResults.tracks.length +
                                    $searchResults.albums.length +
                                    $searchResults.artists.length +
                                    ($searchResults.playlists?.length ?? 0)}
                                {@const totalCapped =
                                    $searchResults.tracks.length >= SEARCH_LIMIT ||
                                    $searchResults.albums.length >= SEARCH_LIMIT ||
                                    $searchResults.artists.length >= SEARCH_LIMIT ||
                                    ($searchResults.playlists?.length ?? 0) >= SEARCH_LIMIT}
                                <div class="results-pills" role="tablist" aria-label={$_("main.searchResults")}>
                                    <div class="pill-wrapper">
                                        <button
                                            type="button"
                                            role="tab"
                                            aria-selected={activeSearchFilter === "all"}
                                            class="section-pill"
                                            class:pill-active={activeSearchFilter === "all"}
                                            class:pill-inactive={activeSearchFilter !== "all"}
                                            on:click={() => selectSearchFilter("all")}
                                        >
                                            <span class="pill-label">{$_("common.all", { default: "All" })}</span>
                                            <span class="pill-count">{totalCapped ? `${totalCount}+` : totalCount}</span>
                                        </button>
                                    </div>
                                    {#each sectionOrder as key (key)}
                                        {@const count =
                                            key === "tracks"
                                                ? $searchResults.tracks.length
                                                : key === "albums"
                                                  ? $searchResults.albums.length
                                                  : key === "artists"
                                                    ? $searchResults.artists.length
                                                    : ($searchResults.playlists?.length ?? 0)}
                                        {#if count > 0}
                                            <div class="pill-wrapper">
                                                <button
                                                    type="button"
                                                    role="tab"
                                                    aria-selected={activeSearchFilter === key}
                                                    class="section-pill"
                                                    class:pill-active={activeSearchFilter === key}
                                                    class:pill-inactive={activeSearchFilter !== key}
                                                    on:click={() => selectSearchFilter(key)}
                                                >
                                                    <span class="pill-label">{sectionLabels[key]}</span>
                                                    <span class="pill-count">{count >= SEARCH_LIMIT ? `${count}+` : count}</span>
                                                </button>
                                            </div>
                                        {/if}
                                    {/each}
                                </div>
                            {/if}
                        </header>
                        <div class="view-content">
                            <SearchResults {sectionOrder} activeFilter={activeSearchFilter} />
                        </div>
                    </div>
                {:else if $currentView.type === "library-all"}
                    <div class="view-container no-padding">
                        <MobileLibraryAll />
                    </div>
                {:else if $currentView.type === "tracks"}
                    <div class="view-container">
                        <header class="view-header" class:has-source-filter={$subsonicConnected}>
                            <div class="view-header-title-wrap">
                                <h1>
                                    {$_("sidebar.allTracks")}
                                </h1>
                                {#if $isScanning}
                                    <div class="scan-status">
                                        {$_("main.scanningTracksFound", { values: { count: $tracks.length } })}
                                    </div>
                                {/if}
                            </div>
                            {#if $subsonicConnected}
                                <div class="source-filter-pills" role="group" aria-label="Library source filter">
                                    {#each sourceFilterOptions as opt (opt.id)}
                                        <button
                                            type="button"
                                            class="source-pill"
                                            class:active={$librarySourceFilter === opt.id}
                                            on:click={() => ($librarySourceFilter = opt.id)}
                                        >
                                            {opt.label}
                                        </button>
                                    {/each}
                                </div>
                            {/if}
                        </header>
                        <div class="view-content">
                            <TrackList
                                tracks={filteredTracks}
                                showAlbum={true}
                                scrollKey="tracks"
                            />
                        </div>
                    </div>
                {:else if $currentView.type === "tracks-multiselect" && $currentView.id}
                    <div class="view-container no-padding">
                        <MultiSelectTrackView playlistId={$currentView.id} />
                    </div>
                {:else if $currentView.type === "albums"}
                    <div class="view-container">
                        <header class="view-header" class:has-source-filter={$subsonicConnected}>
                            <h1>
                                {$_("sidebar.albums")}
                            </h1>
                            {#if $subsonicConnected}
                                <div class="source-filter-pills" role="group" aria-label="Library source filter">
                                    {#each sourceFilterOptions as opt (opt.id)}
                                        <button
                                            type="button"
                                            class="source-pill"
                                            class:active={$librarySourceFilter === opt.id}
                                            on:click={() => ($librarySourceFilter = opt.id)}
                                        >
                                            {opt.label}
                                        </button>
                                    {/each}
                                </div>
                            {/if}
                        </header>
                        <div class="view-content">
                            <AlbumGrid albums={filteredAlbums} />
                        </div>
                    </div>
                {:else if $currentView.type === "album-detail" && $currentView.id}
                    <div class="view-container no-padding">
                        <AlbumDetail albumId={$currentView.id} />
                    </div>
                {:else if $currentView.type === "artists"}
                    <div class="view-container">
                        <header class="view-header" class:has-source-filter={$subsonicConnected}>
                            <h1>
                                {$_("sidebar.artists")}
                            </h1>
                            {#if $subsonicConnected}
                                <div class="source-filter-pills" role="group" aria-label="Library source filter">
                                    {#each sourceFilterOptions as opt (opt.id)}
                                        <button
                                            type="button"
                                            class="source-pill"
                                            class:active={$librarySourceFilter === opt.id}
                                            on:click={() => ($librarySourceFilter = opt.id)}
                                        >
                                            {opt.label}
                                        </button>
                                    {/each}
                                </div>
                            {/if}
                        </header>
                        <div class="view-content">
                            <ArtistGrid artists={filteredArtists} />
                        </div>
                    </div>
                {:else if $currentView.type === "artist-detail" && $currentView.name}
                    <div class="view-container no-padding">
                        <ArtistDetail artistName={$currentView.name} />
                    </div>
                {:else if $currentView.type === "playlists"}
                    <div class="view-container no-padding">
                        <PlaylistView />
                    </div>
                {:else if $currentView.type === "playlist-detail" && $currentView.id}
                    <div class="view-container no-padding">
                        <PlaylistDetail playlistId={$currentView.id} />
                    </div>
                {:else if $currentView.type === "plugins"}
                    <div class="view-container no-padding">
                        <PluginManager />
                    </div>
                {:else if $currentView.type === "settings"}
                    <div class="view-container no-padding">
                        <Settings />
                    </div>
                {:else if $currentView.type === "home"}
                    <div class="view-container no-padding">
                        {#if $isMobile}
                            <MobileHome />
                        {:else}
                            <DesktopHome />
                        {/if}
                    </div>
                {:else if $currentView.type === "liked-songs"}
                    <div class="view-container no-padding">
                        <LikedSongs />
                    </div>
                {:else if $currentView.type === "listenbrainz"}
                    <div class="view-container no-padding">
                        <Recommendations />
                    </div>
                {:else if $currentView.type === "discover"}
                    <div class="view-container no-padding">
                        <MbDiscover />
                    </div>
                {:else if $currentView.type === "subsonic"}
                    <div class="view-container no-padding">
                        <SubsonicHome />
                    </div>
                {:else if $currentView.type === "subsonic-album"}
                    <div class="view-container no-padding">
                        <SubsonicAlbumDetail id={$currentView.subsonicId ?? ''} name={$currentView.subsonicName ?? ''} />
                    </div>
                {:else if $currentView.type === "subsonic-artist"}
                    <div class="view-container no-padding">
                        <SubsonicArtistDetail id={$currentView.subsonicId ?? ''} name={$currentView.subsonicName ?? ''} />
                    </div>
                {:else}
                    <div class="view-container">
                        <EmptyState icon="music" title={$_("main.selectView")} />
                    </div>
                {/if}
                </ErrorBoundary>
            </div>
        {/key}
    </div>
</main>

<style>
    .view-transition-container {
        flex: 1;
        position: relative;
        min-height: 0;
        width: 100%;
        overflow: hidden;
    }

    .transition-wrapper {
        position: absolute;
        inset: 0;
        display: flex;
        flex-direction: column;
        overflow: hidden;
        backface-visibility: hidden;
        -webkit-backface-visibility: hidden;
    }

    .transition-wrapper.is-transitioning {
        will-change: transform, opacity;
    }

    .main-view {
        flex: 1;
        display: flex;
        flex-direction: column;
        overflow: hidden;
        background-color: var(--bg-base);
        position: relative;
    }

    .drop-overlay {
        position: absolute;
        top: 0;
        left: 0;
        width: 100%;
        height: 100%;
        background: rgba(0, 0, 0, 0.4);
        backdrop-filter: blur(12px);
        -webkit-backdrop-filter: blur(12px);
        z-index: 1000;
        display: flex;
        align-items: center;
        justify-content: center;
        pointer-events: none;
        padding: var(--spacing-xl);
    }

    :global(html.platform-android) .drop-overlay {
        background: rgba(0, 0, 0, 0.65);
        backdrop-filter: none;
        -webkit-backdrop-filter: none;
    }

    .drop-overlay::after {
        content: "";
        position: absolute;
        inset: var(--spacing-md);
        border: 2px dashed var(--accent-primary);
        border-radius: var(--radius-lg);
        opacity: 0.5;
        animation: border-dance 4s linear infinite;
    }

    @keyframes border-dance {
        0% {
            stroke-dashoffset: 0;
        }
        100% {
            stroke-dashoffset: 100;
        }
    }

    .drop-content {
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: var(--spacing-md);
        color: var(--text-primary);
        text-align: center;
        z-index: 1001;
    }

    .drop-icon {
        width: 80px;
        height: 80px;
        color: var(--accent-primary);
        background: var(--accent-subtle);
        border-radius: var(--radius-lg);
        display: flex;
        align-items: center;
        justify-content: center;
        margin-bottom: var(--spacing-sm);
    }

    .drop-icon svg {
        width: 40px;
        height: 40px;
    }

    .drop-text {
        font-size: 2rem;
        font-weight: 800;
        letter-spacing: -0.02em;
    }

    .drop-subtext {
        color: var(--text-secondary);
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-medium);
    }

    .drop-error {
        position: fixed;
        top: calc(var(--safe-area-top, 0px) + var(--spacing-lg));
        left: 50%;
        transform: translateX(-50%);
        background: var(--bg-surface);
        color: var(--text-primary);
        padding: var(--spacing-md) var(--spacing-lg);
        border-radius: var(--radius-md);
        z-index: var(--z-toast, 1100);
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
        box-shadow: var(--shadow-lg);
        border: 1px solid var(--border-color);
        border-left: 4px solid var(--error-color);
        min-width: 320px;
        max-width: 90vw;
    }

    .error-icon {
        color: var(--error-color);
        flex-shrink: 0;
    }

    .error-icon svg {
        width: 24px;
        height: 24px;
    }

    .error-message {
        flex: 1;
        font-weight: var(--font-weight-medium);
        font-size: 0.9375rem;
    }

    .error-close {
        color: var(--text-subdued);
        padding: 4px;
        border-radius: 4px;
        transition: color var(--transition-fast), background-color var(--transition-fast);
        display: flex;
        align-items: center;
        justify-content: center;
        min-width: 44px;
        min-height: 44px;
    }

    .error-close:hover {
        color: var(--text-primary);
        background: var(--surface-subtle-hover);
    }

    .error-close svg {
        width: 18px;
        height: 18px;
    }

    .view-container {
        flex: 1;
        min-height: 0;
        min-width: 0;
        display: flex;
        flex-direction: column;
        overflow: hidden;
    }

    :global(.view-container.no-padding .view-content) {
        padding: 0;
    }

    .view-header {
        padding: var(--spacing-lg) var(--spacing-md);
        flex-shrink: 0;
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-md);
        flex-wrap: wrap;
    }

    .view-header-title-wrap {
        min-width: 0;
    }

    .source-filter-pills {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        padding: 3px;
        border-radius: var(--radius-full);
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
    }

    .source-pill {
        border: none;
        background: transparent;
        color: var(--text-secondary);
        font-size: 0.78rem;
        font-weight: 600;
        padding: 5px 12px;
        border-radius: var(--radius-full);
        cursor: pointer;
        transition: background-color 0.15s ease, color 0.15s ease;
    }

    .source-pill:hover {
        color: var(--text-primary);
    }

    .source-pill.active {
        background: var(--accent-primary);
        color: var(--text-on-accent, #000000);
    }

    .view-header h1 {
        font-size: 2rem;
        font-weight: var(--font-weight-bold);
        margin: 0;
    }

    .view-content {
        flex: 1;
        overflow-y: auto;
        overflow-x: hidden;
        -webkit-overflow-scrolling: touch;
    }

    .scan-status {
        font-size: var(--font-size-base);
        color: var(--text-secondary);
        margin-top: var(--spacing-xs);
    }

    .search-view-header {
        display: flex;
        align-items: center;
        gap: var(--spacing-lg);
        flex-wrap: wrap;
    }

    .search-view-header h1 {
        line-height: 1;
        margin: 0;
    }

    .results-pills {
        display: flex;
        gap: var(--spacing-xs);
        flex-wrap: wrap;
        align-items: center;
    }

    .pill-wrapper {
        display: flex;
        align-items: center;
    }

    .section-pill {
        display: flex;
        align-items: center;
        gap: 6px;
        padding: 6px 12px;
        border-radius: var(--radius-full);
        border: 1px solid transparent;
        font-size: 0.9375rem;
        font-weight: var(--font-weight-medium);
        cursor: pointer;
        transition:
            background-color 0.15s,
            color 0.15s,
            border-color 0.15s,
            opacity 0.15s;
    }

    .pill-active {
        background-color: var(--accent-primary);
        color: var(--text-on-accent, #ffffff);
        border-color: var(--accent-primary);
    }

    .pill-inactive {
        background-color: var(--bg-elevated);
        color: var(--text-subdued);
        border-color: var(--border-color);
        opacity: 0.6;
    }

    .pill-inactive:hover {
        opacity: 1;
        color: var(--text-secondary);
    }

    .pill-count {
        font-size: var(--font-size-xs);
        opacity: 0.75;
        font-weight: var(--font-weight-normal);
    }

    /* ===== Mobile Top Bar (Search + Settings across views) ===== */
    .mobile-top-bar {
        flex-shrink: 0;
        position: sticky;
        top: 0;
        z-index: var(--z-sticky, 100);
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-sm);
        min-height: 48px;
        height: 48px;
        padding: 2px calc(var(--spacing-sm) + var(--safe-area-right, 0px)) 2px calc(var(--spacing-md) + var(--safe-area-left, 0px));
        background: var(--chrome-surface, var(--bg-base));
        backdrop-filter: var(--chrome-blur, none);
        -webkit-backdrop-filter: var(--chrome-blur, none);
        border-bottom: 1px solid var(--border-subtle);
        transition: transform 200ms var(--ease-spring-smooth, cubic-bezier(0.22, 1, 0.36, 1)), opacity 160ms ease;
    }

    .mobile-top-bar.collapsed {
        transform: translate3d(0, -48px, 0);
        opacity: 0;
        pointer-events: none;
    }

    .main-view.library-collapsible .mobile-library-tabs-wrapper,
    .main-view.library-collapsible .view-transition-container {
        transition: transform 200ms var(--ease-spring-smooth, cubic-bezier(0.22, 1, 0.36, 1));
    }

    .main-view.library-collapsible .view-transition-container {
        margin-bottom: -48px;
    }

    .main-view.library-collapsible :global(.library-all),
    .main-view.library-collapsible :global(.list-body),
    .main-view.library-collapsible :global(.virtualized-grid-container) {
        padding-bottom: calc(var(--spacing-lg, 24px) + 48px);
    }

    .main-view.library-top-bar-collapsed .mobile-library-tabs-wrapper,
    .main-view.library-top-bar-collapsed .view-transition-container {
        transform: translate3d(0, -48px, 0);
    }

    @media (prefers-reduced-motion: reduce) {
        .mobile-top-bar,
        .main-view.library-collapsible .mobile-library-tabs-wrapper,
        .main-view.library-collapsible .view-transition-container {
            transition: none;
        }
    }

    .mobile-top-left {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        flex: 1;
        min-width: 0;
    }

    .mobile-top-left .mobile-top-btn {
        margin-left: -8px;
    }

    .mobile-top-title {
        font-size: var(--font-size-lg);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        min-width: 0;
    }

    .mobile-top-actions {
        display: flex;
        align-items: center;
        gap: 2px;
        flex-shrink: 0;
    }

    .mobile-top-btn {
        display: flex;
        align-items: center;
        justify-content: center;
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        color: var(--text-secondary);
        background: none;
        border: none;
        cursor: pointer;
        flex-shrink: 0;
        transition: background-color var(--transition-fast), color var(--transition-fast);
        -webkit-tap-highlight-color: transparent;
    }

    .mobile-top-btn:active,
    .mobile-top-btn:hover {
        color: var(--text-primary);
        background-color: var(--surface-subtle-hover);
    }

    .mobile-top-btn.active {
        color: var(--accent-primary);
    }

    .mobile-search-wrapper {
        position: relative;
        flex: 1;
        min-width: 0;
    }

    .mobile-search-row {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
    }

    .mobile-search-row .mobile-top-btn {
        margin-left: -8px;
    }

    .mobile-search-bar {
        flex: 1;
        min-width: 0;
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        background-color: var(--bg-elevated);
        border: 1px solid var(--border-subtle);
        border-radius: var(--radius-md);
        padding: 0 var(--spacing-md);
        height: 44px;
    }

    .mobile-search-bar .search-icon {
        color: var(--text-subdued);
        flex-shrink: 0;
    }

    .search-input {
        flex: 1;
        background: none;
        border: none;
        outline: none;
        color: var(--text-primary);
        font-size: var(--font-size-base);
        min-width: 0;
        height: 100%;
        user-select: text;
        -webkit-user-select: text;
    }

    .search-input::placeholder {
        color: var(--text-subdued);
    }

    .search-clear {
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        width: 44px;
        height: 44px;
        min-height: 44px;
        min-width: 44px;
        margin-right: -8px;
        border-radius: var(--radius-full);
        transition: color var(--transition-fast);
    }

    .search-clear:active {
        color: var(--text-primary);
    }

    /* ===== Mobile Sticky Underline Library Tabs ===== */
    .mobile-library-tabs-wrapper {
        flex-shrink: 0;
        position: sticky;
        top: 0;
        z-index: var(--z-sticky, 100);
        min-height: 44px;
        display: flex;
        align-items: stretch;
        padding: 0 calc(var(--spacing-sm) + var(--safe-area-right, 0px)) 0 calc(var(--spacing-sm) + var(--safe-area-left, 0px));
        background: var(--chrome-surface, var(--bg-base));
        backdrop-filter: var(--chrome-blur, none);
        -webkit-backdrop-filter: var(--chrome-blur, none);
        border-bottom: 1px solid var(--border-subtle);
    }

    .mobile-library-tabs {
        display: flex;
        align-items: stretch;
        justify-content: space-between;
        gap: 2px;
        width: 100%;
        overflow-x: auto;
        scrollbar-width: none;
        -webkit-overflow-scrolling: touch;
        -webkit-tap-highlight-color: transparent;
        user-select: none;
    }

    .mobile-library-tabs::-webkit-scrollbar {
        display: none;
    }

    .lib-tab {
        position: relative;
        flex: 1 0 auto;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        height: 44px;
        min-height: 44px;
        padding: 0 9px;
        border-radius: 0;
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        color: var(--text-secondary);
        background: transparent;
        border: none;
        cursor: pointer;
        transition: color var(--transition-fast);
        -webkit-tap-highlight-color: transparent;
        white-space: nowrap;
    }

    .lib-tab.active {
        color: var(--text-primary);
    }

    .lib-tab.active::after {
        content: "";
        position: absolute;
        left: 8px;
        right: 8px;
        bottom: 0;
        height: 2px;
        border-radius: 2px 2px 0 0;
        background-color: var(--accent-primary);
    }

    .lib-tab:active:not(.active) {
        color: var(--text-primary);
    }

    /* Mobile: hide the big heading => the pill tabs above already show
       which library view is active, so it's redundant.
       the search-results header keeps its padding: it still has visible
       content (the result-count pills) besides its heading */
    :global(html.layout-mobile) .view-header h1 {
        display: none;
    }

    :global(html.layout-mobile) .view-header:not(.search-view-header) {
        padding: 0;
        min-height: 0;
    }

    :global(html.layout-mobile) .view-header.has-source-filter:not(.search-view-header) {
        padding: var(--spacing-xs) var(--spacing-md) var(--spacing-sm);
    }

    :global(html.layout-mobile) .source-pill {
        min-height: 44px;
        padding: 8px 16px;
    }

    /* tracks view: the scan-status line can still appear in the now-empty
       header */
    :global(html.layout-mobile) .view-header:not(.search-view-header) .scan-status {
        padding: var(--spacing-sm) var(--spacing-md) 0;
    }

    .mobile-top-bar.search-active {
        height: 56px;
        min-height: 56px;
        padding-top: 6px;
        padding-bottom: 6px;
    }

    :global(html.layout-mobile) .results-pills {
        width: 100%;
        flex-wrap: nowrap;
        overflow-x: auto;
        scrollbar-width: none;
        -webkit-overflow-scrolling: touch;
        padding-bottom: 2px;
    }

    :global(html.layout-mobile) .results-pills::-webkit-scrollbar {
        display: none;
    }

    :global(html.layout-mobile) .pill-wrapper {
        flex-shrink: 0;
    }

    :global(html.layout-mobile) .section-pill {
        min-height: 44px;
        white-space: nowrap;
    }
</style>