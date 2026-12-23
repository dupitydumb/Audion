//! Regression tests verifying Critical, High, and Medium Rust Core & Platform
//! audio playback audit mitigations (CORE-01..CORE-17, PLAT-01..PLAT-14).
//!
//! Run locally with: `cargo test --manifest-path src-tauri/Cargo.toml tests_playback_audit`

use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rodio::Source;

use super::dsp::{EqBand, EqSettings, FilterBank, FilterType, Limiter};
use super::gated::{CrossfadeCurve, GatedSource, SharedClock};
use super::symphonia::db_to_linear;

struct ConstSource {
    val: f32,
    remaining: usize,
    channels: NonZero<u16>,
    sample_rate: NonZero<u32>,
}

impl Iterator for ConstSource {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        Some(self.val)
    }
}

impl Source for ConstSource {
    fn current_span_len(&self) -> Option<usize> {
        Some(self.remaining)
    }
    fn channels(&self) -> NonZero<u16> {
        self.channels
    }
    fn sample_rate(&self) -> NonZero<u32> {
        self.sample_rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[test]
fn core_02_log_crossfade_curve_is_monotonic_on_unit_interval() {
    let v0 = CrossfadeCurve::Log.apply(0.0);
    let v25 = CrossfadeCurve::Log.apply(0.25);
    let v50 = CrossfadeCurve::Log.apply(0.5);
    let v75 = CrossfadeCurve::Log.apply(0.75);
    let v100 = CrossfadeCurve::Log.apply(1.0);

    assert!((v0 - 0.0).abs() < 1e-6, "Log(0.0) should be 0.0, got {v0}");
    assert!(v25 > 0.0 && v25 < v50, "Log must increase: {v25} < {v50}");
    assert!(v50 > 0.5 && v50 < v75, "Log(0.5) should be > 0.5, got {v50}");
    assert!(v75 < v100, "Log(0.75) < Log(1.0): {v75} < {v100}");
    assert!((v100 - 1.0).abs() < 1e-6, "Log(1.0) should be 1.0, got {v100}");
}

#[test]
fn core_02_gated_source_honors_shared_crossfade_curve_handle() {
    let sr = NonZero::new(48_000).unwrap();
    let ch = NonZero::new(1).unwrap();
    let clock = SharedClock::new();
    let target = Arc::new(AtomicU64::new(0));
    let curve = Arc::new(AtomicU8::new(1)); // 1 = Log

    let src = ConstSource {
        val: 1.0,
        remaining: 1000,
        channels: ch,
        sample_rate: sr,
    };
    let mut gated = GatedSource::new(src, Arc::clone(&clock), Arc::clone(&target))
        .with_crossfade_curve(Arc::clone(&curve));
    let (fade_in, _, _) = gated.fade_handles();
    fade_in.store(100, Ordering::Release);

    // Advance clock to 50% of fade_in
    clock.advance(50);
    let sample = gated.next().expect("sample at midpoint");
    // Log(0.5) = log10(5.5) ~= 0.74036 (distinct from linear 0.5 and old broken 0.0)
    assert!(
        sample > 0.70 && sample < 0.78,
        "Expected Log curve midpoint (~0.74), got {sample}"
    );
}

#[test]
fn core_03_automix_zero_intensity_has_no_bass_boost() {
    let sr = NonZero::new(48_000).unwrap();
    let ch = NonZero::new(1).unwrap();
    let clock = SharedClock::new();
    let target = Arc::new(AtomicU64::new(0));
    let automix_enabled = Arc::new(AtomicBool::new(true));
    let automix_intensity = Arc::new(AtomicU32::new(0)); // 0% intensity

    let src = ConstSource {
        val: 1.0,
        remaining: 200,
        channels: ch,
        sample_rate: sr,
    };
    let mut gated = GatedSource::new(src, Arc::clone(&clock), Arc::clone(&target))
        .with_automix(automix_enabled)
        .with_automix_intensity(automix_intensity);
    let (fade_in, _, _) = gated.fade_handles();
    fade_in.store(100, Ordering::Release);

    // At 50% linear fade-in with 0% automix intensity, output must equal exact linear gain (0.5)
    clock.advance(50);
    let sample = gated.next().expect("sample");
    assert!(
        (sample - 0.5).abs() < 1e-4,
        "Automix at 0% intensity must equal normal crossfade gain (0.5), got {sample}"
    );
}

#[test]
fn core_13_filter_bank_and_limiter_sanitize_nan_and_bounds() {
    let sr = NonZero::new(48_000).unwrap();
    let mut bank = FilterBank::new(2, sr);
    let bad_settings = EqSettings {
        enabled: true,
        preamp_db: 0.0,
        bands: vec![
            EqBand {
                frequency: f32::NAN,
                gain: 6.0,
                q: 1.0,
                filter_type: FilterType::Peaking,
                enabled: true,
            },
            EqBand {
                frequency: 1000.0,
                gain: f32::INFINITY,
                q: 1.0,
                filter_type: FilterType::Peaking,
                enabled: true,
            },
        ],
    };
    bank.rebuild(&bad_settings);

    // NaN input must return finite 0.0 and never poison state
    assert_eq!(bank.process(f32::NAN, 0), 0.0);
    let follow_up = bank.process(0.5, 0);
    assert!(follow_up.is_finite(), "FilterBank poisoned after NaN: {follow_up}");

    // Out-of-bounds channel must not panic
    let oob = bank.process(0.25, 99);
    assert!(oob.is_finite());

    // LookaheadLimiter must sanitize NaN/Inf frames without poisoning output
    let mut limiter = Limiter::new(2, sr);
    let mut out = [0.0f32; 2];
    for _ in 0..64 {
        if limiter.push_frame(&[f32::NAN, f32::INFINITY], &mut out) {
            assert!(out[0].is_finite() && out[1].is_finite());
        }
    }
    for _ in 0..64 {
        if limiter.push_frame(&[0.5, -0.5], &mut out) {
            assert!(out[0].is_finite() && out[1].is_finite());
        }
    }
    while limiter.flush(&mut out) {
        assert!(out[0].is_finite() && out[1].is_finite());
    }
}

#[test]
fn core_14_db_to_linear_clamps_and_guards_non_finite() {
    assert_eq!(db_to_linear(f32::NAN), 1.0);
    assert_eq!(db_to_linear(f32::INFINITY), 1.0);
    assert_eq!(db_to_linear(f32::NEG_INFINITY), 1.0);
    assert!((db_to_linear(0.0) - 1.0).abs() < 1e-6);
    // Clamped to +6 dB (~1.995x) and -24 dB (~0.063x)
    assert!((db_to_linear(100.0) - 10.0f32.powf(6.0 / 20.0)).abs() < 1e-5);
    assert!((db_to_linear(-100.0) - 10.0f32.powf(-24.0 / 20.0)).abs() < 1e-5);
}

#[test]
fn plat_02_and_plat_13_smtc_sanitization_and_windows_cover_url() {
    use crate::integrations::smtc::{format_windows_cover_url, sanitize_smtc_secs};

    assert_eq!(sanitize_smtc_secs(Some(f64::NAN)), None);
    assert_eq!(sanitize_smtc_secs(Some(f64::INFINITY)), None);
    assert_eq!(sanitize_smtc_secs(Some(-1.0)), None);
    assert_eq!(sanitize_smtc_secs(Some(42.5)), Some(Duration::from_secs_f64(42.5)));

    assert_eq!(
        format_windows_cover_url("https://cdn.example.com/art.jpg"),
        "https://cdn.example.com/art.jpg"
    );
    assert_eq!(
        format_windows_cover_url(r"C:\Users\My Music\Album #1\cover.jpg"),
        "file:///C:/Users/My%20Music/Album%20%231/cover.jpg"
    );
}

#[test]
fn plat_12_android_pack_f32_to_pcm_sanitizes_nan() {
    use super::output::android::{pack_f32_to_pcm, AndroidSampleKind};

    let input = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.5];
    let mut out = Vec::new();

    for kind in [
        AndroidSampleKind::F32,
        AndroidSampleKind::S32,
        AndroidSampleKind::S24P,
        AndroidSampleKind::S16,
    ] {
        pack_f32_to_pcm(&input, kind, &mut out);
        assert!(!out.is_empty());
        if matches!(kind, AndroidSampleKind::F32) {
            for chunk in out.chunks_exact(4) {
                let val = f32::from_le_bytes(chunk.try_into().unwrap());
                assert!(val.is_finite(), "Packed F32 sample must be finite, got {val}");
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn plat_11_alsa_format_rank_and_canonical_labels() {
    use super::output::alsa::{canonical_sample_format_label, sample_format_rank};

    assert!(
        sample_format_rank(cpal::SampleFormat::I24) < sample_format_rank(cpal::SampleFormat::I16),
        "I24 must rank above I16"
    );
    assert_eq!(canonical_sample_format_label(cpal::SampleFormat::F32), "f32le");
    assert_eq!(canonical_sample_format_label(cpal::SampleFormat::I32), "s32le");
    assert_eq!(canonical_sample_format_label(cpal::SampleFormat::I24), "s24le");
    assert_eq!(canonical_sample_format_label(cpal::SampleFormat::I16), "s16le");
}
