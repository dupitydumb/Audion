import { writable, get } from 'svelte/store';

export interface AbLoopState {
    pointA: number | null;
    pointB: number | null;
    active: boolean;
    trackId: number | null;
}

const INITIAL_STATE: AbLoopState = {
    pointA: null,
    pointB: null,
    active: false,
    trackId: null,
};

function createAbLoopStore() {
    const store = writable<AbLoopState>({ ...INITIAL_STATE });

    return {
        subscribe: store.subscribe,
        setPointA(time: number, trackId: number | null) {
            const t = Math.max(0, time);
            store.set({
                pointA: t,
                pointB: null,
                active: false,
                trackId,
            });
        },
        setPointB(time: number, trackId: number | null) {
            const cur = get(store);
            if (cur.pointA === null || cur.trackId !== trackId) {
                store.set({ pointA: Math.max(0, time), pointB: null, active: false, trackId });
                return;
            }
            const t = Math.max(0, time);
            const a = Math.min(cur.pointA, t);
            const b = Math.max(cur.pointA, t);
            if (b - a < 0.5) {
                return;
            }
            store.set({
                pointA: a,
                pointB: b,
                active: true,
                trackId,
            });
        },
        cycle(time: number, trackId: number | null): 'set-a' | 'set-b' | 'cleared' {
            const cur = get(store);
            if (cur.trackId !== trackId || cur.pointA === null) {
                this.setPointA(time, trackId);
                return 'set-a';
            }
            if (cur.pointB === null) {
                if (Math.abs(time - cur.pointA) < 0.5) {
                    this.clear();
                    return 'cleared';
                }
                this.setPointB(time, trackId);
                return 'set-b';
            }
            this.clear();
            return 'cleared';
        },
        clear() {
            store.set({ ...INITIAL_STATE });
        },
    };
}

export const abLoop = createAbLoopStore();
