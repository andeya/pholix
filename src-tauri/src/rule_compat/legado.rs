use std::collections::HashMap;

use serde_json::Value;
use tracing::debug;

use crate::error::AppError;
use crate::models::rule::*;

pub struct LegadoAdapter;

impl LegadoAdapter {
    /// Convert Legado book source(s) JSON into native Pholix rules.
    pub fn convert(json: &Value) -> Result<Vec<super::tvbox::ImportEntry>, AppError> {
        let sources: Vec<&Value> = if let Some(arr) = json.as_array() {
            arr.iter().collect()
        } else {
            vec![json]
        };

        let mut results = Vec::new();
        for src in sources {
            results.push(Self::convert_source(src));
        }

        debug!(count = results.len(), "Legado conversion complete");
        Ok(results)
    }

    fn convert_source(src: &Value) -> super::tvbox::ImportEntry {
        let name = src
            .get("bookSourceName")
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string();
        let base_url = src
            .get("bookSourceUrl")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        if base_url.is_empty() {
            return super::tvbox::ImportEntry {
                rule: None,
                warning: Some(format!("源 '{}' 缺少 bookSourceUrl", name)),
                skipped: true,
            };
        }

        let id = format!(
            "legado_{}",
            uuid::Uuid::new_v4().to_string().split('-').next().unwrap_or("unknown")
        );

        let source_type = src
            .get("bookSourceType")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let content_type = match source_type {
            0 => "Novel",
            1 => "Audio",     // Legado audio
            2 => "Video",     // Legado video (rare)
            3 => "Comic",     // Legado image/comic
            _ => "Novel",
        };

        // Convert search URL
        let search = src.get("searchUrl").and_then(|v| v.as_str()).map(|url| {
            let converted = convert_legado_url_template(url, &base_url);
            SearchConfig {
                url_template: converted,
                method: if url.contains(",{") { Some("POST".into()) } else { None },
                body: None,
                charset: None,
            }
        });

        // Convert extraction rules
        let search_rules = convert_rule_group(src, "ruleSearch");
        let detail_rules = convert_rule_group(src, "ruleBookInfo");
        let chapter_rules = convert_rule_group(src, "ruleToc");
        let content_rules = convert_rule_group(src, "ruleContent");
        let browse_rules = convert_rule_group(src, "ruleExplore");

        let rule = Rule {
            id,
            source: RuleSource {
                name,
                base_url: base_url.clone(),
                content_type: content_type.into(),
                icon: None,
                description: src.get("bookSourceComment").and_then(|v| v.as_str()).map(String::from),
                group: src.get("bookSourceGroup").and_then(|v| v.as_str()).map(String::from),
                enabled: Some(src.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true)),
                origin_format: Some("legado".into()),
                categories: None,
                tabs: None,
            },
            fetch: FetchConfig {
                method: if src.get("ruleSearch").and_then(|v| v.get("checkKeyWord")).is_some() {
                    "webview".into()
                } else {
                    "hybrid".into()
                },
                headers: extract_headers(src),
                user_agent: src
                    .get("header")
                    .and_then(|v| v.as_str())
                    .and_then(|h| {
                        serde_json::from_str::<Value>(h)
                            .ok()?
                            .get("User-Agent")?
                            .as_str()
                            .map(String::from)
                    }),
                encoding: None,
                timeout: None,
            },
            auth: None,
            extraction: ExtractionRuleSet {
                browse_url: src.get("ruleExplore")
                    .and_then(|v| v.get("bookList"))
                    .and_then(|_| {
                        src.get("bookSourceUrl").and_then(|v| v.as_str())
                            .map(|u| format!("{}/explore?page={{{{page}}}}", u.trim_end_matches('/')))
                    }),
                detail_url: None,
                browse: browse_rules,
                detail: detail_rules,
                search: search_rules,
                chapters: chapter_rules,
                content: content_rules,
            },
            search,
            pagination: None,
            script: None,
        };

        super::tvbox::ImportEntry {
            rule: Some(rule),
            warning: None,
            skipped: false,
        }
    }
}

/// Convert a Legado rule group (ruleSearch, ruleBookInfo, etc.) into ExtractionGroup.
fn convert_rule_group(src: &Value, group_key: &str) -> Option<ExtractionGroup> {
    let group = src.get(group_key)?;

    let mut fields = HashMap::new();

    // Map Legado field names to Pholix field names
    let field_mappings: &[(&str, &str)] = match group_key {
        "ruleSearch" => &[
            ("bookList", "_list_selector"),
            ("name", "title"),
            ("author", "author"),
            ("bookUrl", "url"),
            ("coverUrl", "cover"),
            ("intro", "description"),
            ("kind", "category"),
        ],
        "ruleBookInfo" => &[
            ("name", "title"),
            ("author", "author"),
            ("coverUrl", "cover"),
            ("intro", "description"),
            ("kind", "category"),
        ],
        "ruleToc" => &[
            ("chapterList", "_list_selector"),
            ("chapterName", "title"),
            ("chapterUrl", "url"),
        ],
        "ruleContent" => &[("content", "content")],
        "ruleExplore" => &[
            ("bookList", "_list_selector"),
            ("name", "title"),
            ("author", "author"),
            ("bookUrl", "url"),
            ("coverUrl", "cover"),
            ("intro", "description"),
        ],
        _ => return None,
    };

    let mut list_selector = None;

    for (legado_key, pholix_key) in field_mappings {
        if let Some(val) = group.get(legado_key).and_then(|v| v.as_str()) {
            if !val.is_empty() {
                let converted = convert_legado_selector(val);
                if *pholix_key == "_list_selector" {
                    list_selector = Some(converted);
                } else {
                    fields.insert(
                        pholix_key.to_string(),
                        ExtractionRule {
                            selector: converted,
                            attr: None,
                            filter: None,
                            default: None,
                        },
                    );
                }
            }
        }
    }

    if fields.is_empty() && list_selector.is_none() {
        return None;
    }

    Some(ExtractionGroup {
        list_selector,
        fields,
    })
}

/// Convert Legado selector syntax to Pholix selector syntax.
fn convert_legado_selector(sel: &str) -> String {
    let trimmed = sel.trim();

    // @css: → css:
    if let Some(rest) = trimmed.strip_prefix("@css:") {
        return format!("css:{}", rest);
    }
    // @XPath: or // → xpath:
    if let Some(rest) = trimmed.strip_prefix("@XPath:") {
        return format!("xpath:{}", rest);
    }
    if trimmed.starts_with("//") {
        return format!("xpath:{}", trimmed);
    }
    // @json: or $. → jsonpath:
    if let Some(rest) = trimmed.strip_prefix("@json:") {
        return format!("jsonpath:{}", rest);
    }
    if trimmed.starts_with("$.") {
        return format!("jsonpath:{}", trimmed);
    }
    // @js: → keep as script (handled separately)
    if trimmed.starts_with("@js:") {
        return trimmed.to_string();
    }
    // Handle ##regex##replacement (sanitization syntax)
    if trimmed.contains("##") {
        let parts: Vec<&str> = trimmed.splitn(2, "##").collect();
        if parts.len() == 2 {
            let selector = convert_legado_selector(parts[0]);
            return format!("{}|regex_replace:{}->", selector, parts[1]);
        }
    }

    // Default: treat as JSOUP Default syntax, convert to CSS approximation
    convert_jsoup_to_css(trimmed)
}

/// Best-effort conversion of JSOUP Default syntax to CSS.
fn convert_jsoup_to_css(jsoup: &str) -> String {
    // Simple cases: class.name@tag → css:.name tag
    // This is a simplified converter for the most common patterns
    let parts: Vec<&str> = jsoup.split('@').collect();

    if parts.is_empty() {
        return format!("css:{}", jsoup);
    }

    let mut css_parts = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        if i == parts.len() - 1 {
            // Last part is often the extraction target (text, attr, etc.)
            if *part == "text" || *part == "href" || *part == "src" || *part == "content" {
                // This is an attribute/text extraction, not a selector part
                continue;
            }
        }
        if part.contains('.') {
            let sub_parts: Vec<&str> = part.splitn(2, '.').collect();
            if sub_parts.len() == 2 {
                css_parts.push(format!("{}.{}", sub_parts[0], sub_parts[1]));
            } else {
                css_parts.push(part.to_string());
            }
        } else if !part.is_empty() {
            css_parts.push(part.to_string());
        }
    }

    let selector = css_parts.join(" ");
    if selector.is_empty() {
        format!("css:{}", jsoup)
    } else {
        format!("css:{}", selector)
    }
}

/// Convert Legado URL template to Pholix template syntax.
fn convert_legado_url_template(url: &str, base_url: &str) -> String {
    let mut result = url.to_string();

    // Replace Legado template variables
    result = result.replace("{{key}}", "{{keyword}}");
    result = result.replace("{{page}}", "{{page}}");
    result = result.replace("searchKey", "{{keyword}}");
    result = result.replace("searchPage", "{{page}}");

    // If relative URL, prepend base_url
    if !result.starts_with("http") {
        result = format!("{}{}", base_url.trim_end_matches('/'), if result.starts_with('/') { "" } else { "/" }).to_string() + &result;
    }

    result
}

fn extract_headers(src: &Value) -> Option<HashMap<String, String>> {
    let header_str = src.get("header")?.as_str()?;
    let header_json: Value = serde_json::from_str(header_str).ok()?;
    let obj = header_json.as_object()?;

    let mut headers = HashMap::new();
    for (k, v) in obj {
        if let Some(val) = v.as_str() {
            headers.insert(k.clone(), val.to_string());
        }
    }

    if headers.is_empty() {
        None
    } else {
        Some(headers)
    }
}
