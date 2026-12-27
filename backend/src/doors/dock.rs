//! Dock door — chunked uploads, video publishing, remote uploads, and batch upload queuing.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Multipart, Query, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use futures_util::stream::{self, StreamExt};
use reqwest::Method;
use reqwest::multipart::{Form, Part};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::bouncer::AuthUser;
use crate::courier::{
    BatchUploadJobEvent, TOPIC_BATCH_UPLOAD_JOBS, TOPIC_VIDEO_LIFECYCLE, VideoLifecycleEvent,
};
use crate::doors::json_msg;
use crate::doors::whispers::create_and_whisper;
use crate::heart::AppState;
use crate::lantern::VideoDocument;
use crate::stream_buddy::{
    request_aura_api, upload_client, upload_image, validate_public_video_url,
};
use crate::switches::{SWITCH_FREEZE_UPLOADS, check_kill_switch};
use crate::vault::invalidate_feed_cache;
use crate::velvet_rope::too_many_requests;

const MAX_IMAGE_BYTES: usize = 10 << 20;

#[derive(Debug, Deserialize)]
pub struct RemoteStartRequest {
    #[serde(default, rename = "videoUrl")]
    pub video_url: String,
}

#[derive(Debug, Deserialize)]
pub struct RemoteStatusQuery {
    pub id: Option<String>,
    pub ids: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct BatchItem {
    #[serde(default)]
    pub title: String,
    #[serde(default, rename = "videoUrl")]
    pub video_url: String,
    #[serde(default, rename = "movieTitle")]
    pub movie_title: String,
    #[serde(default, rename = "downloadLink")]
    pub download_link: String,
}

#[derive(Debug, Deserialize)]
pub struct BatchRequest {
    #[serde(default, rename = "playlistId")]
    pub playlist_id: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub visibility: String,
    #[serde(default, rename = "isShort")]
    pub is_short: bool,
    #[serde(default, rename = "isAdult")]
    pub is_adult: bool,
    #[serde(default)]
    pub items: Vec<BatchItem>,
}

fn valid_upload_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn safe_file_name(name: &str) -> Option<String> {
    let normalized = name.replace('\\', "/");
    let base = normalized.rsplit('/').next()?.trim();
    if base.is_empty() || base == "." || base == ".." || base.len() > 255 {
        None
    } else {
        Some(base.to_string())
    }
}

/// `GET /api/videos/get-upload-url`
pub async fn get_upload_url(State(state): State<AppState>, auth: AuthUser) -> Response {
    if let Some(resp) = check_kill_switch(&state, SWITCH_FREEZE_UPLOADS, auth.is_admin).await {
        return resp;
    }
    let folder = state.config.upload_folder_id.as_str();
    let q: Vec<(&str, &str)> = if folder.is_empty() {
        vec![]
    } else {
        vec![("folder", folder)]
    };
    let Ok(body) = request_aura_api(Method::GET, "/upload/url", &q).await else {
        return json_msg(StatusCode::BAD_GATEWAY, "Failed to get upload URL");
    };
    let Ok(mut data) = serde_json::from_slice::<Value>(&body) else {
        return json_msg(
            StatusCode::BAD_GATEWAY,
            "Invalid response from upload service",
        );
    };
    if data.get("url").is_none()
        && let Some(u) = data["result"]["url"].as_str().map(ToOwned::to_owned)
    {
        data["url"] = Value::String(u);
    }
    Json(data).into_response()
}

/// `POST /api/videos/upload-chunk`
pub async fn upload_chunk(
    State(state): State<AppState>,
    auth: AuthUser,
    mut multipart: Multipart,
) -> Response {
    if let Some(resp) = check_kill_switch(&state, SWITCH_FREEZE_UPLOADS, auth.is_admin).await {
        return resp;
    }

    let (mut upload_id, mut file_name) = (String::new(), String::new());
    let (mut chunk_index, mut total_chunks): (Option<usize>, Option<usize>) = (None, None);
    let mut chunk_bytes: Option<Vec<u8>> = None;

    while let Ok(Some(field)) = multipart.next_field().await {
        match field.name().unwrap_or_default() {
            "uploadId" => upload_id = field.text().await.unwrap_or_default(),
            "fileName" => file_name = field.text().await.unwrap_or_default(),
            "chunkIndex" => chunk_index = field.text().await.ok().and_then(|v| v.parse().ok()),
            "totalChunks" => total_chunks = field.text().await.ok().and_then(|v| v.parse().ok()),
            "chunk" => {
                if let Ok(b) = field.bytes().await {
                    chunk_bytes = Some(b.to_vec());
                }
            }
            _ => {}
        }
    }

    let (Some(idx), Some(total), Some(safe_name), Some(bytes)) = (
        chunk_index,
        total_chunks,
        safe_file_name(&file_name),
        chunk_bytes,
    ) else {
        return json_msg(StatusCode::BAD_REQUEST, "Missing parameters");
    };
    if !valid_upload_id(&upload_id) || total == 0 || total > 10_000 || idx >= total {
        return json_msg(StatusCode::BAD_REQUEST, "Missing parameters");
    }

    let mut hasher = Sha256::new();
    hasher.update(auth.user_id.to_string().as_bytes());
    hasher.update(b"\0");
    hasher.update(upload_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(safe_name.as_bytes());
    let key = hex::encode(hasher.finalize());
    let path = std::env::temp_dir().join(format!("aurahub-upload-{key}"));

    let mut opts = tokio::fs::OpenOptions::new();
    opts.create(true).write(true);
    if idx == 0 {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    let Ok(mut file) = opts.open(&path).await else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Error writing chunk");
    };
    if file.write_all(&bytes).await.is_err() || file.flush().await.is_err() {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Error writing chunk");
    }
    drop(file);

    if idx + 1 < total {
        return Json(json!({
            "completed": false,
            "message": format!("Chunk {}/{total} received", idx + 1),
        }))
        .into_response();
    }

    // Final chunk: get Aura upload URL and forward assembled file
    let folder = state.config.upload_folder_id.as_str();
    let q: Vec<(&str, &str)> = if folder.is_empty() {
        vec![]
    } else {
        vec![("folder", folder)]
    };
    let Ok(url_body) = request_aura_api(Method::GET, "/upload/url", &q).await else {
        let _ = tokio::fs::remove_file(&path).await;
        return json_msg(StatusCode::BAD_GATEWAY, "Failed to get URL");
    };
    let Ok(url_json) = serde_json::from_slice::<Value>(&url_body) else {
        let _ = tokio::fs::remove_file(&path).await;
        return json_msg(StatusCode::BAD_GATEWAY, "Invalid upload URL response");
    };
    let Some(target_url) = url_json["url"].as_str().filter(|s| !s.is_empty()) else {
        let _ = tokio::fs::remove_file(&path).await;
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to get URL");
    };

    let file_data = tokio::fs::read(&path).await;
    let _ = tokio::fs::remove_file(&path).await;
    let Ok(file_data) = file_data else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to read upload");
    };

    let form = Form::new().part("file", Part::bytes(file_data).file_name(safe_name));
    let Ok(resp) = upload_client().post(target_url).multipart(form).send().await else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to upload");
    };
    if !resp.status().is_success() {
        return json_msg(StatusCode::BAD_GATEWAY, "Upload service rejected the file");
    }
    let Ok(up_json) = resp.json::<Value>().await else {
        return json_msg(StatusCode::BAD_GATEWAY, "Invalid upload service response");
    };
    let Some(video_id) = up_json["result"]["id"].as_str().filter(|s| !s.is_empty()) else {
        return json_msg(StatusCode::BAD_GATEWAY, "Invalid upload service response");
    };

    Json(json!({ "completed": true, "videoId": video_id })).into_response()
}

/// `POST /api/videos/create-record`
pub async fn create_record(
    State(state): State<AppState>,
    auth: AuthUser,
    mut multipart: Multipart,
) -> Response {
    if let Some(resp) = check_kill_switch(&state, SWITCH_FREEZE_UPLOADS, auth.is_admin).await {
        return resp;
    }

    let (mut title, mut description, mut video_id, mut category) =
        (String::new(), String::new(), String::new(), String::new());
    let (mut visibility, mut tags_str, mut playlist_id_str) =
        (String::new(), String::new(), String::new());
    let (mut is_short, mut is_adult) = (false, false);
    let mut thumb_bytes: Option<Vec<u8>> = None;

    while let Ok(Some(field)) = multipart.next_field().await {
        match field.name().unwrap_or_default() {
            "title" => title = field.text().await.unwrap_or_default(),
            "description" => description = field.text().await.unwrap_or_default(),
            "videoId" => video_id = field.text().await.unwrap_or_default(),
            "category" => category = field.text().await.unwrap_or_default(),
            "visibility" => visibility = field.text().await.unwrap_or_default(),
            "isShort" => is_short = field.text().await.unwrap_or_default() == "true",
            "isAdult" => is_adult = field.text().await.unwrap_or_default() == "true",
            "tags" => tags_str = field.text().await.unwrap_or_default(),
            "playlistId" => playlist_id_str = field.text().await.unwrap_or_default(),
            "thumbnailFile" => {
                if let Ok(b) = field.bytes().await {
                    if b.len() > MAX_IMAGE_BYTES {
                        return json_msg(StatusCode::BAD_REQUEST, "Invalid thumbnail file");
                    }
                    thumb_bytes = Some(b.to_vec());
                }
            }
            _ => {}
        }
    }

    if title.is_empty() || video_id.is_empty() {
        return json_msg(StatusCode::BAD_REQUEST, "Title and videoId required");
    }

    let vis = if visibility.is_empty() {
        "public"
    } else {
        match visibility.as_str() {
            "public" | "private" | "unlisted" => visibility.as_str(),
            _ => return json_msg(StatusCode::BAD_REQUEST, "Invalid visibility"),
        }
    };

    let tags: Option<Vec<String>> = if tags_str.is_empty() {
        None
    } else {
        match serde_json::from_str::<Vec<String>>(&tags_str) {
            Ok(t) => Some(t),
            Err(_) => return json_msg(StatusCode::BAD_REQUEST, "Invalid tags"),
        }
    };

    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let playlist_id = if playlist_id_str.is_empty() {
        None
    } else {
        let Ok(pid) = Uuid::parse_str(&playlist_id_str) else {
            return json_msg(StatusCode::BAD_REQUEST, "Invalid playlist ID");
        };
        let owner = sqlx::query_scalar::<_, Uuid>("SELECT owner_id FROM playlists WHERE id = $1")
            .bind(pid)
            .fetch_optional(db)
            .await;
        match owner {
            Ok(Some(o)) if o == auth.user_id => Some(pid),
            Ok(Some(_)) => {
                return json_msg(
                    StatusCode::FORBIDDEN,
                    "Not authorized to add to this playlist",
                );
            }
            _ => return json_msg(StatusCode::NOT_FOUND, "Playlist not found"),
        }
    };

    let thumb_url = if let Some(bytes) = thumb_bytes {
        match upload_image(&bytes, &state.config.freeimage_api_key).await {
            Ok(u) => Some(u),
            Err(_) => return json_msg(StatusCode::BAD_GATEWAY, "Failed to upload thumbnail"),
        }
    } else {
        None
    };

    let streamtape_url = format!("https://streamtape.com/e/{video_id}/");
    let inserted = sqlx::query_as::<_, (Uuid, Option<DateTime<Utc>>)>(
        "INSERT INTO videos (title, description, file_id, thumbnail_url, category, tags, visibility, uploader_id, is_short, is_adult, streamtape_url, streamtape_status)
         VALUES ($1, $2, $3, $4, $5, $6, $7::video_visibility, $8, $9, $10, $11, 'active'::streamtape_status)
         RETURNING id, created_at",
    )
    .bind(&title)
    .bind((!description.is_empty()).then_some(description.clone()))
    .bind(&video_id)
    .bind(thumb_url.clone())
    .bind((!category.is_empty()).then_some(category.clone()))
    .bind(tags.clone())
    .bind(vis)
    .bind(auth.user_id)
    .bind(is_short)
    .bind(is_adult)
    .bind(&streamtape_url)
    .fetch_one(db)
    .await;

    let Ok((vid, created_at)) = inserted else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to save record");
    };

    let mut enriched_title = title.clone();
    let mut enriched_desc = description.clone();
    let mut enriched_thumb = thumb_url.clone();
    let mut enriched_tags = tags.clone().unwrap_or_default();
    if !is_adult && !is_short && state.config.tmdb_configured() {
        let res = tokio::time::timeout(
            Duration::from_secs(4),
            crate::tmdb::enrich_video(&state, vid, &title, false),
        )
        .await;
        if matches!(res, Ok(Ok(true)))
            && let Ok(Some((t, d, th, tg))) = sqlx::query_as::<
                _,
                (String, Option<String>, Option<String>, Option<Vec<String>>),
            >(
                "SELECT title, description, thumbnail_url, tags FROM videos WHERE id = $1",
            )
            .bind(vid)
            .fetch_optional(db)
            .await
        {
            enriched_title = t;
            enriched_desc = d.unwrap_or(enriched_desc);
            enriched_thumb = th.or(enriched_thumb);
            if let Some(tg) = tg {
                enriched_tags = tg;
            }
        }
    }
    invalidate_feed_cache(&state.cache).await;

    if let Some(pid) = playlist_id
        && sqlx::query(
            "INSERT INTO playlist_videos (playlist_id, video_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(pid)
        .bind(vid)
        .execute(db)
        .await
        .is_err()
    {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Video published, but failed to add it to the playlist",
        );
    }

    let vid_str = vid.to_string();
    if let Some(os) = &state.opensearch {
        let username = sqlx::query_scalar::<_, String>("SELECT username FROM users WHERE id = $1")
            .bind(auth.user_id)
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
        let _ = os
            .index_video(&VideoDocument {
                id: vid_str.clone(),
                file_id: video_id.clone(),
                title: enriched_title,
                description: enriched_desc,
                category,
                tags: enriched_tags,
                thumbnail_url: enriched_thumb.unwrap_or_default(),
                views: 0,
                is_short,
                is_adult,
                visibility: vis.to_string(),
                uploader_id: auth.user_id.to_string(),
                uploader_username: username,
                created_at,
            })
            .await;
    }

    if let Some(courier) = &state.courier {
        let ev = VideoLifecycleEvent {
            action: "created".to_string(),
            video_id: vid_str.clone(),
            timestamp: Utc::now(),
        };
        let _ = courier.publish(TOPIC_VIDEO_LIFECYCLE, &vid_str, &ev).await;
    }

    if vis == "public" {
        let state_bg = state.clone();
        let db_bg = db.clone();
        let uploader = auth.user_id;
        tokio::spawn(async move {
            let subs = sqlx::query_scalar::<_, Uuid>(
                "SELECT subscriber_id FROM subscriptions WHERE subscribed_to_id = $1",
            )
            .bind(uploader)
            .fetch_all(&db_bg)
            .await
            .unwrap_or_default();
            for sub_id in subs {
                create_and_whisper(&state_bg, sub_id, uploader, "new_video", Some(vid), None).await;
            }
        });
    }

    (
        StatusCode::CREATED,
        Json(json!({
            "message": "Video published successfully!",
            "video": { "id": vid_str },
        })),
    )
        .into_response()
}

/// `POST /api/videos/remote-upload/start`
pub async fn remote_upload_start(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<RemoteStartRequest>, JsonRejection>,
) -> Response {
    if let Some(resp) = check_kill_switch(&state, SWITCH_FREEZE_UPLOADS, auth.is_admin).await {
        return resp;
    }
    if !auth.is_admin
        && let Err(wait) = state.limiter.check_and_record(
            &format!("upload:{}", auth.user_id),
            15,
            Duration::from_secs(60),
        )
    {
        return too_many_requests("Remote upload rate limit exceeded.", wait);
    }

    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid request payload");
    };
    if let Err(err) = validate_public_video_url(&req.video_url).await {
        return json_msg(StatusCode::BAD_REQUEST, &err);
    }
    let clean_url = req.video_url.trim();
    let mut q = vec![("url", clean_url)];
    let folder = state.config.upload_folder_id.as_str();
    if !folder.is_empty() {
        q.push(("folder", folder));
    }
    match request_aura_api(Method::GET, "/remote/add", &q).await {
        Ok(body) => {
            let mut resp = (StatusCode::ACCEPTED, body).into_response();
            resp.headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            resp
        }
        Err(_) => json_msg(StatusCode::BAD_GATEWAY, "Failed to start remote upload"),
    }
}

/// `GET /api/videos/remote-upload/status`
pub async fn remote_upload_status(Query(q): Query<RemoteStatusQuery>) -> Response {
    let remote_id = q
        .id
        .filter(|s| !s.is_empty())
        .or_else(|| q.ids.filter(|s| !s.is_empty()))
        .unwrap_or_default();
    if remote_id.is_empty() {
        return json_msg(StatusCode::BAD_REQUEST, "Remote ID is required.");
    }
    match request_aura_api(Method::GET, "/remote/status", &[("id", remote_id.as_str())]).await {
        Ok(body) => {
            let mut resp = (StatusCode::OK, body).into_response();
            resp.headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            resp
        }
        Err(_) => json_msg(StatusCode::BAD_GATEWAY, "Failed to check status"),
    }
}

/// `POST /api/videos/remote-upload/batch`
pub async fn batch_remote_upload(
    State(state): State<AppState>,
    auth: AuthUser,
    payload: Result<Json<BatchRequest>, JsonRejection>,
) -> Response {
    if let Some(resp) = check_kill_switch(&state, SWITCH_FREEZE_UPLOADS, auth.is_admin).await {
        return resp;
    }
    if !auth.is_admin
        && let Err(wait) = state.limiter.check_and_record(
            &format!("upload:{}", auth.user_id),
            15,
            Duration::from_secs(60),
        )
    {
        return too_many_requests("Remote upload rate limit exceeded.", wait);
    }

    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid batch upload payload");
    };
    if req.items.is_empty() {
        return json_msg(
            StatusCode::BAD_REQUEST,
            "At least one video item is required",
        );
    }

    let Some(courier) = state.courier.clone() else {
        return json_msg(
            StatusCode::SERVICE_UNAVAILABLE,
            "Batch upload queue (Kafka) is not configured",
        );
    };

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let batch_id = format!("batch-{nanos}");
    let user_id = auth.user_id.to_string();
    let playlist_id = req.playlist_id;
    let category = req.category;
    let visibility = req.visibility;
    let is_short = req.is_short;
    let is_adult = req.is_adult;

    // Validate URLs and publish to Kafka concurrently (bounded) so large batches return fast.
    let results: Vec<bool> = stream::iter(req.items.into_iter().enumerate())
        .map(|(idx, item)| {
            let courier = courier.clone();
            let batch_id = batch_id.clone();
            let user_id = user_id.clone();
            let playlist_id = playlist_id.clone();
            let category = category.clone();
            let visibility = visibility.clone();
            async move {
                let title = if !item.title.trim().is_empty() {
                    item.title.trim().to_string()
                } else {
                    item.movie_title.trim().to_string()
                };
                let video_url = if !item.video_url.trim().is_empty() {
                    item.video_url.trim().to_string()
                } else {
                    item.download_link.trim().to_string()
                };
                if title.is_empty()
                    || video_url.is_empty()
                    || validate_public_video_url(&video_url).await.is_err()
                {
                    return false;
                }

                let job_id = format!("{batch_id}-{idx}");
                let event = BatchUploadJobEvent {
                    job_id: job_id.clone(),
                    user_id,
                    playlist_id,
                    title,
                    video_url,
                    category,
                    visibility,
                    is_short,
                    is_adult,
                    timestamp: Utc::now(),
                };

                courier
                    .publish(TOPIC_BATCH_UPLOAD_JOBS, &job_id, &event)
                    .await
                    .is_ok()
            }
        })
        .buffer_unordered(16)
        .collect()
        .await;

    let enqueued = results.iter().filter(|&&ok| ok).count();
    let skipped = results.len() - enqueued;

    (
        StatusCode::ACCEPTED,
        Json(json!({
            "message": "Batch upload queued successfully",
            "batchId": batch_id,
            "enqueuedCount": enqueued,
            "skippedCount": skipped,
        })),
    )
        .into_response()
}
