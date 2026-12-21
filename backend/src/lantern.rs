//! Lantern — OpenSearch HTTP client for full-text BM25 search and edge-ngram autocomplete.

use std::time::Duration;

use chrono::{DateTime, Utc};
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::{info, warn};

pub const INDEX_VIDEOS: &str = "aurahub_videos";

const INDEX_VIDEOS_SCHEMA: &str = r#"{
  "settings": {
    "number_of_shards": 1,
    "number_of_replicas": 1,
    "analysis": {
      "tokenizer": {
        "edge_ngram_tokenizer": {
          "type": "edge_ngram",
          "min_gram": 2,
          "max_gram": 20,
          "token_chars": ["letter", "digit"]
        }
      },
      "analyzer": {
        "autocomplete_analyzer": {
          "type": "custom",
          "tokenizer": "edge_ngram_tokenizer",
          "filter": ["lowercase"]
        },
        "autocomplete_search": {
          "type": "custom",
          "tokenizer": "standard",
          "filter": ["lowercase"]
        }
      }
    }
  },
  "mappings": {
    "properties": {
      "id": { "type": "keyword" },
      "fileId": { "type": "keyword" },
      "title": {
        "type": "text",
        "analyzer": "standard",
        "fields": {
          "autocomplete": {
            "type": "text",
            "analyzer": "autocomplete_analyzer",
            "search_analyzer": "autocomplete_search"
          },
          "keyword": {
            "type": "keyword",
            "ignore_above": 256
          }
        }
      },
      "description": { "type": "text", "analyzer": "standard" },
      "category": { "type": "keyword" },
      "tags": { "type": "keyword" },
      "thumbnailUrl": { "type": "keyword", "index": false },
      "views": { "type": "integer" },
      "isShort": { "type": "boolean" },
      "isAdult": { "type": "boolean" },
      "visibility": { "type": "keyword" },
      "uploaderId": { "type": "keyword" },
      "uploaderUsername": {
        "type": "text",
        "fields": { "keyword": { "type": "keyword" } }
      },
      "createdAt": { "type": "date" }
    }
  }
}"#;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoDocument {
    pub id: String,
    #[serde(rename = "fileId", default)]
    pub file_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(rename = "thumbnailUrl", default)]
    pub thumbnail_url: String,
    #[serde(default)]
    pub views: i32,
    #[serde(rename = "isShort", default)]
    pub is_short: bool,
    #[serde(rename = "isAdult", default)]
    pub is_adult: bool,
    #[serde(default)]
    pub visibility: String,
    #[serde(rename = "uploaderId", default)]
    pub uploader_id: String,
    #[serde(rename = "uploaderUsername", default)]
    pub uploader_username: String,
    #[serde(rename = "createdAt")]
    pub created_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug)]
pub struct AutocompleteSuggestion {
    pub id: String,
    pub file_id: String,
    pub title: String,
    pub thumbnail_url: String,
    pub category: String,
    pub uploader_username: String,
}

#[derive(Clone, Debug)]
pub struct SearchResult {
    pub videos: Vec<VideoDocument>,
    pub total: i64,
}

#[derive(Clone)]
pub struct Lantern {
    client: Client,
    base_url: String,
    username: String,
    password: String,
}

impl Lantern {
    /// Parses `raw_url` (supporting inline `user:pass@host`) and returns `None` if unconfigured.
    pub fn from_config(raw_url: &str, username: &str, password: &str, insecure: bool) -> Option<Self> {
        let trimmed = raw_url.trim();
        if trimmed.is_empty() {
            info!("[OpenSearch] No cluster URL configured. Operating in standby mode.");
            return None;
        }

        let mut user = username.to_string();
        let mut pass = password.to_string();
        let base_url = match reqwest::Url::parse(trimmed) {
            Ok(mut u) => {
                if user.is_empty() && !u.username().is_empty() {
                    user = u.username().to_string();
                }
                if pass.is_empty()
                    && let Some(p) = u.password()
                {
                    pass = p.to_string();
                }
                let _ = u.set_username("");
                let _ = u.set_password(None);
                u.to_string().trim_end_matches('/').to_string()
            }
            Err(_) => trimmed.trim_end_matches('/').to_string(),
        };

        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .danger_accept_invalid_certs(insecure)
            .build()
            .ok()?;

        info!("[OpenSearch] Client initialized for cluster: {base_url}");
        Some(Self {
            client,
            base_url,
            username: user,
            password: pass,
        })
    }

    fn auth(&self, req: RequestBuilder) -> RequestBuilder {
        if !self.username.is_empty() || !self.password.is_empty() {
            req.basic_auth(&self.username, Some(&self.password))
        } else {
            req
        }
    }

    #[allow(dead_code)]
    pub async fn ping(&self) -> Result<(), String> {
        let resp = self
            .auth(self.client.get(format!("{}/", self.base_url)))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(format!("HTTP {}", resp.status()))
        }
    }

    pub async fn ensure_index(&self) -> Result<(), String> {
        let url = format!("{}/{}", self.base_url, INDEX_VIDEOS);
        let head = self
            .auth(self.client.head(&url))
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if head.status() == StatusCode::OK {
            info!("[OpenSearch] Index '{INDEX_VIDEOS}' verified.");
            return Ok(());
        }

        info!("[OpenSearch] Index '{INDEX_VIDEOS}' not found, creating with edge-ngram schema...");
        let resp = self
            .auth(self.client.put(&url))
            .header("content-type", "application/json")
            .body(INDEX_VIDEOS_SCHEMA)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(format!("create index failed ({status}): {text}"));
        }
        info!("[OpenSearch] Index '{INDEX_VIDEOS}' successfully created.");
        Ok(())
    }

    pub async fn index_video(&self, doc: &VideoDocument) -> Result<(), String> {
        let url = format!("{}/{INDEX_VIDEOS}/_doc/{}", self.base_url, doc.id);
        let resp = self
            .auth(self.client.put(url))
            .json(doc)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if resp.status().is_success() {
            Ok(())
        } else {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            warn!("[OpenSearch] index_video {} failed ({status}): {text}", doc.id);
            Err(format!("HTTP {status}: {text}"))
        }
    }

    pub async fn delete_video(&self, video_id: &str) -> Result<(), String> {
        if video_id.is_empty() {
            return Ok(());
        }
        let url = format!("{}/{INDEX_VIDEOS}/_doc/{video_id}?refresh=wait_for", self.base_url);
        let resp = self
            .auth(self.client.delete(url))
            .send()
            .await
            .map_err(|e| {
                warn!("[OpenSearch] delete_video {video_id} request failed: {e}");
                e.to_string()
            })?;
        if resp.status().is_success() || resp.status() == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            warn!("[OpenSearch] delete_video {video_id} failed ({status}): {text}");
            Err(format!("HTTP {status}: {text}"))
        }
    }

    /// Removes all documents from `aurahub_videos` while preserving index settings and mappings.
    pub async fn wipe_all_docs(&self) -> Result<i64, String> {
        let url = format!(
            "{}/{INDEX_VIDEOS}/_delete_by_query?refresh=true&conflicts=proceed",
            self.base_url
        );
        let resp = self
            .auth(self.client.post(url))
            .json(&json!({ "query": { "match_all": {} } }))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(format!("HTTP {status}: {text}"));
        }
        let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        Ok(body["deleted"].as_i64().unwrap_or(0))
    }

    pub async fn search_videos(
        &self,
        q: &str,
        category: &str,
        show_adult: bool,
        sort: &str,
        limit: usize,
        offset: usize,
    ) -> Result<SearchResult, String> {
        let mut filter = vec![
            json!({ "term": { "visibility": "public" } }),
            json!({ "term": { "isAdult": show_adult } }),
        ];
        if !category.is_empty() && category != "All" {
            filter.push(json!({ "term": { "category": category } }));
        }

        let clean_q = q.trim();
        let must = if clean_q.is_empty() {
            json!({ "match_all": {} })
        } else {
            json!({
                "bool": {
                    "should": [
                        { "match_phrase": { "title": { "query": clean_q, "boost": 10 } } },
                        {
                            "multi_match": {
                                "query": clean_q,
                                "fields": ["title^5", "title.autocomplete^4", "tags^3", "uploaderUsername^2", "description^1"],
                                "fuzziness": "AUTO",
                                "prefix_length": 0
                            }
                        }
                    ],
                    "minimum_should_match": 1
                }
            })
        };

        let sort_clause = match sort.to_lowercase().as_str() {
            "latest" | "recent" | "date_desc" => json!([{ "createdAt": "desc" }]),
            "trending" | "popular" | "views_desc" => {
                json!([{ "views": "desc" }, { "_score": "desc" }])
            }
            _ => json!([{ "_score": "desc" }, { "views": "desc" }]),
        };

        let body = json!({
            "from": offset,
            "size": limit.clamp(1, 100),
            "query": { "bool": { "must": must, "filter": filter } },
            "sort": sort_clause,
        });

        let resp = self
            .auth(self.client.post(format!("{}/{INDEX_VIDEOS}/_search", self.base_url)))
            .json(&body)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }

        let parsed: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        let total = parsed["hits"]["total"]["value"]
            .as_i64()
            .or_else(|| parsed["hits"]["total"].as_i64())
            .unwrap_or(0);
        let videos = parsed["hits"]["hits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|h| serde_json::from_value::<VideoDocument>(h["_source"].clone()).ok())
            .collect();

        Ok(SearchResult { videos, total })
    }

    pub async fn autocomplete(
        &self,
        prefix: &str,
        show_adult: bool,
        limit: usize,
    ) -> Result<Vec<AutocompleteSuggestion>, String> {
        let clean = prefix.trim();
        if clean.chars().count() < 2 {
            return Ok(vec![]);
        }

        let body = json!({
            "size": limit.clamp(1, 20),
            "query": {
                "bool": {
                    "should": [
                        { "multi_match": { "query": clean, "fields": ["title.autocomplete^5", "title^3"] } },
                        { "multi_match": { "query": clean, "fields": ["title^3", "title.autocomplete^2"], "fuzziness": "AUTO" } }
                    ],
                    "minimum_should_match": 1,
                    "filter": [
                        { "term": { "visibility": "public" } },
                        { "term": { "isAdult": show_adult } }
                    ]
                }
            },
            "sort": [{ "_score": "desc" }, { "views": "desc" }]
        });

        let resp = self
            .auth(self.client.post(format!("{}/{INDEX_VIDEOS}/_search", self.base_url)))
            .json(&body)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }

        let parsed: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        let suggestions = parsed["hits"]["hits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|h| {
                let doc = serde_json::from_value::<VideoDocument>(h["_source"].clone()).ok()?;
                Some(AutocompleteSuggestion {
                    id: doc.id,
                    file_id: doc.file_id,
                    title: doc.title,
                    thumbnail_url: doc.thumbnail_url,
                    category: doc.category,
                    uploader_username: doc.uploader_username,
                })
            })
            .collect();

        Ok(suggestions)
    }
}
