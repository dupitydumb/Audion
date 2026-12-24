<script lang="ts">
    import {
        currentView,
        goToAlbums,
        goToArtists,
        goToHome,
        goToPlaylists,
        goToSettings,
        goToSubsonic,
        goToTracks,
    } from "$lib/stores/view";
    import { playlists, albums } from "$lib/stores/library";

    type CrumbPath = "home" | "tracks" | "albums" | "artists" | "playlists" | "settings" | "subsonic" | null;
    interface CrumbItem {
        label: string;
        path: CrumbPath;
    }

    $: items = getBreadcrumbs($currentView);

    function navigateCrumb(path: CrumbPath) {
        switch (path) {
            case "home":      goToHome();      break;
            case "tracks":    goToTracks();    break;
            case "albums":    goToAlbums();    break;
            case "artists":   goToArtists();   break;
            case "playlists": goToPlaylists(); break;
            case "settings":  goToSettings();  break;
            case "subsonic":  goToSubsonic();  break;
        }
    }

    function getBreadcrumbs(view: any): CrumbItem[] {
        const base: CrumbItem[] = [{ label: "Library", path: "tracks" }];

        switch (view.type) {
            case "home":
                return [{ label: "Home", path: null }];
            case "tracks":
                return [{ label: "Library", path: null }, { label: "All Tracks", path: null }];
            case "liked-songs":
                return [...base, { label: "Liked Songs", path: null }];
            case "albums":
                return [...base, { label: "Albums", path: null }];
            case "album-detail": {
                const album = $albums.find((a) => a.id === view.id);
                return [
                    ...base,
                    { label: "Albums", path: "albums" },
                    { label: album ? album.name : "Album", path: null },
                ];
            }
            case "artists":
                return [...base, { label: "Artists", path: null }];
            case "artist-detail":
                return [
                    ...base,
                    { label: "Artists", path: "artists" },
                    { label: view.name || "Unknown Artist", path: null },
                ];
            case "playlists":
                return [...base, { label: "Playlists", path: null }];
            case "playlist-detail": {
                const playlist = $playlists.find((p) => p.id === view.id);
                return [
                    ...base,
                    { label: "Playlists", path: "playlists" },
                    {
                        label: playlist ? playlist.name : "Playlist",
                        path: null,
                    },
                ];
            }
            case "subsonic":
                return [{ label: "Subsonic", path: null }];
            case "subsonic-album":
                return [
                    { label: "Subsonic", path: "subsonic" },
                    { label: view.name || "Album", path: null },
                ];
            case "subsonic-artist":
                return [
                    { label: "Subsonic", path: "subsonic" },
                    { label: view.name || "Artist", path: null },
                ];
            case "discover":
                return [{ label: "Discover", path: null }];
            case "search":
                return [{ label: "Search", path: null }];
            case "wrapped":
                return [{ label: "Wrapped", path: null }];
            case "plugins":
                return [
                    { label: "Settings", path: "settings" },
                    { label: "Plugins", path: null },
                ];
            case "settings":
                return [{ label: "Settings", path: null }];
            default:
                return [{ label: "Library", path: null }];
        }
    }
</script>

<nav class="breadcrumbs" aria-label="Breadcrumb">
    {#each items as item, i}
        {#if i > 0}
            <span class="separator" aria-hidden="true">/</span>
        {/if}
        {#if item.path && i < items.length - 1}
            <button
                type="button"
                class="item item-link"
                on:click={() => navigateCrumb(item.path)}
            >
                {item.label}
            </button>
        {:else}
            <span
                class="item"
                class:last={i === items.length - 1}
                aria-current={i === items.length - 1 ? "page" : undefined}
            >
                {item.label}
            </span>
        {/if}
    {/each}
</nav>

<style>
    .breadcrumbs {
        display: flex;
        align-items: center;
        gap: 6px;
        font-size: 0.8rem;
        color: var(--text-secondary);
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
        padding-left: 12px;
        max-width: 100%;
    }

    .item {
        transition: color 0.2s;
    }

    .item-link {
        background: none;
        border: none;
        padding: 0;
        font: inherit;
        color: inherit;
        cursor: pointer;
    }

    .item-link:hover,
    .item-link:focus-visible {
        color: var(--text-primary);
        text-decoration: underline;
    }

    .item.last {
        color: var(--text-primary);
        font-weight: var(--font-weight-medium);
    }

    .separator {
        color: var(--text-subdued);
        opacity: 0.5;
    }
</style>
