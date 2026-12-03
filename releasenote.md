## [v1.6.1] - 2026-12-03

### Highlights: iOS Support & Background AVPlayer, Audio Engine Overhaul (AutoEQ, ReplayGain, LRU Cache), Performance & Idle GPU/Battery Optimization, and Android Background Playback

### 📱 iOS & Android Mobile
* **iOS IPA Support & Background Audio**:
  * Added unsigned iOS `.ipa` build workflow (`aarch64-apple-ios`) with `AVAudioSessionCategoryPlayback`, interruption/headphone-disconnect handling, and `MPNowPlayingInfoCenter` / `MPRemoteCommandCenter` lock-screen controls.
  * Routed HTTP/HTTPS streams (including YouTube plugin tracks) to native iOS `AVPlayer` and re-asserted `AVAudioSession` on background/foreground transitions so audio keeps playing when minimized or screen-locked.
* **Android Background & Scroll Performance**:
  * Added `WAKE_LOCK` and `AudioFocus` handling plus background WebView keep-alive so Android playback continues reliably when the screen turns off.
  * Added `html.platform-android` optimizations: disabled scroll-time `backdrop-filter` blur on mobile overlays/sticky headers, capped skin canvas DPR to `1.5`, and added `decoding="async"` to cover images.
* **Mobile UX**:
  * Added vertical drag-to-dismiss gestures on mobile bottom-sheet modals and stacked plugin category filter chips cleanly above sort controls on narrow screens.

### ⚡ Performance & Resource Management
* **Startup IPC, SQLite & Threading**:
  * Added `get_library_summary` to avoid full-library IPC dumps on startup, added 5 SQLite indexes (`idx_tracks_sort_disc`, `idx_tracks_path_nocase`, `idx_tracks_album_order`, `idx_albums_name`, `idx_playlists_folder_path`), narrowed scan DB locks to per-batch commits, reused shared `reqwest::Client` pools, and moved the 2.5s audio device watcher off the audio command thread.
* **Minimized Window & Idle Power**:
  * Tracked native window minimize and `document.hidden` state to pause infinite CSS animations (`html.window-frozen`), suspend `requestAnimationFrame` progress/visualizer loops, gate inspector/stats telemetry polling, and revoke HTML5 raw `blob:` URLs on track switch/stop.
  * Persisted artist picture lookup caches across restarts.

### 🎧 Audio & Playback
* **v1.6.0 Audio Engine & DSP**:
  * Added DAC auto-detect with fallback warnings, 24-band AutoEQ, EBU R128 ReplayGain, HTML5 local crossfade support, and LRU audio cache limits with configurable settings UI.
  * Hardened rapid track skipping, mixed native/stream routing, stale `local_src` recovery, queue-end backend stop, and format/bitrate inference & persistence for YouTube and plugin streams.

### 🎨 UI, Plugins & Security
* **UI & Marketplace Polish**:
  * Refined `RightInspectorDock` Now Playing hierarchy, quick actions, output specs, and cover preload transitions; pixel-aligned grid cards, unclipped hover shadows, and upgraded settings link controls.
  * Prioritized curated/verified plugins, added compact 2-column mobile grid layout, and persisted dismissed plugin update notifications.
* **Server Compatibility & Security**:
  * Improved `audion-server-docker` compatibility (lyrics, SSE updates, controls), added SSRF redirect protection in `proxy_fetch`, plugin archive path traversal validation, and log token redaction.
