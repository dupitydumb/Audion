//! MusicBrainz integration commands
//!
//! Provides artist metadata enrichment (genres, biography, Wikipedia links)
//! via the free, no-auth MusicBrainz API (musicbrainz.org/ws/2).
//!
//! Rate-limit: MusicBrainz enforces ≤ 1 req/sec. All MusicBrainz HTTP requests
//! pass through a global rate-limit gate (`MB_MIN_INTERVAL` = 1.15 s) with
//! automatic 503/429 backoff retries and an in-memory TTL response cache.

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;
use tokio::sync::{Mutex, RwLock};
use tokio::time::{sleep, Duration, Instant};

const MB_API_BASE: &str = "https://musicbrainz.org/ws/2";
const MB_USER_AGENT: &str = "Audion/1.3.1 (https://audionplayer.com)";
const WIKI_SUMMARY_BASE: &str = "https://en.wikipedia.org/api/rest_v1/page/summary";

// ── Raw MusicBrainz JSON shapes ───────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct MbArtistSearchResponse {
    artists: Option<Vec<MbArtistResult>>,
}

#[derive(Debug, Deserialize)]
struct MbArtistResult {
    id: String,
    name: String,
    disambiguation: Option<String>,
    tags: Option<Vec<MbTag>>,
    genres: Option<Vec<MbTag>>,
}

#[derive(Debug, Deserialize)]
struct MbArtistDetail {
    tags: Option<Vec<MbTag>>,
    genres: Option<Vec<MbTag>>,
    relations: Option<Vec<MbRelation>>,
}

#[derive(Debug, Deserialize)]
struct MbTag {
    name: String,
    count: Option<i32>,
}

#[derive(Debug, Deserialize, Clone)]
struct MbRelation {
    #[serde(rename = "type")]
    rel_type: String,
    url: Option<MbUrl>,
}

#[derive(Debug, Deserialize, Clone)]
struct MbUrl {
    resource: String,
}

#[derive(Debug, Deserialize)]
struct WikiSummaryResponse {
    extract: Option<String>,
}

// ── Public types returned to the frontend ────────────────────────────────────

/// Rich artist metadata fetched from MusicBrainz (and optionally Wikipedia).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MbArtistInfo {
    /// MusicBrainz Artist ID (UUID string).
    pub mbid: Option<String>,
    pub name: String,
    /// Extra disambiguation text when multiple artists share a name.
    pub disambiguation: Option<String>,
    /// Up to 5 genre names, sorted by vote count.
    pub genres: Vec<String>,
    /// English Wikipedia page URL, if available.
    pub wikipedia_url: Option<String>,
    /// Plain-text extract from the Wikipedia article (first paragraph).
    pub bio: Option<String>,
}

// ── Internal helpers ──────────────────────────────────────────────────────────

const MB_MIN_INTERVAL: Duration = Duration::from_millis(1150);
const MB_CACHE_MAX_ENTRIES: usize = 500;
const MB_SEARCH_TTL: Duration = Duration::from_secs(15 * 60);
const MB_DETAIL_TTL: Duration = Duration::from_secs(60 * 60);

struct MbCacheEntry {
    body: String,
    expires_at: Instant,
}

static MB_HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
static MB_RATE_GATE: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
static MB_CACHE: OnceLock<RwLock<HashMap<String, MbCacheEntry>>> = OnceLock::new();

fn mb_client() -> Result<&'static reqwest::Client, String> {
    if let Some(client) = MB_HTTP_CLIENT.get() {
        return Ok(client);
    }
    let client = reqwest::Client::builder()
        .user_agent(MB_USER_AGENT)
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("HTTP client error: {}", e))?;
    Ok(MB_HTTP_CLIENT.get_or_init(|| client))
}

fn mb_rate_gate() -> &'static Mutex<Option<Instant>> {
    MB_RATE_GATE.get_or_init(|| Mutex::new(None))
}

fn mb_cache() -> &'static RwLock<HashMap<String, MbCacheEntry>> {
    MB_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn build_cache_key(url: &str, query: &[(&str, &str)]) -> String {
    let mut key = String::from(url);
    if !query.is_empty() {
        key.push('?');
        for (i, (k, v)) in query.iter().enumerate() {
            if i > 0 {
                key.push('&');
            }
            key.push_str(k);
            key.push('=');
            key.push_str(v);
        }
    }
    key
}

async fn get_cached_body(key: &str) -> Option<String> {
    let now = Instant::now();
    let cache = mb_cache().read().await;
    cache.get(key).and_then(|entry| {
        if entry.expires_at > now {
            Some(entry.body.clone())
        } else {
            None
        }
    })
}

async fn put_cached_body(key: String, body: String, ttl: Duration) {
    let now = Instant::now();
    let mut cache = mb_cache().write().await;
    if cache.len() >= MB_CACHE_MAX_ENTRIES {
        cache.retain(|_, v| v.expires_at > now);
        if cache.len() >= MB_CACHE_MAX_ENTRIES {
            if let Some(oldest_key) = cache
                .iter()
                .min_by_key(|(_, v)| v.expires_at)
                .map(|(k, _)| k.clone())
            {
                cache.remove(&oldest_key);
            }
        }
    }
    cache.insert(
        key,
        MbCacheEntry {
            body,
            expires_at: now + ttl,
        },
    );
}

fn parse_retry_after(resp: &reqwest::Response) -> Option<Duration> {
    resp.headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|secs| Duration::from_secs(secs.clamp(1, 15)))
}

/// Rate-limited, cached MusicBrainz GET request with automatic 503/429 retry.
async fn mb_get_json<T: DeserializeOwned>(
    url: &str,
    query: &[(&str, &str)],
    ttl: Duration,
    context: &str,
) -> Result<T, String> {
    let cache_key = build_cache_key(url, query);
    if let Some(cached) = get_cached_body(&cache_key).await {
        return serde_json::from_str(&cached)
            .map_err(|e| format!("{} cache parse error: {}", context, e));
    }

    let client = mb_client()?;
    let mut last_req = mb_rate_gate().lock().await;

    // Re-check cache in case another caller populated it while we waited on the gate.
    if let Some(cached) = get_cached_body(&cache_key).await {
        return serde_json::from_str(&cached)
            .map_err(|e| format!("{} cache parse error: {}", context, e));
    }

    const MAX_RETRIES: usize = 2;
    let mut attempt = 0;

    loop {
        if let Some(prev) = *last_req {
            let elapsed = prev.elapsed();
            if elapsed < MB_MIN_INTERVAL {
                sleep(MB_MIN_INTERVAL - elapsed).await;
            }
        }

        let resp = client
            .get(url)
            .query(query)
            .send()
            .await
            .map_err(|e| format!("{} error: {}", context, e))?;

        *last_req = Some(Instant::now());
        let status = resp.status();

        if (status == reqwest::StatusCode::SERVICE_UNAVAILABLE
            || status == reqwest::StatusCode::TOO_MANY_REQUESTS)
            && attempt < MAX_RETRIES
        {
            attempt += 1;
            let backoff = parse_retry_after(&resp)
                .unwrap_or_else(|| Duration::from_millis(2000 * attempt as u64));
            sleep(backoff).await;
            *last_req = Some(Instant::now());
            continue;
        }

        if !status.is_success() {
            return Err(format!("{} returned {}", context, status));
        }

        let body = resp
            .text()
            .await
            .map_err(|e| format!("{} read error: {}", context, e))?;

        let parsed: T = serde_json::from_str(&body)
            .map_err(|e| format!("{} parse error: {}", context, e))?;

        put_cached_body(cache_key, body, ttl).await;
        return Ok(parsed);
    }
}

/// Merge `genres` + `tags` arrays, deduplicate, sort by count, return top N.
fn collect_genres(
    tags: Option<&Vec<MbTag>>,
    genres: Option<&Vec<MbTag>>,
    take: usize,
) -> Vec<String> {
    let mut combined: Vec<(String, i32)> = Vec::new();

    let add = |combined: &mut Vec<(String, i32)>, tag: &MbTag| {
        let name_lower = tag.name.to_lowercase();
        // Skip decade tags ("1990s"), obviously non-genre tags
        if name_lower
            .chars()
            .next()
            .map_or(false, |c| c.is_ascii_digit())
        {
            return;
        }
        if matches!(
            name_lower.as_str(),
            "seen live" | "favorites" | "favourite" | "amazing"
        ) {
            return;
        }
        if !combined.iter().any(|(n, _)| n.to_lowercase() == name_lower) {
            combined.push((title_case(&tag.name), tag.count.unwrap_or(0)));
        }
    };

    if let Some(g) = genres {
        for t in g {
            add(&mut combined, t);
        }
    }
    if let Some(t) = tags {
        for t in t {
            add(&mut combined, t);
        }
    }

    combined.sort_by(|a, b| b.1.cmp(&a.1));
    combined.into_iter().map(|(n, _)| n).take(take).collect()
}

fn title_case(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

/// Extract the first English Wikipedia URL from an MB `url-rels` array.
fn wikipedia_from_relations(relations: &[MbRelation]) -> Option<String> {
    relations
        .iter()
        .filter_map(|r| r.url.as_ref())
        .map(|u| u.resource.clone())
        .find(|u| u.contains("en.wikipedia.org"))
}

/// Fetch the Wikipedia plain-text summary for a Wikipedia URL (cached).
async fn fetch_wiki_bio(wiki_url: &str) -> Option<String> {
    // URL shape: https://en.wikipedia.org/wiki/Radiohead
    let title = wiki_url.split("/wiki/").last()?;
    let url = format!("{}/{}", WIKI_SUMMARY_BASE, title);
    let cache_key = format!("wiki:{}", url);

    if let Some(cached) = get_cached_body(&cache_key).await {
        if let Ok(parsed) = serde_json::from_str::<WikiSummaryResponse>(&cached) {
            return parsed.extract;
        }
    }

    let client = mb_client().ok()?;
    let resp = client.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.text().await.ok()?;
    let parsed: WikiSummaryResponse = serde_json::from_str(&body).ok()?;
    put_cached_body(cache_key, body, MB_DETAIL_TTL).await;
    parsed.extract
}

// ── Tauri commands ────────────────────────────────────────────────────────────

/// Fetch MusicBrainz metadata for a single artist by name.
///
/// Makes 2 HTTP requests (search + detail) plus an optional Wikipedia fetch,
/// each separated by a 1.1 s sleep to respect the MB rate limit.
#[tauri::command]
pub async fn get_artist_musicbrainz_info(artist_name: String) -> Result<MbArtistInfo, String> {
    let artist_query = format!("artist:\"{}\"", artist_name);
    let search_url = format!("{}/artist", MB_API_BASE);
    let search_data: MbArtistSearchResponse = mb_get_json(
        &search_url,
        &[("query", artist_query.as_str()), ("limit", "1"), ("fmt", "json")],
        MB_SEARCH_TTL,
        "MusicBrainz search",
    )
    .await?;

    let artist = match search_data.artists.and_then(|v| v.into_iter().next()) {
        Some(a) => a,
        None => {
            return Ok(MbArtistInfo {
                mbid: None,
                name: artist_name,
                disambiguation: None,
                genres: vec![],
                wikipedia_url: None,
                bio: None,
            })
        }
    };

    let mbid = artist.id.clone();

    // ── 2. Fetch full artist detail with genres + url-rels ───────────────────
    let detail_url = format!("{}/artist/{}", MB_API_BASE, mbid);
    let (genres, wikipedia_url) = match mb_get_json::<MbArtistDetail>(
        &detail_url,
        &[("inc", "genres+tags+url-rels"), ("fmt", "json")],
        MB_DETAIL_TTL,
        "MusicBrainz detail",
    )
    .await
    {
        Ok(detail) => {
            let genres = collect_genres(detail.tags.as_ref(), detail.genres.as_ref(), 5);
            let wiki_url = detail
                .relations
                .as_deref()
                .and_then(wikipedia_from_relations);
            (genres, wiki_url)
        }
        Err(_) => {
            let genres = collect_genres(artist.tags.as_ref(), artist.genres.as_ref(), 5);
            (genres, None)
        }
    };

    // ── 3. Fetch Wikipedia bio (best-effort) ─────────────────────────────────
    let bio = if let Some(ref url) = wikipedia_url {
        fetch_wiki_bio(url).await
    } else {
        None
    };

    Ok(MbArtistInfo {
        mbid: Some(mbid),
        name: artist.name,
        disambiguation: artist.disambiguation,
        genres,
        wikipedia_url,
        bio,
    })
}

/// Aggregate the most common genres across the user's top played artists by
/// querying MusicBrainz. Returns up to 5 `[genre, count]` pairs sorted by
/// how many of the top artists belong to that genre.
///
/// Uses 1 MB request per artist with 1.1 s gaps between them.
#[tauri::command]
pub async fn get_top_genres_from_mb(
    artist_limit: Option<usize>,
    db: tauri::State<'_, crate::db::Database>,
) -> Result<Vec<(String, u32)>, String> {
    let limit = artist_limit.unwrap_or(5).min(10); // cap to avoid very long waits

    // Fetch top artists from local play history — collect into owned Vec<String>
    // before any async work so the MutexGuard is released immediately.
    let artist_names: Vec<String> = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT ar.name, COUNT(ph.id) as plays
                 FROM play_history ph
                 JOIN track_artists ta ON ta.track_id = ph.track_id
                 JOIN artists ar ON ar.id = ta.artist_id
                 GROUP BY ar.id
                 ORDER BY plays DESC
                 LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;

        // Avoid `?` on query_map to prevent the borrow from escaping the block.
        let rows = stmt
            .query_map(rusqlite::params![limit as i64], |row| {
                row.get::<_, String>(0)
            })
            .map_err(|e| e.to_string())?;

        rows.filter_map(|r| r.ok()).collect()
    };

    if artist_names.is_empty() {
        return Ok(vec![]);
    }

    let mut genre_counts: HashMap<String, u32> = HashMap::new();
    let search_url = format!("{}/artist", MB_API_BASE);

    for name in &artist_names {
        let artist_query = format!("artist:\"{}\"", name);
        let Ok(data) = mb_get_json::<MbArtistSearchResponse>(
            &search_url,
            &[("query", artist_query.as_str()), ("limit", "1"), ("fmt", "json")],
            MB_SEARCH_TTL,
            "MusicBrainz genre search",
        )
        .await
        else {
            continue;
        };

        let Some(artist) = data.artists.and_then(|v| v.into_iter().next()) else {
            continue;
        };

        // Use tags from the search result (detail call not needed for aggregation)
        let genres = collect_genres(artist.tags.as_ref(), artist.genres.as_ref(), 3);
        for genre in genres {
            *genre_counts.entry(genre).or_insert(0) += 1;
        }
    }

    let mut sorted: Vec<(String, u32)> = genre_counts.into_iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1));
    sorted.truncate(5);

    Ok(sorted)
}

// =============================================================================
// RECORDING LOOKUP · RELEASE INFO · SIMILAR ARTISTS · DISCOGRAPHY
// =============================================================================

// ── Additional raw MB JSON shapes ─────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct MbRecordingSearchResponse {
    recordings: Option<Vec<MbRecordingResult>>,
}

#[derive(Debug, Deserialize)]
struct MbRecordingResult {
    id: String,
    title: Option<String>,
    tags: Option<Vec<MbTag>>,
    genres: Option<Vec<MbTag>>,
    isrcs: Option<Vec<String>>,
    #[serde(rename = "artist-credit")]
    artist_credit: Option<Vec<MbRecordingArtistCredit>>,
    releases: Option<Vec<MbRecordingRelease>>,
}

#[derive(Debug, Deserialize)]
struct MbRecordingArtistCredit {
    name: Option<String>,
    joinphrase: Option<String>,
    artist: Option<MbCreditArtist>,
}

#[derive(Debug, Deserialize)]
struct MbCreditArtist {
    id: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct MbRecordingRelease {
    id: String,
    title: Option<String>,
    date: Option<String>,
    country: Option<String>,
    #[serde(rename = "artist-credit")]
    artist_credit: Option<Vec<MbRecordingArtistCredit>>,
    #[serde(rename = "label-info")]
    label_info: Option<Vec<MbRecordingLabelInfo>>,
    media: Option<Vec<MbRecordingMedium>>,
}

#[derive(Debug, Deserialize)]
struct MbRecordingLabelInfo {
    #[serde(rename = "catalog-number")]
    catalog_number: Option<String>,
    label: Option<MbLabel>,
}

#[derive(Debug, Deserialize)]
struct MbRecordingMedium {
    position: Option<u32>,
    #[serde(rename = "track-count")]
    track_count: Option<u32>,
    track: Option<Vec<MbRecordingTrack>>,
}

#[derive(Debug, Deserialize)]
struct MbRecordingTrack {
    number: Option<String>,
    position: Option<u32>,
}

/// Rich non-destructive preview of MusicBrainz metadata for Track Properties enrichment.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MbRichEnrichment {
    pub found: bool,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub year: Option<String>,
    pub release_date: Option<String>,
    pub genre: Option<String>,
    pub label: Option<String>,
    pub catalog_number: Option<String>,
    pub country: Option<String>,
    pub track_number: Option<i32>,
    pub track_total: Option<i32>,
    pub disc_number: Option<i32>,
    pub isrc: Option<String>,
    pub mb_recording_id: Option<String>,
    pub mb_release_id: Option<String>,
    pub mb_artist_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MbReleaseSearchResponse {
    releases: Option<Vec<MbReleaseResult>>,
}

#[derive(Debug, Deserialize)]
struct MbReleaseResult {
    id: String,
    date: Option<String>,
    country: Option<String>,
    #[serde(rename = "label-info")]
    label_info: Option<Vec<MbLabelInfo>>,
    #[serde(rename = "release-group")]
    release_group: Option<MbReleaseGroupPartial>,
}

#[derive(Debug, Deserialize)]
struct MbLabelInfo {
    label: Option<MbLabel>,
}

#[derive(Debug, Deserialize)]
struct MbLabel {
    name: String,
}

#[derive(Debug, Deserialize)]
struct MbReleaseGroupPartial {
    #[serde(rename = "primary-type")]
    primary_type: Option<String>,
    #[serde(rename = "secondary-types")]
    secondary_types: Option<Vec<String>>,
}

/// Artist detail response when fetching `inc=artist-rels`.
#[derive(Debug, Deserialize)]
struct MbArtistDetailWithRels {
    relations: Option<Vec<MbArtistRel>>,
}

#[derive(Debug, Deserialize, Clone)]
struct MbArtistRel {
    #[serde(rename = "type")]
    rel_type: String,
    /// Populated only for artist-to-artist relations.
    artist: Option<MbRelatedArtist>,
}

#[derive(Debug, Deserialize, Clone)]
struct MbRelatedArtist {
    name: String,
}

#[derive(Debug, Deserialize)]
struct MbReleaseGroupBrowseResponse {
    #[serde(rename = "release-groups")]
    release_groups: Option<Vec<MbReleaseGroupItem>>,
}

#[derive(Debug, Deserialize)]
struct MbReleaseGroupItem {
    id: String,
    title: String,
    #[serde(rename = "primary-type")]
    primary_type: Option<String>,
    #[serde(rename = "secondary-types")]
    secondary_types: Option<Vec<String>>,
    #[serde(rename = "first-release-date")]
    first_release_date: Option<String>,
}

// ── Additional public return types ────────────────────────────────────────────

/// Result of enriching a local track with MusicBrainz recording data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MbTrackEnrichment {
    /// MusicBrainz Recording ID written back to the local database.
    pub mbid: Option<String>,
    /// Top genre tag for the recording.
    pub genre: Option<String>,
    /// ISRC codes (International Standard Recording Codes) for this recording.
    pub isrcs: Vec<String>,
}

/// Release metadata from MusicBrainz (label, year, country, release type).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MbReleaseInfo {
    pub mbid: Option<String>,
    pub year: Option<String>,
    pub country: Option<String>,
    pub label: Option<String>,
    /// e.g. "Album", "EP", "Single", "Live", "Compilation"
    pub release_type: Option<String>,
}

/// An artist related to the queried artist on MusicBrainz.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MbSimilarArtist {
    pub name: String,
    /// MB relation type e.g. "member of band", "collaboration", "supporting musician".
    pub relation_type: String,
    /// `true` when this artist has at least one track in the local library.
    pub in_library: bool,
}

/// A release group (album/EP/single/etc.) from an artist's MusicBrainz discography.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MbDiscographyItem {
    /// MusicBrainz Release Group ID (UUID).
    pub mbid: String,
    pub title: String,
    pub year: Option<String>,
    /// Primary or most specific release type e.g. "Album", "EP", "Single", "Live".
    pub release_type: String,
    /// Cover Art Archive URL for the front cover (250px thumbnail).
    /// The URL may return a 404 if no cover art has been submitted.
    pub cover_url: String,
}

// ── Shared helpers ────────────────────────────────────────────────────────────

/// Build a human-readable release type from MB primary + secondary type fields.
fn release_type_label(primary: &Option<String>, secondary: &Option<Vec<String>>) -> String {
    if let Some(sec) = secondary {
        if !sec.is_empty() {
            return sec[0].clone();
        }
    }
    primary.clone().unwrap_or_else(|| "Release".into())
}

/// Extract the 4-digit year from a date string like "2001-06-04", "2001", or "2001-06".
fn year_from_date(date: &str) -> String {
    date.split('-').next().unwrap_or(date).to_string()
}

// ── New Tauri commands ────────────────────────────────────────────────────────

/// Search MusicBrainz for a recording by artist + title.
///
/// Writes the found `musicbrainz_recording_id` and top genre back to the
/// local database (best-effort, silent on DB failure) and returns any ISRC codes.
///
/// Uses 1 HTTP request: `/recording?query=...&inc=isrcs+genres+tags`.
#[tauri::command]
pub async fn enrich_track_metadata_mb(
    track_id: i64,
    artist: String,
    title: String,
    db: tauri::State<'_, crate::db::Database>,
) -> Result<MbTrackEnrichment, String> {
    let rec_query = format!("artist:\"{}\" AND recording:\"{}\"", artist, title);
    let rec_url = format!("{}/recording", MB_API_BASE);
    let data: MbRecordingSearchResponse = mb_get_json(
        &rec_url,
        &[
            ("query", rec_query.as_str()),
            ("limit", "1"),
            ("inc", "isrcs+genres+tags"),
            ("fmt", "json"),
        ],
        MB_SEARCH_TTL,
        "MusicBrainz recording search",
    )
    .await?;

    let recording = match data.recordings.and_then(|v| v.into_iter().next()) {
        Some(r) => r,
        None => {
            return Ok(MbTrackEnrichment {
                mbid: None,
                genre: None,
                isrcs: vec![],
            })
        }
    };

    let mbid = recording.id.clone();
    let genres = collect_genres(recording.tags.as_ref(), recording.genres.as_ref(), 1);
    let top_genre = genres.into_iter().next();
    let isrcs = recording.isrcs.clone().unwrap_or_default();

    // Write back to DB (best-effort — don't propagate DB failures)
    {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        crate::db::queries::update_track_mb_data(
            &conn,
            track_id,
            Some(mbid.as_str()),
            top_genre.as_deref(),
        )
        .ok();

        // Also merge fetched fields into metadata_json so Track Properties reflects them
        if let Ok(Some(existing)) = crate::db::tracks::get_track_by_id(&conn, track_id) {
            let mut map: serde_json::Map<String, serde_json::Value> = existing
                .metadata_json
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or_default();
            map.insert(
                "MusicBrainzRecordingId".to_string(),
                serde_json::Value::String(mbid.clone()),
            );
            if let Some(ref g) = top_genre {
                map.entry("Genre".to_string())
                    .or_insert_with(|| serde_json::Value::String(g.clone()));
            }
            if let Some(first_isrc) = isrcs.first() {
                map.entry("Isrc".to_string())
                    .or_insert_with(|| serde_json::Value::String(first_isrc.clone()));
            }
            if let Ok(json_str) = serde_json::to_string(&map) {
                let _ = crate::db::tracks::update_track_metadata(
                    &conn,
                    track_id,
                    &crate::db::tracks::TrackMetadataPatch {
                        metadata_json: Some(Some(json_str)),
                        ..Default::default()
                    },
                );
            }
        }
    }

    Ok(MbTrackEnrichment {
        mbid: Some(mbid),
        genre: top_genre,
        isrcs,
    })
}

fn format_artist_credits(credits: Option<&Vec<MbRecordingArtistCredit>>) -> (Option<String>, Option<String>) {
    let Some(credits) = credits else {
        return (None, None);
    };
    if credits.is_empty() {
        return (None, None);
    }
    let mut joined = String::new();
    let mut first_id = None;
    for credit in credits {
        let name = credit
            .name
            .as_deref()
            .or_else(|| credit.artist.as_ref().map(|a| a.name.as_str()))
            .unwrap_or("");
        joined.push_str(name);
        if let Some(ref jp) = credit.joinphrase {
            joined.push_str(jp);
        }
        if first_id.is_none() {
            first_id = credit.artist.as_ref().map(|a| a.id.clone());
        }
    }
    let trimmed = joined.trim().to_string();
    (if trimmed.is_empty() { None } else { Some(trimmed) }, first_id)
}

/// Non-destructive MusicBrainz lookup returning rich recording + release tags for user preview.
#[tauri::command]
pub async fn lookup_track_metadata_mb(
    artist: String,
    title: String,
    album: Option<String>,
) -> Result<MbRichEnrichment, String> {
    let artist_clean = artist.replace('"', "");
    let title_clean = title.replace('"', "");
    let mut query = format!("artist:\"{}\" AND recording:\"{}\"", artist_clean, title_clean);
    if let Some(ref alb) = album {
        let alb_clean = alb.trim().replace('"', "");
        if !alb_clean.is_empty() {
            query.push_str(&format!(" AND release:\"{}\"", alb_clean));
        }
    }

    let rec_url = format!("{}/recording", MB_API_BASE);
    let data: MbRecordingSearchResponse = mb_get_json(
        &rec_url,
        &[
            ("query", query.as_str()),
            ("limit", "3"),
            ("fmt", "json"),
        ],
        MB_SEARCH_TTL,
        "MusicBrainz recording lookup",
    )
    .await?;

    let mut recording = data.recordings.and_then(|v| v.into_iter().next());

    // Fallback without album constraint if strict search returned nothing
    if recording.is_none() && album.as_deref().map_or(false, |a| !a.trim().is_empty()) {
        let fallback_query = format!("artist:\"{}\" AND recording:\"{}\"", artist_clean, title_clean);
        let fallback_data: MbRecordingSearchResponse = mb_get_json(
            &rec_url,
            &[
                ("query", fallback_query.as_str()),
                ("limit", "3"),
                ("fmt", "json"),
            ],
            MB_SEARCH_TTL,
            "MusicBrainz recording fallback lookup",
        )
        .await?;
        recording = fallback_data.recordings.and_then(|v| v.into_iter().next());
    }

    let Some(rec) = recording else {
        return Ok(MbRichEnrichment::default());
    };

    let rec_id = rec.id.clone();
    fetch_recording_detail_enrichment(&rec_id, album.as_deref(), None, Some(rec)).await
}

/// Non-destructive MusicBrainz lookup by canonical Recording MBID (used by AcoustID fingerprinting).
/// Supports an optional `preferred_release_id` for folder/album release clustering.
pub async fn lookup_recording_by_mbid(
    mbid: String,
    preferred_album: Option<String>,
    preferred_release_id: Option<String>,
) -> Result<MbRichEnrichment, String> {
    let id = mbid.trim();
    if id.is_empty() {
        return Ok(MbRichEnrichment::default());
    }
    fetch_recording_detail_enrichment(
        id,
        preferred_album.as_deref(),
        preferred_release_id.as_deref(),
        None,
    )
    .await
}

async fn fetch_recording_detail_enrichment(
    recording_id: &str,
    album: Option<&str>,
    preferred_release_id: Option<&str>,
    fallback_rec: Option<MbRecordingResult>,
) -> Result<MbRichEnrichment, String> {
    // Fetch full recording detail with releases, ISRCs, genres, tags, artist-credits
    let detail_url = format!("{}/recording/{}", MB_API_BASE, recording_id);
    let detailed: MbRecordingResult = match mb_get_json(
        &detail_url,
        &[
            ("inc", "releases+isrcs+genres+tags+artist-credits+media+labels"),
            ("fmt", "json"),
        ],
        MB_DETAIL_TTL,
        "MusicBrainz recording detail",
    )
    .await
    {
        Ok(d) => d,
        Err(e) => match fallback_rec {
            Some(rec) => rec,
            None => return Err(e),
        },
    };

    let (artist_name, mb_artist_id) = format_artist_credits(detailed.artist_credit.as_ref());
    let genres = collect_genres(detailed.tags.as_ref(), detailed.genres.as_ref(), 3);
    let genre = if genres.is_empty() {
        None
    } else {
        Some(genres.join("; "))
    };
    let isrc = detailed.isrcs.as_ref().and_then(|v| v.first().cloned());

    // Pick best matching release:
    // 1. Exact preferred_release_id (album clustering)
    // 2. Exact matching album title if supplied
    // 3. Earliest dated release, else first release
    let chosen_release = detailed.releases.as_ref().and_then(|rels| {
        if let Some(pref_id) = preferred_release_id {
            let trimmed = pref_id.trim();
            if !trimmed.is_empty() {
                if let Some(exact_id) = rels.iter().find(|r| r.id == trimmed) {
                    return Some(exact_id);
                }
            }
        }
        if let Some(want_alb) = album {
            let want_lower = want_alb.trim().to_lowercase();
            if !want_lower.is_empty() {
                if let Some(exact) = rels.iter().find(|r| {
                    r.title
                        .as_deref()
                        .map_or(false, |t| t.to_lowercase() == want_lower)
                }) {
                    return Some(exact);
                }
            }
        }
        rels.iter()
            .filter(|r| r.date.as_deref().map_or(false, |d| !d.is_empty()))
            .min_by(|a, b| a.date.cmp(&b.date))
            .or_else(|| rels.first())
    });

    let mut out = MbRichEnrichment {
        found: true,
        title: detailed.title.clone(),
        artist: artist_name,
        genre,
        isrc,
        mb_recording_id: Some(detailed.id.clone()),
        mb_artist_id,
        ..Default::default()
    };

    if let Some(rel) = chosen_release {
        out.album = rel.title.clone();
        out.mb_release_id = Some(rel.id.clone());
        out.country = rel.country.clone().filter(|c| !c.is_empty());
        if let Some(ref date) = rel.date {
            if !date.trim().is_empty() {
                out.release_date = Some(date.clone());
                let y = year_from_date(date);
                if y.len() == 4 && y.chars().all(|c| c.is_ascii_digit()) {
                    out.year = Some(y);
                }
            }
        }
        let (alb_artist, _) = format_artist_credits(rel.artist_credit.as_ref());
        out.album_artist = alb_artist;

        if let Some(li) = rel.label_info.as_ref().and_then(|v| v.first()) {
            out.label = li.label.as_ref().map(|l| l.name.clone());
            out.catalog_number = li
                .catalog_number
                .clone()
                .filter(|c| !c.trim().is_empty() && !c.eq_ignore_ascii_case("[none]"));
        }

        if let Some(med) = rel.media.as_ref().and_then(|v| v.first()) {
            out.disc_number = med.position.map(|p| p as i32);
            out.track_total = med.track_count.map(|c| c as i32);
            if let Some(tr) = med.track.as_ref().and_then(|v| v.first()) {
                out.track_number = tr
                    .position
                    .map(|p| p as i32)
                    .or_else(|| tr.number.as_deref().and_then(|n| n.parse::<i32>().ok()));
            }
        }
    }

    Ok(out)
}

/// Search MusicBrainz for a release matching the given album + artist name.
/// Returns label, release year, country, and release type (Album/EP/Single/etc.).
///
/// Uses 1 HTTP request: `/release?query=...&inc=labels+release-groups`.
#[tauri::command]
pub async fn get_release_mb_info(
    album_name: String,
    artist_name: String,
) -> Result<MbReleaseInfo, String> {
    let rel_query = format!("release:\"{}\" AND artist:\"{}\"", album_name, artist_name);
    let rel_url = format!("{}/release", MB_API_BASE);
    let data: MbReleaseSearchResponse = mb_get_json(
        &rel_url,
        &[
            ("query", rel_query.as_str()),
            ("limit", "1"),
            ("inc", "labels+release-groups"),
            ("fmt", "json"),
        ],
        MB_SEARCH_TTL,
        "MusicBrainz release search",
    )
    .await?;

    let release = match data.releases.and_then(|v| v.into_iter().next()) {
        Some(r) => r,
        None => {
            return Ok(MbReleaseInfo {
                mbid: None,
                year: None,
                country: None,
                label: None,
                release_type: None,
            })
        }
    };

    let year = release.date.as_deref().map(year_from_date);
    let label = release
        .label_info
        .as_deref()
        .and_then(|infos| infos.first())
        .and_then(|li| li.label.as_ref())
        .map(|l| l.name.clone());
    let release_type = release
        .release_group
        .as_ref()
        .map(|rg| release_type_label(&rg.primary_type, &rg.secondary_types));

    Ok(MbReleaseInfo {
        mbid: Some(release.id),
        year,
        country: release.country,
        label,
        release_type,
    })
}

/// Find artists related to the given artist on MusicBrainz (band members,
/// collaborators, etc.) and mark which ones exist in the local library.
///
/// Makes 2 rate-limited HTTP requests:
/// 1. Artist search to resolve the MBID.
/// 2. `/artist/<MBID>?inc=artist-rels` to get related artists.
#[tauri::command]
pub async fn get_similar_artists_mb(
    artist_name: String,
    db: tauri::State<'_, crate::db::Database>,
) -> Result<Vec<MbSimilarArtist>, String> {
    // ── 1. Resolve artist MBID ────────────────────────────────────────────────
    let artist_query = format!("artist:\"{}\"", artist_name);
    let search_url = format!("{}/artist", MB_API_BASE);
    let search_data: MbArtistSearchResponse = mb_get_json(
        &search_url,
        &[("query", artist_query.as_str()), ("limit", "1"), ("fmt", "json")],
        MB_SEARCH_TTL,
        "MB artist search",
    )
    .await?;

    let mbid = match search_data.artists.and_then(|v| v.into_iter().next()) {
        Some(a) => a.id,
        None => return Ok(vec![]),
    };

    // ── 2. Fetch artist-to-artist relations ───────────────────────────────────
    let detail_url = format!("{}/artist/{}", MB_API_BASE, mbid);
    let Ok(detail) = mb_get_json::<MbArtistDetailWithRels>(
        &detail_url,
        &[("inc", "artist-rels"), ("fmt", "json")],
        MB_DETAIL_TTL,
        "MB artist detail",
    )
    .await
    else {
        return Ok(vec![]);
    };

    let artist_rels: Vec<(String, String)> = detail
        .relations
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| r.artist.map(|a| (a.name, r.rel_type)))
        .take(30)
        .collect();

    if artist_rels.is_empty() {
        return Ok(vec![]);
    }

    // ── 3. Cross-reference with local library ─────────────────────────────────
    let local_lower: Vec<String> = {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT DISTINCT lower(artist) FROM tracks WHERE artist IS NOT NULL")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };

    let results = artist_rels
        .into_iter()
        .map(|(name, relation_type)| {
            let in_library = local_lower.iter().any(|la| *la == name.to_lowercase());
            MbSimilarArtist {
                name,
                relation_type,
                in_library,
            }
        })
        .collect();

    Ok(results)
}

/// Fetch the full release-group discography for an artist from MusicBrainz,
/// sorted newest-first.
///
/// Makes 2 rate-limited HTTP requests:
/// 1. Artist search to resolve the MBID.
/// 2. `/release-group?artist=<MBID>&limit=100` to get all release groups.
#[tauri::command]
pub async fn get_artist_discography_mb(
    artist_name: String,
) -> Result<Vec<MbDiscographyItem>, String> {
    // ── 1. Resolve MBID ───────────────────────────────────────────────────────
    let artist_query = format!("artist:\"{}\"", artist_name);
    let search_url = format!("{}/artist", MB_API_BASE);
    let search_data: MbArtistSearchResponse = mb_get_json(
        &search_url,
        &[("query", artist_query.as_str()), ("limit", "1"), ("fmt", "json")],
        MB_SEARCH_TTL,
        "MB search",
    )
    .await?;

    let mbid = match search_data.artists.and_then(|v| v.into_iter().next()) {
        Some(a) => a.id,
        None => return Ok(vec![]),
    };

    // ── 2. Browse release-groups by MBID ──────────────────────────────────────
    let browse_url = format!("{}/release-group", MB_API_BASE);
    let Ok(data) = mb_get_json::<MbReleaseGroupBrowseResponse>(
        &browse_url,
        &[("artist", mbid.as_str()), ("limit", "100"), ("fmt", "json")],
        MB_DETAIL_TTL,
        "MB browse",
    )
    .await
    else {
        return Ok(vec![]);
    };

    let mut items: Vec<MbDiscographyItem> = data
        .release_groups
        .unwrap_or_default()
        .into_iter()
        .map(|rg| {
            let cover_url = format!(
                "https://coverartarchive.org/release-group/{}/front-250",
                rg.id
            );
            MbDiscographyItem {
                mbid: rg.id,
                title: rg.title,
                year: rg.first_release_date.as_deref().map(year_from_date),
                release_type: release_type_label(&rg.primary_type, &rg.secondary_types),
                cover_url,
            }
        })
        .collect();

    // Sort newest-first; items without a year sink to the bottom
    items.sort_by(|a, b| match (&b.year, &a.year) {
        (Some(y1), Some(y2)) => y1.cmp(y2),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });

    Ok(items)
}
// ── Discovery search types & commands ────────────────────────────────────────

/// Raw MB artist search result with optional area for discovery.
#[derive(Debug, Deserialize)]
struct MbArtistSearchResultRaw {
    id: String,
    name: String,
    disambiguation: Option<String>,
    #[serde(rename = "type")]
    artist_type: Option<String>,
    country: Option<String>,
    tags: Option<Vec<MbTag>>,
    genres: Option<Vec<MbTag>>,
    #[serde(rename = "life-span")]
    life_span: Option<MbLifeSpan>,
}

#[derive(Debug, Deserialize)]
struct MbLifeSpan {
    begin: Option<String>,
    end: Option<String>,
    ended: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct MbArtistSearchMultiResponse {
    artists: Option<Vec<MbArtistSearchResultRaw>>,
}

/// Raw MB release-group search result for discovery.
#[derive(Debug, Deserialize)]
struct MbReleaseGroupSearchRaw {
    id: String,
    title: String,
    #[serde(rename = "primary-type")]
    primary_type: Option<String>,
    #[serde(rename = "secondary-types")]
    secondary_types: Option<Vec<String>>,
    #[serde(rename = "first-release-date")]
    first_release_date: Option<String>,
    #[serde(rename = "artist-credit")]
    artist_credit: Option<Vec<MbArtistCredit>>,
    tags: Option<Vec<MbTag>>,
    releases: Option<Vec<MbReleaseInGroup>>,
}

#[derive(Debug, Deserialize)]
struct MbArtistCredit {
    name: Option<String>,
    artist: Option<MbArtistCreditArtist>,
}

#[derive(Debug, Deserialize)]
struct MbArtistCreditArtist {
    id: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct MbReleaseInGroup {
    id: String,
    country: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MbReleaseGroupSearchMultiResponse {
    #[serde(rename = "release-groups")]
    release_groups: Option<Vec<MbReleaseGroupSearchRaw>>,
}

// ── Public discovery result types ─────────────────────────────────────────────

/// A single artist result from a MusicBrainz discovery search.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MbDiscoverArtist {
    pub mbid: String,
    pub name: String,
    pub disambiguation: Option<String>,
    pub artist_type: Option<String>,
    pub country: Option<String>,
    pub genres: Vec<String>,
    pub active_years: Option<String>,
}

/// A single release-group result from a MusicBrainz discovery search.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MbDiscoverRelease {
    pub mbid: String,
    pub title: String,
    pub artist_name: String,
    pub artist_mbid: Option<String>,
    pub release_type: String,
    pub year: Option<String>,
    pub country: Option<String>,
    pub genres: Vec<String>,
}

/// Search MusicBrainz for artists matching `query`. Returns up to `limit`
/// results (max 25). Single HTTP request.
#[tauri::command]
pub async fn search_artists_mb(
    query: String,
    limit: Option<u32>,
) -> Result<Vec<MbDiscoverArtist>, String> {
    let lim = limit.unwrap_or(15).min(25).to_string();
    let search_url = format!("{}/artist", MB_API_BASE);
    let data: MbArtistSearchMultiResponse = mb_get_json(
        &search_url,
        &[("query", query.as_str()), ("limit", lim.as_str()), ("fmt", "json")],
        MB_SEARCH_TTL,
        "MB search",
    )
    .await?;

    let results = data
        .artists
        .unwrap_or_default()
        .into_iter()
        .map(|a| {
            let genres = collect_genres(a.tags.as_ref(), a.genres.as_ref(), 5);
            let active_years = a
                .life_span
                .map(|ls| {
                    let begin = ls.begin.as_deref().map(year_from_date).unwrap_or_default();
                    let end = if ls.ended.unwrap_or(false) {
                        ls.end
                            .as_deref()
                            .map(year_from_date)
                            .unwrap_or_else(|| "?".into())
                    } else {
                        "present".into()
                    };
                    if begin.is_empty() {
                        return String::new();
                    }
                    format!("{} – {}", begin, end)
                })
                .filter(|s| !s.is_empty());

            MbDiscoverArtist {
                mbid: a.id,
                name: a.name,
                disambiguation: a.disambiguation.filter(|d| !d.is_empty()),
                artist_type: a.artist_type,
                country: a.country.filter(|c| !c.is_empty()),
                genres,
                active_years,
            }
        })
        .collect();

    Ok(results)
}

/// Search MusicBrainz for release groups (albums/EPs/singles) matching `query`.
/// Returns up to `limit` results (max 25). Single HTTP request.
#[tauri::command]
pub async fn search_releases_mb(
    query: String,
    limit: Option<u32>,
) -> Result<Vec<MbDiscoverRelease>, String> {
    let lim = limit.unwrap_or(15).min(25).to_string();
    let search_url = format!("{}/release-group", MB_API_BASE);
    let data: MbReleaseGroupSearchMultiResponse = mb_get_json(
        &search_url,
        &[("query", query.as_str()), ("limit", lim.as_str()), ("fmt", "json")],
        MB_SEARCH_TTL,
        "MB search",
    )
    .await?;

    let results = data
        .release_groups
        .unwrap_or_default()
        .into_iter()
        .map(|rg| {
            let (artist_name, artist_mbid) = rg
                .artist_credit
                .and_then(|ac| ac.into_iter().next())
                .map(|ac| {
                    let name = ac.name.unwrap_or_else(|| {
                        ac.artist
                            .as_ref()
                            .map(|a| a.name.clone())
                            .unwrap_or_default()
                    });
                    let mbid = ac.artist.map(|a| a.id);
                    (name, mbid)
                })
                .unwrap_or_else(|| ("Unknown Artist".into(), None));

            let country = rg.releases.and_then(|rels| {
                rels.into_iter()
                    .find_map(|r| r.country.filter(|c| !c.is_empty()))
            });

            let genres = collect_genres(rg.tags.as_ref(), None, 3);

            MbDiscoverRelease {
                mbid: rg.id,
                title: rg.title,
                artist_name,
                artist_mbid,
                release_type: release_type_label(&rg.primary_type, &rg.secondary_types),
                year: rg.first_release_date.as_deref().map(year_from_date),
                country,
                genres,
            }
        })
        .collect();

    Ok(results)
}

// ── Track fetching commands ──────────────────────────────────────────────────

/// A single track from a MusicBrainz release.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MbTrack {
    pub mbid: String,
    pub title: String,
    pub artist: String,
    pub duration_ms: Option<u32>,
    pub track_number: u32,
    pub disc_number: u32,
}

#[derive(Debug, Deserialize)]
struct MbArtistRecordingsResponse {
    recordings: Option<Vec<MbArtistRecording>>,
}

#[derive(Debug, Deserialize)]
struct MbArtistRecording {
    id: String,
    title: String,
    length: Option<u32>,
    #[serde(rename = "artist-credit")]
    artist_credit: Option<Vec<MbArtistCredit>>,
}

#[derive(Debug, Deserialize)]
struct MbReleaseGroupDetail {
    releases: Option<Vec<MbReleaseInGroupDetail>>,
}

#[derive(Debug, Deserialize)]
struct MbReleaseInGroupDetail {
    id: String,
    status: Option<String>,
    country: Option<String>,
    #[serde(rename = "track-count")]
    track_count: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct MbReleaseDetail {
    media: Option<Vec<MbMedia>>,
}

#[derive(Debug, Deserialize)]
struct MbMedia {
    position: u32,
    tracks: Vec<MbTrackRaw>,
}

#[derive(Debug, Deserialize)]
struct MbTrackRaw {
    title: String,
    length: Option<u32>,
    position: u32,
    recording: MbRecordingPartial,
}

#[derive(Debug, Deserialize)]
struct MbRecordingPartial {
    id: String,
    #[serde(rename = "artist-credit")]
    artist_credit: Option<Vec<MbArtistCredit>>,
}

/// Fetch all tracks for a given release-group MBID.
///
/// Makes up to 2 HTTP requests (browse releases + release detail).
#[tauri::command]
pub async fn get_release_group_tracks_mb(rg_mbid: String) -> Result<Vec<MbTrack>, String> {
    // 1. Get releases for this release group to find the "best" one
    let rg_url = format!("{}/release-group/{}", MB_API_BASE, rg_mbid);
    let rg_data: MbReleaseGroupDetail = mb_get_json(
        &rg_url,
        &[("inc", "releases"), ("fmt", "json")],
        MB_DETAIL_TTL,
        "MB release-group browse",
    )
    .await?;

    let releases = rg_data.releases.unwrap_or_default();
    if releases.is_empty() {
        return Ok(vec![]);
    }

    // Select the "best" release: Priority for Official status, then specific countries
    let best_release = releases
        .iter()
        .find(|r| {
            r.status.as_deref() == Some("Official")
                && (r.country.as_deref() == Some("US") || r.country.as_deref() == Some("GB"))
        })
        .or_else(|| {
            releases
                .iter()
                .find(|r| r.status.as_deref() == Some("Official"))
        })
        .unwrap_or_else(|| &releases[0]);

    let release_mbid = &best_release.id;

    // 2. Fetch recordings for the selected release
    let rel_url = format!("{}/release/{}", MB_API_BASE, release_mbid);
    let rel_data: MbReleaseDetail = mb_get_json(
        &rel_url,
        &[("inc", "recordings+artist-credits"), ("fmt", "json")],
        MB_DETAIL_TTL,
        "MB release detail",
    )
    .await?;

    let mut tracks = Vec::new();

    for media in rel_data.media.unwrap_or_default() {
        for track in media.tracks {
            let artist_name = track
                .recording
                .artist_credit
                .and_then(|ac| ac.into_iter().next())
                .map(|ac| {
                    ac.name.unwrap_or_else(|| {
                        ac.artist
                            .as_ref()
                            .map(|a| a.name.clone())
                            .unwrap_or_default()
                    })
                })
                .unwrap_or_else(|| "Unknown Artist".into());

            tracks.push(MbTrack {
                mbid: track.recording.id,
                title: track.title,
                artist: artist_name,
                duration_ms: track.length,
                track_number: track.position,
                disc_number: media.position,
            });
        }
    }

    Ok(tracks)
}

/// Fetch a list of recordings (featured tracks) for an artist by MBID.
#[tauri::command]
pub async fn get_artist_top_tracks_mb(artist_mbid: String) -> Result<Vec<MbTrack>, String> {
    let rec_url = format!("{}/recording", MB_API_BASE);
    let data: MbArtistRecordingsResponse = mb_get_json(
        &rec_url,
        &[
            ("artist", artist_mbid.as_str()),
            ("limit", "20"),
            ("inc", "artist-credits"),
            ("fmt", "json"),
        ],
        MB_DETAIL_TTL,
        "MB recordings",
    )
    .await?;

    let tracks = data
        .recordings
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let artist_name = r
                .artist_credit
                .and_then(|ac| ac.into_iter().next())
                .map(|ac| {
                    ac.name.unwrap_or_else(|| {
                        ac.artist
                            .as_ref()
                            .map(|a| a.name.clone())
                            .unwrap_or_default()
                    })
                })
                .unwrap_or_else(|| "Unknown Artist".into());

            MbTrack {
                mbid: r.id,
                title: r.title,
                artist: artist_name,
                duration_ms: r.length,
                track_number: (i + 1) as u32,
                disc_number: 1,
            }
        })
        .collect();

    Ok(tracks)
}
