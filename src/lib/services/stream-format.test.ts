import { describe, it, expect } from 'vitest';
import {
    inferStreamAudioInfo,
    normalizeStreamBitrateKbps,
    normalizeStreamFormat,
} from './stream-format';

describe('inferStreamAudioInfo', () => {
    it('extracts OPUS + bitrate from YouTube itag=251 URL', () => {
        const info = inferStreamAudioInfo(
            'https://rr1---sn.googlevideo.com/videoplayback?itag=251&mime=audio%2Fwebm',
        );
        expect(info).toEqual({ format: 'OPUS', bitrate: 160 });
    });

    it('extracts AAC + bitrate from YouTube itag=140 URL', () => {
        const info = inferStreamAudioInfo(
            'https://rr2---sn.googlevideo.com/videoplayback?itag=140&mime=audio%2Fmp4',
        );
        expect(info).toEqual({ format: 'AAC', bitrate: 128 });
    });

    it('prefers explicit StreamSourceResult format & bitrate when provided', () => {
        const info = inferStreamAudioInfo(
            'https://cdn.example.com/audio/track',
            { format: 'flac', bitrate: 980 },
        );
        expect(info).toEqual({ format: 'FLAC', bitrate: 980 });
    });

    it('normalizes bps bitrates to kbps and ignores placeholder format strings', () => {
        expect(
            inferStreamAudioInfo('https://cdn.example.com/stream', {
                format: 'm4a',
                bitrate: 320000,
            }),
        ).toEqual({ format: 'AAC', bitrate: 320 });

        expect(normalizeStreamFormat('STREAM')).toBeUndefined();
        expect(normalizeStreamFormat('audio/stream')).toBeUndefined();
        expect(normalizeStreamFormat('320kbps')).toBeUndefined();
        expect(normalizeStreamFormat('application/x-mpegURL')).toBe('HLS');
        expect(normalizeStreamFormat('audio/webm; codecs="opus"')).toBe('OPUS');
        expect(normalizeStreamBitrateKbps(128000, 'aac')).toBe(128);
        expect(normalizeStreamBitrateKbps(9216, 'wav')).toBe(9216);
    });

    it('falls back to mime query param or URL extension', () => {
        expect(
            inferStreamAudioInfo('https://cdn.example.com/stream?mime=audio%2Fmpeg'),
        ).toEqual({ format: 'MP3', bitrate: undefined });

        expect(
            inferStreamAudioInfo('https://cdn.example.com/track/song.flac?token=123'),
        ).toEqual({ format: 'FLAC', bitrate: undefined });

        expect(
            inferStreamAudioInfo('https://manifest.example.com/master.m3u8?token=abc'),
        ).toEqual({ format: 'HLS', bitrate: undefined });
    });
});
