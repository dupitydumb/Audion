import {
    lookupTrackMetadataAll,
    getReleaseMbInfo,
    getArtistMusicBrainzInfo,
    proxyFetch,
    type EnrichedField,
    type MultiProviderEnrichment,
    type Track,
    type Album,
} from '$lib/api/tauri';
import {
    globalProviders,
    type MetadataProvider,
    type MetadataTrackEnrichResult,
    type MetadataTrackItem,
} from '$lib/plugins/providers';
import { parseTrackMetadata } from '$lib/utils/metadata';

const ENRICHER_UA = 'Audion/1.6.5 (https://audionplayer.com)';
const PLUGIN_ENRICH_TIMEOUT_MS = 8000;

async function proxyJson<T>(url: string): Promise<T | null> {
    try {
        const resp = await withTimeout(
            proxyFetch(url, 'GET', { 'User-Agent': ENRICHER_UA, Accept: 'application/json' }),
            10000,
        );
        if (!resp || (typeof resp.status === 'number' && (resp.status < 200 || resp.status >= 300))) {
            return null;
        }
        const rawBody = typeof resp.body === 'string' ? resp.body : JSON.stringify(resp.body ?? '');
        if (!rawBody) return null;
        return JSON.parse(rawBody) as T;
    } catch {
        return null;
    }
}

function cleanDiscogsName(name: string): string {
    return name.trim().replace(/\s+\(\d+\)$/, '').trim();
}

function withTimeout<T>(promise: Promise<T>, ms: number): Promise<T> {
    return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error('Provider enrich timeout')), ms);
        promise.then(
            (val) => {
                clearTimeout(timer);
                resolve(val);
            },
            (err) => {
                clearTimeout(timer);
                reject(err);
            },
        );
    });
}

function normalizeMatch(s: string): string {
    return s
        .toLowerCase()
        .replace(/[^a-z0-9\p{L}\p{N}]+/gu, ' ')
        .trim()
        .replace(/\s+/g, ' ');
}

function stripBrackets(s: string): string {
    return normalizeMatch(s.replace(/\([^)]*\)|\[[^\]]*\]/g, ' '));
}

export function scorePluginTrackMatch(
    wantArtist: string,
    wantTitle: string,
    gotArtist: string,
    gotTitle: string,
): number {
    const wa = normalizeMatch(wantArtist);
    const wt = normalizeMatch(wantTitle);
    const ga = normalizeMatch(gotArtist);
    const gt = normalizeMatch(gotTitle);

    let score = 0;
    if (gt && gt === wt) {
        score += 50;
    } else if (wt && stripBrackets(gotTitle) === stripBrackets(wantTitle)) {
        score += 38;
    } else if (wt && gt && (gt.includes(wt) || wt.includes(gt))) {
        score += 22;
    } else {
        return -10;
    }

    if (ga && ga === wa) {
        score += 50;
    } else if (wa && ga && (ga.includes(wa) || wa.includes(ga))) {
        score += 30;
    } else {
        const tokens = wa.split(' ').filter((t) => t.length > 2);
        const hits = tokens.filter((t) => ga.includes(t)).length;
        if (hits > 0) score += 18;
        else return -10;
    }

    return score;
}

function toStringValue(val: unknown): string | null {
    if (val === null || val === undefined) return null;
    if (Array.isArray(val)) {
        const joined = val
            .map((v) => String(v ?? '').trim())
            .filter(Boolean)
            .join('; ');
        return joined || null;
    }
    if (typeof val === 'boolean') return val ? '1' : '0';
    const str = String(val).trim();
    return str || null;
}

function extractYear(raw: string | null): string | null {
    if (!raw) return null;
    const m = raw.match(/\b(19|20)\d{2}\b/);
    return m ? m[0] : null;
}

/**
 * Normalize a plugin's `enrichTrack` result or `MetadataTrackItem` into canonical
 * Audion field IDs compatible with `MultiProviderEnrichment.fields`.
 */
export function normalizePluginEnrichFields(
    raw: MetadataTrackEnrichResult | MetadataTrackItem,
): { fields: Record<string, string>; coverUrl: string | null } {
    const fields: Record<string, string> = {};
    const put = (key: string, val: unknown) => {
        const str = toStringValue(val);
        if (str) fields[key] = str;
    };

    put('title', raw.title);
    put('artist', raw.artist);
    put('album', raw.album);
    put('AlbumArtist', raw.album_artist ?? raw.albumArtist);

    if (typeof raw.track_number === 'number' && raw.track_number > 0) {
        fields.track_number = String(Math.floor(raw.track_number));
    }
    if (typeof raw.track_total === 'number' && raw.track_total > 0) {
        fields.TrackTotal = String(Math.floor(raw.track_total));
    }
    if (typeof raw.disc_number === 'number' && raw.disc_number > 0) {
        fields.disc_number = String(Math.floor(raw.disc_number));
    }
    if (typeof raw.disc_total === 'number' && raw.disc_total > 0) {
        fields.DiscTotal = String(Math.floor(raw.disc_total));
    }

    const releaseDate = toStringValue(raw.release_date ?? raw.releaseDate);
    if (releaseDate) fields.ReleaseDate = releaseDate;

    const yearStr = toStringValue(raw.year) ?? extractYear(releaseDate);
    if (yearStr) {
        const y = extractYear(yearStr) ?? yearStr;
        fields.Year = y;
    }

    put('Genre', raw.genre ?? raw.genres);
    put('STYLE', raw.style ?? raw.styles);
    put('Bpm', raw.bpm);
    put('InitialKey', raw.initial_key ?? raw.initialKey ?? raw.key);
    put('Mood', raw.mood ?? raw.moods);
    put('Composer', raw.composer ?? raw.composers);
    put('Producer', raw.producer ?? raw.producers);
    put('Engineer', raw.engineer ?? raw.engineers);
    put('MixEngineer', raw.mix_engineer ?? raw.mixEngineer);
    put('Conductor', raw.conductor);
    put('Remixer', raw.remixer);
    put('Label', raw.label);
    put('CatalogNumber', raw.catalog_number ?? raw.catalogNumber);
    put('ReleaseCountry', raw.country);
    put('Barcode', raw.barcode);
    put('OriginalMediaType', raw.media_type ?? raw.mediaType);
    put('Isrc', raw.isrc);
    put('CopyrightMessage', raw.copyright);

    if (typeof raw.explicit === 'boolean') {
        if (raw.explicit) fields.ParentalAdvisory = 'Explicit';
    } else if (typeof raw.explicit === 'string' && raw.explicit.trim()) {
        fields.ParentalAdvisory = raw.explicit.trim();
    }

    if (typeof raw.rating === 'number' && Number.isFinite(raw.rating) && raw.rating > 0) {
        const clamped = Math.min(5, Math.max(1, Math.round(raw.rating)));
        fields.Rating = String(clamped);
    }

    // Preserve any custom/extra tags returned under `raw.tags`
    if (raw.tags && typeof raw.tags === 'object' && !Array.isArray(raw.tags)) {
        for (const [tagKey, tagVal] of Object.entries(raw.tags)) {
            const cleanKey = tagKey.trim();
            if (!cleanKey || cleanKey.startsWith('_')) continue;
            const str = toStringValue(tagVal);
            if (str && !(cleanKey in fields)) {
                fields[cleanKey] = str;
            }
        }
    }

    const coverUrl =
        typeof raw.cover_url === 'string' && raw.cover_url.trim().startsWith('http')
            ? raw.cover_url.trim()
            : null;

    return { fields, coverUrl };
}

async function querySinglePluginProvider(
    provider: MetadataProvider,
    artist: string,
    title: string,
    track: Track,
    existingIsrc: string | null,
): Promise<{ name: string; fields: Record<string, string>; coverUrl: string | null } | null> {
    try {
        // 1. Prefer dedicated `enrichTrack` hook when implemented by the plugin
        if (typeof provider.enrichTrack === 'function') {
            const res = await withTimeout(
                Promise.resolve(
                    provider.enrichTrack({
                        title,
                        artist,
                        album: track.album ?? null,
                        duration: track.duration ?? null,
                        external_id: track.external_id ?? null,
                        source_type: track.source_type ?? null,
                        isrc: existingIsrc,
                    }),
                ),
                PLUGIN_ENRICH_TIMEOUT_MS,
            );
            if (res && typeof res === 'object') {
                const normalized = normalizePluginEnrichFields(res);
                if (Object.keys(normalized.fields).length > 0 || normalized.coverUrl) {
                    return { name: provider.name || provider.id, ...normalized };
                }
            }
            return null;
        }

        // 2. Fallback: search track via standard MetadataProvider.search() + optional getTrack()
        if (typeof provider.search !== 'function') return null;
        const query = `${artist} ${title}`.trim();
        const searchRes = await withTimeout(
            Promise.resolve(provider.search(query, 'track', 1)),
            PLUGIN_ENRICH_TIMEOUT_MS,
        );
        const candidates = searchRes?.tracks ?? [];
        if (candidates.length === 0) return null;

        let best: MetadataTrackItem | null = null;
        let bestScore = -1;
        for (const cand of candidates.slice(0, 8)) {
            const s = scorePluginTrackMatch(artist, title, cand.artist || '', cand.title || '');
            if (s > bestScore) {
                bestScore = s;
                best = cand;
            }
        }
        if (!best || bestScore < 40) return null;

        let detailed: MetadataTrackItem = best;
        if (typeof provider.getTrack === 'function' && best.id) {
            try {
                const full = await withTimeout(
                    Promise.resolve(provider.getTrack(best.id)),
                    PLUGIN_ENRICH_TIMEOUT_MS,
                );
                if (full) {
                    detailed = { ...best, ...full };
                }
            } catch {
                // Keep search hit if getTrack fails
            }
        }

        const normalized = normalizePluginEnrichFields(detailed);
        if (Object.keys(normalized.fields).length === 0 && !normalized.coverUrl) {
            return null;
        }
        return { name: provider.name || provider.id, ...normalized };
    } catch (err) {
        console.warn(`[Enricher] Plugin provider "${provider.id}" lookup failed:`, err);
        return null;
    }
}

export interface EnrichTrackOptions {
    builtInProviders: string[];
    includePlugins: boolean;
    /** Optional override for unit tests; defaults to globalProviders.getAllMetadataProviders() */
    pluginProvidersOverride?: MetadataProvider[];
}

/**
 * Query enabled built-in Rust providers (MusicBrainz, Deezer, iTunes, Discogs) AND
 * enabled installed plugin MetadataProviders concurrently, merging all discovered fields
 * with per-field source attribution.
 */
export async function enrichTrackWithProviders(
    track: Track,
    options: EnrichTrackOptions,
): Promise<MultiProviderEnrichment> {
    const artist = (track.artist || '').trim();
    const title = (track.title || '').trim();
    if (!artist || !title) {
        return { found: false, providers_matched: [], fields: {}, cover_url: null };
    }

    const parsed = parseTrackMetadata(track);
    const existingIsrc = parsed.rawTags.Isrc ?? null;

    const builtInTask: Promise<MultiProviderEnrichment> =
        options.builtInProviders.length > 0
            ? lookupTrackMetadataAll(artist, title, track.album, options.builtInProviders).catch(
                  (err) => {
                      console.warn('[Enricher] Built-in providers lookup failed:', err);
                      return { found: false, providers_matched: [], fields: {}, cover_url: null };
                  },
              )
            : Promise.resolve({ found: false, providers_matched: [], fields: {}, cover_url: null });

    const pluginList = options.includePlugins
        ? (options.pluginProvidersOverride ?? globalProviders.getAllMetadataProviders()).filter(
              // Skip built-in JS MusicBrainz shim so we don't double-query MusicBrainz
              (p) => p.id.toLowerCase() !== 'musicbrainz',
          )
        : [];

    const pluginTasks = pluginList.map((p) =>
        querySinglePluginProvider(p, artist, title, track, existingIsrc),
    );

    const [builtInResult, ...pluginResults] = await Promise.all([builtInTask, ...pluginTasks]);

    const fields: Record<string, EnrichedField> = { ...(builtInResult.fields ?? {}) };
    const providersMatched: string[] = [...(builtInResult.providers_matched ?? [])];
    let coverUrl: string | null = builtInResult.cover_url ?? null;

    for (const pr of pluginResults) {
        if (!pr) continue;
        if (!providersMatched.includes(pr.name)) {
            providersMatched.push(pr.name);
        }
        if (!coverUrl && pr.coverUrl) {
            coverUrl = pr.coverUrl;
        }
        for (const [key, value] of Object.entries(pr.fields)) {
            if (!value) continue;
            // Built-in canonical fields take priority when already populated; plugin fills missing
            // fields and supplies any plugin-specific/custom tags (e.g. Mood, InitialKey, EVENT).
            if (!(key in fields)) {
                fields[key] = { value, source: pr.name };
            }
        }
    }

    return {
        found: Object.keys(fields).length > 0,
        providers_matched: providersMatched,
        fields,
        cover_url: coverUrl,
    };
}

// ── Album Multi-Provider Enricher ─────────────────────────────────────────────

interface PartialEntityResult {
    name: string;
    fields: Record<string, string>;
    imageUrl: string | null;
}

async function fetchAlbumDeezer(albumName: string, artistName: string): Promise<PartialEntityResult | null> {
    const q = artistName
        ? `artist:"${artistName.replace(/"/g, '')}" album:"${albumName.replace(/"/g, '')}"`
        : albumName;
    const search = await proxyJson<{ data?: Array<{ id: number; title?: string; artist?: { name?: string }; cover_xl?: string; cover_big?: string }> }>(
        `https://api.deezer.com/search/album?q=${encodeURIComponent(q)}&limit=5`,
    );
    const items = search?.data ?? [];
    if (items.length === 0) return null;
    const best =
        items.find((it) => normalizeMatch(it.title || '') === normalizeMatch(albumName)) ?? items[0];
    const detail = await proxyJson<any>(`https://api.deezer.com/album/${best.id}`);
    const src = detail || best;

    const fields: Record<string, string> = {};
    if (src.artist?.name) fields.AlbumArtist = String(src.artist.name);
    if (src.release_date) {
        fields.ReleaseDate = String(src.release_date);
        const y = extractYear(String(src.release_date));
        if (y) fields.Year = y;
    }
    if (src.label) fields.Label = String(src.label);
    if (src.upc) fields.Barcode = String(src.upc);
    if (typeof src.nb_tracks === 'number' && src.nb_tracks > 0) {
        fields.TrackTotal = String(src.nb_tracks);
    }
    if (src.explicit_lyrics) fields.ParentalAdvisory = 'Explicit';
    const genres: string[] = Array.isArray(src.genres?.data)
        ? src.genres.data.map((g: any) => String(g?.name || '').trim()).filter(Boolean)
        : [];
    if (genres.length > 0) fields.Genre = genres.join('; ');
    const imageUrl = src.cover_xl || src.cover_big || best.cover_xl || best.cover_big || null;

    return Object.keys(fields).length > 0 || imageUrl
        ? { name: 'Deezer', fields, imageUrl }
        : null;
}

async function fetchAlbumItunes(albumName: string, artistName: string): Promise<PartialEntityResult | null> {
    const term = `${artistName} ${albumName}`.trim();
    const search = await proxyJson<{ results?: any[] }>(
        `https://itunes.apple.com/search?term=${encodeURIComponent(term)}&entity=album&media=music&limit=5`,
    );
    const items = search?.results ?? [];
    if (items.length === 0) return null;
    const best =
        items.find((it) => normalizeMatch(it.collectionName || '') === normalizeMatch(albumName)) ??
        items[0];
    const fields: Record<string, string> = {};
    if (best.artistName) fields.AlbumArtist = String(best.artistName);
    if (best.primaryGenreName) fields.Genre = String(best.primaryGenreName);
    if (best.releaseDate) {
        const d = String(best.releaseDate).split('T')[0];
        fields.ReleaseDate = d;
        const y = extractYear(d);
        if (y) fields.Year = y;
    }
    if (typeof best.trackCount === 'number' && best.trackCount > 0) {
        fields.TrackTotal = String(best.trackCount);
    }
    if (best.country) fields.ReleaseCountry = String(best.country);
    if (best.copyright) fields.CopyrightMessage = String(best.copyright);
    if (best.collectionExplicitness === 'explicit') fields.ParentalAdvisory = 'Explicit';
    const imageUrl = best.artworkUrl100
        ? String(best.artworkUrl100).replace('100x100bb', '1000x1000bb')
        : null;

    return Object.keys(fields).length > 0 || imageUrl
        ? { name: 'iTunes', fields, imageUrl }
        : null;
}

async function fetchAlbumDiscogs(albumName: string, artistName: string): Promise<PartialEntityResult | null> {
    const params = new URLSearchParams({
        release_title: albumName,
        type: 'release',
        per_page: '5',
    });
    if (artistName) params.set('artist', artistName);
    const search = await proxyJson<{ results?: any[] }>(
        `https://api.discogs.com/database/search?${params.toString()}`,
    );
    const hit = search?.results?.[0];
    if (!hit?.id) return null;

    const detail = await proxyJson<any>(`https://api.discogs.com/releases/${hit.id}`);
    const fields: Record<string, string> = {};
    const imageUrl =
        typeof hit.cover_image === 'string' &&
        hit.cover_image.startsWith('http') &&
        !hit.cover_image.endsWith('spacer.gif')
            ? hit.cover_image
            : null;

    if (detail) {
        if (detail.year && detail.year >= 1900) fields.Year = String(detail.year);
        if (detail.released) fields.ReleaseDate = String(detail.released);
        if (detail.country) fields.ReleaseCountry = String(detail.country);
        if (Array.isArray(detail.genres) && detail.genres.length > 0) {
            fields.Genre = detail.genres.join('; ');
        }
        if (Array.isArray(detail.styles) && detail.styles.length > 0) {
            fields.STYLE = detail.styles.join('; ');
        }
        const firstLabel = Array.isArray(detail.labels) ? detail.labels[0] : null;
        if (firstLabel?.name) fields.Label = cleanDiscogsName(String(firstLabel.name));
        if (firstLabel?.catno && String(firstLabel.catno).toLowerCase() !== 'none') {
            fields.CatalogNumber = String(firstLabel.catno);
        }
        const firstFmt = Array.isArray(detail.formats) ? detail.formats[0] : null;
        if (firstFmt?.name) fields.OriginalMediaType = String(firstFmt.name);
        const bc = Array.isArray(detail.identifiers)
            ? detail.identifiers.find((id: any) => String(id?.type || '').toLowerCase() === 'barcode')?.value
            : null;
        if (bc) fields.Barcode = String(bc);
        if (detail.community?.rating?.count >= 3 && detail.community?.rating?.average > 0) {
            const stars = Math.min(5, Math.max(1, Math.round(detail.community.rating.average)));
            fields.Rating = String(stars);
        }
        if (detail.notes && String(detail.notes).trim()) {
            fields.Notes = String(detail.notes).trim().slice(0, 600);
        }
    } else {
        if (hit.year) fields.Year = String(hit.year);
        if (hit.country) fields.ReleaseCountry = String(hit.country);
        if (Array.isArray(hit.genre) && hit.genre.length > 0) fields.Genre = hit.genre.join('; ');
        if (Array.isArray(hit.style) && hit.style.length > 0) fields.STYLE = hit.style.join('; ');
        if (Array.isArray(hit.label) && hit.label[0]) fields.Label = cleanDiscogsName(String(hit.label[0]));
        if (hit.catno && String(hit.catno).toLowerCase() !== 'none') fields.CatalogNumber = String(hit.catno);
        if (Array.isArray(hit.barcode) && hit.barcode[0]) fields.Barcode = String(hit.barcode[0]);
        if (Array.isArray(hit.format) && hit.format[0]) fields.OriginalMediaType = String(hit.format[0]);
    }

    return Object.keys(fields).length > 0 || imageUrl
        ? { name: 'Discogs', fields, imageUrl }
        : null;
}

async function queryPluginForAlbum(
    provider: MetadataProvider,
    albumName: string,
    artistName: string,
): Promise<PartialEntityResult | null> {
    try {
        if (typeof provider.enrichAlbum === 'function') {
            const res = await withTimeout(
                Promise.resolve(provider.enrichAlbum({ name: albumName, artist: artistName || null })),
                PLUGIN_ENRICH_TIMEOUT_MS,
            );
            if (res && typeof res === 'object') {
                const norm = normalizePluginEnrichFields(res);
                return Object.keys(norm.fields).length > 0 || norm.coverUrl
                    ? { name: provider.name || provider.id, fields: norm.fields, imageUrl: norm.coverUrl }
                    : null;
            }
            return null;
        }
        if (typeof provider.search !== 'function') return null;
        const query = `${artistName} ${albumName}`.trim();
        const sr = await withTimeout(
            Promise.resolve(provider.search(query, 'album', 1)),
            PLUGIN_ENRICH_TIMEOUT_MS,
        );
        const albums = sr?.albums ?? [];
        if (albums.length === 0) return null;
        const best =
            albums.find((a) => normalizeMatch(a.title || '') === normalizeMatch(albumName)) ?? albums[0];
        let detailed: any = best;
        if (typeof provider.getAlbum === 'function' && best.id) {
            try {
                const full = await withTimeout(
                    Promise.resolve(provider.getAlbum(best.id)),
                    PLUGIN_ENRICH_TIMEOUT_MS,
                );
                if (full) detailed = { ...best, ...full };
            } catch {}
        }
        const fields: Record<string, string> = {};
        if (detailed.artist) fields.AlbumArtist = String(detailed.artist);
        if (detailed.year) fields.Year = String(detailed.year);
        if (detailed.release_type) fields.MusicBrainzReleaseType = String(detailed.release_type);
        if (Array.isArray(detailed.genres) && detailed.genres.length > 0) {
            fields.Genre = detailed.genres.join('; ');
        }
        if (typeof detailed.track_count === 'number' && detailed.track_count > 0) {
            fields.TrackTotal = String(detailed.track_count);
        }
        if (detailed.label) fields.Label = String(detailed.label);
        const imageUrl =
            typeof detailed.cover_url === 'string' && detailed.cover_url.startsWith('http')
                ? detailed.cover_url
                : null;
        return Object.keys(fields).length > 0 || imageUrl
            ? { name: provider.name || provider.id, fields, imageUrl }
            : null;
    } catch {
        return null;
    }
}

export async function enrichAlbumWithProviders(
    album: Album,
    resolvedArtist: string,
    options: EnrichTrackOptions,
): Promise<MultiProviderEnrichment> {
    const albumName = (album.name || '').trim();
    const artistName = (resolvedArtist || album.artist || '').trim();
    if (!albumName) {
        return { found: false, providers_matched: [], fields: {}, cover_url: null };
    }

    const enabled = new Set(options.builtInProviders.map((p) => p.toLowerCase()));

    const mbTask: Promise<PartialEntityResult | null> = enabled.has('musicbrainz')
        ? getReleaseMbInfo(albumName, artistName)
              .then((rel) => {
                  if (!rel) return null;
                  const fields: Record<string, string> = {};
                  if (rel.year) fields.Year = rel.year;
                  if (rel.label) fields.Label = rel.label;
                  if (rel.country) fields.ReleaseCountry = rel.country;
                  if (rel.release_type) fields.MusicBrainzReleaseType = rel.release_type;
                  if (rel.mbid) fields.MusicBrainzReleaseId = rel.mbid;
                  return Object.keys(fields).length > 0
                      ? { name: 'MusicBrainz', fields, imageUrl: null }
                      : null;
              })
              .catch(() => null)
        : Promise.resolve(null);

    const deezerTask = enabled.has('deezer')
        ? fetchAlbumDeezer(albumName, artistName)
        : Promise.resolve(null);
    const itunesTask = enabled.has('itunes')
        ? fetchAlbumItunes(albumName, artistName)
        : Promise.resolve(null);
    const discogsTask = enabled.has('discogs')
        ? fetchAlbumDiscogs(albumName, artistName)
        : Promise.resolve(null);

    const pluginList = options.includePlugins
        ? (options.pluginProvidersOverride ?? globalProviders.getAllMetadataProviders()).filter(
              (p) => p.id.toLowerCase() !== 'musicbrainz',
          )
        : [];
    const pluginTasks = pluginList.map((p) => queryPluginForAlbum(p, albumName, artistName));

    const results = await Promise.all([mbTask, deezerTask, itunesTask, discogsTask, ...pluginTasks]);

    const fields: Record<string, EnrichedField> = {};
    const providersMatched: string[] = [];
    let coverUrl: string | null = null;

    for (const res of results) {
        if (!res) continue;
        if (!providersMatched.includes(res.name)) providersMatched.push(res.name);
        if (!coverUrl && res.imageUrl) coverUrl = res.imageUrl;
        for (const [k, v] of Object.entries(res.fields)) {
            if (!v || k in fields) continue;
            const srcLabel = k === 'Rating' && res.name === 'Discogs' ? 'Discogs (Community)' : res.name;
            fields[k] = { value: v, source: srcLabel };
        }
    }

    return {
        found: Object.keys(fields).length > 0 || coverUrl !== null,
        providers_matched: providersMatched,
        fields,
        cover_url: coverUrl,
    };
}

// ── Artist Multi-Provider Enricher ────────────────────────────────────────────

async function fetchArtistDeezer(artistName: string): Promise<PartialEntityResult | null> {
    const search = await proxyJson<{ data?: any[] }>(
        `https://api.deezer.com/search/artist?q=${encodeURIComponent(artistName)}&limit=5`,
    );
    const items = search?.data ?? [];
    if (items.length === 0) return null;
    const best =
        items.find((it) => normalizeMatch(it.name || '') === normalizeMatch(artistName)) ?? items[0];
    const fields: Record<string, string> = {};
    if (typeof best.nb_album === 'number' && best.nb_album > 0) {
        fields.KnownReleases = String(best.nb_album);
    }
    if (typeof best.nb_fan === 'number' && best.nb_fan > 0) {
        fields.Fans = best.nb_fan.toLocaleString();
    }
    const imageUrl = best.picture_xl || best.picture_big || null;
    return Object.keys(fields).length > 0 || imageUrl
        ? { name: 'Deezer', fields, imageUrl }
        : null;
}

async function fetchArtistItunes(artistName: string): Promise<PartialEntityResult | null> {
    const search = await proxyJson<{ results?: any[] }>(
        `https://itunes.apple.com/search?term=${encodeURIComponent(artistName)}&entity=musicArtist&limit=5`,
    );
    const items = search?.results ?? [];
    if (items.length === 0) return null;
    const best =
        items.find((it) => normalizeMatch(it.artistName || '') === normalizeMatch(artistName)) ??
        items[0];
    const fields: Record<string, string> = {};
    if (best.primaryGenreName) fields.Genre = String(best.primaryGenreName);
    if (best.artistLinkUrl) fields.ArtistUrl = String(best.artistLinkUrl);
    return Object.keys(fields).length > 0 ? { name: 'iTunes', fields, imageUrl: null } : null;
}

async function fetchArtistDiscogs(artistName: string): Promise<PartialEntityResult | null> {
    const search = await proxyJson<{ results?: any[] }>(
        `https://api.discogs.com/database/search?q=${encodeURIComponent(artistName)}&type=artist&per_page=5`,
    );
    const items = search?.results ?? [];
    if (items.length === 0) return null;
    const best =
        items.find(
            (it) => normalizeMatch(cleanDiscogsName(it.title || '')) === normalizeMatch(artistName),
        ) ?? items[0];
    if (!best?.id) return null;

    const detail = await proxyJson<any>(`https://api.discogs.com/artists/${best.id}`);
    const fields: Record<string, string> = {};
    const imageUrl =
        typeof best.cover_image === 'string' &&
        best.cover_image.startsWith('http') &&
        !best.cover_image.endsWith('spacer.gif')
            ? best.cover_image
            : null;

    if (detail) {
        if (detail.realname && String(detail.realname).trim()) {
            fields.RealName = String(detail.realname).trim();
        }
        if (detail.profile && String(detail.profile).trim()) {
            // Strip Discogs BBCode tags like [a=...] or [b]...[/b]
            const cleanBio = String(detail.profile)
                .replace(/\[[a-z]=([^\]]+)\]/gi, '$1')
                .replace(/\[\/?[a-z]+\]/gi, '')
                .trim();
            if (cleanBio) fields.Bio = cleanBio.slice(0, 900);
        }
        if (Array.isArray(detail.members) && detail.members.length > 0) {
            const members = detail.members
                .slice(0, 8)
                .map((m: any) => cleanDiscogsName(String(m?.name || '')))
                .filter(Boolean);
            if (members.length > 0) fields.Members = members.join('; ');
        }
        if (Array.isArray(detail.urls) && detail.urls.length > 0) {
            const url = detail.urls.find((u: any) => typeof u === 'string' && u.startsWith('http'));
            if (url) fields.Website = url;
        }
    }

    return Object.keys(fields).length > 0 || imageUrl
        ? { name: 'Discogs', fields, imageUrl }
        : null;
}

async function queryPluginForArtist(
    provider: MetadataProvider,
    artistName: string,
): Promise<PartialEntityResult | null> {
    try {
        if (typeof provider.enrichArtist === 'function') {
            const res = await withTimeout(
                Promise.resolve(provider.enrichArtist({ name: artistName })),
                PLUGIN_ENRICH_TIMEOUT_MS,
            );
            if (res && typeof res === 'object') {
                const fields: Record<string, string> = {};
                if (res.bio) fields.Bio = String(res.bio).trim();
                if (res.genres) {
                    const g = toStringValue(res.genres);
                    if (g) fields.Genre = g;
                }
                if (res.country) fields.ReleaseCountry = String(res.country).trim();
                if (res.active_years) fields.ActiveYears = String(res.active_years).trim();
                if (res.website) fields.Website = String(res.website).trim();
                if (res.tags && typeof res.tags === 'object') {
                    for (const [k, v] of Object.entries(res.tags)) {
                        const sv = toStringValue(v);
                        if (sv && !k.startsWith('_')) fields[k] = sv;
                    }
                }
                const imageUrl =
                    typeof res.avatar_url === 'string' && res.avatar_url.startsWith('http')
                        ? res.avatar_url
                        : null;
                return Object.keys(fields).length > 0 || imageUrl
                    ? { name: provider.name || provider.id, fields, imageUrl }
                    : null;
            }
            return null;
        }
        if (typeof provider.search !== 'function') return null;
        const sr = await withTimeout(
            Promise.resolve(provider.search(artistName, 'artist', 1)),
            PLUGIN_ENRICH_TIMEOUT_MS,
        );
        const artists = sr?.artists ?? [];
        if (artists.length === 0) return null;
        const best =
            artists.find((a) => normalizeMatch(a.name || '') === normalizeMatch(artistName)) ??
            artists[0];
        let detailed: any = best;
        if (typeof provider.getArtist === 'function' && best.id) {
            try {
                const full = await withTimeout(
                    Promise.resolve(provider.getArtist(best.id)),
                    PLUGIN_ENRICH_TIMEOUT_MS,
                );
                if (full) detailed = { ...best, ...full };
            } catch {}
        }
        const fields: Record<string, string> = {};
        if (detailed.bio) fields.Bio = String(detailed.bio).trim();
        if (Array.isArray(detailed.genres) && detailed.genres.length > 0) {
            fields.Genre = detailed.genres.join('; ');
        }
        if (detailed.country) fields.ReleaseCountry = String(detailed.country).trim();
        if (detailed.active_years) fields.ActiveYears = String(detailed.active_years).trim();
        if (detailed.disambiguation) fields.Disambiguation = String(detailed.disambiguation).trim();
        const imageUrl =
            typeof detailed.avatar_url === 'string' && detailed.avatar_url.startsWith('http')
                ? detailed.avatar_url
                : null;
        return Object.keys(fields).length > 0 || imageUrl
            ? { name: provider.name || provider.id, fields, imageUrl }
            : null;
    } catch {
        return null;
    }
}

export async function enrichArtistWithProviders(
    artistName: string,
    options: EnrichTrackOptions,
): Promise<MultiProviderEnrichment> {
    const cleanName = artistName.trim();
    if (!cleanName) {
        return { found: false, providers_matched: [], fields: {}, cover_url: null };
    }

    const enabled = new Set(options.builtInProviders.map((p) => p.toLowerCase()));

    const mbTask: Promise<PartialEntityResult | null> = enabled.has('musicbrainz')
        ? getArtistMusicBrainzInfo(cleanName)
              .then((info) => {
                  if (!info) return null;
                  const fields: Record<string, string> = {};
                  if (info.genres && info.genres.length > 0) fields.Genre = info.genres.join('; ');
                  if (info.bio) fields.Bio = info.bio;
                  if (info.disambiguation) fields.Disambiguation = info.disambiguation;
                  if (info.wikipedia_url) fields.WikipediaUrl = info.wikipedia_url;
                  if (info.mbid) fields.MusicBrainzArtistId = info.mbid;
                  return Object.keys(fields).length > 0
                      ? { name: 'MusicBrainz', fields, imageUrl: null }
                      : null;
              })
              .catch(() => null)
        : Promise.resolve(null);

    const deezerTask = enabled.has('deezer')
        ? fetchArtistDeezer(cleanName)
        : Promise.resolve(null);
    const itunesTask = enabled.has('itunes')
        ? fetchArtistItunes(cleanName)
        : Promise.resolve(null);
    const discogsTask = enabled.has('discogs')
        ? fetchArtistDiscogs(cleanName)
        : Promise.resolve(null);

    const pluginList = options.includePlugins
        ? (options.pluginProvidersOverride ?? globalProviders.getAllMetadataProviders()).filter(
              (p) => p.id.toLowerCase() !== 'musicbrainz',
          )
        : [];
    const pluginTasks = pluginList.map((p) => queryPluginForArtist(p, cleanName));

    const results = await Promise.all([mbTask, deezerTask, itunesTask, discogsTask, ...pluginTasks]);

    const fields: Record<string, EnrichedField> = {};
    const providersMatched: string[] = [];
    let avatarUrl: string | null = null;

    for (const res of results) {
        if (!res) continue;
        if (!providersMatched.includes(res.name)) providersMatched.push(res.name);
        if (!avatarUrl && res.imageUrl) avatarUrl = res.imageUrl;
        for (const [k, v] of Object.entries(res.fields)) {
            if (!v || k in fields) continue;
            fields[k] = { value: v, source: res.name };
        }
    }

    return {
        found: Object.keys(fields).length > 0 || avatarUrl !== null,
        providers_matched: providersMatched,
        fields,
        cover_url: avatarUrl,
    };
}
