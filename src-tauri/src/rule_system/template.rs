use std::collections::HashMap;

use regex::Regex;

/// Template variable engine for URL and content templates.
/// Supports {{variable}} syntax with built-in and custom variables.
pub struct TemplateEngine {
    variables: HashMap<String, String>,
}

impl TemplateEngine {
    pub fn new() -> Self {
        Self {
            variables: HashMap::new(),
        }
    }

    pub fn set(&mut self, key: &str, value: &str) -> &mut Self {
        self.variables.insert(key.to_string(), value.to_string());
        self
    }

    pub fn set_builtins(&mut self, base_url: &str) -> &mut Self {
        self.variables
            .insert("base_url".to_string(), base_url.to_string());
        self.variables.insert(
            "timestamp".to_string(),
            chrono::Utc::now().timestamp().to_string(),
        );
        self
    }

    pub fn render(&self, template: &str) -> String {
        let re = Regex::new(r"\{\{(\w+)\}\}").unwrap();
        re.replace_all(template, |caps: &regex::Captures| {
            let key = &caps[1];
            self.variables
                .get(key)
                .cloned()
                .unwrap_or_else(|| format!("{{{{{}}}}}", key))
        })
        .into_owned()
    }
}

/// Post-processing filters for extraction results.
pub fn apply_filter(value: &str, filter: &str) -> String {
    let mut result = value.to_string();
    for step in filter.split('|') {
        let step = step.trim();
        result = apply_single_filter(&result, step);
    }
    result
}

fn apply_single_filter(value: &str, filter: &str) -> String {
    if filter == "trim" {
        return value.trim().to_string();
    }
    if let Some(rest) = filter.strip_prefix("replace:") {
        if let Some((from, to)) = rest.split_once("->") {
            return value.replace(from.trim(), to.trim());
        }
    }
    if let Some(rest) = filter.strip_prefix("regex_replace:") {
        if let Some((pattern, replacement)) = rest.split_once("->") {
            if let Ok(re) = Regex::new(pattern.trim()) {
                return re.replace_all(value, replacement.trim()).into_owned();
            }
        }
    }
    if let Some(delim) = filter.strip_prefix("split:") {
        return value
            .split(delim)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
    }
    if let Some(delim) = filter.strip_prefix("join:") {
        return value
            .lines()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(delim);
    }
    if let Some(base) = filter.strip_prefix("prepend_base_url:") {
        if !value.starts_with("http://") && !value.starts_with("https://") {
            let base = base.trim_end_matches('/');
            let path = if value.starts_with('/') {
                value.to_string()
            } else {
                format!("/{}", value)
            };
            return format!("{}{}", base, path);
        }
        return value.to_string();
    }
    // Unknown filter, return as-is
    value.to_string()
}
