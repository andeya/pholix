use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Top-level rule definition.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub source: RuleSource,
    pub fetch: FetchConfig,
    #[serde(default)]
    pub auth: Option<AuthConfig>,
    pub extraction: ExtractionRuleSet,
    #[serde(default)]
    pub search: Option<SearchConfig>,
    #[serde(default)]
    pub pagination: Option<PaginationConfig>,
    #[serde(default)]
    pub script: Option<ScriptConfig>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub impl_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleSource {
    pub name: String,
    pub base_url: String,
    pub content_type: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub origin_format: Option<String>,
    #[serde(default)]
    pub categories: Option<Vec<String>>,
    #[serde(default)]
    pub tabs: Option<Vec<Tab>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tab {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FetchConfig {
    #[serde(default = "default_fetch_method")]
    pub method: String,
    #[serde(default)]
    pub headers: Option<HashMap<String, String>>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub encoding: Option<String>,
    #[serde(default)]
    pub timeout: Option<u64>,
    #[serde(default)]
    pub cookies: Option<String>,
}

fn default_fetch_method() -> String {
    "hybrid".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthConfig {
    #[serde(default)]
    pub login_required: bool,
    #[serde(default)]
    pub login_url: Option<String>,
    #[serde(default)]
    pub captcha_detect: Option<String>,
    #[serde(default)]
    pub login_detect: Option<String>,
    #[serde(default)]
    pub auth_complete_detect: Option<AuthCompleteDetect>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthCompleteDetect {
    pub method: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractionRuleSet {
    #[serde(default)]
    pub browse_url: Option<String>,
    #[serde(default)]
    pub detail_url: Option<String>,
    #[serde(default)]
    pub browse: Option<ExtractionGroup>,
    #[serde(default)]
    pub detail: Option<ExtractionGroup>,
    #[serde(default)]
    pub search: Option<ExtractionGroup>,
    #[serde(default)]
    pub chapters: Option<ExtractionGroup>,
    #[serde(default)]
    pub content: Option<ExtractionGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractionGroup {
    #[serde(default)]
    pub list_selector: Option<String>,
    #[serde(default)]
    pub fields: HashMap<String, ExtractionRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractionRule {
    pub selector: String,
    #[serde(default)]
    pub attr: Option<String>,
    #[serde(default)]
    pub filter: Option<String>,
    #[serde(default)]
    pub default: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchConfig {
    pub url_template: String,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub charset: Option<String>,
    #[serde(default)]
    pub headers: Option<HashMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaginationConfig {
    #[serde(default)]
    pub next_selector: Option<String>,
    #[serde(default)]
    pub page_param: Option<String>,
    #[serde(default)]
    pub max_pages: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptConfig {
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub inline: Option<String>,
    #[serde(default)]
    pub spider_ext: Option<String>,
    #[serde(default)]
    pub spider_class: Option<String>,
}

/// Summary for rule list display.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleSummary {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub content_type: String,
    pub origin_format: Option<String>,
    pub enabled: bool,
    pub group: Option<String>,
    pub has_search: bool,
    #[serde(default = "default_health_status")]
    pub health_status: String,
    #[serde(default)]
    pub health_checked_at: Option<String>,
}

fn default_health_status() -> String {
    "unknown".to_string()
}
