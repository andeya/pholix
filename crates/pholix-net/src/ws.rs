//! 单消息 WebSocket：连接、可选发送一条消息、取首条回复后关闭。
//!
//! 对应 TV `NetExchange`：`net.ws(url, options)` 只在拿到首个完整消息后返回。

use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::Duration;

pub use tungstenite;

use tungstenite::client::IntoClientRequest;
use tungstenite::http::{HeaderName, HeaderValue};
use tungstenite::protocol::Message;

/// WebSocket 请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsRequest {
    pub url: String,
    pub headers: BTreeMap<String, String>,
    /// 连接建立后发送一条文本消息；`None` 表示只等回复。
    pub message: Option<String>,
    pub timeout_ms: u64,
}

impl WsRequest {
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            headers: BTreeMap::new(),
            message: None,
            timeout_ms: 10_000,
        }
    }
}

/// 首条消息与握手头。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsResponse {
    pub status: u16,
    pub headers: BTreeMap<String, Vec<String>>,
    pub body: Vec<u8>,
}

/// 建立连接、发送可选消息、读取首条文本/二进制消息。
///
/// # Errors
/// URL、TLS、握手、超时或关闭先于消息。
pub fn request(input: &WsRequest) -> Result<WsResponse, String> {
    let (sender, receiver) = mpsc::channel();
    let request = input.clone();
    std::thread::spawn(move || {
        let _ = sender.send(connect(&request));
    });
    receiver
        .recv_timeout(Duration::from_millis(input.timeout_ms.max(1)))
        .map_err(|_| "websocket timed out".to_owned())?
}

fn connect(request: &WsRequest) -> Result<WsResponse, String> {
    let mut client = request
        .url
        .clone()
        .into_client_request()
        .map_err(|error| error.to_string())?;
    for (name, value) in &request.headers {
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(|error| error.to_string())?;
        let value = HeaderValue::from_str(value).map_err(|error| error.to_string())?;
        client.headers_mut().insert(name, value);
    }
    let (mut socket, response) = tungstenite::connect(client).map_err(|error| error.to_string())?;
    let status = response.status().as_u16();
    let mut headers: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, value) in response.headers() {
        headers
            .entry(name.as_str().to_owned())
            .or_default()
            .push(value.to_str().unwrap_or_default().to_owned());
    }
    if let Some(message) = &request.message {
        socket
            .send(Message::Text(message.clone()))
            .map_err(|error| error.to_string())?;
    }
    loop {
        match socket.read().map_err(|error| error.to_string())? {
            Message::Text(text) => {
                let _ = socket.close(None);
                return Ok(WsResponse {
                    status,
                    headers,
                    body: text.into_bytes(),
                });
            }
            Message::Binary(bytes) => {
                let _ = socket.close(None);
                return Ok(WsResponse {
                    status,
                    headers,
                    body: bytes,
                });
            }
            Message::Ping(bytes) => {
                socket
                    .send(Message::Pong(bytes))
                    .map_err(|error| error.to_string())?;
            }
            Message::Close(_) => return Err("websocket closed before a message".to_owned()),
            Message::Pong(_) | Message::Frame(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::net::TcpListener;

    use super::*;

    fn mock_server(reply: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            let message = socket.read().unwrap();
            socket.send(Message::Text(reply.to_owned())).unwrap();
            match message {
                Message::Text(text) => text,
                other => panic!("unexpected {other:?}"),
            }
        });
        (format!("ws://{address}/socket"), handle)
    }

    #[test]
    fn sends_a_message_and_returns_the_first_reply() {
        let (url, server) = mock_server("pong");
        let mut request = WsRequest::new(url);
        request.message = Some("ping".to_owned());
        request.timeout_ms = 2_000;
        let response = super::request(&request).unwrap();
        assert_eq!(response.status, 101);
        assert_eq!(response.body, b"pong");
        assert_eq!(server.join().unwrap(), "ping");
    }

    #[test]
    fn reports_a_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let socket = tungstenite::accept(stream).unwrap();
            std::thread::sleep(Duration::from_millis(500));
            drop(socket);
        });
        let mut request = WsRequest::new(format!("ws://{address}/idle"));
        request.timeout_ms = 200;
        let error = super::request(&request).unwrap_err();
        assert!(error.contains("timed out"), "{error}");
        server.join().unwrap();
    }
}
