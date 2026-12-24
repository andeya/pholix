//! YouTube `player` 响应解析（fixture 驱动；真实响应未录制）。
//!
//! 只做字段到 [`Format`] 的映射与选择规则；HTTP 请求、`decipher_n` 与 DASH 清单不在本模块。

use serde_json::Value;

use pholix_playback::sabr::SabrData;

/// 播放器请求用的客户端标识（TV `clientInfo.clientId/clientVersion`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInfo {
    pub id: i32,
    pub version: String,
}

/// `initRange`/`indexRange` 的字节区间（两端闭区间，与 YouTube 一致）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub start: u64,
    pub end: u64,
}

/// 一个自适应格式（音频或视频 itag）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Format {
    pub itag: i32,
    pub mime: String,
    pub bitrate: u64,
    pub content_length: Option<u64>,
    pub init_range: Option<Range>,
    pub index_range: Option<Range>,
    pub url: Option<String>,
    pub signature_cipher: Option<String>,
    pub height: Option<i32>,
    pub fps: Option<u32>,
    pub xtags: Option<String>,
    pub last_modified: Option<i64>,
    pub audio_track_id: Option<String>,
}

/// `player` 响应里播放需要的部分。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extraction {
    /// `streamingData.serverAbrStreamingUrl`（未解混淆，调用方按 `n` 变换再处理）。
    pub endpoint: Option<String>,
    /// `streamingData.sabrContextSessions[].ustreamerConfig`。
    pub ustreamer_config: Option<String>,
    pub audio: Vec<Format>,
    pub video: Vec<Format>,
}

/// 解析错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractError {
    /// 正文不是 JSON 对象。
    Json,
    /// 没有 `streamingData`（登录、年龄或地区限制），值为 `playabilityStatus.reason`。
    Unavailable(String),
}

impl std::fmt::Display for ExtractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json => f.write_str("invalid player response"),
            Self::Unavailable(reason) => write!(f, "video unavailable: {reason}"),
        }
    }
}

impl std::error::Error for ExtractError {}

impl Extraction {
    /// 组出 SABR 会话需要的常量；缺 `ustreamerConfig` 时返回 `None`（非 SABR 客户端）。
    #[must_use]
    pub fn sabr_data(&self, client: &ClientInfo) -> Option<SabrData> {
        let ustreamer_config = self.ustreamer_config.clone()?;
        if ustreamer_config.is_empty() {
            return None;
        }
        Some(SabrData {
            client_id: client.id,
            client_version: client.version.clone(),
            ustreamer_config,
        })
    }

    /// 选视频：不超过 `height` 的最高一档（同高取帧率高者）；`height <= 0` 取最高档；
    /// 全都高于 `height` 时取最低档，避免无声失败。
    #[must_use]
    pub fn select_video(&self, height: i32) -> Option<&Format> {
        let key = |format: &Format| {
            (
                format.height.unwrap_or(0),
                format.fps.unwrap_or(0),
                format.bitrate,
            )
        };
        if height <= 0 {
            return self.video.iter().max_by_key(|format| key(format));
        }
        self.video
            .iter()
            .filter(|format| format.height.unwrap_or(i32::MAX) <= height)
            .max_by_key(|format| key(format))
            .or_else(|| {
                self.video
                    .iter()
                    .min_by_key(|format| format.height.unwrap_or(i32::MAX))
            })
    }

    /// 选音频：最高码率（YouTube 的 251 通常高于 140）。
    #[must_use]
    pub fn select_audio(&self) -> Option<&Format> {
        self.audio.iter().max_by_key(|format| format.bitrate)
    }
}

/// 解析一次 `player` 响应正文。
///
/// # Errors
/// 正文不是 JSON，或缺少 `streamingData`（限制/登录）。
pub fn parse_player(json: &str) -> Result<Extraction, ExtractError> {
    let root: Value = serde_json::from_str(json).map_err(|_| ExtractError::Json)?;
    let Some(streaming) = root.get("streamingData") else {
        let reason = root
            .pointer("/playabilityStatus/reason")
            .and_then(Value::as_str)
            .unwrap_or("streamingData missing");
        return Err(ExtractError::Unavailable(reason.to_owned()));
    };
    let mut extraction = Extraction {
        endpoint: text(streaming, "serverAbrStreamingUrl"),
        ustreamer_config: streaming
            .get("sabrContextSessions")
            .and_then(Value::as_array)
            .and_then(|sessions| {
                sessions
                    .iter()
                    .find_map(|session| text(session, "ustreamerConfig"))
            }),
        ..Extraction::default()
    };
    let formats = streaming
        .get("adaptiveFormats")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for entry in formats {
        let Some(format) = format_from(entry) else {
            continue;
        };
        if format.mime.starts_with("audio/") {
            extraction.audio.push(format);
        } else if format.mime.starts_with("video/") {
            extraction.video.push(format);
        }
    }
    Ok(extraction)
}

fn format_from(entry: &Value) -> Option<Format> {
    let itag = number(entry, "itag")? as i32;
    let mime = text(entry, "mimeType")?;
    Some(Format {
        itag,
        mime,
        bitrate: number(entry, "bitrate").unwrap_or(0),
        content_length: number(entry, "contentLength"),
        init_range: range(entry, "initRange"),
        index_range: range(entry, "indexRange"),
        url: text(entry, "url"),
        signature_cipher: text(entry, "signatureCipher"),
        height: number(entry, "height").map(|height| height as i32),
        fps: number(entry, "fps").map(|fps| fps as u32),
        xtags: text(entry, "xtags"),
        last_modified: number(entry, "lastModified").map(|value| value as i64),
        audio_track_id: entry.get("audioTrack").and_then(|track| text(track, "id")),
    })
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// YouTube 把数值字段混用数字与十进制字符串，两种都接受。
fn number(value: &Value, key: &str) -> Option<u64> {
    let field = value.get(key)?;
    field
        .as_u64()
        .or_else(|| field.as_i64().and_then(|number| u64::try_from(number).ok()))
        .or_else(|| field.as_str().and_then(|text| text.parse().ok()))
}

fn range(value: &Value, key: &str) -> Option<Range> {
    let field = value.get(key)?;
    Some(Range {
        start: number(field, "start")?,
        end: number(field, "end")?,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn player() -> &'static str {
        include_str!("../tests/fixtures/player.json")
    }

    #[test]
    fn splits_audio_and_video_by_mime_type() {
        let extraction = parse_player(player()).unwrap();
        assert_eq!(extraction.video.len(), 3);
        assert_eq!(extraction.audio.len(), 2);
        assert_eq!(extraction.video[0].itag, 137);
        assert_eq!(extraction.video[0].height, Some(1080));
        assert_eq!(extraction.video[0].fps, Some(30));
        assert_eq!(extraction.audio[0].itag, 251);
        assert_eq!(extraction.audio[0].audio_track_id.as_deref(), Some("en.1"));
    }

    #[test]
    fn parses_ranges_lengths_and_ciphers() {
        let extraction = parse_player(player()).unwrap();
        let video = &extraction.video[0];
        assert_eq!(video.init_range, Some(Range { start: 0, end: 740 }));
        assert_eq!(
            video.index_range,
            Some(Range {
                start: 741,
                end: 1780
            })
        );
        assert_eq!(video.content_length, Some(12_345_678));
        assert_eq!(video.last_modified, Some(1_700_000_000_000_000));
        let ciphered = &extraction.video[2];
        assert!(ciphered.url.is_none());
        assert!(
            ciphered
                .signature_cipher
                .as_deref()
                .unwrap()
                .starts_with("s=ABC")
        );
    }

    #[test]
    fn selects_video_not_above_the_requested_height() {
        let extraction = parse_player(player()).unwrap();
        assert_eq!(extraction.select_video(1080).map(|f| f.itag), Some(137));
        assert_eq!(extraction.select_video(900).map(|f| f.itag), Some(136));
        assert_eq!(extraction.select_video(360).map(|f| f.itag), Some(135));
        assert_eq!(extraction.select_video(0).map(|f| f.itag), Some(137));
        assert!(Extraction::default().select_video(1080).is_none());
    }

    #[test]
    fn selects_the_default_audio_at_the_highest_bitrate() {
        let extraction = parse_player(player()).unwrap();
        assert_eq!(extraction.select_audio().map(|f| f.itag), Some(251));
    }

    #[test]
    fn builds_sabr_data_from_the_extraction() {
        let extraction = parse_player(player()).unwrap();
        assert_eq!(
            extraction.endpoint.as_deref(),
            Some("https://rr1---sn-abc.googlevideo.com/videoplayback?expire=1&alr=yes")
        );
        let data = extraction
            .sabr_data(&ClientInfo {
                id: 1,
                version: "19.09.37".to_owned(),
            })
            .unwrap();
        assert_eq!(data.client_id, 1);
        assert_eq!(data.client_version, "19.09.37");
        assert_eq!(data.ustreamer_config, "eA");
    }

    #[test]
    fn missing_streaming_data_reports_the_playability_reason() {
        let json = r#"{"playabilityStatus":{"status":"LOGIN_REQUIRED","reason":"Sign in"}}"#;
        assert_eq!(
            parse_player(json),
            Err(ExtractError::Unavailable("Sign in".to_owned()))
        );
        assert_eq!(parse_player("not json"), Err(ExtractError::Json));
    }
}
