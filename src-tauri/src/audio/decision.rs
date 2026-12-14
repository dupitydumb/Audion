//! owns every reason a GatedTrackHandle's target frame ever changes
//! split three ways in engine.rs: maybe_auto_crossfade's 100ms tick flips cf_active,
//! trigger_crossfade handles the manual/deferred preload path,
//! set_crossfade_seconds stashes a number the tick re-reads
//! here all three collapse into one primitive
//! => writing an absolute target frame into a GatedTrackHandle
//!
//! 1) automatic crossfade => tick computes frames of current track left,
//!    once within the crossfade window, calls the same fire_next_now a manual skip would
//! 2) manual skip / instant next => calls fire_next_now directly, ignoring position
//!    just a different caller of the same function
//! 3) live crossfade_seconds edits => stored in a shared AtomicU32, next tick() reads it
//!
//! player.rs's directive layer is fed from promote_next_to_current, not trigger_crossfade

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, AtomicBool, Ordering};
use std::sync::Arc;

use super::dual_track::GatedTrackHandle;
use super::gated::{SharedClock, UNSCHEDULED};
use super::mod_types::AudioTelemetry;

/// a loaded track plus everything the decision thread needs to reason about its timing
pub struct TrackSlot {
    pub handle: GatedTrackHandle,
    /// real decoded duration in frames (not tag metadata)
    /// computed once at load time from handle.duration (sourced from SymphoniaSource's decode)
    /// same as what engine.rs's TrackInfo.duration relies on
    pub duration_frames: Option<u64>,
}

impl TrackSlot {
    pub fn new(handle: GatedTrackHandle, sample_rate: u32) -> Self {
        let duration_frames = handle
            .duration
            .map(|d| (d.as_secs_f64() * sample_rate as f64) as u64);
        Self { handle, duration_frames }
    }

    /// frames into this track's own playback
    /// 'none' if it hasn't started yet
    /// (still UNSCHEDULED, or target frame still in the future relative to clock_now)
    fn position_frames(&self, clock_now: u64) -> Option<u64> {
        let start = self.handle.target_frame.load(Ordering::Acquire);
        if start == UNSCHEDULED || start > clock_now {
            None
        } else {
            Some(clock_now - start)
        }
    }
}

pub struct DecisionThread {
    clock: Arc<SharedClock>,
    sample_rate: u32,
    /// shared so a live settings ui (or a tauri command handler) can write this directly
    /// without needing a &mut DecisionThread
    /// picked up on the very next tick()
    crossfade_seconds: Arc<AtomicU32>,
    /// crossfade curve type (0=Linear, 1=Log, 2=SCurve)
    crossfade_curve: Arc<AtomicU8>,
    current: Option<TrackSlot>,
    next: Option<TrackSlot>,
    /// mirrors engine.rs's crossfade_triggered => fires once per "current" track
    /// so a slow tick, clock rounding, or a tick() right after trigger_manual can't double-fire
    triggered: bool,
    /// set by fire_next_now, cleared by load_current => guards against double-fire if tick() races trigger_manual
    crossfade_triggered: AtomicBool,
    /// tracks the preload generation we promoted to 'current', so tick() can skip stale preloads
    preload_generation: AtomicU64,
    /// set by fire_next_now => tick() promotes on the NEXT tick (not immediately), letting the gated pipeline
    /// run one more callback with both sources live before current is replaced
    pending_promotion: AtomicBool,
}

impl DecisionThread {
    pub fn new(clock: Arc<SharedClock>, sample_rate: u32, crossfade_seconds: u32) -> Self {
        Self {
            clock,
            sample_rate,
            crossfade_seconds: Arc::new(AtomicU32::new(crossfade_seconds)),
            crossfade_curve: Arc::new(AtomicU8::new(0)), // 0 = Linear
            current: None,
            next: None,
            triggered: false,
            crossfade_triggered: AtomicBool::new(false),
            preload_generation: AtomicU64::new(0),
            pending_promotion: AtomicBool::new(false),
        }
    }

    /// shared handle for live settings changes
    /// writes straight to this atomic, no roundtrip through the decision thread's owner
    pub fn crossfade_seconds_handle(&self) -> Arc<AtomicU32> {
        Arc::clone(&self.crossfade_seconds)
    }

    pub fn set_crossfade_seconds(&self, secs: u32) {
        self.crossfade_seconds.store(secs, Ordering::Release);
    }

    pub fn crossfade_curve_handle(&self) -> Arc<AtomicU8> {
        Arc::clone(&self.crossfade_curve)
    }

    pub fn set_crossfade_curve(&self, curve: &str) {
        let val = match curve.to_lowercase().as_str() {
            "linear" => 0,
            "log" => 1,
            "s-curve" | "scurve" => 2,
            _ => 0,
        };
        self.crossfade_curve.store(val, Ordering::Release);
    }

    pub fn current_telemetry(&self) -> Option<AudioTelemetry> {
        self.current.as_ref().map(|s| s.handle.telemetry.clone())
    }

    /// replaces the currently playing slot
    /// resets the fire-once guard
    /// new current track => the "next" transition out of it needs to be able to fire too
    pub fn load_current(&mut self, slot: TrackSlot) {
        self.current = Some(slot);
        self.triggered = false;
        self.crossfade_triggered.store(false, Ordering::Release);
        self.pending_promotion.store(false, Ordering::Release);
    }

    /// loads the preloaded 'next' track into the decision thread
    /// called by engine.rs after a successful preload
    pub fn load_next(&mut self, slot: TrackSlot, generation: u64) {
        self.next = Some(slot);
        self.preload_generation.store(generation, Ordering::Release);
    }

    /// access the next slot for inspection (e.g., device switch mid-crossfade)
    pub fn next_slot(&self) -> Option<&TrackSlot> {
        self.next.as_ref()
    }

    /// returns true if a crossfade/skip has already fired for the current track
    pub fn has_fired(&self) -> bool {
        self.crossfade_triggered.load(Ordering::Acquire)
    }

    /// returns true if there's a live preloaded next track
    pub fn next_is_live(&self) -> bool {
        self.next.is_some()
    }

    /// promotes 'next' to 'current' and clears 'next'
    /// called by directive.rs after detecting TrackAdvanced
    /// returns the outgoing slot that was replaced
    pub fn promote_next_to_current(&mut self) -> Option<TrackSlot> {
        if let Some(next_slot) = self.next.take() {
            let outgoing = self.current.replace(next_slot);
            self.triggered = false;
            self.crossfade_triggered.store(false, Ordering::Release);
            self.pending_promotion.store(false, Ordering::Release);
            outgoing
        } else {
            None
        }
    }

    /// manual "skip to next" / user-triggered crossfade
    /// fires immediately regardless of position
    pub fn trigger_manual(&mut self) -> bool {
        if !self.next_is_live() {
            return false;
        }

        // schedule fade-in for the incoming track
        let now = self.clock.now();
        if let Some(next_slot) = &self.next {
            let fade_frames = self.crossfade_seconds.load(Ordering::Acquire) as u64 * self.sample_rate as u64;
            next_slot.handle.schedule_fade_in_at(now, fade_frames);
            // schedule fade-out for the outgoing track
            if let Some(current_slot) = &self.current {
                current_slot.handle.schedule_fade_out(now, fade_frames);
            }
        }

        self.crossfade_triggered.store(true, Ordering::Release);
        self.pending_promotion.store(true, Ordering::Release);
        true
    }

    /// called on a periodic tick, repurposing engine.rs's old 100ms maybe_auto_crossfade cadence
    /// drives automatic crossfade based on remaining frames of current track
    pub fn tick(&mut self) {
        // first, if a manual trigger already fired on the previous tick, promote now
        if self.pending_promotion.load(Ordering::Acquire) {
            self.promote_next_to_current();
        }

        let crossfade_secs = self.crossfade_seconds.load(Ordering::Acquire);
        if crossfade_secs == 0 {
            return;
        }

        let Some(current_slot) = &self.current else {
            return;
        };

        let Some(duration_frames) = current_slot.duration_frames else {
            // nothing preloaded to crossfade into yet
            return;
        };

        let crossfade_frames = crossfade_secs as u64 * self.sample_rate as u64;
        if duration_frames <= crossfade_frames {
            // track shorter than the configured crossfade, nothing sensible to do
            return;
        }

        let position = match current_slot.position_frames(self.clock.now()) {
            Some(pos) => pos,
            None => return, // track hasn't started yet
        };

        let remaining = duration_frames.saturating_sub(position);
        if remaining <= crossfade_frames {
            // within the crossfade window => fire automatic crossfade
            if !self.crossfade_triggered.load(Ordering::Acquire) && self.next_is_live() {
                let _ = self.trigger_manual();
            }
        }
    }

    /// access the current slot
    pub fn current(&self) -> Option<&TrackSlot> {
        self.current.as_ref()
    }

    /// clear both current and next slots, returning them for cleanup
    pub fn clear(&mut self) -> (Option<TrackSlot>, Option<TrackSlot>) {
        let current = self.current.take();
        let next = self.next.take();
        self.triggered = false;
        self.crossfade_triggered.store(false, Ordering::Release);
        self.pending_promotion.store(false, Ordering::Release);
        (current, next)
    }

    /// clear only the next slot, returning it for cleanup
    pub fn clear_next(&mut self) -> Option<TrackSlot> {
        self.next.take()
    }
}