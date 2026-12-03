//! iOS AVAudioSession + MPNowPlayingInfoCenter / MPRemoteCommandCenter bridge.
//!
//! Configures `AVAudioSessionCategoryPlayback` so coreaudio/cpal keeps playing
//! when switching apps or locking the screen, handles interruptions/headphone
//! disconnects, and exposes lock-screen & Control Center media controls.

use std::ffi::CString;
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

unsafe extern "C" {
    fn audion_ios_audio_init();
    fn audion_ios_audio_activate();
    fn audion_ios_now_playing_set_metadata(
        title: *const c_char,
        artist: *const c_char,
        album: *const c_char,
        duration_secs: f64,
        cover_path: *const c_char,
    );
    fn audion_ios_now_playing_set_playback(is_playing: i32, position_secs: f64);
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

fn emit_remote(event: RemoteEvent) {
    if let Some(app) = APP_HANDLE.get() {
        let _ = app.emit("smtc://event", event);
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
        1 => emit_remote(RemoteEvent::Pause),
        2 => emit_remote(RemoteEvent::Play),
        _ => {}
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
