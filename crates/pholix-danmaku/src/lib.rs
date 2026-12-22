//! 弹幕获取与解析（TV `player/danmaku`）。
//!
//! 移植范围：B 站网页取 `cid`、拉 `comment.bilibili.com/<cid>.xml` 并解析
//! `<d p="时间,模式,字号,颜色,...">文本</d>`。渲染由播放器 UI 负责，
//! 本 crate 只产出按时间排序的条目。

pub mod parser;
pub mod source;

#[cfg(not(target_arch = "wasm32"))]
pub mod fetch;

pub use parser::{parse_iqiyi, parse_mgtv, parse_qq, parse_youku};
pub use source::{Source, segment_count};

/// 一条弹幕。
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// 出现时间（秒）。
    pub time: f64,
    /// 显示模式（1 滚动，4 底部，5 顶部）。
    pub mode: u8,
    /// 字号（像素）。
    pub size: f32,
    /// RGB 颜色。
    pub color: u32,
    /// 文本。
    pub text: String,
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
    fn comment_url_and_headers_match_tv() {
        assert_eq!(comment_url("42"), "https://comment.bilibili.com/42.xml");
        assert_eq!(headers()[1].0, "Referer");
    }
}
