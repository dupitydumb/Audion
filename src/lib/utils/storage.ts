/**
 * Safe localStorage wrapper that handles SSR/Node environments, private browsing,
 * SecurityError, and QuotaExceededError without crashing callers.
 */

function hasLocalStorage(): boolean {
    try {
        return typeof window !== 'undefined' && typeof window.localStorage !== 'undefined';
    } catch {
        return false;
    }
}

export function storageGet(key: string): string | null {
    if (!hasLocalStorage()) return null;
    try {
        return window.localStorage.getItem(key);
    } catch {
        return null;
    }
}

export function storageSet(key: string, value: string): boolean {
    if (!hasLocalStorage()) return false;
    try {
        window.localStorage.setItem(key, value);
        return true;
    } catch {
        return false;
    }
}

export function storageRemove(key: string): boolean {
    if (!hasLocalStorage()) return false;
    try {
        window.localStorage.removeItem(key);
        return true;
    } catch {
        return false;
    }
}

export function storageGetJSON<T>(key: string, fallback: T): T {
    const raw = storageGet(key);
    if (raw === null) return fallback;
    try {
        return JSON.parse(raw) as T;
    } catch {
        return fallback;
    }
}

export function storageSetJSON(key: string, value: unknown): boolean {
    try {
        return storageSet(key, JSON.stringify(value));
    } catch {
        return false;
    }
}
