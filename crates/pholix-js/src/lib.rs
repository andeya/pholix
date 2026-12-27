#![cfg(not(target_arch = "wasm32"))]
//! JS 爬虫运行时（rquickjs 宿主）。
//!
//! 目标是对齐的 `quickjs` 插件协议；当前先提供最小可用的执行内核：
//! 同步求值、JSON 结果、按名字调用全局函数，以及 `console.log` 捕获。
//! HTTP/`req`、`base64`、Web `crypto` 等宿主 API 见的待实现列表。
//! wasm 目标不编译本 crate（浏览器侧应使用 Web Worker，见）。

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;

use pholix_spider::crypto;
mod html;
mod module;

pub use module::embedded_assets;
mod url;
use md5::{Digest as _, Md5};
use pholix_core::dialog::{DialogCommand, DialogOutcome, DialogSession};
use pholix_core::trans;
use rquickjs::{Context, Ctx, Function, Module, Runtime, Value};
use sha2::Sha256;

pub mod spider;

/// JS 调用栈上限（字节）：留足递归余量，同时让宿主线程栈（4 MiB）有余量捕获溢出。
const MAX_JS_STACK: usize = 512 * 1024;

/// 运行期错误；消息保留 rquickjs 的原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsError(String);

impl From<String> for JsError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl JsError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::fmt::Display for JsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for JsError {}

/// 取消正在执行的 JS 调用：`cancel()` 后 quickjs 中断处理器中止当前脚本。
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

impl CancelToken {
    /// 请求取消；脚本在下一条指令处被中断。
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Relaxed);
    }

    /// 是否已被取消。
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Relaxed)
    }
}

/// 同步 JS 引擎；不跨线程（`Runtime` 是 `!Send`），调用方放在工作线程里。
pub struct JsEngine {
    runtime: Runtime,
    context: Context,
    logs: Rc<RefCell<Vec<String>>>,
    /// 0 表示不限时；否则为 Unix 毫秒截止时间。
    deadline: Arc<AtomicU64>,
    /// 外部取消标志；`set_timeout` 每次重置。
    cancelled: Arc<AtomicBool>,
    /// ES 模块源码表；插件源码注册后模板无需二次下载。
    modules: module::ModuleRegistry,
    /// 长连接句柄；`Drop` 时统一关闭。
    sockets: Arc<pholix_net::socket::Hub>,
    /// 插件弹幕订阅：token → 宿主投递端。
    danmaku:
        Rc<RefCell<std::collections::HashMap<u64, std::sync::mpsc::Sender<serde_json::Value>>>>,
    next_danmaku: Rc<std::cell::Cell<u64>>,
}

impl std::fmt::Debug for JsEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JsEngine").finish_non_exhaustive()
    }
}

impl Drop for JsEngine {
    fn drop(&mut self) {
        self.sockets.close_all();
    }
}

/// 字节类原生函数：`node:zlib` 与 `node:fs`。`fs` 的根是应用数据目录，未绑定时报错。
fn install_bytes(ctx: Ctx<'_>, fs_root: Option<PathBuf>) -> rquickjs::Result<()> {
    // `node:zlib`：输入/输出用 base64，返回 `{"data":…}` 或 `{"error":…}`，
    // 由 JS 侧（`pholix-node` 的 zlib 垫片）转成 Buffer 或抛出。
    let zlib = Function::new(ctx.clone(), |operation: String, input: String| -> String {
        let bytes = match BASE64.decode(input.trim()) {
            Ok(bytes) => bytes,
            Err(error) => {
                return serde_json::json!({ "error": format!("base64: {error}") }).to_string();
            }
        };
        match zlib_apply(&operation, &bytes) {
            Ok(out) => serde_json::json!({ "data": BASE64.encode(out) }).to_string(),
            Err(error) => serde_json::json!({ "error": error }).to_string(),
        }
    })?;
    ctx.globals().set("__pholix_zlib", zlib)?;

    // `node:fs`：只读，根为应用数据目录（与 `local` 存储同源）；未绑定时一律报错。
    let fs_root_for_native = fs_root.clone();
    let fs_native = Function::new(
        ctx.clone(),
        move |operation: String, payload: String| -> String {
            let Some(root) = fs_root_for_native.as_deref() else {
                return serde_json::json!({ "error": "fs 不可用：未绑定插件数据目录" }).to_string();
            };
            match serde_json::from_str::<serde_json::Value>(&payload) {
                Ok(request) => fs_call(root, &operation, &request).to_string(),
                Err(error) => serde_json::json!({
                    "error": format!("fs 参数不是合法 JSON：{error}")
                })
                .to_string(),
            }
        },
    )?;
    ctx.globals().set("__pholix_fs", fs_native)?;
    Ok(())
}

/// 流式读取绑定：`stream_open` / `stream_read` / `stream_close`。
fn install_stream(
    ctx: Ctx<'_>,
    client: pholix_net::http::HttpClient,
    streams: Rc<RefCell<std::collections::HashMap<u64, pholix_net::http::HttpStream>>>,
    next_stream: Rc<std::cell::Cell<u64>>,
    sessions: Rc<RefCell<std::collections::HashMap<u64, pholix_net::http::HttpClient>>>,
) -> rquickjs::Result<()> {
    let stream_client = client.clone();
    let stream_table = Rc::clone(&streams);
    let stream_ids = Rc::clone(&next_stream);
    let stream_sessions = Rc::clone(&sessions);
    let open_stream = Function::new(ctx.clone(), move |url: String, options: String| -> String {
        let client = session_client(&stream_client, &stream_sessions, &options);
        match open_stream(&client, &stream_table, &stream_ids, &url, &options) {
            Ok(body) => body,
            Err(error) => serde_json::json!({ "error": error }).to_string(),
        }
    })?;
    ctx.globals().set("__pholix_stream_open", open_stream)?;
    let read_table = Rc::clone(&streams);
    let stream_read = Function::new(
        ctx.clone(),
        move |token: u64, size: u32| -> Option<String> {
            let size = usize::try_from(size).unwrap_or(0).clamp(1, 1_048_576);
            let mut table = read_table.borrow_mut();
            let stream = table.get_mut(&token)?;
            let mut buffer = vec![0_u8; size];
            match stream.read(&mut buffer) {
                Ok(0) => None,
                Ok(read) => Some(BASE64.encode(&buffer[..read])),
                Err(_) => {
                    table.remove(&token);
                    None
                }
            }
        },
    )?;
    ctx.globals().set("__pholix_stream_read", stream_read)?;
    let close_table = Rc::clone(&streams);
    let stream_close = Function::new(ctx.clone(), move |token: u64| -> bool {
        close_table.borrow_mut().remove(&token).is_some()
    })?;
    ctx.globals().set("__pholix_stream_close", stream_close)?;
    Ok(())
}

/// drpy 规则宿主：`pdfh` / `pdfa` 的 Rust 实现（Jsoup 风格 `&&` 选择器链）。
fn install_drpy(ctx: Ctx<'_>) -> rquickjs::Result<()> {
    let pdfh = Function::new(ctx.clone(), |html: String, expression: String| -> String {
        match html::drpy_pdfh(&html, &expression) {
            Ok(value) => serde_json::json!({ "ok": value }).to_string(),
            Err(error) => serde_json::json!({ "err": error.to_string() }).to_string(),
        }
    })?;
    ctx.globals().set("__pholix_drpy_pdfh", pdfh)?;
    let pdfa = Function::new(ctx.clone(), |html: String, expression: String| -> String {
        match html::drpy_pdfa(&html, &expression) {
            Ok(value) => serde_json::json!({ "ok": value }).to_string(),
            Err(error) => serde_json::json!({ "err": error.to_string() }).to_string(),
        }
    })?;
    ctx.globals().set("__pholix_drpy_pdfa", pdfa)?;
    Ok(())
}

/// 杂项绑定：睡眠、base64、摘要与本地存储。
fn install_misc(ctx: Ctx<'_>, local: Rc<RefCell<LocalStore>>) -> rquickjs::Result<()> {
    let sleep = Function::new(ctx.clone(), |millis: u64| {
        std::thread::sleep(Duration::from_millis(millis.min(60_000)));
    })?;
    ctx.globals().set("__pholix_sleep", sleep)?;
    let base64_encode =
        Function::new(ctx.clone(), |input: String| BASE64.encode(input.as_bytes()))?;
    ctx.globals().set("__pholix_base64", base64_encode)?;
    let base64_decode = Function::new(ctx.clone(), |input: String| {
        BASE64
            .decode(input.trim())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default()
    })?;
    ctx.globals().set("__pholix_base64_decode", base64_decode)?;
    let md5 = Function::new(ctx.clone(), |input: String| {
        let mut hasher = Md5::new();
        hasher.update(input.as_bytes());
        hex(&hasher.finalize())
    })?;
    ctx.globals().set("__pholix_md5", md5)?;
    let sha256 = Function::new(ctx.clone(), |input: String| {
        let mut hasher = Sha256::new();
        hasher.update(input.as_bytes());
        hex(&hasher.finalize())
    })?;
    ctx.globals().set("__pholix_sha256", sha256)?;

    let local_sink = Rc::clone(&local);
    let local = Function::new(
        ctx.clone(),
        move |operation: String, key: String, value: String| -> String {
            local_sink.borrow_mut().call(&operation, &key, &value)
        },
    )?;
    ctx.globals().set("__pholix_local", local)?;
    Ok(())
}

/// 会话与 Cookie 绑定：会话句柄用来复用连接级 Cookie 存储。
fn install_session_cookie(
    ctx: Ctx<'_>,
    client: pholix_net::http::HttpClient,
    sessions: Rc<RefCell<std::collections::HashMap<u64, pholix_net::http::HttpClient>>>,
    next_session: Rc<std::cell::Cell<u64>>,
) -> rquickjs::Result<()> {
    let session_ids = Rc::clone(&next_session);
    let open_sessions = Rc::clone(&sessions);
    let cookie_client = client.clone();
    let set_cookie_client = client;
    let session_open = Function::new(ctx.clone(), move || -> u64 {
        let Ok(client) =
            pholix_net::http::HttpClient::new_isolated(&pholix_net::http::ClientConfig::default())
        else {
            return 0;
        };
        let id = session_ids.get() + 1;
        session_ids.set(id);
        open_sessions.borrow_mut().insert(id, client);
        id
    })?;
    ctx.globals().set("__pholix_session_open", session_open)?;
    let close_sessions = Rc::clone(&sessions);
    let session_close = Function::new(ctx.clone(), move |id: u64| -> bool {
        close_sessions.borrow_mut().remove(&id).is_some()
    })?;
    ctx.globals().set("__pholix_session_close", session_close)?;
    let cookie_sessions = Rc::clone(&sessions);
    let get_cookie = Function::new(ctx.clone(), move |url: String, id: Option<u64>| -> String {
        let client = id
            .and_then(|id| cookie_sessions.borrow().get(&id).cloned())
            .unwrap_or_else(|| cookie_client.clone());
        client.cookies(&url)
    })?;
    ctx.globals().set("__pholix_get_cookie", get_cookie)?;
    let set_cookie_sessions = Rc::clone(&sessions);
    let set_cookie = Function::new(
        ctx.clone(),
        move |url: String, cookie: String, id: Option<u64>| -> bool {
            let client = id
                .and_then(|id| set_cookie_sessions.borrow().get(&id).cloned())
                .unwrap_or_else(|| set_cookie_client.clone());
            client.add_cookie(&url, &cookie)
        },
    )?;
    ctx.globals().set("__pholix_set_cookie", set_cookie)?;
    Ok(())
}

/// 代理播放地址绑定：站点键参与拼接，其余取本机监听地址。
fn install_proxy(ctx: Ctx<'_>, site_key: String) -> rquickjs::Result<()> {
    let proxy_url = Function::new(ctx.clone(), move |params: String, local: bool| -> String {
        proxy_url(
            proxy_local_base(),
            proxy_lan_base(),
            &site_key,
            &params,
            local,
        )
    })?;
    ctx.globals().set("__pholix_proxy_url", proxy_url)?;
    Ok(())
}

/// 网络类绑定：`req` / `download` / 原生 WebSocket（`ws` 与 socket 句柄族）/ 代理地址。
fn install_net(
    ctx: Ctx<'_>,
    client: pholix_net::http::HttpClient,
    sessions: Rc<RefCell<std::collections::HashMap<u64, pholix_net::http::HttpClient>>>,
    sockets: Arc<pholix_net::socket::Hub>,
    request_log: Rc<RefCell<Vec<String>>>,
) -> rquickjs::Result<()> {
    let download_client = client.clone();
    let request_client = client.clone();
    let request_sessions = Rc::clone(&sessions);
    let request = Function::new(ctx.clone(), move |url: String, options: String| -> String {
        let client = session_client(&request_client, &request_sessions, &options);
        match send(&client, &url, &options) {
            Ok(body) => body,
            Err(error) => {
                let mut lines = request_log.borrow_mut();
                if lines.len() >= 200 {
                    lines.remove(0);
                }
                lines.push(format!("req {url}: {error}"));
                serde_json::json!({
                    "code": "",
                    "headers": {},
                    "content": "",
                    "error": error,
                })
                .to_string()
            }
        }
    })?;
    ctx.globals().set("__pholix_req", request)?;
    let download_sessions = Rc::clone(&sessions);
    let download = Function::new(
        ctx.clone(),
        move |url: String, path: String, options: String| -> Option<String> {
            let client = session_client(&download_client, &download_sessions, &options);
            download_file(&client, &url, &path, &options).err()
        },
    )?;
    ctx.globals().set("__pholix_download", download)?;
    let websocket = Function::new(ctx.clone(), move |url: String, options: String| -> String {
        websocket(&url, &options)
    })?;
    ctx.globals().set("__pholix_ws", websocket)?;
    let socket_hub = Arc::clone(&sockets);
    let socket_open = Function::new(ctx.clone(), move |url: String, options: String| -> i32 {
        socket_hub.open(url, socket_headers(&options))
    })?;
    ctx.globals().set("__pholix_socket_open", socket_open)?;
    let socket_send_hub = Arc::clone(&sockets);
    let socket_send = Function::new(
        ctx.clone(),
        move |id: i32, text: Option<String>, bytes: Option<String>| -> bool {
            let bytes = bytes.and_then(|bytes| serde_json::from_str::<Vec<u8>>(&bytes).ok());
            socket_send_hub.send(id, text.as_deref(), bytes.as_deref())
        },
    )?;
    ctx.globals().set("__pholix_socket_send", socket_send)?;
    let socket_close_hub = Arc::clone(&sockets);
    let socket_close = Function::new(ctx.clone(), move |id: i32, cancel: bool| {
        socket_close_hub.close(id, cancel);
    })?;
    ctx.globals().set("__pholix_socket_close", socket_close)?;
    let socket_events_hub = Arc::clone(&sockets);
    let socket_events = Function::new(ctx.clone(), move |id: i32| -> String {
        socket_events_json(&socket_events_hub.events(id))
    })?;
    ctx.globals().set("__pholix_socket_events", socket_events)?;
    Ok(())
}

/// 宿主 UI 类绑定：日志、对话框、UA、弹幕转发、网页/提示回调。
fn install_host_ui(
    ctx: Ctx<'_>,
    sink: Rc<RefCell<Vec<String>>>,
    dialog_deadline: Arc<AtomicU64>,
    danmaku: Rc<
        RefCell<std::collections::HashMap<u64, std::sync::mpsc::Sender<serde_json::Value>>>,
    >,
) -> rquickjs::Result<()> {
    let log = Function::new(ctx.clone(), move |line: String| {
        record_plugin_log(&line);
        let mut lines = sink.borrow_mut();
        if lines.len() >= 200 {
            lines.remove(0);
        }
        lines.push(line);
    })?;
    ctx.globals().set("__pholix_log", log)?;
    let dialog = Function::new(
        ctx.clone(),
        move |ctx: rquickjs::Ctx, options: String, id: String| -> Result<String, rquickjs::Error> {
            // 对话框等待用户输入，可能远超脚本超时；期间暂停中断处理器。
            let previous = dialog_deadline.swap(0, Ordering::Relaxed);
            let answer = run_dialog(&ctx, &options, &id);
            dialog_deadline.store(previous, Ordering::Relaxed);
            answer
        },
    )?;
    ctx.globals().set("__pholix_dialog", dialog)?;
    let user_agent = Function::new(ctx.clone(), || {
        user_agent_handler().map_or_else(
            || pholix_net::DEFAULT_USER_AGENT.to_owned(),
            |handler| handler(),
        )
    })?;
    ctx.globals().set("__pholix_user_agent", user_agent)?;
    let emit_danmaku = Function::new(ctx.clone(), {
        let danmaku = Rc::clone(&danmaku);
        move |token: u64, item: String| -> bool {
            let Ok(item) = serde_json::from_str::<serde_json::Value>(&item) else {
                return false;
            };
            let senders = danmaku.borrow();
            senders
                .get(&token)
                .is_some_and(|sender| sender.send(item).is_ok())
        }
    })?;
    ctx.globals().set("__pholix_emit_danmaku", emit_danmaku)?;
    let open_web = Function::new(ctx.clone(), move |options: String| -> bool {
        web_handler().is_some_and(|handler| handler(&options))
    })?;
    ctx.globals().set("__pholix_open_web", open_web)?;
    let toast = Function::new(ctx.clone(), move |message: String| -> bool {
        toast_handler().is_some_and(|handler| {
            handler(&message);
            true
        })
    })?;
    ctx.globals().set("__pholix_toast", toast)?;
    Ok(())
}

/// 加密与文本类原生函数：只依赖 `ctx`，无宿主状态。
fn install_crypto_and_text(ctx: Ctx<'_>) -> rquickjs::Result<()> {
    let aes = Function::new(
        ctx.clone(),
        |mode: String,
         encrypt: bool,
         input: String,
         input_base64: bool,
         key: String,
         iv: String,
         output_base64: bool|
         -> String {
            crypto::aes(
                &mode,
                encrypt,
                &input,
                input_base64,
                &key,
                &iv,
                output_base64,
            )
        },
    )?;
    ctx.globals().set("__pholix_aes", aes)?;
    let des = Function::new(
        ctx.clone(),
        |mode: String,
         encrypt: bool,
         input: String,
         input_base64: bool,
         key: String,
         iv: String,
         output_base64: bool|
         -> String {
            crypto::des(
                &mode,
                encrypt,
                &input,
                input_base64,
                &key,
                &iv,
                output_base64,
            )
        },
    )?;
    ctx.globals().set("__pholix_des", des)?;
    let rsa = Function::new(
        ctx.clone(),
        |mode: String,
         public_key: bool,
         encrypt: bool,
         input: String,
         input_base64: bool,
         key: String,
         output_base64: bool|
         -> String {
            crypto::rsa(
                &mode,
                public_key,
                encrypt,
                &input,
                input_base64,
                &key,
                output_base64,
            )
        },
    )?;
    ctx.globals().set("__pholix_rsa", rsa)?;
    let random = Function::new(ctx.clone(), |size: u32| {
        crypto::random_url_safe(size as usize)
    })?;
    ctx.globals().set("__pholix_random", random)?;
    let html_query = Function::new(
        ctx.clone(),
        |source: String, plan: String| match html::query(&source, &plan) {
            Ok(value) => format!("{{\"ok\":{value}}}"),
            Err(error) => serde_json::json!({ "err": error.to_string() }).to_string(),
        },
    )?;
    ctx.globals().set("__pholix_html_query", html_query)?;
    let join_url = Function::new(ctx.clone(), |parent: String, child: String| {
        url::resolve(Some(&parent), Some(&child))
    })?;
    ctx.globals().set("__pholix_join_url", join_url)?;
    let to_traditional = Function::new(ctx.clone(), |text: String| trans::s2t(&text))?;
    ctx.globals().set("__pholix_s2t", to_traditional)?;
    let to_simplified = Function::new(ctx.clone(), |text: String| trans::t2s(&text))?;
    ctx.globals().set("__pholix_t2s", to_simplified)?;
    Ok(())
}

impl JsEngine {
    /// 创建运行时并安装 `console`/日志钩子。
    ///
    /// # Errors
    /// quickjs 运行时或上下文创建失败。
    pub fn new() -> Result<Self, JsError> {
        Self::build(None, "", None)
    }

    /// 打开带持久化 `local` 的引擎；`site_key` 决定存储文件，`dir` 是应用数据目录。
    ///
    /// 文件名为 `spider-local-<sha256(site_key)>.json`，对应 catvod
    /// `spider_local_<sha256(siteKey)>` 的 SharedPreferences。
    ///
    /// # Errors
    /// 目录不可创建、已有文件损坏或 quickjs 初始化失败。
    pub fn open(site_key: &str, dir: &Path) -> Result<Self, JsError> {
        if site_key.is_empty() {
            return Err(JsError::new("local 存储需要站点 key"));
        }
        let mut hasher = Sha256::new();
        hasher.update(site_key.as_bytes());
        let path = dir.join(format!("spider-local-{}.json", hex(&hasher.finalize())));
        Self::build(Some(path), site_key, Some(dir.to_path_buf()))
    }

    fn build(
        local_path: Option<PathBuf>,
        site_key: &str,
        fs_root: Option<PathBuf>,
    ) -> Result<Self, JsError> {
        let local = Rc::new(RefCell::new(LocalStore::open(local_path)?));
        let runtime = Runtime::new().map_err(|error| JsError::new(format!("{error:?}")))?;
        let modules = module::ModuleRegistry::default();
        runtime.set_loader(
            module::ModuleResolver,
            module::ModuleLoader::new(modules.clone()),
        );
        runtime.set_memory_limit(128 * 1024 * 1024);
        // 显式限制 JS 调用栈：深递归变成可捕获的 `RangeError`，而不是打爆宿主线程栈导致进程崩溃。
        // rquickjs 文档要求 wasm32 必须显式设置（默认 1MB 恰好等于 wasm 影子栈，溢出检测会失效）。
        runtime.set_max_stack_size(MAX_JS_STACK);
        let deadline = Arc::new(AtomicU64::new(0));
        let watch = Arc::clone(&deadline);
        let dialog_deadline = Arc::clone(&deadline);
        let cancelled = Arc::new(AtomicBool::new(false));
        let watch_cancel = Arc::clone(&cancelled);
        runtime.set_interrupt_handler(Some(Box::new(move || {
            if watch_cancel.load(Ordering::Relaxed) {
                return true;
            }
            let deadline = watch.load(Ordering::Relaxed);
            deadline != 0 && now_millis() >= deadline
        })));
        let context =
            Context::full(&runtime).map_err(|error| JsError::new(format!("{error:?}")))?;
        let logs = Rc::new(RefCell::new(Vec::new()));
        let danmaku = Rc::new(RefCell::new(std::collections::HashMap::<
            u64,
            std::sync::mpsc::Sender<serde_json::Value>,
        >::new()));
        let next_danmaku = Rc::new(std::cell::Cell::new(0_u64));
        let sockets = Arc::new(pholix_net::socket::Hub::new());
        let sink = Rc::clone(&logs);
        let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
            .map_err(|error| JsError::new(format!("HTTP 客户端初始化失败：{error}")))?;
        let request_log = Rc::clone(&logs);
        let streams = Rc::new(RefCell::new(std::collections::HashMap::<
            u64,
            pholix_net::http::HttpStream,
        >::new()));
        let next_stream = Rc::new(std::cell::Cell::new(0_u64));
        let sessions = Rc::new(RefCell::new(std::collections::HashMap::<
            u64,
            pholix_net::http::HttpClient,
        >::new()));
        let next_session = Rc::new(std::cell::Cell::new(0_u64));
        context
            .with(|ctx| {
                install_host_ui(
                    ctx.clone(),
                    Rc::clone(&sink),
                    Arc::clone(&dialog_deadline),
                    Rc::clone(&danmaku),
                )?;
                install_net(
                    ctx.clone(),
                    client.clone(),
                    Rc::clone(&sessions),
                    Arc::clone(&sockets),
                    Rc::clone(&request_log),
                )?;
                install_proxy(ctx.clone(), site_key.to_owned())?;
                install_stream(
                    ctx.clone(),
                    client.clone(),
                    Rc::clone(&streams),
                    Rc::clone(&next_stream),
                    Rc::clone(&sessions),
                )?;
                install_session_cookie(
                    ctx.clone(),
                    client.clone(),
                    Rc::clone(&sessions),
                    Rc::clone(&next_session),
                )?;
                // `node:zlib` 与加密/文本绑定：只依赖 `ctx`（`fs` 另需数据目录）。
                install_bytes(ctx.clone(), fs_root.clone())?;
                install_crypto_and_text(ctx.clone())?;
                install_drpy(ctx.clone())?;
                install_misc(ctx.clone(), Rc::clone(&local))?;
                ctx.eval::<(), _>(
                    r#"globalThis.console = (() => {
                        const write = (...args) => __pholix_log(args.map((v) => typeof v === "string" ? v : JSON.stringify(v)).join(" "));
                        return { log: write, debug: write, info: write, warn: write, error: write, trace: write };
                    })();
                    const digits = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
                    globalThis.__pholix_bytes = (data) => {
                        const text = String(data).replace(/[\s=]/g, "");
                        const bytes = new Uint8Array((text.length * 3) >> 2);
                        let buffer = 0, bits = 0, index = 0;
                        for (const char of text) {
                            const value = digits.indexOf(char);
                            if (value < 0) throw new Error("Invalid base64");
                            buffer = (buffer << 6) | value;
                            bits += 6;
                            if (bits >= 8) {
                                bits -= 8;
                                bytes[index++] = (buffer >> bits) & 255;
                            }
                        }
                        return bytes.buffer;
                    };
                    globalThis.__pholix_dialog_dispatch = (id, event) => {
                        const actions = globalThis.__pholix_dialog_actions;
                        if (actions == null || typeof actions.action !== "function") {
                            return Promise.reject(new Error("Dialog callback is not available"));
                        }
                        return actions.action(String(id), JSON.parse(String(event)));
                    };
                    const socketCallbacks = new Map();
                    globalThis.__pholix_socket_pump = () => {
                        for (const [id, callback] of Array.from(socketCallbacks)) {
                            const raw = __pholix_socket_events(id);
                            if (!raw || raw === "[]") continue;
                            for (const event of JSON.parse(raw)) {
                                if (event.type === "message" && event.binary) event.content = globalThis.__pholix_bytes(event.content);
                                if (event.type === "close" || event.type === "error") socketCallbacks.delete(id);
                                try {
                                    callback(event);
                                } catch (error) {
                                    console.log(error?.stack || error?.message || String(error));
                                    __pholix_socket_close(id, true);
                                    socketCallbacks.delete(id);
                                    break;
                                }
                            }
                        }
                    };
                    const decodeReq = (result) => {
                        if (result.base64 === true) {
                            result.content = globalThis.__pholix_bytes(result.content);
                            delete result.base64;
                        }
                        return result;
                    };
                    const hostReq = (url, options) =>
                        decodeReq(JSON.parse(__pholix_req(String(url), options == null ? "" : JSON.stringify(options))));
                    globalThis.req = hostReq;
                    globalThis.base64 = globalThis.base64Encode = (input) => __pholix_base64(String(input));
                    globalThis.base64Decode = (input) => __pholix_base64_decode(String(input));
                    globalThis.md5 = (input) => __pholix_md5(String(input));
                    globalThis.sha256 = (input) => __pholix_sha256(String(input));
                    globalThis.aes = (mode, encrypt, input, inputBase64, key, iv, outputBase64) =>
                        __pholix_aes(String(mode), !!encrypt, String(input), !!inputBase64, String(key), iv == null ? "" : String(iv), !!outputBase64);
                    globalThis.des = (mode, encrypt, input, inputBase64, key, iv, outputBase64) =>
                        __pholix_des(String(mode), !!encrypt, String(input), !!inputBase64, String(key), iv == null ? "" : String(iv), !!outputBase64);
                    globalThis.rsa = (mode, publicKey, encrypt, input, inputBase64, key, outputBase64) =>
                        __pholix_rsa(String(mode), !!publicKey, !!encrypt, String(input), !!inputBase64, String(key), !!outputBase64);
                    globalThis.random = globalThis.randomX = (size) => __pholix_random(Number(size) || 0);
                    globalThis.joinUrl = (parent, child) => __pholix_join_url(parent == null ? "" : String(parent), child == null ? "" : String(child));
                    globalThis.s2t = (text) => __pholix_s2t(String(text));
                    globalThis.t2s = (text) => __pholix_t2s(String(text));
                    globalThis.md5X = globalThis.md5;
                    globalThis.sha256X = globalThis.sha256;
                    globalThis.htmlQuery = (html, plan) => {
                        const text = plan == null ? "" : (typeof plan === "string" ? plan : JSON.stringify(plan));
                        const result = JSON.parse(__pholix_html_query(String(html), text));
                        if (result.err !== undefined) throw new Error(result.err);
                        return result.ok;
                    };
                    const drpyPdfh = (element, expression) => {
                        const reply = JSON.parse(__pholix_drpy_pdfh(
                            element == null ? "" : String(element),
                            expression == null ? "" : String(expression),
                        ));
                        if (reply.err !== undefined) throw new Error(String(reply.err));
                        return reply.ok;
                    };
                    const drpyPdfa = (element, expression) => {
                        const reply = JSON.parse(__pholix_drpy_pdfa(
                            element == null ? "" : String(element),
                            expression == null ? "" : String(expression),
                        ));
                        if (reply.err !== undefined) throw new Error(String(reply.err));
                        return reply.ok;
                    };
                    const drpyPd = (element, expression, base) => {
                        const value = drpyPdfh(element, expression);
                        if (!value) return "";
                        if (/^https?:\/\//i.test(value) || value.startsWith("//")) return value;
                        const root = base || globalThis.MY_URL || globalThis.HOST || "";
                        return globalThis.joinUrl(root, value);
                    };
                    globalThis.pdfh = drpyPdfh;
                    globalThis.pdfa = drpyPdfa;
                    globalThis.pd = drpyPd;
                    globalThis.jsp = {pdfh: drpyPdfh, pdfa: drpyPdfa, pd: drpyPd};
                    globalThis.request = (url, options) => {
                        const result = hostReq(url, options);
                        if (result && result.error) throw new Error(String(result.error));
                        return result && result.content != null ? String(result.content) : "";
                    };
                    globalThis.post = (url, body, headers) => globalThis.request(url, {
                        method: "POST",
                        body: typeof body === "string" ? body : JSON.stringify(body == null ? "" : body),
                        headers: headers || {},
                    });
                    globalThis.local = {
                        get(key, fallback = null) {
                            const result = JSON.parse(__pholix_local("get", String(key), ""));
                            if (result.error) throw new Error(result.error);
                            return result.found ? result.value : fallback;
                        },
                        set(key, value) {
                            const text = value === undefined ? "null" : JSON.stringify(value);
                            const result = JSON.parse(__pholix_local("set", String(key), text));
                            if (result.error) throw new Error(result.error);
                        },
                        delete(key) {
                            const result = JSON.parse(__pholix_local("delete", String(key), ""));
                            if (result.error) throw new Error(result.error);
                        },
                    };
                    const hostHtml = (html, plan) => {
                        const text = plan == null ? "" : (typeof plan === "string" ? plan : JSON.stringify(plan));
                        const result = JSON.parse(__pholix_html_query(String(html), text));
                        if (result.err !== undefined) throw new Error(result.err);
                        return result.ok;
                    };
                    const bodies = new Map();
                    let nextBody = 0;
                    const hostCache = (() => {
                        let store = null;
                        const tickets = new Map();
                        let next = 0;
                        const load = () => {
                            if (store != null) return store;
                            try {
                                const saved = local.get("__pholix_net_cache", null);
                                store = saved && typeof saved === "object" && !Array.isArray(saved) ? saved : {};
                            } catch {
                                store = {};
                            }
                            return store;
                        };
                        const save = () => {
                            try { local.set("__pholix_net_cache", load()); } catch {}
                        };
                        const scope = (key, id) => (id == null ? "" : String(id) + "\u0000") + String(key);
                        const CAPACITY = 64, MAX_BYTES = 16 * 1024 * 1024;
                        const prune = () => {
                            const store = load();
                            const keys = Object.keys(store).sort((a, b) => (store[a].at || 0) - (store[b].at || 0));
                            let bytes = 0;
                            for (const key of keys) bytes += String(store[key].json || "").length * 2;
                            let count = keys.length;
                            for (const key of keys) {
                                if (count <= CAPACITY && bytes <= MAX_BYTES) break;
                                bytes -= String(store[key].json || "").length * 2;
                                count--;
                                delete store[key];
                            }
                        };
                        const start = (key, loader, complete, background, persist) => {
                            const ticket = ++next;
                            tickets.set(ticket, { key, complete, background, persist });
                            Promise.resolve().then(() => loader(ticket)).catch(error => {
                                const pending = tickets.get(ticket);
                                if (!pending) return;
                                tickets.delete(ticket);
                                if (!pending.background) pending.complete(null, String(error?.message ?? error), null);
                            });
                        };
                        return {
                            cached(key, settings, id, loader, complete, background) {
                                if (typeof loader !== "function" || typeof complete !== "function") return false;
                                let options = {};
                                try { options = JSON.parse(settings || "{}") || {}; } catch { return false; }
                                const ttl = Number(options.ttl);
                                if (!Number.isFinite(ttl) || ttl < 0) return false;
                                const name = scope(key, id);
                                const entry = ttl > 0 ? load()[name] : null;
                                const fresh = entry != null && Date.now() - Number(entry.at || 0) < ttl;
                                if (fresh) {
                                    Promise.resolve().then(() => complete(entry.json, null, null));
                                    return true;
                                }
                                if (entry != null && options.stale === true) {
                                    Promise.resolve().then(() => complete(entry.json, null, null));
                                }
                                start(name, loader, complete, background === true, options.persist === true);
                                return true;
                            },
                            resolve(ticket, json, error) {
                                const pending = tickets.get(Number(ticket));
                                if (!pending) return false;
                                tickets.delete(Number(ticket));
                                if (error != null) {
                                    pending.complete(null, null, { reason: error.reason ?? String(error) });
                                    return false;
                                }
                                if (json != null && pending.key) {
                                    load()[pending.key] = { json, at: Date.now() };
                                    prune();
                                    if (pending.persist) save();
                                }
                                pending.complete(json, null, null);
                                return true;
                            },
                            peek(key, id) {
                                const entry = load()[scope(key, id)];
                                if (entry == null) return JSON.stringify({ found: false });
                                try {
                                    return JSON.stringify({ found: true, value: JSON.parse(entry.json) });
                                } catch (error) {
                                    return JSON.stringify({ error: String(error?.message ?? error) });
                                }
                            },
                            clear(key, id) {
                                const prefix = id == null ? "" : String(id) + "\u0000";
                                if (key == null) {
                                    for (const name of Object.keys(load())) if (name.startsWith(prefix)) delete load()[name];
                                } else {
                                    delete load()[scope(key, id)];
                                }
                                save();
                                return "";
                            },
                        };
                    })();
                    globalThis.__pholix_host = {
                        get siteKey() { return globalThis.__pholix_site_key ?? ""; },
                        attach(spider, actions) {
                            globalThis.__pholix_attached = spider;
                            globalThis.__pholix_dialog_actions = actions ?? null;
                        },
                        emitDanmaku: (token, item) => __pholix_emit_danmaku(token, JSON.stringify(item)),
                        req: hostReq,
                        local: (operation, key, value) => __pholix_local(String(operation), String(key), value == null ? "" : String(value)),
                        getCookie: (url, id) => __pholix_get_cookie(String(url), id ?? null),
                        setCookie: (url, cookie, id) => __pholix_set_cookie(String(url), String(cookie), id ?? null),
                        getUserAgent: () => __pholix_user_agent(),
                        sleep: (millis) => {
                            const ms = Math.min(60000, Math.floor(Math.max(0, Number(millis) || 0)));
                            if (socketCallbacks.size === 0) {
                                __pholix_sleep(ms);
                                return Promise.resolve();
                            }
                            const deadline = Date.now() + ms;
                            while (socketCallbacks.size > 0) {
                                __pholix_socket_pump();
                                const left = deadline - Date.now();
                                if (left <= 0) break;
                                __pholix_sleep(Math.min(left, 10));
                            }
                            return Promise.resolve();
                        },
                        session: () => __pholix_session_open(),
                        closeSession: (id) => __pholix_session_close(id),
                        reqUrl: hostReq,
                        s2t: (text) => __pholix_s2t(String(text)),
                        t2s: (text) => __pholix_t2s(String(text)),
                        joinUrl: (parent, child) => __pholix_join_url(parent == null ? "" : String(parent), child == null ? "" : String(child)),
                        htmlQuery: hostHtml,
                        md5X: (text) => __pholix_md5(String(text)),
                        sha256X: (text) => __pholix_sha256(String(text)),
                        randomX: (size) => __pholix_random(Number(size) || 0),
                        aesX: (...args) => globalThis.aes(...args),
                        desX: (...args) => globalThis.des(...args),
                        rsaX: (...args) => globalThis.rsa(...args),
                        openWeb: (options) => __pholix_open_web(
                            typeof options === "string" ? options : JSON.stringify(options || {}),
                        ),
                        danmakuUrl: (id) => {
                            const siteKey = globalThis.__pholix_site_key || "";
                            const value = String(id ?? "");
                            if (!siteKey || !value) throw new Error("Danmaku requires a site key and ID");
                            return "spider://" + encodeURIComponent(siteKey) + "/" + encodeURIComponent(value);
                        },
                        proxyUrl: (params, local) => __pholix_proxy_url(JSON.stringify(params || {}), !!local),
                        wasm: {},
                        dialog: (options, id) => {
                            const key = id == null ? "" : String(id);
                            const text = __pholix_dialog(JSON.stringify(options || {}), key);
                            return text === "null" ? null : JSON.parse(text);
                        },
                        toast: (message) => {
                            const text = String(message);
                            console.log("[toast] " + text);
                            __pholix_toast(text);
                        },
                        eval: (source) => globalThis.eval(String(source)),
                        cached: (key, settings, id, loader, complete, background) =>
                            hostCache.cached(key, settings, id, loader, complete, background),
                        cacheResolve: (ticket, json, error) => hostCache.resolve(ticket, json, error),
                        peek: (key, id) => hostCache.peek(key, id),
                        clearCache: (key, id) => hostCache.clear(key, id),
                        stream: (url, options) =>
                            JSON.parse(__pholix_stream_open(String(url), JSON.stringify(options || {}))),
                        openStream: (url, options) =>
                            JSON.parse(__pholix_stream_open(String(url), JSON.stringify(options || {}))),
                        streamRead: (token, size) => {
                            if (bodies.has(token)) return bodies.get(token).pull(size);
                            const data = __pholix_stream_read(token, size);
                            return data == null ? null : globalThis.__pholix_bytes(data);
                        },
                        streamClose: (token) => {
                            const body = bodies.get(token);
                            if (body != null) {
                                bodies.delete(token);
                                return body.cancel();
                            }
                            return __pholix_stream_close(token);
                        },
                        streamBody: (pull, cancel) => {
                            const token = --nextBody;
                            bodies.set(token, { pull, cancel });
                            return { token };
                        },
                        ws: (url, options) => {
                            const reply = JSON.parse(__pholix_ws(String(url), JSON.stringify(options || {})));
                            if (reply.binary) reply.content = __pholix_bytes(reply.content);
                            delete reply.binary;
                            return reply;
                        },
                        connect: (url, options, callback) => {
                            if (typeof callback !== "function") throw new TypeError("Socket listener must be a function");
                            const id = __pholix_socket_open(String(url), JSON.stringify(options || {}));
                            socketCallbacks.set(id, callback);
                            return id;
                        },
                        socketSend: (id, text, bytes) => {
                            if (text != null) return __pholix_socket_send(id, String(text), null);
                            if (bytes == null) return false;
                            const view = ArrayBuffer.isView(bytes) ? bytes : new Uint8Array(bytes);
                            return __pholix_socket_send(id, null, JSON.stringify(Array.from(view)));
                        },
                        socketClose: (id, cancel) => {
                            socketCallbacks.delete(id);
                            __pholix_socket_close(id, !!cancel);
                        },
                        download: (url, path, options, callback) => {
                            const error = __pholix_download(String(url), String(path), JSON.stringify(options || {}));
                            if (callback) Promise.resolve().then(() => callback(error));
                        },
                    };"#,
                )?;
                Ok::<_, rquickjs::Error>(())
            })
            .map_err(|error| JsError::new(format!("{error:?}")))?;
        Ok(Self {
            runtime,
            context,
            logs,
            deadline,
            cancelled,
            modules,
            sockets,
            danmaku,
            next_danmaku,
        })
    }

    /// 登记 ES 模块源码；同名模块由加载器直接返回，不再走网络。
    pub fn register_module(&self, name: &str, source: &str) {
        self.modules.register(name, source);
    }

    /// 并发预取 ES 模块依赖图中的相对 http(s) 模块；失败项留给加载器报错。
    pub fn prefetch_modules(&self, entry: &str, source: &str) {
        module::prefetch(&self.modules, entry, source);
    }

    /// 设置 `catvod:host.siteKey`；模块插件用它在 `local` 中隔离数据。
    ///
    /// # Errors
    /// quickjs 全局变量写入失败。
    pub fn set_site_key(&self, site_key: &str) -> Result<(), JsError> {
        self.context
            .with(|ctx| ctx.globals().set("__pholix_site_key", site_key.to_owned()))
            .map_err(|error| JsError::new(format!("{error:?}")))
    }

    /// 以 ES 模块求值并等待顶层 `await`；imports 由内嵌资产/http 加载器解析。
    ///
    /// # Errors
    /// 语法错误、模块加载失败、顶层 Promise 拒绝或结果无法序列化。
    pub fn eval_module(&self, source: &str, name: &str) -> Result<(), JsError> {
        self.context.with(|ctx| {
            let result = (|| -> Result<(), rquickjs::Error> {
                let module = Module::declare(ctx.clone(), name, source)?;
                let (_module, promise) = module.eval()?;
                settle(&ctx, promise.into_value())?;
                Ok(())
            })();
            match result {
                Ok(()) => Ok(()),
                Err(error) => {
                    let caught = ctx.catch();
                    let detail = caught
                        .as_exception()
                        .and_then(rquickjs::Exception::message)
                        .unwrap_or_else(|| format!("{error:?}"));
                    Err(JsError::new(detail))
                }
            }
        })
    }

    /// 设置执行截止时间；`None` 取消。超时由 quickjs 中断处理器中止当前脚本。
    /// 同时清除上一次的取消标志。
    pub fn set_timeout(&self, timeout: Option<Duration>) {
        let deadline = timeout.map_or(0, |timeout| {
            let millis = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
            now_millis().saturating_add(millis)
        });
        self.cancelled.store(false, Ordering::Relaxed);
        self.deadline.store(deadline, Ordering::Relaxed);
    }

    /// 当前截止时间已过（用于把中断错误改写成超时文案）。
    #[must_use]
    pub fn timed_out(&self) -> bool {
        let deadline = self.deadline.load(Ordering::Relaxed);
        deadline != 0 && now_millis() >= deadline
    }

    /// 取消句柄：可从其它线程中断当前脚本。
    #[must_use]
    pub fn cancel_token(&self) -> CancelToken {
        CancelToken {
            flag: Arc::clone(&self.cancelled),
        }
    }

    /// 当前调用是否被取消。
    #[must_use]
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// 求值并返回结果的 JSON 文本；`undefined` 返回 `"null"`。
    ///
    /// # Errors
    /// 语法错误、运行时异常或结果无法序列化。
    pub fn eval_json(&self, source: &str) -> Result<String, JsError> {
        self.context
            .with(|ctx| {
                let value = settle(&ctx, ctx.eval::<Value, _>(source)?)?;
                Ok::<_, rquickjs::Error>(json(ctx.json_stringify(&value)?))
            })
            .map_err(|error| JsError::new(format!("{error:?}")))
    }

    /// 以经典脚本求值（不当作 ES 模块）；Node bundle 与运行时垫片用。
    ///
    /// # Errors
    /// 语法错误或运行时异常。
    pub fn eval_script(&self, source: &str) -> Result<(), JsError> {
        self.context.with(|ctx| {
            let result = ctx
                .eval::<Value, _>(source)
                .and_then(|value| settle(&ctx, value));
            match result {
                Ok(_) => Ok(()),
                Err(error) => {
                    let caught = ctx.catch();
                    let detail = caught
                        .as_exception()
                        .and_then(rquickjs::Exception::message)
                        .unwrap_or_else(|| format!("{error:?}"));
                    Err(JsError::new(detail))
                }
            }
        })
    }

    /// 调用全局函数并返回结果的 JSON 文本；`args_json` 必须是 JSON 数组（逐个展开为参数）。
    ///
    /// # Errors
    /// 名称不是标识符、函数不存在、参数不是合法 JSON 或函数抛错。
    pub fn call_json(&self, name: &str, args_json: &str) -> Result<String, JsError> {
        if !is_identifier(name) {
            return Err(JsError::new(format!("非法函数名：{name}")));
        }
        // 参数以 JSON 文本注入，避免拼接进源码时被改写。
        self.context
            .with(|ctx| {
                ctx.globals().set("__pholix_args", args_json)?;
                let source = format!(
                    "(async () => await (globalThis[\"{name}\"])(...JSON.parse(__pholix_args)))()"
                );
                match ctx
                    .eval::<Value, _>(source)
                    .and_then(|value| settle(&ctx, value))
                    .and_then(|value| ctx.json_stringify(&value))
                {
                    Ok(text) => Ok(unquote_json(text)),
                    Err(error) => {
                        let caught = ctx.catch();
                        let detail = caught
                            .as_exception()
                            .and_then(rquickjs::Exception::message)
                            .unwrap_or_else(|| format!("{caught:?}"));
                        Err(rquickjs::Error::new_from_js_message(
                            "call",
                            "js",
                            format!("{error:?}: {detail}"),
                        ))
                    }
                }
            })
            .map_err(|error| JsError::new(format!("{error:?}")))
    }

    /// 取走累计的 `console.log` 文本（最多保留最近 200 行）。
    #[must_use]
    pub fn take_logs(&self) -> Vec<String> {
        std::mem::take(&mut *self.logs.borrow_mut())
    }

    /// 登记一个弹幕订阅，返回递增 token。
    pub(crate) fn add_danmaku(&self, sender: std::sync::mpsc::Sender<serde_json::Value>) -> u64 {
        let token = self.next_danmaku.get() + 1;
        self.next_danmaku.set(token);
        self.danmaku.borrow_mut().insert(token, sender);
        token
    }

    /// 注销弹幕订阅；返回是否真的存在。
    pub(crate) fn remove_danmaku(&self, token: u64) -> bool {
        self.danmaku.borrow_mut().remove(&token).is_some()
    }

    /// 运行时句柄，供后续安装宿主函数使用。
    #[must_use]
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// 上下文句柄，供后续安装宿主函数使用。
    #[must_use]
    pub fn context(&self) -> &Context {
        &self.context
    }
}

/// CatVod `host.dialog` 的宿主实现：输入 options JSON，返回结果 JSON；`None` 表示取消。
pub type DialogHandler = dyn Fn(&str) -> Option<String> + Send + Sync;

static DIALOG_HANDLER: std::sync::RwLock<Option<Arc<DialogHandler>>> = std::sync::RwLock::new(None);

/// 安装（或清除）插件对话框处理器；由 UI 宿主在启动时调用一次。
pub fn set_dialog_handler(handler: Option<Arc<DialogHandler>>) {
    let mut slot = DIALOG_HANDLER
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *slot = handler;
}

fn dialog_handler() -> Option<Arc<DialogHandler>> {
    DIALOG_HANDLER
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// 回调式 `host.dialog(options, id)` 的宿主实现：`options` 是选项 JSON，`id` 是回调 id，
/// `session` 是 UI 与插件线程的双向通道；返回 `false` 表示宿主未受理（按取消处理）。
pub type DialogSessionHandler = dyn Fn(&str, &str, DialogSession) -> bool + Send + Sync;

static DIALOG_SESSION_HANDLER: std::sync::RwLock<Option<Arc<DialogSessionHandler>>> =
    std::sync::RwLock::new(None);

/// 安装（或清除）回调式插件对话框处理器；由 UI 宿主在启动时调用一次。
pub fn set_dialog_session_handler(handler: Option<Arc<DialogSessionHandler>>) {
    let mut slot = DIALOG_SESSION_HANDLER
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *slot = handler;
}

fn dialog_session_handler() -> Option<Arc<DialogSessionHandler>> {
    DIALOG_SESSION_HANDLER
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// 执行一次 `host.dialog`：无回调 id 走同步处理器，有回调 id 走会话通道。
fn run_dialog(ctx: &rquickjs::Ctx<'_>, options: &str, id: &str) -> Result<String, rquickjs::Error> {
    let plain = || {
        dialog_handler()
            .and_then(|handler| handler(options))
            .unwrap_or_else(|| "null".to_owned())
    };
    if id.is_empty() {
        return Ok(plain());
    }
    let Some(handler) = dialog_session_handler() else {
        return Ok(plain());
    };
    let (command_tx, command_rx) = std::sync::mpsc::channel();
    let (outcome_tx, outcome_rx) = std::sync::mpsc::channel();
    if !handler(
        options,
        id,
        DialogSession {
            commands: command_tx,
            outcomes: outcome_rx,
        },
    ) {
        return Ok("null".to_owned());
    }
    loop {
        match command_rx.recv() {
            Ok(DialogCommand::Close(result)) => {
                return Ok(result.unwrap_or_else(|| "null".to_owned()));
            }
            Ok(DialogCommand::Fail(message)) => {
                return Err(rquickjs::Error::new_from_js_message(
                    "dialog", "patch", message,
                ));
            }
            Ok(DialogCommand::Action(event)) => match dispatch_dialog_action(ctx, id, &event) {
                Ok(patch) => {
                    if outcome_tx.send(DialogOutcome::Patch(patch)).is_err() {
                        // UI 已关闭对话框：按取消处理。
                        return Ok("null".to_owned());
                    }
                }
                Err(message) => {
                    let _ = outcome_tx.send(DialogOutcome::Failed(message.clone()));
                    return Err(rquickjs::Error::new_from_js_message(
                        "dialog", "action", message,
                    ));
                }
            },
            Err(_) => {
                // UI 丢弃了会话（参数无效或应用退出）。
                return Err(rquickjs::Error::new_from_js_message(
                    "dialog",
                    "session",
                    "对话框已关闭",
                ));
            }
        }
    }
}

/// 调用 JS 侧 `__pholix_dialog_dispatch(id, event)` 并抽干 Promise，返回补丁 JSON 文本。
fn dispatch_dialog_action(
    ctx: &rquickjs::Ctx<'_>,
    id: &str,
    event: &str,
) -> Result<String, String> {
    let dispatch = ctx
        .globals()
        .get::<_, Function>("__pholix_dialog_dispatch")
        .map_err(|error| format!("对话框回调不可用：{error:?}"))?;
    let value = dispatch
        .call::<_, Value>((id, event))
        .map_err(|error| dialog_error(ctx, error))?;
    let value = settle(ctx, value).map_err(|error| dialog_error(ctx, error))?;
    let text = value
        .get::<String>()
        .map_err(|_| "对话框回调必须返回对象".to_owned())?;
    let parsed: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("对话框回调返回了非法 JSON：{error}"))?;
    if !parsed.is_object() {
        return Err("对话框回调必须返回对象".to_owned());
    }
    Ok(text)
}

/// 取出 JS 异常的文本，便于回传 UI 与错误信息。
fn dialog_error(ctx: &rquickjs::Ctx<'_>, error: rquickjs::Error) -> String {
    let caught = ctx.catch();
    let detail = caught
        .as_exception()
        .and_then(rquickjs::Exception::message)
        .unwrap_or_else(|| format!("{caught:?}"));
    format!("{error:?}: {detail}")
}

/// 所有 JS 引擎共用的插件日志环形队列；宿主每帧取走显示/转发。
static PLUGIN_LOGS: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

const PLUGIN_LOG_CAPACITY: usize = 200;

fn record_plugin_log(line: &str) {
    let mut lines = PLUGIN_LOGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if lines.len() >= PLUGIN_LOG_CAPACITY {
        lines.pop_front();
    }
    lines.push_back(line.to_owned());
}

/// 取走自上次调用以来所有插件的 `console.log`/宿主 JS 日志。
#[must_use]
pub fn take_plugin_logs() -> Vec<String> {
    let mut lines = PLUGIN_LOGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::mem::take(&mut *lines).into()
}

/// CatVod `host.getUserAgent` 的宿主实现：返回当前 WebView/网络层 UA。
pub type UserAgentHandler = dyn Fn() -> String + Send + Sync;

static USER_AGENT_HANDLER: std::sync::RwLock<Option<Arc<UserAgentHandler>>> =
    std::sync::RwLock::new(None);

/// 安装（或清除）UA 处理器；未安装时回退 [`pholix_net::DEFAULT_USER_AGENT`]。
pub fn set_user_agent_handler(handler: Option<Arc<UserAgentHandler>>) {
    let mut slot = USER_AGENT_HANDLER
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *slot = handler;
}

fn user_agent_handler() -> Option<Arc<UserAgentHandler>> {
    USER_AGENT_HANDLER
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// CatVod `host.toast` 的宿主实现：收到提示文本后交给宿主展示（如系统通知）。
pub type ToastHandler = dyn Fn(&str) + Send + Sync;

static TOAST_HANDLER: std::sync::RwLock<Option<Arc<ToastHandler>>> = std::sync::RwLock::new(None);

/// 安装（或清除）`toast` 处理器；未安装时只写日志缓冲。
pub fn set_toast_handler(handler: Option<Arc<ToastHandler>>) {
    let mut slot = TOAST_HANDLER
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *slot = handler;
}

fn toast_handler() -> Option<Arc<ToastHandler>> {
    TOAST_HANDLER
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// CatVod `host.openWeb` 的宿主实现：收到 options JSON 后打开登录页；`true` 表示已受理。
pub type WebHandler = dyn Fn(&str) -> bool + Send + Sync;

static WEB_HANDLER: std::sync::RwLock<Option<Arc<WebHandler>>> = std::sync::RwLock::new(None);

/// 安装（或清除）`openWeb` 处理器；由 UI 宿主在启动时调用一次。
pub fn set_web_handler(handler: Option<Arc<WebHandler>>) {
    let mut slot = WEB_HANDLER
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *slot = handler;
}

fn web_handler() -> Option<Arc<WebHandler>> {
    WEB_HANDLER
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// 校验 CatVod `openWeb` 的 options，返回可打开的 http(s) URL。
///
/// `Web.isValid` 只接受 http/https，`mode` 缺省、`browser` 或 `view`；Cookie 组
/// 校验属于 WebView 抓取阶段，这里先保留给未来的宿主实现。
#[must_use]
pub fn web_url(options: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(options).ok()?;
    let url = value.get("url")?.as_str()?.trim();
    let parsed = ::url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    if let Some(mode) = value.get("mode").and_then(serde_json::Value::as_str)
        && !matches!(mode, "browser" | "view")
    {
        return None;
    }
    Some(url.to_owned())
}

static PROXY_LOCAL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
static PROXY_LAN: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// 设置代理服务基址（由宿主在启动时调用一次）：`local` 为回环地址，`lan` 为局域网地址。
pub fn set_proxy_bases(local: impl Into<String>, lan: impl Into<String>) {
    let _ = PROXY_LOCAL.set(local.into());
    let _ = PROXY_LAN.set(lan.into());
}

/// 当前回环代理基址；未启动服务时为空串。
#[must_use]
pub fn proxy_local_base() -> &'static str {
    PROXY_LOCAL.get().map_or("", String::as_str)
}

/// 当前局域网代理基址；未启动服务时为空串。
#[must_use]
pub fn proxy_lan_base() -> &'static str {
    PROXY_LAN.get().map_or("", String::as_str)
}

fn proxy_url(
    local_base: &str,
    lan_base: &str,
    site_key: &str,
    params: &str,
    local: bool,
) -> String {
    let base = if local { local_base } else { lan_base };
    if base.is_empty() {
        return String::new();
    }
    let mut url = format!(
        "{}/proxy?do=js&siteKey={}",
        base.trim_end_matches('/'),
        pholix_spider::plain::encode(site_key)
    );
    if let Ok(serde_json::Value::Object(values)) = serde_json::from_str::<serde_json::Value>(params)
    {
        for (name, value) in values {
            if name == "do" || name == "siteKey" {
                continue;
            }
            let value = value.as_str().unwrap_or_default();
            url.push('&');
            url.push_str(&pholix_spider::plain::encode(&name));
            url.push('=');
            url.push_str(&pholix_spider::plain::encode(value));
        }
    }
    url
}

fn socket_headers(options: &str) -> BTreeMap<String, String> {
    serde_json::from_str::<serde_json::Value>(options)
        .ok()
        .and_then(|value| {
            value
                .get("headers")
                .and_then(|headers| headers.as_object().cloned())
        })
        .map(|headers| {
            headers
                .into_iter()
                .filter_map(|(name, value)| value.as_str().map(|value| (name, value.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

fn socket_events_json(events: &[pholix_net::socket::Event]) -> String {
    use pholix_net::socket::Event;
    let events: Vec<serde_json::Value> = events
        .iter()
        .map(|event| match event {
            Event::Open => serde_json::json!({ "type": "open", "code": 1000 }),
            Event::Text(text) => {
                serde_json::json!({ "type": "message", "binary": false, "content": text })
            }
            Event::Binary(bytes) => serde_json::json!({
                "type": "message",
                "binary": true,
                "content": BASE64.encode(bytes),
            }),
            Event::Close { code, reason } => serde_json::json!({
                "type": "close",
                "code": code.unwrap_or(1000),
                "reason": reason,
            }),
            Event::Error(error) => serde_json::json!({ "type": "error", "error": error }),
        })
        .collect();
    serde_json::Value::Array(events).to_string()
}

fn pump_sockets(ctx: &rquickjs::Ctx<'_>) {
    if let Ok(pump) = ctx.globals().get::<_, Function>("__pholix_socket_pump") {
        let _ = pump.call::<_, ()>(());
    }
}

/// 驱动 `pholix-node` 的到期定时器（仅在 Node 运行时加载后存在）。
fn pump_timers(ctx: &rquickjs::Ctx<'_>) {
    if let Ok(pump) = ctx.globals().get::<_, Function>("__pholix_timers_fire") {
        let _ = pump.call::<_, ()>(());
    }
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// 若值是 Promise，就抽干微任务队列直到落定，返回兑现值；拒绝转成 quickjs 异常。
///
/// 宿主函数（`req` 等）是同步的，插件的 `async` 方法只在微任务里等待，抽干即可完成。
fn settle<'js>(ctx: &rquickjs::Ctx<'js>, value: Value<'js>) -> Result<Value<'js>, rquickjs::Error> {
    let mut value = value;
    if let Some(promise) = value.as_promise().cloned() {
        for tick in 0..10_000 {
            match promise.state() {
                rquickjs::promise::PromiseState::Pending => {
                    pump_sockets(ctx);
                    pump_timers(ctx);
                    ctx.drain_jobs().map_err(|error| {
                        rquickjs::Error::new_from_js_message("promise", "job", format!("{error:?}"))
                    })?;
                    if tick % 8 == 7 {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                _ => break,
            }
        }
        value = match promise.result::<Value>() {
            Some(Ok(value)) => value,
            Some(Err(error)) => return Err(error),
            None => {
                return Err(rquickjs::Error::new_from_js_message(
                    "promise",
                    "value",
                    "promise did not settle",
                ));
            }
        };
    }
    Ok(value)
}

/// 每个插件 `local` 文件的落盘上限（每站点 16 MiB）。
const MAX_LOCAL_BYTES: usize = 16 * 1024 * 1024;

/// CatVod `Local`：按站点隔离的 JSON 值存储，写盘后下次启动仍可读。
#[derive(Debug)]
struct LocalStore {
    path: Option<PathBuf>,
    values: BTreeMap<String, serde_json::Value>,
}

impl LocalStore {
    fn open(path: Option<PathBuf>) -> Result<Self, JsError> {
        let mut values = BTreeMap::new();
        if let Some(path) = &path {
            let bytes = match std::fs::read(path) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(error) => {
                    return Err(JsError::new(format!(
                        "读取 {} 失败：{error}",
                        path.display()
                    )));
                }
            };
            if !bytes.is_empty() {
                values = serde_json::from_slice(&bytes).map_err(|error| {
                    JsError::new(format!("解析 {} 失败：{error}", path.display()))
                })?;
            }
        }
        Ok(Self { path, values })
    }

    /// 返回 catvod `Cache.local` 的 JSON 协议；错误放在 `error` 字段里由 JS 抛出。
    fn call(&mut self, operation: &str, key: &str, value: &str) -> String {
        let result = match operation {
            "get" => match self.values.get(key) {
                Some(value) => serde_json::json!({ "found": true, "value": value }),
                None => serde_json::json!({ "found": false }),
            },
            "set" => match serde_json::from_str::<serde_json::Value>(value) {
                Ok(parsed) => {
                    let previous = self.values.insert(key.to_owned(), parsed);
                    match self.save() {
                        Ok(()) => serde_json::json!({}),
                        Err(error) => {
                            match previous {
                                Some(previous) => {
                                    self.values.insert(key.to_owned(), previous);
                                }
                                None => {
                                    self.values.remove(key);
                                }
                            }
                            serde_json::json!({ "error": error })
                        }
                    }
                }
                Err(error) => serde_json::json!({ "error": error.to_string() }),
            },
            "delete" => {
                let previous = self.values.remove(key);
                match self.save() {
                    Ok(()) => serde_json::json!({}),
                    Err(error) => {
                        if let Some(previous) = previous {
                            self.values.insert(key.to_owned(), previous);
                        }
                        serde_json::json!({ "error": error })
                    }
                }
            }
            _ => serde_json::json!({ "error": format!("非法 local 操作：{operation}") }),
        };
        result.to_string()
    }

    fn save(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec(&self.values).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_LOCAL_BYTES {
            return Err(format!(
                "local 存储超出每插件配额（{} MiB）",
                MAX_LOCAL_BYTES / (1024 * 1024)
            ));
        }
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            return Err(format!("创建 {} 失败：{error}", parent.display()));
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, bytes)
            .map_err(|error| format!("写入 {} 失败：{error}", temporary.display()))?;
        std::fs::rename(&temporary, path)
            .map_err(|error| format!("替换 {} 失败：{error}", path.display()))?;
        Ok(())
    }
}

/// CatVod `req(url, options)`：同步 HTTP，返回 `{code, headers, content, error}`；
/// 网络失败按 CatVod 契约给 `code: ""`、空 `content` 与非空 `error`。
fn send(
    client: &pholix_net::http::HttpClient,
    url: &str,
    options_text: &str,
) -> Result<String, String> {
    let options = pholix_net::options::RequestOptions::from_json(options_text)
        .map_err(|error| error.to_string())?;
    let raw: serde_json::Value = serde_json::from_str(options_text).unwrap_or_default();
    let request = pholix_net::http::Request {
        url: with_params(url, raw.get("params")),
        options,
    };
    let buffer = raw.get("buffer").cloned().map_or(0, |value| match value {
        serde_json::Value::Bool(true) => 1,
        serde_json::Value::Number(number) => number
            .as_u64()
            .filter(|value| (1..=3).contains(value))
            .unwrap_or(0),
        _ => 0,
    });
    let response = client
        .execute(&request)
        .map_err(|error| error.to_string())?;
    let headers = response
        .headers
        .iter()
        .map(|(name, values)| (name.clone(), values.join(", ")))
        .collect::<std::collections::BTreeMap<_, _>>();
    let content = match buffer {
        1..=3 => BASE64.encode(&response.body),
        _ => response.text(),
    };
    Ok(serde_json::json!({
        "code": response.status,
        "headers": headers,
        "content": content,
        "base64": matches!(buffer, 1 | 3),
        "error": "",
    })
    .to_string())
}

fn websocket(url: &str, options_text: &str) -> String {
    let raw: serde_json::Value = serde_json::from_str(options_text).unwrap_or_default();
    let mut sanitized = raw.clone();
    if let Some(object) = sanitized.as_object_mut() {
        object.remove("data");
        object.remove("postType");
        object.remove("body");
    }
    let options = match pholix_net::options::RequestOptions::from_json(&sanitized.to_string()) {
        Ok(options) => options,
        Err(error) => {
            return serde_json::json!({
                "code": "",
                "headers": {},
                "content": "",
                "error": error.to_string(),
            })
            .to_string();
        }
    };
    let message = raw
        .get("data")
        .filter(|value| !value.is_null())
        .map(|value| match value {
            serde_json::Value::String(text) => text.clone(),
            other => other.to_string(),
        })
        .or_else(|| {
            raw.get("body")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        });
    let request = pholix_net::ws::WsRequest {
        url: with_params(url, raw.get("params")),
        headers: options.headers,
        message,
        timeout_ms: options.timeout_ms,
    };
    match pholix_net::ws::request(&request) {
        Ok(response) => {
            let headers = response
                .headers
                .iter()
                .map(|(name, values)| (name.clone(), values.join(", ")))
                .collect::<BTreeMap<_, _>>();
            match String::from_utf8(response.body) {
                Ok(content) => serde_json::json!({
                    "code": response.status,
                    "headers": headers,
                    "content": content,
                    "error": "",
                    "binary": false,
                }),
                Err(error) => serde_json::json!({
                    "code": response.status,
                    "headers": headers,
                    "content": BASE64.encode(error.as_bytes()),
                    "error": "",
                    "binary": true,
                }),
            }
            .to_string()
        }
        Err(error) => serde_json::json!({
            "code": "",
            "headers": {},
            "content": "",
            "error": error.to_string(),
        })
        .to_string(),
    }
}

fn session_client(
    default: &pholix_net::http::HttpClient,
    sessions: &Rc<RefCell<std::collections::HashMap<u64, pholix_net::http::HttpClient>>>,
    options_text: &str,
) -> pholix_net::http::HttpClient {
    let id = serde_json::from_str::<serde_json::Value>(options_text)
        .ok()
        .and_then(|value| value.get("netId").and_then(serde_json::Value::as_u64));
    id.and_then(|id| sessions.borrow().get(&id).cloned())
        .unwrap_or_else(|| default.clone())
}

fn download_file(
    client: &pholix_net::http::HttpClient,
    url: &str,
    path: &str,
    options_text: &str,
) -> Result<(), String> {
    let raw: serde_json::Value = serde_json::from_str(options_text).unwrap_or_default();
    let mut spec = pholix_net::download::DownloadSpec::new(url, path);
    spec.options = pholix_net::options::RequestOptions::from_json(options_text)
        .map_err(|error| error.to_string())?;
    if let Some(max_bytes) = raw
        .get("maxBytes")
        .and_then(serde_json::Value::as_u64)
        .filter(|value| *value > 0)
    {
        spec.max_bytes = max_bytes;
    }
    pholix_net::download::download(client, &spec)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn open_stream(
    client: &pholix_net::http::HttpClient,
    streams: &Rc<RefCell<std::collections::HashMap<u64, pholix_net::http::HttpStream>>>,
    next: &Rc<std::cell::Cell<u64>>,
    url: &str,
    options_text: &str,
) -> Result<String, String> {
    let options = pholix_net::options::RequestOptions::from_json(options_text)
        .map_err(|error| error.to_string())?;
    let raw: serde_json::Value = serde_json::from_str(options_text).unwrap_or_default();
    let stream = client
        .open_stream(&pholix_net::http::Request {
            url: with_params(url, raw.get("params")),
            options,
        })
        .map_err(|error| error.to_string())?;
    let headers = stream
        .headers
        .iter()
        .map(|(name, values)| (name.clone(), values.join(", ")))
        .collect::<BTreeMap<_, _>>();
    let content_type = stream
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .and_then(|(_, values)| values.first())
        .cloned()
        .unwrap_or_default();
    let token = next.get() + 1;
    next.set(token);
    let code = stream.status;
    let url = stream.url.clone();
    streams.borrow_mut().insert(token, stream);
    Ok(serde_json::json!({
        "token": token,
        "code": code,
        "headers": headers,
        "contentType": content_type,
        "url": url,
    })
    .to_string())
}

fn with_params(url: &str, params: Option<&serde_json::Value>) -> String {
    let Some(serde_json::Value::Object(params)) = params else {
        return url.to_owned();
    };
    let Ok(mut parsed) = ::url::Url::parse(url) else {
        return url.to_owned();
    };
    let mut query =
        ::url::form_urlencoded::Serializer::new(parsed.query().unwrap_or_default().to_owned());
    for (name, value) in params {
        append_param(&mut query, name, value);
    }
    parsed.set_query(Some(&query.finish()));
    parsed.to_string()
}

fn append_param(
    query: &mut ::url::form_urlencoded::Serializer<'_, String>,
    name: &str,
    value: &serde_json::Value,
) {
    match value {
        serde_json::Value::Null => {}
        serde_json::Value::Array(values) => {
            for value in values {
                append_param(query, name, value);
            }
        }
        serde_json::Value::String(text) => {
            query.append_pair(name, text);
        }
        serde_json::Value::Number(number) => {
            query.append_pair(name, &number.to_string());
        }
        serde_json::Value::Bool(flag) => {
            query.append_pair(name, if *flag { "true" } else { "false" });
        }
        serde_json::Value::Object(_) => {}
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}

/// `node:zlib` 的压缩操作；`gzip`/`deflate` 用对应的容器格式，与 Node 同名 API 一致。
///
/// 输入输出走 base64，避免在 JS 与 Rust 之间搬运 TypedArray。
fn zlib_apply(operation: &str, input: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Write as _;

    match operation {
        "gzip" => {
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            encoder
                .write_all(input)
                .map_err(|error| error.to_string())?;
            encoder.finish().map_err(|error| error.to_string())
        }
        "deflate" => {
            let mut encoder =
                flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            encoder
                .write_all(input)
                .map_err(|error| error.to_string())?;
            encoder.finish().map_err(|error| error.to_string())
        }
        "gunzip" => inflate_with(flate2::read::GzDecoder::new(input)),
        "inflate" => inflate_with(flate2::read::ZlibDecoder::new(input)),
        _ => Err(format!("不支持的 zlib 操作：{operation}")),
    }
}

/// 把插件给的路径解析进沙箱根：`..` 不得越界；目标存在时再按 canonical 路径复核一次，
/// 防止经由符号链接逃出根目录。
fn plugin_path(root: &Path, requested: &str) -> Result<PathBuf, String> {
    use std::path::Component;

    let mut out = PathBuf::new();
    for component in Path::new(requested).components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return Err("路径越出插件数据目录".to_owned());
                }
            }
            Component::RootDir | Component::Prefix(_) => {}
        }
    }
    let full = root.join(out);
    if full.exists() {
        let root = root.canonicalize().map_err(|error| error.to_string())?;
        let real = full.canonicalize().map_err(|error| error.to_string())?;
        if !real.starts_with(&root) {
            return Err("路径越出插件数据目录".to_owned());
        }
        return Ok(real);
    }
    Ok(full)
}

/// `node:fs` 的只读操作；返回 `{"…":…}` 或 `{"error":…}`，由 JS 垫片转成值或抛错。
fn fs_call(root: &Path, operation: &str, request: &serde_json::Value) -> serde_json::Value {
    let requested = request
        .get("path")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let full = match plugin_path(root, requested) {
        Ok(full) => full,
        Err(error) => return serde_json::json!({ "error": error }),
    };
    match operation {
        "exists" => serde_json::json!({ "exists": full.exists() }),
        "read" => json_io(
            std::fs::read(&full),
            |bytes| serde_json::json!({ "data": BASE64.encode(bytes) }),
        ),
        "list" => json_io(std::fs::read_dir(&full), |entries| {
            let mut names: Vec<String> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            serde_json::json!({ "names": names })
        }),
        "stat" => json_io(std::fs::metadata(&full), |meta| {
            serde_json::json!({
                "file": meta.is_file(),
                "dir": meta.is_dir(),
                "size": meta.len(),
            })
        }),
        "write" => write_bytes(&full, request, false),
        "append" => write_bytes(&full, request, true),
        "mkdir" => json_io(
            std::fs::create_dir_all(&full),
            |()| serde_json::json!({ "ok": true }),
        ),
        "remove" => json_io(
            std::fs::remove_file(&full),
            |()| serde_json::json!({ "ok": true }),
        ),
        _ => serde_json::json!({ "error": format!("不支持的 fs 操作：{operation}") }),
    }
}

/// 把 `io::Result` 折成插件侧的 JSON：成功走 `ok`，失败统一 `{"error":…}`。
fn json_io<T>(
    result: std::io::Result<T>,
    ok: impl FnOnce(T) -> serde_json::Value,
) -> serde_json::Value {
    match result {
        Ok(value) => ok(value),
        Err(error) => serde_json::json!({ "error": error.to_string() }),
    }
}

/// `fs.write`/`fs.append`：正文是 base64；父目录不存在时先建。
fn write_bytes(full: &Path, request: &serde_json::Value, append: bool) -> serde_json::Value {
    let data = request
        .get("data")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let Some(bytes) = BASE64.decode(data).ok() else {
        return serde_json::json!({ "error": "写入内容不是合法的 base64" });
    };
    if let Some(parent) = full.parent()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        return serde_json::json!({ "error": error.to_string() });
    }
    let result = if append {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(full)
            .and_then(|mut file| std::io::Write::write_all(&mut file, &bytes))
    } else {
        std::fs::write(full, &bytes)
    };
    match result {
        Ok(()) => serde_json::json!({ "ok": true }),
        Err(error) => serde_json::json!({ "error": error.to_string() }),
    }
}

fn inflate_with<R: std::io::Read>(mut reader: R) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    reader
        .read_to_end(&mut out)
        .map_err(|error| error.to_string())?;
    Ok(out)
}

/// 调用结果是 JS 字符串时，JSON 文本带一层引号；拆掉它才是插件返回的 JSON/纯文本。
fn unquote_json(value: Option<rquickjs::String<'_>>) -> String {
    let text = json(value);
    if text.starts_with('"') {
        serde_json::from_str::<String>(&text).unwrap_or(text)
    } else {
        text
    }
}

fn json(value: Option<rquickjs::String<'_>>) -> String {
    value.map_or_else(
        || "null".to_owned(),
        |text| text.to_string().unwrap_or_default(),
    )
}

/// 插件入口名都是 JS 标识符；拒绝其它字符以免注入源码。
fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_' || first == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn node_builtin_modules_resolve_and_reject_unknown_names() {
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                r#"import path from "node:path";
                import { Buffer } from "node:buffer";
                import { URLSearchParams } from "node:url";
                globalThis.nodeRun = () => {
                    const params = new URLSearchParams("a=1&b=%E4%B8%AD");
                    return {
                        joined: path.join("/tmp/", "./a", "../b"),
                        name: path.basename("/tmp/movie.mkv", ".mkv"),
                        query: params.get("b"),
                        b64: Buffer.from("pholix").toString("base64"),
                    };
                };"#,
                "node-test",
            )
            .unwrap();
        assert_eq!(
            engine.call_json("nodeRun", "[]").unwrap(),
            r#"{"joined":"/tmp/b","name":"movie","query":"中","b64":"cGhvbGl4"}"#
        );
        // `node:fs` 依赖应用绑定的数据目录；`JsEngine::new()` 没有绑定，调用必须报错。
        engine
            .eval_module(r#"import fs from "node:fs";"#, "node-fs")
            .unwrap();
        assert!(
            engine
                .eval_module(
                    r#"import fs from "node:fs";
                    globalThis.fsUnbound = () => {
                        let message = "";
                        try { fs.readFileSync("a.txt"); } catch (error) { message = String(error); }
                        return message;
                    };"#,
                    "node-fs-unbound",
                )
                .and_then(|()| engine.call_json("fsUnbound", "[]"))
                .unwrap()
                .contains("未绑定插件数据目录")
        );
    }

    #[test]
    fn node_fs_reads_inside_the_data_dir_and_rejects_escapes() {
        let dir = std::env::temp_dir().join(format!("pholix-fs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("plugins")).unwrap();
        std::fs::write(dir.join("plugins/config.json"), "{\"ok\":true}").unwrap();

        let engine = JsEngine::open("fs-site", &dir).unwrap();
        engine
            .eval_module(
                r#"import fs from "node:fs";
                globalThis.fsRun = () => {
                    let escaped = false;
                    try { fs.readFileSync("../../../etc/passwd"); } catch (error) { escaped = true; }
                    return {
                        text: fs.readFileSync("plugins/config.json", "utf8"),
                        exists: fs.existsSync("plugins/config.json"),
                        missing: fs.existsSync("plugins/none.json"),
                        names: fs.readdirSync("plugins"),
                        file: fs.statSync("plugins/config.json").isFile(),
                        size: fs.statSync("plugins/config.json").size,
                        escaped,
                    };
                };"#,
                "node-fs-bound",
            )
            .unwrap();
        assert_eq!(
            engine.call_json("fsRun", "[]").unwrap(),
            r#"{"text":"{\"ok\":true}","exists":true,"missing":false,"names":["config.json"],"file":true,"size":11,"escaped":true}"#
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn node_fs_writes_append_mkdir_and_unlink_inside_the_data_dir() {
        let dir = std::env::temp_dir().join(format!("pholix-fs-w-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let engine = JsEngine::open("fs-write-site", &dir).unwrap();
        engine
            .eval_module(
                r#"import fs from "node:fs";
                globalThis.fsWrite = () => {
                    fs.mkdirSync("plugins/cache");
                    fs.writeFileSync("plugins/cache/a.txt", "一");
                    fs.appendFileSync("plugins/cache/a.txt", "二");
                    const text = fs.readFileSync("plugins/cache/a.txt", "utf8");
                    const size = fs.statSync("plugins/cache/a.txt").size;
                    fs.unlinkSync("plugins/cache/a.txt");
                    let escaped = false;
                    try { fs.writeFileSync("../escape.txt", "x"); } catch (error) { escaped = true; }
                    return { text, size, after: fs.existsSync("plugins/cache/a.txt"), escaped };
                };"#,
                "node-fs-write",
            )
            .unwrap();
        let value: serde_json::Value =
            serde_json::from_str(&engine.call_json("fsWrite", "[]").unwrap()).unwrap();
        assert_eq!(value["text"], "一二", "追加后应读到两段");
        assert_eq!(value["after"], false, "删除后不应存在");
        assert_eq!(value["escaped"], true, "越界写入必须被拒绝");
        assert!(
            !dir.join("..").join("escape.txt").exists(),
            "越界写入不应落盘"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn node_zlib_roundtrips_sync_and_callback_forms() {
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                r#"import zlib from "node:zlib";
                import { Buffer } from "node:buffer";
                globalThis.zlibRun = () => {
                    const text = "pholix 压缩测试";
                    const gz = zlib.gzipSync(Buffer.from(text));
                    const deflated = zlib.deflateSync(Buffer.from(text));
                    let asyncBack = "";
                    zlib.gunzip(gz, (error, out) => {
                        asyncBack = error ? "error" : out.toString("utf8");
                    });
                    let threw = false;
                    try { zlib.gunzipSync(Buffer.from("not gzip")); } catch (e) { threw = true; }
                    return {
                        back: zlib.gunzipSync(gz).toString("utf8"),
                        inflated: zlib.inflateSync(deflated).toString("utf8"),
                        asyncBack,
                        threw,
                    };
                };"#,
                "zlib-test",
            )
            .unwrap();
        assert_eq!(
            engine.call_json("zlibRun", "[]").unwrap(),
            r#"{"back":"pholix 压缩测试","inflated":"pholix 压缩测试","asyncBack":"pholix 压缩测试","threw":true}"#
        );
    }

    #[test]
    fn decodes_base64_buffers_in_the_host_req_wrapper() {
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                r#"import host from "catvod:host";
                globalThis.bufferRun = () => {
                    const old = __pholix_req;
                    __pholix_req = () => JSON.stringify({ base64: true, content: "AQID", code: 200, headers: {}, error: "" });
                    try {
                        const result = host.req("https://example.com/x", {});
                        return { bytes: Array.from(new Uint8Array(result.content)), base64: result.base64 };
                    } finally {
                        __pholix_req = old;
                    }
                }"#,
                "buffer-test",
            )
            .unwrap();
        assert_eq!(
            engine.call_json("bufferRun", "[]").unwrap(),
            r#"{"bytes":[1,2,3]}"#
        );
    }

    #[test]
    fn send_returns_base64_for_buffer_requests() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\n\x01\x02\x03")
                .unwrap();
        });
        let client =
            pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default()).unwrap();
        let result = send(
            &client,
            &format!("http://{address}/bytes"),
            r#"{"buffer":1}"#,
        )
        .unwrap();
        server.join().unwrap();
        let value: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["content"], "AQID");
        assert_eq!(value["base64"], true);
    }

    #[test]
    fn send_returns_base64_text_for_buffer_two() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\n\x01\x02\x03")
                .unwrap();
        });
        let client =
            pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default()).unwrap();
        let result = send(
            &client,
            &format!("http://{address}/bytes"),
            r#"{"buffer":2}"#,
        )
        .unwrap();
        server.join().unwrap();
        let value: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["content"], "AQID");
        assert_eq!(value["base64"], false);
    }

    #[test]
    fn toast_writes_to_the_captured_log_and_host_handler() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = Arc::clone(&seen);
        set_toast_handler(Some(Arc::new(move |message: &str| {
            captured
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(message.to_owned());
        })));
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                r#"import host from "catvod:host";
                globalThis.toastRun = () => { host.toast("saved"); return 1; };"#,
                "toast-test",
            )
            .unwrap();
        engine.call_json("toastRun", "[]").unwrap();
        assert!(
            engine
                .take_logs()
                .iter()
                .any(|line| line.contains("[toast] saved"))
        );
        assert_eq!(
            *seen
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            ["saved"]
        );
        set_toast_handler(None);
    }

    #[test]
    fn sleeps_for_the_requested_duration() {
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                r#"import {net} from "catvod";
                globalThis.sleepRun = async () => {
                    const started = Date.now();
                    await net.sleep(25);
                    return Date.now() - started;
                }"#,
                "sleep-test",
            )
            .unwrap();
        let elapsed: u64 =
            serde_json::from_str(&engine.call_json("sleepRun", "[]").unwrap()).unwrap();
        assert!(elapsed >= 20, "{elapsed}");
    }

    #[test]
    fn builds_the_spider_scheme_danmaku_url() {
        let engine = JsEngine::new().unwrap();
        engine.set_site_key("demo").unwrap();
        engine
            .eval_module(
                r#"import {danmakuUrl} from "catvod";
                globalThis.danmaku = () => danmakuUrl("a b");"#,
                "danmaku-test",
            )
            .unwrap();
        assert_eq!(
            engine.call_json("danmaku", "[]").unwrap(),
            "spider://demo/a%20b"
        );
    }

    #[test]
    fn returns_binary_websocket_messages_as_bytes() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = pholix_net::ws::tungstenite::accept(stream).unwrap();
            socket
                .send(pholix_net::ws::tungstenite::Message::Binary(vec![
                    0xFF, 0x00,
                ]))
                .unwrap();
            let _ = socket.read();
        });
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                &format!(
                    r#"import {{net}} from "catvod";
                    globalThis.wsBytes = async () => {{
                        const reply = await net.ws("ws://{address}/bytes");
                        return new Uint8Array(reply.content).join(",");
                    }}"#
                ),
                "ws-bytes-test",
            )
            .unwrap();
        assert_eq!(engine.call_json("wsBytes", "[]").unwrap(), "255,0");
        server.join().unwrap();
    }

    #[test]
    fn exchanges_one_message_over_websocket() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = pholix_net::ws::tungstenite::accept(stream).unwrap();
            let message = socket.read().unwrap();
            socket
                .send(pholix_net::ws::tungstenite::Message::Text(
                    "pong".to_owned(),
                ))
                .unwrap();
            match message {
                pholix_net::ws::tungstenite::Message::Text(text) => text,
                other => panic!("unexpected {other:?}"),
            }
        });
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                &format!(
                    r#"import {{net}} from "catvod";
                    globalThis.wsRun = async () => {{
                        const reply = await net.ws("ws://{address}/socket", {{ data: "ping" }});
                        return {{ code: reply.code, content: reply.content, error: reply.error }};
                    }}"#
                ),
                "ws-test",
            )
            .unwrap();
        assert_eq!(
            engine.call_json("wsRun", "[]").unwrap(),
            r#"{"code":101,"content":"pong","error":""}"#
        );
        assert_eq!(server.join().unwrap(), "ping");
    }

    #[test]
    fn proxy_urls_encode_the_site_and_parameters() {
        assert_eq!(proxy_url("", "", "site", "{}", true), "");
        assert_eq!(
            proxy_url(
                "http://127.0.0.1:9/",
                "http://192.168.1.2:9/",
                "a b",
                r#"{"url":"x&y","do":"bad"}"#,
                true
            ),
            "http://127.0.0.1:9/proxy?do=js&siteKey=a%20b&url=x%26y"
        );
        assert_eq!(
            proxy_url(
                "http://127.0.0.1:9/",
                "http://192.168.1.2:9/",
                "s",
                "{}",
                false
            ),
            "http://192.168.1.2:9/proxy?do=js&siteKey=s"
        );
    }

    #[test]
    fn streams_socket_messages_to_the_plugin_callback() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = pholix_net::ws::tungstenite::accept(stream).unwrap();
            let message = socket.read().unwrap();
            socket
                .send(pholix_net::ws::tungstenite::Message::Text(
                    "pong".to_owned(),
                ))
                .unwrap();
            let text = match message {
                pholix_net::ws::tungstenite::Message::Text(text) => text,
                other => panic!("unexpected {other:?}"),
            };
            socket.close(None).unwrap();
            text
        });
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                &format!(
                    r#"import {{net}} from "catvod";
                    globalThis.socketRun = () => new Promise((resolve) => {{
                        net.connect("ws://{address}/socket", {{}}, (socket, event) => {{
                            if (event.type === "open") socket.send("ping");
                            else if (event.type === "message") {{ socket.close(); resolve(event.content); }}
                        }});
                    }})"#
                ),
                "socket-test",
            )
            .unwrap();
        assert_eq!(engine.call_json("socketRun", "[]").unwrap(), "pong");
        assert_eq!(server.join().unwrap(), "ping");
    }

    #[test]
    fn keeps_cookies_apart_in_network_sessions() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for index in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut buffer = [0_u8; 1024];
                while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                    let read = stream.read(&mut buffer).unwrap();
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..read]);
                }
                requests.push(String::from_utf8_lossy(&request).to_ascii_lowercase());
                let response: &[u8] = if index == 0 {
                    b"HTTP/1.1 200 OK\r\nSet-Cookie: sid=A; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                } else {
                    b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                };
                stream.write_all(response).unwrap();
            }
            requests
        });
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                &format!(
                    r#"import {{net}} from "catvod";
                    globalThis.sessionRun = async () => {{
                        const a = net.session();
                        const b = net.session();
                        const base = "http://{address}";
                        await a.req(base + "/login");
                        const cookie = a.getCookie(base);
                        await a.req(base + "/check");
                        await b.req(base + "/check");
                        a.setCookie(base, "sid=manual");
                        const manual = a.getCookie(base);
                        a.close();
                        b.close();
                        return {{ cookie, manual }};
                    }}"#
                ),
                "session-test",
            )
            .unwrap();
        assert_eq!(
            engine.call_json("sessionRun", "[]").unwrap(),
            r#"{"cookie":"sid=A","manual":"sid=manual"}"#
        );
        let requests = server.join().unwrap();
        assert!(requests[1].contains("cookie: sid=a"), "{}", requests[1]);
        assert!(!requests[2].contains("cookie:"), "{}", requests[2]);
    }

    #[test]
    fn downloads_files_through_the_net_module() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let read = stream.read(&mut buffer).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
            }
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
                )
                .unwrap();
            String::from_utf8_lossy(&request).into_owned()
        });
        let target =
            std::env::temp_dir().join(format!("pholix-download-{}.bin", std::process::id()));
        let _ = std::fs::remove_file(&target);
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                &format!(
                    r#"import {{net}} from "catvod";
                    globalThis.downloadRun = () => net.download({}, {}, {{ headers: {{ "X-Test": "1" }} }});"#,
                    serde_json::to_string(&format!("http://{address}/file")).unwrap(),
                    serde_json::to_string(&target.display().to_string()).unwrap()
                ),
                "download-test",
            )
            .unwrap();
        engine.call_json("downloadRun", "[]").unwrap();
        let request = server.join().unwrap();
        assert!(
            request.to_ascii_lowercase().contains("x-test: 1"),
            "{request}"
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"hello");
        let _ = std::fs::remove_file(target);
    }

    #[test]
    fn streams_bytes_in_chunks_through_open_stream() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 12\r\nConnection: close\r\n\r\nhello stream",
                )
                .unwrap();
        });
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                &format!(
                    r#"import {{net}} from "catvod";
                    globalThis.streamRun = async () => {{
                        const reader = await net.openStream("http://{address}/stream");
                        const first = await reader.read(4);
                        const rest = await reader.read(64);
                        const eof = await reader.read(1);
                        return {{
                            code: reader.code,
                            contentType: reader.contentType,
                            first: Array.from(new Uint8Array(first)),
                            rest: Array.from(new Uint8Array(rest)),
                            eof,
                        }};
                    }}"#
                ),
                "stream-test",
            )
            .unwrap();
        assert_eq!(
            engine.call_json("streamRun", "[]").unwrap(),
            r#"{"code":200,"contentType":"text/plain","first":[104,101,108,108],"rest":[111,32,115,116,114,101,97,109],"eof":null}"#
        );
        server.join().unwrap();
    }

    #[test]
    fn send_appends_params_to_the_query() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let read = stream.read(&mut buffer).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .unwrap();
            String::from_utf8_lossy(&request).into_owned()
        });
        let client =
            pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default()).unwrap();
        send(
            &client,
            &format!("http://{address}/path?x=1"),
            r#"{"params":{"a":"1","b":["x y","z"],"skip":null}}"#,
        )
        .unwrap();
        let request = server.join().unwrap();
        assert!(
            request.starts_with("GET /path?x=1&a=1&b=x+y&b=z HTTP/1.1"),
            "{request}"
        );
    }

    #[test]
    fn caches_module_loader_results_and_clears_them() {
        let dir = std::env::temp_dir().join(format!("pholix-cache-{}", std::process::id()));
        let engine = JsEngine::open("cache-test", &dir).unwrap();
        engine
            .eval_module(
                r#"import {net} from "catvod";
                globalThis.cacheRun = async () => {
                    let calls = 0;
                    const loader = async () => ({ value: ++calls });
                    const first = await net.cached("k", { ttl: 60000 }, loader);
                    const second = await net.cached("k", { ttl: 60000 }, loader);
                    const peeked = net.peek("k");
                    net.clearCache("k");
                    const third = await net.cached("k", { ttl: 60000 }, loader);
                    return { first, second, peeked, third, calls };
                }"#,
                "cache-test",
            )
            .unwrap();
        assert_eq!(
            engine.call_json("cacheRun", "[]").unwrap(),
            r#"{"first":{"value":1},"second":{"value":1},"peeked":{"value":1},"third":{"value":2},"calls":2}"#
        );
    }

    #[test]
    fn net_cache_evicts_past_the_per_plugin_quota() {
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                r#"import {net} from "catvod";
                globalThis.cacheCapacity = async () => {
                    for (let i = 0; i < 70; i++) await net.cached("k" + i, { ttl: 60000 }, async () => ({ i }));
                    return { first: net.peek("k0"), last: net.peek("k69") };
                };
                globalThis.cacheBytes = async () => {
                    for (let i = 0; i < 17; i++) await net.cached("big" + i, { ttl: 60000 }, async () => ({ v: "x".repeat(500 * 1024) }));
                    return { first: net.peek("big0"), last: net.peek("big16") === null ? null : net.peek("big16").v.length };
                }"#,
                "cache-quota",
            )
            .unwrap();
        assert_eq!(
            engine.call_json("cacheCapacity", "[]").unwrap(),
            r#"{"first":null,"last":{"i":69}}"#
        );
        assert_eq!(
            engine.call_json("cacheBytes", "[]").unwrap(),
            r#"{"first":null,"last":512000}"#
        );
    }

    #[test]
    fn local_store_rejects_writes_past_the_per_plugin_quota() {
        let dir = std::env::temp_dir().join(format!(
            "pholix-js-local-quota-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let engine = JsEngine::open("quota-test", &dir).unwrap();
        engine
            .eval_json(
                r#"globalThis.setBig = () => { local.set("big", "x".repeat(17 * 1024 * 1024)); return 1; }"#,
            )
            .unwrap();
        let error = engine.call_json("setBig", "[]").unwrap_err();
        assert!(error.to_string().contains("配额"), "{error}");
        engine.eval_json(r#"local.set("ok", 1)"#).unwrap();
        let reopened = JsEngine::open("quota-test", &dir).unwrap();
        assert_eq!(reopened.eval_json(r#"local.get("ok")"#).unwrap(), "1");
        assert_eq!(reopened.eval_json(r#"local.get("big")"#).unwrap(), "null");
    }

    #[test]
    fn evaluates_json_results() {
        let engine = JsEngine::new().unwrap();
        assert_eq!(engine.eval_json("1 + 1").unwrap(), "2");
        assert_eq!(
            engine.eval_json("({ a: [1, 'b'] })").unwrap(),
            r#"{"a":[1,"b"]}"#
        );
        assert_eq!(engine.eval_json("undefined").unwrap(), "null");
    }

    #[test]
    fn calls_a_global_function_with_json_arguments() {
        let engine = JsEngine::new().unwrap();
        engine
            .eval_json(
                "globalThis.home = (arg) => ({ echo: arg.keyword, len: arg.keyword.length })",
            )
            .unwrap();
        assert_eq!(
            engine.call_json("home", r#"[{"keyword":"影院"}]"#).unwrap(),
            r#"{"echo":"影院","len":2}"#
        );
        assert!(engine.call_json("home(); bad", "[]").is_err());
        assert_eq!(
            engine.eval_json("typeof missing").unwrap(),
            r#""undefined""#
        );
    }

    #[test]
    fn awaits_async_global_functions() {
        let engine = JsEngine::new().unwrap();
        engine
            .eval_json(
                "globalThis.later = async (value) => { await Promise.resolve(); return { value }; }",
            )
            .unwrap();
        assert_eq!(engine.call_json("later", "[7]").unwrap(), r#"{"value":7}"#);
        engine
            .eval_json(
                "globalThis.explode = async () => { await Promise.resolve(); throw new Error('boom'); }",
            )
            .unwrap();
        let error = engine.call_json("explode", "[]").unwrap_err();
        assert!(error.to_string().contains("boom"), "{error}");
    }

    #[test]
    fn req_fetches_text_and_logs_failures() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 1024];
            let _ = socket.read(&mut buffer);
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        });
        let engine = JsEngine::new().unwrap();
        let url = format!("http://{address}/x");
        let response: serde_json::Value =
            serde_json::from_str(&engine.eval_json(&format!("req(\"{url}\")")).unwrap()).unwrap();
        assert_eq!(response["code"], 200);
        assert_eq!(response["content"], "ok");
        assert_eq!(response["error"], "");
        let failed: serde_json::Value =
            serde_json::from_str(&engine.eval_json("req(\"http://127.0.0.1:1/x\")").unwrap())
                .unwrap();
        assert_eq!(failed["code"], "");
        assert_eq!(failed["content"], "");
        assert!(
            failed["error"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
        assert!(
            engine
                .take_logs()
                .iter()
                .any(|line| line.starts_with("req "))
        );
    }

    #[test]
    fn plugin_logs_are_drained_by_the_host() {
        let _ = take_plugin_logs();
        let engine = JsEngine::new().unwrap();
        engine.eval_json(r#"console.log("plugin-line")"#).unwrap();
        assert!(take_plugin_logs().iter().any(|line| line == "plugin-line"));
    }

    #[test]
    fn user_agent_uses_the_installed_handler_or_the_network_default() {
        set_user_agent_handler(None);
        let engine = JsEngine::new().unwrap();
        assert_eq!(
            engine.eval_json("__pholix_host.getUserAgent()").unwrap(),
            format!("{:?}", pholix_net::DEFAULT_USER_AGENT)
        );
        set_user_agent_handler(Some(Arc::new(|| "UA-Test/1.0".to_owned())));
        let engine = JsEngine::new().unwrap();
        assert_eq!(
            engine.eval_json("__pholix_host.getUserAgent()").unwrap(),
            r#""UA-Test/1.0""#
        );
        set_user_agent_handler(None);
    }

    #[test]
    fn crypto_globals_match_the_host_contract() {
        let engine = JsEngine::new().unwrap();
        assert_eq!(
            engine
                .eval_json(
                    r#"aes("AES/ECB/PKCS5Padding", true, "hello", false, "0123456789abcdef", "", true)"#
                )
                .unwrap(),
            r#""Z0x+8454yr2c7JwSWCOmOQ==""#
        );
        assert_eq!(
            engine
                .eval_json(
                    r#"aes("AES/ECB/PKCS5Padding", false, "Z0x+8454yr2c7JwSWCOmOQ==", true, "0123456789abcdef", "", false)"#
                )
                .unwrap(),
            r#""hello""#
        );
        let random = engine.eval_json("random(32).length").unwrap();
        assert_eq!(random, "43");
        assert_eq!(engine.eval_json("random(0)").unwrap(), r#""""#);
    }

    #[test]
    fn html_query_matches_the_catvod_plan_contract() {
        let engine = JsEngine::new().unwrap();
        let plan = r#"{queries:{items:{selector:".item",fields:{href:{selector:"a",attribute:"href"},tags:{selector:"span",all:true}}}}}"#;
        let html =
            r#"<ul><li class="item"><a href="/a">A</a><span>x</span><span>y</span></li></ul>"#;
        let source = format!(
            r#"(() => {{
                const result = htmlQuery({html:?}, {plan});
                return [result.items.length, result.items[0].href, result.items[0].tags.join(",")];
            }})()"#
        );
        assert_eq!(engine.eval_json(&source).unwrap(), r#"[1,"/a","x,y"]"#);
        let error = engine
            .eval_json(r#"(() => { try { htmlQuery("<p>x</p>", {}); return "ok"; } catch (e) { return e.message; } })()"#)
            .unwrap();
        assert!(
            error.contains("HTML query requires 1..16 queries"),
            "{error}"
        );
    }

    #[test]
    fn drpy_pdfh_and_pdfa_globals_drive_rulekit_rules() {
        let engine = JsEngine::new().unwrap();
        let html = r#"<div class="d-touch"><span class="name">CCTV1</span><span class="name">CCTV2</span><a class="me" href="/play/1">go</a></div>"#;
        let html = serde_json::to_string(html).unwrap();
        let source = format!(
            r#"(() => {{
                const html = {html};
                const tabs = pdfa(html, "body&&.d-touch");
                return [
                    tabs.length,
                    pdfh(tabs[0], ".name:eq(1)&&Text"),
                    pdfh(html, "a.me&&href"),
                    pd(html, "a.me&&href", "https://example.com/list/"),
                    jsp.pdfh(html, "body&&script&&Html"),
                ];
            }})()"#
        );
        assert_eq!(
            engine.eval_json(&source).unwrap(),
            r#"[1,"CCTV2","/play/1","https://example.com/play/1",""]"#
        );
    }

    #[test]
    fn url_and_translation_globals_match_the_catvod_host() {
        let engine = JsEngine::new().unwrap();
        assert_eq!(
            engine
                .eval_json(r#"joinUrl("http://a/b/c/d;p?q", "../g")"#)
                .unwrap(),
            r#""http://a/b/g""#
        );
        assert_eq!(
            engine.eval_json(r#"s2t("汉字转换")"#).unwrap(),
            r#""漢字轉換""#
        );
        assert_eq!(
            engine.eval_json(r#"t2s("漢字轉換")"#).unwrap(),
            r#""汉字转换""#
        );
        assert_eq!(engine.eval_json("md5X === md5").unwrap(), "true");
        assert_eq!(engine.eval_json("sha256X === sha256").unwrap(), "true");
    }

    #[test]
    fn hashes_and_base64_match_the_catvod_host() {
        let engine = JsEngine::new().unwrap();
        assert_eq!(
            engine.eval_json("md5(\"abc\")").unwrap(),
            r#""900150983cd24fb0d6963f7d28e17f72""#
        );
        assert_eq!(
            engine.eval_json("sha256(\"abc\")").unwrap(),
            r#""ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad""#
        );
        assert_eq!(
            engine.eval_json("base64(\"hello\")").unwrap(),
            r#""aGVsbG8=""#
        );
        assert_eq!(
            engine.eval_json("base64Decode(\"5L2g5aW9\")").unwrap(),
            r#""你好""#
        );
        assert_eq!(engine.eval_json("base64Decode(\"%%%\")").unwrap(), r#""""#);
    }

    #[test]
    fn local_round_trips_json_and_survives_reopen() {
        let dir = std::env::temp_dir().join(format!(
            "pholix-js-local-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        {
            let engine = JsEngine::open("site-a", &dir).unwrap();
            assert_eq!(
                engine
                    .eval_json(
                        r#"local.set("cfg", { a: [1, "b"] }); JSON.stringify(local.get("cfg"))"#
                    )
                    .unwrap(),
                r#""{\"a\":[1,\"b\"]}""#
            );
            assert_eq!(
                engine
                    .eval_json(r#"local.get("missing", "fallback")"#)
                    .unwrap(),
                r#""fallback""#
            );
            assert_eq!(engine.eval_json(r#"local.get("missing")"#).unwrap(), "null");
        }
        let engine = JsEngine::open("site-a", &dir).unwrap();
        assert_eq!(
            engine
                .eval_json(r#"JSON.stringify(local.get("cfg"))"#)
                .unwrap(),
            r#""{\"a\":[1,\"b\"]}""#
        );
        engine.eval_json(r#"local.delete("cfg")"#).unwrap();
        assert_eq!(engine.eval_json(r#"local.get("cfg", 0)"#).unwrap(), "0");
        drop(engine);
        let engine = JsEngine::open("site-b", &dir).unwrap();
        assert_eq!(engine.eval_json(r#"local.get("cfg", 0)"#).unwrap(), "0");
        assert!(JsEngine::open("", &dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_without_a_directory_stays_in_memory() {
        let engine = JsEngine::new().unwrap();
        engine
            .eval_json(r#"local.set("k", "v"); JSON.stringify(local.get("k"))"#)
            .unwrap();
        assert_eq!(
            engine
                .eval_json(r#"JSON.stringify(local.get("k"))"#)
                .unwrap(),
            r#""\"v\"""#
        );
        assert!(!std::path::Path::new("spider-local").exists());
    }

    #[test]
    fn dialog_round_trips_through_the_host_handler() {
        set_dialog_handler(Some(Arc::new(|options: &str| {
            Some(format!(
                r#"{{"button":"ok","values":{{"options":{}}}}}"#,
                options
            ))
        })));
        let engine = JsEngine::new().unwrap();
        let answer = engine
            .eval_json(r#"JSON.stringify(__pholix_host.dialog({title:"t", inputs:[]}, null))"#)
            .unwrap();
        assert!(answer.contains(r#"\"button\":\"ok\""#), "{answer}");
        set_dialog_handler(Some(Arc::new(|_: &str| None)));
        assert_eq!(
            engine
                .eval_json(r#"__pholix_host.dialog({}, null)"#)
                .unwrap(),
            "null"
        );
        set_dialog_handler(None);
    }

    #[test]
    fn dialog_callbacks_round_trip_through_the_session_handler() {
        set_dialog_session_handler(Some(Arc::new(
            |options: &str, id: &str, session: DialogSession| {
                if id != "1" || !options.contains(r#""title":"t""#) {
                    return false;
                }
                std::thread::spawn(move || {
                    let DialogSession { commands, outcomes } = session;
                    // 第一次点击「刷新」：回调返回补丁，对话框保持打开。
                    commands
                        .send(DialogCommand::Action(
                            r#"{"button":"refresh","values":{"code":"1"}}"#.to_owned(),
                        ))
                        .unwrap();
                    match outcomes.recv().unwrap() {
                        DialogOutcome::Patch(patch) => {
                            let value: serde_json::Value = serde_json::from_str(&patch).unwrap();
                            assert_eq!(value["message"], "已刷新");
                            assert_eq!(value["values"]["code"], "42");
                            assert_eq!(value["close"], false);
                        }
                        other => panic!("unexpected outcome: {other:?}"),
                    }
                    // 第二次点击「确定」：回调返回空补丁，宿主关闭并带回当前值。
                    commands
                        .send(DialogCommand::Action(
                            r#"{"button":"ok","values":{"code":"42"}}"#.to_owned(),
                        ))
                        .unwrap();
                    match outcomes.recv().unwrap() {
                        DialogOutcome::Patch(patch) => assert_eq!(patch, "{}"),
                        other => panic!("unexpected outcome: {other:?}"),
                    }
                    commands
                        .send(DialogCommand::Close(Some(
                            r#"{"button":"ok","values":{"code":"42"}}"#.to_owned(),
                        )))
                        .unwrap();
                });
                true
            },
        )));
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                r#"import host from "catvod:host";
                import {dialog, dialogActions} from "assets://js/lib/dialog.js";
                host.attach({}, dialogActions);
                globalThis.runDialog = async () => {
                    const result = await dialog(
                        {title: "t", buttons: [{id: "refresh", label: "刷新", close: false}, {id: "ok", label: "确定"}]},
                        async (event) => {
                            await Promise.resolve();
                            if (event.button === "refresh") return { message: "已刷新", values: { code: "42" }, close: false };
                            return {};
                        },
                    );
                    return JSON.stringify(result);
                };"#,
                "dialog-callback",
            )
            .unwrap();
        let answer = engine.call_json("runDialog", "[]").unwrap();
        assert!(answer.contains(r#""code":"42""#), "{answer}");
        assert!(answer.contains(r#""button":"ok""#), "{answer}");

        // 回调抛错：插件收到异常，宿主按失败处理。
        set_dialog_session_handler(Some(Arc::new(
            |_options: &str, _id: &str, session: DialogSession| {
                std::thread::spawn(move || {
                    let DialogSession { commands, outcomes } = session;
                    commands
                        .send(DialogCommand::Action(
                            r#"{"button":"ok","values":{}}"#.to_owned(),
                        ))
                        .unwrap();
                    assert!(matches!(outcomes.recv().unwrap(), DialogOutcome::Failed(_)));
                });
                true
            },
        )));
        let engine = JsEngine::new().unwrap();
        engine
            .eval_module(
                r#"import host from "catvod:host";
                import {dialog, dialogActions} from "assets://js/lib/dialog.js";
                host.attach({}, dialogActions);
                globalThis.runBroken = async () => {
                    await dialog({title: "t"}, async () => { throw new Error("回调失败"); });
                };"#,
                "dialog-broken",
            )
            .unwrap();
        assert!(engine.call_json("runBroken", "[]").is_err());
        set_dialog_session_handler(None);
    }

    #[test]
    fn open_web_validates_the_catvod_options() {
        assert_eq!(
            web_url(r#"{"url":"https://example.com/login"}"#).as_deref(),
            Some("https://example.com/login")
        );
        assert_eq!(
            web_url(r#"{"url":"http://example.com","mode":"view"}"#).as_deref(),
            Some("http://example.com")
        );
        assert_eq!(
            web_url(r#"{"url":"https://example.com","mode":"browser"}"#).as_deref(),
            Some("https://example.com")
        );
        assert_eq!(web_url(r#"{"url":"file:///etc/passwd"}"#), None);
        assert_eq!(
            web_url(r#"{"url":"https://example.com","mode":"other"}"#),
            None
        );
        assert_eq!(web_url(r#"{"mode":"view"}"#), None);
        assert_eq!(web_url("not json"), None);
    }

    #[test]
    fn open_web_round_trips_through_the_host_handler() {
        set_web_handler(Some(Arc::new(|options: &str| {
            options.contains("https://example.com")
        })));
        let engine = JsEngine::new().unwrap();
        assert_eq!(
            engine
                .eval_json(r#"__pholix_host.openWeb({url:"https://example.com/login"})"#)
                .unwrap(),
            "true"
        );
        assert_eq!(
            engine
                .eval_json(r#"__pholix_host.openWeb({url:"https://other.example"})"#)
                .unwrap(),
            "false"
        );
        set_web_handler(None);
        assert_eq!(
            engine
                .eval_json(r#"__pholix_host.openWeb({url:"https://example.com"})"#)
                .unwrap(),
            "false"
        );
    }

    #[test]
    fn captures_console_log() {
        let engine = JsEngine::new().unwrap();
        engine
            .eval_json(r#"console.log("a", 1, { b: 2 })"#)
            .unwrap();
        assert_eq!(engine.take_logs(), vec![r#"a 1 {"b":2}"#]);
        assert!(engine.take_logs().is_empty());
    }
}
