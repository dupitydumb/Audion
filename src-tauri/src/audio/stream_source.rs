//! Unified MediaSource opener for local files and progressive HTTP(S) streams.
//!
//! Uses `stream-download` (`TempStorageProvider`) backed by Audion's `reqwest`
//! (`rustls-tls`) client so `rodio` / `SymphoniaSource` / `OpusSource` can read
//! and seek remote HTTP/HTTPS URLs (YouTube progressive streams, Subsonic,
//! Audion Server) through the exact same native Rust audio pipeline and DSP
//! chain as local files.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crossbeam::channel::Sender;
use futures::StreamExt;
use reqwest::header::{self, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client as ReqwestClient, Response as ReqwestResponse};
use stream_download::http::{Client as StreamHttpClient, ClientResponse, HttpStream, ResponseHeaders};
use stream_download::source::{DecodeError, SourceStream};
use stream_download::storage::temp::TempStorageProvider;
use stream_download::{Settings, StreamDownload, StreamPhase};
use symphonia::core::io::MediaSource;

use super::mod_types::AudioEvent;
mod infer_content_type;

pub struct CachePersistTarget {
    pub dest_path: PathBuf,
    pub on_persisted: Box<dyn FnOnce(String, u64) + Send + Sync>,
}

static PENDING_CACHE_TARGETS: OnceLock<Mutex<HashMap<String, CachePersistTarget>>> =
    OnceLock::new();

pub fn register_cache_target(url: &str, target: CachePersistTarget) {
    let map = PENDING_CACHE_TARGETS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = map.lock() {
        guard.insert(url.to_string(), target);
    }
}

fn take_cache_target(url: &str) -> Option<CachePersistTarget> {
    let map = PENDING_CACHE_TARGETS.get()?;
    map.lock().ok()?.remove(url)
}

const STREAM_HEADERS_TTL: Duration = Duration::from_secs(60);

struct RegisteredStreamHeaders {
    headers: HashMap<String, String>,
    expires_at: Instant,
}

static PENDING_STREAM_HEADERS: OnceLock<Mutex<HashMap<String, RegisteredStreamHeaders>>> =
    OnceLock::new();

pub fn register_stream_headers(url: &str, headers: HashMap<String, String>) {
    register_stream_headers_with_ttl(url, headers, STREAM_HEADERS_TTL);
}

fn register_stream_headers_with_ttl(url: &str, headers: HashMap<String, String>, ttl: Duration) {
    let map = PENDING_STREAM_HEADERS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = map.lock() {
        let now = Instant::now();
        guard.retain(|_, entry| entry.expires_at > now);
        if !url.is_empty() && !headers.is_empty() {
            guard.insert(
                url.to_string(),
                RegisteredStreamHeaders {
                    headers,
                    expires_at: now + ttl,
                },
            );
        }
    }
}

pub fn lookup_stream_headers(url: &str) -> Option<HashMap<String, String>> {
    let map = PENDING_STREAM_HEADERS.get()?;
    let mut guard = map.lock().ok()?;
    let now = Instant::now();
    guard.retain(|_, entry| entry.expires_at > now);
    guard.get(url).map(|entry| entry.headers.clone())
}

fn resolve_effective_headers(url_str: &str, parsed: &reqwest::Url) -> (Option<String>, HeaderMap) {
    let mut explicit_ua: Option<String> = None;
    let mut header_map = HeaderMap::new();

    if let Some(registered) = lookup_stream_headers(url_str) {
        for (k, v) in registered {
            if k.eq_ignore_ascii_case("user-agent") {
                if !v.trim().is_empty() {
                    explicit_ua = Some(v);
                }
                continue;
            }
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(&v),
            ) {
                header_map.insert(name, val);
            }
        }
    }

    let effective_ua = explicit_ua.or_else(|| infer_stream_user_agent(parsed).map(str::to_string));
    (effective_ua, header_map)
}

#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub fn resolve_effective_headers_map(url_str: &str) -> HashMap<String, String> {
    let Ok(parsed) = url_str.parse::<reqwest::Url>() else {
        return HashMap::new();
    };
    let (ua, header_map) = resolve_effective_headers(url_str, &parsed);
    let mut out = HashMap::new();
    for (k, v) in infer_stream_extra_headers(&parsed) {
        out.insert(k.to_string(), v.to_string());
    }
    for (k, v) in header_map.iter() {
        if let Ok(val) = v.to_str() {
            out.insert(k.as_str().to_string(), val.to_string());
        }
    }
    if let Some(user_agent) = ua {
        out.insert("User-Agent".to_string(), user_agent);
    }
    out
}

fn is_googlevideo_url(url: &reqwest::Url) -> bool {
    url.host_str()
        .map(|h| h.to_ascii_lowercase().ends_with("googlevideo.com"))
        .unwrap_or(false)
}

fn is_googlevideo_url_str(path_or_url: &str) -> bool {
    is_http_url(path_or_url)
        && path_or_url
            .parse::<reqwest::Url>()
            .map(|u| is_googlevideo_url(&u))
            .unwrap_or(false)
}

fn with_range_query_param(url: &reqwest::Url, start: u64, end_incl: u64) -> reqwest::Url {
    let mut cloned = url.clone();
    let pairs: Vec<(String, String)> = cloned
        .query_pairs()
        .filter(|(k, _)| k != "range")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    {
        let mut qp = cloned.query_pairs_mut();
        qp.clear();
        for (k, v) in pairs {
            qp.append_pair(&k, &v);
        }
        qp.append_pair("range", &format!("{}-{}", start, end_incl));
    }
    cloned
}

fn extract_url_clen(url: &reqwest::Url) -> Option<u64> {
    url.query_pairs()
        .find(|(k, _)| k == "clen")
        .and_then(|(_, v)| v.parse::<u64>().ok())
        .filter(|&n| n > 0)
}

fn extract_bound_local_addr(url: &reqwest::Url) -> Option<IpAddr> {
    let ip_str = url.query_pairs().find(|(k, _)| k == "ip")?.1;
    let parsed: IpAddr = ip_str.parse().ok()?;
    match parsed {
        IpAddr::V4(_) => Some(IpAddr::V4(Ipv4Addr::UNSPECIFIED)),
        IpAddr::V6(_) => Some(IpAddr::V6(Ipv6Addr::UNSPECIFIED)),
    }
}

fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let slash_idx = header_val.rfind('/')?;
    let total_str = header_val[slash_idx + 1..].trim();
    if total_str == "*" {
        return None;
    }
    total_str.parse::<u64>().ok()
}

fn infer_stream_extra_headers(url: &reqwest::Url) -> Vec<(&'static str, &'static str)> {
    if !is_googlevideo_url(url) {
        return Vec::new();
    }
    let client_param = url
        .query_pairs()
        .find(|(k, _)| k == "c")
        .map(|(_, v)| v.to_ascii_uppercase());
    match client_param.as_deref() {
        Some("WEB_REMIX") => vec![
            ("Origin", "https://music.youtube.com"),
            ("Referer", "https://music.youtube.com/"),
        ],
        Some("WEB") | Some("MWEB") | Some("WEB_EMBEDDED_PLAYER") => vec![
            ("Origin", "https://www.youtube.com"),
            ("Referer", "https://www.youtube.com/"),
        ],
        _ => Vec::new(),
    }
}

static STREAM_TEMP_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_stream_temp_dir(dir: PathBuf) {
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = STREAM_TEMP_DIR.set(dir);
    }
}

fn stream_temp_storage() -> TempStorageProvider {
    if let Some(dir) = STREAM_TEMP_DIR.get() {
        if dir.exists() {
            return TempStorageProvider::new_in(dir);
        }
    }
    TempStorageProvider::new()
}

struct SyncByteStream(
    Mutex<Option<Pin<Box<dyn futures::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>>>>,
);

impl SyncByteStream {
    fn new(
        stream: Pin<Box<dyn futures::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>>,
    ) -> Self {
        Self(Mutex::new(Some(stream)))
    }
}

impl futures::Stream for SyncByteStream {
    type Item = Result<bytes::Bytes, reqwest::Error>;

    fn poll_next(
        self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        let Ok(mut guard) = self.0.lock() else {
            return std::task::Poll::Ready(None);
        };
        let Some(inner) = guard.as_mut() else {
            return std::task::Poll::Ready(None);
        };
        let poll = inner.as_mut().poll_next(cx);
        if matches!(poll, std::task::Poll::Ready(None | Some(Err(_)))) {
            // Terminate and drop the underlying HTTP body stream after the first
            // error or EOF. reqwest/hyper body streams can otherwise yield
            // Poll::Ready(Some(Err(TimedOut))) on every subsequent poll in a tight
            // loop when stream-download keeps polling after a read timeout.
            *guard = None;
        }
        poll
    }
}

struct AudionHeaders(HeaderMap);

impl ResponseHeaders for AudionHeaders {
    fn header(&self, name: &str) -> Option<&str> {
        self.0.get(name).and_then(|v| v.to_str().ok())
    }
}

const GOOGLEVIDEO_CHUNK_SIZES: &[u64] = &[524_288, 131_072, 65_536, 16_384];
const GOOGLEVIDEO_PEEK_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, Default)]
pub struct StreamDiagnostics {
    pub strategy: String,
    pub status: u16,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    pub first_chunk_len: usize,
    pub head_hex: String,
    pub attempts: String,
    pub last_runtime_error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct StreamDiagnosticsHandle {
    inner: Arc<Mutex<Option<StreamDiagnostics>>>,
    bytes_streamed: Arc<AtomicU64>,
    chunks_completed: Arc<AtomicU64>,
    url_expired: Arc<AtomicBool>,
}

impl StreamDiagnosticsHandle {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(None)),
            bytes_streamed: Arc::new(AtomicU64::new(0)),
            chunks_completed: Arc::new(AtomicU64::new(0)),
            url_expired: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn record(&self, diag: StreamDiagnostics) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = Some(diag);
        }
    }

    pub fn add_bytes_streamed(&self, n: u64) {
        self.bytes_streamed.fetch_add(n, Ordering::Relaxed);
    }

    pub fn bytes_streamed(&self) -> u64 {
        self.bytes_streamed.load(Ordering::Relaxed)
    }

    pub fn inc_chunks_completed(&self) {
        self.chunks_completed.fetch_add(1, Ordering::Relaxed);
    }

    pub fn mark_url_expired(&self) {
        self.url_expired.store(true, Ordering::Release);
    }

    pub fn is_url_expired(&self) -> bool {
        self.url_expired.load(Ordering::Acquire)
    }

    pub fn has_runtime_error(&self) -> bool {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|d| d.last_runtime_error.is_some()))
            .unwrap_or(false)
    }

    pub fn record_runtime_error(&self, err: String) {
        if let Ok(mut guard) = self.inner.lock() {
            let entry = guard.get_or_insert_with(StreamDiagnostics::default);
            entry.last_runtime_error = Some(err);
        }
    }

    pub fn summary(&self) -> Option<String> {
        let guard = self.inner.lock().ok()?;
        let d = guard.as_ref()?;
        let streamed = self.bytes_streamed.load(Ordering::Relaxed);
        let chunks = self.chunks_completed.load(Ordering::Relaxed);
        let mut s = format!(
            "strategy={} status={} ct={} clen={} chunk0={} streamed={} chunks={} head={} attempts=[{}]",
            d.strategy,
            d.status,
            d.content_type.as_deref().unwrap_or("-"),
            d.content_length
                .map_or_else(|| "-".to_string(), |n| n.to_string()),
            d.first_chunk_len,
            streamed,
            chunks,
            if d.head_hex.is_empty() {
                "-"
            } else {
                &d.head_hex
            },
            d.attempts
        );
        if let Some(ref err) = d.last_runtime_error {
            s.push_str(&format!(" err={}", err));
        }
        Some(s)
    }
}

fn header_content_type(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
}

fn header_content_length(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

fn is_rejected_media_content_type(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| {
            let ct = ct.trim().to_ascii_lowercase();
            if super::hls_source::is_hls_content_type(Some(&ct)) {
                return false;
            }
            ct.starts_with("text/")
                || ct.starts_with("application/json")
                || ct.starts_with("application/xml")
                || ct.starts_with("application/xhtml+xml")
                || ct.starts_with("application/vnd.yt-ump")
        })
        .unwrap_or(false)
}

fn looks_like_text_error_payload(bytes: &[u8]) -> bool {
    let trimmed = bytes
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(32)
        .copied()
        .collect::<Vec<u8>>();
    if trimmed.is_empty() {
        return false;
    }
    let prefix = String::from_utf8_lossy(&trimmed).to_ascii_lowercase();
    prefix.starts_with("<!doc")
        || prefix.starts_with("<html")
        || prefix.starts_with("<?xml")
        || prefix.starts_with("{\"error")
        || prefix.starts_with("{\"playability")
}

fn format_head_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(16)
        .map(|b| format!("{:02x}", b))
        .collect::<String>()
}

#[derive(Debug)]
enum AudionFetchErrorKind {
    Reqwest {
        source: reqwest::Error,
        response: ReqwestResponse,
    },
    Rejected {
        message: String,
    },
}

#[derive(Debug)]
struct AudionFetchError {
    kind: AudionFetchErrorKind,
    attempts: Option<String>,
}

impl std::fmt::Display for AudionFetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.kind {
            AudionFetchErrorKind::Reqwest { source, .. } => write!(f, "Failed to fetch: {}", source)?,
            AudionFetchErrorKind::Rejected { message } => write!(f, "{}", message)?,
        }
        if let Some(ref attempts) = self.attempts {
            write!(f, " [attempts: {}]", attempts)?;
        }
        Ok(())
    }
}

impl std::error::Error for AudionFetchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            AudionFetchErrorKind::Reqwest { source, .. } => Some(source),
            AudionFetchErrorKind::Rejected { .. } => None,
        }
    }
}

impl DecodeError for AudionFetchError {
    async fn decode_error(self) -> String {
        let header = self.to_string();
        match self.kind {
            AudionFetchErrorKind::Reqwest { response, .. } => match response.text().await {
                Ok(text) => format!("{}: {}", header, text),
                Err(e) => format!("{}. Error decoding response: {}", header, e),
            },
            AudionFetchErrorKind::Rejected { .. } => header,
        }
    }
}

struct ChunkedContinuation {
    client: ReqwestClient,
    url: reqwest::Url,
    start_offset: u64,
    end_inclusive: u64,
    chunk_size: u64,
    chunk_size_atomic: Arc<AtomicU64>,
    use_query_range: Arc<AtomicBool>,
    diagnostics: StreamDiagnosticsHandle,
}

fn describe_reqwest_err(e: &reqwest::Error) -> &'static str {
    if e.is_timeout() {
        "timeout"
    } else if e.is_connect() {
        "connect"
    } else if e.is_body() {
        "body"
    } else if e.is_decode() {
        "decode"
    } else if e.is_request() {
        "request"
    } else {
        "io"
    }
}

async fn fetch_googlevideo_range_chunk(
    client: &ReqwestClient,
    url: &reqwest::Url,
    start: u64,
    end_incl: u64,
    preferred_chunk_size: u64,
    prefer_query_range: bool,
) -> Result<(ReqwestResponse, u64, bool), (Option<ReqwestResponse>, String)> {
    let mut sizes: Vec<u64> = Vec::new();
    if preferred_chunk_size > 0 {
        sizes.push(preferred_chunk_size);
    }
    for &sz in GOOGLEVIDEO_CHUNK_SIZES {
        if (preferred_chunk_size == 0 || sz < preferred_chunk_size) && !sizes.contains(&sz) {
            sizes.push(sz);
        }
    }
    let modes = if prefer_query_range {
        [true, false]
    } else {
        [false, true]
    };

    let mut attempts: Vec<String> = Vec::new();
    let mut last_resp: Option<ReqwestResponse> = None;

    for sz in sizes {
        let req_end = start.saturating_add(sz.saturating_sub(1)).min(end_incl);
        for use_query in modes {
            let label = format!("{}{}k", if use_query { "q" } else { "c" }, sz / 1024);
            let mut send_res = if use_query {
                let q_url = with_range_query_param(url, start, req_end);
                client.get(q_url).send().await
            } else {
                client
                    .get(url.clone())
                    .header(header::RANGE, format!("bytes={}-{}", start, req_end))
                    .send()
                    .await
            };
            if send_res.is_err() {
                // Retry once on a fresh connection in case a pooled socket was reset by peer (common on iOS).
                tokio::time::sleep(Duration::from_millis(150)).await;
                send_res = if use_query {
                    let q_url = with_range_query_param(url, start, req_end);
                    client
                        .get(q_url)
                        .header(header::CONNECTION, "close")
                        .send()
                        .await
                } else {
                    client
                        .get(url.clone())
                        .header(header::RANGE, format!("bytes={}-{}", start, req_end))
                        .header(header::CONNECTION, "close")
                        .send()
                        .await
                };
            }
            match send_res {
                Ok(resp) => {
                    let st = resp.status();
                    if st.is_success()
                        && !is_rejected_media_content_type(resp.headers())
                        && header_content_length(resp.headers()) != Some(0)
                    {
                        return Ok((resp, sz, use_query));
                    }
                    let tag = if !st.is_success() {
                        format!("{}={}", label, st.as_u16())
                    } else if is_rejected_media_content_type(resp.headers()) {
                        format!("{}={}(bad_ct)", label, st.as_u16())
                    } else {
                        format!("{}={}(clen0)", label, st.as_u16())
                    };
                    attempts.push(tag);
                    last_resp = Some(resp);
                }
                Err(e) => {
                    attempts.push(format!("{}=net_err({})", label, describe_reqwest_err(&e)));
                }
            }
        }
    }

    Err((last_resp, attempts.join(", ")))
}

enum AudionResponseInner {
    Raw {
        response: ReqwestResponse,
        attempts: Option<String>,
    },
    Peeked {
        headers: HeaderMap,
        body: SyncByteStream,
    },
    Rejected {
        headers: HeaderMap,
        message: String,
        attempts: Option<String>,
    },
}

struct AudionHttpResponse {
    inner: AudionResponseInner,
    url: reqwest::Url,
    continuation: Option<ChunkedContinuation>,
}

impl AudionHttpResponse {
    fn header_map(&self) -> &HeaderMap {
        match &self.inner {
            AudionResponseInner::Raw { response, .. } => response.headers(),
            AudionResponseInner::Peeked { headers, .. }
            | AudionResponseInner::Rejected { headers, .. } => headers,
        }
    }
}

impl ClientResponse for AudionHttpResponse {
    type ResponseError = AudionFetchError;
    type StreamError = reqwest::Error;
    type Headers = AudionHeaders;

    fn content_length(&self) -> Option<u64> {
        let headers = self.header_map();
        if let Some(total) = headers
            .get(header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range_total)
        {
            return Some(total);
        }
        if let Some(len) = header_content_length(headers) {
            if self.continuation.is_none() {
                return Some(len);
            }
        }
        if let Some(ref cont) = self.continuation {
            return extract_url_clen(&self.url).or(Some(cont.end_inclusive.saturating_add(1)));
        }
        None
    }

    fn content_type(&self) -> Option<&str> {
        self.header_map()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
    }

    fn headers(&self) -> Self::Headers {
        AudionHeaders(self.header_map().clone())
    }

    fn into_result(self) -> Result<Self, Self::ResponseError> {
        match self.inner {
            AudionResponseInner::Raw { response, attempts } => match response.error_for_status_ref() {
                Ok(_) => Ok(AudionHttpResponse {
                    inner: AudionResponseInner::Raw { response, attempts },
                    url: self.url,
                    continuation: self.continuation,
                }),
                Err(source) => Err(AudionFetchError {
                    kind: AudionFetchErrorKind::Reqwest { source, response },
                    attempts,
                }),
            },
            AudionResponseInner::Peeked { headers, body } => Ok(AudionHttpResponse {
                inner: AudionResponseInner::Peeked { headers, body },
                url: self.url,
                continuation: self.continuation,
            }),
            AudionResponseInner::Rejected {
                message, attempts, ..
            } => Err(AudionFetchError {
                kind: AudionFetchErrorKind::Rejected { message },
                attempts,
            }),
        }
    }

    fn stream(
        self,
    ) -> Box<dyn futures::Stream<Item = Result<bytes::Bytes, Self::StreamError>> + Unpin + Send + Sync>
    {
        let initial_stream: Pin<
            Box<dyn futures::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>,
        > = match self.inner {
            AudionResponseInner::Raw { response, .. } => Box::pin(response.bytes_stream()),
            AudionResponseInner::Peeked { body, .. } => Box::pin(body),
            AudionResponseInner::Rejected { .. } => Box::pin(futures::stream::empty()),
        };

        if let Some(cont) = self.continuation {
            enum ChunkStreamState {
                Reading {
                    stream: Pin<
                        Box<dyn futures::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>,
                    >,
                    client: ReqwestClient,
                    url: reqwest::Url,
                    offset: u64,
                    end_inclusive: u64,
                    chunk_size: u64,
                    chunk_size_atomic: Arc<AtomicU64>,
                    use_query_range: Arc<AtomicBool>,
                    diagnostics: StreamDiagnosticsHandle,
                    chunk_bytes_read: u64,
                    chunk_retries: u8,
                },
                Done,
            }

            let initial = ChunkStreamState::Reading {
                stream: initial_stream,
                client: cont.client,
                url: cont.url,
                offset: cont.start_offset,
                end_inclusive: cont.end_inclusive,
                chunk_size: cont.chunk_size,
                chunk_size_atomic: cont.chunk_size_atomic,
                use_query_range: cont.use_query_range,
                diagnostics: cont.diagnostics,
                chunk_bytes_read: 0,
                chunk_retries: 0,
            };

            let unfolded = futures::stream::unfold(initial, |mut state| async move {
                loop {
                    match state {
                        ChunkStreamState::Done => return None,
                        ChunkStreamState::Reading {
                            mut stream,
                            client,
                            url,
                            offset,
                            end_inclusive,
                            chunk_size,
                            chunk_size_atomic,
                            use_query_range,
                            diagnostics,
                            chunk_bytes_read,
                            chunk_retries,
                        } => match stream.next().await {
                            Some(Ok(bytes)) => {
                                let len = bytes.len() as u64;
                                diagnostics.add_bytes_streamed(len);
                                let next_state = ChunkStreamState::Reading {
                                    stream,
                                    client,
                                    url,
                                    offset: offset.saturating_add(len),
                                    end_inclusive,
                                    chunk_size,
                                    chunk_size_atomic,
                                    use_query_range,
                                    diagnostics,
                                    chunk_bytes_read: chunk_bytes_read.saturating_add(len),
                                    chunk_retries: 0,
                                };
                                return Some((Ok(bytes), next_state));
                            }
                            Some(Err(e)) => {
                                if chunk_retries < 2 && offset <= end_inclusive {
                                    tokio::time::sleep(Duration::from_millis(150)).await;
                                    let prefer_query = use_query_range.load(Ordering::Acquire);
                                    if let Ok((resp, next_sz, used_query)) =
                                        fetch_googlevideo_range_chunk(
                                            &client,
                                            &url,
                                            offset,
                                            end_inclusive,
                                            chunk_size,
                                            prefer_query,
                                        )
                                        .await
                                    {
                                        chunk_size_atomic.store(next_sz, Ordering::Release);
                                        use_query_range.store(used_query, Ordering::Release);
                                        state = ChunkStreamState::Reading {
                                            stream: Box::pin(resp.bytes_stream()),
                                            client,
                                            url,
                                            offset,
                                            end_inclusive,
                                            chunk_size: next_sz,
                                            chunk_size_atomic,
                                            use_query_range,
                                            diagnostics,
                                            chunk_bytes_read: 0,
                                            chunk_retries: chunk_retries + 1,
                                        };
                                        continue;
                                    }
                                }
                                diagnostics.record_runtime_error(format!(
                                    "chunk_read@{}: {}",
                                    offset, e
                                ));
                                return Some((Err(e), ChunkStreamState::Done));
                            }
                            None => {
                                diagnostics.inc_chunks_completed();
                                if offset > end_inclusive || chunk_bytes_read == 0 {
                                    return None;
                                }
                                let prefer_query = use_query_range.load(Ordering::Acquire);
                                match fetch_googlevideo_range_chunk(
                                    &client,
                                    &url,
                                    offset,
                                    end_inclusive,
                                    chunk_size,
                                    prefer_query,
                                )
                                .await
                                {
                                    Ok((resp, next_sz, used_query)) => {
                                        chunk_size_atomic.store(next_sz, Ordering::Release);
                                        use_query_range.store(used_query, Ordering::Release);
                                        state = ChunkStreamState::Reading {
                                            stream: Box::pin(resp.bytes_stream()),
                                            client,
                                            url,
                                            offset,
                                            end_inclusive,
                                            chunk_size: next_sz,
                                            chunk_size_atomic,
                                            use_query_range,
                                            diagnostics,
                                            chunk_bytes_read: 0,
                                            chunk_retries: 0,
                                        };
                                    }
                                    Err((last_resp, summary)) => {
                                        diagnostics.record_runtime_error(format!(
                                            "chunk({}-{})=[{}]",
                                            offset, end_inclusive, summary
                                        ));
                                        if let Some(resp) = last_resp {
                                            if matches!(resp.status().as_u16(), 401 | 403 | 410) {
                                                diagnostics.mark_url_expired();
                                            }
                                            if let Err(e) = resp.error_for_status() {
                                                return Some((Err(e), ChunkStreamState::Done));
                                            }
                                        }
                                        return None;
                                    }
                                }
                            }
                        },
                    }
                }
            });

            return Box::new(SyncByteStream::new(Box::pin(unfolded)));
        }

        Box::new(SyncByteStream::new(initial_stream))
    }
}

enum PeekedResponse {
    Accepted {
        status: reqwest::StatusCode,
        headers: HeaderMap,
        first_chunk: bytes::Bytes,
        body: Pin<Box<dyn futures::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>>,
    },
    Rejected {
        status: reqwest::StatusCode,
        headers: HeaderMap,
        response: Option<ReqwestResponse>,
    },
}

async fn validate_and_peek_googlevideo_response(
    resp: ReqwestResponse,
    strategy: &str,
    attempts: &mut Vec<String>,
) -> PeekedResponse {
    let status = resp.status();
    let headers = resp.headers().clone();

    if !status.is_success() {
        attempts.push(format!("{}={}", strategy, status.as_u16()));
        return PeekedResponse::Rejected {
            status,
            headers,
            response: Some(resp),
        };
    }

    if is_rejected_media_content_type(&headers) {
        attempts.push(format!("{}={}(bad_ct)", strategy, status.as_u16()));
        return PeekedResponse::Rejected {
            status,
            headers,
            response: Some(resp),
        };
    }

    if header_content_length(&headers) == Some(0) {
        attempts.push(format!("{}={}(clen0)", strategy, status.as_u16()));
        return PeekedResponse::Rejected {
            status,
            headers,
            response: Some(resp),
        };
    }

    let mut stream = Box::pin(resp.bytes_stream());
    loop {
        match tokio::time::timeout(GOOGLEVIDEO_PEEK_TIMEOUT, stream.next()).await {
            Ok(Some(Ok(chunk))) if chunk.is_empty() => continue,
            Ok(Some(Ok(chunk))) => {
                if looks_like_text_error_payload(&chunk) {
                    attempts.push(format!("{}={}(text_body)", strategy, status.as_u16()));
                    return PeekedResponse::Rejected {
                        status,
                        headers,
                        response: None,
                    };
                }
                attempts.push(format!("{}={}", strategy, status.as_u16()));
                let head = chunk.clone();
                let chained: Pin<
                    Box<dyn futures::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>,
                > = Box::pin(futures::stream::once(async move { Ok(chunk) }).chain(stream));
                return PeekedResponse::Accepted {
                    status,
                    headers,
                    first_chunk: head,
                    body: chained,
                };
            }
            Ok(Some(Err(_))) | Err(_) => {
                attempts.push(format!("{}={}(read_err)", strategy, status.as_u16()));
                return PeekedResponse::Rejected {
                    status,
                    headers,
                    response: None,
                };
            }
            Ok(None) => {
                attempts.push(format!("{}={}(empty0)", strategy, status.as_u16()));
                return PeekedResponse::Rejected {
                    status,
                    headers,
                    response: None,
                };
            }
        }
    }
}

#[derive(Clone, Debug)]
struct AudionHttpClient {
    primary: ReqwestClient,
    plain: ReqwestClient,
    chunk_size: Arc<AtomicU64>,
    use_plain: Arc<AtomicBool>,
    use_query_range: Arc<AtomicBool>,
    force_googlevideo: bool,
    diagnostics: StreamDiagnosticsHandle,
    initial_response: Arc<Mutex<Option<ReqwestResponse>>>,
}

impl AudionHttpClient {
    fn new(primary: ReqwestClient, plain: ReqwestClient) -> Self {
        Self {
            primary,
            plain,
            chunk_size: Arc::new(AtomicU64::new(0)),
            use_plain: Arc::new(AtomicBool::new(false)),
            use_query_range: Arc::new(AtomicBool::new(false)),
            force_googlevideo: false,
            diagnostics: StreamDiagnosticsHandle::new(),
            initial_response: Arc::new(Mutex::new(None)),
        }
    }

    fn with_diagnostics(mut self, diagnostics: StreamDiagnosticsHandle) -> Self {
        self.diagnostics = diagnostics;
        self
    }

    fn with_initial_response(self, resp: ReqwestResponse) -> Self {
        if let Ok(mut guard) = self.initial_response.lock() {
            *guard = Some(resp);
        }
        self
    }

    #[cfg(test)]
    fn with_force_googlevideo(mut self) -> Self {
        self.force_googlevideo = true;
        self
    }

    fn record_accepted_diag(
        &self,
        strategy: &str,
        status: reqwest::StatusCode,
        headers: &HeaderMap,
        content_length: Option<u64>,
        first_chunk: &[u8],
        attempts: &[String],
    ) {
        self.diagnostics.record(StreamDiagnostics {
            strategy: strategy.to_string(),
            status: status.as_u16(),
            content_type: header_content_type(headers),
            content_length,
            first_chunk_len: first_chunk.len(),
            head_hex: format_head_hex(first_chunk),
            attempts: attempts.join(", "),
            last_runtime_error: None,
        });
    }

    async fn fetch_googlevideo(
        &self,
        url: &reqwest::Url,
    ) -> Result<AudionHttpResponse, reqwest::Error> {
        let host = url.host_str().unwrap_or("-");
        let ip_bound = extract_bound_local_addr(url).is_some();
        let clen = extract_url_clen(url);
        let mut attempts: Vec<String> = Vec::new();

        // 1. Primary client with full range
        let initial_range = match clen {
            Some(n) => format!("bytes=0-{}", n - 1),
            None => "bytes=0-".to_string(),
        };
        let resp = self
            .primary
            .get(url.clone())
            .header(header::RANGE, initial_range)
            .send()
            .await?;
        if let PeekedResponse::Accepted {
            status,
            headers,
            first_chunk,
            body,
        } = validate_and_peek_googlevideo_response(resp, "full", &mut attempts).await
        {
            let resolved_len = headers
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range_total)
                .or_else(|| header_content_length(&headers))
                .or(clen);
            self.record_accepted_diag("full", status, &headers, resolved_len, &first_chunk, &attempts);
            return Ok(AudionHttpResponse {
                inner: AudionResponseInner::Peeked {
                    headers,
                    body: SyncByteStream::new(body),
                },
                url: url.clone(),
                continuation: None,
            });
        }

        // 2. Plain proxy_fetch-equivalent client (no Origin/Referer, no local_address) with full range
        if let Some(n) = clen {
            let resp = self
                .plain
                .get(url.clone())
                .header(header::RANGE, format!("bytes=0-{}", n - 1))
                .send()
                .await?;
            if let PeekedResponse::Accepted {
                status,
                headers,
                first_chunk,
                body,
            } = validate_and_peek_googlevideo_response(resp, "plain_full", &mut attempts).await
            {
                let resolved_len = headers
                    .get(header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_content_range_total)
                    .or_else(|| header_content_length(&headers))
                    .or(clen);
                self.record_accepted_diag(
                    "plain_full",
                    status,
                    &headers,
                    resolved_len,
                    &first_chunk,
                    &attempts,
                );
                self.use_plain.store(true, Ordering::Release);
                return Ok(AudionHttpResponse {
                    inner: AudionResponseInner::Peeked {
                        headers,
                        body: SyncByteStream::new(body),
                    },
                    url: url.clone(),
                    continuation: None,
                });
            }
        }

        // 3. Adaptive bounded chunked Range streaming on plain client (HTTP Range header, then &range= query param)
        for &chunk_sz in GOOGLEVIDEO_CHUNK_SIZES {
            let first_end = clen.map_or(chunk_sz - 1, |n| (chunk_sz - 1).min(n - 1));
            for use_query in [false, true] {
                let strategy = format!("{}{}k", if use_query { "q" } else { "c" }, chunk_sz / 1024);
                let resp = if use_query {
                    self.plain
                        .get(with_range_query_param(url, 0, first_end))
                        .send()
                        .await?
                } else {
                    self.plain
                        .get(url.clone())
                        .header(header::RANGE, format!("bytes=0-{}", first_end))
                        .send()
                        .await?
                };
                if let PeekedResponse::Accepted {
                    status,
                    headers,
                    first_chunk,
                    body,
                } = validate_and_peek_googlevideo_response(resp, &strategy, &mut attempts).await
                {
                    let total = headers
                        .get(header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                        .and_then(parse_content_range_total)
                        .or(clen);
                    let resolved_len = total.or_else(|| header_content_length(&headers));
                    self.record_accepted_diag(
                        &strategy,
                        status,
                        &headers,
                        resolved_len,
                        &first_chunk,
                        &attempts,
                    );
                    self.use_plain.store(true, Ordering::Release);
                    self.use_query_range.store(use_query, Ordering::Release);
                    let continuation = if (use_query
                        || status == reqwest::StatusCode::PARTIAL_CONTENT)
                        && total.is_some_and(|t| t > first_end + 1)
                    {
                        self.chunk_size.store(chunk_sz, Ordering::Release);
                        Some(ChunkedContinuation {
                            client: self.plain.clone(),
                            url: url.clone(),
                            start_offset: 0,
                            end_inclusive: total.unwrap() - 1,
                            chunk_size: chunk_sz,
                            chunk_size_atomic: Arc::clone(&self.chunk_size),
                            use_query_range: Arc::clone(&self.use_query_range),
                            diagnostics: self.diagnostics.clone(),
                        })
                    } else {
                        None
                    };
                    return Ok(AudionHttpResponse {
                        inner: AudionResponseInner::Peeked {
                            headers,
                            body: SyncByteStream::new(body),
                        },
                        url: url.clone(),
                        continuation,
                    });
                }
            }
        }

        // 4. Open Range: bytes=0- and range-less GET on plain client
        let resp = self
            .plain
            .get(url.clone())
            .header(header::RANGE, "bytes=0-")
            .send()
            .await?;
        if let PeekedResponse::Accepted {
            status,
            headers,
            first_chunk,
            body,
        } = validate_and_peek_googlevideo_response(resp, "open_range", &mut attempts).await
        {
            let resolved_len = headers
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range_total)
                .or_else(|| header_content_length(&headers))
                .or(clen);
            self.record_accepted_diag(
                "open_range",
                status,
                &headers,
                resolved_len,
                &first_chunk,
                &attempts,
            );
            self.use_plain.store(true, Ordering::Release);
            return Ok(AudionHttpResponse {
                inner: AudionResponseInner::Peeked {
                    headers,
                    body: SyncByteStream::new(body),
                },
                url: url.clone(),
                continuation: None,
            });
        }

        let resp = self.plain.get(url.clone()).send().await?;
        let last_rejected = match validate_and_peek_googlevideo_response(resp, "bare_get", &mut attempts).await {
            PeekedResponse::Accepted {
                status,
                headers,
                first_chunk,
                body,
            } => {
                let resolved_len = headers
                    .get(header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_content_range_total)
                    .or_else(|| header_content_length(&headers))
                    .or(clen);
                self.record_accepted_diag(
                    "bare_get",
                    status,
                    &headers,
                    resolved_len,
                    &first_chunk,
                    &attempts,
                );
                self.use_plain.store(true, Ordering::Release);
                return Ok(AudionHttpResponse {
                    inner: AudionResponseInner::Peeked {
                        headers,
                        body: SyncByteStream::new(body),
                    },
                    url: url.clone(),
                    continuation: None,
                });
            }
            PeekedResponse::Rejected {
                status,
                headers,
                response,
            } => (status, headers, response),
        };

        let (last_status, last_headers, last_resp) = last_rejected;
        let attempt_summary = attempts.join(", ");
        tracing::warn!(
            "[Stream] Failed googlevideo open status={} host={} ip_bound={} attempts=[{}]",
            last_status,
            host,
            ip_bound,
            attempt_summary
        );

        if !last_status.is_success() {
            if let Some(resp) = last_resp {
                return Ok(AudionHttpResponse {
                    inner: AudionResponseInner::Raw {
                        response: resp,
                        attempts: Some(attempt_summary),
                    },
                    url: url.clone(),
                    continuation: None,
                });
            }
        }

        Ok(AudionHttpResponse {
            inner: AudionResponseInner::Rejected {
                headers: last_headers,
                message: format!(
                    "Rejected empty or non-media stream from {} (HTTP {})",
                    host,
                    last_status.as_u16()
                ),
                attempts: Some(attempt_summary),
            },
            url: url.clone(),
            continuation: None,
        })
    }
}

impl StreamHttpClient for AudionHttpClient {
    type Url = reqwest::Url;
    type Headers = AudionHeaders;
    type Response = AudionHttpResponse;
    type Error = reqwest::Error;

    fn create() -> Self {
        let client = ReqwestClient::new();
        Self::new(client.clone(), client)
    }

    async fn get(&self, url: &Self::Url) -> Result<Self::Response, Self::Error> {
        if self.force_googlevideo || is_googlevideo_url(url) {
            return self.fetch_googlevideo(url).await;
        }

        let host = url.host_str().unwrap_or("-");
        let mut used_range = false;
        let mut resp = if let Some(prefetched) = self
            .initial_response
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
        {
            prefetched
        } else {
            self.primary.get(url.clone()).send().await?
        };
        if resp.status() == reqwest::StatusCode::FORBIDDEN {
            used_range = true;
            resp = self
                .primary
                .get(url.clone())
                .header(header::RANGE, "bytes=0-")
                .send()
                .await?;
        }

        let strategy = if used_range { "range0" } else { "get" };
        let attempt_summary = if !resp.status().is_success() {
            let summary = format!("{}={}", strategy, resp.status().as_u16());
            tracing::warn!(
                "[Stream] HTTP {} from host={} range={}",
                resp.status(),
                host,
                used_range,
            );
            Some(summary)
        } else {
            let clen = resp
                .headers()
                .get(header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range_total)
                .or_else(|| header_content_length(resp.headers()));
            self.diagnostics.record(StreamDiagnostics {
                strategy: strategy.to_string(),
                status: resp.status().as_u16(),
                content_type: header_content_type(resp.headers()),
                content_length: clen,
                first_chunk_len: 0,
                head_hex: String::new(),
                attempts: format!("{}={}", strategy, resp.status().as_u16()),
                last_runtime_error: None,
            });
            None
        };

        Ok(AudionHttpResponse {
            inner: AudionResponseInner::Raw {
                response: resp,
                attempts: attempt_summary,
            },
            url: url.clone(),
            continuation: None,
        })
    }

    async fn get_range(
        &self,
        url: &Self::Url,
        start: u64,
        end: Option<u64>,
    ) -> Result<Self::Response, Self::Error> {
        let use_chunked = self.force_googlevideo || is_googlevideo_url(url);
        let client = if self.use_plain.load(Ordering::Acquire) {
            &self.plain
        } else {
            &self.primary
        };
        let learned_chunk = self.chunk_size.load(Ordering::Acquire);

        if use_chunked && learned_chunk > 0 {
            let total_end = end.or_else(|| extract_url_clen(url).map(|n| n.saturating_sub(1)));
            if let Some(end_incl) = total_end {
                if end_incl >= start {
                    let prefer_query = self.use_query_range.load(Ordering::Acquire);
                    match fetch_googlevideo_range_chunk(
                        &self.plain,
                        url,
                        start,
                        end_incl,
                        learned_chunk,
                        prefer_query,
                    )
                    .await
                    {
                        Ok((resp, chosen_sz, used_query)) => {
                            self.use_plain.store(true, Ordering::Release);
                            self.chunk_size.store(chosen_sz, Ordering::Release);
                            self.use_query_range.store(used_query, Ordering::Release);
                            let first_end = start
                                .saturating_add(chosen_sz.saturating_sub(1))
                                .min(end_incl);
                            let continuation = if (used_query
                                || resp.status() == reqwest::StatusCode::PARTIAL_CONTENT)
                                && end_incl > first_end
                            {
                                Some(ChunkedContinuation {
                                    client: self.plain.clone(),
                                    url: url.clone(),
                                    start_offset: start,
                                    end_inclusive: end_incl,
                                    chunk_size: chosen_sz,
                                    chunk_size_atomic: Arc::clone(&self.chunk_size),
                                    use_query_range: Arc::clone(&self.use_query_range),
                                    diagnostics: self.diagnostics.clone(),
                                })
                            } else {
                                None
                            };
                            return Ok(AudionHttpResponse {
                                inner: AudionResponseInner::Raw {
                                    response: resp,
                                    attempts: None,
                                },
                                url: url.clone(),
                                continuation,
                            });
                        }
                        Err((last_resp, summary)) => {
                            self.diagnostics.record_runtime_error(format!(
                                "range({}-{})=[{}]",
                                start, end_incl, summary
                            ));
                            if let Some(resp) = last_resp {
                                if matches!(resp.status().as_u16(), 401 | 403 | 410) {
                                    self.diagnostics.mark_url_expired();
                                }
                                if !resp.status().is_success() {
                                    return Ok(AudionHttpResponse {
                                        inner: AudionResponseInner::Raw {
                                            response: resp,
                                            attempts: Some(summary),
                                        },
                                        url: url.clone(),
                                        continuation: None,
                                    });
                                }
                            }
                            return Ok(AudionHttpResponse {
                                inner: AudionResponseInner::Rejected {
                                    headers: HeaderMap::new(),
                                    message: format!(
                                        "Range {}-{} failed on googlevideo",
                                        start, end_incl
                                    ),
                                    attempts: Some(summary),
                                },
                                url: url.clone(),
                                continuation: None,
                            });
                        }
                    }
                }
            }
        }

        let range = match end {
            Some(end) => format!("bytes={}-{}", start, end),
            None => format!("bytes={}-", start),
        };
        let resp = client
            .get(url.clone())
            .header(header::RANGE, range)
            .send()
            .await?;

        let should_fallback_chunked = use_chunked
            && (!resp.status().is_success()
                || is_rejected_media_content_type(resp.headers())
                || header_content_length(resp.headers()) == Some(0));

        if should_fallback_chunked {
            let total_end = end.or_else(|| extract_url_clen(url).map(|n| n.saturating_sub(1)));
            let end_incl = total_end
                .filter(|&e| e >= start)
                .unwrap_or_else(|| start.saturating_add(GOOGLEVIDEO_CHUNK_SIZES[0] - 1));
            match fetch_googlevideo_range_chunk(&self.plain, url, start, end_incl, 0, false).await {
                Ok((retry, chosen_sz, used_query)) => {
                    self.use_plain.store(true, Ordering::Release);
                    self.chunk_size.store(chosen_sz, Ordering::Release);
                    self.use_query_range.store(used_query, Ordering::Release);
                    let parsed_total = retry
                        .headers()
                        .get(header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                        .and_then(parse_content_range_total)
                        .or_else(|| extract_url_clen(url));
                    let resolved_end = end.or_else(|| parsed_total.map(|n| n.saturating_sub(1)));
                    let first_end = start
                        .saturating_add(chosen_sz.saturating_sub(1))
                        .min(resolved_end.unwrap_or(end_incl));
                    let continuation = if (used_query
                        || retry.status() == reqwest::StatusCode::PARTIAL_CONTENT)
                        && resolved_end.is_some_and(|e| e > first_end)
                    {
                        Some(ChunkedContinuation {
                            client: self.plain.clone(),
                            url: url.clone(),
                            start_offset: start,
                            end_inclusive: resolved_end.unwrap(),
                            chunk_size: chosen_sz,
                            chunk_size_atomic: Arc::clone(&self.chunk_size),
                            use_query_range: Arc::clone(&self.use_query_range),
                            diagnostics: self.diagnostics.clone(),
                        })
                    } else {
                        None
                    };
                    return Ok(AudionHttpResponse {
                        inner: AudionResponseInner::Raw {
                            response: retry,
                            attempts: None,
                        },
                        url: url.clone(),
                        continuation,
                    });
                }
                Err((last_resp, summary)) => {
                    self.diagnostics.record_runtime_error(format!(
                        "range({}-{})=[{}]",
                        start, end_incl, summary
                    ));
                    if let Some(last) = last_resp {
                        if matches!(last.status().as_u16(), 401 | 403 | 410) {
                            self.diagnostics.mark_url_expired();
                        }
                        return Ok(AudionHttpResponse {
                            inner: AudionResponseInner::Raw {
                                response: last,
                                attempts: Some(summary),
                            },
                            url: url.clone(),
                            continuation: None,
                        });
                    }
                }
            }
        }

        if !resp.status().is_success() {
            if matches!(resp.status().as_u16(), 401 | 403 | 410) {
                self.diagnostics.mark_url_expired();
            }
            self.diagnostics.record_runtime_error(format!(
                "range({}-{})={}",
                start,
                end.map_or_else(|| "".to_string(), |e| e.to_string()),
                resp.status().as_u16()
            ));
        }

        Ok(AudionHttpResponse {
            inner: AudionResponseInner::Raw {
                response: resp,
                attempts: None,
            },
            url: url.clone(),
            continuation: None,
        })
    }
}

static STREAM_RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();

fn stream_runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    STREAM_RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .thread_name("audion-stream-dl")
                .build()
                .map_err(|e| format!("Failed to create stream-download tokio runtime: {}", e))
        })
        .as_ref()
        .map_err(|e| e.clone())
}

pub fn is_http_url(path: &str) -> bool {
    path.starts_with("http://") || path.starts_with("https://")
}

/// Infer a container/codec extension hint from either a local path or an HTTP(S) URL
/// (including YouTube `mime=audio%2Fwebm` / `mime=audio%2Fmp4` query parameters).
pub fn infer_url_extension(path_or_url: &str) -> Option<String> {
    if is_http_url(path_or_url) {
        let lower = path_or_url.to_ascii_lowercase();
        if lower.contains("mime=audio%2fwebm") || lower.contains("mime=audio/webm") {
            return Some("webm".to_string());
        }
        if lower.contains("mime=audio%2fmp4") || lower.contains("mime=audio/mp4") {
            return Some("m4a".to_string());
        }
        if lower.contains("mime=video%2fmp4") || lower.contains("mime=video/mp4") {
            return Some("mp4".to_string());
        }
        if lower.contains("mime=audio%2fmpeg") || lower.contains("mime=audio/mpeg") {
            return Some("mp3".to_string());
        }
        if lower.contains("mime=audio%2fogg") || lower.contains("mime=audio/ogg") {
            return Some("ogg".to_string());
        }
        if lower.contains("mime=audio%2fopus") || lower.contains("mime=audio/opus") {
            return Some("opus".to_string());
        }
        if lower.contains("mime=audio%2fflac") || lower.contains("mime=audio/flac") {
            return Some("flac".to_string());
        }
        let clean = path_or_url
            .split(['?', '#'])
            .next()
            .unwrap_or(path_or_url);
        return PathBuf::from(clean)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
    }

    PathBuf::from(path_or_url)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
}

fn infer_stream_user_agent(url: &reqwest::Url) -> Option<&'static str> {
    let host = url.host_str()?.to_ascii_lowercase();
    if !host.ends_with("googlevideo.com") {
        return None;
    }
    let client_param = url
        .query_pairs()
        .find(|(k, _)| k == "c")
        .map(|(_, v)| v.to_ascii_uppercase());

    match client_param.as_deref() {
        Some("IOS") => Some("com.google.ios.youtube/21.26.4 (iPhone16,2; U; CPU iOS 17_5_1 like Mac OS X; en_US)"),
        Some("ANDROID_MUSIC") => Some("com.google.android.apps.youtube.music/7.29.52 (Linux; U; Android 11) gzip"),
        Some("ANDROID") => Some("com.google.android.youtube/21.26.364 (Linux; U; Android 11) gzip"),
        Some("ANDROID_VR") => Some("com.google.android.apps.youtube.vr.oculus/1.61.48 (Linux; U; Android 14; en_US; Quest 3; Build/SQ3A.220605.009.A1) gzip"),
        Some("TVHTML5") | Some("TVHTML5_SIMPLY_EMBEDDED_PLAYER") => Some("Mozilla/5.0 (ChromiumStylePlatform) Cobalt/Version"),
        Some("WEB_REMIX") | Some("WEB_EMBEDDED_PLAYER") | Some("WEB") | Some("MWEB") => Some("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/133.0.0.0 Safari/537.36"),
        _ => Some("Mozilla/5.0 (Android 12; VR) AppleWebKit/537.36"),
    }
}

/// HTTP streams that carry a muxed video track (e.g. YouTube itag 18). These are
/// opened progressively so playback can start before the whole video is downloaded.
pub fn is_muxed_video_stream(path_or_url: &str) -> bool {
    if !is_http_url(path_or_url) {
        return false;
    }
    let lower = path_or_url.to_ascii_lowercase();
    lower.contains("mime=video%2fmp4") || lower.contains("mime=video/mp4")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamOpenMode {
    /// Historical behavior: seekable immediately using Content-Length.
    EagerSeekable,
    /// Non-seekable while probing/opening; seeking is allowed later via `SeekGate`
    /// or once the background download completes.
    Progressive,
    /// Automatically choose `Progressive` for IsoMP4 containers (which probe
    /// `SeekFrom::End(0)` if seekable) and `EagerSeekable` for all other streams.
    AutoForPlayback,
}

/// Lets the decoder enable real seeking on a progressive stream the first time
/// the user seeks (or repeat-one wraps), after the probe/open window has passed.
#[derive(Clone, Debug)]
pub struct SeekGate {
    flag: Arc<AtomicBool>,
}

impl SeekGate {
    pub fn allow(&self) {
        self.flag.store(true, Ordering::Release);
    }
}

pub struct OpenedMediaSource {
    pub source: Box<dyn MediaSource>,
    pub seek_gate: Option<SeekGate>,
    pub diagnostics: Option<StreamDiagnosticsHandle>,
    pub content_type_ext: Option<String>,
}

pub struct HttpMediaSource {
    reader: Option<StreamDownload<TempStorageProvider>>,
    byte_len: Option<u64>,
    download_complete: Arc<AtomicBool>,
    seekable: Arc<AtomicBool>,
    progressive: bool,
    cursor_pos: u64,
    pending_eof: bool,
    cache_target: Option<CachePersistTarget>,
    /// Progressive sources defer taking the cache target until the download
    /// completes, so a failed probe's eager reopen can still claim it.
    cache_url: Option<String>,
    content_type_ext: Option<String>,
}

impl Read for HttpMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pending_eof {
            return Ok(0);
        }
        match self.reader.as_mut() {
            Some(r) => {
                let n = r.read(buf)?;
                self.cursor_pos = self.cursor_pos.saturating_add(n as u64);
                Ok(n)
            }
            None => Ok(0),
        }
    }
}

impl Seek for HttpMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        // Symphonia demuxers (notably isomp4 and wav) probe stream length or
        // trailing chunks via `seek(SeekFrom::End(0))`, `seek(SeekFrom::Start(len))`,
        // or `seek(SeekFrom::Current(delta))` reaching `>= len`. Forwarding these to
        // `StreamDownload` while prefetching causes `HttpStream` to block waiting for
        // the whole file or issue a range request at EOF.
        let effective_eof_target = match pos {
            SeekFrom::End(0) => self.byte_len,
            SeekFrom::Start(target) => Some(target),
            SeekFrom::Current(delta) if delta > 0 => {
                let base = if self.pending_eof {
                    self.byte_len.unwrap_or(self.cursor_pos)
                } else {
                    self.cursor_pos
                };
                Some(base.saturating_add(delta as u64))
            }
            _ => None,
        };
        if let (Some(target), Some(len)) = (effective_eof_target, self.byte_len) {
            if target >= len && !self.download_complete.load(Ordering::Acquire) {
                self.pending_eof = true;
                return Ok(len);
            }
        }
        if matches!(pos, SeekFrom::Current(0)) {
            if self.pending_eof {
                return Ok(self.byte_len.unwrap_or(self.cursor_pos));
            }
            return Ok(self.cursor_pos);
        }
        if let SeekFrom::Start(target) = pos {
            if target == self.cursor_pos {
                self.pending_eof = false;
                return Ok(target);
            }
        }
        let effective_pos = if self.pending_eof {
            self.pending_eof = false;
            if let (SeekFrom::Current(delta), Some(len)) = (pos, self.byte_len) {
                let target = if delta >= 0 {
                    len.saturating_add(delta as u64)
                } else {
                    len.saturating_sub(delta.unsigned_abs())
                };
                SeekFrom::Start(target)
            } else {
                pos
            }
        } else {
            pos
        };
        match self.reader.as_mut() {
            Some(r) => {
                let new_pos = r.seek(effective_pos)?;
                self.cursor_pos = new_pos;
                Ok(new_pos)
            }
            None => Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "Stream reader closed",
            )),
        }
    }
}

impl MediaSource for HttpMediaSource {
    fn is_seekable(&self) -> bool {
        self.seekable.load(Ordering::Acquire)
            || (self.progressive && self.download_complete.load(Ordering::Acquire))
    }

    fn byte_len(&self) -> Option<u64> {
        self.byte_len
    }
}

impl Drop for HttpMediaSource {
    fn drop(&mut self) {
        if !self.download_complete.load(Ordering::Acquire) {
            return;
        }
        if self.cache_target.is_none() {
            if let Some(url) = self.cache_url.take() {
                self.cache_target = take_cache_target(&url);
            }
        }
        let Some(mut reader) = self.reader.take() else {
            return;
        };
        let Some(target) = self.cache_target.take() else {
            return;
        };
        std::thread::Builder::new()
            .name("audion-stream-cache".to_string())
            .spawn(move || {
                if reader.seek(SeekFrom::Start(0)).is_err() {
                    return;
                }
                let part_path = target.dest_path.with_extension("part");
                let Ok(mut out) = File::create(&part_path) else {
                    return;
                };
                match std::io::copy(&mut reader, &mut out) {
                    Ok(bytes) if bytes > 0 => {
                        let _ = std::io::Write::flush(&mut out);
                        drop(out);
                        if std::fs::rename(&part_path, &target.dest_path).is_ok() {
                            (target.on_persisted)(
                                target.dest_path.to_string_lossy().into_owned(),
                                bytes,
                            );
                        } else {
                            let _ = std::fs::remove_file(&part_path);
                        }
                    }
                    _ => {
                        drop(out);
                        let _ = std::fs::remove_file(&part_path);
                    }
                }
            })
            .ok();
    }
}

pub fn open_media_source(path_or_url: &str) -> Result<Box<dyn MediaSource>, String> {
    open_media_source_with_progress(path_or_url, None)
}

/// Eager opener used by Opus, replay-gain, and format probing.
pub fn open_media_source_with_progress(
    path_or_url: &str,
    event_tx: Option<Sender<AudioEvent>>,
) -> Result<Box<dyn MediaSource>, String> {
    open_media_source_ex(path_or_url, event_tx, 0, StreamOpenMode::EagerSeekable)
        .map(|opened| opened.source)
}

/// Eager opener that also returns HTTP stream diagnostics (used by probe retries).
pub fn open_media_source_with_diagnostics(
    path_or_url: &str,
    event_tx: Option<Sender<AudioEvent>>,
    generation: u64,
) -> Result<(Box<dyn MediaSource>, Option<StreamDiagnosticsHandle>), String> {
    let opened = open_media_source_ex(path_or_url, event_tx, generation, StreamOpenMode::EagerSeekable)?;
    Ok((opened.source, opened.diagnostics))
}

/// Opener used by the Symphonia playback path. IsoMP4 streams open in progressive mode so
/// audio can start before the whole file is downloaded.
pub fn open_media_source_for_playback(
    path_or_url: &str,
    event_tx: Option<Sender<AudioEvent>>,
    generation: u64,
) -> Result<OpenedMediaSource, String> {
    open_media_source_ex(path_or_url, event_tx, generation, StreamOpenMode::AutoForPlayback)
}

fn open_media_source_ex(
    path_or_url: &str,
    event_tx: Option<Sender<AudioEvent>>,
    generation: u64,
    mode: StreamOpenMode,
) -> Result<OpenedMediaSource, String> {
    if !is_http_url(path_or_url) {
        let file = File::open(path_or_url)
            .map_err(|e| format!("Failed to open {}: {}", path_or_url, e))?;
        if let Some(ref tx) = event_tx {
            let _ = tx.try_send(AudioEvent::BufferProgress { generation, ratio: 1.0 });
        }
        return Ok(OpenedMediaSource {
            source: Box::new(file),
            seek_gate: None,
            diagnostics: None,
            content_type_ext: None,
        });
    }

    // Resolve AutoForPlayback to the appropriate mode based on stream type
    let resolved_mode = match mode {
        StreamOpenMode::AutoForPlayback => {
            if is_muxed_video_stream(path_or_url) {
                StreamOpenMode::Progressive
            } else {
                StreamOpenMode::EagerSeekable
            }
        }
        _ => mode,
    };

    let parsed: reqwest::Url = path_or_url
        .parse()
        .map_err(|e| format!("Invalid stream URL '{}': {}", path_or_url, e))?;
    let rt = stream_runtime()?;

    if let Some(ref tx) = event_tx {
        let _ = tx.try_send(AudioEvent::BufferProgress { generation, ratio: 0.0 });
    }

    let diagnostics = StreamDiagnosticsHandle::new();
    let diag_clone = diagnostics.clone();
    let download_complete = Arc::new(AtomicBool::new(false));
    let complete_flag = Arc::clone(&download_complete);
    let progress_tx = event_tx.clone();
    let mut last_reported: f32 = -1.0;
    let settings = Settings::default().on_progress(
        move |stream: &HttpStream<AudionHttpClient>, state, _| {
            let is_complete = matches!(state.phase, StreamPhase::Complete);
            if is_complete {
                complete_flag.store(true, Ordering::Release);
            }
            let Some(ref tx) = progress_tx else {
                return;
            };
            let ratio = if is_complete {
                1.0
            } else if let Some(len) = stream.content_length() {
                if len > 0 {
                    (state.current_position as f32 / len as f32).clamp(0.0, 1.0)
                } else {
                    return;
                }
            } else {
                return;
            };

            if (ratio >= 1.0 && last_reported < 1.0) || (ratio - last_reported >= 0.01) {
                last_reported = ratio;
                let _ = tx.try_send(AudioEvent::BufferProgress { generation, ratio });
            }
        },
    );

    let (ua, extra_headers) = resolve_effective_headers(path_or_url, &parsed);

    let build_primary_and_plain = |parsed: &reqwest::Url,
                                   ua: &Option<String>,
                                   extra_headers: &HeaderMap|
     -> Result<(ReqwestClient, ReqwestClient), String> {
        let mut default_headers = HeaderMap::new();
        default_headers.insert(header::ACCEPT, HeaderValue::from_static("*/*"));
        default_headers.insert(
            header::ACCEPT_LANGUAGE,
            HeaderValue::from_static("en-US,en;q=0.9"),
        );
        default_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        for (k, v) in infer_stream_extra_headers(parsed) {
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                default_headers.insert(name, val);
            }
        }
        for (k, v) in extra_headers.iter() {
            default_headers.insert(k.clone(), v.clone());
        }

        let mut plain_headers = HeaderMap::new();
        plain_headers.insert(
            header::ACCEPT,
            HeaderValue::from_static("application/json, text/plain, */*"),
        );
        plain_headers.insert(
            header::ACCEPT_LANGUAGE,
            HeaderValue::from_static("en-US,en;q=0.9"),
        );
        plain_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        for (k, v) in extra_headers.iter() {
            if k != header::ORIGIN && k != header::REFERER {
                plain_headers.insert(k.clone(), v.clone());
            }
        }

        let mut builder = ReqwestClient::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(15))
            .default_headers(default_headers);
        if let Some(local_addr) = extract_bound_local_addr(parsed) {
            builder = builder.local_address(local_addr);
        }
        if let Some(user_agent) = ua {
            builder = builder.user_agent(user_agent);
        }
        let primary_client = builder
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {}", e))?;

        let mut plain_builder = ReqwestClient::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(15))
            .default_headers(plain_headers);
        if let Some(local_addr) = extract_bound_local_addr(parsed) {
            plain_builder = plain_builder.local_address(local_addr);
        }
        if let Some(user_agent) = ua {
            plain_builder = plain_builder.user_agent(user_agent);
        }
        let plain_client = plain_builder
            .build()
            .map_err(|e| format!("Failed to build plain HTTP client: {}", e))?;

        Ok((primary_client, plain_client))
    };

    let (primary_client, plain_client) = build_primary_and_plain(&parsed, &ua, &extra_headers)?;

    // Phase 2C: Native Rust HLS (.m3u8) segment fetcher
    if super::hls_source::is_hls_url(path_or_url) {
        let (hls_src, inferred_ext) = super::hls_source::HlsMediaSource::open(
            primary_client,
            parsed,
            rt,
            diagnostics.clone(),
            event_tx,
            generation,
        )?;
        return Ok(OpenedMediaSource {
            source: Box::new(hls_src),
            seek_gate: None,
            diagnostics: Some(diagnostics),
            content_type_ext: inferred_ext,
        });
    }

    // Phase 2B & 2C: Perform a single GET on non-googlevideo URLs and inspect its
    // response headers to route extensionless HLS manifests or live ICY radio streams
    // without an extra HEAD round-trip. Normal streams reuse this exact response.
    let mut initial_resp: Option<ReqwestResponse> = None;
    if !is_googlevideo_url(&parsed) {
        let first_resp = {
            let client_c = primary_client.clone();
            let url_c = parsed.clone();
            rt.block_on(async move {
                client_c
                    .get(url_c)
                    .header("Icy-MetaData", HeaderValue::from_static("1"))
                    .send()
                    .await
            })
        };

        if let Ok(resp) = first_resp {
            if resp.status().is_success() {
                let ct = header_content_type(resp.headers());
                if super::hls_source::is_hls_content_type(ct.as_deref()) {
                    drop(resp);
                    let (hls_src, inferred_ext) = super::hls_source::HlsMediaSource::open(
                        primary_client,
                        parsed,
                        rt,
                        diagnostics.clone(),
                        event_tx,
                        generation,
                    )?;
                    return Ok(OpenedMediaSource {
                        source: Box::new(hls_src),
                        seek_gate: None,
                        diagnostics: Some(diagnostics),
                        content_type_ext: inferred_ext,
                    });
                }

                if super::radio_source::is_live_radio_headers(resp.headers()) {
                    let content_type_ext = ct.as_deref().and_then(|raw| {
                        let base = raw.split(';').next().unwrap_or(raw).trim().to_ascii_lowercase();
                        if base.contains("mpeg") {
                            Some("mp3".to_string())
                        } else if base.contains("aac") {
                            Some("aac".to_string())
                        } else if base.contains("ogg") {
                            Some("ogg".to_string())
                        } else if base.contains("flac") {
                            Some("flac".to_string())
                        } else if base.contains("mp4") {
                            Some("m4a".to_string())
                        } else {
                            None
                        }
                    });
                    let radio_src = super::radio_source::LiveRadioSource::open_http(
                        primary_client,
                        parsed,
                        resp,
                        rt,
                        event_tx,
                        generation,
                    );
                    return Ok(OpenedMediaSource {
                        source: Box::new(radio_src),
                        seek_gate: None,
                        diagnostics: Some(diagnostics),
                        content_type_ext,
                    });
                }
            }
            initial_resp = Some(resp);
        }
    }

    let reader = rt
        .block_on(async move {
            let mut client = AudionHttpClient::new(primary_client, plain_client)
                .with_diagnostics(diag_clone);
            if let Some(resp) = initial_resp {
                client = client.with_initial_response(resp);
            }
            let stream = HttpStream::new(client, parsed)
                .await
                .map_err(|e| format!("Failed to open HTTP stream: {}", e))?;
            StreamDownload::from_stream(stream, stream_temp_storage(), settings)
                .await
                .map_err(|e| format!("Failed to start stream download: {}", e))
        })
        .map_err(|e| format!("Failed to open HTTP stream '{}': {}", path_or_url, e))?;

    let progressive = resolved_mode == StreamOpenMode::Progressive;
    let byte_len = reader.content_length();
    let (seekable, seek_gate, cache_target, cache_url) = if progressive {
        let seekable = Arc::new(AtomicBool::new(false));
        let gate = SeekGate {
            flag: Arc::clone(&seekable),
        };
        (seekable, Some(gate), None, Some(path_or_url.to_string()))
    } else {
        let seekable = Arc::new(AtomicBool::new(byte_len.is_some()));
        (seekable, None, take_cache_target(path_or_url), None)
    };

    Ok(OpenedMediaSource {
        source: Box::new(HttpMediaSource {
            reader: Some(reader),
            byte_len,
            download_complete,
            seekable,
            progressive,
            cursor_pos: 0,
            pending_eof: false,
            cache_target,
            cache_url,
            content_type_ext: None,
        }),
        seek_gate,
        diagnostics: Some(diagnostics),
        content_type_ext: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infer_url_extension_handles_youtube_mime_and_plain_paths() {
        assert_eq!(
            infer_url_extension("https://rr1---sn.googlevideo.com/videoplayback?mime=audio%2Fwebm&itag=251").as_deref(),
            Some("webm")
        );
        assert_eq!(
            infer_url_extension("https://rr1---sn.googlevideo.com/videoplayback?mime=audio%2Fmp4&itag=140").as_deref(),
            Some("m4a")
        );
        assert_eq!(
            infer_url_extension("https://rr1---sn.googlevideo.com/videoplayback?itag=18&mime=video%2Fmp4&c=ANDROID").as_deref(),
            Some("mp4")
        );
        assert_eq!(
            infer_url_extension("https://example.com/stream?itag=18&mime=video/mp4").as_deref(),
            Some("mp4")
        );
        assert_eq!(
            infer_url_extension("https://example.com/tracks/song.flac?token=abc#frag").as_deref(),
            Some("flac")
        );
        assert_eq!(
            infer_url_extension("/music/album/track.opus").as_deref(),
            Some("opus")
        );
    }

    #[test]
    fn is_http_url_detects_http_and_https_only() {
        assert!(is_http_url("https://example.com/a.mp3"));
        assert!(is_http_url("http://localhost:8080/stream"));
        assert!(!is_http_url("/Users/test/song.flac"));
        assert!(!is_http_url("blob:https://app/123"));
    }

    #[test]
    fn is_muxed_video_stream_matches_http_video_mp4_only() {
        assert!(is_muxed_video_stream(
            "https://rr1---sn.googlevideo.com/videoplayback?mime=video%2Fmp4&itag=18"
        ));
        assert!(is_muxed_video_stream(
            "https://example.com/stream?mime=video/mp4"
        ));
        assert!(!is_muxed_video_stream(
            "https://example.com/stream?mime=audio%2Fmp4&itag=140"
        ));
        assert!(!is_muxed_video_stream("/music/movie.mp4"));
    }

    /// Serves a response with the given Content-Length, waits `body_delay`,
    /// then writes `body_len` bytes (possibly fewer than Content-Length).
    /// Handles Range requests and multiple connections so stream-download's
    /// seek/reconnect logic can finish the download.
    fn spawn_delayed_http_server(
        content_length: usize,
        body_delay: std::time::Duration,
        body_len: usize,
    ) -> String {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for _ in 0..32 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            request.extend_from_slice(&buf[..n]);
                            if request.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let request_text = String::from_utf8_lossy(&request);
                let range_start = request_text.lines().find_map(|line| {
                    let line = line.trim();
                    if !line.to_ascii_lowercase().starts_with("range:") {
                        return None;
                    }
                    let spec = line.split_once(':')?.1.trim();
                    spec.strip_prefix("bytes=")?
                        .split('-')
                        .next()?
                        .trim()
                        .parse::<usize>()
                        .ok()
                });

                if let Some(start) = range_start {
                    let start = start.min(content_length);
                    let len = content_length.saturating_sub(start);
                    let headers = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        len,
                        start,
                        content_length.saturating_sub(1),
                        content_length
                    );
                    let _ = stream.write_all(headers.as_bytes());
                    let _ = stream.write_all(&vec![0u8; len]);
                } else {
                    let headers = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        content_length
                    );
                    let _ = stream.write_all(headers.as_bytes());
                    let _ = stream.flush();
                    std::thread::sleep(body_delay);
                    let _ = stream.write_all(&vec![0u8; body_len]);
                }
                let _ = stream.flush();
            }
        });
        format!(
            "http://{}/videoplayback?itag=18&mime=video%2Fmp4&c=ANDROID",
            addr
        )
    }

    #[test]
    fn progressive_muxed_stream_open_does_not_wait_for_full_download() {
        let url = spawn_delayed_http_server(1_000_000, std::time::Duration::from_secs(3), 1024);

        let started = std::time::Instant::now();
        let opened = open_media_source_for_playback(&url, None, 0).expect("open progressive stream");
        let elapsed = started.elapsed();

        assert!(
            elapsed < std::time::Duration::from_millis(1500),
            "progressive open blocked for {:?}",
            elapsed
        );
        assert!(opened.seek_gate.is_some());
        assert!(!opened.source.is_seekable());
        assert_eq!(opened.source.byte_len(), Some(1_000_000));

        opened.seek_gate.as_ref().unwrap().allow();
        assert!(opened.source.is_seekable());
    }

    #[test]
    fn eager_http_open_remains_seekable() {
        let url = spawn_delayed_http_server(32 * 1024, std::time::Duration::ZERO, 32 * 1024);
        let source = open_media_source(&url).expect("open eager stream");

        assert!(source.is_seekable());
        assert_eq!(source.byte_len(), Some(32 * 1024));
    }

    #[test]
    fn register_and_take_cache_target_is_one_shot() {
        let url = "https://example.com/cache-test-song.m4a";
        register_cache_target(
            url,
            CachePersistTarget {
                dest_path: PathBuf::from("/tmp/stream_42.m4a"),
                on_persisted: Box::new(|_, _| {}),
            },
        );
        let first = take_cache_target(url);
        assert!(first.is_some());
        assert_eq!(first.unwrap().dest_path, PathBuf::from("/tmp/stream_42.m4a"));
        assert!(take_cache_target(url).is_none());
    }

    #[test]
    fn infer_stream_user_agent_matches_all_innertube_clients() {
        let check = |c: &str, needle: &str| {
            let u: reqwest::Url = format!(
                "https://rr1---sn.googlevideo.com/videoplayback?itag=140&c={}",
                c
            )
            .parse()
            .unwrap();
            let ua = infer_stream_user_agent(&u).expect("googlevideo UA");
            assert!(
                ua.contains(needle),
                "c={} returned UA '{}', expected substring '{}'",
                c,
                ua,
                needle
            );
        };

        check("IOS", "com.google.ios.youtube");
        check("ANDROID_MUSIC", "com.google.android.apps.youtube.music");
        check("ANDROID", "com.google.android.youtube/21.26.364");
        check("ANDROID_VR", "com.google.android.apps.youtube.vr.oculus");
        check("TVHTML5", "Cobalt");
        check("TVHTML5_SIMPLY_EMBEDDED_PLAYER", "Cobalt");
        check("WEB_REMIX", "Chrome/");
        check("WEB_EMBEDDED_PLAYER", "Chrome/");
        check("WEB", "Chrome/");

        let non_yt: reqwest::Url = "https://cdn.example.com/audio.flac?c=WEB_REMIX"
            .parse()
            .unwrap();
        assert!(infer_stream_user_agent(&non_yt).is_none());
    }

    #[test]
    fn stream_header_registry_reuses_within_ttl_and_expires() {
        let url = "https://rr2---sn.googlevideo.com/videoplayback?itag=251&c=WEB_REMIX&test=ttl";
        let mut hdrs = HashMap::new();
        hdrs.insert("User-Agent".to_string(), "CustomPluginUA/1.0".to_string());
        hdrs.insert("Referer".to_string(), "https://music.youtube.com/".to_string());

        register_stream_headers_with_ttl(url, hdrs, Duration::from_millis(80));
        // Multiple lookups within TTL succeed (probe + Symphonia + Opus fallback).
        assert_eq!(
            lookup_stream_headers(url)
                .as_ref()
                .and_then(|m| m.get("User-Agent"))
                .map(String::as_str),
            Some("CustomPluginUA/1.0")
        );
        assert!(lookup_stream_headers(url).is_some());

        std::thread::sleep(Duration::from_millis(120));
        assert!(lookup_stream_headers(url).is_none());
    }

    #[test]
    fn explicit_plugin_headers_override_inferred_user_agent_and_send_over_http() {
        use std::io::{Read as _, Write as _};

        // 1. Unit check: explicit User-Agent overrides googlevideo inferred UA
        let yt_url = "https://rr3---sn.googlevideo.com/videoplayback?itag=140&c=IOS&test=override";
        let parsed_yt: reqwest::Url = yt_url.parse().unwrap();
        let mut reg = HashMap::new();
        reg.insert("user-agent".to_string(), "PluginOverrideUA/2.0".to_string());
        reg.insert("Origin".to_string(), "https://www.youtube.com".to_string());
        register_stream_headers(yt_url, reg);

        let (ua, map) = resolve_effective_headers(yt_url, &parsed_yt);
        assert_eq!(ua.as_deref(), Some("PluginOverrideUA/2.0"));
        assert_eq!(
            map.get("origin").and_then(|v| v.to_str().ok()),
            Some("https://www.youtube.com")
        );

        // 2. End-to-end HTTP check: open_media_source sends registered headers on wire
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(Vec::<String>::new()));
        let captured_bg = Arc::clone(&captured);

        std::thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                captured_bg
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&req).into_owned());
                let body = [0u8; 1024];
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: audio/mp4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });

        let wire_url = format!("http://{}/videoplayback?itag=140", addr);
        let mut wire_headers = HashMap::new();
        wire_headers.insert("User-Agent".to_string(), "AudionPluginTestUA/9.9".to_string());
        wire_headers.insert("Referer".to_string(), "https://www.youtube.com/tv".to_string());
        register_stream_headers(&wire_url, wire_headers);

        let _src = open_media_source(&wire_url).expect("open stream with custom headers");
        let requests = captured.lock().unwrap();
        assert!(!requests.is_empty(), "expected at least one HTTP request");
        let first_req = requests[0].to_ascii_lowercase();
        assert!(
            first_req.contains("user-agent: audionplugintestua/9.9"),
            "missing custom user-agent in request:\n{}",
            requests[0]
        );
        assert!(
            first_req.contains("referer: https://www.youtube.com/tv"),
            "missing custom referer in request:\n{}",
            requests[0]
        );
    }

    #[test]
    fn extract_bound_local_addr_matches_ipv4_and_ipv6_query_params() {
        let v4: reqwest::Url = "https://rr4.googlevideo.com/videoplayback?ip=118.99.103.181&c=WEB_REMIX"
            .parse()
            .unwrap();
        assert_eq!(
            extract_bound_local_addr(&v4),
            Some(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
        );

        let v6: reqwest::Url = "https://rr4.googlevideo.com/videoplayback?ip=2001:4860:4860::8888"
            .parse()
            .unwrap();
        assert_eq!(
            extract_bound_local_addr(&v6),
            Some(IpAddr::V6(Ipv6Addr::UNSPECIFIED))
        );

        let none: reqwest::Url = "https://rr4.googlevideo.com/videoplayback?c=WEB_REMIX"
            .parse()
            .unwrap();
        assert_eq!(extract_bound_local_addr(&none), None);
    }

    #[test]
    fn parse_content_range_total_extracts_total_from_partial_content() {
        assert_eq!(parse_content_range_total("bytes 0-1023/1024"), Some(1024));
        assert_eq!(
            parse_content_range_total("bytes 0-3419325/3419326"),
            Some(3419326)
        );
        assert_eq!(parse_content_range_total("bytes 0-1023/*"), None);
        assert_eq!(parse_content_range_total("invalid"), None);
    }

    #[test]
    fn retry_with_range_header_recovers_from_403_on_bare_get() {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        std::thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let req_lower = String::from_utf8_lossy(&req).to_ascii_lowercase();
                if req_lower.contains("range:") {
                    let body = [0u8; 1024];
                    let resp = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes 0-1023/1024\r\nContent-Type: audio/mp4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(&body);
                } else {
                    let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                let _ = stream.flush();
            }
        });

        let url = format!("http://{}/videoplayback?itag=140", addr);
        let src = open_media_source(&url).expect("retry with Range header recovers from 403");
        assert_eq!(src.byte_len(), Some(1024));
    }

    #[test]
    fn chunked_range_fallback_streams_full_payload_when_full_range_returns_403() {
        use std::io::{Read as _, Write as _};

        let total_len: usize = 200_000;
        let payload: Vec<u8> = (0..total_len).map(|i| (i % 251) as u8).collect();
        let payload_bg = Arc::new(payload.clone());

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        std::thread::spawn(move || {
            for _ in 0..32 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let req_text = String::from_utf8_lossy(&req);
                let parsed_range = req_text.lines().find_map(|line| {
                    let trimmed = line.trim();
                    if !trimmed.to_ascii_lowercase().starts_with("range:") {
                        return None;
                    }
                    let spec = trimmed.split_once(':')?.1.trim().strip_prefix("bytes=")?;
                    let (s, e) = spec.split_once('-')?;
                    let start = s.trim().parse::<usize>().ok()?;
                    let end = if e.trim().is_empty() {
                        None
                    } else {
                        Some(e.trim().parse::<usize>().ok()?)
                    };
                    Some((start, end))
                });

                if let Some((start, Some(end))) = parsed_range {
                    let end = end.min(total_len - 1);
                    let span = end.saturating_sub(start) + 1;
                    // Reject any chunk > 64 KB (simulates googlevideo rejecting 512K/128K/full while allowing <= 64K)
                    if span <= 65_536 && start < total_len {
                        let resp = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nContent-Type: audio/mp4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            span, start, end, total_len
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(&payload_bg[start..=end]);
                    } else {
                        let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(resp.as_bytes());
                    }
                } else {
                    let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                let _ = stream.flush();
            }
        });

        let url: reqwest::Url = format!("http://{}/videoplayback?itag=140&clen={}", addr, total_len)
            .parse()
            .unwrap();
        let rt = stream_runtime().unwrap();
        let mut reader = rt
            .block_on(async move {
                let primary = ReqwestClient::new();
                let plain = ReqwestClient::new();
                let client = AudionHttpClient::new(primary, plain).with_force_googlevideo();
                let stream = HttpStream::new(client, url).await.unwrap();
                StreamDownload::from_stream(stream, TempStorageProvider::new(), Settings::default()).await
            })
            .expect("chunked fallback opens stream");

        assert_eq!(reader.seek(SeekFrom::End(0)).unwrap(), total_len as u64);
        reader.seek(SeekFrom::Start(0)).unwrap();
        let mut actual = Vec::new();
        reader.read_to_end(&mut actual).unwrap();
        assert_eq!(actual.len(), total_len);
        assert_eq!(actual, payload);
    }

    #[test]
    fn plain_client_fallback_recovers_when_origin_header_rejected() {
        use std::io::{Read as _, Write as _};

        let body: Vec<u8> = (0..1024usize).map(|i| (i & 0xff) as u8).collect();
        let body_bg = body.clone();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        std::thread::spawn(move || {
            for _ in 0..8 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let lower = String::from_utf8_lossy(&req).to_ascii_lowercase();
                if lower.contains("origin:") || lower.contains("referer:") {
                    let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                } else {
                    let resp = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes 0-{}/{}\r\nContent-Type: audio/mp4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        body_bg.len(),
                        body_bg.len() - 1,
                        body_bg.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(&body_bg);
                }
                let _ = stream.flush();
            }
        });

        let url: reqwest::Url = format!("http://{}/videoplayback?itag=140&clen={}", addr, body.len())
            .parse()
            .unwrap();
        let rt = stream_runtime().unwrap();
        let mut reader = rt
            .block_on(async move {
                let mut p_hdrs = HeaderMap::new();
                p_hdrs.insert(header::ORIGIN, HeaderValue::from_static("https://music.youtube.com"));
                p_hdrs.insert(header::REFERER, HeaderValue::from_static("https://music.youtube.com/"));
                let primary = ReqwestClient::builder().default_headers(p_hdrs).build().unwrap();
                let plain = ReqwestClient::new();
                let client = AudionHttpClient::new(primary, plain).with_force_googlevideo();
                let stream = HttpStream::new(client, url).await.unwrap();
                StreamDownload::from_stream(stream, TempStorageProvider::new(), Settings::default()).await
            })
            .expect("plain fallback recovers when Origin/Referer rejected");

        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        assert_eq!(out, body);
    }

    #[test]
    fn error_message_includes_attempt_summary_on_all_403() {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        std::thread::spawn(move || {
            for _ in 0..16 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });

        let url: reqwest::Url = format!("http://{}/videoplayback?itag=140&clen=3419326", addr)
            .parse()
            .unwrap();
        let rt = stream_runtime().unwrap();
        let msg = rt.block_on(async move {
            let client = AudionHttpClient::new(ReqwestClient::new(), ReqwestClient::new())
                .with_force_googlevideo();
            let err = HttpStream::new(client, url).await.unwrap_err();
            err.decode_error().await
        });

        assert!(msg.contains("403"), "unexpected err: {}", msg);
        assert!(msg.contains("[attempts:"), "missing attempts summary in '{}'", msg);
        assert!(msg.contains("full=403"), "missing full=403 in '{}'", msg);
        assert!(msg.contains("c512k=403"), "missing c512k=403 in '{}'", msg);
        assert!(msg.contains("c16k=403"), "missing c16k=403 in '{}'", msg);
    }

    #[test]
    fn open_media_source_does_not_seek_past_eof_during_open() {
        use std::io::{Read as _, Write as _};
        use std::sync::atomic::AtomicUsize;

        let content_length: usize = 512 * 1024;
        let requests = Arc::new(AtomicUsize::new(0));
        let saw_range = Arc::new(AtomicBool::new(false));
        let req_bg = Arc::clone(&requests);
        let range_bg = Arc::clone(&saw_range);

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        std::thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                req_bg.fetch_add(1, Ordering::AcqRel);
                let req_lower = String::from_utf8_lossy(&req).to_ascii_lowercase();
                if req_lower.contains("range:") {
                    range_bg.store(true, Ordering::Release);
                    let resp = "HTTP/1.1 500 Unexpected Range Seek\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                } else {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: audio/mp4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        content_length
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    let chunk = vec![0xABu8; 64 * 1024];
                    for _ in 0..(content_length / chunk.len()) {
                        if stream.write_all(&chunk).is_err() {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                }
                let _ = stream.flush();
            }
        });

        let url = format!("http://{}/track.m4a", addr);
        let mut src = open_media_source(&url).expect("open eager stream without EOF seek");
        assert_eq!(src.byte_len(), Some(content_length as u64));
        assert!(src.is_seekable());
        assert!(!saw_range.load(Ordering::Acquire), "unexpected Range seek during open");
        assert_eq!(requests.load(Ordering::Acquire), 1);

        let mut head = [0u8; 16];
        src.read_exact(&mut head).expect("read initial bytes");
        assert_eq!(head, [0xABu8; 16]);
    }

    #[test]
    fn googlevideo_empty_200_falls_through_to_chunked_fallback() {
        use std::io::{Read as _, Write as _};

        let total_len: usize = 200_000;
        let mut payload: Vec<u8> = (0..total_len).map(|i| ((i % 247) + 1) as u8).collect();
        payload[..12].copy_from_slice(b"\x00\x00\x00\x18ftypM4A ");
        let payload_bg = Arc::new(payload.clone());

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        std::thread::spawn(move || {
            for _ in 0..32 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let req_text = String::from_utf8_lossy(&req);
                let parsed_range = req_text.lines().find_map(|line| {
                    let trimmed = line.trim();
                    if !trimmed.to_ascii_lowercase().starts_with("range:") {
                        return None;
                    }
                    let spec = trimmed.split_once(':')?.1.trim().strip_prefix("bytes=")?;
                    let (s, e) = spec.split_once('-')?;
                    let start = s.trim().parse::<usize>().ok()?;
                    let end = if e.trim().is_empty() {
                        None
                    } else {
                        Some(e.trim().parse::<usize>().ok()?)
                    };
                    Some((start, end))
                });

                if let Some((start, Some(end))) = parsed_range {
                    let end = end.min(total_len - 1);
                    let span = end.saturating_sub(start) + 1;
                    if span <= 65_536 && start < total_len {
                        let resp = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nContent-Type: audio/mp4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            span, start, end, total_len
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(&payload_bg[start..=end]);
                    } else {
                        // Soft rejection: HTTP 200 OK with Content-Length: 0 on large ranges
                        let resp = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nContent-Type: audio/mp4\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(resp.as_bytes());
                    }
                } else {
                    let resp = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nContent-Type: audio/mp4\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                let _ = stream.flush();
            }
        });

        let url: reqwest::Url = format!("http://{}/videoplayback?itag=140&clen={}", addr, total_len)
            .parse()
            .unwrap();
        let diag = StreamDiagnosticsHandle::new();
        let diag_clone = diag.clone();
        let rt = stream_runtime().unwrap();
        let mut reader = rt
            .block_on(async move {
                let client = AudionHttpClient::new(ReqwestClient::new(), ReqwestClient::new())
                    .with_force_googlevideo()
                    .with_diagnostics(diag_clone);
                let stream = HttpStream::new(client, url).await.unwrap();
                StreamDownload::from_stream(stream, TempStorageProvider::new(), Settings::default()).await
            })
            .expect("empty 200 falls through to chunked range fallback");

        let mut actual = Vec::new();
        reader.read_to_end(&mut actual).unwrap();
        assert_eq!(actual.len(), total_len);
        assert_eq!(actual, payload);

        let summary = diag.summary().expect("diagnostics recorded");
        assert!(summary.contains("strategy=c64k"), "unexpected diag: {}", summary);
        assert!(summary.contains("full=200(clen0)"), "unexpected diag: {}", summary);
        assert!(summary.contains("head=00000018667479704d344120"), "unexpected diag: {}", summary);
    }

    #[test]
    fn googlevideo_all_empty_200_returns_fetch_error_with_attempts() {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        std::thread::spawn(move || {
            for _ in 0..16 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let resp = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: audio/mp4\r\nConnection: close\r\n\r\n0\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });

        let url: reqwest::Url = format!("http://{}/videoplayback?itag=140&clen=3160669", addr)
            .parse()
            .unwrap();
        let rt = stream_runtime().unwrap();
        let msg = rt.block_on(async move {
            let client = AudionHttpClient::new(ReqwestClient::new(), ReqwestClient::new())
                .with_force_googlevideo();
            let err = HttpStream::new(client, url).await.unwrap_err();
            err.decode_error().await
        });

        assert!(msg.contains("[attempts:"), "missing attempts summary in '{}'", msg);
        assert!(msg.contains("full=200(empty0)"), "missing full=200(empty0) in '{}'", msg);
        assert!(msg.contains("c64k=200(empty0)"), "missing c64k=200(empty0) in '{}'", msg);
    }

    #[test]
    fn googlevideo_eof_seek_probe_does_not_kill_active_stream() {
        use std::io::{Read as _, Write as _};

        assert!(is_googlevideo_url_str(
            "https://rr3---sn-cp1oxu-jb3el.googlevideo.com/videoplayback?itag=140&mime=audio%2Fmp4"
        ));
        assert!(!is_googlevideo_url_str("https://example.com/track.m4a"));

        let content_length: usize = 512 * 1024;
        let saw_range = Arc::new(AtomicBool::new(false));
        let range_bg = Arc::clone(&saw_range);

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        std::thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let req_lower = String::from_utf8_lossy(&req).to_ascii_lowercase();
                if req_lower.contains("range:") {
                    range_bg.store(true, Ordering::Release);
                    let resp = "HTTP/1.1 500 Unexpected Range Seek\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                } else {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: audio/mp4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        content_length
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    let chunk = vec![0x42u8; 32 * 1024];
                    for _ in 0..(content_length / chunk.len()) {
                        if stream.write_all(&chunk).is_err() {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(25));
                    }
                }
                let _ = stream.flush();
            }
        });

        let url = format!("http://{}/track.m4a", addr);
        let mut src = open_media_source(&url).expect("open eager stream");
        // Emulate symphonia-format-isomp4 probing length via SeekFrom::End(0) + SeekFrom::Start(0)
        assert_eq!(src.seek(SeekFrom::End(0)).unwrap(), content_length as u64);
        assert_eq!(src.seek(SeekFrom::Current(0)).unwrap(), content_length as u64);
        let mut eof_buf = [0u8; 4];
        assert_eq!(src.read(&mut eof_buf).unwrap(), 0);
        assert_eq!(src.seek(SeekFrom::Start(0)).unwrap(), 0);

        let mut head = [0u8; 16];
        src.read_exact(&mut head).expect("read initial bytes after End(0) length probe");
        assert_eq!(head, [0x42u8; 16]);
        assert!(
            !saw_range.load(Ordering::Acquire),
            "SeekFrom::End(0) length probe must not trigger a Range request or kill active stream"
        );
    }

    #[test]
    fn chunked_continuation_steps_down_chunk_size_and_falls_back_to_query_range_on_403() {
        use std::io::{Read as _, Write as _};

        let total_len: usize = 700_000;
        let mut payload: Vec<u8> = (0..total_len).map(|i| ((i % 239) + 1) as u8).collect();
        payload[..12].copy_from_slice(b"\x00\x00\x00\x18ftypdash");
        let payload_bg = Arc::new(payload.clone());

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        std::thread::spawn(move || {
            for _ in 0..64 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 2048];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let req_text = String::from_utf8_lossy(&req);
                let first_line = req_text.lines().next().unwrap_or("");
                let target_path = first_line.split_whitespace().nth(1).unwrap_or("");
                let query_range = target_path
                    .split_once('?')
                    .and_then(|(_, q)| {
                        q.split('&').find_map(|pair| {
                            let (k, v) = pair.split_once('=')?;
                            if k != "range" {
                                return None;
                            }
                            let (s, e) = v.split_once('-')?;
                            Some((s.parse::<usize>().ok()?, e.parse::<usize>().ok()?))
                        })
                    });
                let header_range = req_text.lines().find_map(|line| {
                    let trimmed = line.trim();
                    if !trimmed.to_ascii_lowercase().starts_with("range:") {
                        return None;
                    }
                    let spec = trimmed.split_once(':')?.1.trim().strip_prefix("bytes=")?;
                    let (s, e) = spec.split_once('-')?;
                    Some((s.trim().parse::<usize>().ok()?, e.trim().parse::<usize>().ok()?))
                });

                if let Some((start, end)) = query_range {
                    let end = end.min(total_len - 1);
                    let span = end.saturating_sub(start) + 1;
                    // Query-param &range= succeeds for chunks <= 64 KB at any offset (returns 200 OK)
                    if span <= 65_536 && start < total_len {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: audio/mp4\r\nConnection: close\r\n\r\n",
                            span
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(&payload_bg[start..=end]);
                    } else {
                        let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(resp.as_bytes());
                    }
                } else if let Some((start, end)) = header_range {
                    let end = end.min(total_len - 1);
                    let span = end.saturating_sub(start) + 1;
                    // HTTP Range header ONLY succeeds for chunk 0 (start == 0, span <= 512 KB),
                    // mimicking iOS c512k=206 on initial open followed by 403 on subsequent Range headers!
                    if start == 0 && span <= 524_288 {
                        let resp = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nContent-Type: audio/mp4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            span, start, end, total_len
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(&payload_bg[start..=end]);
                    } else {
                        let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(resp.as_bytes());
                    }
                } else {
                    let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                let _ = stream.flush();
            }
        });

        let url: reqwest::Url = format!("http://{}/videoplayback?itag=140&clen={}", addr, total_len)
            .parse()
            .unwrap();
        let rt = stream_runtime().unwrap();
        let mut reader = rt
            .block_on(async move {
                let client = AudionHttpClient::new(ReqwestClient::new(), ReqwestClient::new())
                    .with_force_googlevideo();
                let stream = HttpStream::new(client, url).await.unwrap();
                StreamDownload::from_stream(stream, TempStorageProvider::new(), Settings::default()).await
            })
            .expect("chunked continuation opens stream");

        let mut actual = Vec::new();
        reader.read_to_end(&mut actual).unwrap();
        assert_eq!(actual.len(), total_len);
        assert_eq!(actual, payload);
    }

    #[test]
    fn get_range_records_runtime_error_in_diagnostics_when_all_chunks_fail() {
        use std::io::{Read as _, Write as _};

        let total_len: usize = 200_000;
        let payload: Vec<u8> = (0..65_536usize).map(|i| ((i % 251) + 1) as u8).collect();
        let payload_bg = Arc::new(payload);

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        std::thread::spawn(move || {
            for _ in 0..64 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 2048];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let req_text = String::from_utf8_lossy(&req);
                let is_first_64k = req_text.lines().any(|line| {
                    let l = line.trim().to_ascii_lowercase();
                    l == "range: bytes=0-65535"
                });
                if is_first_64k {
                    let resp = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: 65536\r\nContent-Range: bytes 0-65535/{}\r\nContent-Type: audio/mp4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        total_len
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(&payload_bg);
                } else {
                    let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                let _ = stream.flush();
            }
        });

        let url: reqwest::Url = format!("http://{}/videoplayback?itag=140&clen={}", addr, total_len)
            .parse()
            .unwrap();
        let diag = StreamDiagnosticsHandle::new();
        let diag_clone = diag.clone();
        let rt = stream_runtime().unwrap();
        let mut reader = rt
            .block_on(async move {
                let client = AudionHttpClient::new(ReqwestClient::new(), ReqwestClient::new())
                    .with_force_googlevideo()
                    .with_diagnostics(diag_clone);
                let stream = HttpStream::new(client, url).await.unwrap();
                StreamDownload::from_stream(stream, TempStorageProvider::new(), Settings::default()).await
            })
            .expect("chunk 0 opens stream");

        let mut sink = Vec::new();
        let _ = reader.read_to_end(&mut sink);
        let summary = diag.summary().expect("diagnostics recorded");
        assert!(summary.contains("err="), "missing runtime error in '{}'", summary);
        assert!(summary.contains("65536"), "missing failing offset in '{}'", summary);
        assert!(summary.contains("403"), "missing 403 in '{}'", summary);
    }

    #[test]
    fn googlevideo_chunked_resumes_mid_chunk_drop_and_tracks_bytes() {
        use std::io::{Read as _, Write as _};
        use std::sync::atomic::AtomicUsize;

        let total_len: usize = 900_000;
        let payload: Vec<u8> = (0..total_len).map(|i| ((i * 31) % 251) as u8).collect();
        let payload_bg = Arc::new(payload.clone());
        let drop_once = Arc::new(AtomicUsize::new(0));
        let drop_bg = Arc::clone(&drop_once);

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        std::thread::spawn(move || {
            for _ in 0..24 {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 2048];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let req_text = String::from_utf8_lossy(&req);
                let header_range = req_text.lines().find_map(|line| {
                    let t = line.trim();
                    if !t.to_ascii_lowercase().starts_with("range:") {
                        return None;
                    }
                    let spec = t.split_once(':')?.1.trim().strip_prefix("bytes=")?;
                    let (s, e) = spec.split_once('-')?;
                    Some((s.trim().parse::<usize>().ok()?, e.trim().parse::<usize>().ok()?))
                });
                if let Some((start, end)) = header_range {
                    let end = end.min(total_len - 1);
                    let span = end.saturating_sub(start) + 1;
                    if span <= 524_288 && start < total_len {
                        let resp = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nContent-Type: audio/mp4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            span, start, end, total_len
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        // Simulate a mid-chunk TCP drop on the first chunk-1 fetch.
                        if start == 524_288 && drop_bg.fetch_add(1, Ordering::SeqCst) == 0 {
                            let partial = (start + 65_536).min(end + 1);
                            let _ = stream.write_all(&payload_bg[start..partial]);
                            let _ = stream.flush();
                            continue;
                        }
                        let _ = stream.write_all(&payload_bg[start..=end]);
                    } else {
                        let _ = stream.write_all(
                            b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                    }
                } else {
                    let _ = stream.write_all(
                        b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
                let _ = stream.flush();
            }
        });

        let url: reqwest::Url = format!(
            "http://{}/videoplayback?itag=140&mime=audio%2Fmp4&clen={}",
            addr, total_len
        )
        .parse()
        .unwrap();
        let diag = StreamDiagnosticsHandle::new();
        let diag_clone = diag.clone();
        let rt = stream_runtime().unwrap();
        let mut reader = rt
            .block_on(async move {
                let client = AudionHttpClient::new(ReqwestClient::new(), ReqwestClient::new())
                    .with_force_googlevideo()
                    .with_diagnostics(diag_clone);
                let stream = HttpStream::new(client, url).await.unwrap();
                StreamDownload::from_stream(stream, TempStorageProvider::new(), Settings::default())
                    .await
            })
            .expect("open chunked stream");

        let mut downloaded = Vec::new();
        reader.read_to_end(&mut downloaded).expect("read full stream");
        assert_eq!(downloaded.len(), total_len);
        assert_eq!(downloaded, payload);

        let summary = diag.summary().expect("diagnostics summary");
        assert!(
            summary.contains(&format!("streamed={}", total_len)),
            "expected streamed={} in '{}'",
            total_len,
            summary
        );
        assert!(
            summary.contains("chunks="),
            "expected chunks counter in '{}'",
            summary
        );
        assert!(
            !diag.has_runtime_error(),
            "recovered mid-chunk drop should not set runtime error: '{}'",
            summary
        );
    }
}
