import { describe, it, expect, vi, beforeEach } from 'vitest';
import type { Track } from '$lib/api/tauri';

const registerHeadersMock = vi.fn().mockResolvedValue(undefined);

vi.mock('$lib/services/native-audio', () => ({
    nativeAudioRegisterStreamHeaders: (...args: unknown[]) => registerHeadersMock(...args),
}));

vi.mock('$lib/stores/plugin-store', () => ({
    pluginStore: { getRuntime: () => null },
}));

vi.mock('$lib/plugins/providers', () => ({
    globalProviders: {
        resolveStream: vi.fn().mockResolvedValue(null),
        getStreamProvider: vi.fn().mockReturnValue(undefined),
        getAllStreamProviders: vi.fn().mockReturnValue([]),
        resolveTrackStream: vi.fn().mockResolvedValue(null),
    },
}));

import { resolvePlayableStream, extractCustomSchemeIdentity } from './stream-resolver';

function makeTrack(overrides: Partial<Track> = {}): Track {
    return {
        id: 1,
        path: 'youtube://abc123',
        title: 'Test Song',
        artist: 'Test Artist',
        album: 'Test Album',
        track_number: 1,
        disc_number: 1,
        duration: 210,
        album_id: 1,
        format: 'aac',
        bitrate: 128,
        source_type: 'youtube',
        external_id: 'abc123',
        cover_url: null,
        ...overrides,
    };
}

function makeProviders(overrides: Partial<{
    resolveStream: ReturnType<typeof vi.fn>;
    getStreamProvider: ReturnType<typeof vi.fn>;
    getAllStreamProviders: ReturnType<typeof vi.fn>;
    resolveTrackStream: ReturnType<typeof vi.fn>;
}> = {}) {
    return {
        resolveStream: overrides.resolveStream ?? vi.fn().mockResolvedValue(null),
        getStreamProvider: overrides.getStreamProvider ?? vi.fn().mockReturnValue(undefined),
        getAllStreamProviders: overrides.getAllStreamProviders ?? vi.fn().mockReturnValue([]),
        resolveTrackStream: overrides.resolveTrackStream ?? vi.fn().mockResolvedValue(null),
    };
}

describe('stream-resolver', () => {
    beforeEach(() => {
        registerHeadersMock.mockClear();
    });

    it('extracts custom scheme identity and falls back to track metadata', () => {
        expect(extractCustomSchemeIdentity('youtube://vid99')).toEqual({
            sourceType: 'youtube',
            externalId: 'vid99',
        });
        expect(extractCustomSchemeIdentity('https://cdn.example.com/a.mp3', makeTrack())).toEqual({
            sourceType: 'youtube',
            externalId: 'abc123',
        });
    });

    it('follows cascade priority: runtime.resolveStreamInfo -> resolveStreamUrl -> providers.resolveStream -> resolveTrackStream', async () => {
        const track = makeTrack();
        const resolveStreamInfo = vi.fn().mockResolvedValue({
            url: 'https://cdn.example.com/stream.m4a',
            headers: { Referer: 'https://example.com' },
            format: 'aac',
        });
        const providers = makeProviders({
            resolveStream: vi.fn().mockResolvedValue('https://provider.example.com/fallback.m4a'),
        });

        const res1 = await resolvePlayableStream(track, {
            preferHttp: true,
            runtime: { resolveStreamInfo },
            providers: providers as any,
        });
        expect(res1?.source).toBe('runtime-info');
        expect(res1?.url).toBe('https://cdn.example.com/stream.m4a');
        expect(registerHeadersMock).toHaveBeenCalledWith(
            'https://cdn.example.com/stream.m4a',
            { Referer: 'https://example.com' },
        );
        expect(providers.resolveStream).not.toHaveBeenCalled();

        // When runtime only has resolveStreamUrl
        const resolveStreamUrl = vi.fn().mockResolvedValue('https://cdn.example.com/url-only.m4a');
        const res2 = await resolvePlayableStream(track, {
            preferHttp: true,
            runtime: { resolveStreamUrl },
            providers: providers as any,
        });
        expect(res2?.source).toBe('runtime-url');
        expect(res2?.url).toBe('https://cdn.example.com/url-only.m4a');

        // When runtime returns null, falls through to providers.resolveStream
        const res3 = await resolvePlayableStream(track, {
            preferHttp: true,
            runtime: { resolveStreamInfo: vi.fn().mockResolvedValue(null) },
            providers: providers as any,
        });
        expect(res3?.source).toBe('provider-stream');
        expect(res3?.url).toBe('https://provider.example.com/fallback.m4a');

        // When direct provider also returns null, falls through to query handoff
        const providersQuery = makeProviders({
            getAllStreamProviders: vi.fn().mockReturnValue([{}]),
            resolveTrackStream: vi.fn().mockResolvedValue({
                url: 'https://handoff.example.com/full.flac',
                isFullStream: true,
            }),
        });
        const res4 = await resolvePlayableStream(track, {
            preferHttp: true,
            runtime: null,
            providers: providersQuery as any,
        });
        expect(res4?.source).toBe('query-handoff');
        expect(res4?.url).toBe('https://handoff.example.com/full.flac');
    });

    it('passes forceRefresh and bypassCache when bypassCache is enabled', async () => {
        const track = makeTrack();
        const resolveStreamInfo = vi.fn().mockResolvedValue({
            url: 'https://cdn.example.com/fresh.m4a',
        });

        const res = await resolvePlayableStream(track, {
            preferHttp: true,
            bypassCache: true,
            failedUrl: 'https://rr1---sn.googlevideo.com/videoplayback?c=ANDROID',
            runtime: { resolveStreamInfo },
            providers: makeProviders() as any,
        });

        expect(res?.url).toBe('https://cdn.example.com/fresh.m4a');
        expect(resolveStreamInfo).toHaveBeenCalledWith(
            'youtube',
            'abc123',
            expect.objectContaining({
                preferHttp: true,
                forceRefresh: true,
                bypassCache: true,
                excludeClient: 'ANDROID',
            }),
        );
    });

    it('returns null cleanly when AbortSignal aborts before or during resolution', async () => {
        const track = makeTrack();

        // Already aborted before call
        const preAborted = new AbortController();
        preAborted.abort();
        const resolveStreamInfo = vi.fn();
        const res1 = await resolvePlayableStream(track, {
            preferHttp: true,
            signal: preAborted.signal,
            runtime: { resolveStreamInfo },
            providers: makeProviders() as any,
        });
        expect(res1).toBeNull();
        expect(resolveStreamInfo).not.toHaveBeenCalled();

        // Aborted mid-flight
        const midAbort = new AbortController();
        const slowResolve = vi.fn(
            () =>
                new Promise<null>((resolve) => {
                    setTimeout(() => resolve(null), 5000);
                }),
        );
        const pending = resolvePlayableStream(track, {
            preferHttp: true,
            signal: midAbort.signal,
            runtime: { resolveStreamInfo: slowResolve },
            providers: makeProviders() as any,
        });
        midAbort.abort();
        expect(await pending).toBeNull();
    });
});
