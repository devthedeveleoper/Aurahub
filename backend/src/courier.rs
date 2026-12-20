//! Courier — pure-Rust Kafka client (`krafka`) with TLS + SCRAM-SHA-256/512/PLAIN support.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use krafka::Kafka;
use krafka::auth::{AuthConfig, TlsConfig};
use krafka::producer::{Producer, Record};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::pantry::Config;

pub const TOPIC_VIDEO_VIEWS: &str = "aurahub.video.views";
pub const TOPIC_BATCH_UPLOAD_JOBS: &str = "aurahub.batch-upload-jobs";
pub const TOPIC_VIDEO_LIFECYCLE: &str = "aurahub.video.lifecycle";

pub const GROUP_VIEWS_FLUSHER: &str = "aurahub-views-flusher";
pub const GROUP_BATCH_UPLOAD_JOBS: &str = "aurahub-batch-upload-worker";
pub const GROUP_OPENSEARCH_INDEXER: &str = "aurahub-opensearch-indexer";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoViewEvent {
    #[serde(rename = "videoId")]
    pub video_id: String,
    #[serde(rename = "userId", default, skip_serializing_if = "String::is_empty")]
    pub user_id: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchUploadJobEvent {
    #[serde(rename = "jobId")]
    pub job_id: String,
    #[serde(rename = "userId")]
    pub user_id: String,
    #[serde(rename = "playlistId", default, skip_serializing_if = "String::is_empty")]
    pub playlist_id: String,
    pub title: String,
    #[serde(rename = "videoUrl")]
    pub video_url: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub visibility: String,
    #[serde(rename = "isShort", default)]
    pub is_short: bool,
    #[serde(rename = "isAdult", default)]
    pub is_adult: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoLifecycleEvent {
    pub action: String, // "created", "updated", "deleted"
    #[serde(rename = "videoId")]
    pub video_id: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Clone)]
pub struct Courier {
    pub kafka: Arc<Kafka>,
    producer: Arc<Producer>,
}

impl Courier {
    /// Connects to Kafka if `KAFKA_BROKERS` is set; returns `None` in standby mode.
    pub async fn from_config(cfg: &Config) -> Option<Self> {
        if cfg.kafka_brokers.is_empty() {
            info!("[Kafka] No brokers configured. Courier operating in standby mode.");
            return None;
        }

        let brokers = cfg.kafka_brokers.join(",");
        let mut builder = Kafka::builder(&brokers)
            .client_id("aurahub-rust")
            .connect_timeout(Duration::from_secs(15))
            .request_timeout(Duration::from_secs(20));

        if !cfg.kafka_user.is_empty() && !cfg.kafka_password.is_empty() {
            let mut tls = if cfg.kafka_insecure {
                TlsConfig::insecure()
            } else {
                TlsConfig::new().with_native_roots()
            };
            if let Some((host, _)) = cfg.kafka_brokers[0].split_once(':') {
                tls = tls.with_sni_hostname(host);
            }
            let auth = match cfg.kafka_auth_method.to_lowercase().as_str() {
                "plain" => AuthConfig::sasl_plain(&cfg.kafka_user, &cfg.kafka_password),
                "scram-sha-512" => {
                    AuthConfig::sasl_scram_sha512(&cfg.kafka_user, &cfg.kafka_password)
                }
                _ => AuthConfig::sasl_scram_sha256(&cfg.kafka_user, &cfg.kafka_password),
            }
            .with_tls(tls);
            builder = builder.security(auth);
        }

        let kafka = match builder.connect().await {
            Ok(k) => k,
            Err(err) => {
                warn!("[Kafka] Failed to connect to {brokers}: {err}");
                return None;
            }
        };

        let producer = match kafka.producer().build().await {
            Ok(p) => p,
            Err(err) => {
                warn!("[Kafka] Failed to build producer: {err}");
                return None;
            }
        };

        info!("[Kafka] Courier connected to {brokers}");
        Some(Self {
            kafka: Arc::new(kafka),
            producer: Arc::new(producer),
        })
    }

    pub async fn publish<T: Serialize>(&self, topic: &str, key: &str, payload: &T) -> Result<(), String> {
        let data = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
        let record = Record::new(topic, data).key(key.as_bytes().to_vec());
        self.producer
            .send(record)
            .await
            .map(|_| ())
            .map_err(|e| {
                warn!("[Kafka] Failed to publish to {topic}: {e}");
                e.to_string()
            })
    }

    pub async fn close(&self) {
        let _ = self.producer.close().await;
    }
}
