## Audion v1.6.7

**Highlights:** A **zero-regression GPU & animation overhaul** (baked float Gaussian mesh blur, smooth mobile/lite orbs, compositor scrubbers & EQ bars, 30 fps visualizer & lyrics sweep caps), **Smart Playlists v2** (rich operators, metadata & play-stats signals, acoustic filters & sonic similarity sorting, duration/MB limits, nested rule groups, weighted/seeded shuffle, preset management, local SQLite persistence, and theme-matched UI), **offline acoustic audio analysis, Track Radio & Daily Mixes** (pure-Rust `bliss-audio` streaming scanner, multi-seed Track Radio, and local mood clustering), **desktop UX polish** (TrackList hover actions, PlayerBar right-click menus, album release years, mouse side-button navigation, scrollable context menus), **native Korean & Japanese lyrics romanization**, **4-locale i18n parity**, **Settings & branding refinements**, **Android Wi-Fi transfer / QR camera runtime permissions**, **MediaSession double-skip & ring-buffer end-of-track fixes**, and **Play Store build guards**.

---

### Performance & GPU Optimizations

- **Baked Float Gaussian Mesh Blur & Ordered Dithering**: Moved mesh blur and saturation into `mesh-worker.ts` using a 3-pass separable float box-blur approximation with subtle ordered dithering—eliminating full-viewport 20 fps CSS blur passes and contour banding on desktop.
- **Smoother Mobile & Lite Orbs**: Switched CSS radial orbs to `ellipse closest-side` multi-stop gradients to remove hard curved clip edges on mobile and low-power mode.
- **Fullscreen Backdrop Readback Removal**: Removed redundant `backdrop-filter` passes on fullscreen player buttons and the tab switcher while preserving crisp translucent borders.
- **Compositor Playback Controls & Adaptive Clock**: Switched the PlayerBar and Fullscreen scrubbers to `translate3d` compositor rails, moved TrackList EQ bars (desktop & mobile) to `scaleY` transforms, capped the audio visualizer to 30 fps (`dpr ≤ 1.5`), and adopted a 50 ms / 250 ms adaptive playback clock driven by active lyrics visibility.
- **Lyrics, Obscured UI & Marquee Efficiency**: Capped lyrics word-sweep DOM updates to 30 fps with `0.5%` rounding and `contain: layout style`, paused desktop background EQ bars and embedded inspector lyrics behind the Fullscreen Player, and replaced idle marquee `rAF` loops with `setTimeout`.

---

### Desktop UX, Navigation & Visual Polish

- **TrackList Hover Actions**: Added quick **Add to Playlist** and **Like** buttons on hover/focus at the right edge of the desktop Title column.
- **PlayerBar Context Menus**: Right-clicking the playing track title/details or an artist chip in the PlayerBar now opens the player track or artist context menu (with `ArtistLinks` forwarding `contextmenu` events cleanly).
- **Album Release Years**: Displayed release years on Album Grid cards (desktop & mobile) and in Album Detail headers.
- **Mouse Side-Button Navigation**: Added desktop Back / Forward navigation support for mouse buttons 3 and 4.
- **Scrollable Top-Level Context Menus**: Constrained top-level desktop context menus without submenus (such as the hover Add to Playlist picker) to `max-height: min(320px, calc(100dvh - 24px))` with scrolling and `flex-shrink: 0` items.
- **Appearance, Metadata & Button Polish**: Split desktop Appearance settings into 5 focused cards (putting **Theme Mode** & **Accent Color** ahead of **Layout Mode**), fixed the double-collapsed Layout subpage on mobile, improved padding/spacing in **Tags, Metadata & Cover Art** (stacking the AcoustID key input cleanly), and elevated `.btn-outline-compact` buttons to `var(--bg-highlight)` so they stand out against settings cards.
- **Branding & Accent Contrast**: Replaced the About card text placeholder with `/logo.png`, switched the sidebar `"Audion"` wordmark to a neutral text color with a refined `28×28` rounded icon so it never clashes with custom accents, and raised the `--text-on-accent` luminance cutoff from `0.179` to `0.34` so `.play-btn` icons stay crisp across mid-saturated accents.
- **Smart Playlist Theme Alignment**: Rebuilt `SmartPlaylistDetail.svelte` with the full-bleed hero gradient, sticky 56px blurred top bar, 232px cover (`180px` mobile), total duration, `externalScroll={true}` track list, and mobile FAB/icon-action bar; aligned `SmartPlaylistModal.svelte` and the `PlaylistView.svelte` Smart shelf with global `.btn-primary`/`.btn-secondary` styles and theme CSS tokens.
- **Smart Playlists v2 Engine, Signals & SQLite Persistence**: Expanded rules with relative dates (`within_days`, `older_than_days`, `before`, `after`), `between`, `starts_with`, `ends_with`, `is_empty`/`is_not_empty`, safe `matches_regex`, multi-artist matching, `metadata_json` tags (`bpm`, `composer`, `key`, `mood`, `comment`, `rating`), `has_cover`, `track_number`, `disc_number`, and `in_playlist`/`not_in_playlist`; added `limitUnit` (`tracks` / `minutes` / `mb`), nested `RuleNode` groups with v1 auto-migration, weighted/seeded shuffle with **Reshuffle**, preset hide/restore & duplicate, standalone JSON import/export, a live 6-track modal preview, and 8 new built-in presets (*Never Played*, *Most Played*, *Rediscover (90+ days)*, *Liked This Month*, *Missing Cover Art*, *Missing Genre*, *90s Classics*, *45-Min Commute*). Added zero-migration `get_smart_playlist_signals` Rust command reusing `db::stats::get_track_affinity()` plus local `smart_playlists` SQLite table and CRUD commands (`list_smart_playlists`, `upsert_smart_playlist`, `delete_smart_playlist`).
- **Offline Acoustic Audio Analysis, Track Radio & Daily Mixes**: Added a pure-Rust `bliss-audio` acoustic scanner behind the `audio-analysis` Cargo feature. The scanner streams audio through Audion's Symphonia, Opus, fast 2:1/4:1 decimation, and Rubato decoders across a bounded multi-core worker pool into SQLite (`track_audio_features`) and exposes scan controls in **Settings -> Audio**. Added **Start Track Radio** to track context menus (single and multi-seed) with instant seed playback, a live loading indicator, fast 90-second on-demand seed analysis, hybrid genre/artist metadata backfill for partially scanned libraries, artist spacing, play-affinity weighting, and full SQLite track hydration. Added a dedicated **Daily Mixes** playlist shelf on the Desktop and Mobile Home screens (toggleable and reorderable in **Customize Home**), a full **Daily Mix** detail view with tracklist playback and Save as Playlist, and a unified **Discover** hub combining **Search**, **Daily Mixes** (using Audion's native playlist cards), and **ListenBrainz** in one view. Extended Smart Playlists v2 with acoustic rules (`has_audio_analysis`, `analyzed_bpm`, `acoustic_energy`, `acoustic_brightness`, `acoustic_noisiness`, `acoustic_valence`), BPM tag fallback, acoustic sorts (`analyzed_bpm`, `acoustic_energy`, `sonic_similarity` with seed picker), and two new presets (*High-Energy Mix* and *Chill & Mellow*).

---

### Localization, Android & Compliance

- **Native Korean & Japanese Lyrics Romanization**: Added offline Korean (Revised Romanization) and Japanese (Hepburn with Kanji readings via `kirimoji`) lyrics transliteration in Rust. A script-aware toggle button (`가A` / `あA`) appears on the lyrics panel and fullscreen player only when Korean or Japanese lyrics are detected.
- **Complete 4-Locale i18n Parity**: Added all missing translation keys across English, Spanish, French, and Russian (1,999 keys each, 0 missing) covering Smart Playlists (103 keys), Folder Browser, AcoustID metadata, Stats Advisor tips, context menus, and subscription prompts, validated with `IntlMessageFormat`.
- **Android Wi-Fi Transfer & QR Camera Permissions**: Declared `NEARBY_WIFI_DEVICES` (`neverForLocation`) in `AndroidManifest.xml` and added runtime permission prompts for both nearby Wi-Fi discovery and camera QR scanning via `window.AndroidLanTransfer` in `MainActivity.kt` (matching iOS `NSLocalNetworkUsageDescription`, `NSBonjourServices`, and `NSCameraUsageDescription`).
- **Play Store Build Guards**: Guarded hosted subscription modals, trial upgrade nudges, and external web checkout links behind `VITE_PLAYSTORE=true`.

---

### Bug Fixes

- **Ring Buffer End-of-Track Fix**: Deferred `TrackFinished` until the lock-free PCM ring buffer finishes draining, preventing early track skips while up to 3 seconds of decoded audio remain buffered.
- **Android MediaSession Double-Skip Fix**: Guarded `AudionLibraryBridge` JNI fallbacks in `MediaNotificationService` when `webViewRef != null`, preventing duplicate next/previous skips and shuffle/repeat toggles from lock-screen and media controls.
- **Album Year & TrackList Hover Fixes**: Moved `albumYear` in `AlbumDetail.svelte` to a reactive statement (fixing the Svelte `{@const}` placement error), corrected `albumYearMap` typing in `AlbumGrid.svelte`, and bound explicit `rowHovered` visibility on TrackList hover action buttons.
