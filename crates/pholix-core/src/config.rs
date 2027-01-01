//! 点播配置的纯解析层。
//!
//! 不依赖网络、数据库和 Android 全局状态的部分：
//! 校验 `msg`/`urls`，解析 sites/parses/flags/ads/hosts/rules/headers/proxy/doh，
//! 并按 key/name 去重；`Rule` 可预编译为正则匹配器供嗅探复用。
//! `assets:`/`proxy:`/`file:` 的地址改写与远程子配置展开属于平台宿主阶段。

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::model::{Parse, Site};

/// 配置里单个子配置地址（`urls` 字段）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Depot {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
}

/// 顶层配置的两种形态：普通点播配置或 depot 列表。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ConfigDocument {
    /// `{"urls": [...]}`：按顺序加载子配置。
    Depot(Vec<Depot>),
    /// 普通点播配置。
    Vod(Box<VodConfig>),
}

/// 解析后的点播配置。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VodConfig {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<Site>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parses: Vec<Parse>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ads: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Header>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub proxy: Vec<Proxy>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub doh: Vec<Doh>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub spider: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub wallpaper: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub logo: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub notice: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub danmaku: String,
    #[serde(skip_serializing_if = "ServiceConfig::is_empty")]
    pub service: ServiceConfig,
}

/// 配置下发的字幕站密钥与翻译服务默认值。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ServiceConfig {
    #[serde(rename = "subtitle", skip_serializing_if = "BTreeMap::is_empty")]
    pub subtitle_tokens: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "TranslationServiceConfig::is_empty")]
    pub translation: TranslationServiceConfig,
}

impl ServiceConfig {
    /// 解析 `service` 字段；非对象返回空配置。
    ///
    /// 字幕密钥与翻译服务名统一转大写并去空白；空密钥、非对象服务项忽略。
    #[must_use]
    pub fn from_value(value: Option<&Value>) -> Self {
        let Some(object) = value.and_then(Value::as_object) else {
            return Self::default();
        };
        let subtitle_tokens = object
            .get("subtitle")
            .and_then(Value::as_object)
            .map(|tokens| {
                tokens
                    .iter()
                    .filter_map(|(name, value)| {
                        let token = value.as_str().map(str::trim).unwrap_or_default();
                        (!token.is_empty()).then(|| (name.to_ascii_uppercase(), token.to_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let translation = object
            .get("translation")
            .and_then(Value::as_object)
            .map(|groups| TranslationServiceConfig {
                subtitle: groups
                    .get("subtitle")
                    .and_then(TranslationGroup::from_value)
                    .unwrap_or_default(),
                audio: groups
                    .get("audio")
                    .and_then(TranslationGroup::from_value)
                    .unwrap_or_default(),
            })
            .unwrap_or_default();
        Self {
            subtitle_tokens,
            translation,
        }
    }

    /// 是否没有任何配置。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.subtitle_tokens.is_empty() && self.translation.is_empty()
    }
}

impl<'de> Deserialize<'de> for ServiceConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        Ok(Self::from_value(Some(&value)))
    }
}

/// 字幕与音频翻译的默认分组。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TranslationServiceConfig {
    #[serde(skip_serializing_if = "TranslationGroup::is_empty")]
    pub subtitle: TranslationGroup,
    #[serde(skip_serializing_if = "TranslationGroup::is_empty")]
    pub audio: TranslationGroup,
}

impl TranslationServiceConfig {
    /// 是否没有字幕/音频翻译分组。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.subtitle.is_empty() && self.audio.is_empty()
    }
}

/// 目标语言、服务优先级与各服务默认配置。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TranslationGroup {
    #[serde(rename = "targetLanguage", skip_serializing_if = "String::is_empty")]
    pub target_language: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub priority: Vec<String>,
    #[serde(flatten)]
    pub providers: BTreeMap<String, TranslationProvider>,
}

impl TranslationGroup {
    fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let target_language = object
            .get("targetLanguage")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        let priority = object
            .get("priority")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_ascii_uppercase)
                    .collect()
            })
            .unwrap_or_default();
        let providers = object
            .iter()
            .filter(|(name, _)| name.as_str() != "targetLanguage" && name.as_str() != "priority")
            .filter_map(|(name, value)| {
                let provider = TranslationProvider::from_value(value)?;
                Some((name.to_ascii_uppercase(), provider))
            })
            .collect();
        Some(Self {
            target_language,
            priority,
            providers,
        })
    }

    /// 是否没有任何字段。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.target_language.is_empty() && self.priority.is_empty() && self.providers.is_empty()
    }
}

/// 单个翻译服务的默认地址/密钥/模型。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct TranslationProvider {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(rename = "accountId", skip_serializing_if = "String::is_empty")]
    pub account_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(rename = "customVocabulary", skip_serializing_if = "Vec::is_empty")]
    pub custom_vocabulary: Vec<String>,
}

impl TranslationProvider {
    fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let text = |name: &str| {
            object
                .get(name)
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default()
                .to_owned()
        };
        let mut custom_vocabulary: Vec<String> = Vec::new();
        if let Some(items) = object.get("customVocabulary").and_then(Value::as_array) {
            for item in items.iter().filter_map(Value::as_str) {
                let term = item.trim();
                if !term.is_empty()
                    && custom_vocabulary.len() < 1000
                    && !custom_vocabulary.iter().any(|existing| existing == term)
                {
                    custom_vocabulary.push(term.to_owned());
                }
            }
        }
        Some(Self {
            key: text("key"),
            endpoint: text("endpoint"),
            account_id: text("accountId"),
            model: text("model"),
            custom_vocabulary,
        })
    }
}

/// 按 host 注入的请求头。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Header {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header: Option<Value>,
}

/// 按 host 选择的代理。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Proxy {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<String>,
}

/// 指定 DoH 端点与可选固定 IP。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Doh {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ips: Vec<String>,
}

impl PartialEq for Doh {
    /// 只看 `url`。
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url
    }
}

impl Eq for Doh {}

/// 按 host 选择的嗅探规则。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub regex: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub script: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub click: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
}

impl PartialEq for Rule {
    /// 只看名字。
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl Eq for Rule {}

impl Rule {
    /// 编译一次正则，供按 URL 反复匹配的嗅探使用。
    #[must_use]
    pub fn compile(&self) -> CompiledRule {
        CompiledRule {
            hosts: self
                .hosts
                .iter()
                .map(|item| Matcher::new(item, true))
                .collect(),
            regex: self
                .regex
                .iter()
                .map(|item| Matcher::new(item, false))
                .collect(),
            exclude: self
                .exclude
                .iter()
                .map(|item| Matcher::new(item, false))
                .collect(),
        }
    }
}

/// 预编译的 [`Rule`]；无效正则被忽略，与只打日志的行为一致。
#[derive(Debug, Clone, Default)]
pub struct CompiledRule {
    hosts: Vec<Matcher>,
    regex: Vec<Matcher>,
    exclude: Vec<Matcher>,
}

impl CompiledRule {
    /// 先做子串包含，再做整串正则匹配。
    #[must_use]
    pub fn matches_host(&self, text: &str) -> bool {
        self.hosts.iter().any(|matcher| matcher.is_match(text))
    }

    /// 是否命中排除项。
    #[must_use]
    pub fn excludes(&self, url: &str) -> bool {
        self.exclude.iter().any(|matcher| matcher.is_match(url))
    }

    /// 是否命中嗅探规则。
    #[must_use]
    pub fn matches(&self, url: &str) -> bool {
        self.regex.iter().any(|matcher| matcher.is_match(url))
    }
}

#[derive(Debug, Clone, Default)]
struct Matcher {
    literal: String,
    pattern: Option<Regex>,
}

impl Matcher {
    fn new(expression: &str, anchored: bool) -> Self {
        let source = if anchored {
            format!("^(?:{expression})$")
        } else {
            expression.to_owned()
        };
        Self {
            literal: expression.to_owned(),
            pattern: Regex::new(&source).ok(),
        }
    }

    fn is_match(&self, text: &str) -> bool {
        text.contains(&self.literal)
            || self
                .pattern
                .as_ref()
                .is_some_and(|pattern| pattern.is_match(text))
    }
}

/// 配置解析失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// 顶层不是 JSON 对象。
    NotObject,
    /// 配置自带 `msg` 时视为加载失败。
    Message(String),
    /// `urls` 为空。
    EmptyDepot,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotObject => f.write_str("config must be a JSON object"),
            Self::Message(msg) => write!(f, "config error: {msg}"),
            Self::EmptyDepot => f.write_str("config urls is empty"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// 解析配置 JSON 文本。
///
/// 生态配置普遍带 `//`、`/* */` 注释与尾逗号（TVBox 的解析器也按宽松模式读），
/// 这里先在字符串字面量之外清掉它们，再交给 `serde_json`。
///
/// # Errors
/// JSON 语法错误返回 `serde_json::Error`；结构不符合约定返回 [`ConfigError`]。
pub fn parse_json(text: &str) -> Result<ConfigDocument, Box<dyn std::error::Error + Send + Sync>> {
    parse_json_with_base(text, "")
}

/// 把下载到的配置正文还原成 JSON 文本（图片伪装 / AES / base64）。
pub use crate::config_decode::decode_body;

/// 解析配置文本，并把相对路径按配置来源地址补全。
///
/// TVBox 生态的 `spider`/`jar`/`api`/`ext` 常写成 `./js/rule.js`、`./jar/all.jar`；
/// `base` 是这份配置下载时使用的 http(s) 地址（本地文件传空串）。
///
/// # Errors
/// 与 [`parse_json`] 相同。
pub fn parse_json_with_base(
    text: &str,
    base: &str,
) -> Result<ConfigDocument, Box<dyn std::error::Error + Send + Sync>> {
    let cleaned = clean_json(text.trim_start_matches('\u{feff}'));
    let value: Value = serde_json::from_str(&cleaned)?;
    let document = parse(&value)?;
    Ok(resolve_document(document, base))
}

/// 把文档里的相对插件地址补全；Depot 的子配置地址由调用方按同一个 `base` 处理。
fn resolve_document(document: ConfigDocument, base: &str) -> ConfigDocument {
    let ConfigDocument::Vod(mut config) = document else {
        return document;
    };
    let resolver = (base.starts_with("http://") || base.starts_with("https://"))
        .then(|| Url::parse(base).ok())
        .flatten();
    config.spider = resolve_reference(&config.spider, resolver.as_ref());
    resolve_sites(&mut config.sites, resolver.as_ref());
    for parse in &mut config.parses {
        parse.url = resolve_reference(&parse.url, resolver.as_ref());
    }
    ConfigDocument::Vod(config)
}

fn resolve_sites(sites: &mut [Site], resolver: Option<&Url>) {
    for site in sites {
        site.api = resolve_reference(&site.api, resolver);
        site.ext = resolve_reference(&site.ext, resolver);
        site.jar = resolve_reference(&site.jar, resolver);
        site.bundle = resolve_reference(&site.bundle, resolver);
    }
}

/// `./js/a.js`、`/lib/x`、`js/a.js` 这类相对引用才补全；URL、`csp_`、`node:` 与内联 JSON 原样保留。
fn resolve_reference(value: &str, resolver: Option<&Url>) -> String {
    let value = value.trim();
    let Some(base) = resolver else {
        return value.to_owned();
    };
    if value.is_empty() || !is_relative_reference(value) {
        return value.to_owned();
    }
    base.join(value)
        .map_or_else(|_| value.to_owned(), |url| url.to_string())
}

fn is_relative_reference(value: &str) -> bool {
    if value.starts_with("http://")
        || value.starts_with("https://")
        || value.starts_with("csp_")
        || value.starts_with("node:")
        || value.contains("://")
    {
        return false;
    }
    if value.starts_with("./") || value.starts_with("../") || value.starts_with('/') {
        return true;
    }
    value.contains('/')
        && !value
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '{' | '}' | '"' | '\'' | ',' | ':'))
}

/// 去掉 JSON 字符串字面量之外的 `//`/`/* */` 注释与尾逗号。
fn clean_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(ch) = chars.next() {
        if in_string {
            if escaped {
                out.push(ch);
                escaped = false;
            } else if ch == '\\' {
                out.push(ch);
                escaped = true;
            } else if ch == '"' {
                out.push(ch);
                in_string = false;
            } else if ch.is_control() {
                // 宽松解析：生态配置把真实换行/制表符直接写进字符串，转义后语义不变。
                match ch {
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    other => out.push_str(&format!("\\u{:04x}", u32::from(other))),
                }
            } else {
                out.push(ch);
            }
            continue;
        }
        match ch {
            '"' => {
                in_string = true;
                out.push(ch);
            }
            '/' => match chars.peek() {
                Some('/') => {
                    chars.next();
                    while let Some(&next) = chars.peek() {
                        if next == '\n' {
                            break;
                        }
                        chars.next();
                    }
                }
                Some('*') => {
                    chars.next();
                    let mut previous = '\0';
                    for next in chars.by_ref() {
                        if previous == '*' && next == '/' {
                            break;
                        }
                        previous = next;
                    }
                }
                _ => out.push('/'),
            },
            _ => out.push(ch),
        }
    }
    drop_trailing_commas(&out)
}

/// 去掉 `}`/`]` 之前的尾逗号（同样跳过字符串字面量）。
fn drop_trailing_commas(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            continue;
        }
        if ch == ',' {
            let mut lookahead = chars.clone();
            while let Some(&next) = lookahead.peek() {
                if next.is_whitespace() {
                    lookahead.next();
                } else {
                    break;
                }
            }
            if matches!(lookahead.peek(), Some('}') | Some(']')) {
                continue;
            }
        }
        out.push(ch);
    }
    out
}

/// 解析已解码的配置值。
///
/// # Errors
/// 顶层非对象返回 [`ConfigError::NotObject`]；`msg` 原样返回；
/// `urls` 为空返回 [`ConfigError::EmptyDepot`]。
pub fn parse(value: &Value) -> Result<ConfigDocument, ConfigError> {
    let object = value.as_object().ok_or(ConfigError::NotObject)?;
    if let Some(msg) = object.get("msg").and_then(Value::as_str) {
        return Err(ConfigError::Message(msg.to_owned()));
    }
    if object.contains_key("urls") {
        let depots = object
            .get("urls")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| serde_json::from_value::<Depot>(item.clone()).ok())
                    .filter(|depot| !depot.url.trim().is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        return if depots.is_empty() {
            Err(ConfigError::EmptyDepot)
        } else {
            Ok(ConfigDocument::Depot(depots))
        };
    }
    Ok(ConfigDocument::Vod(Box::new(VodConfig::from_object(
        object,
    ))))
}

/// 在解析列表前插入的“超级解析”，首个解析器。
pub const SUPER_PARSE_NAME: &str = "超级解析";

impl VodConfig {
    fn from_object(object: &serde_json::Map<String, Value>) -> Self {
        let spider = safe_string(object, "spider");
        let mut sites = object
            .get("sites")
            .map(|value| {
                object_list(value, |item| {
                    serde_json::from_value::<Site>(item.clone()).ok()
                })
            })
            .unwrap_or_default();
        for site in &mut sites {
            if site.jar.is_empty() {
                site.jar.clone_from(&spider);
            }
        }
        dedup_by(&mut sites, |site| site.key.as_str());

        let mut parses = object
            .get("parses")
            .map(|value| {
                object_list(value, |item| {
                    serde_json::from_value::<Parse>(item.clone()).ok()
                })
            })
            .unwrap_or_default();
        dedup_by(&mut parses, |parse| parse.name.as_str());
        if !parses.is_empty() {
            parses.insert(
                0,
                Parse {
                    name: SUPER_PARSE_NAME.to_owned(),
                    kind: Some(4),
                    ..Parse::default()
                },
            );
        }

        Self {
            sites,
            parses,
            flags: string_list(object, "flags"),
            ads: string_list(object, "ads"),
            hosts: string_list(object, "hosts"),
            headers: typed_list(object, "headers"),
            proxy: typed_list(object, "proxy"),
            rules: typed_list(object, "rules"),
            doh: typed_list(object, "doh"),
            spider: spider.clone(),
            wallpaper: safe_string(object, "wallpaper"),
            logo: safe_string(object, "logo"),
            notice: safe_string(object, "notice"),
            danmaku: safe_string(object, "danmaku"),
            service: ServiceConfig::from_value(object.get("service")),
        }
    }

    /// 按既定规则选中首页站点：key 匹配优先，否则第一个。
    pub fn select_site(&mut self, key: &str) -> Option<&Site> {
        Self::select_first(
            &mut self.sites,
            |site| !site.key.is_empty() && site.key == key,
            |site| &mut site.selected,
        )
    }

    /// 按既定规则选中解析器：name 匹配优先，否则第一个。
    pub fn select_parse(&mut self, name: &str) -> Option<&Parse> {
        Self::select_first(
            &mut self.parses,
            |parse| !parse.name.is_empty() && parse.name == name,
            |parse| &mut parse.selected,
        )
    }

    /// 在候选列表里选中命中项，没命中就取第一个；写回 `selected` 标记。
    fn select_first<T>(
        items: &mut [T],
        is_match: impl Fn(&T) -> bool,
        flag: impl Fn(&mut T) -> &mut bool,
    ) -> Option<&T> {
        if items.is_empty() {
            return None;
        }
        let index = items.iter().position(is_match).unwrap_or(0);
        for (current, item) in items.iter_mut().enumerate() {
            *flag(item) = current == index;
        }
        items.get(index)
    }

    /// 只允许数据库中的开关把站点从默认关闭变为开启。
    pub fn sync_site_flags(&mut self, overrides: &[Site]) {
        for site in &mut self.sites {
            let Some(saved) = overrides.iter().find(|saved| saved.key == site.key) else {
                continue;
            };
            if site.changeable.unwrap_or(0) != 0 {
                site.changeable = Some(saved.changeable.unwrap_or(0).max(1));
            }
            if site.searchable.unwrap_or(0) != 0 {
                site.searchable = Some(saved.searchable.unwrap_or(0).max(1));
            }
        }
    }
}

fn safe_string(object: &serde_json::Map<String, Value>, key: &str) -> String {
    match object.get(key) {
        Some(Value::String(text)) => text.trim().to_owned(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn string_list(object: &serde_json::Map<String, Value>, key: &str) -> Vec<String> {
    let Some(value) = object.get(key) else {
        return Vec::new();
    };
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

pub fn typed_list<T: serde::de::DeserializeOwned>(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Vec<T> {
    match object.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| serde_json::from_value(item.clone()).ok())
            .collect(),
        Some(Value::Object(_)) => serde_json::from_value(object[key].clone())
            .ok()
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

fn object_list<T>(value: &Value, parse: impl Fn(&Value) -> Option<T>) -> Vec<T> {
    match value {
        Value::Array(items) => items.iter().filter_map(parse).collect(),
        Value::Object(_) => parse(value).into_iter().collect(),
        _ => Vec::new(),
    }
}

fn dedup_by<T>(items: &mut Vec<T>, key: impl Fn(&T) -> &str) {
    let mut seen = HashSet::new();
    items.retain(|item| seen.insert(key(item).to_owned()));
}

/// 把 node 运行时 `GET /config` 返回的
/// `{video: {sites: [...]}}`（或包在 `data` 里）映射成普通点播配置。
///
/// 规则保持一致：跳过 `enable` 为 `false`/`0`/`"false"`/`"0"` 的站点；站点的路由取
/// `api` 去掉 scheme/host 后的路径（没有 `api` 时用 `key` 去掉 `nodejs_` 前缀拼成
/// `/spider/<key>/<type>`）；映射后的站点一律 `type = 3`、`api = "node:<route>"`，其余字段原样保留。
///
/// # Errors
/// `/config` 不是 JSON、缺少 `video` 对象，或映射后的 `video` 不能反序列化为 [`VodConfig`]。
pub fn transform_node_config(json: &str) -> Result<VodConfig, String> {
    let mut root: Value =
        serde_json::from_str(json).map_err(|error| format!("Node /config 解析失败：{error}"))?;
    if let Some(data) = root.get("data").filter(|value| value.is_object()) {
        root = data.clone();
    }
    let Some(video) = root.get_mut("video").and_then(Value::as_object_mut) else {
        return Err("Node /config 缺少 video 对象".to_owned());
    };
    let sites = video
        .get("sites")
        .and_then(Value::as_array)
        .map(|sites| sites.iter().filter_map(map_node_site).collect::<Vec<_>>())
        .unwrap_or_default();
    video.insert("sites".to_owned(), Value::Array(sites));
    let video = Value::Object(video.clone());
    serde_json::from_value(video).map_err(|error| format!("Node /config 站点解析失败：{error}"))
}

fn map_node_site(element: &Value) -> Option<Value> {
    let site = element.as_object()?;
    if !node_site_enabled(site.get("enable")) {
        return None;
    }
    let route = node_site_route(site)?;
    let mut mapped = site.clone();
    mapped.insert("type".to_owned(), Value::from(3));
    mapped.insert("api".to_owned(), Value::from(format!("node:{route}")));
    Some(Value::Object(mapped))
}

fn node_site_enabled(enabled: Option<&Value>) -> bool {
    match enabled {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_i64().unwrap_or(1) != 0,
        Some(Value::String(text)) => !text.eq_ignore_ascii_case("false") && text != "0",
        _ => true,
    }
}

fn node_site_route(site: &serde_json::Map<String, Value>) -> Option<String> {
    let api = node_safe_string(site.get("api"));
    if !api.is_empty() {
        let route = match api.find("://") {
            Some(scheme) => {
                let rest = &api[scheme + 3..];
                match rest.find('/') {
                    Some(slash) => rest[slash..].to_owned(),
                    None => "/".to_owned(),
                }
            }
            None => api,
        };
        return Some(if route.starts_with('/') {
            route
        } else {
            format!("/{route}")
        });
    }
    let key = node_safe_string(site.get("key"));
    let key = key.strip_prefix("nodejs_").unwrap_or(&key);
    if key.is_empty() {
        return None;
    }
    let kind = site.get("type").and_then(Value::as_i64).unwrap_or(3);
    Some(format!("/spider/{key}/{kind}"))
}

/// 标量转字符串并去空白，非标量返回空串。
fn node_safe_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.trim().to_owned(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use serde_json::json;

    use super::*;

    #[test]
    fn site_ext_accepts_json_objects_and_keeps_strings() {
        let value: Value = serde_json::from_str(
            r#"{
                "sites": [
                    {"key": "a", "name": "A", "type": 3, "api": "csp_AppRJ", "ext": {"url": "http://x"}},
                    {"key": "b", "name": "B", "type": 1, "api": "http://b/", "ext": "plain"}
                ]
            }"#,
        )
        .unwrap();
        let ConfigDocument::Vod(config) = parse(&value).unwrap() else {
            panic!("expected vod config");
        };
        assert_eq!(config.sites.len(), 2);
        assert_eq!(config.sites[0].ext, r#"{"url":"http://x"}"#);
        assert_eq!(config.sites[1].ext, "plain");
    }

    #[test]
    fn parses_raw_control_characters_inside_strings() {
        let text = "{\n  \"notice\": \"第一行\n第二行\",\n  \"sites\": [{\"api\": \"http://a\", \"name\": \"A\"}]\n}";
        let ConfigDocument::Vod(config) = parse_json(text).expect("lenient notice parses") else {
            panic!("expected a vod config");
        };
        assert_eq!(config.notice, "第一行\n第二行");
        assert_eq!(config.sites.len(), 1);
    }

    #[test]
    fn relative_plugin_paths_resolve_against_the_config_url() {
        let text = r#"{
            "spider": "./jar/all.jar;md5;abc",
            "sites": [
                {"key": "j", "name": "J", "type": 3, "api": "./js/rule.js", "ext": "./js/rule.json"},
                {"key": "p", "name": "P", "type": 3, "api": "py/rule.py"},
                {"key": "c", "name": "C", "type": 3, "api": "csp_Demo"},
                {"key": "e", "name": "E", "type": 3, "api": "./js/x.js",
                 "ext": "{\"url\":\"https://a.example\"}"}
            ]
        }"#;
        let ConfigDocument::Vod(config) =
            parse_json_with_base(text, "https://cfg.example/tvbox/a/config.json")
                .expect("config parses")
        else {
            panic!("expected a vod config");
        };
        assert_eq!(
            config.spider,
            "https://cfg.example/tvbox/a/jar/all.jar;md5;abc"
        );
        assert_eq!(
            config.sites[0].api, "https://cfg.example/tvbox/a/js/rule.js",
            "spider 的 jar 也按 base 继承"
        );
        assert_eq!(config.sites[0].jar, config.spider);
        assert_eq!(
            config.sites[1].api, "https://cfg.example/tvbox/a/py/rule.py",
            "不带 ./ 的相对路径同样补全"
        );
        assert_eq!(config.sites[2].api, "csp_Demo");
        assert_eq!(
            config.sites[3].ext, "{\"url\":\"https://a.example\"}",
            "内联 JSON ext 不能被当成相对路径"
        );
    }

    #[test]
    fn parses_commented_and_trailing_comma_configs() {
        let text = r#"
        // 生态配置常在第一行放注释
        {
            "spider": "https://example.com/./a.jar;md5;abc", /* 行内块注释 */
            "sites": [
                {"key": "a", "name": "A", "api": "http://a.example/api.php",},
                {"key": "b", "name": "B", "api": "https://b.example/x//y"},
            ],
        }
        "#;
        let ConfigDocument::Vod(config) = parse_json(text).expect("lenient config parses") else {
            panic!("expected a vod config");
        };
        assert_eq!(config.spider, "https://example.com/./a.jar;md5;abc");
        assert_eq!(config.sites.len(), 2);
        assert_eq!(config.sites[0].api, "http://a.example/api.php");
        assert_eq!(
            config.sites[1].api, "https://b.example/x//y",
            "字符串里的 // 不能被当注释"
        );
    }

    #[test]
    fn parses_service_subtitle_tokens_and_translation_defaults() {
        let value: Value = serde_json::from_str(
            r#"{
                "sites": [],
                "service": {
                    "subtitle": {"assrt": " tok ", "subdl": "  ", "openSubtitles": " key "},
                    "translation": {
                        "subtitle": {
                            "targetLanguage": " en ",
                            "priority": ["openai", "myMemory", "OPENAI", " "],
                            "openAI": {
                                "key": " k ",
                                "endpoint": " u ",
                                "accountId": " acc ",
                                "model": " m ",
                                "customVocabulary": [" a ", "b", "a", "", 7]
                            },
                            "gemini": {"endpoint": "https://g"},
                            "broken": "x"
                        },
                        "audio": {"priority": ["deepl"]}
                    }
                }
            }"#,
        )
        .unwrap();
        let ConfigDocument::Vod(config) = parse(&value).unwrap() else {
            panic!("expected vod config");
        };
        let service = &config.service;
        assert_eq!(service.subtitle_tokens.get("ASSRT").unwrap(), "tok");
        assert_eq!(service.subtitle_tokens.get("OPENSUBTITLES").unwrap(), "key");
        assert!(!service.subtitle_tokens.contains_key("SUBDL"));
        let group = &service.translation.subtitle;
        assert_eq!(group.target_language, "en");
        assert_eq!(group.priority, ["OPENAI", "MYMEMORY", "OPENAI"]);
        assert_eq!(group.providers.len(), 2);
        let openai = group.providers.get("OPENAI").unwrap();
        assert_eq!(openai.key, "k");
        assert_eq!(openai.endpoint, "u");
        assert_eq!(openai.account_id, "acc");
        assert_eq!(openai.model, "m");
        assert_eq!(openai.custom_vocabulary, ["a", "b"]);
        assert_eq!(group.providers.get("GEMINI").unwrap().endpoint, "https://g");
        assert_eq!(service.translation.audio.priority, ["DEEPL"]);

        let encoded = serde_json::to_string(&config).unwrap();
        let round_trip: VodConfig = serde_json::from_str(&encoded).unwrap();
        assert_eq!(round_trip.service, config.service);
    }

    #[test]
    fn missing_or_invalid_service_defaults_to_empty() {
        let value: Value = serde_json::from_str(r#"{"sites":[],"service":[]}"#).unwrap();
        let ConfigDocument::Vod(config) = parse(&value).unwrap() else {
            panic!("expected vod config");
        };
        assert!(config.service.is_empty());
    }

    #[test]
    fn vod_config_dedups_sites_by_key_and_defaults_jar() {
        let ConfigDocument::Vod(config) = parse(&json!({
            "spider": "https://spider.example/all.jar",
            "sites": [
                {"key": "a", "name": "A"},
                {"key": "a", "name": "A2"},
                {"key": "b", "name": "B", "jar": "https://spider.example/b.jar"},
                {"name": "missing key"}
            ]
        }))
        .unwrap() else {
            panic!("expected vod config");
        };
        assert_eq!(config.sites.len(), 3);
        assert_eq!(config.sites[0].name, "A");
        assert_eq!(config.sites[0].jar, "https://spider.example/all.jar");
        assert_eq!(config.sites[1].jar, "https://spider.example/b.jar");
        assert_eq!(config.sites[2].key, "");
        assert_eq!(config.sites[2].jar, "https://spider.example/all.jar");
    }

    #[test]
    fn parses_get_super_first_and_dedup_by_name() {
        let ConfigDocument::Vod(config) = parse(&json!({
            "parses": [
                {"name": "Json", "type": 0, "url": "https://p.example/j"},
                {"name": "Json", "type": 1, "url": "https://p.example/other"},
                {"name": "Web", "type": 1, "url": "https://p.example/w"}
            ]
        }))
        .unwrap() else {
            panic!("expected vod config");
        };
        assert_eq!(config.parses.len(), 3);
        assert_eq!(config.parses[0].name, SUPER_PARSE_NAME);
        assert_eq!(config.parses[0].kind, Some(4));
        assert_eq!(config.parses[1].url, "https://p.example/j");
        assert_eq!(config.parses[2].name, "Web");
    }

    #[test]
    fn depot_config_is_detected() {
        let ConfigDocument::Depot(depots) = parse(&json!({
            "urls": [
                {"url": "https://a.example/config", "name": "A"},
                {"url": "  ", "name": "ignored"}
            ]
        }))
        .unwrap() else {
            panic!("expected depot config");
        };
        assert_eq!(depots.len(), 1);
        assert_eq!(depots[0].url, "https://a.example/config");
    }

    #[test]
    fn type4_site_without_ext_parses() {
        let doc = parse_json(
            r#"{"sites":[{"key":"mock","name":"本地测试站","type":4,"api":"http://10.0.2.2:8899/api.php","categories":["电影"]}]}"#,
        )
        .unwrap();
        let ConfigDocument::Vod(config) = doc else {
            panic!("expected vod config");
        };
        assert_eq!(config.sites.len(), 1);
        assert_eq!(config.sites[0].kind, Some(4));
    }

    #[test]
    fn msg_and_empty_depot_are_errors() {
        assert_eq!(
            parse(&json!({"msg": "maintenance"})),
            Err(ConfigError::Message("maintenance".to_owned()))
        );
        assert_eq!(parse(&json!({"urls": []})), Err(ConfigError::EmptyDepot));
        assert_eq!(parse(&json!([])), Err(ConfigError::NotObject));
    }

    #[test]
    fn selection_falls_back_to_first_and_is_exclusive() {
        let ConfigDocument::Vod(mut config) = parse(&json!({
            "sites": [{"key": "a", "name": "A"}, {"key": "b", "name": "B"}],
            "parses": [{"name": "Json", "type": 0}, {"name": "Web", "type": 1}]
        }))
        .unwrap() else {
            panic!("expected vod config");
        };
        assert_eq!(
            config.select_site("missing").map(|site| site.key.as_str()),
            Some("a")
        );
        assert_eq!(
            config.select_site("b").map(|site| site.key.as_str()),
            Some("b")
        );
        assert_eq!(config.sites.iter().filter(|site| site.selected).count(), 1);

        assert_eq!(
            config.select_parse("Web").map(|parse| parse.name.as_str()),
            Some("Web")
        );
        assert_eq!(
            config.parses.iter().filter(|parse| parse.selected).count(),
            1
        );
    }

    #[test]
    fn typed_network_lists_round_trip_and_tolerate_single_objects() {
        let ConfigDocument::Vod(config) = parse(&json!({
            "headers": [{"host": "a.example", "header": {"Referer": "https://a"}}],
            "proxy": {"name": "p", "hosts": ["b.example"], "urls": ["http://127.0.0.1:7890"]},
            "rules": [{"name": "sniff", "hosts": ["c.example"], "regex": ["m3u8"], "exclude": ["ads"], "script": ["//x"], "click": ["//y"]}],
            "doh": [{"name": "cloudflare", "url": "https://cloudflare-dns.com/dns-query", "ips": ["1.1.1.1"]}]
        }))
        .unwrap() else {
            panic!("expected vod config");
        };
        assert_eq!(config.headers.len(), 1);
        assert_eq!(config.headers[0].host, "a.example");
        assert_eq!(config.proxy[0].hosts, ["b.example"]);
        assert_eq!(config.rules[0].name, "sniff");
        assert_eq!(config.doh[0].ips, ["1.1.1.1"]);
        let encoded = serde_json::to_string(&config).unwrap();
        let decoded: VodConfig = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, *config);
    }

    #[test]
    fn compiled_rule_matches_hosts_with_contains_or_full_regex() {
        let rule = Rule {
            name: "r".into(),
            hosts: vec![
                "video.example".into(),
                r".*cdn\d+\.example.*".into(),
                "(".into(),
            ],
            regex: vec![r"\.m3u8(\?|$)".into()],
            exclude: vec!["/ad/".into()],
            ..Rule::default()
        };
        let compiled = rule.compile();
        assert!(compiled.matches_host("https://video.example/a"));
        assert!(compiled.matches_host("https://cdn12.example/a"));
        // 先做子串包含，后缀伪装也会命中。
        assert!(compiled.matches_host("https://video.example.evil/a"));
        assert!(compiled.matches_host("https://x/(/a"));
        assert!(compiled.matches("https://x/a.m3u8?token=1"));
        assert!(!compiled.matches("https://x/a.m3u8.bak"));
        assert!(compiled.excludes("https://x/ad/a.m3u8"));
    }

    #[test]
    fn rule_and_doh_equality_follow_tv_fields() {
        let rule = Rule {
            name: "same".into(),
            ..Rule::default()
        };
        assert_eq!(
            rule,
            Rule {
                name: "same".into(),
                hosts: vec!["x".into()],
                ..Rule::default()
            }
        );
        assert_ne!(
            rule,
            Rule {
                name: "other".into(),
                ..Rule::default()
            }
        );
        let doh = Doh {
            url: "u".into(),
            ips: vec!["1".into()],
            ..Doh::default()
        };
        assert_eq!(
            doh,
            Doh {
                url: "u".into(),
                ..Doh::default()
            }
        );
        assert_ne!(
            doh,
            Doh {
                url: "v".into(),
                ..Doh::default()
            }
        );
    }

    #[test]
    fn saved_flags_only_reenable_defaults() {
        let ConfigDocument::Vod(mut config) = parse(&json!({
            "sites": [
                {"key": "a", "name": "A", "searchable": 1},
                {"key": "b", "name": "B", "searchable": 2, "changeable": 0}
            ]
        }))
        .unwrap() else {
            panic!("expected vod config");
        };
        let saved = vec![
            Site {
                key: "a".into(),
                searchable: Some(0),
                changeable: Some(0),
                ..Site::default()
            },
            Site {
                key: "b".into(),
                searchable: Some(1),
                changeable: Some(1),
                ..Site::default()
            },
        ];
        config.sync_site_flags(&saved);
        assert_eq!(config.sites[0].searchable, Some(1));
        assert_eq!(config.sites[1].searchable, Some(1));
        assert_eq!(config.sites[1].changeable, Some(0));
    }

    #[test]
    fn node_config_maps_sites_like_the_node_mapper() {
        let config = transform_node_config(
            &json!({
                "data": {
                    "video": {
                        "sites": [
                            {"key": "nodejs_demo", "name": "演示", "type": 3, "ext": "e"},
                            {"key": "x", "name": "关闭", "enable": false},
                            {"key": "y", "name": "关闭2", "enable": 0},
                            {"key": "z", "name": "关闭3", "enable": "false"},
                            {"key": "w", "name": "关闭4", "enable": "0"},
                            {"key": "custom", "name": "自带路由", "api": "https://host.example/spider/abc/3", "type": 1},
                            {"key": "plain", "name": "无 scheme", "api": "/spider/plain/3"},
                            {"key": "root", "name": "仅 host", "api": "https://host.example"},
                            {"key": "", "name": "无路由"}
                        ],
                        "parses": [{"name": "解析", "type": 1, "url": "https://p.example"}]
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        let routes: Vec<(&str, Option<i32>)> = config
            .sites
            .iter()
            .map(|site| (site.api.as_str(), site.kind))
            .collect();
        assert_eq!(
            routes,
            vec![
                ("node:/spider/demo/3", Some(3)),
                ("node:/spider/abc/3", Some(3)),
                ("node:/spider/plain/3", Some(3)),
                ("node:/", Some(3)),
            ]
        );
        assert_eq!(config.sites[0].name, "演示");
        assert_eq!(config.sites[0].ext, "e");
        assert_eq!(config.parses.len(), 1);
        assert!(transform_node_config(r#"{"video":[]}"#).is_err());
        assert!(transform_node_config("not json").is_err());
    }
}
