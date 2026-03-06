use std::io::Read;

use tauri::State;

use crate::error::AppError;
use crate::storage::db::Database;
use crate::webdav::{RemoteFile, WebDavClient};

use super::helpers;

#[tauri::command]
pub async fn webdav_test_connection(
    url: String,
    username: String,
    password: String,
) -> Result<bool, AppError> {
    let client = WebDavClient::new(&url, &username, &password)?;
    client.test_connection().await
}

#[tauri::command]
pub async fn webdav_backup(
    db: State<'_, Database>,
    url: String,
    username: String,
    password: String,
    remote_dir: String,
) -> Result<String, AppError> {
    let data = helpers::collect_backup_data(&db).await?;

    let mut zip_buf = Vec::new();
    helpers::write_backup_zip(std::io::Cursor::new(&mut zip_buf), &data)?;

    let filename = format!("pholix-backup-{}.zip", chrono::Utc::now().format("%Y%m%d-%H%M%S"));
    let remote_path = format!("{}/{}", remote_dir.trim_end_matches('/'), filename);

    let client = WebDavClient::new(&url, &username, &password)?;
    client.ensure_directory(&remote_dir).await?;
    client.upload(&remote_path, zip_buf).await?;

    Ok(remote_path)
}

#[tauri::command]
pub async fn webdav_list_backups(
    url: String,
    username: String,
    password: String,
    remote_dir: String,
) -> Result<Vec<RemoteFile>, AppError> {
    let client = WebDavClient::new(&url, &username, &password)?;
    let files = client.list_files(&remote_dir).await?;
    Ok(files
        .into_iter()
        .filter(|f| !f.is_directory && f.name.ends_with(".zip"))
        .collect())
}

#[tauri::command]
pub async fn webdav_restore(
    db: State<'_, Database>,
    url: String,
    username: String,
    password: String,
    remote_path: String,
) -> Result<serde_json::Value, AppError> {
    let client = WebDavClient::new(&url, &username, &password)?;
    let zip_data = client.download(&remote_path).await?;

    let (rules_str, bookshelf_str, progress_str, history_str) =
        tokio::task::spawn_blocking(move || -> Result<(String, String, String, String), AppError> {
            let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_data))
                .map_err(|e| AppError::Io(format!("Invalid backup file: {}", e)))?;

            let read_entry = |archive: &mut zip::ZipArchive<std::io::Cursor<Vec<u8>>>, name: &str| -> Result<String, AppError> {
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
