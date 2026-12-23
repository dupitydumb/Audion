//! Android 14+ (API 34+) bit-perfect USB DAC output sink.
//!
//! Negotiates `AudioMixerAttributes.MIXER_BEHAVIOR_BIT_PERFECT` via Kotlin/JNI
//! and streams packed PCM frames from a dedicated Rust render thread into a
//! USB-bound `AudioTrack` using a reusable PCM buffer.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AndroidSampleKind {
    F32,
    S32,
    S24P,
    S16,
}

impl AndroidSampleKind {
    pub(crate) fn from_label(label: &str) -> Result<Self, String> {
        match label {
            "f32le" => Ok(Self::F32),
            "s32le" => Ok(Self::S32),
            "s24le" => Ok(Self::S24P),
            "s16le" => Ok(Self::S16),
            other => Err(format!("Unsupported Android PCM format: {}", other)),
        }
    }
}

/// Pack interleaved `f32` samples in `[-1.0, 1.0]` into the negotiated little-endian PCM byte layout.
pub(crate) fn pack_f32_to_pcm(input: &[f32], kind: AndroidSampleKind, out: &mut Vec<u8>) {
    out.clear();
    let bytes_per_sample = match kind {
        AndroidSampleKind::F32 | AndroidSampleKind::S32 => 4,
        AndroidSampleKind::S24P => 3,
        AndroidSampleKind::S16 => 2,
    };
    out.reserve(input.len() * bytes_per_sample);

    match kind {
        AndroidSampleKind::F32 => {
            for &s in input {
                let clean = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
                out.extend_from_slice(&clean.to_le_bytes());
            }
        }
        AndroidSampleKind::S32 => {
            for &s in input {
                let clean = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
                let v = (clean as f64 * 2_147_483_647.0).round() as i32;
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        AndroidSampleKind::S24P => {
            for &s in input {
                let clean = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
                let v = (clean * 8_388_607.0).round() as i32;
                let b = v.to_le_bytes();
                out.extend_from_slice(&b[0..3]);
            }
        }
        AndroidSampleKind::S16 => {
            for &s in input {
                let clean = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
                let v = (clean * 32_767.0).round() as i16;
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
}

#[cfg(target_os = "android")]
mod imp {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use crossbeam::channel::{bounded, unbounded, Receiver, Sender};
    use jni::objects::JValue;
    use rodio::Source;
    use serde::Deserialize;

    use super::{pack_f32_to_pcm, AndroidSampleKind};
    use crate::android_auto::jni_bridge;
    use crate::audio::output::NegotiatedFormat;

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct AcquireResponse {
        ok: bool,
        handle: Option<i64>,
        sample_rate: Option<u32>,
        channels: Option<u16>,
        sample_format: Option<String>,
        device_name: Option<String>,
        error: Option<String>,
    }

    #[derive(Debug)]
    pub struct SinkHealth {
        active: AtomicBool,
        reason: Mutex<Option<String>>,
    }

    impl SinkHealth {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                active: AtomicBool::new(true),
                reason: Mutex::new(None),
            })
        }

        pub fn is_active(&self) -> bool {
            self.active.load(Ordering::Acquire)
        }

        pub fn reason(&self) -> Option<String> {
            self.reason.lock().ok().and_then(|g| g.clone())
        }

        fn fail(&self, msg: impl Into<String>) {
            if let Ok(mut g) = self.reason.lock() {
                if g.is_none() {
                    *g = Some(msg.into());
                }
            }
            self.active.store(false, Ordering::Release);
        }
    }

    pub struct AndroidExclusiveSink {
        format: NegotiatedFormat,
        health: Arc<SinkHealth>,
        source_tx: Sender<Box<dyn Source<Item = f32> + Send>>,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl AndroidExclusiveSink {
        pub fn open(
            sample_rate: u32,
            channels: u16,
            preferred_bit_depth: u16,
        ) -> Result<(Self, String), String> {
            let json_str = jni_bridge::android_acquire_bit_perfect_session(
                sample_rate,
                channels,
                preferred_bit_depth,
            )?;
            let resp: AcquireResponse = serde_json::from_str(&json_str)
                .map_err(|e| format!("Invalid Android bit-perfect response: {}", e))?;
            if !resp.ok {
                return Err(resp
                    .error
                    .unwrap_or_else(|| "Android bit-perfect USB DAC open failed".to_string()));
            }

            let handle = resp.handle.ok_or("Missing AudioTrack session handle")?;
            let actual_rate = resp.sample_rate.unwrap_or(sample_rate);
            let actual_channels = resp.channels.unwrap_or(channels);
            let sample_format = resp
                .sample_format
                .ok_or("Missing negotiated sample format")?;
            let kind = AndroidSampleKind::from_label(&sample_format)?;
            let device_name = resp.device_name.unwrap_or_else(|| "USB DAC".to_string());

            let format = NegotiatedFormat {
                sample_rate: actual_rate,
                channels: actual_channels,
                sample_format,
            };

            let health = SinkHealth::new();
            let health_clone = Arc::clone(&health);
            let stop = Arc::new(AtomicBool::new(false));
            let stop_clone = Arc::clone(&stop);
            let (source_tx, source_rx) = unbounded::<Box<dyn Source<Item = f32> + Send>>();
            let (ready_tx, ready_rx) = bounded::<Result<(), String>>(1);

            let thread = std::thread::Builder::new()
                .name("audion-android-exclusive".to_string())
                .spawn(move || {
                    let Some(jvm) = jni_bridge::get_jvm() else {
                        let _ = ready_tx.send(Err("JVM unavailable".to_string()));
                        jni_bridge::android_release_bit_perfect_session(handle);
                        return;
                    };
                    let Some(bridge) = jni_bridge::get_exclusive_audio_bridge() else {
                        let _ = ready_tx.send(Err("AndroidExclusiveAudio bridge unavailable".to_string()));
                        jni_bridge::android_release_bit_perfect_session(handle);
                        return;
                    };

                    let mut env = match jvm.attach_current_thread() {
                        Ok(env) => env,
                        Err(e) => {
                            let _ = ready_tx.send(Err(format!("JNI attach failed: {}", e)));
                            jni_bridge::android_release_bit_perfect_session(handle);
                            return;
                        }
                    };

                    let _ = ready_tx.send(Ok(()));

                    // ~20ms chunks at the negotiated sample rate
                    let chunk_frames = ((actual_rate as usize) / 50).max(256);
                    let chunk_samples = chunk_frames * (actual_channels as usize);
                    let mut f32_buf = vec![0.0f32; chunk_samples];
                    let mut pcm_buf = Vec::<u8>::with_capacity(chunk_samples * 4);
                    let mut current_source: Option<Box<dyn Source<Item = f32> + Send>> = None;

                    while !stop_clone.load(Ordering::Acquire) {
                        while let Ok(new_src) = source_rx.try_recv() {
                            current_source = Some(new_src);
                        }

                        if let Some(src) = current_source.as_mut() {
                            let mut filled = 0usize;
                            while filled < chunk_samples {
                                match src.next() {
                                    Some(s) => {
                                        f32_buf[filled] = s;
                                        filled += 1;
                                    }
                                    None => {
                                        f32_buf[filled..].fill(0.0);
                                        current_source = None;
                                        break;
                                    }
                                }
                            }
                            if filled == 0 {
                                std::thread::sleep(Duration::from_millis(5));
                                continue;
                            }
                        } else {
                            // Keep stream alive with silence until a source attaches or stop is signaled
                            f32_buf.fill(0.0);
                        }

                        pack_f32_to_pcm(&f32_buf, kind, &mut pcm_buf);
                        let mut offset = 0usize;
                        let mut write_failed = false;

                        while offset < pcm_buf.len() && !stop_clone.load(Ordering::Acquire) {
                            let remaining = pcm_buf.len() - offset;
                            let num_bytes = remaining as i32;
                            let write_res = env.with_local_frame(8, |env| -> jni::errors::Result<i32> {
                                let byte_buf = unsafe {
                                    env.new_direct_byte_buffer(
                                        pcm_buf.as_mut_ptr().add(offset),
                                        remaining,
                                    )?
                                };
                                let val = env.call_method(
                                    &bridge,
                                    "writeAudioFrames",
                                    "(JLjava/nio/ByteBuffer;I)I",
                                    &[
                                        JValue::Long(handle),
                                        JValue::Object(&byte_buf),
                                        JValue::Int(num_bytes),
                                    ],
                                )?;
                                val.i()
                            });

                            match write_res {
                                Ok(written) if written > 0 => {
                                    offset += (written as usize).min(remaining);
                                }
                                Ok(0) => {
                                    health_clone.fail(
                                        "USB DAC AudioTrack write returned 0 bytes".to_string(),
                                    );
                                    write_failed = true;
                                    break;
                                }
                                Ok(err_code) => {
                                    health_clone.fail(format!(
                                        "USB DAC AudioTrack write failed (code {})",
                                        err_code
                                    ));
                                    write_failed = true;
                                    break;
                                }
                                Err(e) => {
                                    if env.exception_check().unwrap_or(false) {
                                        let _ = env.exception_clear();
                                    }
                                    health_clone.fail(format!("USB DAC JNI write error: {}", e));
                                    write_failed = true;
                                    break;
                                }
                            }
                        }

                        if write_failed {
                            break;
                        }
                    }

                    jni_bridge::android_release_bit_perfect_session(handle);
                })
                .map_err(|e| format!("Failed to spawn Android exclusive render thread: {}", e))?;

            match ready_rx.recv() {
                Ok(Ok(())) => Ok((
                    Self {
                        format,
                        health,
                        source_tx,
                        stop,
                        thread: Some(thread),
                    },
                    device_name,
                )),
                Ok(Err(e)) => {
                    stop.store(true, Ordering::Release);
                    let _ = thread.join();
                    Err(e)
                }
                Err(_) => {
                    stop.store(true, Ordering::Release);
                    let _ = thread.join();
                    Err("Android exclusive render thread exited before ready".to_string())
                }
            }
        }

        pub fn format(&self) -> &NegotiatedFormat {
            &self.format
        }

        pub fn health(&self) -> &Arc<SinkHealth> {
            &self.health
        }

        pub fn attach(&self, source: Box<dyn Source<Item = f32> + Send>) -> Result<(), String> {
            if !self.health.is_active() {
                return Err(self
                    .health
                    .reason()
                    .unwrap_or_else(|| "Android exclusive sink stopped".to_string()));
            }
            self.source_tx
                .send(source)
                .map_err(|_| "Android exclusive render thread has exited".to_string())
        }
    }

    impl Drop for AndroidExclusiveSink {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

#[cfg(target_os = "android")]
pub use imp::AndroidExclusiveSink;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_s24le_packed_encodes_little_endian_three_bytes() {
        let mut out = Vec::new();
        pack_f32_to_pcm(&[1.0, -1.0, 0.0], AndroidSampleKind::S24P, &mut out);
        assert_eq!(out.len(), 9);
        // +8388607 = 0x7FFFFF -> FF FF 7F
        assert_eq!(&out[0..3], &[0xFF, 0xFF, 0x7F]);
        // -8388607 = 0xFF800001 -> 01 00 80
        assert_eq!(&out[3..6], &[0x01, 0x00, 0x80]);
        assert_eq!(&out[6..9], &[0x00, 0x00, 0x00]);
    }

    #[test]
    fn pack_s32_and_s16_clamp_and_scale() {
        let mut out32 = Vec::new();
        pack_f32_to_pcm(&[1.5, -1.5], AndroidSampleKind::S32, &mut out32);
        assert_eq!(out32.len(), 8);
        assert_eq!(i32::from_le_bytes(out32[0..4].try_into().unwrap()), i32::MAX);
        assert_eq!(i32::from_le_bytes(out32[4..8].try_into().unwrap()), -i32::MAX);

        let mut out16 = Vec::new();
        pack_f32_to_pcm(&[1.0, -1.0], AndroidSampleKind::S16, &mut out16);
        assert_eq!(out16.len(), 4);
        assert_eq!(i16::from_le_bytes(out16[0..2].try_into().unwrap()), i16::MAX);
        assert_eq!(i16::from_le_bytes(out16[2..4].try_into().unwrap()), -i16::MAX);
    }
}
