use std::sync::Arc;
use std::time::Duration;

use crate::error::AppError;
use crate::models::rule::Rule;
use crate::rule_system::jar_spider::JarSpiderRuntime;
use crate::rule_system::pipeline::{has_spider_script, is_jar_spider};
use crate::rule_system::spider::SpiderRuntime;

#[derive(Debug, Clone)]
pub struct HealthResult {
    pub rule_id: String,
    pub status: String,
}

pub async fn check_rule_health(
    rule: &Rule,
    spider_runtime: Option<&Arc<SpiderRuntime>>,
    jar_spider_runtime: Option<&Arc<JarSpiderRuntime>>,
) -> HealthResult {
    let id = rule.id.clone();

    if has_spider_script(rule) {
        return check_spider_health(rule, spider_runtime, jar_spider_runtime).await;
    }

    check_cms_health(rule).await.unwrap_or(HealthResult {
        rule_id: id,
        status: "failed".to_string(),
    })
}

async fn check_spider_health(
    rule: &Rule,
    spider_runtime: Option<&Arc<SpiderRuntime>>,
    jar_spider_runtime: Option<&Arc<JarSpiderRuntime>>,
) -> HealthResult {
    let id = rule.id.clone();
    let result = if is_jar_spider(rule) {
        match jar_spider_runtime {
            Some(jar) => jar.execute_home(rule).await,
            None => {
                return HealthResult {
                    rule_id: id,
                    status: "failed".to_string(),
                }
            }
        }
    } else {
        match spider_runtime {
            Some(spider) => spider.execute_home(rule).await,
            None => {
                return HealthResult {
                    rule_id: id,
                    status: "failed".to_string(),
                }
            }
        }
    };

    match result {
        Ok((cats, items)) => {
            if !cats.is_empty() || !items.is_empty() {
                HealthResult {
                    rule_id: id,
                    status: "ok".to_string(),
                }
            } else {
                HealthResult {
                    rule_id: id,
                    status: "failed".to_string(),
                }
            }
        }
        Err(_) => HealthResult {
            rule_id: id,
            status: "failed".to_string(),
        },
    }
}

async fn check_cms_health(rule: &Rule) -> Result<HealthResult, AppError> {
    let id = rule.id.clone();

    let url = rule
        .extraction
        .browse_url
        .as_deref()
        .filter(|u| !u.is_empty())
        .or_else(|| {
            let base = &rule.source.base_url;
            if base.is_empty() { None } else { Some(base.as_str()) }
        })
        .ok_or_else(|| AppError::Rule("No URL to check".into()))?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .danger_accept_invalid_certs(true)
        .build()
        .map_err(|e| AppError::Network(e.to_string()))?;

    let resp = client
        .get(url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .send()
        .await;

    match resp {
        Ok(r) if r.status().is_success() => Ok(HealthResult {
            rule_id: id,
            status: "ok".to_string(),
        }),
        _ => Ok(HealthResult {
            rule_id: id,
            status: "failed".to_string(),
        }),
    }
}
