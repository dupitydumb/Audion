import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get, writable } from 'svelte/store';

vi.mock('$lib/stores/mobile', () => ({
    detectIsMobileSync: () => true,
    isMobilePlatform: writable(true),
    isWideMobile: writable(false),
    isTV: writable(false),
}));

import {
    queue,
    queueIndex,
    userQueueCount,
    shuffle,
    shuffledIndices,
    shuffledIndex,
} from './stores';
import { addToQueue, appendToQueue, registerReorderCallback } from './queue';

function makeTrack(id: number, overrides: Record<string, any> = {}) {
    return {
        id,
        path: `youtube://vid-${id}`,
        title: `Track ${id}`,
        artist: `Artist ${id}`,
        source_type: 'youtube',
        external_id: `vid-${id}`,
        ...overrides,
    } as any;
}

describe('appendToQueue', () => {
    const reorderSpy = vi.fn();

    beforeEach(() => {
        reorderSpy.mockClear();
        registerReorderCallback(reorderSpy);
        queue.set([]);
        queueIndex.set(0);
        userQueueCount.set(0);
        shuffle.set(false);
        shuffledIndices.set([]);
        shuffledIndex.set(0);
    });

    it('appends recommendations after manually queued tracks without incrementing userQueueCount', () => {
        queue.set([makeTrack(1)]);
        queueIndex.set(0);

        appendToQueue([makeTrack(10), makeTrack(11)]);
        expect(get(queue).map(t => t.id)).toEqual([1, 10, 11]);
        expect(get(userQueueCount)).toBe(0);
        expect(reorderSpy).toHaveBeenCalledTimes(1);

        // A manual addToQueue pick should jump ahead of the appended recommendations
        addToQueue([makeTrack(99)]);
        expect(get(queue).map(t => t.id)).toEqual([1, 99, 10, 11]);
        expect(get(userQueueCount)).toBe(1);
    });

    it('appends new indices to shuffledIndices when shuffle is enabled', () => {
        queue.set([makeTrack(1), makeTrack(2)]);
        queueIndex.set(1);
        shuffle.set(true);
        shuffledIndices.set([1, 0]);
        shuffledIndex.set(0);

        appendToQueue([makeTrack(3), makeTrack(4)]);

        expect(get(queue).map(t => t.id)).toEqual([1, 2, 3, 4]);
        expect(get(shuffledIndices)).toEqual([1, 0, 2, 3]);
        expect(get(userQueueCount)).toBe(0);
        expect(reorderSpy).toHaveBeenCalledTimes(1);
    });
});
