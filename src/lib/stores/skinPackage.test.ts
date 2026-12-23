import { describe, it, expect, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

vi.mock('$lib/stores/palette', () => ({ albumPalette: { subscribe: () => () => {} } }));
vi.mock('$lib/services/effect-overlay', () => ({ applyEffect: vi.fn() }));
vi.mock('$lib/services/skin-css', () => ({ applySkinCss: vi.fn() }));

import {
    parseSkinPackage,
    exportSkinPackage,
    defaultTypography,
    defaultSurface,
    type CustomColors,
    type ThemeState,
} from './theme';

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

    it('round-trips portable typography and surface tokens while downgrading local custom fonts', () => {
        const fakeState: ThemeState = {
            mode: 'dark',
            accentColor: '#1DB954',
            customAccentColors: [],
            customColors: {
                bgBase: null, bgElevated: null, bgSurface: null, bgHighlight: null,
                textPrimary: null, textSecondary: null, textSubdued: null,
                borderColor: null, sidebarBg: null, playerBg: null,
            },
            background: { type: 'none', value: '', opacity: 1, blur: 0, fixed: false },
            animation: {
                reducedMotion: false, pageTransition: 'fade',
                playerVisualization: 'bars', hoverScale: true,
                accentPulse: true, transitionSpeed: 'normal',
            },
            typography: {
                ...defaultTypography,
                uiFont: 'custom',
                customUiFontId: 'font_local',
                customUiFontFamily: 'AudionCustom_font_local',
                lyricsFont: 'serif',
                fontScale: 1.1,
                lyricsScale: 1.2,
                letterSpacing: 'wide',
            },
            surface: {
                ...defaultSurface,
                cornerStyle: 'pill',
                density: 'spacious',
                glassIntensity: 85,
                coverShape: 'vinyl',
                gridDensity: 'large',
            },
            allowCustomJs: false,
            customCss: '',
            matchPlayerToArt: false,
        };

        const exported = exportSkinPackage(fakeState, 'Custom Test');
        expect(exported.typography?.uiFont).toBe('inter');
        expect(exported.typography?.lyricsFont).toBe('serif');
        expect(exported.surface?.coverShape).toBe('vinyl');

        const reparsed = parseSkinPackage(exported);
        expect(reparsed.typography?.lyricsFont).toBe('serif');
        expect(reparsed.typography?.fontScale).toBe(1.1);
        expect(reparsed.surface?.cornerStyle).toBe('pill');
        expect(reparsed.surface?.gridDensity).toBe('large');
    });
});
