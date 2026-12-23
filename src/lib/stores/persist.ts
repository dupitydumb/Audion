// Simple JSON state persistence for player settings
import { get } from 'svelte/store';
import {
    volume, localVolume, shouldFollowDeviceMediaVolume, currentTrack, queue, queueIndex, userQueueCount,
    shuffle, repeat, shuffledIndices, shuffledIndex,
    playbackContext, currentTime, duration, isPlaying, syncPlayerQueue, type PlaybackContext
} from './player';
import { isWindowHidden } from './offstage';
import { lyricsVisible } from './lyrics';
import { updateSmtcMetadata, updateSmtcPlaybackState } from './player';
import type { Track } from '$lib/api/tauri';

const STORAGE_KEY = 'rlist_player_state';

export interface PersistedState {
    volume: number;           // Slider value (0-1), linear
    lyricsVisible: boolean;
    queue: Track[];
    queueIndex: number;
    userQueueCount: number;
    shuffle: boolean;
    repeat: 'none' | 'one' | 'all';
    shuffledIndices: number[];
    shuffledIndex: number;
    playbackContext: PlaybackContext | null;
    currentTime: number;
    duration: number;
    lastTrack: {
        id: number;
        path: string;
        title: string | null;
        artist: string | null;
        album: string | null;
    } | null;
}

// Default state
const defaultState: PersistedState = {
    volume: 0.7,
    lyricsVisible: false,
    queue: [],
    queueIndex: 0,
    userQueueCount: 0,
    shuffle: false,
    repeat: 'none',
    shuffledIndices: [],
    shuffledIndex: 0,
    playbackContext: null,
    currentTime: 0,
    duration: 0,
    lastTrack: null
};

// Load state from localStorage
export function loadPersistedState(): PersistedState {
    if (typeof window === 'undefined') return defaultState;

    try {
        const stored = localStorage.getItem(STORAGE_KEY);
        if (stored) {
            const parsed = JSON.parse(stored);
            return { ...defaultState, ...parsed };
        }
    } catch (error) {
        console.error('[Persist] Failed to load state:', error);
    }

    return defaultState;
}

// Save current state to localStorage
export function savePersistedState(): void {
    if (typeof window === 'undefined') return;

    try {
        const track = get(currentTrack);
        const state: PersistedState = {
            volume: get(localVolume),
            lyricsVisible: get(lyricsVisible),
            queue: get(queue),
            queueIndex: get(queueIndex),
            userQueueCount: get(userQueueCount),
            shuffle: get(shuffle),
            repeat: get(repeat),
            shuffledIndices: get(shuffledIndices),
            shuffledIndex: get(shuffledIndex),
            playbackContext: get(playbackContext),
            currentTime: get(currentTime),
            duration: get(duration),
            lastTrack: track ? {
                id: track.id,
                path: track.path,
                title: track.title,
                artist: track.artist,
                album: track.album
            } : null
        };

        localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
    } catch (error) {
        console.error('[Persist] Failed to save state:', error);
    }
}

// Initialize stores from persisted state
//
// pendingJumpListTrackId: if the app was cold-started via a jump list click, pass the target track id here
// we still restore the queue/shuffle/context
// skip others. since the jump list track will go through the normal play track path, it wil updated there
export function initializeFromPersistedState(pendingJumpListTrackId: number | null = null): void {
    const state = loadPersistedState();

    console.log('[Persist] Restoring state:', state);

    const initialLocalVolume = shouldFollowDeviceMediaVolume() ? 1.0 : state.volume;
    localVolume.set(initialLocalVolume);
    volume.set(initialLocalVolume);
    lyricsVisible.set(state.lyricsVisible);

    // Restore queue and playback state
    if (state.queue && state.queue.length > 0) {
        const safeQueueIndex = Math.max(0, Math.min(state.queueIndex || 0, state.queue.length - 1));
        queue.set(state.queue);
        queueIndex.set(safeQueueIndex);
        userQueueCount.set(state.userQueueCount || 0);

        // Restore shuffle state
        shuffle.set(state.shuffle);
        repeat.set(state.repeat);

        // Restore shuffle indices if shuffle is on (or even if off, for consistency)
        if (state.shuffledIndices && state.shuffledIndices.length > 0) {
            shuffledIndices.set(state.shuffledIndices);
            shuffledIndex.set(state.shuffledIndex || 0);
        }

        // Restore context
        if (state.playbackContext) {
            playbackContext.set(state.playbackContext);
        }

        // Keep Rust's player.rs queue mirror in sync with the restored queue so
        // resuming a restored track advances through the full queue instead of
        // hitting QueueExhausted after one song.
        syncPlayerQueue();

        if (pendingJumpListTrackId !== null) {
            // jump list track is about to take over. don't display anything
            return;
        }

        // Restore current track based on queue and index
        // We do this to ensure the track object matches the one in queue
        // (though simple object equality might not matter, reference equality helps)
        let trackToRestore = state.lastTrack as Track | null;

        // If we have a valid queue index, use that track
        const idx = state.shuffle ?
            (state.shuffledIndices[state.shuffledIndex] ?? safeQueueIndex) :
            safeQueueIndex;

        // Actually, queueIndex is the canonical source of truth for "current track" in normal mode
        // In shuffle mode, shuffledIndices[shuffledIndex] -> queue index -> queue[index]
        // But player.ts updates queueIndex even in shuffle mode to match the playing track.
        // So queue[queueIndex] should be the current track.

        if (state.queue[safeQueueIndex]) {
            trackToRestore = state.queue[safeQueueIndex];
        }

        if (trackToRestore) {
            currentTrack.set(trackToRestore);
        }

        // Restore time
        if (state.currentTime > 0) {
            currentTime.set(state.currentTime);
        }

        // Restore duration
        if (state.duration > 0) {
            duration.set(state.duration);
        }

        // push restored metadata into SMTC so OS media controls show the
        // last playing track
        if (trackToRestore) {
            updateSmtcMetadata(trackToRestore).catch(() => { });
            updateSmtcPlaybackState('paused');
        }
    }
}

// Auto-save on changes (debounced)
let saveTimeout: ReturnType<typeof setTimeout> | null = null;

export function scheduleStateSave(): void {
    if (saveTimeout) {
        clearTimeout(saveTimeout);
    }
    saveTimeout = setTimeout(() => {
        savePersistedState();
        saveTimeout = null;
    }, 1000); // Debounce 1 second
}

// Subscribe to store changes for auto-save
export function setupAutoSave(): void {
    localVolume.subscribe(() => scheduleStateSave());
    lyricsVisible.subscribe(() => scheduleStateSave());
    // Trigger save on track change
    currentTrack.subscribe(() => scheduleStateSave());
    // Trigger save on shuffle/repeat toggle
    shuffle.subscribe(() => scheduleStateSave());
    repeat.subscribe(() => scheduleStateSave());
    // Trigger save on queue changes (might be frequent for big adds, but debounced)
    queue.subscribe(() => scheduleStateSave());

    // We do NOT subscribe to currentTime because it changes every ~16ms
    // Instead, we rely on the debounced save from other events, 
    // OR we should perhaps catch "pause" event? 
    // Capturing exact second when closing app is hard without "beforeunload"
    // But saving every time track changes or user pauses is good baseline.
    // If user just closes app while playing, we might lose last X seconds of progress.
    // We can add a periodic save if playing?

    // Save immediately when pausing or when the window/app is hidden/backgrounded
    isPlaying.subscribe((playing) => {
        if (!playing) scheduleStateSave();
    });
    isWindowHidden.subscribe((hidden) => {
        if (hidden) savePersistedState();
    });

    // Periodic progress save only while actively playing and visible
    setInterval(() => {
        if (get(isPlaying) && !get(isWindowHidden)) {
            scheduleStateSave();
        }
    }, 5000);
}
