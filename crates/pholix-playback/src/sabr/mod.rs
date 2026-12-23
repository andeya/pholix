//! YouTube SABR 会话协议：`newpipe/.../youtube/sabr/{SabrSession,UmpReader,PoTokenState}`。
//!
//! 只负责 UMP 分帧、SABR protobuf 请求构造、PoToken 铸造与验证状态机；
//! 实际 HTTP 请求、播放器解复用由宿主负责。

mod proto;

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// 单次 SABR 响应允许的最大字节数（TV `SabrSession.MAX_RESPONSE_BYTES`）。
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;
const MAX_PENDING_RESPONSES: u32 = 3;
const MAX_MINTS: u32 = 3;
const MAX_TOKEN_BYTES: usize = 4096;
const MAX_CONTROL_BYTES: usize = 256 * 1024;

const MEDIA_HEADER: i32 = 20;
const MEDIA: i32 = 21;
const MEDIA_END: i32 = 22;
const NEXT_REQUEST: i32 = 35;
const REDIRECT: i32 = 43;
const ERROR: i32 = 44;
const RELOAD: i32 = 46;
const PROTECTION: i32 = 58;

/// SABR 会话错误（对应 TV 的 `IOException`/`InterruptedIOException`/`VerificationException`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SabrError {
    /// `Invalid UMP part size`。
    InvalidPartSize,
    /// `Unfinished SABR segments`。
    UnfinishedSegments,
    /// `Unexpected end of SABR stream`。
    UnexpectedEof,
    /// `Mismatched SABR video`。
    MismatchedVideo,
    /// `Invalid SABR media header`。
    InvalidMediaHeader,
    /// `Missing SABR media ID`。
    MissingMediaId,
    /// `Missing SABR media header`。
    MissingMediaHeader,
    /// `Invalid SABR segment end`。
    InvalidSegmentEnd,
    /// `Invalid SABR VOD sequence`。
    InvalidVodSequence,
    /// `Incomplete SABR segment`。
    IncompleteSegment,
    /// `YouTube SABR playback error <part>`。
    PlaybackError(i32),
    /// 播放验证必需或仍在等待。
    Verification { required: bool },
    /// `SABR request cancelled`。
    Cancelled,
    /// SABR protobuf 解析失败。
    InvalidProto,
    /// `ustreamerConfig` 不是合法的 URL-safe base64。
    InvalidConfig,
}

impl fmt::Display for SabrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPartSize => f.write_str("Invalid UMP part size"),
            Self::UnfinishedSegments => f.write_str("Unfinished SABR segments"),
            Self::UnexpectedEof => f.write_str("Unexpected end of SABR stream"),
            Self::MismatchedVideo => f.write_str("Mismatched SABR video"),
            Self::InvalidMediaHeader => f.write_str("Invalid SABR media header"),
            Self::MissingMediaId => f.write_str("Missing SABR media ID"),
            Self::MissingMediaHeader => f.write_str("Missing SABR media header"),
            Self::InvalidSegmentEnd => f.write_str("Invalid SABR segment end"),
            Self::InvalidVodSequence => f.write_str("Invalid SABR VOD sequence"),
            Self::IncompleteSegment => f.write_str("Incomplete SABR segment"),
            Self::PlaybackError(part) => write!(f, "YouTube SABR playback error {part}"),
            Self::Verification { required } => f.write_str(if *required {
                "YouTube requires playback verification"
            } else {
                "YouTube playback verification is still pending"
            }),
            Self::Cancelled => f.write_str("SABR request cancelled"),
            Self::InvalidProto => f.write_str("Invalid SABR protobuf"),
            Self::InvalidConfig => f.write_str("Invalid SABR ustreamer config"),
        }
    }
}

impl std::error::Error for SabrError {}

impl From<proto::ProtoError> for SabrError {
    fn from(_: proto::ProtoError) -> Self {
        Self::InvalidProto
    }
}

/// 协作式取消标志，替代 TV 的线程中断检查。
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    /// 标记会话已取消；之后 `request`/`read` 与 PoToken 铸造返回 `Cancelled`。
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// TV `SabrSession.PoTokenProvider`：按视频 id 铸造 PoToken。
pub type PoTokenProvider = Box<dyn FnMut(&str) -> Result<Vec<u8>, String>>;

/// TV `SabrData` 的会话字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SabrData {
    pub client_id: i32,
    pub client_version: String,
    pub ustreamer_config: String,
}

/// TV `Itag` 的 SABR 格式字段。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Itag {
    pub id: i32,
    pub last_modified: Option<i64>,
    pub xtags: Option<String>,
}

/// 一个完整的 SABR 媒体段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub itag: i32,
    pub sequence: i32,
    pub compression: i32,
    pub data: Vec<u8>,
}

/// 一次 UMP 响应的解析结果（TV `SabrSession.Response`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub segments: Vec<Segment>,
    pub redirect: Option<String>,
    pub delay_ms: i32,
    pub verification_pending: bool,
    pub continuation: Option<Vec<u8>>,
}

/// TV `SabrSession`：构造 SABR 请求并维护续传、验证与 PoToken 状态。
pub struct SabrSession {
    video_id: String,
    audio: proto::Format,
    video: proto::Format,
    client: Vec<u8>,
    config: Vec<u8>,
    width: i32,
    height: i32,
    po_token: PoTokenState,
    continuation: Option<Vec<u8>>,
    verification_required: bool,
    verification_pending: bool,
    pending_responses: u32,
    cancel: CancelToken,
}

impl SabrSession {
    /// 创建会话；`provider` 为空时不铸造 PoToken。
    pub fn new(
        video_id: &str,
        data: &SabrData,
        audio: &Itag,
        video: &Itag,
        width: i32,
        height: i32,
        provider: Option<PoTokenProvider>,
    ) -> Result<Self, SabrError> {
        let config = URL_SAFE_NO_PAD
            .decode(data.ustreamer_config.trim_end_matches('='))
            .map_err(|_| SabrError::InvalidConfig)?;
        let cancel = CancelToken::default();
        Ok(Self {
            video_id: video_id.to_owned(),
            audio: proto::Format::from_itag(audio),
            video: proto::Format::from_itag(video),
            client: proto::encode_client(data.client_id, &data.client_version),
            config,
            width,
            height,
            po_token: PoTokenState::new(video_id, provider, cancel.clone()),
            continuation: None,
            verification_required: false,
            verification_pending: false,
            pending_responses: 0,
            cancel,
        })
    }

    /// 返回取消令牌；取消后 `request`/`read` 返回 [`SabrError::Cancelled`]。
    #[must_use]
    pub fn cancel_token(&self) -> CancelToken {
        self.cancel.clone()
    }

    /// 构造 SABR 请求字节；`initialized` 为真时带上首屏尺寸与已选格式。
    pub fn request(&mut self, position_ms: i64, initialized: bool) -> Result<Vec<u8>, SabrError> {
        self.check_verification()?;
        let token = self.po_token.token()?;
        self.check_cancelled()?;
        let playback = proto::Playback {
            width: initialized.then_some(self.width),
            height: initialized.then_some(self.height),
            preferred_height: self.height,
            position_ms,
            state: 1,
            speed: 1.0,
            audio_budget: 1,
            video_budget: 1,
        };
        let context =
            proto::encode_context(&self.client, token.as_deref(), self.continuation.as_deref());
        let audio = proto::encode_format(&self.audio);
        let video = proto::encode_format(&self.video);
        let selected: Vec<&[u8]> = if initialized {
            vec![audio.as_slice(), video.as_slice()]
        } else {
            Vec::new()
        };
        Ok(proto::encode_request(&proto::RequestSpec {
            playback: &playback,
            selected: &selected,
            position_ms: initialized.then_some(position_ms),
            config: &self.config,
            audio: &audio,
            video: &video,
            context: &context,
        }))
    }

    /// 解析一次 UMP 响应并更新验证状态。
    pub fn read(&mut self, body: &[u8]) -> Result<Response, SabrError> {
        self.check_verification()?;
        let mut reader = UmpReader::new(&self.video_id, self.audio.itag, self.video.itag);
        reader.read(body)?;
        self.verification_pending = self.update_verification(&reader);
        if reader.segments.is_empty() {
            self.check_verification()?;
        }
        Ok(Response {
            segments: reader.segments,
            redirect: reader.redirect,
            delay_ms: reader.next.delay_ms,
            verification_pending: self.verification_pending,
            continuation: reader.next.continuation,
        })
    }

    /// 提交一次响应：清空挂起计数并保存续传令牌。
    pub fn advance(&mut self, response: &Response) {
        if !response.verification_pending || !response.segments.is_empty() {
            self.pending_responses = 0;
        }
        if let Some(continuation) = &response.continuation {
            self.continuation = Some(continuation.clone());
        }
    }

    fn update_verification(&mut self, reader: &UmpReader) -> bool {
        let protection = reader.protection_status();
        if self.po_token.schedule_mint(protection) {
            return true;
        }
        self.verification_required = reader.requires_verification();
        let pending = reader.is_verification_pending();
        if !reader.segments.is_empty() {
            return pending;
        }
        if protection >= 2 && self.po_token.exhausted() {
            self.pending_responses = MAX_PENDING_RESPONSES;
        } else if pending {
            self.pending_responses += 1;
        }
        pending
    }

    fn check_verification(&self) -> Result<(), SabrError> {
        if self.verification_required || self.pending_responses >= MAX_PENDING_RESPONSES {
            return Err(SabrError::Verification {
                required: self.verification_required,
            });
        }
        Ok(())
    }

    fn check_cancelled(&self) -> Result<(), SabrError> {
        if self.cancel.is_cancelled() {
            return Err(SabrError::Cancelled);
        }
        Ok(())
    }

    #[must_use]
    pub fn is_verification_pending(&self) -> bool {
        self.verification_pending
    }
}

struct PoTokenState {
    video_id: String,
    provider: Option<PoTokenProvider>,
    token: Option<Vec<u8>>,
    mint_pending: bool,
    mints: u32,
    cancel: CancelToken,
}

impl PoTokenState {
    fn new(video_id: &str, provider: Option<PoTokenProvider>, cancel: CancelToken) -> Self {
        let mint_pending = provider.is_some();
        Self {
            video_id: video_id.to_owned(),
            provider,
            token: None,
            mint_pending,
            mints: 0,
            cancel,
        }
    }

    fn token(&mut self) -> Result<Option<Vec<u8>>, SabrError> {
        self.check_cancelled()?;
        if self.mint_pending {
            self.mint()?;
        }
        Ok(self.token.clone())
    }

    fn mint(&mut self) -> Result<(), SabrError> {
        let minted = match self.provider.as_mut() {
            Some(provider) => provider(&self.video_id).ok(),
            None => None,
        };
        self.check_cancelled()?;
        self.mint_pending = false;
        self.mints += 1;
        self.token = minted.filter(|token| !token.is_empty() && token.len() <= MAX_TOKEN_BYTES);
        Ok(())
    }

    fn schedule_mint(&mut self, status: i32) -> bool {
        if status < 2 || self.provider.is_none() || self.exhausted() {
            return false;
        }
        self.token = None;
        self.mint_pending = true;
        true
    }

    fn exhausted(&self) -> bool {
        self.mints >= MAX_MINTS
    }

    fn check_cancelled(&self) -> Result<(), SabrError> {
        if self.cancel.is_cancelled() {
            return Err(SabrError::Cancelled);
        }
        Ok(())
    }
}

struct Part {
    header: proto::MediaHeader,
    bytes: Vec<u8>,
}

struct UmpReader {
    video_id: String,
    audio: i32,
    video: i32,
    pending: HashMap<i32, Part>,
    protection: i32,
    segments: Vec<Segment>,
    next: proto::NextRequest,
    redirect: Option<String>,
}

impl UmpReader {
    fn new(video_id: &str, audio: i32, video: i32) -> Self {
        Self {
            video_id: video_id.to_owned(),
            audio,
            video,
            pending: HashMap::new(),
            protection: 0,
            segments: Vec::new(),
            next: proto::NextRequest::default(),
            redirect: None,
        }
    }

    fn protection_status(&self) -> i32 {
        self.protection
    }

    fn requires_verification(&self) -> bool {
        self.protection == 3
    }

    fn is_verification_pending(&self) -> bool {
        self.protection == 2
    }

    fn read(&mut self, body: &[u8]) -> Result<(), SabrError> {
        let mut cursor = Cursor::new(body);
        let mut remaining = MAX_RESPONSE_BYTES as i64;
        while let Some(first) = cursor.read_u8() {
            let part_type = read_number(first, &mut cursor)?;
            let length = cursor.read_u8().ok_or(SabrError::UnexpectedEof)?;
            let size = read_number(length, &mut cursor)?;
            remaining -= (number_size(first) + number_size(length)) as i64;
            if size < 0
                || i64::from(size) > remaining
                || (part_type != MEDIA && size as usize > MAX_CONTROL_BYTES)
            {
                return Err(SabrError::InvalidPartSize);
            }
            remaining -= i64::from(size);
            if part_type == MEDIA {
                self.read_media(&mut cursor, size)?;
            } else {
                let payload = cursor.read_exact(size as usize)?;
                self.read_control(part_type, payload)?;
            }
            if self.requires_verification() {
                return Ok(());
            }
        }
        if !self.pending.is_empty() {
            return Err(SabrError::UnfinishedSegments);
        }
        Ok(())
    }

    fn read_control(&mut self, part_type: i32, payload: &[u8]) -> Result<(), SabrError> {
        match part_type {
            MEDIA_HEADER => self.start(proto::decode_media_header(payload)?)?,
            MEDIA_END => self.finish(payload)?,
            NEXT_REQUEST => self.next = proto::decode_next_request(payload)?,
            REDIRECT => self.redirect = Some(proto::decode_redirect(payload)?.url),
            ERROR | RELOAD => return Err(SabrError::PlaybackError(part_type)),
            PROTECTION => self.protection = proto::decode_protection(payload)?.status,
            _ => {}
        }
        Ok(())
    }

    fn start(&mut self, header: proto::MediaHeader) -> Result<(), SabrError> {
        if let Some(video_id) = header.video_id.as_deref()
            && video_id != self.video_id
        {
            return Err(SabrError::MismatchedVideo);
        }
        if !(0..=255).contains(&header.id) {
            return Err(SabrError::InvalidMediaHeader);
        }
        match self.pending.entry(header.id) {
            Entry::Occupied(_) => Err(SabrError::InvalidMediaHeader),
            Entry::Vacant(slot) => {
                slot.insert(Part {
                    header,
                    bytes: Vec::new(),
                });
                Ok(())
            }
        }
    }

    fn read_media(&mut self, cursor: &mut Cursor<'_>, size: i32) -> Result<(), SabrError> {
        if size == 0 {
            return Err(SabrError::MissingMediaId);
        }
        let id = i32::from(cursor.read_u8().ok_or(SabrError::UnexpectedEof)?);
        let part = self
            .pending
            .get_mut(&id)
            .ok_or(SabrError::MissingMediaHeader)?;
        let bytes = cursor.read_exact(size as usize - 1)?;
        part.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn finish(&mut self, payload: &[u8]) -> Result<(), SabrError> {
        let [id] = payload else {
            return Err(SabrError::InvalidSegmentEnd);
        };
        let part = self
            .pending
            .remove(&i32::from(*id))
            .ok_or(SabrError::InvalidSegmentEnd)?;
        if part.bytes.is_empty() {
            return Err(SabrError::InvalidSegmentEnd);
        }
        let header = part.header;
        let itag = header
            .itag
            .unwrap_or_else(|| header.format.as_ref().map_or(0, |format| format.itag));
        if itag != self.audio && itag != self.video {
            return Ok(());
        }
        let sequence = if header.initialization {
            0
        } else {
            header.sequence
        };
        if !header.initialization && sequence < 1 {
            return Err(SabrError::InvalidVodSequence);
        }
        if header.compression == 0
            && let Some(length) = header.length
            && length != part.bytes.len() as i64
        {
            return Err(SabrError::IncompleteSegment);
        }
        self.segments.push(Segment {
            itag,
            sequence,
            compression: header.compression,
            data: part.bytes,
        });
        Ok(())
    }
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_u8(&mut self) -> Option<u8> {
        let byte = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(byte)
    }

    fn read_exact(&mut self, len: usize) -> Result<&'a [u8], SabrError> {
        let end = self.pos.checked_add(len).ok_or(SabrError::UnexpectedEof)?;
        let bytes = self
            .data
            .get(self.pos..end)
            .ok_or(SabrError::UnexpectedEof)?;
        self.pos = end;
        Ok(bytes)
    }
}

fn number_size(first: u8) -> usize {
    if first < 128 {
        1
    } else if first < 192 {
        2
    } else if first < 224 {
        3
    } else if first < 240 {
        4
    } else {
        5
    }
}

fn read_number(first: u8, cursor: &mut Cursor<'_>) -> Result<i32, SabrError> {
    let count = number_size(first) - 1;
    let bits = if count == 4 { 0 } else { 7 - count };
    let mask = (1u8 << bits) - 1;
    let mut value = u32::from(first & mask);
    for index in 0..count {
        let byte = cursor.read_u8().ok_or(SabrError::UnexpectedEof)?;
        value |= u32::from(byte) << (bits + index * 8);
    }
    Ok(value as i32)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    fn data() -> SabrData {
        SabrData {
            client_id: 2,
            client_version: "2.20240101".to_owned(),
            ustreamer_config: "AQID".to_owned(),
        }
    }

    fn session_with(provider: Option<PoTokenProvider>) -> SabrSession {
        SabrSession::new(
            "vid",
            &data(),
            &Itag {
                id: 140,
                last_modified: Some(99),
                xtags: Some("ac".to_owned()),
            },
            &Itag {
                id: 137,
                last_modified: None,
                xtags: None,
            },
            1280,
            720,
            provider,
        )
        .unwrap()
    }

    fn put_varint(out: &mut Vec<u8>, mut value: u64) {
        while value >= 0x80 {
            out.push((value as u8) | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }

    fn field_varint(out: &mut Vec<u8>, field: u32, value: u64) {
        put_varint(out, u64::from(field << 3));
        put_varint(out, value);
    }

    fn field_bytes(out: &mut Vec<u8>, field: u32, bytes: &[u8]) {
        put_varint(out, u64::from((field << 3) | 2));
        put_varint(out, bytes.len() as u64);
        out.extend_from_slice(bytes);
    }

    #[derive(Default)]
    struct Fields {
        varints: Vec<(u32, u64)>,
        bytes: Vec<(u32, Vec<u8>)>,
        fixed32: Vec<(u32, u32)>,
    }

    impl Fields {
        fn varint(&self, field: u32) -> Option<u64> {
            self.varints
                .iter()
                .find(|(number, _)| *number == field)
                .map(|(_, value)| *value)
        }

        fn bytes(&self, field: u32) -> Option<&[u8]> {
            self.bytes
                .iter()
                .find(|(number, _)| *number == field)
                .map(|(_, value)| value.as_slice())
        }

        fn all_bytes(&self, field: u32) -> Vec<&[u8]> {
            self.bytes
                .iter()
                .filter(|(number, _)| *number == field)
                .map(|(_, value)| value.as_slice())
                .collect()
        }

        fn fixed32(&self, field: u32) -> Option<u32> {
            self.fixed32
                .iter()
                .find(|(number, _)| *number == field)
                .map(|(_, value)| *value)
        }
    }

    fn read_varint_at(data: &[u8], start: usize) -> (u64, usize) {
        let mut result = 0u64;
        let mut shift = 0;
        let mut pos = start;
        loop {
            let byte = data[pos];
            pos += 1;
            result |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return (result, pos);
            }
            shift += 7;
        }
    }

    fn parse_fields(data: &[u8]) -> Fields {
        let mut fields = Fields::default();
        let mut pos = 0;
        while pos < data.len() {
            let (tag, next) = read_varint_at(data, pos);
            pos = next;
            let field = u32::try_from(tag >> 3).unwrap();
            let wire = (tag & 0x07) as u8;
            match wire {
                0 => {
                    let (value, next) = read_varint_at(data, pos);
                    pos = next;
                    fields.varints.push((field, value));
                }
                2 => {
                    let (len, next) = read_varint_at(data, pos);
                    pos = next;
                    let len = len as usize;
                    fields.bytes.push((field, data[pos..pos + len].to_vec()));
                    pos += len;
                }
                5 => {
                    let value = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap());
                    pos += 4;
                    fields.fixed32.push((field, value));
                }
                _ => panic!("unexpected wire type {wire}"),
            }
        }
        fields
    }

    fn encode_number(value: u32) -> Vec<u8> {
        let count = if value < (1 << 7) {
            0
        } else if value < (1 << 14) {
            1
        } else if value < (1 << 21) {
            2
        } else if value < (1 << 28) {
            3
        } else {
            4
        };
        let bits = if count == 4 { 0 } else { 7 - count };
        let prefix = match count {
            0 => 0x00,
            1 => 0x80,
            2 => 0xC0,
            3 => 0xE0,
            _ => 0xF0,
        };
        let mut out = vec![prefix | ((value & ((1u32 << bits) - 1)) as u8)];
        let mut rest = value >> bits;
        for _ in 0..count {
            out.push((rest & 0xff) as u8);
            rest >>= 8;
        }
        out
    }

    fn part(part_type: i32, payload: &[u8]) -> Vec<u8> {
        let mut out = encode_number(part_type as u32);
        out.extend(encode_number(payload.len() as u32));
        out.extend_from_slice(payload);
        out
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "测试辅助构造完整 MediaHeader 字段"
    )]
    fn header_payload(
        id: i32,
        video_id: Option<&str>,
        itag: Option<i32>,
        compression: i32,
        initialization: bool,
        sequence: i32,
        format_itag: Option<i32>,
        length: Option<i64>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        field_varint(&mut out, 1, id as u64);
        if let Some(video_id) = video_id {
            field_bytes(&mut out, 2, video_id.as_bytes());
        }
        if let Some(itag) = itag {
            field_varint(&mut out, 3, itag as u64);
        }
        if compression != 0 {
            field_varint(&mut out, 7, compression as u64);
        }
        if initialization {
            field_varint(&mut out, 8, 1);
        }
        if sequence != 0 {
            field_varint(&mut out, 9, sequence as u64);
        }
        if let Some(itag) = format_itag {
            let mut format = Vec::new();
            field_varint(&mut format, 1, itag as u64);
            field_bytes(&mut out, 13, &format);
        }
        if let Some(length) = length {
            field_varint(&mut out, 14, length as u64);
        }
        out
    }

    fn media_payload(id: u8, bytes: &[u8]) -> Vec<u8> {
        let mut payload = vec![id];
        payload.extend_from_slice(bytes);
        payload
    }

    fn protection_payload(status: i32) -> Vec<u8> {
        let mut out = Vec::new();
        field_varint(&mut out, 1, status as u64);
        out
    }

    fn next_request_payload(delay_ms: i32, continuation: Option<&[u8]>) -> Vec<u8> {
        let mut out = Vec::new();
        field_varint(&mut out, 4, delay_ms as u64);
        if let Some(continuation) = continuation {
            field_bytes(&mut out, 7, continuation);
        }
        out
    }

    fn redirect_payload(url: &str) -> Vec<u8> {
        let mut out = Vec::new();
        field_bytes(&mut out, 1, url.as_bytes());
        out
    }

    fn valid_segment_stream() -> Vec<u8> {
        let mut stream = part(
            MEDIA_HEADER,
            &header_payload(1, Some("vid"), Some(140), 0, false, 1, None, Some(3)),
        );
        stream.extend(part(MEDIA, &media_payload(1, &[1, 2, 3])));
        stream.extend(part(MEDIA_END, &[1]));
        stream
    }

    #[test]
    fn request_encodes_playback_context_and_initialized_fields() {
        let mut session = session_with(None);
        let bytes = session.request(1234, false).unwrap();
        let request = parse_fields(&bytes);
        assert!(request.all_bytes(2).is_empty());
        assert_eq!(request.varint(4), None);
        assert_eq!(request.bytes(5), Some([1, 2, 3].as_slice()));

        let playback = parse_fields(request.bytes(1).unwrap());
        assert_eq!(playback.varint(18), None);
        assert_eq!(playback.varint(19), None);
        assert_eq!(playback.varint(21), Some(720));
        assert_eq!(playback.varint(28), Some(1234));
        assert_eq!(playback.varint(34), Some(1));
        assert_eq!(playback.fixed32(35), Some(1.0f32.to_bits()));
        assert_eq!(playback.varint(74), Some(1));
        assert_eq!(playback.varint(75), Some(1));

        let audio = parse_fields(request.bytes(16).unwrap());
        assert_eq!(audio.varint(1), Some(140));
        assert_eq!(audio.varint(2), Some(99));
        assert_eq!(audio.bytes(3), Some(b"ac".as_slice()));
        let video = parse_fields(request.bytes(17).unwrap());
        assert_eq!(video.varint(1), Some(137));
        assert_eq!(video.varint(2), None);
        assert_eq!(video.bytes(3), None);

        let context = parse_fields(request.bytes(19).unwrap());
        let client = parse_fields(context.bytes(1).unwrap());
        assert_eq!(client.varint(16), Some(2));
        assert_eq!(client.bytes(17), Some(b"2.20240101".as_slice()));
        assert_eq!(context.bytes(2), None);
        assert_eq!(context.bytes(3), None);

        let bytes = session.request(50, true).unwrap();
        let request = parse_fields(&bytes);
        assert_eq!(request.varint(4), Some(50));
        let selected = request.all_bytes(2);
        assert_eq!(selected.len(), 2);
        assert_eq!(parse_fields(selected[0]).varint(1), Some(140));
        assert_eq!(parse_fields(selected[1]).varint(1), Some(137));
        let playback = parse_fields(request.bytes(1).unwrap());
        assert_eq!(playback.varint(18), Some(1280));
        assert_eq!(playback.varint(19), Some(720));

        let padded = SabrData {
            ustreamer_config: "AQIDBA==".to_owned(),
            ..data()
        };
        let mut session = SabrSession::new(
            "vid",
            &padded,
            &Itag::default(),
            &Itag::default(),
            0,
            0,
            None,
        )
        .unwrap();
        let request = parse_fields(&session.request(0, false).unwrap());
        assert_eq!(request.bytes(5), Some([1, 2, 3, 4].as_slice()));
        let bad = SabrData {
            ustreamer_config: "!!".to_owned(),
            ..data()
        };
        assert!(matches!(
            SabrSession::new("vid", &bad, &Itag::default(), &Itag::default(), 0, 0, None),
            Err(SabrError::InvalidConfig)
        ));
    }

    #[test]
    fn ump_reads_segments_next_request_and_redirect() {
        let mut stream = valid_segment_stream();
        stream.extend(part(
            NEXT_REQUEST,
            &next_request_payload(250, Some(&[9, 8])),
        ));
        stream.extend(part(REDIRECT, &redirect_payload("https://r")));
        let mut reader = UmpReader::new("vid", 140, 137);
        reader.read(&stream).unwrap();
        assert_eq!(
            reader.segments,
            [Segment {
                itag: 140,
                sequence: 1,
                compression: 0,
                data: vec![1, 2, 3],
            }]
        );
        assert_eq!(reader.next.delay_ms, 250);
        assert_eq!(reader.next.continuation, Some(vec![9, 8]));
        assert_eq!(reader.redirect.as_deref(), Some("https://r"));

        let mut session = session_with(None);
        let response = session.read(&stream).unwrap();
        assert_eq!(response.segments.len(), 1);
        assert_eq!(response.redirect.as_deref(), Some("https://r"));
        assert_eq!(response.delay_ms, 250);
        assert!(!response.verification_pending);
        assert_eq!(response.continuation, Some(vec![9, 8]));
        session.advance(&response);
        let request = parse_fields(&session.request(0, false).unwrap());
        let context = parse_fields(request.bytes(19).unwrap());
        assert_eq!(context.bytes(3), Some([9, 8].as_slice()));
    }

    #[test]
    fn ump_handles_initialization_compression_and_drops_other_tracks() {
        let mut stream = part(
            MEDIA_HEADER,
            &header_payload(1, None, None, 1, true, 0, Some(137), Some(999)),
        );
        stream.extend(part(MEDIA, &media_payload(1, &[7, 7])));
        stream.extend(part(MEDIA_END, &[1]));
        stream.extend(part(
            MEDIA_HEADER,
            &header_payload(2, Some("vid"), Some(999), 0, false, 2, None, Some(1)),
        ));
        stream.extend(part(MEDIA, &media_payload(2, &[5])));
        stream.extend(part(MEDIA_END, &[2]));
        let mut reader = UmpReader::new("vid", 140, 137);
        reader.read(&stream).unwrap();
        assert_eq!(
            reader.segments,
            [Segment {
                itag: 137,
                sequence: 0,
                compression: 1,
                data: vec![7, 7],
            }]
        );
    }

    #[test]
    fn ump_rejects_malformed_streams() {
        let mut reader = UmpReader::new("vid", 140, 137);
        let mismatched = part(
            MEDIA_HEADER,
            &header_payload(1, Some("other"), Some(140), 0, false, 1, None, None),
        );
        assert_eq!(reader.read(&mismatched), Err(SabrError::MismatchedVideo));

        let mut reader = UmpReader::new("vid", 140, 137);
        let duplicate = [
            part(
                MEDIA_HEADER,
                &header_payload(1, None, Some(140), 0, false, 1, None, None),
            ),
            part(
                MEDIA_HEADER,
                &header_payload(1, None, Some(140), 0, false, 1, None, None),
            ),
        ]
        .concat();
        assert_eq!(reader.read(&duplicate), Err(SabrError::InvalidMediaHeader));

        let mut reader = UmpReader::new("vid", 140, 137);
        let out_of_range = part(
            MEDIA_HEADER,
            &header_payload(256, None, Some(140), 0, false, 1, None, None),
        );
        assert_eq!(
            reader.read(&out_of_range),
            Err(SabrError::InvalidMediaHeader)
        );

        let mut reader = UmpReader::new("vid", 140, 137);
        let media_only = part(MEDIA, &media_payload(1, &[1]));
        assert_eq!(reader.read(&media_only), Err(SabrError::MissingMediaHeader));

        let mut reader = UmpReader::new("vid", 140, 137);
        let empty_media = part(MEDIA, &[]);
        assert_eq!(reader.read(&empty_media), Err(SabrError::MissingMediaId));

        let mut reader = UmpReader::new("vid", 140, 137);
        let orphan_end = part(MEDIA_END, &[1]);
        assert_eq!(reader.read(&orphan_end), Err(SabrError::InvalidSegmentEnd));

        let mut reader = UmpReader::new("vid", 140, 137);
        let long_end = part(MEDIA_END, &[1, 2]);
        assert_eq!(reader.read(&long_end), Err(SabrError::InvalidSegmentEnd));

        let mut reader = UmpReader::new("vid", 140, 137);
        let empty_segment = [
            part(
                MEDIA_HEADER,
                &header_payload(1, None, Some(140), 0, false, 1, None, None),
            ),
            part(MEDIA_END, &[1]),
        ]
        .concat();
        assert_eq!(
            reader.read(&empty_segment),
            Err(SabrError::InvalidSegmentEnd)
        );

        let mut reader = UmpReader::new("vid", 140, 137);
        let bad_sequence = [
            part(
                MEDIA_HEADER,
                &header_payload(1, None, Some(140), 0, false, 0, None, None),
            ),
            part(MEDIA, &media_payload(1, &[1])),
            part(MEDIA_END, &[1]),
        ]
        .concat();
        assert_eq!(
            reader.read(&bad_sequence),
            Err(SabrError::InvalidVodSequence)
        );

        let mut reader = UmpReader::new("vid", 140, 137);
        let incomplete = [
            part(
                MEDIA_HEADER,
                &header_payload(1, None, Some(140), 0, false, 1, None, Some(5)),
            ),
            part(MEDIA, &media_payload(1, &[1, 2, 3])),
            part(MEDIA_END, &[1]),
        ]
        .concat();
        assert_eq!(reader.read(&incomplete), Err(SabrError::IncompleteSegment));

        let mut reader = UmpReader::new("vid", 140, 137);
        let unfinished = part(
            MEDIA_HEADER,
            &header_payload(1, None, Some(140), 0, false, 1, None, None),
        );
        assert_eq!(reader.read(&unfinished), Err(SabrError::UnfinishedSegments));

        let mut reader = UmpReader::new("vid", 140, 137);
        assert_eq!(
            reader.read(&part(ERROR, &[])),
            Err(SabrError::PlaybackError(ERROR))
        );
        let mut reader = UmpReader::new("vid", 140, 137);
        assert_eq!(
            reader.read(&part(RELOAD, &[])),
            Err(SabrError::PlaybackError(RELOAD))
        );

        let mut reader = UmpReader::new("vid", 140, 137);
        let mut oversized_control = encode_number(PROTECTION as u32);
        oversized_control.extend(encode_number(MAX_CONTROL_BYTES as u32 + 1));
        assert_eq!(
            reader.read(&oversized_control),
            Err(SabrError::InvalidPartSize)
        );

        let mut reader = UmpReader::new("vid", 140, 137);
        let mut oversized_response = encode_number(PROTECTION as u32);
        oversized_response.extend(encode_number(MAX_RESPONSE_BYTES as u32 + 1));
        assert_eq!(
            reader.read(&oversized_response),
            Err(SabrError::InvalidPartSize)
        );

        let mut reader = UmpReader::new("vid", 140, 137);
        let mut truncated = encode_number(PROTECTION as u32);
        truncated.extend(encode_number(5));
        truncated.extend([1, 2]);
        assert_eq!(reader.read(&truncated), Err(SabrError::UnexpectedEof));

        let mut reader = UmpReader::new("vid", 140, 137);
        let missing_id = part(MEDIA_HEADER, &[]);
        assert_eq!(reader.read(&missing_id), Err(SabrError::InvalidProto));

        let mut reader = UmpReader::new("vid", 140, 137);
        let missing_url = part(REDIRECT, &[]);
        assert_eq!(reader.read(&missing_url), Err(SabrError::InvalidProto));
    }

    #[test]
    fn protection_three_stops_reading_and_requires_verification() {
        let mut stream = part(PROTECTION, &protection_payload(3));
        stream.extend(part(ERROR, &[]));
        let mut reader = UmpReader::new("vid", 140, 137);
        reader.read(&stream).unwrap();
        assert_eq!(reader.protection_status(), 3);
        assert!(reader.requires_verification());
        assert!(reader.segments.is_empty());

        let mut session = session_with(None);
        assert_eq!(
            session.read(&stream),
            Err(SabrError::Verification { required: true })
        );
        assert_eq!(
            session.request(0, false),
            Err(SabrError::Verification { required: true })
        );
    }

    #[test]
    fn protection_two_counts_pending_responses_and_resets_on_advance() {
        let pending_stream = part(PROTECTION, &protection_payload(2));
        let mut session = session_with(None);
        for _ in 0..2 {
            let response = session.read(&pending_stream).unwrap();
            assert!(response.verification_pending);
            assert!(response.segments.is_empty());
            assert!(session.is_verification_pending());
            session.request(0, false).unwrap();
        }
        assert_eq!(
            session.read(&pending_stream),
            Err(SabrError::Verification { required: false })
        );

        let mut session = session_with(None);
        session.read(&pending_stream).unwrap();
        session.read(&pending_stream).unwrap();
        let response = session.read(&valid_segment_stream()).unwrap();
        assert!(!response.verification_pending);
        assert_eq!(response.segments.len(), 1);
        session.advance(&response);
        session.request(0, false).unwrap();

        let mut session = session_with(None);
        session.read(&pending_stream).unwrap();
        session.read(&pending_stream).unwrap();
        let mut with_segment = pending_stream.clone();
        with_segment.extend(valid_segment_stream());
        let response = session.read(&with_segment).unwrap();
        assert!(response.verification_pending);
        assert_eq!(response.segments.len(), 1);
        session.advance(&response);
        session.request(0, false).unwrap();
    }

    #[test]
    fn po_token_mints_uses_cache_and_respects_limits() {
        let calls = Rc::new(Cell::new(0usize));
        let provider_calls = Rc::clone(&calls);
        let provider: PoTokenProvider = Box::new(move |video_id| {
            assert_eq!(video_id, "vid");
            provider_calls.set(provider_calls.get() + 1);
            Ok(vec![1, 2, 3])
        });
        let mut session = session_with(Some(provider));
        let request = parse_fields(&session.request(0, false).unwrap());
        let context = parse_fields(request.bytes(19).unwrap());
        assert_eq!(context.bytes(2), Some([1, 2, 3].as_slice()));
        assert_eq!(calls.get(), 1);
        let request = parse_fields(&session.request(0, false).unwrap());
        let context = parse_fields(request.bytes(19).unwrap());
        assert_eq!(context.bytes(2), Some([1, 2, 3].as_slice()));
        assert_eq!(calls.get(), 1);

        let pending_stream = part(PROTECTION, &protection_payload(2));
        let response = session.read(&pending_stream).unwrap();
        assert!(response.verification_pending);
        let request = parse_fields(&session.request(0, false).unwrap());
        let context = parse_fields(request.bytes(19).unwrap());
        assert_eq!(context.bytes(2), Some([1, 2, 3].as_slice()));
        assert_eq!(calls.get(), 2);

        session.read(&pending_stream).unwrap();
        session.request(0, false).unwrap();
        assert_eq!(calls.get(), 3);

        assert_eq!(
            session.read(&pending_stream),
            Err(SabrError::Verification { required: false })
        );

        let calls = Rc::new(Cell::new(0usize));
        let provider_calls = Rc::clone(&calls);
        let provider: PoTokenProvider = Box::new(move |_| {
            provider_calls.set(provider_calls.get() + 1);
            Err("mint failed".to_owned())
        });
        let mut session = session_with(Some(provider));
        let request = parse_fields(&session.request(0, false).unwrap());
        let context = parse_fields(request.bytes(19).unwrap());
        assert_eq!(context.bytes(2), None);
        assert_eq!(calls.get(), 1);
        let request = parse_fields(&session.request(0, false).unwrap());
        let context = parse_fields(request.bytes(19).unwrap());
        assert_eq!(context.bytes(2), None);
        assert_eq!(calls.get(), 1);

        for bad in [Vec::new(), vec![0u8; MAX_TOKEN_BYTES + 1]] {
            let provider: PoTokenProvider = Box::new(move |_| Ok(bad.clone()));
            let mut session = session_with(Some(provider));
            let request = parse_fields(&session.request(0, false).unwrap());
            let context = parse_fields(request.bytes(19).unwrap());
            assert_eq!(context.bytes(2), None);
        }
    }

    #[test]
    fn protection_one_keeps_the_cached_token() {
        let calls = Rc::new(Cell::new(0usize));
        let provider_calls = Rc::clone(&calls);
        let provider: PoTokenProvider = Box::new(move |_| {
            provider_calls.set(provider_calls.get() + 1);
            Ok(vec![7])
        });
        let mut session = session_with(Some(provider));
        session.request(0, false).unwrap();
        let response = session
            .read(&part(PROTECTION, &protection_payload(1)))
            .unwrap();
        assert!(!response.verification_pending);
        session.request(0, false).unwrap();
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn cancel_token_aborts_request_before_minting() {
        let calls = Rc::new(Cell::new(0usize));
        let provider_calls = Rc::clone(&calls);
        let provider: PoTokenProvider = Box::new(move |_| {
            provider_calls.set(provider_calls.get() + 1);
            Ok(vec![1])
        });
        let mut session = session_with(Some(provider));
        session.cancel_token().cancel();
        assert_eq!(session.request(0, false), Err(SabrError::Cancelled));
        assert_eq!(calls.get(), 0);
    }
}
