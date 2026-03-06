use tauri::State;

use crate::error::AppError;
use crate::storage::db::Database;

use super::helpers;

#[tauri::command]
pub async fn create_local_backup(
    db: State<'_, Database>,
    output_path: String,
) -> Result<String, AppError> {
    let data = helpers::collect_backup_data(&db).await?;

    let file = std::fs::File::create(&output_path)
        .map_err(|e| AppError::Io(e.to_string()))?;
    helpers::write_backup_zip(file, &data)?;

    Ok(output_path)
}

#[tauri::command]
pub async fn restore_local_backup(
    db: State<'_, Database>,
    backup_path: String,
) -> Result<serde_json::Value, AppError> {
    let (rules_str, bookshelf_str, progress_str, history_str) =
        tokio::task::spawn_blocking(move || -> Result<(String, String, String, String), AppError> {
            use std::io::Read;
            let file = std::fs::File::open(&backup_path)
                .map_err(|e| AppError::Io(e.to_string()))?;
            let mut archive = zip::ZipArchive::new(file)
                .map_err(|e| AppError::Io(format!("Invalid backup file: {}", e)))?;

            let read_entry = |archive: &mut zip::ZipArchive<std::fs::File>, name: &str| -> Result<String, AppError> {
                match archive.by_name(name) {
                    Ok(mut f) => {
                        let mut s = String::new();
                        f.read_to_string(&mut s)
                            .map_err(|e| AppError::Io(format!("Failed to read {}: {}", name, e)))?;
                        Ok(s)
                    }
                    Err(_) => Ok(String::new()),
                }
            };

            let rules = read_entry(&mut archive, "rules.json")?;
            let bookshelf = read_entry(&mut archive, "bookshelf.json")?;
            let progress = read_entry(&mut archive, "progress.json")?;
            let history = read_entry(&mut archive, "history.json")?;

            Ok((rules, bookshelf, progress, history))
        })
        .await
        .map_err(|e| AppError::Internal(e.to_string()))??;

    helpers::restore_backup_data(&db, &rules_str, &bookshelf_str, &progress_str, &history_str).await
}
