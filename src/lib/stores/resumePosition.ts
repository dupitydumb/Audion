import { writable, get } from 'svelte/store';

export interface ResumeEntry {
    position: number;
    duration: number;
    updatedAt: number;
}

export interface ResumePositionSettings {
    enabled: boolean;
    minDurationSeconds: number; // default 900 (15 minutes)
    positions: Record<string, ResumeEntry>;
}

const STORAGE_KEY = 'audion_resume_positions_v1';
const MAX_ENTRIES = 100;

const DEFAULT_STATE: ResumePositionSettings = {
    enabled: true,
    minDurationSeconds: 900,
    positions: {},
};

function loadState(): ResumePositionSettings {
    if (typeof window === 'undefined') return { ...DEFAULT_STATE, positions: {} };
    try {
        const raw = localStorage.getItem(STORAGE_KEY);
        if (!raw) return { ...DEFAULT_STATE, positions: {} };
        const parsed = JSON.parse(raw) as Partial<ResumePositionSettings>;
        return {
            enabled: typeof parsed.enabled === 'boolean' ? parsed.enabled : true,
            minDurationSeconds:
                typeof parsed.minDurationSeconds === 'number' && parsed.minDurationSeconds >= 60
                    ? parsed.minDurationSeconds
                    : 900,
            positions:
                parsed.positions && typeof parsed.positions === 'object' ? parsed.positions : {},
        };
    } catch {
        return { ...DEFAULT_STATE, positions: {} };
    }
}

function saveState(state: ResumePositionSettings): void {
    if (typeof window === 'undefined') return;
    try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
    } catch {
        // ignore storage errors
    }
}

function createResumePositionStore() {
    const store = writable<ResumePositionSettings>(loadState());
    let lastPersistAt = 0;

    function prune(positions: Record<string, ResumeEntry>): Record<string, ResumeEntry> {
        const keys = Object.keys(positions);
        if (keys.length <= MAX_ENTRIES) return positions;
        const sorted = keys.sort((a, b) => (positions[b]?.updatedAt ?? 0) - (positions[a]?.updatedAt ?? 0));
        const next: Record<string, ResumeEntry> = {};
        for (const k of sorted.slice(0, MAX_ENTRIES)) {
            next[k] = positions[k];
        }
        return next;
    }

    return {
        subscribe: store.subscribe,
        setEnabled(enabled: boolean) {
            store.update((s) => {
                const next = { ...s, enabled };
                saveState(next);
                return next;
            });
        },
        setMinDurationSeconds(minDurationSeconds: number) {
            store.update((s) => {
                const next = { ...s, minDurationSeconds: Math.max(60, Math.round(minDurationSeconds)) };
                saveState(next);
                return next;
            });
        },
        record(trackKey: string | number, position: number, duration: number, force = false) {
            const state = get(store);
            if (!state.enabled) return;
            if (!duration || duration < state.minDurationSeconds) return;
            if (!Number.isFinite(position) || position < 0) return;

            const key = String(trackKey);
            const ratio = position / duration;

            // Near start or near end -> clear saved resume bookmark
            if (position < 10 || ratio >= 0.96) {
                if (state.positions[key]) {
                    store.update((s) => {
                        const { [key]: _removed, ...rest } = s.positions;
                        const next = { ...s, positions: rest };
                        saveState(next);
                        return next;
                    });
                }
                return;
            }

            const now = Date.now();
            if (!force && now - lastPersistAt < 5000) return;
            lastPersistAt = now;

            store.update((s) => {
                const nextPositions = prune({
                    ...s.positions,
                    [key]: { position: Math.floor(position), duration: Math.floor(duration), updatedAt: now },
                });
                const next = { ...s, positions: nextPositions };
                saveState(next);
                return next;
            });
        },
        getSavedPosition(trackKey: string | number, trackDuration?: number | null): number {
            const state = get(store);
            if (!state.enabled) return 0;
            const entry = state.positions[String(trackKey)];
            if (!entry) return 0;
            const dur = trackDuration || entry.duration;
            if (!dur || dur < state.minDurationSeconds) return 0;
            if (entry.position >= 10 && entry.position < dur * 0.95) {
                return entry.position;
            }
            return 0;
        },
        clearTrack(trackKey: string | number) {
            const key = String(trackKey);
            store.update((s) => {
                if (!s.positions[key]) return s;
                const { [key]: _removed, ...rest } = s.positions;
                const next = { ...s, positions: rest };
                saveState(next);
                return next;
            });
        },
        clearAll() {
            store.update((s) => {
                const next = { ...s, positions: {} };
                saveState(next);
                return next;
            });
        },
    };
}

export const resumePosition = createResumePositionStore();
