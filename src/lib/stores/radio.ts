import { writable, get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';

export interface RadioStation {
    stationuuid: string;
    name: string;
    url: string;
    url_resolved: string;
    favicon: string;
    tags: string;
    country: string;
    countrycode: string;
    language: string;
    codec: string;
    bitrate: number;
    votes: number;
}

const FAVORITES_KEY = 'audion_radio_favorites_v1';
const MIRRORS = [
    'https://de1.api.radio-browser.info/json',
    'https://fi1.api.radio-browser.info/json',
    'https://at1.api.radio-browser.info/json',
];

function loadFavorites(): RadioStation[] {
    if (typeof window === 'undefined') return [];
    try {
        const raw = localStorage.getItem(FAVORITES_KEY);
        if (!raw) return [];
        const parsed = JSON.parse(raw);
        return Array.isArray(parsed) ? parsed : [];
    } catch {
        return [];
    }
}

function saveFavorites(list: RadioStation[]): void {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(FAVORITES_KEY, JSON.stringify(list));
    } catch {
        // ignore storage errors
    }
}

function createRadioFavoritesStore() {
    const store = writable<RadioStation[]>(loadFavorites());

    return {
        subscribe: store.subscribe,
        toggle(station: RadioStation): boolean {
            const cur = get(store);
            const exists = cur.some((s) => s.stationuuid === station.stationuuid);
            const next = exists
                ? cur.filter((s) => s.stationuuid !== station.stationuuid)
                : [station, ...cur];
            saveFavorites(next);
            store.set(next);
            return !exists;
        },
        isFavorite(uuid: string): boolean {
            return get(store).some((s) => s.stationuuid === uuid);
        },
    };
}

export const radioFavorites = createRadioFavoritesStore();

async function fetchRadioBrowser(path: string): Promise<RadioStation[]> {
    let lastError: unknown = null;
    for (const base of MIRRORS) {
        try {
            const res = await fetch(`${base}${path}`, {
                headers: { Accept: 'application/json' },
            });
            if (!res.ok) continue;
            const data = (await res.json()) as RadioStation[];
            if (Array.isArray(data)) {
                return data.filter((s) => Boolean(s.url_resolved || s.url));
            }
        } catch (err) {
            lastError = err;
        }
    }
    throw lastError instanceof Error ? lastError : new Error('Could not reach Radio Browser directory');
}

export async function fetchTopRadioStations(limit = 40): Promise<RadioStation[]> {
    return fetchRadioBrowser(`/stations/topvote/${limit}?hidebroken=true`);
}

export async function searchRadioStations(params: {
    name?: string;
    tag?: string;
    country?: string;
    limit?: number;
}): Promise<RadioStation[]> {
    const qs = new URLSearchParams();
    if (params.name?.trim()) qs.set('name', params.name.trim());
    if (params.tag?.trim()) qs.set('tag', params.tag.trim());
    if (params.country?.trim()) qs.set('country', params.country.trim());
    qs.set('hidebroken', 'true');
    qs.set('order', 'votes');
    qs.set('reverse', 'true');
    qs.set('limit', String(params.limit ?? 40));
    return fetchRadioBrowser(`/stations/search?${qs.toString()}`);
}

export function radioStationToTrack(station: RadioStation): Track {
    const streamUrl = station.url_resolved || station.url;
    let hash = 0;
    const key = `radio:${station.stationuuid || streamUrl}`;
    for (let i = 0; i < key.length; i++) {
        hash = ((hash << 5) - hash) + key.charCodeAt(i);
        hash |= 0;
    }
    const id = Math.abs(hash) || Date.now();
    const metaParts = [station.country, station.codec, station.bitrate ? `${station.bitrate} kbps` : ''].filter(Boolean);

    return {
        id,
        path: streamUrl,
        title: station.name || 'Internet Radio',
        artist: metaParts.join(' · ') || 'Live Radio',
        album: station.tags ? station.tags.split(',').slice(0, 3).join(', ') : 'Internet Radio',
        track_number: null,
        duration: 0,
        album_id: null,
        format: station.codec || 'STREAM',
        bitrate: station.bitrate || null,
        cover_url: station.favicon || null,
        source_type: 'url',
        external_id: `radio:${station.stationuuid}`,
        genre: station.tags?.split(',')[0]?.trim() || 'Radio',
    };
}

export interface RadioCompatibility {
    compatible: boolean;
    isInsecureHttp: boolean;
    isUnsupportedIosCodec: boolean;
    reason?: string;
}

export function isHttpsPage(): boolean {
    return typeof window !== 'undefined' && window.location?.protocol === 'https:';
}

export function isIOSRadioClient(): boolean {
    if (typeof navigator === 'undefined') return false;
    const ua = navigator.userAgent || '';
    return /iPhone|iPad|iPod/i.test(ua) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1);
}

export function getRadioStationCompatibility(
    station: RadioStation,
    opts?: { httpsPage?: boolean; isIOS?: boolean },
): RadioCompatibility {
    const httpsPage = opts?.httpsPage ?? isHttpsPage();
    const isIOS = opts?.isIOS ?? isIOSRadioClient();
    const streamUrl = (station.url_resolved || station.url || '').trim().toLowerCase();
    const codec = (station.codec || '').trim();

    const isInsecureHttp = httpsPage && streamUrl.startsWith('http://');
    const isUnsupportedIosCodec = isIOS && /\b(ogg|opus|flac|vorbis)\b/i.test(codec);

    if (isInsecureHttp) {
        return {
            compatible: false,
            isInsecureHttp,
            isUnsupportedIosCodec,
            reason: 'Unencrypted HTTP stream may be blocked on HTTPS pages.',
        };
    }
    if (isUnsupportedIosCodec) {
        return {
            compatible: false,
            isInsecureHttp,
            isUnsupportedIosCodec,
            reason: `${codec.toUpperCase()} streams may not decode natively on iOS.`,
        };
    }
    return {
        compatible: true,
        isInsecureHttp: false,
        isUnsupportedIosCodec: false,
    };
}

export function sortStationsByCompatibility(
    stations: RadioStation[],
    opts?: { httpsPage?: boolean; isIOS?: boolean },
): RadioStation[] {
    return [...stations].sort((a, b) => {
        const ca = getRadioStationCompatibility(a, opts).compatible ? 0 : 1;
        const cb = getRadioStationCompatibility(b, opts).compatible ? 0 : 1;
        return ca - cb;
    });
}
