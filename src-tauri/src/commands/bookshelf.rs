use tauri::State;

use crate::error::AppError;
use crate::storage::db::Database;
use crate::storage::queries;

use super::helpers::json_value_to_string;

#[tauri::command]
pub async fn list_bookshelf(
    db: State<'_, Database>,
    type_filter: Option<String>,
    origin_format: Option<String>,
    sort_by: Option<String>,
    page: Option<u32>,
    limit: Option<u32>,
) -> Result<Vec<serde_json::Value>, AppError> {
    let limit = limit.unwrap_or(20);
    let offset = page.unwrap_or(0) * limit;
    let rows = queries::list_bookshelf(db.pool(), type_filter.as_deref(), origin_format.as_deref(), sort_by.as_deref(), limit, offset).await?;

    let mut seen = std::collections::HashSet::new();
    let items: Vec<serde_json::Value> = rows
        .into_iter()
        .filter_map(|(_id, json, _ct)| serde_json::from_str::<serde_json::Value>(&json).ok())
        .filter(|item| {
            let source_id = item.get("source_id").and_then(|v| v.as_str()).unwrap_or("");
            let url = item.get("url").and_then(|v| v.as_str())
                .or_else(|| item.get("id").and_then(|v| v.as_str()))
                .unwrap_or("");
            seen.insert(format!("{}:{}", source_id, url))
        })
        .collect();
    Ok(items)
}

#[tauri::command]
pub async fn add_to_bookshelf(
    db: State<'_, Database>,
    content_item: serde_json::Value,
) -> Result<(), AppError> {
    let id = json_value_to_string(content_item.get("id")).unwrap_or_default();
    let url = json_value_to_string(content_item.get("url")).unwrap_or_default();
    let source_id = json_value_to_string(content_item.get("source_id")).unwrap_or_default();
    let content_type = content_item
        .get("meta")
        .and_then(|v| v.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("Novel")
        .to_string();
    let json = serde_json::to_string(&content_item)?;
    queries::add_to_bookshelf(db.pool(), &id, &json, &source_id, &content_type, &url).await
}


#[tauri::command]
pub async fn remove_from_bookshelf(
    db: State<'_, Database>,
    ids: Vec<String>,
) -> Result<(), AppError> {
    queries::remove_from_bookshelf(db.pool(), &ids).await
}

#[tauri::command]
pub async fn list_history(
    db: State<'_, Database>,
    page: Option<u32>,
    limit: Option<u32>,
    keyword: Option<String>,
    origin_format: Option<String>,
    content_type: Option<String>,
) -> Result<Vec<serde_json::Value>, AppError> {
    let limit = limit.unwrap_or(50);
    let offset = page.unwrap_or(0) * limit;
    let rows = queries::list_history(db.pool(), limit, offset, keyword.as_deref(), origin_format.as_deref(), content_type.as_deref()).await?;
    let items: Vec<serde_json::Value> = rows
        .into_iter()
        .filter_map(|(id, json, _ct, ts, src_id)| {
            let mut val: serde_json::Value = serde_json::from_str(&json).ok()?;
            if let Some(obj) = val.as_object_mut() {
                obj.insert("history_id".to_string(), serde_json::Value::Number(serde_json::Number::from(id)));
                obj.insert("viewed_at".to_string(), serde_json::Value::String(ts.replace(' ', "T")));
                obj.entry("source_id").or_insert(serde_json::Value::String(src_id));
            }
            Some(val)
        })
        .collect();
    Ok(items)
}

#[tauri::command]
pub async fn delete_history_items(
    db: State<'_, Database>,
    ids: Vec<i64>,
) -> Result<u64, AppError> {
    queries::delete_history_items(db.pool(), &ids).await
}

#[tauri::command]
pub async fn clear_bookshelf(db: State<'_, Database>) -> Result<(), AppError> {
    queries::clear_bookshelf(db.pool()).await
}

#[tauri::command]
pub async fn clear_history(db: State<'_, Database>) -> Result<(), AppError> {
    queries::clear_history(db.pool()).await
}

#[tauri::command]
pub async fn save_progress(
    db: State<'_, Database>,
    content_id: String,
    source_id: String,
    content_type: String,
    progress: serde_json::Value,
) -> Result<(), AppError> {
    let json = serde_json::to_string(&progress)?;
    queries::save_progress(db.pool(), &content_id, &source_id, &content_type, &json).await?;
    let _ = queries::update_bookshelf_last_read(db.pool(), &content_id).await;
    Ok(())
}

#[tauri::command]
pub async fn get_progress(
    db: State<'_, Database>,
    content_id: String,
) -> Result<Option<serde_json::Value>, AppError> {
    let json = queries::get_progress(db.pool(), &content_id).await?;
    Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
}
