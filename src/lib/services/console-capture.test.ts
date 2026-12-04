import { describe, it, expect, vi, beforeEach } from 'vitest';

const mockInvoke = vi.hoisted(() => vi.fn().mockResolvedValue(undefined));

vi.mock('@tauri-apps/api/core', () => ({ invoke: mockInvoke }));
vi.mock('$lib/api/tauri', () => ({ isTauri: () => true }));

import { get } from 'svelte/store';
import {
    redactSensitive,
    formatArgs,
    initConsoleCapture,
    capturedLogs,
    clearCapturedLogs,
} from './console-capture';
import { appSettings } from '$lib/stores/settings';

describe('console-capture', () => {
    beforeEach(() => {
        mockInvoke.mockClear();
        clearCapturedLogs();
    });

    it('redacts query tokens and Bearer headers', () => {
        const msg = redactSensitive(
            'Stream URL: https://music.local/api/tracks/1/stream?token=secret123&quality=high Bearer eyJhbGciOiJIUzI1NiJ9.abc.def',
        );
        expect(msg).toBe(
            'Stream URL: https://music.local/api/tracks/1/stream?token=[REDACTED]&quality=high Bearer [REDACTED]',
        );
    });

    it('formats Error objects and redacts sensitive args', () => {
        const formatted = formatArgs([
            'Failed:',
            new Error('fetch https://example.com?access_token=xyz&sig=999 failed'),
        ]);
        expect(formatted).toContain('access_token=[REDACTED]');
        expect(formatted).toContain('sig=[REDACTED]');
    });

    it('forwards error/warn always, and gates log/debug behind developerMode', () => {
        initConsoleCapture();

        appSettings.setDeveloperMode(false);
        console.error('fatal crash ?token=abc');
        console.warn('minor warning');
        expect(mockInvoke).toHaveBeenCalledWith('log_from_frontend', {
            level: 'error',
            message: 'fatal crash ?token=[REDACTED]',
        });
        expect(mockInvoke).toHaveBeenCalledWith('log_from_frontend', {
            level: 'warn',
            message: 'minor warning',
        });

        mockInvoke.mockClear();
        console.log('noisy trace');
        console.debug('verbose trace');
        if (!import.meta.env.DEV) {
            expect(mockInvoke).not.toHaveBeenCalled();
        }
    });

    it('records entries in capturedLogs and clears them with clearCapturedLogs', () => {
        initConsoleCapture();
        appSettings.setDeveloperMode(true);

        console.error('playback error ?token=secret');
        console.log('debug trace line');

        const entries = get(capturedLogs);
        expect(entries.length).toBe(2);
        expect(entries[0].level).toBe('error');
        expect(entries[0].message).toBe('playback error ?token=[REDACTED]');
        expect(entries[1].level).toBe('info');
        expect(entries[1].message).toBe('debug trace line');

        clearCapturedLogs();
        expect(get(capturedLogs)).toEqual([]);
    });
});
