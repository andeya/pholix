use std::sync::Arc;

use tauri::State;

use crate::engine::image_proxy::{MediaProxy, SourceProxyConfig};
use crate::engine::CrawlEngine;
use crate::error::AppError;
use crate::models::content::{ArticleContent, ChapterContent, PlayInfo};
use crate::rule_system::jar_spider::JarSpiderRuntime;
use crate::rule_system::pipeline;
use crate::rule_system::spider::SpiderRuntime;
use crate::storage::db::Database;
use crate::storage::queries;

use super::helpers::load_rule_by_source_id;

fn make_cache_id(source_id: &str, url: &str) -> String {
    format!("{}:{}", source_id, url)
}

#[tauri::command]
pub async fn get_chapter(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    source_id: String,
    chapter_url: String,
) -> Result<ChapterContent, AppError> {
    let cache_id = make_cache_id(&source_id, &chapter_url);
    if let Ok(Some(cached)) = queries::get_cached_content(db.pool(), &cache_id).await {
        if let Ok(text) = String::from_utf8(cached) {
            let title = chapter_url
                .rsplit('/')
                .find(|s| !s.is_empty())
                .unwrap_or("")
                .to_string();
            return Ok(ChapterContent {
                title,
                content: text,
                prev_url: None,
                next_url: None,
            });
        }
    }

    let rule = load_rule_by_source_id(&db, &source_id).await?;
    let content = pipeline::execute_content(&engine, &rule, &chapter_url).await?;

    let _ = queries::cache_content(
        db.pool(),
        &cache_id,
        &source_id,
        &rule.source.content_type,
        &chapter_url,
        content.as_bytes(),
    )
    .await;

    let title = chapter_url
        .rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .to_string();

    Ok(ChapterContent {
        title,
        content,
        prev_url: None,
        next_url: None,
    })
}

#[tauri::command]
pub async fn get_video_url(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    spider: State<'_, Arc<SpiderRuntime>>,
    jar_spider: State<'_, Arc<JarSpiderRuntime>>,
    media_proxy: State<'_, Arc<MediaProxy>>,
    source_id: String,
    episode_url: String,
) -> Result<PlayInfo, AppError> {
    let rule = load_rule_by_source_id(&db, &source_id).await?;

    if rule.script.as_ref().map_or(false, |s| {
        s.file.is_some() || s.inline.as_ref().map_or(false, |i| !i.trim().is_empty())
    }) {
        let (flag, id) = pipeline::parse_episode_url(&episode_url);
        match pipeline::execute_player(&engine, &rule, &flag, &id, Some(&spider), Some(&jar_spider))
            .await
        {
            Ok(mut info) => {
                tracing::info!(
                    source = %source_id,
                    url = %info.url,
                    parse_required = info.parse_required,
                    has_headers = info.headers.is_some(),
                    "Spider playerContent result"
                );
                let config = if let Some(ref headers) = info.headers {
                    SourceProxyConfig {
                        referer: headers
                            .get("Referer")
                            .or_else(|| headers.get("referer"))
                            .cloned(),
                        user_agent: headers
                            .get("User-Agent")
                            .or_else(|| headers.get("user-agent"))
                            .cloned(),
                        cookies: headers
                            .get("Cookie")
                            .or_else(|| headers.get("cookie"))
                            .cloned(),
                        extra_headers: Some(headers.clone()),
                    }
                } else {
                    SourceProxyConfig {
                        referer: Some(rule.source.base_url.clone()),
                        user_agent: rule.fetch.user_agent.clone(),
                        cookies: rule.fetch.cookies.clone(),
                        extra_headers: rule.fetch.headers.clone(),
                    }
                };
                media_proxy.set_source_config(&source_id, config).await;
                info.url = media_proxy.proxy_url(&info.url, &source_id);
                info.headers = None;
                return Ok(info);
            }
            Err(e) => {
                tracing::warn!(error = %e, "Spider playerContent failed for source {}", source_id);
                return Err(AppError::Script(format!("播放地址解析失败: {}", e)));
            }
        }
    }

    if rule.extraction.content.is_some() {
        match pipeline::execute_content(&engine, &rule, &episode_url).await {
            Ok(parsed_url) => {
                let url = parsed_url.trim().to_string();
                if !url.is_empty() {
                    return Ok(PlayInfo {
                        url,
                        headers: None,
                        parse_required: false,
                    });
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "Video URL parsing failed, falling back to raw URL");
            }
        }
    }

    Ok(PlayInfo {
        url: episode_url,
        headers: None,
        parse_required: false,
    })
}

#[tauri::command]
pub async fn get_images(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    source_id: String,
    chapter_url: String,
) -> Result<Vec<String>, AppError> {
    let rule = load_rule_by_source_id(&db, &source_id).await?;
    let content = pipeline::execute_content(&engine, &rule, &chapter_url).await?;

    // Parse the content as a list of image URLs (one per line)
    let urls: Vec<String> = content
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    Ok(urls)
}

#[tauri::command]
pub async fn get_article_content(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    source_id: String,
    url: String,
) -> Result<ArticleContent, AppError> {
    let rule = load_rule_by_source_id(&db, &source_id).await?;
    let content = pipeline::execute_content(&engine, &rule, &url).await?;
    let word_count = content.chars().count() as u64;

    Ok(ArticleContent {
        title: String::new(),
        content_html: content.clone(),
        text: content,
        site_name: None,
        publish_date: None,
        word_count,
    })
}

#[tauri::command]
pub async fn get_track_url(
    _db: State<'_, Database>,
    _engine: State<'_, Arc<CrawlEngine>>,
    _source_id: String,
    track_url: String,
) -> Result<PlayInfo, AppError> {
    Ok(PlayInfo {
        url: track_url,
        headers: None,
        parse_required: false,
    })
}
