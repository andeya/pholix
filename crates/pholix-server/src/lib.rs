//! 本地 HTTP 服务：为插件 `proxyUrl` 提供 `/proxy` 通道。
//!
//! 只监听回环地址；请求解析与响应写回都在独立线程完成，业务处理由调用方注入。

pub mod cache;

use std::collections::BTreeMap;
use std::io::{Read, Write};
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
}

/// 响应；正文已完整读入内存。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl Response {
    #[must_use]
    pub fn text(status: u16, content_type: &str, body: impl Into<String>) -> Self {
        Self {
            status,
            content_type: content_type.to_owned(),
            headers: BTreeMap::new(),
            body: body.into().into_bytes(),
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
pub fn serve(handler: Arc<dyn Fn(Request) -> Response + Send + Sync>) -> Result<Server, String> {
    serve_on(("127.0.0.1", 0), handler)
}

/// 在指定地址上启动服务。
///
/// # Errors
/// 监听端口失败或线程创建失败。
pub fn serve_on(
    addr: impl ToSocketAddrs,
    handler: Arc<dyn Fn(Request) -> Response + Send + Sync>,
) -> Result<Server, String> {
    let listener = TcpListener::bind(addr).map_err(|error| error.to_string())?;
    serve_listener(listener, handler)
}

/// 在已绑定的监听器上启动服务；调用方可先读取端口再构造响应。
///
/// # Errors
/// 读取本地地址或线程创建失败。
pub fn serve_listener(
    listener: TcpListener,
    handler: Arc<dyn Fn(Request) -> Response + Send + Sync>,
) -> Result<Server, String> {
    let addr = listener.local_addr().map_err(|error| error.to_string())?;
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
        .map_err(|error| error.to_string())?;
    Ok(Server { addr })
}

fn handle(mut stream: TcpStream, handler: &(dyn Fn(Request) -> Response + Send + Sync)) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
    let Ok(Some(request)) = read_request(&mut stream) else {
        return;
    };
    let response = handler(request);
    let _ = write_response(&mut stream, &response);
}

fn read_request(stream: &mut TcpStream) -> Result<Option<Request>, String> {
    let mut head = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        let read = stream
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if read == 0 {
            return Ok(None);
        }
        head.extend_from_slice(&buffer[..read]);
        if head.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if head.len() > MAX_HEAD {
            return Err("request header too large".to_owned());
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
        return Err("request body too large".to_owned());
    }
    let mut body = head[position + 4..].to_vec();
    while body.len() < length {
        let read = stream
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&buffer[..read]);
    }
    body.truncate(length);
    Ok(Some(Request {
        method,
        path: path.to_owned(),
        query: parse_query(query),
        headers,
        body,
    }))
}

/// 解析 `application/x-www-form-urlencoded` 正文；编码规则与查询串一致。
#[must_use]
pub fn parse_form(body: &[u8]) -> BTreeMap<String, String> {
    parse_query(&String::from_utf8_lossy(body))
}

fn parse_query(query: &str) -> BTreeMap<String, String> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (decode(name), decode(value)))
        .collect()
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
                if let Some(byte) = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                    out.push(byte);
                    index += 3;
                } else {
                    out.push(bytes[index]);
                    index += 1;
                }
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn write_response(stream: &mut TcpStream, response: &Response) -> Result<(), String> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        response.status,
        reason(response.status),
        response.content_type,
        response.body.len()
    );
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
        .and_then(|()| stream.write_all(&response.body))
        .map_err(|error| error.to_string())
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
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
    fn form_body_uses_query_decoding() {
        let form = parse_form(b"do=push&url=https%3A%2F%2Fa%2Fb&text=a+b");
        assert_eq!(form.get("do").map(String::as_str), Some("push"));
        assert_eq!(form.get("url").map(String::as_str), Some("https://a/b"));
        assert_eq!(form.get("text").map(String::as_str), Some("a b"));
    }
}
