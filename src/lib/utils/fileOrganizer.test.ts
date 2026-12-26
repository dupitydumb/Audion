import { describe, it, expect } from 'vitest';
import type { Track } from '$lib/api/tauri';
import {
    computeTargetPath,
    buildOrganizePlan,
    groupTrackIndicesByFolder,
    pickClusterReleaseId,
    isCueVirtualPath,
    isMovableLocalTrack,
} from './fileOrganizer';

function makeTrack(overrides: Partial<Track> = {}): Track {
    return {
        id: 1,
        path: '/music/unsorted/track01.flac',
        title: 'Around the World',
        artist: 'Daft Punk',
        album: 'Homework',
        track_number: 7,
        disc_number: null,
        duration: 429,
        album_id: 1,
        format: 'FLAC',
        bitrate: 1000,
        genre: 'Electronic',
        metadata_json: JSON.stringify({
            AlbumArtist: 'Daft Punk',
            Year: '1997',
            Label: 'Virgin',
        }),
        ...overrides,
    } as Track;
}

describe('fileOrganizer', () => {
    it('renders expanded tokens including AlbumArtist, Format, Label, and optional blocks', () => {
        const track = makeTrack({ disc_number: 2 });
        const out = computeTargetPath(
            track,
            '/library',
            '{AlbumArtist}/[{Year} - ]{Album}/[{Disc}-]{Track} - {Title}',
        );
        expect(out).toBe('/library/Daft Punk/1997 - Homework/2-07 - Around the World.flac');

        const withFormat = computeTargetPath(track, '/library', '{Format}/{Label}/{Title}');
        expect(withFormat).toBe('/library/FLAC/Virgin/Around the World.flac');
    });

    it('omits optional bracketed blocks when their tokens are missing', () => {
        const track = makeTrack({
            disc_number: null,
            metadata_json: JSON.stringify({ AlbumArtist: 'Daft Punk' }),
        });
        const out = computeTargetPath(
            track,
            '/library',
            '{AlbumArtist}/[{Year} - ]{Album}/[{Disc}-]{Track} - {Title}',
        );
        expect(out).toBe('/library/Daft Punk/Homework/07 - Around the World.flac');
    });

    it('detects case-insensitive target path collisions and auto-resolves when enabled', () => {
        const t1 = makeTrack({ id: 1, path: '/unsorted/a.flac', title: 'Intro' });
        const t2 = makeTrack({ id: 2, path: '/unsorted/b.flac', title: 'intro' });

        const rawPlan = buildOrganizePlan([t1, t2], '/library', '{Artist}/{Title}', false);
        expect(rawPlan.collisionCount).toBe(2);
        expect(rawPlan.items[0].hasCollision).toBe(true);
        expect(rawPlan.items[1].hasCollision).toBe(true);

        const resolvedPlan = buildOrganizePlan([t1, t2], '/library', '{Artist}/{Title}', true);
        expect(resolvedPlan.collisionCount).toBe(0);
        expect(resolvedPlan.items[0].newPath).toBe('/library/Daft Punk/Intro.flac');
        expect(resolvedPlan.items[1].newPath).toBe('/library/Daft Punk/intro (2).flac');
    });

    it('groups tracks by folder and selects the dominant shared MusicBrainz release ID', () => {
        const tracks = [
            makeTrack({ id: 1, path: '/incoming/albumA/01.mp3' }),
            makeTrack({ id: 2, path: '/incoming/albumA/02.mp3' }),
            makeTrack({ id: 3, path: '/incoming/albumB/01.mp3' }),
        ];
        const groups = groupTrackIndicesByFolder(tracks);
        expect(groups.get('/incoming/albumA')).toEqual([0, 1]);
        expect(groups.get('/incoming/albumB')).toEqual([2]);

        expect(
            pickClusterReleaseId([
                ['rel-1', 'rel-shared'],
                ['rel-2', 'rel-shared'],
                ['rel-3'],
            ]),
        ).toBe('rel-shared');

        expect(pickClusterReleaseId([['rel-1'], ['rel-2']])).toBeNull();
    });

    it('excludes CUE virtual tracks and remote/external sources from movable local tracks', () => {
        expect(isCueVirtualPath('/music/album.flac#cue=0-320400')).toBe(true);
        expect(isCueVirtualPath('/music/album.flac')).toBe(false);

        expect(isMovableLocalTrack(makeTrack({ path: '/music/song.flac', source_type: 'local' }))).toBe(true);
        expect(isMovableLocalTrack(makeTrack({ path: '/music/album.flac#cue=0-320400', source_type: 'local' }))).toBe(false);
        expect(isMovableLocalTrack(makeTrack({ path: 'https://cdn.example.com/1.mp3', source_type: 'tidal' }))).toBe(false);
        expect(isMovableLocalTrack(makeTrack({ path: 'subsonic://123', source_type: 'subsonic' }))).toBe(false);
    });
});
