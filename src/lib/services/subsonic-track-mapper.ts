import type { Track } from '$lib/api/tauri';
import type { SubsonicSong, SubsonicAlbumSummary } from '$lib/stores/subsonic';

// Subsonic IDs are arbitrary strings (numeric or UUID).
// Hash to a unique positive int in [2_000_000_000, 2_999_999_999] — well above
// any realistic local SQLite rowid. djb2 hash, always positive via >>> 0.
export const SUBSONIC_ID_OFFSET = 2_000_000_000;
export const SUBSONIC_ID_RANGE  =   999_999_999; // bucket size

/** Returns true when a track ID is an ephemeral client-hashed Subsonic ID (not yet persisted in SQLite). */
export function isUnsyncedSubsonicId(id: number): boolean {
    return id >= SUBSONIC_ID_OFFSET && id < SUBSONIC_ID_OFFSET + SUBSONIC_ID_RANGE;
}

export function subsonicSongId(songId: string): number {
    let h = 5381;
    for (let i = 0; i < songId.length; i++) {
        h = ((h << 5) + h + songId.charCodeAt(i)) >>> 0; // keep unsigned 32-bit
    }
    return SUBSONIC_ID_OFFSET + (h % SUBSONIC_ID_RANGE);
}

/** Convert a SubsonicSong to a Track that the native player can play.
 *  streamUrl must be pre-resolved and passed in — do not call subsonicGetStreamUrl here
 *  (that is async; callers resolve it before building the queue). */
export function subsonicSongToTrack(song: SubsonicSong, streamUrl: string, coverUrl?: string | null): Track {
    const yearStr = song.year && song.year > 0 ? String(song.year) : null;
    return {
        id: subsonicSongId(song.id),
        path: streamUrl,
        title: song.title,
        artist: song.artist ?? null,
        album: song.album ?? null,
        track_number: song.track ?? null,
        disc_number: song.disc_number ?? null,
        duration: song.duration ?? null,
        album_id: null,
        format: song.suffix ? song.suffix.toUpperCase() : null,
        bitrate: song.bit_rate ?? null,
        cover_url: coverUrl ?? null,
        source_type: 'subsonic',
        external_id: song.id,
        metadata_json: yearStr ? JSON.stringify({ Year: yearStr }) : null,
    };
}
