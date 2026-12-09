// Sync module — handles synchronization between client and server
//
// Architecture:
// - auth.rs: Token management, authenticated HTTP requests
// - mod.rs:  SyncService (queue processing, push/pull, merge logic)

pub mod auth;
pub mod provider;

use crate::db::queries::{self, SyncQueueEntry};
use crate::db::Database;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::sleep;
use futures::StreamExt;
use tauri::Emitter;

// ─── Constants ───────────────────────────────────────────────────────────────

/// The sync server URL. Update this to your deployed server URL.
/// During development, use localhost or a tunnel.
pub const DEFAULT_SERVER_URL: &str = "https://api.audionplayer.com";

/// Max retry count before skipping a sync queue entry.
const MAX_RETRY_COUNT: i32 = 10;

/// Max changes per push request to avoid Cloudflare Worker timeouts.
const PUSH_CHUNK_SIZE: usize = 500;

/// Play history pull page size (matches the server's max of 1000).
const HISTORY_PAGE_LIMIT: usize = 500;

/// How far back the first history pull reaches. Older plays stay on the server
/// until the client is reset; the stats UI only needs the current month.
const HISTORY_BACKFILL_DAYS: i64 = 365;

/// Max pull-only pages drained after the local push loop. The server keeps at
/// most 2000 change-log rows per user (~4 pages of 500), so this is ample.
const MAX_PULL_PAGES: usize = 50;

/// Meta key/version for the one-time library-track backfill. Devices that
/// synced while library_track changes were ignored have a gap behind their cursor.
const LIBRARY_BACKFILL_META: &str = "library_delta_import_version";
const LIBRARY_BACKFILL_VERSION: &str = "1";

// ─── Types ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncStatus {
    pub is_syncing: bool,
    pub last_sync_at: Option<String>,
    pub pending_changes: i64,
    pub last_error: Option<String>,
}

/// Progress event emitted to the frontend during sync.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncProgress {
    pub phase: String,
    pub message: String,
    pub current: usize,
    pub total: usize,
}

#[derive(Debug, Serialize, Deserialize)]
struct SyncPushRequest {
    cursor: i64,
    #[serde(rename = "deviceId")]
    device_id: String,
    #[serde(rename = "idempotencyKey", skip_serializing_if = "Option::is_none")]
    idempotency_key: Option<String>,
    changes: Vec<ClientChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ClientChange {
    #[serde(rename = "entityType")]
    entity_type: String,
    #[serde(rename = "entityId")]
    entity_id: String,
    operation: String,
    payload: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct SyncPushResponse {
    #[serde(rename = "newCursor")]
    new_cursor: i64,
    #[serde(rename = "serverChanges", default)]
    server_changes: Vec<ServerChange>,
    #[serde(rename = "hasMore", default)]
    has_more: bool,
    #[serde(default)]
    conflicts: Vec<ServerChange>,
    errors: Option<Vec<serde_json::Value>>,
    #[serde(rename = "cursorExpired", alias = "cursor_expired", default)]
    cursor_expired: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct ServerChange {
    #[serde(rename = "entityType")]
    entity_type: String,
    #[serde(rename = "entityId")]
    entity_id: String,
    operation: String,
    payload: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct SyncHistoryResponse {
    #[serde(default)]
    items: Vec<SyncHistoryItem>,
    #[serde(rename = "nextCursor")]
    next_cursor: i64,
    #[serde(rename = "hasMore", default)]
    has_more: bool,
}

#[derive(Debug, Deserialize)]
struct SyncHistoryItem {
    id: String,
    #[serde(rename = "trackHash", default)]
    track_hash: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    artist: Option<String>,
    #[serde(default)]
    album: Option<String>,
    #[serde(default)]
    duration: Option<i64>,
    #[serde(rename = "durationPlayed", default)]
    duration_played: Option<i64>,
    #[serde(rename = "sourceType", default)]
    source_type: Option<String>,
    #[serde(rename = "externalId", default)]
    external_id: Option<String>,
    #[serde(rename = "playedAt", default)]
    played_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SyncFullResponse {
    cursor: i64,
    playlists: Vec<serde_json::Value>,
    #[serde(rename = "deletedPlaylistIds", default)]
    deleted_playlist_ids: Vec<String>,
    #[serde(rename = "likedTracks")]
    liked_tracks: Vec<serde_json::Value>,
    #[serde(rename = "libraryTracks")]
    library_tracks: Vec<serde_json::Value>,
    settings: Option<serde_json::Value>,
    usage: Option<serde_json::Value>,
    limits: Option<serde_json::Value>,
}

// ─── SyncState (shared, managed by Tauri) ───────────────────────────────────

#[derive(Clone)]
pub struct SyncState {
    pub is_syncing: Arc<AtomicBool>,
    pub server_url: Arc<Mutex<String>>,
    pub app_handle: Option<tauri::AppHandle>,
    pub provider_mode: Arc<Mutex<crate::sync::provider::ProviderMode>>,
    pub sse_join_handle: Arc<Mutex<Option<tauri::async_runtime::JoinHandle<()>>>>,
    pub is_connected: Arc<AtomicBool>,
    pub db: Database,
}

impl SyncState {
    pub fn new(db: Database) -> Self {
        Self {
            is_syncing: Arc::new(AtomicBool::new(false)),
            server_url: Arc::new(Mutex::new(DEFAULT_SERVER_URL.to_string())),
            app_handle: None,
            provider_mode: Arc::new(Mutex::new(crate::sync::provider::ProviderMode::Local)),
            sse_join_handle: Arc::new(Mutex::new(None)),
            is_connected: Arc::new(AtomicBool::new(false)),
            db,
        }
    }

    pub fn new_with_handle(handle: tauri::AppHandle, db: Database) -> Self {
        Self {
            is_syncing: Arc::new(AtomicBool::new(false)),
            server_url: Arc::new(Mutex::new(DEFAULT_SERVER_URL.to_string())),
            app_handle: Some(handle),
            provider_mode: Arc::new(Mutex::new(crate::sync::provider::ProviderMode::Local)),
            sse_join_handle: Arc::new(Mutex::new(None)),
            is_connected: Arc::new(AtomicBool::new(false)),
            db,
        }
    }

    pub fn active_provider(&self) -> crate::sync::provider::ProviderEnum {
        let mode = *self.provider_mode.lock().unwrap();
        match mode {
            crate::sync::provider::ProviderMode::Local => {
                crate::sync::provider::ProviderEnum::Local(crate::sync::provider::LocalProvider {
                    db: self.db.clone(),
                    server_url: self.server_url.lock().unwrap().clone(),
                })
            }
            crate::sync::provider::ProviderMode::Server => {
                crate::sync::provider::ProviderEnum::Server(crate::sync::provider::ServerProvider {
                    db: self.db.clone(),
                    server_url: self.server_url.lock().unwrap().clone(),
                })
            }
        }
    }
}

/// Emit a progress event to the frontend (if AppHandle is available).
fn emit_progress(sync_state: &SyncState, phase: &str, message: &str, current: usize, total: usize) {
    tracing::info!("[sync:{}] {}/{} — {}", phase, current, total, message);
    if let Some(handle) = &sync_state.app_handle {
        let _ = handle.emit(
            "sync://progress",
            SyncProgress {
                phase: phase.to_string(),
                message: message.to_string(),
                current,
                total,
            },
        );
    }
}

// ─── Sync Service ───────────────────────────────────────────────────────────

/// Get the current sync status.
pub fn get_sync_status(db: &Database, sync_state: &SyncState) -> Result<SyncStatus, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;

    let pending =
        queries::get_pending_sync_queue_count(&conn, MAX_RETRY_COUNT).map_err(|e| e.to_string())?;

    let last_sync_at = queries::get_sync_meta(&conn, "last_sync_at").map_err(|e| e.to_string())?;

    let last_error = queries::get_sync_meta(&conn, "last_sync_error").map_err(|e| e.to_string())?;

    Ok(SyncStatus {
        is_syncing: sync_state.is_syncing.load(Ordering::Relaxed),
        last_sync_at,
        pending_changes: pending,
        last_error,
    })
}

/// Perform a delta sync: push local changes, pull remote changes.
pub async fn perform_sync(db: &Database, sync_state: &SyncState) -> Result<SyncStatus, String> {
    // Prevent concurrent syncs
    if sync_state
        .is_syncing
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("Sync already in progress".to_string());
    }

    let result = perform_sync_inner(db, sync_state).await;

    sync_state.is_syncing.store(false, Ordering::SeqCst);

    if result.is_err() {
        let e = result.unwrap_err();
        tracing::error!("Sync failed: {}", e);
        if let Ok(conn) = db.conn.lock() {
            let _ = queries::set_sync_meta(&conn, "last_sync_error", &e);
        }
        return Err(e);
    }

    let mut status = result.unwrap();

    // On success — clear last error and update last_sync_at
    if let Ok(conn) = db.conn.lock() {
        let _ = queries::delete_sync_meta(&conn, "last_sync_error");
        let now = chrono_now();
        let _ = queries::set_sync_meta(&conn, "last_sync_at", &now);
        status.last_sync_at = Some(now);
    }

    status.is_syncing = false;
    Ok(status)
}

#[derive(Debug, Clone)]
struct CoalescedQueueItem {
    entity_type: String,
    entity_id: String,
    operation: String,
    payload: Option<String>,
    queue_ids: Vec<i64>,
}

struct CoalescedQueueResult {
    items: Vec<CoalescedQueueItem>,
    dropped_queue_ids: Vec<i64>,
}

fn entity_sync_priority(entity_type: &str) -> u8 {
    match entity_type {
        "playlist" => 0,
        "library_track" => 1,
        "playlist_track" => 2,
        "liked_track" => 3,
        "settings" => 4,
        "play_history" => 5,
        _ => 6,
    }
}

fn merge_json_payloads(base: Option<&str>, overlay: Option<&str>) -> Option<String> {
    match (base, overlay) {
        (_, None) => base.map(|s| s.to_string()),
        (None, Some(o)) => Some(o.to_string()),
        (Some(b), Some(o)) => {
            if let (Ok(serde_json::Value::Object(mut base_map)), Ok(serde_json::Value::Object(overlay_map))) =
                (serde_json::from_str::<serde_json::Value>(b), serde_json::from_str::<serde_json::Value>(o))
            {
                for (k, v) in overlay_map {
                    base_map.insert(k, v);
                }
                serde_json::to_string(&serde_json::Value::Object(base_map)).ok().or_else(|| Some(o.to_string()))
            } else {
                Some(o.to_string())
            }
        }
    }
}

fn is_entity_previously_synced(
    conn: &rusqlite::Connection,
    entity_type: &str,
    local_entity_id: &str,
) -> bool {
    match entity_type {
        "playlist" => {
            let raw_id = local_entity_id.strip_prefix("local_").unwrap_or(local_entity_id);
            queries::get_server_id(conn, raw_id, "playlist")
                .ok()
                .flatten()
                .is_some()
        }
        "playlist_track" => {
            let stripped = local_entity_id.strip_prefix("local_").unwrap_or(local_entity_id);
            queries::get_server_id(conn, stripped, "playlist_track")
                .ok()
                .flatten()
                .is_some()
        }
        "liked_track" => {
            let stripped = local_entity_id
                .strip_prefix("local_liked_")
                .unwrap_or_else(|| local_entity_id.strip_prefix("local_").unwrap_or(local_entity_id));
            let key = format!("liked_{}", stripped);
            queries::get_server_id(conn, &key, "liked_track")
                .ok()
                .flatten()
                .is_some()
        }
        "library_track" => {
            let stripped = local_entity_id
                .strip_prefix("local_lib_")
                .unwrap_or_else(|| local_entity_id.strip_prefix("local_").unwrap_or(local_entity_id));
            let key = format!("lib_{}", stripped);
            queries::get_server_id(conn, &key, "library_track")
                .ok()
                .flatten()
                .is_some()
        }
        _ => true,
    }
}

/// Coalesce sync_queue entries while preserving queue order and parent-before-child ordering.
/// - `create` + `update` -> `create` (with merged payload)
/// - `create` + `delete` -> dropped if the entity was never synced to the server
/// - Parent `playlist` is stably ordered before child `playlist_track`
fn coalesce_sync_queue(
    entries: &[SyncQueueEntry],
    synced_keys: &std::collections::HashSet<(String, String)>,
) -> CoalescedQueueResult {
    let mut items: Vec<Option<CoalescedQueueItem>> = Vec::new();
    let mut index_by_key: std::collections::HashMap<(String, String), usize> =
        std::collections::HashMap::new();
    let mut dropped_queue_ids: Vec<i64> = Vec::new();

    for entry in entries {
        let key = (entry.entity_type.clone(), entry.entity_id.clone());
        if let Some(&idx) = index_by_key.get(&key) {
            if let Some(existing) = items[idx].as_mut() {
                existing.queue_ids.push(entry.id);
                match (existing.operation.as_str(), entry.operation.as_str()) {
                    ("create", "update") => {
                        existing.payload =
                            merge_json_payloads(existing.payload.as_deref(), entry.payload.as_deref());
                    }
                    ("create", "delete") => {
                        if !synced_keys.contains(&key) {
                            dropped_queue_ids.extend(existing.queue_ids.iter().copied());
                            items[idx] = None;
                            index_by_key.remove(&key);
                        } else {
                            existing.operation = "delete".to_string();
                            existing.payload = entry.payload.clone();
                        }
                    }
                    ("update", "update") => {
                        existing.payload =
                            merge_json_payloads(existing.payload.as_deref(), entry.payload.as_deref());
                    }
                    (_, op) => {
                        existing.operation = op.to_string();
                        if entry.payload.is_some() {
                            existing.payload = entry.payload.clone();
                        }
                    }
                }
                continue;
            }
        }

        let idx = items.len();
        index_by_key.insert(key, idx);
        items.push(Some(CoalescedQueueItem {
            entity_type: entry.entity_type.clone(),
            entity_id: entry.entity_id.clone(),
            operation: entry.operation.clone(),
            payload: entry.payload.clone(),
            queue_ids: vec![entry.id],
        }));
    }

    let mut coalesced: Vec<CoalescedQueueItem> = items.into_iter().flatten().collect();
    // Stable sort ensures parent `playlist` precedes child `playlist_track` while preserving queue order.
    coalesced.sort_by_key(|item| entity_sync_priority(&item.entity_type));

    CoalescedQueueResult {
        items: coalesced,
        dropped_queue_ids,
    }
}

fn compute_batch_idempotency_key(
    device_id: &str,
    cursor: i64,
    queue_ids: &[i64],
    changes: &[ClientChange],
) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(device_id.as_bytes());
    hasher.update(b":");
    hasher.update(cursor.to_le_bytes());
    for id in queue_ids {
        hasher.update(b":");
        hasher.update(id.to_le_bytes());
    }
    if queue_ids.is_empty() {
        if let Ok(json) = serde_json::to_vec(changes) {
            hasher.update(&json);
        }
    }
    let digest = hasher.finalize();
    format!("{}-{:x}", device_id, digest)
}

fn partition_batch_errors(
    batch_items: &[(CoalescedQueueItem, ClientChange)],
    errors: Option<&[serde_json::Value]>,
) -> (Vec<i64>, Vec<i64>) {
    let mut failed_indices = std::collections::HashSet::new();
    if let Some(errs) = errors {
        for err in errs {
            if let Some(idx) = err.get("index").and_then(|v| v.as_u64()) {
                if (idx as usize) < batch_items.len() {
                    failed_indices.insert(idx as usize);
                }
            } else if let (Some(et), Some(eid)) = (
                err.get("entityType").and_then(|v| v.as_str()),
                err.get("entityId").and_then(|v| v.as_str()),
            ) {
                for (i, (_, change)) in batch_items.iter().enumerate() {
                    if change.entity_type == et && change.entity_id == eid {
                        failed_indices.insert(i);
                    }
                }
            }
        }
    }

    let mut confirmed_ids = Vec::new();
    let mut failed_ids = Vec::new();
    for (i, (item, _)) in batch_items.iter().enumerate() {
        if failed_indices.contains(&i) {
            failed_ids.extend(item.queue_ids.iter().copied());
        } else {
            confirmed_ids.extend(item.queue_ids.iter().copied());
        }
    }
    (confirmed_ids, failed_ids)
}

async fn perform_sync_inner(db: &Database, sync_state: &SyncState) -> Result<SyncStatus, String> {
    let server_url = sync_state.server_url.lock().unwrap().clone();

    emit_progress(sync_state, "sync", "Reading pending changes...", 0, 0);

    // 1. Read sync queue
    let queue_entries = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        queries::get_sync_queue(&conn).map_err(|e| e.to_string())?
    };

    // Filter out entries that have exceeded max retries
    let sendable: Vec<SyncQueueEntry> = queue_entries
        .into_iter()
        .filter(|e| e.retry_count < MAX_RETRY_COUNT)
        .collect();

    // 2. Coalesce in queue order (create+update -> create, create+delete -> drop if never synced,
    //    parent playlist before child playlist_track)
    let coalesced = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let mut synced_keys = std::collections::HashSet::new();
        for entry in &sendable {
            if is_entity_previously_synced(&conn, &entry.entity_type, &entry.entity_id) {
                synced_keys.insert((entry.entity_type.clone(), entry.entity_id.clone()));
            }
        }
        let result = coalesce_sync_queue(&sendable, &synced_keys);
        if !result.dropped_queue_ids.is_empty() {
            queries::delete_sync_queue_entries(&conn, &result.dropped_queue_ids)
                .map_err(|e| e.to_string())?;
        }
        result.items
    };

    let device_id = auth::get_or_create_device_id(db)?;

    // Translate local IDs to server UUIDs
    let prepared_items: Vec<(CoalescedQueueItem, ClientChange)> = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        coalesced
            .into_iter()
            .map(|item| {
                let mut payload: serde_json::Value = item
                    .payload
                    .as_ref()
                    .and_then(|p| serde_json::from_str(p).ok())
                    .unwrap_or(serde_json::Value::Object(serde_json::Map::new()));

                let server_entity_id =
                    translate_entity_id(&conn, &item.entity_type, &item.entity_id, &mut payload);

                let change = ClientChange {
                    entity_type: item.entity_type.clone(),
                    entity_id: server_entity_id,
                    operation: item.operation.clone(),
                    payload,
                };
                (item, change)
            })
            .collect()
    };

    // 3. Push in chunks (or send a single pull-only push if there are no local changes)
    let total_changes = prepared_items.len();
    let batches: Vec<&[(CoalescedQueueItem, ClientChange)]> = if prepared_items.is_empty() {
        vec![&[]]
    } else {
        prepared_items.chunks(PUSH_CHUNK_SIZE).collect()
    };
    let total_batches = batches.len();

    emit_progress(
        sync_state,
        "sync",
        &format!("Pushing {} changes to server...", total_changes),
        0,
        total_changes,
    );

    let mut sent_changes = 0usize;
    for (batch_idx, batch) in batches.into_iter().enumerate() {
        let cursor = auth::get_sync_cursor(db)?;
        let changes: Vec<ClientChange> = batch.iter().map(|(_, c)| c.clone()).collect();
        let batch_queue_ids: Vec<i64> = batch
            .iter()
            .flat_map(|(item, _)| item.queue_ids.iter().copied())
            .collect();
        let idempotency_key = if changes.is_empty() {
            None
        } else {
            Some(compute_batch_idempotency_key(
                &device_id,
                cursor,
                &batch_queue_ids,
                &changes,
            ))
        };

        let push_body = SyncPushRequest {
            cursor,
            device_id: device_id.clone(),
            idempotency_key,
            changes,
        };

        let body_json = serde_json::to_string(&push_body)
            .map_err(|e| format!("Failed to serialize batch {}: {}", batch_idx + 1, e))?;

        let resp_body =
            auth::authenticated_request(db, &server_url, "POST", "/sync/push", Some(&body_json))
                .await?;
        let response: SyncPushResponse = serde_json::from_str(&resp_body).map_err(|e| {
            format!(
                "Failed to parse sync push response (batch {}/{}): {} — Raw body: {}",
                batch_idx + 1,
                total_batches,
                e,
                resp_body
            )
        })?;

        if response.cursor_expired == Some(true) {
            tracing::warn!("Server reported cursor_expired=true — triggering full sync");
            return Box::pin(perform_full_sync_inner(db, sync_state)).await;
        }

        if let Some(ref errs) = response.errors {
            if !errs.is_empty() {
                tracing::warn!(
                    "Sync push batch {}/{} reported {} item errors: {:?}",
                    batch_idx + 1,
                    total_batches,
                    errs.len(),
                    errs
                );
            }
        }

        let (confirmed_ids, failed_ids) =
            partition_batch_errors(batch, response.errors.as_deref());

        emit_progress(
            sync_state,
            "sync",
            &format!("Applying {} server changes...", response.server_changes.len()),
            sent_changes,
            total_changes.max(1),
        );

        // Apply confirmed deletions, retry increments, cursor update, and server changes atomically
        {
            let conn = db.conn.lock().map_err(|e| e.to_string())?;
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            queries::delete_sync_queue_entries(&tx, &confirmed_ids).map_err(|e| e.to_string())?;
            queries::increment_sync_retry(&tx, &failed_ids).map_err(|e| e.to_string())?;
            queries::set_sync_meta(&tx, "sync_cursor", &response.new_cursor.to_string())
                .map_err(|e| e.to_string())?;
            apply_server_changes_with_conn(&tx, &response.server_changes)?;
            tx.commit().map_err(|e| e.to_string())?;
        }

        if !response.conflicts.is_empty() {
            tracing::warn!(
                "Sync returned {} conflicts (auto-resolved with server-wins)",
                response.conflicts.len()
            );
        }

        sent_changes += batch.len();
    }

    // A push/pull response contains at most one page of server changes. Keep
    // pulling until hasMore is false so one manual sync always catches up.
    for page in 0..MAX_PULL_PAGES {
        let cursor = auth::get_sync_cursor(db)?;
        let push_body = SyncPushRequest {
            cursor,
            device_id: device_id.clone(),
            idempotency_key: None,
            changes: Vec::new(),
        };
        let body_json = serde_json::to_string(&push_body)
            .map_err(|e| format!("Failed to serialize pull page: {}", e))?;
        let resp_body =
            auth::authenticated_request(db, &server_url, "POST", "/sync/push", Some(&body_json))
                .await?;
        let response: SyncPushResponse = serde_json::from_str(&resp_body).map_err(|e| {
            format!(
                "Failed to parse pull page response: {} — Raw body: {}",
                e, resp_body
            )
        })?;

        if response.cursor_expired == Some(true) {
            tracing::warn!("Server reported cursor_expired=true during pull — triggering full sync");
            return Box::pin(perform_full_sync_inner(db, sync_state)).await;
        }

        let advanced = response.new_cursor != cursor || !response.server_changes.is_empty();
        {
            let conn = db.conn.lock().map_err(|e| e.to_string())?;
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            queries::set_sync_meta(&tx, "sync_cursor", &response.new_cursor.to_string())
                .map_err(|e| e.to_string())?;
            apply_server_changes_with_conn(&tx, &response.server_changes)?;
            tx.commit().map_err(|e| e.to_string())?;
        }

        if !response.has_more || !advanced {
            break;
        }
        if page + 1 == MAX_PULL_PAGES {
            tracing::warn!(
                "Stopped draining server changes after {} pages",
                MAX_PULL_PAGES
            );
        }
    }

    // One-time recovery for devices whose cursor already moved past
    // library_track changes under the old no-op handler.
    if let Err(e) = backfill_library_tracks_once(db, sync_state).await {
        tracing::warn!("Library track backfill failed (will retry next sync): {}", e);
    }

    // Play history uses a separate cursor; a failure must not fail the sync.
    if let Err(e) = pull_play_history(db, sync_state).await {
        tracing::warn!("Play history pull failed (will retry next sync): {}", e);
    }

    get_sync_status(db, sync_state)
}

/// Perform an initial full sync (first login on a new device).
pub async fn perform_full_sync(
    db: &Database,
    sync_state: &SyncState,
) -> Result<SyncStatus, String> {
    if sync_state
        .is_syncing
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("Sync already in progress".to_string());
    }

    let result = perform_full_sync_inner(db, sync_state).await;

    sync_state.is_syncing.store(false, Ordering::SeqCst);

    if result.is_err() {
        let e = result.unwrap_err();
        tracing::error!("Full sync failed: {}", e);
        if let Ok(conn) = db.conn.lock() {
            let _ = queries::set_sync_meta(&conn, "last_sync_error", &e);
        }
        return Err(e);
    }

    let mut status = result.unwrap();

    // On success — clear last error and update last_sync_at
    if let Ok(conn) = db.conn.lock() {
        let _ = queries::delete_sync_meta(&conn, "last_sync_error");
        let now = chrono_now();
        let _ = queries::set_sync_meta(&conn, "last_sync_at", &now);
        status.last_sync_at = Some(now);
    }

    status.is_syncing = false;
    Ok(status)
}

async fn perform_full_sync_inner(
    db: &Database,
    sync_state: &SyncState,
) -> Result<SyncStatus, String> {
    // ── Step 1: Pull existing data from server ──────────────────────────
    emit_progress(sync_state, "pull", "Downloading data from server...", 0, 0);

    let server_url = sync_state.server_url.lock().unwrap().clone();
    let resp_body = auth::authenticated_request(db, &server_url, "GET", "/sync/full", None).await?;
    let response: SyncFullResponse = serde_json::from_str(&resp_body)
        .map_err(|e| format!("Failed to parse full sync response: {} — Raw body: {}", e, resp_body))?;

    tracing::info!(
        "Full sync pull: {} playlists, {} liked tracks, {} library tracks, cursor={}",
        response.playlists.len(),
        response.liked_tracks.len(),
        response.library_tracks.len(),
        response.cursor,
    );

    // Apply server data to local DB
    if let Some(settings) = &response.settings {
        apply_settings_from_server(db, settings)?;
    }

    // Apply playlists (with their tracks) from server
    apply_full_sync_playlists(db, &response.playlists, &response.deleted_playlist_ids, sync_state)?;

    // Apply liked tracks from server
    apply_full_sync_liked_tracks(db, &response.liked_tracks, sync_state)?;

    // Apply library tracks from server
    apply_full_sync_library_tracks(db, &response.library_tracks, sync_state)?;

    // Set cursor to server's current value
    auth::set_sync_cursor(db, response.cursor)?;

    // ── Step 2: Push local data to server ───────────────────────────────
    // On first sync, we need to upload existing local playlists, liked tracks,
    // and the full track library so they are available on other devices.
    emit_progress(
        sync_state,
        "push",
        "Preparing local data for upload...",
        0,
        0,
    );
    push_local_data_to_server(db, sync_state).await?;

    // Pull account-wide listening history so stats include other devices.
    if let Err(e) = pull_play_history(db, sync_state).await {
        tracing::warn!("Play history pull failed (will retry next sync): {}", e);
    }

    emit_progress(sync_state, "done", "Sync complete!", 1, 1);

    // Mark full sync as completed; the full response already imported the
    // account library, so the delta backfill is not needed on this device.
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let _ = queries::set_sync_meta(&conn, "full_sync_done", "true");
        let _ = queries::set_sync_meta(&conn, LIBRARY_BACKFILL_META, LIBRARY_BACKFILL_VERSION);
    }

    get_sync_status(db, sync_state)
}

/// Push all local playlists, liked tracks, and the full track library to the server.
/// Called during initial full sync so existing data is uploaded.
/// Guarded: skips if initial push was already completed.
async fn push_local_data_to_server(db: &Database, sync_state: &SyncState) -> Result<(), String> {
    // Skip if we already completed the initial push
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        if let Some(v) =
            queries::get_sync_meta(&conn, "full_sync_done").map_err(|e| e.to_string())?
        {
            if v == "true" {
                tracing::info!(
                    "Initial push already completed, skipping push_local_data_to_server"
                );
                return Ok(());
            }
        }
    }

    let server_url = sync_state.server_url.lock().unwrap().clone();

    // 1. Gather local playlists + their tracks
    let playlist_tracks_map = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let playlists = queries::get_all_playlists(&conn).map_err(|e| e.to_string())?;

        let mut playlist_tracks_map: Vec<(queries::Playlist, Vec<queries::Track>)> = Vec::new();
        for pl in &playlists {
            let tracks = queries::get_playlist_tracks(&conn, pl.id).map_err(|e| e.to_string())?;
            playlist_tracks_map.push((pl.clone(), tracks));
        }

        playlist_tracks_map
    };

    // 2. Build changes list
    let mut changes: Vec<ClientChange> = Vec::new();

    // Playlists
    for (playlist, tracks) in &playlist_tracks_map {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let playlist_local_id = playlist.id.to_string();

        // Skip if this playlist was already mapped (cloud server sync or self-hosted Subsonic)
        let existing = queries::get_server_id(&conn, &playlist_local_id, "playlist").unwrap_or(None);
        let is_subsonic = queries::get_server_id(&conn, &playlist_local_id, "subsonic_playlist")
            .unwrap_or(None)
            .is_some();
        if existing.is_some() || is_subsonic {
            continue;
        }

        let playlist_server_id =
            queries::get_or_create_server_id(&conn, &playlist_local_id, "playlist")
                .map_err(|e| e.to_string())?;
        // Also store on the playlists table for apply_server_changes lookups
        let _ = queries::set_playlist_server_id(&conn, playlist.id, &playlist_server_id);
        drop(conn);

        changes.push(ClientChange {
            entity_type: "playlist".to_string(),
            entity_id: playlist_server_id.clone(),
            operation: "create".to_string(),
            payload: serde_json::json!({
                "name": playlist.name,
                "coverUrl": playlist.cover_url,
                "createdAt": playlist.created_at,
            }),
        });

        // Tracks in this playlist
        for (position, track) in tracks.iter().enumerate() {
            let track_hash = build_track_hash(track);
            let pt_local_id = format!("{}_{}", playlist.id, track.id);
            let conn = db.conn.lock().map_err(|e| e.to_string())?;
            let pt_server_id =
                queries::get_or_create_server_id(&conn, &pt_local_id, "playlist_track")
                    .map_err(|e| e.to_string())?;
            drop(conn);

            changes.push(ClientChange {
                entity_type: "playlist_track".to_string(),
                entity_id: pt_server_id,
                operation: "create".to_string(),
                payload: serde_json::json!({
                    "playlistId": playlist_server_id,
                    "trackHash": track_hash,
                    "position": position,
                    "title": track.title,
                    "artist": track.artist,
                    "album": track.album,
                    "duration": track.duration,
                    "externalId": track.external_id,
                    "sourceType": track.source_type,
                    "coverUrl": track.cover_url,
                }),
            });
        }
    }

    // Liked tracks
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let liked_tracks = queries::get_liked_tracks(&conn).map_err(|e| e.to_string())?;
        for track in &liked_tracks {
            if track.path.starts_with("sync://") || track.source_type.as_deref() == Some("subsonic") {
                continue;
            }

            let track_hash = build_track_hash(track);
            let liked_local_id = format!("liked_{}", track.id);
            
            let existing = queries::get_server_id(&conn, &liked_local_id, "liked_track").unwrap_or(None);
            if existing.is_some() {
                continue;
            }
            let liked_server_id =
                queries::get_or_create_server_id(&conn, &liked_local_id, "liked_track")
                    .map_err(|e| e.to_string())?;

            changes.push(ClientChange {
                entity_type: "liked_track".to_string(),
                entity_id: liked_server_id,
                operation: "create".to_string(),
                payload: serde_json::json!({
                    "trackHash": track_hash,
                    "title": track.title,
                    "artist": track.artist,
                    "album": track.album,
                    "duration": track.duration,
                    "externalId": track.external_id,
                    "sourceType": track.source_type,
                    "coverUrl": track.cover_url,
                }),
            });
        }
    }

    // Full track library
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let all_tracks = queries::get_all_tracks_lightweight(&conn).map_err(|e| e.to_string())?;
        for track in &all_tracks {
            if track.path.starts_with("sync://") || track.source_type.as_deref() == Some("subsonic") {
                continue;
            }

            let track_hash = build_track_hash(track);
            let lib_local_id = format!("lib_{}", track.id);

            let existing = queries::get_server_id(&conn, &lib_local_id, "library_track").unwrap_or(None);
            if existing.is_some() {
                continue;
            }
            let lib_server_id =
                queries::get_or_create_server_id(&conn, &lib_local_id, "library_track")
                    .map_err(|e| e.to_string())?;

            changes.push(ClientChange {
                entity_type: "library_track".to_string(),
                entity_id: lib_server_id,
                operation: "create".to_string(),
                payload: serde_json::json!({
                    "trackHash": track_hash,
                    "title": track.title,
                    "artist": track.artist,
                    "album": track.album,
                    "trackNumber": track.track_number,
                    "discNumber": track.disc_number,
                    "duration": track.duration,
                    "format": track.format,
                    "bitrate": track.bitrate,
                    "sourceType": track.source_type,
                    "externalId": track.external_id,
                    "contentHash": track.path,
                    "coverUrl": track.cover_url,
                }),
            });
        }
    }

    if changes.is_empty() {
        tracing::info!("No local data to push to server");
        emit_progress(sync_state, "push", "Nothing to upload", 0, 0);
        return Ok(());
    }

    let total_changes = changes.len();
    let total_chunks = (total_changes + PUSH_CHUNK_SIZE - 1) / PUSH_CHUNK_SIZE;

    tracing::info!(
        "Pushing local data to server: {} total changes in {} chunks",
        total_changes,
        total_chunks,
    );

    emit_progress(
        sync_state,
        "push",
        &format!("Uploading {} items...", total_changes),
        0,
        total_changes,
    );

    // 3. Push to server in chunks to avoid Cloudflare Worker timeouts
    let device_id = auth::get_or_create_device_id(db)?;
    let mut sent: usize = 0;

    for (chunk_idx, chunk) in changes.chunks(PUSH_CHUNK_SIZE).enumerate() {
        let cursor = auth::get_sync_cursor(db)?;

        let idempotency_key =
            compute_batch_idempotency_key(&device_id, cursor, &[], chunk);

        let push_body = SyncPushRequest {
            cursor,
            device_id: device_id.clone(),
            idempotency_key: Some(idempotency_key),
            changes: chunk.to_vec(),
        };

        let body_json = serde_json::to_string(&push_body)
            .map_err(|e| format!("Failed to serialize chunk {}: {}", chunk_idx + 1, e))?;

        emit_progress(
            sync_state,
            "push",
            &format!(
                "Uploading batch {}/{} ({} items)...",
                chunk_idx + 1,
                total_chunks,
                chunk.len()
            ),
            sent,
            total_changes,
        );

        let response_text =
            auth::authenticated_request(db, &server_url, "POST", "/sync/push", Some(&body_json))
                .await?;

        let response: SyncPushResponse = serde_json::from_str(&response_text).map_err(|e| {
            format!(
                "Failed to parse push response (chunk {}): {}",
                chunk_idx + 1,
                e
            )
        })?;

        // Update cursor after each successful chunk
        auth::set_sync_cursor(db, response.new_cursor)?;

        sent += chunk.len();

        tracing::info!(
            "Chunk {}/{} pushed — {} items sent, new cursor: {}",
            chunk_idx + 1,
            total_chunks,
            sent,
            response.new_cursor,
        );
    }

    emit_progress(
        sync_state,
        "push",
        &format!("Upload complete — {} items synced", total_changes),
        total_changes,
        total_changes,
    );

    Ok(())
}

// ─── Apply full sync data from server ────────────────────────────────────────

/// Apply playlists (with their tracks) from the full sync response to the local DB.
fn apply_full_sync_playlists(
    db: &Database,
    playlists: &[serde_json::Value],
    deleted_playlist_ids: &[String],
    sync_state: &SyncState,
) -> Result<(), String> {
    let total = playlists.len();
    if total > 0 {
        emit_progress(
            sync_state,
            "pull",
            &format!("Importing {} playlists...", total),
            0,
            total,
        );
    }

    let mut active_server_ids = std::collections::HashSet::new();

    for (i, pl) in playlists.iter().enumerate() {
        let server_id = pl.get("id").and_then(|v| v.as_str()).unwrap_or_default();
        let name = pl
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Untitled Playlist");
        let cover_url = pl.get("coverUrl").and_then(|v| v.as_str());
        let tracks = pl.get("tracks").and_then(|v| v.as_array());

        if server_id.is_empty() {
            tracing::warn!("Skipping playlist with missing server_id");
            continue;
        }
        active_server_ids.insert(server_id.to_string());

        let conn = db.conn.lock().map_err(|e| e.to_string())?;

        // Check if we already have this playlist locally
        let existing =
            queries::find_playlist_by_server_id(&conn, server_id).map_err(|e| e.to_string())?;

        let local_playlist_id = if let Some(id) = existing {
            queries::restore_playlist(&conn, id, name, cover_url).map_err(|e| e.to_string())?;
            id
        } else {
            // Create the playlist
            let id = queries::create_playlist(&conn, name, cover_url).map_err(|e| e.to_string())?;
            queries::set_playlist_server_id(&conn, id, server_id).map_err(|e| e.to_string())?;
            let _ = queries::store_id_mapping(&conn, &id.to_string(), "playlist", server_id);
            tracing::info!(
                "Created playlist '{}' (local_id={}, server_id={})",
                name,
                id,
                server_id
            );
            id
        };

        // Reconcile tracks and positions in the playlist to match server 1:1
        let mut server_track_ids = std::collections::HashSet::new();
        if let Some(tracks) = tracks {
            for (pos_idx, track_val) in tracks.iter().enumerate() {
                let track_hash = track_val
                    .get("trackHash")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let title = track_val.get("title").and_then(|v| v.as_str());
                let artist = track_val.get("artist").and_then(|v| v.as_str());
                let album = track_val.get("album").and_then(|v| v.as_str());
                let duration = track_val
                    .get("duration")
                    .and_then(|v| v.as_i64())
                    .map(|d| d as i32);
                let source_type = track_val.get("sourceType").and_then(|v| v.as_str());
                let external_id = track_val.get("externalId").and_then(|v| v.as_str());
                let cover_url = track_val.get("coverUrl").and_then(|v| v.as_str());

                let local_track_id = find_or_create_synced_track(
                    &conn,
                    track_hash,
                    title,
                    artist,
                    album,
                    duration,
                    source_type,
                    external_id,
                    cover_url,
                );

                if let Ok(Some(track_id)) = local_track_id {
                    server_track_ids.insert(track_id);
                    let _ = queries::set_playlist_track_position(
                        &conn,
                        local_playlist_id,
                        track_id,
                        pos_idx as i32,
                    );
                }
            }
        }

        if existing.is_some() {
            if let Ok(local_tracks) = queries::get_playlist_tracks(&conn, local_playlist_id) {
                for lt in local_tracks {
                    if !server_track_ids.contains(&lt.id) {
                        let _ = queries::remove_track_from_playlist(&conn, local_playlist_id, lt.id);
                    }
                }
            }
        }

        drop(conn);

        emit_progress(
            sync_state,
            "pull",
            &format!("Imported playlist '{}' ({}/{})", name, i + 1, total),
            i + 1,
            total,
        );
    }

    // Reconcile deleted playlists: soft-delete any previously-synced local playlist
    // that is no longer active on the server.
    let deleted_set: std::collections::HashSet<&str> =
        deleted_playlist_ids.iter().map(|s| s.as_str()).collect();
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    if let Ok(synced_playlists) = queries::get_synced_playlists(&conn) {
        for (local_id, server_id) in synced_playlists {
            if deleted_set.contains(server_id.as_str()) || !active_server_ids.contains(&server_id) {
                let _ = queries::soft_delete_playlist(&conn, local_id);
                tracing::info!(
                    "Soft-deleted local playlist {} (server_id={}) during full sync reconciliation",
                    local_id,
                    server_id
                );
            }
        }
    }

    tracing::info!("Imported {} playlists from server", total);
    Ok(())
}

/// Apply liked tracks from the full sync response to the local DB.
fn apply_full_sync_liked_tracks(
    db: &Database,
    liked_tracks: &[serde_json::Value],
    sync_state: &SyncState,
) -> Result<(), String> {
    let total = liked_tracks.len();
    if total > 0 {
        emit_progress(
            sync_state,
            "pull",
            &format!("Importing {} liked tracks...", total),
            0,
            total,
        );
    }

    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut server_liked_ids = std::collections::HashSet::new();

    for (i, lt) in liked_tracks.iter().enumerate() {
        let track_hash = lt.get("trackHash").and_then(|v| v.as_str()).unwrap_or("");
        let title = lt.get("title").and_then(|v| v.as_str());
        let artist = lt.get("artist").and_then(|v| v.as_str());
        let album = lt.get("album").and_then(|v| v.as_str());
        let duration = lt
            .get("duration")
            .and_then(|v| v.as_i64())
            .map(|d| d as i32);
        let source_type = lt.get("sourceType").and_then(|v| v.as_str());
        let external_id = lt.get("externalId").and_then(|v| v.as_str());
        let cover_url = lt.get("coverUrl").and_then(|v| v.as_str());

        let server_id = lt.get("id").and_then(|v| v.as_str()).unwrap_or("");

        let local_track_id = find_or_create_synced_track(
            &conn,
            track_hash,
            title,
            artist,
            album,
            duration,
            source_type,
            external_id,
            cover_url,
        );

        if let Ok(Some(track_id)) = local_track_id {
            server_liked_ids.insert(track_id);
            let _ = queries::like_track(&conn, track_id);
            if !server_id.is_empty() {
                let liked_local_id = format!("liked_{}", track_id);
                let _ = queries::store_id_mapping(&conn, &liked_local_id, "liked_track", server_id);
            }
        }

        if (i + 1) % 50 == 0 || i + 1 == total {
            emit_progress(
                sync_state,
                "pull",
                &format!("Liked tracks: {}/{}", i + 1, total),
                i + 1,
                total,
            );
        }
    }

    if let Ok(synced_liked_ids) = queries::get_synced_liked_track_ids(&conn) {
        for track_id in synced_liked_ids {
            if !server_liked_ids.contains(&track_id) {
                let _ = queries::unlike_track(&conn, track_id);
            }
        }
    }

    tracing::info!("Imported {} liked tracks from server", total);
    Ok(())
}

/// Backfill `cover_url` on an existing track only when it currently has none.
fn backfill_track_cover_url(
    conn: &rusqlite::Connection,
    track_id: i64,
    cover_url: Option<&str>,
) {
    if let Some(url) = cover_url.filter(|u| !u.is_empty()) {
        let _ = conn.execute(
            "UPDATE tracks SET cover_url = ?1 WHERE id = ?2 AND (cover_url IS NULL OR cover_url = '')",
            rusqlite::params![url, track_id],
        );
    }
}

/// Find an existing local track by metadata, or create a placeholder track.
/// Returns the local track ID, or None if the track can't be created.
fn find_or_create_synced_track(
    conn: &rusqlite::Connection,
    track_hash: &str,
    title: Option<&str>,
    artist: Option<&str>,
    album: Option<&str>,
    duration: Option<i32>,
    source_type: Option<&str>,
    external_id: Option<&str>,
    cover_url: Option<&str>,
) -> Result<Option<i64>, String> {
    // 1. Try to find by title + artist in existing local tracks
    if let (Some(t), Some(a)) = (title, artist) {
        if let Ok(track_id) = find_local_track_by_metadata(conn, t, a) {
            backfill_track_cover_url(conn, track_id, cover_url);
            return Ok(Some(track_id));
        }
    }

    // 2. Check if we already created a sync placeholder for this track hash
    let sync_path = format!("sync://{}", track_hash);
    let existing: Option<i64> = conn
        .query_row(
            "SELECT id FROM tracks WHERE path = ?1",
            rusqlite::params![sync_path],
            |row| row.get(0),
        )
        .ok();

    if let Some(id) = existing {
        backfill_track_cover_url(conn, id, cover_url);
        return Ok(Some(id));
    }

    // 3. Create a placeholder track with the server metadata
    let track = queries::TrackInsert {
        path: sync_path,
        title: title.map(|s| s.to_string()),
        artist: artist.map(|s| s.to_string()),
        album: album.map(|s| s.to_string()),
        album_artist: None,
        track_number: None,
        disc_number: None,
        duration,
        album_art: None,
        track_cover: None,
        format: None,
        bitrate: None,
        source_type: source_type.map(|s| s.to_string()),
        cover_url: cover_url.map(|s| s.to_string()),
        external_id: external_id.map(|s| s.to_string()),
        content_hash: if track_hash.is_empty() {
            None
        } else {
            Some(track_hash.to_string())
        },
        local_src: None,
        musicbrainz_recording_id: None,
        metadata_json: None,
        file_id: None, // sync placeholder track(no filesystem identity)
        mtime: None,
        size: None,
    };

    match queries::insert_or_update_track(conn, &track) {
        Ok((id, _)) if id > 0 => {
            tracing::debug!(
                "Created synced track placeholder: id={}, title={:?}, artist={:?}",
                id,
                title,
                artist,
            );
            Ok(Some(id))
        }
        Ok(_) => Ok(None), // duplicate detected
        Err(e) => {
            tracing::warn!("Failed to create synced track: {}", e);
            Ok(None)
        }
    }
}

/// Import one library-track payload from the server into the local `tracks`
/// table. Used by both the full sync response and delta `library_track` changes.
/// Returns true when a new placeholder row was created.
fn import_library_track_from_payload(
    conn: &rusqlite::Connection,
    server_id: &str,
    payload: &serde_json::Value,
) -> Result<bool, String> {
    let track_hash = payload
        .get("trackHash")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if track_hash.is_empty() {
        return Err("library_track payload is missing trackHash".to_string());
    }

    let title = payload.get("title").and_then(|v| v.as_str());
    let artist = payload.get("artist").and_then(|v| v.as_str());
    let album = payload.get("album").and_then(|v| v.as_str());
    let track_number = payload
        .get("trackNumber")
        .and_then(|v| v.as_i64())
        .map(|n| n as i32);
    let disc_number = payload
        .get("discNumber")
        .and_then(|v| v.as_i64())
        .map(|n| n as i32);
    let duration = payload
        .get("duration")
        .and_then(|v| v.as_i64())
        .map(|d| d as i32);
    let format = payload.get("format").and_then(|v| v.as_str());
    let bitrate = payload.get("bitrate").and_then(|v| v.as_i64()).map(|b| b as i32);
    let source_type = payload.get("sourceType").and_then(|v| v.as_str());
    let external_id = payload.get("externalId").and_then(|v| v.as_str());
    let content_hash = payload.get("contentHash").and_then(|v| v.as_str());
    let cover_url = payload.get("coverUrl").and_then(|v| v.as_str());

    // Map an existing scanned/local track instead of creating a placeholder.
    if let (Some(t), Some(a)) = (title, artist) {
        if let Ok(track_id) = find_local_track_by_metadata(conn, t, a) {
            if !server_id.is_empty() {
                let lib_local_id = format!("lib_{}", track_id);
                let _ = queries::store_id_mapping(conn, &lib_local_id, "library_track", server_id);
            }
            return Ok(false);
        }
    }

    // Reuse an existing sync placeholder for the same track hash.
    let sync_path = format!("sync://{}", track_hash);
    let existing: Option<i64> = conn
        .query_row(
            "SELECT id FROM tracks WHERE path = ?1",
            rusqlite::params![sync_path],
            |row| row.get(0),
        )
        .ok();
    if let Some(track_id) = existing {
        if !server_id.is_empty() {
            let lib_local_id = format!("lib_{}", track_id);
            let _ = queries::store_id_mapping(conn, &lib_local_id, "library_track", server_id);
        }
        return Ok(false);
    }

    let track = queries::TrackInsert {
        path: sync_path,
        title: title.map(|s| s.to_string()),
        artist: artist.map(|s| s.to_string()),
        album: album.map(|s| s.to_string()),
        album_artist: None,
        track_number,
        disc_number,
        duration,
        album_art: None,
        track_cover: None,
        format: format.map(|s| s.to_string()),
        bitrate,
        source_type: source_type.map(|s| s.to_string()),
        cover_url: cover_url.map(|s| s.to_string()),
        external_id: external_id.map(|s| s.to_string()),
        content_hash: Some(
            content_hash
                .map(|hash| hash.to_string())
                .unwrap_or_else(|| track_hash.to_string()),
        ),
        local_src: None,
        musicbrainz_recording_id: None,
        metadata_json: None,
        file_id: None, // sync placeholder track(no filesystem identity)
        mtime: None,
        size: None,
    };

    match queries::insert_or_update_track(conn, &track) {
        Ok((id, _)) if id > 0 => {
            if !server_id.is_empty() {
                let lib_local_id = format!("lib_{}", id);
                let _ = queries::store_id_mapping(conn, &lib_local_id, "library_track", server_id);
            }
            tracing::debug!(
                "Created library track from server: id={}, title={:?}, artist={:?}",
                id,
                title,
                artist,
            );
            Ok(true)
        }
        Ok(_) => Ok(false), // duplicate detected
        Err(e) => Err(format!("Failed to create library track: {}", e)),
    }
}

/// Remove a synced placeholder that left the account library. Real local files
/// and placeholders still referenced by playlists/likes are kept.
fn remove_synced_library_track(
    conn: &rusqlite::Connection,
    server_id: &str,
) -> Result<(), String> {
    let local_id: Option<String> = conn
        .query_row(
            "SELECT local_id FROM sync_id_map
             WHERE server_id = ?1 AND entity_type = 'library_track' LIMIT 1",
            rusqlite::params![server_id],
            |row| row.get(0),
        )
        .ok();
    let Some(local_id) = local_id else {
        return Ok(());
    };
    let Some(track_id) = local_id
        .strip_prefix("lib_")
        .and_then(|raw| raw.parse::<i64>().ok())
    else {
        return Ok(());
    };

    let path: Option<String> = conn
        .query_row(
            "SELECT path FROM tracks WHERE id = ?1",
            rusqlite::params![track_id],
            |row| row.get(0),
        )
        .ok();
    let Some(path) = path else {
        let _ = conn.execute(
            "DELETE FROM sync_id_map WHERE local_id = ?1 AND entity_type = 'library_track'",
            rusqlite::params![local_id],
        );
        return Ok(());
    };

    if !path.starts_with("sync://") {
        // Never delete a real local file because it left the account library.
        return Ok(());
    }

    let referenced: i64 = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM playlist_tracks WHERE track_id = ?1)
                  + (SELECT COUNT(*) FROM liked_tracks WHERE track_id = ?1)
                  + (SELECT COUNT(*) FROM play_history WHERE track_id = ?1)",
            rusqlite::params![track_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if referenced > 0 {
        tracing::info!(
            "Keeping synced placeholder track {} after library delete (still referenced)",
            track_id
        );
        return Ok(());
    }

    conn.execute(
        "DELETE FROM tracks WHERE id = ?1",
        rusqlite::params![track_id],
    )
    .map_err(|e| e.to_string())?;
    let _ = conn.execute(
        "DELETE FROM sync_id_map WHERE local_id = ?1 AND entity_type = 'library_track'",
        rusqlite::params![local_id],
    );
    tracing::info!("Removed synced library placeholder track {}", track_id);
    Ok(())
}

/// Apply library tracks from the full sync response to the local DB.
/// These are metadata-only references — actual audio files must be present locally to play.
/// Creates placeholder tracks so the library view shows what's synced across devices.
fn apply_full_sync_library_tracks(
    db: &Database,
    library_tracks: &[serde_json::Value],
    sync_state: &SyncState,
) -> Result<(), String> {
    let total = library_tracks.len();
    if total == 0 {
        tracing::info!("No library tracks to import from server");
        return Ok(());
    }

    emit_progress(
        sync_state,
        "pull",
        &format!("Importing {} library tracks...", total),
        0,
        total,
    );

    let conn = db.conn.lock().map_err(|e| e.to_string())?;

    let mut imported = 0usize;
    for (i, lt) in library_tracks.iter().enumerate() {
        let server_id = lt.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let track_hash = lt.get("trackHash").and_then(|v| v.as_str()).unwrap_or("");
        let title = lt.get("title").and_then(|v| v.as_str());
        let artist = lt.get("artist").and_then(|v| v.as_str());
        let album = lt.get("album").and_then(|v| v.as_str());
        let track_number = lt
            .get("trackNumber")
            .and_then(|v| v.as_i64())
            .map(|n| n as i32);
        let disc_number = lt
            .get("discNumber")
            .and_then(|v| v.as_i64())
            .map(|n| n as i32);
        let duration = lt
            .get("duration")
            .and_then(|v| v.as_i64())
            .map(|d| d as i32);
        let format = lt.get("format").and_then(|v| v.as_str());
        let bitrate = lt.get("bitrate").and_then(|v| v.as_i64()).map(|b| b as i32);
        let source_type = lt.get("sourceType").and_then(|v| v.as_str());
        let external_id = lt.get("externalId").and_then(|v| v.as_str());
        let content_hash = lt.get("contentHash").and_then(|v| v.as_str());
        let cover_url = lt.get("coverUrl").and_then(|v| v.as_str());

        // Skip if a local track with this title+artist already exists
        if let (Some(t), Some(a)) = (title, artist) {
            if let Ok(track_id) = find_local_track_by_metadata(&conn, t, a) {
                backfill_track_cover_url(&conn, track_id, cover_url);
                if !server_id.is_empty() {
                    let lib_local_id = format!("lib_{}", track_id);
                    let _ = queries::store_id_mapping(&conn, &lib_local_id, "library_track", server_id);
                }
                continue;
            }
        }

        // Skip if a sync placeholder already exists for this track hash
        let sync_path = format!("sync://{}", track_hash);
        let existing: Option<i64> = conn
            .query_row(
                "SELECT id FROM tracks WHERE path = ?1",
                rusqlite::params![sync_path],
                |row| row.get(0),
            )
            .ok();

        if let Some(existing_id) = existing {
            backfill_track_cover_url(&conn, existing_id, cover_url);
            if !server_id.is_empty() {
                let lib_local_id = format!("lib_{}", existing_id);
                let _ = queries::store_id_mapping(&conn, &lib_local_id, "library_track", server_id);
            }
            continue;
        }

        // Create the track with full metadata from the server
        let track = queries::TrackInsert {
            path: sync_path,
            title: title.map(|s| s.to_string()),
            artist: artist.map(|s| s.to_string()),
            album: album.map(|s| s.to_string()),
            album_artist: None,
            track_number,
            disc_number,
            duration,
            album_art: None,
            track_cover: None,
            format: format.map(|s| s.to_string()),
            bitrate,
            source_type: source_type.map(|s| s.to_string()),
            cover_url: cover_url.map(|s| s.to_string()),
            external_id: external_id.map(|s| s.to_string()),
            content_hash: if let Some(hash) = content_hash {
                Some(hash.to_string())
            } else if !track_hash.is_empty() {
                Some(track_hash.to_string())
            } else {
                None
            },
            local_src: None,
            musicbrainz_recording_id: None,
            metadata_json: None,
            file_id: None, // sync placeholder track(no filesystem identity)
            mtime: None,
            size: None,
        };

        match queries::insert_or_update_track(&conn, &track) {
            Ok((id, _)) if id > 0 => {
                if !server_id.is_empty() {
                    let lib_local_id = format!("lib_{}", id);
                    let _ = queries::store_id_mapping(&conn, &lib_local_id, "library_track", server_id);
                }
                imported += 1;
                tracing::debug!(
                    "Created library track from server: id={}, title={:?}, artist={:?}",
                    id,
                    title,
                    artist,
                );
            }
            Ok(_) => {} // duplicate detected, skip
            Err(e) => {
                tracing::warn!("Failed to create library track: {}", e);
            }
        }

        if (i + 1) % 100 == 0 || i + 1 == total {
            emit_progress(
                sync_state,
                "pull",
                &format!("Library tracks: {}/{}", i + 1, total),
                i + 1,
                total,
            );
        }
    }

    tracing::info!(
        "Imported {}/{} library tracks from server ({} already existed)",
        imported,
        total,
        total - imported,
    );
    Ok(())
}

/// One-time recovery for devices that already advanced their cursor past
/// `library_track` changes while the old delta handler ignored them.
async fn backfill_library_tracks_once(
    db: &Database,
    sync_state: &SyncState,
) -> Result<(), String> {
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        if queries::get_sync_meta(&conn, LIBRARY_BACKFILL_META)
            .map_err(|e| e.to_string())?
            .as_deref()
            == Some(LIBRARY_BACKFILL_VERSION)
        {
            return Ok(());
        }
    }

    let server_url = sync_state.server_url.lock().unwrap().clone();
    emit_progress(
        sync_state,
        "pull",
        "Backfilling synced library tracks...",
        0,
        0,
    );
    let resp_body = auth::authenticated_request(db, &server_url, "GET", "/sync/full", None).await?;
    let response: SyncFullResponse = serde_json::from_str(&resp_body).map_err(|e| {
        format!(
            "Failed to parse full sync response during library backfill: {} — Raw body: {}",
            e, resp_body
        )
    })?;

    apply_full_sync_library_tracks(db, &response.library_tracks, sync_state)?;

    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    queries::set_sync_meta(&conn, LIBRARY_BACKFILL_META, LIBRARY_BACKFILL_VERSION)
        .map_err(|e| e.to_string())?;
    Ok(())
}

// ─── Play history pull ──────────────────────────────────────────────────────

/// Pull play events from other devices. History has its own cursor because it
/// is excluded from the change log (it would evict other entities at the
/// server's 2000-row retention). Failures are non-fatal: stats catch up later.
async fn pull_play_history(db: &Database, sync_state: &SyncState) -> Result<(), String> {
    let server_url = sync_state.server_url.lock().unwrap().clone();

    let mut cursor: i64 = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        queries::get_sync_meta(&conn, "history_cursor")
            .map_err(|e| e.to_string())?
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0)
    };

    // Z suffix (not +00:00) so the timestamp survives the query string untouched.
    let from = (chrono::Utc::now() - chrono::Duration::days(HISTORY_BACKFILL_DAYS))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

    loop {
        let path = format!(
            "/sync/history?cursor={}&limit={}&from={}",
            cursor, HISTORY_PAGE_LIMIT, from
        );
        let resp_body = auth::authenticated_request(db, &server_url, "GET", &path, None).await?;
        let response: SyncHistoryResponse = serde_json::from_str(&resp_body).map_err(|e| {
            format!(
                "Failed to parse history response: {} — Raw body: {}",
                e, resp_body
            )
        })?;

        let mut imported = 0usize;
        if !response.items.is_empty() {
            let conn = db.conn.lock().map_err(|e| e.to_string())?;
            let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
            for item in &response.items {
                match import_history_item(&tx, item) {
                    Ok(true) => imported += 1,
                    Ok(false) => {}
                    Err(e) => {
                        tracing::warn!("Failed to import play history event {}: {}", item.id, e)
                    }
                }
            }
            queries::set_sync_meta(&tx, "history_cursor", &response.next_cursor.to_string())
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }

        if imported > 0 {
            tracing::info!("Imported {} play history events from server", imported);
            emit_progress(
                sync_state,
                "history",
                &format!("Synced {} plays...", imported),
                imported,
                imported,
            );
        }

        cursor = response.next_cursor;
        if !response.has_more {
            break;
        }
    }

    Ok(())
}

/// Apply one server play event. Returns true when local stats gained a play.
fn import_history_item(
    conn: &rusqlite::Connection,
    item: &SyncHistoryItem,
) -> Result<bool, String> {
    if item.id.is_empty() {
        return Ok(false);
    }

    let track_hash = item.track_hash.as_deref().unwrap_or("");
    let (hash_title, hash_artist, hash_album) = split_track_hash(track_hash);

    let track_id = find_or_create_synced_track(
        conn,
        track_hash,
        item.title.as_deref().or(hash_title),
        item.artist.as_deref().or(hash_artist),
        item.album.as_deref().or(hash_album),
        item.duration.map(|d| d as i32),
        item.source_type.as_deref(),
        item.external_id.as_deref(),
        None,
    )?;
    let Some(track_id) = track_id else {
        return Ok(false);
    };

    // Album stats join play_history.album_id; take it from the resolved track
    // (placeholder tracks get one from their album metadata).
    let album_id: Option<i64> = conn
        .query_row(
            "SELECT album_id FROM tracks WHERE id = ?1",
            rusqlite::params![track_id],
            |row| row.get(0),
        )
        .unwrap_or(None);

    // Clients store UTC as "YYYY-MM-DD HH:MM:SS" so strftime month bucketing
    // keeps working; playedAt itself is RFC3339 from the server.
    let played_at = item
        .played_at
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| {
            dt.with_timezone(&chrono::Utc)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string());

    let duration_played = item.duration_played.unwrap_or(0).max(0);
    queries::import_play(
        conn,
        track_id,
        album_id,
        duration_played,
        &item.id,
        &played_at,
    )
    .map_err(|e| e.to_string())
}

/// Split the "title|artist|album" track hash used across sync payloads.
fn split_track_hash(track_hash: &str) -> (Option<&str>, Option<&str>, Option<&str>) {
    let mut parts = track_hash.splitn(3, '|');
    let title = parts.next().filter(|s| !s.is_empty());
    let artist = parts.next().filter(|s| !s.is_empty());
    let album = parts.next().filter(|s| !s.is_empty());
    (title, artist, album)
}

// ─── Apply server changes ───────────────────────────────────────────────────

fn apply_server_changes_with_conn(
    conn: &rusqlite::Connection,
    changes: &[ServerChange],
) -> Result<(), String> {
    for change in changes {
        if let Err(e) = apply_single_server_change_with_conn(conn, change) {
            tracing::error!(
                "Failed to apply server change ({} {} {}): {}",
                change.entity_type,
                change.entity_id,
                change.operation,
                e
            );
            // Continue applying other changes even if one fails
        }
    }
    Ok(())
}

fn apply_single_server_change_with_conn(
    conn: &rusqlite::Connection,
    change: &ServerChange,
) -> Result<(), String> {
    match change.entity_type.as_str() {
        "settings" => {
            tracing::info!("Received settings from server (not yet applied — Phase 2)");
        }
        "playlist" => {
            match change.operation.as_str() {
                "create" => {
                    let name = change
                        .payload
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Untitled Playlist");
                    let cover_url = change.payload.get("coverUrl").and_then(|v| v.as_str());

                    // Check if a playlist with this server_id already exists locally
                    let existing = queries::find_playlist_by_server_id(&conn, &change.entity_id)
                        .map_err(|e| e.to_string())?;

                    if let Some(local_id) = existing {
                        queries::restore_playlist(&conn, local_id, name, cover_url)
                            .map_err(|e| e.to_string())?;
                        tracing::info!(
                            "Restored local playlist {} (server_id={})",
                            local_id,
                            change.entity_id
                        );
                    } else {
                        // Create the playlist locally
                        let local_id =
                            queries::create_playlist(&conn, name, cover_url).map_err(|e| e.to_string())?;
                        // Map it to the server ID
                        queries::set_playlist_server_id(&conn, local_id, &change.entity_id)
                            .map_err(|e| e.to_string())?;
                        // Store in sync_id_map for future ID translations
                        let _ = queries::store_id_mapping(
                            &conn,
                            &local_id.to_string(),
                            "playlist",
                            &change.entity_id,
                        );
                        tracing::info!(
                            "Created local playlist {} (server_id={})",
                            local_id,
                            change.entity_id
                        );
                    }
                }
                "update" => {
                    if let Some(local_id) =
                        queries::find_playlist_by_server_id(&conn, &change.entity_id)
                            .map_err(|e| e.to_string())?
                    {
                        if let Some(name) = change.payload.get("name").and_then(|v| v.as_str()) {
                            queries::rename_playlist(&conn, local_id, name)
                                .map_err(|e| e.to_string())?;
                        }
                        if let Some(cover) = change.payload.get("coverUrl").and_then(|v| v.as_str())
                        {
                            queries::update_playlist_cover(&conn, local_id, Some(cover))
                                .map_err(|e| e.to_string())?;
                        }
                        tracing::info!("Updated local playlist {} from server", local_id);
                    }
                }
                "delete" => {
                    if let Some(local_id) =
                        queries::find_playlist_by_server_id(&conn, &change.entity_id)
                            .map_err(|e| e.to_string())?
                    {
                        queries::soft_delete_playlist(&conn, local_id)
                            .map_err(|e| e.to_string())?;
                        tracing::info!("Soft-deleted local playlist {} from server", local_id);
                    }
                }
                _ => {
                    tracing::warn!("Unknown playlist operation: {}", change.operation);
                }
            }
        }
        "playlist_track" => {
            let playlist_server_id = change
                .payload
                .get("playlistId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let track_hash = change
                .payload
                .get("trackHash")
                .and_then(|v| v.as_str())
                .unwrap_or("");

            if !playlist_server_id.is_empty() && track_hash.is_empty() && change.operation == "update" {
                if let Ok(Some(local_playlist_id)) =
                    queries::find_playlist_by_server_id(conn, playlist_server_id)
                {
                    if let Some(track_order) = change.payload.get("trackOrder").and_then(|v| v.as_array()) {
                        if let Ok(local_tracks) = queries::get_playlist_tracks(conn, local_playlist_id) {
                            let mut by_hash: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
                            for t in &local_tracks {
                                let h = queries::build_track_hash_str(
                                    t.title.as_deref(),
                                    t.artist.as_deref(),
                                    t.album.as_deref(),
                                );
                                by_hash.insert(h, t.id);
                            }
                            let mut ordered_ids: Vec<i64> = Vec::new();
                            let mut seen = std::collections::HashSet::new();
                            for hash_val in track_order {
                                if let Some(h) = hash_val.as_str() {
                                    if let Some(&tid) = by_hash.get(h) {
                                        if seen.insert(tid) {
                                            ordered_ids.push(tid);
                                        }
                                    }
                                }
                            }
                            for t in &local_tracks {
                                if seen.insert(t.id) {
                                    ordered_ids.push(t.id);
                                }
                            }
                            for (idx, tid) in ordered_ids.iter().enumerate() {
                                let _ = queries::set_playlist_track_position(
                                    conn,
                                    local_playlist_id,
                                    *tid,
                                    idx as i32,
                                );
                            }
                        }
                    } else if let (Some(from_idx), Some(to_idx)) = (
                        change.payload.get("fromIndex").and_then(|v| v.as_i64()),
                        change.payload.get("toIndex").and_then(|v| v.as_i64()),
                    ) {
                        if let Ok(local_tracks) = queries::get_playlist_tracks(conn, local_playlist_id) {
                            let mut track_ids: Vec<i64> = local_tracks.iter().map(|t| t.id).collect();
                            let from = from_idx as usize;
                            let to = to_idx as usize;
                            if from < track_ids.len() && to < track_ids.len() {
                                let moved = track_ids.remove(from);
                                track_ids.insert(to, moved);
                                for (idx, tid) in track_ids.iter().enumerate() {
                                    let _ = queries::set_playlist_track_position(
                                        conn,
                                        local_playlist_id,
                                        *tid,
                                        idx as i32,
                                    );
                                }
                            }
                        }
                    }
                }
            } else if !playlist_server_id.is_empty() && !track_hash.is_empty() {
                if let Ok(Some(local_playlist_id)) =
                    queries::find_playlist_by_server_id(conn, playlist_server_id)
                {
                    let parts: Vec<&str> = track_hash.splitn(3, '|').collect();
                    let hash_title = parts.first().copied().filter(|s| !s.is_empty());
                    let hash_artist = parts.get(1).copied().filter(|s| !s.is_empty());
                    let hash_album = parts.get(2).copied().filter(|s| !s.is_empty());

                    let title = change
                        .payload
                        .get("title")
                        .and_then(|v| v.as_str())
                        .or(hash_title);
                    let artist = change
                        .payload
                        .get("artist")
                        .and_then(|v| v.as_str())
                        .or(hash_artist);
                    let album = change
                        .payload
                        .get("album")
                        .and_then(|v| v.as_str())
                        .or(hash_album);
                    let duration = change
                        .payload
                        .get("duration")
                        .and_then(|v| v.as_i64())
                        .map(|d| d as i32);
                    let source_type = change.payload.get("sourceType").and_then(|v| v.as_str());
                    let external_id = change.payload.get("externalId").and_then(|v| v.as_str());
                    let cover_url = change.payload.get("coverUrl").and_then(|v| v.as_str());

                    match change.operation.as_str() {
                        "create" | "update" => {
                            if let Some(local_track_id) = find_or_create_synced_track(
                                conn,
                                track_hash,
                                title,
                                artist,
                                album,
                                duration,
                                source_type,
                                external_id,
                                cover_url,
                            )? {
                                let _ = queries::add_track_to_playlist(
                                    conn,
                                    local_playlist_id,
                                    local_track_id,
                                );
                                tracing::info!(
                                    "Added track {} to playlist {} via sync",
                                    local_track_id,
                                    local_playlist_id
                                );
                            }
                        }
                        "delete" => {
                            if let (Some(t), Some(a)) = (title, artist) {
                                if let Ok(local_track_id) =
                                    find_local_track_by_metadata(conn, t, a)
                                {
                                    let _ = queries::remove_track_from_playlist(
                                        conn,
                                        local_playlist_id,
                                        local_track_id,
                                    );
                                    tracing::info!(
                                        "Removed track {} from playlist {} via sync",
                                        local_track_id,
                                        local_playlist_id
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        "liked_track" => {
            let track_hash = change
                .payload
                .get("trackHash")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !track_hash.is_empty() {
                let parts: Vec<&str> = track_hash.splitn(3, '|').collect();
                let hash_title = parts.first().copied().filter(|s| !s.is_empty());
                let hash_artist = parts.get(1).copied().filter(|s| !s.is_empty());
                let hash_album = parts.get(2).copied().filter(|s| !s.is_empty());

                let title = change
                    .payload
                    .get("title")
                    .and_then(|v| v.as_str())
                    .or(hash_title);
                let artist = change
                    .payload
                    .get("artist")
                    .and_then(|v| v.as_str())
                    .or(hash_artist);
                let album = change
                    .payload
                    .get("album")
                    .and_then(|v| v.as_str())
                    .or(hash_album);
                let duration = change
                    .payload
                    .get("duration")
                    .and_then(|v| v.as_i64())
                    .map(|d| d as i32);
                let source_type = change.payload.get("sourceType").and_then(|v| v.as_str());
                let external_id = change.payload.get("externalId").and_then(|v| v.as_str());
                let cover_url = change.payload.get("coverUrl").and_then(|v| v.as_str());

                match change.operation.as_str() {
                    "create" => {
                        if let Some(track_id) = find_or_create_synced_track(
                            conn,
                            track_hash,
                            title,
                            artist,
                            album,
                            duration,
                            source_type,
                            external_id,
                            cover_url,
                        )? {
                            let _ = queries::like_track(conn, track_id);
                            tracing::info!("Liked local track {} from server sync", track_id);
                        }
                    }
                    "delete" => {
                        if let (Some(t), Some(a)) = (title, artist) {
                            if let Ok(track_id) = find_local_track_by_metadata(conn, t, a) {
                                let _ = queries::unlike_track(conn, track_id);
                                tracing::info!("Unliked local track {} from server sync", track_id);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        "library_track" => {
            // Library tracks are metadata-only references: create placeholders
            // so tracks added on another device show up here too.
            match change.operation.as_str() {
                "create" | "update" => {
                    match import_library_track_from_payload(conn, &change.entity_id, &change.payload)
                    {
                        Ok(true) => tracing::info!(
                            "Imported library track {} from server change",
                            change.entity_id
                        ),
                        Ok(false) => {}
                        Err(e) => tracing::warn!(
                            "Failed to apply library_track {} change {}: {}",
                            change.operation,
                            change.entity_id,
                            e
                        ),
                    }
                }
                "delete" => {
                    if let Err(e) = remove_synced_library_track(conn, &change.entity_id) {
                        tracing::warn!(
                            "Failed to apply library_track delete {}: {}",
                            change.entity_id,
                            e
                        );
                    }
                }
                other => tracing::warn!("Unknown library_track operation: {}", other),
            }
        }
        "play_history" => {
            // The server keeps history out of the change log, so this path is
            // only a forward-compatibility net; pulls use pull_play_history.
            if change.operation == "create" {
                let mut value = change.payload.clone();
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("id".to_string(), serde_json::json!(change.entity_id));
                }
                match serde_json::from_value::<SyncHistoryItem>(value) {
                    Ok(item) => {
                        if let Err(e) = import_history_item(conn, &item) {
                            tracing::warn!(
                                "Failed to apply play history change {}: {}",
                                change.entity_id,
                                e
                            );
                        }
                    }
                    Err(e) => tracing::warn!(
                        "Invalid play_history payload for {}: {}",
                        change.entity_id,
                        e
                    ),
                }
            }
        }
        _ => {
            tracing::warn!("Unknown entity type from server: {}", change.entity_type);
        }
    }
    Ok(())
}

/// Find a local track by title and artist metadata (case-insensitive).
fn find_local_track_by_metadata(
    conn: &rusqlite::Connection,
    title: &str,
    artist: &str,
) -> Result<i64, String> {
    conn.query_row(
        "SELECT id FROM tracks WHERE title = ?1 COLLATE NOCASE AND artist = ?2 COLLATE NOCASE LIMIT 1",
        rusqlite::params![title, artist],
        |row| row.get(0),
    )
    .map_err(|e| format!("Track not found: {}", e))
}

fn apply_settings_from_server(db: &Database, _settings: &serde_json::Value) -> Result<(), String> {
    // Settings sync will be fully implemented in Phase 2
    // For now, just log that we received settings
    tracing::info!("Received settings from server (not yet applied — Phase 2)");
    let _ = db; // suppress warning
    Ok(())
}

// ─── Helpers ────────────────────────────────────────────────────────────────

/// Translate a local entity_id (like "local_12" or "local_12_1147") to a server UUID.
/// Also updates payload fields that contain local IDs (e.g., playlistId).
fn translate_entity_id(
    conn: &rusqlite::Connection,
    entity_type: &str,
    local_entity_id: &str,
    payload: &mut serde_json::Value,
) -> String {
    match entity_type {
        "playlist" => {
            let raw_id = local_entity_id
                .strip_prefix("local_")
                .unwrap_or(local_entity_id);
            let server_id = queries::get_or_create_server_id(conn, raw_id, "playlist")
                .unwrap_or_else(|_| local_entity_id.to_string());

            // CRITICAL: Also update the playlists table so subsequent pull doesn't create a duplicate
            if let Ok(id) = raw_id.parse::<i64>() {
                let _ = queries::set_playlist_server_id(conn, id, &server_id);
            }

            server_id
        }
        "playlist_track" => {
            // entity_id format: "local_{playlist_id}_{track_id}" or "local_{playlist_id}_reorder"
            let stripped = local_entity_id
                .strip_prefix("local_")
                .unwrap_or(local_entity_id);
            // Generate a UUID for this playlist_track entry
            let pt_server_id = queries::get_or_create_server_id(conn, stripped, "playlist_track")
                .unwrap_or_else(|_| local_entity_id.to_string());

            // Also translate the playlistId in the payload
            if let Some(obj) = payload.as_object_mut() {
                if let Some(pl_id_val) = obj
                    .get("playlistId")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                {
                    let raw_pl_id = pl_id_val.strip_prefix("local_").unwrap_or(&pl_id_val);
                    if let Ok(server_pl_id) =
                        queries::get_or_create_server_id(conn, raw_pl_id, "playlist")
                    {
                        obj.insert("playlistId".to_string(), serde_json::json!(server_pl_id));
                    }
                }
            }

            pt_server_id
        }
        "liked_track" => {
            // entity_id format: "local_liked_{track_id}"
            let stripped = local_entity_id.strip_prefix("local_liked_").unwrap_or(
                local_entity_id
                    .strip_prefix("local_")
                    .unwrap_or(local_entity_id),
            );
            let liked_local_key = format!("liked_{}", stripped);
            queries::get_or_create_server_id(conn, &liked_local_key, "liked_track")
                .unwrap_or_else(|_| local_entity_id.to_string())
        }
        "library_track" => {
            let stripped = local_entity_id.strip_prefix("local_lib_").unwrap_or(
                local_entity_id
                    .strip_prefix("local_")
                    .unwrap_or(local_entity_id),
            );
            let lib_local_key = format!("lib_{}", stripped);
            queries::get_or_create_server_id(conn, &lib_local_key, "library_track")
                .unwrap_or_else(|_| local_entity_id.to_string())
        }
        "play_history" => local_entity_id.to_string(),
        _ => {
            // Unknown entity type — pass through as-is
            local_entity_id.to_string()
        }
    }
}

/// Build a stable track hash for identifying tracks across devices.
/// Uses content_hash if available, otherwise falls back to "title|artist|album".
fn build_track_hash(track: &queries::Track) -> String {
    // Prefer the stable title|artist|album hash for cross-device matching
    format!(
        "{}|{}|{}",
        track.title.as_deref().unwrap_or(""),
        track.artist.as_deref().unwrap_or(""),
        track.album.as_deref().unwrap_or("")
    )
}

/// Get the current timestamp as an ISO string.
fn chrono_now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Start listening to Server-Sent Events from the server to receive real-time sync updates.
pub fn start_sse_listener(sync_state: &SyncState, db: Database) {
    stop_sse_listener(sync_state);

    let is_connected = sync_state.is_connected.clone();
    let server_url = sync_state.server_url.lock().unwrap().clone();
    let db_clone = db.clone();
    let app_handle = sync_state.app_handle.clone();
    let sync_state_for_task = sync_state.clone();

    is_connected.store(true, Ordering::SeqCst);

    let join_handle = tauri::async_runtime::spawn(async move {
        let mut retry_delay = Duration::from_secs(1);
        
        while is_connected.load(Ordering::SeqCst) {
            let token = match auth::get_access_token(&db_clone) {
                Ok(Some(t)) => t,
                _ => {
                    tracing::warn!("SSE listener: no access token found, retrying in 5s");
                    sleep(Duration::from_secs(5)).await;
                    continue;
                }
            };

            let cursor = auth::get_sync_cursor(&db_clone).unwrap_or(0);
            let client = match auth::http_client() {
                Ok(c) => c,
                Err(e) => {
                    tracing::error!("SSE listener: failed to get HTTP client: {}", e);
                    sleep(Duration::from_secs(5)).await;
                    continue;
                }
            };

            let url = format!("{}/api/events", server_url);
            let mut req = client.get(&url)
                .header("Authorization", format!("Bearer {}", token));
            
            if cursor > 0 {
                req = req.header("last-event-id", cursor.to_string());
            }

            tracing::info!("SSE listener connecting to {} with cursor {}", url, cursor);

            match req.send().await {
                Ok(resp) => {
                    if !resp.status().is_success() {
                        tracing::error!("SSE listener: server returned error status {}", resp.status());
                        if resp.status().as_u16() == 401 {
                            if let Err(e) = auth::refresh_access_token(&db_clone, &server_url).await {
                                tracing::error!("SSE listener: failed to refresh token: {}", e);
                            }
                        }
                        sleep(retry_delay).await;
                        retry_delay = (retry_delay * 2).min(Duration::from_secs(60));
                        continue;
                    }

                    retry_delay = Duration::from_secs(1);
                    tracing::info!("SSE listener connected successfully");

                    let mut stream = resp.bytes_stream();
                    let mut buffer = Vec::new();

                    while let Some(chunk_res) = stream.next().await {
                        let chunk = match chunk_res {
                            Ok(bytes) => bytes,
                            Err(e) => {
                                tracing::error!("SSE listener stream error: {}", e);
                                break;
                            }
                        };

                        buffer.extend_from_slice(&chunk);

                        while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
                            let line_bytes = buffer.drain(..=pos).collect::<Vec<u8>>();
                            let line = String::from_utf8_lossy(&line_bytes);
                            let line = line.trim();

                            if line.is_empty() {
                                continue;
                            }

                            if line.starts_with("data:") {
                                let data_content = line["data:".len()..].trim();
                                tracing::info!("SSE listener received data: {}", data_content);

                                #[derive(serde::Deserialize)]
                                struct SseEvent {
                                    id: i64,
                                    event_type: String,
                                }

                                if let Ok(event) = serde_json::from_str::<SseEvent>(data_content) {
                                    tracing::info!("SSE listener triggering delta sync due to event: {}", event.event_type);
                                    let db_for_sync = db_clone.clone();
                                    let state_for_sync = sync_state_for_task.clone();
                                    let app_handle_for_emit = app_handle.clone();
                                    tauri::async_runtime::spawn(async move {
                                        let is_server = {
                                            let mode = *state_for_sync.provider_mode.lock().unwrap();
                                            mode == crate::sync::provider::ProviderMode::Server
                                        };
                                        if is_server {
                                            if let Some(handle) = app_handle_for_emit {
                                                let _ = handle.emit("server://event", serde_json::json!({
                                                    "id": event.id,
                                                    "event_type": event.event_type,
                                                }));
                                                let _ = handle.emit("sync://status-changed", SyncStatus {
                                                    is_syncing: false,
                                                    last_sync_at: Some(chrono_now()),
                                                    pending_changes: 0,
                                                    last_error: None,
                                                });
                                            }
                                        } else {
                                            match perform_sync(&db_for_sync, &state_for_sync).await {
                                                Ok(status) => {
                                                    if let Some(handle) = app_handle_for_emit {
                                                        let _ = handle.emit("sync://status-changed", &status);
                                                    }
                                                }
                                                Err(e) => {
                                                    tracing::error!("SSE auto-sync failed: {}", e);
                                                }
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    }
                    tracing::info!("SSE connection closed, reconnecting...");
                }
                Err(e) => {
                    tracing::error!("SSE connection failed: {}", e);
                    sleep(retry_delay).await;
                    retry_delay = (retry_delay * 2).min(Duration::from_secs(60));
                }
            }
        }
    });

    *sync_state.sse_join_handle.lock().unwrap() = Some(join_handle);
}

/// Stop the Server-Sent Events listener.
pub fn stop_sse_listener(sync_state: &SyncState) {
    sync_state.is_connected.store(false, Ordering::SeqCst);
    let mut handle_guard = sync_state.sse_join_handle.lock().unwrap();
    if let Some(handle) = handle_guard.take() {
        handle.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn make_entry(id: i64, entity_type: &str, entity_id: &str, operation: &str, payload: Option<&str>) -> SyncQueueEntry {
        SyncQueueEntry {
            id,
            entity_type: entity_type.to_string(),
            entity_id: entity_id.to_string(),
            operation: operation.to_string(),
            payload: payload.map(|s| s.to_string()),
            created_at: Some("2026-01-01T00:00:00Z".to_string()),
            retry_count: 0,
        }
    }

    #[test]
    fn coalesce_preserves_order_merges_create_update_drops_unsynced_create_delete_and_orders_parent_first() {
        let entries = vec![
            // Child playlist_track appears before parent playlist in queue
            make_entry(1, "playlist_track", "local_10_5", "create", Some(r#"{"playlistId":"local_10"}"#)),
            // Parent playlist: create + update -> create with merged payload
            make_entry(2, "playlist", "local_10", "create", Some(r#"{"name":"Old","coverUrl":"c.jpg"}"#)),
            make_entry(3, "playlist", "local_10", "update", Some(r#"{"name":"New"}"#)),
            // Never-synced entity: create + delete -> dropped
            make_entry(4, "playlist", "local_99", "create", Some(r#"{"name":"Temp"}"#)),
            make_entry(5, "playlist", "local_99", "delete", None),
            // Previously-synced entity: create + delete -> kept as delete
            make_entry(6, "liked_track", "local_liked_7", "create", Some(r#"{"trackHash":"a|b|c"}"#)),
            make_entry(7, "liked_track", "local_liked_7", "delete", Some(r#"{"trackHash":"a|b|c"}"#)),
            // Second playlist to verify relative order among playlists
            make_entry(8, "playlist", "local_11", "create", Some(r#"{"name":"Second"}"#)),
        ];

        let mut synced = HashSet::new();
        synced.insert(("liked_track".to_string(), "local_liked_7".to_string()));

        let res = coalesce_sync_queue(&entries, &synced);

        assert_eq!(res.dropped_queue_ids, vec![4, 5]);
        assert_eq!(res.items.len(), 4);

        // Parent playlists come first, in their original queue order
        assert_eq!(res.items[0].entity_type, "playlist");
        assert_eq!(res.items[0].entity_id, "local_10");
        assert_eq!(res.items[0].operation, "create");
        assert_eq!(res.items[0].queue_ids, vec![2, 3]);
        let merged: serde_json::Value = serde_json::from_str(res.items[0].payload.as_deref().unwrap()).unwrap();
        assert_eq!(merged["name"], "New");
        assert_eq!(merged["coverUrl"], "c.jpg");

        assert_eq!(res.items[1].entity_type, "playlist");
        assert_eq!(res.items[1].entity_id, "local_11");

        // Child playlist_track follows parent playlists
        assert_eq!(res.items[2].entity_type, "playlist_track");
        assert_eq!(res.items[2].entity_id, "local_10_5");

        // Previously-synced delete is preserved
        assert_eq!(res.items[3].entity_type, "liked_track");
        assert_eq!(res.items[3].operation, "delete");
        assert_eq!(res.items[3].queue_ids, vec![6, 7]);
    }

    #[test]
    fn idempotency_key_is_deterministic_and_partition_errors_handles_failed_items() {
        let item1 = CoalescedQueueItem {
            entity_type: "playlist".to_string(),
            entity_id: "local_1".to_string(),
            operation: "create".to_string(),
            payload: None,
            queue_ids: vec![10, 11],
        };
        let item2 = CoalescedQueueItem {
            entity_type: "liked_track".to_string(),
            entity_id: "local_liked_2".to_string(),
            operation: "create".to_string(),
            payload: None,
            queue_ids: vec![12],
        };
        let change1 = ClientChange {
            entity_type: "playlist".to_string(),
            entity_id: "srv-1".to_string(),
            operation: "create".to_string(),
            payload: serde_json::json!({}),
        };
        let change2 = ClientChange {
            entity_type: "liked_track".to_string(),
            entity_id: "srv-2".to_string(),
            operation: "create".to_string(),
            payload: serde_json::json!({}),
        };

        let k1 = compute_batch_idempotency_key("dev-1", 5, &[10, 11, 12], &[change1.clone(), change2.clone()]);
        let k2 = compute_batch_idempotency_key("dev-1", 5, &[10, 11, 12], &[change1.clone(), change2.clone()]);
        assert_eq!(k1, k2);

        let batch = vec![(item1, change1), (item2, change2)];
        let errs = vec![serde_json::json!({ "entityType": "playlist", "entityId": "srv-1", "error": "boom" })];
        let (confirmed, failed) = partition_batch_errors(&batch, Some(&errs));
        assert_eq!(confirmed, vec![12]);
        assert_eq!(failed, vec![10, 11]);
    }

    #[test]
    fn find_local_track_by_metadata_is_case_insensitive() {
        let db = Database::new_in_memory();
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO tracks (path, title, artist) VALUES ('/music/a.mp3', 'Bohemian Rhapsody', 'Queen')",
            [],
        )
        .unwrap();

        let id = find_local_track_by_metadata(&conn, "bohemian rhapsody", "QUEEN").unwrap();
        assert!(id > 0);
    }

    fn make_history_item(id: &str, played_at: &str) -> SyncHistoryItem {
        SyncHistoryItem {
            id: id.to_string(),
            track_hash: Some("History Song|History Artist|History Album".to_string()),
            title: Some("History Song".to_string()),
            artist: Some("History Artist".to_string()),
            album: Some("History Album".to_string()),
            duration: Some(200),
            duration_played: Some(180),
            source_type: Some("local".to_string()),
            external_id: None,
            played_at: Some(played_at.to_string()),
        }
    }

    #[test]
    fn history_import_is_idempotent_and_preserves_played_at() {
        let db = Database::new_in_memory();
        let conn = db.conn.lock().unwrap();
        let item = make_history_item("play_remote_1", "2025-11-30T23:00:00Z");

        assert!(import_history_item(&conn, &item).unwrap());
        // Re-pulling the same event (cursor reset, full sync) must not double-count.
        assert!(!import_history_item(&conn, &item).unwrap());

        let (count, played_at): (i64, String) = conn
            .query_row("SELECT COUNT(*), MAX(played_at) FROM play_history", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(played_at, "2025-11-30 23:00:00");
        assert_eq!(
            conn.query_row(
                "SELECT COUNT(*) FROM play_history WHERE strftime('%Y-%m', played_at) = '2025-11'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap(),
            1
        );
    }

    #[test]
    fn history_import_backfills_legacy_rows_without_remote_id() {
        let db = Database::new_in_memory();
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO tracks (path, title, artist, album, duration)
             VALUES ('/music/h.mp3', 'History Song', 'History Artist', 'History Album', 200)",
            [],
        )
        .unwrap();
        let track_id: i64 = conn
            .query_row("SELECT id FROM tracks LIMIT 1", [], |row| row.get(0))
            .unwrap();
        conn.execute(
            "INSERT INTO play_history (track_id, duration_played, played_at)
             VALUES (?1, 180, '2025-11-30 23:00:00')",
            rusqlite::params![track_id],
        )
        .unwrap();

        // Same play recorded before remote ids existed arrives 1s later from the server.
        let item = make_history_item("play_remote_legacy", "2025-11-30T23:00:01Z");
        assert!(!import_history_item(&conn, &item).unwrap());

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM play_history", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
        let remote: Option<String> = conn
            .query_row("SELECT remote_id FROM play_history LIMIT 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(remote.as_deref(), Some("play_remote_legacy"));
    }

    fn library_change(
        operation: &str,
        server_id: &str,
        payload: serde_json::Value,
    ) -> ServerChange {
        ServerChange {
            entity_type: "library_track".to_string(),
            entity_id: server_id.to_string(),
            operation: operation.to_string(),
            payload,
        }
    }

    fn library_payload(title: &str) -> serde_json::Value {
        serde_json::json!({
            "trackHash": format!("{}|Artist|Album", title),
            "title": title,
            "artist": "Artist",
            "album": "Album",
            "duration": 200,
            "format": "AAC",
            "bitrate": 96,
            "sourceType": "youtube",
            "externalId": format!("ext-{}", title),
        })
    }

    #[test]
    fn delta_library_track_create_imports_placeholder_and_is_idempotent() {
        let db = Database::new_in_memory();
        let conn = db.conn.lock().unwrap();
        let change = library_change("create", "srv-lib-1", library_payload("New Song"));

        apply_single_server_change_with_conn(&conn, &change).unwrap();

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
        let track_id: i64 = conn
            .query_row(
                "SELECT id FROM tracks WHERE path = ?1",
                rusqlite::params!["sync://New Song|Artist|Album"],
                |row| row.get(0),
            )
            .unwrap();
        let mapping: Option<String> = conn
            .query_row(
                "SELECT server_id FROM sync_id_map
                 WHERE local_id = ?1 AND entity_type = 'library_track'",
                rusqlite::params![format!("lib_{}", track_id)],
                |row| row.get(0),
            )
            .ok();
        assert_eq!(mapping.as_deref(), Some("srv-lib-1"));

        // Re-delivery (page overlap, cursor reset) must not duplicate.
        apply_single_server_change_with_conn(&conn, &change).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn delta_library_track_delete_keeps_referenced_and_real_tracks() {
        let db = Database::new_in_memory();
        let conn = db.conn.lock().unwrap();

        // A placeholder still used by a playlist must survive the library delete.
        apply_single_server_change_with_conn(
            &conn,
            &library_change("create", "srv-lib-2", library_payload("Playlist Song")),
        )
        .unwrap();
        let referenced_id: i64 = conn
            .query_row("SELECT id FROM tracks LIMIT 1", [], |row| row.get(0))
            .unwrap();
        let playlist_id = queries::create_playlist(&conn, "Keep", None).unwrap();
        conn.execute(
            "INSERT INTO playlist_tracks (playlist_id, track_id) VALUES (?1, ?2)",
            rusqlite::params![playlist_id, referenced_id],
        )
        .unwrap();

        apply_single_server_change_with_conn(
            &conn,
            &library_change("delete", "srv-lib-2", serde_json::json!({})),
        )
        .unwrap();
        let still_there: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM tracks WHERE id = ?1",
                rusqlite::params![referenced_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(still_there, 1);

        // An unreferenced placeholder is removed.
        apply_single_server_change_with_conn(
            &conn,
            &library_change("create", "srv-lib-3", library_payload("Unused Song")),
        )
        .unwrap();
        let unused_id: i64 = conn
            .query_row(
                "SELECT id FROM tracks WHERE id != ?1 LIMIT 1",
                rusqlite::params![referenced_id],
                |row| row.get(0),
            )
            .unwrap();
        apply_single_server_change_with_conn(
            &conn,
            &library_change("delete", "srv-lib-3", serde_json::json!({})),
        )
        .unwrap();
        let gone: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM tracks WHERE id = ?1",
                rusqlite::params![unused_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(gone, 0);

        // A real local file must never be deleted by a library delete.
        conn.execute(
            "INSERT INTO tracks (path, title, artist) VALUES ('/music/real.flac', 'Real', 'Artist')",
            [],
        )
        .unwrap();
        let real_id: i64 = conn
            .query_row(
                "SELECT id FROM tracks WHERE path = '/music/real.flac'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        queries::store_id_mapping(
            &conn,
            &format!("lib_{}", real_id),
            "library_track",
            "srv-lib-4",
        )
        .unwrap();
        apply_single_server_change_with_conn(
            &conn,
            &library_change("delete", "srv-lib-4", serde_json::json!({})),
        )
        .unwrap();
        let real_still: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM tracks WHERE id = ?1",
                rusqlite::params![real_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(real_still, 1, "real local tracks must not be deleted");
    }

    #[test]
    fn pending_sync_queue_count_excludes_exhausted_retries() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute(
            "CREATE TABLE sync_queue (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                entity_type TEXT NOT NULL,
                entity_id TEXT NOT NULL,
                operation TEXT NOT NULL,
                payload TEXT,
                created_at TEXT DEFAULT CURRENT_TIMESTAMP,
                retry_count INTEGER NOT NULL DEFAULT 0
            )",
            [],
        )
        .unwrap();

        let id1 = queries::enqueue_sync_change(&conn, "playlist", "local_1", "create", None).unwrap();
        let id2 = queries::enqueue_sync_change(&conn, "playlist", "local_2", "create", None).unwrap();

        assert_eq!(queries::get_sync_queue_count(&conn).unwrap(), 2);
        assert_eq!(queries::get_pending_sync_queue_count(&conn, MAX_RETRY_COUNT).unwrap(), 2);

        conn.execute(
            "UPDATE sync_queue SET retry_count = ?1 WHERE id = ?2",
            rusqlite::params![MAX_RETRY_COUNT, id1],
        )
        .unwrap();
        assert_eq!(queries::get_sync_queue_count(&conn).unwrap(), 2);
        assert_eq!(queries::get_pending_sync_queue_count(&conn, MAX_RETRY_COUNT).unwrap(), 1);

        conn.execute(
            "UPDATE sync_queue SET retry_count = ?1 WHERE id = ?2",
            rusqlite::params![MAX_RETRY_COUNT + 1, id2],
        )
        .unwrap();
        assert_eq!(queries::get_sync_queue_count(&conn).unwrap(), 2);
        assert_eq!(queries::get_pending_sync_queue_count(&conn, MAX_RETRY_COUNT).unwrap(), 0);
    }
}
