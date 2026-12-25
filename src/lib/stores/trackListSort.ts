// Per-tracklist sort memory.
// TrackList unmounts when switching tabs, so component-local sort state was
// lost on every navigation. Persisting it per scope keeps the chosen order
// across tabs and app restarts without leaking one view's sort into another.

import { writable } from 'svelte/store';

export type TrackListSortField =
    | 'title'
    | 'track_number'
    | 'artist'
    | 'album'
    | 'duration'
    | 'date_added'
    | 'rating'
    | 'year'
    | 'genre'
    | 'bitrate'
    | null;

export interface TrackListSortState {
    field: TrackListSortField;
    direction: 'asc' | 'desc';
}

const STORAGE_KEY = 'audion.tracklist.sort.v1';
const FIELDS: readonly Exclude<TrackListSortField, null>[] = [
    'title',
    'track_number',
    'artist',
    'album',
    'duration',
    'date_added',
    'rating',
    'year',
    'genre',
    'bitrate',
];

export const DEFAULT_TRACKLIST_SORT: TrackListSortState = {
    field: null,
    direction: 'asc',
};

/** Increments whenever any scope's sort changes so sibling TrackLists sharing a scope stay in sync. */
export const trackListSortVersion = writable(0);

let cache: Record<string, TrackListSortState> | null = null;

function isSortState(value: unknown): value is TrackListSortState {
    if (!value || typeof value !== 'object') return false;
    const candidate = value as Record<string, unknown>;
    return (
        (candidate.field === null ||
            FIELDS.includes(candidate.field as Exclude<TrackListSortField, null>)) &&
        (candidate.direction === 'asc' || candidate.direction === 'desc')
    );
}

function readCache(): Record<string, TrackListSortState> {
    if (cache) return cache;
    cache = {};
    if (typeof window === 'undefined') return cache;

    try {
        const raw = window.localStorage.getItem(STORAGE_KEY);
        if (!raw) return cache;
        const parsed = JSON.parse(raw);
        if (parsed && typeof parsed === 'object') {
            for (const [scope, state] of Object.entries(parsed)) {
                if (isSortState(state)) cache[scope] = state;
            }
        }
    } catch (error) {
        console.warn('[TrackListSort] Failed to load persisted sort state:', error);
    }
    return cache;
}

/** Sort state for a tracklist scope (scrollKey / sortKey), or the default. */
export function getTrackListSort(scope: string): TrackListSortState {
    return readCache()[scope] ?? DEFAULT_TRACKLIST_SORT;
}

/** Remember the sort state for a tracklist scope. */
export function setTrackListSort(scope: string, state: TrackListSortState): void {
    const map = readCache();
    map[scope] = state;
    trackListSortVersion.update((v) => v + 1);
    if (typeof window === 'undefined') return;

    try {
        window.localStorage.setItem(STORAGE_KEY, JSON.stringify(map));
    } catch (error) {
        console.warn('[TrackListSort] Failed to persist sort state:', error);
    }
}
