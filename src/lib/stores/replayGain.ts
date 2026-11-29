import { writable, get } from 'svelte/store';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import {
    isTauri,
    getReplayGainMap,
    getReplayGainStats,
    scanReplayGain,
    cancelReplayGainScan,
    type TrackReplayGain,
    type ReplayGainStats,
} from '$lib/api/tauri';
import { appSettings } from '$lib/stores/settings';

export interface ReplayGainScanProgress {
    done: number;
    total: number;
    current_title: string;
}

export const replayGainMap = writable<Record<number, TrackReplayGain>>({});
export const replayGainStats = writable<ReplayGainStats>({
    total_local: 0,
    scanned_count: 0,
    unscanned_count: 0,
    is_scanning: false,
});
export const replayGainProgress = writable<ReplayGainScanProgress | null>(null);

let listenersInitialized = false;
const unlistens: UnlistenFn[] = [];

export async function refreshReplayGainData(): Promise<void> {
    if (!isTauri()) return;
    try {
        const [map, stats] = await Promise.all([getReplayGainMap(), getReplayGainStats()]);
        replayGainMap.set(map);
        replayGainStats.set(stats);
    } catch (e) {
        console.warn('[ReplayGain] Failed to refresh data:', e);
    }
}

export async function initReplayGainListeners(): Promise<void> {
    if (!isTauri() || listenersInitialized) return;
    listenersInitialized = true;
    try {
        unlistens.push(
            await listen<ReplayGainScanProgress>('replaygain://progress', ({ payload }) => {
                replayGainProgress.set(payload);
            })
        );
        unlistens.push(
            await listen<{ scanned: number; failed: number; cancelled: boolean }>(
                'replaygain://complete',
                async () => {
                    replayGainProgress.set(null);
                    await refreshReplayGainData();
                }
            )
        );
        await refreshReplayGainData();
    } catch (e) {
        console.warn('[ReplayGain] Failed to init listeners:', e);
    }
}

export async function startReplayGainScan(
    scope: 'library' | 'album' | 'tracks',
    options: { trackIds?: number[]; albumId?: number; rescan?: boolean } = {}
): Promise<number> {
    const count = await scanReplayGain(scope, options);
    if (count > 0) {
        replayGainStats.update(s => ({ ...s, is_scanning: true }));
    }
    return count;
}

export async function stopReplayGainScan(): Promise<void> {
    await cancelReplayGainScan();
}

/**
 * Resolve effective ReplayGain dB for a track using the user's mode, preamp, and anti-clipping settings.
 */
export function resolveTrackReplayGainDb(
    trackId: number,
    fallbackDb: number | null = null
): number | null {
    const settings = get(appSettings);
    if (!settings.replayGainEnabled) return null;

    const entry = get(replayGainMap)[trackId];
    let gainDb: number | null = fallbackDb;
    let peak: number | null = null;

    if (entry) {
        if (settings.replayGainMode === 'album' && entry.album_db != null) {
            gainDb = entry.album_db;
            peak = entry.album_peak ?? entry.track_peak;
        } else {
            gainDb = entry.track_db ?? entry.album_db ?? fallbackDb;
            peak = entry.track_peak ?? entry.album_peak;
        }
    }

    if (gainDb == null) return null;

    gainDb += settings.replayGainPreampDb ?? 0;

    if (settings.replayGainPreventClipping && peak != null && peak > 0) {
        const maxSafeDb = 20 * Math.log10(1.0 / peak);
        if (gainDb > maxSafeDb) {
            gainDb = maxSafeDb;
        }
    }

    return Math.max(-24, Math.min(6, gainDb));
}
