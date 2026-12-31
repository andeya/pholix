//! CatVod JS 插件到 `pholix_spider::Spider` 的适配。
//!
//! 同时支持经典全局函数插件与 ES 模块插件（`import {Spider} from "catvod"`
//! + `export default class extends Spider`）。
//!
//! 模块插件走包装层，`catvod:host` 由内嵌宿主对象提供。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use pholix_spider::{Spider, SpiderError};

use crate::{CancelToken, JsEngine, JsError};

/// 单次插件调用的默认上限。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// 插件启动参数。
#[derive(Debug, Clone)]
pub struct JsSpiderOptions {
    /// 站点 key；存在时启用持久化 `local`。
    pub site_key: String,
    /// 应用数据目录；配合 `site_key` 使用。
    pub local_dir: Option<PathBuf>,
    /// `init(extend)` 的参数；`None` 表示不调用，`Some` 时仅在插件定义了 `init` 后调用。
    pub init: Option<String>,
    /// 插件源码的模块名（通常是站点 `api` URL）；ES 模块的相对导入以它为基准。
    pub url: String,
    /// Node 站点的路由前缀（如 `/spider/ffm3u8/3`）；仅 `NodeSpider` 使用，空串表示根路由。
    pub node_route: String,
    /// 单次调用/启动的上限；超时由 quickjs 中断处理器中止。
    pub timeout: Duration,
}

impl Default for JsSpiderOptions {
    fn default() -> Self {
        Self {
            site_key: String::new(),
            local_dir: None,
            init: None,
            url: String::new(),
            node_route: String::new(),
            timeout: DEFAULT_TIMEOUT,
        }
    }
}

enum Job {
    Call {
        name: String,
        args: String,
        timeout: Option<Duration>,
        reply: Sender<Result<String, JsError>>,
    },
    StartDanmaku {
        id: String,
        sender: Sender<serde_json::Value>,
        reply: Sender<Result<u64, JsError>>,
    },
    StopDanmaku {
        token: u64,
    },
    Stop,
}

/// 一条插件弹幕订阅；`Drop` 时通知插件停止。
pub struct DanmakuSubscription {
    receiver: Receiver<serde_json::Value>,
    sender: Sender<Job>,
    token: u64,
}

impl DanmakuSubscription {
    /// 插件通过 `host.emitDanmaku(token, item)` 投递的条目。
    #[must_use]
    pub fn receiver(&self) -> &Receiver<serde_json::Value> {
        &self.receiver
    }

    /// 订阅 token；调试日志用。
    #[must_use]
    pub fn token(&self) -> u64 {
        self.token
    }

    /// 主动停止订阅并等待插件释放回调；重复调用无副作用。
    pub fn close(&mut self) {
        if self.token != 0 {
            let _ = self.sender.send(Job::StopDanmaku { token: self.token });
            self.token = 0;
        }
    }
}

impl Drop for DanmakuSubscription {
    fn drop(&mut self) {
        self.close();
    }
}

/// 在独立线程里持有一个 `JsEngine` 的插件实例。
///
/// `JsEngine` 是 `!Send`，但 `Spider` 要求 `Send`，因此所有调用都经通道串行到工作线程。
pub struct JsSpider {
    sender: Sender<Job>,
    worker: Option<std::thread::JoinHandle<()>>,
    site_key: String,
    cancel: CancelToken,
}

impl JsSpider {
    /// 求值插件源码并等待工作线程就绪；`init` 失败时返回原始错误。
    ///
    /// # Errors
    /// 源码语法/运行错误、`init` 抛错或线程创建失败。
    pub fn spawn(source: &str, options: JsSpiderOptions) -> Result<Self, JsError> {
        Self::spawn_mode(source, options, false)
    }

    fn spawn_mode(source: &str, options: JsSpiderOptions, node: bool) -> Result<Self, JsError> {
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (sender, jobs) = mpsc::channel::<Job>();
        let site_key = options.site_key.clone();
        let source = source.to_owned();
        let worker = std::thread::Builder::new()
            .name("pholix-js-spider".to_owned())
            .stack_size(4 * 1024 * 1024)
            .spawn(move || run(source, options, node, jobs, ready_tx))
            .map_err(|error| JsError::new(format!("启动 JS 工作线程失败：{error}")))?;
        match ready_rx.recv() {
            Ok(Ok(cancel)) => Ok(Self {
                sender,
                worker: Some(worker),
                site_key,
                cancel,
            }),
            Ok(Err(error)) => {
                let _ = worker.join();
                Err(error)
            }
            Err(_) => {
                let _ = worker.join();
                Err(JsError::new("JS 工作线程未报告启动结果"))
            }
        }
    }

    /// 插件对应的站点 key；未配置时为空串。
    #[must_use]
    pub fn site_key(&self) -> &str {
        &self.site_key
    }

    /// 订阅插件弹幕：调用插件 `startDanmaku(id, token)`，之后宿主侧 `recv` 收条目。
    ///
    /// # Errors
    /// 工作线程退出、插件未实现 `startDanmaku` 或调用失败。
    pub fn danmaku(&self, id: &str) -> Result<DanmakuSubscription, SpiderError> {
        let (sender, receiver) = mpsc::channel();
        let (reply, answer) = mpsc::channel();
        self.sender
            .send(Job::StartDanmaku {
                id: id.to_owned(),
                sender,
                reply,
            })
            .map_err(|_| SpiderError::new("JS 工作线程已退出"))?;
        let token = answer
            .recv()
            .map_err(|_| SpiderError::new("JS 工作线程未返回结果"))?
            .map_err(|error| SpiderError::new(error.to_string()))?;
        Ok(DanmakuSubscription {
            receiver,
            sender: self.sender.clone(),
            token,
        })
    }

    /// 取消正在执行的调用；被取消的实例需重建。
    #[must_use]
    pub fn cancel_token(&self) -> CancelToken {
        self.cancel.clone()
    }

    /// 直接调用插件导出的任意方法（调试接口用）：`args` 是 JSON 数组，
    /// `timeout` 可覆盖本次调用上限；返回结果的 JSON 文本。
    ///
    /// # Errors
    /// 工作线程退出、插件未定义该方法、参数非法、超时或已被取消。
    pub fn invoke(
        &self,
        name: &str,
        args: &str,
        timeout: Option<Duration>,
    ) -> Result<String, SpiderError> {
        let (reply, answer) = mpsc::channel();
        self.sender
            .send(Job::Call {
                name: name.to_owned(),
                args: args.to_owned(),
                timeout,
                reply,
            })
            .map_err(|_| SpiderError::new("JS 工作线程已退出"))?;
        answer
            .recv()
            .map_err(|_| SpiderError::new("JS 工作线程未返回结果"))?
            .map_err(|error| SpiderError::new(error.to_string()))
    }

    fn call(&self, name: &str, args: String) -> Result<String, SpiderError> {
        self.invoke(name, &args, None)
    }
}

impl std::fmt::Debug for JsSpider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JsSpider")
            .field("site_key", &self.site_key)
            .finish_non_exhaustive()
    }
}

impl Drop for JsSpider {
    fn drop(&mut self) {
        let _ = self.sender.send(Job::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run(
    source: String,
    options: JsSpiderOptions,
    node: bool,
    jobs: Receiver<Job>,
    ready: mpsc::SyncSender<Result<CancelToken, JsError>>,
) {
    let engine = match startup(&source, &options, node) {
        Ok(engine) => engine,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let cancel = engine.cancel_token();
    if ready.send(Ok(cancel)).is_err() {
        return;
    }
    let mut poisoned = false;
    for job in jobs {
        match job {
            Job::Call {
                name,
                args,
                timeout,
                reply,
            } => {
                let timeout = timeout.unwrap_or(options.timeout);
                let (result, poisoned_now) = guarded(&engine, &name, &args, timeout, poisoned);
                poisoned |= poisoned_now;
                let _ = reply.send(result);
            }
            Job::StartDanmaku { id, sender, reply } => {
                if poisoned {
                    let _ = reply.send(Err(poisoned_error()));
                    continue;
                }
                let token = engine.add_danmaku(sender);
                let args = serde_json::json!([id, token]).to_string();
                let (result, poisoned_now) =
                    guarded(&engine, "startDanmaku", &args, options.timeout, poisoned);
                poisoned |= poisoned_now;
                if result.is_err() {
                    engine.remove_danmaku(token);
                }
                let _ = reply.send(result.map(|_| token));
            }
            Job::StopDanmaku { token } => {
                if engine.remove_danmaku(token) && !poisoned {
                    engine.set_timeout(Some(options.timeout));
                    let _ =
                        engine.call_json("stopDanmaku", &serde_json::json!([token]).to_string());
                    engine.set_timeout(None);
                }
            }
            Job::Stop => break,
        }
    }
}

/// 插件实例因超时/取消中止后的统一提示。
fn poisoned_error() -> JsError {
    JsError::new("JS 插件已因超时中止，需重建实例".to_owned())
}

/// 启动插件：建引擎 → 设站点键 → 加载 → `init`，并把启动超时与加载失败分开报告。
fn startup(source: &str, options: &JsSpiderOptions, node: bool) -> Result<JsEngine, JsError> {
    let engine = open_engine(options)?;
    engine.set_timeout(Some(options.timeout));
    let loaded = engine
        .set_site_key(&options.site_key)
        .and_then(|()| load(&engine, source, options, node))
        .and_then(|()| {
            if node {
                return Ok(());
            }
            if let Some(extend) = &options.init
                && engine.eval_json("typeof init")? == "\"function\""
            {
                engine.call_json("init", &serde_json::json!([extend]).to_string())?;
            }
            Ok(())
        });
    let timed_out = engine.timed_out();
    engine.set_timeout(None);
    if timed_out {
        return Err(JsError::new(format!(
            "JS 插件启动超时（{}s）",
            options.timeout.as_secs()
        )));
    }
    loaded?;
    Ok(engine)
}

/// 带超时执行一次插件调用；返回结果与「本次失败是否已废掉实例」。
fn guarded(
    engine: &JsEngine,
    name: &str,
    args: &str,
    timeout: std::time::Duration,
    poisoned: bool,
) -> (Result<String, JsError>, bool) {
    if poisoned {
        return (Err(poisoned_error()), false);
    }
    engine.set_timeout(Some(timeout));
    let result = engine.call_json(name, args);
    let cancelled = engine.cancelled();
    let timed_out = engine.timed_out();
    engine.set_timeout(None);
    match (cancelled, timed_out, result) {
        (true, _, Err(_)) => (
            Err(JsError::new(format!("JS 插件 {name} 已取消，需重建实例"))),
            true,
        ),
        (_, true, Err(_)) => (
            Err(JsError::new(format!(
                "JS 插件 {name} 超时（{}s）",
                timeout.as_secs()
            ))),
            true,
        ),
        (_, _, result) => (result, false),
    }
}

/// 加载插件：模块语法走 ES 模块 + `spider.js` 包装，否则按经典脚本求值。
fn load(
    engine: &JsEngine,
    source: &str,
    options: &JsSpiderOptions,
    node: bool,
) -> Result<(), JsError> {
    if node {
        return load_node(engine, source, options);
    }
    if !is_module(source) {
        engine.eval_json(source)?;
        return Ok(());
    }
    let name = if options.url.is_empty() {
        "pholix://plugin.js"
    } else {
        &options.url
    };
    engine.register_module(name, source);
    engine.prefetch_modules(name, source);
    engine.eval_module(source, name)?;
    let quoted = serde_json::to_string(name).unwrap_or_else(|_| "\"plugin.js\"".to_owned());
    let bootstrap = include_str!("../assets/js/lib/spider.js").replacen("%s", &quoted, 1);
    engine.eval_module(&bootstrap, &format!("{name}#spider"))?;
    engine.eval_json(METHOD_WRAPPERS)?;
    Ok(())
}

fn is_module(source: &str) -> bool {
    source.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("import ") || line.starts_with("export ")
    })
}

/// Node bundle 的 CommonJS 全局环境：`require`、`module`/`exports`、`process`、`Buffer` 与 `fetch`。
const NODE_PRELUDE: &str = r#"
(() => {
  const node = globalThis.__pholix_node;
  globalThis.process = node.process;
  globalThis.Buffer = node.Buffer;
  globalThis.global = globalThis;
  globalThis.URL = node.url.URL;
  globalThis.URLSearchParams = node.url.URLSearchParams;
  globalThis.TextEncoder = node.TextEncoder;
  globalThis.TextDecoder = node.TextDecoder;
  globalThis.setTimeout = node.timers.setTimeout;
  globalThis.clearTimeout = node.timers.clearTimeout;
  globalThis.setInterval = node.timers.setInterval;
  globalThis.clearInterval = node.timers.clearInterval;
  globalThis.setImmediate = node.timers.setImmediate;
  globalThis.clearImmediate = node.timers.clearImmediate;
  globalThis.queueMicrotask = (callback) => Promise.resolve().then(callback);
  globalThis.module = { exports: {} };
  globalThis.exports = globalThis.module.exports;
  // Node 运行时的宿主契约：`catServerFactory` 创建内存 http 服务，`catDartServerPort` 返回桥接端口。
  globalThis.catDartServerPort = () => 0;
  globalThis.catServerFactory = (handler) => node.http.createServer(handler);
  node.process.env.HOST = "127.0.0.1";
  node.process.env.PORT = "0";
  node.process.env.CATVOD_DISABLE_AUTOSTART = "1";
  node.process.env.HOME = "/";
  node.process.argv = ["node", "index.js"];
  globalThis.__pholix_node_config = "{}";
  globalThis.__pholix_load_config = (source) => {
    const previousModule = globalThis.module;
    const previousExports = globalThis.exports;
    const configModule = { exports: {} };
    globalThis.module = configModule;
    globalThis.exports = configModule.exports;
    try {
      const load = new Function("exports", "require", "module", "__filename", "__dirname", source);
      load(configModule.exports, globalThis.require, configModule, globalThis.__pholix_bundle_url, "");
    } finally {
      globalThis.module = previousModule;
      globalThis.exports = previousExports;
    }
    const exported = configModule.exports;
    const value = exported && exported.default !== undefined ? exported.default : exported;
    globalThis.__pholix_node_config = JSON.stringify(value === undefined ? {} : value);
  };
  globalThis.__pholix_start_node = async () => {
    const exported = globalThis.module && globalThis.module.exports;
    const runtime = exported && exported.default !== undefined ? exported.default : exported;
    if (!runtime || typeof runtime.start !== "function") return false;
    try {
      await runtime.start(JSON.parse(globalThis.__pholix_node_config || "{}"));
    } catch (error) {
      const detail = error && error.message ? error.message : String(error);
      const stack = error && error.stack ? "\n" + error.stack : "";
      throw new Error(detail + stack);
    }
    // fastify 等框架的 `listen()` 是异步的：等内存服务注册完成再返回。
    for (let turn = 0; turn < 500 && !globalThis.__pholix_http_server; turn += 1) {
      await new Promise((resolve) => node.timers.setImmediate(resolve));
    }
    return true;
  };
  const cache = Object.create(null);
  const load = (key, factory) => {
    if (cache[key]) return cache[key].exports;
    const module = { exports: {} };
    cache[key] = module;
    try {
      factory(module, module.exports);
    } catch (error) {
      delete cache[key];
      throw error;
    }
    return module.exports;
  };
  const requireRelative = (key) => {
    const base = globalThis.__pholix_bundle_url;
    if (!base) throw new Error("node bundle 不支持相对 require：" + key);
    const resolved = new URL(key, base).href;
    return load(resolved, (module, exports) => {
      const result = globalThis.__pholix_host.req(resolved, { headers: {}, method: "GET", body: "" });
      if (result.error || !(result.code >= 200 && result.code < 300)) {
        throw new Error("加载相对模块失败：" + resolved + (result.error ? " (" + result.error + ")" : ""));
      }
      const source = typeof result.content === "string" ? result.content : node.utf8String(result.content);
      const fn = new Function("exports", "require", "module", "__filename", "__dirname", source + "\n//# sourceURL=" + resolved);
      fn(exports, globalThis.require, module, resolved, resolved.replace(/\/[^/]*$/, ""));
    });
  };
  globalThis.require = (name) => {
    const key = String(name);
    if (key.startsWith(".") || key.startsWith("/")) return requireRelative(key);
    const builtin = key.replace(/^node:/, "");
    if (Object.prototype.hasOwnProperty.call(node, builtin)) return node[builtin];
    throw new Error("不支持的 Node 内置模块：" + key);
  };
  globalThis.fetch = async (url, options) => {
    const value = options || {};
    const result = globalThis.__pholix_host.req(String(url), {
      headers: value.headers || {},
      method: value.method || "GET",
      body: value.body == null ? "" : String(value.body),
    });
    const text = typeof result.content === "string" ? result.content : node.utf8String(result.content);
    const headers = result.headers || {};
    return {
      ok: result.code >= 200 && result.code < 300,
      status: result.code,
      text: async () => text,
      json: async () => JSON.parse(text),
      headers: { get: (name) => headers[String(name).toLowerCase()] ?? null },
    };
  };
})();
"#;

/// 取 bundle 同目录的 `index.config.js`（Node 运行时契约）；缺失或失败返回 `None`。
fn node_config_source(bundle_url: &str) -> Option<String> {
    let parsed = url::Url::parse(bundle_url).ok()?;
    let config_url = parsed.join("index.config.js").ok()?;
    let client =
        pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default()).ok()?;
    let response = client
        .execute(&pholix_net::http::Request::new(config_url.as_str()))
        .ok()?;
    if !(200..300).contains(&response.status) {
        return None;
    }
    Some(response.text())
}

/// 加载 `node:` 站点 bundle：先装运行时垫片，再按 CommonJS 脚本求值；
/// bundle 导出 `start(config)` 时读取同目录 `index.config.js` 作为 config 并启动服务。
fn load_node(engine: &JsEngine, source: &str, options: &JsSpiderOptions) -> Result<(), JsError> {
    let bundle_url = options.url.as_str();
    engine.eval_script(pholix_node::runtime())?;
    let quoted = serde_json::to_string(bundle_url).unwrap_or_else(|_| "\"\"".to_owned());
    engine.eval_script(&format!("globalThis.__pholix_bundle_url = {quoted};"))?;
    engine.eval_script(NODE_PRELUDE)?;
    let home = options
        .local_dir
        .as_ref()
        .map(|dir| dir.to_string_lossy().into_owned())
        .unwrap_or_else(|| "/".to_owned());
    let quoted_home = serde_json::to_string(&home).unwrap_or_else(|_| "\"/\"".to_owned());
    engine.eval_script(&format!("process.env.HOME = {quoted_home};"))?;
    engine.eval_script(source)?;
    if let Some(config) = node_config_source(bundle_url) {
        let quoted = serde_json::to_string(&config).unwrap_or_else(|_| "\"\"".to_owned());
        engine.eval_script(&format!("__pholix_load_config({quoted});"))?;
    }
    let started = engine.call_json("__pholix_start_node", "[]")?;
    if started.trim() != "true" {
        return Err(JsError::new(
            "Node bundle 未导出 start(config)，无法按 Node 契约启动".to_owned(),
        ));
    }
    Ok(())
}

/// `node:` 站点：进程内执行 Node 运行时契约的 bundle（`module.exports.start(config)` +
/// `catServerFactory`/`node:http` 内存服务端），宿主把 `/<route>/home`、`/category` 等路由
/// 按 POST JSON 直接分派给已注册的 handler。
pub struct NodeSpider {
    inner: JsSpider,
    route: String,
}

impl NodeSpider {
    /// 求值 bundle、调用导出的 `start(config)` 并等待 HTTP handler 就绪。
    ///
    /// # Errors
    /// 脚本语法/运行错误、`start` 抛错或线程创建失败。
    pub fn spawn(source: &str, options: JsSpiderOptions) -> Result<Self, JsError> {
        let mut route = options.node_route.trim().trim_end_matches('/').to_owned();
        if !route.is_empty() && !route.starts_with('/') {
            route.insert(0, '/');
        }
        let init = options.init.clone();
        let spider =
            JsSpider::spawn_mode(source, options, true).map(|inner| Self { inner, route })?;
        if let Some(ext) = init {
            let body = serde_json::json!({ "ext": ext, "extend": ext }).to_string();
            // 未实现 `/init` 的轻量 bundle 容忍 404。
            let _ = spider.route("POST", "/init", &body);
        }
        Ok(spider)
    }

    fn route(&self, method: &str, path: &str, body: &str) -> Result<String, SpiderError> {
        self.dispatch(method, &format!("{}{}", self.route, path), body)
    }

    fn dispatch(&self, method: &str, full: &str, body: &str) -> Result<String, SpiderError> {
        let args = serde_json::json!([method, full, "{}", body]).to_string();
        let raw = self.inner.invoke("__pholix_http_dispatch", &args, None)?;
        let response: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|error| SpiderError::new(format!("Node 插件响应解析失败：{error}")))?;
        let status = response
            .get("status")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let text = response
            .get("body")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if !(200..300).contains(&status) {
            let excerpt: String = text.chars().take(200).collect();
            return Err(SpiderError::new(format!(
                "Node 插件返回 HTTP {status}：{excerpt}"
            )));
        }
        Ok(text)
    }

    fn detail(&self, id: &str) -> Result<String, SpiderError> {
        self.route(
            "POST",
            "/detail",
            &serde_json::json!({ "id": id }).to_string(),
        )
    }

    /// `GET /config`：node 多站点配置展开入口（`/config`）。
    ///
    /// # Errors
    /// 运行时错误或 `/config` 返回非 2xx。
    pub fn config(&self) -> Result<String, SpiderError> {
        self.dispatch("GET", "/config", "")
    }
}

impl std::fmt::Debug for NodeSpider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeSpider")
            .field("site_key", &self.inner.site_key)
            .field("route", &self.route)
            .finish_non_exhaustive()
    }
}

impl Spider for NodeSpider {
    fn home_content(&mut self, filter: bool) -> Result<String, SpiderError> {
        let body = serde_json::json!({ "filter": filter }).to_string();
        self.route("POST", "/home", &body)
    }

    fn home_video_content(&mut self) -> Result<String, SpiderError> {
        let first = self.route("POST", "/homeVod", "{}");
        match first {
            Ok(text) if !text.is_empty() => Ok(text),
            _ => self.route("POST", "/homeVideo", "{}"),
        }
    }

    fn category_content(
        &mut self,
        tid: &str,
        page: &str,
        filter: bool,
        extend: &BTreeMap<String, String>,
    ) -> Result<String, SpiderError> {
        let body = serde_json::json!({
            "id": tid,
            "page": page,
            "filter": filter,
            "filters": extend,
        })
        .to_string();
        self.route("POST", "/category", &body)
    }

    fn detail_content(&mut self, ids: &[String]) -> Result<String, SpiderError> {
        let Some((first, rest)) = ids.split_first() else {
            return Ok("{}".to_owned());
        };
        let text = self.detail(first)?;
        if rest.is_empty() {
            return Ok(text);
        }
        let mut merged: serde_json::Value = serde_json::from_str(&text)
            .map_err(|error| SpiderError::new(format!("Node 插件响应解析失败：{error}")))?;
        for id in rest {
            let next = self.detail(id)?;
            let next: serde_json::Value = serde_json::from_str(&next)
                .map_err(|error| SpiderError::new(format!("Node 插件响应解析失败：{error}")))?;
            if let (Some(list), Some(items)) = (
                merged
                    .get_mut("list")
                    .and_then(serde_json::Value::as_array_mut),
                next.get("list").and_then(serde_json::Value::as_array),
            ) {
                list.extend(items.iter().cloned());
            }
        }
        Ok(merged.to_string())
    }

    fn search_content(
        &mut self,
        key: &str,
        quick: bool,
        page: &str,
    ) -> Result<String, SpiderError> {
        let body = serde_json::json!({ "wd": key, "quick": quick, "page": page }).to_string();
        self.route("POST", "/search", &body)
    }

    fn player_content(
        &mut self,
        flag: &str,
        id: &str,
        vip_flags: &[String],
    ) -> Result<String, SpiderError> {
        let body = serde_json::json!({ "flag": flag, "id": id, "flags": vip_flags }).to_string();
        self.route("POST", "/play", &body)
    }

    fn live_content(&mut self, url: &str) -> Result<String, SpiderError> {
        let body = serde_json::json!({ "url": url }).to_string();
        self.route("POST", "/live", &body)
    }

    fn action(&mut self, action: &str) -> Result<String, SpiderError> {
        let body = serde_json::json!({ "action": action }).to_string();
        self.route("POST", "/action", &body)
    }

    fn manual_video_check(&mut self) -> Result<bool, SpiderError> {
        let body = serde_json::json!({ "clip": "" }).to_string();
        match self.route("POST", "/support", &body) {
            Ok(text) => Ok(!text.is_empty()),
            Err(_) => Ok(false),
        }
    }

    fn is_video_format(&mut self, url: &str) -> Result<bool, SpiderError> {
        let body = serde_json::json!({ "clip": url }).to_string();
        match self.route("POST", "/support", &body) {
            Ok(text) if !text.is_empty() => Ok(text.trim() == "true"),
            _ => Ok(false),
        }
    }
}

const METHOD_WRAPPERS: &str = r#"
const attached = globalThis.__pholix_attached;
if (attached == null) throw new TypeError("Spider module did not call host.attach");
for (const name of ["homeContent", "homeVideoContent", "categoryContent", "detailContent",
    "searchContent", "playerContent", "liveContent", "action", "init", "proxy",
    "manualVideoCheck", "isVideoFormat", "destroy"]) {
    globalThis[name] = (...args) => attached[name](...args);
}
"#;

fn open_engine(options: &JsSpiderOptions) -> Result<JsEngine, JsError> {
    match (&options.local_dir, options.site_key.as_str()) {
        (Some(dir), site_key) if !site_key.is_empty() => JsEngine::open(site_key, dir),
        _ => JsEngine::new(),
    }
}

fn args(value: serde_json::Value) -> String {
    value.to_string()
}

/// 把 `call_json` 的 JSON 文本还原成字符串；插件返回非字符串时原样保留 JSON。
fn text(result: String) -> String {
    match serde_json::from_str::<serde_json::Value>(&result) {
        Ok(serde_json::Value::String(text)) => text,
        _ => result,
    }
}

impl Spider for JsSpider {
    fn home_content(&mut self, filter: bool) -> Result<String, SpiderError> {
        self.call("homeContent", args(serde_json::json!([filter])))
    }

    fn home_video_content(&mut self) -> Result<String, SpiderError> {
        self.call("homeVideoContent", "[]".to_owned())
    }

    fn category_content(
        &mut self,
        tid: &str,
        page: &str,
        filter: bool,
        extend: &BTreeMap<String, String>,
    ) -> Result<String, SpiderError> {
        self.call(
            "categoryContent",
            args(serde_json::json!([tid, page, filter, extend])),
        )
    }

    fn detail_content(&mut self, ids: &[String]) -> Result<String, SpiderError> {
        self.call("detailContent", args(serde_json::json!([ids])))
    }

    fn search_content(
        &mut self,
        key: &str,
        quick: bool,
        page: &str,
    ) -> Result<String, SpiderError> {
        self.call("searchContent", args(serde_json::json!([key, quick, page])))
    }

    fn player_content(
        &mut self,
        flag: &str,
        id: &str,
        vip_flags: &[String],
    ) -> Result<String, SpiderError> {
        self.call(
            "playerContent",
            args(serde_json::json!([flag, id, vip_flags])),
        )
    }

    fn live_content(&mut self, url: &str) -> Result<String, SpiderError> {
        self.call("liveContent", args(serde_json::json!([url])))
            .map(text)
    }

    fn action(&mut self, action: &str) -> Result<String, SpiderError> {
        self.call("action", args(serde_json::json!([action])))
            .map(text)
    }

    fn proxy(&mut self, params: &BTreeMap<String, String>) -> Result<String, SpiderError> {
        self.call("proxy", args(serde_json::json!([params])))
    }

    fn manual_video_check(&mut self) -> Result<bool, SpiderError> {
        self.call("manualVideoCheck", "[]".to_owned())
            .map(|result| result == "true")
    }

    fn is_video_format(&mut self, url: &str) -> Result<bool, SpiderError> {
        self.call("isVideoFormat", args(serde_json::json!([url])))
            .map(|result| result == "true")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    const MODULE: &str = r#"
        import {Spider} from "catvod";
        class Demo extends Spider {
            homeContent() { return {class: [{type_id: "m", type_name: "模块"}]}; }
            async categoryContent(tid, pg) { return {list: [{vod_id: tid, vod_name: pg}]}; }
        }
        export default Demo;
    "#;

    /// drpy2 插件的实际形态：导出的是规则对象，方法是 `home`/`category`/`play` 等。
    const DRPY: &str = r#"
        const rule = {
            init(extend) { globalThis.__drpy_ext = extend; },
            // 真实 drpy2 的 home/play 返回 JSON 文本，而不是对象。
            home() { return JSON.stringify({class: [{type_id: "drpy", type_name: "规则"}]}); },
            homeVod() { return {list: [{vod_id: "1", vod_name: "首页片"}]}; },
            async category(tid, pg) { return {list: [{vod_id: tid + "-" + pg, vod_name: "分类片"}]}; },
            detail(id) { return {list: [{vod_id: id, vod_play_from: "线路",
                vod_play_url: "第1集$https://v.example/1.m3u8"}]}; },
            search(key, quick, pg) { return {list: [{vod_name: key + pg}]}; },
            play(flag, id) { return JSON.stringify({parse: 0, url: id, flag}); }
        };
        export default rule;
    "#;

    const SOURCE: &str = r#"
        function homeContent(filter) {
            return { class: [{ type_id: "1", type_name: filter ? "电影" : "全部" }] };
        }
        function homeVideoContent() { return { list: [] }; }
        async function categoryContent(tid, pg, filter, extend) {
            await Promise.resolve();
            return { list: [{ vod_id: tid + "-" + pg, vod_name: Object.keys(extend).join() }] };
        }
        function searchContent(key, quick, pg) { return { list: [{ vod_name: key + pg }] }; }
        function playerContent(flag, id, vipFlags) { return { parse: 0, url: id, flag }; }
        function liveContent(url) { return url; }
        function manualVideoCheck() { return true; }
        function isVideoFormat(url) { return url.endsWith(".m3u8"); }
        function init(extend) { globalThis.ext = extend; }
    "#;

    #[test]
    fn module_plugin_extends_the_catvod_spider() {
        let mut spider = JsSpider::spawn(
            MODULE,
            JsSpiderOptions {
                url: "test://demo.js".to_owned(),
                ..JsSpiderOptions::default()
            },
        )
        .unwrap();
        let home = spider.home_content(true).unwrap();
        assert!(home.contains("模块"));
        let category = spider
            .category_content("tid", "2", true, &BTreeMap::new())
            .unwrap();
        assert_eq!(category, r#"{"list":[{"vod_id":"tid","vod_name":"2"}]}"#);
    }

    #[test]
    fn danmaku_subscription_forwards_emitted_items() {
        let source = r#"
            function startDanmaku(id, token) {
                __pholix_host.emitDanmaku(token, { text: id });
            }
            function stopDanmaku(token) {}
        "#;
        let spider = JsSpider::spawn(source, JsSpiderOptions::default()).unwrap();
        let mut subscription = spider.danmaku("42").unwrap();
        let item = subscription
            .receiver()
            .recv_timeout(Duration::from_secs(1))
            .unwrap();
        assert_eq!(item["text"], "42");
        subscription.close();
    }

    #[test]
    fn drpy_object_plugin_maps_to_the_spider_trait() {
        let mut spider = JsSpider::spawn(
            DRPY,
            JsSpiderOptions {
                url: "test://drpy.js".to_owned(),
                init: Some("https://rule.example/config.json".to_owned()),
                ..JsSpiderOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            spider.home_content(false).unwrap(),
            r#"{"class":[{"type_id":"drpy","type_name":"规则"}]}"#
        );
        assert_eq!(
            spider.search_content("雪", false, "1").unwrap(),
            r#"{"list":[{"vod_name":"雪1"}]}"#
        );
        let detail = spider.detail_content(&["42".to_owned()]).unwrap();
        assert!(detail.contains("线路"), "{detail}");
        assert_eq!(
            spider
                .player_content("线路", "https://v.example/1.m3u8", &[])
                .unwrap(),
            r#"{"parse":0,"url":"https://v.example/1.m3u8","flag":"线路"}"#
        );
    }

    #[test]
    fn adapts_classic_global_functions_to_the_spider_trait() {
        let mut spider = JsSpider::spawn(
            SOURCE,
            JsSpiderOptions {
                init: Some("extend-value".to_owned()),
                ..JsSpiderOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            spider.home_content(true).unwrap(),
            r#"{"class":[{"type_id":"1","type_name":"电影"}]}"#
        );
        assert_eq!(spider.home_video_content().unwrap(), r#"{"list":[]}"#);
        let mut extend = BTreeMap::new();
        extend.insert("area".to_owned(), "hk".to_owned());
        assert_eq!(
            spider.category_content("1", "2", true, &extend).unwrap(),
            r#"{"list":[{"vod_id":"1-2","vod_name":"area"}]}"#
        );
        assert_eq!(
            spider.search_content("key", false, "3").unwrap(),
            r#"{"list":[{"vod_name":"key3"}]}"#
        );
        assert_eq!(
            spider.player_content("f", "id", &[]).unwrap(),
            r#"{"parse":0,"url":"id","flag":"f"}"#
        );
        assert_eq!(
            spider.live_content("http://x/live").unwrap(),
            "http://x/live"
        );
        assert!(spider.manual_video_check().unwrap());
        assert!(spider.is_video_format("a.m3u8").unwrap());
        assert!(!spider.is_video_format("a.mp4").unwrap());
    }

    #[test]
    fn reports_startup_errors() {
        let error = JsSpider::spawn("function broken( {", JsSpiderOptions::default()).unwrap_err();
        assert!(!error.to_string().is_empty());
        let error = JsSpider::spawn(
            "function init() { throw new Error('init failed'); }",
            JsSpiderOptions {
                init: Some(String::new()),
                ..JsSpiderOptions::default()
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("init failed"), "{error}");
    }

    #[test]
    fn exposes_missing_methods_as_js_errors() {
        let mut spider = JsSpider::spawn("var rule = {};", JsSpiderOptions::default()).unwrap();
        let error = spider.home_content(false).unwrap_err();
        assert!(!error.message.is_empty());
    }
}

#[cfg(test)]
mod timeout_tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use std::time::Instant;

    #[test]
    fn interrupts_a_runaway_plugin_call() {
        let options = JsSpiderOptions {
            timeout: Duration::from_millis(150),
            ..JsSpiderOptions::default()
        };
        let mut spider =
            JsSpider::spawn("function homeContent() { while (true) {} }", options).unwrap();
        let started = Instant::now();
        let error = spider.home_content(false).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5), "{error}");
        assert!(error.to_string().contains("超时"), "{error}");
        let error = spider.search_content("片名", false, "1").unwrap_err();
        assert!(error.to_string().contains("需重建实例"), "{error}");
    }

    #[test]
    fn cancels_a_running_call_and_poisons_the_instance() {
        let spider = JsSpider::spawn(
            "function homeContent() { while (true) {} }",
            JsSpiderOptions {
                timeout: Duration::from_secs(30),
                ..JsSpiderOptions::default()
            },
        )
        .unwrap();
        let token = spider.cancel_token();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            token.cancel();
        });
        let started = Instant::now();
        let error = spider.invoke("homeContent", "[false]", None).unwrap_err();
        canceller.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(5), "{error}");
        assert!(error.to_string().contains("已取消"), "{error}");
        let error = spider.invoke("homeContent", "[false]", None).unwrap_err();
        assert!(error.to_string().contains("需重建实例"), "{error}");
    }

    #[test]
    fn per_call_timeout_overrides_the_instance_timeout() {
        let spider = JsSpider::spawn(
            "function homeContent() { while (true) {} }",
            JsSpiderOptions {
                timeout: Duration::from_secs(30),
                ..JsSpiderOptions::default()
            },
        )
        .unwrap();
        let started = Instant::now();
        let error = spider
            .invoke("homeContent", "[false]", Some(Duration::from_millis(120)))
            .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5), "{error}");
        assert!(error.to_string().contains("超时"), "{error}");
    }

    const NODE_BUNDLE: &str = r#"
        const http = require("node:http");
        const readBody = (req, callback) => {
            let text = "";
            req.on("data", (chunk) => { text += chunk.toString(); });
            req.on("end", () => callback(JSON.parse(text || "{}")));
        };
        module.exports = {
            start() {
                const server = http.createServer((req, res) => {
                    res.setHeader("content-type", "application/json");
                    if (req.url.startsWith("/home")) {
                        readBody(req, (body) => res.end(JSON.stringify({
                            class: [{ type_id: "1", type_name: body.filter ? "电影" : "全部" }],
                        })));
                    } else if (req.url.startsWith("/category")) {
                        readBody(req, (body) => res.end(JSON.stringify({
                            list: [{ vod_id: body.id, vod_name: body.page + ":" + body.filter + ":" + Object.keys(body.filters).join(",") }],
                        })));
                    } else if (req.url.startsWith("/search")) {
                        readBody(req, (body) => res.end(JSON.stringify({
                            list: [{ vod_name: body.wd + ":" + body.quick + ":" + body.page }],
                        })));
                    } else if (req.url.startsWith("/detail")) {
                        readBody(req, (body) => res.end(JSON.stringify({ list: [{ vod_id: body.id }] })));
                    } else if (req.url.startsWith("/play")) {
                        readBody(req, (body) => res.end(JSON.stringify({ url: "https://media.example/" + body.id, flag: body.flag })));
                    } else if (req.url === "/config") {
                        res.end(JSON.stringify({ video: { sites: [{ key: "demo", name: "演示" }] } }));
                    } else {
                        res.statusCode = 404;
                        res.end("missing");
                    }
                });
                server.listen(8080);
            },
        };
    "#;

    #[test]
    fn node_bundle_serves_spider_routes_in_process() {
        let mut spider = NodeSpider::spawn(NODE_BUNDLE, JsSpiderOptions::default()).unwrap();
        let home = spider.home_content(true).unwrap();
        assert!(home.contains("\"type_name\":\"电影\""), "{home}");
        let category = spider
            .category_content(
                "1",
                "2",
                true,
                &BTreeMap::from([("token".to_owned(), "abc".to_owned())]),
            )
            .unwrap();
        assert_eq!(
            category,
            r#"{"list":[{"vod_id":"1","vod_name":"2:true:token"}]}"#
        );
        assert_eq!(
            spider.search_content("kw", false, "1").unwrap(),
            r#"{"list":[{"vod_name":"kw:false:1"}]}"#
        );
        assert_eq!(
            spider
                .detail_content(&["abc".to_owned(), "def".to_owned()])
                .unwrap(),
            r#"{"list":[{"vod_id":"abc"},{"vod_id":"def"}]}"#
        );
        assert_eq!(
            spider
                .player_content("f", "i", &["vip".to_owned()])
                .unwrap(),
            r#"{"url":"https://media.example/i","flag":"f"}"#
        );
        assert_eq!(
            spider.config().unwrap(),
            r#"{"video":{"sites":[{"key":"demo","name":"演示"}]}}"#
        );
    }

    #[test]
    fn node_bundle_starts_with_config_and_routed_endpoints() {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while std::time::Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        let _ = socket.set_nonblocking(false);
                        let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                        let mut buffer = [0_u8; 2048];
                        let read = socket.read(&mut buffer).unwrap_or(0);
                        let request = String::from_utf8_lossy(&buffer[..read]);
                        if request.contains("/index.config.js") {
                            let body = r#"module.exports = { demo: { title: "配置站点" } };"#;
                            let response = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            let _ = socket.write_all(response.as_bytes());
                            return;
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => return,
                }
            }
        });
        let bundle = r#"
            const http = require("node:http");
            const readBody = (req, callback) => {
                let text = "";
                req.on("data", (chunk) => { text += chunk.toString(); });
                req.on("end", () => callback(JSON.parse(text || "{}")));
            };
            let config = {};
            let ext = "";
            module.exports = {
                async start(value) {
                    config = value;
                    http.createServer((req, res) => {
                        res.setHeader("content-type", "application/json");
                        if (req.url === "/spider/demo/3/init") {
                            readBody(req, (body) => { ext = body.extend; res.end("{}"); });
                        } else if (req.url === "/spider/demo/3/home") {
                            res.end(JSON.stringify({ class: [{ type_id: "1", type_name: config.demo.title + ":" + ext }] }));
                        } else if (req.url === "/spider/demo/3/homeVod") {
                            res.end(JSON.stringify({ list: [{ vod_id: "v" }] }));
                        } else if (req.url === "/spider/demo/3/support") {
                            readBody(req, (body) => res.end(body.clip === "" || body.clip === "https://v.example/a.m3u8" ? "true" : ""));
                        } else if (req.url === "/spider/demo/3/action") {
                            readBody(req, (body) => res.end(JSON.stringify({ action: body.action })));
                        } else {
                            res.statusCode = 404;
                            res.end("missing");
                        }
                    }).listen(0);
                },
            };
        "#;
        let mut spider = NodeSpider::spawn(
            bundle,
            JsSpiderOptions {
                init: Some("ext-1".to_owned()),
                url: format!("http://{address}/node/index.js"),
                node_route: "/spider/demo/3".to_owned(),
                ..JsSpiderOptions::default()
            },
        )
        .unwrap();
        server.join().unwrap();
        let home = spider.home_content(true).unwrap();
        assert_eq!(
            home,
            r#"{"class":[{"type_id":"1","type_name":"配置站点:ext-1"}]}"#
        );
        assert_eq!(
            spider.home_video_content().unwrap(),
            r#"{"list":[{"vod_id":"v"}]}"#
        );
        assert!(spider.manual_video_check().unwrap());
        assert!(spider.is_video_format("https://v.example/a.m3u8").unwrap());
        assert!(!spider.is_video_format("https://v.example/a.jpg").unwrap());
        assert_eq!(spider.action("open").unwrap(), r#"{"action":"open"}"#);
    }

    #[test]
    fn node_bundle_without_server_reports_dispatch_failure() {
        let mut spider = NodeSpider::spawn(
            "module.exports = { start() {} };",
            JsSpiderOptions::default(),
        )
        .unwrap();
        let error = spider.home_content(true).unwrap_err();
        assert!(error.to_string().contains("not listening"), "{error}");
    }

    #[test]
    fn node_bundle_without_start_is_rejected() {
        let error = NodeSpider::spawn("const x = 1;", JsSpiderOptions::default()).unwrap_err();
        assert!(error.to_string().contains("start"), "{error}");
    }

    #[test]
    fn node_bundle_requires_relative_modules_over_http() {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            if let Ok((mut socket, _)) = listener.accept() {
                let mut buffer = [0_u8; 2048];
                let _ = socket.read(&mut buffer);
                let body = r#"module.exports = { greet: (name) => "hi " + name };"#;
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes());
            }
        });
        let bundle = r#"
            const helper = require("./helper.js");
            const http = require("node:http");
            module.exports = {
                start() {
                    http.createServer((req, res) => {
                        res.end(JSON.stringify({ list: [{ vod_name: helper.greet("node") }] }));
                    }).listen(0);
                },
            };
        "#;
        let mut spider = NodeSpider::spawn(
            bundle,
            JsSpiderOptions {
                url: format!("http://{address}/bundle/index.js"),
                ..JsSpiderOptions::default()
            },
        )
        .unwrap();
        let home = spider.home_content(true).unwrap();
        server.join().unwrap();
        assert_eq!(home, r#"{"list":[{"vod_name":"hi node"}]}"#);
    }

    #[test]
    fn node_bundle_gets_web_globals_and_extra_modules() {
        let bundle = r#"
            const { PassThrough } = require("node:stream");
            const assert = require("node:assert");
            const util = require("node:util");
            const url = new URL("/a?x=1", "https://example.com/base/");
            const stream = new PassThrough();
            let seen = "";
            stream.on("data", (chunk) => { seen += chunk.toString(); });
            stream.end("ok");
            assert.strictEqual(seen, "ok");
            assert.strictEqual(url.pathname, "/a");
            assert.strictEqual(url.searchParams.get("x"), "1");
            const text = new TextDecoder().decode(new TextEncoder().encode("中文"));
            assert.strictEqual(text, "中文");
            assert.strictEqual(util.format("%s=%d", "n", 3), "n=3");
            module.exports = {
                start() {
                    require("node:http").createServer((req, res) => {
                        res.end(JSON.stringify({ list: [{ vod_name: "globals-ok" }] }));
                    }).listen(0);
                },
            };
        "#;
        let mut spider = NodeSpider::spawn(bundle, JsSpiderOptions::default()).unwrap();
        assert_eq!(
            spider.home_content(true).unwrap(),
            r#"{"list":[{"vod_name":"globals-ok"}]}"#
        );
    }

    /// 回显本地 HTTP 服务：把方法、目标、`X-Token` 与正文编成 JSON 返回；路径含 `missing` 时返回 404。
    fn serve_echo_json(count: usize) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{Read as _, Write as _};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut handled = 0;
            while handled < count && std::time::Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        let _ = socket.set_nonblocking(false);
                        let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                        let mut raw = Vec::new();
                        let mut buffer = [0_u8; 1024];
                        loop {
                            let read = socket.read(&mut buffer).unwrap_or(0);
                            if read == 0 {
                                break;
                            }
                            raw.extend_from_slice(&buffer[..read]);
                            if raw.windows(4).any(|window| window == b"\r\n\r\n") {
                                break;
                            }
                        }
                        let text = String::from_utf8_lossy(&raw).into_owned();
                        let (head, rest) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
                        let mut lines = head.split("\r\n");
                        let mut request = lines.next().unwrap_or_default().split(' ');
                        let method = request.next().unwrap_or_default().to_owned();
                        let target = request.next().unwrap_or_default().to_owned();
                        let mut token = String::new();
                        let mut length = 0_usize;
                        for line in lines {
                            if let Some((name, value)) = line.split_once(':') {
                                if name.eq_ignore_ascii_case("x-token") {
                                    token = value.trim().to_owned();
                                }
                                if name.eq_ignore_ascii_case("content-length") {
                                    length = value.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                        let mut body = rest.to_owned();
                        while body.len() < length {
                            let read = socket.read(&mut buffer).unwrap_or(0);
                            if read == 0 {
                                break;
                            }
                            body.push_str(&String::from_utf8_lossy(&buffer[..read]));
                        }
                        let payload = serde_json::json!({
                            "method": method,
                            "target": target,
                            "token": token,
                            "body": body,
                        })
                        .to_string();
                        let status = if target.contains("missing") { 404 } else { 200 };
                        let response = format!(
                            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                            payload.len()
                        );
                        let _ = socket.write_all(response.as_bytes());
                        let _ = socket.flush();
                        handled += 1;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(_) => return,
                }
            }
        });
        (format!("http://{address}"), server)
    }

    #[test]
    fn node_bundle_uses_axios_shim_over_host_http() {
        let (base, server) = serve_echo_json(4);
        let bundle = format!(
            r#"
            const axios = require("axios");
            const http = require("node:http");
            const client = axios.create({{ baseURL: {base:?}, headers: {{ common: {{ "X-Token": "abc" }} }} }});
            client.interceptors.request.use((config) => {{ config.headers["X-Extra"] = "1"; return config; }});
            client.interceptors.response.use((response) => {{ response.data.seen = true; return response; }});
            module.exports = {{
                start() {{
                    http.createServer(async (req, res) => {{
                        const results = {{}};
                        results.get = await client.get("/api", {{ params: {{ q: "kw" }} }});
                        results.post = await client.post("/api", {{ key: "v" }});
                        let failure = null;
                        try {{
                            await client.get("/missing");
                        }} catch (error) {{
                            failure = {{
                                isAxiosError: axios.isAxiosError(error),
                                status: error.response && error.response.status,
                                code: error.code,
                            }};
                        }}
                        results.failure = failure;
                        const text = await axios.get({base:?} + "/api?q=1", {{ responseType: "text" }});
                        results.text = typeof text;
                        results.same = axios.default === axios;
                        res.setHeader("content-type", "application/json");
                        res.end(JSON.stringify(results));
                    }}).listen(0);
                }},
            }};
        "#
        );
        let mut spider = NodeSpider::spawn(&bundle, JsSpiderOptions::default()).unwrap();
        let home = spider.home_content(true).unwrap();
        server.join().unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&home).unwrap();
        assert_eq!(parsed["get"]["method"], "GET");
        assert_eq!(parsed["get"]["target"], "/api?q=kw");
        assert_eq!(parsed["get"]["token"], "abc");
        assert_eq!(parsed["get"]["seen"], true);
        assert_eq!(parsed["post"]["method"], "POST");
        assert_eq!(parsed["post"]["body"], r#"{"key":"v"}"#);
        assert_eq!(parsed["failure"]["isAxiosError"], true);
        assert_eq!(parsed["failure"]["status"], 404);
        assert_eq!(parsed["failure"]["code"], "ERR_BAD_REQUEST");
        assert_eq!(parsed["text"], "string");
        assert_eq!(parsed["same"], true);
    }

    /// 真实社区 `node:` bundle 冒烟测试：第三方 bundle 不入库，用 `PHOLIX_TEST_NODE_BUNDLE`
    /// （及可选 `PHOLIX_TEST_NODE_CONFIG`、`PHOLIX_TEST_NODE_ROUTE`）指向本地文件后手动运行，
    /// 验证能求值、`start(config)`、注册 `node:http` handler 并派发 `/home`。
    #[test]
    #[ignore = "需要 PHOLIX_TEST_NODE_BUNDLE 指向真实社区 node bundle"]
    fn real_community_node_bundle_loads_and_serves_home() {
        use std::io::{Read as _, Write as _};

        let path = std::env::var("PHOLIX_TEST_NODE_BUNDLE")
            .expect("设置 PHOLIX_TEST_NODE_BUNDLE 为本地 bundle 路径");
        let source = std::fs::read_to_string(&path).expect("读取 bundle");
        let route = std::env::var("PHOLIX_TEST_NODE_ROUTE").unwrap_or_default();
        let config_path = std::env::var("PHOLIX_TEST_NODE_CONFIG").ok();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let config = config_path
                .and_then(|path| std::fs::read_to_string(path).ok())
                .unwrap_or_else(|| "module.exports = {};".to_owned());
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while std::time::Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                        let mut buffer = [0_u8; 2048];
                        let read = socket.read(&mut buffer).unwrap_or(0);
                        let request = String::from_utf8_lossy(&buffer[..read]);
                        if request.contains("/index.config.js") {
                            let response = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{config}",
                                config.len()
                            );
                            let _ = socket.write_all(response.as_bytes());
                            return;
                        }
                    }
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
                }
            }
        });
        let mut spider = NodeSpider::spawn(
            &source,
            JsSpiderOptions {
                url: format!("http://{address}/node/index.js"),
                node_route: route,
                ..JsSpiderOptions::default()
            },
        )
        .expect("bundle 求值失败");
        let home = spider.home_content(true).expect("派发 /home 失败");
        server.join().unwrap();
        assert!(home.contains("class"), "{home}");
        match spider.config() {
            Ok(config) => {
                println!("config => {}", config.chars().take(300).collect::<String>());
                let mapped = pholix_core::config::transform_node_config(&config)
                    .expect("/config 应能映射为点播配置");
                println!(
                    "config sites => {}",
                    mapped
                        .sites
                        .iter()
                        .map(|site| site.api.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
            Err(error) => println!("config !! {error}"),
        }
    }

    #[test]
    fn deep_recursion_fails_as_a_catchable_error() {
        let mut spider = JsSpider::spawn(
            "function homeContent() { return homeContent(); }",
            JsSpiderOptions::default(),
        )
        .unwrap();
        let error = spider.home_content(true).unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("stack") || message.contains("recursion"),
            "{message}"
        );
    }

    #[test]
    fn reports_startup_timeouts() {
        let options = JsSpiderOptions {
            timeout: Duration::from_millis(100),
            ..JsSpiderOptions::default()
        };
        let error = JsSpider::spawn("while (true) {}", options).unwrap_err();
        assert!(
            error.to_string().contains("interrupted") || error.to_string().contains("超时"),
            "{error}"
        );
    }
}
