//! Chatter door — video comments and nested replies.

use std::time::Duration;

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

use crate::bouncer::AuthUser;
use crate::doors::json_msg;
use crate::doors::whispers::create_and_whisper;
use crate::heart::AppState;
use crate::switches::{SWITCH_FREEZE_COMMENTS, check_kill_switch};
use crate::vault::resolve_video_uuid;
use crate::velvet_rope::too_many_requests;

#[derive(Debug, FromRow)]
struct CommentWithAuthor {
    id: Uuid,
    text: String,
    author_id: Uuid,
    created_at: Option<DateTime<Utc>>,
    author_username: Option<String>,
    author_avatar: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateCommentRequest {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub content: String,
    #[serde(default, rename = "videoId")]
    pub video_id: String,
    #[serde(default, rename = "parentCommentId")]
    pub parent_comment_id: String,
}

#[derive(Debug, Deserialize)]
pub struct UpdateCommentRequest {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct CommentQuery {
    pub page: Option<i64>,
    pub limit: Option<i64>,
}

fn format_comment(c: CommentWithAuthor) -> serde_json::Value {
    let cid = c.id.to_string();
    let aid = c.author_id.to_string();
    let author = json!({
        "_id": aid,
        "id": aid,
        "username": c.author_username.unwrap_or_else(|| "User".to_string()),
        "avatar": c.author_avatar.unwrap_or_default(),
    });
    json!({
        "id": cid,
        "_id": cid,
        "text": c.text,
        "content": c.text,
        "authorId": aid,
        "author": author,
        "user": author,
        "createdAt": c.created_at,
    })
}

/// `GET /api/comments/:videoId`
pub async fn list_comments(
    State(state): State<AppState>,
    Path(video_id_str): Path<String>,
    Query(q): Query<CommentQuery>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let Some(video_id) = resolve_video_uuid(db, &video_id_str).await else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };
    let page = q.page.unwrap_or(1).max(1);
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let offset = (page - 1) * limit;

    let rows = sqlx::query_as::<_, CommentWithAuthor>(
        "SELECT c.id, c.text, c.author_id, c.created_at,
                u.username AS author_username, u.avatar AS author_avatar
         FROM comments c
         LEFT JOIN users u ON u.id = c.author_id
         WHERE c.video_id = $1 AND c.parent_comment_id IS NULL
         ORDER BY c.created_at DESC
         LIMIT $2 OFFSET $3",
    )
    .bind(video_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await;

    match rows {
        Ok(list) => {
            let comments: Vec<_> = list.into_iter().map(format_comment).collect();
            Json(json!({ "comments": comments })).into_response()
        }
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to fetch comments"),
    }
}

/// `POST /api/comments`
pub async fn create_comment(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<CreateCommentRequest>, JsonRejection>,
) -> Response {
    if let Some(resp) = check_kill_switch(&state, SWITCH_FREEZE_COMMENTS, auth.is_admin).await {
        return resp;
    }
    if !auth.is_admin
        && let Err(wait) = state.limiter.check_and_record(
            &format!("comment:{}", auth.user_id),
            30,
            Duration::from_secs(60),
        )
    {
        return too_many_requests("You are posting comments too quickly.", wait);
    }

    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let text = if req.text.is_empty() {
        req.content
    } else {
        req.text
    };
    if text.is_empty() {
        return json_msg(StatusCode::BAD_REQUEST, "Comment text cannot be empty");
    }

    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let Some(video_id) = resolve_video_uuid(db, &req.video_id).await else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };
    let parent_id = if req.parent_comment_id.is_empty() {
        None
    } else {
        Uuid::parse_str(&req.parent_comment_id).ok()
    };

    let inserted = sqlx::query_as::<_, (Uuid, String, Uuid, Option<DateTime<Utc>>)>(
        "INSERT INTO comments (text, author_id, video_id, parent_comment_id)
         VALUES ($1, $2, $3, $4)
         RETURNING id, text, author_id, created_at",
    )
    .bind(&text)
    .bind(auth.user_id)
    .bind(video_id)
    .bind(parent_id)
    .fetch_one(db)
    .await;

    let (cid, text, author_id, created_at) = match inserted {
        Ok(r) => r,
        Err(_) => return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to post comment"),
    };

    // Fire-and-forget DB + live SSE notification
    let state_bg = state.clone();
    let db_bg = db.clone();
    tokio::spawn(async move {
        if let Some(pid) = parent_id {
            if let Ok(Some(parent_author)) =
                sqlx::query_scalar::<_, Uuid>("SELECT author_id FROM comments WHERE id = $1")
                    .bind(pid)
                    .fetch_optional(&db_bg)
                    .await
                && parent_author != author_id
            {
                create_and_whisper(
                    &state_bg,
                    parent_author,
                    author_id,
                    "reply",
                    Some(video_id),
                    Some(cid),
                )
                .await;
            }
        } else if let Ok(Some(uploader_id)) =
            sqlx::query_scalar::<_, Uuid>("SELECT uploader_id FROM videos WHERE id = $1")
                .bind(video_id)
                .fetch_optional(&db_bg)
                .await
            && uploader_id != author_id
        {
            create_and_whisper(
                &state_bg,
                uploader_id,
                author_id,
                "comment",
                Some(video_id),
                Some(cid),
            )
            .await;
        }
    });

    let author_info = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT username, avatar FROM users WHERE id = $1",
    )
    .bind(author_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();

    let (author_username, author_avatar) = match author_info {
        Some((u, a)) => (Some(u), a),
        None => (None, None),
    };

    Json(format_comment(CommentWithAuthor {
        id: cid,
        text,
        author_id,
        created_at,
        author_username,
        author_avatar,
    }))
    .into_response()
}

/// `GET /api/comments/:id/replies`
pub async fn list_replies(State(state): State<AppState>, Path(id_str): Path<String>) -> Response {
    let Ok(parent_id) = Uuid::parse_str(&id_str) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid comment ID");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let rows = sqlx::query_as::<_, CommentWithAuthor>(
        "SELECT c.id, c.text, c.author_id, c.created_at,
                u.username AS author_username, u.avatar AS author_avatar
         FROM comments c
         LEFT JOIN users u ON u.id = c.author_id
         WHERE c.parent_comment_id = $1
         ORDER BY c.created_at ASC",
    )
    .bind(parent_id)
    .fetch_all(db)
    .await;

    match rows {
        Ok(list) => Json(list.into_iter().map(format_comment).collect::<Vec<_>>()).into_response(),
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to fetch replies"),
    }
}

/// `PUT /api/comments/:id`
pub async fn update_comment(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
    payload: Result<Json<UpdateCommentRequest>, JsonRejection>,
) -> Response {
    if let Some(resp) = check_kill_switch(&state, SWITCH_FREEZE_COMMENTS, auth.is_admin).await {
        return resp;
    }
    let Ok(comment_id) = Uuid::parse_str(&id_str) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid comment ID");
    };
    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid payload");
    };
    let text = if req.text.is_empty() {
        req.content
    } else {
        req.text
    };
    if text.is_empty() {
        return json_msg(StatusCode::BAD_REQUEST, "Text is required");
    }

    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let existing = sqlx::query_scalar::<_, Uuid>("SELECT author_id FROM comments WHERE id = $1")
        .bind(comment_id)
        .fetch_optional(db)
        .await;
    let Ok(Some(author_id)) = existing else {
        return json_msg(StatusCode::NOT_FOUND, "Comment not found");
    };
    if author_id != auth.user_id {
        return json_msg(StatusCode::FORBIDDEN, "User not authorized");
    }

    let updated = sqlx::query_as::<_, (Uuid, String, Uuid, Option<DateTime<Utc>>)>(
        "UPDATE comments SET text = $2, updated_at = CURRENT_TIMESTAMP WHERE id = $1 RETURNING id, text, author_id, created_at",
    )
    .bind(comment_id)
    .bind(&text)
    .fetch_one(db)
    .await;

    match updated {
        Ok((id, text, author_id, created_at)) => {
            let cid = id.to_string();
            Json(json!({
                "id": cid,
                "_id": cid,
                "text": text,
                "content": text,
                "authorId": author_id.to_string(),
                "createdAt": created_at,
            }))
            .into_response()
        }
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Server error"),
    }
}

/// `DELETE /api/comments/:id`
pub async fn delete_comment(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
) -> Response {
    let Ok(comment_id) = Uuid::parse_str(&id_str) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid comment ID");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let row = sqlx::query_as::<_, (Uuid, Uuid)>(
        "SELECT author_id, video_id FROM comments WHERE id = $1",
    )
    .bind(comment_id)
    .fetch_optional(db)
    .await;
    let Ok(Some((author_id, video_id))) = row else {
        return json_msg(StatusCode::NOT_FOUND, "Comment not found");
    };

    let mut can_delete = author_id == auth.user_id;
    if !can_delete
        && let Ok(Some(uploader_id)) =
            sqlx::query_scalar::<_, Uuid>("SELECT uploader_id FROM videos WHERE id = $1")
                .bind(video_id)
                .fetch_optional(db)
                .await
    {
        can_delete = uploader_id == auth.user_id;
    }
    if !can_delete {
        return json_msg(StatusCode::FORBIDDEN, "User not authorized");
    }

    if sqlx::query("DELETE FROM comments WHERE id = $1")
        .bind(comment_id)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Server error");
    }
    Json(json!({ "message": "Comment deleted successfully" })).into_response()
}
