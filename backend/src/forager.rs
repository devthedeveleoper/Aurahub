//! Forager — read-only MongoDB scraper sync worker.
//!
//! Checks the configured MongoDB collection (`links` by default) once every 15 minutes
//! strictly using read-only `find` queries (only `title` and `download_link`).
//! Uploads unsynced links one by one via Streamtape remote upload, deduplicating by
//! case-insensitive trimmed `title` even when `download_link` differs.

use std::collections::HashSet;
use std::time::Duration;

use chrono::{DateTime, Utc};
use futures_util::TryStreamExt;
use mongodb::Client;
use mongodb::bson::doc;
use mongodb::options::ClientOptions;
use serde::Deserialize;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{info, warn};
use uuid::Uuid;

use crate::courier::{TOPIC_VIDEO_LIFECYCLE, VideoLifecycleEvent};
use crate::heart::AppState;
use crate::lantern::VideoDocument;
use crate::stream_buddy::{
    is_rate_limit_error, poll_remote_upload, trigger_remote_upload, validate_public_video_url,
};
use crate::vault::invalidate_feed_cache;

const SYNC_INTERVAL: Duration = Duration::from_secs(15 * 60);
const STARTUP_DELAY: Duration = Duration::from_secs(10);
const INTER_UPLOAD_COOLDOWN: Duration = Duration::from_secs(10);
const RATE_LIMIT_MAX_RETRIES: u32 = 4;

#[derive(Debug, Clone, Deserialize)]
struct ScrapedLink {
    #[serde(default)]
    title: String,
    #[serde(default)]
    download_link: String,
}

fn normalize_title(title: &str) -> String {
    title.trim().to_lowercase()
}

/// Filters scraped links down to unique, non-empty titles not already present in `existing_titles`.
fn select_unsynced_links(
    scraped: Vec<ScrapedLink>,
    existing_titles: &HashSet<String>,
) -> Vec<ScrapedLink> {
    let mut seen = existing_titles.clone();
    let mut pending = Vec::new();
    for item in scraped {
        let title = item.title.trim();
        let link = item.download_link.trim();
        if title.is_empty() || link.is_empty() {
            continue;
        }
        let key = normalize_title(title);
        if seen.insert(key) {
            pending.push(ScrapedLink {
                title: title.to_string(),
                download_link: link.to_string(),
            });
        }
    }
    pending
}

/// Spawns the 15-minute read-only MongoDB sync task if `MONGO_URI` is configured.
pub fn spawn(state: AppState, mut shutdown: watch::Receiver<bool>) -> Option<JoinHandle<()>> {
    if state.config.mongo_uri.trim().is_empty() {
        info!("[Forager] MONGO_URI not set. MongoDB scraper sync disabled.");
        return None;
    }

    Some(tokio::spawn(async move {
        info!(
            "[Forager] Read-only MongoDB sync enabled (collection: '{}', interval: 15m).",
            state.config.mongo_collection
        );

        // Short startup delay so HTTP listener binds cleanly before the first pass.
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep(STARTUP_DELAY) => {}
        }

        loop {
            if *shutdown.borrow() {
                break;
            }
            if let Err(err) = run_sync_cycle(&state, &mut shutdown).await {
                warn!("[Forager] Sync cycle error: {err}");
            }

            tokio::select! {
                _ = shutdown.changed() => break,
                _ = tokio::time::sleep(SYNC_INTERVAL) => {}
            }
        }
        info!("[Forager] Shutting down cleanly.");
    }))
}

async fn resolve_uploader_id(state: &AppState) -> Result<Uuid, String> {
    let configured = state.config.mongo_sync_uploader_id.trim();
    if !configured.is_empty() {
        return Uuid::parse_str(configured)
            .map_err(|_| "MONGO_SYNC_UPLOADER_ID is not a valid UUID".to_string());
    }
    let Some(db) = &state.db else {
        return Err("Database unavailable".to_string());
    };
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM users WHERE is_admin = true ORDER BY created_at ASC LIMIT 1",
    )
    .fetch_optional(db)
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| {
        "No admin user found for synced uploads (set MONGO_SYNC_UPLOADER_ID or create an admin)"
            .to_string()
    })
}

async fn run_sync_cycle(state: &AppState, shutdown: &mut watch::Receiver<bool>) -> Result<(), String> {
    let Some(db) = &state.db else {
        return Err("Database unavailable".to_string());
    };
    let uploader_id = resolve_uploader_id(state).await?;

    let options = ClientOptions::parse(state.config.mongo_uri.trim())
        .await
        .map_err(|e| format!("Invalid MONGO_URI: {e}"))?;
    let db_name = options
        .default_database
        .clone()
        .ok_or_else(|| "MONGO_URI must include a database name".to_string())?;
    let client = Client::with_options(options).map_err(|e| e.to_string())?;

    // Strictly read-only query: only fetches `title` and `download_link`.
    let collection = client
        .database(&db_name)
        .collection::<ScrapedLink>(&state.config.mongo_collection);
    let mut cursor = collection
        .find(doc! {})
        .projection(doc! { "title": 1, "download_link": 1, "_id": 0 })
        .await
        .map_err(|e| format!("MongoDB read failed: {e}"))?;

    let mut scraped = Vec::new();
    while let Some(item) = cursor.try_next().await.map_err(|e| e.to_string())? {
        scraped.push(item);
    }

    let existing_rows: Vec<String> =
        sqlx::query_scalar("SELECT LOWER(TRIM(title)) FROM videos")
            .fetch_all(db)
            .await
            .map_err(|e| e.to_string())?;
    let existing_titles: HashSet<String> = existing_rows.into_iter().collect();

    let total_scraped = scraped.len();
    let pending = select_unsynced_links(scraped, &existing_titles);
    info!(
        "[Forager] Scanned {total_scraped} document(s); {} new unique title(s) to upload.",
        pending.len()
    );

    if pending.is_empty() {
        return Ok(());
    }

    let mut uploaded = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;

    // Upload strictly one video at a time.
    for item in pending {
        if *shutdown.borrow() {
            break;
        }

        // Re-check Postgres right before uploading in case the title was added mid-cycle.
        let norm = normalize_title(&item.title);
        let exists_now: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM videos WHERE LOWER(TRIM(title)) = $1)",
        )
        .bind(&norm)
        .fetch_one(db)
        .await
        .unwrap_or(false);
        if exists_now {
            skipped += 1;
            continue;
        }

        if validate_public_video_url(&item.download_link).await.is_err() {
            skipped += 1;
            continue;
        }

        let mut rate_limit_retries = 0u32;
        let mut rate_limit_backoff = Duration::from_secs(60);
        let mut paused_for_rate_limit = false;
        let remote_id = loop {
            match trigger_remote_upload(&item.download_link, &state.config.upload_folder_id).await {
                Ok(id) => break Some(id),
                Err(err) if is_rate_limit_error(&err) => {
                    rate_limit_retries += 1;
                    if rate_limit_retries > RATE_LIMIT_MAX_RETRIES {
                        warn!(
                            "[Forager] Streamtape rate limit persists after {RATE_LIMIT_MAX_RETRIES} retries; pausing this cycle until next 15m run."
                        );
                        paused_for_rate_limit = true;
                        break None;
                    }
                    warn!(
                        "[Forager] Streamtape rate limit hit; backing off {}s before retry ({rate_limit_retries}/{RATE_LIMIT_MAX_RETRIES}).",
                        rate_limit_backoff.as_secs()
                    );
                    tokio::select! {
                        _ = shutdown.changed() => return Ok(()),
                        _ = tokio::time::sleep(rate_limit_backoff) => {}
                    }
                    rate_limit_backoff = (rate_limit_backoff * 2).min(Duration::from_secs(300));
                }
                Err(err) => {
                    failed += 1;
                    warn!("[Forager] Remote upload trigger failed: {err}");
                    break None;
                }
            }
        };
        if paused_for_rate_limit {
            break;
        }
        let Some(remote_id) = remote_id else {
            continue;
        };

        info!("[Forager] Remote upload started: remote_id={remote_id}. Polling until finished or failed...");
        let link_id = tokio::select! {
            _ = shutdown.changed() => break,
            res = poll_remote_upload(&remote_id, None) => res,
        };
        let link_id = match link_id {
            Ok(id) => id,
            Err(err) => {
                failed += 1;
                warn!("[Forager] Remote upload failed: {err}");
                continue;
            }
        };

        let stream_url = format!("https://streamtape.com/e/{link_id}/");
        let saved = sqlx::query_as::<_, (Uuid, Option<DateTime<Utc>>)>(
            "INSERT INTO videos (title, file_id, category, visibility, uploader_id, is_short, is_adult, streamtape_url, streamtape_status)
             VALUES ($1, $2, $3, $4::video_visibility, $5, $6, $7, $8, 'active'::streamtape_status)
             RETURNING id, created_at",
        )
        .bind(&item.title)
        .bind(&link_id)
        .bind(&state.config.mongo_sync_category)
        .bind(&state.config.mongo_sync_visibility)
        .bind(uploader_id)
        .bind(state.config.mongo_sync_is_short)
        .bind(state.config.mongo_sync_is_adult)
        .bind(&stream_url)
        .fetch_one(db)
        .await;

        match saved {
            Ok((vid, created_at)) => {
                uploaded += 1;
                invalidate_feed_cache(&state.cache).await;
                let vid_str = vid.to_string();
                info!("[Forager] Synced video id={vid_str} (remote_id={remote_id})");

                if let Some(courier) = &state.courier {
                    let _ = courier
                        .publish(
                            TOPIC_VIDEO_LIFECYCLE,
                            &vid_str,
                            &VideoLifecycleEvent {
                                action: "created".to_string(),
                                video_id: vid_str.clone(),
                                timestamp: Utc::now(),
                            },
                        )
                        .await;
                } else if let Some(os) = &state.opensearch {
                    let username =
                        sqlx::query_scalar::<_, String>("SELECT username FROM users WHERE id = $1")
                            .bind(uploader_id)
                            .fetch_optional(db)
                            .await
                            .ok()
                            .flatten()
                            .unwrap_or_default();
                    let _ = os
                        .index_video(&VideoDocument {
                            id: vid_str,
                            file_id: link_id,
                            title: item.title,
                            description: String::new(),
                            category: state.config.mongo_sync_category.clone(),
                            tags: vec![],
                            thumbnail_url: String::new(),
                            views: 0,
                            is_short: state.config.mongo_sync_is_short,
                            is_adult: state.config.mongo_sync_is_adult,
                            visibility: state.config.mongo_sync_visibility.clone(),
                            uploader_id: uploader_id.to_string(),
                            uploader_username: username,
                            created_at,
                        })
                        .await;
                }
            }
            Err(err) => {
                failed += 1;
                warn!("[Forager] Failed to save synced video record: {err}");
            }
        }

        // Gentle pacing pause between uploads to avoid tripping Streamtape rate limits.
        tokio::select! {
            _ = shutdown.changed() => break,
            _ = tokio::time::sleep(INTER_UPLOAD_COOLDOWN) => {}
        }
    }

    info!("[Forager] Cycle finished: uploaded={uploaded}, skipped={skipped}, failed={failed}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_by_normalized_title_across_links_and_db() {
        let mut existing = HashSet::new();
        existing.insert("already synced".to_string());

        let scraped = vec![
            ScrapedLink {
                title: "  Already Synced  ".to_string(),
                download_link: "https://example.com/different-link.mp4".to_string(),
            },
            ScrapedLink {
                title: "Unique Video".to_string(),
                download_link: "https://example.com/a.mp4".to_string(),
            },
            ScrapedLink {
                title: "unique video".to_string(),
                download_link: "https://example.com/b.mp4".to_string(),
            },
            ScrapedLink {
                title: "   ".to_string(),
                download_link: "https://example.com/empty-title.mp4".to_string(),
            },
            ScrapedLink {
                title: "Missing Link".to_string(),
                download_link: "".to_string(),
            },
            ScrapedLink {
                title: "Second Unique".to_string(),
                download_link: "https://example.com/c.mp4".to_string(),
            },
        ];

        let out = select_unsynced_links(scraped, &existing);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].title, "Unique Video");
        assert_eq!(out[0].download_link, "https://example.com/a.mp4");
        assert_eq!(out[1].title, "Second Unique");
    }
}
