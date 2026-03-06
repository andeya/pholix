use std::sync::Arc;

use tauri::State;

use crate::engine::image_proxy::MediaProxy;
use crate::engine::CrawlEngine;
use crate::error::AppError;
use crate::models::content::ContentDetail;
use crate::rule_system::jar_spider::JarSpiderRuntime;
use crate::rule_system::pipeline;
use crate::rule_system::spider::SpiderRuntime;
use crate::storage::db::Database;
use crate::storage::queries;

use super::helpers::{ensure_source_proxy_config, load_cookies_string, load_rule_by_source_id};

#[tauri::command]
pub async fn get_detail(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    spider: State<'_, Arc<SpiderRuntime>>,
    jar_spider: State<'_, Arc<JarSpiderRuntime>>,
    media_proxy: State<'_, Arc<MediaProxy>>,
    source_id: String,
    url: String,
) -> Result<ContentDetail, AppError> {
    let mut rule = load_rule_by_source_id(&db, &source_id).await?;
    ensure_source_proxy_config(&media_proxy, &source_id, &rule).await;
    if let Some(cookies) = load_cookies_string(&db, &source_id).await {
        let existing = rule.fetch.cookies.as_deref().unwrap_or("");
        rule.fetch.cookies = Some(if existing.is_empty() {
            cookies
        } else {
            format!("{}; {}", existing, cookies)
        });
    }
    let detail =
        pipeline::execute_detail(&engine, &rule, &url, Some(&spider), Some(&jar_spider)).await?;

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
    )
    .await
    {
        tracing::warn!(error = %e, "Failed to record browse history");
    }

    Ok(detail)
}
