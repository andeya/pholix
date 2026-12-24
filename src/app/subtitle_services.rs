//! 字幕站与翻译服务的网络层：搜索、下载、翻译请求与缓存。

use super::*;

pub(crate) fn subtitle_client() -> Result<pholix_net::http::HttpClient, String> {
    pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| pholix_ui::tf!("subtitle.err_search_failed", ("error", &error)))
}
/// 字幕翻译目标语言：本地设置 → 配置 `targetLanguage` → 当前界面语言（TV `getTargetLanguage`）。
pub(crate) fn subtitle_translate_language(settings: &Settings) -> String {
    let local = settings.subtitle_translate_lang.trim();
    if let Some(language) = pholix_subtitle::translate::normalize_target_language(local) {
        return language.to_owned();
    }
    let configured = settings.config_translation.target_language.trim();
    if let Some(language) = pholix_subtitle::translate::normalize_target_language(configured) {
        return language.to_owned();
    }
    let locale = pholix_ui::i18n::current_locale();
    if locale.starts_with("zh-Hant") {
        "zh-TW".to_owned()
    } else if locale.starts_with("zh") {
        "zh-CN".to_owned()
    } else {
        "en".to_owned()
    }
}
pub(crate) fn search_shooter(
    query: &pholix_subtitle::service::Query,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) = send_subtitle_request(&client, &service::shooter_request(&query.title))?;
    Ok(service::parse_shooter(status, &text, &query.title)
        .map_err(|error| error.to_string())?
        .items)
}
pub(crate) fn search_xunlei(
    query: &pholix_subtitle::service::Query,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) = send_subtitle_request(&client, &service::xunlei_request(query))?;
    Ok(
        service::parse_xunlei(status, &text, &query.xunlei_keyword())
            .map_err(|error| error.to_string())?
            .items,
    )
}
pub(crate) fn search_subtitle_db_page(
    query: &pholix_subtitle::service::Query,
    offset: u32,
) -> Result<(Vec<pholix_subtitle::service::Item>, Option<u32>), String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) =
        send_subtitle_request(&client, &service::subtitle_db_request(query, offset, ""))?;
    let page = service::parse_subtitle_db(status, &text, offset, query)
        .map_err(|error| error.to_string())?;
    let next = (page.next_offset > 0).then_some(page.next_offset);
    Ok((page.items, next))
}
/// 字幕下载请求头：只有 SubSource 需要密钥。
#[cfg_attr(
    target_arch = "wasm32",
    allow(dead_code, reason = "wasm 暂未接入字幕下载")
)]
pub(crate) fn subtitle_download_headers(
    url: &str,
    subsource_key: &str,
) -> std::collections::BTreeMap<String, String> {
    let mut headers = std::collections::BTreeMap::new();
    if url.contains("api.subsource.net") && !subsource_key.trim().is_empty() {
        headers.insert("X-API-Key".to_owned(), subsource_key.trim().to_owned());
    }
    headers
}
/// 下载字幕正文；SubSource 的下载端点需要 `X-API-Key`。
pub(crate) fn fetch_subtitle_bytes(url: &str, subsource_key: &str) -> Result<Vec<u8>, String> {
    let client = subtitle_client()?;
    let options = pholix_net::options::RequestOptions {
        headers: subtitle_download_headers(url, subsource_key),
        ..pholix_net::options::RequestOptions::default()
    };
    client
        .execute(&pholix_net::http::Request {
            url: url.to_owned(),
            options,
        })
        .map(|response| response.body)
        .map_err(|error| error.to_string())
}
pub(crate) fn search_sub_source(
    query: &pholix_subtitle::service::Query,
    key: &str,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) =
        send_subtitle_request(&client, &service::sub_source_search_request(key, query))?;
    let Some(movie_id) = service::parse_sub_source_movies(status, &text, query)
        .map_err(|error| error.to_string())?
    else {
        return Ok(Vec::new());
    };
    let (status, text) =
        send_subtitle_request(&client, &service::sub_source_list_request(key, &movie_id))?;
    Ok(service::parse_sub_source(status, &text, query)
        .map_err(|error| error.to_string())?
        .items)
}
/// ASSRT 镜像站：按 host 顺序尝试，拿到第一条结果即停。
pub(crate) fn search_assrt_mirror(
    query: &pholix_subtitle::service::Query,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let mut error = pholix_ui::t!("subtitle.err_assrt_not_found").to_owned();
    for request in service::assrt_mirror_search_requests(&query.title) {
        match send_subtitle_request(&client, &request).and_then(|(status, text)| {
            service::parse_assrt_mirror(status, &text, &request.url)
                .map_err(|error| error.to_string())
        }) {
            Ok(page) if !page.items.is_empty() => return Ok(page.items),
            Ok(_) => {}
            Err(message) => error = message,
        }
    }
    Err(error)
}
/// 有 token 时走 ASSRT API：搜索页缺文件地址的条目再查详情补齐。
pub(crate) fn search_assrt_page(
    query: &pholix_subtitle::service::Query,
    token: &str,
    offset: u32,
) -> Result<(Vec<pholix_subtitle::service::Item>, Option<u32>), String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let mut last_error = pholix_ui::t!("subtitle.err_assrt_not_found").to_owned();
    for request in service::assrt_search_requests(token, query, offset) {
        match send_subtitle_request(&client, &request).and_then(|(status, text)| {
            service::parse_assrt_search(status, &text, offset).map_err(|error| error.to_string())
        }) {
            Ok(mut page) => {
                for index in 0..page.items.len().min(8) {
                    if !page.items[index].url.is_empty() {
                        continue;
                    }
                    if let Ok(detail) = fetch_assrt_detail(
                        &client,
                        token,
                        page.items[index].id,
                        &page.items[index].name,
                    ) {
                        page.items[index] = detail;
                    }
                }
                page.items.retain(|item| !item.url.is_empty());
                let next = (page.next_offset > 0).then_some(page.next_offset);
                return Ok((page.items, next));
            }
            Err(message) => last_error = message,
        }
    }
    // API 不可达时退回免密镜像页，至少还能拿到可直接下载的条目。
    search_assrt_mirror(query)
        .map(|items| (items, None))
        .map_err(|mirror| {
            if mirror.is_empty() {
                last_error
            } else {
                mirror
            }
        })
}
pub(crate) fn fetch_assrt_detail(
    client: &pholix_net::http::HttpClient,
    token: &str,
    id: u64,
    fallback_name: &str,
) -> Result<pholix_subtitle::service::Item, String> {
    use pholix_subtitle::service;
    let mut last_error = pholix_ui::t!("subtitle.err_assrt_detail_empty").to_owned();
    for request in service::assrt_detail_requests(token, id) {
        match send_subtitle_request(client, &request).and_then(|(status, text)| {
            service::parse_assrt_detail(status, &text, id, fallback_name)
                .map_err(|error| error.to_string())
        }) {
            Ok(page) => {
                if let Some(item) = page.items.into_iter().next() {
                    return Ok(item);
                }
            }
            Err(message) => last_error = message,
        }
    }
    Err(last_error)
}
pub(crate) fn search_gestdown(
    query: &pholix_subtitle::service::Query,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let Some(request) = service::gestdown_show_request(query) else {
        return Ok(Vec::new());
    };
    let client = subtitle_client()?;
    let (status, text) = send_subtitle_request(&client, &request)?;
    let Some(show_id) = service::parse_gestdown_shows(status, &text, &query.title)
        .map_err(|error| error.to_string())?
    else {
        return Ok(Vec::new());
    };
    let (status, text) = send_subtitle_request(
        &client,
        &service::gestdown_subtitle_request(&show_id, query),
    )?;
    Ok(service::parse_gestdown(status, &text, query)
        .map_err(|error| error.to_string())?
        .items)
}
pub(crate) fn search_subdl(
    query: &pholix_subtitle::service::Query,
    key: &str,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) = send_subtitle_request(&client, &service::subdl_request(key, query))?;
    Ok(service::parse_subdl(status, &text)
        .map_err(|error| error.to_string())?
        .items)
}
pub(crate) fn search_open_subtitles(
    query: &pholix_subtitle::service::Query,
    key: &str,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) =
        send_subtitle_request(&client, &service::open_subtitles_request(key, query))?;
    Ok(service::parse_open_subtitles(status, &text, query)
        .map_err(|error| error.to_string())?
        .items)
}
/// OpenSubtitles 下载接口：`file_id` → 真实 https 链接（TV `resolveOpenSubtitles`）。
pub(crate) fn resolve_open_subtitles_link(
    file_id: u64,
    key: &str,
    name: &str,
) -> Result<String, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) = send_subtitle_request(
        &client,
        &service::open_subtitles_download_request(key, file_id),
    )?;
    let item = service::Item {
        id: file_id,
        name: name.to_owned(),
        url: String::new(),
        language: String::new(),
        service: service::Service::OpenSubtitles,
    };
    Ok(service::parse_open_subtitles_file(status, &text, &item)
        .map_err(|error| error.to_string())?
        .url)
}
pub(crate) fn search_subtis(
    query: &pholix_subtitle::service::Query,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    if query.is_episode() {
        return Ok(Vec::new());
    }
    let client = subtitle_client()?;
    let (status, text) =
        send_subtitle_request(&client, &service::subtis_title_request(&query.title))?;
    let Some(slug) =
        service::parse_subtis_titles(status, &text).map_err(|error| error.to_string())?
    else {
        return Ok(Vec::new());
    };
    let (status, text) = send_subtitle_request(&client, &service::subtis_subtitle_request(&slug))?;
    Ok(service::parse_subtis(status, &text)
        .map_err(|error| error.to_string())?
        .items)
}
pub(crate) fn send_subtitle_response(
    client: &pholix_net::http::HttpClient,
    request: &pholix_subtitle::service::Request,
) -> Result<pholix_net::http::HttpResponse, String> {
    use pholix_subtitle::service::Method;

    let mut options = pholix_net::options::RequestOptions {
        method: match request.method {
            Method::Get => "GET".to_owned(),
            Method::Post => "POST".to_owned(),
        },
        timeout_ms: 8_000,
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
    client
        .execute(&pholix_net::http::Request {
            url: request.url.clone(),
            options,
        })
        .map_err(|error| error.to_string())
}
pub(crate) fn send_subtitle_request(
    client: &pholix_net::http::HttpClient,
    request: &pholix_subtitle::service::Request,
) -> Result<(u16, String), String> {
    let response = send_subtitle_response(client, request)?;
    Ok((response.status, response.text()))
}
/// 把非空字幕文本交给 `translate` 批量翻译，再按原下标填回；空文本与时间轴保持不变。
pub(crate) fn translate_cues_batched<F>(
    cues: &[pholix_subtitle::Cue],
    mut translate: F,
) -> Result<Vec<pholix_subtitle::Cue>, String>
where
    F: FnMut(&[String]) -> Result<Vec<String>, String>,
{
    let mut unique: Vec<String> = Vec::new();
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut slots: Vec<Option<usize>> = vec![None; cues.len()];
    for (index, cue) in cues.iter().enumerate() {
        let text = cue.text.trim();
        if text.is_empty() {
            continue;
        }
        let slot = if let Some(&slot) = seen.get(text) {
            slot
        } else {
            let slot = unique.len();
            unique.push(text.to_owned());
            seen.insert(text.to_owned(), slot);
            slot
        };
        slots[index] = Some(slot);
    }
    if unique.is_empty() {
        return Ok(cues.to_vec());
    }
    let translated = translate(&unique)?;
    if translated.len() != unique.len() {
        return Err(pholix_ui::t!("translate.err_count_mismatch").to_owned());
    }
    let mut result = cues.to_vec();
    for (index, slot) in slots.into_iter().enumerate() {
        if let Some(slot) = slot {
            result[index].text = translated[slot].clone();
        }
    }
    Ok(result)
}
/// 翻译任务已取消时提前结束请求。
pub(crate) fn ensure_not_cancelled(task: &TranslationTask) -> Result<(), String> {
    if task.cancelled() {
        Err(pholix_ui::t!("translate.err_cancelled").to_owned())
    } else {
        Ok(())
    }
}
/// 按设置生成翻译后端顺序：已启用且已登录的 ChatGPT 账号按优先级插入普通服务列表。
pub(crate) fn translation_backends(
    settings: &Settings,
    account: &pholix_subtitle::translate::chatgpt::AccountState,
) -> Vec<TranslationBackend> {
    use pholix_subtitle::translate::Service;

    let mut backends: Vec<TranslationBackend> = settings
        .translation_configs()
        .into_iter()
        .map(TranslationBackend::Config)
        .collect();
    if settings.translation_service_enabled(Service::ChatGpt)
        && let Some((client_id, token)) = account.active()
    {
        let before: Vec<Service> = settings
            .translation_service_order()
            .into_iter()
            .take_while(|service| *service != Service::ChatGpt)
            .collect();
        let index = backends
            .iter()
            .take_while(|backend| before.contains(&backend.service()))
            .count();
        backends.insert(
            index,
            TranslationBackend::ChatGpt(ChatGptSession {
                client_id: client_id.to_owned(),
                token: token.clone(),
                account: account.clone(),
                model: None,
            }),
        );
    }
    backends
}
/// 按顺序尝试各后端；ChatGPT 会话刷新/作废后的账号状态写入 `account_out`。
pub(crate) fn translate_backends(
    cues: &[pholix_subtitle::Cue],
    language: &str,
    backends: &[TranslationBackend],
    task: &TranslationTask,
    account_out: &mut Option<pholix_subtitle::translate::chatgpt::AccountState>,
) -> Result<(Vec<pholix_subtitle::Cue>, usize), String> {
    if backends.is_empty() {
        return Err(pholix_ui::t!("translate.err_services_disabled").to_owned());
    }
    ensure_not_cancelled(task)?;
    let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| error.to_string())?;
    let mut last_error = pholix_ui::t!("translate.err_no_service").to_owned();
    for (index, backend) in backends.iter().enumerate() {
        ensure_not_cancelled(task)?;
        let result = match backend {
            TranslationBackend::Config(config) => translate_cues_batched(cues, |texts| {
                translate_texts(&client, config, texts, language, task)
            }),
            TranslationBackend::ChatGpt(session) => {
                let mut session = session.clone();
                let result = translate_cues_batched(cues, |texts| {
                    translate_texts_chatgpt(&client, &mut session, texts, language, task)
                });
                *account_out = Some(session.account.clone());
                result
            }
        };
        match result {
            Ok(translated) => return Ok((translated, index)),
            Err(error) => {
                ensure_not_cancelled(task)?;
                last_error = error;
            }
        }
    }
    Err(last_error)
}
/// 翻译缓存键：服务配置（服务名/地址/模型/密钥）+ 目标语言 + 原文时间轴与文本。
pub(crate) fn translation_cache_key(
    config: &pholix_subtitle::translate::Config,
    language: &str,
    cues: &[pholix_subtitle::Cue],
) -> String {
    let endpoint = config.url().map_or_else(String::new, |url| url.to_string());
    let model = config.model();
    translation_cache_key_parts(
        config.service.name(),
        &endpoint,
        &model,
        &config.key,
        language,
        cues,
    )
}
/// 后端对应的翻译缓存键；ChatGPT 账号按客户端 ID 区分。
pub(crate) fn translation_backend_cache_key(
    backend: &TranslationBackend,
    language: &str,
    cues: &[pholix_subtitle::Cue],
) -> String {
    match backend {
        TranslationBackend::Config(config) => translation_cache_key(config, language, cues),
        TranslationBackend::ChatGpt(session) => translation_cache_key_parts(
            pholix_subtitle::translate::Service::ChatGpt.name(),
            &session.client_id,
            "",
            "",
            language,
            cues,
        ),
    }
}
pub(crate) fn translation_cache_key_parts(
    service: &str,
    endpoint: &str,
    model: &str,
    key: &str,
    language: &str,
    cues: &[pholix_subtitle::Cue],
) -> String {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    for value in [service, endpoint, model, key, language] {
        hasher.update((value.len() as u64).to_be_bytes());
        hasher.update(value.as_bytes());
    }
    hasher.update((cues.len() as u64).to_be_bytes());
    for cue in cues {
        hasher.update(cue.start.to_bits().to_be_bytes());
        hasher.update(cue.end.to_bits().to_be_bytes());
        hasher.update((cue.text.len() as u64).to_be_bytes());
        hasher.update(cue.text.as_bytes());
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
/// 发一次翻译请求并检查状态码；429、DeepL 456 与 Google 挑战页映射为限流错误。
pub(crate) fn send_translation_request(
    client: &pholix_net::http::HttpClient,
    service: pholix_subtitle::translate::Service,
    request: &pholix_subtitle::service::Request,
) -> Result<String, String> {
    let response = send_subtitle_response(client, request)?;
    let status = response.status;
    let location = response.header("location").map(str::to_owned);
    if pholix_subtitle::translate::retry::is_rate_limited(
        service,
        status,
        location.as_deref(),
        &request.url,
    ) {
        return Err(pholix_subtitle::translate::Error::RateLimited.to_string());
    }
    if !(200..300).contains(&status) {
        return Err(pholix_ui::tf!("translate.err_http", ("status", &status)));
    }
    Ok(response.text())
}
/// 翻译缓存目录：与数据库同级的 `translation-cache/`。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn translation_cache_dir() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    history_path().and_then(|path| path.parent().map(|parent| parent.join("translation-cache")))
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_translation_cache(
    key: &str,
    expected: usize,
) -> Option<Vec<pholix_subtitle::Cue>> {
    let dir = translation_cache_dir()?;
    let path = dir.join(format!("{key}.json"));
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > TRANSLATION_CACHE_MAX_BYTES as u64 {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    let cached: Vec<CachedCue> = serde_json::from_str(&text).ok()?;
    if cached.len() != expected {
        return None;
    }
    Some(
        cached
            .into_iter()
            .map(|cue| pholix_subtitle::Cue {
                start: cue.start,
                end: cue.end,
                text: cue.text,
            })
            .collect(),
    )
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn write_translation_cache(key: &str, cues: &[pholix_subtitle::Cue]) {
    let Some(dir) = translation_cache_dir() else {
        return;
    };
    let cached: Vec<CachedCue> = cues
        .iter()
        .map(|cue| CachedCue {
            start: cue.start,
            end: cue.end,
            text: cue.text.clone(),
        })
        .collect();
    let Ok(text) = serde_json::to_string(&cached) else {
        return;
    };
    if text.len() > TRANSLATION_CACHE_MAX_BYTES || std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if std::fs::write(dir.join(format!("{key}.json")), text).is_err() {
        return;
    }
    trim_translation_cache(&dir);
}
/// 超过文件数上限时按修改时间删除最旧的缓存。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn trim_translation_cache(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, path))
        })
        .collect();
    if files.len() <= TRANSLATION_CACHE_FILES {
        return;
    }
    let excess = files.len().saturating_sub(TRANSLATION_CACHE_FILES);
    files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, path) in files.into_iter().take(excess) {
        let _ = std::fs::remove_file(path);
    }
}
/// 按服务能力翻译一批文本（TV `translateSegments`）：DeepL/Custom 16 条一批，
/// Gemini 与官方 OpenAI 编号批量 8 条，其余逐条。
pub(crate) fn translate_texts(
    client: &pholix_net::http::HttpClient,
    config: &pholix_subtitle::translate::Config,
    texts: &[String],
    language: &str,
    task: &TranslationTask,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate::{self, Service};

    if texts.is_empty() {
        return Ok(Vec::new());
    }
    if config.service == Service::DeepL {
        return translate_deep_l(client, config, texts, language, task);
    }
    if config.service == Service::Custom {
        return translate_custom(client, config, texts, language, task);
    }
    if translate::uses_numbered_batches(config) {
        return translate_numbered(client, config, texts, language, task);
    }
    translate_one_by_one(client, config, texts, language, task)
}
/// DeepL：按服务返回的条数推进窗口。
pub(crate) fn translate_deep_l(
    client: &pholix_net::http::HttpClient,
    config: &pholix_subtitle::translate::Config,
    texts: &[String],
    language: &str,
    task: &TranslationTask,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate;

    let total = texts.len();
    let mut translated = Vec::with_capacity(total);
    let mut start = 0;
    while start < texts.len() {
        ensure_not_cancelled(task)?;
        let (request, count) = translate::deep_l_batch_request(config, &texts[start..], language)
            .map_err(|error| error.to_string())?;
        let body = send_translation_request(client, config.service, &request)?;
        let batch = translate::parse_deep_l(&body, count).map_err(|error| error.to_string())?;
        translated.extend(batch);
        start += count;
        task.report(translated.len(), total);
    }
    Ok(translated)
}
/// 自建服务：按配置的批量大小整块请求。
pub(crate) fn translate_custom(
    client: &pholix_net::http::HttpClient,
    config: &pholix_subtitle::translate::Config,
    texts: &[String],
    language: &str,
    task: &TranslationTask,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate;

    let total = texts.len();
    let mut translated = Vec::with_capacity(total);
    for chunk in texts.chunks(translate::batch_size(config)) {
        ensure_not_cancelled(task)?;
        let request = translate::subtitle_batch_request(config, chunk, language)
            .map_err(|error| error.to_string())?;
        let body = send_translation_request(client, config.service, &request)?;
        let batch =
            translate::parse_custom(&body, chunk.len()).map_err(|error| error.to_string())?;
        translated.extend(batch);
        task.report(translated.len(), total);
    }
    Ok(translated)
}
/// 带序号回包的批量服务：解析后按序号对位。
pub(crate) fn translate_numbered(
    client: &pholix_net::http::HttpClient,
    config: &pholix_subtitle::translate::Config,
    texts: &[String],
    language: &str,
    task: &TranslationTask,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate;

    let total = texts.len();
    let mut translated = Vec::with_capacity(total);
    for chunk in texts.chunks(translate::batch_size(config)) {
        ensure_not_cancelled(task)?;
        let request = translate::subtitle_batch_request(config, chunk, language)
            .map_err(|error| error.to_string())?;
        let body = send_translation_request(client, config.service, &request)?;
        let json = translate::parse_for(config, &body).map_err(|error| error.to_string())?;
        let batch =
            translate::parse_numbered(&json, chunk.len()).map_err(|error| error.to_string())?;
        translated.extend(batch);
        task.report(translated.len(), total);
    }
    Ok(translated)
}
/// 逐条请求：空结果视为失败，避免静默丢字幕。
pub(crate) fn translate_one_by_one(
    client: &pholix_net::http::HttpClient,
    config: &pholix_subtitle::translate::Config,
    texts: &[String],
    language: &str,
    task: &TranslationTask,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate;

    let total = texts.len();
    let mut translated = Vec::with_capacity(total);
    for text in texts {
        ensure_not_cancelled(task)?;
        let request =
            translate::request_for(config, text, language).map_err(|error| error.to_string())?;
        let body = send_translation_request(client, config.service, &request)?;
        let result = translate::parse_for(config, &body).map_err(|error| error.to_string())?;
        if result.trim().is_empty() {
            return Err(pholix_ui::t!("translate.err_empty").to_owned());
        }
        translated.push(result);
        task.report(translated.len(), total);
    }
    Ok(translated)
}
