import { describe, it, expect } from 'vitest';
import { formatBytes, formatDuration, formatDurationMs, formatTime } from './format';

describe('format utils', () => {
    it('formats byte sizes cleanly', () => {
        expect(formatBytes(0)).toBe('0 B');
        expect(formatBytes(-5)).toBe('0 B');
        expect(formatBytes(512)).toBe('512 B');
        expect(formatBytes(1024)).toBe('1.0 KB');
        expect(formatBytes(1536, 2)).toBe('1.50 KB');
        expect(formatBytes(1024 * 1024 * 2.5)).toBe('2.5 MB');
    });

    it('formats playback timestamps cleanly', () => {
        expect(formatTime(null)).toBe('0:00');
        expect(formatTime(-10)).toBe('0:00');
        expect(formatTime(5)).toBe('0:05');
        expect(formatTime(125)).toBe('2:05');
        expect(formatTime(3661)).toBe('1:01:01');
    });

    it('formats human durations cleanly', () => {
        expect(formatDuration(0)).toBe('0m');
        expect(formatDuration(45)).toBe('45s');
        expect(formatDuration(180)).toBe('3m');
        expect(formatDuration(3600)).toBe('1h');
        expect(formatDuration(5400)).toBe('1h 30m');
    });

    it('formats millisecond durations cleanly', () => {
        expect(formatDurationMs(0)).toBe('0s');
        expect(formatDurationMs(null)).toBe('0s');
        expect(formatDurationMs(45_000)).toBe('45s');
        expect(formatDurationMs(120_000)).toBe('2m');
        expect(formatDurationMs(135_000)).toBe('2m 15s');
    });
});
