//! Format-aware metadata extraction, rating normalization, and technical audio properties.
//!
//! `lofty::tag::Tag` converts format-specific tags into ~100 standard `ItemKey`s and discards
//! custom/user-defined tags (ID3v2 `TXXX`, custom Vorbis comments, MP4 freeform `----` atoms,
//! APEv2 custom keys). This module captures BOTH all standard `ItemKey`s AND every custom
//! user-defined tag, normalizes cross-format star ratings (foobar2000 1-5, POPM 0-255,
//! MusicBee/MP4 0-100, FMPS 0.0-1.0), and records immutable technical audio properties under `_tech`.

use lofty::ape::ApeFile;
use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::flac::FlacFile;
use lofty::id3::v2::{Frame, Id3v2Tag};
use lofty::mp4::{AtomData, AtomIdent, Ilst, Mp4File};
use lofty::mpeg::MpegFile;
use lofty::ogg::{OpusFile, VorbisComments, VorbisFile};
use lofty::properties::FileProperties;
use lofty::tag::{ItemKey, ItemValue, Tag, TagType};
use serde_json::{Map, Value};
use std::fs::File;
use std::path::Path;

pub struct ExtractedTags {
    pub metadata_json: Option<String>,
    pub genre: Option<String>,
    pub rating: Option<u8>,
}

/// Map an ID3v2 POPM rating byte (0..=255) to 1..=5 stars using the standard
/// Windows Media Player / MusicBee / foobar2000 mapping.
pub fn popm_byte_to_stars(byte: u8) -> Option<u8> {
    match byte {
        0 => None,
        1..=31 => Some(1),
        32..=95 => Some(2),
        96..=159 => Some(3),
        160..=223 => Some(4),
        224..=255 => Some(5),
    }
}

/// Map a 1..=5 star rating to the standard ID3v2 POPM byte.
pub fn stars_to_popm_byte(stars: u8) -> u8 {
    match stars.clamp(1, 5) {
        1 => 1,
        2 => 64,
        3 => 128,
        4 => 196,
        _ => 255,
    }
}

/// Map a 1..=5 star rating to a 0..=100 percentage (used by MP4 `rate` / MusicBee).
pub fn stars_to_percent(stars: u8) -> u8 {
    stars.clamp(1, 5) * 20
}

/// Parse a textual or numeric rating value into a normalized 1..=5 star rating.
///
/// Supports:
/// - Star glyphs (e.g. `"★★★"`, `"★★★★☆"`)
/// - `FMPS_RATING` float `0.0..=1.0` (e.g. `"0.8"` -> 4)
/// - foobar2000 / Picard / Mp3tag `1..=5` (and half-stars like `"4.5"` -> 5)
/// - MusicBee / MediaMonkey / MP4 `rate` `6..=100` (e.g. `"80"` -> 4)
/// - Raw POPM byte `101..=255` (e.g. `"196"` -> 4)
pub fn parse_rating_stars(raw: &str, is_fmps: bool) -> Option<u8> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Handle literal star characters if a tagger wrote them
    let filled_stars = trimmed.chars().filter(|&c| c == '★' || c == '*').count();
    if filled_stars > 0 && trimmed.chars().all(|c| matches!(c, '★' | '☆' | '*' | ' ')) {
        return Some((filled_stars as u8).clamp(1, 5));
    }

    // Handle "4/5" or "80/100" fraction syntax
    if let Some((num_s, den_s)) = trimmed.split_once('/') {
        if let (Ok(num), Ok(den)) = (num_s.trim().parse::<f64>(), den_s.trim().parse::<f64>()) {
            if den > 0.0 && num > 0.0 {
                let ratio = (num / den).clamp(0.0, 1.0);
                let stars = (ratio * 5.0).round() as u8;
                return Some(stars.clamp(1, 5));
            }
            return None;
        }
    }

    let val: f64 = trimmed.parse().ok()?;
    if !val.is_finite() || val <= 0.0 {
        return None;
    }

    if is_fmps || (val < 1.0 && val > 0.0) {
        let stars = (val * 5.0).round() as u8;
        return Some(stars.clamp(1, 5));
    }

    if val <= 5.0 {
        let stars = val.round() as u8;
        return Some(stars.clamp(1, 5));
    }

    if val <= 100.0 {
        let stars = (val / 20.0).ceil() as u8;
        return Some(stars.clamp(1, 5));
    }

    if val <= 255.0 {
        return popm_byte_to_stars(val.round() as u8);
    }

    None
}

/// Extract the primary Genre value from a serialized `metadata_json` string.
pub fn extract_genre_from_json(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    let map = serde_json::from_str::<Map<String, Value>>(raw).ok()?;
    for key in ["Genre", "genre", "genres"] {
        if let Some(val) = map.get(key) {
            if let Some(s) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                return Some(s.to_string());
            }
            if let Some(arr) = val.as_array() {
                let parts: Vec<&str> = arr
                    .iter()
                    .filter_map(|v| v.as_str().map(str::trim))
                    .filter(|s| !s.is_empty())
                    .collect();
                if !parts.is_empty() {
                    return Some(parts.join("; "));
                }
            }
        }
    }
    None
}

/// Lookup a standard Lofty `ItemKey` by its canonical PascalCase name (matching `format!("{:?}", key)`).
pub fn item_key_from_name(name: &str) -> Option<ItemKey> {
    match name {
        "AlbumTitle" => Some(ItemKey::AlbumTitle),
        "SetSubtitle" => Some(ItemKey::SetSubtitle),
        "ShowName" => Some(ItemKey::ShowName),
        "ContentGroup" => Some(ItemKey::ContentGroup),
        "TrackTitle" => Some(ItemKey::TrackTitle),
        "TrackSubtitle" => Some(ItemKey::TrackSubtitle),
        "OriginalAlbumTitle" => Some(ItemKey::OriginalAlbumTitle),
        "OriginalArtist" => Some(ItemKey::OriginalArtist),
        "OriginalLyricist" => Some(ItemKey::OriginalLyricist),
        "AlbumTitleSortOrder" => Some(ItemKey::AlbumTitleSortOrder),
        "AlbumArtistSortOrder" => Some(ItemKey::AlbumArtistSortOrder),
        "TrackTitleSortOrder" => Some(ItemKey::TrackTitleSortOrder),
        "TrackArtistSortOrder" => Some(ItemKey::TrackArtistSortOrder),
        "ShowNameSortOrder" => Some(ItemKey::ShowNameSortOrder),
        "ComposerSortOrder" => Some(ItemKey::ComposerSortOrder),
        "AlbumArtist" => Some(ItemKey::AlbumArtist),
        "AlbumArtists" => Some(ItemKey::AlbumArtists),
        "TrackArtist" => Some(ItemKey::TrackArtist),
        "TrackArtists" => Some(ItemKey::TrackArtists),
        "Arranger" => Some(ItemKey::Arranger),
        "Writer" => Some(ItemKey::Writer),
        "Composer" => Some(ItemKey::Composer),
        "Conductor" => Some(ItemKey::Conductor),
        "Director" => Some(ItemKey::Director),
        "Engineer" => Some(ItemKey::Engineer),
        "Lyricist" => Some(ItemKey::Lyricist),
        "MixDj" => Some(ItemKey::MixDj),
        "MixEngineer" => Some(ItemKey::MixEngineer),
        "Performer" => Some(ItemKey::Performer),
        "Producer" => Some(ItemKey::Producer),
        "Publisher" => Some(ItemKey::Publisher),
        "Label" => Some(ItemKey::Label),
        "InternetRadioStationName" => Some(ItemKey::InternetRadioStationName),
        "InternetRadioStationOwner" => Some(ItemKey::InternetRadioStationOwner),
        "Remixer" => Some(ItemKey::Remixer),
        "DiscNumber" => Some(ItemKey::DiscNumber),
        "DiscTotal" => Some(ItemKey::DiscTotal),
        "TrackNumber" => Some(ItemKey::TrackNumber),
        "TrackTotal" => Some(ItemKey::TrackTotal),
        "Popularimeter" => Some(ItemKey::Popularimeter),
        "ParentalAdvisory" => Some(ItemKey::ParentalAdvisory),
        "RecordingDate" => Some(ItemKey::RecordingDate),
        "Year" => Some(ItemKey::Year),
        "ReleaseDate" => Some(ItemKey::ReleaseDate),
        "OriginalReleaseDate" => Some(ItemKey::OriginalReleaseDate),
        "Isrc" => Some(ItemKey::Isrc),
        "Barcode" => Some(ItemKey::Barcode),
        "AcoustId" => Some(ItemKey::AcoustId),
        "AcoustIdFingerprint" => Some(ItemKey::AcoustIdFingerprint),
        "CatalogNumber" => Some(ItemKey::CatalogNumber),
        "Work" => Some(ItemKey::Work),
        "Movement" => Some(ItemKey::Movement),
        "MovementNumber" => Some(ItemKey::MovementNumber),
        "MovementTotal" => Some(ItemKey::MovementTotal),
        "ReleaseCountry" => Some(ItemKey::ReleaseCountry),
        "MusicBrainzRecordingId" => Some(ItemKey::MusicBrainzRecordingId),
        "MusicBrainzTrackId" => Some(ItemKey::MusicBrainzTrackId),
        "MusicBrainzReleaseId" => Some(ItemKey::MusicBrainzReleaseId),
        "MusicBrainzReleaseGroupId" => Some(ItemKey::MusicBrainzReleaseGroupId),
        "MusicBrainzArtistId" => Some(ItemKey::MusicBrainzArtistId),
        "MusicBrainzReleaseArtistId" => Some(ItemKey::MusicBrainzReleaseArtistId),
        "MusicBrainzWorkId" => Some(ItemKey::MusicBrainzWorkId),
        "MusicBrainzReleaseType" => Some(ItemKey::MusicBrainzReleaseType),
        "FlagCompilation" => Some(ItemKey::FlagCompilation),
        "FlagPodcast" => Some(ItemKey::FlagPodcast),
        "FileOwner" => Some(ItemKey::FileOwner),
        "TaggingTime" => Some(ItemKey::TaggingTime),
        "Length" => Some(ItemKey::Length),
        "OriginalFileName" => Some(ItemKey::OriginalFileName),
        "OriginalMediaType" => Some(ItemKey::OriginalMediaType),
        "EncodedBy" => Some(ItemKey::EncodedBy),
        "EncoderSoftware" => Some(ItemKey::EncoderSoftware),
        "EncoderSettings" => Some(ItemKey::EncoderSettings),
        "EncodingTime" => Some(ItemKey::EncodingTime),
        "ReplayGainAlbumGain" => Some(ItemKey::ReplayGainAlbumGain),
        "ReplayGainAlbumPeak" => Some(ItemKey::ReplayGainAlbumPeak),
        "ReplayGainTrackGain" => Some(ItemKey::ReplayGainTrackGain),
        "ReplayGainTrackPeak" => Some(ItemKey::ReplayGainTrackPeak),
        "AudioFileUrl" => Some(ItemKey::AudioFileUrl),
        "AudioSourceUrl" => Some(ItemKey::AudioSourceUrl),
        "CommercialInformationUrl" => Some(ItemKey::CommercialInformationUrl),
        "CopyrightUrl" => Some(ItemKey::CopyrightUrl),
        "TrackArtistUrl" => Some(ItemKey::TrackArtistUrl),
        "RadioStationUrl" => Some(ItemKey::RadioStationUrl),
        "PaymentUrl" => Some(ItemKey::PaymentUrl),
        "PublisherUrl" => Some(ItemKey::PublisherUrl),
        "Genre" => Some(ItemKey::Genre),
        "InitialKey" => Some(ItemKey::InitialKey),
        "Color" => Some(ItemKey::Color),
        "Mood" => Some(ItemKey::Mood),
        "Bpm" => Some(ItemKey::Bpm),
        "IntegerBpm" => Some(ItemKey::IntegerBpm),
        "CopyrightMessage" => Some(ItemKey::CopyrightMessage),
        "License" => Some(ItemKey::License),
        "PodcastDescription" => Some(ItemKey::PodcastDescription),
        "PodcastSeriesCategory" => Some(ItemKey::PodcastSeriesCategory),
        "PodcastUrl" => Some(ItemKey::PodcastUrl),
        "PodcastGlobalUniqueId" => Some(ItemKey::PodcastGlobalUniqueId),
        "PodcastKeywords" => Some(ItemKey::PodcastKeywords),
        "Comment" => Some(ItemKey::Comment),
        "Description" => Some(ItemKey::Description),
        "Language" => Some(ItemKey::Language),
        "Script" => Some(ItemKey::Script),
        "Lyrics" => Some(ItemKey::Lyrics),
        "UnsyncLyrics" => Some(ItemKey::UnsyncLyrics),
        "AppleXid" => Some(ItemKey::AppleXid),
        "AppleId3v2ContentGroup" => Some(ItemKey::AppleId3v2ContentGroup),
        _ => None,
    }
}

/// Insert or append a multi-value tag cleanly (deduplicated, joined by `"; "` like foobar2000).
fn insert_multi(map: &mut Map<String, Value>, key: &str, value: &str) {
    let trimmed = value.trim();
    if trimmed.is_empty() || key.starts_with('_') {
        return;
    }

    if let Some(existing) = map.get(key).and_then(|v| v.as_str()) {
        // Avoid duplicating lyrics/comments or identical entries
        if existing == trimmed {
            return;
        }
        if key == "Lyrics" || key == "UnsyncLyrics" {
            return;
        }
        let already_present = existing
            .split("; ")
            .any(|part| part.eq_ignore_ascii_case(trimmed));
        if already_present {
            return;
        }
        let combined = format!("{existing}; {trimmed}");
        map.insert(key.to_string(), Value::String(combined));
    } else {
        map.insert(key.to_string(), Value::String(trimmed.to_string()));
    }
}

fn tag_type_label(tt: TagType) -> &'static str {
    match tt {
        TagType::Id3v1 => "ID3v1",
        TagType::Id3v2 => "ID3v2",
        TagType::VorbisComments => "Vorbis Comments",
        TagType::Mp4Ilst => "MP4 ilst",
        TagType::Ape => "APEv2",
        TagType::RiffInfo => "RIFF INFO",
        TagType::AiffText => "AIFF Text",
        _ => "Other",
    }
}

pub fn build_tech_json(
    props: &FileProperties,
    file_size: Option<u64>,
    codec: Option<&str>,
    tag_types: &[TagType],
) -> Value {
    let mut tech = Map::new();
    if let Some(sr) = props.sample_rate().filter(|&v| v > 0) {
        tech.insert("sample_rate".into(), Value::Number(sr.into()));
    }
    if let Some(bd) = props.bit_depth().filter(|&v| v > 0) {
        tech.insert("bit_depth".into(), Value::Number(bd.into()));
    }
    if let Some(ch) = props.channels().filter(|&v| v > 0) {
        tech.insert("channels".into(), Value::Number(ch.into()));
    }
    if let Some(ob) = props.overall_bitrate().filter(|&v| v > 0) {
        tech.insert("overall_bitrate".into(), Value::Number(ob.into()));
    }
    if let Some(ab) = props.audio_bitrate().filter(|&v| v > 0) {
        tech.insert("audio_bitrate".into(), Value::Number(ab.into()));
    }
    if let Some(sz) = file_size.filter(|&v| v > 0) {
        tech.insert("file_size".into(), Value::Number(sz.into()));
    }
    if let Some(c) = codec.filter(|s| !s.is_empty()) {
        tech.insert("codec".into(), Value::String(c.to_string()));
    }
    if !tag_types.is_empty() {
        let labels: Vec<Value> = tag_types
            .iter()
            .map(|&tt| Value::String(tag_type_label(tt).to_string()))
            .collect();
        tech.insert("tag_types".into(), Value::Array(labels));
    }
    Value::Object(tech)
}

pub fn build_tech_json_raw(
    sample_rate: Option<u32>,
    bit_depth: Option<u8>,
    channels: Option<u8>,
    audio_bitrate: Option<u32>,
    file_size: Option<u64>,
    codec: Option<&str>,
    tag_types: &[&str],
) -> Option<Value> {
    let mut tech = Map::new();
    if let Some(sr) = sample_rate.filter(|&v| v > 0) {
        tech.insert("sample_rate".into(), Value::Number(sr.into()));
    }
    if let Some(bd) = bit_depth.filter(|&v| v > 0) {
        tech.insert("bit_depth".into(), Value::Number(bd.into()));
    }
    if let Some(ch) = channels.filter(|&v| v > 0) {
        tech.insert("channels".into(), Value::Number(ch.into()));
    }
    if let Some(ab) = audio_bitrate.filter(|&v| v > 0) {
        tech.insert("audio_bitrate".into(), Value::Number(ab.into()));
    }
    if let Some(sz) = file_size.filter(|&v| v > 0) {
        tech.insert("file_size".into(), Value::Number(sz.into()));
    }
    if let Some(c) = codec.filter(|s| !s.is_empty()) {
        tech.insert("codec".into(), Value::String(c.to_string()));
    }
    if !tag_types.is_empty() {
        let labels: Vec<Value> = tag_types
            .iter()
            .map(|&s| Value::String(s.to_string()))
            .collect();
        tech.insert("tag_types".into(), Value::Array(labels));
    }
    if tech.is_empty() {
        None
    } else {
        Some(Value::Object(tech))
    }
}

/// Extract all standard `ItemKey` items from a single generic Lofty `Tag`.
fn collect_generic_tag(
    tag: &Tag,
    map: &mut Map<String, Value>,
    rating_out: &mut Option<u8>,
    allow_overwrite_standard: bool,
) {
    // Handle ratings from generic tag (note: format-specific pass handles Vorbis/POPM/MP4
    // accurately first or overrides lofty's MusicBee-biased Vorbis mapping)
    if rating_out.is_none() {
        if let Some(popm) = tag.ratings().next() {
            *rating_out = Some(popm.rating() as u8);
            if popm.play_counter > 0 && !map.contains_key("TagPlayCount") {
                map.insert(
                    "TagPlayCount".to_string(),
                    Value::String(popm.play_counter.to_string()),
                );
            }
        }
    }

    for item in tag.items() {
        let key = item.key();
        if key == ItemKey::Popularimeter {
            continue;
        }
        let val = match item.value() {
            ItemValue::Text(s) | ItemValue::Locator(s) => s.as_str(),
            ItemValue::Binary(_) => continue,
        };
        let key_name = match key {
            // Normalize IntegerBpm into Bpm when Bpm isn't set
            ItemKey::IntegerBpm => "Bpm".to_string(),
            _ => format!("{:?}", key),
        };
        if !allow_overwrite_standard && map.contains_key(&key_name) {
            continue;
        }
        insert_multi(map, &key_name, val);
    }

    // Populate Year from RecordingDate if Year wasn't explicitly set
    if !map.contains_key("Year") {
        if let Some(date) = map.get("RecordingDate").and_then(|v| v.as_str()) {
            let year_prefix: String = date.chars().take(4).collect();
            if year_prefix.len() == 4 && year_prefix.chars().all(|c| c.is_ascii_digit()) {
                map.insert("Year".to_string(), Value::String(year_prefix));
            }
        }
    }
}

fn is_rating_key(key_upper: &str) -> bool {
    matches!(
        key_upper,
        "RATING" | "RATING WMP" | "RATING_WMP" | "FMPS_RATING" | "POPM" | "RATE" | "USER_RATING"
    )
}

/// Normalize a custom key name for display while preserving user readability.
/// Leaves clean custom names like `EVENT`, `OCCASION`, `DYNAMIC RANGE` intact,
/// strips iTunes freeform prefix if present, and skips internal/picture keys.
fn clean_custom_key(raw: &str) -> Option<String> {
    let stripped = raw
        .trim()
        .strip_prefix("----:com.apple.iTunes:")
        .or_else(|| raw.trim().strip_prefix("----:COM.APPLE.ITUNES:"))
        .unwrap_or(raw.trim())
        .trim();

    if stripped.is_empty() || stripped.starts_with('_') {
        return None;
    }
    let upper = stripped.to_uppercase();
    // Skip raw binary picture blobs / internal padding keys
    if matches!(
        upper.as_str(),
        "METADATA_BLOCK_PICTURE" | "COVERART" | "COVERARTMIME" | "COVR"
    ) {
        return None;
    }
    Some(stripped.to_string())
}

fn ingest_vorbis_comments(
    vc: &VorbisComments,
    map: &mut Map<String, Value>,
    rating_out: &mut Option<u8>,
) {
    let mut custom_rating_found = false;
    for (raw_key, val) in vc.items() {
        let trimmed_val = val.trim();
        if trimmed_val.is_empty() {
            continue;
        }
        let upper = raw_key.trim().to_uppercase();

        // Check rating tags BEFORE lofty's generic Popularimeter mapping,
        // because foobar2000 stores RATING=1..5 which lofty's default provider misreads as 1 star.
        if is_rating_key(&upper) {
            let is_fmps = upper == "FMPS_RATING";
            if let Some(stars) = parse_rating_stars(trimmed_val, is_fmps) {
                if !custom_rating_found || upper == "RATING" {
                    *rating_out = Some(stars);
                    custom_rating_found = true;
                }
            }
            continue;
        }

        // If this Vorbis key maps to a standard ItemKey, store under the canonical PascalCase key
        if let Some(item_key) = ItemKey::from_key(TagType::VorbisComments, raw_key) {
            if item_key == ItemKey::Popularimeter {
                continue;
            }
            let key_name = match item_key {
                ItemKey::IntegerBpm => "Bpm".to_string(),
                _ => format!("{:?}", item_key),
            };
            insert_multi(map, &key_name, trimmed_val);
            continue;
        }

        // Otherwise preserve as a custom user tag!
        if let Some(custom_key) = clean_custom_key(raw_key) {
            insert_multi(map, &custom_key, trimmed_val);
        }
    }
}

fn ingest_id3v2_custom(
    id3: &Id3v2Tag,
    map: &mut Map<String, Value>,
    rating_out: &mut Option<u8>,
) {
    let mut popm_rating: Option<u8> = None;
    let mut txxx_rating: Option<u8> = None;

    for frame in id3 {
        match frame {
            Frame::Popularimeter(popm) => {
                if popm_rating.is_none() {
                    popm_rating = popm_byte_to_stars(popm.rating);
                }
                if popm.counter > 0 && !map.contains_key("TagPlayCount") {
                    map.insert(
                        "TagPlayCount".to_string(),
                        Value::String(popm.counter.to_string()),
                    );
                }
            }
            Frame::UserText(txxx) => {
                let desc = txxx.description.trim();
                let val = txxx.content.trim();
                if desc.is_empty() || val.is_empty() {
                    continue;
                }
                let upper = desc.to_uppercase();
                if is_rating_key(&upper) {
                    if let Some(stars) = parse_rating_stars(val, upper == "FMPS_RATING") {
                        txxx_rating = Some(stars);
                    }
                    continue;
                }
                // Skip if already mapped to a standard ItemKey (already captured by generic tag)
                if ItemKey::from_key(TagType::Id3v2, desc).is_some() {
                    continue;
                }
                if let Some(custom_key) = clean_custom_key(desc) {
                    insert_multi(map, &custom_key, val);
                }
            }
            Frame::UserUrl(wxxx) => {
                let desc = wxxx.description.trim();
                let val = wxxx.content.trim();
                if val.is_empty() {
                    continue;
                }
                let key = if desc.is_empty() {
                    "UserUrl".to_string()
                } else {
                    match clean_custom_key(desc) {
                        Some(k) => k,
                        None => continue,
                    }
                };
                insert_multi(map, &key, val);
            }
            Frame::Comment(comm) => {
                let desc = comm.description.trim();
                let val = comm.content.trim();
                // Named comments (non-empty description) aren't always surfaced cleanly; preserve
                // useful ones while skipping Apple iTunPGAP/iTunNORM/iTunSMPB noise
                if !desc.is_empty()
                    && !val.is_empty()
                    && !desc.starts_with("iTun")
                    && !desc.eq_ignore_ascii_case("ID3v1 Comment")
                {
                    let key = format!("Comment:{}", desc);
                    insert_multi(map, &key, val);
                }
            }
            Frame::KeyValue(kv) => {
                for (role, person) in &kv.key_value_pairs {
                    let r = role.trim();
                    let p = person.trim();
                    if r.is_empty() || p.is_empty() {
                        continue;
                    }
                    // Map common TIPL roles to standard keys if absent, else keep role name
                    let canonical = match r.to_lowercase().as_str() {
                        "producer" => "Producer",
                        "engineer" => "Engineer",
                        "arranger" => "Arranger",
                        "mix" | "mixer" => "MixEngineer",
                        "dj-mix" => "MixDj",
                        _ => r,
                    };
                    insert_multi(map, canonical, p);
                }
            }
            _ => {}
        }
    }

    if let Some(stars) = popm_rating.or(txxx_rating) {
        *rating_out = Some(stars);
    }
}

fn atom_data_to_string(data: &AtomData) -> Option<String> {
    match data {
        AtomData::UTF8(s) | AtomData::UTF16(s) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        AtomData::SignedInteger(n) => Some(n.to_string()),
        AtomData::UnsignedInteger(n) => Some(n.to_string()),
        _ => None,
    }
}

fn ingest_mp4_ilst(ilst: &Ilst, map: &mut Map<String, Value>, rating_out: &mut Option<u8>) {
    let mut explicit_rating: Option<u8> = None;

    for atom in ilst {
        match atom.ident() {
            AtomIdent::Freeform { mean, name } => {
                let name_str = name.trim();
                let mean_str = mean.trim();
                if name_str.is_empty() {
                    continue;
                }
                let full_ident = format!("----:{}:{}", mean_str, name_str);
                let upper_name = name_str.to_uppercase();

                let values: Vec<String> = atom.data().filter_map(atom_data_to_string).collect();
                if values.is_empty() {
                    continue;
                }

                if is_rating_key(&upper_name) {
                    if let Some(stars) =
                        parse_rating_stars(&values[0], upper_name == "FMPS_RATING")
                    {
                        explicit_rating = Some(stars);
                    }
                    continue;
                }

                // Skip iTunes internal gapless/normalization blobs
                if matches!(
                    upper_name.as_str(),
                    "ITUNNORM" | "ITUNSMPB" | "ITUNPGAP" | "ITUNMOVI" | "ENCODING PARAMS"
                ) {
                    continue;
                }

                // Check standard Lofty mapping
                if let Some(item_key) = ItemKey::from_key(TagType::Mp4Ilst, &full_ident) {
                    if item_key == ItemKey::Popularimeter {
                        continue;
                    }
                    let key_name = match item_key {
                        ItemKey::IntegerBpm => "Bpm".to_string(),
                        _ => format!("{:?}", item_key),
                    };
                    for v in values {
                        insert_multi(map, &key_name, &v);
                    }
                    continue;
                }

                let custom_key = if mean_str.eq_ignore_ascii_case("com.apple.iTunes")
                    || mean_str.is_empty()
                {
                    name_str.to_string()
                } else {
                    format!("{}:{}", mean_str, name_str)
                };
                if let Some(clean) = clean_custom_key(&custom_key) {
                    for v in values {
                        insert_multi(map, &clean, &v);
                    }
                }
            }
            AtomIdent::Fourcc(fourcc) => {
                let code = String::from_utf8_lossy(fourcc);
                if fourcc == b"rate" {
                    if let Some(v) = atom.data().find_map(atom_data_to_string) {
                        if let Some(stars) = parse_rating_stars(&v, false) {
                            if explicit_rating.is_none() {
                                explicit_rating = Some(stars);
                            }
                        }
                    }
                } else if let Some(item_key) = ItemKey::from_key(TagType::Mp4Ilst, &code) {
                    if item_key == ItemKey::Popularimeter {
                        continue;
                    }
                    let key_name = match item_key {
                        ItemKey::IntegerBpm => "Bpm".to_string(),
                        _ => format!("{:?}", item_key),
                    };
                    for v in atom.data().filter_map(atom_data_to_string) {
                        insert_multi(map, &key_name, &v);
                    }
                }
            }
        }
    }

    if let Some(stars) = explicit_rating {
        *rating_out = Some(stars);
    }
}

fn ingest_ape_custom(
    ape: &lofty::ape::ApeTag,
    map: &mut Map<String, Value>,
    rating_out: &mut Option<u8>,
) {
    for item in ape {
        let raw_key = item.key();
        let upper = raw_key.trim().to_uppercase();
        let Some(vals) = item.text_values() else {
            continue;
        };
        let values: Vec<&str> = vals.map(str::trim).filter(|s| !s.is_empty()).collect();
        if values.is_empty() {
            continue;
        }

        if is_rating_key(&upper) {
            if let Some(stars) = parse_rating_stars(values[0], upper == "FMPS_RATING") {
                *rating_out = Some(stars);
            }
            continue;
        }

        if ItemKey::from_key(TagType::Ape, raw_key).is_some() {
            continue;
        }

        if let Some(custom_key) = clean_custom_key(raw_key) {
            for v in values {
                insert_multi(map, &custom_key, v);
            }
        }
    }
}

/// Fast tag-header-only pass to extract format-specific custom tags and exact rating fields
/// that `lofty::tag::Tag` drops during generic conversion.
fn extract_format_specific_custom(
    path: &Path,
    file_type: FileType,
    map: &mut Map<String, Value>,
    rating_out: &mut Option<u8>,
) {
    let opts = ParseOptions::new()
        .read_properties(false)
        .read_cover_art(false)
        .parsing_mode(ParsingMode::Relaxed);

    let Ok(mut file) = File::open(path) else {
        return;
    };

    match file_type {
        FileType::Flac => {
            if let Ok(flac) = FlacFile::read_from(&mut file, opts) {
                if let Some(vc) = flac.vorbis_comments() {
                    ingest_vorbis_comments(vc, map, rating_out);
                }
                if let Some(id3) = flac.id3v2() {
                    ingest_id3v2_custom(id3, map, rating_out);
                }
            }
        }
        FileType::Mpeg => {
            if let Ok(mpeg) = MpegFile::read_from(&mut file, opts) {
                if let Some(id3) = mpeg.id3v2() {
                    ingest_id3v2_custom(id3, map, rating_out);
                }
                if let Some(ape) = mpeg.ape() {
                    ingest_ape_custom(ape, map, rating_out);
                }
            }
        }
        FileType::Mp4 => {
            if let Ok(mp4) = Mp4File::read_from(&mut file, opts) {
                if let Some(ilst) = mp4.ilst() {
                    ingest_mp4_ilst(ilst, map, rating_out);
                }
            }
        }
        FileType::Vorbis => {
            if let Ok(ogg) = VorbisFile::read_from(&mut file, opts) {
                ingest_vorbis_comments(ogg.vorbis_comments(), map, rating_out);
            }
        }
        FileType::Opus => {
            if let Ok(opus) = OpusFile::read_from(&mut file, opts) {
                ingest_vorbis_comments(opus.vorbis_comments(), map, rating_out);
            }
        }
        FileType::Ape => {
            if let Ok(ape) = ApeFile::read_from(&mut file, opts) {
                if let Some(tag) = ape.ape() {
                    ingest_ape_custom(tag, map, rating_out);
                }
                if let Some(id3) = ape.id3v2() {
                    ingest_id3v2_custom(id3, map, rating_out);
                }
            }
        }
        _ => {}
    }
}

/// Extract all standard tags, custom user tags, normalized star rating, and `_tech`
/// audio properties from an already-probed Lofty `TaggedFile`.
pub fn extract_all_tags(
    tagged_file: &TaggedFile,
    path: &Path,
    file_size: Option<u64>,
    codec_override: Option<&str>,
) -> ExtractedTags {
    let mut map = Map::new();
    let mut rating: Option<u8> = None;

    // 1. Format-specific pass FIRST for accurate ratings (foobar2000 1-5 vs MusicBee 0-100 vs POPM)
    // and all arbitrary custom tags (TXXX, Vorbis, MP4 freeform, APEv2).
    extract_format_specific_custom(path, tagged_file.file_type(), &mut map, &mut rating);

    // 2. Generic Lofty pass across primary tag, then any secondary tags for missing standard keys.
    let mut seen_types: Vec<TagType> = Vec::new();
    if let Some(primary) = tagged_file.primary_tag() {
        seen_types.push(primary.tag_type());
        collect_generic_tag(primary, &mut map, &mut rating, true);
    }
    for tag in tagged_file.tags() {
        if !seen_types.contains(&tag.tag_type()) {
            seen_types.push(tag.tag_type());
            collect_generic_tag(tag, &mut map, &mut rating, false);
        }
    }

    if let Some(stars) = rating {
        map.insert("Rating".to_string(), Value::String(stars.to_string()));
    }

    // 3. Technical audio properties under `_tech`
    let tag_types: Vec<TagType> = tagged_file.tags().iter().map(|t| t.tag_type()).collect();
    let tech = build_tech_json(tagged_file.properties(), file_size, codec_override, &tag_types);
    if let Value::Object(ref obj) = tech {
        if !obj.is_empty() {
            map.insert("_tech".to_string(), tech);
        }
    }

    let genre = map
        .get("Genre")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let metadata_json = if map.is_empty() {
        None
    } else {
        serde_json::to_string(&map).ok()
    };

    ExtractedTags {
        metadata_json,
        genre,
        rating,
    }
}

/// Extract tags + technical specs from raw Vorbis comment pairs (used by `metaflac` fallback).
pub fn collect_from_vorbis_pairs(
    pairs: impl IntoIterator<Item = (String, String)>,
    tech: Option<Value>,
) -> ExtractedTags {
    let mut map = Map::new();
    let mut rating: Option<u8> = None;

    for (raw_key, val) in pairs {
        let trimmed_val = val.trim();
        if trimmed_val.is_empty() {
            continue;
        }
        let upper = raw_key.trim().to_uppercase();
        if is_rating_key(&upper) {
            if let Some(stars) = parse_rating_stars(trimmed_val, upper == "FMPS_RATING") {
                rating = Some(stars);
            }
            continue;
        }
        if let Some(item_key) = ItemKey::from_key(TagType::VorbisComments, &raw_key) {
            if item_key == ItemKey::Popularimeter {
                continue;
            }
            let key_name = match item_key {
                ItemKey::IntegerBpm => "Bpm".to_string(),
                _ => format!("{:?}", item_key),
            };
            insert_multi(&mut map, &key_name, trimmed_val);
        } else if let Some(custom_key) = clean_custom_key(&raw_key) {
            insert_multi(&mut map, &custom_key, trimmed_val);
        }
    }

    if let Some(stars) = rating {
        map.insert("Rating".to_string(), Value::String(stars.to_string()));
    }
    if let Some(t) = tech {
        map.insert("_tech".to_string(), t);
    }

    let genre = map
        .get("Genre")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let metadata_json = if map.is_empty() {
        None
    } else {
        serde_json::to_string(&map).ok()
    };

    ExtractedTags {
        metadata_json,
        genre,
        rating,
    }
}

/// Extract tags + technical specs directly from an MP4 `Ilst` (used by ALAC fallback).
pub fn collect_from_mp4_ilst(ilst: Option<&Ilst>, tech: Option<Value>) -> ExtractedTags {
    let mut map = Map::new();
    let mut rating: Option<u8> = None;

    if let Some(ilst) = ilst {
        ingest_mp4_ilst(ilst, &mut map, &mut rating);
        let generic: Tag = ilst.clone().into();
        collect_generic_tag(&generic, &mut map, &mut rating, false);
    }

    if let Some(stars) = rating {
        map.insert("Rating".to_string(), Value::String(stars.to_string()));
    }
    if let Some(t) = tech {
        map.insert("_tech".to_string(), t);
    }

    let genre = map
        .get("Genre")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let metadata_json = if map.is_empty() {
        None
    } else {
        serde_json::to_string(&map).ok()
    };

    ExtractedTags {
        metadata_json,
        genre,
        rating,
    }
}

/// Extract tags + technical specs from Symphonia fallback standard entries + raw key/value pairs.
pub fn collect_from_raw_pairs(
    std_entries: Vec<(&str, String)>,
    raw_pairs: Vec<(String, String)>,
    tech: Option<Value>,
) -> ExtractedTags {
    let mut map = Map::new();
    let mut rating: Option<u8> = None;

    for (key, val) in std_entries {
        insert_multi(&mut map, key, &val);
    }

    for (raw_key, val) in raw_pairs {
        let trimmed_val = val.trim();
        if trimmed_val.is_empty() {
            continue;
        }
        let upper = raw_key.trim().to_uppercase();
        if is_rating_key(&upper) {
            if let Some(stars) = parse_rating_stars(trimmed_val, upper == "FMPS_RATING") {
                rating = Some(stars);
            }
            continue;
        }
        if let Some(item_key) = ItemKey::from_key(TagType::VorbisComments, &raw_key) {
            if item_key == ItemKey::Popularimeter {
                continue;
            }
            let key_name = match item_key {
                ItemKey::IntegerBpm => "Bpm".to_string(),
                _ => format!("{:?}", item_key),
            };
            insert_multi(&mut map, &key_name, trimmed_val);
        } else if let Some(custom_key) = clean_custom_key(&raw_key) {
            insert_multi(&mut map, &custom_key, trimmed_val);
        }
    }

    if let Some(stars) = rating {
        map.insert("Rating".to_string(), Value::String(stars.to_string()));
    }
    if let Some(t) = tech {
        map.insert("_tech".to_string(), t);
    }

    let genre = map
        .get("Genre")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let metadata_json = if map.is_empty() {
        None
    } else {
        serde_json::to_string(&map).ok()
    };

    ExtractedTags {
        metadata_json,
        genre,
        rating,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_popm_byte_to_stars() {
        assert_eq!(popm_byte_to_stars(0), None);
        assert_eq!(popm_byte_to_stars(1), Some(1));
        assert_eq!(popm_byte_to_stars(64), Some(2));
        assert_eq!(popm_byte_to_stars(128), Some(3));
        assert_eq!(popm_byte_to_stars(196), Some(4));
        assert_eq!(popm_byte_to_stars(255), Some(5));
    }

    #[test]
    fn test_parse_rating_stars_foobar_and_musicbee_and_fmps() {
        // foobar2000 1-5 scale
        assert_eq!(parse_rating_stars("1", false), Some(1));
        assert_eq!(parse_rating_stars("3", false), Some(3));
        assert_eq!(parse_rating_stars("5", false), Some(5));
        assert_eq!(parse_rating_stars("0", false), None);

        // MusicBee / MP4 0-100 scale
        assert_eq!(parse_rating_stars("20", false), Some(1));
        assert_eq!(parse_rating_stars("40", false), Some(2));
        assert_eq!(parse_rating_stars("60", false), Some(3));
        assert_eq!(parse_rating_stars("80", false), Some(4));
        assert_eq!(parse_rating_stars("100", false), Some(5));

        // Raw POPM byte stored as string
        assert_eq!(parse_rating_stars("196", false), Some(4));
        assert_eq!(parse_rating_stars("255", false), Some(5));

        // FMPS_RATING 0.0-1.0
        assert_eq!(parse_rating_stars("0.2", true), Some(1));
        assert_eq!(parse_rating_stars("0.6", true), Some(3));
        assert_eq!(parse_rating_stars("0.8", true), Some(4));
        assert_eq!(parse_rating_stars("1.0", true), Some(5));
        assert_eq!(parse_rating_stars("0.0", true), None);

        // Fractions & star glyphs
        assert_eq!(parse_rating_stars("4/5", false), Some(4));
        assert_eq!(parse_rating_stars("★★★★☆", false), Some(4));
    }

    #[test]
    fn test_collect_from_vorbis_preserves_custom_and_rating() {
        let pairs = vec![
            ("TITLE".into(), "Nightcall".into()),
            ("GENRE".into(), "Synthwave".into()),
            ("GENRE".into(), "Electronic".into()),
            ("RATING".into(), "5".into()),
            ("EVENT".into(), "Live at Tokyo".into()),
            ("OCCASION".into(), "Late Night Drive".into()),
            ("REPLAYGAIN_TRACK_GAIN".into(), "-6.42 dB".into()),
        ];

        let extracted = collect_from_vorbis_pairs(pairs, None);
        assert_eq!(extracted.rating, Some(5));
        assert_eq!(extracted.genre.as_deref(), Some("Synthwave; Electronic"));

        let parsed: Map<String, Value> =
            serde_json::from_str(extracted.metadata_json.as_deref().unwrap()).unwrap();
        assert_eq!(parsed.get("Rating").and_then(|v| v.as_str()), Some("5"));
        assert_eq!(
            parsed.get("EVENT").and_then(|v| v.as_str()),
            Some("Live at Tokyo")
        );
        assert_eq!(
            parsed.get("OCCASION").and_then(|v| v.as_str()),
            Some("Late Night Drive")
        );
        assert_eq!(
            parsed.get("ReplayGainTrackGain").and_then(|v| v.as_str()),
            Some("-6.42 dB")
        );
    }

    #[test]
    fn test_item_key_roundtrip() {
        assert_eq!(item_key_from_name("AlbumArtist"), Some(ItemKey::AlbumArtist));
        assert_eq!(item_key_from_name("Mood"), Some(ItemKey::Mood));
        assert_eq!(item_key_from_name("InitialKey"), Some(ItemKey::InitialKey));
        assert_eq!(item_key_from_name("EVENT"), None);
    }
}
