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
    Failed(String),
}

/// 首页：分类与推荐列表。
#[cfg(not(target_arch = "wasm32"))]
pub fn home(site: Site, wake: Option<Waker>) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let query = pholix_spider::plain::home_query(&site)?;
        let result =
            with_client(|client| pholix_spider::plain::fetch_result(client, &query, &site))?;
        Ok(Loaded::Page(Box::new(result)))
    })
}

/// 分类第一页。
#[cfg(not(target_arch = "wasm32"))]
pub fn category(site: Site, tid: String, wake: Option<Waker>) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let extend = std::collections::BTreeMap::new();
        let query = pholix_spider::plain::category_query(&site, &tid, "1", &extend)?;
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
pub fn category(_site: Site, _tid: String, _wake: Option<Waker>) -> Option<Receiver<Loaded>> {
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
