import { writable } from 'svelte/store';

const STORAGE_KEY = 'audion_fullscreen_layout_v1';

export type FullscreenBlockId =
    | 'artwork'
    | 'trackInfo'
    | 'qualityRating'
    | 'scrubber'
    | 'controls'
    | 'actions'
    | 'lyricsPreview';

export interface FullscreenBlockItem {
    id: FullscreenBlockId;
    visible: boolean;
}

export type DesktopPaneOrder = 'player-left' | 'player-right' | 'centered';
export type ArtworkSize = 'small' | 'medium' | 'large';
export type ContentAlign = 'left' | 'center';
export type MobileDockPlacement = 'bottom' | 'header';
export type FullscreenPresetId = 'default' | 'artwork-focus' | 'lyrics-focus' | 'thumb-first' | 'custom';

export interface FullscreenLayoutState {
    preset: FullscreenPresetId;
    desktopPaneOrder: DesktopPaneOrder;
    desktopAlignment: ContentAlign;
    desktopArtworkSize: ArtworkSize;
    desktopBlocks: FullscreenBlockItem[];
    mobileAlignment: ContentAlign;
    mobileArtworkSize: ArtworkSize;
    mobileDockPlacement: MobileDockPlacement;
    mobileBlocks: FullscreenBlockItem[];
}

export const FULLSCREEN_BLOCK_META: Record<FullscreenBlockId, { label: string; hint: string }> = {
    artwork: { label: 'Album Artwork', hint: 'Cover image and swipe-to-skip gestures' },
    trackInfo: { label: 'Track Info', hint: 'Title, artist links, album, and like button' },
    qualityRating: { label: 'Quality & Rating', hint: 'Audio format badge and 1–5 star rating' },
    actions: { label: 'Quick Actions', hint: 'Like, add to playlist, more, and Connect' },
    scrubber: { label: 'Progress Scrubber', hint: 'Seek bar, buffer track, and timestamps' },
    controls: { label: 'Playback Controls', hint: 'Shuffle, previous, play/pause, next, repeat, and volume' },
    lyricsPreview: { label: 'Lyrics Preview', hint: 'Compact framed 3-line synced lyrics card' },
};

export const DEFAULT_DESKTOP_BLOCKS: FullscreenBlockItem[] = [
    { id: 'artwork', visible: true },
    { id: 'trackInfo', visible: true },
    { id: 'qualityRating', visible: true },
    { id: 'actions', visible: true },
    { id: 'scrubber', visible: true },
    { id: 'controls', visible: true },
    { id: 'lyricsPreview', visible: false },
];

export const DEFAULT_MOBILE_BLOCKS: FullscreenBlockItem[] = [
    { id: 'artwork', visible: true },
    { id: 'trackInfo', visible: true },
    { id: 'qualityRating', visible: true },
    { id: 'scrubber', visible: true },
    { id: 'controls', visible: true },
    { id: 'lyricsPreview', visible: true },
];

export function createDefaultFullscreenLayout(): FullscreenLayoutState {
    return {
        preset: 'default',
        desktopPaneOrder: 'player-left',
        desktopAlignment: 'center',
        desktopArtworkSize: 'medium',
        desktopBlocks: DEFAULT_DESKTOP_BLOCKS.map((b) => ({ ...b })),
        mobileAlignment: 'left',
        mobileArtworkSize: 'medium',
        mobileDockPlacement: 'bottom',
        mobileBlocks: DEFAULT_MOBILE_BLOCKS.map((b) => ({ ...b })),
    };
}

export const FULLSCREEN_PRESETS: Record<Exclude<FullscreenPresetId, 'custom'>, Omit<FullscreenLayoutState, 'preset'>> = {
    default: {
        desktopPaneOrder: 'player-left',
        desktopAlignment: 'center',
        desktopArtworkSize: 'medium',
        desktopBlocks: DEFAULT_DESKTOP_BLOCKS.map((b) => ({ ...b })),
        mobileAlignment: 'left',
        mobileArtworkSize: 'medium',
        mobileDockPlacement: 'bottom',
        mobileBlocks: DEFAULT_MOBILE_BLOCKS.map((b) => ({ ...b })),
    },
    'artwork-focus': {
        desktopPaneOrder: 'centered',
        desktopAlignment: 'center',
        desktopArtworkSize: 'large',
        desktopBlocks: [
            { id: 'artwork', visible: true },
            { id: 'trackInfo', visible: true },
            { id: 'scrubber', visible: true },
            { id: 'controls', visible: true },
            { id: 'actions', visible: true },
            { id: 'qualityRating', visible: false },
            { id: 'lyricsPreview', visible: false },
        ],
        mobileAlignment: 'center',
        mobileArtworkSize: 'large',
        mobileDockPlacement: 'header',
        mobileBlocks: [
            { id: 'artwork', visible: true },
            { id: 'trackInfo', visible: true },
            { id: 'scrubber', visible: true },
            { id: 'controls', visible: true },
            { id: 'qualityRating', visible: false },
            { id: 'lyricsPreview', visible: false },
        ],
    },
    'lyrics-focus': {
        desktopPaneOrder: 'player-right',
        desktopAlignment: 'left',
        desktopArtworkSize: 'small',
        desktopBlocks: [
            { id: 'artwork', visible: true },
            { id: 'trackInfo', visible: true },
            { id: 'qualityRating', visible: true },
            { id: 'scrubber', visible: true },
            { id: 'controls', visible: true },
            { id: 'actions', visible: true },
            { id: 'lyricsPreview', visible: false },
        ],
        mobileAlignment: 'left',
        mobileArtworkSize: 'small',
        mobileDockPlacement: 'bottom',
        mobileBlocks: [
            { id: 'trackInfo', visible: true },
            { id: 'artwork', visible: true },
            { id: 'lyricsPreview', visible: true },
            { id: 'scrubber', visible: true },
            { id: 'controls', visible: true },
            { id: 'qualityRating', visible: true },
        ],
    },
    'thumb-first': {
        desktopPaneOrder: 'player-left',
        desktopAlignment: 'left',
        desktopArtworkSize: 'medium',
        desktopBlocks: [
            { id: 'artwork', visible: true },
            { id: 'trackInfo', visible: true },
            { id: 'qualityRating', visible: true },
            { id: 'controls', visible: true },
            { id: 'scrubber', visible: true },
            { id: 'actions', visible: true },
            { id: 'lyricsPreview', visible: false },
        ],
        mobileAlignment: 'left',
        mobileArtworkSize: 'medium',
        mobileDockPlacement: 'bottom',
        mobileBlocks: [
            { id: 'artwork', visible: true },
            { id: 'trackInfo', visible: true },
            { id: 'qualityRating', visible: true },
            { id: 'lyricsPreview', visible: true },
            { id: 'controls', visible: true },
            { id: 'scrubber', visible: true },
        ],
    },
};

function mergeBlockList(
    raw: unknown,
    defaults: FullscreenBlockItem[]
): FullscreenBlockItem[] {
    const validIds = new Set(defaults.map((d) => d.id));
    const seen = new Set<FullscreenBlockId>();
    const out: FullscreenBlockItem[] = [];

    if (Array.isArray(raw)) {
        for (const item of raw) {
            if (
                item &&
                typeof item === 'object' &&
                validIds.has((item as any).id) &&
                !seen.has((item as any).id)
            ) {
                const id = (item as any).id as FullscreenBlockId;
                seen.add(id);
                out.push({ id, visible: Boolean((item as any).visible) });
            }
        }
    }

    for (const def of defaults) {
        if (!seen.has(def.id)) {
            out.push({ ...def });
        }
    }

    // Safety guard: controls must remain visible so play/pause is never unreachable
    const controlsItem = out.find((b) => b.id === 'controls');
    if (controlsItem && !controlsItem.visible) {
        controlsItem.visible = true;
    }

    return out;
}

function loadFullscreenLayout(): FullscreenLayoutState {
    const fallback = createDefaultFullscreenLayout();
    if (typeof window === 'undefined') return fallback;
    try {
        const raw = localStorage.getItem(STORAGE_KEY);
        if (!raw) return fallback;
        const parsed = JSON.parse(raw) as Partial<FullscreenLayoutState>;
        const validPanes: DesktopPaneOrder[] = ['player-left', 'player-right', 'centered'];
        const validSizes: ArtworkSize[] = ['small', 'medium', 'large'];
        const validAligns: ContentAlign[] = ['left', 'center'];
        const validDocks: MobileDockPlacement[] = ['bottom', 'header'];
        const validPresets: FullscreenPresetId[] = ['default', 'artwork-focus', 'lyrics-focus', 'thumb-first', 'custom'];

        return {
            preset: validPresets.includes(parsed.preset as FullscreenPresetId) ? parsed.preset! : 'custom',
            desktopPaneOrder: validPanes.includes(parsed.desktopPaneOrder as DesktopPaneOrder) ? parsed.desktopPaneOrder! : fallback.desktopPaneOrder,
            desktopAlignment: validAligns.includes(parsed.desktopAlignment as ContentAlign) ? parsed.desktopAlignment! : fallback.desktopAlignment,
            desktopArtworkSize: validSizes.includes(parsed.desktopArtworkSize as ArtworkSize) ? parsed.desktopArtworkSize! : fallback.desktopArtworkSize,
            desktopBlocks: mergeBlockList(parsed.desktopBlocks, DEFAULT_DESKTOP_BLOCKS),
            mobileAlignment: validAligns.includes(parsed.mobileAlignment as ContentAlign) ? parsed.mobileAlignment! : fallback.mobileAlignment,
            mobileArtworkSize: validSizes.includes(parsed.mobileArtworkSize as ArtworkSize) ? parsed.mobileArtworkSize! : fallback.mobileArtworkSize,
            mobileDockPlacement: validDocks.includes(parsed.mobileDockPlacement as MobileDockPlacement) ? parsed.mobileDockPlacement! : fallback.mobileDockPlacement,
            mobileBlocks: mergeBlockList(parsed.mobileBlocks, DEFAULT_MOBILE_BLOCKS),
        };
    } catch (err) {
        console.warn('[fullscreenLayout] Failed to load state:', err);
        return fallback;
    }
}

function saveFullscreenLayout(state: FullscreenLayoutState): void {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
    } catch (err) {
        console.warn('[fullscreenLayout] Failed to save state:', err);
    }
}

export const fullscreenLayout = writable<FullscreenLayoutState>(loadFullscreenLayout());

fullscreenLayout.subscribe((state) => {
    saveFullscreenLayout(state);
});

export function applyFullscreenPreset(preset: Exclude<FullscreenPresetId, 'custom'>): void {
    const cfg = FULLSCREEN_PRESETS[preset];
    if (!cfg) return;
    fullscreenLayout.set({
        preset,
        desktopPaneOrder: cfg.desktopPaneOrder,
        desktopAlignment: cfg.desktopAlignment,
        desktopArtworkSize: cfg.desktopArtworkSize,
        desktopBlocks: cfg.desktopBlocks.map((b) => ({ ...b })),
        mobileAlignment: cfg.mobileAlignment,
        mobileArtworkSize: cfg.mobileArtworkSize,
        mobileDockPlacement: cfg.mobileDockPlacement,
        mobileBlocks: cfg.mobileBlocks.map((b) => ({ ...b })),
    });
}

export function resetFullscreenLayout(): void {
    applyFullscreenPreset('default');
}

export function setDesktopPaneOrder(order: DesktopPaneOrder): void {
    fullscreenLayout.update((s) => ({ ...s, preset: 'custom', desktopPaneOrder: order }));
}

export function setDesktopAlignment(align: ContentAlign): void {
    fullscreenLayout.update((s) => ({ ...s, preset: 'custom', desktopAlignment: align }));
}

export function setMobileAlignment(align: ContentAlign): void {
    fullscreenLayout.update((s) => ({ ...s, preset: 'custom', mobileAlignment: align }));
}

export function setArtworkSize(target: 'desktop' | 'mobile', size: ArtworkSize): void {
    fullscreenLayout.update((s) =>
        target === 'desktop'
            ? { ...s, preset: 'custom', desktopArtworkSize: size }
            : { ...s, preset: 'custom', mobileArtworkSize: size }
    );
}

export function setMobileDockPlacement(placement: MobileDockPlacement): void {
    fullscreenLayout.update((s) => ({ ...s, preset: 'custom', mobileDockPlacement: placement }));
}

export function setFullscreenBlocks(
    target: 'desktop' | 'mobile',
    blocks: FullscreenBlockItem[]
): void {
    const defaults = target === 'desktop' ? DEFAULT_DESKTOP_BLOCKS : DEFAULT_MOBILE_BLOCKS;
    const merged = mergeBlockList(blocks, defaults);
    fullscreenLayout.update((s) =>
        target === 'desktop'
            ? { ...s, preset: 'custom', desktopBlocks: merged }
            : { ...s, preset: 'custom', mobileBlocks: merged }
    );
}

export function reorderFullscreenBlock(
    target: 'desktop' | 'mobile',
    fromIndex: number,
    toIndex: number
): void {
    fullscreenLayout.update((s) => {
        const list = [...(target === 'desktop' ? s.desktopBlocks : s.mobileBlocks)];
        if (fromIndex < 0 || fromIndex >= list.length || toIndex < 0 || toIndex >= list.length) {
            return s;
        }
        const [moved] = list.splice(fromIndex, 1);
        list.splice(toIndex, 0, moved);
        return target === 'desktop'
            ? { ...s, preset: 'custom', desktopBlocks: list }
            : { ...s, preset: 'custom', mobileBlocks: list };
    });
}

export function toggleFullscreenBlock(
    target: 'desktop' | 'mobile',
    id: FullscreenBlockId
): void {
    if (id === 'controls') return; // Always keep playback controls accessible
    fullscreenLayout.update((s) => {
        const key = target === 'desktop' ? 'desktopBlocks' : 'mobileBlocks';
        const list = s[key].map((b) => (b.id === id ? { ...b, visible: !b.visible } : b));
        return { ...s, preset: 'custom', [key]: list };
    });
}
