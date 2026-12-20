import { writable } from 'svelte/store';

/** Backoff delays (ms) before retrying a rate-limited or transiently failed HTTP(S) image. */
const RETRY_DELAYS_MS = [3000, 7000, 15000, 30000, 60000];
const RECOVERY_GRACE_MS = 15000;
const MAX_CONCURRENT_PROBES = 2;
const MAX_CONCURRENT_PROBES_PER_HOST = 1;
const HOST_BURST_WINDOW_MS = 3000;
const HOST_BURST_THRESHOLD = 2;
const HOST_COOLDOWN_STEPS_MS = [15000, 30000, 60000];
const HOST_PROBE_SPACING_MS = 350;
const MAX_TRACKED_URLS = 300;

interface RetryEntry {
  failed: boolean;
  attempts: number;
  timerId: ReturnType<typeof setTimeout> | null;
  probing: boolean;
}

interface HostState {
  recentFailures: number[];
  cooldownLevel: number;
  cooldownUntil: number;
  activeProbes: number;
  lastProbeFinishedAt: number;
}

const entries = new Map<string, RetryEntry>();
const hostStates = new Map<string, HostState>();
const probeQueue: Array<{ url: string; entry: RetryEntry }> = [];
let activeProbes = 0;
let globalListenersAttached = false;
let spacingDrainTimer: ReturnType<typeof setTimeout> | null = null;

/**
 * Reactive set of image URLs currently in a failed/fallback state.
 * Components should render their SVG placeholder while `$failedImageUrls.has(url)`
 * and automatically swap back to `<img>` when a background retry succeeds.
 */
export const failedImageUrls = writable<Set<string>>(new Set());

function isRetryableUrl(url: string): boolean {
  return /^https?:\/\//i.test(url);
}

function getUrlHost(url: string): string | null {
  try {
    return new URL(url).host.toLowerCase();
  } catch {
    return null;
  }
}

function getHostState(host: string): HostState {
  let state = hostStates.get(host);
  if (!state) {
    state = {
      recentFailures: [],
      cooldownLevel: 0,
      cooldownUntil: 0,
      activeProbes: 0,
      lastProbeFinishedAt: 0,
    };
    hostStates.set(host, state);
  }
  return state;
}

function recordHostFailure(url: string, fromProbe: boolean): void {
  const host = getUrlHost(url);
  if (!host) return;
  const now = Date.now();
  const state = getHostState(host);

  state.recentFailures = state.recentFailures.filter((t) => now - t < HOST_BURST_WINDOW_MS);
  state.recentFailures.push(now);

  // Trigger host cooldown when multiple failures burst (typical CDN 429).
  // Do not escalate cooldown repeatedly within the same active burst window;
  // only escalate when a retry probe itself fails after cooldown.
  const inActiveCooldown = now < state.cooldownUntil;
  if (!fromProbe && inActiveCooldown) {
    return;
  }

  if (state.recentFailures.length >= HOST_BURST_THRESHOLD || (fromProbe && state.cooldownUntil > 0)) {
    const idx = Math.min(state.cooldownLevel, HOST_COOLDOWN_STEPS_MS.length - 1);
    const waitMs = HOST_COOLDOWN_STEPS_MS[idx];
    state.cooldownUntil = Math.max(state.cooldownUntil, now + waitMs);
    if (state.cooldownLevel < HOST_COOLDOWN_STEPS_MS.length - 1) {
      state.cooldownLevel += 1;
    }
  }
}

function recordHostSuccess(url: string): void {
  const host = getUrlHost(url);
  if (!host) return;
  const state = hostStates.get(host);
  if (!state) return;
  state.recentFailures = [];
  state.cooldownLevel = 0;
  state.cooldownUntil = 0;
}

function getHostWaitMs(url: string): number {
  const host = getUrlHost(url);
  if (!host) return 0;
  const state = hostStates.get(host);
  if (!state) return 0;

  const now = Date.now();
  const cooldownWait = Math.max(0, state.cooldownUntil - now);
  const spacingWait =
    state.lastProbeFinishedAt > 0
      ? Math.max(0, state.lastProbeFinishedAt + HOST_PROBE_SPACING_MS - now)
      : 0;
  return Math.max(cooldownWait, spacingWait);
}

function scheduleSpacingDrain(delayMs: number): void {
  if (typeof window === 'undefined' || spacingDrainTimer !== null) return;
  spacingDrainTimer = setTimeout(() => {
    spacingDrainTimer = null;
    drainProbeQueue();
  }, delayMs);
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
  if (probeQueue.length === 0) return;

  let earliestRetryWait = Infinity;
  let i = 0;
  while (activeProbes < MAX_CONCURRENT_PROBES && i < probeQueue.length) {
    const item = probeQueue[i];
    if (entries.get(item.url) !== item.entry || !item.entry.failed || item.entry.probing) {
      probeQueue.splice(i, 1);
      continue;
    }

    const host = getUrlHost(item.url);
    const hostState = host ? getHostState(host) : null;
    if (hostState && hostState.activeProbes >= MAX_CONCURRENT_PROBES_PER_HOST) {
      i += 1;
      continue;
    }

    const waitMs = getHostWaitMs(item.url);
    if (waitMs > 0) {
      earliestRetryWait = Math.min(earliestRetryWait, waitMs);
      i += 1;
      continue;
    }

    probeQueue.splice(i, 1);
    startProbe(item.url, item.entry);
  }

  if (Number.isFinite(earliestRetryWait) && earliestRetryWait > 0) {
    scheduleSpacingDrain(earliestRetryWait);
  }
}

function isQueued(entry: RetryEntry): boolean {
  return probeQueue.some((item) => item.entry === entry);
}

function rescheduleExhausted(filterHost?: string): void {
  for (const [url, entry] of entries) {
    if (!entry.failed || entry.probing || entry.timerId !== null || isQueued(entry) || !isRetryableUrl(url)) {
      continue;
    }
    if (filterHost !== undefined && getUrlHost(url) !== filterHost) {
      continue;
    }
    if (entry.attempts >= RETRY_DELAYS_MS.length) {
      entry.attempts = 0;
    }
    scheduleNextRetry(url, entry);
  }
}

function ensureGlobalListeners(): void {
  if (globalListenersAttached || typeof window === 'undefined') return;
  globalListenersAttached = true;

  window.addEventListener('online', () => {
    rescheduleExhausted();
  });

  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'visible') {
        rescheduleExhausted();
      }
    });
  }
}

function startProbe(url: string, entry: RetryEntry): void {
  if (entries.get(url) !== entry || !entry.failed || entry.probing) return;

  const host = getUrlHost(url);
  const hostState = host ? getHostState(host) : null;

  activeProbes += 1;
  if (hostState) hostState.activeProbes += 1;
  entry.attempts += 1;
  entry.probing = true;

  let finished = false;
  const finishProbe = () => {
    if (finished) return;
    finished = true;
    activeProbes = Math.max(0, activeProbes - 1);
    if (hostState) {
      hostState.activeProbes = Math.max(0, hostState.activeProbes - 1);
      hostState.lastProbeFinishedAt = Date.now();
    }
    drainProbeQueue();
  };

  const probe = new Image();
  probe.onload = () => {
    recordHostSuccess(url);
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

    // If one image on a host just succeeded (e.g. CDN 429 lifted), nudge other
    // exhausted images on that same host instead of requiring a manual refresh.
    if (host) {
      rescheduleExhausted(host);
    }
  };
  probe.onerror = () => {
    recordHostFailure(url, true);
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

  ensureGlobalListeners();

  const baseDelay = RETRY_DELAYS_MS[entry.attempts];
  const jitter = Math.floor(Math.random() * 800);
  const hostWait = getHostWaitMs(url);
  const delay = Math.max(baseDelay + jitter, hostWait);

  entry.timerId = setTimeout(() => {
    entry.timerId = null;
    if (entries.get(url) !== entry || !entry.failed || entry.probing) return;

    const host = getUrlHost(url);
    const hostState = host ? getHostState(host) : null;
    if (
      activeProbes >= MAX_CONCURRENT_PROBES ||
      (hostState && hostState.activeProbes >= MAX_CONCURRENT_PROBES_PER_HOST) ||
      getHostWaitMs(url) > 0
    ) {
      if (!isQueued(entry)) {
        probeQueue.push({ url, entry });
      }
      drainProbeQueue();
      return;
    }

    startProbe(url, entry);
  }, delay);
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

  recordHostFailure(url, false);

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
