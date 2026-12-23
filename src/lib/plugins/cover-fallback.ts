import { get, writable } from 'svelte/store';
import { globalProviders, withTimeout } from './providers';
import { pluginStore } from '$lib/stores/plugin-store';
import { appSettings } from '$lib/stores/settings';
import { failedImageUrls } from '$lib/utils/imageRetry';

export type CoverFallbackType = 'artist' | 'album' | 'track';

export interface CoverFallbackQuery {
  type: CoverFallbackType;
  title?: string | null;
  artist?: string | null;
  album?: string | null;
}

const MAX_CACHE_ENTRIES = 300;
const FALLBACK_TIMEOUT_MS = 6000;

/**
 * Reactive map from a failed image URL (e.g. a rate-limited YouTube CDN URL)
 * to an alternate working URL resolved from another cover/metadata provider.
 */
export const coverFallbackUrls = writable<Record<string, string>>({});

const resolvedMap = new Map<string, string>();
const exhaustedUrls = new Set<string>();
const inFlight = new Map<string, Promise<string | null>>();
const triedHostsByKey = new Map<string, Set<string>>();

function getUrlHost(url: string | null | undefined): string | null {
  if (!url) return null;
  try {
    return new URL(url).host.toLowerCase();
  } catch {
    return null;
  }
}

function isHttpUrl(url: string | null | undefined): url is string {
  return !!url && /^https?:\/\//i.test(url);
}

function buildQueryKey(query: CoverFallbackQuery): string {
  const parts = [
    query.type,
    (query.artist || '').trim().toLowerCase(),
    (query.album || '').trim().toLowerCase(),
    (query.title || '').trim().toLowerCase(),
  ];
  return parts.join('|');
}

function evictOldestIfNeeded(): void {
  if (resolvedMap.size < MAX_CACHE_ENTRIES) return;
  const toRemove = Math.ceil(MAX_CACHE_ENTRIES / 3);
  let removed = 0;
  for (const key of resolvedMap.keys()) {
    resolvedMap.delete(key);
    removed++;
    if (removed >= toRemove) break;
  }
  coverFallbackUrls.set(Object.fromEntries(resolvedMap));
}

function isCandidateUsable(
  candidate: string | null | undefined,
  failedUrl: string,
  excludedHosts: Set<string>,
  failedSet: Set<string>,
): candidate is string {
  if (!isHttpUrl(candidate)) return false;
  if (candidate === failedUrl) return false;
  if (failedSet.has(candidate)) return false;
  const host = getUrlHost(candidate);
  if (host && excludedHosts.has(host)) return false;
  return true;
}

function storeFallback(failedUrl: string, alternateUrl: string): void {
  evictOldestIfNeeded();
  resolvedMap.set(failedUrl, alternateUrl);
  coverFallbackUrls.update((prev) =>
    prev[failedUrl] === alternateUrl ? prev : { ...prev, [failedUrl]: alternateUrl },
  );
}

/**
 * Resolve a fallback URL synchronously if one has already been discovered.
 */
export function getCoverFallbackUrl(
  url: string | null | undefined,
  map?: Record<string, string>,
): string | null {
  if (!url) return null;
  if (map && Object.prototype.hasOwnProperty.call(map, url)) {
    return map[url] ?? null;
  }
  return resolvedMap.get(url) ?? null;
}

/**
 * When an external cover or artist image fails (for example, hitting HTTP 429
 * on `lh3.googleusercontent.com` / `yt3.googleusercontent.com`), query other
 * enabled CoverSources and MetadataProviders for an alternate image URL on a
 * different host.
 */
export async function requestCoverFallback(
  failedUrl: string | null | undefined,
  query: CoverFallbackQuery,
): Promise<string | null> {
  if (!isHttpUrl(failedUrl)) return null;

  const existingResolved = resolvedMap.get(failedUrl);
  if (existingResolved && !get(failedImageUrls).has(existingResolved)) {
    return existingResolved;
  }

  if (exhaustedUrls.has(failedUrl)) return null;

  const { offlineMode, coverAutoFetch } = get(appSettings);
  if (offlineMode || !coverAutoFetch) return null;

  const inflightPromise = inFlight.get(failedUrl);
  if (inflightPromise) return inflightPromise;

  const failedHost = getUrlHost(failedUrl);
  const queryKey = buildQueryKey(query);
  let excludedHosts = triedHostsByKey.get(queryKey);
  if (!excludedHosts) {
    excludedHosts = new Set<string>();
    triedHostsByKey.set(queryKey, excludedHosts);
  }
  if (failedHost) excludedHosts.add(failedHost);

  const task = (async (): Promise<string | null> => {
    try {
      const failedSet = get(failedImageUrls);
      const artistNorm = (query.artist || '').trim().toLowerCase();
      const albumNorm = (query.album || '').trim().toLowerCase();
      const titleNorm = (query.title || '').trim().toLowerCase();

      // 1. Try registered CoverSources first (excluding the failed host)
      const runtime = pluginStore.getRuntime();
      if (runtime && runtime.hasCoverSources()) {
        try {
          const results = await withTimeout(
            runtime.resolveCover({
              title: query.title || '',
              artist: query.artist || '',
              album: query.album || undefined,
              type: query.type === 'artist' ? 'artist' : 'cover',
            }),
            FALLBACK_TIMEOUT_MS,
            'coverFallback resolveCover',
          );
          const hit = results.find(
            (r) =>
              r.status === 'success' &&
              isCandidateUsable(r.url, failedUrl, excludedHosts!, failedSet),
          );
          if (hit?.url) {
            storeFallback(failedUrl, hit.url);
            return hit.url;
          }
        } catch (err) {
          console.warn('[CoverFallback] CoverSource lookup failed:', err);
        }
      }

      // 2. Fall back across enabled MetadataProviders in priority order
      const searchText =
        query.type === 'artist'
          ? (query.artist || '').trim()
          : query.type === 'album'
            ? [query.album, query.artist].filter(Boolean).join(' ').trim()
            : [query.title, query.artist].filter(Boolean).join(' ').trim();

      if (!searchText) {
        exhaustedUrls.add(failedUrl);
        return null;
      }

      const providers = globalProviders.getAllMetadataProviders();
      for (const provider of providers) {
        if (query.type === 'artist' && provider.id === 'musicbrainz') continue;
        try {
          const res = await withTimeout(
            Promise.resolve(provider.search(searchText, query.type, 1)),
            FALLBACK_TIMEOUT_MS,
            `coverFallback ${provider.id} search`,
          );

          let candidate: string | undefined;
          if (query.type === 'artist') {
            const artists = res?.artists || [];
            const exact = artists.find(
              (a) =>
                a.name.trim().toLowerCase() === artistNorm &&
                isCandidateUsable(a.avatar_url, failedUrl, excludedHosts!, failedSet),
            );
            const any = artists.find((a) =>
              isCandidateUsable(a.avatar_url, failedUrl, excludedHosts!, failedSet),
            );
            candidate = exact?.avatar_url || any?.avatar_url;
          } else if (query.type === 'album') {
            const albums = res?.albums || [];
            const exact = albums.find(
              (a) =>
                a.title.trim().toLowerCase() === albumNorm &&
                isCandidateUsable(a.cover_url, failedUrl, excludedHosts!, failedSet),
            );
            const any = albums.find((a) =>
              isCandidateUsable(a.cover_url, failedUrl, excludedHosts!, failedSet),
            );
            candidate = exact?.cover_url || any?.cover_url;
          } else {
            const tracks = res?.tracks || [];
            const exact = tracks.find(
              (t) =>
                t.title.trim().toLowerCase() === titleNorm &&
                (!artistNorm || (t.artist || '').trim().toLowerCase().includes(artistNorm)) &&
                isCandidateUsable(t.cover_url, failedUrl, excludedHosts!, failedSet),
            );
            const any = tracks.find((t) =>
              isCandidateUsable(t.cover_url, failedUrl, excludedHosts!, failedSet),
            );
            candidate = exact?.cover_url || any?.cover_url;
          }

          if (candidate) {
            storeFallback(failedUrl, candidate);
            return candidate;
          }
        } catch (err) {
          console.warn(`[CoverFallback] Provider '${provider.id}' failed:`, err);
        }
      }

      exhaustedUrls.add(failedUrl);
      return null;
    } finally {
      inFlight.delete(failedUrl);
    }
  })();

  inFlight.set(failedUrl, task);
  return task;
}

export function clearCoverFallbackCache(): void {
  resolvedMap.clear();
  exhaustedUrls.clear();
  inFlight.clear();
  triedHostsByKey.clear();
  coverFallbackUrls.set({});
}
