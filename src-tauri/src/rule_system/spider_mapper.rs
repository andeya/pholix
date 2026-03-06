use std::collections::HashMap;

use serde_json::Value;

use crate::error::AppError;
use crate::models::content::*;

pub fn parse_spider_json(s: &str) -> Result<Value, AppError> {
    let trimmed = s.trim().trim_matches('"');
    if trimmed == "null" || trimmed.is_empty() {
        return Ok(Value::Object(serde_json::Map::new()));
    }

    let unescaped = if trimmed.contains("\\\"") || trimmed.contains("\\\\") {
        trimmed
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
            .replace("\\/", "/")
    } else {
        trimmed.to_string()
    };

    serde_json::from_str(&unescaped).or_else(|_| {
        serde_json::from_str(trimmed).or_else(|_| {
            serde_json::from_str(s)
                .map_err(|e| AppError::Parse(format!("Spider JSON parse error: {}", e)))
        })
    })
}

pub fn map_class_to_categories(json: &Value) -> Vec<Category> {
    json.get("class")
        .and_then(|c| c.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let name = item.get("type_name").and_then(|v| v.as_str())?.to_string();
                    let id = item
                        .get("type_id")
                        .map(|v| match v {
                            Value::Number(n) => n.to_string(),
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        })
                        .unwrap_or_else(|| name.clone());
                    Some(Category { id, name })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn map_list_to_content_items(json: &Value, source_id: &str) -> Vec<ContentItem> {
    json.get("list")
        .and_then(|l| l.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let vod_id = get_str_or_num(item, "vod_id")?;
                    let title = item
                        .get("vod_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Unknown")
                        .to_string();
                    let cover = item
                        .get("vod_pic")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(String::from);
                    let description = item
                        .get("vod_remarks")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(String::from);

                    Some(ContentItem {
                        id: format!("{}_{}", source_id, vod_id),
                        title,
                        cover,
                        url: vod_id,
                        source_id: source_id.to_string(),
                        author: item
                            .get("vod_director")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(String::from),
                        description,
                        category: item
                            .get("type_name")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(String::from),
                        updated_at: None,
                        meta: ContentMeta::Video {
                            duration: None,
                            year: item
                                .get("vod_year")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty())
                                .map(String::from),
                            area: item
                                .get("vod_area")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty())
                                .map(String::from),
                            director: item
                                .get("vod_director")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty())
                                .map(String::from),
                            actor: item
                                .get("vod_actor")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty())
                                .map(String::from),
                            episode_count: None,
                            rating: None,
                        },
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_vod_play_episodes(
    play_from: Option<&str>,
    play_url: Option<&str>,
) -> Vec<EpisodeGroup> {
    let play_url = match play_url {
        Some(u) if !u.is_empty() => u,
        _ => return vec![],
    };

    let sources: Vec<&str> = play_from.unwrap_or("默认线路").split("$$$").collect();
    let url_groups: Vec<&str> = play_url.split("$$$").collect();

    let mut episode_groups = Vec::new();
    for (idx, urls_str) in url_groups.iter().enumerate() {
        let source_name = sources.get(idx).unwrap_or(&"线路").trim().to_string();
        let episodes: Vec<Episode> = urls_str
            .split('#')
            .enumerate()
            .filter_map(|(i, ep)| {
                let parts: Vec<&str> = ep.splitn(2, '$').collect();
                if parts.len() == 2 {
                    // Encode as "flag$id" so playerContent gets the correct flag
                    Some(Episode {
                        title: parts[0].trim().to_string(),
                        url: format!("{}${}", source_name, parts[1].trim()),
                        index: i as u32,
                    })
                } else if !ep.trim().is_empty() {
                    Some(Episode {
                        title: format!("第{}集", i + 1),
                        url: format!("{}${}", source_name, ep.trim()),
                        index: i as u32,
                    })
                } else {
                    None
                }
            })
            .collect();
        if !episodes.is_empty() {
            episode_groups.push(EpisodeGroup {
                source_name,
                episodes,
            });
        }
    }
    episode_groups
}

pub fn map_detail_content(json: &Value, source_id: &str) -> Result<ContentDetail, AppError> {
    let list = json.get("list").and_then(|l| l.as_array()).ok_or_else(|| {
        let preview = json.to_string();
        let truncated = if preview.len() > 200 {
            format!("{}...", &preview[..200])
        } else {
            preview
        };
        AppError::Parse(format!("detailContent 响应缺少 list 字段: {}", truncated))
    })?;

    let vod = list
        .first()
        .ok_or_else(|| AppError::Parse("detailContent list 为空".into()))?;

    let vod_id = get_str_or_num(vod, "vod_id").unwrap_or_default();
    let title = vod
        .get("vod_name")
        .and_then(|v| v.as_str())
        .unwrap_or("Untitled")
        .to_string();

    let item = ContentItem {
        id: vod_id.clone(),
        title,
        cover: vod
            .get("vod_pic")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from),
        url: vod_id,
        source_id: source_id.to_string(),
        author: vod
            .get("vod_director")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from),
        description: vod
            .get("vod_content")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from),
        category: vod
            .get("type_name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from),
        updated_at: None,
        meta: ContentMeta::Video {
            duration: None,
            year: vod
                .get("vod_year")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(String::from),
            area: vod
                .get("vod_area")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(String::from),
            director: vod
                .get("vod_director")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(String::from),
            actor: vod
                .get("vod_actor")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(String::from),
            episode_count: None,
            rating: None,
        },
    };

    let play_from = vod.get("vod_play_from").and_then(|v| v.as_str());
    let play_url = vod.get("vod_play_url").and_then(|v| v.as_str());
    let episodes = parse_vod_play_episodes(play_from, play_url);

    Ok(ContentDetail {
        item,
        chapters: None,
        episodes: if episodes.is_empty() {
            None
        } else {
            Some(episodes)
        },
        images: None,
        tracks: None,
    })
}

pub fn map_player_content(json: &Value) -> Result<PlayInfo, AppError> {
    let url = json
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    if url.is_empty() {
        return Err(AppError::Parse("playerContent returned no URL".into()));
    }

    let headers = json.get("header").and_then(|h| {
        if let Some(obj) = h.as_object() {
            let map: HashMap<String, String> = obj
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect();
            if map.is_empty() {
                None
            } else {
                Some(map)
            }
        } else {
            None
        }
    });

    let parse_required = json.get("parse").and_then(|v| v.as_i64()).unwrap_or(0) == 1;

    Ok(PlayInfo {
        url,
        headers,
        parse_required,
    })
}

pub fn get_str_or_num(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|val| match val {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}
