import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import { globalProviders, type StreamProvider } from './providers';

describe('getCascadeProviders', () => {
    beforeEach(() => {
        // Clear telemetry before each test
        globalProviders.clearTelemetry();
        
        // Register test providers
        globalProviders.registerStreamProvider(
            { id: 'cascade-test-1', name: 'Cascade Test Provider', getStream: async () => null },
            'Cascade Test Plugin'
        );
        globalProviders.registerStreamProvider(
            { id: 'cascade-test-2', name: 'Cascade Test Provider', getStream: async () => null },
            'Cascade Test Plugin'
        );
        globalProviders.registerStreamProvider(
            { id: 'cascade-test-3', name: 'Cascade Test Provider 3', getStream: async () => null },
            'Another Plugin'
        );
    });

    afterEach(() => {
        // Cleanup
        globalProviders.unregisterStreamProvider('cascade-test-1', 'Cascade Test Plugin');
        globalProviders.unregisterStreamProvider('cascade-test-2', 'Cascade Test Plugin');
        globalProviders.unregisterStreamProvider('cascade-test-3', 'Another Plugin');
    });

    it('returns deduplicated providers without telemetry', () => {
        const cascade = globalProviders.getCascadeProviders<StreamProvider>('stream');
        
        // Should return 2 providers: cascade-test-1 (deduped with cascade-test-2) and cascade-test-3
        expect(cascade.length).toBe(2);
        expect(cascade.some(p => p.id === 'cascade-test-1')).toBe(true);
        expect(cascade.some(p => p.id === 'cascade-test-3')).toBe(true);
    });

    it('returns empty when skipIdle=true and no telemetry', () => {
        const cascade = globalProviders.getCascadeProviders<StreamProvider>('stream', { skipIdle: true });
        
        // All providers are idle (no telemetry), so should be skipped
        expect(cascade.length).toBe(0);
    });

    it('filters by error rate', () => {
        // Record telemetry: cascade-test-1 has 100% success, cascade-test-2 has 100% error
        globalProviders.recordTelemetry('cascade-test-1', 100, true);
        globalProviders.recordTelemetry('cascade-test-1', 100, true);
        globalProviders.recordTelemetry('cascade-test-2', 100, false);
        globalProviders.recordTelemetry('cascade-test-2', 100, false);
        globalProviders.recordTelemetry('cascade-test-3', 100, true);
        globalProviders.recordTelemetry('cascade-test-3', 100, false); // 50% error rate

        // With maxErrorRate 0.4, cascade-test-2 (100% error) and cascade-test-3 (50% error) should be excluded
        const cascade = globalProviders.getCascadeProviders<StreamProvider>('stream', { maxErrorRate: 0.4 });
        
        expect(cascade.length).toBe(1);
        expect(cascade[0].id).toBe('cascade-test-1');
    });

    it('filters offline providers', () => {
        // Record enough errors to make cascade-test-1 offline
        globalProviders.recordTelemetry('cascade-test-1', 100, false);
        globalProviders.recordTelemetry('cascade-test-1', 100, false);
        globalProviders.recordTelemetry('cascade-test-1', 100, false);
        globalProviders.recordTelemetry('cascade-test-1', 100, false);
        globalProviders.recordTelemetry('cascade-test-1', 100, false);

        const cascade = globalProviders.getCascadeProviders<StreamProvider>('stream', { skipOffline: true });
        
        // cascade-test-1 should be offline and skipped
        expect(cascade.some(p => p.id === 'cascade-test-1')).toBe(false);
        expect(cascade.some(p => p.id === 'cascade-test-3')).toBe(true);
    });

    it('filters degraded providers', () => {
        // Record telemetry to make cascade-test-1 degraded (error rate > 0.4)
        globalProviders.recordTelemetry('cascade-test-1', 100, true);
        globalProviders.recordTelemetry('cascade-test-1', 100, false);
        globalProviders.recordTelemetry('cascade-test-1', 100, false);
        globalProviders.recordTelemetry('cascade-test-1', 100, false);
        globalProviders.recordTelemetry('cascade-test-1', 100, false);
        // 20% success, 80% error = degraded

        const cascade = globalProviders.getCascadeProviders<StreamProvider>('stream', { skipDegraded: true });
        
        // cascade-test-1 should be degraded and skipped
        expect(cascade.some(p => p.id === 'cascade-test-1')).toBe(false);
        expect(cascade.some(p => p.id === 'cascade-test-3')).toBe(true);
    });

    it('respects minSuccessCount', () => {
        // Only 1 success for cascade-test-1
        globalProviders.recordTelemetry('cascade-test-1', 100, true);
        globalProviders.recordTelemetry('cascade-test-1', 100, false);
        // 50% error, 1 success

        // Require at least 2 successes
        const cascade = globalProviders.getCascadeProviders<StreamProvider>('stream', { minSuccessCount: 2 });
        
        // cascade-test-1 has only 1 success, should be excluded
        expect(cascade.some(p => p.id === 'cascade-test-1')).toBe(false);
        // cascade-test-3 has 0 successes, should be excluded
        expect(cascade.some(p => p.id === 'cascade-test-3')).toBe(false);
    });

    it('respects provider-specific cascade config', () => {
        // Add provider-specific cascade config to cascade-test-1
        const config = (globalProviders as any).config;
        if (config && config.stream && config.stream['cascade-test-1']) {
            config.stream['cascade-test-1'].cascade = { skipIdle: true };
        }

        // Global config has skipIdle: false, but cascade-test-1 has skipIdle: true
        // cascade-test-1 should be excluded (idle), cascade-test-3 should be included
        const cascade = globalProviders.getCascadeProviders<StreamProvider>('stream');
        
        expect(cascade.some(p => p.id === 'cascade-test-1')).toBe(false);
        expect(cascade.some(p => p.id === 'cascade-test-3')).toBe(true);
    });

    it('sorts by priority', () => {
        globalProviders.setProviderPriority('stream', 'cascade-test-1', 10);
        globalProviders.setProviderPriority('stream', 'cascade-test-3', 1);

        const cascade = globalProviders.getCascadeProviders<StreamProvider>('stream');
        
        // Should be sorted by priority: cascade-test-3 (1) first
        // cascade-test-1 and cascade-test-2 are deduplicated (same name/owner), so only one remains with priority 10
        expect(cascade[0].id).toBe('cascade-test-3');
        expect(cascade.length).toBe(2);
    });
});