//! Studio door — creator dashboard, analytics, and bulk video actions.

use std::collections::HashMap;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use redis::AsyncCommands;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::FromRow;
use uuid::Uuid;

use crate::bouncer::AuthUser;
use crate::courier::{TOPIC_VIDEO_LIFECYCLE, VideoLifecycleEvent};
use crate::doors::json_msg;
use crate::heart::AppState;
use crate::stream_buddy::delete_streamtape_file;
use crate::vault::{invalidate_feed_cache, page_limit};

#[derive(Debug, FromRow)]
struct CreatorVideoRow {
    id: Uuid,
    file_id: String,
    title: String,
    thumbnail_url: Option<String>,
    description: Option<String>,
    category: Option<String>,
    tags: Option<Vec<String>>,
    is_adult: Option<bool>,
    views: Option<i32>,
    is_short: Option<bool>,
    visibility: Option<String>,
    created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, FromRow)]
struct TopVideoRow {
    id: Uuid,
    file_id: String,
    thumbnail_url: String,
    title: String,
    category: String,
    views: i32,
    likes_count: i64,
    comment_count: i64,
    created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct PageQuery {
    pub page: Option<i64>,
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct AnalyticsQuery {
    pub days: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct BulkUpdateVisibilityRequest {
    #[serde(default, rename = "videoIds")]
    pub video_ids: Vec<String>,
    #[serde(default)]
    pub visibility: String,
    #[serde(rename = "isAdult")]
    pub is_adult: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct BulkUpdateAdultRequest {
    #[serde(default, rename = "videoIds")]
    pub video_ids: Vec<String>,
    #[serde(rename = "isAdult")]
    pub is_adult: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct BulkDeleteRequest {
    #[serde(default, rename = "videoIds")]
    pub video_ids: Vec<String>,
}

fn parse_uuids(ids: &[String]) -> Option<Vec<Uuid>> {
    ids.iter().map(|s| Uuid::parse_str(s).ok()).collect()
}

/// `GET /api/creator/dashboard`
pub async fn dashboard(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<PageQuery>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let (page, limit) = page_limit(q.page, q.limit, 20, 100);
    let offset = (page - 1) * limit;

    let total: i64 = sqlx::query_scalar("SELECT COUNT(*)::bigint FROM videos WHERE uploader_id = $1")
        .bind(auth.user_id)
        .fetch_one(db)
        .await
        .unwrap_or(0);

    let rows = sqlx::query_as::<_, CreatorVideoRow>(
        "SELECT id, file_id, title, thumbnail_url, description, category, tags, is_adult, views, is_short,
                visibility::text AS visibility, created_at
         FROM videos
         WHERE uploader_id = $1
         ORDER BY created_at DESC
         LIMIT $2 OFFSET $3",
    )
    .bind(auth.user_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await;

    let Ok(list) = rows else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to fetch videos");
    };
    let total_pages = if total == 0 {
        1
    } else {
        (total + limit - 1) / limit
    };
    let has_more = offset + (list.len() as i64) < total;
    let videos: Vec<Value> = list
        .into_iter()
        .map(|v| {
            json!({
                "id": v.id.to_string(),
                "fileId": v.file_id,
                "title": v.title,
                "thumbnailUrl": v.thumbnail_url.unwrap_or_default(),
                "description": v.description.unwrap_or_default(),
                "category": v.category.unwrap_or_default(),
                "tags": v.tags.unwrap_or_default(),
                "isAdult": v.is_adult.unwrap_or(false),
                "views": v.views.unwrap_or(0),
                "isShort": v.is_short.unwrap_or(false),
                "visibility": v.visibility.unwrap_or_else(|| "public".to_string()),
                "createdAt": v.created_at,
            })
        })
        .collect();

    Json(json!({
        "videos": videos,
        "page": page,
        "limit": limit,
        "total": total,
        "totalPages": total_pages,
        "hasMore": has_more,
    }))
    .into_response()
}

/// `GET /api/creator/analytics`
pub async fn analytics(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<AnalyticsQuery>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let days = match q.days {
        Some(7) => 7_i64,
        Some(90) => 90_i64,
        _ => 30_i64,
    };

    let stats: Result<(i64, i64, i64, i64), _> = sqlx::query_as(
        "SELECT
            COALESCE(SUM(v.views), 0)::bigint,
            COALESCE((SELECT COUNT(*) FROM user_activities ua JOIN videos vv ON vv.id = ua.video_id WHERE vv.uploader_id = $1 AND ua.interaction_type = 'like'), 0)::bigint,
            COALESCE((SELECT COUNT(*) FROM comments c JOIN videos vv ON vv.id = c.video_id WHERE vv.uploader_id = $1), 0)::bigint,
            COUNT(*)::bigint
         FROM videos v WHERE v.uploader_id = $1",
    )
    .bind(auth.user_id)
    .fetch_one(db)
    .await;
    let Ok((total_views, total_likes, total_comments, total_videos)) = stats else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to fetch analytics");
    };

    let today = Utc::now().date_naive();
    let start_date = today - Duration::days(days - 1);
    let start_ts = start_date.and_hms_opt(0, 0, 0).unwrap().and_utc();

    let activities = sqlx::query_as::<_, (NaiveDate, String, i64)>(
        "SELECT (COALESCE(ua.updated_at, ua.created_at) AT TIME ZONE 'UTC')::date AS date,
                ua.interaction_type::text AS type,
                COUNT(*)::bigint AS count
         FROM user_activities ua
         JOIN videos v ON v.id = ua.video_id
         WHERE v.uploader_id = $1 AND COALESCE(ua.updated_at, ua.created_at) >= $2
         GROUP BY date, type
         ORDER BY date, type",
    )
    .bind(auth.user_id)
    .bind(start_ts)
    .fetch_all(db)
    .await
    .unwrap_or_default();

    let mut by_date: HashMap<NaiveDate, (i64, i64)> = HashMap::new();
    let (mut period_views, mut period_likes) = (0_i64, 0_i64);
    for (date, kind, count) in activities {
        let entry = by_date.entry(date).or_insert((0, 0));
        match kind.as_str() {
            "view" => {
                entry.0 = count;
                period_views += count;
            }
            "like" => {
                entry.1 = count;
                period_likes += count;
            }
            _ => {}
        }
    }

    let time_series: Vec<Value> = (0..days)
        .map(|d| {
            let date = start_date + Duration::days(d);
            let (views, likes) = by_date.get(&date).copied().unwrap_or((0, 0));
            json!({
                "date": date.format("%b %-d").to_string(),
                "viewInteractions": views,
                "likeInteractions": likes,
            })
        })
        .collect();

    let top_videos = sqlx::query_as::<_, TopVideoRow>(
        "SELECT v.id, v.file_id, COALESCE(v.thumbnail_url, '') AS thumbnail_url, v.title,
                COALESCE(v.category, 'Other') AS category, COALESCE(v.views, 0) AS views,
                (SELECT COUNT(*) FROM user_activities ua WHERE ua.video_id = v.id AND ua.interaction_type = 'like') AS likes_count,
                (SELECT COUNT(*) FROM comments c WHERE c.video_id = v.id) AS comment_count,
                COALESCE(v.created_at, NOW()) AS created_at
         FROM videos v
         WHERE v.uploader_id = $1
         ORDER BY COALESCE(v.views, 0) DESC, v.id
         LIMIT 10",
    )
    .bind(auth.user_id)
    .fetch_all(db)
    .await
    .unwrap_or_default();

    let categories = sqlx::query_as::<_, (String, i64, i64)>(
        "SELECT COALESCE(category, 'Other') AS category, COUNT(*)::bigint AS videos, COALESCE(SUM(views), 0)::bigint AS views
         FROM videos WHERE uploader_id = $1
         GROUP BY COALESCE(category, 'Other')
         ORDER BY COALESCE(SUM(views), 0) DESC, COALESCE(category, 'Other')
         LIMIT 6",
    )
    .bind(auth.user_id)
    .fetch_all(db)
    .await
    .unwrap_or_default();

    let user = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT username, avatar FROM users WHERE id = $1",
    )
    .bind(auth.user_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    let Some((username, avatar)) = user else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to fetch creator");
    };

    let subscribers: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM subscriptions WHERE subscribed_to_id = $1",
    )
    .bind(auth.user_id)
    .fetch_one(db)
    .await
    .unwrap_or(0);

    let avg_views = if total_videos > 0 {
        total_views as f64 / total_videos as f64
    } else {
        0.0
    };
    let engagement_rate = if total_views > 0 {
        (total_likes + total_comments) as f64 / total_views as f64 * 100.0
    } else {
        0.0
    };

    let top_json: Vec<Value> = top_videos
        .into_iter()
        .map(|v| {
            let vid = v.id.to_string();
            json!({
                "_id": vid,
                "id": vid,
                "fileId": v.file_id,
                "thumbnailUrl": v.thumbnail_url,
                "title": v.title,
                "category": v.category,
                "views": v.views,
                "likesCount": v.likes_count,
                "commentCount": v.comment_count,
                "createdAt": v.created_at,
            })
        })
        .collect();

    let cat_json: Vec<Value> = categories
        .into_iter()
        .map(|(cat, vids, views)| json!({ "category": cat, "videos": vids, "views": views }))
        .collect();

    Json(json!({
        "lifetimeStats": {
            "views": total_views,
            "likes": total_likes,
            "comments": total_comments,
            "videos": total_videos,
            "subscribers": subscribers,
            "avgViewsPerVideo": avg_views,
            "overallEngagementRate": engagement_rate,
        },
        "total_views": total_views,
        "total_likes": total_likes,
        "total_comments": total_comments,
        "total_videos": total_videos,
        "user": {
            "id": auth.user_id.to_string(),
            "username": username,
            "avatar": avatar.unwrap_or_default(),
        },
        "period": days,
        "periodActivity": {
            "viewInteractions": period_views,
            "likeInteractions": period_likes,
        },
        "timeSeries": time_series,
        "topVideos": top_json,
        "categories": cat_json,
    }))
    .into_response()
}

/// `PUT /api/videos/bulk` & `PUT /api/creator/videos/bulk`
pub async fn bulk_update_visibility(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<BulkUpdateVisibilityRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let Some(ids) = parse_uuids(&req.video_ids) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    if !req.visibility.is_empty() {
        if !matches!(req.visibility.as_str(), "public" | "unlisted" | "private") {
            return json_msg(StatusCode::BAD_REQUEST, "Invalid visibility");
        }
        if sqlx::query(
            "UPDATE videos SET visibility = $1::video_visibility, updated_at = CURRENT_TIMESTAMP
             WHERE uploader_id = $2 AND id = ANY($3)",
        )
        .bind(&req.visibility)
        .bind(auth.user_id)
        .bind(&ids)
        .execute(db)
        .await
        .is_err()
        {
            return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to update videos");
        }
    }

    if let Some(is_adult) = req.is_adult
        && sqlx::query(
            "UPDATE videos SET is_adult = $1, updated_at = CURRENT_TIMESTAMP
             WHERE uploader_id = $2 AND id = ANY($3)",
        )
        .bind(is_adult)
        .bind(auth.user_id)
        .bind(&ids)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to update adult status",
        );
    }

    invalidate_feed_cache(&state.cache).await;
    Json(json!({ "message": "Videos updated successfully" })).into_response()
}

/// `PUT /api/videos/bulk-adult`, `PUT /api/creator/videos/bulk-adult`, `PUT /api/creator/videos/bulk/adult`
pub async fn bulk_update_adult(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<BulkUpdateAdultRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let Some(is_adult) = req.is_adult else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let Some(ids) = parse_uuids(&req.video_ids) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    if sqlx::query(
        "UPDATE videos SET is_adult = $1, updated_at = CURRENT_TIMESTAMP
         WHERE uploader_id = $2 AND id = ANY($3)",
    )
    .bind(is_adult)
    .bind(auth.user_id)
    .bind(&ids)
    .execute(db)
    .await
    .is_err()
    {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to update adult status",
        );
    }

    invalidate_feed_cache(&state.cache).await;
    Json(json!({ "message": "Videos adult rating updated successfully" })).into_response()
}

/// `DELETE /api/videos/bulk` & `DELETE /api/creator/videos/bulk`
/// (Streamtape remote deletion & Kafka lifecycle events join in Phase 4)
pub async fn bulk_delete_videos(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<BulkDeleteRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let Some(ids) = parse_uuids(&req.video_ids) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };
    if ids.is_empty() {
        return Json(json!({ "message": "No videos selected" })).into_response();
    }
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let rows = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, file_id FROM videos WHERE uploader_id = $1 AND id = ANY($2)",
    )
    .bind(auth.user_id)
    .bind(&ids)
    .fetch_all(db)
    .await;
    let Ok(videos) = rows else {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to query videos for deletion",
        );
    };

    for (vid, file_id) in &videos {
        if !file_id.trim().is_empty()
            && let Err(err) = delete_streamtape_file(file_id).await
        {
            tracing::warn!("[Streamtape] Warning: Failed to delete file {file_id}: {err}");
        }
        let vid_str = vid.to_string();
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
            let mut keys = vec![format!("thumbnail:{vid_str}"), format!("stream:{vid_str}")];
            if !file_id.is_empty() {
                keys.push(format!("thumbnail:{file_id}"));
                keys.push(format!("stream:{file_id}"));
            }
            let _: Result<(), _> = conn.del(keys).await;
        }
    }

    if sqlx::query("DELETE FROM videos WHERE uploader_id = $1 AND id = ANY($2)")
        .bind(auth.user_id)
        .bind(&ids)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to delete videos");
    }

    invalidate_feed_cache(&state.cache).await;
    Json(json!({ "message": "Videos deleted successfully from storage and database" }))
        .into_response()
}
