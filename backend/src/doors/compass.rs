//! Compass door — algorithmic recommendations and Up Next suggestions.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::FromRow;
use uuid::Uuid;

use crate::bouncer::OptionalAuthUser;
use crate::doors::json_msg;
use crate::heart::AppState;
use crate::vault::page_limit;

#[derive(Debug, FromRow)]
struct SummaryVideoRow {
    id: Uuid,
    file_id: String,
    title: String,
    description: Option<String>,
    thumbnail_url: Option<String>,
    category: Option<String>,
    views: Option<i32>,
    is_short: Option<bool>,
    is_adult: Option<bool>,
    created_at: Option<DateTime<Utc>>,
    uploader_id: Uuid,
    uploader_username: Option<String>,
    uploader_avatar: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DiscoveryQuery {
    pub page: Option<i64>,
    pub limit: Option<i64>,
    pub category: Option<String>,
    #[serde(rename = "type")]
    pub video_type: Option<String>,
    pub adult: Option<String>,
    pub seed: Option<String>,
    pub exclude: Option<String>,
}

fn to_summaries(videos: Vec<SummaryVideoRow>) -> Vec<Value> {
    videos
        .into_iter()
        .map(|v| {
            let uname = v.uploader_username.as_deref().unwrap_or("Unknown");
            let avatar = v.uploader_avatar.as_deref().unwrap_or_default();
            json!({
                "id": v.id.to_string(),
                "fileId": v.file_id,
                "title": v.title,
                "description": v.description.unwrap_or_default(),
                "thumbnailUrl": v.thumbnail_url.unwrap_or_default(),
                "category": v.category.unwrap_or_default(),
                "views": v.views.unwrap_or(0),
                "isShort": v.is_short.unwrap_or(false),
                "isAdult": v.is_adult.unwrap_or(false),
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
        })
        .collect()
}

async fn recommended_query(
    db: &sqlx::PgPool,
    viewer_uuid: Option<Uuid>,
    category: Option<&str>,
    is_short: bool,
    show_adult: bool,
    seed: &str,
    limit: i64,
    offset: i64,
) -> Result<Vec<SummaryVideoRow>, sqlx::Error> {
    sqlx::query_as::<_, SummaryVideoRow>(
        "SELECT videos.id, videos.file_id, videos.title, videos.description, videos.thumbnail_url,
                videos.category, videos.views, videos.is_short, videos.is_adult, videos.created_at,
                videos.uploader_id, u.username AS uploader_username, u.avatar AS uploader_avatar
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
    .bind(category)
    .bind(seed)
    .bind(viewer_uuid)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await
}

/// `GET /api/videos/recommendations`
pub async fn recommendations(
    State(state): State<AppState>,
    OptionalAuthUser(viewer): OptionalAuthUser,
    Query(q): Query<DiscoveryQuery>,
) -> Response {
    let (page, limit) = page_limit(q.page, q.limit, 12, 100);
    let category = match q.category.as_deref() {
        Some("All") | Some("") | None => None,
        Some(c) => Some(c),
    };
    let is_short = q.video_type.as_deref() == Some("short");
    let show_adult = q.adult.as_deref() == Some("true");
    let seed = q
        .seed
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| Utc::now().format("%Y-%m-%d-%H").to_string());

    let Some(db) = &state.db else {
        return Json(json!({
            "videos": [],
            "currentPage": page,
            "totalPages": 0,
            "totalVideos": 0,
            "seed": seed,
            "isAiVectorSearch": false,
        }))
        .into_response();
    };

    let viewer_uuid = viewer.map(|v| v.user_id);
    let Ok(videos) = recommended_query(
        db,
        viewer_uuid,
        category,
        is_short,
        show_adult,
        &seed,
        limit,
        (page - 1) * limit,
    )
    .await
    else {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to fetch recommendations",
        );
    };

    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM videos
         WHERE visibility = 'public'
           AND is_adult = $1
           AND is_short = $2
           AND ($3::text IS NULL OR category = $3)",
    )
    .bind(show_adult)
    .bind(is_short)
    .bind(category)
    .fetch_one(db)
    .await
    .unwrap_or(0);

    Json(json!({
        "videos": to_summaries(videos),
        "currentPage": page,
        "totalPages": (total + limit - 1) / limit,
        "totalVideos": total,
        "seed": seed,
        "isAiVectorSearch": false,
    }))
    .into_response()
}

/// `GET /api/videos/suggestions`
pub async fn suggestions(
    State(state): State<AppState>,
    OptionalAuthUser(viewer): OptionalAuthUser,
    Query(q): Query<DiscoveryQuery>,
) -> Response {
    let (page, limit) = page_limit(q.page, q.limit, 10, 100);
    let offset = (page - 1) * limit;
    let show_adult = q.adult.as_deref() == Some("true");
    let seed = q
        .seed
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| Utc::now().format("%Y-%m-%d-%H").to_string());

    let Some(db) = &state.db else {
        return Json(json!({
            "videos": [],
            "currentPage": page,
            "totalPages": 0,
            "seed": seed,
            "isAiVectorSearch": false,
        }))
        .into_response();
    };

    let viewer_uuid = viewer.map(|v| v.user_id);

    if let Some(exclude) = q.exclude.as_deref().filter(|s| !s.is_empty()) {
        let parsed = Uuid::parse_str(exclude).ok();
        let current = sqlx::query_as::<_, (Uuid, Uuid, Option<String>, Option<Vec<String>>)>(
            "SELECT id, uploader_id, category, tags FROM videos
             WHERE ($1::uuid IS NOT NULL AND id = $1) OR file_id = $2
             LIMIT 1",
        )
        .bind(parsed)
        .bind(exclude)
        .fetch_optional(db)
        .await
        .ok()
        .flatten();

        if let Some((cur_id, uploader_id, category, tags)) = current {
            let cat = category.unwrap_or_default();
            let tags_vec = tags.unwrap_or_default();
            let Ok(videos) = sqlx::query_as::<_, SummaryVideoRow>(
                "SELECT videos.id, videos.file_id, videos.title, videos.description, videos.thumbnail_url,
                        videos.category, videos.views, videos.is_short, videos.is_adult, videos.created_at,
                        videos.uploader_id, u.username AS uploader_username, u.avatar AS uploader_avatar
                 FROM videos
                 LEFT JOIN users u ON u.id = videos.uploader_id
                 WHERE videos.visibility = 'public' AND videos.id <> $1 AND videos.is_short = false AND videos.is_adult = $2
                 ORDER BY (
                    (CASE WHEN $3 <> '' AND videos.category = $3 THEN 30.0 ELSE 0.0 END)
                    + (15.0 * (SELECT COUNT(*) FROM unnest(videos.tags) AS video_tag WHERE video_tag = ANY($4::text[])))
                    + (CASE WHEN videos.uploader_id = $5 THEN 25.0 ELSE 0.0 END)
                    + (100.0 / POWER(GREATEST(0.1, EXTRACT(EPOCH FROM (NOW() - videos.created_at)) / 3600.0) + 2.0, 1.2))
                    + (LEAST(30.0, LN(GREATEST(1, videos.views)::double precision + 1.0) * 3.5))
                    + ((ABS(hashtext(videos.id::text || $6)) % 100) * 0.60)
                    + (CASE WHEN $7::uuid IS NOT NULL AND EXISTS (
                        SELECT 1 FROM watch_history wh WHERE wh.video_id = videos.id AND wh.user_id = $7
                      ) THEN -50.0 ELSE 0.0 END)
                 ) DESC, videos.views DESC, videos.created_at DESC
                 LIMIT $8 OFFSET $9",
            )
            .bind(cur_id)
            .bind(show_adult)
            .bind(&cat)
            .bind(&tags_vec)
            .bind(uploader_id)
            .bind(&seed)
            .bind(viewer_uuid)
            .bind(limit)
            .bind(offset)
            .fetch_all(db)
            .await
            else {
                return json_msg(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Failed to fetch suggestions",
                );
            };

            let total: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM videos WHERE visibility = 'public' AND id <> $1 AND is_short = false AND is_adult = $2",
            )
            .bind(cur_id)
            .bind(show_adult)
            .fetch_one(db)
            .await
            .unwrap_or(0);

            return Json(json!({
                "videos": to_summaries(videos),
                "currentPage": page,
                "totalPages": (total + limit - 1) / limit,
                "seed": seed,
                "isAiVectorSearch": false,
            }))
            .into_response();
        }
    }

    let Ok(videos) = recommended_query(db, viewer_uuid, None, false, show_adult, &seed, limit, offset).await else {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to fetch suggestions",
        );
    };
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM videos WHERE visibility = 'public' AND is_short = false AND is_adult = $1",
    )
    .bind(show_adult)
    .fetch_one(db)
    .await
    .unwrap_or(0);

    Json(json!({
        "videos": to_summaries(videos),
        "currentPage": page,
        "totalPages": (total + limit - 1) / limit,
        "seed": seed,
        "isAiVectorSearch": false,
    }))
    .into_response()
}
