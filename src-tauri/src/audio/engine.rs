use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering, AtomicU32};
use std::time::{Duration, Instant};
use std::num::NonZero;
use crossbeam::channel::{unbounded, Receiver, Sender};

use super::dsp::{AudioEffectsHandle, AudioEffectsSettings, AudioEffectsSource, EqSettings, VolumeSource, LIMITER_ENABLED_DEFAULT};
use super::mod_types::{AudioEvent, AudioTelemetry, DeviceList, AudioDeviceInfo, ExclusiveStatus};
use super::output::{self, OutputSink};
use super::sources::{ClockAdvancingSource, EqSource, LimiterSource};

// gated dual source pipeline
// (gated.rs/dual_track.rs/decision.rs/gated_worker.rs/directive.rs) is the only playback path
use super::gated::{SharedClock, UNSCHEDULED};
use super::decision::{DecisionThread, TrackSlot};
use super::gated_worker::{spawn_gated_open_worker, GatedOpenTask, GatedOpenResult};

/// state kept between dispatching a mid-crossfade device-switch resume's two concurrent gated opens
/// (the outgoing, fading-out track and the incoming, fading-in track) and both actually completing
/// see AudioEngine::set_output_device's case B
/// worker.rs's gated_open_result_rx arm matches incoming results against these generations
/// before falling through to the normal current_generation/gated_preload_generation check,
/// and schedules each with a reconstructed fade envelope
pub struct PendingFadeResume {
    pub out_generation: Option<u64>,
    pub in_generation: Option<u64>,
    /// how far into the crossfade envelope playback already was at the moment of capture
    /// and the envelope's total length
    /// both as 'Duration' (sample rate independent)
    /// so they can be re-expressed in frames against whatever sample rate the new device actually uses
    pub fade_elapsed: Duration,
    pub fade_total: Duration,
}


// =============================================================================
// TrackInfo => position tracking across seeks and pauses
// =============================================================================

pub struct TrackInfo {
    pub path: String,
    pub duration: Option<Duration>,
    // wall-clock of last resume / seek
    pub started: Instant,
    // playback position at last resume / seek
    pub offset: Duration,
}

impl TrackInfo {
    pub fn position_secs(&self) -> f64 {
        let elapsed = self.offset + self.started.elapsed();
        match self.duration {
            Some(d) => elapsed.as_secs_f64().min(d.as_secs_f64()),
            None => elapsed.as_secs_f64(),
        }
    }
}

// =============================================================================
// AudioEngine => owns the pipeline, lives entirely on the audio thread
// =============================================================================

pub struct AudioEngine {
    pub paused_flag: Arc<AtomicBool>,
    pub volume_atomic: Arc<AtomicU32>,
    pub volume: f32,
    pub eq_tx: Sender<EqSettings>,
    pub eq_settings: EqSettings,
    pub audio_effects: AudioEffectsHandle,
    pub audio_effects_settings: AudioEffectsSettings,
    pub event_tx: Sender<AudioEvent>,
    pub device_sample_rate: NonZero<u32>,
    pub device_channels: NonZero<u16>,
    pub replay_gain_enabled: Arc<AtomicBool>,
    pub limiter_enabled: Arc<AtomicBool>,
    pub skip_silence_enabled: Arc<AtomicBool>,
    pub automix_enabled: Arc<AtomicBool>,
    pub automix_intensity: Arc<AtomicU32>, // 0-100%
    /// user preference; `exclusive_active` is the verified state
    pub exclusive_requested: bool,
    pub exclusive_active: bool,
    pub exclusive_mode_kind: Option<String>,
    pub rate_match_active: bool,
    pub exclusive_suspended: bool,
    pub exclusive_backend: Option<String>,
    pub exclusive_format: Option<String>,
    pub exclusive_error: Option<String>,
    /// set on pause/stop while exclusive; the worker releases the DAC when due
    pub exclusive_idle_deadline: Option<Instant>,
    /// set on pause/stop while in shared mode; the worker parks the shared output stream when due
    /// so the OS audio callback (AAudio/CoreAudio/WASAPI) stops pulling silent frames
    pub shared_idle_deadline: Option<Instant>,
    pub user_crossfade_seconds: u32,
    pub repeat_one: bool,
    pub current_info: Option<TrackInfo>,
    pub generation_counter: u64,
    pub current_generation: u64,

    pub play_abort: Arc<AtomicBool>,
    pub preload_abort: Arc<AtomicBool>,

    pub pending_seek: Option<Duration>,
    pub pending_seek_fraction: Option<f64>,
    pub pending_paused: bool,
    pub pending_track_advanced: bool,

    // dual source gated pipeline
    // gated_mixer is the input side (.add() gated sources onto it)
    // its output is wrapped in EqSource/LimiterSource and registered with the sink
    // in AudioEngine::build (or attached bare in exclusive mode), held here as `output`
    pub gated_clock: Arc<SharedClock>,
    pub gated_mixer: rodio::mixer::Mixer,
    pub decision: DecisionThread,
    pub gated_worker_tx: Sender<GatedOpenTask>,
    /// generation of the in-flight (or most recently completed) preload() dispatched through the gated pipeline
    /// worker.rs's gated_open_result_rx arm matches results against this to tell a preload
    /// result apart from a play() result, the same way it matches play() results against current_generation
    pub gated_preload_generation: u64,
    /// the most recently promoted-away "outgoing" track kept alive
    /// (instead of dropped, which is what directive::poll_completed_transition still does for its own callers)
    /// so a device switch mid-crossfade can find it and reconstruct its still-fading-out envelope on the new device
    /// see PendingFadeResume/set_output_device
    /// 'none' most of the time
    /// a crossfade's audible fade window is seconds long, but nothing here actively expires this once written
    /// so a switch long after the fade actually finished just finds a stale slot
    /// set_output_device checks fade_out_at/fade_out_frames against the clock itself
    /// to tell "still fading" apart from "long done"
    pub fading_out: Option<TrackSlot>,
    pub pending_fade_resume: Option<PendingFadeResume>,
    /// the clock frame at which pause() was last called, so resume() can measure exactly
    /// how many frames the shared clock advanced while paused and compensate
    /// (see GatedTrackHandle::shift_forward)
    /// 'none' when not currently paused
    pub paused_at: Option<u64>,

    /// wall-clock moment of the last pause(), 'none' when not paused
    /// paused_at above is a clock frame and a dead output stalls that clock,
    /// so only wall time can tell how long the stream has really been idle
    pub paused_since: Option<Instant>,

    /// what samples are rendered through
    pub output: OutputSink,
    /// human-readable name of the opened device, for telemetry
    pub output_label: String,
    /// id of the opened device, reused by every rebuild
    pub selected_device_id: Option<String>,
    /// id the caller originally asked for (may differ if fallback occurred)
    pub requested_device_id: Option<String>,
    pub output_fallback_active: bool,
    pub output_fallback_reason: Option<String>,
    pub is_external_dac: bool,
    pub dac_badge: Option<String>,
    pub shared_backend: String,
    pub shared_format: Option<String>,
}

/// what the engine is asked to open
#[derive(Debug, Clone)]
pub enum OutputMode {
    Shared,
    Exclusive { sample_rate: u32, channels: u16 },
}

/// hands the finished chain to whichever sink owns output
fn attach_chain(
    output: &OutputSink,
    source: impl rodio::Source<Item = f32> + Send + 'static,
) -> Result<(), String> {
    match output {
        OutputSink::Shared(sink) => {
            sink.mixer().add(source);
            Ok(())
        }
        #[cfg(target_os = "windows")]
        OutputSink::Wasapi(sink) => sink.attach(Box::new(source)),
        #[cfg(target_os = "android")]
        OutputSink::Android(sink) => sink.attach(Box::new(source)),
        #[cfg(target_os = "macos")]
        OutputSink::CoreAudio(sink) => sink.attach(Box::new(source)),
        OutputSink::Closed => Err("Audio output is closed".to_string()),
    }
}

fn cpal_sample_format_label(fmt: cpal::SampleFormat) -> String {
    match fmt {
        cpal::SampleFormat::F32 => "f32le".to_string(),
        cpal::SampleFormat::F64 => "f64le".to_string(),
        cpal::SampleFormat::I16 => "s16le".to_string(),
        cpal::SampleFormat::I24 => "s24le".to_string(),
        cpal::SampleFormat::I32 => "s32le".to_string(),
        other => format!("{:?}", other).to_ascii_lowercase(),
    }
}

fn friendly_name(devices: &DeviceList, id: &str) -> String {
    devices
        .devices
        .iter()
        .find(|d| d.id == id)
        .map(|d| d.name.clone())
        .unwrap_or_else(|| id.to_string())
}

fn format_label(sample_rate: u32, channels: u16, sample_format: &str) -> String {
    format!("{} Hz / {} ch / {}", sample_rate, channels, sample_format)
}

struct ExclusiveOpenResult {
    sink: OutputSink,
    device_id: String,
    sample_rate: u32,
    channels: u16,
    backend: &'static str,
    format_label: String,
    is_rate_match: bool,
    rate_match_matched: bool,
}

#[cfg(target_os = "windows")]
fn open_exclusive(
    host: &cpal::Host,
    preferred_device_id: Option<&str>,
    sample_rate: u32,
    channels: u16,
    _all_devices: &[cpal::Device],
) -> Result<ExclusiveOpenResult, String> {
    use cpal::traits::{DeviceTrait, HostTrait};

    let endpoint = match preferred_device_id {
        Some(id) => id.to_string(),
        None => host
            .default_output_device()
            .and_then(|d| d.id().ok())
            .map(|id| id.to_string())
            .ok_or("No default output endpoint")?,
    };
    // ponytail: cpal cannot open WASAPI exclusive, go straight to the endpoint
    let raw_endpoint = endpoint.strip_prefix("wasapi:").unwrap_or(&endpoint);
    let sink =
        output::wasapi::WasapiExclusiveSink::open(Some(raw_endpoint.to_string()), sample_rate, channels)?;
    let actual_rate = sink.format().sample_rate;
    let actual_channels = sink.format().channels;
    let label = format_label(
        actual_rate,
        actual_channels,
        &sink.format().sample_format,
    );
    Ok(ExclusiveOpenResult {
        sink: OutputSink::Wasapi(sink),
        device_id: endpoint,
        sample_rate: actual_rate,
        channels: actual_channels,
        backend: "wasapi-exclusive",
        format_label: label,
        is_rate_match: false,
        rate_match_matched: false,
    })
}

#[cfg(target_os = "linux")]
fn open_exclusive(
    host: &cpal::Host,
    preferred_device_id: Option<&str>,
    sample_rate: u32,
    channels: u16,
    _all_devices: &[cpal::Device],
) -> Result<ExclusiveOpenResult, String> {
    use cpal::traits::{DeviceTrait, HostTrait};

    let device_id = match preferred_device_id {
        Some(id) => id.to_string(),
        None => host
            .default_output_device()
            .and_then(|d| d.id().ok())
            .map(|id| id.to_string())
            .ok_or("No default output device")?,
    };
    let hw = output::alsa::to_hw_pcm_id(&device_id).ok_or_else(|| {
        "Select a hardware (hw:) ALSA output device for exclusive mode".to_string()
    })?;
    let cpal_id = format!("alsa:{}", hw);
    let (sink, fmt) = output::alsa::open_exclusive(host, &cpal_id, sample_rate, channels)?;
    let label = format_label(fmt.sample_rate, fmt.channels, &fmt.sample_format);
    Ok(ExclusiveOpenResult {
        sink: OutputSink::Shared(sink),
        device_id: cpal_id,
        sample_rate: fmt.sample_rate,
        channels: fmt.channels,
        backend: "alsa-hw",
        format_label: label,
        is_rate_match: false,
        rate_match_matched: false,
    })
}

#[cfg(target_os = "android")]
fn open_exclusive(
    _host: &cpal::Host,
    _preferred_device_id: Option<&str>,
    sample_rate: u32,
    channels: u16,
    _all_devices: &[cpal::Device],
) -> Result<ExclusiveOpenResult, String> {
    let (sink, device_name) =
        output::android::AndroidExclusiveSink::open(sample_rate, channels, 24)?;
    let actual_rate = sink.format().sample_rate;
    let actual_channels = sink.format().channels;
    let label = format_label(
        actual_rate,
        actual_channels,
        &sink.format().sample_format,
    );
    Ok(ExclusiveOpenResult {
        sink: OutputSink::Android(sink),
        device_id: device_name,
        sample_rate: actual_rate,
        channels: actual_channels,
        backend: "android-bit-perfect",
        format_label: label,
        is_rate_match: false,
        rate_match_matched: false,
    })
}

#[cfg(target_os = "ios")]
fn open_exclusive(
    host: &cpal::Host,
    preferred_device_id: Option<&str>,
    sample_rate: u32,
    _channels: u16,
    all_devices: &[cpal::Device],
) -> Result<ExclusiveOpenResult, String> {
    use crate::integrations::ios_audio::{configure_rate_match, IosRateMatchError};

    let res = configure_rate_match(sample_rate).map_err(|e| match e {
        IosRateMatchError::NotUsbDac => "No USB DAC connected".to_string(),
        IosRateMatchError::Failed(msg) => msg,
    })?;
    let (sink, config, id, _fallback) =
        output::shared::open_output_stream(host, preferred_device_id, all_devices)?;
    let actual_rate = config.sample_rate();
    let actual_channels = config.channels();
    let matched = res.matched && actual_rate == sample_rate;
    let label = format_label(
        actual_rate,
        actual_channels,
        &cpal_sample_format_label(config.sample_format()),
    );
    Ok(ExclusiveOpenResult {
        sink: OutputSink::Shared(sink),
        device_id: id,
        sample_rate: actual_rate,
        channels: actual_channels,
        backend: "ios-coreaudio-rate-match",
        format_label: label,
        is_rate_match: true,
        rate_match_matched: matched,
    })
}

#[cfg(target_os = "macos")]
fn open_exclusive(
    host: &cpal::Host,
    preferred_device_id: Option<&str>,
    sample_rate: u32,
    channels: u16,
    all_devices: &[cpal::Device],
) -> Result<ExclusiveOpenResult, String> {
    let (sink, device_id) = output::coreaudio::CoreAudioExclusiveSink::open(
        host,
        preferred_device_id,
        sample_rate,
        channels,
        all_devices,
    )?;
    let actual_rate = sink.format().sample_rate;
    let actual_channels = sink.format().channels;
    let label = format_label(
        actual_rate,
        actual_channels,
        &sink.format().sample_format,
    );
    Ok(ExclusiveOpenResult {
        sink: OutputSink::CoreAudio(sink),
        device_id,
        sample_rate: actual_rate,
        channels: actual_channels,
        backend: "coreaudio-hog",
        format_label: label,
        is_rate_match: false,
        rate_match_matched: false,
    })
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "android", target_os = "ios", target_os = "macos")))]
fn open_exclusive(
    _host: &cpal::Host,
    _preferred_device_id: Option<&str>,
    _sample_rate: u32,
    _channels: u16,
    _all_devices: &[cpal::Device],
) -> Result<ExclusiveOpenResult, String> {
    Err("Exclusive output is not supported on this platform".to_string())
}

impl AudioEngine {
    pub fn new(
        eq_settings: &EqSettings,
        preferred_device_id: Option<String>,
    ) -> Result<(Self, Receiver<AudioEvent>, Receiver<GatedOpenResult>, DeviceList), String> {
        Self::build(eq_settings, preferred_device_id, OutputMode::Shared)
    }

    fn build(
        eq_settings: &EqSettings,
        preferred_device_id: Option<String>,
        mode: OutputMode,
    ) -> Result<(Self, Receiver<AudioEvent>, Receiver<GatedOpenResult>, DeviceList), String> {
        use cpal::traits::{DeviceTrait, HostTrait};

        let host = cpal::default_host();

        let all_devices: Vec<_> = host
            .output_devices()
            .map_err(|e| format!("Failed to enumerate devices: {}", e))?
            .collect();

        let default_device_id = host
            .default_output_device()
            .and_then(|d| d.id().ok())
            .map(|id| id.to_string());

        let cached_device_list = {
            let infos = all_devices.iter().filter_map(|d| {
                let id = d.id().ok()?.to_string();
                let desc = d.description().ok()?;
                let is_default = Some(&id) == default_device_id.as_ref();
                let name = desc.name().to_string();
                let driver = desc.driver().map(|s| s.to_string());
                let device_type = desc.device_type().to_string();
                let interface_type = desc.interface_type().to_string();
                let (is_external_dac, dac_badge) = super::mod_types::classify_audio_device(
                    &name,
                    &interface_type,
                    driver.as_deref(),
                    &device_type,
                );
                Some(AudioDeviceInfo {
                    id,
                    name,
                    manufacturer: desc.manufacturer().map(|s| s.to_string()),
                    driver,
                    device_type,
                    interface_type,
                    address: desc.address().map(|s| s.to_string()),
                    extended: desc.extended().to_vec(),
                    is_default,
                    is_external_dac,
                    dac_badge,
                })
            }).collect();
            DeviceList { devices: infos }
        };

        let mut exclusive_requested = false;
        let mut exclusive_active = false;
        let mut exclusive_mode_kind: Option<String> = None;
        let mut rate_match_active = false;
        let mut exclusive_error = None;
        let mut exclusive_backend = None;
        let mut exclusive_format = None;
        let shared_backend = format!("{} (Shared)", host.id().name());
        let mut shared_format: Option<String> = None;
        let requested_device_id = preferred_device_id.clone();
        let mut output_fallback_reason: Option<String> = None;

        let (output, device_sample_rate, device_channels, selected_device_id) =
            match mode {
                OutputMode::Shared => {
                    let (sink, config, id, fallback_reason) = output::shared::open_output_stream(
                        &host,
                        preferred_device_id.as_deref(),
                        &all_devices,
                    )?;
                    shared_format = Some(cpal_sample_format_label(config.sample_format()));
                    output_fallback_reason = fallback_reason;
                    (
                        OutputSink::Shared(sink),
                        NonZero::new(config.sample_rate()).ok_or("Device reported sample rate of 0")?,
                        NonZero::new(config.channels()).ok_or("Device reported channel count of 0")?,
                        Some(id),
                    )
                }
                OutputMode::Exclusive { sample_rate, channels } => {
                    match open_exclusive(&host, preferred_device_id.as_deref(), sample_rate, channels, &all_devices) {
                        Ok(res) => {
                            exclusive_requested = true;
                            exclusive_backend = Some(res.backend.to_string());
                            exclusive_format = Some(res.format_label);
                            if res.is_rate_match {
                                exclusive_active = false;
                                rate_match_active = res.rate_match_matched;
                                exclusive_mode_kind = Some("rate_match".to_string());
                                if !res.rate_match_matched {
                                    exclusive_error = Some(format!(
                                        "USB DAC locked at {} Hz (track is {} Hz)",
                                        res.sample_rate, sample_rate
                                    ));
                                }
                            } else {
                                exclusive_active = true;
                                rate_match_active = false;
                                exclusive_mode_kind = Some("exclusive".to_string());
                            }
                            (
                                res.sink,
                                NonZero::new(res.sample_rate).ok_or("Sample rate is 0")?,
                                NonZero::new(res.channels).ok_or("Channel count is 0")?,
                                Some(res.device_id),
                            )
                        }
                        Err(e) => {
                            tracing::warn!("[AUDIO] Exclusive open failed, falling back to shared: {}", e);
                            exclusive_requested = false;
                            exclusive_error = Some(e.clone());
                            let (sink, config, id, fallback_reason) = output::shared::open_output_stream(
                                &host,
                                preferred_device_id.as_deref(),
                                &all_devices,
                            )?;
                            shared_format = Some(cpal_sample_format_label(config.sample_format()));
                            output_fallback_reason = fallback_reason.or_else(|| {
                                Some(format!("Exclusive mode unavailable ({}); using Shared mode.", e))
                            });
                            (
                                OutputSink::Shared(sink),
                                NonZero::new(config.sample_rate()).ok_or("Device reported sample rate of 0")?,
                                NonZero::new(config.channels()).ok_or("Device reported channel count of 0")?,
                                Some(id),
                            )
                        }
                    }
                }
            };

        let output_fallback_active = output_fallback_reason.is_some()
            || requested_device_id
                .as_deref()
                .is_some_and(|req| selected_device_id.as_deref() != Some(req));

        let active_device_info = selected_device_id
            .as_deref()
            .and_then(|id| cached_device_list.devices.iter().find(|d| d.id == id));

        let is_external_dac = active_device_info.is_some_and(|d| d.is_external_dac);
        let dac_badge = active_device_info.and_then(|d| d.dac_badge.clone());

        let output_label = selected_device_id
            .as_deref()
            .map(|id| friendly_name(&cached_device_list, id))
            .unwrap_or_else(|| "Default".to_string());

        tracing::info!(
            "[AUDIO] Output opened: {} ({}Hz {}ch, exclusive={})",
            output_label, device_sample_rate, device_channels, exclusive_active
        );

        let paused_flag = Arc::new(AtomicBool::new(false));
        let volume_atomic = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let replay_gain_enabled = Arc::new(AtomicBool::new(true));
        let limiter_enabled = Arc::new(AtomicBool::new(LIMITER_ENABLED_DEFAULT));
        let skip_silence_enabled = Arc::new(AtomicBool::new(false));
        let automix_enabled = Arc::new(AtomicBool::new(false));
        let automix_intensity = Arc::new(AtomicU32::new(50)); // 0-100%, default 50%

        let (eq_tx, eq_rx) = unbounded::<EqSettings>();
        let (event_tx, event_rx) = unbounded::<AudioEvent>();
        let audio_effects_settings = AudioEffectsSettings::default();
        let audio_effects = AudioEffectsHandle::new(audio_effects_settings);

        // dual-source gated pipeline, the only playback path
        // starting_at, not plain new() => see SharedClock::starting_at's docs: seek()'s
        // target_frame arithmetic needs headroom below the clock's current value, which a
        // freshly-constructed 0-start clock doesn't have yet
        let gated_clock = SharedClock::starting_at(1 << 40);
        let (gated_mixer, gated_mixer_output) = rodio::mixer::mixer(device_channels, device_sample_rate);
        // rodio's mixer() docs warn: "a mixer without any input source behaves like an
        // Empty source, and thus, just after appending to a player, the mixer is removed
        // from the player. Add a Zero source to prevent detaching the mixer from player."
        // gated_mixer starts out empty here, no track is registered until play()/the
        // gated-open worker adds one, so without this, gated_mixer_output.next() returns
        // None on the very first real render pull, and MixerSource::sum_current_sources()
        // (the outer stream.mixer() this gets wrapped into below) permanently drops the
        // whole limited_src chain from current_sources right then
        // every later .add() onto gated_mixer after that point is a no-op as far as real
        // playback is concerned: frames flow into a mixer whose output the device stream
        // stopped listening to before any track was ever scheduled
        // this silent Zero keeps gated_mixer_output non-empty forever, so it's never treated as exhausted
        gated_mixer.add(rodio::source::Zero::new(device_channels, device_sample_rate));
        let decision = DecisionThread::new(Arc::clone(&gated_clock), device_sample_rate.get(), 0);
        let (gated_worker_tx, gated_worker_rx) = spawn_gated_open_worker();

        // replaygain/volume are already applied per-track inside SymphoniaSource (see
        // dual_track.rs::open_gated_track); eq and the limiter are stream-wide, so they wrap
        // the gated mixer's combined output here, the same EqSource/LimiterSource chain the
        // old queue-based pipeline used to wrap, now applied to the sole surviving pipeline
        // instead of being duplicated (this closes the "no eq/limiter on the gated pipeline"
        // gap noted as a scoped, temporary omission in earlier sub-steps)
        // plan.md's shared clock is meant to be advanced by the render callback itself
        // the old wall-clock-based pipeline never had an equivalent to port forward (it
        // tracked position via started.elapsed()), so this wrapper is new
        // it sits here, right after the mixer and before eq/limiter, because this is the
        // one place every real interleaved sample from every gated track passes through
        // exactly once per pull
        let clocked_src = ClockAdvancingSource::new(gated_mixer_output, Arc::clone(&gated_clock));
        if exclusive_active || rate_match_active {
            // no EQ, no audio effects, no limiter, no resampling: VolumeSource bypasses bit-perfectly at 1.0
            let vol_src = VolumeSource::new(clocked_src, Arc::clone(&volume_atomic));
            attach_chain(&output, vol_src)?;
        } else {
            let fx_src = AudioEffectsSource::new(clocked_src, audio_effects.clone());
            let eq_src = EqSource::new(fx_src, eq_settings, eq_rx);
            let limited_src = LimiterSource::new(eq_src, Arc::clone(&limiter_enabled));
            let vol_src = VolumeSource::new(limited_src, Arc::clone(&volume_atomic));
            attach_chain(&output, vol_src)?;
        }

        Ok((
            Self {
                paused_flag,
                volume_atomic,
                volume: 0.7,
                eq_tx,
                eq_settings: eq_settings.clone(),
                audio_effects,
                audio_effects_settings,
                event_tx,
                device_sample_rate,
                device_channels,
                replay_gain_enabled,
                limiter_enabled,
                skip_silence_enabled,
                automix_enabled,
                automix_intensity,
                exclusive_requested,
                exclusive_active,
                exclusive_mode_kind,
                rate_match_active,
                exclusive_suspended: false,
                exclusive_backend,
                exclusive_format,
                exclusive_error,
                exclusive_idle_deadline: None,
                shared_idle_deadline: None,
                user_crossfade_seconds: 0,
                repeat_one: false,
                current_info: None,
                generation_counter: 0,
                current_generation: 0,
                play_abort: Arc::new(AtomicBool::new(false)),
                preload_abort: Arc::new(AtomicBool::new(false)),
                pending_seek: None,
                pending_seek_fraction: None,
                pending_paused: false,
                pending_track_advanced: false,
                gated_clock,
                gated_mixer,
                decision,
                gated_worker_tx,
                gated_preload_generation: 0,
                fading_out: None,
                pending_fade_resume: None,
                paused_at: None,
            paused_since: None,
                output,
                output_label,
                selected_device_id,
                requested_device_id,
                output_fallback_active,
                output_fallback_reason,
                is_external_dac,
                dac_badge,
                shared_backend,
                shared_format,
            },
            event_rx,
            gated_worker_rx,
            cached_device_list,
        ))
    }

    /// play()'s dispatch primitive
    /// sends a GatedOpenTask through gated_worker_tx for open_gated_track to process off the audio command thread
    /// superseding play()/preload() calls bump generation_counter and flip a fresh abort_flag,
    /// so a stale result arriving late is discarded by the caller (worker.rs's
    /// gated_open_result_rx arm) rather than acted on
    fn dispatch_gated_open(
        &mut self,
        path: &str,
        replay_gain_db: Option<f32>,
        abort_flag: Arc<AtomicBool>,
        initial_seek: Option<Duration>,
    ) -> u64 {
        self.generation_counter += 1;
        let generation = self.generation_counter;

        // exclusive output is pure: no ReplayGain, no automix (crossfade is already 0)
        let exclusive = self.exclusive_active;
        let replay_gain_db = if exclusive { None } else { replay_gain_db };
        let replay_gain_enabled = if exclusive {
            Arc::new(AtomicBool::new(false))
        } else {
            Arc::clone(&self.replay_gain_enabled)
        };
        let automix_enabled = if exclusive {
            Arc::new(AtomicBool::new(false))
        } else {
            Arc::clone(&self.automix_enabled)
        };
        let automix_intensity = if exclusive {
            Arc::new(AtomicU32::new(0))
        } else {
            Arc::clone(&self.automix_intensity)
        };

        let _ = self.gated_worker_tx.send(GatedOpenTask {
            path: path.to_string(),
            replay_gain_db,
            generation,
            // Master volume is applied post-ring-buffer in VolumeSource for instant response
            volume: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            replay_gain_enabled,
            skip_silence_enabled: Arc::clone(&self.skip_silence_enabled),
            automix_enabled,
            automix_intensity,
            crossfade_curve: self.decision.crossfade_curve_handle(),
            exclusive,
            device_sample_rate: self.device_sample_rate,
            device_channels: self.device_channels,
            initial_seek,
            event_tx: self.event_tx.clone(),
            clock: Arc::clone(&self.gated_clock),
            abort: abort_flag,
        });

        generation
    }

    pub fn play(&mut self, path: &str, replay_gain_db: Option<f32>) {
        self.play_with_seek(path, replay_gain_db, None);
    }

    pub fn play_with_seek(
        &mut self,
        path: &str,
        replay_gain_db: Option<f32>,
        initial_seek: Option<Duration>,
    ) {
        // a play() supersedes anything mid-flight on the gated pipeline
        // there's no way to remove a source from rodio::mixer::Mixer once .add()ed
        // (see gated.rs/dual_track.rs module docs)
        // so any old current/next slots are re-gated to UNSCHEDULED and told to stop
        // decoding via the same Duration::MAX seek sentinel stop() uses
        let (old_current, old_next) = self.decision.clear();
        for slot in old_current.into_iter().chain(old_next) {
            slot.handle.retire();
        }

        let offset = initial_seek.unwrap_or(Duration::ZERO);
        self.current_info = Some(TrackInfo {
            path: path.to_string(),
            duration: None,
            started: Instant::now(),
            offset,
        });
        self.paused_flag.store(false, Ordering::Relaxed);
        self.paused_at = None;
        self.shared_idle_deadline = None;
        self.pending_track_advanced = false;
        self.pending_seek = None;
        self.pending_seek_fraction = None;
        self.pending_paused = false;
        // 0 is never a real generation (generation_counter is pre-incremented before use)
        // so this can't accidentally match a genuinely in-flight preload result
        self.gated_preload_generation = 0;

        self.play_abort.store(true, Ordering::Relaxed);
        self.preload_abort.store(true, Ordering::Relaxed);
        let new_play_abort = Arc::new(AtomicBool::new(false));
        self.play_abort = Arc::clone(&new_play_abort);

        let generation = self.dispatch_gated_open(path, replay_gain_db, new_play_abort, initial_seek);
        self.current_generation = generation;

        tracing::info!(
            "[AUDIO] Play dispatched via gated pipeline (gen {}, seek={:?}): {}",
            generation,
            initial_seek,
            path
        );
    }

    pub fn preload(&mut self, path: &str, replay_gain_db: Option<f32>, _crossfade_seconds: u32) -> Result<(), String> {
        // _crossfade_seconds is taken but unused here
        // decision.next_slot() is the source of truth for "what's preloaded" now
        if self.decision.next_slot().map(|slot| slot.handle.path.as_str()) == Some(path) {
            tracing::info!("[AUDIO] Preload skipped (same path): {}", path);
            return Ok(());
        }
        tracing::info!(
            "[AUDIO] Preloading (gated pipeline): {} (replacing: {:?})",
            path,
            self.decision.next_slot().map(|slot| slot.handle.path.clone())
        );

        if let Some(old_next) = self.decision.clear_next() {
            old_next.handle.retire();
        }

        self.preload_abort.store(true, Ordering::Relaxed);
        let new_preload_abort = Arc::new(AtomicBool::new(false));
        self.preload_abort = Arc::clone(&new_preload_abort);

        let generation = self.dispatch_gated_open(path, replay_gain_db, new_preload_abort, None);
        self.gated_preload_generation = generation;
        tracing::debug!("[AUDIO] Gated preload dispatched (gen {}): {}", generation, path);
        Ok(())
    }

    /// ported straight to decision.current()'s own GatedTrackHandle::seek_tx
    /// mid-crossfade there's still only one "current" (the outgoing track), so next's
    /// handle is deliberately untouched here; seeking never applies to the incoming crossfade track
    ///
    /// also rewrites target_frame
    /// DecisionThread::position_frames() is just clock_now - target_frame, a shortcut
    /// that's only correct if the decoder has been playing continuously since target_frame
    /// a seek breaks that invariant the moment the decode head jumps: position_frames()
    /// would keep reporting wall-clock time elapsed since the track was scheduled,
    /// completely blind to where playback actually is now
    /// left unfixed, that desyncs tick()'s remaining = duration_frames - position from
    /// reality after any seek => on a forward seek specifically, position_frames()
    /// under-reports, so remaining never drops into the crossfade window before the
    /// decoder's own real TrackFinished fires, and the auto-crossfade silently never
    /// triggers for the rest of that track's playback
    /// re-deriving target_frame from the current clock and the new seek position restores
    /// the invariant: clock_now - target_frame == seek position again, exactly as if the
    /// track had been playing from that position all along
    pub fn seek(&mut self, position_fraction: f64) -> Result<(), String> {
        if !position_fraction.is_finite() {
            return Err("Invalid seek position".to_string());
        }
        let clamped_fraction = position_fraction.clamp(0.0, 1.0);
        let info = self.current_info.as_mut().ok_or("No track loaded")?;

        let Some(current) = self.decision.current() else {
            self.pending_seek_fraction = Some(clamped_fraction);
            return Ok(());
        };

        let duration = info.duration.ok_or("Track duration unknown")?;
        let target_secs = duration.as_secs_f64() * clamped_fraction;
        if !target_secs.is_finite() || target_secs < 0.0 {
            return Err("Invalid seek position".to_string());
        }
        let pos = Duration::from_secs_f64(target_secs);

        current.handle.send_seek(pos);

        let seek_frames = (pos.as_secs_f64() * self.device_sample_rate.get() as f64).round() as u64;
        let clock_now = self.gated_clock.now();
        current
            .handle
            .target_frame
            .store(clock_now.saturating_sub(seek_frames), Ordering::Release);

        // seek() just re-anchored target_frame to "clock_now - seek_frames"
        // i.e. exactly the position playback would be at if it resumed this instant
        // if we're currently paused, that anchor is now current as of clock_now, not as of
        // the original pause() call
        // left unrefreshed, resume()'s shift_forward(elapsed-since-original-pause) would add
        // the entire pre-seek pause duration on top of a target_frame that's already correct
        // as of this moment, double-counting it and leaving position/crossfade timing wrong
        // for the rest of the track
        // refreshing paused_at here makes resume() only ever compensate for time paused after
        // the most recent thing that re-anchored target_frame, whichever of pause()/seek() that was
        if self.paused_flag.load(Ordering::Relaxed) {
            self.paused_at = Some(clock_now);
        }

        info.offset = pos;
        info.started = Instant::now();
        Ok(())
    }

    /// same as seek(),
    /// but takes an absolute position in seconds rather than a 0.0-1.0 fraction =>
    /// added for android_auto's jni bridge
    pub fn seek_absolute(&mut self, position_secs: f64) -> Result<(), String> {
        if !position_secs.is_finite() || position_secs < 0.0 {
            return Err("Invalid seek position".to_string());
        }
        let duration = self
            .current_info
            .as_ref()
            .and_then(|info| info.duration)
            .ok_or("No track loaded or duration unknown")?;

        let duration_secs = duration.as_secs_f64();
        if !duration_secs.is_finite() || duration_secs <= 0.0 {
            return Err("Track duration is zero".to_string());
        }

        self.seek((position_secs / duration_secs).clamp(0.0, 1.0))
    }

    /// pauses both gated slots, not just current
    /// mid-crossfade there can be two live sources summed by the mixer simultaneously
    /// (outgoing fading out, incoming fading in), and both must freeze together or the pause
    /// produces a lopsided mix instead of clean silence
    /// next's pause is harmless even when it hasn't started yet: a still-UNSCHEDULED
    /// GatedSource is already silent, and paused gating takes priority over the
    /// target-frame check either way (see gated.rs), so this never causes it to start early or skip ahead
    pub fn pause(&mut self) {
        if self.paused_flag.load(Ordering::Relaxed) {
            return;
        }
        if let Some(ref mut info) = self.current_info {
            info.offset = Duration::from_secs_f64(info.position_secs());
            info.started = Instant::now();
        }
        self.paused_flag.store(true, Ordering::Relaxed);
        self.paused_at = Some(self.gated_clock.now());
        if self.paused_since.is_none() {
            self.paused_since = Some(Instant::now());
        }
        if self.exclusive_active || self.rate_match_active {
            self.exclusive_idle_deadline = Some(Instant::now() + Duration::from_secs(5));
        } else {
            self.shared_idle_deadline = Some(Instant::now() + Duration::from_secs(10));
        }

        if let Some(slot) = self.decision.current() {
            slot.handle.set_paused(true);
        }
        if let Some(slot) = self.decision.next_slot() {
            slot.handle.set_paused(true);
        }
    }

    /// mirrors pause(), resumes both slots together for the same mid-crossfade reason
    /// also compensates both slots' scheduled frames for however long the pause lasted
    /// (see paused_at/shift_forward()'s doc comments)
    /// without this, DecisionThread::tick()'s remaining = duration_frames -
    /// position_frames(clock.now()) would count the entire pause as if it had been played,
    /// since the shared clock keeps advancing throughout a pause regardless (a paused
    /// GatedSource still emits silent frames, see gated.rs)
    /// left unfixed, a long enough pause makes remaining fall inside the crossfade window
    /// purely from wall-clock time passing, firing an auto-crossfade into the next track
    /// while the user still has the current one paused
    pub fn resume(&mut self) {
        self.paused_since = None;
        if let Some(ref mut info) = self.current_info {
            info.started = Instant::now();
        }
        self.paused_flag.store(false, Ordering::Relaxed);
        self.exclusive_idle_deadline = None;
        self.shared_idle_deadline = None;

        if let Some(paused_at) = self.paused_at.take() {
            let elapsed = self.gated_clock.now().saturating_sub(paused_at);
            if let Some(slot) = self.decision.current() {
                slot.handle.shift_forward(elapsed);
            }
            if let Some(slot) = self.decision.next_slot() {
                slot.handle.shift_forward(elapsed);
            }
        }

        if let Some(slot) = self.decision.current() {
            slot.handle.set_paused(false);
        }
        if let Some(slot) = self.decision.next_slot() {
            slot.handle.set_paused(false);
        }
    }

    /// stops both gated slots
    /// there is no API to remove a source from rodio::mixer::Mixer once .add()ed
    /// (see dual_track.rs/gated.rs module docs), so this
    /// (1) sends Duration::MAX down each handle's seek_tx, the same sentinel
    /// SymphoniaSource already treats as "stop decoding, return None forever"
    /// (see symphonia.rs's seek_rx.try_recv() handling), so CPU work actually stops
    /// (2) re-gates target_frame back to UNSCHEDULED as a defensive belt-and-suspenders measure
    pub fn stop(&mut self) {
        self.paused_since = None;
        self.current_info = None;
        self.paused_flag.store(false, Ordering::Relaxed);
        self.paused_at = None;
        if self.exclusive_active || self.rate_match_active {
            self.exclusive_idle_deadline = Some(Instant::now());
        } else {
            self.shared_idle_deadline = Some(Instant::now() + Duration::from_secs(2));
        }

        let (old_current, old_next) = self.decision.clear();
        for slot in old_current.into_iter().chain(old_next) {
            slot.handle.retire();
        }

        self.play_abort.store(true, Ordering::Relaxed);
        self.preload_abort.store(true, Ordering::Relaxed);
        self.play_abort = Arc::new(AtomicBool::new(false));
        self.preload_abort = Arc::new(AtomicBool::new(false));

        self.current_generation = u64::MAX;
        // 0 is never a real generation (generation_counter is pre-incremented before use)
        // so this can't accidentally match a genuinely in-flight preload result
        self.gated_preload_generation = 0;

        self.pending_track_advanced = false;
        self.pending_seek = None;
        self.pending_seek_fraction = None;
        self.pending_paused = false;

        tracing::info!("[AUDIO] Stopped");
    }

    pub fn has_active_track(&self) -> bool {
        self.current_info.is_some()
    }

    pub fn is_playing(&self) -> bool {
        self.current_info.is_some() && !self.paused_flag.load(Ordering::Relaxed)
    }

    pub fn current_is_http_stream(&self) -> bool {
        self.current_info
            .as_ref()
            .is_some_and(|i| super::stream_source::is_http_url(&i.path))
    }

    pub fn current_position_secs(&self) -> f64 {
        self.current_info
            .as_ref()
            .map(|i| {
                if self.paused_flag.load(Ordering::Relaxed) {
                    i.offset.as_secs_f64()
                } else {
                    i.position_secs()
                }
            })
            .unwrap_or(0.0)
    }

    pub fn current_decoded_frames(&self) -> u64 {
        self.decision
            .current()
            .map(|slot| slot.handle.decoded_frames.load(Ordering::Acquire))
            .unwrap_or(0)
    }

    /// Reopens the shared output stream on the active/default device while preserving
    /// the current track, playback position, pause state, and any active crossfade.
    pub fn reopen_shared_output_preserving_playback(
        &mut self,
        event_rx_slot: &mut Receiver<AudioEvent>,
        gated_open_result_rx_slot: &mut Receiver<GatedOpenResult>,
    ) -> Result<DeviceList, String> {
        let _ = super::output::shared::take_stream_error_flag();
        let target_device = self.requested_device_id.clone();
        self.switch_output(
            target_device,
            OutputMode::Shared,
            event_rx_slot,
            gated_open_result_rx_slot,
        )
    }

    /// true when the shared output stream can't be trusted anymore: the backend reported
    /// a stream error, or playback sat paused long enough for the OS to have reclaimed the
    /// device (sleep/wake, Bluetooth idle, iOS session deactivation, WASAPI endpoint reset)
    /// a stale stream accepts frames without erroring and just plays silence, so resume()
    /// alone can't recover it, the stream has to be reopened
    pub fn output_needs_refresh(&self) -> bool {
        const STALE_AFTER: Duration = Duration::from_secs(60);
        if self.exclusive_active || self.rate_match_active {
            // exclusive already releases itself after a pause and reacquires on resume
            return false;
        }
        matches!(self.output, OutputSink::Closed)
            || super::output::shared::stream_error_flagged()
            || self.paused_since.is_some_and(|t| t.elapsed() >= STALE_AFTER)
    }

    pub fn set_volume(&mut self, v: f32) {
        let clamped = v.clamp(0.0, 1.0);
        self.volume = clamped;
        self.volume_atomic.store(clamped.to_bits(), Ordering::Relaxed);
    }

    pub fn set_eq(&mut self, settings: &EqSettings) {
        self.eq_settings = settings.clone();
        let _ = self.eq_tx.send(settings.clone());
    }

    pub fn set_audio_effects(&mut self, settings: AudioEffectsSettings) {
        let sanitized = settings.sanitized();
        self.audio_effects_settings = sanitized;
        self.audio_effects.update(sanitized);
        tracing::info!(
            "[AUDIO] Audio effects updated: speed={:.2}x, balance={:+.2}, mono={}",
            sanitized.speed,
            sanitized.balance,
            sanitized.mono_downmix
        );
    }

    pub fn set_replay_gain_enabled(&mut self, enabled: bool) {
        self.replay_gain_enabled.store(enabled, Ordering::Relaxed);
        tracing::info!("[AUDIO] Replay gain enabled: {}", enabled);
    }

    pub fn set_limiter_enabled(&mut self, enabled: bool) {
        self.limiter_enabled.store(enabled, Ordering::Relaxed);
        tracing::info!("[AUDIO] Limiter enabled: {}", enabled);
    }

    pub fn set_skip_silence_enabled(&mut self, enabled: bool) {
        self.skip_silence_enabled.store(enabled, Ordering::Relaxed);
        tracing::info!("[AUDIO] Skip silence enabled: {}", enabled);
    }

    pub fn set_automix_enabled(&mut self, enabled: bool) {
        self.automix_enabled.store(enabled, Ordering::Relaxed);
        tracing::info!("[AUDIO] Automix enabled: {}", enabled);
    }

    pub fn set_automix_intensity(&mut self, intensity: u32) {
        let clamped = intensity.min(100);
        self.automix_intensity.store(clamped, Ordering::Relaxed);
        tracing::info!("[AUDIO] Automix intensity set to {}%", clamped);
    }

    pub fn is_dsp_bypassed(&self) -> bool {
        self.exclusive_active || self.rate_match_active
    }

    pub fn exclusive_status(&self) -> ExclusiveStatus {
        ExclusiveStatus {
            requested: self.exclusive_requested,
            active: self.exclusive_active,
            mode_kind: self.exclusive_mode_kind.clone(),
            rate_match_active: self.rate_match_active,
            supported: output::exclusive_capability().supported,
            suspended: self.exclusive_suspended,
            backend: self.exclusive_backend.clone(),
            sample_rate: self.device_sample_rate.get(),
            channels: self.device_channels.get(),
            format: self.exclusive_format.clone(),
            reason: self.exclusive_error.clone(),
        }
    }

    /// stamps engine-owned fields onto the telemetry snapshot built elsewhere
    pub fn apply_telemetry(&self, t: &mut AudioTelemetry) {
        let dsp_bypassed = self.is_dsp_bypassed();
        t.device_sample_rate = self.device_sample_rate.get();
        t.device_channels = self.device_channels.get();
        t.output_device = self.output_label.clone();
        t.output_device_id = self.selected_device_id.clone();
        t.requested_output_device = self.requested_device_id.clone();
        t.output_fallback_active = self.output_fallback_active;
        t.output_fallback_reason = self.output_fallback_reason.clone();
        t.is_external_dac = self.is_external_dac;
        t.dac_badge = self.dac_badge.clone().or_else(|| {
            super::mod_types::classify_audio_device(&self.output_label, "", None, "").1
        });
        t.resampler_active = t.sample_rate != t.device_sample_rate;
        t.limiter_enabled = self.limiter_enabled.load(Ordering::Relaxed) && !dsp_bypassed;
        t.exclusive_requested = self.exclusive_requested;
        t.exclusive_active = self.exclusive_active;
        t.exclusive_mode_kind = self.exclusive_mode_kind.clone();
        t.rate_match_active = self.rate_match_active;
        t.exclusive_supported = output::exclusive_capability().supported;
        t.exclusive_suspended = self.exclusive_suspended;
        t.exclusive_backend = self.exclusive_backend.clone();
        t.exclusive_format = self.exclusive_format.clone();
        t.exclusive_error = self.exclusive_error.clone();
        t.shared_backend = Some(self.shared_backend.clone());
        t.shared_format = self.shared_format.clone();
        let active_bands = self
            .eq_settings
            .bands
            .iter()
            .filter(|b| b.gain.abs() > 0.01)
            .count();
        t.eq_enabled = self.eq_settings.enabled && !dsp_bypassed;
        t.eq_active_band_count = if t.eq_enabled { active_bands } else { 0 };
        t.eq_preamp_db = if t.eq_enabled {
            self.eq_settings.preamp_db
        } else {
            0.0
        };
        t.eq_active = t.eq_enabled
            && (self.eq_settings.preamp_db.abs() > 0.01 || active_bands > 0);
        t.audio_effects_active = !dsp_bypassed && self.audio_effects_settings.is_active();
        t.playback_speed = if dsp_bypassed { 1.0 } else { self.audio_effects_settings.speed };
        t.stereo_balance = if dsp_bypassed { 0.0 } else { self.audio_effects_settings.balance };
        t.mono_downmix = !dsp_bypassed && self.audio_effects_settings.mono_downmix;
        if t.channel_layout.is_none() {
            t.channel_layout = Some(super::mod_types::format_channel_layout(t.channels));
        }
        t.replay_gain_enabled =
            self.replay_gain_enabled.load(Ordering::Relaxed) && !dsp_bypassed;
        t.skip_silence_enabled =
            self.skip_silence_enabled.load(Ordering::Relaxed) && !dsp_bypassed;
        t.automix_enabled =
            self.automix_enabled.load(Ordering::Relaxed) && !dsp_bypassed;
        t.automix_intensity =
            self.automix_intensity.load(Ordering::Relaxed);
        t.crossfade_seconds = if dsp_bypassed {
            0
        } else {
            self.user_crossfade_seconds
        };
        t.crossfade_active = !dsp_bypassed && self.fading_out.is_some();
        t.volume = self.volume;
    }

    /// nothing is playing; schedule the active stream for release
    pub fn mark_idle(&mut self) {
        if self.exclusive_active || self.rate_match_active {
            self.exclusive_idle_deadline = Some(Instant::now());
        } else {
            self.shared_idle_deadline = Some(Instant::now() + Duration::from_secs(2));
        }
    }

    /// true when the shared output stream has been idle long enough to park
    pub fn shared_release_due(&self) -> bool {
        !self.exclusive_active
            && !matches!(self.output, OutputSink::Closed)
            && self
                .shared_idle_deadline
                .is_some_and(|d| Instant::now() >= d)
    }

    /// parks the shared output stream to stop OS audio render callbacks while paused/idle.
    /// `Resume` / `Play` will reopen it via `output_needs_refresh()`.
    pub fn suspend_shared(&mut self) {
        self.shared_idle_deadline = None;
        if !self.exclusive_active && !matches!(self.output, OutputSink::Closed) {
            self.output = OutputSink::Closed;
            #[cfg(target_os = "ios")]
            crate::integrations::ios_audio::deactivate_session();
            tracing::info!("[AUDIO] Parked shared output stream after idle timeout");
        }
    }

    /// the DAC should be handed back now
    pub fn exclusive_release_due(&self) -> bool {
        (self.exclusive_active || self.rate_match_active)
            && self
                .exclusive_idle_deadline
                .is_some_and(|d| Instant::now() >= d)
    }

    /// the exclusive stream died under us (device removed, reclaimed, format lost)
    pub fn exclusive_health_failure(&self) -> Option<String> {
        match &self.output {
            #[cfg(target_os = "windows")]
            OutputSink::Wasapi(sink) => {
                if sink.health().is_active() {
                    None
                } else {
                    Some(
                        sink.health()
                            .reason()
                            .unwrap_or_else(|| "Exclusive stream stopped".to_string()),
                    )
                }
            }
            #[cfg(target_os = "android")]
            OutputSink::Android(sink) => {
                if sink.health().is_active() {
                    None
                } else {
                    Some(
                        sink.health()
                            .reason()
                            .unwrap_or_else(|| "USB DAC exclusive stream stopped".to_string()),
                    )
                }
            }
            #[cfg(target_os = "macos")]
            OutputSink::CoreAudio(sink) => {
                if sink.health().is_active() {
                    None
                } else {
                    Some(
                        sink.health()
                            .reason()
                            .unwrap_or_else(|| "CoreAudio exclusive stream stopped".to_string()),
                    )
                }
            }
            _ => None,
        }
    }

    pub fn requested_mode(&self) -> OutputMode {
        if self.exclusive_active || self.rate_match_active {
            OutputMode::Exclusive {
                sample_rate: self.device_sample_rate.get(),
                channels: self.device_channels.get(),
            }
        } else {
            OutputMode::Shared
        }
    }

    /// enables exclusive output at the given native format, or returns to shared.
    /// Fails when the exclusive stream could not be opened; the engine then stays
    /// on shared output on the same device.
    pub fn apply_exclusive(
        &mut self,
        enabled: bool,
        sample_rate: u32,
        channels: u16,
        event_rx_slot: &mut Receiver<AudioEvent>,
        gated_open_result_rx_slot: &mut Receiver<GatedOpenResult>,
    ) -> Result<(), String> {
        let device = self.selected_device_id.clone();
        let mode = if enabled {
            OutputMode::Exclusive { sample_rate, channels }
        } else {
            #[cfg(target_os = "ios")]
            crate::integrations::ios_audio::clear_rate_match();
            OutputMode::Shared
        };
        self.switch_output(device, mode, event_rx_slot, gated_open_result_rx_slot)?;
        if enabled {
            if !self.exclusive_active && !self.rate_match_active {
                return Err(self
                    .exclusive_error
                    .clone()
                    .unwrap_or_else(|| "Exclusive output unavailable".to_string()));
            }
        } else {
            // user turned it off: no preference left to reacquire on resume
            self.exclusive_requested = false;
            self.exclusive_suspended = false;
            self.exclusive_error = None;
            self.rate_match_active = false;
        }
        Ok(())
    }

    /// forget the exclusive preference without touching the current stream.
    /// used when the user's own enable attempt failed and the UI reverts to off.
    pub fn clear_exclusive_preference(&mut self) {
        self.exclusive_requested = false;
        self.exclusive_suspended = false;
        self.exclusive_error = None;
        self.rate_match_active = false;
    }

    /// hands the DAC back but keeps the preference, so resume can reacquire.
    /// Position and pause state survive because switch_output snapshots them.
    pub fn suspend_exclusive(
        &mut self,
        reason: Option<String>,
        event_rx_slot: &mut Receiver<AudioEvent>,
        gated_open_result_rx_slot: &mut Receiver<GatedOpenResult>,
    ) -> Result<(), String> {
        #[cfg(target_os = "ios")]
        crate::integrations::ios_audio::clear_rate_match();
        let device = self.selected_device_id.clone();
        self.switch_output(
            device,
            OutputMode::Shared,
            event_rx_slot,
            gated_open_result_rx_slot,
        )?;
        self.exclusive_requested = true;
        self.exclusive_suspended = true;
        self.rate_match_active = false;
        self.exclusive_error = reason;
        Ok(())
    }

    /// re-enters the gated pipeline (dispatch_gated_open + decision), the
    /// highest-blast-radius method since it rebuilds the whole engine, so it's landed last,
    /// after every other path (play/preload/skip/crossfade/seek/pause) was already proven
    /// against the gated pipeline individually
    /// position-snapshot/pending-paused semantics preserved: initial_seek is still
    /// threaded through to SymphoniaSource::seek() before the new decode is ever pulled
    /// (see dual_track.rs::open_gated_track), and pending_paused is still honored by
    /// worker.rs's gated_open_result_rx is_play arm
    pub fn set_output_device(
        &mut self,
        device_name: Option<String>,
        event_rx_slot: &mut Receiver<AudioEvent>,
        gated_open_result_rx_slot: &mut Receiver<GatedOpenResult>,
    ) -> Result<DeviceList, String> {
        let mode = self.requested_mode();
        self.switch_output(device_name, mode, event_rx_slot, gated_open_result_rx_slot)
    }

    fn switch_output(
        &mut self,
        device_name: Option<String>,
        mode: OutputMode,
        event_rx_slot: &mut Receiver<AudioEvent>,
        gated_open_result_rx_slot: &mut Receiver<GatedOpenResult>,
    ) -> Result<DeviceList, String> {
        let old_sample_rate = self.device_sample_rate.get() as f64;
        let was_paused = self.paused_flag.load(Ordering::Relaxed);
        let old_now = if was_paused {
            self.paused_at.unwrap_or_else(|| self.gated_clock.now())
        } else {
            self.gated_clock.now()
        };

        tracing::info!(
            "[AUDIO] set_output_device: entry — old_sample_rate={}, old_now={}, fading_out={}, decision.current={}",
            old_sample_rate as u64, old_now,
            self.fading_out.is_some(),
            self.decision.current().is_some(),
        );
        if let Some(out_slot) = self.fading_out.as_ref() {
            let fade_out_at = out_slot.handle.fade_out_at();
            let fade_out_frames = out_slot.handle.fade_out_frames();
            tracing::info!(
                "[AUDIO] set_output_device: fading_out present — path='{}', fade_out_at={}, fade_out_frames={}, \
                 elapsed={} (UNSCHEDULED={})",
                out_slot.handle.path, fade_out_at, fade_out_frames,
                old_now.saturating_sub(fade_out_at), UNSCHEDULED,
            );
        }

        // case B: is fading_out still actually audible right now, not just a stale slot
        // from a crossfade that finished minutes ago
        // fade_out_at()/fade_out_frames() are the same atomics GatedSource::next()
        // itself reads every render pull, so this is exactly the condition that decides
        // whether the mixer is still summing two live sources
        // requires decision.current() too, that's the incoming half of the same crossfade,
        // promoted there the instant the fade fired (see directive.rs's doc comment on how
        // fast promotion follows firing); without it there's nothing to reconstruct the "in"
        // track from, so fall through to the normal single-track snapshot path below instead
        let mid_crossfade = self.fading_out.as_ref().and_then(|out_slot| {
            let fade_out_at = out_slot.handle.fade_out_at();
            let fade_out_frames = out_slot.handle.fade_out_frames();
            if fade_out_at == UNSCHEDULED {
                tracing::info!("[AUDIO] set_output_device: mid_crossfade = None (fade_out_at UNSCHEDULED)");
                return None;
            }
            let elapsed = old_now.saturating_sub(fade_out_at);
            if elapsed >= fade_out_frames {
                tracing::info!(
                    "[AUDIO] set_output_device: mid_crossfade = None (stale — elapsed={} >= fade_out_frames={})",
                    elapsed, fade_out_frames
                );
                return None;
            }
            let in_slot = match self.decision.current() {
                Some(s) => s,
                None => {
                    tracing::warn!("[AUDIO] set_output_device: mid_crossfade = None (fading_out present but decision.current() is None!)");
                    return None;
                }
            };
            let out_pos = old_now.saturating_sub(out_slot.handle.target_frame());
            let in_pos = old_now.saturating_sub(in_slot.handle.target_frame());
            tracing::info!(
                "[AUDIO] set_output_device: mid_crossfade = Some — out='{}' pos_frames={}, in='{}' pos_frames={}, \
                 fade_elapsed_frames={}, fade_total_frames={}",
                out_slot.handle.path, out_pos, in_slot.handle.path, in_pos, elapsed, fade_out_frames
            );
            Some((
                out_slot.handle.path.clone(),
                out_slot.handle.replay_gain_db(),
                out_pos,
                in_slot.handle.path.clone(),
                in_slot.handle.replay_gain_db(),
                in_pos,
                elapsed,
                fade_out_frames,
            ))
        });

        // case A: the normal single-track snapshot, skipped entirely when mid_crossfade
        // above already found something, since that branch reconstructs current_info
        // itself from the incoming track's own path/position instead
        let current_rg = self.decision.current().and_then(|s| s.handle.replay_gain_db());
        let snapshot = if mid_crossfade.is_some() {
            None
        } else {
            self.current_info.as_ref().map(|info| {
                let pos = if was_paused {
                    info.offset
                } else {
                    Duration::from_secs_f64(info.position_secs())
                };
                (info.path.clone(), current_rg, pos)
            })
        };
        let volume = self.volume;
        let repeat_one = self.repeat_one;
        let replay_gain_enabled = self.replay_gain_enabled.load(Ordering::Relaxed);
        let limiter_enabled = self.limiter_enabled.load(Ordering::Relaxed);
        let eq_settings = self.eq_settings.clone();
        let audio_effects_settings = self.audio_effects_settings;
        // AudioEngine::new() always constructs a fresh DecisionThread with crossfade_seconds
        // hardcoded to 0 (disabled), nothing about a device switch carries the live setting
        // over on its own, so without this a switch silently disables crossfade until
        // something else calls set_crossfade_seconds() again (e.g. nudging the settings
        // slider, which is exactly the workaround this bug produced)
        let crossfade_seconds = self.decision.crossfade_seconds_handle().load(Ordering::Acquire);

        // captured before decision.clear() below discards it, decision.next_slot() is the
        // only source of truth for "was something actually preloaded"
        // replay gain travels with it so the re-preload dispatched below on new_engine
        // doesn't silently drop the adjustment (engine.rs has no other record of it,
        // preload()'s normal caller sources it fresh from library metadata each time, which
        // isn't available from inside a device switch)
        // mid-crossfade this is naturally None, next_slot() was already consumed by the
        // promotion that populated fading_out/decision.current() in the first place, so
        // there's nothing dangling to re-preload here; that's handled below instead
        let discarded_preload = self.decision.next_slot()
            .map(|slot| (slot.handle.path.clone(), slot.handle.replay_gain_db()));

        // stop the old device's gated decode threads, this AudioEngine instance is about to
        // be replaced wholesale by *self = new_engine below regardless, but without this
        // their SymphoniaSource loops would keep decoding in the background indefinitely
        // (same Duration::MAX-sentinel mechanism stop() uses, see its own doc comment)
        // fading_out's decode thread is just as live as old_current/old_next's and needs
        // the same treatment => mid_crossfade above already read everything it needed off
        // the handle before this
        let (old_current, old_next) = self.decision.clear();
        for slot in old_current.into_iter().chain(old_next).chain(self.fading_out.take()) {
            let _ = slot.handle.seek_tx.send(Duration::MAX);
        }

        // the old sink has to go before an exclusive open: WASAPI returns
        // AUDCLNT_E_DEVICE_IN_USE while the previous client is still alive.
        // for a plain shared switch the old stream is kept until the new one is up,
        // so a failed open never leaves the app silent.
        let mut old_output = Some(std::mem::replace(&mut self.output, OutputSink::Closed));
        let is_currently_exclusive = old_output.as_ref().is_some_and(|s| s.is_exclusive());
        let requested_exclusive = matches!(mode, OutputMode::Exclusive { .. });
        if is_currently_exclusive || requested_exclusive {
            old_output.take();
        }

        let (mut new_engine, new_event_rx, new_gated_open_result_rx, new_device_list) =
            match AudioEngine::build(&eq_settings, device_name.clone(), mode.clone()) {
                Ok(v) => {
                    old_output.take();
                    v
                }
                Err(e) if requested_exclusive => {
                    tracing::warn!(
                        "[AUDIO] Exclusive rebuild failed, retrying shared on requested device: {}",
                        e
                    );
                    let (mut engine, evt, gated, dl) =
                        match AudioEngine::build(&eq_settings, device_name.clone(), OutputMode::Shared)
                            .or_else(|_| AudioEngine::build(&eq_settings, None, OutputMode::Shared))
                        {
                            Ok(res) => res,
                            Err(e2) => {
                                if let Some(prev) = old_output.take() {
                                    self.output = prev;
                                }
                                return Err(format!("{} (shared fallback failed: {})", e, e2));
                            }
                        };
                    // keep the preference: the next play/resume retries. `suspended` is
                    // what the UI shows, telemetry never claims `active`
                    engine.exclusive_requested = true;
                    engine.exclusive_suspended = true;
                    engine.exclusive_error = Some(e.clone());
                    engine.output_fallback_active = true;
                    if engine.output_fallback_reason.is_none() {
                        engine.output_fallback_reason = Some(format!(
                            "Exclusive mode unavailable ({}); using Shared mode.",
                            e
                        ));
                    }
                    (engine, evt, gated, dl)
                }
                Err(e) => {
                    if let Some(prev) = old_output.take() {
                        self.output = prev;
                    }
                    return Err(e);
                }
            };

        tracing::info!(
            "[AUDIO] set_output_device: new engine built — new_sample_rate={}, old_sample_rate={}, \
             mid_crossfade_branch={}, snapshot_present={}, crossfade_seconds={}",
            new_engine.device_sample_rate.get(), old_sample_rate as u64,
            mid_crossfade.is_some(), snapshot.is_some(), crossfade_seconds,
        );

        new_engine.set_volume(volume);
        new_engine.set_audio_effects(audio_effects_settings);
        new_engine.replay_gain_enabled.store(replay_gain_enabled, Ordering::Relaxed);
        new_engine.limiter_enabled.store(limiter_enabled, Ordering::Relaxed);
        new_engine.skip_silence_enabled.store(self.skip_silence_enabled.load(Ordering::Relaxed), Ordering::Relaxed);
        new_engine.automix_enabled.store(self.automix_enabled.load(Ordering::Relaxed), Ordering::Relaxed);
        new_engine.automix_intensity.store(self.automix_intensity.load(Ordering::Relaxed), Ordering::Relaxed);
        new_engine.repeat_one = repeat_one;
        new_engine.user_crossfade_seconds = crossfade_seconds;
        if new_engine.exclusive_active || new_engine.rate_match_active {
            // purity: crossfade stays off while the exclusive/rate-matched stream is live
            new_engine.set_crossfade_seconds(0);
        } else {
            new_engine.set_crossfade_seconds(crossfade_seconds);
            if let OutputMode::Shared = mode {
                // a shared rebuild off an exclusive session keeps the preference so
                // resume can reacquire; `suspended` is what the UI shows meanwhile
                new_engine.exclusive_requested = self.exclusive_requested;
                new_engine.exclusive_suspended =
                    self.exclusive_requested && !self.exclusive_active && !self.rate_match_active;
                if new_engine.exclusive_suspended {
                    new_engine.exclusive_error = None;
                }
                new_engine.exclusive_mode_kind = self.exclusive_mode_kind.clone();
                new_engine.exclusive_backend = self.exclusive_backend.clone();
                new_engine.exclusive_format = self.exclusive_format.clone();
            }
        }

        if let Some((out_path, out_rg, out_pos_frames, in_path, in_rg, in_pos_frames, fade_elapsed_frames, fade_total_frames)) = mid_crossfade {
            new_engine.pending_track_advanced = false;
            new_engine.pending_seek = None;
            new_engine.pending_seek_fraction = None;
            new_engine.pending_paused = false;
            new_engine.paused_flag.store(false, Ordering::Relaxed);

            // frame counts were read off the old clock/sample rate
            // re-express as 'Duration' (sample-rate-independent) so they're meaningful
            // against whatever the new device's device_sample_rate turns out to be
            let out_position = Duration::from_secs_f64(out_pos_frames as f64 / old_sample_rate);
            let in_position = Duration::from_secs_f64(in_pos_frames as f64 / old_sample_rate);
            let fade_elapsed = Duration::from_secs_f64(fade_elapsed_frames as f64 / old_sample_rate);
            let fade_total = Duration::from_secs_f64(fade_total_frames as f64 / old_sample_rate);

            new_engine.current_info = Some(TrackInfo {
                path: in_path.clone(),
                duration: None,
                started: Instant::now(),
                offset: in_position,
            });

            let abort = Arc::new(AtomicBool::new(false));
            new_engine.play_abort = Arc::clone(&abort);
            // deliberately a separate flag from play_abort
            // (see the identical fix in the snapshot branch below for why aliasing them is a real bug)
            // harmless here in practice since case b never calls preload() afterward, but
            // kept unshared for consistency
            new_engine.preload_abort = Arc::new(AtomicBool::new(false));

            // both opens dispatched concurrently
            // worker.rs's gated_open_result_rx arm matches each against pending_fade_resume
            // (checked before the normal is_play/is_preload logic, since in_gen below is
            // also current_generation and would otherwise be treated as a plain hard-cut resume)
            // and reconstructs each side's fade envelope independently as its own result
            // arrives, in whichever order that happens
            let out_gen = new_engine.dispatch_gated_open(&out_path, out_rg, Arc::clone(&abort), Some(out_position));
            let in_gen = new_engine.dispatch_gated_open(&in_path, in_rg, abort, Some(in_position));
            new_engine.current_generation = in_gen;
            new_engine.pending_paused = was_paused;
            new_engine.pending_fade_resume = Some(PendingFadeResume {
                out_generation: Some(out_gen),
                in_generation: Some(in_gen),
                fade_elapsed,
                fade_total,
            });

            tracing::info!(
                "[AUDIO] Device switch: resuming mid-crossfade — out '{}' @{:.3}s, in '{}' @{:.3}s, \
                 fade {:.2}s/{:.2}s (gens {}/{})",
                out_path, out_position.as_secs_f64(), in_path, in_position.as_secs_f64(),
                fade_elapsed.as_secs_f64(), fade_total.as_secs_f64(), out_gen, in_gen
            );
        } else if let Some((path, rg, position)) = snapshot {
            new_engine.pending_track_advanced = false;
            new_engine.pending_seek = None;
            new_engine.pending_seek_fraction = None;
            new_engine.pending_paused = false;
            new_engine.paused_flag.store(false, Ordering::Relaxed);

            new_engine.current_info = Some(TrackInfo {
                path: path.clone(),
                duration: None,
                started: Instant::now(),
                offset: position,
            });

            let abort = Arc::new(AtomicBool::new(false));
            new_engine.play_abort = Arc::clone(&abort);
            // not the same Arc as play_abort, this was the actual bug (see the diagnostic
            // log trace: switching devices with something preloaded went silent, and
            // re-adjusting the crossfade slider afterward "fixed" it)
            // preload(), called a few lines below via the discarded_preload re-dispatch,
            // does self.preload_abort.store(true, ...) to cancel whatever previous preload
            // task it's superseding
            // when preload_abort and play_abort alias the same AtomicBool, that store also
            // silently aborts this resume dispatch's still-in-flight decode => the gated
            // worker never sends a result for it, decision.current() never gets populated,
            // and with it every downstream auto-crossfade tick has nothing to fire against
            // until something else (unrelated) forces a fresh play() with its own unshared abort flag
            new_engine.preload_abort = Arc::new(AtomicBool::new(false));

            // worker.rs's gated_open_result_rx is_play arm calls handle.schedule_now on a
            // matching-generation result, so this only makes current_generation match, so
            // that arm recognizes the result as "play"
            let generation = new_engine.dispatch_gated_open(&path, rg, abort, Some(position));
            new_engine.current_generation = generation;
            new_engine.pending_paused = was_paused;

            tracing::info!(
                "[AUDIO] Device switch: resuming '{}' at {:.3}s via gated pipeline (gen {})",
                path, position.as_secs_f64(), generation
            );
        } else {
            tracing::warn!(
                "[AUDIO] set_output_device: neither mid_crossfade nor snapshot present — nothing \
                 to resume (was current_info None, i.e. nothing was playing before the switch?)"
            );
        }

        *event_rx_slot = new_event_rx;
        *gated_open_result_rx_slot = new_gated_open_result_rx;

        // re-dispatch the discarded preload against the new device
        // without this, the gated pipeline's 'next' slot stays empty for the rest of the (resumed) current track
        if let Some((path, replay_gain_db)) = discarded_preload {
            tracing::info!("[AUDIO] Device switch: re-preloading: {}", path);
            if let Err(e) = new_engine.preload(&path, replay_gain_db, 0) {
                tracing::warn!("[AUDIO] Device switch: re-preload failed for {}: {}", path, e);
            }
        }

        *self = new_engine;

        tracing::info!("[AUDIO] Output device switched successfully");
        Ok(new_device_list)
    }

    pub fn set_repeat_one(&mut self, enabled: bool) {
        self.repeat_one = enabled;
        if let Some(slot) = self.decision.current() {
            let _ = slot.handle.repeat_one_tx.send(enabled);
        }
    }

    /// now also forwards to decision's shared atomic
    /// maybe_auto_crossfade below reads only that (via DecisionThread::tick), so this write
    /// is what makes a live SetCrossfadeSeconds command take effect on the very next tick
    pub fn set_crossfade_seconds(&mut self, secs: u32) {
        self.decision.set_crossfade_seconds(secs);
        tracing::info!("[AUDIO] Crossfade set to {}s", secs);
    }

    pub fn set_crossfade_curve(&mut self, curve: String) {
        self.decision.set_crossfade_curve(&curve);
        tracing::info!("[AUDIO] Crossfade curve set to {}", curve);
    }

    /// manual "skip to next" / user-triggered crossfade, routed through the gated pipeline's DecisionThread
    /// this function's only job is: should the next track start playing right now
    /// promoting 'next' to 'current' and emitting TrackAdvanced is
    /// directive::poll_completed_transition's job, called from worker.rs right after this
    pub fn trigger_crossfade(&mut self) {
        if !self.decision.trigger_manual() {
            tracing::warn!(
                "[AUDIO] trigger_crossfade: nothing preloaded on the gated pipeline yet (preload gen {})",
                self.gated_preload_generation
            );
            return;
        }
        // trigger_manual just wrote a fresh target_frame/fade_out_at anchored to clock.now
        // if we're paused, that anchor is current as of right now, so resume() must only
        // compensate for pause time after this point, not the whole original pause
        // see seek()'s doc comment on why skipping this double-counts the pre-trigger pause duration
        if self.paused_flag.load(Ordering::Relaxed) {
            self.paused_at = Some(self.gated_clock.now());
        }
        tracing::info!("[AUDIO] Crossfade triggered via gated pipeline (decision.trigger_manual)");
    }

    /// called on the same periodic tick as before (worker.rs's 100ms crossfade_tick), but
    /// the decision of "is it time" lives entirely in DecisionThread::tick(), real
    /// frame-accurate position against the shared clock
    /// this function is now just the wire between the tick and that decision; see
    /// decision.rs's module docs for why the auto and manual paths are the same primitive underneath
    ///
    /// guards on repeat_one before ever calling decision.tick()
    /// DecisionThread has no notion of repeat-one at all, it only ever looks at current's
    /// decoded duration_frames vs. position, so with repeat-one on and any track preloaded
    /// as next (the frontend preloads the actual next queue track unconditionally,
    /// regardless of repeat mode, see _schedulePreload in playback.ts), tick() would fire
    /// an automatic crossfade away from the looping track once position entered the
    /// crossfade window, defeating repeat-one entirely
    /// repeat-one's own looping is handled independently and invisibly to this pipeline,
    /// entirely inside SymphoniaSource (seeks back to 0 in place, same decode source,
    /// never emits TrackFinished, see symphonia.rs), so the correct fix is simply: don't
    /// ask DecisionThread to consider crossfading at all while repeat-one is active
    /// a manual trigger_crossfade() (explicit user skip) is deliberately not guarded here,
    /// repeat-one shouldn't block a user-initiated "skip to next"
    pub fn maybe_auto_crossfade(&mut self) {
        if !should_attempt_auto_crossfade(self.repeat_one) {
            return;
        }
        // belt and suspenders alongside the shift_forward compensation in resume()
        // even if some path re-pauses without going through pause()/resume()
        // (e.g. a device switch's pending_paused restore),
        // a live pause must never let tick() see clock-time-elapsed as if it were audio-played
        if self.paused_flag.load(Ordering::Relaxed) {
            return;
        }
        self.decision.tick();
    }
}

/// pure decision extracted from maybe_auto_crossfade purely for testability
/// AudioEngine itself can't be constructed in a unit test without a real cpal output device,
/// so the one piece of actual logic in that function (the repeat-one guard) is isolated here
/// where it can be exercised directly
fn should_attempt_auto_crossfade(repeat_one: bool) -> bool {
    !repeat_one
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_crossfade_is_suppressed_while_repeat_one_is_active() {
        assert!(
            !should_attempt_auto_crossfade(true),
            "repeat-one must suppress the automatic tick — see maybe_auto_crossfade()'s own doc \
             comment for why (DecisionThread has no idea repeat-one exists)"
        );
    }

    #[test]
    fn auto_crossfade_proceeds_normally_when_repeat_one_is_off() {
        assert!(
            should_attempt_auto_crossfade(false),
            "the overwhelming majority case — repeat-one off must not block anything"
        );
    }

    #[test]
    fn position_secs_clamps_to_known_duration() {
        // TrackInfo::position_secs is read by seek()'s live-position math, pause()'s
        // offset-snapshot, and set_output_device()'s device-switch snapshot
        // a position that overshoots a known duration (e.g. wall-clock elapsed briefly
        // outracing the last reported decode duration right at a track's tail) would
        // corrupt all three, confirms the min() clamp actually holds
        let info = TrackInfo {
            path: "test.mp3".to_string(),
            duration: Some(Duration::from_secs(10)),
            // way past the track's own end
            started: Instant::now() - Duration::from_secs(50),
            offset: Duration::ZERO,
        };
        assert_eq!(
            info.position_secs(), 10.0,
            "position must never exceed the track's own known duration"
        );
    }

    #[test]
    fn position_secs_without_a_known_duration_is_unclamped() {
        // before a track's real decoded duration has arrived (early in play()/preload(),
        // duration: None until the gated_open_result_rx arm fills it in), position_secs has
        // nothing to clamp against and must just report elapsed time as-is rather than panicking
        let info = TrackInfo {
            path: "test.mp3".to_string(),
            duration: None,
            started: Instant::now() - Duration::from_millis(250),
            offset: Duration::from_secs(1),
        };
        let pos = info.position_secs();
        assert!(
            pos >= 1.2 && pos < 2.0,
            "expected roughly offset(1.0s) + elapsed(~0.25s) with no clamping, got {}",
            pos
        );
    }

    #[test]
    fn position_secs_includes_offset_from_a_prior_seek_or_resume() {
        // offset is what seek()/resume() snapshot into before resetting 'started'
        // confirms the two compose correctly
        // (this is the same formula pause()/seek() rely on to report a stable position
        // across multiple seeks within one play-through)
        let info = TrackInfo {
            path: "test.mp3".to_string(),
            duration: Some(Duration::from_secs(300)),
            started: Instant::now() - Duration::from_secs(3),
            offset: Duration::from_secs(30),
        };
        let pos = info.position_secs();
        assert!(
            pos >= 32.5 && pos < 34.0,
            "expected roughly offset(30s) + elapsed(~3s), got {}",
            pos
        );
    }
}
