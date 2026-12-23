//! iOS AVAudioSession + AVPlayer + MPNowPlayingInfoCenter / MPRemoteCommandCenter bridge.
//!
//! Configures `AVAudioSessionCategoryPlayback` so both CoreAudio/cpal (local files)
//! and native `AVPlayer` (HTTP/HTTPS/HLS streams) continue playing when switching
//! apps or locking the screen, handles interruptions/headphone disconnects, and
//! exposes lock-screen & Control Center media controls.

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use sha2::{Digest, Sha256};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::audio::worker::AudioCommand;
use crate::audio::PlaybackStateSync;

static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static CURRENT_META_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "data")]
enum RemoteEvent {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    SetPosition { secs: f64 },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "data")]
enum AvPlayerEvent {
    Ended { position: f64, duration: f64 },
    Error { message: String },
    PlayState { playing: bool, position: f64, duration: f64 },
    TimeUpdate { position: f64, duration: f64 },
    AutoAdvanced { track_id: i64, position: f64, duration: f64 },
}

#[derive(Debug, Clone, Serialize)]
pub struct IosAvPlayerState {
    pub position: f64,
    pub duration: f64,
    pub playing: bool,
}

unsafe extern "C" {
    fn audion_ios_audio_init();
    fn audion_ios_audio_activate();
    fn audion_ios_audio_deactivate();
    fn audion_ios_configure_rate_match(
        target_rate: f64,
        out_actual_rate: *mut f64,
        out_port_name: *mut c_char,
        port_name_cap: i32,
        out_matched: *mut i32,
    ) -> i32;
    fn audion_ios_clear_rate_match();
    fn audion_ios_begin_bg_task();
    fn audion_ios_end_bg_task();
    fn audion_ios_now_playing_set_metadata(
        title: *const c_char,
        artist: *const c_char,
        album: *const c_char,
        duration_secs: f64,
        cover_path: *const c_char,
    );
    fn audion_ios_now_playing_set_playback(is_playing: i32, position_secs: f64);
    fn audion_ios_avplayer_play(
        url: *const c_char,
        headers_json: *const c_char,
        volume: f64,
        start_secs: f64,
    );
    fn audion_ios_avplayer_set_next(
        track_id: i64,
        url: *const c_char,
        headers_json: *const c_char,
        title: *const c_char,
        artist: *const c_char,
        album: *const c_char,
        duration_secs: f64,
        cover_path: *const c_char,
    );
    fn audion_ios_avplayer_set_next_cover(track_id: i64, cover_path: *const c_char);
    fn audion_ios_avplayer_clear_next();
    fn audion_ios_avplayer_pause();
    fn audion_ios_avplayer_resume();
    fn audion_ios_avplayer_stop();
    fn audion_ios_avplayer_seek(secs: f64);
    fn audion_ios_avplayer_set_volume(volume: f64);
    fn audion_ios_avplayer_get_state(out_pos: *mut f64, out_dur: *mut f64, out_playing: *mut i32);
}

/// Initialize the iOS AVAudioSession (.playback) and remote command handlers.
pub fn init(app: AppHandle) {
    let _ = APP_HANDLE.set(app);
    unsafe {
        audion_ios_audio_init();
    }
    tracing::info!("[iOS Audio] AVAudioSession (.playback) and MPRemoteCommandCenter initialized");
}

#[derive(Debug, Clone)]
pub struct IosRateMatchResult {
    pub actual_sample_rate: u32,
    pub port_name: String,
    pub matched: bool,
}

#[derive(Debug, Clone)]
pub enum IosRateMatchError {
    NotUsbDac,
    Failed(String),
}

/// Request `target_rate` on `AVAudioSession` when a USB DAC (`AVAudioSessionPortUSBAudio`) is active.
pub fn configure_rate_match(target_rate: u32) -> Result<IosRateMatchResult, IosRateMatchError> {
    let mut actual_rate: f64 = 0.0;
    let mut matched: i32 = 0;
    let mut port_buf = [0u8; 256];
    let rc = unsafe {
        audion_ios_configure_rate_match(
            target_rate as f64,
            &mut actual_rate,
            port_buf.as_mut_ptr() as *mut c_char,
            port_buf.len() as i32,
            &mut matched,
        )
    };
    match rc {
        0 => {
            let port_name = unsafe { CStr::from_ptr(port_buf.as_ptr() as *const c_char) }
                .to_string_lossy()
                .into_owned();
            Ok(IosRateMatchResult {
                actual_sample_rate: actual_rate.round().max(1.0) as u32,
                port_name: if port_name.is_empty() {
                    "USB DAC".to_string()
                } else {
                    port_name
                },
                matched: matched != 0,
            })
        }
        1 => Err(IosRateMatchError::NotUsbDac),
        _ => Err(IosRateMatchError::Failed(
            "Failed to configure AVAudioSession sample rate".to_string(),
        )),
    }
}

/// Reset `AVAudioSession.preferredSampleRate` back to system default (`0.0`).
pub fn clear_rate_match() {
    unsafe {
        audion_ios_clear_rate_match();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn audion_ios_route_changed_event(has_usb_dac: i32) {
    let Some(app) = APP_HANDLE.get() else {
        return;
    };
    if let Some(pb) = app.try_state::<PlaybackStateSync>() {
        let _ = pb.send(AudioCommand::RouteChanged {
            is_usb_dac: has_usb_dac != 0,
        });
    }
}

/// Ensure AVAudioSession is configured for playback and active before opening CoreAudio.
pub fn ensure_session_active() {
    unsafe {
        audion_ios_audio_activate();
    }
}

/// Begin an iOS UIBackgroundTask so background track transitions/downloads are not suspended.
pub fn begin_bg_task() {
    unsafe {
        audion_ios_begin_bg_task();
    }
}

/// End the active iOS UIBackgroundTask.
pub fn end_bg_task() {
    unsafe {
        audion_ios_end_bg_task();
    }
}

fn emit_remote(event: RemoteEvent) {
    if let Some(app) = APP_HANDLE.get() {
        let _ = app.emit("smtc://event", event);
    }
}

fn emit_avplayer(event: AvPlayerEvent) {
    if let Some(app) = APP_HANDLE.get() {
        let _ = app.emit("ios://audio-event", event);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn audion_ios_remote_event(kind: i32, position_secs: f64) {
    match kind {
        1 => emit_remote(RemoteEvent::Play),
        2 => emit_remote(RemoteEvent::Pause),
        3 => emit_remote(RemoteEvent::Toggle),
        4 => emit_remote(RemoteEvent::Next),
        5 => emit_remote(RemoteEvent::Previous),
        6 => emit_remote(RemoteEvent::SetPosition { secs: position_secs }),
        _ => {}
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn audion_ios_interruption_event(kind: i32) {
    let Some(app) = APP_HANDLE.get() else {
        return;
    };

    // Apply directly to the native audio engine so interruptions work even if
    // WKWebView JS execution is throttled while backgrounded, and also notify frontend.
    match kind {
        1 => {
            if let Some(pb) = app.try_state::<PlaybackStateSync>() {
                let _ = pb.send(AudioCommand::Pause);
            }
            avplayer_pause();
            emit_remote(RemoteEvent::Pause);
        }
        2 => {
            ensure_session_active();
            if let Some(pb) = app.try_state::<PlaybackStateSync>() {
                let _ = pb.send(AudioCommand::Resume);
            }
            emit_remote(RemoteEvent::Play);
        }
        3 => {
            ensure_session_active();
            avplayer_resume();
            emit_remote(RemoteEvent::Play);
        }
        _ => {}
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn audion_ios_avplayer_event(
    kind: i32,
    pos_secs: f64,
    dur_secs: f64,
    msg: *const c_char,
) {
    let text = if msg.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(msg) }.to_string_lossy().into_owned()
    };

    match kind {
        1 => {
            // Keep app/WKWebView awake while JS advances the queue after AVPlayer ends
            begin_bg_task();
            emit_avplayer(AvPlayerEvent::Ended {
                position: pos_secs,
                duration: dur_secs,
            });
        }
        2 => {
            emit_avplayer(AvPlayerEvent::Error {
                message: if text.is_empty() {
                    "AVPlayer playback error".to_string()
                } else {
                    text
                },
            });
            end_bg_task();
        }
        3 => {
            let is_playing = text == "playing";
            emit_avplayer(AvPlayerEvent::PlayState {
                playing: is_playing,
                position: pos_secs,
                duration: dur_secs,
            });
            if is_playing {
                end_bg_task();
            }
        }
        4 => emit_avplayer(AvPlayerEvent::TimeUpdate {
            position: pos_secs,
            duration: dur_secs,
        }),
        5 => {
            if let Ok(track_id) = text.trim().parse::<i64>() {
                emit_avplayer(AvPlayerEvent::AutoAdvanced {
                    track_id,
                    position: pos_secs,
                    duration: dur_secs,
                });
            }
            end_bg_task();
        }
        _ => {}
    }
}

fn effective_headers_cstring(url: &str) -> Option<CString> {
    let map = crate::audio::stream_source::resolve_effective_headers_map(url);
    if map.is_empty() {
        return None;
    }
    let json = serde_json::to_string(&map).ok()?;
    CString::new(json).ok()
}

pub fn avplayer_play(url: &str, volume: f64, start_secs: f64) -> Result<(), String> {
    let c_url = CString::new(url).map_err(|_| "Stream URL contains invalid NUL byte".to_string())?;
    let c_headers = effective_headers_cstring(url);
    unsafe {
        audion_ios_avplayer_play(
            c_url.as_ptr(),
            c_headers.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            volume,
            start_secs,
        );
    }
    Ok(())
}

pub fn avplayer_set_next(
    track_id: i64,
    url: &str,
    title: Option<&str>,
    artist: Option<&str>,
    album: Option<&str>,
    duration_secs: Option<f64>,
    cover_url: Option<&str>,
) -> Result<(), String> {
    let c_url = CString::new(url).map_err(|_| "Next stream URL contains invalid NUL byte".to_string())?;
    let c_headers = effective_headers_cstring(url);
    let c_title = title.and_then(|s| CString::new(s).ok());
    let c_artist = artist.and_then(|s| CString::new(s).ok());
    let c_album = album.and_then(|s| CString::new(s).ok());

    let is_remote_cover = cover_url
        .map(|u| u.starts_with("http://") || u.starts_with("https://"))
        .unwrap_or(false);
    let cached_local_cover = if is_remote_cover {
        cover_url.and_then(cached_remote_cover_path)
    } else {
        None
    };
    let effective_cover = if is_remote_cover {
        cached_local_cover.as_deref()
    } else {
        cover_url
    };
    let c_cover = effective_cover.and_then(|s| CString::new(s).ok());

    unsafe {
        audion_ios_avplayer_set_next(
            track_id,
            c_url.as_ptr(),
            c_headers.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            c_title.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            c_artist.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            c_album.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            duration_secs.unwrap_or(0.0),
            c_cover.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
        );
    }

    if is_remote_cover && cached_local_cover.is_none() {
        if let Some(cover_str) = cover_url.map(|s| s.to_string()) {
            tauri::async_runtime::spawn(async move {
                if let Some(local_path) = download_remote_cover(&cover_str).await {
                    if let Ok(c_path) = CString::new(local_path) {
                        unsafe {
                            audion_ios_avplayer_set_next_cover(track_id, c_path.as_ptr());
                        }
                    }
                }
            });
        }
    }

    Ok(())
}

pub fn avplayer_clear_next() {
    unsafe {
        audion_ios_avplayer_clear_next();
    }
}

pub fn avplayer_pause() {
    unsafe {
        audion_ios_avplayer_pause();
    }
}

pub fn avplayer_resume() {
    unsafe {
        audion_ios_avplayer_resume();
    }
}

pub fn avplayer_stop() {
    unsafe {
        audion_ios_avplayer_stop();
    }
}

pub fn avplayer_seek(secs: f64) {
    unsafe {
        audion_ios_avplayer_seek(secs);
    }
}

pub fn avplayer_set_volume(volume: f64) {
    unsafe {
        audion_ios_avplayer_set_volume(volume);
    }
}

pub fn avplayer_get_state() -> IosAvPlayerState {
    let mut position = 0.0;
    let mut duration = 0.0;
    let mut playing = 0i32;
    unsafe {
        audion_ios_avplayer_get_state(&mut position, &mut duration, &mut playing);
    }
    IosAvPlayerState {
        position,
        duration,
        playing: playing != 0,
    }
}

pub fn set_metadata(
    title: &str,
    artist: Option<&str>,
    album: Option<&str>,
    duration_secs: Option<f64>,
    cover_url: Option<&str>,
) {
    let meta_seq = CURRENT_META_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let is_remote_cover = cover_url
        .map(|u| u.starts_with("http://") || u.starts_with("https://"))
        .unwrap_or(false);

    // If cover_url is remote, check local cache first; otherwise apply text immediately
    // and fetch the artwork asynchronously so iOS Lock Screen displays streaming covers.
    let cached_local_cover = if is_remote_cover {
        cover_url.and_then(cached_remote_cover_path)
    } else {
        None
    };

    let effective_cover = if is_remote_cover {
        cached_local_cover.as_deref()
    } else {
        cover_url
    };

    apply_native_metadata(title, artist, album, duration_secs, effective_cover);

    if is_remote_cover && cached_local_cover.is_none() {
        if let Some(url) = cover_url.map(|s| s.to_string()) {
            let title_owned = title.to_string();
            let artist_owned = artist.map(|s| s.to_string());
            let album_owned = album.map(|s| s.to_string());
            tauri::async_runtime::spawn(async move {
                if let Some(local_path) = download_remote_cover(&url).await {
                    if CURRENT_META_SEQ.load(Ordering::SeqCst) == meta_seq {
                        apply_native_metadata(
                            &title_owned,
                            artist_owned.as_deref(),
                            album_owned.as_deref(),
                            duration_secs,
                            Some(&local_path),
                        );
                    }
                }
            });
        }
    }
}

fn apply_native_metadata(
    title: &str,
    artist: Option<&str>,
    album: Option<&str>,
    duration_secs: Option<f64>,
    cover_path: Option<&str>,
) {
    let c_title = CString::new(title).unwrap_or_default();
    let c_artist = artist.and_then(|s| CString::new(s).ok());
    let c_album = album.and_then(|s| CString::new(s).ok());
    let c_cover = cover_path.and_then(|s| CString::new(s).ok());

    unsafe {
        audion_ios_now_playing_set_metadata(
            c_title.as_ptr(),
            c_artist.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            c_album.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
            duration_secs.unwrap_or(0.0),
            c_cover.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
        );
    }
}

fn remote_cover_cache_file(url: &str) -> std::path::PathBuf {
    let mut hasher = Sha256::new();
    hasher.update(url.as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    std::env::temp_dir()
        .join("audion_ios_covers")
        .join(format!("{}.img", &hex[..24]))
}

fn cached_remote_cover_path(url: &str) -> Option<String> {
    let path = remote_cover_cache_file(url);
    if path.exists() {
        Some(path.to_string_lossy().into_owned())
    } else {
        None
    }
}

async fn download_remote_cover(url: &str) -> Option<String> {
    let dest = remote_cover_cache_file(url);
    if dest.exists() {
        return Some(dest.to_string_lossy().into_owned());
    }
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .ok()?;
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > 5 * 1024 * 1024 {
        return None;
    }
    std::fs::write(&dest, &bytes).ok()?;
    Some(dest.to_string_lossy().into_owned())
}

pub fn deactivate_session() {
    unsafe {
        audion_ios_audio_deactivate();
    }
}

pub fn set_playback(status: &str, position_secs: Option<f64>) {
    let is_playing = i32::from(status == "playing");
    let pos = position_secs.unwrap_or(-1.0);
    unsafe {
        audion_ios_now_playing_set_playback(is_playing, pos);
    }
}

/// Update iOS lock-screen / Control Center metadata directly from Rust when the
/// audio engine advances tracks while WKWebView JS may be suspended in background.
pub fn notify_track_changed_by_id(track_id: i64, is_playing: bool) {
    let Some(app) = APP_HANDLE.get() else { return };
    let Some(db) = app.try_state::<crate::db::Database>() else { return };
    let Ok(conn) = db.conn.lock() else { return };
    if let Ok(Some(track)) = crate::db::tracks::get_track_by_id(&conn, track_id) {
        drop(conn);
        let title = track.title.as_deref().unwrap_or("Unknown");
        let cover = track.track_cover_path.as_deref().or(track.cover_url.as_deref());
        set_metadata(
            title,
            track.artist.as_deref(),
            track.album.as_deref(),
            track.duration.map(|d| d as f64),
            cover,
        );
        set_playback(if is_playing { "playing" } else { "paused" }, Some(0.0));
    }
}
