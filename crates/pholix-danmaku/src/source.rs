//! 平台识别、URL 提取与分段请求构造。

use base64::Engine as _;
use md5::{Digest as _, Md5};

/// 弹幕分段时长（毫秒，`FetcherUtil.SEGMENT_DURATION_MS`）。
pub const SEGMENT_DURATION_MS: u64 = 60_000;

/// 单部影片最多抓取的分段数（约 16.6 小时）：防止异常时长触发无界请求循环。
pub const MAX_SEGMENTS: u32 = 1_000;

/// 支持弹幕的平台。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// 哔哩哔哩。
    Bili,
    /// 腾讯视频。
    Qq,
    /// 优酷。
    Youku,
    /// 芒果 TV。
    Mgtv,
    /// 爱奇艺。
    Iqiyi,
}

impl Source {
    /// host 规则识别平台。
    #[must_use]
    pub fn for_url(url: &str) -> Option<Self> {
        let host = url::Url::parse(url).ok()?.host_str()?.to_ascii_lowercase();
        let host = host.as_str();
        if matches!(host, "www.bilibili.com" | "m.bilibili.com") {
            Some(Self::Bili)
        } else if host == "v.qq.com" || host.ends_with(".v.qq.com") {
            Some(Self::Qq)
        } else if host.ends_with(".youku.com") {
            Some(Self::Youku)
        } else if host.ends_with(".mgtv.com") {
            Some(Self::Mgtv)
        } else if host.ends_with(".iqiyi.com") {
            Some(Self::Iqiyi)
        } else {
            None
        }
    }
}

/// 向上取整，至少 1，最多 [`MAX_SEGMENTS`]。
#[must_use]
pub fn segment_count(duration_ms: u64) -> u32 {
    u32::try_from(duration_ms.div_ceil(SEGMENT_DURATION_MS).max(1))
        .unwrap_or(u32::MAX)
        .clamp(1, MAX_SEGMENTS)
}

/// 十六进制小写 MD5。
#[must_use]
pub fn md5_hex(input: &str) -> String {
    let digest = Md5::digest(input.as_bytes());
    let mut text = String::with_capacity(32);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// 腾讯 `vid`：优先 `?vid=`/`&vid=`，否则路径最后一段去掉 `.html`。
#[must_use]
pub fn qq_vid(url: &str) -> Option<String> {
    if let Some(value) = query_value(url, "vid") {
        return Some(value);
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let name = path.rsplit('/').next()?;
    let vid = name.strip_suffix(".html").unwrap_or(name);
    (!vid.is_empty()).then(|| vid.to_owned())
}

/// 腾讯分段地址。
#[must_use]
pub fn qq_segment_url(vid: &str, segment_number: u32) -> String {
    let start_ms = u64::from(segment_number.saturating_sub(1)) * SEGMENT_DURATION_MS;
    format!(
        "https://dm.video.qq.com/barrage/segment/{vid}/t/v1/{start_ms}/{}",
        start_ms + SEGMENT_DURATION_MS
    )
}

/// 腾讯视频信息接口（`idlist=<vid>`）。
#[must_use]
pub fn qq_info_url(vid: &str) -> String {
    format!(
        "https://union.video.qq.com/fcgi-bin/data?otype=json&tid=1804&appid=20001238&appkey=6c03bbe9658448a4&union_platform=1&idlist={vid}"
    )
}

/// 优酷 `vid`：路径 `/id_<vid>` 优先，其次 `?vid=`；均先做百分号解码。
#[must_use]
pub fn youku_vid(content: &str) -> Option<String> {
    let path = content.split(['?', '#']).next().unwrap_or(content);
    if let Some(marker) = path.find("/id_") {
        let rest = &path[marker + 4..];
        let vid: String = rest
            .chars()
            .take_while(|ch| !matches!(ch, '.' | '/' | '?' | '#'))
            .collect();
        if !vid.is_empty() {
            return decode(&vid);
        }
    }
    query_value(content, "vid").and_then(|value| decode(&value))
}

/// 优酷 `s=`（剧集页）参数。
#[must_use]
pub fn youku_show_id(url: &str) -> Option<String> {
    query_value(url, "s")
}

/// 优酷 token Cookie 地址。
pub const YOUKU_TOKEN_URL: &str =
    "https://acs.youku.com/h5/mtop.com.youku.aplatform.weakget/1.0/?jsv=2.5.1&appKey=24679788";

/// 优酷弹幕客户端标识；`log.mmstat.com/eg.js` 的 ETag 不可用时回退。
pub const YOUKU_GUID: &str = "NJnMGnrls3wCAXQaiNsMGIsY";

/// 优酷视频信息接口。
#[must_use]
pub fn youku_info_url(vid: &str) -> String {
    format!(
        "https://openapi.youku.com/v2/videos/show.json?client_id=53e6cc67237fc59a&video_id={vid}"
    )
}

/// 优酷弹幕请求：`(URL, form body)`。
///
/// `segment_index` 从 0 开始；`timestamp_ms` 由调用方提供以便测试。
#[must_use]
pub fn youku_segment_request(
    vid: &str,
    segment_index: u32,
    token: &str,
    guid: &str,
    timestamp_ms: u64,
) -> (String, String) {
    const SECRET: &str = "MkmC9SoIw6xCkSKHhJ7b5D2r51kBiREr";
    // 优酷按紧凑 JSON 验签；带空格会被判为 API 不存在。
    let message = format!(
        "{{\"ctime\":{timestamp_ms},\"ctype\":10004,\"cver\":\"v1.0\",\"guid\":\"{guid}\",\"mat\":{segment_index},\"mcount\":1,\"pid\":0,\"sver\":\"3.1.0\",\"type\":1,\"vid\":\"{vid}\"}}"
    );
    let encoded = base64::engine::general_purpose::STANDARD.encode(message.as_bytes());
    let data_signature = md5_hex(&format!("{encoded}{SECRET}"));
    let data_json = format!(
        "{{\"ctime\":{timestamp_ms},\"ctype\":10004,\"cver\":\"v1.0\",\"guid\":\"{guid}\",\"mat\":{segment_index},\"mcount\":1,\"pid\":0,\"sver\":\"3.1.0\",\"type\":1,\"vid\":\"{vid}\",\"msg\":\"{encoded}\",\"sign\":\"{data_signature}\"}}"
    );
    let request_signature = md5_hex(&format!("{token}&{timestamp_ms}&24679788&{data_json}"));
    let url = format!(
        "https://acs.youku.com/h5/mtop.mopen.youku.danmu.list/1.0/?jsv=2.7.0&appKey=24679788&t={timestamp_ms}&api=mopen.youku.danmu.list&v=1.0&type=originaljson&dataType=jsonp&timeout=20000&jsonpIncPrefix=utility&sign={request_signature}"
    );
    (url, format!("data={}", urlencoding::encode(&data_json)))
}

/// 芒果 `(cid, vid)`。
#[must_use]
pub fn mgtv_ids(url: &str) -> Option<(String, String)> {
    let marker = url.find("mgtv.com/b/")?;
    let rest = &url[marker + "mgtv.com/b/".len()..];
    let mut parts = rest.split('/');
    let cid = parts.next()?;
    let file = parts.next()?;
    let vid = file.strip_suffix(".html").unwrap_or(file);
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    (digits(cid) && digits(vid)).then(|| (cid.to_owned(), vid.to_owned()))
}

/// 芒果 TV CDN 列表接口。
#[must_use]
pub fn mgtv_cdn_info_url(vid: &str, cid: &str) -> String {
    format!(
        "https://galaxy.bz.mgtv.com/getctlbarrage?version=8.1.39&abroad=0&os=10.0&platform=0&deviceid=5408f92e-8772-4f65-a8ec-1699b6764bcb&vid={vid}&cid={cid}"
    )
}

/// 芒果 TV 兜底分段地址。
#[must_use]
pub fn mgtv_fallback_segment_url(vid: &str, cid: &str, segment_number: u32) -> String {
    let time_ms = u64::from(segment_number.saturating_sub(1)) * SEGMENT_DURATION_MS;
    format!("https://galaxy.bz.mgtv.com/cdn/opbarrage?vid={vid}&cid={cid}&time={time_ms}")
}

/// 芒果 TV CDN 分段地址：`<base>/<segment_number - 1>.json`。
#[must_use]
pub fn mgtv_segment_url(base: &str, segment_number: u32) -> String {
    format!("{base}/{}.json", segment_number.saturating_sub(1))
}

/// 爱奇艺 `tvid`（`"tvId": 12345678` 或字符串）。
#[must_use]
pub fn iqiyi_tvid(javascript: &str) -> Option<String> {
    field_digits(javascript, "\"tvId\"")
        .or_else(|| field_digits(javascript, "\"tv_id\""))
        .filter(|digits| digits.len() >= 8)
}

/// 爱奇艺时长（秒，`"videoDuration"`）。
#[must_use]
pub fn iqiyi_duration_sec(javascript: &str) -> Option<u64> {
    field_digits(javascript, "\"videoDuration\"").and_then(|digits| digits.parse().ok())
}

/// 爱奇艺加速脚本地址。
pub const IQIYI_ACCEL_URL: &str =
    "https://mesh.if.iqiyi.com/player/lw/lwplay/accelerator.js?apiVer=3";

/// 爱奇艺分段地址；`token` 取 `md5("<tvid>_60_<n>cbzuw1259a")` 后 8 位。
#[must_use]
pub fn iqiyi_segment_url(tvid: &str, segment_number: u32) -> Option<String> {
    if tvid.len() < 4 {
        return None;
    }
    // `tvid` 来自外站脚本解析；非 ASCII 边界时返回 `None` 而不是 panic。
    let dir1 = tvid.get(tvid.len() - 4..tvid.len() - 2)?;
    let dir2 = tvid.get(tvid.len() - 2..)?;
    let token = iqiyi_token(tvid, segment_number);
    Some(format!(
        "https://cmts.iqiyi.com/bullet/{dir1}/{dir2}/{tvid}_60_{segment_number}_{token}.br"
    ))
}

#[must_use]
fn iqiyi_token(tvid: &str, segment_number: u32) -> String {
    let digest = md5_hex(&format!("{tvid}_60_{segment_number}cbzuw1259a"));
    digest[digest.len() - 8..].to_owned()
}

/// 从 JSON 文本里取 `name` 后第一个数字串；用于 `"duration":"123"`。
#[must_use]
pub fn field_digits(text: &str, name: &str) -> Option<String> {
    let mut rest = text;
    while let Some(index) = rest.find(name) {
        rest = &rest[index + name.len()..];
        let after = rest.trim_start().trim_start_matches('"');
        let Some(after) = after.strip_prefix(':') else {
            continue;
        };
        let after = after.trim_start().trim_start_matches('"');
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty() {
            return Some(digits);
        }
    }
    None
}

/// 芒果 TV 页面时长（秒）：优先 `"duration":"N min"`，否则 NUXT 块内第一个时钟。
#[must_use]
pub fn mgtv_duration_sec(html: &str) -> Option<u64> {
    if let Some(minutes) = mgtv_minutes(html) {
        return Some(minutes);
    }
    let start = html.find("window.__NUXT__=")?;
    let block = &html[start..];
    let mut end = block.find("</script>").unwrap_or(block.len()).min(51_200);
    // 页面是多字节 UTF-8：按字节截断前退到字符边界，避免切在中文字符中间 panic。
    while end > 0 && !block.is_char_boundary(end) {
        end -= 1;
    }
    clock_seconds(&block[..end])
}

/// 芒果 TV CDN 基址：`status` 非 0 返回空；去尾 `/`、补 `https://`，只保留 https。
#[must_use]
pub fn mgtv_cdn_bases(json: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    if let Some(status) = value.get("status")
        && status.as_i64().unwrap_or(-1) != 0
    {
        return Vec::new();
    }
    let Some(data) = value.get("data").and_then(serde_json::Value::as_object) else {
        return Vec::new();
    };
    let list = data
        .get("cdn_list")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let version = data
        .get("cdn_version")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if list.is_empty() || version.is_empty() {
        return Vec::new();
    }
    list.split(',')
        .filter_map(|item| {
            let host = item.trim().trim_end_matches('/');
            if host.is_empty() {
                return None;
            }
            let mut base = format!("{host}/{version}");
            if !base.starts_with("http") {
                base.insert_str(0, "https://");
            }
            base.starts_with("https://").then_some(base)
        })
        .collect()
}

/// `duration: "N min"`；值按既定语义当秒使用。
fn mgtv_minutes(html: &str) -> Option<u64> {
    let mut rest = html;
    while let Some(index) = rest.find("duration") {
        rest = &rest[index + "duration".len()..];
        let after = rest.trim_start().trim_start_matches('"');
        let Some(after) = after.strip_prefix(':') else {
            continue;
        };
        let after = after.trim_start().trim_start_matches('"');
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            continue;
        }
        let remaining = &after[digits.len()..];
        if remaining
            .trim_start()
            .trim_start_matches('"')
            .starts_with("min")
        {
            return digits.parse().ok();
        }
    }
    None
}

fn query_value(url: &str, key: &str) -> Option<String> {
    let query = url.split_once('?')?.1.split('#').next().unwrap_or("");
    let needle = format!("{key}=");
    query.split('&').find_map(|pair| {
        let value = pair.strip_prefix(&needle)?;
        (!value.is_empty()).then(|| value.to_owned())
    })
}

fn decode(value: &str) -> Option<String> {
    urlencoding::decode(value)
        .ok()
        .map(|text| text.into_owned())
}

fn clock_seconds(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b':') {
            index += 1;
        }
        let candidate = &text[start..index];
        if candidate.matches(':').count() >= 1
            && let Some(seconds) = parse_clock(candidate)
        {
            return Some(seconds);
        }
    }
    None
}

fn parse_clock(text: &str) -> Option<u64> {
    let parts: Vec<u64> = text
        .split(':')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    match parts.as_slice() {
        [hours, minutes, seconds] => hours
            .checked_mul(3600)?
            .checked_add(minutes.checked_mul(60)?)?
            .checked_add(*seconds),
        [minutes, seconds] => minutes.checked_mul(60)?.checked_add(*seconds),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn sources_follow_tv_host_rules() {
        assert_eq!(
            Source::for_url("https://m.bilibili.com/video/BV1"),
            Some(Source::Bili)
        );
        assert_eq!(
            Source::for_url("https://v.qq.com/x/cover/a/b.html"),
            Some(Source::Qq)
        );
        assert_eq!(
            Source::for_url("https://v.youku.com/v_show/id_X.html"),
            Some(Source::Youku)
        );
        assert_eq!(
            Source::for_url("https://www.mgtv.com/b/1/2.html"),
            Some(Source::Mgtv)
        );
        assert_eq!(
            Source::for_url("https://www.iqiyi.com/v_1.html"),
            Some(Source::Iqiyi)
        );
        assert_eq!(Source::for_url("https://example.com/a"), None);
    }

    #[test]
    fn segment_count_rounds_up_and_never_zero() {
        assert_eq!(segment_count(0), 1);
        assert_eq!(segment_count(59_999), 1);
        assert_eq!(segment_count(60_000), 1);
        assert_eq!(segment_count(60_001), 2);
        assert_eq!(segment_count(125_000), 3);
        assert_eq!(
            segment_count(u64::MAX),
            MAX_SEGMENTS,
            "异常时长不得超过分段上限"
        );
    }

    #[test]
    fn long_multibyte_pages_and_odd_ids_do_not_panic() {
        // 50 KiB 之后落在多字节字符中间时不能按字节硬切。
        let mut html = String::from("window.__NUXT__=");
        html.push_str(&"中".repeat(17_100));
        assert_eq!(mgtv_duration_sec(&html), None);
        // 限长内的时钟仍能读出。
        let mut html = String::from("window.__NUXT__=");
        html.push_str(&"中".repeat(100));
        html.push_str(" 01:02:03 ");
        html.push_str(&"中".repeat(20_000));
        assert_eq!(mgtv_duration_sec(&html), Some(3723));
        // 非 ASCII/超长时钟不 panic。
        assert_eq!(
            mgtv_duration_sec("window.__NUXT__=9999999999999999999:00:00"),
            None
        );
        assert!(iqiyi_segment_url("中文", 1).is_none());
    }

    #[test]
    fn qq_vids_come_from_query_then_path() {
        assert_eq!(
            qq_vid("https://v.qq.com/x/cover/a/b.html?vid=abc123").as_deref(),
            Some("abc123")
        );
        assert_eq!(
            qq_vid("https://v.qq.com/x/cover/a/b.html").as_deref(),
            Some("b")
        );
        assert_eq!(
            qq_segment_url("abc", 2),
            "https://dm.video.qq.com/barrage/segment/abc/t/v1/60000/120000"
        );
    }

    #[test]
    fn youku_vids_support_path_query_and_show_pages() {
        assert_eq!(
            youku_vid("https://v.youku.com/v_show/id_XNTE5NjUxNjUyOA==.html").as_deref(),
            Some("XNTE5NjUxNjUyOA==")
        );
        assert_eq!(
            youku_vid("https://v.youku.com/video?vid=XNjQ4MTIwOTE2NA%3D%3D").as_deref(),
            Some("XNjQ4MTIwOTE2NA==")
        );
        assert_eq!(
            youku_show_id("https://v.youku.com/v_show/id_X.html?s=abc").as_deref(),
            Some("abc")
        );
    }

    #[test]
    fn youku_request_is_compact_and_signed() {
        let (url, body) = youku_segment_request("vid", 0, "token", "guid", 1_700_000_000_000);
        let data = body.strip_prefix("data=").unwrap();
        assert!(data.starts_with("%7B%22ctime%22%3A1700000000000"));
        let decoded = urlencoding::decode(data).unwrap();
        assert!(!decoded.contains(' '));
        assert!(decoded.contains("\"guid\":\"guid\""));
        assert!(url.contains("t=1700000000000"));
        assert!(url.contains("sign="));
        assert_eq!(md5_hex("abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(iqiyi_token("12345678", 1), {
            let digest = md5_hex("12345678_60_1cbzuw1259a");
            digest[digest.len() - 8..].to_owned()
        });
        assert_eq!(
            iqiyi_segment_url("12345678", 1).unwrap(),
            format!(
                "https://cmts.iqiyi.com/bullet/56/78/12345678_60_1_{}.br",
                iqiyi_token("12345678", 1)
            )
        );
    }

    #[test]
    fn mgtv_ids_and_cdn_bases_match_tv() {
        assert_eq!(
            mgtv_ids("https://www.mgtv.com/b/336727/8087768.html"),
            Some(("336727".to_owned(), "8087768".to_owned()))
        );
        let bases = mgtv_cdn_bases(
            r#"{"status":0,"data":{"cdn_list":"a.example/,http://b.example","cdn_version":"v1"}}"#,
        );
        assert_eq!(
            bases,
            ["https://a.example/v1", "http://b.example/v1"]
                .into_iter()
                .filter(|base| base.starts_with("https://"))
                .collect::<Vec<_>>()
        );
        assert!(mgtv_cdn_bases(r#"{"status":1,"data":{}}"#).is_empty());
        assert_eq!(
            mgtv_duration_sec(r#"<script>window.__NUXT__={"x": "01:02:03"}</script>"#),
            Some(3723)
        );
        assert_eq!(mgtv_duration_sec(r#""duration":"45 min""#), Some(45));
    }
}
