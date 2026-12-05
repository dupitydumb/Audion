import type { StreamSourceResult } from '$lib/plugins/providers';

export interface InferredStreamAudioInfo {
    format?: string;
    bitrate?: number;
}

const YOUTUBE_ITAG_INFO: Record<string, { format: string; bitrate: number }> = {
    '18': { format: 'AAC', bitrate: 96 },
    '251': { format: 'OPUS', bitrate: 160 },
    '250': { format: 'OPUS', bitrate: 70 },
    '249': { format: 'OPUS', bitrate: 50 },
    '774': { format: 'OPUS', bitrate: 256 },
    '140': { format: 'AAC', bitrate: 128 },
    '141': { format: 'AAC', bitrate: 256 },
    '139': { format: 'AAC', bitrate: 48 },
    '171': { format: 'VORBIS', bitrate: 128 },
    '172': { format: 'VORBIS', bitrate: 192 },
    '256': { format: 'AAC', bitrate: 192 },
    '258': { format: 'AAC', bitrate: 384 },
};

const LOSSY_STREAM_FORMATS = new Set(['MP3', 'AAC', 'OPUS', 'OGG', 'VORBIS', 'HLS', 'WMA']);

export function normalizeStreamFormat(raw?: string | null): string | undefined {
    if (!raw) return undefined;
    const upper = raw.trim().toUpperCase();
    if (
        !upper ||
        upper === 'UNKNOWN' ||
        upper === 'STREAM' ||
        upper === 'AUDIO' ||
        upper === 'AUDIO/STREAM' ||
        /^\d+\s*K?BPS$/.test(upper)
    ) {
        return undefined;
    }
    if (upper === 'HLS' || upper === 'M3U8' || upper.includes('MPEGURL')) return 'HLS';
    if (upper === 'MPEG' || upper === 'MP3' || upper.includes('AUDIO/MPEG')) return 'MP3';
    if (upper === 'WEBM' || upper === 'OPUS' || upper.includes('OPUS') || upper.includes('WEBM')) return 'OPUS';
    if (upper === 'VORBIS' || upper.includes('VORBIS')) return 'VORBIS';
    if (upper === 'FLAC' || upper.includes('FLAC')) return 'FLAC';
    if (upper === 'ALAC' || upper.includes('ALAC')) return 'ALAC';
    if (upper === 'OGG' || upper.includes('AUDIO/OGG')) return 'OGG';
    if (upper === 'M4A' || upper === 'MP4' || upper === 'AAC' || upper.includes('MP4') || upper.includes('AAC')) return 'AAC';
    return upper;
}

export function normalizeStreamBitrateKbps(
    raw?: number | null,
    format?: string | null,
): number | undefined {
    if (typeof raw !== 'number' || !Number.isFinite(raw) || raw <= 0) return undefined;
    const normFmt = normalizeStreamFormat(format);
    // Normalize plugins that mistakenly report bits/sec instead of kbps (e.g. 128000, 320000).
    if (raw >= 25000 || (normFmt && LOSSY_STREAM_FORMATS.has(normFmt) && raw >= 1000)) {
        return Math.max(1, Math.round(raw / 1000));
    }
    return Math.round(raw);
}

/**
 * Infer audio format and bitrate (in kbps) from a plugin StreamSourceResult and/or resolved stream URL
 * (supports YouTube googlevideo.com `itag` / `mime` params as well as file extensions).
 */
export function inferStreamAudioInfo(
    url: string | null | undefined,
    streamResult?: Partial<StreamSourceResult> | null,
): InferredStreamAudioInfo {
    let format = normalizeStreamFormat(streamResult?.format);
    let bitrate = normalizeStreamBitrateKbps(streamResult?.bitrate, format ?? streamResult?.format);

    if (url) {
        try {
            const parsed = new URL(url, 'https://placeholder.local');
            const itag = parsed.searchParams.get('itag');
            if (itag && YOUTUBE_ITAG_INFO[itag]) {
                format ??= YOUTUBE_ITAG_INFO[itag].format;
                bitrate ??= YOUTUBE_ITAG_INFO[itag].bitrate;
            }

            const mime = (parsed.searchParams.get('mime') || '').toLowerCase();
            const codecs = (parsed.searchParams.get('codecs') || '').toLowerCase();
            if (!format && mime) {
                if (mime.includes('mpegurl')) format = 'HLS';
                else if (codecs.includes('opus') || mime.includes('webm')) format = 'OPUS';
                else if (mime.includes('mp4') || mime.includes('aac') || codecs.includes('mp4a')) format = 'AAC';
                else if (mime.includes('mpeg') || mime.includes('mp3')) format = 'MP3';
                else if (mime.includes('flac')) format = 'FLAC';
                else if (mime.includes('ogg')) format = 'OGG';
            }

            if (!format) {
                const extMatch = parsed.pathname.match(/\.([a-z0-9]{2,5})$/i);
                if (extMatch) {
                    format = normalizeStreamFormat(extMatch[1]);
                }
            }
        } catch {
            // Fallback for non-URL strings
            const extMatch = url.split('?')[0].match(/\.([a-z0-9]{2,5})$/i);
            if (!format && extMatch) {
                format = normalizeStreamFormat(extMatch[1]);
            }
        }
    }

    return { format, bitrate };
}
