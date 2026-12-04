import { describe, it, expect } from 'vitest';
import { inferStreamAudioInfo } from './stream-format';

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

    it('falls back to mime query param or URL extension', () => {
        expect(
            inferStreamAudioInfo('https://cdn.example.com/stream?mime=audio%2Fmpeg'),
        ).toEqual({ format: 'MP3', bitrate: undefined });

        expect(
            inferStreamAudioInfo('https://cdn.example.com/track/song.flac?token=123'),
        ).toEqual({ format: 'FLAC', bitrate: undefined });
    });
});
