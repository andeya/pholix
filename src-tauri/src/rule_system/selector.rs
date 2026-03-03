use regex::Regex;
use scraper::{Html, Selector as CssSelector};
use tracing::debug;

use crate::error::AppError;

/// Unified selector that dispatches to CSS, XPath, JSONPath, or Regex extractors.
#[derive(Debug, Clone)]
pub enum Selector {
    Css(String),
    XPath(String),
    JsonPath(String),
    Regex(String),
}

impl Selector {
    /// Parse a raw selector string with prefix routing.
    /// Prefixes: "css:", "xpath:", "jsonpath:", "re:"
    pub fn parse(raw: &str) -> Result<Self, AppError> {
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix("css:") {
            Ok(Self::Css(rest.to_string()))
        } else if let Some(rest) = trimmed.strip_prefix("xpath:") {
            Ok(Self::XPath(rest.to_string()))
        } else if let Some(rest) = trimmed.strip_prefix("jsonpath:") {
            Ok(Self::JsonPath(rest.to_string()))
        } else if let Some(rest) = trimmed.strip_prefix("re:") {
            Ok(Self::Regex(rest.to_string()))
        } else {
            // Default to CSS selector if no prefix
            Ok(Self::Css(trimmed.to_string()))
        }
    }

    /// Extract values from the given content (HTML string or JSON string).
    pub fn extract(&self, content: &str, attr: Option<&str>) -> Result<Vec<String>, AppError> {
        match self {
            Self::Css(sel) => extract_css(content, sel, attr),
            Self::XPath(expr) => extract_xpath(content, expr),
            Self::JsonPath(path) => extract_jsonpath(content, path),
            Self::Regex(pattern) => extract_regex(content, pattern),
        }
    }

    /// Extract a single value (first match).
    pub fn extract_one(&self, content: &str, attr: Option<&str>) -> Result<Option<String>, AppError> {
        let results = self.extract(content, attr)?;
        Ok(results.into_iter().next())
    }
}

fn extract_css(html: &str, selector: &str, attr: Option<&str>) -> Result<Vec<String>, AppError> {
    let document = Html::parse_document(html);
    let css_sel = CssSelector::parse(selector)
        .map_err(|e| AppError::Parse(format!("Invalid CSS selector '{}': {}", selector, e)))?;

    let results: Vec<String> = document
        .select(&css_sel)
        .map(|el| {
            if let Some(a) = attr {
                if a == "text" || a == "innerText" {
                    el.text().collect::<Vec<_>>().join("").trim().to_string()
                } else if a == "html" || a == "innerHTML" {
                    el.inner_html()
                } else if a == "outerHTML" {
                    el.html()
                } else {
                    el.value().attr(a).unwrap_or("").to_string()
                }
            } else {
                el.text().collect::<Vec<_>>().join("").trim().to_string()
            }
        })
        .filter(|s| !s.is_empty())
        .collect();

    debug!(selector, count = results.len(), "CSS extraction");
    Ok(results)
}

fn extract_xpath(xml: &str, expr: &str) -> Result<Vec<String>, AppError> {
    use sxd_document::parser;
    use sxd_xpath::{Context, Factory, Value};

    let package = parser::parse(xml).map_err(|e| {
        // Fallback: try as HTML by wrapping
        AppError::Parse(format!("XPath parse error: {:?}", e))
    })?;
    let document = package.as_document();

    let factory = Factory::new();
    let xpath = factory
        .build(expr)
        .map_err(|e| AppError::Parse(format!("Invalid XPath '{}': {:?}", expr, e)))?
        .ok_or_else(|| AppError::Parse(format!("Empty XPath expression: {}", expr)))?;

    let context = Context::new();
    let value = xpath
        .evaluate(&context, document.root())
        .map_err(|e| AppError::Parse(format!("XPath evaluation error: {:?}", e)))?;

    let results = match value {
        Value::Nodeset(nodes) => nodes
            .iter()
            .map(|n| n.string_value())
            .filter(|s| !s.is_empty())
            .collect(),
        Value::String(s) => vec![s],
        Value::Number(n) => vec![n.to_string()],
        Value::Boolean(b) => vec![b.to_string()],
    };

    debug!(expr, count = results.len(), "XPath extraction");
    Ok(results)
}

fn content_type_hint(content: &str) -> &'static str {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return "empty response";
    }
    if trimmed.starts_with("<!DOCTYPE") || trimmed.starts_with("<!doctype")
        || trimmed.starts_with("<html") || trimmed.starts_with("<HTML")
    {
        return "HTML page";
    }
    if trimmed.starts_with("<?xml") || trimmed.starts_with("<rss") {
        return "XML/RSS document";
    }
    if trimmed.starts_with('<') {
        return "XML/HTML content";
    }
    "unknown format"
}

fn content_preview(content: &str, max_len: usize) -> String {
    let trimmed = content.trim();
    if trimmed.len() <= max_len {
        trimmed.to_string()
    } else {
        format!("{}...", &trimmed[..trimmed.floor_char_boundary(max_len)])
    }
}

fn extract_jsonpath(json_str: &str, path: &str) -> Result<Vec<String>, AppError> {
    let value: serde_json::Value = serde_json::from_str(json_str).map_err(|e| {
        let hint = content_type_hint(json_str);
        let preview = content_preview(json_str, 200);
        if hint == "unknown format" {
            AppError::Parse(format!(
                "Response is not valid JSON (jsonpath selector '{path}' requires JSON). \
                 Parse detail: {e}. Response preview: [{preview}]"
            ))
        } else {
            AppError::Parse(format!(
                "Response is {hint}, not JSON (jsonpath selector '{path}' requires JSON). \
                 The data source may be down or the URL is incorrect. \
                 Response preview: [{preview}]"
            ))
        }
    })?;

    let jp = serde_json_path::JsonPath::parse(path)
        .map_err(|e| AppError::Parse(format!("Invalid JSONPath '{}': {}", path, e)))?;

    let nodes = jp.query(&value);
    let results: Vec<String> = nodes
        .iter()
        .map(|v| match v {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .filter(|s| !s.is_empty())
        .collect();

    debug!(path, count = results.len(), "JSONPath extraction");
    Ok(results)
}

fn extract_regex(content: &str, pattern: &str) -> Result<Vec<String>, AppError> {
    let re = Regex::new(pattern)
        .map_err(|e| AppError::Parse(format!("Invalid regex '{}': {}", pattern, e)))?;

    let results: Vec<String> = re
        .captures_iter(content)
        .map(|cap| {
            // Prefer named group "value", then group 1, then full match
            cap.name("value")
                .or_else(|| cap.get(1))
                .or_else(|| cap.get(0))
                .map(|m| m.as_str())
                .unwrap_or("")
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .collect();

    debug!(pattern, count = results.len(), "Regex extraction");
    Ok(results)
}
