/**
 * Auto-generated organic mesh/aura playlist cover art (SVG data URI).
 * Produces vibrant multi-blob gradients with subtle film grain and bold
 * bottom-left title typography, deterministically seeded per playlist.
 */

export interface PlaylistPalette {
    baseFrom: string;
    baseTo: string;
    blobs: [string, string, string, string];
}

export interface PlaylistCoverOptions {
    /** Stable seed (e.g. playlist ID) so renaming doesn't randomly shift palette if undesired, or defaults to name. */
    seed?: string | number;
    /** Square SVG viewBox / pixel size (default 512). */
    size?: number;
    /** Compact mode omits full multi-line title text for tiny thumbnails (e.g. sidebar). */
    compact?: boolean;
}

const PALETTES: readonly PlaylistPalette[] = [
    // 0: Coral-orange + electric violet/magenta (signature aura look)
    {
        baseFrom: '#ff7b5c',
        baseTo: '#6b12e8',
        blobs: ['#ff6e52', '#7a16f2', '#c828d8', '#ff9671'],
    },
    // 1: Electric cobalt + hot coral
    {
        baseFrom: '#2563eb',
        baseTo: '#f43f5e',
        blobs: ['#38bdf8', '#4f46e5', '#fb7185', '#f97316'],
    },
    // 2: Emerald mint + deep violet
    {
        baseFrom: '#10b981',
        baseTo: '#5b21b6',
        blobs: ['#34d399', '#06b6d4', '#7c3aed', '#a855f7'],
    },
    // 3: Warm amber + crimson berry
    {
        baseFrom: '#f59e0b',
        baseTo: '#be123c',
        blobs: ['#fbbf24', '#fb7185', '#9f1239', '#f97316'],
    },
    // 4: Cyan aurora + indigo fuchsia
    {
        baseFrom: '#06b6d4',
        baseTo: '#9333ea',
        blobs: ['#22d3ee', '#3b82f6', '#c026d3', '#6366f1'],
    },
    // 5: Peach sunset + royal plum
    {
        baseFrom: '#fb923c',
        baseTo: '#701a75',
        blobs: ['#fdba74', '#ec4899', '#6d28d9', '#f43f5e'],
    },
    // 6: Teal ocean + lime glow
    {
        baseFrom: '#0d9488',
        baseTo: '#1d4ed8',
        blobs: ['#2dd4bf', '#84cc16', '#2563eb', '#0ea5e9'],
    },
    // 7: Rose magenta + periwinkle
    {
        baseFrom: '#ec4899',
        baseTo: '#4338ca',
        blobs: ['#f472b6', '#818cf8', '#db2777', '#38bdf8'],
    },
    // 8: Tangerine + deep teal
    {
        baseFrom: '#f97316',
        baseTo: '#0f766e',
        blobs: ['#fb923c', '#facc15', '#14b8a6', '#ea580c'],
    },
    // 9: Orchid + electric sky
    {
        baseFrom: '#a855f7',
        baseTo: '#0284c7',
        blobs: ['#d946ef', '#38bdf8', '#7c3aed', '#f472b6'],
    },
    // 10: Ruby + neon violet
    {
        baseFrom: '#e11d48',
        baseTo: '#4c1d95',
        blobs: ['#fb7185', '#8b5cf6', '#be185d', '#f59e0b'],
    },
    // 11: Seafoam + cobalt violet
    {
        baseFrom: '#14b8a6',
        baseTo: '#4f46e5',
        blobs: ['#5eead4', '#60a5fa', '#7e22ce', '#2dd4bf'],
    },
];

const MAX_CACHE_ENTRIES = 256;
const coverCache = new Map<string, string>();

/** Deterministic FNV-1a 32-bit hash. */
export function hashSeed(input: string): number {
    let h = 0x811c9dc5;
    for (let i = 0; i < input.length; i++) {
        h ^= input.charCodeAt(i);
        h = Math.imul(h, 0x01000193);
    }
    return h >>> 0;
}

export function getPlaylistPalette(seed: string): PlaylistPalette {
    const idx = hashSeed(seed || 'playlist') % PALETTES.length;
    return PALETTES[idx];
}

function escapeXml(str: string): string {
    return str
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/"/g, '&quot;')
        .replace(/'/g, '&#39;');
}

/**
 * Wraps a playlist title cleanly into 1-3 balanced lines for bottom-left cover typography.
 */
export function wrapCoverTitle(rawName: string, maxLines = 3, maxCharsPerLine = 14): string[] {
    const clean = (rawName || 'Playlist').trim().replace(/\s+/g, ' ');
    if (!clean) return ['Playlist'];

    const words = clean.split(' ');
    const lines: string[] = [];
    let current = '';

    for (const word of words) {
        // Hard-break an individual very long word only if line is empty
        if (!current) {
            if (word.length > maxCharsPerLine + 2) {
                lines.push(word.slice(0, maxCharsPerLine) + '…');
                if (lines.length >= maxLines) return lines;
                continue;
            }
            current = word;
        } else if (current.length + 1 + word.length <= maxCharsPerLine) {
            current = `${current} ${word}`;
        } else {
            lines.push(current);
            if (lines.length >= maxLines - 1) {
                // Gather remaining words for the final line and ellipsize if needed
                const restIdx = words.indexOf(word);
                const remaining = words.slice(restIdx).join(' ');
                if (remaining.length <= maxCharsPerLine + 2) {
                    lines.push(remaining);
                } else {
                    lines.push(remaining.slice(0, maxCharsPerLine - 1).trimEnd() + '…');
                }
                return lines;
            }
            current = word;
        }
    }

    if (current) lines.push(current);
    return lines.slice(0, maxLines);
}

function toBase64Utf8(str: string): string {
    if (typeof btoa === 'function') {
        const bytes = new TextEncoder().encode(str);
        let binary = '';
        for (let i = 0; i < bytes.length; i++) {
            binary += String.fromCharCode(bytes[i]);
        }
        return btoa(binary);
    }
    return Buffer.from(str, 'utf8').toString('base64');
}

/**
 * Generates a vibrant, grainy aura/mesh SVG data URI with bold bottom-left title text.
 */
export function generatePlaylistCover(name: string, options: PlaylistCoverOptions = {}): string {
    const label = (name || 'Playlist').trim() || 'Playlist';
    const seedStr = String(options.seed ?? label);
    const size = options.size ?? 512;
    const compact = Boolean(options.compact);

    const cacheKey = `${seedStr}|${label}|${size}|${compact ? 1 : 0}`;
    const cached = coverCache.get(cacheKey);
    if (cached) return cached;

    const h = hashSeed(seedStr);
    const h2 = hashSeed(`${seedStr}:pos`);
    const palette = PALETTES[h % PALETTES.length];

    // Deterministic organic blob positions (in % of 512 viewBox)
    const b1x = 12 + (h % 24);        // top-left region
    const b1y = 10 + ((h >> 4) % 24);
    const b2x = 68 + ((h >> 8) % 26); // top-right region
    const b2y = 14 + ((h >> 12) % 28);
    const b3x = 24 + (h2 % 30);       // lower-left / center sweep
    const b3y = 58 + ((h2 >> 5) % 30);
    const b4x = 70 + ((h2 >> 10) % 24); // lower-right glow
    const b4y = 66 + ((h2 >> 14) % 26);

    const baseAngle = (h % 60) + 120; // diagonal flow

    let textMarkup = '';
    if (!compact) {
        const lines = wrapCoverTitle(label, 3, 14);
        const longest = Math.max(...lines.map((l) => l.length));
        let fontSize = 62;
        if (lines.length === 3 || longest > 13) fontSize = 52;
        else if (longest > 11) fontSize = 56;

        const lineHeight = Math.round(fontSize * 1.12);
        const bottomBaseline = 468;
        const firstBaseline = bottomBaseline - (lines.length - 1) * lineHeight;
        const x = 36;

        const shadowTspans = lines
            .map((line, i) => `<tspan x="${x}" dy="${i === 0 ? 0 : lineHeight}">${escapeXml(line)}</tspan>`)
            .join('');
        const mainTspans = shadowTspans;

        textMarkup =
            `<rect width="512" height="512" fill="url(#legibility)"/>` +
            `<text x="${x}" y="${firstBaseline + 3}" font-family="Inter, 'SF Pro Display', 'Segoe UI', system-ui, -apple-system, sans-serif" font-size="${fontSize}" font-weight="800" letter-spacing="-1.4" fill="rgba(0,0,0,0.22)">${shadowTspans}</text>` +
            `<text x="${x}" y="${firstBaseline}" font-family="Inter, 'SF Pro Display', 'Segoe UI', system-ui, -apple-system, sans-serif" font-size="${fontSize}" font-weight="800" letter-spacing="-1.4" fill="#ffffff">${mainTspans}</text>`;
    }

    const svg =
        `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 512 512">` +
        `<defs>` +
        `<linearGradient id="bg" gradientTransform="rotate(${baseAngle} 0.5 0.5)">` +
        `<stop offset="0%" stop-color="${palette.baseFrom}"/>` +
        `<stop offset="100%" stop-color="${palette.baseTo}"/>` +
        `</linearGradient>` +
        `<radialGradient id="b1" cx="${b1x}%" cy="${b1y}%" r="64%">` +
        `<stop offset="0%" stop-color="${palette.blobs[0]}" stop-opacity="0.96"/>` +
        `<stop offset="55%" stop-color="${palette.blobs[0]}" stop-opacity="0.52"/>` +
        `<stop offset="100%" stop-color="${palette.blobs[0]}" stop-opacity="0"/>` +
        `</radialGradient>` +
        `<radialGradient id="b2" cx="${b2x}%" cy="${b2y}%" r="62%">` +
        `<stop offset="0%" stop-color="${palette.blobs[1]}" stop-opacity="0.95"/>` +
        `<stop offset="52%" stop-color="${palette.blobs[1]}" stop-opacity="0.55"/>` +
        `<stop offset="100%" stop-color="${palette.blobs[1]}" stop-opacity="0"/>` +
        `</radialGradient>` +
        `<radialGradient id="b3" cx="${b3x}%" cy="${b3y}%" r="68%">` +
        `<stop offset="0%" stop-color="${palette.blobs[2]}" stop-opacity="0.92"/>` +
        `<stop offset="56%" stop-color="${palette.blobs[2]}" stop-opacity="0.48"/>` +
        `<stop offset="100%" stop-color="${palette.blobs[2]}" stop-opacity="0"/>` +
        `</radialGradient>` +
        `<radialGradient id="b4" cx="${b4x}%" cy="${b4y}%" r="60%">` +
        `<stop offset="0%" stop-color="${palette.blobs[3]}" stop-opacity="0.9"/>` +
        `<stop offset="54%" stop-color="${palette.blobs[3]}" stop-opacity="0.44"/>` +
        `<stop offset="100%" stop-color="${palette.blobs[3]}" stop-opacity="0"/>` +
        `</radialGradient>` +
        `<linearGradient id="legibility" x1="0%" y1="45%" x2="0%" y2="100%">` +
        `<stop offset="0%" stop-color="#000000" stop-opacity="0"/>` +
        `<stop offset="100%" stop-color="#000000" stop-opacity="0.24"/>` +
        `</linearGradient>` +
        `<filter id="grain" x="0%" y="0%" width="100%" height="100%">` +
        `<feTurbulence type="fractalNoise" baseFrequency="0.78" numOctaves="2" stitchTiles="stitch"/>` +
        `<feColorMatrix type="saturate" values="0"/>` +
        `</filter>` +
        `</defs>` +
        `<rect width="512" height="512" fill="url(#bg)"/>` +
        `<rect width="512" height="512" fill="url(#b1)"/>` +
        `<rect width="512" height="512" fill="url(#b2)"/>` +
        `<rect width="512" height="512" fill="url(#b3)"/>` +
        `<rect width="512" height="512" fill="url(#b4)"/>` +
        `<rect width="512" height="512" filter="url(#grain)" opacity="0.12"/>` +
        textMarkup +
        `</svg>`;

    const dataUri = `data:image/svg+xml;base64,${toBase64Utf8(svg)}`;

    if (coverCache.size >= MAX_CACHE_ENTRIES) {
        const oldestKey = coverCache.keys().next().value;
        if (oldestKey !== undefined) coverCache.delete(oldestKey);
    }
    coverCache.set(cacheKey, dataUri);
    return dataUri;
}
