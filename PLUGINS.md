# Audion Plugin & Skin Development Guide

Welcome to the Audion plugin and skin development guide. This document covers everything you need to know to build, test, and publish extensions and visual skins for Audion.

---

## Part 1: Plugins

Audion's plugin system allows you to extend the player's functionality using **JavaScript** or **WebAssembly**. Plugins run in a permission-gated environment and interact with the player through the `api` object passed to `init(api)`.

With plugins, you can:
- **Control Playback**: Play, pause, seek, and manage the queue.
- **Read State**: Access current track info, playback time, queue, and library data.
- **Inject UI**: Add custom buttons, panels, and menu items to desktop and mobile slots.
- **Provide Content**: Register stream, metadata, lyrics, search, and cover providers.
- **Store Data**: Persist settings or plugin-specific data locally.
- **Make Network Requests**: Perform CORS-free HTTP and binary fetches through the Rust backend.

### Getting Started

1. Create a new folder for your plugin (e.g., `my-plugin`).
2. Create a `plugin.json` manifest file at the root of the folder.
3. Create an entry point file (e.g., `index.js` for JS or `index.wasm` for WASM).
4. **Test Locally**: Place your plugin folder inside Audion's active plugins directory:
   - **Windows**: `%APPDATA%\audion\plugins\`
   - **macOS**: `~/Library/Application Support/audion/plugins/`
   - **Linux**: `~/.config/audion/plugins/`

*(If you are developing an example for the official repository, you can work inside `plugin-examples/`.)*

---

### Plugin Structure

#### 1. Manifest (`plugin.json`)

The manifest defines your plugin's metadata, entry point, and requested permissions.

```json
{
  "name": "My Plugin",
  "safe_name": "my-plugin",
  "version": "1.0.0",
  "author": "Your Name",
  "description": "A brief description of what my plugin does.",
  "type": "js",
  "entry": "index.js",
  "permissions": [
    "player:read",
    "ui:inject",
    "network:fetch"
  ],
  "repo": "https://github.com/username/my-plugin",
  "category": "utility",
  "tags": ["example", "utility"],
  "provides": ["stream"]
}
```

##### Required Fields
- `name` (`string`): Display name of your plugin.
- `version` (`string`): Semantic version string (e.g., `"1.0.0"`).
- `author` (`string`): Author name or handle.
- `type` (`"js" | "wasm"`): Plugin runtime type.
- `entry` (`string`): Relative path to the entry point file (e.g., `"index.js"` or `"index.wasm"`).
- `permissions` (`string[]`): Array of permissions requested by the plugin.

##### Optional Fields
- `safe_name` (`string`): Explicit folder name for your plugin. If omitted, it is derived from `name`.
- `description` (`string`): Short summary shown in the plugin manager and marketplace.
- `repo` (`string`): GitHub repository URL used for marketplace updates and provenance.
- `manifest_url` (`string`): Direct URL to `plugin.json` for updates.
- `cross_plugin_access` (`Array<{ plugin: string; methods: string[] }>`): Declares which target plugins and request methods this plugin is authorized to call via `api.request()`.
- `ui_slots` (`string[]`): Declared UI slot names the plugin targets.
- `icon` (`string`): Relative path to a local icon file in the repository (fetched on install).
- `icon_url` (`string`): Remote icon URL.
- `homepage` (`string`): Documentation or project homepage URL.
- `category` (`string`): Marketplace category.
  - **Canonical app categories**: `streaming`, `metadata`, `lyrics`, `library`, `integration`, `appearance`, `utility`.
  - **Aliases mapped by the app**: `audio` → `streaming`, `ui` / `theme` → `appearance`, `social` / `sync` → `integration`, `tool` / `tools` → `utility`.
  - **Registry indexer note**: The community registry accepts `audio`, `ui`, `lyrics`, `library`, `utility`, `appearance`, `social`, `sync`, and `metadata`. Use `audio`, `social`, or `sync` in `plugin.json` if you want to avoid registry indexer warnings while still mapping to `streaming` / `integration` in Audion.
- `tags` (`string[]`): Search keywords.
- `provides` (`Array<"stream" | "metadata" | "lyrics">`): Capabilities this plugin adds. Drives capability badges and marketplace filters (inferred from `tags`, then `category`, when omitted).
- `min_version` (`string`): Minimum Audion version required.
- `license` (`string`): SPDX license identifier (e.g., `"MIT"`).
- `sha256` / `integrity` (`string`): Optional SHA-256 hex digest of the entry file, verified by `install_plugin` on installation and update.

#### 2. Entry Point (`index.js`)

Register your plugin using `Audion.register()` (preferred). CommonJS `module.exports` and `window.AudionPlugin` / `window.<PluginName>` globals are also supported as fallbacks.

```javascript
(function () {
    const MyPlugin = {
        name: 'My Plugin',

        // Called when the plugin is loaded
        init(api) {
            this.api = api;

            api.on('trackChange', ({ track, previousTrack }) => {
                console.log('Track changed:', track?.title, 'from', previousTrack?.title);
            });
        },

        // Called when the plugin is enabled by the user
        start() {
            console.log('My Plugin started');
        },

        // Called when the plugin is disabled
        stop() {
            console.log('My Plugin stopped');
        },

        // Called when the plugin is completely unloaded
        destroy() {
            console.log('My Plugin destroyed');
        }
    };

    if (typeof Audion !== 'undefined' && Audion.register) {
        Audion.register(MyPlugin);
    } else if (typeof module !== 'undefined' && module.exports) {
        module.exports = MyPlugin;
    } else {
        window.AudionPlugin = MyPlugin;
    }
})();
```

---

### API Reference

#### Lifecycle Methods
- `init(api)`: Initialize your plugin and store the `api` reference.
- `start()`: Activate plugin behavior (register providers/slots, start timers).
- `stop()`: Deactivate plugin behavior (clean up UI/timers).
- `destroy()`: Final cleanup before unloading.

#### Events (`api.on`, `api.off`, `api.once`)
*Always available.*

Subscribe to player events. Each event warns if more than `10` listeners (`maxListeners = 10`) are attached to detect leaks.

```javascript
const onTrack = ({ track, previousTrack }) => { /* ... */ };
api.on('trackChange', onTrack);
api.once('playStateChange', ({ isPlaying }) => { /* ... */ });
api.off('trackChange', onTrack);
```

| Event | Payload | Description |
|-------|---------|-------------|
| `trackChange` | `{ track, previousTrack }` | Fired when the active track changes. |
| `playStateChange` | `{ isPlaying }` | Fired when playback pauses or resumes. |
| `timeUpdate` | `{ currentTime, duration }` | Fired periodically as playback position advances. |
| `queueChange` | `{ queue, index }` | Fired when the playback queue or current index changes. |
| `seeked` | `{ currentTime, duration }` | Fired when the user or a plugin seeks to a new position. |
| `queueExhausted` | `{ lastTrack }` | Fired when the end of the queue is reached. |

#### Player State & Control (`api.player`)

**Read methods** (*Requires `player:read`*):
- `api.player.getCurrentTrack()` — Returns the current track object or `null`.
- `api.player.isPlaying()` — Returns `boolean`.
- `api.player.getCurrentTime()` — Returns current position in seconds.
- `api.player.getDuration()` — Returns track duration in seconds.
- `api.player.getQueue()` — Returns the current queue array.

**Control methods** (*Requires `player:control`*):
- `api.player.play()`
- `api.player.pause()`
- `api.player.seek(seconds)`
- `api.player.next()`
- `api.player.prev()`
- `api.player.setTrack(trackObject)`
- `api.player.playQueue(tracks, startIndex?)`
- `api.player.addToQueue(tracks)`
- `api.player.removeFromQueue(index)`
- `api.player.reorderQueue(fromIndex, toIndex)`
- `api.player.clearUpcoming()`

#### Library Management (`api.library`)

**Read methods** (*Requires `library:read`*):
- `api.library.getTracks()` — Returns all tracks in the library.
- `api.library.getPlaylists()` — Returns all playlists.

**Write methods** (*Requires `library:write`*):
- `api.library.addExternalTrack(trackData)` — Add a track from an external source.
- `api.library.downloadTrack(options)` — Download a track to local storage.
- `api.library.likeTrack(trackId)` — Mark a track as liked.
- `api.library.unlikeTrack(trackId)` — Remove liked status from a track.
- `api.library.removeTrack(trackId)` — Remove a track from the library.
- `api.library.deleteTrack(trackId)` — Delete a track from the library and disk.
- `api.library.refresh()` — Trigger a library refresh.
- `api.library.createPlaylist(name, coverUrl?)` — Create a new playlist.
- `api.library.addTrackToPlaylist(playlistId, trackId)` — Add a track to a playlist.
- `api.library.updatePlaylistCover(playlistId, coverUrl)` — Update playlist cover image (`string | null`).
- `api.library.updateTrackCoverUrl(trackId, coverUrl)` — Update track cover image (`string | null`).
- `api.library.updateTrackMetadata(trackId, metadata, options?)` — Update track metadata fields in SQLite (and optionally write tags back to the audio file).
  - `metadata`: `{ title?, artist?, album?, track_number?, disc_number?, duration?, cover_url?, metadata_json? }` (`metadata_json` accepts an object or JSON string).
  - `options`: `{ writeToFile?: boolean, mergeMetadataJson?: boolean }` (`mergeMetadataJson` defaults to `true`, merging object keys into existing `metadata_json`). Store extra fields like `genre` or `year` inside `metadata_json`.

```javascript
await api.library.addExternalTrack({
    title: 'Song Title',
    artist: 'Artist Name',
    album: 'Album Name',
    cover_url: 'https://example.com/cover.jpg',
    source_type: 'my-service',
    external_id: '12345',
    duration: 180,
    // Optional fields:
    format: 'AAC',
    bitrate: 256,
    stream_url: 'https://cdn.example.com/stream.m4a',
    track_number: 1,
    disc_number: 1,
    musicbrainz_recording_id: 'mbid-optional',
    metadata_json: { genre: 'Pop', year: 2026 },
    liked: false
});

await api.library.updateTrackMetadata(42, {
    album: 'Updated Album',
    track_number: 3,
    metadata_json: { genre: 'Indie', year: 2025 }
}, { writeToFile: true, mergeMetadataJson: true });
```

#### Network API (`api.fetch`, `api.fetchBlob`, `api.auth`)
*Requires `network:fetch`.*

Make CORS-free network requests routed through the Rust backend:
- `api.fetch(url, options?)`: Supports `method`, `headers`, and `body` (`string` or `FormData`). Returns `{ ok, status, headers, text(), json() }`.
- `api.fetchBlob(url, mimeType = 'audio/mp4')`: Fetches binary data via Rust and returns a same-origin `blob:` URL (useful when CDNs block cross-origin `<audio>` requests).
- `api.auth.openYouTubeLogin()`: Opens the built-in YouTube login WebView and resolves with the captured session string or `null`.

```javascript
const response = await api.fetch('https://api.example.com/data', {
    method: 'GET',
    headers: { 'Authorization': 'Bearer token' }
});
const data = await response.json();

const blobUrl = await api.fetchBlob('https://cdn.example.com/stream.m4a', 'audio/mp4');
```

#### Storage & Settings (`api.storage`, `api.settings`)
- `api.storage` (*Requires `storage:local`*):
  - `await api.storage.get(key)`
  - `await api.storage.set(key, value)`
  - Enforces a **5 MB** per-plugin storage quota and **50 writes/min** rate limit.
- `api.settings` (*Requires `storage:local` or `settings:write`*):
  - `api.settings.setDownloadLocation(path)` — Update the global download directory.

#### Providers & Discovery Registries

##### Stream Providers (`api.stream`)
*Requires `player:control`.*

Register either a lightweight resolver or a full `StreamProvider`:
- `api.stream.registerResolver(sourceType, resolver)` / `api.stream.unregisterResolver(sourceType)`
- `api.stream.registerProvider(provider)` / `api.stream.unregisterProvider(id)`
- `api.stream.resolveStream(providerId, songId, quality?)`

```javascript
api.stream.registerProvider({
    id: 'my-service',
    name: 'My Service',
    version: '1.0.0',
    async getStream(songId, quality, options) {
        // options?: { forceRefresh?, failedUrl?, excludeClient?, preferHttp? }
        const url = await fetchStreamUrl(songId, quality, options);
        return { url, format: 'mp3', bitrate: 320 };
    },
    async resolveByQuery(track, quality, options) {
        return null;
    }
});
```

##### Provider Cascade & Telemetry
Audion tracks per-provider request count, success/error rates, latency, and health status (`healthy`, `degraded`, `offline`, `idle`). Users can configure automatic failover in **Settings → Providers / Extensions** (enable/disable cascade, max retries per provider, skip degraded/offline providers, error-rate threshold, and continue metadata cascade on success).

##### Metadata Providers (`api.metadata`)
*Always available.*

- `api.metadata.registerProvider(provider)` / `api.metadata.unregisterProvider(id)`
- `api.metadata.search(query, type = 'all', page = 1)` (`type`: `'all' | 'track' | 'album' | 'artist'`)

A `MetadataProvider` implements `id`, `name`, `search(query, type?, page?)`, and optional `getAlbum(id)`, `getArtist(id)`, `getTrack(id)`, and `getRelatedTracks(trackId, track?)`.

When a user plays a single song from Discover search results, Audion calls `getRelatedTracks(trackId, track?)` (trying the track's own provider first, then falling back to other enabled metadata providers that implement it) to populate related/radio tracks after the current song instead of queuing the other search results. Return an array of `MetadataTrackItem` objects (Audion filters out the seed track and deduplicates automatically).

When a provider's `'all'` search returns tracks where at least half are missing an album name (empty, `"Unknown"`, or `"Unknown Album"`), Audion automatically runs that provider's `'track'` search and upgrades the track list if it improves album coverage, while keeping the `'all'` search's albums and artists intact.

##### Lyrics API & Providers (`api.lyrics`)
*Always available.*

- `api.lyrics.registerProvider(provider)` / `api.lyrics.unregisterProvider(id)`
  - `LyricsProvider`: `{ id, name, version?, description?, getLyrics(track) }` where `track` is `{ title, artist, album?, duration? }`.
- `api.lyrics.fetchLyrics(track)` — Query registered lyrics providers.
- `api.lyrics.getCurrentTrackLyrics()`
- `api.lyrics.getCurrentTrackActiveLyric()`
- `api.lyrics.getLyrics(musicPath)`
- `api.lyrics.getCurrentLyric(musicPath, currentTime)`

##### Search & Cover Registries (`api.search`, `api.covers`)
*Always available.*

Fan out queries across registered plugin sources in parallel:
- `api.search.registerSource(sourceId, handler)` / `api.search.unregisterSource(sourceId)`
- `api.search.query(searchQuery, onResult, onAllDone)`
  - `handler(query, onResult)` must call `onResult({ sourceId, status: 'success' | 'not_found' | 'error', ... })` once.
- `api.covers.registerSource(sourceId, handler)` / `api.covers.unregisterSource(sourceId)`
- `api.covers.query(coverQuery, onResult, onAllDone)`
  - `handler(query, onResult)` must call `onResult({ sourceId, status: 'success' | 'not_found' | 'error', url?, priority?, error? })` once.

**Automatic Cover Fallback Cascade**: When an external cover or artist image fails to load in the UI (for example, hitting HTTP 429 on a rate-limited CDN), Audion automatically records the failed host and queries registered `CoverSource` plugins first, then enabled `MetadataProvider`s in priority order, switching reactively to the first working URL on a different host. Respects **Offline Mode** and **Cover Auto-Fetch** settings.

#### Theme, Discord RPC & Inter-Plugin Requests
*Always available (`api.request` gated by `cross_plugin_access`).*

- `api.theme.refresh()` — Re-initializes the active theme/skin state.
- `api.discord`:
  - `connect()`, `disconnect()`, `reconnect()`
  - `updatePresence(data)` (`{ line1, line2, line3?, app_name?, status_display_type, cover_url?, current_time?, duration?, is_playing, show_pause_icon?, track_id?, track_cover_path? }`)
  - `clearPresence()`
  - `resolveCover(trackId, trackCoverPath)`
- `api.handleRequest(requestName, handler)` / `await api.request(requestName, data)` — Inter-plugin RPC. Declare target plugins and methods in `cross_plugin_access` in `plugin.json`.

#### UI Injection (`api.ui`)
*Requires `ui:inject`.*

Inject custom DOM elements into formal application slots. Each slot renders inside an open Shadow DOM root with shared theme CSS variables forwarded onto `:host`.

- `api.ui.registerSlot(slotName, element, priority = 50)` — Lower priority numbers render first.
- `api.ui.unregisterSlot(slotName)`

```javascript
const btn = document.createElement('button');
btn.textContent = 'Open Panel';
api.ui.registerSlot('playerbar:menu', btn, 10);
```

##### Available Slots
- `playerbar:left` — Left side of the player bar (near track info).
- `playerbar:right` — Right side of the player bar (near volume).
- `playerbar:menu` — Dedicated plugin popup menu (auto-mirrors to `mobile:home`).
- `sidebar:top` — Top of the sidebar, below the logo.
- `sidebar:bottom` — Bottom of the sidebar, above "Add Music".
- `mobile:home` — Mobile home plugin area (receives `playerbar:menu` mirrors automatically).
- `mobile:bottomnav` — Mobile bottom navigation area.

##### Forwarded CSS Variables & Layout Classes in Slots
`--text-primary`, `--text-secondary`, `--text-subdued`, `--bg-primary`, `--bg-surface`, `--bg-highlight`, `--accent-color`, `--border-color`, `--radius-sm`, `--radius-md`, `--spacing-sm`, `--spacing-xs`, `--transition-fast`.

Shadow DOM slot hosts automatically receive `layout-mobile` or `layout-desktop` classes synced with the active layout, so you can target `:host(.layout-mobile)` and `:host(.layout-desktop)` inside slot styles.

##### Mobile Considerations
- Plugin modals should use `max-width: 90vw` and `max-height: 85vh`.
- Touch targets should be at least `44×44px`.
- Prefer `:active` feedback over `:hover` for primary touch interactions.

#### Context Menu Actions (`api.ui.registerContextMenuItem`)
*Requires `ui:contextmenu`.*

Add data-driven actions to right-click (desktop) and long-press (mobile) menus for tracks, albums, artists, playlists, and liked songs.

- `api.ui.registerContextMenuItem(options)` — Returns the registered item `id` (or `null` if invalid).
- `api.ui.unregisterContextMenuItem(id)`

```javascript
api.ui.registerContextMenuItem({
  target: 'track', // or 'album' | 'artist' | 'playlist' | 'liked' (or an array)
  id: 'play-song-radio',
  label: 'Play Song Radio',
  icon: 'radio', // Lucide icon name from Audion's Icon component
  priority: 20, // Lower renders first (default 50)
  multi: false, // Set true to show when multiple tracks are selected
  surfaces: ['library', 'search', 'discover', 'queue', 'player', 'home', 'sidebar'], // optional filter
  when: (ctx) => Boolean(ctx.track), // synchronous filter
  action: async (ctx) => {
    // ctx: { target, track?, selectedTracks?, album?, artist?, playlist?, getTracks(), surface, isMobile }
    const tracks = await ctx.getTracks();
    console.log(ctx.target, ctx.surface, tracks.length);
  },
  // Or provide a synchronous 1-level submenu:
  // submenu: (ctx) => [{ label: 'Option A', action: (c) => {} }]
});
```

- Context objects are shallow-frozen read-only snapshots. `ctx.getTracks()` lazily loads tracks for albums, artists, and playlists.
- Up to **3** matching plugin items render inline under one separator. When more than **3** items match, plugins with 2+ items are grouped into a per-plugin submenu (`<Plugin Name> ▸`); single-item plugins stay inline up to 5 top-level rows before overflowing into `More plugins ▸`.
- Errors thrown in `when()`, `submenu()`, or `action()` are isolated and logged (`action()` errors also display a toast).
- Items are automatically hidden when a plugin is disabled and removed when unloaded.

---

### Permissions

| Permission | Enforcement | Description |
|------------|-------------|-------------|
| `player:read` | Enforced | Read current track, time, playback state, and queue. |
| `player:control` | Enforced | Control playback, manage queue, and register stream providers/resolvers. |
| `library:read` | Enforced | Read library tracks and playlists. |
| `library:write` | Enforced | Modify library, playlists, downloads, likes, and covers. |
| `ui:inject` | Enforced | Register and remove elements in UI slots. |
| `ui:contextmenu` | Enforced | Register and remove items in track, album, artist, playlist, and liked-songs context menus. |
| `network:fetch` | Enforced | Use `api.fetch()` and `api.fetchBlob()`. |
| `storage:local` | Enforced | Use `api.storage` (and `api.settings`). |
| `settings:write` | Runtime-accepted | Accepted alongside `storage:local` for `api.settings.setDownloadLocation()`. |
| `lyrics:read` | Declared-only | Declare intent to read lyrics (`api.lyrics` is always exposed). |
| `lyrics:write` | Declared-only | Declare intent to modify/save lyrics. |
| `system:notify` | Declared-only | Declare intent to show system notifications. |

---

### Publishing to the Marketplace

Audion's community marketplace is indexed automatically into `dupitydumb/audion-plugins` (`registry/main/registry.json`) every 6 hours or via a `plugin-released` repository dispatch.

#### How to Publish
1. **Host on GitHub**: Create a public GitHub repository for your plugin.
2. **Add the Topic**: Add the `audion-plugins` topic to your repository settings.
3. **Root `plugin.json`**: Place a valid `plugin.json` at the root of your default branch with `name`, `version`, `author`, `type`, `entry`, and `permissions`.
4. **Single-File Entry Bundle**: `install_plugin` fetches only `plugin.json`, `entry`, and relative `icon` from raw GitHub (it does not download zip archives or walk directories). Bundle multi-file JS plugins into your single `entry` file.
5. **Integrity (Recommended)**: Include `sha256` or `integrity` in `plugin.json` so Audion verifies the downloaded entry bytes.

#### Deep-Link Installation
Users can install your plugin in one click via:

```text
audion://install-plugin?url=https://github.com/username/my-plugin
```

*Note: Skins are local-only and are not indexed by the plugin registry.*

---

## Part 2: Audion Skins

Audion supports visual skins in two formats:
1. **`.audionskin` v2 JSON packages** (portable single-file JSON themes)
2. **Modular folder skins** (`skin.ini`, `user.css`, `effect.js`)

### Skin Directory & Precedence

Place skins in Audion's skins directory:
- **Windows**: `%APPDATA%\audion\skins\`
- **macOS**: `~/Library/Application Support/audion/skins/`
- **Linux**: `~/.config/audion/skins/`

If both a folder skin (e.g., `skins/winamp-classic/`) and a standalone file (`skins/winamp-classic.audionskin`) share the same name, the **folder skin takes precedence**.

---

### Format 1: `.audionskin` (v2 JSON)

```json
{
  "version": 2,
  "name": "My Skin",
  "author": "Your Name",
  "description": "Custom Audion theme",
  "accentColor": "#FA243C",
  "mode": "dark",
  "customColors": {
    "bgBase": "#1E1E1E",
    "bgElevated": "#2A2A2C",
    "bgSurface": "#2A2A2C",
    "bgHighlight": "#38383A",
    "textPrimary": "#FFFFFF",
    "textSecondary": "#B3B3B3",
    "textSubdued": "#737373",
    "borderColor": "#333333",
    "sidebarBg": "#141414",
    "playerBg": "#181818"
  },
  "background": {
    "type": "none",
    "value": "",
    "opacity": 1,
    "blur": 0,
    "fixed": false
  },
  "animation": {
    "reducedMotion": false,
    "pageTransition": "fade",
    "playerVisualization": "none",
    "hoverScale": false,
    "accentPulse": false,
    "transitionSpeed": "normal"
  },
  "activeScheme": "Dark",
  "schemes": {
    "Dark": {
      "name": "Dark",
      "mode": "dark",
      "accentColor": "#FA243C",
      "customColors": { "bgBase": "#1E1E1E" }
    }
  },
  "customCss": "/* optional CSS injected into #audion-skin-css */",
  "customJs": "/* optional canvas effect body */"
}
```

#### Schema Notes & Sanitization Rules
- `version`: `1` or `2` (use `2` for current skins).
- `accentColor`: Mandatory 6-digit or 8-digit hex string (e.g., `#FA243C`).
- `mode`: `"dark" | "light" | "system"`.
- `customColors`: Supports the 10 keys `bgBase`, `bgElevated`, `bgSurface`, `bgHighlight`, `textPrimary`, `textSecondary`, `textSubdued`, `borderColor`, `sidebarBg`, `playerBg`. Note that `parseSkinPackage` only retains 6/8-digit hex values in `customColors` and falls back to mode defaults for `rgba()` values.
- `background`: `type` is `"none" | "color" | "gradient" | "image" | "video"`, `opacity` is `0..1`, `blur` is `0..40`, `fixed` is `boolean`. Note that `image` and `video` backgrounds are blanked and downgraded to `"none"` on parse/export.
- `animation`: `reducedMotion` (`boolean`), `pageTransition` (`"none" | "fade" | "slide" | "scale"`), `playerVisualization` (`"none" | "bars" | "wave" | "blur-pulse"`), `hoverScale` (`boolean`), `accentPulse` (`boolean`), `transitionSpeed` (`"slow" | "normal" | "fast"`).
- `schemes` / `activeScheme`: Named color-scheme presets selectable in the theme UI.
- `customCss`: Injected into `<style id="audion-skin-css">`.
- `customJs`: Executed as `new Function('canvas', 'ctx', 'accent', js)` targeting `#audion-effect-layer`, and must return a cleanup function (e.g., to cancel `requestAnimationFrame`). Gated behind the user's `allowCustomJs` setting.

---

### Format 2: Modular Folder Skins

A folder skin lives at `skins/<skin-name>/` and can contain up to three files:

1. **`skin.ini`** — Metadata and color schemes:
   - `[Metadata]` (also accepts `[Theme]`, `[Skin]`, `[Setting]`): `name`, `author`, `description`, `version`, `accent` (or `accentColor`).
   - `[<SchemeName>]`: `mode`, `accentColor`, plus any of the 10 `customColors` keys (`bgBase`, `bgElevated`, `bgSurface`, `bgHighlight`, `textPrimary`, `textSecondary`, `textSubdued`, `borderColor`, `sidebarBg`, `playerBg`).
2. **`user.css`** — Custom stylesheet mapped to `customCss` (`<style id="audion-skin-css">`).
3. **`effect.js`** — Custom canvas overlay script mapped to `customJs` (receives `canvas`, `ctx`, `accent`; must return a cleanup function; gated by `allowCustomJs`).

#### `--skin-*` CSS Variables

Audion forwards the active skin's resolved palette to `document.documentElement` so `user.css` and `customCss` can reference them:

- `--skin-accent`
- `--skin-accent-hover`
- `--skin-bg-base`
- `--skin-bg-elevated`
- `--skin-bg-surface`
- `--skin-bg-highlight`
- `--skin-text-primary`
- `--skin-text-secondary`
- `--skin-text-subdued`
- `--skin-border`
- `--skin-sidebar-bg`
- `--skin-player-bg`

See `skins/winamp-classic/`, `skins/apple-music/`, and `skins/braun-hifi/` for complete reference implementations.
