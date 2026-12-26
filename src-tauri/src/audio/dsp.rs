use std::num::NonZero;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum FilterType {
    Peaking,
    LowShelf,
    HighShelf,
    LowPass,
    HighPass,
    BandPass,
    Notch,
    AllPass,
}

fn default_filter_type() -> FilterType { FilterType::Peaking }
fn default_q() -> f32 { 1.41 }
fn default_enabled() -> bool { true }

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct EqBand {
    pub frequency: f32,
    pub gain: f32,
    #[serde(default = "default_q")]
    pub q: f32,
    #[serde(default = "default_filter_type")]
    pub filter_type: FilterType,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EqSettings {
    pub enabled: bool,
    pub bands: Vec<EqBand>,
    #[serde(default)]
    pub preamp_db: f32,
}

impl Default for EqSettings {
    fn default() -> Self {
        let bands = vec![
            EqBand { frequency: 31.0,    gain: 0.0, q: 0.707, filter_type: FilterType::LowShelf,  enabled: true },
            EqBand { frequency: 62.0,    gain: 0.0, q: 1.41,  filter_type: FilterType::Peaking,   enabled: true },
            EqBand { frequency: 125.0,   gain: 0.0, q: 1.41,  filter_type: FilterType::Peaking,   enabled: true },
            EqBand { frequency: 250.0,   gain: 0.0, q: 1.41,  filter_type: FilterType::Peaking,   enabled: true },
            EqBand { frequency: 500.0,   gain: 0.0, q: 1.41,  filter_type: FilterType::Peaking,   enabled: true },
            EqBand { frequency: 1000.0,  gain: 0.0, q: 1.41,  filter_type: FilterType::Peaking,   enabled: true },
            EqBand { frequency: 2000.0,  gain: 0.0, q: 1.41,  filter_type: FilterType::Peaking,   enabled: true },
            EqBand { frequency: 4000.0,  gain: 0.0, q: 1.41,  filter_type: FilterType::Peaking,   enabled: true },
            EqBand { frequency: 8000.0,  gain: 0.0, q: 1.41,  filter_type: FilterType::Peaking,   enabled: true },
            EqBand { frequency: 16000.0, gain: 0.0, q: 0.707, filter_type: FilterType::HighShelf, enabled: true },
        ];
        Self { enabled: false, bands, preamp_db: 0.0 }
    }
}

/// upper bound on bands per EQ chain. a safety cap against unbounded input
pub const MAX_EQ_BANDS: usize = 24;

fn default_effect_speed() -> f32 {
    1.0
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AudioEffectsSettings {
    #[serde(default = "default_effect_speed")]
    pub speed: f32,         // 0.5 ..= 2.0 (default 1.0)
    #[serde(default)]
    pub balance: f32,       // -1.0 (L) ..= 1.0 (R) (default 0.0)
    #[serde(default)]
    pub mono_downmix: bool, // default false
}

impl Default for AudioEffectsSettings {
    fn default() -> Self {
        Self {
            speed: 1.0,
            balance: 0.0,
            mono_downmix: false,
        }
    }
}

impl AudioEffectsSettings {
    pub fn sanitized(self) -> Self {
        let speed = if self.speed.is_finite() {
            self.speed.clamp(0.5, 2.0)
        } else {
            1.0
        };
        let balance = if self.balance.is_finite() {
            self.balance.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        Self {
            speed,
            balance,
            mono_downmix: self.mono_downmix,
        }
    }

    pub fn is_active(&self) -> bool {
        (self.speed - 1.0).abs() > 0.005 || self.balance.abs() > 0.005 || self.mono_downmix
    }
}

/// Lock-free atomic handle shared between the audio command thread and `AudioEffectsSource`.
#[derive(Clone)]
pub struct AudioEffectsHandle {
    speed_bits: std::sync::Arc<std::sync::atomic::AtomicU32>,
    balance_bits: std::sync::Arc<std::sync::atomic::AtomicU32>,
    mono: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Default for AudioEffectsHandle {
    fn default() -> Self {
        Self::new(AudioEffectsSettings::default())
    }
}

impl AudioEffectsHandle {
    pub fn new(settings: AudioEffectsSettings) -> Self {
        let s = settings.sanitized();
        Self {
            speed_bits: std::sync::Arc::new(std::sync::atomic::AtomicU32::new(s.speed.to_bits())),
            balance_bits: std::sync::Arc::new(std::sync::atomic::AtomicU32::new(s.balance.to_bits())),
            mono: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(s.mono_downmix)),
        }
    }

    pub fn update(&self, settings: AudioEffectsSettings) {
        use std::sync::atomic::Ordering;
        let s = settings.sanitized();
        self.speed_bits.store(s.speed.to_bits(), Ordering::Release);
        self.balance_bits.store(s.balance.to_bits(), Ordering::Release);
        self.mono.store(s.mono_downmix, Ordering::Release);
    }

    pub fn snapshot(&self) -> AudioEffectsSettings {
        use std::sync::atomic::Ordering;
        AudioEffectsSettings {
            speed: f32::from_bits(self.speed_bits.load(Ordering::Acquire)),
            balance: f32::from_bits(self.balance_bits.load(Ordering::Acquire)),
            mono_downmix: self.mono.load(Ordering::Acquire),
        }
        .sanitized()
    }
}

const EFFECTS_RAMP_FRAMES: f32 = 64.0;
const EFFECTS_SPEED_RAMP_FRAMES: f64 = 256.0;

#[inline]
fn catmull_rom(ym1: f32, y0: f32, y1: f32, y2: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    let s = 0.5
        * ((2.0 * y0)
            + (-ym1 + y1) * t
            + (2.0 * ym1 - 5.0 * y0 + 4.0 * y1 - y2) * t2
            + (-ym1 + 3.0 * y0 - 3.0 * y1 + y2) * t3);
    if s.is_finite() { s } else { 0.0 }
}

/// Native Rust DSP stage applying mono downmix, smoothed stereo balance, and
/// zero-allocation, panic-free 4-point Catmull-Rom variable playback speed
/// (`0.5x`..`2.0x`) on the real-time audio callback thread.
pub struct AudioEffectsSource<S: rodio::Source<Item = f32>> {
    inner: S,
    handle: AudioEffectsHandle,
    channels: usize,
    sample_rate: NonZero<u32>,
    cur_left_gain: f32,
    cur_right_gain: f32,
    cur_speed: f64,
    out_frame: Vec<f32>,
    out_ch: usize,
    scratch_frame: Vec<f32>,
    // 4-frame sliding history window [y(-1), y(0), y(1), y(2)] for cubic Hermite interpolation
    hist: [Vec<f32>; 4],
    hist_ready: bool,
    frac_pos: f64,
    inner_exhausted: bool,
}

impl<S: rodio::Source<Item = f32>> AudioEffectsSource<S> {
    pub fn new(inner: S, handle: AudioEffectsHandle) -> Self {
        let channels = (inner.channels().get() as usize).max(1);
        let sample_rate = inner.sample_rate();
        let initial = handle.snapshot().sanitized();
        let (init_l, init_r) = Self::balance_gains(initial.balance);
        Self {
            inner,
            handle,
            channels,
            sample_rate,
            cur_left_gain: init_l,
            cur_right_gain: init_r,
            cur_speed: (initial.speed as f64).clamp(0.5, 2.0),
            out_frame: vec![0.0; channels],
            out_ch: channels,
            scratch_frame: vec![0.0; channels],
            hist: [
                vec![0.0; channels],
                vec![0.0; channels],
                vec![0.0; channels],
                vec![0.0; channels],
            ],
            hist_ready: false,
            frac_pos: 0.0,
            inner_exhausted: false,
        }
    }

    #[inline]
    fn balance_gains(balance: f32) -> (f32, f32) {
        let b = if balance.is_finite() {
            balance.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        if b < 0.0 {
            (1.0, (1.0 + b).clamp(0.0, 1.0))
        } else if b > 0.0 {
            ((1.0 - b).clamp(0.0, 1.0), 1.0)
        } else {
            (1.0, 1.0)
        }
    }

    fn reset_channel_buffers(&mut self, new_channels: usize, new_rate: NonZero<u32>) {
        self.channels = new_channels.max(1);
        self.sample_rate = new_rate;
        self.out_frame.resize(self.channels, 0.0);
        self.out_frame.fill(0.0);
        self.out_ch = self.channels;
        self.scratch_frame.resize(self.channels, 0.0);
        self.scratch_frame.fill(0.0);
        for slot in &mut self.hist {
            slot.resize(self.channels, 0.0);
            slot.fill(0.0);
        }
        self.hist_ready = false;
        self.frac_pos = 0.0;
    }

    fn pull_processed_frame(&mut self, settings: AudioEffectsSettings) -> bool {
        if self.inner_exhausted {
            return false;
        }
        for ch in 0..self.channels {
            match self.inner.next() {
                Some(s) => {
                    self.scratch_frame[ch] = if s.is_finite() { s } else { 0.0 };
                }
                None => {
                    self.inner_exhausted = true;
                    return false;
                }
            }
        }
        self.apply_mono_and_balance_scratch(settings);
        true
    }

    fn apply_mono_and_balance_scratch(&mut self, settings: AudioEffectsSettings) {
        let ch = self.scratch_frame.len();
        if settings.mono_downmix && ch >= 2 {
            if ch == 2 {
                let m = 0.5 * (self.scratch_frame[0] + self.scratch_frame[1]);
                self.scratch_frame[0] = m;
                self.scratch_frame[1] = m;
            } else {
                let sum: f32 = self.scratch_frame.iter().copied().sum();
                let m = sum / ch as f32;
                self.scratch_frame.fill(m);
            }
        }

        let (target_l, target_r) = Self::balance_gains(settings.balance);
        let step = 1.0 / EFFECTS_RAMP_FRAMES;
        if (self.cur_left_gain - target_l).abs() <= step {
            self.cur_left_gain = target_l;
        } else if self.cur_left_gain < target_l {
            self.cur_left_gain += step;
        } else {
            self.cur_left_gain -= step;
        }
        if (self.cur_right_gain - target_r).abs() <= step {
            self.cur_right_gain = target_r;
        } else if self.cur_right_gain < target_r {
            self.cur_right_gain += step;
        } else {
            self.cur_right_gain -= step;
        }

        if ch >= 2 {
            self.scratch_frame[0] *= self.cur_left_gain;
            self.scratch_frame[1] *= self.cur_right_gain;
        } else if ch == 1 {
            self.scratch_frame[0] *= 0.5 * (self.cur_left_gain + self.cur_right_gain);
        }

        for s in &mut self.scratch_frame {
            if !s.is_finite() {
                *s = 0.0;
            }
        }
    }

    fn prime_history(&mut self, settings: AudioEffectsSettings) -> bool {
        if !self.pull_processed_frame(settings) {
            return false;
        }
        self.hist[0].copy_from_slice(&self.scratch_frame);
        self.hist[1].copy_from_slice(&self.scratch_frame);

        if self.pull_processed_frame(settings) {
            self.hist[2].copy_from_slice(&self.scratch_frame);
        } else {
            let (left, right) = self.hist.split_at_mut(2);
            right[0].copy_from_slice(&left[1]);
        }

        if self.pull_processed_frame(settings) {
            self.hist[3].copy_from_slice(&self.scratch_frame);
        } else {
            let (left, right) = self.hist.split_at_mut(3);
            right[0].copy_from_slice(&left[2]);
        }

        self.frac_pos = 0.0;
        self.hist_ready = true;
        true
    }

    fn advance_history_one_frame(&mut self, settings: AudioEffectsSettings) -> bool {
        self.hist.rotate_left(1);
        if self.pull_processed_frame(settings) {
            self.hist[3].copy_from_slice(&self.scratch_frame);
            true
        } else {
            // Mirror last valid sample so the current frame can finish cleanly
            let (left, right) = self.hist.split_at_mut(3);
            right[0].copy_from_slice(&left[2]);
            false
        }
    }
}

impl<S: rodio::Source<Item = f32>> Iterator for AudioEffectsSource<S> {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        // Drain remaining channels of the already-computed output frame first
        if self.out_ch < self.channels {
            let s = self.out_frame[self.out_ch];
            self.out_ch += 1;
            return Some(s);
        }

        let ch_now = (self.inner.channels().get() as usize).max(1);
        let rate_now = self.inner.sample_rate();
        if ch_now != self.channels || rate_now != self.sample_rate {
            self.reset_channel_buffers(ch_now, rate_now);
        }

        if self.inner_exhausted {
            return None;
        }

        let settings = self.handle.snapshot().sanitized();
        let target_speed = (settings.speed as f64).clamp(0.5, 2.0);
        let speed_step = 1.0 / EFFECTS_SPEED_RAMP_FRAMES;
        if (self.cur_speed - target_speed).abs() <= speed_step {
            self.cur_speed = target_speed;
        } else if self.cur_speed < target_speed {
            self.cur_speed += speed_step;
        } else {
            self.cur_speed -= speed_step;
        }

        // Fast 1.0x pass-through when not actively interpolating
        if !self.hist_ready && (self.cur_speed - 1.0).abs() <= 0.001 {
            if !self.pull_processed_frame(settings) {
                return None;
            }
            self.out_frame.copy_from_slice(&self.scratch_frame);
            self.out_ch = 1;
            return Some(self.out_frame[0]);
        }

        // Variable-speed cubic Hermite interpolation (0.5x..2.0x)
        if !self.hist_ready && !self.prime_history(settings) {
            return None;
        }

        let t = (self.frac_pos as f32).clamp(0.0, 1.0);
        for ch in 0..self.channels {
            self.out_frame[ch] = catmull_rom(
                self.hist[0][ch],
                self.hist[1][ch],
                self.hist[2][ch],
                self.hist[3][ch],
                t,
            );
        }

        self.frac_pos += self.cur_speed;
        while self.frac_pos >= 1.0 {
            self.frac_pos -= 1.0;
            if !self.advance_history_one_frame(settings) {
                // inner_exhausted is now true; allow current out_frame to emit, then end cleanly
                break;
            }
        }

        // Cleanly exit interpolation mode once speed returns to 1.0x near an integer frame boundary
        if (self.cur_speed - 1.0).abs() <= 0.001
            && (target_speed - 1.0).abs() <= 0.001
            && self.frac_pos < 0.05
        {
            self.hist_ready = false;
            self.frac_pos = 0.0;
        }

        self.out_ch = 1;
        Some(self.out_frame[0])
    }
}

impl<S: rodio::Source<Item = f32>> rodio::Source for AudioEffectsSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }
    fn channels(&self) -> NonZero<u16> {
        self.inner.channels()
    }
    fn sample_rate(&self) -> NonZero<u32> {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

const VOLUME_RAMP_FRAMES: f32 = 64.0;

/// Real-time, zero-allocation master volume stage placed at the end of the
/// output chain (after `BufferedAudioSource`'s 3-second ring buffer) so volume
/// changes take effect immediately (~hardware buffer latency) with click-free
/// 64-frame smoothing and bit-perfect unity bypass when volume == 1.0.
pub struct VolumeSource<S: rodio::Source<Item = f32>> {
    inner: S,
    volume: std::sync::Arc<std::sync::atomic::AtomicU32>,
    channels: usize,
    ch_idx: usize,
    cur_gain: f32,
    target_gain: f32,
}

impl<S: rodio::Source<Item = f32>> VolumeSource<S> {
    pub fn new(inner: S, volume: std::sync::Arc<std::sync::atomic::AtomicU32>) -> Self {
        let channels = (inner.channels().get() as usize).max(1);
        let init = Self::load_clamped(&volume);
        Self {
            inner,
            volume,
            channels,
            ch_idx: 0,
            cur_gain: init,
            target_gain: init,
        }
    }

    #[inline]
    fn load_clamped(atom: &std::sync::atomic::AtomicU32) -> f32 {
        let v = f32::from_bits(atom.load(std::sync::atomic::Ordering::Relaxed));
        if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 }
    }
}

impl<S: rodio::Source<Item = f32>> Iterator for VolumeSource<S> {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        let sample = self.inner.next()?;
        if self.ch_idx == 0 {
            let ch_now = (self.inner.channels().get() as usize).max(1);
            if ch_now != self.channels {
                self.channels = ch_now;
            }
            self.target_gain = Self::load_clamped(&self.volume);
            let step = 1.0 / VOLUME_RAMP_FRAMES;
            let diff = self.target_gain - self.cur_gain;
            if diff.abs() <= step {
                self.cur_gain = self.target_gain;
            } else if diff > 0.0 {
                self.cur_gain += step;
            } else {
                self.cur_gain -= step;
            }
        }
        self.ch_idx += 1;
        if self.ch_idx >= self.channels {
            self.ch_idx = 0;
        }
        // Bit-perfect unity bypass for exclusive/rate-match mode at 100% volume
        if (self.cur_gain - 1.0).abs() <= 1e-6 && (self.target_gain - 1.0).abs() <= 1e-6 {
            return Some(sample);
        }
        Some(sample * self.cur_gain)
    }
}

impl<S: rodio::Source<Item = f32>> rodio::Source for VolumeSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }
    fn channels(&self) -> NonZero<u16> {
        self.inner.channels()
    }
    fn sample_rate(&self) -> NonZero<u32> {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        self.inner.total_duration()
    }
}

pub fn db_to_linear(db: f32) -> f32 {
    if !db.is_finite() {
        return 1.0;
    }
    let db = db.clamp(-24.0, 6.0);
    10.0f32.powf(db / 20.0)
}

#[derive(Clone)]
pub struct BiquadFilter {
    b0: f64, b1: f64, b2: f64, a1: f64, a2: f64,
    x1: f64, x2: f64, y1: f64, y2: f64,
}

impl BiquadFilter {
    pub fn new_peaking(freq: f32, gain_db: f32, q: f32, sample_rate: NonZero<u32>) -> Self {
        let a = 10.0f64.powf(gain_db as f64 / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * freq as f64 / sample_rate.get() as f64;
        let alpha = w0.sin() / (2.0 * q as f64);
        let cos = w0.cos();
        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos;
        let a2 = 1.0 - alpha / a;
        Self::from_coeffs(b0, b1, b2, a0, a1, a2)
    }

    pub fn new_low_shelf(freq: f32, gain_db: f32, q: f32, sample_rate: NonZero<u32>) -> Self {
        let a = 10.0f64.powf(gain_db as f64 / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * freq as f64 / sample_rate.get() as f64;
        let cos = w0.cos();
        let alpha = w0.sin() / 2.0 * (1.0 / q as f64).sqrt();
        let two_sqrt_a_alpha = 2.0 * alpha * a.sqrt();
        let b0 =  a * ((a + 1.0) - (a - 1.0) * cos + two_sqrt_a_alpha);
        let b1 =  2.0 * a * ((a - 1.0) - (a + 1.0) * cos);
        let b2 =  a * ((a + 1.0) - (a - 1.0) * cos - two_sqrt_a_alpha);
        let a0 =       (a + 1.0) + (a - 1.0) * cos + two_sqrt_a_alpha;
        let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos);
        let a2 =        (a + 1.0) + (a - 1.0) * cos - two_sqrt_a_alpha;
        Self::from_coeffs(b0, b1, b2, a0, a1, a2)
    }

    pub fn new_high_shelf(freq: f32, gain_db: f32, q: f32, sample_rate: NonZero<u32>) -> Self {
        let a = 10.0f64.powf(gain_db as f64 / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * freq as f64 / sample_rate.get() as f64;
        let cos = w0.cos();
        let alpha = w0.sin() / 2.0 * (1.0 / q as f64).sqrt();
        let two_sqrt_a_alpha = 2.0 * alpha * a.sqrt();
        let b0 =  a * ((a + 1.0) + (a - 1.0) * cos + two_sqrt_a_alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos);
        let b2 =  a * ((a + 1.0) + (a - 1.0) * cos - two_sqrt_a_alpha);
        let a0 =       (a + 1.0) - (a - 1.0) * cos + two_sqrt_a_alpha;
        let a1 =  2.0 * ((a - 1.0) - (a + 1.0) * cos);
        let a2 =        (a + 1.0) - (a - 1.0) * cos - two_sqrt_a_alpha;
        Self::from_coeffs(b0, b1, b2, a0, a1, a2)
    }

    pub fn new_low_pass(freq: f32, q: f32, sample_rate: NonZero<u32>) -> Self {
        let w0    = 2.0 * std::f64::consts::PI * freq as f64 / sample_rate.get() as f64;
        let cos   = w0.cos();
        let alpha = w0.sin() / (2.0 * q as f64);
        let b0 = (1.0 - cos) / 2.0;
        let b1 =  1.0 - cos;
        let b2 = (1.0 - cos) / 2.0;
        let a0 =  1.0 + alpha;
        let a1 = -2.0 * cos;
        let a2 =  1.0 - alpha;
        Self::from_coeffs(b0, b1, b2, a0, a1, a2)
    }

    pub fn new_high_pass(freq: f32, q: f32, sample_rate: NonZero<u32>) -> Self {
        let w0    = 2.0 * std::f64::consts::PI * freq as f64 / sample_rate.get() as f64;
        let cos   = w0.cos();
        let alpha = w0.sin() / (2.0 * q as f64);
        let b0 =  (1.0 + cos) / 2.0;
        let b1 = -(1.0 + cos);
        let b2 =  (1.0 + cos) / 2.0;
        let a0 =   1.0 + alpha;
        let a1 =  -2.0 * cos;
        let a2 =   1.0 - alpha;
        Self::from_coeffs(b0, b1, b2, a0, a1, a2)
    }

    pub fn new_band_pass(freq: f32, q: f32, sample_rate: NonZero<u32>) -> Self {
        let w0    = 2.0 * std::f64::consts::PI * freq as f64 / sample_rate.get() as f64;
        let alpha = w0.sin() / (2.0 * q as f64);
        let b0 =  w0.sin() / 2.0;
        let b1 =  0.0;
        let b2 = -w0.sin() / 2.0;
        let a0 =  1.0 + alpha;
        let a1 = -2.0 * w0.cos();
        let a2 =  1.0 - alpha;
        Self::from_coeffs(b0, b1, b2, a0, a1, a2)
    }

    pub fn new_notch(freq: f32, q: f32, sample_rate: NonZero<u32>) -> Self {
        let w0    = 2.0 * std::f64::consts::PI * freq as f64 / sample_rate.get() as f64;
        let alpha = w0.sin() / (2.0 * q as f64);
        let cos   = w0.cos();
        let b0 =  1.0;
        let b1 = -2.0 * cos;
        let b2 =  1.0;
        let a0 =  1.0 + alpha;
        let a1 = -2.0 * cos;
        let a2 =  1.0 - alpha;
        Self::from_coeffs(b0, b1, b2, a0, a1, a2)
    }

    pub fn new_all_pass(freq: f32, q: f32, sample_rate: NonZero<u32>) -> Self {
        let w0    = 2.0 * std::f64::consts::PI * freq as f64 / sample_rate.get() as f64;
        let alpha = w0.sin() / (2.0 * q as f64);
        let cos   = w0.cos();
        let b0 =  1.0 - alpha;
        let b1 = -2.0 * cos;
        let b2 =  1.0 + alpha;
        let a0 =  1.0 + alpha;
        let a1 = -2.0 * cos;
        let a2 =  1.0 - alpha;
        Self::from_coeffs(b0, b1, b2, a0, a1, a2)
    }

    fn from_coeffs(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        if a0.abs() < 1e-12 {
            return Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0,
                        x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 };
        }
        Self {
            b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0,
            x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0,
        }
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y as f32
    }
}

pub struct FilterBank {
    filters: Vec<Vec<BiquadFilter>>,
    channels: usize,
    sample_rate: NonZero<u32>,
    preamp_linear: f32,
}

impl FilterBank {
    pub fn new(channels: usize, sample_rate: NonZero<u32>) -> Self {
        Self { filters: vec![vec![]; channels], channels, sample_rate, preamp_linear: 1.0 }
    }

    pub fn rebuild(&mut self, settings: &EqSettings) {
        self.filters = vec![vec![]; self.channels];
        self.preamp_linear = if settings.enabled {
            db_to_linear(settings.preamp_db)
        } else {
            1.0
        };

        if !settings.enabled {
            return;
        }
        for ch in 0..self.channels {
            for band in settings.bands.iter().take(MAX_EQ_BANDS) {
                if !band.enabled
                    || !band.q.is_finite()
                    || !band.frequency.is_finite()
                    || !band.gain.is_finite()
                {
                    continue;
                }
                let q = band.q.clamp(0.1, 10.0);
                // clamp frequency below Nyquist
                let nyquist = self.sample_rate.get() as f32 / 2.0;
                let freq = band.frequency.clamp(20.0, nyquist * 0.998);
                let needs_gain = matches!(
                    band.filter_type,
                    FilterType::Peaking | FilterType::LowShelf | FilterType::HighShelf
                );
                if needs_gain && band.gain.abs() <= 0.01 {
                    continue;
                }
                let f = match band.filter_type {
                    FilterType::Peaking   => BiquadFilter::new_peaking(freq, band.gain, q, self.sample_rate),
                    FilterType::LowShelf  => BiquadFilter::new_low_shelf(freq, band.gain, q, self.sample_rate),
                    FilterType::HighShelf => BiquadFilter::new_high_shelf(freq, band.gain, q, self.sample_rate),
                    FilterType::LowPass   => BiquadFilter::new_low_pass(freq, q, self.sample_rate),
                    FilterType::HighPass  => BiquadFilter::new_high_pass(freq, q, self.sample_rate),
                    FilterType::BandPass  => BiquadFilter::new_band_pass(freq, q, self.sample_rate),
                    FilterType::Notch     => BiquadFilter::new_notch(freq, q, self.sample_rate),
                    FilterType::AllPass   => BiquadFilter::new_all_pass(freq, q, self.sample_rate),
                };
                self.filters[ch].push(f);
            }
        }
    }

    pub fn rebuild_for_rate(&mut self, channels: usize, sample_rate: NonZero<u32>, settings: &EqSettings) {
        self.channels = channels;
        self.sample_rate = sample_rate;
        self.rebuild(settings);
    }

    #[inline]
    pub fn process(&mut self, sample: f32, channel: usize) -> f32 {
        if !sample.is_finite() {
            return 0.0;
        }
        let mut s = sample;
        if let Some(chain) = self.filters.get_mut(channel) {
            for f in chain {
                s = f.process(s);
            }
        }
        let out = s * self.preamp_linear;
        if out.is_finite() { out } else { 0.0 }
    }
}

// =============================================================================
// LIMITER - lookahead peak limiter
// =============================================================================

// sits after both ReplayGain and EQ
// (see EqSource/LimiterSource in sources.rs)
// as it's the only place with cumulative result of everything
use std::collections::VecDeque;

// =============================================
// TUNABLES
// attack/release times shape how fast the limiter reacts
// ceiling is how close to full scale it lets samples get
// sustained passage damping controls how much a run of consecutive loud frames holds the gain down
// instead of letting it bounce back to unity between them
// =================================================

/// how close to full scale (1.0) samples are allowed to get
/// 0.98 is a standard real world practice
/// lower = safer/quieter, higher = louder/riskier
pub const LIMITER_CEILING: f32 = 0.98;

/// how many ms of lookahead the limiter gets before a loud frame has to be output
/// this is also how much latency it adds
/// (see 'Limiter::reconfigure')
/// shorter reacts faster but has less warning of an upcoming peak
/// longer smooths better but delays audio slightly more
pub const LIMITER_ATTACK_MS: f32 = 5.0;

/// how many ms the gain takes to ease back up to unity once the loud passage is over
/// longer = smoother/less pumping but audio stays quieter for longer after a loud section
///  shorter = snappier recovery
pub const LIMITER_RELEASE_MS: f32 = 50.0;

/// whether sustained passage release damping is on
/// (see 'sustained_release_ceiling' below)
/// turning this off makes the limiter purely reactive per frame
/// which can pump more on long loud passages
pub const LIMITER_ASC_ENABLED: bool = true;

/// 0.0-1.0: how strongly a run of consecutive over ceiling frames holds the release back from fully recovering to unity gain between them
/// 0.0 = no effect (same as ASC disabled)
/// 1.0 = release never goes past the average gain the sustained passage actually needs until it ends
/// 0.5 is a middle ground default
pub const LIMITER_ASC_STRENGTH: f32 = 0.5;

/// gain applied to samples on the way in, before peak detection
/// so, it changes what the limiter treats as loud in the first place
/// 1.0 = no change
pub const LIMITER_LEVEL_IN: f32 = 1.0;

/// gain applied to samples on the way out, after limiting/clipping is already done
/// a final trim that can't itself cause clipping the way LEVEL_IN can
/// 1.0 = no change
pub const LIMITER_LEVEL_OUT: f32 = 1.0;

/// when true, output is rescaled by 1/LIMITER_CEILING after clipping
/// so the loudest the limiter ever produces maps back up to full scale (1.0)
/// instead of sitting at CEILING forever
pub const LIMITER_AUTO_LEVEL: bool = true;

/// whether the limiter runs at all
/// when off, audio is passed through completely untouched
/// it's meant to be flipped live via LimiterSource's enabled flag (see sources.rs)
pub const LIMITER_ENABLED_DEFAULT: bool = true;

pub struct Limiter {
    channels: usize,
    limit: f32,
    attack_ms: f32,
    release_ms: f32,
    asc_enabled: bool,
    asc_strength: f32,
    level_in: f32,
    // precomputed once from level_out/auto_level/limit
    // see recompute_output_makeup below
    output_makeup: f32,
    lookahead_frames: usize,
    attack_step: f32,
    release_step: f32,
    delay: VecDeque<f32>,
    // sliding window minimum of required gain, via monotonic deque:
    // front is always the minimum required gain over the upcoming lookahead window
    window: VecDeque<(u64, f32)>,
    // separate from 'window' above
    // tracks every currently buffered frame that's over the ceiling
    // so we can average how much gain reduction a whole sustained passage needs
    asc_entries: VecDeque<(u64, f32)>,
    asc_sum: f32,
    frame_idx: u64,
    out_idx: u64,
    current_gain: f32,
}

impl Limiter {
    pub fn new(channels: usize, sample_rate: NonZero<u32>) -> Self {
        Self::with_params(
            channels,
            sample_rate,
            LIMITER_CEILING,
            LIMITER_ATTACK_MS,
            LIMITER_RELEASE_MS,
            LIMITER_ASC_ENABLED,
            LIMITER_ASC_STRENGTH,
            LIMITER_LEVEL_IN,
            LIMITER_LEVEL_OUT,
            LIMITER_AUTO_LEVEL,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_params(
        channels: usize,
        sample_rate: NonZero<u32>,
        limit: f32,
        attack_ms: f32,
        release_ms: f32,
        asc_enabled: bool,
        asc_strength: f32,
        level_in: f32,
        level_out: f32,
        auto_level: bool,
    ) -> Self {
        let mut s = Self {
            channels: channels.max(1),
            limit,
            attack_ms,
            release_ms,
            asc_enabled,
            asc_strength: asc_strength.clamp(0.0, 1.0),
            level_in,
            output_makeup: 1.0,
            lookahead_frames: 1,
            attack_step: 1.0,
            release_step: 1.0,
            delay: VecDeque::new(),
            window: VecDeque::new(),
            asc_entries: VecDeque::new(),
            asc_sum: 0.0,
            frame_idx: 0,
            out_idx: 0,
            current_gain: 1.0,
        };
        s.recompute_output_makeup(level_out, auto_level);
        s.reconfigure(channels, sample_rate);
        s
    }

    /// call when channels/sample_rate change mid stream
    /// (e.g. crossfading into a track with a different sample rate)
    /// resets the lookahead state
    pub fn reconfigure(&mut self, channels: usize, sample_rate: NonZero<u32>) {
        let sr = sample_rate.get() as f32;
        self.channels = channels.max(1);
        self.lookahead_frames = ((self.attack_ms / 1000.0) * sr).ceil().max(1.0) as usize;
        self.attack_step = 1.0 / ((self.attack_ms / 1000.0) * sr).max(1.0);
        self.release_step = 1.0 / ((self.release_ms / 1000.0) * sr).max(1.0);
        self.delay.clear();
        self.window.clear();
        self.asc_entries.clear();
        self.asc_sum = 0.0;
        self.frame_idx = 0;
        self.out_idx = 0;
        self.current_gain = 1.0;
    }

    /// output_makeup bundles level_out and auto_level's '1/limit' makeup gain into one multiplier
    /// applied once at the very end
    /// so the per sample hot path is a single multiply, not three
    fn recompute_output_makeup(&mut self, level_out: f32, auto_level: bool) {
        let makeup = if auto_level { 1.0 / self.limit } else { 1.0 };
        self.output_makeup = makeup * level_out;
    }

    /// during a sustained loud passage (several consecutive over ceiling frames still sitting in the lookahead window),
    /// caps how far release is allowed to climb back toward unity
    /// 0 = no cap
    /// 1 = never climb past the average gain the passage actually needs until it fully clears the window
    fn sustained_release_ceiling(&self) -> f32 {
        if !self.asc_enabled || self.asc_entries.is_empty() {
            return 1.0;
        }
        let avg_required_gain = self.asc_sum / self.asc_entries.len() as f32;
        1.0 - self.asc_strength * (1.0 - avg_required_gain)
    }

    fn slew_toward(&mut self, target_gain: f32) {
        // asymmetric ballistics:
        // clamp down fast (attack)
        // ease back up slow (release)
        // a transient that yanked the gain down shouldn't let it snap back up before the next transient, or we get audible pumping
        if target_gain < self.current_gain {
            self.current_gain = (self.current_gain - self.attack_step).max(target_gain);
        } else if target_gain > self.current_gain {
            let capped_target = target_gain.min(self.sustained_release_ceiling());
            self.current_gain = (self.current_gain + self.release_step).min(capped_target);
        }
    }

    fn evict_stale_window_entries(&mut self) {
        while let Some(&(idx, _)) = self.window.front() {
            if idx < self.out_idx {
                self.window.pop_front();
            } else {
                break;
            }
        }
        while let Some(&(idx, gain)) = self.asc_entries.front() {
            if idx < self.out_idx {
                self.asc_entries.pop_front();
                self.asc_sum -= gain;
            } else {
                break;
            }
        }
    }

    /// pushes one full frame
    /// (one sample per channel ; gain is linked across channels so stereo/multichannel image never shifts),
    /// writes the delayed+processed frame into 'out' if the lookahead buffer has samples ready
    /// yet returns false while still filling the initial lookahead window
    /// adds lookahead_frames of latency
    pub fn push_frame(&mut self, frame: &[f32], out: &mut [f32]) -> bool {
        // level_in is applied before peak detection
        // it changes what counts as "loud" here, not just the final volume
        let peak = frame.iter().fold(0.0f32, |m, &s| {
            let clean = if s.is_finite() { s } else { 0.0 };
            m.max((clean * self.level_in).abs())
        });
        let required_gain = if peak > self.limit {
            (self.limit / peak).min(1.0)
        } else {
            1.0
        };

        while let Some(&(_, back_gain)) = self.window.back() {
            if back_gain >= required_gain {
                self.window.pop_back();
            } else {
                break;
            }
        }
        self.window.push_back((self.frame_idx, required_gain));

        if peak > self.limit {
            self.asc_entries.push_back((self.frame_idx, required_gain));
            self.asc_sum += required_gain;
        }

        self.delay.extend(frame.iter().map(|&s| if s.is_finite() { s * self.level_in } else { 0.0 }));
        self.frame_idx += 1;

        if self.delay.len() < self.lookahead_frames * self.channels {
            return false;
        }

        self.evict_stale_window_entries();
        let target_gain = self.window.front().map(|&(_, g)| g).unwrap_or(1.0);
        self.slew_toward(target_gain);

        for slot in out.iter_mut().take(self.channels) {
            let s = self.delay.pop_front().unwrap_or(0.0);
            // final hard clip is only a backstop here
            // output_makeup multiply (level_out + auto_level's 1/limit makeup gain) happens after the clip
            // so it can never itself be the thing that causes clipping
            let out_s = if s.is_finite() {
                (s * self.current_gain).clamp(-self.limit, self.limit) * self.output_makeup
            } else {
                0.0
            };
            *slot = if out_s.is_finite() { out_s } else { 0.0 };
        }
        self.out_idx += 1;
        true
    }

    /// drains one remaining buffered frame at end of stream,
    /// once no more input frames are coming (so push_frame will never fill further)
    pub fn flush(&mut self, out: &mut [f32]) -> bool {
        if self.delay.len() < self.channels {
            return false;
        }
        self.evict_stale_window_entries();
        let target_gain = self.window.front().map(|&(_, g)| g).unwrap_or(1.0);
        self.slew_toward(target_gain);

        for slot in out.iter_mut().take(self.channels) {
            let s = self.delay.pop_front().unwrap_or(0.0);
            let out_s = if s.is_finite() {
                (s * self.current_gain).clamp(-self.limit, self.limit) * self.output_makeup
            } else {
                0.0
            };
            *slot = if out_s.is_finite() { out_s } else { 0.0 };
        }
        self.out_idx += 1;
        true
    }
}