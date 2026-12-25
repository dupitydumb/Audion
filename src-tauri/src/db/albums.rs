// Albums and Artists query helpers
use rusqlite::{params, Connection, OptionalExtension, Result};
use std::time::Instant;

use super::models::{Album, Artist, Track};
use super::artists::{attach_artists, attach_album_artists};

/// Get album art path
pub fn get_album_art_path(conn: &Connection, album_id: i64) -> Result<Option<String>> {
    conn.query_row(
        "SELECT art_path FROM albums WHERE id = ?1",
        [album_id],
        |row| row.get(0),
    )
    .optional()
}

/// Get all albums WITH art data (slow, for migration only)
pub fn get_all_albums(conn: &Connection) -> Result<Vec<Album>> {
    let query_start = Instant::now();

    let mut stmt = conn
        .prepare("SELECT id, name, artist, art_data, art_path FROM albums ORDER BY artist COLLATE NOCASE, name COLLATE NOCASE")?;

    let albums = stmt
        .query_map([], |row| {
            Ok(Album {
                id: row.get(0)?,
                name: row.get(1)?,
                artist: row.get(2)?,
                art_data: row.get(3)?,
                art_path: row.get(4)?,
            artists: Vec::new(),
            last_modified: None,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    let mut albums = albums;
    attach_album_artists(conn, &mut albums)?;

    let total_time = query_start.elapsed();
    println!(
        "[DB] get_all_albums: Fetched {} albums in {:?}",
        albums.len(),
        total_time
    );

    Ok(albums)
}

/// Get all albums WITHOUT art data (fast)
pub fn get_all_albums_lightweight(conn: &Connection) -> Result<Vec<Album>> {
    let query_start = Instant::now();

    let mut stmt = conn.prepare("SELECT id, name, artist FROM albums ORDER BY artist COLLATE NOCASE, name COLLATE NOCASE")?;

    let albums = stmt
        .query_map([], |row| {
            Ok(Album {
                id: row.get(0)?,
                name: row.get(1)?,
                artist: row.get(2)?,
                art_data: None,
                art_path: None,
            artists: Vec::new(),
            last_modified: None,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    let mut albums = albums;
    attach_album_artists(conn, &mut albums)?;

    let total_time = query_start.elapsed();
    println!(
        "[DB] get_all_albums_lightweight: Fetched {} albums in {:?}",
        albums.len(),
        total_time
    );

    Ok(albums)
}

/// Get all albums WITH paths only (for on-demand loading)
pub fn get_all_albums_with_paths(conn: &Connection) -> Result<Vec<Album>> {
    let query_start = Instant::now();

    let mut stmt = conn.prepare(
        "SELECT albums.id, albums.name, albums.artist, albums.art_path, tm.last_modified
         FROM albums
         LEFT JOIN (
             SELECT album_id, MAX(COALESCE(mtime, CAST(strftime('%s', date_added) AS INTEGER) * 1000)) AS last_modified
             FROM tracks
             GROUP BY album_id
         ) tm ON tm.album_id = albums.id
         ORDER BY albums.artist COLLATE NOCASE, albums.name COLLATE NOCASE",
    )?;

    let albums = stmt
        .query_map([], |row| {
            Ok(Album {
                id: row.get(0)?,
                name: row.get(1)?,
                artist: row.get(2)?,
                art_data: None,
                art_path: row.get(3)?,
            artists: Vec::new(),
            last_modified: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    let mut albums = albums;
    attach_album_artists(conn, &mut albums)?;

    let total_time = query_start.elapsed();
    println!(
        "[DB] get_all_albums_with_paths: Fetched {} albums in {:?}",
        albums.len(),
        total_time
    );

    Ok(albums)
}

/// Get paginated albums
pub fn get_albums_paginated(conn: &Connection, limit: i32, offset: i32) -> Result<Vec<Album>> {
    let query_start = Instant::now();

    let mut stmt = conn.prepare(
        "SELECT albums.id, albums.name, albums.artist, albums.art_path, tm.last_modified
         FROM albums
         LEFT JOIN (
             SELECT album_id, MAX(COALESCE(mtime, CAST(strftime('%s', date_added) AS INTEGER) * 1000)) AS last_modified
             FROM tracks
             GROUP BY album_id
         ) tm ON tm.album_id = albums.id
         ORDER BY albums.artist COLLATE NOCASE, albums.name COLLATE NOCASE
         LIMIT ?1 OFFSET ?2",
    )?;

    let albums = stmt
        .query_map(params![limit, offset], |row| {
            Ok(Album {
                id: row.get(0)?,
                name: row.get(1)?,
                artist: row.get(2)?,
                art_data: None,
                art_path: row.get(3)?,
            artists: Vec::new(),
            last_modified: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    let mut albums = albums;
    attach_album_artists(conn, &mut albums)?;

    let total_time = query_start.elapsed();
    println!(
        "[DB] get_albums_paginated: Fetched {} albums (limit: {}, offset: {}) in {:?}",
        albums.len(),
        limit,
        offset,
        total_time
    );

    Ok(albums)
}

pub fn get_all_artists(conn: &Connection) -> Result<Vec<Artist>> {
    let query_start = Instant::now();

    // grouped via track_artists rather than GROUP BY tracks.artist
    // to support multiple artists and not create separate artist strings for each track with multiple artists
    let mut stmt = conn.prepare(
        "SELECT a.name, COUNT(DISTINCT ta.track_id) as track_count, COUNT(DISTINCT t.album_id) as album_count,
                MAX(COALESCE(t.mtime, CAST(strftime('%s', t.date_added) AS INTEGER) * 1000)) as last_modified
         FROM artists a
         JOIN track_artists ta ON ta.artist_id = a.id
         JOIN tracks t ON t.id = ta.track_id
         GROUP BY a.id
         ORDER BY a.name COLLATE NOCASE",
    )?;

    let artists = stmt
        .query_map([], |row| {
            Ok(Artist {
                name: row.get(0)?,
                track_count: row.get(1)?,
                album_count: row.get(2)?,
                last_modified: row.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    let total_time = query_start.elapsed();
    println!(
        "[DB] get_all_artists: Fetched {} artists in {:?}",
        artists.len(),
        total_time
    );

    Ok(artists)
}

/// name-scoped album search, for chip-scoped browsing (e.g. android auto library search)
/// plain LIKE match on the album name, not a fts5 index like search_tracks
pub fn search_albums_by_name(conn: &Connection, query: &str, limit: i32) -> Result<Vec<Album>> {
    let pattern = format!("%{}%", query);
    let mut stmt = conn.prepare(
        "SELECT id, name, artist, art_path
         FROM albums WHERE name LIKE ?1 COLLATE NOCASE
         ORDER BY name COLLATE NOCASE
         LIMIT ?2",
    )?;
    let albums = stmt
        .query_map(params![pattern, limit], |row| {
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
    Ok(albums)
}

/// name-scoped artist search, same use case as search_albums_by_name
pub fn search_artists_by_name(conn: &Connection, query: &str, limit: i32) -> Result<Vec<Artist>> {
    let pattern = format!("%{}%", query);
    let mut stmt = conn.prepare(
        "SELECT a.name, COUNT(DISTINCT ta.track_id) as track_count, COUNT(DISTINCT t.album_id) as album_count
         FROM artists a
         JOIN track_artists ta ON ta.artist_id = a.id
         JOIN tracks t ON t.id = ta.track_id
         WHERE a.name LIKE ?1 COLLATE NOCASE
         GROUP BY a.id
         ORDER BY a.name COLLATE NOCASE
         LIMIT ?2",
    )?;
    let artists = stmt
        .query_map(params![pattern, limit], |row| {
            Ok(Artist {
                name: row.get(0)?,
                track_count: row.get(1)?,
                album_count: row.get(2)?,
                last_modified: None,
            })
        })?
        .collect::<Result<Vec<_>>>()?;
    Ok(artists)
}

pub fn get_tracks_by_album(conn: &Connection, album_id: i64) -> Result<Vec<Track>> {
    let mut stmt = conn.prepare(
        "SELECT id, path, title, artist, album, track_number, duration, album_id, format, bitrate, source_type, cover_url, external_id, local_src, track_cover, track_cover_path, disc_number, metadata_json, date_added 
         FROM tracks WHERE album_id = ?1 ORDER BY COALESCE(disc_number, 1), COALESCE(track_number, 2147483647), title COLLATE NOCASE",
    )?;

    let tracks = stmt
        .query_map([album_id], |row| {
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

    let mut tracks = tracks;
    attach_artists(conn, &mut tracks)?;
    Ok(tracks)
}

pub fn get_tracks_by_artist(conn: &Connection, artist: &str) -> Result<Vec<Track>> {
    // matches via track_artists so this returns every track the artist
    // appears on, including tracks credited to multiple artists
    let mut stmt = conn.prepare(
        "SELECT t.id, t.path, t.title, t.artist, t.album, t.track_number, t.duration, t.album_id, t.format, t.bitrate, t.source_type, t.cover_url, t.external_id, t.local_src, t.track_cover, t.track_cover_path, t.disc_number, t.metadata_json, t.date_added
         FROM tracks t
         JOIN track_artists ta ON ta.track_id = t.id
         JOIN artists a ON a.id = ta.artist_id
         WHERE a.name = ?1 COLLATE NOCASE
         ORDER BY t.album COLLATE NOCASE, COALESCE(t.disc_number, 1), COALESCE(t.track_number, 2147483647), t.title COLLATE NOCASE",
    )?;

    let tracks = stmt
        .query_map([artist], |row| {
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

    let mut tracks = tracks;
    super::artists::attach_artists(conn, &mut tracks)?;
    Ok(tracks)
}

pub fn get_album_by_id(conn: &Connection, album_id: i64) -> Result<Option<Album>> {
    let album = conn
        .query_row(
            "SELECT id, name, artist, art_data, art_path FROM albums WHERE id = ?1",
            [album_id],
            |row| {
                Ok(Album {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    artist: row.get(2)?,
                    art_data: row.get(3)?,
                    art_path: row.get(4)?,
                    artists: Vec::new(),
                    last_modified: None,
                })
            },
        )
        .optional()?;

    if let Some(mut album) = album {
        attach_album_artists(conn, std::slice::from_mut(&mut album))?;
        Ok(Some(album))
    } else {
        Ok(None)
    }
}

pub fn get_recently_added_albums(conn: &Connection, limit: i32) -> Result<Vec<Album>> {
    let mut stmt = conn.prepare(
        "SELECT a.id, a.name, a.artist, a.art_data, a.art_path, MAX(t.date_added) as album_date_added
         FROM albums a
         INNER JOIN tracks t ON a.id = t.album_id
         GROUP BY a.id
         ORDER BY album_date_added DESC
         LIMIT ?1",
    )?;

    let albums = stmt
        .query_map(params![limit], |row| {
            Ok(Album {
                id: row.get(0)?,
                name: row.get(1)?,
                artist: row.get(2)?,
                art_data: row.get(3)?,
                art_path: row.get(4)?,
            artists: Vec::new(),
            last_modified: None,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    let mut albums = albums;
    attach_album_artists(conn, &mut albums)?;

    Ok(albums)
}
