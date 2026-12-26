//! macOS CoreAudio Exclusive (Hog Mode) output sink.
//!
//! Acquires exclusive device ownership via `kAudioDevicePropertyHogMode`, queries
//! `kAudioDevicePropertyAvailableNominalSampleRates`, locks `kAudioDevicePropertyNominalSampleRate`
//! to the track's exact native sample rate (bypassing macOS CoreAudio mixer resampling),
//! and releases hog mode (`pid = -1`) cleanly on `Drop`.

/// Pure helper selecting a matching nominal sample rate from CoreAudio `AudioValueRange` pairs.
pub fn select_nominal_sample_rate(requested_hz: f64, ranges: &[(f64, f64)]) -> Option<f64> {
    if !requested_hz.is_finite() || requested_hz <= 0.0 {
        return None;
    }
    const EPS: f64 = 0.5;
    for &(min_r, max_r) in ranges {
        if requested_hz + EPS >= min_r && requested_hz - EPS <= max_r {
            return Some(requested_hz.clamp(min_r, max_r));
        }
    }
    None
}

#[cfg(target_os = "macos")]
mod macos_impl {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    use rodio::Source;

    use super::select_nominal_sample_rate;
    use crate::audio::output::NegotiatedFormat;

    type OSStatus = i32;
    type AudioObjectID = u32;
    type AudioObjectPropertySelector = u32;
    type AudioObjectPropertyScope = u32;
    type AudioObjectPropertyElement = u32;

    const K_AUDIO_OBJECT_SYSTEM_OBJECT: AudioObjectID = 1;
    const K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE: AudioObjectPropertySelector =
        u32::from_be_bytes(*b"dOut");
    const K_AUDIO_DEVICE_PROPERTY_HOG_MODE: AudioObjectPropertySelector =
        u32::from_be_bytes(*b"oink");
    const K_AUDIO_DEVICE_PROPERTY_AVAILABLE_NOMINAL_SAMPLE_RATES: AudioObjectPropertySelector =
        u32::from_be_bytes(*b"nsr#");
    const K_AUDIO_DEVICE_PROPERTY_NOMINAL_SAMPLE_RATE: AudioObjectPropertySelector =
        u32::from_be_bytes(*b"nsrt");
    const K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL: AudioObjectPropertyScope =
        u32::from_be_bytes(*b"glob");
    const K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT: AudioObjectPropertyScope =
        u32::from_be_bytes(*b"outp");
    const K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN: AudioObjectPropertyElement = 0;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct AudioObjectPropertyAddress {
        m_selector: AudioObjectPropertySelector,
        m_scope: AudioObjectPropertyScope,
        m_element: AudioObjectPropertyElement,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct AudioValueRange {
        m_minimum: f64,
        m_maximum: f64,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyDataSize(
            in_object_id: AudioObjectID,
            in_address: *const AudioObjectPropertyAddress,
            in_qualifier_data_size: u32,
            in_qualifier_data: *const c_void,
            out_data_size: *mut u32,
        ) -> OSStatus;

        fn AudioObjectGetPropertyData(
            in_object_id: AudioObjectID,
            in_address: *const AudioObjectPropertyAddress,
            in_qualifier_data_size: u32,
            in_qualifier_data: *const c_void,
            io_data_size: *mut u32,
            out_data: *mut c_void,
        ) -> OSStatus;

        fn AudioObjectSetPropertyData(
            in_object_id: AudioObjectID,
            in_address: *const AudioObjectPropertyAddress,
            in_qualifier_data_size: u32,
            in_qualifier_data: *const c_void,
            in_data_size: u32,
            in_data: *const c_void,
        ) -> OSStatus;
    }

    pub struct CoreAudioHealth {
        active: AtomicBool,
        reason: Mutex<Option<String>>,
    }

    impl CoreAudioHealth {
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

        fn mark_failed(&self, msg: String) {
            if let Ok(mut guard) = self.reason.lock() {
                if guard.is_none() {
                    *guard = Some(msg);
                }
            }
            self.active.store(false, Ordering::Release);
        }
    }

    fn get_default_output_device_id() -> Result<AudioObjectID, String> {
        let addr = AudioObjectPropertyAddress {
            m_selector: K_AUDIO_HARDWARE_PROPERTY_DEFAULT_OUTPUT_DEVICE,
            m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
            m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        let mut device_id: AudioObjectID = 0;
        let mut size = size_of::<AudioObjectID>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                K_AUDIO_OBJECT_SYSTEM_OBJECT,
                &addr,
                0,
                std::ptr::null(),
                &mut size,
                (&mut device_id as *mut AudioObjectID).cast(),
            )
        };
        if status != 0 || device_id == 0 {
            return Err(format!("CoreAudio default output device lookup failed (OSStatus={})", status));
        }
        Ok(device_id)
    }

    fn get_nominal_sample_rate(device_id: AudioObjectID) -> Option<f64> {
        let addr = AudioObjectPropertyAddress {
            m_selector: K_AUDIO_DEVICE_PROPERTY_NOMINAL_SAMPLE_RATE,
            m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
            m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        let mut rate: f64 = 0.0;
        let mut size = size_of::<f64>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                device_id,
                &addr,
                0,
                std::ptr::null(),
                &mut size,
                (&mut rate as *mut f64).cast(),
            )
        };
        if status == 0 && rate > 0.0 {
            Some(rate)
        } else {
            None
        }
    }

    fn get_available_sample_rates(device_id: AudioObjectID) -> Result<Vec<(f64, f64)>, String> {
        let addr = AudioObjectPropertyAddress {
            m_selector: K_AUDIO_DEVICE_PROPERTY_AVAILABLE_NOMINAL_SAMPLE_RATES,
            m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
            m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        let mut size: u32 = 0;
        let status = unsafe {
            AudioObjectGetPropertyDataSize(device_id, &addr, 0, std::ptr::null(), &mut size)
        };
        if status != 0 || size == 0 {
            return Err(format!("Failed to query CoreAudio sample rates (OSStatus={})", status));
        }
        let count = (size as usize) / size_of::<AudioValueRange>();
        let mut ranges = vec![
            AudioValueRange {
                m_minimum: 0.0,
                m_maximum: 0.0,
            };
            count
        ];
        let status = unsafe {
            AudioObjectGetPropertyData(
                device_id,
                &addr,
                0,
                std::ptr::null(),
                &mut size,
                ranges.as_mut_ptr().cast(),
            )
        };
        if status != 0 {
            return Err(format!("Failed to read CoreAudio sample rates (OSStatus={})", status));
        }
        Ok(ranges.into_iter().map(|r| (r.m_minimum, r.m_maximum)).collect())
    }

    fn set_nominal_sample_rate(device_id: AudioObjectID, rate: f64) -> Result<(), String> {
        let addr = AudioObjectPropertyAddress {
            m_selector: K_AUDIO_DEVICE_PROPERTY_NOMINAL_SAMPLE_RATE,
            m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
            m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        let status = unsafe {
            AudioObjectSetPropertyData(
                device_id,
                &addr,
                0,
                std::ptr::null(),
                size_of::<f64>() as u32,
                (&rate as *const f64).cast(),
            )
        };
        if status != 0 {
            return Err(format!(
                "CoreAudio failed to set nominal sample rate {} Hz (OSStatus={})",
                rate, status
            ));
        }
        Ok(())
    }

    fn set_hog_mode(device_id: AudioObjectID, pid: i32) -> Result<(), String> {
        let addr = AudioObjectPropertyAddress {
            m_selector: K_AUDIO_DEVICE_PROPERTY_HOG_MODE,
            m_scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_OUTPUT,
            m_element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        let status = unsafe {
            AudioObjectSetPropertyData(
                device_id,
                &addr,
                0,
                std::ptr::null(),
                size_of::<i32>() as u32,
                (&pid as *const i32).cast(),
            )
        };
        if status != 0 {
            return Err(format!(
                "CoreAudio hog mode request (pid={}) rejected (OSStatus={})",
                pid, status
            ));
        }
        Ok(())
    }

    pub struct CoreAudioExclusiveSink {
        device_id: AudioObjectID,
        previous_rate: Option<f64>,
        hog_acquired: bool,
        sink: rodio::MixerDeviceSink,
        format: NegotiatedFormat,
        health: Arc<CoreAudioHealth>,
    }

    impl CoreAudioExclusiveSink {
        pub fn open(
            host: &cpal::Host,
            preferred_device_id: Option<&str>,
            requested_rate: u32,
            requested_channels: u16,
            all_devices: &[cpal::Device],
        ) -> Result<(Self, String), String> {
            use cpal::traits::{DeviceTrait, HostTrait};
            use std::str::FromStr;

            let device_id = get_default_output_device_id()?;
            let previous_rate = get_nominal_sample_rate(device_id);

            let ranges = get_available_sample_rates(device_id)?;
            let target_rate = select_nominal_sample_rate(requested_rate as f64, &ranges)
                .ok_or_else(|| {
                    format!(
                        "CoreAudio DAC does not support {} Hz natively",
                        requested_rate
                    )
                })?;

            let pid = std::process::id() as i32;
            set_hog_mode(device_id, pid)?;

            if let Err(e) = set_nominal_sample_rate(device_id, target_rate) {
                let _ = set_hog_mode(device_id, -1);
                return Err(e);
            }

            // Pick matching cpal device and open stream at the locked sample rate
            let cpal_device = preferred_device_id
                .and_then(|s| cpal::DeviceId::from_str(s).ok())
                .and_then(|id| host.device_by_id(&id))
                .or_else(|| host.default_output_device())
                .or_else(|| all_devices.first().cloned())
                .ok_or_else(|| {
                    let _ = set_hog_mode(device_id, -1);
                    "No CoreAudio output device available".to_string()
                })?;

            let cpal_id = cpal_device
                .id()
                .map(|i| i.to_string())
                .unwrap_or_else(|_| "coreaudio:default".to_string());

            let supported_configs = cpal_device.supported_output_configs().map_err(|e| {
                let _ = set_hog_mode(device_id, -1);
                format!("CoreAudio supported_output_configs failed: {}", e)
            })?;

            let chosen = supported_configs
                .filter(|c| {
                    c.min_sample_rate() <= requested_rate && c.max_sample_rate() >= requested_rate
                })
                .min_by_key(|c| {
                    let ch_diff = (c.channels() as i32 - requested_channels as i32).abs();
                    let fmt_rank = match c.sample_format() {
                        cpal::SampleFormat::F32 => 0,
                        cpal::SampleFormat::I32 => 1,
                        cpal::SampleFormat::I24 => 2,
                        cpal::SampleFormat::I16 => 3,
                        _ => 4,
                    };
                    (ch_diff, fmt_rank)
                })
                .map(|c| c.with_sample_rate(requested_rate))
                .ok_or_else(|| {
                    let _ = set_hog_mode(device_id, -1);
                    format!("No CoreAudio stream config at {} Hz", requested_rate)
                })?;

            let health = CoreAudioHealth::new();
            let err_health = Arc::clone(&health);
            let builder = rodio::DeviceSinkBuilder::from_device(cpal_device).map_err(|e| {
                let _ = set_hog_mode(device_id, -1);
                format!("CoreAudio DeviceSinkBuilder failed: {}", e)
            })?;

            let sink = builder
                .with_supported_config(&chosen)
                .with_error_callback(move |err| {
                    tracing::error!("[AUDIO] CoreAudio exclusive stream error: {}", err);
                    err_health.mark_failed(format!("CoreAudio stream error: {}", err));
                })
                .open_stream()
                .map_err(|e| {
                    let _ = set_hog_mode(device_id, -1);
                    format!("CoreAudio exclusive stream open failed: {}", e)
                })?;

            let sample_format = match chosen.sample_format() {
                cpal::SampleFormat::F32 => "f32le",
                cpal::SampleFormat::I32 => "s32le",
                cpal::SampleFormat::I24 => "s24le",
                cpal::SampleFormat::I16 => "s16le",
                _ => "f32le",
            }
            .to_string();

            let format = NegotiatedFormat {
                sample_rate: chosen.sample_rate(),
                channels: chosen.channels(),
                sample_format,
            };

            Ok((
                Self {
                    device_id,
                    previous_rate,
                    hog_acquired: true,
                    sink,
                    format,
                    health,
                },
                cpal_id,
            ))
        }

        pub fn format(&self) -> &NegotiatedFormat {
            &self.format
        }

        pub fn health(&self) -> &CoreAudioHealth {
            &self.health
        }

        pub fn attach(&self, source: Box<dyn Source<Item = f32> + Send>) -> Result<(), String> {
            self.sink.mixer().add(source);
            Ok(())
        }
    }

    impl Drop for CoreAudioExclusiveSink {
        fn drop(&mut self) {
            if self.hog_acquired {
                if let Some(prev) = self.previous_rate {
                    let _ = set_nominal_sample_rate(self.device_id, prev);
                }
                let _ = set_hog_mode(self.device_id, -1);
                self.hog_acquired = false;
                tracing::info!("[AUDIO] CoreAudio hog mode released cleanly");
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos_impl::{CoreAudioExclusiveSink, CoreAudioHealth};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_nominal_sample_rate_matches_exact_and_continuous_ranges() {
        let discrete = [(44100.0, 44100.0), (48000.0, 48000.0), (96000.0, 96000.0)];
        assert_eq!(select_nominal_sample_rate(96000.0, &discrete), Some(96000.0));
        assert_eq!(select_nominal_sample_rate(88200.0, &discrete), None);

        let continuous = [(44100.0, 192000.0)];
        assert_eq!(select_nominal_sample_rate(88200.0, &continuous), Some(88200.0));
        assert_eq!(select_nominal_sample_rate(384000.0, &continuous), None);
    }
}
