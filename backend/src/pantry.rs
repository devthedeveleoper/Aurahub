//! Pantry — all the env ingredients for booting the server.

use std::env;

#[derive(Clone, Debug)]
pub struct Config {
    pub database_url: String,
    pub valkey_url: String,
    pub port: u16,
    pub jwt_secret: String,
    pub allowed_origins: Vec<String>,
    pub opensearch_url: String,
    pub opensearch_user: String,
    pub opensearch_password: String,
    pub opensearch_insecure: bool,
    pub kafka_brokers: Vec<String>,
    pub kafka_user: String,
    pub kafka_password: String,
    pub kafka_auth_method: String,
    pub kafka_insecure: bool,
    pub upload_folder_id: String,
    pub freeimage_api_key: String,
    pub tmdb_read_token: String,
    pub tmdb_api_key: String,
    pub mongo_uri: String,
    pub mongo_collection: String,
    pub mongo_sync_collection: String,
    pub mongo_sync_uploader_id: String,
    pub mongo_sync_category: String,
    pub mongo_sync_visibility: String,
    pub mongo_sync_is_adult: bool,
    pub mongo_sync_is_short: bool,
}

impl Config {
    pub fn from_env() -> Self {
        let _ = dotenvy::dotenv();

        let database_url = env::var("DATABASE_URL")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "postgres://postgres:postgres@localhost:5432/aurahub?sslmode=disable".to_string());

        let valkey_url = env::var("VALKEY_URL")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "redis://localhost:6379/0".to_string());

        let port = env::var("PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8080);

        let jwt_secret = env::var("JWT_SECRET").unwrap_or_default();

        let raw_origins = env::var("FRONTEND_ORIGINS")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "http://localhost:5173".to_string());

        let allowed_origins = raw_origins
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(ToOwned::to_owned)
            .collect();

        let opensearch_url = env::var("OPENSEARCH_URL").unwrap_or_default();
        let opensearch_user = env::var("OPENSEARCH_USER").unwrap_or_default();
        let opensearch_password = env::var("OPENSEARCH_PASSWORD").unwrap_or_default();
        let opensearch_insecure = matches!(
            env::var("OPENSEARCH_INSECURE_SKIP_VERIFY").as_deref(),
            Ok("true") | Ok("1")
        );

        let kafka_brokers = env::var("KAFKA_BROKERS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        let kafka_user = env::var("KAFKA_USER").unwrap_or_default();
        let kafka_password = env::var("KAFKA_PASSWORD").unwrap_or_default();
        let kafka_auth_method = env::var("KAFKA_AUTH_METHOD")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "scram-sha-256".to_string());
        let mut kafka_insecure = matches!(
            env::var("KAFKA_INSECURE_SKIP_VERIFY").as_deref(),
            Ok("true") | Ok("1")
        );
        if !kafka_user.is_empty()
            && !kafka_password.is_empty()
            && env::var("KAFKA_CA_CERT_PATH").unwrap_or_default().is_empty()
            && env::var("KAFKA_CA_CERT").unwrap_or_default().is_empty()
        {
            kafka_insecure = true;
        }
        let upload_folder_id = env::var("UPLOAD_FOLDER_ID").unwrap_or_default();
        let freeimage_api_key = env::var("FREEIMAGE_API_KEY").unwrap_or_default();
        let tmdb_read_token = env::var("TMDB_READ_TOKEN").unwrap_or_default();
        let tmdb_api_key = env::var("TMDB_API_KEY").unwrap_or_default();

        let mongo_uri = env::var("MONGO_URI").unwrap_or_default();
        let mongo_collection = env::var("MONGO_COLLECTION")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "links".to_string());
        let mongo_sync_collection = env::var("MONGO_SYNC_COLLECTION")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "synced_titles".to_string());
        let mongo_sync_uploader_id = env::var("MONGO_SYNC_UPLOADER_ID").unwrap_or_default();
        let mongo_sync_category = env::var("MONGO_SYNC_CATEGORY")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "Other".to_string());
        let mongo_sync_visibility = match env::var("MONGO_SYNC_VISIBILITY")
            .ok()
            .map(|v| v.trim().to_lowercase())
            .as_deref()
        {
            Some("private") => "private".to_string(),
            Some("unlisted") => "unlisted".to_string(),
            _ => "public".to_string(),
        };
        let mongo_sync_is_adult = !matches!(
            env::var("MONGO_SYNC_IS_ADULT").as_deref(),
            Ok("false") | Ok("0")
        );
        let mongo_sync_is_short = matches!(
            env::var("MONGO_SYNC_IS_SHORT").as_deref(),
            Ok("true") | Ok("1")
        );

        Self {
            database_url,
            valkey_url,
            port,
            jwt_secret,
            allowed_origins,
            opensearch_url,
            opensearch_user,
            opensearch_password,
            opensearch_insecure,
            kafka_brokers,
            kafka_user,
            kafka_password,
            kafka_auth_method,
            kafka_insecure,
            upload_folder_id,
            freeimage_api_key,
            tmdb_read_token,
            tmdb_api_key,
            mongo_uri,
            mongo_collection,
            mongo_sync_collection,
            mongo_sync_uploader_id,
            mongo_sync_category,
            mongo_sync_visibility,
            mongo_sync_is_adult,
            mongo_sync_is_short,
        }
    }

    pub fn tmdb_configured(&self) -> bool {
        !self.tmdb_read_token.trim().is_empty() || !self.tmdb_api_key.trim().is_empty()
    }

    pub fn tmdb_credential_mode(&self) -> &'static str {
        if !self.tmdb_read_token.trim().is_empty() {
            "v4_bearer"
        } else if !self.tmdb_api_key.trim().is_empty() {
            "v3_api_key"
        } else {
            "none"
        }
    }
}
