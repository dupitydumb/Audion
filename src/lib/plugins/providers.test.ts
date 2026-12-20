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

describe('globalProviders.getRelatedTracks', () => {
    it('prefers seed provider, filters seed track, deduplicates, and falls back to other providers', async () => {
        const seedCalls: string[] = [];
        const fallbackCalls: string[] = [];

        globalProviders.registerMetadataProvider(
            {
                id: 'rel-primary',
                name: 'Related Primary',
                search: async () => ({}),
                getRelatedTracks: async (id) => {
                    seedCalls.push(id);
                    return [
                        { id: 'seed-1', external_id: 'seed-1', title: 'Seed Song', artist: 'Seed Artist', source_type: 'rel-primary' },
                        { id: 'r1', external_id: 'r1', title: 'Similar One', artist: 'Artist A', source_type: 'rel-primary' },
                        { id: 'r1-dup', external_id: 'r1', title: 'Similar One', artist: 'Artist A', source_type: 'rel-primary' },
                        { id: 'r2', external_id: 'r2', title: 'Similar Two', artist: 'Artist B', source_type: 'rel-primary' },
                    ];
                },
            },
            'Rel Primary Plugin',
        );

        globalProviders.registerMetadataProvider(
            {
                id: 'rel-fallback',
                name: 'Related Fallback',
                search: async () => ({}),
                getRelatedTracks: async (id) => {
                    fallbackCalls.push(id);
                    return [
                        { id: 'fb-seed', external_id: 'fb-seed', title: 'Other Track', artist: 'Other Artist', source_type: 'rel-fallback' },
                        { id: 'fb-1', external_id: 'fb-1', title: 'Fallback Rec', artist: 'Artist C', source_type: 'rel-fallback' },
                    ];
                },
            },
            'Rel Fallback Plugin',
        );

        try {
            const direct = await globalProviders.getRelatedTracks({
                id: 'seed-1',
                external_id: 'seed-1',
                title: 'Seed Song',
                artist: 'Seed Artist',
                source_type: 'rel-primary',
            });
            expect(seedCalls).toEqual(['seed-1']);
            expect(fallbackCalls).toEqual([]);
            expect(direct.map(t => t.external_id)).toEqual(['r1', 'r2']);

            // Non-primary track without a supporting provider falls back to rel-primary/rel-fallback
            const fb = await globalProviders.getRelatedTracks({
                id: 'mb-123',
                external_id: 'mb-123',
                title: 'Other Track',
                artist: 'Other Artist',
                source_type: 'musicbrainz',
            });
            expect(fb.length).toBeGreaterThan(0);
            expect(fb.every(t => t.title !== 'Other Track')).toBe(true);
        } finally {
            globalProviders.unregisterMetadataProvider('rel-primary', 'Rel Primary Plugin');
            globalProviders.unregisterMetadataProvider('rel-fallback', 'Rel Fallback Plugin');
        }
    });
});
