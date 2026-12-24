//! 字幕站搜索协议：请求构造与响应解析。
//!
//! 对应 TV `api/SubtitleServiceSource.java` / `api/SubtitleQuery.java`。
//! 这里只产出 `Request` 与解析结果，HTTP 收发由调用方负责，便于离线语料测试。

use std::fmt;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use url::Url;

/// 字幕站响应无法解析成结果的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParseError {
    /// HTTP 状态不是 2xx；`429` 表示限流或配额用尽。
    Status(u16),
    /// 站点明确返回了错误、空结果或无法解析的内容；载荷是站点给的错误消息（没有时为固定说明）。
    Rejected(String),
    /// 本地输入（季集标签、镜像基址）无法识别。
    Input(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Status(429) => f.write_str("HTTP 429 请求过于频繁或超出配额"),
            Self::Status(status) => write!(f, "HTTP {status}"),
            Self::Rejected(message) | Self::Input(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ParseError {}

const LIMIT: &str = "30";
const SHOOTER_URL: &str = "https://www.shooter.cn/api/subapi.php";
const XUNLEI_URL: &str = "https://api-shoulei-ssl.xunlei.com/oracle/subtitle";
const XUNLEI_DOWNLOAD: &str = "https://subtitle.v.geilijiasu.com/";
const SUBDL_URL: &str = "https://api.subdl.com/api/v1/subtitles";
const SUBDL_DOWNLOAD: &str = "https://dl.subdl.com/";
const SUBTITLE_DB: &str = "https://api.thesubtitledb.org/";
const GESTDOWN: &str = "https://api.gestdown.info/";
const SUBTIS: &str = "https://api.subt.is/v1/";
const OPEN_SUBTITLES: &str = "https://api.opensubtitles.com/api/v1/";
const SUB_SOURCE: &str = "https://api.subsource.net/api/v1/";

// 各站点的基址只解析一次；常量本身仍是 `&str`，供字符串拼接使用。
static GESTDOWN_BASE: LazyLock<Url> =
    LazyLock::new(|| Url::parse(GESTDOWN).expect("静态 URL 合法"));
static OPEN_SUBTITLES_BASE: LazyLock<Url> =
    LazyLock::new(|| Url::parse(OPEN_SUBTITLES).expect("静态 URL 合法"));
static SUBDL_DOWNLOAD_BASE: LazyLock<Url> =
    LazyLock::new(|| Url::parse(SUBDL_DOWNLOAD).expect("静态 URL 合法"));
static SUBDL_URL_BASE: LazyLock<Url> =
    LazyLock::new(|| Url::parse(SUBDL_URL).expect("静态 URL 合法"));
static SUBTIS_BASE: LazyLock<Url> = LazyLock::new(|| Url::parse(SUBTIS).expect("静态 URL 合法"));
static SUBTITLE_DB_BASE: LazyLock<Url> =
    LazyLock::new(|| Url::parse(SUBTITLE_DB).expect("静态 URL 合法"));
static SUB_SOURCE_BASE: LazyLock<Url> =
    LazyLock::new(|| Url::parse(SUB_SOURCE).expect("静态 URL 合法"));
static XUNLEI_DOWNLOAD_BASE: LazyLock<Url> =
    LazyLock::new(|| Url::parse(XUNLEI_DOWNLOAD).expect("静态 URL 合法"));
static XUNLEI_URL_BASE: LazyLock<Url> =
    LazyLock::new(|| Url::parse(XUNLEI_URL).expect("静态 URL 合法"));

/// 字幕站；顺序与 TV `SubtitleServiceSetting.Service` 一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    Xunlei,
    Shooter,
    Assrt,
    SubtitleDb,
    Gestdown,
    Subtis,
    Subdl,
    OpenSubtitles,
    SubSource,
}

impl Service {
    /// 配置里的稳定 key。
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Xunlei => "xunlei",
            Self::Shooter => "shooter",
            Self::Assrt => "assrt",
            Self::SubtitleDb => "subtitledb",
            Self::Gestdown => "gestdown",
            Self::Subtis => "subtis",
            Self::Subdl => "subdl",
            Self::OpenSubtitles => "opensubtitles",
            Self::SubSource => "subsource",
        }
    }

    /// TV `SubtitleServiceSetting.Service` 枚举名；配置 `service.subtitle` 的键按它匹配。
    #[must_use]
    pub const fn config_name(self) -> &'static str {
        match self {
            Self::Xunlei => "XUNLEI",
            Self::Shooter => "SHOOTER",
            Self::Assrt => "ASSRT",
            Self::SubtitleDb => "SUBTITLEDB",
            Self::Gestdown => "GESTDOWN",
            Self::Subtis => "SUBTIS",
            Self::Subdl => "SUBDL",
            Self::OpenSubtitles => "OPENSUBTITLES",
            Self::SubSource => "SUBSOURCE",
        }
    }

    /// 是否需要 API key。
    #[must_use]
    pub const fn needs_token(self) -> bool {
        matches!(
            self,
            Self::Assrt | Self::Subdl | Self::OpenSubtitles | Self::SubSource
        )
    }

    /// 是否支持剧集查询。
    #[must_use]
    pub const fn supports_episodes(self) -> bool {
        matches!(
            self,
            Self::Xunlei
                | Self::SubtitleDb
                | Self::Gestdown
                | Self::Subdl
                | Self::OpenSubtitles
                | Self::SubSource
        )
    }

    /// 显示名是否含汉字（TV `SubtitleServiceSetting.hasChineseName`）。
    #[must_use]
    pub const fn has_chinese_label(self) -> bool {
        matches!(self, Self::Shooter | Self::Assrt | Self::Xunlei)
    }

    /// 设置列表与搜索顺序（TV `SubtitleServiceSetting.getOptions`）：中文名在前，
    /// 免密站在前，同类按显示名排序；pholix 显示名固定，中文名按拼音序、英文名按 ASCII 序。
    pub const ORDERED: [Self; 9] = [
        Self::Shooter,
        Self::Assrt,
        Self::Xunlei,
        Self::Gestdown,
        Self::Subtis,
        Self::SubtitleDb,
        Self::OpenSubtitles,
        Self::Subdl,
        Self::SubSource,
    ];

    /// 全部字幕站（TV `SubtitleServiceSetting.Service` 枚举顺序，用于按 key 查找）。
    pub const ALL: [Self; 9] = [
        Self::Xunlei,
        Self::Shooter,
        Self::Assrt,
        Self::SubtitleDb,
        Self::Gestdown,
        Self::Subtis,
        Self::Subdl,
        Self::OpenSubtitles,
        Self::SubSource,
    ];

    /// 显示名（中文名对齐 TV 中文资源）。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Xunlei => "迅雷",
            Self::Shooter => "射手网",
            Self::Assrt => "伪射手网",
            Self::SubtitleDb => "SubtitleDB",
            Self::Gestdown => "Gestdown",
            Self::Subtis => "Subtis",
            Self::Subdl => "SubDL",
            Self::OpenSubtitles => "OpenSubtitles",
            Self::SubSource => "SubSource",
        }
    }

    /// 由配置 key 反查字幕站。
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        let key = key.trim();
        Self::ALL
            .into_iter()
            .find(|service| service.key().eq_ignore_ascii_case(key))
    }

    /// 站点 token 是否可用：免密站恒真；付费站要求非空，ASSRT/OpenSubtitles/SubSource
    /// 还要求全部为可打印 ASCII（TV `SubtitleServiceSetting.Service.isTokenValid`）。
    #[must_use]
    pub fn token_valid(self, token: &str) -> bool {
        if !self.needs_token() {
            return true;
        }
        let token = token.trim();
        if token.is_empty() {
            return false;
        }
        if matches!(self, Self::Assrt | Self::OpenSubtitles | Self::SubSource) {
            token.chars().all(|ch| (' '..='~').contains(&ch))
        } else {
            true
        }
    }
}

impl fmt::Display for Service {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

/// 字幕搜索条件；`season`/`episode` 同时存在才算剧集。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// 片名（可能含 `S01E02` 后缀被剥离）。
    pub title: String,
    /// 季号；`None` 表示电影。
    pub season: Option<u32>,
    /// 集号。
    pub episode: Option<u32>,
}

impl Query {
    /// 片名中匹配 `S01E02`；无则按电影处理。
    #[must_use]
    pub fn from_keyword(keyword: &str) -> Self {
        let Some((title, season, episode)) = split_episode(keyword) else {
            return Self {
                title: keyword.to_owned(),
                season: None,
                episode: None,
            };
        };
        Self {
            title,
            season: Some(season),
            episode: Some(episode),
        }
    }

    /// 是否剧集查询。
    #[must_use]
    pub const fn is_episode(&self) -> bool {
        self.season.is_some()
    }

    /// 把季/集改成用户输入；输入不匹配时返回错误。
    ///
    /// # Errors
    /// 输入既不是 `S1E2`、`第1季第2集`，也不是单独的集号。
    pub fn with_episode_input(&self, input: &str) -> Result<Self, ParseError> {
        if input.trim().is_empty() {
            return Ok(self.clone());
        }
        let (season, episode) = parse_episode_input(input)
            .ok_or_else(|| ParseError::Input(format!("无法识别季集输入：{input}")))?;
        let season = season.or(self.season).unwrap_or(1);
        Ok(Self {
            title: self.title.clone(),
            season: Some(season),
            episode: Some(episode),
        })
    }

    /// 判断发布名是否属于同一季集。
    #[must_use]
    pub fn matches_episode(&self, release: &str) -> bool {
        let Some((_, season, episode)) = split_episode(release) else {
            return false;
        };
        self.season == Some(season) && self.episode == Some(episode)
    }

    /// TV `xunleiKeyword`：剧集补 `SxxExx`。
    #[must_use]
    pub fn xunlei_keyword(&self) -> String {
        match (self.season, self.episode) {
            (Some(season), Some(episode)) => format!("{} S{season:02}E{episode:02}", self.title),
            _ => self.title.clone(),
        }
    }

    fn season_text(&self) -> String {
        self.season.unwrap_or_default().to_string()
    }

    fn episode_text(&self) -> String {
        self.episode.unwrap_or_default().to_string()
    }
}

/// 搜索结果条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// 站点内部 id；无 id 的直链为 0。
    pub id: u64,
    /// 显示名，通常已带扩展名。
    pub name: String,
    /// 直链；OpenSubtitles 等需要再解析时为空。
    pub url: String,
    /// 语言标签（站点原文）。
    pub language: String,
    /// 来源站点。
    pub service: Service,
}

impl Item {
    /// 是否 zip 包（需要解压后挑选字幕）。
    #[must_use]
    pub fn is_zip(&self) -> bool {
        extension(&self.name) == ".zip" || extension(&self.url) == ".zip"
    }

    fn result(service: Service, id: u64, name: String, url: String, language: String) -> Self {
        Self {
            id,
            name,
            url,
            language,
            service,
        }
    }

    /// 直链条目只保留可识别扩展名的 URL。
    fn direct(service: Service, name: String, url: Option<Url>, language: String) -> Option<Self> {
        let url = url?;
        if !supported(&name) && !supported(url.path()) {
            return None;
        }
        Some(Self::result(service, 0, name, url.to_string(), language))
    }
}

/// 一页搜索结果；`next_offset == 0` 表示没有下一页。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    /// 本页条目。
    pub items: Vec<Item>,
    /// 下一页偏移；0 表示结束。
    pub next_offset: u32,
}

/// HTTP 方法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

/// 请求体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestBody {
    Form(Vec<(String, String)>),
    Json(String),
}

impl RequestBody {
    /// 请求体文本：表单按 `application/x-www-form-urlencoded` 编码，JSON 原样。
    #[must_use]
    pub fn as_text(&self) -> String {
        match self {
            Self::Json(text) => text.clone(),
            Self::Form(fields) => {
                let mut serializer = url::form_urlencoded::Serializer::new(String::new());
                for (key, value) in fields {
                    serializer.append_pair(key, value);
                }
                serializer.finish()
            }
        }
    }

    /// 对应的 `Content-Type`。
    #[must_use]
    pub const fn content_type(&self) -> &'static str {
        match self {
            Self::Json(_) => "application/json",
            Self::Form(_) => "application/x-www-form-urlencoded",
        }
    }
}

/// 由本模块构造的 HTTP 请求；调用方负责超时、重定向与 UA。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<RequestBody>,
}

impl Request {
    fn get(url: Url) -> Self {
        Self {
            method: Method::Get,
            url: url.to_string(),
            headers: Vec::new(),
            body: None,
        }
    }
}

/// Shooter 搜索请求（表单 POST）。
#[must_use]
pub fn shooter_request(keyword: &str) -> Request {
    Request {
        method: Method::Post,
        url: SHOOTER_URL.to_owned(),
        headers: Vec::new(),
        body: Some(RequestBody::Form(vec![
            ("format".to_owned(), "json".to_owned()),
            ("lang".to_owned(), "Chn".to_owned()),
            ("pathinfo".to_owned(), keyword.to_owned()),
        ])),
    }
}

/// 解析 Shooter `[{Desc, Files:[{Link, Ext}]}]`。
///
/// # Errors
/// 响应不是 JSON 数组。
pub fn parse_shooter(status: u16, body: &str, keyword: &str) -> Result<Page, ParseError> {
    check(status)?;
    let body = body.trim();
    if body.is_empty() || body == "\u{fffd}" {
        return Ok(Page::default());
    }
    let root: Value =
        serde_json::from_str(body).map_err(|error| ParseError::Rejected(error.to_string()))?;
    let Some(rows) = root.as_array() else {
        return Err(ParseError::Rejected("Invalid Shooter response".to_owned()));
    };
    let mut items = Vec::new();
    for row in rows {
        let description = text(row, "Desc");
        for file in array(row, "Files") {
            let Some(url) = https_url(&text(file, "Link")) else {
                continue;
            };
            let extension = text(file, "Ext");
            let name = if description.is_empty() {
                format!("{} {}", keyword, items.len() + 1)
            } else {
                description.clone()
            };
            let name = filename(&name, &extension);
            if !supported(&name) {
                continue;
            }
            items.push(Item::result(
                Service::Shooter,
                0,
                name,
                url.to_string(),
                "zh".to_owned(),
            ));
        }
    }
    Ok(Page {
        items,
        next_offset: 0,
    })
}

/// 迅雷搜索请求。
#[must_use]
pub fn xunlei_request(query: &Query) -> Request {
    let mut url = XUNLEI_URL_BASE.clone();
    url.query_pairs_mut()
        .append_pair("name", &query.xunlei_keyword());
    Request::get(url)
}

/// 解析迅雷 `{code:"0", data:[{name,ext,url,languages}]}`。
///
/// # Errors
/// 响应不是对象、`code` 非 `"0"` 或 `data` 不是数组。
pub fn parse_xunlei(status: u16, body: &str, keyword: &str) -> Result<Page, ParseError> {
    check(status)?;
    let root = object(body)?;
    let data = root.get("data").and_then(Value::as_array);
    let data = match data {
        Some(data) if text_value(root.get("code")) == "0" => data,
        _ => return Err(ParseError::Rejected("Invalid Xunlei response".to_owned())),
    };
    let origin = &*XUNLEI_DOWNLOAD_BASE;
    let mut items = Vec::new();
    for row in data {
        let name = filename(&first(row, "name", keyword), &text(row, "ext"));
        let languages = array(row, "languages")
            .into_iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|language| !language.is_empty())
            .collect::<Vec<_>>()
            .join(" / ");
        if let Some(item) = Item::direct(
            Service::Xunlei,
            name,
            link(origin, &text(row, "url"), "/"),
            languages,
        ) {
            items.push(item);
        }
    }
    Ok(Page {
        items,
        next_offset: 0,
    })
}

/// SubDL 搜索请求。
#[must_use]
pub fn subdl_request(token: &str, query: &Query) -> Request {
    let mut url = SUBDL_URL_BASE.clone();
    let mut pairs = url.query_pairs_mut();
    pairs
        .append_pair("api_key", token)
        .append_pair("subs_per_page", LIMIT)
        .append_pair("client", "custom_integration")
        .append_pair("film_name", &query.title);
    if query.is_episode() {
        pairs
            .append_pair("type", "tv")
            .append_pair("season_number", &query.season_text())
            .append_pair("episode_number", &query.episode_text());
    }
    drop(pairs);
    Request::get(url)
}

/// 解析 SubDL `{status:"true", subtitles:[...]}`。
///
/// # Errors
/// 响应不是对象、`status` 非 `"true"` 或字段类型错误。
pub fn parse_subdl(status: u16, body: &str) -> Result<Page, ParseError> {
    check(status)?;
    let root = object(body)?;
    if text_value(root.get("status")) != "true" {
        let error = text_value(root.get("error"));
        return Err(ParseError::Rejected(if error.is_empty() {
            "Invalid SubDL response".to_owned()
        } else {
            error
        }));
    }
    let origin = &*SUBDL_DOWNLOAD_BASE;
    let mut items = Vec::new();
    for row in array_of(root.get("subtitles")) {
        let Some(url) = link(origin, &text(row, "url"), "/") else {
            continue;
        };
        if extension(url.path()) != ".zip" {
            continue;
        }
        let mut name = first(row, "release_name", &text(row, "name"));
        if name.is_empty() {
            name = url
                .path_segments()
                .and_then(Iterator::last)
                .unwrap_or_default()
                .to_owned();
        }
        items.push(Item::result(
            Service::Subdl,
            0,
            name,
            url.to_string(),
            text(row, "language"),
        ));
    }
    Ok(Page {
        items,
        next_offset: 0,
    })
}

/// SubtitleDB 搜索请求。
#[must_use]
pub fn subtitle_db_request(query: &Query, offset: u32, languages: &str) -> Request {
    let mut base = SUBTITLE_DB_BASE.clone();
    base.set_path("v1/by-title");
    if query.is_episode() {
        base.set_path(&format!(
            "v1/by-title/season/{}/episode/{}",
            query.season_text(),
            query.episode_text()
        ));
    }
    let mut pairs = base.query_pairs_mut();
    if !languages.is_empty() {
        pairs.append_pair("lang", languages);
    }
    pairs
        .append_pair("q", &query.title)
        .append_pair("limit", LIMIT)
        .append_pair("offset", &offset.to_string());
    drop(pairs);
    Request::get(base)
}

/// 解析 SubtitleDB `{subtitles:{items,total}}`；404 视为空页。
///
/// # Errors
/// 响应不是对象或 `items` 不是数组。
pub fn parse_subtitle_db(
    status: u16,
    body: &str,
    offset: u32,
    query: &Query,
) -> Result<Page, ParseError> {
    if status == 404 {
        return Ok(Page::default());
    }
    check(status)?;
    let root = object(body)?;
    let subtitles = root.get("subtitles").cloned().unwrap_or(Value::Null);
    let Some(rows) = subtitles.get("items").and_then(Value::as_array) else {
        return Err(ParseError::Rejected(
            "Invalid SubtitleDB response".to_owned(),
        ));
    };
    let total = subtitles
        .get("total")
        .and_then(|value| text_value(Some(value)).parse::<u32>().ok());
    let next_offset = if rows.is_empty()
        || total.is_none_or(|total| {
            rows.len() as u64 >= u64::from(total).saturating_sub(u64::from(offset))
        }) {
        0
    } else {
        offset + rows.len() as u32
    };
    let origin = &*SUBTITLE_DB_BASE;
    let mut items = Vec::new();
    for row in rows {
        let name = filename(
            &first(row, "release_name", &query.title),
            &text(row, "format"),
        );
        if let Some(item) = Item::direct(
            Service::SubtitleDb,
            name,
            link(origin, &text(row, "download_url"), "/get/"),
            text(row, "language"),
        ) {
            items.push(item);
        }
    }
    Ok(Page { items, next_offset })
}

/// Gestdown 剧集信息查询请求；电影或片名过短返回 `None`。
#[must_use]
pub fn gestdown_show_request(query: &Query) -> Option<Request> {
    if !query.is_episode() || query.title.chars().count() < 3 {
        return None;
    }
    let mut url = GESTDOWN_BASE.clone();
    url.set_path("shows/search");
    url.path_segments_mut()
        .expect("https URL 可写 path")
        .push(&query.title);
    Some(Request::get(url))
}

/// 从 `{shows:[{name,id}]}` 中找唯一同名剧集；带年份括注时去掉再试。
///
/// # Errors
/// 响应不是对象。
pub fn parse_gestdown_shows(
    status: u16,
    body: &str,
    title: &str,
) -> Result<Option<String>, ParseError> {
    if status == 404 {
        return Ok(None);
    }
    check(status)?;
    let root = object(body)?;
    let shows = array_of(root.get("shows"));
    Ok(unique_show(&shows, title, false).or_else(|| unique_show(&shows, title, true)))
}

/// Gestdown 字幕查询请求。
#[must_use]
pub fn gestdown_subtitle_request(show_id: &str, query: &Query) -> Request {
    let mut url = GESTDOWN_BASE.clone();
    url.set_path(&format!(
        "subtitles/get/{show_id}/{}/{}/en",
        query.season_text(),
        query.episode_text()
    ));
    Request::get(url)
}

/// 解析 Gestdown `{matchingSubtitles:[{completed,version,downloadUri}]}`。
///
/// # Errors
/// 响应不是对象。
pub fn parse_gestdown(status: u16, body: &str, query: &Query) -> Result<Page, ParseError> {
    if status == 404 {
        return Ok(Page::default());
    }
    check(status)?;
    let root = object(body)?;
    let origin = &*GESTDOWN_BASE;
    let mut items = Vec::new();
    for row in array_of(root.get("matchingSubtitles")) {
        if text(row, "completed") != "true" {
            continue;
        }
        let name = format!(
            "{} S{}E{} {}",
            query.title,
            query.season_text(),
            query.episode_text(),
            text(row, "version")
        );
        let name = filename(name.trim(), "srt");
        if let Some(item) = Item::direct(
            Service::Gestdown,
            name,
            link(origin, &text(row, "downloadUri"), "/subtitles/download/"),
            "en".to_owned(),
        ) {
            items.push(item);
        }
    }
    Ok(Page {
        items,
        next_offset: 0,
    })
}

/// Subtis 片名查询请求。
#[must_use]
pub fn subtis_title_request(title: &str) -> Request {
    let mut url = SUBTIS_BASE.clone();
    url.set_path("titles/search");
    url.path_segments_mut()
        .expect("https URL 可写 path")
        .push(title);
    Request::get(url)
}

/// 从 Subtis `{results:[{type,slug}]}` 取电影 slug。
///
/// # Errors
/// 响应不是对象。
pub fn parse_subtis_titles(status: u16, body: &str) -> Result<Option<String>, ParseError> {
    if status == 404 {
        return Ok(None);
    }
    check(status)?;
    let root = object(body)?;
    let slug = array_of(root.get("results"))
        .into_iter()
        .find(|row| text(row, "type") == "movie")
        .map(|row| text(row, "slug"))
        .unwrap_or_default();
    Ok(if slug.is_empty() { None } else { Some(slug) })
}

/// Subtis 字幕请求。
#[must_use]
pub fn subtis_subtitle_request(slug: &str) -> Request {
    let mut url = SUBTIS_BASE.clone();
    url.set_path("subtitles/movie");
    url.path_segments_mut()
        .expect("https URL 可写 path")
        .push(slug);
    Request::get(url)
}

/// 解析 Subtis `{results:[{subtitle:{subtitle_link,subtitle_file_name}}]}`。
///
/// # Errors
/// 响应不是对象。
pub fn parse_subtis(status: u16, body: &str) -> Result<Page, ParseError> {
    if status == 404 {
        return Ok(Page::default());
    }
    check(status)?;
    let root = object(body)?;
    let origin = &*SUBTIS_BASE;
    let mut items = Vec::new();
    for row in array_of(root.get("results")) {
        let subtitle = row.get("subtitle").cloned().unwrap_or(Value::Null);
        if let Some(item) = Item::direct(
            Service::Subtis,
            text(&subtitle, "subtitle_file_name"),
            link(
                origin,
                &text(&subtitle, "subtitle_link"),
                "/v1/subtitle/link/",
            ),
            String::new(),
        ) {
            items.push(item);
        }
    }
    Ok(Page {
        items,
        next_offset: 0,
    })
}

/// OpenSubtitles 搜索请求；`%20` 换成 `+` 与 TV 的规范 URL 一致。
#[must_use]
pub fn open_subtitles_request(api_key: &str, query: &Query) -> Request {
    let mut url = OPEN_SUBTITLES_BASE.clone();
    url.set_path("subtitles");
    let mut pairs = url.query_pairs_mut();
    if query.is_episode() {
        pairs.append_pair("episode_number", &query.episode_text());
    }
    pairs.append_pair("query", &query.title.to_lowercase());
    if query.is_episode() {
        pairs
            .append_pair("season_number", &query.season_text())
            .append_pair("type", "episode");
    }
    drop(pairs);
    let canonical = url.as_str().replace("%20", "+");
    Request {
        method: Method::Get,
        url: canonical,
        headers: open_subtitles_headers(api_key),
        body: None,
    }
}

/// 解析 OpenSubtitles `{data:[{attributes:{language,release,files:[{file_id,file_name}]}}]}`。
///
/// # Errors
/// 响应不是对象。
pub fn parse_open_subtitles(status: u16, body: &str, query: &Query) -> Result<Page, ParseError> {
    check(status)?;
    let root = object(body)?;
    let mut items = Vec::new();
    for row in array_of(root.get("data")) {
        let attributes = row.get("attributes").cloned().unwrap_or(Value::Null);
        let language = text(&attributes, "language");
        let release = first(&attributes, "release", &query.title);
        for file in array_of(attributes.get("files")) {
            let Some(id) = text(file, "file_id")
                .parse::<u64>()
                .ok()
                .filter(|id| *id > 0)
            else {
                continue;
            };
            items.push(Item::result(
                Service::OpenSubtitles,
                id,
                first(file, "file_name", &release),
                String::new(),
                language.clone(),
            ));
        }
    }
    Ok(Page {
        items,
        next_offset: 0,
    })
}

/// OpenSubtitles 换取下载链接的请求。
#[must_use]
pub fn open_subtitles_download_request(api_key: &str, file_id: u64) -> Request {
    let mut url = OPEN_SUBTITLES_BASE.clone();
    url.set_path("download");
    Request {
        method: Method::Post,
        url: url.to_string(),
        headers: open_subtitles_headers(api_key),
        body: Some(RequestBody::Json(format!(
            "{{\"file_id\":{file_id},\"sub_format\":\"srt\"}}"
        ))),
    }
}

/// 未解析的 OpenSubtitles 条目占位地址前缀：`opensubtitles:<file_id>`。
pub const OPEN_SUBTITLES_PREFIX: &str = "opensubtitles:";

/// OpenSubtitles 搜索结果只有 `file_id`：先记占位地址，选中字幕轨时再换真实链接。
#[must_use]
pub fn open_subtitles_placeholder(file_id: u64) -> String {
    format!("{OPEN_SUBTITLES_PREFIX}{file_id}")
}

/// 从占位地址取回 `file_id`；不是占位地址返回 `None`。
#[must_use]
pub fn open_subtitles_file_id(url: &str) -> Option<u64> {
    url.strip_prefix(OPEN_SUBTITLES_PREFIX)?
        .parse::<u64>()
        .ok()
        .filter(|id| *id > 0)
}

/// 把 OpenSubtitles 下载响应里的 `link` 填回条目。
///
/// # Errors
/// 响应不是对象或 `link` 不是 https。
pub fn parse_open_subtitles_file(status: u16, body: &str, item: &Item) -> Result<Item, ParseError> {
    check(status)?;
    let root = object(body)?;
    let url = https_url(&text(&root, "link"))
        .ok_or_else(|| ParseError::Rejected("Invalid OpenSubtitles download link".to_owned()))?;
    let name = filename(&first(&root, "file_name", &item.name), "srt");
    Ok(Item::result(
        Service::OpenSubtitles,
        item.id,
        name,
        url.to_string(),
        item.language.clone(),
    ))
}

fn open_subtitles_headers(api_key: &str) -> Vec<(String, String)> {
    vec![
        ("Api-Key".to_owned(), api_key.to_owned()),
        ("User-Agent".to_owned(), "Pholix".to_owned()),
        ("Accept".to_owned(), "application/json".to_owned()),
    ]
}

/// SubSource 影片搜索请求。
#[must_use]
pub fn sub_source_search_request(api_key: &str, query: &Query) -> Request {
    let mut url = SUB_SOURCE_BASE.clone();
    url.set_path("movies/search");
    let mut pairs = url.query_pairs_mut();
    pairs
        .append_pair("searchType", "text")
        .append_pair("q", &query.title);
    if query.is_episode() {
        pairs.append_pair("season", &query.season_text());
    }
    drop(pairs);
    sub_source_request(api_key, url)
}

/// 从 SubSource `{success:"true",data:[{movieId,type}]}` 取影片 id。
///
/// # Errors
/// 响应不是对象或 `success` 非 `"true"`。
pub fn parse_sub_source_movies(
    status: u16,
    body: &str,
    query: &Query,
) -> Result<Option<String>, ParseError> {
    check(status)?;
    let rows = read_sub_source(body)?;
    let wanted = if query.is_episode() {
        "tvseries"
    } else {
        "movie"
    };
    let id = rows
        .iter()
        .find(|row| text(row, "type") == wanted)
        .map(|row| text(row, "movieId"))
        .unwrap_or_default();
    Ok(if id.is_empty() { None } else { Some(id) })
}

/// SubSource 字幕列表请求。
#[must_use]
pub fn sub_source_list_request(api_key: &str, movie_id: &str) -> Request {
    let mut url = SUB_SOURCE_BASE.clone();
    url.set_path("subtitles");
    url.query_pairs_mut()
        .append_pair("movieId", movie_id)
        .append_pair("limit", LIMIT);
    sub_source_request(api_key, url)
}

/// 解析 SubSource `{success:"true",data:[{subtitleId,language,releaseInfo}]}`。
///
/// # Errors
/// 响应不是对象或 `success` 非 `"true"`。
pub fn parse_sub_source(status: u16, body: &str, query: &Query) -> Result<Page, ParseError> {
    check(status)?;
    let rows = read_sub_source(body)?;
    let origin = &*SUB_SOURCE_BASE;
    let mut items = Vec::new();
    for row in &rows {
        let id = text(row, "subtitleId");
        if id.is_empty() {
            continue;
        }
        let releases = array(row, "releaseInfo")
            .into_iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if query.is_episode()
            && !releases
                .iter()
                .any(|release| query.matches_episode(release))
        {
            continue;
        }
        let name = if releases.is_empty() {
            format!("{} {id}", query.title)
        } else {
            releases.join(" ")
        };
        let url = format!("{SUB_SOURCE}subtitles/{id}/download");
        if let Some(item) = Item::direct(
            Service::SubSource,
            filename(&name, "zip"),
            link(origin, &url, "/api/v1/subtitles/"),
            text(row, "language"),
        ) {
            items.push(item);
        }
    }
    Ok(Page {
        items,
        next_offset: 0,
    })
}

fn sub_source_request(api_key: &str, url: Url) -> Request {
    Request {
        method: Method::Get,
        url: url.to_string(),
        headers: vec![("X-API-Key".to_owned(), api_key.to_owned())],
        body: None,
    }
}

/// # Errors
/// 状态码非 2xx。
pub(crate) fn check(status: u16) -> Result<(), ParseError> {
    match status {
        200..=299 => Ok(()),
        _ => Err(ParseError::Status(status)),
    }
}

fn read_sub_source(body: &str) -> Result<Vec<Value>, ParseError> {
    let root = object(body)?;
    if text_value(root.get("success")) != "true" {
        return Err(ParseError::Rejected(
            "Invalid SubSource response".to_owned(),
        ));
    }
    Ok(array_of(root.get("data")).into_iter().cloned().collect())
}

fn object(body: &str) -> Result<Value, ParseError> {
    let value: Value =
        serde_json::from_str(body).map_err(|error| ParseError::Rejected(error.to_string()))?;
    if value.is_object() {
        Ok(value)
    } else {
        Err(ParseError::Rejected("响应不是 JSON 对象".to_owned()))
    }
}

fn array_of(value: Option<&Value>) -> Vec<&Value> {
    value
        .and_then(Value::as_array)
        .map(|rows| rows.iter().collect())
        .unwrap_or_default()
}

fn array<'a>(value: &'a Value, key: &str) -> Vec<&'a Value> {
    array_of(value.get(key))
}

fn text(value: &Value, key: &str) -> String {
    text_value(value.get(key))
}

fn text_value(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn first(value: &Value, key: &str, fallback: &str) -> String {
    let value = text(value, key);
    if value.is_empty() {
        fallback.to_owned()
    } else {
        value
    }
}

/// 同名剧集唯一才返回 id；两种名字都匹配到不同 id 时视为歧义。
fn unique_show(shows: &[&Value], title: &str, strip_year: bool) -> Option<String> {
    let mut matched = String::new();
    for show in shows {
        let mut name = text(show, "name").trim().to_owned();
        if strip_year {
            name = strip_title_year(&name);
        }
        if !name.eq_ignore_ascii_case(title) {
            continue;
        }
        let id = text(show, "id");
        if !matched.is_empty() && matched != id {
            return None;
        }
        matched = id;
    }
    (!matched.is_empty()).then_some(matched)
}

fn strip_title_year(name: &str) -> String {
    let Some(open) = name.rfind(" (") else {
        return name.to_owned();
    };
    if !name.ends_with(')') || open + 2 > name.len() {
        return name.to_owned();
    }
    if name[open + 2..name.len() - 1]
        .chars()
        .all(|ch| ch.is_ascii_digit())
        && name.len() - open - 3 == 4
    {
        name[..open].to_owned()
    } else {
        name.to_owned()
    }
}

fn https_url(value: &str) -> Option<Url> {
    if value.is_empty() {
        return None;
    }
    let url = Url::parse(value).ok()?;
    (url.scheme() == "https").then_some(url)
}

/// 限同 host、同端口、同前缀的 https 链接。
fn link(origin: &Url, value: &str, prefix: &str) -> Option<Url> {
    if value.is_empty() {
        return None;
    }
    let url = if value.starts_with("http://") || value.starts_with("https://") {
        Url::parse(value).ok()?
    } else {
        origin.join(value).ok()?
    };
    if url.scheme() != "https"
        || url.host_str() != origin.host_str()
        || url.port_or_known_default() != origin.port_or_known_default()
        || !url.path().starts_with(prefix)
    {
        return None;
    }
    Some(url)
}

fn filename(name: &str, format: &str) -> String {
    let format = format.trim();
    if format.is_empty()
        || name
            .to_lowercase()
            .ends_with(&format!(".{}", format.to_lowercase()))
    {
        name.to_owned()
    } else {
        format!("{name}.{format}")
    }
}

fn extension(text: &str) -> String {
    let path = text.split(['?', '#']).next().unwrap_or(text).trim();
    let Some(index) = path.rfind('.') else {
        return String::new();
    };
    path[index..].to_lowercase()
}

fn supported(name: &str) -> bool {
    matches!(
        extension(name).as_str(),
        ".srt" | ".ass" | ".ssa" | ".vtt" | ".ttml" | ".xml" | ".dfxp" | ".sub" | ".zip"
    )
}

/// `S01E02` / `S1 E2` / `S01_E02` 前缀。
fn split_episode(text: &str) -> Option<(String, u32, u32)> {
    let capture = EPISODE_REGEX.captures(text)?;
    let title = capture.get(1)?.as_str().trim().to_owned();
    let season = capture.get(2)?.as_str().parse::<u32>().ok()?;
    let episode = capture.get(3)?.as_str().parse::<u32>().ok()?;
    Some((title, season, episode))
}

static EPISODE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(.+?)[ ._-]+S([0-9]{1,2})[ ._-]*E([0-9]{1,3})(?:\b|_)").expect("静态正则合法")
});

static EPISODE_INPUT_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:(?:S\s*([0-9]{1,2})[ ._-]*E|第\s*([0-9]{1,2})\s*季\s*第?)|(?:EP?|第)?)\s*([0-9]{1,3})\s*[集話话]?",
    )
    .expect("静态正则合法")
});

/// 用户输入：`S1E2`、`第1季第2集` 或单独集号。
fn parse_episode_input(input: &str) -> Option<(Option<u32>, u32)> {
    let input = input.trim();
    let capture = EPISODE_INPUT_REGEX.captures(input)?;
    let season = capture
        .get(1)
        .or_else(|| capture.get(2))
        .and_then(|value| value.as_str().parse::<u32>().ok());
    let episode = capture.get(3)?.as_str().parse::<u32>().ok()?;
    Some((season, episode))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn query_splits_season_episode_and_matches_releases() {
        let query = Query::from_keyword("凡人修仙传 S02E13");
        assert_eq!(query.title, "凡人修仙传");
        assert_eq!(query.season, Some(2));
        assert_eq!(query.episode, Some(13));
        assert!(query.is_episode());
        assert!(query.matches_episode("Fantastic.S02E13.1080p"));
        assert!(!query.matches_episode("Fantastic.S02E14.1080p"));
        assert!(Query::from_keyword("流浪地球").season.is_none());
        assert_eq!(
            Query::from_keyword("Show S1E2")
                .with_episode_input("第3季第4集")
                .unwrap(),
            Query {
                title: "Show".to_owned(),
                season: Some(3),
                episode: Some(4)
            }
        );
        assert!(
            Query::from_keyword("Show")
                .with_episode_input("abc")
                .is_err()
        );
    }

    #[test]
    fn shooter_builds_form_and_reads_https_files_only() {
        let request = shooter_request("测试 电影");
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.url, SHOOTER_URL);
        assert!(matches!(
            request.body,
            Some(RequestBody::Form(ref fields))
                if fields.contains(&("pathinfo".to_owned(), "测试 电影".to_owned()))
        ));
        let body = r#"[
          {"Desc":"测试字幕","Files":[
            {"Link":"https://www.shooter.cn/x/1.zip","Ext":"zip"},
            {"Link":"http://www.shooter.cn/x/2.srt","Ext":"srt"}]},
          {"Desc":"","Files":[{"Link":"https://www.shooter.cn/x/3.srt","Ext":"srt"}]}]"#;
        let page = parse_shooter(200, body, "测试").unwrap();
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].name, "测试字幕.zip");
        assert_eq!(page.items[1].name, "测试 2.srt");
        assert!(
            parse_shooter(200, "\u{fffd}", "x")
                .unwrap()
                .items
                .is_empty()
        );
        assert!(parse_shooter(500, "{}", "x").is_err());
    }

    #[test]
    fn xunlei_keyword_appends_season_episode() {
        let query = Query::from_keyword("Show S1E2");
        assert_eq!(query.xunlei_keyword(), "Show S01E02");
        let request = xunlei_request(&query);
        assert!(request.url.contains("name=Show+S01E02"));
        let body = r#"{"code":"0","data":[
          {"name":"Show S01E02","ext":"srt","url":"/abc.srt","languages":["简体中文","英语"]}]}"#;
        let page = parse_xunlei(200, body, "Show").unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(
            page.items[0].url,
            "https://subtitle.v.geilijiasu.com/abc.srt"
        );
        assert_eq!(page.items[0].language, "简体中文 / 英语");
        assert!(parse_xunlei(200, r#"{"code":"1","data":[]}"#, "x").is_err());
    }

    #[test]
    fn subdl_requires_zip_on_its_own_host() {
        let query = Query::from_keyword("Show S2E3");
        let request = subdl_request("token", &query);
        assert!(request.url.contains("season_number=2"));
        assert!(request.url.contains("episode_number=3"));
        let body = r#"{"status":true,"subtitles":[
          {"release_name":"Show.S02E03.zip","url":"/subtitle/1.zip","language":"zh"},
          {"release_name":"other.zip","url":"https://evil.example/2.zip","language":"zh"}]}"#;
        let page = parse_subdl(200, body).unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].url, "https://dl.subdl.com/subtitle/1.zip");
        assert!(parse_subdl(200, r#"{"status":false,"error":"bad key"}"#).is_err());
    }

    #[test]
    fn subtitle_db_paginates_and_handles_404() {
        let query = Query::from_keyword("Show S1E2");
        let request = subtitle_db_request(&query, 30, "zh");
        assert!(request.url.contains("/v1/by-title/season/1/episode/2"));
        assert!(request.url.contains("offset=30"));
        let body = r#"{"subtitles":{"total":42,"items":[
          {"release_name":"Show.S01E02","format":"srt","download_url":"/get/1","language":"zh"}]}}"#;
        let page = parse_subtitle_db(200, body, 30, &query).unwrap();
        assert_eq!(page.items[0].name, "Show.S01E02.srt");
        assert_eq!(page.next_offset, 31);
        assert_eq!(
            parse_subtitle_db(404, "", 0, &query).unwrap(),
            Page::default()
        );
        let last =
            r#"{"subtitles":{"total":31,"items":[{"format":"srt","download_url":"/get/1"}]}}"#;
        assert_eq!(
            parse_subtitle_db(200, last, 30, &query)
                .unwrap()
                .next_offset,
            0
        );
    }

    #[test]
    fn gestdown_requires_a_unique_show_and_completed_subtitles() {
        let query = Query::from_keyword("Show S1E2");
        assert!(gestdown_show_request(&query).is_some());
        assert!(gestdown_show_request(&Query::from_keyword("Show")).is_none());
        let shows = r#"{"shows":[{"name":"Show (2020)","id":"7"}]}"#;
        assert_eq!(
            parse_gestdown_shows(200, shows, "Show").unwrap().as_deref(),
            Some("7")
        );
        let ambiguous = r#"{"shows":[{"name":"Show","id":"7"},{"name":"Show","id":"8"}]}"#;
        assert_eq!(parse_gestdown_shows(200, ambiguous, "Show").unwrap(), None);
        let request = gestdown_subtitle_request("7", &query);
        assert!(request.url.ends_with("/subtitles/get/7/1/2/en"));
        let body = r#"{"matchingSubtitles":[
          {"completed":"true","version":"WEB","downloadUri":"/subtitles/download/9"},
          {"completed":"false","version":"HD","downloadUri":"/subtitles/download/10"}]}"#;
        let page = parse_gestdown(200, body, &query).unwrap();
        assert_eq!(page.items.len(), 1);
        assert!(page.items[0].name.starts_with("Show S1E2 WEB"));
        assert!(page.items[0].name.ends_with(".srt"));
    }

    #[test]
    fn subtis_takes_the_movie_slug_then_lists_files() {
        let titles =
            r#"{"results":[{"type":"series","slug":"x"},{"type":"movie","slug":"movie-1"}]}"#;
        assert_eq!(
            parse_subtis_titles(200, titles).unwrap().as_deref(),
            Some("movie-1")
        );
        let body = r#"{"results":[{"subtitle":{"subtitle_link":"/v1/subtitle/link/8","subtitle_file_name":"movie.srt"}}]}"#;
        let page = parse_subtis(200, body).unwrap();
        assert_eq!(page.items[0].url, "https://api.subt.is/v1/subtitle/link/8");
    }

    #[test]
    fn open_subtitles_uses_plus_and_resolves_downloads() {
        let query = Query::from_keyword("Test Show S1E2");
        let request = open_subtitles_request("key", &query);
        assert!(request.url.contains("query=test+show"));
        let body = r#"{"data":[{"attributes":{"language":"en","release":"Show.S01E02","files":[{"file_id":5,"file_name":"Show.srt"}]}}]}"#;
        let page = parse_open_subtitles(200, body, &query).unwrap();
        let item = &page.items[0];
        assert_eq!(item.id, 5);
        let download = parse_open_subtitles_file(
            200,
            r#"{"link":"https://dl.opensubtitles.com/a.srt","file_name":"a"}"#,
            item,
        )
        .unwrap();
        assert_eq!(download.url, "https://dl.opensubtitles.com/a.srt");
        assert_eq!(download.name, "a.srt");
        assert!(parse_open_subtitles_file(200, r#"{"link":"http://x/a.srt"}"#, item).is_err());
        let placeholder = open_subtitles_placeholder(5);
        assert_eq!(placeholder, "opensubtitles:5");
        assert_eq!(open_subtitles_file_id(&placeholder), Some(5));
        assert_eq!(open_subtitles_file_id("opensubtitles:0"), None);
        assert_eq!(open_subtitles_file_id("https://a.srt"), None);
        assert_eq!(
            parse_open_subtitles_file(429, "{}", item).unwrap_err(),
            ParseError::Status(429)
        );
    }

    #[test]
    fn sub_source_filters_releases_by_episode() {
        let query = Query::from_keyword("Show S1E2");
        let movies = r#"{"success":true,"data":[{"type":"movie","movieId":"1"},{"type":"tvseries","movieId":"2"}]}"#;
        assert_eq!(
            parse_sub_source_movies(200, movies, &query)
                .unwrap()
                .as_deref(),
            Some("2")
        );
        let request = sub_source_list_request("key", "2");
        assert!(request.url.contains("movieId=2"));
        let body = r#"{"success":true,"data":[
          {"subtitleId":"9","language":"zh","releaseInfo":["Show.S01E02.WEB"]},
          {"subtitleId":"10","language":"en","releaseInfo":["Show.S01E03.WEB"]}]}"#;
        let page = parse_sub_source(200, body, &query).unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(
            page.items[0].url,
            "https://api.subsource.net/api/v1/subtitles/9/download"
        );
        assert!(page.items[0].name.ends_with(".zip"));
    }
}

const ASSRT_API_HOSTS: [&str; 2] = ["https://api.assrt.net", "https://api.makedie.me"];

/// ASSRT 搜索请求（`filelist=1` 一次带回文件列表）；按 host 顺序重试。
#[must_use]
pub fn assrt_search_requests(token: &str, query: &Query, pos: u32) -> Vec<Request> {
    ASSRT_API_HOSTS
        .iter()
        .filter_map(|host| {
            let mut url = Url::parse(host).ok()?;
            url.set_path("v1/sub/search");
            url.query_pairs_mut()
                .append_pair("q", &query.title)
                .append_pair("cnt", "15")
                .append_pair("pos", &pos.to_string())
                .append_pair("filelist", "1");
            Some(assrt_request(token, url))
        })
        .collect()
}

/// ASSRT 详情请求；用于搜索页只给 id、没有文件列表时补齐下载地址。
#[must_use]
pub fn assrt_detail_requests(token: &str, id: u64) -> Vec<Request> {
    ASSRT_API_HOSTS
        .iter()
        .filter_map(|host| {
            let mut url = Url::parse(host).ok()?;
            url.set_path("v1/sub/detail");
            url.query_pairs_mut().append_pair("id", &id.to_string());
            Some(assrt_request(token, url))
        })
        .collect()
}

fn assrt_request(token: &str, url: Url) -> Request {
    Request {
        method: Method::Get,
        url: url.to_string(),
        headers: vec![
            (
                "Authorization".to_owned(),
                format!("Bearer {}", token.trim()),
            ),
            ("Accept".to_owned(), "application/json".to_owned()),
        ],
        body: None,
    }
}

/// 解析 ASSRT 搜索 `{status:"0",sub:{subs:[...]}}`；`next_offset` 按 15 条分页。
///
/// # Errors
/// 状态码非 2xx、响应不是对象、HTML 文档、空体或 `status` 非 `"0"`。
pub fn parse_assrt_search(status: u16, body: &str, pos: u32) -> Result<Page, ParseError> {
    check(status)?;
    let body = body.trim();
    if body.is_empty() || body.starts_with('<') {
        return Err(ParseError::Rejected("ASSRT 返回不可用内容".to_owned()));
    }
    let root = object(body)?;
    let status = text(&root, "status");
    if !status.is_empty() && status != "0" {
        return Err(ParseError::Rejected(assrt_error(&root)));
    }
    let subs = root
        .pointer("/sub/subs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let count = subs.len();
    let mut items = Vec::new();
    for sub in &subs {
        let Ok(id) = text(sub, "id").parse::<u64>() else {
            continue;
        };
        if id == 0 {
            continue;
        }
        let name = assrt_name(sub);
        let language = assrt_language(sub);
        let mut files = Vec::new();
        for file in array(sub, "filelist") {
            let Some(url) = assrt_download_url(&text(file, "url")).ok() else {
                continue;
            };
            let file_name = first(file, "filename", &first(file, "f", &name));
            let file_name = if file_name.is_empty() {
                name.clone()
            } else {
                file_name
            };
            files.push(Item::result(
                Service::Assrt,
                id,
                file_name,
                url,
                language.clone(),
            ));
        }
        if files.is_empty() {
            items.push(Item::result(
                Service::Assrt,
                id,
                name,
                String::new(),
                language,
            ));
        } else {
            items.extend(files);
        }
    }
    Ok(Page {
        items,
        next_offset: if count >= 15 {
            pos.saturating_add(u32::try_from(count).unwrap_or(u32::MAX))
        } else {
            0
        },
    })
}

/// 解析 ASSRT 详情并把文件地址填回条目；搜索页没有文件列表时调用。
///
/// # Errors
/// 状态码非 2xx、响应不是对象、HTML 文档或 `status` 非 `"0"`。
pub fn parse_assrt_detail(
    status: u16,
    body: &str,
    id: u64,
    fallback_name: &str,
) -> Result<Page, ParseError> {
    check(status)?;
    let body = body.trim();
    if body.is_empty() || body.starts_with('<') {
        return Err(ParseError::Rejected("ASSRT 返回不可用内容".to_owned()));
    }
    let root = object(body)?;
    let status = text(&root, "status");
    if !status.is_empty() && status != "0" {
        return Err(ParseError::Rejected(assrt_error(&root)));
    }
    let Some(sub) = root
        .pointer("/sub/subs")
        .and_then(Value::as_array)
        .and_then(|subs| {
            subs.iter()
                .find(|sub| text(sub, "id").parse::<u64>() == Ok(id))
                .or_else(|| subs.first())
        })
    else {
        return Err(ParseError::Rejected("ASSRT 详情为空".to_owned()));
    };
    let name = if assrt_name(sub).is_empty() {
        fallback_name.to_owned()
    } else {
        assrt_name(sub)
    };
    let language = assrt_language(sub);
    let mut items = Vec::new();
    for file in array(sub, "files") {
        let Some(url) = assrt_download_url(&text(file, "url")).ok() else {
            continue;
        };
        let file_name = first(file, "filename", &name);
        items.push(Item::result(
            Service::Assrt,
            id,
            if file_name.is_empty() {
                name.clone()
            } else {
                file_name
            },
            url,
            language.clone(),
        ));
    }
    if (items.is_empty() || items.iter().all(Item::is_zip))
        && let Some(url) = assrt_download_url(&text(sub, "url")).ok()
    {
        items.push(Item::result(Service::Assrt, id, name, url, language));
    }
    Ok(Page {
        items,
        next_offset: 0,
    })
}

fn assrt_error(root: &Value) -> String {
    let message = first(root, "errmsg", &text(root, "message"));
    if message.is_empty() {
        "ASSRT 接口返回错误".to_owned()
    } else {
        message
    }
}

fn assrt_name(sub: &Value) -> String {
    ["native_name", "title", "filename", "videoname"]
        .into_iter()
        .map(|key| text(sub, key))
        .find(|name| !name.trim().is_empty())
        .unwrap_or_default()
}

fn assrt_language(sub: &Value) -> String {
    match sub.get("lang") {
        Some(Value::String(text)) => text.clone(),
        Some(value @ Value::Object(_)) => text(value, "desc"),
        _ => String::new(),
    }
}

/// ASSRT 下载地址白名单：站点 host 只接受 `/download/<id>/<file>`，
/// 文件 host 接受 `/download/...` 或 `/onthefly/...`；强制 https、禁止端口与 userinfo。
///
/// # Errors
/// 地址不是 HTTPS、带端口/userinfo，或路径不在白名单。
pub fn assrt_download_url(value: &str) -> Result<String, ParseError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(ParseError::Rejected("ASSRT 下载地址为空".to_owned()));
    }
    // 站点分页里可能出现省略协议的地址，统一补 https 后再校验。
    let value = if value.starts_with("//") {
        format!("https:{value}")
    } else {
        value.to_owned()
    };
    let mut url = Url::parse(&value).map_err(|error| ParseError::Rejected(error.to_string()))?;
    if url.scheme() != "https"
        || url.port().is_some_and(|port| port != 443)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(ParseError::Rejected("ASSRT 下载地址不安全".to_owned()));
    }
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = url.path();
    let allowed = match host.as_str() {
        "secure.assrt.net" | "assrt.net" | "2.assrt.net" => {
            let mut segments = path.trim_start_matches('/').split('/');
            segments.next() == Some("download")
                && segments
                    .next()
                    .is_some_and(|id| !id.is_empty() && id.chars().all(|ch| ch.is_ascii_digit()))
                && segments.next().is_some_and(|file| !file.is_empty())
        }
        "file0.assrt.net" | "file1.assrt.net" => {
            path.starts_with("/download/") || path.starts_with("/onthefly/")
        }
        _ => false,
    };
    if !allowed {
        return Err(ParseError::Rejected("ASSRT 下载地址不在白名单".to_owned()));
    }
    let _ = url.set_port(Some(443));
    Ok(url.to_string())
}

/// ASSRT 镜像站首页；按顺序尝试。
const ASSRT_MIRRORS: [&str; 3] = [
    "https://secure.assrt.net/",
    "https://assrt.net/",
    "https://2.assrt.net/",
];

/// ASSRT 镜像搜索请求；只有第一页可用。
#[must_use]
pub fn assrt_mirror_search_requests(keyword: &str) -> Vec<Request> {
    ASSRT_MIRRORS
        .iter()
        .filter_map(|host| {
            let mut base = Url::parse(host).ok()?;
            base.set_path("sub/");
            base.query_pairs_mut().append_pair("searchword", keyword);
            Some(Request::get(base))
        })
        .collect()
}

/// 解析 ASSRT 镜像搜索页：`.subitem` 里的标题与 `/download/...` 链接。
///
/// # Errors
/// HTTP 状态非 2xx。
pub fn parse_assrt_mirror(status: u16, body: &str, base: &str) -> Result<Page, ParseError> {
    check(status)?;
    let origin = Url::parse(base).map_err(|error| ParseError::Input(error.to_string()))?;
    let title =
        Regex::new(r#"(?is)<a\b[^>]*class\s*=\s*["'][^"']*introtitle[^"']*["'][^>]*>(.*?)</a>"#)
            .expect("静态正则合法");
    let download =
        Regex::new(r#"(?is)location\s*\.\s*href\s*=\s*["']\s*(/download/[^"']+?)\s*["']"#)
            .expect("静态正则合法");
    let mut starts: Vec<(usize, String)> = title
        .captures_iter(body)
        .filter_map(|capture| {
            Some((
                capture.get(0)?.start(),
                strip_tags(capture.get(1)?.as_str()),
            ))
        })
        .collect();
    starts.push((body.len(), String::new()));
    let mut items = Vec::new();
    for pair in starts.windows(2) {
        let (start, name) = &pair[0];
        let (end, _) = &pair[1];
        if name.is_empty() {
            continue;
        }
        let Some(path) = download
            .captures(&body[*start..*end])
            .and_then(|capture| capture.get(1))
            .map(|capture| capture.as_str())
        else {
            continue;
        };
        let Some(url) = origin.join(path).ok() else {
            continue;
        };
        if url.host_str() != origin.host_str() || !url.path().starts_with("/download/") {
            continue;
        }
        if let Some(item) = Item::direct(Service::Assrt, name.clone(), Some(url), String::new()) {
            items.push(item);
        }
    }
    Ok(Page {
        items,
        next_offset: 0,
    })
}

/// 去掉标签并还原常见实体。
fn strip_tags(html: &str) -> String {
    let tags = Regex::new(r"(?s)<[^>]+>").expect("静态正则合法");
    let text = tags.replace_all(html, "");
    let text = text
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod assrt_tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn mirror_search_keeps_titles_with_same_host_downloads() {
        let body = r#"
        <div class="subitem">
          <a class="introtitle" href="/sub/1.html">Movie &amp; Cut</a>
          <a id="downsubbtn" onclick="location.href = '/download/123/Movie.Cut.srt'">下载</a>
        </div>
        <div class="subitem">
          <a class="introtitle"><b>Show</b> S01E02</a>
          <a id="downsubbtn" onclick='location.href="/download/456/show.s01e02.ass"'>下载</a>
        </div>
        <div class="subitem">
          <a class="introtitle">No Link</a>
        </div>
        "#;
        let page = parse_assrt_mirror(200, body, "https://secure.assrt.net/").unwrap();
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].name, "Movie & Cut");
        assert_eq!(
            page.items[0].url,
            "https://secure.assrt.net/download/123/Movie.Cut.srt"
        );
        assert_eq!(page.items[1].name, "Show S01E02");
        assert_eq!(page.next_offset, 0);
        assert_eq!(
            assrt_mirror_search_requests("片名")[0].url,
            "https://secure.assrt.net/sub/?searchword=%E7%89%87%E5%90%8D"
        );
    }

    #[test]
    fn api_search_pages_and_reads_filelist() {
        let query = Query::from_keyword("流浪地球 S01E02");
        let requests = assrt_search_requests("token", &query, 30);
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].url,
            "https://api.assrt.net/v1/sub/search?q=%E6%B5%81%E6%B5%AA%E5%9C%B0%E7%90%83&cnt=15&pos=30&filelist=1"
        );
        assert_eq!(
            requests[1].url,
            requests[0].url.replace("api.assrt.net", "api.makedie.me")
        );
        assert_eq!(
            requests[0]
                .headers
                .iter()
                .find(|(name, _)| name == "Authorization")
                .map(|(_, value)| value.as_str()),
            Some("Bearer token")
        );
        let detail = assrt_detail_requests("token", 42);
        assert!(detail[0].url.ends_with("/v1/sub/detail?id=42"));
        let mut subs = Vec::new();
        for index in 1..=15 {
            subs.push(format!(
                r#"{{"id":{index},"native_name":"片名 {index}","lang":{{"desc":"简体"}},"filelist":[{{"filename":"s{index}.srt","url":"https://file0.assrt.net/download/{index}/s{index}.srt?t=1"}}]}}"#
            ));
        }
        let body = format!(r#"{{"status":"0","sub":{{"subs":[{}]}}}}"#, subs.join(","));
        let page = parse_assrt_search(200, &body, 30).unwrap();
        assert_eq!(page.items.len(), 15);
        assert_eq!(page.items[0].language, "简体");
        assert_eq!(page.items[0].id, 1);
        assert_eq!(page.next_offset, 45);
        let empty = r#"{"status":"0","sub":{"subs":[{"id":7,"title":"无文件"}]}}"#;
        let page = parse_assrt_search(200, empty, 0).unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].name, "无文件");
        assert!(page.items[0].url.is_empty());
        assert_eq!(page.next_offset, 0);
        assert!(parse_assrt_search(200, "<html>busy</html>", 0).is_err());
        assert!(parse_assrt_search(200, r#"{"status":"30000","errmsg":"busy"}"#, 0).is_err());
        assert!(parse_assrt_search(200, "", 0).is_err());
    }

    #[test]
    fn detail_falls_back_to_subtitle_url_for_zip_only() {
        let body = r#"{"status":"0","sub":{"subs":[
          {"id":42,"title":"Movie","lang":"zh","url":"https://file0.assrt.net/onthefly/movie.zip","files":[{"filename":"a.zip","url":"https://file1.assrt.net/download/a.zip"}]},
          {"id":43,"title":"Other","files":[]}]}}"#;
        let page = parse_assrt_detail(200, body, 42, "fallback").unwrap();
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].name, "a.zip");
        assert_eq!(page.items[0].id, 42);
        assert_eq!(
            page.items[1].url,
            "https://file0.assrt.net/onthefly/movie.zip"
        );
        assert!(parse_assrt_detail(200, "<html></html>", 42, "x").is_err());
    }

    #[test]
    fn download_urls_are_whitelisted_and_force_https() {
        assert_eq!(
            assrt_download_url("https://secure.assrt.net/download/12/a.srt").unwrap(),
            "https://secure.assrt.net/download/12/a.srt"
        );
        assert_eq!(
            assrt_download_url("//file0.assrt.net/onthefly/abc.srt").unwrap(),
            "https://file0.assrt.net/onthefly/abc.srt"
        );
        assert!(assrt_download_url("http://secure.assrt.net/download/12/a.srt").is_err());
        assert!(assrt_download_url("https://secure.assrt.net:8443/download/12/a.srt").is_err());
        assert!(assrt_download_url("https://user@secure.assrt.net/download/12/a.srt").is_err());
        assert!(assrt_download_url("https://secure.assrt.net/other/12/a.srt").is_err());
        assert!(assrt_download_url("https://evil.example/download/12/a.srt").is_err());
        assert!(assrt_download_url("https://file0.assrt.net/other/a.srt").is_err());
    }

    #[test]
    fn mirror_search_ignores_unsupported_files_and_http_errors() {
        let body = r#"<a class="introtitle">Bad</a>
            <a onclick="location.href='/download/1/evil.exe'"></a>"#;
        let page = parse_assrt_mirror(200, body, "https://secure.assrt.net/").unwrap();
        assert!(page.items.is_empty());
        assert!(parse_assrt_mirror(503, body, "https://secure.assrt.net/").is_err());
    }
}

#[cfg(test)]
mod preference_tests {
    use super::Service;

    #[test]
    fn ordered_services_follow_tv_sorting_rules() {
        let labels: Vec<&str> = Service::ORDERED
            .iter()
            .map(|service| service.label())
            .collect();
        assert_eq!(
            labels,
            vec![
                "射手网",
                "伪射手网",
                "迅雷",
                "Gestdown",
                "Subtis",
                "SubtitleDB",
                "OpenSubtitles",
                "SubDL",
                "SubSource"
            ]
        );
        let mut sorted = Service::ORDERED;
        sorted.sort_by_key(|service| service.key());
        let mut all = Service::ALL;
        all.sort_by_key(|service| service.key());
        assert_eq!(sorted, all, "ORDERED 必须覆盖全部字幕站");
        let mut seen_paid = false;
        for service in Service::ORDERED {
            if service.has_chinese_label() {
                assert!(!seen_paid, "中文站必须排在最前");
            } else if service.needs_token() {
                seen_paid = true;
            } else {
                assert!(!seen_paid, "免密站必须排在付费站之前");
            }
        }
    }

    #[test]
    fn service_keys_labels_and_token_rules_follow_tv() {
        assert_eq!(Service::ALL.len(), 9);
        for service in Service::ALL {
            assert_eq!(Service::from_key(service.key()), Some(service));
            assert_eq!(
                Service::from_key(&service.key().to_uppercase()),
                Some(service)
            );
        }
        assert_eq!(Service::from_key("unknown"), None);
        assert_eq!(Service::Shooter.label(), "射手网");
        assert_eq!(Service::Assrt.label(), "伪射手网");
        assert!(Service::Xunlei.token_valid(""));
        assert!(!Service::Subdl.token_valid("  "));
        assert!(Service::Subdl.token_valid("key"));
        assert!(Service::Assrt.token_valid("token-1"));
        assert!(!Service::Assrt.token_valid("to\nken"));
        assert!(!Service::OpenSubtitles.token_valid(""));
        assert!(!Service::SubSource.token_valid("密钥"));
    }
}
