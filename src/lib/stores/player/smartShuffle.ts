// Smart Shuffle: weighted random ordering driven by listening history.
// Pure functions only (no stores / tauri) so the logic is unit-testable.

export interface TrackAffinity {
    track_id: number;
    play_count: number;
    /** average fraction of the track listened to (0..1), null when unknown */
    avg_completion: number | null;
    last_played_secs_ago: number | null;
    liked: boolean;
}

export interface ShuffleTrackLike {
    id: number;
    artist?: string | null;
}

const DAY = 86_400;

export function computeWeight(a: TrackAffinity | undefined): number {
    if (!a) return 1;

    let w = 1;

    if (a.play_count <= 0) {
        w *= 1.1; // small discovery boost so unplayed tracks still surface
    } else {
        // log-scaled: ~50 plays reaches the full +50%
        w *= 1 + 0.5 * Math.min(1, Math.log10(1 + a.play_count) / Math.log10(51));

        if (a.avg_completion !== null && a.avg_completion !== undefined) {
            if (a.avg_completion >= 0.8) w *= 1.3;
            else if (a.avg_completion < 0.3) w *= 0.4;
        }
    }

    if (a.liked) w *= 1.6;

    if (a.last_played_secs_ago !== null && a.last_played_secs_ago !== undefined) {
        if (a.last_played_secs_ago < DAY) w *= 0.25;
        else if (a.last_played_secs_ago < 3 * DAY) w *= 0.6;
    }

    return Math.max(w, 0.01);
}

/**
 * Efraimidis–Spirakis weighted random permutation: key = u^(1/w), sorted descending.
 * Higher weight => likely earlier, but every item keeps a chance.
 */
export function weightedOrder(
    indices: number[],
    weights: number[],
    rng: () => number = Math.random,
): number[] {
    const keyed = indices.map((idx, i) => {
        const u = Math.max(rng(), Number.EPSILON);
        return { idx, key: Math.pow(u, 1 / Math.max(weights[i], 0.01)) };
    });
    keyed.sort((a, b) => b.key - a.key);
    return keyed.map((k) => k.idx);
}

/** Avoid back-to-back tracks by the same artist where an alternative exists nearby. */
export function spreadArtists(
    order: number[],
    artistOf: (index: number) => string,
    lookahead = 8,
): number[] {
    const out = [...order];
    for (let i = 1; i < out.length; i++) {
        const prev = artistOf(out[i - 1]);
        if (!prev || artistOf(out[i]) !== prev) continue;
        const limit = Math.min(out.length, i + 1 + lookahead);
        for (let j = i + 1; j < limit; j++) {
            if (artistOf(out[j]) !== prev) {
                [out[i], out[j]] = [out[j], out[i]];
                break;
            }
        }
    }
    return out;
}

/**
 * Build a full shuffled index order for `queue`, keeping `anchorIndex` at position 0.
 */
export function buildSmartOrder(
    queue: ShuffleTrackLike[],
    anchorIndex: number,
    affinities: TrackAffinity[],
    rng: () => number = Math.random,
): number[] {
    const byId = new Map<number, TrackAffinity>();
    for (const a of affinities) byId.set(a.track_id, a);

    const hasAnchor = anchorIndex >= 0 && anchorIndex < queue.length;
    const others: number[] = [];
    for (let i = 0; i < queue.length; i++) {
        if (hasAnchor && i === anchorIndex) continue;
        others.push(i);
    }

    const weights = others.map((i) => computeWeight(byId.get(queue[i].id)));
    const ordered = weightedOrder(others, weights, rng);

    const artistKey = (i: number) => (queue[i]?.artist ?? '').trim().toLowerCase();
    const full = hasAnchor ? [anchorIndex, ...ordered] : ordered;
    // spreadArtists never touches position 0, so the anchor stays first
    return spreadArtists(full, artistKey);
}
