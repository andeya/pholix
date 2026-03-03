use std::sync::Arc;

use tauri::State;

use crate::engine::CrawlEngine;
use crate::error::AppError;
use crate::models::content::{ArticleContent, ChapterContent, PlayInfo};
use crate::models::rule::Rule;
use crate::rule_system::pipeline;
use crate::storage::db::Database;
use crate::storage::queries;

#[tauri::command]
pub async fn get_chapter(
    db: State<'_, Database>,
    engine: State<'_, Arc<CrawlEngine>>,
    source_id: String,
    chapter_url: String,
) -> Result<ChapterContent, AppError> {
    let rule = load_rule(&db, &source_id).await?;
    let content = pipeline::execute_content(&engine, &rule, &chapter_url).await?;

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
    source_id: String,
    episode_url: String,
) -> Result<PlayInfo, AppError> {
    let rule = load_rule(&db, &source_id).await?;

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
    let rule = load_rule(&db, &source_id).await?;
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
    let rule = load_rule(&db, &source_id).await?;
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

async fn load_rule(db: &Database, source_id: &str) -> Result<Rule, AppError> {
    let json_str = queries::get_rule(db.pool(), source_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Rule '{}' not found", source_id)))?;
    serde_json::from_str(&json_str).map_err(|e| AppError::Parse(e.to_string()))
}
