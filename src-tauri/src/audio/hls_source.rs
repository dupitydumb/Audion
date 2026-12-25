//! Native Rust HLS (`.m3u8`, RFC 8216) playlist parser and sequential segment MediaSource.
//!
//! Keeps HLS plugin streams inside the unified Rust Symphonia + DSP + Exclusive DAC pipeline
//! instead of falling back to HTML5 `<audio>`. Supports master playlist variant selection,
//! `#EXT-X-MAP` fMP4 init segments, `#EXTINF` segment prefetching, MPEG-TS audio elementary
//! stream extraction, VOD seeking across segments, and Phase 1 `StreamNeedsRefresh` on 401/403/410.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crossbeam::channel::Sender;
use reqwest::Url;
use symphonia::core::io::MediaSource;

use super::mod_types::AudioEvent;
use super::stream_source::StreamDiagnosticsHandle;

const MAX_SEGMENT_RETRIES: u32 = 3;

#[derive(Debug, Clone)]
pub struct HlsVariant {
    pub url: Url,
    pub bandwidth: u64,
    pub codecs: Option<String>,
    pub is_audio_only: bool,
}

#[derive(Debug, Clone)]
pub struct HlsSegment {
    pub url: Url,
    pub duration_secs: f64,
}

#[derive(Debug, Clone)]
pub struct HlsMediaPlaylist {
    pub init_segment: Option<Url>,
    pub segments: Vec<HlsSegment>,
    pub is_vod: bool,
    pub target_duration_secs: f64,
    pub total_duration_secs: f64,
}

#[derive(Debug, Clone)]
pub enum HlsPlaylist {
    Master(Vec<HlsVariant>),
    Media(HlsMediaPlaylist),
}

pub fn is_hls_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let clean = lower.split(['?', '#']).next().unwrap_or(&lower);
    clean.ends_with(".m3u8")
        || lower.contains(".sndcdn.com/playlist/")
        || lower.contains("/api/manifest/hls")
        || lower.contains("/hls_playlist/")
}

pub fn is_hls_content_type(ct: Option<&str>) -> bool {
    ct.map(|s| {
        let lower = s.trim().to_ascii_lowercase();
        lower.contains("application/vnd.apple.mpegurl")
            || lower.contains("application/x-mpegurl")
            || lower.contains("audio/mpegurl")
    })
    .unwrap_or(false)
}

fn parse_attr_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{}=", key);
    let idx = line.find(&needle)?;
    let rest = &line[idx + needle.len()..];
    if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"')?;
        Some(&stripped[..end])
    } else {
        let end = rest.find(',').unwrap_or(rest.len());
        Some(rest[..end].trim())
    }
}

/// Parses an RFC 8216 HLS master or media playlist.
pub fn parse_hls_playlist(text: &str, base_url: &Url) -> Result<HlsPlaylist, String> {
    let mut variants = Vec::new();
    let mut segments = Vec::new();
    let mut init_segment: Option<Url> = None;
    let mut is_vod = false;
    let mut target_duration_secs = 6.0f64;

    let mut pending_variant: Option<(u64, Option<String>)> = None;
    let mut pending_seg_duration: Option<f64> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            if let Some(rest) = line.strip_prefix("#EXT-X-KEY:") {
                let method = parse_attr_value(rest, "METHOD").unwrap_or("NONE");
                if !method.eq_ignore_ascii_case("NONE") {
                    return Err(format!(
                        "Encrypted HLS stream (METHOD={}) requires HTML5/DRM playback",
                        method
                    ));
                }
            } else if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA:") {
                let media_type = parse_attr_value(rest, "TYPE").unwrap_or("");
                if media_type.eq_ignore_ascii_case("AUDIO") {
                    if let Some(uri) = parse_attr_value(rest, "URI") {
                        if let Ok(resolved) = base_url.join(uri) {
                            variants.push(HlsVariant {
                                url: resolved,
                                bandwidth: 256_000,
                                codecs: None,
                                is_audio_only: true,
                            });
                        }
                    }
                }
            } else if let Some(rest) = line.strip_prefix("#EXT-X-STREAM-INF:") {
                let bw = parse_attr_value(rest, "BANDWIDTH")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                let codecs = parse_attr_value(rest, "CODECS").map(|s| s.to_string());
                pending_variant = Some((bw, codecs));
            } else if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
                if let Some(uri) = parse_attr_value(rest, "URI") {
                    if let Ok(resolved) = base_url.join(uri) {
                        init_segment = Some(resolved);
                    }
                }
            } else if let Some(rest) = line.strip_prefix("#EXTINF:") {
                let dur_str = rest.split(',').next().unwrap_or("0").trim();
                let dur = dur_str.parse::<f64>().unwrap_or(0.0).max(0.0);
                pending_seg_duration = Some(dur);
            } else if let Some(rest) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
                if let Ok(d) = rest.trim().parse::<f64>() {
                    target_duration_secs = d.max(1.0);
                }
            } else if line.starts_with("#EXT-X-ENDLIST") {
                is_vod = true;
            }
            continue;
        }

        // Non-comment URI line
        if let Some((bandwidth, codecs)) = pending_variant.take() {
            if let Ok(resolved) = base_url.join(line) {
                let is_audio_only = codecs
                    .as_deref()
                    .map(|c| {
                        let lower = c.to_ascii_lowercase();
                        (lower.contains("mp4a") || lower.contains("flac") || lower.contains("opus"))
                            && !lower.contains("avc1")
                            && !lower.contains("hvc1")
                            && !lower.contains("vp09")
                    })
                    .unwrap_or(false);
                variants.push(HlsVariant {
                    url: resolved,
                    bandwidth,
                    codecs,
                    is_audio_only,
                });
            }
        } else if let Some(dur) = pending_seg_duration.take() {
            if let Ok(resolved) = base_url.join(line) {
                segments.push(HlsSegment {
                    url: resolved,
                    duration_secs: dur,
                });
            }
        }
    }

    if !variants.is_empty() && segments.is_empty() {
        return Ok(HlsPlaylist::Master(variants));
    }

    let total_duration_secs = segments.iter().map(|s| s.duration_secs).sum();
    Ok(HlsPlaylist::Media(HlsMediaPlaylist {
        init_segment,
        segments,
        is_vod,
        target_duration_secs,
        total_duration_secs,
    }))
}

fn select_best_variant(variants: &[HlsVariant]) -> Option<&HlsVariant> {
    variants
        .iter()
        .max_by_key(|v| (v.is_audio_only, v.bandwidth))
}

/// If `data` is an MPEG-TS packet stream (188-byte packets starting with `0x47`),
/// extracts the audio PES elementary stream payload (ADTS AAC / MP3) so Symphonia
/// can demux it directly. Otherwise returns `data` unchanged.
fn maybe_strip_mpeg_ts(data: Vec<u8>) -> Vec<u8> {
    const TS_PKT: usize = 188;
    if data.len() < TS_PKT * 2 || data[0] != 0x47 || data[TS_PKT] != 0x47 {
        return data;
    }

    let mut audio_pid: Option<u16> = None;
    let mut out = Vec::with_capacity(data.len());

    for pkt in data.chunks_exact(TS_PKT) {
        if pkt[0] != 0x47 {
            continue;
        }
        let pusi = (pkt[1] & 0x40) != 0;
        let pid = (((pkt[1] & 0x1F) as u16) << 8) | (pkt[2] as u16);
        let afc = (pkt[3] >> 4) & 0x03;
        if afc == 0 || afc == 2 {
            continue;
        }
        let mut offset = 4usize;
        if afc == 3 {
            let af_len = pkt[4] as usize;
            offset = 5 + af_len;
        }
        if offset >= TS_PKT {
            continue;
        }
        let payload = &pkt[offset..];

        if pusi && payload.len() >= 9 && payload[0] == 0x00 && payload[1] == 0x00 && payload[2] == 0x01 {
            let stream_id = payload[3];
            // Audio PES stream IDs: 0xC0..=0xDF
            if (0xC0..=0xDF).contains(&stream_id) {
                audio_pid = Some(pid);
                let pes_hdr_len = payload[8] as usize;
                let es_start = 9 + pes_hdr_len;
                if es_start < payload.len() {
                    out.extend_from_slice(&payload[es_start..]);
                }
                continue;
            }
        }

        if audio_pid == Some(pid) && !pusi {
            out.extend_from_slice(payload);
        }
    }

    if out.is_empty() {
        data
    } else {
        out
    }
}

fn fetch_bytes_with_retries(
    rt: &'static tokio::runtime::Runtime,
    client: &reqwest::Client,
    url: &Url,
    diagnostics: &StreamDiagnosticsHandle,
) -> Result<Vec<u8>, String> {
    let mut last_err = String::new();
    for attempt in 0..MAX_SEGMENT_RETRIES {
        let client_c = client.clone();
        let url_c = url.clone();
        let res = rt.block_on(async move {
            let resp = client_c.get(url_c).send().await.map_err(|e| (None, e.to_string()))?;
            let status = resp.status();
            if !status.is_success() {
                return Err((Some(status.as_u16()), format!("HTTP {}", status)));
            }
            let bytes = resp.bytes().await.map_err(|e| (None, e.to_string()))?;
            Ok(bytes.to_vec())
        });

        match res {
            Ok(bytes) => {
                diagnostics.add_bytes_streamed(bytes.len() as u64);
                diagnostics.inc_chunks_completed();
                return Ok(bytes);
            }
            Err((Some(code @ (401 | 403 | 410)), msg)) => {
                diagnostics.mark_url_expired();
                diagnostics.record_runtime_error(format!("hls_seg={}", code));
                return Err(msg);
            }
            Err((_, msg)) => {
                last_err = msg;
                if attempt + 1 < MAX_SEGMENT_RETRIES {
                    std::thread::sleep(Duration::from_millis(250 * (1u64 << attempt)));
                }
            }
        }
    }
    diagnostics.record_runtime_error(format!("hls_seg_fail={}", last_err));
    Err(last_err)
}

struct PrefetchHandle {
    seg_index: usize,
    rx: crossbeam::channel::Receiver<Result<Vec<u8>, String>>,
}

pub struct HlsMediaSource {
    client: reqwest::Client,
    rt: &'static tokio::runtime::Runtime,
    playlist_url: Url,
    playlist: HlsMediaPlaylist,
    diagnostics: StreamDiagnosticsHandle,
    event_tx: Option<Sender<AudioEvent>>,
    generation: u64,
    /// Accumulated decoded byte stream for VOD seeking and seamless cross-segment reads.
    buffer: Vec<u8>,
    cursor: usize,
    next_segment_idx: usize,
    prefetch: Option<PrefetchHandle>,
    eof: bool,
    stopped: Arc<AtomicBool>,
    content_type_ext: Option<String>,
}

impl HlsMediaSource {
    pub fn open(
        client: reqwest::Client,
        playlist_url: Url,
        rt: &'static tokio::runtime::Runtime,
        diagnostics: StreamDiagnosticsHandle,
        event_tx: Option<Sender<AudioEvent>>,
        generation: u64,
    ) -> Result<(Self, Option<String>), String> {
        let mut current_url = playlist_url;
        let media_playlist = loop {
            let bytes = fetch_bytes_with_retries(rt, &client, &current_url, &diagnostics)?;
            let text = String::from_utf8(bytes)
                .map_err(|_| "HLS playlist is not valid UTF-8".to_string())?;
            match parse_hls_playlist(&text, &current_url)? {
                HlsPlaylist::Master(variants) => {
                    let best = select_best_variant(&variants)
                        .ok_or_else(|| "HLS master playlist has no playable variants".to_string())?;
                    current_url = best.url.clone();
                }
                HlsPlaylist::Media(pl) => break pl,
            }
        };

        if media_playlist.segments.is_empty() {
            return Err("HLS media playlist contains no segments".to_string());
        }

        let mut buffer = Vec::new();
        let mut inferred_ext: Option<String> = None;

        if let Some(ref init_url) = media_playlist.init_segment {
            let init_bytes = fetch_bytes_with_retries(rt, &client, init_url, &diagnostics)?;
            inferred_ext = Some("m4a".to_string());
            buffer.extend_from_slice(&init_bytes);
        }

        // Fetch segment 0 eagerly so Symphonia probe has immediate bytes and extension hint
        let seg0_url = media_playlist.segments[0].url.clone();
        let seg0_raw = fetch_bytes_with_retries(rt, &client, &seg0_url, &diagnostics)?;
        let was_ts = seg0_raw.len() >= 376 && seg0_raw[0] == 0x47 && seg0_raw[188] == 0x47;
        let seg0 = maybe_strip_mpeg_ts(seg0_raw);
        if inferred_ext.is_none() {
            inferred_ext = infer_segment_ext(&seg0_url, &seg0, was_ts);
        }
        buffer.extend_from_slice(&seg0);

        if let Some(ref tx) = event_tx {
            let ratio = if media_playlist.is_vod && !media_playlist.segments.is_empty() {
                (1.0 / media_playlist.segments.len() as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let _ = tx.try_send(AudioEvent::BufferProgress { generation, ratio });
        }

        let mut src = Self {
            client,
            rt,
            playlist_url: current_url,
            playlist: media_playlist,
            diagnostics,
            event_tx,
            generation,
            buffer,
            cursor: 0,
            next_segment_idx: 1,
            prefetch: None,
            eof: false,
            stopped: Arc::new(AtomicBool::new(false)),
            content_type_ext: inferred_ext.clone(),
        };
        src.start_prefetch();
        Ok((src, inferred_ext))
    }

    fn start_prefetch(&mut self) {
        if self.prefetch.is_some() || self.next_segment_idx >= self.playlist.segments.len() {
            return;
        }
        let seg_idx = self.next_segment_idx;
        let url = self.playlist.segments[seg_idx].url.clone();
        let client = self.client.clone();
        let diag = self.diagnostics.clone();
        let rt = self.rt;
        let (tx, rx) = crossbeam::channel::bounded(1);

        let _ = std::thread::Builder::new()
            .name("audion-hls-prefetch".to_string())
            .spawn(move || {
                let res = fetch_bytes_with_retries(rt, &client, &url, &diag)
                    .map(maybe_strip_mpeg_ts);
                let _ = tx.send(res);
            });

        self.prefetch = Some(PrefetchHandle {
            seg_index: seg_idx,
            rx,
        });
    }

    fn fetch_next_segment(&mut self) -> io::Result<bool> {
        if self.eof {
            return Ok(false);
        }

        if self.next_segment_idx >= self.playlist.segments.len() {
            if self.playlist.is_vod {
                self.eof = true;
                if let Some(ref tx) = self.event_tx {
                    let _ = tx.try_send(AudioEvent::BufferProgress {
                        generation: self.generation,
                        ratio: 1.0,
                    });
                }
                return Ok(false);
            }
            // Live HLS playlist: poll for newly appended segments
            let wait_ms = ((self.playlist.target_duration_secs * 500.0) as u64).clamp(500, 3000);
            std::thread::sleep(Duration::from_millis(wait_ms));
            if self.stopped.load(Ordering::Acquire) {
                self.eof = true;
                return Ok(false);
            }
            let text_bytes = fetch_bytes_with_retries(
                self.rt,
                &self.client,
                &self.playlist_url,
                &self.diagnostics,
            )
            .map_err(|e| io::Error::new(io::ErrorKind::BrokenPipe, e))?;
            let text = String::from_utf8_lossy(&text_bytes);
            if let Ok(HlsPlaylist::Media(updated)) = parse_hls_playlist(&text, &self.playlist_url) {
                for seg in updated.segments {
                    if !self.playlist.segments.iter().any(|s| s.url == seg.url) {
                        self.playlist.segments.push(seg);
                    }
                }
                if updated.is_vod {
                    self.playlist.is_vod = true;
                }
            }
            if self.next_segment_idx >= self.playlist.segments.len() {
                self.eof = true;
                return Ok(false);
            }
        }

        let seg_bytes = if let Some(pf) = self.prefetch.take() {
            if pf.seg_index == self.next_segment_idx {
                pf.rx
                    .recv()
                    .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "HLS prefetch cancelled"))?
                    .map_err(|e| io::Error::new(io::ErrorKind::BrokenPipe, e))?
            } else {
                let url = self.playlist.segments[self.next_segment_idx].url.clone();
                let raw = fetch_bytes_with_retries(self.rt, &self.client, &url, &self.diagnostics)
                    .map_err(|e| io::Error::new(io::ErrorKind::BrokenPipe, e))?;
                maybe_strip_mpeg_ts(raw)
            }
        } else {
            let url = self.playlist.segments[self.next_segment_idx].url.clone();
            let raw = fetch_bytes_with_retries(self.rt, &self.client, &url, &self.diagnostics)
                .map_err(|e| io::Error::new(io::ErrorKind::BrokenPipe, e))?;
            maybe_strip_mpeg_ts(raw)
        };

        self.next_segment_idx += 1;

        // Keep live HLS memory bounded when not VOD
        if !self.playlist.is_vod && self.cursor > 2 * 1024 * 1024 {
            self.buffer.drain(0..self.cursor);
            self.cursor = 0;
        }

        self.buffer.extend_from_slice(&seg_bytes);

        if let Some(ref tx) = self.event_tx {
            if self.playlist.is_vod && !self.playlist.segments.is_empty() {
                let ratio =
                    (self.next_segment_idx as f32 / self.playlist.segments.len() as f32).clamp(0.0, 1.0);
                let _ = tx.try_send(AudioEvent::BufferProgress {
                    generation: self.generation,
                    ratio,
                });
            }
        }

        self.start_prefetch();
        Ok(true)
    }

    pub fn content_type_ext(&self) -> Option<&str> {
        self.content_type_ext.as_deref()
    }
}

fn infer_segment_ext(url: &Url, bytes: &[u8], was_ts: bool) -> Option<String> {
    if bytes.len() >= 4 {
        if &bytes[0..4] == b"fLaC" {
            return Some("flac".to_string());
        }
        if bytes.len() >= 8 && &bytes[4..8] == b"ftyp" {
            return Some("m4a".to_string());
        }
        if bytes[0] == 0xFF && (bytes[1] & 0xF6) == 0xF0 {
            return Some("aac".to_string());
        }
        if (bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0) || &bytes[0..3] == b"ID3" {
            return Some("mp3".to_string());
        }
    }
    if was_ts {
        return Some("aac".to_string());
    }
    let path = url.path().to_ascii_lowercase();
    if path.ends_with(".m4s") || path.ends_with(".mp4") || path.ends_with(".m4a") {
        Some("m4a".to_string())
    } else if path.ends_with(".aac") {
        Some("aac".to_string())
    } else if path.ends_with(".mp3") {
        Some("mp3".to_string())
    } else if path.ends_with(".flac") {
        Some("flac".to_string())
    } else if path.ends_with(".wav") {
        Some("wav".to_string())
    } else {
        None
    }
}

impl Drop for HlsMediaSource {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

impl Read for HlsMediaSource {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        while self.cursor >= self.buffer.len() {
            if !self.fetch_next_segment()? {
                return Ok(0);
            }
        }
        let avail = self.buffer.len() - self.cursor;
        let n = out.len().min(avail);
        out[..n].copy_from_slice(&self.buffer[self.cursor..self.cursor + n]);
        self.cursor += n;
        Ok(n)
    }
}

impl Seek for HlsMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        if !self.playlist.is_vod {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Live HLS streams are not seekable",
            ));
        }

        let target: i64 = match pos {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::Current(delta) => self.cursor as i64 + delta,
            SeekFrom::End(delta) => {
                while !self.eof {
                    if !self.fetch_next_segment()? {
                        break;
                    }
                }
                self.buffer.len() as i64 + delta
            }
        };

        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Cannot seek before start of HLS stream",
            ));
        }
        let target = target as usize;
        while target > self.buffer.len() && !self.eof {
            if !self.fetch_next_segment()? {
                break;
            }
        }
        self.cursor = target.min(self.buffer.len());
        Ok(self.cursor as u64)
    }
}

impl MediaSource for HlsMediaSource {
    fn is_seekable(&self) -> bool {
        self.playlist.is_vod
    }

    fn byte_len(&self) -> Option<u64> {
        if self.playlist.is_vod && self.eof {
            Some(self.buffer.len() as u64)
        } else {
            None
        }
    }
}
