import { describe, it, expect, beforeEach, vi } from 'vitest';
import { get } from 'svelte/store';
import type { Track } from '$lib/api/tauri';
import type { SmartPlaylistSignal } from './smartPlaylists';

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

describe('smartPlaylists engine expansion (v2)', () => {
    beforeEach(() => {
        vi.resetModules();
        const ls = makeLocalStorage();
        vi.stubGlobal('window', { localStorage: ls });
        vi.stubGlobal('localStorage', ls);
    });

    it('supports starts_with, ends_with, is_empty, is_not_empty, between, and safe matches_regex operators', async () => {
        const { evaluateSmartPlaylist } = await import('./smartPlaylists');

        const library: Track[] = [
            makeTrack({ id: 1, path: '/a.flac', title: 'Midnight Express', genre: 'Synthwave', metadata_json: JSON.stringify({ year: 1994, bpm: 128 }) }),
            makeTrack({ id: 2, path: '/b.flac', title: 'Morning Rain', genre: '', metadata_json: JSON.stringify({ year: 2005, bpm: 92 }) }),
            makeTrack({ id: 3, path: '/c.flac', title: 'Midway Blues', genre: 'Blues Rock', metadata_json: JSON.stringify({ year: 1999, bpm: 110 }) }),
            makeTrack({ id: 4, path: '/d.flac', title: 'Starlight', genre: null, metadata_json: JSON.stringify({ year: 1988, bpm: 145 }) }),
        ];
        const base = {
            id: 'op_test',
            name: 'Op Test',
            matchMode: 'all' as const,
            sortBy: 'title' as const,
            sortDir: 'asc' as const,
            createdAt: 0,
            updatedAt: 0,
        };
        const liked = new Set<number>();

        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'title', operator: 'starts_with', value: 'mid' }] }, library, liked).map((t) => t.id)).toEqual([1, 3]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'title', operator: 'ends_with', value: 'rain' }] }, library, liked).map((t) => t.id)).toEqual([2]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'genre', operator: 'is_empty', value: '' }] }, library, liked).map((t) => t.id)).toEqual([2, 4]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'genre', operator: 'is_not_empty', value: '' }] }, library, liked).map((t) => t.id)).toEqual([1, 3]);

        // between with value/value2 and comma fallback
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'year', operator: 'between', value: '1990', value2: '1999' }] }, library, liked).map((t) => t.id)).toEqual([1, 3]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'bpm', operator: 'between', value: '100,135' }] }, library, liked).map((t) => t.id)).toEqual([1, 3]);

        // matches_regex valid, invalid, and > 128 chars safety guard
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'title', operator: 'matches_regex', value: '^mid.*(express|blues)$' }] }, library, liked).map((t) => t.id)).toEqual([1, 3]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'title', operator: 'matches_regex', value: '[invalid(' }] }, library, liked)).toEqual([]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'title', operator: 'matches_regex', value: 'a'.repeat(129) }] }, library, liked)).toEqual([]);
    });

    it('supports date operators (within_days, older_than_days, before, after) on date_added', async () => {
        const { evaluateSmartPlaylist } = await import('./smartPlaylists');
        const nowMs = Date.parse('2026-06-01T00:00:00Z');
        const library: Track[] = [
            makeTrack({ id: 1, path: '/1.mp3', date_added: '2026-05-25T00:00:00Z' }), // 7d ago
            makeTrack({ id: 2, path: '/2.mp3', date_added: '2026-04-15T00:00:00Z' }), // 47d ago
            makeTrack({ id: 3, path: '/3.mp3', date_added: '2025-12-01T00:00:00Z' }), // 182d ago
            makeTrack({ id: 4, path: '/4.mp3', date_added: null }),
        ];
        const base = {
            id: 'date_test',
            name: 'Date Test',
            matchMode: 'all' as const,
            sortBy: 'title' as const,
            sortDir: 'asc' as const,
            createdAt: 0,
            updatedAt: 0,
        };
        const liked = new Set<number>();

        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'date_added', operator: 'within_days', value: '30' }] }, library, liked, { nowMs }).map((t) => t.id)).toEqual([1]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'date_added', operator: 'older_than_days', value: '60' }] }, library, liked, { nowMs }).map((t) => t.id)).toEqual([3]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'date_added', operator: 'after', value: '2026-04-01T00:00:00Z' }] }, library, liked, { nowMs }).map((t) => t.id)).toEqual([1, 2]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'date_added', operator: 'before', value: '2026-01-01T00:00:00Z' }] }, library, liked, { nowMs }).map((t) => t.id)).toEqual([3]);
    });

    it('matches metadata_json tags, has_cover, track/disc numbers, and multi-artist arrays', async () => {
        const { evaluateSmartPlaylist } = await import('./smartPlaylists');

        const library: Track[] = [
            makeTrack({
                id: 1,
                path: '/1.flac',
                artist: 'Dua Lipa & Drake',
                artists: ['Dua Lipa', 'Drake'],
                track_number: 2,
                disc_number: 1,
                track_cover_path: '/covers/1.jpg',
                metadata_json: JSON.stringify({ TBPM: 120, Composer: 'Max Martin', InitialKey: 'Am', Mood: 'Energetic', Comment: 'Live mix', Rating: 5 }),
            }),
            makeTrack({
                id: 2,
                path: '/2.flac',
                artist: 'Miles Davis',
                artists: ['Miles Davis'],
                track_number: 5,
                disc_number: 2,
                track_cover_path: null,
                cover_url: null,
                metadata_json: JSON.stringify({ bpm: '84', composer: 'Bill Evans', key: 'Dm', mood: 'Chill', comment: 'Studio', rating: 3 }),
            }),
        ];
        const base = {
            id: 'tag_test',
            name: 'Tag Test',
            matchMode: 'all' as const,
            sortBy: 'title' as const,
            sortDir: 'asc' as const,
            createdAt: 0,
            updatedAt: 0,
        };
        const liked = new Set<number>();

        // Multi-artist exact match via artists[]
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'artist', operator: 'equals', value: 'drake' }] }, library, liked).map((t) => t.id)).toEqual([1]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'artist', operator: 'not_equals', value: 'drake' }] }, library, liked).map((t) => t.id)).toEqual([2]);

        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'has_cover', operator: 'is_true', value: '' }] }, library, liked).map((t) => t.id)).toEqual([1]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'disc_number', operator: 'equals', value: '2' }] }, library, liked).map((t) => t.id)).toEqual([2]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'track_number', operator: 'lte', value: '2' }] }, library, liked).map((t) => t.id)).toEqual([1]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'bpm', operator: 'gte', value: '100' }] }, library, liked).map((t) => t.id)).toEqual([1]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'composer', operator: 'contains', value: 'evans' }] }, library, liked).map((t) => t.id)).toEqual([2]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'key', operator: 'equals', value: 'am' }] }, library, liked).map((t) => t.id)).toEqual([1]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'mood', operator: 'contains', value: 'chill' }] }, library, liked).map((t) => t.id)).toEqual([2]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'comment', operator: 'contains', value: 'live' }] }, library, liked).map((t) => t.id)).toEqual([1]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'rating', operator: 'gte', value: '4' }] }, library, liked).map((t) => t.id)).toEqual([1]);
    });

    it('evaluates nested rule groups (all/any/none) and migrates v1 playlists cleanly', async () => {
        const { evaluateSmartPlaylist, migrateSmartPlaylistToV2, smartPlaylists } = await import('./smartPlaylists');

        const library: Track[] = [
            makeTrack({ id: 1, path: '/1.flac', genre: 'Jazz', format: 'flac', title: 'Live at Montreux' }),
            makeTrack({ id: 2, path: '/2.flac', genre: 'Ambient', format: 'flac', title: 'Quiet Night' }),
            makeTrack({ id: 3, path: '/3.mp3', genre: 'Jazz', format: 'mp3', title: 'Blue Train' }),
            makeTrack({ id: 4, path: '/4.flac', genre: 'Rock', format: 'flac', title: 'Highway' }),
        ];
        const liked = new Set<number>();

        // (Jazz OR Ambient) AND (NOT title contains 'Live')
        const nested = {
            id: 'grp_test',
            name: 'Nested',
            matchMode: 'all' as const,
            rules: [],
            group: {
                id: 'root',
                match: 'all' as const,
                rules: [
                    {
                        id: 'g1',
                        match: 'any' as const,
                        rules: [
                            { id: 'r1', field: 'genre' as const, operator: 'equals' as const, value: 'jazz' },
                            { id: 'r2', field: 'genre' as const, operator: 'equals' as const, value: 'ambient' },
                        ],
                    },
                    {
                        id: 'g2',
                        match: 'none' as const,
                        rules: [
                            { id: 'r3', field: 'title' as const, operator: 'contains' as const, value: 'live' },
                        ],
                    },
                ],
            },
            sortBy: 'title' as const,
            sortDir: 'asc' as const,
            createdAt: 0,
            updatedAt: 0,
        };
        expect(evaluateSmartPlaylist(nested, library, liked).map((t) => t.id)).toEqual([3, 2]);

        // v1 -> v2 migration preserves flat fields and creates matching group
        const v1 = {
            id: 'v1_pl',
            name: 'V1',
            matchMode: 'any' as const,
            rules: [{ id: 'r1', field: 'genre' as const, operator: 'equals' as const, value: 'rock' }],
            sortBy: 'title' as const,
            sortDir: 'asc' as const,
            createdAt: 0,
            updatedAt: 0,
        };
        const v2 = migrateSmartPlaylistToV2(v1);
        expect(v2.group?.match).toBe('any');
        expect(v2.group?.rules).toHaveLength(1);
        expect(v2.rules).toHaveLength(1);
        expect(v2.limitUnit).toBe('tracks');
        expect(v2.shuffleMode).toBe('uniform');
        expect(evaluateSmartPlaylist(v2, library, liked).map((t) => t.id)).toEqual([4]);

        // Round-trip nested group through importCustom
        const count = smartPlaylists.importCustom([nested], true);
        expect(count).toBe(1);
        const restored = smartPlaylists.exportCustom()[0];
        expect(restored.group?.rules).toHaveLength(2);
    });

    it('supports backend signal fields, playlist cross-references, and playlistUsesSignals helper', async () => {
        const { evaluateSmartPlaylist, playlistUsesSignals, BUILTIN_SMART_PLAYLISTS } = await import('./smartPlaylists');

        const nowMs = Date.parse('2026-06-01T00:00:00Z');
        const library: Track[] = [
            makeTrack({ id: 1, path: '/1.flac' }),
            makeTrack({ id: 2, path: '/2.flac' }),
            makeTrack({ id: 3, path: '/3.flac' }),
        ];
        const signals = {
            1: {
                track_id: 1,
                play_count: 15,
                avg_completion: 0.92,
                last_played_secs_ago: 86_400 * 5,
                liked_at: nowMs - 86_400_000 * 10,
                file_size: 40 * 1024 * 1024,
                mtime: Math.floor((nowMs - 86_400_000 * 2) / 1000),
                replay_gain_track_db: -4.2,
                has_mbid: true,
                is_cue_track: false,
                cache_pinned: true,
            },
            2: {
                track_id: 2,
                play_count: 2,
                avg_completion: 0.3,
                last_played_secs_ago: 86_400 * 120,
                liked_at: null,
                file_size: 12 * 1024 * 1024,
                mtime: Math.floor((nowMs - 86_400_000 * 200) / 1000),
                replay_gain_track_db: null,
                has_mbid: false,
                is_cue_track: true,
                cache_pinned: false,
            },
            3: {
                track_id: 3,
                play_count: 0,
                avg_completion: null,
                last_played_secs_ago: null,
                liked_at: null,
                file_size: 8 * 1024 * 1024,
                mtime: null,
                replay_gain_track_db: 0,
                has_mbid: false,
                is_cue_track: false,
                cache_pinned: false,
            },
        };
        const playlistTrackSets = {
            10: new Set([1, 3]),
        };
        const liked = new Set([1]);
        const base = {
            id: 'sig_test',
            name: 'Sig Test',
            matchMode: 'all' as const,
            sortBy: 'title' as const,
            sortDir: 'asc' as const,
            createdAt: 0,
            updatedAt: 0,
        };

        // Built-in signal presets
        expect(evaluateSmartPlaylist(BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-never-played')!, library, liked, { signals, nowMs }).map((t) => t.id)).toEqual([3]);
        expect(evaluateSmartPlaylist(BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-most-played')!, library, liked, { signals, nowMs }).map((t) => t.id)).toEqual([1, 2]);
        expect(evaluateSmartPlaylist(BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-rediscover')!, library, liked, { signals, nowMs }).map((t) => t.id)).toEqual([2]);
        expect(evaluateSmartPlaylist(BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-liked-this-month')!, library, liked, { signals, nowMs }).map((t) => t.id)).toEqual([1]);

        // Individual signal rules
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'avg_completion', operator: 'gte', value: '0.8' }] }, library, liked, { signals }).map((t) => t.id)).toEqual([1]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'has_replay_gain', operator: 'is_true', value: '' }] }, library, liked, { signals }).map((t) => t.id)).toEqual([1, 3]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'replay_gain_track_db', operator: 'lt', value: '0' }] }, library, liked, { signals }).map((t) => t.id)).toEqual([1]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'has_mbid', operator: 'is_true', value: '' }] }, library, liked, { signals }).map((t) => t.id)).toEqual([1]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'is_cue_track', operator: 'is_true', value: '' }] }, library, liked, { signals }).map((t) => t.id)).toEqual([2]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'cache_pinned', operator: 'is_true', value: '' }] }, library, liked, { signals }).map((t) => t.id)).toEqual([1]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'mtime', operator: 'within_days', value: '7' }] }, library, liked, { signals, nowMs }).map((t) => t.id)).toEqual([1]);

        // Cross-playlist rules
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'in_playlist', operator: 'is_true', value: '10' }] }, library, liked, { playlistTrackSets }).map((t) => t.id)).toEqual([1, 3]);
        expect(evaluateSmartPlaylist({ ...base, rules: [{ id: 'r1', field: 'not_in_playlist', operator: 'is_true', value: '10' }] }, library, liked, { playlistTrackSets }).map((t) => t.id)).toEqual([2]);

        // playlistUsesSignals
        expect(playlistUsesSignals(BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-never-played')!)).toBe(true);
        expect(playlistUsesSignals(BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-lossless')!)).toBe(false);
        expect(playlistUsesSignals({ ...base, rules: [], limit: 50, limitUnit: 'mb' })).toBe(true);
    });

    it('enforces duration (minutes) and file size (mb) limits', async () => {
        const { evaluateSmartPlaylist, countSmartPlaylist } = await import('./smartPlaylists');

        const library: Track[] = [
            makeTrack({ id: 1, path: '/1.flac', title: 'A', duration: 600 }),
            makeTrack({ id: 2, path: '/2.flac', title: 'B', duration: 600 }),
            makeTrack({ id: 3, path: '/3.flac', title: 'C', duration: 600 }),
        ];
        const signals = {
            1: { track_id: 1, play_count: 0, avg_completion: null, last_played_secs_ago: null, liked_at: null, file_size: 30 * 1024 * 1024, mtime: null, replay_gain_track_db: null, has_mbid: false, is_cue_track: false, cache_pinned: false },
            2: { track_id: 2, play_count: 0, avg_completion: null, last_played_secs_ago: null, liked_at: null, file_size: 25 * 1024 * 1024, mtime: null, replay_gain_track_db: null, has_mbid: false, is_cue_track: false, cache_pinned: false },
            3: { track_id: 3, play_count: 0, avg_completion: null, last_played_secs_ago: null, liked_at: null, file_size: 40 * 1024 * 1024, mtime: null, replay_gain_track_db: null, has_mbid: false, is_cue_track: false, cache_pinned: false },
        };
        const minPl = {
            id: 'min_cap',
            name: '20 Min Cap',
            matchMode: 'all' as const,
            rules: [],
            sortBy: 'title' as const,
            sortDir: 'asc' as const,
            limit: 20,
            limitUnit: 'minutes' as const,
            createdAt: 0,
            updatedAt: 0,
        };
        expect(evaluateSmartPlaylist(minPl, library, new Set()).map((t) => t.id)).toEqual([1, 2]);
        expect(countSmartPlaylist(minPl, library, new Set())).toBe(2);

        const mbPl = { ...minPl, limit: 60, limitUnit: 'mb' as const };
        expect(evaluateSmartPlaylist(mbPl, library, new Set(), { signals }).map((t) => t.id)).toEqual([1, 2]);
        expect(countSmartPlaylist(mbPl, library, new Set(), { signals })).toBe(2);
    });

    it('supports deterministic seeded shuffle, weighted shuffle modes, preset hide/restore, and duplicate', async () => {
        const {
            evaluateSmartPlaylist,
            smartPlaylists,
            hiddenBuiltInIds,
            BUILTIN_SMART_PLAYLISTS,
        } = await import('./smartPlaylists');

        const library: Track[] = Array.from({ length: 12 }, (_, idx) =>
            makeTrack({ id: idx + 1, path: `/${idx + 1}.flac`, title: `Track ${idx + 1}` }),
        );
        const seededPl = {
            id: 'seeded',
            name: 'Seeded',
            matchMode: 'all' as const,
            rules: [],
            sortBy: 'random' as const,
            sortDir: 'asc' as const,
            shuffleMode: 'uniform' as const,
            shuffleSeed: 42,
            createdAt: 0,
            updatedAt: 0,
        };
        const run1 = evaluateSmartPlaylist(seededPl, library, new Set()).map((t) => t.id);
        const run2 = evaluateSmartPlaylist(seededPl, library, new Set()).map((t) => t.id);
        const run3 = evaluateSmartPlaylist({ ...seededPl, shuffleSeed: 99 }, library, new Set()).map((t) => t.id);
        expect(run1).toEqual(run2);
        expect(run1).not.toEqual(run3);

        // Weighted shuffle mode runs deterministically with seed
        const likedRun = evaluateSmartPlaylist(
            { ...seededPl, shuffleMode: 'favor_liked', shuffleSeed: 123 },
            library,
            new Set([1, 2, 3]),
        ).map((t) => t.id);
        expect(likedRun).toHaveLength(12);

        // Hide / restore presets
        const presetId = BUILTIN_SMART_PLAYLISTS[0].id;
        const initialLen = get(smartPlaylists).length;
        smartPlaylists.hideBuiltInPreset(presetId);
        expect(get(hiddenBuiltInIds).has(presetId)).toBe(true);
        expect(get(smartPlaylists)).toHaveLength(initialLen - 1);

        smartPlaylists.restoreBuiltInPreset(presetId);
        expect(get(hiddenBuiltInIds).has(presetId)).toBe(false);
        expect(get(smartPlaylists)).toHaveLength(initialLen);

        smartPlaylists.hideBuiltInPreset(BUILTIN_SMART_PLAYLISTS[0].id);
        smartPlaylists.hideBuiltInPreset(BUILTIN_SMART_PLAYLISTS[1].id);
        smartPlaylists.restoreAllBuiltInPresets();
        expect(get(hiddenBuiltInIds).size).toBe(0);

        // Duplicate built-in into editable custom copy + reshuffle
        const dup = smartPlaylists.duplicateSmartPlaylist(presetId);
        expect(dup).not.toBeNull();
        expect(dup!.builtin).toBe(false);
        expect(dup!.name).toContain('(Copy)');
        const newSeed = smartPlaylists.reshuffleSmartPlaylist(dup!.id);
        expect(typeof newSeed).toBe('number');
        expect(smartPlaylists.getById(dup!.id)?.shuffleSeed).toBe(newSeed);
    });

    it('evaluates acoustic analysis rules, bpm fallback, acoustic sorts, presets, and sonic similarity ordering', async () => {
        const {
            evaluateSmartPlaylist,
            playlistUsesSignals,
            smartPlaylists,
            BUILTIN_SMART_PLAYLISTS,
        } = await import('./smartPlaylists');

        const library: Track[] = [
            makeTrack({
                id: 1,
                path: '/Music/workout.flac',
                title: 'Sprint Pulse',
                metadata_json: JSON.stringify({ year: 2024 }),
            }),
            makeTrack({
                id: 2,
                path: '/Music/chill.flac',
                title: 'Midnight Drift',
                metadata_json: JSON.stringify({ year: 2023 }),
            }),
            makeTrack({
                id: 3,
                path: '/Music/mid.flac',
                title: 'Mid Groove',
                metadata_json: JSON.stringify({ year: 2022, bpm: 110 }),
            }),
            makeTrack({
                id: 4,
                path: '/Music/unanalyzed.mp3',
                title: 'Unanalyzed Song',
                metadata_json: JSON.stringify({ year: 2021 }),
            }),
        ];

        const signals: Record<number, SmartPlaylistSignal> = {
            1: {
                track_id: 1,
                play_count: 5,
                avg_completion: 0.9,
                last_played_secs_ago: null,
                liked_at: null,
                mtime: null,
                file_size: 10_000_000,
                replay_gain_track_db: null,
                has_mbid: false,
                is_cue_track: false,
                cache_pinned: false,
                has_audio_analysis: true,
                analyzed_bpm: 138,
                acoustic_energy: 88,
                acoustic_brightness: 72,
                acoustic_noisiness: 25,
                acoustic_valence: 78,
            },
            2: {
                track_id: 2,
                play_count: 3,
                avg_completion: 0.8,
                last_played_secs_ago: null,
                liked_at: null,
                mtime: null,
                file_size: 8_000_000,
                replay_gain_track_db: null,
                has_mbid: false,
                is_cue_track: false,
                cache_pinned: false,
                has_audio_analysis: true,
                analyzed_bpm: 84,
                acoustic_energy: 28,
                acoustic_brightness: 34,
                acoustic_noisiness: 14,
                acoustic_valence: 55,
            },
            3: {
                track_id: 3,
                play_count: 1,
                avg_completion: 0.5,
                last_played_secs_ago: null,
                liked_at: null,
                mtime: null,
                file_size: 9_000_000,
                replay_gain_track_db: null,
                has_mbid: false,
                is_cue_track: false,
                cache_pinned: false,
                has_audio_analysis: true,
                analyzed_bpm: 126,
                acoustic_energy: 62,
                acoustic_brightness: 60,
                acoustic_noisiness: 20,
                acoustic_valence: 64,
            },
            4: {
                track_id: 4,
                play_count: 0,
                avg_completion: null,
                last_played_secs_ago: null,
                liked_at: null,
                mtime: null,
                file_size: 4_000_000,
                replay_gain_track_db: null,
                has_mbid: false,
                is_cue_track: false,
                cache_pinned: false,
                has_audio_analysis: false,
                analyzed_bpm: null,
                acoustic_energy: null,
                acoustic_brightness: null,
                acoustic_noisiness: null,
                acoustic_valence: null,
            },
        };

        // Built-in acoustic presets match expected tracks
        const workout = BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-high-energy-workout')!;
        expect(workout).toBeDefined();
        expect(playlistUsesSignals(workout)).toBe(true);
        expect(evaluateSmartPlaylist(workout, library, new Set(), { signals }).map((t) => t.id)).toEqual([1, 3]);

        const chill = BUILTIN_SMART_PLAYLISTS.find((p) => p.id === 'builtin-chill-mellow')!;
        expect(chill).toBeDefined();
        expect(evaluateSmartPlaylist(chill, library, new Set(), { signals }).map((t) => t.id)).toEqual([2]);

        // Metadata bpm rule falls back to analyzed_bpm when tag is absent (track 1 = 138, track 3 uses tag 110)
        const bpmFallbackPl = {
            id: 'sp_bpm_fallback',
            name: 'BPM >= 120',
            matchMode: 'all' as const,
            rules: [{ id: 'r1', field: 'bpm' as const, operator: 'gte' as const, value: '120' }],
            sortBy: 'analyzed_bpm' as const,
            sortDir: 'desc' as const,
            createdAt: 0,
            updatedAt: 0,
        };
        expect(evaluateSmartPlaylist(bpmFallbackPl, library, new Set(), { signals }).map((t) => t.id)).toEqual([1]);

        // Acoustic rules + acoustic_energy sort
        const analyzedOnly = {
            id: 'sp_analyzed',
            name: 'Analyzed Bright Tracks',
            matchMode: 'all' as const,
            rules: [
                { id: 'r1', field: 'has_audio_analysis' as const, operator: 'is_true' as const, value: '' },
                { id: 'r2', field: 'acoustic_brightness' as const, operator: 'gte' as const, value: '50' },
                { id: 'r3', field: 'acoustic_noisiness' as const, operator: 'lte' as const, value: '30' },
                { id: 'r4', field: 'acoustic_valence' as const, operator: 'gte' as const, value: '60' },
            ],
            sortBy: 'acoustic_energy' as const,
            sortDir: 'desc' as const,
            createdAt: 0,
            updatedAt: 0,
        };
        expect(evaluateSmartPlaylist(analyzedOnly, library, new Set(), { signals }).map((t) => t.id)).toEqual([1, 3]);

        // Sonic similarity sort orders by precomputed similarity score (0..100)
        const sonicSort = {
            id: 'sp_sonic',
            name: 'Similar to Midnight Drift',
            matchMode: 'all' as const,
            rules: [{ id: 'r1', field: 'has_audio_analysis' as const, operator: 'is_true' as const, value: '' }],
            sortBy: 'sonic_similarity' as const,
            sortDir: 'desc' as const,
            sonicSeedTrackId: 2,
            createdAt: 0,
            updatedAt: 0,
        };
        const sonicScores = { 1: 42.0, 2: 100.0, 3: 87.5 };
        expect(
            evaluateSmartPlaylist(sonicSort, library, new Set(), {
                signals,
                sonicSimilarityScores: sonicScores,
            }).map((t) => t.id),
        ).toEqual([2, 3, 1]);

        // Export / import preserves sonicSeedTrackId and sonic_similarity sort
        const imported = smartPlaylists.importCustom([sonicSort], false);
        expect(imported).toBe(1);
        const stored = get(smartPlaylists).find((p) => p.name === 'Similar to Midnight Drift');
        expect(stored?.sortBy).toBe('sonic_similarity');
        expect(stored?.sonicSeedTrackId).toBe(2);
    });
});
