// Audio save and metadata commands
use futures::StreamExt;
use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::Tag;
use metaflac::Tag as FlacTag;
use mp4ameta::{Img, Tag as Mp4Tag};
// use ratio_metadata::{...}; // Import ratio-metadata functions
use rand;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::{command, AppHandle, Emitter, State};

use crate::db::{self, Database};

#[derive(serde::Deserialize)]
pub struct DownloadAudioInput {
    pub url: String,
    pub path: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub track_number: Option<i32>,
    pub disc_number: Option<i32>,
    pub duration: Option<i32>,
    pub cover_url: Option<String>,
    pub headers: Option<std::collections::HashMap<String, String>>,
}

#[derive(Clone, serde::Serialize)]
struct DownloadProgress {
    path: String,
    current: u64,
    total: u64,
}

#[command]
pub async fn download_and_save_audio(
    app: AppHandle,
    input: DownloadAudioInput,
    state: State<'_, Database>,
) -> Result<String, String> {
    let path = std::path::Path::new(&input.path);

    // Security: Reject null bytes and any parent-dir traversal segments anywhere in the path
    if input.path.contains('\0')
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Security Error: Invalid download path".to_string());
    }

    // Security: Validate final filename within parent directory
    if let Some(parent) = path.parent() {
        crate::utils::resolve_path(
            parent,
            path.file_name().unwrap_or_default().to_str().unwrap_or(""),
        )
        .map_err(|e| format!("Security Error: {}", e))?;
    } else {
        return Err("Invalid path: No parent directory".to_string());
    }

    // Debug: Log input values
    println!("[Metadata] Saving to path: {}", &input.path);

    // Ensure parent directory exists
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create directory: {}", e))?;
    }

    // Download the audio file from URL with progress
    println!("[Metadata] Downloading audio from URL...");
    download_file_with_progress(&app, &input.url, &input.path, input.headers.as_ref()).await?;

    // Probe the actual file type
    let actual_file_type = Probe::open(path)
        .ok()
        .and_then(|p| p.guess_file_type().ok())
        .and_then(|p| p.file_type());

    println!("[Metadata] Detected file type: {:?}", actual_file_type);

    // Always correct the file extension to match the detected type
    let final_path = match actual_file_type {
        Some(ft) => {
            let corrected = correct_extension(path, ft);
            if corrected != path {
                println!(
                    "[Metadata] Correcting extension: .{} -> .{}",
                    path.extension().and_then(|e| e.to_str()).unwrap_or(""),
                    corrected.extension().and_then(|e| e.to_str()).unwrap_or("")
                );
                fs::rename(path, &corrected)
                    .map_err(|e| format!("Failed to rename file to correct extension: {}", e))?;
                // Emit progress event after rename so frontend can match on the correct filename
                let _ = app.emit(
                    "download://progress",
                    DownloadProgress {
                        path: corrected.to_string_lossy().to_string(),
                        current: 0,
                        total: 0,
                    },
                );
            }
            corrected
        }
        None => {
            eprintln!(
                "[Metadata] Warning: Could not detect file type, skipping extension correction"
            );
            path.to_path_buf()
        }
    };

    // Normalize path
    let final_path_str = final_path
        .canonicalize()
        .unwrap_or(final_path.clone())
        .to_string_lossy()
        .to_string()
        .replace(r"\\?\", ""); // Remove Windows extended-length prefix

    // Try to write metadata (non-fatal if it fails)
    // Write metadata based on the file extension, since detection might be unreliable
    let final_ext = final_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    // Consolidate cover art retrieval
    let mut cover_data: Option<Vec<u8>> = None;

    // 1. Try to get local cover file path from DB if possible
    // Note: Reusing the logic that was present in write_metadata_to_file
    // Using track_number as track_id seems to be the intended behavior in the existing code
    if let Some(track_id) = input.track_number.map(|n| n as i64) {
        let conn = state.conn.lock().unwrap();
        if let Ok(Some(local_path)) = db::queries::get_track_cover_path(&conn, track_id) {
            if let Ok(data) = std::fs::read(&local_path) {
                println!("[Metadata] Found local cover art at {}", local_path);
                cover_data = Some(data);
            }
        }
    }

    // 2. If not found locally, try to download with retry
    if cover_data.is_none() {
        if let Some(cover_url) = &input.cover_url {
            if !cover_url.is_empty() {
                println!("[Metadata] Downloading cover art from {}", cover_url);
                cover_data = download_cover_with_retry(cover_url).await;
            }
        }
    }

    match final_ext.as_str() {
        "m4a" | "mp4" | "alac" => match write_m4a_metadata(&final_path, &input, cover_data).await {
            Ok(()) => println!("[Metadata] Successfully wrote M4A metadata"),
            Err(e) => eprintln!("[Metadata] Warning: Could not write M4A metadata: {}", e),
        },
        "mp3" | "ogg" | "opus" | "wav" | "aiff" | "aac" => {
            // For other formats handled by lofty
            match write_metadata_to_file(&final_path, &input, cover_data).await {
                Ok(()) => println!("[Metadata] Successfully wrote metadata to file"),
                Err(e) => eprintln!("[Metadata] Warning: Could not write metadata: {}", e),
            }
        }
        "flac" => {
            match write_flac_metadata(&final_path, &input, cover_data) {
                Ok(()) => println!("[Metadata] Successfully wrote FLAC metadata using metaflac"),
                Err(e) => eprintln!("[Metadata] Failed to write FLAC metadata: {}", e),
            }
            return Ok(final_path_str);
        }
        _ => {
            println!(
                "[Metadata] Unknown file extension '{}', skipping metadata write",
                final_ext
            );
        }
    }

    Ok(final_path_str)
}

/// Rename a file's extension to match its actual detected container type.
/// Returns the original path unchanged if the extension is already correct
/// or if the file type has no known preferred extension.
fn correct_extension(path: &Path, file_type: lofty::file::FileType) -> PathBuf {
    let correct_ext = match file_type {
        lofty::file::FileType::Flac => "flac",
        lofty::file::FileType::Mpeg => "mp3",
        lofty::file::FileType::Aac => "aac",
        lofty::file::FileType::Mp4 => "m4a",
        lofty::file::FileType::Vorbis => "ogg",
        lofty::file::FileType::Opus => "opus",
        lofty::file::FileType::Wav => "wav",
        lofty::file::FileType::Aiff => "aiff",
        lofty::file::FileType::Ape => "ape",
        lofty::file::FileType::Speex => "spx",
        _ => return path.to_path_buf(),
    };

    let current_ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    if current_ext == correct_ext {
        path.to_path_buf()
    } else {
        path.with_extension(correct_ext)
    }
}

fn shared_download_client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: std::sync::OnceLock<Result<reqwest::Client, String>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(15))
                .timeout(std::time::Duration::from_secs(300))
                .build()
                .map_err(|e| format!("Failed to build HTTP client: {}", e))
        })
        .as_ref()
        .map_err(|e| e.clone())
}

fn shared_cover_client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: std::sync::OnceLock<Result<reqwest::Client, String>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .http1_only()
                .timeout(std::time::Duration::from_secs(45))
                .build()
                .map_err(|e| format!("Failed to create HTTP client: {}", e))
        })
        .as_ref()
        .map_err(|e| e.clone())
}

async fn download_file_with_progress(
    app: &AppHandle,
    url: &str,
    file_path: &str,
    headers: Option<&std::collections::HashMap<String, String>>,
) -> Result<(), String> {
    // Security: Only allow HTTP(S) download URLs (allows LAN servers like Subsonic/Navidrome)
    let parsed_url = reqwest::Url::parse(url)
        .map_err(|e| format!("Invalid download URL: {}", e))?;
    match parsed_url.scheme() {
        "http" | "https" => {}
        other => return Err(format!("Unsupported download URL scheme: {}", other)),
    }

    let client = shared_download_client()?;
    let mut req = client.get(parsed_url);
    if let Some(hdrs) = headers {
        let mut header_map = reqwest::header::HeaderMap::new();
        for (k, v) in hdrs {
            if let (Ok(name), Ok(val)) = (
                reqwest::header::HeaderName::from_bytes(k.as_bytes()),
                reqwest::header::HeaderValue::from_str(v),
            ) {
                header_map.insert(name, val);
            }
        }
        req = req.headers(header_map);
    }

    let response = req
        .send()
        .await
        .map_err(|e| format!("Failed to download audio: {}", e))?;

    if !response.status().is_success() {
        return Err(format!(
            "Download failed with status: {}",
            response.status()
        ));
    }

    let total_size = response.content_length().unwrap_or(0);
    let mut file =
        fs::File::create(file_path).map_err(|e| format!("Failed to create file: {}", e))?;
    let mut stream = response.bytes_stream();
    let mut downloaded: u64 = 0;

    while let Some(item) = stream.next().await {
        let chunk = item.map_err(|e| format!("Error while downloading: {}", e))?;
        file.write_all(&chunk)
            .map_err(|e| format!("Error while writing to file: {}", e))?;

        downloaded += chunk.len() as u64;

        // Emit progress event
        let _ = app.emit(
            "download://progress",
            DownloadProgress {
                path: file_path.to_string(),
                current: downloaded,
                total: total_size,
            },
        );
    }

    Ok(())
}

#[command]
pub async fn update_track_after_download(
    state: State<'_, Database>,
    track_id: i64,
    local_path: String,
) -> Result<(), String> {
    let conn = state.conn.lock().unwrap();
    db::queries::update_track_after_download(&conn, track_id, &local_path)
        .map_err(|e| format!("Failed to update track after download: {}", e))
}

/// remove all covers that were auto-fetched online
/// (see db::tracks::clear_fetched_cover_urls)
/// returns the ids of the tracks that were cleared so the frontend can purge its caches
#[command]
pub async fn clear_fetched_covers(state: State<'_, Database>) -> Result<Vec<i64>, String> {
    let conn = state.conn.lock().unwrap();
    let ids = db::queries::clear_fetched_cover_urls(&conn)
        .map_err(|e| format!("Failed to clear fetched covers: {}", e))?;

    // same as update_track_cover_url: keep sync in step so a stale cover isn't restored
    for id in &ids {
        if let Ok(Some(track)) = db::queries::get_track_by_id(&conn, *id) {
            let _ = db::queries::enqueue_track_sync_change(&conn, &track, "update");
        }
    }

    Ok(ids)
}

#[command]
pub async fn update_track_cover_url(
    app: tauri::AppHandle,
    state: State<'_, Database>,
    track_id: i64,
    cover_url: Option<String>,
) -> Result<(), String> {
    let conn = state.conn.lock().unwrap();
    db::queries::update_track_cover_url(&conn, track_id, cover_url.as_deref())
        .map_err(|e| format!("Failed to update cover URL: {}", e))?;

    // Enqueue sync change
    if let Ok(Some(track)) = db::queries::get_track_by_id(&conn, track_id) {
        let _ = db::queries::enqueue_track_sync_change(&conn, &track, "update");
    }

    if let Some(ref url) = cover_url {
        if !url.is_empty() && url.starts_with("http") {
            crate::commands::covers::spawn_track_cover_cache(app, state.inner().clone(), track_id, url.clone());
        }
    }

    Ok(())
}

#[command]
pub async fn update_track_duration(
    state: State<'_, Database>,
    track_id: i64,
    duration: i64,
) -> Result<(), String> {
    let conn = state.conn.lock().unwrap();
    db::queries::update_track_duration(&conn, track_id, duration)
        .map_err(|e| format!("Failed to update track duration: {}", e))?;

    // Enqueue sync change
    if let Ok(Some(track)) = db::queries::get_track_by_id(&conn, track_id) {
        let _ = db::queries::enqueue_track_sync_change(&conn, &track, "update");
    }

    Ok(())
}

#[command]
pub async fn update_track_audio_info(
    state: State<'_, Database>,
    track_id: i64,
    format: Option<String>,
    bitrate: Option<i32>,
) -> Result<(), String> {
    let conn = state.conn.lock().unwrap();
    db::tracks::update_track_audio_info(&conn, track_id, format.as_deref(), bitrate)
        .map_err(|e| format!("Failed to update track audio info: {}", e))?;

    if let Ok(Some(track)) = db::queries::get_track_by_id(&conn, track_id) {
        let _ = db::queries::enqueue_track_sync_change(&conn, &track, "update");
    }

    Ok(())
}

#[command]
pub async fn update_local_src(
    state: State<'_, Database>,
    track_id: i64,
    local_src: Option<String>,
) -> Result<(), String> {
    let conn = state.conn.lock().unwrap();
    db::queries::update_local_src(&conn, track_id, local_src.as_deref())
        .map_err(|e| format!("Failed to update local_src: {}", e))
}

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    <Option<T> as serde::Deserialize<'de>>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Default, serde::Deserialize)]
pub struct TrackMetadataUpdateInput {
    pub title: Option<String>,
    pub artist: Option<String>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub album: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub track_number: Option<Option<i32>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub disc_number: Option<Option<i32>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub duration: Option<Option<i32>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub cover_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub metadata_json: Option<Option<String>>,
}

fn write_tags_to_local_file(
    path: &Path,
    patch: &db::tracks::TrackMetadataPatch,
) -> Result<(), String> {
    let mut tagged_file = Probe::open(path)
        .map_err(|e| format!("Failed to open audio file: {}", e))?
        .guess_file_type()
        .map_err(|e| format!("Failed to detect audio format: {}", e))?
        .read()
        .map_err(|e| format!("Failed to read audio tags: {}", e))?;

    let tag = match tagged_file.primary_tag_mut() {
        Some(tag) => tag,
        None => {
            let tag_type = tagged_file.primary_tag_type();
            tagged_file.insert_tag(Tag::new(tag_type));
            tagged_file
                .primary_tag_mut()
                .ok_or_else(|| "Failed to initialize audio tag".to_string())?
        }
    };

    if let Some(ref title) = patch.title {
        let t = title.trim();
        if !t.is_empty() {
            tag.set_title(t.to_string());
        }
    }
    if let Some(ref artist) = patch.artist {
        let a = artist.trim();
        if !a.is_empty() {
            tag.set_artist(a.to_string());
        }
    }
    if let Some(ref album_opt) = patch.album {
        match album_opt {
            Some(a) if !a.trim().is_empty() => tag.set_album(a.trim().to_string()),
            _ => tag.remove_key(ItemKey::AlbumTitle),
        }
    }
    if let Some(track_opt) = patch.track_number {
        match track_opt {
            Some(n) if n > 0 => tag.set_track(n as u32),
            _ => tag.remove_key(ItemKey::TrackNumber),
        }
    }
    if let Some(disc_opt) = patch.disc_number {
        match disc_opt {
            Some(n) if n > 0 => tag.set_disk(n as u32),
            _ => tag.remove_key(ItemKey::DiscNumber),
        }
    }

    tag.save_to_path(path, WriteOptions::default())
        .map_err(|e| format!("Failed to save audio tags: {}", e))
}

#[command]
pub async fn update_track_metadata(
    app: tauri::AppHandle,
    state: State<'_, Database>,
    track_id: i64,
    metadata: TrackMetadataUpdateInput,
    write_to_file: Option<bool>,
) -> Result<db::models::Track, String> {
    let patch = db::tracks::TrackMetadataPatch {
        title: metadata.title,
        artist: metadata.artist,
        album: metadata.album,
        track_number: metadata.track_number.map(|v| v.filter(|&n| n > 0)),
        disc_number: metadata.disc_number.map(|v| v.filter(|&n| n > 0)),
        duration: metadata.duration.map(|v| v.filter(|&d| d >= 0)),
        cover_url: metadata.cover_url,
        metadata_json: metadata.metadata_json,
    };

    let (updated_track, folders) = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        let track = db::tracks::update_track_metadata(&conn, track_id, &patch)
            .map_err(|e| format!("Failed to update track metadata: {}", e))?
            .ok_or_else(|| format!("Track {} not found", track_id))?;

        let _ = db::queries::enqueue_track_sync_change(&conn, &track, "update");
        let folders = db::queries::get_music_folders(&conn).unwrap_or_default();
        (track, folders)
    };

    if let Some(ref url) = updated_track.cover_url {
        if !url.is_empty() && url.starts_with("http") {
            crate::commands::covers::spawn_track_cover_cache(
                app,
                state.inner().clone(),
                track_id,
                url.clone(),
            );
        }
    }

    if write_to_file.unwrap_or(false) {
        let is_local = updated_track.source_type.as_deref().unwrap_or("local") == "local"
            && !updated_track.path.starts_with("http://")
            && !updated_track.path.starts_with("https://");
        if is_local && folders.iter().any(|f| super::library::path_is_within(&updated_track.path, f)) {
            let file_path = Path::new(&updated_track.path);
            if file_path.exists() {
                write_tags_to_local_file(file_path, &patch)?;
                if let Ok(meta) = std::fs::metadata(file_path) {
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64);
                    let size = Some(meta.len() as i64);
                    let conn = state.conn.lock().map_err(|e| e.to_string())?;
                    let _ = db::tracks::update_track_identity(
                        &conn,
                        track_id,
                        None,
                        mtime,
                        size,
                    );
                }
            }
        }
    }

    Ok(updated_track)
}

async fn write_metadata_to_file(
    path: &Path,
    input: &DownloadAudioInput,
    cover_data: Option<Vec<u8>>,
) -> Result<(), String> {
    // Read the file for metadata with better error handling
    let mut tagged_file = match Probe::open(path) {
        Ok(probe) => match probe.guess_file_type() {
            Ok(probe_with_type) => match probe_with_type.read() {
                Ok(file) => file,
                Err(e) => {
                    eprintln!(
                        "[Metadata] Failed to read file tags: {}. Skipping metadata write.",
                        e
                    );
                    return Ok(()); // Don't fail, just skip
                }
            },
            Err(e) => {
                eprintln!(
                    "[Metadata] Failed to guess file type: {}. Skipping metadata write.",
                    e
                );
                return Ok(());
            }
        },
        Err(e) => {
            eprintln!(
                "[Metadata] Failed to open file for metadata: {}. Skipping metadata write.",
                e
            );
            return Ok(());
        }
    };

    // Get or create primary tag
    let tag = match tagged_file.primary_tag_mut() {
        Some(tag) => tag,
        None => {
            let tag_type = tagged_file.primary_tag_type();
            tagged_file.insert_tag(Tag::new(tag_type));
            match tagged_file.primary_tag_mut() {
                Some(tag) => tag,
                None => {
                    eprintln!("[Metadata] Failed to create tag. Skipping metadata write.");
                    return Ok(());
                }
            }
        }
    };

    // Helper function to sanitize strings
    fn sanitize_string(s: &str) -> String {
        s.chars()
            .filter(|c| {
                c.is_ascii()
                    || c.is_alphanumeric()
                    || c.is_whitespace()
                    || matches!(
                        c,
                        '.' | '-'
                            | '_'
                            | '('
                            | ')'
                            | '['
                            | ']'
                            | ':'
                            | ';'
                            | ','
                            | '!'
                            | '?'
                            | '\''
                            | '"'
                    )
            })
            .collect::<String>()
            .trim()
            .to_string()
    }

    // Set metadata with validation
    if let Some(title) = &input.title {
        let clean_title = sanitize_string(title);
        if !clean_title.is_empty() && clean_title.len() <= 255 {
            tag.set_title(clean_title);
        }
    }
    if let Some(artist) = &input.artist {
        let clean_artist = sanitize_string(artist);
        if !clean_artist.is_empty() && clean_artist.len() <= 255 {
            tag.set_artist(clean_artist);
        }
    }
    if let Some(album) = &input.album {
        let clean_album = sanitize_string(album);
        if !clean_album.is_empty() && clean_album.len() <= 255 {
            tag.set_album(clean_album);
        }
    }
    if let Some(track_num) = input.track_number {
        if track_num > 0 && track_num <= 255 {
            tag.set_track(track_num as u32);
        }
    }
    if let Some(disc_num) = input.disc_number {
        if disc_num > 0 && disc_num <= 255 {
            tag.set_disk(disc_num as u32);
        }
    }

    // If we have cover data, embed it
    if let Some(cover_data) = cover_data {
        if cover_data.len() > 0 && cover_data.len() <= 10 * 1024 * 1024 {
            let mime_type = if cover_data.starts_with(&[0xFF, 0xD8, 0xFF]) {
                Some(MimeType::Jpeg)
            } else if cover_data.starts_with(b"\x89PNG\r\n\x1a\n") {
                Some(MimeType::Png)
            } else if cover_data.starts_with(b"GIF87a") || cover_data.starts_with(b"GIF89a") {
                Some(MimeType::Gif)
            } else {
                None
            };
            if let Some(mime) = mime_type {
                let picture =
                    Picture::unchecked(cover_data)
                        .pic_type(PictureType::CoverFront)
                        .mime_type(mime)
                        .into();
                tag.push_picture(picture);
                println!("[Metadata] Added cover art to file");
            } else {
                eprintln!("[Metadata] Unsupported image format for cover art");
            }
        } else {
            eprintln!(
                "[Metadata] Cover art data size invalid: {} bytes",
                cover_data.len()
            );
        }
    }

    // Save the metadata with error handling
    match tag.save_to_path(path, WriteOptions::default()) {
        Ok(_) => {
            println!("[Metadata] Successfully saved metadata");
            Ok(())
        }
        Err(e) => {
            eprintln!(
                "[Metadata] Failed to save metadata: {}. File may be read-only or corrupted.",
                e
            );
            Ok(()) // Don't fail the download
        }
    }
}

#[derive(Debug)]
pub enum CoverDownloadError {
    HttpError(reqwest::StatusCode, Option<u64>), // status, retry-after seconds
    NetworkError(String),
    ValidationError(String),
}

impl std::fmt::Display for CoverDownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CoverDownloadError::HttpError(status, retry_after) => {
                if let Some(secs) = retry_after {
                    write!(f, "HTTP {} (retry after {}s)", status, secs)
                } else {
                    write!(f, "HTTP {}", status)
                }
            }
            CoverDownloadError::NetworkError(e) => write!(f, "Network error: {}", e),
            CoverDownloadError::ValidationError(e) => write!(f, "Validation error: {}", e),
        }
    }
}

impl std::error::Error for CoverDownloadError {}

async fn download_cover_once(url: &str) -> Result<Vec<u8>, CoverDownloadError> {
    // Validate URL
    if url.is_empty() || !url.starts_with("http") {
        return Err(CoverDownloadError::ValidationError("Invalid cover URL".to_string()));
    }

    let client = shared_cover_client()
        .map_err(|e| CoverDownloadError::NetworkError(e))?;

    let response = match client
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .header("Accept", "image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8")
        .send()
        .await {
        Ok(resp) => resp,
        Err(e) => {
            eprintln!("[Metadata] Reqwest error (debug): {:#?}", e);
            return Err(CoverDownloadError::NetworkError(format!("Failed to fetch cover: {}", e)));
        }
    };

    let status = response.status();
    if !status.is_success() {
        // Check for Retry-After header on 429/503
        let retry_after = if status.as_u16() == 429 || status.as_u16() == 503 {
            response.headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
        } else {
            None
        };
        return Err(CoverDownloadError::HttpError(status, retry_after));
    }

    // Check content length header
    if let Some(len) = response.content_length() {
        if len == 0 {
            return Err(CoverDownloadError::ValidationError("Empty cover image".to_string()));
        }
        if len > 10 * 1024 * 1024 {
            return Err(CoverDownloadError::ValidationError(format!("Cover image too large: {} bytes", len)));
        }
    }

    let bytes = response
        .bytes()
        .await
        .map_err(|e| CoverDownloadError::NetworkError(format!("Failed to read cover data: {}", e)))?;

    let data = bytes.to_vec();

    // Final size check
    if data.is_empty() {
        return Err(CoverDownloadError::ValidationError("Empty cover data received".to_string()));
    }
    if data.len() > 10 * 1024 * 1024 {
        return Err(CoverDownloadError::ValidationError(format!("Cover data too large: {} bytes", data.len())));
    }

    // Basic validation - check if it looks like an image
    if data.len() < 4 {
        return Err(CoverDownloadError::ValidationError("Cover data too small to be a valid image".to_string()));
    }

    // Check magic bytes for common image formats
    let is_valid_image = data.starts_with(&[0xFF, 0xD8, 0xFF]) || // JPEG
                        data.starts_with(b"\x89PNG\r\n\x1a\n") || // PNG
                        data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") || // GIF
                        data.starts_with(b"RIFF") && data.len() >= 12 && &data[8..12] == b"WEBP" || // WebP
                        data.starts_with(&[0x42, 0x4D]); // BMP

    if !is_valid_image {
        return Err(CoverDownloadError::ValidationError("Cover data does not appear to be a valid image".to_string()));
    }

    Ok(data)
}

pub async fn download_cover(url: &str) -> Result<Vec<u8>, String> {
    download_cover_once(url).await.map_err(|e| e.to_string())
}

async fn download_cover_with_retry(url: &str) -> Option<Vec<u8>> {
    let mut attempts = 0;
    let max_attempts = 3;
    let mut backoff = 1;

    loop {
        attempts += 1;
        match download_cover_once(url).await {
            Ok(data) => return Some(data),
            Err(e) => {
                let is_rate_limited = matches!(e, CoverDownloadError::HttpError(status, _) if status.as_u16() == 429);
                let retry_after = match e {
                    CoverDownloadError::HttpError(_, Some(secs)) => secs,
                    _ => 0,
                };

                eprintln!(
                    "[Metadata] Failed to download cover (attempt {}/{}): {}",
                    attempts, max_attempts, e
                );

                if attempts >= max_attempts {
                    eprintln!(
                        "[Metadata] Giving up on cover download after {} attempts",
                        max_attempts
                    );
                    return None;
                }

                // For rate limiting, respect Retry-After header with jitter
                let wait_secs = if is_rate_limited && retry_after > 0 {
                    retry_after.min(60) // cap at 60s
                } else {
                    backoff
                };

                // Add jitter (±25%) to prevent thundering herd
                let jitter = rand::random::<f64>() * 0.5 - 0.25;
                let wait_ms = ((wait_secs as f64) * 1000.0 * (1.0 + jitter)) as u64;

                tokio::time::sleep(tokio::time::Duration::from_millis(wait_ms)).await;
                backoff = (backoff * 2).min(30); // cap exponential backoff at 30s
            }
        }
    }
}

/// Read metadata from an audio file gracefully
pub fn read_metadata_gracefully(path: &Path) -> Option<lofty::tag::Tag> {
    match Probe::open(path) {
        Ok(probe) => match probe.guess_file_type() {
            Ok(probe_with_type) => match probe_with_type.read() {
                Ok(tagged_file) => {
                    if let Some(tag) = tagged_file.primary_tag() {
                        Some(tag.clone())
                    } else {
                        // Try to get any tag
                        tagged_file.tags().get(0).cloned()
                    }
                }
                Err(e) => {
                    eprintln!(
                        "[Metadata] Failed to read metadata from {}: {}",
                        path.display(),
                        e
                    );
                    None
                }
            },
            Err(e) => {
                eprintln!(
                    "[Metadata] Failed to guess file type for {}: {}",
                    path.display(),
                    e
                );
                None
            }
        },
        Err(e) => {
            eprintln!(
                "[Metadata] Failed to open file for metadata reading {}: {}",
                path.display(),
                e
            );
            None
        }
    }
}

/// Extract basic metadata fields from a tag
pub fn extract_metadata_fields(
    tag: &lofty::tag::Tag,
) -> (Option<String>, Option<String>, Option<String>, Option<u32>) {
    let title = tag.title().map(|s| s.to_string());
    let artist = tag.artist().map(|s| s.to_string());
    let album = tag.album().map(|s| s.to_string());
    let track_number = tag.track();

    (title, artist, album, track_number)
}

async fn write_m4a_metadata(
    path: &Path,
    input: &DownloadAudioInput,
    cover_data: Option<Vec<u8>>,
) -> Result<(), String> {
    // Read the M4A file with better error handling
    let mut tag = match Mp4Tag::read_from_path(path) {
        Ok(tag) => tag,
        Err(e) => {
            eprintln!("[Metadata] Failed to read M4A container: {}. File may not be a valid M4A/MP4 or may be corrupted. Skipping metadata write.", e);
            return Ok(());
        }
    };

    // Helper function to sanitize strings
    fn sanitize_string(s: &str) -> String {
        s.chars()
            .filter(|c| {
                c.is_ascii()
                    || c.is_alphanumeric()
                    || c.is_whitespace()
                    || matches!(
                        c,
                        '.' | '-'
                            | '_'
                            | '('
                            | ')'
                            | '['
                            | ']'
                            | ':'
                            | ';'
                            | ','
                            | '!'
                            | '?'
                            | '\''
                            | '"'
                    )
            })
            .collect::<String>()
            .trim()
            .to_string()
    }

    // Set metadata with validation
    if let Some(title) = &input.title {
        let clean_title = sanitize_string(title);
        if !clean_title.is_empty() && clean_title.len() <= 255 {
            tag.set_title(clean_title);
        }
    }
    if let Some(artist) = &input.artist {
        let clean_artist = sanitize_string(artist);
        if !clean_artist.is_empty() && clean_artist.len() <= 255 {
            tag.set_artist(clean_artist);
        }
    }
    if let Some(album) = &input.album {
        let clean_album = sanitize_string(album);
        if !clean_album.is_empty() && clean_album.len() <= 255 {
            tag.set_album(clean_album);
        }
    }
    if let Some(track_num) = input.track_number {
        if track_num > 0 && (track_num as u32) <= u16::MAX as u32 {
            tag.set_track_number(track_num as u16);
        }
    }
    if let Some(disc_num) = input.disc_number {
        if disc_num > 0 && (disc_num as u32) <= u16::MAX as u32 {
            tag.set_disc_number(disc_num as u16);
        }
    }

    // Download and set cover art if URL provided
    if let Some(cover_data) = cover_data {
        if cover_data.len() > 0 && cover_data.len() <= 10 * 1024 * 1024 {
            // 10MB limit
            // Detect image format by magic bytes
            let img = if cover_data.starts_with(&[0xFF, 0xD8, 0xFF]) {
                Img::jpeg(cover_data)
            } else if cover_data.starts_with(b"\x89PNG\r\n\x1a\n") {
                Img::png(cover_data)
            } else if cover_data.starts_with(b"GIF87a") || cover_data.starts_with(b"GIF89a") {
                // GIF not supported by mp4ameta, use JPEG
                eprintln!("[Metadata] GIF cover art not supported for M4A, converting to JPEG");
                Img::jpeg(cover_data)
            } else if cover_data.starts_with(b"RIFF")
                && cover_data.len() >= 12
                && &cover_data[8..12] == b"WEBP"
            {
                // WebP not supported, use JPEG
                eprintln!("[Metadata] WebP cover art not supported for M4A, converting to JPEG");
                Img::jpeg(cover_data)
            } else {
                eprintln!("[Metadata] Unknown image format for M4A cover art, defaulting to JPEG");
                Img::jpeg(cover_data)
            };
            tag.set_artwork(img);
            println!("[Metadata] Added cover art to M4A file");
        } else {
            eprintln!(
                "[Metadata] Cover art data size invalid: {} bytes",
                cover_data.len()
            );
        }
    }

    // Save the metadata with error handling
    match tag.write_to_path(path) {
        Ok(_) => {
            println!("[Metadata] Successfully saved M4A metadata");
            Ok(())
        }
        Err(e) => {
            eprintln!(
                "[Metadata] Failed to save M4A metadata: {}. File may be read-only or corrupted.",
                e
            );
            Ok(()) // Don't fail the download
        }
    }
}

/// Write FLAC metadata using metaflac
fn write_flac_metadata(
    path: &Path,
    input: &DownloadAudioInput,
    cover_data: Option<Vec<u8>>,
) -> Result<(), String> {
    let mut tag =
        FlacTag::read_from_path(path).map_err(|e| format!("Failed to read FLAC tag: {}", e))?;
    if let Some(title) = &input.title {
        tag.set_vorbis("TITLE", vec![title.clone()]);
    }
    if let Some(artist) = &input.artist {
        tag.set_vorbis("ARTIST", vec![artist.clone()]);
    }
    if let Some(album) = &input.album {
        tag.set_vorbis("ALBUM", vec![album.clone()]);
    }
    if let Some(track_num) = input.track_number {
        tag.set_vorbis("TRACKNUMBER", vec![track_num.to_string()]);
    }
    if let Some(disc_num) = input.disc_number {
        tag.set_vorbis("DISCNUMBER", vec![disc_num.to_string()]);
    }
    // Add cover art if available
    if let Some(cover_data) = cover_data {
        if !cover_data.is_empty() && cover_data.len() <= 10 * 1024 * 1024 {
            let mime_type = if cover_data.starts_with(&[0xFF, 0xD8, 0xFF]) {
                "image/jpeg"
            } else if cover_data.starts_with(b"\x89PNG\r\n\x1a\n") {
                "image/png"
            } else if cover_data.starts_with(b"GIF87a") || cover_data.starts_with(b"GIF89a") {
                "image/gif"
            } else {
                "application/octet-stream"
            };
            tag.add_picture(
                mime_type,
                metaflac::block::PictureType::CoverFront,
                cover_data,
            );
            println!("[Metadata] Added cover art to FLAC file");
        }
    }
    tag.write_to_path(path)
        .map_err(|e| format!("Failed to write FLAC tag: {}", e))?;
    Ok(())
}
