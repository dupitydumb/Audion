// Reqwest HTTP client for pairing, browsing manifests, sending offers, and streaming downloads.

use super::{
    format_host_port, sanitize_path_segment, InboundClientSession, OfferRequest, PairRequest,
    PairResponse, PairedPeerSession, PeerInfoResponse, PeerManifest, TransferJobProgress,
    TransferManager, TransferPeer,
};
use crate::commands::library::{import_audio_file_sync, path_is_within};
use crate::db::{queries, Database};
use futures::StreamExt;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

fn build_lan_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(6))
        .no_proxy()
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {e}"))
}

pub async fn pair_with_peer(
    manager: &TransferManager,
    app: &AppHandle,
    host: &str,
    port: u16,
    pin: &str,
) -> Result<TransferPeer, String> {
    let client = build_lan_http_client()?;
    let (device_id, device_name) = {
        let guard = manager.inner.lock().map_err(|e| e.to_string())?;
        (guard.device_id.clone(), guard.device_name.clone())
    };

    let base_url = format!("http://{}", format_host_port(host, port));
    let info: PeerInfoResponse = client
        .get(format!("{base_url}/api/transfer/info"))
        .send()
        .await
        .map_err(|e| format!("Could not reach {host}:{port} — {e}"))?
        .error_for_status()
        .map_err(|e| format!("Device rejected info request: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Invalid info response: {e}"))?;

    let pair_resp = client
        .post(format!("{base_url}/api/transfer/pair"))
        .json(&PairRequest {
            pin: pin.trim().to_string(),
            device_id,
            device_name,
        })
        .send()
        .await
        .map_err(|e| format!("Pairing request failed: {e}"))?;

    if !pair_resp.status().is_success() {
        let status = pair_resp.status();
        let text = pair_resp.text().await.unwrap_or_default();
        return Err(if text.is_empty() {
            format!("Pairing failed ({status})")
        } else {
            text
        });
    }

    let paired: PairResponse = pair_resp
        .json()
        .await
        .map_err(|e| format!("Invalid pair response: {e}"))?;

    let peer = TransferPeer {
        device_id: paired.device_id.clone(),
        device_name: paired.device_name,
        platform: info.platform,
        host: host.trim().to_string(),
        port,
        is_paired: true,
        last_seen_ms: chrono::Utc::now().timestamp_millis(),
    };

    {
        let mut guard = manager.inner.lock().map_err(|e| e.to_string())?;
        guard.paired_peers.insert(
            peer.device_id.clone(),
            PairedPeerSession {
                peer: peer.clone(),
                token: paired.token,
            },
        );
        guard.discovered_peers.insert(peer.device_id.clone(), peer.clone());
        let list: Vec<TransferPeer> = guard.discovered_peers.values().cloned().collect();
        let _ = app.emit("transfer:peers-updated", list);
    }

    Ok(peer)
}

fn get_paired_session(manager: &TransferManager, peer_device_id: &str) -> Result<PairedPeerSession, String> {
    let guard = manager.inner.lock().map_err(|e| e.to_string())?;
    guard
        .paired_peers
        .get(peer_device_id)
        .cloned()
        .ok_or_else(|| "Device is not paired yet. Connect with PIN first.".to_string())
}

pub async fn fetch_peer_manifest(
    manager: &TransferManager,
    db: &Database,
    peer_device_id: &str,
) -> Result<PeerManifest, String> {
    let session = get_paired_session(manager, peer_device_id)?;
    fetch_manifest_with_session(&session, db).await
}

async fn fetch_manifest_with_session(
    session: &PairedPeerSession,
    db: &Database,
) -> Result<PeerManifest, String> {
    let client = build_lan_http_client()?;
    let url = format!(
        "http://{}/api/transfer/manifest",
        format_host_port(&session.peer.host, session.peer.port)
    );

    let resp = client
        .get(url)
        .bearer_auth(&session.token)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch library from {}: {e}", session.peer.device_name))?;

    if !resp.status().is_success() {
        return Err(format!("Remote library request failed ({})", resp.status()));
    }

    let mut manifest: PeerManifest = resp
        .json()
        .await
        .map_err(|e| format!("Invalid manifest response: {e}"))?;

    let existing_hashes = load_local_content_hashes(db)?;
    for track in &mut manifest.tracks {
        if let Some(ref hash) = track.content_hash {
            track.already_exists = existing_hashes.contains(hash);
        }
    }

    Ok(manifest)
}

fn load_local_content_hashes(db: &Database) -> Result<HashSet<String>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare("SELECT content_hash FROM tracks WHERE content_hash IS NOT NULL")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut set = HashSet::new();
    for r in rows.flatten() {
        set.insert(r);
    }
    Ok(set)
}

pub async fn send_offer(
    manager: &TransferManager,
    db: &Database,
    peer_device_id: &str,
    track_ids: Vec<i64>,
    playlist_name: Option<String>,
) -> Result<String, String> {
    let session = get_paired_session(manager, peer_device_id)?;
    let pull_token = uuid::Uuid::new_v4().to_string();
    let from_port = {
        let mut guard = manager.inner.lock().map_err(|e| e.to_string())?;
        let port = guard
            .server
            .as_ref()
            .map(|s| s.port)
            .ok_or_else(|| "Enable 'Start Sharing' on this device first so the receiver can pull the tracks.".to_string())?;
        guard.inbound_tokens.insert(
            pull_token.clone(),
            InboundClientSession {
                device_id: session.peer.device_id.clone(),
                device_name: session.peer.device_name.clone(),
                token: pull_token.clone(),
            },
        );
        port
    };

    let (total_bytes, preview_titles) = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let mut bytes: u64 = 0;
        let mut titles = Vec::new();
        for tid in &track_ids {
            if let Ok((path, title)) = conn.query_row(
                "SELECT path, COALESCE(title, path) FROM tracks WHERE id = ?1",
                [tid],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            ) {
                if let Ok(meta) = std::fs::metadata(&path) {
                    bytes += meta.len();
                }
                if titles.len() < 5 {
                    titles.push(title);
                }
            }
        }
        (bytes, titles)
    };

    let client = build_lan_http_client()?;
    let url = format!(
        "http://{}/api/transfer/offer",
        format_host_port(&session.peer.host, session.peer.port)
    );

    let resp = match client
        .post(url)
        .bearer_auth(&session.token)
        .json(&OfferRequest {
            from_port,
            pull_token: pull_token.clone(),
            track_ids,
            total_bytes,
            playlist_name,
            preview_titles,
        })
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            if let Ok(mut guard) = manager.inner.lock() {
                guard.inbound_tokens.remove(&pull_token);
            }
            return Err(format!("Failed to send offer: {e}"));
        }
    };

    if !resp.status().is_success() {
        if let Ok(mut guard) = manager.inner.lock() {
            guard.inbound_tokens.remove(&pull_token);
        }
        return Err(format!("Peer rejected offer ({})", resp.status()));
    }

    let val: serde_json::Value = resp.json().await.unwrap_or_default();
    Ok(val
        .get("offerId")
        .and_then(|v| v.as_str())
        .unwrap_or("sent")
        .to_string())
}

pub struct PullOptions {
    pub peer_device_id: String,
    pub track_ids: Vec<i64>,
    pub dest_dir: PathBuf,
    pub skip_duplicates: bool,
    pub playlist_name: Option<String>,
    pub direct_session: Option<PairedPeerSession>,
}

pub fn spawn_pull_job(
    manager: TransferManager,
    app: AppHandle,
    opts: PullOptions,
) -> Result<String, String> {
    let job_id = uuid::Uuid::new_v4().to_string();
    let cancel = CancellationToken::new();
    let peer_label = opts
        .direct_session
        .as_ref()
        .map(|s| s.peer.device_name.clone())
        .unwrap_or_else(|| opts.peer_device_id.clone());
    let total_tracks = opts.track_ids.len();
    {
        let mut guard = manager.inner.lock().map_err(|e| e.to_string())?;
        guard.job_cancellations.insert(job_id.clone(), cancel.clone());
    }

    let job_id_ret = job_id.clone();
    tokio::spawn(async move {
        let result = run_pull_job(&manager, &app, &job_id, opts, cancel).await;
        if let Ok(mut guard) = manager.inner.lock() {
            guard.job_cancellations.remove(&job_id);
        }
        if let Err(err) = result {
            tracing::error!("[LAN Transfer] Job {} failed: {}", job_id, err);
            let _ = app.emit(
                "transfer:progress",
                TransferJobProgress {
                    job_id,
                    direction: "pull".to_string(),
                    peer_name: peer_label,
                    status: "failed".to_string(),
                    completed_tracks: 0,
                    total_tracks,
                    skipped_tracks: 0,
                    failed_tracks: total_tracks,
                    bytes_transferred: 0,
                    total_bytes: 0,
                    current_file: None,
                    error: Some(err),
                },
            );
        }
    });

    Ok(job_id_ret)
}

async fn run_pull_job(
    manager: &TransferManager,
    app: &AppHandle,
    job_id: &str,
    opts: PullOptions,
    cancel: CancellationToken,
) -> Result<(), String> {
    let db = app.state::<Database>();
    let session = match opts.direct_session {
        Some(s) => s,
        None => get_paired_session(manager, &opts.peer_device_id)?,
    };
    let manifest = fetch_manifest_with_session(&session, &db).await?;

    let wanted: HashSet<i64> = opts.track_ids.into_iter().collect();
    let items: Vec<_> = manifest
        .tracks
        .into_iter()
        .filter(|t| wanted.contains(&t.id))
        .collect();

    let total_tracks = items.len();
    let total_bytes: u64 = items.iter().map(|t| t.size_bytes).sum();
    let mut progress = TransferJobProgress {
        job_id: job_id.to_string(),
        direction: "pull".to_string(),
        peer_name: session.peer.device_name.clone(),
        status: "running".to_string(),
        completed_tracks: 0,
        total_tracks,
        skipped_tracks: 0,
        failed_tracks: 0,
        bytes_transferred: 0,
        total_bytes,
        current_file: None,
        error: None,
    };
    let _ = app.emit("transfer:progress", &progress);

    std::fs::create_dir_all(&opts.dest_dir)
        .map_err(|e| format!("Failed to create destination folder: {e}"))?;

    // Ensure destination folder is covered by music_folders so future rescans keep transferred tracks
    if let Ok(conn) = db.conn.lock() {
        if let Ok(folders) = queries::get_music_folders(&conn) {
            if !folders.is_empty() {
                let raw_dest = opts
                    .dest_dir
                    .canonicalize()
                    .unwrap_or_else(|_| opts.dest_dir.clone())
                    .to_string_lossy()
                    .to_string();
                let dest_str = raw_dest
                    .strip_prefix(r"\\?\")
                    .unwrap_or(&raw_dest)
                    .to_string();
                let already_covered = folders.iter().any(|f| {
                    let norm_f = f.strip_prefix(r"\\?\").unwrap_or(f);
                    path_is_within(&dest_str, norm_f)
                });
                if !already_covered {
                    let _ = queries::register_music_folder(&conn, &dest_str);
                }
            }
        }
    }

    let client = build_lan_http_client()?;
    let existing_hashes = load_local_content_hashes(&db)?;
    let mut imported_track_ids: Vec<i64> = Vec::new();
    let mut hash_to_id: HashMap<String, i64> = HashMap::new();
    if opts.playlist_name.is_some() {
        if let Ok(conn) = db.conn.lock() {
            if let Ok(mut stmt) = conn.prepare("SELECT id, content_hash FROM tracks WHERE content_hash IS NOT NULL") {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                    for (id, h) in rows.flatten() {
                        hash_to_id.insert(h, id);
                    }
                }
            }
        }
    }

    for item in items {
        if cancel.is_cancelled() {
            progress.status = "cancelled".to_string();
            let _ = app.emit("transfer:progress", &progress);
            return Ok(());
        }

        progress.current_file = Some(item.filename.clone());
        let _ = app.emit("transfer:progress", &progress);

        if opts.skip_duplicates {
            if let Some(ref ch) = item.content_hash {
                if existing_hashes.contains(ch) {
                    progress.skipped_tracks += 1;
                    progress.completed_tracks += 1;
                    progress.bytes_transferred += item.size_bytes;
                    if let Some(&existing_id) = hash_to_id.get(ch) {
                        imported_track_ids.push(existing_id);
                    }
                    let _ = app.emit("transfer:progress", &progress);
                    continue;
                }
            }
        }

        let artist_dir = sanitize_path_segment(
            item.album_artist.as_deref().unwrap_or(&item.artist),
            "Unknown Artist",
        );
        let album_dir = sanitize_path_segment(&item.album, "Unknown Album");
        let safe_name = sanitize_path_segment(&item.filename, &format!("track_{}.audio", item.id));
        let target_dir = opts.dest_dir.join(artist_dir).join(album_dir);
        if let Err(e) = std::fs::create_dir_all(&target_dir) {
            progress.failed_tracks += 1;
            progress.error = Some(e.to_string());
            let _ = app.emit("transfer:progress", &progress);
            continue;
        }

        let final_path = unique_dest_path(&target_dir.join(&safe_name));
        let part_path = target_dir.join(format!(".audion-part-{}", uuid::Uuid::new_v4()));
        let url = format!(
            "http://{}/api/transfer/track/{}",
            format_host_port(&session.peer.host, session.peer.port),
            item.id
        );

        let mut last_emit = Instant::now();
        match download_and_verify(&client, &url, &session.token, &part_path, &final_path, &cancel, |chunk| {
            progress.bytes_transferred += chunk;
            if last_emit.elapsed() >= Duration::from_millis(100) {
                let _ = app.emit("transfer:progress", &progress);
                last_emit = Instant::now();
            }
        })
        .await
        {
            Ok(()) => {
                let path_str = final_path.to_string_lossy().to_string();
                match import_audio_file_sync(&db, &path_str, false) {
                    Ok(track) => imported_track_ids.push(track.id),
                    Err(e) if e == "duplicate" => {
                        progress.skipped_tracks += 1;
                    }
                    Err(e) => {
                        progress.failed_tracks += 1;
                        progress.error = Some(e);
                    }
                }
                progress.completed_tracks += 1;
            }
            Err(e) => {
                let _ = std::fs::remove_file(&part_path);
                if cancel.is_cancelled() {
                    progress.status = "cancelled".to_string();
                    let _ = app.emit("transfer:progress", &progress);
                    return Ok(());
                }
                progress.failed_tracks += 1;
                progress.completed_tracks += 1;
                progress.error = Some(e);
            }
        }
        let _ = app.emit("transfer:progress", &progress);
    }

    if let Some(pl_name) = opts.playlist_name {
        if !imported_track_ids.is_empty() {
            if let Ok(conn) = db.conn.lock() {
                if let Ok(pl_id) = queries::create_playlist(&conn, &pl_name, None) {
                    for tid in imported_track_ids {
                        let _ = queries::add_track_to_playlist(&conn, pl_id, tid);
                    }
                }
            }
        }
    }

    progress.current_file = None;
    progress.status = if progress.failed_tracks > 0 && progress.failed_tracks == progress.total_tracks {
        "failed".to_string()
    } else {
        "completed".to_string()
    };
    let _ = app.emit("transfer:progress", &progress);
    let _ = app.emit("transfer:library-updated", ());
    Ok(())
}

async fn download_and_verify<F>(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    part_path: &Path,
    final_path: &Path,
    cancel: &CancellationToken,
    mut on_chunk: F,
) -> Result<(), String>
where
    F: FnMut(u64),
{
    let resp = client
        .get(url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| format!("Download request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Server returned {}", resp.status()));
    }

    let expected_sha256 = resp
        .headers()
        .get("x-file-sha256")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let mut file = tokio::fs::File::create(part_path)
        .await
        .map_err(|e| format!("Failed to create temp file: {e}"))?;
    let mut hasher = Sha256::new();
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = tokio::select! {
        _ = cancel.cancelled() => return Err("Cancelled".to_string()),
        next = stream.next() => next,
    } {
        let chunk = chunk_res.map_err(|e| format!("Stream read error: {e}"))?;
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Disk write error: {e}"))?;
        hasher.update(&chunk);
        on_chunk(chunk.len() as u64);
    }

    file.flush()
        .await
        .map_err(|e| format!("Disk flush error: {e}"))?;
    drop(file);

    if let Some(expected) = expected_sha256 {
        let actual = format!("{:x}", hasher.finalize());
        if actual != expected {
            return Err("SHA-256 checksum mismatch".to_string());
        }
    }

    tokio::fs::rename(part_path, final_path)
        .await
        .map_err(|e| format!("Failed to finalize file: {e}"))?;

    Ok(())
}

fn unique_dest_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("track");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    for idx in 1..1000 {
        let candidate = if ext.is_empty() {
            parent.join(format!("{stem} ({idx})"))
        } else {
            parent.join(format!("{stem} ({idx}).{ext}"))
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    path.to_path_buf()
}
