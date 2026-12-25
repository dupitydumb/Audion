//! Audio output sinks.
//!
//! Shared mode is rodio's MixerDeviceSink over cpal. On Windows the exclusive
//! path is a raw WASAPI IAudioClient in AUDCLNT_SHAREMODE_EXCLUSIVE, because
//! cpal 0.17 only implements shared mode. On Linux the exclusive path is a
//! direct ALSA `hw:` PCM opened through cpal/rodio.

use serde::Serialize;

use super::mod_types::ExclusiveCapability;

pub mod android;
pub mod coreaudio;
pub mod shared;

#[cfg(target_os = "linux")]
pub mod alsa;

#[cfg(target_os = "windows")]
pub mod wasapi;

/// what the driver actually accepted, never what we asked for
#[derive(Debug, Clone, Serialize)]
pub struct NegotiatedFormat {
    pub sample_rate: u32,
    pub channels: u16,
    /// "f32le" | "s32le" | "s24le" | "s16le"
    pub sample_format: String,
}

/// owns whatever the engine's samples are rendered through
pub enum OutputSink {
    /// rodio/cpal output (shared mode, or ALSA hw device on Linux)
    Shared(rodio::MixerDeviceSink),
    /// Windows WASAPI exclusive client with its own render thread
    #[cfg(target_os = "windows")]
    Wasapi(wasapi::WasapiExclusiveSink),
    /// Android 14+ bit-perfect USB AudioTrack sink with its own render thread
    #[cfg(target_os = "android")]
    Android(android::AndroidExclusiveSink),
    /// macOS CoreAudio Exclusive (Hog Mode) sink
    #[cfg(target_os = "macos")]
    CoreAudio(coreaudio::CoreAudioExclusiveSink),
    /// transient state while the engine is being rebuilt
    Closed,
}

impl OutputSink {
    pub fn is_exclusive(&self) -> bool {
        match self {
            #[cfg(target_os = "windows")]
            OutputSink::Wasapi(_) => true,
            #[cfg(target_os = "android")]
            OutputSink::Android(_) => true,
            #[cfg(target_os = "macos")]
            OutputSink::CoreAudio(_) => true,
            _ => false,
        }
    }
}

/// what exclusive output is possible on this build
pub fn exclusive_capability() -> ExclusiveCapability {
    #[cfg(target_os = "windows")]
    {
        ExclusiveCapability {
            supported: true,
            mode: "exclusive".to_string(),
            backend: Some("wasapi-exclusive".to_string()),
            reason: None,
        }
    }
    #[cfg(target_os = "linux")]
    {
        ExclusiveCapability {
            supported: true,
            mode: "exclusive".to_string(),
            backend: Some("alsa-hw".to_string()),
            reason: Some("Select a hardware (hw:) ALSA output device".to_string()),
        }
    }
    #[cfg(target_os = "android")]
    {
        if crate::android_auto::jni_bridge::is_android_bit_perfect_supported() {
            ExclusiveCapability {
                supported: true,
                mode: "exclusive".to_string(),
                backend: Some("android-bit-perfect".to_string()),
                reason: Some("Requires Android 14+ and a connected USB DAC. Bypasses Android mixer, DSP, and system volume scaling.".to_string()),
            }
        } else {
            ExclusiveCapability {
                supported: false,
                mode: "unsupported".to_string(),
                backend: None,
                reason: Some("Requires Android 14 or newer and a connected USB DAC.".to_string()),
            }
        }
    }
    #[cfg(target_os = "ios")]
    {
        ExclusiveCapability {
            supported: true,
            mode: "rate_match".to_string(),
            backend: Some("ios-coreaudio-rate-match".to_string()),
            reason: Some("Non-exclusive: matches USB DAC sample rate while iOS system mixer stays active.".to_string()),
        }
    }
    #[cfg(target_os = "macos")]
    {
        ExclusiveCapability {
            supported: true,
            mode: "exclusive".to_string(),
            backend: Some("coreaudio-hog".to_string()),
            reason: None,
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "android", target_os = "ios", target_os = "macos")))]
    {
        ExclusiveCapability {
            supported: false,
            mode: "unsupported".to_string(),
            backend: None,
            reason: Some("Exclusive output is not supported on this platform".to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_reports_valid_mode_and_backend() {
        let cap = exclusive_capability();
        assert!(matches!(
            cap.mode.as_str(),
            "exclusive" | "rate_match" | "unsupported"
        ));
        #[cfg(target_os = "windows")]
        {
            assert!(cap.supported);
            assert_eq!(cap.mode, "exclusive");
            assert_eq!(cap.backend.as_deref(), Some("wasapi-exclusive"));
        }
        #[cfg(target_os = "linux")]
        {
            assert!(cap.supported);
            assert_eq!(cap.mode, "exclusive");
            assert_eq!(cap.backend.as_deref(), Some("alsa-hw"));
        }
        #[cfg(target_os = "ios")]
        {
            assert!(cap.supported);
            assert_eq!(cap.mode, "rate_match");
            assert_eq!(cap.backend.as_deref(), Some("ios-coreaudio-rate-match"));
        }
    }
}
