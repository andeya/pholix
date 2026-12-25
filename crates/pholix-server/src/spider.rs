//! TV `SpiderTest.java`：`/spider-api` 插件调试接口（JS 插件）。
//!
//! 会话最多 8 个、空闲 15 分钟过期；请求头 `X-Spider-Session` 指定会话。
//! 加载与调用在工作线程执行，结果由 `GET /spider-api` 快照轮询；插件源码读取与
//! JS 执行由宿主通过 [`SpiderHost`] 注入。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use crate::spider_source::{SourceError, SpiderSource};
use crate::{Request, Response};

const API: &str = "/spider-api";
const LIFETIME_MS: u64 = 15 * 60 * 1000;
const MAX_SESSIONS: usize = 8;
const MAX_BODY: usize = 6 * 1024 * 1024;
const DEFAULT_TIMEOUT_SECS: u64 = 30;
const MAX_TIMEOUT_SECS: u64 = 300;

/// 取消正在执行的插件调用。
#[derive(Clone)]
pub struct SpiderCancel {
    cancel: Arc<dyn Fn() + Send + Sync>,
}

impl SpiderCancel {
    /// 用宿主提供的取消动作构造句柄。
    pub fn new(cancel: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            cancel: Arc::new(cancel),
        }
    }

    /// 请求取消；重复调用无副作用。
    pub fn cancel(&self) {
        (self.cancel)();
    }
}

impl std::fmt::Debug for SpiderCancel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SpiderCancel")
    }
}

/// 已加载的调试实例与取消句柄。
pub struct LoadedSpider {
    /// 插件实例；调用在工作线程里串行执行。
    pub instance: Box<dyn SpiderInstance>,
    /// 取消正在执行的调用。
    pub cancel: SpiderCancel,
}

impl LoadedSpider {
    /// 组合实例与取消句柄。
    #[must_use]
    pub fn new(instance: Box<dyn SpiderInstance>, cancel: SpiderCancel) -> Self {
        Self { instance, cancel }
    }
}

/// 调试实例：调用插件导出的任意方法。
pub trait SpiderInstance: Send {
    /// 调用 `method`；`args` 是 JSON 数组，`timeout` 为本次调用上限。
    ///
    /// # Errors
    /// 插件抛错、超时、已取消或方法不存在。
    fn invoke(&mut self, method: &str, args: &str, timeout: Duration) -> Result<String, String>;
}

/// 宿主提供的插件加载与播放能力。
pub trait SpiderHost: Send + Sync {
    /// 调试源码根目录（创建会话返回的 `root`）；没有时为空串。
    fn root(&self) -> String {
        String::new()
    }

    /// 源码版本历史的存放目录（TV `Path.cache()/spider-source-history`）；
    /// 空串时用根目录下的 `.spider-source-history`。
    fn history_root(&self) -> String {
        String::new()
    }

    /// 读取并加载插件源码。
    ///
    /// # Errors
    /// 源码下载/读取失败、语法错误或初始化失败。
    fn load(&self, api: &str, ext: &str, timeout: Duration) -> Result<LoadedSpider, String>;

    /// 把 `playerContent` 结果的播放地址推给播放器；通道断开返回 `false`。
    fn play(&self, url: &str) -> bool;
}

/// `/spider-api` 服务：会话表与路由。
pub struct SpiderTestService {
    host: Arc<dyn SpiderHost>,
    sessions: Mutex<BTreeMap<String, Arc<Session>>>,
}

impl SpiderTestService {
    /// 用宿主实现构造服务。
    #[must_use]
    pub fn new(host: Arc<dyn SpiderHost>) -> Self {
        Self {
            host,
            sessions: Mutex::new(BTreeMap::new()),
        }
    }

    /// 处理 `/spider-api` 与 `/spider-api/...`；其它路径返回 `None`。
    #[must_use]
    pub fn handle(&self, request: &Request) -> Option<Response> {
        if request.path != API && !request.path.starts_with("/spider-api/") {
            return None;
        }
        Some(match self.route(request) {
            Ok(response) => response,
            Err(failure) => failure.response(),
        })
    }

    fn route(&self, request: &Request) -> Result<Response, Failure> {
        require_origin(request)?;
        let method = request.method.as_str();
        if !matches!(method, "GET" | "POST" | "DELETE") {
            return Ok(json_response(
                405,
                &json!({"error": "GET, POST or DELETE required"}),
            ));
        }
        if method == "POST" && request.path != format!("{API}/upload") {
            let json_type = request.headers.get("content-type").is_some_and(|value| {
                value
                    .split(';')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .eq_ignore_ascii_case("application/json")
            });
            if !json_type {
                return Ok(json_response(
                    415,
                    &json!({"error": "application/json required"}),
                ));
            }
        }
        if request.path == API && method == "POST" {
            let session = self.create()?;
            return Ok(json_response(
                200,
                &json!({"session": session.key, "root": self.host.root()}),
            ));
        }
        let key = request
            .headers
            .get("x-spider-session")
            .map_or("", String::as_str);
        let session = self.require(key)?;
        if request.path == API && method == "GET" {
            return Ok(json_response(200, &session.snapshot()));
        }
        if request.path == API && method == "DELETE" {
            if let Ok(mut sessions) = self.sessions.lock() {
                sessions.remove(key);
            }
            session.close();
            return Ok(json_response(200, &json!({})));
        }
        if method == "GET" && request.path == format!("{API}/files") {
            return self.files(request);
        }
        if method == "GET" && request.path == format!("{API}/versions") {
            let state = session
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            require_idle(&state)?;
            let source = state
                .source
                .as_ref()
                .ok_or_else(|| Failure::Conflict("Open a source file first".to_owned()))?;
            let versions = source.versions().map_err(source_failure)?;
            return Ok(json_response(200, &json!({"versions": versions})));
        }
        if method != "POST" {
            return Ok(json_response(405, &json!({"error": "POST required"})));
        }
        self.execute(&session, request)
    }

    /// 列出源码目录（TV `SpiderTest.list`）：只返回目录与 `.js` 文件，目录在前、名称忽略大小写排序。
    fn files(&self, request: &Request) -> Result<Response, Failure> {
        let open_error =
            || Failure::Internal("Cannot open folder. Check file permission.".to_owned());
        let root = std::fs::canonicalize(self.host.root()).map_err(|_| open_error())?;
        let requested = request
            .query
            .get("path")
            .map_or_else(|| root.clone(), std::path::PathBuf::from);
        let dir = std::fs::canonicalize(requested).map_err(|_| open_error())?;
        if !dir.starts_with(&root) {
            return Err(Failure::Forbidden(
                "Choose a file in shared storage".to_owned(),
            ));
        }
        if !dir.is_dir() {
            return Err(open_error());
        }
        let read = std::fs::read_dir(&dir).map_err(|_| open_error())?;
        let mut entries = Vec::new();
        for entry in read.flatten() {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            let directory = metadata.is_dir();
            if directory || name.ends_with(".js") {
                entries.push((name, entry.path(), directory));
            }
        }
        entries.sort_by(|left, right| {
            right
                .2
                .cmp(&left.2)
                .then_with(|| left.0.to_lowercase().cmp(&right.0.to_lowercase()))
                .then_with(|| left.0.cmp(&right.0))
        });
        let entries: Vec<Value> = entries
            .into_iter()
            .map(|(name, path, directory)| {
                json!({
                    "name": name,
                    "path": path.to_string_lossy(),
                    "directory": directory,
                })
            })
            .collect();
        let parent = if dir == root {
            Value::Null
        } else {
            dir.parent().map_or(Value::Null, |parent| {
                Value::String(parent.to_string_lossy().into_owned())
            })
        };
        Ok(json_response(
            200,
            &json!({
                "path": dir.to_string_lossy(),
                "parent": parent,
                "entries": entries,
            }),
        ))
    }

    fn create(&self) -> Result<Arc<Session>, Failure> {
        let now = now_millis();
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        sessions.retain(|_, session| !session.expired(now));
        if sessions.len() >= MAX_SESSIONS {
            return Err(Failure::Conflict("Too many crawler sessions".to_owned()));
        }
        let key = random_hex(32);
        let session = Arc::new(Session::new(key.clone()));
        sessions.insert(key, Arc::clone(&session));
        Ok(session)
    }

    fn require(&self, key: &str) -> Result<Arc<Session>, Failure> {
        if key.is_empty() {
            return Err(Failure::Forbidden(
                "Crawler session expired. Reconnect.".to_owned(),
            ));
        }
        let now = now_millis();
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        sessions.retain(|_, session| !session.expired(now));
        let session = sessions
            .get(key)
            .cloned()
            .ok_or_else(|| Failure::Forbidden("Crawler session expired. Reconnect.".to_owned()))?;
        session.touch(now);
        Ok(session)
    }

    fn execute(&self, session: &Arc<Session>, request: &Request) -> Result<Response, Failure> {
        let action = request.path.strip_prefix(API).unwrap_or_default();
        if action == "/upload" {
            return self.upload_source(session, request);
        }
        let body = parse_body(request)?;
        match action {
            "/load" => self.load(session, &body),
            "/run" => self.run(session, &body),
            "/cancel" => {
                session.cancel();
                Ok(json_response(200, &session.snapshot()))
            }
            "/play" => self.play(session, &body),
            "/format" => Err(Failure::unsupported(
                "Python formatting is not available",
                "python_format_unavailable",
            )),
            "/spiders" => self.list_spiders(&body),
            "/file" => self.select_source(session, &body),
            "/save" => self.save_source(session, &body),
            "/checkpoint" => self.checkpoint_source(session),
            "/version" => self.version_source(session, &body),
            "/restore" => self.restore_source(session, &body),
            _ => Err(Failure::BadRequest("Unknown crawler request".to_owned())),
        }
    }

    fn load(&self, session: &Arc<Session>, body: &Map<String, Value>) -> Result<Response, Failure> {
        let api = body
            .get("api")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| Failure::BadRequest("Crawler API is required".to_owned()))?
            .to_owned();
        if api.ends_with(".java") {
            return Err(Failure::BadRequest(
                "Load a JAR to test Java crawlers".to_owned(),
            ));
        }
        if api.starts_with("csp_") {
            return Err(Failure::unsupported(
                pholix_jar::UNSUPPORTED_REASON,
                "jar_runtime_unavailable",
            ));
        }
        if !crawler_path(&api).ends_with(".js") && !crawler_path(&api).ends_with(".py") {
            return Err(Failure::BadRequest(
                "Use a .js or .py crawler API".to_owned(),
            ));
        }
        let ext = body
            .get("ext")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let timeout = timeout(body)?;
        let host = Arc::clone(&self.host);
        session.start_load(api, ext, timeout, move |api, ext, timeout| {
            host.load(api, ext, timeout)
        })?;
        Ok(json_response(200, &session.snapshot()))
    }

    fn run(&self, session: &Arc<Session>, body: &Map<String, Value>) -> Result<Response, Failure> {
        let method = body
            .get("method")
            .and_then(Value::as_str)
            .ok_or_else(|| Failure::BadRequest("Invalid request body".to_owned()))?;
        let args = body
            .get("args")
            .and_then(Value::as_array)
            .ok_or_else(|| Failure::BadRequest("Invalid request body".to_owned()))?;
        validate_call(method, args)?;
        let timeout = timeout(body)?;
        let args_json = Value::Array(args.clone()).to_string();
        session.start_run(method.to_owned(), args_json, timeout)?;
        Ok(json_response(200, &session.snapshot()))
    }

    fn play(&self, session: &Arc<Session>, body: &Map<String, Value>) -> Result<Response, Failure> {
        let result = body
            .get("result")
            .and_then(Value::as_str)
            .ok_or_else(|| Failure::BadRequest("Invalid request body".to_owned()))?;
        let state = session
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.state == "loading" || state.state == "running" {
            return Err(Failure::Conflict(
                "Cancel the current request first".to_owned(),
            ));
        }
        if state.state != "done" || state.method != "playerContent" || state.result != result {
            return Err(Failure::Conflict(
                "Run playerContent successfully before sending its result".to_owned(),
            ));
        }
        drop(state);
        let parsed: Value = serde_json::from_str(result)
            .map_err(|_| Failure::BadRequest("Invalid request body".to_owned()))?;
        let url = parsed
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if url.is_empty() {
            return Err(Failure::BadRequest("Playback URL is empty".to_owned()));
        }
        if self.host.play(url) {
            Ok(json_response(200, &json!({})))
        } else {
            Err(Failure::Unavailable("Playback unavailable".to_owned()))
        }
    }

    /// 枚举 JAR 里实现 CatVod `Spider` 的类（TV `JarLoader` 的类扫描，不需要 JVM）。
    fn list_spiders(&self, body: &Map<String, Value>) -> Result<Response, Failure> {
        const MAX_JAR_BYTES: u64 = 64 * 1024 * 1024;
        let path = body
            .get("jar")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| Failure::BadRequest("Java crawler JAR is required".to_owned()))?;
        let file = resolve_jar(&self.host.root(), path)?;
        let meta = std::fs::metadata(&file).map_err(|_| invalid_jar())?;
        if !meta.is_file() || meta.len() > MAX_JAR_BYTES {
            return Err(invalid_jar());
        }
        let bytes = std::fs::read(&file).map_err(|_| invalid_jar())?;
        let classes = pholix_jar::spider_classes(&bytes).map_err(|_| invalid_jar())?;
        Ok(json_response(200, &json!({ "spiders": classes })))
    }

    /// 选择源码文件（TV `Client.select`）：规范化后须在根目录内且是 `.js` 文件。
    fn select_source(
        &self,
        session: &Arc<Session>,
        body: &Map<String, Value>,
    ) -> Result<Response, Failure> {
        let path = body_string(body, "path")?;
        let root = self.host.root();
        let history = self.source_history(&root);
        let mut state = session
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        require_idle(&state)?;
        let file = resolve_source(&root, path)?;
        let supported = file.is_file() && file.to_string_lossy().ends_with(".js");
        if !supported {
            return Err(Failure::BadRequest("Choose a .js file".to_owned()));
        }
        let source = SpiderSource::open(&file, &history).map_err(source_failure)?;
        release(&mut state);
        let snapshot = source.snapshot();
        state.source = Some(source);
        state.state = "idle".to_owned();
        Ok(json_response(200, &snapshot))
    }

    /// 上传源码（TV `Client.upload`）：解析 multipart 的 `source` 文件，存到
    /// `<root>/spider-test/<会话>/<文件名>` 后按选择源码处理。
    fn upload_source(
        &self,
        session: &Arc<Session>,
        request: &Request,
    ) -> Result<Response, Failure> {
        {
            let state = session
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            require_idle(&state)?;
        }
        let content_type = request
            .headers
            .get("content-type")
            .map_or("", String::as_str);
        let (name, data) = parse_multipart_source(content_type, &request.body)
            .ok_or_else(|| Failure::BadRequest("Choose a .js file".to_owned()))?;
        let valid_name = !name.is_empty()
            && !name.contains('/')
            && !name.contains('\\')
            && name != "."
            && name != ".."
            && name.ends_with(".js");
        if !valid_name {
            return Err(Failure::BadRequest("Choose a .js file".to_owned()));
        }
        if data.len() > crate::spider_source::MAX_BYTES {
            return Err(Failure::Internal("Source is too large".to_owned()));
        }
        let root = self.host.root();
        let history = self.source_history(&root);
        let canonical_root = std::fs::canonicalize(&root).map_err(|_| {
            Failure::Internal("Cannot store source. Check file permission.".to_owned())
        })?;
        let directory = canonical_root.join("spider-test").join(&session.key);
        std::fs::create_dir_all(&directory).map_err(|_| {
            Failure::Internal("Cannot store source. Check file permission.".to_owned())
        })?;
        let target = directory.join(&name);
        write_source_file(&target, &data)?;
        let mut state = session
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        require_idle(&state)?;
        let source = SpiderSource::open(&target, &history).map_err(source_failure)?;
        release(&mut state);
        let snapshot = source.snapshot();
        state.source = Some(source);
        state.state = "idle".to_owned();
        Ok(json_response(200, &snapshot))
    }

    /// 保存源码（TV `Client.save`）：版本不符或文件已变返回 409。
    fn save_source(
        &self,
        session: &Arc<Session>,
        body: &Map<String, Value>,
    ) -> Result<Response, Failure> {
        let version = body_string(body, "version")?;
        let text = body_string(body, "text")?;
        let mut state = session
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        require_idle(&state)?;
        let source = state
            .source
            .as_mut()
            .ok_or_else(|| Failure::Conflict("Open a source file first".to_owned()))?;
        let saved = source.save(version, text).map_err(source_failure)?;
        release(&mut state);
        state.state = "idle".to_owned();
        Ok(json_response(200, &saved))
    }

    /// 为当前版本留快照（TV `Client.checkpoint`）。
    fn checkpoint_source(&self, session: &Arc<Session>) -> Result<Response, Failure> {
        let mut state = session
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        require_idle(&state)?;
        let source = state
            .source
            .as_mut()
            .ok_or_else(|| Failure::Conflict("Open a source file first".to_owned()))?;
        let versions = source.checkpoint().map_err(source_failure)?;
        Ok(json_response(200, &json!({"versions": versions})))
    }

    /// 读取某个版本的源码（TV `Client.version`）。
    fn version_source(
        &self,
        session: &Arc<Session>,
        body: &Map<String, Value>,
    ) -> Result<Response, Failure> {
        let id = body_string(body, "id")?;
        let state = session
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        require_idle(&state)?;
        let source = state
            .source
            .as_ref()
            .ok_or_else(|| Failure::Conflict("Open a source file first".to_owned()))?;
        let version = source.version(id).map_err(source_failure)?;
        Ok(json_response(200, &version))
    }

    /// 恢复某个版本（TV `Client.restore`）。
    fn restore_source(
        &self,
        session: &Arc<Session>,
        body: &Map<String, Value>,
    ) -> Result<Response, Failure> {
        let path = body_string(body, "path")?;
        let version = body_string(body, "version")?;
        let id = body_string(body, "id")?;
        let mut state = session
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        require_idle(&state)?;
        let source = state
            .source
            .as_mut()
            .ok_or_else(|| Failure::Conflict("Open a source file first".to_owned()))?;
        let restored = source.restore(path, version, id).map_err(source_failure)?;
        release(&mut state);
        state.state = "idle".to_owned();
        Ok(json_response(200, &restored))
    }

    fn source_history(&self, root: &str) -> PathBuf {
        let history = self.host.history_root();
        if history.is_empty() {
            Path::new(root).join(".spider-source-history")
        } else {
            PathBuf::from(history)
        }
    }
}

/// 解析 `multipart/form-data` 里的 `source` 文件部分，返回文件名与内容。
fn parse_multipart_source(content_type: &str, body: &[u8]) -> Option<(String, Vec<u8>)> {
    let mut parts = content_type.split(';');
    let kind = parts.next()?.trim();
    if !kind.eq_ignore_ascii_case("multipart/form-data") {
        return None;
    }
    let boundary = parts.find_map(|part| {
        let part = part.trim();
        part.strip_prefix("boundary=")
            .map(|value| value.trim_matches('"').to_owned())
    })?;
    if boundary.is_empty() {
        return None;
    }
    let delimiter = format!("--{boundary}");
    let delimiter = delimiter.as_bytes();
    let mut position = find_bytes(body, delimiter, 0)?;
    loop {
        let after = position + delimiter.len();
        if body.get(after..after + 2) == Some(b"--") {
            return None;
        }
        let start = after.checked_add(2)?;
        let next = find_bytes(body, delimiter, start)?;
        let mut segment = &body[start..next];
        if let Some(stripped) = segment.strip_suffix(b"\r\n") {
            segment = stripped;
        }
        let header_end = find_bytes(segment, b"\r\n\r\n", 0)?;
        let headers = std::str::from_utf8(&segment[..header_end]).ok()?;
        let content = &segment[header_end + 4..];
        let mut name = None;
        let mut filename = None;
        for line in headers.split("\r\n") {
            let Some((header, value)) = line.split_once(':') else {
                continue;
            };
            if !header.trim().eq_ignore_ascii_case("content-disposition") {
                continue;
            }
            name = disposition_param(value, "name");
            filename = disposition_param(value, "filename");
        }
        if name.as_deref() == Some("source") {
            if let Some(filename) = filename {
                return Some((filename, content.to_vec()));
            }
        }
        position = next;
    }
}

fn disposition_param(value: &str, key: &str) -> Option<String> {
    for part in value.split(';') {
        let part = part.trim();
        let Some(rest) = part.strip_prefix(key) else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim();
        let quoted = rest.strip_prefix('"')?.strip_suffix('"')?;
        return Some(quoted.to_owned());
    }
    None
}

fn find_bytes(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from > haystack.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| from + offset)
}

fn write_source_file(target: &Path, data: &[u8]) -> Result<(), Failure> {
    let error = || Failure::Internal("Cannot store source. Check file permission.".to_owned());
    let temp = target.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&temp, data).map_err(|_| error())?;
    if std::fs::rename(&temp, target).is_err() {
        let _ = std::fs::remove_file(&temp);
        return Err(error());
    }
    Ok(())
}

/// 请求体里的必填字符串字段（TV `body.getString`）。
fn body_string<'a>(body: &'a Map<String, Value>, name: &str) -> Result<&'a str, Failure> {
    body.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| Failure::BadRequest("Invalid request body".to_owned()))
}

fn invalid_jar() -> Failure {
    Failure::BadRequest("Invalid JAR".to_owned())
}

/// 规范化 JAR 路径并确认它在根目录内。
fn resolve_jar(root: &str, path: &str) -> Result<PathBuf, Failure> {
    let root = std::fs::canonicalize(root)
        .map_err(|_| Failure::Forbidden("Choose a file in shared storage".to_owned()))?;
    let file = std::fs::canonicalize(path).map_err(|_| invalid_jar())?;
    if !file.starts_with(&root) {
        return Err(Failure::Forbidden(
            "Choose a file in shared storage".to_owned(),
        ));
    }
    Ok(file)
}

/// 规范化源码路径并确认它在根目录内（TV `SpiderTest.resolve`）。
fn resolve_source(root: &str, path: &str) -> Result<PathBuf, Failure> {
    let root = std::fs::canonicalize(root)
        .map_err(|_| Failure::Forbidden("Choose a file in shared storage".to_owned()))?;
    let file = std::fs::canonicalize(path)
        .map_err(|_| Failure::BadRequest("Choose a .js file".to_owned()))?;
    if !file.starts_with(&root) {
        return Err(Failure::Forbidden(
            "Choose a file in shared storage".to_owned(),
        ));
    }
    Ok(file)
}

/// 源码错误映射为 HTTP 失败（TV 异常 → 400/403/409/500）。
fn source_failure(error: SourceError) -> Failure {
    match error.status() {
        400 => Failure::BadRequest(error.to_string()),
        403 => Failure::Forbidden(error.to_string()),
        409 => Failure::Conflict(error.to_string()),
        _ => Failure::Internal(error.to_string()),
    }
}

/// 释放运行中的实例并把状态复位（TV `Client.release`）。
fn release(state: &mut State) {
    state.generation += 1;
    if let Some(cancel) = state.cancel.take() {
        cancel.cancel();
    }
    state.instance = None;
    state.loaded = false;
}

struct Session {
    key: String,
    state: Mutex<State>,
}

struct State {
    state: String,
    result: String,
    elapsed: u64,
    api: String,
    ext: String,
    method: String,
    loaded: bool,
    generation: u64,
    instance: Option<Box<dyn SpiderInstance>>,
    cancel: Option<SpiderCancel>,
    source: Option<SpiderSource>,
    last_access: u64,
    closed: bool,
}

impl Session {
    fn new(key: String) -> Self {
        Self {
            key,
            state: Mutex::new(State {
                state: String::new(),
                result: String::new(),
                elapsed: 0,
                api: String::new(),
                ext: String::new(),
                method: String::new(),
                loaded: false,
                generation: 0,
                instance: None,
                cancel: None,
                source: None,
                last_access: now_millis(),
                closed: false,
            }),
        }
    }

    fn touch(&self, now: u64) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.last_access = now;
    }

    fn expired(&self, now: u64) -> bool {
        self.state.lock().map_or(true, |state| {
            state.closed || now.saturating_sub(state.last_access) >= LIFETIME_MS
        })
    }

    fn snapshot(&self) -> Value {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let name = if state.state.is_empty() {
            "idle"
        } else {
            state.state.as_str()
        };
        json!({
            "state": name,
            "result": state.result,
            "elapsed": state.elapsed,
            "loaded": state.loaded,
            "api": state.api,
            "ext": state.ext,
            "jar": "",
            "spiders": [],
            "requests": {},
        })
    }

    fn start_load<F>(
        self: &Arc<Self>,
        api: String,
        ext: String,
        timeout: Duration,
        load: F,
    ) -> Result<(), Failure>
    where
        F: FnOnce(&str, &str, Duration) -> Result<LoadedSpider, String> + Send + 'static,
    {
        let request = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            require_idle(&state)?;
            state.generation += 1;
            state.state = "loading".to_owned();
            state.result.clear();
            state.elapsed = 0;
            state.api = api.clone();
            state.ext = ext.clone();
            state.method.clear();
            state.loaded = false;
            state.instance = None;
            state.cancel = None;
            state.generation
        };
        let session = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("pholix-spider-load".to_owned())
            .spawn(move || {
                let started = Instant::now();
                let result = load(&api, &ext, timeout);
                session.finish_load(request, result, started);
            });
        if let Err(error) = spawned {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.generation == request {
                state.state = "error".to_owned();
                state.result = error.to_string();
            }
            return Err(Failure::Internal(error.to_string()));
        }
        Ok(())
    }

    fn finish_load(&self, request: u64, result: Result<LoadedSpider, String>, started: Instant) {
        let elapsed = elapsed_ms(started);
        let mut discard = None;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.closed || state.generation != request {
            discard = result.ok();
        } else {
            match result {
                Ok(loaded) => {
                    state.instance = Some(loaded.instance);
                    state.cancel = Some(loaded.cancel);
                    state.loaded = true;
                    state.state = "loaded".to_owned();
                    state.result.clear();
                }
                Err(message) => {
                    state.loaded = false;
                    state.state = "error".to_owned();
                    state.result = message;
                }
            }
            state.elapsed = elapsed;
        }
        drop(state);
        drop(discard);
    }

    fn start_run(
        self: &Arc<Self>,
        method: String,
        args: String,
        timeout: Duration,
    ) -> Result<(), Failure> {
        let (request, instance) = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            require_idle(&state)?;
            if !state.loaded {
                return Err(Failure::Conflict("Load the crawler first".to_owned()));
            }
            let Some(instance) = state.instance.take() else {
                return Err(Failure::Conflict("Load the crawler first".to_owned()));
            };
            state.generation += 1;
            state.state = "running".to_owned();
            state.method = method.clone();
            state.result.clear();
            state.elapsed = 0;
            (state.generation, instance)
        };
        let session = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("pholix-spider-run".to_owned())
            .spawn(move || {
                let started = Instant::now();
                let mut instance = instance;
                let result = instance.invoke(&method, &args, timeout);
                session.finish_run(request, instance, result, started);
            });
        if let Err(error) = spawned {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.generation == request {
                state.state = "error".to_owned();
                state.result = error.to_string();
                state.loaded = false;
            }
            return Err(Failure::Internal(error.to_string()));
        }
        Ok(())
    }

    fn finish_run(
        &self,
        request: u64,
        instance: Box<dyn SpiderInstance>,
        result: Result<String, String>,
        started: Instant,
    ) {
        let elapsed = elapsed_ms(started);
        let mut returned = Some(instance);
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.closed || state.generation != request {
            drop(state);
            drop(returned);
            return;
        }
        match result {
            Ok(text) => {
                state.state = "done".to_owned();
                state.result = format_result(&text);
            }
            Err(message) if message.contains("超时") => {
                state.state = "timedout".to_owned();
                state.result = "Crawler request timed out".to_owned();
                state.loaded = false;
                returned = None;
            }
            Err(message) if message.contains("已取消") => {
                state.loaded = false;
                returned = None;
            }
            Err(message) => {
                state.state = "error".to_owned();
                state.result = message;
            }
        }
        state.elapsed = elapsed;
        if let Some(instance) = returned.take() {
            state.instance = Some(instance);
        }
        drop(state);
        drop(returned);
    }

    fn cancel(&self) {
        let (cancel, instance) = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.generation += 1;
            state.state = "cancelled".to_owned();
            state.loaded = false;
            (state.cancel.take(), state.instance.take())
        };
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
        drop(instance);
    }

    fn close(&self) {
        let (cancel, instance) = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.closed = true;
            state.generation += 1;
            state.loaded = false;
            (state.cancel.take(), state.instance.take())
        };
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
        drop(instance);
    }
}

fn require_idle(state: &State) -> Result<(), Failure> {
    if state.closed {
        return Err(Failure::Conflict("Crawler session ended".to_owned()));
    }
    if state.state == "loading" || state.state == "running" {
        return Err(Failure::Conflict(
            "Cancel the current request first".to_owned(),
        ));
    }
    Ok(())
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// 校验方法名与参数（TV `SpiderTestSession.call`）。
fn validate_call(method: &str, args: &[Value]) -> Result<(), Failure> {
    let Some(count) = expected_arity(method) else {
        return Err(Failure::BadRequest(format!(
            "Unknown crawler method: {method}"
        )));
    };
    // `searchContent` 允许省略 keyword 的两参形式（TV 语义）。
    let two_arg_search = method == "searchContent" && args.len() == 2;
    if args.len() != count && !two_arg_search {
        return Err(Failure::BadRequest(format!(
            "Invalid crawler arguments: {method}"
        )));
    }
    validate_args(method, args)
}

/// 各方法的期望参数个数；未知方法返回 `None`。
fn expected_arity(method: &str) -> Option<usize> {
    match method {
        "homeVideoContent" | "manualVideoCheck" => Some(0),
        "homeContent" | "detailContent" | "liveContent" | "isVideoFormat" | "action" | "proxy" => {
            Some(1)
        }
        "searchContent" | "playerContent" => Some(3),
        "categoryContent" => Some(4),
        _ => None,
    }
}

/// 各方法逐位参数的类型校验。
fn validate_args(method: &str, args: &[Value]) -> Result<(), Failure> {
    match method {
        "homeVideoContent" | "manualVideoCheck" => Ok(()),
        "homeContent" => require_bool(args, 0),
        "categoryContent" => validate_category(args),
        "detailContent" => require_strings(args, 0),
        "searchContent" => validate_search(args),
        "playerContent" => validate_player(args),
        "liveContent" | "isVideoFormat" | "action" => require_string(args, 0),
        "proxy" => require_string_map(args, 0),
        _ => Ok(()),
    }
}

/// `categoryContent(tid, page, filter, extend)`。
fn validate_category(args: &[Value]) -> Result<(), Failure> {
    require_string(args, 0)?;
    require_string(args, 1)?;
    require_bool(args, 2)?;
    require_string_map(args, 3)
}

/// `searchContent(key, quick[, keyword])`。
fn validate_search(args: &[Value]) -> Result<(), Failure> {
    require_string(args, 0)?;
    require_bool(args, 1)?;
    if args.len() == 3 {
        require_string(args, 2)?;
    }
    Ok(())
}

/// `playerContent(flag, id, vipFlags)`。
fn validate_player(args: &[Value]) -> Result<(), Failure> {
    require_string(args, 0)?;
    require_string(args, 1)?;
    require_strings(args, 2)
}

fn require_bool(args: &[Value], index: usize) -> Result<(), Failure> {
    if args.get(index).and_then(Value::as_bool).is_some() {
        Ok(())
    } else {
        Err(Failure::BadRequest(format!(
            "Crawler argument requires a boolean: {index}"
        )))
    }
}

fn require_string(args: &[Value], index: usize) -> Result<(), Failure> {
    if args.get(index).and_then(Value::as_str).is_some() {
        Ok(())
    } else {
        Err(Failure::BadRequest(
            "Crawler argument requires a string".to_owned(),
        ))
    }
}

fn require_strings(args: &[Value], index: usize) -> Result<(), Failure> {
    let Some(values) = args.get(index).and_then(Value::as_array) else {
        return Err(Failure::BadRequest(
            "Crawler argument requires a string".to_owned(),
        ));
    };
    if values.iter().all(Value::is_string) {
        Ok(())
    } else {
        Err(Failure::BadRequest(
            "Crawler argument requires a string".to_owned(),
        ))
    }
}

fn require_string_map(args: &[Value], index: usize) -> Result<(), Failure> {
    let Some(values) = args.get(index).and_then(Value::as_object) else {
        return Err(Failure::BadRequest(
            "Crawler argument requires a string".to_owned(),
        ));
    };
    if values.values().all(Value::is_string) {
        Ok(())
    } else {
        Err(Failure::BadRequest(
            "Crawler argument requires a string".to_owned(),
        ))
    }
}

pub fn crawler_path(api: &str) -> &str {
    api.split(['?', '#']).next().unwrap_or(api)
}

fn timeout(body: &Map<String, Value>) -> Result<Duration, Failure> {
    let Some(value) = body.get("timeout") else {
        return Ok(Duration::from_secs(DEFAULT_TIMEOUT_SECS));
    };
    let seconds = value
        .as_u64()
        .filter(|seconds| (1..=MAX_TIMEOUT_SECS).contains(seconds))
        .ok_or_else(|| Failure::BadRequest("Timeout must be 1 to 300 seconds".to_owned()))?;
    Ok(Duration::from_secs(seconds))
}

fn parse_body(request: &Request) -> Result<Map<String, Value>, Failure> {
    if request.body.len() > MAX_BODY {
        return Err(Failure::BadRequest("Invalid request body".to_owned()));
    }
    let value: Value = serde_json::from_slice(&request.body)
        .map_err(|_| Failure::BadRequest("Invalid request body".to_owned()))?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(Failure::BadRequest("JSON object required".to_owned())),
    }
}

fn format_result(text: &str) -> String {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::String(text)) => text,
        Ok(value @ (Value::Object(_) | Value::Array(_))) => {
            serde_json::to_string_pretty(&value).unwrap_or_else(|_| text.to_owned())
        }
        _ => text.to_owned(),
    }
}

fn require_origin(request: &Request) -> Result<(), Failure> {
    if request.headers.get("sec-fetch-site").map(String::as_str) == Some("cross-site") {
        return Err(Failure::Forbidden("Same origin required".to_owned()));
    }
    let Some(origin) = request.headers.get("origin") else {
        return Ok(());
    };
    let Some(host) = request.headers.get("host") else {
        return Err(Failure::Forbidden("Same origin required".to_owned()));
    };
    if normalize_origin(origin) != normalize_origin(&format!("http://{}", host.trim())) {
        return Err(Failure::Forbidden("Same origin required".to_owned()));
    }
    Ok(())
}

fn normalize_origin(value: &str) -> String {
    let lower = value.trim().to_ascii_lowercase();
    lower
        .strip_suffix(":80")
        .map_or(lower.clone(), str::to_owned)
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

fn random_hex(len: usize) -> String {
    use std::hash::{BuildHasher, Hasher};

    let mut out = String::with_capacity(len);
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos() as u64);
    while out.len() < len {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u64(seed);
        hasher.write_u32(std::process::id());
        seed = hasher.finish();
        for byte in seed.to_be_bytes() {
            if out.len() >= len {
                break;
            }
            out.push_str(&format!("{byte:02x}"));
        }
    }
    out
}

enum Failure {
    Forbidden(String),
    BadRequest(String),
    Conflict(String),
    Unavailable(String),
    Unsupported(String, &'static str),
    Internal(String),
}

impl Failure {
    fn unsupported(message: &str, code: &'static str) -> Self {
        Self::Unsupported(message.to_owned(), code)
    }

    fn response(&self) -> Response {
        match self {
            Self::Forbidden(message) => error_response(403, message, None),
            Self::BadRequest(message) => error_response(400, message, None),
            Self::Conflict(message) => error_response(409, message, None),
            Self::Unavailable(message) => error_response(503, message, None),
            Self::Unsupported(message, code) => error_response(501, message, Some(code)),
            Self::Internal(message) => error_response(500, message, None),
        }
    }
}

fn error_response(status: u16, message: &str, code: Option<&str>) -> Response {
    let mut body = json!({"error": message});
    if let Some(code) = code {
        if let Some(object) = body.as_object_mut() {
            object.insert("code".to_owned(), Value::String(code.to_owned()));
        }
    }
    json_response(status, &body)
}

fn json_response(status: u16, body: &Value) -> Response {
    let mut response = Response::text(status, "application/json; charset=utf-8", body.to_string());
    response
        .headers
        .insert("Cache-Control".to_owned(), "no-store".to_owned());
    response
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct FakeHost {
        mode: Mutex<String>,
        play: Mutex<Vec<String>>,
        cancel: Arc<AtomicBool>,
        dropped: Arc<AtomicBool>,
        root: String,
    }

    impl FakeHost {
        fn new(mode: &str) -> Arc<Self> {
            Self::with_root(mode, "/tmp/spider")
        }

        fn with_root(mode: &str, root: &str) -> Arc<Self> {
            Arc::new(Self {
                mode: Mutex::new(mode.to_owned()),
                play: Mutex::new(Vec::new()),
                cancel: Arc::new(AtomicBool::new(false)),
                dropped: Arc::new(AtomicBool::new(false)),
                root: root.to_owned(),
            })
        }

        fn set_mode(&self, mode: &str) {
            *self.mode.lock().unwrap() = mode.to_owned();
        }
    }

    impl SpiderHost for FakeHost {
        fn root(&self) -> String {
            self.root.clone()
        }

        fn load(&self, _api: &str, _ext: &str, _timeout: Duration) -> Result<LoadedSpider, String> {
            let mode = self.mode.lock().unwrap().clone();
            if mode == "load-error" {
                return Err("load failed".to_owned());
            }
            let cancel = Arc::clone(&self.cancel);
            let handle = Arc::clone(&cancel);
            let instance = FakeInstance {
                mode,
                cancel,
                dropped: Arc::clone(&self.dropped),
            };
            Ok(LoadedSpider::new(
                Box::new(instance),
                SpiderCancel::new(move || handle.store(true, Ordering::Relaxed)),
            ))
        }

        fn play(&self, url: &str) -> bool {
            self.play.lock().unwrap().push(url.to_owned());
            true
        }
    }

    struct FakeInstance {
        mode: String,
        cancel: Arc<AtomicBool>,
        dropped: Arc<AtomicBool>,
    }

    impl Drop for FakeInstance {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::Relaxed);
        }
    }

    impl SpiderInstance for FakeInstance {
        fn invoke(
            &mut self,
            method: &str,
            args: &str,
            _timeout: Duration,
        ) -> Result<String, String> {
            match self.mode.as_str() {
                "block" => {
                    while !self.cancel.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err("JS 插件 homeContent 已取消，需重建实例".to_owned())
                }
                "timeout" => Err("JS 插件 homeContent 超时（1s）".to_owned()),
                "error" => Err("boom".to_owned()),
                _ => {
                    let args: Value = serde_json::from_str(args).unwrap();
                    if method == "playerContent" {
                        Ok(json!({"url": args[1], "flag": args[0]}).to_string())
                    } else {
                        Ok(json!({"method": method, "args": args}).to_string())
                    }
                }
            }
        }
    }

    fn request(method: &str, path: &str, session: Option<&str>, body: Option<&Value>) -> Request {
        let mut headers = BTreeMap::new();
        let mut bytes = Vec::new();
        if method == "POST" {
            headers.insert("content-type".to_owned(), "application/json".to_owned());
            bytes = body.map_or_else(|| b"{}".to_vec(), |value| value.to_string().into_bytes());
        }
        if let Some(session) = session {
            headers.insert("x-spider-session".to_owned(), session.to_owned());
        }
        Request {
            method: method.to_owned(),
            path: path.to_owned(),
            query: BTreeMap::new(),
            headers,
            body: bytes,
            remote: None,
        }
    }

    fn body_json(response: &Response) -> Value {
        serde_json::from_slice(&response.body).unwrap()
    }

    fn create(service: &SpiderTestService) -> String {
        let response = service
            .handle(&request("POST", "/spider-api", None, Some(&json!({}))))
            .unwrap();
        assert_eq!(response.status, 200);
        body_json(&response)["session"].as_str().unwrap().to_owned()
    }

    fn wait_for(service: &SpiderTestService, session: &str, states: &[&str]) -> Value {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let response = service
                .handle(&request("GET", "/spider-api", Some(session), None))
                .unwrap();
            let snapshot = body_json(&response);
            if states.contains(&snapshot["state"].as_str().unwrap_or_default()) {
                return snapshot;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {states:?}: {snapshot}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn session_lifecycle_requires_same_origin_and_session_header() {
        let host = FakeHost::new("echo");
        let service = SpiderTestService::new(host);

        let mut cross = request("POST", "/spider-api", None, Some(&json!({})));
        cross
            .headers
            .insert("sec-fetch-site".to_owned(), "cross-site".to_owned());
        assert_eq!(service.handle(&cross).unwrap().status, 403);

        let mut origin = request("POST", "/spider-api", None, Some(&json!({})));
        origin
            .headers
            .insert("origin".to_owned(), "http://evil.example".to_owned());
        origin
            .headers
            .insert("host".to_owned(), "127.0.0.1:8080".to_owned());
        assert_eq!(service.handle(&origin).unwrap().status, 403);

        let mut same = request("POST", "/spider-api", None, Some(&json!({})));
        same.headers
            .insert("origin".to_owned(), "http://127.0.0.1:8080".to_owned());
        same.headers
            .insert("host".to_owned(), "127.0.0.1:8080".to_owned());
        let response = service.handle(&same).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(body_json(&response)["root"], "/tmp/spider");

        assert_eq!(
            service
                .handle(&request("GET", "/spider-api", None, None))
                .unwrap()
                .status,
            403
        );
        let session = create(&service);
        let snapshot = wait_for(&service, &session, &["idle"]);
        assert_eq!(snapshot["loaded"], false);

        let mut text = request("POST", "/spider-api/load", Some(&session), Some(&json!({})));
        text.headers
            .insert("content-type".to_owned(), "text/plain".to_owned());
        assert_eq!(service.handle(&text).unwrap().status, 415);

        let put = Request {
            method: "PUT".to_owned(),
            ..request("GET", "/spider-api", Some(&session), None)
        };
        assert_eq!(service.handle(&put).unwrap().status, 405);

        assert_eq!(
            service
                .handle(&request("DELETE", "/spider-api", Some(&session), None))
                .unwrap()
                .status,
            200
        );
        assert_eq!(
            service
                .handle(&request("GET", "/spider-api", Some(&session), None))
                .unwrap()
                .status,
            403
        );

        // 同源请求已建了 1 个会话，删除后补满其余名额，再多一个即 409。
        for _ in 0..MAX_SESSIONS - 1 {
            create(&service);
        }
        assert_eq!(
            service
                .handle(&request("POST", "/spider-api", None, Some(&json!({}))))
                .unwrap()
                .status,
            409
        );
    }

    /// 一个只含 `com/example/Site extends com/github/catvod/crawler/Spider` 的最小 JAR。
    fn spider_jar() -> Vec<u8> {
        use std::io::Write as _;
        fn class(name: &str, super_name: &str) -> Vec<u8> {
            // 常量池 #1=Class(#2) #2=Utf8(this) #3=Class(#4) #4=Utf8(super)，count=5。
            let mut pool = Vec::new();
            for (index, text) in [name, super_name].into_iter().enumerate() {
                pool.push(7);
                pool.extend_from_slice(&(2 + index as u16 * 2).to_be_bytes());
                pool.push(1);
                pool.extend_from_slice(&(text.len() as u16).to_be_bytes());
                pool.extend_from_slice(text.as_bytes());
            }
            let mut out = Vec::new();
            out.extend_from_slice(&0xCAFE_BABEu32.to_be_bytes());
            out.extend_from_slice(&0_u16.to_be_bytes());
            out.extend_from_slice(&52_u16.to_be_bytes());
            out.extend_from_slice(&5_u16.to_be_bytes());
            out.extend_from_slice(&pool);
            out.extend_from_slice(&0x21_u16.to_be_bytes());
            out.extend_from_slice(&1_u16.to_be_bytes());
            out.extend_from_slice(&3_u16.to_be_bytes());
            out.extend_from_slice(&0_u16.to_be_bytes());
            out
        }
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer
            .start_file(
                "com/example/Site.class",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer
            .write_all(&class(
                "com/example/Site",
                "com/github/catvod/crawler/Spider",
            ))
            .unwrap();
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn spiders_enumerates_jar_classes() {
        let root = std::env::temp_dir().join(format!("pholix-spiders-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let root_text = root.to_str().unwrap().to_owned();
        let jar = root.join("plugin.jar");
        std::fs::write(&jar, spider_jar()).unwrap();
        let bad = root.join("bad.jar");
        std::fs::write(&bad, b"not a zip").unwrap();
        let service = SpiderTestService::new(FakeHost::with_root("echo", &root_text));
        let session = create(&service);
        wait_for(&service, &session, &["idle"]);

        let missing = service
            .handle(&request(
                "POST",
                "/spider-api/spiders",
                Some(&session),
                Some(&json!({})),
            ))
            .unwrap();
        assert_eq!(missing.status, 400);
        assert_eq!(body_json(&missing)["error"], "Java crawler JAR is required");

        let invalid = service
            .handle(&request(
                "POST",
                "/spider-api/spiders",
                Some(&session),
                Some(&json!({"jar": bad.to_str().unwrap()})),
            ))
            .unwrap();
        assert_eq!(invalid.status, 400);
        assert_eq!(body_json(&invalid)["error"], "Invalid JAR");

        let ok = service
            .handle(&request(
                "POST",
                "/spider-api/spiders",
                Some(&session),
                Some(&json!({"jar": jar.to_str().unwrap()})),
            ))
            .unwrap();
        assert_eq!(ok.status, 200);
        assert_eq!(body_json(&ok)["spiders"], json!(["com.example.Site"]));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn loads_runs_formats_and_pushes_playback() {
        let host = FakeHost::new("echo");
        let service = SpiderTestService::new(Arc::clone(&host) as Arc<dyn SpiderHost>);
        let session = create(&service);

        let java_url = service
            .handle(&request(
                "POST",
                "/spider-api/load",
                Some(&session),
                Some(&json!({"api": "https://example.com/Crawler.java"})),
            ))
            .unwrap();
        assert_eq!(java_url.status, 400);
        assert_eq!(
            body_json(&java_url)["error"],
            "Load a JAR to test Java crawlers"
        );

        // `.py` 走 Python 运行时（pholix-py），不再是「不支持」。
        wait_for(&service, &session, &["idle"]);

        let java = service
            .handle(&request(
                "POST",
                "/spider-api/load",
                Some(&session),
                Some(&json!({"api": "csp_Demo"})),
            ))
            .unwrap();
        assert_eq!(java.status, 501);
        assert_eq!(body_json(&java)["code"], "jar_runtime_unavailable");

        let response = service
            .handle(&request(
                "POST",
                "/spider-api/load",
                Some(&session),
                Some(&json!({"api": "https://example.com/test.js", "ext": "{\"a\":1}", "timeout": 5})),
            ))
            .unwrap();
        assert_eq!(response.status, 200);
        let snapshot = wait_for(&service, &session, &["loaded"]);
        assert_eq!(snapshot["loaded"], true);
        assert_eq!(snapshot["api"], "https://example.com/test.js");
        assert_eq!(snapshot["ext"], "{\"a\":1}");

        let unknown = service
            .handle(&request(
                "POST",
                "/spider-api/run",
                Some(&session),
                Some(&json!({"method": "nope", "args": []})),
            ))
            .unwrap();
        assert_eq!(unknown.status, 400);
        assert_eq!(body_json(&unknown)["error"], "Unknown crawler method: nope");

        let bad_args = service
            .handle(&request(
                "POST",
                "/spider-api/run",
                Some(&session),
                Some(&json!({"method": "categoryContent", "args": ["m", "1", "yes", {}]})),
            ))
            .unwrap();
        assert_eq!(bad_args.status, 400);
        assert_eq!(
            body_json(&bad_args)["error"],
            "Crawler argument requires a boolean: 2"
        );

        let run = service
            .handle(&request(
                "POST",
                "/spider-api/run",
                Some(&session),
                Some(&json!({"method": "homeContent", "args": [true]})),
            ))
            .unwrap();
        assert_eq!(run.status, 200);
        let snapshot = wait_for(&service, &session, &["done"]);
        let result = snapshot["result"].as_str().unwrap().to_owned();
        assert!(result.contains("\"method\": \"homeContent\""), "{result}");
        assert!(result.contains("\"args\": [\n    true\n  ]"), "{result}");

        let search = service
            .handle(&request(
                "POST",
                "/spider-api/run",
                Some(&session),
                Some(&json!({"method": "searchContent", "args": ["片名", false]})),
            ))
            .unwrap();
        assert_eq!(search.status, 200);
        wait_for(&service, &session, &["done"]);

        let play = service
            .handle(&request(
                "POST",
                "/spider-api/run",
                Some(&session),
                Some(&json!({"method": "playerContent", "args": ["flag", "https://video.example/1.m3u8", []]})),
            ))
            .unwrap();
        assert_eq!(play.status, 200);
        let snapshot = wait_for(&service, &session, &["done"]);
        let result = snapshot["result"].as_str().unwrap().to_owned();
        let wrong = service
            .handle(&request(
                "POST",
                "/spider-api/play",
                Some(&session),
                Some(&json!({"result": "{}"})),
            ))
            .unwrap();
        assert_eq!(wrong.status, 409);
        let accepted = service
            .handle(&request(
                "POST",
                "/spider-api/play",
                Some(&session),
                Some(&json!({"result": result})),
            ))
            .unwrap();
        assert_eq!(accepted.status, 200);
        assert_eq!(
            host.play.lock().unwrap().as_slice(),
            ["https://video.example/1.m3u8"]
        );
    }

    #[test]
    fn reports_load_errors_and_timeouts() {
        let host = FakeHost::new("load-error");
        let service = SpiderTestService::new(Arc::clone(&host) as Arc<dyn SpiderHost>);
        let session = create(&service);

        let load = service
            .handle(&request(
                "POST",
                "/spider-api/load",
                Some(&session),
                Some(&json!({"api": "https://example.com/a.js"})),
            ))
            .unwrap();
        assert_eq!(load.status, 200);
        let snapshot = wait_for(&service, &session, &["error"]);
        assert_eq!(snapshot["result"], "load failed");
        assert_eq!(snapshot["loaded"], false);
        assert_eq!(
            service
                .handle(&request(
                    "POST",
                    "/spider-api/run",
                    Some(&session),
                    Some(&json!({"method": "homeVideoContent", "args": []})),
                ))
                .unwrap()
                .status,
            409
        );

        host.set_mode("timeout");
        service
            .handle(&request(
                "POST",
                "/spider-api/load",
                Some(&session),
                Some(&json!({"api": "https://example.com/a.js"})),
            ))
            .unwrap();
        wait_for(&service, &session, &["loaded"]);
        service
            .handle(&request(
                "POST",
                "/spider-api/run",
                Some(&session),
                Some(&json!({"method": "homeContent", "args": [true]})),
            ))
            .unwrap();
        let snapshot = wait_for(&service, &session, &["timedout"]);
        assert_eq!(snapshot["result"], "Crawler request timed out");
        assert_eq!(snapshot["loaded"], false);
        assert_eq!(
            service
                .handle(&request(
                    "POST",
                    "/spider-api/run",
                    Some(&session),
                    Some(&json!({"method": "homeContent", "args": [true]})),
                ))
                .unwrap()
                .status,
            409
        );

        host.set_mode("error");
        service
            .handle(&request(
                "POST",
                "/spider-api/load",
                Some(&session),
                Some(&json!({"api": "https://example.com/a.js"})),
            ))
            .unwrap();
        wait_for(&service, &session, &["loaded"]);
        for _ in 0..2 {
            service
                .handle(&request(
                    "POST",
                    "/spider-api/run",
                    Some(&session),
                    Some(&json!({"method": "homeContent", "args": [true]})),
                ))
                .unwrap();
            let snapshot = wait_for(&service, &session, &["error"]);
            assert_eq!(snapshot["result"], "boom");
            assert_eq!(snapshot["loaded"], true);
        }

        for timeout in [json!(0), json!(301), json!("10")] {
            let response = service
                .handle(&request(
                    "POST",
                    "/spider-api/load",
                    Some(&session),
                    Some(&json!({"api": "https://example.com/a.js", "timeout": timeout})),
                ))
                .unwrap();
            assert_eq!(response.status, 400);
        }
    }

    #[test]
    fn cancels_a_blocked_call_and_releases_the_instance() {
        let host = FakeHost::new("block");
        let service = SpiderTestService::new(Arc::clone(&host) as Arc<dyn SpiderHost>);
        let session = create(&service);
        service
            .handle(&request(
                "POST",
                "/spider-api/load",
                Some(&session),
                Some(&json!({"api": "https://example.com/a.js"})),
            ))
            .unwrap();
        wait_for(&service, &session, &["loaded"]);
        service
            .handle(&request(
                "POST",
                "/spider-api/run",
                Some(&session),
                Some(&json!({"method": "homeContent", "args": [true]})),
            ))
            .unwrap();
        wait_for(&service, &session, &["running"]);
        assert_eq!(
            service
                .handle(&request(
                    "POST",
                    "/spider-api/run",
                    Some(&session),
                    Some(&json!({"method": "homeContent", "args": [true]})),
                ))
                .unwrap()
                .status,
            409
        );

        let cancelled = service
            .handle(&request(
                "POST",
                "/spider-api/cancel",
                Some(&session),
                Some(&json!({})),
            ))
            .unwrap();
        assert_eq!(cancelled.status, 200);
        let snapshot = body_json(&cancelled);
        assert_eq!(snapshot["state"], "cancelled");
        assert_eq!(snapshot["loaded"], false);

        let deadline = Instant::now() + Duration::from_secs(5);
        while !host.dropped.load(Ordering::Relaxed) {
            assert!(Instant::now() < deadline, "instance was not dropped");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(host.cancel.load(Ordering::Relaxed));
        assert_eq!(
            service
                .handle(&request(
                    "POST",
                    "/spider-api/run",
                    Some(&session),
                    Some(&json!({"method": "homeContent", "args": [true]})),
                ))
                .unwrap()
                .status,
            409
        );
    }

    #[test]
    fn unsupported_endpoints_and_expired_sessions() {
        let host = FakeHost::new("echo");
        let service = SpiderTestService::new(host);
        let session = create(&service);

        let format = service
            .handle(&request(
                "POST",
                "/spider-api/format",
                Some(&session),
                Some(&json!({"text": "print(1)"})),
            ))
            .unwrap();
        assert_eq!(format.status, 501);
        assert_eq!(body_json(&format)["code"], "python_format_unavailable");

        assert_eq!(
            service
                .handle(&request(
                    "POST",
                    "/spider-api/spiders",
                    Some(&session),
                    Some(&json!({})),
                ))
                .unwrap()
                .status,
            400
        );
        let files = service
            .handle(&request("GET", "/spider-api/files", Some(&session), None))
            .unwrap();
        assert_eq!(files.status, 500);
        assert_eq!(
            body_json(&files)["error"],
            "Cannot open folder. Check file permission."
        );
        let versions = service
            .handle(&request(
                "GET",
                "/spider-api/versions",
                Some(&session),
                None,
            ))
            .unwrap();
        assert_eq!(versions.status, 409);
        assert_eq!(body_json(&versions)["error"], "Open a source file first");

        let unknown = service
            .handle(&request(
                "POST",
                "/spider-api/nope",
                Some(&session),
                Some(&json!({})),
            ))
            .unwrap();
        assert_eq!(unknown.status, 400);
        assert_eq!(body_json(&unknown)["error"], "Unknown crawler request");
        assert_eq!(
            service
                .handle(&request("GET", "/spider-api/run", Some(&session), None))
                .unwrap()
                .status,
            405
        );
        let bad = service
            .handle(&request(
                "POST",
                "/spider-api/run",
                Some(&session),
                Some(&json!([1, 2])),
            ))
            .unwrap();
        assert_eq!(bad.status, 400);
        assert_eq!(body_json(&bad)["error"], "JSON object required");

        {
            let sessions = service.sessions.lock().unwrap();
            let session = sessions.get(&session).unwrap();
            session.state.lock().unwrap().last_access = 0;
        }
        assert_eq!(
            service
                .handle(&request("GET", "/spider-api", Some(&session), None))
                .unwrap()
                .status,
            403
        );
        assert!(service
            .handle(&request("GET", "/other", None, None))
            .is_none());
    }
    #[test]
    fn lists_source_files_under_the_root() {
        let root = std::env::temp_dir().join(format!("pholix-spider-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.js"), "// a").unwrap();
        std::fs::write(root.join("C.js"), "// c").unwrap();
        std::fs::write(root.join("b.py"), "print(1)").unwrap();
        std::fs::write(root.join("notes.txt"), "x").unwrap();
        let host = FakeHost::with_root("echo", &root.to_string_lossy());
        let service = SpiderTestService::new(host);
        let session = create(&service);
        let canonical = std::fs::canonicalize(&root).unwrap();

        let listed = service
            .handle(&request("GET", "/spider-api/files", Some(&session), None))
            .unwrap();
        assert_eq!(listed.status, 200);
        let body = body_json(&listed);
        assert_eq!(body["path"], canonical.to_string_lossy().as_ref());
        assert!(body["parent"].is_null());
        let entries = body["entries"].as_array().unwrap();
        let names: Vec<&str> = entries
            .iter()
            .map(|entry| entry["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["sub", "a.js", "C.js"]);
        assert_eq!(entries[0]["directory"], true);
        assert_eq!(entries[1]["directory"], false);
        assert_eq!(
            entries[1]["path"],
            canonical.join("a.js").to_string_lossy().as_ref()
        );

        let mut query = request("GET", "/spider-api/files", Some(&session), None);
        query.query.insert(
            "path".to_owned(),
            canonical.join("sub").to_string_lossy().into_owned(),
        );
        let sub = service.handle(&query).unwrap();
        assert_eq!(sub.status, 200);
        let body = body_json(&sub);
        assert_eq!(
            body["path"],
            canonical.join("sub").to_string_lossy().as_ref()
        );
        assert_eq!(body["parent"], canonical.to_string_lossy().as_ref());
        assert!(body["entries"].as_array().unwrap().is_empty());

        let mut outside = request("GET", "/spider-api/files", Some(&session), None);
        outside.query.insert(
            "path".to_owned(),
            std::env::temp_dir().to_string_lossy().into_owned(),
        );
        let rejected = service.handle(&outside).unwrap();
        assert_eq!(rejected.status, 403);
        assert_eq!(
            body_json(&rejected)["error"],
            "Choose a file in shared storage"
        );

        let mut file = request("GET", "/spider-api/files", Some(&session), None);
        file.query.insert(
            "path".to_owned(),
            canonical.join("a.js").to_string_lossy().into_owned(),
        );
        let not_dir = service.handle(&file).unwrap();
        assert_eq!(not_dir.status, 500);
        assert_eq!(
            body_json(&not_dir)["error"],
            "Cannot open folder. Check file permission."
        );

        let mut missing = request("GET", "/spider-api/files", Some(&session), None);
        missing.query.insert(
            "path".to_owned(),
            canonical.join("nope").to_string_lossy().into_owned(),
        );
        assert_eq!(service.handle(&missing).unwrap().status, 500);

        let _ = std::fs::remove_dir_all(&root);
    }
    #[test]
    fn selects_saves_and_restores_source_versions() {
        let root =
            std::env::temp_dir().join(format!("pholix-spider-source-api-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("crawler.js");
        std::fs::write(&file, "v1").unwrap();
        std::fs::write(root.join("notes.txt"), "x").unwrap();
        let outside =
            std::env::temp_dir().join(format!("pholix-spider-outside-{}.js", std::process::id()));
        std::fs::write(&outside, "x").unwrap();
        let host = FakeHost::with_root("echo", &root.to_string_lossy());
        let service = SpiderTestService::new(host);
        let session = create(&service);
        let canonical = std::fs::canonicalize(&root).unwrap();
        let path = canonical.join("crawler.js").to_string_lossy().into_owned();

        let versions = service
            .handle(&request(
                "GET",
                "/spider-api/versions",
                Some(&session),
                None,
            ))
            .unwrap();
        assert_eq!(versions.status, 409);
        assert_eq!(body_json(&versions)["error"], "Open a source file first");
        let save = service
            .handle(&request(
                "POST",
                "/spider-api/save",
                Some(&session),
                Some(&json!({"version": "x", "text": "y"})),
            ))
            .unwrap();
        assert_eq!(save.status, 409);

        let rejected = service
            .handle(&request(
                "POST",
                "/spider-api/file",
                Some(&session),
                Some(&json!({"path": outside.to_string_lossy()})),
            ))
            .unwrap();
        assert_eq!(rejected.status, 403);
        assert_eq!(
            body_json(&rejected)["error"],
            "Choose a file in shared storage"
        );
        for path in [
            canonical.join("notes.txt").to_string_lossy().into_owned(),
            canonical.join("nope.js").to_string_lossy().into_owned(),
        ] {
            let bad = service
                .handle(&request(
                    "POST",
                    "/spider-api/file",
                    Some(&session),
                    Some(&json!({"path": path})),
                ))
                .unwrap();
            assert_eq!(bad.status, 400);
            assert_eq!(body_json(&bad)["error"], "Choose a .js file");
        }

        let selected = service
            .handle(&request(
                "POST",
                "/spider-api/file",
                Some(&session),
                Some(&json!({"path": path})),
            ))
            .unwrap();
        assert_eq!(selected.status, 200);
        let body = body_json(&selected);
        assert_eq!(body["name"], "crawler.js");
        assert_eq!(body["path"], path.as_str());
        assert_eq!(body["text"], "v1");
        assert_eq!(body["writable"], true);
        let version = body["version"].as_str().unwrap().to_owned();

        let stale = service
            .handle(&request(
                "POST",
                "/spider-api/save",
                Some(&session),
                Some(&json!({"version": "stale", "text": "v2"})),
            ))
            .unwrap();
        assert_eq!(stale.status, 409);
        assert_eq!(
            body_json(&stale)["error"],
            "Source changed. Reopen the file before saving."
        );

        let saved = service
            .handle(&request(
                "POST",
                "/spider-api/save",
                Some(&session),
                Some(&json!({"version": version, "text": "v2"})),
            ))
            .unwrap();
        assert_eq!(saved.status, 200);
        let saved_version = body_json(&saved)["version"].as_str().unwrap().to_owned();
        assert_ne!(saved_version, version);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "v2");

        let versions = service
            .handle(&request(
                "GET",
                "/spider-api/versions",
                Some(&session),
                None,
            ))
            .unwrap();
        assert_eq!(versions.status, 200);
        let entries = body_json(&versions)["versions"].as_array().unwrap().clone();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["current"], false);
        let old_id = entries[0]["id"].as_str().unwrap().to_owned();

        let old = service
            .handle(&request(
                "POST",
                "/spider-api/version",
                Some(&session),
                Some(&json!({"id": old_id})),
            ))
            .unwrap();
        assert_eq!(old.status, 200);
        assert_eq!(body_json(&old)["text"], "v1");
        let invalid = service
            .handle(&request(
                "POST",
                "/spider-api/version",
                Some(&session),
                Some(&json!({"id": "short"})),
            ))
            .unwrap();
        assert_eq!(invalid.status, 400);
        assert_eq!(body_json(&invalid)["error"], "Invalid source version");

        let checkpoint = service
            .handle(&request(
                "POST",
                "/spider-api/checkpoint",
                Some(&session),
                Some(&json!({})),
            ))
            .unwrap();
        assert_eq!(checkpoint.status, 200);
        let entries = body_json(&checkpoint)["versions"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(entries.len(), 2);
        let current = entries
            .iter()
            .find(|entry| entry["current"] == true)
            .unwrap();
        assert_eq!(current["size"], 2);

        let wrong_path = service
            .handle(&request(
                "POST",
                "/spider-api/restore",
                Some(&session),
                Some(&json!({"path": format!("{path}.other"), "version": saved_version, "id": old_id})),
            ))
            .unwrap();
        assert_eq!(wrong_path.status, 409);
        assert_eq!(
            body_json(&wrong_path)["error"],
            "Selected source changed. Reopen the file before restoring."
        );
        let restored = service
            .handle(&request(
                "POST",
                "/spider-api/restore",
                Some(&session),
                Some(&json!({"path": path, "version": saved_version, "id": old_id})),
            ))
            .unwrap();
        assert_eq!(restored.status, 200);
        assert_eq!(body_json(&restored)["text"], "v1");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "v1");

        let next = body_json(&restored)["version"].as_str().unwrap().to_owned();
        let saved_again = service
            .handle(&request(
                "POST",
                "/spider-api/save",
                Some(&session),
                Some(&json!({"version": next, "text": "v3"})),
            ))
            .unwrap();
        assert_eq!(saved_again.status, 200);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "v3");

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_file(&outside);
    }
    fn multipart_source(session: &str, filename: &str, content: &str) -> Request {
        let boundary = "----pholixboundary";
        let body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"source\"; filename=\"{filename}\"\r\nContent-Type: application/javascript\r\n\r\n{content}\r\n--{boundary}--\r\n"
        );
        let mut headers = BTreeMap::new();
        headers.insert(
            "content-type".to_owned(),
            format!("multipart/form-data; boundary={boundary}"),
        );
        headers.insert("x-spider-session".to_owned(), session.to_owned());
        Request {
            method: "POST".to_owned(),
            path: "/spider-api/upload".to_owned(),
            query: BTreeMap::new(),
            headers,
            body: body.into_bytes(),
            remote: None,
        }
    }

    #[test]
    fn uploads_source_files_and_selects_them() {
        let root =
            std::env::temp_dir().join(format!("pholix-spider-upload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let host = FakeHost::with_root("echo", &root.to_string_lossy());
        let service = SpiderTestService::new(host);
        let session = create(&service);

        let uploaded = service
            .handle(&multipart_source(&session, "crawler.js", "// uploaded"))
            .unwrap();
        assert_eq!(uploaded.status, 200);
        let body = body_json(&uploaded);
        assert_eq!(body["name"], "crawler.js");
        assert_eq!(body["text"], "// uploaded");
        let path = body["path"].as_str().unwrap();
        assert!(path.ends_with(&format!("spider-test/{session}/crawler.js")));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "// uploaded");
        let version = body["version"].as_str().unwrap().to_owned();
        let saved = service
            .handle(&request(
                "POST",
                "/spider-api/save",
                Some(&session),
                Some(&json!({"version": version, "text": "// edited"})),
            ))
            .unwrap();
        assert_eq!(saved.status, 200);
        assert_eq!(std::fs::read_to_string(path).unwrap(), "// edited");

        for name in ["notes.txt", "../evil.js", "sub/crawler.js"] {
            let rejected = service
                .handle(&multipart_source(&session, name, "x"))
                .unwrap();
            assert_eq!(rejected.status, 400, "{name}");
            assert_eq!(body_json(&rejected)["error"], "Choose a .js file");
        }
        let oversized = "a".repeat(crate::spider_source::MAX_BYTES + 1);
        let too_large = service
            .handle(&multipart_source(&session, "big.js", &oversized))
            .unwrap();
        assert_eq!(too_large.status, 500);
        assert_eq!(body_json(&too_large)["error"], "Source is too large");

        let mut plain = request("POST", "/spider-api/upload", Some(&session), None);
        plain
            .headers
            .insert("content-type".to_owned(), "application/json".to_owned());
        plain.body = b"{}".to_vec();
        let not_multipart = service.handle(&plain).unwrap();
        assert_eq!(not_multipart.status, 400);

        let _ = std::fs::remove_dir_all(&root);
    }
}
