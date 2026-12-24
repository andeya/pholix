//! 投屏媒体代理：把带请求头的远程流以局域网 HTTP 地址暴露给渲染器。
//!
//! 渲染器通常不能携带 `Referer`/`Cookie`，直接拉原始地址会 403。代理只登记调用方
//! 发布的地址，路径带随机 token；支持 `Range` 透传与 `HEAD`，正文按块转发，不整段缓存。

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pholix_net::http::{HttpClient, Request};
use pholix_net::options::RequestOptions;

use crate::host::local_ipv4;

const MAX_HEAD: usize = 16 * 1024;
const COPY_BUFFER: usize = 64 * 1024;

#[derive(Debug, Clone)]
struct Entry {
    url: String,
    headers: BTreeMap<String, String>,
}

/// 运行中的媒体代理；丢弃时不再接受新请求。
#[derive(Debug)]
pub struct MediaProxy {
    addr: SocketAddr,
    ip: Ipv4Addr,
    entries: Arc<Mutex<HashMap<String, Entry>>>,
    next: AtomicU64,
}

/// 媒体代理启动失败；消息保留底层原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaProxyError(String);

impl MediaProxyError {
    /// 用一条说明构造错误。
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// 底层消息。
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for MediaProxyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MediaProxyError {}

impl From<String> for MediaProxyError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl MediaProxy {
    /// 绑定 `0.0.0.0` 的随机端口并启动监听线程。
    ///
    /// # Errors
    /// 端口绑定或线程创建失败。
    pub fn start() -> Result<Self, MediaProxyError> {
        Self::start_on(("0.0.0.0", 0))
    }

    /// 在指定地址启动；测试可传 `127.0.0.1:0`。
    ///
    /// # Errors
    /// 端口绑定、地址解析或线程创建失败。
    pub fn start_on(addr: impl ToSocketAddrs) -> Result<Self, MediaProxyError> {
        let listener =
            TcpListener::bind(addr).map_err(|error| MediaProxyError::new(error.to_string()))?;
        let addr = listener
            .local_addr()
            .map_err(|error| MediaProxyError::new(error.to_string()))?;
        let ip = local_ipv4();
        let entries: Arc<Mutex<HashMap<String, Entry>>> = Arc::new(Mutex::new(HashMap::new()));
        let shared = Arc::clone(&entries);
        std::thread::Builder::new()
            .name("pholix-media-proxy".to_owned())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { continue };
                    let entries = Arc::clone(&shared);
                    let _ = std::thread::Builder::new()
                        .name("pholix-media-conn".to_owned())
                        .spawn(move || serve(stream, &entries));
                }
            })
            .map_err(|error| MediaProxyError::new(error.to_string()))?;
        Ok(Self {
            addr,
            ip,
            entries,
            next: AtomicU64::new(0),
        })
    }

    /// 与渲染器同网段的基地址，带末尾 `/`。
    #[must_use]
    pub fn base_url(&self) -> String {
        format!("http://{}:{}/", self.ip, self.addr.port())
    }

    /// 发布一个流并返回可投屏地址；相同地址与请求头复用 token。
    pub fn publish(&self, url: &str, headers: &BTreeMap<String, String>) -> String {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((token, _)) = entries
            .iter()
            .find(|(_, entry)| entry.url == url && entry.headers == *headers)
        {
            return format!("{}m/{token}", self.base_url());
        }
        let token = format!(
            "{:016x}",
            self.next.fetch_add(1, Ordering::Relaxed)
                ^ std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |value| value.as_nanos() as u64)
        );
        entries.insert(
            token.clone(),
            Entry {
                url: url.to_owned(),
                headers: headers.clone(),
            },
        );
        format!("{}m/{token}", self.base_url())
    }
}

fn serve(mut stream: TcpStream, entries: &Mutex<HashMap<String, Entry>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Some((method, path, headers)) = read_request(&mut stream) else {
        return;
    };
    let token = path
        .strip_prefix("/m/")
        .or_else(|| path.strip_prefix("/media/"))
        .unwrap_or_default();
    let entry = entries
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(token)
        .cloned();
    let Some(entry) = entry else {
        let _ = write_head(&mut stream, 404, "text/plain", &BTreeMap::new(), 0);
        return;
    };
    let mut options = RequestOptions {
        method: method.clone(),
        timeout_ms: 30_000,
        ..RequestOptions::default()
    };
    options.headers.clone_from(&entry.headers);
    for name in ["range", "if-range", "accept", "user-agent"] {
        if let Some(value) = headers.get(name) {
            options.headers.insert(name.to_owned(), value.clone());
        }
    }
    let client = match HttpClient::new(&pholix_net::http::ClientConfig::default()) {
        Ok(client) => client,
        Err(error) => {
            let _ = write_head(&mut stream, 502, "text/plain", &BTreeMap::new(), 0);
            let _ = stream.write_all(error.to_string().as_bytes());
            return;
        }
    };
    let request = Request {
        url: entry.url,
        options,
    };
    let mut upstream = match client.open_stream(&request) {
        Ok(stream) => stream,
        Err(error) => {
            let _ = write_head(&mut stream, 502, "text/plain", &BTreeMap::new(), 0);
            let _ = stream.write_all(error.to_string().as_bytes());
            return;
        }
    };
    let mut response_headers = BTreeMap::new();
    let mut length = None;
    for (name, values) in &upstream.headers {
        let lower = name.to_ascii_lowercase();
        if lower == "content-length" {
            length = values.first().and_then(|value| value.parse::<u64>().ok());
        }
        if matches!(
            lower.as_str(),
            "content-type"
                | "content-range"
                | "accept-ranges"
                | "last-modified"
                | "etag"
                | "content-length"
        ) && let Some(value) = values.first()
        {
            response_headers.insert(lower, value.clone());
        }
    }
    let content_type = response_headers
        .get("content-type")
        .cloned()
        .unwrap_or_else(|| "application/octet-stream".to_owned());
    let length = length.unwrap_or(0);
    if method == "HEAD"
        || write_head(
            &mut stream,
            upstream.status,
            &content_type,
            &response_headers,
            length,
        )
        .is_err()
    {
        return;
    }
    let mut buffer = vec![0_u8; COPY_BUFFER];
    loop {
        match upstream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(size) => {
                if stream.write_all(&buffer[..size]).is_err() {
                    break;
                }
            }
        }
    }
}

fn read_request(stream: &mut TcpStream) -> Option<(String, String, BTreeMap<String, String>)> {
    let mut head = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        let read = stream.read(&mut buffer).ok()?;
        if read == 0 {
            return None;
        }
        head.extend_from_slice(&buffer[..read]);
        if head.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if head.len() > MAX_HEAD {
            return None;
        }
    }
    let end = head.windows(4).position(|window| window == b"\r\n\r\n")?;
    let text = String::from_utf8_lossy(&head[..end]);
    let mut lines = text.split("\r\n");
    let mut request_line = lines.next()?.split_whitespace();
    let method = request_line.next()?.to_owned();
    let path = request_line.next()?.to_owned();
    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    Some((method, path, headers))
}

fn write_head(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    headers: &BTreeMap<String, String>,
    length: u64,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        404 => "Not Found",
        _ => "Bad Gateway",
    };
    let mut text = format!(
        "HTTP/1.1 {status} {reason}\r\nConnection: close\r\nContent-Type: {content_type}\r\n"
    );
    for (name, value) in headers {
        if name != "content-type" {
            text.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    if !headers.contains_key("content-length") && status != 404 {
        text.push_str(&format!("Content-Length: {length}\r\n"));
    }
    text.push_str("\r\n");
    stream.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn publishing_the_same_stream_reuses_the_token() {
        let proxy = MediaProxy::start_on(("127.0.0.1", 0)).unwrap();
        let headers = BTreeMap::from([("referer".to_owned(), "https://a/".to_owned())]);
        let first = proxy.publish("https://media/a.m3u8", &headers);
        let second = proxy.publish("https://media/a.m3u8", &headers);
        assert_eq!(first, second);
        assert!(first.starts_with("http://"));
        assert!(first.contains("/m/"));
        let other = proxy.publish("https://media/b.m3u8", &headers);
        assert_ne!(first, other);
    }

    #[test]
    fn streams_the_upstream_body_and_injects_headers() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_addr = upstream.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(String::new()));
        let shared = Arc::clone(&seen);
        std::thread::spawn(move || {
            let (mut stream, _) = upstream.accept().unwrap();
            let mut head = Vec::new();
            let mut buffer = [0_u8; 1024];
            while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                let read = stream.read(&mut buffer).unwrap();
                if read == 0 {
                    break;
                }
                head.extend_from_slice(&buffer[..read]);
            }
            *shared.lock().unwrap() = String::from_utf8_lossy(&head).into_owned();
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 5\r\n\r\nhello",
                )
                .unwrap();
        });
        let proxy = MediaProxy::start_on(("127.0.0.1", 0)).unwrap();
        let headers = BTreeMap::from([("referer".to_owned(), "https://site/".to_owned())]);
        let url = proxy.publish(&format!("http://{upstream_addr}/movie.mp4"), &headers);
        let mut stream = TcpStream::connect(proxy.addr).unwrap();
        stream
            .write_all(
                format!(
                    "GET {} HTTP/1.1\r\nHost: x\r\nRange: bytes=0-4\r\n\r\n",
                    &url[url.find("/m/").unwrap()..]
                )
                .as_bytes(),
            )
            .unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        let text = String::from_utf8_lossy(&response);
        assert!(text.starts_with("HTTP/1.1 200"), "{text}");
        assert!(text.ends_with("hello"));
        let request = seen.lock().unwrap().clone();
        assert!(request.contains("referer: https://site/"), "{request}");
        assert!(request.contains("range: bytes=0-4"), "{request}");
    }

    #[test]
    fn unknown_tokens_return_404() {
        let proxy = MediaProxy::start_on(("127.0.0.1", 0)).unwrap();
        let addr = proxy.addr;
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .write_all(b"GET /m/nope HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 404"));
    }
}
