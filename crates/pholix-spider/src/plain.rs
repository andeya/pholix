//! 无插件站点的 HTTP 协议（TV `SiteApi` 的 `type != 3` 分支）。
//!
//! 这里只构造请求并回读原始 JSON；图片相对地址、XML 站点与嗅探留给调用方。

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
#[cfg(not(target_arch = "wasm32"))]
use pholix_core::model::Result as VodResult;
use pholix_core::model::Site;
#[cfg(not(target_arch = "wasm32"))]
use pholix_net::http::{HttpClient, Request};
#[cfg(not(target_arch = "wasm32"))]
use pholix_net::options::RequestOptions;

use crate::SpiderError;

/// 一次请求的 URL 与参数；参数按 TV `ArrayMap` 的顺序拼接。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub url: String,
    pub params: Vec<(String, String)>,
}

impl Query {
    /// 追加参数并编码；保留 URL 已有查询串。
    #[must_use]
    pub fn encoded(&self) -> String {
        if self.params.is_empty() {
            return self.url.clone();
        }
        let separator = if self.url.contains('?') { '&' } else { '?' };
        let query = self
            .params
            .iter()
            .map(|(key, value)| format!("{}={}", encode(key), encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        format!("{}{separator}{query}", self.url)
    }
}

/// TV `OkHttp` 的查询编码子集：RFC 3986，空格编码成 `%20`。
#[must_use]
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(char::from(byte));
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// 站点在 `type` 未声明时的默认值，与 TV `Site.getType()` 一致。
#[must_use]
pub fn site_type(site: &Site) -> i32 {
    site.kind.unwrap_or(0)
}

/// 是否为插件站点；本模块不处理。
#[must_use]
pub fn is_spider(site: &Site) -> bool {
    site_type(site) == 3
}

fn base(site: &Site) -> std::result::Result<&str, SpiderError> {
    let api = site.api.as_str();
    if api.is_empty() {
        return Err(SpiderError::new("site has no api"));
    }
    Ok(api)
}

fn type4_body(json: &str) -> String {
    URL_SAFE_NO_PAD.encode(json)
}

/// `homeContent` 请求。
///
/// # Errors
/// 插件站点或缺少 api。
pub fn home_query(site: &Site) -> std::result::Result<Query, SpiderError> {
    if is_spider(site) {
        return Err(SpiderError::new("spider sites are handled by a runtime"));
    }
    let mut url = base(site)?;
    let mut params = Vec::new();
    if site_type(site) == 4 {
        params.push(("filter".to_owned(), "true".to_owned()));
        if site.ext.starts_with("http") {
            url = &site.ext;
        }
    }
    Ok(Query {
        url: url.to_owned(),
        params,
    })
}

/// `categoryContent` 请求。
///
/// # Errors
/// 插件站点或缺少 api。
pub fn category_query(
    site: &Site,
    tid: &str,
    page: &str,
    extend: &BTreeMap<String, String>,
) -> std::result::Result<Query, SpiderError> {
    if is_spider(site) {
        return Err(SpiderError::new("spider sites are handled by a runtime"));
    }
    let mut params = Vec::new();
    let kind = site_type(site);
    if kind == 1 && !extend.is_empty() {
        let json =
            serde_json::to_string(extend).map_err(|error| SpiderError::new(error.to_string()))?;
        params.push(("f".to_owned(), json));
    } else if kind == 4 {
        let json =
            serde_json::to_string(extend).map_err(|error| SpiderError::new(error.to_string()))?;
        params.push(("ext".to_owned(), type4_body(&json)));
    }
    params.push(("ac".to_owned(), "detail".to_owned()));
    params.push(("t".to_owned(), tid.to_owned()));
    params.push(("pg".to_owned(), page.to_owned()));
    Ok(Query {
        url: base(site)?.to_owned(),
        params,
    })
}

/// `detailContent` 请求。
///
/// # Errors
/// 插件站点或缺少 api。
pub fn detail_query(site: &Site, id: &str) -> std::result::Result<Query, SpiderError> {
    if is_spider(site) {
        return Err(SpiderError::new("spider sites are handled by a runtime"));
    }
    Ok(Query {
        url: base(site)?.to_owned(),
        params: vec![
            ("ac".to_owned(), "detail".to_owned()),
            ("ids".to_owned(), id.to_owned()),
        ],
    })
}

/// `searchContent` 请求；`page == "1"` 时不发 `pg`，与 TV 一致。
///
/// # Errors
/// 插件站点或缺少 api。
pub fn search_query(
    site: &Site,
    keyword: &str,
    quick: bool,
    page: &str,
) -> std::result::Result<Query, SpiderError> {
    if is_spider(site) {
        return Err(SpiderError::new("spider sites are handled by a runtime"));
    }
    let mut params = vec![
        ("wd".to_owned(), keyword.to_owned()),
        ("quick".to_owned(), quick.to_string()),
        ("extend".to_owned(), String::new()),
    ];
    if page != "1" {
        params.push(("pg".to_owned(), page.to_owned()));
    }
    Ok(Query {
        url: base(site)?.to_owned(),
        params,
    })
}

/// `playerContent` 请求；只有 type 4 走 JSON API，其余站点直接播剧集地址。
///
/// # Errors
/// 插件站点只由运行时处理。
pub fn player_query(
    site: &Site,
    flag: &str,
    id: &str,
) -> std::result::Result<Option<Query>, SpiderError> {
    if is_spider(site) {
        return Err(SpiderError::new("spider sites are handled by a runtime"));
    }
    if site_type(site) != 4 {
        return Ok(None);
    }
    Ok(Some(Query {
        url: base(site)?.to_owned(),
        params: vec![
            ("play".to_owned(), id.to_owned()),
            ("flag".to_owned(), flag.to_owned()),
        ],
    }))
}

#[cfg(not(target_arch = "wasm32"))]
fn options(site: &Site) -> RequestOptions {
    RequestOptions {
        headers: site.header.clone(),
        ..RequestOptions::default()
    }
}

/// 执行请求并返回正文；非 2xx 也返回正文，交给 JSON 解析报错。
#[cfg(not(target_arch = "wasm32"))]
///
/// # Errors
/// 无 api 或网络失败。
pub fn fetch(
    client: &HttpClient,
    query: &Query,
    site: &Site,
) -> std::result::Result<String, SpiderError> {
    let request = Request {
        url: query.encoded(),
        options: options(site),
    };
    client
        .execute(&request)
        .map(|response| response.text())
        .map_err(|error| SpiderError::new(error.to_string()))
}

/// 执行请求并解析 TV `Result`。
#[cfg(not(target_arch = "wasm32"))]
///
/// # Errors
/// 无 api、网络失败或正文不是 JSON 对象。
pub fn fetch_result(
    client: &HttpClient,
    query: &Query,
    site: &Site,
) -> std::result::Result<VodResult, SpiderError> {
    let body = fetch(client, query, site)?;
    serde_json::from_str::<VodResult>(&body).map_err(|error| SpiderError::new(error.to_string()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn site(kind: i32) -> Site {
        Site {
            kind: Some(kind),
            api: "https://example.com/api.php".to_owned(),
            ext: String::new(),
            ..Site::default()
        }
    }

    #[test]
    fn player_query_only_targets_type4() {
        let query = player_query(&site(4), "线路A", "https://a/1")
            .unwrap()
            .unwrap();
        assert_eq!(
            query.params[0],
            ("play".to_owned(), "https://a/1".to_owned())
        );
        assert_eq!(query.params[1].0, "flag");
        assert!(player_query(&site(0), "f", "id").unwrap().is_none());
        assert!(player_query(&site(3), "f", "id").is_err());
    }

    #[test]
    fn encoding_is_rfc3986() {
        assert_eq!(encode("中 文&x=1"), "%E4%B8%AD%20%E6%96%87%26x%3D1");
        assert_eq!(encode("a-z_~.0"), "a-z_~.0");
    }

    #[test]
    fn encoded_keeps_existing_query() {
        let query = Query {
            url: "https://a/api?x=1".to_owned(),
            params: vec![("k".to_owned(), "v v".to_owned())],
        };
        assert_eq!(query.encoded(), "https://a/api?x=1&k=v%20v");
    }

    #[test]
    fn filter_sites_send_f_only_for_type1() {
        let mut extend = BTreeMap::new();
        extend.insert("area".to_owned(), "大陆".to_owned());
        let q = category_query(&site(1), "1", "2", &extend).unwrap();
        assert_eq!(q.params[0].0, "f");
        assert!(q.params[0].1.contains("大陆"));
        assert_eq!(q.params[1], ("ac".to_owned(), "detail".to_owned()));

        let q = category_query(&site(4), "1", "2", &extend).unwrap();
        assert_eq!(q.params[0].0, "ext");
        assert_eq!(q.params[0].1, type4_body(r#"{"area":"大陆"}"#));
    }

    #[test]
    fn search_omits_page_one() {
        let q = search_query(&site(1), "关键词", false, "1").unwrap();
        assert!(q.params.iter().all(|(key, _)| key != "pg"));
        let q = search_query(&site(1), "关键词", true, "3").unwrap();
        assert_eq!(q.params.last().unwrap(), &("pg".to_owned(), "3".to_owned()));
        assert_eq!(q.params[1], ("quick".to_owned(), "true".to_owned()));
    }

    #[test]
    fn spider_sites_are_rejected_without_a_runtime() {
        assert!(home_query(&site(3)).is_err());
        assert!(detail_query(&site(3), "1").is_err());
    }
}
