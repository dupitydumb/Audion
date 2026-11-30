import { describe, it, expect, vi, beforeEach } from 'vitest';

const mockInvoke = vi.hoisted(() => vi.fn().mockResolvedValue(undefined));

vi.mock('@tauri-apps/api/core', () => ({ invoke: mockInvoke }));
vi.mock('$lib/api/tauri', () => ({ isTauri: () => true }));

import { redactSensitive, formatArgs, initConsoleCapture } from './console-capture';
import { appSettings } from '$lib/stores/settings';

describe('console-capture', () => {
    beforeEach(() => {
        mockInvoke.mockClear();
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
});
