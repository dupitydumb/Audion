//! `.cue` sheet parser for virtual tracks on single-file FLAC/WAV/APE album images.
//!
//! Parses standard `FILE`, `TRACK NN AUDIO`, `TITLE`, `PERFORMER`, `REM GENRE`, and
//! `INDEX 01 MM:SS:FF` directives (where `FF` frames are 1/75 second), resolves the
//! referenced parent audio file relative to the `.cue` directory, and emits virtual
//! track paths (`<audio_path>#cue=<start_ms>-<end_ms>`) so `SymphoniaSource` seeks
//! to `start_ms` and stops cleanly at `end_ms` with gapless transitions.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone)]
pub struct CueTrack {
    pub track_number: u32,
    pub title: Option<String>,
    pub performer: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub audio_file: PathBuf,
    pub cue_file: PathBuf,
    pub start_ms: u64,
    pub end_ms: Option<u64>,
    pub virtual_path: String,
}

static CUE_TRACK_CACHE: OnceLock<Mutex<HashMap<String, CueTrack>>> = OnceLock::new();

fn cue_cache() -> &'static Mutex<HashMap<String, CueTrack>> {
    CUE_TRACK_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn cache_cue_track(track: CueTrack) {
    if let Ok(mut map) = cue_cache().lock() {
        map.insert(track.virtual_path.clone(), track);
    }
}

pub fn get_cached_cue_track(virtual_path: &str) -> Option<CueTrack> {
    cue_cache().lock().ok()?.get(virtual_path).cloned()
}

/// Converts a CUE `MM:SS:FF` timestamp (75 frames/sec) into milliseconds.
pub fn parse_cue_timestamp_ms(ts: &str) -> Option<u64> {
    let mut parts = ts.trim().split(':');
    let mm: u64 = parts.next()?.trim().parse().ok()?;
    let ss: u64 = parts.next()?.trim().parse().ok()?;
    let ff: u64 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() || ss >= 60 || ff >= 75 {
        return None;
    }
    Some((mm * 60 + ss) * 1000 + (ff * 1000) / 75)
}

/// Formats the canonical virtual track path `<audio_path>#cue=<start_ms>-<end_ms>`.
pub fn format_cue_virtual_path(audio_file: &Path, start_ms: u64, end_ms: Option<u64>) -> String {
    let base = audio_file.to_string_lossy();
    match end_ms {
        Some(end) => format!("{}#cue={}-{}", base, start_ms, end),
        None => format!("{}#cue={}-", base, start_ms),
    }
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn parse_file_directive(rest: &str) -> Option<String> {
    let trimmed = rest.trim();
    if let Some(after_quote) = trimmed.strip_prefix('"') {
        let end = after_quote.find('"')?;
        Some(after_quote[..end].to_string())
    } else {
        trimmed.split_whitespace().next().map(|s| s.to_string())
    }
}

/// Parses `.cue` sheet content given the directory containing the `.cue` file.
pub fn parse_cue_str(content: &str, cue_path: &Path) -> Vec<CueTrack> {
    let cue_dir = cue_path.parent().unwrap_or_else(|| Path::new("."));

    let mut disc_title: Option<String> = None;
    let mut disc_performer: Option<String> = None;
    let mut disc_genre: Option<String> = None;
    let mut current_file: Option<PathBuf> = None;

    struct RawTrack {
        track_number: u32,
        title: Option<String>,
        performer: Option<String>,
        audio_file: PathBuf,
        start_ms: Option<u64>,
    }

    let mut raw_tracks: Vec<RawTrack> = Vec::new();
    let mut active: Option<RawTrack> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() {
            continue;
        }
        let upper = line.to_ascii_uppercase();

        if upper.starts_with("REM GENRE ") {
            let val = unquote(&line["REM GENRE ".len()..]);
            if !val.is_empty() {
                disc_genre = Some(val);
            }
        } else if upper.starts_with("FILE ") {
            if let Some(t) = active.take() {
                raw_tracks.push(t);
            }
            if let Some(filename) = parse_file_directive(&line["FILE ".len()..]) {
                let candidate = cue_dir.join(&filename);
                current_file = Some(candidate);
            }
        } else if upper.starts_with("TRACK ") {
            if let Some(t) = active.take() {
                raw_tracks.push(t);
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3 && parts[2].eq_ignore_ascii_case("AUDIO") {
                if let (Ok(num), Some(file)) = (parts[1].parse::<u32>(), &current_file) {
                    active = Some(RawTrack {
                        track_number: num,
                        title: None,
                        performer: None,
                        audio_file: file.clone(),
                        start_ms: None,
                    });
                }
            }
        } else if upper.starts_with("TITLE ") {
            let val = unquote(&line["TITLE ".len()..]);
            if let Some(ref mut t) = active {
                t.title = Some(val);
            } else {
                disc_title = Some(val);
            }
        } else if upper.starts_with("PERFORMER ") {
            let val = unquote(&line["PERFORMER ".len()..]);
            if let Some(ref mut t) = active {
                t.performer = Some(val);
            } else {
                disc_performer = Some(val);
            }
        } else if upper.starts_with("INDEX 01 ") {
            if let Some(ref mut t) = active {
                let ts = line["INDEX 01 ".len()..].trim();
                if let Some(ms) = parse_cue_timestamp_ms(ts) {
                    t.start_ms = Some(ms);
                }
            }
        }
    }

    if let Some(t) = active.take() {
        raw_tracks.push(t);
    }

    let valid: Vec<RawTrack> = raw_tracks
        .into_iter()
        .filter(|t| t.start_ms.is_some())
        .collect();

    let mut result = Vec::with_capacity(valid.len());
    for i in 0..valid.len() {
        let cur = &valid[i];
        let start_ms = cur.start_ms.unwrap();
        let end_ms = valid.get(i + 1).and_then(|next| {
            if next.audio_file == cur.audio_file {
                next.start_ms
            } else {
                None
            }
        });
        let virtual_path = format_cue_virtual_path(&cur.audio_file, start_ms, end_ms);
        result.push(CueTrack {
            track_number: cur.track_number,
            title: cur.title.clone(),
            performer: cur.performer.clone().or_else(|| disc_performer.clone()),
            album: disc_title.clone(),
            album_artist: disc_performer.clone(),
            genre: disc_genre.clone(),
            audio_file: cur.audio_file.clone(),
            cue_file: cue_path.to_path_buf(),
            start_ms,
            end_ms,
            virtual_path,
        });
    }

    result
}

/// Reads and parses a `.cue` file from disk, keeping only tracks whose referenced
/// audio file exists on disk.
pub fn parse_cue_file(cue_path: &Path) -> Result<Vec<CueTrack>, String> {
    let raw_bytes =
        std::fs::read(cue_path).map_err(|e| format!("Failed to read {:?}: {}", cue_path, e))?;
    let content = String::from_utf8_lossy(&raw_bytes);
    let tracks: Vec<CueTrack> = parse_cue_str(&content, cue_path)
        .into_iter()
        .filter(|t| t.audio_file.exists())
        .collect();
    Ok(tracks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cue_timestamps_with_75_fps_frames() {
        assert_eq!(parse_cue_timestamp_ms("00:00:00"), Some(0));
        assert_eq!(parse_cue_timestamp_ms("01:02:00"), Some(62_000));
        assert_eq!(parse_cue_timestamp_ms("00:01:37"), Some(1_000 + (37 * 1000) / 75));
        assert_eq!(parse_cue_timestamp_ms("00:01:75"), None);
    }

    #[test]
    fn parses_multi_track_cue_sheet_into_virtual_ranges() {
        let cue = r#"
REM GENRE Electronic
PERFORMER "Daft Punk"
TITLE "Discovery"
FILE "discovery.flac" WAVE
  TRACK 01 AUDIO
    TITLE "One More Time"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Aerodynamic"
    PERFORMER "Daft Punk"
    INDEX 01 05:20:30
  TRACK 03 AUDIO
    TITLE "Digital Love"
    INDEX 01 08:47:60
"#;
        let tracks = parse_cue_str(cue, Path::new("/music/Discovery/album.cue"));
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[0].track_number, 1);
        assert_eq!(tracks[0].title.as_deref(), Some("One More Time"));
        assert_eq!(tracks[0].album.as_deref(), Some("Discovery"));
        assert_eq!(tracks[0].performer.as_deref(), Some("Daft Punk"));
        assert_eq!(tracks[0].start_ms, 0);
        assert_eq!(tracks[0].end_ms, Some(320_400));

        assert_eq!(tracks[1].track_number, 2);
        assert_eq!(tracks[1].start_ms, 320_400);
        assert_eq!(tracks[1].end_ms, Some(527_800));

        assert_eq!(tracks[2].track_number, 3);
        assert_eq!(tracks[2].start_ms, 527_800);
        assert_eq!(tracks[2].end_ms, None);
        assert!(tracks[0].virtual_path.ends_with("discovery.flac#cue=0-320400"));
        assert!(tracks[2].virtual_path.ends_with("discovery.flac#cue=527800-"));
    }
}
