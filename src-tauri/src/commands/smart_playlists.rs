use crate::db::{stats, Database};
use rusqlite::{params_from_iter, Connection, Result as SqlResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tauri::State;

/// Per-track signals assembled from existing SQLite tables without schema migrations.
///
/// JSON field names use snake_case to match `Track` and `TrackAffinity` conventions:
/// - `track_id`: track primary key
/// - `play_count`: all-time play count from `play_history`
/// - `avg_completion`: average played fraction in `0.0..=1.0`, if available
/// - `last_played_secs_ago`: seconds since last play, if ever played
/// - `liked_at`: Unix timestamp in **milliseconds** parsed from `liked_tracks.liked_at` (UTC TEXT)
/// - `file_size`: file size in bytes from `tracks.size`
/// - `mtime`: last-known file modification time (Unix ms) from `tracks.mtime`
/// - `replay_gain_track_db`: ReplayGain track gain in dB from `tracks.replay_gain_track_db`
/// - `has_mbid`: true when `tracks.musicbrainz_recording_id` is non-null and non-blank
/// - `is_cue_track`: true when `tracks.cue_start_ms` is non-null
/// - `cache_pinned`: true when `audio_cache_entries.pinned == 1`
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SmartPlaylistSignal {
    pub track_id: i64,
    pub play_count: i64,
    pub avg_completion: Option<f64>,
    pub last_played_secs_ago: Option<i64>,
    pub liked_at: Option<i64>,
    pub file_size: Option<i64>,
    pub mtime: Option<i64>,
    pub replay_gain_track_db: Option<f64>,
    pub has_mbid: bool,
    pub is_cue_track: bool,
    pub cache_pinned: bool,
    pub has_audio_analysis: bool,
    pub analyzed_bpm: Option<f64>,
    pub acoustic_energy: Option<f64>,
    pub acoustic_brightness: Option<f64>,
    pub acoustic_noisiness: Option<f64>,
    pub acoustic_valence: Option<f64>,
}

/// Query smart-playlist signals for the requested track IDs using existing columns only.
pub fn query_smart_playlist_signals(
    conn: &Connection,
    track_ids: &[i64],
) -> SqlResult<Vec<SmartPlaylistSignal>> {
    if track_ids.is_empty() {
        return Ok(Vec::new());
    }

    let affinities: HashMap<i64, crate::db::models::TrackAffinity> =
        stats::get_track_affinity(conn, track_ids)?
            .into_iter()
            .map(|a| (a.track_id, a))
            .collect();

    let mut out = Vec::with_capacity(track_ids.len());

    for chunk in track_ids.chunks(500) {
        let placeholders = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT t.id,
                    CAST(strftime('%s', lt.liked_at) AS INTEGER) * 1000,
                    t.size,
                    t.mtime,
                    t.replay_gain_track_db,
                    (t.musicbrainz_recording_id IS NOT NULL AND TRIM(t.musicbrainz_recording_id) != ''),
                    (t.cue_start_ms IS NOT NULL),
                    COALESCE(ace.pinned, 0),
                    (taf.track_id IS NOT NULL),
                    taf.tempo_bpm,
                    taf.energy,
                    taf.brightness,
                    taf.noisiness,
                    taf.valence
             FROM tracks t
             LEFT JOIN liked_tracks lt ON lt.track_id = t.id
             LEFT JOIN audio_cache_entries ace ON ace.track_id = t.id
             LEFT JOIN track_audio_features taf ON taf.track_id = t.id AND taf.features_version > 0
             WHERE t.id IN ({})",
            placeholders
        );

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(chunk.iter()), |row| {
            let track_id: i64 = row.get(0)?;
            let aff = affinities.get(&track_id);
            Ok(SmartPlaylistSignal {
                track_id,
                play_count: aff.map(|a| a.play_count).unwrap_or(0),
                avg_completion: aff.and_then(|a| a.avg_completion),
                last_played_secs_ago: aff.and_then(|a| a.last_played_secs_ago),
                liked_at: row.get(1)?,
                file_size: row.get(2)?,
                mtime: row.get(3)?,
                replay_gain_track_db: row.get(4)?,
                has_mbid: row.get::<_, i64>(5)? != 0,
                is_cue_track: row.get::<_, i64>(6)? != 0,
                cache_pinned: row.get::<_, i64>(7)? != 0,
                has_audio_analysis: row.get::<_, i64>(8)? != 0,
                analyzed_bpm: row.get(9)?,
                acoustic_energy: row.get(10)?,
                acoustic_brightness: row.get(11)?,
                acoustic_noisiness: row.get(12)?,
                acoustic_valence: row.get(13)?,
            })
        })?;

        for row in rows {
            out.push(row?);
        }
    }

    Ok(out)
}

#[tauri::command]
pub fn get_smart_playlist_signals(
    db: State<'_, Database>,
    track_ids: Vec<i64>,
) -> Result<Vec<SmartPlaylistSignal>, String> {
    let conn = db
        .conn
        .lock()
        .map_err(|_| "Database lock poisoned".to_string())?;
    query_smart_playlist_signals(&conn, &track_ids).map_err(|e| e.to_string())
}

/// Persisted smart playlist row stored in the local `smart_playlists` SQLite table.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SmartPlaylistRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub definition_json: String,
    pub sort_order: i64,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
}

pub fn query_smart_playlists(conn: &Connection) -> SqlResult<Vec<SmartPlaylistRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, description, definition_json, sort_order, updated_at, deleted_at
         FROM smart_playlists
         WHERE deleted_at IS NULL
         ORDER BY sort_order ASC, updated_at DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(SmartPlaylistRow {
            id: row.get(0)?,
            name: row.get(1)?,
            description: row.get(2)?,
            definition_json: row.get(3)?,
            sort_order: row.get(4)?,
            updated_at: row.get(5)?,
            deleted_at: row.get(6)?,
        })
    })?;
    rows.collect()
}

pub fn upsert_smart_playlist_row(conn: &Connection, row: &SmartPlaylistRow) -> SqlResult<()> {
    conn.execute(
        "INSERT INTO smart_playlists (id, name, description, definition_json, sort_order, updated_at, deleted_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET
             name = excluded.name,
             description = excluded.description,
             definition_json = excluded.definition_json,
             sort_order = excluded.sort_order,
             updated_at = excluded.updated_at,
             deleted_at = excluded.deleted_at",
        rusqlite::params![
            row.id,
            row.name,
            row.description,
            row.definition_json,
            row.sort_order,
            row.updated_at,
            row.deleted_at,
        ],
    )?;
    Ok(())
}

pub fn soft_delete_smart_playlist_row(
    conn: &Connection,
    id: &str,
    deleted_at: i64,
) -> SqlResult<usize> {
    conn.execute(
        "UPDATE smart_playlists
         SET deleted_at = ?2, updated_at = ?2
         WHERE id = ?1 AND deleted_at IS NULL",
        rusqlite::params![id, deleted_at],
    )
}

#[tauri::command]
pub fn list_smart_playlists(db: State<'_, Database>) -> Result<Vec<SmartPlaylistRow>, String> {
    let conn = db
        .conn
        .lock()
        .map_err(|_| "Database lock poisoned".to_string())?;
    query_smart_playlists(&conn).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn upsert_smart_playlist(
    db: State<'_, Database>,
    playlist: SmartPlaylistRow,
) -> Result<(), String> {
    let conn = db
        .conn
        .lock()
        .map_err(|_| "Database lock poisoned".to_string())?;
    upsert_smart_playlist_row(&conn, &playlist).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_smart_playlist(
    db: State<'_, Database>,
    id: String,
    deleted_at: Option<i64>,
) -> Result<bool, String> {
    let conn = db
        .conn
        .lock()
        .map_err(|_| "Database lock poisoned".to_string())?;
    let ts = deleted_at.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    });
    let affected = soft_delete_smart_playlist_row(&conn, &id, ts).map_err(|e| e.to_string())?;
    Ok(affected > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::schema::init_schema;

    #[test]
    fn query_smart_playlist_signals_returns_empty_for_empty_input() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        init_schema(&conn).expect("init_schema succeeds");

        let signals = query_smart_playlist_signals(&conn, &[]).expect("query succeeds");
        assert!(signals.is_empty());
    }

    #[test]
    fn query_smart_playlist_signals_populates_all_fields() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        init_schema(&conn).expect("init_schema succeeds");

        conn.execute(
            "INSERT INTO tracks (id, path, title, duration, size, mtime, replay_gain_track_db, musicbrainz_recording_id, cue_start_ms)
             VALUES (1, '/music/a.flac', 'Track A', 200, 12345678, 1700000000000, -6.5, 'mbid-123', 1500)",
            [],
        )
        .expect("insert track 1");

        conn.execute(
            "INSERT INTO tracks (id, path, title, duration, musicbrainz_recording_id)
             VALUES (2, '/music/b.mp3', 'Track B', 180, '   ')",
            [],
        )
        .expect("insert track 2");

        conn.execute(
            "INSERT INTO liked_tracks (track_id, liked_at) VALUES (1, '2026-01-15 12:00:00')",
            [],
        )
        .expect("insert like");

        conn.execute(
            "INSERT INTO play_history (track_id, played_at, duration_played)
             VALUES (1, datetime('now', '-300 seconds'), 100),
                    (1, datetime('now', '-100 seconds'), 200)",
            [],
        )
        .expect("insert play history");

        conn.execute(
            "INSERT INTO audio_cache_entries (track_id, file_path, size_bytes, last_accessed, created_at, pinned)
             VALUES (1, '/cache/1.flac', 12345678, 100, 100, 1)",
            [],
        )
        .expect("insert cache entry");

        conn.execute(
            "INSERT INTO track_audio_features (track_id, features_version, vector, tempo_bpm, energy, brightness, noisiness, valence, analyzed_at)
             VALUES (1, 2, zeroblob(92), 128.5, 74.2, 61.0, 32.5, 68.0, 1700000000000)",
            [],
        )
        .expect("insert audio features");

        let mut signals = query_smart_playlist_signals(&conn, &[1, 2]).expect("query succeeds");
        signals.sort_by_key(|s| s.track_id);
        assert_eq!(signals.len(), 2);

        let s1 = &signals[0];
        assert_eq!(s1.track_id, 1);
        assert_eq!(s1.play_count, 2);
        let avg = s1.avg_completion.expect("avg_completion present");
        assert!((avg - 0.75).abs() < 1e-6, "expected 0.75 avg completion, got {}", avg);
        let secs = s1.last_played_secs_ago.expect("last_played_secs_ago present");
        assert!(secs >= 90 && secs <= 120, "unexpected last_played_secs_ago: {}", secs);
        // 2026-01-15T12:00:00Z in epoch ms
        assert_eq!(s1.liked_at, Some(1_768_478_400_000));
        assert_eq!(s1.file_size, Some(12_345_678));
        assert_eq!(s1.mtime, Some(1_700_000_000_000));
        assert_eq!(s1.replay_gain_track_db, Some(-6.5));
        assert!(s1.has_mbid);
        assert!(s1.is_cue_track);
        assert!(s1.cache_pinned);
        assert!(s1.has_audio_analysis);
        assert_eq!(s1.analyzed_bpm, Some(128.5));
        assert_eq!(s1.acoustic_energy, Some(74.2));
        assert_eq!(s1.acoustic_brightness, Some(61.0));
        assert_eq!(s1.acoustic_noisiness, Some(32.5));
        assert_eq!(s1.acoustic_valence, Some(68.0));

        let s2 = &signals[1];
        assert_eq!(s2.track_id, 2);
        assert_eq!(s2.play_count, 0);
        assert_eq!(s2.avg_completion, None);
        assert_eq!(s2.last_played_secs_ago, None);
        assert_eq!(s2.liked_at, None);
        assert_eq!(s2.file_size, None);
        assert_eq!(s2.mtime, None);
        assert_eq!(s2.replay_gain_track_db, None);
        assert!(!s2.has_mbid, "whitespace-only mbid should be false");
        assert!(!s2.is_cue_track);
        assert!(!s2.cache_pinned);
        assert!(!s2.has_audio_analysis);
        assert_eq!(s2.analyzed_bpm, None);
        assert_eq!(s2.acoustic_energy, None);
    }

    #[test]
    fn smart_playlists_crud_and_soft_delete_filtering() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        init_schema(&conn).expect("init_schema succeeds");

        assert!(query_smart_playlists(&conn).expect("initial list").is_empty());

        let r1 = SmartPlaylistRow {
            id: "sp_1".to_string(),
            name: "Late Night Jazz".to_string(),
            description: "Calm jazz tracks".to_string(),
            definition_json: r#"{"rules":[{"field":"genre","operator":"equals","value":"jazz"}]}"#.to_string(),
            sort_order: 2,
            updated_at: 1000,
            deleted_at: None,
        };
        let r2 = SmartPlaylistRow {
            id: "sp_2".to_string(),
            name: "Workout".to_string(),
            description: "High BPM".to_string(),
            definition_json: r#"{"rules":[{"field":"bpm","operator":"gte","value":"120"}]}"#.to_string(),
            sort_order: 1,
            updated_at: 1001,
            deleted_at: None,
        };

        upsert_smart_playlist_row(&conn, &r1).expect("insert r1");
        upsert_smart_playlist_row(&conn, &r2).expect("insert r2");

        let list = query_smart_playlists(&conn).expect("list after insert");
        assert_eq!(list.len(), 2);
        // Ordered by sort_order ASC -> sp_2 before sp_1
        assert_eq!(list[0].id, "sp_2");
        assert_eq!(list[1].id, "sp_1");

        // Update existing row via upsert
        let r1_updated = SmartPlaylistRow {
            name: "Late Night Jazz v2".to_string(),
            sort_order: 0,
            updated_at: 2000,
            ..r1.clone()
        };
        upsert_smart_playlist_row(&conn, &r1_updated).expect("update r1");
        let list_after_update = query_smart_playlists(&conn).expect("list after update");
        assert_eq!(list_after_update[0].id, "sp_1");
        assert_eq!(list_after_update[0].name, "Late Night Jazz v2");

        // Soft-delete r2 -> excluded from list_smart_playlists, second delete affects 0 rows
        let deleted = soft_delete_smart_playlist_row(&conn, "sp_2", 3000).expect("soft delete r2");
        assert_eq!(deleted, 1);
        let deleted_again = soft_delete_smart_playlist_row(&conn, "sp_2", 3001).expect("soft delete again");
        assert_eq!(deleted_again, 0);

        let list_after_delete = query_smart_playlists(&conn).expect("list after delete");
        assert_eq!(list_after_delete.len(), 1);
        assert_eq!(list_after_delete[0].id, "sp_1");

        // Verify row still exists in SQLite with deleted_at set
        let stored_deleted_at: Option<i64> = conn
            .query_row(
                "SELECT deleted_at FROM smart_playlists WHERE id = 'sp_2'",
                [],
                |row| row.get(0),
            )
            .expect("query deleted_at");
        assert_eq!(stored_deleted_at, Some(3000));
    }
}
