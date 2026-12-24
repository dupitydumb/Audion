import { describe, it, expect } from 'vitest';
import {
    generatePlaylistCover,
    getPlaylistPalette,
    wrapCoverTitle,
} from './playlistCover';

function decodeSvg(dataUri: string): string {
    const prefix = 'data:image/svg+xml;base64,';
    expect(dataUri.startsWith(prefix)).toBe(true);
    return Buffer.from(dataUri.slice(prefix.length), 'base64').toString('utf8');
}

describe('playlistCover', () => {
    it('generates deterministic SVG data URIs with bottom-left title text', () => {
        const a = generatePlaylistCover('Beautiful Guitar Vibes', { seed: 'sp-1' });
        const b = generatePlaylistCover('Beautiful Guitar Vibes', { seed: 'sp-1' });
        expect(a).toBe(b);

        const svg = decodeSvg(a);
        expect(svg).toContain('<radialGradient id="b1"');
        expect(svg).toContain('feTurbulence');
        expect(svg).toContain('Beautiful');
        expect(svg).toContain('Guitar Vibes');
    });

    it('XML-escapes special characters in playlist names', () => {
        const uri = generatePlaylistCover('Quick Hits (< 3 min) & Mix', { seed: 'quick-hits' });
        const svg = decodeSvg(uri);
        expect(svg).toContain('&lt;');
        expect(svg).toContain('&amp;');
        expect(svg).not.toContain('(< 3');
    });

    it('omits title text in compact mode for tiny sidebar thumbnails', () => {
        const uri = generatePlaylistCover('Hi-Res & Lossless', { seed: 'hires', compact: true });
        const svg = decodeSvg(uri);
        expect(svg).toContain('<radialGradient id="b1"');
        expect(svg).not.toContain('<text ');
    });

    it('wraps multi-word titles cleanly into at most 3 lines', () => {
        expect(wrapCoverTitle('Beautiful Guitar Vibes')).toEqual(['Beautiful', 'Guitar Vibes']);
        expect(wrapCoverTitle('Hi-Res & Lossless')).toEqual(['Hi-Res &', 'Lossless']);
        const longLines = wrapCoverTitle('A Very Long Playlist Title That Keeps Going Forever');
        expect(longLines.length).toBeLessThanOrEqual(3);
        expect(longLines[longLines.length - 1].endsWith('…')).toBe(true);
    });

    it('selects palettes deterministically from seed', () => {
        const p1 = getPlaylistPalette('builtin-hires');
        const p2 = getPlaylistPalette('builtin-hires');
        expect(p1).toEqual(p2);
        expect(p1.blobs).toHaveLength(4);
    });
});
