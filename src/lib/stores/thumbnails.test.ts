import { describe, it, expect, vi, beforeEach } from 'vitest';
import { get } from 'svelte/store';

const mockInvoke = vi.fn();
let mockIsTauri = true;

vi.mock('$lib/api/tauri', () => ({
    isTauri: () => mockIsTauri,
    convertFileSrc: (p: string) => `asset://localhost/${p.replace(/^\/+/, '')}`,
    getCoverThumbnailsBatch: (...args: any[]) => mockInvoke(...args),
}));

import {
    thumbnailUrlMap,
    requestThumbnails,
    resolveGridThumbnailSrc,
    _resetThumbnailCacheForTests,
} from './thumbnails';

const waitForDebounce = () => new Promise<void>((resolve) => setTimeout(resolve, 35));

describe('grid thumbnail cache store', () => {
    beforeEach(() => {
        mockInvoke.mockReset();
        mockIsTauri = true;
        _resetThumbnailCacheForTests();
    });

    it('batches and deduplicates local cover thumbnail requests and skips remote URLs', async () => {
        mockInvoke.mockResolvedValue({
            '/covers/a.jpg': '/covers/thumbs/a_300.jpg',
            '/covers/b.png': '/covers/thumbs/b_300.jpg',
        });

        requestThumbnails(['/covers/a.jpg', 'https://cdn.example.com/art.jpg', '/covers/a.jpg']);
        requestThumbnails(['/covers/b.png', 'data:image/png;base64,AAA']);

        expect(mockInvoke).not.toHaveBeenCalled();

        await waitForDebounce();

        expect(mockInvoke).toHaveBeenCalledTimes(1);
        expect(mockInvoke).toHaveBeenCalledWith(['/covers/a.jpg', '/covers/b.png'], 300);

        const map = get(thumbnailUrlMap);
        expect(map['/covers/a.jpg']).toBe('asset://localhost/covers/thumbs/a_300.jpg');
        expect(map['/covers/b.png']).toBe('asset://localhost/covers/thumbs/b_300.jpg');

        // Re-requesting already cached paths does not trigger another IPC call
        requestThumbnails(['/covers/a.jpg', '/covers/b.png']);
        await waitForDebounce();
        expect(mockInvoke).toHaveBeenCalledTimes(1);
    });

    it('returns fallback immediately before cache populates and cached thumbnail once ready', async () => {
        mockInvoke.mockResolvedValue({
            '/covers/big.jpg': '/covers/thumbs/big_300.jpg',
        });

        const initial = resolveGridThumbnailSrc(
            '/covers/big.jpg',
            'asset://localhost/covers/big.jpg',
            get(thumbnailUrlMap),
        );
        expect(initial).toBe('asset://localhost/covers/big.jpg');

        await waitForDebounce();

        const after = resolveGridThumbnailSrc(
            '/covers/big.jpg',
            'asset://localhost/covers/big.jpg',
            get(thumbnailUrlMap),
        );
        expect(after).toBe('asset://localhost/covers/thumbs/big_300.jpg');
    });

    it('is a no-op outside Tauri', async () => {
        mockIsTauri = false;
        requestThumbnails(['/covers/a.jpg']);
        await waitForDebounce();
        expect(mockInvoke).not.toHaveBeenCalled();
    });
});
