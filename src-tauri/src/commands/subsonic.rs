//! Subsonic API integration
//!
//! Credentials stored in {app_data_dir}/subsonic_config.json (never SQLite or localStorage).
//! Auth: token = md5(password + salt), salt is random per request, per Subsonic spec.

use crate::db::{models::TrackInsert, queries, Database};
use crate::scanner::cover_storage;
use base64::{engine::general_purpose::STANDARD, Engine};
use futures::stream::{self, StreamExt};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use tauri::{Emitter, Manager};

const SUBSONIC_API_VERSION: &str = "1.16.1";
const SUBSONIC_CLIENT: &str = "Audion";
const CONFIG_FILENAME: &str = "subsonic_config.json";

static SYNC_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

struct SyncGuard;
impl Drop for SyncGuard {
    fn drop(&mut self) {
        SYNC_IN_PROGRESS.store(false, Ordering::SeqCst);
    }
}

fn default_true() -> bool {
    true
}

// ── Config persistence ────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SubsonicConfig {
    pub url: String,
    pub username: String,
    pub password: String,
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub auto_sync: bool,
    #[serde(default)]
    pub max_bitrate: Option<u32>,
    #[serde(default)]
    pub last_sync_at: Option<String>,
}

impl Default for SubsonicConfig {
    fn default() -> Self {
        Self {
            url: String::new(),
            username: String::new(),
            password: String::new(),
            enabled: false,
            auto_sync: true,
            max_bitrate: None,
            last_sync_at: None,
        }
    }
}

/// Public view of SubsonicConfig — never exposes the plaintext password.
#[derive(Serialize)]
pub struct SubsonicConfigPublic {
    pub url: String,
    pub username: String,
    pub password_set: bool,
    pub enabled: bool,
    pub auto_sync: bool,
    pub max_bitrate: Option<u32>,
    pub last_sync_at: Option<String>,
}

pub struct SubsonicState {
    pub config: std::sync::Mutex<SubsonicConfig>,
}

impl SubsonicState {
    pub fn new() -> Self {
        Self {
            config: std::sync::Mutex::new(SubsonicConfig::default()),
        }
    }
}

fn config_path(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join(CONFIG_FILENAME))
}

pub async fn load_config_from_disk(app: &tauri::AppHandle) -> SubsonicConfig {
    let Some(path) = config_path(app) else {
        return SubsonicConfig::default();
    };
    let Ok(text) = tokio::fs::read_to_string(&path).await else {
        return SubsonicConfig::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

async fn persist_config_to_disk(
    app: &tauri::AppHandle,
    config: &SubsonicConfig,
) -> Result<(), String> {
    let path = config_path(app).ok_or("Cannot resolve app data dir")?;
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    tokio::fs::write(&path, json.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ── Auth param construction ───────────────────────────────────────────────────

/// Build a fully-qualified Subsonic REST URL with token auth baked into the query string.
/// token = md5(password + salt); salt = nanosecond hex timestamp (unique per call).
/// Pass `json = true` for JSON endpoints, `false` for binary endpoints (stream, getCoverArt).
fn build_subsonic_url_inner(
    base: &str,
    endpoint: &str,
    username: &str,
    password: &str,
    extra: &[(&str, &str)],
    json: bool,
) -> String {
    use std::time::{SystemTime, UNIX_EPOCH};

    let dur = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let salt = format!("{:x}{:x}", dur.as_millis(), dur.subsec_nanos());
    let token = format!("{:x}", md5::compute(format!("{}{}", password, salt).as_bytes()));

    let base = base.trim_end_matches('/');
    let rest_base = if base.ends_with("/rest") {
        base
    } else {
        // ponytail: small alloc only on non-"/rest" base URLs (rare in practice)
        &format!("{}/rest", base)
    };

    // Pre-size: fixed params + optional f=json + extras, ~40 chars per param avg
    let fixed = 6 + usize::from(json); // u + t + s + v + c + (f)
    let mut query = String::with_capacity((fixed + extra.len()) * 40);

    macro_rules! push_pair {
        ($k:expr, $v:expr) => {{
            if !query.is_empty() { query.push('&'); }
            query.push_str($k);
            query.push('=');
            query.push_str(&urlencoding::encode($v));
        }};
    }

    push_pair!("u", username);
    push_pair!("t", &token);
    push_pair!("s", &salt);
    push_pair!("v", SUBSONIC_API_VERSION);
    push_pair!("c", SUBSONIC_CLIENT);
    if json { push_pair!("f", "json"); }
    for (k, v) in extra { push_pair!(k, v); }

    format!("{}/{}.view?{}", rest_base, endpoint, query)
}

#[inline]
fn build_subsonic_url(
    base: &str, endpoint: &str, username: &str, password: &str, extra: &[(&str, &str)],
) -> String {
    build_subsonic_url_inner(base, endpoint, username, password, extra, true)
}

/// Omits `f=json` — for binary endpoints (stream, getCoverArt) that return raw bytes.
#[inline]
fn build_subsonic_binary_url(
    base: &str, endpoint: &str, username: &str, password: &str, extra: &[(&str, &str)],
) -> String {
    build_subsonic_url_inner(base, endpoint, username, password, extra, false)
}

// ── Response plumbing ─────────────────────────────────────────────────────────

#[derive(Deserialize, Debug)]
struct SubsonicResponse {
    #[serde(rename = "subsonic-response")]
    inner: SubsonicInner,
}

#[derive(Deserialize, Debug)]
struct SubsonicInner {
    status: String,
    error: Option<SubsonicApiError>,
    #[serde(flatten)]
    data: serde_json::Value,
}

#[derive(Deserialize, Debug)]
struct SubsonicApiError {
    code: u32,
    message: String,
}

fn check_ok(inner: &SubsonicInner) -> Result<(), String> {
    if inner.status != "ok" {
        if let Some(e) = &inner.error {
            return Err(format!("Subsonic error {}: {}", e.code, e.message));
        }
        return Err("Subsonic request failed".into());
    }
    Ok(())
}

static HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

fn client() -> &'static reqwest::Client {
    HTTP_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .expect("failed to build subsonic HTTP client")
    })
}

// ── Public return types ───────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SubsonicUser {
    pub username: String,
    pub server_version: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SubsonicArtist {
    pub id: String,
    pub name: String,
    pub album_count: Option<u32>,
    pub cover_art: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SubsonicSong {
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration: Option<u32>,
    pub cover_art: Option<String>,
    pub track: Option<u32>,
    #[serde(default)]
    pub disc_number: Option<u32>,
    #[serde(default)]
    pub year: Option<u32>,
    #[serde(default)]
    pub suffix: Option<String>,
    #[serde(default)]
    pub bit_rate: Option<u32>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub user_rating: Option<u8>,
    #[serde(default)]
    pub play_count: Option<u64>,
    #[serde(default)]
    pub bit_depth: Option<u8>,
    #[serde(default)]
    pub sampling_rate: Option<u32>,
    #[serde(default)]
    pub channel_count: Option<u8>,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub music_brainz_id: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SubsonicAlbum {
    pub id: String,
    pub name: String,
    pub artist: Option<String>,
    pub cover_art: Option<String>,
    pub songs: Vec<SubsonicSong>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SubsonicPlaylist {
    pub id: String,
    pub name: String,
    pub song_count: Option<u32>,
    pub cover_art: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct SubsonicSearchResult {
    pub artists: Vec<SubsonicArtist>,
    pub songs: Vec<SubsonicSong>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SubsonicAlbumSummary {
    pub id: String,
    pub name: String,
    pub artist: Option<String>,
    pub artist_id: Option<String>,
    pub song_count: Option<u32>,
    pub duration: Option<u32>,
    pub cover_art: Option<String>,
    pub year: Option<u32>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SubsonicArtistDetail {
    pub id: String,
    pub name: String,
    pub cover_art: Option<String>,
    pub album_count: Option<u32>,
    pub albums: Vec<SubsonicAlbumSummary>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct SubsonicStarred {
    pub songs: Vec<SubsonicSong>,
    pub albums: Vec<SubsonicAlbumSummary>,
    pub artists: Vec<SubsonicArtist>,
}

fn parse_song(s: &serde_json::Value) -> SubsonicSong {
    SubsonicSong {
        id: s["id"].as_str().unwrap_or("").to_string(),
        title: s["title"].as_str().unwrap_or("Unknown").to_string(),
        artist: s["artist"].as_str().map(str::to_string),
        album: s["album"].as_str().map(str::to_string),
        duration: s["duration"].as_u64().map(|n| n as u32),
        cover_art: s["coverArt"].as_str().map(str::to_string),
        track: s["track"].as_u64().map(|n| n as u32),
        disc_number: s["discNumber"].as_u64().map(|n| n as u32),
        year: s["year"].as_u64().map(|n| n as u32),
        suffix: s["suffix"].as_str().map(str::to_string),
        bit_rate: s["bitRate"].as_u64().map(|n| n as u32),
        genre: s["genre"].as_str().map(str::to_string),
        user_rating: s["userRating"]
            .as_u64()
            .filter(|&r| (1..=5).contains(&r))
            .map(|r| r as u8),
        play_count: s["playCount"].as_u64(),
        bit_depth: s["bitDepth"].as_u64().filter(|&b| b > 0 && b <= 64).map(|b| b as u8),
        sampling_rate: s["samplingRate"].as_u64().filter(|&r| r > 0).map(|r| r as u32),
        channel_count: s["channelCount"].as_u64().filter(|&c| c > 0 && c <= 16).map(|c| c as u8),
        comment: s["comment"].as_str().filter(|c| !c.trim().is_empty()).map(str::to_string),
        size: s["size"].as_u64().filter(|&sz| sz > 0),
        music_brainz_id: s["musicBrainzId"].as_str().filter(|id| !id.trim().is_empty()).map(str::to_string),
    }
}

fn build_subsonic_metadata_json(song: &SubsonicSong, album_artist: Option<&str>) -> Option<String> {
    let mut map = serde_json::Map::new();
    map.insert("TrackTitle".into(), serde_json::Value::String(song.title.clone()));
    if let Some(ref a) = song.artist {
        map.insert("TrackArtist".into(), serde_json::Value::String(a.clone()));
    }
    if let Some(ref alb) = song.album {
        map.insert("AlbumTitle".into(), serde_json::Value::String(alb.clone()));
    }
    if let Some(aa) = album_artist {
        map.insert("AlbumArtist".into(), serde_json::Value::String(aa.to_string()));
    }
    if let Some(n) = song.track {
        map.insert("TrackNumber".into(), serde_json::Value::String(n.to_string()));
    }
    if let Some(n) = song.disc_number {
        map.insert("DiscNumber".into(), serde_json::Value::String(n.to_string()));
    }
    if let Some(y) = song.year {
        map.insert("Year".into(), serde_json::Value::String(y.to_string()));
    }
    if let Some(ref g) = song.genre {
        if !g.trim().is_empty() {
            map.insert("Genre".into(), serde_json::Value::String(g.trim().to_string()));
        }
    }
    if let Some(r) = song.user_rating {
        map.insert("Rating".into(), serde_json::Value::String(r.to_string()));
    }
    if let Some(pc) = song.play_count.filter(|&c| c > 0) {
        map.insert("TagPlayCount".into(), serde_json::Value::String(pc.to_string()));
    }
    if let Some(ref c) = song.comment {
        map.insert("Comment".into(), serde_json::Value::String(c.clone()));
    }
    if let Some(ref mbid) = song.music_brainz_id {
        map.insert("MusicBrainzRecordingId".into(), serde_json::Value::String(mbid.clone()));
    }

    let codec = song.suffix.as_ref().map(|s| s.to_uppercase());
    if let Some(tech) = crate::scanner::tags::build_tech_json_raw(
        song.sampling_rate,
        song.bit_depth,
        song.channel_count,
        song.bit_rate,
        song.size,
        codec.as_deref(),
        &["Subsonic"],
    ) {
        map.insert("_tech".into(), tech);
    }

    if map.is_empty() {
        None
    } else {
        serde_json::to_string(&map).ok()
    }
}

/// Best-effort sync of a track rating (0 = clear, 1..=5 = stars) to the configured Subsonic server.
pub async fn set_subsonic_rating_for_song(
    state: &SubsonicState,
    song_id: &str,
    rating: u8,
) -> Result<(), String> {
    let cfg = state.config.lock().map_err(|e| e.to_string())?.clone();
    if !cfg.enabled || cfg.url.is_empty() || cfg.username.is_empty() || cfg.password.is_empty() {
        return Ok(());
    }
    let rating_str = rating.min(5).to_string();
    let url = build_subsonic_url(
        &cfg.url,
        "setRating",
        &cfg.username,
        &cfg.password,
        &[("id", song_id), ("rating", &rating_str)],
    );
    let resp = client()
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Subsonic setRating network error: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Subsonic setRating HTTP {}", resp.status()));
    }
    let parsed: SubsonicResponse = resp
        .json()
        .await
        .map_err(|e| format!("Subsonic setRating parse error: {}", e))?;
    check_ok(&parsed.inner)
}

#[derive(Serialize, Debug, Clone)]
pub struct SubsonicSyncResult {
    pub tracks_synced: usize,
    pub albums_synced: usize,
    pub playlists_synced: usize,
    pub starred_synced: usize,
    pub tracks_removed: usize,
    pub synced_at: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct SubsonicSyncProgressEvent {
    pub phase: String,
    pub done: usize,
    pub total: usize,
}

// ── Commands ──────────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn subsonic_save_config(
    url: String,
    username: String,
    password: String,
    enabled: bool,
    auto_sync: Option<bool>,
    max_bitrate: Option<u32>,
    app: tauri::AppHandle,
    state: tauri::State<'_, SubsonicState>,
) -> Result<(), String> {
    let prev = state.config.lock().unwrap().clone();
    // If password is blank, keep the existing stored password
    let resolved_password = if password.is_empty() {
        prev.password.clone()
    } else {
        password
    };
    let resolved_bitrate = match max_bitrate {
        Some(0) => None,
        Some(br) => Some(br),
        None => prev.max_bitrate,
    };
    let config = SubsonicConfig {
        url,
        username,
        password: resolved_password,
        enabled,
        auto_sync: auto_sync.unwrap_or(prev.auto_sync),
        max_bitrate: resolved_bitrate,
        last_sync_at: prev.last_sync_at,
    };
    persist_config_to_disk(&app, &config).await?;
    *state.config.lock().unwrap() = config;
    Ok(())
}

#[tauri::command]
pub async fn subsonic_get_config(
    state: tauri::State<'_, SubsonicState>,
) -> Result<SubsonicConfigPublic, String> {
    let cfg = state.config.lock().unwrap().clone();
    Ok(SubsonicConfigPublic {
        url: cfg.url,
        username: cfg.username,
        password_set: !cfg.password.is_empty(),
        enabled: cfg.enabled,
        auto_sync: cfg.auto_sync,
        max_bitrate: cfg.max_bitrate,
        last_sync_at: cfg.last_sync_at,
    })
}

#[tauri::command]
pub async fn subsonic_test_connection(
    url: String,
    username: String,
    password: String,
    state: tauri::State<'_, SubsonicState>,
) -> Result<SubsonicUser, String> {
    let effective_password = if password.is_empty() {
        let cfg = state.config.lock().unwrap().clone();
        if !cfg.password.is_empty()
            && cfg.url.trim_end_matches('/') == url.trim_end_matches('/')
        {
            cfg.password
        } else {
            return Err("Enter a password to test this server connection".into());
        }
    } else {
        password
    };
    let req_url = build_subsonic_url(&url, "ping", &username, &effective_password, &[]);
    let resp = client()
        .get(&req_url)
        .send()
        .await
        .map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;
    let server_version = body.inner.data["version"].as_str().map(str::to_string);
    Ok(SubsonicUser { username, server_version })
}

#[tauri::command]
pub async fn subsonic_ping(
    state: tauri::State<'_, SubsonicState>,
) -> Result<bool, String> {
    let cfg = state.config.lock().unwrap().clone();
    if !cfg.enabled || cfg.url.is_empty() {
        return Ok(false);
    }
    let url = build_subsonic_url(&cfg.url, "ping", &cfg.username, &cfg.password, &[]);
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    Ok(body.inner.status == "ok")
}

#[tauri::command]
pub async fn subsonic_get_indexes(
    state: tauri::State<'_, SubsonicState>,
) -> Result<Vec<SubsonicArtist>, String> {
    let cfg = state.config.lock().unwrap().clone();
    let url = build_subsonic_url(&cfg.url, "getArtists", &cfg.username, &cfg.password, &[]);
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;

    let mut artists = Vec::new();
    if let Some(indexes) = body.inner.data["artists"]["index"].as_array() {
        for idx in indexes {
            if let Some(arr) = idx["artist"].as_array() {
                for a in arr {
                    artists.push(SubsonicArtist {
                        id: a["id"].as_str().unwrap_or("").to_string(),
                        name: a["name"].as_str().unwrap_or("").to_string(),
                        album_count: a["albumCount"].as_u64().map(|n| n as u32),
                        cover_art: a["coverArt"].as_str().map(str::to_string),
                    });
                }
            }
        }
    }
    Ok(artists)
}

#[tauri::command]
pub async fn subsonic_search(
    query: String,
    song_count: Option<u32>,
    state: tauri::State<'_, SubsonicState>,
) -> Result<SubsonicSearchResult, String> {
    let cfg = state.config.lock().unwrap().clone();
    let count = song_count.unwrap_or(30).to_string();
    let url = build_subsonic_url(
        &cfg.url,
        "search3",
        &cfg.username,
        &cfg.password,
        &[
            ("query", query.as_str()),
            ("songCount", count.as_str()),
            ("artistCount", "10"),
            ("albumCount", "10"),
        ],
    );
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;

    let mut result = SubsonicSearchResult::default();
    if let Some(songs) = body.inner.data["searchResult3"]["song"].as_array() {
        result.songs = songs.iter().map(parse_song).collect();
    }
    if let Some(artists) = body.inner.data["searchResult3"]["artist"].as_array() {
        result.artists = artists
            .iter()
            .map(|a| SubsonicArtist {
                id: a["id"].as_str().unwrap_or("").to_string(),
                name: a["name"].as_str().unwrap_or("").to_string(),
                album_count: a["albumCount"].as_u64().map(|n| n as u32),
                cover_art: a["coverArt"].as_str().map(str::to_string),
            })
            .collect();
    }
    Ok(result)
}

#[tauri::command]
pub async fn subsonic_get_album(
    id: String,
    state: tauri::State<'_, SubsonicState>,
) -> Result<SubsonicAlbum, String> {
    let cfg = state.config.lock().unwrap().clone();
    let url = build_subsonic_url(
        &cfg.url,
        "getAlbum",
        &cfg.username,
        &cfg.password,
        &[("id", id.as_str())],
    );
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;

    let alb = &body.inner.data["album"];
    let songs = alb["song"]
        .as_array()
        .map(|arr| arr.iter().map(parse_song).collect())
        .unwrap_or_default();
    Ok(SubsonicAlbum {
        id: alb["id"].as_str().unwrap_or("").to_string(),
        name: alb["name"].as_str().unwrap_or("").to_string(),
        artist: alb["artist"].as_str().map(str::to_string),
        cover_art: alb["coverArt"].as_str().map(str::to_string),
        songs,
    })
}

#[tauri::command]
pub async fn subsonic_get_playlists(
    state: tauri::State<'_, SubsonicState>,
) -> Result<Vec<SubsonicPlaylist>, String> {
    let cfg = state.config.lock().unwrap().clone();
    let url = build_subsonic_url(&cfg.url, "getPlaylists", &cfg.username, &cfg.password, &[]);
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;

    let playlists = body.inner.data["playlists"]["playlist"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|p| SubsonicPlaylist {
                    id: p["id"].as_str().unwrap_or("").to_string(),
                    name: p["name"].as_str().unwrap_or("").to_string(),
                    song_count: p["songCount"].as_u64().map(|n| n as u32),
                    cover_art: p["coverArt"].as_str().map(str::to_string),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(playlists)
}

#[tauri::command]
pub async fn subsonic_get_playlist(
    id: String,
    state: tauri::State<'_, SubsonicState>,
) -> Result<Vec<SubsonicSong>, String> {
    let cfg = state.config.lock().unwrap().clone();
    let url = build_subsonic_url(
        &cfg.url,
        "getPlaylist",
        &cfg.username,
        &cfg.password,
        &[("id", id.as_str())],
    );
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;

    let songs = body.inner.data["playlist"]["entry"]
        .as_array()
        .map(|arr| arr.iter().map(parse_song).collect())
        .unwrap_or_default();
    Ok(songs)
}

fn build_stream_url_for_cfg(cfg: &SubsonicConfig, id: &str) -> String {
    if let Some(br) = cfg.max_bitrate.filter(|&b| b > 0) {
        let br_str = br.to_string();
        build_subsonic_binary_url(
            &cfg.url,
            "stream",
            &cfg.username,
            &cfg.password,
            &[("id", id), ("maxBitRate", br_str.as_str())],
        )
    } else {
        build_subsonic_binary_url(
            &cfg.url,
            "stream",
            &cfg.username,
            &cfg.password,
            &[("id", id), ("format", "raw")],
        )
    }
}

/// Returns a stream URL with auth baked in — pass directly to HTML5 audio src.
#[tauri::command]
pub fn subsonic_get_stream_url(
    id: String,
    state: tauri::State<'_, SubsonicState>,
) -> Result<String, String> {
    let cfg = state.config.lock().unwrap().clone();
    if !cfg.enabled || cfg.url.is_empty() {
        return Err("Subsonic not configured or disabled".into());
    }
    Ok(build_stream_url_for_cfg(&cfg, id.as_str()))
}

/// Batch variant — resolves N stream URLs in a single IPC call.
/// Each URL gets its own salt/token so they are all independently valid.
#[tauri::command]
pub fn subsonic_get_stream_urls(
    ids: Vec<String>,
    state: tauri::State<'_, SubsonicState>,
) -> Result<Vec<String>, String> {
    let cfg = state.config.lock().unwrap().clone();
    if !cfg.enabled || cfg.url.is_empty() {
        return Err("Subsonic not configured or disabled".into());
    }
    Ok(ids
        .iter()
        .map(|id| build_stream_url_for_cfg(&cfg, id.as_str()))
        .collect())
}

/// Returns a cover art URL with auth baked in.
#[tauri::command]
pub fn subsonic_get_cover_url(
    id: String,
    size: Option<u32>,
    state: tauri::State<'_, SubsonicState>,
) -> Result<String, String> {
    let cfg = state.config.lock().unwrap().clone();
    if cfg.url.is_empty() {
        return Err("Subsonic not configured".into());
    }
    let size_str = size.map(|s| s.to_string());
    let mut extra = vec![("id", id.as_str())];
    if let Some(ref s) = size_str {
        extra.push(("size", s.as_str()));
    }
    Ok(build_subsonic_binary_url(
        &cfg.url,
        "getCoverArt",
        &cfg.username,
        &cfg.password,
        &extra,
    ))
}

/// Log a play event (scrobble). Silently no-ops if Subsonic is disabled.
#[tauri::command]
pub async fn subsonic_scrobble(
    id: String,
    submission: bool,
    state: tauri::State<'_, SubsonicState>,
) -> Result<(), String> {
    let cfg = state.config.lock().unwrap().clone();
    if !cfg.enabled || cfg.url.is_empty() {
        return Ok(());
    }
    let sub_str = submission.to_string();
    let url = build_subsonic_url(
        &cfg.url,
        "scrobble",
        &cfg.username,
        &cfg.password,
        &[("id", id.as_str()), ("submission", sub_str.as_str())],
    );
    let resp = client()
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)
}

// ── Additional browsing ───────────────────────────────────────────────────────

/// Get details + album list for a single artist (ID3 tag mode).
#[tauri::command]
pub async fn subsonic_get_artist(
    id: String,
    state: tauri::State<'_, SubsonicState>,
) -> Result<SubsonicArtistDetail, String> {
    let cfg = state.config.lock().unwrap().clone();
    let url = build_subsonic_url(
        &cfg.url,
        "getArtist",
        &cfg.username,
        &cfg.password,
        &[("id", id.as_str())],
    );
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;

    let a = &body.inner.data["artist"];
    let albums = a["album"].as_array().map(|arr| arr.iter().map(|alb| SubsonicAlbumSummary {
        id: alb["id"].as_str().unwrap_or("").to_string(),
        name: alb["name"].as_str().unwrap_or("").to_string(),
        artist: alb["artist"].as_str().map(str::to_string),
        artist_id: alb["artistId"].as_str().map(str::to_string),
        song_count: alb["songCount"].as_u64().map(|n| n as u32),
        duration: alb["duration"].as_u64().map(|n| n as u32),
        cover_art: alb["coverArt"].as_str().map(str::to_string),
        year: alb["year"].as_u64().map(|n| n as u32),
    }).collect()).unwrap_or_default();

    Ok(SubsonicArtistDetail {
        id: a["id"].as_str().unwrap_or("").to_string(),
        name: a["name"].as_str().unwrap_or("").to_string(),
        cover_art: a["coverArt"].as_str().map(str::to_string),
        album_count: a["albumCount"].as_u64().map(|n| n as u32),
        albums,
    })
}

/// Get a filtered list of albums (type = newest | frequent | recent | starred | random | alphabeticalByName | alphabeticalByArtist | byGenre | byYear).
#[tauri::command]
pub async fn subsonic_get_album_list(
    list_type: String,
    size: Option<u32>,
    offset: Option<u32>,
    genre: Option<String>,
    from_year: Option<u32>,
    to_year: Option<u32>,
    state: tauri::State<'_, SubsonicState>,
) -> Result<Vec<SubsonicAlbumSummary>, String> {
    let cfg = state.config.lock().unwrap().clone();
    let size_str = size.unwrap_or(20).to_string();
    let offset_str = offset.unwrap_or(0).to_string();
    let from_year_str = from_year.map(|y| y.to_string());
    let to_year_str = to_year.map(|y| y.to_string());

    let mut extra: Vec<(&str, &str)> = vec![
        ("type", list_type.as_str()),
        ("size", size_str.as_str()),
        ("offset", offset_str.as_str()),
    ];
    if let Some(ref g) = genre {
        extra.push(("genre", g.as_str()));
    }
    if let Some(ref fy) = from_year_str {
        extra.push(("fromYear", fy.as_str()));
    }
    if let Some(ref ty) = to_year_str {
        extra.push(("toYear", ty.as_str()));
    }

    let url = build_subsonic_url(&cfg.url, "getAlbumList2", &cfg.username, &cfg.password, &extra);
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;

    let albums = body.inner.data["albumList2"]["album"]
        .as_array()
        .map(|arr| arr.iter().map(|alb| SubsonicAlbumSummary {
            id: alb["id"].as_str().unwrap_or("").to_string(),
            name: alb["name"].as_str().unwrap_or("").to_string(),
            artist: alb["artist"].as_str().map(str::to_string),
            artist_id: alb["artistId"].as_str().map(str::to_string),
            song_count: alb["songCount"].as_u64().map(|n| n as u32),
            duration: alb["duration"].as_u64().map(|n| n as u32),
            cover_art: alb["coverArt"].as_str().map(str::to_string),
            year: alb["year"].as_u64().map(|n| n as u32),
        }).collect())
        .unwrap_or_default();
    Ok(albums)
}

/// Get random tracks. Optionally filter by genre, decade, or folder.
#[tauri::command]
pub async fn subsonic_get_random_songs(
    size: Option<u32>,
    genre: Option<String>,
    from_year: Option<u32>,
    to_year: Option<u32>,
    state: tauri::State<'_, SubsonicState>,
) -> Result<Vec<SubsonicSong>, String> {
    let cfg = state.config.lock().unwrap().clone();
    let size_str = size.unwrap_or(50).to_string();
    let from_year_str = from_year.map(|y| y.to_string());
    let to_year_str = to_year.map(|y| y.to_string());

    let mut extra: Vec<(&str, &str)> = vec![("size", size_str.as_str())];
    if let Some(ref g) = genre {
        extra.push(("genre", g.as_str()));
    }
    if let Some(ref fy) = from_year_str {
        extra.push(("fromYear", fy.as_str()));
    }
    if let Some(ref ty) = to_year_str {
        extra.push(("toYear", ty.as_str()));
    }

    let url = build_subsonic_url(&cfg.url, "getRandomSongs", &cfg.username, &cfg.password, &extra);
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;

    let songs = body.inner.data["randomSongs"]["song"]
        .as_array()
        .map(|arr| arr.iter().map(parse_song).collect())
        .unwrap_or_default();
    Ok(songs)
}

/// Star an item (song, album, or artist). Pass one of song_id, album_id, or artist_id.
#[tauri::command]
pub async fn subsonic_star(
    song_id: Option<String>,
    album_id: Option<String>,
    artist_id: Option<String>,
    state: tauri::State<'_, SubsonicState>,
) -> Result<(), String> {
    let cfg = state.config.lock().unwrap().clone();
    let mut extra: Vec<(&str, &str)> = vec![];
    // borrow temporaries
    let sid = song_id.unwrap_or_default();
    let aid = album_id.unwrap_or_default();
    let arid = artist_id.unwrap_or_default();
    if !sid.is_empty() { extra.push(("id", sid.as_str())); }
    if !aid.is_empty() { extra.push(("albumId", aid.as_str())); }
    if !arid.is_empty() { extra.push(("artistId", arid.as_str())); }
    if extra.is_empty() {
        return Err("Must provide song_id, album_id, or artist_id".into());
    }
    let url = build_subsonic_url(&cfg.url, "star", &cfg.username, &cfg.password, &extra);
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)
}

/// Remove star from an item.
#[tauri::command]
pub async fn subsonic_unstar(
    song_id: Option<String>,
    album_id: Option<String>,
    artist_id: Option<String>,
    state: tauri::State<'_, SubsonicState>,
) -> Result<(), String> {
    let cfg = state.config.lock().unwrap().clone();
    let mut extra: Vec<(&str, &str)> = vec![];
    let sid = song_id.unwrap_or_default();
    let aid = album_id.unwrap_or_default();
    let arid = artist_id.unwrap_or_default();
    if !sid.is_empty() { extra.push(("id", sid.as_str())); }
    if !aid.is_empty() { extra.push(("albumId", aid.as_str())); }
    if !arid.is_empty() { extra.push(("artistId", arid.as_str())); }
    if extra.is_empty() {
        return Err("Must provide song_id, album_id, or artist_id".into());
    }
    let url = build_subsonic_url(&cfg.url, "unstar", &cfg.username, &cfg.password, &extra);
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)
}

/// Get all starred songs, albums, and artists.
#[tauri::command]
pub async fn subsonic_get_starred(
    state: tauri::State<'_, SubsonicState>,
) -> Result<SubsonicStarred, String> {
    let cfg = state.config.lock().unwrap().clone();
    let url = build_subsonic_url(&cfg.url, "getStarred2", &cfg.username, &cfg.password, &[]);
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;

    let starred = &body.inner.data["starred2"];
    Ok(SubsonicStarred {
        songs: starred["song"].as_array().map(|arr| arr.iter().map(parse_song).collect()).unwrap_or_default(),
        albums: starred["album"].as_array().map(|arr| arr.iter().map(|alb| SubsonicAlbumSummary {
            id: alb["id"].as_str().unwrap_or("").to_string(),
            name: alb["name"].as_str().unwrap_or("").to_string(),
            artist: alb["artist"].as_str().map(str::to_string),
            artist_id: alb["artistId"].as_str().map(str::to_string),
            song_count: alb["songCount"].as_u64().map(|n| n as u32),
            duration: alb["duration"].as_u64().map(|n| n as u32),
            cover_art: alb["coverArt"].as_str().map(str::to_string),
            year: alb["year"].as_u64().map(|n| n as u32),
        }).collect()).unwrap_or_default(),
        artists: starred["artist"].as_array().map(|arr| arr.iter().map(|a| SubsonicArtist {
            id: a["id"].as_str().unwrap_or("").to_string(),
            name: a["name"].as_str().unwrap_or("").to_string(),
            album_count: a["albumCount"].as_u64().map(|n| n as u32),
            cover_art: a["coverArt"].as_str().map(str::to_string),
        }).collect()).unwrap_or_default(),
    })
}

/// Create a new playlist. Pass song_ids to pre-populate it.
#[tauri::command]
pub async fn subsonic_create_playlist(
    name: String,
    song_ids: Vec<String>,
    state: tauri::State<'_, SubsonicState>,
) -> Result<SubsonicPlaylist, String> {
    let cfg = state.config.lock().unwrap().clone();
    let mut extra: Vec<(&str, &str)> = vec![("name", name.as_str())];
    // Each song_id is a separate "songId" param — collect into a vec of owned strings first
    let owned: Vec<String> = song_ids.clone();
    for sid in &owned {
        extra.push(("songId", sid.as_str()));
    }
    let url = build_subsonic_url(&cfg.url, "createPlaylist", &cfg.username, &cfg.password, &extra);
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;

    let p = &body.inner.data["playlist"];
    Ok(SubsonicPlaylist {
        id: p["id"].as_str().unwrap_or("").to_string(),
        name: p["name"].as_str().unwrap_or(&name).to_string(),
        song_count: p["songCount"].as_u64().map(|n| n as u32),
        cover_art: p["coverArt"].as_str().map(str::to_string),
    })
}

/// Update playlist metadata or track list. All params optional except playlist_id.
#[tauri::command]
pub async fn subsonic_update_playlist(
    playlist_id: String,
    name: Option<String>,
    song_ids_to_add: Vec<String>,
    song_indexes_to_remove: Vec<u32>,
    state: tauri::State<'_, SubsonicState>,
) -> Result<(), String> {
    let cfg = state.config.lock().unwrap().clone();
    let mut extra: Vec<(&str, &str)> = vec![("playlistId", playlist_id.as_str())];
    let name_str = name.unwrap_or_default();
    if !name_str.is_empty() { extra.push(("name", name_str.as_str())); }
    for sid in &song_ids_to_add { extra.push(("songIdToAdd", sid.as_str())); }
    let index_strs: Vec<String> = song_indexes_to_remove.iter().map(|i| i.to_string()).collect();
    for idx in &index_strs { extra.push(("songIndexToRemove", idx.as_str())); }

    let url = build_subsonic_url(&cfg.url, "updatePlaylist", &cfg.username, &cfg.password, &extra);
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)
}

/// Delete a playlist.
#[tauri::command]
pub async fn subsonic_delete_playlist(
    id: String,
    state: tauri::State<'_, SubsonicState>,
) -> Result<(), String> {
    let cfg = state.config.lock().unwrap().clone();
    let url = build_subsonic_url(
        &cfg.url, "deletePlaylist", &cfg.username, &cfg.password, &[("id", id.as_str())],
    );
    let resp = client().get(&url).send().await.map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)
}

// ── Native SQLite Library Sync & Cover Caching ────────────────────────────────

async fn fetch_album_for_sync(cfg: &SubsonicConfig, id: &str) -> Result<SubsonicAlbum, String> {
    let url = build_subsonic_url(
        &cfg.url,
        "getAlbum",
        &cfg.username,
        &cfg.password,
        &[("id", id)],
    );
    let resp = client()
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;

    let alb = &body.inner.data["album"];
    let songs = alb["song"]
        .as_array()
        .map(|arr| arr.iter().map(parse_song).collect())
        .unwrap_or_default();
    Ok(SubsonicAlbum {
        id: alb["id"].as_str().unwrap_or("").to_string(),
        name: alb["name"].as_str().unwrap_or("").to_string(),
        artist: alb["artist"].as_str().map(str::to_string),
        cover_art: alb["coverArt"].as_str().map(str::to_string),
        songs,
    })
}

async fn fetch_playlist_for_sync(
    cfg: &SubsonicConfig,
    id: &str,
) -> Result<Vec<SubsonicSong>, String> {
    let url = build_subsonic_url(
        &cfg.url,
        "getPlaylist",
        &cfg.username,
        &cfg.password,
        &[("id", id)],
    );
    let resp = client()
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {}", e))?;
    let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
    check_ok(&body.inner)?;
    let songs = body.inner.data["playlist"]["entry"]
        .as_array()
        .map(|arr| arr.iter().map(parse_song).collect())
        .unwrap_or_default();
    Ok(songs)
}

fn spawn_subsonic_cover_prefetch(
    app: tauri::AppHandle,
    db: Database,
    cfg: SubsonicConfig,
    targets: Vec<(i64, String)>,
) {
    if targets.is_empty() {
        return;
    }
    tokio::spawn(async move {
        let total = targets.len();
        let results: Vec<bool> = stream::iter(targets)
            .map(|(album_id, cover_id)| {
                let cfg = cfg.clone();
                let db = db.clone();
                async move {
                    let cover_url = build_subsonic_binary_url(
                        &cfg.url,
                        "getCoverArt",
                        &cfg.username,
                        &cfg.password,
                        &[("id", cover_id.as_str()), ("size", "300")],
                    );
                    let Ok(resp) = client().get(&cover_url).send().await else {
                        return false;
                    };
                    if !resp.status().is_success() {
                        return false;
                    }
                    let Ok(bytes) = resp.bytes().await else {
                        return false;
                    };
                    if let Ok(art_path) = cover_storage::save_album_art(album_id, &bytes) {
                        if let Ok(conn) = db.conn.lock() {
                            let _ = queries::update_album_art_path(&conn, album_id, Some(&art_path));
                            return true;
                        }
                    }
                    false
                }
            })
            .buffer_unordered(4)
            .collect()
            .await;

        let cached_count = results.into_iter().filter(|&ok| ok).count();
        if cached_count > 0 || total > 0 {
            let _ = app.emit("subsonic://covers-updated", cached_count);
        }
    });
}

fn prune_orphaned_library_entities(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM albums WHERE id NOT IN (SELECT DISTINCT album_id FROM tracks WHERE album_id IS NOT NULL)",
        [],
    )?;
    conn.execute(
        "DELETE FROM artists WHERE id NOT IN (
            SELECT artist_id FROM track_artists
            UNION
            SELECT artist_id FROM album_artists
        )",
        [],
    )?;
    Ok(())
}

#[tauri::command]
pub async fn subsonic_sync_library(
    app: tauri::AppHandle,
    db: tauri::State<'_, Database>,
    state: tauri::State<'_, SubsonicState>,
) -> Result<SubsonicSyncResult, String> {
    if SYNC_IN_PROGRESS
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("Subsonic sync is already in progress".into());
    }
    let _guard = SyncGuard;

    let cfg = state.config.lock().unwrap().clone();
    if !cfg.enabled || cfg.url.is_empty() {
        return Err("Subsonic is not enabled or configured".into());
    }

    // 1. Page through all albums (getAlbumList2)
    let mut album_summaries: Vec<SubsonicAlbumSummary> = Vec::new();
    let page_size: usize = 500;
    let mut offset: usize = 0;

    for _page in 0..60 {
        let size_str = page_size.to_string();
        let offset_str = offset.to_string();
        let url = build_subsonic_url(
            &cfg.url,
            "getAlbumList2",
            &cfg.username,
            &cfg.password,
            &[
                ("type", "alphabeticalByName"),
                ("size", size_str.as_str()),
                ("offset", offset_str.as_str()),
            ],
        );
        let resp = client()
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("Network error: {}", e))?;
        let body: SubsonicResponse = resp.json().await.map_err(|e| format!("Parse error: {}", e))?;
        check_ok(&body.inner)?;

        let batch: Vec<SubsonicAlbumSummary> = body.inner.data["albumList2"]["album"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|alb| SubsonicAlbumSummary {
                        id: alb["id"].as_str().unwrap_or("").to_string(),
                        name: alb["name"].as_str().unwrap_or("").to_string(),
                        artist: alb["artist"].as_str().map(str::to_string),
                        artist_id: alb["artistId"].as_str().map(str::to_string),
                        song_count: alb["songCount"].as_u64().map(|n| n as u32),
                        duration: alb["duration"].as_u64().map(|n| n as u32),
                        cover_art: alb["coverArt"].as_str().map(str::to_string),
                        year: alb["year"].as_u64().map(|n| n as u32),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let count = batch.len();
        album_summaries.extend(batch);
        let _ = app.emit(
            "subsonic://sync-progress",
            SubsonicSyncProgressEvent {
                phase: "albums".into(),
                done: album_summaries.len(),
                total: album_summaries.len(),
            },
        );
        if count < page_size {
            break;
        }
        offset += page_size;
    }

    // 2. Fetch full album tracklists concurrently
    let total_albums = album_summaries.len();
    let mut fetched_albums: Vec<SubsonicAlbum> = Vec::with_capacity(total_albums);
    let mut album_fetch_errors: usize = 0;

    let mut album_stream = stream::iter(album_summaries)
        .map(|summary| {
            let cfg = cfg.clone();
            async move { fetch_album_for_sync(&cfg, &summary.id).await }
        })
        .buffer_unordered(6);

    let mut processed = 0usize;
    while let Some(res) = album_stream.next().await {
        processed += 1;
        match res {
            Ok(alb) => fetched_albums.push(alb),
            Err(_) => album_fetch_errors += 1,
        }
        if processed % 10 == 0 || processed == total_albums {
            let _ = app.emit(
                "subsonic://sync-progress",
                SubsonicSyncProgressEvent {
                    phase: "tracks".into(),
                    done: processed,
                    total: total_albums,
                },
            );
        }
    }

    if total_albums > 0 && album_fetch_errors == total_albums {
        return Err("Failed to fetch albums from Subsonic server".into());
    }

    // 3. Fetch playlists & tracklists
    let playlists_url =
        build_subsonic_url(&cfg.url, "getPlaylists", &cfg.username, &cfg.password, &[]);
    let server_playlists: Vec<SubsonicPlaylist> = match client().get(&playlists_url).send().await {
        Ok(resp) => match resp.json::<SubsonicResponse>().await {
            Ok(body) if body.inner.status == "ok" => body.inner.data["playlists"]["playlist"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|p| SubsonicPlaylist {
                            id: p["id"].as_str().unwrap_or("").to_string(),
                            name: p["name"].as_str().unwrap_or("").to_string(),
                            song_count: p["songCount"].as_u64().map(|n| n as u32),
                            cover_art: p["coverArt"].as_str().map(str::to_string),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        },
        Err(_) => Vec::new(),
    };

    let playlist_entries: Vec<(SubsonicPlaylist, Vec<SubsonicSong>)> =
        stream::iter(server_playlists)
            .map(|pl| {
                let cfg = cfg.clone();
                async move {
                    let songs = fetch_playlist_for_sync(&cfg, &pl.id)
                        .await
                        .unwrap_or_default();
                    (pl, songs)
                }
            })
            .buffer_unordered(4)
            .collect()
            .await;

    // 4. Fetch starred songs
    let starred_url =
        build_subsonic_url(&cfg.url, "getStarred2", &cfg.username, &cfg.password, &[]);
    let starred_song_ids: Vec<String> = match client().get(&starred_url).send().await {
        Ok(resp) => match resp.json::<SubsonicResponse>().await {
            Ok(body) if body.inner.status == "ok" => body.inner.data["starred2"]["song"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|s| s["id"].as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        },
        Err(_) => Vec::new(),
    };

    // 5. Commit atomically to SQLite
    let mut tracks_synced = 0usize;
    let mut tracks_removed = 0usize;
    let mut playlists_synced = 0usize;
    let mut starred_synced = 0usize;
    let mut missing_album_covers: Vec<(i64, String)> = Vec::new();

    {
        let mut conn = db.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;

        // Preserve any offline local_src paths on already-downloaded Subsonic tracks
        let mut existing_local_srcs: HashMap<String, Option<String>> = HashMap::new();
        {
            let mut stmt = tx
                .prepare("SELECT path, local_src FROM tracks WHERE source_type = 'subsonic'")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)))
                .map_err(|e| e.to_string())?;
            for r in rows.flatten() {
                existing_local_srcs.insert(r.0, r.1);
            }
        }

        // Pre-load album art_path state so we only enqueue uncached albums
        let mut existing_album_art: HashMap<i64, Option<String>> = HashMap::new();
        {
            let mut stmt = tx
                .prepare("SELECT id, art_path FROM albums")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?)))
                .map_err(|e| e.to_string())?;
            for r in rows.flatten() {
                existing_album_art.insert(r.0, r.1);
            }
        }

        let mut seen_paths: HashSet<String> = HashSet::new();
        let mut song_id_to_db_id: HashMap<String, i64> = HashMap::new();
        let mut queued_cover_albums: HashSet<i64> = HashSet::new();

        for alb in &fetched_albums {
            let alb_cover_id = alb.cover_art.as_deref();
            for song in &alb.songs {
                if song.id.is_empty() {
                    continue;
                }
                let path = format!("subsonic://{}", song.id);
                seen_paths.insert(path.clone());

                let cover_id = song.cover_art.as_deref().or(alb_cover_id);
                let cover_url = cover_id.map(|cid| format!("subsonic-cover://{}", cid));
                let local_src = existing_local_srcs.get(&path).and_then(|v| v.clone());

                let insert = TrackInsert {
                    path: path.clone(),
                    title: Some(song.title.clone()),
                    artist: song.artist.clone().or_else(|| alb.artist.clone()),
                    album: song.album.clone().or_else(|| Some(alb.name.clone())),
                    album_artist: alb.artist.clone(),
                    track_number: song.track.map(|n| n as i32),
                    disc_number: song.disc_number.map(|n| n as i32),
                    duration: song.duration.map(|n| n as i32),
                    album_art: None,
                    track_cover: None,
                    format: song.suffix.as_ref().map(|s| s.to_uppercase()),
                    bitrate: song.bit_rate.map(|b| b as i32),
                    source_type: Some("subsonic".to_string()),
                    cover_url,
                    external_id: Some(song.id.clone()),
                    content_hash: None,
                    local_src,
                    musicbrainz_recording_id: song.music_brainz_id.clone(),
                    metadata_json: build_subsonic_metadata_json(song, alb.artist.as_deref()),
                    file_id: None,
                    mtime: None,
                    size: None,
                };

                if let Ok((track_id, _)) = queries::insert_or_update_track(&tx, &insert) {
                    if track_id > 0 {
                        tracks_synced += 1;
                        song_id_to_db_id.insert(song.id.clone(), track_id);

                        if let Some(cid) = alb_cover_id.or(song.cover_art.as_deref()) {
                            if let Ok(Some(album_db_id)) = tx.query_row(
                                "SELECT album_id FROM tracks WHERE id = ?1",
                                [track_id],
                                |row| row.get::<_, Option<i64>>(0),
                            ) {
                                let has_valid_art = existing_album_art
                                    .get(&album_db_id)
                                    .and_then(|p| p.as_ref())
                                    .map(|p| !p.is_empty() && std::path::Path::new(p).exists())
                                    .unwrap_or(false);
                                if !has_valid_art && queued_cover_albums.insert(album_db_id) {
                                    missing_album_covers.push((album_db_id, cid.to_string()));
                                }
                            }
                        }
                    }
                }
            }
        }

        // Sync playlists
        let mut seen_playlist_server_ids: HashSet<String> = HashSet::new();
        for (pl, songs) in &playlist_entries {
            if pl.id.is_empty() {
                continue;
            }
            seen_playlist_server_ids.insert(pl.id.clone());
            let cov = pl
                .cover_art
                .as_deref()
                .map(|c| format!("subsonic-cover://{}", c));

            let existing_local_id: Option<i64> = tx
                .query_row(
                    "SELECT CAST(local_id AS INTEGER) FROM sync_id_map WHERE server_id = ?1 AND entity_type = 'subsonic_playlist'",
                    params![pl.id],
                    |row| row.get(0),
                )
                .ok();

            let local_pl_id = if let Some(lid) = existing_local_id {
                let exists: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM playlists WHERE id = ?1)",
                        [lid],
                        |row| row.get(0),
                    )
                    .unwrap_or(false);
                if exists {
                    tx.execute(
                        "UPDATE playlists SET name = ?1, cover_url = COALESCE(?2, cover_url) WHERE id = ?3",
                        params![pl.name, cov, lid],
                    )
                    .map_err(|e| e.to_string())?;
                    lid
                } else {
                    let lid = queries::create_playlist(&tx, &pl.name, cov.as_deref())
                        .map_err(|e| e.to_string())?;
                    tx.execute(
                        "UPDATE sync_id_map SET local_id = ?1 WHERE server_id = ?2 AND entity_type = 'subsonic_playlist'",
                        params![lid.to_string(), pl.id],
                    )
                    .map_err(|e| e.to_string())?;
                    lid
                }
            } else {
                let lid = queries::create_playlist(&tx, &pl.name, cov.as_deref())
                    .map_err(|e| e.to_string())?;
                tx.execute(
                    "INSERT OR REPLACE INTO sync_id_map (local_id, entity_type, server_id) VALUES (?1, 'subsonic_playlist', ?2)",
                    params![lid.to_string(), pl.id],
                )
                .map_err(|e| e.to_string())?;
                lid
            };

            tx.execute("DELETE FROM playlist_tracks WHERE playlist_id = ?1", [local_pl_id])
                .map_err(|e| e.to_string())?;
            for (pos, song) in songs.iter().enumerate() {
                let db_tid = song_id_to_db_id.get(&song.id).copied().or_else(|| {
                    let p = format!("subsonic://{}", song.id);
                    tx.query_row("SELECT id FROM tracks WHERE path = ?1", [p], |r| r.get(0))
                        .ok()
                });
                if let Some(tid) = db_tid {
                    let _ = tx.execute(
                        "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_id, position) VALUES (?1, ?2, ?3)",
                        params![local_pl_id, tid, pos as i32],
                    );
                }
            }
            playlists_synced += 1;
        }

        // Remove mapped Subsonic playlists deleted on server
        if !playlist_entries.is_empty() {
            let mut stmt = tx
                .prepare("SELECT local_id, server_id FROM sync_id_map WHERE entity_type = 'subsonic_playlist'")
                .map_err(|e| e.to_string())?;
            let mapped: Vec<(String, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            drop(stmt);
            for (local_id_str, server_id) in mapped {
                if !seen_playlist_server_ids.contains(&server_id) {
                    if let Ok(lid) = local_id_str.parse::<i64>() {
                        let _ = tx.execute("DELETE FROM playlists WHERE id = ?1", [lid]);
                    }
                    let _ = tx.execute(
                        "DELETE FROM sync_id_map WHERE local_id = ?1 AND entity_type = 'subsonic_playlist'",
                        params![local_id_str],
                    );
                }
            }
        }

        // Reconcile server starred songs into liked_tracks
        for sid in &starred_song_ids {
            let db_tid = song_id_to_db_id.get(sid).copied().or_else(|| {
                let p = format!("subsonic://{}", sid);
                tx.query_row("SELECT id FROM tracks WHERE path = ?1", [p], |r| r.get(0))
                    .ok()
            });
            if let Some(tid) = db_tid {
                if tx
                    .execute(
                        "INSERT OR IGNORE INTO liked_tracks (track_id) VALUES (?1)",
                        [tid],
                    )
                    .map(|n| n > 0)
                    .unwrap_or(false)
                {
                    starred_synced += 1;
                }
            }
        }

        // Only prune missing server tracks when all album requests succeeded cleanly
        if album_fetch_errors == 0 {
            for existing_path in existing_local_srcs.keys() {
                if !seen_paths.contains(existing_path)
                    && existing_local_srcs
                        .get(existing_path)
                        .and_then(|v| v.as_ref())
                        .is_none()
                {
                    if let Ok(n) = tx.execute(
                        "DELETE FROM tracks WHERE path = ?1 AND source_type = 'subsonic' AND local_src IS NULL",
                        [existing_path],
                    ) {
                        tracks_removed += n;
                    }
                }
            }
            let _ = prune_orphaned_library_entities(&tx);
        }

        tx.commit().map_err(|e| e.to_string())?;
    }

    // 6. Save sync timestamp
    let synced_at = chrono::Utc::now().to_rfc3339();
    {
        let mut guard = state.config.lock().unwrap();
        guard.last_sync_at = Some(synced_at.clone());
    }
    let updated_cfg = state.config.lock().unwrap().clone();
    let _ = persist_config_to_disk(&app, &updated_cfg).await;

    // 7. Prefetch missing album covers in background (no credentials in DB)
    spawn_subsonic_cover_prefetch(app, db.inner().clone(), updated_cfg, missing_album_covers);

    Ok(SubsonicSyncResult {
        tracks_synced,
        albums_synced: fetched_albums.len(),
        playlists_synced,
        starred_synced,
        tracks_removed,
        synced_at,
    })
}

#[tauri::command]
pub async fn subsonic_purge_library(
    keep_downloaded: Option<bool>,
    db: tauri::State<'_, Database>,
) -> Result<usize, String> {
    let keep = keep_downloaded.unwrap_or(true);
    let mut conn = db.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;

    // Remove Subsonic-mapped playlists
    {
        let mut stmt = tx
            .prepare("SELECT local_id FROM sync_id_map WHERE entity_type = 'subsonic_playlist'")
            .map_err(|e| e.to_string())?;
        let ids: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .flatten()
            .collect();
        drop(stmt);
        for id_str in ids {
            if let Ok(lid) = id_str.parse::<i64>() {
                let _ = tx.execute("DELETE FROM playlists WHERE id = ?1", [lid]);
            }
        }
        tx.execute(
            "DELETE FROM sync_id_map WHERE entity_type = 'subsonic_playlist'",
            [],
        )
        .map_err(|e| e.to_string())?;
    }

    let removed = if keep {
        // Keep downloaded offline tracks as pure local files
        let _ = tx.execute(
            "UPDATE tracks SET path = local_src, source_type = 'local'
             WHERE source_type = 'subsonic' AND local_src IS NOT NULL AND local_src != ''",
            [],
        );
        tx.execute(
            "DELETE FROM tracks WHERE source_type = 'subsonic'",
            [],
        )
        .map_err(|e| e.to_string())?
    } else {
        tx.execute("DELETE FROM tracks WHERE source_type = 'subsonic'", [])
            .map_err(|e| e.to_string())?
    };

    let _ = prune_orphaned_library_entities(&tx);
    tx.commit().map_err(|e| e.to_string())?;
    Ok(removed)
}

#[tauri::command]
pub async fn subsonic_fetch_cover_data(
    cover_id: String,
    album_id: Option<i64>,
    state: tauri::State<'_, SubsonicState>,
    db: tauri::State<'_, Database>,
) -> Result<String, String> {
    let cfg = state.config.lock().unwrap().clone();
    if cfg.url.is_empty() {
        return Err("Subsonic not configured".into());
    }
    let clean_id = cover_id.strip_prefix("subsonic-cover://").unwrap_or(&cover_id);
    let url = build_subsonic_binary_url(
        &cfg.url,
        "getCoverArt",
        &cfg.username,
        &cfg.password,
        &[("id", clean_id), ("size", "300")],
    );
    let resp = client()
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Network error: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Cover request failed: HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| format!("Read error: {}", e))?;

    if let Some(aid) = album_id {
        if let Ok(art_path) = cover_storage::save_album_art(aid, &bytes) {
            if let Ok(conn) = db.conn.lock() {
                let _ = queries::update_album_art_path(&conn, aid, Some(&art_path));
            }
        }
    }

    let mime = match cover_storage::ImageFormat::from_bytes(&bytes) {
        Some(cover_storage::ImageFormat::Png) => "image/png",
        Some(cover_storage::ImageFormat::Webp) => "image/webp",
        _ => "image/jpeg",
    };
    Ok(format!("data:{};base64,{}", mime, STANDARD.encode(&bytes)))
}

#[tauri::command]
pub async fn subsonic_get_playlist_mappings(
    db: tauri::State<'_, Database>,
) -> Result<HashMap<i64, String>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare("SELECT local_id, server_id FROM sync_id_map WHERE entity_type = 'subsonic_playlist'")
        .map_err(|e| e.to_string())?;
    let mut map = HashMap::new();
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    for row in rows.flatten() {
        if let Ok(id) = row.0.parse::<i64>() {
            map.insert(id, row.1);
        }
    }
    Ok(map)
}

#[tauri::command]
pub async fn subsonic_register_playlist_mapping(
    local_playlist_id: i64,
    server_playlist_id: String,
    db: tauri::State<'_, Database>,
) -> Result<(), String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT OR REPLACE INTO sync_id_map (local_id, entity_type, server_id) VALUES (?1, 'subsonic_playlist', ?2)",
        params![local_playlist_id.to_string(), server_playlist_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
