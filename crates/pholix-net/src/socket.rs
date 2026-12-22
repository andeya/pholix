//! 长连接 WebSocket：句柄表 + 事件队列，对应 TV `catvod/net` 的 `NetSocket`。
//!
//! 单消息 `ws` 走 `ws.rs`；这里给插件 `connect`/`socketSend`/`socketClose`
//! 提供持续收发。事件在读取线程排队，由 JS 侧泵取后回调。

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::Duration;

use tungstenite::client::IntoClientRequest;
use tungstenite::http::{HeaderName, HeaderValue};
use tungstenite::protocol::Message;
use tungstenite::stream::MaybeTlsStream;

/// 一次连接事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 握手成功。
    Open,
    /// 文本消息。
    Text(String),
    /// 二进制消息。
    Binary(Vec<u8>),
    /// 关闭帧。
    Close { code: Option<u16>, reason: String },
    /// 连接或读取错误，之后不会再收到事件。
    Error(String),
}

impl Event {
    /// 关闭类事件（回调后应释放句柄）。
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Close { .. } | Self::Error(_))
    }
}

enum Outgoing {
    Text(String),
    Binary(Vec<u8>),
    Close,
}

struct Connection {
    sender: mpsc::Sender<Outgoing>,
    events: Mutex<Vec<Event>>,
    closed: AtomicBool,
}

/// 连接句柄表；由 `JsEngine` 持有，读线程只保留 `Weak`。
#[derive(Default)]
pub struct Hub {
    next: AtomicI32,
    connections: Arc<Mutex<HashMap<i32, Arc<Connection>>>>,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub")
            .field("connections", &lock(&self.connections).len())
            .finish()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Hub {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 立刻返回句柄；握手与收发在后台线程完成。
    pub fn open(&self, url: String, headers: BTreeMap<String, String>) -> i32 {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (sender, receiver) = mpsc::channel();
        let connection = Arc::new(Connection {
            sender,
            events: Mutex::new(Vec::new()),
            closed: AtomicBool::new(false),
        });
        lock(&self.connections).insert(id, Arc::clone(&connection));
        let spawn_connection = Arc::clone(&connection);
        let spawned = std::thread::Builder::new()
            .name(format!("pholix-socket-{id}"))
            .spawn(move || run(&url, &headers, &spawn_connection, &receiver));
        if spawned.is_err() {
            lock(&self.connections).remove(&id);
            connection
                .events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(Event::Error("socket thread failed to start".to_owned()));
        }
        id
    }

    /// 发送一条消息；句柄不存在或已关闭返回 `false`。
    pub fn send(&self, id: i32, text: Option<&str>, bytes: Option<&[u8]>) -> bool {
        let Some(connection) = lock(&self.connections).get(&id).cloned() else {
            return false;
        };
        if connection.closed.load(Ordering::Relaxed) {
            return false;
        }
        let message = match (text, bytes) {
            (Some(text), _) => Outgoing::Text(text.to_owned()),
            (None, Some(bytes)) => Outgoing::Binary(bytes.to_vec()),
            (None, None) => return false,
        };
        connection.sender.send(message).is_ok()
    }

    /// 关闭并移除句柄；`cancel` 只影响关闭帧语义，当前都走正常关闭。
    pub fn close(&self, id: i32, cancel: bool) {
        let Some(connection) = lock(&self.connections).remove(&id) else {
            return;
        };
        let _ = cancel;
        connection.closed.store(true, Ordering::Relaxed);
        let _ = connection.sender.send(Outgoing::Close);
    }

    /// 取走当前排队的事件。
    #[must_use]
    pub fn events(&self, id: i32) -> Vec<Event> {
        let Some(connection) = lock(&self.connections).get(&id).cloned() else {
            return Vec::new();
        };
        let mut events = lock(&connection.events);
        let drained = std::mem::take(&mut *events);
        if drained.iter().any(Event::is_terminal) {
            drop(events);
            lock(&self.connections).remove(&id);
        }
        drained
    }

    /// 句柄是否仍存活。
    #[must_use]
    pub fn is_open(&self, id: i32) -> bool {
        lock(&self.connections).contains_key(&id)
    }

    /// 关闭全部连接。
    pub fn close_all(&self) {
        let ids: Vec<i32> = lock(&self.connections).keys().copied().collect();
        for id in ids {
            self.close(id, true);
        }
    }
}

fn run(
    url: &str,
    headers: &BTreeMap<String, String>,
    connection: &Arc<Connection>,
    receiver: &mpsc::Receiver<Outgoing>,
) {
    if let Err(error) = connected(url, headers, connection, receiver) {
        push(connection, Event::Error(error));
    }
}

fn connected(
    url: &str,
    headers: &BTreeMap<String, String>,
    connection: &Arc<Connection>,
    receiver: &mpsc::Receiver<Outgoing>,
) -> Result<(), String> {
    let mut request = url
        .to_owned()
        .into_client_request()
        .map_err(|error| error.to_string())?;
    for (name, value) in headers {
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(|error| error.to_string())?;
        let value = HeaderValue::from_str(value).map_err(|error| error.to_string())?;
        request.headers_mut().insert(name, value);
    }
    let (mut socket, _) = tungstenite::connect(request).map_err(|error| error.to_string())?;
    if let MaybeTlsStream::Plain(stream) = socket.get_ref() {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    }
    if let MaybeTlsStream::Rustls(stream) = socket.get_ref() {
        let _ = stream
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(200)));
    }
    push(connection, Event::Open);
    loop {
        while let Ok(outgoing) = receiver.try_recv() {
            match outgoing {
                Outgoing::Text(text) => socket
                    .send(Message::Text(text))
                    .map_err(|error| error.to_string())?,
                Outgoing::Binary(bytes) => socket
                    .send(Message::Binary(bytes))
                    .map_err(|error| error.to_string())?,
                Outgoing::Close => {
                    let _ = socket.close(None);
                    return Ok(());
                }
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => push(connection, Event::Text(text)),
            Ok(Message::Binary(bytes)) => push(connection, Event::Binary(bytes)),
            Ok(Message::Ping(bytes)) => {
                let _ = socket.send(Message::Pong(bytes));
            }
            Ok(Message::Close(frame)) => {
                let (code, reason) = frame.map_or((None, String::new()), |frame| {
                    (Some(u16::from(frame.code)), frame.reason.to_string())
                });
                push(connection, Event::Close { code, reason });
                return Ok(());
            }
            Ok(Message::Pong(_) | Message::Frame(_)) => {}
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                push(
                    connection,
                    Event::Close {
                        code: None,
                        reason: String::new(),
                    },
                );
                return Ok(());
            }
            Err(error) => return Err(error.to_string()),
        }
    }
}

fn push(connection: &Connection, event: Event) {
    if event.is_terminal() {
        connection.closed.store(true, Ordering::Relaxed);
    }
    connection
        .events
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(event);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::net::TcpListener;
    use std::time::Instant;

    use super::*;

    fn wait(hub: &Hub, id: i32, want: impl Fn(&Event) -> bool) -> Event {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Some(event) = hub.events(id).into_iter().find(|event| want(event)) {
                return event;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("event did not arrive");
    }

    #[test]
    fn echoes_text_and_delivers_open_and_close() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            let message = socket.read().unwrap();
            assert_eq!(message, Message::Text("ping".to_owned()));
            socket.send(Message::Text("pong".to_owned())).unwrap();
            socket.close(None).unwrap();
            let _ = socket.read();
        });
        let hub = Hub::new();
        let id = hub.open(format!("ws://{address}/socket"), BTreeMap::new());
        wait(&hub, id, |event| *event == Event::Open);
        assert!(hub.send(id, Some("ping"), None));
        assert_eq!(
            wait(&hub, id, |event| matches!(event, Event::Text(_))),
            Event::Text("pong".to_owned())
        );
        let deadline = Instant::now() + Duration::from_secs(2);
        while hub.is_open(id) && Instant::now() < deadline {
            drop(hub.events(id));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!hub.is_open(id), "关闭事件取走后句柄应释放");
        server.join().unwrap();
    }

    #[test]
    fn sending_to_an_unknown_handle_fails() {
        let hub = Hub::new();
        assert!(!hub.send(99, Some("x"), None));
        assert!(!hub.send(99, None, None));
        assert!(hub.events(99).is_empty());
    }
}
