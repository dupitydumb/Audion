import { describe, it, expect, beforeEach } from 'vitest';
import { get } from 'svelte/store';
import { abLoop } from './abLoop';

describe('abLoop store (Wave 4)', () => {
    beforeEach(() => {
        abLoop.clear();
    });

    it('cycles through unset -> set A -> set B (active) -> cleared', () => {
        expect(get(abLoop)).toEqual({ pointA: null, pointB: null, active: false, trackId: null });

        expect(abLoop.cycle(12.5, 101)).toBe('set-a');
        expect(get(abLoop)).toEqual({ pointA: 12.5, pointB: null, active: false, trackId: 101 });

        expect(abLoop.cycle(45.0, 101)).toBe('set-b');
        expect(get(abLoop)).toEqual({ pointA: 12.5, pointB: 45.0, active: true, trackId: 101 });

        expect(abLoop.cycle(20.0, 101)).toBe('cleared');
        expect(get(abLoop)).toEqual({ pointA: null, pointB: null, active: false, trackId: null });
    });

    it('auto-orders inverted A/B points and rejects intervals shorter than 0.5s', () => {
        abLoop.setPointA(40, 101);
        abLoop.setPointB(15, 101);
        expect(get(abLoop)).toEqual({ pointA: 15, pointB: 40, active: true, trackId: 101 });

        // Too close (< 0.5s) via setPointB is ignored
        abLoop.setPointA(10, 101);
        abLoop.setPointB(10.2, 101);
        expect(get(abLoop).active).toBe(false);
        expect(get(abLoop).pointB).toBeNull();

        // Too close via cycle clears cleanly
        expect(abLoop.cycle(10.1, 101)).toBe('cleared');
        expect(get(abLoop).pointA).toBeNull();
    });

    it('resets point A when trackId changes during cycle', () => {
        abLoop.setPointA(30, 101);
        expect(abLoop.cycle(5, 202)).toBe('set-a');
        expect(get(abLoop)).toEqual({ pointA: 5, pointB: null, active: false, trackId: 202 });
    });
});
