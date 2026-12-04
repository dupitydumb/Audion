// Database module for SQLite operations
pub mod models;
pub mod tracks;
pub mod albums;
pub mod artists;
pub mod playlists;
pub mod folders;
pub mod likes;
pub mod stats;
pub mod sync;
pub mod queries;
pub mod schema;
pub mod hash_migration;
pub mod scrobbles;


use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Database {
    pub conn: Arc<Mutex<Connection>>,
    db_path: PathBuf,
}

impl Database {
    pub fn new(app_dir: &PathBuf) -> Result<Self, rusqlite::Error> {
        let db_path = app_dir.join("rlist.db");
        let conn = Connection::open(&db_path)?;

        // Enable WAL mode for better concurrency and resilience to corruption
        // Use execute_batch because these PRAGMAs return results which execute() doesn't like
        // busy_timeout first => the hash migration's immediate transaction waits for a lock
        conn.execute_batch(
            "PRAGMA busy_timeout = 5000; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;",
        )?;

        // Initialize schema
        schema::init_schema(&conn)?;

        // Initialize FTS search index
        if let Err(e) = queries::init_fts(&conn) {
            log::error!("[DB] Failed to initialize FTS search index: {}", e);
        }

        // after init_fts so the fts triggers exist when rows are rewritten or deleted
        if let Err(e) = hash_migration::rehash_and_merge_duplicates_if_needed(&conn) {
            log::error!("[DB] Failed to rehash and merge duplicates: {}", e);
        }

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path,
        };

        // Run integrity check in background to avoid blocking startup
        db.check_integrity_async();

        Ok(db)
    }

    #[cfg(test)]
    pub fn new_in_memory() -> Self {
        let conn = Connection::open_in_memory().expect("open in-memory sqlite");
        schema::init_schema(&conn).expect("init schema");
        Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: PathBuf::new(),
        }
    }

    /// open a second, independent connection to the same database file
    ///
    /// 'conn' above is a single connection shared by every command through an in-process Mutex
    /// prevents blocking other db operations
    /// a connection opened here bypasses that Mutex entirely
    /// use this for any background job that talks to the DB independently of command handlers
    pub fn open_secondary_connection(&self) -> Result<Connection, rusqlite::Error> {
        let conn = Connection::open(&self.db_path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000;",
        )?;
        Ok(conn)
    }

    fn check_integrity_async(&self) {
        let conn = self.conn.clone();
        tauri::async_runtime::spawn(async move {
            // Delay integrity check well past startup so initial library load is never blocked.
            // 60 s gives the frontend time to load the library and settle before we
            // compete for the DB mutex with a potentially slow PRAGMA.
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;

            tauri::async_runtime::spawn_blocking(move || {
                let guard = match conn.lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                match guard.query_row("PRAGMA integrity_check;", [], |row| row.get::<_, String>(0)) {
                    Ok(status) if status != "ok" => {
                        log::warn!("[DB] Integrity check failed: {}", status);
                    }
                    Err(e) => {
                        log::warn!("[DB] Could not run integrity check: {}", e);
                    }
                    _ => {
                        log::info!("[DB] Integrity check passed");
                    }
                }
            });
        });
    }
}
