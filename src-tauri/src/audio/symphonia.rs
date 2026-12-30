use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use std::num::NonZero;
use crossbeam::channel::{Receiver, Sender};
use rodio::Source;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, RawValue, StandardTag};
use symphonia::core::formats::probe::Hint;

use super::mod_types::AudioEvent;

// =============================================================================
// REPLAY GAIN
// =============================================================================

pub(super) fn resolve_replay_gain(
    pre_scanned_db: Option<f32>,
    format: &mut Box<dyn FormatReader>,
) -> Option<f32> {
    if let Some(db) = pre_scanned_db {
        return Some(db_to_linear(db));
    }

    let metadata = format.metadata();
    let tags_iter = metadata.current()
        .map(|m| m.media.tags.as_slice())
        .unwrap_or_default()
        .iter();

    let mut track_gain_db: Option<f32> = None;
    let mut album_gain_db: Option<f32> = None;
    let mut r128_gain: Option<f32> = None;

    for tag in tags_iter {
        if let Some(ref std_tag) = tag.std {
            match std_tag {
                StandardTag::ReplayGainTrackGain(s) => {
                    track_gain_db = parse_gain_str(s);
                }
                StandardTag::ReplayGainAlbumGain(s) => {
                    album_gain_db = parse_gain_str(s);
                }
                _ => {}
            }
        } else if tag.raw.key.eq_ignore_ascii_case("R128_TRACK_GAIN") {
            if let RawValue::String(ref s) = tag.raw.value {
                if let Ok(raw) = s.trim().parse::<i32>() {
                    r128_gain = Some((raw as f32 / 256.0) + 5.0);
                }
            }
        }
    }

    let db = track_gain_db.or(album_gain_db).or(r128_gain)?;
    Some(db_to_linear(db))
}

fn parse_gain_str(s: &str) -> Option<f32> {
    let cleaned = s
        .trim()
        .trim_end_matches(['B', 'b'])
        .trim_end_matches(['d', 'D'])
        .trim();
    cleaned.parse::<f32>().ok()
}

#[inline]
pub(crate) fn db_to_linear(db: f32) -> f32 {
    if !db.is_finite() {
        return 1.0;
    }
    10.0f32.powf(db.clamp(-24.0, 6.0) / 20.0)
}

// =============================================================================
// channel_map => ITU-R BS.775 / SMPTE channel matrix for all src/dst pairs
// =============================================================================

fn channel_map(buf: &mut Vec<f32>, src_ch: u16, dst_ch: u16) {
    if src_ch == dst_ch { return; }

    const C3:  f32 = std::f32::consts::FRAC_1_SQRT_2; // −3 dB
    const C10: f32 = 0.3162; // −10 dB

    let src    = src_ch as usize;
    let dst    = dst_ch as usize;
    let frames = buf.len() / src;

    if src == 1 {
        buf.resize(frames * dst, 0.0);
        for i in (0..frames).rev() {
            let m = buf[i];
            for c in 0..dst { buf[i * dst + c] = m; }
        }
        return;
    }

    let old = std::mem::take(buf);
    buf.reserve(frames * dst);

    #[inline(always)]
    fn s(x: f32) -> f32 { x.clamp(-1.0, 1.0) }

    for f in old.chunks_exact(src) {
        let (fl, fr) = (f[0], f[1]);
        let c = match src { 3 | 5..=8 => f[2], _ => 0.0 };
        let lfe = match src { 6..=8 => f[3], _ => 0.0 };
        let (ls, rs) = match src {
            4        => (f[2], f[3]),
            5        => (f[3], f[4]),
            6..=8    => (f[4], f[5]),
            _        => (0.0,  0.0),
        };
        let (lrs, rrs) = match src {
            7 => (f[6], f[6]),
            8 => (f[6], f[7]),
            _ => (0.0,  0.0),
        };

        let dl = fl + c*C3 + lfe*C10 + ls*C3 + lrs*C3;
        let dr = fr + c*C3 + lfe*C10 + rs*C3 + rrs*C3;
        let pc = (fl + fr) * C3;
        let dls = fl * C3;
        let drs = fr * C3;
        let dlrs = dls * C3;
        let drrs = drs * C3;

        match (src, dst) {
            (_, 1) => {
                buf.push(s(
                    fl * C3 + fr * C3
                    + c
                    + lfe * C10
                    + (ls  + rs ) * 0.5
                    + (lrs + rrs) * 0.5
                ));
            }
            (_, 2) => {
                buf.push(s(dl));
                buf.push(s(dr));
            }
            (4, 3) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s((ls + rs) * 0.5));
            }
            (5, 3) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c + (ls + rs) * C3 * 0.5));
            }
            (6, 3) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c + lfe*C10 + (ls + rs) * C3 * 0.5));
            }
            (7, 3) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c + lfe*C10 + (ls + rs) * C3 * 0.5 + lrs*C3));
            }
            (8, 3) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c + lfe*C10 + (ls + rs) * C3 * 0.5 + (lrs + rrs) * C3 * 0.5));
            }
            (5, 4) => {
                buf.push(s(fl + c*C3));
                buf.push(s(fr + c*C3));
                buf.push(s(ls));
                buf.push(s(rs));
            }
            (6, 4) => {
                buf.push(s(fl + c*C3 + lfe*C10));
                buf.push(s(fr + c*C3 + lfe*C10));
                buf.push(s(ls));
                buf.push(s(rs));
            }
            (7, 4) => {
                buf.push(s(fl + c*C3 + lfe*C10));
                buf.push(s(fr + c*C3 + lfe*C10));
                buf.push(s(ls + lrs*C3));
                buf.push(s(rs + rrs*C3));
            }
            (8, 4) => {
                buf.push(s(fl + c*C3 + lfe*C10));
                buf.push(s(fr + c*C3 + lfe*C10));
                buf.push(s(ls + lrs*C3));
                buf.push(s(rs + rrs*C3));
            }
            (6, 5) => {
                buf.push(s(fl + lfe*C10));
                buf.push(s(fr + lfe*C10));
                buf.push(s(c));
                buf.push(s(ls));
                buf.push(s(rs));
            }
            (7, 5) => {
                buf.push(s(fl + lfe*C10));
                buf.push(s(fr + lfe*C10));
                buf.push(s(c));
                buf.push(s(ls + lrs*C3));
                buf.push(s(rs + rrs*C3));
            }
            (8, 5) => {
                buf.push(s(fl + lfe*C10));
                buf.push(s(fr + lfe*C10));
                buf.push(s(c));
                buf.push(s(ls + lrs*C3));
                buf.push(s(rs + rrs*C3));
            }
            (7, 6) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(lfe));
                buf.push(s(ls + lrs*C3));
                buf.push(s(rs + rrs*C3));
            }
            (8, 6) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(lfe));
                buf.push(s(ls + lrs*C3));
                buf.push(s(rs + rrs*C3));
            }
            (8, 7) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(lfe));
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s((lrs + rrs) * 0.5));
            }
            (2, 3) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
            }
            (2, 4) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(dls));
                buf.push(s(drs));
            }
            (2, 5) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(s(dls));
                buf.push(s(drs));
            }
            (2, 6) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(0.0);
                buf.push(s(dls));
                buf.push(s(drs));
            }
            (2, 7) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(0.0);
                buf.push(s(dls));
                buf.push(s(drs));
                buf.push(s((dls + drs) * 0.5));
            }
            (2, 8) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(0.0);
                buf.push(s(dls));
                buf.push(s(drs));
                buf.push(s(dlrs));
                buf.push(s(drrs));
            }
            (3, 4) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(dls));
                buf.push(s(drs));
            }
            (3, 5) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(dls));
                buf.push(s(drs));
            }
            (3, 6) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(0.0);
                buf.push(s(dls));
                buf.push(s(drs));
            }
            (3, 7) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(0.0);
                buf.push(s(dls));
                buf.push(s(drs));
                buf.push(s((dls + drs) * 0.5));
            }
            (3, 8) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(0.0);
                buf.push(s(dls));
                buf.push(s(drs));
                buf.push(s(dlrs));
                buf.push(s(drrs));
            }
            (4, 5) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(s(ls));
                buf.push(s(rs));
            }
            (4, 6) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(0.0);
                buf.push(s(ls));
                buf.push(s(rs));
            }
            (4, 7) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(0.0);
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s((ls + rs) * 0.5 * C3));
            }
            (4, 8) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(pc));
                buf.push(0.0);
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s(ls * C3));
                buf.push(s(rs * C3));
            }
            (5, 6) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(0.0);
                buf.push(s(ls));
                buf.push(s(rs));
            }
            (5, 7) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(0.0);
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s((ls + rs) * 0.5 * C3));
            }
            (5, 8) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(0.0);
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s(ls * C3));
                buf.push(s(rs * C3));
            }
            (6, 7) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(lfe));
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s((ls + rs) * 0.5 * C3));
            }
            (6, 8) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(lfe));
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s(ls * C3));
                buf.push(s(rs * C3));
            }
            (7, 8) => {
                buf.push(s(fl));
                buf.push(s(fr));
                buf.push(s(c));
                buf.push(s(lfe));
                buf.push(s(ls));
                buf.push(s(rs));
                buf.push(s(lrs * C3));
                buf.push(s(rrs * C3));
            }
            _ => {
                tracing::debug!(
                    "[AUDIO] channel_map: unhandled {}ch→{}ch, using truncation/zero-pad",
                    src, dst
                );
                for val in f.iter().copied().chain(std::iter::repeat(0.0_f32)).take(dst) {
                    buf.push(val);
                }
            }
        }
    }
}

// =============================================================================
// SymphoniaSource
// =============================================================================

pub(crate) fn probe_with_fallback(
    path: &str,
    mss: MediaSourceStream<'static>,
    hint: &Hint,
    event_tx: Option<Sender<AudioEvent>>,
    generation: u64,
) -> symphonia::core::errors::Result<Box<dyn FormatReader>> {
    probe_with_fallback_diagnostics(path, mss, hint, event_tx, None, generation)
}

fn probe_with_fallback_diagnostics(
    path: &str,
    mss: MediaSourceStream<'static>,
    hint: &Hint,
    event_tx: Option<Sender<AudioEvent>>,
    diagnostics_out: Option<&mut Option<super::stream_source::StreamDiagnosticsHandle>>,
    generation: u64,
) -> symphonia::core::errors::Result<Box<dyn FormatReader>> {
    use symphonia::core::errors::Error as SymphoniaError;

    match symphonia::default::get_probe().probe(
        hint,
        mss,
        FormatOptions::default(),
        MetadataOptions::default(),
    ) {
        Ok(fmt) => Ok(fmt),

        Err(SymphoniaError::Unsupported(_)) => {
            tracing::warn!(
                "[AUDIO] Probe depth exhausted for '{}', retrying with 16 MB limit",
                path
            );

            // Reopen eagerly: formats that need the stream length or an
            // end-of-file moov atom (non-faststart MP4) require a seekable source.
            let (media_src, retry_diag) =
                super::stream_source::open_media_source_with_diagnostics(path, event_tx, generation).map_err(
                    |e| {
                        SymphoniaError::IoError(std::io::Error::new(
                            std::io::ErrorKind::NotFound,
                            e,
                        ))
                    },
                )?;
            if let Some(slot) = diagnostics_out {
                if retry_diag.is_some() {
                    *slot = retry_diag;
                }
            }
            let mss_retry = MediaSourceStream::new(media_src, Default::default());

            let opts = ProbeOptions {
                max_probe_depth: 16 * 1024 * 1024,
                ..Default::default()
            };
            let mut probe = symphonia::core::formats::probe::Probe::new_with_options(&opts);
            symphonia::default::register_enabled_formats(&mut probe);

            probe.probe(hint, mss_retry, FormatOptions::default(), MetadataOptions::default())
        }

        Err(e) => Err(e),
    }
}

use symphonia::core::formats::probe::ProbeOptions;

pub const MAX_CONSECUTIVE_DECODE_ERRORS: u32 = 64;

/// Parse a virtual `.cue` track path of the form `<real_path>#cue=<start_ms>-<end_ms>`
/// (where `<end_ms>` may be omitted to play until EOF).
/// Returns `(real_path, range_start, range_end)`.
pub fn parse_cue_path(path: &str) -> (&str, Option<Duration>, Option<Duration>) {
    if super::stream_source::is_http_url(path) {
        return (path, None, None);
    }
    if let Some((real_path, cue_spec)) = path.rsplit_once("#cue=") {
        if !std::path::Path::new(path).exists() {
            let mut parts = cue_spec.splitn(2, '-');
            let start_ms = parts.next().and_then(|s| s.parse::<u64>().ok());
            let end_ms = parts
                .next()
                .filter(|s| !s.is_empty())
                .and_then(|s| s.parse::<u64>().ok());
            if let Some(s_ms) = start_ms {
                return (
                    real_path,
                    Some(Duration::from_millis(s_ms)),
                    end_ms.map(Duration::from_millis),
                );
            }
        }
    }
    (path, None, None)
}

pub struct SymphoniaSource {
    pub format: Box<dyn FormatReader>,
    pub decoder: Box<dyn symphonia::core::codecs::audio::AudioDecoder>,
    pub track_id: u32,
    pub sample_buf: Option<Vec<f32>>,
    pub sample_pos: usize,
    pub channels: NonZero<u16>,
    pub sample_rate: NonZero<u32>,
    pub duration: Option<Duration>,
    pub replay_gain: Option<f32>,
    pub replay_gain_enabled: Arc<AtomicBool>,
    pub done: bool,
    pub seek_rx: Receiver<Duration>,
    pub volume: Arc<AtomicU32>,
    pub frame_count: usize,
    pub repeat_one_rx: Receiver<bool>,
    pub repeat_one: bool,
    pub emit_track_finished: bool,
    pub event_tx: Sender<AudioEvent>,
    pub generation: u64,
    pub use_coarse_seek: bool,
    /// Progressive muxed streams start non-seekable; the first seek opts in.
    pub seek_gate: Option<super::stream_source::SeekGate>,
    pub codec_name: String,
    pub bits_per_sample: Option<u16>,
    pub skip_silence_enabled: Arc<AtomicBool>,
    pub intro_silence_trimmed: bool,
    pub seek_flushed: bool,
    pub diagnostics: Option<super::stream_source::StreamDiagnosticsHandle>,
    pub packets_decoded: u64,
    pub decoded_frames: u64,
    pub decoded_frames_atomic: Arc<std::sync::atomic::AtomicU64>,
    pub consecutive_decode_errors: u32,
    pub consecutive_reset_errors: u32,
    pub range_start: Option<Duration>,
    pub range_end: Option<Duration>,
    pub range_frames_remaining: Option<u64>,
    pub byte_len: Option<u64>,
    pub container_format: Option<String>,
}

impl SymphoniaSource {
    pub fn open(
        path: &str,
        replay_gain_db: Option<f32>,
        seek_rx: Receiver<Duration>,
        repeat_one_rx: Receiver<bool>,
        event_tx: Sender<AudioEvent>,
        generation: u64,
        volume: Arc<AtomicU32>,
        replay_gain_enabled: Arc<AtomicBool>,
        skip_silence_enabled: Arc<AtomicBool>,
        device_channels: NonZero<u16>,
    ) -> Result<Self, String> {
        let (real_path, range_start, range_end) = parse_cue_path(path);
        let opened = super::stream_source::open_media_source_for_playback(
            real_path,
            Some(event_tx.clone()),
            generation,
        )?;
        let super::stream_source::OpenedMediaSource {
            source,
            seek_gate,
            mut diagnostics,
            content_type_ext,
        } = opened;

        let byte_len = source.byte_len().or_else(|| std::fs::metadata(real_path).ok().map(|m| m.len()));
        let container_format = super::mod_types::normalize_container_format(content_type_ext.as_deref(), real_path);

        let mss = MediaSourceStream::new(source, Default::default());

        let mut hint = Hint::new();
        if let Some(ref ext) = content_type_ext {
            hint.with_extension(ext);
        } else if let Some(ext) = super::stream_source::infer_url_extension(real_path) {
            hint.with_extension(&ext);
        }

        let mut format = probe_with_fallback_diagnostics(
            real_path,
            mss,
            &hint,
            Some(event_tx.clone()),
            Some(&mut diagnostics),
            generation,
        )
        .map_err(|e| {
            if let Some(summary) = diagnostics.as_ref().and_then(|d| d.summary()) {
                format!("Failed to probe {}: {} [stream: {}]", real_path, e, summary)
            } else {
                format!("Failed to probe {}: {}", real_path, e)
            }
        })?;
        let track = format.default_track(symphonia::core::formats::TrackType::Audio)
        .ok_or_else(|| format!("No audio track found in {}", path))?;
        let audio_params = match &track.codec_params {
            Some(symphonia::core::codecs::CodecParameters::Audio(p)) => p,
            _ => return Err(format!("No audio codec params in {}", path)),
        };
        let track_id = track.id;
        let sample_rate = NonZero::new(audio_params.sample_rate.unwrap_or(44100))
            .ok_or("Sample rate is 0")?;
        let source_channels = audio_params.channels.as_ref().map(|c| c.count() as u16).unwrap_or(2);
        let channels = device_channels;
        let full_duration = track.time_base.and_then(|tb| {
            track.duration.and_then(|d| {
                let time = tb.calc_time(symphonia::core::units::Timestamp::from(d.get() as i64))?;
                Some(std::time::Duration::from_secs_f64(time.as_secs_f64()))
            })
        });
        let duration = match (range_start, range_end) {
            (Some(s), Some(e)) if e >= s => Some(e - s),
            (Some(s), None) => full_duration.map(|d| d.saturating_sub(s)),
            (None, Some(e)) => Some(e),
            _ => full_duration,
        };
        let range_frames_remaining = match (range_start, range_end) {
            (start, Some(end)) => {
                let s = start.unwrap_or(Duration::ZERO);
                let span = end.saturating_sub(s);
                Some((span.as_secs_f64() * sample_rate.get() as f64).round() as u64)
            }
            _ => None,
        };
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(audio_params, &AudioDecoderOptions::default())
            .map_err(|e| format!("Failed to create decoder for {}: {}", path, e))?;

        let codec_name = match audio_params.codec {
            symphonia::core::codecs::audio::well_known::CODEC_ID_ALAC => "ALAC".to_string(),
            symphonia::core::codecs::audio::well_known::CODEC_ID_FLAC => "FLAC".to_string(),
            symphonia::core::codecs::audio::well_known::CODEC_ID_AAC => "AAC".to_string(),
            symphonia::core::codecs::audio::well_known::CODEC_ID_MP3 => "MP3".to_string(),
            symphonia::core::codecs::audio::well_known::CODEC_ID_VORBIS => "Ogg Vorbis".to_string(),
            symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS => "Opus".to_string(),
            _ => std::path::Path::new(path)
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| match s.to_ascii_lowercase().as_str() {
                    "flac" => "FLAC".to_string(),
                    "mp3" => "MP3".to_string(),
                    "alac" => "ALAC".to_string(),
                    "m4a" => "AAC / ALAC".to_string(),
                    "aac" => "AAC".to_string(),
                    "ogg" | "oga" => "Ogg Vorbis".to_string(),
                    "opus" => "Opus".to_string(),
                    "wav" => "WAV / PCM".to_string(),
                    "aif" | "aiff" => "AIFF".to_string(),
                    other => other.to_uppercase(),
                })
                .unwrap_or_else(|| "Audio".to_string()),
        };
        let bits_per_sample = audio_params.bits_per_sample.map(|b| b as u16);

        let replay_gain = resolve_replay_gain(replay_gain_db, &mut format);

        let non_audio_tracks: Vec<_> = format.tracks()
            .iter()
            .filter(|t| !matches!(t.track_type(), Some(symphonia::core::formats::TrackType::Audio)))
            .collect();
        let use_coarse_seek = !non_audio_tracks.is_empty();

        if use_coarse_seek {
            tracing::warn!(
                "[AUDIO] '{}' has {} non-audio stream(s) — using coarse seek",
                path,
                non_audio_tracks.len()
            );
        }

        tracing::info!("[AUDIO] Track: {}Hz {}ch (device {}ch) — {}", sample_rate, source_channels, channels, path);
        let mut src = Self {
            format,
            decoder,
            track_id,
            sample_buf: None,
            sample_pos: 0,
            channels,
            sample_rate,
            duration,
            done: false,
            replay_gain,
            replay_gain_enabled,
            seek_rx,
            volume,
            frame_count: 0,
            repeat_one_rx,
            repeat_one: false,
            emit_track_finished: true,
            event_tx,
            generation,
            use_coarse_seek,
            seek_gate,
            codec_name,
            bits_per_sample,
            skip_silence_enabled,
            intro_silence_trimmed: false,
            seek_flushed: false,
            diagnostics,
            packets_decoded: 0,
            decoded_frames: 0,
            decoded_frames_atomic: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            consecutive_decode_errors: 0,
            consecutive_reset_errors: 0,
            range_start,
            range_end,
            range_frames_remaining,
            byte_len,
            container_format,
        };
        if let Some(start) = range_start {
            if !start.is_zero() {
                src.seek_absolute_internal(start);
                src.seek_flushed = false;
            }
        }
        Ok(src)
    }

    pub fn decoded_frames_handle(&self) -> Arc<std::sync::atomic::AtomicU64> {
        Arc::clone(&self.decoded_frames_atomic)
    }

    pub fn set_emit_track_finished(&mut self, emit: bool) {
        self.emit_track_finished = emit;
    }

    fn seek_absolute_internal(&mut self, abs_pos: Duration) {
        let secs = abs_pos.as_secs_f64();
        let Some(time) = symphonia::core::units::Time::try_from_secs_f64(secs) else {
            tracing::warn!("[AUDIO] seek: invalid position {:?}", abs_pos);
            return;
        };
        let seek_mode = if self.use_coarse_seek {
            tracing::debug!("[AUDIO] seek: using Coarse mode (non-audio streams present)");
            SeekMode::Coarse
        } else {
            SeekMode::Accurate
        };
        if let Some(gate) = &self.seek_gate {
            gate.allow();
        }
        match self.format.seek(seek_mode, SeekTo::Time {
            time,
            track_id: Some(self.track_id),
        }) {
            Ok(_) => {}
            Err(e) => tracing::warn!("[AUDIO] seek error: {}", e),
        }
        self.decoder.reset();
        self.sample_buf = None;
        self.sample_pos = 0;
        self.done = false;
    }

    pub fn seek(&mut self, pos: Duration) {
        self.intro_silence_trimmed = true;
        self.seek_flushed = true;
        let base = self.range_start.unwrap_or(Duration::ZERO);
        let target = base.saturating_add(pos);
        let clamped = match self.range_end {
            Some(end) => target.min(end),
            None => target,
        };
        if let Some(end) = self.range_end {
            let remaining = end.saturating_sub(clamped);
            self.range_frames_remaining =
                Some((remaining.as_secs_f64() * self.sample_rate.get() as f64).round() as u64);
        }
        self.seek_absolute_internal(clamped);
    }

    pub(crate) fn refill(&mut self) -> RefillResult {
        if let Some(0) = self.range_frames_remaining {
            return RefillResult::Eof;
        }
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => {
                    if let Some(ref diag) = self.diagnostics {
                        let expected_secs = self.duration.map(|d| d.as_secs_f64()).unwrap_or(0.0);
                        let decoded_secs =
                            self.decoded_frames as f64 / self.sample_rate.get() as f64;
                        if diag.is_url_expired() {
                            tracing::warn!(
                                "[AUDIO] Stream URL expired at {:.2}s (gen {}) — requesting refresh",
                                decoded_secs, self.generation
                            );
                            let _ = self.event_tx.try_send(AudioEvent::StreamNeedsRefresh {
                                generation: self.generation,
                                position_secs: decoded_secs,
                                reason: "stream_url_expired".to_string(),
                            });
                            return RefillResult::Error;
                        }
                        if diag.has_runtime_error()
                            || (expected_secs >= 10.0 && decoded_secs < (expected_secs * 0.25).min(5.0))
                        {
                            let summary = diag.summary().unwrap_or_default();
                            let msg = format!(
                                "Stream ended prematurely at {:.2}s/{:.1}s ({} packets) [stream: {}]",
                                decoded_secs, expected_secs, self.packets_decoded, summary
                            );
                            tracing::warn!("[AUDIO] {}", msg);
                            let _ = self.event_tx.try_send(AudioEvent::error(msg));
                            return RefillResult::Error;
                        }
                    }
                    return RefillResult::Eof;
                }
                Err(SymphoniaError::IoError(ref io_err)) => {
                    let is_eof = io_err.kind() == std::io::ErrorKind::UnexpectedEof;
                    if let Some(ref diag) = self.diagnostics {
                        let decoded_secs =
                            self.decoded_frames as f64 / self.sample_rate.get() as f64;
                        if diag.is_url_expired() {
                            tracing::warn!(
                                "[AUDIO] Stream URL expired (I/O) at {:.2}s (gen {}) — requesting refresh",
                                decoded_secs, self.generation
                            );
                            let _ = self.event_tx.try_send(AudioEvent::StreamNeedsRefresh {
                                generation: self.generation,
                                position_secs: decoded_secs,
                                reason: "stream_url_expired".to_string(),
                            });
                            return RefillResult::Error;
                        }
                        if !is_eof || diag.has_runtime_error() {
                            let summary = diag.summary().unwrap_or_default();
                            let msg = format!(
                                "Stream I/O error at {:.2}s ({} packets): {} [stream: {}]",
                                decoded_secs, self.packets_decoded, io_err, summary
                            );
                            tracing::warn!("[AUDIO] {}", msg);
                            let _ = self.event_tx.try_send(AudioEvent::error(msg));
                            return RefillResult::Error;
                        }
                    }
                    return RefillResult::Eof;
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.consecutive_reset_errors += 1;
                    if self.consecutive_reset_errors >= MAX_CONSECUTIVE_DECODE_ERRORS {
                        let msg = format!(
                            "Aborting track after {} consecutive demux resets",
                            self.consecutive_reset_errors
                        );
                        tracing::error!("[AUDIO] {}", msg);
                        let _ = self.event_tx.try_send(AudioEvent::fatal_error(msg));
                        return RefillResult::Error;
                    }
                    self.decoder.reset();
                    continue;
                }
                Err(ref err) => {
                    if let Some(ref diag) = self.diagnostics {
                        let decoded_secs =
                            self.decoded_frames as f64 / self.sample_rate.get() as f64;
                        let summary = diag.summary().unwrap_or_default();
                        let msg = format!(
                            "Stream demux error at {:.2}s ({} packets): {} [stream: {}]",
                            decoded_secs, self.packets_decoded, err, summary
                        );
                        tracing::warn!("[AUDIO] {}", msg);
                        let _ = self.event_tx.try_send(AudioEvent::error(msg));
                        return RefillResult::Error;
                    }
                    return RefillResult::Eof;
                }
            };
            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    self.consecutive_decode_errors = 0;
                    self.consecutive_reset_errors = 0;
                    self.packets_decoded = self.packets_decoded.saturating_add(1);
                    let buf = self.sample_buf.get_or_insert_with(Vec::new);
                    buf.clear();
                    decoded.copy_to_vec_interleaved(buf);

                    let decoded_ch = decoded.spec().channels().count() as u16;
                    let dst_ch = self.channels.get();
                    if decoded_ch != dst_ch {
                        channel_map(buf, decoded_ch, dst_ch);
                    }
                    let mut frames_in_buf = (buf.len() / dst_ch as usize) as u64;
                    if let Some(ref mut rem) = self.range_frames_remaining {
                        if frames_in_buf > *rem {
                            frames_in_buf = *rem;
                            buf.truncate((frames_in_buf as usize) * dst_ch as usize);
                        }
                        *rem = rem.saturating_sub(frames_in_buf);
                    }
                    self.decoded_frames = self.decoded_frames.saturating_add(frames_in_buf);
                    self.decoded_frames_atomic.store(self.decoded_frames, Ordering::Release);

                    if buf.is_empty() && matches!(self.range_frames_remaining, Some(0)) {
                        return RefillResult::Eof;
                    }

                    if self.skip_silence_enabled.load(Ordering::Relaxed) && !self.intro_silence_trimmed {
                        const SILENCE_THRESH: f32 = 0.001; // -60 dBFS
                        let mut first_audible_idx = None;
                        let ch_usize = dst_ch as usize;

                        for (i, &s) in buf.iter().enumerate() {
                            if s.abs() >= SILENCE_THRESH {
                                first_audible_idx = Some(i - (i % ch_usize));
                                break;
                            }
                        }

                        if let Some(audible_idx) = first_audible_idx {
                            self.intro_silence_trimmed = true;
                            self.sample_pos = audible_idx;
                            return RefillResult::Filled;
                        } else {
                            // Entire buffer is silence during intro; skip to next packet
                            continue;
                        }
                    }

                    self.sample_pos = 0;
                    return RefillResult::Filled;
                }
                Err(SymphoniaError::DecodeError(e)) => {
                    self.consecutive_decode_errors += 1;
                    if self.consecutive_decode_errors >= MAX_CONSECUTIVE_DECODE_ERRORS {
                        let msg = format!(
                            "Aborting track after {} consecutive decode errors: {}",
                            self.consecutive_decode_errors,
                            e
                        );
                        tracing::error!("[AUDIO] {}", msg);
                        let _ = self.event_tx.try_send(AudioEvent::fatal_error(msg));
                        return RefillResult::Error;
                    }
                    continue;
                }
                Err(_) => return RefillResult::Eof,
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RefillResult {
    Filled,
    Eof,
    Error,
}

impl Iterator for SymphoniaSource {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        if self.done {
            return None;
        }

        if self.frame_count == 0 {
            let mut latest_seek: Option<Duration> = None;
            while let Ok(pos) = self.seek_rx.try_recv() {
                if pos == Duration::MAX {
                    self.done = true;
                    return None;
                }
                latest_seek = Some(pos);
            }
            if let Some(pos) = latest_seek {
                self.seek(pos);
                let secs = pos.as_secs_f64();
                let _ = self
                    .event_tx
                    .try_send(AudioEvent::StateChanged { position: secs });
            }
            while let Ok(v) = self.repeat_one_rx.try_recv() {
                self.repeat_one = v;
            }
            self.frame_count = (self.sample_rate.get() as usize / 100) * self.channels.get() as usize;
        }
        self.frame_count -= 1;

        loop {
            if let Some(ref buf) = self.sample_buf {
                if self.sample_pos < buf.len() {
                    let s = buf[self.sample_pos];
                    self.sample_pos += 1;
                    let s = if self.replay_gain_enabled.load(Ordering::Relaxed) {
                        match self.replay_gain {
                            Some(gain) => s * gain,
                            None => s,
                        }
                    } else {
                        s
                    };
                    let vol = f32::from_bits(self.volume.load(Ordering::Relaxed));
                    return Some(s * vol);
                }
            }
            match self.refill() {
                RefillResult::Filled => {}
                RefillResult::Error => {
                    self.done = true;
                    return None;
                }
                RefillResult::Eof => {
                    if self.repeat_one {
                        self.seek(Duration::ZERO);
                        let _ = self
                            .event_tx
                            .try_send(AudioEvent::StateChanged { position: 0.0 });
                        continue;
                    }
                    self.done = true;
                    if self.emit_track_finished {
                        let _ = self.event_tx.try_send(AudioEvent::TrackFinished {
                            generation: self.generation,
                        });
                    }
                    return None;
                }
            }
        }
    }
}

impl Source for SymphoniaSource {
    fn current_span_len(&self) -> Option<usize> {
        self.sample_buf
            .as_ref()
            .map(|b| b.len().saturating_sub(self.sample_pos).max(1))
            .or(Some(441))
    }
    fn channels(&self) -> NonZero<u16> {
        self.channels
    }
    fn sample_rate(&self) -> NonZero<u32> {
        self.sample_rate
    }
    fn total_duration(&self) -> Option<Duration> {
        self.duration
    }
}
