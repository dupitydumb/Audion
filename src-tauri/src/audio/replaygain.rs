//! Pure-Rust ITU-R BS.1770-4 / EBU R128 loudness & sample-peak analyzer.
//!
//! Computes integrated loudness (LUFS), ReplayGain 2.0 gain (-18.0 LUFS reference),
//! sample peak, and 400ms gating block energies (for album-level aggregation).

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use rodio::Source;

use super::opus::OpusSource;
use super::symphonia::SymphoniaSource;

/// ReplayGain 2.0 reference loudness (-18.0 LUFS).
pub const REPLAYGAIN_REFERENCE_LUFS: f64 = -18.0;

#[derive(Debug, Clone)]
pub struct TrackLoudnessResult {
    pub track_db: f32,
    pub track_peak: f32,
    pub integrated_lufs: f64,
    /// 400ms block channel-weighted mean-square energies (for album gain aggregation).
    pub block_energies: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct AlbumLoudnessResult {
    pub album_db: f32,
    pub album_peak: f32,
}

#[derive(Clone)]
struct KWeightBiquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl KWeightBiquad {
    fn from_coeffs(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    /// Stage 1: ITU-R BS.1770-4 pre-filter (+4 dB high-shelf at ~1681.97 Hz)
    /// computed via bilinear transform for arbitrary sample rate.
    fn stage1_high_shelf(sample_rate: f64) -> Self {
        let db = 3.999_843_853_973_347;
        let f0 = 1681.974_450_955_533;
        let q = 0.707_175_236_955_419_6;
        let k = (std::f64::consts::PI * f0 / sample_rate).tan();
        let vh = 10.0f64.powf(db / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let k2 = k * k;
        let a0 = 1.0 + k / q + k2;
        let b0 = vh + vb * k / q + k2;
        let b1 = 2.0 * (k2 - vh);
        let b2 = vh - vb * k / q + k2;
        let a1 = 2.0 * (k2 - 1.0);
        let a2 = 1.0 - k / q + k2;
        Self::from_coeffs(b0, b1, b2, a0, a1, a2)
    }

    /// Stage 2: ITU-R BS.1770-4 RLB high-pass filter (~38.14 Hz).
    fn stage2_high_pass(sample_rate: f64) -> Self {
        let f0 = 38.135_470_876_024_44;
        let q = 0.500_327_037_323_877_3;
        let k = (std::f64::consts::PI * f0 / sample_rate).tan();
        let k2 = k * k;
        let a0 = 1.0 + k / q + k2;
        let b0 = 1.0;
        let b1 = -2.0;
        let b2 = 1.0;
        let a1 = 2.0 * (k2 - 1.0);
        let a2 = 1.0 - k / q + k2;
        Self::from_coeffs(b0, b1, b2, a0, a1, a2)
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// Channel weight per ITU-R BS.1770-4 (surround channels Ls/Rs get +1.5 dB ≈ 1.4125).
fn channel_weight(ch: usize, total_channels: usize) -> f64 {
    if total_channels >= 5 && (ch == 4 || ch == 5) {
        1.412_537_544_622_754_4
    } else if total_channels >= 4 && ch == 3 {
        // LFE in 5.1 (ch 3) is excluded in BS.1770-4
        if total_channels >= 6 {
            0.0
        } else {
            1.412_537_544_622_754_4
        }
    } else {
        1.0
    }
}

/// Streaming EBU R128 loudness meter over interleaved f32 frames.
pub struct EbuR128Meter {
    channels: usize,
    stage1: Vec<KWeightBiquad>,
    stage2: Vec<KWeightBiquad>,
    hop_frames: usize,
    /// Ring of 4 sub-blocks (each 100ms = 400ms total gating window).
    sub_sums: [[f64; 8]; 4],
    sub_idx: usize,
    sub_filled: usize,
    frames_in_hop: usize,
    cur_sub_sums: [f64; 8],
    block_energies: Vec<f64>,
    sample_peak: f32,
}

impl EbuR128Meter {
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        let sr = (sample_rate as f64).max(8000.0);
        let ch = channels.clamp(1, 8);
        let hop_frames = ((sr * 0.1).round() as usize).max(1);
        let stage1 = (0..ch).map(|_| KWeightBiquad::stage1_high_shelf(sr)).collect();
        let stage2 = (0..ch).map(|_| KWeightBiquad::stage2_high_pass(sr)).collect();
        Self {
            channels: ch,
            stage1,
            stage2,
            hop_frames,
            sub_sums: [[0.0; 8]; 4],
            sub_idx: 0,
            sub_filled: 0,
            frames_in_hop: 0,
            cur_sub_sums: [0.0; 8],
            block_energies: Vec::new(),
            sample_peak: 0.0,
        }
    }

    pub fn push_frame(&mut self, frame: &[f32]) {
        for (c, &sample) in frame.iter().take(self.channels).enumerate() {
            let abs = sample.abs();
            if abs > self.sample_peak {
                self.sample_peak = abs;
            }
            let s1 = self.stage1[c].process(sample as f64);
            let s2 = self.stage2[c].process(s1);
            self.cur_sub_sums[c] += s2 * s2;
        }
        self.frames_in_hop += 1;

        if self.frames_in_hop >= self.hop_frames {
            self.sub_sums[self.sub_idx] = self.cur_sub_sums;
            self.cur_sub_sums = [0.0; 8];
            self.frames_in_hop = 0;
            self.sub_idx = (self.sub_idx + 1) % 4;
            if self.sub_filled < 4 {
                self.sub_filled += 1;
            }
            if self.sub_filled == 4 {
                let window_frames = (self.hop_frames * 4) as f64;
                let mut energy = 0.0;
                for c in 0..self.channels {
                    let ch_sum = self.sub_sums[0][c]
                        + self.sub_sums[1][c]
                        + self.sub_sums[2][c]
                        + self.sub_sums[3][c];
                    energy += channel_weight(c, self.channels) * (ch_sum / window_frames);
                }
                self.block_energies.push(energy);
            }
        }
    }

    pub fn finish(mut self) -> TrackLoudnessResult {
        // Fallback for very short tracks (< 400ms): emit a single partial block if non-empty.
        if self.block_energies.is_empty() && self.frames_in_hop > 0 {
            let mut energy = 0.0;
            let denom = self.frames_in_hop as f64;
            for c in 0..self.channels {
                energy += channel_weight(c, self.channels) * (self.cur_sub_sums[c] / denom);
            }
            self.block_energies.push(energy);
        }

        let lufs = integrated_lufs_from_blocks(&self.block_energies);
        let gain_db = (REPLAYGAIN_REFERENCE_LUFS - lufs).clamp(-24.0, 18.0) as f32;
        TrackLoudnessResult {
            track_db: gain_db,
            track_peak: self.sample_peak,
            integrated_lufs: lufs,
            block_energies: self.block_energies,
        }
    }
}

/// Compute ITU-R BS.1770-4 gated integrated loudness (LUFS) from 400ms block energies.
pub fn integrated_lufs_from_blocks(blocks: &[f64]) -> f64 {
    if blocks.is_empty() {
        return REPLAYGAIN_REFERENCE_LUFS;
    }

    // Absolute gate: -70.0 LKFS => 10^((-70 + 0.691) / 10)
    let abs_threshold = 10.0f64.powf((-70.0 + 0.691) / 10.0);
    let mut abs_sum = 0.0;
    let mut abs_count = 0usize;
    for &e in blocks {
        if e > abs_threshold {
            abs_sum += e;
            abs_count += 1;
        }
    }
    if abs_count == 0 {
        return -70.0;
    }

    let gamma_a = -0.691 + 10.0 * (abs_sum / abs_count as f64).log10();
    let rel_threshold = 10.0f64.powf((gamma_a - 10.0 + 0.691) / 10.0);

    let mut rel_sum = 0.0;
    let mut rel_count = 0usize;
    for &e in blocks {
        if e > rel_threshold {
            rel_sum += e;
            rel_count += 1;
        }
    }
    if rel_count == 0 {
        return gamma_a;
    }

    -0.691 + 10.0 * (rel_sum / rel_count as f64).log10()
}

pub fn compute_album_loudness(tracks: &[TrackLoudnessResult]) -> Option<AlbumLoudnessResult> {
    if tracks.is_empty() {
        return None;
    }
    let mut all_blocks = Vec::new();
    let mut album_peak = 0.0f32;
    for t in tracks {
        all_blocks.extend_from_slice(&t.block_energies);
        if t.track_peak > album_peak {
            album_peak = t.track_peak;
        }
    }
    let lufs = integrated_lufs_from_blocks(&all_blocks);
    let album_db = (REPLAYGAIN_REFERENCE_LUFS - lufs).clamp(-24.0, 18.0) as f32;
    Some(AlbumLoudnessResult {
        album_db,
        album_peak,
    })
}

/// Decode an audio file using Audion's native Symphonia/Opus decoders (with ReplayGain disabled)
/// and compute its EBU R128 loudness & peak.
pub fn analyze_track_loudness(path: &str) -> Result<TrackLoudnessResult, String> {
    let volume = Arc::new(std::sync::atomic::AtomicU32::new(1.0f32.to_bits()));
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
            return measure_source(&mut src);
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
    measure_source(&mut src)
}

fn measure_source<S: Source<Item = f32>>(src: &mut S) -> Result<TrackLoudnessResult, String> {
    let sr = src.sample_rate().get();
    let ch = src.channels().get() as usize;
    let mut meter = EbuR128Meter::new(sr, ch);
    let mut frame = vec![0.0f32; ch.clamp(1, 8)];
    loop {
        let mut filled = 0;
        for slot in frame.iter_mut() {
            match src.next() {
                Some(s) => {
                    *slot = s;
                    filled += 1;
                }
                None => break,
            }
        }
        if filled < frame.len() {
            break;
        }
        meter.push_frame(&frame);
    }
    Ok(meter.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_wave_loudness_and_peak_are_accurate() {
        let sr = 48_000u32;
        let ch = 2usize;
        let mut meter = EbuR128Meter::new(sr, ch);
        let freq = 1000.0f64;
        let amp = 0.5f32;
        // 1 second of 1 kHz stereo sine at 0.5 amplitude
        for i in 0..sr {
            let s = (2.0 * std::f64::consts::PI * freq * i as f64 / sr as f64).sin() as f32 * amp;
            meter.push_frame(&[s, s]);
        }
        let res = meter.finish();
        assert!((res.track_peak - 0.5).abs() < 1e-4, "peak={}", res.track_peak);
        // 1 kHz sine at 0.5 amplitude (-6.02 dBFS peak, -9.03 dBFS RMS/ch) summed stereo sits around -6.06 LUFS -> gain ~ -11.9 dB
        assert!(
            res.integrated_lufs > -7.0 && res.integrated_lufs < -5.0,
            "unexpected lufs: {}",
            res.integrated_lufs
        );
        assert!(res.track_db < -10.0 && res.track_db > -20.0, "gain={}", res.track_db);
    }
}
