//! Switches — little platform kill switches and maintenance mode guard.

use axum::Json;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use redis::AsyncCommands;
use serde_json::json;
use tracing::info;
use uuid::Uuid;

use crate::bouncer::{extract_token_from_headers, verify_token};
use crate::heart::AppState;

pub const SWITCH_MAINTENANCE_MODE: &str = "maintenance_mode";
pub const SWITCH_FREEZE_UPLOADS: &str = "freeze_uploads";
pub const SWITCH_FREEZE_REGISTRATION: &str = "freeze_registration";
pub const SWITCH_FREEZE_COMMENTS: &str = "freeze_comments";
pub const SWITCH_FREEZE_STREAMING: &str = "freeze_streaming";
pub const SWITCH_FORAGER_PAUSED: &str = "forager_paused";

pub const ALL_KILL_SWITCHES: [&str; 5] = [
    SWITCH_MAINTENANCE_MODE,
    SWITCH_FREEZE_UPLOADS,
    SWITCH_FREEZE_REGISTRATION,
    SWITCH_FREEZE_COMMENTS,
    SWITCH_FREEZE_STREAMING,
];

const CACHE_TTL_SECONDS: u64 = 24 * 60 * 60;

/// Checks Valkey (`system:flag:<key>`) first, falling back to PostgreSQL `system_settings`.
pub async fn is_kill_switch_active(state: &AppState, key: &str) -> bool {
    let valkey_key = format!("system:flag:{key}");

    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        if let Ok(val) = conn.get::<_, String>(&valkey_key).await {
            return val == "true" || val == "1";
        }
    }

    if let Some(db) = &state.db
        && let Ok(Some(val)) = sqlx::query_scalar::<_, String>(
            "SELECT value FROM system_settings WHERE key = $1",
        )
        .bind(key)
        .fetch_optional(db)
        .await
    {
        let active = val == "true" || val == "1";
        if let Some(cache) = &state.cache {
            let mut conn = cache.clone();
            let _: Result<(), _> = conn.set_ex(&valkey_key, val, CACHE_TTL_SECONDS).await;
        }
        return active;
    }

    false
}

/// Persists and caches a kill switch toggle in PostgreSQL and Valkey.
pub async fn set_kill_switch(
    state: &AppState,
    key: &str,
    enabled: bool,
    updated_by: Uuid,
) -> Result<(), sqlx::Error> {
    let val_str = if enabled { "true" } else { "false" };
    if let Some(db) = &state.db {
        sqlx::query(
            "INSERT INTO system_settings (key, value, updated_at, updated_by)
             VALUES ($1, $2, CURRENT_TIMESTAMP, $3)
             ON CONFLICT (key) DO UPDATE SET
               value = EXCLUDED.value,
               updated_at = CURRENT_TIMESTAMP,
               updated_by = EXCLUDED.updated_by",
        )
        .bind(key)
        .bind(val_str)
        .bind(updated_by)
        .execute(db)
        .await?;
    }
    if let Some(cache) = &state.cache {
        let mut conn = cache.clone();
        let _: Result<(), _> = conn.set(format!("system:flag:{key}"), val_str).await;
    }
    info!("[Superpower] Admin kill switch '{key}' set to {enabled} by {updated_by}");
    Ok(())
}

/// Returns a 503 response if the kill switch is engaged and caller is not an admin.
pub async fn check_kill_switch(state: &AppState, key: &str, is_admin: bool) -> Option<Response> {
    if is_admin || !is_kill_switch_active(state, key).await {
        return None;
    }

    let message = match key {
        SWITCH_MAINTENANCE_MODE => {
            "Platform is currently undergoing scheduled maintenance. Please check back shortly."
        }
        SWITCH_FREEZE_UPLOADS => {
            "Video uploads are temporarily disabled by platform administration."
        }
        SWITCH_FREEZE_REGISTRATION => {
            "New user registrations are temporarily closed by platform administration."
        }
        SWITCH_FREEZE_COMMENTS => {
            "Commenting is temporarily paused by platform administration."
        }
        _ => "This action is temporarily suspended by platform administration.",
    };

    Some(
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": "kill_switch_active",
                "flag": key,
                "message": message,
            })),
        )
            .into_response(),
    )
}

/// Halts mutating requests when `maintenance_mode` is engaged (admins & control paths bypass).
pub async fn maintenance_mode_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let method = req.method();
    if method == Method::GET || method == Method::HEAD || method == Method::OPTIONS {
        return next.run(req).await;
    }

    let path = req.uri().path();
    if path.starts_with("/api/auth/login")
        || path.starts_with("/api/auth/logout")
        || path.starts_with("/api/health")
        || path.starts_with("/api/system/")
        || path.starts_with("/api/admin/")
    {
        return next.run(req).await;
    }

    if !state.config.jwt_secret.is_empty()
        && let Some(token) = extract_token_from_headers(req.headers())
        && let Ok(claims) = verify_token(&token, &state.config.jwt_secret)
        && claims.is_admin
    {
        return next.run(req).await;
    }

    if is_kill_switch_active(&state, SWITCH_MAINTENANCE_MODE).await {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": "maintenance_mode_active",
                "flag": SWITCH_MAINTENANCE_MODE,
                "message": "Platform is currently under emergency maintenance. State modifications are temporarily restricted.",
            })),
        )
            .into_response();
    }

    next.run(req).await
}

/// `GET /api/system/status`
pub async fn public_system_status(State(state): State<AppState>) -> impl IntoResponse {
    let (m, u, r, comm, st) = tokio::join!(
        is_kill_switch_active(&state, SWITCH_MAINTENANCE_MODE),
        is_kill_switch_active(&state, SWITCH_FREEZE_UPLOADS),
        is_kill_switch_active(&state, SWITCH_FREEZE_REGISTRATION),
        is_kill_switch_active(&state, SWITCH_FREEZE_COMMENTS),
        is_kill_switch_active(&state, SWITCH_FREEZE_STREAMING),
    );

    let status = if m {
        "maintenance"
    } else if u || r || comm || st {
        "degraded"
    } else {
        "operational"
    };

    Json(json!({
        "status": status,
        "maintenanceMode": m,
        "maintenance_mode": m,
        "freezeUploads": u,
        "freeze_uploads": u,
        "freezeRegistration": r,
        "freeze_registration": r,
        "freezeComments": comm,
        "freeze_comments": comm,
        "freezeStreaming": st,
        "freeze_streaming": st,
    }))
}
