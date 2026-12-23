//! 无插件站点的 HTTP 协议（TV `SiteApi` 的 `type != 3` 分支）。
//!
//! 这里只构造请求并回读原始载荷；XML（type 0）站点就地解析成 `Result`，
//! 图片相对地址与嗅探留给调用方。

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use pholix_core::model::Result as VodResult;
use pholix_core::model::Site;
use pholix_net::http::{HttpClient, Request};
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
    let keyword = pholix_core::trans::for_lang(keyword, &site.lang);
    let mut params = vec![
        ("wd".to_owned(), keyword),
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

fn options(site: &Site) -> RequestOptions {
    RequestOptions {
        headers: site.header.clone(),
        ..RequestOptions::default()
    }
}

/// 执行请求并返回正文；非 2xx 也返回正文，交给 JSON 解析报错。
///
/// # Errors
/// 无 api 或网络失败。
pub fn fetch(
    client: &HttpClient,
    query: &Query,
    site: &Site,
) -> std::result::Result<String, SpiderError> {
    fetch_response(client, query, site).map(|response| response.text())
}

/// 执行请求并保留响应（含重定向后的最终 URL）。
///
/// # Errors
/// 无 api 或网络失败。
pub fn fetch_response(
    client: &HttpClient,
    query: &Query,
    site: &Site,
) -> std::result::Result<pholix_net::http::HttpResponse, SpiderError> {
    let request = Request {
        url: query.encoded(),
        options: options(site),
    };
    client
        .execute(&request)
        .map_err(|error| SpiderError::new(error.to_string()))
}

/// 执行请求并解析 TV `Result`。
///
/// # Errors
/// 无 api、网络失败或正文不是 JSON 对象。
pub fn fetch_result(
    client: &HttpClient,
    query: &Query,
    site: &Site,
) -> std::result::Result<VodResult, SpiderError> {
    let response = fetch_response(client, query, site)?;
    let body = response.text();
    let mut result = if site_type(site) == 0 {
        xml_result(&body)?
    } else {
        serde_json::from_str::<VodResult>(&body)
            .map_err(|error| SpiderError::new(error.to_string()))?
    };
    if matches!(site_type(site), 0 | 1) {
        resolve_pics(&mut result, &response.url);
    }
    Ok(result)
}

/// TV `SiteApi.resolvePic`：把相对封面按响应最终 URL 补全，保留 `@Headers=` 等后缀。
pub fn resolve_pics(result: &mut VodResult, base: &str) {
    for vod in &mut result.list {
        vod.vod_pic = resolve_pic(&vod.vod_pic, base);
    }
}

/// 单条封面解析；已带协议或无法解析基准时原样返回。
#[must_use]
pub fn resolve_pic(pic: &str, base: &str) -> String {
    if pic.is_empty() || has_scheme(pic) {
        return pic.to_owned();
    }
    let end = ["@Headers=", "@Cookie=", "@Referer=", "@User-Agent="]
        .iter()
        .filter_map(|marker| pic.find(marker))
        .min()
        .unwrap_or(pic.len());
    if end == 0 {
        return pic.to_owned();
    }
    let Ok(base) = url::Url::parse(base) else {
        return pic.to_owned();
    };
    let Ok(resolved) = base.join(&pic[..end]) else {
        return pic.to_owned();
    };
    format!("{resolved}{}", &pic[end..])
}

/// TV `URI_SCHEME`：`scheme:` 前缀。
fn has_scheme(value: &str) -> bool {
    let Some((scheme, _)) = value.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// TV `SiteApi.fetchPic`：列表没有封面时按 id 批量拉详情补齐。
///
/// 只处理 `type <= 2`；列表首项已有封面、或按站点 `categories` 过滤后
/// 没有 id 时原样返回（无 id 时清空列表，与 TV `result.clear()` 一致）。
///
/// # Errors
/// 详情请求失败或响应无法解析。
pub fn fetch_pic(
    client: &HttpClient,
    site: &Site,
    mut result: VodResult,
) -> std::result::Result<VodResult, SpiderError> {
    let Some(ids) = pic_ids(site, &result) else {
        return Ok(result);
    };
    if ids.is_empty() {
        result.list.clear();
        return Ok(result);
    }
    let query = detail_query(site, &ids)?;
    result.list = fetch_result(client, &query, site)?.list;
    Ok(result)
}

/// `fetch_pic` 需要补封面的 id；`None` 表示无需请求。
fn pic_ids(site: &Site, result: &VodResult) -> Option<String> {
    if site_type(site) > 2
        || result.list.is_empty()
        || !result.list[0].vod_pic.is_empty()
        || !result.list.iter().any(|vod| vod.vod_pic.is_empty())
    {
        return None;
    }
    let ids: Vec<&str> = result
        .list
        .iter()
        .filter(|vod| site.categories.is_empty() || site.categories.contains(&vod.type_name))
        .map(|vod| vod.vod_id.as_str())
        .filter(|id| !id.is_empty())
        .collect();
    Some(ids.join(","))
}

/// 解析 TV `type = 0` 的 XML 结果（`Persister` 的 `rss` 结构）。
///
/// `<class><ty id>名称</ty></class>` 变成分类；`<list><video>` 的字段名与
/// TV `Vod` 的 `@Element` 一致；`<dl><dd flag>` 合并成 `$$$` 分隔的
/// `vod_play_from`/`vod_play_url`，交给 `pholix-core` 的剧集解析。
///
/// # Errors
/// XML 语法错误。
pub fn xml_result(body: &str) -> std::result::Result<VodResult, SpiderError> {
    use quick_xml::Reader;
    use quick_xml::events::Event;

    let mut reader = Reader::from_str(body);
    reader.config_mut().trim_text(true);
    let mut result = VodResult::default();
    let mut in_class = false;
    let mut vod: Option<pholix_core::model::Vod> = None;
    let mut category: Option<pholix_core::model::Category> = None;
    let mut field: Option<String> = None;
    let mut flags: Vec<(String, String)> = Vec::new();
    let mut flag: Option<(String, String)> = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) => {
                let name = String::from_utf8_lossy(tag.name().as_ref()).into_owned();
                match name.as_str() {
                    "class" => in_class = true,
                    "ty" if in_class => {
                        category = Some(pholix_core::model::Category {
                            type_id: attribute(&tag, "id"),
                            ..pholix_core::model::Category::default()
                        });
                    }
                    "video" => {
                        vod = Some(pholix_core::model::Vod::default());
                        flags.clear();
                    }
                    "dd" if vod.is_some() => {
                        flag = Some((attribute(&tag, "flag"), String::new()));
                    }
                    _ if vod.is_some() => field = Some(name),
                    _ => {}
                }
            }
            Ok(Event::Empty(tag)) => {
                if vod.is_some() && tag.name().as_ref() == b"dd" {
                    flags.push((attribute(&tag, "flag"), String::new()));
                }
            }
            Ok(Event::Text(text)) => {
                let value = text
                    .unescape()
                    .map_or_else(|_| String::new(), |text| text.into_owned());
                if let Some(category) = category.as_mut() {
                    category.type_name.push_str(&value);
                } else if let Some((_, urls)) = flag.as_mut() {
                    urls.push_str(&value);
                } else if let (Some(vod), Some(field)) = (vod.as_mut(), field.as_deref()) {
                    apply_field(vod, field, value);
                }
            }
            Ok(Event::End(tag)) => {
                let name = String::from_utf8_lossy(tag.name().as_ref()).into_owned();
                match name.as_str() {
                    "class" => in_class = false,
                    "ty" => result.categories.extend(category.take()),
                    "dd" => flags.extend(flag.take()),
                    "video" => {
                        if let Some(mut vod) = vod.take() {
                            vod.vod_play_from = flags
                                .iter()
                                .map(|(flag, _)| flag.as_str())
                                .collect::<Vec<_>>()
                                .join("$$$");
                            vod.vod_play_url = flags
                                .iter()
                                .map(|(_, urls)| urls.as_str())
                                .collect::<Vec<_>>()
                                .join("$$$");
                            result.list.push(vod);
                        }
                    }
                    _ => field = None,
                }
            }
            Ok(Event::Eof) => break,
            Err(error) => return Err(SpiderError::new(error.to_string())),
            _ => {}
        }
    }
    Ok(result)
}

fn attribute(tag: &quick_xml::events::BytesStart<'_>, key: &str) -> String {
    tag.attributes()
        .flatten()
        .find(|attribute| attribute.key.as_ref() == key.as_bytes())
        .map(|attribute| String::from_utf8_lossy(&attribute.value).trim().to_owned())
        .unwrap_or_default()
}

fn apply_field(vod: &mut pholix_core::model::Vod, field: &str, value: String) {
    let mut value = value;
    value = value.trim().to_owned();
    match field {
        "id" => vod.vod_id = value,
        "name" => vod.vod_name = value,
        "type" => vod.type_name = value,
        "pic" => vod.vod_pic = value,
        "note" => vod.vod_remarks = value,
        "year" => vod.vod_year = value,
        "area" => vod.vod_area = value,
        "director" => vod.vod_director = value,
        "actor" => vod.vod_actor = value,
        "des" => vod.vod_content = value,
        _ => {}
    }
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
    fn search_converts_keyword_for_the_site_language() {
        let mut traditional = site(1);
        traditional.lang = "zh-tw".to_owned();
        let q = search_query(&traditional, "汉字转换", false, "1").unwrap();
        assert_eq!(q.params[0], ("wd".to_owned(), "漢字轉換".to_owned()));

        let mut simplified = site(1);
        simplified.lang = "zh-cn".to_owned();
        let q = search_query(&simplified, "漢字轉換", false, "1").unwrap();
        assert_eq!(q.params[0], ("wd".to_owned(), "汉字转换".to_owned()));

        let q = search_query(&site(1), "漢字", false, "1").unwrap();
        assert_eq!(q.params[0], ("wd".to_owned(), "汉字".to_owned()));
    }

    #[test]
    fn spider_sites_are_rejected_without_a_runtime() {
        assert!(home_query(&site(3)).is_err());
        assert!(detail_query(&site(3), "1").is_err());
    }

    #[test]
    fn relative_covers_resolve_against_the_response_url() {
        let base = "https://v.example.com/api/list?ac=detail";
        assert_eq!(
            resolve_pic("img/a.jpg", base),
            "https://v.example.com/api/img/a.jpg"
        );
        assert_eq!(
            resolve_pic("/img/a.jpg@Referer=https://r.example/", base),
            "https://v.example.com/img/a.jpg@Referer=https://r.example/"
        );
        assert_eq!(
            resolve_pic("//cdn.example.com/a.jpg", base),
            "https://cdn.example.com/a.jpg"
        );
        assert_eq!(
            resolve_pic("https://cdn.example.com/a.jpg", base),
            "https://cdn.example.com/a.jpg"
        );
        assert_eq!(resolve_pic("@Headers=x", base), "@Headers=x");
        assert_eq!(resolve_pic("img/a.jpg", "not a url"), "img/a.jpg");
    }

    #[test]
    fn fetch_pic_only_targets_lists_without_covers() {
        let mut plain_site = site(1);
        let mut result = VodResult {
            list: vec![pholix_core::model::Vod {
                vod_id: "1".to_owned(),
                vod_pic: String::new(),
                type_name: "电影".to_owned(),
                ..pholix_core::model::Vod::default()
            }],
            ..VodResult::default()
        };
        assert_eq!(pic_ids(&plain_site, &result).as_deref(), Some("1"));
        result.list[0].vod_pic = "https://p".to_owned();
        assert!(pic_ids(&plain_site, &result).is_none());

        result.list[0].vod_pic.clear();
        plain_site.categories = vec!["剧集".to_owned()];
        assert_eq!(pic_ids(&plain_site, &result).as_deref(), Some(""));
        assert!(pic_ids(&site(3), &result).is_none());
    }

    #[test]
    fn xml_result_maps_class_videos_and_play_flags() {
        let xml = r#"<?xml version="1.0"?>
        <rss><class><ty id="1">电影</ty><ty id="2">剧集</ty></class>
        <list><video><id>42</id><name>测试</name><type>动作</type><pic>https://pic/1.jpg</pic><note>HD</note><des>简介</des>
        <dl><dd flag="线路A">第1集$https://v/1.m3u8#第2集$https://v/2.m3u8</dd><dd flag="线路B">第1集$https://b/1.m3u8</dd></dl>
        </video></list></rss>"#;
        let result = xml_result(xml).unwrap();
        assert_eq!(result.categories.len(), 2);
        assert_eq!(result.categories[0].type_id, "1");
        assert_eq!(result.categories[0].type_name, "电影");
        assert_eq!(result.list.len(), 1);
        let vod = &result.list[0];
        assert_eq!(vod.vod_id, "42");
        assert_eq!(vod.vod_name, "测试");
        assert_eq!(vod.vod_remarks, "HD");
        assert_eq!(vod.vod_play_from, "线路A$$$线路B");
        assert!(vod.vod_play_url.starts_with("第1集$https://v/1.m3u8#"));
    }
}
