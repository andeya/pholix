use serde::Serialize;
use tauri::State;
use tracing::{info, warn};

use crate::error::AppError;
use crate::storage::db::Database;
use crate::storage::queries;

use super::helpers;

#[derive(Debug, Serialize)]
pub struct Subscription {
    pub id: String,
    pub url: String,
    pub name: Option<String>,
    pub format: Option<String>,
    pub last_updated: Option<String>,
    pub update_status: String,
    pub rule_count: i64,
    pub created_at: String,
}

#[tauri::command]
pub async fn list_subscriptions(db: State<'_, Database>) -> Result<Vec<Subscription>, AppError> {
    let rows = queries::list_subscriptions(db.pool()).await?;
    Ok(rows
        .into_iter()
        .map(|(id, url, name, format, last_updated, update_status, rule_count, created_at)| Subscription {
            id, url, name, format, last_updated, update_status, rule_count, created_at,
        })
        .collect())
}

#[tauri::command]
pub async fn add_subscription(
    db: State<'_, Database>,
    url: String,
    name: Option<String>,
    format: Option<String>,
) -> Result<Subscription, AppError> {
    let id = uuid::Uuid::new_v4().to_string();
    queries::insert_subscription(db.pool(), &id, &url, name.as_deref(), format.as_deref()).await?;

    let rule_count = match do_refresh(&db, &id, &url, format.as_deref()).await {
        Ok(count) => count,
        Err(e) => {
            warn!(error = %e, url = %url, "Initial subscription fetch failed");
            queries::update_subscription_status(db.pool(), &id, "error", 0).await?;
            0
        }
    };

    Ok(Subscription {
        id,
        url,
        name,
        format,
        last_updated: Some(chrono::Utc::now().to_rfc3339()),
        update_status: "ok".to_string(),
        rule_count,
        created_at: chrono::Utc::now().to_rfc3339(),
    })
}

#[tauri::command]
pub async fn remove_subscription(
    db: State<'_, Database>,
    id: String,
) -> Result<(), AppError> {
    queries::delete_subscription(db.pool(), &id).await
}

#[tauri::command]
pub async fn refresh_subscription(
    db: State<'_, Database>,
    id: String,
    url: String,
    format: Option<String>,
) -> Result<i64, AppError> {
    do_refresh(&db, &id, &url, format.as_deref()).await
}

#[tauri::command]
pub async fn refresh_all_subscriptions(
    db: State<'_, Database>,
) -> Result<serde_json::Value, AppError> {
    let subs = queries::list_subscriptions(db.pool()).await?;
    let mut refreshed = 0;
    let mut failed = 0;
    for (id, url, _, format, _, _, _, _) in &subs {
        match do_refresh(&db, id, url, format.as_deref()).await {
            Ok(_) => refreshed += 1,
            Err(e) => {
                warn!(error = %e, url = %url, "Subscription refresh failed");
                failed += 1;
            }
        }
    }
    Ok(serde_json::json!({ "refreshed": refreshed, "failed": failed }))
}

async fn do_refresh(db: &Database, sub_id: &str, url: &str, format_hint: Option<&str>) -> Result<i64, AppError> {
    use crate::engine::dns::DohFallbackResolver;

    let resolver = DohFallbackResolver::new()
        .map_err(|e| AppError::Network(format!("DNS resolver creation failed: {}", e)))?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::limited(10))
        .danger_accept_invalid_certs(true)
        .dns_resolver(resolver)
        .build()
        .map_err(|e| AppError::Network(e.to_string()))?;

    let resp = client
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36")
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        queries::update_subscription_status(db.pool(), sub_id, "error", 0).await?;
        return Err(AppError::Network(format!("HTTP {}", status)));
    }

    let raw_bytes = resp.bytes().await?;
    let decoded_text = super::rule::extract_json_text_from_response(&raw_bytes)?;
    let cleaned = decoded_text.trim_start_matches('\u{feff}').trim();

    let json_str = super::rule::strip_leading_comments(cleaned);

    let value: serde_json::Value = serde_json::from_str(json_str).or_else(|_| {
        let stripped = super::rule::strip_tvbox_comments(json_str);
        serde_json::from_str(&stripped)
    }).map_err(|e| AppError::Parse(format!("JSON parse failed: {}", e)))?;

    let result = crate::rule_compat::import_rules_with_hint(&value, format_hint)?;

    for rule in &result.rules {
        helpers::persist_rule(db, rule).await?;
    }

    let count = result.success_count as i64;
    queries::update_subscription_status(db.pool(), sub_id, "ok", count).await?;
    info!(sub_id, url, count, "Subscription refreshed");

    Ok(count)
}

/// Auto-refresh stale subscriptions (called on startup).
pub async fn auto_refresh_stale(db: &Database) {
    let stale = match queries::get_stale_subscriptions(db.pool(), 24).await {
        Ok(s) => s,
        Err(e) => {
            warn!(error = %e, "Failed to check stale subscriptions");
            return;
        }
    };

    if stale.is_empty() {
        return;
    }

    info!(count = stale.len(), "Auto-refreshing stale subscriptions");
    for (id, url, format) in &stale {
        if let Err(e) = do_refresh(db, id, url, format.as_deref()).await {
            warn!(error = %e, url = %url, "Auto-refresh failed for subscription");
        }
    }
}
