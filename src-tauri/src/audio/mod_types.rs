use std::num::NonZero;
use std::time::Duration;
use serde::{Deserialize, Serialize};
use rodio::Source;

use super::symphonia::SymphoniaSource;
use super::opus::OpusSource;
use super::resampler::RubatoResampler;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioTelemetry {
    pub path: Option<String>,
    pub codec: String,
    pub bit_depth: Option<u16>,
    pub sample_rate: u32,
    pub channels: u16,
    pub device_sample_rate: u32,
    pub device_channels: u16,
    pub resampler_active: bool,
    pub output_device: String,
    pub output_device_id: Option<String>,
    pub requested_output_device: Option<String>,
    pub output_fallback_active: bool,
    pub output_fallback_reason: Option<String>,
    pub is_external_dac: bool,
    pub replay_gain_db: Option<f32>,
    pub limiter_enabled: bool,
    /// user preference, persisted setting echo only
    pub exclusive_requested: bool,
    /// verified: the negotiated stream is genuinely exclusive
    pub exclusive_active: bool,
    #[serde(default)]
    pub exclusive_mode_kind: Option<String>,
    #[serde(default)]
    pub rate_match_active: bool,
    pub exclusive_supported: bool,
    pub exclusive_suspended: bool,
    pub exclusive_backend: Option<String>,
    pub exclusive_format: Option<String>,
    pub exclusive_error: Option<String>,
    pub shared_backend: Option<String>,
    pub shared_format: Option<String>,
    pub eq_enabled: bool,
    pub eq_active: bool,
    pub replay_gain_enabled: bool,
    pub skip_silence_enabled: bool,
    pub automix_enabled: bool,
    pub automix_intensity: u32,
    pub crossfade_seconds: u32,
    pub crossfade_active: bool,
    pub volume: f32,
    #[serde(default)]
    pub source_kind: String,
    #[serde(default)]
    pub container_format: Option<String>,
    #[serde(default)]
    pub bitrate_kbps: Option<u32>,
    #[serde(default)]
    pub file_size_bytes: Option<u64>,
    #[serde(default)]
    pub stream_host: Option<String>,
    #[serde(default)]
    pub buffer_ratio: Option<f32>,
    #[serde(default)]
    pub dac_badge: Option<String>,
    #[serde(default)]
    pub eq_active_band_count: usize,
    #[serde(default)]
    pub eq_preamp_db: f32,
    #[serde(default)]
    pub channel_layout: Option<String>,
    #[serde(default)]
    pub audio_effects_active: bool,
    #[serde(default = "default_playback_speed")]
    pub playback_speed: f32,
    #[serde(default)]
    pub stereo_balance: f32,
    #[serde(default)]
    pub mono_downmix: bool,
}

fn default_playback_speed() -> f32 {
    1.0
}

impl Default for AudioTelemetry {
    fn default() -> Self {
        Self {
            path: None,
            codec: "None".to_string(),
            bit_depth: None,
            sample_rate: 44100,
            channels: 2,
            device_sample_rate: 44100,
            device_channels: 2,
            resampler_active: false,
            output_device: "Default".to_string(),
            output_device_id: None,
            requested_output_device: None,
            output_fallback_active: false,
            output_fallback_reason: None,
            is_external_dac: false,
            replay_gain_db: None,
            limiter_enabled: true,
            exclusive_requested: false,
            exclusive_active: false,
            exclusive_mode_kind: None,
            rate_match_active: false,
            exclusive_supported: false,
            exclusive_suspended: false,
            exclusive_backend: None,
            exclusive_format: None,
            exclusive_error: None,
            shared_backend: None,
            shared_format: None,
            eq_enabled: false,
            eq_active: false,
            replay_gain_enabled: true,
            skip_silence_enabled: false,
            automix_enabled: false,
            automix_intensity: 50,
            crossfade_seconds: 0,
            crossfade_active: false,
            volume: 1.0,
            source_kind: "local".to_string(),
            container_format: None,
            bitrate_kbps: None,
            file_size_bytes: None,
            stream_host: None,
            buffer_ratio: None,
            dac_badge: None,
            eq_active_band_count: 0,
            eq_preamp_db: 0.0,
            channel_layout: None,
            audio_effects_active: false,
            playback_speed: 1.0,
            stereo_balance: 0.0,
            mono_downmix: false,
        }
    }
}

/// verified exclusive state, returned by the exclusive commands
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExclusiveStatus {
    pub requested: bool,
    pub active: bool,
    #[serde(default)]
    pub mode_kind: Option<String>,
    #[serde(default)]
    pub rate_match_active: bool,
    pub supported: bool,
    pub suspended: bool,
    pub backend: Option<String>,
    pub sample_rate: u32,
    pub channels: u16,
    pub format: Option<String>,
    pub reason: Option<String>,
}

impl Default for ExclusiveStatus {
    fn default() -> Self {
        Self {
            requested: false,
            active: false,
            mode_kind: None,
            rate_match_active: false,
            supported: false,
            suspended: false,
            backend: None,
            sample_rate: 44100,
            channels: 2,
            format: None,
            reason: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExclusiveCapability {
    pub supported: bool,
    #[serde(default)]
    pub mode: String,
    pub backend: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub manufacturer: Option<String>,
    pub driver: Option<String>,
    pub device_type: String,
    pub interface_type: String,
    pub address: Option<String>,
    pub extended: Vec<String>,
    pub is_default: bool,
    #[serde(default)]
    pub is_external_dac: bool,
    #[serde(default)]
    pub dac_badge: Option<String>,
}

/// Classify whether an audio output device is an external DAC (USB, S/PDIF, or known DAC hardware)
/// and return a human-friendly badge label.
pub fn classify_audio_device(
    name: &str,
    interface_type: &str,
    driver: Option<&str>,
    _device_type: &str,
) -> (bool, Option<String>) {
    let iface = interface_type.to_ascii_lowercase();
    if iface.contains("usb") {
        return (true, Some("USB DAC".to_string()));
    }
    if iface.contains("spdif") || iface.contains("optical") || iface.contains("coax") {
        return (true, Some("S/PDIF".to_string()));
    }
    if iface.contains("bluetooth") {
        return (false, Some("Bluetooth".to_string()));
    }
    if iface.contains("hdmi") || iface.contains("displayport") {
        return (false, Some("HDMI".to_string()));
    }

    let haystack = format!(
        "{} {}",
        name.to_ascii_lowercase(),
        driver.unwrap_or("").to_ascii_lowercase()
    );
    const DAC_KEYWORDS: &[&str] = &[
        "dac",
        "usb audio",
        "xmos",
        "ifi ",
        "fiio",
        "topping",
        "smsl",
        "schiit",
        "focusrite",
        "scarlett",
        "dragonfly",
        "qudelix",
        "moondrop",
        "shanling",
        "hiby",
        "cayin",
        "chord",
        "motu",
        "asio",
    ];
    if DAC_KEYWORDS.iter().any(|kw| haystack.contains(kw)) {
        return (true, Some("DAC".to_string()));
    }

    (false, None)
}

pub fn format_channel_layout(channels: u16) -> String {
    match channels {
        1 => "Mono".to_string(),
        2 => "Stereo".to_string(),
        3 => "2.1".to_string(),
        4 => "Quad".to_string(),
        6 => "5.1 Surround".to_string(),
        8 => "7.1 Surround".to_string(),
        n => format!("{} ch", n),
    }
}

pub fn sanitize_stream_host(path: &str) -> Option<String> {
    let trimmed = path.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?.trim();
    if authority.is_empty() {
        return None;
    }
    // Strip userinfo (`user:pass@`) if present so credentials never leak into telemetry.
    let host_port = authority.rsplit('@').next().unwrap_or(authority).trim();
    if host_port.is_empty() {
        None
    } else {
        Some(host_port.to_string())
    }
}

pub fn normalize_container_format(ext: Option<&str>, path: &str) -> Option<String> {
    let inferred = ext
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let clean = path.split(['?', '#']).next().unwrap_or(path);
            std::path::Path::new(clean)
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
        })?;

    let label = match inferred.as_str() {
        "flac" => "FLAC",
        "m4a" | "mp4" | "m4b" | "m4p" => "MP4/M4A",
        "webm" | "mka" | "mkv" => "Matroska/WebM",
        "ogg" | "oga" | "opus" => "Ogg",
        "mp3" => "MP3",
        "wav" | "wave" => "WAV",
        "aif" | "aiff" | "aifc" => "AIFF",
        "wv" => "WavPack",
        "ape" => "APE",
        "aac" | "adts" => "ADTS/AAC",
        other => return Some(other.to_ascii_uppercase()),
    };
    Some(label.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceList {
    pub devices: Vec<AudioDeviceInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "data")]
pub enum AudioEvent {
    TrackFinished { generation: u64 },
    TrackAdvanced { generation: u64, new_path: String, duration: Option<Duration> },
    StateChanged { position: f64 },
    DeviceListChanged { devices: DeviceList },
    DacConnected { device: AudioDeviceInfo },
    DacDisconnected { device_id: String, name: String },
    ActiveDeviceChanged { device_id: Option<String>, device_name: String },
    ExclusiveStateChanged { status: ExclusiveStatus },
    BufferProgress { generation: u64, ratio: f32 },
    Buffering { generation: u64, buffering: bool },
    StreamNeedsRefresh { generation: u64, position_secs: f64, reason: String },
    StreamMetadata { generation: u64, title: String },
    Error { message: String, recoverable: bool },
}

impl AudioEvent {
    pub fn error(message: impl Into<String>) -> Self {
        Self::Error {
            message: message.into(),
            recoverable: true,
        }
    }

    pub fn fatal_error(message: impl Into<String>) -> Self {
        Self::Error {
            message: message.into(),
            recoverable: false,
        }
    }
}

/// the decoded but not yet resampled stage:
/// whichever codec path produced samples for this track, before RubatoResampler (if needed) sits on top
/// this is the seam that lets OpusSource (opus.rs, pure-rust opus-rs decode,
/// since Symphonia has no built-in Opus decoder) sit alongside SymphoniaSource
pub enum DecodedSource {
    Symphonia(SymphoniaSource),
    Opus(OpusSource),
}

impl DecodedSource {
    /// forwarded to whichever inner source is active
    /// kept here only for call sites that hold a 'DecodedSource' directly
    /// (before it's wrapped in ReadySource) and want an initial seek
    pub fn seek(&mut self, pos: Duration) {
        match self {
            Self::Symphonia(s) => s.seek(pos),
            Self::Opus(o) => o.seek(pos),
        }
    }

    pub fn set_emit_track_finished(&mut self, emit: bool) {
        match self {
            Self::Symphonia(s) => s.set_emit_track_finished(emit),
            Self::Opus(o) => o.set_emit_track_finished(emit),
        }
    }

    pub fn duration(&self) -> Option<Duration> {
        match self {
            Self::Symphonia(s) => s.duration,
            Self::Opus(o) => o.duration,
        }
    }

    pub fn codec_name(&self) -> String {
        match self {
            Self::Symphonia(s) => s.codec_name.clone(),
            Self::Opus(_) => "Opus".to_string(),
        }
    }

    pub fn bits_per_sample(&self) -> Option<u16> {
        match self {
            Self::Symphonia(s) => s.bits_per_sample,
            Self::Opus(_) => Some(16),
        }
    }

    pub fn byte_len(&self) -> Option<u64> {
        match self {
            Self::Symphonia(s) => s.byte_len,
            Self::Opus(o) => o.byte_len,
        }
    }

    pub fn container_format(&self) -> Option<String> {
        match self {
            Self::Symphonia(s) => s.container_format.clone(),
            Self::Opus(o) => o.container_format.clone(),
        }
    }

    pub fn take_seek_flushed(&mut self) -> bool {
        match self {
            Self::Symphonia(s) => std::mem::take(&mut s.seek_flushed),
            Self::Opus(o) => std::mem::take(&mut o.seek_flushed),
        }
    }

    pub fn decoded_frames_handle(&self) -> std::sync::Arc<std::sync::atomic::AtomicU64> {
        match self {
            Self::Symphonia(s) => s.decoded_frames_handle(),
            Self::Opus(o) => o.decoded_frames_handle(),
        }
    }
}

impl Iterator for DecodedSource {
    type Item = f32;
    #[inline]
    fn next(&mut self) -> Option<f32> {
        match self {
            Self::Symphonia(s) => s.next(),
            Self::Opus(o) => o.next(),
        }
    }
}

impl Source for DecodedSource {
    fn current_span_len(&self) -> Option<usize> {
        match self {
            Self::Symphonia(s) => s.current_span_len(),
            Self::Opus(o) => o.current_span_len(),
        }
    }
    fn channels(&self) -> NonZero<u16> {
        match self {
            Self::Symphonia(s) => s.channels(),
            Self::Opus(o) => o.channels(),
        }
    }
    fn sample_rate(&self) -> NonZero<u32> {
        match self {
            Self::Symphonia(s) => s.sample_rate(),
            Self::Opus(o) => o.sample_rate(),
        }
    }
    fn total_duration(&self) -> Option<Duration> {
        match self {
            Self::Symphonia(s) => s.total_duration(),
            Self::Opus(o) => o.total_duration(),
        }
    }
}

// the gated dual source pipeline (dual_track.rs) has no overlap buffer to capture a replay prefix from
// sp every ReadySource in the pipeline is either 'Raw' or 'Resampled'
pub enum ReadySource {
    Raw(DecodedSource),
    Resampled(RubatoResampler),
}

impl Iterator for ReadySource {
    type Item = f32;
    #[inline]
    fn next(&mut self) -> Option<f32> {
        match self {
            Self::Raw(s) => s.next(),
            Self::Resampled(r) => r.next(),
        }
    }
}

impl Source for ReadySource {
    fn current_span_len(&self) -> Option<usize> {
        match self {
            Self::Raw(s) => s.current_span_len(),
            Self::Resampled(r) => r.current_span_len(),
        }
    }
    fn channels(&self) -> NonZero<u16> {
        match self {
            Self::Raw(s) => s.channels(),
            Self::Resampled(r) => r.channels(),
        }
    }
    fn sample_rate(&self) -> NonZero<u32> {
        match self {
            Self::Raw(s) => s.sample_rate(),
            Self::Resampled(r) => r.sample_rate(),
        }
    }
    fn total_duration(&self) -> Option<Duration> {
        match self {
            Self::Raw(s) => s.total_duration(),
            Self::Resampled(r) => r.total_duration(),
        }
    }
}
