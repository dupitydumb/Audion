## Audion v1.6.5

**Highlights:** A rebuilt **self-healing native Rust audio engine** with lock-free PCM buffering, **native HLS (`.m3u8`) & live ICY radio**, **native playback speed/balance/mono DSP**, **macOS CoreAudio Exclusive (Hog) Mode**, and **`.cue` sheet virtual tracks**; new **Smart Playlists**, **SQLite-backed Folder Browser**, **Genres & Years**, **Batch Metadata Editing**, **AutoEQ presets**, **Saved Queues**, and **Library Backup & Restore**; plus a 4-part **performance overhaul** (lazy code-splitting, 300 px thumbnail cache, low-power visual mode) and **Apple Music-style mobile transitions**.

---

### Next-Generation Native Audio Engine

- **Self-Healing Streaming & Live Output Hotplug**: Added a 64-error decode guard to stop corrupt files or bad frames from spinning forever, a 12-second stall watchdog with automatic mid-stream URL refresh (`401`/`403`/`410` recovery that resumes seamlessly at your current position), and live Windows shared-mode device hotplug detection so switching headphones or USB DACs automatically reopens playback without stopping your song.
- **Lock-Free 3-Second PCM Ring Buffer**: Decoupled audio decoding from the real-time mixer thread using a lock-free ring buffer with 500 ms high-water hysteresis and 64-sample fade-out/fade-in ramps, eliminating clicks and premature track skips during network dips.
- **Native Live Radio (ICY) & HLS (`.m3u8`) Playback**: Live Shoutcast/Icecast radio streams now play natively through Rust inside a bounded 4 MB circular buffer with automatic reconnects and live `StreamTitle` metadata updates. Multi-segment HLS `.m3u8` streams also decode natively in Rust so they get full EQ, DSP, and gapless support.
- **Native DSP Parity & AutoEQ Presets**: Brought **Playback Speed** (`0.5×–2.0×`), **Stereo Balance**, and **Mono Downmix** natively into the Rust audio engine with real-time signal-chain telemetry in Stats for Nerds, alongside built-in **AutoEQ** headphone presets.
- **macOS CoreAudio Exclusive (Hog) Mode**: Added native macOS hardware-exclusive output with automatic nominal sample-rate switching and clean release on stop.
- **`.cue` Sheet Virtual Tracks**: Scan and play multi-track `.cue` sheets (monolithic FLAC/WAV/APE albums) as individual tracks with accurate track metadata, bounded playback, and relative seeking—without duplicating the parent audio file.
- **Authoritative Playback State Machine & Stream Resolver**: Unified plugin stream resolution into a single cancellable resolver and added session-ID validation in Rust's playback FSM to prevent race conditions during rapid track skipping.

---

### Library Organization, Smart Playlists & Backup

- **Smart Playlists & Aura Covers**: Create dynamic rule-based playlists with live filtering, unified Smart Playlist cards, and auto-generated aura mesh covers.
- **SQLite-Backed Folder Browser**: Browse your music library directly by folder hierarchy using fast Rust/SQLite folder queries without hydrating the entire library into memory.
- **Genres & Years Browser**: Explore your collection through uniform media cards with auto-generated aura artwork.
- **Batch Metadata Editor**: Edit tags across multiple selected tracks—or an entire album, artist, or playlist—directly from context menus.
- **Library Backup & Restore + Auto-Organize**: Export and restore versioned library snapshots with dry-run previews (including mobile Web Share/clipboard export), plus desktop file auto-organization.
- **Saved Queues & Resume Positions**: Save and recall playback queues and preserve resume positions for long tracks and mixes.
- **Opt-In Internet Radio**: Browse and stream Internet Radio stations by enabling the opt-in toggle under **Settings → General** (with HTTPS/iOS stream filtering).

---

### Performance, Fullscreen & Mobile Polish

- **4-Part Performance Overhaul**: Code-split heavy views and modals for faster startup, moved Folder Browser queries to Rust/SQLite, added an on-disk 300 px downscaled grid thumbnail cache with batched IPC, trimmed scrolling/drawer `backdrop-filter` blur, and introduced **Low-Power Visual Mode** under **Settings → Appearance**.
- **Zero-Regression GPU & Animation Optimizations**: Baked mesh blur and saturation into the low-res `mesh-worker` using a 3-pass float Gaussian approximation with ordered dithering (eliminating full-viewport CSS blur passes and banding on desktop), switched mobile/lite orbs to `ellipse closest-side` multi-stop gradients to remove hard clip edges, removed redundant fullscreen `backdrop-filter` readbacks, moved PlayerBar/Fullscreen scrubbers and TrackList EQ bars (desktop & mobile) to compositor transforms, capped the visualizer and lyrics word-sweep repaints to 30 fps with an adaptive 50 ms / 250 ms playback clock, paused obscured desktop UI behind fullscreen, and replaced idle marquee `rAF` loops with timers.
- **Fullscreen Player Refinements**: Polished desktop and mobile fullscreen layouts, improved lyrics legibility and chrome customization, enhanced mobile animated mesh brightness/opacity controls, fixed artwork size/radius overrides, and respected reduced-motion vinyl spin.
- **Apple Music-Style Mobile Transitions & Settings Drill-Downs**: Rebuilt mobile navigation and Settings sub-page transitions with unified theme tokens, GPU compositing, and smoother virtualization.
- **Sidebar & Interface Cleanup**: Capped visible sidebar playlists to 10 by default with a **Show more / Show less** toggle, switched the sidebar `"Audion"` wordmark to a neutral text color with a refined `28×28` rounded logo, replaced the About card text placeholder with `/logo.png`, elevated `.btn-outline-compact` buttons in Settings cards, split desktop Appearance settings into 5 focused cards (putting Theme Mode & Accent Color first and un-collapsing the Layout subpage), unified icons across views, and removed the unused A-B loop bar control.
- **Desktop UX & Navigation Polish**: Added hover **Add to Playlist** and **Like** action icons to the desktop TrackList Title column, added right-click context menus for the playing track title and artist chips in the PlayerBar, displayed album release years on Album Grid cards and Album Detail headers, added desktop mouse side-button (Back/Forward) navigation, made long top-level desktop context menus (such as the Add to Playlist picker) scroll cleanly within the viewport without clipping submenus, gave the **Tags, Metadata & Cover Art** settings group roomier padding and a stacked AcoustID key input, and tuned the accent contrast cutoff (`--text-on-accent`) so `.play-btn` icons stay crisp on dark, mid-saturated, and light accents.
- **Complete Localization (i18n) Parity**: Added all missing translation keys across English, Spanish, French, and Russian (1,896 keys each), including Folder Browser, AcoustID metadata, Stats Advisor notes, context menus, and subscription prompts.

---

### Bug Fixes & Reliability

- **45+ Core Audio & Platform Fixes**: Hardened Windows WASAPI/SMTC, Linux ALSA, Android USB DAC/audio focus, iOS `AVAudioSession`, crossfade curves, seek coalescing, NaN/Inf DSP sanitization, and HTML5 fallback isolation, backed by a new automated chaos fault-injection test suite.
- **Ring Buffer End-of-Track Fix**: Deferred `TrackFinished` until the lock-free PCM ring buffer finishes draining, preventing early track skips while up to 3 seconds of decoded audio remain buffered.
- **Android MediaSession Double-Skip Fix**: Guarded `AudionLibraryBridge` JNI fallbacks in `MediaNotificationService` when the WebView is active, preventing duplicate next/previous skips and shuffle/repeat toggles from lock-screen and media controls.
- **Mobile Wi-Fi Transfer & QR Camera Permissions**: Added `NEARBY_WIFI_DEVICES` (`neverForLocation`) to Android and runtime permission prompts via `window.AndroidLanTransfer` for both nearby Wi-Fi discovery and camera QR scanning (complementing existing iOS `NSLocalNetworkUsageDescription`, `NSBonjourServices`, and `NSCameraUsageDescription` entries).
- **Play Store Build Compliance**: Guarded hosted subscription modals, trial upgrade nudges, and external web checkout links behind the `VITE_PLAYSTORE` build flag.
- **Artist & Folder View Fixes**: Fixed Artist page tab switching (`Albums` ↔ `All Songs` / `Info`) flashing for half a second, enabled scrolling in the Folder Browser track list, and escaped Windows backslash paths in SQLite folder queries.
- **Mixed-Library & Subsonic Stability**: Stabilized metadata enrichment across mixed local/streaming libraries, improved Subsonic parity, and derived Android `versionCode` properly from pre-release version numbers.
