// Liked tracks store - manages liked songs state
import { writable, derived, get } from 'svelte/store';
import { likeTrack, unlikeTrack, getLikedTrackIds } from '$lib/api/tauri';
import { currentTrack } from '$lib/stores/player';
import { refreshAll } from '$lib/stores/library';
import { invoke } from '@tauri-apps/api/core';

// Set of liked track IDs for O(1) lookups
export const likedTrackIds = writable<Set<number>>(new Set());

// Derived count
export const likedCount = derived(likedTrackIds, ($ids) => $ids.size);

// whether the currently playing track is liked
// derived so every consumer (player bar, mobile sheet, android notification)
// reads the same value instead of tracking it separately
export const currentTrackLiked = derived(
    [currentTrack, likedTrackIds],
    ([$currentTrack, $likedTrackIds]) => ($currentTrack ? $likedTrackIds.has($currentTrack.id) : false)
);

// toggle like state of whichever track is currently playing
// no-ops if nothing is playing
export async function toggleCurrentTrackLike(): Promise<void> {
    const track = get(currentTrack);
    if (!track) return;
    await toggleLike(track.id);
}

// Load all liked track IDs from backend (call on app init)
export async function loadLikedTracks(): Promise<void> {
    try {
        const ids = await getLikedTrackIds();
        likedTrackIds.set(new Set(ids));
    } catch (error) {
        console.error('[Liked] Failed to load liked tracks:', error);
    }
}

// Check if a track is liked (synchronous from store)
export function isLiked(trackId: number): boolean {
    return get(likedTrackIds).has(trackId);
}

// Toggle like for a track object
export async function toggleLikeTrack(track: { id: number }): Promise<void> {
    await toggleLike(track.id);
}

// Toggle like/unlike a track
export async function toggleLike(trackId: number): Promise<void> {
    const playing = get(currentTrack);
    let targetId = trackId;

    // Locate candidate external track from currentTrack or queue if not yet persisted in SQLite
    let externalCandidate: any =
        playing && (playing.id === trackId || (playing as any).track_id === trackId)
            ? playing
            : undefined;
    if (!externalCandidate) {
        const { queue: playerQueue } = await import('$lib/stores/player');
        externalCandidate = get(playerQueue).find(
            (t) => t.id === trackId || (t as any).track_id === trackId,
        );
    }

    if (externalCandidate?.source_type && externalCandidate.source_type !== 'local' && externalCandidate.external_id) {
        const { isUnsyncedSubsonicId } = await import('$lib/services/subsonic-track-mapper');
        const needsPersist =
            targetId < 0 ||
            isUnsyncedSubsonicId(targetId) ||
            externalCandidate === playing;
        if (needsPersist) {
            try {
                const dbId = await invoke<number>('add_external_track', {
                    track: {
                        title: externalCandidate.title,
                        artist: externalCandidate.artist,
                        album: externalCandidate.album || null,
                        duration: externalCandidate.duration || null,
                        cover_url: externalCandidate.cover_url || null,
                        source_type: externalCandidate.source_type,
                        external_id: externalCandidate.external_id,
                        format: externalCandidate.format || null,
                        bitrate: externalCandidate.bitrate || null,
                        stream_url: (externalCandidate as any).stream_url || null,
                        track_number: externalCandidate.track_number || null,
                        disc_number: externalCandidate.disc_number || null,
                        musicbrainz_recording_id: (externalCandidate as any).musicbrainz_recording_id || null,
                        metadata_json: (externalCandidate as any).metadata_json ? JSON.stringify((externalCandidate as any).metadata_json) : null,
                    }
                });
                if (typeof dbId === 'number' && dbId > 0) {
                    targetId = dbId;
                    if (externalCandidate.id !== dbId) {
                        externalCandidate.id = dbId;
                        if (externalCandidate === playing) {
                            currentTrack.set(playing);
                        }
                    }
                }
            } catch (err) {
                console.warn('[Liked] Failed to ensure external track is in DB before like:', err);
            }
        }
    }

    const currentIds = get(likedTrackIds);
    const wasLiked = currentIds.has(targetId);

    // Optimistic update
    const newIds = new Set(currentIds);
    if (wasLiked) {
        newIds.delete(targetId);
    } else {
        newIds.add(targetId);
    }
    likedTrackIds.set(newIds);

    try {
        if (wasLiked) {
            await unlikeTrack(targetId);
        } else {
            await likeTrack(targetId);
        }

        // Two-way star sync for Subsonic tracks (fire-and-forget non-fatal)
        void (async () => {
            try {
                let candidate = playing && playing.id === targetId ? playing : undefined;
                if (!candidate) {
                    const { tracks: libTracks } = await import('$lib/stores/library');
                    candidate = get(libTracks).find((t) => t.id === targetId);
                }
                if (candidate?.source_type === 'subsonic' && candidate.external_id) {
                    const { subsonicConnected, subsonicStar, subsonicUnstar } = await import('$lib/stores/subsonic');
                    if (get(subsonicConnected)) {
                        if (wasLiked) await subsonicUnstar(candidate.external_id);
                        else await subsonicStar(candidate.external_id);
                    }
                }
            } catch (syncErr) {
                console.warn('[Liked] Subsonic star sync failed (non-fatal):', syncErr);
            }
        })();

        refreshAll().catch(() => {});
    } catch (error) {
        console.error('[Liked] Failed to toggle like:', error);
        // Revert on error
        likedTrackIds.set(currentIds);
    }
}

// fans out individual unlikeTrack call
// clears the store optimistically, then restores
// only the ids whose backend call actually failed
// returns the number of tracks that failed to unlike (0 = full success)
// Never rejects: a partial failure isn't a single error to throw, it's a
// per-track outcome the caller may want to report (e.g. a toast)
export async function unlikeAll(): Promise<number> {
    const currentIds = get(likedTrackIds);
    if (currentIds.size === 0) return 0;

    const idsToUnlike = Array.from(currentIds);

    // optimistic clear
    likedTrackIds.set(new Set());

    // chunk requests instead of firing hundreds/thousands of concurrent IPC
    // calls at once for a large liked-songs library
    const CHUNK_SIZE = 25;
    const results: PromiseSettledResult<unknown>[] = [];
    for (let i = 0; i < idsToUnlike.length; i += CHUNK_SIZE) {
        const chunk = idsToUnlike.slice(i, i + CHUNK_SIZE);
        const chunkResults = await Promise.allSettled(chunk.map((id) => unlikeTrack(id)));
        results.push(...chunkResults);
    }

    const failedIds = idsToUnlike.filter((_, i) => results[i].status === 'rejected');

    if (failedIds.length > 0) {
        console.error(
            `[Liked] Failed to unlike ${failedIds.length} of ${idsToUnlike.length} tracks:`,
            results
                .map((r, i) => (r.status === 'rejected' ? { id: idsToUnlike[i], reason: r.reason } : null))
                .filter(Boolean),
        );
        // restore only the ones that actually failed
        // preserving any likes added by other code while this was in flight
        likedTrackIds.update((ids) => {
            const restored = new Set(ids);
            for (const id of failedIds) restored.add(id);
            return restored;
        });
    }

    // Two-way Subsonic unstar sync for successfully unliked Subsonic tracks (non-fatal)
    const failedSet = new Set(failedIds);
    const succeededIds = idsToUnlike.filter((id) => !failedSet.has(id));
    if (succeededIds.length > 0) {
        void (async () => {
            try {
                const { subsonicConnected, subsonicUnstar } = await import('$lib/stores/subsonic');
                if (!get(subsonicConnected)) return;
                const { tracks: libTracks } = await import('$lib/stores/library');
                const succeededSet = new Set(succeededIds);
                const subsonicExternalIds = get(libTracks)
                    .filter((t) => succeededSet.has(t.id) && t.source_type === 'subsonic' && t.external_id)
                    .map((t) => t.external_id as string);
                for (let i = 0; i < subsonicExternalIds.length; i += CHUNK_SIZE) {
                    await Promise.allSettled(
                        subsonicExternalIds.slice(i, i + CHUNK_SIZE).map((extId) => subsonicUnstar(extId)),
                    );
                }
            } catch (syncErr) {
                console.warn('[Liked] Subsonic unlikeAll sync failed (non-fatal):', syncErr);
            }
        })();
    }

    return failedIds.length;
}