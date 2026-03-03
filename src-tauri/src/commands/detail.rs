use std::sync::Arc;

use tauri::State;

use crate::engine::CrawlEngine;
use crate::error::AppError;
use crate::models::content::ContentDetail;
use crate::models::rule::Rule;
use crate::rule_system::pipeline;
use crate::storage::db::Database;
use crate::storage::queries;

#[tauri::command]
pub async fn get_detail(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    source_id: String,
    url: String,
) -> Result<ContentDetail, AppError> {
    let json_str = queries::get_rule(db.pool(), &source_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Rule '{}' not found", source_id)))?;
    let rule: Rule = serde_json::from_str(&json_str)?;
    let detail = pipeline::execute_detail(&engine, &rule, &url).await?;

    let content_for_history = serde_json::json!({
        "id": detail.item.id,
        "title": detail.item.title,
        "cover": detail.item.cover,
        "url": detail.item.url,
        "source_id": source_id,
    });
    if let Err(e) = queries::add_history(
        db.pool(),
        &detail.item.id,
        &content_for_history.to_string(),
        &source_id,
        &rule.source.content_type,
    ).await {
        tracing::warn!(error = %e, "Failed to record browse history");
    }

    Ok(detail)
}
