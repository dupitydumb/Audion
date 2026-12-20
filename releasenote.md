## Audion v1.6.4-8

**Highlights:** Redesigned Homepage and Share Cards studio, added an on-demand audio spectrogram in Stats for Nerds, added one-click **Save to Library** on Discover, and improved reliability with automatic cover fallback on rate limits and view error boundaries.

### New Features

- **Homepage Redesign**: Added an Editorial Spotlight hero card, varied content shelves, and a dedicated **Top Artists** shelf with consistent heading hierarchy across desktop and mobile.
- **Share Cards Studio Redesign**: Redesigned the share composer for songs, albums, playlists, and lyrics with a cleaner studio layout, new *Vivid* and *Paper* presets, popular font choices, and customizable text color (including custom color picker).
- **Discover — Save to Library**: Added an inline row Save button (`+` / spinner / `✓`) on desktop and mobile plus a **Save to Library** / **In Library** context menu action across Discover Overview, Songs, Album, and Artist views (with reactive sync against already-saved catalog tracks and a non-sortable **Save** header on desktop).
- **On-Demand Audio Spectrogram**: Added a Spek-style audio spectrogram inside Stats for Nerds to visually inspect frequency content and verify lossless vs. lossy tracks.
- **Cover Fallback Cascade**: Added reactive metadata-provider and cover-source fallback (`cover-fallback.ts`) when external artwork or artist pictures fail (such as YouTube/Google CDN HTTP 429), automatically skipping rate-limited hosts and fetching alternate covers across `ArtistGrid`, `ArtistDetail`, `AlbumGrid`, `AlbumDetail`, `QueuePanel`, and `TrackList`.
- **Local Source Filter**: Added an option to filter/sort local tracks separately from plugin/streaming tracks.
- **Organized Context Menu Dropdowns**: Consolidated duplicate actions (such as Share Song, Share Lyrics, and Sleep Timer) into cleaner grouped dropdown submenus on both desktop and mobile.
- **Metadata Fixer Plugin (`v0.4.0`)**: Added **Fix Metadata** (track/album/artist) and **Edit Metadata** (single track) context menu actions, wired `writeToFile` and `metadata_json` (`genre`/`year`) support to `api.library.updateTrackMetadata`, aligned modal theming with Audion tokens, replaced plain glyphs with SVG icons and cover placeholders, moved the **Apply** action to a fixed bottom footer, eliminated checkbox flicker, and expanded History entries to show changed tracks and fields.

### Bug Fixes

- **Discover Album Enrichment**: Automatically enriches tracks from a provider's `'track'` search when its `'all'` search omits album names (fixing YouTube Music showing **Unknown Album** on the Discover **All** tab while showing the real album on the **Songs** tab).
- **Stability & Error Boundaries**: Prevented `each_key_duplicate` crashes across views (including `EqualizerEditor` and Discover) and added view-level `ErrorBoundary` fallbacks so rendering errors no longer crash playback or navigation.
- **Rate-Limited Artwork Recovery**: Added shared reactive artist picture caching, host cooldowns, and paced recovery for Google/YouTube CDN 429 errors without spamming duplicate requests.
- **Queue & Player Bar Layout**: Fixed Recently Played overlapping the Queue list, fixed player bar right controls overlapping duration, vertically centered track info in the player bar, and prevented artist-chip horizontal clipping from negative margins.
- **Mobile, Tablet & Landscape Polish**: Prevented lyrics scrolling from dismissing the fullscreen player on mobile, nested the mobile context menu cleanly inside its backdrop sheet container (fixing floating menus on small phones), and polished tablet/landscape bottom sheets, Stats for Nerds modal, and fullscreen player layout.
- **Signal Chain & Stats for Nerds**: Restyled Stats for Nerds to match Audion's theme and redesigned the Signal Chain panel with a continuous vertical rail that stays connected when expanded.
- **Search Results Polish**: Refined mobile and desktop search result layouts and artist cards.
- **Home Heading Alignment**: Aligned Top Artists and shelf section headings consistently on desktop and mobile.

---

## Audion v1.6.4

**Highlights:** Send and download local music & playlists directly between Audion devices over Wi-Fi (with QR code scanning on Android, iOS, and Desktop), and streaming tracks from YouTube and other plugins now start playing right away instead of waiting for the full song to finish downloading.

### Bug Fixes

- Fixed streaming tracks (such as YouTube and plugin streams) staying stuck on loading until the entire song finished downloading before playback began.
- Fixed the player bar's download progress indicator resetting to zero and restarting as soon as playback started because the next track's preload was sharing the same progress bar.
- Fixed Opus streams (such as YouTube WebM audio) being downloaded twice before playing.
- Fixed the download progress bar jumping to 100% early while reading stream metadata or seeking.
- Fixed fast-loading and cached streams occasionally staying stuck in a loading state after playback had already started.
- Fixed the Mobile Home top header crowding/truncating the greeting and fixed the overflow menu (`⋮`) button not opening on tap.
- Fixed the Stats for Nerds specification grid collapsing vertically (`Format & Codec` / `Resolution & Bitrate`) and resolved missing translation keys in the signal chain view.
- Fixed MusicBrainz API requests frequently returning HTTP 503 by adding a global 1.15 s rate-limit gate, automatic 503/429 backoff retries, and an in-memory TTL response cache (15 min for searches, 1 hour for details and Wikipedia summaries).
- Fixed external artwork and avatar URLs (such as `yt3.googleusercontent.com`) staying broken when rate-limited by showing the SVG placeholder immediately and automatically retrying in the background with exponential backoff.
- Fixed the mobile fullscreen player's compact lyrics preview card clipping the active lyric line vertically by letting the card size to its content instead of using a fixed height.
- Fixed the mobile fullscreen player's compact lyrics card overlapping the bottom action bar on iPhone, moved the audio quality badge into the track title row so it no longer overlaps the progress bar, and moved **Connect** out of the bottom bar into the `⋮` menu (keeping an active-device dot on `⋮`).
- Fixed shuffle playback from **Artist > All Tracks** (and other views on Tauri/iOS) queuing only a single or stale track by generating and syncing `shuffledIndices` consistently across JS, Rust, and `QueuePanel`, anchored `toggleShuffle` at the current track while preserving user-queued priority tracks, and added a **Play All** button alongside **Shuffle** in the mobile track list bar.
- Added an **All Files Access (`.nomedia` folders)** option in **Settings → Music Folders** on Android (plus zero-track `.nomedia` guidance during scans) so folders hidden from Android's MediaStore by `.nomedia` can be discovered and scanned.
- Redesigned the library scan progress overlay as a responsive, collapsible floating card anchored above the player bar on desktop and above the bottom navigation/mini-player on mobile, preventing it from overlapping the window titlebar or mobile navigation.
- Fixed Artist and Album grid sort selections resetting when switching pages by persisting them across navigation, and added a **Recently Modified** sort option to both grids.
- Fixed the remaining overlap between the mobile fullscreen player's compact lyrics card and the bottom action dock on iPhone 14, and added smooth portrait page transitions when switching to and from full-screen lyrics.
- Fixed the mobile context menu's expanded "Add to Playlist" submenu overlapping subsequent menu items by preventing flex-shrinking on mobile menu rows.
- Fixed desktop PiP (Dynamic Island) scroll-to-volume being hard to trigger by widening the Windows hit-test margin around the pill (`2px` → `8px`), switching to a non-passive window wheel listener, and ignoring horizontal/zero-delta scroll events.
- Replaced the **Stats for Nerds** button in the desktop PiP mini player with a persisted **Lyrics** toggle that expands the island to show a 3-line synced lyrics view (with click-to-seek) or scrollable unsynced lyrics while keeping compact mode minimal.
- Fixed extra empty top spacing on mobile views without a top title header (`AlbumDetail`, `ArtistDetail`, `LikedSongs`, `PlaylistDetail`, and `Settings`) caused by duplicate safe-area top padding.
- Added a **Save All** button to Discover Artist pages to save all top songs to the library at once (matching **Save Album** on Discover Album pages), and silenced per-track toast spam during batch saves.
- Fixed Settings rows with wide inline controls (such as USB DAC Sample-Rate Matching / Exclusive DAC Mode on mobile) squishing title and description text into a narrow column, and ensured all setting titles and sub-texts wrap cleanly across screen sizes and platforms.
- Disabled accidental pinch-to-zoom on mobile WebViews (Android and iOS).
- Added an **Offline Mode** toggle in **Settings → Privacy & Data** and a **Check for updates on startup** toggle in **Settings → About**, bundled the `Inter` UI font locally (removing Google Fonts network requests), skipped update checks for disabled plugins, prevented Home charts from fetching when hidden, and respected the MusicBrainz provider, cover auto-fetch, and lyrics auto-fetch toggles across album, artist, inspector, and recap views so Audion makes no unintended background internet connections.
- Fixed iOS playback stopping or playing only a single song instead of advancing through the queue after being idle or reopening the app by syncing the restored queue (with clamped `queueIndex`) to the Rust player engine on startup and resume, refreshing `AVQueuePlayer` next-track preloads on resume, observing failed/expired preloaded `AVPlayerItem`s, guarding `AVAudioSession` deactivation so it cannot interrupt active streams, routing interruption resume only to the backend that was playing, preserving native playback position when reopening a parked output stream, and removing the hardcoded `cachedPlaying = true` overwrite on iOS `TimeUpdate` events.

### Mobile & UI Improvements

- **Apple Music Skin Refinement**: Updated the built-in Apple Music skin (`Dark`, `Light`, `OLED Noir`, `Classical`, and `Apple Music Sing`) to inherit active scheme tokens across all views, added responsive fullscreen player, lyrics, home, mini-player, and navigation styling for Desktop, Tablet, Smart TV, and Mobile screens, and made the fluid mesh effect light-mode and reduced-motion aware.
- **Fullscreen Mobile Player Overhaul**: Redesigned the mobile fullscreen player with a symmetric 3-column top bar (`Close`, centered source title, `More`), a thumb-zone bottom action bar (`Lyrics`, `Queue`, with `Connect` in the `⋮` menu), a full-width scrubber with buffered progress track and floating seek-time tooltip, a translucent frosted-glass audio quality / Stats for Nerds badge (on both desktop and mobile fullscreen), a framed lyrics preview card, and a sticky mini track header with compact playback controls in portrait full-lyrics mode.
- **Share Song, Album & Playlist Cards**: Added shareable card composers for songs, albums, and playlists across both desktop and mobile (matching the Lyric Card's *Poster*, *Vinyl*, *Print*, and *Swiss* themes in `1:1` Square and `9:16` Story formats), complete with 2×2 playlist cover collages, customizable detail toggles (album/duration/audio format/track count/tracklist preview), and one-click Save, Copy, and Share actions.
- **Mobile Bottom Navbar Highlight**: Replaced the floating gray icon pill in the mobile bottom navigation bar with a sliding top accent indicator bar and accented active icon/label styling.
- **Custom Colors Polish (Desktop & Mobile)**: Refined Settings → Appearance → Custom Colors with checkerboard-backed color swatches, a visible opacity slider thumb, customized token count and reset buttons, aligned desktop rows, and a two-row mobile layout with larger touch targets and a full-width opacity slider.

- **Native Gestures & Motion**: Improved Full-Screen Player drag-to-dismiss with a unified sheet background, reactive scrim, and rounded top corners; added velocity-aware horizontal artwork swipe-to-skip; added iOS left-edge swipe-back navigation; and improved scrollable bottom-sheet drag and scrollable mobile context submenus.
- **Haptic Feedback**: Added cross-platform tactile feedback (with reduced-motion support) across playback controls, swipe thresholds, long-press, bottom navigation, and context menus.
- **Navigation & Shortcuts**: Added a Search shortcut and pull-to-refresh rescan on Mobile Home, moved Add Folder/Rescan into a header actions menu, made quick-access chips a single scrollable row, added active-tab re-tap to pop Library views or scroll to top, and added horizontal swipe between Library sub-tabs with semantic view transitions and auto-collapsing top bar.
- **Visual Polish & Accessibility**: Compacted mobile nav/mini-player chrome, unified light-mode violet accents and `--text-on-accent` contrast, added platform-tuned surface tokens and scoped reduced-effects mode (`$lowPowerVisuals`), added an iOS-safe CSS fallback for the mesh gradient background, and raised touch targets to `44px` minimum.

### Local Wi-Fi Music Transfer

- **Push & Pull/Sync Over LAN**: Transfer local tracks, albums, and playlists directly between Audion devices on the same Wi-Fi network (Desktop ↔ Android / iOS / Desktop) with no cloud upload required.
- **Discovery & Secure Pairing**: Supports automatic mDNS device discovery (`_audion-transfer._tcp.local.`), in-app **QR code scanning** (live camera + photo fallback on Android, iOS, and Desktop via `BarcodeDetector` / `jsqr`), `audion-lan://` pairing links, and manual IP + 6-digit PIN pairing (with 5-attempt lockout and scoped offer pull tokens).
- **Smart Import & Deduplication**: Streams audio files to disk with `.part` temp files and SHA-256 checksum verification, skips duplicates by `content_hash`, organizes into `Artist / Album / Track`, recreates synced playlists, registers custom destination folders so rescans keep transferred files, and imports tracks live into the library.
- **Cross-Platform Responsive UI**: Accessible from **Connect → Wi-Fi Music Transfer**, **Settings → Storage → Open Transfer**, and context menus (**Send to Device (Wi-Fi)** for tracks, multi-select, albums, and playlists) as a centered dialog on desktop and a swipe-dismissable bottom sheet on mobile.

### Stats for Nerds & Audio Telemetry

- **Plain-English Quality Verdict & Tips**: Redesigned the Stats for Nerds HUD with a clear quality verdict (*Bit-Perfect*, *Lossless*, *Processed*, or fallback warning), plain-English explanations for active DSP/resampling/output modes, and one-click Copy Diagnostics export.
- **Audio Settings Deep-Links**: Added quick-action links on signal notes to jump directly to the relevant Audio or Playback setting (Exclusive Mode, Output Device, Equalizer, ReplayGain, Limiter, Crossfade, Skip Silence, Automix) with automatic scroll and highlight feedback.
- **Richer Engine & Stream Telemetry**: Extended the native Rust audio engine and signal chain with structured reason codes, container format, derived bitrate, file/stream byte size, sanitized stream host, live stream buffer percentage, channel layout, EQ band/preamp telemetry, and external DAC/transport badges, paired with a collapsible technical signal-path accordion and tabular-numeral specification grid.
- **Improved Signal Chain UI**: Removed the Signal Notes & Tips card from Stats for Nerds in favor of a cleaner, expandable signal-path visualization with status-colored stage connectors, wrapping tabular-numeral metric tokens, and an `Expand all` / `Collapse` toggle.

### Mobile Direct & Exclusive USB DAC Audio

- **Android 14+ Bit-Perfect USB DAC Output**: Added native `MIXER_BEHAVIOR_BIT_PERFECT` USB DAC support using a dedicated USB-bound `AudioTrack` sink over JNI, bypassing Android's system mixer, resampler, DSP, and system volume scaling (Android 13 and older gracefully report the OS requirement).
- **iOS USB DAC Sample-Rate Matching**: Added best-effort CoreAudio / `AVAudioSession` sample-rate matching for connected USB DACs, explicitly labeled **Non-exclusive** (`Lossless (Rate-Matched)`) in Audio Settings and Stats for Nerds so users see truthful signal-chain telemetry.
- **Automatic Route-Change Suspension & Recovery**: Added native USB DAC attach/detach and route-change observers on Android and iOS that automatically suspend exclusive/rate-matched mode when switching to speakers or Bluetooth and reacquire it when a USB DAC reconnects.

### Plugins & Context Menus

- **Plugin Context Menu Slots (`ui:contextmenu`)**: Plugins can now register data-driven actions (`api.ui.registerContextMenuItem`) on right-click (desktop) and long-press (mobile) menus for tracks, albums, artists, playlists, and liked songs across Library, Search, Discover, Queue, Home, Sidebar, and the fullscreen player. Items receive a read-only entity snapshot with lazy `getTracks()`, use deterministic ordering with inline/submenu grouping caps (up to 3 inline, grouped per plugin beyond 3, overflow into **More plugins** above 5 rows), isolate errors cleanly, and hide/clean up automatically on disable or unload.
- **Shared Home Menus**: Updated Desktop Home's Top Songs and Top Albums menus to use the shared context menu builders so plugin actions appear consistently everywhere.
- **YouTube Music — Play Song Radio (`v2.0.7`)**: Added a **Play Song Radio** context menu action to the YouTube Music plugin that immediately plays the selected song (local or streaming) and fills the queue with similar YouTube Music recommendations.
