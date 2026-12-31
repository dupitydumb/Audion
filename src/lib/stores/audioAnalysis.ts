import { writable, get } from 'svelte/store';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { invoke } from '@tauri-apps/api/core';
import {
    isTauri,
    getAudioAnalysisStats,
    scanAudioAnalysis,
    cancelAudioAnalysisScan,
    generateTrackRadio,
    getOfflineDailyMixes,
    type AudioAnalysisStats,
    type OfflineDailyMix,
    type OfflineDailyMixesResponse,
    type Track,
} from '$lib/api/tauri';
import { tracks as libraryTracks } from '$lib/stores/library';
import {
    playTracks,
    addToQueue,
    appendToQueue,
    clearUpcoming,
    currentTrack,
} from '$lib/stores/player';
import { addToast, removeToast } from '$lib/stores/toast';
import { smartPlaylistSignals, type SmartPlaylistSignal } from '$lib/stores/smartPlaylists';

export interface AudioAnalysisProgress {
    done: number;
    total: number;
    current_title: string;
}

export const audioAnalysisStats = writable<AudioAnalysisStats>({
    available: true,
    total_local: 0,
    analyzed_count: 0,
    unanalyzed_count: 0,
    is_scanning: false,
});

export const audioAnalysisProgress = writable<AudioAnalysisProgress | null>(null);
export const offlineDailyMixes = writable<OfflineDailyMix[]>([]);
export const offlineMixesLoading = writable<boolean>(false);
export const offlineMixesError = writable<string | null>(null);
export const trackRadioLoading = writable<boolean>(false);

let listenersInitialized = false;
let activeRadioRequestId = 0;
let scanEpoch = 0;
let completedScanEpoch = 0;
const unlistens: UnlistenFn[] = [];

async function refreshSmartSignalsAfterAnalysis(): Promise<void> {
    if (!isTauri()) return;
    const allTracks = get(libraryTracks);
    if (allTracks.length === 0) return;
    try {
        const rows = await invoke<SmartPlaylistSignal[]>('get_smart_playlist_signals', {
            trackIds: allTracks.map((t) => t.id),
        });
        if (Array.isArray(rows) && rows.length > 0) {
            smartPlaylistSignals.update((prev) => {
                const next = { ...prev };
                for (const row of rows) next[row.track_id] = row;
                return next;
            });
        }
    } catch {
        // Non-fatal
    }
}

export async function refreshAudioAnalysisStats(): Promise<AudioAnalysisStats | null> {
    if (!isTauri()) return null;
    try {
        const stats = await getAudioAnalysisStats();
        audioAnalysisStats.set(stats);
        return stats;
    } catch (err) {
        console.warn('[AudioAnalysis] Failed to refresh stats:', err);
        return null;
    }
}

export async function loadOfflineDailyMixes(): Promise<OfflineDailyMixesResponse | null> {
    if (!isTauri()) return null;
    offlineMixesLoading.set(true);
    offlineMixesError.set(null);
    try {
        const res = await getOfflineDailyMixes({ maxMixes: 4, tracksPerMix: 20 });
        offlineDailyMixes.set(res.mixes);
        audioAnalysisStats.update((prev) => ({
            ...prev,
            available: res.available,
            total_local: res.total_local,
            analyzed_count: res.analyzed_count,
            unanalyzed_count:
                res.unanalyzed_count ?? Math.max(0, res.total_local - res.analyzed_count),
        }));
        return res;
    } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        offlineMixesError.set(msg);
        return null;
    } finally {
        offlineMixesLoading.set(false);
    }
}

export async function initAudioAnalysisListeners(skipStatsRefresh = false): Promise<void> {
    if (!isTauri() || listenersInitialized) return;
    listenersInitialized = true;
    try {
        unlistens.push(
            await listen<AudioAnalysisProgress>('audio-analysis://progress', ({ payload }) => {
                audioAnalysisProgress.set(payload);
                audioAnalysisStats.update((s) => ({ ...s, is_scanning: true }));
            }),
        );
        unlistens.push(
            await listen<{
                scanned: number;
                failed: number;
                cancelled: boolean;
                sample_error?: string | null;
            }>(
                'audio-analysis://complete',
                async ({ payload }) => {
                    completedScanEpoch = scanEpoch;
                    audioAnalysisProgress.set(null);
                    audioAnalysisStats.update((s) => ({ ...s, is_scanning: false }));
                    await refreshAudioAnalysisStats();
                    await Promise.all([loadOfflineDailyMixes(), refreshSmartSignalsAfterAnalysis()]);
                    if (payload.cancelled) {
                        addToast(`Audio analysis stopped (${payload.scanned} analyzed)`, 'info');
                    } else if (payload.scanned > 0 && payload.failed > 0) {
                        addToast(
                            `Analyzed ${payload.scanned} tracks (${payload.failed} could not be analyzed)`,
                            'warning',
                            5000,
                        );
                    } else if (payload.scanned === 0 && payload.failed > 0) {
                        const detail = payload.sample_error ? `: ${payload.sample_error}` : '';
                        addToast(
                            `Could not analyze ${payload.failed} ${payload.failed === 1 ? 'track' : 'tracks'}${detail}`,
                            'warning',
                            6000,
                        );
                    } else if (payload.scanned > 0) {
                        addToast(`Analyzed ${payload.scanned} tracks for smart mixes and radio`, 'success');
                    }
                },
            ),
        );
        if (!skipStatsRefresh) {
            await refreshAudioAnalysisStats();
        }
    } catch (err) {
        console.warn('[AudioAnalysis] Failed to init listeners:', err);
    }
}

export async function startAudioAnalysisScan(rescan = false): Promise<number> {
    if (!isTauri()) return 0;

    const myEpoch = ++scanEpoch;
    const prevStats = get(audioAnalysisStats);
    const estimatedTotal = rescan ? prevStats.total_local : prevStats.unanalyzed_count;

    // Show the progress bar immediately on click before awaiting listeners or IPC.
    audioAnalysisStats.update((s) => ({ ...s, is_scanning: true }));
    if (estimatedTotal > 0) {
        audioAnalysisProgress.set({
            done: 0,
            total: estimatedTotal,
            current_title: '',
        });
    }

    await initAudioAnalysisListeners(true);

    try {
        const count = await scanAudioAnalysis(rescan);
        if (count > 0) {
            // Only keep scanning state and show start toast if complete has not already arrived for this scan.
            if (completedScanEpoch < myEpoch) {
                audioAnalysisStats.update((s) => ({ ...s, is_scanning: true }));
                audioAnalysisProgress.update((prev) => ({
                    done: prev?.done ?? 0,
                    total: count,
                    current_title: prev?.current_title ?? '',
                }));
                addToast(`Analyzing ${count} local tracks in the background...`, 'info');
            }
        } else {
            audioAnalysisProgress.set(null);
            audioAnalysisStats.update((s) => ({ ...s, is_scanning: false }));
            await refreshAudioAnalysisStats();
            addToast('All local tracks are already analyzed', 'info');
        }
        return count;
    } catch (err) {
        audioAnalysisProgress.set(null);
        audioAnalysisStats.update((s) => ({ ...s, is_scanning: false }));
        const msg = err instanceof Error ? err.message : String(err);
        addToast(msg, 'error');
        return 0;
    }
}

export async function stopAudioAnalysisScan(): Promise<void> {
    if (!isTauri()) return;
    await cancelAudioAnalysisScan();
}

export async function startTrackRadio(
    seedTracks: Track[],
    mode: 'flow' | 'closest' = 'flow',
): Promise<boolean> {
    if (!isTauri()) return false;
    const seenSeedIds = new Set<number>();
    const localSeeds: Track[] = [];
    for (const tr of seedTracks) {
        if ((!tr.source_type || tr.source_type === 'local') && tr.id > 0 && !seenSeedIds.has(tr.id)) {
            seenSeedIds.add(tr.id);
            localSeeds.push(tr);
        }
    }
    if (localSeeds.length === 0) {
        addToast('Track Radio requires at least one local library track', 'info');
        return false;
    }

    const requestId = ++activeRadioRequestId;
    const label =
        localSeeds.length === 1
            ? `${localSeeds[0].title || 'Track'} Radio`
            : `Radio (${localSeeds.length} seeds)`;

    trackRadioLoading.set(true);
    const loadingToastId = addToast(`Building ${label}...`, 'info', 0);

    // Start playing the seed immediately if it is not already the active track so audio begins with zero wait.
    const alreadyPlayingSeed = get(currentTrack)?.id === localSeeds[0].id;
    if (!alreadyPlayingSeed) {
        playTracks(localSeeds, 0, {
            type: 'library',
            displayName: label,
        });
    }

    try {
        const seedIds = localSeeds.map((t) => t.id);
        const result = await generateTrackRadio(seedIds, { limit: 30, mode });

        if (requestId !== activeRadioRequestId) {
            return false;
        }

        const byId = new Map<number, Track>();
        for (const tr of get(libraryTracks)) byId.set(tr.id, tr);
        if (Array.isArray(result.resolved_tracks)) {
            for (const tr of result.resolved_tracks) byId.set(tr.id, tr);
        }

        const seen = new Set<number>(localSeeds.map((s) => s.id));
        const upcomingTracks: Track[] = [];
        if (localSeeds.length > 1) {
            for (const extraSeed of localSeeds.slice(1)) {
                upcomingTracks.push(extraSeed);
            }
        }
        for (const entry of result.tracks) {
            if (seen.has(entry.track_id)) continue;
            const match = byId.get(entry.track_id);
            if (match) {
                seen.add(match.id);
                upcomingTracks.push(match);
            }
        }

        const matchedRadioCount = upcomingTracks.length - Math.max(0, localSeeds.length - 1);
        if (matchedRadioCount <= 0) {
            addToast(
                'Not enough local tracks in your library to build Track Radio',
                'info',
                4500,
            );
            return false;
        }

        // Only mutate the queue if the user has not switched to a different track while radio was building.
        const activeAfter = get(currentTrack);
        if (!activeAfter || activeAfter.id === localSeeds[0].id) {
            clearUpcoming();
            appendToQueue(upcomingTracks);
        }

        const totalCount = 1 + upcomingTracks.length;
        const acousticCount = result.acoustic_count ?? 0;
        const fallbackCount = result.fallback_count ?? 0;

        if (acousticCount > 0 && fallbackCount > 0) {
            addToast(
                `Started ${label} (${totalCount} tracks · ${acousticCount} acoustic, ${fallbackCount} genre/artist)`,
                'success',
                4000,
            );
        } else if (acousticCount === 0 && fallbackCount > 0) {
            addToast(
                `Started ${label} (${totalCount} tracks · genre/artist match)`,
                'success',
                4000,
            );
        } else {
            addToast(`Started ${label} (${totalCount} tracks)`, 'success');
        }
        return true;
    } catch (err) {
        if (requestId === activeRadioRequestId) {
            const msg = err instanceof Error ? err.message : String(err);
            addToast(msg, 'error');
        }
        return false;
    } finally {
        removeToast(loadingToastId);
        if (requestId === activeRadioRequestId) {
            trackRadioLoading.set(false);
        }
    }
}

export function resolveMixTracks(mix: OfflineDailyMix, sourceTracks?: Track[]): Track[] {
    if (Array.isArray(mix.resolved_tracks) && mix.resolved_tracks.length > 0) {
        return mix.resolved_tracks;
    }
    const all = sourceTracks ?? get(libraryTracks);
    const byId = new Map<number, Track>();
    for (const tr of all) byId.set(tr.id, tr);
    const out: Track[] = [];
    for (const id of mix.track_ids) {
        const tr = byId.get(id);
        if (tr) out.push(tr);
    }
    return out;
}

export function playOfflineDailyMix(mix: OfflineDailyMix, queueOnly = false): boolean {
    const resolved = resolveMixTracks(mix);
    if (resolved.length === 0) {
        addToast('No playable tracks found in this mix', 'info');
        return false;
    }
    if (queueOnly) {
        addToQueue(resolved);
        addToast(`Added "${mix.title}" (${resolved.length} tracks) to queue`, 'success');
        return true;
    }
    playTracks(resolved, 0, {
        type: 'library',
        displayName: mix.title,
    });
    return true;
}
