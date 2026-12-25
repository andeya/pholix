//! 实时音频翻译：协议报文（编解码）与长连接会话。
//!
//! 复刻 TV `player/audio`：`AudioTranslationProtocol` 的报文形状取自
//! `OpenAiAudioTranslation.java`（`session.update` / `session.input_audio_buffer.append` /
//! `session.close`，事件 `session.updated` / `session.output_transcript.delta` /
//! `error` / `session.closed`）。其它提供方（Gemini / Doubao / 自定义）在同一接口后面
//! 逐步补齐，见 `docs/gaps-plan.md` §1。
//!
//! 只在原生端编译：实时协议靠 `pholix-net::ws` 的长连接（wap 上的浏览器 WebSocket
//! 适配见 `docs/platform-matrix.md`）。

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};

/// OpenAI 实时翻译的默认端点（TV 同名实现）。
pub const OPENAI_REALTIME_URL: &str =
    "wss://api.openai.com/v1/realtime/translations?model=gpt-realtime-translate";

/// 协议要求的采样率；OpenAI 实时翻译按 24 kHz 单声道 PCM16 收音频。
pub const REALTIME_RATE: u32 = 24_000;

/// 会话参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// `wss://` 端点；默认取 [`OPENAI_REALTIME_URL`]。
    pub endpoint: String,
    /// API key（写进 `Authorization: Bearer`）。
    pub key: String,
    /// 目标语言（协议字段 `session.audio.output.language`）。
    pub target_language: String,
}

impl Config {
    /// 用 OpenAI 端点构造。
    #[must_use]
    pub fn openai(key: impl Into<String>, target_language: impl Into<String>) -> Self {
        Self {
            endpoint: OPENAI_REALTIME_URL.to_owned(),
            key: key.into(),
            target_language: target_language.into(),
        }
    }
}

/// 会话事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// `session.updated`：参数已生效，可以送音频。
    Ready,
    /// `session.output_transcript.delta`：一段增量译文。
    Delta {
        text: String,
        /// 服务端给出的原文时间轴（毫秒）；缺失表示不提供。
        elapsed_ms: Option<i64>,
    },
    /// `error` 且原因是额度/频率限制。
    Limit,
    /// `error` 且原因是 key 无效或无权限。
    Access,
    /// 其它错误：保留服务端说明。
    Failed(String),
    /// `session.closed`：服务端已收尾。
    Finished,
}

/// 报文/会话失败原因。
#[derive(Debug)]
pub enum RealtimeError {
    /// 连接、发送或读取失败。
    Transport(pholix_net::ws::WsError),
    /// 报文不是合法 JSON 或缺少必需字段（服务端实现与协议不符）。
    Protocol(String),
}

impl fmt::Display for RealtimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(error) => write!(f, "{error}"),
            Self::Protocol(message) => write!(f, "realtime protocol: {message}"),
        }
    }
}

impl std::error::Error for RealtimeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Transport(error) => Some(error),
            Self::Protocol(_) => None,
        }
    }
}

impl From<pholix_net::ws::WsError> for RealtimeError {
    fn from(error: pholix_net::ws::WsError) -> Self {
        Self::Transport(error)
    }
}

/// `session.update`：声明输出语言。
#[must_use]
pub fn session_update(config: &Config) -> String {
    json!({
        "type": "session.update",
        "session": { "audio": { "output": { "language": config.target_language } } }
    })
    .to_string()
}

/// `session.input_audio_buffer.append`：把一帧交错 PCM 编成 base64。
#[must_use]
pub fn append_audio(pcm: &[i16]) -> String {
    let mut bytes = Vec::with_capacity(pcm.len() * 2);
    for sample in pcm {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    json!({
        "type": "session.input_audio_buffer.append",
        "audio": BASE64.encode(bytes),
    })
    .to_string()
}

/// `session.close`：告知服务端不再有音频。
#[must_use]
pub fn close() -> String {
    json!({ "type": "session.close" }).to_string()
}

/// 解析一条服务端事件；与协议无关的类型返回 `None`（心跳等不该打断会话）。
///
/// # Errors
/// 报文不是 JSON 对象，或 `error` 缺少 `error` 字段。
pub fn parse_event(message: &str) -> Result<Option<Event>, RealtimeError> {
    let value: Value = serde_json::from_str(message)
        .map_err(|error| RealtimeError::Protocol(error.to_string()))?;
    let object = value
        .as_object()
        .ok_or_else(|| RealtimeError::Protocol("event is not an object".to_owned()))?;
    let kind = object
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok(match kind {
        "session.updated" => Some(Event::Ready),
        "session.output_transcript.delta" => Some(Event::Delta {
            text: object
                .get("delta")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            elapsed_ms: object.get("elapsed_ms").and_then(Value::as_i64),
        }),
        "error" => Some(classify(&error_text(object)?)),
        "session.closed" => Some(Event::Finished),
        _ => None,
    })
}

/// `error` 事件按 `code` 归类；缺 `code` 时退回整段错误文本。
fn error_text(object: &serde_json::Map<String, Value>) -> Result<String, RealtimeError> {
    let error = object
        .get("error")
        .and_then(Value::as_object)
        .ok_or_else(|| RealtimeError::Protocol("error event without an error object".to_owned()))?;
    let code = error
        .get("code")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok(code.to_owned())
}

/// 把 `error` 事件的 code 折算成 [`Event`]；调用方拿到 `Failed(code)` 时自行分流。
#[must_use]
pub fn classify(code: &str) -> Event {
    match code {
        "rate_limit_exceeded" | "insufficient_quota" => Event::Limit,
        "invalid_api_key" | "insufficient_permissions" => Event::Access,
        other => Event::Failed(other.to_owned()),
    }
}

/// 一条长连接会话。
#[derive(Debug)]
pub struct Session {
    socket: pholix_net::ws::WsSession,
    config: Config,
}

impl Session {
    /// 连接并发送 `session.update`；随后等 [`Event::Ready`] 才可送音频。
    ///
    /// # Errors
    /// 握手失败或服务端拒绝更新。
    pub fn open(config: &Config) -> Result<Self, RealtimeError> {
        let mut headers = BTreeMap::new();
        headers.insert("Authorization".to_owned(), format!("Bearer {}", config.key));
        let mut socket = pholix_net::ws::WsSession::connect(&config.endpoint, &headers)?;
        socket.send_text(&session_update(config))?;
        Ok(Self {
            socket,
            config: config.clone(),
        })
    }

    /// 会话使用的配置。
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// 送一帧 PCM（调用方负责按 [`REALTIME_RATE`] 采样并切帧）。
    ///
    /// # Errors
    /// 连接已断开。
    pub fn send_audio(&mut self, pcm: &[i16]) -> Result<(), RealtimeError> {
        self.socket.send_text(&append_audio(pcm))?;
        Ok(())
    }

    /// 告知服务端音频结束。
    ///
    /// # Errors
    /// 连接已断开。
    pub fn finish(&mut self) -> Result<(), RealtimeError> {
        self.socket.send_text(&close())?;
        Ok(())
    }

    /// 等一条事件；协议外类型（心跳）返回 `None`，超时按 `Transport(Timeout)` 报错。
    ///
    /// # Errors
    /// 读超时、连接关闭或报文不合协议。
    pub fn next_event(&mut self, timeout: Duration) -> Result<Option<Event>, RealtimeError> {
        parse_event(&self.socket.next_text(timeout)?)
    }

    /// 关闭会话。
    pub fn close(self) {
        self.socket.close();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::net::TcpListener;
    use std::sync::mpsc::Receiver;
    use std::thread;

    use super::*;

    fn config() -> Config {
        Config::openai("sk-test", "zh")
    }

    #[test]
    fn session_update_declares_the_target_language() {
        let message = session_update(&config());
        let value: Value = serde_json::from_str(&message).unwrap();
        assert_eq!(value["type"], "session.update");
        assert_eq!(value["session"]["audio"]["output"]["language"], "zh");
    }

    #[test]
    fn append_audio_encodes_interleaved_pcm_as_base64() {
        let message = append_audio(&[0, 1, -1]);
        let value: Value = serde_json::from_str(&message).unwrap();
        assert_eq!(value["type"], "session.input_audio_buffer.append");
        let audio = value["audio"].as_str().unwrap();
        let bytes = BASE64.decode(audio).unwrap();
        assert_eq!(
            bytes,
            vec![0, 0, 1, 0, 0xFF, 0xFF],
            "小端 i16 交错，负数按补码"
        );
    }

    #[test]
    fn parses_the_events_the_protocol_defines() {
        assert_eq!(
            parse_event(r#"{"type":"session.updated"}"#).unwrap(),
            Some(Event::Ready)
        );
        assert_eq!(
            parse_event(
                r#"{"type":"session.output_transcript.delta","delta":"你好","elapsed_ms":1200}"#
            )
            .unwrap(),
            Some(Event::Delta {
                text: "你好".to_owned(),
                elapsed_ms: Some(1200)
            })
        );
        assert_eq!(
            parse_event(r#"{"type":"session.output_transcript.delta","delta":"hi"}"#).unwrap(),
            Some(Event::Delta {
                text: "hi".to_owned(),
                elapsed_ms: None
            })
        );
        assert_eq!(
            parse_event(r#"{"type":"error","error":{"code":"rate_limit_exceeded"}}"#).unwrap(),
            Some(Event::Limit)
        );
        assert_eq!(
            parse_event(r#"{"type":"error","error":{"code":"invalid_api_key"}}"#).unwrap(),
            Some(Event::Access)
        );
        assert_eq!(
            parse_event(r#"{"type":"error","error":{"code":"boom"}}"#).unwrap(),
            Some(Event::Failed("boom".to_owned()))
        );
        assert_eq!(
            parse_event(r#"{"type":"session.closed"}"#).unwrap(),
            Some(Event::Finished)
        );
        assert_eq!(
            parse_event(r#"{"type":"ping"}"#).unwrap(),
            None,
            "协议外类型不该打断会话"
        );
    }

    #[test]
    fn malformed_events_are_protocol_errors() {
        assert!(matches!(
            parse_event("not json"),
            Err(RealtimeError::Protocol(_))
        ));
        assert!(matches!(
            parse_event("[1,2]"),
            Err(RealtimeError::Protocol(_))
        ));
        assert!(matches!(
            parse_event(r#"{"type":"error"}"#),
            Err(RealtimeError::Protocol(_))
        ));
    }

    /// 回环服务端：记录收到的报文，按剧本逐条回复。
    fn mock_server(
        replies: Vec<&'static str>,
    ) -> (String, Receiver<String>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = pholix_net::ws::tungstenite::accept(stream).unwrap();
            for reply in replies {
                if let Ok(pholix_net::ws::tungstenite::Message::Text(text)) = socket.read() {
                    tx.send(text).unwrap();
                }
                socket
                    .send(pholix_net::ws::tungstenite::Message::Text(reply.to_owned()))
                    .unwrap();
            }
            let _ = socket.close(None);
        });
        (format!("ws://{address}/realtime"), rx, handle)
    }

    #[test]
    fn session_sends_audio_and_streams_transcript_deltas() {
        let (url, received, server) = mock_server(vec![
            r#"{"type":"session.updated"}"#,
            r#"{"type":"session.output_transcript.delta","delta":"你好","elapsed_ms":800}"#,
            r#"{"type":"session.closed"}"#,
        ]);
        let config = Config {
            endpoint: url,
            key: "sk-test".to_owned(),
            target_language: "zh".to_owned(),
        };
        let mut session = Session::open(&config).unwrap();
        assert_eq!(session.config(), &config, "会话要保留自己的配置");

        // 第一条报文是 session.update，且带 Bearer 头（服务端只回消息，不校验头）。
        let update = received.recv().unwrap();
        assert!(update.contains("session.update"), "{update}");

        assert_eq!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::Ready)
        );
        session.send_audio(&[0, 1, -1, 2]).unwrap();
        let append = received.recv().unwrap();
        assert!(
            append.contains("session.input_audio_buffer.append"),
            "{append}"
        );
        assert_eq!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::Delta {
                text: "你好".to_owned(),
                elapsed_ms: Some(800)
            })
        );
        session.finish().unwrap();
        assert_eq!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::Finished)
        );
        session.close();
        server.join().unwrap();
    }
}
