## Audion v1.6.4

**Highlights:** Manage all your music tags like foobar2000 with **1–5 star ratings**, custom tags, technical audio specs, and a **free 4-provider metadata enricher** (MusicBrainz, Deezer, iTunes & Discogs); send and sync local music & playlists over **Wi-Fi**; unlock **Bit-Perfect Android USB DAC** & iOS rate-matched audio; inspect lossless quality with an on-demand **Audio Spectrogram** in Stats for Nerds; enjoy **instant streaming playback**, a redesigned **Homepage**, **Share Cards** studio, and **60 fps+ mobile animations**.

---

### Full Metadata, Star Ratings & Free Multi-Provider Enricher

- **foobar2000-Style Track Properties & Tag Editor**: Redesigned **Show more info** into a 3-tab **Track Properties** view (**Metadata**, **Properties**, and **Lyrics**). Browse categorized tags (*General*, *Credits & Composition*, *Release & Publishing*, *Musical & ReplayGain*, *Identifiers & Links*, and *Custom Tags*), edit any field inline, add or delete custom tags (such as `EVENT`, `OCCASION`, or `STYLE`), reload tags directly from disk, and optionally write changes back to local audio files without losing artwork or untouched frames.
- **Full Embedded Tag & Technical Audio Extraction**: Expanded the scanner beyond its previous 22-tag subset to read **all** standard tags (including multi-value tags), arbitrary custom user tags (ID3v2 `TXXX`/`WXXX`/`COMM`/`TIPL`, Vorbis comments, MP4 freeform `----` atoms, APEv2 items), and immutable audio specs (**sample rate**, **bit depth**, **channels**, **file size**, **tag format**, and **ReplayGain**) across local files, fallback decoders, and OpenSubsonic servers.
- **Cross-Format 1–5 Star Ratings**: Automatically reads and normalizes ratings from ID3v2 `POPM`, foobar2000/Picard `RATING` (1–5), MusicBee/MP4 `rate` (0–100), `FMPS_RATING` (0.0–1.0), and Subsonic `userRating`. View and rate tracks directly from **Track Properties**, **Track List**, and the **Fullscreen Player**, and write ratings back to local audio files or Subsonic.
- **Album & Artist Info + Multi-Provider Enrichment**: Right-click (or long-press) any **Album** or **Artist** and choose **Show more info** to view aggregated audio specs, rate albums and artists (1–5 stars), edit or add custom tags, fetch bios, labels, styles, barcodes, credits, and artwork across **MusicBrainz**, **Deezer**, **iTunes**, **Discogs**, and enabled metadata plugins, and optionally propagate album tags down to all tracks in the album.
- **Free Multi-Provider Online Metadata Enricher (+ Plugin Providers)**: Click **Enrich Metadata** in Track Properties to query **MusicBrainz**, **Deezer**, **iTunes**, **Discogs** (no API keys required), and your **enabled Metadata Provider plugins** (via `enrichTrack` or automatic `search`/`getTrack` fallback) in parallel, then review a side-by-side diff with per-field source badges—filling missing genres, subgenre styles, BPM, musical key, mood, release dates, labels, catalog numbers, barcodes, media types, ISRCs, credits, custom tags, and optional Discogs community ratings.
- **Enricher Privacy Controls & Library Metadata Refresh**: Added a master **Online metadata enrichment** toggle and individual switches for **MusicBrainz**, **Deezer**, **iTunes**, **Discogs**, and **Installed Metadata Plugins** under **Settings → Library → Tags & Metadata** (disabled providers are never contacted), an opt-in **Write tag & rating edits to audio files** toggle, and a **Refresh all track metadata** action to backfill existing libraries without touching likes, playlists, play history, or artwork.
- **Richer Track List Sorting & Details**: Added sorting by **Rating**, **Year**, **Genre**, and **Bitrate** on desktop and mobile; upgraded expanded row details to display hi-res audio specs (`24-bit / 96 kHz`), genre, year, and interactive stars; and wired stored hi-res specs into the audio quality badge.

---

### Local Wi-Fi Music Transfer

- **Push & Pull/Sync Over LAN**: Transfer local tracks, albums, and playlists directly between Audion devices on the same Wi-Fi network (Desktop ↔ Android / iOS / Desktop) with no cloud upload required.
- **Discovery & Secure Pairing**: Supports automatic mDNS device discovery (`_audion-transfer._tcp.local.`), in-app **QR code scanning** (live camera + photo fallback on Android, iOS, and Desktop via `BarcodeDetector` / `jsqr`), `audion-lan://` pairing links, and manual IP + 6-digit PIN pairing (with 5-attempt lockout and scoped offer pull tokens).
- **Smart Import & Deduplication**: Streams audio files to disk with `.part` temp files and SHA-256 checksum verification, skips duplicates by `content_hash`, organizes into `Artist / Album / Track`, recreates synced playlists, registers custom destination folders so rescans keep transferred files, and imports tracks live into the library.
- **Cross-Platform Responsive UI**: Accessible from **Connect → Wi-Fi Music Transfer**, **Settings → Storage → Open Transfer**, and context menus (**Send to Device (Wi-Fi)** for tracks, multi-select, albums, and playlists) as a centered dialog on desktop and a swipe-dismissable bottom sheet on mobile.

---

### Mobile Direct & Exclusive USB DAC Audio

- **Android 14+ Bit-Perfect USB DAC Output**: Added native `MIXER_BEHAVIOR_BIT_PERFECT` USB DAC support using a dedicated USB-bound `AudioTrack` sink over JNI, bypassing Android's system mixer, resampler, DSP, and system volume scaling (Android 13 and older gracefully report the OS requirement).
- **iOS USB DAC Sample-Rate Matching**: Added best-effort CoreAudio / `AVAudioSession` sample-rate matching for connected USB DACs, explicitly labeled **Non-exclusive** (`Lossless (Rate-Matched)`) in Audio Settings and Stats for Nerds so users see truthful signal-chain telemetry.
- **Automatic Route-Change Suspension & Recovery**: Added native USB DAC attach/detach and route-change observers on Android and iOS that automatically suspend exclusive/rate-matched mode when switching to speakers or Bluetooth and reacquire it when a USB DAC reconnects.

---

### Stats for Nerds & Audio Telemetry

- **Audio Spectrogram (Check True Lossless Quality)**: Open Stats for Nerds to generate a visual spectrogram on demand and see whether a track is genuinely lossless or a compressed file.
- **Plain-English Quality Verdict & Deep-Links**: Redesigned the Stats for Nerds HUD with a clear quality verdict (*Bit-Perfect*, *Lossless*, *Processed*, or fallback warning), plain-English explanations for active DSP/resampling/output modes, one-click Copy Diagnostics export, and quick-action links to jump directly to the relevant Audio or Playback setting.
- **Richer Engine & Stream Telemetry**: Extended the native Rust audio engine and signal chain with container format, derived bitrate, file/stream byte size, sanitized stream host, live stream buffer percentage, channel layout, EQ band/preamp telemetry, and external DAC/transport badges, paired with a theme-matched expandable signal-path view and tabular-numeral specification grid.

---

### UI, Mobile & Experience Improvements

- **Fresh Homepage Design**: Enjoy a new featured spotlight at the top, more varied music shelves, consistent desktop/mobile section headings, and a dedicated **Top Artists** row so your favorite music is easier to jump back into.
- **Fullscreen Mobile Player Overhaul**: Redesigned the mobile fullscreen player with a symmetric 3-column top bar (`Close`, centered source title, `More`), a thumb-zone bottom action bar (`Lyrics`, `Queue`, with `Connect` in `⋮`), a full-width scrubber with buffered progress track and floating seek-time tooltip, a frosted-glass audio quality / Stats for Nerds badge, inline star rating, a framed lyrics preview card, and a sticky mini track header in portrait full-lyrics mode.
- **Share Song, Album, Playlist & Lyric Cards**: Added customizable shareable card composers across desktop and mobile (*Poster*, *Vinyl*, *Print*, *Swiss*, **Vivid**, and **Paper** styles in `1:1` Square and `9:16` Story formats), complete with 2×2 playlist cover collages, font and text-color pickers, detail toggles, and one-click Save, Copy, and Share actions.
- **One-Click Save & Save All on Discover**: Save songs straight from Discover using the **`+`** button or **Save to Library** menu option (with automatic checkmark state), or save all top tracks at once with **Save All** on Discover Artist pages.
- **Offline Mode & Zero Unintended Background Requests**: Added **Offline Mode** in **Settings → Privacy & Data** and **Check for updates on startup** in **Settings → About**, bundled the `Inter` UI font locally, skipped update checks for disabled plugins, prevented hidden Home charts from fetching, and respected MusicBrainz, cover auto-fetch, and lyrics auto-fetch toggles across every view.
- **Smoother 60 fps+ Mobile & iOS Animations**: Moved peer-tab transitions (`Home ↔ Library ↔ Discover ↔ Plugins`), mobile header/sub-tab slides, playback progress and shimmer bars, drag-to-reorder previews, edge swipe-back, synced lyrics transitions, and iOS full-screen player transitions onto the GPU compositor for smooth native refresh-rate motion.
- **Filter Local Tracks & Library Navigation**: Filter local files separately from streaming/plugin tracks, persist Artist/Album grid sorts with a new **Recently Modified** sort option, use a collapsible floating library scan progress card, and grant **All Files Access (`.nomedia` folders)** on Android 11+.
- **Desktop PiP Mini Player Lyrics**: Replaced the Stats for Nerds button in the desktop PiP mini player with a persisted **Lyrics** toggle showing a 3-line synced lyrics view (with click-to-seek) or scrollable unsynced lyrics.
- **Apple Music Skin & Visual Polish**: Updated the built-in Apple Music skin (`Dark`, `Light`, `OLED Noir`, `Classical`, `Apple Music Sing`) across Desktop, Tablet, Smart TV, and Mobile; added a sliding top accent bar on mobile navigation, refined Custom Colors controls, cross-platform haptic feedback, velocity-aware swipe gestures, `44px` minimum touch targets, and grouped right-click / long-press menus.
- **Complete Localization (EN / ES / FR / RU)**: Filled all missing UI translation keys across English, Spanish, French, and Russian.

---

### Plugins & Context Menus

- **Plugin Context Menu Slots (`ui:contextmenu`)**: Plugins can now register data-driven actions (`api.ui.registerContextMenuItem`) on right-click (desktop) and long-press (mobile) menus for tracks, albums, artists, playlists, and liked songs across Library, Search, Discover, Queue, Home, Sidebar, and the fullscreen player.
- **Metadata Fixer (`v0.4.0`)**: Right-click or long-press any song, album, or artist and choose **Fix Metadata** to auto-match tags and covers — or **Edit Metadata** on a single song for quick manual edits, with genre/year support, file tag writing, and automatic `metadata_json` sync so **Show more info** updates immediately.
- **YouTube Music — Play Song Radio (`v2.0.7`)**: Added a **Play Song Radio** context menu action that immediately plays the selected song (local or streaming) and fills the queue with similar YouTube Music recommendations.
- **Shared Home Menus**: Updated Desktop Home's Top Songs and Top Albums menus to use the shared context menu builders so plugin actions appear consistently everywhere.

---

### Bug Fixes

- **Instant Streaming Playback & Progress Accuracy**: Fixed streaming tracks (YouTube and plugin streams) waiting for full download before starting playback, fixed Opus/WebM streams downloading twice, fixed preload progress resetting the active download bar, fixed progress jumping to 100% early on metadata/seek, and fixed cached/fast streams getting stuck in a loading state.
- **iOS Background Queue & Resume Reliability**: Fixed iOS playback stopping after a single song or after idle/reopen by syncing the restored queue to the Rust engine on startup/resume, refreshing `AVQueuePlayer` preloads, observing failed/expired `AVPlayerItem`s, guarding `AVAudioSession` deactivation, routing interruption resume accurately, preserving playback position on parked streams, and removing the hardcoded `cachedPlaying = true` overwrite on `TimeUpdate`.
- **iOS Library Scroll Lockup & Disappearing Tracks Header**: Removed the scroll-triggered Library header collapse that caused iOS WKWebView to lock touch scrolling on first swipe and hid the "Library" header/search/settings bar when opening the **Tracks** tab.
- **Fixed "Unknown Artist" on Albums**: Added track-artist fallback resolution across Library **All** (Recently Played & Pinned), the **Albums** grid, and **Album Detail** when an album row has no stored album artist.
- **MusicBrainz 503 Resilience & Automatic Cover Recovery**: Added a global 1.15 s rate-limit gate, automatic 503/429 backoff retries, and TTL response caching for MusicBrainz; added automatic fallback across enabled cover providers and exponential-backoff retry when artwork or avatars are rate-limited.
- **Shuffle Playback & Mobile Queue Fixes**: Fixed shuffle from **Artist > All Tracks** (and Tauri/iOS views) queuing only a single or stale track by syncing `shuffledIndices` consistently across JS, Rust, and `QueuePanel`, anchored `toggleShuffle` at the current track while preserving priority queue items, and added a **Play All** button alongside **Shuffle** on mobile.
- **Discover Album Names & Stability**: Automatically enriches missing album names on the Discover **All** tab (eliminating **Unknown Album** results), fixed duplicate-item crashes in Equalizer/Discover, and hardened ErrorBoundary recovery so music keeps playing if a view fails.
- **Restored Home Transition & Layout Polish**: Restored smooth first-frame Home transitions, fixed Queue/Player Bar overlaps and clipped artist chips, fixed Mobile Home header truncation and `⋮` tap target, fixed Stats for Nerds spec-grid collapse, fixed iPhone lyrics card clipping/overlap, fixed mobile submenu flex-shrinking, fixed duplicate safe-area top padding on detail pages, fixed wide mobile Settings row wrapping, improved Windows PiP scroll-to-volume hit testing, and disabled accidental mobile pinch-to-zoom.
