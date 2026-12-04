import { describe, it, expect } from 'vitest';
import { globalProviders } from './providers';

describe('globalProviders alias deduplication', () => {
    it('deduplicates same-plugin alias IDs in getAll* while keeping direct ID lookup', () => {
        globalProviders.registerStreamProvider(
            { id: 'yt-alias-a', name: 'YT Alias Test', getStream: async () => null },
            'YT Plugin Test',
        );
        globalProviders.registerStreamProvider(
            { id: 'yt-alias-b', name: 'YT Alias Test', getStream: async () => null },
            'YT Plugin Test',
        );

        expect(globalProviders.getStreamProvider('yt-alias-a')).toBeDefined();
        expect(globalProviders.getStreamProvider('yt-alias-b')).toBeDefined();

        const streamMatches = globalProviders
            .getAllStreamProviders()
            .filter(p => p.name === 'YT Alias Test');
        expect(streamMatches).toHaveLength(1);

        globalProviders.registerMetadataProvider(
            { id: 'yt-meta-a', name: 'YT Meta Test', search: async () => ({}) },
            'YT Plugin Test',
        );
        globalProviders.registerMetadataProvider(
            { id: 'yt-meta-b', name: 'YT Meta Test', search: async () => ({}) },
            'YT Plugin Test',
        );

        expect(globalProviders.getMetadataProvider('yt-meta-a')).toBeDefined();
        expect(globalProviders.getMetadataProvider('yt-meta-b')).toBeDefined();

        const metaMatches = globalProviders
            .getAllMetadataProviders()
            .filter(p => p.name === 'YT Meta Test');
        expect(metaMatches).toHaveLength(1);

        // Cleanup
        globalProviders.unregisterStreamProvider('yt-alias-a', 'YT Plugin Test');
        globalProviders.unregisterStreamProvider('yt-alias-b', 'YT Plugin Test');
        globalProviders.unregisterMetadataProvider('yt-meta-a', 'YT Plugin Test');
        globalProviders.unregisterMetadataProvider('yt-meta-b', 'YT Plugin Test');
    });
});
