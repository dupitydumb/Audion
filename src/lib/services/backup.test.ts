import { describe, it, expect, beforeEach, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
    isTauri: vi.fn(() => false),
    getPlaylistTracks: vi.fn(),
    createPlaylist: vi.fn(),
    addTrackToPlaylist: vi.fn(),
    likeTrack: vi.fn(),
    loadPlaylists: vi.fn(),
    loadLikedTracks: vi.fn(),
}));

vi.mock('$lib/api/tauri', () => ({
    isTauri: mocks.isTauri,
    getPlaylistTracks: mocks.getPlaylistTracks,
    createPlaylist: mocks.createPlaylist,
    addTrackToPlaylist: mocks.addTrackToPlaylist,
    likeTrack: mocks.likeTrack,
}));

vi.mock('$lib/stores/library', async () => {
    const { writable } = await import('svelte/store');
    return {
        playlists: writable([
            { id: 10, name: 'Favorites Mix', track_count: 1 },
        ]),
        tracks: writable([
            { id: 1, path: '/music/song1.flac', title: 'Song 1', artist: 'A', album: 'Alb', duration: 200 },
            { id: 2, path: '/music/song2.mp3', title: 'Song 2', artist: 'B', album: 'Alb', duration: 180 },
        ]),
        loadPlaylists: mocks.loadPlaylists,
    };
});

vi.mock('$lib/stores/liked', async () => {
    const { writable } = await import('svelte/store');
    return {
        likedTrackIds: writable(new Set([1])),
        loadLikedTracks: mocks.loadLikedTracks,
    };
});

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

describe('backup service (Wave 1)', () => {
    beforeEach(() => {
        vi.resetModules();
        vi.clearAllMocks();
        const ls = makeLocalStorage();
        vi.stubGlobal('window', { localStorage: ls });
        vi.stubGlobal('localStorage', ls);

        mocks.getPlaylistTracks.mockResolvedValue([
            { id: 1, path: '/music/song1.flac', title: 'Song 1' },
        ]);
        mocks.createPlaylist.mockResolvedValue(99);
        mocks.addTrackToPlaylist.mockResolvedValue(undefined);
        mocks.likeTrack.mockResolvedValue(undefined);
        mocks.loadPlaylists.mockResolvedValue(undefined);
        mocks.loadLikedTracks.mockResolvedValue(undefined);
    });

    it('creates a versioned snapshot excluding transient caches and parses an accurate dry-run preview', async () => {
        localStorage.setItem('audion_settings', JSON.stringify({ theme: 'dark' }));
        localStorage.setItem('audion_equalizer', JSON.stringify({ enabled: true }));
        localStorage.setItem('audion_device_audio_profiles', JSON.stringify({ xm5: {}, ie600: {} }));
        localStorage.setItem('audion_saved_queues_v1', JSON.stringify([{ id: 'q1', name: 'Gym' }]));
        localStorage.setItem('audion_radio_favorites_v1', JSON.stringify([{ stationuuid: 'r1' }, { stationuuid: 'r2' }]));
        localStorage.setItem('audion_cover_cache', 'should-be-excluded');
        localStorage.setItem('unrelated_key', 'should-be-ignored');

        const { smartPlaylists } = await import('$lib/stores/smartPlaylists');
        smartPlaylists.create({
            name: 'Night Drive',
            matchMode: 'all',
            rules: [{ id: 'r1', field: 'genre', operator: 'contains', value: 'synth' }],
            sortBy: 'title',
            sortDir: 'asc',
            limit: null,
        });

        const { createBackupPayload, parseBackupText, AUDION_BACKUP_SCHEMA_VERSION } = await import('./backup');
        const payload = await createBackupPayload();

        expect(payload.schemaVersion).toBe(AUDION_BACKUP_SCHEMA_VERSION);
        expect(payload.app).toBe('Audion');
        expect(payload.localStorageEntries['audion_settings']).toBeDefined();
        expect(payload.localStorageEntries['audion_cover_cache']).toBeUndefined();
        expect(payload.localStorageEntries['unrelated_key']).toBeUndefined();
        expect(payload.smartPlaylists).toHaveLength(1);
        expect(payload.libraryMeta?.playlists).toHaveLength(1);
        expect(payload.libraryMeta?.likedTrackPaths).toEqual(['/music/song1.flac']);

        const { preview } = parseBackupText(JSON.stringify(payload));
        expect(preview.hasEqualizer).toBe(true);
        expect(preview.deviceProfilesCount).toBe(2);
        expect(preview.smartPlaylistsCount).toBe(1);
        expect(preview.savedQueuesCount).toBe(1);
        expect(preview.radioFavoritesCount).toBe(2);
        expect(preview.playlistsCount).toBe(1);
        expect(preview.likedTracksCount).toBe(1);
    });

    it('rejects invalid backup files and future schema versions', async () => {
        const { parseBackupText } = await import('./backup');

        expect(() => parseBackupText('not json')).toThrow();
        expect(() => parseBackupText(JSON.stringify({ app: 'OtherApp', schemaVersion: 1 }))).toThrow(/Not a valid Audion backup/);
        expect(() => parseBackupText(JSON.stringify({ app: 'Audion', schemaVersion: 999 }))).toThrow(/newer than this version/);
    });

    it('supports selective restore without clobbering deselected sections', async () => {
        const { parseBackupText, restoreBackupPayload } = await import('./backup');
        const { smartPlaylists } = await import('$lib/stores/smartPlaylists');

        localStorage.setItem('audion_settings', JSON.stringify({ theme: 'existing' }));

        const backupJson = JSON.stringify({
            schemaVersion: 1,
            app: 'Audion',
            createdAt: '2026-12-24T00:00:00Z',
            localStorageEntries: {
                audion_settings: JSON.stringify({ theme: 'restored' }),
                audion_audio_effects_v1: JSON.stringify({ speed: 1.25 }),
            },
            smartPlaylists: [
                {
                    id: 'sp_imported',
                    name: 'Restored Smart',
                    matchMode: 'all',
                    rules: [],
                    sortBy: 'title',
                    sortDir: 'asc',
                    createdAt: 1,
                    updatedAt: 1,
                },
            ],
            libraryMeta: {
                playlists: [{ name: 'New Restored Playlist', trackPaths: ['/music/song2.mp3'], trackTitles: ['Song 2'] }],
                likedTrackPaths: ['/music/song2.mp3'],
            },
        });

        const { payload } = parseBackupText(backupJson);

        // Restore ONLY smartPlaylists and libraryMeta (NOT settings/DSP)
        const result = await restoreBackupPayload(payload, {
            restoreSettingsAndDsp: false,
            restoreSmartPlaylists: true,
            restorePlaylistsAndLikes: true,
        });

        expect(result.restoredKeys).toBe(0);
        expect(localStorage.getItem('audion_settings')).toBe(JSON.stringify({ theme: 'existing' }));
        expect(result.restoredSmartPlaylists).toBe(1);
        expect(smartPlaylists.getById('sp_imported')?.name).toBe('Restored Smart');
        expect(result.restoredPlaylists).toBe(1);
        expect(result.restoredLikes).toBe(1);
        expect(mocks.createPlaylist).toHaveBeenCalledWith('New Restored Playlist');
        expect(mocks.addTrackToPlaylist).toHaveBeenCalledWith(99, 2);
        expect(mocks.likeTrack).toHaveBeenCalledWith(2);
    });
});

describe('backup service — cross-platform export fallbacks', () => {
    it('uses Web Share API on mobile devices when file sharing is supported', async () => {
        const shareMock = vi.fn(async () => {});
        const canShareMock = vi.fn(() => true);
        vi.stubGlobal('navigator', { share: shareMock, canShare: canShareMock });
        vi.stubGlobal('File', class MockFile {
            name: string;
            type: string;
            constructor(_parts: unknown[], name: string, opts?: { type?: string }) {
                this.name = name;
                this.type = opts?.type || '';
            }
        });

        const { exportBackupToFile } = await import('./backup');
        const res = await exportBackupToFile(true);
        expect(res).not.toBeNull();
        expect(res?.method).toBe('share');
        expect(shareMock).toHaveBeenCalledTimes(1);
    });

    it('falls back to clipboard when Web Share and DOM download are unavailable', async () => {
        const writeText = vi.fn(async () => {});
        vi.stubGlobal('navigator', { clipboard: { writeText } });
        vi.stubGlobal('document', undefined);

        const { exportBackupToFile } = await import('./backup');
        const res = await exportBackupToFile(true);
        expect(res).not.toBeNull();
        expect(res?.method).toBe('clipboard');
        expect(writeText).toHaveBeenCalledTimes(1);
    });
});
