use tauri::State;

use crate::error::AppError;
use crate::storage::db::Database;

#[tauri::command]
pub async fn create_local_backup(
    db: State<'_, Database>,
    output_path: String,
) -> Result<String, AppError> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    let _db_path = format!("sqlite:{}", output_path);

    // Export rules
    let rules = crate::storage::queries::list_rules(db.pool(), None).await?;
    let mut rule_jsons = Vec::new();
    for (id, ..) in &rules {
        if let Ok(Some(json)) = crate::storage::queries::get_rule(db.pool(), id).await {
            rule_jsons.push(json);
        }
    }
    let rules_export = format!("[{}]", rule_jsons.join(","));

    // Create zip
    let file = std::fs::File::create(&output_path)
        .map_err(|e| AppError::Io(e.to_string()))?;
    let mut zip = zip::ZipWriter::new(file);
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    zip.start_file("rules.json", options)
        .map_err(|e| AppError::Io(e.to_string()))?;
    zip.write_all(rules_export.as_bytes())
        .map_err(|e| AppError::Io(e.to_string()))?;

    zip.start_file("manifest.json", options)
        .map_err(|e| AppError::Io(e.to_string()))?;
    let manifest = serde_json::json!({
        "version": "1.0",
        "app": "pholix",
        "created_at": chrono::Utc::now().to_rfc3339(),
        "rule_count": rules.len(),
    });
    zip.write_all(manifest.to_string().as_bytes())
        .map_err(|e| AppError::Io(e.to_string()))?;

    zip.finish().map_err(|e| AppError::Io(e.to_string()))?;

    Ok(output_path)
}

#[tauri::command]
pub async fn restore_local_backup(
    db: State<'_, Database>,
    backup_path: String,
) -> Result<serde_json::Value, AppError> {
    // Read zip content in blocking context to avoid Send issues
    let rules_json_str = tokio::task::spawn_blocking(move || -> Result<String, AppError> {
        use std::io::Read;
        let file = std::fs::File::open(&backup_path)
            .map_err(|e| AppError::Io(e.to_string()))?;
        let mut archive = zip::ZipArchive::new(file)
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
