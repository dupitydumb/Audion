use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use rayon::prelude::*;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use crate::audio::analysis::{
    analyze_track_audio, analyze_track_audio_fast, blob_to_vector, compute_seed_distances,
    distance_to_similarity, generate_radio_sequence, is_audio_analysis_available,
    kmeans_plus_plus_clusters, label_sonic_cluster, project_scalars, vector_to_blob,
    ExtractedAudioFeatures, RadioCandidate, RadioMode, FAILED_FEATURES_VERSION, FEATURE_COUNT,
    FEATURES_VERSION,
};
use crate::db::models::Track;
use crate::db::{stats, tracks as db_tracks, Database};

static ANALYSIS_CANCEL: AtomicBool = AtomicBool::new(false);
static ANALYSIS_RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioAnalysisStats {
    pub available: bool,
    pub total_local: usize,
    pub analyzed_count: usize,
    pub unanalyzed_count: usize,
    pub is_scanning: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AudioAnalysisProgressEvent {
    pub done: usize,
    pub total: usize,
    pub current_title: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AudioAnalysisCompleteEvent {
    pub scanned: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub sample_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackAudioFeatureSummary {
    pub track_id: i64,
    pub tempo_bpm: Option<f64>,
    pub energy: f64,
    pub brightness: f64,
    pub noisiness: f64,
    pub valence: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RadioTrackEntry {
    pub track_id: i64,
    pub similarity: f32,
    pub source: String,
    pub tempo_bpm: Option<f64>,
    pub energy: f64,
    pub brightness: f64,
    pub valence: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackRadioResult {
    pub seed_track_ids: Vec<i64>,
    pub mode: String,
    pub acoustic_count: usize,
    pub fallback_count: usize,
    pub tracks: Vec<RadioTrackEntry>,
    pub resolved_tracks: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflineDailyMix {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub mood_tags: Vec<String>,
    pub track_ids: Vec<i64>,
    pub resolved_tracks: Vec<Track>,
    pub seed_count: usize,
    pub avg_bpm: Option<f64>,
    pub avg_energy: f64,
    pub avg_brightness: f64,
    pub avg_valence: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflineDailyMixesResponse {
    pub available: bool,
    pub total_local: usize,
    pub analyzed_count: usize,
    pub unanalyzed_count: usize,
    pub mixes: Vec<OfflineDailyMix>,
}

struct StoredFeatureRow {
    track_id: i64,
    artist_key: String,
    vector: [f32; FEATURE_COUNT],
    tempo_bpm: Option<f64>,
    energy: f64,
    brightness: f64,
    valence: f64,
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn current_utc_day() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(1)
}

pub fn upsert_track_audio_features(
    conn: &Connection,
    track_id: i64,
    features: &ExtractedAudioFeatures,
) -> rusqlite::Result<()> {
    let blob = vector_to_blob(&features.vector);
    conn.execute(
        "INSERT INTO track_audio_features (
            track_id, features_version, vector, tempo_bpm, energy, brightness, noisiness, valence, analyzed_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(track_id) DO UPDATE SET
            features_version = excluded.features_version,
            vector = excluded.vector,
            tempo_bpm = excluded.tempo_bpm,
            energy = excluded.energy,
            brightness = excluded.brightness,
            noisiness = excluded.noisiness,
            valence = excluded.valence,
            analyzed_at = excluded.analyzed_at",
        params![
            track_id,
            features.features_version as i64,
            blob,
            features.tempo_bpm,
            features.energy,
            features.brightness,
            features.noisiness,
            features.valence,
            now_epoch_ms(),
        ],
    )?;
    Ok(())
}

/// Record a failed analysis attempt with sentinel `features_version = -1` so incremental scans do not
/// repeatedly retry permanently undecodable or missing files; `Re-analyze All` (`rescan = true`) still retries them.
pub fn mark_track_audio_analysis_failed(conn: &Connection, track_id: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO track_audio_features (
            track_id, features_version, vector, tempo_bpm, energy, brightness, noisiness, valence, analyzed_at
         ) VALUES (?1, ?2, ?3, NULL, NULL, NULL, NULL, NULL, ?4)
         ON CONFLICT(track_id) DO UPDATE SET
            features_version = excluded.features_version,
            vector = excluded.vector,
            tempo_bpm = NULL,
            energy = NULL,
            brightness = NULL,
            noisiness = NULL,
            valence = NULL,
            analyzed_at = excluded.analyzed_at",
        params![track_id, FAILED_FEATURES_VERSION, Vec::<u8>::new(), now_epoch_ms()],
    )?;
    Ok(())
}

fn load_all_stored_features(conn: &Connection) -> Result<Vec<StoredFeatureRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT taf.track_id, LOWER(TRIM(COALESCE(t.artist, ''))), taf.vector,
                    taf.tempo_bpm, taf.energy, taf.brightness, taf.valence
             FROM track_audio_features taf
             INNER JOIN tracks t ON t.id = taf.track_id
             WHERE taf.features_version = ?1",
        )
        .map_err(|e| e.to_string())?;

    let rows = stmt
        .query_map([FEATURES_VERSION as i64], |r| {
            let blob: Vec<u8> = r.get(2)?;
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                blob,
                r.get::<_, Option<f64>>(3)?,
                r.get::<_, Option<f64>>(4)?,
                r.get::<_, Option<f64>>(5)?,
                r.get::<_, Option<f64>>(6)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    for row in rows.flatten() {
        if let Some(vector) = blob_to_vector(&row.2) {
            let (proj_bpm, proj_energy, proj_bright, _, proj_val) = project_scalars(&vector);
            out.push(StoredFeatureRow {
                track_id: row.0,
                artist_key: row.1,
                vector,
                tempo_bpm: row.3.or(proj_bpm),
                energy: row.4.unwrap_or(proj_energy),
                brightness: row.5.unwrap_or(proj_bright),
                valence: row.6.unwrap_or(proj_val),
            });
        }
    }
    Ok(out)
}

fn load_liked_set(conn: &Connection) -> HashSet<i64> {
    let Ok(mut stmt) = conn.prepare("SELECT track_id FROM liked_tracks") else {
        return HashSet::new();
    };
    stmt.query_map([], |r| r.get::<_, i64>(0))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .collect()
}

pub fn query_audio_analysis_stats(conn: &Connection) -> Result<AudioAnalysisStats, String> {
    let total_local: usize = conn
        .query_row(
            "SELECT COUNT(*) FROM tracks WHERE COALESCE(source_type, 'local') = 'local'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| e.to_string())? as usize;
    let analyzed_count: usize = conn
        .query_row(
            "SELECT COUNT(*) FROM track_audio_features taf
             INNER JOIN tracks t ON t.id = taf.track_id
             WHERE COALESCE(t.source_type, 'local') = 'local' AND taf.features_version = ?1",
            [FEATURES_VERSION as i64],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| e.to_string())? as usize;
    let unanalyzed_count: usize = conn
        .query_row(
            "SELECT COUNT(*) FROM tracks t
             LEFT JOIN track_audio_features taf
               ON taf.track_id = t.id AND taf.features_version IN (?1, ?2)
             WHERE COALESCE(t.source_type, 'local') = 'local'
               AND taf.track_id IS NULL",
            params![FEATURES_VERSION as i64, FAILED_FEATURES_VERSION],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|e| e.to_string())? as usize;

    Ok(AudioAnalysisStats {
        available: is_audio_analysis_available(),
        total_local,
        analyzed_count,
        unanalyzed_count,
        is_scanning: ANALYSIS_RUNNING.load(Ordering::Relaxed),
    })
}

pub fn compute_sonic_similarity_from_db(
    conn: &Connection,
    seed_track_ids: &[i64],
) -> Result<HashMap<i64, f64>, String> {
    if seed_track_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let all = load_all_stored_features(conn)?;
    let by_id: HashMap<i64, &StoredFeatureRow> = all.iter().map(|r| (r.track_id, r)).collect();

    let seed_vecs: Vec<&[f32; FEATURE_COUNT]> = seed_track_ids
        .iter()
        .filter_map(|id| by_id.get(id).map(|r| &r.vector))
        .collect();
    if seed_vecs.is_empty() {
        return Ok(HashMap::new());
    }

    let seed_set: HashSet<i64> = seed_track_ids.iter().copied().collect();
    let cand_pairs: Vec<(i64, [f32; FEATURE_COUNT])> =
        all.iter().map(|r| (r.track_id, r.vector)).collect();

    let mut map = HashMap::with_capacity(cand_pairs.len());
    for (id, dist) in compute_seed_distances(&seed_vecs, &cand_pairs) {
        let sim = if seed_set.contains(&id) {
            100.0
        } else {
            distance_to_similarity(dist) as f64
        };
        map.insert(id, sim);
    }
    Ok(map)
}

struct LocalTrackMetaRow {
    track_id: i64,
    artist_key: String,
    album_key: String,
    genres: Vec<String>,
    year: Option<i32>,
    bpm: Option<f64>,
}

fn parse_metadata_hints(metadata_json: Option<&str>) -> (Vec<String>, Option<i32>, Option<f64>) {
    let Some(raw) = metadata_json else {
        return (Vec::new(), None, None);
    };
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(raw) else {
        return (Vec::new(), None, None);
    };

    let find_ci = |keys: &[&str]| -> Option<&serde_json::Value> {
        for &wanted in keys {
            for (k, v) in &map {
                if k.eq_ignore_ascii_case(wanted) && !v.is_null() {
                    return Some(v);
                }
            }
        }
        None
    };

    let mut genres = Vec::new();
    if let Some(gv) = find_ci(&["genre", "tcon"]) {
        if let Some(s) = gv.as_str() {
            for part in s.split(|c| c == ',' || c == ';' || c == '/' || c == '|') {
                let tok = part.trim().to_ascii_lowercase();
                if !tok.is_empty() && !genres.contains(&tok) {
                    genres.push(tok);
                }
            }
        }
    }

    let year = find_ci(&["year", "date", "recordingdate", "originaldate"]).and_then(|v| {
        if let Some(n) = v.as_i64() {
            (1000..=2999).contains(&n).then_some(n as i32)
        } else if let Some(s) = v.as_str() {
            let trimmed = s.trim();
            if trimmed.len() >= 4 {
                trimmed[..4]
                    .parse::<i32>()
                    .ok()
                    .filter(|y| (1000..=2999).contains(y))
            } else {
                None
            }
        } else {
            None
        }
    });

    let bpm = find_ci(&["bpm", "tbpm", "tempo"]).and_then(|v| {
        if let Some(n) = v.as_f64() {
            (n.is_finite() && n >= 20.0 && n <= 300.0).then_some(n)
        } else if let Some(s) = v.as_str() {
            s.trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n >= 20.0 && *n <= 300.0)
        } else {
            None
        }
    });

    (genres, year, bpm)
}

fn load_local_track_meta_rows(conn: &Connection) -> Result<Vec<LocalTrackMetaRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, LOWER(TRIM(COALESCE(artist, ''))), LOWER(TRIM(COALESCE(album, ''))), metadata_json
             FROM tracks
             WHERE COALESCE(source_type, 'local') = 'local'",
        )
        .map_err(|e| e.to_string())?;

    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    for row in rows {
        let (track_id, artist_key, album_key, meta_json) = row.map_err(|e| e.to_string())?;
        let (genres, year, bpm) = parse_metadata_hints(meta_json.as_deref());
        out.push(LocalTrackMetaRow {
            track_id,
            artist_key,
            album_key,
            genres,
            year,
            bpm,
        });
    }
    Ok(out)
}

struct RadioDbSnapshot {
    analyzed: Vec<StoredFeatureRow>,
    local_meta: Vec<LocalTrackMetaRow>,
    affinities: HashMap<i64, crate::db::models::TrackAffinity>,
    liked: HashSet<i64>,
}

fn load_radio_db_snapshot(conn: &Connection) -> Result<RadioDbSnapshot, String> {
    let analyzed = load_all_stored_features(conn)?;
    let local_meta = load_local_track_meta_rows(conn)?;
    let all_local_ids: Vec<i64> = local_meta.iter().map(|m| m.track_id).collect();
    let affinities = stats::get_track_affinity(conn, &all_local_ids)
        .unwrap_or_default()
        .into_iter()
        .map(|a| (a.track_id, a))
        .collect();
    let liked = load_liked_set(conn);
    Ok(RadioDbSnapshot {
        analyzed,
        local_meta,
        affinities,
        liked,
    })
}

fn hydrate_tracks_in_order(conn: &Connection, ids: &[i64]) -> Vec<Track> {
    if ids.is_empty() {
        return Vec::new();
    }
    let fetched = db_tracks::get_tracks_by_ids(conn, ids).unwrap_or_default();
    let mut by_id: HashMap<i64, Track> = fetched.into_iter().map(|t| (t.id, t)).collect();
    ids.iter().filter_map(|id| by_id.remove(id)).collect()
}

fn compute_radio_entries_from_snapshot(
    snapshot: &RadioDbSnapshot,
    seed_track_ids: &[i64],
    limit: usize,
    mode: RadioMode,
) -> (Vec<RadioTrackEntry>, usize, usize) {
    let by_id: HashMap<i64, &StoredFeatureRow> =
        snapshot.analyzed.iter().map(|r| (r.track_id, r)).collect();
    let meta_by_id: HashMap<i64, &LocalTrackMetaRow> =
        snapshot.local_meta.iter().map(|r| (r.track_id, r)).collect();

    let seed_set: HashSet<i64> = seed_track_ids.iter().copied().collect();
    let seed_vecs: Vec<&[f32; FEATURE_COUNT]> = seed_track_ids
        .iter()
        .filter_map(|id| by_id.get(id).map(|r| &r.vector))
        .collect();

    let mut chosen_ids: HashSet<i64> = seed_set.clone();
    let mut recent_artists: VecDeque<String> = VecDeque::with_capacity(3);
    for sid in seed_track_ids {
        if let Some(m) = meta_by_id.get(sid) {
            if !m.artist_key.is_empty() && !recent_artists.contains(&m.artist_key) {
                if recent_artists.len() == 2 {
                    recent_artists.pop_front();
                }
                recent_artists.push_back(m.artist_key.clone());
            }
        }
    }

    let mut entries: Vec<RadioTrackEntry> = Vec::with_capacity(limit);
    let mut acoustic_count = 0usize;

    if !seed_vecs.is_empty() {
        let candidates: Vec<RadioCandidate> = snapshot
            .analyzed
            .iter()
            .filter(|r| !chosen_ids.contains(&r.track_id))
            .map(|r| {
                let aff = snapshot.affinities.get(&r.track_id);
                RadioCandidate {
                    track_id: r.track_id,
                    artist_key: r.artist_key.clone(),
                    vector: r.vector,
                    play_count: aff.map(|a| a.play_count).unwrap_or(0),
                    avg_completion: aff.and_then(|a| a.avg_completion),
                    last_played_secs_ago: aff.and_then(|a| a.last_played_secs_ago),
                    is_liked: snapshot.liked.contains(&r.track_id),
                }
            })
            .collect();

        let seq = generate_radio_sequence(&seed_vecs, &candidates, limit, mode);
        for (id, similarity) in seq {
            if let Some(row) = by_id.get(&id) {
                chosen_ids.insert(id);
                acoustic_count += 1;
                if !row.artist_key.is_empty() {
                    if recent_artists.len() == 2 {
                        recent_artists.pop_front();
                    }
                    recent_artists.push_back(row.artist_key.clone());
                }
                entries.push(RadioTrackEntry {
                    track_id: id,
                    similarity,
                    source: "acoustic".to_string(),
                    tempo_bpm: row.tempo_bpm,
                    energy: row.energy,
                    brightness: row.brightness,
                    valence: row.valence,
                });
            }
        }
    }

    let mut fallback_count = 0usize;
    if entries.len() < limit {
        let mut seed_genres: HashSet<String> = HashSet::new();
        let mut seed_artists: HashSet<String> = HashSet::new();
        let mut seed_albums: HashSet<String> = HashSet::new();
        let mut seed_years: Vec<i32> = Vec::new();
        let mut seed_bpms: Vec<f64> = Vec::new();
        let mut seed_mix: u64 = 0x9E37_79B9_7F4A_7C15;

        for &sid in seed_track_ids {
            seed_mix = seed_mix.wrapping_mul(6364136223846793005).wrapping_add(sid as u64);
            if let Some(m) = meta_by_id.get(&sid) {
                for g in &m.genres {
                    seed_genres.insert(g.clone());
                }
                if !m.artist_key.is_empty() {
                    seed_artists.insert(m.artist_key.clone());
                }
                if !m.album_key.is_empty() {
                    seed_albums.insert(m.album_key.clone());
                }
                if let Some(y) = m.year {
                    seed_years.push(y);
                }
                if let Some(b) = m.bpm {
                    seed_bpms.push(b);
                }
            }
            if let Some(feat) = by_id.get(&sid) {
                if let Some(b) = feat.tempo_bpm {
                    seed_bpms.push(b);
                }
            }
        }

        let avg_seed_year = if !seed_years.is_empty() {
            Some((seed_years.iter().map(|&y| y as f64).sum::<f64>() / seed_years.len() as f64).round() as i32)
        } else {
            None
        };
        let avg_seed_bpm = if !seed_bpms.is_empty() {
            Some(seed_bpms.iter().sum::<f64>() / seed_bpms.len() as f64)
        } else {
            None
        };

        let mut pool: Vec<(&LocalTrackMetaRow, f32)> = snapshot
            .local_meta
            .iter()
            .filter(|m| !chosen_ids.contains(&m.track_id))
            .map(|m| {
                let mut score = 10.0f32;

                if !seed_genres.is_empty() && !m.genres.is_empty() {
                    if m.genres.iter().any(|g| seed_genres.contains(g)) {
                        score += 38.0;
                    } else if m.genres.iter().any(|g| {
                        seed_genres
                            .iter()
                            .any(|sg| sg.contains(g.as_str()) || g.contains(sg.as_str()))
                    }) {
                        score += 24.0;
                    }
                }

                if !m.artist_key.is_empty() && seed_artists.contains(&m.artist_key) {
                    score += 22.0;
                }
                if !m.album_key.is_empty() && !seed_albums.contains(&m.album_key) {
                    score += 6.0;
                }

                if let (Some(sy), Some(cy)) = (avg_seed_year, m.year) {
                    let diff = (sy - cy).abs();
                    if diff <= 5 {
                        score += 12.0;
                    } else if diff <= 12 {
                        score += 6.0;
                    }
                }

                if let (Some(sb), Some(cb)) = (avg_seed_bpm, m.bpm) {
                    let diff = (sb - cb).abs();
                    if diff <= 15.0 {
                        score += 10.0;
                    } else if diff <= 30.0 {
                        score += 4.0;
                    }
                }

                if snapshot.liked.contains(&m.track_id) {
                    score += 8.0;
                }
                if let Some(aff) = snapshot.affinities.get(&m.track_id) {
                    if let Some(comp) = aff.avg_completion {
                        if comp >= 0.75 {
                            score += 6.0;
                        } else if comp < 0.3 && aff.play_count >= 2 {
                            score -= 14.0;
                        }
                    }
                    if let Some(secs) = aff.last_played_secs_ago {
                        if secs < 7_200 {
                            score -= 16.0;
                        } else if secs > 30 * 86_400 {
                            score += 5.0;
                        }
                    }
                } else {
                    score += 2.0;
                }

                // Deterministic tie-breaker so different seeds produce varied queues.
                let hash = ((m.track_id as u64) ^ seed_mix)
                    .wrapping_mul(0xBF58_476D_1CE4_E5B9);
                let jitter = ((hash >> 48) as f32) / 65535.0 * 3.0;
                (m, score + jitter)
            })
            .collect();

        // Keep top candidate window before greedy artist-spaced selection for O(limit * K) speed on huge libraries.
        if pool.len() > limit * 10 {
            pool.sort_by(|a, b| b.1.total_cmp(&a.1));
            pool.truncate(limit * 10);
        }

        while entries.len() < limit && !pool.is_empty() {
            let mut best_pos = 0usize;
            let mut best_eff = f32::NEG_INFINITY;
            for (pos, (m, base_score)) in pool.iter().enumerate() {
                let mut eff = *base_score;
                if !m.artist_key.is_empty() && recent_artists.contains(&m.artist_key) {
                    eff -= 30.0;
                }
                if eff > best_eff {
                    best_eff = eff;
                    best_pos = pos;
                }
            }

            let (chosen_meta, base_score) = pool.swap_remove(best_pos);
            chosen_ids.insert(chosen_meta.track_id);
            fallback_count += 1;
            if !chosen_meta.artist_key.is_empty() {
                if recent_artists.len() == 2 {
                    recent_artists.pop_front();
                }
                recent_artists.push_back(chosen_meta.artist_key.clone());
            }
            let normalized_sim = ((base_score.clamp(0.0, 95.0) / 95.0) * 85.0).round();
            entries.push(RadioTrackEntry {
                track_id: chosen_meta.track_id,
                similarity: normalized_sim,
                source: "metadata".to_string(),
                tempo_bpm: chosen_meta.bpm,
                energy: 0.0,
                brightness: 0.0,
                valence: 0.0,
            });
        }
    }

    (entries, acoustic_count, fallback_count)
}

pub fn build_track_radio_from_db(
    conn: &Connection,
    seed_track_ids: &[i64],
    limit: usize,
    mode: RadioMode,
) -> Result<TrackRadioResult, String> {
    let snapshot = load_radio_db_snapshot(conn)?;
    let (tracks, acoustic_count, fallback_count) =
        compute_radio_entries_from_snapshot(&snapshot, seed_track_ids, limit, mode);

    let ordered_ids: Vec<i64> = tracks.iter().map(|t| t.track_id).collect();
    let resolved_tracks = hydrate_tracks_in_order(conn, &ordered_ids);

    Ok(TrackRadioResult {
        seed_track_ids: seed_track_ids.to_vec(),
        mode: match mode {
            RadioMode::Closest => "closest".to_string(),
            RadioMode::Flow => "flow".to_string(),
        },
        acoustic_count,
        fallback_count,
        tracks,
        resolved_tracks,
    })
}

struct DailyMixesSnapshot {
    stats_info: AudioAnalysisStats,
    all: Vec<StoredFeatureRow>,
    affinities: HashMap<i64, crate::db::models::TrackAffinity>,
    liked: HashSet<i64>,
}

fn load_daily_mixes_snapshot(conn: &Connection) -> Result<DailyMixesSnapshot, String> {
    let stats_info = query_audio_analysis_stats(conn)?;
    let all = load_all_stored_features(conn)?;
    let all_ids: Vec<i64> = all.iter().map(|r| r.track_id).collect();
    let affinities = stats::get_track_affinity(conn, &all_ids)
        .unwrap_or_default()
        .into_iter()
        .map(|a| (a.track_id, a))
        .collect();
    let liked = load_liked_set(conn);
    Ok(DailyMixesSnapshot {
        stats_info,
        all,
        affinities,
        liked,
    })
}

fn compute_offline_daily_mixes_from_snapshot(
    snapshot: &DailyMixesSnapshot,
    max_mixes: usize,
    tracks_per_mix: usize,
    seed_day: u64,
) -> Vec<OfflineDailyMix> {
    let all = &snapshot.all;
    if all.len() < 4 || max_mixes == 0 || tracks_per_mix == 0 {
        return Vec::new();
    }

    let affinities = &snapshot.affinities;
    let liked = &snapshot.liked;
    let by_id: HashMap<i64, &StoredFeatureRow> = all.iter().map(|r| (r.track_id, r)).collect();

    // Prefer liked or well-played tracks as clustering seeds; fall back to full library on fresh installs.
    let affinity_seeds: Vec<(i64, [f32; FEATURE_COUNT])> = all
        .iter()
        .filter(|r| {
            liked.contains(&r.track_id)
                || affinities.get(&r.track_id).is_some_and(|a| a.play_count > 0)
        })
        .map(|r| (r.track_id, r.vector))
        .collect();

    let cluster_input = if affinity_seeds.len() >= 6 {
        affinity_seeds
    } else {
        all.iter().map(|r| (r.track_id, r.vector)).collect()
    };

    let target_k = if all.len() >= 24 {
        max_mixes.min(4)
    } else if all.len() >= 12 {
        max_mixes.min(3)
    } else {
        max_mixes.min(2)
    };

    let clusters = kmeans_plus_plus_clusters(&cluster_input, target_k, seed_day);
    let mut used_titles: HashSet<String> = HashSet::new();
    let mut claimed_tracks: HashSet<i64> = HashSet::new();
    let mut mixes = Vec::with_capacity(clusters.len());

    for (idx, cluster_ids) in clusters.into_iter().enumerate() {
        let seed_vecs: Vec<&[f32; FEATURE_COUNT]> = cluster_ids
            .iter()
            .filter_map(|id| by_id.get(id).map(|r| &r.vector))
            .collect();
        if seed_vecs.is_empty() {
            continue;
        }

        let mut centroid = [0.0f32; FEATURE_COUNT];
        for sv in &seed_vecs {
            for d in 0..FEATURE_COUNT {
                centroid[d] += sv[d];
            }
        }
        let inv = 1.0 / seed_vecs.len() as f32;
        for c in &mut centroid {
            *c *= inv;
        }

        let candidates: Vec<RadioCandidate> = all
            .iter()
            .filter(|r| !claimed_tracks.contains(&r.track_id) || all.len() < target_k * 6)
            .map(|r| {
                let aff = affinities.get(&r.track_id);
                RadioCandidate {
                    track_id: r.track_id,
                    artist_key: r.artist_key.clone(),
                    vector: r.vector,
                    play_count: aff.map(|a| a.play_count).unwrap_or(0),
                    avg_completion: aff.and_then(|a| a.avg_completion),
                    last_played_secs_ago: aff.and_then(|a| a.last_played_secs_ago),
                    is_liked: liked.contains(&r.track_id),
                }
            })
            .collect();

        let ranked = generate_radio_sequence(&seed_vecs, &candidates, tracks_per_mix, RadioMode::Flow);
        if ranked.is_empty() {
            continue;
        }

        let track_ids: Vec<i64> = ranked.iter().map(|(id, _)| *id).collect();
        for &tid in &track_ids {
            claimed_tracks.insert(tid);
        }

        let (title, subtitle, mood_tags) = label_sonic_cluster(&centroid, &mut used_titles, idx);
        let mut bpm_sum = 0.0f64;
        let mut bpm_count = 0usize;
        let mut energy_sum = 0.0f64;
        let mut bright_sum = 0.0f64;
        let mut val_sum = 0.0f64;

        for &tid in &track_ids {
            if let Some(row) = by_id.get(&tid) {
                if let Some(b) = row.tempo_bpm {
                    bpm_sum += b;
                    bpm_count += 1;
                }
                energy_sum += row.energy;
                bright_sum += row.brightness;
                val_sum += row.valence;
            }
        }
        let n = track_ids.len().max(1) as f64;
        let round1 = |x: f64| (x * 10.0).round() / 10.0;

        mixes.push(OfflineDailyMix {
            id: format!("daily-mix-{}-{}", seed_day, idx + 1),
            title,
            subtitle,
            mood_tags,
            track_ids,
            resolved_tracks: Vec::new(),
            seed_count: seed_vecs.len(),
            avg_bpm: if bpm_count > 0 {
                Some(round1(bpm_sum / bpm_count as f64))
            } else {
                None
            },
            avg_energy: round1(energy_sum / n),
            avg_brightness: round1(bright_sum / n),
            avg_valence: round1(val_sum / n),
        });
    }

    mixes
}

fn hydrate_daily_mixes(conn: &Connection, mixes: &mut [OfflineDailyMix]) {
    let mut all_ids: Vec<i64> = Vec::new();
    let mut seen: HashSet<i64> = HashSet::new();
    for m in mixes.iter() {
        for &id in &m.track_ids {
            if seen.insert(id) {
                all_ids.push(id);
            }
        }
    }
    if all_ids.is_empty() {
        return;
    }
    let fetched = db_tracks::get_tracks_by_ids(conn, &all_ids).unwrap_or_default();
    let by_id: HashMap<i64, Track> = fetched.into_iter().map(|t| (t.id, t)).collect();
    for m in mixes.iter_mut() {
        m.resolved_tracks = m
            .track_ids
            .iter()
            .filter_map(|id| by_id.get(id).cloned())
            .collect();
    }
}

pub fn build_offline_daily_mixes_from_db(
    conn: &Connection,
    max_mixes: usize,
    tracks_per_mix: usize,
    seed_day: u64,
) -> Result<OfflineDailyMixesResponse, String> {
    let snapshot = load_daily_mixes_snapshot(conn)?;
    let mut mixes =
        compute_offline_daily_mixes_from_snapshot(&snapshot, max_mixes, tracks_per_mix, seed_day);
    hydrate_daily_mixes(conn, &mut mixes);

    Ok(OfflineDailyMixesResponse {
        available: snapshot.stats_info.available,
        total_local: snapshot.stats_info.total_local,
        analyzed_count: snapshot.all.len(),
        unanalyzed_count: snapshot.stats_info.unanalyzed_count,
        mixes,
    })
}

#[tauri::command]
pub fn get_audio_analysis_stats(db: State<'_, Database>) -> Result<AudioAnalysisStats, String> {
    let conn = db
        .conn
        .lock()
        .map_err(|_| "Database lock poisoned".to_string())?;
    query_audio_analysis_stats(&conn)
}

#[tauri::command]
pub fn cancel_audio_analysis_scan() -> Result<(), String> {
    ANALYSIS_CANCEL.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub fn scan_audio_analysis(
    rescan: Option<bool>,
    app: AppHandle,
    db: State<'_, Database>,
) -> Result<usize, String> {
    if !is_audio_analysis_available() {
        return Err("Audio analysis is not enabled in this build".to_string());
    }
    if ANALYSIS_RUNNING.swap(true, Ordering::SeqCst) {
        return Err("Audio analysis scan is already running".to_string());
    }
    ANALYSIS_CANCEL.store(false, Ordering::SeqCst);

    let force_rescan = rescan.unwrap_or(false);
    let targets: Vec<(i64, String, String)> = {
        let conn = db.conn.lock().map_err(|e| {
            ANALYSIS_RUNNING.store(false, Ordering::SeqCst);
            e.to_string()
        })?;
        let sql = if force_rescan {
            "SELECT id, path, COALESCE(title, path)
             FROM tracks
             WHERE COALESCE(source_type, 'local') = 'local'"
        } else {
            "SELECT t.id, t.path, COALESCE(t.title, t.path)
             FROM tracks t
             LEFT JOIN track_audio_features taf
               ON taf.track_id = t.id AND taf.features_version IN (?1, ?2)
             WHERE COALESCE(t.source_type, 'local') = 'local'
               AND taf.track_id IS NULL"
        };
        let mut stmt = conn.prepare(sql).map_err(|e| {
            ANALYSIS_RUNNING.store(false, Ordering::SeqCst);
            e.to_string()
        })?;
        let rows: Vec<(i64, String, String)> = if force_rescan {
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(|e| {
                    ANALYSIS_RUNNING.store(false, Ordering::SeqCst);
                    e.to_string()
                })?
                .filter_map(|r| r.ok())
                .collect()
        } else {
            stmt.query_map(params![FEATURES_VERSION as i64, FAILED_FEATURES_VERSION], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(|e| {
                ANALYSIS_RUNNING.store(false, Ordering::SeqCst);
                e.to_string()
            })?
            .filter_map(|r| r.ok())
            .collect()
        };
        rows
    };

    let total = targets.len();
    if total == 0 {
        ANALYSIS_RUNNING.store(false, Ordering::SeqCst);
        let _ = app.emit(
            "audio-analysis://complete",
            AudioAnalysisCompleteEvent {
                scanned: 0,
                failed: 0,
                cancelled: false,
                sample_error: None,
            },
        );
        return Ok(0);
    }

    let db_conn = Arc::clone(&db.conn);
    std::thread::Builder::new()
        .name("audio-analysis-scanner".to_string())
        .spawn(move || {
            let scanned = AtomicUsize::new(0);
            let failed = AtomicUsize::new(0);
            let done = AtomicUsize::new(0);
            let first_error: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

            if let Some((_, _, first_title)) = targets.first() {
                let _ = app.emit(
                    "audio-analysis://progress",
                    AudioAnalysisProgressEvent {
                        done: 0,
                        total,
                        current_title: first_title.clone(),
                    },
                );
            }

            let logical_cpus = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(2);
            #[cfg(mobile)]
            let worker_count = (logical_cpus / 2).clamp(1, 2);
            #[cfg(not(mobile))]
            let worker_count = (logical_cpus / 2).clamp(1, 4);

            let process_item = |(track_id, path, title): (i64, String, String)| {
                if ANALYSIS_CANCEL.load(Ordering::Relaxed) {
                    return;
                }
                match analyze_track_audio(&path) {
                    Ok(features) => {
                        let stored = db_conn
                            .lock()
                            .ok()
                            .and_then(|conn| upsert_track_audio_features(&conn, track_id, &features).ok())
                            .is_some();
                        if stored {
                            scanned.fetch_add(1, Ordering::Relaxed);
                        } else {
                            tracing::warn!(
                                "[AudioAnalysis] Failed to store features for track {}",
                                track_id
                            );
                            if let Ok(mut guard) = first_error.lock() {
                                if guard.is_none() {
                                    *guard = Some("Failed to write analysis features to database".to_string());
                                }
                            }
                            failed.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    Err(e) => {
                        tracing::warn!("[AudioAnalysis] Failed to analyze '{}': {}", path, e);
                        if let Ok(conn) = db_conn.lock() {
                            let _ = mark_track_audio_analysis_failed(&conn, track_id);
                        }
                        if let Ok(mut guard) = first_error.lock() {
                            if guard.is_none() {
                                *guard = Some(e);
                            }
                        }
                        failed.fetch_add(1, Ordering::Relaxed);
                    }
                }
                let completed = done.fetch_add(1, Ordering::Relaxed) + 1;
                let _ = app.emit(
                    "audio-analysis://progress",
                    AudioAnalysisProgressEvent {
                        done: completed,
                        total,
                        current_title: title,
                    },
                );
            };

            if worker_count > 1 {
                if let Ok(pool) = rayon::ThreadPoolBuilder::new()
                    .num_threads(worker_count)
                    .thread_name(|i| format!("audio-analysis-worker-{}", i))
                    .build()
                {
                    pool.install(|| {
                        targets.into_par_iter().for_each(process_item);
                    });
                } else {
                    targets.into_iter().for_each(process_item);
                }
            } else {
                targets.into_iter().for_each(process_item);
            }

            let cancelled = ANALYSIS_CANCEL.load(Ordering::Relaxed);
            let sample_error = first_error.lock().ok().and_then(|mut g| g.take());
            ANALYSIS_RUNNING.store(false, Ordering::SeqCst);
            let _ = app.emit(
                "audio-analysis://complete",
                AudioAnalysisCompleteEvent {
                    scanned: scanned.load(Ordering::Relaxed),
                    failed: failed.load(Ordering::Relaxed),
                    cancelled,
                    sample_error,
                },
            );
        })
        .map_err(|e| {
            ANALYSIS_RUNNING.store(false, Ordering::SeqCst);
            format!("Failed to spawn audio analysis scanner: {}", e)
        })?;

    Ok(total)
}

#[tauri::command]
pub async fn analyze_single_track(
    track_id: i64,
    db: State<'_, Database>,
) -> Result<TrackAudioFeatureSummary, String> {
    if !is_audio_analysis_available() {
        return Err("Audio analysis is not enabled in this build".to_string());
    }
    let path: String = {
        let conn = db
            .conn
            .lock()
            .map_err(|_| "Database lock poisoned".to_string())?;
        conn.query_row(
            "SELECT path FROM tracks WHERE id = ?1 AND COALESCE(source_type, 'local') = 'local'",
            [track_id],
            |r| r.get(0),
        )
        .map_err(|_| "Only local library tracks can be analyzed".to_string())?
    };

    let features = tokio::task::spawn_blocking(move || analyze_track_audio(&path))
        .await
        .map_err(|e| format!("Audio analysis worker failed: {}", e))??;

    {
        let conn = db
            .conn
            .lock()
            .map_err(|_| "Database lock poisoned".to_string())?;
        upsert_track_audio_features(&conn, track_id, &features).map_err(|e| e.to_string())?;
    }

    Ok(TrackAudioFeatureSummary {
        track_id,
        tempo_bpm: features.tempo_bpm,
        energy: features.energy,
        brightness: features.brightness,
        noisiness: features.noisiness,
        valence: features.valence,
    })
}

#[tauri::command]
pub async fn generate_track_radio(
    seed_track_ids: Vec<i64>,
    limit: Option<usize>,
    mode: Option<String>,
    db: State<'_, Database>,
) -> Result<TrackRadioResult, String> {
    if seed_track_ids.is_empty() {
        return Err("At least one seed track is required".to_string());
    }

    let radio_limit = limit.unwrap_or(30).clamp(1, 200);
    let radio_mode = RadioMode::from_opt_str(mode.as_deref());
    let db_conn = Arc::clone(&db.conn);

    tokio::task::spawn_blocking(move || {
        // Check if there are other analyzed tracks before paying for on-demand seed decoding.
        let (analyzed_other_count, missing_seeds): (usize, Vec<(i64, String)>) = {
            let conn = db_conn
                .lock()
                .map_err(|_| "Database lock poisoned".to_string())?;
            let seed_set: HashSet<i64> = seed_track_ids.iter().copied().collect();
            let analyzed_ids: HashSet<i64> = {
                let mut stmt = conn
                    .prepare(
                        "SELECT track_id FROM track_audio_features WHERE features_version = ?1",
                    )
                    .map_err(|e| e.to_string())?;
                stmt.query_map([FEATURES_VERSION as i64], |r| r.get::<_, i64>(0))
                    .map_err(|e| e.to_string())?
                    .filter_map(|r| r.ok())
                    .collect()
            };

            let others = analyzed_ids.iter().filter(|id| !seed_set.contains(id)).count();
            let mut missing = Vec::new();
            if others > 0 {
                for &sid in &seed_track_ids {
                    if !analyzed_ids.contains(&sid) {
                        if let Ok(path) = conn.query_row(
                            "SELECT path FROM tracks WHERE id = ?1 AND COALESCE(source_type, 'local') = 'local'",
                            [sid],
                            |r| r.get::<_, String>(0),
                        ) {
                            missing.push((sid, path));
                        }
                    }
                }
            }
            (others, missing)
        };

        // Fast 90-second on-demand seed decode (outside DB lock) only when acoustic peers exist.
        if is_audio_analysis_available() && analyzed_other_count > 0 && !missing_seeds.is_empty() {
            let mut analyzed = Vec::new();
            for (sid, path) in missing_seeds {
                if let Ok(f) = analyze_track_audio_fast(&path) {
                    analyzed.push((sid, f));
                }
            }
            if !analyzed.is_empty() {
                let conn = db_conn
                    .lock()
                    .map_err(|_| "Database lock poisoned".to_string())?;
                for (sid, f) in &analyzed {
                    let _ = upsert_track_audio_features(&conn, *sid, f);
                }
            }
        }

        // Snapshot DB briefly, release lock, then run distance and backfill computation.
        let snapshot = {
            let conn = db_conn
                .lock()
                .map_err(|_| "Database lock poisoned".to_string())?;
            load_radio_db_snapshot(&conn)?
        };

        let (tracks, acoustic_count, fallback_count) =
            compute_radio_entries_from_snapshot(&snapshot, &seed_track_ids, radio_limit, radio_mode);

        let ordered_ids: Vec<i64> = tracks.iter().map(|t| t.track_id).collect();
        let resolved_tracks = {
            let conn = db_conn
                .lock()
                .map_err(|_| "Database lock poisoned".to_string())?;
            hydrate_tracks_in_order(&conn, &ordered_ids)
        };

        Ok(TrackRadioResult {
            seed_track_ids,
            mode: match radio_mode {
                RadioMode::Closest => "closest".to_string(),
                RadioMode::Flow => "flow".to_string(),
            },
            acoustic_count,
            fallback_count,
            tracks,
            resolved_tracks,
        })
    })
    .await
    .map_err(|e| format!("Track Radio worker failed: {}", e))?
}

#[tauri::command]
pub async fn get_sonic_similarity_scores(
    seed_track_ids: Vec<i64>,
    db: State<'_, Database>,
) -> Result<HashMap<i64, f64>, String> {
    if seed_track_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let db_conn = Arc::clone(&db.conn);
    tokio::task::spawn_blocking(move || {
        let all = {
            let conn = db_conn
                .lock()
                .map_err(|_| "Database lock poisoned".to_string())?;
            load_all_stored_features(&conn)?
        };
        let by_id: HashMap<i64, &StoredFeatureRow> = all.iter().map(|r| (r.track_id, r)).collect();
        let seed_vecs: Vec<&[f32; FEATURE_COUNT]> = seed_track_ids
            .iter()
            .filter_map(|id| by_id.get(id).map(|r| &r.vector))
            .collect();
        if seed_vecs.is_empty() {
            return Ok(HashMap::new());
        }
        let seed_set: HashSet<i64> = seed_track_ids.iter().copied().collect();
        let cand_pairs: Vec<(i64, [f32; FEATURE_COUNT])> =
            all.iter().map(|r| (r.track_id, r.vector)).collect();

        let mut map = HashMap::with_capacity(cand_pairs.len());
        for (id, dist) in compute_seed_distances(&seed_vecs, &cand_pairs) {
            let sim = if seed_set.contains(&id) {
                100.0
            } else {
                distance_to_similarity(dist) as f64
            };
            map.insert(id, sim);
        }
        Ok(map)
    })
    .await
    .map_err(|e| format!("Sonic similarity worker failed: {}", e))?
}

#[tauri::command]
pub async fn get_offline_daily_mixes(
    max_mixes: Option<usize>,
    tracks_per_mix: Option<usize>,
    seed_day: Option<u64>,
    db: State<'_, Database>,
) -> Result<OfflineDailyMixesResponse, String> {
    let max_m = max_mixes.unwrap_or(4).clamp(1, 6);
    let per_mix = tracks_per_mix.unwrap_or(20).clamp(4, 100);
    let day = seed_day.unwrap_or_else(current_utc_day);
    let db_conn = Arc::clone(&db.conn);

    tokio::task::spawn_blocking(move || {
        let snapshot = {
            let conn = db_conn
                .lock()
                .map_err(|_| "Database lock poisoned".to_string())?;
            load_daily_mixes_snapshot(&conn)?
        };

        let mut mixes =
            compute_offline_daily_mixes_from_snapshot(&snapshot, max_m, per_mix, day);

        if !mixes.is_empty() {
            let conn = db_conn
                .lock()
                .map_err(|_| "Database lock poisoned".to_string())?;
            hydrate_daily_mixes(&conn, &mut mixes);
        }

        Ok(OfflineDailyMixesResponse {
            available: snapshot.stats_info.available,
            total_local: snapshot.stats_info.total_local,
            analyzed_count: snapshot.all.len(),
            unanalyzed_count: snapshot.stats_info.unanalyzed_count,
            mixes,
        })
    })
    .await
    .map_err(|e| format!("Daily mixes worker failed: {}", e))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::schema::init_schema;

    fn seed_db_with_tracks(conn: &Connection, rows: &[(i64, &str, &str, [f32; FEATURE_COUNT])]) {
        for (id, title, artist, vec) in rows {
            conn.execute(
                "INSERT INTO tracks (id, path, title, artist, source_type) VALUES (?1, ?2, ?3, ?4, 'local')",
                params![id, format!("/music/{id}.flac"), title, artist],
            )
            .expect("insert track");
            let (tempo_bpm, energy, brightness, noisiness, valence) = project_scalars(vec);
            let features = ExtractedAudioFeatures {
                features_version: FEATURES_VERSION,
                vector: *vec,
                tempo_bpm,
                energy,
                brightness,
                noisiness,
                valence,
            };
            upsert_track_audio_features(conn, *id, &features).expect("upsert features");
        }
    }

    #[test]
    fn daily_mixes_and_track_radio_work_end_to_end_on_sqlite() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        init_schema(&conn).expect("init schema");

        let mut calm = [-0.6f32; FEATURE_COUNT];
        calm[0] = -0.35; // ~67 BPM
        calm[8] = -0.45; // mellow loudness
        calm[2] = -0.5;

        let mut upbeat = [0.6f32; FEATURE_COUNT];
        upbeat[0] = 0.35; // ~139 BPM
        upbeat[8] = 0.75; // high loudness
        upbeat[2] = 0.5;
        upbeat[16] = 0.7;
        upbeat[17] = -0.4;

        let tracks = vec![
            (1, "Calm 1", "Artist A", calm),
            (2, "Calm 2", "Artist B", calm),
            (3, "Calm 3", "Artist C", calm),
            (4, "Calm 4", "Artist D", calm),
            (5, "Upbeat 1", "Artist E", upbeat),
            (6, "Upbeat 2", "Artist F", upbeat),
            (7, "Upbeat 3", "Artist G", upbeat),
            (8, "Upbeat 4", "Artist H", upbeat),
        ];
        seed_db_with_tracks(&conn, &tracks);

        let stats = query_audio_analysis_stats(&conn).expect("stats");
        assert_eq!(stats.total_local, 8);
        assert_eq!(stats.analyzed_count, 8);
        assert_eq!(stats.unanalyzed_count, 0);

        let radio = build_track_radio_from_db(&conn, &[1], 4, RadioMode::Closest).expect("radio");
        assert_eq!(radio.tracks.len(), 4);
        assert_eq!(radio.acoustic_count, 4);
        assert_eq!(radio.fallback_count, 0);
        assert_eq!(radio.resolved_tracks.len(), 4);
        assert_eq!(
            radio.resolved_tracks.iter().map(|t| t.id).collect::<Vec<_>>(),
            radio.tracks.iter().map(|t| t.track_id).collect::<Vec<_>>()
        );
        // Tracks 2, 3, 4 are calm and must outrank upbeat tracks 5..8.
        let top3: HashSet<i64> = radio.tracks.iter().take(3).map(|t| t.track_id).collect();
        assert_eq!(top3, [2, 3, 4].into_iter().collect());

        let sim = compute_sonic_similarity_from_db(&conn, &[1]).expect("similarity");
        assert_eq!(sim.get(&1), Some(&100.0));
        assert!(sim[&2] > sim[&5]);

        let mixes = build_offline_daily_mixes_from_db(&conn, 2, 4, 20450).expect("daily mixes");
        assert_eq!(mixes.analyzed_count, 8);
        assert_eq!(mixes.mixes.len(), 2);
        assert_ne!(mixes.mixes[0].title, mixes.mixes[1].title);
        assert_eq!(
            mixes.mixes[0].resolved_tracks.iter().map(|t| t.id).collect::<Vec<_>>(),
            mixes.mixes[0].track_ids
        );

        // Failed sentinel row is excluded from unanalyzed_count and analyzed_count.
        conn.execute(
            "INSERT INTO tracks (id, path, title, artist, source_type) VALUES (99, '/music/broken.flac', 'Broken', 'Artist X', 'local')",
            [],
        )
        .expect("insert broken track");
        assert_eq!(query_audio_analysis_stats(&conn).expect("stats").unanalyzed_count, 1);
        mark_track_audio_analysis_failed(&conn, 99).expect("mark failed");
        let after_fail = query_audio_analysis_stats(&conn).expect("stats after fail");
        assert_eq!(after_fail.analyzed_count, 8);
        assert_eq!(after_fail.unanalyzed_count, 0);
    }

    #[test]
    fn track_radio_backfills_metadata_when_library_is_partially_or_not_analyzed() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        init_schema(&conn).expect("init schema");

        // Insert 12 local tracks; only 3 are acoustically analyzed.
        let mut calm = [-0.5f32; FEATURE_COUNT];
        calm[0] = -0.2;
        seed_db_with_tracks(
            &conn,
            &[
                (1, "Seed Synth", "Artist A", calm),
                (2, "Acoustic Peer 1", "Artist B", calm),
                (3, "Acoustic Peer 2", "Artist C", calm),
            ],
        );
        conn.execute(
            "UPDATE tracks SET album = 'Seed Album', metadata_json = ?1 WHERE id = 1",
            [r#"{"genre":"Synthwave","year":2022,"bpm":118}"#],
        )
        .expect("update seed meta");

        for id in 4..=12i64 {
            let genre = if id <= 8 { "Synthwave" } else { "Classical" };
            let artist = format!("Artist {}", (b'D' + ((id - 4) as u8)) as char);
            let meta = format!(r#"{{"genre":"{}","year":2021,"bpm":120}}"#, genre);
            conn.execute(
                "INSERT INTO tracks (id, path, title, artist, album, source_type, metadata_json) VALUES (?1, ?2, ?3, ?4, ?5, 'local', ?6)",
                params![id, format!("/music/{id}.flac"), format!("Track {id}"), artist, format!("Album {id}"), meta],
            )
            .expect("insert unanalyzed track");
        }

        // Request 10 tracks: should return 2 acoustic peers first + 8 metadata backfills, prioritizing Synthwave.
        let hybrid = build_track_radio_from_db(&conn, &[1], 10, RadioMode::Flow).expect("hybrid radio");
        assert_eq!(hybrid.tracks.len(), 10);
        assert_eq!(hybrid.acoustic_count, 2);
        assert_eq!(hybrid.fallback_count, 8);
        assert_eq!(hybrid.resolved_tracks.len(), 10);
        assert_eq!(hybrid.tracks[0].source, "acoustic");
        assert_eq!(hybrid.tracks[1].source, "acoustic");
        assert_eq!(hybrid.tracks[2].source, "metadata");

        // All 5 Synthwave unanalyzed tracks (4..=8) must appear before Classical tracks (9..=12).
        let first_five_meta: HashSet<i64> = hybrid
            .tracks
            .iter()
            .skip(2)
            .take(5)
            .map(|t| t.track_id)
            .collect();
        assert_eq!(first_five_meta, [4, 5, 6, 7, 8].into_iter().collect());

        // Seed 4 has no audio analysis at all; radio still works immediately via metadata fallback.
        let meta_only = build_track_radio_from_db(&conn, &[4], 8, RadioMode::Flow).expect("meta radio");
        assert_eq!(meta_only.tracks.len(), 8);
        assert_eq!(meta_only.acoustic_count, 0);
        assert_eq!(meta_only.fallback_count, 8);
        assert_eq!(meta_only.resolved_tracks.len(), 8);
    }
}
