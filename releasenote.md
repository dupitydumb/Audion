## Audion v1.6.4

Streaming tracks from YouTube and other plugins now start playing right away instead of waiting for the full song to finish downloading, and the download progress bar in the player stays accurate.

### Bug Fixes

- Fixed streaming tracks (such as YouTube and plugin streams) staying stuck on loading until the entire song finished downloading before playback began.
- Fixed the player bar's download progress indicator resetting to zero and restarting as soon as playback started because the next track's preload was sharing the same progress bar.
- Fixed Opus streams (such as YouTube WebM audio) being downloaded twice before playing.
- Fixed the download progress bar jumping to 100% early while reading stream metadata or seeking.
- Fixed fast-loading and cached streams occasionally staying stuck in a loading state after playback had already started.

### Mobile & UI Improvements

- **Native Gestures & Motion**: Improved Full-Screen Player drag-to-dismiss with a unified sheet background, reactive scrim, and rounded top corners; added velocity-aware horizontal artwork swipe-to-skip; added iOS left-edge swipe-back navigation; and improved scrollable bottom-sheet drag and scrollable mobile context submenus.
- **Haptic Feedback**: Added cross-platform tactile feedback (with reduced-motion support) across playback controls, swipe thresholds, long-press, bottom navigation, and context menus.
- **Navigation & Shortcuts**: Added a Search shortcut and pull-to-refresh rescan on Mobile Home, moved Add Folder/Rescan into a header actions menu, made quick-access chips a single scrollable row, added active-tab re-tap to pop Library views or scroll to top, and added horizontal swipe between Library sub-tabs with semantic view transitions and auto-collapsing top bar.
- **Visual Polish & Accessibility**: Compacted mobile nav/mini-player chrome, unified light-mode violet accents and `--text-on-accent` contrast, added platform-tuned surface tokens and scoped reduced-effects mode (`$lowPowerVisuals`), added an iOS-safe CSS fallback for the mesh gradient background, raised touch targets to `44px` minimum, and restored pinch-to-zoom accessibility.

### Stats for Nerds & Audio Telemetry

- **Plain-English Quality Verdict & Tips**: Redesigned the Stats for Nerds HUD with a clear quality verdict (*Bit-Perfect*, *Lossless*, *Processed*, or fallback warning), plain-English explanations for active DSP/resampling/output modes, and one-click Copy Diagnostics export.
- **Audio Settings Deep-Links**: Added quick-action links on signal notes to jump directly to the relevant Audio or Playback setting (Exclusive Mode, Output Device, Equalizer, ReplayGain, Limiter, Crossfade, Skip Silence, Automix) with automatic scroll and highlight feedback.
- **Richer Engine & Stream Telemetry**: Extended the native Rust audio engine and signal chain with structured reason codes, container format, derived bitrate, file/stream byte size, sanitized stream host, live stream buffer percentage, channel layout, EQ band/preamp telemetry, and external DAC/transport badges, paired with a collapsible technical signal-path accordion and tabular-numeral specification grid.

### Mobile Direct & Exclusive USB DAC Audio

- **Android 14+ Bit-Perfect USB DAC Output**: Added native `MIXER_BEHAVIOR_BIT_PERFECT` USB DAC support using a dedicated USB-bound `AudioTrack` sink over JNI, bypassing Android's system mixer, resampler, DSP, and system volume scaling (Android 13 and older gracefully report the OS requirement).
- **iOS USB DAC Sample-Rate Matching**: Added best-effort CoreAudio / `AVAudioSession` sample-rate matching for connected USB DACs, explicitly labeled **Non-exclusive** (`Lossless (Rate-Matched)`) in Audio Settings and Stats for Nerds so users see truthful signal-chain telemetry.
- **Automatic Route-Change Suspension & Recovery**: Added native USB DAC attach/detach and route-change observers on Android and iOS that automatically suspend exclusive/rate-matched mode when switching to speakers or Bluetooth and reacquire it when a USB DAC reconnects.
