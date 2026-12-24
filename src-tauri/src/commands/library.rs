// Library-related Tauri commands
use crate::db::{queries, Database};
use crate::scanner::{self, cover_storage, extract_metadata, scan_directory};
use base64::{engine::general_purpose::STANDARD, Engine};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;

/// Normalize a filesystem path for cross-platform containment checks:
/// strips Windows verbatim `\\?\` prefixes, normalizes separators to `/`,
/// and folds ASCII case on Windows/UNC paths.
pub(crate) fn normalize_fs_path_for_compare(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = if let Some(rest) = trimmed.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{}", rest)
    } else if let Some(rest) = trimmed.strip_prefix("\\\\?\\") {
        rest.to_string()
    } else {
        trimmed.to_string()
    };
    let is_windows = stripped.starts_with("\\\\")
        || stripped.contains('\\')
        || (stripped.len() >= 2
            && stripped.as_bytes()[0].is_ascii_alphabetic()
            && stripped.as_bytes()[1] == b':');
    let mut norm = stripped.replace('\\', "/");
    while norm.len() > 1 && norm.ends_with('/') {
        norm.pop();
    }
    if is_windows {
        norm.to_ascii_lowercase()
    } else {
        norm
    }
}

/// true if path is folder itself or lives under it, matching on path separators
pub(crate) fn path_is_within(path: &str, folder: &str) -> bool {
    let norm_path = normalize_fs_path_for_compare(path);
    let norm_folder = normalize_fs_path_for_compare(folder);
    if norm_folder.is_empty() {
        return false;
    }
    if norm_path == norm_folder {
        return true;
    }
    if norm_folder == "/" {
        return norm_path.starts_with('/');
    }
    norm_path
        .strip_prefix(&norm_folder)
        .map(|rest| rest.starts_with('/'))
        .unwrap_or(false)
}
use tauri::Emitter;
use tauri::State;

/// Emitted per-batch during progressive rescan so the frontend can render
/// tracks as they arrive, without waiting for the full scan to complete.
#[derive(Debug, Serialize, Clone)]
pub struct ScanBatchEvent {
    pub tracks: Vec<queries::Track>,
    pub progress: ScanProgress,
}

#[derive(Debug, Serialize, Clone)]
pub struct ScanProgress {
    pub current: usize,
    pub total: usize,
    pub current_batch: usize,
    pub batch_size: usize,
    pub estimated_time_remaining_ms: u64,
    pub tracks_added: usize,
    pub tracks_updated: usize,
    pub tracks_duplicates: usize,
    pub tracks_failed: usize,
}


#[derive(Debug, Clone)]
pub enum ScanSource {
    Rescan,
    FolderImport(i64), // carries playlist_id
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ScanResult {
    pub tracks_added: usize,
    pub tracks_updated: usize,
    #[serde(default)]
    pub tracks_duplicates: usize,
    #[serde(default)]
    pub tracks_failed: usize,
    pub tracks_deleted: usize,
    pub errors: Vec<String>,
}

#[tauri::command]
pub async fn import_audio_file(
    file_path: String,
    overwrite: bool,
    db: State<'_, Database>,
) -> Result<queries::Track, String> {
    // Log received path for debugging
    eprintln!("[import_audio_file] received path: {}", file_path);

    let path_buf = PathBuf::from(&file_path);
    let canonical = path_buf.canonicalize().unwrap_or(path_buf.clone());
    let file_str = canonical.to_string_lossy().to_string();

    // Early existence check to provide clearer errors
    if !std::path::Path::new(&file_str).exists() {
        eprintln!("[import_audio_file] file does not exist: {}", file_str);
        return Err(format!("file_not_found: {}", file_str));
    }

    let track_data = crate::scanner::extract_metadata(&file_str)
        .ok_or_else(|| format!("Failed to extract metadata for {}", file_str))?;

    handle_track_import(db, track_data, overwrite).await
}

#[tauri::command]
pub async fn begin_folder_import(
    window: tauri::Window,
    folder_path: String,
    db: State<'_, Database>,
) -> Result<i64, String> {
    let path_buf = std::path::PathBuf::from(&folder_path);

    if !path_buf.exists() || !path_buf.is_dir() {
        return Err("Invalid folder path".to_string());
    }

    let canonical = path_buf
        .canonicalize()
        .map_err(|e| format!("Failed to resolve path: {}", e))?;
    let folder_str = canonical.to_string_lossy().to_string();

    let playlist_name = canonical
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| folder_str.clone());

    let playlist_id = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let id = queries::create_playlist(&conn, &playlist_name, None)
            .map_err(|e| e.to_string())?;
        queries::set_playlist_folder_path(&conn, id, &folder_str)
            .map_err(|e| e.to_string())?;
        let _ = queries::register_music_folder(&conn, &folder_str);
        id
    };

    let scan_result = scan_directory(&folder_str);
    let all_files = scan_result.audio_files;
    let scan_errors = scan_result.errors;

    let mut file_playlist_map: std::collections::HashMap<String, Vec<i64>> =
        std::collections::HashMap::new();
    for f in &all_files {
        file_playlist_map.insert(f.clone(), vec![playlist_id]);
    }

    let db_conn = Arc::clone(&db.conn);

    // Spawn in background. returns immediately so frontend can register listeners first
    tauri::async_runtime::spawn(async move {
        let _ = run_scan_and_import(
            &window,
            db_conn,
            all_files,
            file_playlist_map,
            0,
            scan_errors,
            vec![folder_str],
            ScanSource::FolderImport(playlist_id),
        )
        .await;
    });

    Ok(playlist_id)
}

#[tauri::command]
pub async fn import_audio_bytes(
    filename: String,
    base64_data: String,
    overwrite: bool,
    db: State<'_, Database>,
) -> Result<queries::Track, String> {
    // Decode base64 payload
    let bytes = STANDARD
        .decode(base64_data.as_bytes())
        .map_err(|e| format!("Failed to decode base64: {}", e))?;

    // Determine app base dir via cover storage helper
    let covers_dir = crate::scanner::cover_storage::get_covers_directory()
        .map_err(|e| format!("Failed to get covers dir: {}", e))?;
    let base_dir = covers_dir
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| covers_dir.clone());

    // Ensure imports directory
    let imports_dir = base_dir.join("imports");
    std::fs::create_dir_all(&imports_dir)
        .map_err(|e| format!("Failed to create imports dir: {}", e))?;

    let file_path = imports_dir.join(&filename);
    std::fs::write(&file_path, &bytes)
        .map_err(|e| format!("Failed to write imported file: {}", e))?;

    let file_path_str = file_path.to_string_lossy().to_string();
    let track_data = crate::scanner::extract_metadata(&file_path_str)
        .ok_or_else(|| "Failed to extract metadata".to_string())?;

    handle_track_import(db, track_data, overwrite).await
}

/// used when a file is opened via os file association
/// if the exact path is already a known track, returns it as is
/// otherwise extracts metadata and adds it to the library
/// bypassing the content hash duplicate check
#[tauri::command]
pub async fn open_or_import_track_by_path(
    path: String,
    db: State<'_, Database>,
) -> Result<queries::Track, String> {
    // canonicalize first - every other path in the db was stored this way
    // (see add_folder/scan_folder/rescan_music, which all canonicalize before storing)
    let path = std::path::Path::new(&path)
        .canonicalize()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or(path);

    // fast path: this exact file is already in the library
    // COLLATE NOCASE matters here: Windows filesystem paths are case insensitive
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let existing_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM tracks WHERE path = ?1 COLLATE NOCASE",
                rusqlite::params![path],
                |row| row.get(0),
            )
            .ok();
        if let Some(id) = existing_id {
            if let Some(track) =
                queries::get_track_by_id(&conn, id).map_err(|e| e.to_string())?
            {
                return Ok(track);
            }
        }
    }

    // not in the library yet => read tags and add it now
    let track_data = crate::scanner::extract_metadata(&path)
        .ok_or_else(|| format!("Failed to read audio metadata from {path}"))?;

    handle_track_import(db, track_data, true).await
}

async fn handle_track_import(
    db: State<'_, Database>,
    track_data: queries::TrackInsert,
    overwrite: bool,
) -> Result<queries::Track, String> {
    import_track_data_sync(&db, track_data, overwrite)
}

pub(crate) fn import_audio_file_sync(
    db: &Database,
    file_path: &str,
    overwrite: bool,
) -> Result<queries::Track, String> {
    let path_buf = PathBuf::from(file_path);
    let canonical = path_buf.canonicalize().unwrap_or(path_buf);
    let file_str = canonical.to_string_lossy().to_string();
    if !std::path::Path::new(&file_str).exists() {
        return Err(format!("file_not_found: {}", file_str));
    }
    let track_data = crate::scanner::extract_metadata(&file_str)
        .ok_or_else(|| format!("Failed to extract metadata for {}", file_str))?;
    import_track_data_sync(db, track_data, overwrite)
}

pub(crate) fn import_track_data_sync(
    db: &Database,
    track_data: queries::TrackInsert,
    overwrite: bool,
) -> Result<queries::Track, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;

    // Check duplicate by content_hash
    if let Some(ref hash) = track_data.content_hash {
        let exists: Option<i64> = conn
            .query_row(
                "SELECT id FROM tracks WHERE content_hash = ?1",
                rusqlite::params![hash],
                |row| row.get(0),
            )
            .ok();
        if exists.is_some() && !overwrite {
            return Err("duplicate".to_string());
        }
    }

    let (track_id, _was_new) = crate::db::queries::insert_or_update_track(&conn, &track_data)
        .map_err(|e| format!("DB error: {e}"))?;

    if track_id == 0 {
        return Err("failed_to_insert".to_string());
    }

    // Save track cover if present
    let cover_path = if let Some(ref cover_bytes) = track_data.track_cover {
        match cover_storage::save_track_cover(track_id, cover_bytes) {
            Ok(p) => {
                let _ = queries::update_track_cover_path(&conn, track_id, Some(&p));
                Some(p)
            }
            Err(e) => {
                eprintln!("[Import] Failed to save track cover: {}", e);
                None
            }
        }
    } else {
        None
    };

    // Save album art if present and album doesn't have one
    let album_id = conn
        .query_row(
            "SELECT album_id FROM tracks WHERE id = ?1",
            [track_id],
            |row| row.get::<_, Option<i64>>(0),
        )
        .unwrap_or(None);

    if let Some(id) = album_id {
        if let Some(ref art_bytes) = track_data.album_art {
            let has_art: bool = conn
                .query_row(
                    "SELECT art_path IS NOT NULL FROM albums WHERE id = ?1",
                    [id],
                    |row| row.get(0),
                )
                .unwrap_or(false);

            if !has_art {
                if let Ok(p) = cover_storage::save_album_art(id, art_bytes) {
                    let _ = queries::update_album_art_path(&conn, id, Some(&p));
                }
            }
        }
    }

    // Return the full track object for the frontend
    let date_added: Option<String> = conn
        .query_row(
            "SELECT date_added FROM tracks WHERE id = ?1",
            [track_id],
            |row| row.get(0),
        )
        .ok();

    let track = queries::Track {
        id: track_id,
        path: track_data.path.clone(),
        title: track_data.title.clone(),
        artist: track_data.artist.clone(),
        album: track_data.album.clone(),
        track_number: track_data.track_number,
        duration: track_data.duration,
        album_id,
        format: track_data.format.clone(),
        bitrate: track_data.bitrate,
        source_type: track_data.source_type.clone(),
        cover_url: track_data.cover_url.clone(),
        external_id: track_data.external_id.clone(),
        local_src: track_data.local_src.clone(),
        track_cover: None, // Frontend uses track_cover_path via convertFileSrc
        track_cover_path: cover_path,
        disc_number: track_data.disc_number,
        metadata_json: track_data.metadata_json.clone(),
        date_added,
        artists: track_data.artist.as_deref().map(crate::scanner::artist_parser::split_artists).unwrap_or_default(),
    };

    Ok(track)
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Library {
    pub tracks: Vec<queries::Track>,
    pub albums: Vec<queries::Album>,
    pub artists: Vec<queries::Artist>,
}

/// Adaptive batch sizing for rescan_music
pub(crate) fn calculate_batch_size(
    tracks_processed: usize,
    _total_tracks: usize,
    queue_depth: usize,
) -> usize {
    if tracks_processed == 0 {
        return 20; // instant first batch
    }

    let base_size = if tracks_processed < 500 {
        25 + (tracks_processed / 20) // 25 → 50
    } else if tracks_processed < 2000 {
        50 + ((tracks_processed - 500) / 30) // 50 → 100
    } else {
        100 + ((tracks_processed - 2000) / 200).min(50) // 100 → 150
    };

    let adjusted = if queue_depth > base_size * 3 {
        (base_size as f32 * 1.5) as usize // back-pressure: bigger batches
    } else if queue_depth < base_size / 2 {
        (base_size as f32 * 0.8) as usize // draining fast: smaller for smoother UI
    } else {
        base_size
    };

    adjusted.clamp(20, 200)
}

#[tauri::command]
pub async fn scan_music(paths: Vec<String>, db: State<'_, Database>) -> Result<ScanResult, String> {
    let mut tracks_added = 0;
    let mut tracks_updated = 0;
    let mut tracks_duplicates = 0;
    let mut tracks_failed = 0;
    let mut errors = Vec::new();

    // Use spawn_blocking for the file system scanning and metadata extraction
    // This prevents blocking the Tauri async executor's threads
    let (tx, mut rx) = tokio::sync::mpsc::channel(100);

    for path in paths.clone() {
        let db_clone = db.inner().clone();
        let path_clone = path.clone();
        let tx_clone = tx.clone();

        tokio::task::spawn_blocking(move || {
            let scan_result = scan_directory(&path_clone);
            let conn = db_clone.conn.lock().unwrap();

            // Add folder to database
            let _ = queries::add_music_folder(&conn, &path_clone);

            for file_path in scan_result.audio_files {
                if let Some(track_data) = extract_metadata(&file_path) {
                    match queries::insert_or_update_track(&conn, &track_data) {
                        Ok((track_id, was_new)) => {
                            if track_id > 0 {
                                // Track the operation type
                                let result = if was_new { 1 } else { 0 };

                                // Save track cover if present
                                if let Some(ref cover_bytes) = track_data.track_cover {
                                    let _ = cover_storage::save_track_cover(track_id, cover_bytes)
                                        .map(|p| {
                                            let _ = queries::update_track_cover_path(
                                                &conn,
                                                track_id,
                                                Some(&p),
                                            );
                                        });
                                }

                                // Save album art if present and album doesn't have one
                                if let Some(album_id) = track_data.album.as_ref().and_then(|_| {
                                    conn.query_row(
                                        "SELECT album_id FROM tracks WHERE id = ?1",
                                        [track_id],
                                        |row| row.get::<_, Option<i64>>(0),
                                    )
                                    .ok()
                                    .flatten()
                                }) {
                                    if let Some(ref art_bytes) = track_data.album_art {
                                        let has_art: bool = conn
                                            .query_row(
                                                "SELECT art_path IS NOT NULL FROM albums WHERE id = ?1",
                                                [album_id],
                                                |row| row.get(0),
                                            )
                                            .unwrap_or(false);

                                        if !has_art {
                                            let _ =
                                                cover_storage::save_album_art(album_id, art_bytes)
                                                    .map(|p| {
                                                        let _ = queries::update_album_art_path(
                                                            &conn,
                                                            album_id,
                                                            Some(&p),
                                                        );
                                                    });
                                        }
                                    }
                                }

                                let _ = tx_clone.blocking_send(Ok((result, 1 - result, 0, 0)));
                            } else {
                                // id 0 => skipped as metadata-hash duplicate
                                let existing =
                                    queries::find_duplicate_path(&conn, &track_data).unwrap_or_default();
                                tracing::info!(
                                    "[SCAN] duplicate skipped: {} (matches {})",
                                    track_data.path,
                                    existing
                                );
                                let _ = tx_clone.blocking_send(Ok((0, 0, 1, 0)));
                            }
                        }
                        Err(e) => {
                            tracing::warn!("[SCAN] failed to insert {}: {}", file_path, e);
                            let _ = tx_clone.blocking_send(Err(e.to_string()));
                        }
                    }
                } else {
                    // reason is logged by the scanner
                    let _ = tx_clone.blocking_send(Ok((0, 0, 0, 1)));
                }
            }
            let _ = queries::update_folder_last_scanned(&conn, &path_clone);
        });
    }

    drop(tx); // Close sender so receiver finishes

    while let Some(res) = rx.recv().await {
        match res {
            Ok((added, updated, duplicates, failed)) => {
                tracks_added += added;
                tracks_updated += updated;
                tracks_duplicates += duplicates;
                tracks_failed += failed;
            }
            Err(e) => {
                tracks_failed += 1;
                errors.push(e);
            }
        }
    }

    // Cleanup after scan
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let tracks_deleted = queries::cleanup_deleted_tracks(&conn, &paths).unwrap_or_else(|e| {
        errors.push(format!("Failed to cleanup deleted tracks: {}", e));
        0
    });
    let _ = queries::cleanup_empty_albums(&conn);

    tracing::info!(
        "[SCAN] complete: {} added, {} updated, {} duplicates skipped, {} failed, {} deleted",
        tracks_added,
        tracks_updated,
        tracks_duplicates,
        tracks_failed,
        tracks_deleted
    );

    Ok(ScanResult {
        tracks_added,
        tracks_updated,
        tracks_duplicates,
        tracks_failed,
        tracks_deleted,
        errors,
    })
}

/// Add a music folder with path validation
#[tauri::command]
pub async fn add_folder(
    path: String,
    db: State<'_, Database>,
    watcher: State<'_, scanner::watcher::WatcherState>,
) -> Result<(), String> {
    let path_buf = std::path::PathBuf::from(&path);

    // Validate path exists and is a directory
    if !path_buf.exists() {
        return Err("Invalid path: Does not exist".to_string());
    }

    if !path_buf.is_dir() {
        return Err("Invalid path: Not a directory".to_string());
    }

    // Canonicalize path to prevent traversal/obfuscation
    let canonical_path = path_buf
        .canonicalize()
        .map_err(|e| format!("Failed to resolve path: {}", e))?;

    let path_str = canonical_path.to_string_lossy().to_string();

    let current_folders = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        queries::register_music_folder(&conn, &path_str)
            .map_err(|e| format!("Failed to add folder: {}", e))?;
        // register_music_folder can collapse/absorb neighboring folders as
        // so re-read the full set
        // rather than assuming only 'path_str' changed.
        queries::get_music_folders(&conn).map_err(|e| e.to_string())?
    };
    scanner::watcher::sync_watches(&watcher, &current_folders);

    Ok(())
}

/// Replace existing music folders with a single validated folder.
/// Useful on Android where users want strict one-folder scanning.
#[tauri::command]
pub async fn set_single_music_folder(path: String, db: State<'_, Database>) -> Result<(), String> {
    if path.starts_with("content://") {
        return Err(
            "Invalid folder path: content URIs are not supported for scanning yet".to_string(),
        );
    }

    let path_buf = std::path::PathBuf::from(&path);

    if !path_buf.exists() {
        return Err("Invalid path: Does not exist".to_string());
    }

    if !path_buf.is_dir() {
        return Err("Invalid path: Not a directory".to_string());
    }

    let canonical_path = path_buf
        .canonicalize()
        .map_err(|e| format!("Failed to resolve path: {}", e))?;

    let path_str = canonical_path.to_string_lossy().to_string();

    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM music_folders", [])
        .map_err(|e| format!("Failed to clear existing folders: {}", e))?;

    queries::register_music_folder(&conn, &path_str)
        .map_err(|e| format!("Failed to set music folder: {}", e))?;

    Ok(())
}

async fn run_scan_and_import(
    window: &tauri::Window,
    db_conn: Arc<std::sync::Mutex<rusqlite::Connection>>,
    all_files: Vec<String>,
    file_playlist_map: std::collections::HashMap<String, Vec<i64>>,
    tracks_deleted: usize,
    scan_errors: Vec<String>,
    folders: Vec<String>, // used for timestamp update after batch
    source: ScanSource,
) -> Result<ScanResult, String> {
    let total_files = all_files.len();
    let total_start = std::time::Instant::now();
 
    if total_files == 0 {
        let result = ScanResult {
            tracks_added: 0,
            tracks_updated: 0,
            tracks_duplicates: 0,
            tracks_failed: scan_errors.len(),
            tracks_deleted,
            errors: scan_errors,
        };
        let (complete_event, _) = event_names(&source);
        let _ = window.emit(complete_event, &result);
        return Ok(result);
    }
 
    // Parallel metadata extraction
    let (tx, rx): (
        crossbeam::channel::Sender<queries::TrackInsert>,
        crossbeam::channel::Receiver<queries::TrackInsert>,
    ) = crossbeam::channel::bounded(500);
    let extracted_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let extracted_count_clone = extracted_count.clone();
    let extract_failed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let extract_failed_clone = extract_failed.clone();

    std::thread::spawn(move || {
        all_files.par_iter().for_each(|file_path| {
            if let Some(track_data) = extract_metadata(file_path) {
                let _ = tx.send(track_data);
            } else {
                // reason is logged by the scanner
                extract_failed_clone.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            // increment regardless of success so the receiver loop exits cleanly
            // release => the failure count above is visible once the receiver sees the total
            extracted_count_clone.fetch_add(1, std::sync::atomic::Ordering::Release);
        });
    });
 
    let window_clone = window.clone();
    let source_clone = source.clone();
 
    let batch_result = tauri::async_runtime::spawn_blocking(move || {
        let mut tracks_added = 0usize;
        let mut tracks_updated = 0usize;
        let mut tracks_duplicates = 0usize;
        let mut batch_duplicates = 0usize;
        let mut tracks_failed = 0usize;
        let mut tracks_inserted = 0usize;
        let mut batch_added = 0usize;
        let mut batch_updated = 0usize;
        let mut batches_sent = 0usize;
        let mut tracks_sent = 0usize;
        let mut errors = Vec::new();
        let mut pending = Vec::new();

        loop {
            // Collect one batch from the channel (without holding db_conn lock!)
            let queue_depth = rx.len();
            let batch_size = calculate_batch_size(tracks_sent, total_files, queue_depth);

            while pending.len() < batch_size {
                match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                    Ok(track_data) => pending.push(track_data),
                    Err(_) => {
                        // If extraction is done, stop waiting
                        if extracted_count.load(std::sync::atomic::Ordering::Acquire) >= total_files {
                            break;
                        }
                    }
                }
            }

            if pending.is_empty() {
                break; // nothing left anywhere
            }

            let mut conn = match db_conn.lock() {
                Ok(c) => c,
                Err(e) => {
                    errors.push(format!("Failed to acquire DB lock: {}", e));
                    break;
                }
            };

            let tx_db = match conn.transaction() {
                Ok(t) => t,
                Err(e) => {
                    errors.push(format!("Failed to begin transaction: {}", e));
                    break;
                }
            };
            let mut batch_tracks = Vec::new();

            for track_data in &pending {
                match queries::insert_or_update_track(&tx_db, track_data) {
                    Ok((track_id, was_new)) if track_id > 0 => {
                        tracks_inserted += 1;
                        if was_new {
                            batch_added += 1;   // accumulate into batch delta, not running total
                        } else {
                            batch_updated += 1;
                        }

                        // Save track cover
                        let cover_path = track_data.track_cover.as_ref().and_then(|bytes| {
                            cover_storage::save_track_cover(track_id, bytes).ok()
                        });

                        if let Some(ref path) = cover_path {
                            if let Err(e) =
                                queries::update_track_cover_path(&tx_db, track_id, Some(path))
                            {
                                errors.push(format!(
                                    "Cover path update failed for track {}: {}",
                                    track_id, e
                                ));
                            }
                        }

                        // Save album art (only if the album doesn't have one yet)
                        if let Some(album_id) = track_data.album.as_ref().and_then(|_| {
                            tx_db
                                .query_row(
                                    "SELECT album_id FROM tracks WHERE id = ?1",
                                    [track_id],
                                    |row| row.get::<_, Option<i64>>(0),
                                )
                                .ok()
                                .flatten()
                        }) {
                            if let Some(ref art_bytes) = track_data.album_art {
                                let has_art: bool = tx_db
                                    .query_row(
                                        "SELECT art_path IS NOT NULL FROM albums WHERE id = ?1",
                                        [album_id],
                                        |row| row.get(0),
                                    )
                                    .unwrap_or(false);

                                if !has_art {
                                    match cover_storage::save_album_art(album_id, art_bytes) {
                                        Ok(art_path) => {
                                            if let Err(e) = queries::update_album_art_path(
                                                &tx_db,
                                                album_id,
                                                Some(&art_path),
                                            ) {
                                                errors.push(format!(
                                                    "Art path update failed for album {}: {}",
                                                    album_id, e
                                                ));
                                            }
                                        }
                                        Err(e) => errors.push(format!(
                                            "Album art save failed for album {}: {}",
                                            album_id, e
                                        )),
                                    }
                                }
                            }
                        }
 
                        // Update playlist membership
                        if let Some(playlist_ids) = file_playlist_map.get(&track_data.path) {
                            for playlist_id in playlist_ids {
                                if let Err(e) =
                                    queries::add_track_to_playlist(&tx_db, *playlist_id, track_id)
                                {
                                    errors.push(format!(
                                        "Failed to add track {} to playlist {}: {}",
                                        track_id, playlist_id, e
                                    ));
                                }
                            }
                        }
 
                        // Build Track struct for batch events
                        let (album_id, date_added) = tx_db
                            .query_row(
                                "SELECT album_id, date_added FROM tracks WHERE id = ?1",
                                [track_id],
                                |row| {
                                    Ok((
                                        row.get::<_, Option<i64>>(0)?,
                                        row.get::<_, Option<String>>(1)?,
                                    ))
                                },
                            )
                            .unwrap_or((None, None));

                        batch_tracks.push(queries::Track {
                            id: track_id,
                            path: track_data.path.clone(),
                            title: track_data.title.clone(),
                            artist: track_data.artist.clone(),
                            album: track_data.album.clone(),
                            track_number: track_data.track_number,
                            duration: track_data.duration,
                            album_id,
                            format: track_data.format.clone(),
                            bitrate: track_data.bitrate,
                            source_type: track_data.source_type.clone(),
                            cover_url: track_data.cover_url.clone(),
                            external_id: track_data.external_id.clone(),
                            local_src: track_data.local_src.clone(),
                            track_cover: None,
                            track_cover_path: cover_path,
                            disc_number: track_data.disc_number,
                            metadata_json: track_data.metadata_json.clone(),
                            date_added,
                            artists: track_data.artist.as_deref().map(crate::scanner::artist_parser::split_artists).unwrap_or_default(),
                        });
                    }
                    Ok(_) => {
                        // id 0 => skipped as metadata-hash duplicate
                        batch_duplicates += 1;
                        let existing =
                            queries::find_duplicate_path(&tx_db, track_data).unwrap_or_default();
                        tracing::info!(
                            "[SCAN] duplicate skipped: {} (matches {})",
                            track_data.path,
                            existing
                        );
                    }
                    Err(e) => {
                        tracks_failed += 1;
                        tracing::warn!("[SCAN] failed to insert {}: {}", track_data.path, e);
                        errors.push(format!("Insert failed for {}: {}", track_data.path, e));
                    }
                }
            }
 
            let tracks_processed = tracks_inserted;
            tracks_inserted = 0; // reset for next batch

            if let Err(e) = tx_db.commit() {
                errors.push(format!("Failed to commit batch transaction: {}", e));
                // Don't advance tracks_sent .these weren't persisted
            } else {
                // duplicates count as handled so progress reaches total
                tracks_sent += tracks_processed + batch_duplicates;
                tracks_added += batch_added;
                tracks_updated += batch_updated;
                tracks_duplicates += batch_duplicates;
                batches_sent += 1;  // only count successfully committed batches
            }
            drop(conn);
            batch_added = 0;   // reset for next batch regardless
            batch_updated = 0;
            batch_duplicates = 0;
 
            let elapsed_ms = total_start.elapsed().as_millis() as u64;
            let avg_ms_per_track = if tracks_sent > 0 {
                elapsed_ms / tracks_sent as u64
            } else {
                0
            };
            let eta_ms = total_files.saturating_sub(tracks_sent) as u64 * avg_ms_per_track;

            // failed files count as handled so progress reaches total
            let failed_now =
                tracks_failed + extract_failed.load(std::sync::atomic::Ordering::Relaxed);
            let progress = ScanProgress {
                current: tracks_sent + failed_now,
                total: total_files,
                current_batch: batches_sent,
                batch_size: tracks_processed,
                estimated_time_remaining_ms: eta_ms,
                tracks_added,
                tracks_updated,
                tracks_duplicates,
                tracks_failed: failed_now,
            };
 
            match &source_clone {
                ScanSource::Rescan => {
                    let _ = window_clone.emit(
                        "scan-batch-ready",
                        ScanBatchEvent {
                            tracks: batch_tracks,
                            progress,
                        },
                    );
                }
                ScanSource::FolderImport(_) => {
                    let _ = window_clone.emit(
                        "folder-import-batch-ready",
                        ScanBatchEvent {
                            tracks: batch_tracks,
                            progress,
                        },
                    );
                }
            }
 
            pending.clear();

            if tracks_sent >= total_files {
                break;
            }
        }
 
            // Update folder timestamps for all scanned folders (release/re-acquire cleanly)
            if let Ok(conn) = db_conn.lock() {
                for folder in &folders {
                    if let Err(e) = queries::update_folder_last_scanned(&conn, folder) {
                        errors.push(format!("Scan time update failed for {}: {}", folder, e));
                    }
                }
            }

        let tracks_failed =
            tracks_failed + extract_failed.load(std::sync::atomic::Ordering::Relaxed);
        (tracks_added, tracks_updated, tracks_duplicates, tracks_failed, batches_sent, errors)
    })
    .await
    .map_err(|e| e.to_string())?;

    let (tracks_added, tracks_updated, tracks_duplicates, tracks_failed, _batches_sent, mut errors) =
        batch_result;
    // walk errors (unreadable dirs and files) count as failed too
    let tracks_failed = tracks_failed + scan_errors.len();
    errors.extend(scan_errors);
 
    let result = ScanResult {
        tracks_added,
        tracks_updated,
        tracks_duplicates,
        tracks_failed,
        tracks_deleted,
        errors: errors.clone(),
    };

    tracing::info!(
        "[SCAN] complete: {} added, {} updated, {} duplicates skipped, {} failed, {} deleted, {} errors",
        result.tracks_added,
        result.tracks_updated,
        result.tracks_duplicates,
        result.tracks_failed,
        result.tracks_deleted,
        result.errors.len()
    );
 
    let (complete_event, _) = event_names(&source);
    let _ = window.emit(complete_event, &result);
 
    Ok(result)
}
 
// helper to keep event name logic in one place
fn event_names(source: &ScanSource) -> (&'static str, &'static str) {
    match source {
        ScanSource::Rescan => ("scan-complete", "scan-batch-ready"),
        ScanSource::FolderImport(_) => ("folder-import-complete", "folder-import-batch-ready"),
    }
}

#[tauri::command]
pub async fn rescan_music(
    window: tauri::Window,
    db: State<'_, Database>,
) -> Result<ScanResult, String> {
    // 1: Cleanup
    let (folders, folder_playlists, tracks_deleted) = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;

        let folders = queries::get_music_folders(&conn).map_err(|e| e.to_string())?;

        let tracks_deleted = queries::cleanup_deleted_tracks(&conn, &folders)
            .map_err(|e| format!("Failed to cleanup deleted tracks: {}", e))?;

        let _ = queries::cleanup_empty_albums(&conn);

        // reset album->artist assignment
        // so this rescan rederives it fresh
        // using the currently active AlbumArtistMode/split rules
        let _ = queries::reset_album_artist_assignments(&conn);

        let folder_playlists = queries::get_folder_playlists(&conn).unwrap_or_default();

        (folders, folder_playlists, tracks_deleted)
    }; // conn dropped here

    // 2: Directory walk
    // Collect files from registered music folders
    let mut all_files = Vec::new();
    let mut scan_errors = Vec::new();

    for folder in &folders {
        let result = scan_directory(folder);
        all_files.extend(result.audio_files);
        scan_errors.extend(result.errors);
    }

    // Also collect files from folder-playlists not already covered by a music folder
    // Track which playlist each file belongs to for membership updates
    let mut file_playlist_map: std::collections::HashMap<String, Vec<i64>> =
        std::collections::HashMap::new();

    for (playlist_id, folder_path) in &folder_playlists {
        let already_covered = folders.iter().any(|f| {
            path_is_within(folder_path, f.as_str())
        });
    
        if already_covered {
            // Reuse files already collected from the music folder scan above 
            // no need to walk the filesystem again.
            for file_path in all_files.iter().filter(|p| path_is_within(p, folder_path.as_str())) {
                file_playlist_map
                    .entry(file_path.clone())
                    .or_default()
                    .push(*playlist_id);
            }
        } else {
            let result = scan_directory(folder_path);
            for file_path in &result.audio_files {
                file_playlist_map
                    .entry(file_path.clone())
                    .or_default()
                    .push(*playlist_id);
                all_files.push(file_path.clone());
            }
            scan_errors.extend(result.errors);
        }
    }

    // 3: Parallel metadata extraction + DB import (handled inside run_scan_and_import)
    // run_scan_and_import handles the zero-files case and emits scan-complete there.
    let db_conn = Arc::clone(&db.conn);
    let result = run_scan_and_import(
        &window,
        db_conn,
        all_files,
        file_playlist_map,
        tracks_deleted,
        scan_errors,
        folders, // all registered folders, for timestamp update
        ScanSource::Rescan,
    )
    .await?;
 
    // Background orphan cleanup (non-blocking)
    let db_conn_cleanup = Arc::clone(&db.conn);
    tauri::async_runtime::spawn(async move {
        if let Ok(conn) = db_conn_cleanup.lock() {
            let _ = cover_storage::cleanup_orphaned_covers(&conn);
        }
    });
 
    Ok(result)
}

/// scan a single folder for new/updated/removed tracks, without touching rest of the library
/// safe to call on a folder that already has tracks in the db:
/// existing tracks are matched by path and updated in
/// place (via insert_or_update_track's ON CONFLICT(path) handling)
/// only files that vanished from this folder are cleaned up
/// tracks belonging to other folders are left untouched
#[tauri::command]
pub async fn scan_folder(
    window: tauri::Window,
    folder_path: String,
    db: State<'_, Database>,
) -> Result<ScanResult, String> {
    // validate path exists and is a directory
    let path_buf = std::path::PathBuf::from(&folder_path);

    if !path_buf.exists() {
        return Err("Invalid path: Does not exist".to_string());
    }

    if !path_buf.is_dir() {
        return Err("Invalid path: Not a directory".to_string());
    }

    // canonicalize so it matches however paths are stored elsewhere
    let canonical_path = path_buf
        .canonicalize()
        .map_err(|e| format!("Failed to resolve path: {}", e))?;
    let folder_str = canonical_path.to_string_lossy().to_string();

    // 1: cleanup => but scoped to only this folder
    let (folder_playlists, tracks_deleted) = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;

        let tracks_deleted =
            queries::cleanup_deleted_tracks(&conn, std::slice::from_ref(&folder_str))
                .map_err(|e| format!("Failed to cleanup deleted tracks: {}", e))?;

        let _ = queries::cleanup_empty_albums(&conn);

        // only keep folder playlists that live under (or are) this folder
        let folder_playlists = queries::get_folder_playlists(&conn)
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, p)| path_is_within(p, folder_str.as_str()))
            .collect::<Vec<_>>();

        (folder_playlists, tracks_deleted)
    }; // conn dropped here

    // 2: directory walk => only this folder, not the whole library
    let scan_result = scan_directory(&folder_str);
    let mut all_files = scan_result.audio_files;
    let mut scan_errors = scan_result.errors;

    // map any nested folder playlists onto the files we just found
    let mut file_playlist_map: std::collections::HashMap<String, Vec<i64>> =
        std::collections::HashMap::new();

    for (playlist_id, folder_playlist_path) in &folder_playlists {
        if folder_playlist_path == &folder_str {
            // playlist is this folder => every file belongs to it
            for file_path in &all_files {
                file_playlist_map
                    .entry(file_path.clone())
                    .or_default()
                    .push(*playlist_id);
            }
        } else {
            for file_path in all_files
                .iter()
                .filter(|p| path_is_within(p, folder_playlist_path.as_str()))
            {
                file_playlist_map
                    .entry(file_path.clone())
                    .or_default()
                    .push(*playlist_id);
            }
        }
    }

    // dedup in case scan_directory ever returns overlapping paths
    all_files.sort();
    all_files.dedup();
    scan_errors.dedup();

    // 3: parallel metadata extraction + db import
    // insert_or_update_track upserts on the unique path column
    // so files already in the DB are safely updated rather than duplicated
    let db_conn = Arc::clone(&db.conn);
    let result = run_scan_and_import(
        &window,
        db_conn,
        all_files,
        file_playlist_map,
        tracks_deleted,
        scan_errors,
        vec![folder_str], // only this folder's last_scanned gets updated
        ScanSource::Rescan,
    )
    .await?;

    // background orphan cover art cleanup (non blocking)
    let db_conn_cleanup = Arc::clone(&db.conn);
    tauri::async_runtime::spawn(async move {
        if let Ok(conn) = db_conn_cleanup.lock() {
            let _ = cover_storage::cleanup_orphaned_covers(&conn);
        }
    });

    Ok(result)
}

/// remove a music folder and delete all tracks that live under it
#[tauri::command]
pub async fn remove_folder(
    path: String,
    db: State<'_, Database>,
    watcher: State<'_, scanner::watcher::WatcherState>,
) -> Result<usize, String> {
    // canonicalize to match how add_folder stored it
    let canonical_path = std::path::PathBuf::from(&path)
        .canonicalize()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or(path);

    let (deleted, current_folders) = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let deleted = queries::remove_folder_with_tracks(&conn, &canonical_path)
            .map_err(|e| format!("Failed to remove folder: {}", e))?;
        let current_folders = queries::get_music_folders(&conn).map_err(|e| e.to_string())?;
        (deleted, current_folders)
    };
    scanner::watcher::sync_watches(&watcher, &current_folders);

    #[cfg(target_os = "ios")]
    crate::integrations::ios_folder::release_folder_bookmark(&canonical_path);

    // background orphan cover art cleanup (non blocking)
    let db_conn_cleanup = Arc::clone(&db.conn);
    tauri::async_runtime::spawn(async move {
        if let Ok(conn) = db_conn_cleanup.lock() {
            let _ = cover_storage::cleanup_orphaned_covers(&conn);
        }
    });

    Ok(deleted)
}

#[derive(serde::Serialize)]
pub struct LibrarySummary {
    pub track_count: usize,
    pub album_count: usize,
    pub artists: Vec<queries::Artist>,
}

#[tauri::command]
pub async fn get_library_summary(
    db: State<'_, Database>,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<LibrarySummary, String> {
    let has_server = sync_state
        .server_url
        .lock()
        .map(|u| !u.trim().is_empty())
        .unwrap_or(false);
    if has_server {
        let lib = sync_state.active_provider().get_library().await?;
        return Ok(LibrarySummary {
            track_count: lib.tracks.len(),
            album_count: lib.albums.len(),
            artists: lib.artists,
        });
    }

    let db_clone = db.inner().clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_clone.conn.lock().map_err(|e| e.to_string())?;
        let track_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        let album_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM albums", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        let artists = queries::get_all_artists(&conn).map_err(|e| e.to_string())?;
        Ok(LibrarySummary {
            track_count: track_count.max(0) as usize,
            album_count: album_count.max(0) as usize,
            artists,
        })
    })
    .await
    .map_err(|e| format!("Failed to load library summary: {}", e))?
}

#[tauri::command]
pub async fn get_library(
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Library, String> {
    let provider = sync_state.active_provider();
    let lib = provider.get_library().await?;
    Ok(Library {
        tracks: lib.tracks,
        albums: lib.albums,
        artists: lib.artists,
    })
}

#[tauri::command]
pub async fn get_tracks_paginated(
    limit: i32,
    offset: i32,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::Track>, String> {
    let provider = sync_state.active_provider();
    provider.get_tracks_paginated(limit, offset).await
}

#[tauri::command]
pub async fn get_albums_paginated(
    limit: i32,
    offset: i32,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::Album>, String> {
    let provider = sync_state.active_provider();
    provider.get_albums_paginated(limit, offset).await
}

#[tauri::command]
pub async fn search_library(
    query: String,
    limit: i32,
    offset: i32,
    sync_state: State<'_, crate::sync::SyncState>,
    db: State<'_, Database>,
) -> Result<queries::SearchResults, String> {
    // tracks go through the provider (handles remote sources too)
    let tracks = {
        let provider = sync_state.active_provider();
        provider.search_library(&query, limit, offset).await?
    };

    // derive albums, artists, playlists from the matched track IDs
    let track_ids: Vec<i64> = tracks.iter().map(|t| t.id).collect();
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let (albums, artists, playlists) = queries::search_related(&conn, &query, &track_ids)
        .map_err(|e| e.to_string())?;

    Ok(queries::SearchResults { tracks, albums, artists, playlists })
}

#[tauri::command]
pub async fn get_tracks_by_album(
    album_id: i64,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::Track>, String> {
    let provider = sync_state.active_provider();
    provider.get_tracks_by_album(album_id).await
}

#[tauri::command]
pub async fn get_tracks_by_artist(
    artist: String,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::Track>, String> {
    let provider = sync_state.active_provider();
    provider.get_tracks_by_artist(&artist).await
}

#[tauri::command]
pub async fn get_album(
    album_id: i64,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Option<queries::Album>, String> {
    let provider = sync_state.active_provider();
    provider.get_album(album_id).await
}

#[tauri::command]
pub async fn get_albums_by_artist(
    artist: String,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<Vec<queries::Album>, String> {
    let provider = sync_state.active_provider();
    provider.get_albums_by_artist(&artist).await
}

/// Delete a track from the library (moves file to trash by default when `delete_file` is true/omitted)
#[tauri::command]
pub async fn delete_track(
    track_id: i64,
    delete_file: Option<bool>,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<bool, String> {
    let provider = sync_state.active_provider();
    provider.delete_track(track_id, delete_file.unwrap_or(true)).await
}

/// Delete an album and all its tracks (moves files to trash by default when `delete_files` is true/omitted)
#[tauri::command]
pub async fn delete_album(
    album_id: i64,
    delete_files: Option<bool>,
    sync_state: State<'_, crate::sync::SyncState>,
) -> Result<bool, String> {
    let provider = sync_state.active_provider();
    provider.delete_album(album_id, delete_files.unwrap_or(true)).await
}

/// Input for adding an external (streaming) track to the library
#[derive(Debug, Serialize, Deserialize)]
pub struct ExternalTrackInput {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration: Option<i32>,
    pub cover_url: Option<String>,
    pub source_type: String, // e.g., "tidal", "url"
    pub external_id: String, // Source-specific ID (e.g., Tidal track ID)
    pub format: Option<String>,
    pub bitrate: Option<i32>,
    pub stream_url: Option<String>, // The decoded stream URL
    pub track_number: Option<i32>,
    pub disc_number: Option<i32>,
    pub musicbrainz_recording_id: Option<String>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub year: Option<serde_json::Value>,
    pub metadata_json: Option<String>,
}

/// Add an external (streaming) track to the library
/// If stream_url is provided, use it as the path (for direct playback)
/// Otherwise, construct path as "{source_type}://{external_id}" for uniqueness
#[tauri::command]
pub async fn add_external_track(
    app: tauri::AppHandle,
    track: ExternalTrackInput,
    db: State<'_, Database>,
) -> Result<i64, String> {
    use sha2::{Digest, Sha256};

    let conn = db.conn.lock().map_err(|e| e.to_string())?;

    let cover_url_opt = track.cover_url.clone();

    // Use stream_url as path if provided, otherwise construct from source_type://external_id
    let path = track
        .stream_url
        .clone()
        .unwrap_or_else(|| format!("{}://{}", track.source_type, track.external_id));

    // Generate content hash for external tracks
    let combined = format!(
        "{}|{}|{}|{}",
        track.title.trim().to_lowercase(),
        track.artist.trim().to_lowercase(),
        track.album.as_deref().unwrap_or("").trim().to_lowercase(),
        track.duration.map(|d| d.to_string()).unwrap_or_default()
    );
    let mut hasher = Sha256::new();
    hasher.update(combined.as_bytes());
    let result = hasher.finalize();
    let content_hash = Some(format!("{:016x}", u64::from_be_bytes(result[..8].try_into().unwrap())));

    // Merge top-level genre / year into metadata_json so TrackList, GenreBrowser, and MetadataModal display them
    let merged_metadata_json = {
        let mut map: serde_json::Map<String, serde_json::Value> = track
            .metadata_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(s).ok())
            .unwrap_or_default();

        if let Some(g) = track.genre.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if !map.contains_key("Genre") && !map.contains_key("genre") {
                map.insert("Genre".to_string(), serde_json::Value::String(g.to_string()));
            }
        }
        if let Some(y_val) = track.year.as_ref() {
            let y_str = match y_val {
                serde_json::Value::String(s) => Some(s.trim().to_string()),
                serde_json::Value::Number(n) => Some(n.to_string()),
                _ => None,
            };
            if let Some(y) = y_str.filter(|s| !s.is_empty()) {
                if !map.contains_key("Year") && !map.contains_key("year") {
                    map.insert("Year".to_string(), serde_json::Value::String(y));
                }
            }
        }

        if map.is_empty() {
            track.metadata_json
        } else {
            serde_json::to_string(&map).ok().or(track.metadata_json)
        }
    };

    let track_insert = queries::TrackInsert {
        path,
        title: Some(track.title),
        artist: Some(track.artist),
        album: track.album,
        album_artist: None,
        track_number: track.track_number,
        disc_number: track.disc_number,
        duration: track.duration,
        album_art: None,   // External tracks use cover_url instead
        track_cover: None, // External tracks use cover_url instead
        format: track.format,
        bitrate: track.bitrate,
        source_type: Some(track.source_type),
        cover_url: track.cover_url,
        external_id: Some(track.external_id),
        content_hash,
        local_src: None,
        musicbrainz_recording_id: track.musicbrainz_recording_id,
        metadata_json: merged_metadata_json,
        file_id: None, // external/streamed track => no filesystem identity
        mtime: None,
        size: None,
    };

    let track_id = queries::insert_or_update_track(&conn, &track_insert)
        .map(|(track_id, _was_new)| {
            // Enqueue sync change
            if let Ok(Some(track)) = queries::get_track_by_id(&conn, track_id) {
                let _ = queries::enqueue_track_sync_change(&conn, &track, "create");
            }
            track_id
        })
        .map_err(|e| format!("Failed to add external track: {}", e))?;

    if let Some(cover_url) = cover_url_opt {
        if !cover_url.is_empty() && cover_url.starts_with("http") {
            crate::commands::covers::spawn_track_cover_cache(app, db.inner().clone(), track_id, cover_url);
        }
    }

    Ok(track_id)
}

#[tauri::command]
pub async fn get_track_by_id(
    track_id: i64,
    db: State<'_, Database>,
) -> Result<Option<queries::Track>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    queries::get_track_by_id(&conn, track_id).map_err(|e| e.to_string())
}

/// Reset the database by clearing all data
#[tauri::command]
pub async fn reset_database(db: State<'_, Database>) -> Result<(), String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;

    conn.execute_batch(
        "
        DELETE FROM playlist_tracks;
        DELETE FROM playlists;
        DELETE FROM tracks;
        DELETE FROM albums;
        DELETE FROM music_folders;
        ",
    )
    .map_err(|e| format!("Failed to reset database: {}", e))?;

    Ok(())
}

/// Return a list of default music directories that exist on this device.
/// On Android this checks common paths like /storage/emulated/0/Music, Download, etc.
/// On desktop this checks the user's Music directory.
#[tauri::command]
pub fn get_default_music_dirs() -> Vec<String> {
    let mut dirs = Vec::new();

    // Standard dirs crate paths
    if let Some(audio_dir) = dirs::audio_dir() {
        if audio_dir.is_dir() {
            dirs.push(audio_dir.to_string_lossy().to_string());
        }
    }

    // Home directory based paths
    if let Some(home) = dirs::home_dir() {
        let candidates = [
            home.join("Music"),
            home.join("music"),
            home.join("Download"),
            home.join("Downloads"),
        ];
        for c in &candidates {
            if c.is_dir() {
                let s = c.to_string_lossy().to_string();
                if !dirs.contains(&s) {
                    dirs.push(s);
                }
            }
        }
    }

    // Android-specific external storage paths
    #[cfg(target_os = "android")]
    {
        let android_paths = [
            "/storage/emulated/0/Music",
            "/storage/emulated/0/Download",
            "/storage/emulated/0/Downloads",
            "/storage/emulated/0/DCIM",
            "/sdcard/Music",
            "/sdcard/Download",
        ];
        for p in &android_paths {
            let path = std::path::PathBuf::from(p);
            if path.is_dir() {
                let s = path.to_string_lossy().to_string();
                if !dirs.contains(&s) {
                    dirs.push(s);
                }
            }
        }
    }

    dirs
}

/// list all registered music folders (desktop multi-folder library)
#[tauri::command]
pub async fn get_music_folders(db: State<'_, Database>) -> Result<Vec<String>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    queries::get_music_folders(&conn).map_err(|e| e.to_string())
}

/// Query only the direct subfolders and direct tracks for the currently opened folder trail
#[tauri::command]
pub async fn get_folder_children(
    trail: Vec<String>,
    include_downloaded: Option<bool>,
    db: State<'_, Database>,
) -> Result<queries::FolderChildrenResult, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    queries::get_folder_children(&conn, &trail, include_downloaded.unwrap_or(false))
        .map_err(|e| e.to_string())
}

/// Fetch all tracks recursively under a folder trail (for Play All / Shuffle / Queue)
#[tauri::command]
pub async fn get_folder_tracks_recursive(
    trail: Vec<String>,
    include_downloaded: Option<bool>,
    db: State<'_, Database>,
) -> Result<Vec<queries::Track>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    queries::get_folder_tracks_recursive(&conn, &trail, include_downloaded.unwrap_or(false))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_image_to_gallery(
    app: tauri::AppHandle,
    base64_data: String,
    filename: String,
) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::fs;
    use tauri::Manager;

    let bytes = STANDARD
        .decode(base64_data)
        .map_err(|e| format!("Failed to decode base64: {}", e))?;

    // Try to get public download/pictures directory
    #[cfg(not(target_os = "android"))]
    let download_dir = dirs::download_dir();

    #[cfg(target_os = "android")]
    let download_dir = {
        // On Android, we prefer /storage/emulated/0/Download or /storage/emulated/0/Pictures
        let android_download = std::path::PathBuf::from("/storage/emulated/0/Download");
        if android_download.exists() {
            Some(android_download)
        } else {
            let android_pictures = std::path::PathBuf::from("/storage/emulated/0/Pictures");
            if android_pictures.exists() {
                Some(android_pictures)
            } else {
                None
            }
        }
    };

    let save_dir = download_dir.unwrap_or_else(|| {
        // Fallback to app data dir if no public dir found
        app.path()
            .app_data_dir()
            .unwrap_or_else(|_| std::path::PathBuf::from("."))
    });

    if !save_dir.exists() {
        fs::create_dir_all(&save_dir).map_err(|e| format!("Failed to create directory: {}", e))?;
    }

    let safe_filename = std::path::Path::new(&filename)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image.png");
    let file_path = save_dir.join(safe_filename);
    fs::write(&file_path, bytes).map_err(|e| format!("Failed to write file: {}", e))?;

    Ok(file_path.to_string_lossy().to_string())
}
