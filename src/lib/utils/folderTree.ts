import type { Track } from '$lib/api/tauri';

export interface FolderNode {
    /** Display name of the folder segment (preserves original casing of first seen track) */
    name: string;
    /** Canonical lookup key used inside parent.subfolders (lowercased on Windows/UNC paths) */
    key: string;
    /** Normalized virtual path from tree root (for Svelte keyed each blocks) */
    path: string;
    /** Reconstructed filesystem path suitable for revealItemInDir / scanFolder (empty on virtual root) */
    fsPath: string;
    subfolders: Map<string, FolderNode>;
    tracks: Track[];
    totalTracks: number;
}

export interface BuildFolderTreeOptions {
    /** Include external/streaming tracks that have been downloaded to a local file (`track.local_src`) */
    includeDownloaded?: boolean;
    /** Optional registered root folder paths from `get_music_folders` */
    registeredRoots?: string[];
    /** Display name for the virtual root container */
    rootName?: string;
}

const URI_SCHEME_RE = /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//;
const WINDOWS_DRIVE_RE = /^[a-zA-Z]:(?:[\\/]|$)/;
const WINDOWS_VERBATIM_RE = /^\\\\\?\\/;

const NATURAL_COLLATOR = new Intl.Collator(undefined, {
    numeric: true,
    sensitivity: 'base',
});

export function compareNatural(a: string, b: string): number {
    return NATURAL_COLLATOR.compare(a, b);
}

/**
 * Returns true if the given path string is a remote/virtual URI (http://, https://, subsonic://, etc.)
 * rather than a local or network filesystem path.
 */
export function isUriPath(raw: string | null | undefined): boolean {
    if (!raw) return false;
    return URI_SCHEME_RE.test(raw.trim());
}

/**
 * Resolve the filesystem path to place a track in the folder tree, or null if it has no local path.
 */
export function resolveTrackFsPath(
    track: Track,
    includeDownloaded = false,
): string | null {
    const isLocal = !track.source_type || track.source_type === 'local';
    if (isLocal) {
        const p = (track.path || '').trim();
        if (!p || isUriPath(p)) return null;
        return p;
    }
    if (includeDownloaded && track.local_src) {
        const p = track.local_src.trim();
        if (!p || isUriPath(p)) return null;
        return p;
    }
    return null;
}

export interface ParsedFsPath {
    /** Directory segments (excluding filename) */
    segments: string[];
    /** True if Windows drive or UNC path (case-insensitive segment keys) */
    isWindows: boolean;
    /** True if UNC network path (\\server\share) */
    isUnc: boolean;
    /** True if POSIX absolute path (/...) */
    isPosixAbsolute: boolean;
}

/**
 * Normalize a filesystem path and split its directory portion into segments,
 * preserving UNC `\\server\share` prefixes and Windows drive letters.
 */
export function parseDirectoryPath(rawPath: string): ParsedFsPath {
    let cleaned = rawPath.trim();
    if (WINDOWS_VERBATIM_RE.test(cleaned)) {
        cleaned = cleaned.replace(/^\\\\\?\\UNC\\/i, '\\\\').replace(WINDOWS_VERBATIM_RE, '');
    }

    const isUnc = cleaned.startsWith('\\\\') || cleaned.startsWith('//');
    const isWindowsDrive = WINDOWS_DRIVE_RE.test(cleaned);
    const isWindows = isUnc || isWindowsDrive || cleaned.includes('\\');
    const isPosixAbsolute = !isUnc && !isWindowsDrive && cleaned.startsWith('/');

    let norm: string;
    if (isUnc) {
        const body = cleaned.replace(/^[\\/]+/, '').replace(/\\/g, '/').replace(/\/+/g, '/');
        norm = '//' + body;
    } else {
        norm = cleaned.replace(/\\/g, '/').replace(/\/+/g, '/');
    }

    const lastSlash = norm.lastIndexOf('/');
    // Handle root-level file (e.g. "/song.mp3") or no directory separator
    if (lastSlash < 0) {
        return { segments: ['Root'], isWindows, isUnc, isPosixAbsolute };
    }
    if (isPosixAbsolute && lastSlash === 0) {
        return { segments: ['/'], isWindows: false, isUnc: false, isPosixAbsolute: true };
    }

    const dir = isUnc ? norm.slice(2, lastSlash) : norm.slice(0, lastSlash);
    const parts = dir.split('/').filter(Boolean);

    if (parts.length === 0) {
        return {
            segments: [isPosixAbsolute ? '/' : 'Root'],
            isWindows,
            isUnc,
            isPosixAbsolute,
        };
    }

    if (isUnc && parts.length >= 1) {
        // Keep server name visibly distinct as `//server`
        parts[0] = `//${parts[0]}`;
    }

    return { segments: parts, isWindows, isUnc, isPosixAbsolute };
}

function buildFsPath(segments: string[], meta: ParsedFsPath): string {
    if (segments.length === 0) return '';
    if (meta.isUnc) {
        const [first, ...rest] = segments;
        const server = first.replace(/^\/\//, '');
        const joined = [server, ...rest].join('\\');
        return `\\\\${joined}`;
    }
    if (meta.isWindows) {
        if (segments.length === 1 && /^[a-zA-Z]:$/.test(segments[0])) {
            return `${segments[0]}\\`;
        }
        return segments.join('\\');
    }
    if (meta.isPosixAbsolute) {
        if (segments.length === 1 && segments[0] === '/') return '/';
        return '/' + segments.join('/');
    }
    return segments.join('/');
}

function normalizeRootPath(raw: string): { keyPath: string; displaySegments: string[]; meta: ParsedFsPath } | null {
    const trimmed = raw.trim().replace(/[\\/]+$/, '');
    if (!trimmed || isUriPath(trimmed)) return null;
    // Append a dummy filename so parseDirectoryPath treats the whole root as directory segments
    const parsed = parseDirectoryPath(`${trimmed}/__placeholder__`);
    const keyPath = parsed.segments
        .map((s) => (parsed.isWindows ? s.toLowerCase() : s))
        .join('/');
    return { keyPath, displaySegments: parsed.segments, meta: parsed };
}

/**
 * Build a virtual folder hierarchy from tracks.
 * - Filters out remote URIs cleanly (FB-03).
 * - Preserves UNC paths and folds Windows path casing without duplicating folders (FB-06, FB-07).
 * - Optionally includes downloaded external tracks via `track.local_src` (FB-01).
 * - Collapses redundant single-child ancestor chains unless a registered music root is reached (FB-08).
 */
export function buildFolderTree(
    allTracks: Track[],
    options: BuildFolderTreeOptions = {},
): FolderNode {
    const {
        includeDownloaded = false,
        registeredRoots = [],
        rootName = 'Folders',
    } = options;

    const root: FolderNode = {
        name: rootName,
        key: '',
        path: '',
        fsPath: '',
        subfolders: new Map(),
        tracks: [],
        totalTracks: 0,
    };

    const registeredKeyPaths = new Set<string>();
    for (const r of registeredRoots) {
        const parsedRoot = normalizeRootPath(r);
        if (parsedRoot) registeredKeyPaths.add(parsedRoot.keyPath);
    }

    for (const track of allTracks) {
        const fsPath = resolveTrackFsPath(track, includeDownloaded);
        if (!fsPath) continue;

        const parsed = parseDirectoryPath(fsPath);
        let node = root;
        node.totalTracks++;
        let accKeyPath = '';
        const accDisplaySegs: string[] = [];

        for (const seg of parsed.segments) {
            const segKey = parsed.isWindows ? seg.toLowerCase() : seg;
            accKeyPath = accKeyPath ? `${accKeyPath}/${segKey}` : segKey;
            accDisplaySegs.push(seg);

            let child = node.subfolders.get(segKey);
            if (!child) {
                child = {
                    name: seg,
                    key: segKey,
                    path: accKeyPath,
                    fsPath: buildFsPath(accDisplaySegs, parsed),
                    subfolders: new Map(),
                    tracks: [],
                    totalTracks: 0,
                };
                node.subfolders.set(segKey, child);
            }
            child.totalTracks++;
            node = child;
        }
        node.tracks.push(track);
    }

    // Collapse single-child root chains (e.g. /Users/name/Music -> start directly at Music),
    // stopping if we land on a registered music root.
    let effectiveRoot = root;
    while (
        effectiveRoot.tracks.length === 0 &&
        effectiveRoot.subfolders.size === 1
    ) {
        if (effectiveRoot.path && registeredKeyPaths.has(effectiveRoot.path)) {
            break;
        }
        const onlyChild = Array.from(effectiveRoot.subfolders.values())[0];
        effectiveRoot = onlyChild;
    }

    return effectiveRoot;
}

/**
 * Traverse a trail of folder keys (or display names for backward compatibility) from the root.
 */
export function resolveTrailNode(
    root: FolderNode,
    trail: string[],
): { node: FolderNode; validTrail: string[] } {
    let node = root;
    const validTrail: string[] = [];
    for (const seg of trail) {
        let next = node.subfolders.get(seg);
        if (!next) {
            // Fallback: case-insensitive / display-name lookup
            const lower = seg.toLowerCase();
            next = node.subfolders.get(lower);
            if (!next) {
                for (const child of node.subfolders.values()) {
                    if (child.name === seg || child.name.toLowerCase() === lower) {
                        next = child;
                        break;
                    }
                }
            }
        }
        if (!next) break;
        node = next;
        validTrail.push(next.key);
    }
    return { node, validTrail };
}

/**
 * Sort tracks naturally by filename/path (handles `2 - Song.mp3` before `10 - Song.mp3`).
 */
export function sortFolderTracks(tracks: Track[]): Track[] {
    return [...tracks].sort((a, b) => {
        const pa = a.local_src || a.path || '';
        const pb = b.local_src || b.path || '';
        return compareNatural(pa, pb);
    });
}

/**
 * Sort child folders naturally by display name.
 */
export function sortSubfolders(node: FolderNode): FolderNode[] {
    return Array.from(node.subfolders.values()).sort((a, b) =>
        compareNatural(a.name, b.name),
    );
}

/**
 * Collect all tracks inside a folder node recursively in natural display order.
 */
export function collectRecursiveTracks(node: FolderNode): Track[] {
    const out = sortFolderTracks(node.tracks);
    for (const child of sortSubfolders(node)) {
        out.push(...collectRecursiveTracks(child));
    }
    return out;
}

/**
 * Unbiased Fisher-Yates shuffle (returns a new array).
 */
export function shuffleArray<T>(items: readonly T[]): T[] {
    const arr = [...items];
    for (let i = arr.length - 1; i > 0; i--) {
        const j = Math.floor(Math.random() * (i + 1));
        [arr[i], arr[j]] = [arr[j], arr[i]];
    }
    return arr;
}
