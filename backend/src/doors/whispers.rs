//! Whispers door — notifications CRUD and real-time Server-Sent Events (SSE) stream.

use std::convert::Infallible;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use futures_util::stream::{self, Stream, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::FromRow;
use tokio_stream::wrappers::BroadcastStream;
use uuid::Uuid;

use crate::bouncer::AuthUser;
use crate::doors::json_msg;
use crate::heart::AppState;

#[derive(Debug, FromRow)]
struct NotifRow {
    id: Uuid,
    sender_id: Uuid,
    notif_type: String,
    video_id: Option<Uuid>,
    comment_id: Option<Uuid>,
    is_read: Option<bool>,
    created_at: Option<DateTime<Utc>>,
    sender_username: Option<String>,
    sender_avatar: Option<String>,
    video_title: Option<String>,
    video_thumbnail: Option<String>,
    comment_text: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct NotifQuery {
    pub page: Option<i64>,
    pub limit: Option<i64>,
}

fn format_notif(n: NotifRow) -> Value {
    let sid = n.sender_id.to_string();
    let video = n.video_id.map(|vid| {
        let vid_str = vid.to_string();
        json!({
            "_id": vid_str,
            "id": vid_str,
            "title": n.video_title.unwrap_or_else(|| "Video".to_string()),
            "thumbnailUrl": n.video_thumbnail.unwrap_or_default(),
        })
    });
    let comment = n.comment_id.and_then(|cid| {
        n.comment_text.map(|text| {
            json!({
                "id": cid.to_string(),
                "text": text,
            })
        })
    });
    json!({
        "id": n.id.to_string(),
        "senderId": sid,
        "sender": {
            "_id": sid,
            "id": sid,
            "username": n.sender_username.unwrap_or_else(|| "Someone".to_string()),
            "avatar": n.sender_avatar.unwrap_or_default(),
        },
        "type": n.notif_type,
        "videoId": n.video_id.map(|v| v.to_string()),
        "video": video,
        "commentId": n.comment_id.map(|c| c.to_string()),
        "comment": comment,
        "isRead": n.is_read.unwrap_or(false),
        "createdAt": n.created_at,
    })
}

async fn unread_count(db: &sqlx::PgPool, recipient_id: Uuid) -> i64 {
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM notifications WHERE recipient_id = $1 AND is_read = false",
    )
    .bind(recipient_id)
    .fetch_one(db)
    .await
    .unwrap_or(0)
}

/// Inserts a notification and pushes a live SSE event to the recipient's open tabs.
pub async fn create_and_whisper(
    state: &AppState,
    recipient_id: Uuid,
    sender_id: Uuid,
    notif_type: &str,
    video_id: Option<Uuid>,
    comment_id: Option<Uuid>,
) {
    if recipient_id == sender_id {
        return;
    }
    let Some(db) = &state.db else { return };

    let inserted = sqlx::query_as::<_, (Uuid, Option<DateTime<Utc>>)>(
        "INSERT INTO notifications (recipient_id, sender_id, type, video_id, comment_id)
         VALUES ($1, $2, $3::notification_type, $4, $5)
         RETURNING id, created_at",
    )
    .bind(recipient_id)
    .bind(sender_id)
    .bind(notif_type)
    .bind(video_id)
    .bind(comment_id)
    .fetch_optional(db)
    .await;

    let Ok(Some((nid, created_at))) = inserted else {
        return;
    };

    let sender = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT username, avatar FROM users WHERE id = $1",
    )
    .bind(sender_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    let (sender_username, sender_avatar) = sender
        .map(|(u, a)| (Some(u), a))
        .unwrap_or((None, None));

    let (video_title, video_thumbnail) = if let Some(vid) = video_id {
        sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT title, thumbnail_url FROM videos WHERE id = $1",
        )
        .bind(vid)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .map(|(t, th)| (Some(t), th))
        .unwrap_or((None, None))
    } else {
        (None, None)
    };

    let comment_text = if let Some(cid) = comment_id {
        sqlx::query_scalar::<_, String>("SELECT text FROM comments WHERE id = $1")
            .bind(cid)
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
    } else {
        None
    };

    let unread = unread_count(db, recipient_id).await;
    let notif = format_notif(NotifRow {
        id: nid,
        sender_id,
        notif_type: notif_type.to_string(),
        video_id,
        comment_id,
        is_read: Some(false),
        created_at,
        sender_username,
        sender_avatar,
        video_title,
        video_thumbnail,
        comment_text,
    });

    let payload = json!({
        "event": "new_notification",
        "notification": notif,
        "unreadCount": unread,
    })
    .to_string();
    state.send_whisper(recipient_id, payload);
}

fn push_event(state: &AppState, user_id: Uuid, event_name: &str, mut body: Value) {
    body["event"] = json!(event_name);
    state.send_whisper(user_id, body.to_string());
}

/// `GET /api/notifications/stream` (SSE)
pub async fn stream_notifications(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let unread = match &state.db {
        Some(db) => unread_count(db, auth.user_id).await,
        None => 0,
    };
    let rx = state.subscribe_whispers(auth.user_id);
    let init_data = json!({
        "event": "init",
        "unreadCount": unread,
    })
    .to_string();
    let init_stream = stream::once(async move {
        Ok::<Event, Infallible>(Event::default().event("init").data(init_data))
    });
    let live_stream = BroadcastStream::new(rx).filter_map(|item| async move {
        match item {
            Ok(data) => Some(Ok::<Event, Infallible>(
                Event::default().event("notification").data(data),
            )),
            Err(_) => None,
        }
    });

    Sse::new(init_stream.chain(live_stream)).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keepalive"),
    )
}

/// `GET /api/notifications`
pub async fn list_notifications(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<NotifQuery>,
) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let page = q.page.unwrap_or(1).max(1);
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let offset = (page - 1) * limit;

    let rows = sqlx::query_as::<_, NotifRow>(
        "SELECT n.id, n.sender_id, n.type::text AS notif_type, n.video_id, n.comment_id, n.is_read, n.created_at,
                u.username AS sender_username, u.avatar AS sender_avatar,
                v.title AS video_title, v.thumbnail_url AS video_thumbnail,
                c.text AS comment_text
         FROM notifications n
         LEFT JOIN users u ON u.id = n.sender_id
         LEFT JOIN videos v ON v.id = n.video_id
         LEFT JOIN comments c ON c.id = n.comment_id
         WHERE n.recipient_id = $1
         ORDER BY n.created_at DESC
         LIMIT $2 OFFSET $3",
    )
    .bind(auth.user_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await;

    let Ok(list) = rows else {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to fetch notifications",
        );
    };
    let unread = unread_count(db, auth.user_id).await;
    let notifications: Vec<_> = list.into_iter().map(format_notif).collect();
    Json(json!({
        "notifications": notifications,
        "unreadCount": unread,
    }))
    .into_response()
}

/// `POST /api/notifications` and `POST /api/notifications/read-all`
pub async fn mark_all_read(State(state): State<AppState>, auth: AuthUser) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    if sqlx::query("UPDATE notifications SET is_read = true, updated_at = CURRENT_TIMESTAMP WHERE recipient_id = $1 AND is_read = false")
        .bind(auth.user_id)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to mark as read");
    }
    push_event(&state, auth.user_id, "all_read", json!({ "unreadCount": 0 }));
    Json(json!({ "message": "Notifications marked as read" })).into_response()
}

/// `POST /api/notifications/:id/read` and `PATCH /api/notifications/:id/read`
pub async fn mark_one_read(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
) -> Response {
    let Ok(nid) = Uuid::parse_str(&id_str) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid notification ID");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    if sqlx::query("UPDATE notifications SET is_read = true, updated_at = CURRENT_TIMESTAMP WHERE id = $1 AND recipient_id = $2")
        .bind(nid)
        .bind(auth.user_id)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to mark notification as read",
        );
    }
    let unread = unread_count(db, auth.user_id).await;
    push_event(
        &state,
        auth.user_id,
        "notification_read",
        json!({ "id": id_str, "unreadCount": unread }),
    );
    Json(json!({ "message": "Notification marked as read" })).into_response()
}

/// `DELETE /api/notifications/:id`
pub async fn delete_notification(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
) -> Response {
    let Ok(nid) = Uuid::parse_str(&id_str) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid notification ID");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    if sqlx::query("DELETE FROM notifications WHERE id = $1 AND recipient_id = $2")
        .bind(nid)
        .bind(auth.user_id)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to delete notification",
        );
    }
    let unread = unread_count(db, auth.user_id).await;
    push_event(
        &state,
        auth.user_id,
        "notification_deleted",
        json!({ "id": id_str, "unreadCount": unread }),
    );
    Json(json!({ "message": "Notification deleted" })).into_response()
}

/// `DELETE /api/notifications`
pub async fn clear_notifications(State(state): State<AppState>, auth: AuthUser) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    if sqlx::query("DELETE FROM notifications WHERE recipient_id = $1")
        .bind(auth.user_id)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to clear notifications",
        );
    }
    push_event(&state, auth.user_id, "all_cleared", json!({ "unreadCount": 0 }));
    Json(json!({ "message": "Notifications cleared" })).into_response()
}
