## [v1.6.3-5] - 2026-12-11

### 📱 Mobile Library, Detail Pages & Discover Redesign
- **New Library "All" tab & recent play contexts:** Mobile Library now includes an **All** tab alongside Tracks, Albums, Artists, Playlists, and Liked Songs, surfacing recently played tracks, albums, artists, and playlists, plus improved 44px tap targets, sorting, and fast-scroll.
- **Redesigned mobile detail pages:** Unified the mobile hero header, action strip, and empty states across **Album**, **Artist**, **Playlist**, and **Liked Songs** pages.
- **Redesigned mobile Discover:** Consolidated the search bar and provider selector onto a single row, hid duplicate headers, added 44px underline tabs, simplified breadcrumbs, and fixed search clear-button alignment.
- **Mobile playlist options modal:** Tapping the more-options (`⋮`) button on Playlist detail pages on mobile now opens the bottom-sheet modal instead of an off-screen dropdown.

### ⏱️ Background Sleep Timer Fix (iOS / Mobile)
- **Reliable background expiry:** Duration sleep timers now arm a native Rust deadline (`sleep_timer_arm` / `sleep_timer_cancel`) that pauses native and iOS `AVPlayer` playback on schedule even when the WebView is frozen in the background, and syncs state on wake.

### 🖥️ Desktop UI, Settings & Visual Polish
- **Two-pane desktop Settings:** Combined grouped category cards in the left navigation pane with a left-aligned content pane, unified search input styling, lighter row dividers, and hover-only card borders.
- **Equalizer & Sound settings polish:** Styled the Sound **Save for Device** and **Configure** EQ buttons cleanly on desktop and mobile; added a scrollable band selector chip strip, full-height desktop graph layout, touch-friendly mobile filter pills/sliders, and **AutoEQ (`.txt`) export** alongside import.
- **Depth, accent & PlayerBar polish:** Stepped dark surfaces across sidebar, content, and cards; aligned the default accent (`#6C5CE7`) with the Audion logo; unified search input corner radii; fixed **Community & Resources** button grid alignment; and added `12px` PlayerBar padding with `6px` album art corners.

### 🔀 Smart Shuffle
- **Listening-history-weighted shuffle:** Added an opt-in **Smart Shuffle** toggle under **Settings → Playback** (off by default) that weights shuffle order by listening history (play count, completion rate, recency, and liked status) while spacing consecutive tracks by the same artist across queues of 5+ tracks (`get_track_affinity` backend command + async 300ms upgrade).

### 🎨 Skins & Themes Polish + Braun Hi-Fi Showcase Skin
- **De-crowded Skins & Themes UI:** Reorganized **Settings → Skins & Themes** into a header bar (`Open Skins Folder`, `Import`, `Skin Studio`), a dedicated Active Skin card, **Installed / Community** segmented tabs with streamlined skin cards, and a collapsible **Advanced & Custom Styles** group.
- **Braun Hi-Fi showcase skin (`braun-hifi`):** Added a third official bundled showcase skin featuring a floating hardware player deck, framed desktop panels, circular tape-reel album art, calibrated fader scrubbers, 4 light/dark hex schemes (`Light`, `Charcoal`, `Black`, `Olive`), an accent- and theme-reactive canvas effect, and deterministic `skin.ini` scheme ordering.

### 📊 Listening Insights, Plugins & UI Fixes
- **Redesigned Home Listening Insights widget:** Added time-range controls, period deltas, sparklines, a bento Top Artist card, hourly listening chart, and ranked Top Tracks (hidden by default on Home).
- **Plugins, grid sorting & UI fixes:** Expanded the Plugin API to allow editing track metadata; added category counts and **Recently Updated / Newest** sorting (defaulting to Recently Updated) to the Plugin Marketplace; added desktop sorting controls to **Albums** and **Artists**; fixed overflowing context submenus by flipping inward; and fixed mobile fullscreen marquee looping and missing/unstyled icons.

---

## [v1.6.3-4] - 2026-12-11

### 🔊 Native-First Plugin & YouTube Stream Playback
- **Forwarded plugin stream headers to native HTTP playback:** Plugin-supplied HTTP headers (`User-Agent`, `Referer`, `Origin`, etc.) are now registered with the native Rust stream opener (`audio_register_stream_headers`) before `audio_play` and `audio_preload`, preventing CDN `403` rejections when a stream plugin falls back across InnerTube clients.
- **Completed YouTube InnerTube User-Agent fallback table:** `stream_source.rs` now infers matching User-Agents for `TVHTML5`, `TVHTML5_SIMPLY_EMBEDDED_PLAYER`, `WEB_REMIX`, `WEB_EMBEDDED_PLAYER`, `WEB`, and `ANDROID_VR` in addition to `IOS`, `ANDROID_MUSIC`, and `ANDROID`.
- **Single refresh-and-retry before HTML5 fallback:** On synchronous or asynchronous native HTTP/stream/probe failures, Audion now re-resolves the stream once with `forceRefresh: true` and retries on the native engine before falling back to HTML5.
- **Stream fallback diagnostics:** Added structured fallback logging (`[Player][fallback]`) and `window.__audionFallbackStats` to record the exact reason whenever a stream routes to HTML5.

---

## [v1.6.3-3] - 2026-12-11

### 🗑️ Safe Track & Album File Deletion
- **Moved deleted files to Trash / Recycle Bin:** Deleting a local track or album now moves the audio file(s) to the system Trash / Recycle Bin after validating that the path is inside a configured music folder, and cleans up cover files and empty albums.
- **Prevented accidental deletion:** The confirmation dialog now shows the file path (or track count), defaults focus to **Cancel** (blocking Enter-to-confirm on destructive actions), and offers a **Remove from Library Only** option alongside **Move to Trash**.
- **Playback cleanup:** Stops active playback and removes deleted tracks from the queue before trashing files so open file handles don't block deletion.

### 🔊 Native Playback: No Sound After Long Pause
- **Fixed silent resume after a long idle:** Resuming native playback after the app sat paused or in the background for a long time (sleep/wake, Bluetooth idle, device reset, iOS session deactivated) could run the progress timer with no audio. The output stream is now reopened on resume when it errored or has been paused for 60 seconds or more, keeping the track, position and settings.
- **Output stream errors are tracked:** The audio backend's stream errors are now recorded instead of only logged, so a dead stream is detected on the next resume.
- **iOS:** The audio session is re-activated on resume.

---

## [v1.6.3-2] - 2026-12-09

### ☁️ Sync Fixes
- **Fixed infinite 0-change sync loop:** Sync queue entries that have exceeded `MAX_RETRY_COUNT` are no longer counted toward `pending_changes` in `get_sync_status`, preventing automatic real-time sync from repeatedly triggering 0-change `/sync/push` and `/sync/history` requests every 2 seconds.

---

## [v1.6.3-1] - 2026-12-09

### 🔊 Unified Native Playback Fixes
- **Fixed HTML5 → Native transition desync:** Native streams now wait for the Rust audio engine to actually schedule and start audio output before advancing the progress timer and clearing the loading indicator, preventing silent playback with a running timer/spinner.
- **Fixed HTML5 preload stickiness:** When unified native playback is enabled on desktop/Android, HTML5 no longer preloads the next stream or swaps into preloaded HTML5 tracks on track end, returning playback to the native engine automatically.
- **Improved stream routing diagnostics:** Added clear logging when a stream routes to HTML5 so fallback reasons are immediately visible.

---

## [v1.6.3] - 2026-12-08

**Your listening history now follows you across devices.** This release also adds email/password sign-in, a native Subsonic library and Discover view, a redesigned Wrapped, and fixes for EQ playback on CORS-restricted streams.

> ⚠️ **Self-hosting?** Play-history sync requires the matching Audion Server update (new `/sync/history` route and `play_history.seq` migration). Update your server before or alongside the app.

### 🎵 Play History & Stats, Synced Everywhere
- Top Tracks, Albums and Artists, Recently Played, Continue Listening and total listening time now include plays from **every device on your account**.
- Plays from a device that syncs late still land in the correct month in your stats.
- Tracks you don't have locally appear as metadata-only placeholders, so album stats stay complete.
- No double-counting: re-syncs, full syncs and cursor resets are all deduplicated, including plays recorded before this update.
- History sync is non-fatal. If it fails, your library sync still completes.

### 🔐 Accounts & Real-Time Sync
- **New:** sign in with email and password, alongside OAuth. Includes a two-step login modal and a handoff to the web portal for account management.
- **New:** changes now sync between your devices in real time.
- **Fixed:** token refresh now works across all server response formats (`token`, `access_token`, `refreshToken`).
- **Fixed:** pull-only syncs no longer send an unnecessary idempotency key.

### 🎧 Subsonic, Built Into Your Library
- Browse Subsonic albums, artists and tracks directly in the native library, and stream or download with the existing player.
- Your server and local library stay in two-way sync.
- New **Server Hub** shows connection status at a glance and saves your connection preferences automatically.

### 🧭 Native Discover
Discover is now a native view rather than an embedded page, so navigation and playback feel consistent with the rest of the app.

### 🎞️ Wrapped, Redesigned
Story-style slides, a kinetic-numbers bento layout, and a share-card studio for exporting your recap.

### 🎚️ EQ + Plugin Streams: No More CORS Failures
- Streams that don't send CORS headers (such as YouTube `googlevideo` redirects) now play with EQ enabled instead of failing.
- Known problem hosts skip the WebAudio graph from the start. Unknown hosts get one automatic retry, are remembered for the session, and show a single "EQ bypassed for this stream" notice.
- Stale preload errors are ignored, and superseded preloads no longer create duplicate timeouts.

### ↕️ Sorting That Sticks
- Sort field and direction are remembered per list (Library, Liked Songs, playlists, albums, artists) across tab switches and restarts, on desktop and mobile.
- Albums and artists keep their own sort order, so sorting Songs no longer changes an album's track order.

### ☁️ Clearer Sync Status
- New explicit **Offline** state showing how many changes are queued.
- Pending badge stays visible on errors and caps at `99+`. "Last synced" labels update live.
- Clicking an errored indicator shows the failure as a toast before retrying.
- Keyboard-accessible with proper labels.
- Now visible in the top bar and Home header on mobile, not just the desktop sidebar.

### 🛠️ Under the Hood
- New Audion Server play-history endpoint with a server-generated `seq` cursor, a `(user_id, seq)` index, payload validation, and real-time notifications for history-only pushes.
- Expanded server test coverage for track-hash handling, sync queue coalescing and error partitioning.
