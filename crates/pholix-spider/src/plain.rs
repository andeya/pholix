//! 无插件站点的 HTTP 协议（`type != 3` 分支）。
//!
//! 这里只构造请求并回读原始载荷；XML（type 0）站点就地解析成 `Result`，
//! 图片相对地址与嗅探留给调用方。

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE;
use pholix_core::model::Result as VodResult;
use pholix_core::model::Site;
use pholix_net::http::{HttpClient, Request};
use pholix_net::options::{RequestOptions, form_encode};

use crate::SpiderError;

/// 一次请求的 URL 与参数；参数按插入顺序拼接。
///
/// `form` 为真时走长 `ext` 分支：参数改为
/// `application/x-www-form-urlencoded` POST 正文，不再拼到 URL。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub url: String,
    pub params: Vec<(String, String)>,
    pub form: bool,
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

/// 查询编码子集：RFC 3986，空格编码成 `%20`。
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

/// 站点在 `type` 未声明时的默认值，保持一致。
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
    URL_SAFE.encode(json)
}

/// `ext` 非空时写入 `extend` 参数，已有则原位覆盖。
fn apply_extend(site: &Site, params: &mut Vec<(String, String)>) {
    if site.ext.is_empty() {
        return;
    }
    if let Some(entry) = params.iter_mut().find(|(key, _)| key == "extend") {
        entry.1.clone_from(&site.ext);
    } else {
        params.push(("extend".to_owned(), site.ext.clone()));
    }
}

/// `ext` 超过 1000 个 UTF-16 单元时改用表单 POST。
fn long_ext(site: &Site) -> bool {
    site.ext.encode_utf16().count() > 1000
}

/// type 4 首页的 `ext` 是 http 地址时抓取正文替换 `ext`。
///
/// 抓取失败或正文为空时保留原 `ext`。
pub fn fetch_ext(client: &HttpClient, site: &mut Site) {
    if site_type(site) != 4 || !site.ext.starts_with("http") {
        return;
    }
    if let Ok(text) = client.get_text(&site.ext)
        && !text.is_empty()
    {
        site.ext = text;
    }
}

/// `homeContent` 请求。
///
/// # Errors
/// 插件站点或缺少 api。
pub fn home_query(site: &Site) -> std::result::Result<Query, SpiderError> {
    if is_spider(site) {
        return Err(SpiderError::new("spider sites are handled by a runtime"));
    }
    let mut params = Vec::new();
    let mut form = false;
    if site_type(site) == 4 {
        params.push(("filter".to_owned(), "true".to_owned()));
        apply_extend(site, &mut params);
        form = long_ext(site);
    }
    Ok(Query {
        url: base(site)?.to_owned(),
        params,
        form,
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
    apply_extend(site, &mut params);
    Ok(Query {
        url: base(site)?.to_owned(),
        params,
        form: long_ext(site),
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
    let mut params = detail_params(id);
    apply_extend(site, &mut params);
    Ok(Query {
        url: base(site)?.to_owned(),
        params,
        form: long_ext(site),
    })
}

fn detail_params(id: &str) -> Vec<(String, String)> {
    vec![
        ("ac".to_owned(), "detail".to_owned()),
        ("ids".to_owned(), id.to_owned()),
    ]
}

/// `searchContent` 请求；`page == "1"` 时不发 `pg`，保持一致。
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
        ("extend".to_owned(), site.ext.clone()),
    ];
    if page != "1" {
        params.push(("pg".to_owned(), page.to_owned()));
    }
    Ok(Query {
        url: base(site)?.to_owned(),
        params,
        form: long_ext(site),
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
    let mut params = vec![
        ("play".to_owned(), id.to_owned()),
        ("flag".to_owned(), flag.to_owned()),
    ];
    apply_extend(site, &mut params);
    Ok(Some(Query {
        url: base(site)?.to_owned(),
        params,
        form: long_ext(site),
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
    let mut options = options(site);
    let url = if query.form {
        options.method = "POST".to_owned();
        options.body = Some(form_encode(&query.params));
        options
            .headers
            .retain(|name, _| !name.eq_ignore_ascii_case("content-type"));
        options.headers.insert(
            "Content-Type".to_owned(),
            "application/x-www-form-urlencoded".to_owned(),
        );
        query.url.clone()
    } else {
        query.encoded()
    };
    let request = Request { url, options };
    client
        .execute(&request)
        .map_err(|error| SpiderError::new(error.to_string()))
}

/// 执行请求并解析 `Result`。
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
    let mut result = parse_result_body(&body, site_type(site))?;
    if matches!(site_type(site), 0 | 1) {
        resolve_pics(&mut result, &response.url);
    }
    Ok(result)
}

/// 按站点类型解析载荷：type 0 先按 XML 解析，失败再回退 JSON（真实站点常把类型标错）。
///
/// # Errors
/// 两种格式都无法识别时给出带正文片段的错误。
pub fn parse_result_body(body: &str, kind: i32) -> std::result::Result<VodResult, SpiderError> {
    let text = body.trim_start_matches('\u{feff}').trim();
    // 插件在无内容时返回空串（加固壳在其它平台尤其如此）：当作空结果，别当成解析失败。
    if text.is_empty() {
        return Ok(VodResult::default());
    }
    if kind == 0 {
        // 标成 type 0 却返回 JSON 的站点很多：先看首字符，空 XML 结果也回退 JSON。
        if (text.starts_with('{') || text.starts_with('['))
            && let Ok(result) = parse_json_result(text)
        {
            return Ok(result);
        }
        match xml_result(text) {
            Ok(result) if !result.categories.is_empty() || !result.list.is_empty() => {
                return Ok(result);
            }
            Ok(result) => {
                if let Ok(json) = parse_json_result(text) {
                    return Ok(json);
                }
                return Ok(result);
            }
            Err(_) => {
                if let Ok(result) = parse_json_result(text) {
                    return Ok(result);
                }
            }
        }
        return Err(SpiderError::new(format!(
            "站点返回的 XML 无法解析：{}",
            snippet(text)
        )));
    }
    parse_json_result(text).map_err(|error| {
        SpiderError::new(format!(
            "站点返回内容无法识别（{}）：{}",
            error,
            snippet(text)
        ))
    })
}

/// 取一段可读的正文片段，放进错误提示方便判断是反爬页、跳转页还是坏 JSON。
fn snippet(text: &str) -> String {
    let end = text
        .char_indices()
        .nth(80)
        .map_or(text.len(), |(index, _)| index);
    let compact: String = text[..end]
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    compact.trim().to_owned()
}

/// 宽容的 JSON 结果解析：去 BOM、剥掉 JSONP 回调/尾部杂字符、截取第一个对象。
///
/// # Errors
/// 正文里找不到可解析的 JSON 对象时返回 serde 错误。
pub fn parse_json_result(text: &str) -> std::result::Result<VodResult, serde_json::Error> {
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    let first = match serde_json::from_str::<VodResult>(trimmed) {
        Ok(result) => return Ok(result),
        Err(error) => error,
    };
    // JSONP：`cb({...})`、前缀 `<br/>`、尾部 `;` 或 `)` 都常见。
    let Some(start) = trimmed.find('{') else {
        return Err(first);
    };
    let Some(end) = trimmed.rfind('}') else {
        return Err(first);
    };
    if end <= start {
        return Err(first);
    }
    let slice = &trimmed[start..=end];
    serde_json::from_str::<VodResult>(slice).map_err(|_| first)
}

/// 把相对封面按响应最终 URL 补全，保留 `@Headers=` 等后缀。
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

/// `scheme:` 前缀。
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

/// 列表没有封面时按 id 批量拉详情补齐。
///
/// 只处理 `type <= 2`；列表首项已有封面、或按站点 `categories` 过滤后
/// 没有 id 时原样返回（无 id 时清空列表，一致）。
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
    // 补封面是锦上添花：详情批请求失败时保留已解析出的列表，不把整页判成加载失败。
    let Ok(query) = pic_query(site, &ids) else {
        return Ok(result);
    };
    if let Ok(page) = fetch_result(client, &query, site) {
        result.list = page.list;
    }
    Ok(result)
}

/// 直接发请求，不带 `extend`、也不因长 `ext` 转 POST。
fn pic_query(site: &Site, ids: &str) -> std::result::Result<Query, SpiderError> {
    Ok(Query {
        url: base(site)?.to_owned(),
        params: detail_params(ids),
        form: false,
    })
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

/// 解析 `type = 0` 的 XML 结果（`rss` 结构）。
///
/// `<class><ty id>名称</ty></class>` 变成分类；`<list><video>` 的字段名与
/// `@Element` 一致；`<dl><dd flag>` 合并成 `$$$` 分隔的
/// `vod_play_from`/`vod_play_url`，交给 `pholix-core` 的剧集解析。
///
/// # Errors
/// XML 语法错误。
pub fn xml_result(body: &str) -> std::result::Result<VodResult, SpiderError> {
    use quick_xml::Reader;
    use quick_xml::events::Event;

    let cleaned = sanitize_xml(body);
    let mut reader = Reader::from_str(&cleaned);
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
                // 采集站 XML 常混入 `&nbsp;` 或裸 `&`：实体解析失败时退回原文，不丢字段。
                let value = text.unescape().map_or_else(
                    |_| String::from_utf8_lossy(text.as_ref()).into_owned(),
                    |text| text.into_owned(),
                );
                apply_xml_text(&mut category, &mut flag, &mut vod, field.as_deref(), &value);
            }
            Ok(Event::CData(data)) => {
                let value = String::from_utf8_lossy(data.as_ref()).into_owned();
                apply_xml_text(&mut category, &mut flag, &mut vod, field.as_deref(), &value);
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
            // 中途遇到坏标签：已经解析出的分类/影片照常返回，别让一条脏标签废掉整页。
            Err(error) => {
                if result.categories.is_empty() && result.list.is_empty() {
                    return Err(SpiderError::new(error.to_string()));
                }
                break;
            }
            _ => {}
        }
    }
    Ok(result)
}

/// XML 预处理：去 BOM 与非法控制字符，替换 `&nbsp;` 等常见 HTML 实体。
fn sanitize_xml(body: &str) -> String {
    let body = body.trim_start_matches('\u{feff}');
    let mut out = String::with_capacity(body.len());
    let chars: Vec<char> = body.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '&' {
            // 只有 `&name;` / `&#123;` 这种完整实体才整体处理；裸 `&` 原样保留。
            let mut end = None;
            for offset in 1..=10 {
                let Some(&next) = chars.get(index + offset) else {
                    break;
                };
                if next == ';' {
                    end = Some(index + offset);
                    break;
                }
                if !(next.is_ascii_alphanumeric() || next == '#') {
                    break;
                }
            }
            if let Some(end) = end {
                let name: String = chars[index + 1..end].iter().collect();
                if name.eq_ignore_ascii_case("nbsp") {
                    out.push(' ');
                } else {
                    out.push('&');
                    out.push_str(&name);
                    out.push(';');
                }
                index = end + 1;
                continue;
            }
            out.push('&');
            index += 1;
            continue;
        }
        if ch == '\u{feff}' || (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')) {
            index += 1;
            continue;
        }
        out.push(ch);
        index += 1;
    }
    out
}

/// 把 XML 文本/CDATA 落到当前分类、剧集或字段；采集接口大量字段使用 CDATA。
fn apply_xml_text(
    category: &mut Option<pholix_core::model::Category>,
    flag: &mut Option<(String, String)>,
    vod: &mut Option<pholix_core::model::Vod>,
    field: Option<&str>,
    value: &str,
) {
    if let Some(category) = category.as_mut() {
        category.type_name.push_str(value);
    } else if let Some((_, urls)) = flag.as_mut() {
        urls.push_str(value);
    } else if let (Some(vod), Some(field)) = (vod.as_mut(), field) {
        apply_field(vod, field, value.to_owned());
    }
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
            form: false,
        };
        assert_eq!(query.encoded(), "https://a/api?x=1&k=v%20v");
    }

    #[test]
    fn extend_param_and_long_ext_form_post() {
        let mut plain = site(1);
        plain.ext = "inline-ext".to_owned();
        let q = detail_query(&plain, "42").unwrap();
        assert_eq!(
            q.params.last().unwrap(),
            &("extend".to_owned(), "inline-ext".to_owned())
        );
        assert!(!q.form);

        let q = category_query(&plain, "1", "2", &BTreeMap::new()).unwrap();
        assert_eq!(
            q.params.last().unwrap(),
            &("extend".to_owned(), "inline-ext".to_owned())
        );
        assert_eq!(q.params[0], ("ac".to_owned(), "detail".to_owned()));

        let q = search_query(&plain, "关键词", false, "2").unwrap();
        assert_eq!(q.params[2], ("extend".to_owned(), "inline-ext".to_owned()));
        assert_eq!(q.params[3], ("pg".to_owned(), "2".to_owned()));
        assert_eq!(q.params.len(), 4);
        assert!(!q.form);

        let q = home_query(&plain).unwrap();
        assert!(q.params.is_empty());
        assert!(!q.form);
        assert!(player_query(&plain, "f", "id").unwrap().is_none());

        let mut type4 = site(4);
        type4.ext = "inline-ext".to_owned();
        let q = home_query(&type4).unwrap();
        assert_eq!(q.url, "https://example.com/api.php");
        assert_eq!(
            q.params,
            vec![
                ("filter".to_owned(), "true".to_owned()),
                ("extend".to_owned(), "inline-ext".to_owned()),
            ]
        );
        let q = player_query(&type4, "线路A", "id").unwrap().unwrap();
        assert_eq!(
            q.params.last().unwrap(),
            &("extend".to_owned(), "inline-ext".to_owned())
        );

        let mut long = site(1);
        long.ext = "x".repeat(1000);
        assert!(!detail_query(&long, "1").unwrap().form);
        long.ext.push('x');
        assert!(detail_query(&long, "1").unwrap().form);
        assert!(
            category_query(&long, "1", "2", &BTreeMap::new())
                .unwrap()
                .form
        );
        assert!(search_query(&long, "k", false, "1").unwrap().form);

        let mut long4 = site(4);
        long4.ext = long.ext.clone();
        assert!(home_query(&long4).unwrap().form);
        assert!(player_query(&long4, "f", "id").unwrap().unwrap().form);

        let pic = pic_query(&long, "1,2").unwrap();
        assert!(!pic.form);
        assert!(pic.params.iter().all(|(key, _)| key != "extend"));
    }

    #[test]
    fn fetch_ext_replaces_type4_http_ext() {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut buffer = [0_u8; 2048];
            let _ = socket.read(&mut buffer);
            let body = b"{\"token\":\"t\"}";
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(head.as_bytes());
            let _ = socket.write_all(body);
        });
        let client = HttpClient::new(&pholix_net::http::ClientConfig::default()).unwrap();
        let mut type4 = site(4);
        type4.ext = format!("http://{address}/ext.json");
        fetch_ext(&client, &mut type4);
        assert_eq!(type4.ext, "{\"token\":\"t\"}");

        let mut plain = site(1);
        plain.ext = "https://ext.example/keep".to_owned();
        fetch_ext(&client, &mut plain);
        assert_eq!(plain.ext, "https://ext.example/keep");
    }

    #[test]
    fn long_ext_requests_post_a_form_body() {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let Ok((mut socket, _)) = listener.accept() else {
                return;
            };
            let mut raw = Vec::new();
            let mut chunk = [0_u8; 4096];
            let header_end = loop {
                let Ok(count) = socket.read(&mut chunk) else {
                    return;
                };
                if count == 0 {
                    return;
                }
                raw.extend_from_slice(&chunk[..count]);
                if let Some(index) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
                    break index + 4;
                }
            };
            let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
            let length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            while raw.len() < header_end + length {
                let Ok(count) = socket.read(&mut chunk) else {
                    return;
                };
                if count == 0 {
                    break;
                }
                raw.extend_from_slice(&chunk[..count]);
            }
            let _ = tx.send(String::from_utf8_lossy(&raw).into_owned());
            let body = b"{\"list\":[{\"vod_id\":\"1\",\"vod_name\":\"ok\"}]}";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes());
            let _ = socket.write_all(body);
        });

        let client = HttpClient::new(&pholix_net::http::ClientConfig::default()).unwrap();
        let mut long = site(1);
        long.api = format!("http://{address}/api.php");
        long.ext = "x".repeat(1001);
        let query = detail_query(&long, "42").unwrap();
        let result = fetch_result(&client, &query, &long).unwrap();
        assert_eq!(result.list[0].vod_id, "1");

        let raw = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("POST /api.php HTTP/1.1"), "{head}");
        assert!(
            head.to_ascii_lowercase()
                .contains("content-type: application/x-www-form-urlencoded"),
            "{head}"
        );
        assert!(body.contains(&format!("extend={}", "x".repeat(1001))));
        assert!(body.contains("ac=detail"));
        assert!(body.contains("ids=42"));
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
        assert_eq!(q.params[0].1, URL_SAFE.encode(r#"{"area":"大陆"}"#));
        assert!(q.params[0].1.ends_with('='));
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
    fn xml_result_parses_cdata_fields_and_detail_play_lines() {
        let list = r#"<rss><list page="1" pagecount="2"><video>
            <id>101068</id>
            <name><![CDATA[爱情片标题]]></name>
            <type><![CDATA[爱情片]]></type>
            <pic><![CDATA[https://img.example/101068.jpg]]></pic>
            <note><![CDATA[HD]]></note>
            <year>2026</year>
        </video></list></rss>"#;
        let result = xml_result(list).unwrap();
        assert_eq!(result.list.len(), 1);
        let vod = &result.list[0];
        assert_eq!(vod.vod_id, "101068");
        assert_eq!(vod.vod_name, "爱情片标题");
        assert_eq!(vod.type_name, "爱情片");
        assert_eq!(vod.vod_pic, "https://img.example/101068.jpg");
        assert_eq!(vod.vod_remarks, "HD");
        assert_eq!(vod.vod_year, "2026");

        let detail = r#"<rss><list><video>
            <id>101068</id>
            <name><![CDATA[爱情片标题]]></name>
            <dl><dd flag="ffm3u8"><![CDATA[第1集$https://cdn.example/1.m3u8#第2集$https://cdn.example/2.m3u8]]></dd></dl>
        </video></list></rss>"#;
        let result = xml_result(detail).unwrap();
        let vod = &result.list[0];
        assert_eq!(vod.vod_play_from, "ffm3u8");
        assert!(
            vod.vod_play_url
                .contains("第1集$https://cdn.example/1.m3u8#第2集$https://cdn.example/2.m3u8")
        );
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

    #[test]
    fn tolerant_json_accepts_bom_jsonp_prefix_and_nulls() {
        // 标准对象：BOM + 前缀 HTML + JSONP 包裹。
        let body =
            "\u{feff}<br/>cb({\"list\":null,\"class\":null,\"pagecount\":\"3\"});".to_owned();
        let result = parse_result_body(&body, 1).unwrap();
        assert_eq!(result.pagecount, Some(3));
        assert!(result.list.is_empty());
        assert!(result.categories.is_empty());

        let jsonp = "callback({\"list\":[{\"vod_id\":1,\"vod_name\":\"甲\"}]});";
        let result = parse_result_body(jsonp, 1).unwrap();
        assert_eq!(result.list[0].vod_name, "甲");
    }

    #[test]
    fn tolerant_xml_handles_nbsp_bare_amp_and_partial_dirty_tags() {
        let xml = r#"<rss><class><ty id="1">电影&nbsp;频道</ty></class>
        <list><video><id>7</id><name>A & B 的故事</name>
        <dl><dd flag="a">第1集$https://v/1.m3u8</dd></dl>
        </video><broken attr=></list></rss>"#;
        let result = xml_result(xml).unwrap();
        assert_eq!(result.categories[0].type_name, "电影 频道");
        assert_eq!(result.list[0].vod_name, "A & B 的故事");
        assert_eq!(result.list[0].vod_play_from, "a");
    }

    #[test]
    fn type0_payload_falls_back_to_json_when_xml_is_not_xml() {
        let body = r#"{"class":[{"type_id":"1","type_name":"电影"}],"list":[]}"#;
        let result = parse_result_body(body, 0).unwrap();
        assert_eq!(result.categories[0].type_name, "电影");
    }

    #[test]
    fn parse_error_includes_a_readable_snippet() {
        let error = parse_result_body("<html>访问被拦截</html>", 1).unwrap_err();
        assert!(error.message.contains("无法识别"));
        assert!(error.message.contains("访问被拦截"));
    }

    /// 插件返回空串（加固壳在其它平台常见）当作空结果：首页走空态，而不是「解析失败」。
    #[test]
    fn empty_body_is_an_empty_result_not_an_error() {
        let result = parse_result_body("   ", 1).unwrap();
        assert!(result.list.is_empty() && result.categories.is_empty());
    }
}
