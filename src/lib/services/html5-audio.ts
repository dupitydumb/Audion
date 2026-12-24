// HTML5 / WebAudio backend — all browser-side audio logic lives here.
// player.ts interacts exclusively through the public interface below.

import { get } from 'svelte/store';
import { equalizer, type EqualizerState, type FilterType } from '$lib/stores/equalizer';
import { audioEffects, type AudioEffectsState } from '$lib/stores/audioEffects';
import { addToast } from '$lib/stores/toast';
import { appSettings } from '$lib/stores/settings';
import { isTauri } from '$lib/api/tauri';
import {
    detectIsIOS,
    isIOSSync,
    iosAudioPlayUrl,
    iosAudioPreloadNext,
    iosAudioClearNext,
    iosAudioPause,
    iosAudioResume,
    iosAudioStop,
    iosAudioSeek,
    iosAudioSetVolume,
    iosAudioGetState,
    type IosPreloadTrackMeta,
} from '$lib/services/ios-audio';

// =============================================================================
// PUBLIC INTERFACE
// =============================================================================

/** Callbacks player.ts registers once during init. */
export interface Html5Callbacks {
    onEnded: () => void;
    onError: (message: string) => void;
    onTimeUpdate: (position: number, duration: number) => void;
    onPlayStateChange: (isPlaying: boolean) => void;
    onBufferingChange?: (isBuffering: boolean) => void;
}

let html5PlaySeq = 0;
let iosAvPlayerActive = false;
let iosAvPlayerPlaying = false;
let stallWatchdogTimer: ReturnType<typeof setTimeout> | null = null;
const STALL_TIMEOUT_MS = 20000;
let hlsMseCleanup: (() => void) | null = null;
let hlsMseAudioElement: HTMLAudioElement | null = null;
let html5PannerNode: StereoPannerNode | null = null;

function applyHtml5AudioEffectsToElement(audio: HTMLAudioElement | null, fx: AudioEffectsState): void {
    if (!audio) return;
    try {
        audio.playbackRate = fx.speed;
        const anyAudio = audio as HTMLAudioElement & {
            preservesPitch?: boolean;
            mozPreservesPitch?: boolean;
            webkitPreservesPitch?: boolean;
        };
        if ('preservesPitch' in anyAudio) anyAudio.preservesPitch = fx.preservePitch;
        if ('mozPreservesPitch' in anyAudio) anyAudio.mozPreservesPitch = fx.preservePitch;
        if ('webkitPreservesPitch' in anyAudio) anyAudio.webkitPreservesPitch = fx.preservePitch;
    } catch { /* ignore unsupported browser props */ }
}

function applyHtml5AudioEffectsGraph(fx: AudioEffectsState): void {
    if (html5EqGainNode) {
        try {
            if (fx.monoDownmix) {
                html5EqGainNode.channelCount = 1;
                html5EqGainNode.channelCountMode = 'explicit';
                html5EqGainNode.channelInterpretation = 'speakers';
            } else {
                html5EqGainNode.channelCount = 2;
                html5EqGainNode.channelCountMode = 'max';
                html5EqGainNode.channelInterpretation = 'speakers';
            }
        } catch { /* ignore */ }
    }
    if (html5PannerNode && html5AudioContext) {
        try {
            html5PannerNode.pan.setValueAtTime(fx.balance, html5AudioContext.currentTime);
        } catch {
            html5PannerNode.pan.value = fx.balance;
        }
    }
}


function cleanupHlsMseSession(): void {
    if (hlsMseCleanup) {
        const fn = hlsMseCleanup;
        hlsMseCleanup = null;
        hlsMseAudioElement = null;
        try { fn(); } catch (_) { }
    }
}

function clearStallWatchdog(): void {
    if (stallWatchdogTimer) {
        clearTimeout(stallWatchdogTimer);
        stallWatchdogTimer = null;
    }
}

function armStallWatchdog(audio: HTMLAudioElement): void {
    clearStallWatchdog();
    stallWatchdogTimer = setTimeout(() => {
        stallWatchdogTimer = null;
        if (audio === html5Audio && !audio.paused && audio.getAttribute('src')) {
            console.warn('[Html5Audio] Stream stall watchdog timed out after 20s');
            registeredCallbacks?.onBufferingChange?.(false);
            registeredCallbacks?.onError('Stream stalled (connection timed out)');
        }
    }, STALL_TIMEOUT_MS);
}

export function html5SetCallbacks(callbacks: Html5Callbacks): void {
    registeredCallbacks = callbacks;
}

export async function html5Play(path: string, volume: number, startTime = 0, replayGainDb: number | null = null): Promise<void> {
    const seq = ++html5PlaySeq;
    html5ClearPreload();
    cleanupFadeout();
    cleanupHlsMseSession();
    activeTargetVolume = volume;
    let audio = getHtml5Audio();

    html5SetTrackReplayGain(replayGainDb);

    // Pause and reset before switching tracks
    audio?.pause();

    // Destroy any existing dash player before switching tracks
    if (dashPlayer) {
        try { dashPlayer.destroy(); } catch (_) { }
        dashPlayer = null;
    }

    const finalKind = classifyAudioPath(path);

    if (finalKind === 'stream' && isTauri() && (await detectIsIOS())) {
        if (seq !== html5PlaySeq) return;
        const resolvedPath = await resolvePlaylistUrl(path);
        if (seq !== html5PlaySeq) return;
        if (!resolvedPath) {
            throw new Error('Cannot play stream: resolved stream URL is empty');
        }
        if (html5Audio) {
            clearAudioElementSource(html5Audio);
        }
        iosAvPlayerActive = true;
        iosAvPlayerPlaying = true;
        await iosAudioPlayUrl(resolvedPath, volume, startTime, {
            onEnded: (autoAdvancedTrackId) => {
                iosAvPlayerPlaying = autoAdvancedTrackId != null;
                registeredCallbacks?.onEnded();
            },
            onError: (msg) => {
                iosAvPlayerPlaying = false;
                registeredCallbacks?.onError(msg);
            },
            onTimeUpdate: (pos, dur) => {
                registeredCallbacks?.onTimeUpdate(pos, dur);
            },
            onPlayStateChange: (playing) => {
                iosAvPlayerPlaying = playing;
                registeredCallbacks?.onPlayStateChange(playing);
            },
        });
        return;
    }

    if (iosAvPlayerActive) {
        iosAvPlayerActive = false;
        iosAvPlayerPlaying = false;
        iosAudioStop();
    }

    const isDash = finalKind === 'blob' && (await isDashManifest(path));
    if (seq !== html5PlaySeq) return;

    if (isDash) {
        audio = await prepareHtml5AudioForPath(audio, path);
        if (seq !== html5PlaySeq) return;
        audio.volume = volume;

        // startTime is forwarded to playWithDash so dash.js can seek to the
        // correct position before the first segment is requested, avoiding an
        // audible play-from-zero before the seek lands
        await playWithDash(path, audio, startTime);
    } else {
        // Resolve playlist-format URLs (.m3u, .pls, .m3u8) to direct stream URLs
        const { resolvedUrl: resolvedPath, hlsManifestText } = await resolvePlaylistInternal(path);
        if (seq !== html5PlaySeq) return;
        if (!resolvedPath) {
            throw new Error('Cannot play stream: resolved stream URL is empty');
        }

        if (hlsManifestText && !supportsNativeHls(audio) && typeof MediaSource !== 'undefined') {
            const playedViaMse = await playWithHlsMse(
                resolvedPath,
                hlsManifestText,
                audio,
                volume,
                startTime,
                seq,
            );
            if (seq !== html5PlaySeq) return;
            if (playedViaMse) return;
        }

        audio = await prepareHtml5AudioForPath(audio, resolvedPath);
        if (seq !== html5PlaySeq) return;

        const prevSrc = audio.getAttribute('src') || audio.src;
        if (prevSrc && prevSrc !== resolvedPath) {
            revokeRawBlobUrlIfTracked(prevSrc);
        }

        activeStreamSourceUrl = finalKind === 'stream' ? resolvedPath : null;
        hasAudibleStreamPlayback = false;

        audio.src = resolvedPath;
        audio.volume = volume;
        applyHtml5AudioEffectsToElement(audio, get(audioEffects));

        // Apply startTime safely once metadata is loaded (or immediately if already ready) (FE-15)
        if (startTime > 0) {
            applyStartTimeSafely(audio, startTime, seq);
        }

        // Wrap play in a handler to catch AbortError (common with rapid skipping) and CORS rejections on crossOrigin="anonymous" streams
        const attemptedCors = audio.crossOrigin === 'anonymous' && finalKind === 'stream';
        if (attemptedCors) {
            corsRetryInFlightSeq = seq;
        }
        try {
            await audio.play();
        } catch (err) {
            if (err instanceof DOMException && err.name === 'AbortError') {
                console.warn('[Html5Audio] Playback aborted (likely replaced by new track)', err);
            } else if (attemptedCors && seq === html5PlaySeq) {
                corsRetryInFlightSeq = null;
                console.warn('[Html5Audio] Stream play rejected with crossOrigin=anonymous; retrying direct playback without EQ:', err);
                const directAudio = switchStreamToDirectNoCors(audio, resolvedPath, volume, startTime);
                if (seq !== html5PlaySeq) return;
                try {
                    await directAudio.play();
                } catch (directErr) {
                    if (directErr instanceof DOMException && directErr.name === 'AbortError') {
                        console.warn('[Html5Audio] Direct retry aborted (likely replaced by new track)', directErr);
                    } else {
                        throw directErr;
                    }
                }
            } else {
                throw err;
            }
        } finally {
            if (corsRetryInFlightSeq === seq) {
                corsRetryInFlightSeq = null;
            }
        }
    }
}

export async function html5Preload(
    path: string,
    trackId: string | number | null = null,
    replayGainDb: number | null = null,
    iosMeta?: IosPreloadTrackMeta,
): Promise<void> {
    html5ClearPreload();

    if (typeof window === 'undefined') return;

    const finalKind = classifyAudioPath(path);

    if (finalKind === 'custom-scheme') {
        console.warn('[Html5Audio] Refusing to preload unresolved custom-scheme URL:', path);
        return;
    }

    if (isTauri() && (await detectIsIOS())) {
        // iOS streams play via native AVQueuePlayer (never WKWebView <audio> or blob: URLs)
        if (finalKind === 'stream' && typeof trackId === 'number' && !isNaN(trackId)) {
            const resolvedPath = await resolvePlaylistUrl(path);
            if (resolvedPath) {
                iosAudioPreloadNext(trackId, resolvedPath, iosMeta);
                return;
            }
        }
        iosAudioClearNext();
        return;
    }

    preloadPath = path;
    preloadTrackId = trackId;
    preloadReady = false;
    preloadReplayGainDb = replayGainDb;

    preloadAudio = new Audio();
    const preloadElement = preloadAudio;

    // Wire up events on the preload element
    preloadAudio.addEventListener('canplaythrough', () => {
        if (preloadPath === path) {
            console.log('[Html5Audio] Preload canplaythrough ready:', path);
            preloadReady = true;
            if (preloadTimeoutId) {
                clearTimeout(preloadTimeoutId);
                preloadTimeoutId = null;
            }
        }
    });

    preloadAudio.addEventListener('canplay', () => {
        if (preloadPath === path && !preloadReady) {
            canplayFallbackTimer = setTimeout(() => {
                if (preloadPath === path && preloadAudio && !preloadReady) {
                    console.log('[Html5Audio] Preload canplay fallback triggered. Marking ready.');
                    preloadReady = true;
                }
            }, 3000);
        }
    });

    preloadAudio.addEventListener('error', (e) => {
        const el = e.target as HTMLAudioElement | null;
        // Ignore stale errors from an element that has already been replaced.
        if (!el || preloadAudio !== el) return;

        const err = el.error;
        const attemptedUrl = el.currentSrc || el.src || path;
        const attemptedCors =
            el.crossOrigin === 'anonymous' && classifyAudioPath(attemptedUrl) === 'stream';

        if (attemptedCors) {
            // The host refused the CORS request (e.g. a YouTube CDN). Remember it
            // so playback skips the WebAudio graph, then retry the preload without CORS.
            console.warn(
                '[Html5Audio] Preload blocked by CORS; bypassing EQ for this stream:',
                attemptedUrl,
            );
            notifyCorsEqBypass(attemptedUrl);
            html5ClearPreload();
            void html5Preload(path, trackId, replayGainDb);
            return;
        }

        console.error('[Html5Audio] Preload error for:', path, 'code:', err?.code, 'message:', err?.message);
        html5ClearPreload();
    });

    if (finalKind === 'blob' && (await isDashManifest(path))) {
        isPreloadDash = true;
        try {
            const mpdText = await fetch(path).then(r => r.text());
            const bytes = new TextEncoder().encode(mpdText);
            const binary = Array.from(bytes, b => String.fromCharCode(b)).join('');
            const dataUrl = 'data:application/dash+xml;base64,' + btoa(binary);

            const dashjs = await getDashPlayer();
            preloadDashPlayer = dashjs.MediaPlayer().create();
            preloadDashPlayer.initialize(preloadAudio, dataUrl, false);
        } catch (e) {
            console.error('[Html5Audio] Failed to preload DASH stream:', e);
            html5ClearPreload();
        }
    } else {
        isPreloadDash = false;
        const { resolvedUrl: resolvedPath, hlsManifestText } = await resolvePlaylistInternal(path);
        if (!resolvedPath || !preloadAudio) {
            html5ClearPreload();
            return;
        }
        if (hlsManifestText && !supportsNativeHls(preloadAudio)) {
            html5ClearPreload();
            return;
        }
        // Only set crossOrigin when WebAudio EQ/graph will attach, so non-CORS streams still play/preload
        const eqEnabled = get(equalizer).enabled;
        const needsGraph = (eqEnabled && canUseHtml5EqForPath(resolvedPath)) || replayGainNeedsGraph(resolvedPath);
        if (needsGraph) {
            preloadAudio.crossOrigin = 'anonymous';
        } else {
            preloadAudio.removeAttribute('crossorigin');
        }
        preloadAudio.src = resolvedPath;
        preloadAudio.load();
    }

    // The error handler may have replaced this preload synchronously
    // (CORS retry); the replacement owns the timeout/state now.
    if (preloadAudio !== preloadElement) return;

    preloadTimeoutId = setTimeout(() => {
        if (preloadPath === path && preloadAudio) {
            if (preloadAudio.readyState >= 2) {
                console.log('[Html5Audio] Preload timeout reached, readyState is >= HAVE_CURRENT_DATA. Marking ready.');
                preloadReady = true;
            } else {
                console.warn('[Html5Audio] Preload timed out without buffer. Clearing preload.');
                html5ClearPreload();
            }
        }
    }, 10000);
}

export async function html5SwapPreload(trackId: string | number | null, volume: number): Promise<boolean> {
    if (isTauri() && (await detectIsIOS())) {
        html5ClearPreload();
        return false;
    }
    if (iosAvPlayerActive) {
        iosAvPlayerActive = false;
        iosAvPlayerPlaying = false;
        iosAudioStop();
    }
    if (!preloadReady || !preloadAudio || preloadTrackId === null || String(preloadTrackId) !== String(trackId)) {
        console.log('[Html5Audio] Swap called but preload is not ready/matching trackId. preloadTrackId:', preloadTrackId, 'requested:', trackId);
        return false;
    }

    const prevAudio = html5Audio;
    html5Audio = null;
    cleanupHlsMseSession();
    if (prevAudio) {
        clearAudioElementSource(prevAudio);
    }
    if (dashPlayer) {
        try { dashPlayer.destroy(); } catch (_) {}
        dashPlayer = null;
    }

    const nextPath = preloadPath;
    html5Audio = preloadAudio;
    dashPlayer = preloadDashPlayer;

    html5SetTrackReplayGain(preloadReplayGainDb);

    preloadAudio = null;
    preloadDashPlayer = null;
    preloadPath = null;
    preloadReady = false;
    preloadReplayGainDb = null;
    if (preloadTimeoutId) {
        clearTimeout(preloadTimeoutId);
        preloadTimeoutId = null;
    }
    if (canplayFallbackTimer) {
        clearTimeout(canplayFallbackTimer);
        canplayFallbackTimer = null;
    }

    setupHtml5AudioListeners(html5Audio);
    html5Audio.volume = volume;

    const eqEnabled = get(equalizer).enabled;
    const canUseEq = nextPath ? canUseHtml5EqForPath(nextPath) : false;
    const useGraph = (eqEnabled && canUseEq) || (nextPath ? replayGainNeedsGraph(nextPath) : false);

    if (useGraph && await ensureHtml5AudioContextRunning()) {
        ensureHtml5EqGraph(html5Audio);
    } else {
        if (html5AudioSourceNode) {
            cleanupHtml5EqGraph();
        }
    }

    try {
        if (isPreloadDash && dashPlayer) {
            dashPlayer.play();
        } else {
            await html5Audio.play();
        }
        console.log('[Html5Audio] Preloaded track swapped and started playing:', nextPath);
        registeredCallbacks?.onPlayStateChange(true);
        return true;
    } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') {
            console.warn('[Html5Audio] Swap play aborted', err);
        } else {
            console.error('[Html5Audio] Swap play failed:', err);
            registeredCallbacks?.onError(err instanceof Error ? err.message : String(err));
        }
        return false;
    }
}

export function html5ClearPreload(): void {
    if (preloadTimeoutId) {
        clearTimeout(preloadTimeoutId);
        preloadTimeoutId = null;
    }
    if (canplayFallbackTimer) {
        clearTimeout(canplayFallbackTimer);
        canplayFallbackTimer = null;
    }
    if (preloadAudio) {
        clearAudioElementSource(preloadAudio);
        preloadAudio = null;
    }
    if (preloadDashPlayer) {
        try { preloadDashPlayer.destroy(); } catch (_) {}
        preloadDashPlayer = null;
    }
    preloadPath = null;
    preloadTrackId = null;
    preloadReady = false;
    preloadReplayGainDb = null;
    isPreloadDash = false;
}

export function cleanupFadeout(): void {
    if (fadeoutTimer) {
        clearTimeout(fadeoutTimer);
        fadeoutTimer = null;
    }
    if (crossfadeRampTimer) {
        clearInterval(crossfadeRampTimer);
        crossfadeRampTimer = null;
    }
    crossfadeProgress = 1;
    if (fadeoutAudio) {
        try {
            clearAudioElementSource(fadeoutAudio);
        } catch (_) {}
        fadeoutAudio = null;
    }
    if (fadeoutDashPlayer) {
        try { fadeoutDashPlayer.destroy(); } catch (_) {}
        fadeoutDashPlayer = null;
    }
    if (fadeoutSourceNode) {
        try { fadeoutSourceNode.disconnect(); } catch (_) {}
        fadeoutSourceNode = null;
    }
}

export async function html5StartCrossfade(trackId: string | number | null, targetVolume: number, durationSecs: number): Promise<boolean> {
    if (!preloadReady || !preloadAudio || preloadTrackId === null || String(preloadTrackId) !== String(trackId)) {
        console.log('[Html5Audio] Crossfade requested but preload is not ready/matching trackId. preloadTrackId:', preloadTrackId, 'requested:', trackId);
        return false;
    }

    console.log(`[Html5Audio] Starting crossfade transition: ${durationSecs}s`);

    // Clean up any existing fadeout first
    cleanupFadeout();
    cleanupHlsMseSession();

    // Snapshot preload candidate before touching the currently playing element (FE-04)
    const candidateAudio = preloadAudio;
    const candidateDash = preloadDashPlayer;
    const wasPreloadDash = isPreloadDash;
    const nextPath = preloadPath;
    const nextReplayGainDb = preloadReplayGainDb;

    // Clear preload slots
    preloadAudio = null;
    preloadDashPlayer = null;
    preloadPath = null;
    preloadTrackId = null;
    preloadReady = false;
    preloadReplayGainDb = null;
    isPreloadDash = false;

    if (preloadTimeoutId) {
        clearTimeout(preloadTimeoutId);
        preloadTimeoutId = null;
    }
    if (canplayFallbackTimer) {
        clearTimeout(canplayFallbackTimer);
        canplayFallbackTimer = null;
    }

    candidateAudio.volume = 0;

    // 1. Start play on candidate FIRST so failures never destroy the outgoing playing track (FE-04)
    try {
        if (wasPreloadDash && candidateDash) {
            candidateDash.play();
        } else {
            await candidateAudio.play();
        }
    } catch (err) {
        console.error('[Html5Audio] Crossfade start play failed:', err);
        try { clearAudioElementSource(candidateAudio); } catch (_) {}
        if (candidateDash) {
            try { candidateDash.destroy(); } catch (_) {}
        }
        return false;
    }

    // 2. Move current primary audio to fadeout and promote candidate
    fadeoutAudio = html5Audio;
    fadeoutDashPlayer = dashPlayer;
    fadeoutSourceNode = html5AudioSourceNode;
    html5AudioSourceNode = null;
    html5AudioSourceElement = null;

    html5Audio = candidateAudio;
    dashPlayer = candidateDash;
    html5SetTrackReplayGain(nextReplayGainDb);

    // Set up listeners on the new primary audio element
    setupHtml5AudioListeners(html5Audio);

    // Initial volumes for transition
    activeTargetVolume = targetVolume;
    const startVolume = fadeoutAudio ? fadeoutAudio.volume : targetVolume;

    // 3. Connect new audio to WebAudio graph ONLY if AudioContext is running (FE-03)
    const eqEnabled = get(equalizer).enabled;
    const canUseEq = nextPath ? canUseHtml5EqForPath(nextPath) : false;
    const useGraph = (eqEnabled && canUseEq) || (nextPath ? replayGainNeedsGraph(nextPath) : false);

    if (useGraph && await ensureHtml5AudioContextRunning()) {
        ensureHtml5EqGraph(html5Audio);
    }

    // 5. Volume ramping loop in Javascript (reads live activeTargetVolume so slider changes aren't clobbered)
    const startTime = performance.now();
    const durationMs = durationSecs * 1000;
    const intervalMs = 30;
    crossfadeProgress = 0;

    // Initialize automix bass filters for crossfade if enabled
    if (automixEnabled && durationSecs > 0) {
        await setupAutomixCrossfade(fadeoutAudio, html5Audio);
    }

    crossfadeRampTimer = setInterval(() => {
        const elapsed = performance.now() - startTime;
        const progress = Math.min(elapsed / durationMs, 1.0);
        crossfadeProgress = progress;

        if (fadeoutAudio) {
            fadeoutAudio.volume = startVolume * Math.cos(progress * Math.PI * 0.5);
        }

        if (html5Audio) {
            html5Audio.volume = activeTargetVolume * Math.sin(progress * Math.PI * 0.5);
        }

        // Update automix bass levels during crossfade
        if (automixEnabled && automixFadeoutFilter && automixFadeinFilter) {
            const intensity = automixIntensity / 100;
            // Fade out bass on outgoing, fade in bass on incoming
            automixFadeoutFilter.gain.value = -24 * progress * intensity; // -24dB max bass cut
            automixFadeinFilter.gain.value = -24 * (1 - progress) * intensity; // -24dB max bass cut, fading to 0
        }

        if (progress >= 1.0) {
            clearInterval(crossfadeRampTimer);
            crossfadeRampTimer = null;
        }
    }, intervalMs);

    // 6. Schedule cleanup at end of crossfade
    fadeoutTimer = setTimeout(() => {
        cleanupFadeout();
        cleanupAutomix();
        console.log('[Html5Audio] Crossfade transition finished cleanly.');
    }, durationMs);

    return true;
}

export function html5Pause(): void {
    cleanupFadeout();
    if (iosAvPlayerActive) {
        iosAvPlayerPlaying = false;
        iosAudioPause();
        return;
    }
    getHtml5Audio().pause();
}

export async function html5Resume(): Promise<void> {
    if (iosAvPlayerActive) {
        iosAvPlayerPlaying = true;
        iosAudioResume();
        return;
    }
    await resumeHtml5AudioContext();
    await getHtml5Audio().play();
}

export function html5Stop(): void {
    html5ClearPreload();
    cleanupFadeout();
    cleanupHlsMseSession();
    if (iosAvPlayerActive) {
        iosAvPlayerActive = false;
        iosAvPlayerPlaying = false;
        iosAudioStop();
    }
    if (!html5Audio) return; // Don't create the element just to stop it
    clearAudioElementSource(html5Audio);

    if (dashPlayer) {
        try { dashPlayer.destroy(); } catch (_) { }
        dashPlayer = null;
    }
}

/** position is a ratio 0-1 */
export function html5Seek(positionRatio: number): void {
    if (!Number.isFinite(positionRatio)) return;
    const clampedRatio = Math.max(0, Math.min(1, positionRatio));
    if (iosAvPlayerActive) {
        const st = iosAudioGetState();
        if (Number.isFinite(st.duration) && st.duration > 0) {
            iosAudioSeek(clampedRatio * st.duration);
        }
        return;
    }
    const audio = getHtml5Audio();
    if (Number.isFinite(audio.duration) && audio.duration > 0) {
        audio.currentTime = clampedRatio * audio.duration;
    }
}

/** volume is already converted (logarithmic), not the raw slider value */
export function html5SetVolume(audioVolume: number): void {
    if (!Number.isFinite(audioVolume)) return;
    const clamped = Math.max(0, Math.min(1, audioVolume));
    activeTargetVolume = clamped;
    if (iosAvPlayerActive) {
        iosAudioSetVolume(clamped);
        return;
    }
    if (!html5Audio) return; // Don't create the element just to set volume (mirrors old guard)
    const nextVol = crossfadeRampTimer ? clamped * crossfadeProgress : clamped;
    html5Audio.volume = Math.max(0, Math.min(1, nextVol));
}

export function html5SetEq(state: EqualizerState): void {
    applyHtml5EqState(state);
}

/** enable/disable replay gain application for the html5 backend */
export function html5SetReplayGainEnabled(enabled: boolean): void {
    html5ReplayGainEnabled = enabled;
    applyHtml5ReplayGain();
}

/**
 * set the replay gain (dB) for the currently playing HTML5 track
 * pass null when no prescanned value is available (gain is then unity)
 */
export function html5SetTrackReplayGain(replayGainDb: number | null): void {
    currentReplayGainDb = replayGainDb;
    applyHtml5ReplayGain();
}

export function isIosAvPlayerActive(): boolean {
    return iosAvPlayerActive;
}

/** enable or disable automix on the HTML5 backend */
export function html5SetAutomix(enabled: boolean): void {
    automixEnabled = enabled;
    console.log(`[Html5Audio] Automix ${enabled ? 'enabled' : 'disabled'}`);
}

/** set automix intensity (0-100%) on the HTML5 backend */
export function html5SetAutomixIntensity(intensity: number): void {
    automixIntensity = Math.max(0, Math.min(100, intensity));
    console.log(`[Html5Audio] Automix intensity set to ${automixIntensity}%`);
}

export function html5GetState(): { position: number; duration: number; isPlaying: boolean } {
    if (iosAvPlayerActive) {
        const st = iosAudioGetState();
        return {
            position: st.position,
            duration: st.duration,
            isPlaying: iosAvPlayerPlaying,
        };
    }
    const audio = html5Audio;
    if (!audio) return { position: 0, duration: 0, isPlaying: false };
    return {
        position: Number.isFinite(audio.currentTime) ? audio.currentTime : 0,
        duration: Number.isFinite(audio.duration) && audio.duration > 0 ? audio.duration : 0,
        isPlaying: !audio.paused && !audio.ended,
    };
}

export function html5Cleanup(): void {
    cleanupFadeout();
    cleanupHlsMseSession();
    if (iosAvPlayerActive) {
        iosAvPlayerActive = false;
        iosAvPlayerPlaying = false;
        iosAudioStop();
    }
    const prevAudio = html5Audio;
    html5Audio = null;
    cleanupHlsMseSession();
    if (prevAudio) {
        clearAudioElementSource(prevAudio);
    }
    if (dashPlayer) {
        try { dashPlayer.destroy(); } catch (_) { }
        dashPlayer = null;
    }
    cleanupHtml5EqGraph();
    html5ClearPreload();
}

// =============================================================================
// PRIVATE STATE
// =============================================================================

let registeredCallbacks: Html5Callbacks | null = null;

// HTML5 Audio element (lazily created)
let html5Audio: HTMLAudioElement | null = null;

// HTML5 WebAudio graph for EQ processing
let html5AudioContext: AudioContext | null = null;
let html5AudioSourceNode: MediaElementAudioSourceNode | null = null;
let html5AudioSourceElement: HTMLAudioElement | null = null; // which element the source node was built from
let html5EqFilters: BiquadFilterNode[] = [];
let html5EqGainNode: GainNode | null = null;
let html5ReplayGainNode: GainNode | null = null;
let html5AnalyserNode: AnalyserNode | null = null;
let lastEqBypassWarningHost: string | null = null;
const corsBypassedHosts = new Set<string>();
let activeStreamSourceUrl: string | null = null;
let hasAudibleStreamPlayback = false;
let corsRetryInFlightSeq: number | null = null;

// replay gain state
let html5ReplayGainEnabled = true;
let currentReplayGainDb: number | null = null;
let preloadReplayGainDb: number | null = null;

// dash.js player instance for Hi-Res DASH/MPD streaming
let dashPlayer: any | null = null;

// Raw-audio blob URLs that must NOT go through dash.js (e.g. subsonic proxy blobs, YouTube audio streams)
const rawAudioBlobUrls = new Set<string>();

/** Register a blob URL as raw audio (not a DASH manifest) so html5Play skips dash.js. */
export function html5RegisterRawBlobUrl(url: string): void {
    rawAudioBlobUrls.add(url);
}

function revokeRawBlobUrlIfTracked(url: string | null | undefined): void {
    if (!url || !url.startsWith('blob:') || !rawAudioBlobUrls.has(url)) return;
    rawAudioBlobUrls.delete(url);
    try {
        URL.revokeObjectURL(url);
    } catch {
        // ignore
    }
}

/**
 * Check whether a blob URL points to a DASH manifest (application/dash+xml / <MPD)
 * vs raw audio (audio/mp4, audio/webm, audio/flac, etc.)
 */
async function isDashManifest(blobUrl: string): Promise<boolean> {
    if (rawAudioBlobUrls.has(blobUrl)) return false;
    try {
        const res = await fetch(blobUrl);
        const ct = (res.headers.get('content-type') || '').toLowerCase();
        if (ct.startsWith('audio/') || ct.startsWith('video/')) {
            rawAudioBlobUrls.add(blobUrl);
            return false;
        }
        if (ct.includes('dash+xml')) {
            return true;
        }
        const blob = await res.blob();
        const header = await blob.slice(0, 512).text();
        if (header.includes('<MPD') || header.includes('<mpd')) {
            return true;
        }
        rawAudioBlobUrls.add(blobUrl);
        return false;
    } catch {
        return false;
    }
}

/**
 * Returns the AnalyserNode tapped from the EQ graph output.
 * null when the graph hasn't been built yet (e.g. native backend, or no track loaded).
 * The visualizer checks isPlaying and polls this on each animation frame.
 */
export function getHtml5Analyser(): AnalyserNode | null {
    return html5AnalyserNode;
}

// Preload state for gapless streaming
let preloadAudio: HTMLAudioElement | null = null;
let preloadPath: string | null = null;
let preloadTrackId: string | number | null = null;
let preloadReady = false;
let preloadTimeoutId: any = null;
let canplayFallbackTimer: any = null;
let isPreloadDash = false;
let preloadDashPlayer: any = null;

// Fadeout state for crossfade
let fadeoutAudio: HTMLAudioElement | null = null;
let fadeoutDashPlayer: any | null = null;
let fadeoutSourceNode: MediaElementAudioSourceNode | null = null;
let fadeoutTimer: any = null;
let crossfadeRampTimer: any = null;
let activeTargetVolume = 1;
let crossfadeProgress = 1;

// Automix state
let automixEnabled = false;
let automixIntensity = 50; // 0-100%
let automixFadeoutFilter: BiquadFilterNode | null = null;
let automixFadeinFilter: BiquadFilterNode | null = null;
let automixFadeoutAudioContext: AudioContext | null = null;
let automixFadeinAudioContext: AudioContext | null = null;

// =============================================================================
// INTERNAL: AUDIO PATH CLASSIFICATION
// =============================================================================

type AudioPathKind = 'local' | 'stream' | 'blob' | 'custom-scheme';

function classifyAudioPath(path: string): AudioPathKind {
    if (path.startsWith('blob:')) return 'blob';
    if (path.startsWith('http://') || path.startsWith('https://')) return 'stream';
    if (path.startsWith('file://') || path.startsWith('asset://') || path.startsWith('tauri://')) return 'local';
    if (path.includes('://')) return 'custom-scheme';
    return 'local';
}

// =============================================================================
// INTERNAL: DASH.JS
// =============================================================================

async function getDashPlayer(): Promise<any> {
    if (typeof window === 'undefined') throw new Error('No window');

    const dashjs = await import('dashjs');
    return dashjs;
}

async function playWithDash(blobUrl: string, audioElement: HTMLAudioElement, startTime = 0): Promise<void> {
    if (dashPlayer) {
        try { dashPlayer.destroy(); } catch (_) { }
        dashPlayer = null;
    }

    const mpdText = await fetch(blobUrl).then(r => r.text());
    URL.revokeObjectURL(blobUrl);

    const bytes = new TextEncoder().encode(mpdText);
    const binary = Array.from(bytes, b => String.fromCharCode(b)).join('');
    const dataUrl = 'data:application/dash+xml;base64,' + btoa(binary);

    const dashjs = await getDashPlayer();
    dashPlayer = dashjs.MediaPlayer().create();

    // provide the start position before initialize() so dash.js requests the
    // correct segment from the outset, rather than fetching from 0 and seeking
    if (startTime > 0) {
        dashPlayer.updateSettings({ streaming: { defaultStartTime: startTime } });
    }

    dashPlayer.initialize(audioElement, dataUrl, true);

    dashPlayer.on(dashjs.MediaPlayer.events.ERROR, (e: any) => {
        console.error('[Html5Audio] dash.js error:', e);
        registeredCallbacks?.onBufferingChange?.(false);
        registeredCallbacks?.onError(e.error?.message || 'DASH playback error');
    });
}

// =============================================================================
// INTERNAL: AUDIO ELEMENT LIFECYCLE
// =============================================================================

function getHtml5Audio(): HTMLAudioElement {
    if (!html5Audio && typeof window !== 'undefined') {
        html5Audio = new Audio();
        html5Audio.disableRemotePlayback = true; // prevent WebView2 from registering a duplicate SMTC entry
        setupHtml5AudioListeners(html5Audio);
    }
    return html5Audio!;
}

function cleanupHtml5EqGraph(): void {
    if (html5AudioSourceNode) {
        try { html5AudioSourceNode.disconnect(); } catch (_) { }
        html5AudioSourceNode = null;
    }
    html5AudioSourceElement = null;
    html5EqFilters.forEach((filter) => {
        try { filter.disconnect(); } catch (_) { }
    });
    html5EqFilters = [];
    if (html5EqGainNode) {
        try { html5EqGainNode.disconnect(); } catch (_) { }
        html5EqGainNode = null;
    }
    if (html5AnalyserNode) {
        try { html5AnalyserNode.disconnect(); } catch (_) { }
        html5AnalyserNode = null;
    }
    if (html5AudioContext) {
        html5AudioContext.close().catch(() => { });
        html5AudioContext = null;
    }
}

/** Pause and detach media source without triggering an empty-src MEDIA_ELEMENT_ERROR. */
function clearAudioElementSource(audio: HTMLAudioElement): void {
    clearStallWatchdog();
    if (audio === hlsMseAudioElement) {
        cleanupHlsMseSession();
    }
    const prevSrc = audio.getAttribute('src') || audio.src;
    audio.pause();
    audio.removeAttribute('src');
    audio.load();
    revokeRawBlobUrlIfTracked(prevSrc);
}

function recreateHtml5AudioElement(): HTMLAudioElement {
    const prevAudio = html5Audio;
    html5Audio = null;
    cleanupHlsMseSession();
    if (prevAudio) {
        clearAudioElementSource(prevAudio);
    }

    cleanupHtml5EqGraph();

    html5Audio = new Audio();
    html5Audio.disableRemotePlayback = true; // prevent WebView2 from registering a duplicate SMTC entry
    setupHtml5AudioListeners(html5Audio);
    return html5Audio;
}

function setupHtml5AudioListeners(audio: HTMLAudioElement): void {
    audio.addEventListener('ended', () => {
        if (audio !== html5Audio) return;
        if (!audio.getAttribute('src') && !audio.src) return;
        clearStallWatchdog();
        registeredCallbacks?.onBufferingChange?.(false);
        registeredCallbacks?.onEnded();
    });

    audio.addEventListener('error', () => {
        if (audio !== html5Audio) return;
        clearStallWatchdog();
        // Ignore spurious error events fired when source was intentionally detached.
        if (!audio.getAttribute('src')) return;
        if (corsRetryInFlightSeq === html5PlaySeq && audio.crossOrigin === 'anonymous') {
            return;
        }
        const streamUrl = activeStreamSourceUrl;
        if (
            audio.crossOrigin === 'anonymous' &&
            streamUrl &&
            !hasAudibleStreamPlayback &&
            classifyAudioPath(streamUrl) === 'stream'
        ) {
            const seqAtErr = html5PlaySeq;
            const volAtErr = audio.volume;
            const posAtErr = audio.currentTime || 0;
            console.warn('[Html5Audio] Stream errored with crossOrigin=anonymous; retrying direct playback without EQ:', streamUrl);
            const directAudio = switchStreamToDirectNoCors(audio, streamUrl, volAtErr, posAtErr);
            directAudio.play().catch((retryErr) => {
                if (seqAtErr !== html5PlaySeq) return;
                if (retryErr instanceof DOMException && retryErr.name === 'AbortError') return;
                registeredCallbacks?.onBufferingChange?.(false);
                registeredCallbacks?.onError(retryErr?.message || audio.error?.message || 'Playback error');
            });
            return;
        }
        console.error('[Html5Audio] Audio error:', audio.error);
        registeredCallbacks?.onBufferingChange?.(false);
        registeredCallbacks?.onError(audio.error?.message || 'Unknown error');
    });

    audio.addEventListener('play', () => {
        if (audio !== html5Audio) return;
        registeredCallbacks?.onPlayStateChange(true);
    });

    audio.addEventListener('playing', () => {
        if (audio !== html5Audio) return;
        hasAudibleStreamPlayback = true;
        clearStallWatchdog();
        registeredCallbacks?.onBufferingChange?.(false);
    });

    audio.addEventListener('canplay', () => {
        if (audio !== html5Audio) return;
        clearStallWatchdog();
        registeredCallbacks?.onBufferingChange?.(false);
    });

    audio.addEventListener('waiting', () => {
        if (audio !== html5Audio || audio.paused) return;
        armStallWatchdog(audio);
        registeredCallbacks?.onBufferingChange?.(true);
    });

    audio.addEventListener('stalled', () => {
        if (audio !== html5Audio || audio.paused) return;
        armStallWatchdog(audio);
        registeredCallbacks?.onBufferingChange?.(true);
    });

    audio.addEventListener('pause', () => {
        if (audio !== html5Audio || audio.ended) return;
        clearStallWatchdog();
        registeredCallbacks?.onBufferingChange?.(false);
        registeredCallbacks?.onPlayStateChange(false);
    });

    // Push duration as soon as the browser parses it — poller alone would lag up to 50ms
    const handleDuration = () => {
        if (audio !== html5Audio) return;
        if (audio.duration && !isNaN(audio.duration) && isFinite(audio.duration)) {
            registeredCallbacks?.onTimeUpdate(audio.currentTime, audio.duration);
        }
    };

    audio.addEventListener('durationchange', handleDuration);
    audio.addEventListener('loadedmetadata', handleDuration);
}

// =============================================================================
// INTERNAL: EQ GRAPH
// =============================================================================

function getStreamHost(path: string): string | null {
    try {
        return new URL(path).host || null;
    } catch {
        return null;
    }
}

// Hosts that never send CORS headers on media responses. A crossOrigin request
// fails before playback starts, so EQ/replay-gain must be bypassed up front
// instead of attempting the graph once per CDN node.
const KNOWN_CORS_HOSTILE_SUFFIXES = ['googlevideo.com'];

function isKnownCorsHostileHost(host: string | null): boolean {
    if (!host) return false;
    const lower = host.toLowerCase();
    return KNOWN_CORS_HOSTILE_SUFFIXES.some(
        (suffix) => lower === suffix || lower.endsWith(`.${suffix}`),
    );
}

function notifyCorsEqBypass(path: string): void {
    const host = getStreamHost(path);
    const warningKey = isKnownCorsHostileHost(host) ? 'known-cors-hostile-host' : host;
    if (host) {
        corsBypassedHosts.add(host);
    }
    if (warningKey) {
        if (lastEqBypassWarningHost === warningKey) return;
        lastEqBypassWarningHost = warningKey;
    }
    addToast('EQ is bypassed for this stream due to CORS restrictions', 'warning');
}

function switchStreamToDirectNoCors(
    audio: HTMLAudioElement,
    resolvedPath: string,
    volume: number,
    startTime: number,
): HTMLAudioElement {
    notifyCorsEqBypass(resolvedPath);
    const directAudio = html5AudioSourceNode ? recreateHtml5AudioElement() : audio;
    directAudio.removeAttribute('crossorigin');
    if (directAudio !== audio) {
        directAudio.src = resolvedPath;
    } else {
        // Re-assign src after removing crossOrigin so Chromium clears tainted/CORS state
        directAudio.src = '';
        directAudio.src = resolvedPath;
    }
    directAudio.volume = volume;
    if (startTime > 0) {
        applyStartTimeSafely(directAudio, startTime, html5PlaySeq);
    }
    return directAudio;
}

function applyStartTimeSafely(audio: HTMLAudioElement, startTime: number, seq: number): void {
    if (!Number.isFinite(startTime) || startTime <= 0) return;
    if (audio.readyState >= 1) {
        audio.currentTime = startTime;
        return;
    }
    const onLoadedMetadata = () => {
        if (seq !== html5PlaySeq) return;
        try {
            audio.currentTime = startTime;
        } catch (_) {}
    };
    audio.addEventListener('loadedmetadata', onLoadedMetadata, { once: true });
}

function canUseHtml5EqForPath(path: string): boolean {
    if (typeof window === 'undefined') return false;

    const kind = classifyAudioPath(path);
    if (kind === 'local' || kind === 'blob') return true;
    if (kind !== 'stream') return true;

    const host = getStreamHost(path);
    if (host && (corsBypassedHosts.has(host) || isKnownCorsHostileHost(host))) return false;

    return true;
}

// scope replay gain only graph usage to local files and blob/DASH sources. streams still get replay gain when EQ is independently on
function replayGainNeedsGraph(path: string): boolean {
    if (!html5ReplayGainEnabled) return false;
    const kind = classifyAudioPath(path);
    return kind === 'local' || kind === 'blob';
}

async function ensureHtml5AudioContextRunning(): Promise<boolean> {
    if (typeof window === 'undefined') return false;
    if (!html5AudioContext) {
        const AudioContextCtor = (window as any).AudioContext || (window as any).webkitAudioContext;
        if (!AudioContextCtor) {
            console.warn('[Html5Audio] WebAudio AudioContext is not available');
            return false;
        }
        html5AudioContext = new AudioContextCtor();
    }
    const ctx = html5AudioContext;
    if (!ctx) return false;
    if (ctx.state === 'suspended') {
        await Promise.race([
            resumeHtml5AudioContext(),
            new Promise<void>((resolve) => setTimeout(resolve, 250)),
        ]);
    }
    return ctx.state === 'running';
}

async function prepareHtml5AudioForPath(audio: HTMLAudioElement, path: string): Promise<HTMLAudioElement> {
    const eqEnabled = get(equalizer).enabled;
    const canUseEq = canUseHtml5EqForPath(path);
    const wantsGraph = (eqEnabled && canUseEq) || replayGainNeedsGraph(path);
    const useGraph = wantsGraph ? await ensureHtml5AudioContextRunning() : false;

    // Only set crossOrigin and bind WebAudio when AudioContext is actually running;
    // routing an element into a suspended AudioContext (e.g. async fallback without gesture) mutes audio completely.
    if (useGraph) {
        audio.crossOrigin = 'anonymous';
        ensureHtml5EqGraph(audio);
        await resumeHtml5AudioContext();
        return audio;
    } else {
        audio.removeAttribute('crossorigin');
    }

    // If this element is already attached to a WebAudio source node, it will stay routed
    // through that graph. Recreate the element to restore direct output when EQ must be bypassed.
    if (html5AudioSourceNode) {
        const next = recreateHtml5AudioElement();
        next.volume = audio.volume;
        audio = next;
    }

    if (eqEnabled && !canUseEq && classifyAudioPath(path) === 'stream') {
        notifyCorsEqBypass(path);
    }

    return audio;
}

function ensureHtml5EqGraph(audio: HTMLAudioElement): void {
    if (typeof window === 'undefined') return;
    if (isIOSSync() && !get(equalizer).enabled && !html5ReplayGainEnabled) return;

    // If the graph was built for a different element (e.g. native→html5 backend switch),
    // tear down the source node so it gets rebuilt for the current element below.
    // The AudioContext, filters, and gain node are kept alive — closing and reopening
    // a context requires a new user gesture on some browsers/WebViews.
    if (html5AudioSourceNode && html5AudioSourceElement !== audio) {
        try { html5AudioSourceNode.disconnect(); } catch (_) { }
        html5AudioSourceNode = null;
        html5AudioSourceElement = null;
    }

    const bandCount = get(equalizer).bands.length;
    const graphIsCurrent = html5AudioSourceNode && html5EqGainNode
        && html5ReplayGainNode && html5EqFilters.length === bandCount;
    if (graphIsCurrent) return;

    try {
        if (!html5AudioContext) {
            const AudioContextCtor = (window as any).AudioContext || (window as any).webkitAudioContext;
            if (!AudioContextCtor) {
                console.warn('[Html5Audio] WebAudio AudioContext is not available');
                return;
            }
            html5AudioContext = new AudioContextCtor();
        }
        const ctx = html5AudioContext;
        if (!ctx) return;

        if (!html5AudioSourceNode || html5AudioSourceElement !== audio) {
            // Disconnect old node if it was for a different element
            if (html5AudioSourceNode && html5AudioSourceElement !== audio) {
                try { html5AudioSourceNode.disconnect(); } catch (_) {}
                html5AudioSourceNode = null;
            }
            html5AudioSourceNode = ctx.createMediaElementSource(audio);
            html5AudioSourceElement = audio;
        }

        if (!html5EqGainNode) {
            html5EqGainNode = ctx.createGain();
            html5EqGainNode.gain.value = 1;
        }

        if (!html5ReplayGainNode) {
            html5ReplayGainNode = ctx.createGain();
            html5ReplayGainNode.gain.value = 1;
        }

        rebuildHtml5FilterChain(ctx, bandCount);

        try { html5AudioSourceNode.disconnect(); } catch (_) { }
        html5EqFilters.forEach((filter) => {
            try { filter.disconnect(); } catch (_) { }
        });
        try { html5ReplayGainNode.disconnect(); } catch (_) { }
        try { html5EqGainNode.disconnect(); } catch (_) { }

        if (html5EqFilters.length > 0) {
            html5AudioSourceNode.connect(html5EqFilters[0]);
            for (let i = 0; i < html5EqFilters.length - 1; i++) {
                html5EqFilters[i].connect(html5EqFilters[i + 1]);
            }
            html5EqFilters[html5EqFilters.length - 1].connect(html5ReplayGainNode);
        } else {
            // no bands at all => route straight through
            html5AudioSourceNode.connect(html5ReplayGainNode);
        }
        html5ReplayGainNode.connect(html5EqGainNode);

        // Stereo panner sits after EQ gain (supports L/R balance & mono downmix)
        if (typeof ctx.createStereoPanner === 'function') {
            if (!html5PannerNode || html5PannerNode.context !== ctx) {
                html5PannerNode = ctx.createStereoPanner();
            }
            try { html5PannerNode.disconnect(); } catch (_) { }
        } else {
            html5PannerNode = null;
        }

        // Analyser sits before destination — tap full-chain signal
        if (!html5AnalyserNode || html5AnalyserNode.context !== ctx) {
            html5AnalyserNode = ctx.createAnalyser();
            html5AnalyserNode.fftSize = 256;
            html5AnalyserNode.smoothingTimeConstant = 0.8;
        }
        if (html5PannerNode) {
            html5EqGainNode.connect(html5PannerNode);
            html5PannerNode.connect(html5AnalyserNode);
        } else {
            html5EqGainNode.connect(html5AnalyserNode);
        }
        html5AnalyserNode.connect(ctx.destination);

        applyHtml5EqState(get(equalizer));
        applyHtml5ReplayGain();
        applyHtml5AudioEffectsGraph(get(audioEffects));
    } catch (err) {
        console.error('[Html5Audio] Failed to initialize EQ graph:', err);
        html5AudioSourceNode = null;
        html5EqFilters = [];
        html5EqGainNode = null;
        html5ReplayGainNode = null;
    }
}

// (re)create the BiquadFilterNode chain to match the current number of bands
// called whenever the graph is (re)built or the band count changes structurally
// (add/remove band) => see equalizer.onStructureChange subscription below
function rebuildHtml5FilterChain(ctx: AudioContext, bandCount: number): void {
    html5EqFilters.forEach((filter) => {
        try { filter.disconnect(); } catch (_) { }
    });
    html5EqFilters = Array.from({ length: bandCount }, () => {
        const filter = ctx.createBiquadFilter();
        filter.type = 'peaking';
        filter.frequency.value = 1000;
        filter.Q.value = 1.41;
        filter.gain.value = 0;
        return filter;
    });
}

/**
 * rewire the graph after a structural change (band added/removed) while a track
 * is already playing.
 * no-op if the graph hasn't been built yet => it'll pick up
 * the current band count next time ensureHtml5EqGraph runs
 */
function handleHtml5EqStructureChange(): void {
    if (!html5AudioContext || !html5AudioSourceNode || !html5ReplayGainNode || !html5EqGainNode) return;
    const ctx = html5AudioContext;
    const bandCount = get(equalizer).bands.length;
    if (html5EqFilters.length === bandCount) {
        applyHtml5EqState(get(equalizer));
        return;
    }

    try { html5AudioSourceNode.disconnect(); } catch (_) { }
    rebuildHtml5FilterChain(ctx, bandCount);

    if (html5EqFilters.length > 0) {
        html5AudioSourceNode.connect(html5EqFilters[0]);
        for (let i = 0; i < html5EqFilters.length - 1; i++) {
            html5EqFilters[i].connect(html5EqFilters[i + 1]);
        }
        html5EqFilters[html5EqFilters.length - 1].connect(html5ReplayGainNode);
    } else {
        html5AudioSourceNode.connect(html5ReplayGainNode);
    }

    applyHtml5EqState(get(equalizer));
}

equalizer.onStructureChange(handleHtml5EqStructureChange);


// map our FilterType
const WEBAUDIO_FILTER_TYPE: Record<FilterType, BiquadFilterType> = {
    peaking: 'peaking',
    lowShelf: 'lowshelf',
    highShelf: 'highshelf',
    lowPass: 'lowpass',
    highPass: 'highpass',
    bandPass: 'bandpass',
    notch: 'notch',
    allPass: 'allpass',
};

const GAINLESS_FILTERS = new Set<FilterType>(['lowPass', 'highPass', 'bandPass', 'notch', 'allPass']);

function dbToLinear(db: number): number {
    return Math.pow(10, db / 20);
}

function applyHtml5EqState(state: EqualizerState): void {
    if (!html5AudioContext || html5EqFilters.length === 0) return;

    const now = html5AudioContext.currentTime;
    for (let i = 0; i < html5EqFilters.length; i++) {
        const band = state.bands[i];
        const filter = html5EqFilters[i];
        if (!band) continue;

        const filterType = WEBAUDIO_FILTER_TYPE[band.filterType] ?? 'peaking';
        if (filter.type !== filterType) filter.type = filterType;
        const nyquist = html5AudioContext.sampleRate / 2;
        const freq = Math.min(band.frequency, nyquist * 0.998);
        if (filter.frequency.value !== freq) filter.frequency.value = freq;

        const q = Math.max(0.1, Math.min(10, band.q ?? 1.41));
        filter.Q.cancelScheduledValues(now);
        filter.Q.setTargetAtTime(q, now, 0.01);

        // bypassed bands are flattened to 0 gain; gainless filter types (LP/HP/BP/Notch/AP)
        // don't use the gain param at all, so it's left untouched for them
        const isEnabled = state.enabled && band.enabled;
        const gain = isEnabled && !GAINLESS_FILTERS.has(band.filterType) ? band.gain : 0;
        filter.gain.cancelScheduledValues(now);
        filter.gain.setTargetAtTime(gain, now, 0.01);

        // for gainless filter types, bypassing the band means routing frequency out of range
        // we approximate bypass by pinning Q/gain
        // to a neutral peaking response at unity when disabled
        if (!state.enabled || !band.enabled) {
            if (GAINLESS_FILTERS.has(band.filterType) && filter.type !== 'peaking') {
                filter.type = 'peaking';
            }
        }
    }

    if (html5EqGainNode) {
        const preampLinear = state.enabled ? dbToLinear(state.preampDb ?? 0) : 1;
        html5EqGainNode.gain.cancelScheduledValues(now);
        html5EqGainNode.gain.setTargetAtTime(preampLinear, now, 0.01);
    }
}

function applyHtml5ReplayGain(): void {
    if (!html5AudioContext || !html5ReplayGainNode) return;

    const linear = html5ReplayGainEnabled && currentReplayGainDb !== null
        ? dbToLinear(currentReplayGainDb)
        : 1;

    const now = html5AudioContext.currentTime;
    html5ReplayGainNode.gain.cancelScheduledValues(now);
    html5ReplayGainNode.gain.setTargetAtTime(linear, now, 0.01);
}

async function resumeHtml5AudioContext(): Promise<void> {
    if (!html5AudioContext || html5AudioContext.state !== 'suspended') return;

    try {
        await html5AudioContext.resume();
    } catch (err) {
        console.warn('[Html5Audio] Failed to resume AudioContext:', err);
    }
}

// =============================================================================
// INTERNAL: EQ SUBSCRIPTION (HTML5 half only)
// =============================================================================
// The native half stays in player.ts. These were combined for convenience,
// not because they are logically coupled.

let _html5EqTimer: ReturnType<typeof setTimeout> | null = null;
if (typeof window !== 'undefined') {
    audioEffects.subscribe((fx) => {
        applyHtml5AudioEffectsToElement(html5Audio, fx);
        applyHtml5AudioEffectsGraph(fx);
    });
}

equalizer.subscribe((state) => {
    if (_html5EqTimer) clearTimeout(_html5EqTimer);
    _html5EqTimer = setTimeout(() => {
        _html5EqTimer = null;
        applyHtml5EqState(state);
    }, 50);
});

// =============================================================================
// INTERNAL: PLAYLIST URL RESOLUTION & HLS VOD MSE FALLBACK
// =============================================================================

const PLAYLIST_EXTENSIONS = ['.m3u', '.m3u8', '.pls'];

function isPlaylistUrl(url: string): boolean {
    const lower = url.toLowerCase().split('?')[0].split('#')[0];
    if (PLAYLIST_EXTENSIONS.some(ext => lower.endsWith(ext))) return true;
    return lower.includes('.sndcdn.com/playlist/') || lower.includes('media-streaming.soundcloud.cloud/');
}

function supportsNativeHls(audio: HTMLAudioElement): boolean {
    if (typeof audio.canPlayType !== 'function') return false;
    return Boolean(
        audio.canPlayType('application/vnd.apple.mpegurl') ||
        audio.canPlayType('application/x-mpegURL')
    );
}

async function fetchHlsText(url: string, signal?: AbortSignal): Promise<string> {
    try {
        const res = await fetch(url, { signal: signal ?? AbortSignal.timeout(8000) });
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        return await res.text();
    } catch (err) {
        if (signal?.aborted || !isTauri()) throw err;
        const { invoke } = await import('@tauri-apps/api/core');
        const b64 = await invoke<string>('proxy_fetch_bytes', { url });
        const bin = atob(b64);
        const bytes = new Uint8Array(bin.length);
        for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
        return new TextDecoder().decode(bytes);
    }
}

async function fetchHlsBytes(url: string, signal?: AbortSignal): Promise<ArrayBuffer> {
    try {
        const res = await fetch(url, { signal: signal ?? AbortSignal.timeout(15000) });
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        return await res.arrayBuffer();
    } catch (err) {
        if (signal?.aborted || !isTauri()) throw err;
        const { invoke } = await import('@tauri-apps/api/core');
        const b64 = await invoke<string>('proxy_fetch_bytes', { url });
        const bin = atob(b64);
        const bytes = new Uint8Array(bin.length);
        for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
        return bytes.buffer;
    }
}

function parseHlsMasterBestVariant(text: string, baseUrl: string): string | null {
    const lines = text.split(/\r?\n/);
    let bestBw = -1;
    let bestUrl: string | null = null;
    for (let i = 0; i < lines.length; i++) {
        const line = lines[i].trim();
        if (!line.startsWith('#EXT-X-STREAM-INF:')) continue;
        const bwMatch = line.match(/BANDWIDTH=(\d+)/i);
        const bw = bwMatch ? Number(bwMatch[1]) : 0;
        let nextUri = '';
        for (let j = i + 1; j < lines.length; j++) {
            const candidate = lines[j].trim();
            if (!candidate) continue;
            if (!candidate.startsWith('#')) {
                nextUri = candidate;
                break;
            }
        }
        if (nextUri && bw >= bestBw) {
            bestBw = bw;
            try {
                bestUrl = new URL(nextUri, baseUrl).toString();
            } catch {
                bestUrl = nextUri;
            }
        }
    }
    return bestUrl;
}

interface HlsSegmentEntry {
    url: string;
    startTime: number;
    duration: number;
}

function parseHlsMediaPlaylist(text: string, baseUrl: string): {
    initUrl: string | null;
    segments: HlsSegmentEntry[];
    totalDuration: number;
} {
    const lines = text.split(/\r?\n/);
    let initUrl: string | null = null;
    const segments: HlsSegmentEntry[] = [];
    let pendingDuration = 0;
    let runningTime = 0;

    for (const rawLine of lines) {
        const line = rawLine.trim();
        if (!line) continue;
        if (line.startsWith('#EXT-X-MAP:')) {
            const uriMatch = line.match(/URI="([^"]+)"/i) || line.match(/URI=([^,\s]+)/i);
            if (uriMatch && !initUrl) {
                try {
                    initUrl = new URL(uriMatch[1], baseUrl).toString();
                } catch {
                    initUrl = uriMatch[1];
                }
            }
        } else if (line.startsWith('#EXTINF:')) {
            const durStr = line.slice('#EXTINF:'.length).split(',')[0].trim();
            const parsed = Number.parseFloat(durStr);
            pendingDuration = Number.isFinite(parsed) && parsed > 0 ? parsed : 10;
        } else if (!line.startsWith('#')) {
            let segUrl = line;
            try {
                segUrl = new URL(line, baseUrl).toString();
            } catch {
                // keep literal
            }
            const segDur = pendingDuration > 0 ? pendingDuration : 10;
            segments.push({ url: segUrl, startTime: runningTime, duration: segDur });
            runningTime += segDur;
            pendingDuration = 0;
        }
    }

    return { initUrl, segments, totalDuration: runningTime };
}

function selectHlsMseMime(initUrl: string | null, firstSegUrl: string | undefined): string | null {
    if (initUrl) {
        const candidates = ['audio/mp4; codecs="mp4a.40.2"', 'audio/mp4'];
        return candidates.find(m => MediaSource.isTypeSupported(m)) ?? null;
    }
    if (firstSegUrl) {
        const clean = firstSegUrl.toLowerCase().split('?')[0].split('#')[0];
        if (clean.endsWith('.aac') && MediaSource.isTypeSupported('audio/aac')) {
            return 'audio/aac';
        }
    }
    return null;
}

async function playWithHlsMse(
    playlistUrl: string,
    initialText: string,
    audio: HTMLAudioElement,
    volume: number,
    startTime: number,
    seq: number,
): Promise<boolean> {
    let mediaText = initialText;
    let mediaUrl = playlistUrl;

    for (let depth = 0; depth < 2; depth++) {
        if (!mediaText.includes('#EXT-X-STREAM-INF')) break;
        const variantUrl = parseHlsMasterBestVariant(mediaText, mediaUrl);
        if (!variantUrl) return false;
        mediaText = await fetchHlsText(variantUrl);
        mediaUrl = variantUrl;
        if (seq !== html5PlaySeq) return true;
    }

    const parsed = parseHlsMediaPlaylist(mediaText, mediaUrl);
    if (parsed.segments.length === 0) return false;

    const mime = selectHlsMseMime(parsed.initUrl, parsed.segments[0]?.url);
    if (!mime) return false;

    const controller = new AbortController();
    const mediaSource = new MediaSource();
    const msUrl = URL.createObjectURL(mediaSource);

    const prevSrc = audio.getAttribute('src') || audio.src;
    if (prevSrc && prevSrc !== msUrl) {
        revokeRawBlobUrlIfTracked(prevSrc);
    }

    audio = await prepareHtml5AudioForPath(audio, msUrl);
    if (seq !== html5PlaySeq) {
        URL.revokeObjectURL(msUrl);
        return true;
    }

    let sourceBuffer: SourceBuffer | null = null;
    const appended = new Set<number>();
    let pumping = false;
    let pumpRequested = false;
    let cleaned = false;

    const onTimeOrSeek = () => {
        if (cleaned || seq !== html5PlaySeq) return;
        void pumpAround(audio.currentTime);
    };

    const cleanup = () => {
        if (cleaned) return;
        cleaned = true;
        controller.abort();
        audio.removeEventListener('timeupdate', onTimeOrSeek);
        audio.removeEventListener('seeking', onTimeOrSeek);
        if (sourceBuffer && mediaSource.readyState === 'open' && !sourceBuffer.updating) {
            try { mediaSource.endOfStream(); } catch (_) { }
        }
        try { URL.revokeObjectURL(msUrl); } catch (_) { }
    };

    hlsMseCleanup = cleanup;
    hlsMseAudioElement = audio;

    const appendBytes = (buf: ArrayBuffer): Promise<void> =>
        new Promise((resolve, reject) => {
            if (!sourceBuffer || cleaned || mediaSource.readyState !== 'open') {
                reject(new DOMException('Aborted', 'AbortError'));
                return;
            }
            const sb = sourceBuffer;
            const onEnd = () => {
                sb.removeEventListener('updateend', onEnd);
                sb.removeEventListener('error', onErr);
                resolve();
            };
            const onErr = () => {
                sb.removeEventListener('updateend', onEnd);
                sb.removeEventListener('error', onErr);
                reject(new Error('SourceBuffer append failed'));
            };
            sb.addEventListener('updateend', onEnd);
            sb.addEventListener('error', onErr);
            try {
                sb.appendBuffer(buf);
            } catch (err) {
                sb.removeEventListener('updateend', onEnd);
                sb.removeEventListener('error', onErr);
                reject(err);
            }
        });

    const findStartIdx = (t: number): number => {
        for (let i = 0; i < parsed.segments.length; i++) {
            const seg = parsed.segments[i];
            if (t < seg.startTime + seg.duration) return i;
        }
        return 0;
    };

    const pumpAround = async (cursorTime: number): Promise<void> => {
        if (cleaned || !sourceBuffer || seq !== html5PlaySeq) return;
        if (pumping) {
            pumpRequested = true;
            return;
        }
        pumping = true;
        try {
            do {
                pumpRequested = false;
                const cursorIdx = findStartIdx(Math.max(0, cursorTime));
                const lookAheadEnd = cursorTime + 45;
                for (let i = cursorIdx; i < parsed.segments.length; i++) {
                    if (cleaned || seq !== html5PlaySeq) return;
                    if (appended.has(i)) continue;
                    const seg = parsed.segments[i];
                    if (i > cursorIdx && seg.startTime > lookAheadEnd) break;
                    const segBytes = await fetchHlsBytes(seg.url, controller.signal);
                    if (cleaned || seq !== html5PlaySeq) return;
                    if (!parsed.initUrl && sourceBuffer.mode !== 'sequence') {
                        sourceBuffer.timestampOffset = seg.startTime;
                    }
                    await appendBytes(segBytes);
                    appended.add(i);
                    if (pumpRequested) break;
                }

                if (
                    !cleaned &&
                    seq === html5PlaySeq &&
                    appended.size === parsed.segments.length &&
                    mediaSource.readyState === 'open' &&
                    !sourceBuffer.updating
                ) {
                    try { mediaSource.endOfStream(); } catch (_) { }
                }
            } while (pumpRequested && !cleaned && seq === html5PlaySeq);
        } catch (err) {
            if (!(err instanceof DOMException && err.name === 'AbortError') && !cleaned) {
                console.warn('[Html5Audio] HLS MSE segment load warning:', err);
            }
        } finally {
            pumping = false;
        }
    };

    try {
        await new Promise<void>((resolve, reject) => {
            const onOpen = () => {
                mediaSource.removeEventListener('sourceopen', onOpen);
                resolve();
            };
            mediaSource.addEventListener('sourceopen', onOpen);
            audio.addEventListener('timeupdate', onTimeOrSeek);
            audio.addEventListener('seeking', onTimeOrSeek);
            audio.src = msUrl;
            audio.volume = volume;
            if (controller.signal.aborted) {
                mediaSource.removeEventListener('sourceopen', onOpen);
                reject(new DOMException('Aborted', 'AbortError'));
            }
        });

        if (cleaned || seq !== html5PlaySeq) return true;

        if (parsed.totalDuration > 0 && Number.isFinite(parsed.totalDuration)) {
            try { mediaSource.duration = parsed.totalDuration; } catch (_) { }
        }
        sourceBuffer = mediaSource.addSourceBuffer(mime);
        if (!parsed.initUrl) {
            sourceBuffer.mode = 'sequence';
        }

        if (parsed.initUrl) {
            const initBytes = await fetchHlsBytes(parsed.initUrl, controller.signal);
            if (cleaned || seq !== html5PlaySeq) return true;
            await appendBytes(initBytes);
        }

        const firstIdx = findStartIdx(startTime);
        const firstBytes = await fetchHlsBytes(parsed.segments[firstIdx].url, controller.signal);
        if (cleaned || seq !== html5PlaySeq) return true;
        await appendBytes(firstBytes);
        appended.add(firstIdx);

        if (startTime > 0) {
            audio.currentTime = startTime;
        }

        try {
            await audio.play();
        } catch (err) {
            if (!(err instanceof DOMException && err.name === 'AbortError')) {
                throw err;
            }
        }

        void pumpAround(startTime);
        return true;
    } catch (err) {
        cleanupHlsMseSession();
        throw err;
    }
}

function parsePlsPlaylist(text: string): string | null {
    for (const line of text.split(/\r?\n/)) {
        const trimmed = line.trim();
        const match = trimmed.match(/^File\d+\s*=\s*(.+)$/i);
        if (match && match[1].startsWith('http')) {
            return match[1].trim();
        }
    }
    return null;
}

function parseM3uPlaylist(text: string): string | null {
    const lines = text.split(/\r?\n/);

    const isHls = lines.some(l => l.trim().startsWith('#EXT-X-'));
    if (isHls) return null;

    for (const line of lines) {
        const trimmed = line.trim();
        if (trimmed && !trimmed.startsWith('#') && (trimmed.startsWith('http://') || trimmed.startsWith('https://'))) {
            return trimmed;
        }
    }
    return null;
}

async function resolvePlaylistInternal(url: string): Promise<{ resolvedUrl: string; hlsManifestText?: string }> {
    if (!isPlaylistUrl(url)) return { resolvedUrl: url };

    console.log(`[Html5Audio] Resolving playlist URL: ${url}`);

    try {
        const text = await fetchHlsText(url);
        const lower = url.toLowerCase().split('?')[0].split('#')[0];

        if (lower.endsWith('.pls')) {
            const resolved = parsePlsPlaylist(text);
            if (resolved) {
                console.log(`[Html5Audio] Resolved playlist URL: ${url} → ${resolved}`);
                return { resolvedUrl: resolved };
            }
            return { resolvedUrl: url };
        }

        const isHls = text.split(/\r?\n/).some(l => l.trim().startsWith('#EXT-X-'));
        if (isHls) {
            return { resolvedUrl: url, hlsManifestText: text };
        }

        const resolved = parseM3uPlaylist(text);
        if (resolved) {
            console.log(`[Html5Audio] Resolved playlist URL: ${url} → ${resolved}`);
            return { resolvedUrl: resolved };
        }

        return { resolvedUrl: url };
    } catch (err) {
        console.warn(`[Html5Audio] Playlist resolution failed, using original URL:`, err);
        return { resolvedUrl: url };
    }
}

async function resolvePlaylistUrl(url: string): Promise<string> {
    const res = await resolvePlaylistInternal(url);
    return res.resolvedUrl;
}
function cleanupAutomix(): void {
    if (automixFadeoutFilter) {
        try { automixFadeoutFilter.disconnect(); } catch (_) {}
        automixFadeoutFilter = null;
    }
    if (automixFadeinFilter) {
        try { automixFadeinFilter.disconnect(); } catch (_) {}
        automixFadeinFilter = null;
    }
    // Restore primary source node to EQ chain / destination if still active on shared context
    if (html5AudioSourceNode && html5AudioContext) {
        try {
            html5AudioSourceNode.disconnect();
            const firstNode = html5EqFilters[0] ?? html5ReplayGainNode ?? html5EqGainNode ?? html5AudioContext.destination;
            html5AudioSourceNode.connect(firstNode);
        } catch (_) {}
    }
    automixFadeoutAudioContext = null;
    automixFadeinAudioContext = null;
}

async function setupAutomixCrossfade(outgoingEl: HTMLAudioElement | null, incomingEl: HTMLAudioElement | null): Promise<void> {
    if (!outgoingEl || !incomingEl) return;

    try {
        // Reuse the single shared html5AudioContext and ensure it is running (FE-02)
        if (!(await ensureHtml5AudioContextRunning()) || !html5AudioContext) return;
        const ctx = html5AudioContext;

        // Use lowshelf filters so .gain.value actually attenuates bass frequencies (FE-02)
        automixFadeoutFilter = ctx.createBiquadFilter();
        automixFadeoutFilter.type = 'lowshelf';
        automixFadeoutFilter.frequency.value = 150;
        automixFadeoutFilter.gain.value = 0;

        automixFadeinFilter = ctx.createBiquadFilter();
        automixFadeinFilter.type = 'lowshelf';
        automixFadeinFilter.frequency.value = 150;
        automixFadeinFilter.gain.value = 0;

        // Reuse existing MediaElementAudioSourceNode if already bound to avoid InvalidStateError (FE-02)
        const outSource = fadeoutSourceNode ?? ctx.createMediaElementSource(outgoingEl);
        fadeoutSourceNode = outSource;
        try { outSource.disconnect(); } catch (_) {}
        outSource.connect(automixFadeoutFilter);
        automixFadeoutFilter.connect(ctx.destination);

        const inSource = html5AudioSourceNode ?? ctx.createMediaElementSource(incomingEl);
        html5AudioSourceNode = inSource;
        html5AudioSourceElement = incomingEl;
        try { inSource.disconnect(); } catch (_) {}
        inSource.connect(automixFadeinFilter);
        const inTarget = html5EqFilters[0] ?? html5ReplayGainNode ?? html5EqGainNode ?? ctx.destination;
        automixFadeinFilter.connect(inTarget);

        console.log('[Html5Audio] Automix crossfade setup complete (shared AudioContext, lowshelf)');
    } catch (err) {
        console.error('[Html5Audio] Failed to setup automix crossfade:', err);
        cleanupAutomix();
    }
}
