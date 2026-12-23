// =============================================================================
// Unified Stream Fallback Manager with Exponential Backoff
// =============================================================================

interface StreamFallbackState {
    attempts: Map<string, number>;
    lastAttempt: Map<string, number>;
}

interface ProviderCascadeOptions {
    maxRetriesPerProvider?: number;
    baseDelayMs?: number;
    maxDelayMs?: number;
    backoffMultiplier?: number;
    signal?: AbortSignal;
    onProviderAttempt?: (providerIndex: number, attempt: number, error?: Error) => void;
    onProviderExhausted?: (providerIndex: number, error: Error | null) => void;
    onCascadeStep?: (fromProvider: number, toProvider: number | null) => void;
}

// Typed error classification for better retry decisions
enum ErrorCode {
    NETWORK = 'NETWORK',
    TIMEOUT = 'TIMEOUT',
    CONNECTION_REFUSED = 'CONNECTION_REFUSED',
    DNS = 'DNS',
    SERVER_ERROR = 'SERVER_ERROR',      // 5xx
    UNAUTHORIZED = 'UNAUTHORIZED',      // 401
    FORBIDDEN = 'FORBIDDEN',            // 403
    NOT_FOUND = 'NOT_FOUND',            // 404
    UNSUPPORTED = 'UNSUPPORTED',        // codec/format/decoder
    RATE_LIMITED = 'RATE_LIMITED',      // 429
    ABORTED = 'ABORTED',                // session superseded / user skip
    UNKNOWN = 'UNKNOWN',
}

function makeAbortError(message = 'Session aborted'): Error {
    const err = new Error(message);
    err.name = 'AbortError';
    return err;
}

function sleepAbortable(ms: number, signal?: AbortSignal): Promise<void> {
    if (signal?.aborted) {
        return Promise.reject(makeAbortError('Session aborted'));
    }
    if (ms <= 0) return Promise.resolve();
    return new Promise((resolve, reject) => {
        const onAbort = () => {
            clearTimeout(timer);
            reject(makeAbortError('Session aborted'));
        };
        const timer = setTimeout(() => {
            signal?.removeEventListener('abort', onAbort);
            resolve();
        }, ms);
        signal?.addEventListener('abort', onAbort, { once: true });
    });
}

const FALLBACK_CONFIG = {
    maxRetries: 3,
    baseDelayMs: 1000,
    maxDelayMs: 10000,
    backoffMultiplier: 2,
};

function classifyError(error: string): ErrorCode {
    const lower = error.toLowerCase();

    // Abort / superseded session errors must never be retried (FE-01)
    if (
        lower.includes('session aborted') ||
        lower.includes('aborterror') ||
        lower.includes('superseded') ||
        lower.includes('configurenativeplaybackafterstart returned false')
    ) {
        return ErrorCode.ABORTED;
    }

    // HTTP status codes
    if (/\b5\d\d\b/.test(lower)) return ErrorCode.SERVER_ERROR;
    if (/\b401\b/.test(lower)) return ErrorCode.UNAUTHORIZED;
    if (/\b403\b/.test(lower)) return ErrorCode.FORBIDDEN;
    if (/\b404\b/.test(lower)) return ErrorCode.NOT_FOUND;
    if (/\b429\b/.test(lower)) return ErrorCode.RATE_LIMITED;

    // Network/connection errors
    if (lower.includes('network') ||
        lower.includes('connection refused') ||
        lower.includes('econnrefused') ||
        lower.includes('econnreset') ||
        lower.includes('econnaborted')) {
        return ErrorCode.CONNECTION_REFUSED;
    }

    // Timeout errors
    if (lower.includes('timeout') ||
        lower.includes('timed out') ||
        lower.includes('etimedout')) {
        return ErrorCode.TIMEOUT;
    }

    // DNS errors
    if (lower.includes('dns') ||
        lower.includes('enotfound') ||
        lower.includes('eai_again')) {
        return ErrorCode.DNS;
    }

    // Unsupported format/codec
    if (lower.includes('unsupported') ||
        lower.includes('codec') ||
        lower.includes('format') ||
        lower.includes('decoder') ||
        lower.includes('media source') ||
        lower.includes('mime') ||
        lower.includes('demux')) {
        return ErrorCode.UNSUPPORTED;
    }

    return ErrorCode.UNKNOWN;
}

function isRetryableErrorCode(code: ErrorCode): boolean {
    // Always retry on network/timeout/DNS issues
    switch (code) {
        case ErrorCode.NETWORK:
        case ErrorCode.TIMEOUT:
        case ErrorCode.CONNECTION_REFUSED:
        case ErrorCode.DNS:
        case ErrorCode.SERVER_ERROR:
        case ErrorCode.RATE_LIMITED:
            return true;
        // Never retry on auth/forbidden/not found/unsupported/aborted
        case ErrorCode.UNAUTHORIZED:
        case ErrorCode.FORBIDDEN:
        case ErrorCode.NOT_FOUND:
        case ErrorCode.UNSUPPORTED:
        case ErrorCode.ABORTED:
            return false;
        // Default: retry on unknown errors (conservative)
        default:
            return true;
    }
}

class StreamFallbackManager {
    private state: StreamFallbackState = {
        attempts: new Map(),
        lastAttempt: new Map(),
    };

    private getKey(trackId: number, url: string): string {
        return `${trackId}:${url}`;
    }

    isRetryableError(error: string): boolean {
        const code = classifyError(error);
        return isRetryableErrorCode(code);
    }

    private getDelay(attempt: number): number {
        const delay = FALLBACK_CONFIG.baseDelayMs * Math.pow(FALLBACK_CONFIG.backoffMultiplier, attempt);
        return Math.min(delay, FALLBACK_CONFIG.maxDelayMs);
    }

    async tryWithFallback<T>(
        trackId: number,
        url: string,
        primaryFn: () => Promise<T>,
        fallbackFn: () => Promise<T>,
        signal?: AbortSignal
    ): Promise<T> {
        const key = this.getKey(trackId, url);
        let attempt = this.state.attempts.get(key) || 0;

        // Enforce backoff if re-entered externally before cooldown elapsed
        const prevLastAttempt = this.state.lastAttempt.get(key) || 0;
        if (prevLastAttempt > 0) {
            const requiredDelay = this.getDelay(attempt);
            const elapsed = Date.now() - prevLastAttempt;
            if (elapsed < requiredDelay) {
                await sleepAbortable(requiredDelay - elapsed, signal);
            }
        }

        let lastError: unknown;

        while (true) {
            if (signal?.aborted) {
                this.state.attempts.delete(key);
                this.state.lastAttempt.delete(key);
                throw makeAbortError('Session aborted');
            }

            this.state.lastAttempt.set(key, Date.now());

            // 1. Initial primary attempt (only on first iteration; subsequent iterations retry after backoff)
            if (attempt === 0) {
                try {
                    const result = await primaryFn();
                    this.state.attempts.delete(key);
                    this.state.lastAttempt.delete(key);
                    return result;
                } catch (primaryError) {
                    lastError = primaryError;
                    const errMsg = primaryError instanceof Error ? primaryError.message : String(primaryError);
                    if (signal?.aborted || !this.isRetryableError(errMsg)) {
                        this.state.attempts.delete(key);
                        this.state.lastAttempt.delete(key);
                        throw primaryError;
                    }
                }
            }

            if (attempt >= FALLBACK_CONFIG.maxRetries) {
                this.state.attempts.delete(key);
                this.state.lastAttempt.delete(key);
                throw lastError;
            }

            const delay = this.getDelay(attempt);
            attempt += 1;
            this.state.attempts.set(key, attempt);
            const lastMsg = lastError instanceof Error ? lastError.message : String(lastError);
            console.log(`[StreamFallback] Attempt ${attempt} failed for track ${trackId}, retrying in ${delay}ms: ${lastMsg}`);

            await sleepAbortable(delay, signal);
            if (signal?.aborted) {
                this.state.attempts.delete(key);
                this.state.lastAttempt.delete(key);
                throw makeAbortError('Session aborted');
            }

            this.state.lastAttempt.set(key, Date.now());

            // 2. Retry primary after single backoff sleep
            try {
                const result = await primaryFn();
                this.state.attempts.delete(key);
                this.state.lastAttempt.delete(key);
                return result;
            } catch (primaryError2) {
                lastError = primaryError2;
                const errMsg2 = primaryError2 instanceof Error ? primaryError2.message : String(primaryError2);
                if (signal?.aborted || !this.isRetryableError(errMsg2)) {
                    this.state.attempts.delete(key);
                    this.state.lastAttempt.delete(key);
                    throw primaryError2;
                }
            }

            // 3. Try fallback once for this attempt
            try {
                const result = await fallbackFn();
                this.state.attempts.delete(key);
                this.state.lastAttempt.delete(key);
                return result;
            } catch (fallbackError) {
                lastError = fallbackError;
                const fbMsg = fallbackError instanceof Error ? fallbackError.message : String(fallbackError);
                if (signal?.aborted || attempt >= FALLBACK_CONFIG.maxRetries || !this.isRetryableError(fbMsg)) {
                    this.state.attempts.delete(key);
                    this.state.lastAttempt.delete(key);
                    throw fallbackError;
                }
                // Next loop iteration sleeps once for the next backoff tier (no double-sleep)
            }
        }
    }

    async tryWithProviderCascade<T>(
        trackId: number,
        url: string,
        providers: Array<() => Promise<T>>,
        cascadeOptions?: ProviderCascadeOptions
    ): Promise<T> {
        const maxRetries = cascadeOptions?.maxRetriesPerProvider ?? FALLBACK_CONFIG.maxRetries;
        const baseDelayMs = cascadeOptions?.baseDelayMs ?? FALLBACK_CONFIG.baseDelayMs;
        const maxDelayMs = cascadeOptions?.maxDelayMs ?? FALLBACK_CONFIG.maxDelayMs;
        const backoffMultiplier = cascadeOptions?.backoffMultiplier ?? FALLBACK_CONFIG.backoffMultiplier;

        const getDelay = (attempt: number): number => {
            const delay = baseDelayMs * Math.pow(backoffMultiplier, attempt);
            return Math.min(delay, maxDelayMs);
        };

        const signal = cascadeOptions?.signal;
        for (let providerIndex = 0; providerIndex < providers.length; providerIndex++) {
            if (signal?.aborted) throw makeAbortError('Session aborted');
            const primaryFn = providers[providerIndex];
            const key = `${trackId}:${url}:provider${providerIndex}`;

            for (let attempt = 0; attempt <= maxRetries; attempt++) {
                if (signal?.aborted) throw makeAbortError('Session aborted');
                const attemptCount = this.state.attempts.get(key) || 0;

                this.state.lastAttempt.set(key, Date.now());

                cascadeOptions?.onProviderAttempt?.(providerIndex, attempt);

                try {
                    const result = await primaryFn();
                    this.state.attempts.delete(key);
                    this.state.lastAttempt.delete(key);
                    cascadeOptions?.onCascadeStep?.(providerIndex, null);
                    return result;
                } catch (err) {
                    const errMsg = err instanceof Error ? err.message : String(err);
                    const error = err instanceof Error ? err : new Error(String(err));

                    if (signal?.aborted) {
                        this.state.attempts.delete(key);
                        this.state.lastAttempt.delete(key);
                        throw error;
                    }

                    if (attemptCount >= maxRetries || !this.isRetryableError(errMsg)) {
                        this.state.attempts.delete(key);
                        this.state.lastAttempt.delete(key);
                        cascadeOptions?.onProviderExhausted?.(providerIndex, error);
                        break; // Move to next provider
                    }

                    this.state.attempts.set(key, attemptCount + 1);
                    await sleepAbortable(getDelay(attemptCount), signal);
                }
            }

            // Provider exhausted, cascade to next
            cascadeOptions?.onCascadeStep?.(providerIndex, providerIndex + 1 < providers.length ? providerIndex + 1 : null);
        }

        throw new Error('All providers exhausted in cascade');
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