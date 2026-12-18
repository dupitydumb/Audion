import { writable } from 'svelte/store';

/** Backoff delays (ms) before retrying a rate-limited or transiently failed HTTP(S) image. */
const RETRY_DELAYS_MS = [3000, 7000, 15000];
const MAX_TRACKED_URLS = 300;

interface RetryEntry {
  failed: boolean;
  attempts: number;
  timerId: ReturnType<typeof setTimeout> | null;
  probing: boolean;
}

const entries = new Map<string, RetryEntry>();

/**
 * Reactive set of image URLs currently in a failed/fallback state.
 * Components should render their SVG placeholder while `$failedImageUrls.has(url)`
 * and automatically swap back to `<img>` when a background retry succeeds.
 */
export const failedImageUrls = writable<Set<string>>(new Set());

function isRetryableUrl(url: string): boolean {
  return /^https?:\/\//i.test(url);
}

function publishFailedSet(): void {
  const next = new Set<string>();
  for (const [url, entry] of entries) {
    if (entry.failed) {
      next.add(url);
    }
  }
  failedImageUrls.set(next);
}

function evictOldestIfNeeded(): void {
  if (entries.size < MAX_TRACKED_URLS) return;
  const toRemove = Math.ceil(MAX_TRACKED_URLS / 3);
  let removed = 0;
  for (const [url, entry] of entries) {
    if (entry.timerId !== null) {
      clearTimeout(entry.timerId);
    }
    entries.delete(url);
    removed++;
    if (removed >= toRemove) break;
  }
}

function scheduleNextRetry(url: string, entry: RetryEntry): void {
  if (typeof window === 'undefined' || !isRetryableUrl(url)) return;
  if (entry.attempts >= RETRY_DELAYS_MS.length || entry.timerId !== null || entry.probing) {
    return;
  }

  const baseDelay = RETRY_DELAYS_MS[entry.attempts];
  const jitter = Math.floor(Math.random() * 800);

  entry.timerId = setTimeout(() => {
    entry.timerId = null;
    if (!entries.has(url)) return;

    entry.attempts += 1;
    entry.probing = true;

    const probe = new Image();
    probe.onload = () => {
      entries.delete(url);
      publishFailedSet();
    };
    probe.onerror = () => {
      const current = entries.get(url);
      if (!current) return;
      current.probing = false;
      scheduleNextRetry(url, current);
    };
    probe.src = url;
  }, baseDelay + jitter);
}

/**
 * Mark an image URL as failed so its SVG placeholder is shown immediately.
 * For external `http://` / `https://` URLs (e.g. `yt3.googleusercontent.com` hitting 429),
 * schedules automatic background retries with exponential backoff.
 */
export function markImageFailed(url: string | null | undefined): void {
  if (!url) return;

  const existing = entries.get(url);
  if (existing?.failed) {
    return;
  }

  evictOldestIfNeeded();

  const entry: RetryEntry = {
    failed: true,
    attempts: existing?.attempts ?? 0,
    timerId: existing?.timerId ?? null,
    probing: false,
  };

  entries.set(url, entry);
  publishFailedSet();
  scheduleNextRetry(url, entry);
}

/**
 * Clear failure state for a URL (for example, if a component manually loaded it).
 */
export function clearImageFailed(url: string | null | undefined): void {
  if (!url) return;
  const existing = entries.get(url);
  if (!existing) return;
  if (existing.timerId !== null) {
    clearTimeout(existing.timerId);
  }
  entries.delete(url);
  publishFailedSet();
}
