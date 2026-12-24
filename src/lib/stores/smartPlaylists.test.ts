import { describe, it, expect, beforeEach, vi } from 'vitest';
import { get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';

function makeLocalStorage() {
    const data = new Map<string, string>();
    return {
        get length() { return data.size; },
        key(i: number) { return Array.from(data.keys())[i] ?? null; },
        getItem(k: string) { return data.has(k) ? data.get(k)! : null; },
        setItem(k: string, v: string) { data.set(k, String(v)); },
        removeItem(k: string) { data.delete(k); },
        clear() { data.clear(); },
    };
}

function makeTrack(overrides: Partial<Track> & { id: number; path: string }): Track {
    return {
        title: `Track ${overrides.id}`,
        artist: 'Default Artist',
        album: 'Default Album',
        track_number: 1,
        duration: 210,
        album_id: 1,
        format: 'mp3',
        bitrate: 320,
        source_type: 'local',
        genre: 'Electronic',
        date_added: '2026-01-01T00:00:00Z',
        metadata_json: JSON.stringify({ year: 2024 }),
        ...overrides,
    };
}

describe('smartPlaylists store & rule evaluation (Wave 1)', () => {
    beforeEach(() => {
        vi.resetModules();
        const ls = makeLocalStorage();
        vi.stubGlobal('window', { localStorage: ls });
        vi.stubGlobal('localStorage', ls);
    });

    it('extracts track years from numeric, string, and ISO dates and handles malformed JSON', async () => {
        const { extractTrackYear } = await import('./smartPlaylists');

        expect(extractTrackYear(makeTrack({ id: 1, path: '/a.flac', metadata_json: JSON.stringify({ year: 1997 }) }))).toBe(1997);
        expect(extractTrackYear(makeTrack({ id: 2, path: '/b.flac', metadata_json: JSON.stringify({ date: '2022-05-14' }) }))).toBe(2022);
        expect(extractTrackYear(makeTrack({ id: 3, path: '/c.flac', metadata_json: JSON.stringify({ originaldate: 'Recorded 1979' }) }))).toBe(1979);
        expect(extractTrackYear(makeTrack({ id: 4, path: '/d.flac', metadata_json: '{bad-json' }))).toBeNull();
        expect(extractTrackYear(makeTrack({ id: 5, path: '/e.flac', metadata_json: null }))).toBeNull();
    });

    it('detects lossless tracks from format or file extension', async () => {
        const { isTrackLossless } = await import('./smartPlaylists');

        expect(isTrackLossless(makeTrack({ id: 1, path: '/a.bin', format: 'FLAC' }))).toBe(true);
        expect(isTrackLossless(makeTrack({ id: 2, path: '/b.wav', format: null }))).toBe(true);
        expect(isTrackLossless(makeTrack({ id: 3, path: '/c.alac', format: '' }))).toBe(true);
        expect(isTrackLossless(makeTrack({ id: 4, path: '/d.mp3', format: 'mp3' }))).toBe(false);
        expect(isTrackLossless(makeTrack({ id: 5, path: '/e.opus', format: 'opus' }))).toBe(false);
    });

    it('evaluates text, numeric, boolean rules with matchMode all/any, sorting, and limit', async () => {
        const { evaluateSmartPlaylist, BUILTIN_SMART_PLAYLISTS } = await import('./smartPlaylists');

        const library: Track[] = [
            makeTrack({ id: 1, path: '/Music/Jazz/a.flac', title: 'Blue', artist: 'Miles', genre: 'Jazz', format: 'flac', duration: 720, bitrate: 1050, date_added: '2026-03-01', metadata_json: JSON.stringify({ year: 1959 }) }),
            makeTrack({ id: 2, path: '/Music/Rock/b.mp3', title: 'Alpha', artist: 'Zeppelin', genre: 'Rock', format: 'mp3', duration: 150, bitrate: 320, date_added: '2026-04-01', metadata_json: JSON.stringify({ year: 1971 }) }),
            makeTrack({ id: 3, path: '/Music/Jazz/c.wav', title: 'Gamma', artist: 'Coltrane', genre: 'Jazz', format: 'wav', duration: 90, bitrate: 1411, date_added: '2026-02-01', metadata_json: JSON.stringify({ year: 1965 }) }),
            makeTrack({ id: 4, path: '/Music/Ambient/d.opus', title: 'Delta', artist: 'Eno', genre: 'Ambient', format: 'opus', duration: 900, bitrate: 160, date_added: '2026-05-01', metadata_json: JSON.stringify({ year: 1978 }) }),
        ];
        const liked = new Set([1, 2]);

        // Built-in: Liked Lossless -> only track 1
        const likedLossless = BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-liked-lossless')!;
        expect(evaluateSmartPlaylist(likedLossless, library, liked).map((t) => t.id)).toEqual([1]);

        // Built-in: Long Tracks (>= 600s) sorted desc by duration -> [4, 1]
        const longMixes = BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-long-mixes')!;
        expect(evaluateSmartPlaylist(longMixes, library, liked).map((t) => t.id)).toEqual([4, 1]);

        // Built-in: Quick Hits (> 30s and <= 180s) sorted asc by title -> [2 (Alpha), 3 (Gamma)]
        const quickHits = BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-quick-hits')!;
        expect(evaluateSmartPlaylist(quickHits, library, liked).map((t) => t.id)).toEqual([2, 3]);

        // Custom OR rule: genre equals Ambient OR year < 1960, sorted by year asc, limit 1
        const customOr = {
            id: 'sp_test',
            name: 'Custom OR',
            matchMode: 'any' as const,
            rules: [
                { id: 'r1', field: 'genre' as const, operator: 'equals' as const, value: 'ambient' },
                { id: 'r2', field: 'year' as const, operator: 'lt' as const, value: '1960' },
            ],
            sortBy: 'year' as const,
            sortDir: 'asc' as const,
            limit: 1,
            createdAt: 0,
            updatedAt: 0,
        };
        expect(evaluateSmartPlaylist(customOr, library, liked).map((t) => t.id)).toEqual([1]);

        // Custom AND rule: path contains /Jazz/ AND not_contains Coltrane
        const customAnd = {
            ...customOr,
            matchMode: 'all' as const,
            limit: null,
            rules: [
                { id: 'r1', field: 'path' as const, operator: 'contains' as const, value: '/jazz/' },
                { id: 'r2', field: 'artist' as const, operator: 'not_contains' as const, value: 'coltrane' },
            ],
        };
        expect(evaluateSmartPlaylist(customAnd, library, liked).map((t) => t.id)).toEqual([1]);
    });

    it('creates, updates, removes, exports, imports, and persists custom smart playlists while protecting builtins', async () => {
        const { smartPlaylists, BUILTIN_SMART_PLAYLISTS } = await import('./smartPlaylists');

        const created = smartPlaylists.create({
            name: 'High Bitrate Jazz',
            matchMode: 'all',
            rules: [
                { id: 'r1', field: 'genre', operator: 'contains', value: 'jazz' },
                { id: 'r2', field: 'bitrate', operator: 'gte', value: '500' },
            ],
            sortBy: 'title',
            sortDir: 'asc',
            limit: 25,
        });

        expect(smartPlaylists.getById(created.id)?.name).toBe('High Bitrate Jazz');
        expect(smartPlaylists.exportCustom()).toHaveLength(1);

        smartPlaylists.update(created.id, { name: 'HD Jazz' });
        expect(smartPlaylists.getById(created.id)?.name).toBe('HD Jazz');

        // Builtin cannot be deleted or mutated
        const builtinId = BUILTIN_SMART_PLAYLISTS[0].id;
        smartPlaylists.update(builtinId, { name: 'Hacked' });
        smartPlaylists.remove(builtinId);
        expect(smartPlaylists.getById(builtinId)?.name).toBe(BUILTIN_SMART_PLAYLISTS[0].name);

        // Export -> clear -> import round-trip
        const exported = smartPlaylists.exportCustom();
        smartPlaylists.remove(created.id);
        expect(smartPlaylists.exportCustom()).toHaveLength(0);

        const importedCount = smartPlaylists.importCustom(exported, false);
        expect(importedCount).toBe(1);
        expect(get(smartPlaylists).some((p) => p.name === 'HD Jazz')).toBe(true);
    });

    it('countSmartPlaylist matches evaluateSmartPlaylist length without sorting and respects limit', async () => {
        const { evaluateSmartPlaylist, countSmartPlaylist } = await import('./smartPlaylists');
        const tracks = [
            makeTrack({ id: 1, path: '/music/1.flac', format: 'FLAC', duration: 200, metadata_json: '{"year": 2022}' }),
            makeTrack({ id: 2, path: '/music/2.mp3', format: 'MP3', duration: 150, metadata_json: '{"year": 2020}' }),
            makeTrack({ id: 3, path: '/music/3.wav', format: 'WAV', duration: 300, metadata_json: '{"year": 2023}' }),
            makeTrack({ id: 4, path: '/music/4.flac', format: 'FLAC', duration: 240, metadata_json: '{"year": 2024}' }),
        ];
        const rulePlaylist = {
            id: 'test-count',
            name: 'Lossless Cap 2',
            matchMode: 'all' as const,
            rules: [{ id: 'rule-1', field: 'lossless' as const, operator: 'is_true' as const, value: '' }],
            sortBy: 'year' as const,
            sortDir: 'desc' as const,
            limit: 2,
            createdAt: 0,
            updatedAt: 0,
        };
        const liked = new Set<number>([1, 3]);
        expect(countSmartPlaylist(rulePlaylist, tracks, liked)).toBe(2);
        expect(countSmartPlaylist(rulePlaylist, tracks, liked)).toBe(
            evaluateSmartPlaylist(rulePlaylist, tracks, liked).length,
        );
    });

    it('handles mixed local + Subsonic/plugin streams: unknown bitrate/duration, URI format, metadata_json genre/year, and offline_ready/is_local', async () => {
        const {
            evaluateSmartPlaylist,
            getTrackFormatNormalized,
            isTrackLocal,
            isTrackOfflineReady,
            BUILTIN_SMART_PLAYLISTS,
        } = await import('./smartPlaylists');

        const localTrack = makeTrack({
            id: 1,
            path: '/Music/Synthwave/song.flac',
            source_type: 'local',
            format: 'flac',
            bitrate: 1000,
            duration: 240,
            genre: null,
            metadata_json: JSON.stringify({ Genre: 'Synthwave', Year: '2019' }),
        });
        const subsonicUncached = makeTrack({
            id: 2,
            path: 'https://navidrome.local/rest/stream.view?id=99&u=alice',
            source_type: 'subsonic',
            format: null,
            bitrate: null,
            duration: null,
            genre: 'Indie Rock',
            metadata_json: JSON.stringify({ RecordingDate: '2021-07-01' }),
        });
        const pluginDownloaded = makeTrack({
            id: 3,
            path: 'youtube-music://vid123',
            local_src: '/Music/Downloads/vid123.m4a',
            source_type: 'youtube-music',
            format: null,
            bitrate: 256,
            duration: 195,
            genre: null,
            metadata_json: JSON.stringify({ Genre: 'Electronic' }),
        });

        const mixed = [localTrack, subsonicUncached, pluginDownloaded];
        const liked = new Set<number>();

        // SP-02: format normalization never leaks query string garbage from URLs
        expect(getTrackFormatNormalized(subsonicUncached)).toBe('stream');
        expect(getTrackFormatNormalized(pluginDownloaded)).toBe('m4a');

        // SP-01: unknown/null bitrate & duration must NOT falsely match `< 320`
        const lowBitrate = {
            id: 'sp_low_br',
            name: 'Low Bitrate',
            matchMode: 'all' as const,
            rules: [{ id: 'r1', field: 'bitrate' as const, operator: 'lt' as const, value: '320' }],
            sortBy: 'bitrate' as const,
            sortDir: 'asc' as const,
            limit: null,
            createdAt: 0,
            updatedAt: 0,
        };
        expect(evaluateSmartPlaylist(lowBitrate, mixed, liked).map((t) => t.id)).toEqual([3]);

        // SP-06: genre rule reads metadata_json when top-level genre is null
        const synthPlaylist = {
            ...lowBitrate,
            rules: [{ id: 'r1', field: 'genre' as const, operator: 'contains' as const, value: 'synthwave' }],
        };
        expect(evaluateSmartPlaylist(synthPlaylist, mixed, liked).map((t) => t.id)).toEqual([1]);

        // SP-03 & SP-07: offline_ready and is_local rules + built-in presets
        expect(isTrackLocal(localTrack)).toBe(true);
        expect(isTrackLocal(pluginDownloaded)).toBe(false);
        expect(isTrackOfflineReady(localTrack)).toBe(true);
        expect(isTrackOfflineReady(pluginDownloaded)).toBe(true);
        expect(isTrackOfflineReady(subsonicUncached)).toBe(false);

        const offlineBuiltin = BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-offline-ready')!;
        expect(evaluateSmartPlaylist(offlineBuiltin, mixed, liked).map((t) => t.id).sort()).toEqual([1, 3]);

        const streamingBuiltin = BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-streaming-cloud')!;
        expect(evaluateSmartPlaylist(streamingBuiltin, mixed, liked).map((t) => t.id).sort()).toEqual([2, 3]);

        // SP-10: random sort + limit returns bounded subset without crashing
        const randomPl = {
            ...lowBitrate,
            rules: [],
            sortBy: 'random' as const,
            limit: 2,
        };
        expect(evaluateSmartPlaylist(randomPl, mixed, liked)).toHaveLength(2);
    });

    it('sanitizes malformed rules and fields in importCustom (SP-11)', async () => {
        const { smartPlaylists } = await import('./smartPlaylists');

        const imported = smartPlaylists.importCustom([
            {
                id: 'builtin-hacked',
                name: '  Valid Imported  ',
                matchMode: 'any',
                rules: [
                    { id: 'r1', field: 'genre', operator: 'contains', value: 'jazz' },
                    // Malformed field & operator should be stripped
                    { id: 'r2', field: 'nonexistent_field' as any, operator: 'contains', value: 'x' },
                    { id: 'r3', field: 'artist', operator: 'invalid_op' as any, value: 'y' },
                ],
                sortBy: 'bogus_sort' as any,
                sortDir: 'desc',
                limit: -5,
                createdAt: 100,
                updatedAt: 200,
            },
            // Blank name should be rejected
            {
                id: 'bad',
                name: '   ',
                matchMode: 'all',
                rules: [],
                sortBy: 'title',
                sortDir: 'asc',
                createdAt: 0,
                updatedAt: 0,
            },
        ], true);

        expect(imported).toBe(1);
        const custom = smartPlaylists.exportCustom();
        expect(custom).toHaveLength(1);
        expect(custom[0].id.startsWith('builtin-')).toBe(false);
        expect(custom[0].name).toBe('Valid Imported');
        expect(custom[0].rules).toHaveLength(1);
        expect(custom[0].sortBy).toBe('title');
        expect(custom[0].limit).toBeNull();
    });
});
