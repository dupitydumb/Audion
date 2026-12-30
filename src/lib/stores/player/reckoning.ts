// Dead-reckoning position engine (native backend) and HTML5 RAF ticker.
import { get } from 'svelte/store';
import { currentTime, duration, isPlaying, activeBackend, pluginEvents } from './stores';
import { appSettings } from '$lib/stores/settings';
import { isWindowHidden } from '$lib/stores/offstage';

// How often to push position into Svelte stores (ms).
// 50ms (20fps) when an active LyricsView needs word-by-word sync;
// 250ms (4fps) when only scrubber + MM:SS text are visible (CSS transitions keep motion smooth).
const HIGH_FREQ_STORE_UPDATE_MS = 50;
const STANDARD_STORE_UPDATE_MS = 250;

let _highFreqClockHolders = 0;

export function acquireHighFreqClock(): () => void {
    _highFreqClockHolders += 1;
    let released = false;
    return () => {
        if (released) return;
        released = true;
        _highFreqClockHolders = Math.max(0, _highFreqClockHolders - 1);
    };
}

function getStoreUpdateIntervalMs(): number {
    return _highFreqClockHolders > 0 ? HIGH_FREQ_STORE_UPDATE_MS : STANDARD_STORE_UPDATE_MS;
}

// =============================================================================
// DEAD-RECKONING STATE (native backend only)
// position is computed locally between backend events using:
//   currentTime = _reckoningOffset + (now - _reckoningStartedAt) / 1000
// =============================================================================

let _reckoningOffset: number = 0;
let _reckoningStartedAt: number = 0;
let _reckoningActive: boolean = false;
let _reckoningRafId: number | null = null;
let _reckoningLastStoreUpdate: number = 0;

// Crossfade flags
// HTML5 backend owns the "already tried a crossfade for this track" guard locally
// see _html5Tick below
// native does not needs either flag:
// AudioEngine::maybe_auto_crossfade decides timing itself from real decoded sample position, on its own periodic tick
export let _hasCrossfaded = false;
export function resetCrossfadeFlags(): void {
    _hasCrossfaded = false;
}
/**
 * the actual reset function => call this, never assign to the exported _hasCrossfaded
 */
export function resetHasCrossfaded(): void {
    _hasCrossfaded = false;
}

export function _startReckoning(offsetSecs: number): void {
    const safeOffset = Number.isFinite(offsetSecs) && offsetSecs >= 0 ? offsetSecs : 0;
    _reckoningOffset = safeOffset;
    _reckoningStartedAt = performance.now();
    _reckoningActive = true;
    _reckoningLastStoreUpdate = 0;
    if (_reckoningRafId === null && !get(isWindowHidden)) {
        _reckoningRafId = requestAnimationFrame(_reckoningTick);
    }
}

export function _stopReckoning(snapshotSecs?: number): void {
    _reckoningActive = false;
    if (_reckoningRafId !== null) {
        cancelAnimationFrame(_reckoningRafId);
        _reckoningRafId = null;
    }
    if (snapshotSecs !== undefined && Number.isFinite(snapshotSecs) && snapshotSecs >= 0) {
        _reckoningOffset = snapshotSecs;
        currentTime.set(snapshotSecs);
    }
}

export function _correctReckoning(confirmedSecs: number): void {
    if (!Number.isFinite(confirmedSecs) || confirmedSecs < 0) {
        return;
    }
    // snap the baseline to the backend-confirmed position if the drift exceeds 1 second
    const estimated = _reckoningOffset + (performance.now() - _reckoningStartedAt) / 1000;
    const drift = Math.abs(estimated - confirmedSecs);
    _reckoningOffset = confirmedSecs;
    _reckoningStartedAt = performance.now();
    if (drift > 1.0) {
        currentTime.set(confirmedSecs);
    }
}

// Lazy import to avoid circular dep: reckoning.ts -> playback.ts -> reckoning.ts
// native does not have a crossfade-threshold callback
// see the note by _hasCrossfaded above
// HTML5 only

function _reckoningTick(): void {
    if (!_reckoningActive || get(isWindowHidden)) {
        _reckoningRafId = null;
        return;
    }
    const now = performance.now();
    const elapsed = (now - _reckoningStartedAt) / 1000;
    const position = _reckoningOffset + elapsed;
    const dur = get(duration);

    // Throttle Svelte store updates — avoids 60fps DOM/CSS rerenders.
    // Crossfade is handled by AudioEngine on native, so no threshold check needed here.
    if (now - _reckoningLastStoreUpdate >= getStoreUpdateIntervalMs()) {
        _reckoningLastStoreUpdate = now;
        currentTime.set(dur > 0 ? Math.min(position, dur) : position);
        pluginEvents.emit('timeUpdate', { currentTime: position, duration: dur });
        if (get(isPlaying)) {
            _onPositionUpdate?.();
        }
    }

    _reckoningRafId = requestAnimationFrame(_reckoningTick);
}

// =============================================================================
// HTML5 POSITION TICKER
// =============================================================================
import {
    html5GetState,
} from '$lib/services/html5-audio';

let _html5RafId: number | null = null;
let _html5HiddenTimer: ReturnType<typeof setTimeout> | null = null;
let _html5LastStoreUpdate: number = 0;
let _onHtml5CrossfadeThreshold: (() => void) | null = null;
export function registerHtml5CrossfadeCallback(cb: () => void): void {
    _onHtml5CrossfadeThreshold = cb;
}

// Slot for media-session position update
let _onPositionUpdate: (() => void) | null = null;
export function registerPositionUpdateCallback(cb: () => void): void {
    _onPositionUpdate = cb;
}

function clearHtml5HiddenTimer(): void {
    if (_html5HiddenTimer !== null) {
        clearTimeout(_html5HiddenTimer);
        _html5HiddenTimer = null;
    }
}

function scheduleHtml5HiddenCheck(): void {
    clearHtml5HiddenTimer();
    if (!get(isWindowHidden) || !get(isPlaying) || get(activeBackend) !== 'html5') return;
    const settings = get(appSettings);
    if (settings.crossfadeSeconds <= 0 || _hasCrossfaded) return;
    _html5HiddenTimer = setTimeout(() => {
        _html5HiddenTimer = null;
        if (!get(isWindowHidden) || !get(isPlaying) || get(activeBackend) !== 'html5') return;
        const state = html5GetState();
        const curSettings = get(appSettings);
        if (
            curSettings.crossfadeSeconds > 0 &&
            isFinite(state.duration) &&
            state.duration > curSettings.crossfadeSeconds + 1 &&
            !_hasCrossfaded &&
            state.position >= state.duration - curSettings.crossfadeSeconds
        ) {
            _hasCrossfaded = true;
            _onHtml5CrossfadeThreshold?.();
            return;
        }
        scheduleHtml5HiddenCheck();
    }, 500);
}

isWindowHidden.subscribe((hidden) => {
    if (hidden) {
        if (_reckoningRafId !== null) {
            cancelAnimationFrame(_reckoningRafId);
            _reckoningRafId = null;
        }
        if (_html5RafId !== null) {
            cancelAnimationFrame(_html5RafId);
            _html5RafId = null;
        }
        scheduleHtml5HiddenCheck();
    } else {
        clearHtml5HiddenTimer();
        if (_reckoningActive && _reckoningRafId === null) {
            const elapsed = (performance.now() - _reckoningStartedAt) / 1000;
            const dur = get(duration);
            const pos = _reckoningOffset + elapsed;
            currentTime.set(dur > 0 ? Math.min(pos, dur) : pos);
            _reckoningLastStoreUpdate = 0;
            _reckoningRafId = requestAnimationFrame(_reckoningTick);
        }
        if (get(isPlaying) && get(activeBackend) === 'html5' && _html5RafId === null) {
            const state = html5GetState();
            currentTime.set(state.position);
            _html5LastStoreUpdate = 0;
            _html5RafId = requestAnimationFrame(_html5Tick);
        }
    }
});

export function _startHtml5Ticker(): void {
    if (_html5RafId !== null) return;
    _html5LastStoreUpdate = 0;
    if (get(isWindowHidden)) {
        scheduleHtml5HiddenCheck();
        return;
    }
    _html5RafId = requestAnimationFrame(_html5Tick);
}

export function _stopHtml5Ticker(): void {
    clearHtml5HiddenTimer();
    if (_html5RafId !== null) {
        cancelAnimationFrame(_html5RafId);
        _html5RafId = null;
    }
}

function _html5Tick(): void {
    if (!get(isPlaying) || get(activeBackend) !== 'html5') {
        _html5RafId = null;
        return;
    }
    if (get(isWindowHidden)) {
        _html5RafId = null;
        scheduleHtml5HiddenCheck();
        return;
    }
    const now = performance.now();
    const state = html5GetState();

    // Crossfade threshold check runs every frame for timing accuracy.
    const settings = get(appSettings);
    if (
        settings.crossfadeSeconds > 0 &&
        isFinite(state.duration) &&
        state.duration > settings.crossfadeSeconds + 1 &&
        !_hasCrossfaded
    ) {
        const threshold = state.duration - settings.crossfadeSeconds;
        if (state.position >= threshold) {
            _hasCrossfaded = true;
            _onHtml5CrossfadeThreshold?.();
        }
    }

    // Throttle Svelte store updates — avoids 60fps DOM/CSS rerenders.
    if (now - _html5LastStoreUpdate >= getStoreUpdateIntervalMs()) {
        _html5LastStoreUpdate = now;
        currentTime.set(state.position);
        if (Number.isFinite(state.duration) && state.duration > 0) duration.set(state.duration);
        pluginEvents.emit('timeUpdate', { currentTime: state.position, duration: state.duration });
        if (get(isPlaying)) _onPositionUpdate?.();
    }

    _html5RafId = requestAnimationFrame(_html5Tick);
}
