use std::io::{Read, Write};

use tauri::State;
use zip::write::SimpleFileOptions;

use crate::error::AppError;
use crate::storage::db::Database;
use crate::webdav::{RemoteFile, WebDavClient};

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
    // Build zip in memory
    let zip_data = {
        let rules = crate::storage::queries::list_rules(db.pool(), None).await?;
        let mut rule_values: Vec<serde_json::Value> = Vec::new();
        for (id, ..) in &rules {
            if let Ok(Some(json)) = crate::storage::queries::get_rule(db.pool(), id).await {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&json) {
                    rule_values.push(val);
                }
            }
        }
        let rules_export = serde_json::to_string(&rule_values)
            .map_err(|e| AppError::Internal(e.to_string()))?;

        let manifest = serde_json::json!({
            "version": "1.0",
            "app": "pholix",
            "created_at": chrono::Utc::now().to_rfc3339(),
            "rule_count": rules.len(),
        });

        let mut zip_buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut zip_buf));
            let options = SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);

            zip.start_file("rules.json", options)
                .map_err(|e| AppError::Io(e.to_string()))?;
            zip.write_all(rules_export.as_bytes())
                .map_err(|e| AppError::Io(e.to_string()))?;

            zip.start_file("manifest.json", options)
                .map_err(|e| AppError::Io(e.to_string()))?;
            zip.write_all(manifest.to_string().as_bytes())
                .map_err(|e| AppError::Io(e.to_string()))?;

            zip.finish().map_err(|e| AppError::Io(e.to_string()))?;
        }
        zip_buf
    };

    let filename = format!("pholix-backup-{}.zip", chrono::Utc::now().format("%Y%m%d-%H%M%S"));
    let remote_path = format!("{}/{}", remote_dir.trim_end_matches('/'), filename);

    let client = WebDavClient::new(&url, &username, &password)?;
    client.ensure_directory(&remote_dir).await?;
    client.upload(&remote_path, zip_data).await?;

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
    // Filter to only .zip files (backups)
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

    let rules_json_str = tokio::task::spawn_blocking(move || -> Result<String, AppError> {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_data))
            .map_err(|e| AppError::Io(format!("Invalid backup file: {}", e)))?;

        let mut contents = String::new();
        match archive.by_name("rules.json") {
            Ok(mut rules_file) => {
                rules_file
                    .read_to_string(&mut contents)
                    .map_err(|e| AppError::Io(e.to_string()))?;
            }
            Err(_) => {
                contents = "[]".to_string();
            }
        }
        Ok(contents)
    })
    .await
    .map_err(|e| AppError::Internal(e.to_string()))??;

    let rules: Vec<serde_json::Value> = serde_json::from_str(&rules_json_str)?;
    let mut restored_count = 0;

    for rule_val in &rules {
        if let Ok(rule) = serde_json::from_value::<crate::models::rule::Rule>(rule_val.clone()) {
            let json = serde_json::to_string(&rule)?;
            crate::storage::queries::insert_rule(
                db.pool(),
                &rule.id,
                &rule.source.name,
                &rule.source.base_url,
                &rule.source.content_type,
                rule.source.group.as_deref(),
                rule.source.origin_format.as_deref().unwrap_or("native"),
                &json,
            )
            .await?;
            restored_count += 1;
        }
    }

    Ok(serde_json::json!({
        "restored_rules": restored_count,
    }))
}
