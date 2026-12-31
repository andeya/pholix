//! 原生宿主的分段抓取（`fetchBytes` 与解析链路）。

use crate::DanmakuError;

use std::collections::BTreeMap;

use pholix_net::http::{HttpClient, HttpResponse, Request};

use crate::{Entry, MAX_RESPONSE_BYTES, parser, source};

/// 按 URL 识别平台并抓取全部弹幕；不支持的平台返回错误。
///
/// `duration_ms` 为已知时长，0 表示由平台接口解析。
///
/// # Errors
/// URL 不属于任何平台、接口失败、响应超限或载荷格式非法。
pub fn fetch(url: &str, duration_ms: u64, client: &HttpClient) -> Result<Vec<Entry>, DanmakuError> {
    match source::Source::for_url(url) {
        Some(source::Source::Bili) => fetch_bili(url, client),
        Some(source::Source::Qq) => fetch_qq(url, duration_ms, client),
        Some(source::Source::Youku) => fetch_youku(url, duration_ms, client),
        Some(source::Source::Mgtv) => fetch_mgtv(url, duration_ms, client),
        Some(source::Source::Iqiyi) => fetch_iqiyi(url, duration_ms, client),
        None => Err(DanmakuError::new("unsupported danmaku source")),
    }
}

fn fetch_bili(url: &str, client: &HttpClient) -> Result<Vec<Entry>, DanmakuError> {
    let headers = headers_for(source::Source::Bili);
    let page = get_text(client, url, &headers)?;
    let cid = crate::cid_from_html(&page).ok_or_else(|| DanmakuError::new("B 站页面没有 cid"))?;
    let xml = get_text(client, &crate::comment_url(&cid), &headers)?;
    crate::parse_bili(&xml).map_err(DanmakuError::from_display)
}

fn fetch_qq(url: &str, duration_ms: u64, client: &HttpClient) -> Result<Vec<Entry>, DanmakuError> {
    let headers = headers_for(source::Source::Qq);
    let vid =
        source::qq_vid(url).ok_or_else(|| format!("Cannot extract vid from QQ URL: {url}"))?;
    let duration_ms = if duration_ms > 0 {
        duration_ms
    } else {
        let info = get_text(client, &source::qq_info_url(&vid), &headers)?;
        let seconds = source::field_digits(&info, "\"duration\"")
            .and_then(|digits| digits.parse::<u64>().ok())
            .filter(|seconds| *seconds > 0)
            .ok_or_else(|| DanmakuError::new("Cannot extract duration from QQ info response"))?;
        seconds * 1000
    };
    let mut entries = Vec::new();
    for number in 1..=source::segment_count(duration_ms) {
        let body = get_bytes(client, &source::qq_segment_url(&vid, number), &headers)?;
        entries.extend(parser::parse_qq(&body)?);
    }
    sort(&mut entries);
    Ok(entries)
}

fn fetch_youku(
    url: &str,
    duration_ms: u64,
    client: &HttpClient,
) -> Result<Vec<Entry>, DanmakuError> {
    let headers = headers_for(source::Source::Youku);
    let content = if source::youku_show_id(url).is_some() {
        get_text(client, url, &headers)?
    } else {
        url.to_owned()
    };
    let vid = source::youku_vid(&content)
        .ok_or_else(|| format!("Cannot extract vid from Youku URL: {url}"))?;
    let duration_sec = if duration_ms > 0 {
        duration_ms as f64 / 1000.0
    } else {
        let info = get_text(client, &source::youku_info_url(&vid), &headers)?;
        json_float(&info, "duration")
            .filter(|seconds| *seconds > 0.0)
            .ok_or_else(|| DanmakuError::new("Cannot parse duration from Youku OpenAPI response"))?
    };
    let (token, cookie) = youku_token(client)?;
    let guid = youku_guid(client);
    let count = ((duration_sec / 60.0).ceil().max(1.0) as u32).min(source::MAX_SEGMENTS);
    let mut entries = Vec::new();
    for number in 1..=count {
        let timestamp = now_ms();
        let (request_url, body) =
            source::youku_segment_request(&vid, number - 1, &token, &guid, timestamp);
        let mut headers = BTreeMap::new();
        headers.insert("User-Agent".to_owned(), crate::USER_AGENT.to_owned());
        headers.insert("Referer".to_owned(), "https://v.youku.com".to_owned());
        headers.insert(
            "Content-Type".to_owned(),
            "application/x-www-form-urlencoded".to_owned(),
        );
        headers.insert("Cookie".to_owned(), cookie.clone());
        let response = post(client, &request_url, &headers, body)?;
        entries.extend(parser::parse_youku(&response)?);
    }
    sort(&mut entries);
    Ok(entries)
}

fn fetch_mgtv(
    url: &str,
    duration_ms: u64,
    client: &HttpClient,
) -> Result<Vec<Entry>, DanmakuError> {
    let headers = headers_for(source::Source::Mgtv);
    let (cid, vid) = source::mgtv_ids(url).ok_or_else(|| format!("Not an MGTV URL: {url}"))?;
    let duration_ms = if duration_ms > 0 {
        duration_ms
    } else {
        let page = get_text(client, url, &headers)?;
        let seconds = source::mgtv_duration_sec(&page)
            .filter(|seconds| *seconds > 0)
            .ok_or_else(|| format!("Cannot extract duration from MGTV page: {url}"))?;
        seconds * 1000
    };
    let bases = get_text(client, &source::mgtv_cdn_info_url(&vid, &cid), &headers)
        .map(|json| source::mgtv_cdn_bases(&json))
        .unwrap_or_default();
    let mut entries = Vec::new();
    for number in 1..=source::segment_count(duration_ms) {
        let urls: Vec<String> = if bases.is_empty() {
            vec![source::mgtv_fallback_segment_url(&vid, &cid, number)]
        } else {
            bases
                .iter()
                .map(|base| source::mgtv_segment_url(base, number))
                .collect()
        };
        let mut failure: Option<DanmakuError> = None;
        let mut loaded = None;
        for segment_url in urls {
            match get_bytes(client, &segment_url, &headers)
                .and_then(|body| parser::parse_mgtv(&body))
            {
                Ok(segment) => {
                    loaded = Some(segment);
                    break;
                }
                Err(error) => failure = Some(error),
            }
        }
        let segment = loaded
            .ok_or_else(|| failure.unwrap_or_else(|| DanmakuError::new("No MGTV danmaku URL")))?;
        entries.extend(segment);
    }
    sort(&mut entries);
    Ok(entries)
}

fn fetch_iqiyi(
    url: &str,
    duration_ms: u64,
    client: &HttpClient,
) -> Result<Vec<Entry>, DanmakuError> {
    let headers = headers_for(source::Source::Iqiyi);
    let page_url = if url.contains("mesh.if.iqiyi.com") {
        let json = get_text(client, url, &headers)?;
        json_string(&json, "pageurl_iqiyi_pc")
            .filter(|link| !link.is_empty())
            .ok_or_else(|| format!("Cannot resolve mesh.if.iqiyi.com URL: {url}"))?
    } else {
        url.to_owned()
    };
    let mut accel_headers = BTreeMap::new();
    accel_headers.insert("Origin".to_owned(), "https://www.iqiyi.com".to_owned());
    accel_headers.insert("Referer".to_owned(), page_url);
    accel_headers.insert("User-Agent".to_owned(), crate::USER_AGENT.to_owned());
    let javascript = get_text(client, source::IQIYI_ACCEL_URL, &accel_headers)?;
    let tvid = source::iqiyi_tvid(&javascript)
        .ok_or_else(|| DanmakuError::new("Cannot extract tvid from iQIYI accelerator.js"))?;
    let duration_ms = if duration_ms > 0 {
        duration_ms
    } else {
        let seconds = source::iqiyi_duration_sec(&javascript)
            .filter(|seconds| *seconds > 0)
            .ok_or_else(|| {
                DanmakuError::new("Cannot extract duration from iQIYI accelerator.js")
            })?;
        seconds * 1000
    };
    let mut entries = Vec::new();
    for number in 1..=source::segment_count(duration_ms) {
        let segment_url = source::iqiyi_segment_url(&tvid, number)
            .ok_or_else(|| DanmakuError::new("Cannot build iQIYI segment URL"))?;
        let body = get_bytes(client, &segment_url, &headers)?;
        let decoded = brotli_or_text(&body)?;
        entries.extend(parser::parse_iqiyi(&decoded)?);
    }
    sort(&mut entries);
    Ok(entries)
}

fn youku_guid(client: &HttpClient) -> String {
    let headers = BTreeMap::from([("User-Agent".to_owned(), crate::USER_AGENT.to_owned())]);
    request(client, "https://log.mmstat.com/eg.js", &headers, None)
        .ok()
        .and_then(|response| {
            response
                .header("etag")
                .map(|etag| etag.trim_matches('"').to_owned())
        })
        .filter(|guid| !guid.is_empty())
        .unwrap_or_else(|| source::YOUKU_GUID.to_owned())
}

fn youku_token(client: &HttpClient) -> Result<(String, String), DanmakuError> {
    let headers = BTreeMap::from([("User-Agent".to_owned(), crate::USER_AGENT.to_owned())]);
    let response = request(client, source::YOUKU_TOKEN_URL, &headers, None)?;
    let full = set_cookie(&response, "_m_h5_tk")
        .ok_or_else(|| DanmakuError::new("Cannot obtain _m_h5_tk cookie from Youku"))?;
    let sign = full.split('_').next().unwrap_or(&full).to_owned();
    let enc = set_cookie(&response, "_m_h5_tk_enc").unwrap_or_default();
    Ok((sign, format!("_m_h5_tk={full};_m_h5_tk_enc={enc}")))
}

fn set_cookie(response: &HttpResponse, name: &str) -> Option<String> {
    response.headers.iter().find_map(|(header, values)| {
        header.eq_ignore_ascii_case("set-cookie").then(|| {
            values.iter().find_map(|value| {
                let pair = value.split(';').next()?;
                let (cookie_name, cookie_value) = pair.split_once('=')?;
                (cookie_name.trim() == name).then(|| cookie_value.trim().to_owned())
            })
        })?
    })
}

fn headers_for(source: source::Source) -> BTreeMap<String, String> {
    let (origin, referer) = match source {
        source::Source::Bili => ("https://www.bilibili.com", "https://www.bilibili.com/"),
        source::Source::Qq => ("https://v.qq.com", "https://v.qq.com/"),
        source::Source::Youku => ("https://v.youku.com", "https://v.youku.com/"),
        source::Source::Mgtv => ("https://www.mgtv.com", "https://www.mgtv.com/"),
        source::Source::Iqiyi => ("https://www.iqiyi.com", "https://www.iqiyi.com/"),
    };
    BTreeMap::from([
        ("Origin".to_owned(), origin.to_owned()),
        ("Referer".to_owned(), referer.to_owned()),
        ("User-Agent".to_owned(), crate::USER_AGENT.to_owned()),
    ])
}

fn get_text(
    client: &HttpClient,
    url: &str,
    headers: &BTreeMap<String, String>,
) -> Result<String, DanmakuError> {
    let response = request(client, url, headers, None)?;
    Ok(response.text())
}

fn get_bytes(
    client: &HttpClient,
    url: &str,
    headers: &BTreeMap<String, String>,
) -> Result<Vec<u8>, DanmakuError> {
    let response = request(client, url, headers, None)?;
    Ok(response.body)
}

fn post(
    client: &HttpClient,
    url: &str,
    headers: &BTreeMap<String, String>,
    body: String,
) -> Result<String, DanmakuError> {
    let response = request(client, url, headers, Some(body))?;
    Ok(response.text())
}

fn request(
    client: &HttpClient,
    url: &str,
    headers: &BTreeMap<String, String>,
    body: Option<String>,
) -> Result<HttpResponse, DanmakuError> {
    let mut request = Request::new(url);
    request.options.headers = headers.clone();
    if let Some(body) = body {
        request.options.method = "POST".to_owned();
        request.options.body = Some(body);
    }
    let response = client
        .execute(&request)
        .map_err(|error| error.to_string())?;
    if !response.is_success() {
        return Err(DanmakuError::new(format!(
            "HTTP {} for {url}",
            response.status
        )));
    }
    if response.body.len() > MAX_RESPONSE_BYTES {
        return Err(DanmakuError::new(format!(
            "Danmaku response exceeds limit for {url}"
        )));
    }
    Ok(response)
}

fn json_float(text: &str, key: &str) -> Option<f64> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    match value.get(key)? {
        serde_json::Value::Number(number) => number.as_f64(),
        serde_json::Value::String(text) => text.parse().ok(),
        _ => None,
    }
}

fn json_string(text: &str, key: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    value.get("data")?.get(key)?.as_str().map(str::to_owned)
}

fn brotli_or_text(bytes: &[u8]) -> Result<Vec<u8>, DanmakuError> {
    if bytes.first() == Some(&b'<') {
        return Ok(bytes.to_vec());
    }
    use std::io::Read as _;
    let mut output = Vec::new();
    brotli::Decompressor::new(bytes, 4096)
        .read_to_end(&mut output)
        .map_err(|error| error.to_string())?;
    Ok(output)
}

fn now_ms() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as u64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_millis() as u64)
    }
}

fn sort(entries: &mut [Entry]) {
    entries.sort_by(|left, right| left.time.total_cmp(&right.time));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言失败即失败")]

    use super::*;
    use pholix_net::http::HttpResponse;

    #[test]
    fn set_cookie_reads_the_first_pair() {
        let response = HttpResponse {
            status: 200,
            url: String::new(),
            headers: BTreeMap::from([(
                "set-cookie".to_owned(),
                vec!["_m_h5_tk=abc_123; Path=/; Domain=.youku.com".to_owned()],
            )]),
            body: Vec::new(),
        };
        assert_eq!(
            set_cookie(&response, "_m_h5_tk").as_deref(),
            Some("abc_123")
        );
        assert_eq!(set_cookie(&response, "_m_h5_tk_enc"), None);
    }

    #[test]
    fn duration_and_page_helpers_parse_platform_json() {
        assert_eq!(
            json_float(r#"{"duration":"1234.5"}"#, "duration"),
            Some(1234.5)
        );
        assert_eq!(
            json_string(
                r#"{"data":{"pageurl_iqiyi_pc":"https://x"}}"#,
                "pageurl_iqiyi_pc"
            )
            .as_deref(),
            Some("https://x")
        );
    }
}
