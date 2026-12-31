use std::collections::{HashMap, HashSet, VecDeque};

pub const ANALYSIS_SAMPLE_RATE: u32 = 22_050;
pub const FEATURE_COUNT: usize = 23;
pub const FEATURES_VERSION: u16 = 2;
pub const FAILED_FEATURES_VERSION: i64 = -1;

// Cap per-track decoding to 6 minutes at 22.05 kHz so long live tracks or mixes do not stall scans.
#[cfg(feature = "audio-analysis")]
const MAX_ANALYSIS_SAMPLES: usize = 6 * 60 * ANALYSIS_SAMPLE_RATE as usize;

// Faster 90-second cap for interactive on-demand seed analysis when starting Track Radio.
#[cfg(feature = "audio-analysis")]
const FAST_SEED_MAX_SAMPLES: usize = 90 * ANALYSIS_SAMPLE_RATE as usize;

#[cfg(feature = "audio-analysis")]
const PUSH_CHUNK_SIZE: usize = 16_384;

// Same diagonal weights as bliss-audio FeaturesVersion::Version2 (sqrt applied for weighted Euclidean L2).
const SQRT_FEATURE_WEIGHTS: [f32; FEATURE_COUNT] = [
    0.5, // sqrt(0.25) tempo
    1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, // zcr, spectral, loudness
    0.480_384_47, 0.480_384_47, 0.480_384_47, 0.480_384_47, 0.480_384_47, 0.480_384_47,
    0.480_384_47, 0.480_384_47, 0.480_384_47, 0.480_384_47, 0.480_384_47, 0.480_384_47,
    0.480_384_47, // sqrt(3 / 13) chroma1..chroma13
];

#[derive(Debug, Clone, PartialEq)]
pub struct ExtractedAudioFeatures {
    pub features_version: u16,
    pub vector: [f32; FEATURE_COUNT],
    pub tempo_bpm: Option<f64>,
    pub energy: f64,
    pub brightness: f64,
    pub noisiness: f64,
    pub valence: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadioMode {
    Closest,
    Flow,
}

impl RadioMode {
    pub fn from_opt_str(s: Option<&str>) -> Self {
        match s.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("closest") | Some("similar") => Self::Closest,
            _ => Self::Flow,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RadioCandidate {
    pub track_id: i64,
    pub artist_key: String,
    pub vector: [f32; FEATURE_COUNT],
    pub play_count: i64,
    pub avg_completion: Option<f64>,
    pub last_played_secs_ago: Option<i64>,
    pub is_liked: bool,
}

pub fn is_audio_analysis_available() -> bool {
    cfg!(feature = "audio-analysis")
}

pub fn project_scalars(v: &[f32; FEATURE_COUNT]) -> (Option<f64>, f64, f64, f64, f64) {
    let tempo_norm = v[0];
    // bliss-audio BPMDesc returns -1.0 when no beats were detected, otherwise linear in [0, 206] BPM.
    let tempo_bpm = if tempo_norm <= -0.999 || !tempo_norm.is_finite() {
        None
    } else {
        let bpm = (((tempo_norm as f64) + 1.0) * 0.5 * 206.0).clamp(20.0, 240.0);
        Some((bpm * 10.0).round() / 10.0)
    };

    let unit = |x: f32| (((x as f64) + 1.0) * 0.5).clamp(0.0, 1.0);
    let loudness = unit(v[8]);
    let centroid = unit(v[2]);
    let flatness = unit(v[6]);
    let zcr = unit(v[1]);

    let energy = ((loudness * 0.75 + centroid * 0.25) * 100.0).clamp(0.0, 100.0);
    let brightness = (centroid * 100.0).clamp(0.0, 100.0);
    let noisiness = ((flatness * 0.6 + zcr * 0.4) * 100.0).clamp(0.0, 100.0);
    // Chroma7 (v[16]) = major triad ratio, Chroma8 (v[17]) = minor triad ratio.
    let valence = ((0.5 + ((v[16] as f64) - (v[17] as f64)) * 0.5) * 100.0).clamp(0.0, 100.0);

    let round1 = |x: f64| (x * 10.0).round() / 10.0;
    (
        tempo_bpm,
        round1(energy),
        round1(brightness),
        round1(noisiness),
        round1(valence),
    )
}

pub fn vector_to_blob(v: &[f32; FEATURE_COUNT]) -> Vec<u8> {
    let mut out = Vec::with_capacity(FEATURE_COUNT * 4);
    for &f in v {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

pub fn blob_to_vector(blob: &[u8]) -> Option<[f32; FEATURE_COUNT]> {
    if blob.len() != FEATURE_COUNT * 4 {
        return None;
    }
    let mut out = [0.0f32; FEATURE_COUNT];
    for (i, chunk) in blob.chunks_exact(4).enumerate() {
        let val = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if !val.is_finite() {
            return None;
        }
        out[i] = val;
    }
    Some(out)
}

pub fn weighted_vector(v: &[f32; FEATURE_COUNT]) -> [f32; FEATURE_COUNT] {
    let mut out = [0.0f32; FEATURE_COUNT];
    for i in 0..FEATURE_COUNT {
        out[i] = v[i] * SQRT_FEATURE_WEIGHTS[i];
    }
    out
}

fn sq_dist(a: &[f32; FEATURE_COUNT], b: &[f32; FEATURE_COUNT]) -> f32 {
    let mut sum = 0.0f32;
    for i in 0..FEATURE_COUNT {
        let d = a[i] - b[i];
        sum += d * d;
    }
    sum
}

pub fn tuned_distance(a: &[f32; FEATURE_COUNT], b: &[f32; FEATURE_COUNT]) -> f32 {
    let wa = weighted_vector(a);
    let wb = weighted_vector(b);
    sq_dist(&wa, &wb).sqrt()
}

pub fn distance_to_similarity(mean_distance: f32) -> f32 {
    if !mean_distance.is_finite() || mean_distance <= 0.0 {
        return 100.0;
    }
    let sim = 100.0 * (-mean_distance * 0.75).exp();
    (sim.clamp(0.0, 100.0) * 10.0).round() / 10.0
}

#[cfg(feature = "audio-analysis")]
pub fn extract_features_from_mono_22k(samples: &[f32]) -> Result<ExtractedAudioFeatures, String> {
    let mut analyzer =
        bliss_audio::Analyzer::new().map_err(|e| format!("Failed to create analyzer: {}", e))?;
    let capped = if samples.len() > MAX_ANALYSIS_SAMPLES {
        &samples[..MAX_ANALYSIS_SAMPLES]
    } else {
        samples
    };
    for chunk in capped.chunks(PUSH_CHUNK_SIZE) {
        analyzer
            .push(chunk)
            .map_err(|e| format!("Audio analysis chunk failed: {}", e))?;
    }
    let analysis = analyzer
        .finish()
        .map_err(|e| format!("Audio analysis finish failed: {}", e))?;
    let raw = analysis.as_vec();
    let vector: [f32; FEATURE_COUNT] = raw
        .try_into()
        .map_err(|_| "Unexpected acoustic feature vector length".to_string())?;
    let (tempo_bpm, energy, brightness, noisiness, valence) = project_scalars(&vector);
    Ok(ExtractedAudioFeatures {
        features_version: FEATURES_VERSION,
        vector,
        tempo_bpm,
        energy,
        brightness,
        noisiness,
        valence,
    })
}

#[cfg(not(feature = "audio-analysis"))]
pub fn extract_features_from_mono_22k(_samples: &[f32]) -> Result<ExtractedAudioFeatures, String> {
    Err("Audio analysis feature is disabled in this build".to_string())
}

/// Lightweight integer-ratio mono decimator for exact multiples of 22,050 Hz (44.1 / 88.2 / 176.4 kHz).
/// Uses a 3-tap binomial low-pass kernel `[0.25, 0.5, 0.25]` for 2:1 and box averaging for higher factors,
/// avoiding FFT resampler overhead on ~90% of local music libraries.
struct FastDecimator<I> {
    inner: I,
    factor: usize,
    prev: f32,
}

impl<I: Iterator<Item = f32>> FastDecimator<I> {
    fn new(inner: I, factor: usize) -> Self {
        Self {
            inner,
            factor: factor.max(1),
            prev: 0.0,
        }
    }
}

impl<I: Iterator<Item = f32>> Iterator for FastDecimator<I> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.factor == 1 {
            return self.inner.next();
        }
        if self.factor == 2 {
            let a = self.inner.next()?;
            let b = self.inner.next().unwrap_or(a);
            let out = 0.25 * self.prev + 0.5 * a + 0.25 * b;
            self.prev = b;
            return Some(out);
        }
        let mut sum = self.inner.next()?;
        let mut count = 1usize;
        for _ in 1..self.factor {
            if let Some(s) = self.inner.next() {
                sum += s;
                count += 1;
            } else {
                break;
            }
        }
        Some(sum / count as f32)
    }
}

#[cfg(feature = "audio-analysis")]
fn feed_analyzer_stream<I: Iterator<Item = f32>>(
    iter: I,
    max_samples: usize,
) -> Result<ExtractedAudioFeatures, String> {
    let mut analyzer =
        bliss_audio::Analyzer::new().map_err(|e| format!("Failed to create analyzer: {}", e))?;
    let mut buf = Vec::with_capacity(PUSH_CHUNK_SIZE);
    let mut total_samples = 0usize;

    for sample in iter {
        buf.push(sample);
        total_samples += 1;
        if buf.len() >= PUSH_CHUNK_SIZE {
            analyzer
                .push(&buf)
                .map_err(|e| format!("Audio analysis push failed: {}", e))?;
            buf.clear();
        }
        if total_samples >= max_samples {
            break;
        }
    }
    if !buf.is_empty() {
        analyzer
            .push(&buf)
            .map_err(|e| format!("Audio analysis push failed: {}", e))?;
    }
    if total_samples < ANALYSIS_SAMPLE_RATE as usize {
        return Err("Track is too short for acoustic analysis (< 1 second)".to_string());
    }

    let analysis = analyzer
        .finish()
        .map_err(|e| format!("Audio analysis finish failed: {}", e))?;
    let raw = analysis.as_vec();
    let vector: [f32; FEATURE_COUNT] = raw
        .try_into()
        .map_err(|_| "Unexpected acoustic feature vector length".to_string())?;
    let (tempo_bpm, energy, brightness, noisiness, valence) = project_scalars(&vector);

    Ok(ExtractedAudioFeatures {
        features_version: FEATURES_VERSION,
        vector,
        tempo_bpm,
        energy,
        brightness,
        noisiness,
        valence,
    })
}

/// Decode a local track (Symphonia or Opus, including CUE sub-ranges) into 22,050 Hz mono PCM
/// and stream it incrementally into `bliss_audio::Analyzer` with bounded memory.
#[cfg(feature = "audio-analysis")]
pub fn analyze_track_audio(path: &str) -> Result<ExtractedAudioFeatures, String> {
    analyze_track_audio_with_cap(path, MAX_ANALYSIS_SAMPLES)
}

/// Fast on-demand analysis capped at 90 seconds for responsive Track Radio startup.
#[cfg(feature = "audio-analysis")]
pub fn analyze_track_audio_fast(path: &str) -> Result<ExtractedAudioFeatures, String> {
    analyze_track_audio_with_cap(path, FAST_SEED_MAX_SAMPLES)
}

#[cfg(feature = "audio-analysis")]
pub fn analyze_track_audio_with_cap(
    path: &str,
    max_samples: usize,
) -> Result<ExtractedAudioFeatures, String> {
    use std::num::NonZero;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicU32};
    use std::sync::Arc;

    use rodio::Source;

    use super::mod_types::{DecodedSource, ReadySource};
    use super::opus::OpusSource;
    use super::resampler::RubatoResampler;
    use super::symphonia::SymphoniaSource;

    let volume = Arc::new(AtomicU32::new(1.0f32.to_bits()));
    let rg_disabled = Arc::new(AtomicBool::new(false));
    let skip_silence_disabled = Arc::new(AtomicBool::new(false));
    let (event_tx, _event_rx) = crossbeam::channel::bounded(4);
    let (_seek_tx, seek_rx) = crossbeam::channel::bounded(1);
    let (_repeat_tx, repeat_one_rx) = crossbeam::channel::bounded(1);
    let mono = NonZero::new(1).unwrap();

    let is_opus = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("opus"));

    let decoded = if is_opus {
        let (_seek_tx2, seek_rx2) = crossbeam::channel::bounded(1);
        let (_repeat_tx2, repeat_one_rx2) = crossbeam::channel::bounded(1);
        match OpusSource::open(
            path,
            None,
            seek_rx2,
            repeat_one_rx2,
            event_tx.clone(),
            0,
            Arc::clone(&volume),
            Arc::clone(&rg_disabled),
            mono,
        ) {
            Ok(src) => DecodedSource::Opus(src),
            Err(_) => DecodedSource::Symphonia(
                SymphoniaSource::open(
                    path,
                    None,
                    seek_rx,
                    repeat_one_rx,
                    event_tx,
                    0,
                    volume,
                    rg_disabled,
                    skip_silence_disabled,
                    mono,
                )
                .map_err(|e| format!("Failed to decode '{}': {}", path, e))?,
            ),
        }
    } else {
        DecodedSource::Symphonia(
            SymphoniaSource::open(
                path,
                None,
                seek_rx,
                repeat_one_rx,
                event_tx,
                0,
                volume,
                rg_disabled,
                skip_silence_disabled,
                mono,
            )
            .map_err(|e| format!("Failed to decode '{}': {}", path, e))?,
        )
    };

    let target_rate = NonZero::new(ANALYSIS_SAMPLE_RATE).unwrap();
    let src_rate = decoded.sample_rate().get();
    if src_rate == ANALYSIS_SAMPLE_RATE {
        feed_analyzer_stream(decoded, max_samples)
    } else if src_rate > ANALYSIS_SAMPLE_RATE && src_rate % ANALYSIS_SAMPLE_RATE == 0 {
        let factor = (src_rate / ANALYSIS_SAMPLE_RATE) as usize;
        feed_analyzer_stream(FastDecimator::new(decoded, factor), max_samples)
    } else {
        let resampled = ReadySource::Resampled(RubatoResampler::new(decoded, target_rate)?);
        feed_analyzer_stream(resampled, max_samples)
    }
}

#[cfg(not(feature = "audio-analysis"))]
pub fn analyze_track_audio(_path: &str) -> Result<ExtractedAudioFeatures, String> {
    Err("Audio analysis feature is disabled in this build".to_string())
}

#[cfg(not(feature = "audio-analysis"))]
pub fn analyze_track_audio_fast(_path: &str) -> Result<ExtractedAudioFeatures, String> {
    Err("Audio analysis feature is disabled in this build".to_string())
}

/// Build an adaptive diagonal Mahalanobis metric for 1+ seed vectors.
/// Blends bliss-audio's tuned weights with inverse-variance weights on multi-seed pools.
#[cfg(feature = "audio-analysis")]
pub fn compute_seed_distances(
    seed_vectors: &[&[f32; FEATURE_COUNT]],
    candidates: &[(i64, [f32; FEATURE_COUNT])],
) -> Vec<(i64, f32)> {
    use bliss_audio::playlist::{variance_based_weight_matrix, BuiltinMetric, Metric};
    use bliss_audio::{Analysis, FeaturesVersion};
    use ndarray::Array1;

    if seed_vectors.is_empty() || candidates.is_empty() {
        return Vec::new();
    }

    let seed_analyses: Vec<Analysis> = seed_vectors
        .iter()
        .filter_map(|v| Analysis::new(v.to_vec(), FeaturesVersion::Version2).ok())
        .collect();
    if seed_analyses.is_empty() {
        return Vec::new();
    }
    let seed_refs: Vec<&Analysis> = seed_analyses.iter().collect();

    let metric = if seed_analyses.len() >= 2 {
        let arrs: Vec<Array1<f32>> = seed_analyses.iter().map(|a| a.as_arr1()).collect();
        match variance_based_weight_matrix(&arrs) {
            Ok(var_m) => {
                // Blend tuned baseline with adaptive variance weights so one constant dimension cannot dominate.
                let tuned_m = FeaturesVersion::Version2.feature_weights();
                let blended = (&tuned_m * 0.55) + (&var_m * 0.45);
                BuiltinMetric::Weighted(blended)
            }
            Err(_) => BuiltinMetric::Tuned,
        }
    } else {
        BuiltinMetric::Tuned
    };

    let fitted = match metric.get_fitted_metric(&seed_refs) {
        Ok(f) => f,
        Err(_) => return Vec::new(),
    };
    let divisor = seed_refs.len() as f32;

    candidates
        .iter()
        .filter_map(|(id, vec)| {
            let cand = Analysis::new(vec.to_vec(), FeaturesVersion::Version2).ok()?;
            let dist = fitted.distance(&cand) / divisor;
            Some((*id, dist))
        })
        .collect()
}

#[cfg(not(feature = "audio-analysis"))]
pub fn compute_seed_distances(
    seed_vectors: &[&[f32; FEATURE_COUNT]],
    candidates: &[(i64, [f32; FEATURE_COUNT])],
) -> Vec<(i64, f32)> {
    if seed_vectors.is_empty() || candidates.is_empty() {
        return Vec::new();
    }
    let divisor = seed_vectors.len() as f32;
    candidates
        .iter()
        .map(|(id, vec)| {
            let dist: f32 = seed_vectors.iter().map(|s| tuned_distance(s, vec)).sum::<f32>() / divisor;
            (*id, dist)
        })
        .collect()
}

fn affinity_cost_multiplier(c: &RadioCandidate) -> f32 {
    let mut mult = 1.0f32;
    if c.is_liked {
        mult *= 0.90;
    }
    if let Some(comp) = c.avg_completion {
        if comp >= 0.75 {
            mult *= 0.92;
        } else if comp < 0.3 && c.play_count >= 2 {
            // Deprioritize frequently skipped tracks.
            mult *= 1.35;
        }
    }
    if let Some(secs) = c.last_played_secs_ago {
        if secs < 7_200 {
            // Avoid repeating tracks played in the last 2 hours.
            mult *= 1.40;
        } else if secs > 30 * 86_400 {
            // Light rediscovery boost for tracks unplayed in over 30 days.
            mult *= 0.93;
        }
    } else {
        // Gentle novelty boost for unplayed tracks.
        mult *= 0.96;
    }
    mult
}

/// Generate a sequenced radio track list (`(track_id, similarity_0_to_100)`) from 1+ seeds.
/// Enforces artist spacing and blends acoustic distance with listening affinity.
pub fn generate_radio_sequence(
    seed_vectors: &[&[f32; FEATURE_COUNT]],
    candidates: &[RadioCandidate],
    limit: usize,
    mode: RadioMode,
) -> Vec<(i64, f32)> {
    if seed_vectors.is_empty() || candidates.is_empty() || limit == 0 {
        return Vec::new();
    }

    let raw_pairs: Vec<(i64, [f32; FEATURE_COUNT])> =
        candidates.iter().map(|c| (c.track_id, c.vector)).collect();
    let base_dist_map: HashMap<i64, f32> = compute_seed_distances(seed_vectors, &raw_pairs)
        .into_iter()
        .collect();

    let mut remaining: Vec<usize> = (0..candidates.len()).collect();
    let mut recent_artists: VecDeque<String> = VecDeque::with_capacity(3);
    let mut out = Vec::with_capacity(limit.min(candidates.len()));

    let mut prev_vec: [f32; FEATURE_COUNT] = {
        let mut mean = [0.0f32; FEATURE_COUNT];
        for sv in seed_vectors {
            for i in 0..FEATURE_COUNT {
                mean[i] += sv[i];
            }
        }
        let inv = 1.0 / seed_vectors.len() as f32;
        for m in &mut mean {
            *m *= inv;
        }
        mean
    };

    while !remaining.is_empty() && out.len() < limit {
        let mut best_pos = 0usize;
        let mut best_cost = f32::INFINITY;
        let mut best_anchor_dist = 0.0f32;

        for (pos, &cand_idx) in remaining.iter().enumerate() {
            let cand = &candidates[cand_idx];
            let anchor_dist = base_dist_map
                .get(&cand.track_id)
                .copied()
                .unwrap_or_else(|| tuned_distance(&prev_vec, &cand.vector));

            let acoustic_dist = match mode {
                RadioMode::Closest => anchor_dist,
                RadioMode::Flow => {
                    // Blend previous-track continuity with seed anchor so flow stays smooth without drifting off-mood.
                    let step_dist = tuned_distance(&prev_vec, &cand.vector);
                    step_dist * 0.55 + anchor_dist * 0.45
                }
            };

            let mut cost = acoustic_dist * affinity_cost_multiplier(cand);
            if !cand.artist_key.is_empty() && recent_artists.contains(&cand.artist_key) {
                cost += 0.85;
            }

            if cost < best_cost {
                best_cost = cost;
                best_pos = pos;
                best_anchor_dist = anchor_dist;
            }
        }

        let chosen_idx = remaining.swap_remove(best_pos);
        let chosen = &candidates[chosen_idx];
        out.push((chosen.track_id, distance_to_similarity(best_anchor_dist)));
        prev_vec = chosen.vector;
        if !chosen.artist_key.is_empty() {
            if recent_artists.len() == 2 {
                recent_artists.pop_front();
            }
            recent_artists.push_back(chosen.artist_key.clone());
        }
    }

    out
}

/// Deterministic seeded SplitMix64 PRNG for repeatable daily K-means++ clustering.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }
}

/// Cluster tracks into `k` sonic mood groups using deterministic K-means++ on weighted 23-D vectors.
pub fn kmeans_plus_plus_clusters(
    items: &[(i64, [f32; FEATURE_COUNT])],
    k: usize,
    seed: u64,
) -> Vec<Vec<i64>> {
    if items.is_empty() || k == 0 {
        return Vec::new();
    }
    let k = k.min(items.len());
    if k == 1 {
        return vec![items.iter().map(|(id, _)| *id).collect()];
    }

    let weighted: Vec<[f32; FEATURE_COUNT]> = items.iter().map(|(_, v)| weighted_vector(v)).collect();
    let mut rng = SplitMix64(seed ^ 0xA5A5_5A5A_1234_5678);

    let mut centroids: Vec<[f32; FEATURE_COUNT]> = Vec::with_capacity(k);
    let first_idx = (rng.next_u64() as usize) % weighted.len();
    centroids.push(weighted[first_idx]);

    let mut min_dists = vec![f32::INFINITY; weighted.len()];
    for _ in 1..k {
        let last_c = centroids.last().unwrap();
        let mut total_sq = 0.0f32;
        for (i, w) in weighted.iter().enumerate() {
            let d = sq_dist(w, last_c);
            if d < min_dists[i] {
                min_dists[i] = d;
            }
            total_sq += min_dists[i];
        }

        let next_idx = if total_sq <= f32::EPSILON {
            (rng.next_u64() as usize) % weighted.len()
        } else {
            let mut target = rng.next_f32() * total_sq;
            let mut chosen = weighted.len() - 1;
            for (i, &d) in min_dists.iter().enumerate() {
                target -= d;
                if target <= 0.0 {
                    chosen = i;
                    break;
                }
            }
            chosen
        };
        centroids.push(weighted[next_idx]);
    }

    let mut assignments = vec![0usize; weighted.len()];
    for _ in 0..25 {
        let mut changed = false;
        for (i, w) in weighted.iter().enumerate() {
            let mut best_c = 0usize;
            let mut best_d = f32::INFINITY;
            for (c_idx, c) in centroids.iter().enumerate() {
                let d = sq_dist(w, c);
                if d < best_d {
                    best_d = d;
                    best_c = c_idx;
                }
            }
            if assignments[i] != best_c {
                assignments[i] = best_c;
                changed = true;
            }
        }

        let mut sums = vec![[0.0f32; FEATURE_COUNT]; k];
        let mut counts = vec![0usize; k];
        for (i, &c_idx) in assignments.iter().enumerate() {
            counts[c_idx] += 1;
            for dim in 0..FEATURE_COUNT {
                sums[c_idx][dim] += weighted[i][dim];
            }
        }

        for c_idx in 0..k {
            if counts[c_idx] > 0 {
                let inv = 1.0 / counts[c_idx] as f32;
                for dim in 0..FEATURE_COUNT {
                    centroids[c_idx][dim] = sums[c_idx][dim] * inv;
                }
            }
        }

        if !changed {
            break;
        }
    }

    let mut clusters: Vec<Vec<i64>> = vec![Vec::new(); k];
    for (i, &c_idx) in assignments.iter().enumerate() {
        clusters[c_idx].push(items[i].0);
    }
    clusters.retain(|c| !c.is_empty());
    clusters.sort_by(|a, b| b.len().cmp(&a.len()));
    clusters
}

pub fn label_sonic_cluster(
    centroid: &[f32; FEATURE_COUNT],
    used_titles: &mut HashSet<String>,
    index: usize,
) -> (String, String, Vec<String>) {
    let (tempo_bpm, energy, brightness, noisiness, valence) = project_scalars(centroid);
    let bpm = tempo_bpm.unwrap_or(105.0);

    let candidates: &[(&str, &str, bool)] = &[
        (
            "High-Energy Drive",
            "Fast tempo and punchy dynamics",
            energy >= 66.0 && bpm >= 118.0,
        ),
        (
            "Bright & Upbeat",
            "Lively harmonic lift and crisp timbre",
            brightness >= 56.0 && valence >= 52.0,
        ),
        (
            "Late-Night & Deep",
            "Darker tones with mellow energy",
            energy <= 52.0 && brightness <= 48.0,
        ),
        (
            "Warm & Mellow",
            "Smooth low-noise textures for relaxed listening",
            energy <= 56.0 && noisiness <= 46.0,
        ),
        (
            "Rhythmic Groove",
            "Steady pulse with balanced brightness",
            bpm >= 100.0 && bpm <= 130.0 && energy >= 50.0,
        ),
        (
            "Raw & Textured",
            "Gritty percussion and dense upper harmonics",
            noisiness >= 54.0,
        ),
    ];

    let mut tags = Vec::new();
    if let Some(b) = tempo_bpm {
        tags.push(format!("{} BPM", b.round() as i64));
    }
    if energy >= 65.0 {
        tags.push("High Energy".to_string());
    } else if energy <= 45.0 {
        tags.push("Mellow".to_string());
    }
    if brightness >= 58.0 {
        tags.push("Bright".to_string());
    } else if brightness <= 42.0 {
        tags.push("Warm".to_string());
    }
    if valence >= 56.0 {
        tags.push("Major Lift".to_string());
    } else if valence <= 44.0 {
        tags.push("Moody".to_string());
    }
    if tags.len() > 3 {
        tags.truncate(3);
    }

    for &(title, subtitle, matched) in candidates {
        if matched && !used_titles.contains(title) {
            used_titles.insert(title.to_string());
            return (title.to_string(), subtitle.to_string(), tags);
        }
    }

    let fallback = format!("Sonic Mix {}", index + 1);
    used_titles.insert(fallback.clone());
    (
        fallback,
        "Matched by tempo, timbre, and harmony".to_string(),
        tags,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_wave(freq_hz: f32, amp: f32, seconds: usize) -> Vec<f32> {
        let len = seconds * ANALYSIS_SAMPLE_RATE as usize;
        (0..len)
            .map(|i| {
                let t = i as f32 / ANALYSIS_SAMPLE_RATE as f32;
                let beat_env = 0.65 + 0.35 * (2.0 * std::f32::consts::PI * 2.0 * t).sin();
                amp * beat_env
                    * ((2.0 * std::f32::consts::PI * freq_hz * t).sin() * 0.7
                        + (2.0 * std::f32::consts::PI * (freq_hz * 1.5) * t).sin() * 0.3)
            })
            .collect()
    }

    #[test]
    fn blob_round_trip_preserves_vector() {
        let mut v = [0.0f32; FEATURE_COUNT];
        for (i, slot) in v.iter_mut().enumerate() {
            *slot = (i as f32 - 11.0) / 11.0;
        }
        let blob = vector_to_blob(&v);
        assert_eq!(blob.len(), FEATURE_COUNT * 4);
        assert_eq!(blob_to_vector(&blob), Some(v));
        assert_eq!(blob_to_vector(&[0u8; 10]), None);
    }

    #[test]
    #[cfg(feature = "audio-analysis")]
    fn extracts_bliss_features_from_synthetic_pcm() {
        let mellow = synthetic_wave(220.0, 0.25, 4);
        let bright = synthetic_wave(1760.0, 0.85, 4);

        let f_mellow = extract_features_from_mono_22k(&mellow).expect("mellow analysis");
        let f_bright = extract_features_from_mono_22k(&bright).expect("bright analysis");

        assert_eq!(f_mellow.features_version, FEATURES_VERSION);
        assert!(f_bright.brightness > f_mellow.brightness);
        assert!(f_bright.energy > f_mellow.energy);
    }

    #[test]
    fn kmeans_plus_plus_separates_distinct_mood_clusters() {
        let mut a = [-0.7f32; FEATURE_COUNT];
        a[8] = -0.6;
        let mut b = [0.7f32; FEATURE_COUNT];
        b[8] = 0.8;

        let items = vec![
            (1, a),
            (2, a),
            (3, a),
            (10, b),
            (11, b),
            (12, b),
        ];
        let clusters = kmeans_plus_plus_clusters(&items, 2, 42);
        assert_eq!(clusters.len(), 2);

        let sets: Vec<HashSet<i64>> = clusters
            .into_iter()
            .map(|c| c.into_iter().collect())
            .collect();
        let group_a: HashSet<i64> = [1, 2, 3].into_iter().collect();
        let group_b: HashSet<i64> = [10, 11, 12].into_iter().collect();
        assert!(sets.contains(&group_a));
        assert!(sets.contains(&group_b));
    }

    #[test]
    fn radio_sequence_orders_by_similarity_and_spaces_same_artist() {
        let seed = [0.2f32; FEATURE_COUNT];
        let near_a1 = [0.21f32; FEATURE_COUNT];
        let near_a2 = [0.22f32; FEATURE_COUNT];
        let near_b = [0.25f32; FEATURE_COUNT];
        let far_c = [-0.9f32; FEATURE_COUNT];

        let candidates = vec![
            RadioCandidate {
                track_id: 1,
                artist_key: "artist a".into(),
                vector: near_a1,
                play_count: 1,
                avg_completion: Some(0.95),
                last_played_secs_ago: Some(86_400),
                is_liked: false,
            },
            RadioCandidate {
                track_id: 2,
                artist_key: "artist a".into(),
                vector: near_a2,
                play_count: 1,
                avg_completion: Some(0.95),
                last_played_secs_ago: Some(86_400),
                is_liked: false,
            },
            RadioCandidate {
                track_id: 3,
                artist_key: "artist b".into(),
                vector: near_b,
                play_count: 1,
                avg_completion: Some(0.95),
                last_played_secs_ago: Some(86_400),
                is_liked: false,
            },
            RadioCandidate {
                track_id: 4,
                artist_key: "artist c".into(),
                vector: far_c,
                play_count: 1,
                avg_completion: Some(0.95),
                last_played_secs_ago: Some(86_400),
                is_liked: false,
            },
        ];

        let seq = generate_radio_sequence(&[&seed], &candidates, 4, RadioMode::Closest);
        let ids: Vec<i64> = seq.iter().map(|(id, _)| *id).collect();
        // Track 1 (Artist A) is closest, then Artist B (Track 3) must space before Artist A (Track 2), and Far C (Track 4) is last.
        assert_eq!(ids[0], 1);
        assert_eq!(ids[1], 3);
        assert_eq!(ids[2], 2);
        assert_eq!(ids[3], 4);
        assert!(seq[0].1 > seq[3].1);
    }

    #[test]
    fn fast_decimator_halves_44k_and_preserves_sine_energy() {
        let src_rate = 44_100.0f32;
        let samples_44k: Vec<f32> = (0..44_100)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / src_rate).sin())
            .collect();
        let decimated: Vec<f32> = FastDecimator::new(samples_44k.into_iter(), 2).collect();
        assert_eq!(decimated.len(), 22_050);

        let rms = (decimated.iter().map(|s| s * s).sum::<f32>() / decimated.len() as f32).sqrt();
        // A unit sine has RMS ~0.707; 3-tap binomial filter at 440 Hz / 44.1 kHz attenuates < 1%.
        assert!(rms > 0.69 && rms < 0.72, "unexpected decimated RMS: {}", rms);
    }
}
