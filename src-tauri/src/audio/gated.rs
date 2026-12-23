//! `GatedSource` generalizes the shape ("silent until told otherwise, then live")
//! into a per-source primitive driven by an absolute frame number instead of a boolean
//! => works for gapless preloading, crossfade, and instant skip through one mechanism

use std::f32::consts::FRAC_PI_2;
use std::num::{NonZero, NonZeroU32};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rodio::Source;

// =============================================================================
// Crossfade Curve Types
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CrossfadeCurve {
    #[default]
    Linear,
    Log,
    SCurve,
}

impl CrossfadeCurve {
    /// Convert string to CrossfadeCurve
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "linear" => CrossfadeCurve::Linear,
            "log" => CrossfadeCurve::Log,
            "s-curve" | "scurve" => CrossfadeCurve::SCurve,
            _ => CrossfadeCurve::Linear,
        }
    }

    /// Apply the curve to a progress value (0.0 to 1.0)
    #[inline]
    pub fn apply(self, progress: f32) -> f32 {
        match self {
            CrossfadeCurve::Linear => progress,
            CrossfadeCurve::Log => {
                // Logarithmic curve mapped cleanly onto [0.0, 1.0] via log10(1 + 9x)
                let x = progress.clamp(0.0, 1.0);
                (1.0 + x * 9.0).log10().clamp(0.0, 1.0)
            }
            CrossfadeCurve::SCurve => {
                // S-curve (smoothstep): smooth acceleration and deceleration
                // 3x^2 - 2x^3
                let x = progress.clamp(0.0, 1.0);
                3.0 * x * x - 2.0 * x * x * x
            }
        }
    }

    /// Convert u8 to CrossfadeCurve
    #[inline]
    pub fn from_u8(val: u8) -> Self {
        match val {
            0 => CrossfadeCurve::Linear,
            1 => CrossfadeCurve::Log,
            2 => CrossfadeCurve::SCurve,
            _ => CrossfadeCurve::Linear,
        }
    }
}

// =============================================================================
// SharedClock => the only clock in the system
// =============================================================================

/// monotonically increasing frame counter, advanced only by the render callback by exactly the number of frames it just produced
/// no thread keeps its own relative countdown => nothing can drift out of sync
///
/// "frame" = one sample tick per channel (increments once per channels() interleaved samples pulled), matching existing position math on this engine
#[derive(Debug, Default)]
pub struct SharedClock {
    frames: AtomicU64,
}

impl SharedClock {
    /// starts at frame '0'
    /// test-only
    pub fn new() -> Arc<Self> {
        Arc::new(Self { frames: AtomicU64::new(0) })
    }

    /// like [`Self::new`], but starts at an arbitrary frame instead of '0'
    /// AudioEngine::new uses 1 << 40 (~265 days of headroom at 48khz)
    ///
    /// why: AudioEngine::seek derives target_frame as clock_now.saturating_sub(seek_position_frames),
    /// which only holds if clock_now is at least as large as the seek target
    /// a clock starting at 0 underflows on an early forward seek,
    /// saturating_sub clamps to '0', and 'target_frame' stays wrong for the rest of that track's playback
    pub fn starting_at(frames: u64) -> Arc<Self> {
        Arc::new(Self { frames: AtomicU64::new(frames) })
    }

    /// current frame count, cheap and wait-free
    #[inline]
    pub fn now(&self) -> u64 {
        self.frames.load(Ordering::Acquire)
    }

    /// advance the clock by 'frames' => called once per render pull, by one writer only
    #[inline]
    pub fn advance(&self, frames: u64) {
        self.frames.fetch_add(frames, Ordering::AcqRel);
    }
}

// =============================================================================
// GatedSource => silent until its target frame, then live, forever after
// =============================================================================

/// wraps an inner 'Source' and gates it against a shared clock:
/// silence until the clock reaches this source's target frame, then transparent passthrough
/// target is an AtomicU64 so the decision thread can rewrite it with no handshake
///
/// generalized per-source replacement for CrossfadeSource's active: Arc<AtomicBool>
/// same "silent => live" shape, keyed to an absolute frame number instead of a boolean flip
pub struct GatedSource<S: Source<Item = f32>> {
    inner: S,
    clock: Arc<SharedClock>,
    /// frame (per the shared clock) at which this source starts emitting real samples
    /// u64::MAX means "never" => default state until the decision thread writes a target
    target_frame: Arc<AtomicU64>,
    paused: Option<Arc<AtomicBool>>,
    /// tracks position within an interleaved frame while paused,
    /// mirroring PausableQueue's frame_pos
    /// needed so an unpause lands back on a channel-0 boundary
    frame_pos: usize,
    channels: NonZero<u16>,
    /// length, in frames, of an equal-power fade-in ramp starting at target_frame
    /// '0' means no ramp
    /// used for the first play() and gapless/instant-skip handoffs
    /// set together with target_frame by schedule_fade_in_at below
    fade_in_frames: Arc<AtomicU64>,
    /// frame at which this (already-live) source should start fading out toward silence
    /// UNSCHEDULED = never fades out => default for every source
    fade_out_at: Arc<AtomicU64>,
    /// length, in frames, of the fade-out ramp starting at fade_out_at
    /// only meaningful once fade_out_at != UNSCHEDULED
    fade_out_frames: Arc<AtomicU64>,
    automix_enabled: Arc<AtomicBool>,
    automix_intensity: Arc<AtomicU32>, // 0-100%
    retired: Arc<AtomicBool>,
    bass_filters: Vec<crate::audio::dsp::BiquadFilter>,
    channel_index: usize,
    /// crossfade curve type for fade in/out
    crossfade_curve: Arc<AtomicU8>,
}

/// sentinel written into target_frame meaning "not scheduled => stay silent forever"
/// reused for fade_out_at with the same meaning ("never fades out")
pub const UNSCHEDULED: u64 = u64::MAX;

impl<S: Source<Item = f32>> GatedSource<S> {
    /// 'target' is shared (Arc)
    /// so callers can hand a clone to the decision thread and keep writing new target frames after registration with the mixer
    pub fn new(inner: S, clock: Arc<SharedClock>, target: Arc<AtomicU64>) -> Self {
        let channels = inner.channels();
        let sample_rate = inner.sample_rate();
        let ch_count = channels.get() as usize;
        let bass_filters = (0..ch_count)
            .map(|_| crate::audio::dsp::BiquadFilter::new_low_pass(150.0, 0.707, sample_rate))
            .collect();

        Self {
            inner,
            clock,
            target_frame: target,
            paused: None,
            frame_pos: 0,
            channels,
            fade_in_frames: Arc::new(AtomicU64::new(0)),
            fade_out_at: Arc::new(AtomicU64::new(UNSCHEDULED)),
            fade_out_frames: Arc::new(AtomicU64::new(0)),
            automix_enabled: Arc::new(AtomicBool::new(false)),
            automix_intensity: Arc::new(AtomicU32::new(50)), // 0-100%, default 50%
            retired: Arc::new(AtomicBool::new(false)),
            bass_filters,
            channel_index: 0,
            crossfade_curve: Arc::new(AtomicU8::new(0)), // 0 = Linear
        }
    }

    pub fn retired_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.retired)
    }

    pub fn with_automix(mut self, automix: Arc<AtomicBool>) -> Self {
        self.automix_enabled = automix;
        self
    }

    pub fn with_automix_intensity(mut self, intensity: Arc<AtomicU32>) -> Self {
        self.automix_intensity = intensity;
        self
    }

    pub fn with_crossfade_curve(mut self, curve: Arc<AtomicU8>) -> Self {
        self.crossfade_curve = curve;
        self
    }

    /// convenience constructor when the caller doesn't need the target handle separately
    /// (tests, or a source scheduled once at construction)
    pub fn new_unscheduled(inner: S, clock: Arc<SharedClock>) -> (Self, Arc<AtomicU64>) {
        let target = Arc::new(AtomicU64::new(UNSCHEDULED));
        (Self::new(inner, clock, Arc::clone(&target)), target)
    }

    /// attach a shared pause flag, replacing PausableQueue
    /// pausing gates to silence without touching the decoder
    /// inner.next is never called while paused, so decode position is preserved exactly
    pub fn with_pause(mut self, paused: Arc<AtomicBool>) -> Self {
        self.paused = Some(paused);
        self
    }

    /// handles to this source's fade envelope,
    /// so a GatedTrackHandle built alongside it (see dual_track.rs) can rewrite them later
    pub fn fade_handles(&self) -> (Arc<AtomicU64>, Arc<AtomicU64>, Arc<AtomicU64>) {
        (
            Arc::clone(&self.fade_in_frames),
            Arc::clone(&self.fade_out_at),
            Arc::clone(&self.fade_out_frames),
        )
    }

    /// equal-power fade-in gain: 0 at ramp start, 1 once complete
    #[inline]
    fn fade_in_gain(now: u64, target: u64, fade_in_frames: u64, curve: CrossfadeCurve) -> f32 {
        if fade_in_frames == 0 {
            return 1.0; // hard cut => no ramp requested
        }
        let since = now.saturating_sub(target);
        if since >= fade_in_frames {
            return 1.0; // ramp complete
        }
        let progress = since as f32 / fade_in_frames as f32;
        curve.apply(progress)
    }

    /// equal-power fade-out gain: 1 before ramp starts, 0 once complete
    /// the cos counterpart to fade_in_gain's sin
    /// together they sum to a constant-power crossfade (sin^2+cos^2=1)
    #[inline]
    fn fade_out_gain(now: u64, fade_out_at: u64, fade_out_frames: u64, curve: CrossfadeCurve) -> f32 {
        if fade_out_at == UNSCHEDULED || now < fade_out_at {
            return 1.0; // not fading out (yet)
        }
        let fade_out_frames = fade_out_frames.max(1);
        let since = now - fade_out_at;
        if since >= fade_out_frames {
            return 0.0; // ramp complete => fully silent
        }
        let progress = since as f32 / fade_out_frames as f32;
        curve.apply(1.0 - progress)
    }
}

impl<S: Source<Item = f32>> Iterator for GatedSource<S> {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        // Once retired by play()/stop(), return None immediately so rodio::mixer::Mixer drops this source and its File FD
        if self.retired.load(Ordering::Acquire) {
            return None;
        }

        // acquire, paired with set_paused's release store
        // needed , so observing is_paused == false here also guarantees this thread sees
        // resume()'s shift_forward() writes to target_frame/fade_out_at, not stale values
        let is_paused = self.paused.as_ref().is_some_and(|p| p.load(Ordering::Acquire));
        let ch = self.channels.get() as usize;

        // paused, or mid-frame catch-up after a pause landed off a channel-0 boundary:
        // emit silence, don't touch the clock/target comparison or the decoder
        // a paused source's inner never advances => resuming picks up exactly where it left off
        if is_paused || self.frame_pos != 0 {
            self.frame_pos = (self.frame_pos + 1) % ch;
            return Some(0.0);
        }

        let now = self.clock.now();
        let target = self.target_frame.load(Ordering::Acquire);

        if now < target {
            // not yet time => emit silence without touching the decoder at all
            // an unscheduled/not-yet-due source costs nothing but a comparison
            return Some(0.0);
        }

        // fully faded out (a crossfade against this source completed)
        // stay cheap-silent without touching the decoder
        let fade_out_at = self.fade_out_at.load(Ordering::Acquire);
        let fade_out_frames = self.fade_out_frames.load(Ordering::Acquire);
        if fade_out_at != UNSCHEDULED {
            let since = now.saturating_sub(fade_out_at);
            if since >= fade_out_frames.max(1) {
                return Some(0.0);
            }
        }

        let fade_in_frames = self.fade_in_frames.load(Ordering::Acquire);
        let curve = CrossfadeCurve::from_u8(self.crossfade_curve.load(Ordering::Acquire));
        let gain = Self::fade_in_gain(now, target, fade_in_frames, curve)
            * Self::fade_out_gain(now, fade_out_at, fade_out_frames, curve);

        // reached (or past) the target => pull real audio
        // once inner is exhausted keep emitting silence rather than None:
        // per rodio::mixer::MixerSource::next, a source returning None is dropped from the mixer entirely
        let s = match self.inner.next() {
            Some(s) => s,
            None => return Some(0.0),
        };

        let ch_idx = self.channel_index;
        self.channel_index = (self.channel_index + 1) % ch;

        let is_fading_in = fade_in_frames > 0 && now >= target && (now - target) < fade_in_frames;
        let is_fading_out = fade_out_at != UNSCHEDULED && now >= fade_out_at && (now - fade_out_at) < fade_out_frames.max(1);

        if (is_fading_in || is_fading_out) && self.automix_enabled.load(Ordering::Relaxed) {
            let s_low = if ch_idx < self.bass_filters.len() {
                self.bass_filters[ch_idx].process(s)
            } else {
                0.0
            };
            let s_high = s - s_low;

            let intensity = (self.automix_intensity.load(Ordering::Relaxed) as f32 / 100.0).clamp(0.0, 1.0);
            let max_bass_cut_db = -24.0 * intensity; // -24dB max bass cut at 100% intensity
            let max_bass_mult = 10.0f32.powf(max_bass_cut_db / 20.0); // Convert dB to linear multiplier

            let mut bass_mult = 1.0f32;
            if is_fading_out {
                let prog = (now - fade_out_at) as f32 / fade_out_frames.max(1) as f32;
                bass_mult *= (1.0 - prog * 2.0).clamp(0.0, 1.0);
            }
            if is_fading_in {
                let prog = (now - target) as f32 / fade_in_frames as f32;
                bass_mult *= ((prog - 0.5) * 2.0).clamp(0.0, 1.0);
            }

            // Apply intensity scaling: bass_mult goes from 1.0 down to max_bass_mult,
            // and blend low-band gain with normal crossfade gain so 0% intensity == exact unity.
            bass_mult = 1.0 - (1.0 - bass_mult) * (1.0 - max_bass_mult);
            let low_gain = gain + (bass_mult - gain) * intensity;

            let out = s_low * low_gain + s_high * gain;
            return Some(out);
        }

        Some(s * gain)
    }
}

impl<S: Source<Item = f32>> Source for GatedSource<S> {
    #[inline]
    fn channels(&self) -> NonZero<u16> {
        self.channels
    }

    #[inline]
    fn sample_rate(&self) -> NonZero<u32> {
        self.inner.sample_rate()
    }

    #[inline]
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }

    #[inline]
    fn total_duration(&self) -> Option<std::time::Duration> {
        self.inner.total_duration()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::source::SineWave;

    #[test]
    fn fade_in_gain_linear() {
        let curve = CrossfadeCurve::Linear;
        let gain = GatedSource::<SineWave>::fade_in_gain(100, 100, 100, curve);
        assert_eq!(gain, 0.0);

        let gain = GatedSource::<SineWave>::fade_in_gain(150, 100, 100, curve);
        assert!((gain - 0.5).abs() < 0.01);

        let gain = GatedSource::<SineWave>::fade_in_gain(200, 100, 100, curve);
        assert_eq!(gain, 1.0);
    }

    #[test]
    fn fade_in_gain_log() {
        let curve = CrossfadeCurve::Log;
        let gain = GatedSource::<SineWave>::fade_in_gain(100, 100, 100, curve);
        assert_eq!(gain, 0.0);

        let gain = GatedSource::<SineWave>::fade_in_gain(150, 100, 100, curve);
        // log curve log10(1 + 9x) at 0.5 progress is ~0.74 (> 0.5, < 1.0)
        assert!(gain > 0.5 && gain < 1.0);

        let gain = GatedSource::<SineWave>::fade_in_gain(200, 100, 100, curve);
        assert_eq!(gain, 1.0);
    }

    #[test]
    fn fade_in_gain_scurve() {
        let curve = CrossfadeCurve::SCurve;
        let gain = GatedSource::<SineWave>::fade_in_gain(100, 100, 100, curve);
        assert_eq!(gain, 0.0);

        let gain = GatedSource::<SineWave>::fade_in_gain(150, 100, 100, curve);
        // smoothstep at 0.5 should be 0.5
        assert!((gain - 0.5).abs() < 0.01);

        let gain = GatedSource::<SineWave>::fade_in_gain(200, 100, 100, curve);
        assert_eq!(gain, 1.0);
    }

    #[test]
    fn crossfade_curve_from_u8() {
        assert_eq!(CrossfadeCurve::from_u8(0), CrossfadeCurve::Linear);
        assert_eq!(CrossfadeCurve::from_u8(1), CrossfadeCurve::Log);
        assert_eq!(CrossfadeCurve::from_u8(2), CrossfadeCurve::SCurve);
        assert_eq!(CrossfadeCurve::from_u8(3), CrossfadeCurve::Linear);
    }
}