// Global registry and execution helpers for plugin-provided playlist generators.
import { writable, get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';

export interface TrackAffinityInfo {
  track_id: number;
  play_count: number;
  avg_completion: number | null;
  last_played_secs_ago: number | null;
  liked: boolean;
}

export interface PlaylistGeneratorContext {
  activity: {
    topTracks: any[];
    recentlyPlayed: any[];
    continueListening: any[];
    topAlbums: any[];
    topArtists: any[];
    trackAffinity?: Record<number, TrackAffinityInfo>;
  };
  library: {
    tracks: any[];
    playlists: any[];
    likedTrackIds: number[];
  };
}

export interface GeneratedTrack {
  // For local tracks
  trackId?: number;
  // For external tracks (resolved via stream providers at playback time)
  sourceType?: string;
  externalId?: string;
  title: string;
  artist: string;
  album?: string;
  duration?: number;
  coverUrl?: string;
}

export interface PlaylistGenerator {
  id: string;
  name: string;
  description: string;
  pluginName?: string;
  coverUrl?: string;
  icon?: string;
  accentColor?: string;
  paramsSchema?: Record<string, any>;
  generate: (params: Record<string, any>, context: PlaylistGeneratorContext) => Promise<GeneratedTrack[]>;
}

export interface RegisteredPlaylistGenerator extends PlaylistGenerator {
  key: string;
  pluginName: string;
}

const generatorsMap = new Map<string, RegisteredPlaylistGenerator>();
export const playlistGenerators = writable<RegisteredPlaylistGenerator[]>([]);

function syncStore(): void {
  playlistGenerators.set(Array.from(generatorsMap.values()));
}

export function makeGeneratorKey(pluginName: string, id: string): string {
  return `${pluginName}:${id}`;
}

export function registerPlaylistGenerator(pluginName: string, generator: PlaylistGenerator): RegisteredPlaylistGenerator {
  if (!generator || typeof generator.id !== 'string' || !generator.id.trim() || typeof generator.generate !== 'function') {
    throw new Error(`Invalid playlist generator registered by '${pluginName}'`);
  }
  const key = makeGeneratorKey(pluginName, generator.id);
  const entry: RegisteredPlaylistGenerator = {
    ...generator,
    key,
    pluginName,
    name: generator.name || generator.id,
    description: generator.description || '',
  };
  generatorsMap.set(key, entry);
  syncStore();
  return entry;
}

export function unregisterPlaylistGenerator(pluginName: string, generatorId: string): boolean {
  const key = makeGeneratorKey(pluginName, generatorId);
  const deleted = generatorsMap.delete(key);
  if (deleted) syncStore();
  return deleted;
}

export function unregisterPluginPlaylistGenerators(pluginName: string): number {
  let removed = 0;
  for (const [key, entry] of generatorsMap.entries()) {
    if (entry.pluginName === pluginName) {
      generatorsMap.delete(key);
      removed++;
    }
  }
  if (removed > 0) syncStore();
  return removed;
}

export function findPlaylistGenerator(keyOrId: string, pluginName?: string): RegisteredPlaylistGenerator | undefined {
  if (pluginName) {
    const exact = generatorsMap.get(makeGeneratorKey(pluginName, keyOrId));
    if (exact) return exact;
  }
  const direct = generatorsMap.get(keyOrId);
  if (direct) return direct;
  for (const entry of generatorsMap.values()) {
    if (entry.id === keyOrId) return entry;
  }
  return undefined;
}

export function getAllPlaylistGenerators(): RegisteredPlaylistGenerator[] {
  return Array.from(generatorsMap.values());
}

export function clearAllPlaylistGenerators(): void {
  generatorsMap.clear();
  syncStore();
}

function stableNegativeId(seed: string): number {
  let hash = 0;
  for (let i = 0; i < seed.length; i++) {
    hash = ((hash << 5) - hash) + seed.charCodeAt(i);
    hash |= 0;
  }
  const abs = Math.abs(hash) || 1;
  return -abs;
}

function normalizeMatchText(value?: string | null): string {
  return (value || '').trim().toLowerCase().replace(/\s+/g, ' ');
}

export function toPlayableExternalTrack(gt: GeneratedTrack): Track {
  const sourceType = gt.sourceType || 'external';
  const externalId = gt.externalId || `${gt.artist || ''}:${gt.title || ''}`;
  const seed = `${sourceType}:${externalId}`;
  return {
    id: stableNegativeId(seed),
    path: `${sourceType}://${externalId}`,
    title: gt.title || 'Unknown Title',
    artist: gt.artist || 'Unknown Artist',
    album: gt.album || null,
    track_number: null,
    disc_number: null,
    duration: gt.duration ?? null,
    album_id: null,
    cover_url: gt.coverUrl || null,
    source_type: sourceType,
    external_id: externalId,
  } as unknown as Track;
}

/**
 * Resolve plugin-generated track descriptors into playable Audion Track objects.
 * Matches local library tracks by trackId or title+artist, builds external tracks
 * when sourceType+externalId are provided, and optionally searches metadata providers.
 */
export async function resolveGeneratedTracks(
  generatedTracks: GeneratedTrack[],
  libTracks: Track[],
  options?: { resolveExternalByQuery?: boolean }
): Promise<Track[]> {
  if (!Array.isArray(generatedTracks) || generatedTracks.length === 0) return [];

  const byId = new Map<number, Track>();
  const byTitleArtist = new Map<string, Track>();
  for (const track of libTracks) {
    byId.set(track.id, track);
    const key = `${normalizeMatchText(track.title)}::${normalizeMatchText(track.artist)}`;
    if (!byTitleArtist.has(key)) {
      byTitleArtist.set(key, track);
    }
  }

  let metadataSearchAvailable = false;
  let globalProvidersRef: typeof import('./providers').globalProviders | null = null;
  if (options?.resolveExternalByQuery) {
    try {
      const { globalProviders } = await import('./providers');
      if (globalProviders.getAllMetadataProviders().length > 0) {
        metadataSearchAvailable = true;
        globalProvidersRef = globalProviders;
      }
    } catch {
      // Ignore if metadata providers unavailable
    }
  }

  const playable: Track[] = [];
  const seenKeys = new Set<string>();

  for (const gt of generatedTracks) {
    if (!gt || typeof gt !== 'object') continue;

    let resolved: Track | null = null;

    if (typeof gt.trackId === 'number') {
      resolved = byId.get(gt.trackId) ?? null;
    }

    if (!resolved && gt.sourceType && gt.externalId) {
      resolved = toPlayableExternalTrack(gt);
    }

    if (!resolved && gt.title) {
      const localKey = `${normalizeMatchText(gt.title)}::${normalizeMatchText(gt.artist)}`;
      resolved = byTitleArtist.get(localKey) ?? null;

      if (!resolved && gt.artist) {
        const titleNorm = normalizeMatchText(gt.title);
        const artistNorm = normalizeMatchText(gt.artist);
        resolved = libTracks.find(
          (t) =>
            normalizeMatchText(t.title) === titleNorm &&
            normalizeMatchText(t.artist).includes(artistNorm)
        ) ?? null;
      }

      if (!resolved && metadataSearchAvailable && globalProvidersRef) {
        try {
          const query = `${gt.title} ${gt.artist || ''}`.trim();
          const result = await globalProvidersRef.searchMetadataCascade(query, 'track', 1);
          const hit = result.tracks?.[0];
          if (hit) {
            resolved = toPlayableExternalTrack({
              sourceType: hit.source_type || hit.provider_id || 'external',
              externalId: String(hit.external_id || hit.id),
              title: hit.title || gt.title,
              artist: hit.artist || gt.artist || 'Unknown Artist',
              album: hit.album || gt.album,
              duration: hit.duration ?? gt.duration,
              coverUrl: hit.cover_url || gt.coverUrl,
            });
          }
        } catch {
          // Skip failed metadata lookup
        }
      }
    }

    if (resolved) {
      const dedupeKey = resolved.id > 0
        ? `local:${resolved.id}`
        : `ext:${resolved.source_type || ''}:${resolved.external_id || resolved.title}`;
      if (!seenKeys.has(dedupeKey)) {
        seenKeys.add(dedupeKey);
        playable.push(resolved);
      }
    }
  }

  return playable;
}

const CONTEXT_CACHE_TTL_MS = 15000;
let cachedContext: {
  value: PlaylistGeneratorContext;
  expiresAt: number;
  signature: string;
} | null = null;

export function invalidatePlaylistGeneratorContextCache(): void {
  cachedContext = null;
}

export async function buildPlaylistGeneratorContext(): Promise<PlaylistGeneratorContext> {
  const {
    topTracks,
    recentlyPlayed,
    continueListening,
    topAlbums,
    topArtists,
    loadActivityData,
  } = await import('$lib/stores/activity');
  const { tracks: libTracks, playlists: libPlaylists } = await import('$lib/stores/library');
  const { likedTrackIds } = await import('$lib/stores/liked');
  const { isTauri } = await import('$lib/api/tauri');

  if (get(topTracks).length === 0 && get(recentlyPlayed).length === 0) {
    try {
      await loadActivityData();
    } catch {
      // Activity loading failure shouldn't block local library generation
    }
  }

  const libraryTrackList = get(libTracks);
  const likedSet = get(likedTrackIds);
  const recentList = get(recentlyPlayed);
  const signature = `${libraryTrackList.length}:${likedSet.size}:${recentList[0]?.id ?? 0}:${recentList.length}`;

  if (cachedContext && Date.now() < cachedContext.expiresAt && cachedContext.signature === signature) {
    return cachedContext.value;
  }

  const trackAffinity: Record<number, TrackAffinityInfo> = {};

  if (isTauri() && libraryTrackList.length > 0) {
    try {
      const { invoke } = await import('@tauri-apps/api/core');
      const trackIds = libraryTrackList.map((t) => t.id).filter((id) => typeof id === 'number' && id > 0);
      if (trackIds.length > 0) {
        const rows = await invoke<TrackAffinityInfo[]>('get_track_affinity', { trackIds });
        if (Array.isArray(rows)) {
          for (const row of rows) {
            trackAffinity[row.track_id] = row;
          }
        }
      }
    } catch {
      // Non-fatal; generators can fall back to topTracks/recentlyPlayed/likedTrackIds
    }
  }

  const value: PlaylistGeneratorContext = {
    activity: {
      topTracks: get(topTracks),
      recentlyPlayed: recentList,
      continueListening: get(continueListening),
      topAlbums: get(topAlbums),
      topArtists: get(topArtists),
      trackAffinity,
    },
    library: {
      tracks: libraryTrackList,
      playlists: get(libPlaylists),
      likedTrackIds: Array.from(likedSet),
    },
  };

  cachedContext = {
    value,
    expiresAt: Date.now() + CONTEXT_CACHE_TTL_MS,
    signature,
  };

  return value;
}

export async function generatePlaylistTracks(
  keyOrId: string,
  params: Record<string, any> = {},
  options?: { pluginName?: string; resolveExternalByQuery?: boolean }
): Promise<{ generator: RegisteredPlaylistGenerator; tracks: Track[]; rawTracks: GeneratedTrack[] }> {
  const gen = findPlaylistGenerator(keyOrId, options?.pluginName);
  if (!gen) {
    throw new Error(`Playlist generator '${keyOrId}' not found`);
  }

  const context = await buildPlaylistGeneratorContext();
  const rawTracks = (await gen.generate(params, context)) || [];
  const tracks = await resolveGeneratedTracks(rawTracks, context.library.tracks, {
    resolveExternalByQuery: options?.resolveExternalByQuery ?? true,
  });

  return { generator: gen, tracks, rawTracks };
}

export function getGeneratorDefaultParams(paramsSchema?: Record<string, any>): Record<string, any> {
  const defaults: Record<string, any> = {};
  const properties = paramsSchema?.properties;
  if (!properties || typeof properties !== 'object') return defaults;

  for (const [key, rawProp] of Object.entries<any>(properties)) {
    if (!rawProp || typeof rawProp !== 'object') continue;
    if (rawProp.default !== undefined) {
      defaults[key] = rawProp.default;
    } else if (Array.isArray(rawProp.enum) && rawProp.enum.length > 0) {
      defaults[key] = rawProp.enum[0];
    } else if (rawProp.type === 'boolean') {
      defaults[key] = false;
    }
  }
  return defaults;
}

export function generatorNeedsInput(paramsSchema?: Record<string, any>): boolean {
  const required = paramsSchema?.required;
  const properties = paramsSchema?.properties;
  if (!Array.isArray(required) || !properties) return false;
  const defaults = getGeneratorDefaultParams(paramsSchema);
  return required.some((field: string) => {
    const val = defaults[field];
    return val === undefined || val === null || val === '';
  });
}

export async function playGeneratedPlaylist(
  keyOrId: string,
  params: Record<string, any> = {},
  options?: { pluginName?: string; context?: any; resolveExternalByQuery?: boolean }
): Promise<boolean> {
  const { generator, tracks } = await generatePlaylistTracks(keyOrId, params, options);
  if (tracks.length === 0) {
    console.warn(`[PlaylistGenerators] Generator '${generator.id}' produced no playable tracks`);
    return false;
  }

  const { playTracks } = await import('$lib/stores/player');
  const { html5ClearPreload } = await import('$lib/services/html5-audio');

  html5ClearPreload();
  playTracks(
    tracks,
    0,
    options?.context || { type: 'playlist' as const, displayName: generator.name || generator.id }
  );
  return true;
}

export async function saveTracksAsPlaylist(
  name: string,
  tracksToSave: Track[],
  coverUrl?: string | null
): Promise<{ playlistId: number; addedCount: number }> {
  const trimmedName = name.trim();
  if (!trimmedName) {
    throw new Error('Playlist name is required');
  }
  if (!tracksToSave.length) {
    throw new Error('Cannot save an empty playlist');
  }

  const { createPlaylist, addTrackToPlaylist, addExternalTrack, getTrackById } = await import('$lib/api/tauri');
  const { loadPlaylists, addExternalTrackToLibrary } = await import('$lib/stores/library');

  const firstCover = coverUrl ?? tracksToSave.find((t) => t.cover_url)?.cover_url ?? null;
  const playlistId = await createPlaylist(trimmedName, firstCover);

  let addedCount = 0;
  for (const track of tracksToSave) {
    let trackId = track.id;
    if (trackId <= 0 && track.source_type && track.external_id) {
      trackId = await addExternalTrack({
        title: track.title || 'Unknown Title',
        artist: track.artist || 'Unknown Artist',
        album: track.album || undefined,
        duration: track.duration ?? undefined,
        cover_url: track.cover_url || undefined,
        source_type: track.source_type,
        external_id: track.external_id,
        stream_url: (track as any).stream_url || undefined,
      });
      const saved = await getTrackById(trackId);
      if (saved) {
        addExternalTrackToLibrary(saved);
      }
    }
    if (trackId > 0) {
      await addTrackToPlaylist(playlistId, trackId);
      addedCount++;
    }
  }

  await loadPlaylists();
  return { playlistId, addedCount };
}
