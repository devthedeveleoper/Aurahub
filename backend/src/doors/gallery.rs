//! Gallery door — identicon avatars, dynamic SVG thumbnails, image uploads, and stream redirects.

use axum::Json;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use redis::AsyncCommands;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::bouncer::{AuthUser, OptionalAuthUser};
use crate::doors::json_msg;
use crate::heart::AppState;
use crate::stream_buddy::{fetch_aura_thumbnail, resolve_streamtape_direct_url, upload_image};
use crate::switches::{SWITCH_FREEZE_STREAMING, SWITCH_FREEZE_UPLOADS, check_kill_switch};

const MAX_IMAGE_BYTES: usize = 10 << 20;

#[derive(Debug, Deserialize)]
pub struct ThumbnailQuery {
    pub title: Option<String>,
    pub category: Option<String>,
}

fn fnv1a(s: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for b in s.bytes() {
        hash ^= b as u32;
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn generate_identicon_svg(seed: &str) -> String {
    let clean = seed.trim().to_lowercase();
    let clean = if clean.is_empty() { "user" } else { &clean };

    let mut bytes = Vec::with_capacity(16);
    for suffix in ["", "_prime", "_seed", "_identicon"] {
        let h = fnv1a(&format!("{clean}{suffix}"));
        bytes.extend_from_slice(&h.to_le_bytes());
    }

    let hue = (((bytes[0] as u32) << 8) | bytes[1] as u32) % 360;
    let sat = 65 + (bytes[2] as u32 % 20);
    let light = 44 + (bytes[3] as u32 % 14);
    let fg = format!("hsl({hue}, {sat}%, {light}%)");

    let cell = 70;
    let margin = 35;
    let size = margin * 2 + cell * 5;
    let mut rects = String::new();
    let mut filled = 0;

    for row in 0..5 {
        for col in 0..3 {
            let idx = row * 3 + col;
            if (bytes[idx % bytes.len()] as usize + idx).is_multiple_of(2) {
                filled += 1;
                let y = margin + row * cell;
                let x1 = margin + col * cell;
                rects.push_str(&format!(
                    r#"<rect x="{x1}" y="{y}" width="{cell}" height="{cell}" fill="{fg}"/>"#
                ));
                if col < 2 {
                    let x2 = margin + (4 - col) * cell;
                    rects.push_str(&format!(
                        r#"<rect x="{x2}" y="{y}" width="{cell}" height="{cell}" fill="{fg}"/>"#
                    ));
                }
            }
        }
    }
    if filled == 0 {
        let c = margin + 2 * cell;
        rects.push_str(&format!(
            r#"<rect x="{c}" y="{c}" width="{cell}" height="{cell}" fill="{fg}"/>"#
        ));
    }

    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size} {size}" width="100%" height="100%">
  <rect width="{size}" height="{size}" fill="#f1f3f5" rx="60"/>
  {rects}
</svg>"##
    )
}

fn svg_response(svg: String) -> Response {
    let mut resp = (StatusCode::OK, svg).into_response();
    resp.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("image/svg+xml; charset=utf-8"),
    );
    resp.headers_mut().insert(
        CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    resp
}

/// `GET /api/avatar/:seed`
pub async fn avatar_svg(Path(seed): Path<String>) -> Response {
    svg_response(generate_identicon_svg(&seed))
}

/// `POST /api/upload/avatar`, `/api/users/profile/image`, `/api/user/profile/image`
pub async fn upload_avatar(
    State(state): State<AppState>,
    auth: AuthUser,
    mut multipart: Multipart,
) -> Response {
    if let Some(resp) = check_kill_switch(&state, SWITCH_FREEZE_UPLOADS, auth.is_admin).await {
        return resp;
    }

    let mut image_data: Option<Vec<u8>> = None;
    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or_default();
        if matches!(name, "avatar" | "image" | "file") {
            let Ok(bytes) = field.bytes().await else {
                return json_msg(StatusCode::BAD_REQUEST, "Failed to read file");
            };
            if bytes.len() > MAX_IMAGE_BYTES {
                return json_msg(StatusCode::BAD_REQUEST, "Invalid avatar file");
            }
            image_data = Some(bytes.to_vec());
            break;
        }
    }
    let Some(data) = image_data else {
        return json_msg(StatusCode::BAD_REQUEST, "No file uploaded");
    };

    match upload_image(&data, &state.config.freeimage_api_key).await {
        Ok(url) => Json(json!({ "url": url })).into_response(),
        Err((code, msg)) => json_msg(
            StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_GATEWAY),
            &msg,
        ),
    }
}

/// `GET /api/thumbnail/:seed`
pub async fn dynamic_thumbnail(
    Path(seed): Path<String>,
    Query(q): Query<ThumbnailQuery>,
) -> Response {
    let mut title = q.title.unwrap_or_default();
    if title.is_empty() {
        title = seed;
    }
    if title.is_empty() || title == "default" {
        title = "Aurahub Video".to_string();
    }
    let category = q
        .category
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "Video".to_string());

    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 720">
<defs><linearGradient id="bg" x1="0" y1="0" x2="1" y2="1"><stop stop-color="#101827"/><stop offset="1" stop-color="#4f46e5"/></linearGradient></defs>
<rect width="1280" height="720" fill="url(#bg)"/>
<circle cx="1080" cy="130" r="220" fill="#fff" opacity=".06"/>
<text x="80" y="510" fill="#fff" font-family="Arial,sans-serif" font-size="26" opacity=".8">{}</text>
<text x="80" y="590" fill="#fff" font-family="Arial,sans-serif" font-size="54" font-weight="700">{}</text>
</svg>"##,
        escape_xml(&category.to_uppercase()),
        escape_xml(&title)
    );
    svg_response(svg)
}

/// `GET /api/videos/:id/thumbnail`
pub async fn get_video_thumbnail(
    State(state): State<AppState>,
    Path(id_str): Path<String>,
) -> Response {
    if id_str.is_empty() {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    }
    let cache_key = format!("thumbnail:{id_str}");
    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        if let Ok(cached) = conn.get::<_, String>(&cache_key).await
            && !cached.is_empty()
        {
            return Json(json!({ "thumbnailUrl": cached })).into_response();
        }
    }

    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let parsed_uuid = Uuid::parse_str(&id_str).ok();
    let row = sqlx::query_as::<_, (String, String, Option<String>, Option<String>)>(
        "SELECT file_id, title, category, thumbnail_url FROM videos
         WHERE ($1::uuid IS NOT NULL AND id = $1) OR file_id = $2 LIMIT 1",
    )
    .bind(parsed_uuid)
    .bind(&id_str)
    .fetch_optional(db)
    .await;

    let Ok(Some((file_id, title, category, thumb))) = row else {
        return json_msg(StatusCode::NOT_FOUND, "Video not found");
    };

    let mut final_url = thumb.unwrap_or_default();
    if final_url.is_empty() && !file_id.is_empty()
        && let Some(u) = fetch_aura_thumbnail(&file_id).await
    {
        final_url = u;
    }
    if final_url.is_empty() {
        let seed = if file_id.is_empty() {
            urlencoding::encode(&id_str).into_owned()
        } else {
            urlencoding::encode(&file_id).into_owned()
        };
        let mut qs = Vec::new();
        if !title.is_empty() {
            qs.push(format!("title={}", urlencoding::encode(&title)));
        }
        if let Some(cat) = category.filter(|c| !c.is_empty()) {
            qs.push(format!("category={}", urlencoding::encode(&cat)));
        }
        final_url = if qs.is_empty() {
            format!("/api/thumbnail/{seed}")
        } else {
            format!("/api/thumbnail/{seed}?{}", qs.join("&"))
        };
    }

    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        let _: Result<(), _> = conn.set_ex(&cache_key, &final_url, 24 * 60 * 60).await;
    }
    Json(json!({ "thumbnailUrl": final_url })).into_response()
}

/// `POST /api/videos/:id/update-thumbnail`
pub async fn update_video_thumbnail(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id_str): Path<String>,
    mut multipart: Multipart,
) -> Response {
    let Ok(video_id) = Uuid::parse_str(&id_str) else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid video ID");
    };
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    let uploader = sqlx::query_scalar::<_, Uuid>("SELECT uploader_id FROM videos WHERE id = $1")
        .bind(video_id)
        .fetch_optional(db)
        .await;
    let Ok(Some(uploader_id)) = uploader else {
        return json_msg(StatusCode::NOT_FOUND, "Video not found");
    };
    if uploader_id != auth.user_id {
        return json_msg(StatusCode::FORBIDDEN, "User not authorized");
    }

    let mut image_bytes: Option<Vec<u8>> = None;
    while let Ok(Some(field)) = multipart.next_field().await {
        if field.name() == Some("thumbnailFile") {
            let Ok(bytes) = field.bytes().await else {
                return json_msg(StatusCode::BAD_REQUEST, "Failed to read thumbnail");
            };
            if bytes.len() > MAX_IMAGE_BYTES {
                return json_msg(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "Thumbnail exceeds the 10 MB limit",
                );
            }
            image_bytes = Some(bytes.to_vec());
            break;
        }
    }
    let Some(bytes) = image_bytes else {
        return json_msg(StatusCode::BAD_REQUEST, "Thumbnail file is required.");
    };

    let thumbnail_url = match upload_image(&bytes, &state.config.freeimage_api_key).await {
        Ok(u) => u,
        Err((_, msg)) => return json_msg(StatusCode::BAD_GATEWAY, &msg),
    };

    if sqlx::query(
        "UPDATE videos SET thumbnail_url = $2, updated_at = CURRENT_TIMESTAMP WHERE id = $1",
    )
    .bind(video_id)
    .bind(&thumbnail_url)
    .execute(db)
    .await
    .is_err()
    {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to update thumbnail",
        );
    }

    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        let _: Result<(), _> = conn.del(format!("thumbnail:{id_str}")).await;
    }
    Json(json!({ "thumbnailUrl": thumbnail_url })).into_response()
}

/// `GET /api/videos/stream/:id`
pub async fn stream_video(
    State(state): State<AppState>,
    OptionalAuthUser(viewer): OptionalAuthUser,
    Path(id): Path<String>,
) -> Response {
    let is_admin = viewer.is_some_and(|v| v.is_admin);
    if let Some(resp) = check_kill_switch(&state, SWITCH_FREEZE_STREAMING, is_admin).await {
        return resp;
    }
    if id.is_empty() {
        return (StatusCode::BAD_REQUEST, "Invalid file ID").into_response();
    }
    let cache_key = format!("stream_url:{id}");
    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        if let Ok(cached) = conn.get::<_, String>(&cache_key).await
            && !cached.is_empty()
        {
            return Redirect::temporary(&cached).into_response();
        }
    }

    match resolve_streamtape_direct_url(&id).await {
        Ok(stream_url) => {
            if let Some(cache) = &state.cache {
                let mut conn = cache.clone();
                let _: Result<(), _> = conn.set_ex(&cache_key, &stream_url, 3 * 3600).await;
            }
            Redirect::temporary(&stream_url).into_response()
        }
        Err(err) => (
            StatusCode::BAD_GATEWAY,
            format!("Failed to resolve stream link: {err}"),
        )
            .into_response(),
    }
}
