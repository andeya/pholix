//! 启动装配：宿主回调安装、调试 Spider 宿主与本地代理。
//!
//! 从 `app.rs` 拆出；对 `app` 内其它子模块经 `app.rs` 再导出可见。

use super::*;

pub(crate) fn setup(state: &mut AppState, waker: Waker) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        ensure_proxy_server(state.spider_tx.clone());
        install_dialog_handler(state.dialog_tx.clone(), waker.clone());
        install_web_handler(state.web_tx.clone(), waker.clone());
        install_toast_handler();
    }
    // 品牌图标：侧栏品牌块与首页页头共用同一张，全应用只此一个 logo。
    let brand =
        rune::ImageCache::new(waker.clone()).load(&include_bytes!("../../assets/icon-256.png")[..]);
    state.home.set_logo(brand.clone());
    state.brand_icon = Some(brand);
    // 后台线程的唤醒回调出错只丢一次唤醒，不把进程带走。
    let inner = waker;
    let guarded: Waker = Arc::new(move || {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| inner()));
    });
    set_waker(guarded.clone());
    state.wake = Wake(Some(guarded));
}

/// 应用自定义 UA：原生客户端与插件 `getUserAgent` 同步；Web 只能记录（浏览器禁止改 UA 头）。
pub(crate) fn apply_user_agent(value: &str) {
    pholix_net::set_user_agent(value);
    #[cfg(not(target_arch = "wasm32"))]
    {
        static INSTALLED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        INSTALLED.get_or_init(|| {
            pholix_js::set_user_agent_handler(Some(Arc::new(pholix_net::user_agent)));
        });
    }
}

/// 把插件线程的 `host.dialog` 接到 UI：请求进队列，线程阻塞等待用户结果或回调指令。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn install_dialog_handler(tx: mpsc::Sender<DialogRequest>, waker: Waker) {
    let tx = Arc::new(std::sync::Mutex::new(tx));
    let plain_tx = Arc::clone(&tx);
    let plain_waker = waker.clone();
    pholix_js::set_dialog_handler(Some(Arc::new(move |options: &str| {
        let (reply, response) = mpsc::channel();
        {
            let tx = plain_tx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if tx
                .send(DialogRequest {
                    options: options.to_owned(),
                    reply: Some(reply),
                    session: None,
                })
                .is_err()
            {
                return None;
            }
        }
        plain_waker();
        response.recv().ok().flatten()
    })));
    pholix_js::set_dialog_session_handler(Some(Arc::new(
        move |options: &str, _id: &str, session: DialogSession| {
            let tx = tx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if tx
                .send(DialogRequest {
                    options: options.to_owned(),
                    reply: None,
                    session: Some(session),
                })
                .is_err()
            {
                return false;
            }
            drop(tx);
            waker();
            true
        },
    )));
}

/// 把插件 `host.toast` 接到系统通知；通知不可用时保持只写日志缓冲。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn install_toast_handler() {
    pholix_js::set_toast_handler(Some(Arc::new(|message: &str| {
        if pholix_platform::notify::available() {
            pholix_platform::notify::post(
                "pholix-plugin-toast",
                pholix_ui::t!("plugins.toast_title"),
                message,
            );
        }
    })));
}

/// 把插件线程的 `host.openWeb` 接到 UI：校验并投递登录页，立即返回是否受理。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn install_web_handler(tx: mpsc::Sender<String>, waker: Waker) {
    let tx = Arc::new(std::sync::Mutex::new(tx));
    pholix_js::set_web_handler(Some(Arc::new(move |options: &str| {
        let Some(url) = pholix_js::web_url(options) else {
            return false;
        };
        let tx = tx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if tx.send(url).is_err() {
            return false;
        }
        drop(tx);
        waker();
        true
    })));
}

/// 遥控地址里的随机 token；只防误触，不代替局域网访问控制。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn remote_token() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    format!("{nanos:x}{:x}", std::process::id())
}

/// `/spider-api` 调试接口的宿主：读取 JS 插件源码并创建 `JsSpider`。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct SpiderDebugHost {
    play: mpsc::Sender<String>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) enum DebugSpider {
    Js(pholix_js::spider::JsSpider),
    Py(pholix_py::PySpider),
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct SpiderDebugInstance {
    spider: DebugSpider,
}

#[cfg(not(target_arch = "wasm32"))]
impl pholix_server::spider::SpiderInstance for SpiderDebugInstance {
    fn invoke(
        &mut self,
        method: &str,
        args: &str,
        timeout: std::time::Duration,
    ) -> Result<String, String> {
        match &self.spider {
            DebugSpider::Js(spider) => spider
                .invoke(method, args, Some(timeout))
                .map_err(|error| error.to_string()),
            // rustpython 无法中断执行，`timeout` 只对 JS 插件生效。
            DebugSpider::Py(spider) => spider
                .invoke(method, args)
                .map_err(|error| error.to_string()),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl pholix_server::spider::SpiderHost for SpiderDebugHost {
    fn root(&self) -> String {
        catalog::data_dir().map_or_else(String::new, |dir| dir.display().to_string())
    }

    fn history_root(&self) -> String {
        catalog::data_dir().map_or_else(String::new, |dir| {
            dir.join("cache")
                .join("spider-source-history")
                .display()
                .to_string()
        })
    }

    fn load(
        &self,
        api: &str,
        ext: &str,
        timeout: std::time::Duration,
    ) -> Result<pholix_server::spider::LoadedSpider, String> {
        let source = spider_debug_source(api)?;
        if pholix_server::spider::crawler_path(api).ends_with(".py") {
            let spider = pholix_py::PySpider::spawn(
                &source,
                pholix_py::PySpiderOptions {
                    api: api.to_owned(),
                    site_key: String::new(),
                    init: Some(catalog::convert_url(ext)),
                },
            )
            .map_err(|error| error.to_string())?;
            return Ok(pholix_server::spider::LoadedSpider::new(
                Box::new(SpiderDebugInstance {
                    spider: DebugSpider::Py(spider),
                }),
                pholix_server::spider::SpiderCancel::new(|| {}),
            ));
        }
        let url = catalog::convert_url(api);
        let spider = pholix_js::spider::JsSpider::spawn(
            &source,
            pholix_js::spider::JsSpiderOptions {
                site_key: String::new(),
                local_dir: catalog::data_dir(),
                init: Some(catalog::convert_url(ext)),
                url,
                node_route: String::new(),
                timeout,
            },
        )
        .map_err(|error| error.to_string())?;
        let cancel = spider.cancel_token();
        Ok(pholix_server::spider::LoadedSpider::new(
            Box::new(SpiderDebugInstance {
                spider: DebugSpider::Js(spider),
            }),
            pholix_server::spider::SpiderCancel::new(move || cancel.cancel()),
        ))
    }

    fn play(&self, url: &str) -> bool {
        self.play.send(url.to_owned()).is_ok()
    }
}

/// 调试插件源码：`file://` 或绝对路径读本机文件，其余按 HTTP(S) 下载。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spider_debug_source(api: &str) -> Result<String, String> {
    let path = api
        .strip_prefix("file://")
        .or_else(|| api.starts_with('/').then_some(api));
    if let Some(path) = path {
        return std::fs::read_to_string(path)
            .map_err(|error| pholix_ui::tf!("plugins.read_source_failed", ("error", &error)));
    }
    catalog::fetch_text(&catalog::convert_url(api))
        .ok_or_else(|| pholix_ui::t!("plugins.download_source_failed").to_owned())
}

/// 启动 `/proxy` 服务并把基址交给 JS 宿主；进程内只启动一次。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn ensure_proxy_server(spider_play: mpsc::Sender<String>) {
    use std::sync::{Arc, OnceLock};

    static SERVER: OnceLock<pholix_server::Server> = OnceLock::new();
    if SERVER.get().is_some() || !pholix_js::proxy_local_base().is_empty() {
        return;
    }
    let cache = Arc::new(pholix_server::cache::CacheStore::open(
        catalog::data_dir().map(|dir| dir.join("cache.json")),
    ));
    let images = Arc::new(pholix_server::image::ImageCache::new());
    let data_dir = catalog::data_dir();
    let ocr = data_dir
        .as_ref()
        .map(|dir| pholix_ocr::Engine::new(pholix_ocr::models_dir(dir)));
    let local = data_dir
        .clone()
        .map(pholix_server::local::LocalService::new);
    let uploads = data_dir.clone().map(|dir| {
        let storage = dir.join("cache").join("uploads");
        pholix_server::upload::UploadService::new(dir, storage)
    });
    let downloads = data_dir.map(pholix_server::download::DownloadManager::new);
    let spider_host: Arc<dyn pholix_server::spider::SpiderHost> =
        Arc::new(SpiderDebugHost { play: spider_play });
    let spider = Arc::new(pholix_server::spider::SpiderTestService::new(spider_host));
    let assets =
        pholix_server::local::StaticAssets::new(pholix_js::embedded_assets(), "index.html");
    // 测试不安装媒体中继：避免场景初始化启动的本地服务把用例里的起播地址改写到中继。
    let media_relay = (!cfg!(test)).then(media::media_relay);
    let relay_for_handler = media_relay.clone();
    let handler = Arc::new(
        move |request: pholix_server::Request| -> pholix_server::Response {
            if let Some(relay) = relay_for_handler.as_ref()
                && request.path.starts_with("/media/")
            {
                relay.handle(&request)
            } else if request.path == "/cache" {
                pholix_server::cache::handle(&request, &cache)
            } else if let Some(response) = local.as_ref().and_then(|local| local.handle(&request)) {
                response
            } else if let Some(response) = uploads
                .as_ref()
                .and_then(|uploads| uploads.handle(&request))
            {
                response
            } else if let Some(response) = pholix_server::parse::handle(&request) {
                response
            } else if let Some(response) = pholix_server::image::handle(&request, &images) {
                response
            } else if let Some(response) = pholix_server::ocr::handle(&request, ocr.as_ref()) {
                response
            } else if let Some(response) = pholix_server::log::handle(&request) {
                response
            } else if let Some(response) = pholix_server::tvbus::handle(&request) {
                response
            } else if let Some(response) = downloads
                .as_ref()
                .and_then(|downloads| downloads.handle(&request))
            {
                response
            } else if request.path == "/proxy" {
                catalog::handle_proxy(&request)
            } else if let Some(response) = spider.handle(&request) {
                response
            } else {
                assets.serve(&request)
            }
        },
    );
    if let Ok(server) = pholix_server::serve_on(("0.0.0.0", 0), handler) {
        let port = server.addr().port();
        if let Some(relay) = media_relay.as_ref() {
            relay.set_base(format!("http://127.0.0.1:{port}/media"));
        }
        let lan = pholix_dlna::host::local_ipv4();
        pholix_js::set_proxy_bases(
            format!("http://127.0.0.1:{port}/"),
            format!("http://{lan}:{port}/"),
        );
        let _ = SERVER.set(server);
    }
}
