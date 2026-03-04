use serde::Serialize;
use tauri::State;
use tracing::{info, warn};

use crate::engine::dns::DohFallbackResolver;
use crate::error::AppError;
use crate::models::rule::{Rule, RuleSummary};
use crate::storage::db::Database;
use crate::storage::queries;

#[derive(Debug, Serialize)]
pub struct ImportResultPayload {
    pub success_count: usize,
    pub skipped_count: usize,
    pub warnings: Vec<String>,
}

#[tauri::command]
pub async fn list_rules(
    db: State<'_, Database>,
    content_type: Option<String>,
) -> Result<Vec<RuleSummary>, AppError> {
    let rows = queries::list_rules(db.pool(), content_type.as_deref()).await?;
    let summaries = rows
        .into_iter()
        .map(
            |(id, name, base_url, ct, group, origin, enabled)| RuleSummary {
                id,
                name,
                base_url,
                content_type: ct,
                group,
                origin_format: origin,
                enabled,
            },
        )
        .collect();
    Ok(summaries)
}

#[tauri::command]
pub async fn get_rule(db: State<'_, Database>, id: String) -> Result<Rule, AppError> {
    let json_str = queries::get_rule(db.pool(), &id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Rule '{}' not found", id)))?;
    let rule: Rule = serde_json::from_str(&json_str)?;
    Ok(rule)
}

#[tauri::command]
pub async fn create_rule(db: State<'_, Database>, rule_json: String) -> Result<Rule, AppError> {
    let mut rule: Rule = serde_json::from_str(&rule_json)?;
    if rule.id.is_empty() {
        rule.id = uuid::Uuid::new_v4().to_string();
    }
    let json = serde_json::to_string(&rule)?;
    queries::insert_rule(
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
    Ok(rule)
}

#[tauri::command]
pub async fn update_rule(
    db: State<'_, Database>,
    id: String,
    rule_json: String,
) -> Result<Rule, AppError> {
    let mut rule: Rule = serde_json::from_str(&rule_json)?;
    rule.id = id;
    let json = serde_json::to_string(&rule)?;
    queries::insert_rule(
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
    Ok(rule)
}

#[tauri::command]
pub async fn delete_rules(db: State<'_, Database>, ids: Vec<String>) -> Result<(), AppError> {
    queries::delete_rules(db.pool(), &ids).await?;
    Ok(())
}

#[tauri::command]
pub async fn import_rules(
    db: State<'_, Database>,
    json_str: String,
) -> Result<ImportResultPayload, AppError> {
    let value: serde_json::Value = serde_json::from_str(&json_str)?;
    let result = crate::rule_compat::import_rules(&value)?;

    for rule in &result.rules {
        let json = serde_json::to_string(rule)?;
        queries::insert_rule(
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
    }

    Ok(ImportResultPayload {
        success_count: result.success_count,
        skipped_count: result.skipped_count,
        warnings: result.warnings,
    })
}

#[tauri::command]
pub async fn export_rules(db: State<'_, Database>, ids: Vec<String>) -> Result<String, AppError> {
    let mut rules = Vec::new();
    for id in &ids {
        if let Some(json_str) = queries::get_rule(db.pool(), id).await? {
            let rule: serde_json::Value = serde_json::from_str(&json_str)?;
            rules.push(rule);
        }
    }
    Ok(serde_json::to_string_pretty(&rules)?)
}

#[tauri::command]
pub async fn import_rules_from_file(
    db: State<'_, Database>,
    file_path: String,
) -> Result<ImportResultPayload, AppError> {
    let json_str = tokio::fs::read_to_string(&file_path)
        .await
        .map_err(|e| AppError::Io(format!("读取文件失败: {}", e)))?;
    let value: serde_json::Value = serde_json::from_str(&json_str)?;
    let result = crate::rule_compat::import_rules(&value)?;

    for rule in &result.rules {
        let json = serde_json::to_string(rule)?;
        queries::insert_rule(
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
    }

    Ok(ImportResultPayload {
        success_count: result.success_count,
        skipped_count: result.skipped_count,
        warnings: result.warnings,
    })
}

#[tauri::command]
pub async fn import_rules_from_url(
    db: State<'_, Database>,
    url: String,
    format_hint: Option<String>,
    password: Option<String>,
) -> Result<ImportResultPayload, AppError> {
    use crate::rule_compat::lanzou;

    // ── Lanzou Cloud shortcut ──────────────────────────────────────
    if lanzou::is_lanzou_url(&url) {
        info!(url = %url, "Detected Lanzou cloud URL");
        let files = lanzou::download_json_files(&url, password.as_deref()).await?;

        let mut total_success = 0usize;
        let mut total_skipped = 0usize;
        let mut total_warnings: Vec<String> = Vec::new();

        for (name, content) in &files {
            let json_text = content.trim_start_matches('\u{feff}').trim();
            let value: serde_json::Value = match serde_json::from_str(json_text) {
                Ok(v) => v,
                Err(e) => {
                    total_warnings.push(format!("文件 {} JSON 解析失败: {}", name, e));
                    total_skipped += 1;
                    continue;
                }
            };
            let result =
                match crate::rule_compat::import_rules_with_hint(&value, format_hint.as_deref()) {
                    Ok(r) => r,
                    Err(e) => {
                        total_warnings.push(format!("文件 {} 规则解析失败: {}", name, e));
                        total_skipped += 1;
                        continue;
                    }
                };

            for rule in &result.rules {
                let json = serde_json::to_string(rule)?;
                queries::insert_rule(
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
            }
            total_success += result.success_count;
            total_skipped += result.skipped_count;
            total_warnings.extend(result.warnings);
        }

        return Ok(ImportResultPayload {
            success_count: total_success,
            skipped_count: total_skipped,
            warnings: total_warnings,
        });
    }

    // ── Normal JSON URL ────────────────────────────────────────────
    let resolver = DohFallbackResolver::new()
        .map_err(|e| AppError::Network(format!("DNS 解析器创建失败: {}", e)))?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(10))
        .danger_accept_invalid_certs(true)
        .dns_resolver(resolver)
        .build()
        .map_err(|e| AppError::Network(e.to_string()))?;

    let resp = client
        .get(&url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .send()
        .await
        .map_err(|e| AppError::Network(format!("请求失败: {}", e)))?;
    if !resp.status().is_success() {
        return Err(AppError::Network(format!(
            "HTTP {} - {}",
            resp.status().as_u16(),
            resp.status().canonical_reason().unwrap_or("Unknown")
        )));
    }
    let raw_text = resp
        .text()
        .await
        .map_err(|e| AppError::Network(format!("读取响应失败: {}", e)))?;
    let json_str = raw_text.trim_start_matches('\u{feff}').trim();

    if json_str.is_empty() {
        return Err(AppError::Parse("URL 返回了空内容".into()));
    }

    let first_char = json_str.chars().next().unwrap_or(' ');
    if first_char != '{' && first_char != '[' {
        let is_html = json_str.starts_with("<!")
            || json_str.starts_with("<html")
            || json_str.starts_with("<HTML");

        if is_html {
            // Try to extract TVBox config URLs from HTML hub/navigation pages
            // (e.g. 饭太硬's /tv page embeds URLs in data-clipboard-text attributes)
            let embedded_urls = extract_tvbox_urls_from_html(json_str, &url);
            if !embedded_urls.is_empty() {
                info!(
                    count = embedded_urls.len(),
                    "HTML page contains embedded TVBox config URLs, importing each"
                );
                return import_from_multiple_urls(
                    &db,
                    &client,
                    &embedded_urls,
                    format_hint.as_deref(),
                )
                .await;
            }

            return Err(AppError::Parse(
                "URL 返回的是 HTML 页面，而非 JSON 规则文件。\n\
                 请确保 URL 指向规则 JSON 文件的直接下载地址，\n\
                 而非网盘分享页面（如蓝奏云、百度网盘等）。\n\
                 提示：先在浏览器中下载 JSON 文件，再使用「从文件导入」。"
                    .into(),
            ));
        }
        return Err(AppError::Parse(format!(
            "URL 返回的不是有效的 JSON 格式（响应以 '{}' 开头）。\n\
             请确保 URL 直接指向 JSON 规则文件。",
            &json_str[..json_str.len().min(50)]
        )));
    }

    let value: serde_json::Value = serde_json::from_str(json_str).map_err(|e| {
        AppError::Parse(format!(
            "JSON 解析失败: {}。请确认 URL 返回的是有效的 JSON 内容。",
            e
        ))
    })?;
    let result = crate::rule_compat::import_rules_with_hint(&value, format_hint.as_deref())?;

    for rule in &result.rules {
        let json = serde_json::to_string(rule)?;
        queries::insert_rule(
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
    }

    Ok(ImportResultPayload {
        success_count: result.success_count,
        skipped_count: result.skipped_count,
        warnings: result.warnings,
    })
}

/// Extract TVBox configuration URLs embedded in an HTML hub page.
/// Looks for `data-clipboard-text` attributes commonly used by TVBox navigation sites.
fn extract_tvbox_urls_from_html(html: &str, source_url: &str) -> Vec<String> {
    let doc = scraper::Html::parse_document(html);
    let selector = scraper::Selector::parse("[data-clipboard-text]").unwrap();
    let source_normalized = source_url.trim_end_matches('/');

    doc.select(&selector)
        .filter_map(|el| el.value().attr("data-clipboard-text"))
        .map(|u| u.trim().to_string())
        .filter(|u| {
            let normalized = u.trim_end_matches('/');
            !u.is_empty()
                && (u.starts_with("http://") || u.starts_with("https://"))
                && normalized != source_normalized
        })
        .collect()
}

/// Fetch and import rules from multiple URLs, aggregating results.
async fn import_from_multiple_urls(
    db: &Database,
    client: &reqwest::Client,
    urls: &[String],
    format_hint: Option<&str>,
) -> Result<ImportResultPayload, AppError> {
    let mut total_success = 0usize;
    let mut total_skipped = 0usize;
    let mut total_warnings: Vec<String> = Vec::new();

    for sub_url in urls {
        info!(url = %sub_url, "Fetching sub-URL from HTML hub page");

        let body = match client
            .get(sub_url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(t) => t,
                Err(e) => {
                    total_warnings.push(format!("{}: 读取响应失败 - {}", sub_url, e));
                    total_skipped += 1;
                    continue;
                }
            },
            Ok(resp) => {
                total_warnings.push(format!("{}: HTTP {}", sub_url, resp.status()));
                total_skipped += 1;
                continue;
            }
            Err(e) => {
                total_warnings.push(format!("{}: 请求失败 - {}", sub_url, e));
                total_skipped += 1;
                continue;
            }
        };

        let text = body.trim_start_matches('\u{feff}').trim();
        if text.is_empty() || (!text.starts_with('{') && !text.starts_with('[')) {
            total_warnings.push(format!("{}: 非 JSON 内容，已跳过", sub_url));
            total_skipped += 1;
            continue;
        }

        let value: serde_json::Value = match serde_json::from_str(text) {
            Ok(v) => v,
            Err(e) => {
                total_warnings.push(format!("{}: JSON 解析失败 - {}", sub_url, e));
                total_skipped += 1;
                continue;
            }
        };

        let result = match crate::rule_compat::import_rules_with_hint(&value, format_hint) {
            Ok(r) => r,
            Err(e) => {
                total_warnings.push(format!("{}: 规则解析失败 - {}", sub_url, e));
                total_skipped += 1;
                continue;
            }
        };

        for rule in &result.rules {
            let json = serde_json::to_string(rule)?;
            queries::insert_rule(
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
        }
        total_success += result.success_count;
        total_skipped += result.skipped_count;
        total_warnings.extend(result.warnings);
    }

    if total_success == 0 && total_skipped > 0 {
        return Err(AppError::Parse(format!(
            "从页面提取了 {} 个配置链接，但均无法导入。\n{}",
            urls.len(),
            total_warnings.join("\n")
        )));
    }

    Ok(ImportResultPayload {
        success_count: total_success,
        skipped_count: total_skipped,
        warnings: total_warnings,
    })
}

#[tauri::command]
pub async fn export_rules_to_file(
    db: State<'_, Database>,
    ids: Vec<String>,
    path: String,
) -> Result<(), AppError> {
    if ids.is_empty() {
        warn!("export_rules_to_file called with empty ids");
        tokio::fs::write(&path, "[]")
            .await
            .map_err(|e| AppError::Io(e.to_string()))?;
        return Ok(());
    }
    let json_str = {
        let mut rules = Vec::new();
        for id in &ids {
            if let Some(rule_json) = queries::get_rule(db.pool(), id).await? {
                let rule: serde_json::Value = serde_json::from_str(&rule_json)?;
                rules.push(rule);
            }
        }
        serde_json::to_string_pretty(&rules)?
    };
    tokio::fs::write(&path, json_str)
        .await
        .map_err(|e| AppError::Io(e.to_string()))?;
    Ok(())
}
