// Plugin Context Menu Registry
// Allows plugins with the 'ui:contextmenu' permission to register data-driven
// actions on track, album, artist, playlist, and liked-songs context menus
// across both desktop (popover) and mobile (bottom sheet).

import { get } from 'svelte/store';
import type { Track, Album } from '$lib/api/tauri';
import type { ContextMenuItem } from '$lib/stores/ui';
import { addToast } from '$lib/stores/toast';
import { isMobile } from '$lib/stores/mobile';

export type PluginMenuTarget = 'track' | 'album' | 'artist' | 'playlist' | 'liked';

export type PluginMenuSurface =
    | 'library'
    | 'search'
    | 'discover'
    | 'queue'
    | 'player'
    | 'home'
    | 'sidebar';

export interface PluginMenuContext {
    readonly target: PluginMenuTarget;
    readonly track?: Readonly<Track>;
    readonly selectedTracks?: readonly Readonly<Track>[];
    readonly album?: Readonly<Album>;
    readonly artist?: Readonly<{ name: string; id?: number }>;
    readonly playlist?: Readonly<{ id: number; name: string }>;
    readonly getTracks: () => Promise<Track[]>;
    readonly surface: PluginMenuSurface;
    readonly isMobile: boolean;
}

export interface PluginContextMenuSubItem {
    label: string;
    icon?: string;
    disabled?: boolean;
    danger?: boolean;
    action: (ctx: PluginMenuContext) => void | Promise<void>;
}

export interface PluginContextMenuItemOptions {
    target: PluginMenuTarget | PluginMenuTarget[];
    id: string;
    label: string;
    icon?: string;
    priority?: number;
    danger?: boolean;
    disabled?: boolean;
    /** When true, item remains visible when selectedTracks.length > 1 (default: false) */
    multi?: boolean;
    /** Restrict visibility to specific UI surfaces (omit to show on all surfaces) */
    surfaces?: PluginMenuSurface[];
    /** Synchronous predicate; return false to hide this item for the clicked entity */
    when?: (ctx: PluginMenuContext) => boolean;
    /** Callback invoked when the user activates this menu item */
    action?: (ctx: PluginMenuContext) => void | Promise<void>;
    /** Synchronous submenu builder (1 level deep) */
    submenu?: (ctx: PluginMenuContext) => PluginContextMenuSubItem[];
}

export interface RegisteredPluginMenuItem {
    pluginName: string;
    id: string;
    targets: PluginMenuTarget[];
    label: string;
    icon?: string;
    priority: number;
    danger?: boolean;
    disabled?: boolean;
    multi: boolean;
    surfaces?: PluginMenuSurface[];
    when?: (ctx: PluginMenuContext) => boolean;
    action?: (ctx: PluginMenuContext) => void | Promise<void>;
    submenu?: (ctx: PluginMenuContext) => PluginContextMenuSubItem[];
}

export interface PluginMenuMergeInput {
    track?: Track;
    selectedTracks?: Track[];
    album?: Album;
    artist?: { name: string; id?: number };
    playlist?: { id: number; name: string };
    getTracks: () => Promise<Track[]>;
    surface: PluginMenuSurface;
    isMobile?: boolean;
}

const VALID_TARGETS = new Set<PluginMenuTarget>(['track', 'album', 'artist', 'playlist', 'liked']);
const INLINE_ITEM_THRESHOLD = 3;
const MAX_TOP_LEVEL_GROUPED_ITEMS = 5;
const SEP: ContextMenuItem = { type: 'separator' };

function freezeShallow<T extends object>(value: T): Readonly<T> {
    return Object.freeze({ ...value });
}

function freezeContext(target: PluginMenuTarget, input: PluginMenuMergeInput): PluginMenuContext {
    let mobile = false;
    if (typeof input.isMobile === 'boolean') {
        mobile = input.isMobile;
    } else {
        try {
            mobile = Boolean(get(isMobile));
        } catch {
            mobile = false;
        }
    }

    const ctx: {
        target: PluginMenuTarget;
        track?: Readonly<Track>;
        selectedTracks?: readonly Readonly<Track>[];
        album?: Readonly<Album>;
        artist?: Readonly<{ name: string; id?: number }>;
        playlist?: Readonly<{ id: number; name: string }>;
        getTracks: () => Promise<Track[]>;
        surface: PluginMenuSurface;
        isMobile: boolean;
    } = {
        target,
        getTracks: async () => {
            const tracks = await input.getTracks();
            return Array.isArray(tracks) ? tracks.map((t) => ({ ...t })) : [];
        },
        surface: input.surface,
        isMobile: mobile,
    };

    if (input.track) ctx.track = freezeShallow(input.track);
    if (input.selectedTracks) {
        ctx.selectedTracks = Object.freeze(input.selectedTracks.map((t) => freezeShallow(t)));
    }
    if (input.album) ctx.album = freezeShallow(input.album);
    if (input.artist) ctx.artist = freezeShallow({ name: input.artist.name, id: input.artist.id });
    if (input.playlist) ctx.playlist = freezeShallow({ id: input.playlist.id, name: input.playlist.name });

    return Object.freeze(ctx);
}

function runActionSafely(
    pluginName: string,
    itemId: string,
    action: (ctx: PluginMenuContext) => void | Promise<void>,
    ctx: PluginMenuContext,
): void {
    try {
        const result = action(ctx);
        if (result && typeof (result as Promise<unknown>).catch === 'function') {
            (result as Promise<unknown>).catch((err) => {
                console.error(`[PluginContextMenu] ${pluginName}:${itemId} failed:`, err);
                const msg = err instanceof Error ? err.message : String(err);
                addToast(`${pluginName}: ${msg || 'Action failed'}`, 'error');
            });
        }
    } catch (err) {
        console.error(`[PluginContextMenu] ${pluginName}:${itemId} threw:`, err);
        const msg = err instanceof Error ? err.message : String(err);
        addToast(`${pluginName}: ${msg || 'Action failed'}`, 'error');
    }
}

export class PluginContextMenuManager {
    private items: Map<string, RegisteredPluginMenuItem> = new Map();
    private disabledPlugins: Set<string> = new Set();

    private makeKey(pluginName: string, id: string): string {
        return `${pluginName}::${id}`;
    }

    registerItem(pluginName: string, options: PluginContextMenuItemOptions): string | null {
        if (!pluginName || !options || typeof options.id !== 'string' || !options.id.trim()) {
            console.warn(`[PluginContextMenu] Ignoring item with missing id from '${pluginName}'`);
            return null;
        }
        if (typeof options.label !== 'string' || !options.label.trim()) {
            console.warn(`[PluginContextMenu] Ignoring item '${options.id}' with missing label from '${pluginName}'`);
            return null;
        }

        const rawTargets = Array.isArray(options.target) ? options.target : [options.target];
        const targets = [...new Set(rawTargets.filter((t): t is PluginMenuTarget => VALID_TARGETS.has(t)))];
        if (targets.length === 0) {
            console.warn(`[PluginContextMenu] Ignoring item '${options.id}' with no valid targets from '${pluginName}'`);
            return null;
        }

        if (typeof options.action !== 'function' && typeof options.submenu !== 'function') {
            console.warn(`[PluginContextMenu] Ignoring item '${options.id}' without action or submenu from '${pluginName}'`);
            return null;
        }

        const id = options.id.trim();
        const key = this.makeKey(pluginName, id);
        this.items.set(key, {
            pluginName,
            id,
            targets,
            label: options.label.trim(),
            icon: typeof options.icon === 'string' && options.icon.trim() ? options.icon.trim() : undefined,
            priority: typeof options.priority === 'number' && Number.isFinite(options.priority) ? options.priority : 50,
            danger: Boolean(options.danger),
            disabled: Boolean(options.disabled),
            multi: Boolean(options.multi),
            surfaces: Array.isArray(options.surfaces) && options.surfaces.length > 0
                ? [...options.surfaces]
                : undefined,
            when: typeof options.when === 'function' ? options.when : undefined,
            action: typeof options.action === 'function' ? options.action : undefined,
            submenu: typeof options.submenu === 'function' ? options.submenu : undefined,
        });

        return id;
    }

    unregisterItem(pluginName: string, id: string): void {
        if (!pluginName || !id) return;
        this.items.delete(this.makeKey(pluginName, id.trim()));
    }

    removePluginItems(pluginName: string): void {
        const prefix = `${pluginName}::`;
        for (const key of this.items.keys()) {
            if (key.startsWith(prefix)) {
                this.items.delete(key);
            }
        }
        this.disabledPlugins.delete(pluginName);
    }

    setPluginEnabled(pluginName: string, enabled: boolean): void {
        if (enabled) {
            this.disabledPlugins.delete(pluginName);
        } else {
            this.disabledPlugins.add(pluginName);
        }
    }

    getRegisteredPlugins(): string[] {
        const names = new Set<string>();
        for (const item of this.items.values()) {
            names.add(item.pluginName);
        }
        return Array.from(names);
    }

    private toMenuItem(entry: RegisteredPluginMenuItem, ctx: PluginMenuContext): ContextMenuItem | null {
        if (entry.submenu) {
            let subEntries: PluginContextMenuSubItem[] = [];
            try {
                const raw = entry.submenu(ctx);
                if (!Array.isArray(raw)) return null;
                subEntries = raw.filter(
                    (s) => s && typeof s.label === 'string' && s.label.trim() && typeof s.action === 'function',
                );
            } catch (err) {
                console.warn(`[PluginContextMenu] submenu() failed for ${entry.pluginName}:${entry.id}:`, err);
                return null;
            }
            if (subEntries.length === 0) return null;

            return {
                label: entry.label,
                icon: entry.icon,
                disabled: entry.disabled,
                danger: entry.danger,
                submenu: subEntries.map((sub, idx) => ({
                    label: sub.label.trim(),
                    icon: typeof sub.icon === 'string' && sub.icon.trim() ? sub.icon.trim() : undefined,
                    disabled: Boolean(sub.disabled),
                    danger: Boolean(sub.danger),
                    action: () => runActionSafely(entry.pluginName, `${entry.id}#${idx}`, sub.action, ctx),
                })),
            };
        }

        if (!entry.action) return null;
        const actionFn = entry.action;
        return {
            label: entry.label,
            icon: entry.icon,
            disabled: entry.disabled,
            danger: entry.danger,
            action: () => runActionSafely(entry.pluginName, entry.id, actionFn, ctx),
        };
    }

    getMenuItems(target: PluginMenuTarget, input: PluginMenuMergeInput): ContextMenuItem[] {
        if (this.items.size === 0) return [];

        const ctx = freezeContext(target, input);
        const isMultiSelect = Boolean(ctx.selectedTracks && ctx.selectedTracks.length > 1);

        const candidates = Array.from(this.items.values())
            .filter((entry) => {
                if (this.disabledPlugins.has(entry.pluginName)) return false;
                if (!entry.targets.includes(target)) return false;
                if (isMultiSelect && !entry.multi) return false;
                if (entry.surfaces && !entry.surfaces.includes(ctx.surface)) return false;
                if (entry.when) {
                    try {
                        if (!entry.when(ctx)) return false;
                    } catch (err) {
                        console.warn(`[PluginContextMenu] when() failed for ${entry.pluginName}:${entry.id}:`, err);
                        return false;
                    }
                }
                return true;
            })
            .sort((a, b) => {
                if (a.priority !== b.priority) return a.priority - b.priority;
                const byPlugin = a.pluginName.localeCompare(b.pluginName);
                if (byPlugin !== 0) return byPlugin;
                return a.id.localeCompare(b.id);
            });

        if (candidates.length === 0) return [];

        const built: { pluginName: string; item: ContextMenuItem }[] = [];
        for (const entry of candidates) {
            const item = this.toMenuItem(entry, ctx);
            if (item) {
                built.push({ pluginName: entry.pluginName, item });
            }
        }

        if (built.length === 0) return [];

        // Up to 3 total plugin items stay inline under one separator.
        if (built.length <= INLINE_ITEM_THRESHOLD) {
            return built.map((b) => b.item);
        }

        // More than 3 items: group plugins with 2+ items into their own submenu.
        // Single-item plugins remain inline until top-level cap is hit.
        const byPlugin = new Map<string, ContextMenuItem[]>();
        const pluginOrder: string[] = [];
        for (const entry of built) {
            if (!byPlugin.has(entry.pluginName)) {
                byPlugin.set(entry.pluginName, []);
                pluginOrder.push(entry.pluginName);
            }
            byPlugin.get(entry.pluginName)!.push(entry.item);
        }

        const topLevel: ContextMenuItem[] = [];
        const singleItems: ContextMenuItem[] = [];

        for (const pluginName of pluginOrder) {
            const items = byPlugin.get(pluginName)!;
            if (items.length >= 2) {
                // Flatten nested submenus inside a grouped plugin submenu since
                // ContextMenu.svelte supports 1 level of submenu rendering.
                const flatSub: ContextMenuItem[] = [];
                for (const item of items) {
                    if (item.type === 'separator') continue;
                    if (item.submenu && item.submenu.length > 0) {
                        for (const sub of item.submenu) {
                            if (sub.type === 'separator') continue;
                            flatSub.push({
                                ...sub,
                                label: `${item.label}: ${sub.label}`,
                            });
                        }
                    } else {
                        flatSub.push(item);
                    }
                }
                if (flatSub.length > 0) {
                    topLevel.push({
                        label: pluginName,
                        icon: 'plugin',
                        submenu: flatSub,
                    });
                }
            } else {
                singleItems.push(items[0]);
            }
        }

        const availableInline = Math.max(0, MAX_TOP_LEVEL_GROUPED_ITEMS - topLevel.length);
        if (singleItems.length <= availableInline) {
            return [...topLevel, ...singleItems];
        }

        const overflowStart = Math.max(0, availableInline - 1);
        const keptSingles = singleItems.slice(0, overflowStart);
        const overflowSingles = singleItems.slice(overflowStart);

        const flatOverflow: ContextMenuItem[] = [];
        for (const item of overflowSingles) {
            if (item.type === 'separator') continue;
            if (item.submenu && item.submenu.length > 0) {
                for (const sub of item.submenu) {
                    if (sub.type === 'separator') continue;
                    flatOverflow.push({
                        ...sub,
                        label: `${item.label}: ${sub.label}`,
                    });
                }
            } else {
                flatOverflow.push(item);
            }
        }

        return [
            ...topLevel,
            ...keptSingles,
            ...(flatOverflow.length > 0
                ? [{
                    label: 'More plugins',
                    icon: 'plugin',
                    submenu: flatOverflow,
                }]
                : []),
        ];
    }

    clearAll(): void {
        this.items.clear();
        this.disabledPlugins.clear();
    }
}

export const pluginContextMenuManager = new PluginContextMenuManager();

/**
 * Merge plugin context menu items into a built-in menu array.
 * Inserts before the trailing destructive group (danger: true) when present,
 * separated cleanly without double separators.
 */
export function mergePluginContextMenuItems(
    baseItems: ContextMenuItem[],
    target: PluginMenuTarget,
    input: PluginMenuMergeInput,
): ContextMenuItem[] {
    const pluginItems = pluginContextMenuManager.getMenuItems(target, input);
    if (pluginItems.length === 0) return baseItems;

    const result = [...baseItems];

    // Find trailing destructive block (contiguous danger items at the end)
    let dangerStart = result.length;
    while (dangerStart > 0) {
        const item = result[dangerStart - 1];
        if (item.type !== 'separator' && item.danger) {
            dangerStart--;
        } else {
            break;
        }
    }

    if (dangerStart < result.length) {
        // Insert before any separator directly preceding the danger group
        let insertAt = dangerStart;
        if (insertAt > 0 && result[insertAt - 1].type === 'separator') {
            insertAt--;
        }
        const needsLeadingSep = insertAt > 0 && result[insertAt - 1].type !== 'separator';
        const needsTrailingSep = insertAt < result.length && result[insertAt].type !== 'separator';
        const insertion: ContextMenuItem[] = [
            ...(needsLeadingSep ? [SEP] : []),
            ...pluginItems,
            ...(needsTrailingSep ? [SEP] : []),
        ];
        result.splice(insertAt, 0, ...insertion);
        return result;
    }

    const needsLeadingSep = result.length > 0 && result[result.length - 1].type !== 'separator';
    return [
        ...result,
        ...(needsLeadingSep ? [SEP] : []),
        ...pluginItems,
    ];
}
