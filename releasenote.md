## [v1.6.3] - 2026-12-08

### Highlights: Account-Wide Play History & Listening Stats, Subsonic Catalog in the Native Library, Email/Password Sync, Native Discover, CORS-Safe Plugin Playback with EQ, Persistent Tracklist Sorting, and a Smarter Sync Indicator

### 🎵 Play History & Listening Stats Sync Across Devices
* Plays recorded while signed in now carry a stable event ID and sync to Audion Server. Every delta and full sync pulls the new `GET /sync/history` endpoint with its own cursor, so **Top Tracks/Albums/Artists, Recently Played, Continue Listening and listening time now include plays from every device on the account.**
* Imported plays keep their original `playedAt`, so month-based stats land in the right month even when a device syncs later. Tracks that are not present locally are added as metadata-only placeholders, and album IDs are resolved so album stats stay complete.
* History is deduplicated by event ID plus a ±2-second content match for plays recorded before this update — re-pulls, full syncs and cursor resets never double-count.
* History pulls run after metadata sync and are non-fatal: a stats hiccup never fails a library sync. **Self-hosted servers need the matching Audion Server update (new `/sync/history` route and `play_history.seq` migration).**

### 🔐 Sync Accounts & Real-Time Updates
* Added email/password sign-in alongside OAuth, with a two-step login modal and web portal handoff for account management.
* Enabled real-time sync notifications between devices and fixed pull-only pushes sending an unnecessary idempotency key.
* Normalized refresh-token response aliases through shared helpers so `token`, `access_token` and `refreshToken` responses all rotate correctly, with the missing auth strings added.

### 🎧 Subsonic in the Native Library
* Integrated the Subsonic catalog into the native library: browse albums/artists/tracks natively, stream and download through the existing player, and keep the server and local library in two-way sync.
* Added a Server Hub with a connected-server status card and auto-saved connection preferences.

### 🧭 Discover, Natively
* Discover is now a native view instead of an embedded experience, keeping navigation and playback consistent with the rest of the app.

### 🎞️ Stats Wrapped Redesign
* Redesigned Wrapped with story-style slides, a kinetic-numbers bento layout and a share-card studio for exporting recap cards.

### 🎚️ Plugin Streams + EQ: No More CORS Failures
* Streams that never send CORS headers (such as YouTube `googlevideo` redirects) no longer fail preload or playback when EQ is enabled. Known CORS-hostile hosts bypass the WebAudio graph from the start instead of attempting a doomed request.
* Unknown hosts get one managed preload retry without CORS, are remembered for the session, and show a single "EQ bypassed for this stream" notice. Stale preload errors are ignored and superseded preloads can no longer install duplicate timeouts.

### ↕️ Tracklist Sorting Persists
* Sort field and direction are remembered per list — Library, Liked Songs, playlists, albums and artists — and restored after switching tabs, reopening a view or restarting the app, on desktop and mobile.
* Album and artist tracklists keep their own sort, so sorting Songs no longer changes how an album's track order is displayed.

### ☁️ Sync Status Indicator Improvements
* The indicator now shows an explicit **Offline** state with the queued-change count, keeps the pending badge visible on errors, caps the badge at `99+`, and refreshes relative "last synced" labels live.
* Clicking an errored indicator surfaces the failure as a toast before retrying, and the control is keyboard-accessible with proper labels.
* Mobile users now see the indicator in the top bar and on the Home header, not only in the desktop sidebar.

### 🛠️ Under the Hood
* Added the Audion Server play-history sync endpoint with a server-generated `seq` cursor, `(user_id, seq)` index, payload validation and real-time notifications for history-only pushes.
* Improved track-hash handling, sync queue coalescing and error partitioning coverage in the server test suite.
