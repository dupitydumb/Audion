pub mod analysis;
pub mod chain;
pub mod decision;
pub mod directive;
pub mod dsp;
pub mod dual_track;
pub mod engine;
pub mod event_bridge;
pub mod gated;
pub mod gated_worker;
pub mod hls_source;
pub mod mod_types;
pub mod opus;
pub mod output;
pub mod player;
pub mod probe;
pub mod radio_source;
pub mod replaygain;
pub mod resampler;
pub mod ring_buffer;
pub mod sources;
pub mod stream_source;
pub mod symphonia;
pub mod worker;

#[cfg(test)]
mod tests_native_playback;
#[cfg(test)]
mod tests_playback_audit;

// Re-export key types that lib.rs / other modules use
pub use chain::AudionChain;
pub use dsp::{AudioEffectsSettings, EqSettings};
pub use mod_types::{AudioDeviceInfo, AudioEvent, AudioTelemetry, DeviceList};
pub use player::PlayerStateSync;
pub use worker::PlaybackStateSync;

// Tauri Commands + resolve_audio_path helper defined directly here
// so that Tauri's generate_handler! macro can resolve the cmd helpers properly.

use crate::db::Database;
use crate::sync::SyncState;
use tauri::{Manager, State};

use worker::AudioCommand;

static AUDIO_CACHE_MAX_BYTES: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(2048 * 1024 * 1024);

fn audio_cache_dir(app_handle: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    let base = app_handle
        .path()
        .app_cache_dir()
        .or_else(|_| app_handle.path().app_data_dir())
        .map_err(|e| format!("Failed to get app cache dir: {}", e))?;
    let cache_dir = base.join("audio_cache");
    if !cache_dir.exists() {
        std::fs::create_dir_all(&cache_dir)
            .map_err(|e| format!("Failed to create cache dir: {}", e))?;
    }
    Ok(cache_dir)
}

fn unix_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn touch_cache_entry(db: &Database, track_id: i64) {
    if let Ok(conn) = db.conn.lock() {
        let _ = conn.execute(
            "UPDATE audio_cache_entries SET last_accessed = ?1 WHERE track_id = ?2",
            rusqlite::params![unix_now_secs(), track_id],
        );
    }
}

fn clear_stale_local_src_conn(
    conn_mutex: &std::sync::Mutex<rusqlite::Connection>,
    track_id: i64,
) {
    if let Ok(conn) = conn_mutex.lock() {
        let _ = conn.execute(
            "UPDATE tracks SET local_src = NULL WHERE id = ?1",
            rusqlite::params![track_id],
        );
        let _ = conn.execute(
            "DELETE FROM audio_cache_entries WHERE track_id = ?1",
            rusqlite::params![track_id],
        );
    }
}

fn clear_stale_local_src(db: &Database, track_id: i64) {
    clear_stale_local_src_conn(&db.conn, track_id);
}

fn upsert_cache_entry_conn(
    conn_mutex: &std::sync::Mutex<rusqlite::Connection>,
    track_id: i64,
    file_path: &str,
    size_bytes: u64,
) {
    let now = unix_now_secs();
    if let Ok(conn) = conn_mutex.lock() {
        let _ = conn.execute(
            "INSERT INTO audio_cache_entries (track_id, file_path, size_bytes, last_accessed, created_at, pinned)
             VALUES (?1, ?2, ?3, ?4, ?4, 0)
             ON CONFLICT(track_id) DO UPDATE SET
               file_path = excluded.file_path,
               size_bytes = excluded.size_bytes,
               last_accessed = excluded.last_accessed",
            rusqlite::params![track_id, file_path, size_bytes as i64, now],
        );
    }
}

fn upsert_cache_entry(db: &Database, track_id: i64, file_path: &str, size_bytes: u64) {
    upsert_cache_entry_conn(&db.conn, track_id, file_path, size_bytes);
}

fn evict_audio_cache_if_needed_conn(
    conn_mutex: &std::sync::Mutex<rusqlite::Connection>,
    protect_track_id: Option<i64>,
) {
    let max_bytes = AUDIO_CACHE_MAX_BYTES.load(std::sync::atomic::Ordering::Relaxed);
    if max_bytes == 0 {
        return;
    }

    loop {
        let candidate: Option<(i64, String)> = {
            let Ok(conn) = conn_mutex.lock() else { return; };
            let total: i64 = conn
                .query_row(
                    "SELECT COALESCE(SUM(size_bytes), 0) FROM audio_cache_entries WHERE pinned = 0",
                    [],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            if total as u64 <= max_bytes {
                return;
            }
            use rusqlite::OptionalExtension;
            conn.query_row(
                "SELECT track_id, file_path FROM audio_cache_entries
                 WHERE pinned = 0 AND (?1 IS NULL OR track_id != ?1)
                 ORDER BY last_accessed ASC
                 LIMIT 1",
                rusqlite::params![protect_track_id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()
            .ok()
            .flatten()
        };

        let Some((evict_id, evict_path)) = candidate else {
            return;
        };

        let _ = std::fs::remove_file(&evict_path);
        clear_stale_local_src_conn(conn_mutex, evict_id);
        tracing::info!("[CACHE] Evicted track {} ({}) via LRU", evict_id, evict_path);
    }
}

fn evict_audio_cache_if_needed(db: &Database, protect_track_id: Option<i64>) {
    evict_audio_cache_if_needed_conn(&db.conn, protect_track_id);
}

async fn resolve_audio_path(
    path: &str,
    track_id: Option<i64>,
    db: &Database,
    sync_state: &SyncState,
) -> Result<String, String> {
    resolve_audio_path_with_seq(path, track_id, db, sync_state, None).await
}

fn fnv1a_64(input: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in input.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

async fn resolve_audio_path_with_seq(
    path: &str,
    track_id: Option<i64>,
    db: &Database,
    sync_state: &SyncState,
    expected_seq: Option<u64>,
) -> Result<String, String> {
    if stream_source::is_http_url(path) {
        if let Some(app_handle) = sync_state.app_handle.as_ref() {
            if let Ok(cache_dir) = audio_cache_dir(app_handle) {
                // First check DB cache entry by track_id (handles rotating signed URLs)
                if let Some(tid) = track_id {
                    let cached_db_path: Option<String> = {
                        use rusqlite::OptionalExtension;
                        db.conn.lock().ok().and_then(|conn| {
                            conn.query_row(
                                "SELECT file_path FROM audio_cache_entries WHERE track_id = ?1",
                                rusqlite::params![tid],
                                |row| row.get::<_, String>(0),
                            )
                            .optional()
                            .ok()
                            .flatten()
                        })
                    };
                    if let Some(existing) = cached_db_path {
                        if std::path::Path::new(&existing).exists() {
                            touch_cache_entry(db, tid);
                            return Ok(existing);
                        }
                        clear_stale_local_src(db, tid);
                    }
                }

                let ext = stream_source::infer_url_extension(path)
                    .unwrap_or_else(|| "audio".to_string());
                let cache_key = match track_id {
                    Some(tid) => format!("stream_{}", tid),
                    None => format!("url_{:016x}", fnv1a_64(path)),
                };
                let dest_path = cache_dir.join(format!("{}.{}", cache_key, ext));
                if dest_path.exists() {
                    if let Some(tid) = track_id {
                        touch_cache_entry(db, tid);
                    }
                    return Ok(dest_path.to_string_lossy().into_owned());
                }

                let conn_arc = std::sync::Arc::clone(&db.conn);
                stream_source::register_cache_target(
                    path,
                    stream_source::CachePersistTarget {
                        dest_path,
                        on_persisted: Box::new(move |saved_path, size_bytes| {
                            if let Some(tid) = track_id {
                                upsert_cache_entry_conn(&conn_arc, tid, &saved_path, size_bytes);
                                evict_audio_cache_if_needed_conn(&conn_arc, Some(tid));
                            }
                        }),
                    },
                );
            }
        }
        return Ok(path.to_string());
    }
    use rusqlite::OptionalExtension;

    let track_opt = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT id, path, source_type, local_src, format FROM tracks WHERE path = ?1",
            rusqlite::params![path],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            },
        )
        .optional()
        .map_err(|e| e.to_string())?
    };

    let is_server_track = if let Some((_, _, ref source_type, _, _)) = track_opt {
        source_type.as_deref() == Some("server")
    } else {
        path.starts_with("music/")
    };

    if !is_server_track {
        return Ok(path.to_string());
    }

    let (tid, track_path, local_src, format) = match track_opt {
        Some((db_id, db_path, _, db_local_src, db_format)) => {
            (Some(db_id), db_path, db_local_src, db_format)
        }
        None => (None, path.to_string(), None, None),
    };

    if let Some(ref local_path) = local_src {
        if std::path::Path::new(local_path).exists() {
            if let Some(local_id) = tid {
                touch_cache_entry(db, local_id);
            }
            return Ok(local_path.clone());
        } else if let Some(local_id) = tid {
            clear_stale_local_src(db, local_id);
        }
    }

    let app_handle = sync_state
        .app_handle
        .as_ref()
        .ok_or_else(|| "App handle not found in SyncState".to_string())?;

    let cache_dir = audio_cache_dir(app_handle)?;

    let ext = std::path::Path::new(&track_path)
        .extension()
        .and_then(|s| s.to_str())
        .or(format.as_deref())
        .unwrap_or("mp3");

    let cache_id = match tid {
        Some(id) => id.to_string(),
        None => {
            if let Some(id) = track_id {
                id.to_string()
            } else {
                return Err("No track ID available to resolve server track".to_string());
            }
        }
    };

    let cache_path = cache_dir.join(format!("{}.{}", cache_id, ext));

    if !cache_path.exists() {
        tracing::info!(
            "Downloading track {} from server to {:?}",
            cache_id,
            cache_path
        );

        let server_url = sync_state.server_url.lock().unwrap().clone();
        let token = crate::sync::auth::get_access_token(db)?
            .ok_or_else(|| "Not logged in to server".to_string())?;

        let server_track_id = match tid {
            Some(local_id) => {
                let conn = db.conn.lock().map_err(|e| e.to_string())?;
                crate::db::queries::get_server_id(
                    &conn,
                    &format!("lib_{}", local_id),
                    "library_track",
                )
                .map_err(|e| e.to_string())?
                .or_else(|| {
                    crate::db::queries::get_server_id(
                        &conn,
                        &format!("liked_{}", local_id),
                        "liked_track",
                    )
                    .ok()
                    .flatten()
                })
                .unwrap_or_else(|| local_id.to_string())
            }
            None => {
                if let Some(id) = track_id {
                    id.to_string()
                } else {
                    return Err("No track ID available to resolve server track".to_string());
                }
            }
        };

        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {}", e))?;
        let stream_url = format!("{}/api/tracks/{}/stream", server_url, server_track_id);

        let mut resp = client
            .get(&stream_url)
            .header("Authorization", format!("Bearer {}", token))
            .send()
            .await
            .map_err(|e| format!("Failed to connect to server: {}", e))?;

        if !resp.status().is_success() {
            return Err(format!(
                "Server returned error playing track ({}): {}",
                resp.status(),
                resp.status().canonical_reason().unwrap_or("Unknown")
            ));
        }

        let expected_len = resp.content_length();
        static PART_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let part_seq = PART_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let part_path = cache_dir.join(format!("{}.{}.part", cache_id, part_seq));

        use tokio::io::AsyncWriteExt;
        let mut file: tokio::fs::File = tokio::fs::File::create(&part_path)
            .await
            .map_err(|e: std::io::Error| format!("Failed to create cache file: {}", e))?;

        let mut written: u64 = 0;
        let download_res: Result<(), String> = async {
            while let Some(chunk) = resp
                .chunk()
                .await
                .map_err(|e: reqwest::Error| e.to_string())?
            {
                if let Some(seq) = expected_seq {
                    if AUDIO_PLAY_SEQ.load(std::sync::atomic::Ordering::SeqCst) != seq {
                        return Err("Download superseded by newer playback request".to_string());
                    }
                }
                file.write_all(&chunk)
                    .await
                    .map_err(|e: std::io::Error| e.to_string())?;
                written += chunk.len() as u64;
            }
            file.flush()
                .await
                .map_err(|e: std::io::Error| e.to_string())?;
            if written == 0 {
                return Err("Downloaded empty audio file from server".to_string());
            }
            if let Some(expected) = expected_len {
                if written != expected {
                    return Err(format!(
                        "Incomplete download: expected {} bytes, got {}",
                        expected, written
                    ));
                }
            }
            Ok(())
        }
        .await;

        drop(file);
        if let Err(e) = download_res {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(e);
        }

        tokio::fs::rename(&part_path, &cache_path)
            .await
            .map_err(|e| {
                let part_clone = part_path.clone();
                tokio::spawn(async move {
                    let _ = tokio::fs::remove_file(part_clone).await;
                });
                format!("Failed to finalize cache file: {}", e)
            })?;

        if let Some(local_id) = tid {
            let cache_path_str = cache_path.to_string_lossy().to_string();
            if let Ok(conn) = db.conn.lock() {
                conn.execute(
                    "UPDATE tracks SET local_src = ?1 WHERE id = ?2",
                    rusqlite::params![cache_path_str, local_id],
                )
                .ok();
            }
            upsert_cache_entry(db, local_id, &cache_path_str, written);
        }
        evict_audio_cache_if_needed(db, tid);
    } else if let Some(local_id) = tid {
        let cache_path_str = cache_path.to_string_lossy().to_string();
        let size = std::fs::metadata(&cache_path).map(|m| m.len()).unwrap_or(0);
        upsert_cache_entry(db, local_id, &cache_path_str, size);
    }

    Ok(cache_path.to_string_lossy().to_string())
}

static AUDIO_PLAY_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[tauri::command]
pub fn audio_register_stream_headers(
    url: String,
    headers: std::collections::HashMap<String, String>,
) -> Result<(), String> {
    if !url.is_empty() && !headers.is_empty() {
        stream_source::register_stream_headers(&url, headers);
    }
    Ok(())
}

#[tauri::command]
pub async fn audio_play(
    path: String,
    track_id: Option<i64>,
    replay_gain_db: Option<f32>,
    initial_seek_secs: Option<f64>,
    state: State<'_, PlaybackStateSync>,
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        crate::integrations::ios_audio::ensure_session_active();
        crate::integrations::ios_audio::begin_bg_task();
    }
    let seq = AUDIO_PLAY_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let resolved_path = match resolve_audio_path_with_seq(&path, track_id, &db, &sync_state, Some(seq)).await {
        Ok(p) => p,
        Err(_) if AUDIO_PLAY_SEQ.load(std::sync::atomic::Ordering::SeqCst) != seq => {
            tracing::debug!("[AUDIO] Discarding superseded audio_play download for {}", path);
            #[cfg(target_os = "ios")]
            crate::integrations::ios_audio::end_bg_task();
            return Ok(());
        }
        Err(e) => {
            #[cfg(target_os = "ios")]
            crate::integrations::ios_audio::end_bg_task();
            return Err(e);
        }
    };
    if AUDIO_PLAY_SEQ.load(std::sync::atomic::Ordering::SeqCst) != seq {
        tracing::debug!("[AUDIO] Discarding superseded audio_play for {}", path);
        #[cfg(target_os = "ios")]
        crate::integrations::ios_audio::end_bg_task();
        return Ok(());
    }
    let cmd = match initial_seek_secs.filter(|s| s.is_finite() && *s > 0.0) {
        Some(secs) => AudioCommand::PlayAt(resolved_path, replay_gain_db, secs),
        None => AudioCommand::Play(resolved_path, replay_gain_db),
    };
    let res = state.send(cmd);
    #[cfg(target_os = "ios")]
    crate::integrations::ios_audio::end_bg_task();
    res
}

#[tauri::command]
pub async fn audio_preload(
    path: String,
    track_id: Option<i64>,
    replay_gain_db: Option<f32>,
    crossfade_seconds: u32,
    state: State<'_, PlaybackStateSync>,
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<(), String> {
    tracing::info!(
        "[AUDIO] Preload requested: {} (crossfade: {}s)",
        path,
        crossfade_seconds
    );

    let resolved_path = resolve_audio_path(&path, track_id, &db, &sync_state).await?;
    state.send(AudioCommand::Preload(
        resolved_path,
        replay_gain_db,
        crossfade_seconds,
    ))
}

#[tauri::command]
pub fn audio_pause(state: State<'_, PlaybackStateSync>) -> Result<(), String> {
    state.send(AudioCommand::Pause)
}

static SLEEP_DEADLINE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Arms a native pause deadline. WebView timers are frozen when the app is
/// backgrounded (notably iOS), so the sleep timer expiry must live here.
#[tauri::command]
pub fn sleep_timer_arm(
    delay_ms: u64,
    app: tauri::AppHandle,
    state: State<'_, PlaybackStateSync>,
) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    use tauri::Emitter;

    let generation = SLEEP_DEADLINE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let state = state.inner().clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        if SLEEP_DEADLINE_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let _ = state.send(AudioCommand::Pause);
        #[cfg(target_os = "ios")]
        crate::integrations::ios_audio::avplayer_pause();
        let _ = app.emit("sleep-timer-expired", ());
    });
    Ok(())
}

#[tauri::command]
pub fn sleep_timer_cancel() {
    SLEEP_DEADLINE_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

#[tauri::command]
pub fn audio_resume(state: State<'_, PlaybackStateSync>) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    crate::integrations::ios_audio::ensure_session_active();
    state.send(AudioCommand::Resume)
}

#[tauri::command]
pub fn audio_stop(state: State<'_, PlaybackStateSync>) -> Result<(), String> {
    state.send(AudioCommand::Stop)
}

#[tauri::command]
pub fn audio_seek(position: f64, state: State<'_, PlaybackStateSync>) -> Result<(), String> {
    state.send(AudioCommand::Seek(position))
}

#[tauri::command]
pub fn audio_set_volume(volume: f32, state: State<'_, PlaybackStateSync>) -> Result<(), String> {
    state.send(AudioCommand::SetVolume(volume))
}

#[tauri::command]
pub fn audio_set_eq(
    settings: EqSettings,
    state: State<'_, PlaybackStateSync>,
) -> Result<(), String> {
    state.send(AudioCommand::SetEq(settings))
}

#[tauri::command]
pub fn native_audio_set_effects(
    effects: AudioEffectsSettings,
    state: State<'_, PlaybackStateSync>,
) -> Result<(), String> {
    state.send(AudioCommand::SetAudioEffects(effects))
}

#[tauri::command]
pub fn audio_set_repeat_one(
    enabled: bool,
    state: State<'_, PlaybackStateSync>,
) -> Result<(), String> {
    state.send(AudioCommand::SetRepeatOne(enabled))
}

#[tauri::command]
pub fn audio_set_replay_gain_enabled(
    enabled: bool,
    state: State<'_, PlaybackStateSync>,
) -> Result<(), String> {
    state.send(AudioCommand::SetReplayGainEnabled(enabled))
}

#[tauri::command]
pub fn audio_set_limiter_enabled(
    enabled: bool,
    state: State<'_, PlaybackStateSync>,
) -> Result<(), String> {
    state.send(AudioCommand::SetLimiterEnabled(enabled))
}

#[tauri::command]
pub fn native_audio_available(_state: State<'_, PlaybackStateSync>) -> bool {
    true
}

#[tauri::command]
pub fn audio_set_crossfade_seconds(
    seconds: f64,
    state: State<'_, PlaybackStateSync>,
) -> Result<(), String> {
    let secs = seconds.max(0.0).round() as u32;
    state.send(AudioCommand::SetCrossfadeSeconds(secs))
}

#[tauri::command]
pub fn audio_set_crossfade_curve(
    curve: String,
    state: State<'_, PlaybackStateSync>,
) -> Result<(), String> {
    state.send(AudioCommand::SetCrossfadeCurve(curve))
}

#[tauri::command]
pub fn audio_trigger_crossfade(state: State<'_, PlaybackStateSync>) -> Result<(), String> {
    state.send(AudioCommand::TriggerCrossfade)
}

#[tauri::command]
pub fn audio_list_output_devices() -> Result<DeviceList, String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let all_devices: Vec<_> = host
        .output_devices()
        .map_err(|e| format!("Failed to enumerate devices: {}", e))?
        .collect();
    let default_device_id = host
        .default_output_device()
        .and_then(|d| d.id().ok())
        .map(|id| id.to_string());
    let devices = all_devices
        .iter()
        .filter_map(|d| {
            let id = d.id().ok()?.to_string();
            let desc = d.description().ok()?;
            let is_default = Some(&id) == default_device_id.as_ref();
            let name = desc.name().to_string();
            let driver = desc.driver().map(|s| s.to_string());
            let device_type = desc.device_type().to_string();
            let interface_type = desc.interface_type().to_string();
            let (is_external_dac, dac_badge) = mod_types::classify_audio_device(
                &name,
                &interface_type,
                driver.as_deref(),
                &device_type,
            );
            Some(AudioDeviceInfo {
                id,
                name,
                manufacturer: desc.manufacturer().map(|s| s.to_string()),
                driver,
                device_type,
                interface_type,
                address: desc.address().map(|s| s.to_string()),
                extended: desc.extended().to_vec(),
                is_default,
                is_external_dac,
                dac_badge,
            })
        })
        .collect();
    Ok(DeviceList { devices })
}

#[tauri::command]
pub fn audio_get_device_info(state: State<'_, PlaybackStateSync>) -> Result<DeviceList, String> {
    state
        .device_list
        .lock()
        .map(|dl| dl.clone())
        .map_err(|_| "Device list lock poisoned".into())
}

#[tauri::command]
pub fn audio_get_telemetry(state: State<'_, PlaybackStateSync>) -> Result<AudioTelemetry, String> {
    state
        .telemetry
        .lock()
        .map(|t| t.clone())
        .map_err(|_| "Telemetry lock poisoned".into())
}

#[tauri::command]
pub fn get_audio_chain(state: State<'_, PlaybackStateSync>) -> Result<AudionChain, String> {
    let t = state
        .telemetry
        .lock()
        .map(|t| t.clone())
        .map_err(|_| "Telemetry lock poisoned".to_string())?;
    Ok(AudionChain::from_telemetry(&t))
}

#[tauri::command]
pub fn audio_set_output_device(
    device_id: Option<String>,
    state: State<'_, PlaybackStateSync>,
) -> Result<(), String> {
    state.send(AudioCommand::SetOutputDevice(device_id))
}

#[tauri::command]
pub fn audio_set_skip_silence(
    enabled: bool,
    state: State<'_, PlaybackStateSync>,
) -> Result<(), String> {
    state.send(AudioCommand::SetSkipSilence(enabled))
}

#[tauri::command]
pub fn audio_set_automix(enabled: bool, state: State<'_, PlaybackStateSync>) -> Result<(), String> {
    state.send(AudioCommand::SetAutomix(enabled))
}

#[tauri::command]
pub fn audio_set_automix_intensity(intensity: u32, state: State<'_, PlaybackStateSync>) -> Result<(), String> {
    state.send(AudioCommand::SetAutomixIntensity(intensity))
}

/// returns the verified state; a rejected enable leaves output on shared
#[tauri::command]
pub async fn audio_set_exclusive_mode(
    enabled: bool,
    state: State<'_, PlaybackStateSync>,
) -> Result<mod_types::ExclusiveStatus, String> {
    let (tx, rx) = crossbeam::channel::bounded(1);
    state.send(AudioCommand::SetExclusiveMode {
        enabled,
        reply: Some(tx),
    })?;
    rx.recv_timeout(std::time::Duration::from_secs(10))
        .map_err(|_| "Audio engine did not answer the exclusive request".to_string())?
}

#[tauri::command]
pub fn audio_exclusive_capability() -> mod_types::ExclusiveCapability {
    output::exclusive_capability()
}

#[tauri::command]
pub async fn audio_resolve_path(
    path: String,
    track_id: Option<i64>,
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<String, String> {
    resolve_audio_path(&path, track_id, &db, &sync_state).await
}

#[tauri::command]
pub async fn audio_get_stream_url(
    path: String,
    track_id: Option<i64>,
    db: State<'_, Database>,
    sync_state: State<'_, SyncState>,
) -> Result<String, String> {
    use rusqlite::OptionalExtension;

    let track_opt = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT id, path, source_type FROM tracks WHERE path = ?1",
            rusqlite::params![path],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|e| e.to_string())?
    };

    let (tid, _) = match track_opt {
        Some((db_id, db_path, _)) => (Some(db_id), db_path),
        None => (None, path.to_string()),
    };

    let server_url = sync_state.server_url.lock().unwrap().clone();
    let token = crate::sync::auth::get_access_token(&db)?
        .ok_or_else(|| "Not logged in to server".to_string())?;

    let server_track_id = match tid {
        Some(local_id) => {
            let conn = db.conn.lock().map_err(|e| e.to_string())?;
            crate::db::queries::get_server_id(&conn, &format!("lib_{}", local_id), "library_track")
                .map_err(|e| e.to_string())?
                .or_else(|| {
                    crate::db::queries::get_server_id(
                        &conn,
                        &format!("liked_{}", local_id),
                        "liked_track",
                    )
                    .ok()
                    .flatten()
                })
                .unwrap_or_else(|| local_id.to_string())
        }
        None => {
            if let Some(id) = track_id {
                id.to_string()
            } else {
                return Err("No track ID available".to_string());
            }
        }
    };

    // HTML5 <audio src="..."> elements cannot send custom Authorization headers,
    // so the short-lived stream token is passed as a query parameter. Never log
    // the returned URL or token.
    Ok(format!(
        "{}/api/tracks/{}/stream?token={}",
        server_url, server_track_id, token
    ))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct AudioCacheStats {
    pub total_bytes: u64,
    pub entry_count: u64,
    pub max_mb: u64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct AudioCacheClearResult {
    pub removed_count: u64,
    pub freed_bytes: u64,
}

fn scan_dir_bytes(dir: &std::path::Path) -> (u64, u64) {
    let mut total_bytes: u64 = 0;
    let mut count: u64 = 0;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                if let Ok(meta) = entry.metadata() {
                    total_bytes += meta.len();
                    count += 1;
                }
            }
        }
    }
    (total_bytes, count)
}

#[tauri::command]
pub fn audio_get_cache_stats(
    db: State<'_, Database>,
    app: tauri::AppHandle,
) -> Result<AudioCacheStats, String> {
    let max_bytes = AUDIO_CACHE_MAX_BYTES.load(std::sync::atomic::Ordering::Relaxed);
    let max_mb = max_bytes / (1024 * 1024);

    let mut total_bytes: u64 = 0;
    let mut entry_count: u64 = 0;

    if let Ok(dir) = audio_cache_dir(&app) {
        let (b, c) = scan_dir_bytes(&dir);
        total_bytes += b;
        entry_count += c;
    }
    if let Ok(app_dir) = app.path().app_data_dir() {
        let legacy_dir = app_dir.join("cache");
        if legacy_dir.exists() {
            let (b, c) = scan_dir_bytes(&legacy_dir);
            total_bytes += b;
            entry_count += c;
        }
    }

    // Reconcile DB index count if needed (best-effort)
    let _ = &db;

    Ok(AudioCacheStats {
        total_bytes,
        entry_count,
        max_mb,
    })
}

#[tauri::command]
pub fn audio_clear_cache(
    db: State<'_, Database>,
    app: tauri::AppHandle,
) -> Result<AudioCacheClearResult, String> {
    let mut removed_count: u64 = 0;
    let mut freed_bytes: u64 = 0;

    let mut clear_dir = |dir: &std::path::Path| {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    if std::fs::remove_file(&path).is_ok() {
                        removed_count += 1;
                        freed_bytes += size;
                    }
                }
            }
        }
    };

    if let Ok(dir) = audio_cache_dir(&app) {
        clear_dir(&dir);
    }
    if let Ok(app_dir) = app.path().app_data_dir() {
        let legacy_dir = app_dir.join("cache");
        if legacy_dir.exists() {
            clear_dir(&legacy_dir);
        }
    }

    if let Ok(conn) = db.conn.lock() {
        let _ = conn.execute(
            "UPDATE tracks SET local_src = NULL
             WHERE id IN (SELECT track_id FROM audio_cache_entries WHERE pinned = 0)",
            [],
        );
        let _ = conn.execute("DELETE FROM audio_cache_entries WHERE pinned = 0", []);
        // Also clear any legacy server cache local_src entries not yet tracked in audio_cache_entries
        let _ = conn.execute(
            "UPDATE tracks SET local_src = NULL
             WHERE source_type = 'server' AND local_src IS NOT NULL",
            [],
        );
    }

    Ok(AudioCacheClearResult {
        removed_count,
        freed_bytes,
    })
}

#[tauri::command]
pub fn audio_set_cache_limit(max_mb: u64, db: State<'_, Database>) -> Result<(), String> {
    let max_bytes = max_mb.saturating_mul(1024 * 1024);
    AUDIO_CACHE_MAX_BYTES.store(max_bytes, std::sync::atomic::Ordering::Relaxed);
    evict_audio_cache_if_needed(&db, None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static CACHE_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn make_temp_db(name: &str) -> (std::path::PathBuf, Database) {
        let dir = std::env::temp_dir().join(format!("audion_cache_test_{}_{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Database::new(&dir).unwrap();
        (dir, db)
    }

    fn insert_server_track(db: &Database, id: i64, local_src: &str) {
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO tracks (id, path, title, source_type, local_src, content_hash)
             VALUES (?1, ?2, ?3, 'server', ?4, ?5)",
            rusqlite::params![
                id,
                format!("music/{}.flac", id),
                format!("Track {}", id),
                local_src,
                format!("hash_{}", id)
            ],
        )
        .unwrap();
    }

    #[test]
    fn lru_eviction_removes_oldest_unpinned_and_protects_active_and_pinned() {
        let _guard = CACHE_TEST_LOCK.lock().unwrap();
        let prev = AUDIO_CACHE_MAX_BYTES.swap(250, std::sync::atomic::Ordering::Relaxed);
        let (dir, db) = make_temp_db("lru");

        let f1 = dir.join("1.flac");
        let f2 = dir.join("2.flac");
        let f3 = dir.join("3.flac");
        std::fs::write(&f1, vec![1u8; 100]).unwrap();
        std::fs::write(&f2, vec![2u8; 100]).unwrap();
        std::fs::write(&f3, vec![3u8; 100]).unwrap();

        insert_server_track(&db, 1, f1.to_str().unwrap());
        insert_server_track(&db, 2, f2.to_str().unwrap());
        insert_server_track(&db, 3, f3.to_str().unwrap());

        {
            let conn = db.conn.lock().unwrap();
            // Track 1: oldest, pinned (must NOT be evicted)
            conn.execute(
                "INSERT INTO audio_cache_entries (track_id, file_path, size_bytes, last_accessed, created_at, pinned)
                 VALUES (1, ?1, 100, 10, 10, 1)",
                rusqlite::params![f1.to_str().unwrap()],
            ).unwrap();
            // Track 2: oldest unpinned (MUST be evicted)
            conn.execute(
                "INSERT INTO audio_cache_entries (track_id, file_path, size_bytes, last_accessed, created_at, pinned)
                 VALUES (2, ?1, 100, 20, 20, 0)",
                rusqlite::params![f2.to_str().unwrap()],
            ).unwrap();
            // Track 3: newest unpinned + protected as active (total unpinned = 200 <= 250? Wait: 200 <= 250 so set limit 150)
            conn.execute(
                "INSERT INTO audio_cache_entries (track_id, file_path, size_bytes, last_accessed, created_at, pinned)
                 VALUES (3, ?1, 100, 30, 30, 0)",
                rusqlite::params![f3.to_str().unwrap()],
            ).unwrap();
        }
        AUDIO_CACHE_MAX_BYTES.store(150, std::sync::atomic::Ordering::Relaxed);

        evict_audio_cache_if_needed(&db, Some(3));

        assert!(f1.exists(), "pinned track 1 should remain");
        assert!(!f2.exists(), "oldest unpinned track 2 should be evicted");
        assert!(f3.exists(), "protected track 3 should remain");

        let conn = db.conn.lock().unwrap();
        let ls2: Option<String> = conn
            .query_row("SELECT local_src FROM tracks WHERE id = 2", [], |r| r.get(0))
            .unwrap();
        assert!(ls2.is_none(), "evicted track 2 local_src should be cleared");

        AUDIO_CACHE_MAX_BYTES.store(prev, std::sync::atomic::Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_local_src_cleanup_resets_db_and_cache_index() {
        let _guard = CACHE_TEST_LOCK.lock().unwrap();
        let (dir, db) = make_temp_db("stale");
        insert_server_track(&db, 42, "/missing/path/42.mp3");
        upsert_cache_entry(&db, 42, "/missing/path/42.mp3", 1024);

        clear_stale_local_src(&db, 42);

        let conn = db.conn.lock().unwrap();
        let ls: Option<String> = conn
            .query_row("SELECT local_src FROM tracks WHERE id = 42", [], |r| r.get(0))
            .unwrap();
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM audio_cache_entries WHERE track_id = 42",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(ls.is_none());
        assert_eq!(count, 0);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
