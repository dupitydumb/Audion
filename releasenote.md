## Audion v1.6.3

Your listening history now follows you across all your devices. This release also adds email sign-in, a built-in Subsonic library, a redesigned Discover page, a new Wrapped, Smart Shuffle, and the Braun Hi-Fi skin.

> **Upgrade note for self-hosters:** Update your Audion Server before or at the same time as the app. Listening history sync needs the new server version.

### New Features

**Accounts and sync**
- Sign in with email and password, in addition to Google and other accounts.
- Changes now sync to your other devices in real time.
- Listening history (top tracks, albums, artists, recently played, total listening time) now includes plays from all your devices. Late-syncing devices are counted in the correct month, and plays are never counted twice.

**Library and Discover**
- Subsonic albums, artists, and tracks can now be browsed, streamed, and downloaded directly in your library, with two-way sync.
- New Server Hub shows your Subsonic connection status and remembers your settings.
- Discover is now a built-in page instead of an embedded web page.
- New "All" tab in the mobile Library shows recently played tracks, albums, artists, and playlists.

**Playback**
- Smart Shuffle (optional, off by default): turn it on in Settings > Playback. It favors songs you play often, finish, played recently, or liked, and avoids playing the same artist back to back.
- AutoEQ (`.txt`) presets can now be exported as well as imported.

**Customization**
- New Braun Hi-Fi skin with a floating hardware-style player, tape-reel album art, slider-style scrubbers, and four color schemes (Light, Charcoal, Black, Olive).
- Redesigned Wrapped with story-style slides, animated numbers, and a share-card creator.
- New Listening Insights widget on Home with time ranges, top artist, hourly listening chart, and top tracks. Hidden by default.

**Plugins**
- Plugins can now edit track metadata.
- Plugin Marketplace now shows category counts and can sort by Recently Updated or Newest.

### Improvements

- Redesigned mobile Album, Artist, Playlist, and Liked Songs pages with a shared layout.
- Redesigned mobile Discover with search and provider selection on one row and larger tabs.
- Larger tap targets, sorting, and fast scrolling in the mobile Library.
- Redesigned desktop Settings with categories on the left and options on the right.
- Cleaner Skins & Themes page with Installed and Community tabs and advanced options collapsed.
- Polished Equalizer and Sound settings, including a scrollable band selector and touch-friendly sliders on mobile.
- Deeper dark theme, a default accent color that matches the Audion logo, and tidier player bar spacing.
- Sort order is now remembered for each list (Library, Liked Songs, playlists, albums, artists), even after restarting. Albums and artists keep their own order, so sorting Songs no longer changes an album's track order.
- Sorting controls added to Albums and Artists on desktop.
- Clearer sync status with a new Offline state showing queued changes, a pending badge that stays visible on errors, and live "Last synced" labels. Tap an error to see what went wrong before it retries. Sync status now also appears at the top of the mobile app.
- Safer file deletion: deleted tracks and albums now go to the Trash / Recycle Bin. The confirmation shows the file path (or track count), "Cancel" is selected by default, and a new "Remove from Library Only" option keeps the file on your device.
- More reliable plugin and YouTube streaming, with one automatic retry before falling back to the backup player.
- Added diagnostic logs that record why a stream switched to the backup player.

### Bug Fixes

- Fixed the sleep timer not stopping music on time when the app is in the background (iOS and mobile).
- Fixed music resuming with a running timer but no sound after a long pause, device sleep, or Bluetooth disconnect.
- Fixed silent playback with a running timer or spinner when switching between players.
- Fixed streams getting stuck on the backup player instead of returning to the main player.
- Fixed streams that failed with the equalizer on (such as some YouTube streams). If the equalizer can't be used on a stream, you'll now see a short notice.
- Fixed a sync loop that kept running with nothing to sync.
- Fixed sign-in sessions not refreshing reliably.
- Fixed streams being blocked by some servers.
- Fixed the mobile playlist `⋮` menu appearing off-screen. It now opens from the bottom of the screen.
- Fixed context menus running off the screen.
- Fixed scrolling song titles not looping in mobile fullscreen.
- Fixed missing or unstyled icons.
- Fixed button alignment in Community & Resources.
- Fixed the search clear button alignment in Discover.

---

## Audion v1.6.3-10

### Playback Fixes (Cross-platform)

**Crossfade & Gapless**
- Fixed crossfade curve options: added Linear, Logarithmic, and S-curve modes (Settings → Playback → Crossfade curve)
- Fixed gapless playback across sample rate changes (44.1↔48↔96 kHz) — now resamples during preload instead of skipping
- Fixed iOS streams: crossfade disabled with notice (AVPlayer hard-cuts); local files still crossfade via HTML5
- Fixed crossfade generation desync — Rust DecisionThread is now single source of truth for queue navigation

**Automix (Bass Handoff)**
- Ported Automix to HTML5/WebAudio backend — frequency-selective bass handoff now works on all platforms
- Added Automix intensity slider (0–100%) for both native and HTML5 backends

**Smart Shuffle**
- Enabled Smart Shuffle on all platforms (web, iOS, Android) — no longer Tauri-only
- Removed 300ms timeout for affinity lookup; uses fast Rust batch query

**Stream Resilience**
- Unified StreamFallbackManager with exponential backoff (1s → 2s → 4s → 8s, capped at 10s, max 3 retries)
- Fixed aggressive fallback skipping (was MAX=2 consecutive errors); now tolerates transient network issues

**Shuffle Persistence**
- Shuffle order (`shuffledIndices`, `shuffledIndex`) now persists across app restarts via localStorage

### Platform-Specific Fixes

**Android**
- Native backend wiring complete — AAudio/AAudio via cpal now initializes correctly
- Audio focus handling: gain/loss/duck (phone calls, navigation, notifications)

**iOS**
- AVQueuePlayer auto-advance works for streams; crossfade disabled with toast notice
- Local files still support crossfade via HTML5 path

**Linux**
- PipeWire device enumeration and fallback rank 0 (highest priority) confirmed working

**Windows/macOS**
- Native crossfade curves (Linear/Log/S-curve) applied correctly
- Exclusive mode (WASAPI/CoreAudio) respects crossfade curve setting

### Internal / Infrastructure
- Fixed `load_next()` generation parameter mismatch across DecisionThread, Directive, Engine, Worker
- Fixed `promote_next_to_current()` to return outgoing slot for proper crossfade state
- Fixed crossfade curve test expectations (frame-based progress calculations)
- Added `audio_set_crossfade_curve` Tauri command
- Stream fallback state survives app restart
- BufferProgress events already implemented for native streams

---

*This release incorporates all fixes from the comprehensive audio feature audit across iOS, Android, Windows, Linux, and Web.*