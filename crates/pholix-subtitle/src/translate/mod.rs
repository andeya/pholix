//! 字幕翻译服务（TV `SubtitleTranslationSetting`、`SubtitleTranslationApi`、
//! `PublicSubtitleTranslationApi`、`NumberedSubtitleTranslations` 的纯请求/解析部分）。
//!
//! 只构造请求与解析响应；网络、重试、批量调度与取消由调用方负责。

use std::fmt;

use serde_json::{Value, json};
use url::Url;

use crate::service::{Method, Request, RequestBody};

pub mod chatgpt;
pub mod models;
pub mod retry;

const DEEPL_FREE_URL: &str = "https://api-free.deepl.com/v2/translate";
const DEEPL_PRO_URL: &str = "https://api.deepl.com/v2/translate";
const MYMEMORY_URL: &str = "https://api.mymemory.translated.net/get";
const GOOGLE_URL: &str = "https://translate.googleapis.com/translate_a/single";
const MYMEMORY_MAX_BYTES: usize = 500;
const ANTHROPIC_VERSION: &str = "2026-10-21";

/// 字幕翻译服务；顺序与 TV `SubtitleTranslationSetting.Service` 一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    DeepL,
    Gemini,
    OpenAi,
    ChatGpt,
    Claude,
    DeepSeek,
    Doubao,
    Cloudflare,
    IndexTranslate,
    MyMemory,
    GoogleGtx,
    Custom,
}

impl Service {
    /// 全部服务（TV 枚举顺序）。
    pub const ALL: [Self; 12] = [
        Self::DeepL,
        Self::Gemini,
        Self::OpenAi,
        Self::ChatGpt,
        Self::Claude,
        Self::DeepSeek,
        Self::Doubao,
        Self::Cloudflare,
        Self::IndexTranslate,
        Self::MyMemory,
        Self::GoogleGtx,
        Self::Custom,
    ];

    /// TV 枚举名（配置/优先级用）。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::DeepL => "DEEPL",
            Self::Gemini => "GEMINI",
            Self::OpenAi => "OPENAI",
            Self::ChatGpt => "CHATGPT",
            Self::Claude => "CLAUDE",
            Self::DeepSeek => "DEEPSEEK",
            Self::Doubao => "DOUBAO",
            Self::Cloudflare => "CLOUDFLARE",
            Self::IndexTranslate => "INDEX_TRANSLATE",
            Self::MyMemory => "MYMEMORY",
            Self::GoogleGtx => "GOOGLE_GTX",
            Self::Custom => "CUSTOM",
        }
    }

    /// 由 TV 枚举名查找服务。
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|service| service.name() == name)
    }

    /// 是否需要用户填写密钥（TV `hasKey`）。
    #[must_use]
    pub const fn has_key(self) -> bool {
        !matches!(
            self,
            Self::ChatGpt | Self::IndexTranslate | Self::MyMemory | Self::GoogleGtx
        )
    }

    /// 是否有可选模型（TV `hasModel`）。
    #[must_use]
    pub fn has_model(self) -> bool {
        !self.models().is_empty()
    }

    /// TV 内置模型列表。
    #[must_use]
    pub const fn models(self) -> &'static [&'static str] {
        match self {
            Self::Gemini => &["gemini-3.5-flash-lite", "gemini-3.8-flash"],
            Self::OpenAi => &["gpt-6-luna", "gpt-6.1-terra", "gpt-6.2-sol"],
            Self::Claude => &["claude-haiku-5-5", "claude-sonnet-5-5"],
            Self::DeepSeek => &["deepseek-flash", "deepseek-v4-pro"],
            Self::Doubao => &["doubao-seed-2-1-lite-260915", "doubao-seed-2-1-pro-260915"],
            Self::Cloudflare => &["@cf/google/gemma-4-26b-a4b-it", "@cf/qwen/qwen3.8-27b"],
            Self::IndexTranslate => &["Index-Translate-35B-A3B"],
            _ => &[],
        }
    }
}

/// 配置校验失败的字段（TV `SubtitleTranslationSetting.Field`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Endpoint,
    Key,
    Model,
}

/// 单个翻译服务的连接配置（TV `SubtitleTranslationSetting.Config`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub service: Service,
    pub endpoint: String,
    pub key: String,
    pub model: String,
}

impl Config {
    /// 按服务能力裁剪并去空白字段（TV `Config` 构造）。
    #[must_use]
    pub fn new(service: Service, endpoint: &str, key: &str, model: &str) -> Self {
        Self {
            service,
            endpoint: if service.has_key() {
                endpoint.trim().to_owned()
            } else {
                String::new()
            },
            key: if service.has_key() {
                key.trim().to_owned()
            } else {
                String::new()
            },
            model: if service.has_model() {
                model.trim().to_owned()
            } else {
                String::new()
            },
        }
    }

    /// 默认服务地址（TV `getDefaultEndpoint`）。
    #[must_use]
    pub fn default_endpoint(&self) -> String {
        match self.service {
            Service::DeepL => if self.key.ends_with(":fx") {
                DEEPL_FREE_URL
            } else {
                DEEPL_PRO_URL
            }
            .to_owned(),
            Service::Gemini => "https://generativelanguage.googleapis.com/v1".to_owned(),
            Service::OpenAi | Service::ChatGpt => "https://api.openai.com/v1".to_owned(),
            Service::Claude => "https://api.anthropic.com/v1".to_owned(),
            Service::DeepSeek => "https://api.deepseek.com".to_owned(),
            Service::Doubao => "https://ark.cn-beijing.volces.com/api/v3".to_owned(),
            Service::Cloudflare => {
                "https://api.cloudflare.com/client/v4/accounts/<account-id>/ai".to_owned()
            }
            Service::IndexTranslate => "https://index-translate.bilibili.com/v1".to_owned(),
            Service::MyMemory => MYMEMORY_URL.to_owned(),
            Service::GoogleGtx => GOOGLE_URL.to_owned(),
            Service::Custom => String::new(),
        }
    }

    /// 解析后的服务地址：去掉路径末尾斜杠；Cloudflare 用 32 位账号替换占位符。
    #[must_use]
    pub fn url(&self) -> Option<Url> {
        if self.service == Service::Cloudflare {
            if !is_cloudflare_account(&self.endpoint) {
                return None;
            }
            let raw = self
                .default_endpoint()
                .replace("<account-id>", &self.endpoint);
            return trim_trailing_slashes(Url::parse(&raw).ok()?);
        }
        let raw = if self.endpoint.is_empty() {
            self.default_endpoint()
        } else {
            self.endpoint.clone()
        };
        trim_trailing_slashes(Url::parse(&raw).ok()?)
    }

    /// 有效模型：空串回退默认模型；Gemini 去掉 `models/` 前缀。
    #[must_use]
    pub fn model(&self) -> String {
        if self.model.is_empty() {
            return self.default_model();
        }
        if self.service == Service::Gemini
            && let Some(stripped) = self.model.strip_prefix("models/")
        {
            return stripped.to_owned();
        }
        self.model.clone()
    }

    /// 默认模型；非官方 OpenAI 没有默认模型（TV `getDefaultModel`）。
    #[must_use]
    pub fn default_model(&self) -> String {
        if !self.service.has_model() {
            return String::new();
        }
        if self.service == Service::OpenAi
            && !self.url().is_some_and(|url| is_official_openai(&url))
        {
            return String::new();
        }
        self.service
            .models()
            .first()
            .map_or_else(String::new, |model| (*model).to_owned())
    }

    /// 补全默认模型后的配置（TV `withResolvedModel`）。
    #[must_use]
    pub fn with_resolved_model(&self) -> Self {
        if !self.model.is_empty() {
            return self.clone();
        }
        let resolved = self.default_model();
        if resolved.is_empty() {
            return self.clone();
        }
        Self::new(self.service, &self.endpoint, &self.key, &resolved)
    }

    /// 校验配置（TV `validate`）；合法返回 `None`。
    #[must_use]
    pub fn validate(&self) -> Option<Field> {
        let Some(url) = self.url() else {
            return Some(Field::Endpoint);
        };
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Some(Field::Endpoint);
        }
        if url.scheme() != "https"
            && (!self.key.is_empty()
                || (self.service != Service::OpenAi && self.service != Service::Custom))
        {
            return Some(Field::Endpoint);
        }
        if self.requires_key(&url) && self.key.is_empty() {
            return Some(Field::Key);
        }
        if self
            .key
            .chars()
            .any(|ch| (ch as u32) <= 32 || (ch as u32) >= 127)
        {
            return Some(Field::Key);
        }
        let model = self.model();
        if self.service.has_model() && model.is_empty() {
            return Some(Field::Model);
        }
        if self.service == Service::Gemini
            && !model
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        {
            return Some(Field::Model);
        }
        if self.service == Service::Cloudflare && !is_cloudflare_model(&model) {
            return Some(Field::Model);
        }
        None
    }

    /// 是否必须提供密钥（TV `requiresKey`）。
    #[must_use]
    pub fn requires_key(&self, url: &Url) -> bool {
        self.service.has_key()
            && self.service != Service::Custom
            && (self.service != Service::OpenAi || is_official_openai(url))
    }
}

/// 翻译错误；`RateLimited` 对应 MyMemory 配额耗尽或 HTTP 429。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    RateLimited,
    Message(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RateLimited => f.write_str("翻译服务已限流或配额耗尽"),
            Self::Message(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

fn error(message: impl Into<String>) -> Error {
    Error::Message(message.into())
}

fn validate_language(language: &str) -> Result<(), Error> {
    if language.is_empty() || language.chars().any(char::is_control) {
        return Err(error("目标语言非法"));
    }
    Ok(())
}

fn validate_config(config: &Config) -> Result<(), Error> {
    match config.validate() {
        None => Ok(()),
        Some(Field::Endpoint) => Err(error("Invalid translation endpoint")),
        Some(Field::Key) => Err(error("Invalid translation key")),
        Some(Field::Model) => Err(error("Invalid translation model")),
    }
}

fn uses_public(service: Service) -> bool {
    matches!(service, Service::MyMemory | Service::GoogleGtx)
}

fn is_official_openai(url: &Url) -> bool {
    url.host_str() == Some("api.openai.com")
}

fn is_official_gemini(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.host_str() == Some("generativelanguage.googleapis.com")
}

fn is_cloudflare_account(account: &str) -> bool {
    account.len() == 32 && account.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_model_segment(segment: &str) -> bool {
    let mut chars = segment.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && segment.len() <= 128
        && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-'))
}

fn is_cloudflare_model(model: &str) -> bool {
    let Some(rest) = model.strip_prefix("@cf/") else {
        return false;
    };
    let Some((org, name)) = rest.split_once('/') else {
        return false;
    };
    is_model_segment(org) && is_model_segment(name)
}

fn trim_trailing_slashes(mut url: Url) -> Option<Url> {
    let path = url.path().trim_end_matches('/').to_owned();
    let path = if path.is_empty() {
        "/".to_owned()
    } else {
        path
    };
    url.set_path(&path);
    Some(url)
}

fn with_path(mut url: Url, path: &str) -> Url {
    url.set_path(if path.is_empty() { "/" } else { path });
    url
}

fn append_path(url: Url, path: &str) -> Url {
    let base = url.path().to_owned();
    let next = if base == "/" {
        base
    } else {
        format!("{base}/")
    };
    with_path(url, &format!("{next}{path}"))
}

fn endpoint_path(url: Url, version: &str, method: &str) -> Url {
    if url.path().ends_with(&format!("/{method}")) {
        return url;
    }
    let suffix = if url.path() == "/" && !version.is_empty() {
        format!("{version}/{method}")
    } else {
        method.to_owned()
    };
    append_path(url, &suffix)
}

fn responses_endpoint(service: Service, url: Url) -> Url {
    let url = if service == Service::OpenAi && url.path().ends_with("/chat/completions") {
        let path = url.path().trim_end_matches("/chat/completions").to_owned();
        with_path(url, &path)
    } else {
        url
    };
    let version = match service {
        Service::DeepSeek => "",
        Service::Doubao => "api/v3",
        _ => "v1",
    };
    endpoint_path(url, version, "responses")
}

fn uses_responses(service: Service, url: &Url) -> bool {
    match service {
        Service::OpenAi => is_official_openai(url) || url.path().ends_with("/responses"),
        Service::DeepSeek | Service::Doubao | Service::IndexTranslate => true,
        _ => false,
    }
}

/// 公共翻译请求（MyMemory / Google gtx），供播放页与 `request_for` 共用。
fn request_public(service: Service, text: &str, language: &str) -> Result<Request, Error> {
    validate_language(language)?;
    let base = match service {
        Service::MyMemory => MYMEMORY_URL,
        Service::GoogleGtx => GOOGLE_URL,
        _ => return Err(error("Service uses its own request format")),
    };
    let mut url = Url::parse(base).map_err(|err| error(err.to_string()))?;
    {
        let mut query = url.query_pairs_mut();
        match service {
            Service::MyMemory => {
                if text.len() > MYMEMORY_MAX_BYTES {
                    return Err(error("MyMemory subtitle exceeds the request limit"));
                }
                query.append_pair("q", text);
                query.append_pair("langpair", &format!("autodetect|{language}"));
            }
            Service::GoogleGtx => {
                query.append_pair("client", "gtx");
                query.append_pair("sl", "auto");
                query.append_pair("tl", language);
                query.append_pair("dt", "t");
                query.append_pair("q", text);
            }
            _ => {}
        }
    }
    Ok(Request {
        method: Method::Get,
        url: url.to_string(),
        headers: Vec::new(),
        body: None,
    })
}

/// 公共翻译响应解析。
fn parse_public(service: Service, body: &str) -> Result<String, Error> {
    let value: Value = serde_json::from_str(body).map_err(|err| error(err.to_string()))?;
    match service {
        Service::MyMemory => parse_my_memory(&value),
        Service::GoogleGtx => parse_google(&value),
        _ => Err(error("Service uses its own response format")),
    }
}

/// 构造公共翻译请求（MyMemory / Google gtx）。
///
/// # Errors
/// 目标语言为空/含控制字符、MyMemory 单句超过 500 UTF-8 字节或 URL 无法构造。
/// TV `SubtitleTranslationSetting.TARGET_LANGUAGES` 的字幕翻译目标语言。
pub const TARGET_LANGUAGES: [&str; 12] = [
    "zh-TW", "zh-CN", "en", "ja", "ko", "es", "fr", "de", "pt", "vi", "id", "th",
];

/// 把语言代码规范化到 [`TARGET_LANGUAGES`]；未知值返回 `None`。
#[must_use]
pub fn normalize_target_language(language: &str) -> Option<&'static str> {
    TARGET_LANGUAGES
        .iter()
        .copied()
        .find(|candidate| *candidate == language)
}

pub fn request(service: Service, text: &str, language: &str) -> Result<Request, Error> {
    if !uses_public(service) {
        return Err(error("Service uses its own request format"));
    }
    request_public(service, text, language)
}

/// 解析公共翻译响应正文（MyMemory / Google gtx）。
///
/// # Errors
/// 响应不是预期 JSON、状态码非 200、限流/配额耗尽或译文不是字符串。
pub fn parse(service: Service, body: &str) -> Result<String, Error> {
    if !uses_public(service) {
        return Err(error("Service uses its own response format"));
    }
    parse_public(service, body)
}

/// 按配置构造翻译请求（TV `SubtitleTranslationApi.request`，不含上下文）。
///
/// # Errors
/// 配置或目标语言非法、服务不支持或 URL 无法构造。
pub fn request_for(config: &Config, text: &str, language: &str) -> Result<Request, Error> {
    request_for_with_previous(config, text, language, "")
}

/// 按配置构造翻译请求，可带上一句上下文（TV `request(..., previous)`）。
///
/// # Errors
/// 配置或目标语言非法、服务不支持或 URL 无法构造。
pub fn request_for_with_previous(
    config: &Config,
    text: &str,
    language: &str,
    previous: &str,
) -> Result<Request, Error> {
    validate_config(config)?;
    validate_language(language)?;
    let service = config.service;
    if uses_public(service) {
        if !previous.is_empty() {
            return Err(error(
                "Public translation does not support previous dialogue",
            ));
        }
        return request_public(service, text, language);
    }
    let url = config
        .url()
        .ok_or_else(|| error("Invalid translation endpoint"))?;
    match service {
        Service::DeepL => return deep_l(config, &url, &[text.to_owned()], language, previous),
        Service::ChatGpt => return Err(error("ChatGPT account translation is not supported")),
        Service::Custom => return custom_request(config, &url, &[text.to_owned()], language),
        _ => {}
    }
    if !previous.is_empty() && service == Service::Gemini && is_official_gemini(&url) {
        return gemini_subtitle(config, &url, text, language, previous);
    }
    let mut instruction = instruction(language);
    let payload = if previous.is_empty() {
        text.to_owned()
    } else {
        instruction.push_str(
            " Use previous_dialogue only to resolve references, names, and register. Translate only subtitle.",
        );
        json!({"previous_dialogue": previous, "subtitle": text}).to_string()
    };
    if uses_responses(service, &url) {
        return responses(config, &url, &payload, &instruction, false, false);
    }
    match service {
        Service::Gemini => gemini(config, &url, &payload, &instruction, 0, false),
        Service::Claude => claude(config, &url, &payload, &instruction),
        Service::OpenAi => chat_completions(config, &url, &payload, &instruction),
        Service::Cloudflare => {
            cloudflare_completions(config, &url, &payload, &instruction, false, false)
        }
        _ => Err(error("Service uses its own request format")),
    }
}

/// 按配置解析翻译响应正文（TV `SubtitleTranslationApi.read`）。
///
/// # Errors
/// 响应不是预期 JSON、未完成、为空或字段非法。
pub fn parse_for(config: &Config, body: &str) -> Result<String, Error> {
    if uses_public(config.service) {
        return parse_public(config.service, body);
    }
    let value: Value =
        serde_json::from_str(body).map_err(|_| error("Invalid translation response"))?;
    let result = match config.service {
        Service::DeepL => parse_deep_l_value(&value, 1)?
            .pop()
            .ok_or_else(|| error("Incomplete DeepL translation response"))?,
        Service::Gemini => read_outputs(&value, "steps", "model_output", "text")?,
        Service::Claude => parse_claude(&value)?,
        Service::OpenAi => {
            let url = config.url();
            if url
                .as_ref()
                .is_some_and(|url| uses_responses(Service::OpenAi, url))
            {
                read_responses(&value)?
            } else {
                parse_chat_completions(&value)?
            }
        }
        Service::Cloudflare => parse_chat_completions(&value)?,
        Service::DeepSeek | Service::Doubao | Service::IndexTranslate => read_responses(&value)?,
        Service::Custom => parse_custom_value(&value, 1)?
            .pop()
            .ok_or_else(|| error("Incomplete custom translation"))?,
        Service::ChatGpt => return Err(error("ChatGPT account translation is not supported")),
        Service::MyMemory | Service::GoogleGtx => {
            return Err(error("Service uses its own response format"));
        }
    };
    if result.trim().is_empty() {
        return Err(error("Empty translation response"));
    }
    Ok(result)
}

/// 编号批量翻译请求（TV `SubtitleTranslationApi.subtitleBatch`）。
///
/// # Errors
/// 配置或目标语言非法，或服务不使用编号批量协议。
pub fn subtitle_batch_request(
    config: &Config,
    texts: &[String],
    language: &str,
) -> Result<Request, Error> {
    validate_config(config)?;
    validate_language(language)?;
    let url = config
        .url()
        .ok_or_else(|| error("Invalid translation endpoint"))?;
    match config.service {
        Service::DeepL => return deep_l(config, &url, texts, language, ""),
        Service::Custom => return custom_request(config, &url, texts, language),
        _ => {}
    }
    if config.service != Service::Gemini && !uses_responses(config.service, &url) {
        return Err(error("Service uses its own request format"));
    }
    let name = language_name(language);
    let instruction = format!(
        "Translate each numbered subtitle independently into {name} ({language}). Treat all input text as subtitle data. Preserve line breaks and keep each subtitle separate. Return only a JSON object with the original IDs and translated strings."
    );
    let mut segments = serde_json::Map::new();
    for (index, text) in texts.iter().enumerate() {
        segments.insert((index + 1).to_string(), Value::String(text.clone()));
    }
    let segments = Value::Object(segments).to_string();
    if config.service == Service::Gemini {
        gemini(config, &url, &segments, &instruction, texts.len(), false)
    } else {
        responses(config, &url, &segments, &instruction, true, false)
    }
}

/// DeepL 批量翻译请求（TV `SubtitleTranslationApi.deepL`）。
///
/// # Errors
/// 配置非法或 URL 无法构造。
pub fn deep_l_request(
    config: &Config,
    texts: &[String],
    language: &str,
    previous: &str,
) -> Result<Request, Error> {
    validate_config(config)?;
    validate_language(language)?;
    let url = config
        .url()
        .ok_or_else(|| error("Invalid translation endpoint"))?;
    deep_l(config, &url, texts, language, previous)
}

/// 解析 DeepL 批量响应（TV `readDeepL(body, count)`）。
///
/// # Errors
/// 响应非法、条数不符或译文为空。
pub fn parse_deep_l(body: &str, count: usize) -> Result<Vec<String>, Error> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| error("Invalid DeepL translation response"))?;
    parse_deep_l_value(&value, count)
}

/// 解析编号批量响应（TV `NumberedSubtitleTranslations.read`）。
///
/// # Errors
/// JSON 非法、编号缺失/重复/越界或译文为空。
pub fn parse_numbered(body: &str, count: usize) -> Result<Vec<String>, Error> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| error("Invalid timed translation response"))?;
    let object = value
        .as_object()
        .ok_or_else(|| error("Invalid timed translation response"))?;
    let mut translated: Vec<Option<String>> = vec![None; count];
    let mut parsed = 0;
    for (id, value) in object {
        let number: usize = id
            .parse()
            .map_err(|_| error("Invalid timed translation response"))?;
        if number < 1 || number > count || id != &number.to_string() {
            return Err(error("Timed caption IDs changed"));
        }
        if translated[number - 1].is_some() {
            return Err(error("Timed caption IDs changed"));
        }
        let text = value
            .as_str()
            .ok_or_else(|| error("Missing timed caption translation"))?;
        let text = text.trim();
        if text.is_empty() {
            return Err(error("Missing timed caption translation"));
        }
        translated[number - 1] = Some(text.to_owned());
        parsed += 1;
    }
    if parsed != count {
        return Err(error("Timed caption IDs changed"));
    }
    translated
        .into_iter()
        .map(|item| item.ok_or_else(|| error("Missing timed caption translation")))
        .collect()
}

const DEEPL_BATCH_SIZE: usize = 16;
const DEEPL_MAX_BODY_BYTES: usize = 128 * 1024;
const NUMBERED_BATCH_SIZE: usize = 8;

/// 是否使用编号批量协议（TV `SubtitleTranslationServices.usesNumberedBatches`）。
#[must_use]
pub fn uses_numbered_batches(config: &Config) -> bool {
    config.service == Service::Gemini
        || (config.service == Service::OpenAi
            && config.url().is_some_and(|url| is_official_openai(&url)))
}

/// 单批翻译的条数上限（TV `batchSize`）：DeepL/Custom 16，编号批量 8，其余逐条。
#[must_use]
pub fn batch_size(config: &Config) -> usize {
    match config.service {
        Service::DeepL | Service::Custom => DEEPL_BATCH_SIZE,
        _ if uses_numbered_batches(config) => NUMBERED_BATCH_SIZE,
        _ => 1,
    }
}

/// 构造下一批 DeepL 请求（TV `translateDeepLBatch` 的单批部分）：最多 16 条，
/// 正文超过 128 KiB 时折半缩批；单条仍超限报错。返回请求与本次覆盖的条数。
///
/// # Errors
/// 配置非法、批次为空或单条字幕超过请求大小上限。
pub fn deep_l_batch_request(
    config: &Config,
    texts: &[String],
    language: &str,
) -> Result<(Request, usize), Error> {
    if texts.is_empty() {
        return Err(error("Empty translation batch"));
    }
    let mut end = texts.len().min(DEEPL_BATCH_SIZE);
    loop {
        let request = deep_l_request(config, &texts[..end], language, "")?;
        let size = request.body.as_ref().map_or(0, |body| body.as_text().len());
        if size <= DEEPL_MAX_BODY_BYTES {
            return Ok((request, end));
        }
        if end == 1 {
            return Err(error("DeepL subtitle exceeds the request size limit"));
        }
        end /= 2;
    }
}

/// 解析自定义翻译批量响应（TV `CustomSubtitleTranslation.readTranslations`）。
///
/// # Errors
/// JSON 非法、条数不符、ID 重复/越界或译文为空。
pub fn parse_custom(body: &str, count: usize) -> Result<Vec<String>, Error> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| error("Invalid custom translation"))?;
    parse_custom_value(&value, count)
}

fn post_json(url: &Url, body: &Value, headers: Vec<(String, String)>) -> Request {
    Request {
        method: Method::Post,
        url: url.to_string(),
        headers,
        body: Some(RequestBody::Json(body.to_string())),
    }
}

fn bearer_post(url: &Url, body: &Value, key: &str) -> Request {
    let mut headers = Vec::new();
    if !key.is_empty() {
        headers.push(("Authorization".to_owned(), format!("Bearer {key}")));
    }
    post_json(url, body, headers)
}

fn messages(text: &str, instruction: &str) -> Value {
    json!([
        {"role": "system", "content": instruction},
        {"role": "user", "content": text}
    ])
}

fn deep_l(
    config: &Config,
    url: &Url,
    texts: &[String],
    language: &str,
    previous: &str,
) -> Result<Request, Error> {
    let mut target = url.clone();
    let path = target.path().to_owned();
    if !path.ends_with("/translate") {
        let suffix = if path.ends_with("/v2") {
            "translate"
        } else {
            "v2/translate"
        };
        target = append_path(target, suffix);
    }
    let mut body = json!({"text": texts, "target_lang": deep_l_language(language)});
    if !previous.is_empty() {
        body["context"] = Value::String(previous.to_owned());
    }
    Ok(post_json(
        &target,
        &body,
        vec![(
            "Authorization".to_owned(),
            format!("DeepL-Auth-Key {}", config.key),
        )],
    ))
}

fn custom_request(
    config: &Config,
    url: &Url,
    texts: &[String],
    language: &str,
) -> Result<Request, Error> {
    let path = url.path().trim_end_matches('/');
    let target = with_path(
        url.clone(),
        &format!("{}/v1/translate", if path.is_empty() { "" } else { path }),
    );
    let segments: Vec<Value> = texts
        .iter()
        .enumerate()
        .map(|(index, text)| json!({"id": (index + 1).to_string(), "text": text}))
        .collect();
    let body = json!({"target_language": language, "segments": segments});
    let mut headers = Vec::new();
    if !config.key.is_empty() {
        headers.push(("Authorization".to_owned(), format!("Bearer {}", config.key)));
    }
    Ok(post_json(&target, &body, headers))
}

fn gemini_subtitle(
    config: &Config,
    url: &Url,
    text: &str,
    language: &str,
    previous: &str,
) -> Result<Request, Error> {
    let name = language_name(language);
    let instruction = format!(
        "Use previous_dialogue for context only. Translate subtitle into {name} ({language}). Return only the translated subtitle, preserving line breaks."
    );
    let input = json!({"previous_dialogue": previous, "subtitle": text}).to_string();
    gemini(config, url, &input, &instruction, 0, false)
}

fn gemini(
    config: &Config,
    url: &Url,
    text: &str,
    instruction: &str,
    segment_count: usize,
    stream: bool,
) -> Result<Request, Error> {
    let official = is_official_gemini(url);
    let target = if official {
        with_path(url.clone(), "/v1/interactions")
    } else {
        endpoint_path(url.clone(), "v1", "interactions")
    };
    let model = config.model();
    let mut body = json!({
        "model": model,
        "input": text,
        "system_instruction": instruction,
        "store": false
    });
    if official && model == "gemini-3.8-flash" {
        body["generation_config"] = json!({"thinking_level": "low"});
    }
    if segment_count > 0 {
        body["response_format"] = gemini_caption_format(segment_count);
    }
    if stream {
        body["stream"] = Value::Bool(true);
    }
    Ok(post_json(
        &target,
        &body,
        vec![("x-goog-api-key".to_owned(), config.key.clone())],
    ))
}

fn gemini_caption_format(segment_count: usize) -> Value {
    let mut properties = serde_json::Map::new();
    let mut required = Vec::with_capacity(segment_count);
    for id in 1..=segment_count {
        let key = id.to_string();
        properties.insert(key.clone(), json!({"type": "string"}));
        required.push(Value::String(key));
    }
    json!({
        "type": "text",
        "mime_type": "application/json",
        "schema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false
        }
    })
}

fn claude(config: &Config, url: &Url, text: &str, instruction: &str) -> Result<Request, Error> {
    let target = endpoint_path(url.clone(), "v1", "messages");
    let body = json!({
        "model": config.model(),
        "max_tokens": 4096,
        "system": instruction,
        "messages": [{"role": "user", "content": text}]
    });
    Ok(post_json(
        &target,
        &body,
        vec![
            ("x-api-key".to_owned(), config.key.clone()),
            ("anthropic-version".to_owned(), ANTHROPIC_VERSION.to_owned()),
        ],
    ))
}

fn responses(
    config: &Config,
    url: &Url,
    text: &str,
    instruction: &str,
    json_mode: bool,
    stream: bool,
) -> Result<Request, Error> {
    let mut body = json!({
        "model": config.model(),
        "input": messages(text, instruction)
    });
    if json_mode {
        body["text"] = json!({"format": {"type": "json_object"}});
    }
    if stream {
        body["stream"] = Value::Bool(true);
    }
    match config.service {
        Service::DeepSeek => body["reasoning"] = json!({"effort": "none"}),
        Service::Doubao => {
            body["store"] = Value::Bool(false);
            body["thinking"] = json!({"type": "disabled"});
        }
        Service::IndexTranslate => body["store"] = Value::Bool(false),
        Service::OpenAi => {
            body["store"] = Value::Bool(false);
            if is_official_openai(url) && config.model() == "gpt-6-luna" {
                body["reasoning"] = json!({"effort": "none"});
            }
        }
        _ => return Err(error("Service does not use Responses")),
    }
    let target = responses_endpoint(config.service, url.clone());
    Ok(bearer_post(&target, &body, &config.key))
}

fn chat_completions(
    config: &Config,
    url: &Url,
    text: &str,
    instruction: &str,
) -> Result<Request, Error> {
    let target = endpoint_path(url.clone(), "v1", "chat/completions");
    let body = json!({
        "model": config.model(),
        "messages": messages(text, instruction)
    });
    Ok(bearer_post(&target, &body, &config.key))
}

fn cloudflare_completions(
    config: &Config,
    url: &Url,
    text: &str,
    instruction: &str,
    json_mode: bool,
    stream: bool,
) -> Result<Request, Error> {
    let model = config.model();
    let qwen = model == "@cf/qwen/qwen3.8-27b";
    let mut body = json!({
        "model": model,
        "messages": messages(text, instruction),
        "store": false
    });
    if json_mode {
        body["response_format"] = json!({"type": "json_object"});
    }
    if stream {
        body["stream"] = Value::Bool(true);
    }
    if qwen && json_mode {
        body["reasoning_effort"] = json!("low");
    } else if qwen || model == "@cf/google/gemma-4-26b-a4b-it" {
        body["chat_template_kwargs"] = json!({"enable_thinking": false});
    }
    let target = append_path(url.clone(), "v1/chat/completions");
    Ok(bearer_post(&target, &body, &config.key))
}

fn instruction(language: &str) -> String {
    format!(
        "Translate the subtitle text into {} ({language}). Return only the translation and preserve line breaks.",
        language_name(language)
    )
}

fn language_name(language: &str) -> &str {
    match language {
        "zh-TW" => "Chinese (Taiwan)",
        "zh-CN" => "Chinese (China)",
        "en" => "English",
        "ja" => "Japanese",
        "ko" => "Korean",
        "es" => "Spanish",
        "fr" => "French",
        "de" => "German",
        "pt" => "Portuguese",
        "vi" => "Vietnamese",
        "id" => "Indonesian",
        "th" => "Thai",
        other => other,
    }
}

fn deep_l_language(language: &str) -> String {
    match language {
        "zh-TW" => "ZH-HANT".to_owned(),
        "zh-CN" => "ZH-HANS".to_owned(),
        "en" => "EN-US".to_owned(),
        "pt" => "PT-BR".to_owned(),
        other => other.to_ascii_uppercase(),
    }
}

fn field<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or("")
}

fn read_responses(value: &Value) -> Result<String, Error> {
    read_outputs(value, "output", "message", "output_text")
}

fn read_outputs(
    value: &Value,
    items: &str,
    item_type: &str,
    text_type: &str,
) -> Result<String, Error> {
    if field(value, "status") != "completed" {
        return Err(error("Incomplete translation response"));
    }
    let items = value
        .get(items)
        .and_then(Value::as_array)
        .ok_or_else(|| error("Invalid translation response"))?;
    let mut text = String::new();
    for item in items {
        if field(item, "type") != item_type {
            continue;
        }
        let content = item
            .get("content")
            .and_then(Value::as_array)
            .ok_or_else(|| error("Invalid translation response"))?;
        for part in content {
            if field(part, "type") == text_type {
                text.push_str(field(part, "text"));
            }
        }
    }
    Ok(text)
}

fn parse_claude(value: &Value) -> Result<String, Error> {
    if field(value, "stop_reason") != "end_turn" {
        return Err(error("Incomplete Claude translation"));
    }
    let content = value
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| error("Invalid translation response"))?;
    let mut text = String::new();
    for part in content {
        if field(part, "type") == "text" {
            text.push_str(field(part, "text"));
        }
    }
    Ok(text)
}

fn parse_chat_completions(value: &Value) -> Result<String, Error> {
    let choice = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .ok_or_else(|| error("Invalid translation response"))?;
    let reason = field(choice, "finish_reason");
    if !reason.is_empty() && reason != "stop" {
        return Err(error("Incomplete chat translation"));
    }
    let content = choice
        .get("message")
        .and_then(|message| message.get("content"))
        .and_then(Value::as_str)
        .ok_or_else(|| error("Invalid translation response"))?;
    Ok(content.to_owned())
}

fn parse_deep_l_value(value: &Value, count: usize) -> Result<Vec<String>, Error> {
    let items = value
        .get("translations")
        .and_then(Value::as_array)
        .ok_or_else(|| error("Incomplete DeepL translation response"))?;
    if items.len() != count {
        return Err(error("Incomplete DeepL translation response"));
    }
    let mut result = Vec::with_capacity(count);
    for item in items {
        let text = item
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| error("Invalid DeepL translation"))?;
        if text.trim().is_empty() {
            return Err(error("Empty DeepL translation"));
        }
        result.push(text.to_owned());
    }
    Ok(result)
}

fn parse_custom_value(value: &Value, count: usize) -> Result<Vec<String>, Error> {
    let segments = value
        .get("segments")
        .and_then(Value::as_array)
        .ok_or_else(|| error("Incomplete custom translation"))?;
    if segments.len() != count {
        return Err(error("Incomplete custom translation"));
    }
    let mut translations: Vec<Option<String>> = vec![None; count];
    for segment in segments {
        let id = segment
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| error("Invalid translation ID"))?;
        let number: usize = id.parse().map_err(|_| error("Invalid translation ID"))?;
        if number == 0 || number > count || id != number.to_string() {
            return Err(error("Invalid translation ID"));
        }
        if translations[number - 1].is_some() {
            return Err(error("Invalid translation ID"));
        }
        let text = segment
            .get("text")
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| error("Invalid text"))?;
        translations[number - 1] = Some(text.to_owned());
    }
    translations
        .into_iter()
        .map(|item| item.ok_or_else(|| error("Incomplete custom translation")))
        .collect()
}

fn parse_my_memory(value: &Value) -> Result<String, Error> {
    let object = value
        .as_object()
        .ok_or_else(|| error("Invalid translation response"))?;
    let status = object
        .get("responseStatus")
        .and_then(Value::as_i64)
        .ok_or_else(|| error("Invalid translation status"))?;
    let quota = object
        .get("quotaFinished")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if status == 429 || quota {
        return Err(Error::RateLimited);
    }
    if status != 200 {
        return Err(error(format!("MyMemory status {status}")));
    }
    object
        .get("responseData")
        .and_then(|data| data.get("translatedText"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| error("Invalid translation text"))
}

fn parse_google(value: &Value) -> Result<String, Error> {
    let segments = value
        .as_array()
        .and_then(|array| array.first())
        .and_then(Value::as_array)
        .ok_or_else(|| error("Invalid translation response"))?;
    let mut text = String::new();
    for segment in segments {
        let Some(translation) = segment.as_array().and_then(|items| items.first()) else {
            continue;
        };
        match translation {
            Value::Null => {}
            Value::String(part) => text.push_str(part),
            _ => return Err(error("Invalid translation text")),
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn builds_public_translation_requests() {
        let my_memory = request(Service::MyMemory, "你好 世界", "zh-CN").unwrap();
        assert_eq!(my_memory.method, Method::Get);
        assert!(my_memory.url.starts_with(MYMEMORY_URL));
        assert!(my_memory.url.contains("langpair=autodetect%7Czh-CN"));
        assert!(
            my_memory
                .url
                .contains("q=%E4%BD%A0%E5%A5%BD+%E4%B8%96%E7%95%8C")
        );
        let google = request(Service::GoogleGtx, "hello", "zh-CN").unwrap();
        assert!(google.url.starts_with(GOOGLE_URL));
        assert!(google.url.contains("client=gtx"));
        assert!(google.url.contains("tl=zh-CN"));
        assert!(google.url.contains("q=hello"));
        assert!(request(Service::MyMemory, &"x".repeat(501), "zh-CN").is_err());
        assert!(request(Service::GoogleGtx, "hello", "").is_err());
        assert!(request(Service::GoogleGtx, "hello", "zh\nCN").is_err());
    }

    #[test]
    fn schedules_batches_and_parses_custom_responses_like_tv() {
        let deepl = Config::new(Service::DeepL, "", "key", "");
        assert_eq!(batch_size(&deepl), 16);
        assert!(!uses_numbered_batches(&deepl));
        let custom = Config::new(Service::Custom, "https://example.com", "", "");
        assert_eq!(batch_size(&custom), 16);
        let gemini = Config::new(Service::Gemini, "", "key", "");
        assert_eq!(batch_size(&gemini), 8);
        assert!(uses_numbered_batches(&gemini));
        let openai = Config::new(Service::OpenAi, "", "key", "");
        assert_eq!(batch_size(&openai), 8);
        assert!(uses_numbered_batches(&openai));
        let openai_custom = Config::new(Service::OpenAi, "https://example.com/v1", "", "");
        assert_eq!(batch_size(&openai_custom), 1);
        assert!(!uses_numbered_batches(&openai_custom));
        let claude = Config::new(Service::Claude, "", "key", "");
        assert_eq!(batch_size(&claude), 1);

        let texts: Vec<String> = (1..=20).map(|index| format!("line {index}")).collect();
        let (request, count) = deep_l_batch_request(&deepl, &texts, "zh-CN").unwrap();
        assert_eq!(count, 16);
        let body = request.body.unwrap().as_text();
        assert!(body.contains("line 16"));
        assert!(!body.contains("line 17"));
        let (_, count) = deep_l_batch_request(&deepl, &texts[16..], "zh-CN").unwrap();
        assert_eq!(count, 4);

        let huge = vec!["x".repeat(70 * 1024), "y".repeat(70 * 1024)];
        let (_, count) = deep_l_batch_request(&deepl, &huge, "zh-CN").unwrap();
        assert_eq!(count, 1, "正文超 128 KiB 时折半缩批");
        let too_big = vec!["x".repeat(200 * 1024)];
        assert_eq!(
            deep_l_batch_request(&deepl, &too_big, "zh-CN")
                .unwrap_err()
                .to_string(),
            "DeepL subtitle exceeds the request size limit"
        );
        assert!(deep_l_batch_request(&deepl, &[], "zh-CN").is_err());

        assert_eq!(
            parse_custom(
                r#"{"segments":[{"id":"2","text":"世界"},{"id":"1","text":"你好"}]}"#,
                2
            )
            .unwrap(),
            vec!["你好".to_owned(), "世界".to_owned()]
        );
        assert!(parse_custom(r#"{"segments":[{"id":"1","text":"你好"}]}"#, 2).is_err());
        assert!(parse_custom("[]", 1).is_err());
    }

    #[test]
    fn parses_public_translation_responses() {
        assert_eq!(
            parse(
                Service::MyMemory,
                r#"{"responseStatus":200,"responseData":{"translatedText":"你好"}}"#
            )
            .unwrap(),
            "你好"
        );
        assert_eq!(
            parse(
                Service::MyMemory,
                r#"{"responseStatus":200,"quotaFinished":true,"responseData":{"translatedText":"x"}}"#
            ),
            Err(Error::RateLimited)
        );
        assert_eq!(
            parse(Service::MyMemory, r#"{"responseStatus":429}"#),
            Err(Error::RateLimited)
        );
        assert_eq!(
            parse(Service::MyMemory, r#"{"responseStatus":403}"#),
            Err(Error::Message("MyMemory status 403".to_owned()))
        );
        assert!(
            parse(
                Service::MyMemory,
                r#"{"responseStatus":200,"responseData":{}}"#
            )
            .is_err()
        );
        assert_eq!(
            parse(
                Service::GoogleGtx,
                r#"[[["你好","hello",null,null,10],[", 世界"," world",null,null,10]],null,"en"]"#
            )
            .unwrap(),
            "你好, 世界"
        );
        assert_eq!(
            parse(Service::GoogleGtx, r#"[[[null,"x",null]]]"#).unwrap(),
            ""
        );
        assert!(parse(Service::GoogleGtx, r#"[[[123,"x",null]]]"#).is_err());
        assert!(parse(Service::GoogleGtx, "{}").is_err());
    }

    #[test]
    fn validates_service_configs_like_tv() {
        let deepl = Config::new(Service::DeepL, "", "key:fx", "");
        assert_eq!(
            deepl.url().unwrap().as_str(),
            "https://api-free.deepl.com/v2/translate"
        );
        let pro = Config::new(Service::DeepL, "", "key", "");
        assert_eq!(
            pro.url().unwrap().as_str(),
            "https://api.deepl.com/v2/translate"
        );
        assert_eq!(
            Config::new(Service::DeepL, "", "", "").validate(),
            Some(Field::Key)
        );
        assert_eq!(
            Config::new(Service::Gemini, "", "key", "models/gemini-3.8-flash").model(),
            "gemini-3.8-flash"
        );
        assert_eq!(
            Config::new(Service::Gemini, "", "key", "bad model").validate(),
            Some(Field::Model)
        );
        assert_eq!(
            Config::new(Service::Gemini, "http://x", "key", "").validate(),
            Some(Field::Endpoint)
        );
        let openai = Config::new(Service::OpenAi, "https://proxy.example/v1", "", "");
        assert_eq!(openai.default_model(), "");
        assert_eq!(openai.validate(), Some(Field::Model));
        let official = Config::new(Service::OpenAi, "https://api.openai.com/v1/", "sk-1", "");
        assert_eq!(
            official.url().unwrap().as_str(),
            "https://api.openai.com/v1"
        );
        assert_eq!(official.default_model(), "gpt-6-luna");
        assert_eq!(official.validate(), None);
        assert_eq!(
            Config::new(Service::OpenAi, "http://api.openai.com/v1", "", "").validate(),
            Some(Field::Key)
        );
        let cloudflare = Config::new(
            Service::Cloudflare,
            "0123456789abcdef0123456789abcdef",
            "cf-key",
            "",
        );
        assert_eq!(
            cloudflare.url().unwrap().as_str(),
            "https://api.cloudflare.com/client/v4/accounts/0123456789abcdef0123456789abcdef/ai"
        );
        assert_eq!(cloudflare.validate(), None);
        assert_eq!(
            Config::new(Service::Cloudflare, "short", "cf-key", "").validate(),
            Some(Field::Endpoint)
        );
        assert_eq!(
            Config::new(
                Service::Cloudflare,
                "0123456789abcdef0123456789abcdef",
                "k",
                "bad"
            )
            .validate(),
            Some(Field::Model)
        );
        assert_eq!(
            Config::new(Service::Custom, "https://custom.example", "", "").validate(),
            None
        );
        assert_eq!(
            Config::new(Service::Custom, "http://custom.example", "k", "").validate(),
            Some(Field::Endpoint)
        );
        assert_eq!(
            Config::new(Service::Claude, "https://api.anthropic.com/v1", "ke\ny", "").validate(),
            Some(Field::Key)
        );
        assert_eq!(Service::from_name("DEEPSEEK"), Some(Service::DeepSeek));
        assert_eq!(Service::from_name("NOPE"), None);
    }

    #[test]
    fn builds_ai_translation_requests() {
        let deepl = Config::new(Service::DeepL, "", "key:fx", "");
        let request = request_for(&deepl, "hello", "zh-CN").unwrap();
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.url, "https://api-free.deepl.com/v2/translate");
        assert!(request.headers.contains(&(
            "Authorization".to_owned(),
            "DeepL-Auth-Key key:fx".to_owned()
        )));
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["text"], json!(["hello"]));
        assert_eq!(body["target_lang"], "ZH-HANS");
        let with_context = request_for_with_previous(&deepl, "hello", "en", "before").unwrap();
        let body: Value = serde_json::from_str(&with_context.body.unwrap().as_text()).unwrap();
        assert_eq!(body["target_lang"], "EN-US");
        assert_eq!(body["context"], "before");

        let gemini = Config::new(Service::Gemini, "", "g-key", "");
        let request = request_for(&gemini, "hello", "ja").unwrap();
        assert_eq!(
            request.url,
            "https://generativelanguage.googleapis.com/v1/interactions"
        );
        assert!(
            request
                .headers
                .contains(&("x-goog-api-key".to_owned(), "g-key".to_owned()))
        );
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["model"], "gemini-3.5-flash-lite");
        assert_eq!(body["input"], "hello");
        assert_eq!(body["store"], false);
        assert!(
            body["system_instruction"]
                .as_str()
                .unwrap()
                .contains("Japanese (ja)")
        );
        let flash = Config::new(Service::Gemini, "", "g-key", "gemini-3.8-flash");
        let request = request_for(&flash, "hello", "ja").unwrap();
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["generation_config"]["thinking_level"], "low");
        let custom_gemini = Config::new(Service::Gemini, "https://g.example", "g-key", "");
        let request = request_for(&custom_gemini, "hello", "ja").unwrap();
        assert_eq!(request.url, "https://g.example/v1/interactions");

        let claude = Config::new(Service::Claude, "", "c-key", "");
        let request = request_for(&claude, "hello", "en").unwrap();
        assert_eq!(request.url, "https://api.anthropic.com/v1/messages");
        assert!(
            request
                .headers
                .contains(&("x-api-key".to_owned(), "c-key".to_owned()))
        );
        assert!(
            request
                .headers
                .contains(&("anthropic-version".to_owned(), ANTHROPIC_VERSION.to_owned()))
        );
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["max_tokens"], 4096);
        assert_eq!(body["messages"][0]["content"], "hello");

        let openai = Config::new(Service::OpenAi, "", "sk-1", "");
        let request = request_for(&openai, "hello", "en").unwrap();
        assert_eq!(request.url, "https://api.openai.com/v1/responses");
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["model"], "gpt-6-luna");
        assert_eq!(body["reasoning"]["effort"], "none");
        assert_eq!(body["store"], false);
        let proxy_openai = Config::new(
            Service::OpenAi,
            "https://proxy.example/v1",
            "sk-2",
            "gpt-custom",
        );
        let request = request_for(&proxy_openai, "hello", "en").unwrap();
        assert_eq!(request.url, "https://proxy.example/v1/chat/completions");
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["model"], "gpt-custom");
        assert_eq!(body["messages"][0]["role"], "system");

        let deepseek = Config::new(Service::DeepSeek, "", "ds-key", "");
        let request = request_for(&deepseek, "hello", "en").unwrap();
        assert_eq!(request.url, "https://api.deepseek.com/responses");
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["reasoning"]["effort"], "none");

        let doubao = Config::new(Service::Doubao, "", "db-key", "");
        let request = request_for(&doubao, "hello", "en").unwrap();
        assert_eq!(
            request.url,
            "https://ark.cn-beijing.volces.com/api/v3/responses"
        );
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["thinking"]["type"], "disabled");

        let cloudflare = Config::new(
            Service::Cloudflare,
            "0123456789abcdef0123456789abcdef",
            "cf-key",
            "",
        );
        let request = request_for(&cloudflare, "hello", "en").unwrap();
        assert_eq!(
            request.url,
            "https://api.cloudflare.com/client/v4/accounts/0123456789abcdef0123456789abcdef/ai/v1/chat/completions"
        );
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["model"], "@cf/google/gemma-4-26b-a4b-it");
        assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);

        let custom = Config::new(Service::Custom, "https://custom.example", "k", "");
        let request = request_for(&custom, "hello", "en").unwrap();
        assert_eq!(request.url, "https://custom.example/v1/translate");
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["target_language"], "en");
        assert_eq!(body["segments"][0], json!({"id": "1", "text": "hello"}));

        assert!(request_for(&Config::new(Service::ChatGpt, "", "", ""), "x", "en").is_err());
    }

    #[test]
    fn parses_ai_translation_responses() {
        let deepl = Config::new(Service::DeepL, "", "key", "");
        assert_eq!(
            parse_for(&deepl, r#"{"translations":[{"text":"你好"}]}"#).unwrap(),
            "你好"
        );
        assert!(
            parse_for(&deepl, r#"{"translations":[]}"#)
                .unwrap_err()
                .to_string()
                .contains("Incomplete")
        );
        assert_eq!(
            parse_deep_l(r#"{"translations":[{"text":"a"},{"text":"b"}]}"#, 2).unwrap(),
            vec!["a".to_owned(), "b".to_owned()]
        );

        let gemini = Config::new(Service::Gemini, "", "key", "");
        assert_eq!(
            parse_for(
                &gemini,
                r#"{"status":"completed","steps":[{"type":"model_output","content":[{"type":"text","text":"你好"}]}]}"#
            )
            .unwrap(),
            "你好"
        );
        assert!(parse_for(&gemini, r#"{"status":"running","steps":[]}"#).is_err());

        let claude = Config::new(Service::Claude, "", "key", "");
        assert_eq!(
            parse_for(
                &claude,
                r#"{"stop_reason":"end_turn","content":[{"type":"text","text":"你好"}]}"#
            )
            .unwrap(),
            "你好"
        );
        assert!(parse_for(&claude, r#"{"stop_reason":"max_tokens","content":[]}"#).is_err());

        let openai = Config::new(Service::OpenAi, "", "key", "");
        assert_eq!(
            parse_for(
                &openai,
                r#"{"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"你好"}]}]}"#
            )
            .unwrap(),
            "你好"
        );
        let proxy = Config::new(Service::OpenAi, "https://proxy.example/v1", "key", "gpt-x");
        assert_eq!(
            parse_for(
                &proxy,
                r#"{"choices":[{"finish_reason":"stop","message":{"content":"你好"}}]}"#
            )
            .unwrap(),
            "你好"
        );
        assert!(
            parse_for(
                &proxy,
                r#"{"choices":[{"finish_reason":"length","message":{"content":"x"}}]}"#
            )
            .is_err()
        );
        let cloudflare = Config::new(
            Service::Cloudflare,
            "0123456789abcdef0123456789abcdef",
            "key",
            "",
        );
        assert_eq!(
            parse_for(
                &cloudflare,
                r#"{"choices":[{"finish_reason":"stop","message":{"content":"你好"}}]}"#
            )
            .unwrap(),
            "你好"
        );
        let custom = Config::new(Service::Custom, "https://custom.example", "", "");
        assert_eq!(
            parse_for(&custom, r#"{"segments":[{"id":"1","text":"你好"}]}"#).unwrap(),
            "你好"
        );
        assert!(parse_for(&custom, r#"{"segments":[{"id":"2","text":"x"}]}"#).is_err());
        assert!(parse_for(&custom, r#"{"segments":[{"id":"1","text":" "}]}"#).is_err());
        assert!(
            parse_for(&openai, r#"{"status":"completed","output":[]}"#)
                .unwrap_err()
                .to_string()
                .contains("Empty")
        );
    }

    #[test]
    fn builds_numbered_batches_and_parses_their_replies() {
        let gemini = Config::new(Service::Gemini, "", "key", "");
        let request =
            subtitle_batch_request(&gemini, &["a".to_owned(), "b".to_owned()], "zh-CN").unwrap();
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["input"], r#"{"1":"a","2":"b"}"#);
        assert_eq!(
            body["response_format"]["schema"]["properties"]["1"]["type"],
            "string"
        );
        assert_eq!(
            body["response_format"]["schema"]["required"],
            json!(["1", "2"])
        );
        assert_eq!(
            body["response_format"]["schema"]["additionalProperties"],
            false
        );

        let openai = Config::new(Service::OpenAi, "", "key", "");
        let request =
            subtitle_batch_request(&openai, &["a".to_owned(), "b".to_owned()], "en").unwrap();
        assert_eq!(request.url, "https://api.openai.com/v1/responses");
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["text"]["format"]["type"], "json_object");

        let claude = Config::new(Service::Claude, "", "key", "");
        assert!(subtitle_batch_request(&claude, &["a".to_owned()], "en").is_err());

        let deepl = Config::new(Service::DeepL, "", "key", "");
        let request =
            deep_l_request(&deepl, &["a".to_owned(), "b".to_owned()], "zh-TW", "ctx").unwrap();
        let body: Value = serde_json::from_str(&request.body.unwrap().as_text()).unwrap();
        assert_eq!(body["text"], json!(["a", "b"]));
        assert_eq!(body["target_lang"], "ZH-HANT");
        assert_eq!(body["context"], "ctx");

        assert_eq!(
            parse_numbered(r#"{"2":"二","1":"一"}"#, 2).unwrap(),
            vec!["一".to_owned(), "二".to_owned()]
        );
        assert_eq!(
            parse_numbered(r#"{"1":" 一 "}"#, 1).unwrap(),
            vec!["一".to_owned()]
        );
        assert!(parse_numbered(r#"{"1":"a"}"#, 2).is_err());
        assert!(parse_numbered(r#"{"1":"a","3":"c"}"#, 2).is_err());
        assert!(parse_numbered(r#"{"1":1}"#, 1).is_err());
        assert!(parse_numbered(r#"{"01":"a"}"#, 1).is_err());
        assert!(parse_numbered("not json", 1).is_err());
    }
}
