// Remote command sending, throttling, and receiving (WebSocket-based)
import { get } from 'svelte/store';
import { activeBackend, currentTrack, currentTime, duration, isPlaying, shuffle, repeat, volume, localVolume, queue, queueIndex, shouldFollowDeviceMediaVolume, sliderToAudioVolume } from './stores';
import { html5SetVolume } from '$lib/services/html5-audio';
import { nativeAudioSetVolume } from '$lib/services/native-audio';
// NOTE: activeRemoteDevice re-exported from websocket store via stores.ts would be cleaner,
// but it lives in $lib/stores/websocket — import directly to avoid adding it to stores.ts
import { activeRemoteDevice as _activeRemoteDevice } from '$lib/stores/websocket';
import { wsStore } from '$lib/stores/websocket';
import { getTrackCoverSrc } from '$lib/api/tauri';
import { tracks as libraryTracks, getTrackByIdSync, resolveTrackCover } from '$lib/stores/library';
import type { Track } from '$lib/api/tauri';
import { addToast } from '$lib/stores/toast';
import { isWindowHidden } from '$lib/stores/offstage';

// Forward declarations — filled by backend.ts
let _onResume: () => Promise<void> = async () => {};
let _onPause: () => Promise<void> = async () => {};
let _onNext: () => void = () => {};
let _onPrevious: () => Promise<void> = async () => {};
let _onSeek: (pos: number) => Promise<void> = async () => {};
let _onSetVolume: (v: number) => Promise<void> = async () => {};
let _onToggleShuffle: () => void = () => {};
let _onPlayTrack: (track: Track, skipLocalSrc?: boolean, startTime?: number) => Promise<void> = async () => {};
let _onPause2: () => Promise<void> = async () => {};

export function registerRemoteCallbacks(cbs: {
    resume: () => Promise<void>;
    pause: () => Promise<void>;
    next: () => void;
    previous: () => Promise<void>;
    seek: (pos: number) => Promise<void>;
    setVolume: (v: number) => Promise<void>;
    toggleShuffle: () => void;
    playTrack: (track: Track, skipLocalSrc?: boolean, startTime?: number) => Promise<void>;
}): void {
    _onResume = cbs.resume;
    _onPause = cbs.pause;
    _onNext = cbs.next;
    _onPrevious = cbs.previous;
    _onSeek = cbs.seek;
    _onSetVolume = cbs.setVolume;
    _onToggleShuffle = cbs.toggleShuffle;
    _onPlayTrack = cbs.playTrack;
}

export function sendRemoteCommand(targetDeviceId: string, command: string, data?: any) {
    wsStore.send('remote_command', {
        targetDeviceId,
        command,
        data
    });
}

let remoteThrottleTimers: Record<string, ReturnType<typeof setTimeout>> = {};
export function throttledRemoteCommand(targetDeviceId: string, command: string, data: any, delay: number) {
    const key = `${targetDeviceId}:${command}`;
    if (remoteThrottleTimers[key]) return;

    sendRemoteCommand(targetDeviceId, command, data);

    remoteThrottleTimers[key] = setTimeout(() => {
        delete remoteThrottleTimers[key];
    }, delay);
}

export async function handleRemoteCommand(payload: any) {
    const { command, data } = payload;
    console.log('[Player] Received remote command:', command);

    switch (command) {
        case 'resume':
            await _onResume();
            break;
        case 'pause':
            await _onPause();
            break;
        case 'next':
            _onNext();
            break;
        case 'previous':
            _onPrevious();
            break;
        case 'seek':
            if (data?.position != null) {
                _onSeek(data.position);
            }
            break;
        case 'volume':
            if (data?.volume != null) {
                _onSetVolume(data.volume);
            }
            break;
        case 'shuffle':
            if (data?.shuffle != null) {
                if (get(activeBackend) !== 'remote') {
                    if (get(shuffle) !== data.shuffle) _onToggleShuffle();
                } else {
                    shuffle.set(data.shuffle);
                }
            }
            break;
        case 'repeat':
            if (data?.repeat != null) {
                repeat.set(data.repeat);
            }
            break;
    }
}

function isUsableRemoteCover(url: unknown): url is string {
    return (
        typeof url === 'string' &&
        url.length > 0 &&
        (url.startsWith('http://') || url.startsWith('https://') || url.startsWith('data:')) &&
        !url.includes('asset.localhost')
    );
}

export function resolveRemoteTrackObject(remoteTrack: any): Track {
    const remoteTrackId = Number(remoteTrack.id);
    let localTrack: any = Number.isFinite(remoteTrackId) ? getTrackByIdSync(remoteTrackId) : null;

    if (!localTrack) {
        const $library = get(libraryTracks);
        localTrack = $library.find(t =>
            t.title === remoteTrack.title &&
            t.artist === remoteTrack.artist
        );
    }

    const remoteCover = isUsableRemoteCover(remoteTrack.coverUrl) ? remoteTrack.coverUrl : null;
    const localResolved = localTrack ? resolveTrackCover(localTrack) : null;
    const localCoverUrl = localTrack?.cover_url || (isUsableRemoteCover(localResolved) ? localResolved : null);

    return {
        ...remoteTrack,
        ...(localTrack || {}),
        id: Number.isFinite(remoteTrackId) ? remoteTrackId : (localTrack?.id ?? 0),
        cover_url: localCoverUrl || remoteCover || null,
        track_cover: localTrack?.track_cover ?? null,
    } as Track;
}

let remoteTickerTimer: ReturnType<typeof setInterval> | null = null;
let lastRemoteTickAt = 0;

function stopRemoteTicker() {
    if (remoteTickerTimer) {
        clearInterval(remoteTickerTimer);
        remoteTickerTimer = null;
    }
}

let remoteVisibilityUnsub: (() => void) | null = null;
let remoteVisibilityInit = false;

export function syncRemoteTicker() {
    if (!remoteVisibilityInit) {
        remoteVisibilityInit = true;
        remoteVisibilityUnsub = isWindowHidden.subscribe((hidden) => {
            if (hidden) {
                stopRemoteTicker();
            } else if (get(activeBackend) === 'remote' && get(isPlaying)) {
                syncRemoteTicker();
            }
        });
    }
    const isRemoteActive = get(activeBackend) === 'remote' && get(isPlaying) && !get(isWindowHidden);
    if (!isRemoteActive) {
        stopRemoteTicker();
        return;
    }
    if (remoteTickerTimer) return;

    lastRemoteTickAt = Date.now();
    remoteTickerTimer = setInterval(() => {
        if (get(activeBackend) !== 'remote' || !get(isPlaying) || get(isWindowHidden)) {
            stopRemoteTicker();
            return;
        }
        const now = Date.now();
        const elapsed = Math.max(0, (now - lastRemoteTickAt) / 1000);
        lastRemoteTickAt = now;
        const dur = get(duration);
        currentTime.update(t => {
            const next = t + elapsed;
            return dur > 0 ? Math.min(next, dur) : next;
        });
    }, 500);
}

export function handleRemotePlayerState(payload: any) {
    const isLocalPlaying = get(isPlaying) && get(activeBackend) !== 'remote';

    if (!isLocalPlaying && payload.isPlaying && payload.deviceId) {
        if (get(activeBackend) !== 'remote') {
            activeBackend.set('remote');
            _activeRemoteDevice.set(payload.deviceId);
            console.log(`[Player] Auto-switched to remote session for device: ${payload.deviceId}`);
        }
    }

    if (get(activeBackend) === 'remote' && get(_activeRemoteDevice) === payload.deviceId) {
        if (payload.track) {
            const remoteTrack = payload.track;
            const currentObj = get(currentTrack);
            const remoteTrackId = Number(remoteTrack.id);
            const nextTrack = resolveRemoteTrackObject(remoteTrack);
            const sameTrack = currentObj && Number(currentObj.id) === remoteTrackId;
            const coverChanged = sameTrack && !currentObj?.cover_url && Boolean(nextTrack.cover_url);

            if (!sameTrack || coverChanged) {
                currentTrack.set(nextTrack as any);
            }
        } else {
            if (get(currentTrack) !== null) currentTrack.set(null);
        }

        if (get(isPlaying) !== payload.isPlaying) isPlaying.set(payload.isPlaying);

        const currentT = get(currentTime);
        if (Math.abs(currentT - payload.currentTime) > 0.5 || payload.isPlaying === false) {
            currentTime.set(payload.currentTime);
        }
        lastRemoteTickAt = Date.now();

        if (get(duration) !== payload.duration) duration.set(payload.duration);

        if (payload.volume !== undefined && get(volume) !== payload.volume) volume.set(payload.volume);
        if (payload.shuffle !== undefined && get(shuffle) !== payload.shuffle) shuffle.set(payload.shuffle);
        if (payload.repeat !== undefined && get(repeat) !== payload.repeat) repeat.set(payload.repeat);

        syncRemoteTicker();
    }
}

export function exitRemoteSession(): void {
    if (get(activeBackend) === 'remote') {
        activeBackend.set('none');
    }
    _activeRemoteDevice.set(null);
    stopRemoteTicker();

    const restored = shouldFollowDeviceMediaVolume() ? 1.0 : get(localVolume);
    if (shouldFollowDeviceMediaVolume() && get(localVolume) !== 1.0) {
        localVolume.set(1.0);
    }
    volume.set(restored);

    const audioVol = sliderToAudioVolume(restored);
    try {
        html5SetVolume(audioVol);
        nativeAudioSetVolume(audioVol).catch(() => {});
    } catch (err) {
        console.error('[Player] Failed to restore local volume on remote exit:', err);
    }
}

export async function transferPlayback(state: any) {
    if (!state || !state.track) return;

    console.log('[Player] Transferring playback to this device...', state.track.title);

    if (state.deviceId) {
        console.log('[Player] Pausing remote device:', state.deviceId);
        sendRemoteCommand(state.deviceId, 'pause');
    }

    const remoteTrack = state.track;
    let localTrack: any = getTrackByIdSync(Number(remoteTrack.id));

    if (!localTrack) {
        const $library = get(libraryTracks);
        localTrack = $library.find(t =>
            t.title === remoteTrack.title &&
            t.artist === remoteTrack.artist
        );
    }

    if (localTrack) {
        await _onPlayTrack(localTrack, false, state.currentTime);
        if (!state.isPlaying) {
            await _onPause();
        }
    } else {
        console.warn('[Player] Could not find local track for transfer:', state.track.title);
        addToast(`Cannot transfer: "${state.track.title}" not found in local library`, 'error');
    }
}
