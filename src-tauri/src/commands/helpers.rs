use std::sync::Arc;

use crate::engine::image_proxy::{MediaProxy, SourceProxyConfig};
use crate::error::AppError;
use crate::models::rule::Rule;
use crate::rule_system::fingerprint::compute_impl_hash;
use crate::storage::db::Database;
use crate::storage::queries;

pub async fn persist_rule(db: &Database, rule: &Rule) -> Result<(), AppError> {
    let impl_hash = if rule.impl_hash.is_empty() {
        compute_impl_hash(rule)
    } else {
        rule.impl_hash.clone()
    };
    let json = serde_json::to_string(rule)?;
    queries::insert_rule(
        db.pool(),
        &rule.id,
        &rule.source.name,
        &rule.source.base_url,
        &rule.source.content_type,
        rule.source.group.as_deref(),
        rule.source.origin_format.as_deref().unwrap_or("native"),
        &json,
        &impl_hash,
    )
    .await
}

pub async fn load_rule_by_source_id(db: &Database, source_id: &str) -> Result<Rule, AppError> {
    let json_str = queries::get_rule(db.pool(), source_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Rule '{}' not found", source_id)))?;
    serde_json::from_str(&json_str).map_err(|e| AppError::Parse(e.to_string()))
}

/// Set up SourceProxyConfig from a rule's fetch config so the media proxy
/// sends the correct Referer/User-Agent when proxying cover images.
pub async fn ensure_source_proxy_config(proxy: &Arc<MediaProxy>, source_id: &str, rule: &Rule) {
    let config = SourceProxyConfig {
        referer: Some(rule.source.base_url.clone()),
        user_agent: rule.fetch.user_agent.clone(),
        cookies: rule.fetch.cookies.clone(),
        extra_headers: rule.fetch.headers.clone(),
    };
    proxy.set_source_config(source_id, config).await;
}

/// Load stored cookies for a source and return as a formatted cookie string.
/// Returns None if no cookies are found.
pub async fn load_cookies_string(db: &Database, source_id: &str) -> Option<String> {
    let cookies = queries::get_cookies_for_source(db.pool(), source_id)
        .await
        .ok()?;
    if cookies.is_empty() {
        return None;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let parts: Vec<String> = cookies
        .into_iter()
        .filter(|(_, _, _, _, expires)| expires.map_or(true, |exp| exp > now))
        .map(|(_, name, value, _, _)| format!("{}={}", name, value))
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("; "))
    }
}

pub struct BackupExport {
    pub rules: String,
    pub bookshelf: String,
    pub progress: String,
    pub history: String,
    pub manifest: serde_json::Value,
}

pub async fn collect_backup_data(db: &Database) -> Result<BackupExport, AppError> {
    let rules_list = queries::list_rules(db.pool(), None).await?;
    let mut rule_jsons = Vec::new();
    for (id, ..) in &rules_list {
        match queries::get_rule(db.pool(), id).await {
            Ok(Some(json)) => rule_jsons.push(json),
            Ok(None) => {}
            Err(e) => tracing::warn!(id, error = %e, "Failed to export rule, skipping"),
        }
    }
    let rules_export = format!("[{}]", rule_jsons.join(","));

    let bookshelf_rows = queries::list_all_bookshelf(db.pool()).await?;
    let bookshelf_items: Vec<serde_json::Value> = bookshelf_rows
        .iter()
        .filter_map(|(_id, json, _sid, _ct)| serde_json::from_str(json).ok())
        .collect();
    let bookshelf_export = serde_json::to_string(&bookshelf_items)?;

    let progress_rows = queries::list_all_progress(db.pool()).await?;
    let progress_items: Vec<serde_json::Value> = progress_rows
        .iter()
        .map(|(content_id, source_id, content_type, progress_json)| {
            serde_json::json!({
                "content_id": content_id,
                "source_id": source_id,
                "content_type": content_type,
                "progress": serde_json::from_str::<serde_json::Value>(progress_json).unwrap_or_default(),
            })
        })
        .collect();
    let progress_export = serde_json::to_string(&progress_items)?;

    let history_rows = queries::list_all_history(db.pool()).await?;
    let history_items: Vec<serde_json::Value> = history_rows
        .iter()
        .filter_map(|(json, source_id, content_type, viewed_at)| {
            let mut val: serde_json::Value = serde_json::from_str(json).ok()?;
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "source_id".to_string(),
                    serde_json::Value::String(source_id.clone()),
                );
                obj.insert(
                    "content_type".to_string(),
                    serde_json::Value::String(content_type.clone()),
                );
                obj.insert(
                    "viewed_at".to_string(),
                    serde_json::Value::String(viewed_at.clone()),
                );
            }
            Some(val)
        })
        .collect();
    let history_export = serde_json::to_string(&history_items)?;

    let manifest = serde_json::json!({
        "app": "pholix",
        "created_at": chrono::Utc::now().to_rfc3339(),
        "rule_count": rule_jsons.len(),
        "bookshelf_count": bookshelf_items.len(),
        "progress_count": progress_items.len(),
        "history_count": history_items.len(),
    });

    Ok(BackupExport {
        rules: rules_export,
        bookshelf: bookshelf_export,
        progress: progress_export,
        history: history_export,
        manifest,
    })
}

pub fn write_backup_zip<W: std::io::Write + std::io::Seek>(
    writer: W,
    data: &BackupExport,
) -> Result<(), AppError> {
    use zip::write::SimpleFileOptions;

    let mut zip = zip::ZipWriter::new(writer);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    for (name, content) in [
        ("rules.json", &data.rules),
        ("bookshelf.json", &data.bookshelf),
        ("progress.json", &data.progress),
        ("history.json", &data.history),
    ] {
        zip.start_file(name, options)
            .map_err(|e| AppError::Io(e.to_string()))?;
        std::io::Write::write_all(&mut zip, content.as_bytes())
            .map_err(|e| AppError::Io(e.to_string()))?;
    }

    zip.start_file("manifest.json", options)
        .map_err(|e| AppError::Io(e.to_string()))?;
    std::io::Write::write_all(&mut zip, data.manifest.to_string().as_bytes())
        .map_err(|e| AppError::Io(e.to_string()))?;

    zip.finish().map_err(|e| AppError::Io(e.to_string()))?;
    Ok(())
}

pub async fn restore_backup_data(
    db: &Database,
    rules_str: &str,
    bookshelf_str: &str,
    progress_str: &str,
    history_str: &str,
) -> Result<serde_json::Value, AppError> {
    let mut restored_rules = 0usize;
    if !rules_str.is_empty() {
        let rules: Vec<serde_json::Value> = serde_json::from_str(rules_str).unwrap_or_default();
        for rule_val in &rules {
            if let Ok(rule) = serde_json::from_value::<crate::models::rule::Rule>(rule_val.clone())
            {
                persist_rule(db, &rule).await?;
                restored_rules += 1;
            }
        }
    }

    let mut restored_bookshelf = 0usize;
    if !bookshelf_str.is_empty() {
        let items: Vec<serde_json::Value> = serde_json::from_str(bookshelf_str).unwrap_or_default();
        let restore_items: Vec<(String, String, String, String, String)> = items
            .iter()
            .filter_map(|v| {
                let id = v.get("id")?.as_str()?.to_string();
                let source_id = v.get("source_id")?.as_str()?.to_string();
                let url = v
                    .get("url")
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                let content_type = v
                    .get("meta")
                    .and_then(|m| m.get("type"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("Novel")
                    .to_string();
                let json = serde_json::to_string(v).ok()?;
                Some((id, json, source_id, content_type, url))
            })
            .collect();
        restored_bookshelf = queries::restore_bookshelf_items(db.pool(), &restore_items).await?;
    }

    let mut restored_progress = 0usize;
    if !progress_str.is_empty() {
        let items: Vec<serde_json::Value> = serde_json::from_str(progress_str).unwrap_or_default();
        let restore_items: Vec<(String, String, String, String)> = items
            .iter()
            .filter_map(|v| {
                let content_id = v.get("content_id")?.as_str()?.to_string();
                let source_id = v.get("source_id")?.as_str()?.to_string();
                let content_type = v.get("content_type")?.as_str()?.to_string();
                let progress = v
                    .get("progress")
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "{}".to_string());
                Some((content_id, source_id, content_type, progress))
            })
            .collect();
        restored_progress = queries::restore_progress_items(db.pool(), &restore_items).await?;
    }

    let mut restored_history = 0usize;
    if !history_str.is_empty() {
        let items: Vec<serde_json::Value> = serde_json::from_str(history_str).unwrap_or_default();
        let restore_items: Vec<(String, String, String)> = items
            .iter()
            .filter_map(|v| {
                let source_id = v.get("source_id")?.as_str()?.to_string();
                let content_type = v
                    .get("content_type")
                    .and_then(|t| t.as_str())
                    .unwrap_or("Novel")
                    .to_string();
                let json = serde_json::to_string(v).ok()?;
                Some((json, source_id, content_type))
            })
            .collect();
        restored_history = queries::restore_history_items(db.pool(), &restore_items).await?;
    }

    Ok(serde_json::json!({
        "restored_rules": restored_rules,
        "restored_bookshelf": restored_bookshelf,
        "restored_progress": restored_progress,
        "restored_history": restored_history,
    }))
}

pub fn json_value_to_string(val: Option<&serde_json::Value>) -> Option<String> {
    val.map(|v| match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        other => other.to_string(),
    })
    .filter(|s| !s.is_empty())
}
