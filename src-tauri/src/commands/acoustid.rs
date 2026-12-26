//! AcoustID audio fingerprinting & track identification commands.
//!
//! Decodes up to 120 seconds of any local audio file via Audion's native
//! Symphonia/Opus decoders, computes a Chromaprint fingerprint in pure Rust
//! (`rusty-chromaprint`), queries the AcoustID v2 lookup API to resolve the
//! canonical MusicBrainz Recording ID, and merges full canonical tags from
//! MusicBrainz plus optional secondary enrichers (Deezer, iTunes, Discogs).

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use rodio::Source;
use rusty_chromaprint::{Configuration, FingerprintCompressor, Fingerprinter};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::audio::opus::OpusSource;
use crate::audio::symphonia::SymphoniaSource;

use super::enricher::{EnrichedField, MultiProviderEnrichment};

const ACOUSTID_API_URL: &str = "https://api.acoustid.org/v2/lookup";
const ACOUSTID_USER_AGENT: &str = "Audion/1.6.5 (https://audionplayer.com)";
/// Standard Chromaprint / `fpcalc` analysis window (120 seconds).
const MAX_FINGERPRINT_SECONDS: usize = 120;
/// AcoustID policy allows up to 3 requests/second (~350ms spacing with margin).
const ACOUSTID_MIN_INTERVAL: Duration = Duration::from_millis(360);

static ACOUSTID_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
static ACOUSTID_RATE_LIMITER: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

fn http_client() -> Result<&'static reqwest::Client, String> {
    if let Some(c) = ACOUSTID_CLIENT.get() {
        return Ok(c);
    }
    let client = reqwest::Client::builder()
        .user_agent(ACOUSTID_USER_AGENT)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(18))
        .build()
        .map_err(|e| format!("AcoustID HTTP client error: {}", e))?;
    Ok(ACOUSTID_CLIENT.get_or_init(|| client))
}

async fn wait_for_rate_limit() {
    let lock = ACOUSTID_RATE_LIMITER.get_or_init(|| Mutex::new(None));
    let mut last = lock.lock().await;
    if let Some(prev) = *last {
        let elapsed = prev.elapsed();
        if elapsed < ACOUSTID_MIN_INTERVAL {
            tokio::time::sleep(ACOUSTID_MIN_INTERVAL - elapsed).await;
        }
    }
    *last = Some(Instant::now());
}

/// Locally computed Chromaprint fingerprint + duration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioFingerprint {
    /// Compressed, URL-safe base64 Chromaprint fingerprint string.
    pub fingerprint: String,
    /// Track duration in whole seconds (used by AcoustID lookup).
    pub duration_secs: u32,
}

/// Full result of fingerprinting + AcoustID + MusicBrainz/multi-provider enrichment.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AcoustIdIdentifyResult {
    pub found: bool,
    /// AcoustID match confidence score in `[0.0, 1.0]`.
    pub score: f64,
    /// Matched AcoustID UUID.
    pub acoustid: Option<String>,
    /// Computed Chromaprint fingerprint string.
    pub fingerprint: String,
    /// Duration in seconds sent to AcoustID.
    pub duration_secs: u32,
    /// Canonical MusicBrainz Recording ID resolved from AcoustID.
    pub mb_recording_id: Option<String>,
    /// Candidate MusicBrainz Release IDs from AcoustID (used for folder/album clustering).
    pub candidate_release_ids: Vec<String>,
    /// Merged canonical metadata fields + cover art ready for preview/apply.
    pub enrichment: MultiProviderEnrichment,
}

// ── Raw AcoustID v2 JSON shapes ───────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct AcoustIdResponse {
    status: String,
    error: Option<AcoustIdError>,
    results: Option<Vec<AcoustIdResultItem>>,
}

#[derive(Debug, Deserialize)]
struct AcoustIdError {
    message: Option<String>,
    code: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct AcoustIdResultItem {
    id: String,
    score: f64,
    recordings: Option<Vec<AcoustIdRecording>>,
}

#[derive(Debug, Deserialize)]
struct AcoustIdRecording {
    id: String,
    title: Option<String>,
    artists: Option<Vec<AcoustIdArtist>>,
    releasegroups: Option<Vec<AcoustIdReleaseGroup>>,
}

#[derive(Debug, Deserialize)]
struct AcoustIdArtist {
    name: String,
    joinphrase: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AcoustIdReleaseGroup {
    title: Option<String>,
    #[serde(rename = "type")]
    rg_type: Option<String>,
    releases: Option<Vec<AcoustIdRelease>>,
}

#[derive(Debug, Deserialize)]
struct AcoustIdRelease {
    id: String,
}

#[derive(Debug, Clone)]
struct ParsedAcoustIdMatch {
    acoustid: String,
    score: f64,
    mb_recording_id: String,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    candidate_release_ids: Vec<String>,
}

#[inline]
fn f32_to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

fn fingerprint_source<S: Source<Item = f32>>(src: &mut S) -> Result<AudioFingerprint, String> {
    let sr = src.sample_rate().get();
    let ch = src.channels().get() as u32;
    if sr == 0 || ch == 0 {
        return Err("Invalid audio stream parameters (sample rate or channels is 0)".to_string());
    }

    let known_total_secs = src
        .total_duration()
        .map(|d| d.as_secs().min(u32::MAX as u64) as u32)
        .filter(|&s| s > 0);

    let config = Configuration::default();
    let mut fingerprinter = Fingerprinter::new(&config);
    fingerprinter
        .start(sr, ch)
        .map_err(|e| format!("Chromaprint init failed: {:?}", e))?;

    let max_samples = (sr as usize)
        .saturating_mul(ch as usize)
        .saturating_mul(MAX_FINGERPRINT_SECONDS);

    let mut chunk: Vec<i16> = Vec::with_capacity(4096);
    let mut decoded_samples: usize = 0;

    for sample in src.by_ref() {
        chunk.push(f32_to_i16(sample));
        decoded_samples += 1;
        if chunk.len() >= 4096 {
            fingerprinter.consume(&chunk);
            chunk.clear();
        }
        if decoded_samples >= max_samples {
            break;
        }
    }
    if !chunk.is_empty() {
        fingerprinter.consume(&chunk);
    }

    fingerprinter.finish();
    let raw = fingerprinter.fingerprint();
    if raw.is_empty() {
        return Err("Audio file is too short or silent to generate a fingerprint".to_string());
    }

    let compressed = FingerprintCompressor::from(&config).compress(raw);
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&compressed);

    let decoded_secs = (decoded_samples / (sr as usize * ch as usize)).max(1) as u32;
    let duration_secs = known_total_secs.unwrap_or(decoded_secs);

    Ok(AudioFingerprint {
        fingerprint: encoded,
        duration_secs,
    })
}

/// Decode a local audio file via Audion's native Symphonia/Opus decoders and
/// compute its Chromaprint fingerprint (first 120 seconds).
fn is_cue_virtual_path(path: &str) -> bool {
    path.contains("#cue=")
}

fn has_parent_traversal(path: &Path) -> bool {
    path.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
}

pub fn compute_audio_fingerprint(path: &str) -> Result<AudioFingerprint, String> {
    if is_cue_virtual_path(path) {
        return Err("Audio fingerprinting is not supported for CUE sheet virtual tracks".to_string());
    }
    if !Path::new(path).exists() {
        return Err(format!("Audio file not found: {}", path));
    }

    let volume = Arc::new(AtomicU32::new(1.0f32.to_bits()));
    let rg_disabled = Arc::new(AtomicBool::new(false));
    let skip_silence_disabled = Arc::new(AtomicBool::new(false));
    let (event_tx, _event_rx) = crossbeam::channel::bounded(4);
    let (_seek_tx, seek_rx) = crossbeam::channel::bounded(1);
    let (_repeat_tx, repeat_one_rx) = crossbeam::channel::bounded(1);
    let stereo = std::num::NonZero::new(2).unwrap();

    let is_opus = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("opus"));

    if is_opus {
        let (_seek_tx2, seek_rx2) = crossbeam::channel::bounded(1);
        let (_repeat_tx2, repeat_one_rx2) = crossbeam::channel::bounded(1);
        if let Ok(mut src) = OpusSource::open(
            path,
            None,
            seek_rx2,
            repeat_one_rx2,
            event_tx.clone(),
            0,
            Arc::clone(&volume),
            Arc::clone(&rg_disabled),
            stereo,
        ) {
            return fingerprint_source(&mut src);
        }
    }

    let mut src = SymphoniaSource::open(
        path,
        None,
        seek_rx,
        repeat_one_rx,
        event_tx,
        0,
        volume,
        rg_disabled,
        skip_silence_disabled,
        stereo,
    )
    .map_err(|e| format!("Failed to decode '{}' for fingerprinting: {}", path, e))?;

    fingerprint_source(&mut src)
}

fn format_acoustid_artists(artists: Option<&Vec<AcoustIdArtist>>) -> Option<String> {
    let list = artists?;
    if list.is_empty() {
        return None;
    }
    let mut out = String::new();
    for (idx, a) in list.iter().enumerate() {
        out.push_str(&a.name);
        if let Some(ref jp) = a.joinphrase {
            out.push_str(jp);
        } else if idx + 1 < list.len() {
            out.push_str(", ");
        }
    }
    let trimmed = out.trim().to_string();
    if trimmed.is_empty() { None } else { Some(trimmed) }
}

fn select_best_acoustid_match(
    resp: &AcoustIdResponse,
    preferred_release_id: Option<&str>,
) -> Option<ParsedAcoustIdMatch> {
    let results = resp.results.as_ref()?;
    let mut best_result: Option<(&AcoustIdResultItem, &AcoustIdRecording, i32)> = None;

    for item in results {
        let Some(recordings) = item.recordings.as_ref() else {
            continue;
        };
        for rec in recordings {
            let mut rank: i32 = (item.score * 1000.0) as i32;
            if rec.title.as_deref().is_some_and(|t| !t.trim().is_empty()) {
                rank += 100;
            }
            if rec.artists.as_ref().is_some_and(|a| !a.is_empty()) {
                rank += 80;
            }
            if let Some(rgs) = rec.releasegroups.as_ref() {
                if !rgs.is_empty() {
                    rank += 40;
                }
                if rgs
                    .iter()
                    .any(|rg| rg.rg_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("Album")))
                {
                    rank += 25;
                }
                if let Some(pref_rel) = preferred_release_id {
                    let has_pref = rgs.iter().any(|rg| {
                        rg.releases
                            .as_ref()
                            .is_some_and(|rels| rels.iter().any(|r| r.id == pref_rel))
                    });
                    if has_pref {
                        rank += 500;
                    }
                }
            }

            if best_result.map_or(true, |(_, _, cur_rank)| rank > cur_rank) {
                best_result = Some((item, rec, rank));
            }
        }
    }

    let (item, rec, _) = best_result?;

    let mut candidate_release_ids = Vec::new();
    let mut preferred_album: Option<String> = None;

    if let Some(rgs) = rec.releasegroups.as_ref() {
        for rg in rgs {
            if preferred_album.is_none()
                && rg.rg_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("Album"))
            {
                preferred_album = rg.title.clone();
            }
            if let Some(rels) = rg.releases.as_ref() {
                for r in rels {
                    if !candidate_release_ids.contains(&r.id) {
                        candidate_release_ids.push(r.id.clone());
                    }
                }
            }
        }
        if preferred_album.is_none() {
            preferred_album = rgs.iter().find_map(|rg| rg.title.clone());
        }
    }

    Some(ParsedAcoustIdMatch {
        acoustid: item.id.clone(),
        score: item.score,
        mb_recording_id: rec.id.clone(),
        title: rec.title.clone(),
        artist: format_acoustid_artists(rec.artists.as_ref()),
        album: preferred_album,
        candidate_release_ids,
    })
}

async fn lookup_acoustid_api(
    api_key: &str,
    duration_secs: u32,
    fingerprint: &str,
    preferred_release_id: Option<&str>,
) -> Result<Option<ParsedAcoustIdMatch>, String> {
    wait_for_rate_limit().await;

    let client = http_client()?;
    let duration_str = duration_secs.to_string();
    let resp = client
        .post(ACOUSTID_API_URL)
        .form(&[
            ("client", api_key),
            ("duration", duration_str.as_str()),
            ("fingerprint", fingerprint),
            ("meta", "recordings releasegroups releases"),
        ])
        .send()
        .await
        .map_err(|e| format!("AcoustID network error: {}", e))?;

    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| format!("Failed to read AcoustID response: {}", e))?;

    let parsed: AcoustIdResponse = serde_json::from_str(&body)
        .map_err(|e| format!("Invalid AcoustID JSON (HTTP {}): {}", status.as_u16(), e))?;

    if parsed.status != "ok" {
        let err_msg = parsed
            .error
            .and_then(|e| {
                let code_part = e.code.map(|c| format!(" (code {})", c)).unwrap_or_default();
                e.message.map(|m| format!("{}{}", m, code_part))
            })
            .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
        return Err(format!("AcoustID error: {}", err_msg));
    }

    Ok(select_best_acoustid_match(&parsed, preferred_release_id))
}

/// Fingerprint a local audio file with Chromaprint, identify it via AcoustID,
/// resolve full canonical metadata from MusicBrainz by Recording MBID, and
/// optionally merge secondary enrichers (Deezer, iTunes, Discogs).
///
/// Works even on completely untagged / nameless audio files.
#[tauri::command]
pub async fn fingerprint_and_identify_track(
    path: String,
    api_key: String,
    duration_secs: Option<u32>,
    preferred_release_id: Option<String>,
    enabled_providers: Option<Vec<String>>,
) -> Result<AcoustIdIdentifyResult, String> {
    let key = api_key.trim().to_string();
    if key.is_empty() {
        return Err("AcoustID API key is required. Add a free key in Settings → Storage & Metadata.".to_string());
    }

    let path_clone = path.clone();
    let fp = tokio::task::spawn_blocking(move || compute_audio_fingerprint(&path_clone))
        .await
        .map_err(|e| format!("Fingerprint task failed: {}", e))??;

    let effective_duration = duration_secs.filter(|&d| d > 0).unwrap_or(fp.duration_secs);

    let Some(matched) = lookup_acoustid_api(
        &key,
        effective_duration,
        &fp.fingerprint,
        preferred_release_id.as_deref(),
    )
    .await?
    else {
        return Ok(AcoustIdIdentifyResult {
            found: false,
            score: 0.0,
            acoustid: None,
            fingerprint: fp.fingerprint,
            duration_secs: effective_duration,
            mb_recording_id: None,
            candidate_release_ids: Vec::new(),
            enrichment: MultiProviderEnrichment::default(),
        });
    };

    // Fetch canonical MusicBrainz recording + release details using the exact MBID from AcoustID
    let mb_enrichment = super::musicbrainz::lookup_recording_by_mbid(
        matched.mb_recording_id.clone(),
        matched.album.clone(),
        preferred_release_id.clone(),
    )
    .await
    .ok();

    let resolved_artist = mb_enrichment
        .as_ref()
        .and_then(|m| m.artist.clone())
        .or_else(|| matched.artist.clone())
        .unwrap_or_default();
    let resolved_title = mb_enrichment
        .as_ref()
        .and_then(|m| m.title.clone())
        .or_else(|| matched.title.clone())
        .unwrap_or_default();
    let resolved_album = mb_enrichment
        .as_ref()
        .and_then(|m| m.album.clone())
        .or_else(|| matched.album.clone());

    let mut enrichment = super::enricher::enrich_with_mb_result(
        mb_enrichment,
        &resolved_artist,
        &resolved_title,
        resolved_album.as_deref(),
        enabled_providers.as_deref(),
    )
    .await;

    // Ensure core fields from AcoustID are present even if MusicBrainz detail call failed
    if !enrichment.fields.contains_key("title") {
        if let Some(ref t) = matched.title {
            enrichment.fields.insert(
                "title".to_string(),
                EnrichedField {
                    value: t.clone(),
                    source: "AcoustID".to_string(),
                },
            );
        }
    }
    if !enrichment.fields.contains_key("artist") {
        if let Some(ref a) = matched.artist {
            enrichment.fields.insert(
                "artist".to_string(),
                EnrichedField {
                    value: a.clone(),
                    source: "AcoustID".to_string(),
                },
            );
        }
    }
    if !enrichment.fields.contains_key("album") {
        if let Some(ref alb) = matched.album {
            enrichment.fields.insert(
                "album".to_string(),
                EnrichedField {
                    value: alb.clone(),
                    source: "AcoustID".to_string(),
                },
            );
        }
    }
    if !enrichment.fields.contains_key("MusicBrainzRecordingId") {
        enrichment.fields.insert(
            "MusicBrainzRecordingId".to_string(),
            EnrichedField {
                value: matched.mb_recording_id.clone(),
                source: "AcoustID".to_string(),
            },
        );
    }

    enrichment.fields.insert(
        "AcoustId".to_string(),
        EnrichedField {
            value: matched.acoustid.clone(),
            source: "AcoustID".to_string(),
        },
    );
    enrichment.fields.insert(
        "AcoustIdFingerprint".to_string(),
        EnrichedField {
            value: fp.fingerprint.clone(),
            source: "AcoustID".to_string(),
        },
    );
    if !enrichment.providers_matched.iter().any(|p| p == "AcoustID") {
        enrichment.providers_matched.insert(0, "AcoustID".to_string());
    }
    enrichment.found = !enrichment.fields.is_empty();

    Ok(AcoustIdIdentifyResult {
        found: true,
        score: matched.score,
        acoustid: Some(matched.acoustid),
        fingerprint: fp.fingerprint,
        duration_secs: effective_duration,
        mb_recording_id: Some(matched.mb_recording_id),
        candidate_release_ids: matched.candidate_release_ids,
        enrichment,
    })
}

/// Result of organizing a single local track file on disk.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizeFileResult {
    pub moved: bool,
    pub sidecars_moved: Vec<String>,
    pub pruned_dirs: usize,
}

fn move_file_with_fallback(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create target folder '{}': {}", parent.display(), e))?;
    }
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(rename_err) => {
            // Cross-device/volume fallback: copy then remove original
            std::fs::copy(src, dst).map_err(|copy_err| {
                format!(
                    "Failed to move '{}' to '{}' (rename: {}; copy: {})",
                    src.display(),
                    dst.display(),
                    rename_err,
                    copy_err
                )
            })?;
            std::fs::remove_file(src).map_err(|rm_err| {
                format!(
                    "Copied '{}' to '{}' but failed to remove original: {}",
                    src.display(),
                    dst.display(),
                    rm_err
                )
            })?;
            Ok(())
        }
    }
}

fn prune_empty_ancestors(start_dir: &Path, root_dir: &Path) -> usize {
    let Ok(canon_root) = std::fs::canonicalize(root_dir) else {
        return 0;
    };
    let mut current = start_dir.to_path_buf();
    let mut pruned = 0usize;

    loop {
        let Ok(canon_cur) = std::fs::canonicalize(&current) else {
            break;
        };
        if canon_cur == canon_root || !canon_cur.starts_with(&canon_root) {
            break;
        }
        let is_empty = std::fs::read_dir(&canon_cur)
            .map(|mut rd| rd.next().is_none())
            .unwrap_or(false);
        if !is_empty {
            break;
        }
        if std::fs::remove_dir(&canon_cur).is_err() {
            break;
        }
        pruned += 1;
        match current.parent() {
            Some(parent) => current = parent.to_path_buf(),
            None => break,
        }
    }

    pruned
}

/// Safely move a local audio track to its organized path, optionally moving matching
/// `.lrc` / `.txt` lyrics sidecars and pruning empty source folders inside `root_dir`.
#[tauri::command]
pub async fn organize_track_file(
    state: tauri::State<'_, crate::db::Database>,
    old_path: String,
    new_path: String,
    root_dir: String,
    move_sidecars: bool,
    prune_empty_dirs: bool,
) -> Result<OrganizeFileResult, String> {
    if is_cue_virtual_path(&old_path) || is_cue_virtual_path(&new_path) {
        return Err("Auto-organizer cannot move CUE sheet virtual tracks".to_string());
    }
    if has_parent_traversal(Path::new(&old_path))
        || has_parent_traversal(Path::new(&new_path))
        || has_parent_traversal(Path::new(&root_dir))
    {
        return Err("Path traversal ('..') is not allowed when organizing files".to_string());
    }

    let folders = {
        let conn = state.conn.lock().map_err(|e| e.to_string())?;
        crate::db::queries::get_music_folders(&conn).unwrap_or_default()
    };
    if !folders.is_empty() {
        if !folders
            .iter()
            .any(|f| super::library::path_is_within(&old_path, f))
        {
            return Err("Source file is outside configured Audion music folders".to_string());
        }
        if !folders
            .iter()
            .any(|f| super::library::path_is_within(&new_path, f))
        {
            return Err(
                "Target folder is outside your configured Audion music folders (moving there would remove tracks on rescan)"
                    .to_string(),
            );
        }
    }

    tokio::task::spawn_blocking(move || {
        let src = Path::new(&old_path);
        let dst = Path::new(&new_path);

        if !src.exists() {
            return Err(format!("Source file not found: {}", old_path));
        }
        if src == dst {
            return Ok(OrganizeFileResult {
                moved: false,
                sidecars_moved: Vec::new(),
                pruned_dirs: 0,
            });
        }
        if dst.exists() {
            let same_file = std::fs::canonicalize(src)
                .ok()
                .zip(std::fs::canonicalize(dst).ok())
                .is_some_and(|(a, b)| a == b);
            if !same_file {
                return Err(format!(
                    "Target file already exists (collision prevented): {}",
                    new_path
                ));
            }
        }

        move_file_with_fallback(src, dst)?;

        let mut sidecars_moved = Vec::new();
        if move_sidecars {
            for ext in ["lrc", "txt"] {
                let sidecar_src = src.with_extension(ext);
                if sidecar_src.exists() && sidecar_src.is_file() {
                    let sidecar_dst = dst.with_extension(ext);
                    if !sidecar_dst.exists() && move_file_with_fallback(&sidecar_src, &sidecar_dst).is_ok() {
                        sidecars_moved.push(sidecar_dst.to_string_lossy().to_string());
                    }
                }
            }
        }

        let pruned_dirs = if prune_empty_dirs {
            src.parent()
                .map(|p| prune_empty_ancestors(p, Path::new(&root_dir)))
                .unwrap_or(0)
        } else {
            0
        };

        Ok(OrganizeFileResult {
            moved: true,
            sidecars_moved,
            pruned_dirs,
        })
    })
    .await
    .map_err(|e| format!("Organize file task failed: {}", e))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_f32_to_i16_clamps_properly() {
        assert_eq!(f32_to_i16(0.0), 0);
        assert_eq!(f32_to_i16(1.0), 32767);
        assert_eq!(f32_to_i16(-1.0), -32767);
        assert_eq!(f32_to_i16(2.5), 32767);
        assert_eq!(f32_to_i16(-2.5), -32767);
    }

    #[test]
    fn test_select_best_acoustid_match_prefers_preferred_release() {
        let json = r#"{
            "status": "ok",
            "results": [
                {
                    "id": "aid-1",
                    "score": 0.96,
                    "recordings": [
                        {
                            "id": "mb-rec-single",
                            "title": "Around the World",
                            "artists": [{ "name": "Daft Punk" }],
                            "releasegroups": [
                                {
                                    "title": "Around the World",
                                    "type": "Single",
                                    "releases": [{ "id": "rel-single" }]
                                }
                            ]
                        },
                        {
                            "id": "mb-rec-album",
                            "title": "Around the World",
                            "artists": [{ "name": "Daft Punk" }],
                            "releasegroups": [
                                {
                                    "title": "Homework",
                                    "type": "Album",
                                    "releases": [{ "id": "rel-homework" }]
                                }
                            ]
                        }
                    ]
                }
            ]
        }"#;
        let parsed: AcoustIdResponse = serde_json::from_str(json).unwrap();
        let best = select_best_acoustid_match(&parsed, None).unwrap();
        assert_eq!(best.mb_recording_id, "mb-rec-album");
        assert_eq!(best.album.as_deref(), Some("Homework"));

        let pref = select_best_acoustid_match(&parsed, Some("rel-single")).unwrap();
        assert_eq!(pref.mb_recording_id, "mb-rec-single");
        assert_eq!(pref.candidate_release_ids, vec!["rel-single"]);
    }
}
