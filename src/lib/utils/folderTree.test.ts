import { describe, it, expect } from 'vitest';
import type { Track } from '$lib/api/tauri';
import {
    buildFolderTree,
    collectRecursiveTracks,
    isUriPath,
    parseDirectoryPath,
    resolveTrailNode,
    shuffleArray,
    sortFolderTracks,
    sortSubfolders,
} from './folderTree';

function makeTrack(overrides: Partial<Track> & { id: number; path: string }): Track {
    return {
        title: `Track ${overrides.id}`,
        artist: 'Artist',
        album: 'Album',
        track_number: overrides.id,
        duration: 200,
        album_id: 1,
        format: 'flac',
        bitrate: 1000,
        source_type: 'local',
        ...overrides,
    };
}

describe('folderTree utility (mixed-library & cross-platform paths)', () => {
    it('detects remote URIs and excludes them from the local folder tree (FB-03)', () => {
        expect(isUriPath('https://cdn.example.com/stream.php?id=123')).toBe(true);
        expect(isUriPath('http://192.168.1.5:4533/rest/stream')).toBe(true);
        expect(isUriPath('youtube-music://dQw4w9WgXcQ')).toBe(true);
        expect(isUriPath('soundcloud://760294024')).toBe(true);
        expect(isUriPath('C:\\Music\\Rock\\song.flac')).toBe(false);
        expect(isUriPath('\\\\NAS\\Music\\song.flac')).toBe(false);
        expect(isUriPath('/Users/alice/Music/song.flac')).toBe(false);

        const tree = buildFolderTree([
            makeTrack({ id: 1, path: '/Music/Jazz/a.flac', source_type: 'local' }),
            makeTrack({ id: 2, path: 'https://server.local/rest/stream?id=42', source_type: undefined }),
            makeTrack({ id: 3, path: 'subsonic://track-99', source_type: 'subsonic' }),
        ]);

        expect(tree.totalTracks).toBe(1);
        expect(collectRecursiveTracks(tree).map((t) => t.id)).toEqual([1]);
    });

    it('preserves UNC network paths and reconstructs fsPath accurately (FB-06)', () => {
        const parsed = parseDirectoryPath('\\\\NAS01\\Music\\Electronic\\01 - Track.flac');
        expect(parsed.isUnc).toBe(true);
        expect(parsed.isWindows).toBe(true);
        expect(parsed.segments).toEqual(['//NAS01', 'Music', 'Electronic']);

        const tree = buildFolderTree([
            makeTrack({ id: 1, path: '\\\\NAS01\\Music\\Electronic\\01 - A.flac' }),
            makeTrack({ id: 2, path: '\\\\NAS01\\Music\\Jazz\\02 - B.flac' }),
        ]);

        expect(tree.name).toBe('Music');
        expect(tree.fsPath).toBe('\\\\NAS01\\Music');
        const subNames = sortSubfolders(tree).map((n) => n.name);
        expect(subNames).toEqual(['Electronic', 'Jazz']);
        expect(tree.subfolders.get('electronic')?.fsPath).toBe('\\\\NAS01\\Music\\Electronic');
    });

    it('folds Windows path casing and strips verbatim \\\\?\\ prefixes without duplicating folders (FB-07, FB-09)', () => {
        const tree = buildFolderTree([
            makeTrack({ id: 1, path: 'C:\\Music\\Rock\\track1.mp3' }),
            makeTrack({ id: 2, path: 'c:/music/rock/track2.mp3' }),
            makeTrack({ id: 3, path: '\\\\?\\C:\\MUSIC\\ROCK\\track3.mp3' }),
            makeTrack({ id: 4, path: 'C:\\Music\\Jazz\\track4.mp3' }),
        ]);

        expect(tree.name).toBe('Music');
        expect(tree.subfolders.size).toBe(2);
        const rock = tree.subfolders.get('rock');
        expect(rock?.totalTracks).toBe(3);
        expect(rock?.name).toBe('Rock'); // preserves first-seen display casing
    });

    it('optionally includes downloaded external tracks via local_src (FB-01)', () => {
        const tracks = [
            makeTrack({ id: 1, path: '/Music/Local/song.flac', source_type: 'local' }),
            makeTrack({
                id: 2,
                path: 'youtube-music://abc123',
                source_type: 'youtube-music',
                local_src: '/Music/Downloads/cached.m4a',
            }),
            makeTrack({
                id: 3,
                path: 'tidal://xyz789',
                source_type: 'tidal',
                local_src: null,
            }),
        ];

        const localOnly = buildFolderTree(tracks, { includeDownloaded: false });
        expect(localOnly.totalTracks).toBe(1);

        const withDownloads = buildFolderTree(tracks, { includeDownloaded: true });
        expect(withDownloads.totalTracks).toBe(2);
        expect(sortSubfolders(withDownloads).map((f) => f.name)).toEqual(['Downloads', 'Local']);
    });

    it('stops root collapsing at registered music folders (FB-08)', () => {
        const tree = buildFolderTree(
            [
                makeTrack({ id: 1, path: '/Users/alice/Music/Albums/A/1.flac' }),
                makeTrack({ id: 2, path: '/Users/alice/Music/Albums/A/2.flac' }),
            ],
            { registeredRoots: ['/Users/alice/Music'] },
        );

        expect(tree.name).toBe('Music');
        expect(tree.fsPath).toBe('/Users/alice/Music');
        expect(sortSubfolders(tree).map((f) => f.name)).toEqual(['Albums']);
    });

    it('sorts tracks and folders naturally by numeric order (FB-10)', () => {
        const sorted = sortFolderTracks([
            makeTrack({ id: 10, path: '/Music/10 - Finale.flac' }),
            makeTrack({ id: 2, path: '/Music/2 - Second.flac' }),
            makeTrack({ id: 1, path: '/Music/1 - Intro.flac' }),
        ]);
        expect(sorted.map((t) => t.id)).toEqual([1, 2, 10]);
    });

    it('resolves saved folder trails gracefully and falls back when a folder disappears', () => {
        const tree = buildFolderTree([
            makeTrack({ id: 1, path: '/Music/Rock/Classic/a.flac' }),
            makeTrack({ id: 2, path: '/Music/Jazz/b.flac' }),
        ]);

        const ok = resolveTrailNode(tree, ['Rock', 'Classic']);
        expect(ok.node.name).toBe('Classic');
        expect(ok.validTrail).toEqual(['Rock', 'Classic']);

        const stale = resolveTrailNode(tree, ['Rock', 'DeletedFolder']);
        expect(stale.node.name).toBe('Rock');
        expect(stale.validTrail).toEqual(['Rock']);
    });

    it('shuffleArray preserves all elements without mutating the input', () => {
        const input = [1, 2, 3, 4, 5, 6, 7, 8];
        const copy = [...input];
        const shuffled = shuffleArray(input);
        expect(input).toEqual(copy);
        expect(shuffled).toHaveLength(input.length);
        expect([...shuffled].sort((a, b) => a - b)).toEqual(input);
    });
});
