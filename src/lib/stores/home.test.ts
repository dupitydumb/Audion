import { describe, it, expect, vi, beforeEach } from "vitest";
import type { Album, AlbumWithCount, Track } from "$lib/api/tauri";
import type { ChartData } from "$lib/api/audion-api";

vi.mock("$lib/api/audion-api", () => ({
    fetchAllLatestCharts: vi.fn(),
}));

import { fetchAllLatestCharts } from "$lib/api/audion-api";
import {
    getCachedCharts,
    clearChartsCache,
    getHomeGreetingKey,
    formatListeningTime,
    selectQuickPlayAlbums,
    dedupeRecentlyAddedAlbums,
    selectSpotlightAlbum,
    selectPickUpNextTracks,
    getPrimaryFormatLabel,
    formatAlbumMeta,
} from "./home";

const makeTrack = (id: number, albumId: number | null = 1, format: string | null = "flac"): Track => ({
    id,
    path: `/music/${id}.${format || "mp3"}`,
    title: `Track ${id}`,
    artist: `Artist ${id}`,
    album: albumId ? `Album ${albumId}` : null,
    track_number: id,
    duration: 180,
    album_id: albumId,
    format,
    bitrate: null,
});

const makeAlbum = (id: number, name = `Album ${id}`): Album => ({
    id,
    name,
    artist: `Artist ${id}`,
    art_data: null,
});

describe("home helpers", () => {
    beforeEach(() => {
        clearChartsCache();
        vi.clearAllMocks();
    });

    it("resolves greeting key from hour", () => {
        expect(getHomeGreetingKey(new Date("2026-01-01T08:00:00"))).toBe("goodMorning");
        expect(getHomeGreetingKey(new Date("2026-01-01T14:30:00"))).toBe("goodAfternoon");
        expect(getHomeGreetingKey(new Date("2026-01-01T21:00:00"))).toBe("goodEvening");
    });

    it("formats listening duration cleanly", () => {
        expect(formatListeningTime(0)).toBe("0m");
        expect(formatListeningTime(-10)).toBe("0m");
        expect(formatListeningTime(45 * 60)).toBe("45m");
        expect(formatListeningTime(120 * 60)).toBe("2h");
        expect(formatListeningTime(135 * 60)).toBe("2h 15m");
    });

    it("selects unique quick play albums prioritizing topAlbums", () => {
        const top: AlbumWithCount[] = [
            { album: makeAlbum(10), play_count: 8 },
            { album: makeAlbum(20), play_count: 5 },
        ];
        const library = [makeAlbum(1), makeAlbum(10), makeAlbum(2), makeAlbum(3), makeAlbum(4), makeAlbum(5)];
        const result = selectQuickPlayAlbums(top, library, 6);
        expect(result.map((a) => a.id)).toEqual([10, 20, 1, 2, 3, 4]);
    });

    it("deduplicates recently added albums against quick play when extras exist", () => {
        const qp = [makeAlbum(1), makeAlbum(2)];
        const added = [makeAlbum(1), makeAlbum(2), makeAlbum(3), makeAlbum(4)];
        expect(dedupeRecentlyAddedAlbums(added, qp).map((a) => a.id)).toEqual([3, 4]);

        const onlyQp = [makeAlbum(1), makeAlbum(2)];
        expect(dedupeRecentlyAddedAlbums(onlyQp, qp).map((a) => a.id)).toEqual([1, 2]);
    });

    it("caches chart requests across mounts and supports forced refresh", async () => {
        const sampleCharts: ChartData[] = [
            { type: "top", displayName: "Global Top", items: [] },
        ];
        vi.mocked(fetchAllLatestCharts).mockResolvedValue(sampleCharts);

        const [first, second] = await Promise.all([getCachedCharts(), getCachedCharts()]);
        expect(first).toEqual(sampleCharts);
        expect(second).toEqual(sampleCharts);
        expect(fetchAllLatestCharts).toHaveBeenCalledTimes(1);

        const cached = await getCachedCharts();
        expect(cached).toEqual(sampleCharts);
        expect(fetchAllLatestCharts).toHaveBeenCalledTimes(1);

        await getCachedCharts(true);
        expect(fetchAllLatestCharts).toHaveBeenCalledTimes(2);
    });

    it("selects spotlight album in priority order", () => {
        const library = [makeAlbum(1), makeAlbum(2), makeAlbum(3)];
        const top: AlbumWithCount[] = [{ album: makeAlbum(2), play_count: 10 }];
        const contexts = [{ type: "album" as const, id: 3, name: "Album 3", playedAt: 100 }];

        expect(
            selectSpotlightAlbum({ currentAlbumId: 1, recentPlayContexts: contexts, topAlbums: top, libraryAlbums: library })
        ).toEqual({ album: library[0], reason: "nowPlaying" });

        expect(
            selectSpotlightAlbum({ currentAlbumId: null, recentPlayContexts: contexts, topAlbums: top, libraryAlbums: library })
        ).toEqual({ album: library[2], reason: "recentlyPlayed" });

        expect(
            selectSpotlightAlbum({ currentAlbumId: null, recentPlayContexts: [], topAlbums: top, libraryAlbums: library })
        ).toEqual({ album: top[0].album, reason: "featured" });

        expect(
            selectSpotlightAlbum({ currentAlbumId: null, recentPlayContexts: [], topAlbums: [], libraryAlbums: library })
        ).toEqual({ album: library[0], reason: "featured" });

        expect(
            selectSpotlightAlbum({ currentAlbumId: null, recentPlayContexts: [], topAlbums: [], libraryAlbums: [] })
        ).toBeNull();
    });

    it("deduplicates pick-up-next tracks and excludes spotlight album", () => {
        const recent = [makeTrack(1, 9), makeTrack(2, 1), makeTrack(3, 2)];
        const cont = [makeTrack(3, 2), makeTrack(4, 3), makeTrack(5, 4), makeTrack(6, 5)];
        const result = selectPickUpNextTracks(recent, cont, 9, 4);
        expect(result.map((t) => t.id)).toEqual([2, 3, 4, 5]);
    });

    it("extracts dominant format label and omits missing album metadata", () => {
        expect(getPrimaryFormatLabel([makeTrack(1, 1, ".flac"), makeTrack(2, 1, "flac"), makeTrack(3, 1, "mp3")])).toBe("FLAC");
        expect(getPrimaryFormatLabel([makeTrack(1, 1, null)])).toBeNull();
        expect(formatAlbumMeta({ trackCount: 12, totalDurationSec: 2640, format: "flac" })).toBe("12 tracks · 44m · FLAC");
        expect(formatAlbumMeta({ trackCount: 0, totalDurationSec: null, format: null })).toBe("");
    });
});
