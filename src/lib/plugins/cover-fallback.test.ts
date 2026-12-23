import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get } from 'svelte/store';

const { mockSettings, mockRuntime } = vi.hoisted(() => {
  const { writable } = require('svelte/store') as typeof import('svelte/store');
  return {
    mockSettings: writable({
      offlineMode: false,
      coverAutoFetch: true,
    }),
    mockRuntime: {
      hasCoverSources: vi.fn(() => false),
      resolveCover: vi.fn(async () => [] as Array<{ status: string; url?: string }>),
    },
  };
});

vi.mock('$lib/stores/settings', () => ({
  appSettings: {
    subscribe: mockSettings.subscribe,
    set: mockSettings.set,
    update: mockSettings.update,
  },
}));

vi.mock('$lib/stores/plugin-store', () => ({
  pluginStore: {
    getRuntime: () => mockRuntime,
  },
}));

import { globalProviders } from './providers';
import {
  coverFallbackUrls,
  requestCoverFallback,
  getCoverFallbackUrl,
  clearCoverFallbackCache,
} from './cover-fallback';

describe('cover-fallback cascade', () => {
  beforeEach(() => {
    clearCoverFallbackCache();
    mockSettings.set({ offlineMode: false, coverAutoFetch: true });
    mockRuntime.hasCoverSources.mockReturnValue(false);
    mockRuntime.resolveCover.mockResolvedValue([]);
  });

  it('skips failed YouTube host and resolves alternate cover from another metadata provider', async () => {
    const ytUrl = 'https://lh3.googleusercontent.com/yt-rate-limited=w800';
    const altUrl = 'https://is1-ssl.mzstatic.com/image/thumb/alt-cover.jpg';

    globalProviders.registerMetadataProvider(
      {
        id: 'cf-yt-test',
        name: 'CF YT Test',
        search: async () => ({
          artists: [{ id: 'uc1', name: 'keshi', avatar_url: 'https://lh3.googleusercontent.com/another-yt=w800' }],
        }),
      },
      'CF YT Plugin',
    );
    globalProviders.registerMetadataProvider(
      {
        id: 'cf-itunes-test',
        name: 'CF iTunes Test',
        search: async () => ({
          artists: [{ id: 'it1', name: 'keshi', avatar_url: altUrl }],
        }),
      },
      'CF iTunes Plugin',
    );

    try {
      const result = await requestCoverFallback(ytUrl, {
        type: 'artist',
        artist: 'keshi',
      });
      expect(result).toBe(altUrl);
      expect(getCoverFallbackUrl(ytUrl)).toBe(altUrl);
      expect(get(coverFallbackUrls)[ytUrl]).toBe(altUrl);
    } finally {
      globalProviders.unregisterMetadataProvider('cf-yt-test', 'CF YT Plugin');
      globalProviders.unregisterMetadataProvider('cf-itunes-test', 'CF iTunes Plugin');
    }
  });

  it('falls back to next provider when earlier provider throws', async () => {
    const failedUrl = 'https://yt3.googleusercontent.com/track-429=w240';
    const altTrackCover = 'https://cdn-images.dzcdn.net/images/cover/abc/500x500.jpg';

    globalProviders.registerMetadataProvider(
      {
        id: 'cf-broken-test',
        name: 'CF Broken Test',
        search: async () => {
          throw new Error('429 Too Many Requests');
        },
      },
      'CF Broken Plugin',
    );
    globalProviders.registerMetadataProvider(
      {
        id: 'cf-deezer-test',
        name: 'CF Deezer Test',
        search: async () => ({
          tracks: [{ id: 'dz1', title: 'Say', artist: 'keshi', cover_url: altTrackCover }],
        }),
      },
      'CF Deezer Plugin',
    );

    try {
      const result = await requestCoverFallback(failedUrl, {
        type: 'track',
        title: 'Say',
        artist: 'keshi',
      });
      expect(result).toBe(altTrackCover);
    } finally {
      globalProviders.unregisterMetadataProvider('cf-broken-test', 'CF Broken Plugin');
      globalProviders.unregisterMetadataProvider('cf-deezer-test', 'CF Deezer Plugin');
    }
  });

  it('prefers CoverSource results on a different host before querying MetadataProviders', async () => {
    const failedUrl = 'https://lh3.googleusercontent.com/album-429';
    const coverSourceUrl = 'https://coverartarchive.org/release-group/abc/front-250';
    mockRuntime.hasCoverSources.mockReturnValue(true);
    mockRuntime.resolveCover.mockResolvedValue([
      { status: 'success', url: 'https://lh3.googleusercontent.com/same-host-skip' },
      { status: 'success', url: coverSourceUrl },
    ]);

    const searchSpy = vi.fn(async () => ({ albums: [] }));
    globalProviders.registerMetadataProvider(
      { id: 'cf-unused-test', name: 'CF Unused Test', search: searchSpy },
      'CF Unused Plugin',
    );

    try {
      const result = await requestCoverFallback(failedUrl, {
        type: 'album',
        album: 'Requiem',
        artist: 'keshi',
      });
      expect(result).toBe(coverSourceUrl);
      expect(searchSpy).not.toHaveBeenCalled();
    } finally {
      globalProviders.unregisterMetadataProvider('cf-unused-test', 'CF Unused Plugin');
    }
  });

  it('does not fetch fallback when offlineMode is enabled', async () => {
    mockSettings.set({ offlineMode: true, coverAutoFetch: true });
    const searchSpy = vi.fn(async () => ({
      tracks: [{ id: 't1', title: 'Say', artist: 'keshi', cover_url: 'https://example.com/alt.jpg' }],
    }));

    globalProviders.registerMetadataProvider(
      { id: 'cf-offline-test', name: 'CF Offline Test', search: searchSpy },
      'CF Offline Plugin',
    );

    try {
      const result = await requestCoverFallback('https://lh3.googleusercontent.com/x', {
        type: 'track',
        title: 'Say',
        artist: 'keshi',
      });
      expect(result).toBeNull();
      expect(searchSpy).not.toHaveBeenCalled();
    } finally {
      globalProviders.unregisterMetadataProvider('cf-offline-test', 'CF Offline Plugin');
    }
  });
});
