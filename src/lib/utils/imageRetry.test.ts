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
    vi.useFakeTimers();
    vi.spyOn(Math, 'random').mockReturnValue(0);
    vi.resetModules();
    probes = [];
    windowTarget = new EventTarget();

    vi.stubGlobal('window', {
      addEventListener: windowTarget.addEventListener.bind(windowTarget),
      removeEventListener: windowTarget.removeEventListener.bind(windowTarget),
      dispatchEvent: windowTarget.dispatchEvent.bind(windowTarget),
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

  it('retries failed HTTP(S) URLs with backoff and stops after 3 attempts', async () => {
    const { failedImageUrls, markImageFailed } = await import('./imageRetry');
    const url = 'https://example.com/a.jpg';

    markImageFailed(url);
    expect(get(failedImageUrls).has(url)).toBe(true);

    // Attempt 1 at 3s
    await vi.advanceTimersByTimeAsync(2999);
    expect(probes).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(1);
    expect(probes).toHaveLength(1);
    probes[0].onerror?.();

    // Attempt 2 at 7s
    await vi.advanceTimersByTimeAsync(6999);
    expect(probes).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(probes).toHaveLength(2);
    probes[1].onerror?.();

    // Attempt 3 at 15s
    await vi.advanceTimersByTimeAsync(14999);
    expect(probes).toHaveLength(2);
    await vi.advanceTimersByTimeAsync(1);
    expect(probes).toHaveLength(3);
    probes[2].onerror?.();

    // Stops after 3 attempts
    await vi.advanceTimersByTimeAsync(60000);
    expect(probes).toHaveLength(3);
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

  it('caps concurrent background probes at 2', async () => {
    const { markImageFailed } = await import('./imageRetry');
    const urls = [
      'https://example.com/1.jpg',
      'https://example.com/2.jpg',
      'https://example.com/3.jpg',
      'https://example.com/4.jpg',
    ];
    for (const u of urls) markImageFailed(u);

    await vi.advanceTimersByTimeAsync(3000);
    expect(probes).toHaveLength(2);

    probes[0].onerror?.();
    expect(probes).toHaveLength(3);

    probes[1].onload?.();
    expect(probes).toHaveLength(4);
  });

  it('reschedules exhausted HTTP(S) URLs when browser comes back online', async () => {
    const { markImageFailed } = await import('./imageRetry');
    const url = 'https://example.com/offline.jpg';

    markImageFailed(url);
    for (const delay of [3000, 7000, 15000]) {
      await vi.advanceTimersByTimeAsync(delay);
      probes[probes.length - 1].onerror?.();
    }
    expect(probes).toHaveLength(3);

    windowTarget.dispatchEvent(new Event('online'));
    await vi.advanceTimersByTimeAsync(3000);
    expect(probes).toHaveLength(4);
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
