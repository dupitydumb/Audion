// Embedded Axum HTTP server for LAN music transfer.

use super::{
    current_platform, detect_lan_ip, discovery, generate_pin, InboundClientSession,
    IncomingTransferOffer, OfferRequest, PairRequest, PairResponse, PeerInfoResponse, PeerManifest,
    RemotePlaylistItem, RemoteTrackItem, ServerRuntime, TransferManager, TransferServerStatus,
    MAX_PIN_ATTEMPTS,
};
use crate::db::Database;
use axum::body::Body;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get, post};
use axum::Router;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path as StdPath;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio_util::io::ReaderStream;

#[derive(Clone)]
struct ServerState {
    manager: TransferManager,
    app: AppHandle,
}

pub async fn start_server(manager: &TransferManager, app: &AppHandle) -> Result<TransferServerStatus, String> {
    {
        let guard = manager.inner.lock().map_err(|e| e.to_string())?;
        if guard.server.is_some() {
            drop(guard);
            return manager.status();
        }
    }

    let listener = TcpListener::bind("0.0.0.0:0")
        .await
        .map_err(|e| format!("Failed to bind LAN transfer port: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed to inspect local port: {e}"))?
        .port();

    let lan_ip = detect_lan_ip();
    let pin = generate_pin();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    let (device_id, device_name) = {
        let guard = manager.inner.lock().map_err(|e| e.to_string())?;
        (guard.device_id.clone(), guard.device_name.clone())
    };

    let mdns_handle = discovery::start_advertiser(
        &device_id,
        &device_name,
        current_platform(),
        port,
        lan_ip.as_deref(),
    );

    {
        let mut guard = manager.inner.lock().map_err(|e| e.to_string())?;
        guard.failed_pin_attempts = 0;
        guard.server = Some(ServerRuntime {
            port,
            lan_ip,
            pin,
            shutdown_tx: Some(shutdown_tx),
            mdns_handle,
        });
    }

    let state = ServerState {
        manager: manager.clone(),
        app: app.clone(),
    };

    let router = Router::new()
        .route("/api/transfer/info", get(handle_info))
        .route("/api/transfer/pair", post(handle_pair))
        .route("/api/transfer/manifest", get(handle_manifest))
        .route("/api/transfer/track/:id", get(handle_track_download))
        .route("/api/transfer/offer", post(handle_offer))
        .with_state(state);

    tokio::spawn(async move {
        let server = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async {
            let _ = shutdown_rx.await;
        });

        if let Err(e) = server.await {
            tracing::error!("[LAN Transfer] Server exited with error: {}", e);
        }
    });

    manager.status()
}

pub fn stop_server(manager: &TransferManager) -> Result<TransferServerStatus, String> {
    let runtime = {
        let mut guard = manager.inner.lock().map_err(|e| e.to_string())?;
        guard.inbound_tokens.clear();
        guard.failed_pin_attempts = 0;
        guard.server.take()
    };

    if let Some(mut srv) = runtime {
        if let Some(tx) = srv.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(mdns) = srv.mdns_handle.take() {
            mdns.stop();
        }
    }

    manager.status()
}

fn verify_bearer(headers: &HeaderMap, manager: &TransferManager) -> Result<InboundClientSession, StatusCode> {
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let token = auth
        .strip_prefix("Bearer ")
        .map(str::trim)
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let guard = manager
        .inner
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    guard
        .inbound_tokens
        .get(token)
        .cloned()
        .ok_or(StatusCode::UNAUTHORIZED)
}

async fn handle_info(State(state): State<ServerState>) -> impl IntoResponse {
    let guard = match state.manager.inner.lock() {
        Ok(g) => g,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    Json(PeerInfoResponse {
        device_id: guard.device_id.clone(),
        device_name: guard.device_name.clone(),
        platform: current_platform().to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        requires_pin: true,
    })
    .into_response()
}

async fn handle_pair(
    State(state): State<ServerState>,
    Json(req): Json<PairRequest>,
) -> impl IntoResponse {
    let mut guard = match state.manager.inner.lock() {
        Ok(g) => g,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    if guard.failed_pin_attempts >= MAX_PIN_ATTEMPTS {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "Too many failed PIN attempts. Restart Wi-Fi sharing to generate a new PIN.",
        )
            .into_response();
    }

    let expected_pin = match guard.server.as_ref() {
        Some(s) => s.pin.clone(),
        None => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };

    if req.pin.trim() != expected_pin {
        guard.failed_pin_attempts += 1;
        return (StatusCode::UNAUTHORIZED, "Invalid PIN").into_response();
    }

    guard.failed_pin_attempts = 0;
    let token = uuid::Uuid::new_v4().to_string();
    guard.inbound_tokens.insert(
        token.clone(),
        InboundClientSession {
            device_id: req.device_id,
            device_name: req.device_name,
            token: token.clone(),
        },
    );

    Json(PairResponse {
        token,
        device_id: guard.device_id.clone(),
        device_name: guard.device_name.clone(),
        platform: current_platform().to_string(),
    })
    .into_response()
}

async fn handle_manifest(
    State(state): State<ServerState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(code) = verify_bearer(&headers, &state.manager) {
        return code.into_response();
    }

    let (device_id, device_name) = match state.manager.inner.lock() {
        Ok(g) => (g.device_id.clone(), g.device_name.clone()),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let db = state.app.state::<Database>();
    let manifest = match build_local_manifest(&db, &device_id, &device_name) {
        Ok(m) => m,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    };

    Json(manifest).into_response()
}

pub fn build_local_manifest(
    db: &Database,
    device_id: &str,
    device_name: &str,
) -> Result<PeerManifest, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;

    let mut stmt = conn
        .prepare(
            "SELECT t.id, t.path, t.title, t.artist, t.album, a.artist AS album_artist,
                    t.track_number, t.duration, t.format, t.bitrate, t.content_hash
             FROM tracks t
             LEFT JOIN albums a ON t.album_id = a.id
             WHERE (t.source_type IS NULL OR t.source_type = 'local')
               AND t.path IS NOT NULL
             ORDER BY COALESCE(t.album, ''), COALESCE(t.disc_number, 1), COALESCE(t.track_number, 0), t.title",
        )
        .map_err(|e| e.to_string())?;

    let mut valid_track_ids = HashMap::new();
    let mut tracks = Vec::new();

    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<i32>>(6)?,
                row.get::<_, Option<i32>>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<i32>>(9)?,
                row.get::<_, Option<String>>(10)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    for row in rows {
        let (id, path, title, artist, album, album_artist, track_number, duration, format, bitrate, content_hash) =
            row.map_err(|e| e.to_string())?;
        let std_path = StdPath::new(&path);
        let Ok(meta) = std::fs::metadata(std_path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let filename = std_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("track.audio")
            .to_string();

        valid_track_ids.insert(id, ());
        tracks.push(RemoteTrackItem {
            id,
            title: title.unwrap_or_else(|| filename.clone()),
            artist: artist.unwrap_or_else(|| "Unknown Artist".to_string()),
            album: album.unwrap_or_else(|| "Unknown Album".to_string()),
            album_artist,
            track_number,
            duration,
            format,
            bitrate,
            size_bytes: meta.len(),
            filename,
            content_hash,
            already_exists: false,
        });
    }

    let mut pl_stmt = conn
        .prepare("SELECT id, name FROM playlists ORDER BY name")
        .map_err(|e| e.to_string())?;
    let pl_rows = pl_stmt
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;

    let mut playlists = Vec::new();
    let mut pt_stmt = conn
        .prepare("SELECT track_id FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position")
        .map_err(|e| e.to_string())?;

    for pl in pl_rows {
        let (pl_id, pl_name) = pl.map_err(|e| e.to_string())?;
        let track_ids: Vec<i64> = pt_stmt
            .query_map([pl_id], |r| r.get::<_, i64>(0))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .filter(|tid| valid_track_ids.contains_key(tid))
            .collect();

        if !track_ids.is_empty() {
            playlists.push(RemotePlaylistItem {
                id: pl_id,
                name: pl_name,
                track_ids,
            });
        }
    }

    Ok(PeerManifest {
        device_id: device_id.to_string(),
        device_name: device_name.to_string(),
        platform: current_platform().to_string(),
        tracks,
        playlists,
    })
}

async fn handle_track_download(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Path(track_id): Path<i64>,
) -> impl IntoResponse {
    if let Err(code) = verify_bearer(&headers, &state.manager) {
        return code.into_response();
    }

    let db = state.app.state::<Database>();
    let track_path: Option<String> = {
        let conn = match db.conn.lock() {
            Ok(c) => c,
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
        conn.query_row(
            "SELECT path FROM tracks WHERE id = ?1 AND (source_type IS NULL OR source_type = 'local')",
            [track_id],
            |row| row.get(0),
        )
        .ok()
    };

    let Some(path_str) = track_path else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let file_sha256 = match compute_file_sha256(&path_str).await {
        Ok(h) => h,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };

    let file = match tokio::fs::File::open(&path_str).await {
        Ok(f) => f,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };
    let size = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let stream = ReaderStream::new(file);
    let body = Body::from_stream(stream);

    let filename = StdPath::new(&path_str)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("track.audio")
        .replace('"', "_");

    let mut resp = Response::new(body);
    let resp_headers = resp.headers_mut();
    resp_headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(val) = HeaderValue::from_str(&size.to_string()) {
        resp_headers.insert(header::CONTENT_LENGTH, val);
    }
    if let Ok(val) = HeaderValue::from_str(&format!("attachment; filename=\"{}\"", filename)) {
        resp_headers.insert(header::CONTENT_DISPOSITION, val);
    }
    if let Ok(val) = HeaderValue::from_str(&file_sha256) {
        resp_headers.insert("x-file-sha256", val);
    }
    resp
}

async fn compute_file_sha256(path: &str) -> Result<String, std::io::Error> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

async fn handle_offer(
    State(state): State<ServerState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<OfferRequest>,
) -> impl IntoResponse {
    let session = match verify_bearer(&headers, &state.manager) {
        Ok(s) => s,
        Err(code) => return code.into_response(),
    };

    if req.track_ids.is_empty() || req.pull_token.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, "Invalid transfer offer").into_response();
    }

    let offer_id = uuid::Uuid::new_v4().to_string();
    let track_count = req.track_ids.len();
    let offer = IncomingTransferOffer {
        offer_id: offer_id.clone(),
        from_device_id: session.device_id,
        from_device_name: session.device_name,
        from_host: addr.ip().to_string(),
        from_port: req.from_port,
        pull_token: req.pull_token,
        track_ids: req.track_ids,
        track_count,
        total_bytes: req.total_bytes,
        playlist_name: req.playlist_name,
        preview_titles: req.preview_titles,
    };

    if let Ok(mut guard) = state.manager.inner.lock() {
        guard.pending_offers.insert(offer_id.clone(), offer.clone());
    }

    let _ = state.app.emit("transfer:incoming-offer", offer);
    (StatusCode::ACCEPTED, Json(serde_json::json!({ "offerId": offer_id }))).into_response()
}
