//! TMDB — server-side metadata enrichment and caching for videos and playlists.

use std::sync::OnceLock;
use std::time::Duration;

use redis::AsyncCommands;
use reqwest::Client;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use tracing::{info, warn};
use urlencoding::encode;
use uuid::Uuid;

use crate::courier::{TOPIC_VIDEO_LIFECYCLE, VideoLifecycleEvent};
use crate::heart::AppState;
use crate::lantern::VideoDocument;
use crate::pantry::Config;
use crate::vault::invalidate_feed_cache;

const TMDB_API_BASE: &str = "https://api.themoviedb.org/3";
const TMDB_IMG_POSTER: &str = "https://image.tmdb.org/t/p/w500";
const TMDB_IMG_BACKDROP: &str = "https://image.tmdb.org/t/p/w1280";
const TMDB_IMG_STILL: &str = "https://image.tmdb.org/t/p/w780";
const TMDB_IMG_PROFILE: &str = "https://image.tmdb.org/t/p/w185";
const SEARCH_CACHE_TTL_SECS: u64 = 24 * 3600;
const METADATA_STALE_DAYS: i64 = 30;
const MAX_CAST_ITEMS: usize = 8;

static TMDB_CLIENT: OnceLock<Client> = OnceLock::new();

fn http_client() -> &'static Client {
    TMDB_CLIENT.get_or_init(|| {
        Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .expect("failed to build TMDB HTTP client")
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTitle {
    pub query: String,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub media_hint: Option<&'static str>, // Some("tv") | Some("movie") | None
}

#[derive(Debug, Clone)]
struct MatchCandidate {
    tmdb_id: i32,
    media_type: String,
    title: String,
    year: Option<i32>,
    popularity: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillBucket {
    pub processed: usize,
    pub matched: usize,
    pub not_found: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillSummary {
    pub configured: bool,
    pub rate_limited: bool,
    pub videos: BackfillBucket,
    pub playlists: BackfillBucket,
}

pub fn image_url(base: &str, path: Option<&str>) -> Option<String> {
    let p = path?.trim();
    if p.is_empty() {
        return None;
    }
    if p.starts_with('/') {
        Some(format!("{base}{p}"))
    } else {
        Some(format!("{base}/{p}"))
    }
}

/// Formats TMDB metadata columns joined from `tmdb_metadata` into API JSON.
#[allow(clippy::too_many_arguments)]
pub fn tmdb_json(
    tmdb_id: Option<i32>,
    media_type: Option<&str>,
    title: Option<&str>,
    original_title: Option<&str>,
    overview: Option<&str>,
    poster_path: Option<&str>,
    backdrop_path: Option<&str>,
    release_date: Option<&str>,
    vote_average: Option<f64>,
    vote_count: Option<i32>,
    runtime: Option<i32>,
    genres: Option<&[String]>,
    cast_json: Option<&Value>,
    season: Option<i32>,
    episode: Option<i32>,
    episode_title: Option<&str>,
) -> Value {
    let (Some(id), Some(mtype), Some(name)) = (tmdb_id, media_type, title) else {
        return Value::Null;
    };
    let year = release_date
        .and_then(|d| d.get(0..4))
        .and_then(|y| y.parse::<i32>().ok());
    json!({
        "id": id,
        "mediaType": mtype,
        "title": name,
        "originalTitle": original_title.unwrap_or_default(),
        "overview": overview.unwrap_or_default(),
        "posterUrl": image_url(TMDB_IMG_POSTER, poster_path),
        "backdropUrl": image_url(TMDB_IMG_BACKDROP, backdrop_path),
        "releaseDate": release_date.unwrap_or_default(),
        "year": year,
        "voteAverage": vote_average,
        "voteCount": vote_count,
        "runtime": runtime,
        "genres": genres.unwrap_or(&[]),
        "cast": cast_json.cloned().unwrap_or_else(|| json!([])),
        "season": season,
        "episode": episode,
        "episodeTitle": episode_title.filter(|s| !s.is_empty()),
        "url": format!("https://www.themoviedb.org/{mtype}/{id}"),
    })
}

fn is_noise_token(lower: &str) -> bool {
    matches!(
        lower,
        "1080p"
            | "720p"
            | "480p"
            | "360p"
            | "2160p"
            | "4k"
            | "uhd"
            | "hd"
            | "fhd"
            | "hdr"
            | "hdr10"
            | "dv"
            | "web"
            | "webdl"
            | "web-dl"
            | "webrip"
            | "hdrip"
            | "bdrip"
            | "brrip"
            | "bluray"
            | "blu-ray"
            | "remux"
            | "hdtv"
            | "dvdrip"
            | "cam"
            | "ts"
            | "tc"
            | "x264"
            | "x265"
            | "h264"
            | "h265"
            | "hevc"
            | "avc"
            | "av1"
            | "10bit"
            | "8bit"
            | "aac"
            | "ac3"
            | "eac3"
            | "ddp5"
            | "dd5"
            | "dts"
            | "atmos"
            | "flac"
            | "mp3"
            | "dual"
            | "audio"
            | "multi"
            | "hindi"
            | "english"
            | "eng"
            | "sub"
            | "subs"
            | "esub"
            | "esubs"
            | "proper"
            | "repack"
            | "extended"
            | "unrated"
            | "directors"
            | "complete"
            | "season"
            | "full"
            | "movie"
            | "series"
            | "mp4"
            | "mkv"
            | "avi"
            | "webm"
            | "mov"
    )
}

fn parse_season_episode(token: &str) -> Option<(i32, Option<i32>)> {
    let lower = token.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    // S01E02 / S1E2 / S01
    if bytes.first() == Some(&b's') {
        let rest = &lower[1..];
        let s_end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        if (1..=2).contains(&s_end) {
            let s: i32 = rest[..s_end].parse().ok()?;
            let after_s = &rest[s_end..];
            if after_s.is_empty() {
                return Some((s, None));
            }
            if let Some(ep_rest) = after_s.strip_prefix('e') {
                let e_end = ep_rest
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(ep_rest.len());
                if (1..=3).contains(&e_end) {
                    let e: i32 = ep_rest[..e_end].parse().ok()?;
                    return Some((s, Some(e)));
                }
            }
        }
    }
    // 1x02
    if let Some(idx) = lower.find('x') {
        let (a, b) = (&lower[..idx], &lower[idx + 1..]);
        if !a.is_empty()
            && !b.is_empty()
            && a.len() <= 2
            && b.len() <= 3
            && a.chars().all(|c| c.is_ascii_digit())
            && b.chars().all(|c| c.is_ascii_digit())
        {
            return Some((a.parse().ok()?, Some(b.parse().ok()?)));
        }
    }
    None
}

fn parse_year(token: &str) -> Option<i32> {
    if token.len() == 4 && token.chars().all(|c| c.is_ascii_digit()) {
        let y: i32 = token.parse().ok()?;
        if (1900..=2035).contains(&y) {
            return Some(y);
        }
    }
    None
}

/// Cleans upload/scraper titles into a TMDB query plus optional year and season/episode.
pub fn parse_release_title(raw: &str) -> ParsedTitle {
    let mut s = raw.trim().to_string();

    // Strip leading "Download " / "Download:" / "Watch "
    for prefix in ["download:", "download -", "download ", "watch:", "watch "] {
        if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
            s = s[prefix.len()..].trim().to_string();
            break;
        }
    }

    // Strip common trailing file extension
    for ext in [".mp4", ".mkv", ".avi", ".webm", ".mov", ".m4v"] {
        if s.len() > ext.len() && s[s.len() - ext.len()..].eq_ignore_ascii_case(ext) {
            s.truncate(s.len() - ext.len());
            break;
        }
    }

    // Normalize separators to spaces while preserving colons and apostrophes
    let normalized: String = s
        .chars()
        .map(|c| match c {
            '.' | '_' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '/' => ' ',
            _ => c,
        })
        .collect();

    let tokens: Vec<&str> = normalized
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| matches!(c, '-' | ',' | ';')))
        .filter(|t| !t.is_empty())
        .collect();

    let mut query_parts: Vec<String> = Vec::new();
    let mut year: Option<i32> = None;
    let mut season: Option<i32> = None;
    let mut episode: Option<i32> = None;
    let mut explicit_hint: Option<&'static str> = None;

    for (idx, tok) in tokens.iter().enumerate() {
        let lower = tok.to_ascii_lowercase();

        if let Some((se, ep)) = parse_season_episode(tok) {
            season = Some(se);
            episode = ep;
            explicit_hint = Some("tv");
            break;
        }

        if !query_parts.is_empty() && matches!(lower.as_str(), "series" | "show" | "tv" | "miniseries" | "anime") {
            explicit_hint = Some("tv");
            break;
        }

        if !query_parts.is_empty() && lower == "season" {
            explicit_hint = Some("tv");
            if let Some(next) = tokens.get(idx + 1)
                && let Ok(se) = next.parse::<i32>()
                && (1..=99).contains(&se)
            {
                season = Some(se);
            }
            break;
        }

        if !query_parts.is_empty() && matches!(lower.as_str(), "movie" | "film") {
            explicit_hint = Some("movie");
            break;
        }

        if let Some(y) = parse_year(tok) {
            // Keep leading numeric movie titles like "1917" or "2012" if nothing precedes them.
            if !query_parts.is_empty() {
                year = Some(y);
                // Scan remaining tokens for explicit TV/movie hints (e.g. "Harry Potter (2026) TV Series").
                for rest in &tokens[idx + 1..] {
                    let rl = rest.to_ascii_lowercase();
                    if matches!(rl.as_str(), "series" | "show" | "tv" | "miniseries" | "anime" | "season")
                        || parse_season_episode(rest).is_some()
                    {
                        explicit_hint = Some("tv");
                        if rl == "season"
                            && let Some(n) = tokens.get(idx + 2)
                            && let Ok(se) = n.parse::<i32>()
                        {
                            season = Some(se);
                        }
                        break;
                    }
                    if matches!(rl.as_str(), "movie" | "film") {
                        explicit_hint = Some("movie");
                        break;
                    }
                }
                break;
            }
        }

        if !query_parts.is_empty() && is_noise_token(&lower) {
            break;
        }

        // Handle "WEB-DL" / "Blu-Ray" when split/unsplit
        if !query_parts.is_empty() && (lower == "web-dl" || lower == "blu-ray" || lower == "ddp5.1")
        {
            break;
        }

        query_parts.push((*tok).to_string());
    }

    let query = query_parts.join(" ").trim().to_string();
    let media_hint = if season.is_some() {
        Some("tv")
    } else {
        explicit_hint
    };

    ParsedTitle {
        query,
        year,
        season,
        episode,
        media_hint,
    }
}

fn normalize_cmp(s: &str) -> String {
    s.to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

async fn tmdb_get(cfg: &Config, path: &str, params: &[(&str, String)]) -> Result<Value, String> {
    let token = cfg.tmdb_read_token.trim();
    let api_key = cfg.tmdb_api_key.trim();
    if token.is_empty() && api_key.is_empty() {
        return Err("TMDB is not configured".to_string());
    }

    let mut qs: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
        .collect();
    if token.is_empty() {
        qs.push(format!("api_key={}", encode(api_key)));
    }
    let url = if qs.is_empty() {
        format!("{TMDB_API_BASE}{path}")
    } else {
        format!("{TMDB_API_BASE}{path}?{}", qs.join("&"))
    };

    let mut req = http_client().get(&url).header("Accept", "application/json");
    if !token.is_empty() {
        req = req.bearer_auth(token);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("TMDB request failed: {e}"))?;

    if resp.status().as_u16() == 429 {
        return Err("rate_limited".to_string());
    }
    if !resp.status().is_success() {
        return Err(format!("TMDB HTTP {}", resp.status().as_u16()));
    }
    resp.json::<Value>()
        .await
        .map_err(|e| format!("TMDB JSON decode failed: {e}"))
}

async fn search_candidates(
    state: &AppState,
    parsed: &ParsedTitle,
) -> Result<Vec<MatchCandidate>, String> {
    if parsed.query.is_empty() {
        return Ok(vec![]);
    }

    let endpoint = match parsed.media_hint {
        Some("tv") => "/search/tv",
        Some("movie") => "/search/movie",
        _ => "/search/multi",
    };

    let cache_key = format!(
        "tmdb:search:{endpoint}:{}:{}",
        normalize_cmp(&parsed.query),
        parsed.year.map(|y| y.to_string()).unwrap_or_default()
    );
    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        if let Ok(cached) = conn.get::<_, String>(&cache_key).await
            && let Ok(val) = serde_json::from_str::<Value>(&cached)
        {
            return Ok(extract_candidates(&val, parsed.media_hint));
        }
    }

    let mut params = vec![
        ("query", parsed.query.clone()),
        ("include_adult", "false".to_string()),
        ("language", "en-US".to_string()),
    ];
    if let Some(y) = parsed.year {
        match parsed.media_hint {
            Some("movie") => params.push(("year", y.to_string())),
            Some("tv") => params.push(("first_air_date_year", y.to_string())),
            _ => {}
        }
    }

    let val = tmdb_get(&state.config, endpoint, &params).await?;

    if let Some(cache) = &state.cache
        && let Ok(serialized) = serde_json::to_string(&val)
    {
        let mut conn = cache.clone();
        let _: Result<(), _> = conn
            .set_ex(&cache_key, serialized, SEARCH_CACHE_TTL_SECS)
            .await;
    }

    let mut candidates = extract_candidates(&val, parsed.media_hint);
    let target = normalize_cmp(&parsed.query);
    let has_exact_match = candidates.iter().any(|c| {
        normalize_cmp(&c.title) == target
            && (parsed.year.is_none() || c.year == parsed.year)
    });

    // For ambiguous/year-only queries (e.g. "Harry Potter" or "Harry Potter (2026)"),
    // also query /search/tv so large movie franchises don't crowd out TV series.
    if parsed.media_hint.is_none() && (!has_exact_match || parsed.year.is_some()) {
        let mut tv_params = vec![
            ("query", parsed.query.clone()),
            ("include_adult", "false".to_string()),
            ("language", "en-US".to_string()),
        ];
        if let Some(y) = parsed.year {
            tv_params.push(("first_air_date_year", y.to_string()));
        }
        if let Ok(tv_val) = tmdb_get(&state.config, "/search/tv", &tv_params).await {
            for c in extract_candidates(&tv_val, Some("tv")) {
                if !candidates
                    .iter()
                    .any(|e| e.tmdb_id == c.tmdb_id && e.media_type == c.media_type)
                {
                    candidates.push(c);
                }
            }
        }
    }

    // If a TV hint with a year returned nothing, retry /search/tv without the year
    // (upcoming series sometimes have blank/shifted air dates on TMDB).
    if candidates.is_empty() && parsed.media_hint == Some("tv") && parsed.year.is_some() {
        if let Ok(tv_val) = tmdb_get(
            &state.config,
            "/search/tv",
            &[
                ("query", parsed.query.clone()),
                ("include_adult", "false".to_string()),
                ("language", "en-US".to_string()),
            ],
        )
        .await
        {
            candidates = extract_candidates(&tv_val, Some("tv"));
        }
    }

    // Fallback to multi-search if a specific movie/tv hint returned nothing
    if candidates.is_empty() && parsed.media_hint.is_some() {
        let multi = tmdb_get(
            &state.config,
            "/search/multi",
            &[
                ("query", parsed.query.clone()),
                ("include_adult", "false".to_string()),
                ("language", "en-US".to_string()),
            ],
        )
        .await?;
        candidates = extract_candidates(&multi, None);
    }

    Ok(candidates)
}

fn extract_candidates(val: &Value, forced_media_type: Option<&str>) -> Vec<MatchCandidate> {
    let Some(results) = val["results"].as_array() else {
        return vec![];
    };
    results
        .iter()
        .filter_map(|item| {
            let media_type = forced_media_type
                .map(ToOwned::to_owned)
                .or_else(|| item["media_type"].as_str().map(ToOwned::to_owned))?;
            if media_type != "movie" && media_type != "tv" {
                return None;
            }
            let tmdb_id = item["id"].as_i64()? as i32;
            let title = item["title"]
                .as_str()
                .or_else(|| item["name"].as_str())?
                .to_string();
            let date_str = item["release_date"]
                .as_str()
                .or_else(|| item["first_air_date"].as_str());
            let year = date_str
                .and_then(|d| d.get(0..4))
                .and_then(|y| y.parse::<i32>().ok());
            let popularity = item["popularity"].as_f64().unwrap_or(0.0);
            Some(MatchCandidate {
                tmdb_id,
                media_type,
                title,
                year,
                popularity,
            })
        })
        .collect()
}

fn pick_best_candidate<'a>(
    candidates: &'a [MatchCandidate],
    parsed: &ParsedTitle,
) -> Option<&'a MatchCandidate> {
    let target = normalize_cmp(&parsed.query);
    if target.is_empty() || candidates.is_empty() {
        return None;
    }

    let score = |c: &MatchCandidate| -> i64 {
        let mut s: i64 = 0;
        let cname = normalize_cmp(&c.title);
        let is_exact = cname == target;
        if is_exact {
            s += 100;
        } else if cname.starts_with(&target) || target.starts_with(&cname) {
            s += 50;
        } else if cname.contains(&target) {
            s += 25;
        } else {
            return -1000;
        }
        if let Some(y) = parsed.year {
            match c.year {
                Some(cy) if cy == y => s += 60,
                Some(cy) if (cy - y).abs() == 1 => s += 20,
                Some(cy) if (cy - y).abs() > 2 && !is_exact => return -1000,
                _ => s -= 20,
            }
        }
        if let Some(hint) = parsed.media_hint
            && c.media_type == hint
        {
            s += 25;
        }
        s + (c.popularity.min(20.0) as i64)
    };

    candidates
        .iter()
        .filter(|c| score(c) > 0)
        .max_by(|a, b| score(a).cmp(&score(b)))
}

async fn ensure_metadata_cached(
    state: &AppState,
    db: &PgPool,
    tmdb_id: i32,
    media_type: &str,
) -> Result<(), String> {
    let fresh: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM tmdb_metadata
            WHERE tmdb_id = $1 AND media_type = $2
              AND fetched_at > CURRENT_TIMESTAMP - ($3::int * INTERVAL '1 day')
        )",
    )
    .bind(tmdb_id)
    .bind(media_type)
    .bind(METADATA_STALE_DAYS as i32)
    .fetch_one(db)
    .await
    .unwrap_or(false);

    if fresh {
        return Ok(());
    }

    let detail = tmdb_get(
        &state.config,
        &format!("/{media_type}/{tmdb_id}"),
        &[
            ("append_to_response", "credits".to_string()),
            ("language", "en-US".to_string()),
        ],
    )
    .await?;

    let title = detail["title"]
        .as_str()
        .or_else(|| detail["name"].as_str())
        .unwrap_or_default()
        .to_string();
    let original_title = detail["original_title"]
        .as_str()
        .or_else(|| detail["original_name"].as_str())
        .map(ToOwned::to_owned);
    let overview = detail["overview"].as_str().map(ToOwned::to_owned);
    let poster_path = detail["poster_path"].as_str().map(ToOwned::to_owned);
    let backdrop_path = detail["backdrop_path"].as_str().map(ToOwned::to_owned);
    let release_date = detail["release_date"]
        .as_str()
        .or_else(|| detail["first_air_date"].as_str())
        .map(ToOwned::to_owned);
    let vote_average = detail["vote_average"].as_f64();
    let vote_count = detail["vote_count"].as_i64().map(|v| v as i32);
    let runtime = detail["runtime"]
        .as_i64()
        .or_else(|| {
            detail["episode_run_time"]
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(Value::as_i64)
        })
        .map(|v| v as i32);

    let genres: Vec<String> = detail["genres"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|g| g["name"].as_str().map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default();

    let cast_items: Vec<Value> = detail["credits"]["cast"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .take(MAX_CAST_ITEMS)
                .filter_map(|c| {
                    let name = c["name"].as_str()?;
                    Some(json!({
                        "id": c["id"].as_i64(),
                        "name": name,
                        "character": c["character"].as_str().unwrap_or_default(),
                        "profileUrl": image_url(TMDB_IMG_PROFILE, c["profile_path"].as_str()),
                    }))
                })
                .collect()
        })
        .unwrap_or_default();
    let cast_json = serde_json::to_string(&Value::Array(cast_items)).unwrap_or_else(|_| "[]".to_string());

    sqlx::query(
        "INSERT INTO tmdb_metadata (
            tmdb_id, media_type, title, original_title, overview,
            poster_path, backdrop_path, release_date, vote_average, vote_count,
            runtime, genres, cast_json, fetched_at
         ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13::jsonb, CURRENT_TIMESTAMP)
         ON CONFLICT (tmdb_id, media_type) DO UPDATE SET
            title = EXCLUDED.title,
            original_title = EXCLUDED.original_title,
            overview = EXCLUDED.overview,
            poster_path = EXCLUDED.poster_path,
            backdrop_path = EXCLUDED.backdrop_path,
            release_date = EXCLUDED.release_date,
            vote_average = EXCLUDED.vote_average,
            vote_count = EXCLUDED.vote_count,
            runtime = EXCLUDED.runtime,
            genres = EXCLUDED.genres,
            cast_json = EXCLUDED.cast_json,
            fetched_at = CURRENT_TIMESTAMP",
    )
    .bind(tmdb_id)
    .bind(media_type)
    .bind(&title)
    .bind(original_title)
    .bind(overview)
    .bind(poster_path)
    .bind(backdrop_path)
    .bind(release_date)
    .bind(vote_average)
    .bind(vote_count)
    .bind(runtime)
    .bind(&genres)
    .bind(&cast_json)
    .execute(db)
    .await
    .map_err(|e| format!("Failed to cache TMDB metadata: {e}"))?;

    Ok(())
}

#[derive(Debug, Clone, Default)]
struct EpisodeDetails {
    name: Option<String>,
    overview: Option<String>,
    still_path: Option<String>,
}

#[derive(Debug, Clone)]
struct CachedSummary {
    title: String,
    overview: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    release_date: Option<String>,
    genres: Vec<String>,
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

/// Builds the canonical display title for a matched movie, TV show, or episode.
pub fn format_canonical_title(
    media_type: &str,
    base_title: &str,
    release_date: Option<&str>,
    season: Option<i32>,
    episode: Option<i32>,
    episode_title: Option<&str>,
) -> String {
    let base = base_title.trim();
    let full = if media_type == "tv" {
        match (season, episode) {
            (Some(se), Some(ep)) => {
                let code = format!("S{se:02}E{ep:02}");
                if let Some(ep_name) = episode_title.map(str::trim).filter(|s| !s.is_empty()) {
                    format!("{base} {code} - {ep_name}")
                } else {
                    format!("{base} {code}")
                }
            }
            (Some(se), None) => format!("{base} (Season {se})"),
            _ => base.to_string(),
        }
    } else {
        let year = release_date
            .and_then(|d| d.get(0..4))
            .filter(|y| y.chars().all(|c| c.is_ascii_digit()));
        if let Some(y) = year {
            format!("{base} ({y})")
        } else {
            base.to_string()
        }
    };
    truncate_chars(&full, 255)
}

/// Picks the best 16:9 thumbnail URL (episode still -> backdrop -> poster).
pub fn pick_thumbnail_url(
    still_path: Option<&str>,
    backdrop_path: Option<&str>,
    poster_path: Option<&str>,
) -> Option<String> {
    image_url(TMDB_IMG_STILL, still_path)
        .or_else(|| image_url(TMDB_IMG_BACKDROP, backdrop_path))
        .or_else(|| image_url(TMDB_IMG_POSTER, poster_path))
}

async fn fetch_episode_details(
    cfg: &Config,
    tmdb_id: i32,
    season: i32,
    episode: i32,
) -> EpisodeDetails {
    let Ok(detail) = tmdb_get(
        cfg,
        &format!("/tv/{tmdb_id}/season/{season}/episode/{episode}"),
        &[("language", "en-US".to_string())],
    )
    .await
    else {
        return EpisodeDetails::default();
    };
    EpisodeDetails {
        name: detail["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        overview: detail["overview"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        still_path: detail["still_path"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
    }
}

/// Builds lowercase, deduplicated tags from TMDB metadata (max 15).
pub fn build_tmdb_tags(
    media_type: &str,
    release_date: Option<&str>,
    genres: &[String],
    season: Option<i32>,
) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    let mut push_unique = |raw: &str| {
        let clean = raw.trim().trim_start_matches('#').to_lowercase();
        if !clean.is_empty() && tags.len() < 15 && !tags.iter().any(|t| t == &clean) {
            tags.push(clean);
        }
    };

    if media_type == "tv" || media_type == "movie" {
        push_unique(media_type);
    }
    for g in genres {
        push_unique(g);
    }
    if let Some(year) = release_date
        .and_then(|d| d.get(0..4))
        .filter(|y| y.chars().all(|c| c.is_ascii_digit()))
    {
        push_unique(year);
    }
    if media_type == "tv"
        && let Some(se) = season
    {
        push_unique(&format!("season {se}"));
    }

    tags
}

async fn fetch_cached_summary(
    db: &PgPool,
    tmdb_id: i32,
    media_type: &str,
) -> Result<CachedSummary, String> {
    let row: (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<Vec<String>>,
    ) = sqlx::query_as(
        "SELECT title, overview, poster_path, backdrop_path, release_date, genres
         FROM tmdb_metadata WHERE tmdb_id = $1 AND media_type = $2",
    )
    .bind(tmdb_id)
    .bind(media_type)
    .fetch_one(db)
    .await
    .map_err(|e| format!("Failed to read cached TMDB metadata: {e}"))?;
    Ok(CachedSummary {
        title: row.0,
        overview: row.1,
        poster_path: row.2,
        backdrop_path: row.3,
        release_date: row.4,
        genres: row.5.unwrap_or_default(),
    })
}

async fn sync_video_search_index(state: &AppState, db: &PgPool, video_id: Uuid) {
    let vid_str = video_id.to_string();
    if let Some(courier) = &state.courier {
        let ev = VideoLifecycleEvent {
            action: "updated".to_string(),
            video_id: vid_str.clone(),
            timestamp: chrono::Utc::now(),
        };
        let _ = courier.publish(TOPIC_VIDEO_LIFECYCLE, &vid_str, &ev).await;
    } else if let Some(os) = &state.opensearch {
        let row = sqlx::query_as::<
            _,
            (
                Uuid,
                String,
                String,
                Option<String>,
                Option<String>,
                Option<Vec<String>>,
                Option<String>,
                Option<i32>,
                Option<bool>,
                Option<bool>,
                Option<String>,
                Uuid,
                Option<String>,
                Option<chrono::DateTime<chrono::Utc>>,
            ),
        >(
            "SELECT v.id, v.file_id, v.title, v.description, v.category, v.tags, v.thumbnail_url,
                    v.views, v.is_short, v.is_adult, v.visibility::text, v.uploader_id,
                    u.username, v.created_at
             FROM videos v LEFT JOIN users u ON u.id = v.uploader_id
             WHERE v.id = $1",
        )
        .bind(video_id)
        .fetch_optional(db)
        .await;
        if let Ok(Some(r)) = row {
            let _ = os
                .index_video(&VideoDocument {
                    id: r.0.to_string(),
                    file_id: r.1,
                    title: r.2,
                    description: r.3.unwrap_or_default(),
                    category: r.4.unwrap_or_default(),
                    tags: r.5.unwrap_or_default(),
                    thumbnail_url: r.6.unwrap_or_default(),
                    views: r.7.unwrap_or(0),
                    is_short: r.8.unwrap_or(false),
                    is_adult: r.9.unwrap_or(false),
                    visibility: r.10.unwrap_or_else(|| "public".to_string()),
                    uploader_id: r.11.to_string(),
                    uploader_username: r.12.unwrap_or_default(),
                    created_at: r.13,
                })
                .await;
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickerResult {
    pub id: i32,
    pub media_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub overview: String,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedVideoTmdb {
    pub title: String,
    pub description: String,
    pub thumbnail_url: String,
    pub tags: Vec<String>,
}

/// Searches TMDB for manual video matching (movie, tv, or multi). Cached in Valkey for 24h.
pub async fn search_for_picker(
    state: &AppState,
    raw_query: &str,
    media_type: Option<&str>,
) -> Result<Vec<PickerResult>, String> {
    let query = raw_query.trim();
    if query.chars().count() < 2 {
        return Ok(vec![]);
    }
    if !state.config.tmdb_configured() {
        return Err("TMDB is not configured on the server".to_string());
    }

    let endpoint = match media_type {
        Some("movie") => "/search/movie",
        Some("tv") => "/search/tv",
        _ => "/search/multi",
    };
    let forced = match media_type {
        Some("movie") => Some("movie"),
        Some("tv") => Some("tv"),
        _ => None,
    };

    let cache_key = format!("tmdb:picker:{endpoint}:{}", normalize_cmp(query));
    let raw_val = if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        if let Ok(cached) = conn.get::<_, String>(&cache_key).await
            && let Ok(val) = serde_json::from_str::<Value>(&cached)
        {
            val
        } else {
            let val = tmdb_get(
                &state.config,
                endpoint,
                &[
                    ("query", query.to_string()),
                    ("include_adult", "false".to_string()),
                    ("language", "en-US".to_string()),
                ],
            )
            .await?;
            if let Ok(serialized) = serde_json::to_string(&val) {
                let _: Result<(), _> = conn
                    .set_ex(&cache_key, serialized, SEARCH_CACHE_TTL_SECS)
                    .await;
            }
            val
        }
    } else {
        tmdb_get(
            &state.config,
            endpoint,
            &[
                ("query", query.to_string()),
                ("include_adult", "false".to_string()),
                ("language", "en-US".to_string()),
            ],
        )
        .await?
    };

    let Some(items) = raw_val["results"].as_array() else {
        return Ok(vec![]);
    };

    Ok(items
        .iter()
        .filter_map(|item| {
            let mt = forced
                .map(ToOwned::to_owned)
                .or_else(|| item["media_type"].as_str().map(ToOwned::to_owned))?;
            if mt != "movie" && mt != "tv" {
                return None;
            }
            let id = item["id"].as_i64()? as i32;
            let title = item["title"]
                .as_str()
                .or_else(|| item["name"].as_str())?
                .to_string();
            let date_str = item["release_date"]
                .as_str()
                .or_else(|| item["first_air_date"].as_str());
            let year = date_str
                .and_then(|d| d.get(0..4))
                .and_then(|y| y.parse::<i32>().ok());
            Some(PickerResult {
                id,
                media_type: mt,
                title,
                year,
                overview: item["overview"].as_str().unwrap_or_default().to_string(),
                poster_url: image_url(TMDB_IMG_POSTER, item["poster_path"].as_str()),
                backdrop_url: image_url(TMDB_IMG_BACKDROP, item["backdrop_path"].as_str()),
            })
        })
        .take(12)
        .collect())
}

async fn apply_video_tmdb_match(
    state: &AppState,
    db: &PgPool,
    video_id: Uuid,
    tmdb_id: i32,
    media_type: &str,
    season: Option<i32>,
    episode: Option<i32>,
    force_overwrite_desc: bool,
) -> Result<AppliedVideoTmdb, String> {
    ensure_metadata_cached(state, db, tmdb_id, media_type).await?;
    let summary = fetch_cached_summary(db, tmdb_id, media_type).await?;

    let ep_details = if media_type == "tv"
        && let (Some(se), Some(ep)) = (season, episode)
    {
        fetch_episode_details(&state.config, tmdb_id, se, ep).await
    } else {
        EpisodeDetails::default()
    };

    let canonical_title = format_canonical_title(
        media_type,
        &summary.title,
        summary.release_date.as_deref(),
        season,
        episode,
        ep_details.name.as_deref(),
    );
    let canonical_desc = ep_details
        .overview
        .as_deref()
        .or(summary.overview.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let canonical_thumb = pick_thumbnail_url(
        ep_details.still_path.as_deref(),
        summary.backdrop_path.as_deref(),
        summary.poster_path.as_deref(),
    );
    let canonical_tags = build_tmdb_tags(
        media_type,
        summary.release_date.as_deref(),
        &summary.genres,
        season,
    );

    let updated: (String, Option<String>, Option<String>, Option<Vec<String>>) = sqlx::query_as(
        "UPDATE videos SET
            title = $7,
            description = CASE
                WHEN $10 OR NULLIF(TRIM(COALESCE(description, '')), '') IS NULL
                    THEN COALESCE($8, description)
                ELSE description
            END,
            thumbnail_url = CASE
                WHEN NULLIF(TRIM(COALESCE(thumbnail_url, '')), '') IS NULL
                  OR thumbnail_url LIKE 'https://image.tmdb.org/%'
                    THEN COALESCE($9, thumbnail_url)
                ELSE thumbnail_url
            END,
            tags = (
                SELECT COALESCE(ARRAY_AGG(t), ARRAY[]::text[])
                FROM (
                    SELECT DISTINCT LOWER(TRIM(x)) AS t
                    FROM unnest(COALESCE(videos.tags, ARRAY[]::text[]) || $11::text[]) AS x
                    WHERE TRIM(x) <> ''
                    LIMIT 15
                ) merged
            ),
            tmdb_id = $2,
            tmdb_media_type = $3,
            tmdb_season = $4,
            tmdb_episode = $5,
            tmdb_episode_title = $6,
            tmdb_status = 'matched',
            tmdb_checked_at = CURRENT_TIMESTAMP,
            updated_at = CURRENT_TIMESTAMP
         WHERE id = $1
         RETURNING title, description, thumbnail_url, tags",
    )
    .bind(video_id)
    .bind(tmdb_id)
    .bind(media_type)
    .bind(season)
    .bind(episode)
    .bind(ep_details.name)
    .bind(&canonical_title)
    .bind(canonical_desc)
    .bind(canonical_thumb)
    .bind(force_overwrite_desc)
    .bind(&canonical_tags)
    .fetch_one(db)
    .await
    .map_err(|e| format!("Failed to update video TMDB fields: {e}"))?;

    invalidate_feed_cache(&state.cache).await;
    sync_video_search_index(state, db, video_id).await;

    Ok(AppliedVideoTmdb {
        title: updated.0,
        description: updated.1.unwrap_or_default(),
        thumbnail_url: updated.2.unwrap_or_default(),
        tags: updated.3.unwrap_or_default(),
    })
}

/// Manually links a specific TMDB movie or TV show/episode to a non-adult video.
pub async fn apply_manual_match(
    state: &AppState,
    video_id: Uuid,
    tmdb_id: i32,
    media_type: &str,
    season: Option<i32>,
    episode: Option<i32>,
    overwrite_description: bool,
) -> Result<AppliedVideoTmdb, String> {
    if !state.config.tmdb_configured() {
        return Err("TMDB is not configured on the server".to_string());
    }
    if media_type != "movie" && media_type != "tv" {
        return Err("mediaType must be 'movie' or 'tv'".to_string());
    }
    if tmdb_id <= 0 {
        return Err("Invalid TMDB ID".to_string());
    }
    let Some(db) = &state.db else {
        return Err("Database unavailable".to_string());
    };

    let is_adult: Option<bool> = sqlx::query_scalar("SELECT is_adult FROM videos WHERE id = $1")
        .bind(video_id)
        .fetch_optional(db)
        .await
        .map_err(|e| e.to_string())?
        .flatten();
    if is_adult == Some(true) {
        return Err("TMDB matching is disabled for adult videos".to_string());
    }

    let (clean_se, clean_ep) = if media_type == "tv" {
        (
            season.filter(|&s| (1..=99).contains(&s)),
            episode.filter(|&e| (1..=999).contains(&e)),
        )
    } else {
        (None, None)
    };

    apply_video_tmdb_match(
        state,
        db,
        video_id,
        tmdb_id,
        media_type,
        clean_se,
        clean_ep,
        overwrite_description,
    )
    .await
}

/// Enriches a single non-adult video with canonical TMDB title, description, thumbnail, and metadata.
/// Returns `Ok(true)` if matched.
pub async fn enrich_video(
    state: &AppState,
    video_id: Uuid,
    title: &str,
    force_overwrite_desc: bool,
) -> Result<bool, String> {
    if !state.config.tmdb_configured() {
        return Ok(false);
    }
    let Some(db) = &state.db else {
        return Err("Database unavailable".to_string());
    };

    let is_adult: Option<bool> = sqlx::query_scalar("SELECT is_adult FROM videos WHERE id = $1")
        .bind(video_id)
        .fetch_optional(db)
        .await
        .map_err(|e| e.to_string())?
        .flatten();
    if is_adult == Some(true) {
        let _ = sqlx::query(
            "UPDATE videos SET
                tmdb_id = NULL,
                tmdb_media_type = NULL,
                tmdb_season = NULL,
                tmdb_episode = NULL,
                tmdb_episode_title = NULL,
                tmdb_status = 'skipped',
                tmdb_checked_at = CURRENT_TIMESTAMP
             WHERE id = $1",
        )
        .bind(video_id)
        .execute(db)
        .await;
        return Ok(false);
    }

    let parsed = parse_release_title(title);
    if parsed.query.is_empty() {
        let _ = sqlx::query(
            "UPDATE videos SET tmdb_status = 'not_found', tmdb_checked_at = CURRENT_TIMESTAMP WHERE id = $1",
        )
        .bind(video_id)
        .execute(db)
        .await;
        return Ok(false);
    }

    let candidates = search_candidates(state, &parsed).await?;
    let Some(best) = pick_best_candidate(&candidates, &parsed) else {
        let _ = sqlx::query(
            "UPDATE videos SET tmdb_status = 'not_found', tmdb_checked_at = CURRENT_TIMESTAMP WHERE id = $1",
        )
        .bind(video_id)
        .execute(db)
        .await;
        return Ok(false);
    };

    apply_video_tmdb_match(
        state,
        db,
        video_id,
        best.tmdb_id,
        &best.media_type,
        parsed.season,
        parsed.episode,
        force_overwrite_desc,
    )
    .await?;

    Ok(true)
}

/// Enriches a single non-adult playlist with canonical TMDB title, overview, and metadata.
/// Returns `Ok(true)` if matched.
pub async fn enrich_playlist(
    state: &AppState,
    playlist_id: Uuid,
    title: &str,
    force_overwrite_desc: bool,
) -> Result<bool, String> {
    if !state.config.tmdb_configured() {
        return Ok(false);
    }
    let Some(db) = &state.db else {
        return Err("Database unavailable".to_string());
    };

    let has_adult: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM playlist_videos pv
            JOIN videos v ON v.id = pv.video_id
            WHERE pv.playlist_id = $1 AND COALESCE(v.is_adult, false) = true
        )",
    )
    .bind(playlist_id)
    .fetch_one(db)
    .await
    .map_err(|e| e.to_string())?;
    if has_adult {
        let _ = sqlx::query(
            "UPDATE playlists SET
                tmdb_id = NULL,
                tmdb_media_type = NULL,
                tmdb_status = 'skipped',
                tmdb_checked_at = CURRENT_TIMESTAMP
             WHERE id = $1",
        )
        .bind(playlist_id)
        .execute(db)
        .await;
        return Ok(false);
    }

    let mut parsed = parse_release_title(title);
    if parsed.query.is_empty() {
        let _ = sqlx::query(
            "UPDATE playlists SET tmdb_status = 'not_found', tmdb_checked_at = CURRENT_TIMESTAMP WHERE id = $1",
        )
        .bind(playlist_id)
        .execute(db)
        .await;
        return Ok(false);
    }

    // If the playlist already contains TV episode videos, prefer matching a TV series.
    if parsed.media_hint.is_none() {
        let has_tv: bool = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM playlist_videos pv
                JOIN videos v ON v.id = pv.video_id
                WHERE pv.playlist_id = $1 AND v.tmdb_media_type = 'tv'
            )",
        )
        .bind(playlist_id)
        .fetch_one(db)
        .await
        .unwrap_or(false);
        if has_tv {
            parsed.media_hint = Some("tv");
        }
    }

    let candidates = search_candidates(state, &parsed).await?;
    let Some(best) = pick_best_candidate(&candidates, &parsed) else {
        let _ = sqlx::query(
            "UPDATE playlists SET tmdb_status = 'not_found', tmdb_checked_at = CURRENT_TIMESTAMP WHERE id = $1",
        )
        .bind(playlist_id)
        .execute(db)
        .await;
        return Ok(false);
    };

    ensure_metadata_cached(state, db, best.tmdb_id, &best.media_type).await?;
    let summary = fetch_cached_summary(db, best.tmdb_id, &best.media_type).await?;

    let canonical_title = format_canonical_title(
        &best.media_type,
        &summary.title,
        summary.release_date.as_deref(),
        parsed.season,
        None,
        None,
    );
    let canonical_desc = summary
        .overview
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    sqlx::query(
        "UPDATE playlists SET
            title = $4,
            description = CASE
                WHEN $6 OR NULLIF(TRIM(COALESCE(description, '')), '') IS NULL
                    THEN COALESCE($5, description)
                ELSE description
            END,
            tmdb_id = $2,
            tmdb_media_type = $3,
            tmdb_status = 'matched',
            tmdb_checked_at = CURRENT_TIMESTAMP,
            updated_at = CURRENT_TIMESTAMP
         WHERE id = $1",
    )
    .bind(playlist_id)
    .bind(best.tmdb_id)
    .bind(&best.media_type)
    .bind(&canonical_title)
    .bind(canonical_desc)
    .bind(force_overwrite_desc)
    .execute(db)
    .await
    .map_err(|e| format!("Failed to update playlist TMDB fields: {e}"))?;

    Ok(true)
}

/// Non-blocking background enrichment for newly uploaded/synced non-adult videos.
pub fn spawn_enrich_video(state: AppState, video_id: Uuid, title: String, is_adult: bool) {
    if is_adult || !state.config.tmdb_configured() {
        return;
    }
    tokio::spawn(async move {
        if let Err(err) = enrich_video(&state, video_id, &title, false).await {
            warn!("[TMDB] Video enrichment failed for {video_id}: {err}");
        }
    });
}

/// Non-blocking background enrichment for newly created playlists.
pub fn spawn_enrich_playlist(state: AppState, playlist_id: Uuid, title: String) {
    if !state.config.tmdb_configured() {
        return;
    }
    tokio::spawn(async move {
        if let Err(err) = enrich_playlist(&state, playlist_id, &title, false).await {
            warn!("[TMDB] Playlist enrichment failed for {playlist_id}: {err}");
        }
    });
}

/// Bulk backfills pending (or all when `force=true`) videos and playlists.
pub async fn run_backfill(state: &AppState, limit: i64, force: bool) -> Result<BackfillSummary, String> {
    let mut summary = BackfillSummary {
        configured: state.config.tmdb_configured(),
        ..Default::default()
    };
    if !summary.configured {
        return Err("TMDB credentials are not configured (set TMDB_READ_TOKEN or TMDB_API_KEY)".to_string());
    }
    let Some(db) = &state.db else {
        return Err("Database unavailable".to_string());
    };
    let batch = limit.clamp(1, 100);

    let video_sql = if force {
        "SELECT id, title FROM videos
         WHERE is_short = false AND COALESCE(is_adult, false) = false
         ORDER BY created_at DESC LIMIT $1"
    } else {
        "SELECT id, title FROM videos
         WHERE is_short = false AND COALESCE(is_adult, false) = false AND tmdb_status = 'pending'
         ORDER BY created_at DESC LIMIT $1"
    };
    let videos: Vec<(Uuid, String)> = sqlx::query_as(video_sql)
        .bind(batch)
        .fetch_all(db)
        .await
        .map_err(|e| e.to_string())?;

    for (vid, title) in videos {
        summary.videos.processed += 1;
        match enrich_video(state, vid, &title, force).await {
            Ok(true) => summary.videos.matched += 1,
            Ok(false) => summary.videos.not_found += 1,
            Err(err) if err == "rate_limited" => {
                summary.rate_limited = true;
                summary.videos.failed += 1;
                warn!("[TMDB] Rate limited during video backfill; stopping early.");
                return Ok(summary);
            }
            Err(err) => {
                summary.videos.failed += 1;
                warn!("[TMDB] Video backfill error for {vid}: {err}");
            }
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
    }

    let playlist_sql = if force {
        "SELECT id, title FROM playlists
         WHERE NOT EXISTS (
             SELECT 1 FROM playlist_videos pv
             JOIN videos v ON v.id = pv.video_id
             WHERE pv.playlist_id = playlists.id AND COALESCE(v.is_adult, false) = true
         )
         ORDER BY updated_at DESC LIMIT $1"
    } else {
        "SELECT id, title FROM playlists
         WHERE tmdb_status = 'pending'
           AND NOT EXISTS (
               SELECT 1 FROM playlist_videos pv
               JOIN videos v ON v.id = pv.video_id
               WHERE pv.playlist_id = playlists.id AND COALESCE(v.is_adult, false) = true
           )
         ORDER BY updated_at DESC LIMIT $1"
    };
    let playlists: Vec<(Uuid, String)> = sqlx::query_as(playlist_sql)
        .bind(batch)
        .fetch_all(db)
        .await
        .map_err(|e| e.to_string())?;

    for (pid, title) in playlists {
        summary.playlists.processed += 1;
        match enrich_playlist(state, pid, &title, force).await {
            Ok(true) => summary.playlists.matched += 1,
            Ok(false) => summary.playlists.not_found += 1,
            Err(err) if err == "rate_limited" => {
                summary.rate_limited = true;
                summary.playlists.failed += 1;
                warn!("[TMDB] Rate limited during playlist backfill; stopping early.");
                return Ok(summary);
            }
            Err(err) => {
                summary.playlists.failed += 1;
                warn!("[TMDB] Playlist backfill error for {pid}: {err}");
            }
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
    }

    info!(
        "[TMDB] Backfill complete: videos {}/{}/{} (matched/miss/fail), playlists {}/{}/{}",
        summary.videos.matched,
        summary.videos.not_found,
        summary.videos.failed,
        summary.playlists.matched,
        summary.playlists.not_found,
        summary.playlists.failed
    );
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tv_episode_release_title() {
        let p = parse_release_title("Download VisionQuest S01E01 1080p WEB-DL x264");
        assert_eq!(p.query, "VisionQuest");
        assert_eq!(p.season, Some(1));
        assert_eq!(p.episode, Some(1));
        assert_eq!(p.media_hint, Some("tv"));
    }

    #[test]
    fn parses_movie_with_year_and_quality() {
        let p = parse_release_title("Inception (2010) 1080p BluRay.mkv");
        assert_eq!(p.query, "Inception");
        assert_eq!(p.year, Some(2010));
        assert_eq!(p.season, None);
        assert_eq!(p.episode, None);
        assert_eq!(p.media_hint, None);
    }

    #[test]
    fn detects_tv_series_hints_for_playlists() {
        let p1 = parse_release_title("Harry Potter Series");
        assert_eq!(p1.query, "Harry Potter");
        assert_eq!(p1.media_hint, Some("tv"));

        let p2 = parse_release_title("Harry Potter (2026) TV Series");
        assert_eq!(p2.query, "Harry Potter");
        assert_eq!(p2.year, Some(2026));
        assert_eq!(p2.media_hint, Some("tv"));

        let p3 = parse_release_title("Harry Potter Season 1");
        assert_eq!(p3.query, "Harry Potter");
        assert_eq!(p3.season, Some(1));
        assert_eq!(p3.media_hint, Some("tv"));
    }

    #[test]
    fn refuses_wrong_year_franchise_movie_match() {
        let parsed = parse_release_title("Harry Potter (2026)");
        let candidates = vec![
            MatchCandidate {
                tmdb_id: 12444,
                media_type: "movie".to_string(),
                title: "Harry Potter and the Deathly Hallows: Part 1".to_string(),
                year: Some(2010),
                popularity: 100.0,
            },
            MatchCandidate {
                tmdb_id: 22980,
                media_type: "tv".to_string(),
                title: "Harry Potter".to_string(),
                year: Some(2026),
                popularity: 20.0,
            },
        ];
        let best = pick_best_candidate(&candidates, &parsed).unwrap();
        assert_eq!(best.media_type, "tv");
        assert_eq!(best.title, "Harry Potter");
    }

    #[test]
    fn parses_dotted_tv_release() {
        let p = parse_release_title("Breaking.Bad.S02E05.720p.HEVC");
        assert_eq!(p.query, "Breaking Bad");
        assert_eq!(p.season, Some(2));
        assert_eq!(p.episode, Some(5));
        assert_eq!(p.media_hint, Some("tv"));
    }

    #[test]
    fn preserves_numeric_movie_title() {
        let p = parse_release_title("1917 (2019) 4K HDR");
        assert_eq!(p.query, "1917");
        assert_eq!(p.year, Some(2019));
        assert_eq!(p.media_hint, None);
    }

    #[test]
    fn formats_canonical_tv_and_movie_titles() {
        assert_eq!(
            format_canonical_title("tv", "Harry Potter", Some("2026-01-01"), Some(1), Some(1), Some("The Boy Who Lived")),
            "Harry Potter S01E01 - The Boy Who Lived"
        );
        assert_eq!(
            format_canonical_title("tv", "Harry Potter", None, Some(1), Some(2), None),
            "Harry Potter S01E02"
        );
        assert_eq!(
            format_canonical_title("tv", "Breaking Bad", Some("2008-01-20"), Some(2), None, None),
            "Breaking Bad (Season 2)"
        );
        assert_eq!(
            format_canonical_title("movie", "Inception", Some("2010-07-15"), None, None, None),
            "Inception (2010)"
        );
    }

    #[test]
    fn picks_16_by_9_thumbnail_before_poster() {
        assert_eq!(
            pick_thumbnail_url(Some("/still.jpg"), Some("/bg.jpg"), Some("/poster.jpg")),
            Some("https://image.tmdb.org/t/p/w780/still.jpg".to_string())
        );
        assert_eq!(
            pick_thumbnail_url(None, Some("/bg.jpg"), Some("/poster.jpg")),
            Some("https://image.tmdb.org/t/p/w1280/bg.jpg".to_string())
        );
        assert_eq!(
            pick_thumbnail_url(None, None, Some("/poster.jpg")),
            Some("https://image.tmdb.org/t/p/w500/poster.jpg".to_string())
        );
    }

    #[test]
    fn builds_deduplicated_lowercase_tmdb_tags() {
        let genres = vec!["Drama".to_string(), "Fantasy".to_string(), "drama".to_string()];
        let tags = build_tmdb_tags("tv", Some("2026-03-01"), &genres, Some(1));
        assert_eq!(tags, vec!["tv", "drama", "fantasy", "2026", "season 1"]);
    }
}
