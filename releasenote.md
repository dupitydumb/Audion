## Audion v1.6.4

**Highlights:** Send and download local music & playlists over Wi-Fi, enjoy instant streaming playback, explore a redesigned Homepage and Share Cards studio, inspect tracks with an on-demand audio spectrogram in Stats for Nerds, and save Discover songs to your library in one click.

### Bug Fixes

- **Restored Home page transition**: Returning to the redesigned Home screen now animates in smoothly from the first frame instead of flashing hidden while restoring scroll position, and avoids mid-transition layout jumps as album metadata and activity shelves load.
- **Discover now shows the right album name on the All tab**: When searching with YouTube Music (or another provider that leaves album names out of general results), Audion automatically fills in the real album names so songs no longer show up as **Unknown Album**.
- **Fewer crashes and safer recovery**: Fixed duplicate-item errors that could crash pages like the Equalizer and Discover. If a screen ever runs into an unexpected error, your music keeps playing and you can return home or retry without restarting the app.
- **Covers recover automatically when blocked**: When an online album cover or artist photo fails to load or gets rate-limited, Audion now automatically looks for another copy from your other enabled music/cover sources so you don't get stuck with missing artwork.
- **Cleaner Queue and Player Bar spacing**: Fixed **Recently Played** overlapping the Queue list, stopped player bar controls from covering the song duration, centered track titles vertically in the player bar, and fixed artist names being cut off slightly at the edges.
- **Better mobile, tablet, and landscape layouts**: Scrolling through lyrics on mobile no longer accidentally closes the full-screen player. Context menus now stay anchored to the bottom of the screen on small phones, and popups, bottom sheets, and the full-screen player fit tablets and landscape screens cleanly.
- **Consistent Home headings**: Section titles like **Top Artists** now match the same size and style across desktop and mobile.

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

- **Smoother 60 fps+ mobile & iOS animations**: Moved page transitions, the collapsing Library top bar, playback progress and shimmer bars, drag-to-reorder previews, edge swipe-back, synced lyrics transitions, and iOS full-screen player transitions onto the GPU compositor while relaxing iOS backdrop blur during view switches for smoother native refresh-rate motion.
- **Fresh Homepage Design**: Enjoy a new featured spotlight at the top, more varied music shelves, and a dedicated **Top Artists** row so your favorite music is easier to jump back into.
- **Upgraded Share Cards**: The share screen for songs, albums, playlists, and lyrics is easier to navigate and customize, with new **Vivid** and **Paper** styles, popular font options, and a text color picker so your text always stays readable against any cover art.
- **One-Click Save on Discover**: You can now save songs you find in Discover straight to your library using the new **`+`** button on each row or the **Save to Library** menu option. Saved songs show a checkmark automatically.
- **Filter Local Tracks**: Easily separate your local music files from online/plugin tracks when browsing and sorting.
- **Cleaner Right-Click & Long-Press Menus**: Similar options like Share Song, Share Lyrics, and Sleep Timer are now neatly grouped into dropdown menus on both desktop and mobile.
- **Polished Search Results**: Search results and artist cards look cleaner and are easier to scan on both desktop and mobile.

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

- **Audio Spectrogram (Check True Lossless Quality)**: Open Stats for Nerds to generate a visual spectrogram on demand and see whether a track is genuinely lossless or a compressed file.
- **Theme-Matched Design**: Stats for Nerds now matches the rest of Audion's look and feel, and the Signal Chain timeline stays cleanly connected when you expand each step.

- **Plain-English Quality Verdict & Tips**: Redesigned the Stats for Nerds HUD with a clear quality verdict (*Bit-Perfect*, *Lossless*, *Processed*, or fallback warning), plain-English explanations for active DSP/resampling/output modes, and one-click Copy Diagnostics export.
- **Audio Settings Deep-Links**: Added quick-action links on signal notes to jump directly to the relevant Audio or Playback setting (Exclusive Mode, Output Device, Equalizer, ReplayGain, Limiter, Crossfade, Skip Silence, Automix) with automatic scroll and highlight feedback.
- **Richer Engine & Stream Telemetry**: Extended the native Rust audio engine and signal chain with structured reason codes, container format, derived bitrate, file/stream byte size, sanitized stream host, live stream buffer percentage, channel layout, EQ band/preamp telemetry, and external DAC/transport badges, paired with a collapsible technical signal-path accordion and tabular-numeral specification grid.
- **Improved Signal Chain UI**: Removed the Signal Notes & Tips card from Stats for Nerds in favor of a cleaner, expandable signal-path visualization with status-colored stage connectors, wrapping tabular-numeral metric tokens, and an `Expand all` / `Collapse` toggle.

### Mobile Direct & Exclusive USB DAC Audio

- **Android 14+ Bit-Perfect USB DAC Output**: Added native `MIXER_BEHAVIOR_BIT_PERFECT` USB DAC support using a dedicated USB-bound `AudioTrack` sink over JNI, bypassing Android's system mixer, resampler, DSP, and system volume scaling (Android 13 and older gracefully report the OS requirement).
- **iOS USB DAC Sample-Rate Matching**: Added best-effort CoreAudio / `AVAudioSession` sample-rate matching for connected USB DACs, explicitly labeled **Non-exclusive** (`Lossless (Rate-Matched)`) in Audio Settings and Stats for Nerds so users see truthful signal-chain telemetry.
- **Automatic Route-Change Suspension & Recovery**: Added native USB DAC attach/detach and route-change observers on Android and iOS that automatically suspend exclusive/rate-matched mode when switching to speakers or Bluetooth and reacquire it when a USB DAC reconnects.

### Plugins & Context Menus

- **Metadata Fixer (`v0.4.0`)**: Right-click (or long-press) any song, album, or artist and choose **Fix Metadata** to auto-match tags and covers — or **Edit Metadata** on a single song to make quick manual edits. Includes support for saving genre, year, and writing tags to audio files, a refreshed theme-matched layout with a fixed bottom **Apply** bar, cleaner icons, and more detailed change history.

- **Plugin Context Menu Slots (`ui:contextmenu`)**: Plugins can now register data-driven actions (`api.ui.registerContextMenuItem`) on right-click (desktop) and long-press (mobile) menus for tracks, albums, artists, playlists, and liked songs across Library, Search, Discover, Queue, Home, Sidebar, and the fullscreen player. Items receive a read-only entity snapshot with lazy `getTracks()`, use deterministic ordering with inline/submenu grouping caps (up to 3 inline, grouped per plugin beyond 3, overflow into **More plugins** above 5 rows), isolate errors cleanly, and hide/clean up automatically on disable or unload.
- **Shared Home Menus**: Updated Desktop Home's Top Songs and Top Albums menus to use the shared context menu builders so plugin actions appear consistently everywhere.
- **YouTube Music — Play Song Radio (`v2.0.7`)**: Added a **Play Song Radio** context menu action to the YouTube Music plugin that immediately plays the selected song (local or streaming) and fills the queue with similar YouTube Music recommendations.
