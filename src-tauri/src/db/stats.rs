// Play history, top tracks/albums/artists, stats summary
use rusqlite::{params, Connection, OptionalExtension, Result};

use super::models::{
    Album, AlbumWithCount, ArtistWithCount, DailyPlayCount, ListeningInsights, StatsSummary, Track,
    TrackAffinity, TrackWithCount,
};
use super::artists;

// ============================================================================
// Play History operations
// ============================================================================

pub fn record_play(
    conn: &Connection,
    track_id: i64,
    album_id: Option<i64>,
    duration_played: i64,
) -> Result<()> {
    // Skip ephemeral/deleted tracks that have no row in `tracks` so play_history's
    // FOREIGN KEY (track_id) constraint never fails.
    conn.execute(
        "INSERT INTO play_history (track_id, album_id, duration_played)
         SELECT ?1, ?2, ?3
         WHERE EXISTS (SELECT 1 FROM tracks WHERE id = ?1)",
        params![track_id, album_id, duration_played],
    )?;
    Ok(())
}

/// Record a local play that is also queued for sync.
/// The remote id and timestamp are fixed here so the pushed event and the local
/// row describe the same play; `played_at` uses SQLite's "YYYY-MM-DD HH:MM:SS" UTC format.
pub fn record_play_with_remote(
    conn: &Connection,
    track_id: i64,
    album_id: Option<i64>,
    duration_played: i64,
    remote_id: &str,
    played_at: &str,
) -> Result<()> {
    conn.execute(
        "INSERT INTO play_history (track_id, album_id, duration_played, played_at, remote_id)
         SELECT ?1, ?2, ?3, ?4, ?5
         WHERE EXISTS (SELECT 1 FROM tracks WHERE id = ?1)",
        params![track_id, album_id, duration_played, played_at, remote_id],
    )?;
    Ok(())
}

/// Import a play event pulled from another device.
/// Returns true when a new row was inserted, false when the play was already known.
pub fn import_play(
    conn: &Connection,
    track_id: i64,
    album_id: Option<i64>,
    duration_played: i64,
    remote_id: &str,
    played_at: &str,
) -> Result<bool> {
    let already: Option<i64> = conn
        .query_row(
            "SELECT id FROM play_history WHERE remote_id = ?1 LIMIT 1",
            params![remote_id],
            |row| row.get(0),
        )
        .optional()?;
    if already.is_some() {
        return Ok(false);
    }

    // Match a play we already recorded locally: rows from before remote ids
    // existed have remote_id NULL, and one server event can arrive under two
    // ids after an upgrade. Compare track + duration + a ±2s timestamp window.
    let existing: Option<(i64, Option<String>)> = conn
        .query_row(
            "SELECT id, remote_id FROM play_history
             WHERE track_id = ?1
               AND duration_played = ?2
               AND played_at IS NOT NULL
               AND ABS(CAST(strftime('%s', played_at) AS INTEGER)
                       - CAST(strftime('%s', ?3) AS INTEGER)) <= 2
             LIMIT 1",
            params![track_id, duration_played, played_at],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;

    if let Some((row_id, existing_remote)) = existing {
        if existing_remote.is_none() {
            conn.execute(
                "UPDATE play_history SET remote_id = ?1 WHERE id = ?2",
                params![remote_id, row_id],
            )?;
        }
        return Ok(false);
    }

    let inserted = conn.execute(
        "INSERT OR IGNORE INTO play_history (track_id, album_id, duration_played, played_at, remote_id)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![track_id, album_id, duration_played, played_at, remote_id],
    )?;
    Ok(inserted > 0)
}

pub fn get_top_tracks(conn: &Connection, limit: i32) -> Result<Vec<TrackWithCount>> {
    let mut stmt = conn.prepare(
        "SELECT t.id, t.path, t.title, t.artist, t.album, t.track_number, t.duration, t.album_id, t.format, t.bitrate, t.source_type, t.cover_url, t.external_id, t.local_src, t.track_cover_path, t.disc_number, t.metadata_json, t.date_added, COUNT(ph.id) as play_count
         FROM tracks t
         INNER JOIN play_history ph ON t.id = ph.track_id
         WHERE strftime('%Y-%m', ph.played_at) = strftime('%Y-%m', 'now')
         GROUP BY t.id
         ORDER BY play_count DESC
         LIMIT ?1",
    )?;

    let results = stmt
        .query_map(params![limit], |row| {
            Ok(TrackWithCount {
                track: Track {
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
                },
                play_count: row.get(18)?,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    Ok(results)
}

pub fn get_top_albums(conn: &Connection, limit: i32) -> Result<Vec<AlbumWithCount>> {
    let mut stmt = conn.prepare(
        "SELECT a.id, a.name, a.artist, a.art_data, a.art_path, COUNT(ph.id) as play_count
         FROM albums a
         INNER JOIN play_history ph ON a.id = ph.album_id
         WHERE ph.album_id IS NOT NULL 
         AND strftime('%Y-%m', ph.played_at) = strftime('%Y-%m', 'now')
         GROUP BY a.id
         ORDER BY play_count DESC
         LIMIT ?1",
    )?;

    let results = stmt
        .query_map(params![limit], |row| {
            Ok(AlbumWithCount {
                album: Album {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    artist: row.get(2)?,
                    art_data: row.get(3)?,
                    art_path: row.get(4)?,
                    artists: Vec::new(),
                    last_modified: None,
                },
                play_count: row.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    Ok(results)
}

pub fn get_recently_played(conn: &Connection, limit: i32) -> Result<Vec<Track>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT t.id, t.path, t.title, t.artist, t.album, t.track_number, t.duration, t.album_id, t.format, t.bitrate, t.source_type, t.cover_url, t.external_id, t.local_src, t.track_cover_path, t.disc_number, t.metadata_json, t.date_added, MAX(ph.played_at) as last_played
         FROM tracks t
         INNER JOIN play_history ph ON t.id = ph.track_id
         GROUP BY t.id
         ORDER BY last_played DESC
         LIMIT ?1",
    )?;

    let mut tracks = stmt
        .query_map(params![limit], |row| {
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

pub fn get_top_artists(conn: &Connection, limit: i32) -> Result<Vec<ArtistWithCount>> {
    let mut stmt = conn.prepare(
        "SELECT ar.name, COUNT(ph.id) as play_count
         FROM artists ar
         INNER JOIN track_artists ta ON ta.artist_id = ar.id
         INNER JOIN play_history ph ON ph.track_id = ta.track_id
         WHERE strftime('%Y-%m', ph.played_at) = strftime('%Y-%m', 'now')
         GROUP BY ar.id
         ORDER BY play_count DESC
         LIMIT ?1",
    )?;

    let results = stmt
        .query_map(params![limit], |row| {
            Ok(ArtistWithCount {
                artist: row.get(0)?,
                play_count: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    Ok(results)
}

pub fn get_stats_summary(conn: &Connection) -> Result<StatsSummary> {
    let total_plays: i64 =
        conn.query_row("SELECT COUNT(*) FROM play_history WHERE strftime('%Y-%m', played_at) = strftime('%Y-%m', 'now')", [], |row| row.get(0))?;

    let total_duration: i64 = conn.query_row(
        "SELECT COALESCE(SUM(duration_played), 0) FROM play_history WHERE strftime('%Y-%m', played_at) = strftime('%Y-%m', 'now')",
        [],
        |row| row.get(0),
    )?;

    let top_artist: Option<String> = conn
        .query_row(
            "SELECT ar.name
         FROM artists ar
         INNER JOIN track_artists ta ON ta.artist_id = ar.id
         INNER JOIN play_history ph ON ph.track_id = ta.track_id
         WHERE strftime('%Y-%m', ph.played_at) = strftime('%Y-%m', 'now')
         GROUP BY ar.id
         ORDER BY COUNT(ph.id) DESC
         LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;

    Ok(StatsSummary {
        total_plays,
        total_duration_seconds: total_duration,
        top_artist,
        top_genre: None,
    })
}

/// Listening-history signals for a set of tracks, used by Smart Shuffle.
/// Tracks with no history still get a row (play_count 0) so callers can treat
/// every requested id uniformly.
pub fn get_track_affinity(conn: &Connection, track_ids: &[i64]) -> Result<Vec<TrackAffinity>> {
    let mut out = Vec::with_capacity(track_ids.len());

    for chunk in track_ids.chunks(500) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT t.id,
                    COUNT(ph.id),
                    AVG(CASE WHEN t.duration IS NOT NULL AND t.duration > 0
                             THEN MIN(1.0, ph.duration_played * 1.0 / t.duration) END),
                    CAST(strftime('%s','now') - strftime('%s', MAX(ph.played_at)) AS INTEGER),
                    EXISTS(SELECT 1 FROM liked_tracks lt WHERE lt.track_id = t.id)
             FROM tracks t
             LEFT JOIN play_history ph ON ph.track_id = t.id
             WHERE t.id IN ({})
             GROUP BY t.id",
            placeholders
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |row| {
            Ok(TrackAffinity {
                track_id: row.get(0)?,
                play_count: row.get(1)?,
                avg_completion: row.get(2)?,
                last_played_secs_ago: row.get(3)?,
                liked: row.get::<_, i64>(4)? != 0,
            })
        })?;
        for r in rows {
            out.push(r?);
        }
    }

    Ok(out)
}

pub fn get_listening_insights(conn: &Connection, range: &str) -> Result<ListeningInsights> {
    let (norm_range, days_opt): (&str, Option<i64>) = match range {
        "7d" => ("7d", Some(7)),
        "year" => ("year", Some(365)),
        "all" => ("all", None),
        _ => ("30d", Some(30)),
    };

    let (cur_where, prev_where) = match days_opt {
        Some(days) => (
            format!("ph.played_at >= datetime('now', '-{} days')", days),
            Some(format!(
                "ph.played_at >= datetime('now', '-{} days') AND ph.played_at < datetime('now', '-{} days')",
                days * 2,
                days
            )),
        ),
        None => ("1=1".to_string(), None),
    };

    let (total_plays, total_duration_seconds): (i64, i64) = conn.query_row(
        &format!(
            "SELECT COUNT(*), COALESCE(SUM(ph.duration_played), 0) FROM play_history ph WHERE {}",
            cur_where
        ),
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;

    let (prev_plays, prev_duration_seconds): (i64, i64) = if let Some(ref pw) = prev_where {
        conn.query_row(
            &format!(
                "SELECT COUNT(*), COALESCE(SUM(ph.duration_played), 0) FROM play_history ph WHERE {}",
                pw
            ),
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?
    } else {
        (0, 0)
    };

    let mut artist_stmt = conn.prepare(&format!(
        "SELECT ar.name, COUNT(ph.id) as play_count
         FROM artists ar
         INNER JOIN track_artists ta ON ta.artist_id = ar.id
         INNER JOIN play_history ph ON ph.track_id = ta.track_id
         WHERE {}
         GROUP BY ar.id
         ORDER BY play_count DESC
         LIMIT 5",
        cur_where
    ))?;
    let top_artists = artist_stmt
        .query_map([], |row| {
            Ok(ArtistWithCount {
                artist: row.get(0)?,
                play_count: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    let top_artist = top_artists.first().map(|a| a.artist.clone());
    let top_artist_plays = top_artists.first().map(|a| a.play_count).unwrap_or(0);

    let mut daily_stmt = conn.prepare(&format!(
        "SELECT date(ph.played_at, 'localtime') as d, COUNT(*) as c
         FROM play_history ph
         WHERE {} AND ph.played_at IS NOT NULL
         GROUP BY d
         ORDER BY d ASC",
        cur_where
    ))?;
    let daily_counts = daily_stmt
        .query_map([], |row| {
            Ok(DailyPlayCount {
                day: row.get(0)?,
                plays: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>>>()?;

    let mut hourly_counts = vec![0i64; 24];
    let mut hour_stmt = conn.prepare(&format!(
        "SELECT CAST(strftime('%H', ph.played_at, 'localtime') AS INTEGER) as h, COUNT(*) as c
         FROM play_history ph
         WHERE {} AND ph.played_at IS NOT NULL
         GROUP BY h",
        cur_where
    ))?;
    let hour_rows = hour_stmt.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
    for row in hour_rows.flatten() {
        if row.0 >= 0 && row.0 < 24 {
            hourly_counts[row.0 as usize] = row.1;
        }
    }

    let unique_artists: i64 = conn.query_row(
        &format!(
            "SELECT COUNT(DISTINCT ta.artist_id)
             FROM track_artists ta
             INNER JOIN play_history ph ON ph.track_id = ta.track_id
             WHERE {}",
            cur_where
        ),
        [],
        |row| row.get(0),
    )?;

    let new_artists_count: i64 = match days_opt {
        Some(days) => conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM (
                    SELECT ta.artist_id, MIN(ph.played_at) as first_play
                    FROM track_artists ta
                    INNER JOIN play_history ph ON ph.track_id = ta.track_id
                    GROUP BY ta.artist_id
                    HAVING first_play >= datetime('now', '-{} days')
                )",
                days
            ),
            [],
            |row| row.get(0),
        )?,
        None => unique_artists,
    };

    // Compute consecutive listening streak up to today/yesterday (in localtime days)
    let mut streak_stmt = conn.prepare(
        "SELECT DISTINCT CAST(julianday(date(played_at, 'localtime')) AS INTEGER) as jd
         FROM play_history
         WHERE played_at IS NOT NULL
         ORDER BY jd DESC
         LIMIT 400",
    )?;
    let jds: Vec<i64> = streak_stmt
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<_>>>()?;
    let today_jd: i64 = conn.query_row(
        "SELECT CAST(julianday(date('now', 'localtime')) AS INTEGER)",
        [],
        |row| row.get(0),
    )?;
    let mut streak_days: i64 = 0;
    if let Some(&first_jd) = jds.first() {
        if first_jd >= today_jd - 1 {
            let mut expected = first_jd;
            for &jd in &jds {
                if jd == expected {
                    streak_days += 1;
                    expected -= 1;
                } else if jd < expected {
                    break;
                }
            }
        }
    }

    Ok(ListeningInsights {
        range: norm_range.to_string(),
        total_plays,
        total_duration_seconds,
        prev_plays,
        prev_duration_seconds,
        top_artist,
        top_artist_plays,
        top_artists,
        daily_counts,
        hourly_counts,
        streak_days,
        unique_artists,
        new_artists_count,
    })
}
