import { get } from 'svelte/store';
import { isTauri, getPlaylistTracks, createPlaylist, addTrackToPlaylist, likeTrack } from '$lib/api/tauri';
import { playlists, tracks, loadPlaylists } from '$lib/stores/library';
import { likedTrackIds, loadLikedTracks } from '$lib/stores/liked';
import { smartPlaylists, type SmartPlaylist } from '$lib/stores/smartPlaylists';

export const AUDION_BACKUP_SCHEMA_VERSION = 1;

export interface BackupPlaylistEntry {
    name: string;
    trackPaths: string[];
    trackTitles: string[];
}

export interface AudionBackupPayload {
    schemaVersion: number;
    app: 'Audion';
    createdAt: string;
    localStorageEntries: Record<string, string>;
    smartPlaylists: SmartPlaylist[];
    libraryMeta?: {
        playlists: BackupPlaylistEntry[];
        likedTrackPaths: string[];
    };
}

export interface BackupPreview {
    schemaVersion: number;
    createdAt: string;
    settingsKeysCount: number;
    hasEqualizer: boolean;
    deviceProfilesCount: number;
    smartPlaylistsCount: number;
    savedQueuesCount: number;
    radioFavoritesCount: number;
    playlistsCount: number;
    likedTracksCount: number;
    entityMetadataCount?: number;
}

export interface RestoreOptions {
    restoreSettingsAndDsp: boolean;
    restoreSmartPlaylists: boolean;
    restorePlaylistsAndLikes: boolean;
}

export interface RestoreResult {
    restoredKeys: number;
    restoredSmartPlaylists: number;
    restoredPlaylists: number;
    restoredLikes: number;
}

const BACKUP_LS_PREFIXES = [
    'audion_',
    'audion-',
];

const EXCLUDED_LS_KEYS = new Set([
    'audion_last_view_cache',
    'audion_cover_cache',
    'audion_artist_pic_cache',
    'audion_smart_playlists_v1',
]);

function collectLocalStorageSnapshot(): Record<string, string> {
    if (typeof window === 'undefined') return {};
    const out: Record<string, string> = {};
    for (let i = 0; i < localStorage.length; i++) {
        const key = localStorage.key(i);
        if (!key) continue;
        if (EXCLUDED_LS_KEYS.has(key)) continue;
        if (BACKUP_LS_PREFIXES.some((p) => key.startsWith(p))) {
            const val = localStorage.getItem(key);
            if (val !== null && val.length < 500_000) {
                out[key] = val;
            }
        }
    }
    return out;
}

export async function createBackupPayload(): Promise<AudionBackupPayload> {
    const localStorageEntries = collectLocalStorageSnapshot();
    const customSmart = smartPlaylists.exportCustom();

    const allPlaylists = get(playlists);
    const playlistEntries: BackupPlaylistEntry[] = [];
    for (const pl of allPlaylists) {
        try {
            const plTracks = await getPlaylistTracks(pl.id);
            playlistEntries.push({
                name: pl.name,
                trackPaths: plTracks.map((t) => t.path),
                trackTitles: plTracks.map((t) => t.title || ''),
            });
        } catch {
            // Skip unreadable playlist
        }
    }

    const likedSet = get(likedTrackIds);
    const allTracks = get(tracks);
    const likedTrackPaths = allTracks.filter((t) => likedSet.has(t.id)).map((t) => t.path);

    return {
        schemaVersion: AUDION_BACKUP_SCHEMA_VERSION,
        app: 'Audion',
        createdAt: new Date().toISOString(),
        localStorageEntries,
        smartPlaylists: customSmart,
        libraryMeta: {
            playlists: playlistEntries,
            likedTrackPaths,
        },
    };
}

export type BackupExportMethod = 'dialog' | 'share' | 'download' | 'clipboard';

export async function exportBackupToFile(
    isMobileDevice = false,
): Promise<{ fileName: string; sizeBytes: number; method: BackupExportMethod } | null> {
    const payload = await createBackupPayload();
    const json = JSON.stringify(payload, null, 2);
    const stamp = new Date().toISOString().slice(0, 10);
    const fileName = `audion-backup-${stamp}.audionbackup.json`;
    const blob = new Blob([json], { type: 'application/json;charset=utf-8' });

    if (isTauri() && !isMobileDevice) {
        try {
            const { save } = await import('@tauri-apps/plugin-dialog');
            const { writeTextFile } = await import('@tauri-apps/plugin-fs');
            const savePath = await save({
                defaultPath: fileName,
                filters: [{ name: 'Audion Backup', extensions: ['json'] }],
            });
            if (!savePath) return null;
            await writeTextFile(savePath, json);
            return { fileName, sizeBytes: blob.size, method: 'dialog' };
        } catch (err) {
            console.warn('[Backup] Tauri dialog save failed, falling back to browser download:', err);
        }
    }

    // Mobile WebViews (Android/iOS) often ignore <a download> blob URLs; prefer native Web Share sheet
    if (isMobileDevice && typeof navigator !== 'undefined' && typeof navigator.share === 'function' && typeof File !== 'undefined') {
        try {
            const file = new File([blob], fileName, { type: 'application/json' });
            const canShareFiles = typeof navigator.canShare === 'function' ? navigator.canShare({ files: [file] }) : true;
            if (canShareFiles) {
                await navigator.share({
                    title: 'Audion Backup',
                    files: [file],
                });
                return { fileName, sizeBytes: blob.size, method: 'share' };
            }
        } catch (err) {
            if (err instanceof Error && err.name === 'AbortError') {
                return null;
            }
            console.warn('[Backup] Web Share failed, falling back to download/clipboard:', err);
        }
    }

    if (typeof document !== 'undefined' && typeof URL !== 'undefined' && typeof URL.createObjectURL === 'function') {
        try {
            const url = URL.createObjectURL(blob);
            const a = document.createElement('a');
            a.href = url;
            a.download = fileName;
            document.body.appendChild(a);
            a.click();
            document.body.removeChild(a);
            URL.revokeObjectURL(url);
            return { fileName, sizeBytes: blob.size, method: 'download' };
        } catch (err) {
            console.warn('[Backup] Blob download failed, falling back to clipboard:', err);
        }
    }

    if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(json);
        return { fileName, sizeBytes: blob.size, method: 'clipboard' };
    }

    throw new Error('Export is not supported in this browser environment');
}

export function parseBackupText(rawText: string): { payload: AudionBackupPayload; preview: BackupPreview } {
    const parsed = JSON.parse(rawText) as Partial<AudionBackupPayload>;
    if (!parsed || parsed.app !== 'Audion' || typeof parsed.schemaVersion !== 'number') {
        throw new Error('Not a valid Audion backup file (.audionbackup.json)');
    }
    if (parsed.schemaVersion > AUDION_BACKUP_SCHEMA_VERSION) {
        throw new Error(`Backup schema v${parsed.schemaVersion} is newer than this version of Audion`);
    }

    const ls = parsed.localStorageEntries && typeof parsed.localStorageEntries === 'object'
        ? parsed.localStorageEntries
        : {};

    let deviceProfilesCount = 0;
    try {
        const dp = ls['audion_device_audio_profiles'];
        if (dp) deviceProfilesCount = Object.keys(JSON.parse(dp) || {}).length;
    } catch { /* ignore */ }

    let savedQueuesCount = 0;
    try {
        const sq = ls['audion_saved_queues_v1'];
        if (sq) {
            const arr = JSON.parse(sq);
            if (Array.isArray(arr)) savedQueuesCount = arr.length;
        }
    } catch { /* ignore */ }

    let radioFavoritesCount = 0;
    try {
        const rf = ls['audion_radio_favorites_v1'];
        if (rf) {
            const arr = JSON.parse(rf);
            if (Array.isArray(arr)) radioFavoritesCount = arr.length;
        }
    } catch { /* ignore */ }

    let entityMetadataCount = 0;
    try {
        const em = ls['audion_entity_metadata_v1'];
        if (em) {
            const obj = JSON.parse(em);
            if (obj && typeof obj === 'object') {
                const artists = obj.artists && typeof obj.artists === 'object' ? Object.keys(obj.artists).length : 0;
                const albums = obj.albums && typeof obj.albums === 'object' ? Object.keys(obj.albums).length : 0;
                entityMetadataCount = artists + albums;
            }
        }
    } catch { /* ignore */ }

    const payload: AudionBackupPayload = {
        schemaVersion: parsed.schemaVersion,
        app: 'Audion',
        createdAt: parsed.createdAt || new Date().toISOString(),
        localStorageEntries: ls,
        smartPlaylists: Array.isArray(parsed.smartPlaylists) ? parsed.smartPlaylists : [],
        libraryMeta: parsed.libraryMeta,
    };

    const preview: BackupPreview = {
        schemaVersion: payload.schemaVersion,
        createdAt: payload.createdAt,
        settingsKeysCount: Object.keys(ls).length,
        hasEqualizer: Boolean(ls['audion_equalizer'] || ls['audion_custom_eq_presets']),
        deviceProfilesCount,
        smartPlaylistsCount: payload.smartPlaylists.length,
        savedQueuesCount,
        radioFavoritesCount,
        playlistsCount: payload.libraryMeta?.playlists?.length ?? 0,
        likedTracksCount: payload.libraryMeta?.likedTrackPaths?.length ?? 0,
        entityMetadataCount,
    };

    return { payload, preview };
}

export async function restoreBackupPayload(
    payload: AudionBackupPayload,
    options: RestoreOptions,
): Promise<RestoreResult> {
    let restoredKeys = 0;
    let restoredSmartPlaylists = 0;
    let restoredPlaylists = 0;
    let restoredLikes = 0;

    if (options.restoreSettingsAndDsp && typeof window !== 'undefined') {
        for (const [key, val] of Object.entries(payload.localStorageEntries || {})) {
            if (EXCLUDED_LS_KEYS.has(key)) continue;
            if (!BACKUP_LS_PREFIXES.some((p) => key.startsWith(p))) continue;
            if (key === 'audion_smart_playlists_v1') continue;
            if (typeof val === 'string') {
                try {
                    localStorage.setItem(key, val);
                    restoredKeys++;
                } catch { /* ignore quota errors */ }
            }
        }
    }

    if (options.restoreSmartPlaylists && Array.isArray(payload.smartPlaylists)) {
        restoredSmartPlaylists = smartPlaylists.importCustom(payload.smartPlaylists, false);
    }

    if (options.restorePlaylistsAndLikes && payload.libraryMeta) {
        const allTracks = get(tracks);
        const byPath = new Map<string, number>();
        for (const t of allTracks) {
            byPath.set(t.path, t.id);
        }

        const existingPlaylists = new Map(get(playlists).map((p) => [p.name.toLowerCase(), p.id]));
        for (const entry of payload.libraryMeta.playlists || []) {
            const matchedIds = entry.trackPaths
                .map((p) => byPath.get(p))
                .filter((id): id is number => typeof id === 'number');
            if (matchedIds.length === 0) continue;
            try {
                let plId = existingPlaylists.get(entry.name.toLowerCase());
                if (plId === undefined) {
                    plId = await createPlaylist(entry.name);
                    existingPlaylists.set(entry.name.toLowerCase(), plId);
                }
                for (const tid of matchedIds) {
                    try {
                        await addTrackToPlaylist(plId, tid);
                    } catch { /* ignore duplicates */ }
                }
                restoredPlaylists++;
            } catch { /* ignore */ }
        }

        const existingLikes = get(likedTrackIds);
        for (const likedPath of payload.libraryMeta.likedTrackPaths || []) {
            const tid = byPath.get(likedPath);
            if (tid !== undefined && !existingLikes.has(tid)) {
                try {
                    await likeTrack(tid);
                    restoredLikes++;
                } catch { /* ignore */ }
            }
        }

        if (restoredPlaylists > 0) await loadPlaylists();
        if (restoredLikes > 0) await loadLikedTracks();
    }

    return { restoredKeys, restoredSmartPlaylists, restoredPlaylists, restoredLikes };
}
