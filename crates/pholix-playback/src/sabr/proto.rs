//! `youtube/video/sabr.proto` 所需消息的手写 protobuf 编解码。
//!
//! 只覆盖 SABR 会话用到的消息：请求侧编码 `Format`/`Playback`/`Client`/`Context`/
//! `Request`，响应侧解码 `MediaHeader`/`NextRequest`/`Protection`/`Redirect`。
//! 按 proto2 语义校验必填字段，未知字段按 wire type 跳过。

/// protobuf 解析失败（对应 Java `InvalidProtocolBufferException`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ProtoError;

pub(super) type ProtoResult<T> = Result<T, ProtoError>;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Format {
    pub itag: i32,
    pub last_modified: Option<i64>,
    pub xtags: Option<String>,
}

impl Format {
    pub(super) fn from_itag(itag: &super::Itag) -> Self {
        Self {
            itag: itag.id,
            last_modified: itag.last_modified,
            xtags: itag.xtags.clone().filter(|text| !text.is_empty()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct MediaHeader {
    pub id: i32,
    pub video_id: Option<String>,
    pub itag: Option<i32>,
    pub compression: i32,
    pub initialization: bool,
    pub sequence: i32,
    pub format: Option<Format>,
    pub length: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct NextRequest {
    pub delay_ms: i32,
    pub continuation: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Protection {
    pub status: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Redirect {
    pub url: String,
}

pub(super) struct Playback {
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub preferred_height: i32,
    pub position_ms: i64,
    pub state: i32,
    pub speed: f32,
    pub audio_budget: i64,
    pub video_budget: i64,
}

pub(super) struct RequestSpec<'a> {
    pub playback: &'a Playback,
    pub selected: &'a [&'a [u8]],
    pub position_ms: Option<i64>,
    pub config: &'a [u8],
    pub audio: &'a [u8],
    pub video: &'a [u8],
    pub context: &'a [u8],
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_u8(&mut self) -> ProtoResult<u8> {
        let byte = *self.data.get(self.pos).ok_or(ProtoError)?;
        self.pos += 1;
        Ok(byte)
    }

    fn read_exact(&mut self, len: usize) -> ProtoResult<&'a [u8]> {
        let end = self.pos.checked_add(len).ok_or(ProtoError)?;
        let bytes = self.data.get(self.pos..end).ok_or(ProtoError)?;
        self.pos = end;
        Ok(bytes)
    }

    fn read_varint(&mut self) -> ProtoResult<u64> {
        let mut result = 0u64;
        for index in 0..10 {
            let byte = self.read_u8()?;
            let bits = u64::from(byte & 0x7f);
            if index == 9 && bits > 1 {
                return Err(ProtoError);
            }
            result |= bits << (index * 7);
            if byte & 0x80 == 0 {
                return Ok(result);
            }
        }
        Err(ProtoError)
    }

    fn read_tag(&mut self) -> ProtoResult<Option<(u32, u8)>> {
        if self.pos == self.data.len() {
            return Ok(None);
        }
        let tag = self.read_varint()?;
        let field = u32::try_from(tag >> 3).map_err(|_| ProtoError)?;
        if field == 0 {
            return Err(ProtoError);
        }
        Ok(Some((field, (tag & 0x07) as u8)))
    }

    fn read_bytes(&mut self) -> ProtoResult<&'a [u8]> {
        let len = usize::try_from(self.read_varint()?).map_err(|_| ProtoError)?;
        self.read_exact(len)
    }

    fn read_string(&mut self) -> ProtoResult<String> {
        String::from_utf8(self.read_bytes()?.to_vec()).map_err(|_| ProtoError)
    }

    fn skip(&mut self, wire: u8) -> ProtoResult<()> {
        match wire {
            0 => {
                self.read_varint()?;
                Ok(())
            }
            1 => {
                self.read_exact(8)?;
                Ok(())
            }
            2 => {
                self.read_bytes()?;
                Ok(())
            }
            5 => {
                self.read_exact(4)?;
                Ok(())
            }
            _ => Err(ProtoError),
        }
    }
}

pub(super) fn decode_format(data: &[u8]) -> ProtoResult<Format> {
    let mut reader = Reader::new(data);
    let mut itag = None;
    let mut last_modified = None;
    let mut xtags = None;
    while let Some((field, wire)) = reader.read_tag()? {
        match (field, wire) {
            (1, 0) => itag = Some(reader.read_varint()? as i32),
            (2, 0) => last_modified = Some(reader.read_varint()? as i64),
            (3, 2) => xtags = Some(reader.read_string()?),
            _ => reader.skip(wire)?,
        }
    }
    let itag = itag.ok_or(ProtoError)?;
    Ok(Format {
        itag,
        last_modified,
        xtags,
    })
}

pub(super) fn decode_media_header(data: &[u8]) -> ProtoResult<MediaHeader> {
    let mut reader = Reader::new(data);
    let mut id = None;
    let mut video_id = None;
    let mut itag = None;
    let mut compression = 0;
    let mut initialization = false;
    let mut sequence = 0;
    let mut format = None;
    let mut length = None;
    while let Some((field, wire)) = reader.read_tag()? {
        match (field, wire) {
            (1, 0) => id = Some(reader.read_varint()? as i32),
            (2, 2) => video_id = Some(reader.read_string()?),
            (3, 0) => itag = Some(reader.read_varint()? as i32),
            (7, 0) => compression = reader.read_varint()? as i32,
            (8, 0) => initialization = reader.read_varint()? != 0,
            (9, 0) => sequence = reader.read_varint()? as i32,
            (13, 2) => format = Some(decode_format(reader.read_bytes()?)?),
            (14, 0) => length = Some(reader.read_varint()? as i64),
            _ => reader.skip(wire)?,
        }
    }
    let id = id.ok_or(ProtoError)?;
    Ok(MediaHeader {
        id,
        video_id,
        itag,
        compression,
        initialization,
        sequence,
        format,
        length,
    })
}

pub(super) fn decode_next_request(data: &[u8]) -> ProtoResult<NextRequest> {
    let mut reader = Reader::new(data);
    let mut delay_ms = 0;
    let mut continuation = None;
    while let Some((field, wire)) = reader.read_tag()? {
        match (field, wire) {
            (4, 0) => delay_ms = reader.read_varint()? as i32,
            (7, 2) => continuation = Some(reader.read_bytes()?.to_vec()),
            _ => reader.skip(wire)?,
        }
    }
    Ok(NextRequest {
        delay_ms,
        continuation,
    })
}

pub(super) fn decode_protection(data: &[u8]) -> ProtoResult<Protection> {
    let mut reader = Reader::new(data);
    let mut status = 0;
    while let Some((field, wire)) = reader.read_tag()? {
        match (field, wire) {
            (1, 0) => status = reader.read_varint()? as i32,
            _ => reader.skip(wire)?,
        }
    }
    Ok(Protection { status })
}

pub(super) fn decode_redirect(data: &[u8]) -> ProtoResult<Redirect> {
    let mut reader = Reader::new(data);
    let mut url = None;
    while let Some((field, wire)) = reader.read_tag()? {
        match (field, wire) {
            (1, 2) => url = Some(reader.read_string()?),
            _ => reader.skip(wire)?,
        }
    }
    let url = url.ok_or(ProtoError)?;
    Ok(Redirect { url })
}

fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn write_tag(out: &mut Vec<u8>, field: u32, wire: u8) {
    write_varint(out, u64::from((field << 3) | u32::from(wire)));
}

fn write_int32(out: &mut Vec<u8>, field: u32, value: i32) {
    write_tag(out, field, 0);
    write_varint(out, value as i64 as u64);
}

fn write_int64(out: &mut Vec<u8>, field: u32, value: i64) {
    write_tag(out, field, 0);
    write_varint(out, value as u64);
}

fn write_float(out: &mut Vec<u8>, field: u32, value: f32) {
    write_tag(out, field, 5);
    out.extend_from_slice(&value.to_le_bytes());
}

fn write_bytes(out: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    write_tag(out, field, 2);
    write_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

pub(super) fn encode_format(format: &Format) -> Vec<u8> {
    let mut out = Vec::new();
    write_int32(&mut out, 1, format.itag);
    if let Some(last_modified) = format.last_modified {
        write_int64(&mut out, 2, last_modified);
    }
    if let Some(xtags) = &format.xtags
        && !xtags.is_empty()
    {
        write_bytes(&mut out, 3, xtags.as_bytes());
    }
    out
}

pub(super) fn encode_client(id: i32, version: &str) -> Vec<u8> {
    let mut out = Vec::new();
    write_int32(&mut out, 16, id);
    write_bytes(&mut out, 17, version.as_bytes());
    out
}

pub(super) fn encode_context(
    client: &[u8],
    po_token: Option<&[u8]>,
    continuation: Option<&[u8]>,
) -> Vec<u8> {
    let mut out = Vec::new();
    write_bytes(&mut out, 1, client);
    if let Some(token) = po_token {
        write_bytes(&mut out, 2, token);
    }
    if let Some(continuation) = continuation {
        write_bytes(&mut out, 3, continuation);
    }
    out
}

fn encode_playback(playback: &Playback) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(width) = playback.width {
        write_int32(&mut out, 18, width);
    }
    if let Some(height) = playback.height {
        write_int32(&mut out, 19, height);
    }
    write_int32(&mut out, 21, playback.preferred_height);
    write_int64(&mut out, 28, playback.position_ms);
    write_int32(&mut out, 34, playback.state);
    write_float(&mut out, 35, playback.speed);
    write_int64(&mut out, 74, playback.audio_budget);
    write_int64(&mut out, 75, playback.video_budget);
    out
}

pub(super) fn encode_request(spec: &RequestSpec<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    let playback = encode_playback(spec.playback);
    write_bytes(&mut out, 1, &playback);
    for selected in spec.selected {
        write_bytes(&mut out, 2, selected);
    }
    if let Some(position_ms) = spec.position_ms {
        write_int64(&mut out, 4, position_ms);
    }
    write_bytes(&mut out, 5, spec.config);
    write_bytes(&mut out, 16, spec.audio);
    write_bytes(&mut out, 17, spec.video);
    write_bytes(&mut out, 19, spec.context);
    out
}
