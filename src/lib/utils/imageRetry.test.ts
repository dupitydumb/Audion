import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { get } from 'svelte/store';

interface FakeImageInstance {
  src: string;
  onload: (() => void) | null;
  onerror: (() => void) | null;
}

describe('imageRetry', () => {
  let probes: FakeImageInstance[] = [];
  let windowTarget: EventTarget;

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'] });
    vi.spyOn(Math, 'random').mockReturnValue(0);
    vi.resetModules();
    probes = [];
    windowTarget = new EventTarget();

    vi.stubGlobal('window', {
      addEventListener: windowTarget.addEventListener.bind(windowTarget),
      removeEventListener: windowTarget.removeEventListener.bind(windowTarget),
      dispatchEvent: windowTarget.dispatchEvent.bind(windowTarget),
    });

    const docTarget = new EventTarget();
    vi.stubGlobal('document', {
      visibilityState: 'visible',
      addEventListener: docTarget.addEventListener.bind(docTarget),
      removeEventListener: docTarget.removeEventListener.bind(docTarget),
      dispatchEvent: docTarget.dispatchEvent.bind(docTarget),
    });

    vi.stubGlobal(
      'Image',
      class FakeImage {
        src = '';
        onload: (() => void) | null = null;
        onerror: (() => void) | null = null;
        constructor() {
          probes.push(this);
        }
      },
    );
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('retries failed HTTP(S) URLs with backoff and stops after 5 attempts', async () => {
    const { failedImageUrls, markImageFailed } = await import('./imageRetry');
    const url = 'https://example.com/a.jpg';

    markImageFailed(url);
    expect(get(failedImageUrls).has(url)).toBe(true);

    const delays = [3000, 7000, 15000, 30000, 60000];
    for (let i = 0; i < delays.length; i++) {
      await vi.advanceTimersByTimeAsync(delays[i] - 1);
      expect(probes).toHaveLength(i);
      await vi.advanceTimersByTimeAsync(1);
      expect(probes).toHaveLength(i + 1);
      probes[i].onerror?.();
    }

    // Stops after 5 attempts
    await vi.advanceTimersByTimeAsync(120000);
    expect(probes).toHaveLength(5);
    expect(get(failedImageUrls).has(url)).toBe(true);
  });

  it('removes URL when probe succeeds and preserves attempts during recovery grace window', async () => {
    const { failedImageUrls, markImageFailed } = await import('./imageRetry');
    const url = 'https://example.com/flaky.jpg';

    markImageFailed(url);
    await vi.advanceTimersByTimeAsync(3000);
    expect(probes).toHaveLength(1);
    probes[0].onload?.();

    expect(get(failedImageUrls).has(url)).toBe(false);

    // Immediate re-failure on remounted <img> continues backoff (7s, not 3s)
    markImageFailed(url);
    expect(get(failedImageUrls).has(url)).toBe(true);
    await vi.advanceTimersByTimeAsync(3000);
    expect(probes).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(4000);
    expect(probes).toHaveLength(2);
  });

  it('clears recovery state when clearImageFailed is called on real img load', async () => {
    const { failedImageUrls, markImageFailed, clearImageFailed } = await import('./imageRetry');
    const url = 'https://example.com/recovered.jpg';

    markImageFailed(url);
    await vi.advanceTimersByTimeAsync(3000);
    probes[0].onload?.();
    clearImageFailed(url);

    // Subsequent failure starts fresh at 3s
    markImageFailed(url);
    await vi.advanceTimersByTimeAsync(3000);
    expect(probes).toHaveLength(2);
  });

  it('ignores stale probe callbacks after clear and re-fail', async () => {
    const { failedImageUrls, markImageFailed, clearImageFailed } = await import('./imageRetry');
    const url = 'https://example.com/race.jpg';

    markImageFailed(url);
    await vi.advanceTimersByTimeAsync(3000);
    const staleProbe = probes[0];

    clearImageFailed(url);
    markImageFailed(url);
    expect(get(failedImageUrls).has(url)).toBe(true);

    // Stale probe succeeding must not clear the new failure entry
    staleProbe.onload?.();
    expect(get(failedImageUrls).has(url)).toBe(true);
  });

  it('caps concurrent background probes at 2 across hosts', async () => {
    const { markImageFailed } = await import('./imageRetry');
    const urls = [
      'https://host1.example.com/1.jpg',
      'https://host2.example.com/2.jpg',
      'https://host3.example.com/3.jpg',
      'https://host4.example.com/4.jpg',
    ];
    for (const u of urls) markImageFailed(u);

    await vi.advanceTimersByTimeAsync(3000);
    expect(probes).toHaveLength(2);

    probes[0].onerror?.();
    expect(probes).toHaveLength(3);

    probes[1].onload?.();
    expect(probes).toHaveLength(4);
  });

  it('triggers host cooldown on burst failures and probes one URL at a time per host', async () => {
    const { markImageFailed } = await import('./imageRetry');
    markImageFailed('https://lh3.googleusercontent.com/1.jpg');
    markImageFailed('https://lh3.googleusercontent.com/2.jpg');
    markImageFailed('https://lh3.googleusercontent.com/3.jpg');

    // Should NOT retry at 3s because the burst triggered a 15s host cooldown
    await vi.advanceTimersByTimeAsync(3500);
    expect(probes).toHaveLength(0);

    // At 15s cooldown expiry, only 1 probe runs for this host
    await vi.advanceTimersByTimeAsync(11500);
    expect(probes).toHaveLength(1);

    // When it succeeds, cooldown clears and next probe runs after 350ms spacing
    probes[0].onload?.();
    await vi.advanceTimersByTimeAsync(349);
    expect(probes).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(probes).toHaveLength(2);
  });

  it('reschedules exhausted HTTP(S) URLs when browser comes back online', async () => {
    const { markImageFailed } = await import('./imageRetry');
    const url = 'https://example.com/offline.jpg';

    markImageFailed(url);
    for (const delay of [3000, 7000, 15000, 30000, 60000]) {
      await vi.advanceTimersByTimeAsync(delay);
      probes[probes.length - 1].onerror?.();
    }
    expect(probes).toHaveLength(5);

    windowTarget.dispatchEvent(new Event('online'));
    await vi.advanceTimersByTimeAsync(3000);
    expect(probes).toHaveLength(6);
  });

  it('nudges other exhausted URLs on the same host when one probe succeeds', async () => {
    const { failedImageUrls, markImageFailed } = await import('./imageRetry');
    const a = 'https://cdn.example.com/a.jpg';
    const b = 'https://cdn.example.com/b.jpg';

    markImageFailed(a);
    for (const delay of [3000, 7000, 15000, 30000, 60000]) {
      await vi.advanceTimersByTimeAsync(delay);
      probes[probes.length - 1].onerror?.();
    }
    expect(probes).toHaveLength(5);
    expect(get(failedImageUrls).has(a)).toBe(true);

    // Later b on the same host succeeds after host cooldown expires; a should be rescheduled automatically
    markImageFailed(b);
    await vi.advanceTimersByTimeAsync(60000);
    expect(probes).toHaveLength(6);
    probes[5].onload?.();

    await vi.advanceTimersByTimeAsync(3000);
    expect(probes).toHaveLength(7);
    expect(probes[6].src).toBe(a);
  });

  it('reschedules exhausted HTTP(S) URLs when tab becomes visible', async () => {
    const { markImageFailed } = await import('./imageRetry');
    const url = 'https://example.com/vis.jpg';

    markImageFailed(url);
    for (const delay of [3000, 7000, 15000, 30000, 60000]) {
      await vi.advanceTimersByTimeAsync(delay);
      probes[probes.length - 1].onerror?.();
    }
    expect(probes).toHaveLength(5);

    document.dispatchEvent(new Event('visibilitychange'));
    await vi.advanceTimersByTimeAsync(3000);
    expect(probes).toHaveLength(6);
  });

  it('does not schedule probes for non-HTTP(S) URLs', async () => {
    const { failedImageUrls, markImageFailed } = await import('./imageRetry');
    const url = 'asset://localhost/missing.png';

    markImageFailed(url);
    expect(get(failedImageUrls).has(url)).toBe(true);
    await vi.advanceTimersByTimeAsync(60000);
    expect(probes).toHaveLength(0);
  });
});
