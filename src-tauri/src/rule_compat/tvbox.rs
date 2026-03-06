use std::collections::HashMap;

use serde_json::Value;
use tracing::{debug, warn};

use super::ext_decoder;
use crate::error::AppError;
use crate::models::rule::*;

/// Import result for a single source.
#[derive(Debug)]
pub struct ImportEntry {
    pub rule: Option<Rule>,
    pub warning: Option<String>,
    pub skipped: bool,
}

pub struct TvBoxAdapter;

impl TvBoxAdapter {
    /// Convert a TVBox configuration JSON into native Pholix rules.
    pub fn convert(json: &Value) -> Result<Vec<ImportEntry>, AppError> {
        let mut results = Vec::new();

        let spider_field = json
            .get("spider")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let sites = json
            .get("sites")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        for site in &sites {
            let entry = Self::convert_site(site, &spider_field);
            results.push(entry);
        }

        if results.is_empty() {
            let entry = Self::convert_site(json, &spider_field);
            results.push(entry);
        }

        debug!(count = results.len(), "TVBox conversion complete");
        Ok(results)
    }

    fn convert_site(site: &Value, spider_field: &str) -> ImportEntry {
        let site_type = site
            .get("type")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0);
        let name = site
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string();

        match site_type {
            0 | 1 => Self::convert_cms_site(site, &name),
            3 => Self::convert_spider_site(site, &name, spider_field),
            _ => ImportEntry {
                rule: None,
                warning: Some(format!("源 '{}' 使用不支持的类型 {}", name, site_type)),
                skipped: true,
            },
        }
    }

    fn convert_cms_site(site: &Value, name: &str) -> ImportEntry {
        let api = site
            .get("api")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if api.is_empty() {
            return ImportEntry {
                rule: None,
                warning: Some(format!("源 '{}' 缺少 API 地址", name)),
                skipped: true,
            };
        }

        let base_url = if api.starts_with("//") {
            format!("https:{}", api.trim_end_matches('/'))
        } else if !api.starts_with("http://") && !api.starts_with("https://") {
            format!("https://{}", api.trim_end_matches('/'))
        } else {
            api.trim_end_matches('/').to_string()
        };
        let id = format!(
            "tvbox_{}",
            uuid::Uuid::new_v4()
                .to_string()
                .split('-')
                .next()
                .unwrap_or("unknown")
        );

        let categories: Option<Vec<String>> = site
            .get("categories")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            });

        let searchable = site.get("searchable").and_then(|v| v.as_i64()).unwrap_or(1) != 0;

        let headers = Self::extract_headers(site);
        let user_agent = site
            .get("header")
            .and_then(|v| v.as_object())
            .and_then(|h| h.get("User-Agent"))
            .and_then(|v| v.as_str())
            .map(String::from);

        let mut browse_fields = HashMap::new();
        browse_fields.insert(
            "title".into(),
            ExtractionRule {
                selector: "jsonpath:$.list[*].vod_name".into(),
                attr: None,
                filter: None,
                default: None,
            },
        );
        browse_fields.insert(
            "cover".into(),
            ExtractionRule {
                selector: "jsonpath:$.list[*].vod_pic".into(),
                attr: None,
                filter: None,
                default: None,
            },
        );
        browse_fields.insert(
            "url".into(),
            ExtractionRule {
                selector: "jsonpath:$.list[*].vod_id".into(),
                attr: None,
                filter: None,
                default: None,
            },
        );
        browse_fields.insert(
            "description".into(),
            ExtractionRule {
                selector: "jsonpath:$.list[*].vod_remarks".into(),
                attr: None,
                filter: None,
                default: None,
            },
        );

        let mut detail_fields = HashMap::new();
        detail_fields.insert(
            "title".into(),
            ExtractionRule {
                selector: "jsonpath:$.list[0].vod_name".into(),
                attr: None,
                filter: None,
                default: None,
            },
        );
        detail_fields.insert(
            "cover".into(),
            ExtractionRule {
                selector: "jsonpath:$.list[0].vod_pic".into(),
                attr: None,
                filter: None,
                default: None,
            },
        );
        detail_fields.insert(
            "description".into(),
            ExtractionRule {
                selector: "jsonpath:$.list[0].vod_content".into(),
                attr: None,
                filter: None,
                default: None,
            },
        );
        detail_fields.insert(
            "author".into(),
            ExtractionRule {
                selector: "jsonpath:$.list[0].vod_director".into(),
                attr: None,
                filter: None,
                default: None,
            },
        );
        detail_fields.insert(
            "category".into(),
            ExtractionRule {
                selector: "jsonpath:$.list[0].type_name".into(),
                attr: None,
                filter: None,
                default: None,
            },
        );
        detail_fields.insert(
            "vod_play_from".into(),
            ExtractionRule {
                selector: "jsonpath:$.list[0].vod_play_from".into(),
                attr: None,
                filter: None,
                default: None,
            },
        );
        detail_fields.insert(
            "vod_play_url".into(),
            ExtractionRule {
                selector: "jsonpath:$.list[0].vod_play_url".into(),
                attr: None,
                filter: None,
                default: None,
            },
        );

        let search_fields = {
            let mut f = HashMap::new();
            f.insert(
                "title".into(),
                ExtractionRule {
                    selector: "jsonpath:$.list[*].vod_name".into(),
                    attr: None,
                    filter: None,
                    default: None,
                },
            );
            f.insert(
                "cover".into(),
                ExtractionRule {
                    selector: "jsonpath:$.list[*].vod_pic".into(),
                    attr: None,
                    filter: None,
                    default: None,
                },
            );
            f.insert(
                "url".into(),
                ExtractionRule {
                    selector: "jsonpath:$.list[*].vod_id".into(),
                    attr: None,
                    filter: None,
                    default: None,
                },
            );
            f.insert(
                "description".into(),
                ExtractionRule {
                    selector: "jsonpath:$.list[*].vod_remarks".into(),
                    attr: None,
                    filter: None,
                    default: None,
                },
            );
            f
        };

        let rule = Rule {
            id,
            source: RuleSource {
                name: name.into(),
                base_url: base_url.clone(),
                content_type: "Video".into(),
                icon: None,
                description: None,
                group: site.get("group").and_then(|v| v.as_str()).map(String::from),
                enabled: Some(true),
                origin_format: Some("tvbox".into()),
                categories,
                tabs: None,
            },
            fetch: FetchConfig {
                method: "http".into(),
                headers,
                user_agent,
                encoding: None,
                timeout: None,
                cookies: None,
            },
            auth: None,
            extraction: ExtractionRuleSet {
                browse_url: Some(format!(
                    "{}?ac=detail&t={{{{category}}}}&pg={{{{page}}}}",
                    base_url
                )),
                detail_url: Some(format!("{}?ac=detail&ids={{{{id}}}}", base_url)),
                browse: Some(ExtractionGroup {
                    list_selector: None,
                    fields: browse_fields,
                }),
                detail: Some(ExtractionGroup {
                    list_selector: None,
                    fields: detail_fields,
                }),
                search: Some(ExtractionGroup {
                    list_selector: None,
                    fields: search_fields,
                }),
                chapters: None,
                content: None,
            },
            search: if searchable {
                Some(SearchConfig {
                    url_template: format!("{}?ac=detail&wd={{{{keyword}}}}", base_url),
                    method: None,
                    body: None,
                    charset: None,
                    headers: None,
                })
            } else {
                None
            },
            pagination: Some(PaginationConfig {
                next_selector: None,
                page_param: Some("pg".into()),
                max_pages: Some(10),
            }),
            script: None,
            impl_hash: String::new(),
        };

        ImportEntry {
            rule: Some(rule),
            warning: None,
            skipped: false,
        }
    }

    fn extract_headers(site: &Value) -> Option<HashMap<String, String>> {
        let header = site.get("header")?;
        let obj = header.as_object()?;
        let mut map = HashMap::new();
        for (k, v) in obj {
            if k == "User-Agent" {
                continue;
            }
            if let Some(s) = v.as_str() {
                map.insert(k.clone(), s.to_string());
            }
        }
        if map.is_empty() {
            None
        } else {
            Some(map)
        }
    }

    /// Convert JS Spider type (3) sites into script-based rules.
    fn convert_spider_site(site: &Value, name: &str, spider_field: &str) -> ImportEntry {
        let api_raw = site
            .get("api")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let key = site
            .get("key")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let ext_raw = site
            .get("ext")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let (js_url, spider_class) = Self::resolve_spider_js(&api_raw, &key, spider_field);

        if js_url.is_empty() {
            warn!(name, api = %api_raw, "Spider source has no resolvable JS URL");
            return ImportEntry {
                rule: None,
                warning: Some(format!(
                    "源 '{}' (JS Spider) 无法解析 JS 文件地址，api='{}', key='{}'",
                    name, api_raw, key
                )),
                skipped: true,
            };
        }

        let is_jar = Self::is_jar_url(&js_url);

        let ext_decoded = ext_decoder::decode_ext(&ext_raw);

        let id = format!(
            "tvbox_sp_{}",
            uuid::Uuid::new_v4()
                .to_string()
                .split('-')
                .next()
                .unwrap_or("unknown")
        );

        let headers = Self::extract_headers(site);
        let user_agent = site
            .get("header")
            .and_then(|v| v.as_object())
            .and_then(|h| h.get("User-Agent"))
            .and_then(|v| v.as_str())
            .map(String::from);

        let rule = Rule {
            id,
            source: RuleSource {
                name: name.into(),
                base_url: String::new(),
                content_type: "Video".into(),
                icon: None,
                description: Some(format!(
                    "TVBox {} Spider: {}",
                    if is_jar { "JAR" } else { "JS" },
                    api_raw
                )),
                group: site.get("group").and_then(|v| v.as_str()).map(String::from),
                enabled: Some(true),
                origin_format: Some("tvbox".into()),
                categories: None,
                tabs: None,
            },
            fetch: FetchConfig {
                method: "http".into(),
                headers,
                user_agent,
                encoding: None,
                timeout: None,
                cookies: None,
            },
            auth: None,
            extraction: ExtractionRuleSet {
                browse_url: None,
                detail_url: None,
                browse: None,
                detail: None,
                search: None,
                chapters: None,
                content: None,
            },
            search: Some(SearchConfig {
                url_template: String::new(),
                method: None,
                body: None,
                charset: None,
                headers: None,
            }),
            pagination: None,
            script: Some(ScriptConfig {
                file: Some(js_url.clone()),
                inline: None,
                spider_ext: if ext_decoded.is_empty() {
                    None
                } else {
                    Some(ext_decoded)
                },
                spider_class: if spider_class.is_empty() {
                    None
                } else {
                    Some(spider_class)
                },
            }),
            impl_hash: String::new(),
        };

        if !ext_raw.is_empty() {
            debug!(name, "ext parameter processed during import");
        }

        ImportEntry {
            rule: Some(rule),
            warning: None,
            skipped: false,
        }
    }

    /// Resolve the Spider file URL from the site's api/key fields and the top-level spider field.
    ///
    /// Returns (url, class_name). The caller must check if URL is .jar (unsupported) vs .js.
    ///
    /// Patterns:
    /// 1. `api` is a full URL → use directly (may be .js or .jar)
    /// 2. `api` is a class name like `csp_Bilibili` → extract URL from `spider_field`, use class name
    /// 3. `key` is a class name → same as above
    fn resolve_spider_js(api: &str, key: &str, spider_field: &str) -> (String, String) {
        if api.starts_with("http://") || api.starts_with("https://") {
            if api.ends_with(".js") || api.contains(".js?") {
                return (api.to_string(), String::new());
            }
            if api.ends_with(".jar") || api.contains(".jar") {
                return (api.to_string(), String::new());
            }
            return (api.to_string(), String::new());
        }

        let class_name = if !api.is_empty() && !api.starts_with("http") {
            api.to_string()
        } else if !key.is_empty() {
            key.to_string()
        } else {
            String::new()
        };

        if !spider_field.is_empty() {
            let spider_url = Self::extract_url_from_spider_field(spider_field);
            if !spider_url.is_empty() {
                return (spider_url, class_name);
            }
        }

        (String::new(), class_name)
    }

    fn is_jar_url(url: &str) -> bool {
        let lower = url.to_lowercase();
        lower.ends_with(".jar")
            || lower.contains(".jar;")
            || lower.contains(".jar?")
            || lower.contains(".jar!")
    }

    /// Extract the URL portion from a spider field value.
    /// Spider field may be: "url;md5;classname" or just "url" or "url;md5"
    fn extract_url_from_spider_field(spider_field: &str) -> String {
        let parts: Vec<&str> = spider_field.splitn(2, ';').collect();
        let candidate = parts[0].trim();
        if candidate.starts_with("http://") || candidate.starts_with("https://") {
            return candidate.to_string();
        }
        if candidate.starts_with("//") {
            return format!("https:{}", candidate);
        }
        String::new()
    }
}
