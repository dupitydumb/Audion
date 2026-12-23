// Local Wi-Fi music transfer module (Push & Pull/Sync)
//
// Architecture:
// - mod.rs:       Shared types, QR SVG helper, path sanitization, TransferManager state
// - server.rs:    Axum HTTP server exposing manifest, streaming track download, and offer endpoint
// - client.rs:    Reqwest client for pairing, browsing manifests, sending offers, and downloading tracks
// - discovery.rs: mDNS/DNS-SD peer advertisement and browsing (_audion-transfer._tcp.local.)

pub mod client;
pub mod discovery;
pub mod server;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

pub const MDNS_SERVICE_TYPE: &str = "_audion-transfer._tcp.local.";
pub const MAX_PIN_ATTEMPTS: u32 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferServerStatus {
    pub is_running: bool,
    pub device_id: String,
    pub device_name: String,
    pub lan_ip: Option<String>,
    pub port: u16,
    pub pin: String,
    pub qr_payload: Option<String>,
    pub qr_svg: Option<String>,
    pub locked_out: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferPeer {
    pub device_id: String,
    pub device_name: String,
    pub platform: String,
    pub host: String,
    pub port: u16,
    pub is_paired: bool,
    pub last_seen_ms: i64,
}

#[derive(Debug, Clone)]
pub struct PairedPeerSession {
    pub peer: TransferPeer,
    pub token: String,
}

#[derive(Debug, Clone)]
pub struct InboundClientSession {
    pub device_id: String,
    pub device_name: String,
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTrackItem {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: Option<String>,
    pub track_number: Option<i32>,
    pub duration: Option<i32>,
    pub format: Option<String>,
    pub bitrate: Option<i32>,
    pub size_bytes: u64,
    pub filename: String,
    pub content_hash: Option<String>,
    #[serde(default)]
    pub already_exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePlaylistItem {
    pub id: i64,
    pub name: String,
    pub track_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerManifest {
    pub device_id: String,
    pub device_name: String,
    pub platform: String,
    pub tracks: Vec<RemoteTrackItem>,
    pub playlists: Vec<RemotePlaylistItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferJobProgress {
    pub job_id: String,
    pub direction: String, // "pull" | "push"
    pub peer_name: String,
    pub status: String, // "running" | "completed" | "cancelled" | "failed"
    pub completed_tracks: usize,
    pub total_tracks: usize,
    pub skipped_tracks: usize,
    pub failed_tracks: usize,
    pub bytes_transferred: u64,
    pub total_bytes: u64,
    pub current_file: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IncomingTransferOffer {
    pub offer_id: String,
    pub from_device_id: String,
    pub from_device_name: String,
    pub from_host: String,
    pub from_port: u16,
    pub pull_token: String,
    pub track_ids: Vec<i64>,
    pub track_count: usize,
    pub total_bytes: u64,
    pub playlist_name: Option<String>,
    pub preview_titles: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerInfoResponse {
    pub device_id: String,
    pub device_name: String,
    pub platform: String,
    pub version: String,
    pub requires_pin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRequest {
    pub pin: String,
    pub device_id: String,
    pub device_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairResponse {
    pub token: String,
    pub device_id: String,
    pub device_name: String,
    pub platform: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferRequest {
    pub from_port: u16,
    pub pull_token: String,
    pub track_ids: Vec<i64>,
    pub total_bytes: u64,
    pub playlist_name: Option<String>,
    pub preview_titles: Vec<String>,
}

pub struct ServerRuntime {
    pub port: u16,
    pub lan_ip: Option<String>,
    pub pin: String,
    pub shutdown_tx: Option<oneshot::Sender<()>>,
    pub mdns_handle: Option<discovery::MdnsAdvertiser>,
}

pub struct TransferInner {
    pub device_id: String,
    pub device_name: String,
    pub server: Option<ServerRuntime>,
    pub failed_pin_attempts: u32,
    pub inbound_tokens: HashMap<String, InboundClientSession>,
    pub paired_peers: HashMap<String, PairedPeerSession>,
    pub discovered_peers: HashMap<String, TransferPeer>,
    pub job_cancellations: HashMap<String, CancellationToken>,
    pub pending_offers: HashMap<String, IncomingTransferOffer>,
    pub discovery_running: bool,
    pub discovery_shutdown: Option<CancellationToken>,
}

#[derive(Clone)]
pub struct TransferManager {
    pub inner: Arc<Mutex<TransferInner>>,
}

impl TransferManager {
    pub fn new() -> Self {
        let device_id = uuid::Uuid::new_v4().to_string();
        let device_name = default_device_name();
        Self {
            inner: Arc::new(Mutex::new(TransferInner {
                device_id,
                device_name,
                server: None,
                failed_pin_attempts: 0,
                inbound_tokens: HashMap::new(),
                paired_peers: HashMap::new(),
                discovered_peers: HashMap::new(),
                job_cancellations: HashMap::new(),
                pending_offers: HashMap::new(),
                discovery_running: false,
                discovery_shutdown: None,
            })),
        }
    }

    pub fn status(&self) -> Result<TransferServerStatus, String> {
        let guard = self.inner.lock().map_err(|e| e.to_string())?;
        if let Some(ref srv) = guard.server {
            let qr_payload = srv
                .lan_ip
                .as_ref()
                .map(|ip| format!("audion-lan://pair?host={}&port={}&pin={}", ip, srv.port, srv.pin));
            let qr_svg = qr_payload.as_deref().and_then(build_qr_svg);
            Ok(TransferServerStatus {
                is_running: true,
                device_id: guard.device_id.clone(),
                device_name: guard.device_name.clone(),
                lan_ip: srv.lan_ip.clone(),
                port: srv.port,
                pin: srv.pin.clone(),
                qr_payload,
                qr_svg,
                locked_out: guard.failed_pin_attempts >= MAX_PIN_ATTEMPTS,
            })
        } else {
            Ok(TransferServerStatus {
                is_running: false,
                device_id: guard.device_id.clone(),
                device_name: guard.device_name.clone(),
                lan_ip: detect_lan_ip(),
                port: 0,
                pin: String::new(),
                qr_payload: None,
                qr_svg: None,
                locked_out: false,
            })
        }
    }
}

pub fn current_platform() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "ios") {
        "ios"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

pub fn default_device_name() -> String {
    for key in ["COMPUTERNAME", "HOSTNAME", "USER"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return format!("Audion ({})", trimmed);
            }
        }
    }
    format!("Audion ({})", current_platform())
}

pub fn detect_lan_ip() -> Option<String> {
    local_ip_address::local_ip().ok().map(|ip| ip.to_string())
}

pub fn generate_pin() -> String {
    use rand::Rng;
    let num: u32 = rand::thread_rng().gen_range(100_000..1_000_000);
    num.to_string()
}

pub fn build_qr_svg(payload: &str) -> Option<String> {
    use qrcode::render::svg;
    use qrcode::QrCode;
    let code = QrCode::new(payload.as_bytes()).ok()?;
    let svg = code
        .render::<svg::Color>()
        .min_dimensions(180, 180)
        .dark_color(svg::Color("#111111"))
        .light_color(svg::Color("#ffffff"))
        .quiet_zone(true)
        .build();
    Some(svg)
}

pub fn format_host_port(host: &str, port: u16) -> String {
    let trimmed = host.trim();
    if trimmed.contains(':') && !trimmed.starts_with('[') {
        format!("[{trimmed}]:{port}")
    } else {
        format!("{trimmed}:{port}")
    }
}

/// Sanitize a single path segment (artist, album, filename) so remote metadata
/// can never inject `..`, path separators, or OS-forbidden characters.
pub fn sanitize_path_segment(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        fallback.to_string()
    } else {
        trimmed.chars().take(120).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_path_segment_blocks_traversal_and_illegal_chars() {
        assert_eq!(sanitize_path_segment("../etc/passwd", "Unknown"), ".._etc_passwd");
        assert_eq!(sanitize_path_segment("..", "Unknown"), "Unknown");
        assert_eq!(sanitize_path_segment(".", "Unknown"), "Unknown");
        assert_eq!(sanitize_path_segment("///", "Unknown"), "___");
        assert_eq!(sanitize_path_segment("AC/DC: Live?", "Unknown"), "AC_DC_ Live_");
        assert_eq!(sanitize_path_segment("   ", "Unknown"), "Unknown");
    }

    #[test]
    fn qr_svg_generates_valid_svg() {
        let svg = build_qr_svg("audion-lan://pair?host=192.168.1.10&port=51234&pin=123456");
        assert!(svg.as_deref().unwrap_or("").contains("<svg"));
    }

    #[test]
    fn format_host_port_brackets_ipv6() {
        assert_eq!(format_host_port("192.168.1.10", 8080), "192.168.1.10:8080");
        assert_eq!(format_host_port("fe80::1", 8080), "[fe80::1]:8080");
        assert_eq!(format_host_port("[::1]", 8080), "[::1]:8080");
    }
}
