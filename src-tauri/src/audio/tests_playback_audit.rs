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
    // souvlaki strips "file://" via trim_start_matches("file://") and feeds the result
    // straight to WinRT StorageFile::GetFileFromPathAsync (raw backslash path, no %20).
    let local = format_windows_cover_url(r"C:\Users\My Music\Album #1\cover.jpg");
    assert_eq!(local, r"file://C:\Users\My Music\Album #1\cover.jpg");
    assert_eq!(
        local.trim_start_matches("file://"),
        r"C:\Users\My Music\Album #1\cover.jpg"
    );

    assert_eq!(
        format_windows_cover_url("C:/Users/My Music/cover.jpg"),
        r"file://C:\Users\My Music\cover.jpg"
    );
    assert_eq!(
        format_windows_cover_url("file:///C:/Users/My Music/cover.jpg"),
        r"file://C:\Users\My Music\cover.jpg"
    );
    assert_eq!(
        format_windows_cover_url(r"\\?\C:\Users\My Music\cover.jpg"),
        r"file://C:\Users\My Music\cover.jpg"
    );
    assert_eq!(
        format_windows_cover_url(r"\\server\share\Album\cover.jpg"),
        r"file://\\server\share\Album\cover.jpg"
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

// =============================================================================
// Phase 1-4 Chaos Fault-Injection, DSP Parity, Radio/HLS, and CUE Tests
// =============================================================================

fn build_pcm_wav_bytes(sample_rate: u32, channels: u16, frames: usize, value: f32) -> Vec<u8> {
    let sample_i16 = (value.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
    let data_bytes = (frames * channels as usize * 2) as u32;
    let byte_rate = sample_rate * channels as u32 * 2;
    let block_align = channels * 2;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for _ in 0..(frames * channels as usize) {
        out.extend_from_slice(&sample_i16.to_le_bytes());
    }
    out
}

#[test]
fn chaos_01_corrupt_mp3_frame_run_terminates_cleanly() {
    use std::io::Write;
    use std::time::Instant;
    use crossbeam::channel::unbounded;
    use super::mod_types::AudioEvent;
    use super::symphonia::{RefillResult, SymphoniaSource, MAX_CONSECUTIVE_DECODE_ERRORS};

    // Build a synthetic stream with 1 valid MP3 header + 200 corrupt frames, OR feed a
    // synthetic FormatReader + AudioDecoder directly to verify the exact 64-error cap.
    struct FailingDecoder {
        calls: Arc<AtomicU32>,
    }

    impl symphonia::core::codecs::audio::AudioDecoder for FailingDecoder {
        fn codec_info(&self) -> &symphonia::core::codecs::CodecInfo {
            static INFO: symphonia::core::codecs::CodecInfo = symphonia::core::codecs::CodecInfo {
                short_name: "mp3",
                long_name: "Test Failing MP3 Decoder",
                profiles: &[],
            };
            &INFO
        }
        fn reset(&mut self) {}
        fn codec_params(&self) -> &symphonia::core::codecs::audio::AudioCodecParameters {
            unimplemented!("not used in refill test")
        }
        fn decode_ref(
            &mut self,
            _packet: &symphonia::core::packet::PacketRef<'_>,
        ) -> symphonia::core::errors::Result<symphonia::core::audio::GenericAudioBufferRef<'_>> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            Err(symphonia::core::errors::Error::DecodeError("corrupt mp3 frame"))
        }
        fn finalize(&mut self) -> symphonia::core::codecs::audio::FinalizeResult {
            Default::default()
        }
        fn last_decoded(&self) -> symphonia::core::audio::GenericAudioBufferRef<'_> {
            unimplemented!("not used in refill test")
        }
    }

    // Create a valid 200-frame WAV container so Symphonia's real FormatReader emits > 100 packets,
    // then swap in FailingDecoder so every decode() returns DecodeError.
    let wav = build_pcm_wav_bytes(44100, 2, 44100 * 5, 0.25);
    let tmp = std::env::temp_dir().join(format!(
        "audion_chaos01_{}.wav",
        std::process::id()
    ));
    std::fs::File::create(&tmp).unwrap().write_all(&wav).unwrap();

    let (_seek_tx, seek_rx) = unbounded();
    let (_rep_tx, rep_rx) = unbounded();
    let (evt_tx, evt_rx) = unbounded();
    let mut src = SymphoniaSource::open(
        tmp.to_str().unwrap(),
        None,
        seek_rx,
        rep_rx,
        evt_tx,
        1,
        Arc::new(AtomicU32::new(1.0f32.to_bits())),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
        NonZero::new(2).unwrap(),
    )
    .expect("open wav");
    let decode_calls = Arc::new(AtomicU32::new(0));
    src.decoder = Box::new(FailingDecoder {
        calls: Arc::clone(&decode_calls),
    });

    let start = Instant::now();
    let res = src.refill();
    let elapsed = start.elapsed();

    let _ = std::fs::remove_file(&tmp);

    assert_eq!(res, RefillResult::Error, "refill must return Error after 64 consecutive decode errors");
    assert_eq!(decode_calls.load(Ordering::Relaxed), MAX_CONSECUTIVE_DECODE_ERRORS);
    assert!(elapsed < Duration::from_millis(200), "must abort quickly without spinning, took {:?}", elapsed);

    let mut saw_fatal = false;
    while let Ok(evt) = evt_rx.try_recv() {
        if let AudioEvent::Error { recoverable, .. } = evt {
            if !recoverable {
                saw_fatal = true;
            }
        }
    }
    assert!(saw_fatal, "must emit non-recoverable AudioEvent::Error on decode-error abort");
}

#[test]
fn chaos_02_truncated_flac_emits_clean_eof_without_panic() {
    use std::io::Write;
    use crossbeam::channel::unbounded;
    use super::symphonia::SymphoniaSource;

    // Truncated WAV (claims 10 seconds in header, actually truncated mid-frame after 200 bytes)
    let mut wav = build_pcm_wav_bytes(44100, 2, 44100 * 2, 0.4);
    wav.truncate(44 + 201); // odd byte count mid-frame
    let tmp = std::env::temp_dir().join(format!(
        "audion_chaos02_{}.wav",
        std::process::id()
    ));
    std::fs::File::create(&tmp).unwrap().write_all(&wav).unwrap();

    let (_seek_tx, seek_rx) = unbounded();
    let (_rep_tx, rep_rx) = unbounded();
    let (evt_tx, _evt_rx) = unbounded();
    let mut src = SymphoniaSource::open(
        tmp.to_str().unwrap(),
        None,
        seek_rx,
        rep_rx,
        evt_tx,
        2,
        Arc::new(AtomicU32::new(1.0f32.to_bits())),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
        NonZero::new(2).unwrap(),
    )
    .expect("open truncated file");

    let mut count = 0usize;
    for s in src.by_ref() {
        assert!(s.is_finite(), "truncated stream yielded non-finite sample: {s}");
        count += 1;
        assert!(count < 100_000, "truncated stream must terminate cleanly");
    }
    let _ = std::fs::remove_file(&tmp);
    assert!(count > 0, "should decode available frames before clean EOF");
}

#[test]
fn chaos_03_ring_buffer_survives_network_blackhole_and_resumes() {
    use crossbeam::channel::unbounded;
    use super::mod_types::AudioEvent;
    use super::ring_buffer::BufferedAudioSource;

    struct StallingSource {
        produced: usize,
        total: usize,
        stalled_once: bool,
    }

    impl Iterator for StallingSource {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            if self.produced >= self.total {
                return None;
            }
            // Inject a 250ms stall after 512 samples (simulating network blackhole)
            if self.produced == 512 && !self.stalled_once {
                self.stalled_once = true;
                std::thread::sleep(Duration::from_millis(250));
            }
            self.produced += 1;
            Some(0.5)
        }
    }

    impl Source for StallingSource {
        fn current_span_len(&self) -> Option<usize> {
            Some(self.total.saturating_sub(self.produced))
        }
        fn channels(&self) -> NonZero<u16> {
            NonZero::new(1).unwrap()
        }
        fn sample_rate(&self) -> NonZero<u32> {
            NonZero::new(8000).unwrap()
        }
        fn total_duration(&self) -> Option<Duration> {
            None
        }
    }

    let (evt_tx, evt_rx) = unbounded();
    let total_samples = 4096;
    let mock = StallingSource {
        produced: 0,
        total: total_samples,
        stalled_once: false,
    };
    let mut buffered = BufferedAudioSource::with_config(
        mock,
        Some(evt_tx),
        42,
        2048,
        512,
        Arc::new(AtomicBool::new(false)),
    );

    let mut non_zero_samples = 0usize;
    let mut total_pulled = 0usize;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        match buffered.next() {
            Some(s) => {
                assert!(s.is_finite(), "ring buffer emitted NaN/Inf: {s}");
                if s.abs() > 0.01 {
                    non_zero_samples += 1;
                }
                total_pulled += 1;
                if buffered.is_buffering_handle().load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            None => break,
        }
    }

    let mut events = Vec::new();
    while let Ok(e) = evt_rx.try_recv() {
        if let AudioEvent::Buffering { buffering, .. } = e {
            events.push(buffering);
        }
    }

    assert!(
        events.contains(&true) && events.contains(&false),
        "expected Buffering(true) -> Buffering(false) transition, got {:?}",
        events
    );
    assert!(
        non_zero_samples >= total_samples - 64,
        "expected continuous sample delivery across stall (non_zero={}, total={})",
        non_zero_samples,
        total_pulled
    );
}

#[test]
fn chaos_04_mid_stream_403_triggers_stream_needs_refresh() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use crossbeam::channel::unbounded;
    use super::mod_types::AudioEvent;
    use super::symphonia::SymphoniaSource;

    // 4-second stereo WAV (~705 KB): first 300 KB (> 256 KB prefetch) succeeds, subsequent range returns 403 Forbidden.
    let wav = Arc::new(build_pcm_wav_bytes(44100, 2, 44100 * 4, 0.3));
    let total_len = wav.len();
    let cutoff = 300 * 1024;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let wav_srv = Arc::clone(&wav);
    let stop_srv = Arc::new(AtomicBool::new(false));
    let stop_srv_bg = Arc::clone(&stop_srv);
    let drop_after_open = Arc::new(AtomicBool::new(false));
    let drop_after_open_bg = Arc::clone(&drop_after_open);

    std::thread::spawn(move || {
        listener.set_nonblocking(true).ok();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !stop_srv_bg.load(Ordering::Relaxed) && std::time::Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let wav_c = Arc::clone(&wav_srv);
                    let drop_c = Arc::clone(&drop_after_open_bg);
                    let stop_c = Arc::clone(&stop_srv_bg);
                    std::thread::spawn(move || {
                        stream.set_nonblocking(false).ok();
                        stream.set_read_timeout(Some(Duration::from_secs(2))).ok();
                        let mut req_buf = [0u8; 2048];
                        let n = stream.read(&mut req_buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&req_buf[..n]);
                        let first_line = req.lines().next().unwrap_or("");
                        if first_line.starts_with("HEAD ") {
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                                total_len
                            );
                            let _ = stream.write_all(resp.as_bytes());
                            return;
                        }
                        let range_start: Option<usize> = req
                            .lines()
                            .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                            .and_then(|l| l.split("bytes=").nth(1))
                            .and_then(|r| r.split('-').next())
                            .and_then(|s| s.trim().parse().ok());

                        match range_start {
                            Some(start) if !drop_c.load(Ordering::Acquire) && start >= total_len.saturating_sub(4096) => {
                                // Allow Symphonia's initial probe tail-metadata check (e.g. ID3v1)
                                // while the signed URL is still valid during open().
                                let end = total_len - 1;
                                let body = &wav_c[start..=end];
                                let header = format!(
                                    "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/wav\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                                    start,
                                    end,
                                    total_len,
                                    body.len()
                                );
                                let _ = stream.write_all(header.as_bytes());
                                let _ = stream.write_all(body);
                            }
                            Some(start) if start >= cutoff => {
                                let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                                let _ = stream.write_all(resp.as_bytes());
                            }
                            Some(start) => {
                                let end = (cutoff - 1).min(total_len - 1);
                                let body = &wav_c[start..=end];
                                let header = format!(
                                    "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/wav\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                                    start,
                                    end,
                                    total_len,
                                    body.len()
                                );
                                let _ = stream.write_all(header.as_bytes());
                                let _ = stream.write_all(body);
                            }
                            None => {
                                // Initial GET sends 264 KB to complete stream-download's 256 KB prefetch,
                                // then sends the next 36 KB chunk so stream-download enters write() and
                                // wakes any waiting probe read immediately, then holds open until open() finishes.
                                let prefetch_kick = 264 * 1024;
                                let header = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                                    total_len
                                );
                                let _ = stream.write_all(header.as_bytes());
                                let _ = stream.write_all(&wav_c[..prefetch_kick]);
                                let _ = stream.flush();
                                std::thread::sleep(Duration::from_millis(25));
                                let _ = stream.write_all(&wav_c[prefetch_kick..cutoff]);
                                let _ = stream.flush();
                                let wait_until = std::time::Instant::now() + Duration::from_secs(5);
                                while !drop_c.load(Ordering::Acquire)
                                    && !stop_c.load(Ordering::Acquire)
                                    && std::time::Instant::now() < wait_until
                                {
                                    std::thread::sleep(Duration::from_millis(5));
                                }
                            }
                        }
                    });
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let url = format!("http://{}/track.wav?clen={}", addr, total_len);
    let (_seek_tx, seek_rx) = unbounded();
    let (_rep_tx, rep_rx) = unbounded();
    let (evt_tx, evt_rx) = unbounded();

    let mut src = SymphoniaSource::open(
        &url,
        None,
        seek_rx,
        rep_rx,
        evt_tx,
        77,
        Arc::new(AtomicU32::new(1.0f32.to_bits())),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
        NonZero::new(2).unwrap(),
    )
    .expect("open mock 206->403 HTTP WAV");

    // Stream has probed cleanly; now drop the initial socket at 256 KB so the range resume gets 403
    drop_after_open.store(true, Ordering::Release);

    // Drain until Symphonia hits the 403 boundary
    for _ in src.by_ref() {}
    stop_srv.store(true, Ordering::Relaxed);

    let mut refresh_pos: Option<f64> = None;
    while let Ok(evt) = evt_rx.try_recv() {
        if let AudioEvent::StreamNeedsRefresh { generation, position_secs, .. } = evt {
            assert_eq!(generation, 77);
            refresh_pos = Some(position_secs);
        }
    }
    let pos = refresh_pos.expect("expected StreamNeedsRefresh on mid-stream 403");
    assert!(
        pos > 0.5 && pos < 3.5,
        "expected position_secs near 256KB (~1.45s), got {:.2}s",
        pos
    );
}

#[test]
fn chaos_05_stale_session_events_ignored_during_rapid_skip() {
    use super::mod_types::AudioEvent;
    use super::player::{PlaybackPhase, PlayerState, RepeatMode, TrackRef};

    let mut fsm = PlayerState::new();
    fsm.tracks = (0..25)
        .map(|i| TrackRef {
            id: (i + 1) as i64,
            path: format!("/music/t{}.flac", i + 1),
            duration_secs: Some(180.0),
            is_streaming: false,
        })
        .collect();
    fsm.repeat = RepeatMode::Off;

    // Fire 20 rapid Play transitions
    for i in 0..20 {
        fsm.index = i;
        fsm.bump_session(PlaybackPhase::Playing);
        fsm.current_track_id = Some((i + 1) as i64);

        // Inject stale Ended and Error events from old sessions
        if fsm.session_id > 1 {
            let stale_sid = fsm.session_id - 1;
            assert!(
                fsm.apply_session_event(stale_sid, &AudioEvent::TrackFinished { generation: stale_sid }).is_none(),
                "stale TrackFinished must be ignored"
            );
            assert!(
                fsm.apply_session_event(stale_sid, &AudioEvent::error("stale error")).is_none(),
                "stale Error must be ignored"
            );
        }
    }

    assert_eq!(fsm.session_id, 20);
    assert_eq!(fsm.index, 19);
    assert_eq!(fsm.current_track_id, Some(20));
    assert_eq!(fsm.phase, PlaybackPhase::Playing);

    // Matching session event IS honored
    let directive = fsm.apply_session_event(20, &AudioEvent::TrackFinished { generation: 20 });
    assert!(directive.is_some(), "current session TrackFinished must advance");
    assert_eq!(fsm.session_id, 21);
    assert_eq!(fsm.index, 20);
}

#[test]
fn phase2_live_radio_memory_bound_and_icy_metadata() {
    use std::io::Read;
    use crossbeam::channel::unbounded;
    use super::mod_types::AudioEvent;
    use super::radio_source::{LiveRadioSource, RADIO_BUFFER_CAPACITY};

    // Synthetic infinite-style reader producing 20 MB of audio with ICY metadata every 64 KB
    const METAINT: usize = 65_536;
    const TOTAL_AUDIO_BYTES: usize = 20 * 1024 * 1024;

    struct SyntheticIcyReader {
        audio_remaining: usize,
        until_meta: usize,
        meta_idx: usize,
        pending: Vec<u8>,
        pending_pos: usize,
    }

    impl Read for SyntheticIcyReader {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let mut written = 0;
            while written < out.len() {
                if self.pending_pos < self.pending.len() {
                    let avail = self.pending.len() - self.pending_pos;
                    let n = avail.min(out.len() - written);
                    out[written..written + n]
                        .copy_from_slice(&self.pending[self.pending_pos..self.pending_pos + n]);
                    self.pending_pos += n;
                    written += n;
                    continue;
                }
                if self.audio_remaining == 0 {
                    break;
                }
                if self.until_meta == 0 {
                    self.meta_idx += 1;
                    let title = if self.meta_idx == 1 {
                        "StreamTitle='First Radio Song';"
                    } else if self.meta_idx == 100 {
                        "StreamTitle='Second Radio Song';"
                    } else {
                        ""
                    };
                    if title.is_empty() {
                        self.pending = vec![0u8];
                    } else {
                        let blocks = (title.len() + 15) / 16;
                        let mut buf = Vec::with_capacity(1 + blocks * 16);
                        buf.push(blocks as u8);
                        buf.extend_from_slice(title.as_bytes());
                        buf.resize(1 + blocks * 16, 0);
                        self.pending = buf;
                    }
                    self.pending_pos = 0;
                    self.until_meta = METAINT;
                    continue;
                }
                let take = (out.len() - written)
                    .min(self.until_meta)
                    .min(self.audio_remaining);
                out[written..written + take].fill(0xAA);
                written += take;
                self.until_meta -= take;
                self.audio_remaining -= take;
            }
            Ok(written)
        }
    }

    let reader = SyntheticIcyReader {
        audio_remaining: TOTAL_AUDIO_BYTES,
        until_meta: METAINT,
        meta_idx: 0,
        pending: Vec::new(),
        pending_pos: 0,
    };

    let (evt_tx, evt_rx) = unbounded();
    let mut radio = LiveRadioSource::from_reader_with_metaint(reader, Some(METAINT), Some(evt_tx), 9);

    let mut total_read = 0usize;
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let n = radio.read(&mut chunk).expect("read radio");
        if n == 0 {
            break;
        }
        assert!(chunk[..n].iter().all(|&b| b == 0xAA), "ICY metadata leaked into audio stream");
        total_read += n;
    }

    assert_eq!(total_read, TOTAL_AUDIO_BYTES);
    assert!(
        radio.peak_buffered_bytes() <= RADIO_BUFFER_CAPACITY,
        "radio buffer exceeded 4MB bound: {}",
        radio.peak_buffered_bytes()
    );

    let mut titles = Vec::new();
    while let Ok(evt) = evt_rx.try_recv() {
        if let AudioEvent::StreamMetadata { title, .. } = evt {
            titles.push(title);
        }
    }
    assert_eq!(titles, vec!["First Radio Song", "Second Radio Song"]);
}

#[test]
fn phase2_native_hls_vod_multi_segment_decodes_through_eq() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use crossbeam::channel::unbounded;
    use super::sources::EqSource;
    use super::symphonia::SymphoniaSource;

    // Serve a 2-segment HLS VOD playlist where segment 0 holds WAV header + first half
    // and segment 1 holds the remaining PCM frames, verifying continuous cross-segment decoding.
    let full_wav = Arc::new(build_pcm_wav_bytes(44100, 2, 44100, 0.25));
    let split = full_wav.len() / 2;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let wav_srv = Arc::clone(&full_wav);
    let stop_srv = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop_srv);

    std::thread::spawn(move || {
        listener.set_nonblocking(true).ok();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !stop_bg.load(Ordering::Relaxed) && std::time::Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_nonblocking(false).ok();
                    let mut buf = [0u8; 1024];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/");
                    if path == "/playlist.m3u8" {
                        let body = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXTINF:0.5,\n/seg0.wav\n#EXTINF:0.5,\n/seg1.wav\n#EXT-X-ENDLIST\n";
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    } else if path == "/seg0.wav" {
                        let seg = &wav_srv[..split];
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            seg.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(seg);
                    } else if path == "/seg1.wav" {
                        let seg = &wav_srv[split..];
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            seg.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(seg);
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let url = format!("http://{}/playlist.m3u8", addr);
    let (_seek_tx, seek_rx) = unbounded();
    let (_rep_tx, rep_rx) = unbounded();
    let (evt_tx, _evt_rx) = unbounded();
    let src = SymphoniaSource::open(
        &url,
        None,
        seek_rx,
        rep_rx,
        evt_tx,
        55,
        Arc::new(AtomicU32::new(1.0f32.to_bits())),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
        NonZero::new(2).unwrap(),
    )
    .expect("open native HLS playlist");

    let (_eq_tx, eq_rx) = unbounded();
    let mut eq = EqSource::new(src, &EqSettings::default(), eq_rx);

    let mut samples = 0usize;
    for s in eq.by_ref() {
        assert!(s.is_finite(), "HLS -> EqSource emitted non-finite sample: {s}");
        samples += 1;
    }
    stop_srv.store(true, Ordering::Relaxed);

    assert_eq!(samples, 44100 * 2, "must decode every sample across both HLS segments");
}

#[test]
fn phase3_audio_effects_balance_mono_speed_and_chain_verdict() {
    use super::chain::{compute_verdict_and_reasons, ChainInput, ChainVerdict};
    use super::dsp::{AudioEffectsHandle, AudioEffectsSettings, AudioEffectsSource};

    struct StereoPatternSource {
        frames_left: usize,
        left: f32,
        right: f32,
        sample_rate: NonZero<u32>,
        ch_idx: usize,
    }

    impl Iterator for StereoPatternSource {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            if self.frames_left == 0 && self.ch_idx == 0 {
                return None;
            }
            let out = if self.ch_idx == 0 {
                self.ch_idx = 1;
                self.left
            } else {
                self.ch_idx = 0;
                self.frames_left -= 1;
                self.right
            };
            Some(out)
        }
    }

    impl Source for StereoPatternSource {
        fn current_span_len(&self) -> Option<usize> {
            Some(self.frames_left * 2)
        }
        fn channels(&self) -> NonZero<u16> {
            NonZero::new(2).unwrap()
        }
        fn sample_rate(&self) -> NonZero<u32> {
            self.sample_rate
        }
        fn total_duration(&self) -> Option<Duration> {
            None
        }
    }

    let sr = NonZero::new(48_000).unwrap();

    // 1. balance = -1.0 mutes right channel
    let fx_left = AudioEffectsHandle::new(AudioEffectsSettings {
        speed: 1.0,
        balance: -1.0,
        mono_downmix: false,
    });
    let mut s_left = AudioEffectsSource::new(
        StereoPatternSource { frames_left: 16, left: 0.8, right: 0.6, sample_rate: sr, ch_idx: 0 },
        fx_left,
    );
    let l = s_left.next().unwrap();
    let r = s_left.next().unwrap();
    assert!((l - 0.8).abs() < 1e-5 && r.abs() < 1e-5, "balance=-1 must mute R: got ({l}, {r})");

    // 2. balance = +1.0 mutes left channel
    let fx_right = AudioEffectsHandle::new(AudioEffectsSettings {
        speed: 1.0,
        balance: 1.0,
        mono_downmix: false,
    });
    let mut s_right = AudioEffectsSource::new(
        StereoPatternSource { frames_left: 16, left: 0.8, right: 0.6, sample_rate: sr, ch_idx: 0 },
        fx_right,
    );
    let l = s_right.next().unwrap();
    let r = s_right.next().unwrap();
    assert!(l.abs() < 1e-5 && (r - 0.6).abs() < 1e-5, "balance=+1 must mute L: got ({l}, {r})");

    // 3. mono_downmix = true outputs identical (L+R)/2 on both channels
    let fx_mono = AudioEffectsHandle::new(AudioEffectsSettings {
        speed: 1.0,
        balance: 0.0,
        mono_downmix: true,
    });
    let mut s_mono = AudioEffectsSource::new(
        StereoPatternSource { frames_left: 16, left: 0.8, right: 0.2, sample_rate: sr, ch_idx: 0 },
        fx_mono,
    );
    let l = s_mono.next().unwrap();
    let r = s_mono.next().unwrap();
    assert!((l - 0.5).abs() < 1e-5 && (r - 0.5).abs() < 1e-5, "mono must output (L+R)/2=0.5: got ({l}, {r})");

    // 4. speed = 1.5 produces ~2/3 output frames with zero NaNs
    let input_frames = 6000usize;
    let fx_speed = AudioEffectsHandle::new(AudioEffectsSettings {
        speed: 1.5,
        balance: 0.0,
        mono_downmix: false,
    });
    let mut s_speed = AudioEffectsSource::new(
        StereoPatternSource { frames_left: input_frames, left: 0.4, right: -0.4, sample_rate: sr, ch_idx: 0 },
        fx_speed,
    );
    let mut out_samples = 0usize;
    for s in s_speed.by_ref() {
        assert!(s.is_finite(), "speed resampler yielded non-finite sample: {s}");
        out_samples += 1;
    }
    let out_frames = out_samples / 2;
    let expected = (input_frames as f64 / 1.5) as usize; // 4000
    assert!(
        out_frames.abs_diff(expected) < 400,
        "speed=1.5 should yield ~{} frames, got {}",
        expected,
        out_frames
    );

    // 5. chain.rs marks bit-perfect=false with reason `dsp_effects_active`
    let chain_input = ChainInput {
        has_track: true,
        codec: "flac".to_string(),
        source_sample_rate: 48_000,
        source_bit_depth: Some(24),
        source_channels: 2,
        output_device: "USB DAC".to_string(),
        output_host: "wasapi-exclusive".to_string(),
        output_sample_rate: 48_000,
        output_bit_depth: Some(24),
        output_format_label: Some("s24le".to_string()),
        output_channels: 2,
        exclusive_active: true,
        exclusive_mode_kind: Some("exclusive".to_string()),
        rate_match_active: false,
        exclusive_suspended: false,
        exclusive_error: None,
        resampler_active: false,
        eq_enabled: false,
        eq_active: false,
        eq_active_band_count: 0,
        eq_preamp_db: 0.0,
        audio_effects_active: true,
        playback_speed: 1.25,
        stereo_balance: 0.0,
        mono_downmix: false,
        replay_gain_enabled: false,
        replay_gain_db: None,
        limiter_enabled: false,
        skip_silence_enabled: false,
        automix_enabled: false,
        crossfade_seconds: 0,
        crossfade_active: false,
        volume: 1.0,
        output_fallback_active: false,
        output_fallback_reason: None,
    };
    let (verdict, bit_perfect, _, structured) = compute_verdict_and_reasons(&chain_input);
    assert!(!bit_perfect);
    assert_eq!(verdict, ChainVerdict::Processed);
    assert!(
        structured.iter().any(|r| r.code == "dsp_effects_active"),
        "expected dsp_effects_active structured reason"
    );
}

#[test]
fn phase4_cue_sheet_virtual_track_range_and_bounded_playback() {
    use std::io::Write;
    use crossbeam::channel::unbounded;
    use super::symphonia::SymphoniaSource;

    let dir = std::env::temp_dir().join(format!("audion_cue_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let wav_path = dir.join("album.wav");
    let cue_path = dir.join("album.cue");

    // 3-second mono WAV at 44100 Hz
    let wav = build_pcm_wav_bytes(44100, 1, 44100 * 3, 0.35);
    std::fs::File::create(&wav_path).unwrap().write_all(&wav).unwrap();

    let cue_content = r#"
PERFORMER "Test Artist"
TITLE "Test CUE Album"
FILE "album.wav" WAVE
  TRACK 01 AUDIO
    TITLE "Virtual One"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Virtual Two"
    INDEX 01 00:01:00
"#;
    std::fs::File::create(&cue_path)
        .unwrap()
        .write_all(cue_content.as_bytes())
        .unwrap();

    let scan = crate::scanner::scan_directory(dir.to_str().unwrap());
    assert_eq!(scan.audio_files.len(), 2, "expected 2 virtual CUE tracks and hidden parent WAV: {:?}", scan.audio_files);
    assert!(scan.audio_files.iter().all(|p| p.contains("#cue=")));

    let t1_path = scan.audio_files.iter().find(|p| p.contains("#cue=0-1000")).unwrap();
    let (_seek_tx, seek_rx) = unbounded();
    let (_rep_tx, rep_rx) = unbounded();
    let (evt_tx, _evt_rx) = unbounded();
    let mut src = SymphoniaSource::open(
        t1_path,
        None,
        seek_rx,
        rep_rx,
        evt_tx,
        101,
        Arc::new(AtomicU32::new(1.0f32.to_bits())),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
        NonZero::new(1).unwrap(),
    )
    .expect("open virtual CUE track 1");

    assert_eq!(src.duration, Some(Duration::from_secs(1)));
    let decoded_samples: usize = src.by_ref().count();
    let _ = std::fs::remove_dir_all(&dir);

    // Track 1 is 1.0 second = 44100 samples
    assert_eq!(decoded_samples, 44100, "CUE track 1 must stop cleanly at end_ms");
}

#[test]
fn phase3_audio_effects_rapid_speed_changes_never_panic() {
    use super::dsp::{AudioEffectsHandle, AudioEffectsSettings, AudioEffectsSource};

    struct SineStereoSource {
        frame: usize,
        total_frames: usize,
        sample_rate: NonZero<u32>,
        ch: usize,
    }
    impl Iterator for SineStereoSource {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            if self.frame >= self.total_frames {
                return None;
            }
            let phase = (self.frame as f32) * 0.05;
            let val = if self.ch == 0 { phase.sin() * 0.5 } else { phase.cos() * 0.5 };
            self.ch += 1;
            if self.ch >= 2 {
                self.ch = 0;
                self.frame += 1;
            }
            Some(val)
        }
    }
    impl rodio::Source for SineStereoSource {
        fn current_span_len(&self) -> Option<usize> { None }
        fn channels(&self) -> NonZero<u16> { NonZero::new(2).unwrap() }
        fn sample_rate(&self) -> NonZero<u32> { self.sample_rate }
        fn total_duration(&self) -> Option<Duration> { None }
    }

    let handle = AudioEffectsHandle::new(AudioEffectsSettings::default());
    let mut src = AudioEffectsSource::new(
        SineStereoSource {
            frame: 0,
            total_frames: 12_000,
            sample_rate: NonZero::new(48_000).unwrap(),
            ch: 0,
        },
        handle.clone(),
    );

    // Slam playback speed across extremes mid-stream (reproduces the rubato 3.0 ramp panic)
    let speeds = [1.0f32, 2.0, 0.5, 1.75, 0.75, 1.25, 2.0, 0.5, 1.0, 1.5, 0.5, 1.0];
    let mut produced = 0usize;
    for (idx, &sp) in speeds.iter().enumerate() {
        handle.update(AudioEffectsSettings {
            speed: sp,
            balance: if idx % 2 == 0 { -0.3 } else { 0.3 },
            mono_downmix: idx % 3 == 0,
        });
        for _ in 0..800 {
            match src.next() {
                Some(s) => {
                    assert!(s.is_finite(), "non-finite sample at speed {sp}: {s}");
                    produced += 1;
                }
                None => break,
            }
        }
    }
    assert!(produced > 4_000, "expected continuous playback across speed changes, got {produced}");
}


#[test]
fn phase3_volume_source_applies_immediately_and_bypasses_unity() {
    use super::dsp::VolumeSource;

    let vol_atomic = Arc::new(AtomicU32::new(1.0f32.to_bits()));
    let inner = ConstSource {
        val: 0.8,
        remaining: 600,
        channels: NonZero::new(2).unwrap(),
        sample_rate: NonZero::new(48_000).unwrap(),
    };
    let mut src = VolumeSource::new(inner, Arc::clone(&vol_atomic));

    // At 1.0 volume, bit-perfect unity bypass returns the exact input sample
    for _ in 0..20 {
        assert_eq!(src.next().unwrap().to_bits(), 0.8f32.to_bits());
    }

    // Drop volume to 0.25 mid-stream: must settle within 64 frames (128 stereo samples)
    vol_atomic.store(0.25f32.to_bits(), Ordering::Relaxed);
    for _ in 0..128 {
        let s = src.next().unwrap();
        assert!(s.is_finite());
    }
    for _ in 0..20 {
        let s = src.next().unwrap();
        assert!((s - 0.2).abs() < 1e-4, "expected ~0.2 after ramp, got {s}");
    }

    // Mute to 0.0 mid-stream: must reach 0.0 within 64 frames
    vol_atomic.store(0.0f32.to_bits(), Ordering::Relaxed);
    for _ in 0..128 {
        let _ = src.next().unwrap();
    }
    for _ in 0..20 {
        let s = src.next().unwrap();
        assert!(s.abs() < 1e-6, "expected silence after mute ramp, got {s}");
    }
}
