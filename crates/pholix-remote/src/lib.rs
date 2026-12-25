//! 局域网网页遥控：服务端渲染一个手机可用的按键页，并把按键事件交回宿主。
//!
//! 只监听局域网地址；每个请求都要带启动时生成的 token，关闭开关后立即拒绝命令。

use std::collections::BTreeMap;
use std::net::{IpAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pholix_server::{Request, Response, Server};

/// 遥控按键；宿主映射到自己的按键处理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Back,
    Play,
    Pause,
    PlayPause,
    Stop,
    /// 回到片头并继续播放。
    Replay,
    Next,
    Previous,
    FastForward,
    Rewind,
    /// 跳转到绝对毫秒位置。
    Seek(i64),
    /// 设置绝对音量百分比。
    Volume(u8),
    /// 设置倍速，单位 0.01x（25..=400）。
    Speed(u16),
    /// 字幕开关。
    Subtitle(bool),
    /// 弹幕开关。
    Danmaku(bool),
    /// 单集循环开关。
    Repeat(bool),
    /// 翻转单集循环（`/action?do=control&type=repeat`）。
    ToggleRepeat,
    /// 画面比例：0 适应、1 拉伸、2 裁切。
    Scale(u8),
    /// 切到下一条字幕轨。
    NextSubtitle,
    /// 切到下一个弹幕源。
    NextDanmaku,
    /// 菜单键（TV 遥控 `menu`）。
    Menu,
    /// 数字键 0–9（TV 遥控 `0`–`9`）。
    Digit(u8),
}

impl Command {
    /// 从查询参数解析；未知值返回 `None`。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "up" => Self::Up,
            "down" => Self::Down,
            "left" => Self::Left,
            "right" => Self::Right,
            "enter" => Self::Enter,
            "back" => Self::Back,
            "play" => Self::PlayPause,
            "next" => Self::Next,
            "prev" => Self::Previous,
            "fwd" => Self::FastForward,
            "rew" => Self::Rewind,
            _ => return None,
        })
    }
}

/// `/action?do=refresh&type=…` 的刷新目标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refresh {
    /// 重新拉取站点首页内容；`siteKey` 为空表示当前站点。
    Home(String),
    /// 重新读取直播源。
    Live,
    /// 重新拉取当前详情。
    Detail,
    /// 重新起播当前地址。
    Player,
    /// 重新拉取当前分类第一页。
    Category,
    /// 把弹幕源切换到指定地址并重载。
    Danmaku(String),
    /// 载入指定字幕地址并启用。
    Subtitle(String),
}

/// `/action?do=sync` 同步的数据类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncKind {
    History,
    Keep,
}

/// `/remote/screenshot` 的截图请求：宿主采集一帧并回传 PNG 字节或失败原因。
#[derive(Debug, Clone)]
pub struct ScreenshotRequest {
    reply: Sender<Result<Vec<u8>, String>>,
}

impl ScreenshotRequest {
    #[must_use]
    pub fn new(reply: Sender<Result<Vec<u8>, String>>) -> Self {
        Self { reply }
    }

    /// 回传 PNG 字节或失败原因；调用方已超时或断开时忽略。
    pub fn reply(self, result: Result<Vec<u8>, String>) {
        let _ = self.reply.send(result);
    }
}

impl PartialEq for ScreenshotRequest {
    fn eq(&self, _other: &Self) -> bool {
        false
    }
}

impl Eq for ScreenshotRequest {}

/// 带载荷的 `/action` 请求；与按键分开，避免把字符串塞进 `Copy` 的 `Command`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// 直接播放一个 HTTP(S) 地址。
    Push(String),
    /// 打开搜索页并立即搜索该关键词。
    Search(String),
    /// 在当前播放器上立即显示一条弹幕；载荷为 `[时间,模式,字号,颜色]文本` 或纯文本。
    Danmaku(String),
    /// 刷新当前页面的数据源。
    Refresh(Refresh),
    /// 把字幕站密钥填进当前打开的密钥页并保存；`name` 为服务名。
    Setting { name: String, text: String },
    /// 让宿主打开本机文件：字幕文件直接载入播放页，其它类型按平台能力处理。
    File(String),
    /// 接收局域网投屏：`history` 为 TV History JSON，`device` 为发送方 Device JSON。
    Cast { history: String, device: String },
    /// 接收局域网同步：`targets` 为 TV History/Keep JSON 数组，`force` 覆盖本地数据。
    Sync {
        kind: SyncKind,
        force: bool,
        targets: String,
    },
    /// 把本机历史/收藏发送到指定设备（`/action?do=sync&mode=2&device=…`）；`device` 为目标的 HTTP 基址。
    SyncSend {
        kind: SyncKind,
        force: bool,
        device: String,
    },
    /// 网页遥控截图（`POST /remote/screenshot`）；宿主采集一帧后经 `ScreenshotRequest::reply` 回传。
    Screenshot(ScreenshotRequest),
}

/// 页面轮询的播放状态。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub title: String,
    /// 剧集名；与片名相同时为空。
    pub artist: String,
    pub screen: String,
    /// 当前影片海报；空表示没有可展示的图。
    pub artwork: String,
    /// 当前起播地址；`/media` 使用。
    pub url: String,
    /// 是否有播放器实例；`/media` 无播放时返回 `{}`。
    pub has_media: bool,
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
    /// 0–100。
    pub volume: f64,
    /// 播放倍速。
    pub speed: f64,
    pub subtitle: bool,
    pub danmaku: bool,
    /// 单集循环是否开启。
    pub repeat_one: bool,
    /// 0 适应、1 拉伸、2 裁切。
    pub scale: u8,
    /// 例如「字幕轨 2/3」；空表示只有一条或没有字幕。
    pub subtitle_track: String,
    /// 例如「弹幕源 2/3」；空表示只有一条或没有插件弹幕源。
    pub danmaku_track: String,
    /// 宿主最近日志（旧→新），供 `/log/info` 展示。
    pub logs: Vec<String>,
    /// TV 遥控协议 `/remote` 的播放会话 key（32 位小写十六进制）；无播放为空串。
    pub media_key: String,
    /// 是否直播播放；TV 遥控据此限制进度与倍速。
    pub live: bool,
}

/// 局域网扫描 `/device` 返回的本机信息（TV `bean/Device`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    /// 稳定标识；TV 端用于设备去重与别名。
    pub uuid: String,
    pub name: String,
    /// TV `Product.getDeviceType`：0 电视/大屏、1 手机。
    pub kind: u8,
}

impl DeviceInfo {
    #[must_use]
    pub fn new(uuid: impl Into<String>, name: impl Into<String>, kind: u8) -> Self {
        Self {
            uuid: uuid.into(),
            name: name.into(),
            kind,
        }
    }
}

/// 遥控服务句柄。
#[derive(Debug)]
pub struct Remote {
    server: Server,
    url: String,
    enabled: Arc<AtomicBool>,
    pairing_code: String,
}

impl Remote {
    /// 遥控页地址（不含 token；浏览器首次打开需输入配对码）。
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// 电视上显示的 6 位配对码。
    #[must_use]
    pub fn pairing_code(&self) -> &str {
        &self.pairing_code
    }

    #[must_use]
    pub fn addr(&self) -> std::net::SocketAddr {
        self.server.addr()
    }

    /// 开关遥控；关闭后命令一律 403。
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }
}

/// 配对会话 Cookie 名。
const SESSION_COOKIE: &str = "pholix_remote";
/// 每个配对会话的空闲有效期。
const SESSION_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// 同时保留的配对会话上限；超出时淘汰最久未使用的。
const SESSION_LIMIT: usize = 16;
/// 连续输错配对码多少次后锁定。
const PAIR_ATTEMPTS: u32 = 5;
/// 锁定持续时间。
const PAIR_LOCKOUT: Duration = Duration::from_secs(60);

/// 配对码校验失败原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PairError {
    Invalid,
    Locked,
}

#[derive(Debug, Default)]
struct PairFailures {
    count: u32,
    locked_until: Option<Instant>,
}

/// 网页遥控配对：电视显示 6 位配对码，浏览器换取独立会话 Cookie。
///
/// 多台设备各自配对、各自持有会话；启动时的 token 仍可直接使用（TV 遥控协议）。
#[derive(Debug)]
struct Pairing {
    code: String,
    sessions: Mutex<BTreeMap<String, Instant>>,
    failures: Mutex<PairFailures>,
}

impl Pairing {
    fn new(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            sessions: Mutex::new(BTreeMap::new()),
            failures: Mutex::new(PairFailures::default()),
        }
    }

    fn random() -> Self {
        Self::new(random_code())
    }

    fn code(&self) -> &str {
        &self.code
    }

    /// 校验配对码并签发会话；连续输错达到上限后锁定一段时间。
    fn pair(&self, code: &str) -> Result<String, PairError> {
        let now = Instant::now();
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(until) = failures.locked_until {
            if now < until {
                return Err(PairError::Locked);
            }
            failures.locked_until = None;
        }
        if !code_matches(&self.code, code.trim()) {
            failures.count += 1;
            if failures.count >= PAIR_ATTEMPTS {
                failures.count = 0;
                failures.locked_until = Some(now + PAIR_LOCKOUT);
            }
            return Err(PairError::Invalid);
        }
        failures.count = 0;
        drop(failures);

        let token = random_hex(32);
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        sessions.retain(|_, seen| now.saturating_duration_since(*seen) < SESSION_TTL);
        if sessions.len() >= SESSION_LIMIT
            && let Some(oldest) = sessions
                .iter()
                .min_by_key(|(_, seen)| **seen)
                .map(|(token, _)| token.clone())
        {
            sessions.remove(&oldest);
        }
        sessions.insert(token.clone(), now);
        Ok(token)
    }

    /// 请求携带的 Cookie 是否是有效会话；有效时刷新最近使用时间。
    fn touch(&self, request: &Request) -> Option<String> {
        let token = session_cookie(request)?.to_owned();
        let now = Instant::now();
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        sessions.retain(|_, seen| now.saturating_duration_since(*seen) < SESSION_TTL);
        let seen = sessions.get_mut(&token)?;
        *seen = now;
        Some(token)
    }
}

/// 比较配对码：长度不同直接失败，长度相同时按字节累积差异。
fn code_matches(expected: &str, input: &str) -> bool {
    let expected = expected.as_bytes();
    let input = input.as_bytes();
    if expected.len() != input.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (left, right) in expected.iter().zip(input) {
        diff |= left ^ right;
    }
    diff == 0
}

/// 6 位数字配对码。
fn random_code() -> String {
    use std::hash::{BuildHasher, Hasher};

    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos()),
    );
    hasher.write_u32(std::process::id());
    format!("{:06}", hasher.finish() % 1_000_000)
}

/// 小写十六进制随机串。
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

/// 从 `Cookie` 头取配对会话。
fn session_cookie(request: &Request) -> Option<&str> {
    let header = request.headers.get("cookie")?;
    for part in header.split(';') {
        if let Some((name, value)) = part.trim().split_once('=')
            && name.trim() == SESSION_COOKIE
        {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

/// 启动遥控服务：监听所有网卡的随机端口。
///
/// # Errors
/// 监听失败或取不到局域网地址。
pub fn start(
    token: String,
    commands: Sender<Command>,
    actions: Sender<Action>,
    status: Arc<Mutex<Status>>,
    device: DeviceInfo,
) -> Result<Remote, RemoteError> {
    let enabled = Arc::new(AtomicBool::new(true));
    let screenshot_busy = Arc::new(AtomicBool::new(false));
    let keys = Arc::new(Mutex::new(KeyState::default()));
    let pairing = Arc::new(Pairing::random());
    let pairing_code = pairing.code().to_owned();
    let device_json = Arc::new(std::sync::OnceLock::<String>::new());
    let handler = {
        let token = token.clone();
        let enabled = Arc::clone(&enabled);
        let screenshot_busy = Arc::clone(&screenshot_busy);
        let keys = Arc::clone(&keys);
        let pairing = Arc::clone(&pairing);
        let device_json = Arc::clone(&device_json);
        Arc::new(move |request: Request| -> Response {
            if request.method == "GET" && request.path == "/remote/ws" {
                return websocket(request, &token, &enabled, &status, Some(&pairing));
            }
            dispatch_with(
                &request,
                &token,
                &enabled,
                &commands,
                &actions,
                &status,
                &screenshot_busy,
                &keys,
                Some(&pairing),
                device_json.get().map(String::as_str),
            )
        })
    };
    // 与 TV 一致优先 9978..=9998，便于 TV 客户端扫描；全被占用时退回系统分配端口。
    let server = bind_remote(handler).map_err(RemoteError::new)?;
    let ip = lan_ip().unwrap_or(IpAddr::from([127, 0, 0, 1]));
    let port = server.addr().port();
    let _ = device_json.set(device_payload(&device, &format!("http://{ip}:{port}")));
    let url = format!("http://{ip}:{port}/");
    Ok(Remote {
        server,
        url,
        enabled,
        pairing_code,
    })
}

/// 遥控服务启动失败；消息保留底层原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteError(String);

impl RemoteError {
    /// 用一条说明构造错误。
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// 底层消息。
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RemoteError {}

impl From<String> for RemoteError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

fn bind_remote(handler: Arc<dyn Fn(Request) -> Response + Send + Sync>) -> Result<Server, String> {
    for port in 9978..=9998 {
        if let Ok(server) = pholix_server::serve_on(("0.0.0.0", port), Arc::clone(&handler)) {
            return Ok(server);
        }
    }
    pholix_server::serve_on(("0.0.0.0", 0), handler).map_err(|error| error.to_string())
}

fn device_payload(device: &DeviceInfo, address: &str) -> String {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis());
    format!(
        r#"{{"uuid":{},"name":{},"ip":{},"type":{},"time":{time}}}"#,
        json(&device.uuid),
        json(&device.name),
        json(address),
        device.kind
    )
}

/// 单参数命令的统一应答：解析成功入队 200，解析失败 400，队列关闭 503。
fn send_param<T>(
    request: &Request,
    key: &str,
    parse: impl Fn(Option<&String>) -> Option<T>,
    wrap: impl Fn(T) -> Command,
    commands: &Sender<Command>,
) -> Response {
    match parse(request.query.get(key)) {
        Some(value) => enqueue(wrap(value), commands),
        None => Response::text(400, "application/json", r#"{"ok":false}"#),
    }
}

/// 无参数命令的统一应答。
fn enqueue(command: Command, commands: &Sender<Command>) -> Response {
    match commands.send(command) {
        Ok(()) => Response::text(200, "application/json", r#"{"ok":true}"#),
        Err(_) => Response::text(503, "application/json", r#"{"ok":false}"#),
    }
}

/// 测试用的无载荷入口：只有控制类请求能发命令，动作请求会被丢弃。
#[cfg(test)]
fn handle(
    request: &Request,
    token: &str,
    enabled: &AtomicBool,
    commands: &Sender<Command>,
    status: &Mutex<Status>,
) -> Response {
    let (actions, _rx) = std::sync::mpsc::channel();
    let busy = AtomicBool::new(false);
    let keys = Mutex::new(KeyState::default());
    dispatch(
        request, token, enabled, commands, &actions, status, &busy, &keys,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn dispatch(
    request: &Request,
    token: &str,
    enabled: &AtomicBool,
    commands: &Sender<Command>,
    actions: &Sender<Action>,
    status: &Mutex<Status>,
    screenshot_busy: &AtomicBool,
    keys: &Mutex<KeyState>,
) -> Response {
    dispatch_with(
        request,
        token,
        enabled,
        commands,
        actions,
        status,
        screenshot_busy,
        keys,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn dispatch_with(
    request: &Request,
    token: &str,
    enabled: &AtomicBool,
    commands: &Sender<Command>,
    actions: &Sender<Action>,
    status: &Mutex<Status>,
    screenshot_busy: &AtomicBool,
    keys: &Mutex<KeyState>,
    pairing: Option<&Pairing>,
    device: Option<&str>,
) -> Response {
    if let Some(response) = route_public(request, token, enabled, pairing, device) {
        return response;
    }
    let merged = match merge_form(request) {
        Ok(merged) => merged,
        Err(response) => return response,
    };
    let request = merged.as_ref().unwrap_or(request);
    if !authorized(request, token, pairing) {
        return Response::text(403, "text/plain; charset=utf-8", "forbidden");
    }
    if !enabled.load(Ordering::Relaxed) {
        return Response::text(403, "text/plain; charset=utf-8", "disabled");
    }
    if request.path == "/remote/screenshot" {
        return screenshot(request, actions, screenshot_busy);
    }
    if request.path == "/action" {
        return match request.method.as_str() {
            "GET" | "POST" => action(request, commands, actions),
            _ => not_found(),
        };
    }
    match request.method.as_str() {
        "GET" => route_get(request, commands, status),
        "POST" => route_posts(request, commands, actions, status, keys),
        _ => not_found(),
    }
}

/// 无需会话授权的入口：设备信息、遥控首页与配对；都不匹配时返回 `None`。
fn route_public(
    request: &Request,
    token: &str,
    enabled: &AtomicBool,
    pairing: Option<&Pairing>,
    device: Option<&str>,
) -> Option<Response> {
    if request.path == "/device" {
        return Some(match (request.method.as_str(), device) {
            ("GET" | "HEAD", Some(device)) => {
                Response::text(200, "application/json", device.to_owned())
            }
            ("GET" | "HEAD", None) => not_found(),
            _ => Response::text(405, "text/plain; charset=utf-8", "method not allowed"),
        });
    }
    if request.path == "/" && request.method == "GET" {
        if let Some(pairing) = pairing {
            if request.query.get("k").map(String::as_str) == Some(token) {
                return Some(page(token));
            }
            if pairing.touch(request).is_some() {
                return Some(page(""));
            }
            return Some(pair_page());
        }
        return Some(page(&request.query.get("k").cloned().unwrap_or_default()));
    }
    if request.path == "/pair" && request.method == "POST" {
        let Some(pairing) = pairing else {
            return Some(not_found());
        };
        return Some(pair(request, pairing, enabled));
    }
    None
}

/// 表单类请求把正文并进查询参数：只有五个遥控入口允许表单，且必须是 urlencoded。
fn merge_form(request: &Request) -> Result<Option<Request>, Response> {
    let takes_form = matches!(
        request.path.as_str(),
        "/action" | "/remote" | "/remote/key" | "/remote/subtitle" | "/remote/danmaku"
    );
    if request.method != "POST" || !takes_form || request.body.is_empty() {
        return Ok(None);
    }
    let is_form = request.headers.get("content-type").is_some_and(|value| {
        value
            .to_ascii_lowercase()
            .starts_with("application/x-www-form-urlencoded")
    });
    if !is_form {
        return Err(if request.path == "/action" {
            Response::text(400, "application/json", r#"{"ok":false}"#)
        } else {
            remote_text(400, "Invalid form")
        });
    }
    let mut merged = request.clone();
    for (key, value) in pholix_server::parse_form(&request.body) {
        merged.query.insert(key, value);
    }
    Ok(Some(merged))
}

/// 授权：`k` 查询参数等于会话 token，或配对握手仍在有效期内。
fn authorized(request: &Request, token: &str, pairing: Option<&Pairing>) -> bool {
    request.query.get("k").map(String::as_str) == Some(token)
        || pairing.is_some_and(|pairing| pairing.touch(request).is_some())
}

/// 状态、封面与日志等只读路由。
fn route_info(request: &Request, status: &Mutex<Status>) -> Response {
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/remote") => {
            let status = status
                .lock()
                .map(|status| status.clone())
                .unwrap_or_default();
            remote_json(200, &playback_json(&status))
        }
        ("GET", "/remote/status") => {
            let status = status
                .lock()
                .map(|status| status.clone())
                .unwrap_or_default();
            Response::text(200, "application/json", status_json(&status))
        }
        ("GET", "/media") => media_json(status),
        ("GET", "/log/info") => {
            let body = status.lock().map_or_else(
                |_| r#"{"lines":[]}"#.to_owned(),
                |status| {
                    let lines = status
                        .logs
                        .iter()
                        .map(|line| json(line))
                        .collect::<Vec<_>>()
                        .join(",");
                    format!(r#"{{"lines":[{lines}]}}"#)
                },
            );
            Response::text(200, "application/json", body)
        }
        ("GET", "/remote/info") => {
            let body = format!(
                r#"{{"name":"Pholix","version":{},"device":{},"os":{},"arch":{},"buildType":{}}}"#,
                json(env!("CARGO_PKG_VERSION")),
                json(&format!(
                    "{} {}",
                    std::env::consts::OS,
                    std::env::consts::ARCH
                )),
                json(std::env::consts::OS),
                json(std::env::consts::ARCH),
                json(if cfg!(debug_assertions) {
                    "debug"
                } else {
                    "release"
                })
            );
            Response::text(200, "application/json", body)
        }
        ("GET", "/remote/artwork") => {
            let artwork = status
                .lock()
                .map(|status| status.artwork.clone())
                .unwrap_or_default();
            let key = request
                .query
                .get("key")
                .map(String::as_str)
                .unwrap_or_default();
            if !is_artwork_key(key) {
                Response::text(400, "text/plain; charset=utf-8", "invalid artwork key")
            } else if artwork.is_empty() || key != artwork_key(&artwork) {
                Response::text(404, "text/plain; charset=utf-8", "no artwork")
            } else {
                match artwork_response(&artwork) {
                    Ok(response) => response,
                    Err(error) => Response::text(
                        502,
                        "text/plain; charset=utf-8",
                        format!("artwork failed: {error}"),
                    ),
                }
            }
        }
        _ => not_found(),
    }
}

/// 表单类遥控路由：遥控命令、按键按住态、字幕与弹幕开关。
fn route_posts(
    request: &Request,
    commands: &Sender<Command>,
    actions: &Sender<Action>,
    status: &Mutex<Status>,
    keys: &Mutex<KeyState>,
) -> Response {
    match (request.method.as_str(), request.path.as_str()) {
        ("POST", "/remote") => remote_control(request, commands, status),
        ("POST", "/remote/key") => remote_key(request, commands, keys),
        ("POST", "/remote/subtitle") => {
            remote_media(request, actions, status, RemoteMedia::Subtitle)
        }
        ("POST", "/remote/danmaku") => remote_media(request, actions, status, RemoteMedia::Danmaku),
        _ => not_found(),
    }
}

/// 查询参数类遥控路由：码值、进度、音量、倍速、比例与轨道切换。
fn route_params(request: &Request, commands: &Sender<Command>) -> Response {
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/remote/key") => send_param(
            request,
            "code",
            |code| code.and_then(|code| Command::parse(code)),
            std::convert::identity,
            commands,
        ),
        ("GET", "/remote/seek") => send_param(
            request,
            "t",
            |value| {
                value
                    .and_then(|value| value.parse::<i64>().ok())
                    .filter(|value| *value >= 0)
            },
            Command::Seek,
            commands,
        ),
        ("GET", "/remote/volume") => send_param(
            request,
            "v",
            |value| {
                value
                    .and_then(|value| value.parse::<u8>().ok())
                    .filter(|value| *value <= 100)
            },
            Command::Volume,
            commands,
        ),
        ("GET", "/remote/speed") => send_param(
            request,
            "r",
            |value| {
                value
                    .and_then(|value| value.parse::<f32>().ok())
                    .filter(|value| (0.25..=4.0).contains(value))
            },
            |rate| Command::Speed((rate * 100.0).round() as u16),
            commands,
        ),
        ("GET", "/remote/subtitle") => {
            send_param(request, "on", bool_param, Command::Subtitle, commands)
        }
        ("GET", "/remote/danmaku") => {
            send_param(request, "on", bool_param, Command::Danmaku, commands)
        }
        ("GET", "/remote/repeat") => {
            send_param(request, "on", bool_param, Command::Repeat, commands)
        }
        ("GET", "/remote/subtitle-track") => enqueue(Command::NextSubtitle, commands),
        ("GET", "/remote/danmaku-track") => enqueue(Command::NextDanmaku, commands),
        ("GET", "/remote/scale") => send_param(
            request,
            "mode",
            |value| {
                value
                    .and_then(|value| value.parse::<u8>().ok())
                    .filter(|value| *value <= 2)
            },
            Command::Scale,
            commands,
        ),
        _ => not_found(),
    }
}

/// GET 路由族：先按只读信息类路径分派，其余交给参数类。
fn route_get(request: &Request, commands: &Sender<Command>, status: &Mutex<Status>) -> Response {
    match request.path.as_str() {
        "/remote" | "/remote/status" | "/media" | "/log/info" | "/remote/info"
        | "/remote/artwork" => route_info(request, status),
        _ => route_params(request, commands),
    }
}

/// 统一 404。
fn not_found() -> Response {
    Response::text(404, "text/plain; charset=utf-8", "not found")
}

/// TV 遥控按键松开超时；超时后按住状态自动失效。
const KEY_RELEASE_TIMEOUT: Duration = Duration::from_secs(5);

/// TV `/remote/key` 的按住状态机：同一时刻只允许一个按键按住。
#[derive(Debug, Default)]
struct KeyState {
    pressed: Option<PressedKey>,
}

#[derive(Debug)]
struct PressedKey {
    key: Command,
    id: String,
    at: std::time::Instant,
}

impl KeyState {
    fn expire(&mut self, now: std::time::Instant) {
        if self
            .pressed
            .as_ref()
            .is_some_and(|press| now.duration_since(press.at) >= KEY_RELEASE_TIMEOUT)
        {
            self.pressed = None;
        }
    }

    /// 返回 `holding`；`None` 对应 TV 的 409（当前按键不可用）。
    fn dispatch(&mut self, key: Command, action: &str, id: &str) -> Option<bool> {
        let now = std::time::Instant::now();
        self.expire(now);
        match action {
            "up" | "cancel" => {
                if self
                    .pressed
                    .as_ref()
                    .is_some_and(|press| press.key == key && press.id == id)
                {
                    self.pressed = None;
                }
                Some(self.pressed.as_ref().is_some_and(|press| press.id == id))
            }
            "repeat" => {
                let press = self.pressed.as_mut()?;
                if press.key != key || press.id != id {
                    return None;
                }
                press.at = now;
                Some(true)
            }
            "down" | "press" => {
                if self.pressed.is_some() {
                    return None;
                }
                if action == "press" {
                    return Some(false);
                }
                self.pressed = Some(PressedKey {
                    key,
                    id: id.to_owned(),
                    at: now,
                });
                Some(true)
            }
            _ => None,
        }
    }
}

/// TV 遥控键名 → 宿主命令。
fn tv_key_command(key: &str) -> Option<Command> {
    Some(match key {
        "up" => Command::Up,
        "down" => Command::Down,
        "left" => Command::Left,
        "right" => Command::Right,
        "ok" => Command::Enter,
        "back" => Command::Back,
        "menu" => Command::Menu,
        "0" => Command::Digit(0),
        "1" => Command::Digit(1),
        "2" => Command::Digit(2),
        "3" => Command::Digit(3),
        "4" => Command::Digit(4),
        "5" => Command::Digit(5),
        "6" => Command::Digit(6),
        "7" => Command::Digit(7),
        "8" => Command::Digit(8),
        "9" => Command::Digit(9),
        _ => return None,
    })
}

/// TV 校验按住键 `id` 为 1–64 位字母数字或连字符。
fn valid_key_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// `POST /remote`：TV 控制协议（表单 `type` + 32 位十六进制播放 `key`）。
fn remote_control(
    request: &Request,
    commands: &Sender<Command>,
    status: &Mutex<Status>,
) -> Response {
    if !same_origin(request) {
        return remote_text(403, "Same origin required");
    }
    let kind = request
        .query
        .get("type")
        .map(String::as_str)
        .unwrap_or_default();
    if !CONTROL_KINDS.contains(&kind) {
        return remote_text(400, "Invalid control");
    }
    let position = match control_position(request, kind) {
        Ok(position) => position,
        Err(response) => return response,
    };
    let speed = match control_speed(request, kind) {
        Ok(speed) => speed,
        Err(response) => return response,
    };
    let media_key = request
        .query
        .get("key")
        .map(String::as_str)
        .unwrap_or_default();
    if !is_artwork_key(media_key) {
        return remote_text(400, "Invalid playback key");
    }
    let snapshot = status
        .lock()
        .map(|status| status.clone())
        .unwrap_or_default();
    if !snapshot.has_media || snapshot.media_key.is_empty() || snapshot.media_key != media_key {
        return remote_json(409, &playback_json(&snapshot));
    }
    let command = match control_command_for(kind, position, speed, &snapshot) {
        Ok(command) => command,
        Err(response) => return response,
    };
    if snapshot.live && matches!(kind, "repeat_on" | "repeat_off") {
        return remote_json(409, &playback_json(&snapshot));
    }
    if commands.send(command).is_err() {
        return remote_text(503, "Playback unavailable");
    }
    remote_json(200, &playback_json(&snapshot))
}

/// `/remote` 允许的控制类型。
const CONTROL_KINDS: [&str; 9] = [
    "play",
    "pause",
    "stop",
    "prev",
    "next",
    "repeat_on",
    "repeat_off",
    "seek",
    "speed",
];

/// `seek` 的位置参数；其它类型恒为 0。
fn control_position(request: &Request, kind: &str) -> Result<i64, Response> {
    if kind != "seek" {
        return Ok(0);
    }
    match request
        .query
        .get("position")
        .and_then(|value| value.parse::<i64>().ok())
    {
        Some(position) if position >= 0 => Ok(position),
        _ => Err(remote_text(400, "Invalid seek position")),
    }
}

/// `speed` 的倍速参数；其它类型恒为 1.0。
fn control_speed(request: &Request, kind: &str) -> Result<f32, Response> {
    if kind != "speed" {
        return Ok(1.0);
    }
    match request
        .query
        .get("speed")
        .and_then(|value| value.parse::<f32>().ok())
    {
        Some(speed) if speed.is_finite() && (0.1..=5.0).contains(&speed) => Ok(speed),
        _ => Err(remote_text(400, "Invalid playback speed")),
    }
}

/// 把控制类型落到命令；直播时 `seek`/`speed` 一律 409。
fn control_command_for(
    kind: &str,
    position: i64,
    speed: f32,
    snapshot: &Status,
) -> Result<Command, Response> {
    let command = match kind {
        "play" => Command::Play,
        "pause" => Command::Pause,
        "stop" => Command::Stop,
        "prev" => Command::Previous,
        "next" => Command::Next,
        "repeat_on" => Command::Repeat(true),
        "repeat_off" => Command::Repeat(false),
        "seek" => {
            if snapshot.live || snapshot.duration <= 0.0 {
                return Err(remote_json(409, &playback_json(snapshot)));
            }
            Command::Seek(position)
        }
        "speed" => {
            if snapshot.live {
                return Err(remote_json(409, &playback_json(snapshot)));
            }
            Command::Speed((speed * 100.0).round() as u16)
        }
        _ => return Err(remote_text(400, "Invalid control")),
    };
    Ok(command)
}

/// `POST /remote/key`：TV 遥控按键（`key` + `action` + `id`）。
fn remote_key(request: &Request, commands: &Sender<Command>, keys: &Mutex<KeyState>) -> Response {
    if !same_origin(request) {
        return remote_text(403, "Same origin required");
    }
    let Some(key) = request.query.get("key").and_then(|key| tv_key_command(key)) else {
        return remote_text(400, "Invalid remote key");
    };
    let action = request.query.get("action").map_or("press", String::as_str);
    if !matches!(action, "press" | "down" | "repeat" | "up" | "cancel") {
        return remote_text(400, "Invalid remote key action");
    }
    let id = request.query.get("id").map_or("", String::as_str);
    if action != "press" && !valid_key_id(id) {
        return remote_text(400, "Invalid remote key action");
    }
    let mut state = match keys.lock() {
        Ok(state) => state,
        Err(_) => return remote_text(503, "Remote key unavailable"),
    };
    let Some(holding) = state.dispatch(key, action, id) else {
        return remote_text(409, "Remote key unavailable");
    };
    if matches!(action, "press" | "down" | "repeat") && commands.send(key).is_err() {
        if matches!(action, "down" | "repeat") {
            state.pressed = None;
        }
        return remote_text(503, "Remote key unavailable");
    }
    remote_json(200, &format!(r#"{{"accepted":true,"holding":{holding}}}"#))
}

/// TV `POST /remote/subtitle` 与 `POST /remote/danmaku` 的媒体类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RemoteMedia {
    Subtitle,
    Danmaku,
}

/// TV `POST /remote/{subtitle,danmaku}`：校验播放 key 后把路径交给宿主。
fn remote_media(
    request: &Request,
    actions: &Sender<Action>,
    status: &Mutex<Status>,
    kind: RemoteMedia,
) -> Response {
    if !same_origin(request) {
        return remote_text(403, "Same origin required");
    }
    let raw_path = request
        .query
        .get("path")
        .map(String::as_str)
        .unwrap_or_default();
    let Some(path) = remote_media_path(raw_path) else {
        return remote_text(400, "Invalid media path");
    };
    let media_key = request
        .query
        .get("key")
        .map(String::as_str)
        .unwrap_or_default();
    if !is_artwork_key(media_key) {
        return remote_text(400, "Invalid playback key");
    }
    let snapshot = status
        .lock()
        .map(|status| status.clone())
        .unwrap_or_default();
    if !snapshot.has_media || snapshot.media_key.is_empty() || snapshot.media_key != media_key {
        return remote_json(409, &playback_json(&snapshot));
    }
    if snapshot.live {
        return remote_text(409, "Playback unavailable");
    }
    let action = match kind {
        RemoteMedia::Subtitle => {
            if playable_url(&path) {
                Action::Refresh(Refresh::Subtitle(path))
            } else {
                Action::File(path)
            }
        }
        RemoteMedia::Danmaku => {
            if playable_url(&path) || path.starts_with("spider://") {
                Action::Refresh(Refresh::Danmaku(path))
            } else {
                return remote_text(400, "Invalid media path");
            }
        }
    };
    if actions.send(action).is_err() {
        return remote_text(503, "Playback unavailable");
    }
    remote_json(200, &playback_json(&snapshot))
}

/// TV 媒体路径：去空白后非空、≤4096 字符、无控制字符（本地文件名允许空格）。
fn remote_media_path(path: &str) -> Option<String> {
    let path = path.trim();
    (!path.is_empty() && path.chars().count() <= 4096 && !path.chars().any(char::is_control))
        .then(|| path.to_owned())
}

/// TV `/remote` 播放快照：无播放时只回 `{"active":false}`。
fn playback_json(status: &Status) -> String {
    if !status.has_media || status.media_key.is_empty() {
        return r#"{"active":false}"#.to_owned();
    }
    let position = (status.position.max(0.0) * 1000.0).round() as i64;
    let duration = (status.duration.max(0.0) * 1000.0).round() as i64;
    let state = if status.playing { 3 } else { 2 };
    let live = status.live;
    let (title, subtitle) = playback_title(status);
    format!(
        r#"{{"active":true,"title":{},"subtitle":{},"mediaKey":{},"artwork":{},"position":{},"duration":{},"state":{},"playWhenReady":{},"repeatOne":{},"live":{},"canNavigate":true,"canSeek":{},"canSetSpeed":{},"speed":{},"engine":"Rune","video":""}}"#,
        json(title),
        json(subtitle),
        json(&status.media_key),
        json(&artwork_ref(&status.artwork)),
        position,
        duration,
        state,
        status.playing,
        status.repeat_one,
        live,
        !live && duration > 0,
        !live,
        status.speed
    )
}

/// `Status.title` 是「片名 · 剧集」合并串；TV 协议拆回 title 与 subtitle。
fn playback_title(status: &Status) -> (&str, &str) {
    if status.artist.is_empty() || status.artist == status.title {
        (status.title.as_str(), "")
    } else {
        let suffix = format!(" · {}", status.artist);
        match status.title.strip_suffix(&suffix) {
            Some(title) => (title, status.artist.as_str()),
            None => (status.title.as_str(), status.artist.as_str()),
        }
    }
}

/// TV 协议 JSON 响应（带 `no-store`）。
fn remote_json(status: u16, body: &str) -> Response {
    let mut response = Response::text(status, "application/json; charset=utf-8", body);
    response
        .headers
        .insert("Cache-Control".to_owned(), "no-store".to_owned());
    response
}

/// TV 协议错误响应（纯文本 + `no-store`）。
fn remote_text(status: u16, text: &str) -> Response {
    let mut response = Response::text(status, "text/plain; charset=utf-8", text);
    response
        .headers
        .insert("Cache-Control".to_owned(), "no-store".to_owned());
    response
}

/// 状态 JSON：页面轮询与 WebSocket 推送共用同一份字段。
fn status_json(status: &Status) -> String {
    format!(
        r#"{{"title":{},"artist":{},"screen":{},"artwork":{},"url":{},"hasMedia":{},"playing":{},"position":{},"duration":{},"volume":{},"speed":{},"subtitle":{},"danmaku":{},"scale":{},"subtitleTrack":{},"danmakuTrack":{},"repeatOne":{}}}"#,
        json(&status.title),
        json(&status.artist),
        json(&status.screen),
        json(&artwork_ref(&status.artwork)),
        json(&status.url),
        status.has_media,
        status.playing,
        status.position,
        status.duration,
        status.volume,
        status.speed,
        status.subtitle,
        status.danmaku,
        status.scale,
        json(&status.subtitle_track),
        json(&status.danmaku_track),
        status.repeat_one
    )
}

/// WebSocket 推送间隔；页面连上后每秒收一帧状态，替代 2 秒轮询。
const WS_INTERVAL: Duration = Duration::from_secs(1);

/// `GET /remote/ws?k=<token>`：升级为 WebSocket 并持续推送状态 JSON。
fn websocket(
    request: Request,
    token: &str,
    enabled: &Arc<AtomicBool>,
    status: &Arc<Mutex<Status>>,
    pairing: Option<&Pairing>,
) -> Response {
    let authorized = request.query.get("k").map(String::as_str) == Some(token)
        || pairing.is_some_and(|pairing| pairing.touch(&request).is_some());
    if !authorized {
        return Response::text(403, "text/plain; charset=utf-8", "forbidden");
    }
    if !enabled.load(Ordering::Relaxed) {
        return Response::text(403, "text/plain; charset=utf-8", "disabled");
    }
    let enabled = Arc::clone(enabled);
    let status = Arc::clone(status);
    pholix_server::ws::accept(&request, move |mut stream| {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        while enabled.load(Ordering::Relaxed) {
            let snapshot = status
                .lock()
                .map(|status| status.clone())
                .unwrap_or_default();
            if pholix_server::ws::send_text(&mut stream, &status_json(&snapshot)).is_err() {
                break;
            }
            let deadline = std::time::Instant::now() + WS_INTERVAL;
            while std::time::Instant::now() < deadline {
                match pholix_server::ws::read_frame(&mut stream) {
                    Ok(pholix_server::ws::Frame::Close) => return,
                    Ok(pholix_server::ws::Frame::Ping(payload)) => {
                        let _ = pholix_server::ws::send_pong(&mut stream, &payload);
                    }
                    Ok(_) => {}
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {}
                    Err(_) => return,
                }
            }
        }
    })
}

/// `/media`：TV 客户端读取的播放快照；没有播放器时返回空对象。
fn media_json(status: &Mutex<Status>) -> Response {
    let status = status
        .lock()
        .map(|status| status.clone())
        .unwrap_or_default();
    if !status.has_media {
        return Response::text(200, "application/json", "{}");
    }
    let state = if status.playing { "playing" } else { "paused" };
    let body = format!(
        r#"{{"state":{},"speed":{},"duration":{},"position":{},"url":{},"title":{},"artist":{},"artwork":{}}}"#,
        json(state),
        status.speed,
        status.duration,
        status.position,
        json(&status.url),
        json(&status.title),
        json(&status.artist),
        json(&artwork_ref(&status.artwork))
    );
    Response::text(200, "application/json", body)
}

/// 截图等待宿主回传的上限（TV `Screenshot.java` 为 3 秒）。
const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(3);

/// `POST /remote/screenshot`：校验同源与 JSON 类型，向宿主请求一帧 PNG。
///
/// 同一时间只允许一个截图请求，并发请求回 503；超时或宿主断开也回 503。
fn screenshot(request: &Request, actions: &Sender<Action>, busy: &AtomicBool) -> Response {
    if request.method != "POST" {
        let mut response = Response::text(405, "text/plain; charset=utf-8", "POST required");
        response
            .headers
            .insert("Allow".to_owned(), "POST".to_owned());
        response
            .headers
            .insert("Cache-Control".to_owned(), "no-store".to_owned());
        return response;
    }
    if !same_origin(request) {
        return screenshot_error(403, "Same origin required");
    }
    let json = request.headers.get("content-type").is_some_and(|value| {
        value
            .split(';')
            .next()
            .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"))
    });
    if !json {
        return screenshot_error(415, "application/json required");
    }
    if busy
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return screenshot_error(503, "Screenshot capture busy");
    }
    let (reply, answer) = std::sync::mpsc::channel();
    let result = match actions.send(Action::Screenshot(ScreenshotRequest::new(reply))) {
        Ok(()) => answer.recv_timeout(SCREENSHOT_TIMEOUT),
        Err(_) => Err(RecvTimeoutError::Disconnected),
    };
    busy.store(false, Ordering::Release);
    match result {
        Ok(Ok(png)) => {
            let mut response = Response::bytes(200, "image/png", png);
            response
                .headers
                .insert("Cache-Control".to_owned(), "no-store".to_owned());
            response
        }
        Ok(Err(_)) => screenshot_error(500, "Screenshot capture failed"),
        Err(RecvTimeoutError::Timeout) => screenshot_error(503, "Screenshot capture timed out"),
        Err(RecvTimeoutError::Disconnected) => {
            screenshot_error(503, "Screenshot capture unavailable")
        }
    }
}

/// 截图错误响应：纯文本 + `Cache-Control: no-store`。
fn screenshot_error(status: u16, text: &str) -> Response {
    let mut response = Response::text(status, "text/plain; charset=utf-8", text);
    response
        .headers
        .insert("Cache-Control".to_owned(), "no-store".to_owned());
    response
}

/// 同源校验：`Origin` 缺省视为同源；有则要求 `http://<Host>`（默认端口 80 归一）。
fn same_origin(request: &Request) -> bool {
    let Some(origin) = request.headers.get("origin") else {
        return true;
    };
    let Some(host) = request.headers.get("host") else {
        return false;
    };
    let Some(authority) = origin.strip_prefix("http://") else {
        return false;
    };
    let origin = authority.trim_end_matches('/');
    let origin = origin.strip_suffix(":80").unwrap_or(origin);
    let host = host.trim();
    let host = host.strip_suffix(":80").unwrap_or(host);
    origin.eq_ignore_ascii_case(host)
}

/// `/action?do=control&type=…`：只支持播放控制；其余动作明确回 501。
fn action(request: &Request, commands: &Sender<Command>, actions: &Sender<Action>) -> Response {
    let job = request.query.get("do").map(String::as_str);
    if job == Some("sync") {
        return sync_action(request, actions);
    }
    if job != Some("control") {
        let action = job_action(request);
        return respond_action(actions, job, action);
    }
    match control_command(request) {
        Some(command) => match commands.send(command) {
            Ok(()) => ok_json(),
            Err(_) => unavailable_json(),
        },
        None => Response::text(400, "application/json", r#"{"ok":false}"#),
    }
}

/// `/action?do=` 的作业动作：`push`/`search`/`danmaku`/`refresh`/`setting`/`file`/`cast`。
fn job_action(request: &Request) -> Option<Action> {
    let job = request.query.get("do").map(String::as_str);
    match job {
        Some("push") => request
            .query
            .get("url")
            .map(|url| url.trim())
            .filter(|url| playable_url(url))
            .map(|url| Action::Push(url.to_owned())),
        Some("search") => request
            .query
            .get("word")
            .map(|word| word.trim())
            .filter(|word| !word.is_empty() && word.chars().count() <= 100)
            .map(|word| Action::Search(word.to_owned())),
        Some("danmaku") => request
            .query
            .get("text")
            .map(|text| text.trim())
            .filter(|text| {
                !text.is_empty()
                    && text.chars().count() <= 500
                    && !text.chars().any(char::is_control)
            })
            .map(|text| Action::Danmaku(text.to_owned())),
        Some("refresh") => refresh_action(request),
        Some("setting") => setting_action(request),
        Some("file") => request
            .query
            .get("path")
            .map(|path| path.trim())
            .filter(|path| {
                !path.is_empty()
                    && path.chars().count() <= 4096
                    && !path.chars().any(char::is_control)
            })
            .map(|path| Action::File(path.to_owned())),
        Some("cast") => cast_action(request),
        _ => None,
    }
}

/// 作业动作的响应：已投递 200，未知 job 501，已知 job 但参数不合法 400。
fn respond_action(actions: &Sender<Action>, job: Option<&str>, action: Option<Action>) -> Response {
    match action {
        Some(action) => match actions.send(action) {
            Ok(()) => ok_json(),
            Err(_) => unavailable_json(),
        },
        None if job.is_some_and(is_known_job) => {
            Response::text(400, "application/json", r#"{"ok":false}"#)
        }
        None => Response::text(
            501,
            "application/json",
            r#"{"ok":false,"error":"unsupported"}"#,
        ),
    }
}

/// `/action?do=` 认得的作业名。
fn is_known_job(job: &str) -> bool {
    matches!(
        job,
        "push" | "search" | "danmaku" | "refresh" | "setting" | "file" | "cast"
    )
}

/// `/action?do=control&type=` 的播放命令。
fn control_command(request: &Request) -> Option<Command> {
    match request.query.get("type").map(String::as_str) {
        Some("play") => Some(Command::Play),
        Some("pause") => Some(Command::Pause),
        Some("stop") => Some(Command::Stop),
        Some("prev") => Some(Command::Previous),
        Some("next") => Some(Command::Next),
        Some("replay") => Some(Command::Replay),
        Some("repeat") => Some(Command::ToggleRepeat),
        _ => None,
    }
}

/// 遥控命令已投递。
fn ok_json() -> Response {
    Response::text(200, "application/json", r#"{"ok":true}"#)
}

/// 遥控命令投递失败（宿主通道已关闭）。
fn unavailable_json() -> Response {
    Response::text(503, "application/json", r#"{"ok":false}"#)
}

/// `/action?do=refresh&type=…`：`home` 的 `siteKey` 可省略；弹幕/字幕必须带非空 `path`。
fn refresh_action(request: &Request) -> Option<Action> {
    let refresh = match request.query.get("type").map(String::as_str)? {
        "home" => {
            let key = request.query.get("siteKey").map_or("", |key| key.trim());
            if key.chars().count() > 100 || key.chars().any(char::is_control) {
                return None;
            }
            Refresh::Home(key.to_owned())
        }
        "live" => Refresh::Live,
        "detail" => Refresh::Detail,
        "player" => Refresh::Player,
        "category" => Refresh::Category,
        "danmaku" => Refresh::Danmaku(media_path(request.query.get("path")?)?),
        "subtitle" => Refresh::Subtitle(media_path(request.query.get("path")?)?),
        _ => return None,
    };
    Some(Action::Refresh(refresh))
}

/// `/action?do=sync&type=<history|keep>&mode=<0|1|2>&force=true&device=&targets=…`。
///
/// mode 2 只发送本机数据到 `device`；mode 0 带 `device` 时先发送再接收；mode 0/1 接收
/// `targets`。成功回 `OK`，兼容 TV 发送端对响应正文的校验。
fn sync_action(request: &Request, actions: &Sender<Action>) -> Response {
    let kind = match request.query.get("type").map(String::as_str) {
        Some("history") => SyncKind::History,
        Some("keep") => SyncKind::Keep,
        _ => return Response::text(400, "text/plain; charset=utf-8", "invalid sync"),
    };
    let mode = request.query.get("mode").map_or("0", String::as_str);
    if !matches!(mode, "0" | "1" | "2") {
        return Response::text(400, "text/plain; charset=utf-8", "invalid sync");
    }
    let force = request.query.get("force").map(String::as_str) == Some("true");
    if mode == "2" || (mode == "0" && request.query.contains_key("device")) {
        let Some(device) = sync_device(request) else {
            return Response::text(400, "text/plain; charset=utf-8", "invalid sync");
        };
        if actions
            .send(Action::SyncSend {
                kind,
                force,
                device,
            })
            .is_err()
        {
            return Response::text(503, "text/plain; charset=utf-8", "busy");
        }
        if mode == "2" {
            return Response::text(200, "text/plain; charset=utf-8", "OK");
        }
    }
    let targets = request
        .query
        .get("targets")
        .map(|targets| targets.trim())
        .filter(|targets| !targets.is_empty() && targets.len() <= 4 * 1024 * 1024);
    let Some(targets) = targets else {
        return Response::text(400, "text/plain; charset=utf-8", "invalid sync");
    };
    match actions.send(Action::Sync {
        kind,
        force,
        targets: targets.to_owned(),
    }) {
        Ok(()) => Response::text(200, "text/plain; charset=utf-8", "OK"),
        Err(_) => Response::text(503, "text/plain; charset=utf-8", "busy"),
    }
}

/// 同步目标设备：TV `Device` JSON 的 `ip` 必须是 http(s) 基址。
fn sync_device(request: &Request) -> Option<String> {
    let raw = request.query.get("device")?.trim();
    if raw.is_empty() || raw.len() > 16 * 1024 {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let ip = value.get("ip")?.as_str()?.trim();
    let lower = ip.to_ascii_lowercase();
    if ip.len() > 2048
        || ip.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        || !(lower.starts_with("http://") || lower.starts_with("https://"))
    {
        return None;
    }
    Some(ip.trim_end_matches('/').to_owned())
}

/// `/action?do=cast&history=&device=&config=`：`history` 必填（≤256 KiB），`device` ≤16 KiB，`config` 只校验大小（≤2 MiB）。
fn cast_action(request: &Request) -> Option<Action> {
    let history = request.query.get("history")?.trim();
    if history.is_empty() || history.len() > 256 * 1024 {
        return None;
    }
    let device = request
        .query
        .get("device")
        .map_or("", |device| device.trim());
    let config = request
        .query
        .get("config")
        .map_or("", |config| config.trim());
    if device.len() > 16 * 1024 || config.len() > 2 * 1024 * 1024 {
        return None;
    }
    Some(Action::Cast {
        history: history.to_owned(),
        device: device.to_owned(),
    })
}

/// `/action?do=setting&name=&text=`：服务名必填，密钥文本非空且无控制字符。
fn setting_action(request: &Request) -> Option<Action> {
    let name = request.query.get("name").map_or("", |name| name.trim());
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return None;
    }
    let text = request.query.get("text").map(|text| text.trim())?;
    if text.is_empty() || text.chars().count() > 4096 || text.chars().any(char::is_control) {
        return None;
    }
    Some(Action::Setting {
        name: name.to_owned(),
        text: text.to_owned(),
    })
}

/// 刷新载荷里的地址：去空白后非空、无空白/控制字符且 ≤4096 字节。
fn media_path(path: &str) -> Option<String> {
    let path = path.trim();
    (!path.is_empty()
        && path.len() <= 4096
        && !path.chars().any(|ch| ch.is_whitespace() || ch.is_control()))
    .then(|| path.to_owned())
}

/// `push` 只接受可直接播放的 HTTP(S) 地址，避免遥控端把本机文件路径塞进播放器。
fn playable_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    url.len() <= 4096
        && !url.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        && (lower.starts_with("http://") || lower.starts_with("https://"))
}

/// 状态 JSON 里的海报字段：与 TV 一样下发 `/remote/artwork?key=<md5>`，
/// 避免内嵌 data URI（可达 8 MiB）随每 2 秒轮询反复传输。
fn artwork_ref(artwork: &str) -> String {
    if artwork.is_empty() {
        String::new()
    } else {
        format!("/remote/artwork?key={}", artwork_key(artwork))
    }
}

/// 海报地址的小写十六进制 MD5；TV 用同一算法做 `/remote/artwork?key=`。
fn artwork_key(artwork: &str) -> String {
    use md5::{Digest as _, Md5};
    let digest = Md5::digest(artwork.as_bytes());
    let mut text = String::with_capacity(32);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// TV 校验 `key` 为 32 位小写十六进制。
fn is_artwork_key(key: &str) -> bool {
    key.len() == 32
        && key
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

/// 海报字节：内嵌 data URI 直接解码；远程地址由局域网服务代理取回
/// （浏览器直连图床常被 Referer/CORS 挡住）。
fn artwork_response(url: &str) -> Result<Response, String> {
    if pholix_core::data_uri::is_data_uri(url.trim()) {
        let image = pholix_core::data_uri::decode_image(url)
            .ok_or_else(|| "invalid data uri".to_owned())?;
        let mut headers = std::collections::BTreeMap::new();
        headers.insert("Cache-Control".to_owned(), "no-store".to_owned());
        return Ok(Response {
            status: 200,
            content_type: image.mime,
            headers,
            body: image.bytes,
            file: None,
            upgrade: None,
        });
    }
    fetch_artwork(url)
}

#[cfg(not(target_arch = "wasm32"))]
fn fetch_artwork(url: &str) -> Result<Response, String> {
    const LIMIT: usize = 8 * 1024 * 1024;
    let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| error.to_string())?;
    let response = client
        .execute(&pholix_net::http::Request::new(url))
        .map_err(|error| error.to_string())?;
    if !response.is_success() {
        return Err(format!("HTTP {}", response.status));
    }
    if response.body.len() > LIMIT {
        return Err("artwork too large".to_owned());
    }
    let content_type = response
        .header("content-type")
        .and_then(|value| value.split(';').next())
        .map(str::trim)
        .filter(|value| value.starts_with("image/"))
        .unwrap_or("image/jpeg");
    let mut headers = std::collections::BTreeMap::new();
    headers.insert("Cache-Control".to_owned(), "no-store".to_owned());
    Ok(Response {
        status: 200,
        content_type: content_type.to_owned(),
        headers,
        body: response.body,
        file: None,
        upgrade: None,
    })
}

#[cfg(target_arch = "wasm32")]
fn fetch_artwork(_url: &str) -> Result<Response, String> {
    Err("not supported".to_owned())
}

fn bool_param(value: Option<&String>) -> Option<bool> {
    match value.map(String::as_str) {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

fn lan_ip() -> Option<IpAddr> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect(("8.8.8.8", 80)).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

/// 只够 `Status` 字段使用的 JSON 字符串转义。
fn json(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch < ' ' => out.push(' '),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn page(token: &str) -> Response {
    let token = token.replace(['"', '<', '>', '&'], "");
    let html = PAGE.replace("__TOKEN__", &token);
    Response::text(200, "text/html; charset=utf-8", html)
}

fn pair_page() -> Response {
    Response::text(200, "text/html; charset=utf-8", PAIR_PAGE)
}

/// `POST /pair`：校验配对码并下发会话 Cookie。
fn pair(request: &Request, pairing: &Pairing, enabled: &AtomicBool) -> Response {
    if !enabled.load(Ordering::Relaxed) {
        return Response::text(403, "text/plain; charset=utf-8", "disabled");
    }
    let form = request.headers.get("content-type").is_some_and(|value| {
        value
            .to_ascii_lowercase()
            .starts_with("application/x-www-form-urlencoded")
    });
    if !form {
        return Response::text(400, "text/plain; charset=utf-8", "Invalid form");
    }
    let code = pholix_server::parse_form(&request.body)
        .into_iter()
        .find(|(name, _)| name == "code")
        .map_or(String::new(), |(_, value)| value);
    match pairing.pair(&code) {
        Ok(session) => {
            let mut response = Response::text(303, "text/plain; charset=utf-8", "");
            response
                .headers
                .insert("Location".to_owned(), "/".to_owned());
            response.headers.insert(
                "Set-Cookie".to_owned(),
                format!(
                    "{SESSION_COOKIE}={session}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}",
                    SESSION_TTL.as_secs()
                ),
            );
            response
        }
        Err(PairError::Invalid) => Response::text(403, "text/plain; charset=utf-8", "配对码错误"),
        Err(PairError::Locked) => {
            Response::text(429, "text/plain; charset=utf-8", "尝试次数过多，请稍后再试")
        }
    }
}

const PAIR_PAGE: &str = r##"<!doctype html>
<html lang="zh"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Pholix 遥控配对</title>
<style>
:root{color-scheme:dark}*{box-sizing:border-box}
body{margin:0;background:#111;color:#eee;font:16px/1.5 system-ui,sans-serif;display:flex;flex-direction:column;align-items:center;justify-content:center;min-height:100vh;padding:24px}
h1{margin:0 0 8px;font-size:20px}
p{margin:0 0 20px;color:#9a9a9a;font-size:14px;text-align:center}
form{display:flex;gap:8px;width:100%;max-width:360px}
input{flex:1;min-width:0;min-height:52px;border:0;border-radius:12px;background:#262626;color:#eee;font-size:22px;text-align:center;letter-spacing:8px;padding:0 10px}
button{border:0;border-radius:12px;background:#345;color:#eee;font-size:16px;padding:0 18px;min-height:52px}
</style></head>
<body>
<h1>Pholix 遥控</h1>
<p>输入电视上显示的 6 位配对码</p>
<form method="post" action="/pair">
<input name="code" inputmode="numeric" pattern="[0-9]{6}" maxlength="6" autocomplete="off" required autofocus aria-label="配对码">
<button type="submit">配对</button>
</form>
</body></html>
"##;

const PAGE: &str = r##"<!doctype html>
<html lang="zh"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,user-scalable=no">
<title>Pholix 遥控</title>
<style>
:root{color-scheme:dark}*{box-sizing:border-box}
body{margin:0;background:#111;color:#eee;font:16px/1.4 system-ui,sans-serif;display:flex;flex-direction:column;min-height:100vh}
header{padding:12px 16px;background:#1b1b1b;display:flex;gap:12px;align-items:center}
h1{margin:0;font-size:16px;font-weight:600}
#art{width:48px;height:64px;object-fit:cover;border-radius:6px;background:#262626;flex:none}
#art[hidden]{display:none}
#meta{margin-top:4px;color:#9a9a9a;font-size:13px;word-break:break-all}
main{flex:1;display:grid;grid-template-columns:repeat(3,1fr);gap:10px;padding:16px;max-width:560px;width:100%;margin:0 auto}
button{border:0;border-radius:14px;background:#262626;color:#eee;font-size:18px;min-height:64px;touch-action:manipulation}
button:active{background:#333}
.wide{grid-column:span 3}.half{grid-column:span 1}
.play{background:#345;font-weight:600}
#bar{height:6px;background:#262626;border-radius:3px;overflow:hidden;margin:0 16px 8px}
#bar i{display:block;height:100%;width:0;background:#5a8}
#seek,#volume,#speed{width:calc(100% - 32px);margin:0 16px 10px;accent-color:#5a8}
#volume{margin-bottom:4px}
#seek:disabled{opacity:.35}
#send{grid-column:span 3;display:flex;gap:8px}
#send select,#send input{min-width:0;min-height:48px;border:0;border-radius:12px;background:#262626;color:#eee;font-size:16px;padding:0 10px}
#send input{flex:1}
#send button{min-height:48px;padding:0 16px;font-size:16px}
#more{grid-column:span 3;background:#1b1b1b;border-radius:12px;padding:10px 12px}
#more summary{cursor:pointer;color:#ccc;font-size:15px}
#more form{display:flex;flex-wrap:wrap;gap:8px;margin-top:10px}
#more select,#more input{flex:1 1 120px;min-width:0;min-height:44px;border:0;border-radius:12px;background:#262626;color:#eee;font-size:15px;padding:0 10px}
#more button{flex:none;min-height:44px;padding:0 14px;font-size:15px}
#logs{margin:0 16px 16px;padding:10px;background:#1b1b1b;border-radius:10px;max-height:240px;overflow:auto;font:12px/1.45 ui-monospace,SFMono-Regular,Menlo,monospace;color:#bbb;white-space:pre-wrap;word-break:break-all}
#shot{grid-column:span 3;width:100%;border-radius:10px;background:#1b1b1b}
#shot[hidden]{display:none}
#logs[hidden]{display:none}
</style></head>
<body>
<header><img id="art" alt="" hidden><div><h1>Pholix 遥控</h1><div id="meta">未连接</div></div></header>
<div id="bar"><i></i></div>
<input id="volume" type="range" min="0" max="100" value="100" step="1" aria-label="音量">
<input id="speed" type="range" min="0.25" max="4" value="1" step="0.25" aria-label="倍速">
<input id="seek" type="range" min="0" max="1" value="0" step="1" aria-label="播放进度" disabled>
<main>
<button onclick="k('back')">返回</button>
<button onclick="k('up')">↑</button>
<button onclick="k('enter')">确定</button>
<button onclick="k('left')">←</button>
<button onclick="k('play')" class="play">播放/暂停</button>
<button onclick="k('right')">→</button>
<button onclick="k('prev')">上一集</button>
<button onclick="k('down')">↓</button>
<button onclick="k('next')">下一集</button>
<button onclick="k('rew')">后退 10 秒</button>
<button onclick="k('fwd')">前进 10 秒</button>
<button id="subtitle" onclick="toggle('subtitle')">字幕</button>
<button id="danmaku" onclick="toggle('danmaku')">弹幕</button>
<button id="scale" onclick="toggle('scale')">画面</button>
<button id="subtitles" onclick="track('subtitle')">字幕轨</button>
<button id="danmakus" onclick="track('danmaku')">弹幕源</button>
<button id="repeat" onclick="toggle('repeat')">循环：关</button>
<button onclick="shot()">截图</button>
<form id="send" onsubmit="sendDanmaku(event)">
<select id="dm_mode" aria-label="弹幕模式"><option value="1">滚动</option><option value="5">顶部</option><option value="4">底部</option><option value="6">反向</option></select>
<select id="dm_size" aria-label="弹幕大小"><option value="18">小</option><option value="25" selected>中</option><option value="36">大</option></select>
<input id="dm_text" type="text" maxlength="100" placeholder="发送弹幕" aria-label="弹幕内容">
<button type="submit">发送</button>
</form>
<details id="more">
<summary>更多操作</summary>
<form id="search-form" onsubmit="sendSearch(event)"><input id="search_word" type="text" maxlength="100" placeholder="搜索片名" aria-label="搜索关键词"><button type="submit">搜索</button></form>
<form id="push-form" onsubmit="sendPush(event)"><input id="push_url" type="url" placeholder="https://... 推送播放" aria-label="推送地址"><button type="submit">推送</button></form>
<form id="refresh-form" onsubmit="sendRefresh(event)"><select id="refresh_type" aria-label="刷新目标"><option value="home">首页</option><option value="category">分类</option><option value="detail">详情</option><option value="player">播放</option><option value="live">直播</option></select><button type="submit">刷新</button></form>
<form id="key-form" onsubmit="sendSetting(event)"><select id="key_name" aria-label="字幕站"><option value="subdl">SubDL</option><option value="opensubtitles">OpenSubtitles</option><option value="subsource">SubSource</option><option value="assrt">ASSRT</option></select><input id="key_text" type="text" maxlength="4096" placeholder="字幕站密钥" aria-label="密钥"><button type="submit">保存</button></form>
<form id="file-form" onsubmit="sendFile(event)"><input id="file_path" type="text" maxlength="4096" placeholder="本机字幕路径" aria-label="字幕路径"><button type="submit">载入</button></form>
</details>
</main>
<img id="shot" alt="截图" hidden>
<pre id="logs" hidden aria-label="日志"></pre>
<script>
const K="__TOKEN__";
function api(path,params){const q=new URLSearchParams(params||{});if(K)q.set("k",K);const s=q.toString();return path+(s?"?"+s:"")}
const meta=document.getElementById("meta"),bar=document.querySelector("#bar i"),art=document.getElementById("art"),seek=document.getElementById("seek"),volume=document.getElementById("volume"),speed=document.getElementById("speed");
const subtitle=document.getElementById("subtitle"),danmaku=document.getElementById("danmaku"),scale=document.getElementById("scale");
const subtitles=document.getElementById("subtitles"),danmakus=document.getElementById("danmakus"),repeat=document.getElementById("repeat"),logs=document.getElementById("logs");
let dragging=false,draggingVolume=false,draggingSpeed=false,last={subtitle:true,danmaku:true,scale:0,repeat:false};
art.onerror=()=>{art.hidden=true};
seek.oninput=()=>{dragging=true};
seek.onchange=()=>{dragging=false;fetch(api("/remote/seek",{t:Math.floor(Number(seek.value)*1000)}),{cache:"no-store"}).then(poll)};
volume.oninput=()=>{draggingVolume=true};
volume.onchange=()=>{draggingVolume=false;fetch(api("/remote/volume",{v:Math.round(Number(volume.value))}),{cache:"no-store"}).then(poll)};
speed.oninput=()=>{draggingSpeed=true};
speed.onchange=()=>{draggingSpeed=false;fetch(api("/remote/speed",{r:Number(speed.value)}),{cache:"no-store"}).then(poll)};
function fmt(n){if(!isFinite(n)||n<=0)return "0:00";n=Math.floor(n);const m=Math.floor(n/60),s=n%60;return m+":"+String(s).padStart(2,"0")}
function k(c){fetch(api("/remote/key",{code:c}),{cache:"no-store"}).then(poll)}
function track(what){fetch(api("/remote/"+what+"-track"),{cache:"no-store"}).then(poll)}
function toggle(what){
  const p=what==="scale"?{mode:(last.scale+1)%3}:{on:last[what]?0:1};
  fetch(api("/remote/"+what,p),{cache:"no-store"}).then(poll)
}
async function act(params){const r=await fetch(api("/action",params),{cache:"no-store"});return r.ok}
async function sendDanmaku(e){
  e.preventDefault();
  const input=document.getElementById("dm_text"),text=input.value.trim();
  if(!text)return;
  const mode=document.getElementById("dm_mode").value,size=document.getElementById("dm_size").value;
  const payload="[0.0,"+mode+","+size+",16777215]"+text;
  if(await act({do:"danmaku",text:payload})){input.value="";pollLogs()}
}
async function sendSearch(e){e.preventDefault();const i=document.getElementById("search_word"),word=i.value.trim();if(word&&await act({do:"search",word}))i.value=""}
async function sendPush(e){e.preventDefault();const i=document.getElementById("push_url"),url=i.value.trim();if(url&&await act({do:"push",url}))i.value=""}
async function sendRefresh(e){e.preventDefault();const type=document.getElementById("refresh_type").value;if(await act({do:"refresh",type}))pollLogs()}
async function sendSetting(e){e.preventDefault();const name=document.getElementById("key_name").value,i=document.getElementById("key_text"),text=i.value.trim();if(text&&await act({do:"setting",name,text})){i.value="";pollLogs()}}
async function sendFile(e){e.preventDefault();const i=document.getElementById("file_path"),path=i.value.trim();if(path&&await act({do:"file",path})){i.value="";pollLogs()}}
async function shot(){
  const r=await fetch(api("/remote/screenshot"),{method:"POST",headers:{"Content-Type":"application/json"},body:"{}",cache:"no-store"});
  if(!r.ok){meta.textContent="截图失败："+(await r.text());return}
  const img=document.getElementById("shot"),blob=await r.blob();
  if(img.dataset.url)URL.revokeObjectURL(img.dataset.url);
  const url=URL.createObjectURL(blob);img.dataset.url=url;img.src=url;img.hidden=false;
}
function render(s){
  meta.textContent=[s.title||s.screen,s.playing?"播放中":"暂停",fmt(s.position)+" / "+fmt(s.duration)].join(" · ");
  if(s.artwork){const src=s.artwork+(K?"&k="+encodeURIComponent(K):"");if(art.getAttribute("src")!==src){art.src=src}art.hidden=false}else{art.hidden=true;art.removeAttribute("src")}
  bar.style.width=(s.duration>0?Math.min(100,s.position/s.duration*100):0)+"%";
  const total=Math.max(1,Math.floor(s.duration||0));
  if(!dragging){if(seek.max!==String(total))seek.max=String(total);seek.value=String(Math.min(total,Math.max(0,Math.floor(s.position||0))));}
  seek.disabled=!(s.duration>0);
  if(!draggingVolume)volume.value=String(Math.min(100,Math.max(0,Math.round(s.volume||0))));
  if(!draggingSpeed)speed.value=String(Math.min(4,Math.max(0.25,s.speed||1)));
  last={subtitle:!!s.subtitle,danmaku:!!s.danmaku,scale:Number(s.scale)||0,repeat:!!s.repeatOne};
  subtitle.textContent="字幕："+(last.subtitle?"开":"关");
  danmaku.textContent="弹幕："+(last.danmaku?"开":"关");
  repeat.textContent="循环："+(last.repeat?"开":"关");
  scale.textContent="画面："+["适应","拉伸","裁切"][last.scale];
  subtitles.textContent=s.subtitleTrack||"字幕轨";
  danmakus.textContent=s.danmakuTrack||"弹幕源";
}
let live=false;
async function poll(){if(live)return;try{
  const r=await fetch(api("/remote/status"),{cache:"no-store"});
  if(!r.ok){meta.textContent=r.status===403?"遥控已关闭":"连接失败";return}
  render(await r.json());
}catch(e){meta.textContent="连接失败"}}
function connect(){try{
  const ws=new WebSocket((location.protocol==="https:"?"wss://":"ws://")+location.host+api("/remote/ws"));
  ws.onopen=()=>{live=true};
  ws.onmessage=e=>{try{render(JSON.parse(e.data))}catch{}};
  ws.onerror=()=>{try{ws.close()}catch{}};
  ws.onclose=()=>{live=false;setTimeout(connect,2000)};
}catch{}}
async function pollLogs(){try{
  const r=await fetch(api("/log/info"),{cache:"no-store"});
  if(!r.ok){logs.hidden=true;return}
  const data=await r.json(),lines=Array.isArray(data.lines)?data.lines:[];
  logs.textContent=lines.slice(-80).join("\n");
  logs.hidden=lines.length===0;
  logs.scrollTop=logs.scrollHeight;
}catch(e){logs.hidden=true}}
poll();pollLogs();connect();setInterval(poll,2000);setInterval(pollLogs,5000);
</script>
</body></html>
"##;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use std::collections::BTreeMap;

    fn request(path: &str, query: &[(&str, &str)]) -> Request {
        Request {
            method: "GET".to_owned(),
            path: path.to_owned(),
            query: query
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect::<BTreeMap<_, _>>(),
            headers: BTreeMap::new(),
            body: Vec::new(),
            remote: None,
        }
    }

    fn form_request(path: &str, fields: &[(&str, &str)]) -> Request {
        let mut request = request(path, &[]);
        request.method = "POST".to_owned();
        request.headers.insert(
            "content-type".to_owned(),
            "application/x-www-form-urlencoded; charset=UTF-8".to_owned(),
        );
        request.body = fields
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join("&")
            .into_bytes();
        request
    }

    #[test]
    fn artwork_is_proxied_with_the_upstream_content_type() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 1024];
            let _ = stream.read(&mut buffer);
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: image/png; charset=binary\r\nContent-Length: 3\r\n\r\nabc",
                )
                .unwrap();
        });
        let (tx, _rx) = std::sync::mpsc::channel();
        let artwork = format!("http://{addr}/poster.png");
        let key = artwork_key(&artwork);
        let status = Mutex::new(Status {
            artwork,
            ..Status::default()
        });
        let enabled = AtomicBool::new(true);
        let response = handle(
            &request("/remote/artwork", &[("k", "t"), ("key", &key)]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        server.join().unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.content_type, "image/png");
        assert_eq!(response.body, b"abc");

        status.lock().unwrap().artwork.clear();
        let response = handle(
            &request("/remote/artwork", &[("k", "t"), ("key", &key)]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        assert_eq!(response.status, 404);
    }

    #[test]
    fn inline_data_uri_artwork_is_served_and_status_hides_the_payload() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let artwork = "data:image/png;base64,YWJj";
        let key = artwork_key(artwork);
        assert_eq!(artwork_key("abc"), "900150983cd24fb0d6963f7d28e17f72");
        let status = Mutex::new(Status {
            artwork: artwork.to_owned(),
            has_media: true,
            ..Status::default()
        });
        let enabled = AtomicBool::new(true);
        let response = handle(
            &request("/remote/artwork", &[("k", "t"), ("key", &key)]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        assert_eq!(response.status, 200);
        assert_eq!(response.content_type, "image/png");
        assert_eq!(response.body, b"abc");
        assert_eq!(
            response.headers.get("Cache-Control").map(String::as_str),
            Some("no-store")
        );

        let bad_key = "0".repeat(32);
        assert_eq!(
            handle(
                &request("/remote/artwork", &[("k", "t"), ("key", &bad_key)]),
                "t",
                &enabled,
                &tx,
                &status
            )
            .status,
            404
        );
        assert_eq!(
            handle(
                &request("/remote/artwork", &[("k", "t"), ("key", "bad")]),
                "t",
                &enabled,
                &tx,
                &status
            )
            .status,
            400
        );

        let expected = format!(r#""artwork":"/remote/artwork?key={key}""#);
        let status_body = String::from_utf8(
            handle(
                &request("/remote/status", &[("k", "t")]),
                "t",
                &enabled,
                &tx,
                &status,
            )
            .body,
        )
        .unwrap();
        assert!(status_body.contains(&expected), "{status_body}");
        assert!(!status_body.contains("base64"));
        let media_body = String::from_utf8(
            handle(
                &request("/media", &[("k", "t")]),
                "t",
                &enabled,
                &tx,
                &status,
            )
            .body,
        )
        .unwrap();
        assert!(media_body.contains(&expected), "{media_body}");
        assert!(!media_body.contains("base64"));

        let broken = "data:image/png;base64,@@@";
        let broken_key = artwork_key(broken);
        status.lock().unwrap().artwork = broken.to_owned();
        let response = handle(
            &request("/remote/artwork", &[("k", "t"), ("key", &broken_key)]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        assert_eq!(response.status, 502);
        assert!(
            String::from_utf8(response.body)
                .unwrap()
                .contains("invalid data uri")
        );
    }

    #[test]
    fn commands_require_the_token_and_the_enabled_switch() {
        let (tx, rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        assert_eq!(
            handle(
                &request("/remote/key", &[("k", "t"), ("code", "up")]),
                "t",
                &enabled,
                &tx,
                &status
            )
            .status,
            200
        );
        assert_eq!(rx.try_recv().unwrap(), Command::Up);
        assert_eq!(
            handle(
                &request("/remote/key", &[("k", "x"), ("code", "up")]),
                "t",
                &enabled,
                &tx,
                &status
            )
            .status,
            403
        );
        enabled.store(false, Ordering::Relaxed);
        assert_eq!(
            handle(
                &request("/remote/key", &[("k", "t"), ("code", "up")]),
                "t",
                &enabled,
                &tx,
                &status
            )
            .status,
            403
        );
        enabled.store(true, Ordering::Relaxed);
        assert_eq!(
            handle(
                &request("/remote/key", &[("k", "t"), ("code", "nope")]),
                "t",
                &enabled,
                &tx,
                &status
            )
            .status,
            400
        );
    }

    #[test]
    fn seek_endpoint_sends_absolute_milliseconds() {
        let (tx, rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        let response = handle(
            &request("/remote/seek", &[("k", "t"), ("t", "61500")]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        assert_eq!(response.status, 200);
        assert_eq!(rx.try_recv().unwrap(), Command::Seek(61_500));
        for bad in ["", "-1", "abc"] {
            assert_eq!(
                handle(
                    &request("/remote/seek", &[("k", "t"), ("t", bad)]),
                    "t",
                    &enabled,
                    &tx,
                    &status
                )
                .status,
                400,
                "非法位置 {bad:?} 必须拒绝"
            );
        }
        assert_eq!(
            handle(
                &request("/remote/seek", &[("k", "x"), ("t", "1000")]),
                "t",
                &enabled,
                &tx,
                &status
            )
            .status,
            403
        );
    }

    #[test]
    fn status_json_escapes_text_and_reports_playback() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status {
            title: "片名 \"A\"\n".to_owned(),
            artist: "第1集".to_owned(),
            screen: "Player".to_owned(),
            artwork: "https://img/p.jpg".to_owned(),
            url: "https://example.com/1.m3u8".to_owned(),
            has_media: true,
            playing: true,
            position: 61.0,
            duration: 120.0,
            volume: 80.0,
            speed: 1.5,
            subtitle: true,
            danmaku: true,
            repeat_one: true,
            scale: 2,
            subtitle_track: "字幕轨 1/2".to_owned(),
            danmaku_track: String::new(),
            logs: Vec::new(),
            media_key: String::new(),
            live: false,
        });
        let enabled = AtomicBool::new(true);
        let response = handle(
            &request("/remote/status", &[("k", "t")]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        assert_eq!(response.status, 200);
        let body = String::from_utf8(response.body).unwrap();
        let expected = r#"{"title":"片名 \"A\"\n","artist":"第1集","screen":"Player","artwork":"ARTWORK","url":"https://example.com/1.m3u8","hasMedia":true,"playing":true,"position":61,"duration":120,"volume":80,"speed":1.5,"subtitle":true,"danmaku":true,"scale":2,"subtitleTrack":"字幕轨 1/2","danmakuTrack":"","repeatOne":true}"#
            .replace("ARTWORK", &artwork_ref("https://img/p.jpg"));
        assert_eq!(body, expected);
    }

    #[test]
    fn log_info_returns_escaped_lines_and_requires_the_token() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status {
            logs: vec!["播放：片名".to_owned(), "错误：\"引号\"".to_owned()],
            ..Status::default()
        });
        let enabled = AtomicBool::new(true);
        let response = handle(
            &request("/log/info", &[("k", "t")]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        assert_eq!(response.status, 200);
        assert_eq!(
            String::from_utf8(response.body).unwrap(),
            r#"{"lines":["播放：片名","错误：\"引号\""]}"#
        );
        let denied = handle(
            &request("/log/info", &[("k", "wrong")]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        assert_eq!(denied.status, 403);
        enabled.store(false, Ordering::Relaxed);
        let disabled = handle(
            &request("/log/info", &[("k", "t")]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        assert_eq!(disabled.status, 403);
    }

    #[test]
    fn remote_info_reports_the_product_and_host() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        let response = handle(
            &request("/remote/info", &[("k", "t")]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        assert_eq!(response.status, 200);
        assert_eq!(
            String::from_utf8(response.body).unwrap(),
            format!(
                r#"{{"name":"Pholix","version":"{}","device":"{} {}","os":"{}","arch":"{}","buildType":"{}"}}"#,
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                std::env::consts::OS,
                std::env::consts::ARCH,
                if cfg!(debug_assertions) {
                    "debug"
                } else {
                    "release"
                }
            )
        );
    }

    #[test]
    fn toggle_endpoints_validate_their_values() {
        let (tx, rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        for (path, value, expected) in [
            ("subtitle", "1", Command::Subtitle(true)),
            ("subtitle", "0", Command::Subtitle(false)),
            ("danmaku", "1", Command::Danmaku(true)),
            ("repeat", "1", Command::Repeat(true)),
            ("repeat", "0", Command::Repeat(false)),
            ("scale", "2", Command::Scale(2)),
        ] {
            let key = if path == "scale" { "mode" } else { "on" };
            assert_eq!(
                handle(
                    &request(&format!("/remote/{path}"), &[("k", "t"), (key, value)]),
                    "t",
                    &enabled,
                    &tx,
                    &status
                )
                .status,
                200
            );
            assert_eq!(rx.try_recv().unwrap(), expected);
        }
        for (path, key, value) in [
            ("subtitle", "on", "yes"),
            ("danmaku", "on", "2"),
            ("repeat", "on", "2"),
            ("scale", "mode", "3"),
        ] {
            assert_eq!(
                handle(
                    &request(&format!("/remote/{path}"), &[("k", "t"), (key, value)]),
                    "t",
                    &enabled,
                    &tx,
                    &status
                )
                .status,
                400,
                "{path}={value} 必须拒绝"
            );
        }
    }

    #[test]
    fn page_exposes_the_action_forms() {
        let html = String::from_utf8(page("tok").body).unwrap();
        for needle in [
            "id=\"search_word\"",
            "id=\"push_url\"",
            "id=\"refresh_type\"",
            "id=\"key_name\"",
            "id=\"file_path\"",
            "do:\"refresh\"",
            "do:\"setting\"",
            "remote/screenshot",
            "id=\"shot\"",
        ] {
            assert!(html.contains(needle), "{needle}");
        }
    }

    fn screenshot_request() -> Request {
        let mut request = request("/remote/screenshot", &[("k", "t")]);
        request.method = "POST".to_owned();
        request
            .headers
            .insert("content-type".to_owned(), "application/json".to_owned());
        request
            .headers
            .insert("host".to_owned(), "192.168.1.5:8080".to_owned());
        request
            .headers
            .insert("origin".to_owned(), "http://192.168.1.5:8080".to_owned());
        request
    }

    #[test]
    fn screenshot_endpoint_requires_post_json_and_same_origin() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        let response = handle(
            &request("/remote/screenshot", &[("k", "t")]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        assert_eq!(response.status, 405);
        assert_eq!(
            response.headers.get("Allow").map(String::as_str),
            Some("POST")
        );

        let mut request = screenshot_request();
        request.headers.remove("content-type");
        assert_eq!(handle(&request, "t", &enabled, &tx, &status).status, 415);

        let mut request = screenshot_request();
        request
            .headers
            .insert("origin".to_owned(), "http://evil.test:8080".to_owned());
        assert_eq!(handle(&request, "t", &enabled, &tx, &status).status, 403);

        let mut request = screenshot_request();
        request
            .headers
            .insert("origin".to_owned(), "https://192.168.1.5:8080".to_owned());
        assert_eq!(handle(&request, "t", &enabled, &tx, &status).status, 403);

        let mut request = screenshot_request();
        request.headers.remove("origin");
        assert!(same_origin(&request), "缺少 Origin 视为同源");

        let mut request = screenshot_request();
        request.query.clear();
        assert_eq!(handle(&request, "t", &enabled, &tx, &status).status, 403);
    }

    #[test]
    fn screenshot_endpoint_returns_png_and_rejects_concurrent_requests() {
        let png = b"\x89PNG\r\n\x1a\nfake".to_vec();
        let request = screenshot_request();
        let (commands, _command_rx) = std::sync::mpsc::channel();
        let (actions, action_rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        let busy = Arc::new(AtomicBool::new(false));
        let keys = Mutex::new(KeyState::default());
        let host_png = png.clone();
        let host = std::thread::spawn(move || {
            let action = action_rx.recv().unwrap();
            match action {
                Action::Screenshot(request) => request.reply(Ok(host_png)),
                other => panic!("expected screenshot, got {other:?}"),
            }
        });
        let response = dispatch(
            &request, "t", &enabled, &commands, &actions, &status, &busy, &keys,
        );
        assert_eq!(response.status, 200);
        assert_eq!(response.content_type, "image/png");
        assert_eq!(
            response.headers.get("Cache-Control").map(String::as_str),
            Some("no-store")
        );
        assert_eq!(&response.body[..8], b"\x89PNG\r\n\x1a\n");
        host.join().unwrap();
        assert!(!busy.load(Ordering::Acquire), "请求结束后释放占用");

        // 第一个请求挂起时，第二个并发请求回 503。
        let (actions, action_rx) = std::sync::mpsc::channel();
        let busy = Arc::new(AtomicBool::new(false));
        let busy_first = Arc::clone(&busy);
        let request_first = request.clone();
        let first = std::thread::spawn(move || {
            let (commands, _command_rx) = std::sync::mpsc::channel();
            let status = Mutex::new(Status::default());
            let enabled = AtomicBool::new(true);
            let keys = Mutex::new(KeyState::default());
            dispatch(
                &request_first,
                "t",
                &enabled,
                &commands,
                &actions,
                &status,
                &busy_first,
                &keys,
            )
        });
        let action = action_rx.recv().unwrap();
        let (commands, _command_rx) = std::sync::mpsc::channel();
        let (other_actions, _other_action_rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        let keys = Mutex::new(KeyState::default());
        let response = dispatch(
            &request,
            "t",
            &enabled,
            &commands,
            &other_actions,
            &status,
            &busy,
            &keys,
        );
        assert_eq!(response.status, 503);
        assert_eq!(response.body, b"Screenshot capture busy");
        match action {
            Action::Screenshot(request) => request.reply(Ok(png)),
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(first.join().unwrap().status, 200);

        // 宿主回失败 → 500。
        let (actions, action_rx) = std::sync::mpsc::channel();
        let host = std::thread::spawn(move || {
            if let Action::Screenshot(request) = action_rx.recv().unwrap() {
                request.reply(Err("boom".to_owned()));
            }
        });
        let (commands, _command_rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        let busy = AtomicBool::new(false);
        let response = dispatch(
            &request, "t", &enabled, &commands, &actions, &status, &busy, &keys,
        );
        assert_eq!(response.status, 500);
        assert_eq!(response.body, b"Screenshot capture failed");
        host.join().unwrap();

        // 宿主断开 → 503。
        let (actions, action_rx) = std::sync::mpsc::channel::<Action>();
        drop(action_rx);
        let response = dispatch(
            &request, "t", &enabled, &commands, &actions, &status, &busy, &keys,
        );
        assert_eq!(response.status, 503);
        assert_eq!(response.body, b"Screenshot capture unavailable");
    }

    #[test]
    fn started_server_serves_the_page_and_accepts_keys() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (actions, _action_rx) = std::sync::mpsc::channel();
        let status = Arc::new(Mutex::new(Status {
            title: "片名".to_owned(),
            ..Status::default()
        }));
        let remote = start(
            "tok".to_owned(),
            tx,
            actions,
            status,
            DeviceInfo::new("uuid-1", "Pholix", 0),
        )
        .unwrap();
        let addr = remote.addr();
        let get = |path: &str| {
            use std::io::{Read, Write};
            let mut stream = std::net::TcpStream::connect(addr).unwrap();
            write!(
                stream,
                "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            let mut body = String::new();
            stream.read_to_string(&mut body).unwrap();
            body
        };
        let page = get("/?k=tok");
        assert!(page.contains("Pholix 遥控"));
        let device = get("/device");
        assert!(device.contains(r#""uuid":"uuid-1""#), "{device}");
        assert!(device.contains(r#""name":"Pholix""#), "{device}");
        assert!(device.contains(r#""ip":"http://"#), "{device}");
        assert!(page.contains(r#"<img id="art" alt="" hidden>"#));
        assert!(page.contains(r#"<input id="seek" type="range""#));
        assert!(page.contains(r#"<input id="volume" type="range""#));
        assert!(page.contains(r#"<input id="speed" type="range""#));
        assert!(get("/remote/status?k=tok").contains(r#""title":"片名""#));
        assert!(get("/remote/key?k=tok&code=down").contains(r#"{"ok":true}"#));
        assert_eq!(rx.try_recv().unwrap(), Command::Down);
        assert!(get("/remote/seek?k=tok&t=1500").contains(r#"{"ok":true}"#));
        assert_eq!(rx.try_recv().unwrap(), Command::Seek(1500));
        assert!(get("/remote/volume?k=tok&v=35").contains(r#"{"ok":true}"#));
        assert_eq!(rx.try_recv().unwrap(), Command::Volume(35));
        assert!(get("/remote/volume?k=tok&v=101").contains("400"));
        assert!(get("/remote/speed?k=tok&r=1.25").contains(r#"{"ok":true}"#));
        assert_eq!(rx.try_recv().unwrap(), Command::Speed(125));
        assert!(get("/remote/speed?k=tok&r=5").contains("400"));
        assert!(get("/remote/subtitle-track?k=tok").contains(r#"{"ok":true}"#));
        assert_eq!(rx.try_recv().unwrap(), Command::NextSubtitle);
        assert!(get("/remote/danmaku-track?k=tok").contains(r#"{"ok":true}"#));
        assert_eq!(rx.try_recv().unwrap(), Command::NextDanmaku);
        assert!(get("/remote/key?k=bad&code=down").contains("forbidden"));
        remote.set_enabled(false);
        assert!(get("/remote/key?k=tok&code=down").contains("disabled"));
    }

    #[test]
    fn started_server_pairs_over_http_and_accepts_the_session_cookie() {
        use std::io::{Read, Write};
        let (tx, _rx) = std::sync::mpsc::channel();
        let (actions, _action_rx) = std::sync::mpsc::channel();
        let status = Arc::new(Mutex::new(Status {
            title: "片名".to_owned(),
            ..Status::default()
        }));
        let remote = start(
            "tok".to_owned(),
            tx,
            actions,
            status,
            DeviceInfo::new("uuid-1", "Pholix", 0),
        )
        .unwrap();
        let addr = remote.addr();
        let send = |request: &str| {
            let mut stream = std::net::TcpStream::connect(addr).unwrap();
            stream.write_all(request.as_bytes()).unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).unwrap();
            reply
        };
        let gate = send("GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        assert!(gate.contains(r#"action="/pair""#), "{gate}");
        let body = format!("code={}", remote.pairing_code());
        let paired = send(&format!(
            "POST /pair HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ));
        assert!(paired.contains("303"), "{paired}");
        let cookie = paired
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("set-cookie")
                    .then(|| value.trim().split(';').next().unwrap().to_owned())
            })
            .unwrap();
        let status = send(&format!(
            "GET /remote/status HTTP/1.1\r\nHost: localhost\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
        ));
        assert!(status.contains(r#""title":"片名""#), "{status}");
    }

    #[test]
    fn websocket_pushes_status_frames_and_requires_the_token() {
        use std::io::{Read, Write};
        let (tx, _rx) = std::sync::mpsc::channel();
        let (actions, _action_rx) = std::sync::mpsc::channel();
        let status = Arc::new(Mutex::new(Status {
            title: "片名".to_owned(),
            playing: true,
            ..Status::default()
        }));
        let remote = start(
            "tok".to_owned(),
            tx,
            actions,
            status,
            DeviceInfo::new("uuid-1", "Pholix", 0),
        )
        .unwrap();
        let addr = remote.addr();
        let mut stream = std::net::TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(3)))
            .unwrap();
        write!(
            stream,
            "GET /remote/ws?k=tok HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        .unwrap();
        let mut head = Vec::new();
        let mut byte = [0_u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).unwrap();
        assert!(head.starts_with("HTTP/1.1 101"), "{head}");
        assert!(
            head.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
            "{head}"
        );
        let pholix_server::ws::Frame::Text(text) =
            pholix_server::ws::read_frame(&mut stream).unwrap()
        else {
            panic!("expected a text frame");
        };
        assert!(text.contains(r#""title":"片名""#), "{text}");
        assert!(text.contains(r#""playing":true"#), "{text}");
        stream.write_all(&[0x88, 0x80, 0, 0, 0, 0]).unwrap();

        let mut denied = std::net::TcpStream::connect(addr).unwrap();
        write!(
            denied,
            "GET /remote/ws?k=bad HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        )
        .unwrap();
        let mut reply = String::new();
        denied.read_to_string(&mut reply).unwrap();
        assert!(reply.contains("403"), "{reply}");
    }

    #[test]
    fn pairing_code_issues_sessions_and_locks_out_guesses() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (actions, _action_rx) = std::sync::mpsc::channel();
        let enabled = AtomicBool::new(true);
        let status = Mutex::new(Status {
            title: "片名".to_owned(),
            ..Status::default()
        });
        let busy = AtomicBool::new(false);
        let keys = Mutex::new(KeyState::default());
        let pairing = Pairing::new("123456");
        let call = |request: &Request| {
            dispatch_with(
                request,
                "tok",
                &enabled,
                &tx,
                &actions,
                &status,
                &busy,
                &keys,
                Some(&pairing),
                None,
            )
        };

        // 无凭据打开首页只给配对表单；token 不符的命令仍 403。
        let gate = String::from_utf8(call(&request("/", &[])).body).unwrap();
        assert!(gate.contains(r#"action="/pair""#));
        assert!(!gate.contains("const K="));
        assert_eq!(
            call(&request("/remote/status", &[("k", "bad")])).status,
            403
        );

        // 错误配对码 403 且不发 Cookie。
        let wrong = call(&form_request("/pair", &[("code", "000000")]));
        assert_eq!(wrong.status, 403);
        assert!(!wrong.headers.contains_key("Set-Cookie"));

        // 正确配对码 303 重定向并下发 HttpOnly 会话 Cookie。
        let paired = call(&form_request("/pair", &[("code", "123456")]));
        assert_eq!(paired.status, 303);
        assert_eq!(
            paired.headers.get("Location").map(String::as_str),
            Some("/")
        );
        let cookie = paired.headers.get("Set-Cookie").unwrap().clone();
        assert!(cookie.contains("pholix_remote="));
        assert!(cookie.contains("HttpOnly"));
        let session = cookie.split(';').next().unwrap().to_owned();
        let token = session.split_once('=').unwrap().1;
        assert_eq!(token.len(), 32);

        // 带会话 Cookie 可以读状态、下命令并直接打开遥控页。
        let mut status_request = request("/remote/status", &[]);
        status_request
            .headers
            .insert("cookie".to_owned(), session.clone());
        let response = call(&status_request);
        assert_eq!(response.status, 200);
        assert!(
            String::from_utf8(response.body)
                .unwrap()
                .contains(r#""title":"片名""#)
        );
        let mut key_request = request("/remote/key", &[("code", "down")]);
        key_request
            .headers
            .insert("cookie".to_owned(), session.clone());
        assert_eq!(call(&key_request).status, 200);
        assert_eq!(rx.try_recv().unwrap(), Command::Down);
        let mut home = request("/", &[]);
        home.headers.insert("cookie".to_owned(), session);
        let home = String::from_utf8(call(&home).body).unwrap();
        assert!(home.contains("Pholix 遥控"));
        assert!(home.contains("const K=\"\";"));

        // 连续输错后锁定，正确配对码也暂时拒绝。
        for _ in 0..PAIR_ATTEMPTS {
            assert_eq!(
                call(&form_request("/pair", &[("code", "000000")])).status,
                403
            );
        }
        assert_eq!(
            call(&form_request("/pair", &[("code", "123456")])).status,
            429
        );
    }

    #[test]
    fn pairing_sessions_are_capped() {
        let pairing = Pairing::new("123456");
        let mut tokens = Vec::new();
        for _ in 0..SESSION_LIMIT {
            tokens.push(pairing.pair("123456").unwrap());
        }
        for _ in 0..3 {
            pairing.pair("123456").unwrap();
        }
        let sessions = pairing.sessions.lock().unwrap();
        assert_eq!(sessions.len(), SESSION_LIMIT);
        assert!(tokens.iter().any(|token| !sessions.contains_key(token)));
    }

    #[test]
    fn device_json_reports_scan_fields() {
        let body = device_payload(
            &DeviceInfo::new("u\"1", "客厅", 1),
            "http://192.168.1.5:9978",
        );
        assert!(body.contains(r#""uuid":"u\"1""#), "{body}");
        assert!(body.contains(r#""name":"客厅""#), "{body}");
        assert!(body.contains(r#""ip":"http://192.168.1.5:9978""#), "{body}");
        assert!(body.contains(r#""type":1"#), "{body}");
        assert!(body.contains(r#""time":"#), "{body}");
    }

    #[test]
    fn remote_url_omits_the_token_and_exposes_the_pairing_code() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let (actions, _action_rx) = std::sync::mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let remote = start(
            "secret".to_owned(),
            tx,
            actions,
            status,
            DeviceInfo::new("uuid-1", "Pholix", 0),
        )
        .unwrap();
        assert!(!remote.url().contains("secret"));
        assert!(remote.url().ends_with('/'));
        assert_eq!(remote.pairing_code().len(), 6);
        assert!(remote.pairing_code().chars().all(|ch| ch.is_ascii_digit()));
    }

    #[test]
    fn page_strips_markup_from_the_token() {
        let response = page(r#"a"b<c&d"#);
        let body = String::from_utf8(response.body).unwrap();
        assert!(body.contains("const K=\"abcd\";"));
    }

    #[test]
    fn media_route_reports_a_snapshot_and_is_empty_without_a_player() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let enabled = AtomicBool::new(true);
        let status = Mutex::new(Status::default());
        let empty = handle(
            &request("/media", &[("k", "t")]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        assert_eq!(empty.status, 200);
        assert_eq!(empty.body, b"{}");

        let status = Mutex::new(Status {
            title: "片名".to_owned(),
            artist: "第2集".to_owned(),
            url: "https://example.com/2.m3u8".to_owned(),
            artwork: "https://img/2.jpg".to_owned(),
            has_media: true,
            playing: true,
            speed: 1.25,
            duration: 120.0,
            position: 30.5,
            ..Status::default()
        });
        let response = handle(
            &request("/media", &[("k", "t")]),
            "t",
            &enabled,
            &tx,
            &status,
        );
        assert_eq!(response.status, 200);
        let expected = r#"{"state":"playing","speed":1.25,"duration":120,"position":30.5,"url":"https://example.com/2.m3u8","title":"片名","artist":"第2集","artwork":"ARTWORK"}"#
            .replace("ARTWORK", &artwork_ref("https://img/2.jpg"));
        assert_eq!(String::from_utf8(response.body).unwrap(), expected);
        assert_eq!(
            handle(
                &request("/media", &[("k", "x")]),
                "t",
                &enabled,
                &tx,
                &status
            )
            .status,
            403
        );
    }

    #[test]
    fn action_push_and_search_validate_and_reach_the_host() {
        let (commands, _command_rx) = std::sync::mpsc::channel();
        let (actions, action_rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        let busy = AtomicBool::new(false);
        let keys = Mutex::new(KeyState::default());
        for (query, expected) in [
            (
                vec![
                    ("k", "t"),
                    ("do", "push"),
                    ("url", " https://cdn.test/a.m3u8 "),
                ],
                Action::Push("https://cdn.test/a.m3u8".to_owned()),
            ),
            (
                vec![("k", "t"), ("do", "search"), ("word", " 漫长的季节 ")],
                Action::Search("漫长的季节".to_owned()),
            ),
            (
                vec![
                    ("k", "t"),
                    ("do", "danmaku"),
                    ("text", " [0.0,5,25,16777215] 顶部弹幕 "),
                ],
                Action::Danmaku("[0.0,5,25,16777215] 顶部弹幕".to_owned()),
            ),
            (
                vec![("k", "t"), ("do", "danmaku"), ("text", " 普通弹幕 ")],
                Action::Danmaku("普通弹幕".to_owned()),
            ),
            (
                vec![("k", "t"), ("do", "refresh"), ("type", "home")],
                Action::Refresh(Refresh::Home(String::new())),
            ),
            (
                vec![
                    ("k", "t"),
                    ("do", "refresh"),
                    ("type", "home"),
                    ("siteKey", " 站点甲 "),
                ],
                Action::Refresh(Refresh::Home("站点甲".to_owned())),
            ),
            (
                vec![("k", "t"), ("do", "refresh"), ("type", "live")],
                Action::Refresh(Refresh::Live),
            ),
            (
                vec![("k", "t"), ("do", "refresh"), ("type", "detail")],
                Action::Refresh(Refresh::Detail),
            ),
            (
                vec![("k", "t"), ("do", "refresh"), ("type", "player")],
                Action::Refresh(Refresh::Player),
            ),
            (
                vec![("k", "t"), ("do", "refresh"), ("type", "category")],
                Action::Refresh(Refresh::Category),
            ),
            (
                vec![
                    ("k", "t"),
                    ("do", "refresh"),
                    ("type", "danmaku"),
                    ("path", " https://example.com/1.xml "),
                ],
                Action::Refresh(Refresh::Danmaku("https://example.com/1.xml".to_owned())),
            ),
            (
                vec![
                    ("k", "t"),
                    ("do", "refresh"),
                    ("type", "subtitle"),
                    ("path", "https://example.com/a.srt"),
                ],
                Action::Refresh(Refresh::Subtitle("https://example.com/a.srt".to_owned())),
            ),
            (
                vec![
                    ("k", "t"),
                    ("do", "setting"),
                    ("name", " assrt "),
                    ("text", " token-1 "),
                ],
                Action::Setting {
                    name: "assrt".to_owned(),
                    text: "token-1".to_owned(),
                },
            ),
            (
                vec![
                    ("k", "t"),
                    ("do", "file"),
                    ("path", " /sdcard/My Movie.srt "),
                ],
                Action::File("/sdcard/My Movie.srt".to_owned()),
            ),
            (
                vec![
                    ("k", "t"),
                    ("do", "cast"),
                    ("history", " {\"vodName\":\"片\"} "),
                    ("device", " {\"name\":\"手机\"} "),
                ],
                Action::Cast {
                    history: "{\"vodName\":\"片\"}".to_owned(),
                    device: "{\"name\":\"手机\"}".to_owned(),
                },
            ),
        ] {
            let response = dispatch(
                &request("/action", &query),
                "t",
                &enabled,
                &commands,
                &actions,
                &status,
                &busy,
                &keys,
            );
            assert_eq!(response.status, 200);
            assert_eq!(action_rx.try_recv().unwrap(), expected);
        }
        for query in [
            vec![("k", "t"), ("do", "push")],
            vec![("k", "t"), ("do", "push"), ("url", "file:///etc/passwd")],
            vec![("k", "t"), ("do", "push"), ("url", "https://a/b c")],
            vec![("k", "t"), ("do", "search"), ("word", "  ")],
            vec![("k", "t"), ("do", "danmaku")],
            vec![("k", "t"), ("do", "danmaku"), ("text", "   ")],
            vec![("k", "t"), ("do", "danmaku"), ("text", "a\nb")],
            vec![("k", "t"), ("do", "danmaku"), ("text", &"弹".repeat(501))],
            vec![("k", "t"), ("do", "refresh")],
            vec![("k", "t"), ("do", "refresh"), ("type", "unknown")],
            vec![("k", "t"), ("do", "refresh"), ("type", "danmaku")],
            vec![("k", "t"), ("do", "refresh"), ("type", "subtitle")],
            vec![
                ("k", "t"),
                ("do", "refresh"),
                ("type", "danmaku"),
                ("path", "a b"),
            ],
            vec![
                ("k", "t"),
                ("do", "refresh"),
                ("type", "home"),
                ("siteKey", "a\nb"),
            ],
            vec![("k", "t"), ("do", "setting"), ("text", "token")],
            vec![("k", "t"), ("do", "setting"), ("name", "assrt")],
            vec![
                ("k", "t"),
                ("do", "setting"),
                ("name", "assrt"),
                ("text", "  "),
            ],
            vec![
                ("k", "t"),
                ("do", "setting"),
                ("name", "a\nb"),
                ("text", "tok"),
            ],
            vec![("k", "t"), ("do", "file")],
            vec![("k", "t"), ("do", "file"), ("path", "  ")],
            vec![("k", "t"), ("do", "file"), ("path", "a\nb.srt")],
            vec![("k", "t"), ("do", "cast")],
            vec![("k", "t"), ("do", "cast"), ("history", "  ")],
            vec![
                ("k", "t"),
                ("do", "cast"),
                ("history", &"x".repeat(256 * 1024 + 1)),
            ],
        ] {
            assert_eq!(
                dispatch(
                    &request("/action", &query),
                    "t",
                    &enabled,
                    &commands,
                    &actions,
                    &status,
                    &busy,
                    &keys
                )
                .status,
                400,
                "{query:?}"
            );
        }
        assert!(action_rx.try_recv().is_err());

        drop(action_rx);
        assert_eq!(
            dispatch(
                &request(
                    "/action",
                    &[("k", "t"), ("do", "danmaku"), ("text", "断开")]
                ),
                "t",
                &enabled,
                &commands,
                &actions,
                &status,
                &busy,
                &keys
            )
            .status,
            503
        );
    }

    #[test]
    fn sync_action_receives_history_and_keep_and_sends_to_a_device() {
        let (commands, _command_rx) = std::sync::mpsc::channel();
        let (actions, action_rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        let busy = AtomicBool::new(false);
        let keys = Mutex::new(KeyState::default());
        for (kind, expected) in [("history", SyncKind::History), ("keep", SyncKind::Keep)] {
            let response = dispatch(
                &request(
                    "/action",
                    &[
                        ("k", "t"),
                        ("do", "sync"),
                        ("type", kind),
                        ("force", "true"),
                        ("targets", "[{\"key\":\"a\"}]"),
                    ],
                ),
                "t",
                &enabled,
                &commands,
                &actions,
                &status,
                &busy,
                &keys,
            );
            assert_eq!(response.status, 200);
            assert_eq!(response.body, b"OK");
            assert_eq!(
                action_rx.try_recv().unwrap(),
                Action::Sync {
                    kind: expected,
                    force: true,
                    targets: "[{\"key\":\"a\"}]".to_owned(),
                }
            );
        }
        for query in [
            vec![("k", "t"), ("do", "sync"), ("targets", "[]")],
            vec![("k", "t"), ("do", "sync"), ("type", "history")],
            vec![
                ("k", "t"),
                ("do", "sync"),
                ("type", "history"),
                ("mode", "9"),
                ("targets", "[]"),
            ],
        ] {
            assert_eq!(
                dispatch(
                    &request("/action", &query),
                    "t",
                    &enabled,
                    &commands,
                    &actions,
                    &status,
                    &busy,
                    &keys
                )
                .status,
                400,
                "{query:?}"
            );
        }
        let device = r#"{"name":"客厅","ip":"http://192.168.1.8:9978"}"#;
        let response = dispatch(
            &request(
                "/action",
                &[
                    ("k", "t"),
                    ("do", "sync"),
                    ("type", "history"),
                    ("mode", "2"),
                    ("device", device),
                ],
            ),
            "t",
            &enabled,
            &commands,
            &actions,
            &status,
            &busy,
            &keys,
        );
        assert_eq!(response.status, 200);
        assert_eq!(
            action_rx.try_recv().unwrap(),
            Action::SyncSend {
                kind: SyncKind::History,
                force: false,
                device: "http://192.168.1.8:9978".to_owned(),
            }
        );
        for bad_device in [
            "",
            "{}",
            r#"{"ip":"file:///etc"}"#,
            r#"{"ip":"http://a b"}"#,
        ] {
            assert_eq!(
                dispatch(
                    &request(
                        "/action",
                        &[
                            ("k", "t"),
                            ("do", "sync"),
                            ("type", "keep"),
                            ("mode", "2"),
                            ("device", bad_device),
                        ],
                    ),
                    "t",
                    &enabled,
                    &commands,
                    &actions,
                    &status,
                    &busy,
                    &keys
                )
                .status,
                400,
                "{bad_device:?}"
            );
        }
        // mode 0 带 device 时先发送，再接收 targets。
        let response = dispatch(
            &request(
                "/action",
                &[
                    ("k", "t"),
                    ("do", "sync"),
                    ("type", "keep"),
                    ("mode", "0"),
                    ("force", "true"),
                    ("device", device),
                    ("targets", "[]"),
                ],
            ),
            "t",
            &enabled,
            &commands,
            &actions,
            &status,
            &busy,
            &keys,
        );
        assert_eq!(response.status, 200);
        assert_eq!(
            action_rx.try_recv().unwrap(),
            Action::SyncSend {
                kind: SyncKind::Keep,
                force: true,
                device: "http://192.168.1.8:9978".to_owned(),
            }
        );
        assert_eq!(
            action_rx.try_recv().unwrap(),
            Action::Sync {
                kind: SyncKind::Keep,
                force: true,
                targets: "[]".to_owned(),
            }
        );
    }

    #[test]
    fn post_action_reads_form_fields_and_still_requires_the_token() {
        let (commands, _command_rx) = std::sync::mpsc::channel();
        let (actions, action_rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        let busy = AtomicBool::new(false);
        let keys = Mutex::new(KeyState::default());
        let mut request = request("/action", &[]);
        request.method = "POST".to_owned();
        request.headers.insert(
            "content-type".to_owned(),
            "application/x-www-form-urlencoded; charset=UTF-8".to_owned(),
        );
        request.body = b"k=t&do=search&word=%E6%B5%8B%E8%AF%95".to_vec();
        let response = dispatch(
            &request, "t", &enabled, &commands, &actions, &status, &busy, &keys,
        );
        assert_eq!(response.status, 200);
        assert_eq!(
            action_rx.try_recv().unwrap(),
            Action::Search("测试".to_owned())
        );

        request.body = b"do=search&word=x".to_vec();
        assert_eq!(
            dispatch(
                &request, "t", &enabled, &commands, &actions, &status, &busy, &keys
            )
            .status,
            403
        );
        request.body = b"k=t&do=search&word=x".to_vec();
        request
            .headers
            .insert("content-type".to_owned(), "application/json".to_owned());
        assert_eq!(
            dispatch(
                &request, "t", &enabled, &commands, &actions, &status, &busy, &keys
            )
            .status,
            400
        );
    }

    #[test]
    fn tv_remote_control_uses_form_posts_and_the_playback_key() {
        let (commands, command_rx) = std::sync::mpsc::channel();
        let media_key = "0123456789abcdef0123456789abcdef";
        let status = Mutex::new(Status {
            title: "片名 · 第1集".to_owned(),
            artist: "第1集".to_owned(),
            has_media: true,
            playing: true,
            position: 30.5,
            duration: 120.0,
            speed: 1.25,
            media_key: media_key.to_owned(),
            ..Status::default()
        });
        let enabled = AtomicBool::new(true);
        let (actions, _action_rx) = std::sync::mpsc::channel();
        let busy = AtomicBool::new(false);
        let keys = Mutex::new(KeyState::default());

        let response = dispatch(
            &request("/remote", &[("k", "t")]),
            "t",
            &enabled,
            &commands,
            &actions,
            &status,
            &busy,
            &keys,
        );
        assert_eq!(response.status, 200);
        assert_eq!(
            response.headers.get("Cache-Control").map(String::as_str),
            Some("no-store")
        );
        let body = String::from_utf8(response.body).unwrap();
        assert!(body.contains(r#""active":true"#), "{body}");
        assert!(
            body.contains(r#""mediaKey":"0123456789abcdef0123456789abcdef""#),
            "{body}"
        );
        assert!(body.contains(r#""title":"片名""#), "{body}");
        assert!(body.contains(r#""subtitle":"第1集""#), "{body}");
        assert!(body.contains(r#""position":30500"#), "{body}");
        assert!(body.contains(r#""duration":120000"#), "{body}");
        assert!(body.contains(r#""state":3"#), "{body}");
        assert!(body.contains(r#""canSeek":true"#), "{body}");
        assert!(body.contains(r#""canSetSpeed":true"#), "{body}");

        let play = form_request(
            "/remote",
            &[("k", "t"), ("type", "play"), ("key", media_key)],
        );
        let response = dispatch(
            &play, "t", &enabled, &commands, &actions, &status, &busy, &keys,
        );
        assert_eq!(response.status, 200);
        assert_eq!(command_rx.try_recv().unwrap(), Command::Play);

        for (kind, extra, expected) in [
            ("seek", Some(("position", "1500")), Command::Seek(1500)),
            ("speed", Some(("speed", "1.5")), Command::Speed(150)),
            ("repeat_on", None, Command::Repeat(true)),
            ("repeat_off", None, Command::Repeat(false)),
        ] {
            let mut fields = vec![("k", "t"), ("type", kind), ("key", media_key)];
            if let Some((name, value)) = extra {
                fields.push((name, value));
            }
            let response = dispatch(
                &form_request("/remote", &fields),
                "t",
                &enabled,
                &commands,
                &actions,
                &status,
                &busy,
                &keys,
            );
            assert_eq!(response.status, 200, "{kind}");
            assert_eq!(command_rx.try_recv().unwrap(), expected, "{kind}");
        }

        let wrong_key = "f".repeat(32);
        let response = dispatch(
            &form_request(
                "/remote",
                &[("k", "t"), ("type", "play"), ("key", wrong_key.as_str())],
            ),
            "t",
            &enabled,
            &commands,
            &actions,
            &status,
            &busy,
            &keys,
        );
        assert_eq!(response.status, 409);
        let body = String::from_utf8(response.body).unwrap();
        assert!(body.contains(r#""active":true"#), "{body}");
        assert_eq!(
            dispatch(
                &form_request("/remote", &[("k", "t"), ("type", "play"), ("key", "bad")]),
                "t",
                &enabled,
                &commands,
                &actions,
                &status,
                &busy,
                &keys
            )
            .status,
            400
        );
        assert_eq!(
            dispatch(
                &form_request(
                    "/remote",
                    &[
                        ("k", "t"),
                        ("type", "seek"),
                        ("key", media_key),
                        ("position", "-1")
                    ],
                ),
                "t",
                &enabled,
                &commands,
                &actions,
                &status,
                &busy,
                &keys
            )
            .status,
            400
        );
        assert_eq!(
            dispatch(
                &form_request(
                    "/remote",
                    &[
                        ("k", "t"),
                        ("type", "speed"),
                        ("key", media_key),
                        ("speed", "6")
                    ],
                ),
                "t",
                &enabled,
                &commands,
                &actions,
                &status,
                &busy,
                &keys
            )
            .status,
            400
        );
        assert_eq!(
            dispatch(
                &form_request(
                    "/remote",
                    &[("k", "t"), ("type", "bogus"), ("key", media_key)]
                ),
                "t",
                &enabled,
                &commands,
                &actions,
                &status,
                &busy,
                &keys
            )
            .status,
            400
        );

        let mut cross = form_request(
            "/remote",
            &[("k", "t"), ("type", "pause"), ("key", media_key)],
        );
        cross
            .headers
            .insert("origin".to_owned(), "http://evil.example".to_owned());
        cross
            .headers
            .insert("host".to_owned(), "localhost:8080".to_owned());
        assert_eq!(
            dispatch(
                &cross, "t", &enabled, &commands, &actions, &status, &busy, &keys
            )
            .status,
            403
        );
        assert_eq!(
            dispatch(
                &form_request("/remote", &[("type", "pause"), ("key", media_key)]),
                "t",
                &enabled,
                &commands,
                &actions,
                &status,
                &busy,
                &keys
            )
            .status,
            403
        );

        status.lock().unwrap().has_media = false;
        let response = dispatch(
            &form_request(
                "/remote",
                &[("k", "t"), ("type", "play"), ("key", media_key)],
            ),
            "t",
            &enabled,
            &commands,
            &actions,
            &status,
            &busy,
            &keys,
        );
        assert_eq!(response.status, 409);
        assert_eq!(response.body, br#"{"active":false}"#);

        {
            let mut locked = status.lock().unwrap();
            locked.has_media = true;
            locked.live = true;
        }
        for kind in ["seek", "speed", "repeat_on"] {
            let mut fields = vec![("k", "t"), ("type", kind), ("key", media_key)];
            if kind == "seek" {
                fields.push(("position", "1000"));
            }
            if kind == "speed" {
                fields.push(("speed", "1.5"));
            }
            assert_eq!(
                dispatch(
                    &form_request("/remote", &fields),
                    "t",
                    &enabled,
                    &commands,
                    &actions,
                    &status,
                    &busy,
                    &keys
                )
                .status,
                409,
                "{kind}"
            );
        }
        assert!(command_rx.try_recv().is_err());
    }

    #[test]
    fn tv_remote_media_posts_validate_the_playback_key_and_forward_paths() {
        let (commands, _command_rx) = std::sync::mpsc::channel();
        let (actions, action_rx) = std::sync::mpsc::channel();
        let media_key = "0123456789abcdef0123456789abcdef";
        let status = Mutex::new(Status {
            has_media: true,
            media_key: media_key.to_owned(),
            ..Status::default()
        });
        let enabled = AtomicBool::new(true);
        let busy = AtomicBool::new(false);
        let keys = Mutex::new(KeyState::default());
        let post = |path: &str, fields: &[(&str, &str)]| {
            dispatch(
                &form_request(path, fields),
                "t",
                &enabled,
                &commands,
                &actions,
                &status,
                &busy,
                &keys,
            )
        };

        let response = post(
            "/remote/subtitle",
            &[
                ("k", "t"),
                ("path", "/sdcard/My%20Movie.srt"),
                ("key", media_key),
            ],
        );
        assert_eq!(response.status, 200);
        assert_eq!(
            action_rx.try_recv().unwrap(),
            Action::File("/sdcard/My Movie.srt".to_owned())
        );
        let response = post(
            "/remote/subtitle",
            &[
                ("k", "t"),
                ("path", "https://example.com/a.srt"),
                ("key", media_key),
            ],
        );
        assert_eq!(response.status, 200);
        assert_eq!(
            action_rx.try_recv().unwrap(),
            Action::Refresh(Refresh::Subtitle("https://example.com/a.srt".to_owned()))
        );
        let response = post(
            "/remote/danmaku",
            &[
                ("k", "t"),
                ("path", "https://example.com/a.xml"),
                ("key", media_key),
            ],
        );
        assert_eq!(response.status, 200);
        assert_eq!(
            action_rx.try_recv().unwrap(),
            Action::Refresh(Refresh::Danmaku("https://example.com/a.xml".to_owned()))
        );
        let response = post(
            "/remote/danmaku",
            &[("k", "t"), ("path", "spider://site/1"), ("key", media_key)],
        );
        assert_eq!(response.status, 200);
        assert_eq!(
            action_rx.try_recv().unwrap(),
            Action::Refresh(Refresh::Danmaku("spider://site/1".to_owned()))
        );

        assert_eq!(
            post(
                "/remote/danmaku",
                &[("k", "t"), ("path", "/sdcard/a.xml"), ("key", media_key)]
            )
            .status,
            400
        );
        assert_eq!(
            post(
                "/remote/subtitle",
                &[("k", "t"), ("path", "  "), ("key", media_key)]
            )
            .status,
            400
        );
        assert_eq!(
            post(
                "/remote/subtitle",
                &[("k", "t"), ("path", "/a.srt"), ("key", "bad")]
            )
            .status,
            400
        );
        let wrong_key = "f".repeat(32);
        assert_eq!(
            post(
                "/remote/subtitle",
                &[("k", "t"), ("path", "/a.srt"), ("key", wrong_key.as_str())]
            )
            .status,
            409
        );
        status.lock().unwrap().live = true;
        assert_eq!(
            post(
                "/remote/subtitle",
                &[("k", "t"), ("path", "/a.srt"), ("key", media_key)]
            )
            .status,
            409
        );
        {
            let mut locked = status.lock().unwrap();
            locked.live = false;
            locked.has_media = false;
        }
        let response = post(
            "/remote/danmaku",
            &[
                ("k", "t"),
                ("path", "https://example.com/a.xml"),
                ("key", media_key),
            ],
        );
        assert_eq!(response.status, 409);
        assert_eq!(response.body, br#"{"active":false}"#);
        assert!(action_rx.try_recv().is_err());

        let mut cross = form_request(
            "/remote/subtitle",
            &[("k", "t"), ("path", "/a.srt"), ("key", media_key)],
        );
        cross
            .headers
            .insert("origin".to_owned(), "http://evil.example".to_owned());
        cross
            .headers
            .insert("host".to_owned(), "localhost:8080".to_owned());
        assert_eq!(
            dispatch(
                &cross, "t", &enabled, &commands, &actions, &status, &busy, &keys
            )
            .status,
            403
        );
        assert_eq!(
            post(
                "/remote/subtitle",
                &[("path", "/a.srt"), ("key", media_key)]
            )
            .status,
            403
        );
        let mut json = form_request(
            "/remote/subtitle",
            &[("k", "t"), ("path", "/a.srt"), ("key", media_key)],
        );
        json.headers
            .insert("content-type".to_owned(), "application/json".to_owned());
        assert_eq!(
            dispatch(
                &json, "t", &enabled, &commands, &actions, &status, &busy, &keys
            )
            .status,
            400
        );
    }

    #[test]
    fn tv_remote_key_holds_and_repeats_until_release() {
        let (commands, command_rx) = std::sync::mpsc::channel();
        let (actions, _action_rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        let busy = AtomicBool::new(false);
        let keys = Mutex::new(KeyState::default());
        let post = |fields: &[(&str, &str)]| {
            dispatch(
                &form_request("/remote/key", fields),
                "t",
                &enabled,
                &commands,
                &actions,
                &status,
                &busy,
                &keys,
            )
        };

        let response = post(&[("k", "t"), ("key", "ok")]);
        assert_eq!(response.status, 200);
        assert_eq!(response.body, br#"{"accepted":true,"holding":false}"#);
        assert_eq!(command_rx.try_recv().unwrap(), Command::Enter);

        let response = post(&[
            ("k", "t"),
            ("key", "up"),
            ("action", "down"),
            ("id", "pad-1"),
        ]);
        assert_eq!(response.status, 200);
        assert_eq!(response.body, br#"{"accepted":true,"holding":true}"#);
        assert_eq!(command_rx.try_recv().unwrap(), Command::Up);
        let response = post(&[
            ("k", "t"),
            ("key", "down"),
            ("action", "down"),
            ("id", "pad-2"),
        ]);
        assert_eq!(response.status, 409);
        assert_eq!(response.body, b"Remote key unavailable");

        assert_eq!(
            post(&[
                ("k", "t"),
                ("key", "up"),
                ("action", "repeat"),
                ("id", "pad-2")
            ])
            .status,
            409
        );
        let response = post(&[
            ("k", "t"),
            ("key", "up"),
            ("action", "repeat"),
            ("id", "pad-1"),
        ]);
        assert_eq!(response.status, 200);
        assert_eq!(response.body, br#"{"accepted":true,"holding":true}"#);
        assert_eq!(command_rx.try_recv().unwrap(), Command::Up);

        let response = post(&[("k", "t"), ("key", "up"), ("action", "up"), ("id", "pad-1")]);
        assert_eq!(response.status, 200);
        assert_eq!(response.body, br#"{"accepted":true,"holding":false}"#);
        assert!(command_rx.try_recv().is_err());

        assert_eq!(
            post(&[
                ("k", "t"),
                ("key", "left"),
                ("action", "down"),
                ("id", "pad-3")
            ])
            .status,
            200
        );
        assert_eq!(command_rx.try_recv().unwrap(), Command::Left);
        let response = post(&[
            ("k", "t"),
            ("key", "left"),
            ("action", "cancel"),
            ("id", "pad-3"),
        ]);
        assert_eq!(response.status, 200);
        assert!(command_rx.try_recv().is_err());

        assert_eq!(post(&[("k", "t"), ("key", "menu")]).status, 200);
        assert_eq!(command_rx.try_recv().unwrap(), Command::Menu);
        assert_eq!(post(&[("k", "t"), ("key", "5")]).status, 200);
        assert_eq!(command_rx.try_recv().unwrap(), Command::Digit(5));

        assert_eq!(post(&[("k", "t"), ("key", "nope")]).status, 400);
        assert_eq!(
            post(&[("k", "t"), ("key", "up"), ("action", "jump")]).status,
            400
        );
        assert_eq!(
            post(&[("k", "t"), ("key", "up"), ("action", "down")]).status,
            400
        );
        assert_eq!(
            post(&[
                ("k", "t"),
                ("key", "up"),
                ("action", "down"),
                ("id", "bad id!")
            ])
            .status,
            400
        );
        let mut cross = form_request("/remote/key", &[("k", "t"), ("key", "ok")]);
        cross
            .headers
            .insert("origin".to_owned(), "http://evil.example".to_owned());
        cross
            .headers
            .insert("host".to_owned(), "localhost:8080".to_owned());
        assert_eq!(
            dispatch(
                &cross, "t", &enabled, &commands, &actions, &status, &busy, &keys
            )
            .status,
            403
        );
        assert_eq!(post(&[("key", "ok")]).status, 403);

        {
            let mut state = keys.lock().unwrap();
            state.pressed = Some(PressedKey {
                key: Command::Up,
                id: "pad-9".to_owned(),
                at: std::time::Instant::now() - Duration::from_secs(6),
            });
        }
        assert_eq!(
            post(&[
                ("k", "t"),
                ("key", "up"),
                ("action", "repeat"),
                ("id", "pad-9")
            ])
            .status,
            409
        );
        let response = post(&[
            ("k", "t"),
            ("key", "up"),
            ("action", "down"),
            ("id", "pad-9"),
        ]);
        assert_eq!(response.status, 200);
        assert_eq!(response.body, br#"{"accepted":true,"holding":true}"#);
        assert_eq!(command_rx.try_recv().unwrap(), Command::Up);
    }

    #[test]
    fn action_control_maps_to_commands_and_rejects_other_jobs() {
        let (tx, rx) = std::sync::mpsc::channel();
        let status = Mutex::new(Status::default());
        let enabled = AtomicBool::new(true);
        let cases = [
            ("play", Command::Play),
            ("pause", Command::Pause),
            ("stop", Command::Stop),
            ("prev", Command::Previous),
            ("next", Command::Next),
            ("replay", Command::Replay),
            ("repeat", Command::ToggleRepeat),
        ];
        for (kind, expected) in cases {
            let response = handle(
                &request("/action", &[("k", "t"), ("do", "control"), ("type", kind)]),
                "t",
                &enabled,
                &tx,
                &status,
            );
            assert_eq!(response.status, 200, "action {kind}");
            assert_eq!(rx.try_recv().unwrap(), expected);
        }
        for (do_name, kind, status_code) in [("unknown", "", 501), ("control", "", 400)] {
            assert_eq!(
                handle(
                    &request("/action", &[("k", "t"), ("do", do_name), ("type", kind)]),
                    "t",
                    &enabled,
                    &tx,
                    &status
                )
                .status,
                status_code,
                "do={do_name} type={kind}"
            );
        }
    }
}
