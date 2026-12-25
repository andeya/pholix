//! 翻译：后端选择、ChatGPT 会话、缓存与模型目录。
//!
//! 从 `app.rs` 拆出；对 `app` 内其它子模块经 `app.rs` 再导出可见。

use super::*;

/// 翻译整份字幕：按设置页启用的服务顺序尝试，每个服务按能力批量翻译，
/// 全部失败返回最后一个错误；成功时同时返回命中的配置下标。
/// 一次翻译尝试的后端：普通服务配置或 ChatGPT 账号。
#[derive(Debug, Clone)]
pub(crate) enum TranslationBackend {
    Config(pholix_subtitle::translate::Config),
    ChatGpt(ChatGptSession),
}

/// ChatGPT 账号翻译会话；刷新或作废后的账号状态随任务返回。
#[derive(Debug, Clone)]
pub(crate) struct ChatGptSession {
    pub(crate) client_id: String,
    pub(crate) token: pholix_subtitle::translate::chatgpt::Token,
    pub(crate) account: pholix_subtitle::translate::chatgpt::AccountState,
    pub(crate) model: Option<String>,
}

impl TranslationBackend {
    pub(crate) fn service(&self) -> pholix_subtitle::translate::Service {
        match self {
            Self::Config(config) => config.service,
            Self::ChatGpt(_) => pholix_subtitle::translate::Service::ChatGpt,
        }
    }
}

/// 内存中保留的翻译缓存条数。
pub(crate) const TRANSLATION_CACHE_MEMORY: usize = 8;
/// 磁盘翻译缓存最多保留的文件数（TV `SubtitleTranslationCache.MAX_FILES`）。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const TRANSLATION_CACHE_FILES: usize = 32;
/// 单个翻译缓存文件上限（TV `SubtitleTranslationCache.MAX_FILE_BYTES`）。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const TRANSLATION_CACHE_MAX_BYTES: usize = 4 * 1024 * 1024;

/// 磁盘上的译文条目。
#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct CachedCue {
    pub(crate) start: f64,
    pub(crate) end: f64,
    pub(crate) text: String,
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn read_translation_cache(
    _key: &str,
    _expected: usize,
) -> Option<Vec<pholix_subtitle::Cue>> {
    None
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn write_translation_cache(_key: &str, _cues: &[pholix_subtitle::Cue]) {}

/// ChatGPT 账号翻译一批文本（TV `ChatGptSubtitleTranslation`）：逐条流式请求。
pub(crate) fn translate_texts_chatgpt(
    client: &pholix_net::http::HttpClient,
    session: &mut ChatGptSession,
    texts: &[String],
    language: &str,
    task: &TranslationTask,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate::chatgpt;

    if texts.is_empty() {
        return Ok(Vec::new());
    }
    refresh_chatgpt_token(client, session)?;
    if session.model.is_none() {
        let request = chatgpt::models_request(&session.token.access);
        let (status, body) = send_chatgpt_request(client, &request)?;
        if status == 401 {
            expire_chatgpt_token(session);
            return Err(chatgpt::AuthError::NotConnected.to_string());
        }
        if !(200..300).contains(&status) {
            return Err(chatgpt::error_for(status, &body).to_string());
        }
        session.model = Some(chatgpt::parse_models(&body).map_err(|error| error.to_string())?);
    }
    let model = session.model.clone().unwrap_or_default();
    let total = texts.len();
    let mut translated = Vec::with_capacity(total);
    for text in texts {
        ensure_not_cancelled(task)?;
        let request = chatgpt::translate_request(&session.token.access, &model, text, language);
        let (status, body) = send_chatgpt_request(client, &request)?;
        if status == 401 {
            expire_chatgpt_token(session);
            return Err(chatgpt::AuthError::NotConnected.to_string());
        }
        if !(200..300).contains(&status) {
            return Err(chatgpt::error_for(status, &body).to_string());
        }
        let result = chatgpt::parse_stream(&body).map_err(|error| error.to_string())?;
        if result.trim().is_empty() {
            return Err(pholix_ui::t!("translate.err_empty").to_owned());
        }
        translated.push(result);
        task.report(translated.len(), total);
    }
    Ok(translated)
}

/// 访问令牌剩余不足 1 分钟时刷新；刷新失效或缺少套餐权限时更新账号状态。
pub(crate) fn refresh_chatgpt_token(
    client: &pholix_net::http::HttpClient,
    session: &mut ChatGptSession,
) -> Result<(), String> {
    use pholix_subtitle::translate::chatgpt;

    let now_ms = u64::try_from(now_millis()).unwrap_or(0);
    if session.token.expiry_ms > now_ms.saturating_add(60_000) {
        return Ok(());
    }
    let request = pholix_subtitle::service::Request {
        method: pholix_subtitle::service::Method::Post,
        url: chatgpt::oauth_url("token"),
        headers: Vec::new(),
        body: Some(pholix_subtitle::service::RequestBody::Form(vec![
            ("grant_type".to_owned(), "refresh_token".to_owned()),
            ("client_id".to_owned(), session.client_id.clone()),
            ("resource".to_owned(), chatgpt::RESOURCE.to_owned()),
            ("refresh_token".to_owned(), session.token.refresh.clone()),
        ])),
    };
    let (status, body) = send_chatgpt_request(client, &request)?;
    if !(200..300).contains(&status) {
        let code = chatgpt::oauth_error_code(&body);
        if chatgpt::is_invalid_refresh(&code) {
            session.account.sign_in_required(&session.client_id, false);
            return Err(chatgpt::AuthError::NotConnected.to_string());
        }
        return Err(chatgpt::AuthError::OAuth { status, code }.to_string());
    }
    match chatgpt::parse_token_response(&body, &session.token.identity, now_ms)
        .map_err(|error| error.to_string())?
    {
        chatgpt::TokenGrant::Granted(token) => {
            session.account.refreshed(&session.client_id, token.clone());
            session.token = token;
            Ok(())
        }
        chatgpt::TokenGrant::PermissionMissing => {
            session.account.sign_in_required(&session.client_id, true);
            Err(chatgpt::AuthError::PermissionMissing.to_string())
        }
    }
}

/// 服务端拒绝访问令牌时清零过期时间，下次翻译强制刷新。
pub(crate) fn expire_chatgpt_token(session: &mut ChatGptSession) {
    if session
        .account
        .expire_access_token(&session.client_id, &session.token.access)
        .is_ok()
    {
        session.token.expiry_ms = 0;
    }
}

/// 发送 ChatGPT 账号请求（流式响应整段读入，超时放宽到 30 秒）。
pub(crate) fn send_chatgpt_request(
    client: &pholix_net::http::HttpClient,
    request: &pholix_subtitle::service::Request,
) -> Result<(u16, String), String> {
    use pholix_subtitle::service::Method;

    let mut options = pholix_net::options::RequestOptions {
        method: match request.method {
            Method::Get => "GET".to_owned(),
            Method::Post => "POST".to_owned(),
        },
        timeout_ms: 30_000,
        redirect: false,
        ..pholix_net::options::RequestOptions::default()
    };
    for (name, value) in &request.headers {
        options.headers.insert(name.clone(), value.clone());
    }
    if let Some(body) = &request.body {
        options
            .headers
            .insert("content-type".to_owned(), body.content_type().to_owned());
        options.body = Some(body.as_text());
    }
    let response = client
        .execute(&pholix_net::http::Request {
            url: request.url.clone(),
            options,
        })
        .map_err(|error| error.to_string())?;
    Ok((response.status, response.text()))
}

/// 翻译连通测试的例句（TV `SubtitleTranslationProbe.sample`）。
pub(crate) fn translation_probe_sample(language: &str) -> &'static str {
    if language == "en" {
        "早安。請把門關上。"
    } else {
        "Good morning. Please close the door."
    }
}

/// 用一句例句测试翻译配置（TV `SubtitleTranslationProbe.run`）。
pub(crate) fn probe_translation(
    config: &pholix_subtitle::translate::Config,
    text: &str,
    language: &str,
) -> Result<String, String> {
    use pholix_subtitle::translate;

    let request =
        translate::request_for(config, text, language).map_err(|error| error.to_string())?;
    let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| error.to_string())?;
    let body = send_translation_request(&client, config.service, &request)?;
    translate::parse_for(config, &body).map_err(|error| error.to_string())
}

/// 模型目录内存缓存容量（TV `TranslationModelCatalog.cache` 的 LruCache 大小）。
pub(crate) const MODEL_CATALOG_CAPACITY: usize = 16;

/// 模型目录快照：上次成功/失败时的模型列表与检查时间（TV `Snapshot`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ModelSnapshot {
    pub(crate) models: Vec<String>,
    pub(crate) checked_ms: i64,
    pub(crate) failed: bool,
}

/// 原生端持久化的模型目录快照（每个服务只保留最近一次成功的来源）。
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct StoredModelSnapshot {
    pub(crate) source: String,
    pub(crate) models: Vec<String>,
    pub(crate) checked_ms: i64,
}

/// 模型目录持久化文件：`<data>/translation-models.json`。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn translation_models_path() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    catalog::data_dir().map(|dir| dir.join("translation-models.json"))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn load_model_snapshots() -> std::collections::BTreeMap<String, StoredModelSnapshot> {
    let Some(path) = translation_models_path() else {
        return std::collections::BTreeMap::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return std::collections::BTreeMap::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// 读取某服务最近一次成功且来源一致的模型目录（TV `snapshot`）。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn load_model_snapshot(
    service: pholix_subtitle::translate::Service,
    source: &str,
) -> Option<ModelSnapshot> {
    let stored = load_model_snapshots().remove(service.name())?;
    if stored.source != source {
        return None;
    }
    Some(ModelSnapshot {
        models: stored.models,
        checked_ms: stored.checked_ms,
        failed: false,
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn load_model_snapshot(
    _service: pholix_subtitle::translate::Service,
    _source: &str,
) -> Option<ModelSnapshot> {
    None
}

/// 保存某服务最近一次成功的模型目录（TV `saveSnapshot`）。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn save_model_snapshot(
    service: pholix_subtitle::translate::Service,
    source: &str,
    models: &[String],
    checked_ms: i64,
) {
    let Some(path) = translation_models_path() else {
        return;
    };
    let mut all = load_model_snapshots();
    all.insert(
        service.name().to_owned(),
        StoredModelSnapshot {
            source: source.to_owned(),
            models: models.to_vec(),
            checked_ms,
        },
    );
    let Ok(text) = serde_json::to_string(&all) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, text);
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn save_model_snapshot(
    _service: pholix_subtitle::translate::Service,
    _source: &str,
    _models: &[String],
    _checked_ms: i64,
) {
}

/// 拉取翻译服务的模型列表（最多 `MAX_PAGES` 页）；任一页失败即视为失败。
pub(crate) fn fetch_translation_models(
    config: &pholix_subtitle::translate::Config,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate::models;

    let Some(first) = models::models_url(config) else {
        return Ok(Vec::new());
    };
    let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| error.to_string())?;
    let mut collected = Vec::new();
    let mut next = Some(first.clone());
    let mut page = 1;
    while let Some(url) = next.take() {
        let request = models::models_request(config, &url);
        let (status, body) = send_subtitle_request(&client, &request)?;
        if !(200..300).contains(&status) {
            return Err(pholix_ui::tf!(
                "translate.err_models_http",
                ("status", &status)
            ));
        }
        if body.len() > models::MAX_RESPONSE_BYTES {
            return Err(pholix_ui::t!("translate.err_models_too_large").to_owned());
        }
        let parsed =
            models::parse_models_page(config, &first, page, &body).map_err(|e| e.to_string())?;
        for model in parsed.models {
            if !collected.contains(&model) {
                collected.push(model);
            }
        }
        next = parsed.next;
        page += 1;
        if page > models::MAX_PAGES {
            break;
        }
    }
    Ok(collected)
}
