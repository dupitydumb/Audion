use std::sync::{Arc, Mutex};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use crossbeam::channel::{unbounded, Receiver, Sender};
use tauri::Emitter;

use super::chain::AudionChain;
use super::dsp::{AudioEffectsSettings, EqSettings};
use super::event_bridge;
use super::mod_types::{AudioEvent, AudioTelemetry, DeviceList, ExclusiveStatus};
use super::engine::{AudioEngine, TrackInfo};
use super::probe::probe_audio_format;
// gated_open_result_rx (GatedOpenResult) is the only open-result channel selected on in the command loop below
use super::gated_worker::GatedOpenResult;
use super::decision::TrackSlot;
use super::directive;


pub enum AudioCommand {
    Play(String, Option<f32>),
    PlayAt(String, Option<f32>, f64),
    Preload(String, Option<f32>, u32),
    Pause,
    Resume,
    Stop,
    Seek(f64),
    /// absolute position in seconds rather than Seek's 0.0-1.0 fraction =>
    /// used by android_auto's jni bridge (see engine::seek_absolute)
    SeekAbsolute(f64),
    SetVolume(f32),
    SetEq(EqSettings),
    SetAudioEffects(AudioEffectsSettings),
    SetRepeatOne(bool),
    SetReplayGainEnabled(bool),
    SetLimiterEnabled(bool),
    SetSkipSilence(bool),
    SetAutomix(bool),
    SetAutomixIntensity(u32),
    /// verified result goes back on the reply channel; a rejected enable
    /// leaves the engine on shared output
    SetExclusiveMode {
        enabled: bool,
        reply: Option<Sender<Result<ExclusiveStatus, String>>>,
    },
    SetOutputDevice(Option<String>),
    /// Mobile native route observer (USB DAC attached/detached or switched to speaker/BT)
    RouteChanged { is_usb_dac: bool },
    SetCrossfadeSeconds(u32),
    SetCrossfadeCurve(String),
    TriggerCrossfade,
}

#[derive(Clone)]
pub struct PlaybackStateSync {
    command_tx: Sender<AudioCommand>,
    pub device_list: Arc<Mutex<DeviceList>>,
    pub telemetry: Arc<Mutex<AudioTelemetry>>,
}

/// reacquires/retunes exclusive output for `path` when the preference is on.
/// Failure keeps whatever output the engine already has and records the reason.
fn ensure_exclusive_format(
    engine: &mut AudioEngine,
    path: &str,
    event_rx: &mut Receiver<AudioEvent>,
    gated_open_result_rx: &mut Receiver<GatedOpenResult>,
    emit: &dyn Fn(AudioEvent),
) {
    if !engine.exclusive_requested {
        return;
    }
    let Ok(fmt) = probe_audio_format(path) else {
        return;
    };
    let (rate, channels) = (fmt.sample_rate.get(), fmt.channels.get());
    let is_active = engine.exclusive_active || engine.rate_match_active;
    let needs_switch = !is_active
        || engine.device_sample_rate.get() != rate
        || engine.device_channels.get() != channels;
    if !needs_switch {
        return;
    }
    match engine.apply_exclusive(true, rate, channels, event_rx, gated_open_result_rx) {
        Ok(()) => tracing::info!(
            "[AUDIO] Exclusive output active at {} Hz / {} ch",
            rate,
            channels
        ),
        Err(e) => {
            // preference stays on (settings toggle is still active); report the verified
            // state as requested-but-suspended and retry on the next play
            engine.exclusive_requested = true;
            engine.exclusive_suspended = true;
            tracing::warn!("[AUDIO] Exclusive output unavailable: {}", e)
        }
    }
    emit(AudioEvent::ExclusiveStateChanged {
        status: engine.exclusive_status(),
    });
}

impl PlaybackStateSync {
    /// player_event_tx receives a copy of every AudioEvent originally only meant for the fronted
    /// this is how player.rs's actor learns about TrackAdvanced/TrackFinished
    ///
    /// the actor reaches event_bridge::get_app_handle each time it emits instead,
    /// so it starts notifying the webview when .setup() calls event_bridge::set_app_handle,
    /// with no restart of this thread and no dropped playback state
    pub fn new(player_event_tx: Sender<AudioEvent>) -> Self {
        let (tx, rx) = unbounded::<AudioCommand>();
        let device_list = Arc::new(Mutex::new(DeviceList {
            devices: Vec::new(),
        }));
        let telemetry = Arc::new(Mutex::new(AudioTelemetry::default()));
        let telemetry_clone = Arc::clone(&telemetry);

        let device_list_clone = Arc::clone(&device_list);

        std::thread::spawn(move || {
            // retry a bounded number of times with fresh engine state
            const MAX_RESTARTS: u32 = 5;
            let mut restarts = 0u32;

            'restart: loop {
            let mut engine_opt: Option<AudioEngine> = None;
            let mut eq_settings = EqSettings::default();
            let mut audio_effects_settings = AudioEffectsSettings::default();

            let mut event_rx: Receiver<AudioEvent> = crossbeam::channel::never();
            // carries both play()- and preload()-generation results from the gated pipeline
            // the is_play / is_preload cases
            let mut gated_open_result_rx: Receiver<GatedOpenResult> = crossbeam::channel::never();

            #[cfg(target_os = "android")]
            let last_notified_pos_sec = std::cell::Cell::new(u64::MAX);

            let emit = |evt: AudioEvent| {
                use tauri::Emitter;
                let _ = player_event_tx.send(evt.clone());

                // keeps auto/the notification's seek bar moving without a webview
                // see notify_position's doc comment; throttle to integer-second changes
                #[cfg(target_os = "android")]
                if let AudioEvent::StateChanged { position } = &evt {
                    let sec = (*position).max(0.0) as u64;
                    if sec != last_notified_pos_sec.get() {
                        last_notified_pos_sec.set(sec);
                        crate::android_auto::jni_bridge::notify_position(*position);
                    }
                }

                let Some(app_handle) = event_bridge::get_app_handle() else { return };
                if let Err(e) = app_handle.emit("audio://event", &evt) {
                    tracing::warn!("[AUDIO] Failed to emit event: {}", e);
                }
            };

            // engine-owned fields win over whatever the per-track telemetry says
            let publish_engine_telemetry = |engine: &AudioEngine,
                                            buffer_ratios: &std::collections::HashMap<u64, f32>| {
                let mut snapshot = if let Some(mut t) = engine.decision.current_telemetry() {
                    engine.apply_telemetry(&mut t);
                    if t.source_kind == "stream" {
                        if let Some(&ratio) = buffer_ratios.get(&engine.current_generation) {
                            t.buffer_ratio = Some(ratio);
                        }
                    }
                    if let Ok(mut lock) = telemetry_clone.lock() {
                        *lock = t.clone();
                    }
                    Some(t)
                } else if let Ok(mut lock) = telemetry_clone.lock() {
                    engine.apply_telemetry(&mut lock);
                    if lock.source_kind == "stream" {
                        if let Some(&ratio) = buffer_ratios.get(&engine.current_generation) {
                            lock.buffer_ratio = Some(ratio);
                        }
                    }
                    Some(lock.clone())
                } else {
                    None
                };

                if let Some(t) = snapshot.take() {
                    if let Some(app_handle) = event_bridge::get_app_handle() {
                        let chain = AudionChain::from_telemetry(&t);
                        let _ = app_handle.emit("audio_chain_updated", &chain);
                    }
                }
            };

            let mut buffer_ratios: std::collections::HashMap<u64, f32> =
                std::collections::HashMap::new();

            // Phase 1B: Native HTTP stream stall watchdog state
            let mut stall_last_gen: u64 = u64::MAX;
            let mut stall_last_frames: u64 = 0;
            let mut stall_last_progress_at: Instant = Instant::now();
            let mut refresh_emitted_for_gen: Option<u64> = None;
            let mut refresh_track_key: Option<String> = None;
            let mut refresh_attempts: u32 = 0;

            // Phase 1C: Rate-limit shared-mode hotplug auto-reopen (at most once per 2s)
            let mut last_shared_reopen_at: Option<Instant> = None;

            let poll_and_apply = |engine: &mut AudioEngine,
                                  emit: &dyn Fn(AudioEvent),
                                  buffer_ratios: &mut std::collections::HashMap<u64, f32>| {
                // _with_outgoing variant (see directive.rs)
                // so the promoted away outgoing slot gets kept in engine.fading_out
                // instead of dropped
                // a mid-crossfade device switch (set_output_device's case B) needs it to still be there
                if let Some((evt, outgoing)) =
                    directive::poll_completed_transition_with_outgoing(&mut engine.decision)
                {
                    let mut promoted_gen: Option<u64> = None;
                    if let AudioEvent::TrackAdvanced { generation, ref new_path, duration } = evt {
                        engine.current_generation = generation;
                        engine.current_info = Some(TrackInfo {
                            path: new_path.clone(),
                            duration,
                            started: Instant::now(),
                            offset: Duration::ZERO,
                        });
                        promoted_gen = Some(generation);
                    }
                    engine.fading_out = outgoing;
                    publish_engine_telemetry(engine, buffer_ratios);
                    emit(evt);
                    if let Some(generation) = promoted_gen {
                        if let Some(&ratio) = buffer_ratios.get(&generation) {
                            emit(AudioEvent::BufferProgress { generation, ratio });
                        }
                        buffer_ratios.retain(|&g, _| {
                            g == engine.current_generation || g == engine.gated_preload_generation
                        });
                    }
                }
            };

            // Offload periodic CPAL output device enumeration from the audio command thread
            // so slow OS driver queries never stall transport commands or auto-crossfades.
            let device_watch_active = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let device_watch_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (device_watch_tx, device_watch_rx) = crossbeam::channel::bounded::<DeviceList>(1);
            {
                let device_list_bg = Arc::clone(&device_list_clone);
                let watch_active_bg = Arc::clone(&device_watch_active);
                let watch_stop_bg = Arc::clone(&device_watch_stop);
                let _ = std::thread::Builder::new()
                    .name("audion-device-watch".to_string())
                    .spawn(move || {
                        loop {
                            std::thread::sleep(std::time::Duration::from_millis(2500));
                            if watch_stop_bg.load(Ordering::Relaxed) {
                                break;
                            }
                            // On mobile, OS route-change callbacks (AudioDeviceCallback / AVAudioSession)
                            // already handle device changes; skip polling when idle/paused to save battery.
                            #[cfg(any(target_os = "android", target_os = "ios"))]
                            if !watch_active_bg.load(Ordering::Relaxed) {
                                continue;
                            }
                            #[cfg(not(any(target_os = "android", target_os = "ios")))]
                            let _ = &watch_active_bg;
                            if let Ok(new_list) = crate::audio::audio_list_output_devices() {
                                let changed = {
                                    if let Ok(guard) = device_list_bg.lock() {
                                        let prev_ids: Vec<(&str, bool)> = guard.devices.iter().map(|d| (d.id.as_str(), d.is_default)).collect();
                                        let next_ids: Vec<(&str, bool)> = new_list.devices.iter().map(|d| (d.id.as_str(), d.is_default)).collect();
                                        prev_ids != next_ids
                                    } else {
                                        false
                                    }
                                };
                                if changed {
                                    if let Err(crossbeam::channel::TrySendError::Disconnected(_)) =
                                        device_watch_tx.try_send(new_list)
                                    {
                                        break;
                                    }
                                }
                            }
                        }
                    });
            }

            // drives AudioEngine::maybe_auto_crossfade and idle output-stream parking;
            // dynamically disabled via `never_tick` when the engine is idle/parked
            let crossfade_tick = crossbeam::channel::tick(std::time::Duration::from_millis(100));
            let never_tick = crossbeam::channel::never::<std::time::Instant>();

            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| { loop {
                let needs_tick = engine_opt.as_ref().is_some_and(|e| {
                    let is_playing = e.current_info.is_some()
                        && !e.paused_flag.load(Ordering::Relaxed);
                    is_playing
                        || e.exclusive_idle_deadline.is_some()
                        || e.shared_idle_deadline.is_some()
                });
                let is_actively_playing = engine_opt.as_ref().is_some_and(|e| {
                    e.current_info.is_some() && !e.paused_flag.load(Ordering::Relaxed)
                });
                device_watch_active.store(is_actively_playing, Ordering::Relaxed);
                let tick_rx = if needs_tick { &crossfade_tick } else { &never_tick };

                crossbeam::select! {
                    recv(device_watch_rx) -> msg => {
                        if let Ok(new_list) = msg {
                            if let Ok(mut guard) = device_list_clone.lock() {
                                for d in &new_list.devices {
                                    if d.is_external_dac && !guard.devices.iter().any(|p| p.id == d.id) {
                                        emit(AudioEvent::DacConnected { device: d.clone() });
                                    }
                                }
                                for p in &guard.devices {
                                    if p.is_external_dac && !new_list.devices.iter().any(|d| d.id == p.id) {
                                        emit(AudioEvent::DacDisconnected {
                                            device_id: p.id.clone(),
                                            name: p.name.clone(),
                                        });
                                    }
                                }
                                *guard = new_list.clone();
                            }
                            emit(AudioEvent::DeviceListChanged { devices: new_list.clone() });
                            if let Some(engine) = engine_opt.as_mut() {
                                if let Some(ref active_id) = engine.selected_device_id {
                                    if !new_list.devices.iter().any(|d| &d.id == active_id) {
                                        let old_name = engine.output_label.clone();
                                        if let Err(e) = engine.set_output_device(None, &mut event_rx, &mut gated_open_result_rx) {
                                            tracing::warn!("[AUDIO] Fallback after device disconnect failed: {}", e);
                                        } else {
                                            engine.output_fallback_active = true;
                                            engine.output_fallback_reason = Some(format!(
                                                "Output '{}' disconnected; fell back to '{}'.",
                                                old_name, engine.output_label
                                            ));
                                            publish_engine_telemetry(engine, &buffer_ratios);
                                            emit(AudioEvent::ActiveDeviceChanged {
                                                device_id: engine.selected_device_id.clone(),
                                                device_name: engine.output_label.clone(),
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }

                    recv(tick_rx) -> _ => {

                        if let Some(engine) = engine_opt.as_mut() {
                            engine.maybe_auto_crossfade();
                            // the tick may just have caused DecisionThread to fire an auto-crossfade
                            // poll once to see if that fire has ALSO become live on the shared clock
                            // has_fired() alone isn't enough (see directive.rs's doc comment)
                            // if so, promote next=>current and emit TrackAdvanced
                            poll_and_apply(engine, &emit, &mut buffer_ratios);

                            if engine.shared_release_due() {
                                engine.suspend_shared();
                            }

                            // Phase 1C: Live shared-mode device hotplug / stream error auto-reopen
                            if !engine.exclusive_active
                                && !engine.rate_match_active
                                && super::output::shared::stream_error_flagged()
                                && engine.has_active_track()
                            {
                                let can_reopen = last_shared_reopen_at
                                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(2));
                                if can_reopen {
                                    last_shared_reopen_at = Some(Instant::now());
                                    tracing::info!("[AUDIO] Shared stream error / default device change detected while active; auto-reopening");
                                    match engine.reopen_shared_output_preserving_playback(
                                        &mut event_rx,
                                        &mut gated_open_result_rx,
                                    ) {
                                        Ok(new_device_list) => {
                                            if let Ok(mut cached) = device_list_clone.lock() {
                                                *cached = new_device_list;
                                            }
                                            publish_engine_telemetry(engine, &buffer_ratios);
                                            emit(AudioEvent::ActiveDeviceChanged {
                                                device_id: engine.selected_device_id.clone(),
                                                device_name: engine.output_label.clone(),
                                            });
                                        }
                                        Err(e) => {
                                            tracing::error!("[AUDIO] Live shared reopen failed: {}", e);
                                            emit(AudioEvent::error(e));
                                        }
                                    }
                                }
                            }

                            // Phase 1B: Native HTTP stream stall watchdog (12s zero decoded-frame progress)
                            if engine.is_playing()
                                && engine.current_is_http_stream()
                                && engine.decision.current().is_some()
                            {
                                let cur_gen = engine.current_generation;
                                let cur_frames = engine.current_decoded_frames();
                                if cur_gen != stall_last_gen || cur_frames > stall_last_frames {
                                    stall_last_gen = cur_gen;
                                    stall_last_frames = cur_frames;
                                    stall_last_progress_at = Instant::now();
                                } else if stall_last_progress_at.elapsed() >= Duration::from_secs(12)
                                    && refresh_emitted_for_gen != Some(cur_gen)
                                {
                                    let pos = engine.current_position_secs();
                                    let track_key = engine
                                        .current_info
                                        .as_ref()
                                        .map(|i| i.path.clone());
                                    if refresh_track_key != track_key {
                                        refresh_track_key = track_key;
                                        refresh_attempts = 0;
                                    }
                                    refresh_emitted_for_gen = Some(cur_gen);
                                    if refresh_attempts < 2 {
                                        refresh_attempts += 1;
                                        tracing::warn!(
                                            "[AUDIO] HTTP stream stalled 12s at {:.2}s (gen {}, attempt {}/2); requesting refresh",
                                            pos, cur_gen, refresh_attempts
                                        );
                                        emit(AudioEvent::StreamNeedsRefresh {
                                            generation: cur_gen,
                                            position_secs: pos,
                                            reason: "stream_stalled_12s".to_string(),
                                        });
                                    } else {
                                        tracing::error!(
                                            "[AUDIO] HTTP stream stalled repeatedly at {:.2}s (gen {}); giving up",
                                            pos, cur_gen
                                        );
                                        emit(AudioEvent::error(
                                            "Stream stalled repeatedly after refresh attempts",
                                        ));
                                    }
                                }
                            } else {
                                stall_last_progress_at = Instant::now();
                            }

                            if engine.exclusive_active || engine.rate_match_active {
                                let reason = engine.exclusive_health_failure().or_else(|| {
                                    engine.exclusive_release_due()
                                        .then(|| "Released after pause".to_string())
                                });
                                if reason.is_some() {
                                    match engine.suspend_exclusive(
                                        reason,
                                        &mut event_rx,
                                        &mut gated_open_result_rx,
                                    ) {
                                        Ok(()) => {
                                            publish_engine_telemetry(engine, &buffer_ratios);
                                            emit(AudioEvent::ExclusiveStateChanged {
                                                status: engine.exclusive_status(),
                                            });
                                        }
                                        Err(e) => emit(AudioEvent::error(e)),
                                    }
                                }
                            }
                        }
                    }

                    recv(rx) -> msg => {
                        let cmd = match msg {
                            Ok(c) => c,
                            Err(_) => break,
                        };

                        if engine_opt.is_none() {
                            let mut last_err = String::new();
                            // a device picked in settings must be honoured
                            let init_device = match &cmd {
                                AudioCommand::SetOutputDevice(name) => name.clone(),
                                _ => None,
                            };
                            for attempt in 0..8u32 {
                                match AudioEngine::new(&eq_settings, init_device.clone()) {
                                    Ok((mut e, evt_rx, gated_open_rx, dl)) => {
                                        e.set_audio_effects(audio_effects_settings);
                                        event_rx = evt_rx;
                                        gated_open_result_rx = gated_open_rx;
                                        engine_opt = Some(e);
                                        if let Ok(mut cached) = device_list_clone.lock() {
                                            *cached = dl;
                                        }
                                        last_err.clear();
                                        break;
                                    }
                                    Err(e) => {
                                        tracing::warn!("[AUDIO] Engine init attempt {} failed: {}", attempt + 1, e);
                                        last_err = e;
                                        std::thread::sleep(std::time::Duration::from_millis(250 * (1u64 << attempt.min(4))));
                                    }
                                }
                            }
                            if !last_err.is_empty() {
                                tracing::error!("[AUDIO] Engine init failed after retries: {}", last_err);
                                emit(AudioEvent::error(last_err));
                                continue;
                            }
                        }

                        let engine = engine_opt.as_mut().unwrap();

                        match cmd {
                            AudioCommand::Play(path, rg) => {
                                // Reopen shared output stream if it was parked while idle
                                if !engine.exclusive_requested
                                    && matches!(engine.output, super::output::OutputSink::Closed)
                                {
                                    #[cfg(target_os = "ios")]
                                    crate::integrations::ios_audio::ensure_session_active();
                                    let device = engine.selected_device_id.clone();
                                    if let Err(e) = engine.set_output_device(
                                        device,
                                        &mut event_rx,
                                        &mut gated_open_result_rx,
                                    ) {
                                        tracing::error!("[AUDIO] Play: failed to reopen parked output: {}", e);
                                    } else {
                                        publish_engine_telemetry(engine, &buffer_ratios);
                                    }
                                }
                                // exclusive streams at the track's own rate: rebuild first
                                ensure_exclusive_format(
                                    engine,
                                    &path,
                                    &mut event_rx,
                                    &mut gated_open_result_rx,
                                    &emit,
                                );
                                engine.play(&path, rg);
                                refresh_emitted_for_gen = None;
                                stall_last_progress_at = Instant::now();
                                buffer_ratios.retain(|&g, _| g == engine.current_generation);
                            }
                            AudioCommand::PlayAt(path, rg, seek_secs) => {
                                if !engine.exclusive_requested
                                    && matches!(engine.output, super::output::OutputSink::Closed)
                                {
                                    #[cfg(target_os = "ios")]
                                    crate::integrations::ios_audio::ensure_session_active();
                                    let device = engine.selected_device_id.clone();
                                    if let Err(e) = engine.set_output_device(
                                        device,
                                        &mut event_rx,
                                        &mut gated_open_result_rx,
                                    ) {
                                        tracing::error!("[AUDIO] PlayAt: failed to reopen parked output: {}", e);
                                    } else {
                                        publish_engine_telemetry(engine, &buffer_ratios);
                                    }
                                }
                                ensure_exclusive_format(
                                    engine,
                                    &path,
                                    &mut event_rx,
                                    &mut gated_open_result_rx,
                                    &emit,
                                );
                                let initial = Duration::from_secs_f64(seek_secs.max(0.0));
                                engine.play_with_seek(&path, rg, Some(initial));
                                refresh_emitted_for_gen = None;
                                stall_last_progress_at = Instant::now();
                                buffer_ratios.retain(|&g, _| g == engine.current_generation);
                            }
                            AudioCommand::Preload(path, rg, crossfade_seconds) => {
                                let skip = (engine.exclusive_active || engine.rate_match_active)
                                    && probe_audio_format(&path).is_ok_and(|fmt| {
                                        fmt.sample_rate.get() != engine.device_sample_rate.get()
                                            || fmt.channels.get() != engine.device_channels.get()
                                    });
                                if skip {
                                    // gapless across rates would need resampling, which
                                    // exclusive explicitly refuses
                                    tracing::info!(
                                        "[AUDIO] Preload skipped in exclusive mode (rate mismatch): {}",
                                        path
                                    );
                                } else if let Err(e) = engine.preload(&path, rg, crossfade_seconds) {
                                    tracing::warn!("[AUDIO] preload error: {}", e);
                                }
                            }
                            AudioCommand::Pause => engine.pause(),
                            AudioCommand::Resume => {
                                #[cfg(target_os = "ios")]
                                crate::integrations::ios_audio::ensure_session_active();

                                if engine.output_needs_refresh() {
                                    tracing::info!("[AUDIO] Resume: output stream stale or errored, reopening");
                                    let device = engine.selected_device_id.clone();
                                    match engine.set_output_device(device, &mut event_rx, &mut gated_open_result_rx) {
                                        Ok(new_device_list) => {
                                            if let Ok(mut cached) = device_list_clone.lock() {
                                                *cached = new_device_list.clone();
                                            }
                                            // the rebuild re-dispatches the track with pending_paused
                                            // set from the old paused state; this resume must win
                                            engine.pending_paused = false;
                                            publish_engine_telemetry(engine, &buffer_ratios);
                                            emit(AudioEvent::ActiveDeviceChanged {
                                                device_id: engine.selected_device_id.clone(),
                                                device_name: engine.output_label.clone(),
                                            });
                                        }
                                        Err(e) => {
                                            tracing::error!("[AUDIO] Resume: output reopen failed: {}", e);
                                            emit(AudioEvent::error(e));
                                        }
                                    }
                                }
                                if engine.exclusive_requested && engine.exclusive_suspended {
                                    if let Some(path) = engine.current_info.as_ref().map(|i| i.path.clone()) {
                                        ensure_exclusive_format(
                                            engine,
                                            &path,
                                            &mut event_rx,
                                            &mut gated_open_result_rx,
                                            &emit,
                                        );
                                        // the rebuild re-dispatches the track with
                                        // pending_paused set; resume must win over it
                                        engine.pending_paused = false;
                                    }
                                }
                                engine.resume();
                            }
                            AudioCommand::Stop => engine.stop(),
                            AudioCommand::Seek(f) => {
                                if let Err(e) = engine.seek(f) {
                                    tracing::warn!("[AUDIO] seek error: {}", e);
                                }
                            }
                            AudioCommand::SeekAbsolute(secs) => {
                                if let Err(e) = engine.seek_absolute(secs) {
                                    tracing::warn!("[AUDIO] seek_absolute error: {}", e);
                                }
                            }
                            AudioCommand::SetVolume(v) => {
                                engine.set_volume(v);
                                publish_engine_telemetry(engine, &buffer_ratios);
                            }
                            AudioCommand::SetEq(s) => {
                                eq_settings = s.clone();
                                engine.set_eq(&s);
                                publish_engine_telemetry(engine, &buffer_ratios);
                            }
                            AudioCommand::SetAudioEffects(fx) => {
                                audio_effects_settings = fx.sanitized();
                                engine.set_audio_effects(audio_effects_settings);
                                publish_engine_telemetry(engine, &buffer_ratios);
                            }
                            AudioCommand::SetRepeatOne(v) => engine.set_repeat_one(v),
                            AudioCommand::SetReplayGainEnabled(v) => {
                                engine.set_replay_gain_enabled(v);
                                publish_engine_telemetry(engine, &buffer_ratios);
                            }
                            AudioCommand::SetLimiterEnabled(v) => {
                                engine.set_limiter_enabled(v);
                                publish_engine_telemetry(engine, &buffer_ratios);
                            }
                            AudioCommand::SetSkipSilence(v) => {
                                engine.set_skip_silence_enabled(v);
                                publish_engine_telemetry(engine, &buffer_ratios);
                            }
                            AudioCommand::SetAutomix(v) => {
                                engine.set_automix_enabled(v);
                                publish_engine_telemetry(engine, &buffer_ratios);
                            }
                            AudioCommand::SetAutomixIntensity(v) => {
                                engine.set_automix_intensity(v);
                                publish_engine_telemetry(engine, &buffer_ratios);
                            }
                            AudioCommand::SetExclusiveMode { enabled, reply } => {
                                let result = if enabled {
                                    let current = engine
                                        .current_info
                                        .as_ref()
                                        .and_then(|info| probe_audio_format(&info.path).ok());
                                    match current {
                                        Some(fmt) => engine.apply_exclusive(
                                            true,
                                            fmt.sample_rate.get(),
                                            fmt.channels.get(),
                                            &mut event_rx,
                                            &mut gated_open_result_rx,
                                        ),
                                        // nothing playing: prove the device can go exclusive
                                        // at its current rate
                                        None => engine.apply_exclusive(
                                            true,
                                            engine.device_sample_rate.get(),
                                            engine.device_channels.get(),
                                            &mut event_rx,
                                            &mut gated_open_result_rx,
                                        ),
                                    }
                                } else {
                                    engine.apply_exclusive(
                                        false,
                                        0,
                                        0,
                                        &mut event_rx,
                                        &mut gated_open_result_rx,
                                    )
                                };
                                // On Android/iOS, if no USB DAC is currently connected, keep
                                // the preference enabled in suspended mode so hot-plugging
                                // a USB DAC automatically acquires exclusive / rate-match mode.
                                #[cfg(any(target_os = "android", target_os = "ios"))]
                                let result = match result {
                                    Err(ref e) if enabled && e.contains("No USB DAC") => {
                                        engine.exclusive_requested = true;
                                        engine.exclusive_suspended = true;
                                        engine.rate_match_active = false;
                                        engine.exclusive_error = Some(
                                            "Exclusive mode suspended (no USB DAC connected)".to_string(),
                                        );
                                        Ok(())
                                    }
                                    other => other,
                                };
                                // the user's own attempt failed: the UI toggle reverts to off,
                                // so the backend preference must not linger either
                                if enabled && result.is_err() {
                                    engine.clear_exclusive_preference();
                                }
                                publish_engine_telemetry(engine, &buffer_ratios);
                                emit(AudioEvent::ExclusiveStateChanged {
                                    status: engine.exclusive_status(),
                                });
                                if let Some(tx) = reply {
                                    let status = engine.exclusive_status();
                                    let _ = tx.send(result.map(|_| status));
                                }
                            }
                            AudioCommand::RouteChanged { is_usb_dac } => {
                                if !is_usb_dac && (engine.exclusive_active || engine.rate_match_active) {
                                    match engine.suspend_exclusive(
                                        Some("Exclusive mode suspended (Bluetooth / Speaker active)".to_string()),
                                        &mut event_rx,
                                        &mut gated_open_result_rx,
                                    ) {
                                        Ok(()) => {
                                            publish_engine_telemetry(engine, &buffer_ratios);
                                            emit(AudioEvent::ExclusiveStateChanged {
                                                status: engine.exclusive_status(),
                                            });
                                        }
                                        Err(e) => emit(AudioEvent::error(e)),
                                    }
                                } else if is_usb_dac && engine.exclusive_requested && engine.exclusive_suspended {
                                    if let Some(path) = engine.current_info.as_ref().map(|i| i.path.clone()) {
                                        ensure_exclusive_format(
                                            engine,
                                            &path,
                                            &mut event_rx,
                                            &mut gated_open_result_rx,
                                            &emit,
                                        );
                                        publish_engine_telemetry(engine, &buffer_ratios);
                                    }
                                }
                            }
                            AudioCommand::SetOutputDevice(name) => {
                                tracing::info!("[AUDIO] SetOutputDevice command received: {:?}", name);
                                match engine.set_output_device(name, &mut event_rx, &mut gated_open_result_rx) {
                                    Ok(new_device_list) => {
                                        if let Ok(mut cached) = device_list_clone.lock() {
                                            *cached = new_device_list.clone();
                                        }
                                        tracing::info!(
                                            "[AUDIO] SetOutputDevice succeeded — current_generation={}, \
                                             gated_preload_generation={}, pending_fade_resume={}, \
                                             current_info_present={}",
                                            engine.current_generation, engine.gated_preload_generation,
                                            engine.pending_fade_resume.is_some(), engine.current_info.is_some(),
                                        );
                                        emit(AudioEvent::DeviceListChanged { devices: new_device_list });
                                    }
                                    Err(e) => {
                                        tracing::error!("[AUDIO] Device switch failed: {}", e);
                                        emit(AudioEvent::error(e));
                                    }
                                }
                            }
                            AudioCommand::SetCrossfadeSeconds(secs) => {
                                engine.set_crossfade_seconds(secs);
                                publish_engine_telemetry(engine, &buffer_ratios);
                            }
                            AudioCommand::SetCrossfadeCurve(curve) => {
                                engine.set_crossfade_curve(curve);
                                publish_engine_telemetry(engine, &buffer_ratios);
                            }
                            AudioCommand::TriggerCrossfade => {
                                engine.trigger_crossfade();
                                // same reasoning as the crossfade_tick arm above
                                // a manual trigger_manual() fire needs the same live-check-then-promote-
                                // then-emit step
                                poll_and_apply(engine, &emit, &mut buffer_ratios);
                            }
                        }
                    }

                    // results from the gated pipeline's play()/preload() dispatch
                    // there's no queue/seek_tx/repeat_one_tx bookkeeping to do
                    // beyond what's on GatedTrackHandle itself
                    // registering the source on gated_mixer, and scheduling it now (play) or leaving it UNSCHEDULED (preload), is the entire hand-off
                    recv(gated_open_result_rx) -> msg => {
                        let result = match msg {
                            Ok(r) => r,
                            Err(_) => {
                                gated_open_result_rx = crossbeam::channel::never();
                                continue;
                            }
                        };

                        let engine = match engine_opt.as_mut() {
                            Some(e) => e,
                            None => continue,
                        };

                        // mid-crossfade device switch resume (set_output_device's case B):
                        // checked before is_play/is_preload below because in_generation is
                        // also current_generation
                        // (so the incoming track's own decision.rs bookkeeping still works everywhere else)
                        // which would otherwise make the plain is_play arm hard schedule it via schedule_now
                        // instead of the fade-in ramp reconstructed here
                        if let Some(pfr) = engine.pending_fade_resume.as_ref() {
                            tracing::info!(
                                "[AUDIO] gated_open_result gen={} — pending_fade_resume out_gen={:?} in_gen={:?}",
                                result.generation, pfr.out_generation, pfr.in_generation
                            );
                        }
                        if let Some(pfr) = engine.pending_fade_resume.as_mut() {
                            let matched = if pfr.out_generation == Some(result.generation) {
                                Some(false)
                            } else if pfr.in_generation == Some(result.generation) {
                                Some(true)
                            } else {
                                None
                            };

                            if let Some(is_incoming) = matched {
                                let sample_rate = engine.device_sample_rate.get() as f64;
                                let fade_elapsed_frames =
                                    (pfr.fade_elapsed.as_secs_f64() * sample_rate) as u64;
                                let fade_total_frames =
                                    (pfr.fade_total.as_secs_f64() * sample_rate).max(1.0) as u64;

                                if is_incoming {
                                    pfr.in_generation = None;
                                } else {
                                    pfr.out_generation = None;
                                }
                                let resume_done = engine.pending_fade_resume.as_ref()
                                    .is_some_and(|p| p.out_generation.is_none() && p.in_generation.is_none());
                                if resume_done {
                                    engine.pending_fade_resume = None;
                                }

                                match result.result {
                                    Err(e) => {
                                        tracing::error!(
                                            "[AUDIO] gated open error (fade-resume {}): {}",
                                            if is_incoming { "incoming" } else { "outgoing" }, e
                                        );
                                        if is_incoming {
                                            emit(AudioEvent::error(e));
                                            engine.current_info = None;
                                        }
                                    }
                                    Ok((gated_source, handle)) => {
                                        engine.gated_mixer.add(gated_source);
                                        let now = engine.gated_clock.now();
                                        let start = now.saturating_sub(fade_elapsed_frames);

                                        tracing::info!(
                                            "[AUDIO] fade-resume {} Ok: path='{}' now={} fade_elapsed_frames={} \
                                             fade_total_frames={} computed_start={}",
                                            if is_incoming { "incoming" } else { "outgoing" },
                                            handle.path, now, fade_elapsed_frames, fade_total_frames, start,
                                        );

                                        if is_incoming {
                                            handle.schedule_fade_in_at(start, fade_total_frames);

                                            let duration = handle.duration;
                                            if let Some(ref mut info) = engine.current_info {
                                                info.duration = duration;
                                            }

                                            let slot = TrackSlot::new(handle, engine.device_sample_rate.get());
                                            if engine.repeat_one {
                                                let _ = slot.handle.repeat_one_tx.send(true);
                                            }
                                            if engine.pending_paused || engine.paused_flag.load(Ordering::Relaxed) {
                                                slot.handle.set_paused(true);
                                                if let Some(ref out_slot) = engine.fading_out {
                                                    out_slot.handle.set_paused(true);
                                                }
                                                engine.paused_flag.store(true, Ordering::Relaxed);
                                                if engine.paused_at.is_none() {
                                                    engine.paused_at = Some(engine.gated_clock.now());
                                                }
                                                if engine.pending_fade_resume.is_none() {
                                                    engine.pending_paused = false;
                                                }
                                            }
                                            engine.decision.load_current(slot);
                                            publish_engine_telemetry(engine, &buffer_ratios);
                                            tracing::info!(
                                                "[AUDIO] fade-resume incoming: decision.load_current done — \
                                                 decision.current().is_some()={}",
                                                engine.decision.current().is_some()
                                            );
                                        } else {
                                            handle.schedule_at(start);
                                            handle.schedule_fade_out(start, fade_total_frames);
                                            if engine.pending_paused || engine.paused_flag.load(Ordering::Relaxed) {
                                                handle.set_paused(true);
                                                engine.paused_flag.store(true, Ordering::Relaxed);
                                                if engine.paused_at.is_none() {
                                                    engine.paused_at = Some(engine.gated_clock.now());
                                                }
                                                if engine.pending_fade_resume.is_none() {
                                                    engine.pending_paused = false;
                                                }
                                            }
                                            engine.fading_out =
                                                Some(TrackSlot::new(handle, engine.device_sample_rate.get()));
                                        }

                                        tracing::info!(
                                            "[AUDIO] Device switch: {} crossfade track resumed (gen {})",
                                            if is_incoming { "incoming" } else { "outgoing" },
                                            result.generation
                                        );
                                    }
                                }
                                continue;
                            }
                        }

                        let is_play = result.generation == engine.current_generation;
                        let is_preload = result.generation == engine.gated_preload_generation
                            && result.generation != engine.current_generation;

                        if !is_play && !is_preload {
                            tracing::info!(
                                "[AUDIO] Discarding stale gated open result (gen {} — current {}, preload {}, \
                                 pending_fade_resume={})",
                                result.generation, engine.current_generation, engine.gated_preload_generation,
                                engine.pending_fade_resume.is_some(),
                            );
                            continue;
                        }

                        if is_preload {
                            engine.gated_preload_generation = 0;
                        }

                        match result.result {
                            Err(e) => {
                                if is_play {
                                    tracing::error!("[AUDIO] gated open error (gen {}): {}", result.generation, e);
                                    engine.current_info = None;
                                    engine.pending_track_advanced = false;
                                    emit(AudioEvent::error(e));
                                } else {
                                    // Preload failure must never abort or restart the currently playing track;
                                    // clearing gated_preload_generation above lets natural-end transition via PlainFinish.
                                    tracing::warn!(
                                        "[AUDIO] gated preload open failed cleanly (gen {}): {}",
                                        result.generation, e
                                    );
                                }
                            }
                            Ok((gated_source, handle)) => {
                                engine.gated_mixer.add(gated_source);
                                tracing::info!(
                                    "[AUDIO] gated_open_result gen={} Ok — is_play={} is_preload={} path='{}'",
                                    result.generation, is_play, is_preload, handle.path,
                                );

                                if is_play {
                                    // Preserve an initial offset populated by switch_output() when
                                    // reopening a parked stream after an idle pause (dispatch_gated_open
                                    // already seeked the decoder to that offset).
                                    let duration = handle.duration;
                                    let mut initial_pos_secs = engine
                                        .current_info
                                        .as_ref()
                                        .map(|i| i.offset.as_secs_f64())
                                        .unwrap_or(0.0);
                                    if let Some(dur) = duration {
                                        initial_pos_secs = initial_pos_secs.min(dur.as_secs_f64());
                                    }

                                    if initial_pos_secs > 0.0 {
                                        let seek_frames = (initial_pos_secs
                                            * engine.device_sample_rate.get() as f64)
                                            .round() as u64;
                                        let clock_now = engine.gated_clock.now();
                                        handle.schedule_at(clock_now.saturating_sub(seek_frames));
                                    } else {
                                        // nothing preceded this track through the gated pipeline yet
                                        // so a freshly opened current track just starts playing immediately
                                        // the same primitive schedule_now exists for
                                        handle.schedule_now(&engine.gated_clock);
                                    }

                                    if let Some(ref mut info) = engine.current_info {
                                        info.duration = duration;
                                    } else if engine.pending_track_advanced {
                                        engine.current_info = Some(TrackInfo {
                                            path: handle.path.clone(),
                                            duration,
                                            started: Instant::now(),
                                            offset: Duration::ZERO,
                                        });
                                    }

                                    if engine.pending_track_advanced {
                                        engine.pending_track_advanced = false;
                                        if let Some(ref info) = engine.current_info {
                                            emit(AudioEvent::TrackAdvanced {
                                                generation: engine.current_generation,
                                                new_path: info.path.clone(),
                                                duration: info.duration,
                                            });
                                        }
                                    }

                                    let slot = TrackSlot::new(handle, engine.device_sample_rate.get());
                                    if engine.repeat_one {
                                        let _ = slot.handle.repeat_one_tx.send(true);
                                    }

                                    let mut applied_pending_seek = false;
                                    if let Some(frac) = engine.pending_seek_fraction.take() {
                                        if frac.is_finite() {
                                            if let Some(dur) = duration {
                                                let target_secs = dur.as_secs_f64() * frac.clamp(0.0, 1.0);
                                                if target_secs.is_finite() && target_secs >= 0.0 {
                                                    let pos = std::time::Duration::from_secs_f64(target_secs);
                                                    initial_pos_secs = pos.as_secs_f64();
                                                    slot.handle.send_seek(pos);
                                                    let seek_frames = (initial_pos_secs
                                                        * engine.device_sample_rate.get() as f64)
                                                        .round() as u64;
                                                    let clock_now = engine.gated_clock.now();
                                                    slot.handle.schedule_at(clock_now.saturating_sub(seek_frames));
                                                    applied_pending_seek = true;
                                                }
                                            }
                                        }
                                    }

                                    // implement pending_paused
                                    // (set by set_output_device's device-switch snapshot restore,
                                    // or by the natural end deferred preload path below)
                                    // paused_flag is kept in sync too
                                    // since it's what set_output_device itself reads back as
                                    // was_paused on a subsequent switch
                                    let started_paused = engine.pending_paused;
                                    if engine.pending_paused {
                                        engine.pending_paused = false;
                                        slot.handle.set_paused(true);
                                        engine.paused_flag.store(true, Ordering::Relaxed);
                                        engine.paused_at = Some(engine.gated_clock.now());
                                    }

                                    if let Some(ref mut info) = engine.current_info {
                                        info.offset = Duration::from_secs_f64(initial_pos_secs);
                                        info.started = Instant::now();
                                    }

                                    engine.decision.load_current(slot);
                                    publish_engine_telemetry(engine, &buffer_ratios);

                                    if !started_paused || applied_pending_seek {
                                        emit(AudioEvent::StateChanged {
                                            position: initial_pos_secs,
                                        });
                                    }

                                    tracing::info!(
                                        "[AUDIO] Gated source ready and scheduled (gen {}), duration={:?}",
                                        result.generation, duration
                                    );
                                } else {
                                    // is_preload: registered on the mixer above, but left UNSCHEDULED 
                                    // (schedule_now not called)
                                    // silent until decision.trigger_manual()/tick() writes a real target frame into it
                                    // decision.next_slot is the state to check if something is preloaded
                                    let duration = handle.duration;
                                    let slot = TrackSlot::new(handle, engine.device_sample_rate.get());
                                    if engine.repeat_one {
                                        let _ = slot.handle.repeat_one_tx.send(true);
                                    }
                                    engine.decision.load_next(slot, result.generation);

                                    // defensive :
                                    // trigger_manual()/tick() both already bail when next.is_none()
                                    // so nothing can have fired without a next slot already present before this load_next call
                                    // included anyway for polling after every state changing DecisionThread call
                                    // not just the two that are currently known to matter
                                    // so a future change to that bail out logic doesn't reopen a missed emission gap here
                                    poll_and_apply(engine, &emit, &mut buffer_ratios);

                                    tracing::debug!(
                                        "[AUDIO] Gated preload ready and registered (gen {}), duration={:?}",
                                        result.generation, duration
                                    );
                                }
                            }
                        }
                    }

                    recv(event_rx) -> msg => {
                        match msg {
                            Ok(evt) => {
                                let engine = match engine_opt.as_mut() {
                                    Some(e) => e,
                                    None => { emit(evt); continue; }
                                };

                                match evt {
                                    AudioEvent::TrackFinished { generation } => {
                                        if generation != engine.current_generation {
                                            tracing::debug!(
                                                "[AUDIO] Discarding stale TrackFinished \
                                                 (gen {} != current {})",
                                                generation, engine.current_generation
                                            );
                                            continue;
                                        }

                                        match directive::decide_natural_end_action(
                                            engine.decision.next_slot().is_some(),
                                            engine.gated_preload_generation,
                                        ) {
                                            directive::NaturalEndAction::GaplessHandoff => {
                                                // gapless hand-off into the already decoded, preloaded next track
                                                // if a crossfade/skip had already fired for this transition
                                                // has_fired is already true and trigger_manualbelow is skipped
                                                // poll_and_apply just observes the already fired state
                                                if !engine.decision.has_fired() {
                                                    engine.decision.trigger_manual();
                                                }
                                                poll_and_apply(engine, &emit, &mut buffer_ratios);
                                            }
                                            directive::NaturalEndAction::DeferToInFlightPreload => {
                                                // a preload is in flight but hasn't finished decoding yet
                                                // nothing to gaplessly hand off to right now
                                                // adopt its generation as "current"
                                                // so the gated_open_result_rx arm's is_play branch recognizes the eventual result as this pending transition 
                                                // and defer the TrackAdvanced emission
                                                // until that result actually arrives
                                                tracing::debug!(
                                                    "[AUDIO] TrackFinished but preload worker still in flight \
                                                     (gen {}), waiting for result",
                                                    engine.gated_preload_generation
                                                );
                                                engine.current_generation = engine.gated_preload_generation;
                                                engine.gated_preload_generation = 0;
                                                engine.current_info = None;
                                                engine.pending_track_advanced = true;
                                            }
                                            directive::NaturalEndAction::PlainFinish => {
                                                engine.current_info = None;
                                                // queue ran dry: hand the DAC back on next tick
                                                engine.mark_idle();
                                                emit(AudioEvent::TrackFinished { generation });
                                            }
                                        }
                                    }

                                    AudioEvent::StateChanged { position } if position == 0.0 => {
                                        if let Some(ref mut info) = engine.current_info {
                                            info.offset = Duration::ZERO;
                                            info.started = Instant::now();
                                        }
                                        emit(AudioEvent::StateChanged { position });
                                    }

                                    AudioEvent::BufferProgress { generation, ratio } => {
                                        if generation == engine.current_generation
                                            || generation == engine.gated_preload_generation
                                        {
                                            buffer_ratios.insert(generation, ratio);
                                        }
                                        if generation != engine.current_generation {
                                            continue;
                                        }
                                        if let Ok(mut lock) = telemetry_clone.lock() {
                                            if lock.source_kind == "stream" {
                                                lock.buffer_ratio = Some(ratio);
                                            }
                                        }
                                        emit(AudioEvent::BufferProgress { generation, ratio });
                                    }

                                    AudioEvent::StreamNeedsRefresh { generation, position_secs, reason } => {
                                        if generation != engine.current_generation {
                                            continue;
                                        }
                                        if refresh_emitted_for_gen == Some(generation) {
                                            continue;
                                        }
                                        refresh_emitted_for_gen = Some(generation);
                                        emit(AudioEvent::StreamNeedsRefresh {
                                            generation,
                                            position_secs,
                                            reason,
                                        });
                                    }

                                    other => emit(other),
                                }
                            }
                            Err(_) => {
                                event_rx = crossbeam::channel::never();
                            }
                        }
                    }
                }
            }})); // closes: loop, AssertUnwindSafe closure, catch_unwind

            device_watch_stop.store(true, Ordering::Relaxed);

            match result {
                // rx disconnected (app shutting down) or an explicit break: exit for real.
                Ok(()) => break 'restart,
                Err(payload) => {
                    let msg = payload
                        .downcast_ref::<&str>()
                        .copied()
                        .or_else(|| payload.downcast_ref::<String>().map(|s| s.as_str()))
                        .unwrap_or("(non-string panic payload)");
                    tracing::error!("[AUDIO] Command thread panicked: {}", msg);

                    restarts += 1;
                    if restarts > MAX_RESTARTS {
                        tracing::error!(
                            "[AUDIO] Command thread panicked {} times, giving up",
                            restarts
                        );
                        if let Some(app_handle) = event_bridge::get_app_handle() {
                            if let Err(e) = app_handle.emit("audio://event", &AudioEvent::fatal_error(
                                format!(
                                    "Audio engine crashed repeatedly and could not recover: {}",
                                    msg
                                ),
                            )) {
                                tracing::warn!("[AUDIO] Failed to emit panic error event: {}", e);
                            }
                        }
                        break 'restart;
                    }

                    if let Some(app_handle) = event_bridge::get_app_handle() {
                        if let Err(e) = app_handle.emit("audio://event", &AudioEvent::error(
                            format!("Audio engine crashed, recovering: {}", msg),
                        )) {
                            tracing::warn!("[AUDIO] Failed to emit panic error event: {}", e);
                        }
                    }
                    // loop back around and rebuild engine_opt/event_rx from scratch
                }
            }
            } // restart loop
        });

        Self {
            command_tx: tx,
            device_list,
            telemetry,
        }
    }

    pub fn send(&self, cmd: AudioCommand) -> Result<(), String> {
        self.command_tx.send(cmd).map_err(|e| e.to_string())
    }
}
