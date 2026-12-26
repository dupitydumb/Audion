//! Multi-provider free metadata enricher (no API keys required).
//!
//! Queries four free public music databases concurrently and merges their best fields:
//! 1. **MusicBrainz** — canonical Title, Artist, Album, Album Artist, Label, Catalog #, Country, ISRC, MBIDs
//! 2. **Deezer Public API** — BPM, ISRC, Release Date, Explicit flag, Track/Disc #, Cover Art
//! 3. **iTunes Search API** — Primary Genre, Release Date, Track/Disc totals, Country, Explicit, Cover Art
//! 4. **Discogs Public API** — Subgenres/Styles (`STYLE`), Barcode, Media Type, Credits (Producer/Engineer/Composer/Remixer), Label/Catalog #, Community Rating

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

const ENRICHER_USER_AGENT: &str = "Audion/1.6.5 (https://audionplayer.com)";

static ENRICHER_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

fn http_client() -> Result<&'static reqwest::Client, String> {
    if let Some(c) = ENRICHER_CLIENT.get() {
        return Ok(c);
    }
    let client = reqwest::Client::builder()
        .user_agent(ENRICHER_USER_AGENT)
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|e| format!("HTTP client error: {}", e))?;
    Ok(ENRICHER_CLIENT.get_or_init(|| client))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EnrichedField {
    pub value: String,
    pub source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MultiProviderEnrichment {
    pub found: bool,
    pub providers_matched: Vec<String>,
    pub fields: HashMap<String, EnrichedField>,
    pub cover_url: Option<String>,
}

/// Normalize text for fuzzy title/artist matching across providers.
fn normalize_match_str(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Strip parenthetical/bracketed suffixes like "(Remastered)" or "[Live]" for looser comparison.
fn strip_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    normalize_match_str(&out)
}

fn match_score(want_artist: &str, want_title: &str, got_artist: &str, got_title: &str) -> i32 {
    let wa = normalize_match_str(want_artist);
    let wt = normalize_match_str(want_title);
    let ga = normalize_match_str(got_artist);
    let gt = normalize_match_str(got_title);

    let mut score = 0;
    if gt == wt {
        score += 50;
    } else if strip_brackets(got_title) == strip_brackets(want_title) && !wt.is_empty() {
        score += 38;
    } else if !wt.is_empty() && (gt.contains(&wt) || wt.contains(&gt)) {
        score += 22;
    } else {
        return -10;
    }

    if ga == wa {
        score += 50;
    } else if !wa.is_empty() && (ga.contains(&wa) || wa.contains(&ga)) {
        score += 30;
    } else {
        // Check token overlap for multi-artist strings ("Artist A & Artist B")
        let wa_tokens: Vec<&str> = wa.split_whitespace().collect();
        let hits = wa_tokens.iter().filter(|t| t.len() > 2 && ga.contains(*t)).count();
        if hits > 0 {
            score += 18;
        } else {
            return -10;
        }
    }

    score
}

fn year_from_date(date: &str) -> Option<String> {
    let y: String = date.trim().chars().take(4).collect();
    if y.len() == 4 && y.chars().all(|c| c.is_ascii_digit()) {
        Some(y)
    } else {
        None
    }
}

fn insert_if_missing(
    fields: &mut HashMap<String, EnrichedField>,
    key: &str,
    value: Option<String>,
    source: &str,
) {
    if fields.contains_key(key) {
        return;
    }
    if let Some(v) = value {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            fields.insert(
                key.to_string(),
                EnrichedField {
                    value: trimmed.to_string(),
                    source: source.to_string(),
                },
            );
        }
    }
}

fn set_field(
    fields: &mut HashMap<String, EnrichedField>,
    key: &str,
    value: Option<String>,
    source: &str,
) {
    if let Some(v) = value {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            fields.insert(
                key.to_string(),
                EnrichedField {
                    value: trimmed.to_string(),
                    source: source.to_string(),
                },
            );
        }
    }
}

// ── 1. Deezer Public API (no key) ────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct DeezerSearchResponse {
    data: Option<Vec<DeezerSearchTrack>>,
}

#[derive(Debug, Deserialize)]
struct DeezerSearchTrack {
    id: u64,
    title: String,
    artist: Option<DeezerArtist>,
    album: Option<DeezerAlbum>,
}

#[derive(Debug, Deserialize)]
struct DeezerArtist {
    name: String,
}

#[derive(Debug, Deserialize)]
struct DeezerAlbum {
    title: Option<String>,
    cover_xl: Option<String>,
    cover_big: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DeezerTrackDetail {
    title: Option<String>,
    isrc: Option<String>,
    track_position: Option<u32>,
    disk_number: Option<u32>,
    release_date: Option<String>,
    explicit_lyrics: Option<bool>,
    bpm: Option<f64>,
    artist: Option<DeezerArtist>,
    album: Option<DeezerAlbumDetail>,
}

#[derive(Debug, Deserialize)]
struct DeezerAlbumDetail {
    title: Option<String>,
    release_date: Option<String>,
    cover_xl: Option<String>,
    cover_big: Option<String>,
}

#[derive(Debug, Default)]
struct ProviderPartial {
    provider: &'static str,
    matched: bool,
    fields: HashMap<String, String>,
    cover_url: Option<String>,
}

async fn fetch_deezer(artist: &str, title: &str) -> ProviderPartial {
    let mut out = ProviderPartial {
        provider: "Deezer",
        ..Default::default()
    };
    let Ok(client) = http_client() else {
        return out;
    };

    let q = format!(
        "artist:\"{}\" track:\"{}\"",
        artist.replace('"', ""),
        title.replace('"', "")
    );
    let resp = match client
        .get("https://api.deezer.com/search")
        .query(&[("q", q.as_str()), ("limit", "5")])
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return out,
    };

    let Ok(search) = resp.json::<DeezerSearchResponse>().await else {
        return out;
    };

    let best = search
        .data
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| {
            let got_artist = item.artist.as_ref().map(|a| a.name.as_str()).unwrap_or("");
            let score = match_score(artist, title, got_artist, &item.title);
            (score >= 40).then_some((score, item))
        })
        .max_by_key(|(s, _)| *s)
        .map(|(_, item)| item);

    let Some(track_hit) = best else {
        return out;
    };

    // Fetch full track detail to get BPM, ISRC, disk_number, track_position, release_date
    let detail_url = format!("https://api.deezer.com/track/{}", track_hit.id);
    let detail = match client.get(&detail_url).send().await {
        Ok(r) if r.status().is_success() => r.json::<DeezerTrackDetail>().await.ok(),
        _ => None,
    };

    out.matched = true;
    if let Some(d) = detail {
        if let Some(t) = d.title {
            out.fields.insert("title".into(), t);
        }
        if let Some(a) = d.artist.map(|a| a.name) {
            out.fields.insert("artist".into(), a);
        }
        if let Some(ref alb) = d.album {
            if let Some(ref t) = alb.title {
                out.fields.insert("album".into(), t.clone());
            }
            out.cover_url = alb.cover_xl.clone().or_else(|| alb.cover_big.clone());
        }
        if let Some(isrc) = d.isrc.filter(|s| !s.trim().is_empty()) {
            out.fields.insert("Isrc".into(), isrc);
        }
        if let Some(bpm) = d.bpm.filter(|&b| b > 20.0 && b < 400.0) {
            let formatted = if (bpm - bpm.round()).abs() < 0.05 {
                format!("{}", bpm.round() as i32)
            } else {
                format!("{:.1}", bpm)
            };
            out.fields.insert("Bpm".into(), formatted);
        }
        if let Some(pos) = d.track_position.filter(|&n| n > 0) {
            out.fields.insert("track_number".into(), pos.to_string());
        }
        if let Some(disc) = d.disk_number.filter(|&n| n > 0) {
            out.fields.insert("disc_number".into(), disc.to_string());
        }
        let rel_date = d
            .release_date
            .filter(|s| !s.trim().is_empty())
            .or_else(|| d.album.and_then(|a| a.release_date).filter(|s| !s.trim().is_empty()));
        if let Some(date) = rel_date {
            if let Some(y) = year_from_date(&date) {
                out.fields.insert("Year".into(), y);
            }
            out.fields.insert("ReleaseDate".into(), date);
        }
        if let Some(explicit) = d.explicit_lyrics {
            if explicit {
                out.fields.insert("ParentalAdvisory".into(), "Explicit".into());
            }
        }
    } else {
        out.fields.insert("title".into(), track_hit.title);
        if let Some(a) = track_hit.artist {
            out.fields.insert("artist".into(), a.name);
        }
        if let Some(alb) = track_hit.album {
            if let Some(t) = alb.title {
                out.fields.insert("album".into(), t);
            }
            out.cover_url = alb.cover_xl.or(alb.cover_big);
        }
    }

    out
}

// ── 2. iTunes Search API (no key) ────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct ItunesSearchResponse {
    results: Option<Vec<ItunesTrack>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItunesTrack {
    track_name: Option<String>,
    artist_name: Option<String>,
    collection_name: Option<String>,
    collection_artist_name: Option<String>,
    primary_genre_name: Option<String>,
    release_date: Option<String>,
    track_number: Option<u32>,
    track_count: Option<u32>,
    disc_number: Option<u32>,
    disc_count: Option<u32>,
    country: Option<String>,
    track_explicitness: Option<String>,
    artwork_url100: Option<String>,
}

async fn fetch_itunes(artist: &str, title: &str) -> ProviderPartial {
    let mut out = ProviderPartial {
        provider: "iTunes",
        ..Default::default()
    };
    let Ok(client) = http_client() else {
        return out;
    };

    let term = format!("{} {}", artist.trim(), title.trim());
    let resp = match client
        .get("https://itunes.apple.com/search")
        .query(&[
            ("term", term.as_str()),
            ("entity", "song"),
            ("media", "music"),
            ("limit", "6"),
        ])
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return out,
    };

    let Ok(parsed) = resp.json::<ItunesSearchResponse>().await else {
        return out;
    };

    let best = parsed
        .results
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| {
            let ga = item.artist_name.as_deref().unwrap_or("");
            let gt = item.track_name.as_deref().unwrap_or("");
            let score = match_score(artist, title, ga, gt);
            (score >= 40).then_some((score, item))
        })
        .max_by_key(|(s, _)| *s)
        .map(|(_, item)| item);

    let Some(hit) = best else {
        return out;
    };

    out.matched = true;
    if let Some(t) = hit.track_name {
        out.fields.insert("title".into(), t);
    }
    if let Some(a) = hit.artist_name {
        out.fields.insert("artist".into(), a);
    }
    if let Some(alb) = hit.collection_name {
        out.fields.insert("album".into(), alb);
    }
    if let Some(aa) = hit.collection_artist_name.filter(|s| !s.trim().is_empty()) {
        out.fields.insert("AlbumArtist".into(), aa);
    }
    if let Some(g) = hit.primary_genre_name.filter(|s| !s.trim().is_empty()) {
        out.fields.insert("Genre".into(), g);
    }
    if let Some(rd) = hit.release_date.filter(|s| !s.trim().is_empty()) {
        let date_only = rd.split('T').next().unwrap_or(&rd).to_string();
        if let Some(y) = year_from_date(&date_only) {
            out.fields.insert("Year".into(), y);
        }
        out.fields.insert("ReleaseDate".into(), date_only);
    }
    if let Some(n) = hit.track_number.filter(|&n| n > 0) {
        out.fields.insert("track_number".into(), n.to_string());
    }
    if let Some(n) = hit.track_count.filter(|&n| n > 0) {
        out.fields.insert("TrackTotal".into(), n.to_string());
    }
    if let Some(n) = hit.disc_number.filter(|&n| n > 0) {
        out.fields.insert("disc_number".into(), n.to_string());
    }
    if let Some(n) = hit.disc_count.filter(|&n| n > 0) {
        out.fields.insert("DiscTotal".into(), n.to_string());
    }
    if let Some(c) = hit.country.filter(|s| !s.trim().is_empty()) {
        out.fields.insert("ReleaseCountry".into(), c);
    }
    if let Some(exp) = hit.track_explicitness {
        if exp.eq_ignore_ascii_case("explicit") {
            out.fields.insert("ParentalAdvisory".into(), "Explicit".into());
        } else if exp.eq_ignore_ascii_case("cleaned") {
            out.fields.insert("ParentalAdvisory".into(), "Clean".into());
        }
    }
    if let Some(art) = hit.artwork_url100 {
        out.cover_url = Some(art.replace("100x100bb", "1000x1000bb"));
    }

    out
}

// ── 3. Discogs Public API (unauthenticated 25 req/min) ───────────────────────

#[derive(Debug, Deserialize)]
struct DiscogsSearchResponse {
    results: Option<Vec<DiscogsSearchItem>>,
}

#[derive(Debug, Deserialize)]
struct DiscogsSearchItem {
    id: u64,
    title: Option<String>,
    year: Option<String>,
    country: Option<String>,
    genre: Option<Vec<String>>,
    style: Option<Vec<String>>,
    label: Option<Vec<String>>,
    catno: Option<String>,
    barcode: Option<Vec<String>>,
    format: Option<Vec<String>>,
    cover_image: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DiscogsReleaseDetail {
    year: Option<u32>,
    released: Option<String>,
    country: Option<String>,
    genres: Option<Vec<String>>,
    styles: Option<Vec<String>>,
    labels: Option<Vec<DiscogsLabel>>,
    formats: Option<Vec<DiscogsFormat>>,
    identifiers: Option<Vec<DiscogsIdentifier>>,
    extraartists: Option<Vec<DiscogsExtraArtist>>,
    community: Option<DiscogsCommunity>,
}

#[derive(Debug, Deserialize)]
struct DiscogsLabel {
    name: Option<String>,
    catno: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DiscogsFormat {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DiscogsIdentifier {
    #[serde(rename = "type")]
    id_type: Option<String>,
    value: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DiscogsExtraArtist {
    name: Option<String>,
    role: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DiscogsCommunity {
    rating: Option<DiscogsRating>,
}

#[derive(Debug, Deserialize)]
struct DiscogsRating {
    average: Option<f64>,
    count: Option<u32>,
}

fn clean_discogs_name(name: &str) -> String {
    // Discogs appends disambiguation numbers like "Daft Punk (2)" — strip trailing " (N)"
    let trimmed = name.trim();
    if let Some(idx) = trimmed.rfind(" (") {
        let suffix = &trimmed[idx + 2..];
        if let Some(num) = suffix.strip_suffix(')') {
            if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                return trimmed[..idx].trim().to_string();
            }
        }
    }
    trimmed.to_string()
}

fn push_credit(credits: &mut HashMap<&'static str, Vec<String>>, role_key: &'static str, name: &str) {
    let cleaned = clean_discogs_name(name);
    if cleaned.is_empty() {
        return;
    }
    let list = credits.entry(role_key).or_default();
    if !list.iter().any(|existing| existing.eq_ignore_ascii_case(&cleaned)) && list.len() < 4 {
        list.push(cleaned);
    }
}

async fn fetch_discogs(artist: &str, title: &str, album: Option<&str>) -> ProviderPartial {
    let mut out = ProviderPartial {
        provider: "Discogs",
        ..Default::default()
    };
    let Ok(client) = http_client() else {
        return out;
    };

    let mut params: Vec<(&str, String)> = vec![
        ("artist", artist.trim().to_string()),
        ("track", title.trim().to_string()),
        ("type", "release".to_string()),
        ("per_page", "5".to_string()),
    ];
    if let Some(alb) = album.map(str::trim).filter(|s| !s.is_empty()) {
        params.push(("release_title", alb.to_string()));
    }

    let resp = match client
        .get("https://api.discogs.com/database/search")
        .query(&params)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return out,
    };

    let Ok(search) = resp.json::<DiscogsSearchResponse>().await else {
        return out;
    };

    let results = search.results.unwrap_or_default();
    let target_release = album.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(title);
    let best = results
        .into_iter()
        .filter_map(|item| {
            let raw_title = item.title.as_deref().unwrap_or("");
            let (got_artist, got_title) = match raw_title.split_once(" - ") {
                Some((a, t)) => (clean_discogs_name(a), t.trim().to_string()),
                None => (String::new(), raw_title.trim().to_string()),
            };
            let s_release = match_score(artist, target_release, &got_artist, &got_title);
            let s_track = match_score(artist, title, &got_artist, &got_title);
            let score = s_release.max(s_track);
            if score >= 40 {
                Some((score, item))
            } else {
                None
            }
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, item)| item);
    let Some(hit) = best else {
        return out;
    };

    out.matched = true;

    // Fetch full release detail for credits, barcode, exact community rating, and formats
    let detail_url = format!("https://api.discogs.com/releases/{}", hit.id);
    let detail = match client.get(&detail_url).send().await {
        Ok(r) if r.status().is_success() => r.json::<DiscogsReleaseDetail>().await.ok(),
        _ => None,
    };

    if let Some(art) = hit.cover_image.filter(|u| u.starts_with("http") && !u.ends_with("spacer.gif")) {
        out.cover_url = Some(art);
    }

    if let Some(d) = detail {
        if let Some(y) = d.year.filter(|&y| y >= 1900 && y <= 2100) {
            out.fields.insert("Year".into(), y.to_string());
        }
        if let Some(rel) = d.released.filter(|s| !s.trim().is_empty()) {
            out.fields.insert("ReleaseDate".into(), rel);
        }
        if let Some(c) = d.country.filter(|s| !s.trim().is_empty()) {
            out.fields.insert("ReleaseCountry".into(), c);
        }
        if let Some(genres) = d.genres.filter(|g| !g.is_empty()) {
            out.fields.insert("Genre".into(), genres.join("; "));
        }
        if let Some(styles) = d.styles.filter(|s| !s.is_empty()) {
            out.fields.insert("STYLE".into(), styles.join("; "));
        }
        if let Some(first_label) = d.labels.and_then(|v| v.into_iter().next()) {
            if let Some(name) = first_label.name.filter(|s| !s.trim().is_empty()) {
                out.fields.insert("Label".into(), clean_discogs_name(&name));
            }
            if let Some(cat) = first_label
                .catno
                .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("none"))
            {
                out.fields.insert("CatalogNumber".into(), cat);
            }
        }
        if let Some(fmt) = d
            .formats
            .and_then(|v| v.into_iter().next())
            .and_then(|f| f.name)
            .filter(|s| !s.trim().is_empty())
        {
            out.fields.insert("OriginalMediaType".into(), fmt);
        }
        if let Some(ids) = d.identifiers {
            if let Some(barcode) = ids.into_iter().find_map(|id| {
                let is_bc = id
                    .id_type
                    .as_deref()
                    .map_or(false, |t| t.eq_ignore_ascii_case("barcode"));
                if is_bc {
                    id.value.filter(|v| !v.trim().is_empty())
                } else {
                    None
                }
            }) {
                out.fields.insert("Barcode".into(), barcode);
            }
        }
        if let Some(extras) = d.extraartists {
            let mut credits: HashMap<&'static str, Vec<String>> = HashMap::new();
            for ea in extras {
                let Some(name) = ea.name else { continue };
                let role = ea.role.unwrap_or_default().to_lowercase();
                if role.contains("producer") {
                    push_credit(&mut credits, "Producer", &name);
                } else if role.contains("written") || role.contains("composed") || role.contains("music by") {
                    push_credit(&mut credits, "Composer", &name);
                } else if role.contains("mix") {
                    push_credit(&mut credits, "MixEngineer", &name);
                } else if role.contains("engineer") || role.contains("mastered") {
                    push_credit(&mut credits, "Engineer", &name);
                } else if role.contains("remix") {
                    push_credit(&mut credits, "Remixer", &name);
                } else if role.contains("conductor") {
                    push_credit(&mut credits, "Conductor", &name);
                }
            }
            for (k, vals) in credits {
                if !vals.is_empty() {
                    out.fields.insert(k.to_string(), vals.join("; "));
                }
            }
        }
        if let Some(r) = d.community.and_then(|c| c.rating) {
            if r.count.unwrap_or(0) >= 3 {
                if let Some(avg) = r.average.filter(|&a| a > 0.0 && a <= 5.0) {
                    let stars = (avg.round() as u8).clamp(1, 5);
                    out.fields.insert("Rating".into(), stars.to_string());
                }
            }
        }
    } else {
        // Fallback to search hit summary fields if detail endpoint was rate-limited
        if let Some(y) = hit.year.filter(|s| !s.trim().is_empty()) {
            out.fields.insert("Year".into(), y);
        }
        if let Some(c) = hit.country.filter(|s| !s.trim().is_empty()) {
            out.fields.insert("ReleaseCountry".into(), c);
        }
        if let Some(genres) = hit.genre.filter(|g| !g.is_empty()) {
            out.fields.insert("Genre".into(), genres.join("; "));
        }
        if let Some(styles) = hit.style.filter(|s| !s.is_empty()) {
            out.fields.insert("STYLE".into(), styles.join("; "));
        }
        if let Some(lbl) = hit.label.and_then(|v| v.into_iter().next()) {
            out.fields.insert("Label".into(), clean_discogs_name(&lbl));
        }
        if let Some(cat) = hit.catno.filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("none")) {
            out.fields.insert("CatalogNumber".into(), cat);
        }
        if let Some(bc) = hit.barcode.and_then(|v| v.into_iter().next()).filter(|s| !s.trim().is_empty()) {
            out.fields.insert("Barcode".into(), bc);
        }
        if let Some(fmt) = hit.format.and_then(|v| v.into_iter().next()).filter(|s| !s.trim().is_empty()) {
            out.fields.insert("OriginalMediaType".into(), fmt);
        }
        if let Some(ref title_str) = hit.title {
            if let Some((_, alb_part)) = title_str.split_once(" - ") {
                out.fields.insert("album".into(), alb_part.trim().to_string());
            }
        }
    }

    out
}

fn merge_provider_results(
    mb: Option<super::musicbrainz::MbRichEnrichment>,
    deezer: ProviderPartial,
    itunes: ProviderPartial,
    discogs: ProviderPartial,
) -> MultiProviderEnrichment {
    let mut fields: HashMap<String, EnrichedField> = HashMap::new();
    let mut providers_matched: Vec<String> = Vec::new();
    let mut cover_url: Option<String> = None;

    // 1. MusicBrainz (highest canonical authority for IDs, core tags, label, catalog #, ISRC)
    if let Some(m) = mb.filter(|m| m.found) {
        providers_matched.push("MusicBrainz".to_string());
        set_field(&mut fields, "title", m.title, "MusicBrainz");
        set_field(&mut fields, "artist", m.artist, "MusicBrainz");
        set_field(&mut fields, "album", m.album, "MusicBrainz");
        set_field(&mut fields, "AlbumArtist", m.album_artist, "MusicBrainz");
        set_field(&mut fields, "Year", m.year, "MusicBrainz");
        set_field(&mut fields, "ReleaseDate", m.release_date, "MusicBrainz");
        set_field(&mut fields, "Genre", m.genre, "MusicBrainz");
        set_field(&mut fields, "Label", m.label, "MusicBrainz");
        set_field(&mut fields, "CatalogNumber", m.catalog_number, "MusicBrainz");
        set_field(&mut fields, "ReleaseCountry", m.country, "MusicBrainz");
        set_field(&mut fields, "track_number", m.track_number.map(|n| n.to_string()), "MusicBrainz");
        set_field(&mut fields, "TrackTotal", m.track_total.map(|n| n.to_string()), "MusicBrainz");
        set_field(&mut fields, "disc_number", m.disc_number.map(|n| n.to_string()), "MusicBrainz");
        set_field(&mut fields, "Isrc", m.isrc, "MusicBrainz");
        set_field(&mut fields, "MusicBrainzRecordingId", m.mb_recording_id, "MusicBrainz");
        set_field(&mut fields, "MusicBrainzReleaseId", m.mb_release_id, "MusicBrainz");
        set_field(&mut fields, "MusicBrainzArtistId", m.mb_artist_id, "MusicBrainz");
    }

    // 2. Deezer (excels at BPM, ISRC, Release Date, Explicit, Cover Art)
    if deezer.matched {
        providers_matched.push(deezer.provider.to_string());
        if cover_url.is_none() {
            cover_url = deezer.cover_url;
        }
        for (k, v) in deezer.fields {
            if k == "Bpm" {
                set_field(&mut fields, &k, Some(v), deezer.provider);
            } else {
                insert_if_missing(&mut fields, &k, Some(v), deezer.provider);
            }
        }
    }

    // 3. iTunes (fast fallback for Genre, Year, Track/Disc totals, Country, Explicit, Hi-res Art)
    if itunes.matched {
        providers_matched.push(itunes.provider.to_string());
        if cover_url.is_none() {
            cover_url = itunes.cover_url;
        }
        for (k, v) in itunes.fields {
            insert_if_missing(&mut fields, &k, Some(v), itunes.provider);
        }
    }

    // 4. Discogs (unmatched for STYLE subgenres, Barcode, Media Type, Credits, Community Rating)
    if discogs.matched {
        providers_matched.push(discogs.provider.to_string());
        if cover_url.is_none() {
            cover_url = discogs.cover_url;
        }
        for (k, v) in discogs.fields {
            let source_label = if k == "Rating" {
                "Discogs (Community)"
            } else {
                discogs.provider
            };
            insert_if_missing(&mut fields, &k, Some(v), source_label);
        }
    }

    MultiProviderEnrichment {
        found: !fields.is_empty(),
        providers_matched,
        fields,
        cover_url,
    }
}

/// Non-destructive multi-provider metadata lookup across MusicBrainz, Deezer, iTunes, and Discogs.
/// All four providers work out of the box with no API keys required.
/// Pass `enabled_providers` (e.g. `["musicbrainz", "deezer"]`) to restrict network requests
/// strictly to the user-enabled providers.
#[tauri::command]
pub async fn lookup_track_metadata_all(
    artist: String,
    title: String,
    album: Option<String>,
    enabled_providers: Option<Vec<String>>,
) -> Result<MultiProviderEnrichment, String> {
    let artist_trim = artist.trim().to_string();
    let title_trim = title.trim().to_string();
    if artist_trim.is_empty() || title_trim.is_empty() {
        return Err("Artist and title are required for metadata lookup".to_string());
    }

    let (want_mb, want_deezer, want_itunes, want_discogs) =
        resolve_enabled_providers(enabled_providers.as_deref());

    if !want_mb && !want_deezer && !want_itunes && !want_discogs {
        return Ok(MultiProviderEnrichment::default());
    }

    let (mb_res, deezer, itunes, discogs) = tokio::join!(
        async {
            if want_mb {
                super::musicbrainz::lookup_track_metadata_mb(
                    artist_trim.clone(),
                    title_trim.clone(),
                    album.clone(),
                )
                .await
                .ok()
            } else {
                None
            }
        },
        async {
            if want_deezer {
                fetch_deezer(&artist_trim, &title_trim).await
            } else {
                ProviderPartial {
                    provider: "Deezer",
                    ..Default::default()
                }
            }
        },
        async {
            if want_itunes {
                fetch_itunes(&artist_trim, &title_trim).await
            } else {
                ProviderPartial {
                    provider: "iTunes",
                    ..Default::default()
                }
            }
        },
        async {
            if want_discogs {
                fetch_discogs(&artist_trim, &title_trim, album.as_deref()).await
            } else {
                ProviderPartial {
                    provider: "Discogs",
                    ..Default::default()
                }
            }
        },
    );

    Ok(merge_provider_results(mb_res, deezer, itunes, discogs))
}

/// Merge an already-resolved MusicBrainz recording (e.g. from AcoustID fingerprinting)
/// with secondary public providers (Deezer, iTunes, Discogs) when artist & title are known.
pub(crate) async fn enrich_with_mb_result(
    mb_res: Option<super::musicbrainz::MbRichEnrichment>,
    artist: &str,
    title: &str,
    album: Option<&str>,
    enabled_providers: Option<&[String]>,
) -> MultiProviderEnrichment {
    let (_want_mb, want_deezer, want_itunes, want_discogs) =
        resolve_enabled_providers(enabled_providers);

    let artist_trim = artist.trim();
    let title_trim = title.trim();
    let can_query_secondary = !artist_trim.is_empty() && !title_trim.is_empty();

    let (deezer, itunes, discogs) = tokio::join!(
        async {
            if want_deezer && can_query_secondary {
                fetch_deezer(artist_trim, title_trim).await
            } else {
                ProviderPartial {
                    provider: "Deezer",
                    ..Default::default()
                }
            }
        },
        async {
            if want_itunes && can_query_secondary {
                fetch_itunes(artist_trim, title_trim).await
            } else {
                ProviderPartial {
                    provider: "iTunes",
                    ..Default::default()
                }
            }
        },
        async {
            if want_discogs && can_query_secondary {
                fetch_discogs(artist_trim, title_trim, album).await
            } else {
                ProviderPartial {
                    provider: "Discogs",
                    ..Default::default()
                }
            }
        },
    );

    merge_provider_results(mb_res, deezer, itunes, discogs)
}

fn resolve_enabled_providers(enabled: Option<&[String]>) -> (bool, bool, bool, bool) {
    let Some(list) = enabled else {
        return (true, true, true, true);
    };
    let mut mb = false;
    let mut deezer = false;
    let mut itunes = false;
    let mut discogs = false;
    for raw in list {
        match raw.trim().to_lowercase().as_str() {
            "musicbrainz" => mb = true,
            "deezer" => deezer = true,
            "itunes" => itunes = true,
            "discogs" => discogs = true,
            _ => {}
        }
    }
    (mb, deezer, itunes, discogs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_match_score_prefers_exact_and_strips_remaster_brackets() {
        assert!(match_score("Daft Punk", "Get Lucky", "Daft Punk", "Get Lucky") >= 90);
        assert!(
            match_score(
                "Daft Punk",
                "Get Lucky",
                "Daft Punk",
                "Get Lucky (Radio Edit)"
            ) >= 60
        );
        assert!(match_score("Daft Punk", "Get Lucky", "Completely Different", "Other Song") < 0);
    }

    #[test]
    fn test_clean_discogs_name_strips_numeric_disambiguation() {
        assert_eq!(clean_discogs_name("Daft Punk (2)"), "Daft Punk");
        assert_eq!(clean_discogs_name("Sunn O)))"), "Sunn O)))");
        assert_eq!(clean_discogs_name("Kraftwerk (Live)"), "Kraftwerk (Live)");
    }

    #[test]
    fn test_merge_provider_results_combines_all_four_sources() {
        let mb = Some(super::super::musicbrainz::MbRichEnrichment {
            found: true,
            title: Some("Nightcall".into()),
            artist: Some("Kavinsky".into()),
            label: Some("Record Makers".into()),
            mb_recording_id: Some("mb-rec-1".into()),
            ..Default::default()
        });

        let mut dz_fields = HashMap::new();
        dz_fields.insert("Bpm".into(), "91".into());
        dz_fields.insert("Isrc".into(), "FRZ111000010".into());
        let deezer = ProviderPartial {
            provider: "Deezer",
            matched: true,
            fields: dz_fields,
            cover_url: Some("https://cdn.deezer.com/cover.jpg".into()),
        };

        let mut it_fields = HashMap::new();
        it_fields.insert("Genre".into(), "Electronic".into());
        it_fields.insert("TrackTotal".into(), "13".into());
        let itunes = ProviderPartial {
            provider: "iTunes",
            matched: true,
            fields: it_fields,
            cover_url: None,
        };

        let mut dg_fields = HashMap::new();
        dg_fields.insert("STYLE".into(), "Synth-pop; Electro".into());
        dg_fields.insert("Barcode".into(), "602537269259".into());
        dg_fields.insert("Producer".into(), "Guy-Manuel de Homem-Christo".into());
        dg_fields.insert("Rating".into(), "5".into());
        let discogs = ProviderPartial {
            provider: "Discogs",
            matched: true,
            fields: dg_fields,
            cover_url: None,
        };

        let merged = merge_provider_results(mb, deezer, itunes, discogs);
        assert!(merged.found);
        assert_eq!(
            merged.providers_matched,
            vec!["MusicBrainz", "Deezer", "iTunes", "Discogs"]
        );
        assert_eq!(merged.fields["Label"].source, "MusicBrainz");
        assert_eq!(merged.fields["Bpm"].value, "91");
        assert_eq!(merged.fields["Bpm"].source, "Deezer");
        assert_eq!(merged.fields["Genre"].source, "iTunes");
        assert_eq!(merged.fields["STYLE"].value, "Synth-pop; Electro");
        assert_eq!(merged.fields["STYLE"].source, "Discogs");
        assert_eq!(merged.fields["Producer"].source, "Discogs");
        assert_eq!(merged.fields["Rating"].source, "Discogs (Community)");
    }

    #[test]
    fn test_resolve_enabled_providers_filtering() {
        assert_eq!(resolve_enabled_providers(None), (true, true, true, true));
        assert_eq!(resolve_enabled_providers(Some(&[])), (false, false, false, false));
        let subset = vec!["MusicBrainz".to_string(), "deezer".to_string()];
        assert_eq!(resolve_enabled_providers(Some(&subset)), (true, true, false, false));
    }
}
