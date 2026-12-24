import { describe, it, expect, beforeEach } from 'vitest';
import { storageGet, storageSet, storageRemove, storageGetJSON, storageSetJSON } from './storage';

describe('storage utils', () => {
    beforeEach(() => {
        const store = new Map<string, string>();
        (globalThis as any).window = {
            localStorage: {
                getItem: (k: string) => (store.has(k) ? store.get(k)! : null),
                setItem: (k: string, v: string) => { store.set(k, v); },
                removeItem: (k: string) => { store.delete(k); },
            },
        };
    });

    it('gets, sets, and removes string keys safely', () => {
        expect(storageGet('missing')).toBeNull();
        expect(storageSet('k', 'v')).toBe(true);
        expect(storageGet('k')).toBe('v');
        expect(storageRemove('k')).toBe(true);
        expect(storageGet('k')).toBeNull();
    });

    it('handles JSON roundtrip and corrupt payloads with fallback', () => {
        expect(storageSetJSON('obj', { a: 1, b: 'two' })).toBe(true);
        expect(storageGetJSON('obj', { a: 0, b: '' })).toEqual({ a: 1, b: 'two' });
        storageSet('bad', '{not-json');
        expect(storageGetJSON('bad', ['fallback'])).toEqual(['fallback']);
    });

    it('fails gracefully when localStorage throws', () => {
        (globalThis as any).window = {
            localStorage: {
                getItem: () => { throw new Error('SecurityError'); },
                setItem: () => { throw new Error('QuotaExceededError'); },
                removeItem: () => { throw new Error('SecurityError'); },
            },
        };
        expect(storageGet('x')).toBeNull();
        expect(storageSet('x', 'y')).toBe(false);
        expect(storageRemove('x')).toBe(false);
    });
});
