//! On-demand Spek-style audio spectrogram generator (pure Rust, zero extra crates).
//!
//! Decodes a local audio file via Audion's native Symphonia/Opus decoders,
//! captures evenly-spaced Hann-windowed 2048-sample frames across the track,
//! runs an in-place radix-2 Cooley-Tukey FFT, maps bins linearly from 0 Hz to
//! Nyquist (ideal for spotting lossy cutoff shelves in transcoded FLACs), and
//! returns quantized dBFS intensity bytes for canvas rendering.

use std::f32::consts::PI;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::Arc;

use rodio::Source;
use serde::Serialize;

use crate::audio::opus::OpusSource;
use crate::audio::symphonia::SymphoniaSource;

const FFT_SIZE: usize = 2048;
const HALF_FFT: usize = FFT_SIZE / 2;
const MIN_DB: f32 = -120.0;
const MAX_DB: f32 = 0.0;
const MAX_DECODE_FRAMES: usize = 48_000 * 60 * 30; // Safety cap: 30 min @ 48 kHz

#[derive(Debug, Clone, Serialize)]
pub struct SpectrogramData {
    pub width: usize,
    pub height: usize,
    pub sample_rate: u32,
    pub nyquist_hz: u32,
    pub duration_secs: f64,
    pub min_db: f32,
    pub max_db: f32,
    /// Estimated sustained high-frequency cutoff (Hz), when detectable.
    pub estimated_cutoff_hz: Option<u32>,
    /// Row-major quantized dBFS values `[row * width + col]` in `0..=255`.
    /// Row 0 is 0 Hz (bottom), row `height - 1` is Nyquist (top).
    pub bins: Vec<u8>,
}

/// In-place iterative radix-2 Cooley-Tukey FFT. `re.len()` and `im.len()` must be a power of 2.
fn fft_in_place(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);

    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    // Butterfly stages
    let mut len = 2usize;
    while len <= n {
        let half = len / 2;
        let angle_step = -2.0 * PI / (len as f32);
        for start in (0..n).step_by(len) {
            for k in 0..half {
                let angle = angle_step * (k as f32);
                let (wr, wi) = (angle.cos(), angle.sin());
                let i1 = start + k;
                let i2 = i1 + half;
                let tr = wr * re[i2] - wi * im[i2];
                let ti = wr * im[i2] + wi * re[i2];
                re[i2] = re[i1] - tr;
                im[i2] = im[i1] - ti;
                re[i1] += tr;
                im[i1] += ti;
            }
        }
        len <<= 1;
    }
}

fn build_hann_window(size: usize) -> Vec<f32> {
    (0..size)
        .map(|i| 0.5 * (1.0 - (2.0 * PI * (i as f32) / ((size - 1) as f32)).cos()))
        .collect()
}

/// Convert a single Hann-windowed mono frame into `height` linear-frequency dBFS rows (max-pooled).
fn compute_column_db(frame: &[f32], window: &[f32], height: usize) -> Vec<f32> {
    let mut re = vec![0.0f32; FFT_SIZE];
    let mut im = vec![0.0f32; FFT_SIZE];

    // Window energy compensation (~2.0 for Hann) so full-scale sine reads near 0 dBFS.
    let norm = 2.0 / (FFT_SIZE as f32 * 0.5);
    for i in 0..FFT_SIZE {
        re[i] = frame[i] * window[i];
    }

    fft_in_place(&mut re, &mut im);

    let mut col = vec![MIN_DB; height];
    for row in 0..height {
        let b0 = row * HALF_FFT / height;
        let b1 = ((row + 1) * HALF_FFT / height).max(b0 + 1).min(HALF_FFT);
        let mut max_mag = 0.0f32;
        for bin in b0..b1 {
            let mag = (re[bin] * re[bin] + im[bin] * im[bin]).sqrt() * norm;
            if mag > max_mag {
                max_mag = mag;
            }
        }
        let db = if max_mag > 1e-9 {
            20.0 * max_mag.log10()
        } else {
            MIN_DB
        };
        col[row] = db.clamp(MIN_DB, MAX_DB);
    }
    col
}

fn quantize_db(db: f32) -> u8 {
    let t = ((db - MIN_DB) / (MAX_DB - MIN_DB)).clamp(0.0, 1.0);
    (t * 255.0).round() as u8
}

/// Heuristic: scan downward from Nyquist across non-silent columns to find the highest
/// frequency row whose mean energy stays above `-92 dBFS`.
fn estimate_cutoff_hz(columns_db: &[Vec<f32>], height: usize, nyquist_hz: u32) -> Option<u32> {
    if columns_db.is_empty() || height == 0 {
        return None;
    }

    // Ignore near-silent columns (intros/outros) when estimating cutoff.
    let active_cols: Vec<&Vec<f32>> = columns_db
        .iter()
        .filter(|col| col.iter().take(height / 2).any(|&db| db > -70.0))
        .collect();

    if active_cols.is_empty() {
        return None;
    }

    let threshold_db = -92.0f32;
    for row in (0..height).rev() {
        let mean_db: f32 =
            active_cols.iter().map(|col| col[row]).sum::<f32>() / (active_cols.len() as f32);
        if mean_db > threshold_db {
            let frac = ((row + 1) as f32) / (height as f32);
            return Some((frac * nyquist_hz as f32).round() as u32);
        }
    }
    None
}

fn collect_mono_windows<S: Source<Item = f32>>(
    src: &mut S,
    width: usize,
    height: usize,
) -> SpectrogramData {
    let sample_rate = src.sample_rate().get().max(1);
    let channels = (src.channels().get() as usize).clamp(1, 8);
    let nyquist_hz = sample_rate / 2;

    // Decode into evenly spaced candidate windows across the full track.
    // We keep up to `width` rolling columns by reading sequential chunks and downsampling
    // afterwards when total length isn't known upfront.
    let mut all_frames: Vec<Vec<f32>> = Vec::with_capacity(width * 2);
    let mut current_frame: Vec<f32> = Vec::with_capacity(FFT_SIZE);
    let mut sample_buf = vec![0.0f32; channels];
    let mut total_frames = 0usize;

    // Initial stride: target ~12 windows per second for short tracks, dynamically doubled
    // whenever we exceed 2x `width` windows so memory stays tightly bounded.
    let max_stored = width.saturating_mul(2).max(width);
    let mut stride_frames = ((sample_rate as usize) / 12).max(FFT_SIZE);
    let mut next_capture_at = 0usize;
    let mut capturing = false;

    loop {
        let mut filled = 0usize;
        for slot in sample_buf.iter_mut() {
            match src.next() {
                Some(s) => {
                    *slot = s;
                    filled += 1;
                }
                None => break,
            }
        }
        if filled < channels {
            break;
        }

        if total_frames >= MAX_DECODE_FRAMES {
            break;
        }

        if !capturing && total_frames >= next_capture_at {
            capturing = true;
            current_frame.clear();
        }

        if capturing {
            let mono: f32 = sample_buf.iter().copied().sum::<f32>() / (channels as f32);
            current_frame.push(mono);
            if current_frame.len() >= FFT_SIZE {
                all_frames.push(std::mem::replace(&mut current_frame, Vec::with_capacity(FFT_SIZE)));
                capturing = false;
                next_capture_at = total_frames + stride_frames;

                // Bound memory: thin stored frames and double capture stride.
                if all_frames.len() >= max_stored {
                    let mut thinned = Vec::with_capacity(all_frames.len() / 2 + 1);
                    for (idx, f) in all_frames.drain(..).enumerate() {
                        if idx % 2 == 0 {
                            thinned.push(f);
                        }
                    }
                    all_frames = thinned;
                    stride_frames = stride_frames.saturating_mul(2);
                    next_capture_at = total_frames + stride_frames;
                }
            }
        }

        total_frames += 1;
    }

    // Include partial trailing frame only if track is shorter than one FFT window.
    if all_frames.is_empty() && !current_frame.is_empty() {
        current_frame.resize(FFT_SIZE, 0.0);
        all_frames.push(current_frame);
    }

    let window = build_hann_window(FFT_SIZE);
    let cols_count = all_frames.len().min(width);
    let mut columns_db: Vec<Vec<f32>> = Vec::with_capacity(cols_count);

    if cols_count > 0 {
        for col_idx in 0..cols_count {
            let src_idx = if cols_count == 1 {
                0
            } else {
                col_idx * (all_frames.len() - 1) / (cols_count - 1)
            };
            columns_db.push(compute_column_db(&all_frames[src_idx], &window, height));
        }
    }

    let actual_width = columns_db.len().max(1);
    let mut bins = vec![0u8; height * actual_width];
    for (col_idx, col) in columns_db.iter().enumerate() {
        for row in 0..height {
            bins[row * actual_width + col_idx] = quantize_db(col[row]);
        }
    }

    let duration_secs = (total_frames as f64) / (sample_rate as f64);
    let estimated_cutoff_hz = estimate_cutoff_hz(&columns_db, height, nyquist_hz);

    SpectrogramData {
        width: actual_width,
        height,
        sample_rate,
        nyquist_hz,
        duration_secs,
        min_db: MIN_DB,
        max_db: MAX_DB,
        estimated_cutoff_hz,
        bins,
    }
}

fn compute_spectrogram_blocking(path: &str, width: usize, height: usize) -> Result<SpectrogramData, String> {
    if !Path::new(path).is_file() {
        return Err("Spectrogram is only available for local audio files.".to_string());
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
            return Ok(collect_mono_windows(&mut src, width, height));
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
    .map_err(|e| format!("Failed to decode '{}': {}", path, e))?;

    Ok(collect_mono_windows(&mut src, width, height))
}

#[tauri::command]
pub async fn generate_track_spectrogram(
    path: String,
    width: Option<usize>,
    height: Option<usize>,
) -> Result<SpectrogramData, String> {
    let w = width.unwrap_or(256).clamp(64, 512);
    let h = height.unwrap_or(128).clamp(64, 256);

    tokio::task::spawn_blocking(move || compute_spectrogram_blocking(&path, w, h))
        .await
        .map_err(|e| format!("Spectrogram task failed: {}", e))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_detects_sine_wave_peak_frequency() {
        let sr = 44100.0f32;
        let target_hz = 16000.0f32;
        let window = build_hann_window(FFT_SIZE);
        let frame: Vec<f32> = (0..FFT_SIZE)
            .map(|i| (2.0 * PI * target_hz * (i as f32) / sr).sin())
            .collect();

        let col = compute_column_db(&frame, &window, 128);
        let (peak_row, &peak_db) = col
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap();

        let expected_row = (target_hz / (sr / 2.0) * 128.0).floor() as usize;
        assert!(
            peak_row.abs_diff(expected_row) <= 1,
            "expected peak near row {expected_row}, got {peak_row}"
        );
        assert!(peak_db > -6.0, "expected strong peak dBFS, got {peak_db}");
    }

    #[test]
    fn cutoff_estimator_finds_band_limited_signal() {
        let height = 128usize;
        let nyquist = 22050u32;
        let cutoff_row = (16000.0 / (nyquist as f32) * (height as f32)) as usize;

        let mut col = vec![-115.0f32; height];
        for r in 0..cutoff_row {
            col[r] = -40.0;
        }
        let cols = vec![col; 8];
        let est = estimate_cutoff_hz(&cols, height, nyquist).expect("should detect cutoff");
        assert!(
            (15500..=16500).contains(&est),
            "expected cutoff near 16 kHz, got {est} Hz"
        );
    }
}
