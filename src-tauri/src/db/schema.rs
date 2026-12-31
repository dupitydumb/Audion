// Database schema initialization
use rusqlite::{Connection, Result};

pub fn init_schema(conn: &Connection) -> Result<()> {
    // Enable foreign keys for this connection
    conn.execute("PRAGMA foreign_keys = ON;", [])?;

    conn.execute_batch(
        "
        -- Albums table
        CREATE TABLE IF NOT EXISTS albums (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            artist TEXT,
            art_data TEXT,
            art_path TEXT
        );

        -- Tracks table
        CREATE TABLE IF NOT EXISTS tracks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            path TEXT UNIQUE NOT NULL,
            title TEXT,
            artist TEXT,
            album TEXT,
            track_number INTEGER,
            disc_number INTEGER,
            duration INTEGER,
            album_id INTEGER,
            format TEXT,
            bitrate INTEGER,
            source_type TEXT DEFAULT 'local',
            cover_url TEXT,
            external_id TEXT,
            content_hash TEXT,
            local_src TEXT,
            track_cover TEXT,
            track_cover_path TEXT,
            metadata_json TEXT,
            date_added TEXT DEFAULT CURRENT_TIMESTAMP,
            cue_start_ms INTEGER,
            cue_end_ms INTEGER,
            FOREIGN KEY (album_id) REFERENCES albums(id) ON DELETE CASCADE
        );

        -- Playlists table
        CREATE TABLE IF NOT EXISTS playlists (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            cover_url TEXT,
            created_at TEXT DEFAULT CURRENT_TIMESTAMP
        );

        -- Playlist tracks junction table
        CREATE TABLE IF NOT EXISTS playlist_tracks (
            playlist_id INTEGER NOT NULL,
            track_id INTEGER NOT NULL,
            position INTEGER,
            PRIMARY KEY (playlist_id, track_id),
            FOREIGN KEY (playlist_id) REFERENCES playlists(id) ON DELETE CASCADE,
            FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE
        );

        -- Scanned music folders
        CREATE TABLE IF NOT EXISTS music_folders (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            path TEXT UNIQUE NOT NULL,
            last_scanned TEXT DEFAULT CURRENT_TIMESTAMP
        );

        -- Liked tracks table
        CREATE TABLE IF NOT EXISTS liked_tracks (
            track_id INTEGER PRIMARY KEY,
            liked_at TEXT DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE
        );

        -- Play history table (one row per play event)
        CREATE TABLE IF NOT EXISTS play_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            track_id INTEGER NOT NULL,
            album_id INTEGER,
            played_at TEXT DEFAULT CURRENT_TIMESTAMP,
            duration_played INTEGER DEFAULT 0,
            FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE
        );

        -- Play history indexes for fast aggregation
        CREATE INDEX IF NOT EXISTS idx_play_history_track ON play_history(track_id);
        CREATE INDEX IF NOT EXISTS idx_play_history_album ON play_history(album_id);
        CREATE INDEX IF NOT EXISTS idx_play_history_time ON play_history(played_at);

        -- Offline scrobble cache (Last.fm & ListenBrainz)
        CREATE TABLE IF NOT EXISTS scrobble_cache (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            service TEXT NOT NULL,
            artist TEXT NOT NULL,
            title TEXT NOT NULL,
            album TEXT,
            duration INTEGER,
            timestamp INTEGER NOT NULL,
            retry_count INTEGER DEFAULT 0,
            created_at TEXT DEFAULT CURRENT_TIMESTAMP
        );
        CREATE INDEX IF NOT EXISTS idx_scrobble_cache_service ON scrobble_cache(service);

        -- Composite index
        -- Covers: ORDER BY artist, album, track_number, title and disc_number variants
        CREATE INDEX IF NOT EXISTS idx_tracks_sort ON tracks(artist, album, track_number, title);
        CREATE INDEX IF NOT EXISTS idx_tracks_sort_disc ON tracks(artist, album, disc_number, track_number, title);
        CREATE INDEX IF NOT EXISTS idx_tracks_path_nocase ON tracks(path COLLATE NOCASE);
        CREATE INDEX IF NOT EXISTS idx_tracks_album_order ON tracks(album_id, disc_number, track_number, title);
        CREATE INDEX IF NOT EXISTS idx_albums_name ON albums(name);
        

        -- Create indexes for faster queries (except content_hash which needs migration first)
        CREATE INDEX IF NOT EXISTS idx_tracks_artist ON tracks(artist);
        CREATE INDEX IF NOT EXISTS idx_tracks_album ON tracks(album);
        CREATE INDEX IF NOT EXISTS idx_tracks_album_id ON tracks(album_id);

        -- Canonical artist entities. `tracks.artist` / `albums.artist` remain the
        -- raw, unsplit display strings (e.g. 'Dua Lipa & Drake'); this table plus
        -- track_artists below is what enables per-artist grouping/filtering
        -- without discarding the original tag text.
        CREATE TABLE IF NOT EXISTS artists (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE COLLATE NOCASE
        );

        -- Track <-> Artist join table. One row per (track, artist) pair produced
        -- by splitting the track's raw artist string. `position` preserves the
        -- order artists appeared in the original raw tag (0 = first-listed/
        -- primary artist).
        CREATE TABLE IF NOT EXISTS track_artists (
            track_id INTEGER NOT NULL,
            artist_id INTEGER NOT NULL,
            position INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (track_id, artist_id),
            FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE,
            FOREIGN KEY (artist_id) REFERENCES artists(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_track_artists_artist ON track_artists(artist_id);
        CREATE INDEX IF NOT EXISTS idx_track_artists_track ON track_artists(track_id);

        -- Album <-> Artist join table, same shape as track_artists. Populated
        -- from either the file's AlbumArtist tag or the first-scanned track's
        -- artist, depending on AlbumArtistMode (see commands::app_settings and
        -- db::tracks::get_or_create_album). `albums.artist` remains the raw
        -- display string for backward compatible reads.
        CREATE TABLE IF NOT EXISTS album_artists (
            album_id INTEGER NOT NULL,
            artist_id INTEGER NOT NULL,
            position INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (album_id, artist_id),
            FOREIGN KEY (album_id) REFERENCES albums(id) ON DELETE CASCADE,
            FOREIGN KEY (artist_id) REFERENCES artists(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_album_artists_artist ON album_artists(artist_id);
        CREATE INDEX IF NOT EXISTS idx_album_artists_album ON album_artists(album_id);
        ",
    )?;

    // Verify or add columns one by one for better reliability
    let tracks_columns = [
        ("format", "TEXT"),
        ("bitrate", "INTEGER"),
        ("source_type", "TEXT DEFAULT 'local'"),
        ("cover_url", "TEXT"),
        ("external_id", "TEXT"),
        ("content_hash", "TEXT"),
        ("local_src", "TEXT"),
        ("track_cover", "TEXT"),
        ("disc_number", "INTEGER"),
        ("track_cover_path", "TEXT"),
        ("musicbrainz_recording_id", "TEXT"),
        ("date_added", "TEXT DEFAULT CURRENT_TIMESTAMP"),
        ("genre", "TEXT"),
        ("metadata_json", "TEXT"),
        // filesystem watcher / reconciliation support:
        // 1. file_id: opaque stable file identity 
        // from the file-id crate, serialized as a single string
        // lets us recognize a move/rename as an identity match rather than
        // a delete+add
        // NULL for rows not yet touched by the watcher/reconciliation pass, and
        // for non-local tracks that have no filesystem identity

        // 2. mtime / size: last-known modification time (unix ms) and
        // file size in bytes at the point we last read this file's tags
        // used to decide whether a file's content actually changed
        // (cheap stat compare) before paying for a tag re-parse
        ("file_id", "TEXT"),
        ("mtime", "INTEGER"),
        ("size", "INTEGER"),
        ("replay_gain_track_db", "REAL"),
        ("replay_gain_track_peak", "REAL"),
        ("replay_gain_album_db", "REAL"),
        ("replay_gain_album_peak", "REAL"),
        ("cue_start_ms", "INTEGER"),
        ("cue_end_ms", "INTEGER"),
    ];

    for (col_name, col_def) in tracks_columns {
        if !column_exists(conn, "tracks", col_name)? {
            println!(
                "[DB] Adding missing column '{}' to tracks table...",
                col_name
            );
            // SQLite limitation: ALTER TABLE cannot add a column with non-constant default like CURRENT_TIMESTAMP
            // So we add it without the default first
            let base_def = if col_name == "date_added" {
                "TEXT"
            } else {
                col_def
            };
            let sql = format!("ALTER TABLE tracks ADD COLUMN {} {}", col_name, base_def);

            if let Err(e) = conn.execute(&sql, []) {
                eprintln!("[DB] Failed to add column '{}': {}", col_name, e);
            } else {
                println!("[DB] Successfully added column '{}'.", col_name);

                // If we're adding date_added, populate existing rows with current time
                if col_name == "date_added" {
                    println!("[DB] Populating date_added for existing tracks...");
                    let _ = conn.execute(
                        "UPDATE tracks SET date_added = CURRENT_TIMESTAMP WHERE date_added IS NULL",
                        [],
                    );
                }
            }
        }
    }

    // Safety backfill: some older DBs or custom insert paths may still have NULL date_added.
    // Keep this idempotent so Date Added is always present for existing tracks.
    let _ = conn.execute(
        "UPDATE tracks SET date_added = CURRENT_TIMESTAMP WHERE date_added IS NULL",
        [],
    );

    // Create index for content_hash after migration ensures column exists
    let _ = conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_tracks_content_hash ON tracks(content_hash)",
        [],
    );

    // Create index for MusicBrainz ID
    let _ = conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_tracks_mbid ON tracks(musicbrainz_recording_id)",
        [],
    );

    // unique index for file_id:
    // lets the watcher/reconciliation pass do a single indexed equality lookup
    // partial (WHERE file_id IS NOT NULL) so multiple NULL rows
    // (tracks never touched by the watcher yet, or non-local tracks)
    // don't collide under SQLite's UNIQUE
    let _ = conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_tracks_file_id ON tracks(file_id) WHERE file_id IS NOT NULL",
        [],
    );

    // Verify or add columns to albums table
    if !column_exists(conn, "albums", "art_path")? {
        println!("[DB] Adding missing column 'art_path' to albums table...");
        let _ = conn.execute("ALTER TABLE albums ADD COLUMN art_path TEXT", []);
    }

    // ─── Sync infrastructure tables ──────────────────────────────────────────
    conn.execute_batch(
        "
        -- Unified sync queue: all pending changes to push to server
        CREATE TABLE IF NOT EXISTS sync_queue (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            entity_type TEXT NOT NULL,   -- 'playlist' | 'playlist_track' | 'liked_track' | 'settings'
            entity_id TEXT NOT NULL,     -- local ID or composite key
            operation TEXT NOT NULL,     -- 'create' | 'update' | 'delete'
            payload TEXT,               -- JSON snapshot of the entity at time of change
            created_at TEXT DEFAULT CURRENT_TIMESTAMP,
            retry_count INTEGER DEFAULT 0
        );

        -- Sync metadata: stores auth tokens, sync cursor, user info
        CREATE TABLE IF NOT EXISTS sync_metadata (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        -- Sync ID mapping: maps local integer IDs to server UUIDs
        CREATE TABLE IF NOT EXISTS sync_id_map (
            local_id TEXT NOT NULL,
            entity_type TEXT NOT NULL,
            server_id TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            PRIMARY KEY (local_id, entity_type)
        );
        CREATE INDEX IF NOT EXISTS idx_sync_id_map_server
            ON sync_id_map(server_id, entity_type);

        -- Audio cache index: tracks cached remote audio for bounded LRU eviction
        CREATE TABLE IF NOT EXISTS audio_cache_entries (
            track_id INTEGER PRIMARY KEY,
            file_path TEXT NOT NULL,
            size_bytes INTEGER NOT NULL,
            last_accessed INTEGER NOT NULL,
            created_at INTEGER NOT NULL,
            pinned INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_audio_cache_lru
            ON audio_cache_entries(pinned, last_accessed ASC);

        -- Smart playlists persistence (local SQLite only; intentionally not queued for hosted sync_queue)
        CREATE TABLE IF NOT EXISTS smart_playlists (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            definition_json TEXT NOT NULL,
            sort_order INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL,
            deleted_at INTEGER
        );

        -- Offline acoustic analysis vectors (bliss-audio 23-dim f32 vector + projected scalars)
        CREATE TABLE IF NOT EXISTS track_audio_features (
            track_id INTEGER PRIMARY KEY,
            features_version INTEGER NOT NULL,
            vector BLOB NOT NULL,
            tempo_bpm REAL,
            energy REAL,
            brightness REAL,
            noisiness REAL,
            valence REAL,
            analyzed_at INTEGER NOT NULL,
            FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_track_audio_features_version
            ON track_audio_features(features_version);
        ",
    )?;

    // Add sync columns to playlists (safe migrations for existing DBs)
    let _ = conn.execute("ALTER TABLE playlists ADD COLUMN server_id TEXT", []);
    let _ = conn.execute(
        "ALTER TABLE playlists ADD COLUMN version INTEGER DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE playlists ADD COLUMN deleted INTEGER DEFAULT 0",
        [],
    );
    let _ = conn.execute("ALTER TABLE playlists ADD COLUMN folder_path TEXT", []);
    let _ = conn.execute("ALTER TABLE playlists ADD COLUMN cover_url TEXT", []);
    let _ = conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_playlists_folder_path ON playlists(folder_path)",
        [],
    );
    let _ = conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_playlists_server_id ON playlists(server_id)",
        [],
    );

    // Play history sync identity: the server's play event id, so a re-pulled
    // event is never counted twice. NULL for plays recorded while logged out.
    let _ = conn.execute("ALTER TABLE play_history ADD COLUMN remote_id TEXT", []);
    let _ = conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_play_history_remote_id
         ON play_history(remote_id) WHERE remote_id IS NOT NULL",
        [],
    );

    // Initialize playlist positions for existing playlists
    initialize_playlist_positions(conn)?;

    // one time backfill: populate track_artists from existing tracks.artist strings for db that predate the artists/track_artists tables
    // safe to call every startup
    if let Err(e) = super::artists::backfill_track_artists_if_needed(conn) {
        eprintln!("[DB] Failed to backfill track_artists: {}", e);
    }
    if let Err(e) = super::artists::backfill_album_artists_if_needed(conn) {
        eprintln!("[DB] Failed to backfill album_artists: {}", e);
    }

    Ok(())
}

/// Initialize positions for playlists that don't have them
/// Safe to run multiple times - only affects playlists with NULL positions
fn initialize_playlist_positions(conn: &Connection) -> Result<()> {
    use rusqlite::params;

    // Get all unique playlist IDs that have tracks without positions
    let mut stmt = conn.prepare(
        "SELECT DISTINCT playlist_id 
         FROM playlist_tracks 
         WHERE position IS NULL",
    )?;

    let playlist_ids: Vec<i64> = stmt
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<_>>>()?;

    // For each playlist, assign sequential positions
    for playlist_id in playlist_ids {
        // Get all track_ids in this playlist (in insertion order via rowid)
        let mut track_stmt = conn.prepare(
            "SELECT track_id 
             FROM playlist_tracks 
             WHERE playlist_id = ?1 
             ORDER BY rowid",
        )?;

        let track_ids: Vec<i64> = track_stmt
            .query_map(params![playlist_id], |row| row.get(0))?
            .collect::<Result<Vec<_>>>()?;

        // Assign sequential positions
        for (pos, track_id) in track_ids.iter().enumerate() {
            conn.execute(
                "UPDATE playlist_tracks 
                 SET position = ?1 
                 WHERE playlist_id = ?2 AND track_id = ?3",
                params![pos as i64, playlist_id, track_id],
            )?;
        }
    }

    Ok(())
}

/// Check if a column exists in a specific table
fn column_exists(conn: &Connection, table_name: &str, column_name: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", table_name))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if name == column_name {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn init_schema_creates_performance_indexes() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        init_schema(&conn).expect("init_schema succeeds");

        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'index'")
            .expect("prepare index list");
        let index_names: HashSet<String> = stmt
            .query_map([], |row| row.get(0))
            .expect("query index list")
            .collect::<Result<HashSet<_>>>()
            .expect("collect index names");

        for expected in [
            "idx_tracks_sort",
            "idx_tracks_sort_disc",
            "idx_tracks_path_nocase",
            "idx_tracks_album_order",
            "idx_albums_name",
            "idx_playlists_folder_path",
        ] {
            assert!(
                index_names.contains(expected),
                "missing expected SQLite index: {}",
                expected
            );
        }
    }

    #[test]
    fn explain_query_plan_uses_albums_and_nocase_path_indexes() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        init_schema(&conn).expect("init_schema succeeds");

        let album_plan: String = conn
            .query_row(
                "EXPLAIN QUERY PLAN SELECT id, name FROM albums ORDER BY name",
                [],
                |row| row.get::<_, String>(3),
            )
            .expect("explain album sort");
        assert!(
            album_plan.contains("idx_albums_name"),
            "expected idx_albums_name in plan, got: {}",
            album_plan
        );

        let path_plan: String = conn
            .query_row(
                "EXPLAIN QUERY PLAN SELECT id FROM tracks WHERE path = '/music/test.flac' COLLATE NOCASE",
                [],
                |row| row.get::<_, String>(3),
            )
            .expect("explain path nocase lookup");
        assert!(
            path_plan.contains("idx_tracks_path_nocase"),
            "expected idx_tracks_path_nocase in plan, got: {}",
            path_plan
        );
    }
}

