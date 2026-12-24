import { writable } from 'svelte/store';
import { convertFileSrc, getCoverThumbnailsBatch, isTauri } from '$lib/api/tauri';

const DEFAULT_MAX_DIM = 300;
const BATCH_DEBOUNCE_MS = 16;

/** Reactive map of `originalFilePath -> convertFileSrc(thumbnailPath)` for grid cards */
export const thumbnailUrlMap = writable<Record<string, string>>({});

const resolvedCache = new Map<string, string>();
const inFlight = new Set<string>();
const pendingQueue = new Set<string>();
let flushTimer: ReturnType<typeof setTimeout> | null = null;
let pendingMaxDim = DEFAULT_MAX_DIM;

function isLocalFsPath(p: string | null | undefined): p is string {
    if (!p) return false;
    const trimmed = p.trim();
    if (!trimmed) return false;
    // Skip URLs and data URIs
    if (/^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(trimmed)) return false;
    if (trimmed.startsWith('data:')) return false;
    return true;
}

async function flushPendingThumbnails() {
    flushTimer = null;
    if (pendingQueue.size === 0) return;

    const batch = Array.from(pendingQueue);
    pendingQueue.clear();
    for (const p of batch) inFlight.add(p);

    try {
        const result = await getCoverThumbnailsBatch(batch, pendingMaxDim);
        let changed = false;
        for (const orig of batch) {
            const thumbPath = result[orig];
            if (thumbPath) {
                const assetUrl = convertFileSrc(thumbPath);
                if (resolvedCache.get(orig) !== assetUrl) {
                    resolvedCache.set(orig, assetUrl);
                    changed = true;
                }
            }
        }
        if (changed) {
            const snapshot: Record<string, string> = {};
            for (const [k, v] of resolvedCache.entries()) {
                snapshot[k] = v;
            }
            thumbnailUrlMap.set(snapshot);
        }
    } catch {
        // Silently keep full-res fallback on error
    } finally {
        for (const p of batch) inFlight.delete(p);
    }
}

/**
 * Queue local cover file paths for batched background thumbnail generation (~300px).
 * Deduplicates already-resolved and in-flight paths.
 */
export function requestThumbnails(filePaths: Array<string | null | undefined>, maxDim = DEFAULT_MAX_DIM): void {
    if (!isTauri()) return;
    let added = false;
    for (const raw of filePaths) {
        if (!isLocalFsPath(raw)) continue;
        if (resolvedCache.has(raw) || inFlight.has(raw) || pendingQueue.has(raw)) continue;
        pendingQueue.add(raw);
        added = true;
    }
    if (!added) return;
    pendingMaxDim = maxDim;
    if (!flushTimer) {
        flushTimer = setTimeout(() => {
            void flushPendingThumbnails();
        }, BATCH_DEBOUNCE_MS);
    }
}

/**
 * Resolve a grid cover URL for an album/track local art path:
 * - Returns the cached downscaled thumbnail asset URL if available.
 * - Otherwise queues thumbnail generation in the background and immediately returns `fallbackUrl`
 *   so there is no blank flash.
 */
export function resolveGridThumbnailSrc(
    localArtPath: string | null | undefined,
    fallbackUrl: string | null,
    thumbMap: Record<string, string>,
    maxDim = DEFAULT_MAX_DIM,
): string | null {
    if (!localArtPath || !isLocalFsPath(localArtPath)) {
        return fallbackUrl;
    }
    const cached = thumbMap[localArtPath];
    if (cached) return cached;
    requestThumbnails([localArtPath], maxDim);
    return fallbackUrl;
}

/** Reset internal state (for unit tests) */
export function _resetThumbnailCacheForTests(): void {
    if (flushTimer) {
        clearTimeout(flushTimer);
        flushTimer = null;
    }
    resolvedCache.clear();
    inFlight.clear();
    pendingQueue.clear();
    thumbnailUrlMap.set({});
}
