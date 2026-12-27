//! Mixtapes door — playlists and playlist video ordering.

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::json;
use sqlx::FromRow;
use uuid::Uuid;

use crate::bouncer::{AuthUser, OptionalAuthUser};
use crate::doors::json_msg;
use crate::heart::AppState;

#[derive(Debug, FromRow)]
struct PlaylistDetailRow {
    id: Uuid,
    title: String,
    description: Option<String>,
    owner_id: Uuid,
    is_public: Option<bool>,
    tmdb_id: Option<i32>,
    tmdb_media_type: Option<String>,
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
    has_adult_video: bool,
}

#[derive(Debug, FromRow)]
struct PlaylistListRow {
    id: Uuid,
    title: String,
    description: Option<String>,
    is_public: Option<bool>,
    updated_at: Option<DateTime<Utc>>,
    video_count: i64,
    first_video_id: Option<String>,
    first_video_thumbnail: Option<String>,
    has_adult_video: bool,
    tmdb_backdrop_path: Option<String>,
    tmdb_poster_path: Option<String>,
}

#[derive(Debug, FromRow)]
struct PlaylistRow {
    id: Uuid,
    title: String,
    description: Option<String>,
    owner_id: Uuid,
    is_public: Option<bool>,
    #[allow(dead_code)]
    updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, FromRow)]
struct MiniVideoRow {
    id: Uuid,
    file_id: String,
    title: String,
    thumbnail_url: Option<String>,
    category: Option<String>,
    views: Option<i32>,
    is_short: Option<bool>,
    created_at: Option<DateTime<Utc>>,
    uploader_id: Uuid,
    uploader_username: Option<String>,
    uploader_avatar: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreatePlaylistRequest {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(rename = "isPublic")]
    pub is_public: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct UpdatePlaylistCollectionRequest {
    #[serde(default, rename = "playlistId")]
    pub playlist_id: String,
    #[serde(default, rename = "videoId")]
    pub video_id: String,
    #[serde(default)]
    pub title: String,
    pub description: Option<String>,
    #[serde(rename = "isPublic")]
    pub is_public: Option<bool>,
    #[serde(rename = "newVideoOrder")]
    pub new_video_order: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct TogglePlaylistVideoRequest {
    #[serde(default, rename = "videoId")]
    pub video_id: String,
    #[serde(default)]
    pub action: String,
}

/// `POST /api/playlists`
pub async fn create_playlist(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<CreatePlaylistRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let title = req.title.trim();
    if title.is_empty() {
        return json_msg(StatusCode::BAD_REQUEST, "Title is required");
    }
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let desc = (!req.description.is_empty()).then_some(req.description);
    let is_public = req.is_public.unwrap_or(true);

    let row = sqlx::query_as::<_, PlaylistRow>(
        "INSERT INTO playlists (title, description, owner_id, is_public)
         VALUES ($1, $2, $3, $4)
         RETURNING id, title, description, owner_id, is_public, updated_at",
    )
    .bind(title)
    .bind(desc)
    .bind(auth.user_id)
    .bind(is_public)
    .fetch_one(db)
    .await;

    match row {
        Ok(p) => {
            crate::tmdb::spawn_enrich_playlist(state.clone(), p.id, p.title.clone());
            (
                StatusCode::CREATED,
                Json(json!({
                    "id": p.id.to_string(),
                    "title": p.title,
                    "description": p.description.unwrap_or_default(),
                    "isPublic": p.is_public.unwrap_or(true),
                })),
            )
                .into_response()
        }
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to create playlist"),
    }
}

/// `GET /api/playlists` and `GET /api/playlists/my-playlists`
pub async fn list_playlists(State(state): State<AppState>, auth: AuthUser) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let rows = sqlx::query_as::<_, PlaylistListRow>(
        "SELECT p.id, p.title, p.description, p.is_public, p.updated_at,
                (SELECT COUNT(*) FROM playlist_videos pv WHERE pv.playlist_id = p.id) AS video_count,
                (SELECT v.file_id
                 FROM playlist_videos pv
                 JOIN videos v ON v.id = pv.video_id
                 WHERE pv.playlist_id = p.id
                 ORDER BY pv.added_at ASC
                 LIMIT 1) AS first_video_id,
                (SELECT v.thumbnail_url
                 FROM playlist_videos pv
                 JOIN videos v ON v.id = pv.video_id
                 WHERE pv.playlist_id = p.id
                   AND NULLIF(TRIM(COALESCE(v.thumbnail_url, '')), '') IS NOT NULL
                 ORDER BY pv.added_at ASC
                 LIMIT 1) AS first_video_thumbnail,
                EXISTS(
                    SELECT 1 FROM playlist_videos pv
                    JOIN videos v ON v.id = pv.video_id
                    WHERE pv.playlist_id = p.id AND COALESCE(v.is_adult, false) = true
                ) AS has_adult_video,
                tm.backdrop_path AS tmdb_backdrop_path,
                tm.poster_path AS tmdb_poster_path
         FROM playlists p
         LEFT JOIN tmdb_metadata tm ON tm.tmdb_id = p.tmdb_id AND tm.media_type = p.tmdb_media_type
         WHERE p.owner_id = $1
         ORDER BY p.updated_at DESC",
    )
    .bind(auth.user_id)
    .fetch_all(db)
    .await;

    match rows {
        Ok(list) => {
            let playlists: Vec<_> = list
                .into_iter()
                .map(|p| {
                    let tmdb_thumb = if p.has_adult_video {
                        None
                    } else {
                        crate::tmdb::pick_thumbnail_url(
                            None,
                            p.tmdb_backdrop_path.as_deref(),
                            p.tmdb_poster_path.as_deref(),
                        )
                    };
                    let thumbnail = p
                        .first_video_thumbnail
                        .filter(|s| !s.trim().is_empty())
                        .or(tmdb_thumb)
                        .unwrap_or_default();
                    json!({
                        "id": p.id.to_string(),
                        "title": p.title,
                        "description": p.description.unwrap_or_default(),
                        "isPublic": p.is_public.unwrap_or(true),
                        "updatedAt": p.updated_at,
                        "videoCount": p.video_count,
                        "firstVideoId": p.first_video_id,
                        "thumbnail": thumbnail,
                    })
                })
                .collect();
            Json(json!({ "playlists": playlists })).into_response()
        }
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to fetch playlists"),
    }
}

/// `GET /api/playlists/:id`
pub async fn get_playlist(
    State(state): State<AppState>,
    OptionalAuthUser(viewer): OptionalAuthUser,
    Path(id_str): Path<String>,
) -> Response {
    let Ok(playlist_id) = Uuid::parse_str(&id_str) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid playlist ID");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let playlist = match sqlx::query_as::<_, PlaylistDetailRow>(
        "SELECT p.id, p.title, p.description, p.owner_id, p.is_public,
                p.tmdb_id, p.tmdb_media_type,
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
                tm.cast_json::text AS tmdb_cast_text,
                EXISTS(
                    SELECT 1 FROM playlist_videos pv
                    JOIN videos v ON v.id = pv.video_id
                    WHERE pv.playlist_id = p.id AND COALESCE(v.is_adult, false) = true
                ) AS has_adult_video
         FROM playlists p
         LEFT JOIN tmdb_metadata tm ON tm.tmdb_id = p.tmdb_id AND tm.media_type = p.tmdb_media_type
         WHERE p.id = $1",
    )
    .bind(playlist_id)
    .fetch_optional(db)
    .await
    {
        Ok(Some(p)) => p,
        _ => return json_msg(StatusCode::NOT_FOUND, "Playlist not found"),
    };

    if !playlist.is_public.unwrap_or(true) {
        let allowed = viewer.is_some_and(|v| v.user_id == playlist.owner_id);
        if !allowed {
            return json_msg(StatusCode::FORBIDDEN, "This playlist is private");
        }
    }

    let owner_info = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT username, avatar FROM users WHERE id = $1",
    )
    .bind(playlist.owner_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .unwrap_or_else(|| ("Unknown".to_string(), None));
    let owner_obj = json!({
        "id": playlist.owner_id.to_string(),
        "username": owner_info.0,
        "avatar": owner_info.1.unwrap_or_default(),
    });

    let videos = match sqlx::query_as::<_, MiniVideoRow>(
        "SELECT v.id, v.file_id, v.title, v.thumbnail_url, v.category, v.views, v.is_short, v.created_at,
                v.uploader_id, u.username AS uploader_username, u.avatar AS uploader_avatar
         FROM videos v
         JOIN playlist_videos pv ON pv.video_id = v.id
         LEFT JOIN users u ON u.id = v.uploader_id
         WHERE pv.playlist_id = $1 AND v.visibility IN ('public', 'unlisted')
         ORDER BY pv.added_at ASC",
    )
    .bind(playlist_id)
    .fetch_all(db)
    .await
    {
        Ok(list) => list,
        Err(_) => {
            return json_msg(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to fetch playlist videos",
            );
        }
    };

    let v_res: Vec<_> = videos
        .into_iter()
        .map(|v| {
            let uname = v.uploader_username.as_deref().unwrap_or("Unknown");
            let avatar = v.uploader_avatar.as_deref().unwrap_or_default();
            json!({
                "id": v.id.to_string(),
                "fileId": v.file_id,
                "title": v.title,
                "thumbnailUrl": v.thumbnail_url.unwrap_or_default(),
                "category": v.category.unwrap_or_default(),
                "views": v.views.unwrap_or(0),
                "isShort": v.is_short.unwrap_or(false),
                "createdAt": v.created_at,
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

    let tmdb = if playlist.has_adult_video {
        serde_json::Value::Null
    } else {
        let tmdb_cast: Option<serde_json::Value> = playlist
            .tmdb_cast_text
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
        crate::tmdb::tmdb_json(
            playlist.tmdb_id,
            playlist.tmdb_media_type.as_deref(),
            playlist.tmdb_title.as_deref(),
            playlist.tmdb_original_title.as_deref(),
            playlist.tmdb_overview.as_deref(),
            playlist.tmdb_poster_path.as_deref(),
            playlist.tmdb_backdrop_path.as_deref(),
            playlist.tmdb_release_date.as_deref(),
            playlist.tmdb_vote_average,
            playlist.tmdb_vote_count,
            playlist.tmdb_runtime,
            playlist.tmdb_genres.as_deref(),
            tmdb_cast.as_ref(),
            None,
            None,
            None,
        )
    };

    Json(json!({
        "playlist": {
            "id": playlist.id.to_string(),
            "title": playlist.title,
            "description": playlist.description.unwrap_or_default(),
            "isPublic": playlist.is_public.unwrap_or(true),
            "ownerId": playlist.owner_id.to_string(),
            "owner": owner_obj.clone(),
            "user": owner_obj,
            "tmdb": tmdb,
        },
        "videos": v_res,
    }))
    .into_response()
}

/// `PUT /api/playlists`
pub async fn update_playlist_collection(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<UpdatePlaylistCollectionRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let Ok(playlist_id) = Uuid::parse_str(&req.playlist_id) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid playlist ID");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let mut playlist = match sqlx::query_as::<_, PlaylistRow>(
        "SELECT id, title, description, owner_id, is_public, updated_at FROM playlists WHERE id = $1",
    )
    .bind(playlist_id)
    .fetch_optional(db)
    .await
    {
        Ok(Some(p)) => p,
        _ => return json_msg(StatusCode::NOT_FOUND, "Playlist not found"),
    };
    if playlist.owner_id != auth.user_id {
        return json_msg(
            StatusCode::FORBIDDEN,
            "User not authorized to edit this playlist",
        );
    }

    if !req.title.is_empty() || req.description.is_some() || req.is_public.is_some() {
        let title_opt = (!req.title.is_empty()).then_some(req.title);
        match sqlx::query_as::<_, PlaylistRow>(
            "UPDATE playlists SET
                title       = COALESCE($2, title),
                description = COALESCE($3, description),
                is_public   = COALESCE($4, is_public),
                updated_at  = CURRENT_TIMESTAMP
             WHERE id = $1
             RETURNING id, title, description, owner_id, is_public, updated_at",
        )
        .bind(playlist_id)
        .bind(title_opt)
        .bind(req.description)
        .bind(req.is_public)
        .fetch_one(db)
        .await
        {
            Ok(p) => playlist = p,
            Err(_) => {
                return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to update playlist");
            }
        }
    }

    if let Some(order) = req.new_video_order {
        let mut video_ids = Vec::with_capacity(order.len());
        for id in order {
            let Ok(vid) = Uuid::parse_str(&id) else {
                return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID in order");
            };
            video_ids.push(vid);
        }
        let Ok(mut tx) = db.begin().await else {
            return json_msg(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to reorder playlist videos",
            );
        };
        let del_res = if video_ids.is_empty() {
            sqlx::query("DELETE FROM playlist_videos WHERE playlist_id = $1")
                .bind(playlist_id)
                .execute(&mut *tx)
                .await
        } else {
            sqlx::query(
                "DELETE FROM playlist_videos WHERE playlist_id = $1 AND NOT (video_id = ANY($2))",
            )
            .bind(playlist_id)
            .bind(&video_ids)
            .execute(&mut *tx)
            .await
        };
        if del_res.is_err() {
            return json_msg(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to reorder playlist videos",
            );
        }
        let base = Utc::now();
        for (i, vid) in video_ids.into_iter().enumerate() {
            let ts = base + Duration::microseconds(i as i64);
            if sqlx::query(
                "INSERT INTO playlist_videos (playlist_id, video_id, added_at)
                 VALUES ($1, $2, $3)
                 ON CONFLICT (playlist_id, video_id) DO UPDATE SET added_at = EXCLUDED.added_at",
            )
            .bind(playlist_id)
            .bind(vid)
            .bind(ts)
            .execute(&mut *tx)
            .await
            .is_err()
            {
                return json_msg(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Failed to reorder playlist videos",
                );
            }
        }
        if tx.commit().await.is_err() {
            return json_msg(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to reorder playlist videos",
            );
        }
    } else if !req.video_id.is_empty() {
        let Ok(vid) = Uuid::parse_str(&req.video_id) else {
            return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
        };
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM playlist_videos WHERE playlist_id = $1 AND video_id = $2)",
        )
        .bind(playlist_id)
        .bind(vid)
        .fetch_one(db)
        .await
        .unwrap_or(false);
        let res = if exists {
            sqlx::query("DELETE FROM playlist_videos WHERE playlist_id = $1 AND video_id = $2")
                .bind(playlist_id)
                .bind(vid)
                .execute(db)
                .await
        } else {
            sqlx::query(
                "INSERT INTO playlist_videos (playlist_id, video_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            )
            .bind(playlist_id)
            .bind(vid)
            .execute(db)
            .await
        };
        if res.is_err() {
            return json_msg(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to update playlist videos",
            );
        }
    }

    Json(json!({
        "id": playlist.id.to_string(),
        "title": playlist.title,
        "description": playlist.description.unwrap_or_default(),
        "isPublic": playlist.is_public.unwrap_or(true),
    }))
    .into_response()
}

/// `PUT /api/playlists/:id`
pub async fn update_playlist(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
    payload: Result<Json<CreatePlaylistRequest>, JsonRejection>,
) -> Response {
    let Ok(playlist_id) = Uuid::parse_str(&id_str) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid playlist ID");
    };
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let owner = sqlx::query_scalar::<_, Uuid>("SELECT owner_id FROM playlists WHERE id = $1")
        .bind(playlist_id)
        .fetch_optional(db)
        .await;
    let Ok(Some(owner_id)) = owner else {
        return json_msg(StatusCode::NOT_FOUND, "Playlist not found");
    };
    if owner_id != auth.user_id {
        return json_msg(StatusCode::FORBIDDEN, "Forbidden");
    }

    let title_opt = (!req.title.is_empty()).then_some(req.title);
    let desc_opt = (!req.description.is_empty()).then_some(req.description);
    let updated = sqlx::query_as::<_, PlaylistRow>(
        "UPDATE playlists SET
            title       = COALESCE($2, title),
            description = COALESCE($3, description),
            is_public   = COALESCE($4, is_public),
            updated_at  = CURRENT_TIMESTAMP
         WHERE id = $1
         RETURNING id, title, description, owner_id, is_public, updated_at",
    )
    .bind(playlist_id)
    .bind(title_opt)
    .bind(desc_opt)
    .bind(req.is_public)
    .fetch_one(db)
    .await;

    match updated {
        Ok(p) => Json(json!({
            "id": p.id.to_string(),
            "title": p.title,
            "description": p.description.unwrap_or_default(),
            "isPublic": p.is_public.unwrap_or(true),
        }))
        .into_response(),
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Server error"),
    }
}

/// `DELETE /api/playlists/:id`
pub async fn delete_playlist(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
) -> Response {
    let Ok(playlist_id) = Uuid::parse_str(&id_str) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid playlist ID");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let owner = sqlx::query_scalar::<_, Uuid>("SELECT owner_id FROM playlists WHERE id = $1")
        .bind(playlist_id)
        .fetch_optional(db)
        .await;
    let Ok(Some(owner_id)) = owner else {
        return json_msg(StatusCode::NOT_FOUND, "Playlist not found");
    };
    if owner_id != auth.user_id {
        return json_msg(
            StatusCode::FORBIDDEN,
            "User not authorized to delete this playlist",
        );
    }

    if sqlx::query("DELETE FROM playlists WHERE id = $1 AND owner_id = $2")
        .bind(playlist_id)
        .bind(auth.user_id)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to delete");
    }
    Json(json!({ "message": "Deleted" })).into_response()
}

/// `POST /api/playlists/:id/videos`
pub async fn toggle_playlist_video(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
    payload: Result<Json<TogglePlaylistVideoRequest>, JsonRejection>,
) -> Response {
    let Ok(playlist_id) = Uuid::parse_str(&id_str) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid playlist ID");
    };
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let owner = sqlx::query_scalar::<_, Uuid>("SELECT owner_id FROM playlists WHERE id = $1")
        .bind(playlist_id)
        .fetch_optional(db)
        .await;
    let Ok(Some(owner_id)) = owner else {
        return json_msg(StatusCode::NOT_FOUND, "Playlist not found");
    };
    if owner_id != auth.user_id {
        return json_msg(
            StatusCode::FORBIDDEN,
            "User not authorized to edit this playlist",
        );
    }
    let Ok(video_id) = Uuid::parse_str(&req.video_id) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };

    let res = match req.action.as_str() {
        "add" => {
            sqlx::query(
                "INSERT INTO playlist_videos (playlist_id, video_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            )
            .bind(playlist_id)
            .bind(video_id)
            .execute(db)
            .await
        }
        "remove" => {
            sqlx::query("DELETE FROM playlist_videos WHERE playlist_id = $1 AND video_id = $2")
                .bind(playlist_id)
                .bind(video_id)
                .execute(db)
                .await
        }
        _ => return json_msg(StatusCode::BAD_REQUEST, "Action must be add or remove"),
    };

    if res.is_err() {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Action failed");
    }
    Json(json!({ "message": "Success" })).into_response()
}
