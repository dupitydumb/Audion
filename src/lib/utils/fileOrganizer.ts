import type { Track } from '$lib/api/tauri';
import { extractTrackYear } from '$lib/stores/smartPlaylists';
import { getTrackGenre } from '$lib/utils/metadata';

export interface OrganizerPreset {
    label: string;
    value: string;
}

export const ORGANIZER_PATTERN_PRESETS: OrganizerPreset[] = [
    {
        label: 'Album Artist / [Year - ]Album / [Disc-]Track - Title',
        value: '{AlbumArtist}/[{Year} - ]{Album}/[{Disc}-]{Track} - {Title}',
    },
    {
        label: 'Artist / [Year - ]Album / Track - Title',
        value: '{Artist}/[{Year} - ]{Album}/{Track} - {Title}',
    },
    {
        label: 'Artist / Album / Track - Title',
        value: '{Artist}/{Album}/{Track} - {Title}',
    },
    {
        label: 'Genre / Album Artist / Track - Title',
        value: '{Genre}/{AlbumArtist}/{Track} - {Title}',
    },
    {
        label: 'Format / Album Artist / Album / Track - Title',
        value: '{Format}/{AlbumArtist}/{Album}/{Track} - {Title}',
    },
    {
        label: 'Flat: Artist - Title',
        value: '{Artist} - {Title}',
    },
];

export interface OrganizePlanItem {
    track: Track;
    oldPath: string;
    newPath: string;
    changed: boolean;
    hasCollision: boolean;
}

export interface OrganizePlan {
    items: OrganizePlanItem[];
    collisionCount: number;
    moveCount: number;
}

export function isCueVirtualPath(path: string | null | undefined): boolean {
    return Boolean(path && /#cue=\d+-/i.test(path));
}

/**
 * Returns true only for real local audio files on disk (excluding remote/plugin URLs
 * and virtual CUE sheet sub-tracks that share a single album image file).
 */
export function isMovableLocalTrack(track: Track): boolean {
    return (
        (!track.source_type || track.source_type === 'local') &&
        Boolean(track.path) &&
        !/^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(track.path) &&
        !isCueVirtualPath(track.path)
    );
}

export function sanitizePathSegment(str: string): string {
    return (
        str
            .replace(/[<>:"/\\|?*\x00-\x1F]/g, '_')
            .replace(/\s+/g, ' ')
            .trim()
            .replace(/\.+$/, '') || 'Unknown'
    );
}

function parseRawMeta(track: Track): Record<string, string> {
    if (!track.metadata_json) return {};
    try {
        const parsed = JSON.parse(track.metadata_json) as Record<string, unknown>;
        const out: Record<string, string> = {};
        for (const [k, v] of Object.entries(parsed)) {
            if (v !== null && v !== undefined && String(v).trim() !== '') {
                out[k] = String(v).trim();
            }
        }
        return out;
    } catch {
        return {};
    }
}

function resolveTokenValue(
    token: string,
    track: Track,
    rawMeta: Record<string, string>,
    ext: string,
    strictOptional: boolean,
): string | null {
    const key = token.toLowerCase();
    switch (key) {
        case 'artist': {
            const val = track.artist?.trim();
            return val ? sanitizePathSegment(val) : strictOptional ? null : 'Unknown Artist';
        }
        case 'albumartist': {
            const val = rawMeta.AlbumArtist?.trim() || track.artist?.trim();
            return val ? sanitizePathSegment(val) : strictOptional ? null : 'Unknown Artist';
        }
        case 'album': {
            const val = track.album?.trim();
            return val ? sanitizePathSegment(val) : strictOptional ? null : 'Unknown Album';
        }
        case 'title': {
            const val = track.title?.trim();
            return val ? sanitizePathSegment(val) : strictOptional ? null : 'Untitled';
        }
        case 'genre': {
            const val = (getTrackGenre(track) || '').trim();
            return val ? sanitizePathSegment(val) : strictOptional ? null : 'Unknown Genre';
        }
        case 'label': {
            const val = rawMeta.Label?.trim();
            return val ? sanitizePathSegment(val) : strictOptional ? null : 'Unknown Label';
        }
        case 'year': {
            const year = extractTrackYear(track);
            return year ? String(year) : strictOptional ? null : '0000';
        }
        case 'track':
        case 'track:02': {
            if (track.track_number && track.track_number > 0) {
                return String(track.track_number).padStart(2, '0');
            }
            return strictOptional ? null : '00';
        }
        case 'disc':
        case 'disc:02': {
            if (track.disc_number && track.disc_number > 0) {
                return key === 'disc:02'
                    ? String(track.disc_number).padStart(2, '0')
                    : String(track.disc_number);
            }
            return strictOptional ? null : '1';
        }
        case 'format': {
            const fmt = (track.format?.trim() || ext.replace(/^\./, '')).toUpperCase();
            return fmt ? sanitizePathSegment(fmt) : strictOptional ? null : 'AUDIO';
        }
        default:
            return null;
    }
}

/**
 * Render a Picard-style naming pattern for a track.
 *
 * Supported tokens: `{Artist}`, `{AlbumArtist}`, `{Album}`, `{Title}`, `{Genre}`,
 * `{Year}`, `{Track}` / `{Track:02}`, `{Disc}` / `{Disc:02}`, `{Format}`, `{Label}`.
 *
 * Optional blocks wrapped in `[...]` (e.g. `[{Year} - ]`, `[{Disc}-]`) are omitted
 * cleanly whenever any token inside them is missing/unknown.
 */
export function computeTargetPath(track: Track, baseDir: string, pat: string): string {
    const normOld = track.path.replace(/\\/g, '/');
    const lastSlash = normOld.lastIndexOf('/');
    const fileName = lastSlash >= 0 ? normOld.slice(lastSlash + 1) : normOld;
    const dotIdx = fileName.lastIndexOf('.');
    const ext = dotIdx > 0 ? fileName.slice(dotIdx) : '';
    const rawMeta = parseRawMeta(track);

    // 1. Resolve optional `[...]` blocks first
    let rendered = pat.replace(/\[([^\[\]]+)\]/g, (_full, inner: string) => {
        let missing = false;
        const expanded = inner.replace(/\{([A-Za-z0-9:]+)\}/g, (tokMatch, tokName: string) => {
            const val = resolveTokenValue(tokName, track, rawMeta, ext, true);
            if (val === null) {
                missing = true;
                return '';
            }
            return val;
        });
        return missing ? '' : expanded;
    });

    // 2. Resolve required `{Token}` placeholders outside brackets
    rendered = rendered.replace(/\{([A-Za-z0-9:]+)\}/g, (tokMatch, tokName: string) => {
        const val = resolveTokenValue(tokName, track, rawMeta, ext, false);
        return val ?? tokMatch;
    });

    // Clean duplicate slashes or empty segments introduced by omitted optional blocks
    const cleanRel = rendered
        .replace(/\\/g, '/')
        .split('/')
        .map((seg) => seg.trim())
        .filter((seg) => seg.length > 0)
        .join('/');

    const cleanBase = baseDir.replace(/\\/g, '/').replace(/\/+$/, '');
    return `${cleanBase}/${cleanRel}${ext}`;
}

function appendCollisionSuffix(targetPath: string, suffixNum: number): string {
    const lastSlash = targetPath.lastIndexOf('/');
    const dir = lastSlash >= 0 ? targetPath.slice(0, lastSlash + 1) : '';
    const file = lastSlash >= 0 ? targetPath.slice(lastSlash + 1) : targetPath;
    const dotIdx = file.lastIndexOf('.');
    if (dotIdx > 0) {
        return `${dir}${file.slice(0, dotIdx)} (${suffixNum})${file.slice(dotIdx)}`;
    }
    return `${dir}${file} (${suffixNum})`;
}

/**
 * Compute a dry-run move plan for local tracks with case-insensitive collision detection
 * and optional automatic `(2)` disambiguation.
 */
export function buildOrganizePlan(
    tracks: Track[],
    baseDir: string,
    pattern: string,
    autoResolveCollisions = false,
): OrganizePlan {
    const rawItems = tracks.map((track) => {
        const oldPath = track.path.replace(/\\/g, '/');
        const newPath = computeTargetPath(track, baseDir || '.', pattern);
        return { track, oldPath, newPath, changed: oldPath !== newPath, hasCollision: false };
    });

    if (autoResolveCollisions) {
        const usedLower = new Set<string>();
        for (const item of rawItems) {
            let candidate = item.newPath;
            let suffix = 2;
            while (usedLower.has(candidate.toLowerCase())) {
                candidate = appendCollisionSuffix(item.newPath, suffix++);
            }
            item.newPath = candidate;
            item.changed = item.oldPath !== item.newPath;
            usedLower.add(candidate.toLowerCase());
        }
    }

    const counts = new Map<string, number>();
    for (const item of rawItems) {
        const key = item.newPath.toLowerCase();
        counts.set(key, (counts.get(key) ?? 0) + 1);
    }

    let collisionCount = 0;
    let moveCount = 0;
    for (const item of rawItems) {
        if ((counts.get(item.newPath.toLowerCase()) ?? 0) > 1) {
            item.hasCollision = true;
            collisionCount++;
        }
        if (item.changed) {
            moveCount++;
        }
    }

    return { items: rawItems, collisionCount, moveCount };
}

/**
 * Group track array indices by their normalized parent directory for album/folder clustering.
 */
export function groupTrackIndicesByFolder(tracks: Track[]): Map<string, number[]> {
    const groups = new Map<string, number[]>();
    tracks.forEach((track, idx) => {
        const norm = (track.path || '').replace(/\\/g, '/');
        const slash = norm.lastIndexOf('/');
        const dir = slash >= 0 ? norm.slice(0, slash) : '';
        const list = groups.get(dir) ?? [];
        list.push(idx);
        groups.set(dir, list);
    });
    return groups;
}

/**
 * Pick the dominant MusicBrainz Release ID shared across multiple tracks in the same folder.
 * Returns `null` unless a release ID appears in at least 2 tracks.
 */
export function pickClusterReleaseId(candidateReleaseLists: string[][]): string | null {
    const freq = new Map<string, number>();
    for (const list of candidateReleaseLists) {
        const unique = new Set(list.filter((id) => Boolean(id && id.trim())));
        for (const id of unique) {
            freq.set(id, (freq.get(id) ?? 0) + 1);
        }
    }
    let bestId: string | null = null;
    let bestCount = 1;
    for (const [id, count] of freq.entries()) {
        if (count > bestCount) {
            bestCount = count;
            bestId = id;
        }
    }
    return bestId;
}
