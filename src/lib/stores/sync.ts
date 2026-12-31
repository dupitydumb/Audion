// Sync state store — manages account sync state for the UI
//
// Provides reactive stores for:
// - Auth state (logged in? user profile?)
// - Sync status (syncing? pending changes? last sync time?)
// - Login/logout actions
// - Sync trigger

import { writable, derived, readable, get } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { isTauri } from '$lib/api/tauri';
import { refreshAll, loadPlaylists, clearLibrary, tracks } from '$lib/stores/library';
import { loadLikedTracks, likedTrackIds } from '$lib/stores/liked';
import { isOnline } from '$lib/stores/network';
import { loadActivityData, clearActivityData } from '$lib/stores/activity';
import { pluginStore } from '$lib/stores/plugin-store';
import { appSettings } from '$lib/stores/settings';

// ─── Types ───────────────────────────────────────────────────────────────────

export interface AuthState {
    is_logged_in: boolean;
    user_id: string | null;
    email: string | null;
    name: string | null;
    avatar_url: string | null;
    is_supporter: boolean;
    /** Unix timestamp in milliseconds. null = no expiry (active subscription). */
    supporter_until: number | null;
    /** Unix timestamp in milliseconds. null = never had a trial (pre-feature users or paid). */
    trial_started_at: number | null;
}

export interface SyncStatus {
    is_syncing: boolean;
    last_sync_at: string | null;
    pending_changes: number;
    failed_changes: number;
    last_error: string | null;
}

export interface SyncProgress {
    phase: string;
    message: string;
    current: number;
    total: number;
}

// ─── Stores ──────────────────────────────────────────────────────────────────

const defaultAuthState: AuthState = {
    is_logged_in: false,
    user_id: null,
    email: null,
    name: null,
    avatar_url: null,
    is_supporter: false,
    supporter_until: null,
    trial_started_at: null,
};

const defaultSyncStatus: SyncStatus = {
    is_syncing: false,
    last_sync_at: null,
    pending_changes: 0,
    failed_changes: 0,
    last_error: null,
};

function normalizeSyncStatus(status: Partial<SyncStatus> | null | undefined): SyncStatus {
    return {
        is_syncing: Boolean(status?.is_syncing),
        last_sync_at: status?.last_sync_at ?? null,
        pending_changes: typeof status?.pending_changes === 'number' ? status.pending_changes : 0,
        failed_changes: typeof status?.failed_changes === 'number' ? status.failed_changes : 0,
        last_error: status?.last_error ?? null,
    };
}

export function isLimitSyncError(error: string | null | undefined): boolean {
    return Boolean(error && /limit exceeded/i.test(error));
}

export function isNonRetryableSyncError(error: string | null | undefined): boolean {
    if (!error) return false;
    return /limit exceeded|not logged in|token refresh failed \(401|unauthorized|request failed: 40[0134]\b|request failed after token refresh: 40[0134]\b/i.test(
        error,
    );
}

export function formatSyncError(error: string | null | undefined): string {
    if (!error) return '';
    try {
        if (error.includes('{') && error.includes('}')) {
            const jsonStart = error.indexOf('{');
            const jsonEnd = error.lastIndexOf('}') + 1;
            const jsonStr = error.substring(jsonStart, jsonEnd);
            const parsed = JSON.parse(jsonStr);
            if (parsed.details) return String(parsed.details);
            if (parsed.message) return String(parsed.message);
            if (parsed.error) return String(parsed.error);
        }
    } catch {
        // Fallback to string cleanup below
    }
    return error
        .replace(/^Request failed(?: after token refresh)?:\s*\d+[^—-]*[—-]\s*/i, '')
        .replace(/^Request failed \[[^\]]+\] for https?:\/\/\S+:\s*/i, '')
        .trim();
}

const defaultSyncProgress: SyncProgress = {
    phase: '',
    message: '',
    current: 0,
    total: 0,
};

export const authState = writable<AuthState>(defaultAuthState);
export const syncStatus = writable<SyncStatus>(defaultSyncStatus);
export const syncProgress = writable<SyncProgress>(defaultSyncProgress);
/** Epoch timestamp (ms) when the next automatic retry is scheduled, or null if idle. */
export const nextRetryAt = writable<number | null>(null);
export type BillingCycle = 'annual' | 'monthly';
export type UpgradeModalContext = 'general' | 'trial' | 'limit' | 'value';

export const IS_PLAYSTORE = import.meta.env.VITE_PLAYSTORE === 'true';

export const showLoginModal = writable<boolean>(false);
export const loginModalMode = writable<'oauth' | 'custom_server'>('oauth');
export const showUpgradeModal = writable<boolean>(false);
export const upgradeModalContext = writable<UpgradeModalContext>('general');

export function openUpgradeModal(context: UpgradeModalContext = 'general'): void {
    if (IS_PLAYSTORE) return;
    upgradeModalContext.set(context);
    showUpgradeModal.set(true);
}

export const TRIAL_DAYS = 14;
const TRIAL_MS = TRIAL_DAYS * 24 * 60 * 60 * 1000;
const LEGACY_TRIAL_MS = 7 * 24 * 60 * 60 * 1000;

function resolveTrialExpiry(auth: AuthState): number | null {
    if (!auth.trial_started_at) return null;
    const targetExpiry = auth.trial_started_at + TRIAL_MS;
    const legacyExpiry = auth.trial_started_at + LEGACY_TRIAL_MS;
    if (auth.supporter_until !== null) {
        if (
            Math.abs(auth.supporter_until - targetExpiry) < 60_000 ||
            Math.abs(auth.supporter_until - legacyExpiry) < 60_000
        ) {
            return auth.supporter_until;
        }
    }
    return targetExpiry;
}

// Periodic clock store (ticks every minute) so trial status and countdown re-evaluate reactively mid-session
const clockTime = readable(Date.now(), (set) => {
    const interval = setInterval(() => set(Date.now()), 60 * 1000);
    return () => clearInterval(interval);
});

/** true when user is on a free trial (not a paid supporter and not expired) */
export const isOnTrial = derived([authState, clockTime], ([$auth, $now]) => {
    if (!$auth.trial_started_at || !$auth.is_supporter) return false;
    // They're a supporter — if supporterUntil matches either the 14-day or legacy 7-day trial window, it's a trial
    const trialExpiry = resolveTrialExpiry($auth);
    return (
        trialExpiry !== null &&
        $auth.supporter_until !== null &&
        trialExpiry > $now &&
        Math.abs($auth.supporter_until - trialExpiry) < 60_000
    );
});

/** Days remaining in trial (0–14). -1 if not on trial. */
export const trialDaysLeft = derived([authState, clockTime], ([$auth, $now]) => {
    const trialExpiry = resolveTrialExpiry($auth);
    if (trialExpiry === null) return -1;
    const msLeft = trialExpiry - $now;
    if (msLeft <= 0) return 0;
    return Math.min(TRIAL_DAYS, Math.ceil(msLeft / (24 * 60 * 60 * 1000)));
});

export interface CustomServerStatus {
    connected: boolean;
    url: string;
    user: string | null;
}

const defaultCustomServerStatus: CustomServerStatus = {
    connected: false,
    url: '',
    user: null,
};

export const customServerStatus = writable<CustomServerStatus>(defaultCustomServerStatus);

export interface ServerStats {
    total_tracks: number;
    total_albums: number;
    total_artists: number;
    total_size_bytes: number;
}

export const serverStats = writable<ServerStats | null>(null);

export async function refreshServerStats(): Promise<void> {
    if (!isTauri() || !get(customServerStatus).connected) {
        serverStats.set(null);
        return;
    }
    try {
        const stats = await invoke<ServerStats>('server_get_stats');
        serverStats.set(stats);
    } catch (e) {
        console.warn('[Server] Failed to fetch server stats:', e);
    }
}

export async function triggerServerScan(): Promise<void> {
    if (!isTauri() || !get(customServerStatus).connected) return;
    await invoke('server_trigger_scan');
}

// Derived convenience stores
export const isLoggedIn = derived(authState, ($auth) => $auth.is_logged_in);
export const isSupporter = derived(authState, ($auth) => $auth.is_supporter);
export const isSyncing = derived(syncStatus, ($status) => $status.is_syncing);
export const userName = derived(authState, ($auth) => $auth.name || $auth.email || 'User');
export const userAvatar = derived(authState, ($auth) => $auth.avatar_url);

// ─── Event listeners ─────────────────────────────────────────────────────────

let unlistenAuth: UnlistenFn | null = null;
let unlistenSync: UnlistenFn | null = null;
let unlistenServerEvent: UnlistenFn | null = null;
let unlistenDeepLink: UnlistenFn | null = null;
let unlistenProgress: UnlistenFn | null = null;
let unsubSyncStatus: (() => void) | null = null;
let unsubIsOnline: (() => void) | null = null;
let unsubAppSettings: (() => void) | null = null;
let visibilityHandler: (() => void) | null = null;
let activePollInterval: ReturnType<typeof setInterval> | null = null;
let activeSyncTimeout: ReturnType<typeof setTimeout> | null = null;
let activeRetryTimeout: ReturnType<typeof setTimeout> | null = null;
let retryAttempt = 0;
let isLocalTriggerInFlight = false;
let lastVisibleAt = Date.now();
let isAppVisible = true;

const AUTO_RETRY_BACKOFF_MS = [
    15_000,
    30_000,
    60_000,
    120_000,
    300_000,
    900_000,
];

function isBackgroundPaused(): boolean {
    if (isAppVisible) return false;
    return Date.now() - lastVisibleAt > 5 * 60 * 1000;
}

function clearScheduledRetry(): void {
    if (activeRetryTimeout) {
        clearTimeout(activeRetryTimeout);
        activeRetryTimeout = null;
    }
    nextRetryAt.set(null);
}

function resetRetryBackoff(): void {
    retryAttempt = 0;
    clearScheduledRetry();
}

function scheduleAutoRetry(errorMessage: string | null): void {
    clearScheduledRetry();
    if (!errorMessage || isNonRetryableSyncError(errorMessage)) {
        return;
    }
    if (!get(isLoggedIn) || !get(isOnline) || get(appSettings).offlineMode || isBackgroundPaused()) {
        return;
    }

    const baseDelay =
        AUTO_RETRY_BACKOFF_MS[Math.min(retryAttempt, AUTO_RETRY_BACKOFF_MS.length - 1)];
    const jitterFactor = 0.85 + Math.random() * 0.3;
    const delayMs = Math.round(baseDelay * jitterFactor);
    retryAttempt++;

    const scheduledFor = Date.now() + delayMs;
    nextRetryAt.set(scheduledFor);
    console.log(`[Sync] Scheduling auto-retry #${retryAttempt} in ${Math.round(delayMs / 1000)}s`);

    activeRetryTimeout = setTimeout(() => {
        activeRetryTimeout = null;
        nextRetryAt.set(null);
        if (!get(isLoggedIn) || !get(isOnline) || get(appSettings).offlineMode || isBackgroundPaused()) {
            return;
        }
        void triggerRealtimeSync();
    }, delayMs);
}

const CONSUMED_DEEP_LINKS_KEY = 'audion_consumed_deep_links';
const AUTH_LOGGED_OUT_KEY = 'audion_auth_logged_out';
let deepLinkConsumptionQueue: Promise<unknown> = Promise.resolve();

async function fingerprintDeepLink(url: string): Promise<string> {
    const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(url));
    return Array.from(new Uint8Array(digest), byte => byte.toString(16).padStart(2, '0')).join('');
}

async function isDeepLinkConsumed(url: string, markConsumed = false): Promise<boolean> {
    const fingerprint = await fingerprintDeepLink(url);
    // Serialize storage updates, including migration of previously stored URLs.
    const operation = deepLinkConsumptionQueue.then(async () => {
        try {
            const raw = sessionStorage.getItem(CONSUMED_DEEP_LINKS_KEY);
            const parsed: unknown = raw ? JSON.parse(raw) : [];
            const list: string[] = Array.isArray(parsed) ? parsed.filter(item => typeof item === 'string') : [];
            const fingerprints = await Promise.all(list.map(item =>
                /^[a-f0-9]{64}$/.test(item) ? item : fingerprintDeepLink(item)
            ));
            const consumed = fingerprints.includes(fingerprint);
            if (markConsumed && !consumed) fingerprints.push(fingerprint);
            if (JSON.stringify(fingerprints) !== raw) {
                sessionStorage.setItem(CONSUMED_DEEP_LINKS_KEY, JSON.stringify(fingerprints));
            }
            return consumed;
        } catch {
            return false;
        }
    });
    deepLinkConsumptionQueue = operation;
    return operation;
}

async function markDeepLinkConsumed(url: string): Promise<void> {
    await isDeepLinkConsumed(url, true);
}

function isAuthLoggedOut(): boolean {
    try {
        return sessionStorage.getItem(AUTH_LOGGED_OUT_KEY) === 'true';
    } catch {
        return false;
    }
}

async function handleThemeInstallDeepLink(themeUrl: string): Promise<void> {
    if (!themeUrl.startsWith('https://')) throw new Error('Theme URL must use https://');
    const { confirm } = await import('./dialogs');
    const confirmed = await confirm(
        `Do you want to install and apply the theme from:\n\n${themeUrl}?`,
        { title: 'Install Theme', confirmLabel: 'Install & Apply', cancelLabel: 'Cancel' }
    );
    if (!confirmed) return;

    const res = await fetch(themeUrl);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const text = await res.text();
    const raw = JSON.parse(text);
    const { parseThemePackage, theme } = await import('./theme');
    const pkg = parseThemePackage(raw);
    theme.applyPackage(pkg);
}

/**
 * Initialize sync stores — call on app startup.
 * Fetches current auth state and sync status from the Rust backend.
 * Sets up event listeners for real-time updates + deep link handling.
 */
export async function initSync(): Promise<void> {
    if (!isTauri()) return;

    try {
        // Fetch initial state
        const auth = await invoke<AuthState>('sync_get_auth_state');
        authState.set(auth);

        const status = normalizeSyncStatus(await invoke<SyncStatus>('sync_get_status'));
        syncStatus.set(status);

        try {
            const serverStatus = await invoke<CustomServerStatus>('server_get_status');
            customServerStatus.set(serverStatus);
        } catch (err) {
            console.error('[Sync] Failed to fetch server status:', err);
        }
    } catch (error) {
        console.error('[Sync] Failed to initialize:', error);
        // If we can't read auth state (e.g. database was deleted), reset to logged-out
        authState.set(defaultAuthState);
        syncStatus.set(defaultSyncStatus);
    }

    // Listen for auth state changes (e.g., deep-link callback)
    try {
        unlistenAuth = await listen<AuthState>('sync://auth-state-changed', (event) => {
            console.log('[Sync] Auth state changed:', event.payload);
            authState.set(event.payload);
        });

        unlistenSync = await listen<SyncStatus>('sync://status-changed', (event) => {
            console.log('[Sync] Status changed:', event.payload);
            const prev = get(syncStatus);
            const next = normalizeSyncStatus(event.payload);
            syncStatus.set(next);

            const syncJustFinished =
                (prev.is_syncing && !next.is_syncing) ||
                Boolean(next.last_sync_at && next.last_sync_at !== prev.last_sync_at && !next.is_syncing);

            if (!next.is_syncing) {
                if (syncJustFinished) {
                    syncProgress.set(defaultSyncProgress);
                    if (next.last_error) {
                        scheduleAutoRetry(next.last_error);
                    } else {
                        resetRetryBackoff();
                    }
                    if (!isLocalTriggerInFlight && !get(customServerStatus).connected) {
                        void reloadAfterSync();
                    }
                }
            } else {
                clearScheduledRetry();
            }
        });

        unlistenServerEvent = await listen<{ id: number; event_type: string }>('server://event', (event) => {
            const eventType = event.payload?.event_type || '';
            if (eventType.startsWith('liked.')) {
                loadLikedTracks();
            } else if (eventType.startsWith('playlist.')) {
                loadPlaylists();
            } else {
                refreshAll();
                refreshServerStats();
            }
        });

        unlistenProgress = await listen<SyncProgress>('sync://progress', (event) => {
            console.log(`[Sync] Progress: [${event.payload.phase}] ${event.payload.message} (${event.payload.current}/${event.payload.total})`);
            syncProgress.set(event.payload);
        });
    } catch (error) {
        console.error('[Sync] Failed to set up event listeners:', error);
    }

    // ─── Deep link handling (frontend fallback) ──────────────────────────
    // On some platforms, the Rust-side deep link handler may not fire.
    // Use the official JS deep-link API as a belt-and-suspenders approach.
    try {
        const { onOpenUrl } = await import('@tauri-apps/plugin-deep-link');

        unlistenDeepLink = await onOpenUrl(async (urls: string[]) => {
            console.log('[Sync] Deep link received (JS):', urls.map(redactDeepLinkUrl));
            for (const url of urls) {
                if (url.startsWith('audion://auth/callback')) {
                    await handleDeepLinkCallback(url);
                } else if (url.includes('install-plugin')) {
                    try {
                        const parsed = new URL(url);
                        const repoUrl = parsed.searchParams.get('url') || parsed.searchParams.get('repo');
                        if (repoUrl) {
                            console.log('[Sync] Deep link plugin install request:', repoUrl);
                            const { confirm } = await import('./dialogs');
                            const confirmed = await confirm(
                                `Do you want to install the plugin from repository:\n\n${repoUrl}?`,
                                { title: 'Install Plugin', confirmLabel: 'Install', cancelLabel: 'Cancel' }
                            );
                            if (confirmed) {
                                const { pluginStore } = await import('./plugin-store');
                                const installed = await pluginStore.installPluginFromRepo(repoUrl);
                                if (installed) {
                                    await markDeepLinkConsumed(url);
                                }
                            }
                        }
                    } catch (err) {
                        console.error('[Sync] Failed to handle plugin install deep link:', err);
                    }
                } else if (url.includes('install-theme')) {
                    try {
                        const parsed = new URL(url);
                        const themeUrl = parsed.searchParams.get('url') || parsed.searchParams.get('theme');
                        if (themeUrl) {
                            console.log('[Sync] Deep link theme install request:', themeUrl);
                            await handleThemeInstallDeepLink(themeUrl);
                        }
                        await markDeepLinkConsumed(url);
                    } catch (err) {
                        console.error('[Sync] Failed to handle theme install deep link:', err);
                    }
                }
            }
        });
    } catch (error) {
        console.error('[Sync] Failed to set up deep link listener:', error);
    }

    // Also check if the app was cold-started via a deep link.
    // IMPORTANT:
    // 1. Rust setup() already handles cold-start audion:// auth callbacks into SQLite.
    // 2. getCurrent() persists indefinitely in Tauri's plugin memory across webview refreshes (F5).
    // 3. We must never replay an auth callback if it was already consumed or if the user logged out!
    try {
        const { getCurrent } = await import('@tauri-apps/plugin-deep-link');
        const currentUrls = await getCurrent();
        if (currentUrls && currentUrls.length > 0) {
            console.log('[Sync] Checking current deep link from plugin:', currentUrls.map(redactDeepLinkUrl));
            for (const url of currentUrls) {
                if (await isDeepLinkConsumed(url)) {
                    console.log('[Sync] Skipping already consumed deep link:', redactDeepLinkUrl(url));
                    continue;
                }

                if (url.startsWith('audion://auth/callback')) {
                    // If user logged out in this session, do not replay stale deep link tokens!
                    if (isAuthLoggedOut()) {
                        console.log('[Sync] Skipping getCurrent() auth deep link — user logged out during this session');
                        await markDeepLinkConsumed(url);
                        continue;
                    }

                    const currentAuth = await invoke<AuthState>('sync_get_auth_state');
                    if (!currentAuth.is_logged_in) {
                        await handleDeepLinkCallback(url);
                    } else {
                        await markDeepLinkConsumed(url);
                        console.log('[Sync] Skipping getCurrent() deep link — user already logged in');
                    }
                } else if (url.includes('install-plugin')) {
                    try {
                        const parsed = new URL(url);
                        const repoUrl = parsed.searchParams.get('url') || parsed.searchParams.get('repo');
                        if (repoUrl) {
                            console.log('[Sync] Cold-start plugin install request:', repoUrl);
                            const { confirm } = await import('./dialogs');
                            const confirmed = await confirm(
                                `Do you want to install the plugin from repository:\n\n${repoUrl}?`,
                                { title: 'Install Plugin', confirmLabel: 'Install', cancelLabel: 'Cancel' }
                            );
                            if (confirmed) {
                                const { pluginStore } = await import('./plugin-store');
                                const installed = await pluginStore.installPluginFromRepo(repoUrl);
                                if (installed) {
                                    await markDeepLinkConsumed(url);
                                }
                            }
                        }
                    } catch (err) {
                        console.error('[Sync] Failed to handle cold-start plugin install deep link:', err);
                    }
                } else if (url.includes('install-theme')) {
                    await markDeepLinkConsumed(url);
                    try {
                        const parsed = new URL(url);
                        const themeUrl = parsed.searchParams.get('url') || parsed.searchParams.get('theme');
                        if (themeUrl) {
                            console.log('[Sync] Cold-start theme install request:', themeUrl);
                            await handleThemeInstallDeepLink(themeUrl);
                        }
                    } catch (err) {
                        console.error('[Sync] Failed to handle cold-start theme install deep link:', err);
                    }
                }
            }
        }
    } catch (error) {
        console.error('[Sync] Failed to check current deep link:', error);
    }


    // ─── Automatic Sync Trigger ──────────────────────────────────────────
    // Watch for pending changes, online status, offlineMode, and app visibility.
    // Push local edits after a short 2s debounce without a multi-hour cooldown,
    // pause background pushes when hidden for > 5 minutes, and retry transient
    // failures with capped exponential backoff.
    lastVisibleAt = Date.now();
    isAppVisible = typeof document === 'undefined' ? true : document.visibilityState === 'visible';

    if (typeof document !== 'undefined') {
        if (visibilityHandler) {
            document.removeEventListener('visibilitychange', visibilityHandler);
        }
        visibilityHandler = () => {
            const wasVisible = isAppVisible;
            isAppVisible = document.visibilityState === 'visible';
            if (isAppVisible) {
                lastVisibleAt = Date.now();
                if (!wasVisible && get(isLoggedIn) && get(isOnline) && !get(appSettings).offlineMode) {
                    resetRetryBackoff();
                    void triggerRealtimeSync();
                }
            }
        };
        document.addEventListener('visibilitychange', visibilityHandler);
    }

    // Prevent initial sync on app open, unless a previous retryable error needs backoff
    let isInitialCheck = true;

    if (unsubSyncStatus) unsubSyncStatus();
    unsubSyncStatus = syncStatus.subscribe(($status) => {
        if (isInitialCheck) {
            isInitialCheck = false;
            if ($status.last_error && !isNonRetryableSyncError($status.last_error)) {
                scheduleAutoRetry($status.last_error);
            }
            console.log('[Sync] Initial check complete');
            return;
        }

        const canSync =
            $status.pending_changes > 0 &&
            !$status.is_syncing &&
            !$status.last_error &&
            get(isOnline) &&
            !get(appSettings).offlineMode &&
            get(isLoggedIn) &&
            !isBackgroundPaused();

        if (canSync) {
            if (activeSyncTimeout) clearTimeout(activeSyncTimeout);
            activeSyncTimeout = setTimeout(() => {
                activeSyncTimeout = null;
                void triggerRealtimeSync();
            }, 2000); // 2 second debounce for real-time auto-sync
        } else if (
            activeSyncTimeout &&
            ($status.is_syncing || $status.pending_changes === 0 || get(appSettings).offlineMode)
        ) {
            clearTimeout(activeSyncTimeout);
            activeSyncTimeout = null;
        }
    });

    // Trigger when coming back online to push pending edits or recover from transient errors
    if (unsubIsOnline) unsubIsOnline();
    unsubIsOnline = isOnline.subscribe(($online) => {
        if (!$online) {
            clearScheduledRetry();
            return;
        }
        if (!isInitialCheck && get(isLoggedIn) && !get(appSettings).offlineMode && !isBackgroundPaused()) {
            resetRetryBackoff();
            void triggerRealtimeSync();
        }
    });

    // Trigger when user disables in-app Offline Mode; cancel timers when enabling it
    if (unsubAppSettings) unsubAppSettings();
    let prevOfflineMode = get(appSettings).offlineMode;
    unsubAppSettings = appSettings.subscribe(($settings) => {
        const offlineMode = Boolean($settings.offlineMode);
        if (offlineMode) {
            clearScheduledRetry();
            if (activeSyncTimeout) {
                clearTimeout(activeSyncTimeout);
                activeSyncTimeout = null;
            }
        } else if (prevOfflineMode && get(isLoggedIn) && get(isOnline) && !isBackgroundPaused()) {
            resetRetryBackoff();
            void triggerRealtimeSync();
        }
        prevOfflineMode = offlineMode;
    });
}

/**
 * Handle a deep link callback URL from the frontend side.
 * Extracts tokens and calls the backend to process them.
 */
function redactDeepLinkUrl(rawUrl: string): string {
    try {
        const parsed = new URL(rawUrl);
        for (const key of ['access_token', 'refresh_token', 'token']) {
            if (parsed.searchParams.has(key)) {
                parsed.searchParams.set(key, '[REDACTED]');
            }
        }
        return parsed.toString();
    } catch {
        return '<unparseable deep-link URL>';
    }
}

async function handleDeepLinkCallback(url: string): Promise<void> {
    try {
        if (isAuthLoggedOut() || await isDeepLinkConsumed(url)) return;

        const parsedUrl = new URL(url);
        const accessToken = parsedUrl.searchParams.get('access_token');
        const refreshToken = parsedUrl.searchParams.get('refresh_token');

        if (!accessToken || !refreshToken) {
            console.error('[Sync] Deep link missing tokens');
            return;
        }

        if (isAuthLoggedOut()) return;

        console.log('[Sync] Processing OAuth callback from deep link...');

        const auth = await invoke<AuthState>('sync_handle_auth_callback', {
            accessToken,
            refreshToken,
        });

        await markDeepLinkConsumed(url);
        // Logout may have happened while processing the callback.
        if (isAuthLoggedOut()) return;

        authState.set(auth);
        showLoginModal.set(false);

        // The backend spawns a full sync in the background.
        // Poll for completion so the UI updates when it finishes.
        pollSyncStatus();
    } catch (error) {
        console.error('[Sync] Failed to handle deep link callback:', error);
        // Even if the profile fetch failed, the tokens may have been stored.
        // Refresh auth state so the UI reflects whatever state Rust ended up in
        // and close the modal so the user isn't stuck.
        try {
            const auth = await invoke<AuthState>('sync_get_auth_state');
            authState.set(auth);
        } catch (_) {
            // ignore
        }
        showLoginModal.set(false);
    }
}

/**
 * Poll sync status until syncing is complete.
 * Updates the store on each poll so the UI reflects progress.
 */
function pollSyncStatus(intervalMs = 2000, maxAttempts = 60): void {
    if (activePollInterval) {
        clearInterval(activePollInterval);
        activePollInterval = null;
    }
    let attempts = 0;
    activePollInterval = setInterval(async () => {
        attempts++;
        try {
            const status = normalizeSyncStatus(await invoke<SyncStatus>('sync_get_status'));
            syncStatus.set(status);

            if (!status.is_syncing || attempts >= maxAttempts) {
                if (activePollInterval) {
                    clearInterval(activePollInterval);
                    activePollInterval = null;
                }
                if (attempts >= maxAttempts) {
                    console.warn('[Sync] Polling timed out after', maxAttempts, 'attempts');
                } else {
                    console.log('[Sync] Sync completed:', status);
                    reloadAfterSync();
                }
            }
        } catch (e) {
            console.error('[Sync] Failed to poll status:', e);
            if (activePollInterval) {
                clearInterval(activePollInterval);
                activePollInterval = null;
            }
        }
    }, intervalMs);
}

const attemptedSyncedCoverIds = new Set<number>();
let resolvingSyncedCovers = false;

/**
 * Resolve missing cover art for synced placeholder tracks (`sync://...`)
 * using registered cover-source plugins, then persist via `update_track_cover_url`.
 */
async function resolveMissingSyncedCovers(): Promise<void> {
    if (!isTauri() || resolvingSyncedCovers || !get(isOnline) || get(appSettings).offlineMode || !get(appSettings).coverAutoFetch) return;

    const runtime = pluginStore.getRuntime();
    if (!runtime) return;

    const candidates = get(tracks).filter(
        (t) =>
            t.path?.startsWith('sync://') &&
            !t.cover_url &&
            !t.track_cover_path &&
            !t.track_cover &&
            Boolean(t.title?.trim()) &&
            !attemptedSyncedCoverIds.has(t.id),
    );
    if (candidates.length === 0) return;

    resolvingSyncedCovers = true;
    let updatedCount = 0;

    try {
        const CONCURRENCY = 3;
        for (let i = 0; i < candidates.length; i += CONCURRENCY) {
            const batch = candidates.slice(i, i + CONCURRENCY);
            await Promise.all(
                batch.map(async (track) => {
                    attemptedSyncedCoverIds.add(track.id);
                    try {
                        const results = await runtime.resolveCover({
                            title: track.title || '',
                            artist: track.artist || undefined,
                            album: track.album || undefined,
                            type: 'cover',
                        });
                        const best = results
                            .filter((r) => r.status === 'success' && Boolean(r.url))
                            .sort((a, b) => (a.priority ?? 99) - (b.priority ?? 99))[0];
                        if (best?.url) {
                            await invoke('update_track_cover_url', {
                                trackId: track.id,
                                coverUrl: best.url,
                            });
                            updatedCount++;
                        }
                    } catch {
                        // Ignore individual cover lookup failures
                    }
                }),
            );
        }

        if (updatedCount > 0) {
            await refreshAll();
        }
    } finally {
        resolvingSyncedCovers = false;
    }
}

/**
 * Reload library, playlists, and liked tracks from the local DB after sync.
 * Called when a background sync finishes so the UI reflects imported data.
 */
async function reloadAfterSync(): Promise<void> {
    try {
        console.log('[Sync] Reloading data after sync...');
        await Promise.all([refreshAll(), loadLikedTracks(), loadActivityData()]);
        console.log('[Sync] Data reload complete');
        void resolveMissingSyncedCovers();
    } catch (error) {
        console.error('[Sync] Failed to reload data after sync:', error);
    }
}

/**
 * Clean up event listeners — call on app unmount.
 */
export function destroySync(): void {
    if (unlistenAuth) {
        unlistenAuth();
        unlistenAuth = null;
    }
    if (unlistenSync) {
        unlistenSync();
        unlistenSync = null;
    }
    if (unlistenServerEvent) {
        unlistenServerEvent();
        unlistenServerEvent = null;
    }
    if (unlistenDeepLink) {
        unlistenDeepLink();
        unlistenDeepLink = null;
    }
    if (unlistenProgress) {
        unlistenProgress();
        unlistenProgress = null;
    }
    if (unsubSyncStatus) {
        unsubSyncStatus();
        unsubSyncStatus = null;
    }
    if (unsubIsOnline) {
        unsubIsOnline();
        unsubIsOnline = null;
    }
    if (unsubAppSettings) {
        unsubAppSettings();
        unsubAppSettings = null;
    }
    if (visibilityHandler && typeof document !== 'undefined') {
        document.removeEventListener('visibilitychange', visibilityHandler);
        visibilityHandler = null;
    }
    if (activePollInterval) {
        clearInterval(activePollInterval);
        activePollInterval = null;
    }
    if (activeSyncTimeout) {
        clearTimeout(activeSyncTimeout);
        activeSyncTimeout = null;
    }
    resetRetryBackoff();
}

// ─── Actions ─────────────────────────────────────────────────────────────────

export interface EmailRegisterResult {
    ok: boolean;
    requires_verification: boolean;
    message: string;
}

/**
 * Start the OAuth login flow — opens the system browser.
 */
export async function startLogin(provider: 'google' | 'github' = 'google'): Promise<void> {
    if (!isTauri()) return;

    try {
        sessionStorage.removeItem(AUTH_LOGGED_OUT_KEY);
        await invoke('sync_reset_logout_state');
    } catch {
        // ignore
    }

    try {
        const serverUrl = await invoke<string>('sync_get_server_url');
        const loginUrl = `${serverUrl}/auth/${provider}`;

        // Open in system browser using the opener plugin
        const { openUrl } = await import('@tauri-apps/plugin-opener');
        await openUrl(loginUrl);

        // Close the login modal — the deep-link callback will handle the rest
        showLoginModal.set(false);
    } catch (error) {
        console.error('[Sync] Failed to start login:', error);
    }
}

/**
 * Register a new Audion Cloud account using email + password (triggers verification email).
 */
export async function registerWithEmail(
    email: string,
    password: string,
    name?: string,
): Promise<EmailRegisterResult> {
    if (!isTauri()) {
        throw new Error('Account registration is only available in the Audion app.');
    }
    return invoke<EmailRegisterResult>('sync_register_with_email', {
        email: email.trim(),
        password,
        name: name?.trim() ? name.trim() : null,
    });
}

/**
 * Sign in to Audion Cloud with a verified email + password.
 */
export async function loginWithEmail(email: string, password: string): Promise<AuthState> {
    if (!isTauri()) {
        throw new Error('Account sign-in is only available in the Audion app.');
    }

    try {
        sessionStorage.removeItem(AUTH_LOGGED_OUT_KEY);
        await invoke('sync_reset_logout_state');
    } catch {
        // ignore
    }

    const auth = await invoke<AuthState>('sync_login_with_password', {
        email: email.trim(),
        password,
    });
    authState.set(auth);
    showLoginModal.set(false);
    pollSyncStatus();
    return auth;
}

/**
 * Resend the email verification link for an unverified email account.
 */
export async function resendVerificationEmail(email: string): Promise<string> {
    if (!isTauri()) {
        throw new Error('Verification resend is only available in the Audion app.');
    }
    return invoke<string>('sync_resend_verification', { email: email.trim() });
}

/**
 * Request a password reset email for an Audion Cloud account.
 */
export async function requestPasswordReset(email: string): Promise<string> {
    if (!isTauri()) {
        throw new Error('Password reset is only available in the Audion app.');
    }
    return invoke<string>('sync_forgot_password', { email: email.trim() });
}

/**
 * Log out — revoke tokens, clear state.
 */
export async function logout(): Promise<void> {
    if (!isTauri()) return;

    // Invalidate active session deep links so webview refresh doesn't replay auth
    try {
        sessionStorage.setItem(AUTH_LOGGED_OUT_KEY, 'true');
        const { getCurrent } = await import('@tauri-apps/plugin-deep-link');
        const currentUrls = await getCurrent();
        if (currentUrls) {
            for (const u of currentUrls) {
                await markDeepLinkConsumed(u);
            }
        }
    } catch {
        // ignore
    }

    // Clear sync account data gracefully
    await clearLibrary();
    clearActivityData();
    likedTrackIds.set(new Set());

    try {
        await invoke('sync_logout');
    } catch (error) {
        console.error('[Sync] Failed to logout:', error);
        // Continue anyway — always clear frontend state regardless of backend errors
    }

    // Always reset frontend stores, even if the backend call failed
    resetRetryBackoff();
    authState.set(defaultAuthState);
    syncStatus.set(defaultSyncStatus);
    syncProgress.set(defaultSyncProgress);
    
    // Refresh local data after logout
    await Promise.all([refreshAll(), loadLikedTracks(), loadActivityData()]);
}

let pendingFollowUpSync = false;

/**
 * Trigger an immediate real-time sync (for local mutations, WebSocket sync_notify,
 * foreground resume, or reconnect). Bypasses the 12-hour cooldown and queues one
 * follow-up sync if a sync is already in progress.
 */
export async function triggerRealtimeSync(): Promise<void> {
    if (!isTauri()) return;
    if (get(appSettings).offlineMode) return;
    if (!get(authState).is_logged_in) return;

    if (get(syncStatus).is_syncing) {
        pendingFollowUpSync = true;
        return;
    }

    await triggerSync(true);
}

/**
 * Trigger a sync.
 * @param forced If true, ignores the 12-hour cooldown (manual or real-time trigger).
 */
export async function triggerSync(forced = true): Promise<void> {
    if (!isTauri()) return;
    if (get(appSettings).offlineMode) return;

    const auth = get(authState);
    if (!auth.is_logged_in) return;

    if (get(syncStatus).is_syncing) {
        if (forced) {
            pendingFollowUpSync = true;
        }
        return;
    }

    const LAST_SYNC_KEY = 'audion_last_auto_sync_at';
    const lastSync = parseInt(localStorage.getItem(LAST_SYNC_KEY) || '0', 10);
    const now = Date.now();
    const AUTO_SYNC_COOLDOWN_MS = 12 * 60 * 60 * 1000; // 12 hours

    // Only proceed if forced (manual/real-time) or 12 hours passed
    if (!forced && (now - lastSync < AUTO_SYNC_COOLDOWN_MS)) {
        console.log('[Sync] Automatic sync skipped — cooldown active');
        return;
    }

    try {
        console.log(`[Sync] Starting ${forced ? 'manual' : 'scheduled'} sync...`);
        clearScheduledRetry();
        isLocalTriggerInFlight = true;

        syncStatus.update((s) => ({ ...s, is_syncing: true, last_error: null }));
        syncProgress.set({ phase: 'sync', message: 'Starting sync...', current: 0, total: 0 });
        
        const status = normalizeSyncStatus(await invoke<SyncStatus>('sync_trigger'));
        console.log('[Sync] Sync completed locally:', status);

        // Only update cooldown timestamp after sync actually succeeds
        localStorage.setItem(LAST_SYNC_KEY, Date.now().toString());
        resetRetryBackoff();
        
        syncStatus.set(status);
        syncProgress.set(defaultSyncProgress);
        await reloadAfterSync();
    } catch (error) {
        console.error('[Sync] Sync failed:', error);

        const errorMessage = String(error);

        syncStatus.update((s) => ({
            ...s,
            is_syncing: false,
            last_error: errorMessage,
        }));
        syncProgress.set(defaultSyncProgress);
        scheduleAutoRetry(errorMessage);
    } finally {
        isLocalTriggerInFlight = false;
        if (pendingFollowUpSync) {
            pendingFollowUpSync = false;
            void triggerSync(true);
        }
    }
}

/**
 * Reset failed sync queue items (those that exhausted retries) and run sync immediately.
 */
export async function retryFailedChanges(): Promise<void> {
    if (!isTauri()) return;
    if (get(appSettings).offlineMode || !get(isOnline)) return;
    if (!get(authState).is_logged_in) return;
    if (get(syncStatus).is_syncing) return;

    try {
        clearScheduledRetry();
        isLocalTriggerInFlight = true;
        syncStatus.update((s) => ({ ...s, is_syncing: true, last_error: null }));
        syncProgress.set({ phase: 'sync', message: 'Retrying failed changes...', current: 0, total: 0 });

        const status = normalizeSyncStatus(await invoke<SyncStatus>('sync_retry_failed'));
        resetRetryBackoff();
        syncStatus.set(status);
        syncProgress.set(defaultSyncProgress);
        await reloadAfterSync();
    } catch (error) {
        const errorMessage = String(error);
        console.error('[Sync] Retry failed changes error:', error);
        syncStatus.update((s) => ({
            ...s,
            is_syncing: false,
            last_error: errorMessage,
        }));
        syncProgress.set(defaultSyncProgress);
        scheduleAutoRetry(errorMessage);
    } finally {
        isLocalTriggerInFlight = false;
    }
}

/**
 * Permanently discard sync queue items that exhausted all retries.
 */
export async function discardFailedChanges(): Promise<void> {
    if (!isTauri()) return;
    if (!get(authState).is_logged_in) return;

    try {
        const status = normalizeSyncStatus(await invoke<SyncStatus>('sync_discard_failed'));
        syncStatus.set(status);
    } catch (error) {
        console.error('[Sync] Failed to discard failed changes:', error);
        throw error;
    }
}

/**
 * Force a full resync from the server (pull snapshot + push unmapped local data + drain queue).
 */
export async function forceFullSync(): Promise<void> {
    if (!isTauri()) return;
    if (get(appSettings).offlineMode || !get(isOnline)) return;
    if (!get(authState).is_logged_in) return;
    if (get(syncStatus).is_syncing) return;

    try {
        clearScheduledRetry();
        isLocalTriggerInFlight = true;
        syncStatus.update((s) => ({ ...s, is_syncing: true, last_error: null }));
        syncProgress.set({ phase: 'pull', message: 'Starting full resync...', current: 0, total: 0 });

        const status = normalizeSyncStatus(await invoke<SyncStatus>('sync_force_full'));
        resetRetryBackoff();
        syncStatus.set(status);
        syncProgress.set(defaultSyncProgress);
        await reloadAfterSync();
    } catch (error) {
        const errorMessage = String(error);
        console.error('[Sync] Force full sync failed:', error);
        syncStatus.update((s) => ({
            ...s,
            is_syncing: false,
            last_error: errorMessage,
        }));
        syncProgress.set(defaultSyncProgress);
        scheduleAutoRetry(errorMessage);
    } finally {
        isLocalTriggerInFlight = false;
    }
}

/**
 * Enqueue a sync change (called after local mutations).
 */
export async function enqueueChange(
    entityType: string,
    entityId: string,
    operation: string,
    payload?: Record<string, unknown>,
): Promise<void> {
    if (!isTauri() || !get(isLoggedIn)) return;

    try {
        await invoke('sync_enqueue_change', {
            entityType,
            entityId,
            operation,
            payload: payload ? JSON.stringify(payload) : null,
        });

        // Update pending count optimistically only while still logged in
        if (get(isLoggedIn)) {
            syncStatus.update((s) => ({
                ...s,
                pending_changes: s.pending_changes + 1,
            }));
        }
    } catch (error) {
        // Don't throw — sync queue failures shouldn't break the app
        console.warn('[Sync] Failed to enqueue change:', error);
    }
}

/**
 * Delete the user's account (GDPR).
 */
export async function deleteAccount(): Promise<void> {
    if (!isTauri()) return;

    try {
        await invoke('sync_delete_account');
    } catch (error) {
        console.error('[Sync] Failed to delete account:', error);
        // Always reset frontend state even on failure
        authState.set(defaultAuthState);
        syncStatus.set(defaultSyncStatus);
        syncProgress.set(defaultSyncProgress);
        throw error;
    }

    // Reset frontend stores on success
    authState.set(defaultAuthState);
    syncStatus.set(defaultSyncStatus);
    syncProgress.set(defaultSyncProgress);
}

/**
 * Open the hosted Audion web support/subscription portal in the system browser.
 * When signed in, mints a short-lived single-use handoff link so the user arrives signed in.
 */
export async function openSubscribePortal(billingCycle?: BillingCycle): Promise<void> {
    if (IS_PLAYSTORE) return;
    let url = 'https://api.audionplayer.com/subscribe';
    if (isTauri()) {
        url = await invoke<string>('sync_get_subscribe_url');
    }
    if (billingCycle) {
        try {
            const parsed = new URL(url);
            parsed.searchParams.set('plan', billingCycle);
            url = parsed.toString();
        } catch {
            // Keep original URL if non-standard
        }
    }
    const { openUrl } = await import('@tauri-apps/plugin-opener');
    await openUrl(url);
}

/**
 * Reconcile supporter status from the server and refresh local auth state + sync status.
 */
export async function refreshSupporterStatus(): Promise<AuthState> {
    if (!isTauri()) {
        throw new Error('Account refresh is only available in the Audion app.');
    }
    const auth = await invoke<AuthState>('sync_refresh_auth_state');
    authState.set(auth);
    pollSyncStatus();
    return auth;
}

/**
 * Refresh auth state from backend (e.g., after returning from background).
 */
export async function refreshAuthState(): Promise<void> {
    if (!isTauri()) return;

    try {
        const auth = await invoke<AuthState>('sync_get_auth_state');
        authState.set(auth);
    } catch (error) {
        console.error('[Sync] Failed to refresh auth state:', error);
        // If we can't read auth state (e.g. database was deleted), reset to logged-out
        authState.set(defaultAuthState);
    }
}

/**
 * Test connection to a custom server with username and password.
 */
export async function testCustomServerConnection(url: string, username: string, password: string): Promise<void> {
    if (!isTauri()) return;
    await invoke('server_test_connection', { url, username, password });
}

/**
 * Connect to a custom server with username and password.
 */
export async function connectCustomServerPassword(url: string, username: string, password: string): Promise<void> {
    if (!isTauri()) return;
    
    try {
        sessionStorage.removeItem('audion_auth_logged_out');
    } catch {
        // ignore
    }

    // Clear old data gracefully before connecting to new server
    await clearLibrary();
    clearActivityData();
    likedTrackIds.set(new Set());
    
    await invoke('server_connect', { url, username, password });
    const status = await invoke<CustomServerStatus>('server_get_status');
    customServerStatus.set(status);
    await refreshAuthState();
    await Promise.all([refreshAll(), loadLikedTracks(), loadActivityData()]);
}

/**
 * Disconnect from the custom server.
 */
export async function disconnectCustomServer(): Promise<void> {
    if (!isTauri()) return;

    try {
        sessionStorage.setItem('audion_auth_logged_out', 'true');
    } catch {
        // ignore
    }

    // Clear custom server data before loading local data
    await clearLibrary();
    clearActivityData();
    likedTrackIds.set(new Set());

    await invoke('server_disconnect');
    customServerStatus.set(defaultCustomServerStatus);
    await refreshAuthState();
    await Promise.all([refreshAll(), loadLikedTracks(), loadActivityData()]);
}


