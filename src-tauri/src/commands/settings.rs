use tauri::State;

use crate::error::AppError;
use crate::storage::db::Database;
use crate::storage::queries;

#[tauri::command]
pub async fn get_cache_stats(
    db: State<'_, Database>,
) -> Result<serde_json::Value, AppError> {
    let (count, size) = queries::get_cache_stats(db.pool()).await?;
    Ok(serde_json::json!({
        "count": count,
        "size_bytes": size,
    }))
}

#[tauri::command]
pub async fn clear_content_cache(db: State<'_, Database>) -> Result<(), AppError> {
    queries::clear_cache(db.pool()).await
}

#[tauri::command]
pub async fn list_search_history(
    db: State<'_, Database>,
    limit: Option<u32>,
) -> Result<Vec<String>, AppError> {
    queries::list_search_history(db.pool(), limit.unwrap_or(20)).await
}

#[tauri::command]
pub async fn clear_search_history(db: State<'_, Database>) -> Result<(), AppError> {
    queries::clear_search_history(db.pool()).await
}

#[tauri::command]
pub async fn clear_browse_history(db: State<'_, Database>) -> Result<(), AppError> {
    queries::clear_history(db.pool()).await
}
