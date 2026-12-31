import { describe, it, expect, beforeEach, vi } from 'vitest';
import { get } from 'svelte/store';
import type { OfflineDailyMix, Track } from '$lib/api/tauri';

const mockGetOfflineDailyMixes = vi.fn();
const mockGenerateTrackRadio = vi.fn();
const mockGetAudioAnalysisStats = vi.fn();
const mockScanAudioAnalysis = vi.fn();
const mockCancelAudioAnalysisScan = vi.fn();
const mockPlayTracks = vi.fn();
const mockAddToQueue = vi.fn();
const mockAppendToQueue = vi.fn();
const mockClearUpcoming = vi.fn();
const mockAddToast = vi.fn();
const mockRemoveToast = vi.fn();

let mockLibraryTracks: Track[] = [];
let mockCurrentTrackStore: import('svelte/store').Writable<Track | null>;

vi.mock('$lib/api/tauri', () => ({
    isTauri: () => true,
    getAudioAnalysisStats: (...args: unknown[]) => mockGetAudioAnalysisStats(...args),
    scanAudioAnalysis: (...args: unknown[]) => mockScanAudioAnalysis(...args),
    cancelAudioAnalysisScan: (...args: unknown[]) => mockCancelAudioAnalysisScan(...args),
    generateTrackRadio: (...args: unknown[]) => mockGenerateTrackRadio(...args),
    getOfflineDailyMixes: (...args: unknown[]) => mockGetOfflineDailyMixes(...args),
}));

vi.mock('$lib/stores/library', async () => {
    const { writable } = await import('svelte/store');
    const store = writable<Track[]>([]);
    return {
        tracks: {
            subscribe: store.subscribe,
            set: (val: Track[]) => {
                mockLibraryTracks = val;
                store.set(val);
            },
        },
    };
});

vi.mock('$lib/stores/player', async () => {
    const { writable } = await import('svelte/store');
    mockCurrentTrackStore = writable<Track | null>(null);
    return {
        currentTrack: mockCurrentTrackStore,
        playTracks: (...args: unknown[]) => {
            const list = args[0] as Track[] | undefined;
            if (Array.isArray(list) && list.length > 0) {
                mockCurrentTrackStore.set(list[0]);
            }
            return mockPlayTracks(...args);
        },
        addToQueue: (...args: unknown[]) => mockAddToQueue(...args),
        appendToQueue: (...args: unknown[]) => mockAppendToQueue(...args),
        clearUpcoming: (...args: unknown[]) => mockClearUpcoming(...args),
    };
});

vi.mock('$lib/stores/toast', () => ({
    addToast: (...args: unknown[]) => mockAddToast(...args),
    removeToast: (...args: unknown[]) => mockRemoveToast(...args),
}));

const eventHandlers = new Map<string, (event: { payload: any }) => void>();

vi.mock('@tauri-apps/api/event', () => ({
    listen: vi.fn(async (eventName: string, cb: (event: { payload: any }) => void) => {
        eventHandlers.set(eventName, cb);
        return () => {
            eventHandlers.delete(eventName);
        };
    }),
}));

vi.mock('@tauri-apps/api/core', () => ({
    invoke: vi.fn(async () => []),
}));

function makeTrack(id: number, overrides: Partial<Track> = {}): Track {
    return {
        id,
        path: `/Music/track_${id}.flac`,
        title: `Track ${id}`,
        artist: `Artist ${id}`,
        album: 'Test Album',
        track_number: id,
        duration: 200,
        album_id: 1,
        format: 'flac',
        bitrate: 900,
        source_type: 'local',
        genre: 'Electronic',
        date_added: '2026-01-01T00:00:00Z',
        ...overrides,
    };
}

describe('audioAnalysis store (Track Radio & Offline Daily Mixes)', () => {
    beforeEach(async () => {
        vi.clearAllMocks();
        let nextToastId = 100;
        mockAddToast.mockImplementation(() => ++nextToastId);
        const lib = await import('$lib/stores/library');
        lib.tracks.set([
            makeTrack(1, { title: 'Seed One', artist: 'Artist A' }),
            makeTrack(2, { title: 'Radio Match 1', artist: 'Artist B' }),
            makeTrack(3, { title: 'Radio Match 2', artist: 'Artist C' }),
            makeTrack(4, { title: 'Remote Stream', source_type: 'subsonic', path: 'https://example.com/4' }),
        ]);
        const player = await import('$lib/stores/player');
        player.currentTrack.set(null);
    });

    it('loads offline daily mixes and updates stats store', async () => {
        const mix: OfflineDailyMix = {
            id: 'daily-mix-1',
            title: 'High-Energy Pulse',
            subtitle: '132 BPM · 2 tracks',
            mood_tags: ['Upbeat', 'High Energy'],
            seed_count: 2,
            avg_bpm: 132,
            avg_energy: 85,
            avg_brightness: 72,
            avg_valence: 76,
            track_ids: [1, 2],
        };
        mockGetOfflineDailyMixes.mockResolvedValueOnce({
            available: true,
            analyzed_count: 3,
            total_local: 5,
            mixes: [mix],
        });

        const { loadOfflineDailyMixes, offlineDailyMixes, audioAnalysisStats } = await import('./audioAnalysis');
        const res = await loadOfflineDailyMixes();

        expect(res?.mixes).toHaveLength(1);
        expect(get(offlineDailyMixes)).toEqual([mix]);
        expect(get(audioAnalysisStats).analyzed_count).toBe(3);
        expect(get(audioAnalysisStats).unanalyzed_count).toBe(2);
    });

    it('resolves mix tracks in order and supports play and queue modes', async () => {
        const { resolveMixTracks, playOfflineDailyMix } = await import('./audioAnalysis');
        const mix: OfflineDailyMix = {
            id: 'daily-mix-2',
            title: 'Late Night Chill',
            subtitle: '88 BPM · 2 tracks',
            mood_tags: ['Chill'],
            seed_count: 2,
            avg_bpm: 88,
            avg_energy: 30,
            avg_brightness: 38,
            avg_valence: 52,
            track_ids: [3, 999, 1],
        };

        const resolved = resolveMixTracks(mix);
        expect(resolved.map((t) => t.id)).toEqual([3, 1]);

        expect(playOfflineDailyMix(mix, false)).toBe(true);
        expect(mockPlayTracks).toHaveBeenCalledWith(resolved, 0, {
            type: 'library',
            displayName: 'Late Night Chill',
        });

        expect(playOfflineDailyMix(mix, true)).toBe(true);
        expect(mockAddToQueue).toHaveBeenCalledWith(resolved);

        const emptyMix: OfflineDailyMix = { ...mix, track_ids: [999] };
        expect(playOfflineDailyMix(emptyMix, false)).toBe(false);
        expect(mockAddToast).toHaveBeenCalled();
    });

    it('shows immediate loading toast, starts seed immediately, hydrates tracks outside paginated store, and fills upcoming queue', async () => {
        const { startTrackRadio, trackRadioLoading } = await import('./audioAnalysis');
        const seedLocal = mockLibraryTracks[0];
        const seedRemote = mockLibraryTracks[3];
        const unpagedTrack = makeTrack(99, { title: 'Unpaged Track', artist: 'Artist Z' });

        // Remote-only seed rejected gracefully
        expect(await startTrackRadio([seedRemote])).toBe(false);
        expect(mockGenerateTrackRadio).not.toHaveBeenCalled();

        let resolveRadio!: (v: unknown) => void;
        mockGenerateTrackRadio.mockImplementationOnce(
            () =>
                new Promise((resolve) => {
                    resolveRadio = resolve;
                }),
        );

        const pending = startTrackRadio([seedLocal, seedRemote], 'flow');

        // Immediate loading state + persistent loading toast + instant seed playback before RPC finishes
        expect(get(trackRadioLoading)).toBe(true);
        expect(mockAddToast).toHaveBeenCalledWith('Building Seed One Radio...', 'info', 0);
        expect(mockPlayTracks).toHaveBeenCalledWith([seedLocal], 0, {
            type: 'library',
            displayName: 'Seed One Radio',
        });

        resolveRadio({
            seed_track_ids: [1],
            mode: 'flow',
            acoustic_count: 1,
            fallback_count: 2,
            tracks: [
                { track_id: 2, similarity: 90, source: 'acoustic' },
                { track_id: 99, similarity: 75, source: 'metadata' },
                { track_id: 3, similarity: 70, source: 'metadata' },
            ],
            resolved_tracks: [mockLibraryTracks[1], unpagedTrack, mockLibraryTracks[2]],
        });

        expect(await pending).toBe(true);
        expect(get(trackRadioLoading)).toBe(false);
        expect(mockRemoveToast).toHaveBeenCalledWith(102);
        expect(mockClearUpcoming).toHaveBeenCalledTimes(1);
        expect(mockAppendToQueue).toHaveBeenCalledWith([
            mockLibraryTracks[1],
            unpagedTrack,
            mockLibraryTracks[2],
        ]);
        expect(mockAddToast).toHaveBeenLastCalledWith(
            'Started Seed One Radio (4 tracks · 1 acoustic, 2 genre/artist)',
            'success',
            4000,
        );
    });

    it('keeps current track playing without restarting when seed is already playing and ignores stale overlapping calls', async () => {
        const { startTrackRadio } = await import('./audioAnalysis');
        const seed1 = mockLibraryTracks[0];
        const seed2 = mockLibraryTracks[1];
        mockCurrentTrackStore.set(seed1);

        let resolveFirst!: (v: unknown) => void;
        let resolveSecond!: (v: unknown) => void;
        mockGenerateTrackRadio
            .mockImplementationOnce(() => new Promise((r) => { resolveFirst = r; }))
            .mockImplementationOnce(() => new Promise((r) => { resolveSecond = r; }));

        const first = startTrackRadio([seed1], 'flow');
        // Seed 1 is already active, so playTracks must NOT restart it.
        expect(mockPlayTracks).not.toHaveBeenCalled();

        // Trigger a second Track Radio request for seed 2 before the first finishes.
        const second = startTrackRadio([seed2], 'flow');
        expect(mockPlayTracks).toHaveBeenCalledTimes(1);

        resolveFirst({
            seed_track_ids: [1],
            mode: 'flow',
            acoustic_count: 1,
            fallback_count: 0,
            tracks: [{ track_id: 3, similarity: 80, source: 'acoustic' }],
            resolved_tracks: [mockLibraryTracks[2]],
        });
        expect(await first).toBe(false);
        expect(mockAppendToQueue).not.toHaveBeenCalled();

        resolveSecond({
            seed_track_ids: [2],
            mode: 'flow',
            acoustic_count: 0,
            fallback_count: 1,
            tracks: [{ track_id: 3, similarity: 70, source: 'metadata' }],
            resolved_tracks: [mockLibraryTracks[2]],
        });
        expect(await second).toBe(true);
        expect(mockAppendToQueue).toHaveBeenCalledWith([mockLibraryTracks[2]]);
    });

    it('shows progress bar immediately on scan start and reports failed tracks when complete fires', async () => {
        const {
            startAudioAnalysisScan,
            audioAnalysisStats,
            audioAnalysisProgress,
        } = await import('./audioAnalysis');

        audioAnalysisStats.set({
            available: true,
            total_local: 20,
            analyzed_count: 4,
            unanalyzed_count: 16,
            is_scanning: false,
        });
        mockGetAudioAnalysisStats.mockResolvedValue({
            available: true,
            total_local: 20,
            analyzed_count: 4,
            unanalyzed_count: 16,
            is_scanning: false,
        });
        mockGetOfflineDailyMixes.mockResolvedValue({
            available: true,
            total_local: 20,
            analyzed_count: 4,
            mixes: [],
        });

        let resolveScan!: (n: number) => void;
        mockScanAudioAnalysis.mockImplementationOnce(
            () =>
                new Promise<number>((resolve) => {
                    resolveScan = resolve;
                }),
        );

        const pending = startAudioAnalysisScan(false);
        // Wait a microtask for initAudioAnalysisListeners()
        await Promise.resolve();
        await Promise.resolve();

        // Progress bar appears immediately before backend returns
        expect(get(audioAnalysisStats).is_scanning).toBe(true);
        expect(get(audioAnalysisProgress)).toEqual({
            done: 0,
            total: 16,
            current_title: '',
        });

        // Simulate fast failure completion arriving while scanAudioAnalysis is resolving
        const completeCb = eventHandlers.get('audio-analysis://complete');
        expect(completeCb).toBeDefined();
        await completeCb!({
            payload: {
                scanned: 0,
                failed: 16,
                cancelled: false,
                sample_error: 'File not found',
            },
        });

        resolveScan(16);
        await pending;

        // Must NOT get stuck in scanning state, must NOT emit a misleading "Analyzing..." toast after completion,
        // and must report the failure clearly
        expect(get(audioAnalysisStats).is_scanning).toBe(false);
        expect(get(audioAnalysisProgress)).toBeNull();
        expect(mockAddToast).toHaveBeenCalledWith(
            'Could not analyze 16 tracks: File not found',
            'warning',
            6000,
        );
        expect(mockAddToast).not.toHaveBeenCalledWith(
            'Analyzing 16 local tracks in the background...',
            'info',
        );
    });

    it('uses resolved_tracks on OfflineDailyMix for paginated libraries and deduplicates duplicate Track Radio seeds', async () => {
        const { resolveMixTracks, startTrackRadio } = await import('./audioAnalysis');
        const unpaged = makeTrack(777, { title: 'Unpaged Mix Song', artist: 'Artist Z' });
        const mix: OfflineDailyMix = {
            id: 'daily-mix-20450-1',
            title: 'Hydrated Mix',
            subtitle: '120 BPM · 2 tracks',
            mood_tags: ['Upbeat'],
            seed_count: 2,
            avg_bpm: 120,
            avg_energy: 75,
            avg_brightness: 65,
            avg_valence: 70,
            track_ids: [777, 1],
            resolved_tracks: [unpaged, mockLibraryTracks[0]],
        };
        expect(resolveMixTracks(mix).map((t) => t.id)).toEqual([777, 1]);

        const seed = mockLibraryTracks[0];
        mockGenerateTrackRadio.mockResolvedValueOnce({
            seed_track_ids: [1],
            mode: 'flow',
            acoustic_count: 1,
            fallback_count: 0,
            tracks: [{ track_id: 2, similarity: 91, source: 'acoustic' }],
            resolved_tracks: [mockLibraryTracks[1]],
        });

        expect(await startTrackRadio([seed, seed], 'flow')).toBe(true);
        expect(mockGenerateTrackRadio).toHaveBeenCalledWith([1], { limit: 30, mode: 'flow' });
        expect(mockPlayTracks).toHaveBeenCalledWith([seed], 0, {
            type: 'library',
            displayName: 'Seed One Radio',
        });
        expect(mockAppendToQueue).toHaveBeenCalledWith([mockLibraryTracks[1]]);
    });
});
