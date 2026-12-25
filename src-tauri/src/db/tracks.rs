// Track CRUD, FTS search, and cover-path helpers
use rusqlite::{params, Connection, OptionalExtension, Result};
use std::collections::HashMap;
use std::time::Instant;

use super::models::{Album, Playlist, Artist, Track, TrackInsert};
use super::artists;

// ─── Private helpers ─────────────────────────────────────────────────────────

fn get_or_create_album(
    conn: &Connection,
    name: &str,
    artist: Option<&str>,
    album_artist_tag: Option<&str>,
    _art_data: Option<&[u8]>,
) -> Result<i64> {
    // decide which raw string to store as the album's artist
    // per the active AlbumArtistMode (commands::app_settings)
    // TagIfPresent prefers the file's own AlbumArtist tag
    // FirstTrack (default) ignores it and falls back to whichever track's artist wins
    let chosen_artist = match super::artists::active_album_artist_mode() {
        super::models::AlbumArtistMode::TagIfPresent => album_artist_tag.or(artist),
        super::models::AlbumArtistMode::FirstTrack => artist,
    };

    // Match by album name only to avoid splitting albums when tracks have different artists
    let existing: Option<i64> = conn
        .query_row(
            "SELECT id FROM albums WHERE name = ?1",
            params![name],
            |row| row.get(0),
        )
        .ok();

    if let Some(id) = existing {
        // Update artist if not set yet
        if let Some(album_artist) = chosen_artist {
            let updated = conn.execute(
                "UPDATE albums SET artist = ?1 WHERE id = ?2 AND artist IS NULL",
                params![album_artist, id],
            )?;
            if updated > 0 {
                super::artists::sync_album_artists_for_album(conn, id, Some(album_artist))?;
            }
        }
        return Ok(id);
    }

    // Create new album (without art_data, we'll save file separately)
    conn.execute(
        "INSERT INTO albums (name, artist) VALUES (?1, ?2)",
        params![name, chosen_artist],
    )?;

    let album_id = conn.last_insert_rowid();
    super::artists::sync_album_artists_for_album(conn, album_id, chosen_artist)?;
    Ok(album_id)
}

fn build_fts_query(query: &str) -> Option<String> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{}\"*", t.replace('"', "\"\"")))
        .collect();
    if tokens.is_empty() { None } else { Some(tokens.join(" AND ")) }
}

fn build_like_tokens(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .map(|t| format!("%{}%", t.to_lowercase()))
        .collect()
}

// ─── Track CRUD ───────────────────────────────────────────────────────────────

// Track operations
pub fn insert_or_update_track(conn: &Connection, track: &TrackInsert) -> Result<(i64, bool)> {
    // Check if a track with the same content_hash already exists (skip duplicates)
    if let Some(ref hash) = track.content_hash {
        let existing: Option<i64> = conn
            .query_row(
                "SELECT id FROM tracks WHERE content_hash = ?1 AND path != ?2 COLLATE NOCASE",
                params![hash, track.path],
                |row| row.get(0),
            )
            .ok();

        if existing.is_some() {
            // Duplicate detected - skip this track
            return Ok((0, false)); // Return tuple
        }
    }

    // Check if track already exists by path
    // collate nocase helps with windows case-insensitive NTFS paths
    let existing_id: Option<i64> = conn
        .query_row(
            "SELECT id FROM tracks WHERE path = ?1 COLLATE NOCASE",
            params![track.path],
            |row| row.get(0),
        )
        .ok();

    // First, handle album if present
    let album_id = if let Some(album_name) = &track.album {
        let artist = track.artist.as_deref();
        let album_artist_tag = track.album_artist.as_deref();
        Some(get_or_create_album(
            conn,
            album_name,
            artist,
            album_artist_tag,
            track.album_art.as_deref(),
        )?)
    } else {
        None
    };

    let extracted_genre = crate::scanner::tags::extract_genre_from_json(track.metadata_json.as_deref());
    let (_, cue_start_dur, cue_end_dur) = crate::audio::symphonia::parse_cue_path(&track.path);
    let cue_start_ms: Option<i64> = cue_start_dur.map(|d| d.as_millis() as i64);
    let cue_end_ms: Option<i64> = cue_end_dur.map(|d| d.as_millis() as i64);

    if let Some(track_id) = existing_id {
        // For non-local tracks (streaming/plugins/Subsonic), preserve existing SQLite-only enrichments
        // (Rating, BPM, Label, Mood, custom tags, cover_url) instead of wiping metadata_json on re-sync.
        let is_non_local = track
            .source_type
            .as_deref()
            .map(|s| !s.is_empty() && !s.eq_ignore_ascii_case("local"))
            .unwrap_or(false);

        let merged_metadata_json: Option<String> = if is_non_local {
            let existing_meta: Option<String> = conn
                .query_row(
                    "SELECT metadata_json FROM tracks WHERE id = ?1",
                    [track_id],
                    |r| r.get(0),
                )
                .ok()
                .flatten();

            match (existing_meta, track.metadata_json.as_deref()) {
                (Some(existing_str), Some(incoming_str)) => {
                    match (
                        serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&existing_str),
                        serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(incoming_str),
                    ) {
                        (Ok(mut existing_map), Ok(incoming_map)) => {
                            for (k, v) in incoming_map {
                                if k == "_tech" || !existing_map.contains_key(&k) {
                                    existing_map.insert(k, v);
                                }
                            }
                            serde_json::to_string(&existing_map).ok().or(Some(existing_str))
                        }
                        _ => Some(existing_str),
                    }
                }
                (Some(existing_str), None) => Some(existing_str),
                (None, Some(incoming_str)) => Some(incoming_str.to_string()),
                (None, None) => None,
            }
        } else {
            track.metadata_json.clone()
        };

        // update existing track
        conn.execute(
            "UPDATE tracks SET
                title = ?1,
                artist = ?2,
                album = ?3,
                track_number = ?4,
                duration = ?5,
                album_id = ?6,
                format = ?7,
                bitrate = ?8,
                source_type = ?9,
                cover_url = COALESCE(?10, cover_url),
                external_id = ?11,
                content_hash = ?12,
                local_src = ?13,
                disc_number = ?15,
                musicbrainz_recording_id = ?16,
                metadata_json = ?17,
                file_id = ?18,
                mtime = ?19,
                size = ?20,
                genre = COALESCE(?21, genre),
                cue_start_ms = ?22,
                cue_end_ms = ?23,
                date_added = COALESCE(date_added, CURRENT_TIMESTAMP)
             WHERE id = ?14",
            params![
                track.title,
                track.artist,
                track.album,
                track.track_number,
                track.duration,
                album_id,
                track.format,
                track.bitrate,
                track.source_type,
                track.cover_url,
                track.external_id,
                track.content_hash,
                track.local_src,
                track_id, // Use existing ID
                track.disc_number,
                track.musicbrainz_recording_id,
                merged_metadata_json,
                track.file_id,
                track.mtime,
                track.size,
                extracted_genre,
                cue_start_ms,
                cue_end_ms,
            ],
        )?;

        super::artists::sync_track_artists_for_track(conn, track_id, track.artist.as_deref())?;

        Ok((track_id, false)) // Return (existing_id, was_new = false)
    } else {
        // insert new track
        conn.execute(
            "INSERT INTO tracks (path, title, artist, album, track_number, duration, album_id, format, bitrate, source_type, cover_url, external_id, content_hash, local_src, disc_number, musicbrainz_recording_id, metadata_json, file_id, mtime, size, genre, cue_start_ms, cue_end_ms, date_added)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, CURRENT_TIMESTAMP)",
            params![
                track.path,
                track.title,
                track.artist,
                track.album,
                track.track_number,
                track.duration,
                album_id,
                track.format,
                track.bitrate,
                track.source_type,
                track.cover_url,
                track.external_id,
                track.content_hash,
                track.local_src,
                track.disc_number,
                track.musicbrainz_recording_id,
                track.metadata_json,
                track.file_id,
                track.mtime,
                track.size,
                extracted_genre,
                cue_start_ms,
                cue_end_ms,
            ],
        )?;

        let new_id = conn.last_insert_rowid();
        super::artists::sync_track_artists_for_track(conn, new_id, track.artist.as_deref())?;

        Ok((new_id, true)) // Return (new_id, was_new = true)
    }
}

// watcher / reconciliation identity helpers ===========
// operate on the lean TrackIdentity projection
// to run a cheap identity/staleness check

fn identity_from_row(row: &rusqlite::Row) -> Result<super::models::TrackIdentity> {
    Ok(super::models::TrackIdentity {
        id: row.get(0)?,
        path: row.get(1)?,
        file_id: row.get(2)?,
        mtime: row.get(3)?,
        size: row.get(4)?,
    })
}

const IDENTITY_COLUMNS: &str = "id, path, file_id, mtime, size";

/// look up a track's last-known identity/staleness fields by its current DB path
/// used on 'Modify' events, where identity isn't in question
pub fn get_track_identity_by_path(
    conn: &Connection,
    path: &str,
) -> Result<Option<super::models::TrackIdentity>> {
    conn.query_row(
        &format!("SELECT {IDENTITY_COLUMNS} FROM tracks WHERE path = ?1 COLLATE NOCASE"),
        params![path],
        identity_from_row,
    )
    .optional()
}

/// look up a track by its stable filesystem identity
/// a 'Create' or a reconciliation-time "path not in DB" hit
/// gets checked here before ever being treated as a brand new track
pub fn find_track_by_file_id(
    conn: &Connection,
    file_id: &str,
) -> Result<Option<super::models::TrackIdentity>> {
    conn.query_row(
        &format!("SELECT {IDENTITY_COLUMNS} FROM tracks WHERE file_id = ?1"),
        params![file_id],
        identity_from_row,
    )
    .optional()
}

/// apply a move/rename in place:
/// update only the path (and refreshed mtime/size) on an existing track row
/// deliberately does not touch tags, content_hash, or date_added
/// since a pure location change is not a metadata change
/// being treated as delete+add.
pub fn update_track_path_and_stat(
    conn: &Connection,
    track_id: i64,
    new_path: &str,
    mtime: Option<i64>,
    size: Option<i64>,
) -> Result<()> {
    conn.execute(
        "UPDATE tracks SET path = ?1, mtime = ?2, size = ?3 WHERE id = ?4",
        params![new_path, mtime, size, track_id],
    )?;
    Ok(())
}

/// refresh identity fields only (file_id/mtime/size), path unchanged
/// used by startup reconciliation to opportunistically backfill file_id on legacy rows
pub fn update_track_identity(
    conn: &Connection,
    track_id: i64,
    file_id: Option<&str>,
    mtime: Option<i64>,
    size: Option<i64>,
) -> Result<()> {
    conn.execute(
        "UPDATE tracks SET file_id = ?1, mtime = ?2, size = ?3 WHERE id = ?4",
        params![file_id, mtime, size, track_id],
    )?;
    Ok(())
}

/// delete a track by id
/// thin wrapper kept alongside the identity helpers
/// instead of reaching for the path-keyed delete_track
pub fn delete_track_by_id(conn: &Connection, track_id: i64) -> Result<bool> {
    let rows = conn.execute("DELETE FROM tracks WHERE id = ?1", params![track_id])?;
    Ok(rows > 0)
}

/// every track's identity/staleness projection, for startup reconciliation
/// done by caller
/// deliberately unfiltered (no folder scoping here)
/// since chck also has to be applied for placeholder rows
pub fn get_all_track_identities(conn: &Connection) -> Result<Vec<super::models::TrackIdentity>> {
    let mut stmt = conn.prepare(&format!("SELECT {IDENTITY_COLUMNS} FROM tracks"))?;
    let rows = stmt.query_map([], identity_from_row)?;
    rows.collect()
}

// path of the existing track that a hash duplicate collides with
// same match rule as the skip in insert_or_update_track
pub fn find_duplicate_path(conn: &Connection, track: &TrackInsert) -> Option<String> {
    let hash = track.content_hash.as_ref()?;
    conn.query_row(
        "SELECT path FROM tracks WHERE content_hash = ?1 AND path != ?2 COLLATE NOCASE",
        params![hash, track.path],
        |row| row.get(0),
    )
    .ok()
}

/// Update MusicBrainz Recording ID and/or genre for a track.
/// Uses COALESCE so that passing `None` preserves the existing DB value.
pub fn update_track_mb_data(
    conn: &Connection,
    track_id: i64,
    mbid: Option<&str>,
    genre: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE tracks
         SET musicbrainz_recording_id = COALESCE(?1, musicbrainz_recording_id),
             genre                    = COALESCE(?2, genre)
         WHERE id = ?3",
        params![mbid, genre, track_id],
    )?;
    Ok(())
}

/// Delete a track from the database by ID
pub fn delete_track(conn: &Connection, track_id: i64) -> Result<bool> {
    let deleted = conn.execute("DELETE FROM tracks WHERE id = ?1", params![track_id])?;
    Ok(deleted > 0)
}

/// Get a track by its ID
pub fn get_track_by_id(conn: &Connection, track_id: i64) -> Result<Option<Track>> {
    let track = conn.query_row(
        "SELECT id, path, title, artist, album, track_number, duration, album_id, format, bitrate, source_type, cover_url, external_id, local_src, track_cover, track_cover_path, disc_number, metadata_json, date_added
         FROM tracks WHERE id = ?1",
        params![track_id],
        |row| {
            Ok(Track {
                id: row.get(0)?,
                path: row.get(1)?,
                title: row.get(2)?,
                artist: row.get(3)?,
                album: row.get(4)?,
                track_number: row.get(5)?,
                duration: row.get(6)?,
                album_id: row.get(7)?,
                format: row.get(8)?,
                bitrate: row.get(9)?,
                source_type: row.get(10)?,
                cover_url: row.get(11)?,
                external_id: row.get(12)?,
                local_src: row.get(13)?,
                track_cover: row.get(14)?,
                track_cover_path: row.get(15)?,
                disc_number: row.get(16)?,
                metadata_json: row.get(17)?,
                date_added: row.get(18)?,
                artists: Vec::new(),
            })
        },
    )
    .optional()?;

    let mut track = track;
    if let Some(ref mut t) = track {
        artists::attach_artists(conn, std::slice::from_mut(t))?;
    }
    Ok(track)
}

/// Delete an album and all its associated tracks
pub fn delete_album(conn: &Connection, album_id: i64) -> Result<bool> {
    // Delete tracks first (foreign key relationship)
    conn.execute("DELETE FROM tracks WHERE album_id = ?1", params![album_id])?;

    // Then delete the album
    let deleted = conn.execute("DELETE FROM albums WHERE id = ?1", params![album_id])?;

    Ok(deleted > 0)
}

// ─── FTS5 search ──────────────────────────────────────────────────────────────

/// Initialize FTS5 virtual table for searching
pub fn init_fts(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS tracks_fts USING fts5(
            title, 
            artist, 
            album, 
            content='tracks', 
            content_rowid='id'
        );

        -- Triggers to keep tracks FTS in sync
        CREATE TRIGGER IF NOT EXISTS tracks_ai AFTER INSERT ON tracks BEGIN
            INSERT INTO tracks_fts(rowid, title, artist, album) VALUES (new.id, new.title, new.artist, new.album);
        END;
        CREATE TRIGGER IF NOT EXISTS tracks_ad AFTER DELETE ON tracks BEGIN
            INSERT INTO tracks_fts(tracks_fts, rowid, title, artist, album) VALUES('delete', old.id, old.title, old.artist, old.album);
        END;
        CREATE TRIGGER IF NOT EXISTS tracks_au AFTER UPDATE ON tracks BEGIN
            INSERT INTO tracks_fts(tracks_fts, rowid, title, artist, album) VALUES('delete', old.id, old.title, old.artist, old.album);
            INSERT INTO tracks_fts(rowid, title, artist, album) VALUES (new.id, new.title, new.artist, new.album);
        END;"
    )?;

    Ok(())
}

/// search tracks using FTS5. called by the provider so it can resolve URLs before returning
pub fn search_tracks(conn: &Connection, query: &str, limit: i32, offset: i32) -> Result<Vec<Track>> {
    let fts_query = match build_fts_query(query) {
        Some(q) => q,
        None => return Ok(vec![]),
    };
    let sql = format!(
        "SELECT id, path, title, artist, album, track_number, duration, album_id, format,
                bitrate, source_type, cover_url, external_id, local_src, track_cover_path,
                disc_number, metadata_json, date_added
         FROM tracks
         WHERE id IN (SELECT rowid FROM tracks_fts WHERE tracks_fts MATCH ?1)
         ORDER BY artist COLLATE NOCASE, album COLLATE NOCASE, COALESCE(disc_number, 1), COALESCE(track_number, 2147483647), title COLLATE NOCASE
         LIMIT {} OFFSET {}",
        limit, offset
    );
    let mut stmt = conn.prepare(&sql)?;
    let tracks = stmt
        .query_map(params![fts_query], |row| {
            Ok(Track {
                id: row.get(0)?,
                path: row.get(1)?,
                title: row.get(2)?,
                artist: row.get(3)?,
                album: row.get(4)?,
                track_number: row.get(5)?,
                duration: row.get(6)?,
                album_id: row.get(7)?,
                format: row.get(8)?,
                bitrate: row.get(9)?,
                source_type: row.get(10)?,
                cover_url: row.get(11)?,
                external_id: row.get(12)?,
                local_src: row.get(13)?,
                track_cover: None,
                track_cover_path: row.get(14)?,
                disc_number: row.get(15)?,
                metadata_json: row.get(16)?,
                date_added: row.get(17)?,
                artists: Vec::new(),
            })
        })?
        .collect::<Result<Vec<_>>>()?;
    let mut tracks = tracks;
    artists::attach_artists(conn, &mut tracks)?;
    Ok(tracks)
}
/// albums, artists, and playlists.called from search_library after the provider
/// has done its own track search (local FTS5 or remote)
pub fn search_related(
    conn: &Connection,
    query: &str,
    track_ids: &[i64],
) -> Result<(Vec<Album>, Vec<Artist>, Vec<Playlist>)> {
    if track_ids.is_empty() {
        return Ok((vec![], vec![], vec![]));
    }

    let placeholders = track_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");

    // albums and artists are derived from track_ids which is already bounded to 100, so no separate limit needed
    let album_sql = format!(
        "SELECT DISTINCT a.id, a.name, a.artist, a.art_path
         FROM albums a INNER JOIN tracks t ON t.album_id = a.id
         WHERE t.id IN ({})
         ORDER BY a.artist, a.name",
        placeholders
    );
    let mut album_stmt = conn.prepare(&album_sql)?;
    let albums = album_stmt
        .query_map(rusqlite::params_from_iter(track_ids.iter()), |row| {
            Ok(Album {
                id: row.get(0)?,
                name: row.get(1)?,
                artist: row.get(2)?,
                art_data: None,
                art_path: row.get(3)?,
                artists: Vec::new(),
                last_modified: None,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    let artist_sql = format!(
        "SELECT ar.name, COUNT(DISTINCT ta.track_id) as track_count, COUNT(DISTINCT t.album_id) as album_count
         FROM artists ar
         INNER JOIN track_artists ta ON ta.artist_id = ar.id
         INNER JOIN tracks t ON t.id = ta.track_id
         WHERE t.id IN ({})
         GROUP BY ar.id ORDER BY ar.name COLLATE NOCASE",
        placeholders
    );
    let mut artist_stmt = conn.prepare(&artist_sql)?;
    let artists = artist_stmt
        .query_map(rusqlite::params_from_iter(track_ids.iter()), |row| {
            Ok(Artist {
                name: row.get(0)?,
                track_count: row.get(1)?,
                album_count: row.get(2)?,
                last_modified: None,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    // playlists: UNION of track-membership and direct name match
    let like_tokens = build_like_tokens(query);
    
    let name_conditions = if like_tokens.is_empty() {
        "1=0".to_string()
    } else {
        like_tokens
            .iter()
            .map(|_| "LOWER(p2.name) LIKE ?")
            .collect::<Vec<_>>()
            .join(" AND ")
    };
    
    let playlist_sql = format!(
        "SELECT DISTINCT p.id, p.name, p.cover_url, p.created_at, p.folder_path
            FROM playlists p
            INNER JOIN playlist_tracks pt ON p.id = pt.playlist_id
            WHERE pt.track_id IN ({})
            UNION
            SELECT DISTINCT p2.id, p2.name, p2.cover_url, p2.created_at, p2.folder_path
            FROM playlists p2 WHERE {}
            ORDER BY name",
        placeholders, name_conditions
    );
    
    let mut playlist_stmt = conn.prepare(&playlist_sql)?;
    let playlists = playlist_stmt
        .query_map(
            rusqlite::params_from_iter(
                track_ids.iter().map(|id| id as &dyn rusqlite::ToSql)
                    .chain(like_tokens.iter().map(|t| t as &dyn rusqlite::ToSql))
            ),
            |row| Ok(Playlist {
                id: row.get(0)?,
                name: row.get(1)?,
                cover_url: row.get(2)?,
                created_at: row.get(3)?,
                folder_path: row.get(4)?,
            }),
        )?
        .collect::<Result<Vec<_>>>()?;

    Ok((albums, artists, playlists))
}

// ─── Track getters ────────────────────────────────────────────────────────────

/// Get paginated tracks
pub fn get_tracks_paginated(conn: &Connection, limit: i32, offset: i32) -> Result<Vec<Track>> {
    let mut stmt = conn.prepare(
        "SELECT id, path, title, artist, album, track_number, duration, album_id, format, bitrate, source_type, cover_url, external_id, local_src, track_cover_path, disc_number, metadata_json, date_added 
         FROM tracks 
         ORDER BY artist COLLATE NOCASE, album COLLATE NOCASE, COALESCE(disc_number, 1), COALESCE(track_number, 2147483647), title COLLATE NOCASE
         LIMIT ?1 OFFSET ?2",
    )?;

    let mut tracks = stmt
        .query_map(params![limit, offset], |row| {
            Ok(Track {
                id: row.get(0)?,
                path: row.get(1)?,
                title: row.get(2)?,
                artist: row.get(3)?,
                album: row.get(4)?,
                track_number: row.get(5)?,
                duration: row.get(6)?,
                album_id: row.get(7)?,
                format: row.get(8)?,
                bitrate: row.get(9)?,
                source_type: row.get(10)?,
                cover_url: row.get(11)?,
                external_id: row.get(12)?,
                local_src: row.get(13)?,
                track_cover: None,
                track_cover_path: row.get(14)?,
                disc_number: row.get(15)?,
                metadata_json: row.get(16)?,
                date_added: row.get(17)?,
                artists: Vec::new(),
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    artists::attach_artists(conn, &mut tracks)?;
    Ok(tracks)
}

/// Fetch full Track rows (without inline cover blobs) for a specific list of track IDs.
/// Chunked to stay well under SQLite's bind parameter limit.
pub fn get_tracks_by_ids(conn: &Connection, ids: &[i64]) -> Result<Vec<Track>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut tracks: Vec<Track> = Vec::with_capacity(ids.len());
    for chunk in ids.chunks(500) {
        let placeholders = chunk.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT id, path, title, artist, album, track_number, duration, album_id, format, bitrate, source_type, cover_url, external_id, local_src, track_cover_path, disc_number, metadata_json, date_added              FROM tracks WHERE id IN ({})              ORDER BY disc_number, track_number, title, path",
            placeholders
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |row| {
            Ok(Track {
                id: row.get(0)?,
                path: row.get(1)?,
                title: row.get(2)?,
                artist: row.get(3)?,
                album: row.get(4)?,
                track_number: row.get(5)?,
                duration: row.get(6)?,
                album_id: row.get(7)?,
                format: row.get(8)?,
                bitrate: row.get(9)?,
                source_type: row.get(10)?,
                cover_url: row.get(11)?,
                external_id: row.get(12)?,
                local_src: row.get(13)?,
                track_cover: None,
                track_cover_path: row.get(14)?,
                disc_number: row.get(15)?,
                metadata_json: row.get(16)?,
                date_added: row.get(17)?,
                artists: Vec::new(),
            })
        })?;
        for row in rows {
            tracks.push(row?);
        }
    }
    artists::attach_artists(conn, &mut tracks)?;
    Ok(tracks)
}

/// Get all tracks WITH cover data (slow, for migration only)
pub fn get_all_tracks(conn: &Connection) -> Result<Vec<Track>> {
    let query_start = Instant::now();
    println!("[DB] get_all_tracks: Preparing query...");

    let mut stmt = conn.prepare(
        "SELECT id, path, title, artist, album, track_number, duration, album_id, format, bitrate, source_type, cover_url, external_id, local_src, track_cover, track_cover_path, disc_number, metadata_json, date_added 
         FROM tracks ORDER BY artist COLLATE NOCASE, album COLLATE NOCASE, COALESCE(disc_number, 1), COALESCE(track_number, 2147483647), title COLLATE NOCASE",
    )?;

    let prepare_time = query_start.elapsed();
    println!("[DB] get_all_tracks: Query prepared in {:?}", prepare_time);

    let map_start = Instant::now();
    let mut tracks = stmt
        .query_map([], |row| {
            Ok(Track {
                id: row.get(0)?,
                path: row.get(1)?,
                title: row.get(2)?,
                artist: row.get(3)?,
                album: row.get(4)?,
                track_number: row.get(5)?,
                duration: row.get(6)?,
                album_id: row.get(7)?,
                format: row.get(8)?,
                bitrate: row.get(9)?,
                source_type: row.get(10)?,
                cover_url: row.get(11)?,
                external_id: row.get(12)?,
                local_src: row.get(13)?,
                track_cover: row.get(14)?,
                track_cover_path: row.get(15)?,
                disc_number: row.get(16)?,
                metadata_json: row.get(17)?,
                date_added: row.get(18)?,
                artists: Vec::new(),
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    let _map_time = map_start.elapsed();
    let total_time = query_start.elapsed();

    println!(
        "[DB] get_all_tracks: Fetched {} tracks in {:?}",
        tracks.len(),
        total_time
    );

    artists::attach_artists(conn, &mut tracks)?;
    Ok(tracks)
}

/// Get all tracks WITHOUT any cover data (fast)
pub fn get_all_tracks_lightweight(conn: &Connection) -> Result<Vec<Track>> {
    let query_start = Instant::now();
    println!("[DB] get_all_tracks_lightweight: Preparing query...");

    let mut stmt = conn.prepare(
        "SELECT id, path, title, artist, album, track_number, duration, album_id, format, bitrate, source_type, cover_url, external_id, local_src, disc_number, metadata_json, date_added 
         FROM tracks ORDER BY artist COLLATE NOCASE, album COLLATE NOCASE, COALESCE(disc_number, 1), COALESCE(track_number, 2147483647), title COLLATE NOCASE",
    )?;

    let prepare_time = query_start.elapsed();
    println!(
        "[DB] get_all_tracks_lightweight: Query prepared in {:?}",
        prepare_time
    );

    let map_start = Instant::now();
    let mut tracks = stmt
        .query_map([], |row| {
            Ok(Track {
                id: row.get(0)?,
                path: row.get(1)?,
                title: row.get(2)?,
                artist: row.get(3)?,
                album: row.get(4)?,
                track_number: row.get(5)?,
                duration: row.get(6)?,
                album_id: row.get(7)?,
                format: row.get(8)?,
                bitrate: row.get(9)?,
                source_type: row.get(10)?,
                cover_url: row.get(11)?,
                external_id: row.get(12)?,
                local_src: row.get(13)?,
                track_cover: None,
                track_cover_path: None,
                disc_number: row.get(14)?,
                metadata_json: row.get(15)?,
                date_added: row.get(16)?,
                artists: Vec::new(),
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    let map_time = map_start.elapsed();
    let total_time = query_start.elapsed();

    println!(
        "[DB] get_all_tracks_lightweight: Fetched {} tracks in {:?} (prepare: {:?}, map: {:?})",
        tracks.len(),
        total_time,
        prepare_time,
        map_time
    );

    artists::attach_artists(conn, &mut tracks)?;
    Ok(tracks)
}

/// Get all tracks WITH cover paths only (fast, for on-demand loading)
/// every track's file path only
/// used by bulk filesystem operations (e.g. sweeping sidecar lyrics files)
pub fn get_all_track_paths(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT path FROM tracks")?;
    let paths = stmt
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>>>()?;
    Ok(paths)
}

pub fn get_all_tracks_with_paths(conn: &Connection) -> Result<Vec<Track>> {
    let query_start = Instant::now();

    let mut stmt = conn.prepare(
        "SELECT id, path, title, artist, album, track_number, duration, album_id, format, bitrate, source_type, cover_url, external_id, local_src, track_cover_path, disc_number, metadata_json, date_added 
         FROM tracks ORDER BY artist COLLATE NOCASE, album COLLATE NOCASE, COALESCE(disc_number, 1), COALESCE(track_number, 2147483647), title COLLATE NOCASE",
    )?;

    let mut tracks = stmt
        .query_map([], |row| {
            Ok(Track {
                id: row.get(0)?,
                path: row.get(1)?,
                title: row.get(2)?,
                artist: row.get(3)?,
                album: row.get(4)?,
                track_number: row.get(5)?,
                duration: row.get(6)?,
                album_id: row.get(7)?,
                format: row.get(8)?,
                bitrate: row.get(9)?,
                source_type: row.get(10)?,
                cover_url: row.get(11)?,
                external_id: row.get(12)?,
                local_src: row.get(13)?,
                track_cover: None,
                track_cover_path: row.get(14)?,
                disc_number: row.get(15)?,
                metadata_json: row.get(16)?,
                date_added: row.get(17)?,
                artists: Vec::new(),
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    let total_time = query_start.elapsed();
    println!(
        "[DB] get_all_tracks_with_paths: Fetched {} tracks in {:?}",
        tracks.len(),
        total_time
    );

    artists::attach_artists(conn, &mut tracks)?;
    Ok(tracks)
}

/// Get single track cover path
pub fn get_track_cover_path(conn: &Connection, track_id: i64) -> Result<Option<String>> {
    conn.query_row(
        "SELECT track_cover_path FROM tracks WHERE id = ?1",
        [track_id],
        |row| row.get(0),
    )
    .optional()
}

/// Get batch cover paths efficiently
pub fn get_batch_cover_paths(conn: &Connection, track_ids: &[i64]) -> Result<HashMap<i64, String>> {
    if track_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let placeholders: Vec<String> = track_ids.iter().map(|_| "?".to_string()).collect();
    let query = format!(
        "SELECT id, track_cover_path FROM tracks WHERE id IN ({}) AND track_cover_path IS NOT NULL",
        placeholders.join(",")
    );

    let mut stmt = conn.prepare(&query)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(track_ids.iter()), |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;

    let mut map = HashMap::new();
    for row in rows {
        let (id, path) = row?;
        map.insert(id, path);
    }

    Ok(map)
}

/// Update track cover path
pub fn update_track_cover_path(conn: &Connection, track_id: i64, path: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE tracks SET track_cover_path = ?1 WHERE id = ?2",
        params![path, track_id],
    )?;
    Ok(())
}

/// Update album art path
pub fn update_album_art_path(conn: &Connection, album_id: i64, path: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE albums SET art_path = ?1 WHERE id = ?2",
        params![path, album_id],
    )?;
    Ok(())
}

pub fn update_track_after_download(
    conn: &Connection,
    track_id: i64,
    local_path: &str,
) -> Result<()> {
    conn.execute(
        "UPDATE tracks SET path = ?1, local_src = ?1, source_type = 'local' WHERE id = ?2",
        params![local_path, track_id],
    )?;
    Ok(())
}

pub fn update_track_cover_url(
    conn: &Connection,
    track_id: i64,
    cover_url: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE tracks SET cover_url = ?1 WHERE id = ?2",
        params![cover_url, track_id],
    )?;
    Ok(())
}

/// clear covers that were auto-fetched online and return the affected track ids
///
/// 'cover_url' is shared with streaming/plugin/Discord data,
/// so only rows where it can only have come from the auto-fetcher are touched:
/// 1. local-file tracks (source_type NULL/local)
/// 2. not downloaded streaming tracks (no external_id, whose cover_url is legitimate)
/// 3. with no cover of their own (track_cover_path/track_cover), which is exactly the condition under which the auto-fetcher runs
/// this also leaves Discord's cached upload URLs alone, since those are only stored for tracks that have a cover file
pub fn clear_fetched_cover_urls(conn: &Connection) -> Result<Vec<i64>> {
    const WHERE_FETCHED: &str = "cover_url IS NOT NULL AND cover_url != ''
        AND (source_type IS NULL OR source_type = 'local')
        AND (external_id IS NULL OR external_id = '')
        AND (track_cover_path IS NULL OR track_cover_path = '')
        AND (track_cover IS NULL OR track_cover = '')";

    let ids: Vec<i64> = {
        let mut stmt = conn.prepare(&format!("SELECT id FROM tracks WHERE {}", WHERE_FETCHED))?;
        let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
        rows.collect::<Result<Vec<i64>>>()?
    };

    if !ids.is_empty() {
        conn.execute(
            &format!("UPDATE tracks SET cover_url = NULL WHERE {}", WHERE_FETCHED),
            [],
        )?;
    }

    Ok(ids)
}

pub fn update_track_duration(conn: &Connection, track_id: i64, duration: i64) -> Result<()> {
    conn.execute(
        "UPDATE tracks SET duration = ?1 WHERE id = ?2 AND (duration IS NULL OR duration = 0)",
        params![duration, track_id],
    )?;
    Ok(())
}

pub fn update_track_audio_info(
    conn: &Connection,
    track_id: i64,
    format: Option<&str>,
    bitrate: Option<i32>,
) -> Result<()> {
    conn.execute(
        "UPDATE tracks
         SET format = COALESCE(NULLIF(?1, ''), format),
             bitrate = CASE WHEN bitrate IS NULL OR bitrate = 0 THEN COALESCE(?2, bitrate) ELSE bitrate END
         WHERE id = ?3",
        params![format, bitrate, track_id],
    )?;
    Ok(())
}

pub fn update_local_src(conn: &Connection, track_id: i64, local_src: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE tracks SET local_src = ?1 WHERE id = ?2",
        params![local_src, track_id],
    )?;
    Ok(())
}

#[derive(Debug, Default, Clone)]
pub struct TrackMetadataPatch {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<Option<String>>,
    pub track_number: Option<Option<i32>>,
    pub disc_number: Option<Option<i32>>,
    pub duration: Option<Option<i32>>,
    pub cover_url: Option<Option<String>>,
    pub metadata_json: Option<Option<String>>,
}

/// Update editable metadata fields on a track, keeping album linkage and
/// `track_artists` relational rows in sync.
pub fn update_track_metadata(
    conn: &Connection,
    track_id: i64,
    patch: &TrackMetadataPatch,
) -> Result<Option<Track>> {
    let Some(existing) = get_track_by_id(conn, track_id)? else {
        return Ok(None);
    };

    let next_title = patch.title.as_deref().map(str::trim).filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(existing.title.clone());
    let next_artist = patch.artist.as_deref().map(str::trim).filter(|s| !s.is_empty())
        .map(str::to_string)
        .or(existing.artist.clone());
    let next_album = match &patch.album {
        Some(Some(a)) => {
            let trimmed = a.trim();
            if trimmed.is_empty() { None } else { Some(trimmed.to_string()) }
        }
        Some(None) => None,
        None => existing.album.clone(),
    };
    let next_track_number = patch.track_number.unwrap_or(existing.track_number);
    let next_disc_number = patch.disc_number.unwrap_or(existing.disc_number);
    let next_duration = patch.duration.unwrap_or(existing.duration);
    let next_cover_url = match &patch.cover_url {
        Some(Some(u)) => {
            let trimmed = u.trim();
            if trimmed.is_empty() { None } else { Some(trimmed.to_string()) }
        }
        Some(None) => None,
        None => existing.cover_url.clone(),
    };
    let next_metadata_json = {
        // Preserve immutable `_tech` audio properties from existing metadata_json so tag edits never wipe them
        let existing_tech = existing
            .metadata_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(raw).ok())
            .and_then(|m| m.get("_tech").cloned());

        let base_json = match &patch.metadata_json {
            Some(v) => v.clone(),
            None => existing.metadata_json.clone(),
        };
        let mut map: serde_json::Map<String, serde_json::Value> = base_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(raw).ok())
            .unwrap_or_default();

        if !map.contains_key("_tech") {
            if let Some(tech) = existing_tech {
                map.insert("_tech".to_string(), tech);
            }
        }

        if patch.title.is_some() {
            if let Some(ref t) = next_title {
                map.insert("TrackTitle".to_string(), serde_json::Value::String(t.clone()));
            }
        }
        if patch.artist.is_some() {
            if let Some(ref a) = next_artist {
                map.insert("TrackArtist".to_string(), serde_json::Value::String(a.clone()));
            }
        }
        if patch.album.is_some() {
            match next_album {
                Some(ref a) => {
                    map.insert("AlbumTitle".to_string(), serde_json::Value::String(a.clone()));
                }
                None => {
                    map.remove("AlbumTitle");
                }
            }
        }
        if patch.track_number.is_some() {
            match next_track_number {
                Some(n) => {
                    map.insert("TrackNumber".to_string(), serde_json::Value::String(n.to_string()));
                }
                None => {
                    map.remove("TrackNumber");
                }
            }
        }
        if patch.disc_number.is_some() {
            match next_disc_number {
                Some(n) => {
                    map.insert("DiscNumber".to_string(), serde_json::Value::String(n.to_string()));
                }
                None => {
                    map.remove("DiscNumber");
                }
            }
        }

        if map.is_empty() {
            base_json
        } else {
            serde_json::to_string(&map).ok().or(base_json)
        }
    };

    let next_genre = crate::scanner::tags::extract_genre_from_json(next_metadata_json.as_deref());

    let next_album_id = if patch.album.is_some() || patch.artist.is_some() {
        match next_album.as_deref() {
            Some(album_name) => Some(get_or_create_album(
                conn,
                album_name,
                next_artist.as_deref(),
                None,
                None,
            )?),
            None => None,
        }
    } else {
        existing.album_id
    };

    conn.execute(
        "UPDATE tracks
         SET title = ?1,
             artist = ?2,
             album = ?3,
             album_id = ?4,
             track_number = ?5,
             disc_number = ?6,
             duration = ?7,
             cover_url = ?8,
             metadata_json = ?9,
             genre = COALESCE(?10, genre)
         WHERE id = ?11",
        params![
            next_title,
            next_artist,
            next_album,
            next_album_id,
            next_track_number,
            next_disc_number,
            next_duration,
            next_cover_url,
            next_metadata_json,
            next_genre,
            track_id
        ],
    )?;

    if patch.artist.is_some() {
        super::artists::sync_track_artists_for_track(conn, track_id, next_artist.as_deref())?;
    }

    if existing.album_id != next_album_id {
        if let Some(old_album_id) = existing.album_id {
            let _ = conn.execute(
                "DELETE FROM albums WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM tracks WHERE album_id = ?1)",
                params![old_album_id],
            );
        }
    }

    get_track_by_id(conn, track_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::schema::init_schema;

    #[test]
    fn update_track_metadata_updates_fields_album_and_artists() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();

        let (track_id, _) = insert_or_update_track(
            &conn,
            &TrackInsert {
                path: "/music/song.mp3".to_string(),
                title: Some("Old Title".to_string()),
                artist: Some("Old Artist".to_string()),
                album: Some("Old Album".to_string()),
                album_artist: None,
                track_number: Some(1),
                duration: Some(180),
                album_art: None,
                track_cover: None,
                format: Some("mp3".to_string()),
                bitrate: Some(320),
                source_type: Some("local".to_string()),
                cover_url: None,
                external_id: None,
                content_hash: None,
                local_src: None,
                musicbrainz_recording_id: None,
                disc_number: Some(1),
                metadata_json: None,
                file_id: None,
                mtime: None,
                size: None,
            },
        )
        .unwrap();

        let updated = update_track_metadata(
            &conn,
            track_id,
            &TrackMetadataPatch {
                title: Some("New Title".to_string()),
                artist: Some("Artist A & Artist B".to_string()),
                album: Some(Some("New Album".to_string())),
                track_number: Some(Some(3)),
                disc_number: Some(Some(2)),
                metadata_json: Some(Some("{\"bpm\":128}".to_string())),
                ..Default::default()
            },
        )
        .unwrap()
        .expect("track should exist");

        assert_eq!(updated.title.as_deref(), Some("New Title"));
        assert_eq!(updated.artist.as_deref(), Some("Artist A & Artist B"));
        assert_eq!(updated.album.as_deref(), Some("New Album"));
        assert_eq!(updated.track_number, Some(3));
        assert_eq!(updated.disc_number, Some(2));
        let parsed: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(updated.metadata_json.as_deref().unwrap()).unwrap();
        assert_eq!(parsed.get("bpm").and_then(|v| v.as_i64()), Some(128));
        assert_eq!(parsed.get("TrackTitle").and_then(|v| v.as_str()), Some("New Title"));
        assert_eq!(parsed.get("AlbumTitle").and_then(|v| v.as_str()), Some("New Album"));
        assert_eq!(parsed.get("TrackNumber").and_then(|v| v.as_str()), Some("3"));
        assert_eq!(parsed.get("DiscNumber").and_then(|v| v.as_str()), Some("2"));
        assert!(updated.album_id.is_some());
        assert_eq!(updated.artists.len(), 2);
    }

    #[test]
    fn update_track_metadata_preserves_tech_and_updates_genre() {
        let conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();

        let (track_id, _) = insert_or_update_track(
            &conn,
            &TrackInsert {
                path: "/music/hires.flac".to_string(),
                title: Some("Track".to_string()),
                artist: Some("Artist".to_string()),
                album: Some("Album".to_string()),
                album_artist: None,
                track_number: Some(1),
                duration: Some(200),
                album_art: None,
                track_cover: None,
                format: Some("FLAC".to_string()),
                bitrate: Some(2500),
                source_type: Some("local".to_string()),
                cover_url: None,
                external_id: None,
                content_hash: None,
                local_src: None,
                musicbrainz_recording_id: None,
                disc_number: None,
                metadata_json: Some(
                    "{\"Genre\":\"Jazz\",\"_tech\":{\"sample_rate\":96000,\"bit_depth\":24}}"
                        .to_string(),
                ),
                file_id: None,
                mtime: None,
                size: None,
            },
        )
        .unwrap();

        let updated = update_track_metadata(
            &conn,
            track_id,
            &TrackMetadataPatch {
                metadata_json: Some(Some(
                    "{\"Genre\":\"Fusion\",\"Rating\":\"5\",\"EVENT\":\"Tokyo Jazz\"}".to_string(),
                )),
                ..Default::default()
            },
        )
        .unwrap()
        .expect("track should exist");

        let parsed: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(updated.metadata_json.as_deref().unwrap()).unwrap();
        assert_eq!(parsed.get("Rating").and_then(|v| v.as_str()), Some("5"));
        assert_eq!(parsed.get("EVENT").and_then(|v| v.as_str()), Some("Tokyo Jazz"));
        assert_eq!(
            parsed
                .get("_tech")
                .and_then(|t| t.get("sample_rate"))
                .and_then(|v| v.as_u64()),
            Some(96000)
        );
        let db_genre: Option<String> = conn
            .query_row("SELECT genre FROM tracks WHERE id = ?1", [track_id], |r| r.get(0))
            .unwrap();
        assert_eq!(db_genre.as_deref(), Some("Fusion"));
    }
}
