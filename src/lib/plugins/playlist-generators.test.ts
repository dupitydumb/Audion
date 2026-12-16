import { describe, it, expect, beforeEach } from 'vitest';
import { get } from 'svelte/store';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import {
  playlistGenerators,
  registerPlaylistGenerator,
  unregisterPlaylistGenerator,
  unregisterPluginPlaylistGenerators,
  findPlaylistGenerator,
  clearAllPlaylistGenerators,
  resolveGeneratedTracks,
  getGeneratorDefaultParams,
  generatorNeedsInput,
} from './playlist-generators';

function loadExamplePlugin(relPath: string) {
  const fullPath = path.resolve(process.cwd(), relPath);
  const code = fs.readFileSync(fullPath, 'utf8');
  let registered: any = null;
  const mod = { exports: {} as any };
  vm.runInNewContext(code, {
    Audion: { register: (p: any) => { registered = p; } },
    module: mod,
    exports: mod.exports,
    console,
    setTimeout,
    clearTimeout,
    document: {
      createElement: () => ({
        className: '',
        id: '',
        textContent: '',
        innerHTML: '',
        style: {},
        children: [],
        appendChild: () => {},
        querySelector: () => null,
        remove: () => {},
      }),
    },
  });
  return registered || mod.exports;
}

describe('playlist-generators registry & resolution', () => {
  beforeEach(() => {
    clearAllPlaylistGenerators();
  });

  it('registers, queries, and unregisters generators reactively', () => {
    registerPlaylistGenerator('AI DJ', {
      id: 'smart-mix',
      name: 'Smart Mix',
      description: 'Test mix',
      generate: async () => [],
    });

    registerPlaylistGenerator('Smart Playlists', {
      id: 'rule-mix',
      name: 'Custom Rule Mix',
      description: 'Rule mix',
      generate: async () => [],
    });

    expect(get(playlistGenerators)).toHaveLength(2);
    expect(findPlaylistGenerator('smart-mix')?.pluginName).toBe('AI DJ');
    expect(findPlaylistGenerator('Smart Playlists:rule-mix')?.name).toBe('Custom Rule Mix');

    unregisterPlaylistGenerator('AI DJ', 'smart-mix');
    expect(get(playlistGenerators)).toHaveLength(1);

    unregisterPluginPlaylistGenerators('Smart Playlists');
    expect(get(playlistGenerators)).toHaveLength(0);
  });

  it('resolves local trackIds, title/artist matches, and external tracks with negative numeric IDs', async () => {
    const libTracks = [
      { id: 10, title: 'Midnight City', artist: 'M83', album: 'Hurry Up', duration: 243, path: '/a.mp3' },
      { id: 20, title: 'Starlight', artist: 'Muse', album: 'Black Holes', duration: 240, path: '/b.mp3' },
    ] as any[];

    const resolved = await resolveGeneratedTracks(
      [
        { trackId: 10, title: 'Midnight City', artist: 'M83' },
        { title: 'starlight', artist: 'muse' },
        { sourceType: 'tidal', externalId: '999', title: 'External Song', artist: 'Some Artist', duration: 180 },
        { trackId: 10, title: 'Midnight City', artist: 'M83' },
      ],
      libTracks,
      { resolveExternalByQuery: false }
    );

    expect(resolved).toHaveLength(3);
    expect(resolved[0].id).toBe(10);
    expect(resolved[1].id).toBe(20);
    expect(resolved[2].id).toBeLessThan(0);
    expect(resolved[2].source_type).toBe('tidal');
    expect(resolved[2].external_id).toBe('999');
  });

  it('extracts defaults and detects missing required inputs from paramsSchema', () => {
    const artistSchema = {
      type: 'object',
      properties: {
        artistName: { type: 'string', title: 'Artist' },
        limit: { type: 'number', default: 30 },
        includeSimilar: { type: 'boolean', default: true },
      },
      required: ['artistName'],
    };

    expect(getGeneratorDefaultParams(artistSchema)).toEqual({
      limit: 30,
      includeSimilar: true,
    });
    expect(generatorNeedsInput(artistSchema)).toBe(true);

    const moodSchema = {
      type: 'object',
      properties: {
        mood: { type: 'string', enum: ['chill', 'focus'], default: 'chill' },
      },
      required: ['mood'],
    };

    expect(getGeneratorDefaultParams(moodSchema)).toEqual({ mood: 'chill' });
    expect(generatorNeedsInput(moodSchema)).toBe(false);
  });
});

describe('smart-playlists rule engine', () => {
  const sampleContext = {
    activity: {
      topTracks: [
        { track: { id: 1 }, play_count: 15 },
        { track: { id: 2 }, play_count: 4 },
      ],
      recentlyPlayed: [{ id: 1 }],
      continueListening: [],
      topAlbums: [],
      topArtists: [],
      trackAffinity: {
        1: { track_id: 1, play_count: 15, avg_completion: 0.95, last_played_secs_ago: 3600, liked: true },
        2: { track_id: 2, play_count: 4, avg_completion: 0.85, last_played_secs_ago: 45 * 86400, liked: true },
        3: { track_id: 3, play_count: 0, avg_completion: null, last_played_secs_ago: null, liked: false },
        4: { track_id: 4, play_count: 1, avg_completion: 0.4, last_played_secs_ago: 5 * 86400, liked: false },
      },
    },
    library: {
      tracks: [
        { id: 1, title: 'Midnight Ambient', artist: 'Calm Co', album: 'Night', duration: 240, genre: 'Ambient', metadata_json: JSON.stringify({ year: 2021 }), date_added: '2026-12-01T00:00:00Z' },
        { id: 2, title: '90s Rock Anthem', artist: 'Guitar Hero', album: 'Retro', duration: 210, metadata_json: JSON.stringify({ genre: 'Rock', year: 1994 }), date_added: '2025-05-01T00:00:00Z' },
        { id: 3, title: 'Fresh Jazz', artist: 'Blue Note', album: 'New', duration: 195, genre: 'Jazz', metadata_json: JSON.stringify({ year: 2024 }), date_added: new Date().toISOString() },
        { id: 4, title: 'Gym Energy', artist: 'Synth', album: 'Pulse', duration: 180, genre: 'Electronic', metadata_json: JSON.stringify({ year: 2002 }), date_added: '2026-01-01T00:00:00Z' },
      ],
      playlists: [],
      likedTrackIds: [1, 2],
    },
  };

  it('evaluates combined history, liked, mood, genre, and year rules accurately', async () => {
    const plugin = loadExamplePlugin('plugin-examples/smart-playlists/index.js');
    const evalRules = plugin._evaluateRuleSet;

    // Liked + 1990..2000 + Rock
    const throwbackRock = evalRules(
      {
        matchMode: 'all',
        sortBy: 'most_played',
        limit: 20,
        rules: [
          { field: 'liked', operator: 'is_true', value: '' },
          { field: 'genre', operator: 'contains', value: 'rock' },
          { field: 'year', operator: 'between', value: '1990', valueTo: '2000' },
        ],
      },
      sampleContext
    );
    expect(throwbackRock.map((t: any) => t.trackId)).toEqual([2]);

    // Rediscover: playCount >= 3 AND lastPlayedDays >= 30
    const rediscover = evalRules(
      {
        matchMode: 'all',
        rules: [
          { field: 'playCount', operator: '>=', value: '3' },
          { field: 'lastPlayedDays', operator: '>=', value: '30' },
        ],
      },
      sampleContext
    );
    expect(rediscover.map((t: any) => t.trackId)).toEqual([2]);

    // Unplayed tracks
    const unplayed = evalRules(
      {
        matchMode: 'all',
        rules: [{ field: 'playCount', operator: '==', value: '0' }],
      },
      sampleContext
    );
    expect(unplayed.map((t: any) => t.trackId)).toEqual([3]);

    // ANY mode: mood chill OR year >= 2024
    const anyMatches = evalRules(
      {
        matchMode: 'any',
        sortBy: 'year_desc',
        rules: [
          { field: 'mood', operator: 'matches', value: 'chill' },
          { field: 'year', operator: '>=', value: '2024' },
        ],
      },
      sampleContext
    );
    expect(anyMatches.map((t: any) => t.trackId)).toEqual([3, 1]);

    // Full plugin lifecycle: init registers ad-hoc + starter presets + playerbar:menu settings, destroy cleans up
    const storageMap = new Map<string, any>();
    const gens = new Map<string, any>();
    const slots = new Map<string, any>();
    const mockApi = {
      storage: {
        get: async (k: string) => storageMap.get(k) ?? null,
        set: async (k: string, v: any) => { storageMap.set(k, v); return true; },
      },
      playlists: {
        registerGenerator: (g: any) => gens.set(g.id, g),
        unregisterGenerator: (id: string) => gens.delete(id),
        playGenerated: async () => true,
      },
      ui: {
        registerSlot: (s: string, el: any) => slots.set(s, el),
        unregisterSlot: (s: string) => slots.delete(s),
      },
    };

    await plugin.init(mockApi);
    expect(gens.has('rule-mix')).toBe(true);
    expect(gens.has('rule:liked-favorites')).toBe(true);
    expect(gens.has('rule:unplayed-gems')).toBe(true);
    expect(gens.has('rule:rediscover')).toBe(true);
    expect(gens.has('rule:throwback-era')).toBe(true);
    expect(slots.has('playerbar:menu')).toBe(true);

    const ruleMixRes = await gens.get('rule-mix').generate(
      { liked: 'liked', genre: 'ambient', matchMode: 'all' },
      sampleContext
    );
    expect(ruleMixRes.map((t: any) => t.trackId)).toEqual([1]);

    plugin.stop();
    plugin.start();
    plugin.destroy();
    expect(gens.size).toBe(0);
    expect(slots.size).toBe(0);
  });
});
