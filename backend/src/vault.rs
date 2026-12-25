//! Vault — PostgreSQL connection pool and schema keeper.

use std::time::Duration;

use redis::AsyncCommands;
use redis::aio::ConnectionManager;
use sqlx::{Connection, PgConnection, PgPool};
use sqlx::postgres::PgPoolOptions;
use tracing::info;
use uuid::Uuid;

const SCHEMA_SQL: &str = include_str!("../schema.sql");

pub async fn connect_postgres(database_url: &str) -> Result<PgPool, sqlx::Error> {
    // Run a single direct connection check first so DNS/TLS/auth errors surface
    // immediately instead of being masked by SQLx's `pool timed out`.
    let probe = PgConnection::connect(database_url).await?;
    let _ = probe.close().await;

    let pool = PgPoolOptions::new()
        .max_connections(10)
        .min_connections(1)
        .acquire_timeout(Duration::from_secs(30))
        .idle_timeout(Duration::from_secs(300))
        .max_lifetime(Duration::from_secs(300))
        .connect(database_url)
        .await?;

    sqlx::query("SELECT 1").execute(&pool).await?;
    Ok(pool)
}

/// Idempotently initializes schema, enums, extensions, and indexes from backend/db/schema.sql.
pub async fn ensure_schema(pool: &PgPool) -> Result<(), sqlx::Error> {
    info!("[Database] Verifying database schema and enums...");
    for stmt in split_sql_statements(SCHEMA_SQL) {
        sqlx::query(&stmt).execute(pool).await?;
    }
    info!("[Database] Database schema verified successfully.");
    Ok(())
}

/// Splits raw SQL into executable statements while preserving DO $$ ... $$ blocks.
pub fn split_sql_statements(sql: &str) -> Vec<String> {
    let mut statements = Vec::new();
    let mut current = String::new();
    let mut in_dollar_quote = false;

    for line in sql.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("--") {
            continue;
        }
        if line.matches("$$").count() % 2 == 1 {
            in_dollar_quote = !in_dollar_quote;
        }
        current.push_str(line);
        current.push('\n');

        if !in_dollar_quote && trimmed.ends_with(';') {
            let stmt = current.trim().trim_end_matches(';').trim();
            if !stmt.is_empty() {
                statements.push(stmt.to_string());
            }
            current.clear();
        }
    }

    let leftover = current.trim();
    if !leftover.is_empty() {
        statements.push(leftover.to_string());
    }
    statements
}

/// Resolves a video UUID from either a UUID string or a Streamtape `file_id`.
pub async fn resolve_video_uuid(pool: &PgPool, identifier: &str) -> Option<Uuid> {
    if let Ok(id) = Uuid::parse_str(identifier) {
        return Some(id);
    }
    sqlx::query_scalar::<_, Uuid>("SELECT id FROM videos WHERE file_id = $1")
        .bind(identifier)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

/// Clears cached public feeds and search entries in Valkey.
pub async fn invalidate_feed_cache(cache: &Option<ConnectionManager>) {
    let Some(cache) = cache else { return };
    let mut conn = cache.clone();
    for pattern in ["feed:videos:*", "search:*", "search:auto:*", "autocomplete:*"] {
        let mut cursor: u64 = 0;
        loop {
            let res: Result<(u64, Vec<String>), _> = redis::cmd("SCAN")
                .arg(cursor)
                .arg("MATCH")
                .arg(pattern)
                .arg("COUNT")
                .arg(100)
                .query_async(&mut conn)
                .await;
            let Ok((next, keys)) = res else { break };
            if !keys.is_empty() {
                let _: Result<(), _> = conn.del(keys).await;
            }
            if next == 0 {
                break;
            }
            cursor = next;
        }
    }
}

/// Clamps pagination parameters to sane bounds.
pub fn page_limit(page: Option<i64>, limit: Option<i64>, default_limit: i64, max_limit: i64) -> (i64, i64) {
    let p = page.unwrap_or(1).max(1);
    let l = limit.unwrap_or(default_limit).clamp(1, max_limit);
    (p, l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_dollar_quoted_do_blocks() {
        let sample = r#"
-- comment
DO $$ BEGIN CREATE TYPE foo AS ENUM ('a', 'b'); EXCEPTION WHEN duplicate_object THEN NULL; END $$;
CREATE TABLE IF NOT EXISTS bar (id INT);
"#;
        let stmts = split_sql_statements(sample);
        assert_eq!(stmts.len(), 2);
        assert!(stmts[0].starts_with("DO $$"));
        assert!(stmts[0].ends_with("END $$"));
        assert!(stmts[1].starts_with("CREATE TABLE"));
    }
}
