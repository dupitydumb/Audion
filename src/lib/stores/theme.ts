import { syncMotionSettings } from '$lib/motion';
// Theme store - manages app theming and customization
import { writable, derived, get } from 'svelte/store';
import { applyEffect } from '$lib/services/effect-overlay';
import { applySkinCss } from '$lib/services/skin-css';
import { albumPalette, type PaletteColor } from '$lib/stores/palette';

export type ThemeMode = 'dark' | 'light' | 'system';

export type BackgroundType = 'none' | 'color' | 'gradient' | 'image' | 'video';

export interface BackgroundConfig {
    type: BackgroundType;
    /** hex for 'color', CSS gradient string for 'gradient', file path for 'image'/'video' */
    value: string;
    /** 0–1 opacity of the background layer */
    opacity: number;
    /** px blur applied to the bg layer */
    blur: number;
    /** background-attachment: fixed */
    fixed: boolean;
}

/** Per-token color overrides — null means use the mode default */
export interface CustomColors {
    bgBase: string | null;
    bgElevated: string | null;
    bgSurface: string | null;
    bgHighlight: string | null;
    textPrimary: string | null;
    textSecondary: string | null;
    textSubdued: string | null;
    borderColor: string | null;
    sidebarBg: string | null;
    playerBg: string | null;
}

export type PageTransition = 'none' | 'fade' | 'slide' | 'scale';
export type VisualizationMode = 'none' | 'bars' | 'wave' | 'blur-pulse';
export type TransitionSpeed = 'slow' | 'normal' | 'fast';

export type FontPresetId = 'inter' | 'system' | 'rounded' | 'serif' | 'mono' | 'custom';
export type LetterSpacingPreset = 'tight' | 'normal' | 'wide';

export interface TypographyConfig {
    uiFont: FontPresetId;
    customUiFontId: string | null;
    customUiFontFamily: string | null;
    lyricsFont: 'inherit' | FontPresetId;
    customLyricsFontId: string | null;
    customLyricsFontFamily: string | null;
    monoFont: 'system' | 'custom';
    customMonoFontId: string | null;
    customMonoFontFamily: string | null;
    /** 0.85 .. 1.20 UI root font scale multiplier */
    fontScale: number;
    /** 0.80 .. 1.35 lyrics font scale multiplier */
    lyricsScale: number;
    letterSpacing: LetterSpacingPreset;
}

export type CornerStyle = 'sharp' | 'rounded' | 'pill';
export type UiDensity = 'compact' | 'comfortable' | 'spacious';
export type CoverShape = 'square' | 'rounded' | 'circle' | 'vinyl';
export type GridDensity = 'auto' | 'compact' | 'comfortable' | 'large';

export interface SurfaceConfig {
    cornerStyle: CornerStyle;
    density: UiDensity;
    /** 0 .. 100 percentage multiplier for backdrop blur intensity */
    glassIntensity: number;
    coverShape: CoverShape;
    gridDensity: GridDensity;
}

export const FONT_PRESET_STACKS: Record<Exclude<FontPresetId, 'custom'>, string> = {
    inter: "'Inter Variable', 'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif",
    system: "-apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif",
    rounded: "'SF Pro Rounded', 'Hiragino Maru Gothic ProN', 'Quicksand', 'Nunito', ui-rounded, 'Segoe UI', Roboto, sans-serif",
    serif: "'New York', 'Iowan Old Style', 'Georgia', 'Cambria', 'Times New Roman', serif",
    mono: "'SF Mono', 'JetBrains Mono', 'Cascadia Code', 'Fira Code', ui-monospace, Menlo, Consolas, monospace",
};

export interface AnimationConfig {
    /** Force-disable all animations (overrides everything) */
    reducedMotion: boolean;
    /** View-transition style when navigating between views */
    pageTransition: PageTransition;
    /** Audio visualizer in the player bar */
    playerVisualization: VisualizationMode;
    /** Card hover lift + scale */
    hoverScale: boolean;
    /** Accent pulse on the playing indicator */
    accentPulse: boolean;
    /** Global transition speed multiplier */
    transitionSpeed: TransitionSpeed;
}

export interface ThemeColors {
    accent: string;
    accentHover: string;
}

export interface SkinScheme {
    name: string;
    mode: ThemeMode;
    accentColor: string;
    customColors: CustomColors;
}

export interface ThemeState {
    mode: ThemeMode;
    accentColor: string;
    customAccentColors: string[];
    customColors: CustomColors;
    background: BackgroundConfig;
    animation: AnimationConfig;
    typography: TypographyConfig;
    surface: SurfaceConfig;
    /** Allow custom JS in theme/skin packages — only for locally loaded skins */
    allowCustomJs: boolean;
    /** Custom JS script from current theme/skin */
    customJs?: string;
    /** Direct custom CSS stylesheet for skinning */
    customCss?: string;
    /** drive the player bar background from the current track's cover art */
    matchPlayerToArt: boolean;

    /** Skin metadata if a skin package is active */
    skinName?: string;
    skinAuthor?: string;
    skinDescription?: string;
    /** Active color scheme name within the skin (e.g. 'Dark', 'Light', 'Nord') */
    activeScheme?: string;
    /** Available color schemes in the skin */
    schemes?: Record<string, SkinScheme>;
}

export type SkinState = ThemeState;

const defaultAnimation: AnimationConfig = {
    reducedMotion: false,
    pageTransition: 'slide',
    playerVisualization: 'bars',
    hoverScale: true,
    accentPulse: true,
    transitionSpeed: 'normal',
};

export const defaultTypography: TypographyConfig = {
    uiFont: 'inter',
    customUiFontId: null,
    customUiFontFamily: null,
    lyricsFont: 'inherit',
    customLyricsFontId: null,
    customLyricsFontFamily: null,
    monoFont: 'system',
    customMonoFontId: null,
    customMonoFontFamily: null,
    fontScale: 1,
    lyricsScale: 1,
    letterSpacing: 'normal',
};

export const defaultSurface: SurfaceConfig = {
    cornerStyle: 'rounded',
    density: 'comfortable',
    glassIntensity: 65,
    coverShape: 'rounded',
    gridDensity: 'auto',
};

const defaultBackground: BackgroundConfig = {
    type: 'none',
    value: '',
    opacity: 1,
    blur: 0,
    fixed: false,
};

const defaultCustomColors: CustomColors = {
    bgBase: null,
    bgElevated: null,
    bgSurface: null,
    bgHighlight: null,
    textPrimary: null,
    textSecondary: null,
    textSubdued: null,
    borderColor: null,
    sidebarBg: null,
    playerBg: null,
};

// Preset accent colors
export const presetAccents = [
    { name: 'Indigo', color: '#6C5CE7' },
    { name: 'Green', color: '#1DB954' },
    { name: 'Blue', color: '#1E90FF' },
    { name: 'Purple', color: '#9B59B6' },
    { name: 'Pink', color: '#E91E63' },
    { name: 'Orange', color: '#FF6B35' },
    { name: 'Teal', color: '#00BCD4' },
    { name: 'Red', color: '#E74C3C' },
    { name: 'Yellow', color: '#F1C40F' },
];

const THEME_STORAGE_KEY = 'rlist_theme';

// Default theme state — new users follow the OS appearance setting
const defaultTheme: ThemeState = {
    mode: 'system',
    accentColor: '#6C5CE7',
    customAccentColors: [],
    customColors: defaultCustomColors,
    background: defaultBackground,
    animation: defaultAnimation,
    typography: defaultTypography,
    surface: defaultSurface,
    allowCustomJs: false,
    customCss: '',
    matchPlayerToArt: false,
    skinName: undefined,
    skinAuthor: undefined,
    skinDescription: undefined,
    activeScheme: undefined,
    schemes: undefined,
};

// Load theme from localStorage
function loadTheme(): ThemeState {
    if (typeof window === 'undefined') return defaultTheme;

    try {
        const stored = localStorage.getItem(THEME_STORAGE_KEY);
        if (stored) {
            const parsed = JSON.parse(stored);
            return {
                ...defaultTheme,
                ...parsed,
                customColors: { ...defaultCustomColors, ...(parsed.customColors ?? {}) },
                background: { ...defaultBackground, ...(parsed.background ?? {}) },
                animation: { ...defaultAnimation, ...(parsed.animation ?? {}) },
                typography: { ...defaultTypography, ...(parsed.typography ?? {}) },
                surface: { ...defaultSurface, ...(parsed.surface ?? {}) },
                customCss: typeof parsed.customCss === 'string' ? parsed.customCss : '',
                schemes: parsed.schemes && typeof parsed.schemes === 'object' ? parsed.schemes : undefined,
            };
        }
    } catch (error) {
        console.error('[Theme] Failed to load:', error);
    }

    return defaultTheme;
}

// Save theme to localStorage
function saveTheme(state: ThemeState): void {
    if (typeof window === 'undefined') return;

    try {
        localStorage.setItem(THEME_STORAGE_KEY, JSON.stringify(state));
    } catch (error) {
        console.error('[Theme] Failed to save:', error);
    }
}

// Re-apply when the OS appearance changes and the user follows it
let systemThemeBound = false;
function bindSystemThemeListener(): void {
    if (systemThemeBound || typeof window === 'undefined' || !window.matchMedia) return;
    systemThemeBound = true;
    window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => {
        const state = get(theme);
        if (state.mode === 'system') applyTheme(state);
    });
}

// Create theme store
function createThemeStore() {
    const initialState = typeof window !== 'undefined' ? loadTheme() : defaultTheme;
    const { subscribe, set, update } = writable<ThemeState>(initialState);

    return {
        subscribe,

        setMode(mode: ThemeMode) {
            update(state => {
                const newState = { ...state, mode };
                saveTheme(newState);
                applyTheme(newState);
                return newState;
            });
        },

        setAccentColor(color: string) {
            update(state => {
                const newState = { ...state, accentColor: color };
                saveTheme(newState);
                applyTheme(newState);
                return newState;
            });
        },

        addCustomColor(color: string) {
            update(state => {
                if (state.customAccentColors.includes(color)) return state;
                const newColors = [...state.customAccentColors, color].slice(-5);
                const newState = { ...state, customAccentColors: newColors };
                saveTheme(newState);
                return newState;
            });
        },

        setCustomColor(key: keyof CustomColors, value: string | null) {
            update(state => {
                const newState = {
                    ...state,
                    customColors: { ...state.customColors, [key]: value },
                };
                saveTheme(newState);
                applyTheme(newState);
                return newState;
            });
        },

        setBackground(bg: Partial<BackgroundConfig>) {
            update(state => {
                const newState = {
                    ...state,
                    background: { ...state.background, ...bg },
                };
                saveTheme(newState);
                applyBackground(newState.background);
                return newState;
            });
        },

        setAnimation(cfg: Partial<AnimationConfig>) {
            update(state => {
                const newState = { ...state, animation: { ...state.animation, ...cfg } };
                saveTheme(newState);
                applyAnimationVars(newState.animation);
                return newState;
            });
        },

        setTypography(cfg: Partial<TypographyConfig>) {
            update(state => {
                const next: TypographyConfig = {
                    ...state.typography,
                    ...cfg,
                };
                next.fontScale = Math.min(1.2, Math.max(0.85, Number(next.fontScale) || 1));
                next.lyricsScale = Math.min(1.35, Math.max(0.8, Number(next.lyricsScale) || 1));
                const newState = { ...state, typography: next };
                saveTheme(newState);
                applyTypographyVars(newState.typography);
                return newState;
            });
        },

        resetTypography() {
            update(state => {
                const newState = { ...state, typography: { ...defaultTypography } };
                saveTheme(newState);
                applyTypographyVars(newState.typography);
                return newState;
            });
        },

        setSurface(cfg: Partial<SurfaceConfig>) {
            update(state => {
                const next: SurfaceConfig = {
                    ...state.surface,
                    ...cfg,
                };
                next.glassIntensity = Math.min(100, Math.max(0, Math.round(Number(next.glassIntensity ?? 65))));
                const newState = { ...state, surface: next };
                saveTheme(newState);
                applySurfaceVars(newState.surface);
                return newState;
            });
        },

        resetSurface() {
            update(state => {
                const newState = { ...state, surface: { ...defaultSurface } };
                saveTheme(newState);
                applySurfaceVars(newState.surface);
                return newState;
            });
        },

        setAllowCustomJs(allow: boolean) {
            update(state => {
                const newState = { ...state, allowCustomJs: allow };
                saveTheme(newState);
                applyEffect(newState.customJs, newState.accentColor, newState.allowCustomJs);
                return newState;
            });
        },

        setMatchPlayerToArt(enabled: boolean) {
            update(state => {
                const newState = { ...state, matchPlayerToArt: enabled };
                saveTheme(newState);
                applyTheme(newState);
                return newState;
            });
        },

        resetColors() {
            update(state => {
                const newState = { ...state, customColors: defaultCustomColors };
                saveTheme(newState);
                applyTheme(newState);
                return newState;
            });
        },

        resetBackground() {
            update(state => {
                const newState = { ...state, background: defaultBackground };
                saveTheme(newState);
                applyBackground(newState.background);
                return newState;
            });
        },

        setCustomCss(css: string) {
            update(state => {
                const newState = { ...state, customCss: css };
                saveTheme(newState);
                applySkinCss(newState.customCss);
                return newState;
            });
        },

        selectScheme(schemeName: string) {
            update(state => {
                if (!state.schemes || !state.schemes[schemeName]) return state;
                const scheme = state.schemes[schemeName];
                const newState: ThemeState = {
                    ...state,
                    activeScheme: schemeName,
                    mode: scheme.mode,
                    accentColor: scheme.accentColor,
                    customColors: { ...defaultCustomColors, ...scheme.customColors },
                };
                saveTheme(newState);
                applyTheme(newState);
                return newState;
            });
        },

        /** Apply a full theme/skin package */
        applyPackage(
            pkg: Partial<Omit<ThemeState, 'typography' | 'surface'>> & {
                typography?: Partial<TypographyConfig>;
                surface?: Partial<SurfaceConfig>;
                name?: string;
                author?: string;
                description?: string;
            }
        ) {
            update(state => {
                const newState: ThemeState = {
                    ...state,
                    ...pkg,
                    // don't overwrite current mode if package has no mode
                    mode: pkg.mode ?? state.mode,
                    accentColor: pkg.accentColor ?? state.accentColor,
                    customColors: { ...defaultCustomColors, ...(pkg.customColors ?? {}) },
                    background: { ...defaultBackground, ...(pkg.background ?? {}) },
                    animation: { ...defaultAnimation, ...(pkg.animation ?? {}) },
                    typography: pkg.typography ? { ...state.typography, ...pkg.typography } : state.typography,
                    surface: pkg.surface ? { ...state.surface, ...pkg.surface } : state.surface,
                    // never let a package override allowCustomJs — user controls that
                    allowCustomJs: state.allowCustomJs,
                    // likewise: matching the player bar to cover art is a local
                    // preference
                    matchPlayerToArt: state.matchPlayerToArt,
                    customJs: pkg.customJs,
                    customCss: typeof pkg.customCss === 'string' ? pkg.customCss : (pkg.customCss === undefined ? state.customCss : ''),
                    skinName: pkg.skinName ?? pkg.name ?? state.skinName,
                    skinAuthor: pkg.skinAuthor ?? pkg.author ?? state.skinAuthor,
                    skinDescription: pkg.skinDescription ?? pkg.description ?? state.skinDescription,
                    schemes: pkg.schemes ?? state.schemes,
                    activeScheme: pkg.activeScheme ?? state.activeScheme,
                };
                saveTheme(newState);
                applyTheme(newState);
                return newState;
            });
        },

        initialize() {
            const state = loadTheme();
            set(state);
            applyTheme(state);
            bindSystemThemeListener();
        }
    };
}

export const theme = createThemeStore();

// ── Skin & Theme package format ───────────────────────────────────────────────

export const AUDIOTHEME_VERSION = 1;
export const AUDIOSKIN_VERSION = 2;

export interface AudioThemePackage {
    /** Format version — 1 for legacy theme, 2 for skin */
    version: number;
    name: string;
    author?: string;
    description?: string;
    accentColor: string;
    mode?: ThemeMode;
    customColors: CustomColors;
    /** background.value is always '' for image/video (paths are machine-local) */
    background: BackgroundConfig;
    animation: AnimationConfig;
    /** Optional portable typography settings (custom font binaries are omitted on export) */
    typography?: Partial<TypographyConfig>;
    /** Optional portable surface settings (corners, density, glass, cover shape, grid density) */
    surface?: Partial<SurfaceConfig>;
    /**
     * Optional JS effect script.  Receives (canvas, ctx, accent) and must
     * return a cleanup function.  Only runs when ThemeState.allowCustomJs === true.
     * Example effects: rain, snow, fireflies, floating orbs, etc.
     */
    customJs?: string;
    /** Direct custom CSS stylesheet (user.css) */
    customCss?: string;
    /** Active color scheme name within the skin */
    activeScheme?: string;
    /** Multi-scheme color variants (Spicetify-style) */
    schemes?: Record<string, SkinScheme>;
}

export type SkinPackage = AudioThemePackage;

/** Allowed values for enum fields — used during validation */
const VALID_BG_TYPES: BackgroundType[] = ['none', 'color', 'gradient', 'image', 'video'];
const VALID_MODES: ThemeMode[] = ['dark', 'light', 'system'];
const VALID_TRANSITIONS: PageTransition[] = ['none', 'fade', 'slide', 'scale'];
const VALID_VIZ: VisualizationMode[] = ['none', 'bars', 'wave', 'blur-pulse'];
const VALID_SPEEDS: TransitionSpeed[] = ['slow', 'normal', 'fast'];
const VALID_FONT_PRESETS: FontPresetId[] = ['inter', 'system', 'rounded', 'serif', 'mono', 'custom'];
const VALID_LETTER_SPACING: LetterSpacingPreset[] = ['tight', 'normal', 'wide'];
const VALID_CORNERS: CornerStyle[] = ['sharp', 'rounded', 'pill'];
const VALID_DENSITIES: UiDensity[] = ['compact', 'comfortable', 'spacious'];
const VALID_COVER_SHAPES: CoverShape[] = ['square', 'rounded', 'circle', 'vinyl'];
const VALID_GRID_DENSITIES: GridDensity[] = ['auto', 'compact', 'comfortable', 'large'];

function isHex(s: unknown): s is string {
    return typeof s === 'string' && /^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$/.test(s);
}

function parseCustomColorsHelper(rawColors: unknown): CustomColors {
    const cc: CustomColors = { ...defaultCustomColors };
    if (typeof rawColors === 'object' && rawColors !== null) {
        const src = rawColors as Record<string, unknown>;
        for (const k of Object.keys(defaultCustomColors) as (keyof CustomColors)[]) {
            const v = src[k];
            if (v === null || v === undefined) { cc[k] = null; }
            else if (isHex(v)) { cc[k] = v; }
        }
    }
    return cc;
}

/** Parse and validate a raw JSON object as SkinPackage (or legacy AudioThemePackage).
 *  Returns the package or throws a descriptive error string. */
export function parseSkinPackage(raw: unknown): SkinPackage {
    if (typeof raw !== 'object' || raw === null) throw new Error('Not a JSON object');
    const r = raw as Record<string, unknown>;

    if (r.version !== AUDIOTHEME_VERSION && r.version !== AUDIOSKIN_VERSION) {
        throw new Error(`Unsupported version: ${r.version}`);
    }
    if (typeof r.name !== 'string' || !r.name.trim()) throw new Error('Missing name');
    if (!isHex(r.accentColor)) throw new Error('Invalid accentColor');
    if (r.mode !== undefined && !VALID_MODES.includes(r.mode as ThemeMode)) throw new Error('Invalid mode');

    // customColors — all keys optional null or hex
    const cc = parseCustomColorsHelper(r.customColors);

    // background
    const bg: BackgroundConfig = { ...defaultBackground };
    if (typeof r.background === 'object' && r.background !== null) {
        const b = r.background as Record<string, unknown>;
        if (!VALID_BG_TYPES.includes(b.type as BackgroundType)) throw new Error('Invalid background.type');
        bg.type = b.type as BackgroundType;
        // strip paths — image/video value cannot travel cross-machine
        bg.value = (bg.type === 'image' || bg.type === 'video') ? '' : (typeof b.value === 'string' ? b.value : '');
        // if value is empty for image/video, downgrade to none
        if ((bg.type === 'image' || bg.type === 'video') && !bg.value) bg.type = 'none';
        bg.opacity = typeof b.opacity === 'number' ? Math.min(1, Math.max(0, b.opacity)) : 1;
        bg.blur = typeof b.blur === 'number' ? Math.min(40, Math.max(0, b.blur)) : 0;
        bg.fixed = typeof b.fixed === 'boolean' ? b.fixed : false;
    }

    // animation
    const anim: AnimationConfig = { ...defaultAnimation };
    if (typeof r.animation === 'object' && r.animation !== null) {
        const a = r.animation as Record<string, unknown>;
        anim.reducedMotion = typeof a.reducedMotion === 'boolean' ? a.reducedMotion : false;
        if (VALID_TRANSITIONS.includes(a.pageTransition as PageTransition)) anim.pageTransition = a.pageTransition as PageTransition;
        if (VALID_VIZ.includes(a.playerVisualization as VisualizationMode)) anim.playerVisualization = a.playerVisualization as VisualizationMode;
        anim.hoverScale = typeof a.hoverScale === 'boolean' ? a.hoverScale : true;
        anim.accentPulse = typeof a.accentPulse === 'boolean' ? a.accentPulse : true;
        if (VALID_SPEEDS.includes(a.transitionSpeed as TransitionSpeed)) anim.transitionSpeed = a.transitionSpeed as TransitionSpeed;
    }

    const customJs = typeof r.customJs === 'string' && r.customJs.trim() ? r.customJs : undefined;
    const customCss = typeof r.customCss === 'string' && r.customCss.trim() ? r.customCss : undefined;

    // optional portable typography
    let typography: Partial<TypographyConfig> | undefined;
    if (typeof r.typography === 'object' && r.typography !== null) {
        const t = r.typography as Record<string, unknown>;
        const parsedTypo: Partial<TypographyConfig> = {};
        if (VALID_FONT_PRESETS.includes(t.uiFont as FontPresetId) && t.uiFont !== 'custom') {
            parsedTypo.uiFont = t.uiFont as FontPresetId;
        }
        if (t.lyricsFont === 'inherit' || (VALID_FONT_PRESETS.includes(t.lyricsFont as FontPresetId) && t.lyricsFont !== 'custom')) {
            parsedTypo.lyricsFont = t.lyricsFont as TypographyConfig['lyricsFont'];
        }
        if (typeof t.fontScale === 'number' && Number.isFinite(t.fontScale)) {
            parsedTypo.fontScale = Math.min(1.2, Math.max(0.85, t.fontScale));
        }
        if (typeof t.lyricsScale === 'number' && Number.isFinite(t.lyricsScale)) {
            parsedTypo.lyricsScale = Math.min(1.35, Math.max(0.8, t.lyricsScale));
        }
        if (VALID_LETTER_SPACING.includes(t.letterSpacing as LetterSpacingPreset)) {
            parsedTypo.letterSpacing = t.letterSpacing as LetterSpacingPreset;
        }
        if (Object.keys(parsedTypo).length > 0) typography = parsedTypo;
    }

    // optional portable surface tokens
    let surface: Partial<SurfaceConfig> | undefined;
    if (typeof r.surface === 'object' && r.surface !== null) {
        const s = r.surface as Record<string, unknown>;
        const parsedSurface: Partial<SurfaceConfig> = {};
        if (VALID_CORNERS.includes(s.cornerStyle as CornerStyle)) parsedSurface.cornerStyle = s.cornerStyle as CornerStyle;
        if (VALID_DENSITIES.includes(s.density as UiDensity)) parsedSurface.density = s.density as UiDensity;
        if (typeof s.glassIntensity === 'number' && Number.isFinite(s.glassIntensity)) {
            parsedSurface.glassIntensity = Math.min(100, Math.max(0, Math.round(s.glassIntensity)));
        }
        if (VALID_COVER_SHAPES.includes(s.coverShape as CoverShape)) parsedSurface.coverShape = s.coverShape as CoverShape;
        if (VALID_GRID_DENSITIES.includes(s.gridDensity as GridDensity)) parsedSurface.gridDensity = s.gridDensity as GridDensity;
        if (Object.keys(parsedSurface).length > 0) surface = parsedSurface;
    }

    // Multi-scheme parsing (Spicetify-style)
    const schemes: Record<string, SkinScheme> = {};
    if (typeof r.schemes === 'object' && r.schemes !== null) {
        for (const [k, s] of Object.entries(r.schemes as Record<string, any>)) {
            if (s && typeof s === 'object') {
                schemes[k] = {
                    name: typeof s.name === 'string' ? s.name : k,
                    mode: VALID_MODES.includes(s.mode) ? s.mode : 'dark',
                    accentColor: isHex(s.accentColor) ? s.accentColor : (r.accentColor as string),
                    customColors: parseCustomColorsHelper(s.customColors),
                };
            }
        }
    }

    let activeScheme = typeof r.activeScheme === 'string' && schemes[r.activeScheme] ? r.activeScheme : undefined;
    if (!activeScheme && Object.keys(schemes).length > 0) {
        activeScheme = Object.keys(schemes)[0];
    }

    if (!activeScheme) {
        activeScheme = 'Default';
        schemes[activeScheme] = {
            name: activeScheme,
            mode: (r.mode as ThemeMode) || 'dark',
            accentColor: r.accentColor as string,
            customColors: cc,
        };
    }

    return {
        version: r.version === AUDIOSKIN_VERSION ? AUDIOSKIN_VERSION : AUDIOTHEME_VERSION,
        name: (r.name as string).trim(),
        author: typeof r.author === 'string' ? r.author.trim() : undefined,
        description: typeof r.description === 'string' ? r.description.trim() : undefined,
        accentColor: r.accentColor as string,
        mode: r.mode as ThemeMode | undefined,
        customColors: cc,
        background: bg,
        animation: anim,
        typography,
        surface,
        customJs,
        customCss,
        activeScheme,
        schemes,
    };
}

/** Legacy alias for parseSkinPackage */
export function parseThemePackage(raw: unknown): AudioThemePackage {
    return parseSkinPackage(raw);
}

/** Serialize current theme/skin state to a SkinPackage object */
export function exportSkinPackage(state: ThemeState, name: string, author?: string, description?: string): SkinPackage {
    const bg = { ...state.background };
    // strip machine-local paths
    if (bg.type === 'image' || bg.type === 'video') {
        bg.type = 'none';
        bg.value = '';
    }

    const schemes: Record<string, SkinScheme> = state.schemes ? { ...state.schemes } : {};
    const activeSchemeName = state.activeScheme || 'Default';
    schemes[activeSchemeName] = {
        name: activeSchemeName,
        mode: state.mode,
        accentColor: state.accentColor,
        customColors: { ...state.customColors },
    };

    const portableTypography: Partial<TypographyConfig> = {
        uiFont: state.typography.uiFont === 'custom' ? 'inter' : state.typography.uiFont,
        lyricsFont: state.typography.lyricsFont === 'custom' ? 'inherit' : state.typography.lyricsFont,
        fontScale: state.typography.fontScale,
        lyricsScale: state.typography.lyricsScale,
        letterSpacing: state.typography.letterSpacing,
    };

    return {
        version: AUDIOSKIN_VERSION,
        name: name.trim() || state.skinName || 'My Skin',
        author: author?.trim() || state.skinAuthor || undefined,
        description: description?.trim() || state.skinDescription || undefined,
        accentColor: state.accentColor,
        mode: state.mode,
        customColors: { ...state.customColors },
        background: bg,
        animation: { ...state.animation },
        typography: portableTypography,
        surface: { ...state.surface },
        customJs: state.customJs,
        customCss: state.customCss || undefined,
        activeScheme: activeSchemeName,
        schemes,
    };
}

/** Legacy alias for exportSkinPackage */
export function exportThemePackage(state: ThemeState, name: string, author?: string, description?: string): AudioThemePackage {
    return exportSkinPackage(state, name, author, description);
}

// Normalize any hex to 6-char #RRGGBB (strips alpha if 8-char)
function hex6(hex: string): string {
    return '#' + hex.replace('#', '').slice(0, 6);
}

// Lighten a color for hover state
function lightenColor(hex: string, percent: number): string {
    const num = parseInt(hex6(hex).replace('#', ''), 16);
    const amt = Math.round(2.55 * percent);
    const R = Math.min(255, (num >> 16) + amt);
    const G = Math.min(255, ((num >> 8) & 0x00FF) + amt);
    const B = Math.min(255, (num & 0x0000FF) + amt);
    return `#${(1 << 24 | R << 16 | G << 8 | B).toString(16).slice(1)}`;
}

// Darken a color
function darkenColor(hex: string, percent: number): string {
    const num = parseInt(hex6(hex).replace('#', ''), 16);
    const amt = Math.round(2.55 * percent);
    const R = Math.max(0, (num >> 16) - amt);
    const G = Math.max(0, ((num >> 8) & 0x00FF) - amt);
    const B = Math.max(0, (num & 0x0000FF) - amt);
    return `#${(1 << 24 | R << 16 | G << 8 | B).toString(16).slice(1)}`;
}

// Pick white or black text based on background/accent luminance (WCAG relative luminance)
// 0.34 keeps white icons crisp on mid-saturated accents (Blue, Pink, Red, Orange)
// while switching to black on bright/light accents (Green, Teal, Yellow, pastels, white).
function accentTextColor(hex: string): string {
    const num = parseInt(hex6(hex).replace('#', ''), 16);
    const r = (num >> 16) / 255;
    const g = ((num >> 8) & 0xff) / 255;
    const b = (num & 0xff) / 255;
    const toLinear = (c: number) => c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
    const L = 0.2126 * toLinear(r) + 0.7152 * toLinear(g) + 0.0722 * toLinear(b);
    return L > 0.34 ? '#000000' : '#ffffff';
}

// max relative luminance for the art driven player bar color (0 to 1)
const PLAYER_ART_MAX_LUMINANCE = 0.22;

// scales a color toward black in linear space until luminance <= max
// keeps hue, only dims
function capLuminance(hex: string, max: number): string {
    const num = parseInt(hex6(hex).replace('#', ''), 16);
    const toLinear = (c: number) => c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
    const toSrgb = (c: number) => c <= 0.0031308 ? c * 12.92 : 1.055 * Math.pow(c, 1 / 2.4) - 0.055;
    const r = toLinear((num >> 16) / 255);
    const g = toLinear(((num >> 8) & 0xff) / 255);
    const b = toLinear((num & 0xff) / 255);
    const L = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if (L <= max) return hex;
    const k = max / L;
    const out = [r, g, b]
        .map(c => Math.round(Math.min(1, toSrgb(c * k)) * 255).toString(16).padStart(2, '0'))
        .join('');
    return '#' + out;
}

// player bar text + button tint
// dark text (light bg) => grey button fill so contrast shifts gradually
function applyPlayerText(root: HTMLElement, bg: string): void {
    const text = accentTextColor(bg);
    const dark = text === '#000000';
    root.style.setProperty('--text-on-player', text);
    root.style.setProperty('--player-btn-bg', dark ? 'rgba(0, 0, 0, 0.12)' : 'transparent');
    root.style.setProperty('--player-btn-bg-hover', dark ? 'rgba(0, 0, 0, 0.22)' : 'rgba(255, 255, 255, 0.1)');
}

// Convert hex to RGB string (r, g, b)
function hexToRgb(hex: string): string {
    const num = parseInt(hex6(hex).replace('#', ''), 16);
    const R = (num >> 16);
    const G = ((num >> 8) & 0x00FF);
    const B = (num & 0x0000FF);
    return `${R}, ${G}, ${B}`;
}

// HSL saturation (0-1) of a hex color
// used to prefer vibrant swatches over plain near-black/near-white/gray backdrops
function hexSaturation(hex: string): number {
    const num = parseInt(hex6(hex).replace('#', ''), 16);
    const r = (num >> 16) / 255;
    const g = ((num >> 8) & 0xff) / 255;
    const b = (num & 0xff) / 255;
    const max = Math.max(r, g, b);
    const min = Math.min(r, g, b);
    const l = (max + min) / 2;
    if (max === min) return 0;
    const d = max - min;
    return l > 0.5 ? d / (2 - max - min) : d / (max + min);
}

/**
 * picks the best candidate from a dominance-ranked cover-art palette to use
 * this walks the palette (already sorted by dominance) and
 * picks the highest-ranked color that both (a) isn't too dark/too light to read text on comfortably, and 
 * (b) has enough saturation to feel like an intentional accent rather than a neutral
 */
export function pickVibrantColor(palette: PaletteColor[]): string | null {
    if (palette.length === 0) return null;

    const inLumRange = (c: PaletteColor) => c.luminance > 0.08 && c.luminance < 0.92;

    // 1. best case: not too dark/light and reasonably saturated
    const vibrant = palette.filter(c => inLumRange(c) && hexSaturation(c.hex) > 0.25);
    if (vibrant.length > 0) return vibrant[0].hex;

    // 2. relax saturation requirement, keep the luminance guard
    const readable = palette.filter(inLumRange);
    if (readable.length > 0) return readable[0].hex;

    // 3. nothing clears the bar (e.g. a monochrome cover)
    // ust use the most dominant color rather than showing nothing
    return palette[0].hex;
}

/** Dark-mode defaults for each custom color slot */
export const darkDefaults: Record<keyof CustomColors, string> = {
    bgBase: '#141416',
    bgElevated: '#1a1a1d',
    bgSurface: '#1e1e22',
    bgHighlight: '#2a2a30',
    textPrimary: '#ffffff',
    textSecondary: '#c8c8c8',
    textSubdued: '#8e8e8e',
    borderColor: '#27272c',
    sidebarBg: '#0c0c0d',
    playerBg: '#111113',
};

/** Light-mode defaults for each custom color slot */
export const lightDefaults: Record<keyof CustomColors, string> = {
    bgBase: '#f5f5f5',
    bgElevated: '#ffffff',
    bgSurface: '#e8e8e8',
    bgHighlight: '#d4d4d4',
    textPrimary: '#121212',
    textSecondary: '#333333',
    textSubdued: '#555555',
    borderColor: '#d0d0d0',
    sidebarBg: '#f5f5f5',
    playerBg: '#ffffff',
};

function resolveIsDark(state: ThemeState): boolean {
    return state.mode === 'dark' ||
        (state.mode === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches);
}

/** Update only --player-bg and --text-on-player (used by both applyTheme and art palette updates). */
function applyPlayerBarColor(root: HTMLElement, state: ThemeState, isDark: boolean): string {
    const modeDefaults = isDark ? darkDefaults : lightDefaults;
    const resolvedPlayerBg = state.customColors.playerBg ?? modeDefaults.playerBg;
    root.style.setProperty('--player-bg', resolvedPlayerBg);
    applyPlayerText(root, resolvedPlayerBg);

    // art-driven player bar: overrides the resolved color above
    // (but never the user's saved customColors.playerBg preference)
    // with a vibrant pick from the current track's cover art palette
    if (state.matchPlayerToArt) {
        const picked = pickVibrantColor(get(albumPalette));
        const artColor = picked ? capLuminance(picked, PLAYER_ART_MAX_LUMINANCE) : null;
        if (artColor) {
            root.style.setProperty('--player-bg', artColor);
            applyPlayerText(root, artColor);
        }
    }

    return resolvedPlayerBg;
}

// Apply theme to CSS variables
export function applyTheme(state: ThemeState): void {
    if (typeof document === 'undefined') return;

    const root = document.documentElement;
    const isDark = resolveIsDark(state);

    const modeDefaults = isDark ? darkDefaults : lightDefaults;
    const c = state.customColors;

    // Background tokens — go transparent when a bg layer is active so it shows through
    const hasBgLayer = state.background.type !== 'none';
    root.style.setProperty('--bg-base', hasBgLayer ? 'transparent' : (c.bgBase ?? modeDefaults.bgBase));
    root.style.setProperty('--bg-elevated', c.bgElevated ?? modeDefaults.bgElevated);
    root.style.setProperty('--bg-surface', c.bgSurface ?? modeDefaults.bgSurface);
    root.style.setProperty('--bg-highlight', c.bgHighlight ?? modeDefaults.bgHighlight);
    root.style.setProperty('--bg-press', isDark ? '#535353' : '#c0c0c0');

    // Sidebar / player slots (fall back to bg-elevated if not set)
    root.style.setProperty('--sidebar-bg', c.sidebarBg ?? (hasBgLayer ? 'transparent' : modeDefaults.sidebarBg));
    const resolvedPlayerBg = applyPlayerBarColor(root, state, isDark);

    // Text tokens
    root.style.setProperty('--text-primary', c.textPrimary ?? modeDefaults.textPrimary);
    root.style.setProperty('--text-secondary', c.textSecondary ?? modeDefaults.textSecondary);
    root.style.setProperty('--text-subdued', c.textSubdued ?? modeDefaults.textSubdued);
    root.style.setProperty('--text-tertiary', isDark ? '#6a6a6a' : '#888888');

    // Border & status colors
    root.style.setProperty('--border-color', c.borderColor ?? modeDefaults.borderColor);
    const errorColor = isDark ? '#f15e6c' : '#d32f2f';
    root.style.setProperty('--error-color', errorColor);
    root.style.setProperty('--accent-error', errorColor);
    root.style.setProperty('--accent-success', state.accentColor);
    root.style.setProperty('--accent-info', state.accentColor);

    // Accent colors
    root.style.setProperty('--accent-primary', state.accentColor);
    const accentRgb = hexToRgb(state.accentColor);
    root.style.setProperty('--accent-primary-rgb', accentRgb);
    root.style.setProperty('--accent-rgb', accentRgb);
    root.style.setProperty('--accent-hover', lightenColor(state.accentColor, 15));
    root.style.setProperty('--accent-subtle', state.accentColor + '20');
    root.style.setProperty('--text-on-accent', accentTextColor(state.accentColor));

    // Theme attribute for CSS selectors
    root.setAttribute('data-theme', isDark ? 'dark' : 'light');

    // Forward tokens as --skin-* properties for user.css / custom skin stylesheets
    root.style.setProperty('--skin-accent', state.accentColor);
    root.style.setProperty('--skin-accent-hover', lightenColor(state.accentColor, 15));
    root.style.setProperty('--skin-bg-base', hasBgLayer ? 'transparent' : (c.bgBase ?? modeDefaults.bgBase));
    root.style.setProperty('--skin-bg-elevated', c.bgElevated ?? modeDefaults.bgElevated);
    root.style.setProperty('--skin-bg-surface', c.bgSurface ?? modeDefaults.bgSurface);
    root.style.setProperty('--skin-bg-highlight', c.bgHighlight ?? modeDefaults.bgHighlight);
    root.style.setProperty('--skin-text-primary', c.textPrimary ?? modeDefaults.textPrimary);
    root.style.setProperty('--skin-text-secondary', c.textSecondary ?? modeDefaults.textSecondary);
    root.style.setProperty('--skin-text-subdued', c.textSubdued ?? modeDefaults.textSubdued);
    root.style.setProperty('--skin-border', c.borderColor ?? modeDefaults.borderColor);
    root.style.setProperty('--skin-sidebar-bg', c.sidebarBg ?? (hasBgLayer ? 'transparent' : modeDefaults.sidebarBg));
    root.style.setProperty('--skin-player-bg', resolvedPlayerBg);

    // Apply background layer
    applyBackground(state.background);

    // Apply animation CSS vars
    applyAnimationVars(state.animation);

    // Apply typography & surface customization vars
    applyTypographyVars(state.typography);
    applySurfaceVars(state.surface);

    // Apply custom JS overlay effect if allowed
    applyEffect(state.customJs, state.accentColor, state.allowCustomJs);

    // Apply custom CSS (user.css / skin stylesheet)
    applySkinCss(state.customCss);
}

/** Speed multipliers for transition tokens */
const speedMultiplier: Record<TransitionSpeed, number> = {
    slow: 1.8,
    normal: 1,
    fast: 0.5,
};

export function applyAnimationVars(cfg: AnimationConfig): void {
    syncMotionSettings({
        reducedMotion: cfg.reducedMotion,
        pageTransition: cfg.pageTransition,
        transitionSpeed: cfg.transitionSpeed,
    });
    if (typeof document === 'undefined') return;
    const root = document.documentElement;

    const osReduced = typeof window !== 'undefined'
        && typeof window.matchMedia === 'function'
        && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    const isReduced = Boolean(cfg.reducedMotion || osReduced);

    root.setAttribute('data-reduced-motion', isReduced ? 'true' : 'false');
    root.setAttribute('data-transition-speed', cfg.transitionSpeed);

    if (isReduced) {
        root.style.setProperty('--transition-fast', '0ms');
        root.style.setProperty('--transition-normal', '0ms');
        root.style.setProperty('--transition-slow', '0ms');
        root.style.setProperty('--dur-instant', '0ms');
        root.style.setProperty('--dur-enter', '0ms');
        root.style.setProperty('--dur-exit', '0ms');
        root.style.setProperty('--dur-large', '0ms');
    } else {
        const m = speedMultiplier[cfg.transitionSpeed] ?? 1;
        root.style.setProperty('--transition-fast',   `${Math.round(150 * m)}ms var(--ease-apple-sheet)`);
        root.style.setProperty('--transition-normal',  `${Math.round(240 * m)}ms var(--ease-apple-sheet)`);
        root.style.setProperty('--transition-slow',    `${Math.round(380 * m)}ms var(--ease-apple-sheet)`);
        root.style.setProperty('--dur-instant', `${Math.round(100 * m)}ms`);
        root.style.setProperty('--dur-enter', `${Math.round(320 * m)}ms`);
        root.style.setProperty('--dur-exit', `${Math.round(200 * m)}ms`);
        root.style.setProperty('--dur-large', `${Math.round(380 * m)}ms`);
    }

    // Hover scale toggle — components read this and conditionally apply transform
    root.style.setProperty('--hover-scale-enabled', cfg.hoverScale && !isReduced ? '1' : '0');
    // Accent pulse toggle
    root.style.setProperty('--accent-pulse-enabled', cfg.accentPulse && !isReduced ? '1' : '0');
    // Page transition type — read by onNavigate handler & CSS view transitions
    root.setAttribute('data-page-transition', isReduced ? 'none' : cfg.pageTransition);
}

function resolveFontStack(
    preset: FontPresetId,
    customFamily: string | null,
    fallback: string
): string {
    if (preset === 'custom' && customFamily) {
        const safeFamily = customFamily.replace(/["'\\;{}]/g, '');
        if (safeFamily) return `'${safeFamily}', ${fallback}`;
    }
    return FONT_PRESET_STACKS[preset === 'custom' ? 'inter' : preset] ?? fallback;
}

export function applyTypographyVars(cfg: TypographyConfig): void {
    if (typeof document === 'undefined') return;
    const root = document.documentElement;
    const merged = { ...defaultTypography, ...cfg };

    const uiStack = resolveFontStack(merged.uiFont, merged.customUiFontFamily, FONT_PRESET_STACKS.inter);
    const lyricsStack = merged.lyricsFont === 'inherit'
        ? uiStack
        : resolveFontStack(merged.lyricsFont, merged.customLyricsFontFamily, uiStack);
    const monoStack = merged.monoFont === 'custom' && merged.customMonoFontFamily
        ? resolveFontStack('custom', merged.customMonoFontFamily, FONT_PRESET_STACKS.mono)
        : FONT_PRESET_STACKS.mono;

    const spacingMap: Record<LetterSpacingPreset, string> = {
        tight: '-0.015em',
        normal: 'normal',
        wide: '0.025em',
    };

    root.style.setProperty('--font-ui', uiStack);
    root.style.setProperty('--font-lyrics', lyricsStack);
    root.style.setProperty('--font-mono', monoStack);
    root.style.setProperty('--font-scale', String(merged.fontScale));
    root.style.setProperty('--lyrics-scale', String(merged.lyricsScale));
    root.style.setProperty('--font-letter-spacing', spacingMap[merged.letterSpacing] ?? 'normal');

    root.style.setProperty('--skin-font-ui', uiStack);
    root.style.setProperty('--skin-font-lyrics', lyricsStack);
}

export function applySurfaceVars(cfg: SurfaceConfig): void {
    if (typeof document === 'undefined') return;
    const root = document.documentElement;
    const merged = { ...defaultSurface, ...cfg };

    const radiusMap: Record<CornerStyle, { xs: string; sm: string; md: string; lg: string; xl: string }> = {
        sharp: { xs: '0px', sm: '2px', md: '3px', lg: '4px', xl: '6px' },
        rounded: { xs: '2px', sm: '4px', md: '8px', lg: '12px', xl: '16px' },
        pill: { xs: '4px', sm: '10px', md: '14px', lg: '20px', xl: '26px' },
    };
    const r = radiusMap[merged.cornerStyle] ?? radiusMap.rounded;
    root.style.setProperty('--radius-xs', r.xs);
    root.style.setProperty('--radius-sm', r.sm);
    root.style.setProperty('--radius-md', r.md);
    root.style.setProperty('--radius-lg', r.lg);
    root.style.setProperty('--radius-xl', r.xl);
    root.setAttribute('data-corners', merged.cornerStyle);

    const densityMap: Record<UiDensity, { xs: string; sm: string; md: string; lg: string; xl: string; scale: string }> = {
        compact: { xs: '3px', sm: '6px', md: '12px', lg: '18px', xl: '24px', scale: '0.88' },
        comfortable: { xs: '4px', sm: '8px', md: '16px', lg: '24px', xl: '32px', scale: '1' },
        spacious: { xs: '6px', sm: '11px', md: '20px', lg: '30px', xl: '40px', scale: '1.14' },
    };
    const d = densityMap[merged.density] ?? densityMap.comfortable;
    root.style.setProperty('--spacing-xs', d.xs);
    root.style.setProperty('--spacing-sm', d.sm);
    root.style.setProperty('--spacing-md', d.md);
    root.style.setProperty('--spacing-lg', d.lg);
    root.style.setProperty('--spacing-xl', d.xl);
    root.style.setProperty('--density-scale', d.scale);
    root.setAttribute('data-density', merged.density);

    const blurPx = Math.round((merged.glassIntensity / 100) * 28);
    root.style.setProperty('--glass-blur', `${blurPx}px`);
    root.style.setProperty('--glass-intensity', String(merged.glassIntensity / 100));
    root.style.setProperty('--chrome-blur', blurPx > 0 ? `blur(${blurPx}px) saturate(160%)` : 'none');

    const coverRadiusMap: Record<CoverShape, string> = {
        square: '0px',
        rounded: r.md,
        circle: '50%',
        vinyl: '50%',
    };
    root.style.setProperty('--cover-radius', coverRadiusMap[merged.coverShape] ?? r.md);
    root.setAttribute('data-cover-shape', merged.coverShape);
    root.setAttribute('data-grid-density', merged.gridDensity);
}

/** Blob URL cache for image/video backgrounds (revoked on change) */
let _bgBlobUrl: string | null = null;
let _pendingBg: BackgroundConfig | null = null;
let _bgRetryRaf: number | null = null;

export function applyBackground(bg: BackgroundConfig): void {
    if (typeof document === 'undefined') return;

    _pendingBg = bg;
    const layer = document.getElementById('audion-bg-layer') as HTMLElement | null;
    if (!layer) {
        if (typeof window !== 'undefined' && !_bgRetryRaf) {
            _bgRetryRaf = requestAnimationFrame(() => {
                _bgRetryRaf = null;
                if (_pendingBg) applyBackground(_pendingBg);
            });
        }
        return;
    }
    if (_bgRetryRaf) {
        cancelAnimationFrame(_bgRetryRaf);
        _bgRetryRaf = null;
    }

    // Revoke previous blob if we're changing away from it
    if (_bgBlobUrl && bg.type !== 'image' && bg.type !== 'video') {
        URL.revokeObjectURL(_bgBlobUrl);
        _bgBlobUrl = null;
    }

    // background-attachment:fixed is broken on iOS WebKit — always use scroll there
    const isIos = typeof navigator !== 'undefined' &&
        /iPad|iPhone|iPod/.test(navigator.userAgent) && !(window as any).MSStream;
    const useFixed = bg.fixed && !isIos;

    layer.style.opacity = String(bg.opacity);
    layer.style.backdropFilter = bg.blur > 0 ? `blur(${bg.blur}px)` : '';
    layer.style.backgroundAttachment = useFixed ? 'fixed' : 'scroll';

    // Clear video if switching away
    const video = layer.querySelector('video');
    if (video && bg.type !== 'video') {
        video.src = '';
        video.style.display = 'none';
    }

    switch (bg.type) {
        case 'none':
            layer.style.background = 'none';
            layer.style.display = 'none';
            break;

        case 'color':
            layer.style.display = 'block';
            layer.style.background = bg.value;
            layer.style.backgroundSize = '';
            break;

        case 'gradient':
            layer.style.display = 'block';
            layer.style.background = bg.value;
            layer.style.backgroundSize = '';
            break;

        case 'image':
            layer.style.display = 'block';
            // value is either a blob: URL (already resolved) or a file path
            // file paths get resolved to blob URLs by the UI before calling setBackground
            layer.style.background = `url("${bg.value}") center/cover no-repeat`;
            layer.style.backgroundAttachment = bg.fixed ? 'fixed' : 'scroll';
            break;

        case 'video': {
            layer.style.display = 'block';
            layer.style.background = 'none';
            let vid = layer.querySelector('video') as HTMLVideoElement | null;
            if (!vid) {
                vid = document.createElement('video');
                vid.autoplay = true;
                vid.loop = true;
                vid.muted = true;
                vid.playsInline = true;
                vid.style.cssText = 'position:absolute;inset:0;width:100%;height:100%;object-fit:cover;';
                layer.appendChild(vid);
            }
            vid.style.display = 'block';
            if (vid.src !== bg.value) {
                vid.src = bg.value;
                // iOS blocks autoplay attr — call play() explicitly after src set
                vid.load();
                vid.play().catch(() => {/* blocked by browser policy, ok */});
            }
            break;
        }
    }
}

// Derived store for current theme mode
export const isDarkMode = derived(theme, $theme => {
    if ($theme.mode === 'system') {
        if (typeof window === 'undefined') return true;
        return window.matchMedia('(prefers-color-scheme: dark)').matches;
    }
    return $theme.mode === 'dark';
});

// Global state for Skin Studio modal
export const isSkinStudioOpen = writable<boolean>(false);
export function openSkinStudio() {
    isSkinStudioOpen.set(true);
}
export function closeSkinStudio() {
    isSkinStudioOpen.set(false);
}

// keep the art-driven player bar in sync as tracks (and their extracted
// palettes) change
//
// NOTE: keep this at the very end of the module
// matchPlayerToArt can already be true
// it reads darkDefaults/lightDefaults, which are consts declared further down this file, so running it any earlier throws
albumPalette.subscribe(() => {
    if (typeof document === 'undefined') return;
    const state = get(theme);
    if (state.matchPlayerToArt) {
        applyPlayerBarColor(document.documentElement, state, resolveIsDark(state));
    }
});
