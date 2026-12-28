//! WebSocket 传输：单消息请求（[`request`]）与长连接会话（[`WsSession`]）。
//!
//! 对应的两条用法：``（拿首条回复即断开）与实时翻译的长期双向流。

use std::collections::BTreeMap;
use std::fmt;
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub use tungstenite;

use tungstenite::client::IntoClientRequest;
use tungstenite::http::{HeaderName, HeaderValue};
use tungstenite::protocol::Message;

/// WebSocket 失败原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsError {
    /// URL 或请求头不合法。
    Request(String),
    /// 握手失败（TLS、代理、服务端拒绝）。
    Handshake(String),
    /// 读取超时。
    Timeout,
    /// 服务端在给出消息前关闭。
    Closed,
    /// 发送失败。
    Send(String),
}

impl fmt::Display for WsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Request(message) => write!(f, "invalid websocket request: {message}"),
            Self::Handshake(message) => write!(f, "websocket handshake failed: {message}"),
            Self::Timeout => f.write_str("websocket timed out"),
            Self::Closed => f.write_str("websocket closed before a message"),
            Self::Send(message) => write!(f, "websocket send failed: {message}"),
        }
    }
}

impl std::error::Error for WsError {}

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

/// 单消息响应。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsResponse {
    pub status: u16,
    pub headers: BTreeMap<String, Vec<String>>,
    pub body: Vec<u8>,
}

/// 建立连接、发送可选消息、读取首条文本/二进制消息后关闭。
///
/// 只适合「一问一答」的协议；实时流用 [`WsSession`]。
///
/// # Errors
/// URL、TLS、握手、超时或关闭先于消息。
pub fn request(input: &WsRequest) -> Result<WsResponse, WsError> {
    let (sender, receiver) = mpsc::channel();
    let request = input.clone();
    std::thread::spawn(move || {
        let _ = sender.send(single_shot(&request));
    });
    receiver
        .recv_timeout(Duration::from_millis(input.timeout_ms.max(1)))
        .map_err(|_| WsError::Timeout)?
}

fn single_shot(request: &WsRequest) -> Result<WsResponse, WsError> {
    let (mut socket, status, headers) = handshake(&request.url, &request.headers)?;
    if let Some(message) = &request.message {
        socket
            .send(Message::Text(message.clone()))
            .map_err(|error| WsError::Send(error.to_string()))?;
    }
    loop {
        match socket
            .read()
            .map_err(|error| WsError::Handshake(error.to_string()))?
        {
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
                    .map_err(|error| WsError::Send(error.to_string()))?;
            }
            Message::Close(_) => return Err(WsError::Closed),
            Message::Pong(_) | Message::Frame(_) => {}
        }
    }
}

/// 握手后的底层流类型（明文或 rustls）。
type Stream = tungstenite::stream::MaybeTlsStream<std::net::TcpStream>;

/// 握手结果：套接字、状态码、响应头。
type Handshake = (
    tungstenite::WebSocket<Stream>,
    u16,
    BTreeMap<String, Vec<String>>,
);

/// 长连接收到的一条消息：文本或二进制（豆包/自定义实时翻译用二进制帧）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsMessage {
    Text(String),
    Binary(Vec<u8>),
}

/// 长连接会话：一次握手、多轮收发，最后显式关闭。
#[derive(Debug)]
pub struct WsSession {
    socket: tungstenite::WebSocket<Stream>,
    status: u16,
    headers: BTreeMap<String, Vec<String>>,
}

impl WsSession {
    /// 建立长连接。
    ///
    /// # Errors
    /// URL/请求头不合法或握手失败。
    pub fn connect(url: &str, headers: &BTreeMap<String, String>) -> Result<Self, WsError> {
        let (socket, status, headers) = handshake(url, headers)?;
        Ok(Self {
            socket,
            status,
            headers,
        })
    }

    /// 握手返回的 HTTP 状态码。
    #[must_use]
    pub fn status(&self) -> u16 {
        self.status
    }

    /// 握手响应头（例如会话 id）。
    #[must_use]
    pub fn headers(&self) -> &BTreeMap<String, Vec<String>> {
        &self.headers
    }

    /// 发送一条文本消息。
    ///
    /// # Errors
    /// 底层写失败（连接被对端关闭）。
    pub fn send_text(&mut self, text: &str) -> Result<(), WsError> {
        self.socket
            .send(Message::Text(text.to_owned()))
            .map_err(|error| WsError::Send(error.to_string()))
    }

    /// 发送一条二进制消息。
    ///
    /// # Errors
    /// 底层写失败（连接被对端关闭）。
    pub fn send_binary(&mut self, bytes: &[u8]) -> Result<(), WsError> {
        self.socket
            .send(Message::Binary(bytes.to_vec()))
            .map_err(|error| WsError::Send(error.to_string()))
    }

    /// 等一条消息（文本或二进制）；超时返回 [`WsError::Timeout`]，对端关闭返回 [`WsError::Closed`]。
    ///
    /// # Errors
    /// 超时、对端关闭或协议错误。
    pub fn next_message(&mut self, timeout: Duration) -> Result<WsMessage, WsError> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(WsError::Timeout);
            }
            set_read_timeout(self.socket.get_mut(), remaining)?;
            match self.socket.read() {
                Ok(Message::Text(text)) => return Ok(WsMessage::Text(text)),
                Ok(Message::Binary(bytes)) => return Ok(WsMessage::Binary(bytes)),
                Ok(Message::Close(_)) => return Err(WsError::Closed),
                Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_)) => {}
                Err(tungstenite::Error::Io(error))
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        || error.kind() == std::io::ErrorKind::TimedOut =>
                {
                    return Err(WsError::Timeout);
                }
                Err(error) => return Err(WsError::Handshake(error.to_string())),
            }
        }
    }

    /// 等一条文本消息；超时返回 [`WsError::Timeout`]，对端关闭返回 [`WsError::Closed`]。
    ///
    /// 二进制消息按 UTF-8 尽力解码。
    ///
    /// # Errors
    /// 超时、对端关闭或协议错误。
    pub fn next_text(&mut self, timeout: Duration) -> Result<String, WsError> {
        match self.next_message(timeout)? {
            WsMessage::Text(text) => Ok(text),
            WsMessage::Binary(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        }
    }

    /// 主动关闭；关闭帧写失败按已关闭处理。
    pub fn close(mut self) {
        let _ = self.socket.close(None);
    }
}

/// 给底层 TCP 流设置读超时；明文与 rustls 两种流都能拿到 `TcpStream`。
fn set_read_timeout(stream: &mut Stream, timeout: Duration) -> Result<(), WsError> {
    let stream = match stream {
        tungstenite::stream::MaybeTlsStream::Plain(stream) => stream,
        tungstenite::stream::MaybeTlsStream::Rustls(stream) => &mut stream.sock,
        _ => return Ok(()),
    };
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|error| WsError::Handshake(error.to_string()))
}

fn handshake(url: &str, headers: &BTreeMap<String, String>) -> Result<Handshake, WsError> {
    let mut client = url
        .to_owned()
        .into_client_request()
        .map_err(|error| WsError::Request(error.to_string()))?;
    for (name, value) in headers {
        let name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|error| WsError::Request(error.to_string()))?;
        let value =
            HeaderValue::from_str(value).map_err(|error| WsError::Request(error.to_string()))?;
        client.headers_mut().insert(name, value);
    }
    let (socket, response) =
        tungstenite::connect(client).map_err(|error| WsError::Handshake(error.to_string()))?;
    let status = response.status().as_u16();
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, value) in response.headers() {
        map.entry(name.as_str().to_owned())
            .or_default()
            .push(value.to_str().unwrap_or_default().to_owned());
    }
    Ok((socket, status, map))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::net::TcpListener;
    use std::sync::mpsc::Receiver;

    use super::*;

    /// 一问一答服务端：读一条、回一条。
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
        let response = request_response(&request);
        assert_eq!(response.body, b"pong");
        assert_eq!(server.join().unwrap(), "ping");
    }

    fn request_response(request: &WsRequest) -> WsResponse {
        request_expect(request)
    }

    fn request_expect(request: &WsRequest) -> WsResponse {
        super::request(request).unwrap()
    }

    #[test]
    fn closed_before_a_reply_is_reported() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            let _ = socket.close(None);
        });
        let request = WsRequest::new(format!("ws://{address}/socket"));
        assert!(matches!(request_expect_err(&request), WsError::Closed));
    }

    fn request_expect_err(request: &WsRequest) -> WsError {
        super::request(request).unwrap_err()
    }

    /// 长连接服务端：把收到的文本转发给测试线程，再由测试决定何时回什么。
    fn session_server(
        replies: Vec<&'static str>,
    ) -> (String, Receiver<String>, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            for reply in replies {
                let received = socket.read().unwrap();
                if let Message::Text(text) = received {
                    tx.send(text).unwrap();
                }
                socket.send(Message::Text(reply.to_owned())).unwrap();
            }
            let _ = socket.close(None);
        });
        (format!("ws://{address}/socket"), rx, handle)
    }

    #[test]
    fn session_sends_and_reads_several_rounds() {
        let (url, received, server) = session_server(vec!["first", "second"]);
        let mut session = WsSession::connect(&url, &BTreeMap::new()).unwrap();
        session.send_text("hello-1").unwrap();
        let first = session.next_text(Duration::from_secs(5)).unwrap();
        session.send_text("hello-2").unwrap();
        let second = session.next_text(Duration::from_secs(5)).unwrap();
        assert_eq!((first.as_str(), second.as_str()), ("first", "second"));
        assert_eq!(received.recv().unwrap(), "hello-1");
        assert_eq!(received.recv().unwrap(), "hello-2");
        session.close();
        server.join().unwrap();
    }

    #[test]
    fn session_reports_timeout_instead_of_blocking_forever() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            // 读一条后保持连接、不回任何东西。
            let _ = socket.read();
            std::thread::sleep(Duration::from_millis(500));
            let _ = socket.close(None);
        });
        let mut session =
            WsSession::connect(&format!("ws://{address}/socket"), &BTreeMap::new()).unwrap();
        session.send_text("wait").unwrap();
        assert!(matches!(
            session.next_text(Duration::from_millis(100)),
            Err(WsError::Timeout)
        ));
    }
}
