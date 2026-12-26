// P0 端到端验收用的本地语料站点（服务器部分）。
//
// 只用 `std::net`，不依赖任何第三方 crate。`scripts/fixture-site/main.rs` 把它
// 作为独立进程启动；根包的端到端测试用 [`FixtureSite::start`] 在进程内启动同一份
// 路由，并通过 [`FixtureSite::requested`] 断言应用实际发出过哪些请求。
//
// 载荷形状对齐 `pholix-spider` 的解析器：type 0 走 `plain::xml_result` 的 XML，
// type 4 走 TV `Result`/`Vod` 字段名的 JSON。

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

pub struct Request {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    range: Option<String>,
}

impl Request {
    fn param(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

pub fn serve(mut stream: TcpStream, assets: &Path, port: u16, log: &RequestLog) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut start = String::new();
    if reader.read_line(&mut start)? == 0 {
        return Ok(());
    }
    let mut parts = start.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("/").to_owned();

    let mut length = 0usize;
    let mut range = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(value) = line.split_once(':').map(|(_, value)| value.trim()) {
            if lower.starts_with("content-length:") {
                if let Ok(parsed) = value.parse() {
                    length = parsed;
                }
            } else if lower.starts_with("range:") {
                range = Some(value.to_owned());
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;

    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path, decode_query(query)),
        None => (target.as_str(), Vec::new()),
    };
    let request = Request {
        method,
        path: path.to_owned(),
        query,
        range,
    };
    log.push(&request);

    let (status, mime, bytes) = respond(&request, assets, port);
    write_response(
        &mut stream,
        &request.method,
        status,
        mime,
        &bytes,
        request.range.as_deref(),
    )
}

/// 解析单段 `Range: bytes=start-end`；越界返回 `None`。
fn byte_range(header: &str, total: usize) -> Option<(usize, usize)> {
    if total == 0 {
        return None;
    }
    let spec = header.strip_prefix("bytes=")?;
    let (start, end) = spec.split_once('-')?;
    if start.is_empty() {
        let suffix: usize = end.trim().parse().ok()?;
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: usize = start.trim().parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end.trim().is_empty() {
        total - 1
    } else {
        end.trim().parse::<usize>().ok()?.min(total - 1)
    };
    (start <= end).then_some((start, end))
}

fn decode_query(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((key, value)) => (percent_decode(key), percent_decode(value)),
            None => (percent_decode(pair), String::new()),
        })
        .collect()
}

fn percent_decode(value: &str) -> String {
    let bytes = value.replace('+', " ").into_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn write_response(
    stream: &mut TcpStream,
    method: &str,
    status: u16,
    mime: &str,
    body: &[u8],
    range: Option<&str>,
) -> std::io::Result<()> {
    let mut status = status;
    let mut slice = body;
    let mut content_range = None;
    if status == 200
        && let Some(header) = range
    {
        if let Some((start, end)) = byte_range(header, body.len()) {
            status = 206;
            slice = &body[start..=end];
            content_range = Some(format!("bytes {start}-{end}/{}", body.len()));
        } else {
            status = 416;
            slice = &[];
            content_range = Some(format!("bytes */{}", body.len()));
        }
    }
    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n",
        slice.len()
    );
    if let Some(content_range) = content_range {
        head.push_str(&format!("Content-Range: {content_range}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    if method.eq_ignore_ascii_case("HEAD") {
        return Ok(());
    }
    stream.write_all(slice)
}

fn json(bytes: String) -> (u16, &'static str, Vec<u8>) {
    (200, "application/json; charset=utf-8", bytes.into_bytes())
}

fn xml(bytes: String) -> (u16, &'static str, Vec<u8>) {
    (200, "application/xml; charset=utf-8", bytes.into_bytes())
}

/// 原项目 `Demo` QuickJS 示例（仅替换本地地址）。
const DEMO_JS: &str = include_str!("demo.js");

fn respond(request: &Request, assets: &Path, port: u16) -> (u16, &'static str, Vec<u8>) {
    match request.path.as_str() {
        "/config.json" => json(config(port)),
        "/demo.js" => (
            200,
            "application/javascript; charset=utf-8",
            DEMO_JS.replace("__BASE__", &format!("http://127.0.0.1:{port}")).into_bytes(),
        ),
        "/xml/api" => xml(xml_api(request, port)),
        "/json/api" => json(json_api(request, port)),
        "/cover.png" | "/logo.png" => file(assets.join("icon-256.png"), "image/png"),
        "/media/clip.mp4" | "/media/episode/1" => file(assets.join("media/rgbw.mp4"), "video/mp4"),
        "/subtitle/en.srt" => file(assets.join("media/fixture-en.srt"), "application/x-subrip"),
        "/epg/guide.xml" => xml(epg()),
        "/live.m3u" => file(assets.join("media/fixture-live.m3u"), "audio/x-mpegurl"),
        _ => (404, "text/plain; charset=utf-8", b"not found".to_vec()),
    }
}

fn file(path: PathBuf, mime: &'static str) -> (u16, &'static str, Vec<u8>) {
    match std::fs::read(&path) {
        Ok(bytes) => (200, mime, bytes),
        Err(error) => {
            eprintln!("fixture-site: {}: {error}", path.display());
            (404, "text/plain; charset=utf-8", b"missing".to_vec())
        }
    }
}

/// 把站点与直播源指向本站点，端点由本进程实际监听的端口决定。
pub fn config(port: u16) -> String {
    format!(
        r#"{{
  "sites": [
    {{"key":"fixture-xml","name":"语料·XML 站","type":0,"api":"http://127.0.0.1:{port}/xml/api","searchable":1,"quickSearch":1,"filterable":1}},
    {{"key":"fixture-json","name":"语料·JSON 站","type":4,"api":"http://127.0.0.1:{port}/json/api","searchable":1,"quickSearch":1,"filterable":1}},
    {{"key":"fixture-js","name":"语料·QuickJS 站","type":3,"api":"http://127.0.0.1:{port}/demo.js","searchable":1,"quickSearch":1}}
  ],
  "parses": [],
  "flags": ["线路A","线路B"],
  "lives": [
    {{"name":"语料直播","type":0,"url":"http://127.0.0.1:{port}/live.m3u","epg":"http://127.0.0.1:{port}/epg/guide.xml"}}
  ],
  "wallpaper": "http://127.0.0.1:{port}/cover.png",
  "logo": "http://127.0.0.1:{port}/logo.png"
}}"#
    )
}

const CATEGORIES: &[(&str, &str)] = &[("1", "电影"), ("2", "剧集")];

const VODS: &[(&str, &str, &str, &str)] = &[
    (
        "100",
        "语料电影一",
        "1",
        "语料简介：用于端到端验收的固定影片。",
    ),
    (
        "101",
        "语料剧集一",
        "2",
        "语料简介：两集，用于验证选集与上一集/下一集。",
    ),
];

/// type 0：`ac`/`ids`/`wd`/`play` 四种查询，载荷形状对齐 `plain::xml_result`。
fn xml_api(request: &Request, port: u16) -> String {
    match (
        request.param("ac"),
        request.param("ids"),
        request.param("wd"),
        request.param("play"),
    ) {
        (Some("detail"), Some(ids), _, _) => {
            let ids = ids.split(',').collect::<Vec<_>>();
            let videos = VODS
                .iter()
                .filter(|(id, ..)| ids.contains(id))
                .map(|(id, name, kind, des)| video_xml(id, name, kind, des, port))
                .collect::<String>();
            format!("<rss><list>{videos}</list></rss>")
        }
        (Some("detail"), _, _, _) => {
            let kind = request.param("t").unwrap_or("");
            let matched: Vec<_> = VODS
                .iter()
                .filter(|(.., kind_id, _)| kind.is_empty() || *kind_id == kind)
                .collect();
            let videos = matched
                .iter()
                .map(|(id, name, kind, des)| video_xml(id, name, kind, des, port))
                .collect::<String>();
            format!(
                "<rss><list page=\"1\" pagecount=\"1\" total=\"{}\" limit=\"20\">{videos}</list></rss>",
                matched.len()
            )
        }
        (_, _, Some(word), _) => {
            let videos = VODS
                .iter()
                .filter(|(_, name, ..)| name.contains(word))
                .map(|(id, name, kind, des)| video_xml(id, name, kind, des, port))
                .collect::<String>();
            format!("<rss><list>{videos}</list></rss>")
        }
        (_, _, _, Some(_)) => {
            format!("<rss><play><url>http://127.0.0.1:{port}/media/clip.mp4</url></play></rss>")
        }
        _ => format!(
            "<rss><class>{}</class><filters></filters><list></list></rss>",
            class_xml()
        ),
    }
}

fn class_xml() -> String {
    CATEGORIES
        .iter()
        .map(|(id, name)| format!("<ty id=\"{id}\">{name}</ty>"))
        .collect()
}

fn video_xml(id: &str, name: &str, kind: &str, des: &str, port: u16) -> String {
    let episode_count = if kind == "2" { 2 } else { 1 };
    let episodes = (1..=episode_count)
        .map(|n| format!("第{n}集$http://127.0.0.1:{port}/media/clip.mp4"))
        .collect::<Vec<_>>()
        .join("#");
    format!(
        "<video><id>{id}</id><name>{name}</name><type>{kind}</type><pic>http://127.0.0.1:{port}/cover.png</pic><note>HD</note><des>{des}</des><year>2024</year><area>语料</area><actor>演员甲</actor><director>导演乙</director><dl><dd flag=\"线路A\">{episodes}</dd><dd flag=\"线路B\">{episodes}</dd></dl></video>"
    )
}

/// type 4：JSON 载荷，字段名与 TV `Result`/`Vod` 一致。
fn json_api(request: &Request, port: u16) -> String {
    match (request.param("ac"), request.param("ids"), request.param("wd"), request.param("play")) {
        (Some("detail"), Some(ids), _, _) => {
            let ids = ids.split(',').collect::<Vec<_>>();
            let list = VODS
                .iter()
                .filter(|(id, ..)| ids.contains(id))
                .map(|(id, name, kind, des)| vod_json(id, name, kind, des, port))
                .collect::<Vec<_>>()
                .join(",");
            format!("{{\"list\":[{list}]}}")
        }
        (Some("detail"), _, _, _) => {
            let kind = request.param("t").unwrap_or("");
            let matched: Vec<_> = VODS
                .iter()
                .filter(|(.., kind_id, _)| kind.is_empty() || *kind_id == kind)
                .collect();
            let list = matched
                .iter()
                .map(|(id, name, kind, des)| vod_json(id, name, kind, des, port))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "{{\"list\":[{list}],\"page\":1,\"pagecount\":1,\"total\":{},\"limit\":20}}",
                matched.len()
            )
        }
        (_, _, Some(word), _) => {
            let list = VODS
                .iter()
                .filter(|(_, name, ..)| name.contains(word))
                .map(|(id, name, kind, des)| vod_json(id, name, kind, des, port))
                .collect::<Vec<_>>()
                .join(",");
            format!("{{\"list\":[{list}]}}")
        }
        (_, _, _, Some(_)) => {
            format!("{{\"url\":\"http://127.0.0.1:{port}/media/clip.mp4\",\"header\":{{}}}}")
        }
        _ => "{\"class\":[{\"type_id\":\"1\",\"type_name\":\"电影\"},{\"type_id\":\"2\",\"type_name\":\"剧集\"}],\"filters\":{}}".to_owned(),
    }
}

fn vod_json(id: &str, name: &str, kind: &str, des: &str, port: u16) -> String {
    let episode_count = if kind == "2" { 2 } else { 1 };
    let episodes = (1..=episode_count)
        .map(|n| format!("第{n}集$http://127.0.0.1:{port}/media/clip.mp4"))
        .collect::<Vec<_>>()
        .join("#");
    format!(
        "{{\"vod_id\":\"{id}\",\"vod_name\":\"{name}\",\"type_name\":\"{kind}\",\"vod_pic\":\"http://127.0.0.1:{port}/cover.png\",\"vod_remarks\":\"HD\",\"vod_year\":\"2024\",\"vod_area\":\"语料\",\"vod_actor\":\"演员甲\",\"vod_director\":\"导演乙\",\"vod_content\":\"{des}\",\"vod_play_from\":\"线路A$$$线路B\",\"vod_play_url\":\"{episodes}$$${episodes}\"}}"
    )
}

fn epg() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let hour = 3600;
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<tv><channel id=\"fixture-live\"><display-name>语料频道</display-name></channel>
<programme start=\"{}\" stop=\"{}\"><title>当前节目</title></programme>
<programme start=\"{}\" stop=\"{}\"><title>下一节目</title></programme></tv>",
        now - hour,
        now + hour,
        now + hour,
        now + 2 * hour
    )
}

/// 进程内启动的语料站点：持有监听线程，记录每个请求的 `方法 路径`。
///
/// 测试用 [`FixtureSite::start`] 起一个随机端口的实例，用 [`FixtureSite::base_url`]
/// 拼出指向它的配置地址，再用 [`FixtureSite::requested`] 断言应用确实请求过某路径。
pub struct FixtureSite {
    port: u16,
    log: Arc<RequestLog>,
}

impl FixtureSite {
    /// 在 `127.0.0.1` 的随机端口启动；`assets` 是仓库的 `assets/` 目录。
    ///
    /// # Panics
    ///
    /// 端口耗尽或资产目录不可读时 panic（测试环境不变量）。
    pub fn start(assets: &Path) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .expect("fixture site should bind a loopback port");
        let port = listener
            .local_addr()
            .expect("fixture site has a local address")
            .port();
        let assets = Arc::new(assets.to_path_buf());
        let log = Arc::new(RequestLog::default());
        {
            let log = Arc::clone(&log);
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { continue };
                    let assets = Arc::clone(&assets);
                    let log = Arc::clone(&log);
                    thread::spawn(move || {
                        let _ = serve(stream, &assets, port, &log);
                    });
                }
            });
        }
        Self { port, log }
    }

    /// `http://127.0.0.1:<port>`。
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// 应用是否请求过 `path`（只比对路径，忽略查询串）。
    pub fn requested(&self, path: &str) -> bool {
        self.log.paths().iter().any(|seen| seen == path)
    }

    /// 本机监听端口。
    pub fn port(&self) -> u16 {
        self.port
    }
}

/// 请求日志：线程安全的「方法 + 路径」列表；独立进程模式下同时打印到 stdout。
pub struct RequestLog {
    entries: std::sync::Mutex<Vec<(String, String)>>,
    echo: bool,
}

impl Default for RequestLog {
    fn default() -> Self {
        Self {
            entries: std::sync::Mutex::new(Vec::new()),
            echo: false,
        }
    }
}

impl RequestLog {
    /// 独立进程用的日志：每个请求在 stdout 打一行 `<method> <path>`。
    pub fn stdout() -> Arc<Self> {
        Arc::new(Self {
            entries: std::sync::Mutex::new(Vec::new()),
            echo: true,
        })
    }

    fn push(&self, request: &Request) {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((request.method.clone(), request.path.clone()));
        if self.echo {
            println!("{} {}", request.method, request.path);
        }
    }

    /// 收到的请求路径，按到达顺序。
    pub fn paths(&self) -> Vec<String> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(|(_, path)| path.clone())
            .collect()
    }
}
