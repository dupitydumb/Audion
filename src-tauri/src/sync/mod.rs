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
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::time::sleep;
use futures::StreamExt;
use tauri::Emitter;

// ─── Constants ───────────────────────────────────────────────────────────────

/// The sync server URL. Update this to your deployed server URL.
/// During development, use localhost or a tunnel.
pub const DEFAULT_SERVER_URL: &str = "https://api.audionplayer.com";

/// Max retry count before skipping a sync queue entry.
pub const MAX_RETRY_COUNT: i32 = 10;

/// Max changes per push request to avoid server timeouts.
const PUSH_CHUNK_SIZE: usize = 500;

/// Soft byte ceiling per push batch (well under server's 2 MiB bodyLimit).
const PUSH_MAX_BATCH_BYTES: usize = 1_200_000;

/// Keyset page size for paginated `GET /sync/full` requests.
const FULL_SYNC_PAGE_LIMIT: usize = 2000;

/// Safety cap on paginated `GET /sync/full` follow-up pages (2000 * 100 = 200k tracks).
const MAX_FULL_SYNC_PAGES: usize = 100;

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
    #[serde(default)]
    pub failed_changes: i64,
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
struct SyncFullPagination {
    #[serde(rename = "libraryNextAfter", default)]
    library_next_after: Option<String>,
    #[serde(rename = "libraryHasMore", default)]
    library_has_more: bool,
    #[serde(rename = "likedNextAfter", default)]
    liked_next_after: Option<String>,
    #[serde(rename = "likedHasMore", default)]
    liked_has_more: bool,
    #[serde(rename = "hasMore", default)]
    has_more: bool,
}

#[derive(Debug, Deserialize)]
struct SyncFullResponse {
    cursor: i64,
    #[serde(default)]
    playlists: Vec<serde_json::Value>,
    #[serde(rename = "deletedPlaylistIds", default)]
    deleted_playlist_ids: Vec<String>,
    #[serde(rename = "deletedLikedTrackHashes", default)]
    deleted_liked_track_hashes: Vec<String>,
    #[serde(rename = "deletedLibraryTrackHashes", default)]
    deleted_library_track_hashes: Vec<String>,
    #[serde(rename = "likedTracks", default)]
    liked_tracks: Vec<serde_json::Value>,
    #[serde(rename = "libraryTracks", default)]
    library_tracks: Vec<serde_json::Value>,
    settings: Option<serde_json::Value>,
    usage: Option<serde_json::Value>,
    limits: Option<serde_json::Value>,
    #[serde(default)]
    pagination: Option<SyncFullPagination>,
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

static SYNC_NOTIFY_STATE: OnceLock<SyncState> = OnceLock::new();
static QUEUE_NOTIFY_SCHEDULED: AtomicBool = AtomicBool::new(false);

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
        let state = Self {
            is_syncing: Arc::new(AtomicBool::new(false)),
            server_url: Arc::new(Mutex::new(DEFAULT_SERVER_URL.to_string())),
            app_handle: Some(handle),
            provider_mode: Arc::new(Mutex::new(crate::sync::provider::ProviderMode::Local)),
            sse_join_handle: Arc::new(Mutex::new(None)),
            is_connected: Arc::new(AtomicBool::new(false)),
            db,
        };
        let _ = SYNC_NOTIFY_STATE.set(state.clone());
        state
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

/// Emit the latest SyncStatus to the frontend (if AppHandle is available).
pub fn emit_sync_status(sync_state: &SyncState, status: &SyncStatus) {
    if let Some(handle) = &sync_state.app_handle {
        let _ = handle.emit("sync://status-changed", status);
    }
}

/// Schedule a lightweight, 150ms-debounced `sync://status-changed` broadcast after a local
/// mutation enqueues a `sync_queue` row. Safe to call while holding the SQLite connection lock
/// (reads status asynchronously after the caller releases the lock; no-op in unit tests).
pub fn schedule_status_emit() {
    let Some(state) = SYNC_NOTIFY_STATE.get().cloned() else {
        return;
    };
    if QUEUE_NOTIFY_SCHEDULED
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    tauri::async_runtime::spawn(async move {
        sleep(Duration::from_millis(150)).await;
        QUEUE_NOTIFY_SCHEDULED.store(false, Ordering::SeqCst);
        if let Ok(status) = get_sync_status(&state.db, &state) {
            emit_sync_status(&state, &status);
        }
    });
}

// ─── Sync Service ───────────────────────────────────────────────────────────

/// Get the current sync status.
pub fn get_sync_status(db: &Database, sync_state: &SyncState) -> Result<SyncStatus, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;

    let pending =
        queries::get_pending_sync_queue_count(&conn, MAX_RETRY_COUNT).map_err(|e| e.to_string())?;
    let failed =
        queries::get_failed_sync_queue_count(&conn, MAX_RETRY_COUNT).map_err(|e| e.to_string())?;

    let last_sync_at = queries::get_sync_meta(&conn, "last_sync_at").map_err(|e| e.to_string())?;

    let last_error = queries::get_sync_meta(&conn, "last_sync_error").map_err(|e| e.to_string())?;

    Ok(SyncStatus {
        is_syncing: sync_state.is_syncing.load(Ordering::Relaxed),
        last_sync_at,
        pending_changes: pending,
        failed_changes: failed,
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

    if let Ok(starting_status) = get_sync_status(db, sync_state) {
        emit_sync_status(sync_state, &starting_status);
    }

    let result = perform_sync_inner(db, sync_state).await;

    sync_state.is_syncing.store(false, Ordering::SeqCst);

    if let Err(e) = result {
        tracing::error!("Sync failed: {}", e);
        if let Ok(conn) = db.conn.lock() {
            let _ = queries::set_sync_meta(&conn, "last_sync_error", &e);
        }
        if let Ok(err_status) = get_sync_status(db, sync_state) {
            emit_sync_status(sync_state, &err_status);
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
        status.last_error = None;
    }

    status.is_syncing = false;
    emit_sync_status(sync_state, &status);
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

/// Partition a slice into batches bounded by BOTH item count (`max_items`) and estimated
/// serialized JSON byte size (`max_bytes`). Always puts at least 1 item per batch so an
/// oversized single item never loops infinitely.
fn chunk_by_count_and_bytes<'a, T, F>(
    items: &'a [T],
    max_items: usize,
    max_bytes: usize,
    estimate_bytes: F,
) -> Vec<&'a [T]>
where
    F: Fn(&T) -> usize,
{
    if items.is_empty() {
        return Vec::new();
    }
    let max_items = max_items.max(1);
    let mut batches = Vec::new();
    let mut start = 0usize;
    let mut batch_bytes = 0usize;

    for (i, item) in items.iter().enumerate() {
        let item_bytes = estimate_bytes(item);
        let count_in_batch = i - start;
        if count_in_batch > 0 && (count_in_batch >= max_items || batch_bytes + item_bytes > max_bytes) {
            batches.push(&items[start..i]);
            start = i;
            batch_bytes = item_bytes;
        } else {
            batch_bytes += item_bytes;
        }
    }
    if start < items.len() {
        batches.push(&items[start..]);
    }
    batches
}

fn estimate_client_change_bytes(change: &ClientChange) -> usize {
    serde_json::to_vec(change).map(|v| v.len() + 2).unwrap_or(512)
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

    // 3. Push in count- and byte-bounded chunks (or send a single pull-only push if no local changes)
    let total_changes = prepared_items.len();
    let batches: Vec<&[(CoalescedQueueItem, ClientChange)]> = if prepared_items.is_empty() {
        vec![&[]]
    } else {
        chunk_by_count_and_bytes(
            &prepared_items,
            PUSH_CHUNK_SIZE,
            PUSH_MAX_BATCH_BYTES,
            |(_, c)| estimate_client_change_bytes(c),
        )
    };
    let total_batches = batches.len();

    emit_progress(
        sync_state,
        "sync",
        &if total_changes > 0 {
            format!("Pushing {} changes to server...", total_changes)
        } else {
            "Checking for updates...".to_string()
        },
        0,
        total_changes,
    );

    let mut sent_changes = 0usize;
    let mut server_has_more = false;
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

        let resp_body = auth::authenticated_request_idempotent(
            db,
            &server_url,
            "POST",
            "/sync/push",
            Some(&body_json),
        )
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
            let full_status = Box::pin(perform_full_sync_inner(db, sync_state)).await?;
            if full_status.pending_changes > 0 {
                schedule_status_emit();
            }
            return Ok(full_status);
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
            &if response.server_changes.is_empty() {
                format!("Synced batch {}/{}", batch_idx + 1, total_batches)
            } else {
                format!("Applying {} server changes...", response.server_changes.len())
            },
            sent_changes,
            total_changes,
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

        server_has_more = response.has_more;
        sent_changes += batch.len();
        if total_changes > 0 {
            emit_progress(
                sync_state,
                "sync",
                &format!("Synced {}/{} changes", sent_changes, total_changes),
                sent_changes,
                total_changes,
            );
        }
    }

    // Only drain additional server change pages when the last push actually reported hasMore=true
    // (avoids an unnecessary second round-trip on every normal delta sync).
    if server_has_more {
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
            let resp_body = auth::authenticated_request_idempotent(
                db,
                &server_url,
                "POST",
                "/sync/push",
                Some(&body_json),
            )
            .await?;
            let response: SyncPushResponse = serde_json::from_str(&resp_body).map_err(|e| {
                format!(
                    "Failed to parse pull page response: {} — Raw body: {}",
                    e, resp_body
                )
            })?;

            if response.cursor_expired == Some(true) {
                tracing::warn!("Server reported cursor_expired=true during pull — triggering full sync");
                let full_status = Box::pin(perform_full_sync_inner(db, sync_state)).await?;
                if full_status.pending_changes > 0 {
                    schedule_status_emit();
                }
                return Ok(full_status);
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

/// Best-effort request to ask the cloud server to soft-delete exact duplicate playlists
/// (identical name + identical track set) created by earlier versions. Silently ignores 404
/// on servers that do not expose `/sync/deduplicate`.
pub async fn deduplicate_server_playlists(db: &Database, sync_state: &SyncState) {
    let server_url = sync_state.server_url.lock().unwrap().clone();
    match auth::authenticated_request_idempotent(
        db,
        &server_url,
        "POST",
        "/sync/deduplicate",
        Some("{}"),
    )
    .await
    {
        Ok(body) => {
            tracing::info!("Server playlist deduplication response: {}", body);
        }
        Err(e) => {
            tracing::debug!("Server playlist deduplication skipped: {}", e);
        }
    }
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

    if let Ok(starting_status) = get_sync_status(db, sync_state) {
        emit_sync_status(sync_state, &starting_status);
    }

    let result = perform_full_sync_inner(db, sync_state).await;

    sync_state.is_syncing.store(false, Ordering::SeqCst);

    if let Err(e) = result {
        tracing::error!("Full sync failed: {}", e);
        if let Ok(conn) = db.conn.lock() {
            let _ = queries::set_sync_meta(&conn, "last_sync_error", &e);
        }
        if let Ok(err_status) = get_sync_status(db, sync_state) {
            emit_sync_status(sync_state, &err_status);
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
        status.last_error = None;
    }

    status.is_syncing = false;
    emit_sync_status(sync_state, &status);
    Ok(status)
}

/// Fetch `/sync/full` using keyset pagination (`limit=2000`) so large libraries never hit the
/// 30s single-request timeout, while remaining 100% compatible with servers that ignore `limit`.
async fn fetch_paginated_full_sync(
    db: &Database,
    sync_state: &SyncState,
    server_url: &str,
    section: Option<&str>,
) -> Result<SyncFullResponse, String> {
    let first_path = match section {
        Some(sec) => format!("/sync/full?section={}&limit={}", sec, FULL_SYNC_PAGE_LIMIT),
        None => format!("/sync/full?limit={}", FULL_SYNC_PAGE_LIMIT),
    };
    let resp_body = auth::authenticated_request(db, server_url, "GET", &first_path, None).await?;
    let mut combined: SyncFullResponse = serde_json::from_str(&resp_body).map_err(|e| {
        format!(
            "Failed to parse full sync response: {} — Raw body: {}",
            e, resp_body
        )
    })?;

    let mut next_library_after = combined
        .pagination
        .as_ref()
        .filter(|p| p.library_has_more)
        .and_then(|p| p.library_next_after.clone());
    let mut next_liked_after = combined
        .pagination
        .as_ref()
        .filter(|p| p.liked_has_more)
        .and_then(|p| p.liked_next_after.clone());

    let mut page_num = 1usize;
    while (next_library_after.is_some() || next_liked_after.is_some())
        && page_num < MAX_FULL_SYNC_PAGES
    {
        page_num += 1;
        if let Some(after) = next_library_after.take() {
            emit_progress(
                sync_state,
                "pull",
                &format!(
                    "Downloading library tracks (page {}, {} loaded)...",
                    page_num,
                    combined.library_tracks.len()
                ),
                0,
                0,
            );
            let path = format!(
                "/sync/full?section=library&limit={}&libraryAfter={}",
                FULL_SYNC_PAGE_LIMIT,
                urlencoding::encode(&after)
            );
            let page_body = auth::authenticated_request(db, server_url, "GET", &path, None).await?;
            let page: SyncFullResponse = serde_json::from_str(&page_body).map_err(|e| {
                format!(
                    "Failed to parse full sync library page {}: {}",
                    page_num, e
                )
            })?;
            combined.cursor = combined.cursor.max(page.cursor);
            combined.library_tracks.extend(page.library_tracks);
            next_library_after = page
                .pagination
                .as_ref()
                .filter(|p| p.library_has_more)
                .and_then(|p| p.library_next_after.clone());
        } else if let Some(after) = next_liked_after.take() {
            emit_progress(
                sync_state,
                "pull",
                &format!(
                    "Downloading liked tracks (page {}, {} loaded)...",
                    page_num,
                    combined.liked_tracks.len()
                ),
                0,
                0,
            );
            let path = format!(
                "/sync/full?section=liked&limit={}&likedAfter={}",
                FULL_SYNC_PAGE_LIMIT,
                urlencoding::encode(&after)
            );
            let page_body = auth::authenticated_request(db, server_url, "GET", &path, None).await?;
            let page: SyncFullResponse = serde_json::from_str(&page_body).map_err(|e| {
                format!("Failed to parse full sync liked page {}: {}", page_num, e)
            })?;
            combined.cursor = combined.cursor.max(page.cursor);
            combined.liked_tracks.extend(page.liked_tracks);
            next_liked_after = page
                .pagination
                .as_ref()
                .filter(|p| p.liked_has_more)
                .and_then(|p| p.liked_next_after.clone());
        }
    }

    Ok(combined)
}

async fn perform_full_sync_inner(
    db: &Database,
    sync_state: &SyncState,
) -> Result<SyncStatus, String> {
    // ── Step 1: Pull existing data from server ──────────────────────────
    emit_progress(sync_state, "pull", "Downloading data from server...", 0, 0);

    let server_url = sync_state.server_url.lock().unwrap().clone();
    let response = fetch_paginated_full_sync(db, sync_state, &server_url, None).await?;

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

    // Apply library tracks (and reconcile deleted library placeholders) from server
    apply_full_sync_library_tracks(
        db,
        &response.library_tracks,
        &response.deleted_library_track_hashes,
        sync_state,
    )?;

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

#[derive(Debug, Clone)]
struct PendingInitialUpload {
    change: ClientChange,
    id_map_local_id: String,
    id_map_entity_type: &'static str,
    id_map_server_id: String,
    playlist_local_id: Option<i64>,
}

/// Commit ID mappings and sync cursor for a successfully pushed initial-sync chunk.
/// Skips items that the server reported in `response.errors` so they remain unmapped and
/// will be retried cleanly on the next sync attempt.
fn commit_initial_upload_chunk(
    conn: &rusqlite::Connection,
    chunk: &[PendingInitialUpload],
    response: &SyncPushResponse,
) -> Result<usize, String> {
    let mut failed_indices = std::collections::HashSet::new();
    if let Some(errs) = response.errors.as_deref() {
        for err in errs {
            if let Some(idx) = err.get("index").and_then(|v| v.as_u64()) {
                if (idx as usize) < chunk.len() {
                    failed_indices.insert(idx as usize);
                }
            } else if let (Some(et), Some(eid)) = (
                err.get("entityType").and_then(|v| v.as_str()),
                err.get("entityId").and_then(|v| v.as_str()),
            ) {
                for (i, item) in chunk.iter().enumerate() {
                    if item.change.entity_type == et && item.change.entity_id == eid {
                        failed_indices.insert(i);
                    }
                }
            }
        }
    }

    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let mut committed = 0usize;
    for (i, item) in chunk.iter().enumerate() {
        if failed_indices.contains(&i) {
            continue;
        }
        queries::store_id_mapping(
            &tx,
            &item.id_map_local_id,
            item.id_map_entity_type,
            &item.id_map_server_id,
        )
        .map_err(|e| e.to_string())?;
        if let Some(pl_id) = item.playlist_local_id {
            queries::set_playlist_server_id(&tx, pl_id, &item.id_map_server_id)
                .map_err(|e| e.to_string())?;
        }
        committed += 1;
    }
    queries::set_sync_meta(&tx, "sync_cursor", &response.new_cursor.to_string())
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(committed)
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

    // 2. Build pending upload list WITHOUT persisting sync_id_map rows before HTTP upload.
    //    ID mappings are committed atomically per chunk after the server confirms each chunk,
    //    so a mid-upload network failure cleanly resumes from the remaining unmapped items.
    let mut pending_items: Vec<PendingInitialUpload> = Vec::new();

    // Playlists + their tracks
    for (playlist, tracks) in &playlist_tracks_map {
        let (existing_playlist_id, is_subsonic) = {
            let conn = db.conn.lock().map_err(|e| e.to_string())?;
            let playlist_local_id = playlist.id.to_string();
            let mapped_id =
                queries::get_server_id(&conn, &playlist_local_id, "playlist").unwrap_or(None);
            let table_server_id =
                queries::get_playlist_server_id(&conn, playlist.id).unwrap_or(None);
            let existing = match (mapped_id, table_server_id) {
                (Some(id), _) => Some(id),
                (None, Some(sid)) => {
                    // Repair missing sync_id_map entry (e.g. after logout/re-login) so we never
                    // mint a second server UUID and duplicate the playlist.
                    let _ = queries::store_id_mapping(&conn, &playlist_local_id, "playlist", &sid);
                    Some(sid)
                }
                (None, None) => None,
            };
            let subsonic =
                queries::get_server_id(&conn, &playlist_local_id, "subsonic_playlist")
                    .unwrap_or(None)
                    .is_some();
            (existing, subsonic)
        };

        if is_subsonic {
            continue;
        }

        let playlist_local_id = playlist.id.to_string();
        let playlist_server_id = if let Some(existing_id) = existing_playlist_id {
            existing_id
        } else {
            let new_server_id = uuid::Uuid::new_v4().to_string();
            pending_items.push(PendingInitialUpload {
                change: ClientChange {
                    entity_type: "playlist".to_string(),
                    entity_id: new_server_id.clone(),
                    operation: "create".to_string(),
                    payload: serde_json::json!({
                        "name": playlist.name,
                        "coverUrl": queries::sanitize_sync_cover_url(playlist.cover_url.as_deref()),
                        "createdAt": playlist.created_at,
                    }),
                },
                id_map_local_id: playlist_local_id,
                id_map_entity_type: "playlist",
                id_map_server_id: new_server_id.clone(),
                playlist_local_id: Some(playlist.id),
            });
            new_server_id
        };

        // Tracks in this playlist (still enqueue any unmapped tracks even if the playlist
        // itself was already uploaded in an earlier chunk before a failure)
        for (position, track) in tracks.iter().enumerate() {
            let pt_local_id = format!("{}_{}", playlist.id, track.id);
            let already_mapped = {
                let conn = db.conn.lock().map_err(|e| e.to_string())?;
                queries::get_server_id(&conn, &pt_local_id, "playlist_track")
                    .unwrap_or(None)
                    .is_some()
            };
            if already_mapped {
                continue;
            }

            let track_hash = build_track_hash(track);
            let pt_server_id = uuid::Uuid::new_v4().to_string();
            pending_items.push(PendingInitialUpload {
                change: ClientChange {
                    entity_type: "playlist_track".to_string(),
                    entity_id: pt_server_id.clone(),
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
                        "coverUrl": queries::sanitize_sync_cover_url(track.cover_url.as_deref()),
                    }),
                },
                id_map_local_id: pt_local_id,
                id_map_entity_type: "playlist_track",
                id_map_server_id: pt_server_id,
                playlist_local_id: None,
            });
        }
    }

    // Liked tracks
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let liked_tracks = queries::get_liked_tracks(&conn).map_err(|e| e.to_string())?;
        for track in &liked_tracks {
            if track.path.starts_with("sync://") || track.source_type.as_deref() == Some("subsonic")
            {
                continue;
            }

            let track_hash = build_track_hash(track);
            let liked_local_id = format!("liked_{}", track.id);

            let existing =
                queries::get_server_id(&conn, &liked_local_id, "liked_track").unwrap_or(None);
            if existing.is_some() {
                continue;
            }
            let liked_server_id = uuid::Uuid::new_v4().to_string();

            pending_items.push(PendingInitialUpload {
                change: ClientChange {
                    entity_type: "liked_track".to_string(),
                    entity_id: liked_server_id.clone(),
                    operation: "create".to_string(),
                    payload: serde_json::json!({
                        "trackHash": track_hash,
                        "title": track.title,
                        "artist": track.artist,
                        "album": track.album,
                        "duration": track.duration,
                        "externalId": track.external_id,
                        "sourceType": track.source_type,
                        "coverUrl": queries::sanitize_sync_cover_url(track.cover_url.as_deref()),
                    }),
                },
                id_map_local_id: liked_local_id,
                id_map_entity_type: "liked_track",
                id_map_server_id: liked_server_id,
                playlist_local_id: None,
            });
        }
    }

    // Full track library
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let all_tracks = queries::get_all_tracks_lightweight(&conn).map_err(|e| e.to_string())?;
        for track in &all_tracks {
            if track.path.starts_with("sync://") || track.source_type.as_deref() == Some("subsonic")
            {
                continue;
            }

            let track_hash = build_track_hash(track);
            let lib_local_id = format!("lib_{}", track.id);

            let existing =
                queries::get_server_id(&conn, &lib_local_id, "library_track").unwrap_or(None);
            if existing.is_some() {
                continue;
            }
            let lib_server_id = uuid::Uuid::new_v4().to_string();

            pending_items.push(PendingInitialUpload {
                change: ClientChange {
                    entity_type: "library_track".to_string(),
                    entity_id: lib_server_id.clone(),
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
                        "coverUrl": queries::sanitize_sync_cover_url(track.cover_url.as_deref()),
                    }),
                },
                id_map_local_id: lib_local_id,
                id_map_entity_type: "library_track",
                id_map_server_id: lib_server_id,
                playlist_local_id: None,
            });
        }
    }

    if pending_items.is_empty() {
        tracing::info!("No local data to push to server");
        emit_progress(sync_state, "push", "Nothing to upload", 0, 0);
        return Ok(());
    }

    let total_changes = pending_items.len();
    let chunks = chunk_by_count_and_bytes(
        &pending_items,
        PUSH_CHUNK_SIZE,
        PUSH_MAX_BATCH_BYTES,
        |item| estimate_client_change_bytes(&item.change),
    );
    let total_chunks = chunks.len();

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

    // 3. Push to server in count- and byte-bounded chunks and commit sync_id_map only after each chunk succeeds
    let device_id = auth::get_or_create_device_id(db)?;
    let mut sent: usize = 0;

    for (chunk_idx, chunk) in chunks.into_iter().enumerate() {
        let cursor = auth::get_sync_cursor(db)?;
        let chunk_changes: Vec<ClientChange> = chunk.iter().map(|i| i.change.clone()).collect();

        let idempotency_key =
            compute_batch_idempotency_key(&device_id, cursor, &[], &chunk_changes);

        let push_body = SyncPushRequest {
            cursor,
            device_id: device_id.clone(),
            idempotency_key: Some(idempotency_key),
            changes: chunk_changes,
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

        let response_text = auth::authenticated_request_idempotent(
            db,
            &server_url,
            "POST",
            "/sync/push",
            Some(&body_json),
        )
        .await?;

        let response: SyncPushResponse = serde_json::from_str(&response_text).map_err(|e| {
            format!(
                "Failed to parse push response (chunk {}): {}",
                chunk_idx + 1,
                e
            )
        })?;

        let committed = {
            let conn = db.conn.lock().map_err(|e| e.to_string())?;
            commit_initial_upload_chunk(&conn, chunk, &response)?
        };

        sent += chunk.len();

        tracing::info!(
            "Chunk {}/{} pushed — {}/{} mapped, {} total sent, new cursor: {}",
            chunk_idx + 1,
            total_chunks,
            committed,
            chunk.len(),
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

        // Check if we already have this playlist locally by server_id first, then adopt an
        // unmapped local playlist with the same name to prevent duplication across re-logins.
        let existing_by_server =
            queries::find_playlist_by_server_id(&conn, server_id).map_err(|e| e.to_string())?;

        let local_playlist_id = if let Some(id) = existing_by_server {
            queries::restore_playlist(&conn, id, name, cover_url).map_err(|e| e.to_string())?;
            // Always repair sync_id_map (logout clears sync_id_map while playlists.server_id persists)
            let _ = queries::store_id_mapping(&conn, &id.to_string(), "playlist", server_id);
            id
        } else if let Some(id) =
            queries::find_unmapped_playlist_by_name(&conn, name).map_err(|e| e.to_string())?
        {
            queries::restore_playlist(&conn, id, name, cover_url).map_err(|e| e.to_string())?;
            queries::set_playlist_server_id(&conn, id, server_id).map_err(|e| e.to_string())?;
            let _ = queries::store_id_mapping(&conn, &id.to_string(), "playlist", server_id);
            tracing::info!(
                "Adopted unmapped local playlist '{}' (local_id={}, server_id={})",
                name,
                id,
                server_id
            );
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
                let pt_server_id = track_val.get("id").and_then(|v| v.as_str()).unwrap_or("");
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
                    if !pt_server_id.is_empty() {
                        let pt_local_id = format!("{}_{}", local_playlist_id, track_id);
                        let _ = queries::store_id_mapping(
                            &conn,
                            &pt_local_id,
                            "playlist_track",
                            pt_server_id,
                        );
                    }
                }
            }
        }

        if existing_by_server.is_some() {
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
    // 1. Try to find by title + artist (+ album when available) in existing local tracks
    if let (Some(t), Some(a)) = (title, artist) {
        if let Ok(track_id) = find_local_track_by_metadata_with_album(conn, t, a, album) {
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
        if let Ok(track_id) = find_local_track_by_metadata_with_album(conn, t, a, album) {
            backfill_track_cover_url(conn, track_id, cover_url);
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
        backfill_track_cover_url(conn, track_id, cover_url);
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
/// Matches by `sync_id_map` (`server_id`) first, falling back to `sync://{track_hash}`
/// if `sync_id_map` was cleared or the server_id differs.
fn remove_synced_library_track(
    conn: &rusqlite::Connection,
    server_id: &str,
    track_hash: Option<&str>,
) -> Result<(), String> {
    let mut local_id_opt: Option<String> = if !server_id.is_empty() {
        conn.query_row(
            "SELECT local_id FROM sync_id_map
             WHERE server_id = ?1 AND entity_type = 'library_track' LIMIT 1",
            rusqlite::params![server_id],
            |row| row.get(0),
        )
        .ok()
    } else {
        None
    };

    let track_id_opt: Option<i64> = if let Some(ref local_id) = local_id_opt {
        local_id
            .strip_prefix("lib_")
            .and_then(|raw| raw.parse::<i64>().ok())
    } else if let Some(hash) = track_hash.filter(|h| !h.is_empty()) {
        let sync_path = format!("sync://{}", hash);
        conn.query_row(
            "SELECT id FROM tracks WHERE path = ?1 LIMIT 1",
            rusqlite::params![sync_path],
            |row| row.get(0),
        )
        .ok()
    } else {
        None
    };

    let Some(track_id) = track_id_opt else {
        return Ok(());
    };
    if local_id_opt.is_none() {
        local_id_opt = Some(format!("lib_{}", track_id));
    }
    let local_id = local_id_opt.unwrap();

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
/// Creates placeholder tracks so the library view shows what's synced across devices, and
/// removes unreferenced `sync://` placeholders listed in `deleted_library_track_hashes`.
fn apply_full_sync_library_tracks(
    db: &Database,
    library_tracks: &[serde_json::Value],
    deleted_library_track_hashes: &[String],
    sync_state: &SyncState,
) -> Result<(), String> {
    let total = library_tracks.len();
    if total > 0 {
        emit_progress(
            sync_state,
            "pull",
            &format!("Importing {} library tracks...", total),
            0,
            total,
        );
    }

    let conn = db.conn.lock().map_err(|e| e.to_string())?;

    let mut imported = 0usize;
    for (i, lt) in library_tracks.iter().enumerate() {
        let server_id = lt.get("id").and_then(|v| v.as_str()).unwrap_or("");
        match import_library_track_from_payload(&conn, server_id, lt) {
            Ok(true) => imported += 1,
            Ok(false) => {}
            Err(e) => tracing::warn!("Failed to create library track: {}", e),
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

    for deleted_hash in deleted_library_track_hashes {
        if let Err(e) = remove_synced_library_track(&conn, "", Some(deleted_hash.as_str())) {
            tracing::warn!(
                "Failed to reconcile deleted library track {}: {}",
                deleted_hash,
                e
            );
        }
    }

    tracing::info!(
        "Imported {}/{} library tracks from server ({} already existed, {} tombstones checked)",
        imported,
        total,
        total.saturating_sub(imported),
        deleted_library_track_hashes.len(),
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
    let response =
        fetch_paginated_full_sync(db, sync_state, &server_url, Some("library")).await?;

    apply_full_sync_library_tracks(
        db,
        &response.library_tracks,
        &response.deleted_library_track_hashes,
        sync_state,
    )?;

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
                        let _ = queries::store_id_mapping(
                            &conn,
                            &local_id.to_string(),
                            "playlist",
                            &change.entity_id,
                        );
                        tracing::info!(
                            "Restored local playlist {} (server_id={})",
                            local_id,
                            change.entity_id
                        );
                    } else if let Some(local_id) =
                        queries::find_unmapped_playlist_by_name(&conn, name)
                            .map_err(|e| e.to_string())?
                    {
                        queries::restore_playlist(&conn, local_id, name, cover_url)
                            .map_err(|e| e.to_string())?;
                        queries::set_playlist_server_id(&conn, local_id, &change.entity_id)
                            .map_err(|e| e.to_string())?;
                        let _ = queries::store_id_mapping(
                            &conn,
                            &local_id.to_string(),
                            "playlist",
                            &change.entity_id,
                        );
                        tracing::info!(
                            "Adopted unmapped local playlist {} (server_id={})",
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
                        if let Some(cover_val) = change.payload.get("coverUrl") {
                            if cover_val.is_null() {
                                queries::update_playlist_cover(&conn, local_id, None)
                                    .map_err(|e| e.to_string())?;
                            } else if let Some(cover) = cover_val.as_str() {
                                queries::update_playlist_cover(&conn, local_id, Some(cover))
                                    .map_err(|e| e.to_string())?;
                            }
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
                            if let Some(local_track_id) = find_local_track_for_sync(
                                conn,
                                track_hash,
                                title,
                                artist,
                                album,
                            ) {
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
                        if let Some(track_id) =
                            find_local_track_for_sync(conn, track_hash, title, artist, album)
                        {
                            let _ = queries::unlike_track(conn, track_id);
                            tracing::info!("Unliked local track {} from server sync", track_id);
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
                    let track_hash = change.payload.get("trackHash").and_then(|v| v.as_str());
                    if let Err(e) = remove_synced_library_track(conn, &change.entity_id, track_hash)
                    {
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

/// Find a local track by title, artist, and (optionally) album metadata (case-insensitive).
/// Matches title + artist + album first when album is provided, then falls back to title + artist.
fn find_local_track_by_metadata_with_album(
    conn: &rusqlite::Connection,
    title: &str,
    artist: &str,
    album: Option<&str>,
) -> Result<i64, String> {
    if let Some(alb) = album.filter(|s| !s.trim().is_empty()) {
        if let Ok(id) = conn.query_row(
            "SELECT id FROM tracks WHERE title = ?1 COLLATE NOCASE AND artist = ?2 COLLATE NOCASE AND album = ?3 COLLATE NOCASE LIMIT 1",
            rusqlite::params![title, artist, alb],
            |row| row.get(0),
        ) {
            return Ok(id);
        }
    }

    conn.query_row(
        "SELECT id FROM tracks WHERE title = ?1 COLLATE NOCASE AND artist = ?2 COLLATE NOCASE LIMIT 1",
        rusqlite::params![title, artist],
        |row| row.get(0),
    )
    .map_err(|e| format!("Track not found: {}", e))
}

/// Find a local track for sync delete operations: tries title+artist(+album) first,
/// then falls back to `sync://{track_hash}` placeholder path and `content_hash`, so untagged
/// tracks (missing artist/title) and synced placeholders still resolve reliably.
fn find_local_track_for_sync(
    conn: &rusqlite::Connection,
    track_hash: &str,
    title: Option<&str>,
    artist: Option<&str>,
    album: Option<&str>,
) -> Option<i64> {
    if let (Some(t), Some(a)) = (title, artist) {
        if let Ok(id) = find_local_track_by_metadata_with_album(conn, t, a, album) {
            return Some(id);
        }
    }
    if !track_hash.is_empty() {
        let sync_path = format!("sync://{}", track_hash);
        if let Ok(id) = conn.query_row(
            "SELECT id FROM tracks WHERE path = ?1 LIMIT 1",
            rusqlite::params![sync_path],
            |row| row.get(0),
        ) {
            return Some(id);
        }
        if let Ok(id) = conn.query_row(
            "SELECT id FROM tracks WHERE content_hash = ?1 LIMIT 1",
            rusqlite::params![track_hash],
            |row| row.get(0),
        ) {
            return Some(id);
        }
    }
    None
}

/// Find a local track by title and artist metadata (case-insensitive).
#[cfg(test)]
fn find_local_track_by_metadata(
    conn: &rusqlite::Connection,
    title: &str,
    artist: &str,
) -> Result<i64, String> {
    find_local_track_by_metadata_with_album(conn, title, artist, None)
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
/// Also updates payload fields that contain local IDs (e.g., playlistId) and sanitizes
/// coverUrl so non-HTTP URIs (data:, blob:, asset:, subsonic-cover:) are never pushed.
fn translate_entity_id(
    conn: &rusqlite::Connection,
    entity_type: &str,
    local_entity_id: &str,
    payload: &mut serde_json::Value,
) -> String {
    if let Some(obj) = payload.as_object_mut() {
        if let Some(raw_cover) = obj.get("coverUrl").and_then(|v| v.as_str()).map(|s| s.to_string()) {
            match queries::sanitize_sync_cover_url(Some(&raw_cover)) {
                Some(clean) => {
                    obj.insert("coverUrl".to_string(), serde_json::json!(clean));
                }
                None => {
                    obj.insert("coverUrl".to_string(), serde_json::Value::Null);
                }
            }
        }
    }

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

#[derive(Debug, PartialEq, Eq)]
enum ParsedSseEvent {
    /// Audion Cloud (`audion-vps`) event: `{"type":"sync_update","cursor":123}`
    CloudSyncUpdate { cursor: Option<i64> },
    /// Self-hosted Audion Server event: `{"id":123,"event_type":"playlist.updated"}`
    ServerEvent { id: i64, event_type: String },
}

fn parse_sse_data(data_content: &str) -> Option<ParsedSseEvent> {
    let val: serde_json::Value = serde_json::from_str(data_content).ok()?;

    if let Some(event_type) = val.get("event_type").and_then(|v| v.as_str()) {
        if let Some(id) = val.get("id").and_then(|v| v.as_i64()) {
            return Some(ParsedSseEvent::ServerEvent {
                id,
                event_type: event_type.to_string(),
            });
        }
    }

    if val.get("type").and_then(|v| v.as_str()) == Some("sync_update") {
        let cursor = val.get("cursor").and_then(|v| v.as_i64());
        return Some(ParsedSseEvent::CloudSyncUpdate { cursor });
    }

    None
}

fn sse_backoff_with_jitter(delay: Duration) -> Duration {
    let max_jitter = (delay.as_millis() as u64 / 4).max(100);
    delay + Duration::from_millis(auth::jitter_ms(max_jitter))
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
                    tracing::info!("SSE listener: no access token found, stopping");
                    is_connected.store(false, Ordering::SeqCst);
                    break;
                }
            };

            let cursor = auth::get_sync_cursor(&db_clone).unwrap_or(0);
            let device_id = auth::get_or_create_device_id(&db_clone).ok();
            let client = match auth::sse_http_client() {
                Ok(c) => c,
                Err(e) => {
                    tracing::error!("SSE listener: failed to get SSE HTTP client: {}", e);
                    sleep(Duration::from_secs(5)).await;
                    continue;
                }
            };

            let base_url = server_url.trim_end_matches('/');
            let url = match device_id.as_deref() {
                Some(id) if !id.is_empty() => format!("{}/api/events?deviceId={}", base_url, id),
                _ => format!("{}/api/events", base_url),
            };
            let mut req = client
                .get(&url)
                .header("Authorization", format!("Bearer {}", token))
                .header("Accept", "text/event-stream");

            if cursor > 0 {
                req = req.header("last-event-id", cursor.to_string());
            }

            tracing::info!("SSE listener connecting to {} with cursor {}", url, cursor);

            match req.send().await {
                Ok(resp) => {
                    if !resp.status().is_success() {
                        let status = resp.status();
                        tracing::error!("SSE listener: server returned error status {}", status);
                        if status.as_u16() == 401 {
                            if let Err(e) = auth::refresh_access_token(&db_clone, base_url).await {
                                tracing::error!("SSE listener: failed to refresh token: {}", e);
                                // If refresh cleared auth tokens (session expired/revoked), notify UI and stop spinning
                                if auth::get_access_token(&db_clone).ok().flatten().is_none() {
                                    if let Some(ref handle) = app_handle {
                                        if let Ok(state) = auth::get_auth_state(&db_clone) {
                                            let _ = handle.emit("sync://auth-state-changed", &state);
                                        }
                                    }
                                    is_connected.store(false, Ordering::SeqCst);
                                    break;
                                }
                            }
                        }
                        sleep(sse_backoff_with_jitter(retry_delay)).await;
                        retry_delay = (retry_delay * 2).min(Duration::from_secs(60));
                        continue;
                    }

                    retry_delay = Duration::from_secs(1);
                    tracing::info!("SSE listener connected successfully");

                    let mut stream = resp.bytes_stream();
                    let mut buffer = Vec::new();

                    while let Some(chunk_res) = stream.next().await {
                        if !is_connected.load(Ordering::SeqCst) {
                            break;
                        }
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

                            if line.is_empty() || line.starts_with(':') {
                                continue;
                            }

                            if let Some(data_content) = line.strip_prefix("data:") {
                                let data_content = data_content.trim();
                                tracing::debug!("SSE listener received data: {}", data_content);

                                match parse_sse_data(data_content) {
                                    Some(ParsedSseEvent::CloudSyncUpdate { cursor: remote_cursor }) => {
                                        let local_cursor =
                                            auth::get_sync_cursor(&db_clone).unwrap_or(0);
                                        if let Some(rc) = remote_cursor {
                                            if rc <= local_cursor {
                                                tracing::debug!(
                                                    "SSE sync_update cursor {} <= local {}, skipping",
                                                    rc,
                                                    local_cursor
                                                );
                                                continue;
                                            }
                                        }
                                        tracing::info!(
                                            "SSE listener triggering delta sync (remote cursor={:?}, local={})",
                                            remote_cursor,
                                            local_cursor
                                        );
                                        let db_for_sync = db_clone.clone();
                                        let state_for_sync = sync_state_for_task.clone();
                                        tauri::async_runtime::spawn(async move {
                                            if let Err(e) =
                                                perform_sync(&db_for_sync, &state_for_sync).await
                                            {
                                                if e != "Sync already in progress" {
                                                    tracing::error!("SSE cloud auto-sync failed: {}", e);
                                                }
                                            }
                                        });
                                    }
                                    Some(ParsedSseEvent::ServerEvent { id, event_type }) => {
                                        tracing::info!(
                                            "SSE listener received server event: {}",
                                            event_type
                                        );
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
                                                    let _ = handle.emit(
                                                        "server://event",
                                                        serde_json::json!({
                                                            "id": id,
                                                            "event_type": event_type,
                                                        }),
                                                    );
                                                    let _ = handle.emit(
                                                        "sync://status-changed",
                                                        SyncStatus {
                                                            is_syncing: false,
                                                            last_sync_at: Some(chrono_now()),
                                                            pending_changes: 0,
                                                            failed_changes: 0,
                                                            last_error: None,
                                                        },
                                                    );
                                                }
                                            } else if let Err(e) =
                                                perform_sync(&db_for_sync, &state_for_sync).await
                                            {
                                                if e != "Sync already in progress" {
                                                    tracing::error!("SSE auto-sync failed: {}", e);
                                                }
                                            }
                                        });
                                    }
                                    None => {
                                        tracing::debug!(
                                            "SSE listener ignored unrecognized payload: {}",
                                            data_content
                                        );
                                    }
                                }
                            }
                        }
                    }
                    if is_connected.load(Ordering::SeqCst) {
                        tracing::info!("SSE connection closed, reconnecting...");
                        sleep(sse_backoff_with_jitter(retry_delay)).await;
                        retry_delay = (retry_delay * 2).min(Duration::from_secs(60));
                    }
                }
                Err(e) => {
                    tracing::error!("SSE connection failed: {}", e);
                    sleep(sse_backoff_with_jitter(retry_delay)).await;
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
        assert_eq!(queries::get_failed_sync_queue_count(&conn, MAX_RETRY_COUNT).unwrap(), 2);

        // Resetting failed items makes them pending again
        let reset = queries::reset_failed_sync_queue_entries(&conn, MAX_RETRY_COUNT).unwrap();
        assert_eq!(reset, 2);
        assert_eq!(queries::get_pending_sync_queue_count(&conn, MAX_RETRY_COUNT).unwrap(), 2);
        assert_eq!(queries::get_failed_sync_queue_count(&conn, MAX_RETRY_COUNT).unwrap(), 0);

        // Exhaust one item and discard only failed items
        conn.execute(
            "UPDATE sync_queue SET retry_count = ?1 WHERE id = ?2",
            rusqlite::params![MAX_RETRY_COUNT, id1],
        )
        .unwrap();
        let discarded = queries::discard_failed_sync_queue_entries(&conn, MAX_RETRY_COUNT).unwrap();
        assert_eq!(discarded, 1);
        assert_eq!(queries::get_sync_queue_count(&conn).unwrap(), 1);
        assert_eq!(queries::get_pending_sync_queue_count(&conn, MAX_RETRY_COUNT).unwrap(), 1);
    }

    #[test]
    fn parse_sse_data_handles_cloud_and_self_hosted_payloads() {
        assert_eq!(
            parse_sse_data(r#"{"type":"sync_update","cursor":42}"#),
            Some(ParsedSseEvent::CloudSyncUpdate { cursor: Some(42) })
        );
        assert_eq!(
            parse_sse_data(r#"{"id":7,"event_type":"playlist.updated"}"#),
            Some(ParsedSseEvent::ServerEvent {
                id: 7,
                event_type: "playlist.updated".to_string(),
            })
        );
        assert_eq!(parse_sse_data(r#"{"type":"ping"}"#), None);
        assert_eq!(parse_sse_data("not-json"), None);
    }

    #[test]
    fn initial_upload_chunk_commits_mappings_only_for_non_errored_items() {
        let db = Database::new_in_memory();
        let conn = db.conn.lock().unwrap();
        let pl_id = queries::create_playlist(&conn, "Roadtrip", None).unwrap();

        let chunk = vec![
            PendingInitialUpload {
                change: ClientChange {
                    entity_type: "playlist".to_string(),
                    entity_id: "srv-pl-1".to_string(),
                    operation: "create".to_string(),
                    payload: serde_json::json!({"name": "Roadtrip"}),
                },
                id_map_local_id: pl_id.to_string(),
                id_map_entity_type: "playlist",
                id_map_server_id: "srv-pl-1".to_string(),
                playlist_local_id: Some(pl_id),
            },
            PendingInitialUpload {
                change: ClientChange {
                    entity_type: "liked_track".to_string(),
                    entity_id: "srv-liked-99".to_string(),
                    operation: "create".to_string(),
                    payload: serde_json::json!({"trackHash": "Song|Artist|Album"}),
                },
                id_map_local_id: "liked_99".to_string(),
                id_map_entity_type: "liked_track",
                id_map_server_id: "srv-liked-99".to_string(),
                playlist_local_id: None,
            },
        ];

        let response = SyncPushResponse {
            new_cursor: 123,
            server_changes: Vec::new(),
            has_more: false,
            conflicts: Vec::new(),
            errors: Some(vec![serde_json::json!({
                "entityType": "liked_track",
                "entityId": "srv-liked-99",
                "error": "Failed to apply change"
            })]),
            cursor_expired: None,
        };

        let committed = commit_initial_upload_chunk(&conn, &chunk, &response).unwrap();
        assert_eq!(committed, 1);
        assert_eq!(
            queries::get_server_id(&conn, &pl_id.to_string(), "playlist").unwrap().as_deref(),
            Some("srv-pl-1")
        );
        assert_eq!(
            queries::get_playlist_server_id(&conn, pl_id).unwrap().as_deref(),
            Some("srv-pl-1")
        );
        // Errored item must NOT be mapped so a subsequent retry uploads it
        assert!(queries::get_server_id(&conn, "liked_99", "liked_track").unwrap().is_none());
        assert_eq!(
            queries::get_sync_meta(&conn, "sync_cursor").unwrap().as_deref(),
            Some("123")
        );
    }

    #[test]
    fn find_local_track_by_metadata_prefers_matching_album_before_fallback() {
        let db = Database::new_in_memory();
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO tracks (path, title, artist, album) VALUES ('/music/studio.mp3', 'Yellow', 'Coldplay', 'Parachutes')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks (path, title, artist, album) VALUES ('/music/live.mp3', 'Yellow', 'Coldplay', 'Live 2012')",
            [],
        )
        .unwrap();

        let studio_id: i64 = conn
            .query_row("SELECT id FROM tracks WHERE path = '/music/studio.mp3'", [], |r| r.get(0))
            .unwrap();
        let live_id: i64 = conn
            .query_row("SELECT id FROM tracks WHERE path = '/music/live.mp3'", [], |r| r.get(0))
            .unwrap();

        assert_eq!(
            find_local_track_by_metadata_with_album(&conn, "yellow", "coldplay", Some("live 2012")).unwrap(),
            live_id
        );
        assert_eq!(
            find_local_track_by_metadata_with_album(&conn, "yellow", "coldplay", Some("parachutes")).unwrap(),
            studio_id
        );
        // Fallback still finds a track if album is unknown or differs
        assert!(
            find_local_track_by_metadata_with_album(&conn, "yellow", "coldplay", Some("Greatest Hits")).is_ok()
        );
    }

    #[test]
    fn full_sync_playlists_repairs_id_map_and_adopts_unmapped_local_playlist_without_duplicating() {
        let db = Database::new_in_memory();
        let sync_state = SyncState::new(db.clone());

        // 1. Existing playlist with server_id set, simulating logout clearing sync_id_map
        // 2. Existing unmapped local playlist with the same name as a server playlist
        let (mapped_local_id, unmapped_local_id) = {
            let conn = db.conn.lock().unwrap();
            let id1 = queries::create_playlist(&conn, "Indie", None).unwrap();
            queries::set_playlist_server_id(&conn, id1, "srv-indie-1").unwrap();
            let id2 = queries::create_playlist(&conn, "Beautiful Guitar Vibes", None).unwrap();
            (id1, id2)
        };

        let server_playlists = vec![
            serde_json::json!({
                "id": "srv-indie-1",
                "name": "Indie",
                "coverUrl": null,
                "tracks": [{
                    "id": "srv-pt-1",
                    "trackHash": "Song A|Artist A|Album A",
                    "title": "Song A",
                    "artist": "Artist A",
                    "album": "Album A"
                }]
            }),
            serde_json::json!({
                "id": "srv-guitar-1",
                "name": "Beautiful Guitar Vibes",
                "coverUrl": null,
                "tracks": []
            }),
        ];

        apply_full_sync_playlists(&db, &server_playlists, &[], &sync_state).unwrap();

        let conn = db.conn.lock().unwrap();
        let all_playlists = queries::get_all_playlists(&conn).unwrap();
        assert_eq!(all_playlists.len(), 2, "must not duplicate existing or unmapped playlists");

        // sync_id_map must be repaired for the existing playlist and created for the adopted one
        assert_eq!(
            queries::get_server_id(&conn, &mapped_local_id.to_string(), "playlist")
                .unwrap()
                .as_deref(),
            Some("srv-indie-1")
        );
        assert_eq!(
            queries::get_server_id(&conn, &unmapped_local_id.to_string(), "playlist")
                .unwrap()
                .as_deref(),
            Some("srv-guitar-1")
        );
        assert_eq!(
            queries::get_playlist_server_id(&conn, unmapped_local_id)
                .unwrap()
                .as_deref(),
            Some("srv-guitar-1")
        );

        // Track inside synced playlist should also be mapped in sync_id_map
        let tracks = queries::get_playlist_tracks(&conn, mapped_local_id).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(
            queries::get_server_id(
                &conn,
                &format!("{}_{}", mapped_local_id, tracks[0].id),
                "playlist_track"
            )
            .unwrap()
            .as_deref(),
            Some("srv-pt-1")
        );
    }

    #[test]
    fn sanitize_sync_cover_url_strips_non_http_and_oversized_urls() {
        assert_eq!(
            queries::sanitize_sync_cover_url(Some("https://cdn.example.com/art.jpg")),
            Some("https://cdn.example.com/art.jpg")
        );
        assert_eq!(
            queries::sanitize_sync_cover_url(Some("http://local.lan/art.png")),
            Some("http://local.lan/art.png")
        );
        assert_eq!(queries::sanitize_sync_cover_url(Some("data:image/png;base64,AAAA")), None);
        assert_eq!(queries::sanitize_sync_cover_url(Some("blob:http://localhost/123")), None);
        assert_eq!(queries::sanitize_sync_cover_url(Some("asset://localhost/c.jpg")), None);
        assert_eq!(queries::sanitize_sync_cover_url(Some("subsonic-cover://123")), None);
        assert_eq!(queries::sanitize_sync_cover_url(Some("C:\\Users\\cover.jpg")), None);
        let huge = format!("https://example.com/{}", "a".repeat(3000));
        assert_eq!(queries::sanitize_sync_cover_url(Some(&huge)), None);
    }

    #[test]
    fn chunk_by_count_and_bytes_splits_large_batches_under_byte_cap() {
        let items = vec!["a".repeat(600), "b".repeat(600), "c".repeat(600), "d".repeat(200)];
        let chunks = chunk_by_count_and_bytes(&items, 500, 1000, |s| s.len());
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].len(), 1);
        assert_eq!(chunks[1].len(), 1);
        assert_eq!(chunks[2].len(), 2);
    }

    #[test]
    fn playlist_update_clears_cover_when_null_and_preserves_on_rename() {
        let db = Database::new_in_memory();
        let conn = db.conn.lock().unwrap();
        let pl_id = queries::create_playlist(&conn, "Focus", Some("https://cdn.example.com/old.jpg")).unwrap();
        queries::set_playlist_server_id(&conn, pl_id, "srv-pl-focus").unwrap();

        // Rename without coverUrl preserves existing cover
        apply_single_server_change_with_conn(
            &conn,
            &ServerChange {
                entity_type: "playlist".to_string(),
                entity_id: "srv-pl-focus".to_string(),
                operation: "update".to_string(),
                payload: serde_json::json!({ "name": "Deep Focus" }),
            },
        )
        .unwrap();
        let pl = queries::get_all_playlists(&conn).unwrap().into_iter().find(|p| p.id == pl_id).unwrap();
        assert_eq!(pl.name, "Deep Focus");
        assert_eq!(pl.cover_url.as_deref(), Some("https://cdn.example.com/old.jpg"));

        // Explicit coverUrl: null clears the cover
        apply_single_server_change_with_conn(
            &conn,
            &ServerChange {
                entity_type: "playlist".to_string(),
                entity_id: "srv-pl-focus".to_string(),
                operation: "update".to_string(),
                payload: serde_json::json!({ "coverUrl": null }),
            },
        )
        .unwrap();
        let pl2 = queries::get_all_playlists(&conn).unwrap().into_iter().find(|p| p.id == pl_id).unwrap();
        assert_eq!(pl2.name, "Deep Focus");
        assert_eq!(pl2.cover_url, None);
    }

    #[test]
    fn delta_delete_works_for_untagged_placeholder_tracks_and_library_hash_fallback() {
        let db = Database::new_in_memory();
        let conn = db.conn.lock().unwrap();
        let pl_id = queries::create_playlist(&conn, "Untagged", None).unwrap();
        queries::set_playlist_server_id(&conn, pl_id, "srv-pl-untagged").unwrap();

        // Track with no artist (e.g. voice memo / demo)
        let track_hash = "Demo Take 1||";
        apply_single_server_change_with_conn(
            &conn,
            &ServerChange {
                entity_type: "playlist_track".to_string(),
                entity_id: "srv-pt-demo".to_string(),
                operation: "create".to_string(),
                payload: serde_json::json!({
                    "playlistId": "srv-pl-untagged",
                    "trackHash": track_hash,
                    "title": "Demo Take 1"
                }),
            },
        )
        .unwrap();
        apply_single_server_change_with_conn(
            &conn,
            &ServerChange {
                entity_type: "liked_track".to_string(),
                entity_id: "srv-like-demo".to_string(),
                operation: "create".to_string(),
                payload: serde_json::json!({
                    "trackHash": track_hash,
                    "title": "Demo Take 1"
                }),
            },
        )
        .unwrap();
        assert_eq!(queries::get_playlist_tracks(&conn, pl_id).unwrap().len(), 1);
        assert_eq!(queries::get_liked_track_ids(&conn).unwrap().len(), 1);

        // Delta delete with empty artist must still remove from playlist & likes
        apply_single_server_change_with_conn(
            &conn,
            &ServerChange {
                entity_type: "playlist_track".to_string(),
                entity_id: "srv-pt-demo".to_string(),
                operation: "delete".to_string(),
                payload: serde_json::json!({
                    "playlistId": "srv-pl-untagged",
                    "trackHash": track_hash
                }),
            },
        )
        .unwrap();
        apply_single_server_change_with_conn(
            &conn,
            &ServerChange {
                entity_type: "liked_track".to_string(),
                entity_id: "srv-like-demo".to_string(),
                operation: "delete".to_string(),
                payload: serde_json::json!({ "trackHash": track_hash }),
            },
        )
        .unwrap();
        assert_eq!(queries::get_playlist_tracks(&conn, pl_id).unwrap().len(), 0);
        assert_eq!(queries::get_liked_track_ids(&conn).unwrap().len(), 0);

        // Library delete by trackHash fallback (even with unknown server_id) removes unreferenced placeholder
        apply_single_server_change_with_conn(
            &conn,
            &ServerChange {
                entity_type: "library_track".to_string(),
                entity_id: "unknown-server-id".to_string(),
                operation: "delete".to_string(),
                payload: serde_json::json!({ "trackHash": track_hash }),
            },
        )
        .unwrap();
        let remaining: i64 = conn
            .query_row("SELECT COUNT(*) FROM tracks WHERE path = ?1", rusqlite::params![format!("sync://{}", track_hash)], |r| r.get(0))
            .unwrap();
        assert_eq!(remaining, 0);
    }

    #[test]
    fn full_sync_deleted_library_hashes_removes_unreferenced_placeholders_only() {
        let db = Database::new_in_memory();
        let sync_state = SyncState::new(db.clone());
        let active_item = library_payload("Keep Me");
        let stale_item = library_payload("Remove Me");

        apply_full_sync_library_tracks(&db, &[active_item, stale_item], &[], &sync_state).unwrap();
        {
            let conn = db.conn.lock().unwrap();
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0)).unwrap();
            assert_eq!(count, 2);
        }

        apply_full_sync_library_tracks(
            &db,
            &[],
            &["Remove Me|Artist|Album".to_string()],
            &sync_state,
        )
        .unwrap();

        let conn = db.conn.lock().unwrap();
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 1);
    }
}
