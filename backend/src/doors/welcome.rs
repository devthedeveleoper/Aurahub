//! Welcome door — register, login, logout, availability checks, and `/me`.

use std::time::Duration;

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use serde::Deserialize;
use serde_json::json;
use sqlx::FromRow;
use uuid::Uuid;

use crate::bouncer::{AuthUser, JWT_COOKIE_NAME, sign_token};
use crate::doors::json_msg;
use crate::heart::AppState;
use crate::switches::{SWITCH_FREEZE_REGISTRATION, check_kill_switch};
use crate::velvet_rope::{ClientIp, too_many_requests};

const BCRYPT_COST: u32 = 10;

#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub avatar: String,
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct CheckEmailRequest {
    #[serde(default)]
    pub email: String,
}

#[derive(Debug, Deserialize)]
pub struct CheckUsernameRequest {
    #[serde(default)]
    pub username: String,
}

#[derive(Debug, FromRow)]
struct UserRow {
    id: Uuid,
    email: String,
    password: String,
    username: String,
    avatar: Option<String>,
    banner: Option<String>,
    bio: Option<String>,
    show_adult_content: Option<bool>,
    is_admin: Option<bool>,
}

fn build_jwt_cookie(value: String, clear: bool) -> Cookie<'static> {
    let max_age = if clear {
        time::Duration::seconds(-3600)
    } else {
        time::Duration::days(7)
    };
    Cookie::build((JWT_COOKIE_NAME, value))
        .path("/")
        .max_age(max_age)
        .http_only(true)
        .secure(true)
        .same_site(SameSite::None)
        .build()
}

/// `POST /api/auth/register`
pub async fn register(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    payload: Result<Json<RegisterRequest>, JsonRejection>,
) -> Response {
    if let Some(resp) = check_kill_switch(&state, SWITCH_FREEZE_REGISTRATION, false).await {
        return resp;
    }
    if let Err(wait) =
        state
            .limiter
            .check_and_record(&format!("reg:{ip}"), 5, Duration::from_secs(600))
    {
        return too_many_requests("Too many registration attempts.", wait);
    }

    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid request payload");
    };
    let username = req.username.trim().to_string();
    let email = req.email.trim().to_lowercase();
    if username.is_empty() || email.is_empty() || req.password.is_empty() {
        return json_msg(StatusCode::BAD_REQUEST, "All fields are required.");
    }

    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let email_exists: bool = match sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE email = $1)")
        .bind(&email)
        .fetch_one(db)
        .await
    {
        Ok(v) => v,
        Err(_) => return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to check email"),
    };
    if email_exists {
        return json_msg(StatusCode::CONFLICT, "User with this email already exists.");
    }

    let username_exists: bool =
        match sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE username = $1)")
            .bind(&username)
            .fetch_one(db)
            .await
        {
            Ok(v) => v,
            Err(_) => {
                return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to check username");
            }
        };
    if username_exists {
        return json_msg(StatusCode::CONFLICT, "Username is already taken.");
    }

    let password = req.password;
    let hashed = match tokio::task::spawn_blocking(move || bcrypt::hash(password, BCRYPT_COST)).await {
        Ok(Ok(h)) => h,
        _ => return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Error hashing password"),
    };

    let avatar = if req.avatar.is_empty() {
        format!("/api/avatar/{}", urlencoding::encode(&username))
    } else {
        req.avatar
    };

    let row = sqlx::query_as::<_, (Uuid, String, String, Option<bool>)>(
        "INSERT INTO users (email, password, username, avatar) VALUES ($1, $2, $3, $4) RETURNING id, username, email, is_admin",
    )
    .bind(&email)
    .bind(&hashed)
    .bind(&username)
    .bind(&avatar)
    .fetch_one(db)
    .await;

    match row {
        Ok((id, username, email, is_admin)) => (
            StatusCode::CREATED,
            Json(json!({
                "message": "User created successfully.",
                "user": {
                    "id": id.to_string(),
                    "username": username,
                    "email": email,
                    "isAdmin": is_admin.unwrap_or(false),
                }
            })),
        )
            .into_response(),
        Err(err) => {
            tracing::error!("CreateUser error: {err}");
            json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Failed to create user")
        }
    }
}

/// `POST /api/auth/login`
pub async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    jar: CookieJar,
    payload: Result<Json<LoginRequest>, JsonRejection>,
) -> Response {
    let login_key = format!("login:{ip}");
    if let Err(wait) = state.limiter.peek(&login_key, 10, Duration::from_secs(300)) {
        return too_many_requests("Too many failed login attempts.", wait);
    }

    let Ok(Json(req)) = payload else {
        return json_msg(StatusCode::BAD_REQUEST, "Invalid request payload");
    };
    let email = req.email.trim().to_lowercase();
    if email.is_empty() || req.password.is_empty() {
        return json_msg(StatusCode::BAD_REQUEST, "Email and password are required");
    }

    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let user = match sqlx::query_as::<_, UserRow>(
        "SELECT id, email, password, username, avatar, banner, bio, show_adult_content, is_admin FROM users WHERE email = $1",
    )
    .bind(&email)
    .fetch_optional(db)
    .await
    {
        Ok(Some(u)) => u,
        _ => {
            state.limiter.record(&login_key);
            return json_msg(StatusCode::UNAUTHORIZED, "Invalid credentials");
        }
    };

    let password = req.password;
    let hash = user.password.clone();
    let valid = tokio::task::spawn_blocking(move || bcrypt::verify(password, &hash).unwrap_or(false))
        .await
        .unwrap_or(false);
    if !valid {
        state.limiter.record(&login_key);
        return json_msg(StatusCode::UNAUTHORIZED, "Invalid credentials");
    }

    if state.config.jwt_secret.is_empty() {
        return json_msg(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Authentication is not configured",
        );
    }

    let is_admin = user.is_admin.unwrap_or(false);
    let Ok(token) = sign_token(user.id, is_admin, &state.config.jwt_secret) else {
        return json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Could not login");
    };

    let jar = jar.add(build_jwt_cookie(token.clone(), false));
    (
        jar,
        Json(json!({
            "message": "success",
            "token": token,
            "user": {
                "id": user.id.to_string(),
                "username": user.username,
                "email": user.email,
                "avatar": user.avatar.unwrap_or_default(),
                "showAdultContent": user.show_adult_content.unwrap_or(false),
                "isAdmin": is_admin,
            }
        })),
    )
        .into_response()
}

/// `POST /api/auth/logout`
pub async fn logout(jar: CookieJar) -> impl IntoResponse {
    let jar = jar.add(build_jwt_cookie(String::new(), true));
    (jar, Json(json!({ "message": "Logged out successfully" })))
}

/// `GET /api/auth/me`
pub async fn me(State(state): State<AppState>, auth: AuthUser) -> Response {
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };

    let user = sqlx::query_as::<_, UserRow>(
        "SELECT id, email, password, username, avatar, banner, bio, show_adult_content, is_admin FROM users WHERE id = $1",
    )
    .bind(auth.user_id)
    .fetch_optional(db)
    .await;

    match user {
        Ok(Some(u)) => Json(json!({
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
        _ => json_msg(StatusCode::NOT_FOUND, "User not found"),
    }
}

/// `POST /api/auth/check-email`
pub async fn check_email(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    payload: Result<Json<CheckEmailRequest>, JsonRejection>,
) -> Response {
    if let Err(wait) =
        state
            .limiter
            .check_and_record(&format!("check:{ip}"), 30, Duration::from_secs(60))
    {
        return too_many_requests("Too many lookup requests.", wait);
    }
    let Ok(Json(req)) = payload else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "available": false, "message": "Invalid request" })),
        )
            .into_response();
    };
    if req.email.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "available": false, "message": "Email is required." })),
        )
            .into_response();
    }
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    match sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM users WHERE email = $1)")
        .bind(&req.email)
        .fetch_one(db)
        .await
    {
        Ok(true) => Json(json!({
            "available": false,
            "message": "An account with this email already exists."
        }))
        .into_response(),
        Ok(false) => Json(json!({ "available": true })).into_response(),
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Server error"),
    }
}

/// `POST /api/auth/check-username`
pub async fn check_username(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    payload: Result<Json<CheckUsernameRequest>, JsonRejection>,
) -> Response {
    if let Err(wait) =
        state
            .limiter
            .check_and_record(&format!("check:{ip}"), 30, Duration::from_secs(60))
    {
        return too_many_requests("Too many lookup requests.", wait);
    }
    let Ok(Json(req)) = payload else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "available": false, "message": "Invalid request" })),
        )
            .into_response();
    };
    if req.username.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "available": false, "message": "Username is required." })),
        )
            .into_response();
    }
    let Some(db) = &state.db else {
        return json_msg(StatusCode::SERVICE_UNAVAILABLE, "Database unavailable");
    };
    match sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM users WHERE username = $1)")
        .bind(&req.username)
        .fetch_one(db)
        .await
    {
        Ok(true) => Json(json!({
            "available": false,
            "message": "Username is already taken."
        }))
        .into_response(),
        Ok(false) => Json(json!({ "available": true })).into_response(),
        Err(_) => json_msg(StatusCode::INTERNAL_SERVER_ERROR, "Server error"),
    }
}
