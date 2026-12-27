//! Doors — router hub connecting every API doorway plus `/api/health`.

mod chatter;
mod cinema;
mod compass;
mod dock;
mod gallery;
mod mixtapes;
mod neighbors;
mod studio;
mod treetop;
mod welcome;
pub mod whispers;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use serde_json::json;

use crate::heart::AppState;
use crate::switches;

pub fn json_msg(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "message": message }))).into_response()
}

pub fn build_router(state: AppState) -> Router {
    let auth_routes = Router::new()
        .route("/register", post(welcome::register))
        .route("/login", post(welcome::login))
        .route("/logout", post(welcome::logout))
        .route("/check-email", post(welcome::check_email))
        .route("/check-username", post(welcome::check_username))
        .route("/me", get(welcome::me));

    let video_routes = Router::new()
        .route("/", get(cinema::list_videos))
        .route("/search", get(cinema::search_videos))
        .route("/recommendations", get(compass::recommendations))
        .route("/suggestions", get(compass::suggestions))
        .route("/stream/{id}", get(gallery::stream_video))
        .route("/remote-upload/status", get(dock::remote_upload_status))
        .route("/remote-upload/start", post(dock::remote_upload_start))
        .route("/remote-upload/batch", post(dock::batch_remote_upload))
        .route("/refresh-expired", post(cinema::trigger_refresh_expired))
        .route("/get-upload-url", get(dock::get_upload_url))
        .route("/upload-chunk", post(dock::upload_chunk))
        .route("/create-record", post(dock::create_record))
        .route("/feed/subscriptions", get(cinema::subscription_feed))
        .route(
            "/bulk",
            put(studio::bulk_update_visibility).delete(studio::bulk_delete_videos),
        )
        .route("/bulk-adult", put(studio::bulk_update_adult))
        .route("/{id}/thumbnail", get(gallery::get_video_thumbnail))
        .route(
            "/{id}/update-thumbnail",
            post(gallery::update_video_thumbnail),
        )
        .route("/{id}/tmdb", post(cinema::match_video_tmdb))
        .route(
            "/{id}",
            get(cinema::get_video)
                .put(cinema::update_video)
                .delete(cinema::delete_video),
        )
        .route("/{id}/like", post(cinema::toggle_like))
        .route("/{id}/view", post(cinema::record_view));

    let users_routes = Router::new()
        .route("/profile/{identifier}", get(neighbors::get_profile))
        .route("/profile/image", post(gallery::upload_avatar))
        .route("/{id}", get(neighbors::get_user))
        .route("/{id}/subscribe", post(neighbors::toggle_subscription))
        .route("/me", put(neighbors::update_user))
        .route("/profile", put(neighbors::update_profile))
        .route("/security", put(neighbors::update_profile));

    let user_routes = Router::new()
        .route(
            "/history",
            get(neighbors::get_watch_history).delete(neighbors::delete_watch_history),
        )
        .route(
            "/watch-later",
            get(neighbors::get_watch_later)
                .post(neighbors::toggle_watch_later)
                .delete(neighbors::delete_watch_later),
        )
        .route("/profile", put(neighbors::update_profile))
        .route("/security", put(neighbors::update_profile))
        .route("/profile/image", post(gallery::upload_avatar));

    let comments_routes = Router::new()
        .route("/", post(chatter::create_comment))
        .route("/{id}/replies", get(chatter::list_replies))
        .route(
            "/{id}",
            get(chatter::list_comments)
                .put(chatter::update_comment)
                .delete(chatter::delete_comment),
        );

    let playlist_routes = Router::new()
        .route(
            "/",
            get(mixtapes::list_playlists)
                .post(mixtapes::create_playlist)
                .put(mixtapes::update_playlist_collection),
        )
        .route("/my-playlists", get(mixtapes::list_playlists))
        .route(
            "/{id}",
            get(mixtapes::get_playlist)
                .put(mixtapes::update_playlist)
                .delete(mixtapes::delete_playlist),
        )
        .route("/{id}/videos", post(mixtapes::toggle_playlist_video));

    let notifications_routes = Router::new()
        .route("/stream", get(whispers::stream_notifications))
        .route(
            "/",
            get(whispers::list_notifications)
                .post(whispers::mark_all_read)
                .delete(whispers::clear_notifications),
        )
        .route("/read-all", post(whispers::mark_all_read))
        .route(
            "/{id}/read",
            post(whispers::mark_one_read).patch(whispers::mark_one_read),
        )
        .route(
            "/{id}",
            axum::routing::delete(whispers::delete_notification),
        );

    let creator_routes = Router::new()
        .route("/dashboard", get(studio::dashboard))
        .route("/analytics", get(studio::analytics))
        .route(
            "/videos/bulk",
            put(studio::bulk_update_visibility).delete(studio::bulk_delete_videos),
        )
        .route("/videos/bulk-adult", put(studio::bulk_update_adult))
        .route("/videos/bulk/adult", put(studio::bulk_update_adult));

    let admin_routes = Router::new()
        .route("/stats", get(treetop::stats))
        .route("/videos", get(treetop::list_videos))
        .route(
            "/videos/{id}",
            put(treetop::update_video).delete(treetop::delete_video),
        )
        .route("/users", get(treetop::list_users))
        .route("/users/{id}/role", put(treetop::update_user_role))
        .route("/users/{id}", axum::routing::delete(treetop::delete_user))
        .route(
            "/actions/refresh-cycle",
            post(treetop::trigger_refresh_cycle),
        )
        .route("/tmdb/status", get(treetop::tmdb_status))
        .route(
            "/actions/tmdb-backfill",
            post(treetop::trigger_tmdb_backfill),
        )
        .route("/actions/flush-cache", post(treetop::flush_cache))
        .route("/actions/wipe-all", post(treetop::wipe_all_data))
        .route("/forager", get(treetop::forager_status))
        .route("/forager/run", post(treetop::forager_run))
        .route("/forager/stop", post(treetop::forager_stop))
        .route("/forager/pause", post(treetop::forager_pause))
        .route(
            "/kill-switches",
            get(treetop::get_kill_switches).post(treetop::toggle_kill_switch),
        );

    let api = Router::new()
        .route("/health", get(health))
        .route("/system/status", get(switches::public_system_status))
        .route("/search/autocomplete", get(cinema::autocomplete))
        .route("/tmdb/search", get(cinema::tmdb_search))
        .route("/thumbnail/{seed}", get(gallery::dynamic_thumbnail))
        .nest("/auth", auth_routes)
        .nest("/videos", video_routes)
        .nest("/users", users_routes)
        .nest("/user", user_routes)
        .nest("/comments", comments_routes)
        .nest("/playlists", playlist_routes)
        .nest("/notifications", notifications_routes)
        .nest("/creator", creator_routes)
        .nest("/admin", admin_routes)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            switches::maintenance_mode_middleware,
        ));

    Router::new()
        .route("/api/avatar/{seed}", get(gallery::avatar_svg))
        .route("/api/upload/avatar", post(gallery::upload_avatar))
        .nest("/api", api)
        .with_state(state)
}

/// `GET /api/health`
pub async fn health(State(state): State<AppState>) -> Response {
    let mut db_status = "disabled";
    if let Some(db) = &state.db {
        if let Err(err) = sqlx::query("SELECT 1").execute(db).await {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({
                    "status": "degraded",
                    "error": format!("database ping failed: {err}"),
                })),
            )
                .into_response();
        }
        db_status = "connected";
    }

    let mut cache_status = "disabled";
    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        if let Err(err) = redis::cmd("PING").query_async::<String>(&mut conn).await {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({
                    "status": "degraded",
                    "error": format!("cache ping failed: {err}"),
                })),
            )
                .into_response();
        }
        cache_status = "connected";
    }

    Json(json!({
        "status": "ok",
        "database": db_status,
        "cache": cache_status,
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use crate::pantry::Config;
    use crate::velvet_rope::VelvetRope;

    #[test]
    fn router_registers_without_conflicts() {
        let state = AppState {
            db: None,
            cache: None,
            opensearch: None,
            courier: None,
            forager: Arc::new(crate::forager::ForagerHandle::disabled()),
            config: Arc::new(Config {
                database_url: String::new(),
                valkey_url: String::new(),
                port: 0,
                jwt_secret: "test".to_string(),
                allowed_origins: vec![],
                opensearch_url: String::new(),
                opensearch_user: String::new(),
                opensearch_password: String::new(),
                opensearch_insecure: false,
                kafka_brokers: vec![],
                kafka_user: String::new(),
                kafka_password: String::new(),
                kafka_auth_method: String::new(),
                kafka_insecure: false,
                upload_folder_id: String::new(),
                freeimage_api_key: String::new(),
                tmdb_read_token: String::new(),
                tmdb_api_key: String::new(),
                mongo_uri: String::new(),
                mongo_collection: "links".to_string(),
                mongo_sync_collection: "synced_titles".to_string(),
                mongo_sync_uploader_id: String::new(),
                mongo_sync_category: "Other".to_string(),
                mongo_sync_visibility: "public".to_string(),
                mongo_sync_is_adult: true,
                mongo_sync_is_short: false,
            }),
            limiter: VelvetRope::new(),
            whispers: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        };
        let _ = build_router(state);
    }
}
