import type { StreamSourceResult } from '$lib/plugins/providers';

export interface InferredStreamAudioInfo {
    format?: string;
    bitrate?: number;
}

const YOUTUBE_ITAG_INFO: Record<string, { format: string; bitrate: number }> = {
    '251': { format: 'OPUS', bitrate: 160 },
    '250': { format: 'OPUS', bitrate: 70 },
    '249': { format: 'OPUS', bitrate: 50 },
    '140': { format: 'AAC', bitrate: 128 },
    '141': { format: 'AAC', bitrate: 256 },
    '139': { format: 'AAC', bitrate: 48 },
    '171': { format: 'VORBIS', bitrate: 128 },
    '172': { format: 'VORBIS', bitrate: 192 },
};

function normalizeFormat(raw?: string | null): string | undefined {
    if (!raw) return undefined;
    const upper = raw.trim().toUpperCase();
    if (!upper || upper === 'UNKNOWN' || upper === 'STREAM') return undefined;
    if (upper === 'MPEG' || upper === 'MP3') return 'MP3';
    if (upper === 'WEBM' || upper === 'OPUS') return 'OPUS';
    if (upper === 'M4A' || upper === 'MP4' || upper === 'AAC') return 'AAC';
    return upper;
}

/**
 * Infer audio format and bitrate from a plugin StreamSourceResult and/or resolved stream URL
 * (supports YouTube googlevideo.com `itag` / `mime` params as well as file extensions).
 */
export function inferStreamAudioInfo(
    url: string | null | undefined,
    streamResult?: Partial<StreamSourceResult> | null,
): InferredStreamAudioInfo {
    let format = normalizeFormat(streamResult?.format);
    let bitrate =
        typeof streamResult?.bitrate === 'number' && streamResult.bitrate > 0
            ? Math.round(streamResult.bitrate)
            : undefined;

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
                if (codecs.includes('opus') || mime.includes('webm')) format = 'OPUS';
                else if (mime.includes('mp4') || mime.includes('aac') || codecs.includes('mp4a')) format = 'AAC';
                else if (mime.includes('mpeg') || mime.includes('mp3')) format = 'MP3';
                else if (mime.includes('flac')) format = 'FLAC';
                else if (mime.includes('ogg')) format = 'OGG';
            }

            if (!format) {
                const extMatch = parsed.pathname.match(/\.([a-z0-9]{2,5})$/i);
                if (extMatch) {
                    format = normalizeFormat(extMatch[1]);
                }
            }
        } catch {
            // Fallback for non-URL strings
            const extMatch = url.split('?')[0].match(/\.([a-z0-9]{2,5})$/i);
            if (!format && extMatch) {
                format = normalizeFormat(extMatch[1]);
            }
        }
    }

    return { format, bitrate };
}
