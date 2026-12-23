import { describe, it, expect } from 'vitest';
import {
    detectFontFormat,
    sanitizeFontDisplayName,
    validateCustomFontPayload,
    MAX_CUSTOM_FONT_BYTES,
} from './custom-fonts';

describe('custom-fonts validation helpers', () => {
    it('detects TTF, OTF, WOFF, and WOFF2 headers accurately', () => {
        expect(detectFontFormat(new Uint8Array([0x00, 0x01, 0x00, 0x00, 0x00]))).toBe('ttf');
        expect(detectFontFormat(new Uint8Array([0x74, 0x72, 0x75, 0x65]))).toBe('ttf'); // 'true'
        expect(detectFontFormat(new Uint8Array([0x4f, 0x54, 0x54, 0x4f]))).toBe('otf'); // 'OTTO'
        expect(detectFontFormat(new Uint8Array([0x77, 0x4f, 0x46, 0x46]))).toBe('woff'); // 'wOFF'
        expect(detectFontFormat(new Uint8Array([0x77, 0x4f, 0x46, 0x32]))).toBe('woff2'); // 'wOF2'
    });

    it('rejects non-font payloads and oversized buffers', () => {
        expect(detectFontFormat(new Uint8Array([0x89, 0x50, 0x4e, 0x47]))).toBeNull(); // PNG
        expect(() => validateCustomFontPayload('empty.ttf', new Uint8Array([]))).toThrow(/empty/i);
        expect(() =>
            validateCustomFontPayload('fake.ttf', new Uint8Array([0x50, 0x4b, 0x03, 0x04]))
        ).toThrow(/unsupported font format/i);

        const oversized = new Uint8Array(MAX_CUSTOM_FONT_BYTES + 1);
        oversized.set([0x77, 0x4f, 0x46, 0x32], 0);
        expect(() => validateCustomFontPayload('huge.woff2', oversized)).toThrow(/10 MB/i);
    });

    it('sanitizes filenames into clean display names', () => {
        expect(sanitizeFontDisplayName('C:\\Fonts\\Plus_Jakarta-Sans.woff2')).toBe('Plus Jakarta Sans');
        expect(sanitizeFontDisplayName('/Users/me/Atkinson-Hyperlegible.ttf')).toBe('Atkinson Hyperlegible');
    });
});
