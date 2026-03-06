use sqlx::SqlitePool;
use tracing::debug;

use crate::error::AppError;

// === Generic helpers ===

pub async fn delete_by_ids<T: ToString + Send + Sync>(
    pool: &SqlitePool,
    table: &str,
    column: &str,
    ids: &[T],
) -> Result<u64, AppError> {
    if ids.is_empty() {
        return Ok(0);
    }
    let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    let query_str = format!(
        "DELETE FROM {} WHERE {} IN ({})",
        table, column, placeholders
    );
    let mut q = sqlx::query(&query_str);
    for id in ids {
        q = q.bind(id.to_string());
    }
    let result = q
        .execute(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(result.rows_affected())
}

// === Rules CRUD ===

pub async fn insert_rule(
    pool: &SqlitePool,
    id: &str,
    name: &str,
    base_url: &str,
    content_type: &str,
    group: Option<&str>,
    origin_format: &str,
    rule_json: &str,
    impl_hash: &str,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO rules (id, name, base_url, content_type, group_name, origin_format, rule_json, impl_hash) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name, base_url=excluded.base_url, content_type=excluded.content_type, group_name=excluded.group_name, origin_format=excluded.origin_format, rule_json=excluded.rule_json, impl_hash=excluded.impl_hash, updated_at=datetime('now')"
    )
    .bind(id).bind(name).bind(base_url).bind(content_type).bind(group).bind(origin_format).bind(rule_json).bind(impl_hash)
    .execute(pool).await.map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn get_rule(pool: &SqlitePool, id: &str) -> Result<Option<String>, AppError> {
    let row: Option<(String,)> = sqlx::query_as("SELECT rule_json FROM rules WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(row.map(|r| r.0))
}

pub type RuleRow = (
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    bool,
    bool,
    String,
    String,
);

pub async fn list_rules(
    pool: &SqlitePool,
    content_type: Option<&str>,
) -> Result<Vec<RuleRow>, AppError> {
    let has_search_expr = "CASE WHEN json_extract(rule_json, '$.search') IS NOT NULL OR json_extract(rule_json, '$.script') IS NOT NULL THEN 1 ELSE 0 END";
    let rows = if let Some(ct) = content_type {
        let sql = format!(
            "SELECT id, name, base_url, content_type, group_name, origin_format, enabled, {}, COALESCE(health_status, 'unknown'), COALESCE(health_checked_at, '') FROM rules WHERE content_type = ? ORDER BY name",
            has_search_expr
        );
        sqlx::query_as::<_, RuleRow>(&sql)
            .bind(ct)
            .fetch_all(pool)
            .await
    } else {
        let sql = format!(
            "SELECT id, name, base_url, content_type, group_name, origin_format, enabled, {}, COALESCE(health_status, 'unknown'), COALESCE(health_checked_at, '') FROM rules ORDER BY name",
            has_search_expr
        );
        sqlx::query_as::<_, RuleRow>(&sql)
            .fetch_all(pool)
            .await
    };
    rows.map_err(|e| AppError::Storage(e.to_string()))
}

pub async fn delete_rules(pool: &SqlitePool, ids: &[String]) -> Result<u64, AppError> {
    delete_by_ids(pool, "rules", "id", ids).await
}

pub async fn query_rules_by_impl_hash(
    pool: &SqlitePool,
    hash: &str,
) -> Result<Vec<(String, String)>, AppError> {
    sqlx::query_as::<_, (String, String)>(
        "SELECT id, name FROM rules WHERE impl_hash = ? AND impl_hash != ''",
    )
    .bind(hash)
    .fetch_all(pool)
    .await
    .map_err(|e| AppError::Storage(e.to_string()))
}

pub async fn update_health_status(
    pool: &SqlitePool,
    id: &str,
    status: &str,
    checked_at: &str,
) -> Result<(), AppError> {
    sqlx::query(
        "UPDATE rules SET health_status = ?, health_checked_at = ?, updated_at = datetime('now') WHERE id = ?",
    )
    .bind(status)
    .bind(checked_at)
    .bind(id)
    .execute(pool)
    .await
    .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn update_impl_hash(
    pool: &SqlitePool,
    id: &str,
    impl_hash: &str,
) -> Result<(), AppError> {
    sqlx::query("UPDATE rules SET impl_hash = ? WHERE id = ?")
        .bind(impl_hash)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn list_rules_without_hash(
    pool: &SqlitePool,
) -> Result<Vec<(String, String)>, AppError> {
    sqlx::query_as::<_, (String, String)>(
        "SELECT id, rule_json FROM rules WHERE impl_hash IS NULL OR impl_hash = ''",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| AppError::Storage(e.to_string()))
}

pub async fn toggle_rule_enabled(
    pool: &SqlitePool,
    id: &str,
    enabled: bool,
) -> Result<(), AppError> {
    let result =
        sqlx::query("UPDATE rules SET enabled = ?, updated_at = datetime('now') WHERE id = ?")
            .bind(enabled)
            .bind(id)
            .execute(pool)
            .await
            .map_err(|e| AppError::Storage(e.to_string()))?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("Rule '{}' not found", id)));
    }
    Ok(())
}

// === Rule Subscriptions ===

pub async fn list_subscriptions(
    pool: &SqlitePool,
) -> Result<
    Vec<(
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        i64,
        String,
    )>,
    AppError,
> {
    sqlx::query_as::<_, (String, String, Option<String>, Option<String>, Option<String>, String, i64, String)>(
        "SELECT id, url, name, format, last_updated, update_status, rule_count, created_at FROM rule_subscriptions ORDER BY created_at DESC"
    )
    .fetch_all(pool)
    .await
    .map_err(|e| AppError::Storage(e.to_string()))
}

pub async fn insert_subscription(
    pool: &SqlitePool,
    id: &str,
    url: &str,
    name: Option<&str>,
    format: Option<&str>,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO rule_subscriptions (id, url, name, format) VALUES (?, ?, ?, ?) ON CONFLICT(url) DO UPDATE SET name=COALESCE(excluded.name, name), format=COALESCE(excluded.format, format)"
    )
    .bind(id).bind(url).bind(name).bind(format)
    .execute(pool)
    .await
    .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn delete_subscription(pool: &SqlitePool, id: &str) -> Result<(), AppError> {
    sqlx::query("DELETE FROM rule_subscriptions WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn update_subscription_status(
    pool: &SqlitePool,
    id: &str,
    status: &str,
    rule_count: i64,
) -> Result<(), AppError> {
    sqlx::query("UPDATE rule_subscriptions SET update_status = ?, rule_count = ?, last_updated = datetime('now') WHERE id = ?")
        .bind(status).bind(rule_count).bind(id)
        .execute(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn get_stale_subscriptions(
    pool: &SqlitePool,
    hours: i64,
) -> Result<Vec<(String, String, Option<String>)>, AppError> {
    sqlx::query_as::<_, (String, String, Option<String>)>(
        "SELECT id, url, format FROM rule_subscriptions WHERE last_updated IS NULL OR datetime(last_updated, ?) < datetime('now')",
    )
    .bind(format!("+{} hours", hours))
    .fetch_all(pool)
    .await
    .map_err(|e| AppError::Storage(e.to_string()))
}

// === Bookshelf ===

pub async fn add_to_bookshelf(
    pool: &SqlitePool,
    id: &str,
    content_json: &str,
    source_id: &str,
    content_type: &str,
    url: &str,
) -> Result<(), AppError> {
    // Delete by primary key
    let _ = sqlx::query("DELETE FROM bookshelf WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await;
    // Delete by source_id + content_url (catches duplicates stored under a different primary key)
    if !url.is_empty() {
        let _ = sqlx::query("DELETE FROM bookshelf WHERE source_id = ? AND content_url = ?")
            .bind(source_id)
            .bind(url)
            .execute(pool)
            .await;
    }
    sqlx::query(
        "INSERT INTO bookshelf (id, content_json, source_id, content_type, content_url) VALUES (?, ?, ?, ?, ?)"
    )
    .bind(id).bind(content_json).bind(source_id).bind(content_type).bind(url)
    .execute(pool).await.map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn remove_from_bookshelf(pool: &SqlitePool, ids: &[String]) -> Result<(), AppError> {
    delete_by_ids(pool, "bookshelf", "id", ids).await?;
    Ok(())
}

pub async fn clear_bookshelf(pool: &SqlitePool) -> Result<(), AppError> {
    sqlx::query("DELETE FROM bookshelf")
        .execute(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn list_bookshelf(
    pool: &SqlitePool,
    content_type: Option<&str>,
    origin_format: Option<&str>,
    sort_by: Option<&str>,
    limit: u32,
    offset: u32,
) -> Result<Vec<(String, String, String)>, AppError> {
    let mut sql = String::from("SELECT b.id, b.content_json, b.content_type FROM bookshelf b");
    let mut conditions = Vec::new();

    if origin_format.is_some() {
        sql.push_str(" JOIN rules r ON b.source_id = r.id");
    }

    if content_type.is_some() {
        conditions.push("b.content_type = ?");
    }
    if origin_format.is_some() {
        conditions.push("r.origin_format = ?");
    }

    if !conditions.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&conditions.join(" AND "));
    }

    let order = match sort_by.unwrap_or("last_read") {
        "added" => " ORDER BY b.added_at DESC",
        "title" => " ORDER BY json_extract(b.content_json, '$.title') COLLATE NOCASE ASC",
        _ => " ORDER BY b.last_read_at DESC NULLS LAST, b.added_at DESC",
    };
    sql.push_str(order);
    sql.push_str(" LIMIT ? OFFSET ?");

    let mut query = sqlx::query_as::<_, (String, String, String)>(&sql);
    if let Some(ct) = content_type {
        query = query.bind(ct);
    }
    if let Some(of) = origin_format {
        query = query.bind(of);
    }
    query = query.bind(limit).bind(offset);

    query
        .fetch_all(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))
}

pub async fn update_bookshelf_last_read(
    pool: &SqlitePool,
    content_id: &str,
) -> Result<(), AppError> {
    sqlx::query("UPDATE bookshelf SET last_read_at = datetime('now') WHERE id = ?")
        .bind(content_id)
        .execute(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

// === Reading Progress ===

pub async fn save_progress(
    pool: &SqlitePool,
    content_id: &str,
    source_id: &str,
    content_type: &str,
    progress_json: &str,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT OR REPLACE INTO reading_progress (content_id, source_id, content_type, progress_json, updated_at) VALUES (?, ?, ?, ?, datetime('now'))"
    )
    .bind(content_id).bind(source_id).bind(content_type).bind(progress_json)
    .execute(pool).await.map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn get_progress(pool: &SqlitePool, content_id: &str) -> Result<Option<String>, AppError> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT progress_json FROM reading_progress WHERE content_id = ?")
            .bind(content_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(row.map(|r| r.0))
}

// === Browse History ===

pub async fn add_history(
    pool: &SqlitePool,
    content_id: &str,
    content_json: &str,
    source_id: &str,
    content_type: &str,
) -> Result<(), AppError> {
    let pattern = format!("%\"id\":\"{}\",%", content_id.replace('"', "\\\""));
    let _ = sqlx::query("DELETE FROM browse_history WHERE source_id = ? AND content_json LIKE ?")
        .bind(source_id)
        .bind(&pattern)
        .execute(pool)
        .await;
    sqlx::query(
        "INSERT INTO browse_history (content_json, source_id, content_type) VALUES (?, ?, ?)",
    )
    .bind(content_json)
    .bind(source_id)
    .bind(content_type)
    .execute(pool)
    .await
    .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn list_history(
    pool: &SqlitePool,
    limit: u32,
    offset: u32,
    keyword: Option<&str>,
    origin_format: Option<&str>,
    content_type: Option<&str>,
) -> Result<Vec<(i64, String, String, String, String)>, AppError> {
    let mut sql = String::from("SELECT h.id, h.content_json, h.content_type, h.viewed_at, h.source_id FROM browse_history h");
    let mut conditions = Vec::new();

    if origin_format.is_some() {
        sql.push_str(" JOIN rules r ON h.source_id = r.id");
    }

    if keyword.filter(|k| !k.is_empty()).is_some() {
        conditions.push("h.content_json LIKE ?");
    }
    if origin_format.is_some() {
        conditions.push("r.origin_format = ?");
    }
    if content_type.is_some() {
        conditions.push("h.content_type = ?");
    }

    if !conditions.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&conditions.join(" AND "));
    }
    sql.push_str(" ORDER BY h.viewed_at DESC LIMIT ? OFFSET ?");

    let mut query = sqlx::query_as::<_, (i64, String, String, String, String)>(&sql);
    if let Some(kw) = keyword.filter(|k| !k.is_empty()) {
        let pattern = format!("%{}%", kw);
        query = query.bind(pattern);
    }
    if let Some(of) = origin_format {
        query = query.bind(of);
    }
    if let Some(ct) = content_type {
        query = query.bind(ct);
    }
    query = query.bind(limit).bind(offset);

    query
        .fetch_all(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))
}

pub async fn delete_history_items(pool: &SqlitePool, ids: &[i64]) -> Result<u64, AppError> {
    delete_by_ids(pool, "browse_history", "id", ids).await
}

pub async fn clear_history(pool: &SqlitePool) -> Result<(), AppError> {
    sqlx::query("DELETE FROM browse_history")
        .execute(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

// === Search History ===

pub async fn add_search_keyword(pool: &SqlitePool, keyword: &str) -> Result<(), AppError> {
    sqlx::query("DELETE FROM search_history WHERE keyword = ?")
        .bind(keyword)
        .execute(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    sqlx::query("INSERT INTO search_history (keyword) VALUES (?)")
        .bind(keyword)
        .execute(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn clear_search_history(pool: &SqlitePool) -> Result<(), AppError> {
    sqlx::query("DELETE FROM search_history")
        .execute(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn list_search_history(pool: &SqlitePool, limit: u32) -> Result<Vec<String>, AppError> {
    let rows: Vec<(String,)> =
        sqlx::query_as("SELECT keyword FROM search_history ORDER BY searched_at DESC LIMIT ?")
            .bind(limit)
            .fetch_all(pool)
            .await
            .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}

// === Export helpers (for backup) ===

pub async fn list_all_bookshelf(
    pool: &SqlitePool,
) -> Result<Vec<(String, String, String, String)>, AppError> {
    sqlx::query_as::<_, (String, String, String, String)>(
        "SELECT id, content_json, source_id, content_type FROM bookshelf ORDER BY added_at DESC",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| AppError::Storage(e.to_string()))
}

pub async fn list_all_progress(
    pool: &SqlitePool,
) -> Result<Vec<(String, String, String, String)>, AppError> {
    sqlx::query_as::<_, (String, String, String, String)>(
        "SELECT content_id, source_id, content_type, progress_json FROM reading_progress",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| AppError::Storage(e.to_string()))
}

pub async fn list_all_history(
    pool: &SqlitePool,
) -> Result<Vec<(String, String, String, String)>, AppError> {
    sqlx::query_as::<_, (String, String, String, String)>(
        "SELECT content_json, source_id, content_type, viewed_at FROM browse_history ORDER BY viewed_at DESC"
    )
    .fetch_all(pool)
    .await
    .map_err(|e| AppError::Storage(e.to_string()))
}

// === Restore helpers (for backup) ===

pub async fn restore_bookshelf_items(
    pool: &SqlitePool,
    items: &[(String, String, String, String, String)],
) -> Result<usize, AppError> {
    let mut count = 0;
    for (id, content_json, source_id, content_type, url) in items {
        let exists: Option<(String,)> = sqlx::query_as("SELECT id FROM bookshelf WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(|e| AppError::Storage(e.to_string()))?;
        if exists.is_none() {
            add_to_bookshelf(pool, id, content_json, source_id, content_type, url).await?;
            count += 1;
        }
    }
    Ok(count)
}

pub async fn restore_progress_items(
    pool: &SqlitePool,
    items: &[(String, String, String, String)],
) -> Result<usize, AppError> {
    let mut count = 0;
    for (content_id, source_id, content_type, progress_json) in items {
        save_progress(pool, content_id, source_id, content_type, progress_json).await?;
        count += 1;
    }
    Ok(count)
}

pub async fn restore_history_items(
    pool: &SqlitePool,
    items: &[(String, String, String)],
) -> Result<usize, AppError> {
    let mut count = 0;
    for (content_json, source_id, content_type) in items {
        let content_id = serde_json::from_str::<serde_json::Value>(content_json)
            .ok()
            .and_then(|v| {
                v.get("id")
                    .and_then(|id| id.as_str().map(|s| s.to_string()))
            })
            .unwrap_or_default();
        if !content_id.is_empty() {
            add_history(pool, &content_id, content_json, source_id, content_type).await?;
            count += 1;
        }
    }
    Ok(count)
}

// === Content Cache ===

pub async fn cache_content(
    pool: &SqlitePool,
    id: &str,
    source_id: &str,
    content_type: &str,
    url: &str,
    data: &[u8],
) -> Result<(), AppError> {
    let size = data.len() as i64;
    sqlx::query(
        "INSERT OR REPLACE INTO content_cache (id, source_id, content_type, url, data, size_bytes) VALUES (?, ?, ?, ?, ?, ?)"
    )
    .bind(id).bind(source_id).bind(content_type).bind(url).bind(data).bind(size)
    .execute(pool).await.map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn get_cached_content(pool: &SqlitePool, id: &str) -> Result<Option<Vec<u8>>, AppError> {
    let row: Option<(Vec<u8>,)> = sqlx::query_as("SELECT data FROM content_cache WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    if row.is_some() {
        sqlx::query("UPDATE content_cache SET last_accessed = datetime('now') WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await
            .ok();
    }
    Ok(row.map(|r| r.0))
}

pub async fn get_cache_stats(pool: &SqlitePool) -> Result<(i64, i64), AppError> {
    let row: (i64, i64) =
        sqlx::query_as("SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM content_cache")
            .fetch_one(pool)
            .await
            .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(row)
}

pub async fn clear_cache(pool: &SqlitePool) -> Result<(), AppError> {
    sqlx::query("DELETE FROM content_cache")
        .execute(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

// === Source Cookies ===

pub async fn upsert_cookies(
    pool: &SqlitePool,
    source_id: &str,
    domain: &str,
    cookies: &[(String, String, String, Option<i64>, bool, bool)],
) -> Result<(), AppError> {
    for (name, value, path, expires, http_only, secure) in cookies {
        sqlx::query(
            "INSERT INTO source_cookies (source_id, domain, name, value, path, expires, http_only, secure)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(source_id, domain, name) DO UPDATE SET value=excluded.value, path=excluded.path, expires=excluded.expires, http_only=excluded.http_only, secure=excluded.secure, updated_at=datetime('now')"
        )
        .bind(source_id).bind(domain).bind(name).bind(value).bind(path)
        .bind(expires).bind(http_only).bind(secure)
        .execute(pool).await.map_err(|e| AppError::Storage(e.to_string()))?;
    }
    debug!(source_id, domain, count = cookies.len(), "Cookies upserted");
    Ok(())
}

pub async fn get_cookies_for_source(
    pool: &SqlitePool,
    source_id: &str,
) -> Result<Vec<(String, String, String, String, Option<i64>)>, AppError> {
    sqlx::query_as::<_, (String, String, String, String, Option<i64>)>(
        "SELECT domain, name, value, path, expires FROM source_cookies WHERE source_id = ? ORDER BY domain, name"
    ).bind(source_id).fetch_all(pool).await.map_err(|e| AppError::Storage(e.to_string()))
}

pub async fn clear_cookies_for_source(pool: &SqlitePool, source_id: &str) -> Result<(), AppError> {
    sqlx::query("DELETE FROM source_cookies WHERE source_id = ?")
        .bind(source_id)
        .execute(pool)
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?;
    Ok(())
}

pub async fn cleanup_expired_cookies(pool: &SqlitePool) -> Result<u64, AppError> {
    let result = sqlx::query(
        "DELETE FROM source_cookies WHERE expires IS NOT NULL AND expires < unixepoch()",
    )
    .execute(pool)
    .await
    .map_err(|e| AppError::Storage(e.to_string()))?;
    debug!(count = result.rows_affected(), "Expired cookies cleaned up");
    Ok(result.rows_affected())
}
