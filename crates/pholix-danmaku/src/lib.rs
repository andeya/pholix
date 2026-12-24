//! 弹幕获取与解析（TV `player/danmaku`）。
//!
//! 移植范围：B 站网页取 `cid`、拉 `comment.bilibili.com/<cid>.xml` 并解析
//! `<d p="时间,模式,字号,颜色,...">文本</d>`。渲染由播放器 UI 负责，
//! 本 crate 只产出按时间排序的条目。

/// 弹幕抓取或解析失败；消息保留底层原因，可直接写进界面提示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DanmakuError(String);

impl DanmakuError {
    /// 用一条说明构造错误。
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// 底层消息。
    pub fn message(&self) -> &str {
        &self.0
    }

    /// 把任意错误的文本形式收进本类型（JSON/IO/HTTP 等）。
    pub fn from_display(error: impl std::fmt::Display) -> Self {
        Self(error.to_string())
    }
}

impl std::fmt::Display for DanmakuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DanmakuError {}

impl From<String> for DanmakuError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for DanmakuError {
    fn from(message: &str) -> Self {
        Self(message.to_owned())
    }
}

pub mod parser;
pub mod source;

pub mod fetch;
pub mod search;

pub use parser::{parse_iqiyi, parse_mgtv, parse_qq, parse_youku};
pub use source::{Source, segment_count};

/// 一条弹幕。
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// 出现时间（秒）。
    pub time: f64,
    /// 显示模式（1 滚动，4 底部，5 顶部，6 反向滚动）。
    pub mode: u8,
    /// 字号（像素）。
    pub size: f32,
    /// RGB 颜色。
    pub color: u32,
    /// 文本。
    pub text: String,
}

/// 解析遥控端发来的即时弹幕：`[时间,模式,字号,颜色]文本`。
///
/// 前缀缺失或数值不合法时整串当作普通滚动弹幕；前缀合法但正文为空返回 `None`。
#[must_use]
pub fn parse_inline(payload: &str) -> Option<Entry> {
    let payload = payload.trim();
    if payload.is_empty() {
        return None;
    }
    if let Some(rest) = payload.strip_prefix('[')
        && let Some((head, body)) = rest.split_once(']')
        && let Some((time, mode, size, color)) = inline_style(head)
    {
        let body = body.trim();
        if body.is_empty() {
            return None;
        }
        return Some(Entry {
            time,
            mode,
            size,
            color,
            text: body.to_owned(),
        });
    }
    Some(Entry {
        time: 0.0,
        mode: 1,
        size: 25.0,
        color: 0x00ff_ffff,
        text: payload.to_owned(),
    })
}

/// 即时弹幕前缀：时间（非负有限秒）、模式（1/4/5/6）、字号（1..=96）、24 位颜色。
fn inline_style(head: &str) -> Option<(f64, u8, f32, u32)> {
    let mut parts = head.split(',');
    let time = parts
        .next()?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|time| time.is_finite() && *time >= 0.0)?;
    let mode = parts
        .next()?
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|mode| matches!(mode, 1 | 4 | 5 | 6))?;
    let size = parts
        .next()?
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|size| (1.0..=96.0).contains(size))?;
    let color = parts
        .next()?
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|color| *color <= 0x00ff_ffff)?;
    if parts.next().is_some() {
        return None;
    }
    Some((time, mode, size, color))
}

/// B 站页面评论接口；`%s` 为 `cid`。
pub const COMMENT_URL: &str = "https://comment.bilibili.com/%s.xml";

/// `FetcherUtil.UA`。
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/139.0.0.0 Safari/537.36";

/// B 站请求头（`FetcherUtil.headers`）。
#[must_use]
pub fn headers() -> [(&'static str, &'static str); 3] {
    [
        ("Origin", "https://www.bilibili.com"),
        ("Referer", "https://www.bilibili.com/"),
        ("User-Agent", USER_AGENT),
    ]
}

/// 弹幕响应上限（8 MiB，`FetcherUtil.MAX_RESPONSE_BYTES`）。
pub const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

/// 从 B 站视频页 HTML 提取 `cid`（`BiliFetcher.RE_CID`）。
#[must_use]
pub fn cid_from_html(html: &str) -> Option<String> {
    let mut rest = html;
    while let Some(index) = rest.find("\"cid\"") {
        rest = &rest[index + 5..];
        let after = rest.trim_start();
        let Some(after) = after.strip_prefix(':') else {
            continue;
        };
        let digits: String = after
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if !digits.is_empty() {
            return Some(digits);
        }
    }
    None
}

/// 评论 XML 地址。
#[must_use]
pub fn comment_url(cid: &str) -> String {
    COMMENT_URL.replace("%s", cid)
}

/// 解析 B 站弹幕 XML；时间无法解析的条目丢弃。
///
/// # Errors
/// XML 语法错误。
pub fn parse_bili(xml: &str) -> Result<Vec<Entry>, quick_xml::Error> {
    use quick_xml::Reader;
    use quick_xml::events::Event;

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut entries = Vec::new();
    let mut params: Option<String> = None;
    let mut text = String::new();
    loop {
        match reader.read_event()? {
            Event::Start(tag) if tag.name().as_ref() == b"d" => {
                params = tag
                    .attributes()
                    .flatten()
                    .find(|attribute| attribute.key.as_ref() == b"p")
                    .map(|attribute| String::from_utf8_lossy(&attribute.value).into_owned());
                text.clear();
            }
            Event::Text(value) => {
                if params.is_some() {
                    text.push_str(&value.unescape().map_or_else(
                        |_| String::from_utf8_lossy(&value).into_owned(),
                        |text| text.into_owned(),
                    ));
                }
            }
            Event::End(tag) if tag.name().as_ref() == b"d" => {
                if let Some(params) = params.take()
                    && let Some(entry) = entry(&params, &text)
                {
                    entries.push(entry);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    entries.sort_by(|a, b| a.time.total_cmp(&b.time));
    Ok(entries)
}

/// `p` 属性：`时间,模式,字号,颜色,时间戳,池,用户,行号[,时间戳]`。
fn entry(params: &str, text: &str) -> Option<Entry> {
    if text.trim().is_empty() {
        return None;
    }
    let mut parts = params.split(',');
    let time = parts.next()?.trim().parse::<f64>().ok()?;
    let mode = parts
        .next()
        .and_then(|part| part.trim().parse().ok())
        .unwrap_or(1);
    let size = parts
        .next()
        .and_then(|part| part.trim().parse::<f32>().ok())
        .unwrap_or(25.0);
    let color = parts
        .next()
        .and_then(|part| part.trim().parse::<u32>().ok())
        .unwrap_or(0x00ff_ffff);
    Some(Entry {
        time,
        mode,
        size,
        color,
        text: text.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn cid_is_extracted_from_page_json() {
        assert_eq!(
            cid_from_html(r#"{"aid":1,"cid" : 12345,"bvid":"BV1"}"#).as_deref(),
            Some("12345")
        );
        assert_eq!(cid_from_html(r#"{"cid":"12"}"#), None);
        assert_eq!(cid_from_html("nothing"), None);
    }

    #[test]
    fn bili_xml_parses_and_sorts_entries() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?><i>
        <d p="5.5,1,25,16777215,0,0,0,0">后面</d>
        <d p="1.0,5,18,255,0,0,0,0">a &amp; b</d>
        <d p="bad,1,25,0">坏时间</d>
        <d p="2,4,25,0"></d>
        </i>"#;
        let entries = parse_bili(xml).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].text, "a & b");
        assert_eq!(entries[0].mode, 5);
        assert_eq!(entries[0].color, 255);
        assert_eq!(entries[0].size, 18.0);
        assert_eq!(entries[1].time, 5.5);
        assert_eq!(entries[1].color, 0x00ff_ffff);
    }

    #[test]
    fn inline_danmaku_parses_style_prefix_and_falls_back_to_plain_text() {
        let entry = parse_inline(" [0.0,5,36,255] 顶部弹幕 ").unwrap();
        assert_eq!(
            (entry.time, entry.mode, entry.size, entry.color),
            (0.0, 5, 36.0, 255)
        );
        assert_eq!(entry.text, "顶部弹幕");
        let plain = parse_inline("普通弹幕").unwrap();
        assert_eq!(
            (plain.mode, plain.size, plain.color),
            (1, 25.0, 0x00ff_ffff)
        );
        assert_eq!(plain.text, "普通弹幕");
        assert_eq!(parse_inline("[笑] 你好").unwrap().text, "[笑] 你好");
        assert_eq!(
            parse_inline("[0.0,9,25,16777215]坏模式").unwrap().text,
            "[0.0,9,25,16777215]坏模式"
        );
        assert!(parse_inline("   ").is_none());
        assert!(parse_inline("[0.0,1,25,16777215]  ").is_none());
    }

    #[test]
    fn comment_url_and_headers_match_tv() {
        assert_eq!(comment_url("42"), "https://comment.bilibili.com/42.xml");
        assert_eq!(headers()[1].0, "Referer");
    }
}
