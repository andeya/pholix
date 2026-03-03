use std::sync::Arc;

use tauri::State;

use crate::engine::CrawlEngine;
use crate::error::AppError;
use crate::models::content::ContentItem;
use crate::models::rule::Rule;
use crate::rule_system::pipeline;
use crate::storage::db::Database;
use crate::storage::queries;

#[tauri::command]
pub async fn search(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    keyword: String,
    source_ids: Option<Vec<String>>,
) -> Result<Vec<ContentItem>, AppError> {
    queries::add_search_keyword(db.pool(), &keyword).await?;

    let rule_rows = queries::list_rules(db.pool(), None).await?;
    let ids_filter = source_ids.as_ref();

    let mut all_items = Vec::new();

    for (id, _name, _url, _ct, _group, _origin, enabled) in &rule_rows {
        if !enabled {
            continue;
        }
        if let Some(filter) = ids_filter {
            if !filter.contains(id) {
                continue;
            }
        }

        let json_str = match queries::get_rule(db.pool(), id).await {
            Ok(Some(j)) => j,
            _ => continue,
        };
        let rule: Rule = match serde_json::from_str(&json_str) {
            Ok(r) => r,
            _ => continue,
        };

        if rule.search.is_none() {
            continue;
        }

        match pipeline::execute_search(&engine, &rule, &keyword, 1).await {
            Ok(items) => all_items.extend(items),
            Err(e) => {
                tracing::warn!(source_id = %id, error = %e, "Search failed for source");
            }
        }
    }

    Ok(all_items)
}
