// Backend initialization, cleanup, and ticker orchestration
import { get } from 'svelte/store';
import type { UnlistenFn } from '@tauri-apps/api/event';
import {
    activeBackend, isPlaying, isTrackLoading, currentTrack, currentTime, duration, bufferedProgress, volume,
    shuffle, repeat, queue, queueIndex,
    sliderToAudioVolume, pluginEvents, isStreaming,
} from './stores';
import { appSettings } from '$lib/stores/settings';
import { equalizer, deviceProfiles, toNativeBands } from '$lib/stores/equalizer';
import { audioEffects } from '$lib/stores/audioEffects';
import { initReplayGainListeners } from '$lib/stores/replayGain';
import { addToast } from '$lib/stores/toast';
import { isWindows } from '$lib/api/tauri';
import { wsStore } from '$lib/stores/websocket';
import { activeRemoteDevice } from '$lib/stores/websocket';
import { isWindowHidden } from '$lib/stores/offstage';
import {
    shouldUseNativeAudio, nativeAudioStop, nativeAudioSetVolume,
    nativeAudioSetEq, nativeAudioSetEffects, nativeAudioSetRepeatOne, nativeAudioSetReplayGainEnabled, nativeAudioSetLimiterEnabled,
    nativeAudioSetCrossfadeSeconds, nativeAudioSetOutputDevice,
    type AudioEventType,
} from '$lib/services/native-audio';
import {
    html5SetCallbacks, html5Stop, html5Cleanup, html5SetVolume,
} from '$lib/services/html5-audio';
import { listen } from '$lib/api/tauri';
import { updateWindowsThumbarState, updateTrackDuration, replayCachedScrobbles } from '$lib/api/tauri';
import { updateTrackDurationInMemory } from '$lib/stores/library';
import type { Track } from '$lib/api/tauri';
import {
    _startReckoning, _stopReckoning, _correctReckoning,
    _startHtml5Ticker, _stopHtml5Ticker, registerPositionUpdateCallback,
} from './reckoning';
import {
    initWindowsThumbarIntegration, registerMediaSessionActions,
    updateMediaSessionPlaybackState, registerSmtcActions,
    initSmtcIntegration, cleanupSmtcIntegration, updateSmtcPlaybackState,
} from './media-session';
import {
    handleTrackEnd, nextTrack, previousTrack,
    togglePlay, pause, resume, setPlayerNativeAudioUsed,
    getPlayerNativeAudioUsed, incrementPlayerNativeErrorCount,
    resetPlayerNativeErrorCount,
    PLAYER_NATIVE_ERROR_FALLBACK_THRESHOLD, fallbackCurrentTrackToHtml5, syncPlayerQueue,
    trySkipOnPlaybackError, resetPlaybackErrorSkipCount,
    isAwaitingNativeStreamReady, clearNativeStreamAwaiting, onNativeStreamReady,
    retryCurrentStreamTrackOnNative, refreshCurrentStreamAtPosition, recordStreamFallback,
} from './playback';
import { initPlayerBridge } from './player';
import { handleRemoteCommand, handleRemotePlayerState, transferPlayback, exitRemoteSession } from './remote';
import { registerRemoteCallbacks } from './remote';
import { seek, setVolume, toggleShuffle, cycleRepeat, broadcastState } from './playback';
import { playTrack, playFromQueue } from './playback';
import { updateMediaSessionPosition } from './media-session';
import { getTrackByIdSync } from '$lib/stores/library';
import { isFullScreen, toggleFullScreen } from '$lib/stores/ui';
import { invoke } from '@tauri-apps/api/core';

let audioBackendUnsubscribers: Array<() => void> = [];
let audioBackendUnlistens: Array<UnlistenFn> = [];

export function destroyAudioBackend(): void {
    audioBackendUnsubscribers.forEach(unsub => unsub());
    audioBackendUnsubscribers = [];
    audioBackendUnlistens.forEach(unlisten => unlisten());
    audioBackendUnlistens = [];
    html5Cleanup();
    cleanupSmtcIntegration();
}

// Wire up media-session action delegates (explicit resume/pause/seek for FE-06 & FE-07)
registerMediaSessionActions(
    () => void previousTrack(),
    () => void togglePlay(),
    () => nextTrack(),
    () => void resume(),
    () => void pause(),
    (fraction: number) => void seek(fraction),
);

// SMTC action delegates
registerSmtcActions({
    resume,
    pause,
    togglePlay,
    next: nextTrack,
    previous: previousTrack,
    seek,
    setVolume,
});

// Wire up remote command callbacks
registerRemoteCallbacks({
    resume,
    pause,
    next: nextTrack,
    previous: previousTrack,
    seek,
    setVolume,
    toggleShuffle,
    playTrack,
});

// Wire up position-update slot (used by both reckoning and html5 ticker)
registerPositionUpdateCallback(() => updateMediaSessionPosition());

export async function initAudioBackend(): Promise<void> {
    console.log('[Player] Initializing audio backend');
    destroyAudioBackend();

    // bring up the player.rs directive listener before anything else can fire a track change
    // otherwise an early Advance directive could arrive with nothing registered to handle it
    await initPlayerBridge();
    syncPlayerQueue();

    // Wire up HTML5 backend callbacks
    html5SetCallbacks({
        onEnded: () => {
            if (get(activeBackend) === 'html5') handleTrackEnd();
        },
        onError: (message) => {
            if (get(activeBackend) === 'html5') {
                console.error('[Player] HTML5/AVPlayer error:', message);
                isPlaying.set(false);
                isTrackLoading.set(false);
                _stopHtml5Ticker();
                activeBackend.set('none');
                updateMediaSessionPlaybackState('paused');
                updateSmtcPlaybackState('paused');
                trySkipOnPlaybackError(message);
            }
        },
        onTimeUpdate: (position, dur) => {
            if (position > 0.25) {
                resetPlaybackErrorSkipCount();
            }
            if (dur > 0 && !isNaN(dur) && isFinite(dur)) {
                duration.set(dur);
                const cur = get(currentTrack);
                if (cur && (!cur.duration || cur.duration === 0)) {
                    const roundDur = Math.round(dur);
                    if (cur.id) {
                        updateTrackDuration(cur.id, roundDur).catch(e => console.warn('Failed to update duration in DB:', e));
                        updateTrackDurationInMemory(cur.id, roundDur);
                    }
                    currentTrack.update(t => (t && t.id === cur.id ? { ...t, duration: roundDur } : t));
                }
            }
        },
        onPlayStateChange: (playing) => {
            if (get(activeBackend) === 'html5') {
                isPlaying.set(playing);
                if (playing) isTrackLoading.set(false);
                updateMediaSessionPlaybackState(playing ? 'playing' : 'paused');
                updateSmtcPlaybackState(playing ? 'playing' : 'paused');
            }
        },
        onBufferingChange: (buffering) => {
            if (get(activeBackend) === 'html5') {
                isTrackLoading.set(buffering);
            }
        },
    });

    // Register Android AudioFocus ducking & audio route hooks
    if (typeof window !== 'undefined') {
        let preDuckVolume: number | null = null;
        (window as any).__audionAudioFocus = (action: string, factor: number) => {
            if (action === 'duck') {
                if (preDuckVolume === null) {
                    preDuckVolume = get(volume);
                }
                const ducked = preDuckVolume * Math.max(0.05, Math.min(1, factor));
                if (getPlayerNativeAudioUsed() && get(activeBackend) === 'native') {
                    nativeAudioSetVolume(sliderToAudioVolume(ducked)).catch(() => {});
                } else {
                    html5SetVolume(sliderToAudioVolume(ducked));
                }
            } else if (action === 'unduck' && preDuckVolume !== null) {
                const restore = preDuckVolume;
                preDuckVolume = null;
                if (getPlayerNativeAudioUsed() && get(activeBackend) === 'native') {
                    nativeAudioSetVolume(sliderToAudioVolume(restore)).catch(() => {});
                } else {
                    html5SetVolume(sliderToAudioVolume(restore));
                }
            }
        };
        (window as any).__audionAndroidAudioRoute = (eventType: string, kind: string, name: string) => {
            const profileKey = `android:${kind}:${name || kind}`;
            if (eventType === 'added') {
                const applied = deviceProfiles.applyForDevice(profileKey) ?? deviceProfiles.applyForDevice(`android:${kind}`);
                if (applied) {
                    addToast(`Applied '${applied.presetName ?? 'Custom'}' profile for ${name || kind}`, 'info', 3500);
                } else if (kind === 'usb_dac') {
                    addToast(`USB DAC connected: ${name || 'External DAC'}`, 'info', 4000);
                }
            } else if (eventType === 'removed' && get(appSettings).pauseOnDisconnect && get(isPlaying)) {
                void pause();
                addToast(`${name || kind} disconnected — playback paused`, 'info', 3500);
            }
        };
    }

    initReplayGainListeners().catch(() => {});

    // Check if we should use native audio
    const nativeUsed = await shouldUseNativeAudio();
    setPlayerNativeAudioUsed(nativeUsed);
    console.log(`[Player] Native audio preferred: ${nativeUsed}`);

    // Register the native audio event listener once
    if (nativeUsed) {
        listen<AudioEventType>('audio://event', ({ payload: event }) => {
            if (event.type === 'TrackFinished') {
                if (get(activeBackend) !== 'native') return;
                _stopReckoning(get(currentTime));
            } else if (event.type === 'TrackAdvanced') {
                if (get(activeBackend) !== 'native') return;
                clearNativeStreamAwaiting();
                resetPlaybackErrorSkipCount();
                isTrackLoading.set(false);
                resetPlayerNativeErrorCount();
                _startReckoning(0);
                if (event.data.duration != null) {
                    const secs = event.data.duration.secs + (event.data.duration.nanos ?? 0) / 1e9;
                    if (secs > 0 && !isNaN(secs)) duration.set(secs);
                }
            } else if (event.type === 'StateChanged') {
                if (get(activeBackend) !== 'native') return;
                onNativeStreamReady(event.data.position);
                if (event.data.position === 0) {
                    isPlaying.set(true);
                    updateMediaSessionPlaybackState('playing');
                    updateSmtcPlaybackState('playing');
                }
            } else if (event.type === 'DeviceListChanged') {
                console.log('[Player] Device list updated');
            } else if (event.type === 'DacConnected') {
                const dev = event.data.device;
                const settings = get(appSettings);
                if (settings.autoSwitchDac) {
                    nativeAudioSetOutputDevice(dev.id)
                        .then(() => {
                            appSettings.setOutputDevice(dev.id);
                            deviceProfiles.applyForDevice(dev.id);
                            addToast(`External DAC detected — switched to ${dev.name}`, 'success', 4500);
                        })
                        .catch((err) => {
                            addToast(`External DAC ${dev.name} detected, but switch failed: ${err}`, 'warning', 5000);
                        });
                } else {
                    addToast(`External DAC detected: ${dev.name} — switch in Audio Settings`, 'info', 5500);
                }
            } else if (event.type === 'DacDisconnected') {
                const { name } = event.data;
                if (get(appSettings).pauseOnDisconnect && get(isPlaying)) {
                    import('./playback').then(({ togglePlay }) => {
                        if (get(isPlaying)) togglePlay();
                    });
                    addToast(`DAC '${name}' disconnected — playback paused`, 'warning', 4500);
                } else {
                    addToast(`DAC '${name}' disconnected — using fallback output`, 'warning', 4500);
                }
            } else if (event.type === 'ActiveDeviceChanged') {
                const { device_id, device_name } = event.data;
                if (device_id) {
                    const applied = deviceProfiles.applyForDevice(device_id);
                    if (applied) {
                        addToast(`Applied profile for ${device_name}`, 'info', 3500);
                    }
                }
            } else if (event.type === 'ExclusiveStateChanged') {
                const s = event.data;
                console.log('[Player] Exclusive state:', s);
                if (s.reason && !s.active && !s.suspended) {
                    addToast(`Exclusive output unavailable: ${s.reason}`, 'warning');
                }
            } else if (event.type === 'BufferProgress') {
                const ratio = Number(event.data?.ratio ?? 0);
                if (Number.isFinite(ratio)) {
                    bufferedProgress.set(Math.max(0, Math.min(1, ratio)));
                }
            } else if (event.type === 'Buffering') {
                if (get(activeBackend) !== 'native') return;
                const buffering = Boolean(event.data?.buffering);
                isTrackLoading.set(buffering);
                if (buffering) {
                    _stopReckoning(get(currentTime));
                } else if (get(isPlaying)) {
                    _startReckoning(get(currentTime));
                }
            } else if (event.type === 'StreamNeedsRefresh') {
                if (get(activeBackend) !== 'native') return;
                const track = get(currentTrack);
                if (!track) return;
                const pos = Number(event.data?.position_secs ?? get(currentTime));
                const reason = String(event.data?.reason ?? 'stream_needs_refresh');
                isTrackLoading.set(true);
                refreshCurrentStreamAtPosition(track, Number.isFinite(pos) ? pos : 0, reason).then((recovered) => {
                    if (recovered || get(currentTrack)?.id !== track.id) return;
                    isPlaying.set(false);
                    isTrackLoading.set(false);
                    updateMediaSessionPlaybackState('paused');
                    updateSmtcPlaybackState('paused');
                    trySkipOnPlaybackError(`Stream refresh failed (${reason})`);
                });
            } else if (event.type === 'StreamMetadata') {
                if (get(activeBackend) !== 'native') return;
                const title = String(event.data?.title ?? '').trim();
                if (title) {
                    const cur = get(currentTrack);
                    if (cur && (cur.source_type === 'radio' || isStreaming(cur))) {
                        currentTrack.update((t) => (t && t.id === cur.id ? { ...t, title } : t));
                    }
                    pluginEvents.emit('streamMetadata', { title });
                }
            } else if (event.type === 'Error') {
                if (get(activeBackend) !== 'native') return;
                clearNativeStreamAwaiting();
                console.error('[Player] Backend error event:', JSON.stringify(event));
                console.error('[Player] Backend error:', event.data.message);
                const msg = String(event.data?.message ?? '');
                const recoverable = event.data?.recoverable !== false;
                const track = get(currentTrack);
                const streamingTrack = !!(track && !track.local_src && isStreaming(track));
                if (track && streamingTrack && recoverable && /http|stream|probe|timeout|network/i.test(msg)) {
                    _stopReckoning(get(currentTime));
                    retryCurrentStreamTrackOnNative(track, msg).then((recovered) => {
                        if (recovered || get(currentTrack)?.id !== track.id) return;
                        isPlaying.set(false);
                        isTrackLoading.set(false);
                        updateMediaSessionPlaybackState('paused');
                        updateSmtcPlaybackState('paused');
                        trySkipOnPlaybackError(msg);
                    });
                    return;
                }
                if (track && (!recoverable || /decoder|unsupported|aac|complex|no audio track/i.test(msg))) {
                    const isCodecUnsupported = /decoder|unsupported|aac|complex|no audio track/i.test(msg);
                    if (isCodecUnsupported) {
                        _stopReckoning(get(currentTime));
                        if (streamingTrack) {
                            recordStreamFallback('native-decoder-error', track, (track as any).stream_url || track.path, msg);
                        }
                        console.warn('[Player] Unsupported native codec, falling back to HTML5/AVPlayer for track:', track.title);
                        fallbackCurrentTrackToHtml5(track).then((ok) => {
                            if (!ok && get(currentTrack)?.id === track.id) {
                                isPlaying.set(false);
                                isTrackLoading.set(false);
                                updateMediaSessionPlaybackState('paused');
                                updateSmtcPlaybackState('paused');
                                trySkipOnPlaybackError(msg);
                            }
                        });
                        return;
                    }
                }
                const isStreamOrDecodeError = /http|stream|probe|decoder|unsupported|aac|complex|no audio track|timeout|network/i.test(msg);
                const errCount = isStreamOrDecodeError ? 0 : incrementPlayerNativeErrorCount();
                _stopReckoning(get(currentTime));
                isTrackLoading.set(false);
                isPlaying.set(false);
                updateMediaSessionPlaybackState('paused');
                updateSmtcPlaybackState('paused');

                if (errCount >= PLAYER_NATIVE_ERROR_FALLBACK_THRESHOLD) {
                    setPlayerNativeAudioUsed(false);
                    activeBackend.set('none');
                    addToast('Native audio failed repeatedly — switched to HTML5 audio', 'warning');
                    console.warn('[Player] Native backend downgraded to HTML5 after repeated errors');
                } else {
                    activeBackend.set('none');
                    const track = get(currentTrack);
                    if (track) {
                        console.warn('[Player] Native error on track, evaluating bounded skip');
                        trySkipOnPlaybackError(msg);
                    } else {
                        addToast(`Audio error: ${msg}`, 'error');
                    }
                }
            }
        }).then(unlisten => {
            audioBackendUnlistens.push(unlisten);
        }).catch(err => {
            console.error('[Player] Failed to register audio event listener:', err);
        });
    }

    // Sync tickers when play state or backend changes
    function _syncTickers(playing: boolean, backend: typeof activeBackend extends import('svelte/store').Writable<infer T> ? T : never): void {
        updateWindowsThumbarState(playing).catch(() => { });

        if (playing && backend === 'native' && !isAwaitingNativeStreamReady()) {
            _startReckoning(get(currentTime));
        } else {
            _stopReckoning();
        }

        if (playing && backend === 'html5') {
            _startHtml5Ticker();
        } else {
            _stopHtml5Ticker();
        }
    }

    audioBackendUnsubscribers.push(isPlaying.subscribe((playing) => {
        _syncTickers(playing, get(activeBackend));
        pluginEvents.emit('playStateChange', { isPlaying: playing });
    }));

    audioBackendUnsubscribers.push(activeBackend.subscribe((backend) => {
        _syncTickers(get(isPlaying), backend);
    }));

    // Subscribe to volume changes to keep backends in sync
    audioBackendUnsubscribers.push(volume.subscribe((val) => {
        if (get(activeBackend) === 'remote') return;
        const audioVol = sliderToAudioVolume(val);

        html5SetVolume(audioVol);

        if (getPlayerNativeAudioUsed()) {
            nativeAudioSetVolume(audioVol).catch(err => {
                console.warn('[Player] Failed to set native volume:', err);
            });
        }
    }));

    // Always sync initial ReplayGain toggle to HTML5 (covers both HTML5-only mode and per-track fallback)
    try {
        const { html5SetReplayGainEnabled } = await import('$lib/services/html5-audio');
        html5SetReplayGainEnabled(get(appSettings).replayGainEnabled);
    } catch (_) { /* ignore */ }

    // Force sync initial volume to native backend
    if (nativeUsed) {
        nativeAudioSetVolume(sliderToAudioVolume(get(volume))).catch(err => {
            console.warn('[Player] Failed to set initial native volume:', err);
        });
    }

    if (nativeUsed) {
        try {
            const state = equalizer.getState();
            nativeAudioSetRepeatOne(get(repeat) === 'one').catch(console.error);
            await nativeAudioSetEq({
                enabled: state.enabled,
                bands: toNativeBands(state.bands),
                preamp_db: state.preampDb,
            });
            const fx = get(audioEffects);
            nativeAudioSetEffects({
                speed: fx.speed,
                balance: fx.balance,
                monoDownmix: fx.monoDownmix,
            }).catch((err) => {
                console.warn('[Player] Failed to apply initial audio effects:', err);
            });
            nativeAudioSetReplayGainEnabled(get(appSettings).replayGainEnabled).catch(console.error);
            nativeAudioSetLimiterEnabled(get(appSettings).limiterEnabled).catch(console.error);
            nativeAudioSetCrossfadeSeconds(get(appSettings).crossfadeSeconds).catch(console.error);
            console.log('[Player] Applied initial EQ settings to native backend');
        } catch (err) {
            console.warn('[Player] Failed to apply initial EQ settings:', err);
        }

        const savedDevice = get(appSettings).outputDevice;
        if (savedDevice) {
            nativeAudioSetOutputDevice(savedDevice).catch(err =>
                console.warn('[Player] Failed to restore output device:', err)
            );
        }
    }

    // =============================================================================
    // TRAY TOGGLE SYNC
    // keep the tray shuffle/repeat checkmarks in sync with the store values
    // =============================================================================
    audioBackendUnsubscribers.push(shuffle.subscribe((val) => {
        invoke('tray_update_toggles', { shuffle: val, repeat: get(repeat) }).catch(() => { });
    }));
    audioBackendUnsubscribers.push(repeat.subscribe((val) => {
        invoke('tray_update_toggles', { shuffle: get(shuffle), repeat: val }).catch(() => { });
    }));

    listen<void>('tray://toggle-shuffle', () => {
        toggleShuffle();
    }).then(unlisten => audioBackendUnlistens.push(unlisten)).catch(() => { });

    listen<void>('tray://toggle-repeat', () => {
        cycleRepeat();
    }).then(unlisten => audioBackendUnlistens.push(unlisten)).catch(() => { });

    listen<void>('tray://open-fullscreen', () => {
        if (!get(isFullScreen)) {
            toggleFullScreen();
        }
    }).then(unlisten => audioBackendUnlistens.push(unlisten)).catch(() => { });

    // Subscribe to WebSocket messages
    const unsubWs = wsStore.onMessage((type, payload) => {
        switch (type) {
            case 'transfer_playback':
                transferPlayback(payload);
                break;
            case 'remote_command':
                handleRemoteCommand(payload);
                break;
            case 'player_state':
                handleRemotePlayerState(payload);
                break;
        }
    });
    audioBackendUnsubscribers.push(unsubWs);

    // Exit remote session and restore local volume if WebSocket disconnects
    audioBackendUnsubscribers.push(
        wsStore.subscribe(($ws) => {
            if (!$ws.connected && get(activeBackend) === 'remote') {
                exitRemoteSession();
            }
        })
    );

    // Tell Android's MainActivity whether WebView must stay awake in the background
    // (only needed for HTML5 <audio> or JS-resolved streaming tracks; local native audio advances in Rust)
    const syncAndroidBackgroundWebView = () => {
        if (typeof window === 'undefined') return;
        const bridge = (window as any).AndroidMediaNotification;
        if (bridge?.setRequiresWebViewInBackground) {
            const track = get(currentTrack);
            const required = get(activeBackend) === 'html5' || (track ? isStreaming(track) : false);
            bridge.setRequiresWebViewInBackground(required);
        }
    };
    syncAndroidBackgroundWebView();
    audioBackendUnsubscribers.push(activeBackend.subscribe(syncAndroidBackgroundWebView));
    audioBackendUnsubscribers.push(currentTrack.subscribe(syncAndroidBackgroundWebView));

    // Periodically broadcast playback state (every 2s) while playing locally, visible, and connected
    const broadcastInterval = setInterval(() => {
        if (
            get(isPlaying) &&
            get(activeBackend) !== 'remote' &&
            !get(isWindowHidden) &&
            get(wsStore).connected
        ) {
            broadcastState(false);
        }
    }, 2000);
    audioBackendUnsubscribers.push(() => clearInterval(broadcastInterval));

    await initWindowsThumbarIntegration();
    await initSmtcIntegration();

    // Auto-replay offline cached scrobbles
    if (typeof window !== 'undefined') {
        const handleOnline = () => {
            replayCachedScrobbles().then(count => {
                if (count > 0) console.log(`[ScrobbleCache] Replayed ${count} offline scrobbles`);
            }).catch(() => {});
        };
        window.addEventListener('online', handleOnline);
        audioBackendUnsubscribers.push(() => window.removeEventListener('online', handleOnline));
        replayCachedScrobbles().catch(() => {});
    }

    let jumpListDisabledToastShown = false;
    const JUMP_LIST_DISABLED_MARKER = 'JUMPLIST_DISABLED_BY_SETTINGS';

    const handleJumpListError = (action: 'update' | 'clear', e: unknown) => {
        if (e === JUMP_LIST_DISABLED_MARKER) {
            if (!jumpListDisabledToastShown) {
                jumpListDisabledToastShown = true;
                addToast(
                    'Jump list is disabled in Windows settings. To enable "Next Up" in the taskbar, turn on Settings > Personalization > Start > "Show recently opened items in Jump Lists..."',
                    'info',
                    8000,
                );
            }
            return;
        }
        console.error(`[JumpList] ${action} failed:`, e);
    };

    const syncJumpList = () => {
        if (!isWindows()) return;
        const $queue = get(queue);
        const currentIdx = get(queueIndex);
        const nextItems = $queue
            .slice(currentIdx + 1, currentIdx + 6)
            .map((t) => ({
                track_id: typeof t.id === 'number' && !isNaN(t.id) ? t.id : 0,
                title: t.title ?? 'Unknown Title',
                artist: t.artist ?? null,
                path: t.path || (t as any).stream_url || '',
            }));
        if (nextItems.length > 0) {
            invoke('windows_update_jump_list', { tracks: nextItems })
                .then(() => console.log('[JumpList] Updated with', nextItems))
                .catch((e) => handleJumpListError('update', e));
        } else {
            invoke('windows_clear_jump_list')
                .then(() => console.log('[JumpList] Cleared'))
                .catch((e) => handleJumpListError('clear', e));
        }
    };
    if (isWindows()) {
        audioBackendUnsubscribers.push(queue.subscribe(syncJumpList));
        audioBackendUnsubscribers.push(queueIndex.subscribe(syncJumpList));
    }

    listen<string>('app://play-track', ({ payload }) => {
        const trackId = Number(payload);
        if (!trackId || isNaN(trackId)) return;
        const track = getTrackByIdSync(trackId);
        if (!track) {
            console.warn('[Player] jump list play-track: id not found in library:', trackId);
            return;
        }
        const idxInQueue = get(queue).findIndex((t) => t.id === trackId);
        if (idxInQueue !== -1) {
            playFromQueue(idxInQueue);
        } else {
            // queue has changed since the jump list was built (or cleared)
            // fall back to just playing the track on its own
            void playTrack(track);
        }
    }).then(unlisten => audioBackendUnlistens.push(unlisten)).catch(console.error);

    // file opened via os file association
    // while the app is already running - lib.rs's handle_open_file emits this
    await listen<string>('app://open-file', ({ payload }) => {
        void openAssociatedFile(payload);
    }).then(unlisten => audioBackendUnlistens.push(unlisten));
    // cold-start case (app launched via jump list click) is handled in +page.svelte, coordinated with initializeFromPersistedState
}

/**
 * opens a file received via os file association
 * open_or_import_track_by_path checks the library for this exact path first and returns it as is if found
 * otherwise it reads the file's tags and adds it, then returns the new track
 */
export async function openAssociatedFile(path: string): Promise<void> {
    try {
        const track = await invoke<Track>('open_or_import_track_by_path', { path });
        await playTrack(track);
    } catch (error) {
        console.error('[Player] Failed to open associated file:', path, error);
    }
}

export function cleanupPlayer(): void {
    console.log('[Player] Cleaning up player resources');
    _stopReckoning();
    _stopHtml5Ticker();
    nativeAudioStop().catch(console.error);

    html5Cleanup();

    activeBackend.set('none');
    isPlaying.set(false);
    currentTrack.set(null);
    currentTime.set(0);
    duration.set(0);

    updateMediaSessionPlaybackState('none');
    cleanupSmtcIntegration();
    if ('mediaSession' in navigator) {
        try { navigator.mediaSession.metadata = null; } catch (_) { /* ignore */ }
    }
}

export function shutdownPlayer(): void {
    cleanupPlayer();
}
