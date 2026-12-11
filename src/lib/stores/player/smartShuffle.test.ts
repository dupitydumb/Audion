import { describe, it, expect } from 'vitest';
import {
    computeWeight,
    weightedOrder,
    spreadArtists,
    buildSmartOrder,
    type TrackAffinity,
} from './smartShuffle';

function mulberry32(seed: number) {
    return () => {
        seed |= 0;
        seed = (seed + 0x6d2b79f5) | 0;
        let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}

const base = (over: Partial<TrackAffinity> = {}): TrackAffinity => ({
    track_id: 1,
    play_count: 0,
    avg_completion: null,
    last_played_secs_ago: null,
    liked: false,
    ...over,
});

describe('computeWeight', () => {
    it('boosts liked, completed and frequently played tracks', () => {
        const neutral = computeWeight(base({ play_count: 5, avg_completion: 0.5 }));
        const loved = computeWeight(base({ play_count: 40, avg_completion: 0.95, liked: true }));
        expect(loved).toBeGreaterThan(neutral * 1.8);
    });

    it('penalises skipped and just-played tracks', () => {
        const neutral = computeWeight(base({ play_count: 5, avg_completion: 0.5 }));
        const skipped = computeWeight(base({ play_count: 5, avg_completion: 0.1 }));
        const recent = computeWeight(base({ play_count: 5, avg_completion: 0.5, last_played_secs_ago: 600 }));
        expect(skipped).toBeLessThan(neutral);
        expect(recent).toBeLessThan(neutral);
    });

    it('treats unknown tracks as neutral', () => {
        expect(computeWeight(undefined)).toBe(1);
    });
});

describe('weightedOrder', () => {
    it('returns a valid permutation', () => {
        const idx = Array.from({ length: 50 }, (_, i) => i);
        const out = weightedOrder(idx, idx.map(() => 1), mulberry32(1));
        expect([...out].sort((a, b) => a - b)).toEqual(idx);
    });

    it('places high-weight items earlier on average', () => {
        const idx = Array.from({ length: 20 }, (_, i) => i);
        const weights = idx.map((i) => (i === 0 ? 4 : 1));
        let totalPos = 0;
        const runs = 2000;
        const rng = mulberry32(42);
        for (let r = 0; r < runs; r++) {
            totalPos += weightedOrder(idx, weights, rng).indexOf(0);
        }
        // uniform expectation is 9.5
        expect(totalPos / runs).toBeLessThan(6);
    });
});

describe('spreadArtists', () => {
    it('separates adjacent same-artist tracks when possible', () => {
        const artists = ['a', 'a', 'b', 'c'];
        const out = spreadArtists([0, 1, 2, 3], (i) => artists[i]);
        for (let i = 1; i < out.length; i++) {
            expect(artists[out[i]]).not.toBe(artists[out[i - 1]]);
        }
    });
});

describe('buildSmartOrder', () => {
    const queue = Array.from({ length: 30 }, (_, i) => ({ id: i + 1, artist: `artist-${i % 10}` }));

    it('keeps the anchor first and includes every index once', () => {
        const out = buildSmartOrder(queue, 7, [], mulberry32(3));
        expect(out[0]).toBe(7);
        expect([...out].sort((a, b) => a - b)).toEqual(queue.map((_, i) => i));
    });

    it('ranks liked/completed tracks earlier than skipped/recent ones', () => {
        const affinities: TrackAffinity[] = queue.map((t, i) =>
            i < 5
                ? base({ track_id: t.id, play_count: 30, avg_completion: 0.95, liked: true })
                : i >= 25
                  ? base({ track_id: t.id, play_count: 10, avg_completion: 0.1, last_played_secs_ago: 120 })
                  : base({ track_id: t.id }),
        );
        let favAvg = 0;
        let skipAvg = 0;
        const runs = 400;
        const rng = mulberry32(11);
        for (let r = 0; r < runs; r++) {
            const out = buildSmartOrder(queue, 15, affinities, rng);
            favAvg += [0, 1, 2, 3, 4].reduce((s, i) => s + out.indexOf(i), 0) / 5;
            skipAvg += [25, 26, 27, 28, 29].reduce((s, i) => s + out.indexOf(i), 0) / 5;
        }
        expect(favAvg / runs).toBeLessThan(skipAvg / runs - 5);
    });
});
