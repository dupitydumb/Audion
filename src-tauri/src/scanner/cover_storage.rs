// Cover image storage and management
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{Connection, Result};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

/// App data directory set from Tauri's app.path().app_data_dir()
/// This ensures cross-platform compatibility (desktop + Android/iOS)
static APP_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Initialize the app data directory. Must be called during app setup.
pub fn init_app_data_dir(dir: PathBuf) {
    let _ = APP_DATA_DIR.set(dir);
}

/// Image format detection
#[derive(Debug, Clone, Copy)]
pub enum ImageFormat {
    Jpeg,
    Png,
    Webp,
}

impl ImageFormat {
    /// Detect format from raw image bytes
    pub fn from_bytes(data: &[u8]) -> Option<Self> {
        if data.len() < 4 {
            return None;
        }

        // JPEG: FF D8 FF
        if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return Some(ImageFormat::Jpeg);
        }

        // PNG: 89 50 4E 47
        if data.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
            return Some(ImageFormat::Png);
        }

        // WebP: RIFF....WEBP
        if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
            return Some(ImageFormat::Webp);
        }

        None
    }

    /// Get file extension
    pub fn extension(&self) -> &'static str {
        match self {
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Png => "png",
            ImageFormat::Webp => "webp",
        }
    }
}

/// Get the covers directory path
/// Uses the app data dir set by Tauri (cross-platform),
/// with fallback to APPDATA on Windows for backwards compatibility.
pub fn get_covers_directory() -> std::result::Result<PathBuf, String> {
    let base_dir = if let Some(dir) = APP_DATA_DIR.get() {
        // Use Tauri-provided app data dir (works on all platforms)
        dir.clone()
    } else {
        // Fallback: try APPDATA (Windows) or dirs crate
        #[cfg(target_os = "windows")]
        {
            let app_data = std::env::var("APPDATA")
                .map_err(|_| "Failed to get APPDATA environment variable".to_string())?;
            PathBuf::from(app_data).join("com.audionplayer.audion")
        }
        #[cfg(not(target_os = "windows"))]
        {
            dirs::data_dir()
                .ok_or_else(|| "Failed to get data directory".to_string())?
                .join("com.audionplayer.audion")
        }
    };

    let covers_dir = base_dir.join("covers");

    // Create directories if they don't exist
    fs::create_dir_all(&covers_dir)
        .map_err(|e| format!("Failed to create covers directory: {}", e))?;

    Ok(covers_dir)
}

/// Fallback discovery helper: returns legacy covers directory (com.audion.app/covers) if it exists
pub fn get_legacy_covers_directory() -> Option<PathBuf> {
    if let Some(dir) = APP_DATA_DIR.get() {
        let dir_str = dir.to_string_lossy();
        if dir_str.contains("com.audionplayer.audion") {
            let legacy = PathBuf::from(dir_str.replace("com.audionplayer.audion", "com.audion.app")).join("covers");
            if legacy.exists() {
                return Some(legacy);
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(app_data) = std::env::var("APPDATA") {
            let legacy_covers = PathBuf::from(app_data).join("com.audion.app").join("covers");
            if legacy_covers.exists() {
                return Some(legacy_covers);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(dir) = dirs::data_dir() {
            let legacy_covers = dir.join("com.audion.app").join("covers");
            if legacy_covers.exists() {
                return Some(legacy_covers);
            }
        }
    }
    None
}

/// Get the tracks covers subdirectory
pub fn get_tracks_covers_directory() -> Result<PathBuf, String> {
    let covers_dir = get_covers_directory()?;
    let tracks_dir = covers_dir.join("tracks");

    fs::create_dir_all(&tracks_dir)
        .map_err(|e| format!("Failed to create tracks covers directory: {}", e))?;

    Ok(tracks_dir)
}

/// Get the albums covers subdirectory
pub fn get_albums_covers_directory() -> Result<PathBuf, String> {
    let covers_dir = get_covers_directory()?;
    let albums_dir = covers_dir.join("albums");

    fs::create_dir_all(&albums_dir)
        .map_err(|e| format!("Failed to create albums covers directory: {}", e))?;

    Ok(albums_dir)
}

/// Save track cover image to file
/// Returns the file path as a string
pub fn save_track_cover(track_id: i64, image_data: &[u8]) -> Result<String, String> {
    let tracks_dir = get_tracks_covers_directory()?;

    // Detect image format
    let format = ImageFormat::from_bytes(image_data)
        .ok_or_else(|| "Unsupported or invalid image format".to_string())?;

    let filename = format!("{}.{}", track_id, format.extension());
    let file_path = tracks_dir.join(&filename);

    // Write image data to file
    fs::write(&file_path, image_data).map_err(|e| format!("Failed to write cover file: {}", e))?;

    Ok(file_path.to_string_lossy().to_string())
}

/// Save track cover from base64 string (for migration)
pub fn save_track_cover_from_base64(track_id: i64, base64_data: &str) -> Result<String, String> {
    // Decode base64
    let image_bytes = STANDARD
        .decode(base64_data)
        .map_err(|e| format!("Failed to decode base64: {}", e))?;

    save_track_cover(track_id, &image_bytes)
}

/// Save album art image to file
/// Returns the file path as a string
pub fn save_album_art(album_id: i64, image_data: &[u8]) -> Result<String, String> {
    let albums_dir = get_albums_covers_directory()?;

    // Detect image format
    let format = ImageFormat::from_bytes(image_data)
        .ok_or_else(|| "Unsupported or invalid image format".to_string())?;

    let filename = format!("{}.{}", album_id, format.extension());
    let file_path = albums_dir.join(&filename);

    // Write image data to file
    fs::write(&file_path, image_data)
        .map_err(|e| format!("Failed to write album art file: {}", e))?;

    Ok(file_path.to_string_lossy().to_string())
}

/// Save album art from base64 string (for migration)
pub fn save_album_art_from_base64(album_id: i64, base64_data: &str) -> Result<String, String> {
    // Decode base64
    let image_bytes = STANDARD
        .decode(base64_data)
        .map_err(|e| format!("Failed to decode base64: {}", e))?;

    save_album_art(album_id, &image_bytes)
}

/// save a track's embedded cover art (track_cover) and,
/// if the album doesn't already have art, the album art too
/// then persist the resulting path(s) onto the DB rows
/// sinceinsert_or_update_track only writes tag/metadata columns
pub fn persist_track_covers(
    conn: &Connection,
    track_id: i64,
    track: &crate::db::models::TrackInsert,
) {
    if let Some(ref cover_bytes) = track.track_cover {
        match save_track_cover(track_id, cover_bytes) {
            Ok(path) => {
                if let Err(e) =
                    crate::db::queries::update_track_cover_path(conn, track_id, Some(&path))
                {
                    eprintln!(
                        "[Cover] Failed to persist track_cover path for track {track_id}: {e}"
                    );
                }
            }
            Err(e) => eprintln!("[Cover] Failed to save track_cover for track {track_id}: {e}"),
        }
    }

    if let Some(ref art_bytes) = track.album_art {
        let album_id: Option<i64> = conn
            .query_row(
                "SELECT album_id FROM tracks WHERE id = ?1",
                [track_id],
                |row| row.get(0),
            )
            .ok()
            .flatten();

        if let Some(album_id) = album_id {
            let has_art: bool = conn
                .query_row(
                    "SELECT art_path IS NOT NULL FROM albums WHERE id = ?1",
                    [album_id],
                    |row| row.get(0),
                )
                .unwrap_or(false);

            if !has_art {
                match save_album_art(album_id, art_bytes) {
                    Ok(art_path) => {
                        if let Err(e) = crate::db::queries::update_album_art_path(
                            conn,
                            album_id,
                            Some(&art_path),
                        ) {
                            eprintln!(
                                "[Cover] Failed to persist album art path for album {album_id}: {e}"
                            );
                        }
                    }
                    Err(e) => {
                        eprintln!("[Cover] Failed to save album art for album {album_id}: {e}")
                    }
                }
            }
        }
    }
}

/// Get cover file path for a track (verifies file exists, with fallback discovery)
pub fn get_track_cover_file_path(conn: &Connection, track_id: i64) -> Result<Option<String>> {
    let path: Option<String> = conn
        .query_row(
            "SELECT track_cover_path FROM tracks WHERE id = ?1",
            [track_id],
            |row| row.get(0),
        )
        .ok()
        .flatten();

    // Verify file exists
    if let Some(ref p) = path {
        if std::path::Path::new(p).exists() {
            return Ok(Some(p.clone()));
        }
        // Fallback 1: check com.audion.app if path has com.audionplayer.audion
        if p.contains("com.audionplayer.audion") {
            let legacy = p.replace("com.audionplayer.audion", "com.audion.app");
            if std::path::Path::new(&legacy).exists() {
                return Ok(Some(legacy));
            }
        }
        // Fallback 2: check com.audionplayer.audion if path has com.audion.app
        if p.contains("com.audion.app") {
            let current = p.replace("com.audion.app", "com.audionplayer.audion");
            if std::path::Path::new(&current).exists() {
                return Ok(Some(current));
            }
        }
    }

    // Fallback 3: probe disk for {track_id}.{jpg,png,webp} in current and legacy covers directories
    for ext in &["jpg", "png", "webp"] {
        if let Ok(tracks_dir) = get_tracks_covers_directory() {
            let candidate = tracks_dir.join(format!("{}.{}", track_id, ext));
            if candidate.exists() {
                return Ok(Some(candidate.to_string_lossy().to_string()));
            }
        }
        if let Some(legacy_covers) = get_legacy_covers_directory() {
            let candidate = legacy_covers.join("tracks").join(format!("{}.{}", track_id, ext));
            if candidate.exists() {
                return Ok(Some(candidate.to_string_lossy().to_string()));
            }
        }
    }

    Ok(None)
}

/// Get cover file path for an album (verifies file exists, with fallback discovery)
pub fn get_album_art_file_path(conn: &Connection, album_id: i64) -> Result<Option<String>> {
    let path: Option<String> = conn
        .query_row(
            "SELECT art_path FROM albums WHERE id = ?1",
            [album_id],
            |row| row.get(0),
        )
        .ok()
        .flatten();

    // Verify file exists
    if let Some(ref p) = path {
        if std::path::Path::new(p).exists() {
            return Ok(Some(p.clone()));
        }
        // Fallback 1: check com.audion.app if path has com.audionplayer.audion
        if p.contains("com.audionplayer.audion") {
            let legacy = p.replace("com.audionplayer.audion", "com.audion.app");
            if std::path::Path::new(&legacy).exists() {
                return Ok(Some(legacy));
            }
        }
        // Fallback 2: check com.audionplayer.audion if path has com.audion.app
        if p.contains("com.audion.app") {
            let current = p.replace("com.audion.app", "com.audionplayer.audion");
            if std::path::Path::new(&current).exists() {
                return Ok(Some(current));
            }
        }
    }

    // Fallback 3: probe disk for {album_id}.{jpg,png,webp} in current and legacy covers directories
    for ext in &["jpg", "png", "webp"] {
        if let Ok(albums_dir) = get_albums_covers_directory() {
            let candidate = albums_dir.join(format!("{}.{}", album_id, ext));
            if candidate.exists() {
                return Ok(Some(candidate.to_string_lossy().to_string()));
            }
        }
        if let Some(legacy_covers) = get_legacy_covers_directory() {
            let candidate = legacy_covers.join("albums").join(format!("{}.{}", album_id, ext));
            if candidate.exists() {
                return Ok(Some(candidate.to_string_lossy().to_string()));
            }
        }
    }

    Ok(None)
}

/// Delete cover file for a track (uses secure deletion with logging, with legacy fallback)
pub fn delete_track_cover_file(track_cover_path: Option<&str>) -> Result<(), String> {
    if let Some(path) = track_cover_path {
        let path_obj = std::path::Path::new(path);
        if path_obj.exists() {
            // Cover files are in app data directory, use direct deletion
            // (secure deletion is for music files in user directories)
            log::debug!("[AUDIT] Deleting track cover file: {:?}", path_obj);
            fs::remove_file(path_obj).map_err(|e| format!("Failed to delete cover file: {}", e))?;
        } else if path.contains("com.audionplayer.audion") {
            let legacy = path.replace("com.audionplayer.audion", "com.audion.app");
            let legacy_obj = std::path::Path::new(&legacy);
            if legacy_obj.exists() {
                log::debug!("[AUDIT] Deleting legacy track cover file: {:?}", legacy_obj);
                let _ = fs::remove_file(legacy_obj);
            }
        }
    }
    Ok(())
}

/// Delete album art file (uses logging for audit trail, with legacy fallback)
pub fn delete_album_art_file(art_path: Option<&str>) -> Result<(), String> {
    if let Some(path) = art_path {
        let path_obj = std::path::Path::new(path);
        if path_obj.exists() {
            // Album art files are in app data directory, use direct deletion
            log::debug!("[AUDIT] Deleting album art file: {:?}", path_obj);
            fs::remove_file(path_obj)
                .map_err(|e| format!("Failed to delete album art file: {}", e))?;
        } else if path.contains("com.audionplayer.audion") {
            let legacy = path.replace("com.audionplayer.audion", "com.audion.app");
            let legacy_obj = std::path::Path::new(&legacy);
            if legacy_obj.exists() {
                log::debug!("[AUDIT] Deleting legacy album art file: {:?}", legacy_obj);
                let _ = fs::remove_file(legacy_obj);
            }
        }
    }
    Ok(())
}

/// Clean up orphaned cover files (covers without corresponding tracks/albums)
pub fn cleanup_orphaned_covers(conn: &Connection) -> Result<usize, String> {
    let mut deleted_count = 0;

    // 1: Load all valid IDs from database

    // Get all track IDs at once
    let track_ids: HashSet<i64> = {
        let mut stmt = conn
            .prepare("SELECT id FROM tracks")
            .map_err(|e| format!("Failed to prepare track IDs query: {}", e))?;

        let ids = stmt
            .query_map([], |row| row.get(0))
            .map_err(|e| format!("Failed to query track IDs: {}", e))?
            .collect::<std::result::Result<HashSet<i64>, _>>()
            .map_err(|e| format!("Failed to collect track IDs: {}", e))?;

        ids
    };

    // Get all album IDs at once
    let album_ids: HashSet<i64> = {
        let mut stmt = conn
            .prepare("SELECT id FROM albums")
            .map_err(|e| format!("Failed to prepare album IDs query: {}", e))?;

        let ids = stmt
            .query_map([], |row| row.get(0))
            .map_err(|e| format!("Failed to query album IDs: {}", e))?
            .collect::<std::result::Result<HashSet<i64>, _>>()
            .map_err(|e| format!("Failed to collect album IDs: {}", e))?;

        ids
    };

    // 2: Clean up track covers

    let tracks_dir = get_tracks_covers_directory()?;
    if tracks_dir.exists() {
        for entry in fs::read_dir(&tracks_dir)
            .map_err(|e| format!("Failed to read tracks covers directory: {}", e))?
        {
            let entry = entry.map_err(|e| format!("Failed to read directory entry: {}", e))?;
            let path = entry.path();

            if path.is_file() {
                // Extract track_id from filename (e.g., "123.jpg" -> 123)
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    if let Ok(track_id) = stem.parse::<i64>() {
                        // Check against in-memory HashSet
                        if !track_ids.contains(&track_id) {
                            // Track doesn't exist, delete the cover file
                            if let Err(e) = fs::remove_file(&path) {
                                eprintln!(
                                    "Failed to delete orphaned track cover {:?}: {}",
                                    path, e
                                );
                            } else {
                                deleted_count += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    // 3: Clean up album art

    let albums_dir = get_albums_covers_directory()?;
    if albums_dir.exists() {
        for entry in fs::read_dir(&albums_dir)
            .map_err(|e| format!("Failed to read albums covers directory: {}", e))?
        {
            let entry = entry.map_err(|e| format!("Failed to read directory entry: {}", e))?;
            let path = entry.path();

            if path.is_file() {
                // Extract album_id from filename (e.g., "456.jpg" -> 456)
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    if let Ok(album_id) = stem.parse::<i64>() {
                        // Check against in-memory HashSet
                        if !album_ids.contains(&album_id) {
                            // Album doesn't exist, delete the art file
                            if let Err(e) = fs::remove_file(&path) {
                                eprintln!("Failed to delete orphaned album art {:?}: {}", path, e);
                            } else {
                                deleted_count += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(deleted_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_image_format_detection() {
        // JPEG
        let jpeg_bytes = vec![0xFF, 0xD8, 0xFF, 0xE0];
        assert!(matches!(
            ImageFormat::from_bytes(&jpeg_bytes),
            Some(ImageFormat::Jpeg)
        ));

        // PNG
        let png_bytes = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        assert!(matches!(
            ImageFormat::from_bytes(&png_bytes),
            Some(ImageFormat::Png)
        ));

        // Invalid
        let invalid_bytes = vec![0x00, 0x00, 0x00, 0x00];
        assert!(ImageFormat::from_bytes(&invalid_bytes).is_none());
    }

    #[test]
    fn test_format_extension() {
        assert_eq!(ImageFormat::Jpeg.extension(), "jpg");
        assert_eq!(ImageFormat::Png.extension(), "png");
        assert_eq!(ImageFormat::Webp.extension(), "webp");
    }
}


/// Return the subdirectory used to store downscaled grid thumbnails (`<covers_dir>/thumbs`).
pub fn get_thumbs_directory() -> std::result::Result<PathBuf, String> {
    let thumbs_dir = get_covers_directory()?.join("thumbs");
    fs::create_dir_all(&thumbs_dir)
        .map_err(|e| format!("Failed to create thumbnails directory: {}", e))?;
    Ok(thumbs_dir)
}

/// Generate (or reuse cached) a downscaled JPEG thumbnail for a local cover file.
/// - Re-uses the original path directly when the source image is already <= `max_dim` on both axes.
/// - Keys the cache file by `(file_path, file_size, mtime_secs, max_dim)` so updated cover art
///   automatically invalidates stale thumbnails.
pub fn get_or_create_cover_thumbnail(
    file_path: &str,
    max_dim: u32,
) -> std::result::Result<String, String> {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    use std::time::UNIX_EPOCH;

    let trimmed = file_path.trim();
    if trimmed.is_empty() {
        return Err("Empty cover path".to_string());
    }

    let clamped = max_dim.clamp(64, 600);
    let src_path = PathBuf::from(trimmed);
    let meta = fs::metadata(&src_path)
        .map_err(|e| format!("Cover file unavailable: {}", e))?;
    if !meta.is_file() {
        return Err("Cover path is not a file".to_string());
    }

    let file_size = meta.len();
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let mut hasher = DefaultHasher::new();
    trimmed.hash(&mut hasher);
    file_size.hash(&mut hasher);
    mtime_secs.hash(&mut hasher);
    clamped.hash(&mut hasher);
    let hash = hasher.finish();

    let thumbs_dir = get_thumbs_directory()?;
    let thumb_path = thumbs_dir.join(format!("{:016x}_{}.jpg", hash, clamped));

    if thumb_path.is_file() {
        return Ok(thumb_path.to_string_lossy().to_string());
    }

    let img = image::open(&src_path)
        .map_err(|e| format!("Failed to decode cover image: {}", e))?;

    if img.width() <= clamped && img.height() <= clamped {
        return Ok(trimmed.to_string());
    }

    let resized = img.thumbnail(clamped, clamped);
    let rgb = resized.to_rgb8();

    let mut encoded: Vec<u8> = Vec::with_capacity(32 * 1024);
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, 82);
    encoder
        .encode_image(&rgb)
        .map_err(|e| format!("Failed to encode thumbnail JPEG: {}", e))?;

    // Atomic write via sibling temp file so concurrent readers never see partial JPEGs
    let tmp_path = thumbs_dir.join(format!("{:016x}_{}.tmp", hash, clamped));
    fs::write(&tmp_path, &encoded)
        .map_err(|e| format!("Failed to write temp thumbnail: {}", e))?;
    if let Err(_) = fs::rename(&tmp_path, &thumb_path) {
        let _ = fs::remove_file(&tmp_path);
        if !thumb_path.is_file() {
            fs::write(&thumb_path, &encoded)
                .map_err(|e| format!("Failed to write thumbnail: {}", e))?;
        }
    }

    Ok(thumb_path.to_string_lossy().to_string())
}
