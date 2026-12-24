// All writable/derived store declarations, shared types, and pure helpers.
// No side-effects. Import this from every sub-module.
import { writable, derived, get } from 'svelte/store';
import { audioSetCacheLimit, type Track } from '$lib/api/tauri';
import { EventEmitter, type PluginEvents } from '$lib/plugins/event-emitter';
import { equalizer } from '$lib/stores/equalizer';
import { appSettings } from '$lib/stores/settings';
import { addToast } from '$lib/stores/toast';
import { nativeAudioSetEq, nativeAudioSetReplayGainEnabled, nativeAudioSetCrossfadeSeconds } from '$lib/services/native-audio';
import { html5SetReplayGainEnabled, html5SetTrackReplayGain } from '$lib/services/html5-audio';
import { resolveTrackReplayGainDb } from '$lib/stores/replayGain';
import { toNativeBands } from '$lib/stores/equalizer';
import { detectIsMobileSync, isMobilePlatform, isWideMobile, isTV } from '$lib/stores/mobile';

// Track which backend is currently active
export type ActiveBackend = 'native' | 'html5' | 'remote' | 'none';
export const activeBackend = writable<ActiveBackend>('none');

// Playback Context Tracking
export interface PlaybackContext {
    type: 'playlist' | 'album' | 'artist' | 'library';
    playlistId?: number;
    albumId?: number;
    artistName?: string;
    displayName?: string;
}

export const playbackContext = writable<PlaybackContext | null>(null);

export const currentPlaylistId = derived(
    playbackContext,
    ($ctx) => ($ctx?.type === 'playlist' ? $ctx.playlistId ?? null : null)
);

export const currentAlbumId = derived(
    playbackContext,
    ($ctx) => ($ctx?.type === 'album' ? $ctx.albumId ?? null : null)
);

export const currentArtistName = derived(
    playbackContext,
    ($ctx) => ($ctx?.type === 'artist' ? $ctx.artistName ?? null : null)
);

// Current track
export const currentTrack = writable<Track | null>(null);
export const currentTrackId = derived(currentTrack, ($t) => $t?.id ?? null);

// Playing state
export const isPlaying = writable(false);
export const isTrackLoading = writable(false);

// Queue
export const queue = writable<Track[]>([]);
export const queueIndex = writable(0);
export const userQueueCount = writable(0);

// Shuffled queue
const SHUFFLE_STORAGE_KEY = 'audion_shuffle_state';

function loadShuffleState(): { shuffledIndices: number[]; shuffledIndex: number } {
    if (typeof window === 'undefined') return { shuffledIndices: [], shuffledIndex: 0 };
    try {
        const stored = localStorage.getItem(SHUFFLE_STORAGE_KEY);
        if (stored) {
            return JSON.parse(stored);
        }
    } catch (error) {
        console.error('[Player] Failed to load shuffle state:', error);
    }
    return { shuffledIndices: [], shuffledIndex: 0 };
}

let _shuffleSaveTimer: ReturnType<typeof setTimeout> | null = null;

function saveShuffleState(shuffledIndices: number[], shuffledIndex: number): void {
    if (typeof window === 'undefined') return;
    if (_shuffleSaveTimer !== null) {
        clearTimeout(_shuffleSaveTimer);
    }
    _shuffleSaveTimer = setTimeout(() => {
        _shuffleSaveTimer = null;
        try {
            localStorage.setItem(SHUFFLE_STORAGE_KEY, JSON.stringify({ shuffledIndices, shuffledIndex }));
        } catch (error) {
            console.error('[Player] Failed to save shuffle state:', error);
        }
    }, 150);
}

const initialShuffleState = loadShuffleState();

// Shuffled queue
export const shuffledIndices = writable<number[]>(initialShuffleState.shuffledIndices);
export const shuffledIndex = writable<number>(initialShuffleState.shuffledIndex);

// Persist shuffle state changes
shuffledIndices.subscribe((indices) => {
    saveShuffleState(indices, get(shuffledIndex));
});
shuffledIndex.subscribe((index) => {
    saveShuffleState(get(shuffledIndices), index);
});

// Volume (0-1) - this is the SLIDER value (linear).
// `localVolume` holds this device's own volume; `volume` reflects the active
// session (remote device volume when activeBackend === 'remote', otherwise localVolume).
const INITIAL_LOCAL_VOLUME = detectIsMobileSync() ? 1.0 : 0.7;
export const localVolume = writable(INITIAL_LOCAL_VOLUME);
export const volume = writable(INITIAL_LOCAL_VOLUME);

/**
 * Mobile phones without an in-app volume slider follow the OS hardware media
 * volume at unity gain (1.0) for local playback.
 */
export function shouldFollowDeviceMediaVolume(): boolean {
    return get(isMobilePlatform) && !get(isWideMobile) && !get(isTV);
}

export function sliderToAudioVolume(sliderValue: number): number {
    return Math.pow(sliderValue, 3);
}

export function audioVolumeToSlider(audioVolume: number): number {
    return Math.cbrt(audioVolume);
}

// Current time, duration, and stream download buffer ratio (0-1)
export const currentTime = writable(0);
export const duration = writable(0);
export const bufferedProgress = writable(0);

// Shuffle and repeat
export const shuffle = writable(false);
export const repeat = writable<'none' | 'one' | 'all'>('none');

// Plugin event emitter (global singleton for plugin system)
export const pluginEvents = new EventEmitter<PluginEvents>();

// Note: html5-audio.ts has its own copy of classifyAudioPath for internal use.
// This copy exists solely for the custom-scheme check in playTrack.
export type AudioPathKind = 'local' | 'stream' | 'blob' | 'custom-scheme';

export function classifyAudioPath(path: string): AudioPathKind {
    if (path.startsWith('blob:')) return 'blob';
    if (path.startsWith('http://') || path.startsWith('https://')) return 'stream';
    if (path.startsWith('file://') || path.startsWith('asset://') || path.startsWith('tauri://')) return 'local';
    if (path.includes('://')) return 'custom-scheme';
    return 'local'; // absolute/relative filesystem path
}

/**
 * Detect if a track needs HTML5 streaming or native local playback
 */
export function isStreaming(track: Track): boolean {
    // 1. Explicitly local sources (by type, local_src, or server cache)
    if (track.local_src) return false;
    if (track.source_type === 'server') return false;

    // Local library tracks: source_type is null/undefined or 'local'
    if (!track.source_type || track.source_type === 'local') {
        if (track.path && (track.path.startsWith('http://') || track.path.startsWith('https://'))) {
            return true;
        }
        return false;
    }

    if (track.path) {
        // Tauri local protocols are always local
        if (track.path.startsWith('file://') || track.path.startsWith('asset://') || track.path.startsWith('tauri://')) {
            return false;
        }
        // Explicitly streaming protocols
        if (track.path.startsWith('http://') || track.path.startsWith('https://')) {
            return true;
        }
    }

    // 3. Known external source types (Tidal, plugins, etc.)
    if (track.source_type) return true;

    // 4. Default to local for anything else (safer for absolute paths)
    return false;
}

// Playback session tracking (module-level, shared with playback.ts via this module)
export let currentSessionId = 0;
export let playStartTime: number = 0;

// Increment session ID. Returns the new value.
export function nextSessionId(): number {
    return ++currentSessionId;
}

// Native fallback tracking
export let nativeAudioUsed = false;
export function setNativeAudioUsed(val: boolean): void { nativeAudioUsed = val; }

export let _nativeErrorCount = 0;
export const NATIVE_ERROR_FALLBACK_THRESHOLD = 3;
export function incrementNativeErrorCount(): number { return ++_nativeErrorCount; }
export function resetNativeErrorCount(): void { _nativeErrorCount = 0; }

// EQ subscription — debounced, forwards to native backend
let _eqApplyTimer: ReturnType<typeof setTimeout> | null = null;
let _latestEqState: any = null;
equalizer.subscribe((state) => {
    _latestEqState = state;

    if (_eqApplyTimer) clearTimeout(_eqApplyTimer);
    _eqApplyTimer = setTimeout(async () => {
        _eqApplyTimer = null;

        // re-check backend at fire time as it may have changed during the debounce window
        if (get(activeBackend) !== 'native') return;

        try {
            const state = _latestEqState;
            await nativeAudioSetEq({
                enabled: state.enabled,
                bands: toNativeBands(state.bands),
                preamp_db: state.preampDb,
            });
        } catch (err) {
            console.error('[EQ] Failed to apply settings:', err);
            addToast('Failed to apply equalizer settings', 'error');
        }
    }, 200);
});

// Sync replayGain + crossfade + cache limit when settings change
let _lastSyncedCacheMaxMb: number | null = null;
appSettings.subscribe((settings) => {
    if (_lastSyncedCacheMaxMb !== settings.audioCacheMaxMb) {
        _lastSyncedCacheMaxMb = settings.audioCacheMaxMb;
        audioSetCacheLimit(settings.audioCacheMaxMb).catch(() => {});
    }
    // Always keep HTML5 ReplayGain synced too (covers html5 mode AND per-track fallback during native sessions)
    html5SetReplayGainEnabled(settings.replayGainEnabled);
    if (get(activeBackend) === 'html5') {
        const track = get(currentTrack);
        if (track) {
            html5SetTrackReplayGain(resolveTrackReplayGainDb(track.id, (track as any).replay_gain_db ?? null));
        }
    }
    if (get(activeBackend) === 'native' || nativeAudioUsed) {
        nativeAudioSetReplayGainEnabled(settings.replayGainEnabled).catch(console.error);
        nativeAudioSetCrossfadeSeconds(settings.crossfadeSeconds).catch(console.error);
    }
});
