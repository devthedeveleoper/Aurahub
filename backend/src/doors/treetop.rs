//! Treetop door — administrator stats, moderation, user management, cache flush, and kill switches.

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, Utc};
use redis::AsyncCommands;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::FromRow;
use uuid::Uuid;

use crate::bouncer::AuthUser;
use crate::doors::json_msg;
use crate::heart::AppState;
use crate::lantern::VideoDocument;
use crate::owls::run_auto_refresh_cycle;
use crate::stream_buddy::delete_streamtape_file;
use crate::switches::{
    ALL_KILL_SWITCHES, SWITCH_FORAGER_PAUSED, is_kill_switch_active, set_kill_switch,
};
use crate::vault::{invalidate_feed_cache, page_limit};

#[derive(Debug, FromRow)]
struct AdminVideoRow {
    id: Uuid,
    file_id: String,
    title: String,
    description: Option<String>,
    thumbnail_url: Option<String>,
    category: Option<String>,
    visibility: Option<String>,
    uploader_id: Uuid,
    is_short: Option<bool>,
    is_adult: Option<bool>,
    views: Option<i32>,
    streamtape_status: Option<String>,
    last_refreshed_at: Option<DateTime<Utc>>,
    created_at: Option<DateTime<Utc>>,
    uploader_username: Option<String>,
    uploader_avatar: Option<String>,
}

#[derive(Debug, FromRow)]
struct AdminUserRow {
    id: Uuid,
    username: String,
    email: String,
    avatar: Option<String>,
    bio: Option<String>,
    show_adult_content: Option<bool>,
    is_admin: Option<bool>,
    created_at: Option<DateTime<Utc>>,
    video_count: i64,
    subscriber_count: i64,
}

#[derive(Debug, Deserialize)]
pub struct AdminListQuery {
    pub page: Option<i64>,
    pub limit: Option<i64>,
    pub q: Option<String>,
    pub adult: Option<String>,
    pub visibility: Option<String>,
    pub status: Option<String>,
    pub category: Option<String>,
    pub sort: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AdminUpdateVideoRequest {
    pub title: Option<String>,
    pub category: Option<String>,
    #[serde(rename = "isAdult")]
    pub is_adult: Option<bool>,
    pub visibility: Option<String>,
    #[serde(rename = "streamtapeStatus")]
    pub streamtape_status: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AdminRoleRequest {
    #[serde(rename = "isAdmin")]
    pub is_admin: bool,
}

#[derive(Debug, Deserialize)]
pub struct ToggleKillSwitchRequest {
    #[serde(default)]
    pub key: String,
    pub enabled: Option<bool>,
    pub is_active: Option<bool>,
    pub active: Option<bool>,
    pub value: Option<bool>,
}

/// Verifies against PostgreSQL that the caller is a real administrator.
async fn require_admin(state: &AppState, auth: &AuthUser) -> Result<(), Response> {
    let Some(db) = &state.db else {
        return Err(json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable"));
    };
    let is_admin = sqlx::query_scalar::<_, Option<bool>>("SELECT is_admin FROM users WHERE id = $1")
        .bind(auth.user_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    match is_admin {
        Some(Some(true)) => Ok(()),
        Some(_) => Err(json_msg(
            StatusCode::FORBIDDEN,
            "Administrator privileges required",
        )),
        None => Err(json_msg(
            StatusCode::FORBIDDEN,
            "User not found or access denied",
        )),
    }
}

/// `GET /api/admin/stats`
pub async fn stats(State(state): State<AppState>, auth: AuthUser) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let db = state.db.as_ref().unwrap();
    let cutoff_7d = Utc::now() - Duration::days(7);
    let cutoff_28d = Utc::now() - Duration::days(28);

    let users: (i64, i64, i64) = sqlx::query_as(
        "SELECT COUNT(*)::bigint,
                COUNT(*) FILTER (WHERE show_adult_content = true)::bigint,
                COUNT(*) FILTER (WHERE created_at >= $1)::bigint
         FROM users",
    )
    .bind(cutoff_7d)
    .fetch_one(db)
    .await
    .unwrap_or((0, 0, 0));

    let videos: (i64, i64, i64, i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT COUNT(*)::bigint,
                COUNT(*) FILTER (WHERE is_adult = false)::bigint,
                COUNT(*) FILTER (WHERE is_adult = true)::bigint,
                COUNT(*) FILTER (WHERE is_short = true)::bigint,
                COALESCE(SUM(views), 0)::bigint,
                COUNT(*) FILTER (WHERE streamtape_status = 'active')::bigint,
                COUNT(*) FILTER (WHERE streamtape_status = 'dead')::bigint,
                COUNT(*) FILTER (WHERE streamtape_status = 'pending')::bigint,
                COUNT(*) FILTER (WHERE last_refreshed_at < $1 OR last_refreshed_at IS NULL)::bigint
         FROM videos",
    )
    .bind(cutoff_28d)
    .fetch_one(db)
    .await
    .unwrap_or((0, 0, 0, 0, 0, 0, 0, 0, 0));

    let comments: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM comments")
        .fetch_one(db)
        .await
        .unwrap_or(0);
    let likes: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM user_activities WHERE interaction_type = 'like'",
    )
    .fetch_one(db)
    .await
    .unwrap_or(0);
    let playlists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM playlists")
        .fetch_one(db)
        .await
        .unwrap_or(0);

    Json(json!({
        "users": {
            "total": users.0,
            "adultEnabled": users.1,
            "recentSignups": users.2,
        },
        "videos": {
            "total": videos.0,
            "safe": videos.1,
            "adult": videos.2,
            "shorts": videos.3,
            "totalViews": videos.4,
        },
        "engagement": {
            "comments": comments,
            "likes": likes,
            "playlists": playlists,
        },
        "streamtape": {
            "active": videos.5,
            "dead": videos.6,
            "pending": videos.7,
            "needingRefresh": videos.8,
        },
        "system": {
            "opensearchEnabled": state.opensearch.is_some(),
            "cacheEnabled": state.cache.is_some(),
            "serverTime": Utc::now(),
        }
    }))
    .into_response()
}

/// `GET /api/admin/videos`
pub async fn list_videos(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<AdminListQuery>,
) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let db = state.db.as_ref().unwrap();
    let (page, limit) = page_limit(q.page, q.limit, 15, 100);
    let offset = (page - 1) * limit;

    let kw = q
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));
    let adult: Option<bool> = match q.adult.as_deref() {
        Some("true") => Some(true),
        Some("false") => Some(false),
        _ => None,
    };
    let visibility = q
        .visibility
        .as_deref()
        .filter(|v| !v.is_empty() && *v != "all");
    let status = q.status.as_deref().filter(|s| !s.is_empty() && *s != "all");
    let category = q
        .category
        .as_deref()
        .filter(|c| !c.is_empty() && *c != "All" && *c != "all");

    let order = match q.sort.as_deref().unwrap_or("newest") {
        "views" => "v.views DESC, v.created_at DESC",
        "oldest" => "v.created_at ASC",
        "needs_refresh" => "v.last_refreshed_at ASC NULLS FIRST, v.created_at DESC",
        _ => "v.created_at DESC",
    };

    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM videos v LEFT JOIN users u ON u.id = v.uploader_id
         WHERE ($1::text IS NULL OR v.title ILIKE $1 OR u.username ILIKE $1)
           AND ($2::bool IS NULL OR v.is_adult = $2)
           AND ($3::text IS NULL OR v.visibility::text = $3)
           AND ($4::text IS NULL OR v.streamtape_status::text = $4)
           AND ($5::text IS NULL OR v.category = $5)",
    )
    .bind(&kw)
    .bind(adult)
    .bind(visibility)
    .bind(status)
    .bind(category)
    .fetch_one(db)
    .await
    .unwrap_or(0);

    let sql = format!(
        "SELECT v.id, v.file_id, v.title, v.description, v.thumbnail_url, v.category,
                v.visibility::text AS visibility, v.uploader_id, v.is_short, v.is_adult, v.views,
                v.streamtape_status::text AS streamtape_status, v.last_refreshed_at, v.created_at,
                u.username AS uploader_username, u.avatar AS uploader_avatar
         FROM videos v
         LEFT JOIN users u ON u.id = v.uploader_id
         WHERE ($1::text IS NULL OR v.title ILIKE $1 OR u.username ILIKE $1)
           AND ($2::bool IS NULL OR v.is_adult = $2)
           AND ($3::text IS NULL OR v.visibility::text = $3)
           AND ($4::text IS NULL OR v.streamtape_status::text = $4)
           AND ($5::text IS NULL OR v.category = $5)
         ORDER BY {order}
         LIMIT $6 OFFSET $7"
    );

    let rows = sqlx::query_as::<_, AdminVideoRow>(&sql)
        .bind(&kw)
        .bind(adult)
        .bind(visibility)
        .bind(status)
        .bind(category)
        .bind(limit)
        .bind(offset)
        .fetch_all(db)
        .await;

    let Ok(list) = rows else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to query videos");
    };

    let videos: Vec<Value> = list
        .into_iter()
        .map(|v| {
            json!({
                "id": v.id.to_string(),
                "fileId": v.file_id,
                "title": v.title,
                "description": v.description.unwrap_or_default(),
                "thumbnailUrl": v.thumbnail_url.unwrap_or_default(),
                "category": v.category.unwrap_or_default(),
                "visibility": v.visibility.unwrap_or_else(|| "public".to_string()),
                "isShort": v.is_short.unwrap_or(false),
                "isAdult": v.is_adult.unwrap_or(false),
                "views": v.views.unwrap_or(0),
                "streamtapeStatus": v.streamtape_status.unwrap_or_else(|| "active".to_string()),
                "lastRefreshedAt": v.last_refreshed_at,
                "createdAt": v.created_at,
                "uploader": {
                    "id": v.uploader_id.to_string(),
                    "username": v.uploader_username.unwrap_or_default(),
                    "avatar": v.uploader_avatar.unwrap_or_default(),
                }
            })
        })
        .collect();

    Json(json!({
        "videos": videos,
        "total": total,
        "page": page,
        "limit": limit,
        "totalPages": (total + limit - 1) / limit,
    }))
    .into_response()
}

/// `PUT /api/admin/videos/:id`
pub async fn update_video(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
    payload: Result<Json<AdminUpdateVideoRequest>, JsonRejection>,
) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid request body");
    };
    let db = state.db.as_ref().unwrap();
    let parsed_uuid = Uuid::parse_str(&id_str).ok();

    let found = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, file_id FROM videos WHERE ($1::uuid IS NOT NULL AND id = $1) OR file_id = $2 LIMIT 1",
    )
    .bind(parsed_uuid)
    .bind(&id_str)
    .fetch_optional(db)
    .await;
    let Ok(Some((vid, file_id))) = found else {
        return json_msg(StatusCode::NOT_FOUND, "Video not found");
    };

    let title = req
        .title
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let category = req.category.map(|s| s.trim().to_string());
    let visibility = req
        .visibility
        .map(|s| s.trim().to_lowercase())
        .filter(|v| matches!(v.as_str(), "public" | "unlisted" | "private"));
    let st_status = req
        .streamtape_status
        .map(|s| s.trim().to_lowercase())
        .filter(|s| matches!(s.as_str(), "active" | "dead" | "pending"));

    let updated = sqlx::query_as::<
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
            Option<DateTime<Utc>>,
        ),
    >(
        "UPDATE videos SET
            title             = COALESCE($2, title),
            category          = COALESCE($3, category),
            is_adult          = COALESCE($4, is_adult),
            visibility        = COALESCE($5::video_visibility, visibility),
            streamtape_status = COALESCE($6::streamtape_status, streamtape_status),
            updated_at        = CURRENT_TIMESTAMP
         WHERE id = $1
         RETURNING id, file_id, title, description, category, tags, thumbnail_url, views,
                   is_short, is_adult, visibility::text, uploader_id, created_at",
    )
    .bind(vid)
    .bind(title)
    .bind(category)
    .bind(req.is_adult)
    .bind(visibility)
    .bind(st_status)
    .fetch_one(db)
    .await;

    let Ok(u) = updated else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to update video");
    };

    if let Some(os) = &state.opensearch {
        let _ = os
            .index_video(&VideoDocument {
                id: u.0.to_string(),
                file_id: u.1.clone(),
                title: u.2,
                description: u.3.unwrap_or_default(),
                category: u.4.unwrap_or_default(),
                tags: u.5.unwrap_or_default(),
                thumbnail_url: u.6.unwrap_or_default(),
                views: u.7.unwrap_or(0),
                is_short: u.8.unwrap_or(false),
                is_adult: u.9.unwrap_or(false),
                visibility: u.10.unwrap_or_else(|| "public".to_string()),
                uploader_id: u.11.to_string(),
                uploader_username: String::new(),
                created_at: u.12,
            })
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

    Json(json!({
        "message": "Video updated successfully",
        "id": u.0.to_string(),
        "isAdult": u.9.unwrap_or(false),
    }))
    .into_response()
}

/// `DELETE /api/admin/videos/:id` (Streamtape remote deletion joins in Phase 4)
pub async fn delete_video(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let db = state.db.as_ref().unwrap();
    let parsed_uuid = Uuid::parse_str(&id_str).ok();

    let found = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, file_id FROM videos WHERE ($1::uuid IS NOT NULL AND id = $1) OR file_id = $2 LIMIT 1",
    )
    .bind(parsed_uuid)
    .bind(&id_str)
    .fetch_optional(db)
    .await;
    let Ok(Some((vid, file_id))) = found else {
        return json_msg(StatusCode::NOT_FOUND, "Video not found");
    };

    if !file_id.is_empty() {
        let fid = file_id.clone();
        tokio::spawn(async move {
            let _ = delete_streamtape_file(&fid).await;
        });
    }
    if let Some(os) = &state.opensearch {
        let _ = os.delete_video(&vid.to_string()).await;
    }
    if sqlx::query("DELETE FROM videos WHERE id = $1")
        .bind(vid)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to delete video");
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

/// `GET /api/admin/users`
pub async fn list_users(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<AdminListQuery>,
) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let db = state.db.as_ref().unwrap();
    let (page, limit) = page_limit(q.page, q.limit, 20, 100);
    let offset = (page - 1) * limit;
    let kw = q
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM users WHERE ($1::text IS NULL OR username ILIKE $1 OR email ILIKE $1)",
    )
    .bind(&kw)
    .fetch_one(db)
    .await
    .unwrap_or(0);

    let rows = sqlx::query_as::<_, AdminUserRow>(
        "SELECT u.id, u.username, u.email, u.avatar, u.bio, u.show_adult_content, u.is_admin, u.created_at,
                (SELECT COUNT(*) FROM videos v WHERE v.uploader_id = u.id)::bigint AS video_count,
                (SELECT COUNT(*) FROM subscriptions s WHERE s.subscribed_to_id = u.id)::bigint AS subscriber_count
         FROM users u
         WHERE ($1::text IS NULL OR u.username ILIKE $1 OR u.email ILIKE $1)
         ORDER BY u.created_at DESC
         LIMIT $2 OFFSET $3",
    )
    .bind(&kw)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await;

    let Ok(list) = rows else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to query users");
    };

    let users: Vec<Value> = list
        .into_iter()
        .map(|u| {
            json!({
                "id": u.id.to_string(),
                "username": u.username,
                "email": u.email,
                "avatar": u.avatar.unwrap_or_default(),
                "bio": u.bio.unwrap_or_default(),
                "showAdultContent": u.show_adult_content.unwrap_or(false),
                "isAdmin": u.is_admin.unwrap_or(false),
                "createdAt": u.created_at,
                "videoCount": u.video_count,
                "subscriberCount": u.subscriber_count,
            })
        })
        .collect();

    Json(json!({
        "users": users,
        "total": total,
        "page": page,
        "limit": limit,
        "totalPages": (total + limit - 1) / limit,
    }))
    .into_response()
}

/// `PUT /api/admin/users/:id/role`
pub async fn update_user_role(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
    payload: Result<Json<AdminRoleRequest>, JsonRejection>,
) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let Ok(uid) = Uuid::parse_str(&id_str) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid user ID");
    };
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid request body");
    };
    let db = state.db.as_ref().unwrap();
    if sqlx::query("UPDATE users SET is_admin = $1, updated_at = CURRENT_TIMESTAMP WHERE id = $2")
        .bind(req.is_admin)
        .bind(uid)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to update user role",
        );
    }
    Json(json!({
        "message": "User admin status updated successfully",
        "id": id_str,
        "isAdmin": req.is_admin,
    }))
    .into_response()
}

/// `DELETE /api/admin/users/:id`
pub async fn delete_user(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let Ok(uid) = Uuid::parse_str(&id_str) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid user ID");
    };
    if uid == auth.user_id {
        return json_msg(
            StatusCode::BAD_REQUEST,
            "Cannot delete your own administrator account",
        );
    }
    let db = state.db.as_ref().unwrap();
    let user_videos: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT id, file_id FROM videos WHERE uploader_id = $1")
            .bind(uid)
            .fetch_all(db)
            .await
            .unwrap_or_default();

    if sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(uid)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to delete user");
    }

    for (vid, file_id) in user_videos {
        let vid_str = vid.to_string();
        if let Some(os) = &state.opensearch {
            let _ = os.delete_video(&vid_str).await;
        }
        if !file_id.trim().is_empty() {
            let fid = file_id.clone();
            tokio::spawn(async move {
                let _ = delete_streamtape_file(&fid).await;
            });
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
    invalidate_feed_cache(&state.cache).await;

    Json(json!({ "message": "User deleted successfully" })).into_response()
}

/// `POST /api/admin/actions/flush-cache`
pub async fn flush_cache(State(state): State<AppState>, auth: AuthUser) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let Some(cache) = &state.cache else {
        return json_msg(StatusCode::BAD_REQUEST, "Redis cache is not configured");
    };
    let mut conn = cache.clone();
    if let Err(err) = redis::cmd("FLUSHDB").query_async::<String>(&mut conn).await {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("Failed to flush cache: {err}"),
        );
    }
    Json(json!({ "message": "Cache flushed successfully" })).into_response()
}

#[derive(Debug, Deserialize)]
pub struct RefreshCycleQuery {
    pub days: Option<u64>,
    pub limit: Option<i64>,
}

/// `POST /api/admin/actions/refresh-cycle`
pub async fn trigger_refresh_cycle(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<RefreshCycleQuery>,
) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let days = q.days.filter(|&d| d > 0).unwrap_or(28);
    let limit = q.limit.filter(|&l| l > 0).unwrap_or(25);
    tracing::info!("[Admin] Manual re-upload cycle triggered (older than {days} days, limit {limit})");
    match run_auto_refresh_cycle(&state, std::time::Duration::from_secs(days * 86_400), limit).await {
        Ok(refreshed) => Json(json!({
            "message": format!("Auto-refresh cycle completed. {refreshed} video(s) processed."),
            "refreshed": refreshed,
            "days": days,
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "message": format!("Error running refresh cycle: {err}"),
                "refreshed": 0,
            })),
        )
            .into_response(),
    }
}

/// `GET /api/admin/kill-switches`
pub async fn get_kill_switches(State(state): State<AppState>, auth: AuthUser) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let db = state.db.as_ref().unwrap();
    let rows = sqlx::query_as::<_, (String, String, Option<DateTime<Utc>>, Option<Uuid>)>(
        "SELECT key, value, updated_at, updated_by FROM system_settings",
    )
    .fetch_all(db)
    .await
    .unwrap_or_default();

    let mut switches = Map::new();
    let mut top = Map::new();

    for key in ALL_KILL_SWITCHES {
        let entry = rows.iter().find(|r| r.0 == key);
        let (enabled, updated_at, updated_by) = match entry {
            Some((_, val, ts, by)) => (
                val == "true" || val == "1",
                *ts,
                by.map(|u| u.to_string()).unwrap_or_default(),
            ),
            None => (is_kill_switch_active(&state, key).await, None, String::new()),
        };
        let obj = json!({
            "key": key,
            "enabled": enabled,
            "is_active": enabled,
            "isActive": enabled,
            "updatedAt": updated_at,
            "updated_at": updated_at,
            "updatedBy": updated_by,
            "updated_by": updated_by,
        });
        switches.insert(key.to_string(), obj.clone());
        top.insert(key.to_string(), obj);
    }

    top.insert("switches".to_string(), Value::Object(switches));
    Json(Value::Object(top)).into_response()
}

/// `POST /api/admin/kill-switches`
pub async fn toggle_kill_switch(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<ToggleKillSwitchRequest>, JsonRejection>,
) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid request payload");
    };
    let key = req.key.trim();
    if !ALL_KILL_SWITCHES.contains(&key) {
        return json_msg(
            StatusCode::BAD_REQUEST,
            &format!("Invalid kill switch identifier: {key}"),
        );
    }

    let enabled = req
        .enabled
        .or(req.is_active)
        .or(req.active)
        .or(req.value)
        .unwrap_or(false);

    if let Err(err) = set_kill_switch(&state, key, enabled, auth.user_id).await {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("Failed to update kill switch state: {err}"),
        );
    }

    Json(json!({
        "message": "Kill switch updated successfully.",
        "key": key,
        "enabled": enabled,
        "is_active": enabled,
        "isActive": enabled,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct WipeAllRequest {
    #[serde(default)]
    pub confirm: String,
    #[serde(rename = "keepAdmins", default = "default_true")]
    pub keep_admins: bool,
}

fn default_true() -> bool {
    true
}

/// `POST /api/admin/actions/wipe-all` — erases data from Kafka, PostgreSQL, OpenSearch, and Valkey.
/// Schemas, index mappings, and Kafka topics stay intact. Requires `{"confirm": "WIPE_ALL_DATA"}`.
pub async fn wipe_all_data(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<WipeAllRequest>, JsonRejection>,
) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid request body");
    };
    if req.confirm.trim() != "WIPE_ALL_DATA" {
        return json_msg(
            StatusCode::BAD_REQUEST,
            "Confirmation phrase must be exactly WIPE_ALL_DATA",
        );
    }

    tracing::warn!(
        "[Admin] WIPE_ALL_DATA triggered by admin {} (keepAdmins={})",
        auth.user_id,
        req.keep_admins
    );

    // 1. Kafka first so workers do not replay stale events into freshly wiped stores.
    let kafka_report = match &state.courier {
        Some(courier) => match courier.wipe_all_records().await {
            Ok(cleared) => json!({ "status": "ok", "partitionsCleared": cleared }),
            Err(err) => json!({ "status": "error", "error": err }),
        },
        None => json!({ "status": "disabled" }),
    };

    // 2. PostgreSQL (single transaction; keeps schema and resets kill switches to false).
    let postgres_report = match &state.db {
        Some(db) => {
            let result: Result<(), sqlx::Error> = async {
                let mut tx = db.begin().await?;
                sqlx::query(
                    "TRUNCATE TABLE comments, notifications, playlist_videos, playlists, subscriptions, user_activities, videos, watch_history, watch_later RESTART IDENTITY CASCADE",
                )
                .execute(&mut *tx)
                .await?;

                if req.keep_admins {
                    sqlx::query("DELETE FROM users WHERE COALESCE(is_admin, false) = false")
                        .execute(&mut *tx)
                        .await?;
                } else {
                    sqlx::query("TRUNCATE TABLE users RESTART IDENTITY CASCADE")
                        .execute(&mut *tx)
                        .await?;
                }

                sqlx::query(
                    "INSERT INTO system_settings (key, value, updated_at, updated_by) VALUES
                        ('maintenance_mode', 'false', CURRENT_TIMESTAMP, NULL),
                        ('freeze_uploads', 'false', CURRENT_TIMESTAMP, NULL),
                        ('freeze_registration', 'false', CURRENT_TIMESTAMP, NULL),
                        ('freeze_comments', 'false', CURRENT_TIMESTAMP, NULL),
                        ('freeze_streaming', 'false', CURRENT_TIMESTAMP, NULL)
                     ON CONFLICT (key) DO UPDATE SET
                        value = 'false',
                        updated_at = CURRENT_TIMESTAMP,
                        updated_by = NULL",
                )
                .execute(&mut *tx)
                .await?;

                tx.commit().await?;
                Ok(())
            }
            .await;

            match result {
                Ok(()) => json!({ "status": "ok", "keepAdmins": req.keep_admins }),
                Err(err) => json!({ "status": "error", "error": err.to_string() }),
            }
        }
        None => json!({ "status": "disabled" }),
    };

    // 3. OpenSearch (keeps index settings and edge-ngram mappings).
    let opensearch_report = match &state.opensearch {
        Some(os) => match os.wipe_all_docs().await {
            Ok(deleted) => json!({ "status": "ok", "docsDeleted": deleted }),
            Err(err) => json!({ "status": "error", "error": err }),
        },
        None => json!({ "status": "disabled" }),
    };

    // 4. Valkey.
    let valkey_report = match &state.cache {
        Some(cache) => {
            let mut conn = cache.clone();
            match redis::cmd("FLUSHALL").query_async::<String>(&mut conn).await {
                Ok(_) => json!({ "status": "ok" }),
                Err(err) => json!({ "status": "error", "error": err.to_string() }),
            }
        }
        None => json!({ "status": "disabled" }),
    };

    let has_error = [&kafka_report, &postgres_report, &opensearch_report, &valkey_report]
        .iter()
        .any(|r| r["status"] == "error");

    let status = if has_error {
        StatusCode::MULTI_STATUS
    } else {
        StatusCode::OK
    };

    (
        status,
        Json(json!({
            "message": if has_error {
                "Wipe completed with partial errors."
            } else {
                "All data wiped cleanly across all services."
            },
            "keepAdmins": req.keep_admins,
            "services": {
                "kafka": kafka_report,
                "postgres": postgres_report,
                "opensearch": opensearch_report,
                "valkey": valkey_report,
            }
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
pub struct ForagerPauseRequest {
    pub paused: bool,
}

/// `GET /api/admin/forager` — live status, progress, and last cycle counts (no titles/URLs/IDs).
pub async fn forager_status(State(state): State<AppState>, auth: AuthUser) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let paused = is_kill_switch_active(&state, SWITCH_FORAGER_PAUSED).await;
    Json(state.forager.snapshot(paused)).into_response()
}

/// `POST /api/admin/forager/run` — triggers an immediate Forager sync cycle.
pub async fn forager_run(State(state): State<AppState>, auth: AuthUser) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    if is_kill_switch_active(&state, SWITCH_FORAGER_PAUSED).await {
        return json_msg(
            StatusCode::CONFLICT,
            "Forager is paused. Resume it before triggering a sync cycle.",
        );
    }
    match state.forager.trigger_now() {
        Ok(()) => (
            StatusCode::ACCEPTED,
            Json(json!({
                "message": "Forager sync cycle triggered.",
                "status": state.forager.snapshot(false),
            })),
        )
            .into_response(),
        Err(msg) => json_msg(StatusCode::CONFLICT, msg),
    }
}

/// `POST /api/admin/forager/stop` — requests graceful stop of the active Forager cycle.
pub async fn forager_stop(State(state): State<AppState>, auth: AuthUser) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let stopping = state.forager.request_stop();
    let paused = is_kill_switch_active(&state, SWITCH_FORAGER_PAUSED).await;
    Json(json!({
        "message": if stopping {
            "Stop requested for the active Forager cycle."
        } else {
            "No active Forager cycle is running."
        },
        "stopping": stopping,
        "status": state.forager.snapshot(paused),
    }))
    .into_response()
}

/// `POST /api/admin/forager/pause` — pauses or resumes scheduled Forager cycles (persisted).
pub async fn forager_pause(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<ForagerPauseRequest>, JsonRejection>,
) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid request body");
    };
    if let Err(err) = set_kill_switch(&state, SWITCH_FORAGER_PAUSED, req.paused, auth.user_id).await {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("Failed to update Forager pause state: {err}"),
        );
    }
    if req.paused {
        state.forager.request_stop();
    }
    Json(json!({
        "message": if req.paused {
            "Forager paused."
        } else {
            "Forager resumed."
        },
        "status": state.forager.snapshot(req.paused),
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct TmdbBackfillQuery {
    pub limit: Option<i64>,
    pub force: Option<bool>,
}

/// `GET /api/admin/tmdb/status`
pub async fn tmdb_status(State(state): State<AppState>, auth: AuthUser) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let video_counts: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
            COUNT(*),
            COUNT(*) FILTER (WHERE tmdb_status = 'matched'),
            COUNT(*) FILTER (WHERE tmdb_status = 'pending'),
            COUNT(*) FILTER (WHERE tmdb_status = 'not_found')
         FROM videos
         WHERE is_short = false AND COALESCE(is_adult, false) = false",
    )
    .fetch_one(db)
    .await
    .unwrap_or((0, 0, 0, 0));

    let playlist_counts: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
            COUNT(*),
            COUNT(*) FILTER (WHERE tmdb_status = 'matched'),
            COUNT(*) FILTER (WHERE tmdb_status = 'pending'),
            COUNT(*) FILTER (WHERE tmdb_status = 'not_found')
         FROM playlists
         WHERE NOT EXISTS (
             SELECT 1 FROM playlist_videos pv
             JOIN videos v ON v.id = pv.video_id
             WHERE pv.playlist_id = playlists.id AND COALESCE(v.is_adult, false) = true
         )",
    )
    .fetch_one(db)
    .await
    .unwrap_or((0, 0, 0, 0));

    Json(json!({
        "configured": state.config.tmdb_configured(),
        "credentialMode": state.config.tmdb_credential_mode(),
        "videos": {
            "total": video_counts.0,
            "matched": video_counts.1,
            "pending": video_counts.2,
            "notFound": video_counts.3,
        },
        "playlists": {
            "total": playlist_counts.0,
            "matched": playlist_counts.1,
            "pending": playlist_counts.2,
            "notFound": playlist_counts.3,
        }
    }))
    .into_response()
}

/// `POST /api/admin/actions/tmdb-backfill?limit=25&force=false`
pub async fn trigger_tmdb_backfill(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<TmdbBackfillQuery>,
) -> Response {
    if let Err(resp) = require_admin(&state, &auth).await {
        return resp;
    }
    let limit = q.limit.unwrap_or(25).clamp(1, 100);
    let force = q.force.unwrap_or(false);
    match crate::tmdb::run_backfill(&state, limit, force).await {
        Ok(summary) => Json(json!({
            "message": if summary.rate_limited {
                "TMDB backfill stopped early due to rate limiting."
            } else {
                "TMDB backfill finished."
            },
            "summary": summary,
        }))
        .into_response(),
        Err(err) => json_msg(StatusCode::BAD_REQUEST, &err),
    }
}
