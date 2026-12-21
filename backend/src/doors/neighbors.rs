//! Neighbors door — user profiles, subscriptions, settings, watch history, and watch later.

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use sqlx::FromRow;
use uuid::Uuid;

use crate::bouncer::{AuthUser, OptionalAuthUser};
use crate::doors::json_msg;
use crate::heart::AppState;

const BCRYPT_COST: u32 = 10;

#[derive(Debug, FromRow)]
struct UserRow {
    id: Uuid,
    email: String,
    username: String,
    avatar: Option<String>,
    banner: Option<String>,
    bio: Option<String>,
    show_adult_content: Option<bool>,
    is_admin: Option<bool>,
    created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, FromRow)]
struct MiniVideoRow {
    id: Uuid,
    file_id: String,
    title: String,
    description: Option<String>,
    thumbnail_url: Option<String>,
    category: Option<String>,
    views: Option<i32>,
    is_short: Option<bool>,
    created_at: Option<DateTime<Utc>>,
    activity_at: Option<DateTime<Utc>>,
    uploader_id: Uuid,
    uploader_username: Option<String>,
    uploader_avatar: Option<String>,
}

#[derive(Debug, FromRow)]
struct ProfileVideoRow {
    id: Uuid,
    file_id: String,
    title: String,
    description: Option<String>,
    thumbnail_url: Option<String>,
    category: Option<String>,
    views: Option<i32>,
    is_short: Option<bool>,
    created_at: Option<DateTime<Utc>>,
    likes_count: i64,
    comment_count: i64,
}

#[derive(Debug, Deserialize)]
pub struct UpdateUserRequest {
    #[serde(default)]
    pub avatar: String,
    #[serde(default)]
    pub banner: String,
    #[serde(default)]
    pub bio: String,
}

#[derive(Debug, Deserialize)]
pub struct FullProfileUpdateRequest {
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub email: String,
    #[serde(default, rename = "currentPassword")]
    pub current_password: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub avatar: String,
    pub bio: Option<String>,
    #[serde(default)]
    pub banner: String,
    #[serde(rename = "showAdultContent")]
    pub show_adult_content: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct ProfileQuery {
    pub page: Option<i64>,
    pub limit: Option<i64>,
    pub adult: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct VideoIdQuery {
    #[serde(rename = "videoId")]
    pub video_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct WatchLaterBody {
    #[serde(default, rename = "videoId")]
    pub video_id: String,
    #[serde(default)]
    pub action: String,
}

async fn find_user_by_identifier(db: &sqlx::PgPool, identifier: &str) -> Result<Option<UserRow>, sqlx::Error> {
    if let Ok(uid) = Uuid::parse_str(identifier) {
        sqlx::query_as::<_, UserRow>(
            "SELECT id, email, username, avatar, banner, bio, show_adult_content, is_admin, created_at FROM users WHERE id = $1",
        )
        .bind(uid)
        .fetch_optional(db)
        .await
    } else {
        sqlx::query_as::<_, UserRow>(
            "SELECT id, email, username, avatar, banner, bio, show_adult_content, is_admin, created_at FROM users WHERE username = $1",
        )
        .bind(identifier)
        .fetch_optional(db)
        .await
    }
}

/// `GET /api/users/:id`
pub async fn get_user(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    match find_user_by_identifier(db, &id).await {
        Ok(Some(u)) => Json(json!({
            "id": u.id.to_string(),
            "username": u.username,
            "avatar": u.avatar.unwrap_or_default(),
            "banner": u.banner.unwrap_or_default(),
            "bio": u.bio.unwrap_or_default(),
        }))
        .into_response(),
        _ => json_msg(StatusCode::NOT_FOUND, "User not found"),
    }
}

/// `POST /api/users/:identifier/subscribe`
pub async fn toggle_subscription(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(identifier): Path<String>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let target = match find_user_by_identifier(db, &identifier).await {
        Ok(Some(u)) => u,
        _ => return json_msg(StatusCode::NOT_FOUND, "User not found"),
    };
    if target.id == auth.user_id {
        return json_msg(StatusCode::BAD_REQUEST, "You cannot subscribe to yourself");
    }

    let already: bool = match sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM subscriptions WHERE subscriber_id = $1 AND subscribed_to_id = $2)",
    )
    .bind(auth.user_id)
    .bind(target.id)
    .fetch_one(db)
    .await
    {
        Ok(v) => v,
        Err(_) => return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to check subscription"),
    };

    let res = if already {
        sqlx::query("DELETE FROM subscriptions WHERE subscriber_id = $1 AND subscribed_to_id = $2")
            .bind(auth.user_id)
            .bind(target.id)
            .execute(db)
            .await
    } else {
        sqlx::query(
            "INSERT INTO subscriptions (subscriber_id, subscribed_to_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(auth.user_id)
        .bind(target.id)
        .execute(db)
        .await
    };
    if res.is_err() {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to update subscription");
    }

    let count: i64 = match sqlx::query_scalar(
        "SELECT COUNT(*) FROM subscriptions WHERE subscribed_to_id = $1",
    )
    .bind(target.id)
    .fetch_one(db)
    .await
    {
        Ok(c) => c,
        Err(_) => return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to count subscribers"),
    };

    Json(json!({
        "isSubscribed": !already,
        "subscriberCount": count,
    }))
    .into_response()
}

/// `PUT /api/users/me`
pub async fn update_user(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<UpdateUserRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let updated = sqlx::query_as::<_, UserRow>(
        "UPDATE users SET
            avatar = CASE WHEN $2 <> '' THEN $2 ELSE avatar END,
            banner = CASE WHEN $3 <> '' THEN $3 ELSE banner END,
            bio    = CASE WHEN $4 <> '' THEN $4 ELSE bio END,
            updated_at = CURRENT_TIMESTAMP
         WHERE id = $1
         RETURNING id, email, username, avatar, banner, bio, show_adult_content, is_admin, created_at",
    )
    .bind(auth.user_id)
    .bind(&req.avatar)
    .bind(&req.banner)
    .bind(&req.bio)
    .fetch_one(db)
    .await;

    match updated {
        Ok(u) => Json(json!({
            "id": u.id.to_string(),
            "username": u.username,
            "avatar": u.avatar.unwrap_or_default(),
            "banner": u.banner.unwrap_or_default(),
            "bio": u.bio.unwrap_or_default(),
        }))
        .into_response(),
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to update profile"),
    }
}

/// `GET /api/users/profile/:identifier`
pub async fn get_profile(
    State(state): State<AppState>,
    OptionalAuthUser(viewer): OptionalAuthUser,
    Path(identifier): Path<String>,
    Query(q): Query<ProfileQuery>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let user = match sqlx::query_as::<_, UserRow>(
        "SELECT id, email, username, avatar, banner, bio, show_adult_content, is_admin, created_at FROM users WHERE username = $1",
    )
    .bind(&identifier)
    .fetch_optional(db)
    .await
    {
        Ok(Some(u)) => u,
        _ => return json_msg(StatusCode::NOT_FOUND, "User not found"),
    };

    let subscriber_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM subscriptions WHERE subscribed_to_id = $1",
    )
    .bind(user.id)
    .fetch_one(db)
    .await
    .unwrap_or(0);

    let is_subscribed = if let Some(v) = viewer {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM subscriptions WHERE subscriber_id = $1 AND subscribed_to_id = $2)",
        )
        .bind(v.user_id)
        .bind(user.id)
        .fetch_one(db)
        .await
        .unwrap_or(false)
    } else {
        false
    };

    let page = q.page.unwrap_or(1).max(1);
    let mut limit = q.limit.unwrap_or(10);
    if limit <= 0 || limit > 100 {
        limit = 10;
    }
    let offset = (page - 1) * limit;
    let show_adult = q.adult.as_deref() == Some("true");

    let videos = match sqlx::query_as::<_, ProfileVideoRow>(
        "SELECT v.id, v.file_id, v.title, v.description, v.thumbnail_url, v.category,
                v.views, v.is_short, v.created_at,
                (SELECT COUNT(*) FROM user_activities ua WHERE ua.video_id = v.id AND ua.interaction_type = 'like') AS likes_count,
                (SELECT COUNT(*) FROM comments c WHERE c.video_id = v.id) AS comment_count
         FROM videos v
         WHERE v.uploader_id = $1 AND v.visibility = 'public' AND v.is_adult = $2
         ORDER BY v.created_at DESC
         LIMIT $3 OFFSET $4",
    )
    .bind(user.id)
    .bind(show_adult)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await
    {
        Ok(rows) => rows,
        Err(_) => return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to fetch user videos"),
    };

    let has_more = videos.len() as i64 == limit;
    let avatar_str = user.avatar.clone().unwrap_or_default();
    let user_id_str = user.id.to_string();
    let video_results: Vec<_> = videos
        .into_iter()
        .map(|v| {
            let vid = v.id.to_string();
            json!({
                "_id": vid,
                "id": vid,
                "fileId": v.file_id,
                "title": v.title,
                "description": v.description.unwrap_or_default(),
                "thumbnailUrl": v.thumbnail_url.unwrap_or_default(),
                "category": v.category.unwrap_or_default(),
                "views": v.views.unwrap_or(0),
                "likesCount": v.likes_count,
                "commentCount": v.comment_count,
                "isShort": v.is_short.unwrap_or(false),
                "createdAt": v.created_at,
                "uploader": {
                    "_id": user_id_str,
                    "username": user.username,
                    "avatar": avatar_str,
                }
            })
        })
        .collect();

    Json(json!({
        "user": {
            "id": user_id_str,
            "username": user.username,
            "avatar": avatar_str,
            "bio": user.bio.unwrap_or_default(),
            "banner": user.banner.unwrap_or_default(),
            "joined": user.created_at,
            "subscriberCount": subscriber_count,
            "isSubscribed": is_subscribed,
        },
        "videos": video_results,
        "currentPage": page,
        "hasMore": has_more,
    }))
    .into_response()
}

/// `PUT /api/users/profile`, `/api/users/security`, `/api/user/profile`, `/api/user/security`
pub async fn update_profile(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<FullProfileUpdateRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let new_username = if !req.username.is_empty() {
        let used: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM users WHERE username = $1 AND id <> $2)",
        )
        .bind(&req.username)
        .bind(auth.user_id)
        .fetch_one(db)
        .await
        .unwrap_or(false);
        if used {
            return json_msg(StatusCode::CONFLICT, "An account with this username already exists.");
        }
        Some(req.username)
    } else {
        None
    };

    let new_email = if !req.email.is_empty() {
        let email = req.email.trim().to_lowercase();
        let used: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM users WHERE email = $1 AND id <> $2)",
        )
        .bind(&email)
        .bind(auth.user_id)
        .fetch_one(db)
        .await
        .unwrap_or(false);
        if used {
            return json_msg(StatusCode::CONFLICT, "An account with this email already exists.");
        }
        Some(email)
    } else {
        None
    };

    let new_password = if !req.password.is_empty() {
        if req.password.len() < 8 || req.password.len() > 72 {
            return json_msg(
                StatusCode::BAD_REQUEST,
                "New password must be between 8 and 72 characters",
            );
        }
        let current_hash: Option<String> =
            sqlx::query_scalar("SELECT password FROM users WHERE id = $1")
                .bind(auth.user_id)
                .fetch_optional(db)
                .await
                .ok()
                .flatten();
        let Some(current_hash) = current_hash else {
            return json_msg(StatusCode::NOT_FOUND, "User not found");
        };
        if req.current_password.trim().is_empty() {
            return json_msg(
                StatusCode::BAD_REQUEST,
                "Current password is required to change password",
            );
        }
        let cur = req.current_password;
        let ok = tokio::task::spawn_blocking(move || bcrypt::verify(cur, &current_hash).unwrap_or(false))
            .await
            .unwrap_or(false);
        if !ok {
            return json_msg(StatusCode::UNAUTHORIZED, "Incorrect current password");
        }
        let pw = req.password;
        match tokio::task::spawn_blocking(move || bcrypt::hash(pw, BCRYPT_COST)).await {
            Ok(Ok(h)) => Some(h),
            _ => return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to update password"),
        }
    } else {
        None
    };

    let avatar = (!req.avatar.is_empty()).then_some(req.avatar);
    let banner = (!req.banner.is_empty()).then_some(req.banner);

    let updated = sqlx::query_as::<_, UserRow>(
        "UPDATE users SET
            username           = COALESCE($2, username),
            email              = COALESCE($3, email),
            password           = COALESCE($4, password),
            avatar             = COALESCE($5, avatar),
            bio                = COALESCE($6, bio),
            banner             = COALESCE($7, banner),
            show_adult_content = COALESCE($8, show_adult_content),
            updated_at         = CURRENT_TIMESTAMP
         WHERE id = $1
         RETURNING id, email, username, avatar, banner, bio, show_adult_content, is_admin, created_at",
    )
    .bind(auth.user_id)
    .bind(new_username)
    .bind(new_email)
    .bind(new_password)
    .bind(avatar)
    .bind(req.bio)
    .bind(banner)
    .bind(req.show_adult_content)
    .fetch_one(db)
    .await;

    match updated {
        Ok(u) => Json(json!({
            "id": u.id.to_string(),
            "username": u.username,
            "email": u.email,
            "avatar": u.avatar.unwrap_or_default(),
            "banner": u.banner.unwrap_or_default(),
            "bio": u.bio.unwrap_or_default(),
            "showAdultContent": u.show_adult_content.unwrap_or(false),
            "isAdmin": u.is_admin.unwrap_or(false),
        }))
        .into_response(),
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to update profile"),
    }
}

/// `GET /api/user/history`
pub async fn get_watch_history(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<ProfileQuery>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let page = q.page.unwrap_or(1).max(1);
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let offset = (page - 1) * limit;

    let rows = sqlx::query_as::<_, MiniVideoRow>(
        "SELECT v.id, v.file_id, v.title, v.description, v.thumbnail_url, v.category,
                v.views, v.is_short, v.created_at, wh.updated_at AS activity_at,
                v.uploader_id, u.username AS uploader_username, u.avatar AS uploader_avatar
         FROM watch_history wh
         JOIN videos v ON v.id = wh.video_id
         LEFT JOIN users u ON u.id = v.uploader_id
         WHERE wh.user_id = $1
         ORDER BY wh.updated_at DESC
         LIMIT $2 OFFSET $3",
    )
    .bind(auth.user_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await;

    match rows {
        Ok(list) => {
            let videos: Vec<_> = list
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
                        "createdAt": v.created_at,
                        "watchedAt": v.activity_at,
                        "uploader_username": uname,
                        "uploader_avatar": avatar,
                        "uploader": {
                            "id": v.uploader_id.to_string(),
                            "username": uname,
                            "avatar": avatar,
                        },
                    })
                })
                .collect();
            Json(json!({ "videos": videos })).into_response()
        }
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to fetch history"),
    }
}

/// `DELETE /api/user/history`
pub async fn delete_watch_history(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<VideoIdQuery>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let video_id = q.video_id.unwrap_or_default();
    if video_id.is_empty() {
        if sqlx::query("DELETE FROM watch_history WHERE user_id = $1")
            .bind(auth.user_id)
            .execute(db)
            .await
            .is_err()
        {
            return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to clear history");
        }
        return Json(json!({ "message": "Watch history cleared" })).into_response();
    }

    let Ok(vid) = Uuid::parse_str(&video_id) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };
    if sqlx::query("DELETE FROM watch_history WHERE user_id = $1 AND video_id = $2")
        .bind(auth.user_id)
        .bind(vid)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to remove video from history",
        );
    }
    Json(json!({ "message": "Video removed from history" })).into_response()
}

/// `GET /api/user/watch-later`
pub async fn get_watch_later(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<ProfileQuery>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let page = q.page.unwrap_or(1).max(1);
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let offset = (page - 1) * limit;

    let rows = sqlx::query_as::<_, MiniVideoRow>(
        "SELECT v.id, v.file_id, v.title, v.description, v.thumbnail_url, v.category,
                v.views, v.is_short, v.created_at, wl.created_at AS activity_at,
                v.uploader_id, u.username AS uploader_username, u.avatar AS uploader_avatar
         FROM watch_later wl
         JOIN videos v ON v.id = wl.video_id
         LEFT JOIN users u ON u.id = v.uploader_id
         WHERE wl.user_id = $1
         ORDER BY wl.created_at DESC
         LIMIT $2 OFFSET $3",
    )
    .bind(auth.user_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await;

    match rows {
        Ok(list) => {
            let videos: Vec<_> = list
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
                        "createdAt": v.created_at,
                        "savedAt": v.activity_at,
                        "uploader_username": uname,
                        "uploader_avatar": avatar,
                        "uploader": {
                            "id": v.uploader_id.to_string(),
                            "username": uname,
                            "avatar": avatar,
                        },
                    })
                })
                .collect();
            Json(json!({ "videos": videos })).into_response()
        }
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to fetch watch later"),
    }
}

/// `POST /api/user/watch-later`
pub async fn toggle_watch_later(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<WatchLaterBody>, JsonRejection>,
) -> Response {
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let Ok(vid) = Uuid::parse_str(&req.video_id) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let action = if req.action.is_empty() {
        "add"
    } else {
        req.action.as_str()
    };
    let res = match action {
        "add" => {
            sqlx::query(
                "INSERT INTO watch_later (user_id, video_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            )
            .bind(auth.user_id)
            .bind(vid)
            .execute(db)
            .await
        }
        "remove" => {
            sqlx::query("DELETE FROM watch_later WHERE user_id = $1 AND video_id = $2")
                .bind(auth.user_id)
                .bind(vid)
                .execute(db)
                .await
        }
        _ => return json_msg(StatusCode::BAD_REQUEST, "Action must be add or remove"),
    };

    if res.is_err() {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to update watch later",
        );
    }
    let message = if action == "add" {
        "Added to Watch Later"
    } else {
        "Success"
    };
    Json(json!({ "message": message })).into_response()
}

/// `DELETE /api/user/watch-later`
pub async fn delete_watch_later(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<VideoIdQuery>,
) -> Response {
    let Ok(vid) = Uuid::parse_str(q.video_id.as_deref().unwrap_or_default()) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    if sqlx::query("DELETE FROM watch_later WHERE user_id = $1 AND video_id = $2")
        .bind(auth.user_id)
        .bind(vid)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to remove video");
    }
    Json(json!({ "message": "Removed from Watch Later" })).into_response()
}
