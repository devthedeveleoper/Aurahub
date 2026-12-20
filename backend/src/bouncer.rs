//! Bouncer — friendly VIP pass checker (JWT signing, verification, extractors).

use axum::Json;
use axum::extract::FromRequestParts;
use axum::http::header::{AUTHORIZATION, COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{Duration, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::heart::AppState;

pub const JWT_COOKIE_NAME: &str = "jwt";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    #[serde(rename = "isAdmin", default)]
    pub is_admin: bool,
    pub exp: usize,
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user_id: Uuid,
    #[allow(dead_code)]
    pub is_admin: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct OptionalAuthUser(pub Option<AuthUser>);

pub fn sign_token(user_id: Uuid, is_admin: bool, secret: &str) -> Result<String, jsonwebtoken::errors::Error> {
    let exp = (Utc::now() + Duration::days(7)).timestamp() as usize;
    let claims = Claims {
        sub: user_id.to_string(),
        is_admin,
        exp,
    };
    encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
}

pub fn verify_token(token: &str, secret: &str) -> Result<Claims, jsonwebtoken::errors::Error> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )
    .map(|data| data.claims)
}

pub fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let header = headers.get(COOKIE)?.to_str().ok()?;
    for part in header.split(';') {
        if let Some((k, v)) = part.trim().split_once('=')
            && k == name
            && !v.is_empty()
        {
            return Some(v.to_string());
        }
    }
    None
}

pub fn extract_token_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(tok) = extract_cookie(headers, JWT_COOKIE_NAME) {
        return Some(tok);
    }
    if let Some(auth) = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok())
        && let Some(tok) = auth.strip_prefix("Bearer ")
        && !tok.is_empty()
    {
        return Some(tok.to_string());
    }
    None
}

fn extract_token_from_parts(parts: &Parts, allow_query: bool) -> Option<String> {
    if let Some(tok) = extract_token_from_headers(&parts.headers) {
        return Some(tok);
    }
    if allow_query && let Some(query) = parts.uri.query() {
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=')
                && k == "token"
                && !v.is_empty()
            {
                return Some(urlencoding::decode(v).ok()?.into_owned());
            }
        }
    }
    None
}

fn auth_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "message": message }))).into_response()
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let Some(token) = extract_token_from_parts(parts, true) else {
            return Err(auth_error(StatusCode::UNAUTHORIZED, "Unauthorized"));
        };
        if state.config.jwt_secret.is_empty() {
            return Err(auth_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Authentication is not configured",
            ));
        }
        let claims = verify_token(&token, &state.config.jwt_secret)
            .map_err(|_| auth_error(StatusCode::UNAUTHORIZED, "Invalid token"))?;
        let user_id = Uuid::parse_str(&claims.sub)
            .map_err(|_| auth_error(StatusCode::UNAUTHORIZED, "Invalid user ID"))?;

        Ok(Self {
            user_id,
            is_admin: claims.is_admin,
        })
    }
}

impl FromRequestParts<AppState> for OptionalAuthUser {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        if state.config.jwt_secret.is_empty() {
            return Ok(Self(None));
        }
        let Some(token) = extract_token_from_parts(parts, false) else {
            return Ok(Self(None));
        };
        let Ok(claims) = verify_token(&token, &state.config.jwt_secret) else {
            return Ok(Self(None));
        };
        let Ok(user_id) = Uuid::parse_str(&claims.sub) else {
            return Ok(Self(None));
        };
        Ok(Self(Some(AuthUser {
            user_id,
            is_admin: claims.is_admin,
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn jwt_round_trip() {
        let uid = Uuid::new_v4();
        let secret = "test-secret-key-for-unit-tests";
        let token = sign_token(uid, true, secret).expect("sign should succeed");
        let claims = verify_token(&token, secret).expect("verify should succeed");
        assert_eq!(claims.sub, uid.to_string());
        assert!(claims.is_admin);
        assert!(verify_token(&token, "wrong-secret").is_err());
    }

    #[test]
    fn extracts_cookie_over_bearer() {
        let mut headers = HeaderMap::new();
        headers.insert(COOKIE, HeaderValue::from_static("other=1; jwt=from-cookie"));
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer from-header"));
        assert_eq!(extract_token_from_headers(&headers).as_deref(), Some("from-cookie"));
    }
}
