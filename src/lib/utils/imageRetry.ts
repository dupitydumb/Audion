import { writable } from 'svelte/store';

/** Backoff delays (ms) before retrying a rate-limited or transiently failed HTTP(S) image. */
const RETRY_DELAYS_MS = [3000, 7000, 15000];
const RECOVERY_GRACE_MS = 15000;
const MAX_CONCURRENT_PROBES = 2;
const MAX_TRACKED_URLS = 300;

interface RetryEntry {
  failed: boolean;
  attempts: number;
  timerId: ReturnType<typeof setTimeout> | null;
  probing: boolean;
}

const entries = new Map<string, RetryEntry>();
const probeQueue: Array<{ url: string; entry: RetryEntry }> = [];
let activeProbes = 0;
let onlineListenerAttached = false;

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

function clearEntryTimer(entry: RetryEntry): void {
  if (entry.timerId !== null) {
    clearTimeout(entry.timerId);
    entry.timerId = null;
  }
}

function evictOldestIfNeeded(): void {
  if (entries.size < MAX_TRACKED_URLS) return;
  const toRemove = Math.ceil(MAX_TRACKED_URLS / 3);
  let removed = 0;
  for (const [url, entry] of entries) {
    clearEntryTimer(entry);
    entries.delete(url);
    removed++;
    if (removed >= toRemove) break;
  }
}

function drainProbeQueue(): void {
  while (activeProbes < MAX_CONCURRENT_PROBES && probeQueue.length > 0) {
    const next = probeQueue.shift()!;
    if (entries.get(next.url) !== next.entry || !next.entry.failed || next.entry.probing) {
      continue;
    }
    startProbe(next.url, next.entry);
  }
}

function ensureOnlineListener(): void {
  if (onlineListenerAttached || typeof window === 'undefined') return;
  onlineListenerAttached = true;
  window.addEventListener('online', () => {
    for (const [url, entry] of entries) {
      if (entry.failed && !entry.probing && entry.timerId === null && isRetryableUrl(url)) {
        entry.attempts = 0;
        scheduleNextRetry(url, entry);
      }
    }
  });
}

function startProbe(url: string, entry: RetryEntry): void {
  if (entries.get(url) !== entry || !entry.failed || entry.probing) return;

  activeProbes += 1;
  entry.attempts += 1;
  entry.probing = true;

  let finished = false;
  const finishProbe = () => {
    if (finished) return;
    finished = true;
    activeProbes = Math.max(0, activeProbes - 1);
    drainProbeQueue();
  };

  const probe = new Image();
  probe.onload = () => {
    finishProbe();
    if (entries.get(url) !== entry) return;

    // Keep attempts briefly so an immediate failure on remounted <img> (e.g. no-store/429)
    // continues backing off instead of resetting to 0 and looping forever.
    entry.failed = false;
    entry.probing = false;
    clearEntryTimer(entry);
    entry.timerId = setTimeout(() => {
      entry.timerId = null;
      if (entries.get(url) === entry && !entry.failed) {
        entries.delete(url);
      }
    }, RECOVERY_GRACE_MS);

    publishFailedSet();
  };
  probe.onerror = () => {
    finishProbe();
    if (entries.get(url) !== entry) return;
    entry.probing = false;
    scheduleNextRetry(url, entry);
  };
  probe.src = url;
}

function scheduleNextRetry(url: string, entry: RetryEntry): void {
  if (typeof window === 'undefined' || !isRetryableUrl(url)) return;
  if (!entry.failed || entry.attempts >= RETRY_DELAYS_MS.length || entry.timerId !== null || entry.probing) {
    return;
  }

  ensureOnlineListener();

  const baseDelay = RETRY_DELAYS_MS[entry.attempts];
  const jitter = Math.floor(Math.random() * 800);

  entry.timerId = setTimeout(() => {
    entry.timerId = null;
    if (entries.get(url) !== entry || !entry.failed || entry.probing) return;

    if (activeProbes >= MAX_CONCURRENT_PROBES) {
      probeQueue.push({ url, entry });
      return;
    }

    startProbe(url, entry);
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

  if (existing) {
    clearEntryTimer(existing);
    existing.failed = true;
    existing.probing = false;
    publishFailedSet();
    scheduleNextRetry(url, existing);
    return;
  }

  evictOldestIfNeeded();

  const entry: RetryEntry = {
    failed: true,
    attempts: 0,
    timerId: null,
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
  const wasFailed = existing.failed;
  clearEntryTimer(existing);
  entries.delete(url);
  if (wasFailed) {
    publishFailedSet();
  }
}
