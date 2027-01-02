//! 原生点播的本地媒体中继：把远程 HLS/直链代理成 `http://127.0.0.1:端口/media/...`，
//! 记录播放器实际拉取的字节与分段，供进度条画灰色缓冲段。
//!
//! 只代理 http(s) 点播：HLS 播放列表的 URI 全部改写成中继地址；媒体分段按 `EXTINF`
//! 时间线记录完成度，直链按字节区间覆盖比例换算。直播不建会话（调用方跳过）。

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::hash::{BuildHasher as _, Hash as _, Hasher as _};
use std::io::{self, Read};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use pholix_net::http::{HttpStream, Request};
use pholix_net::options::RequestOptions;
use pholix_server::{Request as ServerRequest, Response};

const MEDIA_PREFIX: &str = "/media/";
/// 媒体长连接的总超时：整部影片播放期间都不应被客户端超时切断。
const STREAM_TIMEOUT_MS: u64 = 12 * 60 * 60 * 1000;
const PLAYLIST_TIMEOUT_MS: u64 = 20_000;
const MAX_PLAYLIST_BYTES: usize = 4 * 1024 * 1024;
const MAX_ERROR_BODY: usize = 64 * 1024;

static RELAY: OnceLock<Arc<MediaRelay>> = OnceLock::new();

/// 进程级媒体中继；本地代理服务启动时安装一次。
pub(crate) fn relay() -> Arc<MediaRelay> {
    Arc::clone(RELAY.get_or_init(|| Arc::new(MediaRelay::new())))
}

/// 为点播源建会话；中继未安装或地址不是 http(s) 时返回 `None`（调用方回落原始地址）。
pub(crate) fn open(source: &str, headers: &BTreeMap<String, String>) -> Option<MediaPlayback> {
    RELAY.get()?.open(source, headers)
}

/// 本地媒体中继：持有存活会话表与监听地址前缀。
pub(crate) struct MediaRelay {
    base: Mutex<Option<String>>,
    sessions: Mutex<HashMap<String, Arc<MediaSession>>>,
    next_session: AtomicU64,
}

impl MediaRelay {
    fn new() -> Self {
        Self {
            base: Mutex::new(None),
            sessions: Mutex::new(HashMap::new()),
            next_session: AtomicU64::new(1),
        }
    }

    /// 监听端口确定后写入基址（`http://127.0.0.1:端口/media`）。
    pub(crate) fn set_base(&self, base: String) {
        let mut slot = self.base.lock().unwrap_or_else(PoisonError::into_inner);
        *slot = Some(base.trim_end_matches('/').to_owned());
    }

    fn open(
        self: &Arc<Self>,
        source: &str,
        headers: &BTreeMap<String, String>,
    ) -> Option<MediaPlayback> {
        let base = self
            .base
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        let source = source.trim();
        if !(source.starts_with("http://") || source.starts_with("https://")) {
            return None;
        }
        let source = source.split('#').next().unwrap_or(source);
        let session_id = self.new_session_id();
        let root_id = 1;
        let kind = if is_m3u8_url(source) {
            ResourceKind::Playlist
        } else {
            ResourceKind::Auto
        };
        let root = Arc::new(Resource {
            id: root_id,
            url: source.to_owned(),
            kind,
            name: local_name(source, kind),
            byte_range: None,
        });
        let mut state = SessionState::new(root_id);
        state.resources.insert(root_id, root);
        let session = Arc::new(MediaSession {
            id: session_id.clone(),
            headers: headers.clone(),
            state: Mutex::new(state),
        });
        self.sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session_id.clone(), Arc::clone(&session));
        let local_url = format!("{base}/{session_id}/{root_id}/{}", local_name(source, kind));
        Some(MediaPlayback {
            relay: Arc::clone(self),
            session_id,
            session,
            local_url,
        })
    }

    fn new_session_id(&self) -> String {
        let counter = self.next_session.fetch_add(1, Ordering::Relaxed);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos() as u64);
        let mut id = String::with_capacity(32);
        for round in 0..2_u64 {
            let mut hasher = RandomState::new().build_hasher();
            counter.hash(&mut hasher);
            now.hash(&mut hasher);
            round.hash(&mut hasher);
            std::process::id().hash(&mut hasher);
            let _ = write!(id, "{:016x}", hasher.finish());
        }
        id
    }

    /// `/media/...` 请求入口；路径不合法或会话已释放时返回 404。
    pub(crate) fn handle(&self, request: &ServerRequest) -> Response {
        if !request.method.eq_ignore_ascii_case("GET")
            && !request.method.eq_ignore_ascii_case("HEAD")
        {
            return Response::text(405, "text/plain", "method not allowed");
        }
        let Some(rest) = request.path.strip_prefix(MEDIA_PREFIX) else {
            return Response::text(404, "text/plain", "not found");
        };
        let mut parts = rest.splitn(3, '/');
        let (Some(session_id), Some(resource_id), Some(_name)) =
            (parts.next(), parts.next(), parts.next())
        else {
            return Response::text(404, "text/plain", "not found");
        };
        let Ok(resource_id) = resource_id.parse::<u64>() else {
            return Response::text(404, "text/plain", "not found");
        };
        let session = self
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(session_id)
            .cloned();
        let Some(session) = session else {
            return Response::text(404, "text/plain", "not found");
        };
        let Some(resource) = session.with_state(|state| state.resources.get(&resource_id).cloned())
        else {
            return Response::text(404, "text/plain", "not found");
        };
        let Some(base) = self
            .base
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        else {
            return Response::text(503, "text/plain", "relay not ready");
        };
        serve_resource(&session, &resource, &base, request)
    }
}

/// 一次点播会话的句柄；丢弃时从会话表移除。
pub(crate) struct MediaPlayback {
    relay: Arc<MediaRelay>,
    session_id: String,
    session: Arc<MediaSession>,
    local_url: String,
}

impl MediaPlayback {
    pub(crate) fn local_url(&self) -> &str {
        &self.local_url
    }

    /// 已缓冲到的位置（秒）：HLS 按已取完分段的连续时间线，直链按字节覆盖比例换算。
    pub(crate) fn buffered_seconds(&self, position: f64, duration: f64) -> Option<f64> {
        self.session.buffered_seconds(position, duration)
    }
}

impl std::fmt::Debug for MediaPlayback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaPlayback")
            .field("url", &self.local_url)
            .finish_non_exhaustive()
    }
}

impl Drop for MediaPlayback {
    fn drop(&mut self) {
        self.relay
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.session_id);
    }
}

struct MediaSession {
    id: String,
    headers: BTreeMap<String, String>,
    state: Mutex<SessionState>,
}

impl MediaSession {
    fn with_state<T>(&self, run: impl FnOnce(&mut SessionState) -> T) -> T {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        run(&mut state)
    }

    fn buffered_seconds(&self, position: f64, duration: f64) -> Option<f64> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.vod && !state.spans.is_empty() {
            let total = state.duration.filter(|total| *total > 0.0)?;
            // 进度或分段变化后才重算合并区间；逐帧查询只做一次二分。
            let ranges = state.refresh_buffer_ranges();
            let index = ranges.partition_point(|&(_, end)| end <= position);
            if let Some(&(start, end)) = ranges.get(index)
                && start <= position + 0.5
            {
                let fraction = (end / total).clamp(0.0, 1.0);
                return Some(duration * fraction);
            }
            return None;
        }
        let progress = state.progress.get(&state.root)?;
        let fraction = match progress.total {
            Some(total) if total > 0 => {
                if progress.eof {
                    1.0
                } else {
                    (progress.covered_within(0, total) as f64 / total as f64).clamp(0.0, 1.0)
                }
            }
            _ if progress.eof => 1.0,
            _ => return None,
        };
        if fraction <= 0.0 {
            return None;
        }
        Some(duration * fraction)
    }
}

struct SessionState {
    root: u64,
    next_resource: u64,
    resources: HashMap<u64, Arc<Resource>>,
    keys: HashMap<ResourceKey, u64>,
    spans: HashMap<u64, SegmentSpan>,
    progress: HashMap<u64, ByteProgress>,
    duration: Option<f64>,
    /// 媒体列表出现过 `EXT-X-ENDLIST` 或 `PLAYLIST-TYPE:VOD`：点播才统计时间线进度。
    vod: bool,
    /// 已缓冲区间缓存（秒，起止；按开始时间升序、已合并）。
    buffer_ranges: Vec<(f64, f64)>,
    /// 进度、分段或时长变化后置脏；下次查询重算缓存。
    buffer_dirty: bool,
}

impl SessionState {
    fn new(root: u64) -> Self {
        Self {
            root,
            next_resource: root + 1,
            resources: HashMap::new(),
            keys: HashMap::new(),
            spans: HashMap::new(),
            progress: HashMap::new(),
            duration: None,
            vod: false,
            buffer_ranges: Vec::new(),
            buffer_dirty: true,
        }
    }

    /// 合并后的已缓冲区间；只在状态变脏时重算。
    fn refresh_buffer_ranges(&mut self) -> &[(f64, f64)] {
        if self.buffer_dirty {
            let mut covered: Vec<(f64, f64)> = Vec::new();
            for (&resource_id, span) in &self.spans {
                let Some(resource) = self.resources.get(&resource_id) else {
                    continue;
                };
                let fraction = segment_fraction(resource, self.progress.get(&resource_id));
                if fraction <= 0.0 {
                    continue;
                }
                let length = (span.end - span.start).max(0.0);
                covered.push((span.start, span.start + length * fraction));
            }
            covered.sort_by(|left, right| left.0.total_cmp(&right.0));
            let mut merged: Vec<(f64, f64)> = Vec::with_capacity(covered.len());
            for (start, end) in covered {
                if let Some(last) = merged.last_mut()
                    && start <= last.1 + 0.01
                {
                    if end > last.1 {
                        last.1 = end;
                    }
                } else {
                    merged.push((start, end));
                }
            }
            self.buffer_ranges = merged;
            self.buffer_dirty = false;
        }
        &self.buffer_ranges
    }
}

struct Resource {
    id: u64,
    url: String,
    kind: ResourceKind,
    name: String,
    /// HLS `EXT-X-BYTERANGE` 给分段划定的字节窗口（offset, length）。
    byte_range: Option<(u64, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ResourceKind {
    /// 根地址：还不知道是播放列表还是直连媒体。
    Auto,
    /// HLS 主/媒体/变体播放列表：取回后重写 URI。
    Playlist,
    /// HLS 媒体分段：按时间线记录覆盖。
    Segment,
    /// 初始化段/字幕/低延迟分片等普通媒体资源：只透传。
    Media,
    /// 加密密钥等小文件：只透传。
    Key,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ResourceKey {
    url: String,
    kind: ResourceKind,
    range: Option<(u64, u64)>,
}

#[derive(Debug, Clone, Copy)]
struct SegmentSpan {
    start: f64,
    end: f64,
}

#[derive(Debug, Default, Clone)]
struct ByteProgress {
    total: Option<u64>,
    ranges: Vec<(u64, u64)>,
    eof: bool,
}

impl ByteProgress {
    fn record(&mut self, start: u64, length: u64) {
        if length == 0 {
            return;
        }
        let end = start.saturating_add(length);
        self.ranges.push((start, end));
        self.ranges.sort_unstable();
        let mut merged: Vec<(u64, u64)> = Vec::with_capacity(self.ranges.len());
        for (range_start, range_end) in self.ranges.drain(..) {
            if let Some(last) = merged.last_mut()
                && range_start <= last.1
            {
                if range_end > last.1 {
                    last.1 = range_end;
                }
            } else {
                merged.push((range_start, range_end));
            }
        }
        self.ranges = merged;
    }

    fn covered_within(&self, start: u64, length: u64) -> u64 {
        let end = start.saturating_add(length);
        self.ranges
            .iter()
            .map(|&(range_start, range_end)| {
                let low = range_start.max(start);
                let high = range_end.min(end);
                high.saturating_sub(low)
            })
            .sum()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackMode {
    /// 直链媒体：按字节覆盖比例换算缓冲进度。
    Direct,
    /// HLS 分段：按时间线记录完成度。
    Segment,
    /// 初始化段/密钥等：不记录。
    None,
}

fn serve_resource(
    session: &Arc<MediaSession>,
    resource: &Arc<Resource>,
    base: &str,
    request: &ServerRequest,
) -> Response {
    match resource.kind {
        ResourceKind::Playlist => serve_playlist(session, resource, base),
        ResourceKind::Auto if is_m3u8_url(&resource.url) => serve_playlist(session, resource, base),
        ResourceKind::Auto => serve_auto(session, resource, base, request),
        ResourceKind::Segment => serve_stream(session, resource, request, TrackMode::Segment),
        ResourceKind::Media | ResourceKind::Key => {
            serve_stream(session, resource, request, TrackMode::None)
        }
    }
}

fn http_client() -> Option<pholix_net::http::HttpClient> {
    crate::catalog::media_client().ok()
}

/// 上游请求头：原起播请求头 + 禁止压缩（保证字节与 `Content-Length` 对齐）+ 客户端 Range。
fn relay_headers(session: &MediaSession, range: Option<&str>) -> BTreeMap<String, String> {
    let mut headers = session.headers.clone();
    headers.retain(|name, _| {
        !name.eq_ignore_ascii_case("accept-encoding")
            && (range.is_none() || !name.eq_ignore_ascii_case("range"))
    });
    headers.insert("Accept-Encoding".to_owned(), "identity".to_owned());
    if let Some(range) = range {
        headers.insert("Range".to_owned(), range.to_owned());
    }
    headers
}

fn header_of<'a>(headers: &'a BTreeMap<String, Vec<String>>, name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .and_then(|(_, values)| values.first())
        .map(String::as_str)
}

fn parse_content_range(value: &str) -> Option<(u64, u64, Option<u64>)> {
    let rest = value.trim().strip_prefix("bytes ")?;
    let (range, total) = rest.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let start = start.trim().parse::<u64>().ok()?;
    let end = end.trim().parse::<u64>().ok()?;
    let total = match total.trim() {
        "*" => None,
        other => Some(other.parse::<u64>().ok()?),
    };
    (end >= start).then_some((start, end, total))
}

fn guess_content_type(url: &str) -> String {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    let content_type = if path.ends_with(".m3u8") || path.ends_with(".m3u") {
        "application/vnd.apple.mpegurl"
    } else if path.ends_with(".ts") {
        "video/mp2t"
    } else if path.ends_with(".m4s") || path.ends_with(".mp4") || path.ends_with(".m4v") {
        "video/mp4"
    } else if path.ends_with(".m4a") || path.ends_with(".aac") {
        "audio/mp4"
    } else if path.ends_with(".mp3") {
        "audio/mpeg"
    } else if path.ends_with(".vtt") {
        "text/vtt"
    } else {
        "application/octet-stream"
    };
    content_type.to_owned()
}

fn is_m3u8_url(url: &str) -> bool {
    // 宿主代理的 m3u8 路径固定是 `/proxy`，类型在 `do=m3u8` 里；判定与 `looks_like_media_url` 共用一处。
    if super::super::playback::proxy_media_kind(url)
        == Some(super::super::playback::ProxyMedia::Playlist)
    {
        return true;
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".m3u8") || lower.ends_with(".m3u")
}

fn local_name(url: &str, kind: ResourceKind) -> String {
    let raw = url::Url::parse(url)
        .ok()
        .and_then(|parsed| {
            parsed
                .path_segments()
                .and_then(|mut segments| segments.next_back())
                .map(str::to_owned)
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "media".to_owned());
    let mut clean: String = raw
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if clean.starts_with('.') {
        clean.insert(0, 'm');
    }
    if clean.len() > 80 {
        clean.truncate(64);
    }
    let has_ext = clean
        .rsplit_once('.')
        .is_some_and(|(_, ext)| !ext.is_empty());
    match kind {
        ResourceKind::Playlist => {
            if clean.to_ascii_lowercase().ends_with(".m3u8") {
                clean
            } else if let Some((stem, _)) = clean.rsplit_once('.') {
                format!("{stem}.m3u8")
            } else {
                format!("{clean}.m3u8")
            }
        }
        ResourceKind::Segment => {
            if has_ext {
                clean
            } else {
                format!("{clean}.ts")
            }
        }
        ResourceKind::Auto | ResourceKind::Media | ResourceKind::Key => {
            if has_ext {
                clean
            } else {
                format!("{clean}.bin")
            }
        }
    }
}

fn local_url(base: &str, session_id: &str, resource: &Resource) -> String {
    format!("{base}/{session_id}/{}/{}", resource.id, resource.name)
}

fn register_resource(
    session: &Arc<MediaSession>,
    base: &str,
    url: &str,
    kind: ResourceKind,
    byte_range: Option<(u64, u64)>,
) -> (u64, String) {
    session.with_state(|state| {
        let key = ResourceKey {
            url: url.to_owned(),
            kind,
            range: byte_range,
        };
        if let Some(&id) = state.keys.get(&key)
            && let Some(resource) = state.resources.get(&id)
        {
            return (id, local_url(base, &session.id, resource));
        }
        let id = state.next_resource;
        state.next_resource += 1;
        let name = local_name(url, kind);
        let resource = Arc::new(Resource {
            id,
            url: url.to_owned(),
            kind,
            name,
            byte_range,
        });
        let output = local_url(base, &session.id, &resource);
        state.keys.insert(key, id);
        state.resources.insert(id, resource);
        (id, output)
    })
}

fn serve_playlist(session: &Arc<MediaSession>, resource: &Resource, base: &str) -> Response {
    let Some(client) = http_client() else {
        return Response::text(502, "text/plain", "network unavailable");
    };
    let request = Request {
        url: resource.url.clone(),
        options: RequestOptions {
            headers: relay_headers(session, None),
            timeout_ms: PLAYLIST_TIMEOUT_MS,
            ..RequestOptions::default()
        },
    };
    let response = match client.execute(&request) {
        Ok(response) => response,
        Err(error) => return Response::text(502, "text/plain", error.to_string()),
    };
    let content_type = response
        .header("content-type")
        .unwrap_or("application/vnd.apple.mpegurl")
        .to_owned();
    if !(200..300).contains(&response.status) {
        return Response::bytes(response.status, &content_type, response.body);
    }
    if response.body.len() > MAX_PLAYLIST_BYTES {
        return Response::text(502, "text/plain", "playlist too large");
    }
    let text = String::from_utf8_lossy(&response.body).into_owned();
    if !text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("#EXTM3U")
    {
        return Response::bytes(response.status, &content_type, response.body);
    }
    let rewritten = rewrite_playlist(session, base, &response.url, &text);
    let mut reply = Response::text(200, "application/vnd.apple.mpegurl", rewritten);
    reply
        .headers
        .insert("Cache-Control".to_owned(), "no-store".to_owned());
    reply
}

fn serve_auto(
    session: &Arc<MediaSession>,
    resource: &Arc<Resource>,
    base: &str,
    request: &ServerRequest,
) -> Response {
    let Some(client) = http_client() else {
        return Response::text(502, "text/plain", "network unavailable");
    };
    let head_only = request.method.eq_ignore_ascii_case("HEAD");
    let range = request.headers.get("range").map(String::as_str);
    let upstream_request = Request {
        url: resource.url.clone(),
        options: RequestOptions {
            method: if head_only {
                "HEAD".to_owned()
            } else {
                "GET".to_owned()
            },
            headers: relay_headers(session, range),
            timeout_ms: STREAM_TIMEOUT_MS,
            ..RequestOptions::default()
        },
    };
    let upstream = match client.open_stream(&upstream_request) {
        Ok(stream) => stream,
        Err(error) => return Response::text(502, "text/plain", error.to_string()),
    };
    let content_type = header_of(&upstream.headers, "content-type")
        .unwrap_or("")
        .to_owned();
    let lower = content_type.to_ascii_lowercase();
    let is_playlist = lower.contains("mpegurl") || lower.contains("m3u");
    if !head_only && is_playlist && (200..300).contains(&upstream.status) {
        return read_and_rewrite_playlist(session, base, upstream, &content_type);
    }
    stream_response(session, resource, request, upstream, TrackMode::Direct)
}

fn read_and_rewrite_playlist(
    session: &Arc<MediaSession>,
    base: &str,
    mut upstream: HttpStream,
    content_type: &str,
) -> Response {
    let playlist_url = upstream.url.clone();
    let mut body = Vec::new();
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        match upstream.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                if body.len() + read > MAX_PLAYLIST_BYTES {
                    return Response::text(502, "text/plain", "playlist too large");
                }
                body.extend_from_slice(&buffer[..read]);
            }
            Err(error) => return Response::text(502, "text/plain", error.to_string()),
        }
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    if !text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("#EXTM3U")
    {
        let fallback = if content_type.is_empty() {
            "application/octet-stream"
        } else {
            content_type
        };
        return Response::bytes(200, fallback, body);
    }
    let rewritten = rewrite_playlist(session, base, &playlist_url, &text);
    let mut reply = Response::text(200, "application/vnd.apple.mpegurl", rewritten);
    reply
        .headers
        .insert("Cache-Control".to_owned(), "no-store".to_owned());
    reply
}

fn serve_stream(
    session: &Arc<MediaSession>,
    resource: &Arc<Resource>,
    request: &ServerRequest,
    track: TrackMode,
) -> Response {
    let Some(client) = http_client() else {
        return Response::text(502, "text/plain", "network unavailable");
    };
    let head_only = request.method.eq_ignore_ascii_case("HEAD");
    let range = request.headers.get("range").map(String::as_str);
    let upstream_request = Request {
        url: resource.url.clone(),
        options: RequestOptions {
            method: if head_only {
                "HEAD".to_owned()
            } else {
                "GET".to_owned()
            },
            headers: relay_headers(session, range),
            timeout_ms: STREAM_TIMEOUT_MS,
            ..RequestOptions::default()
        },
    };
    let upstream = match client.open_stream(&upstream_request) {
        Ok(stream) => stream,
        Err(error) => return Response::text(502, "text/plain", error.to_string()),
    };
    stream_response(session, resource, request, upstream, track)
}

fn stream_response(
    session: &Arc<MediaSession>,
    resource: &Resource,
    request: &ServerRequest,
    upstream: HttpStream,
    track: TrackMode,
) -> Response {
    let status = upstream.status;
    let content_type = header_of(&upstream.headers, "content-type")
        .map(str::to_owned)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| guess_content_type(&resource.url));
    let content_length = header_of(&upstream.headers, "content-length")
        .and_then(|value| value.trim().parse::<u64>().ok());
    let content_range = header_of(&upstream.headers, "content-range").map(str::to_owned);
    if status != 200 && status != 206 {
        let mut upstream = upstream;
        let mut body = Vec::new();
        let mut buffer = [0_u8; 8 * 1024];
        while body.len() < MAX_ERROR_BODY {
            match upstream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    let room = MAX_ERROR_BODY.saturating_sub(body.len());
                    body.extend_from_slice(&buffer[..read.min(room)]);
                }
            }
        }
        let mut response = Response::bytes(status, &content_type, body);
        if let Some(range) = content_range {
            response.headers.insert("Content-Range".to_owned(), range);
        }
        return response;
    }
    let parsed = content_range.as_deref().and_then(parse_content_range);
    let (cursor, total, length) = if status == 206 {
        match parsed {
            Some((start, end, total)) => (
                start,
                total.or(content_length),
                Some(end.saturating_sub(start).saturating_add(1)),
            ),
            None => (0, content_length, content_length),
        }
    } else {
        (0, content_length, content_length)
    };
    let head_only = request.method.eq_ignore_ascii_case("HEAD");
    if !head_only && track != TrackMode::None {
        let resource_id = resource.id;
        session.with_state(|state| {
            let progress = state.progress.entry(resource_id).or_default();
            if let Some(total) = total {
                progress.total = Some(progress.total.map_or(total, |old| old.max(total)));
            }
            state.buffer_dirty = true;
        });
    }
    let mut headers = BTreeMap::new();
    if let Some(range) = content_range {
        headers.insert("Content-Range".to_owned(), range);
    }
    for (name, canonical) in [
        ("accept-ranges", "Accept-Ranges"),
        ("last-modified", "Last-Modified"),
        ("etag", "ETag"),
        ("cache-control", "Cache-Control"),
    ] {
        if let Some(value) = header_of(&upstream.headers, name) {
            headers.insert(canonical.to_owned(), value.to_owned());
        }
    }
    let stream_length = if status == 206 {
        length
    } else {
        content_length
    };
    let mut response = if head_only {
        Response::stream(status, &content_type, stream_length, io::empty())
    } else {
        let reader = TrackedReader {
            upstream,
            session: Arc::clone(session),
            resource: resource.id,
            track,
            cursor,
            status,
        };
        Response::stream(status, &content_type, stream_length, reader)
    };
    response.headers = headers;
    response
}

struct TrackedReader {
    upstream: HttpStream,
    session: Arc<MediaSession>,
    resource: u64,
    track: TrackMode,
    cursor: u64,
    status: u16,
}

impl Read for TrackedReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self
            .upstream
            .read(buffer)
            .map_err(|error| io::Error::other(error.to_string()))?;
        if read == 0 {
            if self.track != TrackMode::None && self.status == 200 {
                let resource = self.resource;
                self.session.with_state(|state| {
                    state.progress.entry(resource).or_default().eof = true;
                    state.buffer_dirty = true;
                });
            }
            return Ok(0);
        }
        let start = self.cursor;
        self.cursor += read as u64;
        if self.track != TrackMode::None {
            let resource = self.resource;
            self.session.with_state(|state| {
                state
                    .progress
                    .entry(resource)
                    .or_default()
                    .record(start, read as u64);
                state.buffer_dirty = true;
            });
        }
        Ok(read)
    }
}

fn segment_fraction(resource: &Resource, progress: Option<&ByteProgress>) -> f64 {
    let Some(progress) = progress else {
        return 0.0;
    };
    let (window_start, window_len) = match resource.byte_range {
        Some((offset, length)) => (offset, length),
        None => match progress.total {
            Some(total) if total > 0 => (0, total),
            _ => return if progress.eof { 1.0 } else { 0.0 },
        },
    };
    if window_len == 0 {
        return 0.0;
    }
    if resource.byte_range.is_none() && progress.eof {
        return 1.0;
    }
    let covered = progress.covered_within(window_start, window_len);
    (covered as f64 / window_len as f64).clamp(0.0, 1.0)
}

/// 相对播放列表地址解析 URI；非 http(s)（如 `skd://`）原样保留。
fn resolve_uri(base: &url::Url, uri: &str) -> Option<String> {
    let uri = uri.trim();
    if uri.is_empty() {
        return None;
    }
    let joined = base.join(uri).ok()?;
    matches!(joined.scheme(), "http" | "https").then(|| joined.to_string())
}

fn find_uri_attr(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(found) = text[from..].find("URI=\"") {
        let index = from + found;
        let boundary = index == 0 || matches!(bytes[index - 1], b':' | b',');
        if boundary {
            return Some(index);
        }
        from = index + 1;
    }
    None
}

fn rewrite_uri_attr(line: &str, mut map: impl FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(index) = find_uri_attr(rest) {
        out.push_str(&rest[..index + 5]);
        let after = &rest[index + 5..];
        if let Some(end) = after.find('"') {
            out.push_str(&map(&after[..end]));
            out.push('"');
            rest = &after[end + 1..];
        } else {
            out.push_str(after);
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn rewrite_playlist(
    session: &Arc<MediaSession>,
    base: &str,
    playlist_url: &str,
    text: &str,
) -> String {
    let Ok(base_url) = url::Url::parse(playlist_url) else {
        return text.to_owned();
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = String::with_capacity(text.len() + 512);
    let mut pending_duration: Option<f64> = None;
    let mut pending_range: Option<(Option<u64>, u64)> = None;
    let mut variant_next = false;
    let mut cursor = 0.0_f64;
    let mut saw_segment = false;
    let mut endlist = false;
    let mut playlist_vod = false;
    let mut last_range_end: HashMap<String, u64> = HashMap::new();

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let seconds = rest.split(',').next().unwrap_or_default().trim();
            pending_duration = seconds
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite() && *value >= 0.0);
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            let value = rest.trim();
            let (length, offset) = match value.split_once('@') {
                Some((length, offset)) => (length.trim(), Some(offset.trim())),
                None => (value, None),
            };
            if let Ok(length) = length.parse::<u64>()
                && length > 0
            {
                pending_range =
                    Some((offset.and_then(|offset| offset.parse::<u64>().ok()), length));
            }
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if line.starts_with("#EXT-X-STREAM-INF:") {
            variant_next = true;
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if line.starts_with("#EXT-X-ENDLIST") {
            endlist = true;
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-PLAYLIST-TYPE:") {
            if rest.trim().eq_ignore_ascii_case("VOD") {
                playlist_vod = true;
            }
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if line.starts_with("#EXT-X-MEDIA:")
            || line.starts_with("#EXT-X-I-FRAME-STREAM-INF:")
            || line.starts_with("#EXT-X-KEY:")
            || line.starts_with("#EXT-X-SESSION-KEY:")
            || line.starts_with("#EXT-X-MAP:")
            || line.starts_with("#EXT-X-PART:")
            || line.starts_with("#EXT-X-PRELOAD-HINT:")
        {
            let is_media =
                line.starts_with("#EXT-X-MEDIA:") || line.starts_with("#EXT-X-I-FRAME-STREAM-INF:");
            let is_key = line.starts_with("#EXT-X-KEY:") || line.starts_with("#EXT-X-SESSION-KEY:");
            let rewritten = rewrite_uri_attr(line, |uri| {
                let Some(resolved) = resolve_uri(&base_url, uri) else {
                    return uri.to_owned();
                };
                let kind = if is_media {
                    if is_m3u8_url(&resolved) || line.starts_with("#EXT-X-I-FRAME-STREAM-INF:") {
                        ResourceKind::Playlist
                    } else {
                        ResourceKind::Media
                    }
                } else if is_key {
                    ResourceKind::Key
                } else {
                    ResourceKind::Media
                };
                register_resource(session, base, &resolved, kind, None).1
            });
            out.push_str(&rewritten);
            out.push('\n');
            continue;
        }
        if line.starts_with('#') {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let Some(resolved) = resolve_uri(&base_url, line) else {
            out.push_str(line);
            out.push('\n');
            continue;
        };
        if variant_next {
            variant_next = false;
            let (_, local) =
                register_resource(session, base, &resolved, ResourceKind::Playlist, None);
            out.push_str(&local);
            out.push('\n');
            continue;
        }
        let duration = pending_duration.take().unwrap_or(0.0);
        let byte_range = pending_range.take().map(|(offset, length)| {
            let start = offset
                .unwrap_or_else(|| last_range_end.get(&resolved).copied().unwrap_or_default());
            last_range_end.insert(resolved.clone(), start.saturating_add(length));
            (start, length)
        });
        let (resource_id, local) =
            register_resource(session, base, &resolved, ResourceKind::Segment, byte_range);
        let start = cursor;
        let end = cursor + duration.max(0.0);
        cursor = end;
        saw_segment = true;
        session.with_state(|state| {
            state.spans.insert(resource_id, SegmentSpan { start, end });
            state.buffer_dirty = true;
        });
        out.push_str(&local);
        out.push('\n');
    }
    if saw_segment {
        session.with_state(|state| {
            if state.duration.is_none_or(|duration| cursor > duration) {
                state.duration = Some(cursor);
            }
            state.vod = endlist || playlist_vod;
            state.buffer_dirty = true;
        });
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    /// 宿主代理地址的媒体类型在 `do=` 里：m3u8 要被认成播放列表，否则中继按普通资源处理、播放器选错引擎。
    #[test]
    fn proxy_m3u8_url_is_a_playlist() {
        assert!(super::is_m3u8_url(
            "http://127.0.0.1:9978/proxy?do=m3u8&siteKey=huashu&url=https%3A%2F%2Fa.b%2Fx.m3u8"
        ));
        assert!(!super::is_m3u8_url(
            "http://127.0.0.1:9978/proxy?do=seg&url=x.ts"
        ));
        assert!(!super::is_m3u8_url("http://127.0.0.1:9978/proxy?do=ck"));
    }

    use std::io::Write as _;
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::thread;
    use std::time::Duration;

    use pholix_net::http::{ClientConfig, HttpClient, HttpResponse};

    use super::*;

    const VOD: &str = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:2\n#EXTINF:2.0,\nseg0.ts\n#EXTINF:2.0,\nseg1.ts\n#EXTINF:1.0,\nseg2.ts\n#EXT-X-ENDLIST\n";
    const MASTER: &str = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"zh\",DEFAULT=YES,URI=\"audio.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=800000,AUDIO=\"audio\"\nvideo/index.m3u8\n";
    const AUDIO: &str = "#EXTM3U\n#EXTINF:2.0,\na0.ts\n#EXT-X-ENDLIST\n";
    const VIDEO: &str = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"../key.key\"\n#EXTINF:2.0,\nseg0.ts\n#EXT-X-ENDLIST\n";
    const LIVE: &str = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2.0,\nseg0.ts\n";
    const BYTERANGE: &str = "#EXTM3U\n#EXTINF:1.0,\n#EXT-X-BYTERANGE:100@0\nblob.ts\n#EXTINF:1.0,\n#EXT-X-BYTERANGE:100\nblob.ts\n#EXT-X-ENDLIST\n";

    struct Origin {
        addr: SocketAddr,
    }

    impl Origin {
        fn start() -> Self {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let addr = listener.local_addr().unwrap();
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else {
                        break;
                    };
                    thread::spawn(move || serve_origin(&mut stream));
                }
            });
            Self { addr }
        }

        fn url(&self, path: &str) -> String {
            format!("http://{}/{}", self.addr, path.trim_start_matches('/'))
        }
    }

    fn parse_range(value: &str) -> Option<(u64, Option<u64>)> {
        let rest = value.trim().strip_prefix("bytes=")?;
        let (start, end) = rest.split_once('-')?;
        let start = start.trim().parse::<u64>().ok()?;
        let end = (!end.trim().is_empty())
            .then(|| end.trim().parse::<u64>().ok())
            .flatten();
        Some((start, end))
    }

    fn serve_origin(stream: &mut TcpStream) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut head = Vec::new();
        let mut buffer = [0_u8; 1024];
        loop {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => return,
                Ok(read) => {
                    head.extend_from_slice(&buffer[..read]);
                    if head.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                    if head.len() > 16 * 1024 {
                        return;
                    }
                }
            }
        }
        let text = String::from_utf8_lossy(&head);
        let mut lines = text.split("\r\n");
        let mut request_line = lines.next().unwrap_or_default().split_whitespace();
        let method = request_line.next().unwrap_or("GET").to_owned();
        let target = request_line.next().unwrap_or("/").to_owned();
        let path = target.split('?').next().unwrap_or("/").to_owned();
        let mut range = None;
        for line in lines {
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("range")
            {
                range = parse_range(value);
            }
        }
        let playlist = match path.as_str() {
            "/vod.m3u8" => Some(VOD),
            "/master.m3u8" => Some(MASTER),
            "/audio.m3u8" => Some(AUDIO),
            "/video/index.m3u8" => Some(VIDEO),
            "/live.m3u8" => Some(LIVE),
            "/byterange.m3u8" => Some(BYTERANGE),
            _ => None,
        };
        if let Some(playlist) = playlist {
            write_origin_response(
                stream,
                200,
                "application/vnd.apple.mpegurl",
                playlist.as_bytes(),
                None,
                method == "HEAD",
            );
            return;
        }
        let name = path.rsplit('/').next().unwrap_or("");
        let body: Vec<u8> = match name {
            "seg0.ts" => vec![b'a'; 1000],
            "seg1.ts" => vec![b'b'; 2000],
            "seg2.ts" => vec![b'c'; 3000],
            "a0.ts" => vec![b'd'; 500],
            "blob.ts" => (0..200).map(|index| index as u8).collect(),
            "key.key" => b"0123456789abcdef".to_vec(),
            "movie.mp4" => (0..10_000).map(|index| (index % 251) as u8).collect(),
            _ => {
                write_origin_response(stream, 404, "text/plain", b"missing", None, false);
                return;
            }
        };
        let content_type = if name.ends_with(".ts") {
            "video/mp2t"
        } else if name.ends_with(".mp4") {
            "video/mp4"
        } else {
            "application/octet-stream"
        };
        if let Some((start, end)) = range {
            let total = body.len() as u64;
            if start >= total {
                write_origin_response(
                    stream,
                    416,
                    "text/plain",
                    b"",
                    Some(format!("bytes */{total}")),
                    false,
                );
                return;
            }
            let end = end.unwrap_or(total - 1).min(total - 1);
            let slice = &body[start as usize..=end as usize];
            write_origin_response(
                stream,
                206,
                content_type,
                slice,
                Some(format!("bytes {start}-{end}/{total}")),
                method == "HEAD",
            );
        } else {
            write_origin_response(stream, 200, content_type, &body, None, method == "HEAD");
        }
    }

    fn write_origin_response(
        stream: &mut TcpStream,
        status: u16,
        content_type: &str,
        body: &[u8],
        content_range: Option<String>,
        head_only: bool,
    ) {
        let reason = match status {
            200 => "OK",
            206 => "Partial Content",
            416 => "Range Not Satisfiable",
            _ => "Not Found",
        };
        let mut head = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n",
            body.len()
        );
        if let Some(range) = content_range {
            head.push_str(&format!("Content-Range: {range}\r\n"));
        }
        head.push_str("\r\n");
        let _ = stream.write_all(head.as_bytes());
        if !head_only {
            let _ = stream.write_all(body);
        }
    }

    fn start_relay() -> (Arc<MediaRelay>, u16) {
        let relay = Arc::new(MediaRelay::new());
        let handler_relay = Arc::clone(&relay);
        let server = pholix_server::serve(Arc::new(move |request: ServerRequest| {
            if request.path.starts_with("/media/") {
                handler_relay.handle(&request)
            } else {
                Response::text(404, "text/plain", "not found")
            }
        }))
        .unwrap();
        let port = server.addr().port();
        relay.set_base(format!("http://127.0.0.1:{port}/media"));
        (relay, port)
    }

    fn client() -> HttpClient {
        HttpClient::new(&ClientConfig::default()).unwrap()
    }

    fn get(client: &HttpClient, url: &str) -> HttpResponse {
        client.execute(&Request::new(url)).unwrap()
    }

    fn get_range(client: &HttpClient, url: &str, range: &str) -> HttpResponse {
        let mut request = Request::new(url);
        request
            .options
            .headers
            .insert("Range".to_owned(), range.to_owned());
        client.execute(&request).unwrap()
    }

    fn playlist_uris(body: &str) -> Vec<String> {
        body.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn hls_playlist_is_rewritten_and_buffered_progress_follows_segments() {
        let origin = Origin::start();
        let (relay, port) = start_relay();
        let playback = relay
            .open(&origin.url("vod.m3u8"), &BTreeMap::new())
            .unwrap();
        let local = playback.local_url().to_owned();
        assert!(local.starts_with(&format!("http://127.0.0.1:{port}/media/")));
        assert!(local.ends_with(".m3u8"), "{local}");

        let client = client();
        let playlist = get(&client, &local);
        assert_eq!(playlist.status, 200);
        assert!(playlist.header("content-type").unwrap().contains("mpegurl"));
        let text = playlist.text();
        assert!(text.contains("#EXT-X-ENDLIST"));
        let segments = playlist_uris(&text);
        assert_eq!(segments.len(), 3, "{text}");
        for segment in &segments {
            assert!(
                segment.starts_with(&format!("http://127.0.0.1:{port}/media/")),
                "{segment}"
            );
            assert!(segment.ends_with(".ts"), "{segment}");
        }

        assert_eq!(playback.buffered_seconds(0.0, 5.0), None);
        // 分段只下了一小段：缓冲时间按字节比例推进。
        let partial = get_range(&client, &segments[0], "bytes=0-99");
        assert_eq!(partial.status, 206);
        assert_eq!(partial.body.len(), 100);
        let partial_buffered = playback.buffered_seconds(0.0, 5.0).unwrap();
        assert!((partial_buffered - 0.2).abs() < 0.01, "{partial_buffered}");

        let first = get(&client, &segments[0]);
        assert_eq!(first.status, 200);
        assert_eq!(first.body.len(), 1000);
        let after_first = playback.buffered_seconds(0.0, 5.0).unwrap();
        assert!((after_first - 2.0).abs() < 0.01, "{after_first}");

        let _second = get(&client, &segments[1]);
        let after_second = playback.buffered_seconds(2.5, 5.0).unwrap();
        assert!((after_second - 4.0).abs() < 0.01, "{after_second}");

        let _third = get(&client, &segments[2]);
        let full = playback.buffered_seconds(4.5, 5.0).unwrap();
        assert!((full - 5.0).abs() < 0.01, "{full}");

        drop(playback);
        assert_eq!(get(&client, &local).status, 404, "会话释放后本地地址失效");
    }

    #[test]
    fn master_playlist_rewrites_variant_audio_and_key_uris() {
        let origin = Origin::start();
        let (relay, port) = start_relay();
        let playback = relay
            .open(&origin.url("master.m3u8"), &BTreeMap::new())
            .unwrap();
        let client = client();
        let master = get(&client, playback.local_url()).text();
        assert!(
            master.contains(&format!("URI=\"http://127.0.0.1:{port}/media/")),
            "{master}"
        );
        assert!(!master.contains("URI=\"audio.m3u8\""), "{master}");
        let variant = playlist_uris(&master);
        assert_eq!(variant.len(), 1, "{master}");
        assert!(variant[0].ends_with("index.m3u8"), "{variant:?}");
        let audio_uri = master
            .lines()
            .find(|line| line.starts_with("#EXT-X-MEDIA:"))
            .and_then(|line| line.split("URI=\"").nth(1))
            .and_then(|rest| rest.split('"').next())
            .unwrap()
            .to_owned();
        assert!(audio_uri.ends_with("audio.m3u8"), "{audio_uri}");

        let video = get(&client, &variant[0]).text();
        assert!(
            video.contains(&format!("URI=\"http://127.0.0.1:{port}/media/")),
            "{video}"
        );
        let key_uri = video
            .lines()
            .find(|line| line.starts_with("#EXT-X-KEY:"))
            .and_then(|line| line.split("URI=\"").nth(1))
            .and_then(|rest| rest.split('"').next())
            .unwrap()
            .to_owned();
        let key = get(&client, &key_uri);
        assert_eq!(key.status, 200);
        assert_eq!(key.body, b"0123456789abcdef");

        let audio = get(&client, &audio_uri).text();
        assert_eq!(playlist_uris(&audio).len(), 1, "{audio}");
        let segment = playlist_uris(&video)[0].clone();
        assert_eq!(get(&client, &segment).body.len(), 1000);
    }

    #[test]
    fn direct_file_tracks_ranged_bytes_and_answers_head() {
        let origin = Origin::start();
        let (relay, _port) = start_relay();
        let playback = relay
            .open(&origin.url("movie.mp4"), &BTreeMap::new())
            .unwrap();
        assert!(playback.local_url().ends_with("movie.mp4"));
        let client = client();

        let partial = get_range(&client, playback.local_url(), "bytes=0-1999");
        assert_eq!(partial.status, 206);
        assert_eq!(partial.body.len(), 2000);
        assert_eq!(partial.header("content-range"), Some("bytes 0-1999/10000"));
        let buffered = playback.buffered_seconds(0.0, 10.0).unwrap();
        assert!((buffered - 2.0).abs() < 0.01, "{buffered}");

        let mut head_request = Request::new(playback.local_url());
        head_request.options.method = "HEAD".to_owned();
        let head = client.execute(&head_request).unwrap();
        assert_eq!(head.status, 200);
        assert_eq!(head.header("content-length"), Some("10000"));
        assert!(head.body.is_empty());

        let full = get(&client, playback.local_url());
        assert_eq!(full.status, 200);
        assert_eq!(full.body.len(), 10_000);
        let buffered = playback.buffered_seconds(5.0, 10.0).unwrap();
        assert!((buffered - 10.0).abs() < 0.01, "{buffered}");
    }

    #[test]
    fn live_playlist_has_no_buffered_progress() {
        let origin = Origin::start();
        let (relay, _port) = start_relay();
        let playback = relay
            .open(&origin.url("live.m3u8"), &BTreeMap::new())
            .unwrap();
        let client = client();
        let playlist = get(&client, playback.local_url()).text();
        let segments = playlist_uris(&playlist);
        assert_eq!(segments.len(), 1);
        assert_eq!(get(&client, &segments[0]).status, 200);
        assert_eq!(playback.buffered_seconds(0.0, 2.0), None);
    }

    #[test]
    fn byte_range_segments_track_their_own_window() {
        let origin = Origin::start();
        let (relay, _port) = start_relay();
        let playback = relay
            .open(&origin.url("byterange.m3u8"), &BTreeMap::new())
            .unwrap();
        let client = client();
        let playlist = get(&client, playback.local_url()).text();
        let segments = playlist_uris(&playlist);
        assert_eq!(segments.len(), 2, "{playlist}");
        assert_ne!(segments[0], segments[1], "同一 URL 的两个字节范围各自独立");

        let first = get_range(&client, &segments[0], "bytes=0-99");
        assert_eq!(first.status, 206);
        assert_eq!(first.body.len(), 100);
        let buffered = playback.buffered_seconds(0.0, 2.0).unwrap();
        assert!((buffered - 1.0).abs() < 0.01, "{buffered}");

        let second = get_range(&client, &segments[1], "bytes=100-199");
        assert_eq!(second.status, 206);
        assert_eq!(second.body.len(), 100);
        let buffered = playback.buffered_seconds(0.5, 2.0).unwrap();
        assert!((buffered - 2.0).abs() < 0.01, "{buffered}");
    }
}
