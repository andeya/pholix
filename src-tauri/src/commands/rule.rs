use std::sync::Arc;

use serde::Serialize;
use tauri::{Emitter, State};
use tracing::{info, warn};

use crate::engine::dns::DohFallbackResolver;
use crate::error::AppError;
use crate::models::rule::{Rule, RuleSummary};
use crate::rule_system::fingerprint::compute_impl_hash;
use crate::rule_system::health_check;
use crate::rule_system::jar_spider::JarSpiderRuntime;
use crate::rule_system::spider::SpiderRuntime;
use crate::storage::db::Database;
use crate::storage::queries;

use super::helpers;

#[derive(Debug, Clone, Serialize)]
pub struct SkippedDedupRule {
    pub name: String,
    pub existing_name: String,
}

#[derive(Debug, Serialize)]
pub struct ImportResultPayload {
    pub success_count: usize,
    pub skipped_count: usize,
    pub warnings: Vec<String>,
    pub skipped_dedup: Vec<SkippedDedupRule>,
}

async fn persist_rules_with_dedup(
    db: &Database,
    rules: &[Rule],
) -> Result<(usize, Vec<SkippedDedupRule>), AppError> {
    let mut saved = 0;
    let mut skipped = Vec::new();
    for rule in rules {
        let hash = compute_impl_hash(rule);
        let existing = queries::query_rules_by_impl_hash(db.pool(), &hash).await?;
        let dup = existing.iter().find(|(id, _)| id != &rule.id);
        if let Some((_, existing_name)) = dup {
            skipped.push(SkippedDedupRule {
                name: rule.source.name.clone(),
                existing_name: existing_name.clone(),
            });
            continue;
        }
        helpers::persist_rule(db, rule).await?;
        saved += 1;
    }
    Ok((saved, skipped))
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
            |(id, name, base_url, ct, group, origin, enabled, has_search, health_status, health_checked_at)| RuleSummary {
                id,
                name,
                base_url,
                content_type: ct,
                group,
                origin_format: origin,
                enabled,
                has_search,
                health_status,
                health_checked_at: if health_checked_at.is_empty() { None } else { Some(health_checked_at) },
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
    helpers::persist_rule(&db, &rule).await?;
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
    helpers::persist_rule(&db, &rule).await?;
    Ok(rule)
}

#[tauri::command]
pub async fn delete_rules(db: State<'_, Database>, ids: Vec<String>) -> Result<(), AppError> {
    queries::delete_rules(db.pool(), &ids).await?;
    Ok(())
}

#[tauri::command]
pub async fn toggle_rule_enabled(
    db: State<'_, Database>,
    id: String,
    enabled: bool,
) -> Result<(), AppError> {
    queries::toggle_rule_enabled(db.pool(), &id, enabled).await
}

#[tauri::command]
pub async fn import_rules(
    db: State<'_, Database>,
    json_str: String,
) -> Result<ImportResultPayload, AppError> {
    let value: serde_json::Value = serde_json::from_str(&json_str)?;
    let result = crate::rule_compat::import_rules(&value)?;

    let (saved, skipped_dedup) = persist_rules_with_dedup(&db, &result.rules).await?;

    Ok(ImportResultPayload {
        success_count: saved,
        skipped_count: result.skipped_count + skipped_dedup.len(),
        warnings: result.warnings,
        skipped_dedup,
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

    let (saved, skipped_dedup) = persist_rules_with_dedup(&db, &result.rules).await?;

    Ok(ImportResultPayload {
        success_count: saved,
        skipped_count: result.skipped_count + skipped_dedup.len(),
        warnings: result.warnings,
        skipped_dedup,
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
        let mut total_dedup: Vec<SkippedDedupRule> = Vec::new();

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

            let (saved, dedup) = persist_rules_with_dedup(&db, &result.rules).await?;
            total_success += saved;
            total_skipped += result.skipped_count + dedup.len();
            total_warnings.extend(result.warnings);
            total_dedup.extend(dedup);
        }

        return Ok(ImportResultPayload {
            success_count: total_success,
            skipped_count: total_skipped,
            warnings: total_warnings,
            skipped_dedup: total_dedup,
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
    let raw_bytes = resp
        .bytes()
        .await
        .map_err(|e| AppError::Network(format!("读取响应失败: {}", e)))?;

    let decoded_text = extract_json_text_from_response(&raw_bytes)?;
    let cleaned = decoded_text.trim_start_matches('\u{feff}').trim();
    let json_str = strip_leading_comments(cleaned);

    if json_str.is_empty() {
        return Err(AppError::Parse("URL 返回了空内容".into()));
    }

    let first_char = json_str.chars().next().unwrap_or(' ');
    if first_char != '{' && first_char != '[' {
        let is_html = cleaned.starts_with("<!")
            || cleaned.starts_with("<html")
            || cleaned.starts_with("<HTML");

        if is_html {
            let embedded_urls = extract_tvbox_urls_from_html(cleaned, &url);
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

    let value: serde_json::Value = serde_json::from_str(json_str)
        .or_else(|_| {
            let stripped = strip_tvbox_comments(json_str);
            serde_json::from_str(&stripped)
        })
        .map_err(|e| {
            AppError::Parse(format!(
                "JSON 解析失败: {}。请确认 URL 返回的是有效的 JSON 内容。",
                e
            ))
        })?;
    let result = crate::rule_compat::import_rules_with_hint(&value, format_hint.as_deref())?;

    let (saved, skipped_dedup) = persist_rules_with_dedup(&db, &result.rules).await?;

    Ok(ImportResultPayload {
        success_count: saved,
        skipped_count: result.skipped_count + skipped_dedup.len(),
        warnings: result.warnings,
        skipped_dedup,
    })
}

/// Extract JSON text from a raw HTTP response.
///
/// TVBox configs are sometimes wrapped inside JPEG images: the file starts with
/// a valid JPEG header, followed by a `**` marker, then base64-encoded JSON.
/// This function detects that pattern and decodes it; otherwise it falls back
/// to plain UTF-8 text conversion.
pub(crate) fn extract_json_text_from_response(bytes: &[u8]) -> Result<String, AppError> {
    use base64::Engine;

    if let Some(pos) = bytes.windows(2).position(|w| w == b"**") {
        let after_marker = &bytes[pos + 2..];
        let b64_str = std::str::from_utf8(after_marker)
            .map_err(|_| AppError::Parse("图片包裹格式中 base64 部分包含非法字符".into()))?
            .trim();
        if !b64_str.is_empty() {
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(b64_str)
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(b64_str))
                .map_err(|e| AppError::Parse(format!("图片包裹格式 base64 解码失败: {}", e)))?;
            let text = String::from_utf8(decoded)
                .map_err(|e| AppError::Parse(format!("图片包裹格式解码后不是有效 UTF-8: {}", e)))?;
            info!(
                "Detected image-wrapped TVBox config, decoded {} bytes",
                text.len()
            );
            return Ok(text);
        }
    }

    String::from_utf8(bytes.to_vec()).or_else(|_| Ok(String::from_utf8_lossy(bytes).into_owned()))
}

/// Strip single-line `//` comment lines from TVBox-style JSON text.
/// TVBox configs use `//` to "comment out" entries both at the start and in the
/// middle of otherwise valid JSON.  This removes all lines whose trimmed content
/// starts with `//`, as well as blank lines, producing valid JSON.
pub(crate) fn strip_tvbox_comments(text: &str) -> String {
    text.lines()
        .filter(|line| {
            let t = line.trim();
            !t.starts_with("//")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Strip single-line `//` comments from the beginning of text.
/// TVBox config files commonly start with `//` comment lines.
pub(crate) fn strip_leading_comments(text: &str) -> &str {
    let mut start = 0;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            start += line.len();
            if text[start..].starts_with("\r\n") {
                start += 2;
            } else if text[start..].starts_with('\n') || text[start..].starts_with('\r') {
                start += 1;
            }
        } else {
            break;
        }
    }
    text[start..].trim()
}

/// Extract TVBox configuration URLs embedded in an HTML hub page.
///
/// Strategies (in order):
/// 1. `data-clipboard-text` attributes — common in TVBox navigation sites.
/// 2. URL-like text content inside `<p>`, `<span>`, `<div>`, `<li>`, `<code>`,
///    `<input value>`, and `<a href>` — covers sites like 肥猫.com that display
///    config URLs as plain text.
/// 3. Regex sweep over the raw HTML to catch anything missed by DOM traversal.
///
/// Non-config links (social media, app stores, utility sites, etc.) are filtered out.
fn extract_tvbox_urls_from_html(html: &str, source_url: &str) -> Vec<String> {
    use std::collections::HashSet;

    let doc = scraper::Html::parse_document(html);
    let source_normalized = source_url.trim_end_matches('/');
    let mut seen = HashSet::new();
    let mut urls: Vec<String> = Vec::new();

    let mut push = |u: String| {
        let key = u.trim_end_matches('/').to_string();
        if !u.is_empty()
            && (u.starts_with("http://") || u.starts_with("https://"))
            && key != source_normalized
            && !is_non_config_url(&u)
            && seen.insert(key)
        {
            urls.push(u);
        }
    };

    // Strategy 1: data-clipboard-text attributes
    if let Ok(sel) = scraper::Selector::parse("[data-clipboard-text]") {
        for el in doc.select(&sel) {
            if let Some(val) = el.value().attr("data-clipboard-text") {
                push(val.trim().to_string());
            }
        }
    }

    // Strategy 2: text content and common attributes from block elements
    let text_selectors = ["p", "span", "div", "li", "code", "td", "pre", "dd"];
    for tag in &text_selectors {
        if let Ok(sel) = scraper::Selector::parse(tag) {
            for el in doc.select(&sel) {
                let text = el.text().collect::<String>();
                let text = text.trim();
                if looks_like_config_url(text) {
                    push(text.to_string());
                }
            }
        }
    }

    // input[value] attributes
    if let Ok(sel) = scraper::Selector::parse("input[value]") {
        for el in doc.select(&sel) {
            if let Some(val) = el.value().attr("value") {
                let val = val.trim();
                if looks_like_config_url(val) {
                    push(val.to_string());
                }
            }
        }
    }

    // <a href> pointing at JSON or known config paths
    if let Ok(sel) = scraper::Selector::parse("a[href]") {
        for el in doc.select(&sel) {
            if let Some(href) = el.value().attr("href") {
                let href = href.trim();
                if looks_like_config_url(href) {
                    push(href.to_string());
                }
            }
        }
    }

    // Strategy 3: regex sweep over raw HTML for any remaining URLs
    let url_re =
        regex::Regex::new(r#"https?://[A-Za-z0-9\-._~:/?#\[\]@!$&'()*+,;=%\p{Han}]+"#).unwrap();
    for m in url_re.find_iter(html) {
        let candidate = m
            .as_str()
            .trim_end_matches(|c: char| "\"'<>)],;".contains(c));
        if looks_like_config_url(candidate) {
            push(candidate.to_string());
        }
    }

    urls
}

/// Heuristic: a URL that is likely a TVBox / rule configuration endpoint.
fn looks_like_config_url(text: &str) -> bool {
    if !text.starts_with("http://") && !text.starts_with("https://") {
        return false;
    }
    // Must be a single URL (no whitespace)
    if text.contains(char::is_whitespace) {
        return false;
    }
    let lower = text.to_lowercase();
    // Obvious JSON / config file extensions
    if lower.ends_with(".json") || lower.ends_with(".txt") || lower.ends_with(".conf") {
        return true;
    }
    // GitHub raw content
    if lower.contains("raw.githubusercontent.com") || lower.contains("gist.githubusercontent.com") {
        return true;
    }
    // Proxy / mirror endpoints wrapping raw content
    if lower.contains("ghproxy") || lower.contains("gh.api.") || lower.contains("cdn.jsdelivr.net")
    {
        return true;
    }
    // Paths commonly used by TVBox configs
    if lower.ends_with("/tv")
        || lower.ends_with("/api")
        || lower.ends_with("/tvbox")
        || lower.ends_with("/index")
        || lower.contains("/tvbox/")
        || lower.contains("/tv/")
    {
        return true;
    }
    // Known TVBox/IPTV hub domains (Chinese IDN sites)
    if lower.contains("xn--") && !is_non_config_url(text) {
        return true;
    }
    // Short path or root of a non-blacklisted domain — likely a config endpoint
    if let Some(path_start) = lower.find("://").map(|p| p + 3) {
        if let Some(slash) = lower[path_start..].find('/') {
            let path = &lower[path_start + slash..];
            let path = path.trim_end_matches('/');
            // Very short path (e.g. "/tv", "/api") or root
            if path.is_empty() || (path.len() <= 8 && !path.contains('.')) {
                return true;
            }
        } else {
            // No path at all — root URL (like http://肥猫.com)
            return true;
        }
    }
    false
}

/// Blacklist of URL patterns that are definitely NOT TVBox config endpoints.
fn is_non_config_url(url: &str) -> bool {
    let lower = url.to_lowercase();
    let blacklist = [
        "github.com/",
        "qq.com",
        "weixin.qq.com",
        "mp.weixin.qq.com",
        "wechat.com",
        "t.me/",
        "telegram.org",
        "twitter.com",
        "x.com/",
        "youtube.com",
        "bilibili.com",
        "weibo.com",
        "douyin.com",
        "tiktok.com",
        "apple.com",
        "google.com",
        "play.google.com",
        "apps.apple.com",
        "runoob.com",
        "adzhp.net",
        "shubao.site",
        "jq.qq.com",
    ];
    for pat in &blacklist {
        if lower.contains(pat) {
            // Exception: raw GitHub content IS a config URL
            if pat == &"github.com/"
                && (lower.contains("raw.githubusercontent.com")
                    || lower.contains("gist.githubusercontent.com")
                    || lower.contains("github.com") && lower.contains("/raw/"))
            {
                return false;
            }
            return true;
        }
    }
    false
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
    let mut total_dedup: Vec<SkippedDedupRule> = Vec::new();

    for sub_url in urls {
        info!(url = %sub_url, "Fetching sub-URL from HTML hub page");

        let body = match client
            .get(sub_url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(b) => match extract_json_text_from_response(&b) {
                    Ok(t) => t,
                    Err(e) => {
                        total_warnings.push(format!("{}: {}", sub_url, e));
                        total_skipped += 1;
                        continue;
                    }
                },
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

        let cleaned = body.trim_start_matches('\u{feff}').trim();
        let text = strip_leading_comments(cleaned);
        if text.is_empty() || (!text.starts_with('{') && !text.starts_with('[')) {
            total_warnings.push(format!("{}: 非 JSON 内容，已跳过", sub_url));
            total_skipped += 1;
            continue;
        }

        let value: serde_json::Value = match serde_json::from_str(text).or_else(|_| {
            let stripped = strip_tvbox_comments(text);
            serde_json::from_str(&stripped)
        }) {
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

        let (saved, dedup) = persist_rules_with_dedup(db, &result.rules).await?;
        total_success += saved;
        total_skipped += result.skipped_count + dedup.len();
        total_warnings.extend(result.warnings);
        total_dedup.extend(dedup);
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
        skipped_dedup: total_dedup,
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

#[derive(Debug, Clone, Serialize)]
pub struct DuplicateGroup {
    pub impl_hash: String,
    pub rules: Vec<RuleSummary>,
}

#[tauri::command]
pub async fn find_duplicate_rules(
    db: State<'_, Database>,
) -> Result<Vec<DuplicateGroup>, AppError> {
    backfill_impl_hashes(db.pool()).await?;

    let all_rows = queries::list_rules(db.pool(), None).await?;
    let all_rules: Vec<RuleSummary> = all_rows
        .into_iter()
        .map(
            |(id, name, base_url, ct, group, origin, enabled, has_search, hs, hca)| RuleSummary {
                id,
                name,
                base_url,
                content_type: ct,
                group,
                origin_format: origin,
                enabled,
                has_search,
                health_status: hs,
                health_checked_at: if hca.is_empty() { None } else { Some(hca) },
            },
        )
        .collect();

    let mut hash_to_ids: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut groups_map: std::collections::HashMap<String, Vec<RuleSummary>> =
        std::collections::HashMap::new();

    for summary in &all_rules {
        let rule_json_opt = queries::get_rule(db.pool(), &summary.id).await?;
        let hash = if let Some(ref rj) = rule_json_opt {
            if let Ok(rule) = serde_json::from_str::<Rule>(rj) {
                compute_impl_hash(&rule)
            } else {
                continue;
            }
        } else {
            continue;
        };
        *hash_to_ids.entry(hash.clone()).or_insert(0) += 1;
        groups_map
            .entry(hash)
            .or_default()
            .push(summary.clone());
    }

    let groups: Vec<DuplicateGroup> = groups_map
        .into_iter()
        .filter(|(_, rules)| rules.len() >= 2)
        .map(|(hash, rules)| DuplicateGroup {
            impl_hash: hash,
            rules,
        })
        .collect();

    Ok(groups)
}

#[tauri::command]
pub async fn resolve_duplicates(
    db: State<'_, Database>,
    keep_id: String,
    delete_ids: Vec<String>,
) -> Result<usize, AppError> {
    let safe_ids: Vec<String> = delete_ids
        .into_iter()
        .filter(|id| id != &keep_id)
        .collect();
    let deleted = queries::delete_rules(db.pool(), &safe_ids).await?;
    Ok(deleted as usize)
}

async fn backfill_impl_hashes(pool: &sqlx::SqlitePool) -> Result<(), AppError> {
    let rows = queries::list_rules_without_hash(pool).await?;
    for (id, rule_json) in rows {
        if let Ok(rule) = serde_json::from_str::<Rule>(&rule_json) {
            let hash = compute_impl_hash(&rule);
            queries::update_impl_hash(pool, &id, &hash).await?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthCheckEvent {
    pub rule_id: String,
    pub status: String,
}

#[tauri::command]
pub async fn check_rules_health(
    app: tauri::AppHandle,
    db: State<'_, Database>,
    spider: State<'_, Arc<SpiderRuntime>>,
    jar_spider: State<'_, Arc<JarSpiderRuntime>>,
    rule_ids: Vec<String>,
) -> Result<usize, AppError> {
    let ids_to_check = if rule_ids.is_empty() {
        let rows = queries::list_rules(db.pool(), None).await?;
        rows.into_iter()
            .filter(|(_, _, _, _, _, _, enabled, _, _, _)| *enabled)
            .map(|(id, ..)| id)
            .collect::<Vec<_>>()
    } else {
        rule_ids
    };

    let total = ids_to_check.len();
    let spider_arc = spider.inner().clone();
    let jar_arc = jar_spider.inner().clone();
    let pool = db.pool().clone();

    let semaphore = Arc::new(tokio::sync::Semaphore::new(5));
    let mut handles = Vec::new();

    for id in ids_to_check {
        let sem = semaphore.clone();
        let spider_ref = spider_arc.clone();
        let jar_ref = jar_arc.clone();
        let pool_ref = pool.clone();
        let app_ref = app.clone();

        let handle = tokio::spawn(async move {
            let _permit = sem.acquire().await.ok()?;

            let rule_json = queries::get_rule(&pool_ref, &id).await.ok()??;
            let rule: Rule = serde_json::from_str(&rule_json).ok()?;

            let result = health_check::check_rule_health(
                &rule,
                Some(&spider_ref),
                Some(&jar_ref),
            )
            .await;

            let now = chrono::Utc::now().to_rfc3339();
            let _ = queries::update_health_status(&pool_ref, &id, &result.status, &now).await;

            let _ = app_ref.emit("health-check-result", HealthCheckEvent {
                rule_id: id,
                status: result.status,
            });

            Some(())
        });
        handles.push(handle);
    }

    for h in handles {
        let _ = h.await;
    }

    Ok(total)
}
