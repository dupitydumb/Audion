import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { get } from 'svelte/store';

const mocks = vi.hoisted(() => ({
    invoke: vi.fn(),
    fetchFromSource: vi.fn().mockResolvedValue(null),
}));

vi.mock('@tauri-apps/api/core', () => ({
    invoke: mocks.invoke,
}));

vi.mock('./player', async () => {
    const { writable } = await import('svelte/store');
    return {
        currentTrack: writable(null),
        currentTime: writable(0),
    };
});

vi.mock('./settings', async () => {
    const { writable } = await import('svelte/store');
    return {
        appSettings: writable({ lyricsAutoFetch: true }),
    };
});

vi.mock('$lib/lyrics', () => ({
    LYRICS_SOURCES: [{ id: 'lrclib', label: 'LRCLIB', supportsOverride: true, fetch: vi.fn() }],
    PRIORITY_TOKENS: [{ id: 'lrclib', label: 'LRCLIB' }],
    DELETABLE_PRIORITY_TOKENS: ['lrclib'],
    lyricsManager: {
        fetchFromSource: mocks.fetchFromSource,
        parseLRC: vi.fn(() => []),
        parseTTML: vi.fn(() => []),
        parseSRT: vi.fn(() => []),
    },
}));

vi.mock('$lib/stores/toast', () => ({
    addToast: vi.fn(),
}));

vi.mock('$lib/plugins/providers', () => ({
    globalProviders: {
        getAllLyricsProviders: () => [],
        fetchLyricsFromProviders: vi.fn(),
    },
}));

describe('lyrics store initLyricsSync deduping', () => {
    beforeEach(() => {
        const storageMap = new Map<string, string>();
        vi.stubGlobal('localStorage', {
            getItem: (k: string) => storageMap.get(k) ?? null,
            setItem: (k: string, v: string) => { storageMap.set(k, v); },
            removeItem: (k: string) => { storageMap.delete(k); },
            clear: () => { storageMap.clear(); },
        });
        mocks.invoke.mockReset();
        mocks.fetchFromSource.mockReset().mockResolvedValue(null);
        mocks.invoke.mockImplementation(async (cmd: string) => {
            if (cmd === 'get_cached_sources') return [];
            return null;
        });
    });

    afterEach(async () => {
        const { destroyLyricsSync } = await import('./lyrics');
        destroyLyricsSync();
        vi.unstubAllGlobals();
    });

    it('fetches lyrics once per track identity and ignores same-track metadata updates', async () => {
        const { currentTrack } = await import('./player');
        const { initLyricsSync, destroyLyricsSync, selectedSource } = await import('./lyrics');

        (currentTrack as any).set({
            id: 101,
            path: 'https://stream.example.com/song.mp3',
            title: 'Song A',
            artist: 'Artist A',
            album: 'Album A',
            duration: 0,
            source_type: 'soundcloud',
        });

        initLyricsSync();
        await new Promise((r) => setTimeout(r, 30));

        expect(mocks.fetchFromSource).toHaveBeenCalledTimes(1);

        // User picked a source manually — subsequent metadata ticks must NOT wipe it or loop fetches
        selectedSource.set('lrclib');

        // Simulate HTML5 onTimeUpdate updating duration or re-emitting same track object reference
        (currentTrack as any).update((t: any) => t);
        (currentTrack as any).update((t: any) => (t ? { ...t, duration: 215, cover_url: 'https://img/cover.jpg' } : t));
        (currentTrack as any).update((t: any) => (t ? { ...t, stream_url: 'https://stream.example.com/resolved.mp3' } : t));
        await new Promise((r) => setTimeout(r, 30));

        expect(mocks.fetchFromSource).toHaveBeenCalledTimes(1);
        expect(get(selectedSource)).toBe('lrclib');

        // Switching to a genuinely different track DOES fetch fresh lyrics
        (currentTrack as any).set({
            id: 102,
            path: 'https://stream.example.com/song2.mp3',
            title: 'Song B',
            artist: 'Artist B',
            album: 'Album B',
            duration: 190,
            source_type: 'soundcloud',
        });
        await new Promise((r) => setTimeout(r, 30));

        expect(mocks.fetchFromSource).toHaveBeenCalledTimes(2);
        destroyLyricsSync();
    });
});

describe('lyrics store romanization state and caching', () => {
    beforeEach(() => {
        const storageMap = new Map<string, string>();
        vi.stubGlobal('localStorage', {
            getItem: (k: string) => storageMap.get(k) ?? null,
            setItem: (k: string, v: string) => { storageMap.set(k, v); },
            removeItem: (k: string) => { storageMap.delete(k); },
            clear: () => { storageMap.clear(); },
        });
        mocks.invoke.mockReset();
        mocks.invoke.mockImplementation(async (cmd: string) => {
            if (cmd === 'romanize_lyrics_cmd') {
                return {
                    hasKorean: true,
                    hasJapanese: false,
                    lines: [
                        { text: 'saranghae', backgroundText: null },
                        { text: null, backgroundText: null },
                    ],
                };
            }
            return null;
        });
    });

    afterEach(async () => {
        const { lyricsData, lyricsRomanizationEnabled } = await import('./lyrics');
        lyricsRomanizationEnabled.set(false);
        lyricsData.set(null);
        vi.unstubAllGlobals();
    });

    it('detects KO/JA scripts, caches romanization across toggles, and clears on English tracks', async () => {
        const {
            lyricsData,
            lyricsScriptInfo,
            lyricsRomanizationEnabled,
            lyricsRomanizedLines,
            toggleLyricsRomanization,
        } = await import('./lyrics');

        const koResult = {
            lines: [
                { time: 0, text: '사랑해' },
                { time: 3, text: 'Oh baby yeah' },
            ],
            source: 'lrclib',
            format: 'lrc' as const,
            hasWordSync: false,
            raw: '',
        };

        lyricsRomanizationEnabled.set(false);
        lyricsData.set(koResult);
        await new Promise((r) => setTimeout(r, 15));

        expect(get(lyricsScriptInfo).canRomanize).toBe(true);
        expect(get(lyricsScriptInfo).badge).toBe('가A');
        expect(mocks.invoke).not.toHaveBeenCalledWith('romanize_lyrics_cmd', expect.anything());

        toggleLyricsRomanization();
        await new Promise((r) => setTimeout(r, 20));

        expect(mocks.invoke).toHaveBeenCalledTimes(1);
        expect(mocks.invoke).toHaveBeenCalledWith('romanize_lyrics_cmd', {
            lines: [
                { text: '사랑해', backgroundText: null },
                { text: 'Oh baby yeah', backgroundText: null },
            ],
        });
        expect(get(lyricsRomanizedLines)).toEqual([
            { text: 'saranghae', backgroundText: null },
            { text: null, backgroundText: null },
        ]);

        // Toggling off then back on for the same LyricsResult reuses the cached lines.
        toggleLyricsRomanization();
        await new Promise((r) => setTimeout(r, 15));
        toggleLyricsRomanization();
        await new Promise((r) => setTimeout(r, 15));
        expect(mocks.invoke).toHaveBeenCalledTimes(1);

        lyricsData.set({
            lines: [{ time: 0, text: 'Hello world' }],
            source: 'lrclib',
            format: 'lrc' as const,
            hasWordSync: false,
            raw: '',
        });
        await new Promise((r) => setTimeout(r, 15));

        expect(get(lyricsScriptInfo).canRomanize).toBe(false);
        expect(get(lyricsRomanizedLines)).toEqual([]);
    });
});
