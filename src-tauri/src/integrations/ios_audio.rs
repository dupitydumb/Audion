//! iOS AVAudioSession + AVPlayer + MPNowPlayingInfoCenter / MPRemoteCommandCenter bridge.
//!
//! Configures `AVAudioSessionCategoryPlayback` so both CoreAudio/cpal (local files)
//! and native `AVPlayer` (HTTP/HTTPS/HLS streams) continue playing when switching
//! apps or locking the screen, handles interruptions/headphone disconnects, and
//! exposes lock-screen & Control Center media controls.

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::sync::OnceLock;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::audio::worker::AudioCommand;
use crate::audio::PlaybackStateSync;

static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();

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
    fn audion_ios_avplayer_play(url: *const c_char, volume: f64, start_secs: f64);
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
    if let Some(pb) = app.try_state::<PlaybackStateSync>() {
        match kind {
            1 => {
                let _ = pb.send(AudioCommand::Pause);
            }
            2 => {
                ensure_session_active();
                let _ = pb.send(AudioCommand::Resume);
            }
            _ => {}
        }
    }

    match kind {
        1 => {
            avplayer_pause();
            emit_remote(RemoteEvent::Pause);
        }
        2 => {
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
        1 => emit_avplayer(AvPlayerEvent::Ended {
            position: pos_secs,
            duration: dur_secs,
        }),
        2 => emit_avplayer(AvPlayerEvent::Error {
            message: if text.is_empty() {
                "AVPlayer playback error".to_string()
            } else {
                text
            },
        }),
        3 => emit_avplayer(AvPlayerEvent::PlayState {
            playing: text == "playing",
            position: pos_secs,
            duration: dur_secs,
        }),
        4 => emit_avplayer(AvPlayerEvent::TimeUpdate {
            position: pos_secs,
            duration: dur_secs,
        }),
        _ => {}
    }
}

pub fn avplayer_play(url: &str, volume: f64, start_secs: f64) -> Result<(), String> {
    let c_url = CString::new(url).map_err(|_| "Stream URL contains invalid NUL byte".to_string())?;
    unsafe {
        audion_ios_avplayer_play(c_url.as_ptr(), volume, start_secs);
    }
    Ok(())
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
    let c_title = CString::new(title).unwrap_or_default();
    let c_artist = artist.and_then(|s| CString::new(s).ok());
    let c_album = album.and_then(|s| CString::new(s).ok());
    let c_cover = cover_url.and_then(|s| CString::new(s).ok());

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
