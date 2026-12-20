// Core playback: playTrack, togglePlay, pause, resume, seek, setVolume,
// nextTrack, previousTrack, playTracks, playFromQueue, toggleShuffle, cycleRepeat,
// handleTrackEnd (HTML5 only), gapless preload scheduling, and the player.rs bridge
// (syncPlayerQueue / registerPlayerDirectiveHandler) owns queue advance decisions
import { get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import {
    getAudioSrc, getTrackCoverSrc, audioResolvePath, audioGetStreamUrl, convertFileSrc,
    getTracksByAlbum, isTauri, updateTrackAudioInfo
} from '$lib/api/tauri';
import { invoke } from '@tauri-apps/api/core';
import { addToast } from '$lib/stores/toast';
import { resolveTrackReplayGainDb } from '$lib/stores/replayGain';
import { appSettings } from '$lib/stores/settings';
import { equalizer, toNativeBands } from '$lib/stores/equalizer';
import { hasCustomArtworkForTrack } from '$lib/stores/customArtwork';
import { tracks as libraryTracks, getFullTrack, updateTrackCover, updateTrackAudioInfoInMemory, resolveTrackCover } from '$lib/stores/library';
import {
    inferStreamAudioInfo,
    normalizeStreamBitrateKbps,
    normalizeStreamFormat,
} from '$lib/services/stream-format';
import type { StreamSourceResult } from '$lib/plugins/providers';
import { fetchTrackCover } from '$lib/services/cover-fetcher';
import { recordTrackPlay, recordRecentPlayContext } from '$lib/stores/activity';
import { submitListenbrainzListen, submitLastfmNowPlaying, submitLastfmScrobble } from '$lib/api/tauri';
import { activeRemoteDevice } from '$lib/stores/websocket';
import { pluginStore } from '$lib/stores/plugin-store';
import { buildSmartOrder, type TrackAffinity } from './smartShuffle';
import { streamFallbackManager } from './streamFallbackManager';
import {
    nativeAudioPlay, nativeAudioPreload, nativeAudioPause, nativeAudioResume,
    nativeAudioStop, nativeAudioSetVolume, nativeAudioSeek, nativeAudioSetRepeatOne,
    nativeAudioSetEq, nativeAudioRegisterStreamHeaders,
} from '$lib/services/native-audio';
import {
    html5Play, html5Pause, html5Resume, html5Stop, html5Seek,
    html5SetVolume, html5SwapPreload, html5Preload, html5StartCrossfade,
    isIosAvPlayerActive,
} from '$lib/services/html5-audio';
import {
    detectIsIOS,
    iosAudioClearNext,
    iosAudioConsumeAutoAdvanced,
} from '$lib/services/ios-audio';
import {
    activeBackend, currentTrack, currentTime, duration, bufferedProgress, isPlaying, isTrackLoading,
    queue, queueIndex, userQueueCount, volume, localVolume, shuffle, repeat,
    shuffledIndices, shuffledIndex, playbackContext, pluginEvents,
    classifyAudioPath, isStreaming, sliderToAudioVolume,
    nativeAudioUsed, NATIVE_ERROR_FALLBACK_THRESHOLD,
    incrementNativeErrorCount, resetNativeErrorCount, setNativeAudioUsed,
    nextSessionId, currentSessionId, playStartTime,
    type PlaybackContext,
} from './stores';
import {
    _startReckoning, _stopReckoning, _correctReckoning, _startHtml5Ticker, _stopHtml5Ticker,
    resetCrossfadeFlags,
} from './reckoning';
import {
    updateMediaSessionMetadata, updateMediaSessionPlaybackState, updateMediaSessionPosition,
    updateSmtcMetadata, updateSmtcPlaybackState,
} from './media-session';
import { _advanceQueueIndex, shuffleArray, registerReorderCallback } from './queue';
import { sendRemoteCommand, throttledRemoteCommand, exitRemoteSession } from './remote';
import { wsStore } from '$lib/stores/websocket';
import { globalProviders } from '$lib/plugins/providers';
import {
    registerPlayerDirectiveHandler, playerSyncQueue, playerAdvance,
    playerNativeStarted, playerHtml5CrossfadeCommitted, playerHtml5Ended,
    playerSetRepeatMode, playerSetShuffleMode, playerSetShuffleIndices, playerSetCurrent,
    type PlayerDirective, type PlayerTrackRef,
} from './player';

// Module-level mutable state (mirrors the original module-level vars)
let _currentSessionId = 0;
let _activeLoadAbort: AbortController | null = null;
let _playStartTime: number = 0;
let _nativeAudioUsed = false;
let _awaitingNativeStreamReady = false;
let _nativeErrCount = 0;
let _autoSkipCount = 0;
let _errorSkipCount = 0;
let _skippingFromError = false;

const MAX_CONSECUTIVE_ERROR_SKIPS = 2;

const STREAM_RESOLVE_TIMEOUT_MS = 15000;

function _withTimeout<T>(promise: Promise<T>, ms: number, label: string): Promise<T> {
    let timer: ReturnType<typeof setTimeout> | null = null;
    return Promise.race([
        promise.finally(() => {
            if (timer) clearTimeout(timer);
        }),
        new Promise<T>((_, reject) => {
            timer = setTimeout(() => reject(new Error(`${label} timed out after ${Math.round(ms / 1000)}s`)), ms);
        }),
    ]);
}

let _sleepTimerCheck: (() => boolean) | null = null;
let _sleepTimerExpire: (() => Promise<void>) | null = null;

export function registerSleepTimerHooks(check: () => boolean, expire: () => Promise<void>): void {
    _sleepTimerCheck = check;
    _sleepTimerExpire = expire;
}

// ─── Broadcast ────────────────────────────────────────────────────────────────

function getBroadcastCoverUrl(track: Track): string | null {
    if (track.cover_url && (track.cover_url.startsWith('http://') || track.cover_url.startsWith('https://') || track.cover_url.startsWith('data:'))) {
        return track.cover_url;
    }
    const resolved = resolveTrackCover(track);
    if (
        resolved &&
        (resolved.startsWith('http://') || resolved.startsWith('https://') || resolved.startsWith('data:')) &&
        !resolved.includes('asset.localhost')
    ) {
        return resolved;
    }
    const fallback = getTrackCoverSrc(track);
    if (
        fallback &&
        (fallback.startsWith('http://') || fallback.startsWith('https://') || fallback.startsWith('data:')) &&
        !fallback.includes('asset.localhost')
    ) {
        return fallback;
    }
    return null;
}

let lastBroadcast = 0;
export function broadcastState(force = false) {
    if (get(activeBackend) === 'remote') return;

    const now = Date.now();
    if (!force && now - lastBroadcast < 2000) return;

    const track = get(currentTrack);
    const playing = get(isPlaying);
    const pos = get(currentTime);
    const dur = get(duration);

    if (track || lastBroadcast === 0) {
        wsStore.send('player_state', {
            track: track ? {
                id: track.id,
                title: track.title,
                artist: track.artist,
                album: track.album,
                coverUrl: getBroadcastCoverUrl(track),
            } : null,
            isPlaying: playing,
            currentTime: pos,
            duration: dur,
            volume: get(volume),
            shuffle: get(shuffle),
            repeat: get(repeat)
        });
        lastBroadcast = now;
    }
}

// ─── Crossfade triggers ───────────────────────────────────────────────────────

let _crossfadeRetryTimer: ReturnType<typeof setTimeout> | null = null;

async function _triggerHtml5Crossfade(): Promise<void> {
    if (isIosAvPlayerActive()) {
        // iOS AVPlayer handles remote streams natively in background; crossfade with WebKit <audio> is unsupported
        return;
    }
    const q = get(queue);
    const nextIdx = _advanceQueueIndex(true);
    if (nextIdx === null || nextIdx >= q.length) {
        return;
    }

    const nextTrackObj = q[nextIdx];
    if (!nextTrackObj) return;
    _ensureNumericId(nextTrackObj);

    const settings = get(appSettings);
    const vol = sliderToAudioVolume(get(volume));
    console.log('[Player] Triggering HTML5 crossfade into next track:', nextTrackObj.title);

    const started = await html5StartCrossfade(nextTrackObj.id, vol, settings.crossfadeSeconds);
    if (started) {
        if (!isTauri()) {
            queueIndex.set(nextIdx);
            if (get(shuffle)) {
                const ptr = get(shuffledIndices).indexOf(nextIdx);
                if (ptr !== -1) shuffledIndex.set(ptr);
            }
            await _advanceUiToTrack(nextTrackObj);
            return;
        }
        // tell player.rs the transition happened
        // it owns the queue navigation decision and will emit an Advance directive back with the new generation,
        // which the registered handler applies via _advanceUiToTrack
        // don't call it directly here
        // so native and HTML5 auto advances go through exactly one code path
        playerHtml5CrossfadeCommitted().catch(console.error);
    } else {
        // Retry after a 1s cooldown instead of spamming every animation frame
        if (_crossfadeRetryTimer) clearTimeout(_crossfadeRetryTimer);
        _crossfadeRetryTimer = setTimeout(() => {
            _crossfadeRetryTimer = null;
            reckoning.resetHasCrossfaded();
        }, 1000);
    }
}

// AudioEngine::maybe_auto_crossfade fires it itself from real decoded sample position
// worker.rs's fan out feeds the resulting TrackAdvanced/TrackFinished into player.rs,
// which emits the Advance directive
// see registerPlayerDirectiveHandler below

// wire up the HTML5 crossfade callback into reckoning module
// native no longer needs a callback here
import * as reckoning from './reckoning';
reckoning.registerHtml5CrossfadeCallback(() => void _triggerHtml5Crossfade());

// player.rs bridge ===========================================
// player.rs owns the queue navigation decision :
// what's next/previous, respecting repeat/shuffle) and guards it with a generation counter
// this section keeps its queue mirror in sync and applies whatever it decides

function _ensureNumericId(track: any): number {
    if (typeof track?.id === 'number' && !isNaN(track.id)) return track.id;
    if (typeof track?.track_id === 'number' && !isNaN(track.track_id)) return track.track_id;
    const key = track?.external_id || track?.path || (track as any)?.stream_url || track?.title || String(Math.random());
    let hash = 0;
    for (let i = 0; i < key.length; i++) {
        hash = ((hash << 5) - hash) + key.charCodeAt(i);
        hash |= 0;
    }
    const safeId = Math.abs(hash) || 1;
    if (track && typeof track === 'object') {
        track.id = safeId;
    }
    return safeId;
}

function _trackRefFor(track: Track): PlayerTrackRef {
    return {
        id: _ensureNumericId(track),
        path: track.local_src || track.path || (track as any).stream_url || '',
        duration_secs: track.duration ?? null,
        is_streaming: isStreaming(track),
    };
}

/** call whenever the queue array, index, repeat mode, or shuffle state changes */
export function syncPlayerQueue(): void {
    const q = get(queue);
    const repeatValue = get(repeat);
    const rustRepeat: 'off' | 'all' | 'one' = repeatValue === 'none' ? 'off' : repeatValue;
    playerSyncQueue({
        tracks: q.map(_trackRefFor),
        index: get(queueIndex),
        repeat: rustRepeat,
        shuffle: get(shuffle),
        shuffledIndices: get(shuffledIndices),
        shuffledIndex: get(shuffledIndex),
    }).catch(e => console.warn('[Player] syncPlayerQueue failed:', e));
}

function _stopAtQueueEnd(): void {
    ++_currentSessionId;
    _activeLoadAbort?.abort();
    _awaitingNativeStreamReady = false;
    const backend = get(activeBackend);
    activeBackend.set('none');
    isTrackLoading.set(false);
    isPlaying.set(false);
    currentTime.set(0);
    if (backend === 'html5') {
        html5Stop();
    } else if (backend === 'native') {
        nativeAudioStop().catch(() => { });
    }
    updateMediaSessionPlaybackState('paused');
    updateSmtcPlaybackState('paused');
    broadcastState(true);
}

registerPlayerDirectiveHandler((directive: PlayerDirective) => {
    if (directive.type === 'QueueExhausted') {
        const lastTrack = get(currentTrack);
        pluginEvents.emit('queueExhausted', { lastTrack });

        // player.rs has no library/DB access
        // so autoplay from library fallback stays here
        const settings = get(appSettings);
        if (settings.autoplay) {
            playRandomFromLibrary();
        } else {
            _stopAtQueueEnd();
        }
        return;
    }

    const { reason, track: trackRef, queue_index, generation, shuffled_index } = directive.data;
    const q = get(queue);
    const track = q[queue_index]?.id === trackRef.id ? q[queue_index] : q.find(t => t.id === trackRef.id);
    if (!track) {
        // queue mirror in rust and js disagreed
        // shouldn't happen since SyncQueue is sent on every mutation
        // but for safety
        console.warn('[Player] Advance directive referenced a track not found in queue:', trackRef);
        return;
    }

    const oldIdx = get(queueIndex);
    const userCount = get(userQueueCount);

    if (userCount > 0 && reason !== 'user_previous') {
        if (get(shuffle)) {
            userQueueCount.update(c => Math.max(0, c - 1));
        } else {
            const userQueueEnd = oldIdx + 1 + userCount;
            if (queue_index > oldIdx && queue_index <= userQueueEnd) {
                const skipped = queue_index - oldIdx;
                userQueueCount.update(c => Math.max(0, c - skipped));
            } else if (queue_index > userQueueEnd || queue_index < oldIdx) {
                userQueueCount.set(0);
            }
        }
    }

    queueIndex.set(queue_index);

    if (get(shuffle)) {
        if (typeof shuffled_index === 'number') {
            shuffledIndex.set(shuffled_index);
        } else {
            const ptr = get(shuffledIndices).indexOf(queue_index);
            if (ptr !== -1) {
                shuffledIndex.set(ptr);
            }
        }
    }

    pluginEvents.emit('queueChange', { queue: q, index: queue_index });

    if (reason === 'user_next' || reason === 'user_previous' || reason === 'user_direct_select') {
        // nothing is playing this track yet => actually start it
        playTrack(track, false, 0, reason === 'user_previous' ? 'previous' : 'next')
            .then(() => {
                if (get(activeBackend) === 'native' && get(isPlaying) && get(currentTrack)?.id === track.id) {
                    playerNativeStarted(generation, track.id).catch(() => { });
                }
            })
            .catch(console.error);
    } else {
        // Sleep timer check on natural transition
        if (_sleepTimerCheck && _sleepTimerCheck()) {
            _sleepTimerExpire?.().catch(console.error);
            return;
        }

        // native (via engine self trigger) or HTML5 (via the report in _triggerHtml5Crossfade / html5's onEnded)
        // already committed this transition on its own
        // this is metadata/store sync only
        // dont call playTrack here => would restart audio that's already playing
        if (get(activeBackend) === 'html5' && reason === 'html5_natural_end') {
            if (iosAudioConsumeAutoAdvanced(track.id)) {
                _advanceUiToTrack(track);
            } else if (_nativeAudioUsed) {
                console.log('[Player] HTML5 track ended with unified native enabled, returning to playTrack');
                playTrack(track).catch(console.error);
            } else {
                const vol = sliderToAudioVolume(get(volume));
                html5SwapPreload(track.id, vol).then(swapped => {
                    if (swapped) {
                        _advanceUiToTrack(track);
                    } else {
                        console.log('[Player] Preload swap failed/missing on natural end, falling back to playTrack');
                        playTrack(track).catch(console.error);
                    }
                });
            }
        } else if (
            reason === 'native_natural_end' &&
            (isStreaming(track) ||
                (!track.local_src && _looksLikePreviewUrl(track.path, track)) ||
                (track.path && classifyAudioPath(track.path) === 'custom-scheme'))
        ) {
            // Streaming/catalog tracks need JS stream resolution (and HTML5 fallback if native rejects the codec),
            // so player.rs defers playback to playTrack() on NativeNaturalEnd.
            playTrack(track)
                .then(() => {
                    if (get(activeBackend) === 'native' && get(isPlaying) && get(currentTrack)?.id === track.id) {
                        playerNativeStarted(generation, track.id).catch(() => { });
                    }
                })
                .catch(console.error);
        } else {
            _advanceUiToTrack(track);
        }
    }
});

// Wire up reorder → reschedule preload + keep player.rs's queue mirror current
// covers : add/remove/reorder and shuffle/repeat toggles, everywhere in queue.ts that already calls this callback
registerReorderCallback(() => {
    _schedulePreload();
    if (get(activeBackend) === 'html5') {
        _scheduleHtml5Preload();
    }
    syncPlayerQueue();
});

// ─── Catalog → full-stream handoff ────────────────────────────────────────────

const PREVIEW_URL_RE = /apple\.com|itunes|\/preview\/|cdn[st]?-preview|\.dzcdn\.net\/api\/|mp3-preview|[?&]preview=/i;
const MANIFEST_FORMATS = new Set(['hls', 'dash', 'm3u8', 'm3u', 'pls', 'mpd']);

function _isManifestOrBlobStream(audioPath: string, format?: string | null): boolean {
    if (audioPath.startsWith('blob:')) return true;
    const normalizedFormat = format?.trim().toLowerCase();
    if (normalizedFormat && MANIFEST_FORMATS.has(normalizedFormat)) return true;
    const cleanPath = audioPath.toLowerCase().split('?')[0].split('#')[0];
    return (
        cleanPath.endsWith('.m3u') ||
        cleanPath.endsWith('.m3u8') ||
        cleanPath.endsWith('.pls') ||
        cleanPath.endsWith('.mpd') ||
        cleanPath.includes('.sndcdn.com/playlist/') ||
        cleanPath.includes('/api/manifest/hls') ||
        cleanPath.includes('/hls_playlist/')
    );
}

/**
 * Symphonia only supports AAC-LC (`mp4a.40.2`); HE-AAC (`xtags=heaudio`, `mp4a.40.5/29/42`,
 * YouTube itags `139`/`599`) triggers `aac too complex` in Rust, so route those streams
 * straight to HTML5/AVPlayer. Muxed `video/mp4` (itag 18) carries AAC-LC audio and is
 * handled by the isomp4 demuxer (which ignores the video track), so it may use native.
 */
function _isNativeUnsupportedStream(audioPath: string): boolean {
    return /(?:[?&]|%26)(?:xtags=[^&#]*heaudio|itag=(?:139|599)(?:&|#|$)|codecs=[^&#]*mp4a\.40\.(?:5|29|42))/i.test(
        audioPath,
    );
}

// ─── Stream fallback diagnostics (Phase 0) ────────────────────────────────────

export type StreamFallbackReason =
    | 'manifest-or-blob'
    | 'he-aac-unsupported'
    | 'radio'
    | 'non-http'
    | 'native-disabled'
    | 'native-throw'
    | 'native-decoder-error'
    | 'native-http-error'
    | 'manual-fallback';

export interface StreamFallbackEvent {
    timestamp: number;
    reason: StreamFallbackReason;
    trackId: number | null;
    sourceType: string | null;
    host: string | null;
    client: string | null;
    itag: string | null;
    format: string | null;
    detail?: string;
}

export interface StreamFallbackStats {
    counts: Record<string, number>;
    recent: StreamFallbackEvent[];
    reset: () => void;
}

const MAX_FALLBACK_EVENTS = 50;
const _fallbackCounts: Record<string, number> = {};
const _fallbackRecent: StreamFallbackEvent[] = [];

export function resetStreamFallbackStats(): void {
    for (const k of Object.keys(_fallbackCounts)) {
        delete _fallbackCounts[k];
    }
    _fallbackRecent.length = 0;
}

export function getStreamFallbackStats(): StreamFallbackStats {
    return {
        counts: { ..._fallbackCounts },
        recent: [..._fallbackRecent],
        reset: resetStreamFallbackStats,
    };
}

function _exposeFallbackStatsOnWindow(): void {
    if (typeof window !== 'undefined') {
        (window as any).__audionFallbackStats = {
            counts: _fallbackCounts,
            recent: _fallbackRecent,
            reset: resetStreamFallbackStats,
        };
    }
}
_exposeFallbackStatsOnWindow();

export function recordStreamFallback(
    reason: StreamFallbackReason,
    track?: Track | null,
    url?: string | null,
    detail?: string,
): void {
    let host: string | null = null;
    let client: string | null = null;
    let itag: string | null = null;
    if (url) {
        if (url.startsWith('blob:')) {
            host = 'blob:';
        } else {
            try {
                const parsed = new URL(url);
                host = parsed.hostname || null;
                client = parsed.searchParams.get('c');
                itag = parsed.searchParams.get('itag');
            } catch {
                // ignore malformed URLs
            }
        }
    }
    const sourceType = track?.source_type ?? null;
    const format = track?.format ?? null;
    const evt: StreamFallbackEvent = {
        timestamp: Date.now(),
        reason,
        trackId: track?.id ?? null,
        sourceType,
        host,
        client,
        itag,
        format,
        ...(detail ? { detail } : {}),
    };
    _fallbackCounts[reason] = (_fallbackCounts[reason] ?? 0) + 1;
    _fallbackRecent.push(evt);
    if (_fallbackRecent.length > MAX_FALLBACK_EVENTS) {
        _fallbackRecent.shift();
    }
    _exposeFallbackStatsOnWindow();
    console.warn(
        `[Player][fallback] reason=${reason} source=${sourceType ?? '-'} client=${client ?? '-'} host=${host ?? '-'} itag=${itag ?? '-'} format=${format ?? '-'}${detail ? ` detail=${detail}` : ''}`,
    );
}

async function _registerTrackStreamHeaders(
    url: string | null | undefined,
    headers?: Record<string, string> | null,
): Promise<void> {
    if (!url || (!url.startsWith('http://') && !url.startsWith('https://'))) return;
    if (!headers || Object.keys(headers).length === 0) return;
    await nativeAudioRegisterStreamHeaders(url, headers);
}

let _asyncNativeRetriedTrackId: number | null = null;

function _extractCustomSchemeIdentity(
    audioPath: string,
    track?: { source_type?: string | null; external_id?: string | null } | null,
): { sourceType?: string; externalId?: string } {
    let sourceType = track?.source_type ?? undefined;
    let externalId = track?.external_id ?? undefined;
    if (classifyAudioPath(audioPath) === 'custom-scheme') {
        const sepIdx = audioPath.indexOf('://');
        if (sepIdx > 0) {
            if (!sourceType) sourceType = audioPath.slice(0, sepIdx);
            if (!externalId) externalId = audioPath.slice(sepIdx + 3);
        }
    }
    return { sourceType, externalId };
}

function _looksLikePreviewUrl(p: string | null | undefined, track?: Track | null): boolean {
    if (!p) return false;
    if (track && (track as any).preview_url && p === (track as any).preview_url) return true;
    return PREVIEW_URL_RE.test(p);
}

function _applyInferredStreamAudioInfo(
    track: Track,
    resolvedUrl: string | null | undefined,
    streamRes?: Partial<StreamSourceResult> | null,
): void {
    const inferred = inferStreamAudioInfo(resolvedUrl, streamRes);
    const currentFmt = normalizeStreamFormat(track.format);
    const currentBitrate = normalizeStreamBitrateKbps(track.bitrate, currentFmt ?? track.format);
    const streaming = !track.local_src && isStreaming(track);

    const hasExplicitStreamFormat = !!(streamRes?.format && normalizeStreamFormat(streamRes.format));
    const hasExplicitStreamBitrate = !!(streamRes?.bitrate && normalizeStreamBitrateKbps(streamRes.bitrate, inferred.format ?? currentFmt));

    const nextFormat =
        inferred.format && (!currentFmt || (streaming && hasExplicitStreamFormat && inferred.format !== currentFmt))
            ? inferred.format
            : currentFmt && currentFmt !== track.format
              ? currentFmt
              : undefined;

    const nextBitrate =
        inferred.bitrate && (!currentBitrate || (streaming && hasExplicitStreamBitrate && inferred.bitrate !== currentBitrate))
            ? inferred.bitrate
            : currentBitrate && currentBitrate !== track.bitrate
              ? currentBitrate
              : undefined;

    if (!nextFormat && !nextBitrate) return;

    if (nextFormat) track.format = nextFormat;
    if (nextBitrate) track.bitrate = nextBitrate;

    if (get(currentTrack)?.id === track.id) {
        currentTrack.update(t =>
            t
                ? {
                      ...t,
                      format: nextFormat ?? t.format,
                      bitrate: nextBitrate ?? t.bitrate,
                  }
                : t,
        );
    }
    queue.update(q =>
        q.map(item =>
            item.id === track.id
                ? {
                      ...item,
                      format: nextFormat ?? item.format,
                      bitrate: nextBitrate ?? item.bitrate,
                  }
                : item,
        ),
    );
    if (track.id > 0) {
        updateTrackAudioInfoInMemory(track.id, nextFormat, nextBitrate);
        updateTrackAudioInfo(track.id, nextFormat, nextBitrate).catch(() => { });
    }
}

// catalog tracks (iTunes/MusicBrainz preview in `path`, or no direct resolver) may still
// have a full-length stream from an active StreamProvider
// reuses the in-memory `stream_url` so play + preload never query twice
// provider URLs can be signed/expiring => never persisted
async function _resolveCatalogStream(track: Track, audioPath: string | null | undefined): Promise<string | null> {
    // Local files and offline caches MUST ALWAYS take priority: never hijack local audio
    if (track.local_src) return null;
    if (!track.source_type || track.source_type === 'local') return null;
    if (track.source_type === 'server' || track.source_type === 'subsonic') return null;
    if (track.source_type === 'radio') return null;
    if (!isStreaming(track)) return null;
    if (audioPath && classifyAudioPath(audioPath) === 'local') return null;

    const cached = (track as any).stream_url as string | undefined;
    if (cached && !_looksLikePreviewUrl(cached, track)) return cached;

    const runtime = pluginStore.getRuntime();
    const hasDirectResolver = !!(
        (runtime && track.source_type && runtime.streamResolvers?.has(track.source_type)) ||
        (track.source_type && globalProviders.getStreamProvider(track.source_type))
    );

    const isPreviewOrCatalog = (
        track.source_type === 'itunes' ||
        track.source_type === 'metadata' ||
        track.source_type === 'musicbrainz' ||
        track.source_type === 'plugin' ||
        !hasDirectResolver ||
        _looksLikePreviewUrl(audioPath, track)
    );

    if (!isPreviewOrCatalog || globalProviders.getAllStreamProviders().length === 0) return null;

    // If a full non-preview stream URL was already resolved earlier this session, reuse it
    if ((track as any).stream_url && audioPath === (track as any).stream_url && !_looksLikePreviewUrl(audioPath, track)) {
        return null;
    }

    try {
        console.log(`[Player] Attempting full stream handoff for catalog track: "${track.title}" by "${track.artist}"`);
        const fullStream = await _withTimeout(
            globalProviders.resolveTrackStream(track as any),
            STREAM_RESOLVE_TIMEOUT_MS,
            'Catalog stream handoff',
        );
        if (fullStream && fullStream.isFullStream && fullStream.url) {
            const preferHttp = _nativeAudioUsed || (await detectIsIOS());
            const isHttpUrl = fullStream.url.startsWith('http://') || fullStream.url.startsWith('https://');
            const resolved = (preferHttp && isHttpUrl) ? fullStream.url : (fullStream.rawBlobUrl || fullStream.url);
            (track as any).stream_url = resolved;
            if (fullStream.headers) {
                (track as any).stream_headers = fullStream.headers;
            }
            _applyInferredStreamAudioInfo(track, fullStream.url, fullStream);
            console.log(`[Player] Successfully resolved full-length audio stream (${fullStream.format || 'audio'}, ${track.bitrate || fullStream.bitrate || 'adaptive'} kbps)`);
            return resolved;
        }
    } catch (handoffErr) {
        console.warn('[Player] Stream handoff failed, falling back to original preview/path:', handoffErr);
    }
    return null;
}

// ─── Core playback ────────────────────────────────────────────────────────────

export async function playTrack(
    track: Track,
    skipLocalSrc = false,
    startTime = 0,
    direction?: 'next' | 'previous',
): Promise<void> {
    _ensureNumericId(track);
    const fromErrorSkip = _skippingFromError;
    _skippingFromError = false;
    if (!fromErrorSkip) {
        _errorSkipCount = 0;
    }
    const previousTrackObj = get(currentTrack);
    const sessionId = ++_currentSessionId;
    _activeLoadAbort?.abort();
    const loadAbort = new AbortController();
    _activeLoadAbort = loadAbort;
    if (_crossfadeRetryTimer) {
        clearTimeout(_crossfadeRetryTimer);
        _crossfadeRetryTimer = null;
    }

    // Optimistic UI update so stream clicks show immediate feedback while resolving/buffering
    _awaitingNativeStreamReady = false;
    _asyncNativeRetriedTrackId = null;
    isTrackLoading.set(true);
    currentTrack.set(track);
    currentTime.set(startTime);
    duration.set(track.duration || 0);
    // Clear activeBackend before stopping HTML5 so html5Stop()'s pause event does not flicker MediaSession/SMTC
    const prevBackend = get(activeBackend);
    if (prevBackend === 'remote') {
        exitRemoteSession();
    } else if (prevBackend === 'html5' || prevBackend === 'native') {
        activeBackend.set('none');
    }
    if (prevBackend === 'html5') {
        html5Stop();
    } else if (prevBackend === 'native') {
        nativeAudioStop().catch(() => { });
    }

    // Record play for the previous track (if any)
    if (previousTrackObj && _playStartTime > 0) {
        const durationPlayed = Math.floor((Date.now() - _playStartTime) / 1000);
        if (durationPlayed > 5) {
            recordTrackPlay(previousTrackObj.id, previousTrackObj.album_id ?? null, durationPlayed);
            const trackDuration = previousTrackObj.duration ?? 0;
            const offline = get(appSettings).offlineMode;
            if (!offline && get(appSettings).listenBrainzEnabled && trackDuration > 0) {
                const threshold = Math.min(Math.floor(trackDuration / 2), 240);
                if (durationPlayed >= threshold) {
                    submitListenbrainzListen(
                        previousTrackObj.artist ?? 'Unknown Artist',
                        previousTrackObj.title ?? 'Unknown',
                        previousTrackObj.album,
                        previousTrackObj.duration,
                        false,
                    ).catch(e => console.warn('[ListenBrainz] Scrobble failed:', e));
                }
            }
            if (!offline && get(appSettings).lastFmEnabled && trackDuration > 0) {
                const threshold = Math.min(Math.floor(trackDuration / 2), 240);
                if (durationPlayed >= threshold) {
                    submitLastfmScrobble(
                        previousTrackObj.artist ?? 'Unknown Artist',
                        previousTrackObj.title ?? 'Unknown',
                        previousTrackObj.album,
                        previousTrackObj.duration,
                    ).catch(e => console.warn('[Last.fm] Scrobble failed:', e));
                }
            }
        }
    }
    _playStartTime = Date.now();

    if (!get(appSettings).offlineMode) {
        if (get(appSettings).listenBrainzEnabled) {
            submitListenbrainzListen(
                track.artist ?? 'Unknown Artist',
                track.title ?? 'Unknown',
                track.album,
                track.duration,
                true,
            ).catch(e => console.warn('[ListenBrainz] Now-playing failed:', e));
        }
        if (get(appSettings).lastFmEnabled) {
            submitLastfmNowPlaying(
                track.artist ?? 'Unknown Artist',
                track.title ?? 'Unknown',
                track.album,
                track.duration,
            ).catch(e => console.warn('[Last.fm] Now-playing failed:', e));
        }

        // Scrobble to Subsonic on play start
        if (track.source_type === 'subsonic' && track.external_id) {
            import('$lib/stores/subsonic').then(({ subsonicScrobble }) => {
                subsonicScrobble(track.external_id!, false).catch(() => { });
            });
        }
    }

    const fullTrack = await getFullTrack(track.id, true);

    if (sessionId !== _currentSessionId) return;

    const trackForPlugins = fullTrack || track;
    pluginEvents.emit('trackChange', { track: trackForPlugins, previousTrack: previousTrackObj });

    console.log('[Player] Preparing MediaSession metadata for:', trackForPlugins.title);
    await updateMediaSessionMetadata(trackForPlugins);
    await updateSmtcMetadata(trackForPlugins, direction).catch(e => console.warn('[Player] SMTC metadata update failed:', e));
    // Pause lock-screen/SMTC clock until the new stream/file actually begins playing
    updateMediaSessionPlaybackState('paused');
    updateSmtcPlaybackState('paused');

    if (
        !get(appSettings).offlineMode &&
        get(appSettings).coverAutoFetch &&
        !track.track_cover_path &&
        !track.cover_url &&
        !hasCustomArtworkForTrack(track)
    ) {
        fetchTrackCover(track).then(async (newCoverUrl) => {
            // artwork may have been set (or fetching turned off) while the lookup was in flight
            if (newCoverUrl && !hasCustomArtworkForTrack(track) && !get(appSettings).offlineMode && get(appSettings).coverAutoFetch) {
                console.log(`[Player] Auto-fetched cover for "${track.title}": ${newCoverUrl}`);

                try {
                    await invoke('update_track_cover_url', { trackId: track.id, coverUrl: newCoverUrl });
                } catch (e) {
                    console.error('[Player] Failed to persist fetched cover to database:', e);
                }

                updateTrackCover(track.id, newCoverUrl);

                const current = get(currentTrack);
                if (current && current.id === track.id && current.cover_url !== newCoverUrl) {
                    currentTrack.update(t => (t && t.id === track.id ? { ...t, cover_url: newCoverUrl } : t));
                    updateMediaSessionMetadata({ ...track, cover_url: newCoverUrl }).catch(() => { });
                    updateSmtcMetadata({ ...track, cover_url: newCoverUrl }).catch(() => { });
                }
            }
        }).catch(err => {
            console.error('[Player] Failed to auto-fetch cover:', err);
        });
    }

    if (sessionId !== _currentSessionId) {
        console.log('[Player] Session changed during metadata update, aborting playback');
        return;
    }

    try {
        let audioPath = (!skipLocalSrc ? track.local_src : null) || (track as any).stream_url || track.path;

        // Subsonic tracks: resolve fresh authenticated stream URL from `subsonic://<id>` URI or `external_id`
        if (
            track.source_type === 'subsonic' &&
            (skipLocalSrc || !track.local_src) &&
            (!audioPath || audioPath.startsWith('subsonic://'))
        ) {
            try {
                const { resolveSubsonicStreamUrl } = await import('$lib/stores/subsonic');
                audioPath = await resolveSubsonicStreamUrl(track);
            } catch (err) {
                console.error('[Player] Failed to resolve Subsonic stream URL:', err);
                throw new Error(`Failed to get Subsonic stream URL: ${err instanceof Error ? err.message : String(err)}`);
            }
        }
        if (sessionId !== _currentSessionId || loadAbort.signal.aborted) return;

        // Resolve server tracks before checking/preparing backends
        if (track.source_type === 'server' && (skipLocalSrc || !track.local_src)) {
            if (get(appSettings).streamServerTracks) {
                try {
                    audioPath = await audioGetStreamUrl(audioPath, track.id);
                } catch (err) {
                    console.error('[Player] Failed to get server stream URL:', err);
                    throw new Error(`Failed to get stream URL from server: ${err instanceof Error ? err.message : String(err)}`);
                }
            } else {
                if (_nativeAudioUsed) {
                    try {
                        audioPath = await audioResolvePath(audioPath, track.id);
                        track.local_src = audioPath;
                    } catch (err) {
                        console.error('[Player] Failed to resolve server track path:', err);
                        throw new Error(`Failed to download/resolve track from server: ${err instanceof Error ? err.message : String(err)}`);
                    }
                } else {
                    try {
                        audioPath = await audioGetStreamUrl(audioPath, track.id);
                    } catch (err) {
                        console.error('[Player] Failed to get server stream URL:', err);
                        throw new Error(`Failed to get stream URL from server: ${err instanceof Error ? err.message : String(err)}`);
                    }
                }
            }
        }
        if (sessionId !== _currentSessionId || loadAbort.signal.aborted) return;

        if (!audioPath && (track as any).stream_url) {
            audioPath = (track as any).stream_url;
        }

        if (!audioPath && track.external_id && (track.external_id.startsWith('http://') || track.external_id.startsWith('https://'))) {
            audioPath = track.external_id;
        }

        if (!audioPath && track.source_type && track.external_id) {
            audioPath = `${track.source_type}://${track.external_id}`;
        }

        // Cross-Provider Metadata-to-Stream Handoff:
        // If track is a catalog track (e.g. from metadata provider with a 30s preview URL or without direct audio stream),
        // attempt to resolve a full-length audio stream via active StreamProviders!
        const fullStreamUrl = await _resolveCatalogStream(track, audioPath);
        if (sessionId !== _currentSessionId || loadAbort.signal.aborted) return;
        if (fullStreamUrl) {
            audioPath = fullStreamUrl;
            if (trackForPlugins !== track) {
                if (track.format) trackForPlugins.format = track.format;
                if (track.bitrate) trackForPlugins.bitrate = track.bitrate;
            }
            _syncCurrentTrackStream(track.id, fullStreamUrl, track);
        }

        // never play a catalog preview from the library: full stream or skip
        if (!track.local_src && _looksLikePreviewUrl(audioPath, track)) {
            if (++_autoSkipCount > 5) {
                addToast('No playable stream found for the queued tracks', 'error');
                isPlaying.set(false);
                return;
            }
            addToast(`No full stream found for "${track.title}" — skipping`, 'warning');
            nextTrack();
            return;
        }

        const runtime = pluginStore.getRuntime();
        const pathKind = audioPath ? classifyAudioPath(audioPath) : 'local';
        const streaming = isStreaming(track) || !!(track as any).stream_url || pathKind === 'stream' || pathKind === 'custom-scheme';
        bufferedProgress.set(streaming ? 0 : 1);

        let swapped = false;
        if (startTime === 0 && !_nativeAudioUsed) {
            swapped = await html5SwapPreload(track.id, sliderToAudioVolume(get(volume)));
            if (sessionId !== _currentSessionId || loadAbort.signal.aborted) {
                if (swapped) html5Stop();
                return;
            }
        }

        if (swapped) {
            activeBackend.set('html5');
            console.log('[Player] HTML5 swapped from preload:', track.title);
            _scheduleHtml5Preload();
        } else {
            if (streaming) {
                if (!audioPath) {
                    throw new Error('No audio path or stream URL found for track');
                }

                await nativeAudioStop().catch(() => { });
                if (sessionId !== _currentSessionId || loadAbort.signal.aborted) return;

                let resolvedMeta: Partial<StreamSourceResult> | null = null;
                if (classifyAudioPath(audioPath) === 'custom-scheme') {
                    const { sourceType, externalId } = _extractCustomSchemeIdentity(audioPath, track);
                    let resolved: string | null = null;
                    if (runtime && sourceType && externalId) {
                        console.log(`[Player] Resolving custom scheme via runtime: ${audioPath}`);
                        const preferHttp = _nativeAudioUsed || (await detectIsIOS());
                        if (typeof (runtime as any).resolveStreamInfo === 'function') {
                            const info = await _withTimeout(
                                (runtime as any).resolveStreamInfo(sourceType, externalId, { track: trackForPlugins, preferHttp }) as Promise<Partial<StreamSourceResult> | null>,
                                STREAM_RESOLVE_TIMEOUT_MS,
                                `Stream resolver (${sourceType})`,
                            );
                            if (sessionId !== _currentSessionId || loadAbort.signal.aborted) return;
                            if (info?.url) {
                                const isHttpUrl = info.url.startsWith('http://') || info.url.startsWith('https://');
                                resolved = (preferHttp && isHttpUrl) ? info.url : (info.rawBlobUrl || info.url);
                                resolvedMeta = info;
                            }
                        } else {
                            resolved = await _withTimeout(
                                runtime.resolveStreamUrl(sourceType, externalId, { track: trackForPlugins, preferHttp }),
                                STREAM_RESOLVE_TIMEOUT_MS,
                                `Stream resolver (${sourceType})`,
                            );
                            if (sessionId !== _currentSessionId || loadAbort.signal.aborted) return;
                        }
                    }
                    if (!resolved && sourceType && externalId) {
                        console.log(`[Player] Resolving custom scheme via globalProviders: ${audioPath}`);
                        const streamRes = await _withTimeout(
                            globalProviders.resolveStream(sourceType, externalId),
                            STREAM_RESOLVE_TIMEOUT_MS,
                            `Provider stream (${sourceType})`,
                        );
                        if (sessionId !== _currentSessionId || loadAbort.signal.aborted) return;
                        if (streamRes) {
                            if (typeof streamRes === 'string') {
                                resolved = streamRes;
                            } else {
                                const preferHttp = _nativeAudioUsed || (await detectIsIOS());
                                const isHttpUrl = !!streamRes.url && (streamRes.url.startsWith('http://') || streamRes.url.startsWith('https://'));
                                resolved = (preferHttp && isHttpUrl) ? streamRes.url! : (streamRes.rawBlobUrl || streamRes.url);
                                resolvedMeta = streamRes;
                            }
                        }
                    }
                    if (!resolved && globalProviders.getAllStreamProviders().length > 0) {
                        console.log(`[Player] Resolving custom scheme via query handoff: ${audioPath}`);
                        const queryStream = await _withTimeout(
                            globalProviders.resolveTrackStream(track as any),
                            STREAM_RESOLVE_TIMEOUT_MS,
                            'Query stream handoff',
                        );
                        if (sessionId !== _currentSessionId || loadAbort.signal.aborted) return;
                        if (queryStream && queryStream.isFullStream && queryStream.url) {
                            const preferHttp = _nativeAudioUsed || (await detectIsIOS());
                            const isHttpUrl = queryStream.url.startsWith('http://') || queryStream.url.startsWith('https://');
                            resolved = (preferHttp && isHttpUrl) ? queryStream.url : (queryStream.rawBlobUrl || queryStream.url);
                            resolvedMeta = queryStream;
                        }
                    }
                    if (resolved) {
                        _applyInferredStreamAudioInfo(trackForPlugins, resolvedMeta?.url || resolved, resolvedMeta);
                        (track as any).stream_url = resolved;
                        if (resolvedMeta?.headers) {
                            (track as any).stream_headers = resolvedMeta.headers;
                            (trackForPlugins as any).stream_headers = resolvedMeta.headers;
                        }
                        _syncCurrentTrackStream(track.id, resolved, trackForPlugins);
                        audioPath = resolved;
                    } else {
                        throw new Error(`Failed to resolve stream URL for ${sourceType}`);
                    }
                } else {
                    const directStreamHint: Partial<StreamSourceResult> | undefined =
                        trackForPlugins !== track && (track.format || track.bitrate)
                            ? {
                                  format: track.format ?? undefined,
                                  bitrate: track.bitrate ?? undefined,
                              }
                            : (trackForPlugins.format || trackForPlugins.bitrate)
                              ? {
                                    format: trackForPlugins.format ?? undefined,
                                    bitrate: trackForPlugins.bitrate ?? undefined,
                                }
                              : undefined;
                    _applyInferredStreamAudioInfo(trackForPlugins, audioPath, directStreamHint);
                    _syncCurrentTrackStream(track.id, audioPath, trackForPlugins);
                }

                // Re-check after custom-scheme resolution in case a metadata plugin resolved to a 30s preview URL
                if (!track.local_src && _looksLikePreviewUrl(audioPath, track)) {
                    if (++_autoSkipCount > 5) {
                        addToast('No playable stream found for the queued tracks', 'error');
                        isPlaying.set(false);
                        updateMediaSessionPlaybackState('paused');
                        updateSmtcPlaybackState('paused');
                        return;
                    }
                    addToast(`No full stream found for "${track.title}" — skipping`, 'warning');
                    nextTrack();
                    return;
                }

                const isRadio = track.source_type === 'radio';
                let isManifestOrBlob = _isManifestOrBlobStream(audioPath, resolvedMeta?.format || trackForPlugins.format || track.format);
                let isNativeUnsupported = _isNativeUnsupportedStream(audioPath);
                let isHttpStream = audioPath.startsWith('http://') || audioPath.startsWith('https://');

                const configureNativePlaybackAfterStart = async (): Promise<boolean> => {
                    if (sessionId !== _currentSessionId || loadAbort.signal.aborted) return false;
                    activeBackend.set('native');

                    const eqState = get(equalizer);
                    nativeAudioSetEq({
                        enabled: eqState.enabled,
                        bands: toNativeBands(eqState.bands),
                        preamp_db: eqState.preampDb,
                    }).catch(() => { });

                    const vol = sliderToAudioVolume(get(volume));
                    await nativeAudioSetVolume(vol);
                    if (sessionId !== _currentSessionId || loadAbort.signal.aborted || get(activeBackend) !== 'native') return false;

                    if (startTime > 0 && track.duration) {
                        await nativeAudioSeek(startTime / track.duration);
                        if (sessionId !== _currentSessionId || loadAbort.signal.aborted || get(activeBackend) !== 'native') return false;
                    }

                    _schedulePreload();
                    _nativeErrCount = 0;
                    return true;
                };

                const initialHeaders =
                    resolvedMeta?.headers ??
                    (trackForPlugins as any).stream_headers ??
                    (track as any).stream_headers;
                let playedViaNative = false;
                let recordedNativeThrowFallback = false;
                if (_nativeAudioUsed && isHttpStream && !isRadio && !isManifestOrBlob && !isNativeUnsupported) {
                    // Use StreamFallbackManager for unified retry/fallback with exponential backoff
                    try {
                        await streamFallbackManager.tryWithFallback(
                            track.id,
                            audioPath,
                            async () => {
                                html5Stop();
                                await _registerTrackStreamHeaders(audioPath, initialHeaders);
                                await nativeAudioPlay(audioPath, track.id, resolveTrackReplayGainDb(track.id, (track as any).replay_gain_db ?? null));
                                if (!(await configureNativePlaybackAfterStart())) {
                                    throw new Error('configureNativePlaybackAfterStart returned false');
                                }
                                playedViaNative = true;
                                console.log('[Player] Unified native stream playback started:', track.title);
                            },
                            async () => {
                                // Fallback: refresh stream and try native once more
                                console.warn('[Player] Native stream playback failed, refreshing stream for fallback');                                const refreshed = await _refreshStreamForNativeRetry(trackForPlugins, audioPath);                                if (sessionId !== _currentSessionId || loadAbort.signal.aborted) {
                                    throw new Error('Session aborted during fallback');                                }
                                if (!refreshed?.url) {
                                    throw new Error('Stream refresh returned no URL');                                }
                                audioPath = refreshed.url;                                (track as any).stream_url = refreshed.url;                                if (refreshed.headers) {                                    (track as any).stream_headers = refreshed.headers;                                }                                isHttpStream = audioPath.startsWith('http://') || audioPath.startsWith('https://');                                isManifestOrBlob = _isManifestOrBlobStream(audioPath, refreshed.meta?.format || trackForPlugins.format || track.format);                                isNativeUnsupported = _isNativeUnsupportedStream(audioPath);                                                                if (!isHttpStream || isManifestOrBlob || isNativeUnsupported) {                                    throw new Error('Refreshed stream not suitable for native playback');                                }
                                await _registerTrackStreamHeaders(audioPath, refreshed.headers);                                await nativeAudioPlay(audioPath, track.id, resolveTrackReplayGainDb(track.id, (track as any).replay_gain_db ?? null));                                if (!(await configureNativePlaybackAfterStart())) {                                    throw new Error('configureNativePlaybackAfterStart returned false on fallback');                                }                                playedViaNative = true;                                console.log('[Player] Unified native stream playback recovered on fallback:', track.title);                            }                        );                    } catch (err) {
                        if (sessionId !== _currentSessionId || loadAbort.signal.aborted) return;
                        console.warn('[Player] Native stream playback failed after all fallbacks, falling back to HTML5:', err);
                        recordStreamFallback('native-throw', trackForPlugins, audioPath, String(err));
                        recordedNativeThrowFallback = true;                    }
                    if (playedViaNative && get(activeBackend) !== 'native') return;
                }

                if (!playedViaNative) {
                    if (!recordedNativeThrowFallback) {
                        const skipReason: StreamFallbackReason = !_nativeAudioUsed
                            ? 'native-disabled'
                            : isRadio
                              ? 'radio'
                              : isManifestOrBlob
                                ? 'manifest-or-blob'
                                : isNativeUnsupported
                                  ? 'he-aac-unsupported'
                                  : 'non-http';
                        recordStreamFallback(skipReason, trackForPlugins, audioPath);
                    }
                    console.log(
                        `[Player] Routing stream to HTML5: nativeUsed=${_nativeAudioUsed}, isHttpStream=${isHttpStream}, isRadio=${isRadio}, isManifestOrBlob=${isManifestOrBlob}, isNativeUnsupported=${isNativeUnsupported}`,
                    );
                    if (isHttpStream) {
                        await _registerTrackStreamHeaders(
                            audioPath,
                            (track as any).stream_headers ?? initialHeaders,
                        );
                    }
                    activeBackend.set('html5');
                    await html5Play(audioPath, sliderToAudioVolume(get(volume)), startTime, resolveTrackReplayGainDb(track.id, (track as any).replay_gain_db ?? null));
                    if (sessionId !== _currentSessionId || loadAbort.signal.aborted) {
                        html5Stop();
                        return;
                    }
                    console.log('[Player] HTML5 streaming started:', track.title);
                    _scheduleHtml5Preload();
                }

            } else {
                if (!audioPath) {
                    throw new Error('No local audio path found for track');
                }

                if (_nativeAudioUsed) {
                    html5Stop();

                    console.log('[Player] Invoking nativeAudioPlay for track:', track.id);

                    try {
                        await nativeAudioPlay(audioPath, track.id, resolveTrackReplayGainDb(track.id, (track as any).replay_gain_db ?? null));
                        console.log('[Player] nativeAudioPlay resolved OK');
                    } catch (nativeErr) {
                        console.error('[Player] nativeAudioPlay rejected for track:', track.id, nativeErr);
                        throw nativeErr;
                    }
                    if (sessionId !== _currentSessionId || loadAbort.signal.aborted) return;
                    activeBackend.set('native');

                    const eqState = get(equalizer);
                    nativeAudioSetEq({
                        enabled: eqState.enabled,
                        bands: toNativeBands(eqState.bands),
                        preamp_db: eqState.preampDb,
                    }).catch(() => { });

                    const vol = sliderToAudioVolume(get(volume));
                    await nativeAudioSetVolume(vol);
                    if (sessionId !== _currentSessionId || loadAbort.signal.aborted || get(activeBackend) !== 'native') return;

                    if (startTime > 0 && track.duration) {
                        await nativeAudioSeek(startTime / track.duration);
                        if (sessionId !== _currentSessionId || loadAbort.signal.aborted || get(activeBackend) !== 'native') return;
                    }

                    _schedulePreload();
                    _nativeErrCount = 0;
                    console.log('[Player] Native playback started:', track.title);
                } else {
                    activeBackend.set('html5');
                    await html5Play(convertFileSrc(audioPath), sliderToAudioVolume(get(volume)), startTime, resolveTrackReplayGainDb(track.id, (track as any).replay_gain_db ?? null));
                    if (sessionId !== _currentSessionId || loadAbort.signal.aborted) {
                        html5Stop();
                        return;
                    }
                    console.log('[Player] Local playback started via HTML5:', track.title);
                    _scheduleHtml5Preload();
                }
            }
        }

        if (sessionId !== _currentSessionId || loadAbort.signal.aborted) return;

        resetCrossfadeFlags();
        currentTrack.set(trackForPlugins);
        currentTime.set(startTime);
        duration.set(track.duration || 0);
        isPlaying.set(true);
        _autoSkipCount = 0;
        if (!fromErrorSkip && !_awaitingNativeStreamReady && !isIosAvPlayerActive()) {
            _errorSkipCount = 0;
        }

        if (get(activeBackend) === 'native') {
            if (!_awaitingNativeStreamReady) {
                _startReckoning(startTime);
            }
        } else if (get(activeBackend) === 'html5') {
            // Re-commit metadata after duration.set() and html5Play() so iOS
            // MPNowPlayingInfoCenter refreshes lock-screen metadata when AVPlayer starts.
            updateMediaSessionMetadata(trackForPlugins).catch(() => { });
            updateSmtcMetadata(trackForPlugins, direction).catch(() => { });
        }

        updateMediaSessionPlaybackState('playing');
        updateMediaSessionPosition();
        updateSmtcPlaybackState('playing');
        broadcastState(true);

    } catch (err) {
        if (sessionId !== _currentSessionId || loadAbort.signal.aborted) {
            console.log('[Player] Ignoring error from superseded playback session');
            return;
        }
        // If a cached local_src file was deleted/unmounted, retry once without local_src so server/stream tracks recover
        if (!skipLocalSrc && track.local_src && track.path && track.path !== track.local_src) {
            console.warn('[Player] Cached local_src failed, retrying from source path:', track.local_src);
            track.local_src = undefined;
            await playTrack(track, true, startTime, direction);
            return;
        }
        console.error('[Player] Playback failed:', err);
        console.error('[Player] Playback failed type:', typeof err);
        console.error('[Player] Playback failed JSON:', JSON.stringify(err));
        isPlaying.set(false);
        activeBackend.set('none');
        updateMediaSessionPlaybackState('paused');
        updateSmtcPlaybackState('paused');
        const errMsg = err instanceof Error ? err.message : String(err);
        if (direction === 'next') {
            trySkipOnPlaybackError(errMsg);
        } else {
            _errorSkipCount = 0;
            addToast(`Playback failed: ${errMsg}`, 'error');
        }
    } finally {
        if (sessionId === _currentSessionId && !_awaitingNativeStreamReady) {
            isTrackLoading.set(false);
        }
    }
}

/**
 * resolves a bare track id to a full track and plays it =>
 * needed because playTrack() reads track.local_src/path/source_type directly from the object it's given 
 * (not just from its own internal getFullTrack() call)
 * so a minimal {id} stub isn't enough to actually resolve audio
 * used by android auto's onPlayFromMediaId,
 * where all we're handed is the "track:<id>" media id of whatever the user tapped
 */
export async function playTrackById(trackId: number): Promise<void> {
    const track = await getFullTrack(trackId, true);
    if (!track) {
        console.warn('[Player] playTrackById: no track found for id', trackId);
        return;
    }
    // a media-id tap has no queue/context of its own 
    // (android auto's onPlayFromMediaId only gives us the tapped id, not which list it came from) => 
    // mirror resolve_playback_context on the rust side and
    // build the queue from the track's own album, 
    // falling back to a single-track queue when it has none
    let queueTracks = [track];
    let index = 0;
    if (track.album_id != null) {
        try {
            const albumTracks = await getTracksByAlbum(track.album_id);
            const pos = albumTracks.findIndex((t) => t.id === track.id);
            if (pos !== -1) {
                queueTracks = albumTracks;
                index = pos;
            }
        } catch (err) {
            console.warn('[Player] playTrackById: album lookup failed, falling back to single-track queue', err);
        }
    }
    playTracks(queueTracks, index);
}

export function playTracks(
    tracks: Track[],
    startIndex: number = 0,
    context?: PlaybackContext,
    options?: { shuffle?: boolean }
): void {
    if (options?.shuffle !== undefined && get(shuffle) !== options.shuffle) {
        shuffle.set(options.shuffle);
        if (isTauri()) {
            invoke('player_set_shuffle_mode', { enabled: options.shuffle }).catch(console.error);
        }
        updateSmtcPlaybackState(get(isPlaying) ? 'playing' : 'paused', { shuffle: options.shuffle });
        broadcastState(true);
    }

    const safeStart = tracks.length === 0
        ? 0
        : Math.max(0, Math.min(startIndex, tracks.length - 1));
    const currentQueue = get(queue);

    let isSameQueue = false;

    if (tracks.length === currentQueue.length) {
        if (tracks.length === 0) {
            isSameQueue = true;
        } else {
            if (tracks[0].id === currentQueue[0].id &&
                tracks[tracks.length - 1].id === currentQueue[currentQueue.length - 1].id) {
                isSameQueue = tracks.every((t, i) => t.id === currentQueue[i].id);
            }
        }
    }

    if (!isSameQueue) {
        queue.set(tracks);
    }

    queueIndex.set(safeStart);
    userQueueCount.set(0);

    playbackContext.set(context ?? null);
    if (context) {
        recordRecentPlayContext(context);
    }

    if (tracks.length === 0) {
        shuffledIndices.set([]);
        shuffledIndex.set(0);
        smartShuffleGeneration++;
    } else if (get(shuffle)) {
        const allIndices = tracks.map((_, i) => i);
        const otherIndices = allIndices.filter(i => i !== safeStart);
        const shuffledOthers = shuffleArray(otherIndices);
        const newShuffledIndices = [safeStart, ...shuffledOthers];

        console.log(`Regenerating shuffle with forced start: ${safeStart}`);
        shuffledIndices.set(newShuffledIndices);
        shuffledIndex.set(0);
        void scheduleSmartShuffleUpgrade(tracks, safeStart);
    } else {
        smartShuffleGeneration++;
    }

    pluginEvents.emit('queueChange', { queue: tracks, index: safeStart });
    syncPlayerQueue();

    if (tracks.length > 0 && safeStart < tracks.length) {
        playTrack(tracks[safeStart]);
    }
}

export async function togglePlay(): Promise<void> {
    if (get(isTrackLoading)) {
        // Cancel an in-flight load rather than calling pause()/resume() on an unready element
        ++_currentSessionId;
        _activeLoadAbort?.abort();
        _awaitingNativeStreamReady = false;
        isTrackLoading.set(false);
        isPlaying.set(false);
        activeBackend.set('none');
        html5Stop();
        nativeAudioStop().catch(() => { });
        return;
    }
    if (get(isPlaying)) {
        await pause();
    } else {
        await resume();
    }
}

export async function pause(): Promise<void> {
    if (get(activeBackend) === 'remote') {
        const targetId = get(activeRemoteDevice);
        if (targetId) {
            sendRemoteCommand(targetId, 'pause');
        }
        return;
    }

    try {
        if (get(activeBackend) === 'html5') {
            html5Pause();
        } else if (get(activeBackend) === 'native') {
            _awaitingNativeStreamReady = false;
            await nativeAudioPause();
            _stopReckoning(get(currentTime));
        }
        isPlaying.set(false);
        updateMediaSessionPlaybackState('paused');
        updateSmtcPlaybackState('paused');
        broadcastState(true);
    } catch (err) {
        console.error('[Player] Pause failed:', err);
    }
}

export function dismissPlayer(): void {
    ++_currentSessionId;
    _activeLoadAbort?.abort();
    _activeLoadAbort = null;
    if (_crossfadeRetryTimer) {
        clearTimeout(_crossfadeRetryTimer);
        _crossfadeRetryTimer = null;
    }

    _stopReckoning();
    _stopHtml5Ticker();
    resetCrossfadeFlags();

    const backend = get(activeBackend);
    _awaitingNativeStreamReady = false;
    activeBackend.set('none');
    isTrackLoading.set(false);
    isPlaying.set(false);
    currentTrack.set(null);
    currentTime.set(0);
    duration.set(0);
    bufferedProgress.set(0);

    if (backend === 'html5') {
        html5Stop();
    } else if (backend === 'native') {
        nativeAudioStop().catch(() => { });
    }

    updateMediaSessionPlaybackState('none');
    updateSmtcPlaybackState('paused');
    if (typeof navigator !== 'undefined' && 'mediaSession' in navigator) {
        try { navigator.mediaSession.metadata = null; } catch (_) { }
    }
    broadcastState(true);
}

export async function resume(): Promise<void> {
    if (get(activeBackend) === 'remote') {
        const targetId = get(activeRemoteDevice);
        if (targetId) {
            sendRemoteCommand(targetId, 'resume');
        }
        return;
    }

    try {
        if (get(isTrackLoading)) return;
        const track = get(currentTrack);
        if (!track) return;

        if (get(currentTime) >= get(duration) && get(duration) > 0) {
            syncPlayerQueue();
            await playTrack(track);
        } else if (get(activeBackend) === 'none') {
            syncPlayerQueue();
            await playTrack(track, false, get(currentTime));
        } else if (get(activeBackend) === 'html5') {
            await html5Resume();
            isPlaying.set(true);
            updateMediaSessionPlaybackState('playing');
            _scheduleHtml5Preload();
        } else if (get(activeBackend) === 'native') {
            await nativeAudioResume();
            isPlaying.set(true);
            updateMediaSessionPlaybackState('playing');
            _startReckoning(get(currentTime));
        }
        updateSmtcPlaybackState('playing');
        updateMediaSessionPosition();
        broadcastState(true);
    } catch (err) {
        console.error('[Player] Resume failed:', err);
    }
}

export function nextTrack(): void {
    if (get(activeBackend) === 'remote') {
        const targetId = get(activeRemoteDevice);
        if (targetId) {
            sendRemoteCommand(targetId, 'next');
        }
        return;
    }

    const q = get(queue);
    const settings = get(appSettings);

    if (q.length === 0) {
        if (settings.autoplay) playRandomFromLibrary();
        return;
    }

    if (!isTauri()) {
        const nextIdx = _advanceQueueIndex(false);
        if (nextIdx !== null && q[nextIdx]) {
            queueIndex.set(nextIdx);
            playTrack(q[nextIdx], false, 0, 'next').catch(console.error);
        } else if (settings.autoplay) {
            playRandomFromLibrary();
        } else {
            _stopAtQueueEnd();
        }
        return;
    }

    // Tauri: ALWAYS delegate to Rust for queue navigation.
    // Rust's player.rs owns the generation counter and is the single source of truth
    // for queue position. JS must not manipulate queueIndex/shuffledIndex locally
    // for Tauri paths - the directive handler will apply the authoritative state.
    playerAdvance('next').catch(console.error);
}

function playRandomFromLibrary(): void {
    const allTracks = get(libraryTracks);
    if (allTracks.length === 0) {
        isPlaying.set(false);
        return;
    }

    const current = get(currentTrack);
    let availableTracks = allTracks;

    if (current && allTracks.length > 1) {
        availableTracks = allTracks.filter(t => t.id !== current.id);
    }

    const randomIndex = Math.floor(Math.random() * availableTracks.length);
    const randomTrack = availableTracks[randomIndex];

    queue.update(q => [...q, randomTrack]);
    const newQueue = get(queue);
    queueIndex.set(newQueue.length - 1);
    syncPlayerQueue();

    playTrack(randomTrack);
}

export async function previousTrack(): Promise<void> {
    if (get(activeBackend) === 'remote') {
        const targetId = get(activeRemoteDevice);
        if (targetId) {
            sendRemoteCommand(targetId, 'previous');
        }
        return;
    }

    const q = get(queue);
    if (q.length === 0) return;

    // restarting current track vs actually going back is a position based ui decision => it stays here
    // only the actual backward movement through the queue is delegated to player.rs
    try {
        const pos = get(currentTime);

        if (pos > 3) {
            if (get(activeBackend) === 'html5') {
                html5Seek(0);
            } else if (get(activeBackend) === 'native') {
                await nativeAudioSeek(0);
            }
            return;
        }
    } catch (err) {
        console.error('[Player] Restart track failed:', err);
    }

    if (!isTauri()) {
        if (get(shuffle)) {
            const shufIndices = get(shuffledIndices);
            let shufIdx = get(shuffledIndex) - 1;
            if (shufIdx < 0) {
                shufIdx = get(repeat) === 'all' ? shufIndices.length - 1 : 0;
            }
            const targetIdx = shufIndices[shufIdx] ?? 0;
            shuffledIndex.set(shufIdx);
            queueIndex.set(targetIdx);
            if (q[targetIdx]) playTrack(q[targetIdx], false, 0, 'previous').catch(console.error);
        } else {
            let prevIdx = get(queueIndex) - 1;
            if (prevIdx < 0) {
                prevIdx = get(repeat) === 'all' ? q.length - 1 : 0;
            }
            queueIndex.set(prevIdx);
            if (q[prevIdx]) playTrack(q[prevIdx], false, 0, 'previous').catch(console.error);
        }
        return;
    }

    // Tauri: ALWAYS delegate to Rust for queue navigation.
    // Rust's player.rs owns the generation counter and is the single source of truth
    // for queue position. JS must not manipulate queueIndex/shuffledIndex locally
    // for Tauri paths - the directive handler will apply the authoritative state.
    playerAdvance('previous').catch(console.error);
}

export async function seek(position: number, previousPositionOverride?: number): Promise<void> {
    if (get(activeBackend) === 'remote') {
        const targetId = get(activeRemoteDevice);
        if (targetId) {
            throttledRemoteCommand(targetId, 'seek', { position }, 100);
        }
        return;
    }

    try {
        const dur = get(duration);
        // most callers (keyboard shortcuts, SMTC initiated seeks) don't mutate currentTime themselves before calling this
        // so reading the store directly is correct for them
        // PlayerBar's drag handler is the exception - it sets currentTime immediately for smooth visual feedback (see its own comment) before this function ever runs
        // so it passes the true "before" value explicitly instead
        // without this, direction detection would silently break for whichever backend happens to run this function synchronously
        // html5 has no await point before the call site below
        // so PlayerBar's own mutation - if it happened first - would already be visible here
        const previousSecs = previousPositionOverride ?? get(currentTime);
        const targetSecs = position * dur;
        let didSeek = false;

        if (get(activeBackend) === 'html5') {
            html5Seek(position);
            didSeek = true;
        } else if (get(activeBackend) === 'native') {
            _stopReckoning(targetSecs);
            currentTime.set(targetSecs);
            await nativeAudioSeek(position);
            if (get(isPlaying)) {
                _startReckoning(targetSecs);
            } else {
                _stopReckoning(targetSecs);
                currentTime.set(targetSecs);
            }
            didSeek = true;
        }

        if (didSeek) {
            updateMediaSessionPosition();
            const seekDirection = targetSecs > previousSecs ? 'forward'
                : targetSecs < previousSecs ? 'backward'
                    : undefined;
            updateSmtcPlaybackState(get(isPlaying) ? 'playing' : 'paused', { seekDirection });
            broadcastState(true);
            pluginEvents.emit('seeked', { currentTime: targetSecs, duration: dur });
        }
    } catch (err) {
        console.error('[Player] Seek failed:', err);
    }
}

export async function setVolume(sliderValue: number): Promise<void> {
    const clamped = Math.max(0, Math.min(1, Number.isFinite(sliderValue) ? sliderValue : 0.7));
    if (get(activeBackend) === 'remote') {
        const targetId = get(activeRemoteDevice);
        if (targetId) {
            throttledRemoteCommand(targetId, 'volume', { volume: clamped }, 100);
        }
        return;
    }

    localVolume.set(clamped);
    volume.set(clamped);
    const vol = sliderToAudioVolume(clamped);

    try {
        html5SetVolume(vol);
        if (_nativeAudioUsed) {
            await nativeAudioSetVolume(vol);
        }
    } catch (err) {
        console.error('[Player] Volume set failed:', err);
    }
    invoke('smtc_set_volume', { level: vol }).catch(() => { });
    broadcastState(true);
}

let smartShuffleGeneration = 0;
const SMART_SHUFFLE_TIMEOUT_MS = 300;

async function scheduleSmartShuffleUpgrade(targetQueue: Track[], anchorIndex: number): Promise<void> {
    const gen = ++smartShuffleGeneration;
    if (!get(appSettings).smartShuffle || targetQueue.length < 5) {
        return;
    }

    const trackIds = targetQueue
        .map(t => t.id)
        .filter((id): id is number => typeof id === 'number' && Number.isFinite(id));

    let affinities: TrackAffinity[] = [];
    if (trackIds.length > 0) {
        let timeoutId: ReturnType<typeof setTimeout> | undefined;
        try {
            if (isTauri()) {
                // Tauri: use native affinity database
                affinities = await Promise.race([
                    invoke<TrackAffinity[]>('get_track_affinity', { trackIds }),
                    new Promise<TrackAffinity[]>((_, reject) => {
                        timeoutId = setTimeout(
                            () => reject(new Error('smart shuffle affinity timeout')),
                            SMART_SHUFFLE_TIMEOUT_MS,
                        );
                    }),
                ]);
            } else {
                // Non-Tauri (web, iOS, Android): use local heuristic or uniform
                // For now, return empty affinities to fall back to weighted shuffle with default weights
                affinities = [];
            }
        } catch {
            return;
        } finally {
            if (timeoutId !== undefined) clearTimeout(timeoutId);
        }
    }

    if (gen !== smartShuffleGeneration || !get(shuffle) || !get(appSettings).smartShuffle) {
        return;
    }
    const currentQueue = get(queue);
    if (currentQueue.length !== targetQueue.length || currentQueue[0]?.id !== targetQueue[0]?.id) {
        return;
    }

    const currentAnchor = get(queueIndex);
    const safeAnchor = currentAnchor >= 0 && currentAnchor < currentQueue.length ? currentAnchor : anchorIndex;
    const smartOrder = buildSmartOrder(currentQueue, safeAnchor, affinities);
    shuffledIndices.set(smartOrder);
    const ptr = smartOrder.indexOf(safeAnchor);
    shuffledIndex.set(ptr !== -1 ? ptr : 0);
    syncPlayerQueue();
    broadcastState(true);
}

export function toggleShuffle(): void {
    if (get(activeBackend) === 'remote') {
        const targetId = get(activeRemoteDevice);
        if (targetId) {
            sendRemoteCommand(targetId, 'shuffle', { shuffle: !get(shuffle) });
        }
        return;
    }

    let enabledAfter = false;
    shuffle.update(s => {
        const newState = !s;
        enabledAfter = newState;

        if (newState) {
            const q = get(queue);
            const currentIdx = get(queueIndex);
            const uCount = get(userQueueCount);

            if (q.length === 0) {
                shuffledIndices.set([]);
                shuffledIndex.set(0);
            } else {
                const safeCurrent = currentIdx >= 0 && currentIdx < q.length ? currentIdx : 0;
                const priorityIndices: number[] = [];
                for (let offset = 1; offset <= uCount; offset++) {
                    const pIdx = safeCurrent + offset;
                    if (pIdx < q.length) priorityIndices.push(pIdx);
                }
                const prioritySet = new Set<number>([safeCurrent, ...priorityIndices]);
                const remainingIndices = q
                    .map((_, i) => i)
                    .filter(i => !prioritySet.has(i));
                const shuffled = [safeCurrent, ...priorityIndices, ...shuffleArray(remainingIndices)];

                console.log('Regenerating shuffle in toggleShuffle');
                shuffledIndices.set(shuffled);
                shuffledIndex.set(0);
            }
        }

        return newState;
    });
    broadcastState(true);
    updateSmtcPlaybackState(get(isPlaying) ? 'playing' : 'paused', { shuffle: get(shuffle) });
    
    // Tauri: delegate shuffle mode to Rust, including shuffle order
    if (isTauri()) {
        const newShuffle = get(shuffle);
        invoke('player_set_shuffle_mode', { enabled: newShuffle }).catch(console.error);
        if (newShuffle) {
            invoke('player_set_shuffle_indices', { 
                indices: get(shuffledIndices), 
                current_index: get(shuffledIndex) 
            }).catch(console.error);
        }
    }
    
    syncPlayerQueue();
    if (enabledAfter) {
        void scheduleSmartShuffleUpgrade(get(queue), get(queueIndex));
    } else {
        smartShuffleGeneration++;
    }
}

export function cycleRepeat(): void {
    if (get(activeBackend) === 'remote') {
        const targetId = get(activeRemoteDevice);
        if (targetId) {
            const r = get(repeat);
            const next = r === 'none' ? 'all' : r === 'all' ? 'one' : 'none';
            sendRemoteCommand(targetId, 'repeat', { repeat: next });
        }
        return;
    }

    repeat.update(r => {
        const next = r === 'none' ? 'all' : r === 'all' ? 'one' : 'none';
        if (get(activeBackend) === 'native') {
            nativeAudioSetRepeatOne(next === 'one').catch(console.error);
        }
        return next;
    });
    broadcastState(true);
    
    // Tauri: delegate repeat mode to Rust
    if (isTauri()) {
        const rustRepeat = get(repeat) === 'none' ? 'off' : get(repeat);
        invoke('player_set_repeat_mode', { mode: rustRepeat }).catch(console.error);
    }
    
    syncPlayerQueue();
    const currentRepeat = get(repeat);
    const repeatMode = currentRepeat === 'none' ? 'off' : currentRepeat;
    if (get(activeBackend) === 'html5') {
        if (currentRepeat === 'one') {
            iosAudioClearNext();
        } else {
            _scheduleHtml5Preload();
        }
    }
    updateSmtcPlaybackState(get(isPlaying) ? 'playing' : 'paused', { repeatMode });
}

export function playFromQueue(index: number): void {
    const q = get(queue);
    const currentIdx = get(queueIndex);
    const userCount = get(userQueueCount);

    if (index >= 0 && index < q.length) {
        if (get(shuffle)) {
            const sIndices = get(shuffledIndices);
            const curShufPos = get(shuffledIndex);
            const targetShufPos = sIndices.indexOf(index);
            if (targetShufPos !== -1) {
                const userQueueEnd = curShufPos + 1 + userCount;
                if (targetShufPos > curShufPos && targetShufPos <= userQueueEnd) {
                    const skipped = targetShufPos - curShufPos;
                    userQueueCount.update(c => Math.max(0, c - skipped));
                } else if (targetShufPos > userQueueEnd || targetShufPos < curShufPos) {
                    userQueueCount.set(0);
                }
            } else {
                userQueueCount.set(0);
            }
        } else {
            const userQueueEnd = currentIdx + 1 + userCount;
            if (index > currentIdx && index <= userQueueEnd) {
                const skipped = index - currentIdx;
                userQueueCount.update(c => Math.max(0, c - skipped));
            } else if (index > userQueueEnd || index < currentIdx) {
                userQueueCount.set(0);
            }
        }

        if (!isTauri()) {
            queueIndex.set(index);
            playTrack(q[index]);

            if (get(shuffle)) {
                const ptr = get(shuffledIndices).indexOf(index);
                if (ptr !== -1) {
                    shuffledIndex.set(ptr);
                }
            }

            syncPlayerQueue();
        } else {
            // Tauri: delegate to Rust for queue position change
            // player.rs will emit an Advance directive with the new index
            // The directive handler will update queueIndex/shuffledIndex authoritatively
            playerSetCurrent(index).catch(console.error);
            playTrack(q[index]);
        }
    }
}

// ─── Track-end handlers ───────────────────────────────────────────────────────

function _scrobblePrev(track: Track, durationPlayed: number): void {
    if (get(appSettings).offlineMode) return;
    const trackDuration = track.duration ?? 0;
    if (get(appSettings).listenBrainzEnabled && trackDuration > 0) {
        const threshold = Math.min(Math.floor(trackDuration / 2), 240);
        if (durationPlayed >= threshold) {
            submitListenbrainzListen(
                track.artist ?? 'Unknown Artist',
                track.title ?? 'Unknown',
                track.album,
                track.duration,
                false,
            ).catch(e => console.warn('[ListenBrainz] Scrobble failed:', e));
        }
    }
    if (get(appSettings).lastFmEnabled && trackDuration > 0) {
        const threshold = Math.min(Math.floor(trackDuration / 2), 240);
        if (durationPlayed >= threshold) {
            submitLastfmScrobble(
                track.artist ?? 'Unknown Artist',
                track.title ?? 'Unknown',
                track.album,
                track.duration,
            ).catch(e => console.warn('[Last.fm] Scrobble failed:', e));
        }
    }
    // Subsonic scrobble — fire-and-forget on listen completion
    if (track.source_type === 'subsonic' && track.external_id) {
        import('$lib/stores/subsonic').then(({ subsonicScrobble }) => {
            subsonicScrobble(track.external_id!, true).catch(
                e => console.warn('[Subsonic] Scrobble failed:', e)
            );
        });
    }
}

export function handleTrackEnd(): void {
    // HTML5 only : native's natural end path goes straight through :
    // worker.rs's event fan out => player.rs -+=> the Advance/QueueExhausted directive handler above
    const track = get(currentTrack);
    if (track && _playStartTime > 0) {
        const durationPlayed = Math.floor((Date.now() - _playStartTime) / 1000);
        if (durationPlayed > 5) {
            recordTrackPlay(track.id, track.album_id ?? null, durationPlayed);
            _scrobblePrev(track, durationPlayed);
        }
        _playStartTime = 0;
    }

    if (get(repeat) === 'one' && track) {
        console.log('[Player] Repeat one: restarting current track');
        playTrack(track).catch(console.error);
        return;
    }

    if (_sleepTimerCheck && _sleepTimerCheck()) {
        _sleepTimerExpire?.().catch(console.error);
        return;
    }

    if (!isTauri()) {
        const q = get(queue);
        const nextIdx = _advanceQueueIndex(false);
        if (nextIdx !== null && q[nextIdx]) {
            queueIndex.set(nextIdx);
            playTrack(q[nextIdx], false, 0, 'next').catch(console.error);
        } else if (get(appSettings).autoplay) {
            playRandomFromLibrary();
        } else {
            _stopAtQueueEnd();
        }
        return;
    }

    // report to player.rs rather than recomputing the queue index locally
    // it owns that decision
    // it will emit the resulting Advance/QueueExhausted directive back
    playerHtml5Ended().catch(console.error);
}

async function _advanceUiToTrack(track: Track): Promise<void> {
    const previousTrackObj = get(currentTrack);

    resetCrossfadeFlags();
    _playStartTime = Date.now();
    currentTrack.set(track);
    currentTime.set(0);
    duration.set(track.duration || 0);
    isPlaying.set(true);

    if (get(activeBackend) === 'native') {
        _startReckoning(0);
    } else if (get(activeBackend) === 'html5') {
        _startHtml5Ticker();
    }

    const fullTrack = await getFullTrack(track.id, true);
    const trackForPlugins = fullTrack || track;
    if (fullTrack && get(currentTrack)?.id === track.id) {
        currentTrack.set(fullTrack);
    }

    pluginEvents.emit('trackChange', { track: trackForPlugins, previousTrack: previousTrackObj });
    pluginEvents.emit('queueChange', { queue: get(queue), index: get(queueIndex) });

    await updateMediaSessionMetadata(trackForPlugins);
    updateMediaSessionPlaybackState('playing');
    updateMediaSessionPosition();
    await updateSmtcMetadata(trackForPlugins).catch(e => console.warn('[Player] SMTC metadata update failed:', e));
    updateSmtcPlaybackState('playing');
    broadcastState(true);

    _schedulePreload();
    _scheduleHtml5Preload();

    if (!get(appSettings).offlineMode) {
        if (get(appSettings).listenBrainzEnabled) {
            submitListenbrainzListen(
                track.artist ?? 'Unknown Artist',
                track.title ?? 'Unknown',
                track.album,
                track.duration,
                true,
            ).catch(e => console.warn('[ListenBrainz] Now-playing failed:', e));
        }
        if (get(appSettings).lastFmEnabled) {
            submitLastfmNowPlaying(
                track.artist ?? 'Unknown Artist',
                track.title ?? 'Unknown',
                track.album,
                track.duration,
            ).catch(e => console.warn('[Last.fm] Now-playing failed:', e));
        }
    }
}

// ─── Gapless preload ──────────────────────────────────────────────────────────

export function _schedulePreload(): void {
    if (get(activeBackend) !== 'native') return;

    const q = get(queue);
    const nextIdx = _advanceQueueIndex(true);

    if (nextIdx === null || nextIdx >= q.length) return;

    const nextTrackObj = q[nextIdx];
    if (!nextTrackObj) return;

    if (!isStreaming(nextTrackObj)) {
        const nextPath = nextTrackObj.local_src || nextTrackObj.path;
        if (!nextPath) return;

        // no setNativePreloadScheduled bookkeeping here
        // engine's own decision.next_slot (DecisionThread, rust)
        // nothing in js tracks it in parallel
        // prevents this flag going stale bug
        nativeAudioPreload(nextPath, nextTrackObj.id, resolveTrackReplayGainDb(nextTrackObj.id, (nextTrackObj as any).replay_gain_db ?? null), get(appSettings).crossfadeSeconds).catch(e => {
            console.warn('[Player] Preload failed (non-fatal):', e);
        });
        return;
    }

    // Pre-resolve & preload progressive HTTP streams (plugin/catalog/server/subsonic)
    // while the current track is actively playing so background/locked transitions on iOS
    // happen natively in Rust without waking WKWebView for JS stream resolution.
    if (nextTrackObj.source_type === 'radio') return;
    const preloadSessionId = _currentSessionId;
    (async () => {
        try {
            _ensureNumericId(nextTrackObj);
            let audioPath = nextTrackObj.local_src || (nextTrackObj as any).stream_url || nextTrackObj.path;

            if (nextTrackObj.source_type === 'server' && !nextTrackObj.local_src) {
                audioPath = get(appSettings).streamServerTracks
                    ? await audioGetStreamUrl(audioPath, nextTrackObj.id)
                    : await audioResolvePath(audioPath, nextTrackObj.id);
                if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'native') return;
            }

            if (!audioPath && (nextTrackObj as any).stream_url) {
                audioPath = (nextTrackObj as any).stream_url;
            }
            if (!audioPath && nextTrackObj.external_id && (nextTrackObj.external_id.startsWith('http://') || nextTrackObj.external_id.startsWith('https://'))) {
                audioPath = nextTrackObj.external_id;
            }
            if (!audioPath && nextTrackObj.source_type && nextTrackObj.external_id) {
                audioPath = `${nextTrackObj.source_type}://${nextTrackObj.external_id}`;
            }

            const fullStreamUrl = await _resolveCatalogStream(nextTrackObj, audioPath);
            if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'native') return;
            if (fullStreamUrl) audioPath = fullStreamUrl;
            if (!audioPath || _looksLikePreviewUrl(audioPath, nextTrackObj)) return;

            let resolvedFormat: string | null | undefined = nextTrackObj.format;
            if (classifyAudioPath(audioPath) === 'custom-scheme') {
                const runtime = pluginStore.getRuntime();
                const { sourceType, externalId } = _extractCustomSchemeIdentity(audioPath, nextTrackObj);
                const fullTrack = await getFullTrack(nextTrackObj.id, true);
                if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'native') return;
                const trackForPlugins = fullTrack || nextTrackObj;
                let resolved: string | null = null;
                let preloadMeta: Partial<StreamSourceResult> | null = null;
                if (runtime && sourceType && externalId) {
                    if (typeof (runtime as any).resolveStreamInfo === 'function') {
                        const info = await _withTimeout(
                            (runtime as any).resolveStreamInfo(sourceType, externalId, { track: trackForPlugins, preferHttp: true }) as Promise<Partial<StreamSourceResult> | null>,
                            STREAM_RESOLVE_TIMEOUT_MS,
                            `Preload stream resolver (${sourceType})`,
                        );
                        if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'native') return;
                        if (info?.url) {
                            resolved = info.url;
                            preloadMeta = info;
                            if (info.format) resolvedFormat = info.format;
                        }
                    } else {
                        resolved = await _withTimeout(
                            runtime.resolveStreamUrl(sourceType, externalId, { track: trackForPlugins, preferHttp: true }),
                            STREAM_RESOLVE_TIMEOUT_MS,
                            `Preload stream resolver (${sourceType})`,
                        );
                        if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'native') return;
                    }
                }
                if (!resolved && sourceType && externalId) {
                    const streamRes = await _withTimeout(
                        globalProviders.resolveStream(sourceType, externalId),
                        STREAM_RESOLVE_TIMEOUT_MS,
                        `Preload provider stream (${sourceType})`,
                    );
                    if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'native') return;
                    if (streamRes) {
                        if (typeof streamRes === 'string') {
                            resolved = streamRes;
                        } else {
                            resolved = streamRes.url;
                            preloadMeta = streamRes;
                            if (streamRes.format) resolvedFormat = streamRes.format;
                        }
                    }
                }
                if (!resolved && globalProviders.getAllStreamProviders().length > 0) {
                    const queryStream = await _withTimeout(
                        globalProviders.resolveTrackStream(nextTrackObj as any),
                        STREAM_RESOLVE_TIMEOUT_MS,
                        'Preload query stream handoff',
                    );
                    if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'native') return;
                    if (queryStream?.isFullStream && queryStream.url) {
                        resolved = queryStream.url;
                        preloadMeta = queryStream;
                        if (queryStream.format) resolvedFormat = queryStream.format;
                    }
                }
                if (resolved) {
                    _applyInferredStreamAudioInfo(nextTrackObj, preloadMeta?.url || resolved, preloadMeta);
                    if (preloadMeta?.headers) {
                        (nextTrackObj as any).stream_headers = preloadMeta.headers;
                    }
                    audioPath = resolved;
                }
            }

            if (!audioPath || preloadSessionId !== _currentSessionId || get(activeBackend) !== 'native') return;
            const isHttpStream = audioPath.startsWith('http://') || audioPath.startsWith('https://');
            const isManifestOrBlob = _isManifestOrBlobStream(audioPath, resolvedFormat);
            if (!isHttpStream || isManifestOrBlob) return;

            (nextTrackObj as any).stream_url = audioPath;
            if (_isNativeUnsupportedStream(audioPath)) return;
            await _registerTrackStreamHeaders(audioPath, (nextTrackObj as any).stream_headers);
            await nativeAudioPreload(
                audioPath,
                nextTrackObj.id,
                resolveTrackReplayGainDb(nextTrackObj.id, (nextTrackObj as any).replay_gain_db ?? null),
                get(appSettings).crossfadeSeconds,
            );
        } catch (e) {
            console.warn('[Player] Stream preload failed (non-fatal):', e);
        }
    })();
}

async function _scheduleHtml5Preload(): Promise<void> {
    if (get(activeBackend) !== 'html5') return;
    if (_nativeAudioUsed && !(await detectIsIOS())) return;
    if (get(repeat) === 'one') {
        iosAudioClearNext();
        return;
    }
    const preloadSessionId = _currentSessionId;

    const q = get(queue);
    const nextIdx = _advanceQueueIndex(true);

    if (nextIdx === null || nextIdx >= q.length) return;

    const nextTrackObj = q[nextIdx];
    if (!nextTrackObj) return;
    _ensureNumericId(nextTrackObj);

    // prefer a full stream resolved earlier this session over the persisted preview path
    let audioPath = nextTrackObj.local_src || (nextTrackObj as any).stream_url || nextTrackObj.path;

    // Resolve server tracks
    if (nextTrackObj.source_type === 'server' && !nextTrackObj.local_src) {
        try {
            audioPath = await audioGetStreamUrl(audioPath, nextTrackObj.id);
        } catch (err) {
            console.error('[Player] Preload path resolution failed:', err);
            return;
        }
        if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'html5') return;
    }

    // Resolve Subsonic tracks on demand so `subsonic://` URIs yield fresh stream URLs
    if (
        nextTrackObj.source_type === 'subsonic' &&
        !nextTrackObj.local_src &&
        (!audioPath || audioPath.startsWith('subsonic://'))
    ) {
        try {
            const { resolveSubsonicStreamUrl } = await import('$lib/stores/subsonic');
            audioPath = await resolveSubsonicStreamUrl(nextTrackObj);
        } catch (err) {
            console.warn('[Player] Subsonic preload resolution failed:', err);
            return;
        }
        if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'html5') return;
    }

    if (!audioPath && (nextTrackObj as any).stream_url) {
        audioPath = (nextTrackObj as any).stream_url;
    }

    if (!audioPath && nextTrackObj.external_id && (nextTrackObj.external_id.startsWith('http://') || nextTrackObj.external_id.startsWith('https://'))) {
        audioPath = nextTrackObj.external_id;
    }

    if (!audioPath && nextTrackObj.source_type && nextTrackObj.external_id) {
        audioPath = `${nextTrackObj.source_type}://${nextTrackObj.external_id}`;
    }

    if (!audioPath) return;

    // same catalog -> full-stream handoff as playTrack, so advance/crossfade promote a full stream
    const fullStreamUrl = await _resolveCatalogStream(nextTrackObj, audioPath);
    if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'html5') return;
    if (fullStreamUrl) audioPath = fullStreamUrl;

    // never cache a preview: no preload, advance falls back to playTrack which toasts + skips
    if (!nextTrackObj.local_src && _looksLikePreviewUrl(audioPath, nextTrackObj)) {
        console.log('[Player] Skipping preload for catalog track without full stream:', nextTrackObj.title);
        return;
    }

    const pathKind = classifyAudioPath(audioPath);
    const streaming = isStreaming(nextTrackObj) || !!(nextTrackObj as any).stream_url || pathKind === 'stream' || pathKind === 'custom-scheme';

    if (!streaming) {
        // If native audio is enabled, do not preload local tracks onto HTML5; let natural end hand back to Native via playTrack
        if (_nativeAudioUsed) return;
        audioPath = convertFileSrc(audioPath);
    }

    const preferHttp = _nativeAudioUsed || (await detectIsIOS());
    if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'html5') return;

    let resolvedFormat: string | null | undefined = nextTrackObj.format;
    if (classifyAudioPath(audioPath) === 'custom-scheme') {
        const runtime = pluginStore.getRuntime();
        const { sourceType, externalId } = _extractCustomSchemeIdentity(audioPath, nextTrackObj);
        let resolved: string | null = null;
        let preloadMeta: Partial<StreamSourceResult> | null = null;
        if (sourceType && externalId) {
            try {
                const fullTrack = await getFullTrack(nextTrackObj.id, true);
                if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'html5') return;
                const trackForPlugins = fullTrack || nextTrackObj;
                if (runtime) {
                    if (typeof (runtime as any).resolveStreamInfo === 'function') {
                        const info = await _withTimeout(
                            (runtime as any).resolveStreamInfo(sourceType, externalId, { track: trackForPlugins, preferHttp }) as Promise<Partial<StreamSourceResult> | null>,
                            STREAM_RESOLVE_TIMEOUT_MS,
                            `Preload stream resolver (${sourceType})`,
                        );
                        if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'html5') return;
                        if (info?.url || info?.rawBlobUrl) {
                            const isHttpUrl = !!info.url && (info.url.startsWith('http://') || info.url.startsWith('https://'));
                            resolved = (preferHttp && isHttpUrl) ? info.url! : (info.rawBlobUrl || info.url || null);
                            preloadMeta = info;
                            if (info.format) resolvedFormat = info.format;
                        }
                    } else {
                        resolved = await _withTimeout(
                            runtime.resolveStreamUrl(sourceType, externalId, { track: trackForPlugins, preferHttp }),
                            STREAM_RESOLVE_TIMEOUT_MS,
                            `Preload stream resolver (${sourceType})`,
                        );
                        if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'html5') return;
                    }
                }
                if (!resolved) {
                    const streamRes = await _withTimeout(
                        globalProviders.resolveStream(sourceType, externalId),
                        STREAM_RESOLVE_TIMEOUT_MS,
                        `Preload provider stream (${sourceType})`,
                    );
                    if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'html5') return;
                    if (streamRes) {
                        if (typeof streamRes === 'string') {
                            resolved = streamRes;
                        } else {
                            const isHttpUrl = !!streamRes.url && (streamRes.url.startsWith('http://') || streamRes.url.startsWith('https://'));
                            resolved = (preferHttp && isHttpUrl) ? streamRes.url! : (streamRes.rawBlobUrl || streamRes.url);
                            preloadMeta = streamRes;
                            if (streamRes.format) resolvedFormat = streamRes.format;
                        }
                    }
                }
                if (!resolved && globalProviders.getAllStreamProviders().length > 0) {
                    const fullStream = await _withTimeout(
                        globalProviders.resolveTrackStream(nextTrackObj as any),
                        STREAM_RESOLVE_TIMEOUT_MS,
                        'Preload query stream handoff',
                    );
                    if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'html5') return;
                    if (fullStream && fullStream.isFullStream && fullStream.url) {
                        const isHttpUrl = fullStream.url.startsWith('http://') || fullStream.url.startsWith('https://');
                        resolved = (preferHttp && isHttpUrl) ? fullStream.url : (fullStream.rawBlobUrl || fullStream.url);
                        preloadMeta = fullStream;
                        if (fullStream.format) resolvedFormat = fullStream.format;
                    }
                }
            } catch (e) {
                console.error('[Player] Failed to resolve custom scheme for preload:', e);
            }
        }
        if (!resolved || classifyAudioPath(resolved) === 'custom-scheme') {
            console.log('[Player] Skipping HTML5 preload for unresolved custom-scheme track:', nextTrackObj.title);
            return;
        }
        _applyInferredStreamAudioInfo(nextTrackObj, preloadMeta?.url || resolved, preloadMeta);
        audioPath = resolved;
    }

    if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'html5') return;
    if (classifyAudioPath(audioPath) === 'custom-scheme') return;
    if (!nextTrackObj.local_src && _looksLikePreviewUrl(audioPath, nextTrackObj)) {
        console.log('[Player] Skipping HTML5 preload for preview URL:', nextTrackObj.title);
        return;
    }
    if (!audioPath.startsWith('blob:') && _isManifestOrBlobStream(audioPath, resolvedFormat)) {
        const cleanUrl = audioPath.toLowerCase().split('?')[0].split('#')[0];
        const isHlsManifest =
            resolvedFormat?.trim().toLowerCase() === 'hls' ||
            resolvedFormat?.trim().toLowerCase() === 'm3u8' ||
            cleanUrl.endsWith('.m3u8') ||
            cleanUrl.includes('.sndcdn.com/playlist/');
        const canPlayHlsNatively =
            typeof document !== 'undefined' &&
            typeof HTMLMediaElement !== 'undefined' &&
            Boolean(
                new Audio().canPlayType?.('application/vnd.apple.mpegurl') ||
                new Audio().canPlayType?.('application/x-mpegURL'),
            );
        if (isHlsManifest && !canPlayHlsNatively) {
            console.log('[Player] Skipping HTML5 <audio> preload for MSE HLS track:', nextTrackObj.title);
            return;
        }
    }
    console.log('[Player] Preloading next HTML5 track:', nextTrackObj.title, audioPath);
    const rgDb = resolveTrackReplayGainDb(nextTrackObj.id, (nextTrackObj as any).replay_gain_db ?? null);
    const isIOS = await detectIsIOS();
    if (preloadSessionId !== _currentSessionId || get(activeBackend) !== 'html5') return;
    if (isIOS) {
        html5Preload(audioPath, nextTrackObj.id, rgDb, {
            title: nextTrackObj.title,
            artist: nextTrackObj.artist,
            album: nextTrackObj.album,
            duration: nextTrackObj.duration,
            coverUrl: nextTrackObj.track_cover_path || nextTrackObj.cover_url || null,
        }).catch(e => {
            console.warn('[Player] iOS AVQueuePlayer preload failed (non-fatal):', e);
        });
    } else {
        html5Preload(audioPath, nextTrackObj.id, rgDb).catch(e => {
            console.warn('[Player] HTML5 Preload failed (non-fatal):', e);
        });
    }
}

// Export for use in backend.ts native init
export function setPlayerNativeAudioUsed(val: boolean): void { _nativeAudioUsed = val; }
export function getPlayerNativeAudioUsed(): boolean { return _nativeAudioUsed; }
export function isAwaitingNativeStreamReady(): boolean { return _awaitingNativeStreamReady; }
export function clearNativeStreamAwaiting(): void { _awaitingNativeStreamReady = false; }
export function onNativeStreamReady(positionSecs: number): void {
    const wasAwaiting = _awaitingNativeStreamReady;
    _awaitingNativeStreamReady = false;
    _errorSkipCount = 0;
    if (get(activeBackend) === 'native') {
        isTrackLoading.set(false);
        if (wasAwaiting) {
            _startReckoning(positionSecs);
        } else {
            _correctReckoning(positionSecs);
        }
    }
}
export function incrementPlayerNativeErrorCount(): number { return ++_nativeErrCount; }
export function resetPlayerNativeErrorCount(): void { _nativeErrCount = 0; }
export const PLAYER_NATIVE_ERROR_FALLBACK_THRESHOLD = 3;

export function resetPlaybackErrorSkipCount(): void {
    _errorSkipCount = 0;
}

/**
 * Skips to the next track after a track-level playback error, bounded by
 * MAX_CONSECUTIVE_ERROR_SKIPS and halted immediately for offline/network
 * failures, single-track queues, or repeat-one mode.
 */
export function trySkipOnPlaybackError(reason: string): boolean {
    const haltPlayback = () => {
        isPlaying.set(false);
        isTrackLoading.set(false);
        activeBackend.set('none');
    };
    if (typeof navigator !== 'undefined' && navigator.onLine === false) {
        _errorSkipCount = 0;
        haltPlayback();
        addToast('Offline — playback stopped', 'error');
        return false;
    }
    if (/no internet|offline|dns|network error|connection refused|timed out|timeout/i.test(reason)) {
        _errorSkipCount = 0;
        haltPlayback();
        addToast(`Playback stopped: ${reason}`, 'error');
        return false;
    }
    const q = get(queue);
    if (q.length <= 1 || get(repeat) === 'one') {
        _errorSkipCount = 0;
        haltPlayback();
        addToast(`Audio error: ${reason}`, 'error');
        return false;
    }
    if (_errorSkipCount >= MAX_CONSECUTIVE_ERROR_SKIPS) {
        _errorSkipCount = 0;
        haltPlayback();
        addToast('Playback stopped after multiple track errors', 'error');
        return false;
    }
    _errorSkipCount += 1;
    _skippingFromError = true;
    addToast(`Skipping track: ${reason}`, 'warning');
    nextTrack();
    return true;
}

/**
 * Fallback a single track to HTML5/AVPlayer when the native Symphonia decoder
 * rejects an unsupported codec profile (e.g. HE-AAC / complex AAC), without
 * downgrading native audio for subsequent tracks.
 */
function _syncCurrentTrackStream(trackId: number, streamUrl: string, sourceTrack?: Track): void {
    const cur = get(currentTrack);
    if (!cur || cur.id !== trackId) return;
    const nextFormat = sourceTrack?.format ?? cur.format;
    const nextBitrate = sourceTrack?.bitrate ?? cur.bitrate;
    const nextHeaders = (sourceTrack as any)?.stream_headers ?? (cur as any).stream_headers;
    if (
        (cur as any).stream_url === streamUrl &&
        cur.format === nextFormat &&
        cur.bitrate === nextBitrate &&
        (cur as any).stream_headers === nextHeaders
    ) {
        return;
    }
    currentTrack.update(t => {
        if (!t || t.id !== trackId) return t;
        return {
            ...t,
            stream_url: streamUrl,
            ...(nextHeaders ? { stream_headers: nextHeaders } : {}),
            format: sourceTrack?.format ?? t.format,
            bitrate: sourceTrack?.bitrate ?? t.bitrate,
        } as Track;
    });
}

async function _refreshStreamForNativeRetry(
    track: Track,
    currentUrl: string | null | undefined,
): Promise<{ url: string; headers?: Record<string, string>; meta?: Partial<StreamSourceResult> | null } | null> {
    if (track.local_src || !isStreaming(track)) return null;
    const { sourceType, externalId } = _extractCustomSchemeIdentity(track.path || '', track);
    const runtime = pluginStore.getRuntime();
    let excludeClient: string | undefined;
    if (currentUrl) {
        try {
            excludeClient = new URL(currentUrl).searchParams.get('c') || undefined;
        } catch {
            // ignore malformed URL
        }
    }
    const retryOpts = {
        track,
        preferHttp: true,
        forceRefresh: true,
        failedUrl: currentUrl || undefined,
        excludeClient,
    };

    try {
        if (runtime && sourceType && externalId) {
            if (typeof (runtime as any).resolveStreamInfo === 'function') {
                const info = await _withTimeout(
                    (runtime as any).resolveStreamInfo(sourceType, externalId, retryOpts) as Promise<Partial<StreamSourceResult> | null>,
                    STREAM_RESOLVE_TIMEOUT_MS,
                    `Native retry stream resolver (${sourceType})`,
                );
                if (info?.url) {
                    if (info.headers) (track as any).stream_headers = info.headers;
                    _applyInferredStreamAudioInfo(track, info.url, info);
                    _syncCurrentTrackStream(track.id, info.url, track);
                    return { url: info.url, headers: info.headers, meta: info };
                }
            } else if (typeof runtime.resolveStreamUrl === 'function') {
                const url = await _withTimeout(
                    runtime.resolveStreamUrl(sourceType, externalId, retryOpts),
                    STREAM_RESOLVE_TIMEOUT_MS,
                    `Native retry stream resolver (${sourceType})`,
                );
                if (url) {
                    _applyInferredStreamAudioInfo(track, url, null);
                    _syncCurrentTrackStream(track.id, url, track);
                    return { url };
                }
            }
        }

        if (sourceType && externalId) {
            const provider = globalProviders.getStreamProvider(sourceType);
            if (provider && typeof (provider as any).getStream === 'function') {
                const res = await _withTimeout(
                    (provider as any).getStream(externalId, undefined, retryOpts) as Promise<Partial<StreamSourceResult> | string | null>,
                    STREAM_RESOLVE_TIMEOUT_MS,
                    `Native retry provider (${sourceType})`,
                );
                if (res) {
                    const meta = typeof res === 'string' ? { url: res } : res;
                    if (meta.url) {
                        if (meta.headers) (track as any).stream_headers = meta.headers;
                        _applyInferredStreamAudioInfo(track, meta.url, meta);
                        _syncCurrentTrackStream(track.id, meta.url, track);
                        return { url: meta.url, headers: meta.headers, meta };
                    }
                }
            }
        }

        if (globalProviders.getAllStreamProviders().length > 0) {
            const queryStream = await _withTimeout(
                globalProviders.resolveTrackStream(track as any, undefined, retryOpts),
                STREAM_RESOLVE_TIMEOUT_MS,
                'Native retry query stream handoff',
            );
            if (queryStream?.isFullStream && queryStream.url && queryStream.url !== currentUrl) {
                if (queryStream.headers) (track as any).stream_headers = queryStream.headers;
                _applyInferredStreamAudioInfo(track, queryStream.url, queryStream);
                _syncCurrentTrackStream(track.id, queryStream.url, track);
                return { url: queryStream.url, headers: queryStream.headers, meta: queryStream };
            }
        }
    } catch (err) {
        console.warn('[Player] Stream refresh for native retry failed:', err);
    }
    return null;
}

/**
 * Re-resolve a streaming track once (with `forceRefresh: true`) and retry it on
 * the native Rust engine when an asynchronous stream/HTTP/probe error arrives.
 * Guarded per track session so it never loops.
 */
export async function retryCurrentStreamTrackOnNative(track: Track, reason?: string): Promise<boolean> {
    if (!_nativeAudioUsed || track.local_src || !isStreaming(track)) return false;
    if (_asyncNativeRetriedTrackId === track.id) return false;
    _asyncNativeRetriedTrackId = track.id;

    const retrySessionId = _currentSessionId;
    const prevUrl = (track as any).stream_url || track.path;
    console.warn(`[Player] Attempting one native stream refresh-and-retry for "${track.title}" (${reason ?? 'stream error'})`);

    const refreshed = await _refreshStreamForNativeRetry(track, prevUrl);
    if (retrySessionId !== _currentSessionId || get(currentTrack)?.id !== track.id) return false;
    if (!refreshed?.url) return false;

    const url = refreshed.url;
    const isHttp = url.startsWith('http://') || url.startsWith('https://');
    const isManifestOrBlob = _isManifestOrBlobStream(url, refreshed.meta?.format || track.format);
    const isUnsupported = _isNativeUnsupportedStream(url);
    if (!isHttp || isManifestOrBlob || isUnsupported) {
        (track as any).stream_url = url;
        return false;
    }

    try {
        (track as any).stream_url = url;
        await _registerTrackStreamHeaders(url, refreshed.headers);
        await nativeAudioPlay(url, track.id, resolveTrackReplayGainDb(track.id, (track as any).replay_gain_db ?? null));
        if (retrySessionId !== _currentSessionId || get(currentTrack)?.id !== track.id) {
            nativeAudioStop().catch(() => { });
            return false;
        }
        activeBackend.set('native');
        isTrackLoading.set(true);
        isPlaying.set(true);
        _awaitingNativeStreamReady = true;

        const eqState = get(equalizer);
        nativeAudioSetEq({
            enabled: eqState.enabled,
            bands: toNativeBands(eqState.bands),
            preamp_db: eqState.preampDb,
        }).catch(() => { });
        await nativeAudioSetVolume(sliderToAudioVolume(get(volume)));

        updateMediaSessionPlaybackState('playing');
        updateSmtcPlaybackState('playing');
        return true;
    } catch (err) {
        console.warn('[Player] Async native stream retry failed:', err);
        return false;
    }
}

export async function fallbackCurrentTrackToHtml5(track: Track): Promise<boolean> {
    let rawPath = track.local_src || (track as any).stream_url || track.path;
    if (!rawPath) return false;

    if (!track.local_src && _looksLikePreviewUrl(rawPath, track)) {
        const fullStreamUrl = await _resolveCatalogStream(track, rawPath);
        if (fullStreamUrl) {
            rawPath = fullStreamUrl;
            _syncCurrentTrackStream(track.id, fullStreamUrl, track);
        }
    }

    const kind = classifyAudioPath(rawPath);
    if (kind === 'custom-scheme') return false;

    const playUrl = kind === 'local' ? convertFileSrc(rawPath) : rawPath;
    const vol = sliderToAudioVolume(get(volume));
    const rgDb = resolveTrackReplayGainDb(track.id, (track as any).replay_gain_db ?? null);

    try {
        nativeAudioStop().catch(() => { });
        await _registerTrackStreamHeaders(playUrl, (track as any).stream_headers);
        activeBackend.set('html5');
        await html5Play(playUrl, vol, 0, rgDb);
        if (get(currentTrack)?.id !== track.id) {
            html5Stop();
            return false;
        }
        isTrackLoading.set(false);
        isPlaying.set(true);
        _playStartTime = Date.now();
        _startHtml5Ticker();
        updateMediaSessionMetadata(track).catch(() => { });
        updateSmtcMetadata(track).catch(() => { });
        updateMediaSessionPlaybackState('playing');
        updateMediaSessionPosition();
        updateSmtcPlaybackState('playing');
        _scheduleHtml5Preload();
        return true;
    } catch (err) {
        // If direct HTTP stream playback failed in HTML5 (e.g. CDN User-Agent / CORS / codec),
        // attempt one fresh proxy/alternate resolution via the stream plugin before giving up.
        if (!track.local_src && track.source_type && track.external_id) {
            try {
                const runtime = pluginStore.getRuntime();
                if (runtime && typeof (runtime as any).resolveStreamInfo === 'function') {
                    const isIOS = await detectIsIOS();
                    const altInfo = await _withTimeout(
                        (runtime as any).resolveStreamInfo(track.source_type, track.external_id, {
                            track,
                            preferHttp: isIOS,
                            forceRefresh: isIOS,
                        }) as Promise<Partial<StreamSourceResult> | null>,
                        STREAM_RESOLVE_TIMEOUT_MS,
                        `Fallback stream resolver (${track.source_type})`,
                    );
                    const isAltHttp = !!altInfo?.url && (altInfo.url.startsWith('http://') || altInfo.url.startsWith('https://'));
                    const altUrl = (isIOS && isAltHttp) ? altInfo!.url! : (altInfo?.rawBlobUrl || altInfo?.url);
                    if (altUrl && altUrl !== playUrl && get(currentTrack)?.id === track.id) {
                        (track as any).stream_url = altUrl;
                        if (altInfo?.headers) {
                            (track as any).stream_headers = altInfo.headers;
                        }
                        _applyInferredStreamAudioInfo(track, altInfo?.url || altUrl, altInfo);
                        _syncCurrentTrackStream(track.id, altUrl, track);
                        await _registerTrackStreamHeaders(altUrl, altInfo?.headers);
                        await html5Play(altUrl, vol, 0, rgDb);
                        if (get(currentTrack)?.id !== track.id) {
                            html5Stop();
                            return false;
                        }
                        isTrackLoading.set(false);
                        isPlaying.set(true);
                        _playStartTime = Date.now();
                        _startHtml5Ticker();
                        updateMediaSessionMetadata(track).catch(() => { });
                        updateSmtcMetadata(track).catch(() => { });
                        updateMediaSessionPlaybackState('playing');
                        updateMediaSessionPosition();
                        updateSmtcPlaybackState('playing');
                        _scheduleHtml5Preload();
                        return true;
                    }
                }
            } catch (retryErr) {
                console.warn('[Player] HTML5 stream fallback retry failed:', retryErr);
            }
        }
        console.warn('[Player] Per-track HTML5/AVPlayer fallback failed:', err);
        activeBackend.set('none');
        isTrackLoading.set(false);
        return false;
    }
}

/**
 * remove a fetched cover_url from the copies of tracks held by the player
 * (current track and queue)
 * those are snapshots, so they'd otherwise keep showing a cover that was just cleared
 */
export function stripFetchedCoversFromPlayer(trackIds: number[]): void {
    if (trackIds.length === 0) return;
    const idSet = new Set(trackIds);

    const current = get(currentTrack);
    if (current && idSet.has(current.id) && current.cover_url) {
        currentTrack.set({ ...current, cover_url: null });
    }

    // only touch the queue if something in it is affected (avoids spurious queue updates)
    if (get(queue).some(t => idSet.has(t.id) && t.cover_url)) {
        queue.update(q => q.map(t => (idSet.has(t.id) ? { ...t, cover_url: null } : t)));
    }
}