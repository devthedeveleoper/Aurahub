//! Forager — MongoDB scraper sync worker.
//!
//! Keeps the source scraper collection (`links` by default) strictly read-only.
//! Maintains a separate sync tracking collection (`synced_titles` by default) that is
//! reconciled against PostgreSQL every 15 minutes:
//! - Missing or drifted platform videos are inserted/updated in `synced_titles`.
//! - Entries in `synced_titles` no longer in PostgreSQL are removed so they can be
//!   re-uploaded if still present in `links`.
//! Unsynced links (deduplicated strictly by case-insensitive trimmed `title`, even when
//! `download_link` differs) are uploaded one by one via Streamtape remote upload and
//! recorded in `synced_titles` once saved to PostgreSQL.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};
use futures_util::TryStreamExt;
use mongodb::bson::{DateTime as BsonDateTime, Document, doc};
use mongodb::options::{ClientOptions, IndexOptions};
use mongodb::{Client, Collection, IndexModel};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tracing::{info, warn};
use uuid::Uuid;

use crate::courier::{TOPIC_VIDEO_LIFECYCLE, VideoLifecycleEvent};
use crate::heart::AppState;
use crate::lantern::VideoDocument;
use crate::pantry::Config;
use crate::stream_buddy::{
    is_rate_limit_error, poll_remote_upload, trigger_remote_upload, validate_public_video_url,
};
use crate::switches::{SWITCH_FORAGER_PAUSED, is_kill_switch_active};
use crate::vault::invalidate_feed_cache;

const SYNC_INTERVAL: Duration = Duration::from_secs(15 * 60);
const STARTUP_DELAY: Duration = Duration::from_secs(10);
const INTER_UPLOAD_COOLDOWN: Duration = Duration::from_secs(10);
const RATE_LIMIT_MAX_RETRIES: u32 = 4;
const MONGO_BATCH_SIZE: usize = 1000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForagerProgress {
    pub processed: usize,
    pub total: usize,
    pub remote_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ForagerCycleSummary {
    pub platform_unique: usize,
    pub reconciled_inserted: usize,
    pub reconciled_updated: usize,
    pub reconciled_deleted: usize,
    pub scanned_links: usize,
    pub pending_titles: usize,
    pub uploaded: usize,
    pub skipped: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForagerStatus {
    pub enabled: bool,
    pub running: bool,
    pub paused: bool,
    pub phase: String,
    pub source_collection: String,
    pub tracking_collection: String,
    pub interval_minutes: u64,
    pub last_started_at: Option<DateTime<Utc>>,
    pub last_finished_at: Option<DateTime<Utc>>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub progress: Option<ForagerProgress>,
    pub last_cycle: Option<ForagerCycleSummary>,
}

/// Shared runtime handle for inspecting and controlling Forager from the admin API.
pub struct ForagerHandle {
    trigger: Notify,
    stop_tx: watch::Sender<bool>,
    status: Mutex<ForagerStatus>,
}

impl ForagerHandle {
    pub fn new(cfg: &Config) -> Self {
        let enabled = !cfg.mongo_uri.trim().is_empty();
        let (stop_tx, _) = watch::channel(false);
        Self {
            trigger: Notify::new(),
            stop_tx,
            status: Mutex::new(ForagerStatus {
                enabled,
                running: false,
                paused: false,
                phase: if enabled { "idle" } else { "disabled" }.to_string(),
                source_collection: cfg.mongo_collection.clone(),
                tracking_collection: cfg.mongo_sync_collection.clone(),
                interval_minutes: SYNC_INTERVAL.as_secs() / 60,
                last_started_at: None,
                last_finished_at: None,
                next_run_at: None,
                last_error: None,
                progress: None,
                last_cycle: None,
            }),
        }
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        let (stop_tx, _) = watch::channel(false);
        Self {
            trigger: Notify::new(),
            stop_tx,
            status: Mutex::new(ForagerStatus {
                enabled: false,
                running: false,
                paused: false,
                phase: "disabled".to_string(),
                source_collection: "links".to_string(),
                tracking_collection: "synced_titles".to_string(),
                interval_minutes: SYNC_INTERVAL.as_secs() / 60,
                last_started_at: None,
                last_finished_at: None,
                next_run_at: None,
                last_error: None,
                progress: None,
                last_cycle: None,
            }),
        }
    }

    pub fn snapshot(&self, paused: bool) -> ForagerStatus {
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner()).clone();
        s.paused = paused;
        if s.enabled && !s.running && paused {
            s.phase = "paused".to_string();
        }
        s
    }

    pub fn trigger_now(&self) -> Result<(), &'static str> {
        let s = self.status.lock().unwrap_or_else(|e| e.into_inner());
        if !s.enabled {
            return Err("Forager is disabled (MONGO_URI is not configured).");
        }
        if s.running {
            return Err("Forager is already running a sync cycle.");
        }
        drop(s);
        self.trigger.notify_one();
        Ok(())
    }

    pub fn request_stop(&self) -> bool {
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
        if !s.running {
            return false;
        }
        s.phase = "stopping".to_string();
        drop(s);
        let _ = self.stop_tx.send(true);
        true
    }

    fn set_phase(&self, phase: &str) {
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
        s.phase = phase.to_string();
    }

    fn set_progress(&self, processed: usize, total: usize, remote_id: Option<String>) {
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
        s.progress = Some(ForagerProgress {
            processed,
            total,
            remote_id,
        });
    }

    fn set_next_run(&self, delay: Duration) {
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
        s.next_run_at = Some(Utc::now() + chrono::Duration::seconds(delay.as_secs() as i64));
    }

    fn begin_cycle(&self) -> watch::Receiver<bool> {
        self.stop_tx.send_replace(false);
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
        s.running = true;
        s.phase = "reconciling".to_string();
        s.last_started_at = Some(Utc::now());
        s.next_run_at = None;
        s.last_error = None;
        s.progress = None;
        self.stop_tx.subscribe()
    }

    fn finish_cycle(&self, summary: Option<ForagerCycleSummary>, error: Option<String>) {
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
        s.running = false;
        s.phase = "idle".to_string();
        s.last_finished_at = Some(Utc::now());
        s.progress = None;
        if let Some(sum) = summary {
            s.last_cycle = Some(sum);
        }
        s.last_error = error;
    }
}

#[derive(Debug, Clone, Deserialize)]
struct ScrapedLink {
    #[serde(default)]
    title: String,
    #[serde(default)]
    download_link: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PlatformVideo {
    normalized_title: String,
    video_id: String,
    file_id: String,
    source: String,
}

#[derive(Debug, Clone, Deserialize)]
struct SyncedTitleRecord {
    #[serde(default)]
    normalized_title: String,
    #[serde(default)]
    video_id: String,
    #[serde(default)]
    file_id: String,
    #[serde(default)]
    source: String,
}

#[derive(Debug, Default)]
struct ReconcilePlan {
    to_insert: Vec<PlatformVideo>,
    to_update: Vec<PlatformVideo>,
    to_delete: Vec<String>,
    existing_titles: HashSet<String>,
}

fn normalize_title(title: &str) -> String {
    title.trim().to_lowercase()
}

/// Computes the exact diff needed to make `synced_titles` match PostgreSQL `videos`.
/// If multiple PG rows share the same normalized title, the first row (oldest) wins.
fn plan_reconciliation(
    pg_rows: &[(Uuid, String, String, String)],
    mongo_synced: &[SyncedTitleRecord],
) -> ReconcilePlan {
    let mut pg_by_title: HashMap<String, PlatformVideo> = HashMap::new();
    for (id, title, file_id, source) in pg_rows {
        let norm = normalize_title(title);
        if norm.is_empty() {
            continue;
        }
        pg_by_title.entry(norm.clone()).or_insert(PlatformVideo {
            normalized_title: norm,
            video_id: id.to_string(),
            file_id: file_id.clone(),
            source: source.clone(),
        });
    }

    let mut mongo_by_title: HashMap<String, &SyncedTitleRecord> = HashMap::new();
    let mut to_delete = Vec::new();
    for rec in mongo_synced {
        let norm = normalize_title(&rec.normalized_title);
        if norm.is_empty() {
            continue;
        }
        if !pg_by_title.contains_key(&norm) {
            to_delete.push(rec.normalized_title.clone());
        } else {
            mongo_by_title.insert(norm, rec);
        }
    }

    let mut to_insert = Vec::new();
    let mut to_update = Vec::new();
    for (norm, pg) in &pg_by_title {
        match mongo_by_title.get(norm) {
            None => to_insert.push(pg.clone()),
            Some(existing) => {
                if existing.video_id != pg.video_id
                    || existing.file_id != pg.file_id
                    || existing.source != pg.source
                {
                    to_update.push(pg.clone());
                }
            }
        }
    }

    let existing_titles = pg_by_title.into_keys().collect();
    ReconcilePlan {
        to_insert,
        to_update,
        to_delete,
        existing_titles,
    }
}

/// Filters scraped links against existing normalized titles and deduplicates within the batch.
/// Uniqueness is strictly determined by `normalize_title`, even when `download_link` differs.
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

async fn ensure_sync_index(sync_col: &Collection<Document>) {
    let index = IndexModel::builder()
        .keys(doc! { "normalized_title": 1 })
        .options(IndexOptions::builder().unique(true).build())
        .build();
    if let Err(err) = sync_col.create_index(index).await {
        warn!("[Forager] Failed to ensure unique index on sync collection: {err}");
    }
}

async fn upsert_synced_title(
    sync_col: &Collection<Document>,
    normalized_title: &str,
    video_id: &str,
    file_id: &str,
    source: &str,
) -> bool {
    match sync_col
        .update_one(
            doc! { "normalized_title": normalized_title },
            doc! {
                "$set": {
                    "normalized_title": normalized_title,
                    "video_id": video_id,
                    "file_id": file_id,
                    "source": source,
                    "synced_at": BsonDateTime::now(),
                }
            },
        )
        .upsert(true)
        .await
    {
        Ok(_) => true,
        Err(err) => {
            warn!("[Forager] Failed to upsert sync tracking record: {err}");
            false
        }
    }
}

async fn reconcile_sync_collection(
    sync_col: &Collection<Document>,
    pg_rows: &[(Uuid, String, String, String)],
) -> Result<(HashSet<String>, usize, usize, usize), String> {
    ensure_sync_index(sync_col).await;

    let mut cursor = sync_col
        .clone_with_type::<SyncedTitleRecord>()
        .find(doc! {})
        .projection(doc! { "_id": 0, "normalized_title": 1, "video_id": 1, "file_id": 1, "source": 1 })
        .await
        .map_err(|e| format!("Sync collection read failed: {e}"))?;

    let mut existing_records = Vec::new();
    while let Some(rec) = cursor.try_next().await.map_err(|e| e.to_string())? {
        existing_records.push(rec);
    }

    let plan = plan_reconciliation(pg_rows, &existing_records);

    let mut deleted = 0usize;
    for chunk in plan.to_delete.chunks(MONGO_BATCH_SIZE) {
        match sync_col
            .delete_many(doc! { "normalized_title": { "$in": chunk } })
            .await
        {
            Ok(res) => deleted += res.deleted_count as usize,
            Err(err) => warn!("[Forager] Failed to prune stale sync tracking doc(s): {err}"),
        }
    }

    let mut inserted = 0usize;
    for chunk in plan.to_insert.chunks(MONGO_BATCH_SIZE) {
        let now = BsonDateTime::now();
        let docs: Vec<Document> = chunk
            .iter()
            .map(|p| {
                doc! {
                    "normalized_title": &p.normalized_title,
                    "video_id": &p.video_id,
                    "file_id": &p.file_id,
                    "source": &p.source,
                    "synced_at": now,
                }
            })
            .collect();
        match sync_col.insert_many(docs).ordered(false).await {
            Ok(res) => inserted += res.inserted_ids.len(),
            Err(err) => warn!("[Forager] Partial error backfilling sync tracking doc(s): {err}"),
        }
    }

    let mut updated = 0usize;
    for p in &plan.to_update {
        if upsert_synced_title(
            sync_col,
            &p.normalized_title,
            &p.video_id,
            &p.file_id,
            &p.source,
        )
        .await
        {
            updated += 1;
        }
    }

    Ok((plan.existing_titles, inserted, updated, deleted))
}

/// Spawns the 15-minute MongoDB sync task if `MONGO_URI` is configured.
pub fn spawn(state: AppState, mut shutdown: watch::Receiver<bool>) -> Option<JoinHandle<()>> {
    if state.config.mongo_uri.trim().is_empty() {
        info!("[Forager] MONGO_URI not set. MongoDB scraper sync disabled.");
        return None;
    }

    Some(tokio::spawn(async move {
        info!(
            "[Forager] MongoDB sync enabled (source: '{}' [read-only], tracking: '{}', interval: 15m).",
            state.config.mongo_collection, state.config.mongo_sync_collection
        );

        // Short startup delay so HTTP listener binds cleanly before the first pass.
        state.forager.set_next_run(STARTUP_DELAY);
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = state.forager.trigger.notified() => {}
            _ = tokio::time::sleep(STARTUP_DELAY) => {}
        }

        loop {
            if *shutdown.borrow() {
                break;
            }
            if is_kill_switch_active(&state, SWITCH_FORAGER_PAUSED).await {
                state.forager.set_phase("paused");
                state.forager.set_next_run(SYNC_INTERVAL);
                tokio::select! {
                    _ = shutdown.changed() => break,
                    _ = state.forager.trigger.notified() => continue,
                    _ = tokio::time::sleep(SYNC_INTERVAL) => continue,
                }
            }

            let mut stop_rx = state.forager.begin_cycle();
            match run_sync_cycle(&state, &mut shutdown, &mut stop_rx).await {
                Ok(summary) => state.forager.finish_cycle(Some(summary), None),
                Err(err) => {
                    warn!("[Forager] Sync cycle error: {err}");
                    state.forager.finish_cycle(None, Some(err));
                }
            }

            state.forager.set_next_run(SYNC_INTERVAL);
            tokio::select! {
                _ = shutdown.changed() => break,
                _ = state.forager.trigger.notified() => {}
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

async fn run_sync_cycle(
    state: &AppState,
    shutdown: &mut watch::Receiver<bool>,
    stop_rx: &mut watch::Receiver<bool>,
) -> Result<ForagerCycleSummary, String> {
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
    let mongo_db = client.database(&db_name);

    // 1. Reconcile PostgreSQL videos -> dedicated MongoDB sync tracking collection.
    state.forager.set_phase("reconciling");
    let pg_rows: Vec<(Uuid, String, String, String)> =
        sqlx::query_as("SELECT id, title, file_id, source FROM videos ORDER BY created_at ASC")
            .fetch_all(db)
            .await
            .map_err(|e| e.to_string())?;

    let sync_col = mongo_db.collection::<Document>(&state.config.mongo_sync_collection);
    let (existing_titles, reconciled_inserted, reconciled_updated, reconciled_deleted) =
        reconcile_sync_collection(&sync_col, &pg_rows).await?;

    info!(
        "[Forager] Reconciled '{}': platform_unique={}, inserted={reconciled_inserted}, updated={reconciled_updated}, removed_deleted={reconciled_deleted}.",
        state.config.mongo_sync_collection,
        existing_titles.len()
    );

    let mut summary = ForagerCycleSummary {
        platform_unique: existing_titles.len(),
        reconciled_inserted,
        reconciled_updated,
        reconciled_deleted,
        ..Default::default()
    };

    if *shutdown.borrow() || *stop_rx.borrow() {
        info!("[Forager] Cycle stopped before scanning source collection.");
        return Ok(summary);
    }

    // 2. Read scraper source collection (strictly read-only, project only title & download_link).
    state.forager.set_phase("scanning");
    let links_col = mongo_db.collection::<ScrapedLink>(&state.config.mongo_collection);
    let mut cursor = links_col
        .find(doc! {})
        .projection(doc! { "_id": 0, "title": 1, "download_link": 1 })
        .await
        .map_err(|e| format!("MongoDB read failed: {e}"))?;

    let mut scraped = Vec::new();
    while let Some(item) = cursor.try_next().await.map_err(|e| e.to_string())? {
        scraped.push(item);
    }

    let total_scraped = scraped.len();
    let pending = select_unsynced_links(scraped, &existing_titles);
    let total_pending = pending.len();
    summary.scanned_links = total_scraped;
    summary.pending_titles = total_pending;

    info!(
        "[Forager] Scanned {total_scraped} scraped link(s) (read-only); {total_pending} new unique title(s) to upload."
    );

    if pending.is_empty() {
        return Ok(summary);
    }

    // 3. Upload strictly one video at a time.
    for (idx, item) in pending.into_iter().enumerate() {
        if *shutdown.borrow() || *stop_rx.borrow() {
            info!("[Forager] Cycle stopped by admin/shutdown.");
            break;
        }
        state.forager.set_phase("uploading");
        state.forager.set_progress(idx + 1, total_pending, None);

        // Re-check Postgres right before uploading in case the title was added mid-cycle.
        let norm = normalize_title(&item.title);
        let existing_pg: Option<(Uuid, String, String)> = sqlx::query_as(
            "SELECT id, file_id, source FROM videos WHERE LOWER(TRIM(title)) = $1 ORDER BY created_at ASC LIMIT 1",
        )
        .bind(&norm)
        .fetch_optional(db)
        .await
        .unwrap_or(None);
        if let Some((vid, fid, src)) = existing_pg {
            upsert_synced_title(&sync_col, &norm, &vid.to_string(), &fid, &src).await;
            summary.skipped += 1;
            continue;
        }

        if validate_public_video_url(&item.download_link).await.is_err() {
            summary.skipped += 1;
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
                    state.forager.set_phase("rate_limited");
                    warn!(
                        "[Forager] Streamtape rate limit hit; backing off {}s before retry ({rate_limit_retries}/{RATE_LIMIT_MAX_RETRIES}).",
                        rate_limit_backoff.as_secs()
                    );
                    tokio::select! {
                        _ = shutdown.changed() => return Ok(summary),
                        _ = stop_rx.changed() => {
                            info!("[Forager] Cycle stopped by admin during rate-limit backoff.");
                            return Ok(summary);
                        }
                        _ = tokio::time::sleep(rate_limit_backoff) => {}
                    }
                    rate_limit_backoff = (rate_limit_backoff * 2).min(Duration::from_secs(300));
                    state.forager.set_phase("uploading");
                }
                Err(err) => {
                    summary.failed += 1;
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

        state
            .forager
            .set_progress(idx + 1, total_pending, Some(remote_id.clone()));
        info!(
            "[Forager] Remote upload started: remote_id={remote_id}. Polling until finished or failed..."
        );
        let link_id = tokio::select! {
            _ = shutdown.changed() => break,
            _ = stop_rx.changed() => {
                info!("[Forager] Cycle stopped by admin while polling remote upload.");
                break;
            }
            res = poll_remote_upload(&remote_id, None) => res,
        };
        let link_id = match link_id {
            Ok(id) => id,
            Err(err) => {
                summary.failed += 1;
                warn!("[Forager] Remote upload failed: {err}");
                continue;
            }
        };

        let stream_url = format!("https://streamtape.com/e/{link_id}/");
        let saved = sqlx::query_as::<_, (Uuid, Option<DateTime<Utc>>)>(
            "INSERT INTO videos (title, file_id, category, visibility, uploader_id, is_short, is_adult, streamtape_url, streamtape_status, source)
             VALUES ($1, $2, $3, $4::video_visibility, $5, $6, $7, $8, 'active'::streamtape_status, 'crawler')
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
                summary.uploaded += 1;
                let vid_str = vid.to_string();
                upsert_synced_title(&sync_col, &norm, &vid_str, &link_id, "crawler").await;
                invalidate_feed_cache(&state.cache).await;
                crate::tmdb::spawn_enrich_video(
                    state.clone(),
                    vid,
                    item.title.clone(),
                    state.config.mongo_sync_is_adult,
                );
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
                summary.failed += 1;
                warn!("[Forager] Failed to save synced video record: {err}");
            }
        }

        // Gentle pacing pause between uploads to avoid tripping Streamtape rate limits.
        state.forager.set_phase("cooling_down");
        tokio::select! {
            _ = shutdown.changed() => break,
            _ = stop_rx.changed() => {
                info!("[Forager] Cycle stopped by admin during cooldown.");
                break;
            }
            _ = tokio::time::sleep(INTER_UPLOAD_COOLDOWN) => {}
        }
    }

    info!(
        "[Forager] Cycle finished: uploaded={}, skipped={}, failed={}",
        summary.uploaded, summary.skipped, summary.failed
    );
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconciles_inserts_updates_deletes_and_pg_duplicates() {
        let id_keep = Uuid::new_v4();
        let id_drift = Uuid::new_v4();
        let id_new = Uuid::new_v4();
        let id_dup_newer = Uuid::new_v4();

        let pg_rows = vec![
            (
                id_keep,
                "  Keep Video  ".to_string(),
                "fid_keep".to_string(),
                "user".to_string(),
            ),
            (
                id_drift,
                "Drifted Video".to_string(),
                "fid_new".to_string(),
                "crawler".to_string(),
            ),
            (
                id_new,
                "Brand New".to_string(),
                "fid_brand_new".to_string(),
                "crawler".to_string(),
            ),
            (
                id_dup_newer,
                "keep video".to_string(),
                "fid_dup".to_string(),
                "crawler".to_string(),
            ),
            (
                Uuid::new_v4(),
                "   ".to_string(),
                "fid_empty".to_string(),
                "user".to_string(),
            ),
        ];

        let mongo_synced = vec![
            SyncedTitleRecord {
                normalized_title: "keep video".to_string(),
                video_id: id_keep.to_string(),
                file_id: "fid_keep".to_string(),
                source: "user".to_string(),
            },
            SyncedTitleRecord {
                normalized_title: "drifted video".to_string(),
                video_id: id_drift.to_string(),
                file_id: "fid_old".to_string(),
                source: "crawler".to_string(),
            },
            SyncedTitleRecord {
                normalized_title: "deleted from platform".to_string(),
                video_id: Uuid::new_v4().to_string(),
                file_id: "fid_gone".to_string(),
                source: "crawler".to_string(),
            },
        ];

        let plan = plan_reconciliation(&pg_rows, &mongo_synced);

        assert_eq!(plan.existing_titles.len(), 3);
        assert!(plan.existing_titles.contains("keep video"));
        assert!(plan.existing_titles.contains("drifted video"));
        assert!(plan.existing_titles.contains("brand new"));

        assert_eq!(plan.to_delete, vec!["deleted from platform".to_string()]);
        assert_eq!(
            plan.to_insert,
            vec![PlatformVideo {
                normalized_title: "brand new".to_string(),
                video_id: id_new.to_string(),
                file_id: "fid_brand_new".to_string(),
                source: "crawler".to_string(),
            }]
        );
        assert_eq!(
            plan.to_update,
            vec![PlatformVideo {
                normalized_title: "drifted video".to_string(),
                video_id: id_drift.to_string(),
                file_id: "fid_new".to_string(),
                source: "crawler".to_string(),
            }]
        );
    }

    #[test]
    fn deduplicates_scraped_links_by_normalized_title_only() {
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

        let pending = select_unsynced_links(scraped, &existing);
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].title, "Unique Video");
        assert_eq!(pending[0].download_link, "https://example.com/a.mp4");
        assert_eq!(pending[1].title, "Second Unique");
    }

    #[test]
    fn handle_transitions_respect_enabled_running_and_pause() {
        let disabled = ForagerHandle::disabled();
        assert!(disabled.trigger_now().is_err());
        assert!(!disabled.request_stop());
        assert_eq!(disabled.snapshot(true).phase, "disabled");

        let handle = ForagerHandle {
            trigger: Notify::new(),
            stop_tx: watch::channel(false).0,
            status: Mutex::new(ForagerStatus {
                enabled: true,
                running: false,
                paused: false,
                phase: "idle".to_string(),
                source_collection: "links".to_string(),
                tracking_collection: "synced_titles".to_string(),
                interval_minutes: 15,
                last_started_at: None,
                last_finished_at: None,
                next_run_at: None,
                last_error: None,
                progress: None,
                last_cycle: None,
            }),
        };
        assert_eq!(handle.snapshot(false).phase, "idle");
        assert_eq!(handle.snapshot(true).phase, "paused");
        assert!(handle.trigger_now().is_ok());

        let stop_rx = handle.begin_cycle();
        assert!(handle.trigger_now().is_err());
        assert_eq!(handle.snapshot(false).phase, "reconciling");
        assert!(handle.request_stop());
        assert!(*stop_rx.borrow());
        assert_eq!(handle.snapshot(false).phase, "stopping");

        handle.finish_cycle(None, None);
        assert!(!handle.snapshot(false).running);
        assert_eq!(handle.snapshot(false).phase, "idle");
    }
}
