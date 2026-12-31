import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { get } from 'svelte/store';

const mockInvoke = vi.fn();
const mockOpenUrl = vi.fn<(url: string) => Promise<void>>(async () => {});

vi.mock('@tauri-apps/plugin-opener', () => ({
    openUrl: (url: string) => mockOpenUrl(url),
}));

vi.mock('@tauri-apps/api/core', () => ({
    invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock('@tauri-apps/api/event', () => ({
    listen: vi.fn(async () => () => {}),
}));

vi.mock('$lib/api/tauri', async (importOriginal) => {
    const actual = await importOriginal<typeof import('$lib/api/tauri')>();
    return {
        ...actual,
        isTauri: () => true,
        isAndroid: () => false,
        isIOS: () => false,
        audioSetCacheLimit: vi.fn(async () => {}),
    };
});

vi.mock('$lib/stores/library', () => ({
    refreshAll: vi.fn(async () => {}),
    loadPlaylists: vi.fn(async () => {}),
    clearLibrary: vi.fn(async () => {}),
}));

vi.mock('$lib/stores/liked', async () => {
    const { writable } = await import('svelte/store');
    return {
        loadLikedTracks: vi.fn(async () => {}),
        likedTrackIds: writable(new Set<number>()),
    };
});

vi.mock('$lib/stores/network', async () => {
    const { writable } = await import('svelte/store');
    return {
        isOnline: writable(true),
    };
});

vi.mock('$lib/stores/activity', () => ({
    loadActivityData: vi.fn(async () => {}),
    clearActivityData: vi.fn(() => {}),
}));

describe('sync store durability', () => {
    const storage = new Map<string, string>();

    beforeEach(() => {
        storage.clear();
        mockInvoke.mockReset();
        vi.stubGlobal('localStorage', {
            getItem: (key: string) => storage.get(key) ?? null,
            setItem: (key: string, value: string) => {
                storage.set(key, value);
            },
            removeItem: (key: string) => {
                storage.delete(key);
            },
        });
    });

    afterEach(() => {
        vi.unstubAllGlobals();
        vi.resetModules();
    });

    it('updates LAST_SYNC_KEY only when triggerSync succeeds', async () => {
        const { authState, syncStatus, triggerSync } = await import('./sync');
        authState.set({
            is_logged_in: true,
            user_id: 'u1',
            email: 'u@example.com',
            name: 'User',
            avatar_url: null,
            is_supporter: false,
            supporter_until: null,
            trial_started_at: null,
        });

        mockInvoke.mockRejectedValueOnce(new Error('network down'));
        await triggerSync(true);

        expect(storage.has('audion_last_auto_sync_at')).toBe(false);
        expect(get(syncStatus).last_error).toContain('network down');
        expect(get(syncStatus).is_syncing).toBe(false);

        mockInvoke.mockResolvedValueOnce({
            is_syncing: false,
            last_sync_at: '2026-12-03T18:00:00Z',
            pending_changes: 0,
            last_error: null,
        });
        await triggerSync(true);

        expect(storage.has('audion_last_auto_sync_at')).toBe(true);
        expect(get(syncStatus).last_error).toBeNull();
    });

    it('does not increment pending_changes or invoke backend when logged out', async () => {
        const { authState, syncStatus, enqueueChange } = await import('./sync');
        authState.set({
            is_logged_in: false,
            user_id: null,
            email: null,
            name: null,
            avatar_url: null,
            is_supporter: false,
            supporter_until: null,
            trial_started_at: null,
        });
        syncStatus.set({
            is_syncing: false,
            last_sync_at: null,
            pending_changes: 0,
            failed_changes: 0,
            last_error: null,
        });

        await enqueueChange('playlist', 'local_1', 'create', { name: 'Offline' });
        expect(mockInvoke).not.toHaveBeenCalled();
        expect(get(syncStatus).pending_changes).toBe(0);

        authState.update((a) => ({ ...a, is_logged_in: true, user_id: 'u1' }));
        mockInvoke.mockResolvedValueOnce(undefined);
        await enqueueChange('playlist', 'local_1', 'create', { name: 'Online' });
        expect(mockInvoke).toHaveBeenCalledTimes(1);
        expect(get(syncStatus).pending_changes).toBe(1);
    });

    it('triggerRealtimeSync bypasses the 12-hour cooldown and queues one follow-up sync when busy', async () => {
        const { authState, triggerRealtimeSync } = await import('./sync');
        authState.set({
            is_logged_in: true,
            user_id: 'u1',
            email: 'u@example.com',
            name: 'User',
            avatar_url: null,
            is_supporter: false,
            supporter_until: null,
            trial_started_at: null,
        });

        // Simulate a sync that happened 1 second ago (within old 12h cooldown)
        storage.set('audion_last_auto_sync_at', Date.now().toString());

        let resolveFirst!: (val: unknown) => void;
        mockInvoke
            .mockImplementationOnce(() => new Promise((resolve) => { resolveFirst = resolve; }))
            .mockResolvedValueOnce({
                is_syncing: false,
                last_sync_at: '2026-12-08T10:35:00Z',
                pending_changes: 0,
                last_error: null,
            });

        const firstRun = triggerRealtimeSync();
        // Trigger a second realtime sync while first is in flight
        await triggerRealtimeSync();
        expect(mockInvoke).toHaveBeenCalledTimes(1);

        resolveFirst({
            is_syncing: false,
            last_sync_at: '2026-12-08T10:35:00Z',
            pending_changes: 0,
            last_error: null,
        });
        await firstRun;
        // Flush queued follow-up sync microtask
        await new Promise((r) => setTimeout(r, 0));

        expect(mockInvoke).toHaveBeenCalledTimes(2);
    });

    it('schedules automatic backoff retry on transient errors and skips retry on non-retryable errors', async () => {
        vi.useFakeTimers();
        try {
            const { authState, nextRetryAt, triggerSync } = await import('./sync');
            authState.set({
                is_logged_in: true,
                user_id: 'u1',
                email: 'u@example.com',
                name: 'User',
                avatar_url: null,
                is_supporter: false,
                supporter_until: null,
                trial_started_at: null,
            });

            // Non-retryable limit error must not schedule a retry
            mockInvoke.mockRejectedValueOnce(new Error('Request failed: 403 Forbidden — {"error":"Limit Exceeded"}'));
            await triggerSync(true);
            expect(get(nextRetryAt)).toBeNull();

            // Transient 503 error schedules a retry and clears nextRetryAt once retry succeeds
            mockInvoke
                .mockRejectedValueOnce(new Error('Request failed: 503 Service Unavailable — upstream down'))
                .mockResolvedValueOnce({
                    is_syncing: false,
                    last_sync_at: '2026-12-08T10:40:00Z',
                    pending_changes: 0,
                    failed_changes: 0,
                    last_error: null,
                });

            await triggerSync(true);
            const scheduled = get(nextRetryAt);
            expect(scheduled).not.toBeNull();

            await vi.advanceTimersByTimeAsync(25_000);
            expect(mockInvoke).toHaveBeenCalledTimes(3);
            expect(get(nextRetryAt)).toBeNull();
        } finally {
            vi.useRealTimers();
        }
    });

    it('formats sync errors cleanly and wires retryFailedChanges, discardFailedChanges, and forceFullSync', async () => {
        const {
            authState,
            syncStatus,
            formatSyncError,
            isLimitSyncError,
            isNonRetryableSyncError,
            retryFailedChanges,
            discardFailedChanges,
            forceFullSync,
        } = await import('./sync');

        expect(formatSyncError('Request failed: 403 Forbidden — {"error":"Limit Exceeded","details":"Playlist limit exceeded (3)"}')).toBe(
            'Playlist limit exceeded (3)',
        );
        expect(formatSyncError('Request failed: 503 Service Unavailable — gateway timeout')).toBe('gateway timeout');
        expect(isLimitSyncError('Request failed: 403 — Limit Exceeded')).toBe(true);
        expect(isNonRetryableSyncError('Request failed: 503 Service Unavailable')).toBe(false);
        expect(isNonRetryableSyncError('Token refresh failed (401): expired')).toBe(true);

        authState.set({
            is_logged_in: true,
            user_id: 'u1',
            email: 'u@example.com',
            name: 'User',
            avatar_url: null,
            is_supporter: true,
            supporter_until: null,
            trial_started_at: null,
        });

        mockInvoke.mockResolvedValueOnce({
            is_syncing: false,
            last_sync_at: '2026-12-08T11:00:00Z',
            pending_changes: 0,
            failed_changes: 0,
            last_error: null,
        });
        await retryFailedChanges();
        expect(mockInvoke).toHaveBeenCalledWith('sync_retry_failed');
        expect(get(syncStatus).failed_changes).toBe(0);

        mockInvoke.mockResolvedValueOnce({
            is_syncing: false,
            last_sync_at: '2026-12-08T11:00:00Z',
            pending_changes: 0,
            failed_changes: 0,
            last_error: null,
        });
        await discardFailedChanges();
        expect(mockInvoke).toHaveBeenCalledWith('sync_discard_failed');

        mockInvoke.mockResolvedValueOnce({
            is_syncing: false,
            last_sync_at: '2026-12-08T11:05:00Z',
            pending_changes: 0,
            failed_changes: 0,
            last_error: null,
        });
        await forceFullSync();
        expect(mockInvoke).toHaveBeenCalledWith('sync_force_full');
    });

    it('preserves authState when deleteAccount fails (e.g. 409 active subscription) and clears it on success', async () => {
        const { authState, deleteAccount } = await import('./sync');
        authState.set({
            is_logged_in: true,
            user_id: 'u-del',
            email: 'del@example.com',
            name: 'Del User',
            avatar_url: null,
            is_supporter: true,
            supporter_until: null,
            trial_started_at: null,
        });

        mockInvoke.mockRejectedValueOnce(
            new Error('Request failed: 409 Conflict — {"code":"ACTIVE_SUBSCRIPTION_EXISTS"}'),
        );
        await expect(deleteAccount()).rejects.toThrow('ACTIVE_SUBSCRIPTION_EXISTS');
        expect(get(authState).is_logged_in).toBe(true);
        expect(get(authState).user_id).toBe('u-del');

        mockInvoke.mockResolvedValueOnce(undefined);
        await deleteAccount();
        expect(get(authState).is_logged_in).toBe(false);
        expect(get(authState).user_id).toBeNull();
    });
});

describe('conversion funnel & 14-day trial window', () => {
    beforeEach(() => {
        mockInvoke.mockReset();
        mockOpenUrl.mockReset();
    });

    afterEach(() => {
        vi.resetModules();
    });

    it('recognizes a 14-day trial and computes remaining days accurately', async () => {
        const { authState, isOnTrial, trialDaysLeft, TRIAL_DAYS } = await import('./sync');
        expect(TRIAL_DAYS).toBe(14);
        const now = Date.now();
        const fourteenDaysMs = 14 * 24 * 60 * 60 * 1000;

        authState.set({
            is_logged_in: true,
            user_id: 'u-trial',
            email: 'trial@example.com',
            name: 'Trial User',
            avatar_url: null,
            is_supporter: true,
            supporter_until: now + fourteenDaysMs,
            trial_started_at: now,
        });

        expect(get(isOnTrial)).toBe(true);
        expect(get(trialDaysLeft)).toBe(14);
    });

    it('remains backwards-compatible with existing 7-day trials issued by the server', async () => {
        const { authState, isOnTrial, trialDaysLeft } = await import('./sync');
        const now = Date.now();
        const sevenDaysMs = 7 * 24 * 60 * 60 * 1000;

        authState.set({
            is_logged_in: true,
            user_id: 'u-legacy',
            email: 'legacy@example.com',
            name: 'Legacy Trial',
            avatar_url: null,
            is_supporter: true,
            supporter_until: now + sevenDaysMs,
            trial_started_at: now,
        });

        expect(get(isOnTrial)).toBe(true);
        expect(get(trialDaysLeft)).toBe(7);
    });

    it('opens UpgradeModal with the requested context and appends billing cycle to subscribe portal URL', async () => {
        const {
            showUpgradeModal,
            upgradeModalContext,
            openUpgradeModal,
            openSubscribePortal,
        } = await import('./sync');

        openUpgradeModal('value');
        expect(get(showUpgradeModal)).toBe(true);
        expect(get(upgradeModalContext)).toBe('value');

        mockInvoke.mockResolvedValueOnce('https://api.audionplayer.com/subscribe?handoff=abc123');
        await openSubscribePortal('annual');

        expect(mockOpenUrl).toHaveBeenCalledWith(
            'https://api.audionplayer.com/subscribe?handoff=abc123&plan=annual',
        );
    });
});
