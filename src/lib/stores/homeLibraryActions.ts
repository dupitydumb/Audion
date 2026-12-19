import { pickFolder, addFolder, rescanMusic, isAndroid, hasAndroidAllFilesAccess } from '$lib/api/tauri';
import { loadAlbumsAndArtists, loadPlaylists } from '$lib/stores/library';
import { loadActivityData } from '$lib/stores/activity';
import { progressiveScan } from '$lib/stores/progressiveScan';
import { addToast } from '$lib/stores/toast';

type Translator = (key: string, options?: { values?: Record<string, string | number>; default?: string }) => string;

function notifyScanSummary(
    t: Translator,
    result: {
        tracks_added: number;
        tracks_updated: number;
        tracks_duplicates: number;
        tracks_failed: number;
        tracks_deleted: number;
        errors?: unknown[];
    }
): void {
    if (result.errors && result.errors.length > 0) {
        console.warn('Scan errors:', result.errors);
    }

    const parts: string[] = [];
    if (result.tracks_added > 0) {
        parts.push(t('scanStatus.tracksAdded', { values: { count: result.tracks_added } }));
    }
    if (result.tracks_updated > 0) {
        parts.push(t('scanStatus.tracksUpdated', { values: { count: result.tracks_updated } }));
    }
    if (result.tracks_duplicates > 0) {
        parts.push(t('scanStatus.tracksDuplicates', { values: { count: result.tracks_duplicates } }));
    }
    if (result.tracks_failed > 0) {
        parts.push(t('scanStatus.tracksFailed', { values: { count: result.tracks_failed } }));
    }
    if (result.tracks_deleted > 0) {
        parts.push(t('scanStatus.tracksDeleted', { values: { count: result.tracks_deleted } }));
    }

    const missingAllFilesHint =
        parts.length === 0 && isAndroid() && !hasAndroidAllFilesAccess();

    const message =
        parts.length > 0
            ? t('menu.scanComplete', { values: { parts: parts.join(', ') } })
            : missingAllFilesHint
              ? t('home.scanCompleteNoTracksNomedia', {
                    default: 'No tracks found. If your music folder has a .nomedia file, enable All Files Access in Settings → Music Folders.',
                })
              : t('home.scanCompleteNoTracks');

    addToast(
        message,
        result.tracks_failed > 0 || missingAllFilesHint ? 'warning' : 'success',
        result.tracks_failed > 0 || missingAllFilesHint ? 7000 : 4000
    );
}

/** Prompts the user to pick a music folder, registers it, and rescans the library. */
export async function addAndScanMusicFolder(t: Translator): Promise<void> {
    try {
        const path = await pickFolder();
        if (!path) return;

        if (path.startsWith('content://')) {
            addToast(t('home.folderUriUnsupported'), 'error');
            return;
        }

        await addFolder(path);
        await progressiveScan.startScan(true);
        const result = await rescanMusic();

        await loadAlbumsAndArtists();
        await loadPlaylists();
        loadActivityData();

        notifyScanSummary(t, result);
    } catch (error) {
        console.error('Scan failed:', error);
        addToast(t('sidebar.scanFailed'), 'error');
    } finally {
        progressiveScan.reset();
    }
}

/** Rescans already-configured library folders and refreshes Home activity data. */
export async function rescanLibraryFromHome(t: Translator): Promise<void> {
    try {
        await progressiveScan.startScan(true);
        const result = await rescanMusic();

        await loadAlbumsAndArtists();
        await loadPlaylists();
        loadActivityData();

        notifyScanSummary(t, result);
    } catch (error) {
        console.error('Rescan failed:', error);
        addToast(t('sidebar.scanFailed'), 'error');
    } finally {
        progressiveScan.reset();
    }
}
