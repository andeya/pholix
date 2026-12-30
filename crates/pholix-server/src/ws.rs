//! 最小 WebSocket 服务端（RFC 6455）：握手响应、文本帧发送与客户端帧读取。

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;

use base64::Engine as _;
use sha1::{Digest as _, Sha1};

use crate::{Request, Response};

const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_FRAME: u64 = 64 * 1024;

/// 一条客户端帧；只关心控制与文本帧。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    Text(String),
    Binary,
    Ping(Vec<u8>),
    Pong,
    Close,
}

/// 校验升级头并构造 101 响应；`on_open` 在响应头写完后接管连接。
#[must_use]
pub fn accept(request: &Request, on_open: impl Fn(TcpStream) + Send + Sync + 'static) -> Response {
    let upgrade = request
        .headers
        .get("upgrade")
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    let key = request
        .headers
        .get("sec-websocket-key")
        .map(|value| value.trim())
        .unwrap_or_default();
    if !upgrade || key.is_empty() {
        return Response::text(400, "text/plain; charset=utf-8", "websocket required");
    }
    let mut hasher = Sha1::new();
    hasher.update(key.as_bytes());
    hasher.update(GUID.as_bytes());
    let accept = base64::engine::general_purpose::STANDARD.encode(hasher.finalize());
    let mut headers = BTreeMap::new();
    headers.insert("Upgrade".to_owned(), "websocket".to_owned());
    headers.insert("Connection".to_owned(), "Upgrade".to_owned());
    headers.insert("Sec-WebSocket-Accept".to_owned(), accept);
    Response {
        status: 101,
        content_type: String::new(),
        headers,
        body: Vec::new(),
        file: None,
        stream: None,
        upgrade: Some(Arc::new(on_open)),
    }
}

/// 发送一条文本帧（服务端不掩码）。
///
/// # Errors
/// 连接断开或写失败。
pub fn send_text(stream: &mut TcpStream, text: &str) -> std::io::Result<()> {
    send_frame(stream, 0x1, text.as_bytes())
}

/// 回复 pong 帧。
///
/// # Errors
/// 连接断开或写失败。
pub fn send_pong(stream: &mut TcpStream, payload: &[u8]) -> std::io::Result<()> {
    send_frame(stream, 0xA, payload)
}

fn send_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8]) -> std::io::Result<()> {
    let mut frame = Vec::with_capacity(payload.len() + 10);
    frame.push(0x80 | opcode);
    let len = payload.len();
    if len < 126 {
        frame.push(len as u8);
    } else if len <= usize::from(u16::MAX) {
        frame.push(126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    frame.extend_from_slice(payload);
    stream.write_all(&frame)
}

/// 读取一条客户端帧（允许未掩码，便于测试）；单帧上限 64 KiB。
///
/// # Errors
/// 连接断开、超时或帧非法。
pub fn read_frame(stream: &mut TcpStream) -> std::io::Result<Frame> {
    let mut head = [0_u8; 2];
    stream.read_exact(&mut head)?;
    let opcode = head[0] & 0x0f;
    let masked = head[1] & 0x80 != 0;
    let mut len = u64::from(head[1] & 0x7f);
    if len == 126 {
        let mut ext = [0_u8; 2];
        stream.read_exact(&mut ext)?;
        len = u64::from(u16::from_be_bytes(ext));
    } else if len == 127 {
        let mut ext = [0_u8; 8];
        stream.read_exact(&mut ext)?;
        len = u64::from_be_bytes(ext);
    }
    if len > MAX_FRAME {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "websocket frame too large",
        ));
    }
    let mut mask = [0_u8; 4];
    if masked {
        stream.read_exact(&mut mask)?;
    }
    let mut payload = vec![0_u8; len as usize];
    stream.read_exact(&mut payload)?;
    if masked {
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[index % 4];
        }
    }
    Ok(match opcode {
        0x1 => Frame::Text(String::from_utf8_lossy(&payload).into_owned()),
        0x2 => Frame::Binary,
        0x8 => Frame::Close,
        0x9 => Frame::Ping(payload),
        _ => Frame::Pong,
    })
}
