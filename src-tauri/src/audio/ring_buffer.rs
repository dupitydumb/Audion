//! Lock-free SPSC PCM ring buffer decoupling audio decoding from the real-time mixer thread.
//!
//! A dedicated producer thread pulls decoded `f32` PCM chunks from the inner `Source`
//! into a 3-second lock-free `ringbuf::HeapRb<f32>`. The consumer (`Iterator::next`)
//! never blocks on disk or network I/O. If the ring buffer drains before EOF, it enters
//! hysteresis buffering (emitting `AudioEvent::Buffering { buffering: true }` with a short
//! 64-sample fade-out ramp) and resumes once 500 ms of audio is buffered (or producer EOF),
//! fading back in cleanly over 64 samples.

use std::marker::PhantomData;
use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crossbeam::channel::Sender;
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapRb};
use rodio::Source;

use super::mod_types::AudioEvent;

const PRODUCER_CHUNK_SAMPLES: usize = 1024;
const FADE_RAMP_SAMPLES: usize = 64;
const DEFAULT_BUFFER_SECS: usize = 3;
const DEFAULT_HIGH_WATER_MS: usize = 500;

pub struct BufferedAudioSource<S: Source<Item = f32> + Send + 'static> {
    cons: HeapCons<f32>,
    channels: NonZero<u16>,
    sample_rate: NonZero<u32>,
    duration: Option<Duration>,
    event_tx: Option<Sender<AudioEvent>>,
    generation: u64,
    stop_flag: Arc<AtomicBool>,
    started: Arc<AtomicBool>,
    started_local: bool,
    flush_flag: Arc<AtomicBool>,
    producer_eof: Arc<AtomicBool>,
    buffered_frames: Arc<AtomicUsize>,
    is_buffering: Arc<AtomicBool>,
    space_notify: Arc<(Mutex<()>, Condvar)>,
    high_water_samples: usize,
    fade_out_remaining: usize,
    fade_in_remaining: usize,
    last_sample: f32,
    finished_emitted: bool,
    _marker: PhantomData<S>,
}

impl<S: Source<Item = f32> + Send + 'static> BufferedAudioSource<S> {
    pub fn new(
        source: S,
        event_tx: Option<Sender<AudioEvent>>,
        generation: u64,
    ) -> Self {
        let sr = source.sample_rate().get() as usize;
        let capacity_frames = sr.saturating_mul(DEFAULT_BUFFER_SECS).max(2048);
        let high_water_frames = ((sr * DEFAULT_HIGH_WATER_MS) / 1000).clamp(128, capacity_frames / 2);
        Self::with_config(
            source,
            event_tx,
            generation,
            capacity_frames,
            high_water_frames,
            Arc::new(AtomicBool::new(false)),
        )
    }

    pub fn with_flush_flag(
        source: S,
        event_tx: Option<Sender<AudioEvent>>,
        generation: u64,
        flush_flag: Arc<AtomicBool>,
    ) -> Self {
        let sr = source.sample_rate().get() as usize;
        let capacity_frames = sr.saturating_mul(DEFAULT_BUFFER_SECS).max(2048);
        let high_water_frames = ((sr * DEFAULT_HIGH_WATER_MS) / 1000).clamp(128, capacity_frames / 2);
        Self::with_config(
            source,
            event_tx,
            generation,
            capacity_frames,
            high_water_frames,
            flush_flag,
        )
    }

    pub fn with_config(
        mut source: S,
        event_tx: Option<Sender<AudioEvent>>,
        generation: u64,
        capacity_frames: usize,
        high_water_frames: usize,
        flush_flag: Arc<AtomicBool>,
    ) -> Self {
        let channels = source.channels();
        let sample_rate = source.sample_rate();
        let duration = source.total_duration();
        let ch = channels.get() as usize;

        let capacity_samples = capacity_frames.saturating_mul(ch).max(PRODUCER_CHUNK_SAMPLES * 2);
        let high_water_samples = high_water_frames
            .saturating_mul(ch)
            .clamp(ch, capacity_samples / 2);

        let rb = HeapRb::<f32>::new(capacity_samples);
        let (mut prod, cons) = rb.split();

        let stop_flag = Arc::new(AtomicBool::new(false));
        let started = Arc::new(AtomicBool::new(false));
        let producer_eof = Arc::new(AtomicBool::new(false));
        let buffered_frames = Arc::new(AtomicUsize::new(0));
        let is_buffering = Arc::new(AtomicBool::new(false));
        let space_notify = Arc::new((Mutex::new(()), Condvar::new()));

        let prod_stop = Arc::clone(&stop_flag);
        let prod_started = Arc::clone(&started);
        let prod_eof = Arc::clone(&producer_eof);
        let prod_buffered = Arc::clone(&buffered_frames);
        let prod_notify = Arc::clone(&space_notify);

        let _ = std::thread::Builder::new()
            .name("audion-decode-prod".to_string())
            .spawn(move || {
                // Wait until the consumer actually begins pulling samples so preloaded
                // or gated tracks do not race to EOF before configuration (e.g. repeat_one)
                // or scheduling takes effect.
                while !prod_started.load(Ordering::Acquire) && !prod_stop.load(Ordering::Acquire) {
                    let (lock, cvar) = &*prod_notify;
                    if let Ok(guard) = lock.lock() {
                        if !prod_started.load(Ordering::Acquire) && !prod_stop.load(Ordering::Acquire) {
                            let _ = cvar.wait_timeout(guard, Duration::from_millis(20));
                        }
                    }
                }
                let mut scratch = Vec::with_capacity(PRODUCER_CHUNK_SAMPLES);
                loop {
                    if prod_stop.load(Ordering::Acquire) {
                        break;
                    }

                    // Wait cleanly when ring buffer has less than one chunk of free space
                    let vacant = prod.vacant_len();
                    if vacant < ch {
                        let (lock, cvar) = &*prod_notify;
                        if let Ok(guard) = lock.lock() {
                            let _ = cvar.wait_timeout(guard, Duration::from_millis(10));
                        }
                        continue;
                    }

                    let to_pull = vacant.min(PRODUCER_CHUNK_SAMPLES);
                    // Align pull to channel boundaries when possible
                    let aligned_pull = (to_pull / ch).max(1) * ch;
                    scratch.clear();
                    let mut hit_eof = false;
                    for _ in 0..aligned_pull {
                        if prod_stop.load(Ordering::Acquire) {
                            return;
                        }
                        match source.next() {
                            Some(s) => scratch.push(if s.is_finite() { s } else { 0.0 }),
                            None => {
                                hit_eof = true;
                                break;
                            }
                        }
                    }

                    let mut offset = 0;
                    while offset < scratch.len() && !prod_stop.load(Ordering::Acquire) {
                        let pushed = prod.push_slice(&scratch[offset..]);
                        offset += pushed;
                        prod_buffered.store(prod.occupied_len() / ch, Ordering::Release);
                        if pushed == 0 {
                            let (lock, cvar) = &*prod_notify;
                            if let Ok(guard) = lock.lock() {
                                let _ = cvar.wait_timeout(guard, Duration::from_millis(5));
                            }
                        }
                    }

                    if hit_eof {
                        prod_eof.store(true, Ordering::Release);
                        break;
                    }
                }
            });

        Self {
            cons,
            channels,
            sample_rate,
            duration,
            event_tx,
            generation,
            stop_flag,
            started,
            started_local: false,
            flush_flag,
            producer_eof,
            buffered_frames,
            is_buffering,
            space_notify,
            high_water_samples,
            fade_out_remaining: 0,
            fade_in_remaining: 0,
            last_sample: 0.0,
            finished_emitted: false,
            _marker: PhantomData,
        }
    }

    pub fn buffered_frames_handle(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.buffered_frames)
    }

    pub fn is_buffering_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.is_buffering)
    }

    pub fn flush_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.flush_flag)
    }

    fn emit_buffering(&self, buffering: bool) {
        if let Some(ref tx) = self.event_tx {
            let _ = tx.try_send(AudioEvent::Buffering {
                generation: self.generation,
                buffering,
            });
        }
    }

    fn emit_track_finished_once(&mut self) {
        if !self.finished_emitted {
            self.finished_emitted = true;
            if let Some(ref tx) = self.event_tx {
                let _ = tx.try_send(AudioEvent::TrackFinished {
                    generation: self.generation,
                });
            }
        }
    }
}

impl<S: Source<Item = f32> + Send + 'static> Drop for BufferedAudioSource<S> {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        self.space_notify.1.notify_all();
    }
}

impl<S: Source<Item = f32> + Send + 'static> Iterator for BufferedAudioSource<S> {
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<f32> {
        if !self.started_local {
            self.started_local = true;
            self.started.store(true, Ordering::Release);
            self.space_notify.1.notify_all();
            // Brief grace wait on the first pull so fast local files deliver their first
            // decoded sample immediately without triggering a spurious Buffering(true).
            let deadline = Instant::now() + Duration::from_millis(50);
            while self.cons.is_empty()
                && !self.producer_eof.load(Ordering::Acquire)
                && Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        if self.flush_flag.swap(false, Ordering::AcqRel) {
            self.cons.clear();
            self.buffered_frames.store(0, Ordering::Release);
            self.space_notify.1.notify_one();
        }

        let ch = self.channels.get() as usize;

        if self.is_buffering.load(Ordering::Acquire) {
            let occupied = self.cons.occupied_len();
            let eof = self.producer_eof.load(Ordering::Acquire);
            if occupied >= self.high_water_samples || (eof && occupied > 0) {
                self.is_buffering.store(false, Ordering::Release);
                self.fade_in_remaining = FADE_RAMP_SAMPLES;
                self.fade_out_remaining = 0;
                self.emit_buffering(false);
            } else if eof && occupied == 0 {
                self.is_buffering.store(false, Ordering::Release);
                self.emit_buffering(false);
                self.emit_track_finished_once();
                return None;
            } else {
                // Smooth fade-out tail to silence to avoid clicks on underrun entry
                if self.fade_out_remaining > 0 {
                    self.fade_out_remaining -= 1;
                    let gain = self.fade_out_remaining as f32 / FADE_RAMP_SAMPLES as f32;
                    return Some(self.last_sample * gain);
                }
                return Some(0.0);
            }
        }

        if let Some(mut sample) = self.cons.try_pop() {
            let remaining = self.cons.occupied_len();
            self.buffered_frames.store(remaining / ch, Ordering::Release);
            // Wake producer once buffer drops below 75% capacity
            if remaining % PRODUCER_CHUNK_SAMPLES == 0 {
                self.space_notify.1.notify_one();
            }
            if self.fade_in_remaining > 0 {
                let step = FADE_RAMP_SAMPLES - self.fade_in_remaining + 1;
                self.fade_in_remaining -= 1;
                let gain = step as f32 / FADE_RAMP_SAMPLES as f32;
                sample *= gain;
            }
            if !sample.is_finite() {
                sample = 0.0;
            }
            self.last_sample = sample;
            return Some(sample);
        }

        // Ring buffer is empty: either true EOF or underrun/stall
        if self.producer_eof.load(Ordering::Acquire) {
            // Re-check once after seeing EOF to avoid missing the final pushed chunk
            if let Some(sample) = self.cons.try_pop() {
                return Some(if sample.is_finite() { sample } else { 0.0 });
            }
            self.emit_track_finished_once();
            return None;
        }

        // Enter buffering hysteresis instead of returning premature EOF
        self.is_buffering.store(true, Ordering::Release);
        self.fade_out_remaining = FADE_RAMP_SAMPLES;
        self.space_notify.1.notify_one();
        self.emit_buffering(true);

        if self.fade_out_remaining > 0 {
            self.fade_out_remaining -= 1;
            let gain = self.fade_out_remaining as f32 / FADE_RAMP_SAMPLES as f32;
            return Some(self.last_sample * gain);
        }
        Some(0.0)
    }
}

impl<S: Source<Item = f32> + Send + 'static> Source for BufferedAudioSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        let len = self.cons.occupied_len();
        if len > 0 {
            Some(len)
        } else {
            Some(self.channels.get() as usize)
        }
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
