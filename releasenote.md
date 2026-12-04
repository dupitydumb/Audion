## [v1.6.2] - 2026-12-04

### Highlights: New Gated-Mixer Audio Engine & Unified Native Streaming (`rodio` + `stream-download`), iOS Folder Scanning, and Mobile UI/Lyrics Polish

### 🎧 New Audio Playback Architecture
* **Gated Dual-Track Mixer & Frame-Accurate `SharedClock`**:
  * Rebuilt native playback around a single `rodio::mixer::Mixer` and `ClockAdvancingSource` (`SharedClock`) where every rendered sample drives timing, position, seek, and transition scheduling.
  * Replaced separate overlapping output streams with `GatedSource` slots and a unified `DecisionThread` that schedules sample-accurate gapless transitions (`crossfade_seconds = 0`) and equal-power crossfade ramps (`fade_in_gain` / `fade_out_gain`) for both automatic and manual skips.
  * Stream-wide `EqSource` and `LimiterSource` wrap the summed mixer output so EQ and limiting stay seamless across crossfades; WASAPI exclusive mode bypasses EQ, limiter, resampling, and crossfade for bit-pure output.
  * Seamless live output device switching preserves exact playback frame position—including active mid-crossfade envelopes—when moving between audio devices.
* **Unified Native Progressive Streaming (`stream-download`)**:
  * Routed progressive HTTP/HTTPS streams—including Audion Server, Subsonic, YouTube, and plugin/catalog streams—through `stream-download` (`reqwest-rustls` + `TempStorageProvider`) into the same Rust `SymphoniaSource` / `OpusSource` + DSP pipeline as local files on Windows, macOS, Linux, Android, and iOS.
  * Skipped unnecessary JS `blob:` proxying when native audio is active (and unwrapped `api.fetchBlob` URLs back to direct HTTP(S)), while keeping live radio and manifest streams (`.m3u`, `.m3u8`, `.pls`, `.mpd`) on HTML5 / `AVPlayer`.
  * Added streaming buffer progress events (`BufferProgress`) and one-shot disk cache persistence for completed streams.

### 📱 iOS & Mobile Fixes
* **iOS Native Folder Picker & Security-Scoped Scanning**:
  * Added native `UIDocumentPickerViewController` (`UTTypeFolder`) integration with persistent security-scoped bookmarks so users can pick, scan, rescan, and play local music folders on iOS across app restarts.
* **Mobile Fullscreen Lyrics & Layout**:
  * Fixed fullscreen mobile lyrics scrolling and auto-scroll on iOS by constraining `.mobile-lyrics-wrapper` as a flex column, configuring `gestureGuard` to target `.lyrics-content`, and resetting active-line tracking on track changes.
  * Redesigned mobile layouts, safe-area sheets, long-press context menus, and 44px touch targets across all views.
