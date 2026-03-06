use std::collections::HashMap;

use tracing::debug;

use crate::engine::http_client::FetchOptions;
use crate::engine::CrawlEngine;
use crate::error::AppError;
use crate::models::content::{
    Category, Chapter, ContentDetail, ContentItem, ContentMeta, Episode, EpisodeGroup, PlayInfo,
};
use crate::models::rule::{ExtractionGroup, Rule, Tab};

use super::jar_spider::JarSpiderRuntime;
use super::selector::Selector;
use super::spider::SpiderRuntime;
use super::template::{apply_filter, TemplateEngine};

pub fn has_spider_script(rule: &Rule) -> bool {
    rule.script.as_ref().map_or(false, |s| {
        s.file.is_some() || s.inline.as_ref().map_or(false, |i| !i.trim().is_empty())
    })
}

pub fn is_jar_spider(rule: &Rule) -> bool {
    rule.script.as_ref().map_or(false, |s| {
        if let Some(f) = &s.file {
            let lower = f.to_lowercase();
            if lower.ends_with(".jar")
                || lower.contains(".jar;")
                || lower.contains(".jar?")
                || lower.contains(".jar!")
            {
                return true;
            }
        }
        // spider_class with no inline JS is a strong indicator of a JAR spider
        // (common in TVBox: JAR files hosted with non-.jar extensions like .jpg/.png)
        s.spider_class.is_some() && s.inline.as_ref().map_or(true, |i| i.trim().is_empty())
    })
}

/// Split a Spider episode URL into `(flag, id)` by the first `$`.
/// If there is no `$`, flag is empty and id is the entire string.
pub fn parse_episode_url(url: &str) -> (String, String) {
    match url.find('$') {
        Some(pos) => (url[..pos].to_string(), url[pos + 1..].to_string()),
        None => (String::new(), url.to_string()),
    }
}

fn wrap_extraction_error(err: AppError, source_name: &str, url: &str, operation: &str) -> AppError {
    match err {
        AppError::Parse(msg) => AppError::Parse(format!(
            "[{source_name}] {operation} failed (URL: {url}): {msg}"
        )),
        other => other,
    }
}

/// Execute a rule's browse extraction to get a list of content items.
pub async fn execute_browse(
    engine: &CrawlEngine,
    rule: &Rule,
    category: Option<&str>,
    tab: Option<&str>,
    page: u32,
    spider_runtime: Option<&SpiderRuntime>,
    jar_spider_runtime: Option<&JarSpiderRuntime>,
) -> Result<Vec<ContentItem>, AppError> {
    debug!(
        source = %rule.source.name,
        category = category.unwrap_or("(home)"),
        tab = tab.unwrap_or("(none)"),
        page,
        "execute_browse called"
    );
    if has_spider_script(rule) {
        if is_jar_spider(rule) {
            return match jar_spider_runtime {
                Some(jar) => {
                    if let Some(cat) = category {
                        jar.execute_category(rule, cat, page).await
                    } else {
                        let (_cats, items) = jar.execute_home(rule).await?;
                        Ok(items)
                    }
                }
                None => Err(AppError::Script(
                    "JAR Spider 运行时不可用，请确认已安装 Java 8+".into(),
                )),
            };
        }
        if let Some(spider) = spider_runtime {
            return if let Some(cat) = category {
                spider.execute_category(rule, cat, page).await
            } else {
                let (_cats, items) = spider.execute_home(rule).await?;
                Ok(items)
            };
        }
    }

    let browse = rule
        .extraction
        .browse
        .as_ref()
        .ok_or_else(|| AppError::Rule("No browse extraction rules defined".into()))?;

    let mut tmpl = TemplateEngine::new();
    tmpl.set_builtins(&rule.source.base_url);
    tmpl.set("category", category.unwrap_or(""));
    tmpl.set("tab", tab.unwrap_or(""));
    tmpl.set("page", &page.to_string());

    let url_template = rule
        .extraction
        .browse_url
        .as_deref()
        .unwrap_or(&rule.source.base_url);
    let url = tmpl.render(url_template);
    let opts = build_fetch_options(rule);
    let result = engine.fetch(&url, &rule.fetch.method, &opts, None).await?;

    extract_content_list(
        &result.body,
        browse,
        &rule.source.base_url,
        &rule.source.content_type,
        &rule.id,
        page,
    )
    .map_err(|e| wrap_extraction_error(e, &rule.source.name, &url, "Browse extraction"))
}

/// Execute search extraction.
pub async fn execute_search(
    engine: &CrawlEngine,
    rule: &Rule,
    keyword: &str,
    page: u32,
    spider_runtime: Option<&SpiderRuntime>,
    jar_spider_runtime: Option<&JarSpiderRuntime>,
) -> Result<Vec<ContentItem>, AppError> {
    if has_spider_script(rule) {
        if is_jar_spider(rule) {
            return match jar_spider_runtime {
                Some(jar) => jar.execute_search(rule, keyword, page).await,
                None => Err(AppError::Script("JAR Spider 运行时不可用".into())),
            };
        }
        if let Some(spider) = spider_runtime {
            return spider.execute_search(rule, keyword, page).await;
        }
    }

    let search_config = rule
        .search
        .as_ref()
        .ok_or_else(|| AppError::Rule("No search configuration defined".into()))?;
    let search_rules = rule
        .extraction
        .search
        .as_ref()
        .ok_or_else(|| AppError::Rule("No search extraction rules defined".into()))?;

    let mut tmpl = TemplateEngine::new();
    tmpl.set_builtins(&rule.source.base_url);
    tmpl.set("keyword", keyword);
    tmpl.set("page", &page.to_string());

    let url = tmpl.render(&search_config.url_template);
    let mut opts = build_fetch_options(rule);

    // Apply search-specific HTTP method, body, and headers from SearchConfig
    if let Some(method) = &search_config.method {
        opts.http_method = Some(method.clone());
    }
    if let Some(body) = &search_config.body {
        opts.body = Some(tmpl.render(body));
    }
    if let Some(search_headers) = &search_config.headers {
        let merged = opts.headers.get_or_insert_with(HashMap::new);
        for (k, v) in search_headers {
            merged.insert(k.clone(), v.clone());
        }
    }

    let result = engine.fetch(&url, &rule.fetch.method, &opts, None).await?;

    extract_content_list(
        &result.body,
        search_rules,
        &rule.source.base_url,
        &rule.source.content_type,
        &rule.id,
        page,
    )
    .map_err(|e| wrap_extraction_error(e, &rule.source.name, &url, "Search extraction"))
}

/// Execute detail extraction.
pub async fn execute_detail(
    engine: &CrawlEngine,
    rule: &Rule,
    url: &str,
    spider_runtime: Option<&SpiderRuntime>,
    jar_spider_runtime: Option<&JarSpiderRuntime>,
) -> Result<ContentDetail, AppError> {
    if has_spider_script(rule) {
        if is_jar_spider(rule) {
            return match jar_spider_runtime {
                Some(jar) => jar.execute_detail(rule, url).await,
                None => Err(AppError::Script("JAR Spider 运行时不可用".into())),
            };
        }
        if let Some(spider) = spider_runtime {
            return spider.execute_detail(rule, url).await;
        }
    }

    let detail_rules = rule
        .extraction
        .detail
        .as_ref()
        .ok_or_else(|| AppError::Rule("No detail extraction rules defined".into()))?;

    let actual_url = if let Some(tmpl) = &rule.extraction.detail_url {
        let mut t = TemplateEngine::new();
        t.set_builtins(&rule.source.base_url);
        t.set("id", url);
        t.render(tmpl)
    } else {
        url.to_string()
    };

    let opts = build_fetch_options(rule);
    let result = engine
        .fetch(&actual_url, &rule.fetch.method, &opts, None)
        .await?;

    let body = &result.body;
    let base_url = &rule.source.base_url;
    let source_name = &rule.source.name;
    let wrap = |r: Result<_, AppError>| {
        r.map_err(|e| wrap_extraction_error(e, source_name, &actual_url, "Detail extraction"))
    };

    let title = wrap(extract_field(body, detail_rules, "title", None))?
        .unwrap_or_else(|| "Untitled".into());
    let cover = wrap(extract_field(body, detail_rules, "cover", Some(base_url)))?;
    let author = wrap(extract_field(body, detail_rules, "author", None))?;
    let description = wrap(extract_field(body, detail_rules, "description", None))?;
    let category = wrap(extract_field(body, detail_rules, "category", None))?;

    let meta = build_default_meta(&rule.source.content_type);

    let item = ContentItem {
        id: url.to_string(),
        title,
        cover,
        url: url.to_string(),
        source_id: rule.id.clone(),
        author,
        description,
        category,
        updated_at: None,
        meta,
    };

    let mut detail = ContentDetail {
        item,
        chapters: None,
        episodes: None,
        images: None,
        tracks: None,
    };

    // For CMS Video sources: parse vod_play_from + vod_play_url
    if rule.source.content_type == "Video" && is_jsonpath_group(detail_rules) {
        let play_from = wrap(extract_field(body, detail_rules, "vod_play_from", None))?;
        let play_url = wrap(extract_field(body, detail_rules, "vod_play_url", None))?;

        if let Some(play_url) = play_url {
            let sources: Vec<&str> = play_from
                .as_deref()
                .unwrap_or("默认线路")
                .split("$$$")
                .collect();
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
                            Some(Episode {
                                title: parts[0].trim().to_string(),
                                url: parts[1].trim().to_string(),
                                index: i as u32,
                            })
                        } else if !ep.trim().is_empty() {
                            Some(Episode {
                                title: format!("第{}集", i + 1),
                                url: ep.trim().to_string(),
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
            if !episode_groups.is_empty() {
                detail.episodes = Some(episode_groups);
            }
        }
    }

    // Extract chapters if defined (for non-CMS or if episodes weren't already set)
    if detail.episodes.is_none() {
        if let Some(chapter_rules) = &rule.extraction.chapters {
            let chapters = extract_chapters(body, chapter_rules, base_url)?;
            match rule.source.content_type.as_str() {
                "Novel" | "Comic" => detail.chapters = Some(chapters),
                "Video" => {
                    let episodes: Vec<Episode> = chapters
                        .into_iter()
                        .map(|c| Episode {
                            title: c.title,
                            url: c.url,
                            index: c.index,
                        })
                        .collect();
                    detail.episodes = Some(vec![EpisodeGroup {
                        source_name: "默认线路".into(),
                        episodes,
                    }]);
                }
                _ => detail.chapters = Some(chapters),
            }
        }
    }

    Ok(detail)
}

/// Execute a Spider's playerContent to resolve the real playback URL.
pub async fn execute_player(
    _engine: &CrawlEngine,
    rule: &Rule,
    flag: &str,
    id: &str,
    spider_runtime: Option<&SpiderRuntime>,
    jar_spider_runtime: Option<&JarSpiderRuntime>,
) -> Result<PlayInfo, AppError> {
    if has_spider_script(rule) {
        if is_jar_spider(rule) {
            return match jar_spider_runtime {
                Some(jar) => jar.execute_player(rule, flag, id).await,
                None => Err(AppError::Script(
                    "JAR Spider 运行时不可用，请确认已安装 Java 8+".into(),
                )),
            };
        }
        if let Some(spider) = spider_runtime {
            return spider.execute_player(rule, flag, id).await;
        }
    }

    Ok(PlayInfo {
        url: id.to_string(),
        headers: None,
        parse_required: false,
    })
}

/// Execute content extraction (chapter text, article body, etc.)
pub async fn execute_content(
    engine: &CrawlEngine,
    rule: &Rule,
    url: &str,
) -> Result<String, AppError> {
    let content_rules = rule
        .extraction
        .content
        .as_ref()
        .ok_or_else(|| AppError::Rule("No content extraction rules defined".into()))?;

    let opts = build_fetch_options(rule);
    let result = engine.fetch(url, &rule.fetch.method, &opts, None).await?;

    let content = extract_field(&result.body, content_rules, "content", None)
        .map_err(|e| wrap_extraction_error(e, &rule.source.name, url, "Content extraction"))?
        .ok_or_else(|| {
            AppError::Parse(format!(
                "[{}] Content extraction returned empty result (URL: {})",
                rule.source.name, url
            ))
        })?;

    Ok(content)
}

/// Extract categories from a source.
pub async fn execute_categories(
    _engine: &CrawlEngine,
    rule: &Rule,
    spider_runtime: Option<&SpiderRuntime>,
    jar_spider_runtime: Option<&JarSpiderRuntime>,
) -> Result<Vec<Category>, AppError> {
    if has_spider_script(rule) {
        if is_jar_spider(rule) {
            return match jar_spider_runtime {
                Some(jar) => {
                    let (cats, _items) = jar.execute_home(rule).await?;
                    Ok(cats)
                }
                None => Err(AppError::Script("JAR Spider 运行时不可用".into())),
            };
        }
        if let Some(spider) = spider_runtime {
            let (cats, _items) = spider.execute_home(rule).await?;
            return Ok(cats);
        }
    }

    if let Some(cats) = &rule.source.categories {
        if !cats.is_empty() {
            return Ok(cats
                .iter()
                .enumerate()
                .map(|(_i, name)| Category {
                    id: name.clone(),
                    name: name.clone(),
                })
                .collect());
        }
    }

    let browse = rule.extraction.browse.as_ref();
    if browse.is_none() {
        return Ok(vec![]);
    }

    if let Some(browse_rules) = browse {
        if let Some(cat_rule) = browse_rules.fields.get("category_list") {
            let opts = build_fetch_options(rule);
            let result = _engine
                .fetch(&rule.source.base_url, &rule.fetch.method, &opts, None)
                .await?;

            let cat_url = &rule.source.base_url;
            let cat_wrap = |r: Result<_, AppError>| {
                r.map_err(|e| {
                    wrap_extraction_error(e, &rule.source.name, cat_url, "Category extraction")
                })
            };

            let sel = Selector::parse(&cat_rule.selector)?;
            let names = cat_wrap(sel.extract(&result.body, cat_rule.attr.as_deref()))?;

            let mut id_values = Vec::new();
            if let Some(id_rule) = browse_rules.fields.get("category_id") {
                let id_sel = Selector::parse(&id_rule.selector)?;
                id_values = cat_wrap(id_sel.extract(&result.body, id_rule.attr.as_deref()))?;
            }

            let categories: Vec<Category> = names
                .into_iter()
                .enumerate()
                .map(|(i, name)| Category {
                    id: id_values.get(i).cloned().unwrap_or_else(|| i.to_string()),
                    name,
                })
                .collect();

            return Ok(categories);
        }

        // Auto-detect TVBox/CMS-style JSON API: extract from $.class array
        if is_jsonpath_group(browse_rules) {
            let opts = build_fetch_options(rule);
            if let Ok(result) = _engine
                .fetch(&rule.source.base_url, &rule.fetch.method, &opts, None)
                .await
            {
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(&result.body) {
                    if let Some(classes) = json.get("class").and_then(|c| c.as_array()) {
                        let categories: Vec<Category> = classes
                            .iter()
                            .filter_map(|item| {
                                let name = item.get("type_name").and_then(|v| v.as_str())?;
                                let id = item
                                    .get("type_id")
                                    .map(|v| match v {
                                        serde_json::Value::Number(n) => n.to_string(),
                                        serde_json::Value::String(s) => s.clone(),
                                        other => other.to_string(),
                                    })
                                    .unwrap_or_else(|| name.to_string());
                                Some(Category {
                                    id,
                                    name: name.to_string(),
                                })
                            })
                            .collect();
                        if !categories.is_empty() {
                            return Ok(categories);
                        }
                    }
                }
            }
        }
    }

    Ok(vec![])
}

/// Extract tabs from a source rule.
pub fn execute_tabs(rule: &Rule) -> Vec<Tab> {
    rule.source.tabs.clone().unwrap_or_default()
}

// --- helpers ---

fn build_fetch_options(rule: &Rule) -> FetchOptions {
    FetchOptions {
        headers: rule.fetch.headers.clone(),
        user_agent: rule.fetch.user_agent.clone(),
        timeout: rule.fetch.timeout,
        encoding: rule.fetch.encoding.clone(),
        cookies: rule.fetch.cookies.clone(),
        referer: Some(rule.source.base_url.clone()),
        retry_count: None,
        http_method: None,
        body: None,
    }
}

fn is_jsonpath_group(group: &ExtractionGroup) -> bool {
    group
        .fields
        .values()
        .any(|r| r.selector.starts_with("jsonpath:"))
}

fn extract_content_list(
    body: &str,
    group: &ExtractionGroup,
    base_url: &str,
    content_type: &str,
    source_id: &str,
    page: u32,
) -> Result<Vec<ContentItem>, AppError> {
    if is_jsonpath_group(group) {
        return extract_content_list_json(body, group, base_url, content_type, source_id, page);
    }

    let list_html = if let Some(list_sel) = &group.list_selector {
        let raw_sel = list_sel.strip_prefix("css:").unwrap_or(list_sel);
        let css_sel = scraper::Selector::parse(raw_sel)
            .map_err(|e| AppError::Parse(format!("Invalid list selector: {}", e)))?;

        let document = scraper::Html::parse_document(body);
        document
            .select(&css_sel)
            .map(|el| el.html())
            .collect::<Vec<_>>()
    } else {
        vec![body.to_string()]
    };

    let mut items = Vec::new();
    for (i, item_html) in list_html.iter().enumerate() {
        let title = extract_field(item_html, group, "title", None)?;
        let url = extract_field(item_html, group, "url", Some(base_url))?;

        if let (Some(title), Some(url)) = (title, url) {
            let cover = extract_field(item_html, group, "cover", Some(base_url))?;
            let author = extract_field(item_html, group, "author", None)?;
            let description = extract_field(item_html, group, "description", None)?;
            let category = extract_field(item_html, group, "category", None)?;

            items.push(ContentItem {
                id: format!("{}_p{}_{}", source_id, page, i),
                title,
                cover,
                url,
                source_id: source_id.to_string(),
                author,
                description,
                category,
                updated_at: None,
                meta: build_default_meta(content_type),
            });
        }
    }

    debug!(count = items.len(), "Extracted content items");
    Ok(items)
}

/// JSON/JSONPath extraction: extract arrays for each field, then zip by index.
/// For JSON sources, the URL field is kept as-is (raw ID) since detail_url template handles expansion.
fn extract_content_list_json(
    body: &str,
    group: &ExtractionGroup,
    base_url: &str,
    content_type: &str,
    source_id: &str,
    page: u32,
) -> Result<Vec<ContentItem>, AppError> {
    let extract_all = |field_name: &str| -> Result<Vec<String>, AppError> {
        match group.fields.get(field_name) {
            Some(rule) => {
                let sel = Selector::parse(&rule.selector)?;
                let mut values = sel.extract(body, rule.attr.as_deref())?;
                if let Some(filter) = &rule.filter {
                    values = values
                        .into_iter()
                        .map(|v| apply_filter(&v, filter))
                        .collect();
                }
                Ok(values)
            }
            None => Ok(vec![]),
        }
    };

    let titles = extract_all("title")?;
    let urls = extract_all("url")?;
    let covers = extract_all("cover")?;
    let descriptions = extract_all("description")?;
    let authors = extract_all("author")?;
    let categories = extract_all("category")?;

    let count = titles.len().max(urls.len());
    let mut items = Vec::new();

    for i in 0..count {
        let title = titles.get(i).cloned();
        let url = urls.get(i).cloned();

        if let (Some(title), Some(raw_url)) = (title, url) {
            let url = raw_url;
            let cover = covers.get(i).cloned().map(|c| {
                if !c.starts_with("http://") && !c.starts_with("https://") {
                    format!("{}/{}", base_url.trim_end_matches('/'), c)
                } else {
                    c
                }
            });

            items.push(ContentItem {
                id: format!("{}_p{}_{}", source_id, page, i),
                title,
                cover,
                url,
                source_id: source_id.to_string(),
                author: authors.get(i).cloned(),
                description: descriptions.get(i).cloned(),
                category: categories.get(i).cloned(),
                updated_at: None,
                meta: build_default_meta(content_type),
            });
        }
    }

    debug!(count = items.len(), "Extracted JSON content items");
    Ok(items)
}

fn extract_field(
    html: &str,
    group: &ExtractionGroup,
    field_name: &str,
    base_url: Option<&str>,
) -> Result<Option<String>, AppError> {
    let rule = match group.fields.get(field_name) {
        Some(r) => r,
        None => return Ok(None),
    };

    let sel = Selector::parse(&rule.selector)?;
    let value = sel.extract_one(html, rule.attr.as_deref())?;

    let value = match value {
        Some(v) => {
            let mut v = v;
            if let Some(filter) = &rule.filter {
                v = apply_filter(&v, filter);
            }
            if let Some(base) = base_url {
                if (field_name == "url" || field_name == "cover")
                    && !v.starts_with("http://")
                    && !v.starts_with("https://")
                {
                    v = apply_filter(&v, &format!("prepend_base_url:{}", base));
                }
            }
            Some(v)
        }
        None => rule.default.clone(),
    };

    Ok(value)
}

fn extract_chapters(
    html: &str,
    group: &ExtractionGroup,
    base_url: &str,
) -> Result<Vec<Chapter>, AppError> {
    let list_html = if let Some(list_sel) = &group.list_selector {
        let raw_sel = list_sel.strip_prefix("css:").unwrap_or(list_sel);
        let css_sel = scraper::Selector::parse(raw_sel)
            .map_err(|e| AppError::Parse(format!("Invalid chapter list selector: {}", e)))?;
        let document = scraper::Html::parse_document(html);
        document
            .select(&css_sel)
            .map(|el| el.html())
            .collect::<Vec<_>>()
    } else {
        vec![html.to_string()]
    };

    let mut chapters = Vec::new();
    for (i, ch_html) in list_html.iter().enumerate() {
        let title = extract_field(ch_html, group, "title", None)?;
        let url = extract_field(ch_html, group, "url", Some(base_url))?;

        if let (Some(title), Some(url)) = (title, url) {
            chapters.push(Chapter {
                title,
                url,
                index: i as u32,
            });
        }
    }

    debug!(count = chapters.len(), "Extracted chapters");
    Ok(chapters)
}

fn build_default_meta(content_type: &str) -> ContentMeta {
    match content_type {
        "Novel" => ContentMeta::Novel {
            word_count: None,
            status: None,
            last_chapter: None,
        },
        "Video" => ContentMeta::Video {
            duration: None,
            year: None,
            area: None,
            director: None,
            actor: None,
            episode_count: None,
            rating: None,
        },
        "Comic" => ContentMeta::Comic {
            status: None,
            chapter_count: None,
            is_color: None,
            reading_direction: None,
            last_chapter: None,
        },
        "Article" => ContentMeta::Article {
            site_name: None,
            publish_date: None,
            word_count: None,
        },
        "Music" => ContentMeta::Music {
            artist: None,
            album: None,
            duration: None,
            track_count: None,
        },
        _ => ContentMeta::Novel {
            word_count: None,
            status: None,
            last_chapter: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_episode_url_flag_and_id() {
        let (flag, id) = parse_episode_url("yun$abc123");
        assert_eq!(flag, "yun");
        assert_eq!(id, "abc123");
    }

    #[test]
    fn parse_episode_url_id_contains_dollar() {
        let (flag, id) = parse_episode_url("flag$url$with$dollar");
        assert_eq!(flag, "flag");
        assert_eq!(id, "url$with$dollar");
    }

    #[test]
    fn parse_episode_url_no_dollar() {
        let (flag, id) = parse_episode_url("plain_url");
        assert_eq!(flag, "");
        assert_eq!(id, "plain_url");
    }
}
