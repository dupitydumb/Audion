## [v1.6.2] - 2026-12-04

### Highlights: Unified Native `rodio` Playback Across All Platforms (No More HTML5 Audio Unless Native Is Unavailable), Streaming via `stream-download`, iOS Folder Scanning, Unified Mobile Bottom Sheets, and UI/UX Consistency

### 🔄 New Audio Workflow — 100% Native `rodio` First
Audion now runs **entirely on the native Rust `rodio` audio engine** across Desktop, Android, and iOS for both local files and streaming tracks. **HTML5 / WebView audio is no longer used** unless native playback is unavailable (live manifest streams, unsupported codec fallback, or manual Compatibility Mode).

```
Track Source (Local File / Audion Server / Subsonic / YouTube / Plugin Stream)
   │
   ├─► Native `rodio` Pipeline (Primary Engine on All Platforms)
   │      ├─► Local File ──────────┐
   │      └─► HTTP(S) Stream ──► `stream-download` (`TempStorageProvider` + disk cache)
   │                               │
   │                               ▼
   │                 `SymphoniaSource` / `OpusSource`
   │                               │
   │                               ▼
   │         `GatedSource` Slots + `SharedClock` + `DecisionThread`
   │             (sample-accurate gapless & equal-power crossfade)
   │                               │
   │                               ▼
   │             `EqSource` + `LimiterSource` + ReplayGain
   │             (bypassed in WASAPI Exclusive Mode)
   │                               │
   │                               ▼
   │                       Audio Output Device
   │
   └─► HTML5 / AVPlayer Fallback (Only When Native Is Unavailable)
          • Unsupported native codec profile (per-track automatic fallback)
          • Live radio / manifest streams (.m3u8, .m3u, .pls, .mpd)
          • Repeated native failures or manual Compatibility Mode
```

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
  * Added per-track HTML5/AVPlayer fallback (`fallbackCurrentTrackToHtml5`) when native decoding rejects unsupported codec profiles (e.g., complex AAC), keeping metadata, duration ticker, play-history/scrobble timing, and native stop state in sync across track transitions.
  * Attached matching YouTube client `User-Agent` headers in `stream_source` for `googlevideo.com` streams, forwarded download options (`forDownload`) to stream providers, and guarded all playback and preload paths against falling back to short preview URLs.
  * Bounded consecutive playback error skips (`trySkipOnPlaybackError`) to prevent queue cascade-skipping on network/offline failures, and gated Windows Jump List updates behind `isWindows()`.

### 📱 iOS & Mobile Experience
* **iOS Background Playback, Downloads & Lyrics Polish**:
  * Added iOS `UIBackgroundTask` lifecycle handling (`ios_audio.m`) and eager plugin stream preloading for uninterrupted background playback, set iOS default downloads to `appDataDir/Downloads`, and hid the iOS WebKit text caret on tapped fullscreen lyric lines.
* **iOS Native Folder Picker & Security-Scoped Scanning**:
  * Added native `UIDocumentPickerViewController` (`UTTypeFolder`) integration with persistent security-scoped bookmarks so users can pick, scan, rescan, and play local music folders on iOS across app restarts.
* **Unified Bottom Sheets & Directional Animations**:
  * Standardized mobile `QueuePanel`, `ConnectPanel`, `MetadataModal`, `PluginUpdateDialog`, `UpdatePopup`, `LoginModal`, `LyricCardModal`, `PlaylistImportModal`, `StatsForNerdsModal`, `PluginManager`, `ContextMenu`, and `FullScreenMobileBottomSheet` onto the shared `.mobile-menu-backdrop` / `.mobile-menu-sheet` shell with drag-to-dismiss (`sheetDragDismiss`) and symmetric vertical enter/exit transitions.
  * Aligned mobile `FullScreenPlayer` exit animations, drag-dismiss behavior, and `ContextMenu` inline submenus with their icon directions; added horizontal drag feedback on `MobileMiniPlayer` swipe-to-skip and kept `LyricsPanel` full-screen on mobile.
* **Mobile Fullscreen Lyrics & Layout**:
  * Fixed fullscreen mobile lyrics scrolling and auto-scroll on iOS by constraining `.mobile-lyrics-wrapper` as a flex column, configuring `gestureGuard` to target `.lyrics-content`, and resetting active-line tracking on track changes.
  * Eliminated double top bars on mobile Home and detail views, added `--bottom-chrome-inset` + safe-area clearance on `MobileHome` and `Settings`, and enforced 44px touch targets across mobile navigation and sidebar controls.

### 🎨 UI Consistency, Player Controls & Accessibility
* **Design Tokens & Theme Contrast**:
  * Synced dark/light text contrast tokens in `theme.ts` with `app.css`, fixed undefined CSS variables across settings/sidebar/inspector, unified modal backdrops (`--backdrop-modal`) and popover surfaces, and fixed light-mode contrast in `ConnectPanel`, `QueuePanel`, `LyricsPanel`, and accent buttons (`--text-on-accent`).
* **Player Controls & Safety**:
  * Fixed duplicate repeat-"1" badges, added local seek drag-preview with commit-on-release and floating time tooltips in fullscreen, restored `lastNonZeroVolume` on unmute, added mobile fullscreen lyrics source switching/retry, and added Sleep Timer Fade Out parity in the fullscreen bottom sheet.
  * Added confirmation prompts before clearing the upcoming queue, blocked backdrop/drag-dismiss during plugin installation, prevented accidental `Enter` confirmation on destructive dialogs, and added `aria-label`, `title`, and `:focus-visible` rings across controls and views.
  * Clamped error toast messages (160-char truncation + mobile 3-line clamp) so long errors never fill the screen, silenced noisy Apple Music lyric warning/error logs, and added a Developer Mode **Logs** settings category to inspect live console errors and backend log files on-device.
