//! 真实内容源全量扫描：配置解析、站点规则执行与分类菜单适配的取证入口。
//!
//! 输入 `scripts/sources-list.txt`；输出 `target/sources-matrix/report.{json,md}`。
//! 需要外网，属于手动/夜间取证，不进默认 CI（与 `real_config_smoke` 同约定）。
//!
//! 运行：`bash scripts/sources-matrix.sh`
//! （等价于 `PHOLIX_DATA_DIR=… cargo test -p pholix-app --lib sources_matrix
//! -- --ignored --nocapture`）。
//!
//! 可选开关：`PHOLIX_SOURCES_LIMIT`（只跑前 N 条）、`PHOLIX_SOURCES_MATCH`
//! （只跑 URL 含任一子串的条目，多个子串用 `|` 分隔）、`PHOLIX_SOURCES_SKIP_PROBE`
//! （只做抓取与配置解析）。
//! 抓取结果缓存在 `PHOLIX_SOURCES_MATRIX`（默认 `target/sources-matrix`）下，
//! 重跑不再打同一地址；`PHOLIX_SOURCES_REFRESH=1` 强制重新抓取。

#![allow(clippy::unwrap_used, reason = "手动取证测试，unwrap 失败即失败")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use pholix_core::config::{ConfigDocument, Depot, VodConfig, parse_json_with_base};
use pholix_core::detail;
use pholix_core::model::{Result as VodResult, Site, Vod};
use pholix_feature_home::HomeState;
use pholix_live::parser as live_parser;
use pholix_net::http::{ClientConfig, HttpClient, Request};
use pholix_spider::SpiderKind;
use rune::{Env, Runtime};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use url::Url;

use super::{AppState, view};
use crate::catalog::{self, FeedEvent, Loaded, SearchEvent};

/// 配置抓取的并发 worker 数。
const FETCH_WORKERS: usize = 10;
/// 站点探测的并发窗口：JAR/JS 各占一个线程，控制在 18 以内避免内存与句柄耗尽。
const PROBE_WINDOW: usize = 18;
/// 首页聚合（`catalog::home_feed`）的最长等待。
const FEED_WAIT: Duration = Duration::from_secs(25);
/// 搜索抽样：每份配置最多探测的站点数。
const SEARCH_SAMPLE: usize = 2;
/// 没有片名时搜索用的兜底关键词。
const FALLBACK_KEYWORD: &str = "庆余年";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Verdict {
    /// 至少一个站点跑通完整链路。
    Pass,
    /// 抓取/解析成功但没有任何站点跑通。
    Partial,
    /// 抓取、解析或全部探测失败。
    Fail,
    /// 非点播配置（直播源、网页等），已单独验证。
    Other,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    /// 没有跑（不支持/前置失败/预算用尽）。
    #[default]
    Skip,
    Pass,
    Fail,
}

#[derive(Debug, Clone, Default, Serialize)]
struct Stage {
    outcome: Outcome,
    ms: u64,
    items: usize,
    detail: String,
}

impl Stage {
    fn skip(detail: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::Skip,
            detail: detail.into(),
            ..Self::default()
        }
    }

    fn fail(detail: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::Fail,
            detail: detail.into(),
            ..Self::default()
        }
    }

    fn pass(ms: u64, items: usize, detail: impl Into<String>) -> Self {
        Self {
            outcome: Outcome::Pass,
            ms,
            items,
            detail: detail.into(),
        }
    }

    fn at(mut self, ms: u64) -> Self {
        self.ms = ms;
        self
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct FetchInfo {
    status: u16,
    url: String,
    content_type: String,
    bytes: usize,
    cached: bool,
    error: String,
}

#[derive(Debug, Default, Serialize)]
struct SiteStats {
    total: usize,
    hidden: usize,
    supported: usize,
    unsupported: usize,
    xml: usize,
    json: usize,
    api: usize,
    js: usize,
    py: usize,
    node: usize,
    jar: usize,
    other: usize,
}

#[derive(Debug, Default, Serialize)]
struct DepotReport {
    url: String,
    ok: bool,
    sites: usize,
    error: String,
}

#[derive(Debug, Serialize)]
struct EntryReport {
    source: String,
    canonical: String,
    verdict: Verdict,
    http: FetchInfo,
    shape: String,
    config: String,
    /// 配置里各字段的规模：`sites/parses/flags/rules/filters`。
    fields: BTreeMap<String, usize>,
    depots: Vec<DepotReport>,
    stats: SiteStats,
    probes: Vec<SiteProbe>,
    error: String,
}

#[derive(Debug, Clone, Default, Serialize)]
struct SiteProbe {
    name: String,
    key: String,
    kind: String,
    supported: bool,
    home: Stage,
    category: Stage,
    filter: Stage,
    detail: Stage,
    player: Stage,
    search: Stage,
    /// 首页解析出的分类菜单（最多 12 个），`ui_probe` 的标签条数据来源。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    menu: Vec<String>,
}

#[derive(Debug, Serialize)]
struct UiReport {
    source: String,
    sites: usize,
    categories: usize,
    tabs: usize,
    rendered: bool,
    error: String,
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixture_path() -> PathBuf {
    manifest_dir().join("scripts/sources-list.txt")
}

fn matrix_root() -> PathBuf {
    std::env::var_os("PHOLIX_SOURCES_MATRIX")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest_dir().join("target/sources-matrix"))
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| !value.trim().is_empty() && value.trim() != "0")
}

fn env_usize(name: &str) -> Option<usize> {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse().ok())
}

fn sha256_hex(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    let digest = hasher.finalize();
    digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
}

/// 把一行文本拆成规范 URL：制表符分隔的两个地址各算一条，`#` 行忽略。
///
/// 中文域名统一由 [`Url`] 转 punycode；片段（`#...`）去掉，其余保持原样。
fn canonicalize(token: &str) -> Option<String> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    let mut url = Url::parse(token).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    url.set_fragment(None);
    Some(url.to_string())
}

/// 清单 → 去重后的规范 URL 列表。
fn source_urls(text: &str) -> Vec<String> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut urls: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        for token in line.split('\t') {
            if let Some(canonical) = canonicalize(token)
                && seen.insert(canonical.clone())
            {
                urls.push(canonical);
            }
        }
    }
    urls
}

/// 图片类型但正文已还原成 JSON：按配置处理，不能当成占位图片丢掉（饭太硬）。
#[test]
fn shape_follows_the_decoded_text_not_the_content_type() {
    assert_eq!(
        shape_of("{\"sites\":[]}", "http://a/tv", "image/x-ms-bmp"),
        "json"
    );
    assert_eq!(
        shape_of("\u{FFFD}\u{FFFD}JFIF", "http://a/tv", "image/x-ms-bmp"),
        "binary"
    );
    assert_eq!(shape_of("#EXTM3U\n", "http://a/tv", "text/plain"), "live");
}

/// 离线门禁：清单可规范化、无重复、host 已是 ASCII（中文域名已转 punycode）。
#[test]
fn sources_list_normalizes_and_dedupes() {
    let text = fs::read_to_string(fixture_path()).expect("read scripts/sources-list.txt");
    let urls = source_urls(&text);
    // 原始 91 行/90 个 token：拆开 4 组制表符双地址、去 1 条完全重复、去 2 处贴尾备注，
    // 再因中文域名转 punycode 合并 1 组等价地址（`tvbox.王二小放牛娃.top` 与
    // `tvbox.xn--4kq62z5rby2qupq9ub.top`），最终 79 个唯一地址。
    assert!(
        urls.len() >= 79,
        "清单应至少保留 79 个唯一地址，实际 {}",
        urls.len()
    );
    for url in &urls {
        let parsed = Url::parse(url).expect("canonical URL parses");
        assert!(
            parsed.host_str().is_some_and(|host| host.is_ascii()),
            "host 应已转 ASCII（punycode）：{url}"
        );
    }
    let unique: BTreeSet<&String> = urls.iter().collect();
    assert_eq!(unique.len(), urls.len(), "清单不得有重复地址");
}

/// 抓取（带磁盘缓存）：成功正文按 URL 哈希落盘，重跑直接复用。
fn fetch_one(client: &HttpClient, cache: &Path, url: &str) -> (FetchInfo, Option<String>) {
    let key = sha256_hex(url);
    let body_path = cache.join(format!("{key}.txt"));
    let meta_path = cache.join(format!("{key}.meta.json"));
    let refresh = env_flag("PHOLIX_SOURCES_REFRESH");
    if !refresh
        && body_path.exists()
        && meta_path.exists()
        && let Ok(meta) = fs::read_to_string(&meta_path)
        && let Ok(mut info) = serde_json::from_str::<FetchInfo>(&meta)
        && let Ok(body) = fs::read_to_string(&body_path)
    {
        info.cached = true;
        return (info, Some(body));
    }
    let mut info = FetchInfo::default();
    let mut body = None;
    // 与 App 的配置入口同一把钥匙串：地址可带 `;pk;` 密钥，正文按 TVBox 兼容顺序还原。
    let (fetch_url, key) = crate::catalog::split_pk_key(url);
    match client.execute(&Request::new(fetch_url)) {
        Ok(response) => {
            info.status = response.status;
            info.url = response.url.clone();
            info.content_type = response.header("content-type").unwrap_or("").to_owned();
            info.bytes = response.body.len();
            let text = pholix_core::config::decode_body(&response.body, key);
            if response.is_success() {
                let _ = fs::write(&body_path, text.as_bytes());
                let _ = fs::write(&meta_path, serde_json::to_string(&info).unwrap_or_default());
                body = Some(text);
            } else {
                let _ = fs::remove_file(&body_path);
            }
        }
        Err(error) => info.error = error.to_string(),
    }
    (info, body)
}

/// 并发抓取一组 URL；结果顺序与输入一致。
fn fetch_all(urls: &[String], cache: &Path) -> Vec<(FetchInfo, Option<String>)> {
    if urls.is_empty() {
        return Vec::new();
    }
    let cursor = AtomicUsize::new(0);
    let slots: Mutex<Vec<Option<FetchSlot>>> = Mutex::new((0..urls.len()).map(|_| None).collect());
    let workers = FETCH_WORKERS.min(urls.len());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let client = HttpClient::new(&ClientConfig::default())
                    .expect("build HTTP client for config fetch");
                loop {
                    let index = cursor.fetch_add(1, Ordering::Relaxed);
                    if index >= urls.len() {
                        break;
                    }
                    let fetched = fetch_one(&client, cache, &urls[index]);
                    slots.lock().unwrap_or_else(|err| err.into_inner())[index] = Some(fetched);
                }
            });
        }
    });
    slots
        .into_inner()
        .unwrap_or_else(|err| err.into_inner())
        .into_iter()
        .map(|slot| slot.unwrap_or_default())
        .collect()
}

/// 一次抓取的正文（成功时）；失败时正文为空。
type FetchSlot = (FetchInfo, Option<String>);
/// 站点方法探测结果：载荷或错误，附耗时毫秒。
type ProbeResult = Result<Loaded, String>;
type QueueOut = Option<(ProbeResult, u64)>;

/// 有限并发调度器：按窗口逐项调用 `spawn`，收集结果；超时的项记错误。
fn run_queue<T, F, Tf>(items: &[T], timeout_of: Tf, mut spawn: F) -> Vec<QueueOut>
where
    F: FnMut(&T) -> Option<Receiver<Loaded>>,
    Tf: Fn(&T) -> Duration,
{
    let mut out: Vec<QueueOut> = (0..items.len()).map(|_| None).collect();
    let mut pending: Vec<(usize, Receiver<Loaded>, Instant, Duration)> = Vec::new();
    let mut next = 0;
    loop {
        while pending.len() < PROBE_WINDOW && next < items.len() {
            let timeout = timeout_of(&items[next]);
            match spawn(&items[next]) {
                Some(rx) => pending.push((next, rx, Instant::now(), timeout)),
                None => out[next] = Some((Err("后台任务未启动".to_owned()), 0)),
            }
            next += 1;
        }
        if pending.is_empty() {
            break;
        }
        let mut progressed = false;
        let mut cursor = 0;
        while cursor < pending.len() {
            let (index, rx, started, timeout) = &pending[cursor];
            let elapsed = started.elapsed();
            match rx.try_recv() {
                Ok(loaded) => {
                    out[*index] = Some((Ok(loaded), elapsed.as_millis() as u64));
                    pending.remove(cursor);
                    progressed = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    out[*index] = Some((Err("站点任务未回传结果".to_owned()), 0));
                    pending.remove(cursor);
                    progressed = true;
                }
                Err(mpsc::TryRecvError::Empty) if elapsed >= *timeout => {
                    out[*index] = Some((
                        Err(format!("超时 {}s", timeout.as_secs())),
                        elapsed.as_millis() as u64,
                    ));
                    pending.remove(cursor);
                    progressed = true;
                }
                Err(mpsc::TryRecvError::Empty) => cursor += 1,
            }
        }
        if !progressed {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    out
}

/// 站点探测超时：JAR 走 dexvm、JS/PY 要下载并 `init`，分别按运行时给上限。
fn probe_timeout(site: &Site, home: bool) -> Duration {
    match kind_name(site) {
        "jar" => Duration::from_secs(if home { 20 } else { 15 }),
        "js" | "py" | "node" => Duration::from_secs(if home { 35 } else { 30 }),
        _ => Duration::from_secs(if home { 20 } else { 15 }),
    }
}

fn site_type(site: &Site) -> i32 {
    site.kind.unwrap_or(0)
}

fn kind_name(site: &Site) -> &'static str {
    if !pholix_spider::plain::is_spider(site) {
        return match site_type(site) {
            0 => "xml",
            1 => "json",
            4 => "api",
            _ => "plain",
        };
    }
    match SpiderKind::detect(&site.api) {
        Some(SpiderKind::JavaScript) => "js",
        Some(SpiderKind::Python) => "py",
        Some(SpiderKind::Node) => "node",
        Some(SpiderKind::Java) => "jar",
        None => "plugin-null",
    }
}

/// 列表型载荷（首页/分类）的判定。
fn page_stage(result: ProbeResult) -> (Stage, Option<Box<VodResult>>) {
    match result {
        Ok(Loaded::Page(page)) => {
            let stage = Stage::pass(
                0,
                page.categories.len() + page.list.len(),
                format!(
                    "categories={} list={}",
                    page.categories.len(),
                    page.list.len()
                ),
            );
            (stage, Some(page))
        }
        Ok(Loaded::Failed(error)) => (Stage::fail(error), None),
        Ok(other) => (Stage::fail(format!("非列表载荷：{other:?}")), None),
        Err(error) => (Stage::fail(error), None),
    }
}

/// 详情载荷的判定：线路与剧集数量。
fn detail_stage(result: ProbeResult) -> (Stage, Option<Vod>) {
    match result {
        Ok(Loaded::Detail { vod, .. }) => {
            let flags = detail::flags(&vod);
            let episodes: usize = flags.iter().map(|flag| flag.episodes.len()).sum();
            (
                Stage::pass(
                    0,
                    episodes,
                    format!("flags={} episodes={episodes}", flags.len()),
                ),
                Some(*vod),
            )
        }
        Ok(Loaded::Failed(error)) => (Stage::fail(error), None),
        Ok(other) => (Stage::fail(format!("非详情载荷：{other:?}")), None),
        Err(error) => (Stage::fail(error), None),
    }
}

/// 播放载荷的判定：地址或解析标记。
fn play_stage(result: ProbeResult) -> Stage {
    match result {
        Ok(Loaded::Play(payload)) => {
            // 插件也能把地址放在 `url` 对象里（`{"url":{"values":[{"v":...}]}}`），
            // App 的 `play_source` 认识这两种形状。
            let values: usize = payload.url.as_ref().map_or(0, |url| {
                url.values
                    .iter()
                    .filter(|value| !value.v.trim().is_empty())
                    .count()
            });
            let first = payload
                .url
                .as_ref()
                .and_then(|url| url.values.iter().find(|value| !value.v.trim().is_empty()))
                .map(|value| value.v.clone())
                .unwrap_or_default();
            let playable = !payload.play_url.trim().is_empty()
                || values > 0
                || payload.parse.is_some_and(|kind| kind > 0)
                || payload.jx.is_some_and(|kind| kind > 0);
            if playable {
                let address = if payload.play_url.trim().is_empty() {
                    first
                } else {
                    payload.play_url.clone()
                };
                Stage::pass(0, values.max(1), format!("url={address}"))
            } else {
                let raw: String = serde_json::to_string(&payload)
                    .unwrap_or_default()
                    .chars()
                    .take(200)
                    .collect();
                Stage::fail(format!("播放载荷没有地址：{raw}"))
            }
        }
        Ok(Loaded::Failed(error)) => {
            if error.contains("站点不需要 playerContent") {
                Stage::skip("站点不需要 playerContent（详情地址可直接播放）")
            } else {
                Stage::fail(error)
            }
        }
        Ok(other) => Stage::fail(format!("非播放载荷：{other:?}")),
        Err(error) => Stage::fail(error),
    }
}

fn first_vod(page: Option<&VodResult>) -> Option<Vod> {
    page.and_then(|page| page.list.first().cloned())
}

struct CategoryJob {
    index: usize,
    site: Site,
    tid: String,
    extend: BTreeMap<String, String>,
}

struct DetailJob {
    index: usize,
    site: Site,
    id: String,
}

struct PlayerJob {
    index: usize,
    site: Site,
    flag: String,
    id: String,
}

/// 同一份站点在本进程内只探测一次：镜像配置/多仓里重复的站点直接复用结果。
fn probe_cache() -> &'static Mutex<BTreeMap<String, SiteProbe>> {
    static CACHE: std::sync::LazyLock<Mutex<BTreeMap<String, SiteProbe>>> =
        std::sync::LazyLock::new(|| Mutex::new(BTreeMap::new()));
    &CACHE
}

/// 站点身份：运行时、地址与扩展相同的站点视为同一份规则。
fn site_identity(site: &Site) -> String {
    format!(
        "{kind}|{api}|{ext}|{jar}|{bundle}|{searchable:?}|{hide:?}",
        kind = site_type(site),
        api = site.api,
        ext = site.ext,
        jar = site.jar,
        bundle = site.bundle,
        searchable = site.searchable,
        hide = site.hide,
    )
}

fn probe_sites(sites: &[Site]) -> Vec<SiteProbe> {
    let mut cached: Vec<Option<SiteProbe>> = Vec::with_capacity(sites.len());
    let mut fresh_indices: Vec<usize> = Vec::new();
    {
        let cache = probe_cache()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for (index, site) in sites.iter().enumerate() {
            if let Some(probe) = cache.get(&site_identity(site)) {
                cached.push(Some(probe.clone()));
            } else {
                cached.push(None);
                fresh_indices.push(index);
            }
        }
    }
    let fresh_sites: Vec<Site> = fresh_indices
        .iter()
        .map(|&index| sites[index].clone())
        .collect();
    let fresh_probes = probe_sites_uncached(&fresh_sites);
    {
        let mut cache = probe_cache()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for (slot, probe) in fresh_probes.iter().enumerate() {
            cache.insert(site_identity(&fresh_sites[slot]), probe.clone());
        }
    }
    let mut fresh_iter = fresh_probes.into_iter();
    let mut probes = Vec::with_capacity(sites.len());
    for (index, probe) in cached.into_iter().enumerate() {
        match probe {
            Some(mut probe) => {
                probe.name.clone_from(&sites[index].name);
                probe.key.clone_from(&sites[index].key);
                probes.push(probe);
            }
            None => {
                if let Some(probe) = fresh_iter.next() {
                    probes.push(probe);
                }
            }
        }
    }
    probes
}

/// 对一组站点跑「首页 → 分类 → 筛选 → 详情 → 播放 → 搜索」。
fn probe_sites_uncached(sites: &[Site]) -> Vec<SiteProbe> {
    let mut probes: Vec<SiteProbe> = sites
        .iter()
        .map(|site| SiteProbe {
            name: site.name.clone(),
            key: site.key.clone(),
            kind: kind_name(site).to_owned(),
            supported: catalog::site_supported(site),
            home: if site.hide == Some(1) {
                Stage::skip("站点被配置隐藏（hide=1）")
            } else if site.api.trim().is_empty() {
                Stage::skip("站点没有 api")
            } else if !catalog::site_supported(site) {
                Stage::skip("当前构建没有该插件运行时")
            } else {
                Stage::skip("未探测")
            },
            ..SiteProbe::default()
        })
        .collect();

    let active: Vec<usize> = sites
        .iter()
        .enumerate()
        .filter(|(_, site)| {
            site.hide != Some(1) && !site.api.trim().is_empty() && catalog::site_supported(site)
        })
        .map(|(index, _)| index)
        .collect();

    // 首页
    let wire_sites: Vec<Site> = active.iter().map(|&index| sites[index].clone()).collect();
    let homes = run_queue(
        &wire_sites,
        |site| probe_timeout(site, true),
        |site| catalog::home(site.clone(), None),
    );
    let mut home_pages: Vec<Option<Box<VodResult>>> = (0..sites.len()).map(|_| None).collect();
    for (slot, outcome) in homes.into_iter().enumerate() {
        let index = active[slot];
        let Some((result, ms)) = outcome else {
            probes[index].home = Stage::fail("调度器没有结果");
            continue;
        };
        let (stage, page) = page_stage(result);
        if let Some(page) = page.as_deref() {
            probes[index].menu = page
                .categories
                .iter()
                .map(|category| category.type_name.clone())
                .filter(|name| !name.trim().is_empty())
                .take(12)
                .collect();
        }
        probes[index].home = stage.at(ms);
        home_pages[index] = page;
    }

    // 分类：有分类的站点各取第一个分类（生产路径同款 type_id）
    let category_jobs: Vec<CategoryJob> = active
        .iter()
        .filter_map(|&index| {
            let category = home_pages[index].as_deref()?.categories.first()?.clone();
            Some(CategoryJob {
                index,
                site: sites[index].clone(),
                tid: category.type_id,
                extend: BTreeMap::new(),
            })
        })
        .collect();
    let mut category_pages: Vec<Option<Box<VodResult>>> = (0..sites.len()).map(|_| None).collect();
    let category_results = run_queue(
        &category_jobs,
        |job| probe_timeout(&job.site, false),
        |job| {
            catalog::category(
                job.site.clone(),
                job.tid.clone(),
                job.extend.clone(),
                "1".to_owned(),
                None,
            )
        },
    );
    for (slot, outcome) in category_results.into_iter().enumerate() {
        let index = category_jobs[slot].index;
        let Some((result, ms)) = outcome else {
            probes[index].category = Stage::fail("调度器没有结果");
            continue;
        };
        let (stage, page) = page_stage(result);
        probes[index].category = stage.at(ms);
        category_pages[index] = page;
    }

    // 筛选：分类带 filters 时按默认值组合再取一页，验证 extend 编码
    let filter_jobs: Vec<CategoryJob> = category_jobs
        .iter()
        .filter_map(|job| {
            let category = home_pages[job.index]
                .as_deref()?
                .categories
                .first()?
                .clone();
            let extend = catalog::category_extend(&category);
            if extend.is_empty() {
                return None;
            }
            Some(CategoryJob {
                index: job.index,
                site: job.site.clone(),
                tid: category.type_id,
                extend,
            })
        })
        .collect();
    let filter_results = run_queue(
        &filter_jobs,
        |job| probe_timeout(&job.site, false),
        |job| {
            catalog::category(
                job.site.clone(),
                job.tid.clone(),
                job.extend.clone(),
                "1".to_owned(),
                None,
            )
        },
    );
    for (slot, outcome) in filter_results.into_iter().enumerate() {
        let index = filter_jobs[slot].index;
        let Some((result, ms)) = outcome else {
            probes[index].filter = Stage::fail("调度器没有结果");
            continue;
        };
        let (stage, _page) = page_stage(result);
        probes[index].filter = stage.at(ms);
    }

    // 详情：分类第一片，没有分类结果时退首页第一片
    let detail_jobs: Vec<DetailJob> = active
        .iter()
        .filter_map(|&index| {
            let vod = first_vod(category_pages[index].as_deref())
                .or_else(|| first_vod(home_pages[index].as_deref()))?;
            let id = vod.vod_id.trim();
            if id.is_empty() {
                return None;
            }
            Some(DetailJob {
                index,
                site: sites[index].clone(),
                id: id.to_owned(),
            })
        })
        .collect();
    let mut detail_vods: Vec<Option<Vod>> = (0..sites.len()).map(|_| None).collect();
    let detail_results = run_queue(
        &detail_jobs,
        |job| probe_timeout(&job.site, false),
        |job| catalog::detail(job.site.clone(), job.id.clone(), None),
    );
    for (slot, outcome) in detail_results.into_iter().enumerate() {
        let index = detail_jobs[slot].index;
        let Some((result, ms)) = outcome else {
            probes[index].detail = Stage::fail("调度器没有结果");
            continue;
        };
        let (stage, vod) = detail_stage(result);
        probes[index].detail = stage.at(ms);
        detail_vods[index] = vod;
    }

    // 播放：取详情第一条线路的第一集
    let player_jobs: Vec<PlayerJob> = active
        .iter()
        .filter_map(|&index| {
            let vod = detail_vods[index].as_ref()?;
            let line = detail::flags(vod)
                .into_iter()
                .find(|flag| !flag.episodes.is_empty())?;
            let episode = line.episodes.first()?;
            Some(PlayerJob {
                index,
                site: sites[index].clone(),
                flag: line.flag,
                id: episode.url.clone(),
            })
        })
        .collect();
    let player_results = run_queue(
        &player_jobs,
        |job| probe_timeout(&job.site, false),
        |job| catalog::player(job.site.clone(), job.flag.clone(), job.id.clone(), None),
    );
    for (slot, outcome) in player_results.into_iter().enumerate() {
        let index = player_jobs[slot].index;
        let Some((result, ms)) = outcome else {
            probes[index].player = Stage::fail("调度器没有结果");
            continue;
        };
        probes[index].player = play_stage(result).at(ms);
    }

    // 搜索抽样：优先直连站点，关键词取首页第一片名
    let mut search_pool: Vec<usize> = active
        .iter()
        .copied()
        .filter(|&index| sites[index].searchable != Some(0))
        .collect();
    search_pool.sort_by_key(|&index| pholix_spider::plain::is_spider(&sites[index]));
    for &index in search_pool.iter().take(SEARCH_SAMPLE) {
        let keyword = first_vod(home_pages[index].as_deref())
            .map(|vod| vod.vod_name)
            .filter(|name| !name.trim().is_empty())
            .or_else(|| {
                home_pages[index]
                    .as_deref()
                    .and_then(|page| page.categories.first())
                    .map(|category| category.type_name.clone())
            })
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| FALLBACK_KEYWORD.to_owned());
        probes[index].search = run_search(&sites[index], &keyword);
    }

    probes
}

fn run_search(site: &Site, keyword: &str) -> Stage {
    let started = Instant::now();
    let Some(rx) = catalog::search_all_stream(vec![site.clone()], keyword.to_owned(), None) else {
        return Stage::fail("搜索任务未启动");
    };
    let deadline = started + catalog::SEARCH_DEADLINE;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Stage::fail(format!(
                "搜索 {}s 内未返回",
                catalog::SEARCH_DEADLINE.as_secs()
            ));
        }
        match rx.recv_timeout(remaining) {
            Ok(SearchEvent::Batch(hits)) => {
                let items = hits.len();
                let ms = started.elapsed().as_millis() as u64;
                return Stage::pass(ms, items, format!("hits={items}"));
            }
            Ok(SearchEvent::Done) => {
                let ms = started.elapsed().as_millis() as u64;
                return Stage::pass(ms, 0, "0 命中");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let ms = started.elapsed().as_millis() as u64;
                return Stage::pass(ms, 0, "0 命中（通道关闭）");
            }
        }
    }
}

fn shape_of(text: &str, canonical: &str, content_type: &str) -> String {
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    let content_type = content_type.to_ascii_lowercase();
    // 正文已按钥匙串还原，形状以还原后的文本为准；图片类型只在其不是配置时才算二进制。
    if live_parser::is_m3u(trimmed) || canonical.ends_with(".m3u") {
        return "live".to_owned();
    }
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        return "json".to_owned();
    }
    if trimmed.starts_with('<') {
        return "html".to_owned();
    }
    if content_type.starts_with("image/") || content_type.starts_with("application/octet-stream") {
        return "binary".to_owned();
    }
    "text".to_owned()
}

fn live_report(text: &str) -> (usize, String) {
    let mut live = pholix_live::model::Live::default();
    live_parser::parse_source(&mut live, text);
    let channels: usize = live.groups.iter().map(|group| group.channel.len()).sum();
    let groups = live.groups.len();
    (channels, format!("groups={groups} channels={channels}"))
}

fn site_key(site: &Site) -> String {
    if site.key.is_empty() {
        site.api.clone()
    } else {
        site.key.clone()
    }
}

fn merge_sites(target: &mut Vec<Site>, incoming: Vec<Site>) {
    for site in incoming {
        let key = site_key(&site);
        if target.iter().any(|existing| {
            site_key(existing) == key || (!site.name.is_empty() && existing.name == site.name)
        }) {
            continue;
        }
        target.push(site);
    }
}

fn tally(stats: &mut SiteStats, sites: &[Site]) {
    for site in sites {
        stats.total += 1;
        if site.hide == Some(1) {
            stats.hidden += 1;
        }
        if catalog::site_supported(site) {
            stats.supported += 1;
        } else {
            stats.unsupported += 1;
        }
        match kind_name(site) {
            "xml" => stats.xml += 1,
            "json" => stats.json += 1,
            "api" => stats.api += 1,
            "js" => stats.js += 1,
            "py" => stats.py += 1,
            "node" => stats.node += 1,
            "jar" => stats.jar += 1,
            _ => stats.other += 1,
        }
    }
}

fn config_fields(config: &VodConfig) -> BTreeMap<String, usize> {
    let filters: usize = config.sites.iter().map(|site| site.categories.len()).sum();
    let mut fields = BTreeMap::new();
    fields.insert("sites".to_owned(), config.sites.len());
    fields.insert("parses".to_owned(), config.parses.len());
    fields.insert("flags".to_owned(), config.flags.len());
    fields.insert("rules".to_owned(), config.rules.len());
    fields.insert("filters".to_owned(), filters);
    fields
}

/// 解析一份配置文本；Depot 形式递归一层（最多 3 个子配置）。
fn parse_config(
    text: &str,
    canonical: &str,
    cache: &Path,
    depots: &mut Vec<DepotReport>,
) -> Result<VodConfig, String> {
    let trimmed = text.trim_start_matches('\u{feff}');
    let document = parse_json_with_base(trimmed, canonical).map_err(|error| error.to_string())?;
    match document {
        ConfigDocument::Vod(config) => Ok(*config),
        ConfigDocument::Depot(entries) => {
            let urls: Vec<String> = entries
                .into_iter()
                .filter(|depot: &Depot| !depot.url.trim().is_empty())
                .take(3)
                .map(|depot| {
                    let raw = depot.url.trim();
                    match Url::parse(raw) {
                        Ok(url) => url.to_string(),
                        Err(_) => Url::parse(canonical)
                            .ok()
                            .and_then(|base| base.join(raw).ok())
                            .map_or_else(|| raw.to_owned(), |url| url.to_string()),
                    }
                })
                .collect();
            let fetched = fetch_all(&urls, cache);
            let mut merged = VodConfig::default();
            for (url, (http, body)) in urls.iter().zip(fetched) {
                let result = match body {
                    Some(body) if http.status != 0 => parse_config(&body, url, cache, depots),
                    Some(_) => Err(format!("子配置 HTTP {}", http.status)),
                    None => Err(http.error.clone()),
                };
                match result {
                    Ok(config) => {
                        let sites = config.sites.len();
                        merge_sites(&mut merged.sites, config.sites);
                        merged.parses.extend(config.parses);
                        merged.flags.extend(config.flags);
                        merged.rules.extend(config.rules);
                        depots.push(DepotReport {
                            url: url.clone(),
                            ok: true,
                            sites,
                            error: String::new(),
                        });
                    }
                    Err(error) => depots.push(DepotReport {
                        url: url.clone(),
                        ok: false,
                        sites: 0,
                        error,
                    }),
                }
            }
            Ok(merged)
        }
    }
}

fn failure_class(error: &str) -> &'static str {
    const EXTERNAL: [&str; 25] = [
        "timeout",
        "timed out",
        "connection",
        "connect",
        "dns",
        "resolve",
        "certificate",
        "tls",
        "ssl",
        "404",
        "401",
        "403",
        "500",
        "502",
        "503",
        "521",
        "522",
        "refused",
        "reset",
        "proxy",
        "error sending request",
        "error decoding response body",
        "operation timed out",
        "network",
        "<html",
    ];
    let lowered = error.to_lowercase();
    if EXTERNAL.iter().any(|needle| lowered.contains(needle)) {
        "B"
    } else {
        "A"
    }
}

fn ui_probe(source: &str, sites: &[Site]) -> UiReport {
    let mut report = UiReport {
        source: source.to_owned(),
        sites: sites.len(),
        categories: 0,
        tabs: 0,
        rendered: false,
        error: String::new(),
    };
    let Some(rx) = catalog::home_feed(sites.to_vec(), None) else {
        report.error = "home_feed 未启动（没有可用站点）".to_owned();
        return report;
    };
    let deadline = Instant::now() + FEED_WAIT;
    let mut last: Option<FeedEvent> = None;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match rx.recv_timeout(remaining.min(Duration::from_secs(1))) {
            Ok(event) => last = Some(event),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let event = last.unwrap_or_else(|| FeedEvent {
        shelves: Vec::new(),
        categories: Vec::new(),
        errors: Vec::new(),
    });
    let names: Vec<String> = event
        .categories
        .iter()
        .map(|category| category.name.clone())
        .filter(|name| !name.trim().is_empty())
        .collect();
    report.categories = names.len();
    let mut home = HomeState::new(sites.to_vec());
    home.set_categories(names.clone());
    let state = AppState::with_home(home);
    let mut runtime = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
    runtime.frame(0.0);
    report.tabs = runtime
        .find("home-tabs")
        .map_or(0, |_| names.len().saturating_add(1));
    report.rendered = runtime.find("home-tabs").is_some()
        && (names.is_empty() || runtime.find("home-tab-1").is_some());
    if !report.rendered {
        report.error = "首页没有渲染出分类标签条".to_owned();
    } else if names.is_empty() {
        report.error = "首页分类聚合为空（站点首页都没有分类）".to_owned();
    }
    report
}

fn write_reports(root: &Path, entries: &[EntryReport], ui: &[UiReport]) {
    let _ = fs::create_dir_all(root);
    let payload = json!({
        "entries": entries,
        "ui": ui,
    });
    let _ = fs::write(
        root.join("report.json"),
        serde_json::to_string_pretty(&payload).unwrap_or_default(),
    );
    let mut markdown = String::from("# 内容源扫描报告\n\n");
    markdown.push_str("| 源 | 结论 | 形态 | 站点 | 菜单站点 | 通过/尝试 | 说明 |\n");
    markdown.push_str("| --- | --- | --- | ---: | ---: | --- | --- |\n");
    let mut pass = 0usize;
    let mut partial = 0usize;
    let mut fail = 0usize;
    let mut other = 0usize;
    for entry in entries {
        match entry.verdict {
            Verdict::Pass => pass += 1,
            Verdict::Partial => partial += 1,
            Verdict::Fail => fail += 1,
            Verdict::Other => other += 1,
        }
        let counts = format!(
            "home {}/{} · cat {}/{} · detail {}/{} · play {}/{}",
            pass_count(entry, |probe| &probe.home),
            tried_count(entry, |probe| &probe.home),
            pass_count(entry, |probe| &probe.category),
            tried_count(entry, |probe| &probe.category),
            pass_count(entry, |probe| &probe.detail),
            tried_count(entry, |probe| &probe.detail),
            pass_count(entry, |probe| &probe.player),
            tried_count(entry, |probe| &probe.player),
        );
        let with_menu = entry
            .probes
            .iter()
            .filter(|probe| !probe.menu.is_empty())
            .count();
        markdown.push_str(&format!(
            "| `{}` | {:?} | {} | {} | {} | {} | {} |\n",
            entry.source,
            entry.verdict,
            entry.shape,
            entry.stats.total,
            with_menu,
            counts,
            entry.error.replace('|', "/").replace('\n', " ")
        ));
    }
    markdown.push_str(&format!(
        "\n合计 {} 条：通过 {} · 部分 {} · 失败 {} · 其他 {}。\n",
        entries.len(),
        pass,
        partial,
        fail,
        other
    ));

    // 失败归组：原因前 120 字；A=代码，B=外部
    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    for entry in entries {
        if entry.probes.is_empty() && entry.verdict == Verdict::Fail && !entry.error.is_empty() {
            *groups
                .entry(format!("source: {}", entry.error))
                .or_default() += 1;
        }
        for probe in &entry.probes {
            for stage in [
                &probe.home,
                &probe.category,
                &probe.filter,
                &probe.detail,
                &probe.player,
                &probe.search,
            ] {
                if stage.outcome == Outcome::Fail {
                    let reason: String = stage
                        .detail
                        .chars()
                        .take(120)
                        .collect::<String>()
                        .replace('|', "/")
                        .replace('\n', " ");
                    *groups
                        .entry(format!("{kind}: {reason}", kind = probe.kind))
                        .or_default() += 1;
                }
            }
        }
    }
    markdown.push_str("\n## 失败归组（A=代码 / B=外部）\n\n");
    for (reason, count) in &groups {
        markdown.push_str(&format!(
            "- [{class}] ×{count} · {reason}\n",
            class = failure_class(reason)
        ));
    }
    markdown.push_str("\n## 分类菜单适配\n\n");
    markdown.push_str(
        "| 源 | 站点 | 分类 | 标签 | 渲染 | 说明 |\n| --- | ---: | ---: | ---: | --- | --- |\n",
    );
    for report in ui {
        markdown.push_str(&format!(
            "| `{}` | {} | {} | {} | {} | {} |\n",
            report.source,
            report.sites,
            report.categories,
            report.tabs,
            if report.rendered { "ok" } else { "fail" },
            report.error.replace('|', "/").replace('\n', " ")
        ));
    }
    let _ = fs::write(root.join("report.md"), markdown);
}

fn pass_count(entry: &EntryReport, stage: impl Fn(&SiteProbe) -> &Stage) -> usize {
    entry
        .probes
        .iter()
        .filter(|probe| stage(probe).outcome == Outcome::Pass)
        .count()
}

fn tried_count(entry: &EntryReport, stage: impl Fn(&SiteProbe) -> &Stage) -> usize {
    entry
        .probes
        .iter()
        .filter(|probe| stage(probe).outcome != Outcome::Skip)
        .count()
}

/// 全量扫描（需要外网；手动运行）。
#[test]
#[ignore = "需要外网：bash scripts/sources-matrix.sh"]
fn sources_matrix() {
    let root = matrix_root();
    let cache = root.join("cache");
    fs::create_dir_all(&cache).unwrap();
    let text = fs::read_to_string(fixture_path()).unwrap();
    let all = source_urls(&text);
    let total = all.len();
    let needles: Vec<String> = std::env::var("PHOLIX_SOURCES_MATCH")
        .map(|value| {
            value
                .split('|')
                .map(str::trim)
                .filter(|needle| !needle.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut targets: Vec<String> = all
        .into_iter()
        .filter(|url| needles.is_empty() || needles.iter().any(|needle| url.contains(needle)))
        .collect();
    if let Some(limit) = env_usize("PHOLIX_SOURCES_LIMIT") {
        targets.truncate(limit);
    }
    let skip_probe = env_flag("PHOLIX_SOURCES_SKIP_PROBE");
    // 与 App 启动同一条路径：起本地 `/proxy` 服务并交给 JS 宿主，`proxy://`/`assets://`
    // 插件地址才和真实运行时一致（服务只启一次，数据目录由脚本指到 target 下）。
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (play_tx, play_rx) = mpsc::channel::<String>();
        super::ensure_proxy_server(play_tx);
        let _play = play_rx;
    }
    eprintln!(
        "sources matrix: {} / {} targets; cache={}; probe={}",
        targets.len(),
        total,
        cache.display(),
        !skip_probe
    );

    let fetched = fetch_all(&targets, &cache);
    let mut entries: Vec<EntryReport> = Vec::new();
    let mut ui_targets: Vec<(String, Vec<Site>)> = Vec::new();
    let mut full_pass_sites = 0usize;
    let mut home_fail_sites = 0usize;

    for (source, (http, body)) in targets.iter().zip(fetched) {
        let mut entry = EntryReport {
            source: source.clone(),
            canonical: source.clone(),
            verdict: Verdict::Fail,
            http,
            shape: String::new(),
            config: String::new(),
            fields: BTreeMap::new(),
            depots: Vec::new(),
            stats: SiteStats::default(),
            probes: Vec::new(),
            error: String::new(),
        };
        if entry.http.status == 0 {
            entry.error = if entry.http.error.trim().is_empty() {
                "抓取失败：未知网络错误".to_owned()
            } else {
                format!("抓取失败：{}", entry.http.error)
            };
            eprintln!("FAIL fetch {} {}", source, entry.error);
            entries.push(entry);
            continue;
        }
        if !(200..300).contains(&entry.http.status) {
            entry.error = format!("HTTP {}", entry.http.status);
            eprintln!("FAIL http {} {}", source, entry.http.status);
            entries.push(entry);
            continue;
        }
        let Some(text) = body else {
            entry.error = "抓取成功但没有正文".to_owned();
            entries.push(entry);
            continue;
        };
        entry.shape = shape_of(&text, source, &entry.http.content_type);
        if entry.shape == "live" {
            let (channels, detail) = live_report(&text);
            entry.config = "live".to_owned();
            entry.fields.insert("channels".to_owned(), channels);
            if channels > 0 {
                entry.verdict = Verdict::Other;
                entry.error = detail;
            } else {
                entry.error = format!("直播源没有解析出频道（{detail}）");
            }
            eprintln!("LIVE {} channels={channels}", source);
            entries.push(entry);
            continue;
        }
        if entry.shape == "binary" {
            entry.error = "返回图片/二进制（域名已失效或占位响应）".to_owned();
            entry.verdict = Verdict::Other;
            entries.push(entry);
            continue;
        }
        if !matches!(entry.shape.as_str(), "json" | "text") {
            entry.error = format!("非点播配置正文：{}", entry.shape);
            entry.verdict = Verdict::Other;
            entries.push(entry);
            continue;
        }
        let config = match parse_config(&text, source, &cache, &mut entry.depots) {
            Ok(config) => config,
            Err(error) => {
                entry.error = format!("配置解析失败：{error}");
                eprintln!("FAIL parse {} {}", source, entry.error);
                entries.push(entry);
                continue;
            }
        };
        entry.config = if entry.depots.is_empty() {
            "vod"
        } else {
            "depot"
        }
        .to_owned();
        entry.fields = config_fields(&config);
        // 配置级 headers/hosts/proxy 与站点清单都进全局状态，和 App 加载配置后的行为一致。
        catalog::configure(&config);
        let sites = config.sites.clone();
        if sites.is_empty() {
            entry.error = "配置没有站点".to_owned();
            entries.push(entry);
            continue;
        }
        tally(&mut entry.stats, &sites);
        if skip_probe {
            entry.verdict = Verdict::Partial;
            entry.error = "跳过站点探测（PHOLIX_SOURCES_SKIP_PROBE）".to_owned();
            entries.push(entry);
            continue;
        }
        entry.probes = probe_sites(&sites);
        let home_ok = pass_count(&entry, |probe| &probe.home);
        // 直连站点的详情地址本身就是播放地址，`playerContent` 被跳过同样是跑通。
        let full_ok = entry
            .probes
            .iter()
            .filter(|probe| {
                probe.home.outcome == Outcome::Pass
                    && probe.detail.outcome == Outcome::Pass
                    && (probe.player.outcome == Outcome::Pass
                        || (probe.player.outcome == Outcome::Skip
                            && probe.player.detail.contains("可直接播放")))
            })
            .count();
        full_pass_sites += full_ok;
        home_fail_sites += entry
            .probes
            .iter()
            .filter(|probe| probe.home.outcome == Outcome::Fail)
            .count();
        entry.verdict = if full_ok > 0 {
            Verdict::Pass
        } else if home_ok > 0 {
            Verdict::Partial
        } else {
            Verdict::Fail
        };
        eprintln!(
            "{:?} {} sites={} home={} full={}",
            entry.verdict,
            source,
            sites.len(),
            home_ok,
            full_ok
        );
        if full_ok > 0 {
            // 只把首页真实通过的直连站点交给首页聚合，避免 UI 适配结论被死站点拖成空标签。
            let working: Vec<Site> = entry
                .probes
                .iter()
                .enumerate()
                .filter(|(_, probe)| probe.home.outcome == Outcome::Pass)
                .filter_map(|(index, _)| sites.get(index).cloned())
                .filter(|site| !pholix_spider::plain::is_spider(site))
                .collect();
            if !working.is_empty() {
                ui_targets.push((source.clone(), working));
            }
        }
        entries.push(entry);
    }

    // UI 分类菜单：最多 3 份有可用直连站点的配置
    ui_targets.truncate(3);
    let ui: Vec<UiReport> = ui_targets
        .iter()
        .map(|(source, sites)| {
            let report = ui_probe(source, sites);
            eprintln!(
                "UI {} categories={} tabs={} rendered={}",
                source, report.categories, report.tabs, report.rendered
            );
            report
        })
        .collect();

    write_reports(&root, &entries, &ui);
    eprintln!(
        "sources matrix done: entries={} full_pass_sites={} home_fail_sites={} report={}",
        entries.len(),
        full_pass_sites,
        home_fail_sites,
        root.join("report.md").display()
    );
}

/// 临时取证：指定配置在桌面路径下的首页推荐流（货架与分类标签）。
///
/// 用法：`PHOLIX_SOURCES_FEED=https://tv.203511.xyz/0821.json cargo test -p pholix-app --lib probe_home_feed -- --ignored --nocapture`
#[test]
#[ignore]
fn probe_home_feed() {
    let Ok(url) = std::env::var("PHOLIX_SOURCES_FEED") else {
        return;
    };
    let root = matrix_root();
    let cache = root.join("cache");
    fs::create_dir_all(&cache).unwrap();
    let (info, body) = fetch_one(
        &HttpClient::new(&ClientConfig::default()).expect("client"),
        &cache,
        &url,
    );
    eprintln!("fetch: {info:?}");
    let text = body.expect("config body");
    let config = parse_config(&text, &url, &cache, &mut Vec::new()).expect("config");
    let sites = config.sites.clone();
    eprintln!("sites={}", sites.len());
    {
        let mut targets: Vec<Site> = sites
            .iter()
            .filter(|site| !site.api.trim().is_empty())
            .cloned()
            .collect();
        targets.sort_by_key(pholix_spider::plain::is_spider);
        targets.truncate(crate::catalog::FEED_SITE_LIMIT);
        for site in &targets {
            let is_spider = pholix_spider::plain::is_spider(site);
            let outcome = match crate::catalog::fetch_home_page_debug(site) {
                Ok(home) => format!(
                    "list={} cats={:?}",
                    home.list.len(),
                    home.categories
                        .iter()
                        .map(|c| c.type_name.clone())
                        .collect::<Vec<_>>()
                ),
                Err(error) => format!("ERR {error}"),
            };
            eprintln!(
                "site {} type={} spider={is_spider} api={} → {outcome}",
                site.name,
                site.kind.unwrap_or(0),
                site.api
            );
        }
    }
    let rx = crate::catalog::home_feed(sites, None).expect("feed");
    let start = Instant::now();
    let mut events = 0;
    while let Ok(event) = rx.recv_timeout(Duration::from_secs(25)) {
        events += 1;
        eprintln!(
            "[{:?}] event {events}: shelves={} categories={:?}",
            start.elapsed(),
            event.shelves.len(),
            event
                .categories
                .iter()
                .map(|c| c.name.clone())
                .collect::<Vec<_>>()
        );
    }
    eprintln!("done after {events} events");
}
