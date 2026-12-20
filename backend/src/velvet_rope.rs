//! Velvet rope — lightweight in-memory sliding-window rate limiter.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header::RETRY_AFTER};
use axum::response::{IntoResponse, Response};
use serde_json::json;

#[derive(Clone)]
pub struct VelvetRope {
    buckets: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
}

impl Default for VelvetRope {
    fn default() -> Self {
        Self::new()
    }
}

impl VelvetRope {
    pub fn new() -> Self {
        Self {
            buckets: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Records a hit for `key`. Returns `Err(retry_after_secs)` if the sliding window is full.
    pub fn check_and_record(&self, key: &str, max: usize, window: Duration) -> Result<(), u64> {
        let now = Instant::now();
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.entry(key.to_string()).or_default();

        while let Some(&front) = entry.front() {
            if now.duration_since(front) >= window {
                entry.pop_front();
            } else {
                break;
            }
        }

        if entry.len() >= max {
            let oldest = *entry.front().unwrap_or(&now);
            let wait = window.saturating_sub(now.duration_since(oldest));
            return Err(wait.as_secs().max(1));
        }

        entry.push_back(now);
        Ok(())
    }

    /// Checks whether `key` is currently over the limit without recording a hit.
    pub fn peek(&self, key: &str, max: usize, window: Duration) -> Result<(), u64> {
        let now = Instant::now();
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = map.get_mut(key) else {
            return Ok(());
        };
        while let Some(&front) = entry.front() {
            if now.duration_since(front) >= window {
                entry.pop_front();
            } else {
                break;
            }
        }
        if entry.len() >= max {
            let oldest = *entry.front().unwrap_or(&now);
            let wait = window.saturating_sub(now.duration_since(oldest));
            return Err(wait.as_secs().max(1));
        }
        Ok(())
    }

    /// Records a failed attempt (used by login limiter so successes don't count).
    pub fn record(&self, key: &str) {
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(key.to_string()).or_default().push_back(Instant::now());
    }
}

pub fn is_private_or_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
        }
    }
}

/// Extracts real client IP, trusting forwarding headers only from loopback/private proxies.
pub fn client_ip(headers: &HeaderMap, peer: Option<ConnectInfo<SocketAddr>>) -> String {
    let direct = peer.map(|ConnectInfo(addr)| addr.ip());
    if let Some(ip) = direct
        && is_private_or_local_ip(ip)
    {
        if let Some(cf) = headers
            .get("cf-connecting-ip")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            && cf.parse::<IpAddr>().is_ok()
        {
            return cf.to_string();
        }
        if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok())
            && let Some(first) = xff.split(',').next().map(str::trim)
            && first.parse::<IpAddr>().is_ok()
        {
            return first.to_string();
        }
        if let Some(xri) = headers
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            && xri.parse::<IpAddr>().is_ok()
        {
            return xri.to_string();
        }
    }

    direct
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "127.0.0.1".to_string())
}

/// Axum extractor resolving the real client IP from `ConnectInfo` and trusted forwarding headers.
#[derive(Debug, Clone)]
pub struct ClientIp(pub String);

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>().copied();
        Ok(Self(client_ip(&parts.headers, peer)))
    }
}

pub fn too_many_requests(message: &str, retry_after_secs: u64) -> Response {
    let mut resp = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({
            "error": "rate_limit_exceeded",
            "message": format!("{message} Please try again in {retry_after_secs} seconds."),
            "retryAfter": retry_after_secs,
        })),
    )
        .into_response();
    if let Ok(val) = HeaderValue::from_str(&retry_after_secs.to_string()) {
        resp.headers_mut().insert(RETRY_AFTER, val);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_sliding_window() {
        let rope = VelvetRope::new();
        let w = Duration::from_secs(60);
        assert!(rope.check_and_record("k", 2, w).is_ok());
        assert!(rope.check_and_record("k", 2, w).is_ok());
        assert!(rope.check_and_record("k", 2, w).is_err());
    }

    #[test]
    fn trusts_xff_only_from_local_proxy() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.5, 10.0.0.1"));

        let local = ConnectInfo("127.0.0.1:4000".parse::<SocketAddr>().unwrap());
        assert_eq!(client_ip(&headers, Some(local)), "203.0.113.5");

        let public = ConnectInfo("198.51.100.7:4000".parse::<SocketAddr>().unwrap());
        assert_eq!(client_ip(&headers, Some(public)), "198.51.100.7");
    }
}
