//! Cinema door — video feed, search, autocomplete, details, edit, delete, likes, and views.

use std::collections::HashSet;
use std::time::Duration;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header::CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use redis::AsyncCommands;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::FromRow;
use uuid::Uuid;

use crate::bouncer::{AuthUser, OptionalAuthUser};
use crate::courier::{TOPIC_VIDEO_LIFECYCLE, TOPIC_VIDEO_VIEWS, VideoLifecycleEvent, VideoViewEvent};
use crate::doors::json_msg;
use crate::doors::whispers::create_and_whisper;
use crate::heart::AppState;
use crate::lantern::VideoDocument;
use crate::owls::run_auto_refresh_cycle;
use crate::stream_buddy::delete_streamtape_file;
use crate::vault::{invalidate_feed_cache, page_limit, resolve_video_uuid};
use crate::velvet_rope::{ClientIp, too_many_requests};

#[derive(Debug, FromRow)]
struct VideoRow {
    id: Uuid,
    file_id: String,
    title: String,
    description: Option<String>,
    thumbnail_url: Option<String>,
    category: Option<String>,
    tags: Option<Vec<String>>,
    visibility: Option<String>,
    uploader_id: Uuid,
    uploader_username: Option<String>,
    uploader_avatar: Option<String>,
    is_short: Option<bool>,
    is_adult: Option<bool>,
    views: Option<i32>,
    created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, FromRow)]
struct VideoDetailRow {
    id: Uuid,
    file_id: String,
    title: String,
    description: Option<String>,
    thumbnail_url: Option<String>,
    category: Option<String>,
    tags: Option<Vec<String>>,
    visibility: Option<String>,
    uploader_id: Uuid,
    is_adult: Option<bool>,
    views: Option<i32>,
    streamtape_url: Option<String>,
    created_at: Option<DateTime<Utc>>,
    uploader_username: String,
    uploader_avatar: Option<String>,
    likes_count: i64,
    comment_count: i64,
    subscribers_count: i64,
    is_liked: bool,
    is_subscribed: bool,
    tmdb_id: Option<i32>,
    tmdb_media_type: Option<String>,
    tmdb_season: Option<i32>,
    tmdb_episode: Option<i32>,
    tmdb_episode_title: Option<String>,
    tmdb_title: Option<String>,
    tmdb_original_title: Option<String>,
    tmdb_overview: Option<String>,
    tmdb_poster_path: Option<String>,
    tmdb_backdrop_path: Option<String>,
    tmdb_release_date: Option<String>,
    tmdb_vote_average: Option<f64>,
    tmdb_vote_count: Option<i32>,
    tmdb_runtime: Option<i32>,
    tmdb_genres: Option<Vec<String>>,
    tmdb_cast_text: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ListVideosQuery {
    pub page: Option<i64>,
    pub limit: Option<i64>,
    pub adult: Option<String>,
    pub category: Option<String>,
    #[serde(rename = "type")]
    pub video_type: Option<String>,
    pub sort: Option<String>,
    pub seed: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: Option<String>,
    pub adult: Option<String>,
    pub sort: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LikeQuery {
    pub action: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateVideoRequest {
    #[serde(default)]
    pub title: String,
    pub description: Option<String>,
    pub visibility: Option<String>,
    pub category: Option<String>,
    pub tags: Option<Value>,
    #[serde(rename = "isAdult")]
    pub is_adult: Option<bool>,
}

fn cached_json_response(body: String, hit: bool) -> Response {
    let mut resp = (StatusCode::OK, body).into_response();
    resp.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    resp.headers_mut().insert(
        "x-cache",
        HeaderValue::from_static(if hit { "HIT" } else { "MISS" }),
    );
    resp
}

fn video_summary_json(v: &VideoRow) -> Value {
    let uname = v.uploader_username.as_deref().unwrap_or("Unknown");
    let avatar = v.uploader_avatar.as_deref().unwrap_or_default();
    json!({
        "id": v.id.to_string(),
        "fileId": v.file_id,
        "title": v.title,
        "description": v.description.as_deref().unwrap_or_default(),
        "thumbnailUrl": v.thumbnail_url.as_deref().unwrap_or_default(),
        "views": v.views.unwrap_or(0),
        "isShort": v.is_short.unwrap_or(false),
        "isAdult": v.is_adult.unwrap_or(false),
        "visibility": v.visibility.as_deref().unwrap_or("public"),
        "category": v.category.as_deref().unwrap_or_default(),
        "createdAt": v.created_at,
        "uploaderId": v.uploader_id.to_string(),
        "uploader_username": uname,
        "uploader_avatar": avatar,
        "uploader": {
            "id": v.uploader_id.to_string(),
            "username": uname,
            "avatar": avatar,
        },
    })
}

/// `GET /api/videos`
pub async fn list_videos(
    State(state): State<AppState>,
    OptionalAuthUser(viewer): OptionalAuthUser,
    Query(q): Query<ListVideosQuery>,
) -> Response {
    let (page, limit) = page_limit(q.page, q.limit, 12, 100);
    let show_adult = q.adult.as_deref() == Some("true");
    let category = match q.category.as_deref() {
        Some("All") | None => "",
        Some(c) => c,
    };
    let video_type = q.video_type.as_deref().unwrap_or("video");
    let is_short = video_type == "short";
    let sort_type = q.sort.as_deref().unwrap_or("recommended");
    let viewer_uuid = viewer.as_ref().map(|v| v.user_id);
    let viewer_str = viewer_uuid
        .map(|u| u.to_string())
        .unwrap_or_else(|| "anon".to_string());
    let seed = q
        .seed
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| Utc::now().format("%Y-%m-%d-%H").to_string());

    let cache_key = format!(
        "feed:videos:u={viewer_str}:s={seed}:cat={category}:type={video_type}:adult={show_adult}:sort={sort_type}:p={page}:l={limit}"
    );
    if page <= 2
        && let Some(cache) = &state.cache
    {
        let mut conn = cache.clone();
        if let Ok(cached) = conn.get::<_, String>(&cache_key).await
            && !cached.is_empty()
        {
            return cached_json_response(cached, true);
        }
    }

    let Some(db) = &state.db else {
        return Json(json!({
            "videos": [],
            "currentPage": page,
            "totalPages": 0,
            "totalVideos": 0,
            "seed": seed,
        }))
        .into_response();
    };

    let offset = (page - 1) * limit;
    let cat_opt = (!category.is_empty()).then_some(category);

    let videos = if sort_type == "recommended" {
        sqlx::query_as::<_, VideoRow>(
            "SELECT videos.id, videos.file_id, videos.title, videos.description, videos.thumbnail_url,
                    videos.category, videos.tags, videos.visibility::text AS visibility,
                    videos.uploader_id, u.username AS uploader_username, u.avatar AS uploader_avatar,
                    videos.is_short, videos.is_adult, videos.views, videos.created_at
             FROM videos
             LEFT JOIN users u ON u.id = videos.uploader_id
             WHERE videos.visibility = 'public'
               AND videos.is_adult = $1
               AND videos.is_short = $2
               AND ($3::text IS NULL OR videos.category = $3)
             ORDER BY (
                (120.0 / POWER(GREATEST(0.1, EXTRACT(EPOCH FROM (NOW() - videos.created_at)) / 3600.0) + 2.0, 1.2))
                + (LEAST(35.0, LN(GREATEST(1, videos.views)::double precision + 1.0) * 4.0))
                + ((ABS(hashtext(videos.id::text || $4)) % 100) * 0.70)
                + (CASE WHEN $5::uuid IS NOT NULL AND EXISTS (
                    SELECT 1 FROM watch_history wh WHERE wh.video_id = videos.id AND wh.user_id = $5
                  ) THEN -60.0 ELSE 0.0 END)
                + (CASE WHEN $5::uuid IS NOT NULL AND EXISTS (
                    SELECT 1 FROM subscriptions sub WHERE sub.subscribed_to_id = videos.uploader_id AND sub.subscriber_id = $5
                  ) THEN 20.0 ELSE 0.0 END)
             ) DESC, videos.created_at DESC
             LIMIT $6 OFFSET $7",
        )
        .bind(show_adult)
        .bind(is_short)
        .bind(cat_opt)
        .bind(&seed)
        .bind(viewer_uuid)
        .bind(limit)
        .bind(offset)
        .fetch_all(db)
        .await
    } else {
        let order = match sort_type {
            "newest" => "videos.created_at DESC",
            "views" => "videos.views DESC, videos.created_at DESC",
            "likes" => "(SELECT COUNT(*) FROM user_activities ua WHERE ua.video_id = videos.id AND ua.interaction_type = 'like') DESC, videos.created_at DESC",
            "comments" => "(SELECT COUNT(*) FROM comments c WHERE c.video_id = videos.id) DESC, videos.created_at DESC",
            "random" => "random()",
            _ => "videos.created_at DESC, videos.views DESC",
        };
        let sql = format!(
            "SELECT videos.id, videos.file_id, videos.title, videos.description, videos.thumbnail_url,
                    videos.category, videos.tags, videos.visibility::text AS visibility,
                    videos.uploader_id, u.username AS uploader_username, u.avatar AS uploader_avatar,
                    videos.is_short, videos.is_adult, videos.views, videos.created_at
             FROM videos
             LEFT JOIN users u ON u.id = videos.uploader_id
             WHERE videos.visibility = 'public'
               AND videos.is_adult = $1
               AND videos.is_short = $2
               AND ($3::text IS NULL OR videos.category = $3)
             ORDER BY {order}
             LIMIT $4 OFFSET $5"
        );
        sqlx::query_as::<_, VideoRow>(&sql)
            .bind(show_adult)
            .bind(is_short)
            .bind(cat_opt)
            .bind(limit)
            .bind(offset)
            .fetch_all(db)
            .await
    };

    let Ok(videos) = videos else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to fetch videos");
    };

    let total: i64 = match sqlx::query_scalar(
        "SELECT COUNT(*) FROM videos
         WHERE visibility = 'public'
           AND is_adult = $1
           AND is_short = $2
           AND ($3::text IS NULL OR category = $3)",
    )
    .bind(show_adult)
    .bind(is_short)
    .bind(cat_opt)
    .fetch_one(db)
    .await
    {
        Ok(c) => c,
        Err(_) => return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to count videos"),
    };

    let resp = json!({
        "videos": videos.iter().map(video_summary_json).collect::<Vec<_>>(),
        "page": page,
        "currentPage": page,
        "limit": limit,
        "totalVideos": total,
        "totalPages": (total + limit - 1) / limit,
        "seed": seed,
    });
    let serialized = serde_json::to_string(&resp).unwrap_or_default();

    if page <= 2
        && let Some(cache) = &state.cache
    {
        let mut conn = cache.clone();
        let _: Result<(), _> = conn.set_ex(&cache_key, &serialized, 60).await;
    }
    cached_json_response(serialized, false)
}

/// `GET /api/videos/search` (OpenSearch BM25 with PostgreSQL FTS + trigram fallback)
pub async fn search_videos(
    State(state): State<AppState>,
    OptionalAuthUser(viewer): OptionalAuthUser,
    ClientIp(ip): ClientIp,
    Query(q): Query<SearchQuery>,
) -> Response {
    if !viewer.as_ref().is_some_and(|v| v.is_admin) {
        if let Err(wait) =
            state
                .limiter
                .check_and_record(&format!("search:{ip}"), 60, Duration::from_secs(60))
        {
            return too_many_requests("Search query limit exceeded.", wait);
        }
    }

    let query = q.q.unwrap_or_default().trim().to_string();
    let show_adult = q.adult.as_deref() == Some("true");
    if query.is_empty() {
        return Json(json!({ "videos": [], "query": query, "total": 0 })).into_response();
    }
    let sort_type = q.sort.as_deref().unwrap_or("relevance");
    let cache_key = format!(
        "search:q={}:adult={show_adult}:sort={sort_type}",
        query.to_lowercase()
    );
    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        if let Ok(cached) = conn.get::<_, String>(&cache_key).await
            && !cached.is_empty()
        {
            return cached_json_response(cached, true);
        }
    }

    let mut os_hit: Option<(Vec<Value>, i64)> = None;
    if let Some(os) = &state.opensearch {
        match os.search_videos(&query, "", show_adult, sort_type, 30, 0).await {
            Ok(res) => {
                let mut user_map: std::collections::HashMap<String, (String, String)> =
                    std::collections::HashMap::new();
                if let Some(db) = &state.db {
                    let uids: Vec<Uuid> = res
                        .videos
                        .iter()
                        .filter_map(|v| Uuid::parse_str(&v.uploader_id).ok())
                        .collect::<HashSet<_>>()
                        .into_iter()
                        .collect();
                    if !uids.is_empty()
                        && let Ok(rows) = sqlx::query_as::<_, (Uuid, String, Option<String>)>(
                            "SELECT id, username, avatar FROM users WHERE id = ANY($1)",
                        )
                        .bind(&uids)
                        .fetch_all(db)
                        .await
                    {
                        for (uid, uname, avatar) in rows {
                            user_map.insert(uid.to_string(), (uname, avatar.unwrap_or_default()));
                        }
                    }
                }

                let items = res
                    .videos
                    .into_iter()
                    .map(|v| {
                        let (uname, avatar) = match user_map.get(&v.uploader_id) {
                            Some((u, a)) => (u.clone(), a.clone()),
                            None => (
                                if v.uploader_username.is_empty() {
                                    "Unknown".to_string()
                                } else {
                                    v.uploader_username
                                },
                                String::new(),
                            ),
                        };
                        json!({
                            "id": v.id,
                            "fileId": v.file_id,
                            "title": v.title,
                            "description": v.description,
                            "thumbnailUrl": v.thumbnail_url,
                            "views": v.views,
                            "isShort": v.is_short,
                            "isAdult": v.is_adult,
                            "category": v.category,
                            "createdAt": v.created_at,
                            "uploaderId": v.uploader_id,
                            "uploader_username": uname,
                            "uploader_avatar": avatar,
                            "uploader": {
                                "id": v.uploader_id,
                                "username": uname,
                                "avatar": avatar,
                            },
                        })
                    })
                    .collect();
                os_hit = Some((items, res.total));
            }
            Err(err) => {
                tracing::warn!("[OpenSearch] Search error, falling back to PostgreSQL: {err}");
            }
        }
    }

    let (res, total) = if let Some(hit) = os_hit {
        hit
    } else {
        let Some(db) = &state.db else {
            return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
        };
        let like_pat = format!("%{query}%");
        let order = match sort_type {
            "date_desc" => "videos.created_at DESC".to_string(),
            "views_desc" => "videos.views DESC, videos.created_at DESC".to_string(),
            "likes_desc" => "(SELECT COUNT(*) FROM user_activities ua WHERE ua.video_id = videos.id AND ua.interaction_type = 'like') DESC, videos.created_at DESC".to_string(),
            _ => "GREATEST(word_similarity($1, videos.title), ts_rank(videos.search_vector, plainto_tsquery('english', $1))) DESC, videos.created_at DESC, videos.views DESC".to_string(),
        };

        let sql = format!(
            "SELECT videos.id, videos.file_id, videos.title, videos.description, videos.thumbnail_url,
                    videos.category, videos.tags, videos.visibility::text AS visibility,
                    videos.uploader_id, u.username AS uploader_username, u.avatar AS uploader_avatar,
                    videos.is_short, videos.is_adult, videos.views, videos.created_at
             FROM videos
             LEFT JOIN users u ON u.id = videos.uploader_id
             WHERE videos.visibility = 'public'
               AND videos.is_short = false
               AND videos.streamtape_status IS DISTINCT FROM 'dead'
               AND videos.is_adult = $2
               AND (
                 videos.search_vector @@ plainto_tsquery('english', $1)
                 OR videos.title ILIKE $3
                 OR videos.category ILIKE $3
                 OR word_similarity($1, videos.title) > 0.35
                 OR EXISTS (SELECT 1 FROM unnest(videos.tags) AS tag WHERE tag ILIKE $3)
               )
             ORDER BY {order}
             LIMIT 30"
        );

        let Ok(videos) = sqlx::query_as::<_, VideoRow>(&sql)
            .bind(&query)
            .bind(show_adult)
            .bind(&like_pat)
            .fetch_all(db)
            .await
        else {
            return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to search videos");
        };
        let total = videos.len() as i64;
        let items: Vec<Value> = videos.iter().map(video_summary_json).collect();
        (items, total)
    };

    let resp = json!({ "videos": res, "query": query, "total": total });
    let serialized = serde_json::to_string(&resp).unwrap_or_default();
    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        let _: Result<(), _> = conn.set_ex(&cache_key, &serialized, 120).await;
    }
    cached_json_response(serialized, false)
}

/// `GET /api/search/autocomplete` (OpenSearch edge-ngram with PostgreSQL trigram fallback)
pub async fn autocomplete(
    State(state): State<AppState>,
    OptionalAuthUser(viewer): OptionalAuthUser,
    ClientIp(ip): ClientIp,
    Query(q): Query<SearchQuery>,
) -> Response {
    if !viewer.as_ref().is_some_and(|v| v.is_admin) {
        if let Err(wait) =
            state
                .limiter
                .check_and_record(&format!("search:{ip}"), 60, Duration::from_secs(60))
        {
            return too_many_requests("Search query limit exceeded.", wait);
        }
    }

    let query = q.q.unwrap_or_default().trim().to_string();
    let show_adult = q.adult.as_deref() == Some("true");
    if query.chars().count() < 2 {
        return Json(json!({ "videos": [], "users": [] })).into_response();
    }

    let cache_key = format!("autocomplete:{}:adult:{show_adult}", query.to_lowercase());
    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        if let Ok(cached) = conn.get::<_, String>(&cache_key).await
            && !cached.is_empty()
        {
            return cached_json_response(cached, true);
        }
    }

    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let like_pat = format!("%{query}%");

    let mut videos: Option<Vec<Value>> = None;
    if let Some(os) = &state.opensearch
        && let Ok(suggestions) = os.autocomplete(&query, show_adult, 8).await
        && !suggestions.is_empty()
    {
        videos = Some(
            suggestions
                .into_iter()
                .map(|s| {
                    json!({
                        "id": s.id,
                        "fileId": s.file_id,
                        "title": s.title,
                        "thumbnailUrl": s.thumbnail_url,
                        "category": s.category,
                        "uploader_username": s.uploader_username,
                    })
                })
                .collect(),
        );
    }

    let videos = match videos {
        Some(v) => v,
        None => {
            let video_rows = sqlx::query_as::<_, (Uuid, String, String, Option<String>, Option<String>, Option<String>)>(
                "SELECT v.id, v.file_id, v.title, v.thumbnail_url, v.category, u.username
                 FROM videos v
                 LEFT JOIN users u ON u.id = v.uploader_id
                 WHERE v.visibility = 'public' AND v.is_short = false AND v.is_adult = $2
                   AND (v.title ILIKE $3 OR word_similarity($1, v.title) > 0.35
                        OR EXISTS (SELECT 1 FROM unnest(v.tags) AS tag WHERE tag ILIKE $3))
                 ORDER BY word_similarity($1, v.title) DESC, v.created_at DESC
                 LIMIT 4",
            )
            .bind(&query)
            .bind(show_adult)
            .bind(&like_pat)
            .fetch_all(db)
            .await;

            let Ok(video_rows) = video_rows else {
                return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to search videos");
            };
            video_rows
                .into_iter()
                .map(|(id, file_id, title, thumb, cat, uname)| {
                    json!({
                        "id": id.to_string(),
                        "fileId": file_id,
                        "title": title,
                        "thumbnailUrl": thumb.unwrap_or_default(),
                        "category": cat.unwrap_or_default(),
                        "uploader_username": uname.unwrap_or_default(),
                    })
                })
                .collect()
        }
    };

    let user_rows = sqlx::query_as::<_, (Uuid, String, Option<String>)>(
        "SELECT id, username, avatar
         FROM users
         WHERE username ILIKE $2 OR similarity(username, $1) > 0.3
         ORDER BY similarity(username, $1) DESC, username ASC
         LIMIT 2",
    )
    .bind(&query)
    .bind(&like_pat)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    let users: Vec<_> = user_rows
        .into_iter()
        .map(|(id, username, avatar)| {
            json!({
                "id": id.to_string(),
                "username": username,
                "avatar": avatar.unwrap_or_default(),
            })
        })
        .collect();

    let resp = json!({ "videos": videos, "users": users });
    let serialized = serde_json::to_string(&resp).unwrap_or_default();
    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        let _: Result<(), _> = conn.set_ex(&cache_key, &serialized, 300).await;
    }
    cached_json_response(serialized, false)
}

/// `GET /api/videos/feed/subscriptions`
pub async fn subscription_feed(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<ListVideosQuery>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let (mut page, limit) = page_limit(q.page, q.limit, 10, 100);

    let total: i64 = match sqlx::query_scalar(
        "SELECT COUNT(*) FROM videos v
         JOIN subscriptions s ON s.subscribed_to_id = v.uploader_id
         WHERE s.subscriber_id = $1 AND v.visibility = 'public'",
    )
    .bind(auth.user_id)
    .fetch_one(db)
    .await
    {
        Ok(c) => c,
        Err(_) => {
            return json_msg(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to count subscription feed",
            );
        }
    };

    let total_pages = ((total + limit - 1) / limit).max(1);
    if page > total_pages {
        page = total_pages;
    }
    let offset = (page - 1) * limit;

    let rows = sqlx::query_as::<_, VideoRow>(
        "SELECT v.id, v.file_id, v.title, v.description, v.thumbnail_url,
                v.category, v.tags, v.visibility::text AS visibility,
                v.uploader_id, u.username AS uploader_username, u.avatar AS uploader_avatar,
                v.is_short, v.is_adult, v.views, v.created_at
         FROM videos v
         JOIN subscriptions s ON s.subscribed_to_id = v.uploader_id
         LEFT JOIN users u ON u.id = v.uploader_id
         WHERE s.subscriber_id = $1 AND v.visibility = 'public'
         ORDER BY v.created_at DESC
         LIMIT $2 OFFSET $3",
    )
    .bind(auth.user_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await;

    match rows {
        Ok(list) => {
            let videos: Vec<_> = list.iter().map(video_summary_json).collect();
            Json(json!({
                "videos": videos,
                "currentPage": page,
                "totalPages": total_pages,
                "totalVideos": total,
            }))
            .into_response()
        }
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to fetch feed"),
    }
}

/// `GET /api/videos/:id`
pub async fn get_video(
    State(state): State<AppState>,
    OptionalAuthUser(viewer): OptionalAuthUser,
    Path(id_str): Path<String>,
) -> Response {
    let identifier = id_str.trim();
    if identifier.is_empty() {
        return json_msg(StatusCode::BAD_REQUEST, "Video ID is required");
    }
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let parsed_uuid = Uuid::parse_str(identifier).ok();
    let viewer_uuid = viewer.as_ref().map(|v| v.user_id);

    let detail = sqlx::query_as::<_, VideoDetailRow>(
        "SELECT v.id, v.file_id, v.title, v.description, v.thumbnail_url, v.category, v.tags,
                v.visibility::text AS visibility, v.uploader_id, v.is_adult, v.views, v.streamtape_url, v.created_at,
                u.username AS uploader_username,
                u.avatar AS uploader_avatar,
                COALESCE((SELECT COUNT(*) FROM user_activities ua WHERE ua.video_id = v.id AND ua.interaction_type = 'like'), 0) AS likes_count,
                COALESCE((SELECT COUNT(*) FROM comments c WHERE c.video_id = v.id), 0) AS comment_count,
                COALESCE((SELECT COUNT(*) FROM subscriptions s WHERE s.subscribed_to_id = v.uploader_id), 0) AS subscribers_count,
                CASE WHEN $3::uuid IS NOT NULL THEN
                    EXISTS(SELECT 1 FROM user_activities ua WHERE ua.video_id = v.id AND ua.user_id = $3 AND ua.interaction_type = 'like')
                ELSE false END AS is_liked,
                CASE WHEN $3::uuid IS NOT NULL THEN
                    EXISTS(SELECT 1 FROM subscriptions s WHERE s.subscribed_to_id = v.uploader_id AND s.subscriber_id = $3)
                ELSE false END AS is_subscribed,
                v.tmdb_id,
                v.tmdb_media_type,
                v.tmdb_season,
                v.tmdb_episode,
                v.tmdb_episode_title,
                tm.title AS tmdb_title,
                tm.original_title AS tmdb_original_title,
                tm.overview AS tmdb_overview,
                tm.poster_path AS tmdb_poster_path,
                tm.backdrop_path AS tmdb_backdrop_path,
                tm.release_date AS tmdb_release_date,
                tm.vote_average AS tmdb_vote_average,
                tm.vote_count AS tmdb_vote_count,
                tm.runtime AS tmdb_runtime,
                tm.genres AS tmdb_genres,
                tm.cast_json::text AS tmdb_cast_text
         FROM videos v
         JOIN users u ON u.id = v.uploader_id
         LEFT JOIN tmdb_metadata tm ON tm.tmdb_id = v.tmdb_id AND tm.media_type = v.tmdb_media_type
         WHERE ($1::uuid IS NOT NULL AND v.id = $1) OR v.file_id = $2
         LIMIT 1",
    )
    .bind(parsed_uuid)
    .bind(identifier)
    .bind(viewer_uuid)
    .fetch_optional(db)
    .await;

    let Ok(Some(d)) = detail else {
        return json_msg(StatusCode::NOT_FOUND, "Video not found");
    };

    let is_uploader = viewer_uuid.is_some_and(|v| v == d.uploader_id);
    if d.visibility.as_deref() == Some("private") && !is_uploader {
        return json_msg(StatusCode::FORBIDDEN, "This video is private");
    }

    let mut streamtape_url = d.streamtape_url.unwrap_or_default();
    if !d.file_id.is_empty() {
        streamtape_url = format!("https://streamtape.com/e/{}/", d.file_id);
    } else if streamtape_url.contains("streamtape.com/v/") {
        streamtape_url = streamtape_url.replacen("streamtape.com/v/", "streamtape.com/e/", 1);
    }

    let is_adult = d.is_adult.unwrap_or(false);
    let tmdb = if is_adult {
        Value::Null
    } else {
        let tmdb_cast: Option<Value> = d
            .tmdb_cast_text
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok());
        crate::tmdb::tmdb_json(
            d.tmdb_id,
            d.tmdb_media_type.as_deref(),
            d.tmdb_title.as_deref(),
            d.tmdb_original_title.as_deref(),
            d.tmdb_overview.as_deref(),
            d.tmdb_poster_path.as_deref(),
            d.tmdb_backdrop_path.as_deref(),
            d.tmdb_release_date.as_deref(),
            d.tmdb_vote_average,
            d.tmdb_vote_count,
            d.tmdb_runtime,
            d.tmdb_genres.as_deref(),
            tmdb_cast.as_ref(),
            d.tmdb_season,
            d.tmdb_episode,
            d.tmdb_episode_title.as_deref(),
        )
    };

    Json(json!({
        "id": d.id.to_string(),
        "title": d.title,
        "description": d.description.unwrap_or_default(),
        "thumbnailUrl": d.thumbnail_url.unwrap_or_default(),
        "streamtapeUrl": streamtape_url,
        "fileId": d.file_id,
        "views": d.views.unwrap_or(0),
        "createdAt": d.created_at,
        "likesCount": d.likes_count,
        "commentCount": d.comment_count,
        "isLiked": d.is_liked,
        "isAdult": d.is_adult.unwrap_or(false),
        "category": d.category.unwrap_or_default(),
        "tags": d.tags.unwrap_or_default(),
        "tmdb": tmdb,
        "uploader": {
            "id": d.uploader_id.to_string(),
            "username": d.uploader_username,
            "avatar": d.uploader_avatar.unwrap_or_default(),
            "subscribersCount": d.subscribers_count,
            "isSubscribed": d.is_subscribed,
        }
    }))
    .into_response()
}

/// `PUT /api/videos/:id`
pub async fn update_video(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
    payload: Result<Json<UpdateVideoRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let Some(video_id) = resolve_video_uuid(db, &id_str).await else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };

    let uploader_id = sqlx::query_scalar::<_, Uuid>("SELECT uploader_id FROM videos WHERE id = $1")
        .bind(video_id)
        .fetch_optional(db)
        .await;
    if !matches!(uploader_id, Ok(Some(uid)) if uid == auth.user_id) {
        return json_msg(StatusCode::FORBIDDEN, "Forbidden");
    }

    let visibility_opt = match req.visibility.as_deref() {
        Some("") | None => None,
        Some(v @ ("public" | "unlisted" | "private")) => Some(v.to_string()),
        Some(_) => return json_msg(StatusCode::BAD_REQUEST, "Invalid visibility"),
    };

    let tags_opt: Option<Vec<String>> = match req.tags {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) => {
            let mut seen = HashSet::new();
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let Some(s) = item.as_str() else {
                    return json_msg(StatusCode::BAD_REQUEST, "Tags must be an array of strings");
                };
                let t = s.trim();
                if !t.is_empty() && seen.insert(t.to_string()) {
                    out.push(t.to_string());
                }
            }
            Some(out)
        }
        Some(_) => return json_msg(StatusCode::BAD_REQUEST, "Tags must be an array of strings"),
    };

    let title_opt = (!req.title.is_empty()).then_some(req.title);
    let updated = sqlx::query_as::<_, VideoRow>(
        "UPDATE videos SET
            title       = COALESCE($2, title),
            description = COALESCE($3, description),
            visibility  = COALESCE($4::video_visibility, visibility),
            category    = COALESCE($5, category),
            tags        = COALESCE($6, tags),
            is_adult    = COALESCE($7, is_adult),
            updated_at  = CURRENT_TIMESTAMP
         WHERE id = $1
         RETURNING id, file_id, title, description, thumbnail_url, category, tags,
                   visibility::text AS visibility, is_short, is_adult, views, created_at",
    )
    .bind(video_id)
    .bind(title_opt)
    .bind(req.description)
    .bind(visibility_opt)
    .bind(req.category)
    .bind(tags_opt)
    .bind(req.is_adult)
    .fetch_one(db)
    .await;

    let Ok(v) = updated else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Update failed");
    };

    if let Some(os) = &state.opensearch {
        let _ = os
            .index_video(&VideoDocument {
                id: v.id.to_string(),
                file_id: v.file_id.clone(),
                title: v.title.clone(),
                description: v.description.clone().unwrap_or_default(),
                category: v.category.clone().unwrap_or_default(),
                tags: v.tags.clone().unwrap_or_default(),
                thumbnail_url: v.thumbnail_url.clone().unwrap_or_default(),
                views: v.views.unwrap_or(0),
                is_short: v.is_short.unwrap_or(false),
                is_adult: v.is_adult.unwrap_or(false),
                visibility: v.visibility.clone().unwrap_or_else(|| "public".to_string()),
                uploader_id: auth.user_id.to_string(),
                uploader_username: String::new(),
                created_at: v.created_at,
            })
            .await;
    }

    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        let mut keys = vec![format!("thumbnail:{id_str}"), format!("stream:{id_str}")];
        if !v.file_id.is_empty() {
            keys.push(format!("thumbnail:{}", v.file_id));
            keys.push(format!("stream:{}", v.file_id));
        }
        let _: Result<(), _> = conn.del(keys).await;
        invalidate_feed_cache(&state.cache).await;
    }

    Json(json!({
        "id": v.id.to_string(),
        "title": v.title,
        "description": v.description.unwrap_or_default(),
        "visibility": v.visibility.unwrap_or_else(|| "public".to_string()),
        "category": v.category.unwrap_or_default(),
        "tags": v.tags.unwrap_or_default(),
        "isAdult": v.is_adult.unwrap_or(false),
    }))
    .into_response()
}

/// `DELETE /api/videos/:id`
pub async fn delete_video(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let Some(video_id) = resolve_video_uuid(db, &id_str).await else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID.");
    };

    let row = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT uploader_id, file_id FROM videos WHERE id = $1",
    )
    .bind(video_id)
    .fetch_optional(db)
    .await;
    let Ok(Some((uploader_id, file_id))) = row else {
        return json_msg(StatusCode::NOT_FOUND, "Video not found");
    };
    if uploader_id != auth.user_id {
        return json_msg(StatusCode::FORBIDDEN, "Not authorized to delete this video");
    }

    if !file_id.trim().is_empty()
        && let Err(err) = delete_streamtape_file(&file_id).await
    {
        tracing::warn!("[DeleteVideo] Failed to delete file {file_id} from streamtape: {err}");
        return json_msg(
            StatusCode::BAD_GATEWAY,
            "Failed to delete video from storage. The video was not removed.",
        );
    }

    if sqlx::query("DELETE FROM videos WHERE id = $1")
        .bind(video_id)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to delete video");
    }

    let vid_str = video_id.to_string();
    if let Some(os) = &state.opensearch {
        let _ = os.delete_video(&vid_str).await;
    }
    if let Some(courier) = &state.courier {
        let _ = courier
            .publish(
                TOPIC_VIDEO_LIFECYCLE,
                &vid_str,
                &VideoLifecycleEvent {
                    action: "deleted".to_string(),
                    video_id: vid_str.clone(),
                    timestamp: Utc::now(),
                },
            )
            .await;
    }

    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        let mut keys = vec![format!("thumbnail:{id_str}"), format!("stream:{id_str}")];
        if !file_id.is_empty() {
            keys.push(format!("thumbnail:{file_id}"));
            keys.push(format!("stream:{file_id}"));
        }
        let _: Result<(), _> = conn.del(keys).await;
        invalidate_feed_cache(&state.cache).await;
    }

    Json(json!({ "message": "Video deleted successfully" })).into_response()
}

/// `POST /api/videos/:videoId/like`
pub async fn toggle_like(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(video_id_str): Path<String>,
    Query(q): Query<LikeQuery>,
) -> Response {
    if !auth.is_admin
        && let Err(wait) = state.limiter.check_and_record(
            &format!("like:{}", auth.user_id),
            60,
            Duration::from_secs(60),
        )
    {
        return too_many_requests("You are liking videos too quickly.", wait);
    }

    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let Some(video_id) = resolve_video_uuid(db, &video_id_str).await else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };

    let action = match q.action.as_deref() {
        Some(a) if !a.is_empty() => a,
        _ => {
            let liked: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM user_activities WHERE user_id = $1 AND video_id = $2 AND interaction_type = 'like')",
            )
            .bind(auth.user_id)
            .bind(video_id)
            .fetch_one(db)
            .await
            .unwrap_or(false);
            if liked { "unlike" } else { "like" }
        }
    };

    let res = match action {
        "like" => {
            sqlx::query(
                "INSERT INTO user_activities (user_id, video_id, interaction_type)
                 VALUES ($1, $2, 'like'::interaction_type)
                 ON CONFLICT (user_id, video_id, interaction_type) DO UPDATE SET updated_at = CURRENT_TIMESTAMP",
            )
            .bind(auth.user_id)
            .bind(video_id)
            .execute(db)
            .await
        }
        "unlike" => {
            sqlx::query(
                "DELETE FROM user_activities WHERE user_id = $1 AND video_id = $2 AND interaction_type = 'like'",
            )
            .bind(auth.user_id)
            .bind(video_id)
            .execute(db)
            .await
        }
        _ => return json_msg(StatusCode::BAD_REQUEST, "Invalid action"),
    };
    if res.is_err() {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to toggle like");
    }

    if action == "like" {
        let state_bg = state.clone();
        let db_bg = db.clone();
        let sender_id = auth.user_id;
        tokio::spawn(async move {
            if let Ok(Some(uploader_id)) =
                sqlx::query_scalar::<_, Uuid>("SELECT uploader_id FROM videos WHERE id = $1")
                    .bind(video_id)
                    .fetch_optional(&db_bg)
                    .await
                && uploader_id != sender_id
            {
                create_and_whisper(&state_bg, uploader_id, sender_id, "like", Some(video_id), None)
                    .await;
            }
        });
    }

    let likes: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM user_activities WHERE video_id = $1 AND interaction_type = 'like'",
    )
    .bind(video_id)
    .fetch_one(db)
    .await
    .unwrap_or(0);

    Json(json!({
        "message": "Success",
        "likes": likes,
        "likesCount": likes,
        "isLiked": action == "like",
    }))
    .into_response()
}

/// `POST /api/videos/:id/view` (non-blocking Kafka stream with PostgreSQL fallback)
pub async fn record_view(
    State(state): State<AppState>,
    OptionalAuthUser(viewer): OptionalAuthUser,
    Path(id_str): Path<String>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let Some(video_id) = resolve_video_uuid(db, &id_str).await else {
        return json_msg(StatusCode::NOT_FOUND, "Video not found");
    };

    if let Some(courier) = &state.courier {
        let courier = courier.clone();
        let vid_str = video_id.to_string();
        let uid_str = viewer.map(|v| v.user_id.to_string()).unwrap_or_default();
        tokio::spawn(async move {
            let ev = VideoViewEvent {
                video_id: vid_str.clone(),
                user_id: uid_str,
                timestamp: Utc::now(),
            };
            let _ = courier.publish(TOPIC_VIDEO_VIEWS, &vid_str, &ev).await;
        });
        return Json(json!({ "success": true })).into_response();
    }

    if sqlx::query("UPDATE videos SET views = views + 1 WHERE id = $1")
        .bind(video_id)
        .execute(db)
        .await
        .is_err()
    {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "message": "Could not count view." })),
        )
            .into_response();
    }

    if let Some(v) = viewer {
        let _ = sqlx::query(
            "INSERT INTO user_activities (user_id, video_id, interaction_type)
             VALUES ($1, $2, 'view'::interaction_type)
             ON CONFLICT (user_id, video_id, interaction_type) DO UPDATE SET updated_at = CURRENT_TIMESTAMP",
        )
        .bind(v.user_id)
        .bind(video_id)
        .execute(db)
        .await;
        let _ = sqlx::query(
            "INSERT INTO watch_history (user_id, video_id)
             VALUES ($1, $2)
             ON CONFLICT (user_id, video_id) DO UPDATE SET updated_at = CURRENT_TIMESTAMP",
        )
        .bind(v.user_id)
        .bind(video_id)
        .execute(db)
        .await;
    }

    Json(json!({ "success": true })).into_response()
}

#[derive(Debug, Deserialize)]
pub struct RefreshQuery {
    pub days: Option<u64>,
    pub limit: Option<i64>,
}

/// `POST /api/videos/refresh-expired`
pub async fn trigger_refresh_expired(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<RefreshQuery>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let is_admin = sqlx::query_scalar::<_, Option<bool>>("SELECT is_admin FROM users WHERE id = $1")
        .bind(auth.user_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .flatten()
        .unwrap_or(false);
    if !is_admin {
        return json_msg(StatusCode::FORBIDDEN, "Administrator privileges required");
    }

    let days = q.days.filter(|&d| d > 0).unwrap_or(28);
    let limit = q.limit.filter(|&l| l > 0).unwrap_or(10);
    match run_auto_refresh_cycle(&state, Duration::from_secs(days * 86_400), limit).await {
        Ok(refreshed) => Json(json!({
            "message": "Auto-refresh cycle completed successfully",
            "refreshed": refreshed,
            "days": days,
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "message": format!("Error running auto-refresh cycle: {err}"),
                "refreshed": 0,
            })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct TmdbSearchQuery {
    pub q: Option<String>,
    #[serde(rename = "type")]
    pub media_type: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ManualTmdbRequest {
    #[serde(rename = "tmdbId")]
    pub tmdb_id: i32,
    #[serde(rename = "mediaType")]
    pub media_type: String,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    #[serde(default, rename = "overwriteDescription")]
    pub overwrite_description: bool,
}

/// `GET /api/tmdb/search?q=<query>&type=<multi|movie|tv>` (authenticated)
pub async fn tmdb_search(
    State(state): State<AppState>,
    _auth: AuthUser,
    Query(q): Query<TmdbSearchQuery>,
) -> Response {
    if !state.config.tmdb_configured() {
        return Json(json!({ "configured": false, "results": [] })).into_response();
    }
    let query = q.q.unwrap_or_default();
    let media_type = q.media_type.as_deref().filter(|m| *m == "movie" || *m == "tv");
    match crate::tmdb::search_for_picker(&state, &query, media_type).await {
        Ok(results) => Json(json!({ "configured": true, "results": results })).into_response(),
        Err(err) => json_msg(StatusCode::BAD_GATEWAY, &err),
    }
}

/// `POST /api/videos/:id/tmdb` (video owner or admin; non-adult videos only)
pub async fn match_video_tmdb(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
    payload: Result<Json<ManualTmdbRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let Some(video_id) = resolve_video_uuid(db, &id_str).await else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };

    let row: Option<(Uuid, Option<bool>)> =
        sqlx::query_as("SELECT uploader_id, is_adult FROM videos WHERE id = $1")
            .bind(video_id)
            .fetch_optional(db)
            .await
            .ok()
            .flatten();
    let Some((uploader_id, is_adult)) = row else {
        return json_msg(StatusCode::NOT_FOUND, "Video not found");
    };

    if uploader_id != auth.user_id && !auth.is_admin {
        return json_msg(StatusCode::FORBIDDEN, "Forbidden");
    }
    if is_adult == Some(true) {
        return json_msg(
            StatusCode::BAD_REQUEST,
            "TMDB matching is disabled for adult videos",
        );
    }

    match crate::tmdb::apply_manual_match(
        &state,
        video_id,
        req.tmdb_id,
        req.media_type.trim(),
        req.season,
        req.episode,
        req.overwrite_description,
    )
    .await
    {
        Ok(video) => Json(json!({
            "message": "TMDB metadata applied.",
            "video": video,
        }))
        .into_response(),
        Err(err) => json_msg(StatusCode::BAD_REQUEST, &err),
    }
}
