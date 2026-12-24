import { describe, it, expect, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));
vi.mock('$lib/api/tauri', () => ({ isTauri: () => false }));
vi.mock('$lib/stores/player', async () => {
    const { writable } = await import('svelte/store');
    return {
        activeBackend: writable('none'),
        currentTrack: writable(null),
        volume: writable(1),
    };
});
vi.mock('$lib/stores/equalizer', async () => {
    const { writable } = await import('svelte/store');
    return { equalizer: writable({ enabled: false, bands: [], preampDb: 0 }) };
});
vi.mock('$lib/stores/settings', async () => {
    const { writable } = await import('svelte/store');
    return { appSettings: writable({ replayGainEnabled: false, crossfadeSeconds: 0 }) };
});

import { enrichNativeChainWithTrack, type AudionChain } from './audioChain';

describe('enrichNativeChainWithTrack', () => {
    const baseNativeChain: AudionChain = {
        active: true,
        backend: 'native',
        verdict: 'processed',
        bit_perfect: false,
        reasons: ['Lossy source (AAC)'],
        stages: [
            {
                id: 'source',
                title: 'Source',
                subtitle: 'AAC • 44.1 kHz • Unknown • 2 ch',
                status: 'modified',
                details: [
                    { label: 'Codec', value: 'AAC' },
                    { label: 'Quality', value: 'Lossy' },
                    { label: 'Sample Rate', value: '44.1 kHz (44,100 Hz)' },
                    { label: 'Bit Depth', value: 'Unknown' },
                    { label: 'Channels', value: '2 ch' },
                ],
            },
        ],
    };

    it('adds track bitrate to the native source stage subtitle and details', () => {
        const enriched = enrichNativeChainWithTrack(baseNativeChain, {
            id: 1,
            path: 'youtube-music://abc',
            title: 'Song',
            artist: 'Artist',
            format: 'AAC',
            bitrate: 129,
        } as any);

        const sourceStage = enriched.stages[0];
        expect(sourceStage.subtitle).toBe('AAC • 44.1 kHz • 129 kbps • 2 ch');
        expect(sourceStage.details).toContainEqual({ label: 'Bitrate', value: '129 kbps' });
    });

    it('normalizes legacy bps bitrates to kbps without losing lossless bit depth', () => {
        const losslessChain: AudionChain = {
            ...baseNativeChain,
            stages: [
                {
                    ...baseNativeChain.stages[0],
                    subtitle: 'FLAC • 44.1 kHz • 16-bit • 2 ch',
                    details: [
                        { label: 'Codec', value: 'FLAC' },
                        { label: 'Quality', value: 'Lossless' },
                        { label: 'Sample Rate', value: '44.1 kHz (44,100 Hz)' },
                        { label: 'Bit Depth', value: '16-bit' },
                        { label: 'Channels', value: '2 ch' },
                    ],
                },
            ],
        };

        const enriched = enrichNativeChainWithTrack(losslessChain, {
            id: 2,
            path: '/music/song.flac',
            title: 'Lossless Song',
            artist: 'Artist',
            format: 'FLAC',
            bitrate: 980,
        } as any);

        const sourceStage = enriched.stages[0];
        expect(sourceStage.subtitle).toBe('FLAC • 44.1 kHz • 16-bit • 2 ch • 980 kbps');
        expect(sourceStage.details).toContainEqual({ label: 'Bitrate', value: '980 kbps' });
    });
});
