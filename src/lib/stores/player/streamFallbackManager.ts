// =============================================================================
// Unified Stream Fallback Manager with Exponential Backoff
// =============================================================================

interface StreamFallbackState {
    attempts: Map<string, number>;
    lastAttempt: Map<string, number>;
}

const FALLBACK_CONFIG = {
    maxRetries: 3,
    baseDelayMs: 1000,
    maxDelayMs: 10000,
    backoffMultiplier: 2,
    retryableErrors: [
        'timeout',
        'network',
        'connection refused',
        'dns',
        'timed out',
        'econnreset',
        'econnaborted',
        'etimedout',
    ],
    nonRetryableErrors: [
        '401',
        '403',
        '404',
        'unsupported',
        'codec',
        'format',
        'decoder',
    ],
};

class StreamFallbackManager {
    private state: StreamFallbackState = {
        attempts: new Map(),
        lastAttempt: new Map(),
    };

    private getKey(trackId: number, url: string): string {
        return `${trackId}:${url}`;
    }

    isRetryableError(error: string): boolean {
        const lower = error.toLowerCase();

        // Check non-retryable first
        for (const nr of FALLBACK_CONFIG.nonRetryableErrors) {
            if (lower.includes(nr)) return false;
        }

        // Check retryable
        for (const r of FALLBACK_CONFIG.retryableErrors) {
            if (lower.includes(r)) return true;
        }

        // Default: retry on unknown errors
        return true;
    }

    private getDelay(attempt: number): number {
        const delay = FALLBACK_CONFIG.baseDelayMs * Math.pow(FALLBACK_CONFIG.backoffMultiplier, attempt);
        return Math.min(delay, FALLBACK_CONFIG.maxDelayMs);
    }

    async tryWithFallback<T>(
        trackId: number,
        url: string,
        primaryFn: () => Promise<T>,
        fallbackFn: () => Promise<T>
    ): Promise<T> {
        const key = this.getKey(trackId, url);
        const attempt = this.state.attempts.get(key) || 0;
        const now = Date.now();

        // Check if enough time has passed since last attempt
        const lastAttempt = this.state.lastAttempt.get(key) || 0;
        const requiredDelay = this.getDelay(attempt);
        if (now - lastAttempt < requiredDelay) {
            // Not enough time passed, wait
            const waitTime = requiredDelay - (now - lastAttempt);
            await new Promise(resolve => setTimeout(resolve, waitTime));
        }

        this.state.lastAttempt.set(key, Date.now());

        // Try primary first
        try {
            const result = await primaryFn();
            // Success - reset counter
            this.state.attempts.delete(key);
            this.state.lastAttempt.delete(key);
            return result;
        } catch (primaryError) {
            const errMsg = primaryError instanceof Error ? primaryError.message : String(primaryError);

            // Check if we should retry at all
            if (attempt >= FALLBACK_CONFIG.maxRetries || !this.isRetryableError(errMsg)) {
                this.state.attempts.delete(key);
                this.state.lastAttempt.delete(key);
                throw primaryError;
            }

            // Increment attempt counter
            this.state.attempts.set(key, attempt + 1);

            const delay = this.getDelay(attempt);
            console.log(`[StreamFallback] Attempt ${attempt + 1} failed for track ${trackId}, retrying in ${delay}ms: ${errMsg}`);

            // Wait for backoff
            await new Promise(resolve => setTimeout(resolve, delay));

            // Retry primary
            try {
                const result = await primaryFn();
                // Success - reset counter
                this.state.attempts.delete(key);
                this.state.lastAttempt.delete(key);
                return result;
            } catch (primaryError2) {
                const errMsg2 = primaryError2 instanceof Error ? primaryError2.message : String(primaryError2);

                // Check if we should try fallback or continue retrying
                if (attempt + 1 >= FALLBACK_CONFIG.maxRetries || !this.isRetryableError(errMsg2)) {
                    this.state.attempts.delete(key);
                    this.state.lastAttempt.delete(key);
                    throw primaryError2;
                }

                // Try fallback once
                try {
                    const result = await fallbackFn();
                    // Fallback succeeded - reset counter
                    this.state.attempts.delete(key);
                    this.state.lastAttempt.delete(key);
                    return result;
                } catch (fallbackError) {
                    // Both failed - recurse for next attempt
                    return this.tryWithFallback(trackId, url, primaryFn, fallbackFn);
                }
            }
        }
    }

    reset(trackId: number, url: string): void {
        const key = this.getKey(trackId, url);
        this.state.attempts.delete(key);
        this.state.lastAttempt.delete(key);
    }

    getAttempts(trackId: number, url: string): number {
        return this.state.attempts.get(this.getKey(trackId, url)) || 0;
    }
}

export const streamFallbackManager = new StreamFallbackManager();