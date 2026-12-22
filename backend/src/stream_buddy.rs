//! Stream buddy — Aura/Streamtape worker client, FreeImage uploader, SSRF URL validator, and `robotlink` resolver.

use std::net::IpAddr;
use std::time::Duration;

use base64::Engine;
use reqwest::multipart::{Form, Part};
use reqwest::{Client, Method};
use serde_json::Value;

pub const AURA_API_BASE_URL: &str = "https://aurahub-api-hono.ashwathama249.workers.dev";
pub const FREEIMAGE_API_URL: &str = "https://freeimage.host/api/1/upload";

fn default_client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .expect("reqwest client")
}

pub fn upload_client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(600))
        .build()
        .expect("reqwest upload client")
}

/// Returns `true` when an upstream Aura/Streamtape error indicates a rate limit (403/429).
pub fn is_rate_limit_error(err: &str) -> bool {
    let lower = err.to_lowercase();
    lower.contains("rate limit")
        || lower.contains("too many requests")
        || lower.contains("status 429")
}

/// Calls the upstream Aura Cloudflare Worker (`method` + `path` + optional query pairs).
pub async fn request_aura_api(
    method: Method,
    path: &str,
    query: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    let url = format!("{AURA_API_BASE_URL}{path}");
    let client = default_client();
    let mut req = client.request(method, &url).header("Accept", "*/*");
    if !query.is_empty() {
        req = req.query(query);
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    let body = resp.bytes().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!(
            "upstream upload service returned error (status {status}): {}",
            String::from_utf8_lossy(&body)
        ));
    }
    Ok(body.to_vec())
}

/// Deletes a file from Streamtape via the Aura worker.
pub async fn delete_streamtape_file(file_id: &str) -> Result<(), String> {
    let clean = file_id.trim();
    if clean.is_empty() {
        return Ok(());
    }
    let path = format!("/fs/files/delete/{}", urlencoding::encode(clean));
    let body = request_aura_api(Method::DELETE, &path, &[]).await?;
    let parsed: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    if parsed["success"].as_bool() == Some(true) {
        Ok(())
    } else {
        Err(format!(
            "streamtape storage did not confirm deletion for file {clean}"
        ))
    }
}

/// Initiates a Streamtape remote upload via Aura worker, returning the remote job ID.
pub async fn trigger_remote_upload(video_url: &str, folder_id: &str) -> Result<String, String> {
    let clean = video_url.trim();
    if clean.is_empty() {
        return Err("video URL is required".to_string());
    }
    let mut q = vec![("url", clean)];
    if !folder_id.is_empty() {
        q.push(("folder", folder_id));
    }
    let body = request_aura_api(Method::GET, "/remote/add", &q).await?;
    let parsed: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    parsed["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| {
            format!(
                "invalid response from remote upload: {}",
                String::from_utf8_lossy(&body)
            )
        })
}

/// Polls Aura `/remote/status` until finished (returning the new Streamtape `linkid`) or error.
/// Pass `max_wait = None` to keep polling until upstream reports a definitive success or failure.
pub async fn poll_remote_upload(
    remote_id: &str,
    max_wait: Option<Duration>,
) -> Result<String, String> {
    if remote_id.trim().is_empty() {
        return Err("remote ID is required".to_string());
    }
    let started = tokio::time::Instant::now();
    let deadline = max_wait.map(|d| started + d);
    let mut failed_attempts = 0u32;
    let mut missing_attempts = 0u32;
    let mut rate_limit_backoff = Duration::from_secs(30);
    let mut last_status = String::new();
    let mut last_log = started;

    loop {
        if let Some(dl) = deadline
            && tokio::time::Instant::now() >= dl
        {
            return Err(format!(
                "remote upload {remote_id} polling timed out after {}s (last status: {})",
                started.elapsed().as_secs(),
                if last_status.is_empty() { "unknown" } else { &last_status }
            ));
        }
        tokio::time::sleep(Duration::from_secs(60)).await;

        let body = match request_aura_api(Method::GET, "/remote/status", &[("id", remote_id)]).await
        {
            Ok(b) => {
                failed_attempts = 0;
                rate_limit_backoff = Duration::from_secs(30);
                b
            }
            Err(e) => {
                if is_rate_limit_error(&e) {
                    let wait_secs = rate_limit_backoff.as_secs();
                    tracing::warn!(
                        "[RemoteUpload] Rate limit hit while polling {remote_id}; backing off {wait_secs}s"
                    );
                    tokio::time::sleep(rate_limit_backoff).await;
                    rate_limit_backoff = (rate_limit_backoff * 2).min(Duration::from_secs(120));
                    continue;
                }
                failed_attempts += 1;
                tracing::warn!(
                    "[RemoteUpload] Status check failed for {remote_id} (attempt {failed_attempts}/12): {e}"
                );
                if failed_attempts >= 12 {
                    return Err(format!(
                        "lost connection to remote upload status for {remote_id} after {failed_attempts} attempts: {e}"
                    ));
                }
                continue;
            }
        };

        let Ok(parsed) = serde_json::from_slice::<Value>(&body) else {
            missing_attempts += 1;
            if missing_attempts >= 10 {
                return Err(format!(
                    "invalid status JSON returned for remote job {remote_id} ({missing_attempts} consecutive times)"
                ));
            }
            continue;
        };
        let Some(entry) = parsed.get(remote_id) else {
            missing_attempts += 1;
            if missing_attempts >= 10 {
                return Err(format!(
                    "remote job {remote_id} is no longer reported by upstream status endpoint"
                ));
            }
            continue;
        };
        missing_attempts = 0;

        let status = entry["status"].as_str().unwrap_or("unknown");
        let loaded = entry["bytes_loaded"].as_u64().unwrap_or(0);
        let total = entry["bytes_total"].as_u64().unwrap_or(0);
        let elapsed_secs = started.elapsed().as_secs();

        match status {
            "finished" => {
                let link_id = entry["linkid"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .ok_or_else(|| {
                        format!("remote upload {remote_id} finished but linkid was empty")
                    })?;
                tracing::info!(
                    "[RemoteUpload] {remote_id} finished -> linkid={link_id} ({elapsed_secs}s)"
                );
                return Ok(link_id);
            }
            "error" => {
                let msg = entry["error_message"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("remote download failed on upstream server");
                tracing::warn!(
                    "[RemoteUpload] {remote_id} failed after {elapsed_secs}s: {msg}"
                );
                return Err(format!("remote upload {remote_id} failed: {msg}"));
            }
            other => {
                if other != last_status || last_log.elapsed() >= Duration::from_secs(30) {
                    let progress = if total > 0 {
                        let pct = (loaded as f64 / total as f64) * 100.0;
                        format!(
                            "{pct:.1}% ({:.1} / {:.1} MB)",
                            loaded as f64 / 1_048_576.0,
                            total as f64 / 1_048_576.0
                        )
                    } else if loaded > 0 {
                        format!("{:.1} MB downloaded", loaded as f64 / 1_048_576.0)
                    } else {
                        "waiting".to_string()
                    };
                    tracing::info!(
                        "[RemoteUpload] {remote_id} status={other} progress={progress} elapsed={elapsed_secs}s"
                    );
                    last_status = other.to_string();
                    last_log = tokio::time::Instant::now();
                }
            }
        }
    }
}

/// Resolves a direct Streamtape stream URL (Aura ticket flow first, embed `robotlink` fallback).
pub async fn resolve_streamtape_direct_url(file_id: &str) -> Result<String, String> {
    let clean = file_id.trim();
    if clean.is_empty() {
        return Err("empty file ID".to_string());
    }

    // 1. Official ticket flow via Aura Cloudflare worker
    if let Ok(ticket_body) =
        request_aura_api(Method::GET, &format!("/stream/ticket/{clean}"), &[]).await
        && let Ok(ticket_json) = serde_json::from_slice::<Value>(&ticket_body)
        && let Some(ticket) = ticket_json["ticket"].as_str().filter(|s| !s.is_empty())
    {
        if let Some(wait) = ticket_json["wait_time"].as_u64()
            && wait > 0
        {
            tokio::time::sleep(Duration::from_secs(wait.min(30))).await;
        }
        if let Ok(link_body) = request_aura_api(
            Method::GET,
            "/stream/link",
            &[("file_id", clean), ("ticket", ticket)],
        )
        .await
            && let Ok(link_json) = serde_json::from_slice::<Value>(&link_body)
            && let Some(url) = link_json["url"].as_str()
            && url.starts_with("http")
        {
            return Ok(url.to_string());
        }
    }

    // 2. Fallback: scrape embed HTML and evaluate robotlink expression safely
    let embed_url = format!("https://streamtape.com/e/{clean}");
    let resp = default_client()
        .get(&embed_url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
        )
        .send()
        .await
        .map_err(|e| format!("stream source unavailable: {e}"))?;

    if resp.status().as_u16() == 404 {
        return Err("file not found on streamtape (404)".to_string());
    }
    if !resp.status().is_success() {
        return Err(format!("stream source returned status {}", resp.status()));
    }
    let html = resp.text().await.map_err(|e| e.to_string())?;
    let expr = extract_robotlink_expr(&html)
        .ok_or_else(|| "robotlink expression not found in embed HTML".to_string())?;
    let mut resolved = eval_robotlink_expr(expr)
        .ok_or_else(|| "error evaluating robotlink expression".to_string())?;
    if resolved.starts_with("//") {
        resolved = format!("https:{resolved}");
    }
    if !resolved.starts_with("http") {
        return Err(format!("invalid stream URL resolved: {resolved}"));
    }
    Ok(resolved)
}

fn extract_robotlink_expr(html: &str) -> Option<&str> {
    for needle in [
        "document.getElementById('robotlink').innerHTML",
        "document.getElementById(\"robotlink\").innerHTML",
    ] {
        if let Some(pos) = html.find(needle) {
            let after = &html[pos + needle.len()..];
            let after_eq = after.trim_start().strip_prefix('=')?;
            let end = after_eq.find(';')?;
            return Some(after_eq[..end].trim());
        }
    }
    None
}

/// Safely evaluates Streamtape's string-concat `robotlink` expression without a JS VM.
/// Supports single/double-quoted literals, `+`, and `('...').substring(start[, end])`.
pub fn eval_robotlink_expr(expr: &str) -> Option<String> {
    let mut out = String::new();
    let chars: Vec<char> = expr.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == '+') {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }

        let in_parens = chars[i] == '(';
        if in_parens {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
        }

        let quote = chars.get(i).copied()?;
        if quote != '\'' && quote != '"' {
            return None;
        }
        i += 1;
        let mut part = String::new();
        while i < chars.len() && chars[i] != quote {
            if chars[i] == '\\' && i + 1 < chars.len() {
                i += 1;
            }
            part.push(chars[i]);
            i += 1;
        }
        if i >= chars.len() {
            return None;
        }
        i += 1; // closing quote

        if in_parens {
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if chars.get(i) != Some(&')') {
                return None;
            }
            i += 1;
        }

        // Handle chained .substring(a[, b]) calls
        loop {
            let rest: String = chars[i..].iter().collect();
            let trimmed = rest.trim_start();
            if let Some(after_sub) = trimmed.strip_prefix(".substring(") {
                let consumed_ws = rest.len() - trimmed.len();
                let close = after_sub.find(')')?;
                let args: Vec<&str> = after_sub[..close].split(',').map(str::trim).collect();
                let start = args.first()?.parse::<usize>().ok()?;
                let end = args
                    .get(1)
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or_else(|| part.chars().count());
                part = part.chars().skip(start).take(end.saturating_sub(start)).collect();
                i += consumed_ws + ".substring(".len() + close + 1;
            } else {
                break;
            }
        }

        out.push_str(&part);
    }

    (!out.is_empty()).then_some(out)
}

/// Uploads image bytes to FreeImage.host and returns the hosted URL.
pub async fn upload_image(image: &[u8], api_key: &str) -> Result<String, (u16, String)> {
    if api_key.is_empty() {
        return Err((503, "FREEIMAGE_API_KEY is not configured".to_string()));
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(image);
    let form = Form::new()
        .part("key", Part::text(api_key.to_string()))
        .part("source", Part::text(encoded))
        .part("action", Part::text("upload"));

    let resp = default_client()
        .post(FREEIMAGE_API_URL)
        .multipart(form)
        .send()
        .await
        .map_err(|e| (502, e.to_string()))?;

    if !resp.status().is_success() {
        return Err((502, "image host returned an error".to_string()));
    }
    let json: Value = resp.json().await.map_err(|e| (502, e.to_string()))?;
    if json["status_code"].as_i64() != Some(200) {
        return Err((502, "image host did not return an image URL".to_string()));
    }
    json["image"]["url"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| (502, "image host did not return an image URL".to_string()))
}

/// Fetches a video thumbnail from the Aura worker (`GET /fs/files/thumbnail/:file_id`).
pub async fn fetch_aura_thumbnail(file_id: &str) -> Option<String> {
    let body = request_aura_api(
        Method::GET,
        &format!("/fs/files/thumbnail/{file_id}"),
        &[],
    )
    .await
    .ok()?;
    let json: Value = serde_json::from_slice(&body).ok()?;
    json["thumbnail_url"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn is_prohibited_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_unspecified()
                || v4.to_string() == "169.254.169.254"
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
        }
    }
}

/// SSRF defense: verifies a video URL uses HTTP/HTTPS and does not target local/private networks.
pub async fn validate_public_video_url(raw_url: &str) -> Result<(), String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("video URL is required".to_string());
    }
    let parsed = reqwest::Url::parse(trimmed).map_err(|_| "invalid video URL format".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("only HTTP and HTTPS URLs are permitted".to_string());
    }
    let host = parsed.host_str().unwrap_or_default().to_lowercase();
    if host.is_empty() {
        return Err("URL host cannot be empty".to_string());
    }
    if host == "localhost" || host.ends_with(".local") || host.ends_with(".internal") {
        return Err("target host is not allowed".to_string());
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if is_prohibited_ip(ip) {
            return Err("private and local network targets are prohibited".to_string());
        }
    } else if let Ok(Ok(addrs)) =
        tokio::time::timeout(Duration::from_secs(2), tokio::net::lookup_host((host.as_str(), 80))).await
    {
        for addr in addrs {
            if is_prohibited_ip(addr.ip()) {
                return Err("private and local network targets are prohibited".to_string());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_streamtape_rate_limit_errors() {
        assert!(is_rate_limit_error(
            "upstream upload service returned error (status 403 Forbidden): Rate Limit exceeded"
        ));
        assert!(is_rate_limit_error("status 429 Too Many Requests"));
        assert!(!is_rate_limit_error("upstream error (status 502 Bad Gateway)"));
    }

    #[test]
    fn evaluates_robotlink_expression() {
        let html = r#"document.getElementById('robotlink').innerHTML = '//streamtape.com/get_video?id=' + ('xyzabc123').substring(3).substring(0, 3) + '&token=ok';"#;
        let expr = extract_robotlink_expr(html).expect("should extract");
        assert_eq!(
            eval_robotlink_expr(expr).as_deref(),
            Some("//streamtape.com/get_video?id=abc&token=ok")
        );
    }

    #[tokio::test]
    async fn blocks_private_and_local_urls() {
        assert!(validate_public_video_url("http://127.0.0.1/a.mp4").await.is_err());
        assert!(validate_public_video_url("http://localhost:8080/x").await.is_err());
        assert!(validate_public_video_url("http://169.254.169.254/latest").await.is_err());
        assert!(validate_public_video_url("ftp://example.com/a.mp4").await.is_err());
        assert!(validate_public_video_url("https://example.com/video.mp4").await.is_ok());
    }
}
