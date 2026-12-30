//! HLS 播放列表（RFC 8216）解析：主列表的音频选路、媒体列表的分段与初始化段。
//!
//! 只做解码侧需要的字段：`EXT-X-STREAM-INF` 的带宽、`EXT-X-MEDIA`（`TYPE=AUDIO`）的
//! 独立音轨、`EXT-X-MAP` 的初始化段、`EXTINF` 前后的分段 URI。加密（`EXT-X-KEY`）、
//! 字节范围（`BYTERANGE`）与字幕轨不解析 —— 遇到它们按「不支持」失败，而不是猜。

use std::collections::BTreeMap;

use url::Url;

/// 播放列表。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Playlist {
    /// 主列表：可选的独立音轨与各码率变体。
    Master(Master),
    /// 媒体列表：初始化段（fMP4）与分段，URL 已按基准解析成绝对地址。
    Media(Media),
}

/// 主列表。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Master {
    /// `EXT-X-MEDIA` 里 `TYPE=AUDIO` 的独立音轨，按出现顺序。
    pub audio: Vec<Rendition>,
    /// `EXT-X-STREAM-INF` 的变体，按出现顺序。
    pub variants: Vec<Variant>,
}

/// 独立音轨（`TYPE=AUDIO` 的 `EXT-X-MEDIA`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendition {
    /// `GROUP-ID`。
    pub group_id: String,
    /// `NAME`，用于日志与界面展示。
    pub name: String,
    /// `DEFAULT=YES`。
    pub default: bool,
    /// 音轨播放列表的绝对地址。
    pub uri: String,
}

/// 码率变体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    /// `BANDWIDTH`（比特/秒），缺失时为 `None`。
    pub bandwidth: Option<u64>,
    /// `AUDIO` 指向的音轨组。
    pub audio_group: Option<String>,
    /// 变体播放列表的绝对地址。
    pub uri: String,
}

/// 媒体列表里的一个分段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// 分段绝对地址。
    pub url: String,
    /// 前一条 `#EXTINF` 给出的时长（毫秒）；缺失或无法解析时为 `None`。
    pub duration_ms: Option<u64>,
}

/// 媒体列表。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Media {
    /// `EXT-X-MAP` 的初始化段（fMP4 才需要）。
    pub init: Option<String>,
    /// 分段绝对地址，按播放顺序。
    pub segments: Vec<Segment>,
}

impl Playlist {
    /// 音频解码该打哪一路：优先 `DEFAULT=YES` 的独立音轨，其次带宽最高的变体。
    ///
    /// 返回 `None` 表示播放列表里没有可用的音频地址。
    #[must_use]
    pub fn best_audio(&self) -> Option<&str> {
        match self {
            Self::Media(_) => None,
            Self::Master(master) => master
                .audio
                .iter()
                .find(|rendition| rendition.default)
                .or_else(|| master.audio.first())
                .map(|rendition| rendition.uri.as_str())
                .or_else(|| {
                    master
                        .variants
                        .iter()
                        .max_by_key(|variant| variant.bandwidth.unwrap_or(0))
                        .map(|variant| variant.uri.as_str())
                }),
        }
    }
}

/// 解析失败原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistError {
    /// 首行不是 `#EXTM3U`，或既没有变体也没有分段。
    NotPlaylist,
    /// 条目的 URI 无法相对基准解析。
    BadUri,
    /// 出现需要密钥/字节范围等未支持特性。
    Unsupported,
}

impl std::fmt::Display for PlaylistError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotPlaylist => "not an HLS playlist",
            Self::BadUri => "playlist contains an unusable URI",
            Self::Unsupported => "playlist uses unsupported features",
        })
    }
}

impl std::error::Error for PlaylistError {}

/// 按基准地址解析播放列表文本。
///
/// # Errors
/// 文本不是 HLS 播放列表、URI 无法解析，或用到未支持的加密/字节范围特性。
pub fn parse(text: &str, base: &Url) -> Result<Playlist, PlaylistError> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    if lines.next() != Some("#EXTM3U") {
        return Err(PlaylistError::NotPlaylist);
    }
    let rest: Vec<&str> = lines.collect();
    let mut master = Master::default();
    let mut media = Media::default();
    let mut pending_stream: Option<Variant> = None;
    let mut awaiting_variant_uri = false;
    let mut pending_duration_ms: Option<u64> = None;
    for line in rest {
        if let Some(attributes) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let attrs = parse_attributes(attributes);
            pending_stream = Some(Variant {
                bandwidth: attrs.get("BANDWIDTH").and_then(|value| value.parse().ok()),
                audio_group: attrs.get("AUDIO").cloned(),
                uri: String::new(),
            });
            awaiting_variant_uri = true;
            continue;
        }
        if let Some(attributes) = line.strip_prefix("#EXT-X-MEDIA:") {
            let attrs = parse_attributes(attributes);
            if attrs.get("TYPE").map(String::as_str) != Some("AUDIO") {
                continue;
            }
            let uri = attrs.get("URI").ok_or(PlaylistError::Unsupported)?;
            master.audio.push(Rendition {
                group_id: attrs.get("GROUP-ID").cloned().unwrap_or_default(),
                name: attrs.get("NAME").cloned().unwrap_or_default(),
                default: attrs.get("DEFAULT").map(String::as_str) == Some("YES"),
                uri: resolve(base, uri)?,
            });
            continue;
        }
        if let Some(attributes) = line.strip_prefix("#EXT-X-MAP:") {
            let attrs = parse_attributes(attributes);
            if attrs.contains_key("BYTERANGE") {
                return Err(PlaylistError::Unsupported);
            }
            let uri = attrs.get("URI").ok_or(PlaylistError::Unsupported)?;
            media.init = Some(resolve(base, uri)?);
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let seconds = rest.split(',').next().unwrap_or_default().trim();
            pending_duration_ms = seconds
                .parse::<f64>()
                .ok()
                .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
                .map(|seconds| (seconds * 1000.0).round() as u64);
            continue;
        }
        if line.starts_with("#EXT-X-KEY") && !line.contains("METHOD=NONE") {
            return Err(PlaylistError::Unsupported);
        }
        if line.starts_with('#') {
            continue;
        }
        if awaiting_variant_uri {
            if let Some(mut variant) = pending_stream.take() {
                variant.uri = resolve(base, line)?;
                master.variants.push(variant);
            }
            awaiting_variant_uri = false;
            continue;
        }
        media.segments.push(Segment {
            url: resolve(base, line)?,
            duration_ms: pending_duration_ms.take(),
        });
    }
    if !master.variants.is_empty() || !master.audio.is_empty() {
        if awaiting_variant_uri {
            // `EXT-X-STREAM-INF` 后面必须跟 URI 行，缺失说明列表被截断。
            return Err(PlaylistError::NotPlaylist);
        }
        return Ok(Playlist::Master(master));
    }
    if media.segments.is_empty() {
        return Err(PlaylistError::NotPlaylist);
    }
    Ok(Playlist::Media(media))
}

/// 解析 `KEY=VALUE,KEY="VALUE,WITH,COMMAS"` 形式的属性列表。
fn parse_attributes(input: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut key = String::new();
    let mut value = String::new();
    let mut in_key = true;
    let mut quote = false;
    for ch in input.chars() {
        match ch {
            '=' if in_key => in_key = false,
            ',' if !quote => {
                if !key.is_empty() {
                    map.insert(std::mem::take(&mut key), std::mem::take(&mut value));
                }
                in_key = true;
            }
            '"' => quote = !quote,
            other if in_key => key.push(other),
            other => value.push(other),
        }
    }
    if !key.is_empty() {
        map.insert(key, value);
    }
    map
}

/// 相对 URI 按基准解析；绝对地址原样通过 `Url` 规范化。
fn resolve(base: &Url, uri: &str) -> Result<String, PlaylistError> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return Err(PlaylistError::BadUri);
    }
    base.join(trimmed)
        .map(|url| url.to_string())
        .map_err(|_| PlaylistError::BadUri)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn base() -> Url {
        Url::parse("https://cdn.example.com/vod/master.m3u8").unwrap()
    }

    #[test]
    fn master_prefers_the_default_audio_rendition() {
        let text = "\
#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"普通话\",DEFAULT=YES,URI=\"audio/zh.m3u8\"
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"粤语\",DEFAULT=NO,URI=\"audio/yue.m3u8\"
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"sub\",NAME=\"中文\",URI=\"subs/zh.m3u8\"
#EXT-X-STREAM-INF:BANDWIDTH=800000,AUDIO=\"aud\"
video/low.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=2400000,AUDIO=\"aud\"
video/high.m3u8
";
        let playlist = parse(text, &base()).unwrap();
        let Playlist::Master(master) = &playlist else {
            panic!("应解析成主列表");
        };
        assert_eq!(master.audio.len(), 2, "字幕轨不参与音频选路");
        assert_eq!(
            playlist.best_audio(),
            Some("https://cdn.example.com/vod/audio/zh.m3u8"),
            "有 DEFAULT=YES 的音轨时优先它"
        );
        assert_eq!(master.variants.len(), 2);
        assert_eq!(master.variants[1].bandwidth, Some(2_400_000));
        assert_eq!(master.variants[1].audio_group.as_deref(), Some("aud"));
    }

    #[test]
    fn master_without_renditions_falls_back_to_the_richest_variant() {
        let text = "\
#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=800000
low.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=2400000
high.m3u8
";
        let playlist = parse(text, &base()).unwrap();
        assert_eq!(
            playlist.best_audio(),
            Some("https://cdn.example.com/vod/high.m3u8")
        );
    }

    #[test]
    fn media_list_resolves_init_and_segments_against_the_base() {
        let text = "\
#EXTM3U
#EXT-X-VERSION:7
#EXT-X-TARGETDURATION:4
#EXT-X-MAP:URI=\"init.mp4\"
#EXTINF:4.0,
seg-1.m4s
#EXTINF:4.0,
https://other.example.com/seg-2.m4s
#EXTINF:2.0,
../segments/seg-3.m4s?token=abc
#EXT-X-ENDLIST
";
        let playlist = parse(text, &base()).unwrap();
        let Playlist::Media(media) = playlist else {
            panic!("应解析成媒体列表");
        };
        assert_eq!(
            media.init.as_deref(),
            Some("https://cdn.example.com/vod/init.mp4")
        );
        assert_eq!(media.segments.len(), 3);
        assert_eq!(
            media.segments[0],
            Segment {
                url: "https://cdn.example.com/vod/seg-1.m4s".to_owned(),
                duration_ms: Some(4000),
            }
        );
        assert_eq!(media.segments[1].url, "https://other.example.com/seg-2.m4s");
        assert_eq!(media.segments[1].duration_ms, Some(4000));
        assert_eq!(
            media.segments[2].url, "https://cdn.example.com/segments/seg-3.m4s?token=abc",
            "相对上级目录与查询串都要保留"
        );
        assert_eq!(media.segments[2].duration_ms, Some(2000));
    }

    #[test]
    fn segments_without_extinf_have_no_duration() {
        let text = "\
#EXTM3U
seg-1.m4s
#EXTINF:not-a-number,
seg-2.m4s
#EXTINF:3.5,
seg-3.m4s
";
        let playlist = parse(text, &base()).unwrap();
        let Playlist::Media(media) = playlist else {
            panic!("应解析成媒体列表");
        };
        assert_eq!(media.segments[0].duration_ms, None);
        assert_eq!(media.segments[1].duration_ms, None);
        assert_eq!(media.segments[2].duration_ms, Some(3500));
    }

    #[test]
    fn encrypted_or_byte_ranged_playlists_are_rejected() {
        let encrypted = "\
#EXTM3U
#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"
#EXTINF:4.0,
seg.m4s
";
        assert_eq!(
            parse(encrypted, &base()).unwrap_err(),
            PlaylistError::Unsupported
        );
        let ranged = "\
#EXTM3U
#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"720@0\"
#EXTINF:4.0,
seg.m4s
";
        assert_eq!(
            parse(ranged, &base()).unwrap_err(),
            PlaylistError::Unsupported
        );
        // 显式声明不加密的 KEY 行不拦。
        let clear = "\
#EXTM3U
#EXT-X-KEY:METHOD=NONE
#EXTINF:4.0,
seg.m4s
";
        assert!(parse(clear, &base()).is_ok());
    }

    #[test]
    fn non_playlists_and_truncated_masters_fail() {
        assert_eq!(
            parse("<html></html>", &base()).unwrap_err(),
            PlaylistError::NotPlaylist
        );
        assert_eq!(
            parse("#EXTM3U\n#EXT-X-TARGETDURATION:4\n", &base()).unwrap_err(),
            PlaylistError::NotPlaylist,
            "既无变体也无分段"
        );
        assert_eq!(
            parse("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\n", &base()).unwrap_err(),
            PlaylistError::NotPlaylist,
            "STREAM-INF 后缺 URI 行"
        );
    }

    #[test]
    fn quoted_attribute_values_may_contain_commas() {
        let mut map = parse_attributes("NAME=\"a,b\",DEFAULT=YES,BANDWIDTH=42");
        assert_eq!(map.remove("NAME").as_deref(), Some("a,b"));
        assert_eq!(map.remove("DEFAULT").as_deref(), Some("YES"));
        assert_eq!(map.remove("BANDWIDTH").as_deref(), Some("42"));
    }
}
