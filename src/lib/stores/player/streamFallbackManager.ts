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
    UNKNOWN = 'UNKNOWN',
}

const FALLBACK_CONFIG = {
    maxRetries: 3,
    baseDelayMs: 1000,
    maxDelayMs: 10000,
    backoffMultiplier: 2,
};

function classifyError(error: string): ErrorCode {
    const lower = error.toLowerCase();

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
        // Never retry on auth/forbidden/not found/unsupported
        case ErrorCode.UNAUTHORIZED:
        case ErrorCode.FORBIDDEN:
        case ErrorCode.NOT_FOUND:
        case ErrorCode.UNSUPPORTED:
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

        for (let providerIndex = 0; providerIndex < providers.length; providerIndex++) {
            const primaryFn = providers[providerIndex];
            const key = `${trackId}:${url}:provider${providerIndex}`;

            for (let attempt = 0; attempt <= maxRetries; attempt++) {
                const attemptCount = this.state.attempts.get(key) || 0;

                // Backoff logic
                const lastAttempt = this.state.lastAttempt.get(key) || 0;
                const requiredDelay = getDelay(attemptCount);
                if (Date.now() - lastAttempt < requiredDelay) {
                    await new Promise(r => setTimeout(r, requiredDelay - (Date.now() - lastAttempt)));
                }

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

                    if (attemptCount >= maxRetries || !this.isRetryableError(errMsg)) {
                        this.state.attempts.delete(key);
                        this.state.lastAttempt.delete(key);
                        cascadeOptions?.onProviderExhausted?.(providerIndex, error);
                        break; // Move to next provider
                    }

                    this.state.attempts.set(key, attemptCount + 1);
                    await new Promise(r => setTimeout(r, getDelay(attemptCount)));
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