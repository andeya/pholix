use std::collections::HashMap;
use std::sync::Arc;

use serde::Serialize;
use tauri::State;

use crate::engine::http_client::FetchOptions;
use crate::engine::CrawlEngine;
use crate::error::AppError;
use crate::models::rule::Rule;
use crate::rule_system::jar_spider::JarSpiderRuntime;
use crate::rule_system::pipeline;
use crate::rule_system::spider::SpiderRuntime;

#[derive(Debug, Serialize)]
pub struct FetchPageResult {
    pub body: String,
    pub status: u16,
    pub content_type: Option<String>,
    pub final_url: String,
}

#[tauri::command]
pub async fn fetch_page(
    engine: State<'_, Arc<CrawlEngine>>,
    url: String,
    method: Option<String>,
    headers: Option<HashMap<String, String>>,
    user_agent: Option<String>,
    timeout: Option<u64>,
) -> Result<FetchPageResult, AppError> {
    let opts = FetchOptions {
        headers,
        user_agent,
        timeout,
        referer: Some(url.clone()),
        ..Default::default()
    };
    let fetch_method = method.as_deref().unwrap_or("hybrid");
    let result = engine.fetch(&url, fetch_method, &opts, None).await?;
    Ok(FetchPageResult {
        body: result.body,
        status: result.status,
        content_type: result.content_type,
        final_url: result.final_url,
    })
}

#[derive(Debug, Serialize)]
pub struct TestExtractionResult {
    pub success: bool,
    pub group: String,
    pub data: serde_json::Value,
    pub error: Option<String>,
}

#[tauri::command]
pub async fn test_extraction(
    engine: State<'_, Arc<CrawlEngine>>,
    spider: State<'_, Arc<SpiderRuntime>>,
    jar_spider: State<'_, Arc<JarSpiderRuntime>>,
    url: String,
    rule_json: String,
    group: String,
) -> Result<TestExtractionResult, AppError> {
    let rule: Rule = serde_json::from_str(&rule_json)
        .map_err(|e| AppError::Parse(format!("规则 JSON 解析失败: {}", e)))?;

    let result = match group.as_str() {
        "browse" => {
            let items = pipeline::execute_browse(
                &engine,
                &rule,
                None,
                None,
                1,
                Some(&spider),
                Some(&jar_spider),
            )
            .await?;
            serde_json::to_value(&items).unwrap_or_default()
        }
        "detail" => {
            let detail =
                pipeline::execute_detail(&engine, &rule, &url, Some(&spider), Some(&jar_spider))
                    .await?;
            serde_json::to_value(&detail).unwrap_or_default()
        }
        "search" => {
            let items = pipeline::execute_search(
                &engine,
                &rule,
                "test",
                1,
                Some(&spider),
                Some(&jar_spider),
            )
            .await?;
            serde_json::to_value(&items).unwrap_or_default()
        }
        "content" => {
            let content = pipeline::execute_content(&engine, &rule, &url).await?;
            serde_json::to_value(&content).unwrap_or_default()
        }
        "categories" => {
            let cats =
                pipeline::execute_categories(&engine, &rule, Some(&spider), Some(&jar_spider))
                    .await?;
            serde_json::to_value(&cats).unwrap_or_default()
        }
        _ => {
            return Ok(TestExtractionResult {
                success: false,
                group: group.clone(),
                data: serde_json::Value::Null,
                error: Some(format!("未知的提取组: {}", group)),
            });
        }
    };

    Ok(TestExtractionResult {
        success: true,
        group,
        data: result,
        error: None,
    })
}
