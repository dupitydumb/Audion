// =============================================================================
// player.rs => the single owner of "what track is current / what's next"
//
// does not own audio timing or mixing
// (engine.rs's job, see AudioEngine::maybe_auto_crossfade for the native crossfade trigger)
// does not own HTML5 playback mechanics
// (stays entirely in player.ts / html5-audio.ts, since only the frontend can actually touch an <audio> element)
//
// it own: the queue/repeat/shuffle arithmetic that decides which track comes next,
// and a generation counter that guards every "advance" decision against being stomped by a stale, late-arriving report from a transition the user has already skipped past
// player.ts is a thin translator on the other side of this:
// it sends PlayerCommand, it applies whatever PlayerDirective comes back to the existing stores, and it still emits the exact same pluginEvents / store updates
// =============================================================================

use std::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;
use crossbeam::channel::{unbounded, Receiver, Sender};
use serde::{Deserialize, Serialize};
use tauri::{State, Emitter};

use super::event_bridge;
use super::mod_types::AudioEvent;
use super::worker::{AudioCommand, PlaybackStateSync};

// =============================================================================
// Wire types
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackPhase {
    Idle,
    Loading,
    Buffering,
    Playing,
    Paused,
    Recovering,
    Error,
}

impl PlaybackPhase {
    pub fn to_u8(self) -> u8 {
        match self {
            Self::Idle => 0,
            Self::Loading => 1,
            Self::Buffering => 2,
            Self::Playing => 3,
            Self::Paused => 4,
            Self::Recovering => 5,
            Self::Error => 6,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Loading,
            2 => Self::Buffering,
            3 => Self::Playing,
            4 => Self::Paused,
            5 => Self::Recovering,
            6 => Self::Error,
            _ => Self::Idle,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackRef {
    pub id: i64,
    pub path: String,
    /// tag/metadata duration in seconds, if known
    /// last-resort fallback
    /// (e.g. before a track has actually started decoding)
    /// never used for crossfade timing
    pub duration_secs: Option<f64>,
    pub is_streaming: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    Off,
    All,
    One,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AdvanceReason {
    /// user explicitly pressed next/previous, or picked a track directly
    UserNext,
    UserPrevious,
    /// native engine auto-crossfaded into the preloaded next track
    NativeAutoAdvance,
    /// native engine reported the track ended with nothing crossfaded
    /// (gapless hand-off or a plain hard stop e.g. crossfade is off, or the preload never became ready in time)
    NativeNaturalEnd,
    /// user picked a specific track directly
    UserDirectSelect,
    /// player.ts reports the HTML5 <audio> element completed its own crossfade transition
    Html5AutoAdvance,
    /// player.ts reports the HTML5 <audio> element's 'ended' event fired with no crossfade
    Html5NaturalEnd,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "data")]
pub enum PlayerDirective {
    Advance {
        generation: u64,
        session_id: u64,
        phase: PlaybackPhase,
        reason: AdvanceReason,
        track: TrackRef,
        queue_index: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        shuffled_index: Option<usize>,
    },
    /// nothing left to advance to (end of queue, repeat off)
    /// player.ts decides what to do with this
    /// (stop, or hand off to autoplay-from-library, which needs DB access player.rs doesn't have)
    QueueExhausted {
        generation: u64,
        session_id: u64,
        phase: PlaybackPhase,
    },
    /// Authoritative lifecycle phase transition emitted by the playback FSM.
    PhaseChanged {
        session_id: u64,
        phase: PlaybackPhase,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", content = "data")]
pub enum PlayerCommand {
    /// called whenever the queue array, index, repeat mode, or shuffle order changes in JS
    /// reorders, add/remove, toggling shuffle/repeat, or the user picking a track directly
    /// this is the read-only mirror: JS still owns the actual array
    SyncQueue {
        tracks: Vec<TrackRef>,
        index: usize,
        repeat: RepeatMode,
        shuffle: bool,
        shuffled_indices: Vec<usize>,
        shuffled_index: usize,
    },
    /// user-initiated skip
    /// player.ts owns the "restart current track vs go back" position check for Previous
    /// by the time this arrives, that decision has already been made and this really does mean "move the queue index"
    Advance { direction: AdvanceDirection },
    /// directly sends AudioCommand::Play for the resolved track =>
    /// used only by the android_auto jni cold start path
    ColdAdvance { direction: AdvanceDirection },
    /// user picked a specific track directly
    /// this just tells player.rs which queue slot is now current so future engine events resolve against the right generation/track
    SetCurrent { index: usize },
    /// in memory only, current session => this is the fallback for when js isn't there to ask
    SetRepeatMode(RepeatMode),
    SetShuffleMode(bool),
    /// JS provides shuffle order (for sync when shuffle is enabled)
    SetShuffleIndices { indices: Vec<usize>, current_index: usize },
    /// player.ts reports that native playback of track_id has actually started
    /// (after nativeAudioPlay resolved) for the given directive generation,
    /// so player.rs can correlate future engine events with the right track
    NativeStarted { generation: u64, track_id: i64 },
    /// native engine auto-advanced (crossfade completed) or the track finished naturally
    NativeAdvanced,
    NativeFinished,
    /// HTML5 side equivalents, reported by player.ts since only it can observe them
    Html5CrossfadeCommitted,
    Html5Ended,
    /// Stop playback and transition FSM to Idle with a fresh session_id
    Stop,
    /// Guarded event injection for FSM tests / explicit session-scoped transitions
    SessionEvent {
        session_id: u64,
        phase: PlaybackPhase,
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AdvanceDirection {
    Next,
    Previous,
}

// =============================================================================
// Internal state => lives entirely on the player actor thread
// =============================================================================

pub(crate) struct PlayerState {
    pub tracks: Vec<TrackRef>,
    pub index: usize,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub shuffled_indices: Vec<usize>,
    pub shuffled_index: usize,
    pub generation: u64,
    /// Monotonic playback session identifier incremented on every Play / Advance / Stop.
    pub session_id: u64,
    pub phase: PlaybackPhase,
    /// Native engine generation last correlated with the active session.
    pub active_engine_generation: Option<u64>,
    /// Track id that generation 'generation' refers to, once player.ts has acked it started
    /// only for debug logging
    /// the real staleness guard is the generation/session_id counter itself
    pub current_track_id: Option<i64>,
}

impl PlayerState {
    pub(crate) fn new() -> Self {
        Self {
            tracks: Vec::new(),
            index: 0,
            repeat: RepeatMode::Off,
            shuffle: false,
            shuffled_indices: Vec::new(),
            shuffled_index: 0,
            generation: 0,
            session_id: 0,
            phase: PlaybackPhase::Idle,
            active_engine_generation: None,
            current_track_id: None,
        }
    }

    pub(crate) fn bump_session(&mut self, phase: PlaybackPhase) -> u64 {
        self.session_id += 1;
        self.generation = self.session_id;
        self.phase = phase;
        self.active_engine_generation = None;
        self.session_id
    }

    /// Rejects any incoming event whose `event_session_id` does not match the active `session_id`.
    pub(crate) fn apply_session_event(
        &mut self,
        event_session_id: u64,
        evt: &AudioEvent,
    ) -> Option<PlayerDirective> {
        if event_session_id != self.session_id {
            tracing::debug!(
                "[PLAYER] Dropping stale event for session {} (current {})",
                event_session_id,
                self.session_id
            );
            return None;
        }
        match evt {
            AudioEvent::TrackFinished { .. } => {
                match self.advance(true) {
                    Some((idx, track)) => {
                        let sid = self.bump_session(PlaybackPhase::Loading);
                        self.current_track_id = Some(track.id);
                        Some(PlayerDirective::Advance {
                            generation: self.generation,
                            session_id: sid,
                            phase: self.phase,
                            reason: AdvanceReason::NativeNaturalEnd,
                            track,
                            queue_index: idx,
                            shuffled_index: if self.shuffle { Some(self.shuffled_index) } else { None },
                        })
                    }
                    None => {
                        let sid = self.bump_session(PlaybackPhase::Idle);
                        self.current_track_id = None;
                        Some(PlayerDirective::QueueExhausted {
                            generation: self.generation,
                            session_id: sid,
                            phase: self.phase,
                        })
                    }
                }
            }
            AudioEvent::Buffering { buffering, .. } => {
                self.phase = if *buffering {
                    PlaybackPhase::Buffering
                } else {
                    PlaybackPhase::Playing
                };
                Some(PlayerDirective::PhaseChanged {
                    session_id: self.session_id,
                    phase: self.phase,
                    reason: None,
                })
            }
            AudioEvent::StreamNeedsRefresh { reason, .. } => {
                self.phase = PlaybackPhase::Recovering;
                Some(PlayerDirective::PhaseChanged {
                    session_id: self.session_id,
                    phase: self.phase,
                    reason: Some(reason.clone()),
                })
            }
            AudioEvent::Error { message, .. } => {
                self.phase = PlaybackPhase::Error;
                Some(PlayerDirective::PhaseChanged {
                    session_id: self.session_id,
                    phase: self.phase,
                    reason: Some(message.clone()),
                })
            }
            _ => None,
        }
    }

    /// self contained prng
    fn xorshift_next(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    /// fisher yates shuffle of every track index,
    /// then repoints shuffled_index at wherever the currently playing track landed =>
    /// continues playing what's already playing, shuffle order only applies going forward
    /// used when shuffle is turned on with no client supplied order to mirror
    /// (the android_auto jni cold-start path has no persisted shuffle order to sync)
    fn regenerate_shuffle(&mut self) {
        let mut indices: Vec<usize> = (0..self.tracks.len()).collect();
        let mut seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E3779B97F4A7C15)
            | 1; // xorshift needs a non-zero seed

        for i in (1..indices.len()).rev() {
            let j = (Self::xorshift_next(&mut seed) as usize) % (i + 1);
            indices.swap(i, j);
        }

        self.shuffled_indices = indices;
        self.shuffled_index = self
            .shuffled_indices
            .iter()
            .position(|&i| i == self.index)
            .unwrap_or(0);
    }

    fn compute_next_index(&self, forward: bool) -> Option<usize> {
        if self.tracks.is_empty() {
            return None;
        }

        if self.shuffle {
            if self.shuffled_indices.is_empty() {
                return None;
            }
            let len = self.shuffled_indices.len() as i64;
            let mut pos = self.shuffled_index as i64 + if forward { 1 } else { -1 };
            if pos >= len {
                if self.repeat == RepeatMode::All {
                    pos = 0;
                } else {
                    return None;
                }
            } else if pos < 0 {
                if self.repeat == RepeatMode::All {
                    pos = len - 1;
                } else {
                    return None;
                }
            }
            self.shuffled_indices.get(pos as usize).copied()
        } else {
            let len = self.tracks.len() as i64;
            let mut idx = self.index as i64 + if forward { 1 } else { -1 };
            if idx >= len {
                if self.repeat == RepeatMode::All {
                    idx = 0;
                } else {
                    return None;
                }
            } else if idx < 0 {
                if self.repeat == RepeatMode::All {
                    idx = len - 1;
                } else {
                    return None;
                }
            }
            Some(idx as usize)
        }
    }

    fn advance(&mut self, forward: bool) -> Option<(usize, TrackRef)> {
        let next_idx = self.compute_next_index(forward)?;
        let track = self.tracks.get(next_idx)?.clone();

        if self.shuffle {
            let shuf_pos = self.shuffled_index as i64 + if forward { 1 } else { -1 };
            let len = self.shuffled_indices.len() as i64;
            self.shuffled_index = if shuf_pos >= len {
                0
            } else if shuf_pos < 0 {
                (len - 1).max(0) as usize
            } else {
                shuf_pos as usize
            };
        }
        self.index = next_idx;

        Some((next_idx, track))
    }
}

// =============================================================================
// Public handle => what lib.rs / Tauri commands talk to
// =============================================================================

#[derive(Clone)]
pub struct PlayerStateSync {
    command_tx: Sender<PlayerCommand>,
    session_id: Arc<AtomicU64>,
    phase: Arc<AtomicU8>,
    index: Arc<AtomicUsize>,
}

impl PlayerStateSync {
    pub fn send(&self, cmd: PlayerCommand) -> Result<(), String> {
        self.command_tx.send(cmd).map_err(|e| e.to_string())
    }

    pub fn session_id(&self) -> u64 {
        self.session_id.load(Ordering::Acquire)
    }

    pub fn phase(&self) -> PlaybackPhase {
        PlaybackPhase::from_u8(self.phase.load(Ordering::Acquire))
    }

    pub fn current_index(&self) -> usize {
        self.index.load(Ordering::Acquire)
    }

    /// spawns the actor thread
    /// engine_events is the fan-out receiver fed by PlaybackStateSync's worker thread
    /// (see worker.rs's 'emit' closure)
    /// every AudioEvent the native engine produces also lands here,
    /// so this actor can react to TrackAdvanced/TrackFinished without touching engine internals directly
    ///
    /// takes the PlaybackStateSync handle directly
    /// no longer needs an AppHandle to reach the other actor, 
    /// only to emit UI events (see event_bridge),
    /// so android_auto's jni bridge can cold start both actors together with no AppHandle
    pub fn new(engine_events: Receiver<AudioEvent>, playback: PlaybackStateSync) -> Self {
        let (command_tx, command_rx) = unbounded::<PlayerCommand>();
        let session_id_atomic = Arc::new(AtomicU64::new(0));
        let phase_atomic = Arc::new(AtomicU8::new(PlaybackPhase::Idle.to_u8()));
        let index_atomic = Arc::new(AtomicUsize::new(0));

        let sid_bg = Arc::clone(&session_id_atomic);
        let phase_bg = Arc::clone(&phase_atomic);
        let idx_bg = Arc::clone(&index_atomic);

        std::thread::spawn(move || {
            let mut state = PlayerState::new();

            let publish_fsm = |state: &PlayerState| {
                sid_bg.store(state.session_id, Ordering::Release);
                phase_bg.store(state.phase.to_u8(), Ordering::Release);
                idx_bg.store(state.index, Ordering::Release);
            };

            let emit_directive = |directive: &PlayerDirective| {
                // no handle yet (android cold start, webview not up) => 
                // skip the UI notification
                let Some(app_handle) = event_bridge::get_app_handle() else { return };
                if let Err(e) = app_handle.emit("player://event", directive) {
                    tracing::warn!("[PLAYER] Failed to emit directive: {}", e);
                }
            };

            let do_advance = |state: &mut PlayerState, forward: bool, reason: AdvanceReason, also_play_natively: bool| {
                match state.advance(forward) {
                    Some((idx, track)) => {
                        let next_phase = match reason {
                            AdvanceReason::NativeAutoAdvance | AdvanceReason::Html5AutoAdvance => {
                                PlaybackPhase::Playing
                            }
                            _ => PlaybackPhase::Loading,
                        };
                        let sid = state.bump_session(next_phase);
                        state.current_track_id = Some(track.id);
                        publish_fsm(state);
                        if also_play_natively
                            && (!track.is_streaming || event_bridge::get_app_handle().is_none())
                        {
                            if let Err(e) = playback
                                .send(AudioCommand::Play(track.path.clone(), None))
                            {
                                tracing::error!("[PLAYER] cold advance: failed to send AudioCommand::Play: {e}");
                            } else {
                                // native auto advance (queue moved on its own,no js around to update the notification) =>
                                // push the new track's metadata to MediaNotificationService / iOS NowPlaying
                                #[cfg(target_os = "android")]
                                crate::android_auto::jni_bridge::notify_track_changed_by_id(track.id, true);
                                #[cfg(target_os = "ios")]
                                crate::integrations::ios_audio::notify_track_changed_by_id(track.id, true);
                            }
                        } else if matches!(reason, AdvanceReason::NativeAutoAdvance) {
                            #[cfg(target_os = "ios")]
                            crate::integrations::ios_audio::notify_track_changed_by_id(track.id, true);
                        } else if matches!(reason, AdvanceReason::NativeNaturalEnd) && track.is_streaming {
                            // Native engine stopped at end of track and is handing off to JS to resolve/start
                            // the next streaming track (possibly via AVPlayer): keep app awake during handoff.
                            #[cfg(target_os = "ios")]
                            crate::integrations::ios_audio::begin_bg_task();
                        }
                        emit_directive(&PlayerDirective::Advance {
                            generation: state.generation,
                            session_id: sid,
                            phase: state.phase,
                            reason,
                            track,
                            queue_index: idx,
                            shuffled_index: if state.shuffle { Some(state.shuffled_index) } else { None },
                        });
                    }
                    None => {
                        let sid = state.bump_session(PlaybackPhase::Idle);
                        state.current_track_id = None;
                        publish_fsm(state);
                        emit_directive(&PlayerDirective::QueueExhausted {
                            generation: state.generation,
                            session_id: sid,
                            phase: state.phase,
                        });
                    }
                }
            };

            loop {
                crossbeam::select! {
                    recv(command_rx) -> msg => {
                        let cmd = match msg {
                            Ok(c) => c,
                            Err(_) => break, // sender dropped, app shutting down
                        };

                        match cmd {
                            PlayerCommand::SyncQueue { tracks, index, repeat, shuffle, shuffled_indices, shuffled_index } => {
                                state.tracks = tracks;
                                state.index = index.min(state.tracks.len().saturating_sub(1));
                                state.repeat = repeat;
                                state.shuffle = shuffle;
                                if state.shuffle && !state.tracks.is_empty() && shuffled_indices.len() != state.tracks.len() {
                                    state.regenerate_shuffle();
                                } else {
                                    state.shuffled_indices = shuffled_indices;
                                    state.shuffled_index = shuffled_index.min(state.shuffled_indices.len().saturating_sub(1));
                                }
                            }

                            PlayerCommand::Advance { direction } => {
                                let (forward, reason) = match direction {
                                    AdvanceDirection::Next => (true, AdvanceReason::UserNext),
                                    AdvanceDirection::Previous => (false, AdvanceReason::UserPrevious),
                                };
                                do_advance(&mut state, forward, reason, false);
                            }

                            PlayerCommand::ColdAdvance { direction } => {
                                let (forward, reason) = match direction {
                                    AdvanceDirection::Next => (true, AdvanceReason::UserNext),
                                    AdvanceDirection::Previous => (false, AdvanceReason::UserPrevious),
                                };
                                do_advance(&mut state, forward, reason, true);
                            }

                            PlayerCommand::SetRepeatMode(mode) => {
                                state.repeat = mode;
                            }

                            PlayerCommand::SetShuffleMode(enabled) => {
                                state.shuffle = enabled;
                                if enabled {
                                    state.regenerate_shuffle();
                                }
                            }

                            PlayerCommand::SetShuffleIndices { indices, current_index } => {
                                if state.shuffle && !indices.is_empty() {
                                    state.shuffled_indices = indices;
                                    state.shuffled_index = current_index.min(state.shuffled_indices.len().saturating_sub(1));
                                }
                            }

                            PlayerCommand::SetCurrent { index } => {
                                if let Some(track) = state.tracks.get(index).cloned() {
                                    state.index = index;
                                    if state.shuffle {
                                        if let Some(pos) = state.shuffled_indices.iter().position(|&i| i == index) {
                                            state.shuffled_index = pos;
                                        }
                                    }
                                    let sid = state.bump_session(PlaybackPhase::Loading);
                                    state.current_track_id = Some(track.id);
                                    publish_fsm(&state);
                                    emit_directive(&PlayerDirective::Advance {
                                        generation: state.generation,
                                        session_id: sid,
                                        phase: state.phase,
                                        reason: AdvanceReason::UserDirectSelect,
                                        track,
                                        queue_index: index,
                                        shuffled_index: if state.shuffle { Some(state.shuffled_index) } else { None },
                                    });
                                }
                            }

                            PlayerCommand::Stop => {
                                let sid = state.bump_session(PlaybackPhase::Idle);
                                state.current_track_id = None;
                                publish_fsm(&state);
                                emit_directive(&PlayerDirective::PhaseChanged {
                                    session_id: sid,
                                    phase: PlaybackPhase::Idle,
                                    reason: None,
                                });
                            }

                            PlayerCommand::SessionEvent { session_id, phase, reason } => {
                                if session_id != state.session_id {
                                    continue;
                                }
                                state.phase = phase;
                                publish_fsm(&state);
                                emit_directive(&PlayerDirective::PhaseChanged {
                                    session_id,
                                    phase,
                                    reason,
                                });
                            }

                            PlayerCommand::NativeStarted { generation, track_id } => {
                                if generation != state.generation {
                                    tracing::debug!(
                                        "[PLAYER] Discarding stale NativeStarted (gen {} != current {})",
                                        generation, state.generation
                                    );
                                    continue;
                                }
                                state.current_track_id = Some(track_id);
                                state.phase = PlaybackPhase::Playing;
                                publish_fsm(&state);
                                emit_directive(&PlayerDirective::PhaseChanged {
                                    session_id: state.session_id,
                                    phase: PlaybackPhase::Playing,
                                    reason: None,
                                });
                            }

                            PlayerCommand::NativeAdvanced => {
                                do_advance(&mut state, true, AdvanceReason::NativeAutoAdvance, false);
                            }

                            PlayerCommand::NativeFinished => {
                                // engine already loops repeat-one internally (see set_repeat_one)
                                // a natural-end report should only reach us here for repeat-off/repeat-all "advance forward" is the correct response
                                // repeat-one looping back to the same track is handled entirely inside the engine and never surfaces a TrackFinished at all
                                do_advance(&mut state, true, AdvanceReason::NativeNaturalEnd, false);
                            }

                            PlayerCommand::Html5CrossfadeCommitted => {
                                do_advance(&mut state, true, AdvanceReason::Html5AutoAdvance, false);
                            }

                            PlayerCommand::Html5Ended => {
                                do_advance(&mut state, true, AdvanceReason::Html5NaturalEnd, false);
                            }
                        }
                    }

                    recv(engine_events) -> msg => {
                        let evt = match msg {
                            Ok(e) => e,
                            Err(_) => continue, // audio thread not up yet / restarting
                        };
                        // only the two "a track transition definitely happened" events matter
                        // everything else (StateChanged, Error, DeviceListChanged) is still forwarded to the frontend via audio://event by the worker thread itself
                        // player.rs doesn't need to see those to make advance decisions, so it doesn't re-emit them
                        match evt {
                            AudioEvent::TrackAdvanced { generation, .. } => {
                                if let Some(active_gen) = state.active_engine_generation {
                                    if generation < active_gen {
                                        continue;
                                    }
                                }
                                state.active_engine_generation = Some(generation);
                                do_advance(&mut state, true, AdvanceReason::NativeAutoAdvance, false);
                            }
                            AudioEvent::TrackFinished { generation } => {
                                if let Some(active_gen) = state.active_engine_generation {
                                    if generation < active_gen {
                                        continue;
                                    }
                                }
                                state.active_engine_generation = Some(generation);
                                do_advance(&mut state, true, AdvanceReason::NativeNaturalEnd, true);
                            }
                            AudioEvent::Buffering { generation, buffering } => {
                                if let Some(active_gen) = state.active_engine_generation {
                                    if generation < active_gen {
                                        continue;
                                    }
                                }
                                state.active_engine_generation = Some(generation);
                                state.phase = if buffering {
                                    PlaybackPhase::Buffering
                                } else {
                                    PlaybackPhase::Playing
                                };
                                publish_fsm(&state);
                                emit_directive(&PlayerDirective::PhaseChanged {
                                    session_id: state.session_id,
                                    phase: state.phase,
                                    reason: None,
                                });
                            }
                            AudioEvent::StreamNeedsRefresh { generation, reason, .. } => {
                                if let Some(active_gen) = state.active_engine_generation {
                                    if generation < active_gen {
                                        continue;
                                    }
                                }
                                state.active_engine_generation = Some(generation);
                                state.phase = PlaybackPhase::Recovering;
                                publish_fsm(&state);
                                emit_directive(&PlayerDirective::PhaseChanged {
                                    session_id: state.session_id,
                                    phase: PlaybackPhase::Recovering,
                                    reason: Some(reason),
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
        });

        Self {
            command_tx,
            session_id: session_id_atomic,
            phase: phase_atomic,
            index: index_atomic,
        }
    }
}

// =============================================================================
// Tauri commands
// =============================================================================

#[tauri::command]
pub fn player_sync_queue(
    tracks: Vec<TrackRef>,
    index: usize,
    repeat: RepeatMode,
    shuffle: bool,
    shuffled_indices: Vec<usize>,
    shuffled_index: usize,
    state: State<'_, PlayerStateSync>,
) -> Result<(), String> {
    state.send(PlayerCommand::SyncQueue { tracks, index, repeat, shuffle, shuffled_indices, shuffled_index })
}

#[tauri::command]
pub fn player_advance(direction: AdvanceDirection, state: State<'_, PlayerStateSync>) -> Result<(), String> {
    state.send(PlayerCommand::Advance { direction })
}

#[tauri::command]
pub fn player_set_current(index: usize, state: State<'_, PlayerStateSync>) -> Result<(), String> {
    state.send(PlayerCommand::SetCurrent { index })
}

#[tauri::command]
pub fn player_native_started(generation: u64, track_id: i64, state: State<'_, PlayerStateSync>) -> Result<(), String> {
    state.send(PlayerCommand::NativeStarted { generation, track_id })
}

#[tauri::command]
pub fn player_html5_crossfade_committed(state: State<'_, PlayerStateSync>) -> Result<(), String> {
    state.send(PlayerCommand::Html5CrossfadeCommitted)
}

#[tauri::command]
pub fn player_html5_ended(state: State<'_, PlayerStateSync>) -> Result<(), String> {
    state.send(PlayerCommand::Html5Ended)
}

#[tauri::command]
pub fn player_set_repeat_mode(mode: RepeatMode, state: State<'_, PlayerStateSync>) -> Result<(), String> {
    state.send(PlayerCommand::SetRepeatMode(mode))
}

#[tauri::command]
pub fn player_set_shuffle_mode(enabled: bool, state: State<'_, PlayerStateSync>) -> Result<(), String> {
    state.send(PlayerCommand::SetShuffleMode(enabled))
}

#[tauri::command]
pub fn player_set_shuffle_indices(indices: Vec<usize>, current_index: usize, state: State<'_, PlayerStateSync>) -> Result<(), String> {
    state.send(PlayerCommand::SetShuffleIndices { indices, current_index })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tracks(n: usize) -> Vec<TrackRef> {
        (0..n)
            .map(|i| TrackRef {
                id: (i + 1) as i64,
                path: format!("/music/track_{}.flac", i + 1),
                duration_secs: Some(180.0),
                is_streaming: false,
            })
            .collect()
    }

    #[test]
    fn advance_next_and_prev_respects_repeat_modes() {
        let mut s = PlayerState::new();
        s.tracks = sample_tracks(3);
        s.index = 0;
        s.repeat = RepeatMode::Off;

        // Backward at start with RepeatMode::Off returns None
        assert!(s.advance(false).is_none());

        // Forward to end
        assert_eq!(s.advance(true).unwrap().0, 1);
        assert_eq!(s.advance(true).unwrap().0, 2);
        assert!(s.advance(true).is_none());

        // RepeatMode::All wraps both ways
        s.repeat = RepeatMode::All;
        assert_eq!(s.advance(true).unwrap().0, 0);
        assert_eq!(s.advance(false).unwrap().0, 2);
    }

    #[test]
    fn advance_shuffle_follows_shuffled_indices_and_wraps() {
        let mut s = PlayerState::new();
        s.tracks = sample_tracks(3);
        s.shuffle = true;
        s.shuffled_indices = vec![2, 0, 1];
        s.shuffled_index = 0;
        s.index = 2;
        s.repeat = RepeatMode::All;

        assert_eq!(s.advance(true).unwrap().0, 0);
        assert_eq!(s.shuffled_index, 1);
        assert_eq!(s.advance(true).unwrap().0, 1);
        assert_eq!(s.shuffled_index, 2);
        assert_eq!(s.advance(true).unwrap().0, 2);
        assert_eq!(s.shuffled_index, 0);
        assert_eq!(s.advance(false).unwrap().0, 1);
        assert_eq!(s.shuffled_index, 2);
    }

    #[test]
    fn reshuffle_keeps_current_track_index_aligned() {
        let mut s = PlayerState::new();
        s.tracks = sample_tracks(5);
        s.index = 3;
        s.regenerate_shuffle();

        assert_eq!(s.shuffled_indices.len(), 5);
        assert_eq!(s.shuffled_indices[s.shuffled_index], 3);
    }
}