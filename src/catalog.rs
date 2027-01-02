//! 拉取站点首页/分类/详情；网络线程通过 channel 回传，UI 线程只做非阻塞轮询。
//!
//! 浏览器目标在 M6 接入 `fetch` 前返回不可用，不阻塞编译。

use std::sync::mpsc;
use std::sync::mpsc::Receiver;

use rune::Waker;

use pholix_core::model::{Danmaku, Result as VodResult, Site, Vod};

/// 把配置里的 `assets://`/`proxy://`/`file://` 改写到本机服务。
pub(crate) fn convert_url(url: &str) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        pholix_server::url::convert(url, pholix_js::proxy_local_base())
    }
    #[cfg(target_arch = "wasm32")]
    {
        url.to_owned()
    }
}

/// 普通站点请求前改写 `api`/`ext`；JS 站点保留原地址做缓存键，只在下载与初始化时改写。
fn request_site(mut site: Site) -> Site {
    site.api = convert_url(&site.api);
    site.ext = convert_url(&site.ext);
    site
}

/// 后台任务结果。
#[derive(Debug)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub enum Loaded {
    /// 单站首页或分类载荷；应用内已改走首页流与分类聚合，只剩 `sources_matrix` 取证脚本使用单站首页或分类载荷；应用内已改走首页流与分类聚合，只剩 `sources_matrix` 取证脚本使用。
    #[allow(dead_code, reason = "只被 sources_matrix 的忽略测试使用")]
    Page(Box<VodResult>),
    /// 详情载荷里的第一部影片与随载荷下发的弹幕源。
    Detail {
        vod: Box<Vod>,
        danmaku: Vec<Danmaku>,
    },
    /// `playerContent` 载荷（播放地址、请求头与解析标记）。
    Play(Box<VodResult>),
    /// 跨站搜索结果。
    Search(Vec<SearchHit>),
    /// 分类聚合的一轮站点分页结果：每个来源一项，失败也带回由聚合器决定重试。
    CategoryPages(Vec<CategoryPage>),
    /// 同一作品其它来源的详情：详情页用来聚合多来源线路。
    DetailSources(Vec<(pholix_core::work::SourceRef, Vod)>),
    /// JSON 解析服务返回的真实播放地址。
    Parsed {
        url: String,
        header: std::collections::BTreeMap<String, String>,
    },
    Failed(String),
}

/// 流式跨站搜索事件：每个站点返回即发一批 `Batch`，等待结束（全部返回或超时）发 `Done`。
#[derive(Debug)]
pub enum SearchEvent {
    Batch(Vec<SearchHit>),
    Done,
}

/// 流式搜索最长等待：慢站不再阻塞首屏，到点结束等待，迟到结果丢弃。
pub const SEARCH_DEADLINE: std::time::Duration = std::time::Duration::from_secs(12);

/// 同步取站点首页（首页聚合与 `home` 共用）。
fn fetch_home_page(site: &Site) -> Result<VodResult, pholix_spider::SpiderError> {
    if pholix_spider::plain::is_spider(site) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut result = js_spider::home(site)?;
            pholix_spider::set_types(site, &mut result);
            return Ok(result);
        }
        #[cfg(target_arch = "wasm32")]
        {
            return Err(pholix_spider::SpiderError::new(
                "Web 宿主暂不支持 JS 插件站点",
            ));
        }
    }
    let mut site = request_site(site.clone());
    let mut result = with_client(|client| {
        pholix_spider::plain::fetch_ext(client, &mut site);
        let query = pholix_spider::plain::home_query(&site)?;
        let result = pholix_spider::plain::fetch_result(client, &query, &site)?;
        pholix_spider::plain::fetch_pic(client, &site, result)
    })?;
    pholix_spider::set_types(&site, &mut result);
    Ok(result)
}

/// 同步取分类任意一页：JS 插件走 `js_spider`，直连站点请求并补封面。
fn fetch_category_any(
    site: &Site,
    tid: &str,
    page: &str,
    extend: &std::collections::BTreeMap<String, String>,
) -> Result<VodResult, pholix_spider::SpiderError> {
    if pholix_spider::plain::is_spider(site) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            return js_spider::category(site, tid, page, extend);
        }
        #[cfg(target_arch = "wasm32")]
        {
            return Err(pholix_spider::SpiderError::new(
                "Web 宿主暂不支持 JS 插件站点",
            ));
        }
    }
    let site = request_site(site.clone());
    let query = pholix_spider::plain::category_query(&site, tid, page, extend)?;
    with_client(|client| {
        let result = pholix_spider::plain::fetch_result(client, &query, &site)?;
        pholix_spider::plain::fetch_pic(client, &site, result)
    })
}

/// 同步取分类第一页（首页聚合货架用）。
fn fetch_category_page(
    site: &Site,
    tid: &str,
    extend: &std::collections::BTreeMap<String, String>,
) -> Result<VodResult, pholix_spider::SpiderError> {
    fetch_category_any(site, tid, "1", extend)
}

#[allow(dead_code, reason = "只被 sources_matrix 的忽略测试使用")]
/// 首页：分类与推荐列表。
pub fn home(site: Site, wake: Option<Waker>) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        fetch_home_page(&site).map(|result| Loaded::Page(Box::new(result)))
    })
}

#[allow(dead_code, reason = "只被 sources_matrix 的忽略测试使用")]
/// 分类第一页。
pub fn category(
    site: Site,
    tid: String,
    extend: std::collections::BTreeMap<String, String>,
    page: String,
    wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        if pholix_spider::plain::is_spider(&site) {
            #[cfg(not(target_arch = "wasm32"))]
            {
                return js_spider::category(&site, &tid, &page, &extend)
                    .map(|result| Loaded::Page(Box::new(result)));
            }
            #[cfg(target_arch = "wasm32")]
            {
                return Err(pholix_spider::SpiderError::new(
                    "Web 宿主暂不支持 JS 插件站点",
                ));
            }
        }
        let site = request_site(site);
        let query = pholix_spider::plain::category_query(&site, &tid, &page, &extend)?;
        let result =
            with_client(|client| pholix_spider::plain::fetch_result(client, &query, &site))?;
        Ok(Loaded::Page(Box::new(result)))
    })
}

/// 首页聚合：参与尝试的站点数上限（先到的货架够用即停，见 [`FEED_SHELF_SUFFICIENT`]）。
pub const FEED_SITE_LIMIT: usize = 16;
/// 首页聚合：同时在跑的工作数与正在跑的站点数上限。
pub const FEED_SITE_WORKERS: usize = 4;
/// 首页聚合：货架达到这个数量就不再等待其它站点。
pub const FEED_SHELF_SUFFICIENT: usize = 3;

/// 空态里最多列几条站点失败原因：放得下，又不至于把说明挤成报错墙。
pub const FEED_ERROR_LIMIT: usize = 3;
/// 首页聚合：货架数上限。
pub const FEED_SHELF_LIMIT: usize = 3;
/// 首页聚合：每个货架的影片数上限。
pub const FEED_ITEM_LIMIT: usize = 12;
/// 首页聚合：每个站点取几个分类。
const FEED_CATEGORY_LIMIT: usize = 2;
/// 首页聚合最长等待；任一站点先到先上屏，慢站不阻塞首屏，但给移动网络留足余量。
pub const FEED_DEADLINE: std::time::Duration = std::time::Duration::from_secs(20);

/// 首页货架的一条影片：带来源站点，点击直达详情。
#[derive(Debug, Clone)]
pub struct FeedItem {
    pub site: Site,
    pub vod: Vod,
}

/// 首页一个货架。
#[derive(Debug, Clone)]
pub struct FeedShelf {
    pub title: String,
    pub items: Vec<FeedItem>,
}

/// 首页分类标签的一个来源：站点 + 该站点的分类定义。
#[derive(Debug, Clone)]
pub struct FeedCategorySource {
    pub site: Site,
    pub category: pholix_core::model::Category,
}

/// 首页分类标签：同名分类合并多个来源站点；点开后按来源轮询分页并去重。
#[derive(Debug, Clone)]
pub struct FeedCategory {
    pub name: String,
    pub sources: Vec<FeedCategorySource>,
}

/// 首页内容流事件：每次站点返回都发一份合并后的全量货架与分类标签快照。
#[derive(Debug)]
pub struct FeedEvent {
    pub shelves: Vec<FeedShelf>,
    pub categories: Vec<FeedCategory>,
    /// 取不到内容的站点与原因（最多 [`FEED_ERROR_LIMIT`] 条），全空时当空态说明。
    pub errors: Vec<String>,
}

/// 首页内容流：并发取每个站点的首页与首分类，到达即合并上屏，总等待有上限。
///
/// 站点失败静默跳过；全部失败时通道断开，由调用方落到空态。
pub fn home_feed(sites: Vec<Site>, wake: Option<Waker>) -> Option<Receiver<FeedEvent>> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let targets = feed_targets(sites);
        if targets.is_empty() {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("pholix-feed".to_owned())
            .spawn(move || {
                let (site_tx, site_rx) =
                    mpsc::channel::<(Vec<FeedShelf>, Vec<FeedCategory>, Option<String>)>();
                let workers = FEED_SITE_WORKERS.min(targets.len());
                let queue = std::sync::Arc::new(std::sync::Mutex::new(targets));
                let enough = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                for index in 0..workers {
                    let site_tx = site_tx.clone();
                    let queue = std::sync::Arc::clone(&queue);
                    let enough = std::sync::Arc::clone(&enough);
                    let _ = std::thread::Builder::new()
                        .name(format!("pholix-feed-site-{index}"))
                        .spawn(move || {
                            loop {
                                if enough.load(std::sync::atomic::Ordering::Relaxed) {
                                    break;
                                }
                                let site = queue.lock().ok().and_then(|mut queue| queue.pop());
                                let Some(site) = site else { break };
                                let (shelves, categories, error) = guarded(
                                    || (Vec::new(), Vec::new(), None),
                                    || feed_shelves_for_site(&site),
                                );
                                if error.is_some() || !shelves.is_empty() || !categories.is_empty()
                                {
                                    let _ = site_tx.send((shelves, categories, error));
                                }
                            }
                        });
                }
                drop(site_tx);
                let mut shelves: Vec<FeedShelf> = Vec::new();
                let mut categories: Vec<FeedCategory> = Vec::new();
                let mut errors: Vec<String> = Vec::new();
                let deadline = std::time::Instant::now() + FEED_DEADLINE;
                loop {
                    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    let Ok((incoming, incoming_categories, error)) =
                        site_rx.recv_timeout(remaining)
                    else {
                        break;
                    };
                    if let Some(error) = error
                        && errors.len() < FEED_ERROR_LIMIT
                    {
                        errors.push(error);
                    }
                    merge_feed_shelves(&mut shelves, incoming);
                    merge_feed_categories(&mut categories, incoming_categories);
                    let sufficient = shelves.len() >= FEED_SHELF_SUFFICIENT;
                    if tx
                        .send(FeedEvent {
                            shelves: shelves.clone(),
                            categories: categories.clone(),
                            errors: errors.clone(),
                        })
                        .is_err()
                    {
                        break;
                    }
                    if let Some(wake) = &wake {
                        wake();
                    }
                    if sufficient {
                        enough.store(true, std::sync::atomic::Ordering::Relaxed);
                        break;
                    }
                }
            })
            .ok()?;
        Some(rx)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (sites, wake);
        None
    }
}

/// 首页聚合的站点顺序：直连（采集类）与插件站点轮流取，各占一半名额。
///
/// 社区配置里常有整族失效的采集站（同一批 CMS 域名），也有整族可跑的插件站；
/// 只按「直连优先」排序会让失效的一族占满名额，首页整页空白。交错后两边都有机会上屏。
#[cfg(not(target_arch = "wasm32"))]
fn feed_targets(sites: Vec<Site>) -> Vec<Site> {
    let mut plain: Vec<Site> = Vec::new();
    let mut spider: Vec<Site> = Vec::new();
    for site in sites {
        if site.api.trim().is_empty() {
            continue;
        }
        if pholix_spider::plain::is_spider(&site) {
            spider.push(site);
        } else {
            plain.push(site);
        }
    }
    let mut targets = Vec::with_capacity(FEED_SITE_LIMIT);
    let mut plain_iter = plain.into_iter();
    let mut spider_iter = spider.into_iter();
    loop {
        let mut progressed = false;
        if targets.len() < FEED_SITE_LIMIT
            && let Some(site) = plain_iter.next()
        {
            targets.push(site);
            progressed = true;
        }
        if targets.len() < FEED_SITE_LIMIT
            && let Some(site) = spider_iter.next()
        {
            targets.push(site);
            progressed = true;
        }
        if !progressed {
            break;
        }
    }
    targets
}

/// 单站点可提供的货架与分类标签：首页自带列表进「推荐」，再按常见分类取第一页。
#[cfg(not(target_arch = "wasm32"))]
fn feed_shelves_for_site(site: &Site) -> (Vec<FeedShelf>, Vec<FeedCategory>, Option<String>) {
    let mut shelves = Vec::new();
    let home = match fetch_home_page(site) {
        Ok(home) => home,
        Err(error) => return (shelves, Vec::new(), Some(error.to_string())),
    };
    let categories = site_feed_categories(site, &home.categories);
    if !home.list.is_empty() {
        shelves.push(FeedShelf {
            title: pholix_ui::t!("home.shelf_recommend").to_owned(),
            items: feed_items(site, home.list),
        });
    }
    for category in pick_feed_categories(&home.categories) {
        let extend = category_extend(category);
        let Ok(page) = fetch_category_page(site, &category.type_id, &extend) else {
            continue;
        };
        let items = feed_items(site, page.list);
        if !items.is_empty() {
            shelves.push(FeedShelf {
                title: category.type_name.clone(),
                items,
            });
        }
    }
    (shelves, categories, None)
}

/// 单站点进入首页分类标签的分类：可用且不重名，数量不设上限（标签条横向滚动）。
#[cfg(not(target_arch = "wasm32"))]
fn site_feed_categories(
    site: &Site,
    categories: &[pholix_core::model::Category],
) -> Vec<FeedCategory> {
    let mut tabs: Vec<FeedCategory> = Vec::new();
    for category in categories {
        let name = category.type_name.trim();
        if category.type_id.trim().is_empty()
            || name.is_empty()
            || tabs.iter().any(|tab| same_category_group(&tab.name, name))
        {
            continue;
        }
        tabs.push(FeedCategory {
            name: name.to_owned(),
            sources: vec![FeedCategorySource {
                site: site.clone(),
                category: category.clone(),
            }],
        });
    }
    tabs
}

/// 合并各站点的分类标签：同一分组（[`same_category_group`]）合并来源，标签沿用第一次出现的叫法，
/// 按常见分类顺序稳定排序，不设总量上限。
/// 两个分类是否同一组：同大类（电影/电影片/影片）或归一化名字相同。
fn same_category_group(left: &str, right: &str) -> bool {
    pholix_core::category::group_key(left) == pholix_core::category::group_key(right)
}

fn merge_feed_categories(categories: &mut Vec<FeedCategory>, incoming: Vec<FeedCategory>) {
    for mut category in incoming {
        let name = category.name.trim().to_owned();
        if name.is_empty() {
            continue;
        }
        if let Some(existing) = categories
            .iter_mut()
            .find(|existing| same_category_group(&existing.name, &name))
        {
            for source in category.sources.drain(..) {
                if source.category.type_id.trim().is_empty() {
                    continue;
                }
                let duplicate = existing.sources.iter().any(|kept| {
                    kept.site.key == source.site.key
                        && kept.category.type_id == source.category.type_id
                });
                if !duplicate {
                    existing.sources.push(source);
                }
            }
            continue;
        }
        category
            .sources
            .retain(|source| !source.category.type_id.trim().is_empty());
        if category.sources.is_empty() {
            continue;
        }
        category.name = name;
        categories.push(category);
    }
    categories.sort_by(|a, b| {
        category_rank(&a.name)
            .cmp(&category_rank(&b.name))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// 分类标签排序：常见视频分类排前面，其余按名称稳定排列。
fn category_rank(name: &str) -> usize {
    const ORDER: [&str; 10] = [
        "电影",
        "剧集",
        "电视剧",
        "连续剧",
        "综艺",
        "动漫",
        "动画",
        "纪录片",
        "短剧",
        "体育",
    ];
    ORDER
        .iter()
        .position(|keyword| name.contains(keyword))
        .unwrap_or(ORDER.len())
}

/// 用户在筛选抽屉里的选择 → 请求参数。`Some(i)` 用第 `i` 个可发送的值；
/// `None` 是用户选了「全部」，这个键不发；没有记录的条件（新出现的）用条件的默认值。
pub(crate) fn category_extend_with(
    category: &pholix_core::model::Category,
    choices: &[Option<usize>],
) -> std::collections::BTreeMap<String, String> {
    category
        .filters
        .iter()
        .filter(|filter| filter.is_usable())
        .enumerate()
        .filter_map(|(index, filter)| {
            let value = match choices.get(index).copied() {
                Some(Some(choice)) => filter.sent_values().nth(choice)?,
                Some(None) => return None,
                None => filter.default_value()?,
            };
            Some((filter.key.clone(), value.v.clone()))
        })
        .collect()
}

/// 分类默认筛选：每个条件取它的默认值（见 [`pholix_core::model::Filter::default_value`]）。
pub(crate) fn category_extend(
    category: &pholix_core::model::Category,
) -> std::collections::BTreeMap<String, String> {
    category_extend_with(category, &[])
}

/// 货架影片入库前的清洗：无 id/无名的条目丢弃，最多取 [`FEED_ITEM_LIMIT`] 条。
#[cfg(not(target_arch = "wasm32"))]
fn feed_items(site: &Site, list: Vec<Vod>) -> Vec<FeedItem> {
    list.into_iter()
        .filter(|vod| !vod.vod_id.trim().is_empty() && !vod.vod_name.trim().is_empty())
        .take(FEED_ITEM_LIMIT)
        .map(|vod| FeedItem {
            site: site.clone(),
            vod,
        })
        .collect()
}

/// 分类挑选：先按常见视频分类关键词，最多取 [`FEED_CATEGORY_LIMIT`] 个，不足再补前几个可用分类。
fn pick_feed_categories(
    categories: &[pholix_core::model::Category],
) -> Vec<&pholix_core::model::Category> {
    const KEYWORDS: [&str; 6] = ["电影", "剧集", "电视剧", "连续剧", "动漫", "综艺"];
    let usable = |category: &&pholix_core::model::Category| {
        !category.type_id.is_empty() && !category.type_name.is_empty()
    };
    let mut picked: Vec<&pholix_core::model::Category> = Vec::new();
    for keyword in KEYWORDS {
        if picked.len() >= FEED_CATEGORY_LIMIT {
            break;
        }
        if let Some(category) = categories
            .iter()
            .filter(usable)
            .find(|category| category.type_name.contains(keyword))
            && !picked
                .iter()
                .any(|existing| existing.type_id == category.type_id)
        {
            picked.push(category);
        }
    }
    for category in categories.iter().filter(usable) {
        if picked.len() >= FEED_CATEGORY_LIMIT {
            break;
        }
        if !picked
            .iter()
            .any(|existing| existing.type_id == category.type_id)
        {
            picked.push(category);
        }
    }
    picked
}

/// 把一批货架合并进现有货架：同名货架合并、片名去重、按条数取前几个。
fn merge_feed_shelves(shelves: &mut Vec<FeedShelf>, incoming: Vec<FeedShelf>) {
    for shelf in incoming {
        let title = shelf.title.trim();
        if title.is_empty() {
            continue;
        }
        if !shelves
            .iter()
            .any(|existing| existing.title.eq_ignore_ascii_case(title))
        {
            shelves.push(FeedShelf {
                title: title.to_owned(),
                items: Vec::new(),
            });
        }
        let Some(target) = shelves
            .iter_mut()
            .find(|existing| existing.title.eq_ignore_ascii_case(title))
        else {
            continue;
        };
        for item in shelf.items {
            if target.items.len() >= FEED_ITEM_LIMIT {
                break;
            }
            if item.vod.vod_id.trim().is_empty()
                || pholix_core::work::title_key(&item.vod.vod_name).is_empty()
            {
                continue;
            }
            if let Some(existing) = target
                .items
                .iter_mut()
                .find(|existing| pholix_core::work::same_work(&existing.vod, &item.vod))
            {
                if pholix_core::work::merge_vod(&mut existing.vod, &item.vod) {
                    existing.site = item.site.clone();
                }
                continue;
            }
            target.items.push(item);
        }
    }
    shelves.retain(|shelf| !shelf.items.is_empty());
    shelves.sort_by(|a, b| {
        b.items
            .len()
            .cmp(&a.items.len())
            .then_with(|| a.title.cmp(&b.title))
    });
    shelves.truncate(FEED_SHELF_LIMIT);
}

/// 分类聚合每页条数：24 能被 2/3/4/6/8 列整除，桌面与手机都排得整齐。
pub const CATEGORY_PAGE_SIZE: usize = 24;

/// 分类聚合的一个来源：站点 + 分类 id + 默认筛选。
#[derive(Debug, Clone)]
pub struct CategorySource {
    pub site: Site,
    pub type_id: String,
    pub extend: std::collections::BTreeMap<String, String>,
}

impl CategorySource {
    /// 从首页分类标签的一个来源构造聚合输入。
    #[must_use]
    pub fn from_category(site: Site, category: &pholix_core::model::Category) -> Self {
        Self {
            site,
            type_id: category.type_id.clone(),
            extend: category_extend(category),
        }
    }
}

/// 分类聚合的一条新影片：主来源、同名合并后的片源数与全部来源。
#[derive(Debug, Clone)]
pub struct CategoryHit {
    pub vod: Vod,
    pub site: Site,
    pub sources: usize,
    /// 同一作品的全部来源（按站点去重），详情页用它聚合线路。
    pub refs: Vec<pholix_core::work::SourceRef>,
}

/// 同名影片在另一个站点再次命中：按列表下标合并片源数、补齐字段，
/// 对方数据更全时把主条目换成对方并更新来源站点。
#[derive(Debug, Clone)]
pub struct CategoryMerge {
    pub index: usize,
    pub vod: Vod,
    pub site: Site,
}

/// 一轮站点分页应用后的产出。
#[derive(Debug, Default)]
pub struct CategoryBatch {
    /// 新出现的影片，按来源轮询顺序排好。
    pub items: Vec<CategoryHit>,
    /// 同名重复命中，按列表下标合并。
    pub merged: Vec<CategoryMerge>,
    /// 本轮发出的来源请求数。
    pub attempted: usize,
    /// 本轮成功返回的来源数。
    pub ok: usize,
    /// 本轮失败的来源数（下次加载自动重试）。
    pub failed: usize,
    /// 第一条失败信息，全部失败时用作错误提示。
    pub error: Option<String>,
}

/// 单个来源的一次分页请求。
#[derive(Debug, Clone)]
pub struct CategoryRequest {
    pub index: usize,
    pub site: Site,
    pub type_id: String,
    pub extend: std::collections::BTreeMap<String, String>,
    pub page: u32,
}

/// 单个来源的一次分页结果。
#[derive(Debug)]
pub struct CategoryPage {
    pub index: usize,
    pub page: u32,
    pub result: Result<VodResult, String>,
}

#[derive(Debug)]
struct CategoryCursor {
    source: CategorySource,
    next_page: u32,
    pages: i64,
    exhausted: bool,
    buffer: std::collections::VecDeque<Vod>,
}

/// 分类多来源聚合器：每来源一个游标与缓冲区，轮询取片、按片名去重、合并片源数。
#[derive(Debug, Default)]
pub struct CategoryFeed {
    cursors: Vec<CategoryCursor>,
    /// 片名归一化键 → 已出现作品的 `(年份, 列表下标)`；同名不同年并存。
    seen: std::collections::HashMap<String, Vec<(Option<i32>, usize)>>,
    emitted: usize,
}

impl CategoryFeed {
    /// 按来源顺序建聚合器；同一站点的同一分类只留一份。
    #[must_use]
    pub fn new(sources: Vec<CategorySource>) -> Self {
        let mut cursors: Vec<CategoryCursor> = Vec::new();
        for source in sources {
            if source.type_id.trim().is_empty()
                || cursors.iter().any(|cursor| {
                    cursor.source.site.key == source.site.key
                        && cursor.source.type_id == source.type_id
                })
            {
                continue;
            }
            cursors.push(CategoryCursor {
                source,
                next_page: 1,
                pages: 0,
                exhausted: false,
                buffer: std::collections::VecDeque::new(),
            });
        }
        Self {
            cursors,
            seen: std::collections::HashMap::new(),
            emitted: 0,
        }
    }

    /// 运行中补充来源（首页内容流后续到达的站点）：只追加还没收录过的站点分类。
    pub fn add_sources(&mut self, sources: Vec<CategorySource>) -> usize {
        let mut added = 0;
        for source in sources {
            if source.type_id.trim().is_empty()
                || self.cursors.iter().any(|cursor| {
                    cursor.source.site.key == source.site.key
                        && cursor.source.type_id == source.type_id
                })
            {
                continue;
            }
            self.cursors.push(CategoryCursor {
                source,
                next_page: 1,
                pages: 0,
                exhausted: false,
                buffer: std::collections::VecDeque::new(),
            });
            added += 1;
        }
        added
    }

    /// 需要发请求的来源：缓冲区空了且还没到头。
    #[must_use]
    pub fn pending_requests(&self) -> Vec<CategoryRequest> {
        self.cursors
            .iter()
            .enumerate()
            .filter(|(_, cursor)| !cursor.exhausted && cursor.buffer.is_empty())
            .map(|(index, cursor)| CategoryRequest {
                index,
                site: cursor.source.site.clone(),
                type_id: cursor.source.type_id.clone(),
                extend: cursor.source.extend.clone(),
                page: cursor.next_page,
            })
            .collect()
    }

    /// 是否还有来源能继续拉取。
    #[must_use]
    pub fn has_pending(&self) -> bool {
        self.cursors
            .iter()
            .any(|cursor| !cursor.exhausted && cursor.buffer.is_empty())
    }

    /// 是否还有内容可出：有缓冲条目或还有没耗尽的来源。
    #[must_use]
    pub fn has_more(&self) -> bool {
        self.cursors
            .iter()
            .any(|cursor| !cursor.exhausted || !cursor.buffer.is_empty())
    }

    /// 来源数（去重后）；测试与诊断用。
    #[must_use]
    pub fn source_count(&self) -> usize {
        self.cursors.len()
    }

    /// 应用一轮站点分页，再轮询取出最多 `limit` 条新影片。
    pub fn accept(&mut self, pages: Vec<CategoryPage>, limit: usize) -> CategoryBatch {
        let mut batch = CategoryBatch::default();
        for page in pages {
            batch.attempted += 1;
            let Some(cursor) = self.cursors.get_mut(page.index) else {
                continue;
            };
            if cursor.next_page != page.page {
                continue;
            }
            match page.result {
                Ok(result) => {
                    batch.ok += 1;
                    let pages_total = result.pagecount.unwrap_or(0);
                    cursor.pages = pages_total;
                    cursor.next_page = page.page + 1;
                    let empty = result.list.is_empty();
                    cursor.buffer.extend(result.list.into_iter().filter(|vod| {
                        !vod.vod_id.trim().is_empty() && !vod.vod_name.trim().is_empty()
                    }));
                    if empty || (pages_total > 0 && i64::from(cursor.next_page) > pages_total) {
                        cursor.exhausted = true;
                    }
                }
                Err(error) => {
                    batch.failed += 1;
                    if batch.error.is_none() {
                        batch.error = Some(error);
                    }
                }
            }
        }
        let count = self.cursors.len();
        let mut next = 0usize;
        while batch.items.len() < limit && count > 0 {
            let mut picked = false;
            for step in 0..count {
                let index = (next + step) % count;
                let Some(vod) = self.cursors[index].buffer.pop_front() else {
                    continue;
                };
                next = (index + 1) % count;
                picked = true;
                self.ingest(index, vod, &mut batch);
                break;
            }
            if !picked {
                break;
            }
        }
        batch
    }

    fn ingest(&mut self, cursor: usize, vod: Vod, batch: &mut CategoryBatch) {
        let key = pholix_core::work::title_key(&vod.vod_name);
        if key.is_empty() {
            return;
        }
        let year = pholix_core::work::year(&vod);
        let existing = self.seen.get(&key).and_then(|entries| {
            entries
                .iter()
                .find(|(entry_year, _)| pholix_core::work::years_compatible(*entry_year, year))
                .map(|(_, index)| *index)
        });
        let site = self.cursors[cursor].source.site.clone();
        if let Some(existing) = existing {
            let base = self.emitted - batch.items.len();
            if existing >= base {
                let item = &mut batch.items[existing - base];
                let vod_id = vod.vod_id.clone();
                if !item.refs.iter().any(|source| source.site.key == site.key) {
                    item.refs.push(pholix_core::work::SourceRef {
                        site: site.clone(),
                        vod_id,
                    });
                    item.sources += 1;
                }
                if pholix_core::work::merge_vod(&mut item.vod, &vod) {
                    item.site = site;
                    let new_year = pholix_core::work::year(&item.vod);
                    if let Some(entries) = self.seen.get_mut(&key)
                        && let Some(entry) =
                            entries.iter_mut().find(|(_, index)| *index == existing)
                    {
                        entry.0 = new_year;
                    }
                }
            } else {
                batch.merged.push(CategoryMerge {
                    index: existing,
                    vod,
                    site,
                });
            }
            return;
        }
        let index = self.emitted;
        self.emitted += 1;
        self.seen.entry(key).or_default().push((year, index));
        let refs = vec![pholix_core::work::SourceRef {
            site: site.clone(),
            vod_id: vod.vod_id.clone(),
        }];
        batch.items.push(CategoryHit {
            vod,
            site,
            sources: 1,
            refs,
        });
    }
}

/// 并发取各来源的一页分类；每个来源的结果单独带回，失败不拖累其它来源。
pub fn category_pages(
    requests: Vec<CategoryRequest>,
    wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        #[cfg(not(target_arch = "wasm32"))]
        let results = std::thread::scope(|scope| {
            let handles: Vec<_> = requests
                .into_iter()
                .map(|request| scope.spawn(move || fetch_category_request(request)))
                .collect();
            handles
                .into_iter()
                .filter_map(|handle| handle.join().ok())
                .collect::<Vec<_>>()
        });
        #[cfg(target_arch = "wasm32")]
        let results = requests
            .into_iter()
            .map(fetch_category_request)
            .collect::<Vec<_>>();
        Ok(Loaded::CategoryPages(results))
    })
}

fn fetch_category_request(request: CategoryRequest) -> CategoryPage {
    let result = guarded(
        || Err("站点处理异常，已跳过这个来源".to_owned()),
        || {
            fetch_category_any(
                &request.site,
                &request.type_id,
                &request.page.to_string(),
                &request.extend,
            )
            .map_err(|error| error.to_string())
        },
    );
    CategoryPage {
        index: request.index,
        page: request.page,
        result,
    }
}

/// 同步取详情载荷。
fn detail_sync(site: &Site, id: &str) -> Result<VodResult, pholix_spider::SpiderError> {
    if pholix_spider::plain::is_spider(site) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            return js_spider::detail(site, id);
        }
        #[cfg(target_arch = "wasm32")]
        {
            return Err(pholix_spider::SpiderError::new(
                "Web 宿主暂不支持 JS 插件站点",
            ));
        }
    }
    let site = request_site(site.clone());
    let query = pholix_spider::plain::detail_query(&site, id)?;
    with_client(|client| pholix_spider::plain::fetch_result(client, &query, &site))
}

/// 详情；载荷里没有 `list` 时返回空详情错误。
pub fn detail(site: Site, id: String, wake: Option<Waker>) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let result = detail_sync(&site, &id)?;
        let vod = result
            .list
            .into_iter()
            .next()
            .ok_or_else(|| pholix_spider::SpiderError::new("详情为空"))?;
        Ok(Loaded::Detail {
            vod: Box::new(vod),
            danmaku: result.danmaku,
        })
    })
}

/// 并发拉取同一作品其它来源的详情；单来源失败跳过，不影响主来源。
pub fn detail_many(
    refs: Vec<pholix_core::work::SourceRef>,
    wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        #[cfg(not(target_arch = "wasm32"))]
        let results = std::thread::scope(|scope| {
            let handles: Vec<_> = refs
                .into_iter()
                .map(|source| {
                    scope.spawn(move || {
                        let result =
                            guarded(|| None, || detail_sync(&source.site, &source.vod_id).ok())?;
                        let vod = result.list.into_iter().next()?;
                        Some((source, vod))
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|handle| handle.join().ok().flatten())
                .collect::<Vec<_>>()
        });
        #[cfg(target_arch = "wasm32")]
        let results = refs
            .into_iter()
            .filter_map(|source| {
                let result = detail_sync(&source.site, &source.vod_id).ok()?;
                let vod = result.list.into_iter().next()?;
                Some((source, vod))
            })
            .collect::<Vec<_>>();
        Ok(Loaded::DetailSources(results))
    })
}

/// 一条跨站搜索结果。
#[derive(Debug, Clone)]
pub struct SearchHit {
    pub site: Site,
    pub vod: Vod,
}

/// 单站搜索：JS 插件站点走 `js_spider`，其余直接请求站点；失败返回 `None`。
#[cfg(not(target_arch = "wasm32"))]
fn search_site(site: Site, keyword: &str) -> Option<(Site, VodResult)> {
    let result = if pholix_spider::plain::is_spider(&site) {
        js_spider::search(&site, keyword).ok()?
    } else {
        let site = request_site(site.clone());
        let query = pholix_spider::plain::search_query(&site, keyword, false, "1").ok()?;
        with_client(|client| {
            let result = pholix_spider::plain::fetch_result(client, &query, &site)?;
            pholix_spider::plain::fetch_pic(client, &site, result)
        })
        .ok()?
    };
    Some((site, result))
}

/// 并发搜索所有可搜索的普通站点，结果按站点顺序合并；单站失败不影响其它站。
#[cfg(not(target_arch = "wasm32"))]
pub fn search_all(
    sites: Vec<Site>,
    keyword: String,
    wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let targets: Vec<Site> = sites
            .into_iter()
            .filter(|site| site.searchable != Some(0))
            .collect();
        let mut hits: Vec<SearchHit> = Vec::new();
        std::thread::scope(|scope| {
            let handles: Vec<_> = targets
                .into_iter()
                .map(|site| {
                    let keyword = keyword.clone();
                    scope.spawn(move || guarded(|| None, || search_site(site, &keyword)))
                })
                .collect();
            for handle in handles {
                let Ok(Some((site, result))) = handle.join() else {
                    continue;
                };
                hits.extend(result.list.into_iter().map(|vod| SearchHit {
                    site: site.clone(),
                    vod,
                }));
            }
        });
        Ok(Loaded::Search(hits))
    })
}

/// 流式跨站搜索：任一站点返回即上屏，慢站不阻塞首屏；总等待上限 [`SEARCH_DEADLINE`]。
#[cfg(not(target_arch = "wasm32"))]
pub fn search_all_stream(
    sites: Vec<Site>,
    keyword: String,
    wake: Option<Waker>,
) -> Option<Receiver<SearchEvent>> {
    let targets: Vec<Site> = sites
        .into_iter()
        .filter(|site| site.searchable != Some(0))
        .collect();
    let (event_tx, event_rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("pholix-search".to_owned())
        .spawn(move || {
            let (site_tx, site_rx) = mpsc::channel::<Vec<SearchHit>>();
            for site in targets {
                let keyword = keyword.clone();
                let site_tx = site_tx.clone();
                let _ = std::thread::Builder::new()
                    .name("pholix-search-site".to_owned())
                    .spawn(move || {
                        let Some((site, result)) = guarded(|| None, || search_site(site, &keyword))
                        else {
                            return;
                        };
                        let hits: Vec<SearchHit> = result
                            .list
                            .into_iter()
                            .map(|vod| SearchHit {
                                site: site.clone(),
                                vod,
                            })
                            .collect();
                        if !hits.is_empty() {
                            let _ = site_tx.send(hits);
                        }
                    });
            }
            drop(site_tx);
            let deadline = std::time::Instant::now() + SEARCH_DEADLINE;
            loop {
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    break;
                }
                match site_rx.recv_timeout(remaining) {
                    Ok(hits) => {
                        if event_tx.send(SearchEvent::Batch(hits)).is_err() {
                            break;
                        }
                        if let Some(wake) = &wake {
                            wake();
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = event_tx.send(SearchEvent::Done);
            if let Some(wake) = &wake {
                wake();
            }
        })
        .ok()?;
    Some(event_rx)
}

/// 浏览器目标按站点顺序搜索：单线程 wasm 无法开并发线程。
#[cfg(target_arch = "wasm32")]
pub fn search_all(
    sites: Vec<Site>,
    keyword: String,
    wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let mut hits: Vec<SearchHit> = Vec::new();
        for site in sites.into_iter().filter(|site| site.searchable != Some(0)) {
            if pholix_spider::plain::is_spider(&site) {
                continue;
            }
            let site = request_site(site);
            let Some(query) = pholix_spider::plain::search_query(&site, &keyword, false, "1").ok()
            else {
                continue;
            };
            let Ok(result) = with_client(|client| {
                let result = pholix_spider::plain::fetch_result(client, &query, &site)?;
                pholix_spider::plain::fetch_pic(client, &site, result)
            }) else {
                continue;
            };
            hits.extend(result.list.into_iter().map(|vod| SearchHit {
                site: site.clone(),
                vod,
            }));
        }
        Ok(Loaded::Search(hits))
    })
}

/// 浏览器单线程流式搜索：逐站点顺序发送批次，结束后发送 `Done`。
#[cfg(target_arch = "wasm32")]
pub fn search_all_stream(
    sites: Vec<Site>,
    keyword: String,
    wake: Option<Waker>,
) -> Option<Receiver<SearchEvent>> {
    let (tx, rx) = mpsc::channel();
    for site in sites.into_iter().filter(|site| site.searchable != Some(0)) {
        if pholix_spider::plain::is_spider(&site) {
            continue;
        }
        let site = request_site(site);
        let Some(query) = pholix_spider::plain::search_query(&site, &keyword, false, "1").ok()
        else {
            continue;
        };
        let Ok(result) = with_client(|client| {
            let result = pholix_spider::plain::fetch_result(client, &query, &site)?;
            pholix_spider::plain::fetch_pic(client, &site, result)
        }) else {
            continue;
        };
        let hits: Vec<SearchHit> = result
            .list
            .into_iter()
            .map(|vod| SearchHit {
                site: site.clone(),
                vod,
            })
            .collect();
        if !hits.is_empty() {
            tx.send(SearchEvent::Batch(hits)).ok()?;
        }
    }
    tx.send(SearchEvent::Done).ok()?;
    if let Some(wake) = wake {
        wake();
    }
    Some(rx)
}

/// 当前构建能否运行该点播源：直连站点总是支持；type 3 仅支持 JS/Python 插件。
#[must_use]
pub fn site_supported(site: &Site) -> bool {
    if !pholix_spider::plain::is_spider(site) {
        return true;
    }
    if cfg!(target_arch = "wasm32") {
        return false;
    }
    match pholix_spider::SpiderKind::detect(&site.api) {
        Some(pholix_spider::SpiderKind::JavaScript | pholix_spider::SpiderKind::Python) => true,
        // Jar 插件需要 `site.jar`；未加密的 DEX 由 `pholix-jar` 的进程内 dexvm 运行。
        Some(pholix_spider::SpiderKind::Java) => !site.jar.trim().is_empty(),
        // Node 站点在进程内跑 bundle：`node:<url>`，或 `ext` 本身是 bundle 地址。
        Some(pholix_spider::SpiderKind::Node) => node_bundle_url(site).is_ok(),
        _ => false,
    }
}

/// `api` 去掉 `node:` 前缀后的内容（没有 `node:` 前缀时为空串）。
fn node_api(site: &Site) -> &str {
    site.api
        .strip_prefix("node:")
        .map(str::trim)
        .unwrap_or_default()
}

/// 去掉 URL 路径末端的 `.md5`，保留查询串与片段。
pub(crate) fn strip_md5_suffix(url: &str) -> String {
    let split = url.find(['?', '#']).unwrap_or(url.len());
    let (path, rest) = url.split_at(split);
    match path.strip_suffix(".md5") {
        Some(stripped) => format!("{stripped}{rest}"),
        None => url.to_owned(),
    }
}

/// `node:` 站点 bundle 地址：优先取 node 多站点配置展开时记下的 `bundle`，其次 `api` 去掉
/// `node:` 前缀后的 http(s) 地址，再次 `ext`；node 配置地址以 `index.js.md5` 结尾，
/// 这里去掉 `.md5` 指向实际 bundle。
pub fn node_bundle_url(site: &Site) -> Result<String, pholix_spider::SpiderError> {
    let bundle = site.bundle.trim();
    if bundle.starts_with("http://") || bundle.starts_with("https://") {
        return Ok(strip_md5_suffix(bundle));
    }
    let api = node_api(site);
    let url = if api.starts_with("http://") || api.starts_with("https://") {
        api.to_owned()
    } else {
        let ext = site.ext.trim();
        if ext.starts_with("http://") || ext.starts_with("https://") {
            ext.to_owned()
        } else {
            return Err(pholix_spider::SpiderError::new(pholix_ui::t!(
                "catalog.node_unsupported"
            )));
        }
    };
    Ok(strip_md5_suffix(&url))
}

/// `node:` 站点的 HTTP 路由前缀：`api = node:/spider/ffm3u8/3` → `/spider/ffm3u8/3`；
/// `api` 本身是 bundle URL 时为空串（根路由）。
#[must_use]
pub fn node_route_prefix(site: &Site) -> String {
    let api = node_api(site);
    if api.starts_with("http://") || api.starts_with("https://") {
        return String::new();
    }
    let path = api
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('/');
    if path.is_empty() {
        String::new()
    } else if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    }
}

/// 调用 type 1 JSON 解析服务：`<parse.url><web_url>`，返回 `url` 或 `data.url`。
///
/// 请求头优先级保持一致：响应里的 `header` → 解析器 `ext.header` → 站点请求头。
pub fn parse_json(
    parse: pholix_core::model::Parse,
    web_url: String,
    headers: std::collections::BTreeMap<String, String>,
    wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let request_url = format!("{}{}", convert_url(&parse.url), web_url);
        let mut options = pholix_net::options::RequestOptions::default();
        for (name, value) in &headers {
            options.headers.insert(name.clone(), value.clone());
        }
        for (name, value) in parse.ext.iter().flat_map(|ext| &ext.header) {
            options.headers.insert(name.clone(), value.clone());
        }
        let mut request = pholix_net::http::Request::new(request_url);
        request.options = options;
        let response = with_client(|client| {
            client
                .execute(&request)
                .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))
        })?;
        let body = response.text();
        let value: serde_json::Value = serde_json::from_str(&body)
            .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))?;
        let url = value
            .get("url")
            .and_then(serde_json::Value::as_str)
            .filter(|url| !url.is_empty())
            .or_else(|| {
                value
                    .get("data")
                    .and_then(|data| data.get("url"))
                    .and_then(serde_json::Value::as_str)
            })
            .filter(|url| !url.is_empty())
            .ok_or_else(|| pholix_spider::SpiderError::new("解析服务没有返回地址"))?;
        let mut header = std::collections::BTreeMap::new();
        if let Some(object) = value.get("header").and_then(serde_json::Value::as_object) {
            for (name, value) in object {
                if let Some(value) = value.as_str() {
                    header.insert(name.clone(), value.to_owned());
                }
            }
        }
        if header.is_empty() {
            for (name, value) in parse.ext.iter().flat_map(|ext| &ext.header) {
                header.insert(name.clone(), value.clone());
            }
        }
        if header.is_empty() {
            header = headers;
        }
        Ok(Loaded::Parsed {
            url: url.to_owned(),
            header,
        })
    })
}

/// 分享页/播放页的嗅探上限：只读前 256 KiB 的 HTML，够拿到页面里的媒体地址。
const SNIFF_BODY_LIMIT: usize = 256 * 1024;

/// 抓取疑似播放页/分享页的地址，从 HTML 源码里找出真正的媒体地址。
///
/// 社区采集站的剧集地址常常是 `/share/<id>` 这样的播放页（`<script>` 里藏
/// `const url = "/xxx/index.m3u8?sign=…"`），直接交给播放器只会报「没有音轨」。
/// 这里先抓一层页面：HTML 里找到 `.m3u8/.mp4/...` 就换成该地址；返回的不是 HTML
/// （直接就是媒体流）则原样交给播放器。
pub fn sniff_media(
    page_url: String,
    headers: std::collections::BTreeMap<String, String>,
    wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let mut options = pholix_net::options::RequestOptions::default();
        for (name, value) in &headers {
            options.headers.insert(name.clone(), value.clone());
        }
        let mut request = pholix_net::http::Request::new(page_url.clone());
        request.options = options;
        let content_type;
        let body;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut stream = with_client(|client| {
                client
                    .open_stream(&request)
                    .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))
            })?;
            if !(200..300).contains(&stream.status) {
                return Err(pholix_spider::SpiderError::new(format!(
                    "HTTP {}",
                    stream.status
                )));
            }
            content_type = stream
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
                .and_then(|(_, values)| values.first())
                .map(|value| value.to_ascii_lowercase())
                .unwrap_or_default();
            // 声明不是文本页面的响应（视频流、二进制）不必读正文：原样交给播放器。
            if !content_type.is_empty()
                && !content_type.contains("html")
                && !content_type.contains("text/plain")
                && !content_type.contains("json")
            {
                return Ok(Loaded::Parsed {
                    url: page_url,
                    header: headers,
                });
            }
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 8192];
            while bytes.len() < SNIFF_BODY_LIMIT {
                let read = stream
                    .read(&mut buffer)
                    .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))?;
                if read == 0 {
                    break;
                }
                bytes.extend_from_slice(&buffer[..read]);
            }
            body = String::from_utf8_lossy(&bytes).into_owned();
        }
        #[cfg(target_arch = "wasm32")]
        {
            let response = with_client(|client| {
                client
                    .execute(&request)
                    .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))
            })?;
            content_type = response
                .header("content-type")
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            body = response.text();
        }
        let _ = &content_type;
        if let Some(media) = extract_media_url(&page_url, &body) {
            return Ok(Loaded::Parsed {
                url: media,
                header: headers,
            });
        }
        if body.trim_start().starts_with('<') {
            return Err(pholix_spider::SpiderError::new(
                "页面里没有找到可播放的视频地址",
            ));
        }
        Ok(Loaded::Parsed {
            url: page_url,
            header: headers,
        })
    })
}

/// 分享页里常见的媒体扩展名，按优先级依次找。
const MEDIA_SUFFIXES: [&str; 4] = [".m3u8", ".mp4", ".flv", ".mkv"];

/// 从 HTML 源码里找第一个可播放的媒体地址；相对路径按页面地址补全。
fn extract_media_url(base: &str, html: &str) -> Option<String> {
    let bytes = html.as_bytes();
    for suffix in MEDIA_SUFFIXES {
        let mut from = 0;
        while let Some(offset) = html.get(from..).and_then(|rest| rest.find(suffix)) {
            let start = from + offset;
            let end = start + suffix.len();
            let right = end
                + bytes[end..]
                    .iter()
                    .take_while(|b| {
                        !matches!(
                            b,
                            b'"' | b'\''
                                | b' '
                                | b'<'
                                | b'>'
                                | b')'
                                | b'\\'
                                | b'\n'
                                | b'\r'
                                | b'}'
                                | b']'
                                | b','
                        )
                    })
                    .count();
            let left = bytes[..start]
                .iter()
                .rev()
                .take_while(|b| {
                    !matches!(
                        b,
                        b'"' | b'\''
                            | b' '
                            | b'<'
                            | b'>'
                            | b'('
                            | b'{'
                            | b'['
                            | b','
                            | b'='
                            | b'\\'
                            | b'\n'
                            | b'\r'
                    )
                })
                .count();
            let raw = &html[start - left..right];
            if let Some(url) = resolve_media_url(base, raw) {
                return Some(url);
            }
            from = end;
        }
    }
    None
}

/// 候选地址补全：绝对地址原样，协议相对补 https，其它按页面地址拼接。
fn resolve_media_url(base: &str, raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with("http://") || raw.starts_with("https://") {
        return Some(raw.to_owned());
    }
    if let Some(rest) = raw.strip_prefix("//") {
        return Some(format!("https://{rest}"));
    }
    url::Url::parse(base)
        .ok()?
        .join(raw)
        .ok()
        .map(|url| url.to_string())
}

/// 直播源 JS 插件：`live.api` 非空时调用 `spider.liveContent(live.url)`。
///
/// # Errors
/// 非 JS 插件、缺少运行时或插件调用失败。
pub fn live_content(live: &pholix_live::model::Live) -> Result<String, pholix_spider::SpiderError> {
    if pholix_spider::SpiderKind::detect(&live.api) != Some(pholix_spider::SpiderKind::JavaScript) {
        return Err(pholix_spider::SpiderError::new("直播源插件仅支持 JS"));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let site = Site {
            key: live.name.clone(),
            name: live.name.clone(),
            api: convert_url(&live.api),
            ext: convert_url(&live.ext),
            kind: Some(3),
            header: live.header.clone(),
            ..Site::default()
        };
        js_spider::live(&site, &live.url)
    }
    #[cfg(target_arch = "wasm32")]
    {
        Err(pholix_spider::SpiderError::new(
            "Web 宿主暂不支持 JS 插件站点",
        ))
    }
}

/// type 4 站点的 `playerContent`；其它类型由调用方直接播放剧集地址。
pub fn player(
    site: Site,
    flag: String,
    id: String,
    wake: Option<Waker>,
) -> Option<Receiver<Loaded>> {
    spawn(wake, move || {
        let site_header = site.header.clone();
        let mut result = if pholix_spider::plain::is_spider(&site) || site.api.starts_with("csp_") {
            #[cfg(not(target_arch = "wasm32"))]
            {
                js_spider::player(&site, &flag, &id)?
            }
            #[cfg(target_arch = "wasm32")]
            {
                return Err(pholix_spider::SpiderError::new(
                    "Web 宿主暂不支持 JS / jar 插件站点",
                ));
            }
        } else {
            let site = request_site(site);
            let query = pholix_spider::plain::player_query(&site, &flag, &id)?
                .ok_or_else(|| pholix_spider::SpiderError::new("站点不需要 playerContent"))?;
            with_client(|client| pholix_spider::plain::fetch_result(client, &query, &site))?
        };
        // 载荷没有请求头时回退站点头。
        if result.header.is_empty() {
            result.header = site_header;
        }
        Ok(Loaded::Play(Box::new(result)))
    })
}

/// 把播放回报交给 type 3 插件的 `action`；返回响应里的 `code`。
#[cfg(not(target_arch = "wasm32"))]
pub fn report(
    site: Site,
    payload: String,
    tx: mpsc::Sender<Result<i32, String>>,
    wake: Option<Waker>,
) {
    let _ = std::thread::Builder::new()
        .name("pholix-report".to_owned())
        .spawn(move || {
            let result = js_spider::action(&site, &payload).map_err(|error| error.to_string());
            let _ = tx.send(result.and_then(|text| response_code(&text)));
            if let Some(wake) = wake {
                wake();
            }
        });
}

/// 读取插件 `action` 响应里的 `code`；数字或字符串均可。
#[cfg(not(target_arch = "wasm32"))]
fn response_code(text: &str) -> Result<i32, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("播放回报响应不是 JSON：{error}"))?;
    value
        .get("code")
        .and_then(|code| {
            code.as_i64()
                .map(|code| code as i32)
                .or_else(|| code.as_str().and_then(|code| code.parse().ok()))
        })
        .ok_or_else(|| "播放回报响应缺少 code".to_owned())
}

/// 无 rquickjs 绑定的平台占位：报明确的平台缺口而不是静默失败。
#[cfg(all(
    not(target_arch = "wasm32"),
    not(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "windows",
        target_os = "android",
        target_os = "ios"
    ))
))]
mod js_spider {
    use std::collections::BTreeMap;

    use pholix_core::model::{Result as VodResult, Site};
    use pholix_spider::SpiderError;

    fn unavailable() -> Result<VodResult, SpiderError> {
        Err(SpiderError::new(
            "该平台暂无 JS 插件运行时（rquickjs 无 Android/iOS 绑定）",
        ))
    }

    pub fn home(_site: &Site) -> Result<VodResult, SpiderError> {
        unavailable()
    }

    pub fn category(
        _site: &Site,
        _tid: &str,
        _page: &str,
        _extend: &BTreeMap<String, String>,
    ) -> Result<VodResult, SpiderError> {
        unavailable()
    }

    pub fn detail(_site: &Site, _id: &str) -> Result<VodResult, SpiderError> {
        unavailable()
    }

    pub fn search(_site: &Site, _keyword: &str) -> Result<VodResult, SpiderError> {
        unavailable()
    }

    pub fn live(_site: &Site, _url: &str) -> Result<String, SpiderError> {
        unavailable()
    }

    pub fn player(_site: &Site, _flag: &str, _id: &str) -> Result<VodResult, SpiderError> {
        unavailable()
    }

    pub fn action(_site: &Site, _action: &str) -> Result<String, SpiderError> {
        unavailable()
    }
}

/// 应用数据目录：`PHOLIX_DATA_DIR` → `$HOME/.local/share/pholix` → Android 私有目录。
#[cfg(all(
    not(target_arch = "wasm32"),
    any(
        target_os = "macos",
        target_os = "linux",
        target_os = "windows",
        target_os = "android",
        target_os = "ios"
    )
))]
pub(crate) fn data_dir() -> Option<std::path::PathBuf> {
    if let Ok(path) = std::env::var("PHOLIX_DATA_DIR")
        && !path.trim().is_empty()
    {
        return Some(std::path::PathBuf::from(path));
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return Some(std::path::PathBuf::from(home).join(".local/share/pholix"));
    }
    Some(std::path::PathBuf::from(
        "/data/user/0/dev.pholix.app/files",
    ))
}

/// 插件缓存状态；`cached` 为假时其余字段无意义。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PluginCache {
    pub(crate) cached: bool,
    pub(crate) fresh: bool,
    pub(crate) size: u64,
}

/// 读取 type 3 站点的磁盘缓存状态；Web 没有插件缓存。
pub(crate) fn plugin_cache(api: &str) -> PluginCache {
    #[cfg(all(
        not(target_arch = "wasm32"),
        any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows",
            target_os = "android",
            target_os = "ios"
        )
    ))]
    {
        js_spider::cache_status(api).map_or_else(PluginCache::default, |(fresh, size)| {
            PluginCache {
                cached: true,
                fresh,
                size,
            }
        })
    }
    #[cfg(not(all(
        not(target_arch = "wasm32"),
        any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows",
            target_os = "android",
            target_os = "ios"
        )
    )))]
    {
        let _ = api;
        PluginCache::default()
    }
}

/// 清除插件缓存；返回是否真的删除了磁盘目录。
pub(crate) fn clear_plugin(api: &str) -> bool {
    #[cfg(all(
        not(target_arch = "wasm32"),
        any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows",
            target_os = "android",
            target_os = "ios"
        )
    ))]
    {
        js_spider::clear(api)
    }
    #[cfg(not(all(
        not(target_arch = "wasm32"),
        any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows",
            target_os = "android",
            target_os = "ios"
        )
    )))]
    {
        let _ = api;
        false
    }
}

/// 插件崩溃日志尾部；Web 为空。
pub(crate) fn plugin_crashes(limit: usize) -> Vec<String> {
    #[cfg(all(
        not(target_arch = "wasm32"),
        any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows",
            target_os = "android",
            target_os = "ios"
        )
    ))]
    {
        js_spider::crashes(limit)
    }
    #[cfg(not(all(
        not(target_arch = "wasm32"),
        any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows",
            target_os = "android",
            target_os = "ios"
        )
    )))]
    {
        let _ = limit;
        Vec::new()
    }
}

/// type 3 站点：下载 JS 插件源码，按站点复用实例（`local` 持久化在应用数据目录）。
#[cfg(all(
    not(target_arch = "wasm32"),
    any(
        target_os = "macos",
        target_os = "linux",
        target_os = "windows",
        target_os = "android",
        target_os = "ios"
    )
))]
mod js_spider {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, OnceLock};

    use sha2::{Digest, Sha256};

    use pholix_core::model::{Result as VodResult, Site};
    use pholix_js::spider::{JsSpider, JsSpiderOptions};
    use pholix_spider::Spider;
    use pholix_spider::SpiderError;

    /// 实例表里的具体运行时；`danmaku`（`spider://` 弹幕源）只有 JS 插件实现。
    enum SharedSpider {
        Js(JsSpider),
        Py(pholix_py::PySpider),
        Jar(pholix_jar::JarSpider),
        Node(pholix_js::spider::NodeSpider),
    }

    impl SharedSpider {
        fn spider(&mut self) -> &mut dyn Spider {
            match self {
                Self::Js(spider) => spider,
                Self::Py(spider) => spider,
                Self::Jar(spider) => spider,
                Self::Node(spider) => spider,
            }
        }
    }

    type Shared = Arc<Mutex<SharedSpider>>;

    fn instances() -> &'static Mutex<BTreeMap<String, Shared>> {
        static INSTANCES: OnceLock<Mutex<BTreeMap<String, Shared>>> = OnceLock::new();
        INSTANCES.get_or_init(|| Mutex::new(BTreeMap::new()))
    }

    fn sources() -> &'static Mutex<BTreeMap<String, String>> {
        static SOURCES: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();
        SOURCES.get_or_init(|| Mutex::new(BTreeMap::new()))
    }

    /// 站点代理的登记表：宿主代理服务按 `siteKey` 在这里找站点实例。
    /// 只在 Android 上有内容（代理服务依赖 Java 的 `proxy(Map)`）。
    #[cfg(target_os = "android")]
    pub(crate) fn proxy_registry() -> &'static Arc<pholix_server::proxy::Registry> {
        static REGISTRY: OnceLock<Arc<pholix_server::proxy::Registry>> = OnceLock::new();
        REGISTRY.get_or_init(|| Arc::new(pholix_server::proxy::Registry::default()))
    }

    fn site_key(site: &Site) -> String {
        if site.key.is_empty() {
            site.api.clone()
        } else {
            site.key.clone()
        }
    }

    fn hex(bytes: &[u8]) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            out.push(char::from(DIGITS[usize::from(byte >> 4)]));
            out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
        }
        out
    }

    fn sha256_hex(text: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(text.as_bytes());
        hex(&hasher.finalize())
    }

    fn now_secs() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs())
    }

    /// 插件安装根目录：`<data>/spider/`。
    pub(super) fn plugin_root() -> Option<PathBuf> {
        super::data_dir().map(|dir| dir.join("spider"))
    }

    fn plugin_dir(root: &Path, api: &str) -> PathBuf {
        root.join(sha256_hex(api))
    }

    /// 磁盘缓存命中时同时给出是否在 24 小时有效期内。
    pub(super) struct CachedPlugin {
        pub(super) source: String,
        pub(super) fresh: bool,
    }

    /// 读取 `source.js` 与 `manifest.json`；哈希不符或清单缺字段都视为未缓存。
    pub(super) fn read_plugin_cache(root: &Path, api: &str) -> Option<CachedPlugin> {
        let dir = plugin_dir(root, api);
        let source = std::fs::read_to_string(dir.join("source.js")).ok()?;
        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).ok()?).ok()?;
        if manifest.get("url").and_then(serde_json::Value::as_str) != Some(api)
            || manifest.get("sha256").and_then(serde_json::Value::as_str)
                != Some(&sha256_hex(&source))
        {
            return None;
        }
        let fetched_at = manifest
            .get("fetchedAt")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        Some(CachedPlugin {
            fresh: now_secs().saturating_sub(fetched_at) < 86_400,
            source,
        })
    }

    /// 原子写入插件源码与清单；同一 URL 只保留最新哈希目录。
    pub(super) fn write_plugin_cache(
        root: &Path,
        api: &str,
        site_key: &str,
        source: &str,
    ) -> std::io::Result<()> {
        let dir = plugin_dir(root, api);
        std::fs::create_dir_all(&dir)?;
        let hash = sha256_hex(source);
        atomic_write(&dir.join("source.js"), source.as_bytes())?;
        let manifest = serde_json::json!({
            "url": api,
            "siteKey": site_key,
            "sha256": hash,
            "size": source.len(),
            "fetchedAt": now_secs(),
        });
        atomic_write(&dir.join("manifest.json"), manifest.to_string().as_bytes())
    }

    /// 插件管理页需要的缓存状态：是否有效、源码字节数。
    pub(super) fn cache_status(api: &str) -> Option<(bool, u64)> {
        let root = plugin_root()?;
        let cached = read_plugin_cache(&root, api)?;
        let size = std::fs::metadata(plugin_dir(&root, api).join("source.js"))
            .map_or(0, |meta| meta.len());
        Some((cached.fresh, size))
    }

    /// 清除一个插件的磁盘缓存与进程内实例；下次访问重新下载。
    pub(super) fn clear(api: &str) -> bool {
        if let Ok(mut sources) = sources().lock() {
            sources.remove(api);
        }
        if let Ok(mut instances) = instances().lock() {
            instances.remove(api);
        }
        let Some(root) = plugin_root() else {
            return false;
        };
        std::fs::remove_dir_all(plugin_dir(&root, api)).is_ok()
    }

    /// 最近若干条插件崩溃日志（旧→新）；文件不存在返回空。
    pub(super) fn crashes(limit: usize) -> Vec<String> {
        let Some(root) = plugin_root() else {
            return Vec::new();
        };
        let Ok(text) = std::fs::read_to_string(root.join("spider-crash.log")) else {
            return Vec::new();
        };
        let lines: Vec<&str> = text.lines().collect();
        let start = lines.len().saturating_sub(limit);
        lines[start..]
            .iter()
            .map(|line| (*line).to_owned())
            .collect()
    }

    fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let temp = path.with_extension("tmp");
        std::fs::write(&temp, bytes)?;
        #[cfg(windows)]
        let _ = std::fs::remove_file(path);
        std::fs::rename(&temp, path).inspect_err(|_| {
            let _ = std::fs::remove_file(&temp);
        })
    }

    /// 插件加载/调用失败追加到 `<data>/spider/spider-crash.log`。
    pub(super) fn append_crash_log(root: &Path, api: &str, message: &str) {
        use std::io::Write;
        let _ = std::fs::create_dir_all(root);
        let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(root.join("spider-crash.log"))
        else {
            return;
        };
        let _ = writeln!(file, "{} {api} {message}", now_secs());
    }

    fn source_text(site: &Site, key: &str) -> Result<String, SpiderError> {
        let cached = sources()
            .lock()
            .map_err(|_| SpiderError::new("JS 源码缓存已损坏"))?
            .get(&site.api)
            .cloned();
        if let Some(source) = cached {
            return Ok(source);
        }
        let root = plugin_root();
        let disk = root
            .as_deref()
            .and_then(|root| read_plugin_cache(root, &site.api));
        if let Some(cached) = disk.as_ref().filter(|cached| cached.fresh) {
            return Ok(cached.source.clone());
        }
        let (api, _md5) = pholix_spider::split_md5(&site.api);
        let fetch_api = super::convert_url(api);
        if !(fetch_api.starts_with("http://") || fetch_api.starts_with("https://")) {
            return Err(SpiderError::new(pholix_ui::tf!(
                "catalog.invalid_plugin_url",
                ("api", &api)
            )));
        }
        let source = match super::with_client(|client| {
            client
                .get_text(&fetch_api)
                .map_err(|error| SpiderError::new(error.to_string()))
        }) {
            Ok(source) => {
                if let Some(root) = root.as_deref() {
                    let _ = write_plugin_cache(root, &site.api, key, &source);
                }
                source
            }
            Err(error) => match disk {
                Some(cached) => cached.source,
                None => return Err(error),
            },
        };
        sources()
            .lock()
            .map_err(|_| SpiderError::new("插件源码缓存已损坏"))?
            .insert(site.api.clone(), source.clone());
        Ok(source)
    }

    fn jars() -> &'static Mutex<BTreeMap<String, Vec<u8>>> {
        static JARS: OnceLock<Mutex<BTreeMap<String, Vec<u8>>>> = OnceLock::new();
        JARS.get_or_init(|| Mutex::new(BTreeMap::new()))
    }

    /// JAR 字节：内存缓存 → 磁盘缓存 `<data>/spider/jar/<sha256(url)>.jar` → 下载。
    ///
    /// 配置里的地址常带 `;md5;<hex>`：下载只用前半段，有校验值就逐个字节核对；
    /// 磁盘缓存校验不过时删掉重下，保证重跑与崩溃后恢复得到同一份 JAR。
    /// Android：把 ART 的 `JavaVM` 与 `Application` 上下文交给 Jar 宿主（进程内一次）。
    #[cfg(target_os = "android")]
    fn install_art_runtime() -> Result<(), SpiderError> {
        if pholix_jar::art::runtime_ready() {
            return Ok(());
        }
        let (vm, context) = pholix_platform::android::art_runtime().map_err(SpiderError::new)?;
        pholix_jar::art::install_runtime(vm, context).map_err(SpiderError::new)?;
        start_proxy_server();
        Ok(())
    }

    /// 起宿主侧代理服务（站点把播放地址指向 `127.0.0.1:9978/proxy?…`），进程内只起一次。
    ///
    /// 站点探测 9978–9999 整段，所以每个端口都要有服务；被占用的端口跳过并记进日志。
    /// 服务句柄留在进程里不 drop，直到进程退出。
    #[cfg(target_os = "android")]
    fn start_proxy_server() {
        static SERVERS: OnceLock<std::sync::Mutex<Vec<pholix_server::Server>>> = OnceLock::new();
        if SERVERS
            .get_or_init(Default::default)
            .lock()
            .is_ok_and(|servers| !servers.is_empty())
        {
            return;
        }
        let (servers, failed) = pholix_server::proxy::start(Arc::clone(proxy_registry()));
        let message = if failed.is_empty() {
            format!("站点代理服务已启动，监听 {} 个端口", servers.len())
        } else {
            let ports: Vec<String> = failed.iter().map(|(port, _)| port.to_string()).collect();
            format!(
                "站点代理服务已启动 {} 个端口，未绑上：{}",
                servers.len(),
                ports.join("、")
            )
        };
        if let Ok(mut held) = SERVERS.get_or_init(Default::default).lock() {
            *held = servers;
        }
        append_crash_log(&plugin_root().unwrap_or_default(), "proxy", &message);
    }

    fn jar_bytes(site: &Site) -> Result<Vec<u8>, SpiderError> {
        let raw = site.jar.trim();
        let (url, expected) = pholix_spider::split_md5(raw);
        if url.is_empty() {
            return Err(SpiderError::new(pholix_ui::t!("catalog.java_unsupported")));
        }
        if let Some(jar) = jars()
            .lock()
            .map_err(|_| SpiderError::new("JAR 缓存已损坏"))?
            .get(raw)
        {
            return Ok(jar.clone());
        }
        let disk_path =
            plugin_root().map(|root| root.join("jar").join(format!("{}.jar", sha256_hex(url))));
        let cached = disk_path
            .as_deref()
            .and_then(|path| match std::fs::read(path) {
                Ok(bytes) if md5_matches(&bytes, expected) => Some(bytes),
                Ok(_) => {
                    let _ = std::fs::remove_file(path);
                    None
                }
                Err(_) => None,
            });
        let jar = match cached {
            Some(bytes) => bytes,
            None => {
                let fetch = super::convert_url(url);
                if !(fetch.starts_with("http://") || fetch.starts_with("https://")) {
                    return Err(SpiderError::new(pholix_ui::tf!(
                        "catalog.invalid_plugin_url",
                        ("api", &url)
                    )));
                }
                let bytes = super::with_client(|client| {
                    let response = client
                        .execute(&pholix_net::http::Request::new(&fetch))
                        .map_err(|error| SpiderError::new(error.to_string()))?;
                    if !response.is_success() {
                        return Err(SpiderError::new(format!(
                            "JAR 下载失败：HTTP {}",
                            response.status
                        )));
                    }
                    Ok(response.body)
                })?;
                if bytes.is_empty() {
                    return Err(SpiderError::new("JAR 内容为空"));
                }
                // 与 TVBox 一致：`;md5;` 只当缓存版本标记，下载到的字节即使对不上也照用；
                // 伪装成图片的 JAR 常被 CDN 转码，硬校验会把可用源判死。
                if let Some(path) = disk_path.as_deref()
                    && let Some(dir) = path.parent()
                {
                    let _ = std::fs::create_dir_all(dir);
                    let _ = atomic_write(path, &bytes);
                }
                bytes
            }
        };
        jars()
            .lock()
            .map_err(|_| SpiderError::new("JAR 缓存已损坏"))?
            .insert(raw.to_owned(), jar.clone());
        Ok(jar)
    }

    fn md5_hex(bytes: &[u8]) -> String {
        use md5::{Digest as _, Md5};
        let mut hasher = Md5::new();
        hasher.update(bytes);
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// 磁盘缓存的新鲜度：没有校验值视为通过；有则只接受 32 位十六进制且逐字节一致。
    fn md5_matches(bytes: &[u8], expected: Option<&str>) -> bool {
        expected.is_none_or(|expected| {
            expected.len() == 32 && expected.eq_ignore_ascii_case(&md5_hex(bytes))
        })
    }

    fn instance(site: &Site) -> Result<Shared, SpiderError> {
        let key = site_key(site);
        if let Some(spider) = instances()
            .lock()
            .map_err(|_| SpiderError::new("插件实例表已损坏"))?
            .get(&key)
        {
            return Ok(Arc::clone(spider));
        }
        let kind = pholix_spider::SpiderKind::detect(&site.api).ok_or_else(|| {
            SpiderError::new(pholix_ui::tf!(
                "catalog.invalid_plugin_url",
                ("api", &site.api)
            ))
        })?;
        match kind {
            pholix_spider::SpiderKind::Java => {
                #[cfg(target_os = "android")]
                install_art_runtime()?;
                let jar = jar_bytes(site)?;
                let spider = pholix_jar::JarSpider::spawn(
                    &jar,
                    pholix_jar::JarSpiderOptions {
                        api: site.api.clone(),
                        class: None,
                        init: Some(super::convert_url(&site.ext)),
                    },
                )
                .map_err(|error| {
                    if let Some(root) = plugin_root() {
                        append_crash_log(&root, &site.api, &error.to_string());
                    }
                    SpiderError::new(format!("Java 插件加载失败：{error}"))
                })?;
                #[cfg(target_os = "android")]
                {
                    let handle = spider.proxy_handle();
                    proxy_registry().register(
                        &key,
                        Arc::new(move |params| {
                            let (status, mime, headers, stream) =
                                handle.proxy(params).map_err(|error| error.to_string())?;
                            // 状态码在进响应层之前校验一次：范围外的值在这里报出来，带原值。
                            let status = pholix_server::proxy::StatusCode::new(status)
                                .ok_or_else(|| format!("站点 proxy 返回了非法状态码 {status}"))?;
                            // 站点没给流（`null`）就回空正文，状态码与头照常生效。
                            let body = stream
                                .map(|stream| pholix_server::proxy::Body::Stream(Box::new(stream)))
                                .unwrap_or(pholix_server::proxy::Body::Bytes(Vec::new()));
                            Ok(pholix_server::proxy::ProxyReply {
                                status,
                                mime,
                                headers,
                                body: Some(body),
                            })
                        }),
                    );
                }
                let shared = Arc::new(Mutex::new(SharedSpider::Jar(spider)));
                instances()
                    .lock()
                    .map_err(|_| SpiderError::new("插件实例表已损坏"))?
                    .insert(key, Arc::clone(&shared));
                return Ok(shared);
            }
            pholix_spider::SpiderKind::Node => {
                let url = super::node_bundle_url(site)?;
                let mut bundle_site = site.clone();
                bundle_site.api.clone_from(&url);
                let source = source_text(&bundle_site, &key)?;
                let spider = pholix_js::spider::NodeSpider::spawn(
                    &source,
                    JsSpiderOptions {
                        site_key: key.clone(),
                        local_dir: super::data_dir(),
                        init: Some(site.ext.clone()),
                        url,
                        node_route: super::node_route_prefix(site),
                        timeout: pholix_js::spider::DEFAULT_TIMEOUT,
                    },
                )
                .map_err(|error| {
                    if let Some(root) = plugin_root() {
                        append_crash_log(&root, &site.api, &error.to_string());
                    }
                    SpiderError::new(format!("Node 插件加载失败：{error}"))
                })?;
                let shared = Arc::new(Mutex::new(SharedSpider::Node(spider)));
                instances()
                    .lock()
                    .map_err(|_| SpiderError::new("插件实例表已损坏"))?
                    .insert(key, Arc::clone(&shared));
                return Ok(shared);
            }
            pholix_spider::SpiderKind::JavaScript | pholix_spider::SpiderKind::Python => {}
        }
        let source = source_text(site, &key)?;
        let spider = match kind {
            pholix_spider::SpiderKind::Python => SharedSpider::Py(
                pholix_py::PySpider::spawn(
                    &source,
                    pholix_py::PySpiderOptions {
                        api: super::convert_url(&site.api),
                        site_key: key.clone(),
                        init: Some(super::convert_url(&site.ext)),
                    },
                )
                .map_err(|error| {
                    if let Some(root) = plugin_root() {
                        append_crash_log(&root, &site.api, &error.to_string());
                    }
                    SpiderError::new(format!("Python 插件加载失败：{error}"))
                })?,
            ),
            _ => SharedSpider::Js(
                JsSpider::spawn(
                    &source,
                    JsSpiderOptions {
                        site_key: key.clone(),
                        local_dir: super::data_dir(),
                        init: Some(super::convert_url(&site.ext)),
                        url: super::convert_url(&site.api),
                        node_route: String::new(),
                        timeout: pholix_js::spider::DEFAULT_TIMEOUT,
                    },
                )
                .map_err(|error| {
                    if let Some(root) = plugin_root() {
                        append_crash_log(&root, &site.api, &error.to_string());
                    }
                    SpiderError::new(format!("JS 插件加载失败：{error}"))
                })?,
            ),
        };
        let shared = Arc::new(Mutex::new(spider));
        instances()
            .lock()
            .map_err(|_| SpiderError::new("插件实例表已损坏"))?
            .insert(key, Arc::clone(&shared));
        Ok(shared)
    }

    pub fn proxy(site: &Site, params: &BTreeMap<String, String>) -> Result<String, SpiderError> {
        let params = params.clone();
        run(site, move |spider| spider.proxy(&params))
    }

    fn run<T>(
        site: &Site,
        call: impl FnOnce(&mut dyn Spider) -> Result<T, SpiderError>,
    ) -> Result<T, SpiderError> {
        let spider = instance(site)?;
        let mut guard = spider
            .lock()
            .map_err(|_| SpiderError::new("插件实例已损坏"))?;
        let result = call(guard.spider());
        let poisoned = matches!(&result, Err(error) if error.to_string().contains("需重建实例"));
        drop(guard);
        if poisoned {
            let key = site_key(site);
            if let Some(root) = plugin_root() {
                let message = result
                    .as_ref()
                    .err()
                    .map(std::string::ToString::to_string)
                    .unwrap_or_default();
                append_crash_log(&root, &site.api, &message);
            }
            if let Ok(mut map) = instances().lock() {
                map.remove(&key);
            }
        }
        result
    }

    fn parse(json: String) -> Result<VodResult, SpiderError> {
        serde_json::from_str(&json)
            .map_err(|error| SpiderError::new(format!("JS 结果解析失败：{error}")))
    }

    pub fn home(site: &Site) -> Result<VodResult, SpiderError> {
        let (home, video) = run(site, |spider| {
            let home = spider.home_content(true)?;
            let video = spider.home_video_content().unwrap_or_default();
            Ok((home, video))
        })?;
        let mut result = parse(home)?;
        let list = parse(video).map(|video| video.list).unwrap_or_default();
        if !list.is_empty() {
            result.list = list;
        }
        Ok(result)
    }

    pub fn category(
        site: &Site,
        tid: &str,
        page: &str,
        extend: &BTreeMap<String, String>,
    ) -> Result<VodResult, SpiderError> {
        run(site, |spider| {
            spider.category_content(tid, page, true, extend)
        })
        .and_then(parse)
    }

    pub fn detail(site: &Site, id: &str) -> Result<VodResult, SpiderError> {
        run(site, |spider| spider.detail_content(&[id.to_owned()])).and_then(parse)
    }

    pub fn search(site: &Site, keyword: &str) -> Result<VodResult, SpiderError> {
        let keyword = pholix_core::trans::for_lang(keyword, &site.lang);
        run(site, |spider| spider.search_content(&keyword, false, "1")).and_then(parse)
    }

    pub fn live(site: &Site, url: &str) -> Result<String, SpiderError> {
        run(site, |spider| spider.live_content(url))
    }

    /// 经已建好的站点实例调 `playerContent`；`instances()` 里 JS/Py/Jar/Node 实例都在，所以 jar 站点也走这里。
    pub(crate) fn player(site: &Site, flag: &str, id: &str) -> Result<VodResult, SpiderError> {
        run(site, |spider| spider.player_content(flag, id, &[])).and_then(parse)
    }

    pub fn action(site: &Site, action: &str) -> Result<String, SpiderError> {
        run(site, |spider| spider.action(action))
    }

    pub fn danmaku(
        site: &Site,
        id: &str,
    ) -> Result<pholix_js::spider::DanmakuSubscription, SpiderError> {
        let spider = instance(site)?;
        let mut guard = spider
            .lock()
            .map_err(|_| SpiderError::new("插件实例已损坏"))?;
        match &mut *guard {
            SharedSpider::Js(spider) => spider.danmaku(id),
            SharedSpider::Py(_) => Err(SpiderError::new("Python 插件不支持 spider:// 弹幕源")),
            SharedSpider::Jar(_) => Err(SpiderError::new("Java 插件不支持 spider:// 弹幕源")),
            SharedSpider::Node(_) => Err(SpiderError::new("Node 插件不支持 spider:// 弹幕源")),
        }
    }

    #[cfg(test)]
    mod tests {
        #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

        use std::io::{Read, Write};

        use super::*;

        const SOURCE: &str = "function homeContent() { return { list: [] }; }";
        const JAR: &[u8] = b"PK\x03\x04fake-jar-bytes";

        /// 回环服务：请求路径带 `;md5;` 时回 404，用来证明下载地址已去掉元数据。
        fn serve(body: &'static [u8]) -> String {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            std::thread::spawn(move || {
                for _ in 0..6 {
                    let Ok((mut socket, _)) = listener.accept() else {
                        return;
                    };
                    let mut buffer = [0_u8; 2048];
                    let _ = socket.read(&mut buffer);
                    let request = String::from_utf8_lossy(&buffer);
                    if request.contains(";md5;") {
                        let _ = socket.write_all(
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        continue;
                    }
                    let _ = socket.write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    );
                    let _ = socket.write_all(body);
                }
            });
            format!("http://{address}/plugin.bin")
        }

        #[test]
        fn plugin_source_url_strips_md5_metadata() {
            let _guard = crate::catalog::plugin_lock::guard();
            let url = serve(SOURCE.as_bytes());
            let site = Site {
                key: format!("md5-source-{url}"),
                name: "md5 源".to_owned(),
                api: format!("{url};md5;0123456789abcdef0123456789abcdef"),
                kind: Some(3),
                ..Site::default()
            };
            let source = source_text(&site, &site.key).unwrap();
            assert_eq!(source, SOURCE);
        }

        #[test]
        fn jar_url_strips_md5_and_refreshes_a_stale_cache() {
            let url = serve(JAR);
            let site = Site {
                jar: format!("{url};md5;{}", md5_hex(JAR)),
                ..Site::default()
            };
            assert_eq!(jar_bytes(&site).unwrap(), JAR);

            // 校验值过期时只把磁盘缓存作废重下，不把可用字节判死（TVBox 同样不硬校验）。
            let stale = Site {
                jar: format!("{url};md5;00000000000000000000000000000000"),
                ..Site::default()
            };
            assert_eq!(jar_bytes(&stale).unwrap(), JAR);
        }
    }
}

/// 后台任务兜底：单个站点/插件 panic 只让这一次请求失败，不拖垮整个进程。
fn guarded<T>(fallback: impl FnOnce() -> T, body: impl FnOnce() -> T) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(value) => value,
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_owned());
            eprintln!("pholix: site worker panicked: {message}");
            fallback()
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn(
    wake: Option<Waker>,
    job: impl FnOnce() -> Result<Loaded, pholix_spider::SpiderError> + Send + 'static,
) -> Option<Receiver<Loaded>> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("pholix-catalog".to_owned())
        .spawn(move || {
            let result = guarded(
                || Loaded::Failed("站点处理异常，已跳过这个来源".to_owned()),
                || job().unwrap_or_else(|error| Loaded::Failed(error.to_string())),
            );
            let _ = tx.send(result);
            if let Some(wake) = wake {
                wake();
            }
        })
        .ok()?;
    Some(rx)
}

/// 浏览器单线程：就地执行后把结果放进已完成的 channel。
#[cfg(target_arch = "wasm32")]
fn spawn(
    wake: Option<Waker>,
    job: impl FnOnce() -> Result<Loaded, pholix_spider::SpiderError> + Send + 'static,
) -> Option<Receiver<Loaded>> {
    let (tx, rx) = mpsc::channel();
    let result = guarded(
        || Loaded::Failed("站点处理异常，已跳过这个来源".to_owned()),
        || job().unwrap_or_else(|error| Loaded::Failed(error.to_string())),
    );
    tx.send(result).ok()?;
    if let Some(wake) = wake {
        wake();
    }
    Some(rx)
}

/// 拉取 B 站/腾讯/优酷/芒果/爱奇艺弹幕；未知平台返回 `None`。
pub fn danmaku(url: String, wake: Option<Waker>) -> Option<Receiver<Vec<pholix_danmaku::Entry>>> {
    pholix_danmaku::Source::for_url(&url)?;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("pholix-danmaku".to_owned())
            .spawn(move || {
                let entries = with_client(|client| {
                    pholix_danmaku::fetch::fetch(&url, 0, client)
                        .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))
                })
                .unwrap_or_default();
                let _ = tx.send(entries);
                if let Some(wake) = wake {
                    wake();
                }
            })
            .ok()?;
        Some(rx)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let entries = with_client(|client| {
            pholix_danmaku::fetch::fetch(&url, 0, client)
                .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))
        })
        .unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        tx.send(entries).ok()?;
        if let Some(wake) = wake {
            wake();
        }
        Some(rx)
    }
}

/// 弹幕库搜索：按弹幕库地址查 `[{name,url}]`。
pub fn search_danmaku(
    api_url: String,
    name: String,
    episode: String,
    wake: Option<Waker>,
) -> Option<Receiver<Result<Vec<pholix_danmaku::search::ApiItem>, String>>> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("pholix-danmaku-search".to_owned())
            .spawn(move || {
                let result = with_client(|client| {
                    pholix_danmaku::search::fetch(&api_url, &name, &episode, client)
                        .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))
                })
                .map_err(|error| error.to_string());
                let _ = tx.send(result);
                if let Some(wake) = wake {
                    wake();
                }
            })
            .ok()?;
        Some(rx)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let result = with_client(|client| {
            pholix_danmaku::search::fetch(&api_url, &name, &episode, client)
                .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))
        })
        .map_err(|error| error.to_string());
        let (tx, rx) = mpsc::channel();
        tx.send(result).ok()?;
        if let Some(wake) = wake {
            wake();
        }
        Some(rx)
    }
}

/// `spider://<siteKey>/<id>`：站点 key 与 id（百分号解码）。
#[cfg(not(target_arch = "wasm32"))]
fn parse_live_source(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("spider://")?;
    if rest.contains(['?', '#']) {
        return None;
    }
    let (key, id) = rest.split_once('/')?;
    if key.is_empty() || id.is_empty() || id.contains('/') {
        return None;
    }
    Some((percent_decode(key), percent_decode(id)))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2]))
        {
            out.push(high * 16 + low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(not(target_arch = "wasm32"))]
fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// 插件弹幕条目转成内部条目；校验字段合法性。
#[cfg(not(target_arch = "wasm32"))]
fn live_danmaku_entry(item: &serde_json::Value) -> Option<pholix_danmaku::Entry> {
    let object = item.as_object()?;
    if object.contains_key("state") {
        return None;
    }
    let text = object.get("text")?.as_str()?;
    if text.trim().is_empty() || text.chars().count() > 4096 {
        return None;
    }
    let mode = danmaku_mode(object.get("type"))?;
    let size = danmaku_size(object.get("size"))?;
    let color = object
        .get("color")
        .and_then(serde_json::Value::as_u64)
        .map_or(0x00ff_ffff, |color| (color & 0x00ff_ffff) as u32);
    Some(pholix_danmaku::Entry {
        time: 0.0,
        mode,
        size,
        color,
        text: text.to_owned(),
    })
}

/// 弹幕模式：只认 1/4/5，6 与缺省等同滚动，其余直接丢弃。
#[cfg(not(target_arch = "wasm32"))]
fn danmaku_mode(value: Option<&serde_json::Value>) -> Option<u8> {
    match value.and_then(serde_json::Value::as_u64) {
        None => Some(1),
        Some(1 | 6) => Some(1),
        Some(4) => Some(4),
        Some(5) => Some(5),
        Some(_) => None,
    }
}

/// 字号：0–96 之外视为非法，缺省 25。
#[cfg(not(target_arch = "wasm32"))]
fn danmaku_size(value: Option<&serde_json::Value>) -> Option<f32> {
    let Some(size) = value.and_then(serde_json::Value::as_f64) else {
        return Some(25.0);
    };
    (0.0..=96.0).contains(&size).then_some(size as f32)
}

/// 订阅插件直播弹幕；每个条目单独回传，时间由调用方按播放进度填充。
#[cfg(not(target_arch = "wasm32"))]
pub fn live_danmaku(
    url: &str,
    wake: Option<Waker>,
) -> Option<Receiver<Vec<pholix_danmaku::Entry>>> {
    let (key, id) = parse_live_source(url)?;
    let site = sites()
        .lock()
        .ok()?
        .iter()
        .find(|site| site.key == key || site.api == key)
        .cloned()?;
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("pholix-live-danmaku".to_owned())
        .spawn(move || {
            let Ok(subscription) = js_spider::danmaku(&site, &id) else {
                return;
            };
            loop {
                let item = match subscription
                    .receiver()
                    .recv_timeout(std::time::Duration::from_secs(1))
                {
                    Ok(item) => item,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                };
                let Some(entry) = live_danmaku_entry(&item) else {
                    continue;
                };
                if tx.send(vec![entry]).is_err() {
                    break;
                }
                if let Some(wake) = &wake {
                    wake();
                }
            }
        })
        .ok()?;
    Some(rx)
}

/// 通用 GET 文本。
pub fn fetch_text(url: &str) -> Option<String> {
    fetch_text_with_headers(url, &std::collections::BTreeMap::new())
}

/// 下载配置地址并还原成 JSON 文本：地址可带 `;pk;<key>` 外部密钥，
/// 正文按 TVBox 兼容顺序解码（明文 / 图片伪装 base64 / `2423` CBC / ECB / base64）。
/// 返回 `(来源地址, 文本)`；来源地址已去掉 `;pk;` 后缀，用作相对路径的基址。
pub fn fetch_config_text(url: &str) -> Option<(String, String)> {
    let (url, key) = split_pk_key(url);
    let (url, key) = (url.to_owned(), key.map(str::to_owned));
    let text = with_client(|client| {
        client
            .execute(&pholix_net::http::Request::new(&url))
            .map(|response| pholix_core::config::decode_body(&response.body, key.as_deref()))
            .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))
    })
    .ok()?;
    Some((url, text))
}

/// 拆出地址里的 `;pk;<key>` 后缀。
pub(crate) fn split_pk_key(url: &str) -> (&str, Option<&str>) {
    match url.split_once(";pk;") {
        Some((base, key)) => (base, (!key.is_empty()).then_some(key)),
        None => (url, None),
    }
}

/// 带请求头的 GET 文本；配置级请求头仍会覆盖同名项。
pub fn fetch_text_with_headers(
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
) -> Option<String> {
    with_client(|client| {
        let mut request = pholix_net::http::Request::new(url);
        request.options.headers.clone_from(headers);
        client
            .execute(&request)
            .map(|response| response.text())
            .map_err(|error| pholix_spider::SpiderError::new(error.to_string()))
    })
    .ok()
}

/// 热词地址。
#[must_use]
pub fn hot_words_url() -> String {
    "https://api.web.360kan.com/v1/rank?cat=1".to_owned()
}

/// 热词接口要求的 `Referer`。
#[must_use]
pub fn hot_words_headers() -> std::collections::BTreeMap<String, String> {
    let mut headers = std::collections::BTreeMap::new();
    headers.insert(
        "Referer".to_owned(),
        "https://www.360kan.com/rank/general".to_owned(),
    );
    headers
}

/// 联想词地址（关键词按查询分量转义）。
#[must_use]
pub fn suggest_words_url(keyword: &str) -> String {
    format!(
        "https://suggest.video.iqiyi.com/?if=mobile&key={}",
        escape_query(keyword)
    )
}

/// 查询分量百分号转义：保留 unreserved，其余按 UTF-8 字节转 `%XX`。
fn escape_query(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

/// 解析热词/联想词 JSON：`data[]` 或顶层数组，
/// 元素可为字符串或带 `title`/`name`/`word` 的对象；去重并最多取 10 条。
#[must_use]
pub fn parse_words(text: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    let items = value
        .as_array()
        .or_else(|| value.get("data").and_then(serde_json::Value::as_array));
    let mut words = Vec::new();
    for item in items.into_iter().flatten() {
        let word = match item {
            serde_json::Value::String(word) => Some(word.as_str()),
            serde_json::Value::Object(object) => ["title", "name", "word"]
                .into_iter()
                .find_map(|key| object.get(key).and_then(serde_json::Value::as_str)),
            _ => None,
        };
        let Some(word) = word.map(str::trim).filter(|word| !word.is_empty()) else {
            continue;
        };
        if words.iter().any(|item| item == word) {
            continue;
        }
        words.push(word.to_owned());
        if words.len() >= 10 {
            break;
        }
    }
    words
}

/// 后台拉取热词/联想词；失败回 `Err`，界面保留旧列表。
#[cfg(not(target_arch = "wasm32"))]
pub fn search_words(
    url: String,
    headers: std::collections::BTreeMap<String, String>,
    wake: Option<Waker>,
) -> Option<Receiver<Result<Vec<String>, String>>> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("pholix-search-words".to_owned())
        .spawn(move || {
            let result = fetch_text_with_headers(&url, &headers)
                .map(|text| parse_words(&text))
                .ok_or_else(|| "search words unavailable".to_owned());
            let _ = tx.send(result);
            if let Some(wake) = wake {
                wake();
            }
        })
        .ok()?;
    Some(rx)
}

/// 浏览器单线程：就地拉取后把结果放进已完成的 channel。
#[cfg(target_arch = "wasm32")]
pub fn search_words(
    url: String,
    headers: std::collections::BTreeMap<String, String>,
    wake: Option<Waker>,
) -> Option<Receiver<Result<Vec<String>, String>>> {
    let (tx, rx) = mpsc::channel();
    let result = fetch_text_with_headers(&url, &headers)
        .map(|text| parse_words(&text))
        .ok_or_else(|| "search words unavailable".to_owned());
    tx.send(result).ok()?;
    if let Some(wake) = wake {
        wake();
    }
    Some(rx)
}

/// 点播/直播配置里影响网络请求的字段。
#[derive(Debug, Clone, Default)]
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        dead_code,
        reason = "浏览器只使用配置级请求头，hosts/doh/proxy 由浏览器接管"
    )
)]
struct NetworkRules {
    hosts: Vec<String>,
    proxy: Vec<pholix_core::config::Proxy>,
    headers: Vec<pholix_core::config::Header>,
}

impl NetworkRules {
    fn from_vod(config: &pholix_core::config::VodConfig) -> Self {
        Self {
            hosts: config.hosts.clone(),
            proxy: config.proxy.clone(),
            headers: config.headers.clone(),
        }
    }

    fn from_live(config: &pholix_live::config::LiveConfig) -> Self {
        Self {
            hosts: config.hosts.clone(),
            proxy: config.proxy.clone(),
            headers: config.headers.clone(),
        }
    }
}

/// 合并后的全局网络配置；`generation` 变化时重建 HTTP 客户端。
#[derive(Debug, Default)]
struct NetworkState {
    vod: NetworkRules,
    live: NetworkRules,
    generation: u64,
    client: Option<(u64, Result<pholix_net::http::HttpClient, String>)>,
}

#[cfg(not(target_arch = "wasm32"))]
fn sites() -> &'static std::sync::Mutex<Vec<Site>> {
    static SITES: std::sync::OnceLock<std::sync::Mutex<Vec<Site>>> = std::sync::OnceLock::new();
    SITES.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

fn network_state() -> &'static std::sync::Mutex<NetworkState> {
    static STATE: std::sync::OnceLock<std::sync::Mutex<NetworkState>> = std::sync::OnceLock::new();
    STATE.get_or_init(|| std::sync::Mutex::new(NetworkState::default()))
}

fn update_network(update: impl FnOnce(&mut NetworkState)) {
    if let Ok(mut state) = network_state().lock() {
        update(&mut state);
        state.generation = state.generation.wrapping_add(1);
        state.client = None;
    }
}

/// 点播配置级网络设置（`headers`/`proxy`/`hosts`/`doh`）；配置变更后下次请求生效。
/// JS 插件宿主是进程级单例；并行测试会互相覆盖实例与脚本缓存，相关测试先取这把锁。
#[cfg(test)]
pub(crate) mod plugin_lock {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    static PLUGIN: Mutex<()> = Mutex::new(());

    pub(crate) fn guard() -> MutexGuard<'static, ()> {
        PLUGIN.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn configure(config: &pholix_core::config::VodConfig) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(mut sites) = sites().lock() {
        *sites = config.sites.clone();
    }
    update_network(|state| state.vod = NetworkRules::from_vod(config));
}

/// 直播配置级网络设置；与点播配置合并（直播规则排在点播之后）。
pub fn configure_live(config: &pholix_live::config::LiveConfig) {
    update_network(|state| state.live = NetworkRules::from_live(config));
}

fn header_rules<'a>(
    headers: impl Iterator<Item = &'a pholix_core::config::Header>,
) -> Vec<pholix_net::http::HeaderRule> {
    headers
        .filter_map(|header| {
            let values = header.header.as_ref()?.as_object()?;
            let values = values
                .iter()
                .map(|(name, value)| {
                    let value = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned);
                    (name.clone(), value)
                })
                .collect();
            Some(pholix_net::http::HeaderRule {
                host: header.host.clone(),
                headers: values,
            })
        })
        .collect()
}

fn client_config(vod: &NetworkRules, live: &NetworkRules) -> pholix_net::http::ClientConfig {
    let headers = header_rules(vod.headers.iter().chain(&live.headers));
    #[cfg(target_arch = "wasm32")]
    {
        // 浏览器只保留配置级请求头；DNS/代理/DoH 由浏览器接管。
        pholix_net::http::ClientConfig {
            headers,
            ..pholix_net::http::ClientConfig::default()
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut hosts = std::collections::BTreeMap::new();
        for entry in vod.hosts.iter().chain(&live.hosts) {
            if let Some((host, ip)) = entry.split_once('=') {
                hosts.insert(host.trim().to_owned(), ip.trim().to_owned());
            }
        }
        // 只在设置页由用户显式选择 DoH；配置里的 `doh` 列表不自动启用，
        // 否则第一项不可达（如 dns.google 被墙）会让全部请求失败。
        let proxies = vod
            .proxy
            .iter()
            .chain(&live.proxy)
            .map(|proxy| pholix_net::http::ProxyRule {
                hosts: proxy.hosts.clone(),
                urls: proxy.urls.clone(),
            })
            .collect();
        pholix_net::http::ClientConfig {
            hosts,
            proxies,
            headers,
            ..pholix_net::http::ClientConfig::default()
        }
    }
}

/// `/proxy` 的响应。
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(not(target_arch = "wasm32"))]
pub struct ProxyResponse {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub headers: std::collections::BTreeMap<String, String>,
}

/// 调用站点插件的 `proxy(params)`（仅 type 3 JS 站点）。
///
/// # Errors
/// 站点不存在、不是 JS 插件、插件调用失败或响应格式非法。
#[cfg(not(target_arch = "wasm32"))]
pub fn proxy(
    site_key: &str,
    params: &std::collections::BTreeMap<String, String>,
) -> Result<ProxyResponse, String> {
    let site = sites()
        .lock()
        .map_err(|_| "站点表已损坏".to_owned())?
        .iter()
        .find(|site| site.key == site_key || site.api == site_key)
        .cloned()
        .ok_or_else(|| format!("未知站点：{site_key}"))?;
    if !pholix_spider::plain::is_spider(&site) {
        return Err(format!("站点 {} 不是 JS 插件", site.key));
    }
    let json = js_spider::proxy(&site, params).map_err(|error| error.to_string())?;
    parse_proxy(&json)
}

/// `/proxy` 路由：查询串、表单正文与请求头合并后交给站点插件。
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn handle_proxy(request: &pholix_server::Request) -> pholix_server::Response {
    handle_proxy_with(request, proxy)
}

/// `/proxy` 的路由层：把请求解析成插件调用并包装响应；插件查找由调用方注入，
/// 便于在不碰进程级站点表的前提下单独验证路由语义。
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
fn handle_proxy_with(
    request: &pholix_server::Request,
    lookup: impl Fn(&str, &std::collections::BTreeMap<String, String>) -> Result<ProxyResponse, String>,
) -> pholix_server::Response {
    if request.path != "/proxy" {
        return pholix_server::Response::text(404, "text/plain", "not found");
    }
    let mut params = request.query.clone();
    let is_form = request.headers.get("content-type").is_some_and(|value| {
        value
            .to_ascii_lowercase()
            .starts_with("application/x-www-form-urlencoded")
    });
    if request.method.eq_ignore_ascii_case("POST") && is_form {
        params.extend(pholix_server::parse_form(&request.body));
    }
    let Some(site_key) = params.get("siteKey").cloned() else {
        return pholix_server::Response::text(400, "text/plain", "missing siteKey");
    };
    params.extend(request.headers.clone());
    let mut response = match lookup(&site_key, &params) {
        Ok(response) => pholix_server::Response {
            status: response.status,
            content_type: response.content_type,
            headers: response.headers,
            body: response.body,
            file: None,
            stream: None,
            upgrade: None,
        },
        Err(error) => pholix_server::Response::text(502, "text/plain", error),
    };
    if response.status >= 400 {
        response
            .headers
            .insert("X-TV-Proxy-Error".to_owned(), "1".to_owned());
    }
    response
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_proxy(json: &str) -> Result<ProxyResponse, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| format!("代理响应不是 JSON：{error}"))?;
    let items = value
        .as_array()
        .ok_or_else(|| "代理响应必须是数组".to_owned())?;
    let status = items
        .first()
        .and_then(serde_json::Value::as_u64)
        .and_then(|status| u16::try_from(status).ok())
        .filter(|status| (100..=599).contains(status))
        .unwrap_or(500);
    let content_type = items
        .get(1)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("application/octet-stream")
        .to_owned();
    let body = match items.get(2) {
        Some(serde_json::Value::String(text)) => text.as_bytes().to_vec(),
        Some(serde_json::Value::Array(bytes)) => bytes
            .iter()
            .filter_map(serde_json::Value::as_u64)
            .filter_map(|byte| u8::try_from(byte).ok())
            .collect(),
        _ => Vec::new(),
    };
    let headers = items
        .get(3)
        .and_then(serde_json::Value::as_object)
        .map(|headers| {
            headers
                .iter()
                .filter_map(|(name, value)| {
                    value.as_str().map(|value| (name.clone(), value.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(ProxyResponse {
        status,
        content_type,
        body,
        headers,
    })
}

/// 本地媒体中继复用的网络客户端：沿用配置里的代理、hosts、请求头与 Cookie。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn media_client() -> Result<pholix_net::http::HttpClient, String> {
    client()
}

fn client() -> Result<pholix_net::http::HttpClient, String> {
    let mut state = network_state()
        .lock()
        .map_err(|_| "网络配置已损坏".to_owned())?;
    if let Some((generation, client)) = &state.client
        && *generation == state.generation
    {
        return client.clone();
    }
    let config = client_config(&state.vod, &state.live);
    let client = pholix_net::http::HttpClient::new(&config).map_err(|error| error.to_string());
    state.client = Some((state.generation, client.clone()));
    client
}

fn with_client<T>(
    run: impl FnOnce(&pholix_net::http::HttpClient) -> Result<T, pholix_spider::SpiderError>,
) -> Result<T, pholix_spider::SpiderError> {
    let client = client().map_err(|error| pholix_spider::SpiderError::new(error.to_string()))?;
    run(&client)
}

#[cfg(all(
    test,
    not(target_arch = "wasm32"),
    any(
        target_os = "macos",
        target_os = "linux",
        target_os = "windows",
        target_os = "ios"
    )
))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::io::{Read, Write};
    use std::time::Duration;

    use super::*;

    /// 一个筛选条件：`init` 是站点给的默认值，`values` 是 `(显示名, 值)` 列表。
    fn filter_with(key: &str, init: &str, values: &[(&str, &str)]) -> pholix_core::model::Filter {
        pholix_core::model::Filter {
            key: key.to_owned(),
            name: key.to_owned(),
            init: init.to_owned(),
            value: values
                .iter()
                .map(|(name, value)| pholix_core::model::FilterValue {
                    n: (*name).to_owned(),
                    v: (*value).to_owned(),
                })
                .collect(),
        }
    }

    fn category_with_filters(
        filters: Vec<pholix_core::model::Filter>,
    ) -> pholix_core::model::Category {
        pholix_core::model::Category {
            type_id: "1".to_owned(),
            type_name: "电影".to_owned(),
            filters,
            ..pholix_core::model::Category::default()
        }
    }

    /// 默认筛选：条件里有「全部」（空值）就不发这个键，站点用 `init` 指定了默认值才发；
    /// 既没有「全部」也没有 `init` 的条件取第一个值。否则首页货架的「电影」只会有第一种类型的片。
    #[test]
    fn category_extend_defaults_to_all_unless_the_site_says_otherwise() {
        let category = category_with_filters(vec![
            filter_with(
                "class",
                "",
                &[("全部", ""), ("喜剧", "喜剧"), ("动作", "动作")],
            ),
            filter_with(
                "area",
                "香港",
                &[("全部", ""), ("大陆", "大陆"), ("香港", "香港")],
            ),
            filter_with("year", "", &[("2024", "2024"), ("2023", "2023")]),
        ]);
        let extend = category_extend(&category);
        assert!(
            !extend.contains_key("class"),
            "有「全部」的条件默认不发键：{extend:?}"
        );
        assert_eq!(
            extend.get("area").map(String::as_str),
            Some("香港"),
            "站点用 init 指定的默认值照发"
        );
        assert_eq!(
            extend.get("year").map(String::as_str),
            Some("2024"),
            "没有「全部」也没有 init 时取第一个值"
        );
    }

    /// 用户选过的条件用选中的值；选「全部」就不发键，哪怕站点有 init；没记录的新条件按默认。
    #[test]
    fn chosen_filters_override_defaults_and_all_means_omit() {
        let category = category_with_filters(vec![
            filter_with(
                "class",
                "",
                &[("全部", ""), ("喜剧", "喜剧"), ("动作", "动作")],
            ),
            filter_with(
                "area",
                "香港",
                &[("全部", ""), ("大陆", "大陆"), ("香港", "香港")],
            ),
            filter_with("year", "", &[("2024", "2024"), ("2023", "2023")]),
        ]);
        let extend = category_extend_with(&category, &[Some(1), None]);
        assert_eq!(extend.get("class").map(String::as_str), Some("动作"));
        assert!(!extend.contains_key("area"), "选「全部」不发键：{extend:?}");
        assert_eq!(
            extend.get("year").map(String::as_str),
            Some("2024"),
            "没记录的条件按默认"
        );
        // 选中的下标越界（站点换了取值列表）时回落到默认，不发一个不存在的值。
        let extend = category_extend_with(&category, &[Some(9), None, None]);
        assert!(
            !extend.contains_key("class"),
            "越界的选择不发键：{extend:?}"
        );
        assert!(!extend.contains_key("year"), "选「全部」不发键：{extend:?}");
    }

    const PLUGIN: &str = r#"
        function homeContent(filter) {
            return { class: [{ type_id: "js", type_name: "JS电影" }], list: [{ vod_id: "200", vod_name: "JS首页" }] };
        }
        function homeVideoContent() { return { list: [] }; }
        async function categoryContent(tid, pg, filter, extend) {
            await Promise.resolve();
            return { list: [{ vod_id: "200", vod_name: "JS分类-" + tid }] };
        }
        function detailContent(ids) {
            return { list: [{ vod_id: ids[0], vod_name: "JS详情", vod_play_from: "线路A", vod_play_url: "第1集$http://127.0.0.1/a.mp4" }] };
        }
        function searchContent(key, quick, pg) { return { list: [{ vod_id: "200", vod_name: "搜索:" + key }] }; }
        function playerContent(flag, id, vipFlags) { return { parse: 0, url: id }; }
        function proxy(params) { return [200, "text/plain", "p=" + (params.url || "")]; }
    "#;

    fn serve_source(source: &'static str) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for _ in 0..8 {
                let Ok((mut socket, _)) = listener.accept() else {
                    return;
                };
                let mut buffer = [0_u8; 2048];
                let _ = socket.read(&mut buffer);
                let body = source.as_bytes();
                let _ = socket.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/javascript\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .as_bytes(),
                );
                let _ = socket.write_all(body);
            }
        });
        // 端口会被系统复用：给路径加随机段，避免进程级源码缓存命中上一个测试的插件。
        use std::sync::atomic::{AtomicU64, Ordering};
        static NONCE: AtomicU64 = AtomicU64::new(1);
        let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
        format!("http://{address}/spider.js?nonce={nonce}")
    }

    fn serve_plugin() -> String {
        serve_source(PLUGIN)
    }

    fn site(api: String) -> Site {
        Site {
            key: "js-test".to_owned(),
            name: "JS 测试站".to_owned(),
            api,
            kind: Some(3),
            ..Site::default()
        }
    }

    fn page(receiver: Receiver<Loaded>) -> VodResult {
        match receiver.recv_timeout(Duration::from_secs(10)).unwrap() {
            Loaded::Page(result) => *result,
            Loaded::Failed(error) => panic!("{error}"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn type3_site_runs_the_js_plugin() {
        let _plugin = plugin_lock::guard();
        let site = site(serve_plugin());
        let home_page = page(home(site.clone(), None).unwrap());
        assert_eq!(home_page.list[0].vod_name, "JS首页");
        assert_eq!(home_page.categories[0].type_name, "JS电影");

        let category_page = page(
            category(
                site.clone(),
                "js".to_owned(),
                std::collections::BTreeMap::new(),
                "2".to_owned(),
                None,
            )
            .unwrap(),
        );
        assert_eq!(category_page.list[0].vod_name, "JS分类-js");

        let hits = match search_all(vec![site.clone()], "关键词".to_owned(), None)
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
        {
            Loaded::Search(hits) => hits,
            Loaded::Failed(error) => panic!("{error}"),
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(hits[0].vod.vod_name, "搜索:关键词");

        let mut traditional = site.clone();
        traditional.lang = "zh-tw".to_owned();
        let hits = match search_all(vec![traditional], "关键词".to_owned(), None)
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
        {
            Loaded::Search(hits) => hits,
            Loaded::Failed(error) => panic!("{error}"),
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(hits[0].vod.vod_name, "搜索:關鍵詞");

        let detail = match detail(site.clone(), "200".to_owned(), None)
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
        {
            Loaded::Detail { vod, .. } => *vod,
            Loaded::Failed(error) => panic!("{error}"),
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(detail.vod_name, "JS详情");

        let mut site = site;
        site.header
            .insert("Referer".to_owned(), "https://r.example/".to_owned());
        let play = match player(site, "线路A".to_owned(), "http://x/a.mp4".to_owned(), None)
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
        {
            Loaded::Play(result) => *result,
            Loaded::Failed(error) => panic!("{error}"),
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(play.url.unwrap().values[0].v, "http://x/a.mp4");
        assert_eq!(
            play.header.get("Referer").map(String::as_str),
            Some("https://r.example/")
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn search_stream_emits_a_batch_then_done() {
        let _plugin = plugin_lock::guard();
        let site = site(serve_plugin());
        let rx = search_all_stream(vec![site], "关键词".to_owned(), None).unwrap();
        let mut hits = Vec::new();
        let mut done = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(SearchEvent::Batch(batch)) => hits.extend(batch),
                Ok(SearchEvent::Done) => {
                    done = true;
                    break;
                }
                Err(_) => break,
            }
        }
        assert!(done, "流式搜索应以 Done 结束");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].vod.vod_name, "搜索:关键词");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn type3_home_prefers_non_empty_video_content() {
        let _plugin = plugin_lock::guard();
        const VIDEO_PLUGIN: &str = r#"
            function homeContent(filter) {
                return { class: [
                    { type_id: "v", type_name: "视频分类" },
                    { type_id: "o", type_name: "其他分类" }
                ], list: [{ vod_id: "1", vod_name: "首页" }] };
            }
            function homeVideoContent() { return { list: [{ vod_id: "2", vod_name: "视频" }] }; }
        "#;
        let mut site = site(serve_source(VIDEO_PLUGIN));
        site.key = "js-video-test".to_owned();
        site.categories = vec!["视频分类".to_owned()];
        let home_page = page(home(site, None).unwrap());
        assert_eq!(home_page.list.len(), 1);
        assert_eq!(home_page.list[0].vod_name, "视频");
        assert_eq!(home_page.categories.len(), 1);
        assert_eq!(home_page.categories[0].type_name, "视频分类");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn live_plugin_returns_live_text() {
        let _plugin = plugin_lock::guard();
        const LIVE_PLUGIN: &str = r#"
            function liveContent(url) { return "央视,#genre#\nCCTV1," + url; }
        "#;
        let live = pholix_live::model::Live {
            name: "js-live-test".to_owned(),
            api: serve_source(LIVE_PLUGIN),
            url: "http://stream.example/a.m3u8".to_owned(),
            ..pholix_live::model::Live::default()
        };
        let text = live_content(&live).unwrap();
        assert_eq!(text, "央视,#genre#\nCCTV1,http://stream.example/a.m3u8");

        let other = pholix_live::model::Live {
            api: "csp_Live".to_owned(),
            ..live
        };
        assert!(live_content(&other).is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn type3_plugin_proxy_returns_an_array() {
        let _plugin = plugin_lock::guard();
        let mut site = site(serve_plugin());
        site.key = "js-proxy-test".to_owned();
        let params = std::collections::BTreeMap::from([("url".to_owned(), "x".to_owned())]);
        let response = parse_proxy(&js_spider::proxy(&site, &params).unwrap()).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.content_type, "text/plain");
        assert_eq!(response.body, b"p=x");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn proxy_route_calls_the_configured_plugin() {
        let _plugin = plugin_lock::guard();
        let mut site = site(serve_plugin());
        site.key = "js-proxy-route".to_owned();
        let request = pholix_server::Request {
            method: "GET".to_owned(),
            path: "/proxy".to_owned(),
            query: std::collections::BTreeMap::from([
                ("siteKey".to_owned(), site.key.clone()),
                ("do".to_owned(), "js".to_owned()),
                ("url".to_owned(), "abc".to_owned()),
            ]),
            headers: std::collections::BTreeMap::new(),
            body: Vec::new(),
            remote: None,
        };
        let lookup = |key: &str, params: &std::collections::BTreeMap<String, String>| {
            assert_eq!(key, site.key.as_str());
            js_spider::proxy(&site, params)
                .map_err(|error| error.to_string())
                .and_then(|json| parse_proxy(&json))
        };
        let response = handle_proxy_with(&request, lookup);
        assert_eq!(response.status, 200);
        assert_eq!(response.body, b"p=abc");
        let form = handle_proxy_with(
            &pholix_server::Request {
                method: "POST".to_owned(),
                headers: std::collections::BTreeMap::from([(
                    "content-type".to_owned(),
                    "application/x-www-form-urlencoded; charset=utf-8".to_owned(),
                )]),
                body: b"url=xyz%20x".to_vec(),
                ..request.clone()
            },
            lookup,
        );
        assert_eq!(form.status, 200);
        assert_eq!(form.body, b"p=xyz x");
        let other = handle_proxy_with(
            &pholix_server::Request {
                path: "/other".to_owned(),
                ..request.clone()
            },
            lookup,
        );
        assert_eq!(other.status, 404);
        let missing = handle_proxy_with(&request, |_key, _params| Err("未知站点".to_owned()));
        assert_eq!(missing.status, 502);
        assert_eq!(
            missing.headers.get("X-TV-Proxy-Error").map(String::as_str),
            Some("1")
        );
    }

    #[cfg(all(
        not(target_arch = "wasm32"),
        any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows",
            target_os = "android",
            target_os = "ios"
        )
    ))]
    #[test]
    fn plugin_cache_round_trips_and_checks_the_hash() {
        let _plugin = plugin_lock::guard();
        let dir = std::env::temp_dir().join(format!(
            "pholix-plugin-cache-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let api = "https://example.com/spider.js";
        js_spider::write_plugin_cache(&dir, api, "demo", "export default class {}").unwrap();
        let cached = js_spider::read_plugin_cache(&dir, api).unwrap();
        assert!(cached.fresh);
        assert_eq!(cached.source, "export default class {}");
        assert!(js_spider::read_plugin_cache(&dir, "https://example.com/other.js").is_none());
        let hash_dir = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.join("source.js").exists())
            .unwrap();
        std::fs::write(hash_dir.join("source.js"), "tampered").unwrap();
        assert!(js_spider::read_plugin_cache(&dir, api).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn parses_spider_live_sources() {
        let _plugin = plugin_lock::guard();
        assert_eq!(
            parse_live_source("spider://demo/a%20b"),
            Some(("demo".to_owned(), "a b".to_owned()))
        );
        assert_eq!(
            parse_live_source("spider://demo/42"),
            Some(("demo".to_owned(), "42".to_owned()))
        );
        for bad in [
            "spider://demo",
            "spider:///42",
            "spider://demo/",
            "spider://demo/a/b",
            "spider://demo/42?x=1",
            "spider://demo/42#x",
            "https://demo/42",
        ] {
            assert!(parse_live_source(bad).is_none(), "{bad}");
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn validates_live_danmaku_items() {
        let _plugin = plugin_lock::guard();
        let item = live_danmaku_entry(&serde_json::json!({"text":"hi"})).unwrap();
        assert_eq!((item.mode, item.size, item.color), (1, 25.0, 0x00ff_ffff));
        let item = live_danmaku_entry(&serde_json::json!({
            "text":"hi", "type":4, "size":32, "color":0x11223344
        }))
        .unwrap();
        assert_eq!((item.mode, item.size, item.color), (4, 32.0, 0x0022_3344));
        assert_eq!(
            live_danmaku_entry(&serde_json::json!({"text":"hi", "type":6}))
                .unwrap()
                .mode,
            1
        );
        for bad in [
            serde_json::json!({"text":""}),
            serde_json::json!({"state":"ready"}),
            serde_json::json!({"text":"hi", "type":2}),
            serde_json::json!({"text":"hi", "size":97}),
            serde_json::json!({"text":"hi".repeat(4097)}),
        ] {
            assert!(live_danmaku_entry(&bad).is_none());
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn client_config_merges_vod_and_live_network_rules() {
        let vod = NetworkRules {
            hosts: vec!["a.example=1.1.1.1".to_owned()],
            proxy: vec![pholix_core::config::Proxy {
                name: "vod".to_owned(),
                hosts: vec!["a.example".to_owned()],
                urls: vec!["http://127.0.0.1:7890".to_owned()],
            }],
            headers: vec![pholix_core::config::Header {
                host: "a.example".to_owned(),
                header: Some(serde_json::json!({"Referer": "https://vod.example"})),
            }],
        };
        let live = NetworkRules {
            hosts: vec![
                "a.example=2.2.2.2".to_owned(),
                "b.example=3.3.3.3".to_owned(),
            ],
            proxy: vec![pholix_core::config::Proxy {
                name: "live".to_owned(),
                hosts: vec!["b.example".to_owned()],
                urls: vec!["http://127.0.0.1:7891".to_owned()],
            }],
            headers: vec![pholix_core::config::Header {
                host: "a.example".to_owned(),
                header: Some(serde_json::json!({"Referer": "https://live.example", "X-Live": "1"})),
            }],
        };
        let config = client_config(&vod, &live);
        assert_eq!(
            config.hosts.get("a.example").map(String::as_str),
            Some("2.2.2.2")
        );
        assert_eq!(
            config.hosts.get("b.example").map(String::as_str),
            Some("3.3.3.3")
        );
        assert_eq!(config.proxies.len(), 2);
        assert_eq!(config.proxies[1].hosts, ["b.example"]);
        assert_eq!(config.headers.len(), 2);
        assert_eq!(
            config.headers[1].headers.get("Referer").map(String::as_str),
            Some("https://live.example")
        );
        assert!(
            config.doh.is_none(),
            "配置里的 DoH 列表不自动启用，默认走系统 DNS"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn parses_proxy_responses() {
        let response =
            parse_proxy(r#"[200,"text/plain",[104,105],{"Content-Range":"bytes 0-1/2"}]"#).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.content_type, "text/plain");
        assert_eq!(response.body, b"hi");
        assert_eq!(
            response.headers.get("Content-Range").map(String::as_str),
            Some("bytes 0-1/2")
        );
        assert_eq!(
            parse_proxy(r#"[404,"text/plain","nope"]"#).unwrap().status,
            404
        );
        assert!(parse_proxy("{}").is_err());
    }
}

#[cfg(test)]
mod word_tests {
    use super::*;

    #[test]
    fn parses_hot_and_suggest_word_shapes() {
        assert_eq!(
            parse_words(
                r#"{"data":[{"title":"A"},{"name":"B"},{"word":"C"},"D",{"title":" A "}]}"#
            ),
            ["A", "B", "C", "D"]
        );
        assert_eq!(parse_words(r#"["x","y"]"#), ["x", "y"]);
        assert!(parse_words("not json").is_empty());
        assert!(parse_words(r#"{"data":[]}"#).is_empty());
    }

    #[test]
    fn word_limit_and_query_escaping() {
        let items: Vec<String> = (0..20).map(|index| format!(r#""w{index}""#)).collect();
        assert_eq!(parse_words(&format!("[{}]", items.join(","))).len(), 10);
        assert_eq!(escape_query("测试 a&b"), "%E6%B5%8B%E8%AF%95%20a%26b");
        assert!(suggest_words_url("测试").ends_with("key=%E6%B5%8B%E8%AF%95"));
    }
}

#[cfg(test)]
mod feed_tests {
    use super::*;

    fn vod(id: &str, name: &str) -> Vod {
        Vod {
            vod_id: id.to_owned(),
            vod_name: name.to_owned(),
            ..Vod::default()
        }
    }

    fn shelf(title: &str, items: Vec<(&str, &str)>) -> FeedShelf {
        FeedShelf {
            title: title.to_owned(),
            items: items
                .into_iter()
                .map(|(id, name)| FeedItem {
                    site: Site {
                        key: "a".to_owned(),
                        ..Site::default()
                    },
                    vod: vod(id, name),
                })
                .collect(),
        }
    }

    #[test]
    fn merge_combines_same_title_dedupes_names_and_caps_items() {
        let mut shelves = Vec::new();
        merge_feed_shelves(
            &mut shelves,
            vec![shelf("电影", vec![("1", "甲"), ("2", "乙")])],
        );
        let owned: Vec<(String, String)> = [
            ("3".to_owned(), "甲".to_owned()), // 同名去重
            ("4".to_owned(), "丙".to_owned()),
        ]
        .into_iter()
        .chain((0..20).map(|index| (format!("x{index}"), format!("新片{index}"))))
        .collect();
        let extra: Vec<(&str, &str)> = owned
            .iter()
            .map(|(id, name)| (id.as_str(), name.as_str()))
            .collect();
        merge_feed_shelves(&mut shelves, vec![shelf("电影", extra)]);
        assert_eq!(shelves.len(), 1);
        assert_eq!(shelves[0].items.len(), FEED_ITEM_LIMIT);
        let names: Vec<&str> = shelves[0]
            .items
            .iter()
            .map(|item| item.vod.vod_name.as_str())
            .collect();
        assert_eq!(&names[..3], ["甲", "乙", "丙"]);
    }

    #[test]
    fn merge_keeps_the_three_biggest_shelves_and_drops_empty_ones() {
        let mut shelves = Vec::new();
        merge_feed_shelves(
            &mut shelves,
            vec![
                shelf("小", vec![("1", "甲")]),
                shelf("空", Vec::new()),
                shelf("大", vec![("2", "乙"), ("3", "丙")]),
                shelf("二", vec![("4", "丁"), ("5", "戊")]),
                shelf("四", vec![("6", "己"), ("7", "庚")]),
            ],
        );
        assert_eq!(shelves.len(), FEED_SHELF_LIMIT);
        assert!(shelves.iter().all(|shelf| shelf.title != "空"));
        assert!(shelves.iter().all(|shelf| shelf.title != "小"));
    }

    #[test]
    fn pick_categories_prefers_common_video_names_and_falls_back_to_first_usable() {
        let categories = vec![
            pholix_core::model::Category {
                type_id: "0".to_owned(),
                type_name: "直播".to_owned(),
                ..pholix_core::model::Category::default()
            },
            pholix_core::model::Category {
                type_id: "1".to_owned(),
                type_name: "电影".to_owned(),
                ..pholix_core::model::Category::default()
            },
            pholix_core::model::Category {
                type_id: "2".to_owned(),
                type_name: "剧集".to_owned(),
                ..pholix_core::model::Category::default()
            },
        ];
        let picked: Vec<&str> = pick_feed_categories(&categories)
            .into_iter()
            .map(|category| category.type_name.as_str())
            .collect();
        assert_eq!(picked, ["电影", "剧集"]);

        let plain = vec![pholix_core::model::Category {
            type_id: "9".to_owned(),
            type_name: "随便".to_owned(),
            ..pholix_core::model::Category::default()
        }];
        let picked = pick_feed_categories(&plain);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].type_name, "随便");
    }

    fn feed_category(name: &str, site_key: &str, type_id: &str) -> FeedCategory {
        FeedCategory {
            name: name.to_owned(),
            sources: vec![FeedCategorySource {
                site: Site {
                    key: site_key.to_owned(),
                    name: site_key.to_owned(),
                    ..Site::default()
                },
                category: pholix_core::model::Category {
                    type_id: type_id.to_owned(),
                    type_name: name.to_owned(),
                    ..pholix_core::model::Category::default()
                },
            }],
        }
    }

    #[test]
    fn merge_categories_dedupes_orders_by_common_names_without_cap() {
        let mut tabs = Vec::new();
        merge_feed_categories(
            &mut tabs,
            vec![
                feed_category("纪录", "a", "纪录"),
                feed_category("电影", "a", "1"),
                feed_category("电影", "a", "1"),
                feed_category("短剧", "a", "短剧"),
            ],
        );
        merge_feed_categories(
            &mut tabs,
            vec![
                feed_category("电影", "b", "10"),
                feed_category("电影", "a", "1"),
                feed_category("剧集", "b", "2"),
                feed_category("动漫", "b", "3"),
                feed_category("综艺", "b", "4"),
            ],
        );
        let names: Vec<&str> = tabs.iter().map(|tab| tab.name.as_str()).collect();
        assert_eq!(&names[..4], ["电影", "剧集", "综艺", "动漫"]);
        assert!(names.contains(&"短剧"));
        assert_eq!(names.len(), 6, "同名分类只保留一个标签");
        let movie = tabs
            .iter()
            .find(|tab| tab.name == "电影")
            .expect("电影标签存在");
        let sites: Vec<&str> = movie
            .sources
            .iter()
            .map(|source| source.site.key.as_str())
            .collect();
        assert_eq!(sites, ["a", "b"], "同名分类合并所有站点，不丢弃后来的来源");
        let mut many = Vec::new();
        let incoming: Vec<FeedCategory> = (0..30)
            .map(|index| feed_category(&format!("分类{index:02}"), "a", &format!("t{index}")))
            .collect();
        merge_feed_categories(&mut many, incoming);
        assert_eq!(many.len(), 30, "分类标签不设数量上限，排版靠横向滚动自适应");
    }

    /// 同一类内容的叫法不同（电影 / 电影片 / 影片）也聚成一个标签，来源全部保留。
    #[test]
    fn merge_categories_groups_similar_names() {
        let mut tabs = Vec::new();
        merge_feed_categories(
            &mut tabs,
            vec![
                feed_category("电影片", "a", "1"),
                feed_category("连续剧", "a", "2"),
                feed_category("大陆综艺", "a", "3"),
                feed_category("国产动漫", "a", "4"),
            ],
        );
        merge_feed_categories(
            &mut tabs,
            vec![
                feed_category("电影", "b", "10"),
                feed_category("影片", "c", "20"),
                feed_category("电视剧", "b", "11"),
                feed_category("剧集", "c", "21"),
                feed_category("日韩综艺", "b", "12"),
                feed_category("日韩动漫", "b", "13"),
                feed_category("动作片", "b", "30"),
            ],
        );
        let names: Vec<&str> = tabs.iter().map(|tab| tab.name.as_str()).collect();
        assert_eq!(
            names,
            ["电影片", "连续剧", "大陆综艺", "国产动漫", "动作片"],
            "相似叫法聚成一个标签，标签沿用第一次出现的叫法；题材各自成组"
        );
        let movie = tabs.first().expect("电影标签");
        assert_eq!(movie.sources.len(), 3, "电影片/电影/影片 三个来源都保留");
        assert_eq!(tabs[1].sources.len(), 3, "连续剧/电视剧/剧集 合并");
        assert_eq!(tabs[2].sources.len(), 2, "大陆综艺与日韩综艺合并");
        assert_eq!(tabs[3].sources.len(), 2, "国产动漫与日韩动漫合并");
        assert_eq!(tabs[4].sources.len(), 1, "题材分类不并进大类");
    }

    fn feed_vod(id: &str, name: &str) -> Vod {
        Vod {
            vod_id: id.to_owned(),
            vod_name: name.to_owned(),
            ..Vod::default()
        }
    }

    fn feed_source(site_key: &str, type_id: &str) -> CategorySource {
        CategorySource {
            site: Site {
                key: site_key.to_owned(),
                name: site_key.to_owned(),
                ..Site::default()
            },
            type_id: type_id.to_owned(),
            extend: std::collections::BTreeMap::new(),
        }
    }

    fn ok_page(index: usize, page: u32, list: Vec<Vod>, pagecount: Option<i64>) -> CategoryPage {
        CategoryPage {
            index,
            page,
            result: Ok(VodResult {
                list,
                pagecount,
                ..VodResult::default()
            }),
        }
    }

    #[test]
    fn category_feed_round_robins_sources_and_merges_same_titles() {
        let mut feed = CategoryFeed::new(vec![
            feed_source("a", "1"),
            feed_source("b", "1"),
            feed_source("a", "1"),
        ]);
        assert_eq!(feed.source_count(), 2, "同站同分类只留一份");
        let requests = feed.pending_requests();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|request| request.page == 1));
        let mut duplicate = feed_vod("b-2", "乙");
        duplicate.vod_remarks = "HD".to_owned();
        let batch = feed.accept(
            vec![
                ok_page(
                    0,
                    1,
                    vec![feed_vod("a-1", "甲"), feed_vod("a-2", "乙")],
                    Some(1),
                ),
                ok_page(1, 1, vec![duplicate, feed_vod("b-3", "丙")], Some(1)),
            ],
            24,
        );
        assert_eq!((batch.attempted, batch.ok, batch.failed), (2, 2, 0));
        let names: Vec<&str> = batch
            .items
            .iter()
            .map(|hit| hit.vod.vod_name.as_str())
            .collect();
        assert_eq!(names, ["甲", "乙", "丙"], "两站轮流取片，同名合并");
        assert_eq!(batch.items[0].site.key, "a");
        assert_eq!(batch.items[1].site.key, "b");
        assert_eq!(batch.items[1].sources, 2, "同名影片累计片源数");
        assert_eq!(batch.items[1].vod.vod_remarks, "HD", "合并时补齐缺失字段");
        assert_eq!(batch.items[2].site.key, "b");
        assert!(batch.merged.is_empty());
        assert!(!feed.has_more(), "两站都到末页");
        assert!(feed.pending_requests().is_empty());
        // 首页内容流晚到的站点补进聚合器，下一轮从它的第 1 页开始。
        assert_eq!(
            feed.add_sources(vec![feed_source("b", "1"), feed_source("c", "1")]),
            1
        );
        assert_eq!(feed.source_count(), 3);
        assert!(feed.has_more());
        let requests = feed.pending_requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].site.key, "c");
        assert_eq!(requests[0].page, 1);
    }

    #[test]
    fn category_feed_caps_each_batch_and_keeps_leftovers_for_next_page() {
        let mut feed = CategoryFeed::new(vec![feed_source("a", "1"), feed_source("b", "1")]);
        let left: Vec<Vod> = (0..15)
            .map(|index| feed_vod(&format!("a-{index}"), &format!("甲{index:02}")))
            .collect();
        let right: Vec<Vod> = (0..15)
            .map(|index| feed_vod(&format!("b-{index}"), &format!("乙{index:02}")))
            .collect();
        let batch = feed.accept(
            vec![ok_page(0, 1, left, Some(2)), ok_page(1, 1, right, Some(2))],
            CATEGORY_PAGE_SIZE,
        );
        assert_eq!(batch.items.len(), CATEGORY_PAGE_SIZE);
        assert_eq!(batch.items[0].vod.vod_name, "甲00");
        assert_eq!(batch.items[1].vod.vod_name, "乙00");
        assert_eq!(batch.items[2].vod.vod_name, "甲01");
        assert!(feed.has_more());
        assert!(
            feed.pending_requests().is_empty(),
            "缓冲区还有剩片时先不拉下一页"
        );
        let second = feed.accept(Vec::new(), CATEGORY_PAGE_SIZE);
        assert_eq!(second.items.len(), 6, "上一批溢出的 6 条留到下一批");
        assert_eq!(second.items[0].vod.vod_name, "甲12");
        assert_eq!(second.items[1].vod.vod_name, "乙12");
        let requests = feed.pending_requests();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|request| request.page == 2));
        let last = feed.accept(
            vec![
                ok_page(0, 2, Vec::new(), Some(2)),
                ok_page(1, 2, Vec::new(), Some(2)),
            ],
            CATEGORY_PAGE_SIZE,
        );
        assert!(last.items.is_empty());
        assert!(!feed.has_more(), "末页空结果后不再有更多");
        assert!(feed.pending_requests().is_empty());
    }

    #[test]
    fn category_feed_retries_failed_sources_and_dedupes_across_pages() {
        let mut feed = CategoryFeed::new(vec![feed_source("a", "1"), feed_source("b", "1")]);
        let first = feed.accept(
            vec![
                CategoryPage {
                    index: 0,
                    page: 1,
                    result: Err("超时".to_owned()),
                },
                ok_page(1, 1, vec![feed_vod("b-1", "X"), feed_vod("b-2", "Y")], None),
            ],
            CATEGORY_PAGE_SIZE,
        );
        assert_eq!((first.ok, first.failed), (1, 1));
        assert_eq!(first.error.as_deref(), Some("超时"));
        assert_eq!(first.items.len(), 2);
        assert!(feed.has_more(), "失败来源与未知页数来源都还能继续");
        let requests = feed.pending_requests();
        assert_eq!(
            requests
                .iter()
                .map(|request| (request.index, request.page))
                .collect::<Vec<_>>(),
            vec![(0, 1), (1, 2)],
            "失败来源从原页重试，成功来源翻到下一页"
        );
        let second = feed.accept(
            vec![
                ok_page(
                    0,
                    1,
                    vec![feed_vod("a-1", "x"), feed_vod("a-2", "Z")],
                    Some(1),
                ),
                ok_page(
                    1,
                    2,
                    vec![feed_vod("b-3", "Y"), feed_vod("b-4", "W")],
                    Some(2),
                ),
            ],
            CATEGORY_PAGE_SIZE,
        );
        assert_eq!((second.attempted, second.ok, second.failed), (2, 2, 0));
        let names: Vec<&str> = second
            .items
            .iter()
            .map(|hit| hit.vod.vod_name.as_str())
            .collect();
        assert_eq!(names, ["Z", "W"], "跨页同名只出现一次");
        let merged: Vec<(usize, &str)> = second
            .merged
            .iter()
            .map(|merge| (merge.index, merge.vod.vod_name.as_str()))
            .collect();
        assert_eq!(merged, [(0, "x"), (1, "Y")], "重复命中指回已有下标");
        assert!(!feed.has_more());
    }

    #[test]
    fn category_feed_treats_same_name_different_year_as_distinct_and_prefers_richer() {
        let mut feed = CategoryFeed::new(vec![feed_source("a", "1")]);
        let mut first = feed_vod("a-1", "同名");
        first.vod_year = "2024".to_owned();
        let mut other_year = feed_vod("a-2", "同名");
        other_year.vod_year = "2025".to_owned();
        let mut richer = feed_vod("a-3", "同名");
        richer.vod_remarks = "HD".to_owned();
        richer.vod_pic = "https://example.test/p.jpg".to_owned();
        let batch = feed.accept(
            vec![ok_page(0, 1, vec![first, other_year, richer], Some(1))],
            CATEGORY_PAGE_SIZE,
        );
        assert_eq!(
            batch.items.len(),
            2,
            "同名不同年是两部作品，缺年份的并入先出现的 2024"
        );
        assert_eq!(batch.items[0].sources, 1, "同一站点重复只算一个片源");
        assert_eq!(batch.items[0].vod.vod_id, "a-3", "数据更全的条目当主条目");
        assert_eq!(batch.items[0].vod.vod_remarks, "HD");
        assert_eq!(
            batch.items[0].vod.vod_year, "2024",
            "主条目从旧主条目补全年份"
        );
        assert_eq!(batch.items[0].refs.len(), 1);
        assert_eq!(batch.items[1].vod.vod_year, "2025");
        assert_eq!(batch.items[1].sources, 1);
    }

    #[test]
    fn category_feed_reports_all_failed_rounds() {
        let mut feed = CategoryFeed::new(vec![feed_source("a", "1"), feed_source("b", "1")]);
        let batch = feed.accept(
            vec![
                CategoryPage {
                    index: 0,
                    page: 1,
                    result: Err("超时".to_owned()),
                },
                CategoryPage {
                    index: 1,
                    page: 1,
                    result: Err("拒绝连接".to_owned()),
                },
            ],
            CATEGORY_PAGE_SIZE,
        );
        assert_eq!((batch.attempted, batch.ok, batch.failed), (2, 0, 2));
        assert_eq!(batch.error.as_deref(), Some("超时"));
        assert!(batch.items.is_empty());
        assert_eq!(
            feed.pending_requests().len(),
            2,
            "全部失败后下次仍重试同一页"
        );
    }

    #[test]
    fn home_feed_with_no_sites_returns_none() {
        assert!(home_feed(Vec::new(), None).is_none());
    }
}

/// 分享页嗅探的纯解析部分：给定页面 HTML，找出真实媒体地址。
#[cfg(test)]
mod sniff_tests {
    use super::*;

    #[test]
    fn share_page_script_url_is_resolved_against_the_page_host() {
        let html = r#"<!DOCTYPE html><html><head><script>
        const vid = "bbc38e106af6bea9681ffb3609c50cbd";
        const url = "/20261227/49472_bbc38e10/index.m3u8?sign=f763481859881b04ad8086521b74fde2";
        </script></head></html>"#;
        let found = extract_media_url("https://setup.ffzy-ting.com/share/bbc38e10", html);
        assert_eq!(
            found.as_deref(),
            Some(
                "https://setup.ffzy-ting.com/20261227/49472_bbc38e10/index.m3u8?sign=f763481859881b04ad8086521b74fde2"
            )
        );
    }

    #[test]
    fn absolute_and_protocol_relative_media_urls_are_kept() {
        let absolute = r#"<video src="https://cdn.example.com/a/b.mp4?token=1"></video>"#;
        assert_eq!(
            extract_media_url("https://site.example/play", absolute).as_deref(),
            Some("https://cdn.example.com/a/b.mp4?token=1")
        );
        let relative_scheme = r#"<source src="//cdn.example.com/list.m3u8">"#;
        assert_eq!(
            extract_media_url("http://site.example/share/1", relative_scheme).as_deref(),
            Some("https://cdn.example.com/list.m3u8")
        );
    }

    #[test]
    fn a_page_without_media_yields_none() {
        let html = "<html><body>404 找不到页面</body></html>";
        assert!(extract_media_url("https://site.example/share/x", html).is_none());
    }

    /// 联网：非凡采集分享页 → 真实 m3u8（社区默认源的典型形态）。
    /// `cargo test -p pholix-app --lib real_share_page_sniff -- --ignored --nocapture`
    #[test]
    #[ignore = "联网：非凡采集分享页嗅探"]
    fn real_share_page_sniff() {
        let rx = sniff_media(
            "https://setup.ffzy-ting.com/share/bbc38e106af6bea9681ffb3609c50cbd".to_owned(),
            std::collections::BTreeMap::new(),
            None,
        )
        .expect("spawn sniff");
        let loaded = rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("sniff result");
        match loaded {
            Loaded::Parsed { url, .. } => {
                assert!(url.contains(".m3u8"), "应嗅探到 m3u8，实际 {url}");
                eprintln!("sniffed: {url}");
            }
            other => panic!("sniff failed: {other:?}"),
        }
    }
}

/// 取证专用：单站点首页与错误的原始结果（`scripts/sources-matrix.sh` 的首页探测走这里）。
#[cfg(test)]
pub(crate) fn fetch_home_page_debug(site: &Site) -> Result<VodResult, pholix_spider::SpiderError> {
    fetch_home_page(site)
}

#[cfg(all(
    test,
    not(target_arch = "wasm32"),
    any(
        target_os = "macos",
        target_os = "linux",
        target_os = "windows",
        target_os = "ios"
    )
))]
mod home_feed_tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn plain_site(key: &str) -> Site {
        Site {
            key: key.to_owned(),
            name: key.to_owned(),
            kind: Some(1),
            api: format!("https://{key}.example/api.php/provide/vod"),
            ..Site::default()
        }
    }

    fn spider_site(key: &str) -> Site {
        Site {
            key: key.to_owned(),
            name: key.to_owned(),
            kind: Some(3),
            api: format!("csp_{key}"),
            ..Site::default()
        }
    }

    /// 一批采集站全失效时，插件站仍要拿到名额：两类站点交错排序，且不超过上限。
    #[test]
    fn feed_targets_interleaves_plain_and_spider_sites() {
        let mut sites = Vec::new();
        for index in 0..6 {
            sites.push(plain_site(&format!("plain{index}")));
        }
        for index in 0..3 {
            sites.push(spider_site(&format!("spider{index}")));
        }
        sites.push(Site {
            key: "blank".to_owned(),
            api: "  ".to_owned(),
            ..Site::default()
        });
        let targets = feed_targets(sites);
        assert_eq!(targets.len(), 9, "6 采集 + 3 插件，空 api 的不计入");
        let keys: Vec<&str> = targets.iter().map(|site| site.key.as_str()).collect();
        assert_eq!(
            keys[..6],
            [
                "plain0", "spider0", "plain1", "spider1", "plain2", "spider2"
            ]
        );
    }

    /// 只有一类站点时，按原顺序取满名额。
    #[test]
    fn feed_targets_keeps_single_kind_order() {
        let sites: Vec<Site> = (0..3)
            .map(|index| spider_site(&format!("s{index}")))
            .collect();
        let keys: Vec<String> = feed_targets(sites)
            .into_iter()
            .map(|site| site.key)
            .collect();
        assert_eq!(keys, ["s0", "s1", "s2"]);
    }
}
