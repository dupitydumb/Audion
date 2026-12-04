use crate::audio::replaygain::{analyze_track_loudness, compute_album_loudness, TrackLoudnessResult};
use crate::db::Database;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

static REPLAYGAIN_CANCEL: AtomicBool = AtomicBool::new(false);
static REPLAYGAIN_RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackReplayGain {
    pub track_id: i64,
    pub track_db: Option<f32>,
    pub track_peak: Option<f32>,
    pub album_db: Option<f32>,
    pub album_peak: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReplayGainStats {
    pub total_local: usize,
    pub scanned_count: usize,
    pub unscanned_count: usize,
    pub is_scanning: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReplayGainProgressEvent {
    pub done: usize,
    pub total: usize,
    pub current_title: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReplayGainCompleteEvent {
    pub scanned: usize,
    pub failed: usize,
    pub cancelled: bool,
}

#[tauri::command]
pub fn get_replay_gain_stats(db: State<'_, Database>) -> Result<ReplayGainStats, String> {
    let conn = db.conn.lock().map_err(|_| "Database lock poisoned".to_string())?;
    let total_local: usize = conn
        .query_row(
            "SELECT COUNT(*) FROM tracks WHERE COALESCE(source_type, 'local') = 'local'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| e.to_string())? as usize;
    let scanned_count: usize = conn
        .query_row(
            "SELECT COUNT(*) FROM tracks WHERE COALESCE(source_type, 'local') = 'local' AND replay_gain_track_db IS NOT NULL",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| e.to_string())? as usize;

    Ok(ReplayGainStats {
        total_local,
        scanned_count,
        unscanned_count: total_local.saturating_sub(scanned_count),
        is_scanning: REPLAYGAIN_RUNNING.load(Ordering::Relaxed),
    })
}

#[tauri::command]
pub fn get_replay_gain_map(db: State<'_, Database>) -> Result<HashMap<i64, TrackReplayGain>, String> {
    let conn = db.conn.lock().map_err(|_| "Database lock poisoned".to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, replay_gain_track_db, replay_gain_track_peak, replay_gain_album_db, replay_gain_album_peak
             FROM tracks
             WHERE replay_gain_track_db IS NOT NULL",
        )
        .map_err(|e| e.to_string())?;

    let rows = stmt
        .query_map([], |r| {
            Ok(TrackReplayGain {
                track_id: r.get(0)?,
                track_db: r.get(1)?,
                track_peak: r.get(2)?,
                album_db: r.get(3)?,
                album_peak: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?;

    let mut map = HashMap::new();
    for row in rows.flatten() {
        map.insert(row.track_id, row);
    }
    Ok(map)
}

#[tauri::command]
pub fn cancel_replay_gain_scan() -> Result<(), String> {
    REPLAYGAIN_CANCEL.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub fn scan_replay_gain(
    scope: String,
    track_ids: Option<Vec<i64>>,
    album_id: Option<i64>,
    rescan: bool,
    app: AppHandle,
    db: State<'_, Database>,
) -> Result<usize, String> {
    if REPLAYGAIN_RUNNING.swap(true, Ordering::SeqCst) {
        return Err("ReplayGain scan is already running".to_string());
    }
    REPLAYGAIN_CANCEL.store(false, Ordering::SeqCst);

    let targets: Vec<(i64, String, String, Option<i64>)> = {
        let conn = db.conn.lock().map_err(|e| {
            REPLAYGAIN_RUNNING.store(false, Ordering::SeqCst);
            e.to_string()
        })?;
        match scope.as_str() {
            "album" => {
                let aid = album_id.ok_or_else(|| {
                    REPLAYGAIN_RUNNING.store(false, Ordering::SeqCst);
                    "album_id required for album scope".to_string()
                })?;
                let mut stmt = conn
                    .prepare("SELECT id, path, COALESCE(title, path), album_id FROM tracks WHERE album_id = ?1 AND COALESCE(source_type, 'local') = 'local'")
                    .map_err(|e| e.to_string())?;
                let res = stmt
                    .query_map([aid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                    .map_err(|e| e.to_string())?
                    .filter_map(|r| r.ok())
                    .collect();
                res
            }
            "tracks" => {
                let ids = track_ids.unwrap_or_default();
                let mut out = Vec::new();
                let mut stmt = conn
                    .prepare("SELECT id, path, COALESCE(title, path), album_id FROM tracks WHERE id = ?1 AND COALESCE(source_type, 'local') = 'local'")
                    .map_err(|e| e.to_string())?;
                for id in ids {
                    if let Ok(row) = stmt.query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))) {
                        out.push(row);
                    }
                }
                out
            }
            _ => {
                let sql = if rescan {
                    "SELECT id, path, COALESCE(title, path), album_id FROM tracks WHERE COALESCE(source_type, 'local') = 'local'"
                } else {
                    "SELECT id, path, COALESCE(title, path), album_id FROM tracks WHERE COALESCE(source_type, 'local') = 'local' AND replay_gain_track_db IS NULL"
                };
                let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
                let res = stmt
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                    .map_err(|e| e.to_string())?
                    .filter_map(|r| r.ok())
                    .collect();
                res
            }
        }
    };

    let total = targets.len();
    if total == 0 {
        REPLAYGAIN_RUNNING.store(false, Ordering::SeqCst);
        let _ = app.emit(
            "replaygain://complete",
            ReplayGainCompleteEvent {
                scanned: 0,
                failed: 0,
                cancelled: false,
            },
        );
        return Ok(0);
    }

    let db_conn = Arc::clone(&db.conn);
    std::thread::Builder::new()
        .name("replaygain-scanner".to_string())
        .spawn(move || {
            let mut scanned = 0usize;
            let mut failed = 0usize;
            let mut cancelled = false;
            let mut album_groups: HashMap<i64, Vec<(i64, TrackLoudnessResult)>> = HashMap::new();

            for (idx, (track_id, path, title, alb_id)) in targets.into_iter().enumerate() {
                if REPLAYGAIN_CANCEL.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }
                let _ = app.emit(
                    "replaygain://progress",
                    ReplayGainProgressEvent {
                        done: idx,
                        total,
                        current_title: title,
                    },
                );

                match analyze_track_loudness(&path) {
                    Ok(res) => {
                        if let Ok(conn) = db_conn.lock() {
                            let _ = conn.execute(
                                "UPDATE tracks SET replay_gain_track_db = ?1, replay_gain_track_peak = ?2 WHERE id = ?3",
                                rusqlite::params![res.track_db, res.track_peak, track_id],
                            );
                        }
                        if let Some(aid) = alb_id {
                            album_groups.entry(aid).or_default().push((track_id, res));
                        }
                        scanned += 1;
                    }
                    Err(e) => {
                        tracing::warn!("[ReplayGain] Failed to analyze '{}': {}", path, e);
                        failed += 1;
                    }
                }
            }

            if !cancelled {
                for (_aid, items) in album_groups {
                    let results: Vec<TrackLoudnessResult> =
                        items.iter().map(|(_, r)| r.clone()).collect();
                    if let Some(alb) = compute_album_loudness(&results) {
                        if let Ok(conn) = db_conn.lock() {
                            for (tid, _) in items {
                                let _ = conn.execute(
                                    "UPDATE tracks SET replay_gain_album_db = ?1, replay_gain_album_peak = ?2 WHERE id = ?3",
                                    rusqlite::params![alb.album_db, alb.album_peak, tid],
                                );
                            }
                        }
                    }
                }
            }

            REPLAYGAIN_RUNNING.store(false, Ordering::SeqCst);
            let _ = app.emit(
                "replaygain://complete",
                ReplayGainCompleteEvent {
                    scanned,
                    failed,
                    cancelled,
                },
            );
        })
        .map_err(|e| {
            REPLAYGAIN_RUNNING.store(false, Ordering::SeqCst);
            format!("Failed to spawn ReplayGain scanner: {}", e)
        })?;

    Ok(total)
}
