//! 拉取站点首页/分类/详情；网络线程通过 channel 回传，UI 线程只做非阻塞轮询。
//!
//! 浏览器目标在 M6 接入 `fetch` 前返回不可用，不阻塞编译。

#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc;
use std::sync::mpsc::Receiver;

use rune::Waker;

use pholix_core::model::{Result as VodResult, Site, Vod};

/// 后台任务结果。
#[derive(Debug)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub enum Loaded {
    /// 首页或分类载荷。
    Page(Box<VodResult>),
    /// 详情载荷里的第一部影片。
    Detail(Box<Vod>),
    /// `playerContent` 载荷（播放地址、请求头与解析标记）。
    Play(Box<VodResult>),
    /// 跨站搜索结果。
    Search(Vec<SearchHit>),
    /// JSON 解析服务返回的真实播放地址。
    Parsed {
        url: String,
        header: std::collections::BTreeMap<String, String>,
    },
    Failed(String),
}

/// 首页：分类与推荐列表。
#[cfg(not(target_arch = "wasm32"))]
pub fn home(site: Site, wake: Option<Waker>) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let query = pholix_spider::plain::home_query(&site)?;
        let result = with_client(|client| {
            let result = pholix_spider::plain::fetch_result(client, &query, &site)?;
            pholix_spider::plain::fetch_pic(client, &site, result)
        })?;
        Ok(Loaded::Page(Box::new(result)))
    })
}

/// 分类第一页。
#[cfg(not(target_arch = "wasm32"))]
pub fn category(
    site: Site,
    tid: String,
    extend: std::collections::BTreeMap<String, String>,
    page: String,
    wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let query = pholix_spider::plain::category_query(&site, &tid, &page, &extend)?;
        let result =
            with_client(|client| pholix_spider::plain::fetch_result(client, &query, &site))?;
        Ok(Loaded::Page(Box::new(result)))
    })
}

/// 详情；载荷里没有 `list` 时返回空详情错误。
#[cfg(not(target_arch = "wasm32"))]
pub fn detail(site: Site, id: String, wake: Option<Waker>) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let query = pholix_spider::plain::detail_query(&site, &id)?;
        let result =
            with_client(|client| pholix_spider::plain::fetch_result(client, &query, &site))?;
        let vod = result
            .list
            .into_iter()
            .next()
            .ok_or_else(|| pholix_spider::SpiderError::new("详情为空"))?;
        Ok(Loaded::Detail(Box::new(vod)))
    })
}

/// 一条跨站搜索结果。
#[derive(Debug, Clone)]
pub struct SearchHit {
    pub site: Site,
    pub vod: Vod,
}

/// 并发搜索所有可搜索的普通站点，结果按站点顺序合并；单站失败不影响其它站。
#[cfg(not(target_arch = "wasm32"))]
pub fn search_all(
    sites: Vec<Site>,
    keyword: String,
    wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let targets: Vec<Site> = sites
            .into_iter()
            .filter(|site| site.searchable != Some(0) && !pholix_spider::plain::is_spider(site))
            .collect();
        let mut hits: Vec<SearchHit> = Vec::new();
        std::thread::scope(|scope| {
            let handles: Vec<_> = targets
                .into_iter()
                .map(|site| {
                    let keyword = keyword.clone();
                    scope.spawn(move || {
                        let query =
                            pholix_spider::plain::search_query(&site, &keyword, false, "1").ok()?;
                        let result = with_client(|client| {
                            let result = pholix_spider::plain::fetch_result(client, &query, &site)?;
                            pholix_spider::plain::fetch_pic(client, &site, result)
                        })
                        .ok()?;
                        Some((site, result))
                    })
                })
                .collect();
            for handle in handles {
                let Ok(Some((site, result))) = handle.join() else {
                    continue;
                };
                hits.extend(result.list.into_iter().map(|vod| SearchHit {
                    site: site.clone(),
                    vod,
                }));
            }
        });
        Ok(Loaded::Search(hits))
    })
}

#[cfg(target_arch = "wasm32")]
/// 浏览器目标尚未接入 `fetch`。
pub fn search_all(
    _sites: Vec<Site>,
    _keyword: String,
    _wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    None
}

/// 调用 type 1 JSON 解析服务：`<parse.url><web_url>`，返回 `url` 或 `data.url`。
///
/// 请求头优先级与 TV 一致：响应里的 `header` → 解析器 `ext.header` → 站点请求头。
#[cfg(not(target_arch = "wasm32"))]
pub fn parse_json(
    parse: pholix_core::model::Parse,
    web_url: String,
    headers: std::collections::BTreeMap<String, String>,
    wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let request_url = format!("{}{}", parse.url, web_url);
        let mut options = pholix_net::options::RequestOptions::default();
        for (name, value) in &headers {
            options.headers.insert(name.clone(), value.clone());
        }
        for (name, value) in parse.ext.iter().flat_map(|ext| &ext.header) {
            options.headers.insert(name.clone(), value.clone());
        }
        let mut request = pholix_net::http::Request::new(request_url);
        request.options = options;
        let response = with_client(|client| {
            client
                .execute(&request)
                .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))
        })?;
        let body = response.text();
        let value: serde_json::Value = serde_json::from_str(&body)
            .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))?;
        let url = value
            .get("url")
            .and_then(serde_json::Value::as_str)
            .filter(|url| !url.is_empty())
            .or_else(|| {
                value
                    .get("data")
                    .and_then(|data| data.get("url"))
                    .and_then(serde_json::Value::as_str)
            })
            .filter(|url| !url.is_empty())
            .ok_or_else(|| pholix_spider::SpiderError::new("解析服务没有返回地址"))?;
        let mut header = std::collections::BTreeMap::new();
        if let Some(object) = value.get("header").and_then(serde_json::Value::as_object) {
            for (name, value) in object {
                if let Some(value) = value.as_str() {
                    header.insert(name.clone(), value.to_owned());
                }
            }
        }
        if header.is_empty() {
            for (name, value) in parse.ext.iter().flat_map(|ext| &ext.header) {
                header.insert(name.clone(), value.clone());
            }
        }
        if header.is_empty() {
            header = headers;
        }
        Ok(Loaded::Parsed {
            url: url.to_owned(),
            header,
        })
    })
}

#[cfg(target_arch = "wasm32")]
/// 浏览器目标尚未接入 `fetch`。
pub fn parse_json(
    _parse: pholix_core::model::Parse,
    _web_url: String,
    _headers: std::collections::BTreeMap<String, String>,
    _wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    None
}

/// type 4 站点的 `playerContent`；其它类型由调用方直接播放剧集地址。
#[cfg(not(target_arch = "wasm32"))]
pub fn player(
    site: Site,
    flag: String,
    id: String,
    wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let query = pholix_spider::plain::player_query(&site, &flag, &id)?
            .ok_or_else(|| pholix_spider::SpiderError::new("站点不需要 playerContent"))?;
        let result =
            with_client(|client| pholix_spider::plain::fetch_result(client, &query, &site))?;
        Ok(Loaded::Play(Box::new(result)))
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn(
    wake: Option<Waker>,
    job: impl FnOnce() -> Result<Loaded, pholix_spider::SpiderError> + Send + 'static,
) -> Option<Receiver<Loaded>> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("pholix-catalog".to_owned())
        .spawn(move || {
            let result = job().unwrap_or_else(|error| Loaded::Failed(error.to_string()));
            let _ = tx.send(result);
            if let Some(wake) = wake {
                wake();
            }
        })
        .ok()?;
    Some(rx)
}

/// 拉取 B 站弹幕：页面 HTML → `cid` → 评论 XML → 解析。
#[cfg(not(target_arch = "wasm32"))]
pub fn danmaku(url: String, wake: Option<Waker>) -> Option<Receiver<Vec<pholix_danmaku::Entry>>> {
    if !url.to_ascii_lowercase().contains("bilibili.com") {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("pholix-danmaku".to_owned())
        .spawn(move || {
            let headers = pholix_danmaku::headers();
            let entries = with_client(|client| {
                let page = get_with_headers(client, &url, &headers)?;
                let cid = pholix_danmaku::cid_from_html(&page)
                    .ok_or_else(|| pholix_spider::SpiderError::new("B 站页面没有 cid"))?;
                let xml = get_with_headers(client, &pholix_danmaku::comment_url(&cid), &headers)?;
                pholix_danmaku::parse_bili(&xml)
                    .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))
            })
            .unwrap_or_default();
            let _ = tx.send(entries);
            if let Some(wake) = wake {
                wake();
            }
        })
        .ok()?;
    Some(rx)
}

#[cfg(not(target_arch = "wasm32"))]
fn get_with_headers(
    client: &pholix_net::http::HttpClient,
    url: &str,
    headers: &[(&str, &str)],
) -> Result<String, pholix_spider::SpiderError> {
    let mut request = pholix_net::http::Request::new(url);
    for (name, value) in headers {
        request
            .options
            .headers
            .insert((*name).to_owned(), (*value).to_owned());
    }
    let response = client
        .execute(&request)
        .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))?;
    let text = response.text();
    if text.len() > pholix_danmaku::MAX_RESPONSE_BYTES {
        return Err(pholix_spider::SpiderError::new("弹幕响应超过 8 MiB"));
    }
    Ok(text)
}

/// 原生目标的通用 GET；wasm 暂无 `fetch`。
#[cfg(not(target_arch = "wasm32"))]
pub fn fetch_text(url: &str) -> Option<String> {
    with_client(|client| {
        client
            .get_text(url)
            .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))
    })
    .ok()
}

#[cfg(target_arch = "wasm32")]
pub fn fetch_text(_url: &str) -> Option<String> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn with_client<T>(
    run: impl FnOnce(&pholix_net::http::HttpClient) -> Result<T, pholix_spider::SpiderError>,
) -> Result<T, pholix_spider::SpiderError> {
    use std::sync::OnceLock;

    static CLIENT: OnceLock<Result<pholix_net::http::HttpClient, String>> = OnceLock::new();
    let client = CLIENT.get_or_init(|| {
        pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
            .map_err(|error| error.to_string())
    });
    match client {
        Ok(client) => run(client),
        Err(error) => Err(pholix_spider::SpiderError::new(error.clone())),
    }
}

#[cfg(target_arch = "wasm32")]
/// 浏览器目标尚未接入 `fetch`。
pub fn home(_site: Site, _wake: Option<Waker>) -> Option<Receiver<Loaded>> {
    None
}

#[cfg(target_arch = "wasm32")]
/// 浏览器目标尚未接入 `fetch`。
pub fn category(
    _site: Site,
    _tid: String,
    _extend: std::collections::BTreeMap<String, String>,
    _page: String,
    _wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    None
}

#[cfg(target_arch = "wasm32")]
/// 浏览器目标尚未接入 `fetch`。
pub fn detail(_site: Site, _id: String, _wake: Option<Waker>) -> Option<Receiver<Loaded>> {
    None
}

#[cfg(target_arch = "wasm32")]
/// 浏览器目标尚未接入 `fetch`。
pub fn player(
    _site: Site,
    _flag: String,
    _id: String,
    _wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    None
}

#[cfg(target_arch = "wasm32")]
#[allow(dead_code)]
fn spawn(
    _wake: Option<Waker>,
    _job: impl FnOnce() -> Result<Loaded, pholix_spider::SpiderError> + Send + 'static,
) -> Option<Receiver<Loaded>> {
    None
}
