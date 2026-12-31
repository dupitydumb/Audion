/**
 * contextMenus.ts
 *
 * factory functions that build ContextMenuItem arrays for each entity type
 * components call a builder and pass the result straight to contextMenu.set
 *
 * rules:
 *  1) no svelte store subscriptions at module level. builders call get() at
 *    invocation time so the snapshot is always fresh
 *  2) component-local side effects (cache invalidation, local array mutation,
 *    rename ui state) come in via callbacks so the factory stays pure
 *  3) internal primitive builders (buildPinItem, etc) are NOT exported
 *    add options params to the entity builders if a callsite needs variation
 */

import type { ContextMenuItem } from '$lib/stores/ui';
import {
    contextMenu,
    openShareSongModal,
    openShareAlbumModal,
    openSharePlaylistModal,
    openAlbumInfoModal,
    openArtistInfoModal,
    openBatchMetadataModal,
} from '$lib/stores/ui';
import { openLanTransferModal } from '$lib/stores/transfer';
import type { Track, Album, Artist, Playlist } from '$lib/api/tauri';
import { buildExternalMetadataJson, getTrackGenre, getTrackYear } from '$lib/utils/metadata';
import type { PlaybackContext } from '$lib/stores/player';
import {
    createPlaylist,
    addTrackToPlaylist,
    removeTrackFromPlaylist,
    deleteTrack,
    deleteAlbum,
    renamePlaylist,
    getTracksByAlbum,
    getTracksByArtist,
    getPlaylistTracks,
    addExternalTrack,
    getTrackById,
    scanFolder,
    isTauri,
} from '$lib/api/tauri';
import { playTracks, playNext, addToQueue, currentTrack, queue, removeFromQueue, dismissPlayer } from '$lib/stores/player';
import { startTrackRadio } from '$lib/stores/audioAnalysis';
import { isUnsyncedSubsonicId } from '$lib/services/subsonic-track-mapper';
import { playlists, tracks as libraryTracks, loadLibrary, loadPlaylists, adjustPlaylistTrackCount, addExternalTrackToLibrary } from '$lib/stores/library';
import { get } from 'svelte/store';
import { goToAlbumDetail, goToArtistDetail } from '$lib/stores/view';
import { pinItem, unpinItem, isPinned, pinnedItems } from '$lib/stores/pinned';
import { setCustomArtwork } from '$lib/stores/customArtwork';
import { setPlaylistCover } from '$lib/stores/playlistCovers';
import { addToast } from '$lib/stores/toast';
import { confirm, confirmDelete, prompt } from '$lib/stores/dialogs';
import { canDownload, downloadTrack, downloadTracks, needsDownloadLocation } from '$lib/services/downloadService';
import { pluginStore } from '$lib/stores/plugin-store';
import { likedTrackIds, isLiked, toggleLike, unlikeAll } from '$lib/stores/liked';
import { multiSelect } from '$lib/stores/multiselect';
import { globalProviders } from '$lib/plugins/providers';
import {
    mergePluginContextMenuItems,
    type PluginMenuSurface,
} from '$lib/plugins/context-menu';
import { appSettings } from '$lib/stores/settings';
import {
    sleepTimerActive,
    sleepTimerMode,
    sleepTimerLastDurationMinutes,
    sleepTimerFadeEnabled,
    SLEEP_TIMER_PRESETS,
    startSleepTimer,
    startSleepTimerEndOfTrack,
    stopSleepTimer,
    toggleSleepTimerFade,
} from '$lib/stores/sleepTimer';

async function prepareTracksForDeletion(trackIds: Set<number>): Promise<void> {
    const playing = get(currentTrack);
    if (playing && trackIds.has(playing.id)) {
        await dismissPlayer();
    }
    const q = get(queue);
    for (let i = q.length - 1; i >= 0; i--) {
        if (trackIds.has(q[i].id)) {
            removeFromQueue(i);
        }
    }
}

function formatTrackDeleteMessage(tracks: Track[]): string {
    if (tracks.length === 1) {
        const tr = tracks[0];
        const pathLine = tr.path && !tr.path.startsWith('http://') && !tr.path.startsWith('https://')
            ? `\n\nFile: ${tr.path}`
            : '';
        return `Move "${tr.title}" to Trash / Recycle Bin and remove it from your library?${pathLine}`;
    }
    return `Move ${tracks.length} tracks to Trash / Recycle Bin and remove them from your library?`;
}

// shared availability helper ===========================================================================

/**
 * returns true when a track cannot be played because no loaded plugin
 * provides a stream resolver for its source type
 *
 * exported so TrackList, SearchResults, and DesktopHome can pass the result
 * as isUnavailable to buildTrackContextMenu
 * each component owns its own availabilityCache and is responsible for
 * invalidating it when runtime or network state changes
 */
export function isTrackUnavailable(track: Track): boolean {
    // local and server-synced tracks are always available
    if (!track.source_type || track.source_type === 'local' || track.source_type === 'server') {
        return false;
    }
    // subsonic tracks carry a pre-resolved stream URL in path — always playable
    if (track.source_type === 'subsonic') {
        return !track.path;
    }
    // downloaded copy: always playable regardless of plugin state
    if (track.local_src) {
        return false;
    }
    // direct preview/stream HTTP(S) URL in path: always playable
    if (track.path && (track.path.startsWith('http://') || track.path.startsWith('https://'))) {
        return false;
    }
    // if active stream providers exist in globalProviders, any catalog track can be resolved via query
    if (globalProviders.getAllStreamProviders().length > 0) {
        return false;
    }
    // direct stream provider registered in globalProviders
    if (globalProviders.getStreamProvider(track.source_type)) {
        return false;
    }
    // streaming track: unavailable only when no plugin can resolve it
    const runtime = pluginStore.getRuntime();
    return !runtime || !runtime.streamResolvers.has(track.source_type);
}

// internal constants ====================================================================================

/** typed separator so spread sites stay readable */
const SEP: ContextMenuItem = { type: 'separator' };

/**
 * builds the go to artist menu item for a track
 * for a multi artist track it
 * becomes a submenu listing each artist separately
 */
function buildGoToArtistItem(
    t: (key: string) => string,
    artist: string | null | undefined,
    artists: string[] | undefined,
    onGoToArtist?: (artistName: string) => void,
): ContextMenuItem {
    const names = artists && artists.length > 0 ? artists : (artist ? [artist] : []);
    const navigate = (name: string) => {
        if (onGoToArtist) onGoToArtist(name);
        else goToArtistDetail(name);
    };

    if (names.length > 1) {
        return {
            label: t('contextMenu.goToArtist'),
            icon: 'user',
            submenu: names.map((name) => ({
                label: name,
                action: () => navigate(name),
            })),
        };
    }

    return {
        label: t('contextMenu.goToArtist'),
        icon: 'user',
        action: () => navigate(names[0] || ''),
        disabled: names.length === 0,
    };
}

/**
 * Ensures an unsaved external catalog track (id < 0) is persisted in SQLite
 * before performing DB-backed actions like Like or Add to Playlist.
 */
async function ensureTrackPersisted(track: Track): Promise<number> {
    if (track.id > 0 && !isUnsyncedSubsonicId(track.id)) return track.id;
    if (!track.source_type || !track.external_id) return track.id;

    const genre = getTrackGenre(track) || undefined;
    const year = getTrackYear(track) || undefined;
    const metadata_json = buildExternalMetadataJson({
        metadata_json: track.metadata_json,
        genre: track.genre,
        year,
    });

    const dbId = await addExternalTrack({
        title: track.title || 'Unknown Title',
        artist: track.artist || 'Unknown Artist',
        album: track.album || undefined,
        duration: track.duration ?? undefined,
        cover_url: track.cover_url || undefined,
        source_type: track.source_type,
        external_id: track.external_id,
        track_number: track.track_number ?? undefined,
        disc_number: track.disc_number ?? undefined,
        genre,
        year,
        metadata_json,
        stream_url: (track as any).stream_url || (track.path?.startsWith('http') ? track.path : undefined),
    });

    const savedTrack = await getTrackById(dbId);
    if (savedTrack) {
        if (!savedTrack.cover_url && track.cover_url) {
            savedTrack.cover_url = track.cover_url;
        }
        addExternalTrackToLibrary(savedTrack);
    } else {
        addExternalTrackToLibrary({ ...track, id: dbId });
    }
    track.id = dbId;
    return dbId;
}

type Tfn = (key: string, options?: { values?: Record<string, string | number>; default?: string }) => string;

// internal primitive builders ==============================================================================

function buildPinItem(
    t: Tfn,
    entityType: 'album' | 'artist' | 'playlist',
    id: number | string,
): ContextMenuItem {
    const pinned = isPinned(entityType, id, get(pinnedItems));
    return {
        label: pinned ? t('contextMenu.unpinFromTop') : t('contextMenu.pinToTop'),
        icon: pinned ? 'x' : 'pin',
        action: () => {
            if (pinned) unpinItem(entityType, id);
            else pinItem(entityType, id);
        },
    };
}

function buildChangeArtworkItem(
    t: Tfn,
    entityType: 'track' | 'album' | 'artist',
    id: number | string,
    onSuccess?: () => void,
): ContextMenuItem {
    const apply = (data: string) => {
        setCustomArtwork(entityType, id, data);
        addToast(t(`contextMenu.artworkUpdated.${entityType}`), 'success');
        onSuccess?.();
    };

    return {
        label: t('contextMenu.changeArtwork'),
        icon: 'edit',
        submenu: [
            {
                label: t('contextMenu.fromFile'),
                icon: 'folder',
                action: () => {
                    const input = document.createElement('input');
                    input.type = 'file';
                    input.accept = 'image/*';
                    input.onchange = (e) => {
                        const file = (e.target as HTMLInputElement).files?.[0];
                        if (!file) return;
                        const reader = new FileReader();
                        reader.onload = () => apply(reader.result as string);
                        reader.readAsDataURL(file);
                    };
                    input.click();
                },
            },
            {
                label: t('contextMenu.fromUrl'),
                icon: 'globe',
                action: async () => {
                    const url = await prompt('Enter image URL:', {
                        title: 'Change Artwork',
                        placeholder: 'https://example.com/image.jpg',
                    });
                    if (url?.trim()) apply(url.trim());
                },
            },
        ],
    };
}

/**
 * change cover for playlists
 *
 * pass boundInput when the component has a hidden <input bind:this={coverInput}> in its template (PlaylistDetail)
 * pass null everywhere else and an input element will be created imperatively
 */
function buildChangeCoverItem(
    t: Tfn,
    playlistId: number,
    boundInput: HTMLInputElement | null = null,
): ContextMenuItem {
    return {
        label: t('contextMenu.changeCover'),
        icon: 'edit',
        submenu: [
            {
                label: t('contextMenu.fromFile'),
                icon: 'folder',
                action: () => {
                    if (boundInput) {
                        // template owns the input; just trigger it
                        boundInput.click();
                        return;
                    }
                    const input = document.createElement('input');
                    input.type = 'file';
                    input.accept = 'image/*';
                    input.addEventListener('change', (e) => {
                        const file = (e.target as HTMLInputElement).files?.[0];
                        if (!file) return;
                        const reader = new FileReader();
                        reader.onload = () => setPlaylistCover(playlistId, reader.result as string);
                        reader.readAsDataURL(file);
                    }, { once: true });
                    input.click();
                },
            },
            {
                label: t('contextMenu.fromUrl'),
                icon: 'globe',
                action: async () => {
                    const url = await prompt('Enter image URL:', {
                        title: 'Change Cover',
                        placeholder: 'https://example.com/image.jpg',
                    });
                    if (url?.trim()) setPlaylistCover(playlistId, url.trim());
                },
            },
        ],
    };
}

export function buildAddToPlaylistMenuItems(
    t: Tfn,
    onSelect: (playlistId: number) => void,
): ContextMenuItem[] {
    const createNewItem: ContextMenuItem = {
        label: t('contextMenu.createNewPlaylist', { default: 'New Playlist…' }),
        icon: 'plus',
        action: async () => {
            const name = await prompt(
                t('playlists.enterPlaylistName', { default: 'Enter a name for the new playlist:' }),
                {
                    title: t('playlists.newPlaylist', { default: 'New Playlist' }),
                    placeholder: t('playlists.playlistNamePlaceholder', { default: 'Playlist name' }),
                    confirmLabel: t('common.create', { default: 'Create' }),
                },
            );
            const trimmed = name?.trim();
            if (!trimmed) return;
            try {
                const newId = await createPlaylist(trimmed);
                await loadPlaylists();
                onSelect(newId);
                addToast(
                    t('playlists.createdAndAdded', {
                        values: { name: trimmed },
                        default: `Created "${trimmed}"`,
                    }),
                    'success',
                );
            } catch (err) {
                console.error('[contextMenus] createPlaylist failed:', err);
                addToast(t('playlists.createFailed', { default: 'Failed to create playlist' }), 'error');
            }
        },
    };

    const items: ContextMenuItem[] = get(playlists).map((p) => ({
        label: p.name,
        action: () => onSelect(p.id),
    }));

    return items.length > 0 ? [createNewItem, SEP, ...items] : [createNewItem];
}

export async function addTracksListToPlaylist(
    playlistId: number,
    tracks: Track[],
    label?: string,
): Promise<number> {
    if (tracks.length === 0) {
        addToast('No tracks available to add', 'info');
        return 0;
    }
    const results = await Promise.allSettled(
        tracks.map(async (track) => {
            const dbId = await ensureTrackPersisted(track);
            return addTrackToPlaylist(playlistId, dbId);
        }),
    );
    const succeeded = results.filter((r) => r.status === 'fulfilled').length;
    if (succeeded > 0) {
        adjustPlaylistTrackCount(playlistId, succeeded);
        const playlistName = get(playlists).find((p) => p.id === playlistId)?.name;
        const subject = label
            ? `${succeeded} ${succeeded === 1 ? 'track' : 'tracks'} by ${label}`
            : `${succeeded} ${succeeded === 1 ? 'track' : 'tracks'}`;
        addToast(
            playlistName ? `Added ${subject} to "${playlistName}"` : `Added ${subject} to playlist`,
            'success',
        );
    }
    const failed = results.length - succeeded;
    if (failed > 0) {
        console.error(
            `[contextMenus] addTracksListToPlaylist: ${failed} of ${results.length} tracks failed to add`,
            results.filter((r) => r.status === 'rejected'),
        );
        if (succeeded === 0) {
            addToast('Failed to add tracks to playlist', 'error');
        }
    }
    return succeeded;
}

function buildAddToPlaylistItem(
    t: Tfn,
    onSelect: (playlistId: number) => void,
    // bulk callers pass a "(N)"-suffixed label. single-track callers omit it
    label: string = t('contextMenu.addToPlaylist'),
): ContextMenuItem {
    return {
        label,
        icon: 'list-music',
        submenu: buildAddToPlaylistMenuItems(t, onSelect),
    };
}

/**
 * Opens the playlist picker context menu for a single track at (x, y).
 */
export function openTrackAddToPlaylistMenu(
    track: Track,
    x: number,
    y: number,
    t: Tfn,
): void {
    contextMenu.set({
        visible: true,
        x,
        y,
        items: buildAddToPlaylistMenuItems(t, (playlistId) => {
            void addTracksListToPlaylist(playlistId, [track], track.title || undefined);
        }),
    });
}

/**
 * Persists an unsaved external track if needed, then toggles its liked state.
 */
export async function toggleTrackLikeSafe(track: Track): Promise<void> {
    const dbId = await ensureTrackPersisted(track);
    if (dbId > 0) {
        await toggleLike(dbId);
    }
}

/**
 * mov to playlist submenu: excludes the playlist the track currently lives in (sourcePlaylistId)
 * onSelect is responsible for the add+remove pair against the target id
 */
function buildMoveToPlaylistItem(
    t: Tfn,
    sourcePlaylistId: number,
    onSelect: (targetPlaylistId: number) => void,
    // bulk callers pass a "(N)"-suffixed label;.single-track callers omit it
    label: string = t('contextMenu.moveToPlaylist'),
): ContextMenuItem {
    const items = get(playlists)
        .filter((p) => p.id !== sourcePlaylistId)
        .map((p) => ({
            label: p.name,
            action: () => onSelect(p.id),
        }));

    return {
        label,
        icon: 'arrow-right',
        submenu: items.length > 0
            ? items
            : [{ label: t('contextMenu.noPlaylists'), action: () => {}, disabled: true }],
    };
}

/**
 * Groups share / send actions into a single dropdown when there are 2+ actions,
 * or returns a direct flat item when there is only 1 (avoiding 1-item submenus).
 */
function buildShareItem(
    t: Tfn,
    options: {
        primaryLabel: string;
        onPrimary: () => void;
        onShareLyricCard?: () => void;
        sendLabel?: string;
        onSendToDevice?: () => void;
    },
): ContextMenuItem {
    const subitems: ContextMenuItem[] = [
        {
            label: options.primaryLabel,
            icon: 'share',
            action: options.onPrimary,
        },
    ];

    if (options.onShareLyricCard) {
        subitems.push({
            label: t('lyrics.shareCard', { default: 'Share Lyric Card' }),
            icon: 'lyrics',
            action: options.onShareLyricCard,
        });
    }

    if (options.onSendToDevice && options.sendLabel) {
        subitems.push({
            label: options.sendLabel,
            icon: 'wifi',
            action: options.onSendToDevice,
        });
    }

    if (subitems.length === 1) {
        return subitems[0];
    }

    return {
        label: t('common.share', { default: 'Share' }),
        icon: 'share',
        submenu: subitems,
    };
}

function buildSleepTimerItem(t: Tfn): ContextMenuItem {
    const active = get(sleepTimerActive);
    const mode = get(sleepTimerMode);
    const lastMinutes = get(sleepTimerLastDurationMinutes);
    const fadeOn = get(sleepTimerFadeEnabled);

    const submenu: ContextMenuItem[] = [
        ...SLEEP_TIMER_PRESETS.map((minutes) => ({
            label: `${minutes}m`,
            icon: active && mode === 'duration' && lastMinutes === minutes ? ('check' as const) : undefined,
            action: () => startSleepTimer(minutes),
        })),
        {
            label: t('player.endOfTrack'),
            icon: active && mode === 'end_of_track' ? ('check' as const) : undefined,
            action: () => startSleepTimerEndOfTrack(),
        },
        SEP,
        {
            label: `${t('player.sleepTimerFade')}: ${fadeOn ? 'ON' : 'OFF'}`,
            icon: 'volume-2',
            action: () => toggleSleepTimerFade(),
        },
    ];

    if (active) {
        submenu.push(SEP, {
            label: t('common.cancel'),
            icon: 'x',
            danger: true,
            action: () => stopSleepTimer(),
        });
    }

    return {
        label: t('player.sleepTimer'),
        icon: 'moon',
        submenu,
    };
}

// public option types==========================================================================

export interface TrackMenuOptions {
    track: Track;
    trackIndex: number;
    sortedTracks: Track[];
    /**
     * computed by the caller (keeps plugin runtime out of this file)
     * pass isTrackUnavailable(track) from the component
     */
    isUnavailable: boolean;
    /**
     * id of the playlist this menu instance is rendered within
     * when set (full variant only), adds Move to Playlist and
     * Remove from Playlist items scoped to this playlist
     */
    playlistId?: number | null;
    queueTracks?: Track[] | null;
    playbackContext?: PlaybackContext;
    isTidalAvailable?: boolean;
    /**
     * when set (full variant only, length > 1),
     * the caller has an active multi-selection that includes the right-clicked track
     * Add to Queue, Like/Unlike, Add to Playlist, Move to Playlist, Remove from Playlist, and Delete from Library
     * act on this whole list instead of just 'track'
     * Play/Download/artwork/navigation/metadata always stay single-track
     * omit (or pass a 1-item/undefined array) for normal single-track behavior
     */
    selectedTracks?: Track[];
    /**
     * controls which items are included:
     *
     *  full         => everything: play, queue, download, playlist, artwork,
     *                   navigation, metadata, remove-from-playlist, delete
     *                   used by TrackList and SearchResults
     *
     *  player       => queue, add-to-playlist, delete (no navigation, no artwork)
     *                   used by FullscreenPlayer full menu
     *
     *  home         => play, queue, navigation only
     *                   used by DesktopHome cards
     *
     *  playlist-only => just the Add to Playlist submenu
     *                    used by FullscreenPlayer mobile long-press
     */
    variant?: 'full' | 'player' | 'home' | 'playlist-only';
    /** called after artwork is changed so the component can bust its local cache */
    onArtworkCacheInvalidate?: (trackId: number) => void;
    onAvailabilityCacheInvalidate?: (trackId: number) => void;
    /** called after a track is removed or deleted with the updated array */
    onTracksUpdated?: (tracks: Track[]) => void;
    /** called to open the metadata modal for this track */
    onMetadataOpen?: (track: Track) => void;
    /** called after successful delete (e.g. FullscreenPlayer passes toggleFullScreen) */
    onAfterDelete?: () => void;
    /** optional callback to open the Share Lyric Card modal (player variant) */
    onShareLyricCard?: () => void;
    /** optional override for Go to Album (e.g. in-Discover navigation) */
    onGoToAlbum?: (track: Track) => void;
    /** optional override for Go to Artist (e.g. in-Discover navigation) */
    onGoToArtist?: (artistName: string, track: Track) => void;
    /** UI surface hint passed to plugin context menu items */
    surface?: PluginMenuSurface;
    t: Tfn;
}

export interface AlbumMenuOptions {
    album: Album;
    /** include a Play item. default true */
    showPlay?: boolean;
    /** include an Add to Queue item, right after Play. default true */
    showAddToQueue?: boolean;
    /** include a Go to Artist navigation item. default false */
    showGoToArtist?: boolean;
    /** include Delete. default false */
    showDelete?: boolean;
    /**
     * include Pin/Unpin to top. default true
     * set false on surfaces that don't reflect pin state visually
     */
    showPin?: boolean;
    /** include Change Artwork. default true */
    showChangeArtwork?: boolean;
    /** custom track loader for external/provider albums (defaults to getTracksByAlbum) */
    getTracks?: (album: Album) => Promise<Track[]>;
    /** optional override for Go to Artist */
    onGoToArtist?: (artistName: string) => void;
    /**
     * component's local playAlbum function, required when showPlay is true
     * lives in the component because it needs playingAlbumId / pausedAlbumId
     * derived state that we don't pull into this file
     */
    onPlay?: (album: Album) => void;
    /** called after successful delete (e.g. navigate back to album grid) */
    onAfterDelete?: () => void;
    /** UI surface hint passed to plugin context menu items */
    surface?: PluginMenuSurface;
    t: Tfn;
}

export interface ArtistMenuOptions<A extends Artist | { name: string } = Artist> {
    artist: A;
    /** include a Play item. default true */
    showPlay?: boolean;
    /** include an Add to Queue item. default false */
    showAddToQueue?: boolean;
    /** include Pin/Unpin to top. default true */
    showPin?: boolean;
    /** include Change Artwork. default true */
    showChangeArtwork?: boolean;
    /** custom track loader for external/provider artists (defaults to getTracksByArtist) */
    getTracks?: (artist: A) => Promise<Track[]>;
    /**
     * component's local playArtist function. required when showPlay is true
     * lives in the component because it needs playingArtistName / pausedArtistName
     * derived state that we don't want to pull into this module.
     */
    onPlay?: (artist: A) => void;
    /** UI surface hint passed to plugin context menu items */
    surface?: PluginMenuSurface;
    t: Tfn;
}

export interface LikedSongsMenuOptions {
    /**
     * needed to disable Play / Add to Queue / Unlike All when there are no
     * liked tracks
     */
    tracks: Track[];
    onPlay?: () => void;
    onAddToQueue?: () => void;
    /** called after Unlike All completes (e.g. to show a toast or refresh) */
    onAfterUnlikeAll?: () => void;
    /** called to export all liked songs as a ZIP archive */
    onExportZip?: () => void;
    /** UI surface hint passed to plugin context menu items */
    surface?: PluginMenuSurface;
    t: Tfn;
}
export interface PlaylistMenuOptions {
    playlist: Playlist;
    /**
     * used to disable Play / Add to Queue when the playlist is empty
     * omit when the caller doesn't have track data on hand (e.g. PlaylistView
     * grid cards, Sidebar entries) => Play/Add to Queue stay enabled and the
     * component's own handler no-ops on an empty playlist instead. only pass
     * this when we actually know the count (e.g. PlaylistDetail, which has
     * the full track list loaded already)
     */
    tracks?: Track[];
    /**
     * when set (detail variant, select mode active),
     * scopes Add to Queue and Export to Zip to these tracks instead of the whole playlist,
     * and shows a "(N)" count on their labels
     * pass an empty array to disable both while the selection is empty
     * play and everything else always stays scoped to the full
     * playlist regardless of this field
     */
    selectedTracks?: Track[];
    /**
     * detail  => full header menu, coverInput supported (PlaylistDetail)
     * grid    => grid card menu (PlaylistView)
     * sidebar => compact sidebar entry (Sidebar). rename falls back to
     *             inline prompt when onRename is not provided
     */
    variant?: 'detail' | 'grid' | 'sidebar';
    onPlay?: () => void;
    onAddToQueue?: () => void;
    /**
     * pass the component's rename handler to delegate (detail/grid)
     * omit to fall back to an inline prompt (sidebar)
     */
    onRename?: () => void;
    onDelete?: () => void;
    /** called to export the playlist as a ZIP archive (detail variant only) */
    onExportZip?: () => void;
    /** called to remove a custom playlist cover (detail variant only) */
    onRemoveCover?: () => void;
    /** pass a bound <input> element from the template (PlaylistDetail only) */
    coverInput?: HTMLInputElement | null;
    /** UI surface hint passed to plugin context menu items */
    surface?: PluginMenuSurface;
    t: Tfn;
}

// public builders =====================================================================

export function buildTrackContextMenu(opts: TrackMenuOptions): ContextMenuItem[] {
    const {
        track,
        trackIndex,
        sortedTracks,
        isUnavailable,
        queueTracks,
        playbackContext,
        playlistId,
        isTidalAvailable = true,
        variant = 'full',
        t,
    } = opts;

    function doPlay() {
        if (queueTracks) {
            const gi = queueTracks.findIndex((qt) => qt.id === track.id);
            if (gi !== -1) {
                playTracks(queueTracks, gi, playbackContext);
                return;
            }
        }
        playTracks(sortedTracks, trackIndex, playbackContext);
    }

    // bulk mode: caller passed a multi-selection that includes this track
    // targetTracks drives every selection-aware item below
    // single-track callsites (bulkTracks === null) fall through with targetTracks = [track]
    const bulkTracks = opts.selectedTracks && opts.selectedTracks.length > 1 ? opts.selectedTracks : null;
    const targetTracks = bulkTracks ?? [track];
    const bulkCount = bulkTracks?.length;
    const withCount = (label: string) => bulkCount ? `${label} (${bulkCount})` : label;

    const addToPlaylistItem = buildAddToPlaylistItem(
        t,
        async (pid) => {
            try {
                const results = await Promise.allSettled(
                    targetTracks.map(async (tr) => {
                        const dbId = await ensureTrackPersisted(tr);
                        return addTrackToPlaylist(pid, dbId);
                    }),
                );
                const succeeded = results.filter((r) => r.status === 'fulfilled').length;
                if (succeeded > 0) adjustPlaylistTrackCount(pid, succeeded);
                const failed = results.length - succeeded;
                if (failed > 0) {
                    console.error(
                        `[contextMenus] addTrackToPlaylist: ${failed} of ${results.length} tracks failed to add`,
                        results.filter((r) => r.status === 'rejected'),
                    );
                }
            } catch (err) {
                console.error('[contextMenus] addTrackToPlaylist failed:', err);
            }
        },
        withCount(t('contextMenu.addToPlaylist')),
    );

    // like/unlike: single-track flips that track's own state as before
    // bulk: if every selected track is already liked, unlike them all;
    // otherwise like whichever aren't liked yet (never partially toggles)
    // read fresh at build time (isLiked wraps get() internally), not subscribed
    const likeItem: ContextMenuItem = bulkTracks
        ? (() => {
            const allLiked = bulkTracks.every((tr) => isLiked(tr.id));
            return {
                label: withCount(allLiked ? t('contextMenu.unlike') : t('contextMenu.like')),
                icon: allLiked ? 'heart-filled' : 'heart',
                action: async () => {
                    for (const tr of bulkTracks) {
                        const dbId = await ensureTrackPersisted(tr);
                        const liked = isLiked(dbId);
                        if (allLiked === liked) await toggleLike(dbId);
                    }
                },
            };
        })()
        : isLiked(track.id)
            ? {
                label: t('contextMenu.unlike'),
                icon: 'heart-filled',
                action: async () => {
                    const dbId = await ensureTrackPersisted(track);
                    await toggleLike(dbId);
                },
            }
            : {
                label: t('contextMenu.like'),
                icon: 'heart',
                action: async () => {
                    const dbId = await ensureTrackPersisted(track);
                    await toggleLike(dbId);
                },
            };

    // playlist-only (FullscreenPlayer mobile long-press) ===============================
    if (variant === 'playlist-only') {
        return [likeItem, addToPlaylistItem];
    }

    const defaultTrackSurface: PluginMenuSurface =
        opts.surface ?? (variant === 'home' ? 'home' : variant === 'player' ? 'player' : 'library');

    const trackMenuCtx = {
        track,
        selectedTracks: bulkTracks ?? undefined,
        getTracks: async () => targetTracks,
        surface: defaultTrackSurface,
    };

    // home (DesktopHome cards)===========================================================
    if (variant === 'home') {
        const canSendHome = get(appSettings).remoteControlEnabled && (!track.source_type || track.source_type === 'local');
        return mergePluginContextMenuItems([
            { label: t('contextMenu.play'), icon: 'play', action: doPlay, disabled: isUnavailable },
            {
                label: t('contextMenu.playNext', { default: 'Play Next' }),
                icon: 'play-next',
                disabled: isUnavailable,
                action: () => {
                    playNext([track]);
                    addToast(t('contextMenu.playingNext', { default: 'Playing next' }), 'success');
                },
            },
            {
                label: t('contextMenu.addToQueue'),
                icon: 'queue-add',
                disabled: isUnavailable,
                action: () => {
                    addToQueue([track]);
                    addToast(t('contextMenu.addedToQueue'), 'success');
                },
            },
            ...((!track.source_type || track.source_type === 'local') && track.id > 0 ? [{
                label: t('contextMenu.startTrackRadio', { default: 'Start Track Radio' }),
                icon: 'radio' as const,
                disabled: isUnavailable,
                action: () => { void startTrackRadio([track], 'flow'); },
            }] : []),
            likeItem,
            ...(canDownload(track) ? [{
                label: t('contextMenu.download'),
                icon: 'download' as const,
                disabled: isUnavailable && !track.local_src,
                action: async () => {
                    if (needsDownloadLocation()) {
                        addToast(t('contextMenu.configureDownloadLocation'), 'error');
                        return;
                    }
                    addToast(`Downloading "${track.title}"...`, 'info');
                    try {
                        await downloadTrack(track);
                        addToast(`Downloaded "${track.title}"`, 'success');
                    } catch (err) {
                        console.error('[contextMenus] downloadTrack failed:', err);
                        addToast(`Failed to download "${track.title}"`, 'error');
                    }
                },
            }] : []),
            SEP,
            buildGoToArtistItem(t, track.artist, track.artists),
            {
                label: t('contextMenu.goToAlbum'),
                icon: 'disc-3',
                action: () => { if (track.album_id) goToAlbumDetail(track.album_id); },
                disabled: !track.album_id,
            },
            buildShareItem(t, {
                primaryLabel: t('contextMenu.shareSong'),
                onPrimary: () => openShareSongModal(track),
                sendLabel: t('transfer.sendToDevice'),
                onSendToDevice: canSendHome ? () => openLanTransferModal('send', [track.id]) : undefined,
            }),
        ], 'track', trackMenuCtx);
    }

    // delete is only enabled for local tracks (used by both player and full variants below)
    const isDeletable = !track.source_type || track.source_type === 'local' || track.source_type === 'server';

    // player (FullscreenPlayer full menu) ======================================================
    if (variant === 'player') {
        const canSendPlayer = get(appSettings).remoteControlEnabled && (!track.source_type || track.source_type === 'local');
        return mergePluginContextMenuItems([
            {
                label: t('contextMenu.playNext', { default: 'Play Next' }),
                icon: 'play-next',
                action: () => {
                    playNext([track]);
                    addToast(t('contextMenu.playingNext', { default: 'Playing next' }), 'success');
                },
            },
            {
                label: t('contextMenu.addToQueue'),
                icon: 'queue-add',
                action: () => {
                    addToQueue([track]);
                    addToast(t('contextMenu.addedToQueue'), 'success');
                },
            },
            ...((!track.source_type || track.source_type === 'local') && track.id > 0 ? [{
                label: t('contextMenu.startTrackRadio', { default: 'Start Track Radio' }),
                icon: 'radio' as const,
                action: () => { void startTrackRadio([track], 'flow'); },
            }] : []),
            likeItem,
            addToPlaylistItem,
            ...(canDownload(track) ? [{
                label: t('contextMenu.download'),
                icon: 'download' as const,
                action: async () => {
                    if (needsDownloadLocation()) {
                        addToast(t('contextMenu.configureDownloadLocation'), 'error');
                        return;
                    }
                    addToast(`Downloading "${track.title}"...`, 'info');
                    try {
                        await downloadTrack(track);
                        addToast(`Downloaded "${track.title}"`, 'success');
                    } catch (err) {
                        console.error('[contextMenus] downloadTrack failed:', err);
                        addToast(`Failed to download "${track.title}"`, 'error');
                    }
                },
            }] : []),
            SEP,
            buildShareItem(t, {
                primaryLabel: t('player.shareSongCard', { default: 'Share Song Card' }),
                onPrimary: () => openShareSongModal(track),
                onShareLyricCard: opts.onShareLyricCard,
                sendLabel: t('transfer.sendToDevice'),
                onSendToDevice: canSendPlayer ? () => openLanTransferModal('send', [track.id]) : undefined,
            }),
            buildSleepTimerItem(t),
            SEP,
            {
                label: t('contextMenu.deleteFromLibrary'),
                icon: 'trash',
                danger: true,
                disabled: !isDeletable,
                action: async () => {
                    if (!isDeletable) return;
                    const choice = await confirmDelete(
                        formatTrackDeleteMessage([track]),
                        { title: 'Delete Track', confirmLabel: 'Move to Trash' },
                    );
                    if (choice === 'cancel') return;
                    const deleteFile = choice === 'trash';
                    try {
                        await prepareTracksForDeletion(new Set([track.id]));
                        await deleteTrack(track.id, deleteFile);
                        await loadLibrary();
                        opts.onAfterDelete?.();
                        addToast(
                            deleteFile
                                ? `Moved "${track.title}" to Trash`
                                : `Removed "${track.title}" from library`,
                            'success',
                        );
                    } catch (err) {
                        console.error('[contextMenus] deleteTrack failed:', err);
                        addToast(
                            err instanceof Error ? err.message : String(err),
                            'error',
                        );
                    }
                },
            },
        ], 'track', trackMenuCtx);
    }

    // full (TrackList, SearchResults)========================================================================
    const isCatalogTrack = track.id < 0 || isUnsyncedSubsonicId(track.id);
    const savedLibraryExternalKeys = isCatalogTrack
        ? new Set(
            get(libraryTracks)
                .filter((lt) => lt.source_type && lt.external_id)
                .map((lt) => `${lt.source_type}:${lt.external_id}`),
        )
        : null;
    const isUnsavedCatalogTrack = (tr: Track) =>
        (tr.id < 0 || isUnsyncedSubsonicId(tr.id)) &&
        !!tr.source_type &&
        !!tr.external_id &&
        !(savedLibraryExternalKeys?.has(`${tr.source_type}:${tr.external_id}`) ?? false);
    const unsavedCatalogTracks = isCatalogTrack
        ? targetTracks.filter(isUnsavedCatalogTrack)
        : [];
    const localSendIds = get(appSettings).remoteControlEnabled
        ? targetTracks
            .filter((tr) => !tr.source_type || tr.source_type === 'local')
            .map((tr) => tr.id)
        : [];

    const items: ContextMenuItem[] = [
        { label: t('contextMenu.play'), icon: 'play', action: doPlay, disabled: isUnavailable },
        {
            label: withCount(t('contextMenu.playNext', { default: 'Play Next' })),
            icon: 'play-next',
            disabled: isUnavailable,
            action: () => {
                const queueable = targetTracks.filter((tr) => !isTrackUnavailable(tr));
                playNext(queueable);
                addToast(t('contextMenu.playingNext', { default: 'Playing next' }), 'success');
            },
        },
        {
            label: withCount(t('contextMenu.addToQueue')),
            icon: 'queue-add',
            // the right-clicked track's own state still gates the menu item
            // (same as single-track), but the batch action itself must not
            // silently queue up other unavailable tracks from the selection
            disabled: isUnavailable,
            action: () => {
                const queueable = targetTracks.filter((tr) => !isTrackUnavailable(tr));
                addToQueue(queueable);
                addToast(t('contextMenu.addedToQueue'), 'success');
            },
        },
        ...(targetTracks.some((tr) => (!tr.source_type || tr.source_type === 'local') && tr.id > 0) ? [{
            label: withCount(t('contextMenu.startTrackRadio', { default: 'Start Track Radio' })),
            icon: 'radio' as const,
            disabled: isUnavailable,
            action: () => {
                const localSeeds = targetTracks.filter((tr) => (!tr.source_type || tr.source_type === 'local') && tr.id > 0 && !isTrackUnavailable(tr));
                void startTrackRadio(localSeeds, 'flow');
            },
        }] : []),
        likeItem,
        ...(isCatalogTrack
            ? [
                unsavedCatalogTracks.length > 0
                    ? {
                        label: withCount(t('contextMenu.saveToLibrary', { default: 'Save to Library' })),
                        icon: 'plus' as const,
                        action: async () => {
                            try {
                                const results = await Promise.allSettled(
                                    unsavedCatalogTracks.map((tr) => ensureTrackPersisted(tr)),
                                );
                                const succeeded = results.filter((r) => r.status === 'fulfilled').length;
                                const failed = results.length - succeeded;
                                if (succeeded > 0) {
                                    addToast(
                                        succeeded === 1
                                            ? t('contextMenu.savedToLibrary', { default: 'Saved to library' })
                                            : `Saved ${succeeded} tracks to library`,
                                        'success',
                                    );
                                }
                                if (failed > 0) {
                                    console.error(
                                        `[contextMenus] saveToLibrary: ${failed} of ${results.length} tracks failed`,
                                        results.filter((r) => r.status === 'rejected'),
                                    );
                                    addToast(
                                        t('contextMenu.saveToLibraryFailed', { default: 'Failed to save to library' }),
                                        'error',
                                    );
                                }
                            } catch (err) {
                                console.error('[contextMenus] saveToLibrary failed:', err);
                                addToast(
                                    t('contextMenu.saveToLibraryFailed', { default: 'Failed to save to library' }),
                                    'error',
                                );
                            }
                        },
                    }
                    : {
                        label: t('discover.inLibrary', { default: 'In Library' }),
                        icon: 'check' as const,
                        disabled: true,
                        action: () => {},
                    },
            ]
            : []),
        SEP,
        addToPlaylistItem,
    ];

    if (playlistId) {
        items.push(
            // add-then-remove per track
            // a failed remove never loses a track entirely
            buildMoveToPlaylistItem(
                t,
                playlistId,
                async (targetPlaylistId) => {
                    const results = await Promise.allSettled(
                        targetTracks.map(async (tr) => {
                            await addTrackToPlaylist(targetPlaylistId, tr.id);
                            await removeTrackFromPlaylist(playlistId, tr.id);
                        }),
                    );
                    const movedIds = new Set(
                        targetTracks.filter((_, i) => results[i].status === 'fulfilled').map((tr) => tr.id),
                    );
                    if (movedIds.size > 0) {
                        adjustPlaylistTrackCount(targetPlaylistId, movedIds.size);
                        adjustPlaylistTrackCount(playlistId, -movedIds.size);
                        opts.onTracksUpdated?.(sortedTracks.filter((t) => !movedIds.has(t.id)));
                        if (bulkTracks) multiSelect.clearSelections();
                        addToast(t('contextMenu.trackMoved'), 'success');
                    }
                    const failed = results.length - movedIds.size;
                    if (failed > 0) {
                        console.error(
                            `[contextMenus] moveTrackToPlaylist: ${failed} of ${results.length} tracks failed to move`,
                            results.filter((r) => r.status === 'rejected'),
                        );
                        addToast(t('contextMenu.trackMoveFailed'), 'error');
                    }
                },
                withCount(t('contextMenu.moveToPlaylist')),
            ),
            {
                label: withCount(t('contextMenu.removeFromPlaylist')),
                icon: 'minus',
                action: async () => {
                    const results = await Promise.allSettled(
                        targetTracks.map((tr) => removeTrackFromPlaylist(playlistId, tr.id)),
                    );
                    const removedIds = new Set(
                        targetTracks.filter((_, i) => results[i].status === 'fulfilled').map((tr) => tr.id),
                    );
                    if (removedIds.size > 0) {
                        adjustPlaylistTrackCount(playlistId, -removedIds.size);
                        opts.onTracksUpdated?.(sortedTracks.filter((t) => !removedIds.has(t.id)));
                        if (bulkTracks) multiSelect.clearSelections();
                        addToast(
                            removedIds.size === 1
                                ? t('contextMenu.removedFromPlaylist', { default: `Removed "${track.title}" from playlist` })
                                : `Removed ${removedIds.size} tracks from playlist`,
                            'info',
                        );
                    }
                    const failed = results.length - removedIds.size;
                    if (failed > 0) {
                        console.error(
                            `[contextMenus] removeTrackFromPlaylist: ${failed} of ${results.length} tracks failed to remove`,
                            results.filter((r) => r.status === 'rejected'),
                        );
                    }
                },
            },
        );
    }

    const downloadableTargets = targetTracks.filter((tr) => canDownload(tr));
    items.push(
        {
            label: bulkTracks && downloadableTargets.length > 1
                ? `${t('contextMenu.download')} (${downloadableTargets.length})`
                : t('contextMenu.download'),
            icon: 'download',
            disabled: downloadableTargets.length === 0 || (!bulkTracks && isUnavailable && !isTidalAvailable && !track.local_src),
            action: async () => {
                if (needsDownloadLocation()) {
                    addToast(t('contextMenu.configureDownloadLocation'), 'error');
                    return;
                }
                if (downloadableTargets.length > 1) {
                    addToast(`Downloading ${downloadableTargets.length} tracks...`, 'info');
                    try {
                        const result = await downloadTracks(downloadableTargets);
                        addToast(`Downloaded ${result.success} of ${downloadableTargets.length} tracks`, result.failed.length > 0 ? 'warning' : 'success');
                    } catch (err) {
                        console.error('[contextMenus] downloadTracks failed:', err);
                        addToast('Failed to download selected tracks', 'error');
                    }
                    return;
                }
                const target = downloadableTargets[0] ?? track;
                addToast(`Downloading "${target.title}"...`, 'info');
                try {
                    await downloadTrack(target);
                    addToast(`Downloaded "${target.title}"`, 'success');
                } catch (err) {
                    console.error('[contextMenus] downloadTrack failed:', err);
                    addToast(`Failed to download "${target.title}"`, 'error');
                }
            },
        },
        ...(!isCatalogTrack ? [
            buildChangeArtworkItem(t, 'track', track.id, () => {
                opts.onArtworkCacheInvalidate?.(track.id);
            }),
        ] : []),
        SEP,
        buildGoToArtistItem(
            t,
            track.artist,
            track.artists,
            opts.onGoToArtist ? (name) => opts.onGoToArtist!(name, track) : undefined,
        ),
        {
            label: t('contextMenu.goToAlbum'),
            icon: 'disc-3',
            action: () => {
                if (opts.onGoToAlbum) opts.onGoToAlbum(track);
                else if (track.album_id) goToAlbumDetail(track.album_id);
            },
            disabled: opts.onGoToAlbum ? (!track.album && !track.album_id) : !track.album_id,
        },
        {
            label: t('contextMenu.showMoreInfo'),
            icon: 'info',
            action: () => opts.onMetadataOpen?.(track),
        },
        ...(bulkTracks && bulkTracks.some((tr) => tr.id > 0) ? [{
            label: withCount(t('contextMenu.batchEditMetadata', { default: 'Batch Edit Metadata' })),
            icon: 'tag',
            action: () => openBatchMetadataModal(bulkTracks.filter((tr) => tr.id > 0)),
        }] : []),
        buildShareItem(t, {
            primaryLabel: t('contextMenu.shareSong'),
            onPrimary: () => openShareSongModal(track),
            sendLabel: localSendIds.length === 1
                ? t('transfer.sendToDevice')
                : t('transfer.sendTracksToDevice', { values: { count: localSendIds.length } }),
            onSendToDevice: localSendIds.length > 0
                ? () => openLanTransferModal('send', localSendIds)
                : undefined,
        }),
    );

    // per-track deletable check
    // (matters for bulk: a mixed selection may have some local and some streaming-only tracks)
    const isTrackDeletable = (tr: Track) =>
        tr.id > 0 && (!tr.source_type || tr.source_type === 'local' || tr.source_type === 'server');

    if (!isCatalogTrack) {
        items.push(
            SEP,
            {
                label: withCount(t('contextMenu.deleteFromLibrary')),
                icon: 'trash',
                danger: true,
                disabled: bulkTracks ? !bulkTracks.some(isTrackDeletable) : !isDeletable,
                action: async () => {
                    const deletableTracks = targetTracks.filter(isTrackDeletable);
                    if (deletableTracks.length === 0) return;

                    const choice = await confirmDelete(
                        formatTrackDeleteMessage(deletableTracks),
                        {
                            title: deletableTracks.length > 1 ? 'Delete Tracks' : 'Delete Track',
                            confirmLabel: 'Move to Trash',
                        },
                    );
                    if (choice === 'cancel') return;
                    const deleteFile = choice === 'trash';

                    await prepareTracksForDeletion(new Set(deletableTracks.map((tr) => tr.id)));

                    const results = await Promise.allSettled(
                        deletableTracks.map((tr) => deleteTrack(tr.id, deleteFile)),
                    );
                    const deletedIds = new Set(
                        deletableTracks.filter((_, i) => results[i].status === 'fulfilled').map((tr) => tr.id),
                    );
                    deletedIds.forEach((id) => {
                        opts.onArtworkCacheInvalidate?.(id);
                        opts.onAvailabilityCacheInvalidate?.(id);
                    });
                    if (deletedIds.size > 0) {
                        await loadLibrary();
                        opts.onTracksUpdated?.(sortedTracks.filter((t) => !deletedIds.has(t.id)));
                        if (bulkTracks) multiSelect.clearSelections();
                    }
                    const failed = results.length - deletedIds.size;
                    if (failed > 0) {
                        console.error(
                            `[contextMenus] deleteTrack: ${failed} of ${results.length} tracks failed to delete`,
                            results.filter((r) => r.status === 'rejected'),
                        );
                        addToast(
                            `Failed to delete ${failed} of ${results.length} tracks`,
                            'error',
                        );
                    } else if (deletedIds.size > 0) {
                        addToast(
                            deleteFile
                                ? deletedIds.size === 1
                                    ? `Moved "${deletableTracks[0].title}" to Trash`
                                    : `Moved ${deletedIds.size} tracks to Trash`
                                : deletedIds.size === 1
                                    ? `Removed "${deletableTracks[0].title}" from library`
                                    : `Removed ${deletedIds.size} tracks from library`,
                            'success',
                        );
                    }
                },
            },
        );
    }

    return mergePluginContextMenuItems(items, 'track', trackMenuCtx);
}

export function buildAlbumContextMenu(opts: AlbumMenuOptions): ContextMenuItem[] {
    const {
        album,
        showPlay = true,
        showAddToQueue = true,
        showGoToArtist = false,
        showDelete = false,
        showPin = true,
        showChangeArtwork = true,
        t,
    } = opts;

    const loadAlbumTracks = async () =>
        opts.getTracks ? await opts.getTracks(album) : await getTracksByAlbum(album.id);

    const albumItems: ContextMenuItem[] = [
        ...(showPlay ? [
            { label: t('contextMenu.play'), icon: 'play', action: () => opts.onPlay?.(album) },
        ] : []),
        ...(showAddToQueue ? [
            {
                label: t('contextMenu.addToQueue'),
                icon: 'queue-add',
                action: async () => {
                    try {
                        const tracks = opts.getTracks
                            ? await opts.getTracks(album)
                            : await getTracksByAlbum(album.id);
                        if (tracks.length === 0) return;
                        addToQueue(tracks);
                        addToast(t('contextMenu.addedToQueue'), 'success');
                    } catch (err) {
                        console.error('[contextMenus] getTracksByAlbum failed:', err);
                    }
                },
            },
        ] : []),
        ...(showPlay || showAddToQueue ? [SEP] : []),
        ...(showPin ? [buildPinItem(t, 'album', album.id)] : []),
        ...(showChangeArtwork ? [buildChangeArtworkItem(t, 'album', album.id)] : []),
        {
            label: t('contextMenu.showMoreInfo'),
            icon: 'info',
            action: () => openAlbumInfoModal(album),
        },
        buildShareItem(t, {
            primaryLabel: t('contextMenu.shareAlbum'),
            onPrimary: () => openShareAlbumModal(album),
            sendLabel: t('transfer.sendAlbumToDevice'),
            onSendToDevice: get(appSettings).remoteControlEnabled
                ? async () => {
                    const tracks = await getTracksByAlbum(album.id);
                    const localIds = tracks
                        .filter((tr) => !tr.source_type || tr.source_type === 'local')
                        .map((tr) => tr.id);
                    if (localIds.length === 0) {
                        addToast(t('transfer.noLocalInAlbum'), 'warning');
                        return;
                    }
                    openLanTransferModal('send', localIds);
                }
                : undefined,
        }),
        ...(!opts.getTracks ? [{
            label: t('contextMenu.batchEditMetadata', { default: 'Batch Edit Metadata' }),
            icon: 'tag',
            action: async () => {
                try {
                    const albumTracks = (await loadAlbumTracks()).filter((tr) => tr.id > 0);
                    if (albumTracks.length === 0) {
                        addToast('No editable library tracks in this album', 'info');
                        return;
                    }
                    openBatchMetadataModal(albumTracks);
                } catch (err) {
                    console.error('[contextMenus] batchEditAlbum failed:', err);
                }
            },
        }] : []),
        ...(showGoToArtist ? [
            SEP,
            {
                label: t('contextMenu.goToArtist'),
                icon: 'user',
                action: () => {
                    if (opts.onGoToArtist) opts.onGoToArtist(album.artist || '');
                    else goToArtistDetail(album.artist || '');
                },
                disabled: !album.artist,
            },
        ] : []),
        ...(showDelete ? [
            SEP,
            {
                label: t('contextMenu.deleteAlbum'),
                icon: 'trash',
                danger: true,
                action: async () => {
                    const choice = await confirmDelete(
                        `Move all songs in the album "${album.name}" to Trash / Recycle Bin and remove the album from your library?`,
                        { title: 'Delete Album', confirmLabel: 'Move to Trash' },
                    );
                    if (choice === 'cancel') return;
                    const deleteFiles = choice === 'trash';
                    try {
                        const albumTracks = opts.getTracks
                            ? await opts.getTracks(album)
                            : await getTracksByAlbum(album.id);
                        await prepareTracksForDeletion(new Set(albumTracks.map((tr) => tr.id)));
                        await deleteAlbum(album.id, deleteFiles);
                        await loadLibrary();
                        opts.onAfterDelete?.();
                        addToast(
                            deleteFiles
                                ? `Moved album "${album.name}" to Trash`
                                : `Removed album "${album.name}" from library`,
                            'success',
                        );
                    } catch (err) {
                        console.error('[contextMenus] deleteAlbum failed:', err);
                        addToast(
                            err instanceof Error ? err.message : String(err),
                            'error',
                        );
                    }
                },
            },
        ] : []),
    ];

    return mergePluginContextMenuItems(albumItems, 'album', {
        album,
        getTracks: loadAlbumTracks,
        surface: opts.surface ?? 'library',
    });
}

export function buildArtistContextMenu<A extends Artist | { name: string } = Artist>(opts: ArtistMenuOptions<A>): ContextMenuItem[] {
    const {
        artist,
        showPlay = true,
        showAddToQueue = false,
        showPin = true,
        showChangeArtwork = true,
        t,
    } = opts;

    const loadArtistTracks = async () =>
        opts.getTracks ? await opts.getTracks(artist) : await getTracksByArtist(artist.name);

    // bulk-add all tracks by this artist to the target playlist
    // no dedicated addArtistToPlaylist backend command; we load the
    // artist's tracks via getTracksByArtist and fan out addTrackToPlaylist calls
    const addToPlaylistItem = buildAddToPlaylistItem(t, async (pid) => {
        try {
            const tracks = await loadArtistTracks();
            await addTracksListToPlaylist(pid, tracks, artist.name);
        } catch (err) {
            console.error('[contextMenus] addArtistToPlaylist failed:', err);
            addToast('Failed to add artist to playlist', 'error');
        }
    });

    const artistItems: ContextMenuItem[] = [
        ...(showPlay ? [
            { label: t('contextMenu.play'), icon: 'play', action: () => opts.onPlay?.(artist) },
        ] : []),
        ...(showAddToQueue ? [
            {
                label: t('contextMenu.addToQueue'),
                icon: 'queue-add',
                action: async () => {
                    try {
                        const tracks = await loadArtistTracks();
                        if (tracks.length === 0) return;
                        addToQueue(tracks);
                        addToast(t('contextMenu.addedToQueue'), 'success');
                    } catch (err) {
                        console.error('[contextMenus] addArtistToQueue failed:', err);
                    }
                },
            },
        ] : []),
        ...(showPlay || showAddToQueue ? [SEP] : []),
        ...(showPin ? [buildPinItem(t, 'artist', artist.name)] : []),
        ...(showChangeArtwork ? [buildChangeArtworkItem(t, 'artist', artist.name)] : []),
        {
            label: t('contextMenu.showMoreInfo'),
            icon: 'info',
            action: () => openArtistInfoModal(artist),
        },
        ...(!opts.getTracks ? [{
            label: t('contextMenu.batchEditMetadata', { default: 'Batch Edit Metadata' }),
            icon: 'tag',
            action: async () => {
                try {
                    const artistTracks = (await loadArtistTracks()).filter((tr) => tr.id > 0);
                    if (artistTracks.length === 0) {
                        addToast('No editable library tracks for this artist', 'info');
                        return;
                    }
                    openBatchMetadataModal(artistTracks);
                } catch (err) {
                    console.error('[contextMenus] batchEditArtist failed:', err);
                }
            },
        }] : []),
        addToPlaylistItem,
    ];

    return mergePluginContextMenuItems(artistItems, 'artist', {
        artist: { name: artist.name },
        getTracks: loadArtistTracks,
        surface: opts.surface ?? 'library',
    });
}

export function buildPlaylistContextMenu(opts: PlaylistMenuOptions): ContextMenuItem[] {
    const {
        playlist,
        tracks,
        selectedTracks,
        onPlay,
        onAddToQueue,
        onRename,
        onDelete,
        onExportZip,
        onRemoveCover,
        coverInput = null,
        t,
    } = opts;

    // only disable when the caller actually knows the track count. if tracks
    // is omitted (PlaylistView, Sidebar => no synchronous track data available),
    // stay enabled; their onPlay/onAddToQueue handlers already no-op safely on
    // an empty playlist after fetching tracks themselves
    const isEmpty = tracks !== undefined && tracks.length === 0;

    // select mode active => Add to Queue / Export to Zip scope to the selection instead of the full playlist
    const inSelection = selectedTracks !== undefined;
    const selectionCount = selectedTracks?.length;
    const queueAndExportLabel = (label: string) =>
        inSelection ? `${label} (${selectionCount})` : label;
    const queueAndExportDisabled = inSelection ? selectionCount === 0 : isEmpty;

    // rename: delegate to component flow when provided, fall back to inline
    // prompt for Sidebar which has no rename modal state
    const renameItem: ContextMenuItem = onRename
        ? { label: t('contextMenu.rename'), action: onRename }
        : {
            label: t('contextMenu.rename'),
            action: async () => {
                const newName = await prompt('Enter new name:', {
                    initialValue: playlist.name,
                    title: 'Rename Playlist',
                });
                if (newName?.trim() && newName !== playlist.name) {
                    try {
                        await renamePlaylist(playlist.id, newName.trim());
                        await loadPlaylists();
                    } catch (err) {
                        console.error('[contextMenus] renamePlaylist failed:', err);
                    }
                }
            },
        };

    const playlistLocalIds = get(appSettings).remoteControlEnabled
        ? (tracks ?? [])
            .filter((tr) => !tr.source_type || tr.source_type === 'local')
            .map((tr) => tr.id)
        : [];

    const playlistItems: ContextMenuItem[] = [
        { label: t('contextMenu.play'), icon: 'play', action: onPlay, disabled: isEmpty },
        {
            label: queueAndExportLabel(t('contextMenu.addToQueue')),
            icon: 'queue-add',
            action: onAddToQueue,
            disabled: queueAndExportDisabled,
        },
        ...(onExportZip ? [
            {
                label: queueAndExportLabel(t('contextMenu.exportToZip')),
                icon: 'download' as const,
                disabled: queueAndExportDisabled,
                action: onExportZip,
            },
        ] : []),
        SEP,
        buildPinItem(t, 'playlist', playlist.id),
        { ...renameItem, icon: 'edit' },
        buildChangeCoverItem(t, playlist.id, coverInput),
        {
            label: t('contextMenu.batchEditMetadata', { default: 'Batch Edit Metadata' }),
            icon: 'tag',
            disabled: queueAndExportDisabled,
            action: async () => {
                try {
                    const source = (selectedTracks && selectedTracks.length > 0)
                        ? selectedTracks
                        : (tracks ?? await getPlaylistTracks(playlist.id));
                    const editable = source.filter((tr) => tr.id > 0);
                    if (editable.length === 0) {
                        addToast('No editable library tracks in this playlist', 'info');
                        return;
                    }
                    openBatchMetadataModal(editable);
                } catch (err) {
                    console.error('[contextMenus] batchEditPlaylist failed:', err);
                }
            },
        },
        ...(onRemoveCover ? [{
            label: t('playlist.removeCoverTitle'),
            icon: 'trash' as const,
            danger: true,
            action: onRemoveCover,
        }] : []),
        buildShareItem(t, {
            primaryLabel: t('contextMenu.sharePlaylist'),
            onPrimary: () => openSharePlaylistModal(playlist, tracks),
            sendLabel: t('transfer.sendPlaylistToDevice'),
            onSendToDevice: playlistLocalIds.length > 0
                ? () => openLanTransferModal('send', playlistLocalIds, playlist.name)
                : undefined,
        }),
        SEP,
        {
            label: t('contextMenu.deletePlaylist'),
            icon: 'trash',
            danger: true,
            action: onDelete,
        },
    ];

    const playlistSurface: PluginMenuSurface =
        opts.surface ?? (opts.variant === 'sidebar' ? 'sidebar' : 'library');

    return mergePluginContextMenuItems(playlistItems, 'playlist', {
        playlist: { id: playlist.id, name: playlist.name },
        selectedTracks,
        getTracks: async () => (selectedTracks && selectedTracks.length > 0)
            ? selectedTracks
            : (tracks ?? await getPlaylistTracks(playlist.id)),
        surface: playlistSurface,
    });
}

// liked songs
export function buildLikedSongsContextMenu(opts: LikedSongsMenuOptions): ContextMenuItem[] {
    const { tracks, onPlay, onAddToQueue, t } = opts;
    const isEmpty = tracks.length === 0;

    const likedItems: ContextMenuItem[] = [
        { label: t('contextMenu.play'), icon: 'play', action: onPlay, disabled: isEmpty },
        { label: t('contextMenu.addToQueue'), icon: 'queue-add', action: onAddToQueue, disabled: isEmpty },
        SEP,
        {
            label: t('contextMenu.exportToZip'),
            icon: 'download',
            disabled: isEmpty,
            action: () => opts.onExportZip?.(),
        },
        SEP,
        {
            label: t('contextMenu.unlikeAll'),
            icon: 'trash',
            danger: true,
            disabled: isEmpty,
            action: async () => {
                const ok = await confirm(
                    `Are you sure you want to unlike all ${tracks.length} liked song${tracks.length === 1 ? '' : 's'}? This cannot be undone.`,
                    { title: 'Unlike All', confirmLabel: 'Unlike All', danger: true },
                );
                if (!ok) return;
                const failedCount = await unlikeAll();
                if (failedCount > 0) {
                    addToast(
                        `Unliked all but ${failedCount} track${failedCount === 1 ? '' : 's'} (failed to sync)`,
                        'error',
                    );
                }
                opts.onAfterUnlikeAll?.();
            },
        },
    ];

    return mergePluginContextMenuItems(likedItems, 'liked', {
        getTracks: async () => tracks,
        surface: opts.surface ?? 'library',
    });
}

export interface FolderMenuOptions {
    name: string;
    fsPath: string;
    tracks: Track[];
    onPlay: () => void;
    onShuffle: () => void;
    onAddToQueue: () => void;
    onRescanned?: () => void;
    t: (key: string, opts?: Record<string, unknown>) => string;
}

export function buildFolderContextMenu(opts: FolderMenuOptions): ContextMenuItem[] {
    const { name, fsPath, tracks, onPlay, onShuffle, onAddToQueue, t } = opts;
    const isEmpty = tracks.length === 0;
    const allPlaylists = get(playlists);

    const playlistSubmenu: ContextMenuItem[] = [
        {
            label: t('contextMenu.newPlaylist', { default: 'New Playlist...' }),
            icon: 'plus',
            action: async () => {
                const plName = await prompt(
                    t('playlists.enterName', { default: 'Enter playlist name:' }),
                    {
                        title: t('playlists.createNew', { default: 'Create Playlist' }),
                        initialValue: name,
                        confirmLabel: t('common.create', { default: 'Create' }),
                    },
                );
                if (!plName || !plName.trim()) return;
                try {
                    const pid = await createPlaylist(plName.trim());
                    await addTracksListToPlaylist(pid, tracks, plName.trim());
                    await loadPlaylists();
                } catch (err) {
                    console.error('[FolderMenu] Create playlist failed:', err);
                    addToast(t('playlists.createFailed', { default: 'Failed to create playlist' }), 'error');
                }
            },
        },
        ...(allPlaylists.length > 0 ? [SEP] : []),
        ...allPlaylists.map((pl) => ({
            label: pl.name,
            icon: 'playlist',
            action: async () => {
                await addTracksListToPlaylist(pl.id, tracks, pl.name);
            },
        })),
    ];

    const items: ContextMenuItem[] = [
        { label: t('contextMenu.play', { default: 'Play' }), icon: 'play', action: onPlay, disabled: isEmpty },
        { label: t('common.shuffle', { default: 'Shuffle' }), icon: 'shuffle', action: onShuffle, disabled: isEmpty },
        { label: t('contextMenu.addToQueue', { default: 'Add to Queue' }), icon: 'queue-add', action: onAddToQueue, disabled: isEmpty },
        {
            label: t('contextMenu.addToPlaylist', { default: 'Add to Playlist' }),
            icon: 'playlist',
            disabled: isEmpty,
            submenu: playlistSubmenu,
        },
    ];

    if (fsPath && isTauri()) {
        items.push(
            SEP,
            {
                label: t('folders.rescanFolder', { default: 'Rescan Folder' }),
                icon: 'refresh',
                action: async () => {
                    try {
                        addToast(t('folders.rescanning', { values: { name }, default: `Rescanning "${name}"...` }), 'info', 2000);
                        await scanFolder(fsPath);
                        await loadLibrary();
                        opts.onRescanned?.();
                        addToast(t('folders.rescanComplete', { values: { name }, default: `Rescanned "${name}"` }), 'success', 2500);
                    } catch (err) {
                        console.error('[FolderMenu] Rescan folder failed:', err);
                        addToast(t('folders.rescanFailed', { default: 'Failed to rescan folder' }), 'error');
                    }
                },
            },
            {
                label: t('folders.revealInFileManager', { default: 'Show in File Manager' }),
                icon: 'folder',
                action: async () => {
                    try {
                        const { revealItemInDir } = await import('@tauri-apps/plugin-opener');
                        await revealItemInDir(fsPath);
                    } catch (err) {
                        console.error('[FolderMenu] Reveal folder failed:', err);
                        addToast(t('folders.revealFailed', { default: 'Could not open folder in file manager' }), 'error');
                    }
                },
            },
        );
    }

    return items;
}