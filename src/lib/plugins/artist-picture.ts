import { get, writable } from 'svelte/store';
import { globalProviders } from './providers';
import { requestCoverFallback } from './cover-fallback';
import { pluginStore } from '$lib/stores/plugin-store';
import { appSettings } from '$lib/stores/settings';

const inFlight = new Map<string, Promise<string | null>>();
const memoryCache = new Map<string, string | null>();

// Reactive snapshot of cached artist picture URLs keyed by normalized lowercase artist name.
// Lets components read cached pictures synchronously on mount with zero initial-letter flash.
export const artistPictureCache = writable<Record<string, string | null>>({});

const STORAGE_KEY = 'audion_artist_picture_cache_v1';
const HIT_TTL_MS = 14 * 24 * 60 * 60 * 1000; // 14 days
const MISS_TTL_MS = 24 * 60 * 60 * 1000; // 24 hours
const MAX_CACHE_ENTRIES = 1500;

interface CachedArtistEntry {
  url: string | null;
  ts: number;
}

let persistedCache: Record<string, CachedArtistEntry> | null = null;
let persistTimer: ReturnType<typeof setTimeout> | null = null;

function loadPersistedCache(): Record<string, CachedArtistEntry> {
  if (persistedCache) return persistedCache;
  persistedCache = {};
  if (typeof localStorage === 'undefined') return persistedCache;
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      if (parsed && typeof parsed === 'object') {
        persistedCache = parsed;
        const now = Date.now();
        const seeded: Record<string, string | null> = {};
        for (const [k, entry] of Object.entries(persistedCache!)) {
          const ttl = entry?.url ? HIT_TTL_MS : MISS_TTL_MS;
          if (entry && now - entry.ts <= ttl) {
            memoryCache.set(k, entry.url);
            seeded[k] = entry.url;
          }
        }
        artistPictureCache.set(seeded);
      }
    }
  } catch {
    persistedCache = {};
  }
  return persistedCache!;
}

function flushPersistedCache(): void {
  if (typeof localStorage === 'undefined' || !persistedCache) return;
  try {
    const entries = Object.entries(persistedCache);
    if (entries.length > MAX_CACHE_ENTRIES) {
      entries.sort((a, b) => a[1].ts - b[1].ts);
      const trimmed = entries.slice(entries.length - MAX_CACHE_ENTRIES);
      persistedCache = Object.fromEntries(trimmed);
    }
    localStorage.setItem(STORAGE_KEY, JSON.stringify(persistedCache));
  } catch {
    // Ignore storage quota / private mode errors
  }
}

function getCachedUrl(key: string): { hit: boolean; url: string | null } {
  if (memoryCache.has(key)) {
    return { hit: true, url: memoryCache.get(key) ?? null };
  }
  const store = loadPersistedCache();
  const entry = store[key];
  if (!entry) return { hit: false, url: null };

  const ttl = entry.url ? HIT_TTL_MS : MISS_TTL_MS;
  if (Date.now() - entry.ts > ttl) {
    delete store[key];
    return { hit: false, url: null };
  }

  memoryCache.set(key, entry.url);
  return { hit: true, url: entry.url };
}

function setCachedUrl(key: string, url: string | null): void {
  memoryCache.set(key, url);
  artistPictureCache.update((map) => (map[key] === url ? map : { ...map, [key]: url }));
  const store = loadPersistedCache();
  store[key] = { url, ts: Date.now() };
  if (!persistTimer) {
    persistTimer = setTimeout(() => {
      persistTimer = null;
      flushPersistedCache();
    }, 300);
  }
}

function normalizeKey(name: string): string {
  return name.trim().toLowerCase();
}

/**
 * Synchronous cache read for immediate rendering without flashing initials.
 * Pass the `$artistPictureCache` store value when calling inside a Svelte template
 * so updates trigger re-renders automatically.
 */
export function getCachedArtistPicture(
  artistName: string | null | undefined,
  cache?: Record<string, string | null>,
): string | null {
  const trimmed = artistName?.trim();
  if (!trimmed) return null;
  const key = normalizeKey(trimmed);
  if (cache && Object.prototype.hasOwnProperty.call(cache, key)) {
    return cache[key] ?? null;
  }
  const hit = getCachedUrl(key);
  return hit.hit ? hit.url : null;
}

/**
 * Resolve an artist picture URL from:
 * 1. Persistent cache (`localStorage`) + in-memory cache
 * 2. Registered CoverSources supporting `type: 'artist'`
 * 3. Registered MetadataProviders returning `artists[].avatar_url` for `type: 'artist'`
 * 4. Legacy `window.tidalSearchPlugin.searchArtistPictureForRPC` fallback
 */
export async function resolveArtistPicture(artistName: string): Promise<string | null> {
  const trimmed = artistName?.trim();
  if (!trimmed) return null;

  const key = normalizeKey(trimmed);
  const cached = getCachedUrl(key);
  if (cached.hit) {
    return cached.url;
  }

  const { offlineMode, coverAutoFetch } = get(appSettings);
  if (offlineMode || !coverAutoFetch) return null;

  const existing = inFlight.get(key);
  if (existing) return existing;

  const task = (async (): Promise<string | null> => {
    try {
      // 1. Try CoverSources (only if at least one cover source is registered)
      const runtime = pluginStore.getRuntime();
      if (runtime && runtime.hasCoverSources()) {
        const results = await runtime.resolveCover({ title: '', artist: trimmed, type: 'artist' });
        const hit = results.find((r) => r.status === 'success' && !!r.url);
        if (hit?.url) {
          setCachedUrl(key, hit.url);
          return hit.url;
        }
      }

      // 2. Try MetadataProviders (skipping MusicBrainz which does not provide avatars)
      const providers = globalProviders.getAllMetadataProviders();
      let queriedProvider = false;
      let hadProviderError = false;
      for (const provider of providers) {
        if (provider.id === 'musicbrainz') continue;
        queriedProvider = true;
        try {
          const res = await provider.search(trimmed, 'artist', 1);
          const match = res?.artists?.find(
            (a) => a.avatar_url && a.name.trim().toLowerCase() === key,
          ) || res?.artists?.find((a) => !!a.avatar_url);
          if (match?.avatar_url) {
            setCachedUrl(key, match.avatar_url);
            return match.avatar_url;
          }
        } catch {
          hadProviderError = true;
          // try next provider
        }
      }

      // 3. Legacy fallback for Tidal Search plugin
      const legacyPlugin = typeof window !== 'undefined' ? (window as any).tidalSearchPlugin : null;
      if (legacyPlugin?.searchArtistPictureForRPC) {
        const legacyUrl = await legacyPlugin.searchArtistPictureForRPC(trimmed);
        if (legacyUrl) {
          setCachedUrl(key, legacyUrl);
          return legacyUrl;
        }
      }

      // Cache negative misses only when providers were queried cleanly without errors
      if (queriedProvider && !hadProviderError) {
        setCachedUrl(key, null);
      }
      return null;
    } catch {
      return null;
    } finally {
      inFlight.delete(key);
    }
  })();

  inFlight.set(key, task);
  return task;
}

export async function resolveArtistPictureFallback(
  artistName: string,
  failedUrl: string,
): Promise<string | null> {
  const trimmed = artistName?.trim();
  if (!trimmed || !failedUrl) return null;

  const alternate = await requestCoverFallback(failedUrl, {
    type: 'artist',
    artist: trimmed,
  });
  if (alternate) {
    setCachedUrl(normalizeKey(trimmed), alternate);
  }
  return alternate;
}

export function clearArtistPictureMemoryCache(): void {
  memoryCache.clear();
  persistedCache = {};
  artistPictureCache.set({});
  if (persistTimer) {
    clearTimeout(persistTimer);
    persistTimer = null;
  }
  if (typeof localStorage !== 'undefined') {
    try {
      localStorage.removeItem(STORAGE_KEY);
    } catch {
      // ignore
    }
  }
}

// Seed reactive store from persisted cache on module load in the browser
if (typeof localStorage !== 'undefined') {
  loadPersistedCache();
}
