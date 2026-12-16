import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { isTauri } from '$lib/api/tauri';

export interface IosAudioCallbacks {
    onEnded: (autoAdvancedTrackId?: number) => void;
    onError: (message: string) => void;
    onTimeUpdate: (position: number, duration: number) => void;
    onPlayStateChange: (isPlaying: boolean) => void;
}

export interface IosPreloadTrackMeta {
    title?: string | null;
    artist?: string | null;
    album?: string | null;
    duration?: number | null;
    coverUrl?: string | null;
}

type IosAudioEventPayload =
    | { type: 'Ended'; data: { position: number; duration: number } }
    | { type: 'Error'; data: { message: string } }
    | { type: 'PlayState'; data: { playing: boolean; position: number; duration: number } }
    | { type: 'TimeUpdate'; data: { position: number; duration: number } }
    | { type: 'AutoAdvanced'; data: { track_id: number; position: number; duration: number } };

let cachedIsIOS: boolean | null = null;
let cachedPos = 0;
let cachedDur = 0;
let cachedPlaying = false;
let pendingAutoAdvancedTrackId: number | null = null;
let lastSyncAtMs = 0;
let unlistenEvents: UnlistenFn | null = null;
let registeredCallbacks: IosAudioCallbacks | null = null;

export async function detectIsIOS(): Promise<boolean> {
    if (cachedIsIOS !== null) return cachedIsIOS;
    if (!isTauri()) {
        cachedIsIOS = false;
        return false;
    }
    try {
        const { platform } = await import('@tauri-apps/plugin-os');
        cachedIsIOS = (await platform()) === 'ios';
    } catch {
        cachedIsIOS = typeof navigator !== 'undefined' && /iPad|iPhone|iPod/i.test(navigator.userAgent);
    }
    return cachedIsIOS;
}

export function isIOSSync(): boolean {
    if (cachedIsIOS !== null) return cachedIsIOS;
    return typeof navigator !== 'undefined' && /iPad|iPhone|iPod/i.test(navigator.userAgent);
}

export async function iosAudioEnsureListener(callbacks: IosAudioCallbacks): Promise<void> {
    registeredCallbacks = callbacks;
    if (unlistenEvents || !isTauri()) return;
    unlistenEvents = await listen<IosAudioEventPayload>('ios://audio-event', (event) => {
        const payload = event.payload;
        if (!payload) return;
        const now = typeof performance !== 'undefined' ? performance.now() : Date.now();
        switch (payload.type) {
            case 'Ended':
                cachedPlaying = false;
                pendingAutoAdvancedTrackId = null;
                cachedPos = payload.data.duration || payload.data.position;
                cachedDur = payload.data.duration || cachedDur;
                lastSyncAtMs = now;
                registeredCallbacks?.onPlayStateChange(false);
                registeredCallbacks?.onEnded();
                break;
            case 'AutoAdvanced':
                cachedPlaying = true;
                cachedPos = payload.data.position;
                cachedDur = payload.data.duration > 0 ? payload.data.duration : 0;
                pendingAutoAdvancedTrackId = payload.data.track_id;
                lastSyncAtMs = now;
                registeredCallbacks?.onPlayStateChange(true);
                registeredCallbacks?.onEnded(payload.data.track_id);
                break;
            case 'Error':
                cachedPlaying = false;
                lastSyncAtMs = now;
                registeredCallbacks?.onError(payload.data.message);
                break;
            case 'PlayState':
                cachedPlaying = payload.data.playing;
                cachedPos = payload.data.position;
                if (payload.data.duration > 0) cachedDur = payload.data.duration;
                lastSyncAtMs = now;
                registeredCallbacks?.onPlayStateChange(payload.data.playing);
                break;
            case 'TimeUpdate':
                cachedPos = payload.data.position;
                if (payload.data.duration > 0) cachedDur = payload.data.duration;
                cachedPlaying = true;
                lastSyncAtMs = now;
                registeredCallbacks?.onTimeUpdate(cachedPos, cachedDur);
                break;
        }
    });
}

export async function iosAudioPlayUrl(
    url: string,
    volume: number,
    startTime = 0,
    callbacks?: IosAudioCallbacks,
): Promise<void> {
    if (callbacks) {
        await iosAudioEnsureListener(callbacks);
    }
    cachedPos = startTime;
    cachedDur = 0;
    cachedPlaying = true;
    pendingAutoAdvancedTrackId = null;
    lastSyncAtMs = typeof performance !== 'undefined' ? performance.now() : Date.now();
    await invoke('ios_audio_play_url', { url, volume, startSecs: startTime });
}

export function iosAudioPreloadNext(
    trackId: number,
    url: string,
    meta?: IosPreloadTrackMeta,
): void {
    if (!isTauri() || !trackId || !url) return;
    invoke('ios_audio_preload_next', {
        trackId,
        url,
        title: meta?.title ?? null,
        artist: meta?.artist ?? null,
        album: meta?.album ?? null,
        durationSecs: meta?.duration ?? null,
        coverUrl: meta?.coverUrl ?? null,
    }).catch(() => {});
}

export function iosAudioClearNext(): void {
    if (!isTauri()) return;
    invoke('ios_audio_clear_next').catch(() => {});
}

export function iosAudioConsumeAutoAdvanced(trackId: number): boolean {
    if (pendingAutoAdvancedTrackId === trackId) {
        pendingAutoAdvancedTrackId = null;
        return true;
    }
    pendingAutoAdvancedTrackId = null;
    return false;
}

export function iosAudioPause(): void {
    cachedPlaying = false;
    invoke('ios_audio_pause').catch(() => {});
}

export function iosAudioResume(): void {
    cachedPlaying = true;
    lastSyncAtMs = typeof performance !== 'undefined' ? performance.now() : Date.now();
    invoke('ios_audio_resume').catch(() => {});
}

export function iosAudioStop(): void {
    cachedPlaying = false;
    cachedPos = 0;
    cachedDur = 0;
    pendingAutoAdvancedTrackId = null;
    invoke('ios_audio_stop').catch(() => {});
}

export function iosAudioSeek(position: number): void {
    cachedPos = Math.max(0, position);
    lastSyncAtMs = typeof performance !== 'undefined' ? performance.now() : Date.now();
    invoke('ios_audio_seek', { secs: cachedPos }).catch(() => {});
}

export function iosAudioSetVolume(volume: number): void {
    invoke('ios_audio_set_volume', { volume }).catch(() => {});
}

export function iosAudioGetState(): { position: number; duration: number } {
    if (!cachedPlaying) {
        return { position: cachedPos, duration: cachedDur };
    }
    const now = typeof performance !== 'undefined' ? performance.now() : Date.now();
    const elapsed = Math.max(0, (now - lastSyncAtMs) / 1000);
    const est = cachedDur > 0 ? Math.min(cachedPos + elapsed, cachedDur) : cachedPos + elapsed;
    return { position: est, duration: cachedDur };
}
