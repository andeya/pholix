//! 本地 HTTP 服务：为插件 `proxyUrl` 提供 `/proxy` 通道，并承载 `/cache`、`/file` 与静态资源。
//!
//! 请求解析与响应写回都在独立线程完成，业务处理由调用方注入。

pub mod cache;
pub mod download;
pub mod image;
pub mod local;
pub mod log;
pub mod ocr;
pub mod parse;
pub mod proxy;
pub mod spider;
pub mod spider_source;
pub mod tvbus;
pub mod upload;
pub mod url;
pub mod ws;

/// 服务启动或请求处理失败；消息保留底层原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerError(String);

impl ServerError {
    /// 用一条说明构造错误。
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// 底层消息。
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ServerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ServerError {}

impl From<std::io::Error> for ServerError {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

impl From<String> for ServerError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::Arc;

const MAX_HEAD: usize = 64 * 1024;
const MAX_BODY: usize = 8 * 1024 * 1024;

/// 一条已解析的 HTTP 请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: BTreeMap<String, String>,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
    /// 对端地址；单元测试可留空。
    pub remote: Option<std::net::IpAddr>,
}

/// 文件响应正文：写响应头后从 `path` 的 `offset` 起流式发送 `length` 字节。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileBody {
    pub path: std::path::PathBuf,
    pub offset: u64,
    pub length: u64,
}

/// 连接升级回调（WebSocket 等）：101 响应头写完后在连接线程里接管流。
pub type UpgradeHandler = Arc<dyn Fn(TcpStream) + Send + Sync>;

/// 流式正文：长度（未知为 `None`）与逐块读取器；响应头写完后拷贝到连接。
pub struct StreamBody {
    pub length: Option<u64>,
    pub reader: Box<dyn Read + Send>,
}

/// 响应；小正文读入内存，文件用 `file`、网络流用 `stream` 流式写回。
pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
    pub file: Option<Box<FileBody>>,
    /// 流式正文：写完响应头后按块拷贝到连接；`length` 为 `None` 时不写 `Content-Length`。
    pub stream: Option<Box<StreamBody>>,
    pub upgrade: Option<UpgradeHandler>,
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("content_type", &self.content_type)
            .field("headers", &self.headers)
            .field("body_len", &self.body.len())
            .field("file", &self.file)
            .field("stream", &self.stream.is_some())
            .field(
                "stream_length",
                &self.stream.as_ref().and_then(|stream| stream.length),
            )
            .field("upgrade", &self.upgrade.is_some())
            .finish()
    }
}

impl Response {
    #[must_use]
    pub fn text(status: u16, content_type: &str, body: impl Into<String>) -> Self {
        Self::bytes(status, content_type, body.into().into_bytes())
    }

    #[must_use]
    pub fn bytes(status: u16, content_type: &str, body: Vec<u8>) -> Self {
        Self {
            status,
            content_type: content_type.to_owned(),
            headers: BTreeMap::new(),
            body,
            file: None,
            stream: None,
            upgrade: None,
        }
    }

    /// 流式文件响应；`length` 为本次发送的字节数。
    #[must_use]
    pub fn file(
        status: u16,
        content_type: &str,
        path: std::path::PathBuf,
        offset: u64,
        length: u64,
    ) -> Self {
        Self {
            status,
            content_type: content_type.to_owned(),
            headers: BTreeMap::new(),
            body: Vec::new(),
            file: Some(Box::new(FileBody {
                path,
                offset,
                length,
            })),
            stream: None,
            upgrade: None,
        }
    }

    /// 流式响应：`length` 已知时写 `Content-Length`，未知传 `None`（关闭连接定界）。
    #[must_use]
    pub fn stream(
        status: u16,
        content_type: &str,
        length: Option<u64>,
        reader: impl Read + Send + 'static,
    ) -> Self {
        Self {
            status,
            content_type: content_type.to_owned(),
            headers: BTreeMap::new(),
            body: Vec::new(),
            file: None,
            stream: Some(Box::new(StreamBody {
                length,
                reader: Box::new(reader),
            })),
            upgrade: None,
        }
    }

    fn declared_length(&self) -> Option<u64> {
        if let Some(file) = &self.file {
            Some(file.length)
        } else if let Some(stream) = &self.stream {
            stream.length
        } else {
            Some(self.body.len() as u64)
        }
    }
}

/// 运行中的监听器；句柄随进程存活。
#[derive(Debug)]
pub struct Server {
    addr: SocketAddr,
}

impl Server {
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

/// 在回环地址上启动服务；端口由系统分配。
///
/// # Errors
/// 监听端口失败或线程创建失败。
pub fn serve(
    handler: Arc<dyn Fn(Request) -> Response + Send + Sync>,
) -> Result<Server, ServerError> {
    serve_on(("127.0.0.1", 0), handler)
}

/// 在指定地址上启动服务。
///
/// # Errors
/// 监听端口失败或线程创建失败。
pub fn serve_on(
    addr: impl ToSocketAddrs,
    handler: Arc<dyn Fn(Request) -> Response + Send + Sync>,
) -> Result<Server, ServerError> {
    let listener = TcpListener::bind(addr).map_err(ServerError::from)?;
    serve_listener(listener, handler)
}

/// 在已绑定的监听器上启动服务；调用方可先读取端口再构造响应。
///
/// # Errors
/// 读取本地地址或线程创建失败。
pub fn serve_listener(
    listener: TcpListener,
    handler: Arc<dyn Fn(Request) -> Response + Send + Sync>,
) -> Result<Server, ServerError> {
    let addr = listener.local_addr().map_err(ServerError::from)?;
    std::thread::Builder::new()
        .name("pholix-server".to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let handler = Arc::clone(&handler);
                let _ = std::thread::Builder::new()
                    .name("pholix-server-conn".to_owned())
                    .spawn(move || handle(stream, handler.as_ref()));
            }
        })
        .map_err(ServerError::from)?;
    Ok(Server { addr })
}

fn handle(mut stream: TcpStream, handler: &(dyn Fn(Request) -> Response + Send + Sync)) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
    let Ok(Some(request)) = read_request(&mut stream) else {
        return;
    };
    let head_only = request.method.eq_ignore_ascii_case("HEAD");
    let response = handler(request);
    let upgrade = response.upgrade.clone();
    let _ = write_response(&mut stream, response, head_only);
    if let Some(upgrade) = upgrade {
        upgrade(stream);
    }
}

fn read_request(stream: &mut TcpStream) -> Result<Option<Request>, ServerError> {
    let mut head = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        let read = stream.read(&mut buffer).map_err(ServerError::from)?;
        if read == 0 {
            return Ok(None);
        }
        head.extend_from_slice(&buffer[..read]);
        if head.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if head.len() > MAX_HEAD {
            return Err(ServerError::new("request header too large"));
        }
    }
    let position = head
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| "incomplete request".to_owned())?;
    let text = String::from_utf8_lossy(&head[..position]);
    let mut lines = text.split("\r\n");
    let mut request_line = lines
        .next()
        .ok_or_else(|| "missing request line".to_owned())?
        .split_whitespace();
    let method = request_line.next().unwrap_or_default().to_owned();
    let target = request_line.next().unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let length = headers
        .get("content-length")
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_BODY {
        return Err(ServerError::new("request body too large"));
    }
    let mut body = head[position + 4..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut buffer).map_err(ServerError::from)?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&buffer[..read]);
    }
    body.truncate(length);
    Ok(Some(Request {
        method,
        path: path.to_owned(),
        query: pholix_core::query::parse_query(query),
        headers,
        body,
        remote: stream.peer_addr().ok().map(|addr| addr.ip()),
    }))
}

/// 解析 `application/x-www-form-urlencoded` 正文；编码规则与查询串一致。
#[must_use]
pub fn parse_form(body: &[u8]) -> BTreeMap<String, String> {
    pholix_core::query::parse_query(&String::from_utf8_lossy(body))
}

pub(crate) use pholix_core::query::decode;

fn write_response(
    stream: &mut TcpStream,
    response: Response,
    head_only: bool,
) -> Result<(), ServerError> {
    if response.status == 101 {
        let mut head = String::from("HTTP/1.1 101 Switching Protocols\r\n");
        for (name, value) in &response.headers {
            if name.contains(['\r', '\n']) || value.contains(['\r', '\n']) {
                continue;
            }
            head.push_str(name);
            head.push_str(": ");
            head.push_str(value);
            head.push_str("\r\n");
        }
        head.push_str("\r\n");
        return stream.write_all(head.as_bytes()).map_err(ServerError::from);
    }
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\n",
        response.status,
        reason(response.status),
        response.content_type
    );
    if let Some(length) = response.declared_length() {
        head.push_str(&format!("Content-Length: {length}\r\n"));
    }
    head.push_str("Connection: close\r\n");
    for (name, value) in &response.headers {
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "content-length" | "transfer-encoding" | "connection"
        ) || name.contains(['\r', '\n'])
            || value.contains(['\r', '\n'])
        {
            continue;
        }
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .map_err(ServerError::from)?;
    if head_only {
        return Ok(());
    }
    if let Some(mut body) = response.stream {
        std::io::copy(&mut body.reader, stream).map_err(ServerError::from)?;
        return Ok(());
    }
    if let Some(file) = &response.file {
        let mut handle = std::fs::File::open(&file.path).map_err(ServerError::from)?;
        handle
            .seek(SeekFrom::Start(file.offset))
            .map_err(ServerError::from)?;
        std::io::copy(&mut handle.take(file.length), stream).map_err(ServerError::from)?;
        return Ok(());
    }
    stream.write_all(&response.body).map_err(ServerError::from)
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        416 => "Range Not Satisfiable",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Proxy Status",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn exchange(addr: SocketAddr, request: &str) -> String {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn parses_the_path_query_and_headers() {
        let server = serve(Arc::new(|request: Request| {
            assert_eq!(request.path, "/proxy");
            assert_eq!(request.query.get("do").map(String::as_str), Some("js"));
            assert_eq!(request.query.get("q").map(String::as_str), Some("a b"));
            assert_eq!(request.headers.get("x-test").map(String::as_str), Some("1"));
            Response::text(200, "text/plain", "ok")
        }))
        .unwrap();
        let response = exchange(
            server.addr(),
            "GET /proxy?do=js&q=a%20b HTTP/1.1\r\nHost: localhost\r\nX-Test: 1\r\n\r\n",
        );
        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
        assert!(response.ends_with("\r\n\r\nok"), "{response}");
    }

    #[test]
    fn copies_headers_but_not_framing_or_injection() {
        let server = serve(Arc::new(|_: Request| {
            let mut response = Response::text(200, "text/plain", "ok");
            response.headers.insert("X-Test".to_owned(), "1".to_owned());
            response
                .headers
                .insert("Content-Length".to_owned(), "99".to_owned());
            response
                .headers
                .insert("Transfer-Encoding".to_owned(), "chunked".to_owned());
            response
                .headers
                .insert("X-Bad".to_owned(), "a\r\nInjected: 1".to_owned());
            response
        }))
        .unwrap();
        let response = exchange(server.addr(), "GET /proxy HTTP/1.1\r\n\r\n");
        assert!(response.contains("\r\nX-Test: 1\r\n"), "{response}");
        assert!(!response.contains("Content-Length: 99"), "{response}");
        assert!(!response.contains("chunked"), "{response}");
        assert!(!response.contains("Injected"), "{response}");
        assert!(response.contains("Content-Length: 2\r\n"), "{response}");
    }

    #[test]
    fn reads_a_request_body() {
        let server = serve(Arc::new(|request: Request| {
            Response::text(200, "text/plain", String::from_utf8_lossy(&request.body))
        }))
        .unwrap();
        let response = exchange(
            server.addr(),
            "POST /proxy HTTP/1.1\r\nContent-Length: 4\r\n\r\nbody",
        );
        assert!(response.ends_with("\r\n\r\nbody"), "{response}");
    }

    #[test]
    fn streams_file_bodies_and_skips_them_for_head() {
        let path =
            std::env::temp_dir().join(format!("pholix-server-stream-{}.txt", std::process::id()));
        std::fs::write(&path, b"abcdef").unwrap();
        let file_path = path.clone();
        let server = serve(Arc::new(move |_: Request| {
            Response::file(200, "text/plain", file_path.clone(), 2, 3)
        }))
        .unwrap();
        let get = exchange(server.addr(), "GET /file/x HTTP/1.1\r\n\r\n");
        assert!(get.contains("Content-Length: 3\r\n"), "{get}");
        assert!(get.ends_with("\r\n\r\ncde"), "{get}");
        let head = exchange(server.addr(), "HEAD /file/x HTTP/1.1\r\n\r\n");
        assert!(head.contains("Content-Length: 3\r\n"), "{head}");
        assert!(head.ends_with("\r\n\r\n"), "{head}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn streams_reader_bodies_with_and_without_a_declared_length() {
        let server = serve(Arc::new(|request: Request| {
            if request.path == "/known" {
                Response::stream(
                    200,
                    "text/plain",
                    Some(4),
                    std::io::Cursor::new(b"body".to_vec()),
                )
            } else {
                Response::stream(
                    200,
                    "text/plain",
                    None,
                    std::io::Cursor::new(b"until-close".to_vec()),
                )
            }
        }))
        .unwrap();
        let known = exchange(server.addr(), "GET /known HTTP/1.1\r\n\r\n");
        assert!(known.contains("Content-Length: 4\r\n"), "{known}");
        assert!(known.ends_with("\r\n\r\nbody"), "{known}");
        let streamed = exchange(server.addr(), "GET /stream HTTP/1.1\r\n\r\n");
        assert!(!streamed.contains("Content-Length"), "{streamed}");
        assert!(streamed.ends_with("\r\n\r\nuntil-close"), "{streamed}");
    }

    #[test]
    fn head_skips_a_stream_reader_but_keeps_its_length() {
        struct Unread(Arc<std::sync::atomic::AtomicBool>);
        impl Read for Unread {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(0)
            }
        }
        let unread = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&unread);
        let server = serve(Arc::new(move |_: Request| {
            Response::stream(200, "text/plain", Some(3), Unread(Arc::clone(&flag)))
        }))
        .unwrap();
        let head = exchange(server.addr(), "HEAD /x HTTP/1.1\r\n\r\n");
        assert!(head.contains("Content-Length: 3\r\n"), "{head}");
        assert!(head.ends_with("\r\n\r\n"), "{head}");
        assert!(
            !unread.load(std::sync::atomic::Ordering::SeqCst),
            "HEAD 不读正文"
        );
    }

    #[test]
    fn form_body_uses_query_decoding() {
        let form = parse_form(b"do=push&url=https%3A%2F%2Fa%2Fb&text=a+b");
        assert_eq!(form.get("do").map(String::as_str), Some("push"));
        assert_eq!(form.get("url").map(String::as_str), Some("https://a/b"));
        assert_eq!(form.get("text").map(String::as_str), Some("a b"));
    }
}
