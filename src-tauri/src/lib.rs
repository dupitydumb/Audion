// Audion - Local Spotify-style Music Player
// Main library entry point

mod commands;
mod db;
mod android_auto;
#[cfg(any(desktop, target_os = "ios"))]
mod integrations;
mod scanner;
mod security;
mod sync;
mod transfer;
mod utils;

// =============================================================================
// NATIVE AUDIO BACKEND
// =============================================================================
// We provide a native audio backend using rodio that bypasses the WebView.
// This is now the default backend for all platforms.
// =============================================================================
mod audio;

// =============================================================================
// ANDROID AUDIO CONTEXT INIT (JNI)
// =============================================================================
// cpal's android backend needs ndk_context::initialize_android_context called once before it can open an AAudio stream
// called from Kotlin (MainActivity.onCreate) via this JNI export
// =============================================================================
#[cfg(target_os = "android")]
mod android_audio_context {
    use std::sync::Once;

    static INIT: Once = Once::new();

    /// shared by both jni exports below
    /// any android.content.Context works here 
    /// (Activity, Application, and Service are all Context subclasses)
    pub fn init_once(env: &jni::JNIEnv<'_>, context: jni::objects::JObject<'_>) {
        INIT.call_once(|| {
            let vm = match env.get_java_vm() {
                Ok(vm) => vm,
                Err(e) => {
                    tracing::error!("[Android] Failed to get JavaVM for audio context: {e}");
                    return;
                }
            };
            let global_context = match env.new_global_ref(&context) {
                Ok(g) => g,
                Err(e) => {
                    tracing::error!("[Android] Failed to create global ref for context: {e}");
                    return;
                }
            };

            let vm_ptr = vm.get_java_vm_pointer() as *mut std::ffi::c_void;
            let context_ptr = global_context.as_obj().as_raw() as *mut std::ffi::c_void;

            // ndk_context needs this pointer to stay valid for the lifetime of the process
            std::mem::forget(global_context);

            // called exactly once with valid pointers obtained from the current JNI call
            // guarded by 'Once' above
            unsafe {
                ndk_context::initialize_android_context(vm_ptr, context_ptr);
            }
            tracing::info!("[Android] ndk_context initialized for native audio (cpal/AAudio)");
        });
    }

    /// JNI export for MainActivity initAudioContext
    // non static native method
    /// so the second parameter is the calling Activity instance
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_audionplayer_audion_MainActivity_initAudioContext(
        env: jni::JNIEnv<'_>,
        activity: jni::objects::JObject<'_>,
    ) {
        init_once(&env, activity);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_audion_app_MainActivity_initAudioContext(
        env: jni::JNIEnv<'_>,
        activity: jni::objects::JObject<'_>,
    ) {
        init_once(&env, activity);
    }

    /// JNI export for AudionApplication.onCreate
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_audionplayer_audion_AudionLibraryBridge_initAudioContextNative<
        'local,
    >(
        env: jni::JNIEnv<'local>,
        _class: jni::objects::JClass<'local>,
        context: jni::objects::JObject<'local>,
    ) {
        init_once(&env, context);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_com_audion_app_AudionLibraryBridge_initAudioContextNative<
        'local,
    >(
        env: jni::JNIEnv<'local>,
        _class: jni::objects::JClass<'local>,
        context: jni::objects::JObject<'local>,
    ) {
        init_once(&env, context);
    }
}

use db::Database;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{Emitter, Listener, Manager};
#[cfg(desktop)]
use tauri::{
    menu::{CheckMenuItem, IconMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, TrayIcon, TrayIconBuilder},
};

// =============================================================================
// OTA install on close exit gate
// =============================================================================
// by default a window close request is NOT intercepted
// only when the frontend explicitly arms intercept 
// Later on a downloaded OTA update) do we hold the close open, notify the
// frontend via OTA_BEFORE_EXIT_EVENT, and wait for ota_confirm_exit before
// letting the window actually close
// =============================================================================
struct OtaExitGate {
    /// frontend wants us to gate the next close request (set via ota_set_close_intercept)
    intercept: AtomicBool,
    /// have we already emitted OTA_BEFORE_EXIT_EVENT for the close request currently being held
    notified: AtomicBool,
    /// frontend finished its install-on-close work; let the next close through
    confirmed: AtomicBool,
}

/// event emitted to the frontend when the OS requests the window close and we
/// need it to run any deferred OTA install (see otaUpdate.ts::registerOtaExitHandler)
const OTA_BEFORE_EXIT_EVENT: &str = "ota://before-exit";

/// called by the frontend (deferOtaInstallToClose) when the user picks
/// later , on a downloaded update, or to clear the gate
/// (e.g. after restarting immediately, skipping the version, or disabling OTA)
#[tauri::command]
fn ota_set_close_intercept(window: tauri::Window, enabled: bool) {
    if let Some(gate) = window.app_handle().try_state::<OtaExitGate>() {
        gate.intercept.store(enabled, Ordering::SeqCst);
        if !enabled {
            gate.notified.store(false, Ordering::SeqCst);
            gate.confirmed.store(false, Ordering::SeqCst);
        }
    }
}

/// called by the frontend once it has finished any deferred install-on-close
/// arms the gate and actually goes through this time
#[tauri::command]
fn ota_confirm_exit(window: tauri::Window) {
    if let Some(gate) = window.app_handle().try_state::<OtaExitGate>() {
        gate.confirmed.store(true, Ordering::SeqCst);
    }
    let _ = window.close();
}    
// TRAY STATE
// holds handles to the menu items that need dynamic updates:
// 1) now_playing_title / now_playing_artist  => updated by smtc_set_metadata
// 2) play_pause                              => updated by smtc_set_playback
// 3) shuffle / repeat                        => updated by tray_update_toggles
// the TrayIcon itself is kept alive here (dropping it removes the tray icon)
// =============================================================================
#[cfg(desktop)]
pub struct TrayState {
    pub _tray: TrayIcon,
    pub now_playing_title: MenuItem<tauri::Wry>,
    pub now_playing_artist: MenuItem<tauri::Wry>,
    pub play_pause: MenuItem<tauri::Wry>,
    pub shuffle: CheckMenuItem<tauri::Wry>,
    pub repeat: MenuItem<tauri::Wry>,
    // last known artist name, used by the artist menu item click handler
    pub current_artist: std::sync::Mutex<String>,
}

struct PendingPluginInstall(pub std::sync::Mutex<Option<String>>);

#[tauri::command]
fn get_pending_plugin_install(state: tauri::State<'_, PendingPluginInstall>) -> Option<String> {
    let mut pending = state.0.lock().unwrap();
    pending.take()
}

// mirrors PendingPluginInstall: on a cold start via jump list
// a bare emit is silently dropped on cold start 
// it only works when the app is already running and the listener is live
// stashing the track id here lets the frontend pull it once it's actually ready to play it
struct PendingPlayTrack(pub std::sync::Mutex<Option<String>>);

#[tauri::command]
fn get_pending_play_track(state: tauri::State<'_, PendingPlayTrack>) -> Option<String> {
    let mut pending = state.0.lock().unwrap();
    pending.take()
}

// same cold start race as PendingPlayTrack, but for files opened via file association
struct PendingOpenFile(pub std::sync::Mutex<Option<String>>);

#[tauri::command]
fn get_pending_open_file(state: tauri::State<'_, PendingOpenFile>) -> Option<String> {
    let mut pending = state.0.lock().unwrap();
    pending.take()
}

// same list the scanner walks => scan, file open and context menu stay in sync
const ASSOCIATED_AUDIO_EXTENSIONS: &[&str] = scanner::walker::SUPPORTED_EXTENSIONS;

fn is_associated_audio_file(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ASSOCIATED_AUDIO_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
        .unwrap_or(false)
}

/// handle a file opened via file association
/// stash then emit pattern for the cold start race
/// path is stashed in PendingOpenFile regardless of whether the emit lands
fn handle_open_file(app_handle: &tauri::AppHandle, path: &str) {
    if !is_associated_audio_file(path) {
        tracing::info!("Ignoring opened file with unsupported extension: {}", path);
        return;
    }

    tracing::info!("Opening file via file association: {}", path);

    if let Some(pending_state) = app_handle.try_state::<PendingOpenFile>() {
        *pending_state.0.lock().unwrap() = Some(path.to_string());
    }
    let _ = app_handle.emit("app://open-file", path.to_string());

    #[cfg(desktop)]
    if let Some(window) = app_handle.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Redact sensitive query parameters (access_token, refresh_token, token) from deep link URLs before logging.
fn redact_deep_link_url(url_str: &str) -> String {
    match url::Url::parse(url_str) {
        Ok(mut parsed) => {
            if parsed.query().is_some() {
                let pairs: Vec<(String, String)> = parsed
                    .query_pairs()
                    .map(|(k, v)| {
                        let k_str = k.into_owned();
                        if matches!(k_str.as_str(), "access_token" | "refresh_token" | "token") {
                            (k_str, "[REDACTED]".to_string())
                        } else {
                            (k_str, v.into_owned())
                        }
                    })
                    .collect();
                parsed.query_pairs_mut().clear().extend_pairs(pairs);
            }
            parsed.to_string()
        }
        Err(_) => "<unparseable deep-link URL>".to_string(),
    }
}

/// Handle a deep link URL â€” extract tokens, store them, fetch profile, trigger sync.
/// Called from both the deep-link event listener (macOS) and the single-instance
/// callback (Windows/Linux).
fn handle_deep_link_url(app_handle: &tauri::AppHandle, url_str: &str) {
    tracing::info!("Processing deep link: {}", redact_deep_link_url(url_str));

    let url = match url::Url::parse(url_str) {
        Ok(u) => u,
        Err(e) => {
            tracing::error!("Failed to parse deep link URL: {}", e);
            return;
        }
    };

    // audion://install-plugin?url=... or audion://plugin/install?url=...
    if url.host_str() == Some("install-plugin")
        || (url.host_str() == Some("plugin") && url.path().trim_matches('/') == "install")
    {
        let mut repo_url = None;
        for (key, value) in url.query_pairs() {
            if key == "url" || key == "repo" {
                repo_url = Some(value.into_owned());
            }
        }
        if let Some(repo) = repo_url {
            tracing::info!("Deep link plugin install request: {}", repo);
            if let Some(pending_state) = app_handle.try_state::<PendingPluginInstall>() {
                *pending_state.0.lock().unwrap() = Some(repo.clone());
            }
            let _ = app_handle.emit("plugin://install-request", repo);
        } else {
            tracing::error!("Deep link plugin install missing 'url' or 'repo' query parameter");
        }
        return;
    }

    // audion://lastfm-callback?token=... or audion://lastfm/callback?token=...
    if url.host_str() == Some("lastfm-callback")
        || (url.host_str() == Some("lastfm") && url.path().trim_matches('/') == "callback")
    {
        let mut token_opt = None;
        for (key, value) in url.query_pairs() {
            if key == "token" {
                token_opt = Some(value.into_owned());
            }
        }
        if let Some(token) = token_opt {
            tracing::info!("Deep link: Last.fm auth token received");
            let _ = app_handle.emit("lastfm://auth-callback", token);
            #[cfg(desktop)]
            if let Some(window) = app_handle.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
        return;
    }

    // audion://play/<track_id> => emitted by jump list entries
    if url.host_str() == Some("play") {
        let track_id = url.path().trim_start_matches('/');
        tracing::info!("Deep link: play track id={}", track_id);
        // always stash it => covers the cold-start race
        // emit still fires for the already running case where the listener is live
        if let Some(pending_state) = app_handle.try_state::<PendingPlayTrack>() {
            *pending_state.0.lock().unwrap() = Some(track_id.to_string());
        }
        let _ = app_handle.emit("app://play-track", track_id.to_string());
        // focus the window so the user sees playback start (desktop only)
        #[cfg(desktop)]
        if let Some(window) = app_handle.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
        return;
    }

    // audion://auth/callback
    if url.host_str() != Some("auth") || url.path().trim_matches('/') != "callback" {
        tracing::info!(
            "Deep link is not an auth callback or plugin install, ignoring: {}",
            redact_deep_link_url(url.as_str())
        );
        return;
    }

    let mut access_token = None;
    let mut refresh_token = None;

    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "access_token" => access_token = Some(value.to_string()),
            "refresh_token" => refresh_token = Some(value.to_string()),
            _ => {}
        }
    }

    let (at, rt) = match (access_token, refresh_token) {
        (Some(a), Some(r)) => (a, r),
        _ => {
            tracing::error!("Deep link missing access_token or refresh_token");
            return;
        }
    };

    if crate::commands::sync::is_auth_logged_out() {
        tracing::warn!("Rejecting deep link: session was logged out");
        return;
    }
    if crate::commands::sync::is_token_consumed(&rt) {
        tracing::warn!("Rejecting deep link: token already consumed");
        return;
    }
    crate::commands::sync::mark_token_consumed(&rt);

    let db = app_handle.state::<Database>();
    let sync_state = app_handle.state::<sync::SyncState>();

    // Store tokens
    if let Err(e) = sync::auth::store_auth_tokens(&db, &at, &rt) {
        tracing::error!("Failed to store auth tokens: {}", e);
        return;
    }

    let _ = sync::auth::get_or_create_device_id(&db);
    sync::start_sse_listener(&sync_state, db.inner().clone());

    // Fetch profile and trigger sync in background using the managed SyncState
    let db_clone = db.inner().clone();
    let sync_state_clone = sync_state.inner().clone();
    let server_url_str = sync_state_clone.server_url.lock().unwrap().clone();
    let handle = app_handle.clone();
    let at_clone = at.clone();

    tauri::async_runtime::spawn(async move {
        // Fetch profile
        match sync::auth::fetch_and_store_profile(&db_clone, &server_url_str, &at_clone).await {
            Ok(state) => {
                tracing::info!("Profile fetched: {:?}", state.email);
                let _ = handle.emit("sync://auth-state-changed", &state);
            }
            Err(e) => {
                tracing::error!("Failed to fetch profile: {}", e);
            }
        }

        // Initial full sync
        match sync::perform_full_sync(&db_clone, &sync_state_clone).await {
            Ok(status) => {
                tracing::info!("Initial sync completed");
                let _ = handle.emit("sync://status-changed", &status);
            }
            Err(e) => {
                tracing::error!("Initial sync failed: {}", e);
                if let Ok(status) = sync::get_sync_status(&db_clone, &sync_state_clone) {
                    let _ = handle.emit("sync://status-changed", &status);
                }
            }
        }
    });
}

// =============================================================================
// LOGGING SETUP
// =============================================================================
// - Rotates daily (e.g. audion.2026-02-22.log)
// - Prunes logs older than LOG_RETAIN_DAYS on startup
// - Captures panics/crashes to the log before exit
// - Level: WARN for deps, INFO for audion (configurable via RUST_LOG env var)
// =============================================================================

const LOG_RETAIN_DAYS: u64 = 3;
const MAX_DAILY_LOG_BYTES: u64 = 50 * 1024 * 1024; // 50 MiB hard cap per daily log file

/// Hard-capped wrapper around the daily rolling file appender so a runaway
/// dependency or error loop can never fill the user's disk.
fn utc_day_number(time: std::time::SystemTime) -> u64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0)
}

struct CappedLogWriter<W> {
    inner: W,
    written: u64,
    limit: u64,
    current_day: u64,
    capped_notice_written: bool,
}

impl<W: std::io::Write> CappedLogWriter<W> {
    fn new(inner: W, initial_bytes: u64, limit: u64) -> Self {
        Self {
            inner,
            written: initial_bytes,
            limit,
            current_day: utc_day_number(std::time::SystemTime::now()),
            capped_notice_written: initial_bytes >= limit,
        }
    }
}

impl<W: std::io::Write> std::io::Write for CappedLogWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let today = utc_day_number(std::time::SystemTime::now());
        if today != self.current_day {
            self.current_day = today;
            self.written = 0;
            self.capped_notice_written = false;
        }
        if self.written >= self.limit {
            if !self.capped_notice_written {
                self.capped_notice_written = true;
                let _ = self.inner.write_all(
                    b"\n[audion] Daily log size cap reached (50 MiB); further log entries suppressed.\n",
                );
                let _ = self.inner.flush();
            }
            return Ok(buf.len());
        }
        let n = self.inner.write(buf)?;
        self.written = self.written.saturating_add(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn current_log_file_bytes(log_dir: &PathBuf) -> u64 {
    let today = utc_day_number(std::time::SystemTime::now());
    std::fs::read_dir(log_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("audion.log"))
        })
        .filter_map(|e| e.metadata().ok())
        .filter(|m| {
            m.modified()
                .map(utc_day_number)
                .is_ok_and(|d| d == today)
        })
        .map(|m| m.len())
        .max()
        .unwrap_or(0)
}

/// installs the shared file-backed tracing subscriber
/// used directly by desktop (early, before .setup(),
/// since dirs::data_local_dir already resolves a real writable path there) 
/// and by mobile's init_mobile_file_logging below 
/// (deferred until .setup(), since mobile needs tauri's own path resolver for a writable directory)
pub(crate) fn init_file_logging(log_dir: &PathBuf) {
    use tracing_appender::rolling;
    use tracing_subscriber::{fmt, EnvFilter};

    std::fs::create_dir_all(log_dir).ok();

    // Prune old logs before setting up the new appender
    prune_old_logs(log_dir, LOG_RETAIN_DAYS);

    let initial_bytes = current_log_file_bytes(log_dir);
    let file_appender = CappedLogWriter::new(
        rolling::daily(log_dir, "audion.log"),
        initial_bytes,
        MAX_DAILY_LOG_BYTES,
    );
    let (non_blocking, worker_guard) = tracing_appender::non_blocking(file_appender);

    // Leak the guard so it lives for the entire process lifetime.
    // This ensures the background writer thread is never dropped and logs are
    // always flushed, including during shutdown.
    Box::leak(Box::new(worker_guard));

    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn,audion=info,webview=info"));

    // try_init (not init/expect)
    // logging setup must never be able to crash the app
    let subscriber = fmt::Subscriber::builder()
        .with_writer(non_blocking)
        .with_env_filter(filter)
        .with_ansi(false) // No ANSI color codes in log files
        .with_target(true) // Show module path (e.g. audion::audio)
        .with_thread_ids(false) // Keep lines short; enable if debugging races
        .finish();

    if let Err(e) = tracing::subscriber::set_global_default(subscriber) {
        eprintln!("[audion] Failed to install file logging subscriber (another one is already active): {e}");
        return;
    }

    let _ = commands::logs::LOG_DIR.set(log_dir.clone());
}

#[cfg(not(mobile))]
fn init_logging(log_dir: &PathBuf) {
    init_file_logging(log_dir);
}

#[cfg(target_os = "android")]
fn init_logging(_log_dir: &PathBuf) {
    // a writable app-data dir isn't known yet
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Debug)
            .with_tag("audion"),
    );
}

#[cfg(target_os = "ios")]
fn init_logging(_log_dir: &PathBuf) {
    // iOS file logging initializes in .setup() once app_data_dir is known
}

/// second stage of Mobile logging:
/// called from .setup() once the real app-data directory is known
/// log:: calls from dependencies keep going to logcat via 'android_logger' on Android
/// (installed separately above)
/// this only adds our own tracing:: calls (and forwarded webview console output, see log_from_frontend) to a file
#[cfg(mobile)]
fn init_mobile_file_logging(log_dir: &PathBuf) {
    init_file_logging(log_dir);
}

/// Remove log files in `log_dir` that are older than `keep_days` days.
fn prune_old_logs(log_dir: &PathBuf, keep_days: u64) {
    let cutoff = std::time::SystemTime::now()
        .checked_sub(std::time::Duration::from_secs(keep_days * 86_400))
        .unwrap();

    let Ok(entries) = std::fs::read_dir(log_dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        // Only touch files that match the rolling appender naming pattern
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !name.starts_with("audion.log") {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if meta.modified().map_or(false, |m| m < cutoff) {
                let _ = std::fs::remove_file(&path);
                // Can't use tracing here yet (not initialized), so silently skip
            }
        }
    }
}

/// Install a panic hook that writes crash info to the tracing log before exit.
fn init_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "unknown location".into());

        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .unwrap_or_else(|| {
                info.payload()
                    .downcast_ref::<String>()
                    .map(|s| s.as_str())
                    .unwrap_or("(non-string panic payload)")
            });

        tracing::error!(
            location = %location,
            payload = %payload,
            "PANIC â€” application crashed"
        );

        // Give the non-blocking writer time to flush before the process dies.
        std::thread::sleep(std::time::Duration::from_millis(300));
    }));
}

// =============================================================================
// TRAY COMMANDS
// called from player.ts to keep tray menu items in sync with playback state
// =============================================================================

/// update the play/pause menu item label and the now-playing title/artist lines
/// called from player.ts at the same sites that call smtc_set_playback and smtc_set_metadata
#[tauri::command]
#[cfg(desktop)]
fn tray_update_playback(
    app: tauri::AppHandle,
    is_playing: bool,
    title: Option<String>,
    artist: Option<String>,
) {
    let state = app.state::<TrayState>();
    let label = if is_playing { "â¸  Pause" } else { "â–¶  Play" };
    if let Err(e) = state.play_pause.set_text(label) {
        tracing::warn!("[Tray] Failed to update play/pause label: {}", e);
    }
    if let Some(t) = title {
        let _ = state.now_playing_title.set_text(if t.is_empty() { "â€”".into() } else { t });
    }
    if let Some(a) = artist {
        let _ = state.now_playing_artist.set_text(if a.is_empty() { "â€”".into() } else { a.clone() });
        if let Ok(mut guard) = state.current_artist.lock() {
            *guard = a;
        }
    }
}

/// update the shuffle and repeat menu items
/// called from player.ts via store subscriptions on shuffle / repeat
#[tauri::command]
#[cfg(desktop)]
fn tray_update_toggles(
    app: tauri::AppHandle,
    shuffle: bool,
    // none | one | all
    repeat: String,
) {
    let state = app.state::<TrayState>();
    if let Err(e) = state.shuffle.set_checked(shuffle) {
        tracing::warn!("[Tray] Failed to update shuffle checkmark: {}", e);
    }
    let repeat_label = match repeat.as_str() {
        "all" => "ðŸ”  Repeat: All",
        "one" => "ðŸ”  Repeat: One",
        _     => "ðŸ”  Repeat: Off",
    };
    if let Err(e) = state.repeat.set_text(repeat_label) {
        tracing::warn!("[Tray] Failed to update repeat label: {}", e);
    }
}

#[cfg(mobile)]
#[tauri::command]
fn smtc_set_metadata(
    title: String,
    artist: Option<String>,
    album: Option<String>,
    duration_secs: Option<f64>,
    cover_url: Option<String>,
    _direction: Option<String>,
) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    integrations::ios_audio::set_metadata(
        &title,
        artist.as_deref(),
        album.as_deref(),
        duration_secs,
        cover_url.as_deref(),
    );
    #[cfg(not(target_os = "ios"))]
    let _ = (title, artist, album, duration_secs, cover_url);
    Ok(())
}

#[cfg(mobile)]
#[tauri::command]
fn smtc_set_playback(
    status: String,
    position_secs: Option<f64>,
    _seek_direction: Option<String>,
    _shuffle: Option<bool>,
    _repeat_mode: Option<String>,
) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    integrations::ios_audio::set_playback(&status, position_secs);
    #[cfg(not(target_os = "ios"))]
    let _ = (status, position_secs);
    Ok(())
}

#[cfg(mobile)]
#[tauri::command]
fn smtc_set_volume(_level: f64) -> Result<(), String> {
    Ok(())
}

#[cfg(mobile)]
#[derive(serde::Serialize)]
struct IosStreamStateDto {
    position: f64,
    duration: f64,
    playing: bool,
}

#[cfg(mobile)]
#[tauri::command]
fn ios_audio_play_url(url: String, volume: f64, start_secs: f64) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        return integrations::ios_audio::avplayer_play(&url, volume, start_secs);
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (url, volume, start_secs);
        Err("ios_audio_play_url is only supported on iOS".to_string())
    }
}

#[cfg(mobile)]
#[tauri::command]
fn ios_audio_preload_next(
    track_id: i64,
    url: String,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    duration_secs: Option<f64>,
    cover_url: Option<String>,
) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        return integrations::ios_audio::avplayer_set_next(
            track_id,
            &url,
            title.as_deref(),
            artist.as_deref(),
            album.as_deref(),
            duration_secs,
            cover_url.as_deref(),
        );
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (track_id, url, title, artist, album, duration_secs, cover_url);
        Ok(())
    }
}

#[cfg(mobile)]
#[tauri::command]
fn ios_audio_clear_next() -> Result<(), String> {
    #[cfg(target_os = "ios")]
    integrations::ios_audio::avplayer_clear_next();
    Ok(())
}

#[cfg(mobile)]
#[tauri::command]
fn ios_audio_pause() -> Result<(), String> {
    #[cfg(target_os = "ios")]
    integrations::ios_audio::avplayer_pause();
    Ok(())
}

#[cfg(mobile)]
#[tauri::command]
fn ios_audio_resume() -> Result<(), String> {
    #[cfg(target_os = "ios")]
    integrations::ios_audio::avplayer_resume();
    Ok(())
}

#[cfg(mobile)]
#[tauri::command]
fn ios_audio_stop() -> Result<(), String> {
    #[cfg(target_os = "ios")]
    integrations::ios_audio::avplayer_stop();
    Ok(())
}

#[cfg(mobile)]
#[tauri::command]
fn ios_audio_seek(secs: f64) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    integrations::ios_audio::avplayer_seek(secs);
    #[cfg(not(target_os = "ios"))]
    let _ = secs;
    Ok(())
}

#[cfg(mobile)]
#[tauri::command]
fn ios_audio_set_volume(volume: f64) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    integrations::ios_audio::avplayer_set_volume(volume);
    #[cfg(not(target_os = "ios"))]
    let _ = volume;
    Ok(())
}

#[cfg(mobile)]
#[tauri::command]
async fn ios_pick_folder() -> Result<Option<String>, String> {
    #[cfg(target_os = "ios")]
    {
        return integrations::ios_folder::pick_folder().await;
    }
    #[cfg(not(target_os = "ios"))]
    {
        Err("ios_pick_folder is only supported on iOS".to_string())
    }
}

#[cfg(mobile)]
#[tauri::command]
fn ios_audio_get_state() -> IosStreamStateDto {
    #[cfg(target_os = "ios")]
    {
        let st = integrations::ios_audio::avplayer_get_state();
        return IosStreamStateDto {
            position: st.position,
            duration: st.duration,
            playing: st.playing,
        };
    }
    #[cfg(not(target_os = "ios"))]
    IosStreamStateDto {
        position: 0.0,
        duration: 0.0,
        playing: false,
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // ------------------------------------------------------------------
    // Resolve the log directory before Tauri starts so we can log early
    // failures. Use the platform app-data dir when available, otherwise
    // fall back to the current directory.
    // ------------------------------------------------------------------
    let log_dir = dirs::data_local_dir()
        .map(|d| d.join("audion").join("logs"))
        .unwrap_or_else(|| PathBuf::from("logs"));

    init_logging(&log_dir);
    init_panic_hook();

    tracing::info!("Audion starting up");

    // Linux-specific runtime environment setup before GTK/WebKit/Mesa initializes
    #[cfg(all(desktop, target_os = "linux"))]
    integrations::linux::setup_environment();

    // Initialize security audit logging
    security::init_logger();

    let mut builder = tauri::Builder::default();

    // ==========================================================================
    // PLUGIN REGISTRATION ORDER MATTERS!
    // Single-instance MUST be first (Tauri requirement), then deep-link.
    // ==========================================================================

    // 1. Single-instance plugin (MUST be first): routes deep links to existing
    //    window on Windows/Linux instead of spawning a new process.
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let redacted_argv: Vec<String> = argv
                .iter()
                .map(|arg| {
                    if arg.starts_with("audion://") {
                        redact_deep_link_url(arg)
                    } else {
                        arg.clone()
                    }
                })
                .collect();
            tracing::info!(
                "Single instance: another instance launched with args: {:?}",
                redacted_argv
            );

            // On Windows/Linux, deep links arrive as command-line arguments
            for arg in argv.iter().skip(1) {
                if arg.starts_with("audion://") {
                    handle_deep_link_url(app, arg);
                } else if is_associated_audio_file(arg) {
                    handle_open_file(app, arg);
                } else {
                    integrations::cli::handle(app, arg);
                }
            }

            // Focus the existing window
            if let Some(window) = app.get_webview_window("main") {
                // the window may be hidden (minimized-to-tray via window.hide())
                window.show().ok();
                window.unminimize().ok();
                window.set_focus().ok();
            }
        }));
    }

    // 2. Deep-link plugin (must come after single-instance)
    builder = builder.plugin(tauri_plugin_deep_link::init());

    // 3. All other plugins
    builder = builder
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init());

    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_window_state::Builder::default().build());
    }

    // Global shortcuts are desktop-only (not available on Android/iOS)
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_global_shortcut::Builder::new().build());
    }

    // autostart (launch on startup) is desktop-only
    // not enabled by default
    // driven entirely by the settings toggle via get/set_autostart_enabled
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ));
    }

    // Updater is desktop-only (not available on Android/iOS)
    #[cfg(desktop)]
    {
        builder = builder
            .plugin(tauri_plugin_updater::Builder::new().build())
            .plugin(tauri_plugin_process::init());
    }


    builder
        .setup(|app| {
            // set AppUserModelID before any UI or jump list manipulation
            #[cfg(target_os = "windows")]
            {
                use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
                use windows::core::HSTRING;
                if let Err(e) = unsafe {
                    SetCurrentProcessExplicitAppUserModelID(&HSTRING::from("com.audionplayer.audion"))
                } {
                    tracing::warn!("[App] SetCurrentProcessExplicitAppUserModelID failed: {:?}", e);
                }
            }

            // "Play with Audion" right click context menu entry - idempotent
            #[cfg(desktop)]
            {
                integrations::context_menu::register_context_menu(ASSOCIATED_AUDIO_EXTENSIONS);
            }

            // Get app data directory and create database
            let app_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| PathBuf::from("."));

            tracing::info!(path = %app_dir.display(), "App data directory resolved");

            // Ensure directory exists
            if let Err(e) = std::fs::create_dir_all(&app_dir) {
                tracing::error!(error = %e, "Failed to create app data directory");
            }

            // Migrate legacy data from com.audion.app if needed
            #[cfg(desktop)]
            {
                let db_path = app_dir.join("rlist.db");
                if !db_path.exists() {
                    let app_dir_str = app_dir.to_string_lossy();
                    let legacy_candidate = if app_dir_str.contains("com.audionplayer.audion") {
                        Some(PathBuf::from(app_dir_str.replace("com.audionplayer.audion", "com.audion.app")))
                    } else {
                        #[cfg(target_os = "windows")]
                        {
                            std::env::var("APPDATA").ok().map(|p| PathBuf::from(p).join("com.audion.app"))
                        }
                        #[cfg(target_os = "macos")]
                        {
                            dirs::data_dir().map(|p| p.join("com.audion.app"))
                        }
                        #[cfg(target_os = "linux")]
                        {
                            dirs::data_dir().map(|p| p.join("com.audion.app"))
                        }
                        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
                        {
                            None
                        }
                    };

                    if let Some(legacy_dir) = legacy_candidate {
                        let legacy_db = legacy_dir.join("rlist.db");
                        if legacy_db.exists() {
                            tracing::info!(from = %legacy_dir.display(), to = %app_dir.display(), "Migrating legacy app data from com.audion.app");
                            for f in &["rlist.db", "rlist.db-wal", "rlist.db-shm", "app_settings.json"] {
                                let src = legacy_dir.join(f);
                                let dst = app_dir.join(f);
                                if src.exists() && !dst.exists() {
                                    let _ = std::fs::copy(&src, &dst);
                                }
                            }
                        }
                    }
                }
            }

            // Initialize cover storage app data directory (cross-platform)
            scanner::cover_storage::init_app_data_dir(app_dir.clone());
            tracing::info!("Cover storage initialized");

            // now that a real, writable app-data dir is known, give android its own log file too 
            // (see init_mobile_file_logging)
            #[cfg(mobile)]
            {
                let mobile_log_dir = app_dir.join("logs");
                init_mobile_file_logging(&mobile_log_dir);
                tracing::info!(path = %mobile_log_dir.display(), "Mobile file logging initialized");
            }

            // into the process wide caches used by scanner::artist_parser and
            // load persisted artist split delimiter rules and album artist mode
            // db::artists before opening the database - init_schema
            // called from Database::new below
            // runs the one time track_artists/album_artists backfill immediately
            // so the caches must already reflect the user's saved settings
            {
                let app_settings = commands::app_settings::load_app_settings(app.handle());
                crate::scanner::artist_parser::set_active_delimiters(
                    app_settings.artist_split_rules.delimiters,
                );
                crate::db::artists::set_active_album_artist_mode(
                    app_settings.album_artist_mode,
                );
            }

            // Initialize database =>
            // on android, auto/aaos may have already cold started this via jni before MainActivity/this setup hook ever ran
            // (see android_auto::jni_bridge::init_database_cold_start)
            // so reuse that connection
            #[cfg(target_os = "android")]
            let existing_database = android_auto::jni_bridge::get_database();
            #[cfg(not(target_os = "android"))]
            let existing_database: Option<Database> = None;

            let database = if let Some(db) = existing_database {
                tracing::info!("Reusing database initialized during android cold start");
                db
            } else {
                let db = Database::new(&app_dir).map_err(|e| {
                    tracing::error!(error = %e, "Failed to initialize database");
                    e
                })?;
                #[cfg(target_os = "android")]
                android_auto::jni_bridge::set_database(db.clone());
                db
            };
            tracing::info!("Database initialized");

            app.manage(database.clone());
            {
                // startup reconciliation (potentially slow I/O)
                // is handed to a blocking-safe background task instead
                // so that .setup closure returns immediately and window launches.
                let app_handle = app.handle().clone();
                let db_for_init = database.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    scanner::reconcile::run(&app_handle, &db_for_init);
                    tracing::info!("Startup library reconciliation complete");

                    let watcher_state = scanner::watcher::start(&app_handle, &db_for_init);
                    app_handle.manage(watcher_state);
                    tracing::info!("Library watcher started");
                });
            }
            app.manage(commands::listenbrainz::ListenBrainzState::new());
            app.manage(transfer::TransferManager::new());
            {
                let subsonic_state = commands::subsonic::SubsonicState::new();
                let app_handle = app.handle().clone();
                let config = tauri::async_runtime::block_on(
                    commands::subsonic::load_config_from_disk(&app_handle)
                );
                *subsonic_state.config.lock().unwrap() = config;
                app.manage(subsonic_state);
            }
            #[cfg(desktop)]
            app.manage(integrations::window::CloseConfirmed::default());

            // OTA install-on-close gate => starts un-armed; see ota_set_close_intercept
            #[cfg(desktop)]
            app.manage(OtaExitGate {
                intercept: AtomicBool::new(false),
                notified: AtomicBool::new(false),
                confirmed: AtomicBool::new(false),
            });

            app.manage(PendingPluginInstall(std::sync::Mutex::new(None)));
            app.manage(PendingPlayTrack(std::sync::Mutex::new(None)));
            app.manage(PendingOpenFile(std::sync::Mutex::new(None)));
            #[cfg(desktop)]
            app.manage(integrations::cli::PendingCliAction(std::sync::Mutex::new(None)));

            // Initialize Discord RPC state (desktop only)
            #[cfg(desktop)]
            app.manage(integrations::discord::DiscordState(std::sync::Mutex::new(None)));

            // =============================================================================
            // NATIVE AUDIO BACKEND INITIALIZATION (Non-blocking, thread-safe)
            // =============================================================================
            // Register state immediately (empty) so commands are available.
            // The actual audio engine is only initialized lazily on a dedicated thread
            // when the first command is received. No mutexes or blocking on the UI thread.
            // =============================================================================
            {
                tracing::info!("Registering native audio backend state (lazy init)");
                // on android, auto/aaos may have already cold started both actor threads via jni
                // before MainActivity/this setup hook ran
                // (see android_auto::jni_bridge::get_playback_and_player) =>
                // reuse them so when the phone app
                // is opened (mid-playback) doesn't get its audio engine torn down and rebuilt
                #[cfg(target_os = "android")]
                let existing_engine = android_auto::jni_bridge::get_playback_and_player();
                #[cfg(not(target_os = "android"))]
                let existing_engine: Option<(audio::PlaybackStateSync, audio::PlayerStateSync)> = None;

                let (playback_state, player_state) = if let Some((pb, pl)) = existing_engine {
                    tracing::info!("Reusing audio engine initialized during android cold start");
                    (pb, pl)
                } else {
                    // player.rs needs to observe the same TrackAdvanced/TrackFinished events the
                    // frontend gets over audio://event
                    // without owning the audio thread itself
                    let (player_event_tx, player_event_rx) = crossbeam::channel::unbounded::<audio::AudioEvent>();
                    let pb = audio::PlaybackStateSync::new(player_event_tx);
                    let pl = audio::PlayerStateSync::new(player_event_rx, pb.clone());
                    #[cfg(target_os = "android")]
                    android_auto::jni_bridge::set_playback_and_player(pb.clone(), pl.clone());
                    (pb, pl)
                };

                app.manage(playback_state);
                app.manage(player_state);
            }

            // this just lets them start
            // emitting audio://event / player://event to the webview from
            // this point on
            audio::event_bridge::set_app_handle(app.handle().clone());

            // SMTC / OS media controls init (desktop only)
            // =============================================================================
            // driven entirely by player.ts over invoke/listen, regardless
            // of whether native or html5 playback is active
            // needs the main window's HWND
            // on windows, so state is registered now but init (which grabs the handle)
            // runs later in setup(), after the window is confirmed to exist
            // =============================================================================
            #[cfg(desktop)]
            {
                tracing::info!("Registering SMTC state");
                app.manage(integrations::smtc::SmtcState::uninitialized());
            }
            if let Ok(base_tmp_dir) = app.path().app_cache_dir().or_else(|_| app.path().app_data_dir()) {
                audio::stream_source::set_stream_temp_dir(base_tmp_dir.join("stream_tmp"));
            }

            #[cfg(target_os = "ios")]
            {
                integrations::ios_audio::init(app.handle().clone());
                integrations::ios_folder::init();
            }

            // =============================================================================
            // SYNC STATE INITIALIZATION
            // =============================================================================
            {
                tracing::info!("Registering sync state");
                let sync_state = sync::SyncState::new_with_handle(app.handle().clone(), database.clone());
                
                let should_start_sse = {
                    let conn = database.conn.lock().unwrap();
                    let server_url = crate::db::queries::get_sync_meta(&conn, "server_url").unwrap_or(None);
                    let access_token = crate::db::queries::get_sync_meta(&conn, "access_token").unwrap_or(None);

                    match (server_url, access_token) {
                        (Some(url), Some(_token))
                            if url.trim_end_matches('/') != sync::DEFAULT_SERVER_URL.trim_end_matches('/') =>
                        {
                            *sync_state.server_url.lock().unwrap() = url;
                            *sync_state.provider_mode.lock().unwrap() = crate::sync::provider::ProviderMode::Server;
                            sync_state.is_connected.store(true, std::sync::atomic::Ordering::SeqCst);
                            true
                        }
                        (_, Some(_token)) => {
                            // Audion Cloud OAuth session: stay in Local provider mode so Account UI
                            // shows the cloud account instead of Self-Hosted Server, while still
                            // running the SSE listener for instant cloud delta sync.
                            true
                        }
                        _ => false,
                    }
                };

                if should_start_sse {
                    tracing::info!("Found stored sync credentials. Starting SSE listener.");
                    sync::start_sse_listener(&sync_state, database.clone());
                }

                app.manage(sync_state);
            }

            // =============================================================================
            // DEEP LINK HANDLER (audion:// OAuth callback)
            // =============================================================================
            // On macOS, deep links arrive via the deep-link://new-url event.
            // On Windows/Linux, they arrive via single-instance argv (handled above).
            // =============================================================================
            {
                let app_handle = app.handle().clone();
                app.listen("deep-link://new-url", move |event: tauri::Event| {
                    let payload_str = event.payload();
                    if let Ok(urls) = serde_json::from_str::<Vec<String>>(payload_str) {
                        let redacted: Vec<String> =
                            urls.iter().map(|u| redact_deep_link_url(u)).collect();
                        tracing::info!("Deep link event received: {:?}", redacted);
                        for url_str in &urls {
                            if url_str.starts_with("audion://") {
                                handle_deep_link_url(&app_handle, url_str);
                            }
                        }
                    } else {
                        tracing::info!("Deep link event received (unparsed payload)");
                    }
                });
            }

            // Also check if the app was started with a deep link (cold start)
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                if let Ok(Some(urls)) = app.deep_link().get_current() {
                    let redacted: Vec<String> = urls
                        .iter()
                        .map(|u| redact_deep_link_url(u.as_str()))
                        .collect();
                    tracing::info!("App started with deep link: {:?}", redacted);
                    for url in &urls {
                        let url_str = url.to_string();
                        if url_str.starts_with("audion://") {
                            handle_deep_link_url(app.handle(), &url_str);
                        }
                    }
                }
            }

            // =============================================================================
            // FILE ASSOCIATION + CLI PLAYBACK FLAGS - COLD START (windows/linux)
            // =============================================================================
            // double clicking an associated file (or "Open with Audion") launches the
            // process with the file path as a plain CLI argument on these platforms
            // deep-link plugin only recognizes registered URL schemes, not bare paths
            // if second instance was launched instead, this is handled by the
            // single-instance callback above
            //
            // playback flags (--play/--next/etc, e.g. from .desktop file quick actions)
            // are also handled here
            // PendingCliAction stashes them for the frontend
            // which applies them after persisted queue state is restored
            //=============================================================================
            #[cfg(any(windows, target_os = "linux"))]
            {
                for arg in std::env::args().skip(1) {
                    if is_associated_audio_file(&arg) {
                        handle_open_file(app.handle(), &arg);
                        break;
                    }
                    integrations::cli::handle(app.handle(), &arg);
                }
            }

            // Register deep-link schemes at runtime (required on Windows/Linux for dev builds)
            #[cfg(any(windows, target_os = "linux"))]
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                if let Err(e) = app.deep_link().register_all() {
                    tracing::warn!("Failed to register deep link schemes: {}", e);
                }
            }

            // Handle window start mode (desktop only)
            #[cfg(desktop)]
            {
                let window_config = integrations::window::load_window_config(app.handle());
                if let Some(window) = app.get_webview_window("main") {
                    // PiP leftovers: closing the app while the mini player was active makes
                    // tauri-plugin-window-state persist the island frame (as small as 396x56).
                    // On the next launch that restores a sliver-sized window rendering the
                    // normal layout. Reset to a usable size when the restored frame is smaller
                    // than the normal window minimum.
                    if let Ok(size) = window.inner_size() {
                        let scale = window.scale_factor().unwrap_or(1.0);
                        let logical_w = size.width as f64 / scale;
                        let logical_h = size.height as f64 / scale;
                        if logical_w < 320.0 || logical_h < 200.0 {
                            tracing::warn!(
                                width = logical_w,
                                height = logical_h,
                                "Restored window matches PiP island size; resetting to default window size"
                            );
                            window
                                .set_min_size(Some(tauri::LogicalSize::new(320.0, 480.0)))
                                .ok();
                            window
                                .set_size(tauri::LogicalSize::new(1280.0, 800.0))
                                .ok();
                            window.center().ok();
                        }
                    }

                    // On Linux, only force software rendering if a VM, container, or safe mode is detected.
                    // Physical hardware with a working GPU keeps hardware acceleration enabled.
                    #[cfg(target_os = "linux")]
                    {
                        if integrations::linux::should_use_software_rendering() {
                            use webkit2gtk::SettingsExt;
                            match window.with_webview(|wv| {
                                if let Some(settings) = webkit2gtk::WebViewExt::settings(&wv.inner()) {
                                    settings.set_hardware_acceleration_policy(
                                        webkit2gtk::HardwareAccelerationPolicy::Never,
                                    );
                                    tracing::info!("WebKit hardware acceleration disabled (software rendering forced for VM/safe-mode)");
                                } else {
                                    tracing::warn!("WebKit settings unavailable â€” hardware acceleration NOT disabled");
                                }
                            }) {
                                Ok(()) => {}
                                Err(e) => tracing::warn!("with_webview failed: {:?}", e),
                            }
                        } else {
                            tracing::info!("WebKit hardware acceleration enabled (GPU acceleration active)");
                        }

                        // On X11, frameless windows (decorations=false) sometimes get an
                        // RGBA visual from the compositor, causing WebKit Cairo to render
                        // with alpha=0 â†’ blank screen. Fix: force depth-24 system visual.
                        // wry calls show_all() before setup(), so the window is always
                        // realized here. We must hideâ†’unrealizeâ†’set_visualâ†’realizeâ†’show.
                        // The WebView widget survives because wry re-connects it after realize.
                        // ponytail: set_visual must only run before GTK window is realized.
                        // Calling unrealize() on an already-realized window with an active WebKitWebView
                        // breaks WebKit's GdkWindow/IPC surface and causes WebProcess crash.
                        {
                            use gtk::prelude::WidgetExt;
                            match window.gtk_window() {
                                Err(e) => tracing::warn!("GTK visual fix: gtk_window() failed: {:?}", e),
                                Ok(gtk_win) => {
                                    if !gtk_win.is_realized() {
                                        if let Some(screen) = gtk::prelude::WidgetExt::screen(&gtk_win) {
                                            if let Some(visual) = screen.system_visual() {
                                                gtk_win.set_visual(Some(&visual));
                                                tracing::info!("GTK window: system visual set");
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    match window_config.start_mode {
                        integrations::window::WindowStartMode::Maximized => {
                            tracing::info!("Window start mode: Maximized");
                            window.maximize().ok();
                        }
                        integrations::window::WindowStartMode::Minimized => {
                            tracing::info!("Window start mode: Minimized");
                            window.minimize().ok();
                        }
                        integrations::window::WindowStartMode::Normal => {
                            tracing::info!("Window start mode: Normal");
                        }
                    }

                    // Focus Fix: Ensure the window is focused after creation and setup.
                    // This is especially critical on macOS with custom titlebars to ensure the window becomes "key".
                    let w = window.clone();
                    window.set_focus().ok();
                    window.run_on_main_thread(move || {
                        w.eval(
                            "
                            document.addEventListener('mousedown', () => {
                                if (window.__TAURI__ && window.__TAURI__.window) {
                                    window.__TAURI__.window.getCurrentWindow().setFocus().catch(() => {});
                                }
                            }, { once: true });
                        ",
                        )
                        .ok();
                    })
                    .ok();
                } else {
                    tracing::warn!("Main webview window not found during setup");
                }

                // SMTC init needs a real HWND on windows, so this runs only after
                // the main window block above has confirmed the window exists
                if let Err(e) = integrations::smtc::init(app.handle().clone()) {
                    tracing::warn!("SMTC initialization failed (non-fatal): {}", e);
                }
            }

            // =============================================================================
            // SYSTEM TRAY SETUP (desktop only)
            // =============================================================================
            // menu layout:
            //   [icon] Now Playing             <= focuses window on click
            //   <title>                        <= focuses window on click
            //   <artist>                       <= focuses window + navigates to artist
            //   __________________________________
            //   â® Previous
            //   â¸ Play / Pause
            //   â­ Next
            //   ____________________________________
            //   ðŸ”€ Shuffle
            //   ðŸ” Repeat: Off / All / One
            //   ____________________________________
            //   Quit
            // =============================================================================
            #[cfg(desktop)]
            {
                let icon_img = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png")).unwrap();

                // static header (clicking focuses the window, reuses show handler) =================================
                let header_i = IconMenuItem::with_id(
                    app, "show", "Now Playing", true,
                    Some(icon_img.clone()), None::<&str>,
                )?;

                // track info (dynamic) =====================================
                let title_i  = MenuItem::with_id(app, "now_playing_title",  "â€”", true, None::<&str>)?;
                let artist_i = MenuItem::with_id(app, "now_playing_artist", "â€”", true, None::<&str>)?;

                let sep1 = PredefinedMenuItem::separator(app)?;

                // transport =================================
                let prev_i  = MenuItem::with_id(app, "previous",  "â®  Previous", true, None::<&str>)?;
                let pp_i    = MenuItem::with_id(app, "play_pause", "â¸  Pause",    true, None::<&str>)?;
                let next_i  = MenuItem::with_id(app, "next",       "â­  Next",     true, None::<&str>)?;

                let sep2 = PredefinedMenuItem::separator(app)?;

                // toggles ==========================
                let shuffle_i = CheckMenuItem::with_id(app, "shuffle", "ðŸ”€  Shuffle", true, false, None::<&str>)?;
                let repeat_i  = MenuItem::with_id(app, "repeat", "ðŸ”  Repeat: Off", true, None::<&str>)?;

                let sep3 = PredefinedMenuItem::separator(app)?;

                let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

                let menu = Menu::with_items(app, &[
                    &header_i,
                    &title_i,
                    &artist_i,
                    &sep1,
                    &prev_i,
                    &pp_i,
                    &next_i,
                    &sep2,
                    &shuffle_i,
                    &repeat_i,
                    &sep3,
                    &quit_i,
                ])?;

                let tray = TrayIconBuilder::new()
                    .icon(icon_img)
                    .tooltip("Audion")
                    .menu(&menu)
                    .on_menu_event(|app, event| {
                        match event.id.as_ref() {
                            // Now Playing header => focus window
                            "show" => {
                                if let Some(window) = app.get_webview_window("main") {
                                    window.show().ok();
                                    window.unminimize().ok();
                                    window.set_focus().ok();
                                }
                            }
                            // track title => focus window and togglefullscreen
                            "now_playing_title" => {
                                if let Some(window) = app.get_webview_window("main") {
                                    window.show().ok();
                                    window.unminimize().ok();
                                    window.set_focus().ok();
                                }
                                let _ = app.emit("tray://open-fullscreen", ());
                            }
                            // artist name => focus window + navigate to artist
                            "now_playing_artist" => {
                                if let Some(window) = app.get_webview_window("main") {
                                    window.show().ok();
                                    window.unminimize().ok();
                                    window.set_focus().ok();
                                }
                                let artist = app
                                    .state::<TrayState>()
                                    .current_artist
                                    .lock()
                                    .map(|g| g.clone())
                                    .unwrap_or_default();
                                if !artist.is_empty() {
                                    let _ = app.emit("tray://go-to-artist", artist);
                                }
                            }
                            // transport => reuse smtc://event
                            "previous" => {
                                let _ = app.emit("smtc://event", serde_json::json!({ "type": "Previous" }));
                            }
                            "play_pause" => {
                                let _ = app.emit("smtc://event", serde_json::json!({ "type": "Toggle" }));
                            }
                            "next" => {
                                let _ = app.emit("smtc://event", serde_json::json!({ "type": "Next" }));
                            }
                            "shuffle" => {
                                let _ = app.emit("tray://toggle-shuffle", ());
                            }
                            "repeat" => {
                                let _ = app.emit("tray://toggle-repeat", ());
                            }
                            "quit" => {
                                app.exit(0);
                            }
                            _ => {}
                        }
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let tauri::tray::TrayIconEvent::Click {
                            button: MouseButton::Left, ..
                        } = event {
                            let app = tray.app_handle();
                            if let Some(window) = app.get_webview_window("main") {
                                window.show().ok();
                                window.unminimize().ok();
                                window.set_focus().ok();
                            }
                        }
                    })
                    .show_menu_on_left_click(false)
                    .build(app)?;

                app.manage(TrayState {
                    _tray: tray,
                    now_playing_title: title_i,
                    now_playing_artist: artist_i,
                    play_pause: pp_i,
                    shuffle: shuffle_i,
                    repeat: repeat_i,
                    current_artist: std::sync::Mutex::new(String::new()),
                });

                tracing::info!("System tray initialized");
            }

            tracing::info!("App setup complete");
            Ok(())
        })
        .invoke_handler({
            // =============================================================================
            // DESKTOP WITH NATIVE AUDIO: All commands + native audio backend
            // =============================================================================
            // This block is used on Linux (always) or when native-audio feature is enabled.
            // =============================================================================
            #[cfg(desktop)]
            {
                tauri::generate_handler![
                    // Library commands
                    commands::scan_music,
                    commands::add_folder,
                    commands::set_single_music_folder,
                    commands::rescan_music,
                    commands::scan_folder,
                    commands::get_default_music_dirs,
                    commands::get_music_folders,
                    commands::get_folder_children,
                    commands::get_folder_tracks_recursive,
                    commands::get_artist_split_rules,
                    commands::set_artist_split_rules,
                    commands::get_album_artist_mode,
                    commands::set_album_artist_mode,
                    commands::resplit_all_artists,
                    commands::get_library,
                    commands::get_library_summary,
                    commands::get_tracks_paginated,
                    commands::get_albums_paginated,
                    commands::search_library,
                    commands::get_tracks_by_album,
                    commands::get_tracks_by_artist,
                    commands::get_album,
                    commands::get_albums_by_artist,
                    commands::get_track_by_id,
                    commands::add_external_track,
                    commands::open_or_import_track_by_path,
                    commands::import_audio_file,
                    commands::begin_folder_import,
                    commands::delete_track,
                    commands::delete_album,
                    commands::remove_folder,
                    commands::reset_database,
                    commands::sync_cover_paths_from_files,
                    // Cover Management commands
                    commands::covers::migrate_covers_to_files,
                    commands::covers::get_track_cover_path,
                    commands::covers::get_batch_cover_paths,
                    commands::covers::get_cover_thumbnails_batch,
                    commands::covers::get_album_art_path,
                    commands::covers::get_cover_as_asset_url,
                    commands::covers::preload_covers,
                    commands::covers::cleanup_orphaned_cover_files,
                    commands::covers::clear_base64_covers,
                    commands::covers::merge_duplicate_covers,
                    commands::covers::extract_palette,
                    commands::covers::extract_palette_from_path,
                    // Playlist commands
                    commands::create_playlist,
                    commands::get_playlists,
                    commands::get_playlist_tracks,
                    commands::get_playlist_track_counts,
                    commands::add_track_to_playlist,
                    commands::remove_track_from_playlist,
                    commands::delete_playlist,
                    commands::rename_playlist,
                    commands::update_playlist_cover,
                    commands::reorder_playlist_tracks,
                    commands::export_playlist_zip,
                    commands::get_export_temp_path,
                    commands::get_log_file_path,
                    commands::export_log_file,
                    commands::log_from_frontend,
                    commands::read_recent_logs,
                    commands::clear_log_file,
                    // Activity commands (liked tracks + play history)
                    commands::like_track,
                    commands::unlike_track,
                    commands::is_track_liked,
                    commands::get_liked_track_ids,
                    commands::get_liked_tracks,
                    commands::export_liked_songs_zip,
                    commands::record_play,
                    commands::get_top_tracks,
                    commands::get_top_albums,
                    commands::get_recently_played,
                    commands::get_continue_listening,
                    commands::get_recently_added_albums,
                    commands::get_top_artists,
                    commands::get_stats_summary,
                    commands::get_listening_insights,
                    commands::get_track_affinity,
                    commands::get_smart_playlist_signals,
                    commands::list_smart_playlists,
                    commands::upsert_smart_playlist,
                    commands::delete_smart_playlist,
                    // Audio Analysis, Track Radio & Offline Mixes
                    commands::get_audio_analysis_stats,
                    commands::scan_audio_analysis,
                    commands::cancel_audio_analysis_scan,
                    commands::analyze_single_track,
                    commands::generate_track_radio,
                    commands::get_sonic_similarity_scores,
                    commands::get_offline_daily_mixes,
                    // Lyrics commands
                    commands::save_source_lyrics_file,
                    commands::load_source_lyrics_file,
                    commands::delete_source_lyrics_file,
                    commands::save_user_lyrics_file,
                    commands::load_user_lyrics_file,
                    commands::delete_user_lyrics_file,
                    commands::delete_lyrics_by_token,
                    commands::get_lyrics,
                    commands::get_current_lyric,
                    commands::get_embedded_lyrics,
                    commands::get_cached_sources,
                    commands::read_lyrics_file,
                    commands::parse_apple_lyrics_json_cmd,
                    commands::parse_genius_lyrics_json_cmd,
                    commands::romanize_lyrics_cmd,
                    // Metadata commands
                    commands::download_and_save_audio,
                    commands::update_track_after_download,
                    commands::update_local_src,
                    commands::update_track_cover_url,
                    commands::update_track_metadata,
                    commands::set_track_rating,
                    commands::reextract_track_metadata,
                    commands::refresh_library_metadata,
                    commands::clear_fetched_covers,
                    commands::update_track_duration,
                    commands::update_track_audio_info,
                    // Plugin commands
                    commands::list_plugins,
                    commands::install_plugin,
                    commands::install_plugin_package,
                    commands::uninstall_plugin,
                    commands::enable_plugin,
                    commands::disable_plugin,
                    commands::get_plugin_permissions,
                    commands::grant_permissions,
                    commands::check_cross_plugin_permission,
                    commands::get_cross_plugin_permissions,
                    commands::revoke_permissions,
                    commands::get_plugin_dir,
                    commands::check_plugin_updates,
                    commands::update_plugin,
                    commands::save_notification_image,
                    integrations::notifications::show_native_notification,
                    commands::plugin_save_data,
                    commands::plugin_get_data,
                    commands::plugin_list_keys,
                    commands::plugin_clear_data,
                    // Skin commands
                    commands::get_skins_dir,
                    commands::open_skins_dir,
                    commands::list_local_skins,
                    commands::delete_local_skin,
                    commands::save_local_skin,
                    // Network commands
                    commands::proxy_fetch,
                    commands::open_youtube_login,
                    // ListenBrainz commands
                    commands::set_listenbrainz_token,
                    commands::get_listenbrainz_token,
                    commands::get_listenbrainz_token_set,
                    commands::delete_listenbrainz_token,
                    commands::verify_listenbrainz_token,
                    commands::submit_listenbrainz_listen,
                    commands::fetch_listenbrainz_recommendations,
                    // Last.fm commands
                    commands::get_lastfm_auth_url,
                    commands::complete_lastfm_auth,
                    commands::get_lastfm_status,
                    commands::disconnect_lastfm,
                    commands::submit_lastfm_now_playing,
                    commands::submit_lastfm_scrobble,
                    commands::replay_cached_scrobbles,
                    // Subsonic commands
                    commands::subsonic_save_config,
                    commands::subsonic_get_config,
                    commands::subsonic_test_connection,
                    commands::subsonic_ping,
                    commands::subsonic_get_indexes,
                    commands::subsonic_search,
                    commands::subsonic_get_album,
                    commands::subsonic_get_playlists,
                    commands::subsonic_get_playlist,
                    commands::subsonic_get_stream_url,
                    commands::subsonic_get_stream_urls,
                    commands::subsonic_get_cover_url,
                    commands::subsonic_scrobble,
                    commands::subsonic_get_artist,
                    commands::subsonic_get_album_list,
                    commands::subsonic_get_random_songs,
                    commands::subsonic_star,
                    commands::subsonic_unstar,
                    commands::subsonic_get_starred,
                    commands::subsonic_create_playlist,
                    commands::subsonic_update_playlist,
                    commands::subsonic_delete_playlist,
                    commands::subsonic_sync_library,
                    // LAN Wi-Fi transfer commands
                    commands::transfer_start_server,
                    commands::transfer_stop_server,
                    commands::transfer_get_status,
                    commands::transfer_start_discovery,
                    commands::transfer_stop_discovery,
                    commands::transfer_get_peers,
                    commands::transfer_pair_peer,
                    commands::transfer_get_peer_manifest,
                    commands::transfer_pull_tracks,
                    commands::transfer_send_offer,
                    commands::transfer_respond_offer,
                    commands::transfer_cancel_job,
                    commands::transfer_get_default_dest_dir,
                    commands::subsonic_purge_library,
                    commands::subsonic_fetch_cover_data,
                    commands::subsonic_get_playlist_mappings,
                    commands::subsonic_register_playlist_mapping,
                    // MusicBrainz commands
                    commands::get_artist_musicbrainz_info,
                    commands::get_top_genres_from_mb,
                    commands::enrich_track_metadata_mb,
                    commands::lookup_track_metadata_mb,
                    commands::lookup_track_metadata_all,
                    commands::fingerprint_and_identify_track,
                    commands::organize_track_file,
                    commands::get_release_mb_info,
                    commands::get_similar_artists_mb,
                    commands::get_artist_discography_mb,
                    commands::search_artists_mb,
                    commands::search_releases_mb,
                    commands::get_release_group_tracks_mb,
                    commands::get_artist_top_tracks_mb,
                    // Window commands
                    integrations::window::get_window_start_mode,
                    integrations::window::set_window_start_mode,
                    // Discord RPC commands (desktop only)
                    integrations::discord::discord_connect,
                    integrations::discord::discord_update_presence,
                    integrations::discord::discord_clear_presence,
                    integrations::discord::discord_resolve_cover,
                    integrations::discord::discord_disconnect,
                    integrations::discord::discord_reconnect,
                    // =========================================================================
                    // SYNC COMMANDS
                    // =========================================================================
                    commands::sync_get_auth_state,
                    commands::sync_handle_auth_callback,
                    commands::sync_register_with_email,
                    commands::sync_login_with_password,
                    commands::sync_resend_verification,
                    commands::sync_forgot_password,
                    commands::sync_reset_logout_state,
            commands::sync_get_subscribe_url,
            commands::sync_refresh_auth_state,
                    commands::sync_logout,
                    commands::sync_trigger,
                    commands::sync_retry_failed,
                    commands::sync_discard_failed,
                    commands::sync_force_full,
                    commands::sync_get_status,
                    commands::sync_get_server_url,
                    commands::sync_link_kofi,
                    commands::sync_enqueue_change,
                    commands::sync_delete_account,
                    commands::sync_get_access_token,
                    commands::sync_get_device_id,
                    commands::server_test_connection,
                    commands::server_connect,
                    commands::server_disconnect,
                    commands::server_get_status,
                    commands::server_get_track_lyrics,
                    commands::server_trigger_scan,
                    commands::server_get_stats,
                    // =========================================================================
                    // NATIVE AUDIO COMMANDS
                    // =========================================================================
                    // These commands control the native audio backend (rodio).
                    // Now available on all platforms.
                    // =========================================================================
                    audio::audio_register_stream_headers,
                    audio::audio_play,
                    audio::audio_pause,
                    audio::sleep_timer_arm,
                    audio::sleep_timer_cancel,
                    audio::audio_resume,
                    audio::audio_stop,
                    audio::audio_set_volume,
                    audio::audio_seek,
                    audio::audio_preload,
                    audio::audio_set_repeat_one,
                    audio::audio_set_eq,
                    audio::native_audio_set_effects,
                    audio::audio_set_replay_gain_enabled,
                    audio::audio_set_limiter_enabled,
                    audio::audio_set_crossfade_seconds,
                    audio::audio_trigger_crossfade,
                    audio::player::player_sync_queue,
                    audio::player::player_advance,
                    audio::player::player_set_current,
                    audio::player::player_native_started,
                    audio::player::player_html5_crossfade_committed,
                    audio::player::player_html5_ended,
                    audio::audio_list_output_devices,
                    audio::audio_set_output_device,
                    audio::audio_get_device_info,
                    audio::audio_get_telemetry,
                    audio::get_audio_chain,
                    commands::scan_replay_gain,
                    commands::cancel_replay_gain_scan,
                    commands::get_replay_gain_stats,
                    commands::get_replay_gain_map,
                    commands::generate_track_spectrogram,
                    audio::audio_set_skip_silence,
                    audio::audio_set_automix,
                    audio::audio_set_automix_intensity,
                    audio::audio_set_exclusive_mode,
                    audio::audio_exclusive_capability,
                    audio::native_audio_available,
                    audio::audio_resolve_path,
                    audio::audio_get_stream_url,
                    audio::audio_get_cache_stats,
                    audio::audio_clear_cache,
                    audio::audio_set_cache_limit,
                    integrations::windows_thumbar::windows_init_thumbar,
                    integrations::windows_thumbar::windows_update_thumbar_state,
                    integrations::windows_thumbar::windows_set_taskbar_progress,
                    integrations::windows_thumbar::windows_clear_taskbar_progress,
                    integrations::windows_thumbar::windows_update_jump_list,
                    integrations::windows_thumbar::windows_clear_jump_list,
                    integrations::smtc::smtc_set_metadata,
                    integrations::smtc::smtc_set_playback,
                    integrations::smtc::smtc_set_volume,
                    tray_update_playback,
                    tray_update_toggles,
                    commands::proxy_fetch_bytes,
                    commands::save_image_to_gallery,
                    // Window close-to-tray and minimize-to-tray commands
                    integrations::window::get_close_to_tray,
                    integrations::window::set_close_to_tray,
                    integrations::window::get_minimize_to_tray,
                    integrations::window::set_minimize_to_tray,
                    // OTA install-on-close
                    ota_set_close_intercept,
                    ota_confirm_exit,
                    // launch on startup (desktop only)
                    integrations::window::get_autostart_enabled,
                    integrations::window::set_autostart_enabled,
                    // last visited view (startup page = last-visited)
                    integrations::window::confirm_close,
                    integrations::window::set_island_window_bounds,
                    get_pending_plugin_install,
                    get_pending_play_track,
                    get_pending_open_file,
                    integrations::cli::get_pending_cli_action,
                ]
            }
            #[cfg(mobile)]
            {
                tauri::generate_handler![
                    // Library commands
                    commands::scan_music,
                    commands::add_folder,
                    commands::set_single_music_folder,
                    commands::rescan_music,
                    commands::scan_folder,
                    commands::get_default_music_dirs,
                    commands::get_music_folders,
                    commands::get_folder_children,
                    commands::get_folder_tracks_recursive,
                    commands::get_artist_split_rules,
                    commands::set_artist_split_rules,
                    commands::get_album_artist_mode,
                    commands::set_album_artist_mode,
                    commands::resplit_all_artists,
                    commands::get_library,
                    commands::get_library_summary,
                    commands::get_tracks_paginated,
                    commands::get_albums_paginated,
                    commands::search_library,
                    commands::get_tracks_by_album,
                    commands::get_tracks_by_artist,
                    commands::get_album,
                    commands::get_albums_by_artist,
                    commands::get_track_by_id,
                    commands::add_external_track,
                    commands::open_or_import_track_by_path,
                    commands::import_audio_file,
                    commands::begin_folder_import,
                    commands::delete_track,
                    commands::delete_album,
                    commands::remove_folder,
                    commands::reset_database,
                    commands::sync_cover_paths_from_files,
                    // Cover Management commands
                    commands::covers::migrate_covers_to_files,
                    commands::covers::get_track_cover_path,
                    commands::covers::get_batch_cover_paths,
                    commands::covers::get_cover_thumbnails_batch,
                    commands::covers::get_album_art_path,
                    commands::covers::get_cover_as_asset_url,
                    commands::covers::preload_covers,
                    commands::covers::cleanup_orphaned_cover_files,
                    commands::covers::clear_base64_covers,
                    commands::covers::merge_duplicate_covers,
                    commands::covers::extract_palette,
                    commands::covers::extract_palette_from_path,
                    // Playlist commands
                    commands::create_playlist,
                    commands::get_playlists,
                    commands::get_playlist_tracks,
                    commands::get_playlist_track_counts,
                    commands::add_track_to_playlist,
                    commands::remove_track_from_playlist,
                    commands::delete_playlist,
                    commands::rename_playlist,
                    commands::update_playlist_cover,
                    commands::reorder_playlist_tracks,
                    commands::export_playlist_zip,
                    commands::get_export_temp_path,
                    commands::get_log_file_path,
                    commands::export_log_file,
                    commands::log_from_frontend,
                    commands::read_recent_logs,
                    commands::clear_log_file,
                    // Activity commands (liked tracks + play history)
                    commands::like_track,
                    commands::unlike_track,
                    commands::is_track_liked,
                    commands::get_liked_track_ids,
                    commands::get_liked_tracks,
                    commands::export_liked_songs_zip,
                    commands::record_play,
                    commands::get_top_tracks,
                    commands::get_top_albums,
                    commands::get_recently_played,
                    commands::get_continue_listening,
                    commands::get_recently_added_albums,
                    commands::get_top_artists,
                    commands::get_stats_summary,
                    commands::get_listening_insights,
                    commands::get_track_affinity,
                    commands::get_smart_playlist_signals,
                    commands::list_smart_playlists,
                    commands::upsert_smart_playlist,
                    commands::delete_smart_playlist,
                    // Audio Analysis, Track Radio & Offline Mixes
                    commands::get_audio_analysis_stats,
                    commands::scan_audio_analysis,
                    commands::cancel_audio_analysis_scan,
                    commands::analyze_single_track,
                    commands::generate_track_radio,
                    commands::get_sonic_similarity_scores,
                    commands::get_offline_daily_mixes,
                    // Lyrics commands
                    commands::save_user_lyrics_file,
                    commands::save_source_lyrics_file,
                    commands::load_user_lyrics_file,
                    commands::load_source_lyrics_file,
                    commands::delete_user_lyrics_file,
                    commands::delete_lyrics_by_token,
                    commands::delete_source_lyrics_file,
                    commands::get_lyrics,
                    commands::get_current_lyric,
                    commands::get_embedded_lyrics,
                    commands::get_cached_sources,
                    commands::read_lyrics_file,
                    commands::parse_apple_lyrics_json_cmd,
                    commands::parse_genius_lyrics_json_cmd,
                    commands::romanize_lyrics_cmd,
                    // Metadata commands
                    commands::download_and_save_audio,
                    commands::update_track_after_download,
                    commands::update_local_src,
                    commands::update_track_cover_url,
                    commands::update_track_metadata,
                    commands::set_track_rating,
                    commands::reextract_track_metadata,
                    commands::refresh_library_metadata,
                    commands::clear_fetched_covers,
                    commands::update_track_duration,
                    commands::update_track_audio_info,
                    // Plugin commands
                    commands::list_plugins,
                    commands::install_plugin,
                    commands::install_plugin_package,
                    commands::uninstall_plugin,
                    commands::enable_plugin,
                    commands::disable_plugin,
                    commands::get_plugin_permissions,
                    commands::grant_permissions,
                    commands::check_cross_plugin_permission,
                    commands::get_cross_plugin_permissions,
                    commands::revoke_permissions,
                    commands::get_plugin_dir,
                    commands::check_plugin_updates,
                    commands::update_plugin,
                    commands::save_notification_image,
                    commands::plugin_save_data,
                    commands::plugin_get_data,
                    commands::plugin_list_keys,
                    commands::plugin_clear_data,
                    // Skin commands
                    commands::get_skins_dir,
                    commands::open_skins_dir,
                    commands::list_local_skins,
                    commands::delete_local_skin,
                    commands::save_local_skin,
                    // Network commands
                    commands::proxy_fetch,
                    commands::open_youtube_login,
                    // ListenBrainz commands
                    commands::set_listenbrainz_token,
                    commands::get_listenbrainz_token,
                    commands::get_listenbrainz_token_set,
                    commands::delete_listenbrainz_token,
                    commands::verify_listenbrainz_token,
                    commands::submit_listenbrainz_listen,
                    commands::fetch_listenbrainz_recommendations,
                    // Last.fm commands
                    commands::get_lastfm_auth_url,
                    commands::complete_lastfm_auth,
                    commands::get_lastfm_status,
                    commands::disconnect_lastfm,
                    commands::submit_lastfm_now_playing,
                    commands::submit_lastfm_scrobble,
                    commands::replay_cached_scrobbles,
                    // Subsonic commands
                    commands::subsonic_save_config,
                    commands::subsonic_get_config,
                    commands::subsonic_test_connection,
                    commands::subsonic_ping,
                    commands::subsonic_get_indexes,
                    commands::subsonic_search,
                    commands::subsonic_get_album,
                    commands::subsonic_get_playlists,
                    commands::subsonic_get_playlist,
                    commands::subsonic_get_stream_url,
                    commands::subsonic_get_stream_urls,
                    commands::subsonic_get_cover_url,
                    commands::subsonic_scrobble,
                    commands::subsonic_get_artist,
                    commands::subsonic_get_album_list,
                    commands::subsonic_get_random_songs,
                    commands::subsonic_star,
                    commands::subsonic_unstar,
                    commands::subsonic_get_starred,
                    commands::subsonic_create_playlist,
                    commands::subsonic_update_playlist,
                    commands::subsonic_delete_playlist,
                    commands::subsonic_sync_library,
                    // LAN Wi-Fi transfer commands
                    commands::transfer_start_server,
                    commands::transfer_stop_server,
                    commands::transfer_get_status,
                    commands::transfer_start_discovery,
                    commands::transfer_stop_discovery,
                    commands::transfer_get_peers,
                    commands::transfer_pair_peer,
                    commands::transfer_get_peer_manifest,
                    commands::transfer_pull_tracks,
                    commands::transfer_send_offer,
                    commands::transfer_respond_offer,
                    commands::transfer_cancel_job,
                    commands::transfer_get_default_dest_dir,
                    commands::subsonic_purge_library,
                    commands::subsonic_fetch_cover_data,
                    commands::subsonic_get_playlist_mappings,
                    commands::subsonic_register_playlist_mapping,
                    // MusicBrainz commands
                    commands::get_artist_musicbrainz_info,
                    commands::get_top_genres_from_mb,
                    commands::enrich_track_metadata_mb,
                    commands::lookup_track_metadata_mb,
                    commands::lookup_track_metadata_all,
                    commands::fingerprint_and_identify_track,
                    commands::organize_track_file,
                    commands::get_release_mb_info,
                    commands::get_similar_artists_mb,
                    commands::get_artist_discography_mb,
                    commands::search_artists_mb,
                    commands::search_releases_mb,
                    commands::get_release_group_tracks_mb,
                    // =========================================================================
                    // SYNC COMMANDS
                    // =========================================================================
                    commands::sync_get_auth_state,
                    commands::sync_handle_auth_callback,
                    commands::sync_register_with_email,
                    commands::sync_login_with_password,
                    commands::sync_resend_verification,
                    commands::sync_forgot_password,
                    commands::sync_reset_logout_state,
            commands::sync_get_subscribe_url,
            commands::sync_refresh_auth_state,
                    commands::sync_logout,
                    commands::sync_trigger,
                    commands::sync_retry_failed,
                    commands::sync_discard_failed,
                    commands::sync_force_full,
                    commands::sync_get_status,
                    commands::sync_get_server_url,
                    commands::sync_link_kofi,
                    commands::sync_enqueue_change,
                    commands::sync_delete_account,
                    commands::sync_get_access_token,
                    commands::sync_get_device_id,
                    commands::server_test_connection,
                    commands::server_connect,
                    commands::server_disconnect,
                    commands::server_get_status,
                    commands::server_get_track_lyrics,
                    commands::server_trigger_scan,
                    commands::server_get_stats,
                    // =========================================================================
                    // NATIVE AUDIO COMMANDS
                    // =========================================================================
                    audio::audio_register_stream_headers,
                    audio::audio_play,
                    audio::audio_pause,
                    audio::sleep_timer_arm,
                    audio::sleep_timer_cancel,
                    audio::audio_resume,
                    audio::audio_stop,
                    audio::audio_preload,
                    audio::audio_set_repeat_one,
                    audio::audio_set_volume,
                    audio::audio_seek,
                    audio::audio_set_eq,
                    audio::native_audio_set_effects,
                    audio::audio_set_replay_gain_enabled,
                    audio::audio_set_limiter_enabled,
                    audio::audio_set_crossfade_seconds,
                    audio::audio_trigger_crossfade,
                    audio::player::player_sync_queue,
                    audio::player::player_advance,
                    audio::player::player_set_current,
                    audio::player::player_native_started,
                    audio::player::player_html5_crossfade_committed,
                    audio::player::player_html5_ended,
                    audio::audio_list_output_devices,
                    audio::audio_set_output_device,
                    audio::audio_get_device_info,
                    audio::audio_get_telemetry,
                    audio::get_audio_chain,
                    commands::scan_replay_gain,
                    commands::cancel_replay_gain_scan,
                    commands::get_replay_gain_stats,
                    commands::get_replay_gain_map,
                    commands::generate_track_spectrogram,
                    audio::audio_set_skip_silence,
                    audio::audio_set_automix,
                    audio::audio_set_automix_intensity,
                    audio::audio_set_exclusive_mode,
                    audio::audio_exclusive_capability,
                    audio::native_audio_available,
                    audio::audio_resolve_path,
                    audio::audio_get_stream_url,
                    audio::audio_get_cache_stats,
                    audio::audio_clear_cache,
                    audio::audio_set_cache_limit,
                    commands::proxy_fetch_bytes,
                    commands::save_image_to_gallery,
                    smtc_set_metadata,
                    smtc_set_playback,
                    smtc_set_volume,
                    ios_audio_play_url,
                    ios_audio_preload_next,
                    ios_audio_clear_next,
                    ios_audio_pause,
                    ios_audio_resume,
                    ios_audio_stop,
                    ios_audio_seek,
                    ios_audio_set_volume,
                    ios_audio_get_state,
                    ios_pick_folder,
                ]
            }
        })
        .on_window_event(|window, event| {
            #[cfg(desktop)]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // Check if close-to-tray is enabled
                let config = integrations::window::load_window_config(window.app_handle());
                if config.close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                    tracing::info!("Window hidden to tray");
                    return;
                }

                // real quit path

                // if we already confirmed the close and are closing for real
                // (see confirm_close), let this CloseRequested through
                // regardless of the OTA gate below
                let confirmed = window
                    .app_handle()
                    .state::<integrations::window::CloseConfirmed>();
                if confirmed.0.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }

                // only intercept for OTA reasons if the frontend armed the gate
                let gate = window.app_handle().state::<OtaExitGate>();
                if gate.intercept.load(Ordering::SeqCst) && !gate.confirmed.load(Ordering::SeqCst) {
                    api.prevent_close();
                    if !gate.notified.swap(true, Ordering::SeqCst) {
                        tracing::info!("Close requested, notifying frontend for OTA install-on-close");
                        let _ = window.emit(OTA_BEFORE_EXIT_EVENT, ());
                    }
                    return;
                }

                // first close attempt: hold the window open,
                // let the frontend react to app://request-last-view (e.g.
                // cache the current view to localStorage), then it calls
                // confirm_close to re-trigger the real close
                api.prevent_close();

                let app_handle = window.app_handle().clone();
                let window_clone = window.clone();
                let _ = window.emit("app://request-last-view", ());
                tracing::info!("CloseRequested: notifying frontend before close");

                // fallback in case the frontend never responds
                // without this the app would become unclosable
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                    let confirmed = app_handle.state::<integrations::window::CloseConfirmed>();
                    if !confirmed.0.load(std::sync::atomic::Ordering::SeqCst) {
                        tracing::warn!(
                            "No response from frontend for close notification, closing anyway"
                        );
                        confirmed.0.store(true, std::sync::atomic::Ordering::SeqCst);
                        let close_target = window_clone.clone();
                        let _ = window_clone.run_on_main_thread(move || {
                            let _ = close_target.close();
                        });
                    }
                });
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            // file association open event
            // mac only
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            {
                if let tauri::RunEvent::Opened { urls } = event {
                    for url in urls {
                        if url.scheme() == "file" {
                            if let Ok(path) = url.to_file_path() {
                                handle_open_file(app_handle, &path.to_string_lossy());
                            }
                        }
                    }
                }
            }
            #[cfg(not(any(target_os = "macos", target_os = "ios")))]
            {
                let _ = (app_handle, event);
            }
        });
}