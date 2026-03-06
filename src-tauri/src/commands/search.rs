use std::sync::Arc;

use tauri::State;

use crate::engine::image_proxy::MediaProxy;
use crate::engine::CrawlEngine;
use crate::error::AppError;
use crate::models::content::ContentItem;
use crate::rule_system::jar_spider::JarSpiderRuntime;
use crate::rule_system::pipeline;
use crate::rule_system::spider::SpiderRuntime;
use crate::storage::db::Database;
use crate::storage::queries;

use super::helpers::{ensure_source_proxy_config, load_rule_by_source_id};

#[tauri::command]
pub async fn search(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    spider: State<'_, Arc<SpiderRuntime>>,
    jar_spider: State<'_, Arc<JarSpiderRuntime>>,
    media_proxy: State<'_, Arc<MediaProxy>>,
    keyword: String,
    source_ids: Option<Vec<String>>,
) -> Result<Vec<ContentItem>, AppError> {
    queries::add_search_keyword(db.pool(), &keyword).await?;

    let rule_rows = queries::list_rules(db.pool(), None).await?;
    let ids_filter = source_ids.as_ref();

    let mut all_items = Vec::new();

    for (id, _name, _url, _ct, _group, _origin, enabled, _has_search, _hs, _hca) in &rule_rows {
        if !enabled {
            continue;
        }
        if let Some(filter) = ids_filter {
            if !filter.contains(id) {
                continue;
            }
        }

        let rule = match load_rule_by_source_id(&db, id).await {
            Ok(r) => r,
            _ => continue,
        };
        ensure_source_proxy_config(&media_proxy, id, &rule).await;

        let has_search = rule.search.is_some()
            || rule
                .script
                .as_ref()
                .map_or(false, |s| s.file.is_some() || s.inline.is_some());
        if !has_search {
            continue;
        }

        match pipeline::execute_search(
            &engine,
            &rule,
            &keyword,
            1,
            Some(&spider),
            Some(&jar_spider),
        )
        .await
        {
            Ok(items) => all_items.extend(items),
            Err(e) => {
                tracing::warn!(source_id = %id, error = %e, "Search failed for source");
            }
        }
    }

    Ok(all_items)
}
