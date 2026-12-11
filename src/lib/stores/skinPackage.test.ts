import { describe, it, expect, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

vi.mock('$lib/stores/palette', () => ({ albumPalette: { subscribe: () => () => {} } }));
vi.mock('$lib/services/effect-overlay', () => ({ applyEffect: vi.fn() }));
vi.mock('$lib/services/skin-css', () => ({ applySkinCss: vi.fn() }));

import { parseSkinPackage, type CustomColors } from './theme';

const ROOT = resolve(process.cwd());

const CUSTOM_COLOR_KEYS: (keyof CustomColors)[] = [
    'bgBase',
    'bgElevated',
    'bgSurface',
    'bgHighlight',
    'textPrimary',
    'textSecondary',
    'textSubdued',
    'borderColor',
    'sidebarBg',
    'playerBg',
];

function readJson(relPath: string): unknown {
    return JSON.parse(readFileSync(resolve(ROOT, relPath), 'utf8'));
}

describe('bundled showcase skins', () => {
    it.each([
        'skins/apple-music.audionskin',
        'skins/winamp-classic.audionskin',
        'skins/braun-hifi.audionskin',
    ])('validates %s via parseSkinPackage', (relPath) => {
        const pkg = parseSkinPackage(readJson(relPath));
        expect(pkg.version).toBe(2);
        expect(pkg.name.length).toBeGreaterThan(0);
        expect(pkg.customCss).toBeTruthy();
    });

    it('validates Braun Hi-Fi schemes, hex customColors, and CSS/JS payloads', () => {
        const pkg = parseSkinPackage(readJson('skins/braun-hifi.audionskin'));

        expect(pkg.name).toBe('Braun Hi-Fi');
        expect(pkg.mode).toBe('light');
        expect(pkg.accentColor).toBe('#FF4F00');
        expect(pkg.activeScheme).toBe('Light');
        expect(pkg.customCss).toBeTruthy();
        expect(pkg.customJs).toBeTruthy();

        const schemeNames = Object.keys(pkg.schemes ?? {});
        expect(schemeNames).toEqual(['Light', 'Charcoal', 'Black', 'Olive']);

        for (const schemeName of schemeNames) {
            const scheme = pkg.schemes![schemeName];
            for (const key of CUSTOM_COLOR_KEYS) {
                expect(scheme.customColors[key], `${schemeName}.${key}`).toMatch(
                    /^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$/,
                );
            }
        }
    });

    it('keeps skins/braun-hifi and static/skins/braun-hifi identical', () => {
        const files = [
            'braun-hifi.audionskin',
            'braun-hifi/skin.ini',
            'braun-hifi/user.css',
            'braun-hifi/effect.js',
        ];
        for (const rel of files) {
            const a = readFileSync(resolve(ROOT, 'skins', rel), 'utf8');
            const b = readFileSync(resolve(ROOT, 'static/skins', rel), 'utf8');
            expect(a, `mirror mismatch for ${rel}`).toBe(b);
        }
    });
});
