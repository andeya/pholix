use std::collections::HashMap;

use serde_json::Value;
use tracing::debug;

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

        let sites = json
            .get("sites")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        for site in &sites {
            let entry = Self::convert_site(site);
            results.push(entry);
        }

        if results.is_empty() {
            // Maybe it's a single site object
            let entry = Self::convert_site(json);
            results.push(entry);
        }

        debug!(count = results.len(), "TVBox conversion complete");
        Ok(results)
    }

    fn convert_site(site: &Value) -> ImportEntry {
        let site_type = site.get("type").and_then(|v| v.as_i64()).unwrap_or(0);
        let name = site
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string();

        match site_type {
            0 => ImportEntry {
                rule: None,
                warning: Some(format!("源 '{}' 使用 XML API (type 0)，暂不支持，后续版本将添加 XML 解析", name)),
                skipped: true,
            },
            1 => Self::convert_cms_site(site, &name),
            3 => Self::convert_spider_site(site, &name),
            _ => ImportEntry {
                rule: None,
                warning: Some(format!("源 '{}' 使用不支持的类型 {}", name, site_type)),
                skipped: true,
            },
        }
    }

    /// Convert CMS API type (0/1) sites to JSON DSL.
    fn convert_cms_site(site: &Value, name: &str) -> ImportEntry {
        let api = site
            .get("api")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if api.is_empty() {
            return ImportEntry {
                rule: None,
                warning: Some(format!("源 '{}' 缺少 API 地址", name)),
                skipped: true,
            };
        }

        let base_url = api.trim_end_matches('/').to_string();
        let id = format!("tvbox_{}", uuid::Uuid::new_v4().to_string().split('-').next().unwrap_or("unknown"));

        let categories: Option<Vec<String>> = site
            .get("categories")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(String::from)).collect());

        let headers = Self::extract_headers(site);
        let user_agent = site
            .get("header")
            .and_then(|v| v.as_object())
            .and_then(|h| h.get("User-Agent"))
            .and_then(|v| v.as_str())
            .map(String::from);

        let mut browse_fields = HashMap::new();
        browse_fields.insert("title".into(), ExtractionRule {
            selector: "jsonpath:$.list[*].vod_name".into(),
            attr: None, filter: None, default: None,
        });
        browse_fields.insert("cover".into(), ExtractionRule {
            selector: "jsonpath:$.list[*].vod_pic".into(),
            attr: None, filter: None, default: None,
        });
        browse_fields.insert("url".into(), ExtractionRule {
            selector: "jsonpath:$.list[*].vod_id".into(),
            attr: None, filter: None, default: None,
        });
        browse_fields.insert("description".into(), ExtractionRule {
            selector: "jsonpath:$.list[*].vod_remarks".into(),
            attr: None, filter: None, default: None,
        });

        let mut detail_fields = HashMap::new();
        detail_fields.insert("title".into(), ExtractionRule {
            selector: "jsonpath:$.list[0].vod_name".into(),
            attr: None, filter: None, default: None,
        });
        detail_fields.insert("cover".into(), ExtractionRule {
            selector: "jsonpath:$.list[0].vod_pic".into(),
            attr: None, filter: None, default: None,
        });
        detail_fields.insert("description".into(), ExtractionRule {
            selector: "jsonpath:$.list[0].vod_content".into(),
            attr: None, filter: None, default: None,
        });
        detail_fields.insert("author".into(), ExtractionRule {
            selector: "jsonpath:$.list[0].vod_director".into(),
            attr: None, filter: None, default: None,
        });
        detail_fields.insert("category".into(), ExtractionRule {
            selector: "jsonpath:$.list[0].type_name".into(),
            attr: None, filter: None, default: None,
        });
        detail_fields.insert("vod_play_from".into(), ExtractionRule {
            selector: "jsonpath:$.list[0].vod_play_from".into(),
            attr: None, filter: None, default: None,
        });
        detail_fields.insert("vod_play_url".into(), ExtractionRule {
            selector: "jsonpath:$.list[0].vod_play_url".into(),
            attr: None, filter: None, default: None,
        });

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
            },
            auth: None,
            extraction: ExtractionRuleSet {
                browse_url: Some(format!("{}?ac=detail&t={{{{category}}}}&pg={{{{page}}}}", base_url)),
                detail_url: Some(format!("{}?ac=detail&ids={{{{id}}}}", base_url)),
                browse: Some(ExtractionGroup {
                    list_selector: None,
                    fields: browse_fields,
                }),
                detail: Some(ExtractionGroup {
                    list_selector: None,
                    fields: detail_fields,
                }),
                search: None,
                chapters: None,
                content: None,
            },
            search: Some(SearchConfig {
                url_template: format!("{}?ac=detail&wd={{{{keyword}}}}", base_url),
                method: None,
                body: None,
                charset: None,
                headers: None,
            }),
            pagination: Some(PaginationConfig {
                next_selector: None,
                page_param: Some("pg".into()),
                max_pages: Some(10),
            }),
            script: None,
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
        if map.is_empty() { None } else { Some(map) }
    }

    /// Convert JS Spider type (3) — generate a wrapper rule referencing the spider script.
    fn convert_spider_site(site: &Value, name: &str) -> ImportEntry {
        let api = site
            .get("api")
            .and_then(|v| v.as_str())
            .unwrap_or("");

        // Check if it's a .jar file (unsupported)
        if api.ends_with(".jar") {
            return ImportEntry {
                rule: None,
                warning: Some(format!("源 '{}' 使用 Java/JAR 爬虫，暂不支持", name)),
                skipped: true,
            };
        }
        // Check if Python
        if api.ends_with(".py") {
            return ImportEntry {
                rule: None,
                warning: Some(format!("源 '{}' 使用 Python 爬虫，暂不支持", name)),
                skipped: true,
            };
        }

        let id = format!("tvbox_{}", uuid::Uuid::new_v4().to_string().split('-').next().unwrap_or("unknown"));
        let ext = site.get("ext").and_then(|v| v.as_str()).unwrap_or("");

        let rule = Rule {
            id,
            source: RuleSource {
                name: name.into(),
                base_url: ext.to_string(),
                content_type: "Video".into(),
                icon: None,
                description: Some("TVBox JS Spider (兼容模式)".into()),
                group: site.get("group").and_then(|v| v.as_str()).map(String::from),
                enabled: Some(true),
                origin_format: Some("tvbox".into()),
                categories: None,
                tabs: None,
            },
            fetch: FetchConfig {
                method: "http".into(),
                headers: None,
                user_agent: None,
                encoding: None,
                timeout: None,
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
            search: None,
            pagination: None,
            script: Some(ScriptConfig {
                file: if ext.starts_with("http") { Some(ext.to_string()) } else { None },
                inline: None,
            }),
        };

        ImportEntry {
            rule: Some(rule),
            warning: Some(format!("源 '{}' 使用 JS Spider，兼容性可能受限", name)),
            skipped: false,
        }
    }
}
