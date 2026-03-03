use std::sync::Arc;

use tauri::State;

use crate::engine::CrawlEngine;
use crate::error::AppError;
use crate::models::content::{Category, ContentItem};
use crate::models::rule::{Rule, Tab};
use crate::rule_system::pipeline;
use crate::storage::db::Database;
use crate::storage::queries;

#[tauri::command]
pub async fn list_content(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    source_id: String,
    category: Option<String>,
    tab: Option<String>,
    page: Option<u32>,
) -> Result<Vec<ContentItem>, AppError> {
    let rule = load_rule(&db, &source_id).await?;
    let page = page.unwrap_or(1);
    pipeline::execute_browse(&engine, &rule, category.as_deref(), tab.as_deref(), page).await
}

#[tauri::command]
pub async fn get_categories(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    source_id: String,
) -> Result<Vec<Category>, AppError> {
    let rule = load_rule(&db, &source_id).await?;
    pipeline::execute_categories(&engine, &rule).await
}

#[tauri::command]
pub async fn get_tabs(
    db: State<'_, Database>,
    source_id: String,
) -> Result<Vec<Tab>, AppError> {
    let rule = load_rule(&db, &source_id).await?;
    Ok(pipeline::execute_tabs(&rule))
}

async fn load_rule(db: &Database, source_id: &str) -> Result<Rule, AppError> {
    let json_str = queries::get_rule(db.pool(), source_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Rule '{}' not found", source_id)))?;
    let rule: Rule = serde_json::from_str(&json_str)?;
    Ok(rule)
}
