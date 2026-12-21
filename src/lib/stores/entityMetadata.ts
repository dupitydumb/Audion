import { writable, get } from 'svelte/store';

export interface SavedEntityMetadata {
    fields: Record<string, string>;
    rating?: number | null;
    updatedAt: number;
}

type EntityMetadataMap = Record<string, SavedEntityMetadata>;

const STORAGE_KEY = 'audion_entity_metadata_v1';

function loadMap(): EntityMetadataMap {
    if (typeof window === 'undefined') return {};
    try {
        const raw = window.localStorage.getItem(STORAGE_KEY);
        if (!raw) return {};
        const parsed = JSON.parse(raw);
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
            return parsed as EntityMetadataMap;
        }
    } catch (err) {
        console.warn('[EntityMetadata] Failed to load persisted metadata:', err);
    }
    return {};
}

function saveMap(map: EntityMetadataMap): void {
    if (typeof window === 'undefined') return;
    try {
        window.localStorage.setItem(STORAGE_KEY, JSON.stringify(map));
    } catch (err) {
        console.warn('[EntityMetadata] Failed to persist metadata:', err);
    }
}

export function albumMetadataKey(albumId: number, albumName?: string): string {
    return albumId > 0
        ? `album:${albumId}`
        : `album-name:${(albumName || '').trim().toLowerCase()}`;
}

export function artistMetadataKey(artistName: string): string {
    return `artist:${artistName.trim().toLowerCase()}`;
}

function createEntityMetadataStore() {
    const store = writable<EntityMetadataMap>(loadMap());

    return {
        subscribe: store.subscribe,

        getEntry(key: string): SavedEntityMetadata | null {
            return get(store)[key] ?? null;
        },

        saveEntry(
            key: string,
            fields: Record<string, string>,
            rating?: number | null,
        ): SavedEntityMetadata {
            const cleanFields: Record<string, string> = {};
            for (const [k, v] of Object.entries(fields)) {
                const ck = k.trim();
                const cv = String(v ?? '').trim();
                if (ck && cv && !ck.startsWith('_')) {
                    cleanFields[ck] = cv;
                }
            }
            const existing = get(store)[key];
            const nextRating = rating !== undefined ? rating : (existing?.rating ?? null);
            const entry: SavedEntityMetadata = {
                fields: cleanFields,
                rating: nextRating,
                updatedAt: Date.now(),
            };
            store.update((map) => {
                const next = { ...map, [key]: entry };
                saveMap(next);
                return next;
            });
            return entry;
        },

        setRating(key: string, rating: number | null): void {
            store.update((map) => {
                const existing = map[key] ?? { fields: {}, updatedAt: Date.now() };
                const next = {
                    ...map,
                    [key]: {
                        ...existing,
                        rating,
                        updatedAt: Date.now(),
                    },
                };
                saveMap(next);
                return next;
            });
        },
    };
}

export const entityMetadataStore = createEntityMetadataStore();
