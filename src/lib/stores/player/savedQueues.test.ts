import { describe, it, expect, beforeEach, vi } from 'vitest';
import { get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';

function makeLocalStorage() {
    const data = new Map<string, string>();
    return {
        get length() { return data.size; },
        key(i: number) { return Array.from(data.keys())[i] ?? null; },
        getItem(k: string) { return data.has(k) ? data.get(k)! : null; },
        setItem(k: string, v: string) { data.set(k, String(v)); },
        removeItem(k: string) { data.delete(k); },
        clear() { data.clear(); },
    };
}

function makeTrack(id: number): Track {
    return {
        id,
        path: `/music/track-${id}.flac`,
        title: `Track ${id}`,
        artist: 'Artist',
        album: 'Album',
        track_number: id,
        duration: 200,
        album_id: 1,
        format: 'FLAC',
        bitrate: 1000,
    };
}

describe('savedQueues in queue store (Wave 4)', () => {
    beforeEach(() => {
        vi.resetModules();
        const ls = makeLocalStorage();
        vi.stubGlobal('window', { localStorage: ls });
        vi.stubGlobal('localStorage', ls);
    });

    it('returns null when queue is empty and saves snapshot with index & position when non-empty', async () => {
        const { queue, queueIndex, currentTime } = await import('./stores');
        const { savedQueues, saveCurrentQueueAs, deleteSavedQueue } = await import('./queue');

        queue.set([]);
        expect(saveCurrentQueueAs('Empty')).toBeNull();

        queue.set([makeTrack(1), makeTrack(2), makeTrack(3)]);
        queueIndex.set(1);
        currentTime.set(42.9);

        const slot = saveCurrentQueueAs('Late Night');
        expect(slot).not.toBeNull();
        expect(slot!.name).toBe('Late Night');
        expect(slot!.tracks).toHaveLength(3);
        expect(slot!.queueIndex).toBe(1);
        expect(slot!.position).toBe(42);
        expect(get(savedQueues)).toHaveLength(1);

        // Overwriting same name (case-insensitive) replaces instead of duplicating
        queueIndex.set(2);
        const updated = saveCurrentQueueAs('late night');
        expect(updated!.queueIndex).toBe(2);
        expect(get(savedQueues)).toHaveLength(1);

        // Delete removes slot and updates localStorage
        deleteSavedQueue(updated!.id);
        expect(get(savedQueues)).toHaveLength(0);
    });

    it('caps saved queues at 12 slots and persists across reloads', async () => {
        const { queue, queueIndex } = await import('./stores');
        const { savedQueues, saveCurrentQueueAs } = await import('./queue');

        queue.set([makeTrack(1)]);
        queueIndex.set(0);

        for (let i = 1; i <= 15; i++) {
            saveCurrentQueueAs(`Slot ${i}`);
        }
        expect(get(savedQueues)).toHaveLength(12);
        expect(get(savedQueues)[0].name).toBe('Slot 15');

        vi.resetModules();
        const reloaded = await import('./queue');
        expect(get(reloaded.savedQueues)).toHaveLength(12);
        expect(get(reloaded.savedQueues)[0].name).toBe('Slot 15');
    });
});
