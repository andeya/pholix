use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use std::str::FromStr;
use tracing::info;

use crate::error::AppError;

pub struct Database {
    pool: SqlitePool,
}

impl Database {
    pub async fn new(db_path: &str) -> Result<Self, AppError> {
        let options = SqliteConnectOptions::from_str(db_path)
            .map_err(|e| AppError::Storage(e.to_string()))?
            .create_if_missing(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await
            .map_err(|e| AppError::Storage(e.to_string()))?;

        let db = Self { pool };
        db.run_migrations().await?;
        info!("Database initialized at {}", db_path);
        Ok(db)
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    async fn run_migrations(&self) -> Result<(), AppError> {
        sqlx::query(SCHEMA_SQL)
            .execute(&self.pool)
            .await
            .map_err(|e| AppError::Storage(format!("Migration failed: {}", e)))?;

        // Add content_url column for existing databases (ignore error if already exists)
        let _ =
            sqlx::query("ALTER TABLE bookshelf ADD COLUMN content_url TEXT NOT NULL DEFAULT ''")
                .execute(&self.pool)
                .await;

        // Migrate rules table for dedup/health-check feature
        for col_sql in [
            "ALTER TABLE rules ADD COLUMN impl_hash TEXT DEFAULT ''",
            "ALTER TABLE rules ADD COLUMN health_status TEXT DEFAULT 'unknown'",
            "ALTER TABLE rules ADD COLUMN health_checked_at TEXT DEFAULT ''",
        ] {
            let _ = sqlx::query(col_sql).execute(&self.pool).await;
        }

        // Create index after columns are guaranteed to exist
        let _ = sqlx::query("CREATE INDEX IF NOT EXISTS idx_rules_impl_hash ON rules(impl_hash)")
            .execute(&self.pool)
            .await;

        Ok(())
    }
}

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS rules (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    base_url TEXT NOT NULL,
    content_type TEXT NOT NULL,
    group_name TEXT,
    origin_format TEXT DEFAULT 'native',
    enabled INTEGER DEFAULT 1,
    rule_json TEXT NOT NULL,
    impl_hash TEXT DEFAULT '',
    health_status TEXT DEFAULT 'unknown',
    health_checked_at TEXT DEFAULT '',
    created_at TEXT DEFAULT (datetime('now')),
    updated_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS rule_subscriptions (
    id TEXT PRIMARY KEY,
    url TEXT NOT NULL UNIQUE,
    name TEXT,
    format TEXT,
    last_updated TEXT,
    update_status TEXT DEFAULT 'unknown',
    rule_count INTEGER DEFAULT 0,
    created_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS bookshelf (
    id TEXT PRIMARY KEY,
    content_json TEXT NOT NULL,
    source_id TEXT NOT NULL,
    content_type TEXT NOT NULL,
    content_url TEXT NOT NULL DEFAULT '',
    sort_order INTEGER DEFAULT 0,
    pinned INTEGER DEFAULT 0,
    last_read_at TEXT,
    added_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS reading_progress (
    content_id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL,
    content_type TEXT NOT NULL,
    progress_json TEXT NOT NULL,
    updated_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS browse_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    content_json TEXT NOT NULL,
    source_id TEXT NOT NULL,
    content_type TEXT NOT NULL,
    viewed_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS search_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    keyword TEXT NOT NULL,
    searched_at TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS content_cache (
    id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL,
    content_type TEXT NOT NULL,
    url TEXT NOT NULL,
    data BLOB,
    size_bytes INTEGER DEFAULT 0,
    cached_at TEXT DEFAULT (datetime('now')),
    last_accessed TEXT DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS source_cookies (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_id TEXT NOT NULL,
    domain TEXT NOT NULL,
    name TEXT NOT NULL,
    value TEXT NOT NULL,
    path TEXT DEFAULT '/',
    expires INTEGER,
    http_only INTEGER DEFAULT 0,
    secure INTEGER DEFAULT 0,
    created_at TEXT DEFAULT (datetime('now')),
    updated_at TEXT DEFAULT (datetime('now')),
    UNIQUE(source_id, domain, name)
);

CREATE INDEX IF NOT EXISTS idx_rules_content_type ON rules(content_type);
CREATE INDEX IF NOT EXISTS idx_rules_group ON rules(group_name);
CREATE INDEX IF NOT EXISTS idx_bookshelf_content_type ON bookshelf(content_type);
CREATE INDEX IF NOT EXISTS idx_bookshelf_last_read ON bookshelf(last_read_at DESC);
CREATE INDEX IF NOT EXISTS idx_reading_progress_source ON reading_progress(source_id);
CREATE INDEX IF NOT EXISTS idx_browse_history_viewed ON browse_history(viewed_at DESC);
CREATE INDEX IF NOT EXISTS idx_search_history_searched ON search_history(searched_at DESC);
CREATE INDEX IF NOT EXISTS idx_content_cache_source ON content_cache(source_id);
CREATE INDEX IF NOT EXISTS idx_content_cache_accessed ON content_cache(last_accessed);
CREATE INDEX IF NOT EXISTS idx_source_cookies_source ON source_cookies(source_id);
CREATE INDEX IF NOT EXISTS idx_source_cookies_domain ON source_cookies(source_id, domain);

CREATE TRIGGER IF NOT EXISTS limit_search_history
AFTER INSERT ON search_history
BEGIN
    DELETE FROM search_history WHERE id IN (
        SELECT id FROM search_history ORDER BY searched_at DESC LIMIT -1 OFFSET 100
    );
END;
"#;
