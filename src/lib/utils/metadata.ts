import type { Track } from '$lib/api/tauri';

export interface TrackAudioProperties {
    sample_rate?: number;
    bit_depth?: number;
    channels?: number;
    overall_bitrate?: number;
    audio_bitrate?: number;
    file_size?: number;
    codec?: string;
    tag_types?: string[];
}

export type MetadataCategory =
    | 'general'
    | 'credits'
    | 'release'
    | 'musical'
    | 'identifiers'
    | 'custom';

export interface MetadataEntry {
    key: string;
    label: string;
    value: string;
    category: MetadataCategory;
    isCustom: boolean;
}

export interface ParsedTrackMetadata {
    rating: number | null;
    rawTags: Record<string, string>;
    entries: MetadataEntry[];
    byCategory: Record<MetadataCategory, MetadataEntry[]>;
    customEntries: MetadataEntry[];
    lyrics: string | null;
    tech: TrackAudioProperties | null;
    genre: string | null;
    year: string | null;
    bpm: string | null;
    initialKey: string | null;
    tagPlayCount: number | null;
}

export const KEY_LABELS: Record<string, string> = {
    TrackTitle: 'Title',
    TrackSubtitle: 'Subtitle',
    TrackArtist: 'Artist',
    TrackArtists: 'Artists',
    AlbumTitle: 'Album',
    AlbumArtist: 'Album Artist',
    AlbumArtists: 'Album Artists',
    SetSubtitle: 'Disc Subtitle',
    ShowName: 'Show Name',
    ContentGroup: 'Grouping',
    AppleId3v2ContentGroup: 'Grouping',
    TrackNumber: 'Track #',
    TrackTotal: 'Total Tracks',
    DiscNumber: 'Disc #',
    DiscTotal: 'Total Discs',
    Year: 'Year',
    RecordingDate: 'Date',
    ReleaseDate: 'Release Date',
    OriginalReleaseDate: 'Original Date',
    Genre: 'Genre',
    Rating: 'Rating',
    TagPlayCount: 'Embedded Play Count',
    Comment: 'Comment',
    Description: 'Description',
    Language: 'Language',
    Script: 'Script',
    FlagCompilation: 'Compilation',
    FlagPodcast: 'Podcast',
    ParentalAdvisory: 'Parental Advisory',
    // Credits & Composition
    Composer: 'Composer',
    Conductor: 'Conductor',
    Producer: 'Producer',
    Arranger: 'Arranger',
    Writer: 'Writer',
    Lyricist: 'Lyricist',
    Performer: 'Performer',
    Director: 'Director',
    Engineer: 'Engineer',
    MixEngineer: 'Mix Engineer',
    MixDj: 'Mix DJ',
    Remixer: 'Remixer',
    Work: 'Work',
    Movement: 'Movement',
    MovementNumber: 'Movement #',
    MovementTotal: 'Total Movements',
    OriginalAlbumTitle: 'Original Album',
    OriginalArtist: 'Original Artist',
    OriginalLyricist: 'Original Lyricist',
    // Release & Publishing
    Label: 'Label',
    Publisher: 'Publisher',
    CatalogNumber: 'Catalog #',
    ReleaseCountry: 'Country',
    OriginalMediaType: 'Media Type',
    OriginalFileName: 'Original Filename',
    CopyrightMessage: 'Copyright',
    License: 'License',
    FileOwner: 'Owner',
    EncodedBy: 'Encoded By',
    EncoderSoftware: 'Encoder',
    EncoderSettings: 'Encoder Settings',
    EncodingTime: 'Encoding Time',
    TaggingTime: 'Tagging Time',
    // Musical & ReplayGain
    Bpm: 'BPM',
    IntegerBpm: 'BPM',
    InitialKey: 'Musical Key',
    Mood: 'Mood',
    Color: 'Color',
    ReplayGainTrackGain: 'ReplayGain Track Gain',
    ReplayGainTrackPeak: 'ReplayGain Track Peak',
    ReplayGainAlbumGain: 'ReplayGain Album Gain',
    ReplayGainAlbumPeak: 'ReplayGain Album Peak',
    // Identifiers & URLs
    Isrc: 'ISRC',
    Barcode: 'Barcode',
    AcoustId: 'AcoustID',
    AcoustIdFingerprint: 'AcoustID Fingerprint',
    MusicBrainzRecordingId: 'MusicBrainz Recording ID',
    MusicBrainzTrackId: 'MusicBrainz Track ID',
    MusicBrainzReleaseId: 'MusicBrainz Release ID',
    MusicBrainzReleaseGroupId: 'MusicBrainz Release Group ID',
    MusicBrainzArtistId: 'MusicBrainz Artist ID',
    MusicBrainzReleaseArtistId: 'MusicBrainz Album Artist ID',
    MusicBrainzWorkId: 'MusicBrainz Work ID',
    MusicBrainzReleaseType: 'Release Type',
    TrackTitleSortOrder: 'Title Sort',
    TrackArtistSortOrder: 'Artist Sort',
    AlbumTitleSortOrder: 'Album Sort',
    AlbumArtistSortOrder: 'Album Artist Sort',
    ComposerSortOrder: 'Composer Sort',
    ShowNameSortOrder: 'Show Sort',
    AudioFileUrl: 'Audio File URL',
    AudioSourceUrl: 'Audio Source URL',
    CommercialInformationUrl: 'Commercial URL',
    CopyrightUrl: 'Copyright URL',
    TrackArtistUrl: 'Artist URL',
    RadioStationUrl: 'Radio Station URL',
    PaymentUrl: 'Payment URL',
    PublisherUrl: 'Publisher URL',
    InternetRadioStationName: 'Radio Station',
    InternetRadioStationOwner: 'Station Owner',
    PodcastDescription: 'Podcast Description',
    PodcastSeriesCategory: 'Podcast Category',
    PodcastUrl: 'Podcast URL',
    PodcastGlobalUniqueId: 'Podcast GUID',
    PodcastKeywords: 'Podcast Keywords',
    Lyrics: 'Lyrics',
    UnsyncLyrics: 'Unsynced Lyrics',
    AppleXid: 'Apple XID',
    Length: 'Tag Length',
};

const CATEGORY_MAP: Record<string, MetadataCategory> = {
    // General
    TrackTitle: 'general',
    TrackSubtitle: 'general',
    TrackArtist: 'general',
    TrackArtists: 'general',
    AlbumTitle: 'general',
    AlbumArtist: 'general',
    AlbumArtists: 'general',
    SetSubtitle: 'general',
    ShowName: 'general',
    ContentGroup: 'general',
    AppleId3v2ContentGroup: 'general',
    TrackNumber: 'general',
    TrackTotal: 'general',
    DiscNumber: 'general',
    DiscTotal: 'general',
    Year: 'general',
    RecordingDate: 'general',
    ReleaseDate: 'general',
    OriginalReleaseDate: 'general',
    Genre: 'general',
    Comment: 'general',
    Description: 'general',
    Language: 'general',
    Script: 'general',
    FlagCompilation: 'general',
    FlagPodcast: 'general',
    ParentalAdvisory: 'general',
    TagPlayCount: 'general',
    // Credits
    Composer: 'credits',
    Conductor: 'credits',
    Producer: 'credits',
    Arranger: 'credits',
    Writer: 'credits',
    Lyricist: 'credits',
    Performer: 'credits',
    Director: 'credits',
    Engineer: 'credits',
    MixEngineer: 'credits',
    MixDj: 'credits',
    Remixer: 'credits',
    Work: 'credits',
    Movement: 'credits',
    MovementNumber: 'credits',
    MovementTotal: 'credits',
    OriginalAlbumTitle: 'credits',
    OriginalArtist: 'credits',
    OriginalLyricist: 'credits',
    // Release
    Label: 'release',
    Publisher: 'release',
    CatalogNumber: 'release',
    ReleaseCountry: 'release',
    OriginalMediaType: 'release',
    OriginalFileName: 'release',
    CopyrightMessage: 'release',
    License: 'release',
    FileOwner: 'release',
    EncodedBy: 'release',
    EncoderSoftware: 'release',
    EncoderSettings: 'release',
    EncodingTime: 'release',
    TaggingTime: 'release',
    MusicBrainzReleaseType: 'release',
    // Musical & ReplayGain
    Bpm: 'musical',
    IntegerBpm: 'musical',
    InitialKey: 'musical',
    Mood: 'musical',
    Color: 'musical',
    ReplayGainTrackGain: 'musical',
    ReplayGainTrackPeak: 'musical',
    ReplayGainAlbumGain: 'musical',
    ReplayGainAlbumPeak: 'musical',
    // Identifiers & URLs
    Isrc: 'identifiers',
    Barcode: 'identifiers',
    AcoustId: 'identifiers',
    AcoustIdFingerprint: 'identifiers',
    MusicBrainzRecordingId: 'identifiers',
    MusicBrainzTrackId: 'identifiers',
    MusicBrainzReleaseId: 'identifiers',
    MusicBrainzReleaseGroupId: 'identifiers',
    MusicBrainzArtistId: 'identifiers',
    MusicBrainzReleaseArtistId: 'identifiers',
    MusicBrainzWorkId: 'identifiers',
    TrackTitleSortOrder: 'identifiers',
    TrackArtistSortOrder: 'identifiers',
    AlbumTitleSortOrder: 'identifiers',
    AlbumArtistSortOrder: 'identifiers',
    ComposerSortOrder: 'identifiers',
    ShowNameSortOrder: 'identifiers',
    AudioFileUrl: 'identifiers',
    AudioSourceUrl: 'identifiers',
    CommercialInformationUrl: 'identifiers',
    CopyrightUrl: 'identifiers',
    TrackArtistUrl: 'identifiers',
    RadioStationUrl: 'identifiers',
    PaymentUrl: 'identifiers',
    PublisherUrl: 'identifiers',
    InternetRadioStationName: 'identifiers',
    InternetRadioStationOwner: 'identifiers',
    PodcastDescription: 'identifiers',
    PodcastSeriesCategory: 'identifiers',
    PodcastUrl: 'identifiers',
    PodcastGlobalUniqueId: 'identifiers',
    PodcastKeywords: 'identifiers',
    AppleXid: 'identifiers',
    Length: 'identifiers',
};

// Display order priority inside General & Musical tabs
const KEY_ORDER: Record<string, number> = {
    TrackTitle: 1,
    TrackArtist: 2,
    AlbumTitle: 3,
    AlbumArtist: 4,
    TrackNumber: 5,
    TrackTotal: 6,
    DiscNumber: 7,
    DiscTotal: 8,
    Year: 9,
    RecordingDate: 10,
    Genre: 11,
    Comment: 12,
    Bpm: 1,
    InitialKey: 2,
    Mood: 3,
    Color: 4,
    ReplayGainTrackGain: 5,
    ReplayGainTrackPeak: 6,
    ReplayGainAlbumGain: 7,
    ReplayGainAlbumPeak: 8,
};

export function isStandardMetadataKey(key: string): boolean {
    return key in KEY_LABELS;
}

export function formatMetadataKey(key: string): string {
    if (KEY_LABELS[key]) return KEY_LABELS[key];
    // Convert snake_case / SCREAMING_SNAKE / PascalCase into clean Title Case
    if (/^[A-Z0-9_\- ]+$/.test(key)) {
        return key
            .replace(/[_-]+/g, ' ')
            .toLowerCase()
            .replace(/\b\w/g, (c) => c.toUpperCase())
            .trim();
    }
    return key
        .replace(/[_-]+/g, ' ')
        .replace(/([a-z0-9])([A-Z])/g, '$1 $2')
        .replace(/\s+/g, ' ')
        .trim();
}

export function formatSampleRate(hz?: number | null): string {
    if (!hz || hz <= 0) return '';
    const khz = hz / 1000;
    return Number.isInteger(khz) ? `${khz} kHz` : `${Number(khz.toFixed(1))} kHz`;
}

export function formatBitDepth(bits?: number | null): string {
    if (!bits || bits <= 0) return '';
    return `${bits}-bit`;
}

export function formatChannels(channels?: number | null): string {
    if (!channels || channels <= 0) return '';
    switch (channels) {
        case 1:
            return 'Mono';
        case 2:
            return 'Stereo';
        case 6:
            return '5.1 Surround';
        case 8:
            return '7.1 Surround';
        default:
            return `${channels} ch`;
    }
}

export function formatFileSize(bytes?: number | null): string {
    if (!bytes || bytes <= 0) return '';
    const units = ['B', 'KB', 'MB', 'GB'];
    let value = bytes;
    let unitIdx = 0;
    while (value >= 1024 && unitIdx < units.length - 1) {
        value /= 1024;
        unitIdx++;
    }
    return unitIdx === 0 ? `${value} B` : `${value.toFixed(value >= 100 ? 0 : 1)} ${units[unitIdx]}`;
}

export function formatAudioSpecPill(tech?: TrackAudioProperties | null): string {
    if (!tech) return '';
    const parts: string[] = [];
    if (tech.bit_depth) parts.push(formatBitDepth(tech.bit_depth));
    if (tech.sample_rate) parts.push(formatSampleRate(tech.sample_rate));
    return parts.join(' / ');
}

function parseRatingValue(raw: unknown): number | null {
    if (typeof raw === 'number' && Number.isFinite(raw)) {
        if (raw >= 1 && raw <= 5) return Math.round(raw);
        if (raw > 5 && raw <= 100) return Math.min(5, Math.max(1, Math.ceil(raw / 20)));
        return null;
    }
    if (typeof raw !== 'string') return null;
    const trimmed = raw.trim();
    if (!trimmed) return null;
    const num = Number(trimmed);
    if (!Number.isFinite(num) || num <= 0) return null;
    if (num <= 5) return Math.min(5, Math.max(1, Math.round(num)));
    if (num <= 100) return Math.min(5, Math.max(1, Math.ceil(num / 20)));
    return null;
}

const EMPTY_PARSED: ParsedTrackMetadata = {
    rating: null,
    rawTags: {},
    entries: [],
    byCategory: {
        general: [],
        credits: [],
        release: [],
        musical: [],
        identifiers: [],
        custom: [],
    },
    customEntries: [],
    lyrics: null,
    tech: null,
    genre: null,
    year: null,
    bpm: null,
    initialKey: null,
    tagPlayCount: null,
};

const PARSE_CACHE_LIMIT = 5000;
const parseCache = new Map<string, ParsedTrackMetadata>();

export function parseMetadataJson(rawJson: string | null | undefined): ParsedTrackMetadata {
    if (!rawJson) return EMPTY_PARSED;

    const cached = parseCache.get(rawJson);
    if (cached) return cached;

    let obj: Record<string, unknown>;
    try {
        const parsed = JSON.parse(rawJson);
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
            return EMPTY_PARSED;
        }
        obj = parsed as Record<string, unknown>;
    } catch {
        return EMPTY_PARSED;
    }

    const rawTags: Record<string, string> = {};
    const byCategory: Record<MetadataCategory, MetadataEntry[]> = {
        general: [],
        credits: [],
        release: [],
        musical: [],
        identifiers: [],
        custom: [],
    };
    let tech: TrackAudioProperties | null = null;
    let rating: number | null = null;
    let lyrics: string | null = null;
    let tagPlayCount: number | null = null;

    const KEY_ALIASES: Record<string, string> = {
        genre: 'Genre',
        genres: 'Genre',
        year: 'Year',
        release_date: 'ReleaseDate',
        releaseDate: 'ReleaseDate',
        recording_date: 'RecordingDate',
        recordingDate: 'RecordingDate',
        bpm: 'Bpm',
        label: 'Label',
        publisher: 'Publisher',
        isrc: 'Isrc',
        composer: 'Composer',
        comment: 'Comment',
        description: 'Description',
        language: 'Language',
        mood: 'Mood',
    };

    for (const [rawKey, val] of Object.entries(obj)) {
        if (rawKey === '_tech' && val && typeof val === 'object' && !Array.isArray(val)) {
            tech = val as TrackAudioProperties;
            continue;
        }
        if (rawKey.startsWith('_')) continue;

        const key = KEY_ALIASES[rawKey] ?? rawKey;

        if (key === 'Rating' || rawKey === 'rating') {
            rating = parseRatingValue(val);
            if (rating !== null) {
                rawTags['Rating'] = String(rating);
            }
            continue;
        }

        if (key === 'Popularimeter') {
            if (rating === null) {
                rating = parseRatingValue(val);
            }
            continue;
        }

        const strVal =
            typeof val === 'string'
                ? val.trim()
                : typeof val === 'number' || typeof val === 'boolean'
                  ? String(val)
                  : Array.isArray(val)
                    ? val
                          .map((item) => (typeof item === 'string' || typeof item === 'number' ? String(item).trim() : ''))
                          .filter(Boolean)
                          .join('; ')
                    : '';
        if (!strVal) continue;

        // If an alias maps to a canonical key already present, avoid duplicating entries
        if (rawTags[key] && rawKey !== key) continue;
        rawTags[key] = strVal;

        if (key === 'Lyrics' || key === 'UnsyncLyrics') {
            if (!lyrics || key === 'Lyrics') {
                lyrics = strVal;
            }
            continue;
        }

        if (key === 'TagPlayCount') {
            const pc = Number(strVal);
            if (Number.isFinite(pc) && pc > 0) tagPlayCount = Math.floor(pc);
        }

        const category: MetadataCategory = CATEGORY_MAP[key] ?? 'custom';
        const entry: MetadataEntry = {
            key,
            label: formatMetadataKey(key),
            value: strVal,
            category,
            isCustom: category === 'custom',
        };
        byCategory[category].push(entry);
    }

    // Stable, readable ordering inside each category
    for (const cat of Object.keys(byCategory) as MetadataCategory[]) {
        byCategory[cat].sort((a, b) => {
            const oa = KEY_ORDER[a.key] ?? 999;
            const ob = KEY_ORDER[b.key] ?? 999;
            if (oa !== ob) return oa - ob;
            return a.label.localeCompare(b.label);
        });
    }

    const entries = [
        ...byCategory.general,
        ...byCategory.credits,
        ...byCategory.release,
        ...byCategory.musical,
        ...byCategory.identifiers,
        ...byCategory.custom,
    ];

    const yearRaw = rawTags.Year || rawTags.RecordingDate || rawTags.ReleaseDate || null;
    const yearMatch = yearRaw ? yearRaw.match(/\d{4}/) : null;

    const result: ParsedTrackMetadata = {
        rating,
        rawTags,
        entries,
        byCategory,
        customEntries: byCategory.custom,
        lyrics,
        tech,
        genre: rawTags.Genre ?? null,
        year: yearMatch ? yearMatch[0] : null,
        bpm: rawTags.Bpm ?? rawTags.IntegerBpm ?? null,
        initialKey: rawTags.InitialKey ?? null,
        tagPlayCount,
    };

    if (parseCache.size >= PARSE_CACHE_LIMIT) {
        parseCache.clear();
    }
    parseCache.set(rawJson, result);
    return result;
}

export function parseTrackMetadata(track: Track | null | undefined): ParsedTrackMetadata {
    if (!track) return EMPTY_PARSED;
    const parsed = parseMetadataJson(track.metadata_json);
    const fallbackGenre = track.genre?.trim() || null;
    if (!parsed.genre && fallbackGenre) {
        const genreEntry: MetadataEntry = {
            key: 'Genre',
            label: KEY_LABELS.Genre,
            value: fallbackGenre,
            category: 'general',
            isCustom: false,
        };
        const general = [...parsed.byCategory.general, genreEntry].sort((a, b) => {
            const oa = KEY_ORDER[a.key] ?? 999;
            const ob = KEY_ORDER[b.key] ?? 999;
            if (oa !== ob) return oa - ob;
            return a.label.localeCompare(b.label);
        });
        return {
            ...parsed,
            genre: fallbackGenre,
            rawTags: { ...parsed.rawTags, Genre: fallbackGenre },
            byCategory: { ...parsed.byCategory, general },
            entries: [
                ...general,
                ...parsed.byCategory.credits,
                ...parsed.byCategory.release,
                ...parsed.byCategory.musical,
                ...parsed.byCategory.identifiers,
                ...parsed.byCategory.custom,
            ],
        };
    }
    return parsed;
}

export function normalizeGenreValue(genre?: string | string[] | null): string | null {
    if (!genre) return null;
    if (Array.isArray(genre)) {
        const joined = genre.map((g) => String(g || '').trim()).filter(Boolean).join('; ');
        return joined || null;
    }
    const trimmed = String(genre).trim();
    return trimmed || null;
}

export function extractYearString(value?: string | number | null): string | null {
    if (value == null) return null;
    const match = String(value).match(/\b(\d{4})\b/);
    return match ? match[1] : null;
}

export function buildExternalMetadataJson(input: {
    metadata_json?: string | Record<string, unknown> | null;
    genre?: string | string[] | null;
    genres?: string[] | null;
    year?: string | number | null;
    release_date?: string | null;
    releaseDate?: string | null;
}): string | undefined {
    let base: Record<string, unknown> = {};
    if (typeof input.metadata_json === 'string' && input.metadata_json.trim()) {
        try {
            const parsed = JSON.parse(input.metadata_json);
            if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
                base = { ...parsed };
            }
        } catch {
            // ignore malformed metadata_json
        }
    } else if (input.metadata_json && typeof input.metadata_json === 'object' && !Array.isArray(input.metadata_json)) {
        base = { ...input.metadata_json };
    }

    const genreStr = normalizeGenreValue(input.genre) ?? normalizeGenreValue(input.genres);
    if (genreStr && !base.Genre && !base.genre) {
        base.Genre = genreStr;
    }

    const releaseDate = (input.release_date || input.releaseDate || '').trim();
    if (releaseDate && !base.ReleaseDate && !base.release_date) {
        base.ReleaseDate = releaseDate;
    }

    const yearStr = extractYearString(input.year) ?? extractYearString(releaseDate);
    if (yearStr && !base.Year && !base.year) {
        base.Year = yearStr;
    }

    return Object.keys(base).length > 0 ? JSON.stringify(base) : undefined;
}

export function getTrackRating(track: Track | null | undefined): number | null {
    return parseTrackMetadata(track).rating;
}

export function getTrackGenre(track: Track | null | undefined): string | null {
    return parseTrackMetadata(track).genre ?? track?.genre ?? null;
}

export function getTrackYear(track: Track | null | undefined): string | null {
    return parseTrackMetadata(track).year;
}
