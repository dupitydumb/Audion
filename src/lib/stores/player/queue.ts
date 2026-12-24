// Queue slot helpers and context predicates. No playback logic.
import { get } from 'svelte/store';
import { derived, writable } from 'svelte/store';
import {
    queue, queueIndex, userQueueCount,
    shuffle, shuffledIndices, shuffledIndex,
    repeat, currentTime, duration,
    playbackContext, pluginEvents
} from './stores';
import type { Track } from '$lib/api/tauri';

// Progress as percentage (0-1)
export const progress = derived(
    [currentTime, duration],
    ([$currentTime, $duration]) => {
        if (!$duration || $duration === 0) return 0;
        return $currentTime / $duration;
    }
);

// ─── Shuffle helper ───────────────────────────────────────────────────────────
export function shuffleArray<T>(array: T[]): T[] {
    const arr = [...array];
    for (let i = arr.length - 1; i > 0; i--) {
        const j = Math.floor(Math.random() * (i + 1));
        [arr[i], arr[j]] = [arr[j], arr[i]];
    }
    return arr;
}

// ─── Queue index navigation ───────────────────────────────────────────────────

/**
 * Compute the next queue index without mutating stores (dry=true) or with mutation.
 * Returns null if there is no next track.
 */
export function _advanceQueueIndex(dry = false): number | null {
    const q = get(queue);
    const rep = get(repeat);
    const shuf = get(shuffle);
    const userCount = get(userQueueCount);
    let idx = get(queueIndex);

    if (q.length === 0) return null;

    if (shuf) {
        const shufIndices = get(shuffledIndices);
        let shufIdx = get(shuffledIndex) + 1;

        if (shufIdx >= shufIndices.length) {
            if (rep === 'all') {
                shufIdx = 0;
            } else {
                return null;
            }
        }

        if (!dry) {
            shuffledIndex.set(shufIdx);
            if (userCount > 0) userQueueCount.update(c => Math.max(0, c - 1));
        }
        idx = shufIndices[shufIdx];
    } else if (userCount > 0) {
        idx = idx + 1;
        if (!dry) userQueueCount.update(c => Math.max(0, c - 1));
    } else {
        idx = idx + 1;

        if (idx >= q.length) {
            if (rep === 'all') {
                idx = 0;
            } else {
                return null;
            }
        }
    }

    return idx;
}

// ─── Queue mutations ──────────────────────────────────────────────────────────

export function playNext(tracks: Track[]): void {
    if (tracks.length === 0) return;

    tracks.forEach(t => {
        if (typeof t.id !== 'number' || isNaN(t.id)) {
            const key = t.external_id || t.path || (t as any)?.stream_url || t.title || String(Date.now() + Math.random());
            let hash = 0;
            for (let i = 0; i < key.length; i++) {
                hash = ((hash << 5) - hash) + key.charCodeAt(i);
                hash |= 0;
            }
            t.id = Math.abs(hash) || Date.now();
        }
    });

    const currentIdx = get(queueIndex);
    const insertPosition = Math.min(get(queue).length, Math.max(0, currentIdx + 1));
    const addedCount = tracks.length;

    queue.update(q => {
        const newQueue = [...q];
        newQueue.splice(insertPosition, 0, ...tracks);
        pluginEvents.emit('queueChange', { queue: newQueue, index: currentIdx });
        return newQueue;
    });

    userQueueCount.update(c => c + addedCount);

    if (get(shuffle)) {
        const preInsertLength = get(queue).length - addedCount;
        shuffledIndices.update(indices => {
            const baseIndices = indices.length === preInsertLength
                ? indices
                : Array.from({ length: preInsertLength }, (_, i) => i);
            const shifted = baseIndices.map(i => i >= insertPosition ? i + addedCount : i);
            const newIndices = Array.from({ length: addedCount }, (_, i) => insertPosition + i);
            const curShufIdx = baseIndices.length === indices.length
                ? get(shuffledIndex)
                : Math.max(0, shifted.indexOf(currentIdx));
            if (baseIndices.length !== indices.length) {
                shuffledIndex.set(curShufIdx);
            }
            const insertShufPos = Math.min(curShufIdx + 1, shifted.length);
            const copy = [...shifted];
            copy.splice(insertShufPos, 0, ...newIndices);
            return copy;
        });
    }

    _onReorderComplete?.();
}

export function addToQueue(tracks: Track[]): void {
    tracks.forEach(t => {
        if (typeof t.id !== 'number' || isNaN(t.id)) {
            const key = t.external_id || t.path || (t as any)?.stream_url || t.title || String(Date.now() + Math.random());
            let hash = 0;
            for (let i = 0; i < key.length; i++) {
                hash = ((hash << 5) - hash) + key.charCodeAt(i);
                hash |= 0;
            }
            t.id = Math.abs(hash) || Date.now();
        }
    });

    const currentIdx = get(queueIndex);
    const userCount = get(userQueueCount);
    const insertPosition = Math.min(get(queue).length, currentIdx + 1 + userCount);
    const addedCount = tracks.length;

    queue.update(q => {
        const newQueue = [...q];
        newQueue.splice(insertPosition, 0, ...tracks);
        pluginEvents.emit('queueChange', { queue: newQueue, index: currentIdx });
        return newQueue;
    });

    userQueueCount.update(c => c + addedCount);

    if (get(shuffle)) {
        console.log('Updating shuffle in addToQueue');
        const preInsertLength = get(queue).length - addedCount;
        shuffledIndices.update(indices => {
            const baseIndices = indices.length === preInsertLength
                ? indices
                : Array.from({ length: preInsertLength }, (_, i) => i);
            const shifted = baseIndices.map(i => i >= insertPosition ? i + addedCount : i);
            const newIndices = Array.from({ length: addedCount }, (_, i) => insertPosition + i);
            const curShufIdx = baseIndices.length === indices.length
                ? get(shuffledIndex)
                : Math.max(0, shifted.indexOf(currentIdx));
            if (baseIndices.length !== indices.length) {
                shuffledIndex.set(curShufIdx);
            }
            const insertShufPos = Math.min(curShufIdx + 1 + userCount, shifted.length);
            const copy = [...shifted];
            copy.splice(insertShufPos, 0, ...newIndices);
            return copy;
        });
    }

    // notify playback module to
    // reschedule preload + resync player.rs's queue mirror
    // otherwise, rust's advance/crossfade decisions run off a stale queue
    // it never sees the track we just added
    _onReorderComplete?.();
}

/**
 * Append tracks to the end of the queue without incrementing `userQueueCount`.
 * Used for auto-populated recommendations/radio tracks so manually queued
 * songs (`addToQueue`) still play ahead of them.
 */
export function appendToQueue(tracks: Track[]): void {
    if (tracks.length === 0) return;

    tracks.forEach(t => {
        if (typeof t.id !== 'number' || isNaN(t.id)) {
            const key = t.external_id || t.path || (t as any)?.stream_url || t.title || String(Date.now() + Math.random());
            let hash = 0;
            for (let i = 0; i < key.length; i++) {
                hash = ((hash << 5) - hash) + key.charCodeAt(i);
                hash |= 0;
            }
            t.id = Math.abs(hash) || Date.now();
        }
    });

    const currentIdx = get(queueIndex);
    const addedCount = tracks.length;
    const preInsertLength = get(queue).length;

    queue.update(q => {
        const newQueue = [...q, ...tracks];
        pluginEvents.emit('queueChange', { queue: newQueue, index: currentIdx });
        return newQueue;
    });

    if (get(shuffle)) {
        shuffledIndices.update(indices => {
            const baseIndices = indices.length === preInsertLength
                ? indices
                : Array.from({ length: preInsertLength }, (_, i) => i);
            const newIndices = Array.from({ length: addedCount }, (_, i) => preInsertLength + i);
            return [...baseIndices, ...newIndices];
        });
    }

    _onReorderComplete?.();
}

export function removeFromQueue(index: number): void {
    const currentIdx = get(queueIndex);

    queue.update(q => {
        const newQueue = [...q];
        newQueue.splice(index, 1);
        return newQueue;
    });

    const updatedLen = get(queue).length;
    if (index < currentIdx) {
        queueIndex.update(i => Math.max(0, i - 1));
    } else if (currentIdx >= updatedLen) {
        queueIndex.set(Math.max(0, updatedLen - 1));
    }

    const uCount = get(userQueueCount);
    if (uCount > 0) {
        if (get(shuffle)) {
            const sIndices = get(shuffledIndices);
            const curShufPos = get(shuffledIndex);
            const removedShufPos = sIndices.indexOf(index);
            if (removedShufPos > curShufPos && removedShufPos <= curShufPos + uCount) {
                userQueueCount.update(c => Math.max(0, c - 1));
            }
        } else if (index > currentIdx && index <= currentIdx + uCount) {
            userQueueCount.update(c => Math.max(0, c - 1));
        }
    }

    if (get(shuffle)) {
        shuffledIndices.update(indices => {
            return indices
                .filter(i => i !== index)
                .map(i => i > index ? i - 1 : i);
        });
    }

    if (get(shuffle)) {
        const actualCurrentQIdx = get(queueIndex);
        const sIndices = get(shuffledIndices);
        const ptr = sIndices.indexOf(actualCurrentQIdx);
        if (ptr !== -1) {
            shuffledIndex.set(ptr);
        } else {
            shuffledIndex.set(Math.max(0, Math.min(get(shuffledIndex), sIndices.length - 1)));
        }
    }

    // notify playback module to
    // reschedule preload + resync player.rs's queue mirror
    _onReorderComplete?.();
}

export function reorderQueue(fromIndex: number, toIndex: number): void {
    const currentIdx = get(queueIndex);
    const isShuffle = get(shuffle);

    if (fromIndex === toIndex) return;

    const queueBefore = get(queue);
    if (
        fromIndex < 0 ||
        toIndex < 0 ||
        fromIndex >= queueBefore.length ||
        toIndex >= queueBefore.length
    ) {
        return;
    }

    queue.update(q => {
        const newQueue = [...q];
        const [removed] = newQueue.splice(fromIndex, 1);
        newQueue.splice(toIndex, 0, removed);
        return newQueue;
    });

    if (fromIndex === currentIdx) {
        queueIndex.set(toIndex);
    } else if (fromIndex < currentIdx && toIndex >= currentIdx) {
        queueIndex.update(i => i - 1);
    } else if (fromIndex > currentIdx && toIndex <= currentIdx) {
        queueIndex.update(i => i + 1);
    }

    if (isShuffle) {
        shuffledIndices.update(indices => {
            const fromPos = indices.indexOf(fromIndex);
            const toPos = indices.indexOf(toIndex);

            const remapped = indices.map(i => {
                if (i === fromIndex) return toIndex;
                if (fromIndex < toIndex) {
                    if (i > fromIndex && i <= toIndex) return i - 1;
                } else {
                    if (i >= toIndex && i < fromIndex) return i + 1;
                }
                return i;
            });

            if (fromPos !== -1 && toPos !== -1 && fromPos !== toPos) {
                const [moved] = remapped.splice(fromPos, 1);
                remapped.splice(toPos, 0, moved);
            }

            return remapped;
        });

        const currentQueueIdx = get(queueIndex);
        const ptr = get(shuffledIndices).indexOf(currentQueueIdx);
        if (ptr !== -1) {
            shuffledIndex.set(ptr);
        }
    }

    pluginEvents.emit('queueChange', { queue: get(queue), index: get(queueIndex) });

    // Notify playback module to reschedule preload
    _onReorderComplete?.();
}

let _onReorderComplete: (() => void) | null = null;
export function registerReorderCallback(cb: () => void): void {
    _onReorderComplete = cb;
}

export function clearUpcoming(): void {
    const currentIdx = get(queueIndex);
    queue.update(q => q.slice(0, currentIdx + 1));
    userQueueCount.set(0);

    if (get(shuffle)) {
        shuffledIndices.update(indices => indices.filter(i => i <= currentIdx));
        const ptr = get(shuffledIndices).indexOf(currentIdx);
        shuffledIndex.set(ptr !== -1 ? ptr : 0);
    }

    // notify playback module to
    // reschedule preload + resync player.rs's queue mirror
    _onReorderComplete?.();
}

// ─── Context predicates ───────────────────────────────────────────────────────

export function isPlaylistPlaying(playlistId: number): boolean {
    const ctx = get(playbackContext);
    return ctx?.type === 'playlist' && ctx.playlistId === playlistId;
}

export function isAlbumPlaying(albumId: number): boolean {
    const ctx = get(playbackContext);
    return ctx?.type === 'album' && ctx.albumId === albumId;
}

export function isArtistPlaying(artistName: string): boolean {
    const ctx = get(playbackContext);
    return ctx?.type === 'artist' && ctx.artistName === artistName;
}

// ─── Multiple Saved Queues ────────────────────────────────────────────────────

export interface SavedQueueSlot {
    id: string;
    name: string;
    tracks: Track[];
    queueIndex: number;
    position: number;
    savedAt: number;
}

const SAVED_QUEUES_KEY = 'audion_saved_queues_v1';

function loadSavedQueues(): SavedQueueSlot[] {
    if (typeof window === 'undefined') return [];
    try {
        const raw = localStorage.getItem(SAVED_QUEUES_KEY);
        if (!raw) return [];
        const parsed = JSON.parse(raw);
        return Array.isArray(parsed) ? parsed : [];
    } catch {
        return [];
    }
}

function persistSavedQueues(slots: SavedQueueSlot[]): void {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(SAVED_QUEUES_KEY, JSON.stringify(slots));
    } catch (err) {
        console.warn('[Queue] Failed to persist saved queues:', err);
    }
}

export const savedQueues = writable<SavedQueueSlot[]>(loadSavedQueues());

export function saveCurrentQueueAs(name: string): SavedQueueSlot | null {
    const q = get(queue);
    if (q.length === 0) return null;
    const trimmed = name.trim() || `Queue ${new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`;
    const slot: SavedQueueSlot = {
        id: `q_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 6)}`,
        name: trimmed,
        tracks: q.map((t) => ({ ...t })),
        queueIndex: Math.max(0, Math.min(get(queueIndex), q.length - 1)),
        position: Math.floor(get(currentTime) || 0),
        savedAt: Date.now(),
    };
    savedQueues.update((list) => {
        const next = [slot, ...list.filter((s) => s.name.toLowerCase() !== trimmed.toLowerCase())].slice(0, 12);
        persistSavedQueues(next);
        return next;
    });
    return slot;
}

export function deleteSavedQueue(id: string): void {
    savedQueues.update((list) => {
        const next = list.filter((s) => s.id !== id);
        persistSavedQueues(next);
        return next;
    });
}
