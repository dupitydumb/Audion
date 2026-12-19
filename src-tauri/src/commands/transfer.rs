// Tauri IPC commands for local Wi-Fi music transfer.

use crate::commands::library::get_default_music_dirs;
use crate::db::{queries, Database};
use crate::transfer::client::{fetch_peer_manifest, pair_with_peer, send_offer, spawn_pull_job, PullOptions};
use crate::transfer::{
    discovery, server, PairedPeerSession, PeerManifest, TransferManager, TransferPeer,
    TransferServerStatus,
};
use std::path::PathBuf;
use tauri::{AppHandle, State};

#[tauri::command]
pub async fn transfer_start_server(
    manager: State<'_, TransferManager>,
    app: AppHandle,
) -> Result<TransferServerStatus, String> {
    server::start_server(&manager, &app).await
}

#[tauri::command]
pub async fn transfer_stop_server(
    manager: State<'_, TransferManager>,
) -> Result<TransferServerStatus, String> {
    server::stop_server(&manager)
}

#[tauri::command]
pub async fn transfer_get_status(
    manager: State<'_, TransferManager>,
) -> Result<TransferServerStatus, String> {
    manager.status()
}

#[tauri::command]
pub async fn transfer_start_discovery(
    manager: State<'_, TransferManager>,
    app: AppHandle,
) -> Result<(), String> {
    let mut guard = manager.inner.lock().map_err(|e| e.to_string())?;
    if guard.discovery_running {
        return Ok(());
    }
    guard.discovery_running = true;
    drop(guard);

    let cancel = discovery::start_browser(manager.inner().clone(), app);
    let mut guard = manager.inner.lock().map_err(|e| e.to_string())?;
    guard.discovery_shutdown = Some(cancel);
    Ok(())
}

#[tauri::command]
pub async fn transfer_stop_discovery(
    manager: State<'_, TransferManager>,
) -> Result<(), String> {
    let mut guard = manager.inner.lock().map_err(|e| e.to_string())?;
    guard.discovery_running = false;
    if let Some(cancel) = guard.discovery_shutdown.take() {
        cancel.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn transfer_get_peers(
    manager: State<'_, TransferManager>,
) -> Result<Vec<TransferPeer>, String> {
    let guard = manager.inner.lock().map_err(|e| e.to_string())?;
    Ok(guard.discovered_peers.values().cloned().collect())
}

#[tauri::command]
pub async fn transfer_pair_peer(
    manager: State<'_, TransferManager>,
    app: AppHandle,
    host: String,
    port: u16,
    pin: String,
) -> Result<TransferPeer, String> {
    pair_with_peer(&manager, &app, &host, port, &pin).await
}

#[tauri::command]
pub async fn transfer_get_peer_manifest(
    manager: State<'_, TransferManager>,
    db: State<'_, Database>,
    peer_device_id: String,
) -> Result<PeerManifest, String> {
    fetch_peer_manifest(&manager, &db, &peer_device_id).await
}

#[tauri::command]
pub async fn transfer_pull_tracks(
    manager: State<'_, TransferManager>,
    app: AppHandle,
    peer_device_id: String,
    track_ids: Vec<i64>,
    dest_dir: String,
    skip_duplicates: bool,
    playlist_name: Option<String>,
) -> Result<String, String> {
    spawn_pull_job(
        manager.inner().clone(),
        app,
        PullOptions {
            peer_device_id,
            track_ids,
            dest_dir: PathBuf::from(dest_dir),
            skip_duplicates,
            playlist_name,
            direct_session: None,
        },
    )
}

#[tauri::command]
pub async fn transfer_send_offer(
    manager: State<'_, TransferManager>,
    db: State<'_, Database>,
    peer_device_id: String,
    track_ids: Vec<i64>,
    playlist_name: Option<String>,
) -> Result<String, String> {
    send_offer(&manager, &db, &peer_device_id, track_ids, playlist_name).await
}

#[tauri::command]
pub async fn transfer_respond_offer(
    manager: State<'_, TransferManager>,
    app: AppHandle,
    offer_id: String,
    accept: bool,
    dest_dir: Option<String>,
    skip_duplicates: bool,
) -> Result<Option<String>, String> {
    let offer = {
        let mut guard = manager.inner.lock().map_err(|e| e.to_string())?;
        guard.pending_offers.remove(&offer_id)
    }
    .ok_or_else(|| "Transfer offer expired or not found".to_string())?;

    if !accept {
        return Ok(None);
    }

    let resolved_dest = match dest_dir {
        Some(d) if !d.trim().is_empty() => PathBuf::from(d),
        _ => resolve_default_dest_path(&app),
    };

    let direct_session = PairedPeerSession {
        peer: TransferPeer {
            device_id: offer.from_device_id.clone(),
            device_name: offer.from_device_name.clone(),
            platform: "lan".to_string(),
            host: offer.from_host,
            port: offer.from_port,
            is_paired: true,
            last_seen_ms: chrono::Utc::now().timestamp_millis(),
        },
        token: offer.pull_token,
    };

    let job_id = spawn_pull_job(
        manager.inner().clone(),
        app,
        PullOptions {
            peer_device_id: offer.from_device_id,
            track_ids: offer.track_ids,
            dest_dir: resolved_dest,
            skip_duplicates,
            playlist_name: offer.playlist_name,
            direct_session: Some(direct_session),
        },
    )?;

    Ok(Some(job_id))
}

#[tauri::command]
pub async fn transfer_cancel_job(
    manager: State<'_, TransferManager>,
    job_id: String,
) -> Result<(), String> {
    let guard = manager.inner.lock().map_err(|e| e.to_string())?;
    if let Some(cancel) = guard.job_cancellations.get(&job_id) {
        cancel.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn transfer_get_default_dest_dir(
    db: State<'_, Database>,
) -> Result<String, String> {
    if let Ok(conn) = db.conn.lock() {
        if let Ok(folders) = queries::get_music_folders(&conn) {
            if let Some(first) = folders.into_iter().next() {
                return Ok(PathBuf::from(first)
                    .join("Audion Transfers")
                    .to_string_lossy()
                    .to_string());
            }
        }
    }
    #[cfg(target_os = "ios")]
    if let Some(doc) = dirs::document_dir() {
        return Ok(doc
            .join("Audion Transfers")
            .to_string_lossy()
            .to_string());
    }
    if let Some(first) = get_default_music_dirs().into_iter().next() {
        return Ok(PathBuf::from(first)
            .join("Audion Transfers")
            .to_string_lossy()
            .to_string());
    }
    Ok(dirs::audio_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Audion Transfers")
        .to_string_lossy()
        .to_string())
}

fn resolve_default_dest_path(app: &AppHandle) -> PathBuf {
    use tauri::Manager;
    if let Some(db) = app.try_state::<Database>() {
        if let Ok(conn) = db.conn.lock() {
            if let Ok(folders) = queries::get_music_folders(&conn) {
                if let Some(first) = folders.into_iter().next() {
                    return PathBuf::from(first).join("Audion Transfers");
                }
            }
        }
    }
    #[cfg(target_os = "ios")]
    if let Some(doc) = dirs::document_dir() {
        return doc.join("Audion Transfers");
    }
    if let Some(first) = get_default_music_dirs().into_iter().next() {
        return PathBuf::from(first).join("Audion Transfers");
    }
    PathBuf::from("Audion Transfers")
}
