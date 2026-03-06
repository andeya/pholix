use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use tauri::State;
use tokio::sync::Mutex;
use tracing::warn;

use crate::engine::image_proxy::MediaProxy;
use crate::engine::CrawlEngine;
use crate::error::AppError;
use crate::models::content::{Category, ContentItem};
use crate::models::rule::Tab;
use crate::rule_system::jar_spider::JarSpiderRuntime;
use crate::rule_system::pipeline;
use crate::rule_system::spider::SpiderRuntime;
use crate::storage::db::Database;

use super::helpers::{ensure_source_proxy_config, load_rule_by_source_id};

const THROTTLE_WARN_INTERVAL_MS: u128 = 200;
const THROTTLE_CLEANUP_SECS: u64 = 60;

pub struct BrowseThrottle {
    last_requests: Mutex<HashMap<(String, String), Instant>>,
}

impl BrowseThrottle {
    pub fn new() -> Self {
        Self {
            last_requests: Mutex::new(HashMap::new()),
        }
    }

    async fn record_and_check(&self, source_id: &str, category: &str) -> bool {
        let mut map = self.last_requests.lock().await;
        let key = (source_id.to_string(), category.to_string());
        let now = Instant::now();
        let is_rapid = if let Some(last) = map.get(&key) {
            now.duration_since(*last).as_millis() < THROTTLE_WARN_INTERVAL_MS
        } else {
            false
        };
        map.retain(|_, v| now.duration_since(*v).as_secs() < THROTTLE_CLEANUP_SECS);
        map.insert(key, now);
        is_rapid
    }
}

#[tauri::command]
pub async fn list_content(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    spider: State<'_, Arc<SpiderRuntime>>,
    jar_spider: State<'_, Arc<JarSpiderRuntime>>,
    media_proxy: State<'_, Arc<MediaProxy>>,
    throttle: State<'_, BrowseThrottle>,
    source_id: String,
    category: Option<String>,
    tab: Option<String>,
    page: Option<u32>,
) -> Result<Vec<ContentItem>, AppError> {
    let cat_key = category.as_deref().unwrap_or("");
    if throttle.record_and_check(&source_id, cat_key).await {
        warn!(source_id = %source_id, category = cat_key, "Rapid browse requests detected (<200ms interval)");
    }
    let rule = load_rule_by_source_id(&db, &source_id).await?;
    ensure_source_proxy_config(&media_proxy, &source_id, &rule).await;
    let page = page.unwrap_or(1);
    pipeline::execute_browse(
        &engine,
        &rule,
        category.as_deref(),
        tab.as_deref(),
        page,
        Some(&spider),
        Some(&jar_spider),
    )
    .await
}

#[tauri::command]
pub async fn get_categories(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    spider: State<'_, Arc<SpiderRuntime>>,
    jar_spider: State<'_, Arc<JarSpiderRuntime>>,
    source_id: String,
) -> Result<Vec<Category>, AppError> {
    let rule = load_rule_by_source_id(&db, &source_id).await?;
    pipeline::execute_categories(&engine, &rule, Some(&spider), Some(&jar_spider)).await
}

#[tauri::command]
pub async fn get_tabs(db: State<'_, Database>, source_id: String) -> Result<Vec<Tab>, AppError> {
    let rule = load_rule_by_source_id(&db, &source_id).await?;
    Ok(pipeline::execute_tabs(&rule))
}
