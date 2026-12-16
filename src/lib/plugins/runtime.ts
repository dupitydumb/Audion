// Plugin loader for JS and WASM plugins
import type { AudionPluginManifest } from './schema';
import { PLUGIN_PERMISSIONS, type CrossPluginAccess } from './schema';
import { get } from 'svelte/store';
import { convertFileSrc } from '@tauri-apps/api/core';
import {
  currentTrack,
  isPlaying,
  currentTime,
  duration,
  queue,
  queueIndex,
  userQueueCount,
  togglePlay,
  playTrack,
  playTracks,
  nextTrack,
  previousTrack,
  seek,
  pluginEvents,
  addToQueue,
  removeFromQueue,
  reorderQueue,
  clearUpcoming
} from '$lib/stores/player';
import { tracks, playlists, loadLibrary, refreshAll } from '$lib/stores/library';
import { loadLikedTracks, likedTrackIds } from '$lib/stores/liked';
import { likeTrack, unlikeTrack } from '$lib/api/tauri';
import { PluginStorage } from './plugin-storage';
import { RateLimiter, RATE_LIMITS } from './rate-limiter';
import type { EventListener } from './event-emitter';
import { uiSlotManager, type UISlotName } from './ui-slots';
import { appSettings } from '$lib/stores/settings';
import { theme } from '$lib/stores/theme';
import { invoke } from '@tauri-apps/api/core';
import { html5RegisterRawBlobUrl, html5ClearPreload } from '$lib/services/html5-audio';
import {
  globalProviders,
  type StreamProvider,
  type MetadataProvider,
  type LyricsProvider,
} from './providers';
import {
  registerPlaylistGenerator as registerGeneratorGlobal,
  unregisterPlaylistGenerator as unregisterGeneratorGlobal,
  unregisterPluginPlaylistGenerators,
  generatePlaylistTracks,
  playGeneratedPlaylist,
  saveTracksAsPlaylist,
  type PlaylistGenerator,
  type GeneratedTrack,
} from './playlist-generators';

export type { PlaylistGenerator, GeneratedTrack };

// Cross-Plugin Permission Manager
class PluginPermissionManager {
  private pluginDir: string;
  private permissionCache: Map<string, CrossPluginAccess[]> = new Map();

  constructor(pluginDir: string) {
    this.pluginDir = pluginDir;
  }

  // Check if caller can access target plugin's method
  async checkAccess(
    callerPlugin: string,
    targetPlugin: string,
    method: string
  ): Promise<boolean> {
    try {
      // Check cache first
      const cached = this.permissionCache.get(callerPlugin);
      if (cached) {
        return cached.some(
          (access) =>
            access.plugin === targetPlugin && access.methods.includes(method)
        );
      }

      // Load from backend - backend handles safe name conversion internally
      // and returns display names in cross_plugin_access (e.g., "Tidal Search")
      const permissions = await invoke<CrossPluginAccess[]>(
        'get_cross_plugin_permissions',
        {
          pluginName: callerPlugin,
          pluginDir: this.pluginDir,
        }
      );

      this.permissionCache.set(callerPlugin, permissions);

      // Compare using display names (both callerPlugin and targetPlugin are display names)
      return permissions.some(
        (access) =>
          access.plugin === targetPlugin && access.methods.includes(method)
      );
    } catch (error) {
      console.error(
        `[PluginPermissionManager] Failed to check access for "${callerPlugin}" -> "${targetPlugin}.${method}":`,
        error
      );
      return false;
    }
  }

  // Clear cache for a specific plugin (call when plugin is reloaded)
  clearCache(pluginName?: string) {
    if (pluginName) {
      this.permissionCache.delete(pluginName);
    } else {
      this.permissionCache.clear();
    }
  }

  // Validate access and throw error if denied
  async validateAccess(
    callerPlugin: string,
    targetPlugin: string,
    method: string
  ): Promise<void> {
    const hasAccess = await this.checkAccess(
      callerPlugin,
      targetPlugin,
      method
    );

    if (!hasAccess) {
      throw new Error(
        `Permission denied: Plugin "${callerPlugin}" is not authorized to call "${targetPlugin}.${method}". ` +
        `Add this to your plugin.json:\n` +
        `"cross_plugin_access": [{"plugin": "${targetPlugin}", "methods": ["${method}"]}]`
      );
    }
  }
}

// search registry types 

export interface SearchQuery {
  title: string;
  artist?: string;
  isrc?: string;
  duration_ms?: number;
}

export interface SearchResult {
  sourceId: string;
  status: 'success' | 'error' | 'not_found';

  // on success
  title?: string;
  artist?: string;
  album?: string;
  duration?: number;
  external_id?: string;
  source_type?: string;
  format?: string | null;
  bitrate?: number | null;
  track_number?: number | null;
  disc_number?: number | null;
  cover_url?: string | null;
  // Identifiers
  musicbrainz_recording_id?: string | null;

  // Catch-all for source-specific extras that don't map to a schema column
  // (ISRC, composer, replay gain, quality tier, source-internal flags).
  // Stored as-is in the metadata_json column . callers can read it back via raw.
  metadata_json?: Record<string, any> | null;
  score?: number;
  raw?: any;

  // on error
  error?: Error;
}

// search source handler receives query and an onResult callback
// it must call onResult exactly once with status like success, not_found,error
// runtime uses this guarantee to know when all sources have reported back
export type SearchSourceHandler = (
  query: SearchQuery,
  onResult: (result: SearchResult) => void
) => void;

// cover source types
export interface CoverQuery {
  title: string;
  artist?: string;
  album?: string;
  type?: 'cover' | 'artist';
}

export interface CoverResult {
  sourceId: string;
  status: 'success' | 'not_found' | 'error';
  url?: string | null;
  // optional priority hint
  // lower = preferred. providers set this if they want to signal confidence
  // the calling plugin decides what to do with it
  priority?: number;
  error?: Error;
}

// cover source handler must call onResult exactly once
export type CoverSourceHandler = (
  query: CoverQuery,
  onResult: (result: CoverResult) => void
) => void;

// Playlist Generator types are imported and re-exported from ./playlist-generators

export interface WasmPluginExports {
  init?: () => void;
  start?: () => void;
  stop?: () => void;
  destroy?: () => void;
  memory?: WebAssembly.Memory;
}

export interface LoadedPlugin {
  manifest: AudionPluginManifest;
  instance: WasmPluginExports | any;
  enabled: boolean;
  grantedPermissions: string[];
  loadedAt: number;
  storage: PluginStorage;
  rateLimiters: {
    api: RateLimiter;
    storage: RateLimiter;
  };
  // removed : eventListeners: Map<string, EventListener[]>;
  // Instead, track event subscriptions by plugin name in EventEmitter
}

export interface PluginRuntimeConfig {
  pluginDir: string;
  onError?: (pluginName: string, error: Error) => void;
  onLoad?: (plugin: LoadedPlugin) => void;
}

export class PluginRuntime {
  plugins: Map<string, LoadedPlugin> = new Map();
  private grantedPermissions: Map<string, string[]> = new Map();
  private config: PluginRuntimeConfig;
  // Track which plugin registered which stream resolver
  private streamResolverOwners: Map<string, string> = new Map(); // sourceType -> pluginName

  // Stream resolvers: map of source_type -> resolver function
  // Resolver takes (external_id, options?) and returns Promise<string | null> (stream URL)
  streamResolvers: Map<string, (externalId: string, options?: any) => Promise<string | null>> = new Map();
  private blobSourceUrls: Map<string, string> = new Map();

  // search sources: map of sourceId => handler function
  private searchSources: Map<string, SearchSourceHandler> = new Map();
  // track which plugin owns which source (for cleanup on unload)
  private searchSourceOwners: Map<string, string> = new Map(); // sourceId => pluginName

  // cover sources: map of sourceId => handler function
  private coverSources: Map<string, CoverSourceHandler> = new Map();
  private coverSourceOwners: Map<string, string> = new Map(); // sourceId => pluginName

  // permission manager
  permissionManager: PluginPermissionManager;

  // Private registry for plugin instances and their APIs
  // Inaccessible to other scripts or plugins
  private registry = new WeakMap<object, Record<string, any>>();
  // Track which plugin name is currently being registered (for handoff)
  private handoffName: string | null = null;
  private handoffInstance: any | null = null;

  constructor(config: PluginRuntimeConfig) {
    this.config = config;
    this.permissionManager = new PluginPermissionManager(config.pluginDir);
  }

  // Helper: Get safe folder name from manifest (prefers explicit safe_name)
  private getSafeName(manifest: AudionPluginManifest): string {
    return manifest.safe_name || manifest.name.replace(/\s+/g, '-').toLowerCase();
  }

  // Helper: Get plugin script URL for browser loading (converts filesystem path to asset URL)
  private getPluginScriptUrl(manifest: AudionPluginManifest): string {
    const safeName = this.getSafeName(manifest);
    const filePath = `${this.config.pluginDir}/${safeName}/${manifest.entry}`;
    return convertFileSrc(filePath);
  }

  // Helper: Get plugin WASM URL for browser loading (converts filesystem path to asset URL)
  private getPluginWasmUrl(manifest: AudionPluginManifest): string {
    const safeName = this.getSafeName(manifest);
    const filePath = `${this.config.pluginDir}/${safeName}/${manifest.entry}`;
    return convertFileSrc(filePath);
  }

  // Helper: Get raw plugin directory path for backend operations (NO conversion)
  private getPluginDirPath(): string {
    return this.config.pluginDir;
  }

  // Create rate limiters for a plugin
  private createRateLimiters() {
    return {
      api: new RateLimiter(RATE_LIMITS.API_CALLS),
      storage: new RateLimiter(RATE_LIMITS.STORAGE_WRITES)
    };
  }

  // Grant permissions for a plugin
  grantPermissions(pluginName: string, permissions: string[]): void {
    const current = this.grantedPermissions.get(pluginName) || [];
    const combined = [...new Set([...current, ...permissions])];
    this.grantedPermissions.set(pluginName, combined);
  }

  // Revoke all permissions for a plugin
  revokePermissions(pluginName: string): void {
    this.grantedPermissions.delete(pluginName);
  }

  // Check if plugin has a specific permission granted
  hasPermission(pluginName: string, permission: string): boolean {
    const granted = this.grantedPermissions.get(pluginName) || [];
    return granted.includes(permission);
  }

  // Load a JS plugin via blob URL script injection (CSP-safe, no unsafe-eval required)
  private async loadJsPlugin(manifest: AudionPluginManifest): Promise<LoadedPlugin> {
    const url = this.getPluginScriptUrl(manifest);

    try {
      const response = await fetch(url);
      if (!response.ok) {
        throw new Error(`Failed to fetch JS plugin: ${response.statusText}`);
      }

      const code = await response.text();

      // Clear handoff before start
      this.handoffName = manifest.name;
      this.handoffInstance = null;

      // Create a unique callback name for this plugin
      const callbackId = `__audion_plugin_${Date.now()}_${Math.random().toString(36).slice(2)}`;

      // Set up the registration callback on window temporarily
      (window as any)[callbackId] = (instance: any) => {
        if (this.handoffName === manifest.name) {
          this.handoffInstance = instance;
        }
      };

      // Wrap the plugin code to provide Audion.register in scope and CommonJS module/exports support
      // This creates a closure that doesn't require eval
      const wrappedCode = `
(function() {
  const module = { exports: {} };
  const exports = module.exports;
  const Audion = {
    register: function(instance) {
      if (window["${callbackId}"]) {
        window["${callbackId}_handled"] = true;
        window["${callbackId}"](instance);
      }
    }
  };
  try {
    ${code}
  } catch (err) {
    console.error("[PluginRuntime] Script error in ${manifest.name}:", err);
    throw err;
  }
  if (!window["${callbackId}_handled"]) {
    const exp = (module.exports && (module.exports.default || module.exports)) || exports;
    if (exp && typeof exp === 'object' && Object.keys(exp).length > 0) {
      if (window["${callbackId}"]) {
        window["${callbackId}"](exp);
      }
    }
  }
})();
`;

      // Execute via blob URL script injection (CSP-safe)
      await this.executeViaBlob(wrappedCode, manifest.name);

      // Clean up callback
      delete (window as any)[callbackId];
      delete (window as any)[`${callbackId}_handled`];

      // Check for instance via handoff or legacy global patterns
      let instance = this.handoffInstance;
      if (!instance) {
        // Fallback for older plugins still using window globals
        const globalName = manifest.name.replace(/\s+/g, '');
        instance = (window as any)[globalName] ||
          (window as any)[manifest.name] ||
          (window as any).AudionPlugin;
      }

      if (!instance) {
        throw new Error(`Plugin ${manifest.name} did not register an instance`);
      }

      // If instance is an SFLX or provider object without standard lifecycle methods, wrap it
      if (typeof instance === 'object' && !instance.init && (instance.getMediaSource || instance.getStream || instance.resolveStream || instance.search || instance.getLyric || instance.getLyrics)) {
        const raw = instance;
        instance = {
          name: manifest.name,
          init: () => {
            const getStreamFn = raw.getMediaSource || raw.getStream || raw.resolveStream || raw.getStreamUrl || raw.getAudioUrl || raw.play;
            if (typeof getStreamFn === 'function') {
              const streamProvider: StreamProvider = {
                id: manifest.safe_name || manifest.name,
                name: manifest.name,
                version: manifest.version,
                getStream: async (songId: string, quality?: string) => {
                  const item = { id: songId, songId, title: songId };
                  let res: any = null;
                  try { res = await getStreamFn(songId, quality); } catch { res = await getStreamFn(item, quality); }
                  if (!res) { try { res = await getStreamFn(item, quality); } catch { return null; } }
                  if (!res) return null;
                  if (typeof res === 'string') return { url: res };
                  return res;
                }
              };
              globalProviders.registerStreamProvider(streamProvider, manifest.name);
            }
            if (typeof raw.search === 'function') {
              const metaProvider: MetadataProvider = {
                id: manifest.safe_name || manifest.name,
                name: manifest.name,
                version: manifest.version,
                search: async (query: string, type: any = 'all', page: number = 1) => {
                  const res = await raw.search(query, page, type);
                  const list = Array.isArray(res) ? res : res?.tracks || res?.songs || res?.data || [];
                  const tracks = list.map((item: any) => ({
                    id: String(item.id || item.songId || item.mid || ''),
                    title: String(item.title || item.name || 'Unknown'),
                    artist: typeof item.artist === 'string' ? item.artist : (Array.isArray(item.artists) ? item.artists.map((a: any) => typeof a === 'string' ? a : a.name).join(', ') : 'Unknown'),
                    album: typeof item.album === 'string' ? item.album : item.album?.name,
                    duration: item.duration || item.interval,
                    cover_url: item.cover_url || item.pic || item.cover,
                    source_type: manifest.safe_name || manifest.name,
                  }));
                  return { tracks };
                }
              };
              globalProviders.registerMetadataProvider(metaProvider, manifest.name);
            }
            const getLyricFn = raw.getLyric || raw.getLyrics;
            if (typeof getLyricFn === 'function') {
              const lyricProvider: LyricsProvider = {
                id: manifest.safe_name || manifest.name,
                name: manifest.name,
                version: manifest.version,
                getLyrics: async (track: any) => {
                  const item = { id: track.id || track.external_id, title: track.title, artist: track.artist, duration: track.duration };
                  let res: any = null;
                  try { res = await getLyricFn(track.title, track.artist, track.duration); } catch { res = await getLyricFn(item); }
                  if (!res) { try { res = await getLyricFn(item); } catch { return null; } }
                  if (!res) return null;
                  if (typeof res === 'string') {
                    return { lines: [{ time: 0, text: res }], source: manifest.name, format: 'lrc' };
                  }
                  return res;
                }
              };
              globalProviders.registerLyricsProvider(lyricProvider, manifest.name);
            }
          },
          start: () => {},
          stop: () => {},
          destroy: () => {
            globalProviders.unregisterPluginProviders(manifest.name);
          }
        };
      }

      // Cleanup global if it was used
      const globalName = manifest.name.replace(/\s+/g, '');
      if ((window as any)[globalName]) delete (window as any)[globalName];
      if ((window as any).AudionPlugin) delete (window as any).AudionPlugin;

      const api = this.getPluginApi(manifest.name);

      // Store in private registry
      this.registry.set(instance, api);

      const plugin: LoadedPlugin = {
        manifest,
        instance,
        enabled: true,
        grantedPermissions: this.grantedPermissions.get(manifest.name) || [],
        loadedAt: Date.now(),
        storage: new PluginStorage(manifest.name, this.config.pluginDir),
        rateLimiters: this.createRateLimiters(),
      };

      // Register plugin
      this.plugins.set(manifest.name, plugin);

      // Call init if available
      if (instance.init) {
        try {
          instance.init(api);
        } catch (err) {
          this.config.onError?.(manifest.name, err as Error);
        }
      }

      return plugin;
    } catch (err) {
      console.error(`[PluginRuntime] Failed to load JS plugin ${manifest.name}:`, err);
      throw err;
    } finally {
      this.handoffName = null;
      this.handoffInstance = null;
    }
  }

  // Execute JavaScript code via blob URL script injection (CSP-safe alternative to eval/new Function)
  private executeViaBlob(code: string, pluginName: string): Promise<void> {
    return new Promise((resolve, reject) => {
      const blob = new Blob([code], { type: 'application/javascript' });
      const blobUrl = URL.createObjectURL(blob);

      const script = document.createElement('script');
      script.id = `plugin-${pluginName.replace(/\s+/g, '-')}`;
      script.src = blobUrl;

      script.onload = () => {
        // Clean up blob URL after execution
        URL.revokeObjectURL(blobUrl);
        resolve();
      };

      script.onerror = () => {
        URL.revokeObjectURL(blobUrl);
        script.remove();
        reject(new Error(`Failed to execute plugin script: ${pluginName}`));
      };

      document.head.appendChild(script);
    });
  }

  // Load a WASM plugin
  private async loadWasmPlugin(manifest: AudionPluginManifest): Promise<LoadedPlugin> {
    // Use helper to get browser-loadable URL (handles path conversion internally)
    const wasmUrl = this.getPluginWasmUrl(manifest);

    try {
      const response = await fetch(wasmUrl);
      if (!response.ok) {
        throw new Error(`Failed to fetch WASM: ${response.statusText}`);
      }

      const wasmBuffer = await response.arrayBuffer();
      const imports = {
        audion: this.getWasmImports(manifest.name),
        env: this.getWasmEnv()
      };

      const { instance } = await WebAssembly.instantiate(wasmBuffer, imports);
      const exports = instance.exports as WasmPluginExports;

      const plugin: LoadedPlugin = {
        manifest,
        instance: exports,
        enabled: true,
        grantedPermissions: this.grantedPermissions.get(manifest.name) || [],
        loadedAt: Date.now(),
        storage: new PluginStorage(manifest.name, this.config.pluginDir),
        rateLimiters: this.createRateLimiters(),
      };

      // Call lifecycle hooks
      if (exports.init) {
        exports.init();
      }

      return plugin;
    } catch (err) {
      this.config.onError?.(manifest.name, err as Error);
      throw err;
    }
  }

  // Get WASM imports based on granted permissions
  private getWasmImports(pluginName: string): Record<string, Function> {
    const api: Record<string, Function> = {};

    if (this.hasPermission(pluginName, 'player:control')) {
      api.play = () => this.callHost(pluginName, 'player.play');
      api.pause = () => this.callHost(pluginName, 'player.pause');
      api.seek = (time: number) => this.callHost(pluginName, 'player.seek', time);
      api.next = () => this.callHost(pluginName, 'player.next');
      api.prev = () => this.callHost(pluginName, 'player.prev');
    }

    if (this.hasPermission(pluginName, 'player:read')) {
      api.getCurrentTime = () => this.callHost(pluginName, 'player.getCurrentTime');
      api.getDuration = () => this.callHost(pluginName, 'player.getDuration');
      api.isPlaying = () => this.callHost(pluginName, 'player.isPlaying');
    }

    if (this.hasPermission(pluginName, 'library:read')) {
      api.getTracks = () => this.callHost(pluginName, 'library.getTracks');
      api.getPlaylists = () => this.callHost(pluginName, 'library.getPlaylists');
    }

    if (this.hasPermission(pluginName, 'library:write')) {
      api.refreshLibrary = () => this.callHost(pluginName, 'library.refresh');
    }

    if (this.hasPermission(pluginName, 'ui:inject')) {
      // For WASM, we pass the raw HTML string
      api.injectUI = (slot: string, html: string, priority: number) =>
        this.callHost(pluginName, 'ui.inject', slot, html, priority);
    }

    if (this.hasPermission(pluginName, 'storage:local')) {
      api.storageGet = (key: string) => this.callHost(pluginName, 'storage.get', key);
      api.storageSet = (key: string, value: string) => this.callHost(pluginName, 'storage.set', key, value);
    }

    // Log for ungated functions
    api.log = (_ptr: number, _len: number) => {
      // WASM string logging - would need memory access for full implementation
    };

    return api;
  }

  // Minimal WASM env imports
  private getWasmEnv(): Record<string, Function> {
    return {
      abort: () => { throw new Error('WASM aborted'); }
    };
  }

  // Host function call dispatcher for WASM plugins
  private async callHost(pluginName: string, method: string, ...args: any[]): Promise<any> {
    const plugin = this.plugins.get(pluginName);
    if (!plugin) {
      console.error(`[PluginRuntime] Plugin not found: ${pluginName}`);
      return null;
    }

    // Rate limit API calls
    if (!plugin.rateLimiters.api.tryConsume()) {
      console.warn(`[PluginRuntime:${pluginName}] Rate limited`);
      return null;
    }

    // Try WASM-specific methods first
    const wasmResult = this.callWasmHost(pluginName, method, ...args);
    if (wasmResult !== undefined) {
      return wasmResult;
    }

    // Then try activity/playlist methods
    const activityResult = await this.callActivityHost(pluginName, method, ...args);
    if (activityResult !== undefined) {
      return activityResult;
    }

    // Finally try playlist methods
    return await this.callPlaylistHost(pluginName, method, ...args);
  }

  // WASM-specific host methods
  private callWasmHost(pluginName: string, method: string, ...args: any[]): any {
    const plugin = this.plugins.get(pluginName);
    if (!plugin) return undefined;

    switch (method) {
      // Player read APIs
      case 'player.getCurrentTrack':
        return get(currentTrack);

      case 'player.isPlaying':
        return get(isPlaying);

      case 'player.getCurrentTime':
        return get(currentTime);

      case 'player.getDuration':
        return get(duration);

      case 'player.getQueue':
        return get(queue);

      // Player control APIs
      case 'player.play':
        if (!get(isPlaying)) togglePlay();
        return true;

      case 'player.pause':
        if (get(isPlaying)) togglePlay();
        return true;

      case 'player.togglePlay':
        togglePlay();
        return true;

      case 'player.next':
        nextTrack();
        return true;

      case 'player.prev':
        previousTrack();
        return true;

      case 'player.seek':
        if (typeof args[0] === 'number') {
          seek(args[0]);
          return true;
        }
        return false;

      // Queue manipulation APIs
      case 'player.addToQueue':
        if (Array.isArray(args[0])) {
          addToQueue(args[0]);
          return true;
        }
        return false;

      case 'player.removeFromQueue':
        if (typeof args[0] === 'number') {
          removeFromQueue(args[0]);
          return true;
        }
        return false;

      case 'player.reorderQueue':
        if (typeof args[0] === 'number' && typeof args[1] === 'number') {
          reorderQueue(args[0], args[1]);
          return true;
        }
        return false;

      case 'player.clearUpcoming':
        clearUpcoming();
        return true;

      // Play a full queue with a starting track index
      case 'player.playQueue':
        if (Array.isArray(args[0]) && args[0].length > 0) {
          const queueTracks = args[0];
          const startIndex = typeof args[1] === 'number' ? Math.max(0, Math.min(args[1], queueTracks.length - 1)) : 0;
          const context = args[2] && (args[2].type === 'playlist' || args[2].type === 'album' || args[2].type === 'artist')
            ? args[2]
            : { type: 'playlist' as const, displayName: pluginName };

          html5ClearPreload();
          playTracks(queueTracks, startIndex, context);
          return true;
        }
        return false;

      // Set current track (for streaming plugins like Tidal / YouTube Music)
      case 'player.setTrack':
        if (args[0]) {
          const track = args[0];

          html5ClearPreload();
          playTracks([track], 0, { type: 'playlist' as const, displayName: pluginName });
          return true;
        }
        return false;

      // UI Injection APIs
      case 'ui.inject':
        // args: [slotName, html, priority]
        if (typeof args[0] === 'string' && typeof args[1] === 'string') {
          const slotName = args[0] as UISlotName;
          const html = args[1];
          const priority = typeof args[2] === 'number' ? args[2] : 50;

          // Create a container element for the HTML
          const element = document.createElement('div');
          element.className = 'menu-item';
          element.innerHTML = html;

          uiSlotManager.addContent(slotName, {
            pluginName,
            element,
            priority
          });
          return true;
        }
        return false;

      // Storage APIs (using PluginStorage)
      case 'storage.get':
        return plugin.storage.get(args[0]);

      case 'storage.set':
        // Rate limit storage writes
        if (!plugin.rateLimiters.storage.tryConsume()) {
          console.warn(`[PluginRuntime:${pluginName}] Storage write rate limited`);
          return false;
        }
        return plugin.storage.set(args[0], args[1]);

      // Library Write APIs
      case 'library.downloadTrack':
        // args: [options: { url, filename, metadata, downloadPath? }]
        const options = args[0];
        if (!options || !options.url || !options.filename) {
          console.warn(`[PluginRuntime] Invalid download options`);
          return null;
        }

        // Determine target directory: prefer plugin-provided path, fallback to global app setting
        const globalDownloadLocation = get(appSettings).downloadLocation;
        // Accept both 'path' and 'downloadPath' properties from plugins
        const requestedPath = (options.path && typeof options.path === 'string' && options.path.trim() !== '')
          ? options.path
          : (options.downloadPath && typeof options.downloadPath === 'string' && options.downloadPath.trim() !== '')
            ? options.downloadPath
            : null;
        const targetDir = requestedPath || globalDownloadLocation;

        if (!targetDir) {
          console.warn(`[PluginRuntime] No download location set (neither plugin nor app settings)`);
          throw new Error('No download location configured in settings');
        }

        const fullPath = `${targetDir}/${options.filename}`;

        // Call Rust command
        return invoke('download_and_save_audio', {
          input: {
            url: options.url,
            path: fullPath,
            title: options.metadata?.title || null,
            artist: options.metadata?.artist || null,
            album: options.metadata?.album || null,
            track_number: options.metadata?.trackNumber || null,
            cover_url: options.metadata?.coverUrl || null,
            headers: options.headers || null
          }
        }).then(async (savedPath) => {
          // Auto-rescan library for the directory actually used
          try {
            await invoke('scan_music', { paths: [targetDir] });
          } catch (e) {
            console.warn('[PluginRuntime] Auto-rescan failed', e);
          }
          return savedPath;
        });

      case 'library.refresh':
        return refreshAll();

      case 'library.getTracks':
        return get(tracks);

      case 'library.getPlaylists':
        return get(playlists);

      case 'library.getLikedTrackIds':
        return Array.from(get(likedTrackIds));

      case 'library.addExternalTrack':
        // args: [trackData: { title, artist, album?, duration?, cover_url?, source_type, external_id, format?, bitrate?, stream_url, liked? }]
        const trackData = args[0];
        if (!trackData || !trackData.title || !trackData.artist || !trackData.source_type || !trackData.external_id) {
          console.warn(`[PluginRuntime] Invalid external track data`);
          return Promise.resolve(null);
        }

        // Call Rust command to add external track
        return (async () => {
          const trackId = await invoke<number>('add_external_track', {
            track: {
              title: trackData.title,
              artist: trackData.artist,
              album: trackData.album || null,
              duration: trackData.duration || null,
              cover_url: trackData.cover_url || null,
              source_type: trackData.source_type,
              external_id: trackData.external_id,
              format: trackData.format || null,
              bitrate: trackData.bitrate || null,
              stream_url: trackData.stream_url || null,  // The decoded stream URL
              track_number: trackData.track_number || null,
              disc_number: trackData.disc_number || null,
              musicbrainz_recording_id: trackData.musicbrainz_recording_id || null,
              metadata_json: trackData.metadata_json
                ? JSON.stringify(trackData.metadata_json)
                : null,
            }
          });

          if (typeof trackId === 'number' && trackId > 0) {
            if (trackData.liked) {
              try {
                await likeTrack(trackId);
              } catch (likeErr) {
                console.warn(`[PluginRuntime] Failed to auto-like external track:`, likeErr);
              }
            }
            // Refresh stores so track appears instantly in Library and Liked Songs views
            try {
              await Promise.all([refreshAll(), loadLikedTracks()]);
            } catch (syncErr) {
              console.warn(`[PluginRuntime] Failed to refresh library stores:`, syncErr);
            }
          }

          return trackId;
        })();

      case 'library.likeTrack':
        // args: [trackId: number]
        if (typeof args[0] === 'number') {
          return (async () => {
            await likeTrack(args[0]);
            await loadLikedTracks();
            return true;
          })();
        }
        return false;

      case 'library.unlikeTrack':
        // args: [trackId: number]
        if (typeof args[0] === 'number') {
          return (async () => {
            await unlikeTrack(args[0]);
            await loadLikedTracks();
            return true;
          })();
        }
        return false;

      case 'library.removeTrack':
      case 'library.deleteTrack':
        // args: [trackId: number]
        if (typeof args[0] === 'number') {
          return (async () => {
            try {
              const ok = await invoke<boolean>('delete_track', { trackId: args[0] });
              await Promise.all([
                refreshAll(),
                loadLikedTracks()
              ]);
              return ok;
            } catch (err) {
              console.warn('[PluginRuntime] deleteTrack failed:', err);
              return false;
            }
          })();
        }
        return false;

      case 'library.createPlaylist':
        // args: [name, coverUrl?]
        return invoke('create_playlist', { name: args[0], coverUrl: args[1] || null });

      case 'library.addTrackToPlaylist':
        // args: [playlistId, trackId]
        if (typeof args[0] !== 'number' || typeof args[1] !== 'number') return false;
        return invoke('add_track_to_playlist', { playlistId: args[0], trackId: args[1] });

      case 'library.updatePlaylistCover':
        // args: [playlistId, coverUrl]
        if (typeof args[0] !== 'number') return false;
        return invoke('update_playlist_cover', { playlistId: args[0], coverUrl: args[1] || null });

      case 'library.updateTrackCoverUrl':
        // args: [trackId, coverUrl]
        if (typeof args[0] !== 'number') return false;
        return invoke('update_track_cover_url', { trackId: args[0], coverUrl: args[1] || null });

      case 'library.updateTrackMetadata':
        // args: [trackId, metadata, options?]
        if (typeof args[0] !== 'number' || !args[1] || typeof args[1] !== 'object') {
          throw new Error('Invalid trackId or metadata object');
        }
        return (async () => {
          const trackId = args[0] as number;
          const rawMeta = args[1] as Record<string, any>;
          const options = (args[2] && typeof args[2] === 'object' ? args[2] : {}) as {
            writeToFile?: boolean;
            mergeMetadataJson?: boolean;
          };

          const payload: Record<string, any> = {};
          if ('title' in rawMeta && typeof rawMeta.title === 'string') payload.title = rawMeta.title;
          if ('artist' in rawMeta && typeof rawMeta.artist === 'string') payload.artist = rawMeta.artist;
          if ('album' in rawMeta) payload.album = rawMeta.album ?? null;
          if ('track_number' in rawMeta) payload.track_number = rawMeta.track_number ?? null;
          if ('disc_number' in rawMeta) payload.disc_number = rawMeta.disc_number ?? null;
          if ('duration' in rawMeta) payload.duration = rawMeta.duration ?? null;
          if ('cover_url' in rawMeta) payload.cover_url = rawMeta.cover_url ?? null;

          if ('metadata_json' in rawMeta) {
            if (rawMeta.metadata_json === null) {
              payload.metadata_json = null;
            } else if (typeof rawMeta.metadata_json === 'object') {
              let nextJson: Record<string, any> = rawMeta.metadata_json;
              if (options.mergeMetadataJson !== false) {
                const existingTrack = get(tracks).find((t) => t.id === trackId);
                if (existingTrack?.metadata_json) {
                  try {
                    const parsed = JSON.parse(existingTrack.metadata_json);
                    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
                      nextJson = { ...parsed, ...rawMeta.metadata_json };
                    }
                  } catch {
                    // Replace if existing metadata_json is malformed
                  }
                }
              }
              payload.metadata_json = JSON.stringify(nextJson);
            } else if (typeof rawMeta.metadata_json === 'string') {
              payload.metadata_json = rawMeta.metadata_json;
            }
          }

          const updatedTrack = await invoke<any>('update_track_metadata', {
            trackId,
            metadata: payload,
            writeToFile: Boolean(options.writeToFile),
          });

          try {
            await refreshAll();
          } catch (refreshErr) {
            console.warn('[PluginRuntime] Failed to refresh library after metadata update:', refreshErr);
          }

          const playing = get(currentTrack);
          if (playing && playing.id === trackId && updatedTrack) {
            currentTrack.set({ ...playing, ...updatedTrack });
          }

          return updatedTrack;
        })();

      case 'settings.setDownloadLocation':
        // args: [path]
        try {
          const newPath = args[0] || null;
          if (typeof (appSettings as any).setDownloadLocation === 'function') {
            (appSettings as any).setDownloadLocation(newPath);
            return true;
          }
        } catch (err) {
          console.warn('[PluginRuntime] Failed to set download location', err);
        }
        return false;

      default:
        // Not a WASM method
        return undefined;
    }
  }

  // Activity and Playlist generation host methods
  private async callActivityHost(_pluginName: string, method: string, ...args: any[]): Promise<any> {
    if (!method.startsWith('activity.')) {
      return undefined;
    }

    const { getTopTracks, getTopAlbums, getTopArtists, getRecentlyPlayed, getStatsSummary, getContinueListening, getListeningInsights } = await import('$lib/api/tauri');

    switch (method) {
      case 'activity.getTopTracks':
        return await getTopTracks(args[0] || 50);
      case 'activity.getTopAlbums':
        return await getTopAlbums(args[0] || 20);
      case 'activity.getTopArtists':
        return await getTopArtists(args[0] || 20);
      case 'activity.getRecentlyPlayed':
        return await getRecentlyPlayed(args[0] || 20);
      case 'activity.getContinueListening':
        return await getContinueListening(args[0] || 20);
      case 'activity.getStatsSummary':
        return await getStatsSummary();
      case 'activity.getListeningInsights':
        return await getListeningInsights(args[0] || '30d');
      case 'activity.getTrackAffinity': {
        const ids = Array.isArray(args[0]) ? args[0] : [];
        if (ids.length === 0) return [];
        return await invoke('get_track_affinity', { trackIds: ids });
      }
      default:
        return undefined;
    }
  }

  private async callPlaylistHost(pluginName: string, method: string, ...args: any[]): Promise<any> {
    const plugin = this.plugins.get(pluginName);
    if (!plugin) {
      return null;
    }

    switch (method) {
      case 'playlists.getGenerators':
        if (plugin.instance.generators) {
          return Array.from(plugin.instance.generators.values()).map((g: any) => ({
            id: g.id,
            name: g.name,
            description: g.description,
            paramsSchema: g.paramsSchema
          }));
        }
        return [];

      case 'playlists.generate': {
        const generatorId = args[0] as string;
        const params = args[1] || {};
        try {
          const result = await generatePlaylistTracks(generatorId, params, { pluginName });
          return result.tracks;
        } catch (error) {
          console.error(`[PluginRuntime] Failed to generate playlist:`, error);
          return [];
        }
      }

      case 'playlists.playGenerated': {
        const generatorId = args[0] as string;
        const params = args[1] || {};
        const context = args[2];
        try {
          return await playGeneratedPlaylist(generatorId, params, { pluginName, context });
        } catch (error) {
          console.error(`[PluginRuntime] Failed to play generated playlist:`, error);
          return false;
        }
      }

      case 'playlists.saveGenerated': {
        const name = args[0] as string;
        const tracksToSave = args[1] as any[];
        const coverUrl = args[2] as string | undefined;
        try {
          return await saveTracksAsPlaylist(name, tracksToSave, coverUrl);
        } catch (error) {
          console.error(`[PluginRuntime] Failed to save generated playlist:`, error);
          throw error;
        }
      }

      default:
        return null;
    }
  }

  // Get API surface for JS plugins
  private getPluginApi(pluginName: string): Record<string, any> {
    const plugin = this.plugins.get(pluginName);

    const api: Record<string, any> = {
      version: '1.0.0',
      pluginName
    };

    // Event system (always available)
    api.on = <K extends keyof import('./event-emitter').PluginEvents>(
      event: K,
      listener: EventListener
    ) => {
      // Pass plugin name for automatic tracking
      pluginEvents.on(event, listener, pluginName);
    };

    api.off = <K extends keyof import('./event-emitter').PluginEvents>(
      event: K,
      listener: EventListener
    ) => {
      pluginEvents.off(event, listener);
    };

    api.once = <K extends keyof import('./event-emitter').PluginEvents>(
      event: K,
      listener: EventListener
    ) => {
      pluginEvents.once(event, listener, pluginName);
    };

    if (this.hasPermission(pluginName, 'player:control')) {
      api.player = {
        play: () => this.callHost(pluginName, 'player.play'),
        pause: () => this.callHost(pluginName, 'player.pause'),
        seek: (time: number) => this.callHost(pluginName, 'player.seek', time),
        next: () => this.callHost(pluginName, 'player.next'),
        prev: () => this.callHost(pluginName, 'player.prev'),
        setTrack: (track: any) => this.callHost(pluginName, 'player.setTrack', track),
        playQueue: (tracks: any[], startIndex?: number, context?: any) => this.callHost(pluginName, 'player.playQueue', tracks, startIndex, context),
        addToQueue: (tracks: any[]) => this.callHost(pluginName, 'player.addToQueue', tracks),
        removeFromQueue: (index: number) => this.callHost(pluginName, 'player.removeFromQueue', index),
        reorderQueue: (from: number, to: number) => this.callHost(pluginName, 'player.reorderQueue', from, to),
        clearUpcoming: () => this.callHost(pluginName, 'player.clearUpcoming')
      };
    }

    if (this.hasPermission(pluginName, 'player:read')) {
      api.player = {
        ...api.player,
        getCurrentTime: () => this.callHost(pluginName, 'player.getCurrentTime'),
        getDuration: () => this.callHost(pluginName, 'player.getDuration'),
        isPlaying: () => this.callHost(pluginName, 'player.isPlaying'),
        getCurrentTrack: () => this.callHost(pluginName, 'player.getCurrentTrack'),
        getQueue: () => this.callHost(pluginName, 'player.getQueue')
      };
    }

    if (this.hasPermission(pluginName, 'storage:local')) {
      api.storage = {
        get: (key: string) => this.callHost(pluginName, 'storage.get', key),
        set: (key: string, value: any) => this.callHost(pluginName, 'storage.set', key, value)
      };
    }

    // Allow plugins to update certain app settings (download location)
    if (this.hasPermission(pluginName, 'settings:write') || this.hasPermission(pluginName, 'storage:local')) {
      api.settings = {
        setDownloadLocation: (path: string | null) => this.callHost(pluginName, 'settings.setDownloadLocation', path)
      };
    }

    if (this.hasPermission(pluginName, 'library:write')) {
      if (!api.library) api.library = {};
      api.library.downloadTrack = (options: any) => this.callHost(pluginName, 'library.downloadTrack', options);
      api.library.addExternalTrack = (trackData: {
        title: string;
        artist: string;
        album?: string | null;
        duration?: number | null;
        cover_url?: string | null;
        source_type: string;
        external_id: string;
        format?: string | null;
        bitrate?: number | null;
        stream_url?: string | null;
        track_number?: number | null;
        disc_number?: number | null;
        musicbrainz_recording_id?: string | null;
        metadata_json?: Record<string, any> | null;
        liked?: boolean;
      }) => this.callHost(pluginName, 'library.addExternalTrack', trackData);

      api.library.likeTrack = (trackId: number) => this.callHost(pluginName, 'library.likeTrack', trackId);
      api.library.unlikeTrack = (trackId: number) => this.callHost(pluginName, 'library.unlikeTrack', trackId);
      api.library.removeTrack = (trackId: number) => this.callHost(pluginName, 'library.removeTrack', trackId);
      api.library.deleteTrack = (trackId: number) => this.callHost(pluginName, 'library.deleteTrack', trackId);
      api.library.refresh = () => this.callHost(pluginName, 'library.refresh');
      api.library.createPlaylist = (name: string, coverUrl?: string) => this.callHost(pluginName, 'library.createPlaylist', name, coverUrl);
      api.library.addTrackToPlaylist = (playlistId: number, trackId: number) => this.callHost(pluginName, 'library.addTrackToPlaylist', playlistId, trackId);
      api.library.updatePlaylistCover = (playlistId: number, coverUrl: string | null) => this.callHost(pluginName, 'library.updatePlaylistCover', playlistId, coverUrl);
      api.library.updateTrackCoverUrl = (trackId: number, coverUrl: string | null) => this.callHost(pluginName, 'library.updateTrackCoverUrl', trackId, coverUrl);
      api.library.updateTrackMetadata = (
        trackId: number,
        metadata: {
          title?: string;
          artist?: string;
          album?: string | null;
          track_number?: number | null;
          disc_number?: number | null;
          duration?: number | null;
          cover_url?: string | null;
          metadata_json?: Record<string, any> | string | null;
        },
        options?: { writeToFile?: boolean; mergeMetadataJson?: boolean }
      ) => this.callHost(pluginName, 'library.updateTrackMetadata', trackId, metadata, options);
    }

    if (this.hasPermission(pluginName, 'library:read')) {
      if (!api.library) api.library = {};
      api.library.getTracks = () => this.callHost(pluginName, 'library.getTracks');
      api.library.getPlaylists = () => this.callHost(pluginName, 'library.getPlaylists');
      api.library.getLikedTrackIds = () => this.callHost(pluginName, 'library.getLikedTrackIds');
    }

    // Activity API
    if (this.hasPermission(pluginName, 'activity:read')) {
      if (!api.activity) api.activity = {};
      api.activity.getTopTracks = (limit?: number) => this.callHost(pluginName, 'activity.getTopTracks', limit);
      api.activity.getTopAlbums = (limit?: number) => this.callHost(pluginName, 'activity.getTopAlbums', limit);
      api.activity.getTopArtists = (limit?: number) => this.callHost(pluginName, 'activity.getTopArtists', limit);
      api.activity.getRecentlyPlayed = (limit?: number) => this.callHost(pluginName, 'activity.getRecentlyPlayed', limit);
      api.activity.getContinueListening = (limit?: number) => this.callHost(pluginName, 'activity.getContinueListening', limit);
      api.activity.getStatsSummary = () => this.callHost(pluginName, 'activity.getStatsSummary');
      api.activity.getListeningInsights = (range?: string) => this.callHost(pluginName, 'activity.getListeningInsights', range);
      api.activity.getTrackAffinity = (trackIds: number[]) => this.callHost(pluginName, 'activity.getTrackAffinity', trackIds);
    }

    // Playlist generation API
    if (this.hasPermission(pluginName, 'playlist:generate')) {
      if (!api.playlists) api.playlists = {};
      api.playlists.registerGenerator = (generator: PlaylistGenerator) => {
        const plugin = this.plugins.get(pluginName);
        if (plugin) {
          if (!plugin.instance.generators) {
            plugin.instance.generators = new Map();
          }
          const registered = registerGeneratorGlobal(pluginName, generator);
          plugin.instance.generators.set(registered.id, registered);
          console.log(`[PluginRuntime] Registered playlist generator '${registered.id}' from plugin '${pluginName}'`);
          return true;
        }
        return false;
      };
      api.playlists.unregisterGenerator = (id: string) => {
        const plugin = this.plugins.get(pluginName);
        if (plugin?.instance?.generators) {
          plugin.instance.generators.delete(id);
        }
        const removed = unregisterGeneratorGlobal(pluginName, id);
        if (removed) {
          console.log(`[PluginRuntime] Unregistered playlist generator '${id}' from plugin '${pluginName}'`);
        }
        return removed;
      };
      api.playlists.getGenerators = () => this.callHost(pluginName, 'playlists.getGenerators');
      api.playlists.generate = (generatorId: string, params?: Record<string, any>) =>
        this.callHost(pluginName, 'playlists.generate', generatorId, params);
      api.playlists.playGenerated = (generatorId: string, params?: Record<string, any>, context?: any) =>
        this.callHost(pluginName, 'playlists.playGenerated', generatorId, params, context);
      api.playlists.saveGenerated = (name: string, tracksToSave: any[], coverUrl?: string) =>
        this.callHost(pluginName, 'playlists.saveGenerated', name, tracksToSave, coverUrl);
    }

    if (this.hasPermission(pluginName, 'ui:inject')) {
      api.ui = {
        registerSlot: (slotName: UISlotName, element: HTMLElement, priority: number = 50) => {
          uiSlotManager.addContent(slotName, {
            pluginName,
            element,
            priority
          });
        },
        unregisterSlot: (slotName: UISlotName) => {
          uiSlotManager.removeContent(slotName, pluginName);
        }
      };
    }

    // Stream resolver and provider registration (for external tracks like Tidal / YouTube Music / community providers)
    // Plugins with player:control permission can register resolvers or stream providers
    if (this.hasPermission(pluginName, 'player:control')) {
      api.stream = {
        // Register a resolver function for a source type (e.g., 'tidal')
        // Resolver: (externalId: string, options?: {quality?: string}) => Promise<string | null>
        registerResolver: (sourceType: string, resolver: (externalId: string, options?: any) => Promise<string | null>) => {
          const currentOwner = this.streamResolverOwners.get(sourceType);
          if (currentOwner && currentOwner !== pluginName) {
            console.warn(`[PluginRuntime] Cannot overwrite stream resolver '${sourceType}' owned by '${currentOwner}'`);
            return;
          }
          this.streamResolvers.set(sourceType, resolver);
          this.streamResolverOwners.set(sourceType, pluginName);
          console.log(`[PluginRuntime] Registered stream resolver for '${sourceType}' from plugin '${pluginName}'`);

          // Bridge into globalProviders so resolveTrackStream and v1.5.0 providers know about it
          // Always register/update the wrapper in globalProviders so new callbacks take effect immediately
          globalProviders.registerStreamProvider({
            id: sourceType,
            name: `${pluginName} (${sourceType})`,
            getStream: async (extId: string, quality?: string) => {
              const current = this.streamResolvers.get(sourceType);
              const res: any = current ? await current(extId, { quality }) : null;
              if (!res) return null;
              if (typeof res === 'string') return { url: res };
              return res.url ? res : null;
            }
          }, pluginName);
        },
        unregisterResolver: (sourceType: string) => {
          const owner = this.streamResolverOwners.get(sourceType);
          if (owner === pluginName) {
            this.streamResolvers.delete(sourceType);
            this.streamResolverOwners.delete(sourceType);
            globalProviders.unregisterStreamProvider(sourceType, pluginName);
          } else {
            console.warn(`[PluginRuntime] Plugin '${pluginName}' cannot unregister resolver '${sourceType}' owned by '${owner}'`);
          }
        },
        // Register a full StreamProvider
        registerProvider: (provider: StreamProvider) => {
          const currentOwner = this.streamResolverOwners.get(provider.id);
          if (currentOwner && currentOwner !== pluginName) {
            console.warn(`[PluginRuntime] Cannot overwrite stream provider '${provider.id}' owned by '${currentOwner}'`);
            return;
          }
          globalProviders.registerStreamProvider(provider, pluginName);
          // Also link to this.streamResolvers so legacy callers work seamlessly
          this.streamResolvers.set(provider.id, async (extId, opts) => {
            const res = await provider.getStream(extId, opts?.quality);
            return typeof res === 'string' ? res : (res?.url || null);
          });
          this.streamResolverOwners.set(provider.id, pluginName);
        },
        unregisterProvider: (id: string) => {
          const owner = this.streamResolverOwners.get(id);
          if (owner === pluginName) {
            globalProviders.unregisterStreamProvider(id, pluginName);
            this.streamResolvers.delete(id);
            this.streamResolverOwners.delete(id);
          } else {
            console.warn(`[PluginRuntime] Plugin '${pluginName}' cannot unregister provider '${id}' owned by '${owner}'`);
          }
        },
        resolveStream: async (providerId: string, songId: string, quality?: string) => {
          return await globalProviders.resolveStream(providerId, songId, quality);
        }
      };
    }

    // Metadata provider registration
    api.metadata = {
      registerProvider: (provider: MetadataProvider) => {
        globalProviders.registerMetadataProvider(provider, pluginName);
      },
      unregisterProvider: (id: string) => {
        globalProviders.unregisterMetadataProvider(id, pluginName);
      },
      search: async (query: string, type: 'all' | 'track' | 'album' | 'artist' = 'all', page: number = 1) => {
        return await globalProviders.searchAllMetadata(query, type, page);
      }
    };

    // search registry
    // sources register themselves; consumers query all sources at once and receive
    // one search result per source via onResult, then a single onAllDone when
    // every source has reported back (regardless of success / error / not_found).
    api.search = {
      // register this plugin as a searchable source.
      // handler(query, onResult) .must call onResult exactly once.
      registerSource: (sourceId: string, handler: SearchSourceHandler) => {
        if (this.searchSources.has(sourceId)) {
          console.warn(`[PluginRuntime] Search source '${sourceId}' is already registered ; overwriting (previous owner: '${this.searchSourceOwners.get(sourceId)}')`);
        }
        this.searchSources.set(sourceId, handler);
        this.searchSourceOwners.set(sourceId, pluginName);
        console.log(`[PluginRuntime] Registered search source '${sourceId}' from plugin '${pluginName}'`);
      },

      // unregister this plugin's search source.
      // only the owning plugin can remove its own source.
      unregisterSource: (sourceId: string) => {
        if (this.searchSourceOwners.get(sourceId) !== pluginName) {
          console.warn(`[PluginRuntime] Plugin '${pluginName}' tried to unregister search source '${sourceId}' it does not own`);
          return;
        }
        this.searchSources.delete(sourceId);
        this.searchSourceOwners.delete(sourceId);
        console.log(`[PluginRuntime] Unregistered search source '${sourceId}' from plugin '${pluginName}'`);
      },

      // fan a query out to every registered source in parallel
      // onResult is called once per source status:success, not_found,error
      // onAllDone is called once after every source has reported back
      // if no sources are registered, onAllDone is called immediately with an empty result set
      query: (
        query: SearchQuery,
        onResult: (result: SearchResult) => void,
        onAllDone: () => void
      ) => {
        if (this.searchSources.size === 0) {
          console.warn(`[PluginRuntime] search.query called by '${pluginName}' but no search sources are registered`);
          onAllDone();
          return;
        }

        // track which sources are still pending
        // runtime wraps onResult per-source
        const pending = new Set(this.searchSources.keys());

        for (const [sourceId, handler] of this.searchSources) {
          const wrappedOnResult = (result: SearchResult) => {
            // ensure sourceId is stamped
            result.sourceId = sourceId;
            onResult(result);
            pending.delete(sourceId);
            if (pending.size === 0) onAllDone();
          };

          try {
            handler(query, wrappedOnResult);
          } catch (err) {
            // if a handler throws, treat it as error
            // so onAllDone still fires
            console.error(`[PluginRuntime] Search source '${sourceId}' threw synchronously:`, err);
            wrappedOnResult({ sourceId, status: 'error', error: err as Error });
          }
        }
      }
    };

    // cover fetch api => fan a cover query out to all registered cover providers
    // providers register via api.covers.registerSource; callers use api.covers.query
    api.covers = {
      // register this plugin as a cover provider
      // handler(query, onResult) must call onResult exactly once
      registerSource: (sourceId: string, handler: CoverSourceHandler) => {
        if (this.coverSources.has(sourceId)) {
          console.warn(`[PluginRuntime] Cover source '${sourceId}' is already registered; overwriting (previous owner: '${this.coverSourceOwners.get(sourceId)}')`);
        }
        this.coverSources.set(sourceId, handler);
        this.coverSourceOwners.set(sourceId, pluginName);
        console.log(`[PluginRuntime] Registered cover source '${sourceId}' from plugin '${pluginName}'`);
      },

      // unregister this plugin's cover source
      // only the owning plugin can remove its own source
      unregisterSource: (sourceId: string) => {
        if (this.coverSourceOwners.get(sourceId) !== pluginName) {
          console.warn(`[PluginRuntime] Plugin '${pluginName}' tried to unregister cover source '${sourceId}' it does not own`);
          return;
        }
        this.coverSources.delete(sourceId);
        this.coverSourceOwners.delete(sourceId);
        console.log(`[PluginRuntime] Unregistered cover source '${sourceId}' from plugin '${pluginName}'`);
      },

      // fan a cover query out to every registered provider in parallel
      // onResult is called once per provider (status: success, not_found, or error)
      // onAllDone is called once after every provider has reported back
      // if no providers are registered, onAllDone is called immediately
      query: (
        query: CoverQuery,
        onResult: (result: CoverResult) => void,
        onAllDone: () => void
      ) => {
        if (this.coverSources.size === 0) {
          console.warn(`[PluginRuntime] covers.query called by '${pluginName}' but no cover sources are registered`);
          onAllDone();
          return;
        }

        const pending = new Set(this.coverSources.keys());

        for (const [sourceId, handler] of this.coverSources) {
          const wrappedOnResult = (result: CoverResult) => {
            result.sourceId = sourceId;
            onResult(result);
            pending.delete(sourceId);
            if (pending.size === 0) onAllDone();
          };

          try {
            handler(query, wrappedOnResult);
          } catch (err) {
            console.error(`[PluginRuntime] Cover source '${sourceId}' threw synchronously:`, err);
            wrappedOnResult({ sourceId, status: 'error', error: err as Error });
          }
        }
      }
    };

    // Network API - CORS-free fetch (always available for plugins with network:fetch permission)
    if (this.hasPermission(pluginName, 'network:fetch')) {
      api.fetch = async (
        url: string,
        options?: {
          method?: string;
          headers?: Record<string, string>;
          body?: string | FormData;
        }
      ) => {
        try {
          // serialize FormData into a flat list of parts for the Rust backend
          // File/Blob entries are base64-encoded; text entries are passed as-is
          let formDataParts: Array<{
            name: string;
            value?: string;
            filename?: string;
            content_type?: string;
            data_base64?: string;
          }> | null = null;

          const rawFormData = options?.body instanceof FormData ? options.body : null;
          if (rawFormData) {
            formDataParts = await Promise.all(
              Array.from(rawFormData.entries()).map(async ([name, value]: [string, FormDataEntryValue]) => {
                if (value instanceof File) {
                  const buffer = await value.arrayBuffer();
                  const bytes = new Uint8Array(buffer);
                  // btoa works on binary strings; convert Uint8Array -> binary string first
                  const binary = bytes.reduce((acc, b) => acc + String.fromCharCode(b), '');
                  return {
                    name,
                    filename: value.name,
                    content_type: value.type || 'application/octet-stream',
                    data_base64: btoa(binary),
                  };
                } else if ((value as any) instanceof Blob) {
                  const blob = value as unknown as Blob;
                  const buffer = await blob.arrayBuffer();
                  const bytes = new Uint8Array(buffer);
                  const binary = bytes.reduce((acc, b) => acc + String.fromCharCode(b), '');
                  return {
                    name,
                    filename: 'blob',
                    content_type: blob.type || 'application/octet-stream',
                    data_base64: btoa(binary),
                  };
                } else {
                  return { name, value };
                }
              })
            );
          }

          const result = await invoke<{ status: number; headers: Record<string, string>; body: string }>('proxy_fetch', {
            request: {
              url,
              method: options?.method || 'GET',
              headers: options?.headers || null,
              body: (typeof options?.body === 'string' ? options.body : null) || null,
              form_data: formDataParts,
            }
          });

          // Return a Response-like object
          return {
            ok: result.status >= 200 && result.status < 300,
            status: result.status,
            headers: result.headers,
            text: async () => result.body,
            json: async () => JSON.parse(result.body)
          };
        } catch (error) {
          console.error(`[PluginRuntime] Fetch failed for ${pluginName}:`, error);
          throw error;
        }
      };

      // api.fetchBlob: fetch binary via Rust (no CORS) → same-origin blob: URL
      // Use as stream_url when the CDN blocks cross-origin browser requests (e.g. Tidal, Deezer).
      api.fetchBlob = async (url: string, mimeType = 'audio/mp4'): Promise<string> => {
        try {
          const b64: string = await invoke<string>('proxy_fetch_bytes', { url });
          const binary = atob(b64);
          const bytes = new Uint8Array(binary.length);
          for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
          const blob = new Blob([bytes], { type: mimeType });
          const blobUrl = URL.createObjectURL(blob);
          html5RegisterRawBlobUrl(blobUrl);
          this.blobSourceUrls.set(blobUrl, url);
          return blobUrl;
        } catch (error) {
          console.error(`[PluginRuntime] fetchBlob failed for ${pluginName}:`, error);
          throw error;
        }
      };

      api.auth = {
        openYouTubeLogin: async (): Promise<string | null> => {
          return await invoke<string | null>('open_youtube_login');
        }
      };
    }

    // Theme API (Always exposed to allow un-theming)
    api.theme = {
      refresh: () => {
        theme.initialize();
      }
    };

    // Discord Rich Presence API (always available)
    api.discord = {
      connect: async () => {
        try {
          return await invoke('discord_connect');
        } catch (error) {
          console.error('[PluginRuntime] Discord connect failed:', error);
          throw error;
        }
      },
      updatePresence: async (data: {
        line1: string;
        line2: string;
        line3?: string | null;
        app_name?: string | null;
        status_display_type: string;
        cover_url?: string | null;
        current_time?: number;
        duration?: number;
        is_playing: boolean;
        show_pause_icon?: boolean;
        track_id?: number | null;
        track_cover_path?: string | null;
      }) => {
        try {
          return await invoke('discord_update_presence', { data });
        } catch (error) {
          console.error('[PluginRuntime] Discord update failed:', error);
          throw error;
        }
      },
      clearPresence: async () => {
        try {
          return await invoke('discord_clear_presence');
        } catch (error) {
          console.error('[PluginRuntime] Discord clear failed:', error);
          throw error;
        }
      },
      disconnect: async () => {
        try {
          return await invoke('discord_disconnect');
        } catch (error) {
          console.error('[PluginRuntime] Discord disconnect failed:', error);
          throw error;
        }
      },
      reconnect: async () => {
        try {
          return await invoke('discord_reconnect');
        } catch (error) {
          console.error('[PluginRuntime] Discord reconnect failed:', error);
          throw error;
        }
      },
      resolveCover: async (trackId: number, trackCoverPath: string): Promise<string | null> => {
        try {
          return await invoke('discord_resolve_cover', { trackId, trackCoverPath });
        } catch (error) {
          console.error('[PluginRuntime] Discord resolve cover failed:', error);
          return null;
        }
      }
    };

    // Lyrics API (always available)
    api.lyrics = {
      // Get all lyrics for the currently playing track
      getCurrentTrackLyrics: async () => {
        try {
          const { getCurrentTrackLyrics } = await import('$lib/stores/lyrics');
          return await getCurrentTrackLyrics();
        } catch (error) {
          console.error('[PluginRuntime] Failed to get current track lyrics:', error);
          return null;
        }
      },
      // Get the active lyric line for the currently playing track
      getCurrentTrackActiveLyric: async () => {
        try {
          const { getCurrentTrackActiveLyric } = await import('$lib/stores/lyrics');
          return await getCurrentTrackActiveLyric();
        } catch (error) {
          console.error('[PluginRuntime] Failed to get current active lyric:', error);
          return null;
        }
      },
      // Get lyrics for a specific track path
      getLyrics: async (musicPath: string) => {
        try {
          const { getLyrics } = await import('$lib/stores/lyrics');
          return await getLyrics(musicPath);
        } catch (error) {
          console.error('[PluginRuntime] Failed to get lyrics:', error);
          return null;
        }
      },
      // Get active lyric for a specific track at a specific time
      getCurrentLyric: async (musicPath: string, currentTime: number) => {
        try {
          const { getCurrentLyric } = await import('$lib/stores/lyrics');
          return await getCurrentLyric(musicPath, currentTime);
        } catch (error) {
          console.error('[PluginRuntime] Failed to get current lyric:', error);
          return null;
        }
      },
      // Register custom LyricsProvider
      registerProvider: (provider: LyricsProvider) => {
        globalProviders.registerLyricsProvider(provider, pluginName);
      },
      unregisterProvider: (id: string) => {
        globalProviders.unregisterLyricsProvider(id, pluginName);
      },
      fetchLyrics: async (track: { title: string; artist: string; album?: string; duration?: number }) => {
        return await globalProviders.fetchLyricsFromProviders(track);
      }
    };

    // Request API - allows inter-plugin communication
    api.request = async <T = any>(requestName: string, data: any): Promise<T> => {
      try {
        // Check if a handler is registered for this request
        if (!pluginEvents.hasRequestHandler(requestName)) {
          throw new Error(`No handler registered for request: ${requestName}`);
        }

        console.log(`[PluginRuntime:${pluginName}] Making request: ${requestName}`);
        return await pluginEvents.request<T>(requestName, data);
      } catch (error) {
        console.error(`[PluginRuntime:${pluginName}] Request '${requestName}' failed:`, error);
        throw error;
      }
    };

    // Allow plugins to handle requests from other plugins
    // Plugins register handlers that other plugins can call via api.request()
    api.handleRequest = (requestName: string, handler: (data: any) => Promise<any>) => {
      pluginEvents.handleRequest(requestName, handler, pluginName);
      console.log(`[PluginRuntime:${pluginName}] Registered handler for request: '${requestName}'`);
    };


    return api;
  }

  // Main load function
  async loadPlugin(manifest: AudionPluginManifest): Promise<LoadedPlugin> {
    if (this.plugins.has(manifest.name)) {
      throw new Error(`Plugin already loaded: ${manifest.name}`);
    }

    let plugin: LoadedPlugin;

    if (manifest.type === 'js') {
      plugin = await this.loadJsPlugin(manifest);
    } else if (manifest.type === 'wasm') {
      plugin = await this.loadWasmPlugin(manifest);
    } else {
      throw new Error(`Unknown plugin type: ${(manifest as any).type}`);
    }

    this.plugins.set(manifest.name, plugin);
    this.config.onLoad?.(plugin);

    return plugin;
  }

  // Unload a plugin with complete cleanup
  async unloadPlugin(name: string): Promise<void> {
    const plugin = this.plugins.get(name);
    if (!plugin) return;

    console.log(`[PluginRuntime] Unloading plugin: ${name}`);

    try {
      // 1. Call destroy lifecycle hook FIRST (with type-specific error handling)
      if (plugin.manifest.type === 'wasm' && plugin.instance?.destroy) {
        try {
          plugin.instance.destroy();
        } catch (err) {
          console.error(`[PluginRuntime] Error in WASM plugin destroy hook:`, err);
        }
      } else if (plugin.manifest.type === 'js') {
        // Call stop() first for JS plugins if available
        if (plugin.instance?.stop) {
          try {
            plugin.instance.stop();
          } catch (err) {
            console.error(`[PluginRuntime] Error in JS plugin stop hook:`, err);
          }
        }
        // Then call destroy()
        if (plugin.instance?.destroy) {
          try {
            plugin.instance.destroy();
          } catch (err) {
            console.error(`[PluginRuntime] Error in JS plugin destroy hook:`, err);
          }
        }
      }

      // 2. Remove all event listeners
      pluginEvents.removePluginListeners(name);

      // 2b. Remove request handlers
      pluginEvents.removePluginRequestHandlers(name);

      // 3. Remove all UI slot content
      try {
        uiSlotManager.removePluginContent(name);
      } catch (err) {
        console.error(`[PluginRuntime] Error removing UI content:`, err);
      }

      // 4. Clear all storage for this plugin (ASYNC)
      try {
        const removedCount = await plugin.storage.clear();
        console.log(`[PluginRuntime] Cleared ${removedCount} storage items for ${name}`);
      } catch (err) {
        console.error(`[PluginRuntime] Error clearing storage:`, err);
      }

      // 5. Unregister stream resolvers and modular providers owned by this plugin
      globalProviders.unregisterPluginProviders(name);
      const streamSourceTypesToRemove: string[] = [];
      this.streamResolverOwners.forEach((owner, sourceType) => {
        if (owner === name) {
          streamSourceTypesToRemove.push(sourceType);
        }
      });
      for (const sourceType of streamSourceTypesToRemove) {
        this.streamResolvers.delete(sourceType);
        this.streamResolverOwners.delete(sourceType);
      }

      // unregister search sources owned by this plugin
      const searchSourceIdsToRemove: string[] = [];
      this.searchSourceOwners.forEach((owner, sourceId) => {
        if (owner === name) {
          searchSourceIdsToRemove.push(sourceId);
        }
      });
      for (const sourceId of searchSourceIdsToRemove) {
        this.searchSources.delete(sourceId);
        this.searchSourceOwners.delete(sourceId);
        console.log(`[PluginRuntime] Unregistered search source '${sourceId}' (plugin '${name}' unloaded)`);
      }

      // unregister cover sources owned by this plugin
      const coverSourceIdsToRemove: string[] = [];
      this.coverSourceOwners.forEach((owner, sourceId) => {
        if (owner === name) {
          coverSourceIdsToRemove.push(sourceId);
        }
      });
      for (const sourceId of coverSourceIdsToRemove) {
        this.coverSources.delete(sourceId);
        this.coverSourceOwners.delete(sourceId);
        console.log(`[PluginRuntime] Unregistered cover source '${sourceId}' (plugin '${name}' unloaded)`);
      }

      // Unregister playlist generators owned by this plugin
      unregisterPluginPlaylistGenerators(name);
      if (plugin.instance?.generators) {
        for (const [genId] of plugin.instance.generators) {
          console.log(`[PluginRuntime] Unregistered playlist generator '${genId}' (plugin '${name}' unloaded)`);
        }
        plugin.instance.generators.clear();
      }

      // 6. Reset and clear rate limiters
      plugin.rateLimiters.api.reset();
      plugin.rateLimiters.storage.reset();

      // 7. Remove script tag for JS plugins
      if (plugin.manifest.type === 'js') {
        const scriptId = `plugin-${name.replace(/\s+/g, '-')}`;
        const script = document.getElementById(scriptId) || document.getElementById(`plugin-${name}`);
        if (script) {
          script.remove();
        }

        // Remove from global scope
        const globalName = name.replace(/\s+/g, '');
        if ((window as any)[globalName]) {
          delete (window as any)[globalName];
        }
        if ((window as any)[name]) {
          delete (window as any)[name];
        }
      }

      // 8. Clear WASM memory references
      if (plugin.manifest.type === 'wasm' && plugin.instance?.memory) {
        plugin.instance.memory = undefined;
      }

      // 9. Revoke all granted permissions
      this.revokePermissions(name);

      // 10. Remove from plugins map
      this.plugins.delete(name);

      // 11. Clear permission cache (for cross-plugin permissions)
      this.permissionManager.clearCache(name);

      console.log(`[PluginRuntime] Successfully unloaded plugin: ${name}`);
    } catch (err) {
      console.error(`[PluginRuntime] Error during plugin unload:`, err);
      // Still remove from map even if cleanup partially failed
      this.plugins.delete(name);
      throw err;
    }
  }

  // Enable plugin
  enablePlugin(name: string): boolean {
    const plugin = this.plugins.get(name);
    if (!plugin) return false;

    plugin.enabled = true;

    if (plugin.instance?.start) {
      plugin.instance.start();
    }

    return true;
  }

  // Disable plugin
  disablePlugin(name: string): boolean {
    const plugin = this.plugins.get(name);
    if (!plugin) return false;

    plugin.enabled = false;

    if (plugin.instance?.stop) {
      plugin.instance.stop();
    }

    return true;
  }

  // Periodic cleanup to prevent memory bloat
  // Call this from a timer or on plugin list refresh
  cleanupDetachedResources(): void {
    console.log('[PluginRuntime] Running periodic cleanup...');

    let cleaned = 0;

    // Clean up orphaned script tags
    const normalizedLoadedNames = new Set(
      Array.from(this.plugins.keys()).map((n) => n.replace(/\s+/g, '-')),
    );
    document.querySelectorAll('script[id^="plugin-"]').forEach(script => {
      const pluginName = script.id.replace('plugin-', '');
      if (!this.plugins.has(pluginName) && !normalizedLoadedNames.has(pluginName)) {
        script.remove();
        cleaned++;
      }
    });

    // Clean up orphaned UI slots
    const loadedPluginNames = new Set(this.plugins.keys());
    uiSlotManager.getAllSlots().forEach(slotName => {
      const contents = uiSlotManager.getSlotContent(slotName);
      contents.forEach(content => {
        if (!loadedPluginNames.has(content.pluginName)) {
          uiSlotManager.removeContent(slotName, content.pluginName);
          cleaned++;
        }
      });
    });

    if (cleaned > 0) {
      console.log(`[PluginRuntime] Cleaned up ${cleaned} orphaned resources`);
    }
  }

  // Load all plugins from manifests
  async loadAll(manifests: AudionPluginManifest[]): Promise<void> {
    for (const manifest of manifests) {
      try {
        await this.loadPlugin(manifest);
      } catch (err) {
        this.config.onError?.(manifest.name, err as Error);
      }
    }
  }

  // Get all loaded plugins
  getLoadedPlugins(): LoadedPlugin[] {
    return Array.from(this.plugins.values());
  }

  // Get a specific plugin
  getPlugin(name: string): LoadedPlugin | undefined {
    return this.plugins.get(name);
  }

  // fan a search query out to all registered search sources.
  // returns a Promise that resolves with all results once every source has reported back (or after 15s timeout).
  resolveSearch(query: SearchQuery): Promise<SearchResult[]> {
    return new Promise((resolve) => {
      const collected: SearchResult[] = [];
      const pending = new Set(this.searchSources.keys());

      if (pending.size === 0) {
        console.warn(`[PluginRuntime] resolveSearch called but no search sources are registered`);
        resolve(collected);
        return;
      }

      let settled = false;
      const finish = () => {
        if (settled) return;
        settled = true;
        clearTimeout(timeoutId);
        resolve(collected);
      };
      const timeoutId = setTimeout(() => {
        if (!settled) {
          console.warn(`[PluginRuntime] resolveSearch timed out waiting for:`, Array.from(pending));
          finish();
        }
      }, 15000);

      for (const [sourceId, handler] of this.searchSources) {
        const wrappedOnResult = (result: SearchResult) => {
          if (settled || !pending.has(sourceId)) return;
          result.sourceId = sourceId;
          collected.push(result);
          pending.delete(sourceId);
          if (pending.size === 0) finish();
        };

        try {
          handler(query, wrappedOnResult);
        } catch (err) {
          console.error(`[PluginRuntime] Search source '${sourceId}' threw synchronously:`, err);
          wrappedOnResult({ sourceId, status: 'error', error: err as Error });
        }
      }
    });
  }

  // fan a cover query out to all registered cover sources
  // returns a Promise that resolves with all results once every source has reported back (or after 15s timeout)
  resolveCover(query: CoverQuery): Promise<CoverResult[]> {
    return new Promise((resolve) => {
      const collected: CoverResult[] = [];
      const pending = new Set(this.coverSources.keys());

      if (pending.size === 0) {
        console.warn(`[PluginRuntime] resolveCover called but no cover sources are registered`);
        resolve(collected);
        return;
      }

      let settled = false;
      const finish = () => {
        if (settled) return;
        settled = true;
        clearTimeout(timeoutId);
        resolve(collected);
      };
      const timeoutId = setTimeout(() => {
        if (!settled) {
          console.warn(`[PluginRuntime] resolveCover timed out waiting for:`, Array.from(pending));
          finish();
        }
      }, 15000);

      for (const [sourceId, handler] of this.coverSources) {
        const wrappedOnResult = (result: CoverResult) => {
          if (settled || !pending.has(sourceId)) return;
          result.sourceId = sourceId;
          collected.push(result);
          pending.delete(sourceId);
          if (pending.size === 0) finish();
        };

        try {
          handler(query, wrappedOnResult);
        } catch (err) {
          console.error(`[PluginRuntime] Cover source '${sourceId}' threw synchronously:`, err);
          wrappedOnResult({ sourceId, status: 'error', error: err as Error });
        }
      }
    });
  }

  // Resolve stream URL for external tracks
  // Called by player.ts before playing a track with source_type != 'local'
  async resolveStreamUrl(sourceType: string, externalId: string, options?: any): Promise<string | null> {
    const info = await this.resolveStreamInfo(sourceType, externalId, options);
    return info ? info.url : null;
  }

  // Resolve stream URL and any required request headers / format metadata for downloads / playback
  async resolveStreamInfo(sourceType: string, externalId: string, options?: any): Promise<{ url: string; headers?: Record<string, string>; format?: string; bitrate?: number; rawBlobUrl?: string } | null> {
    let resolver = this.streamResolvers.get(sourceType);
    const provider = globalProviders.getStreamProvider(sourceType);

    let rawResult: { url: string; headers?: Record<string, string>; format?: string; bitrate?: number; rawBlobUrl?: string } | null = null;

    if (provider) {
      try {
        const res = await (provider.getStream as any)(externalId, options?.quality, options);
        if (res) {
          rawResult = typeof res === 'string'
            ? { url: res }
            : { url: res.url, headers: res.headers, format: res.format, bitrate: res.bitrate, rawBlobUrl: res.rawBlobUrl };
        }
      } catch (e) {
        console.warn(`[PluginRuntime] Provider '${sourceType}' getStream failed:`, e);
      }
    }

    if (!rawResult && resolver) {
      try {
        const res: any = await resolver(externalId, options);
        if (res) {
          rawResult = typeof res === 'string'
            ? { url: res }
            : (res.url ? { url: res.url, headers: res.headers, format: res.format, bitrate: res.bitrate, rawBlobUrl: res.rawBlobUrl } : null);
        }
      } catch (error) {
        console.error(`[PluginRuntime] Failed to resolve stream for ${sourceType}:`, error);
      }
    }

    if (!rawResult || !rawResult.url) {
      console.warn(`[PluginRuntime] No stream resolver registered or stream resolved for source type '${sourceType}'`);
      return null;
    }

    let url = rawResult.url;
    if (options?.preferHttp && url.startsWith('blob:')) {
      const originalHttpUrl = this.blobSourceUrls.get(url);
      if (originalHttpUrl) {
        this.blobSourceUrls.delete(url);
        try { URL.revokeObjectURL(url); } catch { /* ignore */ }
        url = originalHttpUrl;
        rawResult = { ...rawResult, url };
      }
    }

    // If the resolved URL is an external HTTP(S) URL (not already blob: or asset:),
    // proxy it through Rust -> blob: URL to bypass CORS restrictions for browser/HTML5 playback.
    // Skip proxying when downloading or when the caller prefers direct HTTP(S) (e.g. native rodio stream-download / iOS AVPlayer).
    if ((url.startsWith('http://') || url.startsWith('https://')) && !options?.forDownload && !options?.preferHttp) {
      try {
        const mime = url.includes('webm') ? 'audio/webm' : 'audio/mp4';
        const blobUrl = await this.proxyToBlobUrl(url, mime);
        if (blobUrl) {
          return { ...rawResult, url: blobUrl };
        }
      } catch (proxyErr) {
        console.warn(`[PluginRuntime] Blob proxy failed, returning raw URL (may hit CORS):`, proxyErr);
      }
    }

    return rawResult;
  }

  // Fetch a remote URL via Rust backend and return a same-origin blob: URL.
  // This bypasses CORS completely since the fetch is done server-side.
  private async proxyToBlobUrl(url: string, mimeType = 'audio/mp4'): Promise<string | null> {
    try {
      const b64: string = await invoke<string>('proxy_fetch_bytes', { url });
      const binary = atob(b64);
      const bytes = new Uint8Array(binary.length);
      for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
      const blob = new Blob([bytes], { type: mimeType });
      const blobUrl = URL.createObjectURL(blob);
      html5RegisterRawBlobUrl(blobUrl);
      return blobUrl;
    } catch (err) {
      console.error(`[PluginRuntime] proxyToBlobUrl failed:`, err);
      return null;
    }
  }
}

// Expose permission manager globally for plugins to use
export function getGlobalPermissionManager(): PluginPermissionManager | null {
  return (window as any).__PLUGIN_PERMISSION_MANAGER__ || null;
}

export function setGlobalPermissionManager(manager: PluginPermissionManager): void {
  (window as any).__PLUGIN_PERMISSION_MANAGER__ = manager;
}