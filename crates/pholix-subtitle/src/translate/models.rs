//! 翻译服务模型列表（TV `TranslationModelSource`）：请求地址、请求头与分页解析。
//!
//! 只构造请求与解析响应；分页循环、缓存与刷新由调用方负责。

use serde_json::{Map, Value};
use url::Url;

use super::{Config, Error, Service, error, is_cloudflare_model};
use crate::service::{Method, Request};

/// 每页请求条数（TV `TranslationModelSource.PAGE_SIZE`）。
pub const PAGE_SIZE: usize = 100;
/// 最多翻页次数（TV `TranslationModelSource.MAX_PAGES`）。
pub const MAX_PAGES: usize = 6;
/// 响应正文上限（TV `TranslationModelSource.MAX_BYTES`）。
pub const MAX_RESPONSE_BYTES: usize = 512 * 1024;
const ANTHROPIC_VERSION: &str = "2026-10-21";
const SPECIALTY: [&str; 11] = [
    "audio",
    "realtime",
    "transcribe",
    "tts",
    "image",
    "search",
    "codex",
    "moderation",
    "live",
    "robotics",
    "embedding",
];

/// 一页模型列表：本页可用模型与下一页地址（无下一页为 `None`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelsPage {
    pub models: Vec<String>,
    pub next: Option<Url>,
}

/// 模型列表的请求地址（TV `TranslationModelSource.url`）。
///
/// 服务不支持、不是 https 443、缺密钥、密钥含控制字符、地址带用户信息/查询/片段，
/// 或地址 host 不是该服务的官方 host 时返回 `None`。
#[must_use]
pub fn models_url(config: &Config) -> Option<Url> {
    let url = config.url()?;
    if url.scheme() != "https" || url.port_or_known_default() != Some(443) {
        return None;
    }
    if config.service != Service::IndexTranslate && config.key.is_empty() {
        return None;
    }
    if config
        .key
        .chars()
        .any(|ch| (ch as u32) <= 32 || (ch as u32) >= 127)
    {
        return None;
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let official = Url::parse(&config.default_endpoint()).ok()?;
    if url.host_str() != official.host_str() {
        return None;
    }
    match config.service {
        Service::Cloudflare => cloudflare_search(url),
        Service::OpenAi | Service::DeepSeek | Service::Doubao | Service::IndexTranslate => {
            push_segment(official, "models")
        }
        Service::Gemini => {
            let url = push_segment(official, "models")?;
            Some(with_query(url, &[("pageSize", &PAGE_SIZE.to_string())]))
        }
        Service::Claude => {
            let url = push_segment(official, "models")?;
            Some(with_query(url, &[("limit", &PAGE_SIZE.to_string())]))
        }
        _ => None,
    }
}

/// 模型目录成功结果的有效期（TV `TranslationModelCatalog.REFRESH_INTERVAL`）。
pub const REFRESH_INTERVAL_MS: i64 = 24 * 60 * 60 * 1000;
/// 上次失败后的重试间隔（TV `TranslationModelCatalog.RETRY_INTERVAL`）。
pub const RETRY_INTERVAL_MS: i64 = 15 * 60 * 1000;

/// 模型目录缓存指纹：服务名、列表地址与密钥的 SHA-256（TV `fingerprint`）。
#[must_use]
pub fn fingerprint(config: &Config, url: &Url) -> String {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    for value in [config.service.name(), url.as_str(), config.key.as_str()] {
        hasher.update(value.as_bytes());
        hasher.update(b"\n");
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// 缓存是否仍在有效期内（TV `TranslationModelCatalog.refresh`）：
/// 成功后 24 小时内、失败后 15 分钟内不重新拉取。
#[must_use]
pub fn is_fresh(checked_ms: i64, failed: bool, now_ms: i64) -> bool {
    if checked_ms <= 0 {
        return false;
    }
    let age = now_ms.saturating_sub(checked_ms);
    age >= 0
        && age
            < if failed {
                RETRY_INTERVAL_MS
            } else {
                REFRESH_INTERVAL_MS
            }
}

/// 模型列表请求头（TV `TranslationModelSource.request`）。
#[must_use]
pub fn models_request(config: &Config, url: &Url) -> Request {
    let mut headers = Vec::new();
    match config.service {
        Service::IndexTranslate => {}
        Service::Gemini => headers.push(("x-goog-api-key".to_owned(), config.key.clone())),
        Service::Claude => {
            headers.push(("x-api-key".to_owned(), config.key.clone()));
            headers.push(("anthropic-version".to_owned(), ANTHROPIC_VERSION.to_owned()));
        }
        _ => headers.push(("Authorization".to_owned(), format!("Bearer {}", config.key))),
    }
    Request {
        method: Method::Get,
        url: url.to_string(),
        headers,
        body: None,
    }
}

/// 解析一页模型列表（TV `TranslationModelSource.fetch` 的单页部分）。
///
/// `first` 是首页地址，`page` 从 1 开始；返回本页去重后的模型与下一页地址。
///
/// # Errors
/// 正文不是 JSON 对象、缺少列表字段、Cloudflare 搜索失败、分页令牌缺失。
pub fn parse_models_page(
    config: &Config,
    first: &Url,
    page: usize,
    body: &str,
) -> Result<ModelsPage, Error> {
    let content: Value =
        serde_json::from_str(body).map_err(|_| error("Invalid model list response"))?;
    let content = content
        .as_object()
        .ok_or_else(|| error("Invalid model list response"))?;
    let items = items(config.service, content)?;
    let mut models = Vec::new();
    for item in items {
        if let Some(model) = model_id(config.service, item)
            && !models.contains(&model)
        {
            models.push(model);
        }
    }
    let next = next_page(config.service, first, content, items.len(), page)?;
    Ok(ModelsPage { models, next })
}

fn cloudflare_search(url: Url) -> Option<Url> {
    let url = push_segment(push_segment(url, "models")?, "search")?;
    Some(with_query(
        url,
        &[
            ("format", "openrouter"),
            ("task", "Text Generation"),
            ("hide_experimental", "true"),
            ("per_page", &PAGE_SIZE.to_string()),
        ],
    ))
}

fn push_segment(mut url: Url, segment: &str) -> Option<Url> {
    url.path_segments_mut().ok()?.push(segment);
    Some(url)
}

fn with_query(mut url: Url, pairs: &[(&str, &str)]) -> Url {
    url.query_pairs_mut().extend_pairs(pairs.iter().copied());
    url
}

fn items(service: Service, content: &Map<String, Value>) -> Result<&Vec<Value>, Error> {
    if service == Service::Cloudflare {
        return cloudflare_items(content);
    }
    let key = if service == Service::Gemini {
        "models"
    } else {
        "data"
    };
    content
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| error("Invalid model list response"))
}

fn cloudflare_items(content: &Map<String, Value>) -> Result<&Vec<Value>, Error> {
    if let Some(success) = content.get("success")
        && success.as_bool() != Some(true)
    {
        return Err(error("Model search failed"));
    }
    if let Some(data) = content.get("data").and_then(Value::as_array) {
        return Ok(data);
    }
    let result = content
        .get("result")
        .ok_or_else(|| error("Invalid model list response"))?;
    if let Some(data) = result.get("data").and_then(Value::as_array) {
        return Ok(data);
    }
    result
        .as_array()
        .ok_or_else(|| error("Invalid model list response"))
}

fn model_id(service: Service, item: &Value) -> Option<String> {
    let item = item.as_object()?;
    let field = if service == Service::Gemini {
        "name"
    } else {
        "id"
    };
    let id = item.get(field)?.as_str()?;
    let id = if service == Service::Gemini {
        id.strip_prefix("models/").unwrap_or(id)
    } else {
        id
    };
    if !valid_model(service, id) || !supports_text(service, id, item) {
        return None;
    }
    Some(id.to_owned())
}

fn valid_model(service: Service, id: &str) -> bool {
    if service == Service::Cloudflare {
        return is_cloudflare_model(id);
    }
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && id.len() <= 128
        && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | ':' | '-'))
}

fn supports_text(service: Service, id: &str, item: &Map<String, Value>) -> bool {
    match service {
        Service::OpenAi => (id.starts_with("gpt-") || is_openai_reasoning(id)) && !is_specialty(id),
        Service::Gemini => {
            id.starts_with("gemini-")
                && contains(item.get("supportedGenerationMethods"), "generateContent")
                && !is_specialty(id)
        }
        Service::Claude => {
            item.get("lifecycle")
                .and_then(Value::as_str)
                .unwrap_or("active")
                == "active"
        }
        Service::DeepSeek => has_text(Some(item)),
        Service::Doubao => has_text(item.get("modalities").and_then(Value::as_object)),
        Service::IndexTranslate => id.starts_with("Index-Translate-") && has_text(Some(item)),
        Service::Cloudflare => supports_cloudflare_json(item),
        _ => false,
    }
}

fn is_openai_reasoning(id: &str) -> bool {
    let mut chars = id.chars();
    let Some('o') = chars.next() else {
        return false;
    };
    let Some(digit) = chars.next() else {
        return false;
    };
    if !('1'..='9').contains(&digit) {
        return false;
    }
    id.len() == 2 || id.as_bytes().get(2) == Some(&b'-')
}

fn is_specialty(id: &str) -> bool {
    id.split(['-', '.'])
        .any(|segment| SPECIALTY.contains(&segment))
}

fn supports_cloudflare_json(item: &Map<String, Value>) -> bool {
    let modalities = item
        .get("architecture")
        .and_then(Value::as_object)
        .unwrap_or(item);
    if !contains(modalities.get("input_modalities"), "text")
        || !contains(modalities.get("output_modalities"), "text")
    {
        return false;
    }
    contains(item.get("supported_features"), "json_mode")
        || contains(item.get("supported_features"), "response_format")
        || contains(item.get("supported_parameters"), "response_format")
}

fn has_text(modalities: Option<&Map<String, Value>>) -> bool {
    let Some(modalities) = modalities else {
        return true;
    };
    let input = modalities.get("input_modalities");
    let output = modalities.get("output_modalities");
    (input.is_none_or(|items| contains(Some(items), "text")))
        && (output.is_none_or(|items| contains(Some(items), "text")))
}

fn contains(items: Option<&Value>, value: &str) -> bool {
    items
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(value)))
}

fn next_page(
    service: Service,
    first: &Url,
    content: &Map<String, Value>,
    count: usize,
    page: usize,
) -> Result<Option<Url>, Error> {
    let token = match service {
        Service::Gemini => content
            .get("nextPageToken")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        Service::Claude => {
            if content
                .get("has_more")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                content
                    .get("last_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| error("Invalid model list response"))?
                    .to_owned()
            } else {
                String::new()
            }
        }
        _ => String::new(),
    };
    if !token.is_empty() {
        let mut next = first.clone();
        next.query_pairs_mut().append_pair(
            if service == Service::Gemini {
                "pageToken"
            } else {
                "after_id"
            },
            &token,
        );
        return Ok(Some(next));
    }
    if service != Service::Cloudflare {
        return Ok(None);
    }
    let pages = content
        .get("result_info")
        .and_then(Value::as_object)
        .and_then(|info| info.get("total_pages"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let more = if pages > 0 {
        i64::try_from(page).is_ok_and(|page| page < pages)
    } else {
        count == PAGE_SIZE
    };
    if !more {
        return Ok(None);
    }
    let mut next = first.clone();
    next.query_pairs_mut()
        .append_pair("page", &(page + 1).to_string());
    Ok(Some(next))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn config(service: Service, endpoint: &str, key: &str) -> Config {
        Config::new(service, endpoint, key, "")
    }

    #[test]
    fn builds_model_list_urls_and_headers_like_tv() {
        let openai = config(Service::OpenAi, "", "sk-1");
        let url = models_url(&openai).unwrap();
        assert_eq!(url.as_str(), "https://api.openai.com/v1/models");
        let request = models_request(&openai, &url);
        assert_eq!(request.method, Method::Get);
        assert_eq!(request.url, "https://api.openai.com/v1/models");
        assert_eq!(
            request.headers,
            vec![("Authorization".to_owned(), "Bearer sk-1".to_owned())]
        );

        let gemini = config(Service::Gemini, "", "g-key");
        let url = models_url(&gemini).unwrap();
        assert_eq!(
            url.as_str(),
            "https://generativelanguage.googleapis.com/v1/models?pageSize=100"
        );
        assert_eq!(
            models_request(&gemini, &url).headers,
            vec![("x-goog-api-key".to_owned(), "g-key".to_owned())]
        );

        let claude = config(Service::Claude, "", "c-key");
        let url = models_url(&claude).unwrap();
        assert_eq!(
            url.as_str(),
            "https://api.anthropic.com/v1/models?limit=100"
        );
        assert_eq!(
            models_request(&claude, &url).headers,
            vec![
                ("x-api-key".to_owned(), "c-key".to_owned()),
                ("anthropic-version".to_owned(), "2026-10-21".to_owned()),
            ]
        );

        let deepseek = config(Service::DeepSeek, "", "d-key");
        assert_eq!(
            models_url(&deepseek).unwrap().as_str(),
            "https://api.deepseek.com/models"
        );

        let doubao = config(Service::Doubao, "", "v-key");
        assert_eq!(
            models_url(&doubao).unwrap().as_str(),
            "https://ark.cn-beijing.volces.com/api/v3/models"
        );

        let index = config(Service::IndexTranslate, "", "");
        let url = models_url(&index).unwrap();
        assert_eq!(
            url.as_str(),
            "https://index-translate.bilibili.com/v1/models"
        );
        assert!(models_request(&index, &url).headers.is_empty());

        let account = "0123456789abcdef0123456789abcdef";
        let cloudflare = config(Service::Cloudflare, account, "cf-key");
        let url = models_url(&cloudflare).unwrap();
        assert_eq!(
            url.as_str(),
            format!(
                "https://api.cloudflare.com/client/v4/accounts/{account}/ai/models/search?format=openrouter&task=Text+Generation&hide_experimental=true&per_page=100"
            )
        );
        assert_eq!(
            models_request(&cloudflare, &url).headers,
            vec![("Authorization".to_owned(), "Bearer cf-key".to_owned())]
        );
    }

    #[test]
    fn rejects_unsupported_or_unsafe_model_sources() {
        assert!(models_url(&config(Service::DeepL, "", "k")).is_none());
        assert!(models_url(&config(Service::Custom, "https://example.com", "")).is_none());
        assert!(models_url(&config(Service::MyMemory, "", "")).is_none());
        assert!(models_url(&config(Service::OpenAi, "", "")).is_none());
        assert!(models_url(&config(Service::OpenAi, "https://example.com/v1", "k")).is_none());
        assert!(models_url(&config(Service::OpenAi, "http://api.openai.com/v1", "k")).is_none());
        assert!(
            models_url(&config(
                Service::OpenAi,
                "https://api.openai.com/v1?x=1",
                "k"
            ))
            .is_none()
        );
        assert!(models_url(&config(Service::OpenAi, "", "k\nx")).is_none());
        assert!(
            models_url(&config(
                Service::Cloudflare,
                "0123456789abcdef0123456789abcdef",
                "k"
            ))
            .is_some()
        );
    }

    #[test]
    fn parses_openai_deepseek_doubao_and_index_models() {
        let openai = config(Service::OpenAi, "", "k");
        let url = models_url(&openai).unwrap();
        let body = r#"{"data":[
            {"id":"gpt-6-luna"},
            {"id":"o3-mini"},
            {"id":"o1"},
            {"id":"o1x"},
            {"id":"gpt-4o-audio-preview"},
            {"id":"gpt-image-1"},
            {"id":"dall-e-3"},
            {"id":"gpt-6-luna"},
            {"id":42}
        ]}"#;
        let page = parse_models_page(&openai, &url, 1, body).unwrap();
        assert_eq!(page.models, vec!["gpt-6-luna", "o3-mini", "o1"]);
        assert!(page.next.is_none());

        let deepseek = config(Service::DeepSeek, "", "k");
        let url = models_url(&deepseek).unwrap();
        let page = parse_models_page(
            &deepseek,
            &url,
            1,
            r#"{"data":[{"id":"deepseek-chat","input_modalities":["text"],"output_modalities":["text"]},{"id":"deepseek-embed","input_modalities":["text"],"output_modalities":["embedding"]},{"id":"deepseek-flash"}]}"#,
        )
        .unwrap();
        assert_eq!(page.models, vec!["deepseek-chat", "deepseek-flash"]);

        let doubao = config(Service::Doubao, "", "k");
        let url = models_url(&doubao).unwrap();
        let page = parse_models_page(
            &doubao,
            &url,
            1,
            r#"{"data":[{"id":"doubao-seed-2-1-pro-260915","modalities":{"input_modalities":["text"],"output_modalities":["text"]}},{"id":"doubao-vision","modalities":{"input_modalities":["text"],"output_modalities":["image"]}}]}"#,
        )
        .unwrap();
        assert_eq!(page.models, vec!["doubao-seed-2-1-pro-260915"]);

        let index = config(Service::IndexTranslate, "", "");
        let url = models_url(&index).unwrap();
        let page = parse_models_page(
            &index,
            &url,
            1,
            r#"{"data":[{"id":"Index-Translate-35B-A3B"},{"id":"Other-Model"}]}"#,
        )
        .unwrap();
        assert_eq!(page.models, vec!["Index-Translate-35B-A3B"]);
    }

    #[test]
    fn parses_gemini_claude_and_cloudflare_pages_with_cursors() {
        let gemini = config(Service::Gemini, "", "k");
        let url = models_url(&gemini).unwrap();
        let page = parse_models_page(
            &gemini,
            &url,
            1,
            r#"{"models":[
                {"name":"models/gemini-3.5-flash-lite","supportedGenerationMethods":["generateContent"]},
                {"name":"models/gemini-3.8-flash","supportedGenerationMethods":["generateContent"]},
                {"name":"models/gemini-embedding","supportedGenerationMethods":["generateContent"]},
                {"name":"models/gemini-2.0-audio","supportedGenerationMethods":["generateContent"]},
                {"name":"models/gemini-nogen","supportedGenerationMethods":["countTokens"]}
            ],"nextPageToken":"tok"}"#,
        )
        .unwrap();
        assert_eq!(
            page.models,
            vec!["gemini-3.5-flash-lite", "gemini-3.8-flash"]
        );
        assert_eq!(
            page.next.unwrap().as_str(),
            "https://generativelanguage.googleapis.com/v1/models?pageSize=100&pageToken=tok"
        );

        let claude = config(Service::Claude, "", "k");
        let url = models_url(&claude).unwrap();
        let page = parse_models_page(
            &claude,
            &url,
            1,
            r#"{"data":[{"id":"claude-haiku-5-5","lifecycle":"active"},{"id":"claude-3","lifecycle":"deprecated"},{"id":"claude-sonnet-5-5"}],"has_more":true,"last_id":"claude-sonnet-5-5"}"#,
        )
        .unwrap();
        assert_eq!(page.models, vec!["claude-haiku-5-5", "claude-sonnet-5-5"]);
        assert_eq!(
            page.next.unwrap().as_str(),
            "https://api.anthropic.com/v1/models?limit=100&after_id=claude-sonnet-5-5"
        );

        let account = "0123456789abcdef0123456789abcdef";
        let cloudflare = config(Service::Cloudflare, account, "k");
        let url = models_url(&cloudflare).unwrap();
        let page = parse_models_page(
            &cloudflare,
            &url,
            1,
            r#"{"success":true,"result":[
                {"id":"@cf/google/gemma-4-26b-a4b-it","architecture":{"input_modalities":["text"],"output_modalities":["text"]},"supported_features":["json_mode"]},
                {"id":"@cf/qwen/qwen3.8-27b","input_modalities":["text"],"output_modalities":["text"],"supported_parameters":["response_format"]},
                {"id":"@cf/meta/llama-image","architecture":{"input_modalities":["text"],"output_modalities":["text"]}}
            ],"result_info":{"total_pages":2}}"#,
        )
        .unwrap();
        assert_eq!(
            page.models,
            vec!["@cf/google/gemma-4-26b-a4b-it", "@cf/qwen/qwen3.8-27b"]
        );
        assert!(page.next.unwrap().as_str().ends_with("per_page=100&page=2"));

        let failed = parse_models_page(&cloudflare, &url, 1, r#"{"success":false}"#);
        assert_eq!(failed.unwrap_err().to_string(), "Model search failed");
        assert!(parse_models_page(&cloudflare, &url, 1, "not json").is_err());
        assert!(parse_models_page(&cloudflare, &url, 1, "[]").is_err());
    }

    #[test]
    fn fingerprints_model_catalog_and_expires_like_tv() {
        let openai = config(Service::OpenAi, "", "sk-1");
        let url = models_url(&openai).unwrap();
        let source = fingerprint(&openai, &url);
        assert_eq!(source.len(), 64);
        assert!(
            source
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
        );

        let other_key = config(Service::OpenAi, "", "sk-2");
        assert_ne!(fingerprint(&other_key, &url), source);
        let gemini = config(Service::Gemini, "", "sk-1");
        assert_ne!(fingerprint(&gemini, &url), source);
        assert_eq!(fingerprint(&openai, &url), source);

        let now = 100_000_000;
        assert!(!is_fresh(0, false, now));
        assert!(is_fresh(now - REFRESH_INTERVAL_MS + 1, false, now));
        assert!(!is_fresh(now - REFRESH_INTERVAL_MS, false, now));
        assert!(is_fresh(now - RETRY_INTERVAL_MS + 1, true, now));
        assert!(!is_fresh(now - RETRY_INTERVAL_MS, true, now));
        assert!(!is_fresh(now + 1, false, now));
    }
}
