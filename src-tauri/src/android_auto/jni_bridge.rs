// jni bridge for android auto => this is the direct channel from the plan:
// MediaNotificationService (kotlin) calls these exports straight into rust,
// bypassing evaluateJs/webview entirely,
// so browsing/playback-resolution keeps working even if the webview is suspended or the activity was torn down
//
// only compiled on android
use std::path::{Path, PathBuf};
use std::sync::{Once, OnceLock, RwLock};
use std::sync::Mutex;

use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::sys::jstring;
use jni::{JNIEnv, JavaVM};

use crate::audio::player::{AdvanceDirection, PlayerCommand, PlayerStateSync, RepeatMode};
use crate::audio::worker::{AudioCommand, PlaybackStateSync};
use crate::db::Database;
use super::{resolve_children, resolve_leaf, resolve_playback_context, search_scoped, SearchScope};

/// Audio focus state tracking for Android
static AUDIO_FOCUS_STATE: Mutex<Option<i32>> = Mutex::new(None);

/// Request audio focus for playback
fn request_audio_focus() -> bool {
    let callback = NOTIFICATION_CALLBACK.read().ok().and_then(|g| g.clone());
    let (Some(jvm), Some(callback)) = (JVM.get(), callback) else {
        return false;
    };

    let mut env = match jvm.attach_current_thread() {
        Ok(env) => env,
        Err(e) => {
            tracing::warn!("[android_audio_focus] failed to attach jvm thread: {e}");
            return false;
        }
    };

    let result = env.call_method(
        &callback,
        "requestAudioFocus",
        "()Z",
        &[],
    );

    match result {
        Ok(v) => {
            let focus_granted = v.z().unwrap_or(false);
            if focus_granted {
                let mut state = AUDIO_FOCUS_STATE.lock().unwrap();
                *state = Some(1); // AUDIOFOCUS_REQUEST_GRANTED
            }
            focus_granted
        }
        Err(e) => {
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            tracing::warn!("[android_audio_focus] requestAudioFocus call failed: {e}");
            false
        }
    }
}

/// Abandon audio focus
fn abandon_audio_focus() -> bool {
    let callback = NOTIFICATION_CALLBACK.read().ok().and_then(|g| g.clone());
    let (Some(jvm), Some(callback)) = (JVM.get(), callback) else {
        return false;
    };

    let mut env = match jvm.attach_current_thread() {
        Ok(env) => env,
        Err(e) => {
            tracing::warn!("[android_audio_focus] failed to attach jvm thread: {e}");
            return false;
        }
    };

    let result = env.call_method(
        &callback,
        "abandonAudioFocus",
        "()Z",
        &[],
    );

    match result {
        Ok(v) => {
            let result = v.z().unwrap_or(false);
            let mut state = AUDIO_FOCUS_STATE.lock().unwrap();
            *state = None;
            result
        }
        Err(e) => {
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            tracing::warn!("[android_audio_focus] abandonAudioFocus call failed: {e}");
            false
        }
    }
}

/// Get current audio focus state
fn get_audio_focus_state() -> Option<i32> {
    AUDIO_FOCUS_STATE.lock().unwrap().clone()
}

/// set once from the tauri setup hook (see lib.rs), read from every jni call below
/// a plain OnceLock rather than tauri's own state system because
/// these are raw native exports with no Tauri command injection available
static DATABASE: OnceLock<Database> = OnceLock::new();

/// the two audio engine actors, settable from either android's own cold start path
/// (init_database_cold_start, before any AppHandle/Tauri App exists)
/// or from lib.rs's .setup() hook on the first non cold start boot
/// setup() checks get_playback_and_player()
/// and reuses them rather than building a second engine (see lib.rs)
/// neither actor needs an AppHandle to run =>
/// see audio::event_bridge for how they reach the webview once one exists
static PLAYBACK: OnceLock<PlaybackStateSync> = OnceLock::new();
static PLAYER: OnceLock<PlayerStateSync> = OnceLock::new();

/// mirrors the frontend's repeat/shuffle state as last requested
/// through setRepeatNative/setShuffleNative => 
/// playTrackNative's SyncQueue has no way to read PlayerStateSync (command channel only, no query),
/// so it would otherwise reset both modes to off every time a track is tapped from android auto
static LAST_REPEAT_SHUFFLE: std::sync::Mutex<(RepeatMode, bool)> =
    std::sync::Mutex::new((RepeatMode::Off, false));

pub fn set_database(db: Database) {
    // ignore the error if already set => setup only runs once in practice,
    // but this keeps a stray second call from panicking
    let _ = DATABASE.set(db);
}

/// sets both together, never independently =>
/// they're only ever meaningful as a pair
pub fn set_playback_and_player(playback: PlaybackStateSync, player: PlayerStateSync) {
    let _ = PLAYBACK.set(playback);
    let _ = PLAYER.set(player);
}

/// used by lib.rs's .setup() to check whether android auto already cold
/// started the audio engine before .setup() ran
pub fn get_playback_and_player() -> Option<(PlaybackStateSync, PlayerStateSync)> {
    match (PLAYBACK.get(), PLAYER.get()) {
        (Some(pb), Some(pl)) => Some((pb.clone(), pl.clone())),
        _ => None,
    }
}

// ===================================================
// native -> kotlin notification sync
//
// rust pushing "now playing" state straight into
// MediaNotificationService, so the notification/MediaSession (title, artist,
// album, cover, duration, position, isPlaying) stay accurate even when
// there's no webview
// this is intentionally lightweight
// it does not replace the js driven path, which still runs
// whichever fires most recently is what's shown
// ==================================================

static JVM: OnceLock<JavaVM> = OnceLock::new();
static NOTIFICATION_CALLBACK: RwLock<Option<GlobalRef>> = RwLock::new(None);

/// Java_com_audion_app_AudionLibraryBridge_registerNotificationCallbackNative
/// called once from MediaNotificationService.onCreate with 'this'
/// (the service itself implements the callback interface)
/// see NativeNotificationCallback in AudionLibraryBridge.kt
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_registerNotificationCallbackNative<
    'local,
>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    callback: JObject<'local>,
) {
    register_notification_callback_impl(env, callback);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_registerNotificationCallbackNative<
    'local,
>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    callback: JObject<'local>,
) {
    register_notification_callback_impl(env, callback);
}

fn register_notification_callback_impl<'local>(
    env: JNIEnv<'local>,
    callback: JObject<'local>,
) {
    match env.get_java_vm() {
        Ok(vm) => {
            if JVM.set(vm).is_err() {
                // already set from a previous service instance in this process
                // (e.g. the service was killed and restarted) =>
                // expected, not an error
                tracing::info!("[android_auto] JVM already captured, keeping the existing one");
            }
        }
        Err(e) => {
            tracing::error!("[android_auto] failed to capture JavaVM for notification sync: {e}");
            return;
        }
    }
    match env.new_global_ref(callback) {
        Ok(global) => {
            if let Ok(mut slot) = NOTIFICATION_CALLBACK.write() {
                let replaced = slot.replace(global).is_some();
                if replaced {
                    tracing::info!("[android_auto] notification callback refreshed after service restart");
                } else {
                    tracing::info!("[android_auto] notification callback registered, native->kotlin sync is live");
                }
            }
        }
        Err(e) => {
            tracing::error!("[android_auto] failed to create global ref for notification callback: {e}");
        }
    }
}

/// attaches to the jvm
/// (this is called from worker.rs's audio thread and player.rs's actor thread)
/// and invokes NativeNotificationCallback.onNativeAudioEvent(json) on the kotlin side
fn notify_kotlin(json: &str) {
    let callback = NOTIFICATION_CALLBACK.read().ok().and_then(|g| g.clone());
    let (Some(jvm), Some(callback)) = (JVM.get(), callback) else {
        // silent by design at debug level
        tracing::debug!("[android_auto] notify_kotlin: callback not registered yet, dropping: {json}");
        return;
    };
    let mut env = match jvm.attach_current_thread() {
        Ok(env) => env,
        Err(e) => {
            tracing::warn!("[android_auto] failed to attach jvm thread for notification sync: {e}");
            return;
        }
    };
    let jstr = match env.new_string(json) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("[android_auto] failed to build jstring for notification sync: {e}");
            return;
        }
    };
    if let Err(e) = env.call_method(
        &callback,
        "onNativeAudioEvent",
        "(Ljava/lang/String;)V",
        &[JValue::Object(&jstr)],
    ) {
        // a call_method failure often means there's now a pending java exception on this thread
        // JNI forbids making any further JNI calls while one is pending 
        // the next call on this same thread (e.g. the very next notify_position tick, milliseconds later)
        // triggers a "JNI DETECTED ERROR IN APPLICATION" abort, killing
        // the whole process
        // we must clear it here, and we grab the real underlying exception first
        if env.exception_check().unwrap_or(false) {
            let detail = match env.exception_occurred() {
                Ok(throwable) => {
                    // must clear before making any further JNI calls
                    // (including the toString() call just below)
                    let _ = env.exception_clear();
                    env.call_method(&throwable, "toString", "()Ljava/lang/String;", &[])
                        .ok()
                        .and_then(|v| v.l().ok())
                        .and_then(|obj| {
                            let jstring: JString = obj.into();
                            env.get_string(&jstring)
                                .ok()
                                .map(|s| s.to_string_lossy().into_owned())
                        })
                        .unwrap_or_else(|| "<exception occurred but toString() also failed>".to_string())
                }
                Err(_) => {
                    let _ = env.exception_clear();
                    "<exception_check true but exception_occurred failed>".to_string()
                }
            };
            tracing::error!("[android_auto] onNativeAudioEvent threw: {detail}");
        } else {
            // call_method failed with no pending exception (e.g. method not
            // found)
            tracing::warn!("[android_auto] onNativeAudioEvent call failed: {e}");
        }
    }
}

// ===================================================
// native -> kotlin SAF-scoped file delete
//
// delete_lyrics_by_token (see commands/lyrics.rs) 
// used to call fs::remove_file directly on resolved real paths,
// which needs MANAGE_EXTERNAL_STORAGE on android 11+
// this callback lets lyrics deletion go through the DocumentFile
// the tree permission actually covers instead, so it works without that permission
// see MainActivity.SafDeleteInterface.deleteViaSaf for the kotlin side
// ===================================================

static SAF_DELETE_CALLBACK: RwLock<Option<GlobalRef>> = RwLock::new(None);

/// Java_com_audion_app_AudionLibraryBridge_registerSafDeleteCallbackNative
/// called once from MainActivity.onCreate with 'this'
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_registerSafDeleteCallbackNative<
    'local,
>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    callback: JObject<'local>,
) {
    register_saf_delete_callback_impl(env, callback);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_registerSafDeleteCallbackNative<
    'local,
>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    callback: JObject<'local>,
) {
    register_saf_delete_callback_impl(env, callback);
}

fn register_saf_delete_callback_impl<'local>(
    env: JNIEnv<'local>,
    callback: JObject<'local>,
) {
    match env.get_java_vm() {
        Ok(vm) => {
            // may already be set by registerNotificationCallbackNative => fine, same JVM
            let _ = JVM.set(vm);
        }
        Err(e) => {
            tracing::error!("[android_auto] failed to capture JavaVM for SAF delete: {e}");
            return;
        }
    }
    match env.new_global_ref(callback) {
        Ok(global) => {
            if let Ok(mut slot) = SAF_DELETE_CALLBACK.write() {
                let replaced = slot.replace(global).is_some();
                if replaced {
                    tracing::info!("[android_auto] SAF delete callback refreshed after activity restart");
                } else {
                    tracing::info!("[android_auto] SAF delete callback registered");
                }
            }
        }
        Err(e) => {
            tracing::error!("[android_auto] failed to create global ref for SAF delete callback: {e}");
        }
    }
}

/// attempts to delete 'path' through the persisted SAF tree permission that covers it
///
/// returns:
/// - Some(true)  => deleted
/// - Some(false) => callback ran but couldn't delete (path not under any granted tree,
///                  DocumentFile.delete() returned false, etc); caller should NOT fall
///                  back to fs::remove_file for this path, since that will just fail the
///                  same way it did before this existed
/// - None        => callback not registered (desktop build, or android but not wired up
///                  yet) so the caller is free to fall back to fs::remove_file
pub fn delete_via_saf(path: &Path) -> Option<bool> {
    let callback = SAF_DELETE_CALLBACK.read().ok().and_then(|g| g.clone())?;
    let jvm = JVM.get()?;
    let mut env = match jvm.attach_current_thread() {
        Ok(env) => env,
        Err(e) => {
            tracing::warn!("[android_auto] failed to attach jvm thread for SAF delete: {e}");
            return Some(false);
        }
    };
    let path_str = path.to_string_lossy();
    let jstr = match env.new_string(path_str.as_ref()) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("[android_auto] failed to build jstring for SAF delete ({path_str}): {e}");
            return Some(false);
        }
    };
    let result = env.call_method(
        &callback,
        "deleteViaSaf",
        "(Ljava/lang/String;)Z",
        &[JValue::Object(&jstr)],
    );
    match result {
        Ok(v) => Some(v.z().unwrap_or(false)),
        Err(e) => {
            // pending-exception hazard same as notify_kotlin => clear before any further JNI calls
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            tracing::warn!("[android_auto] deleteViaSaf call failed for {path_str}: {e}");
            Some(false)
        }
    }
}

/// full "now playing" push title/artist/album/art/duration
/// used whenever the track changes (direct play, or a native auto-advance)
pub fn notify_track_changed(track: &crate::db::models::Track, is_playing: bool) {
    let payload = serde_json::json!({
        "type": "trackChanged",
        "title": track.title.as_deref().unwrap_or("Unknown Title"),
        "artist": track.artist.as_deref().unwrap_or("Unknown Artist"),
        "album": track.album.as_deref().unwrap_or(""),
        "artPath": track.track_cover_path.as_deref().or(track.cover_url.as_deref()),
        "durationSecs": track.duration,
        "isPlaying": is_playing,
    });
    notify_kotlin(&payload.to_string());
}

/// same as notify_track_changed but resolves the track by id first
/// for call sites (player.rs's native auto-advance) that only have a TrackRef, not a full Track
pub fn notify_track_changed_by_id(track_id: i64, is_playing: bool) {
    let Some(db) = get_database() else { return };
    let conn = match db.conn.lock() {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("[android_auto] db mutex poisoned in notify_track_changed_by_id: {e}");
            return;
        }
    };
    match crate::db::tracks::get_track_by_id(&conn, track_id) {
        Ok(Some(track)) => {
            drop(conn);
            notify_track_changed(&track, is_playing);
        }
        Ok(None) => {
            tracing::warn!("[android_auto] notify_track_changed_by_id: no track for id {track_id}");
        }
        Err(e) => {
            tracing::error!("[android_auto] notify_track_changed_by_id: lookup failed: {e}");
        }
    }
}

/// position only tick,
/// forwarded from worker.rs's AudioEvent::StateChanged on mostly every playback position update
/// this is what keeps auto/the notification's seek bar/scrubber moving accurately without webview
pub fn notify_position(position_secs: f64) {
    let payload = serde_json::json!({
        "type": "position",
        "positionSecs": position_secs,
    });
    notify_kotlin(&payload.to_string());
}

/// isPlaying only flip, with no track/position data 
/// used by resumeNative/pauseNative/stopNative
/// so a resume/pause issued from anywhere
/// (auto's transport controls, the notification buttons, bluetooth avrcp)
/// reflects back into the notification immediately
pub fn notify_playing_state(is_playing: bool) {
    let payload = serde_json::json!({
        "type": "playbackState",
        "isPlaying": is_playing,
    });
    notify_kotlin(&payload.to_string());
}

/// json string for an empty/failed result
/// kept as one constant so every early-return below produces the same shape kotlin already expects
const EMPTY_ARRAY: &str = "[]";

pub fn get_database() -> Option<Database> {
    match DATABASE.get() {
        Some(db) => Some(db.clone()),
        None => {
            tracing::warn!("[android_auto] jni call before database was initialized");
            None
        }
    }
}

static COLD_START_INIT: Once = Once::new();

/// initializes the database and the settings derived caches lib.rs's setup hook applies
/// without needing tauri's App/AppHandle at all =>
/// this is what lets android auto browse a real library on a cold start
/// app_data_dir must be the exact same path tauri's app_data_dir() resolves to on android
/// (Context.dataDir, NOT Context.filesDir) =>
/// see the caller in MediaNotificationService.kt for where that's sourced from
pub fn init_database_cold_start(app_data_dir: &str) {
    COLD_START_INIT.call_once(|| {
        // the only logger install point that runs on a cold start:
        // lib.rs's init_logging() is only reached from tauri's own run()
        // safe to call unconditionally
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Debug)
                .with_tag("audion"),
        );

        // install the same file based subscriber .setup() would install later,
        // pointed at the same directory (<app_data_dir>/logs, matching lib.rs's mobile_log_dir convention)
        // so cold-start's tracing output lands in the same audion.log file
        let log_dir = PathBuf::from(app_data_dir).join("logs");
        crate::init_file_logging(&log_dir);
        tracing::info!(path = %log_dir.display(), "[android_auto] cold-start file logging initialized");

        if DATABASE.get().is_some() {
            // lib.rs's setup hook already present
            // (e.g. the process was already  running with the app open before auto connected)
            return;
        }

        let dir = PathBuf::from(app_data_dir);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::error!("[android_auto] failed to create app data dir: {e}");
        }

        // mirrors the settings block in lib.rs's setup hook,
        // but reading the file directly
        // since there's no AppHandle to hand load_app_settings
        let settings_path = dir.join("app_settings.json");
        if let Ok(content) = std::fs::read_to_string(&settings_path) {
            match serde_json::from_str::<crate::commands::app_settings::AppSettings>(&content) {
                Ok(settings) => {
                    crate::scanner::artist_parser::set_active_delimiters(
                        settings.artist_split_rules.delimiters,
                    );
                    crate::db::artists::set_active_album_artist_mode(
                        settings.album_artist_mode,
                    );
                }
                Err(e) => {
                    tracing::warn!("[android_auto] cold start: couldn't parse app_settings.json, using defaults: {e}");
                }
            }
        }

        crate::scanner::cover_storage::init_app_data_dir(dir.clone());

        match Database::new(&dir) {
            Ok(db) => {
                set_database(db);
                tracing::info!("[android_auto] database cold-started from {app_data_dir}");
            }
            Err(e) => {
                tracing::error!("[android_auto] cold start database init failed: {e}");
            }
        }

        // bring up the two audio actor threads too
        // this is what lets playTrackNative etc. actually play audio on a cold start
        let (player_event_tx, player_event_rx) = crossbeam::channel::unbounded::<crate::audio::AudioEvent>();
        let playback = PlaybackStateSync::new(player_event_tx);
        let player = PlayerStateSync::new(player_event_rx, playback.clone());
        set_playback_and_player(playback, player);
        tracing::info!("[android_auto] audio engine cold-started");
    });
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_initDatabaseNative
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_initDatabaseNative<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    app_data_dir: JString<'local>,
) {
    let path = read_jstring(&mut env, &app_data_dir);
    init_database_cold_start(&path);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_initDatabaseNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
    app_data_dir: JString<'local>,
) {
    Java_com_audionplayer_audion_AudionLibraryBridge_initDatabaseNative(env, class, app_data_dir);
}

fn jstring_from(env: &mut JNIEnv, s: &str) -> jstring {
    match env.new_string(s) {
        Ok(j) => j.into_raw(),
        Err(e) => {
            tracing::error!("[android_auto] failed to build jstring: {e}");
            std::ptr::null_mut()
        }
    }
}

fn read_jstring(env: &mut JNIEnv, s: &JString) -> String {
    match env.get_string(s) {
        Ok(java_str) => String::from(java_str),
        Err(e) => {
            tracing::error!("[android_auto] failed to read jstring arg: {e}");
            String::new()
        }
    }
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_getChildrenNative
/// returns a json array of BrowseNode
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_getChildrenNative<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    node_id: JString<'local>,
) -> jstring {
    let id = read_jstring(&mut env, &node_id);

    let Some(db) = get_database() else {
        return jstring_from(&mut env, EMPTY_ARRAY);
    };

    let conn = match db.conn.lock() {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("[android_auto] db mutex poisoned: {e}");
            return jstring_from(&mut env, EMPTY_ARRAY);
        }
    };
    let json = match resolve_children(&conn, &id) {
        Ok(nodes) => serde_json::to_string(&nodes).unwrap_or_else(|_| EMPTY_ARRAY.to_string()),
        Err(e) => {
            tracing::error!("[android_auto] resolve_children({id}) failed: {e}");
            EMPTY_ARRAY.to_string()
        }
    };
    drop(conn);

    jstring_from(&mut env, &json)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_getChildrenNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
    node_id: JString<'local>,
) -> jstring {
    Java_com_audionplayer_audion_AudionLibraryBridge_getChildrenNative(env, class, node_id)
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_getItemNative
/// returns a json Track object, or the literal "null" if not found/leaf wasn't a track id
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_getItemNative<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    node_id: JString<'local>,
) -> jstring {
    let id = read_jstring(&mut env, &node_id);

    let Some(db) = get_database() else {
        return jstring_from(&mut env, "null");
    };

    let conn = match db.conn.lock() {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("[android_auto] db mutex poisoned: {e}");
            return jstring_from(&mut env, "null");
        }
    };
    let json = match resolve_leaf(&conn, &id) {
        Ok(Some(track)) => serde_json::to_string(&track).unwrap_or_else(|_| "null".to_string()),
        Ok(None) => "null".to_string(),
        Err(e) => {
            tracing::error!("[android_auto] resolve_leaf({id}) failed: {e}");
            "null".to_string()
        }
    };
    drop(conn);

    jstring_from(&mut env, &json)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_getItemNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
    node_id: JString<'local>,
) -> jstring {
    Java_com_audionplayer_audion_AudionLibraryBridge_getItemNative(env, class, node_id)
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_searchNative
/// scope is one of "tracks" / "albums" / "artists" / "playlists",
/// matching the 4 library chips (anything else returns an empty array)
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_searchNative<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    scope: JString<'local>,
    query: JString<'local>,
) -> jstring {
    let scope_str = read_jstring(&mut env, &scope);
    let query_str = read_jstring(&mut env, &query);

    let scope = match scope_str.as_str() {
        "tracks" => SearchScope::Tracks,
        "albums" => SearchScope::Albums,
        "artists" => SearchScope::Artists,
        "playlists" => SearchScope::Playlists,
        other => {
            tracing::warn!("[android_auto] unknown search scope: {other}");
            return jstring_from(&mut env, EMPTY_ARRAY);
        }
    };

    let Some(db) = get_database() else {
        return jstring_from(&mut env, EMPTY_ARRAY);
    };

    let conn = match db.conn.lock() {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("[android_auto] db mutex poisoned: {e}");
            return jstring_from(&mut env, EMPTY_ARRAY);
        }
    };
    let json = match search_scoped(&conn, scope, &query_str) {
        Ok(nodes) => serde_json::to_string(&nodes).unwrap_or_else(|_| EMPTY_ARRAY.to_string()),
        Err(e) => {
            tracing::error!("[android_auto] search_scoped failed: {e}");
            EMPTY_ARRAY.to_string()
        }
    };
    drop(conn);

    jstring_from(&mut env, &json)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_searchNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
    scope: JString<'local>,
    query: JString<'local>,
) -> jstring {
    Java_com_audionplayer_audion_AudionLibraryBridge_searchNative(env, class, scope, query)
}

// =============================================================================
// playback control => bypasses evaluateJs/webview entirely
// audio_play/pause/resume/stop/seek and next/prev
// already live behind two existing actor threads (PlaybackStateSync, PlayerStateSync)
// fed by plain message channels => 
// these exports just reach the same channels directly
// =============================================================================

fn playback() -> Option<&'static PlaybackStateSync> {
    let pb = PLAYBACK.get();
    if pb.is_none() {
        tracing::warn!("[android_auto] jni playback call before the audio engine was cold-started");
    }
    pb
}

fn player() -> Option<&'static PlayerStateSync> {
    let pl = PLAYER.get();
    if pl.is_none() {
        tracing::warn!("[android_auto] jni playback call before the audio engine was cold-started");
    }
    pl
}

/// deliberately skips resolve_audio_path's server track download branch:
/// that's async (network + auth token lookup) and 
/// android auto's use case is the local library
fn resolve_local_path(track: &crate::db::models::Track) -> String {
    if let Some(local) = &track.local_src {
        if std::path::Path::new(local).exists() {
            return local.clone();
        }
    }
    track.path.clone()
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_playTrackNative
/// mediaId is one of our own "track:<id>" node ids
/// also syncs an album-context queue into PlayerStateSync
/// (see resolve_playback_context)
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_playTrackNative<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    media_id: JString<'local>,
) {
    let id = read_jstring(&mut env, &media_id);

    let Some(db) = get_database() else { return };
    let conn = match db.conn.lock() {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("[android_auto] db mutex poisoned: {e}");
            return;
        }
    };

    let track = match resolve_leaf(&conn, &id) {
        Ok(Some(t)) => t,
        Ok(None) => {
            tracing::warn!("[android_auto] playTrackNative: no track for {id}");
            return;
        }
        Err(e) => {
            tracing::error!("[android_auto] playTrackNative: resolve_leaf failed: {e}");
            return;
        }
    };

    let (queue, index) = match resolve_playback_context(&conn, &track) {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("[android_auto] playTrackNative: context resolution failed: {e}");
            (vec![track.clone()], 0)
        }
    };
    drop(conn);

    let path = resolve_local_path(&track);

    if let Some(pb) = playback() {
        let _ = request_audio_focus();
        if let Err(e) = pb.send(AudioCommand::Play(path, None)) {
            tracing::error!("[android_auto] playTrackNative: AudioCommand::Play failed: {e}");
        } else {
            // notification/MediaSession sync
            // see notify_track_changed's doc comment
            notify_track_changed(&track, true);
        }
    }

    // sync the queue context so next/prev has something to work with,
    // but this happens after the direct play above =>
    // the tapped track starts immediately, it doesn't wait on the queue sync round trip
    if let Some(pl) = player() {
        let track_refs: Vec<crate::audio::player::TrackRef> = queue
            .iter()
            .map(|t| crate::audio::player::TrackRef {
                id: t.id,
                path: resolve_local_path(t),
                duration_secs: t.duration.map(|d| d as f64),
                is_streaming: t.source_type.as_deref() == Some("server"),
            })
            .collect();
        let (repeat, shuffle) = *LAST_REPEAT_SHUFFLE.lock().unwrap_or_else(|e| {
            tracing::warn!("[android_auto] LAST_REPEAT_SHUFFLE mutex poisoned — recovering last known state");
            e.into_inner()
        });
        if let Err(e) = pl.send(PlayerCommand::SyncQueue {
            tracks: track_refs,
            index,
            repeat,
            shuffle,
            // shuffle order isn't tracked here => reset the ordering rather
            // than emitting a stale one
            shuffled_indices: Vec::new(),
            shuffled_index: 0,
        }) {
            tracing::error!("[android_auto] failed to send PlayerCommand::SyncQueue: {e}");
        }
        if let Err(e) = pl.send(PlayerCommand::SetCurrent { index }) {
            tracing::error!("[android_auto] failed to send PlayerCommand::SetCurrent: {e}");
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_playTrackNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
    media_id: JString<'local>,
) {
    Java_com_audionplayer_audion_AudionLibraryBridge_playTrackNative(env, class, media_id);
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_resumeNative (MediaSessionCompat.onPlay)
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_resumeNative<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) {
    if let Some(pb) = playback() {
        let _ = request_audio_focus();
        if let Err(e) = pb.send(AudioCommand::Resume) {
            tracing::error!("[android_auto] failed to send AudioCommand::Resume: {e}");
        }
        notify_playing_state(true);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_resumeNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
) {
    Java_com_audionplayer_audion_AudionLibraryBridge_resumeNative(env, class);
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_pauseNative
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_pauseNative<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) {
    if let Some(pb) = playback() {
        if let Err(e) = pb.send(AudioCommand::Pause) {
            tracing::error!("[android_auto] failed to send AudioCommand::Pause: {e}");
        }
        let _ = abandon_audio_focus();
        notify_playing_state(false);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_pauseNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
) {
    Java_com_audionplayer_audion_AudionLibraryBridge_pauseNative(env, class);
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_stopNative
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_stopNative<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) {
    if let Some(pb) = playback() {
        if let Err(e) = pb.send(AudioCommand::Stop) {
            tracing::error!("[android_auto] failed to send AudioCommand::Stop: {e}");
        }
        let _ = abandon_audio_focus();
        notify_playing_state(false);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_stopNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
) {
    Java_com_audionplayer_audion_AudionLibraryBridge_stopNative(env, class);
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_seekNative
/// positionSeconds is an absolute position, not a 0.0-1.0 fraction => see
/// AudioCommand::SeekAbsolute / AudioEngine::seek_absolute
/// for why this needs its own command rather than reusing Seek
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_seekNative<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    position_seconds: jni::sys::jdouble,
) {
    if let Some(pb) = playback() {
        if let Err(e) = pb.send(AudioCommand::SeekAbsolute(position_seconds)) {
            tracing::error!("[android_auto] failed to send AudioCommand::SeekAbsolute: {e}");
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_seekNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
    position_seconds: jni::sys::jdouble,
) {
    Java_com_audionplayer_audion_AudionLibraryBridge_seekNative(env, class, position_seconds);
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_nextNative
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_nextNative<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) {
    if let Some(pl) = player() {
        if let Err(e) = pl.send(PlayerCommand::ColdAdvance { direction: AdvanceDirection::Next }) {
            tracing::error!("[android_auto] failed to send PlayerCommand::ColdAdvance(Next): {e}");
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_nextNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
) {
    Java_com_audionplayer_audion_AudionLibraryBridge_nextNative(env, class);
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_previousNative
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_previousNative<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) {
    if let Some(pl) = player() {
        if let Err(e) = pl.send(PlayerCommand::ColdAdvance { direction: AdvanceDirection::Previous }) {
            tracing::error!("[android_auto] failed to send PlayerCommand::ColdAdvance(Previous): {e}");
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_previousNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
) {
    Java_com_audionplayer_audion_AudionLibraryBridge_previousNative(env, class);
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_setShuffleNative
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_setShuffleNative<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    enabled: jni::sys::jboolean,
) {
    LAST_REPEAT_SHUFFLE.lock().unwrap_or_else(|e| {
        tracing::warn!("[android_auto] LAST_REPEAT_SHUFFLE mutex poisoned — recovering last known state");
        e.into_inner()
    }).1 = enabled != 0;
    if let Some(pl) = player() {
        if let Err(e) = pl.send(PlayerCommand::SetShuffleMode(enabled != 0)) {
            tracing::error!("[android_auto] failed to send PlayerCommand::SetShuffleMode: {e}");
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_setShuffleNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
    enabled: jni::sys::jboolean,
) {
    Java_com_audionplayer_audion_AudionLibraryBridge_setShuffleNative(env, class, enabled);
}

/// Java_com_audionplayer_audion_AudionLibraryBridge_setRepeatNative
/// mode is one of "none" / "one" / "all", matching the frontend's repeat store
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_setRepeatNative<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    mode: JString<'local>,
) {
    let mode_str = read_jstring(&mut env, &mode);
    let mode = match mode_str.as_str() {
        "one" => RepeatMode::One,
        "all" => RepeatMode::All,
        _ => RepeatMode::Off,
    };
    LAST_REPEAT_SHUFFLE.lock().unwrap_or_else(|e| {
        tracing::warn!("[android_auto] LAST_REPEAT_SHUFFLE mutex poisoned — recovering last known state");
        e.into_inner()
    }).0 = mode;
    if let Some(pl) = player() {
        if let Err(e) = pl.send(PlayerCommand::SetRepeatMode(mode)) {
            tracing::error!("[android_auto] failed to send PlayerCommand::SetRepeatMode: {e}");
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_setRepeatNative<'local>(
    env: JNIEnv<'local>,
    class: JClass<'local>,
    mode: JString<'local>,
) {
    Java_com_audionplayer_audion_AudionLibraryBridge_setRepeatNative(env, class, mode);
}

// ===================================================
// Android 14+ Bit-Perfect USB DAC JNI Bridge
// ===================================================

static EXCLUSIVE_AUDIO_BRIDGE: RwLock<Option<GlobalRef>> = RwLock::new(None);

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_registerExclusiveAudioBridgeNative<
    'local,
>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    bridge: JObject<'local>,
) {
    if let Ok(vm) = env.get_java_vm() {
        let _ = JVM.set(vm);
    }
    if let Ok(global) = env.new_global_ref(bridge) {
        if let Ok(mut slot) = EXCLUSIVE_AUDIO_BRIDGE.write() {
            *slot = Some(global);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_onAudioRouteChangedNative<
    'local,
>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    has_usb_dac: jni::sys::jboolean,
) {
    if let Some(pb) = playback() {
        let _ = pb.send(AudioCommand::RouteChanged {
            is_usb_dac: has_usb_dac != 0,
        });
    }
}

pub fn get_jvm() -> Option<&'static JavaVM> {
    JVM.get()
}

pub fn get_exclusive_audio_bridge() -> Option<GlobalRef> {
    EXCLUSIVE_AUDIO_BRIDGE.read().ok().and_then(|g| g.clone())
}

pub fn is_android_bit_perfect_supported() -> bool {
    let (Some(jvm), Some(bridge)) = (JVM.get(), get_exclusive_audio_bridge()) else {
        return false;
    };
    let Ok(mut env) = jvm.attach_current_thread() else {
        return false;
    };
    match env.call_method(&bridge, "isBitPerfectSupported", "()Z", &[]) {
        Ok(val) => val.z().unwrap_or(false),
        Err(_) => {
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            false
        }
    }
}

pub fn android_acquire_bit_perfect_session(
    sample_rate: u32,
    channels: u16,
    preferred_bit_depth: u16,
) -> Result<String, String> {
    let jvm = JVM.get().ok_or("Android JVM not initialized")?;
    let bridge = get_exclusive_audio_bridge()
        .ok_or("AndroidExclusiveAudio bridge not registered")?;
    let mut env = jvm
        .attach_current_thread()
        .map_err(|e| format!("Failed to attach JVM thread: {e}"))?;

    let val = env
        .call_method(
            &bridge,
            "acquireBitPerfectSession",
            "(III)Ljava/lang/String;",
            &[
                JValue::Int(sample_rate as i32),
                JValue::Int(channels as i32),
                JValue::Int(preferred_bit_depth as i32),
            ],
        )
        .map_err(|e| {
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            format!("acquireBitPerfectSession JNI call failed: {e}")
        })?;

    let obj = val
        .l()
        .map_err(|e| format!("Invalid return type from acquireBitPerfectSession: {e}"))?;
    let jstr: JString = obj.into();
    let s = env
        .get_string(&jstr)
        .map_err(|e| format!("Failed to read acquireBitPerfectSession result: {e}"))?;
    Ok(s.to_string_lossy().into_owned())
}

pub fn android_release_bit_perfect_session(handle: i64) {
    let (Some(jvm), Some(bridge)) = (JVM.get(), get_exclusive_audio_bridge()) else {
        return;
    };
    let Ok(mut env) = jvm.attach_current_thread() else {
        return;
    };
    if env
        .call_method(
            &bridge,
            "releaseBitPerfectSession",
            "(J)V",
            &[JValue::Long(handle)],
        )
        .is_err()
    {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
    }
}