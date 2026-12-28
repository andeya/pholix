//! 实时音频翻译：四家提供方（OpenAI / Gemini / 豆包 / 自定义）的协议编解码与长连接会话。
//!
//! 实现：``（`session.update` /
//! `session.input_audio_buffer.append` / `session.close`）、`GeminiAudioTranslation`
//! （BidiGenerateContent 的 `setup` / `realtimeInput` / `audioStreamEnd`）、
//! `DoubaoAudioTranslation`（v4 AST v2 的 protobuf 二进制包）与
//! `CustomRealtimeAudioTranslation`（`start` / `caption` / `finish`，带时间轴整句字幕）。
//! 会话参数见 [`Config`]，报文编解码与解析见 [`ProtocolState`] 与各家纯函数。
//!
//! 只在原生端编译：实时协议靠 `pholix-net::ws` 的长连接（wasm 上的浏览器 WebSocket
//! 适配见 `docs/platform-matrix.md`）。

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use pholix_net::ws::{WsMessage, WsSession};
use serde_json::{Map, Value, json};

/// OpenAI 实时翻译的默认端点。
pub const OPENAI_REALTIME_URL: &str =
    "wss://api.openai.com/v1/realtime/translations?model=gpt-realtime-translate";
/// Gemini 实时翻译的默认端点（BidiGenerateContent）。
pub const GEMINI_REALTIME_URL: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
/// 豆包实时语音翻译的默认端点（v4 AST v2）。
pub const DOUBAO_REALTIME_URL: &str = "wss://openspeech.bytedance.com/api/v4/ast/v2/translate";
/// 豆包实时翻译资源 ID。
pub const DOUBAO_RESOURCE: &str = "volc.service_type.10053";
/// 自定义实时翻译服务追加的路径。
pub const CUSTOM_REALTIME_PATH: &str = "/v1/audio/translate/realtime";
/// OpenAI 采样率：24 kHz 单声道 PCM16。
pub const REALTIME_RATE: u32 = 24_000;
/// Gemini / 豆包 / 自定义采样率：16 kHz 单声道 PCM16。
pub const REALTIME_RATE_16K: u32 = 16_000;
/// 未指定分帧时长时的默认帧长（毫秒）。
pub const DEFAULT_FRAME_MS: u32 = 100;

/// 豆包协议事件号。
const DOUBAO_START_SESSION: u32 = 100;
const DOUBAO_FINISH_SESSION: u32 = 102;
const DOUBAO_TASK_REQUEST: u32 = 200;
const DOUBAO_SESSION_STARTED: u64 = 150;
const DOUBAO_SESSION_CANCELED: u64 = 151;
const DOUBAO_SESSION_FINISHED: u64 = 152;
const DOUBAO_SESSION_FAILED: u64 = 153;
const DOUBAO_TRANSLATION_START: u64 = 653;
const DOUBAO_TRANSLATION_DELTA: u64 = 654;
const DOUBAO_TRANSLATION_END: u64 = 655;

/// 自定义协议每毫秒的字节数（16 kHz × 2 字节）。
const CUSTOM_BYTES_PER_MS: u64 = REALTIME_RATE_16K as u64 * 2 / 1000;

/// 提供方。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Provider {
    /// OpenAI 实时翻译。
    #[default]
    OpenAi,
    /// Gemini Live 翻译。
    Gemini,
    /// 豆包实时语音翻译。
    Doubao,
    /// 自定义实时翻译服务。
    Custom,
}

impl Provider {
    /// 采样率（单声道 PCM16）。
    #[must_use]
    pub const fn sample_rate(self) -> u32 {
        match self {
            Self::OpenAi => REALTIME_RATE,
            Self::Gemini | Self::Doubao | Self::Custom => REALTIME_RATE_16K,
        }
    }

    /// 建议的分帧时长（毫秒）；OpenAI 未规定，按 [`DEFAULT_FRAME_MS`] 处理。
    #[must_use]
    pub const fn frame_duration_ms(self) -> u32 {
        match self {
            Self::OpenAi => 0,
            Self::Gemini => 100,
            Self::Doubao => 80,
            Self::Custom => 20,
        }
    }

    /// 定稿事件是否带源音频结束时间（毫秒）。
    #[must_use]
    pub const fn returns_source_end_time(self) -> bool {
        matches!(self, Self::Doubao | Self::Custom)
    }

    /// 结束音频后服务端是否回显结束事件（Gemini 不回）。
    #[must_use]
    pub const fn acknowledges_finish(self) -> bool {
        !matches!(self, Self::Gemini)
    }

    /// 是否支持会话恢复（Gemini 的 `sessionResumption` 句柄，连接中断或 `goAway` 后可续接）。
    #[must_use]
    pub const fn supports_resumption(self) -> bool {
        matches!(self, Self::Gemini)
    }
}

/// 会话参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// 提供方。
    pub provider: Provider,
    /// `wss://` 端点（自定义为完整实时端点）。
    pub endpoint: String,
    /// API key（各家的请求头不同，见 [`request_headers`]）。
    pub key: String,
    /// 源语言（豆包/自定义用；空串或 `auto` 表示自动检测）。
    pub source_language: String,
    /// 目标语言。
    pub target_language: String,
}

impl Config {
    /// 用 OpenAI 端点构造。
    #[must_use]
    pub fn openai(key: impl Into<String>, target_language: impl Into<String>) -> Self {
        Self {
            provider: Provider::OpenAi,
            endpoint: OPENAI_REALTIME_URL.to_owned(),
            key: key.into(),
            source_language: String::new(),
            target_language: target_language.into(),
        }
    }

    /// 用 Gemini 端点构造（`target_language` 接受 `zh-CN`/`zh-TW` 标签）。
    #[must_use]
    pub fn gemini(key: impl Into<String>, target_language: impl Into<String>) -> Self {
        Self {
            provider: Provider::Gemini,
            endpoint: GEMINI_REALTIME_URL.to_owned(),
            key: key.into(),
            source_language: String::new(),
            target_language: target_language.into(),
        }
    }

    /// 用豆包端点构造。
    #[must_use]
    pub fn doubao(
        key: impl Into<String>,
        source_language: impl Into<String>,
        target_language: impl Into<String>,
    ) -> Self {
        Self {
            provider: Provider::Doubao,
            endpoint: DOUBAO_REALTIME_URL.to_owned(),
            key: key.into(),
            source_language: source_language.into(),
            target_language: target_language.into(),
        }
    }

    /// 用自定义服务地址构造：按规则追加 [`CUSTOM_REALTIME_PATH`]，http(s) 映射到 ws(s)。
    #[must_use]
    pub fn custom(
        endpoint: impl AsRef<str>,
        key: impl Into<String>,
        source_language: impl Into<String>,
        target_language: impl Into<String>,
    ) -> Self {
        Self {
            provider: Provider::Custom,
            endpoint: custom_realtime_url(endpoint.as_ref()),
            key: key.into(),
            source_language: source_language.into(),
            target_language: target_language.into(),
        }
    }

    /// 采样率（单声道 PCM16）。
    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.provider.sample_rate()
    }

    /// 分帧时长（毫秒）；提供方未规定时取 [`DEFAULT_FRAME_MS`]。
    #[must_use]
    pub const fn frame_duration_ms(&self) -> u32 {
        match self.provider.frame_duration_ms() {
            0 => DEFAULT_FRAME_MS,
            ms => ms,
        }
    }

    /// 结束音频后是否需要等服务端回显结束事件。
    #[must_use]
    pub const fn acknowledges_finish(&self) -> bool {
        self.provider.acknowledges_finish()
    }
}

/// 自定义服务的实时端点：保留基础路径，追加 [`CUSTOM_REALTIME_PATH`]。
#[must_use]
pub fn custom_realtime_url(base: &str) -> String {
    let trimmed = base.trim().trim_end_matches('/');
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return format!("{trimmed}{CUSTOM_REALTIME_PATH}");
    };
    let mapped = match scheme.to_ascii_lowercase().as_str() {
        "http" => "ws",
        "https" => "wss",
        _ => scheme,
    };
    let (host, path) = match rest.split_once('/') {
        Some((host, path)) => (host, format!("/{path}")),
        None => (rest, String::new()),
    };
    format!("{mapped}://{host}{path}{CUSTOM_REALTIME_PATH}")
}

/// 服务端给出的带时间轴整句字幕（自定义协议 `caption` 事件）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimedCaption {
    /// 同一句字幕的标识；同 id 的后续事件是它的增长。
    pub id: String,
    /// 起点（毫秒）。
    pub start_ms: i64,
    /// 终点（毫秒）。
    pub end_ms: i64,
    /// 译文。
    pub text: String,
    /// 是否已定稿。
    pub complete: bool,
}

/// 会话事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 会话就绪：参数已生效，可以送音频。
    Ready,
    /// 开始一段新的字幕（上一段已结束）。
    NewSegment,
    /// 一段增量译文。
    Delta {
        text: String,
        /// 服务端给出的原文时间轴（毫秒）；缺失表示不提供。
        elapsed_ms: Option<i64>,
    },
    /// 一句译文定稿（豆包 `TRANSLATION_END`，可带源音频结束时间）。
    Final {
        text: String,
        source_end_ms: Option<i64>,
    },
    /// 带时间轴的整句字幕（自定义协议）。
    Caption(TimedCaption),
    /// 额度/频率限制。
    Limit,
    /// key 无效或无权限。
    Access,
    /// 其它错误：保留服务端说明。
    Failed(String),
    /// 服务端已收尾。
    Finished,
    /// 服务端预告即将断开（Gemini `goAway`），剩余毫秒。
    GoAway { time_left_ms: u64 },
    /// 会话恢复句柄（Gemini `sessionResumptionUpdate`；空串表示不可恢复）。
    Resumption { handle: String },
}

/// 报文/会话失败原因。
#[derive(Debug)]
pub enum RealtimeError {
    /// 连接、发送或读取失败。
    Transport(pholix_net::ws::WsError),
    /// 报文不是合法 JSON/二进制，或缺少必需字段（服务端实现与协议不符）。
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

fn protocol(message: impl Into<String>) -> RealtimeError {
    RealtimeError::Protocol(message.into())
}

/// 一次要发出的 WebSocket 消息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outgoing {
    /// 文本（JSON）。
    Text(String),
    /// 二进制（豆包 protobuf / 自定义 PCM）。
    Binary(Vec<u8>),
}

/// 各提供方的握手请求头。
#[must_use]
pub fn request_headers(config: &Config) -> BTreeMap<String, String> {
    let mut headers = BTreeMap::new();
    match config.provider {
        Provider::OpenAi => {
            headers.insert("Authorization".to_owned(), format!("Bearer {}", config.key));
        }
        Provider::Gemini => {
            headers.insert("x-goog-api-key".to_owned(), config.key.clone());
        }
        Provider::Doubao => {
            headers.insert("X-Api-Key".to_owned(), config.key.clone());
            headers.insert("X-Api-Resource-Id".to_owned(), DOUBAO_RESOURCE.to_owned());
        }
        Provider::Custom => {
            if !config.key.is_empty() {
                headers.insert("Authorization".to_owned(), format!("Bearer {}", config.key));
            }
        }
    }
    headers
}

/// `session.update`：OpenAI 声明输出语言。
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
    json!({
        "type": "session.input_audio_buffer.append",
        "audio": BASE64.encode(pcm_bytes(pcm)),
    })
    .to_string()
}

/// `session.close`：OpenAI 告知服务端不再有音频。
#[must_use]
pub fn close() -> String {
    json!({ "type": "session.close" }).to_string()
}

/// 交错 `i16` → 小端字节（PCM16）。
fn pcm_bytes(pcm: &[i16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(pcm.len() * 2);
    for sample in pcm {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

/// OpenAI 事件解析；与协议无关的类型返回 `None`（心跳等不该打断会话）。
///
/// # Errors
/// 报文不是 JSON 对象，或 `error` 缺少 `error` 字段。
pub fn parse_event(message: &str) -> Result<Option<Event>, RealtimeError> {
    let value: Value =
        serde_json::from_str(message).map_err(|error| protocol(error.to_string()))?;
    let object = value
        .as_object()
        .ok_or_else(|| protocol("event is not an object"))?;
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
fn error_text(object: &Map<String, Value>) -> Result<String, RealtimeError> {
    let error = object
        .get("error")
        .and_then(Value::as_object)
        .ok_or_else(|| protocol("error event without an error object"))?;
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

/// Gemini 目标语言映射（`zh-TW` → `zh-Hant`，`zh-CN` → `zh-Hans`）。
fn gemini_language(target: &str) -> &str {
    match target {
        "zh-TW" => "zh-Hant",
        "zh-CN" => "zh-Hans",
        other => other,
    }
}

/// Gemini `setup` 报文；`handle` 非空时带会话恢复句柄。
#[must_use]
pub fn gemini_setup(config: &Config, handle: &str) -> String {
    let translation = json!({
        "targetLanguageCode": gemini_language(&config.target_language),
        "echoTargetLanguage": true,
    });
    let generation = json!({
        "responseModalities": ["AUDIO"],
        "translationConfig": translation,
    });
    let resumption = if handle.is_empty() {
        json!({})
    } else {
        json!({ "handle": handle })
    };
    json!({
        "setup": {
            "model": "models/gemini-4-live-translate",
            "outputAudioTranscription": {},
            "generationConfig": generation,
            "contextWindowCompression": { "slidingWindow": {} },
            "sessionResumption": resumption,
        }
    })
    .to_string()
}

/// Gemini `realtimeInput`：16 kHz PCM 编成 base64。
#[must_use]
pub fn gemini_audio(pcm: &[i16]) -> String {
    json!({
        "realtimeInput": {
            "audio": {
                "mimeType": "audio/pcm;rate=16000",
                "data": BASE64.encode(pcm_bytes(pcm)),
            }
        }
    })
    .to_string()
}

/// 解析 Gemini 的 `goAway.timeLeft`（如 `1.5s` / `1.5S`）。
fn duration_ms(text: &str) -> Option<u64> {
    let seconds = text.strip_suffix('s').or_else(|| text.strip_suffix('S'))?;
    let value: f64 = seconds.parse().ok()?;
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    Some((value * 1000.0).round() as u64)
}

/// Gemini 服务端事件解析。
///
/// # Errors
/// 报文不是 JSON 对象。
pub fn gemini_parse(message: &str) -> Result<Option<Event>, RealtimeError> {
    let value: Value =
        serde_json::from_str(message).map_err(|error| protocol(error.to_string()))?;
    let object = value
        .as_object()
        .ok_or_else(|| protocol("event is not an object"))?;
    if object.contains_key("setupComplete") {
        return Ok(Some(Event::Ready));
    }
    if let Some(go_away) = object.get("goAway").and_then(Value::as_object) {
        let time_left_ms = go_away
            .get("timeLeft")
            .and_then(Value::as_str)
            .and_then(duration_ms)
            .unwrap_or(0);
        return Ok(Some(Event::GoAway { time_left_ms }));
    }
    if let Some(error) = object.get("error").and_then(Value::as_object) {
        let status = error.get("code").and_then(Value::as_i64).unwrap_or(0);
        return Ok(Some(match status {
            401 | 403 => Event::Access,
            429 | 456 => Event::Limit,
            other => Event::Failed(other.to_string()),
        }));
    }
    if let Some(resumption) = object
        .get("sessionResumptionUpdate")
        .and_then(Value::as_object)
    {
        let resumable = resumption
            .get("resumable")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let handle = if resumable {
            resumption
                .get("newHandle")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        } else {
            String::new()
        };
        return Ok(Some(Event::Resumption { handle }));
    }
    let Some(content) = object.get("serverContent").and_then(Value::as_object) else {
        return Ok(None);
    };
    let text = content
        .get("outputTranscription")
        .and_then(Value::as_object)
        .and_then(|transcript| transcript.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !text.is_empty() {
        return Ok(Some(Event::Delta {
            text: text.to_owned(),
            elapsed_ms: None,
        }));
    }
    let flag = |key: &str| content.get(key).and_then(Value::as_bool).unwrap_or(false);
    if flag("turnComplete") || flag("interrupted") {
        return Ok(Some(Event::NewSegment));
    }
    Ok(None)
}

/// protobuf 线格式写入：varint。
fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

/// protobuf 线格式写入：`field` 的字节串（wire type 2）。
fn put_bytes(out: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    put_varint(out, u64::from(field) << 3 | 2);
    put_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

/// protobuf 线格式写入：`field` 的 varint（wire type 0）。
fn put_uint(out: &mut Vec<u8>, field: u32, value: u64) {
    put_varint(out, u64::from(field) << 3);
    put_varint(out, value);
}

/// protobuf 线格式写入：`field` 的字符串（wire type 2）。
fn put_string(out: &mut Vec<u8>, field: u32, text: &str) {
    put_bytes(out, field, text.as_bytes());
}

/// 随机 UUID v4（豆包会话 metadata 用；不引第三方 crate）。
fn random_uuid() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let mut state = (nanos as u64)
        ^ ((nanos >> 64) as u64).rotate_left(17)
        ^ COUNTER
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ 0x5851_f42d_4c95_7f2d;
    let mut bytes = [0_u8; 16];
    for byte in &mut bytes {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        *byte = (state >> 32) as u8;
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = |slice: &[u8]| -> String { slice.iter().map(|byte| format!("{byte:02x}")).collect() };
    format!(
        "{}-{}-{}-{}-{}",
        hex(&bytes[0..4]),
        hex(&bytes[4..6]),
        hex(&bytes[6..8]),
        hex(&bytes[8..10]),
        hex(&bytes[10..16])
    )
}

/// 豆包会话 metadata（`SessionMeta`，字段 6 为会话 id）。
fn doubao_metadata(id: &str) -> Vec<u8> {
    let mut out = Vec::new();
    put_string(&mut out, 6, id);
    out
}

/// 豆包请求包：字段 1 metadata、字段 2 event，可选字段 4 音频、字段 6 请求体。
fn doubao_packet(
    metadata: &[u8],
    event: u32,
    audio: Option<&[u8]>,
    request: Option<&[u8]>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(metadata.len() + 64);
    put_bytes(&mut out, 1, metadata);
    put_uint(&mut out, 2, u64::from(event));
    if let Some(audio) = audio {
        put_bytes(&mut out, 4, audio);
    }
    if let Some(request) = request {
        put_bytes(&mut out, 6, request);
    }
    out
}

/// 豆包音频格式：`wav`/`raw`/16000/16 位/单声道。
fn doubao_audio_format() -> Vec<u8> {
    let mut out = Vec::new();
    put_string(&mut out, 4, "wav");
    put_string(&mut out, 5, "raw");
    put_uint(&mut out, 7, u64::from(REALTIME_RATE_16K));
    put_uint(&mut out, 8, 16);
    put_uint(&mut out, 9, 1);
    out
}

/// 豆包翻译请求：`s2t` + 源语言 + 目标语言。
fn doubao_languages(source: &str, target: &str) -> Vec<u8> {
    let mut out = Vec::new();
    put_string(&mut out, 1, "s2t");
    put_string(&mut out, 2, source);
    put_string(&mut out, 3, target);
    out
}

/// 豆包开始会话包。
#[must_use]
pub fn doubao_start_packet(config: &Config, metadata: &[u8]) -> Vec<u8> {
    doubao_packet(
        metadata,
        DOUBAO_START_SESSION,
        Some(&doubao_audio_format()),
        Some(&doubao_languages(
            &config.source_language,
            &config.target_language,
        )),
    )
}

/// 豆包音频包：字段 4 为 `{field 14: pcm}`。
#[must_use]
pub fn doubao_audio_packet(metadata: &[u8], pcm: &[i16]) -> Vec<u8> {
    let mut audio = Vec::new();
    put_bytes(&mut audio, 14, &pcm_bytes(pcm));
    doubao_packet(metadata, DOUBAO_TASK_REQUEST, Some(&audio), None)
}

/// 豆包结束会话包。
#[must_use]
pub fn doubao_finish_packet(metadata: &[u8]) -> Vec<u8> {
    doubao_packet(metadata, DOUBAO_FINISH_SESSION, None, None)
}

/// 读一个 varint。
fn read_varint(input: &[u8]) -> Result<(u64, &[u8]), RealtimeError> {
    let mut value = 0_u64;
    let mut shift = 0_u32;
    for (index, byte) in input.iter().enumerate() {
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok((value, &input[index + 1..]));
        }
        shift += 7;
        if shift >= 64 {
            break;
        }
    }
    Err(protocol("Invalid AST response"))
}

/// 读一个 length-delimited 字段。
fn read_bytes(input: &[u8]) -> Result<(&[u8], &[u8]), RealtimeError> {
    let (length, rest) = read_varint(input)?;
    let length = usize::try_from(length).map_err(|_| protocol("Invalid AST response"))?;
    let Some((bytes, rest)) = rest.split_at_checked(length) else {
        return Err(protocol("Invalid AST response"));
    };
    Ok((bytes, rest))
}

/// 跳过一个未知字段。
fn skip_field(input: &[u8], wire: u64) -> Result<&[u8], RealtimeError> {
    match wire {
        0 => Ok(read_varint(input)?.1),
        1 => input
            .get(8..)
            .ok_or_else(|| protocol("Invalid AST response")),
        2 => Ok(read_bytes(input)?.1),
        5 => input
            .get(4..)
            .ok_or_else(|| protocol("Invalid AST response")),
        _ => Err(protocol("Invalid AST response")),
    }
}

/// 豆包服务端包解析。
///
/// # Errors
/// 包不是合法的 protobuf 线格式。
pub fn doubao_parse(message: &[u8]) -> Result<Option<Event>, RealtimeError> {
    let mut input = message;
    let mut event = 0_u64;
    let mut text = String::new();
    let mut end_time_ms: Option<i64> = None;
    while !input.is_empty() {
        let (tag, rest) = read_varint(input)?;
        input = rest;
        let field = tag >> 3;
        let wire = tag & 7;
        match (field, wire) {
            (2, 0) => {
                let (value, rest) = read_varint(input)?;
                event = value;
                input = rest;
            }
            (4, 2) => {
                let (bytes, rest) = read_bytes(input)?;
                text = String::from_utf8_lossy(bytes).into_owned();
                input = rest;
            }
            (6, 0) => {
                let (value, rest) = read_varint(input)?;
                end_time_ms = Some(value as i64);
                input = rest;
            }
            _ => input = skip_field(input, wire)?,
        }
    }
    Ok(match event {
        DOUBAO_SESSION_STARTED => Some(Event::Ready),
        DOUBAO_SESSION_FINISHED => Some(Event::Finished),
        DOUBAO_SESSION_CANCELED | DOUBAO_SESSION_FAILED => Some(Event::Failed(event.to_string())),
        DOUBAO_TRANSLATION_START => Some(Event::NewSegment),
        DOUBAO_TRANSLATION_DELTA => Some(Event::Delta {
            text,
            elapsed_ms: None,
        }),
        DOUBAO_TRANSLATION_END => Some(Event::Final {
            text,
            source_end_ms: end_time_ms.filter(|ms| *ms >= 0),
        }),
        _ => None,
    })
}

/// 自定义协议 `start` 报文。
#[must_use]
pub fn custom_start(config: &Config) -> String {
    let mut event = Map::new();
    event.insert("type".to_owned(), Value::String("start".to_owned()));
    let source = config.source_language.trim();
    if !source.is_empty() && !source.eq_ignore_ascii_case("auto") {
        event.insert(
            "source_language".to_owned(),
            Value::String(source.to_owned()),
        );
    }
    event.insert(
        "target_language".to_owned(),
        Value::String(config.target_language.clone()),
    );
    Value::Object(event).to_string()
}

/// 自定义协议必填的非空字符串字段。
fn custom_text(object: &Map<String, Value>, name: &str) -> Result<String, RealtimeError> {
    let text = object
        .get(name)
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| protocol(format!("Invalid {name}")))?;
    Ok(text.to_owned())
}

/// 自定义协议必填的整数毫秒字段。
fn custom_milliseconds(object: &Map<String, Value>, name: &str) -> Result<i64, RealtimeError> {
    object
        .get(name)
        .and_then(Value::as_i64)
        .ok_or_else(|| protocol(format!("Invalid {name}")))
}

/// 自定义协议 `caption` 事件的字幕体。
fn custom_caption(object: &Map<String, Value>) -> Result<TimedCaption, RealtimeError> {
    let start_ms = custom_milliseconds(object, "start_ms")?;
    let end_ms = custom_milliseconds(object, "end_ms")?;
    let complete = object
        .get("final")
        .and_then(Value::as_bool)
        .ok_or_else(|| protocol("Invalid realtime translation caption"))?;
    let text = custom_text(object, "text")?;
    let text = text.trim().to_owned();
    if start_ms < 0 || end_ms <= start_ms || text.is_empty() {
        return Err(protocol("Invalid realtime translation caption"));
    }
    Ok(TimedCaption {
        id: custom_text(object, "id")?,
        start_ms,
        end_ms,
        text,
        complete,
    })
}

/// 同一句字幕必须增长；换句时上一句必须已定稿且起点不倒退。
fn custom_follows(last: Option<&TimedCaption>, caption: &TimedCaption) -> bool {
    let Some(last) = last else {
        return true;
    };
    if caption.id == last.id {
        !last.complete && caption.start_ms == last.start_ms && caption.end_ms >= last.end_ms
    } else {
        last.complete && caption.start_ms >= last.start_ms
    }
}

/// 协议状态：豆包会话 metadata 与自定义协议的字幕顺序校验。
#[derive(Debug)]
pub struct ProtocolState {
    metadata: Vec<u8>,
    sent_bytes: u64,
    ready: bool,
    last_caption: Option<TimedCaption>,
}

impl ProtocolState {
    /// 新会话状态（豆包生成会话 metadata）。
    #[must_use]
    pub fn new() -> Self {
        Self {
            metadata: doubao_metadata(&random_uuid()),
            sent_bytes: 0,
            ready: false,
            last_caption: None,
        }
    }

    /// 会话开始报文；`handle` 非空时用于恢复已有会话（仅 Gemini 支持，其它提供方忽略）。
    #[must_use]
    pub fn start(&mut self, config: &Config, handle: &str) -> Outgoing {
        match config.provider {
            Provider::OpenAi => Outgoing::Text(session_update(config)),
            Provider::Gemini => Outgoing::Text(gemini_setup(config, handle)),
            Provider::Doubao => Outgoing::Binary(doubao_start_packet(config, &self.metadata)),
            Provider::Custom => Outgoing::Text(custom_start(config)),
        }
    }

    /// 一帧 PCM 的发送报文（自定义协议同时累计已发送字节数，用于校验字幕时间轴）。
    #[must_use]
    pub fn audio(&mut self, config: &Config, pcm: &[i16]) -> Outgoing {
        match config.provider {
            Provider::OpenAi => Outgoing::Text(append_audio(pcm)),
            Provider::Gemini => Outgoing::Text(gemini_audio(pcm)),
            Provider::Doubao => Outgoing::Binary(doubao_audio_packet(&self.metadata, pcm)),
            Provider::Custom => {
                self.sent_bytes += pcm.len() as u64 * 2;
                Outgoing::Binary(pcm_bytes(pcm))
            }
        }
    }

    /// 结束音频报文。
    #[must_use]
    pub fn finish(&mut self, config: &Config) -> Outgoing {
        match config.provider {
            Provider::OpenAi => Outgoing::Text(close()),
            Provider::Gemini => {
                Outgoing::Text(json!({ "realtimeInput": { "audioStreamEnd": true } }).to_string())
            }
            Provider::Doubao => Outgoing::Binary(doubao_finish_packet(&self.metadata)),
            Provider::Custom => Outgoing::Text(json!({ "type": "finish" }).to_string()),
        }
    }

    /// 解析一条服务端消息。
    ///
    /// # Errors
    /// 报文不符合该提供方的协议。
    pub fn read(
        &mut self,
        config: &Config,
        message: WsMessage,
    ) -> Result<Option<Event>, RealtimeError> {
        match config.provider {
            Provider::OpenAi => match message {
                WsMessage::Text(text) => parse_event(&text),
                WsMessage::Binary(bytes) => parse_event(&String::from_utf8_lossy(&bytes)),
            },
            Provider::Gemini => match message {
                WsMessage::Text(text) => gemini_parse(&text),
                WsMessage::Binary(bytes) => gemini_parse(&String::from_utf8_lossy(&bytes)),
            },
            Provider::Doubao => match message {
                WsMessage::Binary(bytes) => doubao_parse(&bytes),
                WsMessage::Text(text) => doubao_parse(text.as_bytes()),
            },
            Provider::Custom => match message {
                WsMessage::Text(text) => self.custom_read(&text),
                WsMessage::Binary(_) => {
                    Err(protocol("Expected a realtime translation text message"))
                }
            },
        }
    }

    fn custom_read(&mut self, message: &str) -> Result<Option<Event>, RealtimeError> {
        let value: Value = serde_json::from_str(message)
            .map_err(|_| protocol("Invalid realtime translation event"))?;
        let object = value
            .as_object()
            .ok_or_else(|| protocol("Invalid realtime translation event"))?;
        let kind = custom_text(object, "type")?;
        match kind.as_str() {
            "ready" => {
                if self.ready {
                    return Err(protocol("Duplicate realtime translation ready"));
                }
                self.ready = true;
                Ok(Some(Event::Ready))
            }
            "finished" => {
                if !self.ready
                    || self
                        .last_caption
                        .as_ref()
                        .is_some_and(|caption| !caption.complete)
                {
                    return Err(protocol("Unfinished realtime translation caption"));
                }
                Ok(Some(Event::Finished))
            }
            "caption" => {
                let caption = custom_caption(object)?;
                let sent_ms = (self.sent_bytes / CUSTOM_BYTES_PER_MS) as i64;
                if !self.ready
                    || caption.end_ms > sent_ms
                    || !custom_follows(self.last_caption.as_ref(), &caption)
                {
                    return Err(protocol("Invalid realtime translation caption order"));
                }
                self.last_caption = Some(caption.clone());
                Ok(Some(Event::Caption(caption)))
            }
            "error" => Ok(Some(match custom_text(object, "code")?.as_str() {
                "unauthorized" | "forbidden" => Event::Access,
                "rate_limited" => Event::Limit,
                "unsupported_language" => Event::Failed("422".to_owned()),
                _ => Event::Failed(String::new()),
            })),
            _ => Err(protocol("Unknown realtime translation event")),
        }
    }
}

impl Default for ProtocolState {
    fn default() -> Self {
        Self::new()
    }
}

/// 发送一条出站消息。
fn send(socket: &mut WsSession, outgoing: &Outgoing) -> Result<(), RealtimeError> {
    match outgoing {
        Outgoing::Text(text) => socket.send_text(text)?,
        Outgoing::Binary(bytes) => socket.send_binary(bytes)?,
    }
    Ok(())
}

/// 一条长连接会话。
#[derive(Debug)]
pub struct Session {
    socket: WsSession,
    config: Config,
    state: ProtocolState,
}

impl Session {
    /// 连接并按提供方发送开始报文；随后等 [`Event::Ready`] 才可送音频。
    ///
    /// # Errors
    /// 握手失败或开始报文发送失败。
    pub fn open(config: &Config) -> Result<Self, RealtimeError> {
        Self::open_with_handle(config, "")
    }

    /// 关掉当前连接并用恢复句柄重连（Gemini `sessionResumption`；空句柄等同新开会话）。
    ///
    /// 只换连接并发送带句柄的开始报文，不等待 [`Event::Ready`]；调用方要重新等一次就绪再送音频。
    ///
    /// # Errors
    /// 新连接握手或开始报文发送失败；失败时保留旧会话。
    pub fn reconnect(&mut self, handle: &str) -> Result<(), RealtimeError> {
        let fresh = Self::open_with_handle(&self.config, handle)?;
        let old = std::mem::replace(self, fresh);
        old.close();
        Ok(())
    }

    fn open_with_handle(config: &Config, handle: &str) -> Result<Self, RealtimeError> {
        let headers = request_headers(config);
        let mut socket = WsSession::connect(&config.endpoint, &headers)?;
        let mut state = ProtocolState::new();
        let start = state.start(config, handle);
        send(&mut socket, &start)?;
        Ok(Self {
            socket,
            config: config.clone(),
            state,
        })
    }

    /// 会话使用的配置。
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// 送一帧 PCM（调用方负责按 [`Config::sample_rate`] 采样并切帧）。
    ///
    /// # Errors
    /// 连接已断开。
    pub fn send_audio(&mut self, pcm: &[i16]) -> Result<(), RealtimeError> {
        let outgoing = self.state.audio(&self.config, pcm);
        send(&mut self.socket, &outgoing)
    }

    /// 告知服务端音频结束。
    ///
    /// # Errors
    /// 连接已断开。
    pub fn finish(&mut self) -> Result<(), RealtimeError> {
        let outgoing = self.state.finish(&self.config);
        send(&mut self.socket, &outgoing)
    }

    /// 等一条事件；协议外类型（心跳）返回 `None`，超时按 `Transport(Timeout)` 报错。
    ///
    /// # Errors
    /// 读超时、连接关闭或报文不合协议。
    pub fn next_event(&mut self, timeout: Duration) -> Result<Option<Event>, RealtimeError> {
        let message = self.socket.next_message(timeout)?;
        self.state.read(&self.config, message)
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
            ..Config::openai("sk-test", "zh")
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

    /// 两次握手的回环服务端：记录每次连接收到的首条报文，按剧本回复后关闭连接。
    fn two_connection_server(
        first: Vec<&'static str>,
        second: Vec<&'static str>,
    ) -> (String, Receiver<String>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = thread::spawn(move || {
            for replies in [first, second] {
                let (stream, _) = listener.accept().unwrap();
                let mut socket = pholix_net::ws::tungstenite::accept(stream).unwrap();
                if let Ok(pholix_net::ws::tungstenite::Message::Text(text)) = socket.read() {
                    tx.send(text).unwrap();
                }
                for reply in replies {
                    socket
                        .send(pholix_net::ws::tungstenite::Message::Text(reply.to_owned()))
                        .unwrap();
                }
                let _ = socket.close(None);
            }
        });
        (format!("ws://{address}/realtime"), rx, handle)
    }

    #[test]
    fn gemini_session_reconnects_with_resumption_handle() {
        let (url, received, server) = two_connection_server(
            vec![
                r#"{"setupComplete":{}}"#,
                r#"{"sessionResumptionUpdate":{"resumable":true,"newHandle":"h-1"}}"#,
                r#"{"goAway":{"timeLeft":"0.5s"}}"#,
            ],
            vec![r#"{"setupComplete":{}}"#],
        );
        let config = Config {
            endpoint: url,
            ..Config::gemini("g-key", "zh-CN")
        };
        assert!(config.provider.supports_resumption());
        assert!(!Config::openai("k", "zh").provider.supports_resumption());
        let mut session = Session::open(&config).unwrap();
        let first: Value = serde_json::from_str(&received.recv().unwrap()).unwrap();
        assert_eq!(first["setup"]["sessionResumption"], json!({}));
        assert_eq!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::Ready)
        );
        assert_eq!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::Resumption {
                handle: "h-1".to_owned()
            })
        );
        assert_eq!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::GoAway { time_left_ms: 500 })
        );
        session.reconnect("h-1").unwrap();
        let resumed: Value = serde_json::from_str(&received.recv().unwrap()).unwrap();
        assert_eq!(
            resumed["setup"]["sessionResumption"]["handle"], "h-1",
            "重连开始报文要带恢复句柄"
        );
        assert_eq!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::Ready),
            "恢复会话要重新等 setupComplete"
        );
        session.close();
        server.join().unwrap();
    }

    #[test]
    fn providers_expose_their_own_rates_frames_and_headers() {
        let openai = Config::openai("sk", "zh");
        assert_eq!(openai.sample_rate(), 24_000);
        assert_eq!(openai.frame_duration_ms(), 100);
        assert!(openai.acknowledges_finish());
        assert_eq!(
            request_headers(&openai)
                .get("Authorization")
                .map(String::as_str),
            Some("Bearer sk")
        );

        let gemini = Config::gemini("g-key", "zh-CN");
        assert_eq!(gemini.sample_rate(), 16_000);
        assert_eq!(gemini.frame_duration_ms(), 100);
        assert!(!gemini.acknowledges_finish());
        assert_eq!(
            request_headers(&gemini)
                .get("x-goog-api-key")
                .map(String::as_str),
            Some("g-key")
        );

        let doubao = Config::doubao("d-key", "auto", "zh");
        assert_eq!(doubao.sample_rate(), 16_000);
        assert_eq!(doubao.frame_duration_ms(), 80);
        assert!(doubao.provider.returns_source_end_time());
        let headers = request_headers(&doubao);
        assert_eq!(headers.get("X-Api-Key").map(String::as_str), Some("d-key"));
        assert_eq!(
            headers.get("X-Api-Resource-Id").map(String::as_str),
            Some(DOUBAO_RESOURCE)
        );

        let custom = Config::custom("https://custom.example/base/", "c-key", "en", "zh-TW");
        assert_eq!(
            custom.endpoint,
            "wss://custom.example/base/v1/audio/translate/realtime"
        );
        assert_eq!(custom.sample_rate(), 16_000);
        assert_eq!(custom.frame_duration_ms(), 20);
        assert!(custom.acknowledges_finish());
        assert_eq!(
            request_headers(&custom)
                .get("Authorization")
                .map(String::as_str),
            Some("Bearer c-key")
        );
        assert!(request_headers(&Config::custom("http://host", "", "", "en")).is_empty());
        assert_eq!(
            custom_realtime_url("ws://host:8080"),
            "ws://host:8080/v1/audio/translate/realtime"
        );
    }

    #[test]
    fn gemini_setup_audio_and_events_match_tv() {
        let config = Config::gemini("g", "zh-TW");
        let setup: Value = serde_json::from_str(&gemini_setup(&config, "")).unwrap();
        assert_eq!(setup["setup"]["model"], "models/gemini-4-live-translate");
        assert_eq!(
            setup["setup"]["generationConfig"]["translationConfig"]["targetLanguageCode"],
            "zh-Hant"
        );
        assert_eq!(setup["setup"]["sessionResumption"], json!({}));
        let resumed: Value = serde_json::from_str(&gemini_setup(&config, "h-1")).unwrap();
        assert_eq!(resumed["setup"]["sessionResumption"]["handle"], "h-1");
        assert_eq!(
            Config::gemini("g", "zh-CN").target_language,
            "zh-CN",
            "Config 保留原标签，映射在报文里做"
        );
        let setup_cn: Value =
            serde_json::from_str(&gemini_setup(&Config::gemini("g", "zh-CN"), "")).unwrap();
        assert_eq!(
            setup_cn["setup"]["generationConfig"]["translationConfig"]["targetLanguageCode"],
            "zh-Hans"
        );

        let audio: Value = serde_json::from_str(&gemini_audio(&[1, 2])).unwrap();
        assert_eq!(
            audio["realtimeInput"]["audio"]["mimeType"],
            "audio/pcm;rate=16000"
        );
        let bytes = BASE64
            .decode(audio["realtimeInput"]["audio"]["data"].as_str().unwrap())
            .unwrap();
        assert_eq!(bytes, vec![1, 0, 2, 0]);

        assert_eq!(
            gemini_parse(r#"{"setupComplete":{}}"#).unwrap(),
            Some(Event::Ready)
        );
        assert_eq!(
            gemini_parse(r#"{"goAway":{"timeLeft":"1.500s"}}"#).unwrap(),
            Some(Event::GoAway { time_left_ms: 1500 })
        );
        assert_eq!(
            gemini_parse(r#"{"sessionResumptionUpdate":{"resumable":true,"newHandle":"abc"}}"#)
                .unwrap(),
            Some(Event::Resumption {
                handle: "abc".to_owned()
            })
        );
        assert_eq!(
            gemini_parse(r#"{"sessionResumptionUpdate":{"resumable":false}}"#).unwrap(),
            Some(Event::Resumption {
                handle: String::new()
            })
        );
        assert_eq!(
            gemini_parse(r#"{"error":{"code":429}}"#).unwrap(),
            Some(Event::Limit)
        );
        assert_eq!(
            gemini_parse(r#"{"error":{"code":401}}"#).unwrap(),
            Some(Event::Access)
        );
        assert_eq!(
            gemini_parse(r#"{"error":{"code":500}}"#).unwrap(),
            Some(Event::Failed("500".to_owned()))
        );
        assert_eq!(
            gemini_parse(r#"{"serverContent":{"outputTranscription":{"text":"你好"}}}"#).unwrap(),
            Some(Event::Delta {
                text: "你好".to_owned(),
                elapsed_ms: None
            })
        );
        assert_eq!(
            gemini_parse(r#"{"serverContent":{"turnComplete":true}}"#).unwrap(),
            Some(Event::NewSegment)
        );
        assert_eq!(
            gemini_parse(r#"{"serverContent":{"interrupted":true}}"#).unwrap(),
            Some(Event::NewSegment)
        );
        assert_eq!(
            gemini_parse(r#"{"serverContent":{"turnComplete":false}}"#).unwrap(),
            None
        );
        assert!(matches!(
            gemini_parse("not json"),
            Err(RealtimeError::Protocol(_))
        ));
    }

    #[test]
    fn doubao_packets_encode_metadata_audio_and_parse_events() {
        let config = Config::doubao("d", "auto", "zh");
        let metadata = doubao_metadata("11111111-2222-4333-8444-555555555555");

        let start = doubao_start_packet(&config, &metadata);
        assert_eq!(start[0], 0x0a, "字段 1（metadata）length-delimited");
        for text in ["s2t", "wav", "raw", "auto", "zh"] {
            assert!(
                start
                    .windows(text.len())
                    .any(|window| window == text.as_bytes()),
                "开始包应包含 {text}"
            );
        }

        let audio = doubao_audio_packet(&metadata, &[1, -1]);
        let inner_start = audio
            .windows(2)
            .position(|window| window == [0x72, 0x04])
            .expect("字段 14（pcm）应编码为 tag 0x72 + 长度 4");
        assert_eq!(
            &audio[inner_start + 2..inner_start + 6],
            &[1, 0, 0xFF, 0xFF]
        );

        let finish = doubao_finish_packet(&metadata);
        assert_eq!(finish[finish.len() - 2..], [0x10, 102]);

        // 事件号 150 的 varint 为 0x96 0x01。
        let session_started = [0x10, 0x96, 0x01];
        assert_eq!(doubao_parse(&session_started).unwrap(), Some(Event::Ready));
        let session_finished = [0x10, 0x98, 0x01];
        assert_eq!(
            doubao_parse(&session_finished).unwrap(),
            Some(Event::Finished)
        );
        let failed = [0x10, 0x99, 0x01];
        assert_eq!(
            doubao_parse(&failed).unwrap(),
            Some(Event::Failed("153".to_owned()))
        );

        // TRANSLATION_DELTA = 654 = 0x28E → varint 0x8E 0x05；文本字段 4 = tag 0x22。
        let mut delta = vec![0x10, 0x8E, 0x05];
        delta.extend_from_slice(&[0x22, 6]);
        delta.extend_from_slice("你好".as_bytes());
        assert_eq!(
            doubao_parse(&delta).unwrap(),
            Some(Event::Delta {
                text: "你好".to_owned(),
                elapsed_ms: None
            })
        );

        // TRANSLATION_END = 655 = 0x28F → 0x8F 0x05；字段 6 = tag 0x30 结束时间 3200。
        let mut end = vec![0x10, 0x8F, 0x05, 0x22, 3];
        end.extend_from_slice(b"ok!");
        end.extend_from_slice(&[0x30, 0x80, 0x19]);
        assert_eq!(
            doubao_parse(&end).unwrap(),
            Some(Event::Final {
                text: "ok!".to_owned(),
                source_end_ms: Some(3200)
            })
        );
        let mut start_event = vec![0x10, 0x8D, 0x05];
        start_event.push(0x18);
        start_event.push(0x01);
        assert_eq!(doubao_parse(&start_event).unwrap(), Some(Event::NewSegment));
        assert!(matches!(
            doubao_parse(&[0x12, 0x05, 0x01]),
            Err(RealtimeError::Protocol(_))
        ));
    }

    #[test]
    fn custom_protocol_validates_ready_captions_and_finish() {
        let config = Config::custom("https://custom.example", "", "", "zh-CN");
        let mut state = ProtocolState::new();
        let start: Value = serde_json::from_str(&custom_start(&config)).unwrap();
        assert_eq!(start["type"], "start");
        assert_eq!(start["target_language"], "zh-CN");
        assert!(start.get("source_language").is_none());
        let with_source = Config::custom("https://custom.example", "", "en", "zh-CN");
        let start: Value = serde_json::from_str(&custom_start(&with_source)).unwrap();
        assert_eq!(start["source_language"], "en");

        let read = |state: &mut ProtocolState, text: &str| {
            state.read(&config, WsMessage::Text(text.to_owned()))
        };
        // 就绪前字幕非法。
        assert!(
            read(
                &mut state,
                r#"{"type":"caption","id":"1","start_ms":0,"end_ms":10,"text":"x","final":true}"#
            )
            .is_err()
        );
        assert_eq!(
            read(&mut state, r#"{"type":"ready"}"#).unwrap(),
            Some(Event::Ready)
        );
        assert!(
            read(&mut state, r#"{"type":"ready"}"#).is_err(),
            "重复 ready 是协议错误"
        );

        // 发 100 ms 音频（16 kHz 16 位 → 3200 字节），end_ms 不能超过 100。
        let outgoing = state.audio(&config, &vec![0_i16; 1600]);
        assert!(matches!(outgoing, Outgoing::Binary(bytes) if bytes.len() == 3200));
        assert!(read(&mut state, r#"{"type":"caption","id":"1","start_ms":0,"end_ms":200,"text":"超时","final":false}"#).is_err());

        assert_eq!(
            read(
                &mut state,
                r#"{"type":"caption","id":"1","start_ms":0,"end_ms":40,"text":"你","final":false}"#
            )
            .unwrap(),
            Some(Event::Caption(TimedCaption {
                id: "1".to_owned(),
                start_ms: 0,
                end_ms: 40,
                text: "你".to_owned(),
                complete: false,
            }))
        );
        // 同句增长：起点不变、终点不倒退。
        assert!(read(&mut state, r#"{"type":"caption","id":"1","start_ms":0,"end_ms":30,"text":"你好","final":false}"#).is_err());
        assert_eq!(
            read(
                &mut state,
                r#"{"type":"caption","id":"1","start_ms":0,"end_ms":80,"text":"你好","final":true}"#
            )
            .unwrap(),
            Some(Event::Caption(TimedCaption {
                id: "1".to_owned(),
                start_ms: 0,
                end_ms: 80,
                text: "你好".to_owned(),
                complete: true,
            }))
        );
        // 未定稿前不能 finished；定稿后可换句，起点不倒退。
        assert!(read(&mut state, r#"{"type":"caption","id":"1","start_ms":0,"end_ms":90,"text":"再来","final":false}"#).is_err());
        assert_eq!(
            read(&mut state, r#"{"type":"caption","id":"2","start_ms":80,"end_ms":100,"text":"世界","final":true}"#).unwrap(),
            Some(Event::Caption(TimedCaption {
                id: "2".to_owned(),
                start_ms: 80,
                end_ms: 100,
                text: "世界".to_owned(),
                complete: true,
            }))
        );
        assert_eq!(
            read(&mut state, r#"{"type":"finished"}"#).unwrap(),
            Some(Event::Finished)
        );
        assert_eq!(
            read(&mut state, r#"{"type":"error","code":"rate_limited"}"#).unwrap(),
            Some(Event::Limit)
        );
        assert_eq!(
            read(&mut state, r#"{"type":"error","code":"unauthorized"}"#).unwrap(),
            Some(Event::Access)
        );
        assert_eq!(
            read(
                &mut state,
                r#"{"type":"error","code":"unsupported_language"}"#
            )
            .unwrap(),
            Some(Event::Failed("422".to_owned()))
        );
        assert_eq!(
            read(&mut state, r#"{"type":"error","code":"other"}"#).unwrap(),
            Some(Event::Failed(String::new()))
        );
        assert!(read(&mut state, r#"{"type":"bogus"}"#).is_err());
        assert!(matches!(
            state.read(&config, WsMessage::Binary(vec![1, 2])),
            Err(RealtimeError::Protocol(_))
        ));
    }

    /// 回环服务端：记录收到的文本或二进制帧，按剧本逐条回复（文本或二进制）。
    fn mock_binary_server(
        replies: Vec<Outgoing>,
    ) -> (String, Receiver<WsMessage>, thread::JoinHandle<()>) {
        use pholix_net::ws::tungstenite::{Message, accept};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = accept(stream).unwrap();
            for reply in replies {
                match socket.read() {
                    Ok(Message::Text(text)) => tx.send(WsMessage::Text(text)).unwrap(),
                    Ok(Message::Binary(bytes)) => tx.send(WsMessage::Binary(bytes)).unwrap(),
                    _ => break,
                }
                let message = match reply {
                    Outgoing::Text(text) => Message::Text(text),
                    Outgoing::Binary(bytes) => Message::Binary(bytes),
                };
                socket.send(message).unwrap();
            }
            let _ = socket.close(None);
        });
        (format!("ws://{address}/realtime"), rx, handle)
    }

    #[test]
    fn doubao_session_exchanges_binary_packets() {
        let started = vec![0x10, 0x96, 0x01];
        let mut delta = vec![0x10, 0x8E, 0x05, 0x22, 3];
        delta.extend_from_slice("好".as_bytes());
        let finished = vec![0x10, 0x98, 0x01];
        let (url, received, server) = mock_binary_server(vec![
            Outgoing::Binary(started),
            Outgoing::Binary(delta),
            Outgoing::Binary(finished),
        ]);
        let config = Config {
            endpoint: url,
            ..Config::doubao("d-key", "auto", "zh")
        };
        let mut session = Session::open(&config).unwrap();
        assert!(matches!(received.recv().unwrap(), WsMessage::Binary(bytes) if bytes[0] == 0x0a));
        assert_eq!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::Ready)
        );
        session.send_audio(&[1, 2]).unwrap();
        assert!(matches!(received.recv().unwrap(), WsMessage::Binary(_)));
        assert_eq!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::Delta {
                text: "好".to_owned(),
                elapsed_ms: None
            })
        );
        session.finish().unwrap();
        assert!(matches!(received.recv().unwrap(), WsMessage::Binary(_)));
        assert_eq!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::Finished)
        );
        session.close();
        server.join().unwrap();
    }

    #[test]
    fn custom_session_sends_start_binary_audio_and_finish() {
        let (url, received, server) = mock_binary_server(vec![
            Outgoing::Text(r#"{"type":"ready"}"#.to_owned()),
            Outgoing::Text(
                r#"{"type":"caption","id":"1","start_ms":0,"end_ms":40,"text":"你好","final":true}"#
                    .to_owned(),
            ),
            Outgoing::Text(r#"{"type":"finished"}"#.to_owned()),
        ]);
        let config = Config {
            endpoint: url,
            ..Config::custom("https://custom.example", "k", "en", "zh-CN")
        };
        let mut session = Session::open(&config).unwrap();
        match received.recv().unwrap() {
            WsMessage::Text(text) => {
                let start: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(start["type"], "start");
                assert_eq!(start["source_language"], "en");
            }
            other => panic!("开始报文应是文本：{other:?}"),
        }
        assert_eq!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::Ready)
        );
        session.send_audio(&vec![0_i16; 640]).unwrap();
        match received.recv().unwrap() {
            WsMessage::Binary(bytes) => assert_eq!(bytes.len(), 1280),
            other => panic!("自定义协议音频应是二进制帧：{other:?}"),
        }
        assert!(matches!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::Caption(TimedCaption { complete: true, .. }))
        ));
        session.finish().unwrap();
        match received.recv().unwrap() {
            WsMessage::Text(text) => assert!(text.contains("finish"), "{text}"),
            other => panic!("结束报文应是文本：{other:?}"),
        }
        assert_eq!(
            session.next_event(Duration::from_secs(5)).unwrap(),
            Some(Event::Finished)
        );
        session.close();
        server.join().unwrap();
    }
}
