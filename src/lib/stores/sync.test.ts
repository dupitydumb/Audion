import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { get } from 'svelte/store';

const mockInvoke = vi.fn();

vi.mock('@tauri-apps/api/core', () => ({
    invoke: (...args: unknown[]) => mockInvoke(...args),
}));

vi.mock('@tauri-apps/api/event', () => ({
    listen: vi.fn(async () => () => {}),
}));

vi.mock('$lib/api/tauri', () => ({
    isTauri: () => true,
}));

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
});
