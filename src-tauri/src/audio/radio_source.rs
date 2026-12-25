//! Bounded circular buffer MediaSource for infinite live radio / Shoutcast / Icecast streams.
//!
//! Uses a fixed 4 MB in-memory circular queue (`VecDeque<u8>`) so memory never grows
//! unboundedly over hours of listening, strips interleaved ICY metadata (`icy-metaint`)
//! while emitting `AudioEvent::StreamMetadata { title }`, and automatically reconnects
//! with exponential backoff on transient socket drops.

use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crossbeam::channel::Sender;
use futures::StreamExt;
use reqwest::header::{HeaderMap, HeaderValue};
use symphonia::core::io::MediaSource;

use super::mod_types::AudioEvent;

/// Fixed 4 MB circular buffer capacity so 24-hour live radio never leaks memory or disk.
pub const RADIO_BUFFER_CAPACITY: usize = 4 * 1024 * 1024;
const MAX_RECONNECT_ATTEMPTS: u32 = 5;

/// Stateful ICY metadata demuxer. Strips metadata blocks interleaved every `metaint`
/// audio bytes and parses `StreamTitle='...'` updates without polluting the audio stream.
pub struct IcyDemuxer {
    metaint: Option<usize>,
    audio_bytes_until_meta: usize,
    state: IcyParseState,
    meta_buf: Vec<u8>,
    meta_remaining: usize,
    last_title: Option<String>,
}

enum IcyParseState {
    Audio,
    MetaLength,
    MetaBody,
}

impl IcyDemuxer {
    pub fn new(metaint: Option<usize>) -> Self {
        let metaint = metaint.filter(|&n| n > 0);
        Self {
            metaint,
            audio_bytes_until_meta: metaint.unwrap_or(0),
            state: IcyParseState::Audio,
            meta_buf: Vec::new(),
            meta_remaining: 0,
            last_title: None,
        }
    }

    /// Processes `input`, writing pure audio bytes into `audio_out` and calling `on_title`
    /// whenever a new non-empty `StreamTitle` is parsed.
    pub fn process<F>(&mut self, input: &[u8], audio_out: &mut Vec<u8>, mut on_title: F)
    where
        F: FnMut(String),
    {
        let Some(metaint) = self.metaint else {
            audio_out.extend_from_slice(input);
            return;
        };

        let mut i = 0;
        while i < input.len() {
            match self.state {
                IcyParseState::Audio => {
                    let take = self.audio_bytes_until_meta.min(input.len() - i);
                    audio_out.extend_from_slice(&input[i..i + take]);
                    i += take;
                    self.audio_bytes_until_meta -= take;
                    if self.audio_bytes_until_meta == 0 {
                        self.state = IcyParseState::MetaLength;
                    }
                }
                IcyParseState::MetaLength => {
                    let meta_len = (input[i] as usize) * 16;
                    i += 1;
                    if meta_len == 0 {
                        self.audio_bytes_until_meta = metaint;
                        self.state = IcyParseState::Audio;
                    } else {
                        self.meta_buf.clear();
                        self.meta_buf.reserve(meta_len);
                        self.meta_remaining = meta_len;
                        self.state = IcyParseState::MetaBody;
                    }
                }
                IcyParseState::MetaBody => {
                    let take = self.meta_remaining.min(input.len() - i);
                    self.meta_buf.extend_from_slice(&input[i..i + take]);
                    i += take;
                    self.meta_remaining -= take;
                    if self.meta_remaining == 0 {
                        if let Some(title) = parse_icy_stream_title(&self.meta_buf) {
                            if self.last_title.as_deref() != Some(title.as_str()) {
                                self.last_title = Some(title.clone());
                                on_title(title);
                            }
                        }
                        self.audio_bytes_until_meta = metaint;
                        self.state = IcyParseState::Audio;
                    }
                }
            }
        }
    }
}

/// Parses `StreamTitle='...';` out of a null-padded ICY metadata block.
pub fn parse_icy_stream_title(block: &[u8]) -> Option<String> {
    let trimmed_len = block
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(block.len());
    let text = String::from_utf8_lossy(&block[..trimmed_len]);
    let marker = "StreamTitle='";
    let start = text.find(marker)? + marker.len();
    let rest = &text[start..];
    // Find closing `';` or final `'`
    let end = rest
        .find("';")
        .or_else(|| rest.rfind('\''))?;
    let title = rest[..end].trim();
    if title.is_empty() {
        None
    } else {
        Some(title.to_string())
    }
}

struct CircularState {
    buf: VecDeque<u8>,
    eof: bool,
    closed: bool,
    error: Option<String>,
}

struct BoundedCircularQueue {
    cap: usize,
    state: Mutex<CircularState>,
    not_empty: Condvar,
    not_full: Condvar,
    peak_len: AtomicUsize,
}

impl BoundedCircularQueue {
    fn new(cap: usize) -> Arc<Self> {
        let cap = cap.max(4096);
        Arc::new(Self {
            cap,
            state: Mutex::new(CircularState {
                buf: VecDeque::with_capacity(cap.min(256 * 1024)),
                eof: false,
                closed: false,
                error: None,
            }),
            not_empty: Condvar::new(),
            not_full: Condvar::new(),
            peak_len: AtomicUsize::new(0),
        })
    }

    fn push_all(&self, mut data: &[u8]) -> bool {
        let Ok(mut guard) = self.state.lock() else {
            return false;
        };
        while !data.is_empty() {
            while guard.buf.len() >= self.cap && !guard.closed {
                guard = match self.not_full.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return false,
                };
            }
            if guard.closed {
                return false;
            }
            let space = self.cap - guard.buf.len();
            let take = space.min(data.len());
            guard.buf.extend(&data[..take]);
            let cur_len = guard.buf.len();
            self.peak_len.fetch_max(cur_len, Ordering::Relaxed);
            data = &data[take..];
            self.not_empty.notify_one();
        }
        true
    }

    fn finish(&self, error: Option<String>) {
        if let Ok(mut guard) = self.state.lock() {
            guard.eof = true;
            if guard.error.is_none() {
                guard.error = error;
            }
            self.not_empty.notify_all();
        }
    }

    fn close(&self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.closed = true;
            guard.eof = true;
            self.not_empty.notify_all();
            self.not_full.notify_all();
        }
    }

    fn read(&self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let mut guard = self
            .state
            .lock()
            .map_err(|_| io::Error::other("LiveRadioSource lock poisoned"))?;
        loop {
            if !guard.buf.is_empty() {
                let n = out.len().min(guard.buf.len());
                for slot in out.iter_mut().take(n) {
                    *slot = guard.buf.pop_front().unwrap();
                }
                self.not_full.notify_one();
                return Ok(n);
            }
            if guard.eof || guard.closed {
                if let Some(ref err) = guard.error {
                    return Err(io::Error::new(io::ErrorKind::BrokenPipe, err.clone()));
                }
                return Ok(0);
            }
            guard = self
                .not_empty
                .wait(guard)
                .map_err(|_| io::Error::other("LiveRadioSource condvar poisoned"))?;
        }
    }

    fn peak_bytes(&self) -> usize {
        self.peak_len.load(Ordering::Relaxed)
    }
}

pub struct LiveRadioSource {
    queue: Arc<BoundedCircularQueue>,
    stop_flag: Arc<AtomicBool>,
}

impl LiveRadioSource {
    /// Opens an HTTP live radio stream with `Icy-MetaData: 1`, stripping ICY metadata
    /// blocks and automatically reconnecting with exponential backoff on socket drops.
    pub fn open_http(
        client: reqwest::Client,
        url: reqwest::Url,
        initial_response: reqwest::Response,
        rt: &'static tokio::runtime::Runtime,
        event_tx: Option<Sender<AudioEvent>>,
        generation: u64,
    ) -> Self {
        let queue = BoundedCircularQueue::new(RADIO_BUFFER_CAPACITY);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let q_clone = Arc::clone(&queue);
        let stop_clone = Arc::clone(&stop_flag);

        rt.spawn(async move {
            let mut current_resp = Some(initial_response);
            let mut reconnects = 0u32;

            loop {
                if stop_clone.load(Ordering::Acquire) {
                    break;
                }

                let resp = match current_resp.take() {
                    Some(r) => r,
                    None => {
                        if reconnects >= MAX_RECONNECT_ATTEMPTS {
                            q_clone.finish(Some(format!(
                                "Live radio disconnected after {} reconnect attempts",
                                MAX_RECONNECT_ATTEMPTS
                            )));
                            return;
                        }
                        let backoff_secs = 1u64 << reconnects.min(4);
                        reconnects += 1;
                        tracing::warn!(
                            "[RADIO] Reconnecting in {}s (attempt {}/{})...",
                            backoff_secs,
                            reconnects,
                            MAX_RECONNECT_ATTEMPTS
                        );
                        tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                        if stop_clone.load(Ordering::Acquire) {
                            break;
                        }
                        match client
                            .get(url.clone())
                            .header("Icy-MetaData", HeaderValue::from_static("1"))
                            .send()
                            .await
                        {
                            Ok(r) if r.status().is_success() => r,
                            Ok(r) => {
                                tracing::warn!("[RADIO] Reconnect returned HTTP {}", r.status());
                                continue;
                            }
                            Err(e) => {
                                tracing::warn!("[RADIO] Reconnect failed: {}", e);
                                continue;
                            }
                        }
                    }
                };

                let metaint = extract_icy_metaint(resp.headers());
                let mut demuxer = IcyDemuxer::new(metaint);
                let mut stream = resp.bytes_stream();
                let mut audio_scratch = Vec::with_capacity(16 * 1024);
                let mut received_any = false;

                while let Some(chunk_res) = stream.next().await {
                    if stop_clone.load(Ordering::Acquire) {
                        q_clone.close();
                        return;
                    }
                    match chunk_res {
                        Ok(bytes) => {
                            if bytes.is_empty() {
                                continue;
                            }
                            received_any = true;
                            reconnects = 0;
                            audio_scratch.clear();
                            demuxer.process(&bytes, &mut audio_scratch, |title| {
                                if let Some(ref tx) = event_tx {
                                    let _ = tx.try_send(AudioEvent::StreamMetadata {
                                        generation,
                                        title,
                                    });
                                }
                            });
                            if !audio_scratch.is_empty() {
                                let q_push = Arc::clone(&q_clone);
                                let payload = std::mem::take(&mut audio_scratch);
                                let ok = tokio::task::spawn_blocking(move || q_push.push_all(&payload))
                                    .await
                                    .unwrap_or(false);
                                if !ok {
                                    return;
                                }
                            }
                        }
                        Err(e) => {
                            tracing::warn!("[RADIO] Stream read error (will reconnect): {}", e);
                            break;
                        }
                    }
                }

                if !received_any && reconnects >= MAX_RECONNECT_ATTEMPTS {
                    q_clone.finish(Some("Live radio stream closed repeatedly".to_string()));
                    return;
                }
            }

            q_clone.finish(None);
        });

        Self { queue, stop_flag }
    }

    /// Test-friendly constructor feeding an arbitrary `Read` source through `IcyDemuxer`
    /// and the bounded 4 MB circular buffer.
    pub fn from_reader_with_metaint<R: Read + Send + 'static>(
        mut reader: R,
        metaint: Option<usize>,
        event_tx: Option<Sender<AudioEvent>>,
        generation: u64,
    ) -> Self {
        let queue = BoundedCircularQueue::new(RADIO_BUFFER_CAPACITY);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let q_clone = Arc::clone(&queue);
        let stop_clone = Arc::clone(&stop_flag);

        let _ = std::thread::Builder::new()
            .name("audion-radio-reader".to_string())
            .spawn(move || {
                let mut demuxer = IcyDemuxer::new(metaint);
                let mut raw = vec![0u8; 16 * 1024];
                let mut audio_out = Vec::with_capacity(16 * 1024);
                loop {
                    if stop_clone.load(Ordering::Acquire) {
                        break;
                    }
                    match reader.read(&mut raw) {
                        Ok(0) => break,
                        Ok(n) => {
                            audio_out.clear();
                            demuxer.process(&raw[..n], &mut audio_out, |title| {
                                if let Some(ref tx) = event_tx {
                                    let _ = tx.try_send(AudioEvent::StreamMetadata {
                                        generation,
                                        title,
                                    });
                                }
                            });
                            if !audio_out.is_empty() && !q_clone.push_all(&audio_out) {
                                return;
                            }
                        }
                        Err(e) => {
                            q_clone.finish(Some(e.to_string()));
                            return;
                        }
                    }
                }
                q_clone.finish(None);
            });

        Self { queue, stop_flag }
    }

    pub fn peak_buffered_bytes(&self) -> usize {
        self.queue.peak_bytes()
    }
}

impl Drop for LiveRadioSource {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        self.queue.close();
    }
}

impl Read for LiveRadioSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.queue.read(buf)
    }
}

impl Seek for LiveRadioSource {
    fn seek(&mut self, _pos: SeekFrom) -> io::Result<u64> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Live radio streams are not seekable",
        ))
    }
}

impl MediaSource for LiveRadioSource {
    fn is_seekable(&self) -> bool {
        false
    }

    fn byte_len(&self) -> Option<u64> {
        None
    }
}

pub fn extract_icy_metaint(headers: &HeaderMap) -> Option<usize> {
    headers
        .get("icy-metaint")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<usize>().ok())
        .filter(|&n| n > 0)
}

/// Detects whether HTTP response headers indicate an infinite live radio / ICY stream.
pub fn is_live_radio_headers(headers: &HeaderMap) -> bool {
    let has_content_length = headers
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .is_some();

    if has_content_length {
        return false;
    }

    let has_icy = headers.contains_key("icy-name")
        || headers.contains_key("icy-metaint")
        || headers.contains_key("icy-br")
        || headers.contains_key("icy-genre");
    if has_icy {
        return true;
    }

    let accept_ranges_none = headers
        .get(reqwest::header::ACCEPT_RANGES)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().eq_ignore_ascii_case("none"))
        .unwrap_or(true);

    let is_audio_ct = headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| {
            let ct = ct.trim().to_ascii_lowercase();
            ct.starts_with("audio/") || ct.starts_with("application/ogg")
        })
        .unwrap_or(false);

    accept_ranges_none && is_audio_ct
}
