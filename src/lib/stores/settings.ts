// App settings store - manages app-wide settings
import { writable, get } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import type { ShortcutBinding } from '$lib/stores/shortcuts';
import type { ViewType } from '$lib/stores/view';
import { addToast } from '$lib/stores/toast';

/**
 * which page to show when the app starts
 * last visited restores whatever view was open when the app last closed
 * including detail views (album/artist/playlist) => the full ViewState
 * (type + id/name) is persisted separately to localStorage on app close
 * (see +layout.svelte onDestroy) and restored via navigateTo
 *
 * detail views (albumdetail, artistdetail, playlistdetail,
 * tracksmultiselect) are excluded from this type
 */
export type StartupPage = Exclude<
    ViewType,
    'album-detail' | 'artist-detail' | 'playlist-detail' | 'tracks-multiselect'
> | 'last-visited';

export type MetadataEnricherProviderId = 'musicbrainz' | 'deezer' | 'itunes' | 'discogs' | 'plugins';

export interface MetadataEnricherProviders {
    musicbrainz: boolean;
    deezer: boolean;
    itunes: boolean;
    discogs: boolean;
    plugins: boolean;
}

export interface AppSettings {
    downloadLocation: string | null;
    autoAddToLibrary: boolean;
    developerMode: boolean;
    showDiscord: boolean;
    startMode: 'normal' | 'maximized' | 'minimized';
    closeToTray: boolean;
    minimizeToTray: boolean;
    autoplay: boolean;
    audioBackend: 'auto' | 'native' | 'html5';
    listenBrainzEnabled: boolean;
    /** True when a token file exists – refreshed at startup, not persisted in localStorage */
    listenBrainzTokenSet: boolean;
    listenBrainzUsername: string;
    lastFmEnabled: boolean;
    lastFmConnected: boolean;
    lastFmUsername: string;
    remoteControlEnabled: boolean;
    showResonate: boolean;
    showKofi: boolean;
    showPatreon: boolean;
    replayGainEnabled: boolean;
    replayGainMode: 'track' | 'album' | 'smart';
    replayGainPreampDb: number;
    replayGainPreventClipping: boolean;
    /** master safety limiter after ReplayGain/volume/EQ
     * native backend only
     * off means audio is passed through untouched, so RG/EQ boosts can clip */
    limiterEnabled: boolean;
    skipSilence: boolean;
    automixEnabled: boolean;
    automixIntensity: number;
    smartShuffle: boolean;
    exclusiveMode: boolean;
    outputDevice: string | null;
    autoSwitchDac: boolean;
    pauseOnDisconnect: boolean;
    streamServerTracks: boolean;
    /** Max ephemeral audio cache size in MB (0 = unlimited). */
    audioCacheMaxMb: number;
    /** persisted keyboard shortcut bindings. null means use defaults. */
    keyboardBindings: ShortcutBinding[] | null;
    /** master toggle for keyboard shortcuts (including showHelp / Shift+/) */
    shortcutsEnabled: boolean;
    /**
     * type a letter in a sorted track list to jump to the first match.
     * while on, every single-letter shortcut is moved to Alt + letter
     * (see shortcutBindings.setAlphabeticalJump)
     */
    alphabeticalJump: boolean;
    crossfadeSeconds: number;
    /** Crossfade curve type: 'linear' | 'log' | 's-curve' */
    crossfadeCurve: 'linear' | 'log' | 's-curve';
    /** which page to show on app launch; see StartupPage for details */
    startupPage: StartupPage;
    /** when false, never auto-fetch lyrics on track change */
    lyricsAutoFetch: boolean;
    /** when false, never look up cover art online for tracks without one */
    coverAutoFetch: boolean;
    /** when false, skip checking for app & plugin updates on startup */
    checkUpdatesOnStartup: boolean;
    /** when true, block all background internet requests (updates, charts, metadata, covers, lyrics, sync, scrobbling) */
    offlineMode: boolean;
    /** when true, edits & star ratings on local tracks are also written into embedded audio tags */
    writeMetadataToFile: boolean;
    /** master toggle for the online multi-provider metadata enricher in Track Properties */
    metadataEnricherEnabled: boolean;
    /** per-provider enablement for online metadata enrichment */
    metadataEnricherProviders: MetadataEnricherProviders;
    /** User's free AcoustID client API key for Chromaprint audio fingerprinting */
    acoustIdApiKey: string;

    /** Cascade configuration for provider failover and retries */
    cascadeEnabled: boolean;
    /** Maximum retries per provider before cascading to next (1-10) */
    cascadeMaxRetriesPerProvider: number;
    /** Skip providers marked as degraded (high error rate) */
    cascadeSkipDegradedProviders: boolean;
    /** Skip providers marked as offline (consecutive failures) */
    cascadeSkipOfflineProviders: boolean;
    /** Error rate threshold (0.0-1.0) above which providers are skipped */
    cascadeErrorRateThreshold: number;
    /** Continue metadata cascade even after finding results (merge from multiple providers) */
    cascadeContinueMetadataOnSuccess: boolean;
    /** Opt-in toggle for showing the Internet Radio directory in navigation */
    radioEnabled: boolean;
}

const SETTINGS_STORAGE_KEY = 'audion_settings';

// Default settings
const defaultSettings: AppSettings = {
    downloadLocation: null,
    autoAddToLibrary: false,
    developerMode: false,
    showDiscord: true,
    startMode: 'normal',
    closeToTray: false,
    minimizeToTray: false,
    autoplay: false,
    audioBackend: 'auto',
    listenBrainzEnabled: false,
    listenBrainzTokenSet: false,
    listenBrainzUsername: '',
    lastFmEnabled: false,
    lastFmConnected: false,
    lastFmUsername: '',
    remoteControlEnabled: false,
    showResonate: true,
    showKofi: true,
    showPatreon: true,
    replayGainEnabled: true,
    replayGainMode: 'track',
    replayGainPreampDb: 0,
    replayGainPreventClipping: true,
    limiterEnabled: true,
    skipSilence: false,
    automixEnabled: false,
    automixIntensity: 50, // 0-100%, default 50%
    smartShuffle: false,
    exclusiveMode: false,
    outputDevice: null,
    autoSwitchDac: false,
    pauseOnDisconnect: true,
    streamServerTracks: true,
    audioCacheMaxMb: 2048,
    keyboardBindings: null,
    shortcutsEnabled: true,
    alphabeticalJump: false,
    crossfadeSeconds: 0,
    crossfadeCurve: 'linear',
    startupPage: 'home',
    lyricsAutoFetch: true,
    coverAutoFetch: true,
    checkUpdatesOnStartup: true,
    offlineMode: false,
    writeMetadataToFile: false,
    metadataEnricherEnabled: true,
    metadataEnricherProviders: {
        musicbrainz: true,
        deezer: true,
        itunes: true,
        discogs: true,
        plugins: true,
    },
    acoustIdApiKey: '',

    // Cascade settings
    cascadeEnabled: true,
    cascadeMaxRetriesPerProvider: 3,
    cascadeSkipDegradedProviders: true,
    cascadeSkipOfflineProviders: true,
    cascadeErrorRateThreshold: 0.4,
    cascadeContinueMetadataOnSuccess: false,
    radioEnabled: false,
};

// Load settings from localStorage
function loadSettings(): AppSettings {
    if (typeof window === 'undefined') return defaultSettings;

    try {
        const stored = localStorage.getItem(SETTINGS_STORAGE_KEY);
        if (stored) {
            const parsed = JSON.parse(stored);
            return {
                ...defaultSettings,
                ...parsed,
                metadataEnricherProviders: {
                    ...defaultSettings.metadataEnricherProviders,
                    ...(parsed?.metadataEnricherProviders ?? {}),
                },
            };
        }
    } catch (error) {
        console.error('[Settings] Failed to load:', error);
    }

    return defaultSettings;
}

// Save settings to localStorage
function saveSettings(state: AppSettings): void {
    if (typeof window === 'undefined') return;

    try {
        localStorage.setItem(SETTINGS_STORAGE_KEY, JSON.stringify(state));
    } catch (error) {
        console.error('[Settings] Failed to save:', error);
    }
}

// Create settings store
function createSettingsStore() {
    const { subscribe, set, update } = writable<AppSettings>(loadSettings());

    return {
        subscribe,

        setDownloadLocation(path: string | null) {
            update(state => {
                const newState = { ...state, downloadLocation: path };
                saveSettings(newState);
                return newState;
            });
        },

        setAutoAddToLibrary(enabled: boolean) {
            update(state => {
                const newState = { ...state, autoAddToLibrary: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setWriteMetadataToFile(enabled: boolean) {
            update(state => {
                const newState = { ...state, writeMetadataToFile: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setMetadataEnricherEnabled(enabled: boolean) {
            update(state => {
                const newState = { ...state, metadataEnricherEnabled: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setAcoustIdApiKey(key: string) {
            update(state => {
                const newState = { ...state, acoustIdApiKey: key.trim() };
                saveSettings(newState);
                return newState;
            });
        },
        setMetadataEnricherProvider(provider: MetadataEnricherProviderId, enabled: boolean) {
            update(state => {
                const newState = {
                    ...state,
                    metadataEnricherProviders: {
                        ...state.metadataEnricherProviders,
                        [provider]: enabled,
                    },
                };
                saveSettings(newState);
                return newState;
            });
        },

        setDeveloperMode(enabled: boolean) {
            update(state => {
                const newState = { ...state, developerMode: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setShowDiscord(enabled: boolean) {
            update(state => {
                const newState = { ...state, showDiscord: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setShowResonate(enabled: boolean) {
            update(state => {
                const newState = { ...state, showResonate: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setShowKofi(enabled: boolean) {
            update(state => {
                const newState = { ...state, showKofi: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setShowPatreon(enabled: boolean) {
            update(state => {
                const newState = { ...state, showPatreon: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setAutoplay(enabled: boolean) {
            update(state => {
                const newState = { ...state, autoplay: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setAudioBackend(backend: 'auto' | 'native' | 'html5') {
            update(state => {
                const newState = { ...state, audioBackend: backend };
                saveSettings(newState);
                return newState;
            });
        },

        setRemoteControlEnabled(enabled: boolean) {
            update(state => {
                const newState = { ...state, remoteControlEnabled: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setReplayGainEnabled(enabled: boolean) {
            update(state => {
                const newState = { ...state, replayGainEnabled: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setLimiterEnabled(enabled: boolean) {
            update(state => {
                const newState = { ...state, limiterEnabled: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setSkipSilence(enabled: boolean) {
            update(state => {
                const newState = { ...state, skipSilence: enabled };
                saveSettings(newState);
                return newState;
            });
            import('$lib/services/native-audio').then(({ nativeAudioSetSkipSilence }) => {
                nativeAudioSetSkipSilence(enabled).catch(() => {});
            });
        },

        setAutomix(enabled: boolean) {
            update(state => {
                const newState = { ...state, automixEnabled: enabled };
                saveSettings(newState);
                return newState;
            });
            import('$lib/services/native-audio').then(({ nativeAudioSetAutomix }) => {
                nativeAudioSetAutomix(enabled).catch(() => {});
            });
        },

        setAutomixIntensity(intensity: number) {
            const clamped = Math.max(0, Math.min(100, intensity));
            update(state => {
                const newState = { ...state, automixIntensity: clamped };
                saveSettings(newState);
                return newState;
            });
            // Propagate to HTML5 backend
            import('$lib/services/html5-audio').then(({ html5SetAutomixIntensity }) => {
                html5SetAutomixIntensity(clamped);
            });
            // Propagate to native backend
            import('$lib/services/native-audio').then(({ nativeAudioSetAutomixIntensity }) => {
                nativeAudioSetAutomixIntensity(clamped).catch(() => {});
            });
        },

        setSmartShuffle(enabled: boolean) {
            update(state => {
                const newState = { ...state, smartShuffle: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        /** only flips the stored preference after the backend verifies it */
        async setExclusiveMode(enabled: boolean): Promise<boolean> {
            const { nativeAudioSetExclusiveMode } = await import('$lib/services/native-audio');
            try {
                await nativeAudioSetExclusiveMode(enabled);
                update(state => {
                    const newState = { ...state, exclusiveMode: enabled };
                    saveSettings(newState);
                    return newState;
                });
                return true;
            } catch (error) {
                console.warn('[Settings] Exclusive mode rejected:', error);
                update(state => {
                    const newState = { ...state, exclusiveMode: !enabled };
                    saveSettings(newState);
                    return newState;
                });
                return false;
            }
        },

        setOutputDevice(device: string | null) {
            update(state => {
                const newState = { ...state, outputDevice: device };
                saveSettings(newState);
                return newState;
            });
        },

        setAutoSwitchDac(enabled: boolean) {
            update(state => {
                const newState = { ...state, autoSwitchDac: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setPauseOnDisconnect(enabled: boolean) {
            update(state => {
                const newState = { ...state, pauseOnDisconnect: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setReplayGainMode(mode: 'track' | 'album' | 'smart') {
            update(state => {
                const newState = { ...state, replayGainMode: mode };
                saveSettings(newState);
                return newState;
            });
        },

        setReplayGainPreampDb(db: number) {
            const clamped = Math.max(-6, Math.min(6, db));
            update(state => {
                const newState = { ...state, replayGainPreampDb: clamped };
                saveSettings(newState);
                return newState;
            });
        },

        setReplayGainPreventClipping(enabled: boolean) {
            update(state => {
                const newState = { ...state, replayGainPreventClipping: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        toggleListenBrainz() {
            update(state => {
                const newState = { ...state, listenBrainzEnabled: !state.listenBrainzEnabled };
                saveSettings(newState);
                return newState;
            });
        },

        toggleLastFm() {
            update(state => {
                const newState = { ...state, lastFmEnabled: !state.lastFmEnabled };
                saveSettings(newState);
                return newState;
            });
        },

        setStreamServerTracks(enabled: boolean) {
            update(state => {
                const newState = { ...state, streamServerTracks: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setAudioCacheMaxMb(maxMb: number) {
            update(state => {
                const newState = { ...state, audioCacheMaxMb: maxMb };
                saveSettings(newState);
                return newState;
            });
        },

        setKeyboardBindings(bindings: ShortcutBinding[] | null) {
            update(state => {
                const newState = { ...state, keyboardBindings: bindings };
                saveSettings(newState);
                return newState;
            });
        },

        setShortcutsEnabled(enabled: boolean) {
            update(state => {
                const newState = { ...state, shortcutsEnabled: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setRadioEnabled(enabled: boolean) {
            update(state => {
                const newState: AppSettings = {
                    ...state,
                    radioEnabled: enabled,
                    startupPage: !enabled && state.startupPage === 'radio' ? 'home' : state.startupPage,
                };
                saveSettings(newState);
                return newState;
            });
        },

        setAlphabeticalJump(enabled: boolean) {
            update(state => {
                const newState = { ...state, alphabeticalJump: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setCrossfadeSeconds(seconds: number) {
            // iOS: crossfade only works for local files via HTML5 backend
            // For streams, iOS uses AVQueuePlayer which doesn't support crossfade
            import('$lib/api/tauri').then(({ isTauri }) => {
                if (isTauri()) {
                    import('$lib/services/ios-audio').then(({ detectIsIOS }) => {
                        detectIsIOS().then(isIOS => {
                            if (isIOS && seconds > 0) {
                                // Check if we're currently playing a stream
                                Promise.all([
                                    import('$lib/stores/player/stores'),
                                    import('svelte/store'),
                                ]).then(([{ currentTrack }, { get }]) => {
                                    const track = currentTrack ? get(currentTrack) : null;
                                    const isStream = track && (track.source_type === 'server' || track.source_type === 'radio' || track.path?.startsWith('http'));

                                    if (isStream) {
                                        import('$lib/stores/toast').then(({ addToast }) => {
                                            addToast('Crossfade not supported for streams on iOS (uses native AVPlayer)', 'warning');
                                        });
                                    }
                                });
                            }
                        });
                    });
                }
            });
            
            update(state => {
                const newState = { ...state, crossfadeSeconds: seconds };
                saveSettings(newState);
                return newState;
            });
            import('$lib/services/native-audio').then(({ nativeAudioSetCrossfadeSeconds }) => {
                nativeAudioSetCrossfadeSeconds(seconds).catch(() => {});
            });
        },

        setCrossfadeCurve(curve: 'linear' | 'log' | 's-curve') {
            update(state => {
                const newState = { ...state, crossfadeCurve: curve };
                saveSettings(newState);
                return newState;
            });
            import('$lib/services/native-audio').then(({ nativeAudioSetCrossfadeCurve }) => {
                nativeAudioSetCrossfadeCurve(curve).catch(() => {});
            });
        },

        setStartupPage(page: StartupPage) {
            update(state => {
                const newState = { ...state, startupPage: page };
                saveSettings(newState);
                return newState;
            });
        },

        setLyricsAutoFetch(enabled: boolean) {
            update(state => {
                const newState = { ...state, lyricsAutoFetch: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setCoverAutoFetch(enabled: boolean) {
            update(state => {
                const newState = { ...state, coverAutoFetch: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setCheckUpdatesOnStartup(enabled: boolean) {
            update(state => {
                const newState = { ...state, checkUpdatesOnStartup: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setOfflineMode(enabled: boolean) {
            update(state => {
                const newState = { ...state, offlineMode: enabled };
                saveSettings(newState);
                return newState;
            });
            if (enabled) {
                import('$lib/stores/websocket').then(({ wsStore }) => {
                    wsStore.disconnect();
                }).catch(() => {});
            }
        },

        setCascadeEnabled(enabled: boolean) {
            update(state => {
                const newState = { ...state, cascadeEnabled: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setCascadeMaxRetriesPerProvider(retries: number) {
            const clamped = Math.max(1, Math.min(10, retries));
            update(state => {
                const newState = { ...state, cascadeMaxRetriesPerProvider: clamped };
                saveSettings(newState);
                return newState;
            });
        },

        setCascadeSkipDegradedProviders(enabled: boolean) {
            update(state => {
                const newState = { ...state, cascadeSkipDegradedProviders: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setCascadeSkipOfflineProviders(enabled: boolean) {
            update(state => {
                const newState = { ...state, cascadeSkipOfflineProviders: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setCascadeErrorRateThreshold(threshold: number) {
            const clamped = Math.max(0, Math.min(1, threshold));
            update(state => {
                const newState = { ...state, cascadeErrorRateThreshold: clamped };
                saveSettings(newState);
                return newState;
            });
        },

        setCascadeContinueMetadataOnSuccess(enabled: boolean) {
            update(state => {
                const newState = { ...state, cascadeContinueMetadataOnSuccess: enabled };
                saveSettings(newState);
                return newState;
            });
        },

        setListenBrainzTokenSet(set: boolean, username = '') {
            update(state => ({ ...state, listenBrainzTokenSet: set, listenBrainzUsername: username }));
        },

        setLastFmConnected(connected: boolean, username = '') {
            update(state => ({ ...state, lastFmConnected: connected, lastFmUsername: username }));
        },

        async initialize() {
            const state = loadSettings();

            // Fetch backend-managed settings
            try {
                const startMode = await invoke('get_window_start_mode') as 'normal' | 'maximized' | 'minimized';
                state.startMode = startMode;
            } catch (error) {
                console.error('[Settings] Failed to fetch start mode:', error);
            }

            // Fetch close-to-tray preference from backend
            try {
                const closeToTray = await invoke<boolean>('get_close_to_tray');
                state.closeToTray = closeToTray;
            } catch (error) {
                console.error('[Settings] Failed to fetch close-to-tray:', error);
            }

            // Fetch minimize-to-tray preference from backend
            try {
                const minimizeToTray = await invoke<boolean>('get_minimize_to_tray');
                state.minimizeToTray = minimizeToTray;
            } catch (error) {
                console.error('[Settings] Failed to fetch minimize-to-tray:', error);
            }

            // Check whether a ListenBrainz token is stored
            try {
                const tokenSet = await invoke<boolean>('get_listenbrainz_token_set');
                state.listenBrainzTokenSet = tokenSet;
            } catch (error) {
                console.error('[Settings] Failed to check LB token:', error);
            }

            // Check whether Last.fm is connected
            try {
                const lastFmStatus = await invoke<{ connected: boolean; username: string | null }>('get_lastfm_status');
                state.lastFmConnected = lastFmStatus.connected;
                state.lastFmUsername = lastFmStatus.username || '';
            } catch (error) {
                console.error('[Settings] Failed to check Last.fm status:', error);
            }

            if (state.skipSilence) {
                import('$lib/services/native-audio').then(({ nativeAudioSetSkipSilence }) => {
                    nativeAudioSetSkipSilence(true).catch(() => {});
                });
            }

            if (state.automixEnabled) {
                import('$lib/services/native-audio').then(({ nativeAudioSetAutomix }) => {
                    nativeAudioSetAutomix(true).catch(() => {});
                });
            }

            // device first: exclusive re-opens whichever device is selected
            if (state.outputDevice) {
                const { nativeAudioSetOutputDevice } = await import('$lib/services/native-audio');
                await nativeAudioSetOutputDevice(state.outputDevice).catch(() => {});
            }

            if (state.exclusiveMode && state.audioBackend !== 'html5') {
                const { nativeAudioSetExclusiveMode } = await import('$lib/services/native-audio');
                await nativeAudioSetExclusiveMode(true).catch(() => {});
            }

            set(state);
        },

        async setStartMode(mode: 'normal' | 'maximized' | 'minimized') {
            try {
                await invoke('set_window_start_mode', { mode });
                update(state => ({ ...state, startMode: mode }));
            } catch (error) {
                console.error('[Settings] Failed to set start mode:', error);
            }
        },

        async setCloseToTray(enabled: boolean) {
            try {
                await invoke('set_close_to_tray', { enabled });
                update(state => ({ ...state, closeToTray: enabled }));
            } catch (error) {
                console.error('[Settings] Failed to set close-to-tray:', error);
            }
        },

        async setMinimizeToTray(enabled: boolean) {
            try {
                await invoke('set_minimize_to_tray', { enabled });
                update(state => ({ ...state, minimizeToTray: enabled }));
            } catch (error) {
                console.error('[Settings] Failed to set minimize-to-tray:', error);
            }
        },

        getDownloadLocation(): string | null {
            return get({ subscribe }).downloadLocation;
        },
    };
}

export const appSettings = createSettingsStore();
