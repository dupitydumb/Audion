import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { streamFallbackManager } from './streamFallbackManager';

describe('StreamFallbackManager', () => {
    beforeEach(() => {
        // Reset the manager state before each test
        streamFallbackManager.reset(1, 'http://example.com/track1.mp3');
        streamFallbackManager.reset(2, 'http://example.com/track2.mp3');
        vi.useFakeTimers();
    });

    afterEach(() => {
        vi.useRealTimers();
    });

    describe('tryWithFallback', () => {
        it('succeeds on first attempt', async () => {
            const primaryFn = vi.fn().mockResolvedValue('success');
            const fallbackFn = vi.fn();

            const result = await streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn);

            expect(result).toBe('success');
            expect(primaryFn).toHaveBeenCalledTimes(1);
            expect(fallbackFn).not.toHaveBeenCalled();
            expect(streamFallbackManager.getAttempts(1, 'http://example.com/track1.mp3')).toBe(0);
        });

        it('retries primary with exponential backoff on retryable error', async () => {
            const primaryFn = vi.fn()
                .mockRejectedValueOnce(new Error('network error'))
                .mockResolvedValue('success on retry');
            const fallbackFn = vi.fn();

            const promise = streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn);

            // Fast-forward through the backoff delay (1000ms * 2^0 = 1000ms)
            await vi.advanceTimersByTimeAsync(1000);

            const result = await promise;

            expect(result).toBe('success on retry');
            expect(primaryFn).toHaveBeenCalledTimes(2);
            expect(fallbackFn).not.toHaveBeenCalled();
            expect(streamFallbackManager.getAttempts(1, 'http://example.com/track1.mp3')).toBe(0); // Reset on success
        });

        it('tries fallback function when primary fails', async () => {
            const primaryFn = vi.fn().mockRejectedValue(new Error('connection refused'));
            const fallbackFn = vi.fn().mockResolvedValue('fallback success');

            const promise = streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn);

            await vi.advanceTimersByTimeAsync(1000);

            const result = await promise;

            expect(result).toBe('fallback success');
            expect(primaryFn).toHaveBeenCalledTimes(2); // Primary tried, then fallback
            expect(fallbackFn).toHaveBeenCalledTimes(1);
        });

        it('does not retry non-retryable errors (404)', async () => {
            const primaryFn = vi.fn().mockRejectedValue(new Error('404 not found'));
            const fallbackFn = vi.fn();

            await expect(
                streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn)
            ).rejects.toThrow('404 not found');

            expect(primaryFn).toHaveBeenCalledTimes(1);
            expect(fallbackFn).not.toHaveBeenCalled();
        });

        it('does not retry non-retryable errors (401)', async () => {
            const primaryFn = vi.fn().mockRejectedValue(new Error('401 unauthorized'));
            const fallbackFn = vi.fn();

            await expect(
                streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn)
            ).rejects.toThrow('401 unauthorized');

            expect(primaryFn).toHaveBeenCalledTimes(1);
            expect(fallbackFn).not.toHaveBeenCalled();
        });

        it('does not retry non-retryable errors (unsupported format)', async () => {
            const primaryFn = vi.fn().mockRejectedValue(new Error('unsupported codec'));
            const fallbackFn = vi.fn();

            await expect(
                streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn)
            ).rejects.toThrow('unsupported codec');

            expect(primaryFn).toHaveBeenCalledTimes(1);
            expect(fallbackFn).not.toHaveBeenCalled();
        });

        it('respects max retries (3)', async () => {
            const primaryFn = vi.fn().mockRejectedValue(new Error('timeout'));
            const fallbackFn = vi.fn().mockRejectedValue(new Error('fallback timeout'));

            const promise = streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn);

            // Advance through all retry delays: 1s, 2s, 4s (capped at 10s)
            await vi.advanceTimersByTimeAsync(1000); // attempt 0 -> 1
            await vi.advanceTimersByTimeAsync(2000); // attempt 1 -> 2
            await vi.advanceTimersByTimeAsync(4000); // attempt 2 -> 3

            await expect(promise).rejects.toThrow('fallback timeout');

            // Primary called once per attempt (3 times), fallback called once per attempt (3 times)
            expect(primaryFn).toHaveBeenCalledTimes(3);
            expect(fallbackFn).toHaveBeenCalledTimes(3);
        }, 10000);

        it('retries primary after fallback fails if retries remain', async () => {
            let primaryCallCount = 0;
            const primaryFn = vi.fn().mockImplementation(() => {
                primaryCallCount++;
                return Promise.reject(new Error('timeout'));
            });
            const fallbackFn = vi.fn()
                .mockRejectedValueOnce(new Error('fallback fail 1'))
                .mockResolvedValue('fallback success on 2nd try');

            const promise = streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn);

            await vi.advanceTimersByTimeAsync(1000); // First retry delay
            await vi.advanceTimersByTimeAsync(2000); // Second retry delay (fallback failed, retry primary)

            const result = await promise;

            expect(result).toBe('fallback success on 2nd try');
            expect(primaryCallCount).toBe(2); // Primary called twice (initial + 1 retry)
            expect(fallbackFn).toHaveBeenCalledTimes(2);
        }, 10000);

        it('uses separate state per track+url combination', async () => {
            const primaryFn1 = vi.fn().mockRejectedValue(new Error('timeout'));
            const fallbackFn1 = vi.fn().mockResolvedValue('track1 fallback');
            const primaryFn2 = vi.fn().mockResolvedValue('track2 success');

            const [result1, result2] = await Promise.all([
                streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn1, fallbackFn1),
                streamFallbackManager.tryWithFallback(2, 'http://example.com/track2.mp3', primaryFn2, vi.fn()),
            ]);

            await vi.advanceTimersByTimeAsync(1000);

            expect(result1).toBe('track1 fallback');
            expect(result2).toBe('track2 success');
            expect(primaryFn1).toHaveBeenCalledTimes(2); // Primary tried, then fallback
            expect(primaryFn2).toHaveBeenCalledTimes(1);
        });

        it('reset clears state for a track+url', async () => {
            const primaryFn = vi.fn()
                .mockRejectedValueOnce(new Error('timeout'))
                .mockResolvedValue('success');

            // First call - fails, increments attempt
            const promise1 = streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, vi.fn());
            await vi.advanceTimersByTimeAsync(1000);
            await promise1;

            expect(streamFallbackManager.getAttempts(1, 'http://example.com/track1.mp3')).toBe(0); // Reset on success

            // Reset and verify state is cleared
            streamFallbackManager.reset(1, 'http://example.com/track1.mp3');
            expect(streamFallbackManager.getAttempts(1, 'http://example.com/track1.mp3')).toBe(0);
        });
    });

    describe('isRetryableError', () => {
        it('identifies timeout errors as retryable', async () => {
            // Access private method via test - we test behavior through tryWithFallback
            const primaryFn = vi.fn().mockRejectedValue(new Error('ETIMEDOUT'));
            const fallbackFn = vi.fn().mockResolvedValue('ok');

            const promise = streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn);
            await vi.advanceTimersByTimeAsync(1000);
            await promise;

            expect(fallbackFn).toHaveBeenCalled();
        });

        it('identifies connection errors as retryable', async () => {
            const primaryFn = vi.fn().mockRejectedValue(new Error('ECONNREFUSED'));
            const fallbackFn = vi.fn().mockResolvedValue('ok');

            const promise = streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn);
            await vi.advanceTimersByTimeAsync(1000);
            await promise;

            expect(fallbackFn).toHaveBeenCalled();
        });

        it('identifies DNS errors as retryable', async () => {
            const primaryFn = vi.fn().mockRejectedValue(new Error('DNS lookup failed'));
            const fallbackFn = vi.fn().mockResolvedValue('ok');

            const promise = streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn);
            await vi.advanceTimersByTimeAsync(1000);
            await promise;

            expect(fallbackFn).toHaveBeenCalled();
        });

        it('identifies 404 as non-retryable', async () => {
            const primaryFn = vi.fn().mockRejectedValue(new Error('404 Not Found'));
            const fallbackFn = vi.fn();

            await expect(
                streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn)
            ).rejects.toThrow('404');

            expect(fallbackFn).not.toHaveBeenCalled();
        });

        it('identifies 403 as non-retryable', async () => {
            const primaryFn = vi.fn().mockRejectedValue(new Error('403 Forbidden'));
            const fallbackFn = vi.fn();

            await expect(
                streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn)
            ).rejects.toThrow('403');

            expect(fallbackFn).not.toHaveBeenCalled();
        });

        it('defaults to retryable for unknown errors', async () => {
            const primaryFn = vi.fn().mockRejectedValue(new Error('some unknown error'));
            const fallbackFn = vi.fn().mockResolvedValue('ok');

            const promise = streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn);
            await vi.advanceTimersByTimeAsync(1000);
            await promise;

            expect(fallbackFn).toHaveBeenCalled();
        });
    });

    describe('getDelay (exponential backoff)', () => {
        it('calculates correct delays: 1s, 2s, 4s, 8s... capped at 10s', async () => {
            // We can't directly test the private getDelay method, but we can verify
            // the timing behavior by checking when retries happen

            const primaryFn = vi.fn().mockRejectedValue(new Error('timeout'));
            const fallbackFn = vi.fn().mockRejectedValue(new Error('fallback timeout'));

            const promise = streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, fallbackFn);

            // First retry after 1s (baseDelay * 2^0 = 1000)
            await vi.advanceTimersByTimeAsync(1000);
            expect(fallbackFn).toHaveBeenCalledTimes(1);

            // Second retry after 2s (baseDelay * 2^1 = 2000)
            await vi.advanceTimersByTimeAsync(2000);
            expect(fallbackFn).toHaveBeenCalledTimes(2);

            // Third retry after 4s (baseDelay * 2^2 = 4000)
            await vi.advanceTimersByTimeAsync(4000);
            expect(fallbackFn).toHaveBeenCalledTimes(3);

            // Fourth would be after 8s, but maxRetries=3 so it stops at 3
        }, 10000);
    });

    describe('waits for backoff period if called too soon', () => {
        it('waits if called again before backoff period elapsed', async () => {
            const primaryFn = vi.fn()
                .mockRejectedValueOnce(new Error('timeout'))
                .mockResolvedValue('success');

            // First attempt fails
            const promise1 = streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, vi.fn());
            await vi.advanceTimersByTimeAsync(1000);
            await promise1;

            // Second call immediately - should wait for backoff
            const startTime = Date.now();
            const promise2 = streamFallbackManager.tryWithFallback(1, 'http://example.com/track1.mp3', primaryFn, vi.fn());

            // Only 100ms passed, should wait ~900ms more (1s total backoff)
            await vi.advanceTimersByTimeAsync(100);
            // Primary should have been called once (the initial call that succeeded)
            // The second call should be waiting for backoff
            expect(primaryFn).toHaveBeenCalledTimes(1); // Not called yet, waiting

            await vi.advanceTimersByTimeAsync(900);
            await promise2;

            expect(primaryFn).toHaveBeenCalledTimes(2);
        });
    });
});