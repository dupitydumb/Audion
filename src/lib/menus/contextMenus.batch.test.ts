import { describe, it, expect, beforeEach } from 'vitest';
import { get } from 'svelte/store';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { Track } from '$lib/api/tauri';
import {
    batchMetadataModal,
    openBatchMetadataModal,
    closeBatchMetadataModal,
} from '$lib/stores/ui';

function makeTrack(id: number, title: string): Track {
    return {
        id,
        path: `/music/${title}.flac`,
        title,
        artist: 'Artist',
        album: 'Album',
        duration: 180,
    } as Track;
}

describe('Batch Edit Metadata context menu integration', () => {
    beforeEach(() => {
        closeBatchMetadataModal();
    });

    it('opens batchMetadataModal with editable library tracks (id > 0) and closes cleanly', () => {
        expect(get(batchMetadataModal)).toEqual({ open: false, tracks: [] });

        // Empty or unsaved-only arrays should not open the modal
        openBatchMetadataModal([]);
        expect(get(batchMetadataModal).open).toBe(false);

        openBatchMetadataModal([makeTrack(-1, 'Unsaved Stream')]);
        expect(get(batchMetadataModal).open).toBe(false);

        // Mixed selection filters out unsaved tracks (id <= 0)
        const t1 = makeTrack(10, 'Track One');
        const t2 = makeTrack(11, 'Track Two');
        openBatchMetadataModal([t1, makeTrack(0, 'Catalog'), t2]);

        const state = get(batchMetadataModal);
        expect(state.open).toBe(true);
        expect(state.tracks.map((t) => t.id)).toEqual([10, 11]);

        closeBatchMetadataModal();
        expect(get(batchMetadataModal)).toEqual({ open: false, tracks: [] });
    });

    it('wires Batch Edit Metadata into track, album, artist, and playlist context menus and mounts globally', () => {
        const cmSrc = readFileSync(resolve(process.cwd(), 'src/lib/menus/contextMenus.ts'), 'utf8');
        const pageSrc = readFileSync(resolve(process.cwd(), 'src/routes/+page.svelte'), 'utf8');

        expect(cmSrc).toContain('openBatchMetadataModal');
        expect(cmSrc).toContain("contextMenu.batchEditMetadata");
        expect(cmSrc).toContain('openBatchMetadataModal(bulkTracks.filter((tr) => tr.id > 0))');
        expect(cmSrc).toContain('openBatchMetadataModal(albumTracks)');
        expect(cmSrc).toContain('openBatchMetadataModal(artistTracks)');
        expect(cmSrc).toContain('openBatchMetadataModal(editable)');

        expect(pageSrc).toContain('import BatchMetadataModal from "$lib/components/BatchMetadataModal.svelte"');
        expect(pageSrc).toContain('open={$batchMetadataModal.open}');
        expect(pageSrc).toContain('selectedTracks={$batchMetadataModal.tracks}');
    });
});
