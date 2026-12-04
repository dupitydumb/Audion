//! Unified MediaSource opener for local files and progressive HTTP(S) streams.
//!
//! Uses `stream-download` (`reqwest-rustls` + `TempStorageProvider`) so `rodio` /
//! `SymphoniaSource` / `OpusSource` can read and seek remote HTTP/HTTPS URLs
//! (YouTube progressive streams, Subsonic, Audion Server) through the exact same
//! native Rust audio pipeline and DSP chain as local files.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crossbeam::channel::Sender;
use stream_download::http::HttpStream;
use stream_download::http::reqwest::Client as StreamReqwestClient;
use stream_download::source::SourceStream;
use stream_download::storage::temp::TempStorageProvider;
use stream_download::{Settings, StreamDownload, StreamPhase};
use symphonia::core::io::MediaSource;

use super::mod_types::AudioEvent;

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
        _ => Some("Mozilla/5.0 (Android 12; VR) AppleWebKit/537.36"),
    }
}

pub struct HttpMediaSource {
    reader: Option<StreamDownload<TempStorageProvider>>,
    byte_len: Option<u64>,
    download_complete: Arc<AtomicBool>,
    cache_target: Option<CachePersistTarget>,
}

impl Read for HttpMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.reader.as_mut() {
            Some(r) => r.read(buf),
            None => Ok(0),
        }
    }
}

impl Seek for HttpMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        match self.reader.as_mut() {
            Some(r) => r.seek(pos),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "Stream reader closed",
            )),
        }
    }
}

impl MediaSource for HttpMediaSource {
    fn is_seekable(&self) -> bool {
        self.byte_len.is_some()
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

pub fn open_media_source_with_progress(
    path_or_url: &str,
    event_tx: Option<Sender<AudioEvent>>,
) -> Result<Box<dyn MediaSource>, String> {
    if !is_http_url(path_or_url) {
        let file = File::open(path_or_url)
            .map_err(|e| format!("Failed to open {}: {}", path_or_url, e))?;
        if let Some(ref tx) = event_tx {
            let _ = tx.try_send(AudioEvent::BufferProgress { ratio: 1.0 });
        }
        return Ok(Box::new(file));
    }

    let parsed: reqwest::Url = path_or_url
        .parse()
        .map_err(|e| format!("Invalid stream URL '{}': {}", path_or_url, e))?;
    let rt = stream_runtime()?;

    if let Some(ref tx) = event_tx {
        let _ = tx.try_send(AudioEvent::BufferProgress { ratio: 0.0 });
    }

    let download_complete = Arc::new(AtomicBool::new(false));
    let complete_flag = Arc::clone(&download_complete);
    let progress_tx = event_tx.clone();
    let mut last_reported: f32 = -1.0;
    let settings = Settings::default().on_progress(
        move |stream: &HttpStream<StreamReqwestClient>, state, _| {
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
                let _ = tx.try_send(AudioEvent::BufferProgress { ratio });
            }
        },
    );

    let ua = infer_stream_user_agent(&parsed);
    let mut reader = rt
        .block_on(async move {
            if let Some(user_agent) = ua {
                let client = StreamReqwestClient::builder()
                    .user_agent(user_agent)
                    .build()
                    .map_err(|e| format!("Failed to build HTTP client: {}", e))?;
                let stream = HttpStream::new(client, parsed)
                    .await
                    .map_err(|e| format!("Failed to open HTTP stream: {}", e))?;
                StreamDownload::from_stream(stream, TempStorageProvider::new(), settings)
                    .await
                    .map_err(|e| format!("Failed to start stream download: {}", e))
            } else {
                StreamDownload::new_http(parsed, TempStorageProvider::new(), settings)
                    .await
                    .map_err(|e| format!("Failed to open HTTP stream: {}", e))
            }
        })
        .map_err(|e| format!("Failed to open HTTP stream '{}': {}", path_or_url, e))?;

    let byte_len = reader.seek(SeekFrom::End(0)).ok();
    let _ = reader.seek(SeekFrom::Start(0));
    let cache_target = take_cache_target(path_or_url);

    Ok(Box::new(HttpMediaSource {
        reader: Some(reader),
        byte_len,
        download_complete,
        cache_target,
    }))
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
}
