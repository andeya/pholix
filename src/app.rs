//! 应用外壳：窗口配置、路由状态与首帧。
//!
//! 首页 -> 分类 -> 影片列表 -> 详情；直播独立入口。站点请求在后台线程执行，
//! UI 线程通过 `poll` 取结果，不阻塞首帧或按键。

use std::fmt;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

mod actions;
mod bootstrap;
mod cast;
mod chatgpt;
mod config;
mod core;
mod covers;
mod danmaku;
mod data_transfer;
mod dialog;
mod dialog_session;
mod dialog_state;
mod fonts;
mod keys;
mod library;
mod live;
mod media;
mod media_session;
mod nav;
mod open_url;
#[cfg(not(target_arch = "wasm32"))]
mod pcm;
mod playback;
mod player;
mod player_remote;
mod poll;
mod services;
mod setup;
mod silence;
#[cfg(test)]
mod sources_matrix;
mod state;
mod store;
mod subtitle;
mod subtitle_services;
mod tap;
mod translation;
mod update;
mod view;
mod voice_subtitle;
mod web;
mod window;
#[cfg(any(target_os = "windows", test))]
pub(crate) mod windows;

// 子模块对 `app` 内其它子模块同样可见：统一在此再导出。
pub(crate) use cast::*;
pub(crate) use chatgpt::*;
pub(crate) use config::*;
pub(crate) use covers::*;
pub(crate) use danmaku::{danmaku_items, danmaku_lane_plan, danmaku_window};
pub(crate) use data_transfer::*;
pub(crate) use dialog_state::*;
pub(crate) use fonts::*;
pub(crate) use live::*;
pub(crate) use media::MediaPlayback;
pub(crate) use media_session::*;
pub(crate) use open_url::*;
pub(crate) use playback::*;
pub(crate) use player::{PlayMode, SkipSide};
pub(crate) use setup::*;
pub(crate) use state::*;
pub(crate) use store::*;
pub(crate) use subtitle::*;
pub(crate) use subtitle_services::*;
pub(crate) use translation::*;
pub(crate) use update::*;
pub(crate) use voice_subtitle::*;
pub(crate) use window::*;

use keys::on_key;
#[cfg(not(target_arch = "wasm32"))]
use keys::{remote_media_key, remote_nav_key};
use poll::poll;
use view::{danmaku_target, install_url, run_install, view};

use pholix_core::config::{ConfigDocument, Depot, VodConfig, parse_json};
use pholix_core::dialog::{DialogCommand, DialogOutcome, DialogSession};
use pholix_core::model::{Category, Danmaku, Parse, Result as VodResult, Site};
use pholix_feature_browse::BrowseState;
use pholix_feature_detail::{DetailState, PickerKind};
use pholix_feature_home::{HistoryPreview, HomeState, PosterPreview, ShelfPreview};
use pholix_feature_list::{ListOrigin, ListState};
use pholix_feature_live::{LiveState, ProgramPreview};
use pholix_feature_me::{MeEntry, MeState};
use pholix_feature_player::{DanmakuSearchAction, DanmakuSearchState};
use pholix_feature_plugins::{PluginEntry, PluginsState};
use pholix_feature_search::{SearchAction, SearchHit, SearchState};
use pholix_feature_settings::{
    ChatGptAccountAction, ChatGptAccountState, Settings, SettingsAction, SettingsState,
    SubtitleKeysState, SubtitleServicesState, TextSettingKind, TextSettingState,
    TranslationServiceEditState, TranslationServicesAction, TranslationServicesState,
};
use pholix_platform::update::{InstallAction, ReleaseInfo};
use rune::{
    App, AppSpec, Color, Cx, Drag, El, Key, KeyEvent, MediaKey, MediaStream, Phase, Player,
    SurfaceFit, TextEdit, Tx, Waker, col, el, row, text, text_input,
};

use crate::catalog::{self, Loaded};
use crate::report;

/// 内置测试片段：四个色块循环，用来判定媒体后端是否可用。
const DEMO_CLIP: &[u8] = include_bytes!("../assets/media/rgbw.mp4");

/// 播放页无操作多少秒后自动隐藏顶部栏与控制坞。
const PLAYER_CONTROLS_IDLE_SECS: f64 = 3.0;

/// 剪贴板导入只接受 http(s) 远程配置地址；本地路径通过「填写配置地址」输入。
fn is_config_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && !url.chars().any(char::is_whitespace)
}

/// 配置的基准地址：远程配置才有可用于解析相对路径的基准 URL。
fn config_base_url(config_url: &str) -> Option<String> {
    let url = config_url.trim();
    (url.starts_with("http://") || url.starts_with("https://")).then(|| url.to_owned())
}

/// 把配置里的 `./`、`../` 相对路径按配置地址解析为绝对 URL；其余原样返回。
fn resolve_config_url(base: Option<&str>, value: &str) -> String {
    let value = value.trim();
    if value.is_empty() || !(value.starts_with("./") || value.starts_with("../")) {
        return value.to_owned();
    }
    let Some(base) = base else {
        return value.to_owned();
    };
    url::Url::parse(base)
        .ok()
        .and_then(|base| base.join(value).ok())
        .map_or_else(|| value.to_owned(), |url| url.to_string())
}

/// 解析配置里的 JAR 地址；去掉元数据后再按配置地址补全。
fn resolve_config_jar(base: Option<&str>, value: &str) -> String {
    let path = value.split(';').next().unwrap_or(value).trim();
    resolve_config_url(base, path)
}

/// 被当前构建跳过的点播源统计；UI 用它解释为什么站点变少。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SkippedSites {
    pub(crate) total: usize,
    pub(crate) java: usize,
    pub(crate) node: usize,
}

/// 过滤当前构建无法运行的点播源：去掉隐藏项与无法执行的插件源，并解析相对插件地址。
fn filter_supported_sites(sites: Vec<Site>, base: Option<&str>) -> (Vec<Site>, SkippedSites) {
    let mut kept = Vec::with_capacity(sites.len());
    let mut skipped = SkippedSites::default();
    for mut site in sites {
        if site.hide == Some(1) {
            continue;
        }
        if site.kind == Some(3) {
            site.api = resolve_config_url(base, &site.api);
            site.ext = resolve_config_url(base, &site.ext);
            site.jar = resolve_config_jar(base, &site.jar);
        }
        if catalog::site_supported(&site) {
            kept.push(site);
        } else {
            skipped.total += 1;
            match pholix_spider::SpiderKind::detect(&site.api) {
                Some(pholix_spider::SpiderKind::Java) => skipped.java += 1,
                Some(pholix_spider::SpiderKind::Node) => skipped.node += 1,
                _ => {}
            }
        }
    }
    (kept, skipped)
}

/// 把目录层的原始搜索结果转成搜索页条目（整批与流式批次共用）。
fn feature_search_hits(hits: Vec<catalog::SearchHit>) -> Vec<SearchHit> {
    hits.into_iter()
        .map(|hit| SearchHit {
            site: hit.site,
            vod: hit.vod,
            sources: 1,
        })
        .collect()
}

/// headless 搜索场景共用的示例命中。
fn demo_search_hit(site: &str, name: &str, remark: &str, year: &str) -> SearchHit {
    SearchHit {
        site: Site {
            key: site.to_owned(),
            name: site.to_owned(),
            ..Site::default()
        },
        vod: pholix_core::model::Vod {
            vod_name: name.to_owned(),
            vod_remarks: remark.to_owned(),
            vod_year: year.to_owned(),
            ..pholix_core::model::Vod::default()
        },
        sources: 1,
    }
}

/// 需要调用站点 `playerContent` 解析播放地址：type 4 与 type 3（JS/Python 插件）。
fn needs_player_content(site: &Site) -> bool {
    site.kind == Some(4) || pholix_spider::plain::is_spider(site)
}

/// 播放地址校验：HTTP(S)、无空白/控制字符、≤4096 字节。
fn playable_media_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    url.len() <= 4096
        && !url.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        && (lower.starts_with("http://") || lower.starts_with("https://"))
}

/// 可解析的字幕轨格式：URL 必须是 http(s)，格式取 `format` 或扩展名。
fn track_format(sub: &pholix_core::model::Sub) -> Option<pholix_subtitle::Format> {
    if pholix_subtitle::service::open_subtitles_file_id(&sub.url).is_some() {
        return Some(
            pholix_subtitle::Format::detect(if sub.format.is_empty() {
                "srt"
            } else {
                &sub.format
            })
            .unwrap_or(pholix_subtitle::Format::Srt),
        );
    }
    if !(sub.url.starts_with("http://")
        || sub.url.starts_with("https://")
        || sub.url.starts_with("local:"))
    {
        return None;
    }
    pholix_subtitle::Format::detect(if sub.format.is_empty() {
        &sub.url
    } else {
        &sub.format
    })
}

/// 字幕轨 `format` 字段用的短名。
fn format_name(format: pholix_subtitle::Format) -> &'static str {
    match format {
        pholix_subtitle::Format::Srt => "srt",
        pholix_subtitle::Format::Vtt => "vtt",
        pholix_subtitle::Format::Ass => "ass",
        pholix_subtitle::Format::Ttml => "ttml",
    }
}

/// 本地字幕上限；超过视为误选文件。
const MAX_LOCAL_SUBTITLE_BYTES: usize = 8 * 1024 * 1024;

/// 外部字体上限；超过视为误选文件。
const MAX_SUBTITLE_FONT_BYTES: usize = 32 * 1024 * 1024;

/// 当前页面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    Home,
    /// 我的：历史、收藏、内容源、设置。
    Me,
    /// 管理片源：启用/停用与可达状态。
    Sources,
    Browse,
    List,
    Detail,
    Live,
    Epg,
    History,
    Favorites,
    Search,
    Settings,
    Keys,
    SubtitleServices,
    TranslationServices,
    TranslationServiceEdit,
    ChatGptAccount,
    Cast,
    Dialog,
    Web,
    Player,
    /// 播放页的线路/选集浮层；媒体继续播放。
    Picker,
    /// 播放页的「音效」面板。
    AudioEffect,
    /// 播放页的「音轨翻译」面板（音频分支）。
    VoiceSubtitle,
    /// 播放页的弹幕库手动搜索；媒体继续播放。
    DanmakuSearch,
    /// 软件更新页。
    Update,
    /// 开源许可与版本信息。
    License,
}

impl Screen {
    /// 覆盖在宿主页上的浮层：不进返回栈，返回只是收起回宿主页。
    pub(crate) fn is_overlay(self) -> bool {
        matches!(
            self,
            Screen::Picker
                | Screen::AudioEffect
                | Screen::VoiceSubtitle
                | Screen::DanmakuSearch
                | Screen::Keys
                | Screen::SubtitleServices
                | Screen::TranslationServices
                | Screen::TranslationServiceEdit
                | Screen::ChatGptAccount
        )
    }

    /// 返回栈为空时当前页的默认归属上一层。
    pub(crate) fn parent(self) -> Screen {
        match self {
            Screen::Home | Screen::Live | Screen::Me => Screen::Home,
            Screen::Sources | Screen::History | Screen::Favorites | Screen::Settings => Screen::Me,
            Screen::Browse | Screen::Search | Screen::Detail | Screen::Player | Screen::Web => {
                Screen::Home
            }
            Screen::List => Screen::Browse,
            Screen::Epg => Screen::Live,
            Screen::Cast | Screen::Update | Screen::License => Screen::Settings,
            Screen::Picker
            | Screen::AudioEffect
            | Screen::VoiceSubtitle
            | Screen::DanmakuSearch => Screen::Player,
            Screen::Keys | Screen::SubtitleServices | Screen::TranslationServices => {
                Screen::Settings
            }
            Screen::TranslationServiceEdit | Screen::ChatGptAccount => Screen::TranslationServices,
            Screen::Dialog => Screen::Home,
        }
    }
}

fn format_seconds(seconds: i64) -> String {
    let seconds = seconds.max(0);
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// `Waker` 不是 `Debug`；包一层只用于调试输出。
#[derive(Default)]
struct Wake(Option<Waker>);

/// 最近一次异步请求的上下文；错误页可据此原样重试。
#[derive(Debug, Clone)]
pub(crate) enum RetryAction {
    Home(Site),
    Category {
        site: Site,
        type_id: String,
        extend: std::collections::BTreeMap<String, String>,
        page: String,
        append: bool,
    },
    /// 首页分类标签的多来源聚合：重试当前一轮站点请求。
    CategoryFeed {
        append: bool,
    },
    Detail {
        site: Site,
        id: String,
    },
    Player {
        site: Site,
        flag: String,
        id: String,
    },
    Parse {
        parse: Parse,
        url: String,
        header: std::collections::BTreeMap<String, String>,
    },
}

/// 根状态：路由、各 feature 状态与自检播放器。
#[derive(Debug)]
pub struct AppState {
    screen: Screen,
    /// 返回栈：栈顶是当前页的上一层；顶层目的地切换时清空。
    nav: Vec<Screen>,
    home: HomeState,
    /// 我的页：入口焦点。
    me: MeState,
    /// 电视/大屏首页快捷导航的焦点下标；桌面与手机恒为 `None`。
    home_menu: Option<usize>,
    /// 首页时钟上一次刷新的整分钟；分钟级刷新避免每秒重绘整棵视图树。
    home_clock_min: i64,
    /// 应用启动时刻；没有起播请求记录时首播耗时退回到这里。
    started_at: std::time::Instant,
    /// 第一次起播请求发出的时间；`first_play_ms` 从它算起。
    play_started_at: Option<std::time::Instant>,
    /// 第一次进入播放（媒体 Playing）距起播请求的毫秒数；只记一次。
    first_play_ms: Option<u128>,
    /// 上一次渲染时的播放位置（秒）：音频无视频表面重绘信号，位置变化要靠这里触发重绘。
    playback_clock: f64,
    /// 首次启动且没有用户配置时的内置推荐源；后台拉取结果。
    default_source: Option<Receiver<Result<DefaultSource, String>>>,
    /// 内置源成功载入后记住来源地址：相对插件路径按它补全。
    default_source_base: Option<String>,
    /// 首页货架（站点 + 影片）；与 `home` 的纯视图数据一一对应。
    home_shelves: Vec<catalog::FeedShelf>,
    /// 首页分类标签对应的站点与分类定义；下标 = `home.active_tab() - 1`。
    home_categories: Vec<catalog::FeedCategory>,
    /// 首页分类标签的多来源聚合状态；浏览页单站列表不使用它。
    category_feed: Option<catalog::CategoryFeed>,
    /// 首页货架流：任一站点到达即刷新。
    home_feed: Option<Receiver<catalog::FeedEvent>>,
    /// 卡片播放图标进入详情后，详情落地即起播第一集/续播。
    detail_autoplay: bool,
    depot: Option<DepotState>,
    parses: Vec<Parse>,
    /// 网页解析会话（`Parse` type 0/2/3/4）：系统 WebView 里等 iframe 出播放地址。
    web_parse: Option<crate::webparse::WebParse>,
    /// 网页解析结果的请求头（沿用播放载荷的 `header`）。
    web_parse_header: std::collections::BTreeMap<String, String>,
    /// 取证场景用：首帧（本地服务已起）再启动网页解析，见 `spec` 的 `webparse` 场景。
    #[cfg(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_os = "ios",
        target_os = "android"
    ))]
    web_parse_probe: Option<(String, String)>,
    /// 配置 `flags`：这些线路的播放地址必须再走解析服务。
    config_flags: Vec<String>,
    /// 配置 `danmaku`：弹幕库搜索地址模板，设置页填写优先。
    config_danmaku: String,
    browse: BrowseState,
    /// 分类页顶部的片源切换焦点；`Some` 表示焦点在片源条上，`None` 在分类/筛选里。
    browse_site_cursor: Option<usize>,
    list: Option<ListState>,
    detail: Option<DetailState>,
    /// 桌面端音量区悬停展开：鼠标进入音量区时展开原地滑块。
    player_volume_open: bool,
    /// 播放页是否全屏：非全屏控制栏常显，全屏浮层才按空闲自动隐藏。
    player_fullscreen: bool,
    /// 播放页锁屏：隐藏控制栏并忽略画面手势，只留解锁按钮。
    player_locked: bool,
    /// Android 系统画中画浮窗中：播放页只画视频画面，不叠控制栏/字幕/弹幕。
    player_in_pip: bool,
    /// 播放画面亮度 0..1（手势左半屏上下滑调节）：支持系统亮度的平台直接写窗口/屏幕亮度，
    /// 其余平台用舞台遮罩压暗。
    player_brightness: f32,
    /// 播放页是否已改过亮度（离开播放页时清零并还原系统亮度）。
    player_brightness_overridden: bool,
    /// 当前作品是否已收藏（播放页右上角五角星状态）。
    player_favorite: bool,
    /// 长按画面加速前保存的倍速；`Some` 表示正在按住加速。
    player_speed_hold: Option<f32>,
    /// 桌面/Web 的画面旋转档位（0..3，每档 90°）；移动端改走系统屏幕方向。
    player_rotation: u8,
    /// 移动端请求的横竖屏：`Some(true)` 横屏，`Some(false)` 竖屏，`None` 未改过。
    player_landscape: Option<bool>,
    /// 鼠标是否悬停在播放页底栏上：全屏时悬停期间不自动隐藏。
    player_dock_hover: bool,
    /// 当前作品除主来源外的其它来源：详情页用来聚合多来源线路。
    detail_sources: Vec<pholix_core::work::SourceRef>,
    /// 其它来源详情在途请求。
    detail_sources_pending: Option<Receiver<Loaded>>,
    picker: Option<PickerKind>,
    /// 递增后旧封面结果全部丢弃，避免换页后把图贴到新列表的同一下标。
    cover_epoch: u64,
    cover_queue: std::collections::VecDeque<CoverJob>,
    /// 在途封面任务：最多 [`COVER_CONCURRENCY`] 个并发，串行会把一屏海报拖成十几秒。
    cover_pending: Vec<CoverPending>,
    live: Option<LiveState>,
    /// 直播配置/直播源后台加载通道；`Some` 表示任务尚未完成。
    live_pending: Option<Receiver<LiveEvent>>,
    /// 直播页是否正在等待后台加载。
    live_loading: bool,
    /// 直播加载失败原因；`None` 表示没有失败。
    live_error: Option<String>,
    /// 直播配置里的全部源；单源时长度为 1。
    live_sources: Vec<pholix_live::model::Live>,
    live_source: usize,
    current_site: Option<Site>,
    current_category: Option<Category>,
    /// 当前配置里所有受支持的站点（含用户停用项），供「管理片源」与重新启用使用。
    source_directory: Vec<Site>,
    pending: Option<Receiver<Loaded>>,
    /// 最近一次在途请求的重试上下文；成功后清空，失败时保留给错误页。
    retry_action: Option<RetryAction>,
    list_page: u32,
    list_pages: i64,
    list_append: bool,
    taps: pholix_ui::Taps,
    /// 侧栏品牌图标：启动时解码一次，取代原先的字母占位块。
    brand_icon: Option<rune::Image>,
    error: Option<String>,
    /// 供网页遥控 `/log/info` 查看的最近日志；越旧越靠前，最多 [`LOG_CAPACITY`] 条。
    logs: std::collections::VecDeque<String>,
    player_title: String,
    /// 播放页「音效」面板（仅自解码 PCM 播放时可用）。
    audio_effect: pholix_feature_settings::audio::AudioEffectPanel,
    /// 播放页「音轨翻译」：目标语言、任务状态与产出的字幕行。
    voice: VoiceSubtitle,
    /// Episode name when it differs from the film title.
    player_artist: String,
    /// Episode label used as the subtitle season/episode input.
    player_episode_label: String,
    /// Current poster for the web remote; empty when unknown.
    player_artwork: String,
    player_from_live: bool,
    /// 直播流开始等待的时刻（毫秒时间戳）；0 表示尚未计时。
    live_wait_started: i64,
    /// 播放页高级设置面板是否展开；默认只显示常用控制，避免首屏控件堆叠。
    player_more: bool,
    /// 播放页「播放信息」浮层是否展开。
    player_info: bool,
    /// 定时关闭：分钟数与到期时刻（秒）；到期暂停并清空。
    player_sleep_minutes: Option<u16>,
    player_sleep_at: Option<f64>,
    /// 定时关闭剩余秒数，每帧刷新供设置面板显示倒计时。
    player_sleep_remaining: Option<u64>,
    /// 播放页轻提示（收藏结果、定时设置等）。
    player_notice: Option<PlayerNotice>,
    /// 播放页「字幕样式」浮层是否展开。
    player_subtitle_style: bool,
    /// 播放页「弹幕样式」浮层是否展开。
    player_danmaku_style: bool,
    /// 播放页「片头片尾时长」浮层是否展开。
    player_skip_sheet: bool,
    /// 片头时长浮层的手填输入（`mm:ss` 或秒；留空表示自动）。
    skip_opening_input: TextEdit,
    /// 片尾时长浮层的手填输入（`mm:ss` 或秒；留空表示自动）。
    skip_ending_input: TextEdit,
    /// 片头片尾时长浮层的校验错误。
    player_skip_error: Option<String>,
    /// 跳过静音扫描出的静音段（秒，起止；按开始时间升序且互不重叠）。
    silence_gaps: Vec<(f64, f64)>,
    /// 已发起静音扫描的播放地址；同地址不重复扫。
    silence_scan_url: String,
    /// 在途的静音扫描线程。
    silence_pending: Option<Receiver<Vec<(f64, f64)>>>,
    /// 电视遥控菜单的光标；`None` 表示菜单收起。
    player_remote_menu: Option<usize>,
    /// 分享页/播放页嗅探的在途请求（HTML → 真实媒体地址）。
    sniff_pending: Option<Receiver<Loaded>>,
    /// 嗅探成功后继续起播所需的上下文：源地址、请求头、是否可预取。
    sniff_resume: Option<(String, std::collections::BTreeMap<String, String>, bool)>,
    /// 播放页控件是否可见：播放中 3 秒无操作后隐藏，任意按键/点击/暂停时恢复。
    player_controls_visible: bool,
    /// 用户单击画布主动收起控制栏；下一次交互、暂停或展开面板时恢复。
    player_controls_manually_hidden: bool,
    /// 上次播放交互时间；`-1.0` 表示下一次 tick 重新计时。
    player_controls_at: f64,
    /// 已同步给系统媒体会话的播放状态；`None` 表示当前没有活跃会话。
    now_playing: Option<media_session::NowPlaying>,
    /// 上次同步系统媒体会话的时间（秒）。
    now_playing_at: f64,
    /// 自解码 PCM 会话（音效与音轨翻译的出声路径）；平台播放器保留画面并被静音。
    #[cfg(not(target_arch = "wasm32"))]
    pcm: Option<crate::pcm::PcmSession>,
    /// 当前可自解码的播放源（地址 + 请求头）；直播、非 http(s) 时为 `None`。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_source: Option<(String, std::collections::BTreeMap<String, String>)>,
    /// 已失败过的播放源地址：同一地址不自动重试，避免失败循环。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_failed: String,
    /// PCM 接管声音期间的用户静音意图（平台播放器被系统静音）。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_muted: bool,
    /// PCM 接管声音期间的用户音量意图（0..1）。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_volume: f32,
    /// 是否已调用 PCM 输出的 `play()`，避免每帧重复起停。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_output_playing: bool,
    /// 设备已渲染的 PCM 帧数采样与停住起点：`play()` 后一直不出声就回退平台音频。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_rendered: u64,
    #[cfg(not(target_arch = "wasm32"))]
    pcm_stall_at: Option<i64>,
    /// 缓冲连续空着的起点（`None` 表示有数据）。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_starve_at: Option<i64>,
    /// 出帧开始稳定的时刻；中途停顿或缓冲见底就清零（接管判定用）。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_settle_at: Option<i64>,
    /// PCM 是否已接管声音（平台播放器增益淡到 0 之后才置真）。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_owned: bool,
    /// 平台播放器当前增益：1.0 全程由平台出声，0.0 已完全交给 PCM。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_gain: f32,
    /// 上一次推进增益的时刻（算跨帧步长）。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_gain_at: Option<i64>,
    /// 上一次采到的画面时间（判定回退/重播与大跳）。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_video_pos: f64,
    /// 画面开始"真正在走"的位置；够 `PCM_VIDEO_START_MS` 才允许 PCM 出声。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_video_from: Option<f64>,
    /// 是否自动开启自解码 PCM 会话（单元测试默认关闭，避免真实网络请求）。
    #[cfg(not(target_arch = "wasm32"))]
    pcm_auto: bool,
    /// 已下载好的当前封面字节（Apple/Android 媒体会话不抓远程 URL）。
    #[cfg(not(target_arch = "wasm32"))]
    session_artwork: Option<media_session::ArtworkBytes>,
    /// 在途的封面字节下载：原始封面串 + 结果通道。
    #[cfg(not(target_arch = "wasm32"))]
    session_artwork_pending: Option<media_session::ArtworkPending>,
    /// 最近一次下载失败的封面串；同一地址不反复重试。
    #[cfg(not(target_arch = "wasm32"))]
    session_artwork_miss: String,
    /// 需要外部应用接管的播放地址（`thunder://` 解码失败、`magnet:`、`tvbus://`）。
    pending_external_play: Option<String>,
    /// TV 遥控协议 `/remote` 的播放会话 key（32 位小写十六进制）；每次起播换新。
    #[cfg(not(target_arch = "wasm32"))]
    media_key: String,
    epg: Vec<pholix_live::epg::EpgChannel>,
    epg_state: Option<EpgState>,
    epg_pending: Option<Receiver<Vec<pholix_live::epg::EpgChannel>>>,
    epg_tick: f64,
    play_rate: f32,
    subtitles: Vec<pholix_subtitle::Cue>,
    sub_tracks: Vec<pholix_core::model::Sub>,
    sub_index: usize,
    subtitle_pending: Option<Receiver<SubtitlePayload>>,
    /// 正在进行的字幕翻译任务；None 表示未在翻译。
    translation_task: Option<Arc<TranslationTask>>,
    translation_progress_shown: (usize, usize),
    /// 最近成功的字幕翻译（缓存键 → 译文），避免同一字幕重复调用服务。
    translation_cache: Vec<(String, Vec<pholix_subtitle::Cue>)>,
    subtitle_search: Option<Receiver<SubtitleBatch>>,
    /// SubtitleDB 的下一页：查询条件 + offset。
    subtitle_more: SubtitleMore,
    subtitle_note: String,
    /// 本地载入的字幕：文件名与解析结果，供轨道切换复用。
    local_subtitles: std::collections::BTreeMap<String, Vec<pholix_subtitle::Cue>>,
    /// OpenSubtitles 占位地址 → 已解析的下载链接；同一字幕轨切换回来不再消耗下载配额。
    resolved_subtitles: std::collections::BTreeMap<String, String>,
    /// 字幕显示延迟（秒）：正数表示字幕更晚出现。
    subtitle_delay: f64,
    subtitle_on: bool,
    /// 外部字幕字体的字体族名（已注册到 Rune）；`None` 用内置字体。
    subtitle_font_family: Option<String>,
    /// 外部弹幕字体的字体族名（已注册到 Rune）；`None` 用内置字体。
    danmaku_font_family: Option<String>,
    /// 待注册的字幕字体字节：启动时从数据目录读入，在 `poll` 里交给 Rune。
    pending_subtitle_font: Option<Vec<u8>>,
    /// 待注册的弹幕字体字节。
    pending_danmaku_font: Option<Vec<u8>>,
    /// 设置页请求选择字体文件；`poll` 拿到 `Tx` 后弹出选择器。
    pending_font_pick: Option<FontSlot>,
    /// 设置页请求导入导出数据；`poll` 拿到 `Tx` 后弹出保存/选择文件对话框。
    pending_data_transfer: Option<PendingDataTransfer>,
    playback_report: Option<report::Reporter>,
    report_item: Option<serde_json::Value>,
    report_site: Option<Site>,
    #[cfg_attr(
        target_arch = "wasm32",
        allow(dead_code, reason = "浏览器不调用插件 action")
    )]
    report_tx: std::sync::mpsc::Sender<Result<i32, String>>,
    report_rx: Receiver<Result<i32, String>>,
    danmaku: Vec<pholix_danmaku::Entry>,
    /// 与 `danmaku` 对应的滚动轨道；加载时一次算好，逐帧稳定。
    danmaku_lanes: Vec<usize>,
    danmaku_sources: Vec<Danmaku>,
    /// 插件下发且能识别的弹幕源；遥控页可在其中切换。
    danmaku_tracks: Vec<String>,
    danmaku_index: usize,
    /// 起播地址：没有插件弹幕源时按它识别平台。
    danmaku_fallback: String,
    danmaku_pending: Option<Receiver<Vec<pholix_danmaku::Entry>>>,
    /// 弹幕库自动搜索。
    danmaku_search: Option<Receiver<Result<Vec<pholix_danmaku::search::ApiItem>, String>>>,
    /// 发起搜索时的 `history_key + episode_url`；切集后丢弃旧结果。
    danmaku_search_key: Option<(String, String)>,
    /// 播放页手动弹幕搜索页。
    danmaku_search_page: Option<DanmakuSearchState>,
    /// 手动弹幕搜索请求。
    danmaku_manual: Option<Receiver<Result<Vec<pholix_danmaku::search::ApiItem>, String>>>,
    /// 插件直播弹幕：持续到达的小批次，时间按当前播放进度填充。
    danmaku_stream: Option<Receiver<Vec<pholix_danmaku::Entry>>>,
    danmaku_on: bool,
    skip_segments: Vec<pholix_playback::skip::Segment>,
    /// 历史里的片头/片尾手写值；`TIME_UNSET` 表示自动。
    skip_opening: i64,
    skip_ending: i64,
    /// 历史里的画面比例；`None` 表示用设置页的全局默认值。
    history_scale: Option<u8>,
    /// 选集倒序；详情剧集已按此顺序排列。
    rev_sort: bool,
    /// 倒序播放：下一集/预取方向反转。
    rev_play: bool,
    /// 当前直播频道使用的线路下标。
    live_line: usize,
    /// 播放载荷 `position`（毫秒）；与历史/片头取大后起播。
    result_position_ms: i64,
    playback_failed: bool,
    /// 播完一集后的行为：自动下一集（默认）、单集循环或播完停止。
    play_mode: PlayMode,
    /// 当前自动换源阶段；为空表示没有在搜索/拉详情。
    fallback_stage: Option<FallbackStage>,
    /// 自动换源搜索结果（已过滤），按顺序尝试。
    fallback_hits: Vec<catalog::SearchHit>,
    /// 已尝试过的 `站点键 + 影片 id`。
    fallback_failed: std::collections::BTreeSet<String>,
    /// 所有候选都已试完：错误面板不再给「换源」。
    fallback_exhausted: bool,
    /// 自动换源要接续的播放位置（毫秒）；换源成功起播时消费。
    fallback_resume_ms: i64,
    /// 触发搜索的片名；换片名时清空失败集合。
    fallback_keyword: String,
    /// 失败前的剧集名；所有候选源都按它接同一集。
    fallback_episode: String,
    tick: f64,
    wake: Wake,
    media: Option<Player>,
    /// 当前点播的本地媒体中继会话（缓冲进度数据源）；直播或未起播时为 `None`。
    media_playback: Option<MediaPlayback>,
    /// 仅 `--scene media` 取证打开：在页面根部挂视频表面与媒体状态，平时不进入真实界面。
    media_probe: bool,
    /// 累计播放 15 秒后预取下一集。
    preloader: pholix_playback::preload::Preloader,
    preload_epoch: u64,
    preload_target: Option<PreloadedVod>,
    preload_job: Option<PreloadJob>,
    history_db: LocalDb,
    history_state: Option<HistoryState>,
    favorites_state: Option<FavoritesState>,
    search: Option<SearchState>,
    /// 流式搜索：关键词 + 事件通道；新查询覆盖旧通道。
    search_stream: Option<(String, Receiver<catalog::SearchEvent>)>,
    /// 搜索热词/联想词拉取线程（单通道，新查询覆盖旧结果）。
    search_words_rx: Option<Receiver<Result<Vec<String>, String>>>,
    /// 当前热词/联想词请求对应的关键词；`None` 表示尚未触发。
    search_word_query: Option<String>,
    settings: SettingsState,
    /// 设置页进入的插件管理覆盖页；有值时设置页渲染它。
    plugins: Option<PluginsState>,
    keys: Option<SubtitleKeysState>,
    subtitle_services: Option<SubtitleServicesState>,
    translation_services: Option<TranslationServicesState>,
    translation_edit: Option<TranslationServiceEditState>,
    /// ChatGPT 账号状态（原生落 `<data>/chatgpt-account.json`，Web 落 localStorage）。
    chatgpt_account: pholix_subtitle::translate::chatgpt::AccountState,
    chatgpt_page: Option<ChatGptAccountState>,
    chatgpt_rx: Option<Receiver<ChatGptEvent>>,
    #[cfg(not(target_arch = "wasm32"))]
    chatgpt_cancel: Option<Arc<AtomicBool>>,
    /// 需要交给 `Tx::open_url` 打开的外部地址（账号页「管理用量」）。
    pending_external_url: Option<String>,
    translation_models_rx: Option<Receiver<Result<Vec<String>, String>>>,
    /// 正在拉取的模型目录所属服务与缓存指纹。
    translation_models_source: Option<(pholix_subtitle::translate::Service, String)>,
    /// 模型目录内存缓存（指纹 → 快照，最近 16 条）。
    translation_models_cache: Vec<(String, ModelSnapshot)>,
    translation_probe_rx: Option<Receiver<Result<String, String>>>,
    translation_sort_rx: Option<Receiver<(pholix_subtitle::translate::Service, u64)>>,
    translation_sort_pending: usize,
    translation_sort_timings: Vec<(pholix_subtitle::translate::Service, u64)>,
    /// 设置页的单行文本编辑（配置地址 / 自定义 UA）。
    text_edit: Option<TextSettingState>,
    history_key: String,
    episode_url: String,
    history_at: f64,
    drag_axis: Option<DragAxis>,
    drag_start_time: f64,
    drag_start_volume: f32,
    drag_start_brightness: f32,
    /// 手势中的亮度相对档位（0..1，0.5 = 起手时的系统当前值），供 HUD 显示。
    drag_level_brightness: f32,
    /// 手势中的音量相对档位（0..1，0.5 = 起手时的系统当前值），供 HUD 显示。
    drag_level_volume: f32,
    /// 缓存的系统媒体音量（0..1）：Android 由系统媒体音量承载播放页调音。
    system_volume: f32,
    /// 已同步给 Android 后台播放通知的 `(标题, 副标题, 是否在播)`；`None` 表示无通知。
    playback_notice: Option<(String, String, bool)>,
    seek_preview: Option<f64>,
    scrub_preview: Option<f64>,
    cast: CastState,
    cast_rx: Option<Receiver<CastMsg>>,
    cast_poll: Option<Receiver<CastMsg>>,
    /// 投屏媒体代理；首次投屏时启动，注入 Referer/Cookie 等请求头。
    #[cfg(not(target_arch = "wasm32"))]
    cast_proxy: Option<pholix_dlna::media::MediaProxy>,
    /// 当前起播请求头，投屏代理需要原样带上。
    media_headers: std::collections::BTreeMap<String, String>,
    #[cfg(not(target_arch = "wasm32"))]
    dlna_receive: Option<DlnaReceive>,
    /// 局域网网页遥控；首次开启时启动，关闭后保留地址但拒绝命令。
    #[cfg(not(target_arch = "wasm32"))]
    remote: Option<pholix_remote::Remote>,
    #[cfg(not(target_arch = "wasm32"))]
    remote_rx: Option<Receiver<pholix_remote::Command>>,
    /// `/action?do=push|search`：带字符串载荷，走独立通道。
    #[cfg(not(target_arch = "wasm32"))]
    remote_actions: Option<Receiver<pholix_remote::Action>>,
    /// 同步发送任务结果（`/action?do=sync&mode=2`）。
    #[cfg(not(target_arch = "wasm32"))]
    sync_send: Option<Receiver<Result<(), String>>>,
    #[cfg(not(target_arch = "wasm32"))]
    remote_status: Arc<Mutex<pholix_remote::Status>>,
    web: Option<WebState>,
    web_rx: Receiver<String>,
    #[cfg(not(target_arch = "wasm32"))]
    web_tx: mpsc::Sender<String>,
    /// `/spider-api /play` 推给播放器的地址。
    spider_rx: Receiver<String>,
    #[cfg(not(target_arch = "wasm32"))]
    spider_tx: mpsc::Sender<String>,
    dialog: Option<DialogState>,
    dialog_queue: std::collections::VecDeque<DialogRequest>,
    dialog_rx: Receiver<DialogRequest>,
    #[cfg(not(target_arch = "wasm32"))]
    dialog_tx: mpsc::Sender<DialogRequest>,
    /// 应用内更新状态。
    update: UpdateState,
}

/// 插件线程发来的对话框请求；非回调对话框用 `reply` 回传结果，回调式对话框携带 `session`。
#[derive(Debug)]
pub(crate) struct DialogRequest {
    options: String,
    reply: Option<std::sync::mpsc::Sender<Option<String>>>,
    session: Option<DialogSession>,
}

/// 播放页轻提示：文案与过期时刻（秒）；时刻在下一帧 poll 时按「现在」起算。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlayerNotice {
    pub(crate) text: String,
    pub(crate) until: Option<f64>,
}

/// 播放页拖动方向：一次手势只认一个轴（水平快进/快退，左半屏亮度，右半屏音量）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragAxis {
    Seek,
    Brightness,
    Volume,
}

impl Default for AppState {
    /// 启动时同步读取配置；读不到就显示空态，不阻塞首帧。
    ///
    /// 没有任何用户配置时：先用上次缓存的内置推荐源，没有缓存就后台拉取内置源。
    fn default() -> Self {
        let (document, config_error) = load_config_with_error();
        let absent = config_source_absent();
        let mut default_source_base: Option<String> = None;
        let document = match document {
            ConfigDocument::Vod(config)
                if absent && config_error.is_none() && config.sites.is_empty() =>
            {
                match read_cached_default_config() {
                    Some(cached) => {
                        default_source_base = Some(cached.url);
                        ConfigDocument::Vod(Box::new(cached.config))
                    }
                    None => ConfigDocument::Vod(config),
                }
            }
            other => other,
        };
        match document {
            ConfigDocument::Vod(config) => {
                catalog::configure(&config);
                let prefs = load_settings();
                let base = config_base_url(&prefs.config_url)
                    .or_else(|| default_source_base.clone())
                    .or_else(|| {
                        std::env::var("PHOLIX_CONFIG")
                            .ok()
                            .and_then(|value| config_base_url(&value))
                    });
                let (sites, skipped) =
                    filter_supported_sites(config.sites.clone(), base.as_deref());
                let source_directory = sites.clone();
                let active: Vec<Site> = sites
                    .into_iter()
                    .filter(|site| !prefs.disabled_sites.contains(&site.key))
                    .collect();
                let mut home = HomeState::new(active);
                home.set_total_sites(source_directory.len());
                home.set_skipped_sites(skipped.total);
                home.set_skipped_breakdown(skipped.java, skipped.node);
                let unsupported = (home.sites().is_empty()
                    && source_directory.is_empty()
                    && skipped.total > 0)
                    .then(|| pholix_ui::tf!("home.unsupported_sites", ("count", &skipped.total)));
                home.set_config_error(config_error.or(unsupported));
                let mut state = Self {
                    parses: config.parses.clone(),
                    config_flags: config.flags.clone(),
                    config_danmaku: config.danmaku.clone(),
                    source_directory,
                    default_source_base,
                    ..Self::with_home(home)
                };
                state.remember_config(&config);
                state.refresh_home_history();
                state.queue_wall(&config.wallpaper);
                if state.home.sites().is_empty() && absent {
                    // 测试不发起真实网络请求；零配置路径由后台线程与单测覆盖。
                    if !cfg!(test) {
                        state.start_default_source();
                    }
                } else {
                    state.start_home_feed();
                }
                state
            }
            ConfigDocument::Depot(entries) => {
                let mut depot = DepotState::new(entries);
                depot.error = config_error;
                let mut state = Self {
                    depot: Some(depot),
                    ..Self::with_home(HomeState::new(Vec::new()))
                };
                if let Some(config) = state.cached_config() {
                    state.adopt_config(config);
                }
                state
            }
        }
    }
}

/// 播放地址预热：`thunder://` 解成直链；无法本地播放的 scheme 交给外部应用。
///
/// 返回 `None` 表示本次起播由外部应用接管（地址放进 `pending_external_play`）。
fn resolve_play_source(url: &str) -> (Option<String>, Option<String>) {
    let trimmed = url.trim();
    if let Some(inner) = pholix_core::thunder::decode(trimmed) {
        return (Some(inner), None);
    }
    let lower = trimmed.to_ascii_lowercase();
    let external = ["thunder://", "magnet:", "ed2k:", "tvbus://"]
        .iter()
        .any(|prefix| lower.starts_with(prefix));
    if external {
        (None, Some(trimmed.to_owned()))
    } else {
        (Some(trimmed.to_owned()), None)
    }
}

/// 按地址与请求头创建视频播放器；预取与正常起播共用。
fn new_clip(source: &str, header: &std::collections::BTreeMap<String, String>) -> Player {
    // 无 GPU 画面的宿主（macOS 13+ Intel 的自动 CPU 路径、强制 CPU 渲染）：只取音轨，
    // 声音与进度正常，播放页说明画面为何缺席。
    new_clip_with_picture(source, header, video_picture_available())
}

fn new_clip_with_picture(
    source: &str,
    header: &std::collections::BTreeMap<String, String>,
    picture_available: bool,
) -> Player {
    let mut request = Player::request(source);
    for (name, value) in header {
        request = request.header(name.clone(), value.clone());
    }
    if picture_available {
        request.video()
    } else {
        request.audio()
    }
}

impl AppState {
    #[cfg(target_arch = "wasm32")]
    fn sync_remote(&mut self) {}

    /// 把网页按键映射成宿主按键，并把播放状态写给轮询页。
    #[cfg(not(target_arch = "wasm32"))]
    fn poll_remote(&mut self, tx: &mut Tx) -> bool {
        for line in pholix_js::take_plugin_logs() {
            self.push_log(pholix_ui::tf!("log.plugin", ("line", &line)));
        }
        let mut dirty = self.poll_sync_send();
        if self.remote.is_none() {
            return dirty;
        }
        dirty |= self.poll_remote_actions(tx);
        while let Some(command) = self.remote_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.push_log(pholix_ui::tf!(
                "log.remote",
                ("command", &format!("{command:?}"))
            ));
            dirty |= self.apply_remote_command(&command, tx);
        }
        if let Ok(mut status) = self.remote_status.lock() {
            *status = self.remote_snapshot();
        }
        dirty
    }

    /// 收下插件线程的对话框请求；同一时间只显示一个，其余排队。
    fn poll_dialog(&mut self) -> bool {
        let mut dirty = false;
        let polled = self
            .dialog
            .as_mut()
            .map_or(DialogPoll::Idle, DialogState::poll_session);
        match polled {
            DialogPoll::Idle => {}
            DialogPoll::Updated => dirty = true,
            DialogPoll::Closed => dirty |= self.finish_dialog(),
        }
        if self.dialog.as_ref().is_some_and(DialogState::finished) {
            dirty |= self.finish_dialog();
        }
        while let Ok(request) = self.dialog_rx.try_recv() {
            self.dialog_queue.push_back(request);
        }
        dirty | self.open_next_dialog()
    }

    /// 重启时优先复用 `Config` 表里同一配置地址的 JSON，避免每次启动都选配置；
    /// 设置页「重新加载配置」仍会打开 Depot 重新下载。
    #[cfg(not(target_arch = "wasm32"))]
    fn cached_config(&self) -> Option<VodConfig> {
        let url = self.settings.settings().config_url;
        let records = self.history_db.0.as_ref()?.configs(0).ok()?;
        cached_config(&records, &url)
    }

    #[cfg(target_arch = "wasm32")]
    fn cached_config(&self) -> Option<VodConfig> {
        None
    }

    #[cfg(target_arch = "wasm32")]
    fn remember_config(&self, _config: &VodConfig) {}

    /// 下载并解析选中子配置；结果由 `poll` 收下。
    fn open_depot(&mut self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let wake = self.wake.0.clone();
            let Some(depot) = self.depot.as_mut() else {
                return false;
            };
            if depot.pending.is_some() {
                return false;
            }
            let Some(entry) = depot.selected() else {
                return false;
            };
            let url = entry.url.clone();
            let (tx, rx) = std::sync::mpsc::channel::<Result<ConfigDocument, String>>();
            std::thread::Builder::new()
                .name("pholix-config".to_owned())
                .spawn(move || {
                    let _ = tx.send(fetch_config(&url));
                    if let Some(wake) = wake {
                        wake();
                    }
                })
                .ok();
            depot.pending = Some(rx);
            depot.error = None;
            true
        }
    }
}
/// 播放载荷里的第一个可用地址；位置越界时退回第一条。
fn play_source(play: &VodResult) -> Option<String> {
    let url = play.url.as_ref()?;
    let index = usize::try_from(url.position).unwrap_or_default();
    let source = url
        .values
        .get(index)
        .or_else(|| url.values.first())
        .map(|value| value.v.clone())
        .unwrap_or_default();
    (!source.is_empty()).then_some(source)
}

#[cfg(target_arch = "wasm32")]
fn web_query_param(name: &str) -> Option<String> {
    let href = web_sys::window()?.location().href().ok()?;
    let url = web_sys::Url::new(&href).ok()?;
    url.search_params()
        .get(name)
        .filter(|value| !value.trim().is_empty())
}

/// Web 启动时从 `?config=<URL>` 读配置地址。
#[cfg(target_arch = "wasm32")]
fn web_config_url() -> Option<String> {
    web_query_param("config")
}

/// 浏览器 `localStorage` 键；Web 宿主没有文件系统。
#[cfg(target_arch = "wasm32")]
const WEB_SETTINGS_KEY: &str = "pholix.settings";

/// 浏览器高精度时钟（毫秒），用于 Web 端同步测速。
#[cfg(target_arch = "wasm32")]
fn wasm_now_ms() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |performance| performance.now())
}

#[cfg(target_arch = "wasm32")]
fn web_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

#[cfg(target_arch = "wasm32")]
fn save_settings(settings: Settings) {
    let Some(storage) = web_storage() else {
        return;
    };
    if let Ok(text) = serde_json::to_string(&settings) {
        let _ = storage.set_item(WEB_SETTINGS_KEY, &text);
    }
}

/// 遥控日志最多保留的条数。
const LOG_CAPACITY: usize = 200;

/// 优先第一条能识别的插件弹幕源；都不识别时用播放地址。
fn is_danmaku_source(url: &str) -> bool {
    url.starts_with("spider://") || pholix_danmaku::Source::for_url(url).is_some()
}

/// 弹幕库搜索关键词：先繁转简。
fn danmaku_search_terms(title: &str, episode: &str) -> (String, String) {
    (
        pholix_core::trans::t2s(title),
        pholix_core::trans::t2s(episode),
    )
}

/// 把即时弹幕按播放时间插入有序列表，裁掉 120 秒前与超出 2000 条的旧项。
#[cfg(not(target_arch = "wasm32"))]
fn insert_inline_danmaku(
    entries: &mut Vec<pholix_danmaku::Entry>,
    mut entry: pholix_danmaku::Entry,
    now: f64,
) {
    entry.time = now;
    let index = entries.partition_point(|existing| existing.time <= now);
    entries.insert(index, entry);
    entries.retain(|entry| entry.time >= now - 120.0);
    if entries.len() > 2000 {
        let drop = entries.len() - 2000;
        entries.drain(..drop);
    }
}

/// 播放页片头/片尾按钮文案：手写值显示时长，自动模式显示「自动」。
fn skip_label(label: &str, automatic: &str, off: &str, value_ms: i64) -> String {
    if value_ms > 0 {
        format!("{label} {}", clock(value_ms as f64 / 1000.0))
    } else if value_ms == 0 {
        format!("{label} {off}")
    } else {
        automatic.to_owned()
    }
}

/// 历史里的倍速：只有 0.25–4 才覆盖全局默认，其它值回退全局默认。
fn history_rate(speed: f32) -> Option<f32> {
    (speed.is_finite() && (0.25..=4.0).contains(&speed)).then_some(speed)
}

/// 历史里的画面比例：只有 0..=2 才算手写值，`-1`/越界回退全局默认。
fn history_scale(scale: i32) -> Option<u8> {
    (0..=2).contains(&scale).then_some(scale as u8)
}

/// 播放场景带上详情与两条线路，底栏才能展示选集/线路入口（真实从详情起播即如此）。
fn demo_player_detail(s: &mut AppState) {
    let mut detail = DetailState::new(pholix_core::model::Vod {
        vod_name: "示例影片".to_owned(),
        vod_play_from: "线路A$$$线路B".to_owned(),
        vod_play_url:
            "第1集$https://example.com/1.m3u8#第2集$https://example.com/2.m3u8$$$第1集$https://example.com/b1.m3u8"
                .to_owned(),
        ..pholix_core::model::Vod::default()
    });
    detail.set_primary_source("示例站点甲");
    s.detail = Some(detail);
    s.nav = vec![Screen::Detail];
}

/// 长剧集 + 多来源线路详情页：验证线路下拉（收起/展开）与剧集/范围表格。
fn demo_long_detail(s: &mut AppState, open_lines: bool) {
    let episodes: Vec<String> = (1..=670)
        .map(|index| format!("第{index}集$https://example.com/{index}.m3u8"))
        .collect();
    let mut detail = DetailState::new(pholix_core::model::Vod {
        vod_id: "long".to_owned(),
        vod_name: "无上神帝".to_owned(),
        vod_year: "2020".to_owned(),
        vod_area: "大陆".to_owned(),
        vod_remarks: "更新第670集".to_owned(),
        type_name: "国产动漫".to_owned(),
        vod_director: "示例导演".to_owned(),
        vod_actor: "示例主演".to_owned(),
        vod_content: "少年叶尘身怀神帝血脉，一路修行成长，最终登临神帝之位。".to_owned(),
        vod_play_from: "线路A$$$线路B".to_owned(),
        vod_play_url: format!(
            "{}$$$第1集$https://example.com/b1.m3u8#第2集$https://example.com/b2.m3u8",
            episodes.join("#")
        ),
        ..pholix_core::model::Vod::default()
    });
    detail.set_primary_source("示例站点甲");
    assert!(detail.add_source(
        &pholix_core::work::SourceRef {
            site: Site {
                key: "b".to_owned(),
                name: "示例站点乙".to_owned(),
                ..Site::default()
            },
            vod_id: "long-b".to_owned(),
        },
        &pholix_core::model::Vod {
            vod_id: "long-b".to_owned(),
            vod_name: "无上神帝".to_owned(),
            vod_play_from: "线路A$$$线路C".to_owned(),
            vod_play_url: "第1集$https://example.com/c1.m3u8#第2集$https://example.com/c2.m3u8$$$第1集$https://example.com/d1.m3u8"
                .to_owned(),
            ..pholix_core::model::Vod::default()
        },
    ));
    if open_lines {
        assert!(detail.toggle_line_menu());
    }
    let cache = rune::ImageCache::new(Arc::new(|| {}));
    detail.set_cover(cache.load(&include_bytes!("../assets/icon-256.png")[..]));
    s.detail = Some(detail);
    s.screen = Screen::Detail;
}

fn spec(init: fn() -> AppState) -> AppSpec<AppState> {
    AppSpec {
        scenes: &[
            ("home", |s: &mut AppState| {
                s.home = HomeState::new(vec![
                    Site {
                        key: "a".to_owned(),
                        name: "示例站点甲".to_owned(),
                        kind: Some(3),
                        ..Site::default()
                    },
                    Site {
                        key: "b".to_owned(),
                        name: "示例站点乙".to_owned(),
                        kind: Some(1),
                        ..Site::default()
                    },
                ]);
                s.home.freeze_clock();
                s.home.set_feed_loading(false);
                s.home.set_source_loading(false);
                s.home.set_history(vec![
                    HistoryPreview {
                        name: "示例影片一".to_owned(),
                        remark: "第2集 · 剩余 12 分钟".to_owned(),
                        progress: 0.35,
                    },
                    HistoryPreview {
                        name: "示例影片二".to_owned(),
                        remark: "第1集 · 剩余 23 分钟".to_owned(),
                        progress: 0.18,
                    },
                ]);
                s.home.set_shelves(vec![
                    ShelfPreview {
                        title: "推荐".to_owned(),
                        items: vec![
                            PosterPreview {
                                name: "示例影片一".to_owned(),
                                remark: "已完结".to_owned(),
                                year: String::new(),
                            },
                            PosterPreview {
                                name: "示例影片二".to_owned(),
                                remark: "更新至 12 集".to_owned(),
                                year: String::new(),
                            },
                            PosterPreview {
                                name: "示例影片三".to_owned(),
                                remark: String::new(),
                                year: String::new(),
                            },
                            PosterPreview {
                                name: "示例影片四".to_owned(),
                                remark: "2026".to_owned(),
                                year: String::new(),
                            },
                            PosterPreview {
                                name: "示例影片五".to_owned(),
                                remark: String::new(),
                                year: String::new(),
                            },
                        ],
                    },
                    ShelfPreview {
                        title: "电影".to_owned(),
                        items: vec![
                            PosterPreview {
                                name: "示例电影一".to_owned(),
                                remark: "HD".to_owned(),
                                year: String::new(),
                            },
                            PosterPreview {
                                name: "示例电影二".to_owned(),
                                remark: String::new(),
                                year: String::new(),
                            },
                            PosterPreview {
                                name: "示例电影三".to_owned(),
                                remark: "2025".to_owned(),
                                year: String::new(),
                            },
                        ],
                    },
                    ShelfPreview {
                        title: "剧集".to_owned(),
                        items: vec![
                            PosterPreview {
                                name: "示例剧集一".to_owned(),
                                remark: "全 24 集".to_owned(),
                                year: String::new(),
                            },
                            PosterPreview {
                                name: "示例剧集二".to_owned(),
                                remark: String::new(),
                                year: String::new(),
                            },
                        ],
                    },
                ]);
                s.home.set_categories(vec![
                    "电影".to_owned(),
                    "剧集".to_owned(),
                    "综艺".to_owned(),
                    "动漫".to_owned(),
                    "纪录片".to_owned(),
                ]);
                let cache = rune::ImageCache::new(Arc::new(|| {}));
                let bytes: &[u8] = include_bytes!("../assets/icon-256.png");
                assert!(s.home.set_shelf_cover(0, 0, cache.load(bytes)));
                assert!(s.home.set_shelf_cover(0, 1, cache.load(bytes)));
                assert!(s.home.set_history_cover(0, cache.load(bytes)));
                s.reset_covers();
                s.depot = None;
                // 电视首屏焦点在顶部入口条；桌面/手机在货架。
                s.home_menu = pholix_ui::responsive::uses_leanback_nav().then_some(0);
                s.screen = Screen::Home;
            }),
            // 首页分类标签选中态：推荐货架让位给分类海报网格。
            ("home-category", |s: &mut AppState| {
                use pholix_core::model::Vod;
                let site = Site {
                    key: "a".to_owned(),
                    name: "示例站点甲".to_owned(),
                    kind: Some(3),
                    ..Site::default()
                };
                s.home = HomeState::new(vec![site.clone()]);
                s.home.freeze_clock();
                s.home.set_categories(vec![
                    "电影".to_owned(),
                    "剧集".to_owned(),
                    "综艺".to_owned(),
                    "动漫".to_owned(),
                    "纪录片".to_owned(),
                ]);
                assert!(s.home.set_active_tab(1));
                // 同名影片跨站合并后的列表：多片源条目带「N 个来源」角标。
                let sourced =
                    |index: usize, name: &str, remark: &str, year: &str, sources: usize| {
                        (
                            Vod {
                                vod_id: index.to_string(),
                                vod_name: name.to_owned(),
                                vod_remarks: remark.to_owned(),
                                vod_year: year.to_owned(),
                                ..Vod::default()
                            },
                            {
                                let mut origin = ListOrigin::new(site.clone(), index.to_string());
                                for extra in 1..sources {
                                    origin.refs.push(pholix_core::work::SourceRef {
                                        site: Site {
                                            key: format!("{}-{extra}", site.key),
                                            name: format!("示例站点{extra}"),
                                            ..site.clone()
                                        },
                                        vod_id: index.to_string(),
                                    });
                                }
                                origin
                            },
                        )
                    };
                let mut list = ListState::new_sourced(
                    "电影",
                    vec![
                        sourced(1, "示例电影一", "HD", "2026", 2),
                        sourced(2, "示例电影二", "HD", "2025", 3),
                        sourced(3, "示例电影三", "蓝光", "2025", 1),
                        sourced(4, "示例电影四", "HD", "2024", 1),
                        sourced(5, "示例电影五", "HD", "2024", 2),
                        sourced(6, "示例电影六", "HD", "2024", 1),
                    ],
                );
                list.set_pages(1, 3);
                let cache = rune::ImageCache::new(Arc::new(|| {}));
                let bytes: &[u8] = include_bytes!("../assets/icon-256.png");
                for index in 0..6 {
                    assert!(list.set_cover(index, cache.load(bytes)));
                }
                s.list = Some(list);
                s.depot = None;
                s.screen = Screen::Home;
            }),
            // 零配置空态与内置源加载态：取证/回归用。
            ("home-empty", |s: &mut AppState| {
                s.home = HomeState::new(Vec::new());
                s.home.freeze_clock();
                s.depot = None;
                s.screen = Screen::Home;
            }),
            ("home-loading", |s: &mut AppState| {
                s.home = HomeState::new(Vec::new());
                s.home.freeze_clock();
                s.home.set_source_loading(true);
                s.depot = None;
                s.screen = Screen::Home;
            }),
            // 远端配置先进入「选择点播配置」页（e2e.sh 用）。
            ("home-depot", |_s: &mut AppState| {}),
            // 「我的」顶层页。
            // 剧集名是日期+期数（综艺常见），格子窄时必须省略在格内，不能横向压到相邻格。
            ("detail-episodes", |s: &mut AppState| {
                let names = [
                    "20170708第1期",
                    "20170715第2期",
                    "20170722第3期",
                    "20170729第4期",
                    "20170805第5期",
                    "20170812第6期",
                    "20170819第7期",
                    "20170826第8期",
                    "20170902第9期",
                    "20170909第10期",
                    "20170916第11期",
                    "20170923第12期",
                ];
                let url = names
                    .iter()
                    .map(|name| format!("{name}$https://example.com/{name}"))
                    .collect::<Vec<_>>()
                    .join("#");
                let vod = pholix_core::model::Vod {
                    vod_name: "综合综艺：超长片名的节目".to_owned(),
                    vod_play_from: "线路".to_owned(),
                    vod_play_url: url,
                    vod_remarks: "更新至第12期".to_owned(),
                    ..pholix_core::model::Vod::default()
                };
                s.current_site = Some(Site {
                    key: "a".to_owned(),
                    name: "示例站点甲".to_owned(),
                    kind: Some(3),
                    ..Site::default()
                });
                s.detail = Some(DetailState::new(vod));
                s.nav = vec![Screen::Home];
                s.screen = Screen::Detail;
            }),
            ("me", |s: &mut AppState| {
                s.open_me();
                s.me.set_summary(pholix_feature_me::MeSummary {
                    history: 3,
                    favorites: 2,
                    sources: 2,
                });
            }),
            ("error", |s: &mut AppState| {
                s.set_error("网络连接失败，无法加载内容".to_owned());
            }),
            // 取证：真机/模拟器上验证系统 WebView 能挂进 `NativeView` 并拦到播放地址。
            // `PHOLIX_JXS` 指向解析站（拼在 `url` 前的绝对地址），首帧再启动（本地服务已起）。
            #[cfg(any(
                target_os = "macos",
                target_os = "windows",
                target_os = "linux",
                target_os = "ios",
                target_os = "android"
            ))]
            ("webparse", |s: &mut AppState| {
                s.screen = Screen::Player;
                s.web_parse_probe = Some((
                    std::env::var("PHOLIX_JXS").unwrap_or_default(),
                    std::env::var("PHOLIX_PARSE_URL").unwrap_or_default(),
                ));
            }),
            ("detail", |s: &mut AppState| {
                let mut detail = DetailState::new(pholix_core::model::Vod {
                    vod_name: "示例影片".to_owned(),
                    vod_year: "2026".to_owned(),
                    vod_area: "中国".to_owned(),
                    vod_director: "林川".to_owned(),
                    vod_actor: "周野 / 苏晚".to_owned(),
                    vod_content: "详情页示例简介，用于检查封面、线路与剧集的布局。".to_owned(),
                    vod_play_from: "线路A$$$线路B".to_owned(),
                    vod_play_url:
                        "第1集$https://example.com/1.m3u8#第2集$https://example.com/2.m3u8$$$第1集$https://example.com/b1.m3u8"
                            .to_owned(),
                    ..pholix_core::model::Vod::default()
                });
                let cache = rune::ImageCache::new(Arc::new(|| {}));
                detail.set_cover(cache.load(&include_bytes!("../assets/icon-256.png")[..]));
                detail.set_primary_source("示例站点甲");
                assert!(detail.restore_resume(
                    Some("线路A"),
                    "https://example.com/2.m3u8",
                    5_025_000
                ));
                s.detail = Some(detail);
                s.screen = Screen::Detail;
            }),
            // 长剧集 + 多来源线路：详情页线路下拉收起态（默认）。
            ("detail-long", |s: &mut AppState| demo_long_detail(s, false)),
            // 同上，但线路下拉展开：预览并切换全部线路与来源标签。
            ("detail-long-lines", |s: &mut AppState| {
                demo_long_detail(s, true);
            }),
            ("list", |s: &mut AppState| {
                let mut list = ListState::new(
                    "示例分类",
                    vec![
                        pholix_core::model::Vod {
                            vod_name: "示例影片一".to_owned(),
                            vod_remarks: "已完结".to_owned(),
                            ..pholix_core::model::Vod::default()
                        },
                        pholix_core::model::Vod {
                            vod_name: "示例影片二".to_owned(),
                            vod_remarks: "更新至 12 集".to_owned(),
                            ..pholix_core::model::Vod::default()
                        },
                        pholix_core::model::Vod {
                            vod_name: "示例影片三".to_owned(),
                            ..pholix_core::model::Vod::default()
                        },
                    ],
                );
                let cache = rune::ImageCache::new(Arc::new(|| {}));
                let bytes: &[u8] = include_bytes!("../assets/icon-256.png");
                assert!(list.set_cover(0, cache.load(bytes)));
                assert!(list.set_cover(1, cache.load(bytes)));
                s.list = Some(list);
                s.screen = Screen::List;
            }),
            // 分类页：多片源切换条 + 当前片源的分类网格与筛选行。
            ("browse", |s: &mut AppState| {
                use pholix_core::model::{Category, Filter, FilterValue};
                let sites = vec![
                    Site {
                        key: "a".to_owned(),
                        name: "示例站点甲".to_owned(),
                        kind: Some(3),
                        ..Site::default()
                    },
                    Site {
                        key: "b".to_owned(),
                        name: "示例站点乙".to_owned(),
                        kind: Some(1),
                        ..Site::default()
                    },
                ];
                s.home.set_sites(sites.clone());
                s.current_site = Some(sites[0].clone());
                let filter = |name: &str, values: &[&str]| Filter {
                    key: name.to_owned(),
                    name: name.to_owned(),
                    init: String::new(),
                    value: std::iter::once(FilterValue {
                        n: "全部".to_owned(),
                        v: String::new(),
                    })
                    .chain(values.iter().map(|value| FilterValue {
                        n: (*value).to_owned(),
                        v: (*value).to_owned(),
                    }))
                    .collect(),
                };
                s.browse = BrowseState::with_categories(
                    "示例站点甲".to_owned(),
                    vec![
                        Category {
                            type_id: "1".to_owned(),
                            type_name: "电影".to_owned(),
                            filters: vec![
                                filter("地区", &["大陆", "香港", "美国"]),
                                filter("类型", &["动作", "喜剧", "科幻"]),
                            ],
                            ..Category::default()
                        },
                        Category {
                            type_id: "2".to_owned(),
                            type_name: "剧集".to_owned(),
                            ..Category::default()
                        },
                        Category {
                            type_id: "3".to_owned(),
                            type_name: "综艺".to_owned(),
                            ..Category::default()
                        },
                        Category {
                            type_id: "4".to_owned(),
                            type_name: "动漫".to_owned(),
                            ..Category::default()
                        },
                        Category {
                            type_id: "5".to_owned(),
                            type_name: "纪录片".to_owned(),
                            ..Category::default()
                        },
                        Category {
                            type_id: "6".to_owned(),
                            type_name: "短剧".to_owned(),
                            ..Category::default()
                        },
                    ],
                );
                s.screen = Screen::Browse;
            }),
            ("home-empty-state", |s: &mut AppState| {
                s.home = HomeState::new(Vec::new());
                s.home
                    .set_config_error(Some(pholix_ui::t!("home.default_source_empty").to_owned()));
                s.home.freeze_clock();
                s.depot = None;
                s.screen = Screen::Home;
            }),
            ("search", |s: &mut AppState| {
                let mut search = SearchState::with_keyword("示例");
                search.set_hits(vec![
                    demo_search_hit("站点甲", "示例影片一", "已完结", "2026"),
                    demo_search_hit("站点乙", "示例影片一", "", ""),
                    demo_search_hit("站点乙", "示例影片二", "更新至 12 集", "2025"),
                ]);
                let cache = rune::ImageCache::new(Arc::new(|| {}));
                let bytes: &[u8] = include_bytes!("../assets/icon-256.png");
                search.set_cover(
                    &pholix_feature_search::title_key("示例影片一"),
                    cache.load(bytes),
                );
                search.set_cover(
                    &pholix_feature_search::title_key("示例影片二"),
                    cache.load(bytes),
                );
                s.search = Some(search);
                s.screen = Screen::Search;
            }),
            ("search-empty", |s: &mut AppState| {
                s.search = Some(SearchState::with_keyword(""));
                s.screen = Screen::Search;
            }),
            ("search-live", |s: &mut AppState| {
                let mut search = SearchState::with_keyword("示例");
                search.begin_search("示例");
                search.append_hits(vec![demo_search_hit(
                    "站点甲",
                    "示例影片一",
                    "已完结",
                    "2026",
                )]);
                s.search = Some(search);
                s.screen = Screen::Search;
            }),
            ("live-list", |s: &mut AppState| {
                use pholix_live::model::{Channel, Group, Live};
                s.live = Some(LiveState::new(Live {
                    groups: vec![
                        Group {
                            name: "央视".to_owned(),
                            channel: vec![
                                Channel {
                                    name: "CCTV1".to_owned(),
                                    number: "1".to_owned(),
                                    ..Channel::default()
                                },
                                Channel {
                                    name: "CCTV2".to_owned(),
                                    number: "2".to_owned(),
                                    ..Channel::default()
                                },
                            ],
                            ..Group::default()
                        },
                        Group {
                            name: "卫视".to_owned(),
                            channel: vec![Channel {
                                name: "湖南卫视".to_owned(),
                                number: "3".to_owned(),
                                ..Channel::default()
                            }],
                            ..Group::default()
                        },
                    ],
                    ..Live::default()
                }));
                let now = now_millis();
                s.epg = vec![pholix_live::epg::EpgChannel {
                    display_names: vec!["CCTV1".to_owned()],
                    programs: vec![
                        pholix_live::epg::Program {
                            title: "早间新闻".to_owned(),
                            start_ms: now - 3_600_000,
                            end_ms: now - 1_800_000,
                        },
                        pholix_live::epg::Program {
                            title: "电视剧".to_owned(),
                            start_ms: now - 60_000,
                            end_ms: now + 60_000,
                        },
                    ],
                    ..pholix_live::epg::EpgChannel::default()
                }];
                s.refresh_epg_labels();
                s.screen = Screen::Live;
            }),
            ("live", |s: &mut AppState| {
                s.open_live();
            }),
            ("media", |s: &mut AppState| {
                s.ensure_media();
                s.media_probe = true;
            }),
            ("player", |s: &mut AppState| {
                demo_player_detail(s);
                s.ensure_media();
                s.player_title = "示例影片".to_owned();
                s.player_artist = "第1集".to_owned();
                s.screen = Screen::Player;
            }),
            // 全屏态：控制栏以半透明渐变层浮在舞台底部。
            ("player-fullscreen", |s: &mut AppState| {
                demo_player_detail(s);
                s.ensure_media();
                s.player_title = "示例影片".to_owned();
                s.player_artist = "第1集".to_owned();
                s.screen = Screen::Player;
                s.player_fullscreen = true;
            }),
            // 暂停态：中央大播放键与底部控制坞同时可见。
            ("player-paused", |s: &mut AppState| {
                demo_player_detail(s);
                s.ensure_media();
                if let Some(clip) = s.media.as_ref() {
                    clip.pause();
                }
                s.player_title = "示例影片".to_owned();
                s.player_artist = "第1集".to_owned();
                s.screen = Screen::Player;
            }),
            // 播放页「更多设置」展开态：验收高级控制按钮的换行与高度。
            ("player-more", |s: &mut AppState| {
                demo_player_detail(s);
                s.ensure_media();
                s.player_title = "示例影片".to_owned();
                s.player_artist = "第1集".to_owned();
                s.screen = Screen::Player;
                s.player_more = true;
            }),
            // 字幕样式浮层：字号/位置/颜色/背景/边线/字体一次看全。
            ("player-subtitle-style", |s: &mut AppState| {
                demo_player_detail(s);
                s.ensure_media();
                s.player_title = "示例影片".to_owned();
                s.player_artist = "第1集".to_owned();
                s.screen = Screen::Player;
                s.player_more = true;
                s.player_subtitle_style = true;
            }),
            // 弹幕样式浮层：字号/不透明度/屏显时长/显示范围。
            ("player-danmaku-style", |s: &mut AppState| {
                demo_player_detail(s);
                s.ensure_media();
                s.player_title = "示例影片".to_owned();
                s.player_artist = "第1集".to_owned();
                s.screen = Screen::Player;
                s.player_more = true;
                s.player_danmaku_style = true;
            }),
            // 片头片尾时长浮层：自动/关闭、常用时长与 5 秒步进。
            ("player-skip-sheet", |s: &mut AppState| {
                demo_player_detail(s);
                s.ensure_media();
                s.player_title = "示例影片".to_owned();
                s.player_artist = "第1集".to_owned();
                s.screen = Screen::Player;
                s.player_skip_sheet = true;
            }),
            // 选集浮层：底部抽屉 + 线路标签 + 剧集网格 + 范围分页（36 集两页）。
            ("picker", |s: &mut AppState| {
                let episodes: Vec<String> = (1..=36)
                    .map(|index| format!("第{index}集$https://example.com/{index}.m3u8"))
                    .collect();
                let mut detail = DetailState::new(pholix_core::model::Vod {
                    vod_name: "示例影片".to_owned(),
                    vod_play_from: "线路A$$$线路B".to_owned(),
                    vod_play_url: format!(
                        "{}$$$第1集$https://example.com/b1.m3u8#第2集$https://example.com/b2.m3u8",
                        episodes.join("#")
                    ),
                    ..pholix_core::model::Vod::default()
                });
                detail.set_primary_source("示例站点甲");
                assert!(detail.restore_resume(
                    Some("线路A"),
                    "https://example.com/3.m3u8",
                    5_025_000
                ));
                s.detail = Some(detail);
                s.nav = vec![Screen::Detail];
                assert!(s.open_picker(PickerKind::Episode));
            }),
            // 线路浮层：多来源同名簇 + 各自来源标签，以线路表格展示。
            ("picker-lines", |s: &mut AppState| {
                let mut detail = DetailState::new(pholix_core::model::Vod {
                    vod_name: "示例影片".to_owned(),
                    vod_play_from: "线路A$$$线路B$$$线路C".to_owned(),
                    vod_play_url:
                        "第1集$https://example.com/1.m3u8#第2集$https://example.com/2.m3u8$$$第1集$https://example.com/b1.m3u8$$$第1集$https://example.com/c1.m3u8"
                            .to_owned(),
                    ..pholix_core::model::Vod::default()
                });
                detail.set_primary_source("示例站点甲");
                assert!(detail.add_source(
                    &pholix_core::work::SourceRef {
                        site: Site {
                            key: "b".to_owned(),
                            name: "示例站点乙".to_owned(),
                            ..Site::default()
                        },
                        vod_id: "picker-b".to_owned(),
                    },
                    &pholix_core::model::Vod {
                        vod_id: "picker-b".to_owned(),
                        vod_name: "示例影片".to_owned(),
                        vod_play_from: "线路A$$$线路D".to_owned(),
                        vod_play_url:
                            "第1集$https://example.com/a2.m3u8$$$第1集$https://example.com/d1.m3u8"
                                .to_owned(),
                        ..pholix_core::model::Vod::default()
                    },
                ));
                assert!(detail.select_flag(1));
                s.detail = Some(detail);
                s.nav = vec![Screen::Detail];
                assert!(s.open_picker(PickerKind::Flag));
            }),
            // 播放页内错误层：全部线路与换源都失败时的重试/换源/返回。
            ("player-error", |s: &mut AppState| {
                s.detail = Some(DetailState::new(pholix_core::model::Vod {
                    vod_name: "示例影片".to_owned(),
                    vod_play_from: "线路A$$$线路B".to_owned(),
                    vod_play_url:
                        "第1集$https://example.com/1.m3u8$$$第1集$https://example.com/b1.m3u8"
                            .to_owned(),
                    ..pholix_core::model::Vod::default()
                }));
                s.ensure_media();
                s.player_title = "示例影片".to_owned();
                s.screen = Screen::Player;
                s.fallback_exhausted = true;
                s.error = Some(pholix_ui::t!("player.no_fallback_source").to_owned());
            }),
            // 电视遥控播放页菜单：方向键上下选择、Enter 执行、Esc 收起。
            ("player-remote", |s: &mut AppState| {
                s.detail = Some(DetailState::new(pholix_core::model::Vod {
                    vod_name: "示例影片".to_owned(),
                    vod_play_from: "线路A$$$线路B".to_owned(),
                    vod_play_url:
                        "第1集$https://example.com/1.m3u8$$$第1集$https://example.com/b1.m3u8"
                            .to_owned(),
                    ..pholix_core::model::Vod::default()
                }));
                s.nav = vec![Screen::Detail];
                s.ensure_media();
                s.player_title = "示例影片".to_owned();
                s.player_artist = "第1集".to_owned();
                s.screen = Screen::Player;
                s.subtitle_on = true;
                s.danmaku_on = true;
                s.player_remote_menu = Some(2);
            }),
            // 取证：播放页「音轨翻译」面板（状态、目标语言、接线后的字幕层）。
            ("voice-subtitle", |s: &mut AppState| {
                s.episode_url = "https://example.com/clip.m4a".to_owned();
                s.ensure_media();
                s.open_voice_subtitle();
            }),
            ("danmaku-search", |s: &mut AppState| {
                s.player_title = "示例影片".to_owned();
                s.player_artist = "第1集".to_owned();
                s.ensure_media();
                s.screen = Screen::Player;
                s.open_danmaku_search();
                if let Some(page) = s.danmaku_search_page.as_mut() {
                    page.set_results(vec![
                        pholix_danmaku::search::ApiItem {
                            name: "示例弹幕源一".to_owned(),
                            url: "https://www.bilibili.com/video/BV1".to_owned(),
                        },
                        pholix_danmaku::search::ApiItem {
                            name: "示例弹幕源二".to_owned(),
                            url: "https://www.bilibili.com/video/BV2".to_owned(),
                        },
                    ]);
                }
            }),
            ("settings", |s: &mut AppState| {
                s.open_settings();
            }),
            ("settings-group", |s: &mut AppState| {
                s.open_settings();
                s.settings.open_group(0);
            }),
            // 数据与备份组：分范围导入导出、备份、清空与无痕。
            ("settings-data", |s: &mut AppState| {
                s.open_settings();
                s.settings.open_group(4);
            }),
            // 字幕与弹幕子页：字体、翻译、弹幕匹配与字幕/弹幕源。
            ("settings-subtitles", |s: &mut AppState| {
                s.open_settings();
                s.settings.open_group(1);
            }),
            ("config", |s: &mut AppState| {
                s.open_settings();
                s.settings.select(37);
                s.settings.activate();
                s.handle_settings_action();
            }),
            ("keys", |s: &mut AppState| {
                s.keys = Some(SubtitleKeysState::new(&s.settings.settings()));
                s.screen = Screen::Keys;
            }),
            ("license", |s: &mut AppState| {
                s.screen = Screen::License;
            }),
            ("ua", |s: &mut AppState| {
                s.open_settings();
                s.settings.select(40);
                s.settings.activate();
                s.handle_settings_action();
            }),
            ("history", |s: &mut AppState| {
                s.home = HomeState::new(vec![
                    Site {
                        key: "a".to_owned(),
                        name: "示例站点甲".to_owned(),
                        kind: Some(3),
                        ..Site::default()
                    },
                    Site {
                        key: "b".to_owned(),
                        name: "示例站点乙".to_owned(),
                        kind: Some(1),
                        ..Site::default()
                    },
                ]);
                let now = now_millis();
                let day = 86_400_000_i64;
                let record = |name: &str,
                              site: Option<&str>,
                              position: i64,
                              episode: &str,
                              at: i64,
                              year: &str,
                              type_name: &str| {
                    pholix_store::model::HistoryRecord {
                        key: format!("https://example.com/{name}"),
                        vod_name: Some(name.to_owned()),
                        site_key: site.map(str::to_owned),
                        episode_name: Some(episode.to_owned()),
                        position,
                        duration: 3_600_000,
                        create_time: at,
                        vod_year: Some(year.to_owned()),
                        type_name: Some(type_name.to_owned()),
                        ..pholix_store::model::HistoryRecord::default()
                    }
                };
                s.history_state = Some(HistoryState::new(
                    vec![
                        record(
                            "示例影片一",
                            Some("a"),
                            1_840_000,
                            "第3集",
                            now,
                            "2026",
                            "剧情",
                        ),
                        record(
                            "示例影片二",
                            Some("b"),
                            30_000,
                            "第1集",
                            now - day,
                            "2025",
                            "喜剧",
                        ),
                        record(
                            "示例影片三",
                            None,
                            0,
                            "第1集",
                            now - 40 * day,
                            "2024",
                            "纪录片",
                        ),
                    ],
                    s.home.sites().to_vec(),
                ));
                s.screen = Screen::History;
            }),
            // 删除一条历史后的撤销条：删除立即生效，6 秒内可撤销。
            ("history-undo", |s: &mut AppState| {
                let now = now_millis();
                let day = 86_400_000_i64;
                let record = |name: &str, position: i64, episode: &str, at: i64| {
                    pholix_store::model::HistoryRecord {
                        key: format!("https://example.com/{name}"),
                        vod_name: Some(name.to_owned()),
                        episode_name: Some(episode.to_owned()),
                        position,
                        duration: 3_600_000,
                        create_time: at,
                        ..pholix_store::model::HistoryRecord::default()
                    }
                };
                s.history_state = Some(HistoryState::new(
                    vec![
                        record("示例影片一", 1_840_000, "第3集", now),
                        record("示例影片二", 30_000, "第1集", now - day),
                        record("示例影片三", 0, "第1集", now - 40 * day),
                    ],
                    Vec::new(),
                ));
                s.screen = Screen::History;
                s.delete_history_at(0);
            }),
            ("favorites", |s: &mut AppState| {
                let now = now_millis();
                let day = 86_400_000_i64;
                let keep =
                    |kind: i32, site: &str, name: &str, at: i64, year: &str, type_name: &str| {
                        pholix_store::model::KeepRecord {
                            key: format!("{site}/{name}"),
                            site_name: Some(site.to_owned()),
                            vod_name: Some(name.to_owned()),
                            kind,
                            create_time: at,
                            vod_year: Some(year.to_owned()),
                            type_name: Some(type_name.to_owned()),
                            ..pholix_store::model::KeepRecord::default()
                        }
                    };
                s.favorites_state = Some(FavoritesState::new(vec![
                    keep(0, "站点甲", "示例影片一", now, "2026", "剧情"),
                    keep(0, "站点乙", "示例影片二", now - day, "2025", "喜剧"),
                    keep(1, "", "CCTV1", now - 40 * day, "2024", "纪录片"),
                    keep(1, "", "CCTV2", now - 400 * day, "2023", "新闻"),
                ]));
                s.screen = Screen::Favorites;
            }),
            ("plugins", |s: &mut AppState| {
                s.home = HomeState::new(vec![Site {
                    key: "js".to_owned(),
                    name: "示例 JS 站".to_owned(),
                    api: "https://example.com/spider.js".to_owned(),
                    kind: Some(3),
                    ..Site::default()
                }]);
                s.open_settings();
                s.settings.select(39);
                s.settings.activate();
                s.handle_settings_action();
            }),
            ("epg", |s: &mut AppState| {
                use pholix_live::model::{Channel, Group, Live};
                let now = now_millis();
                s.live = Some(LiveState::new(Live {
                    groups: vec![Group {
                        name: "央视".to_owned(),
                        channel: vec![Channel {
                            name: "CCTV1".to_owned(),
                            urls: vec!["https://example.com/live.m3u8".to_owned()],
                            ..Channel::default()
                        }],
                        ..Group::default()
                    }],
                    ..Live::default()
                }));
                s.epg = vec![pholix_live::epg::EpgChannel {
                    display_names: vec!["CCTV1".to_owned()],
                    programs: vec![
                        pholix_live::epg::Program {
                            title: "早间新闻".to_owned(),
                            start_ms: now - 3_600_000,
                            end_ms: now - 1_800_000,
                        },
                        pholix_live::epg::Program {
                            title: "电视剧".to_owned(),
                            start_ms: now - 60_000,
                            end_ms: now + 60_000,
                        },
                    ],
                    ..pholix_live::epg::EpgChannel::default()
                }];
                s.open_epg();
            }),
            ("cast", |s: &mut AppState| {
                let device = CastDevice {
                    name: "客厅电视".to_owned(),
                    av_control: "http://10.0.0.8/avt".to_owned(),
                    rendering_control: Some("http://10.0.0.8/rc".to_owned()),
                };
                s.cast.devices = vec![device.clone()];
                s.cast.active = Some(device);
                s.cast.volume = 35;
                s.screen = Screen::Cast;
            }),
            ("web", |s: &mut AppState| {
                s.web = Some(WebState {
                    url: "https://example.com/login".to_owned(),
                    session: None,
                    note: String::new(),
                });
                s.nav = vec![Screen::Home];
                s.screen = Screen::Web;
            }),
        ],
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("Pholix", (960.0, 600.0), init, view)
    }
}

/// 初始状态：`PHOLIX_SCENE` 选中 `AppSpec::scenes` 里的场景（真机/模拟器上做布局取证用）。
fn initial_state() -> AppState {
    let mut state = AppState::default();
    let Ok(name) = std::env::var("PHOLIX_SCENE") else {
        return state;
    };
    if !crate::DEV_TOOLS {
        eprintln!("pholix: PHOLIX_SCENE={name} ignored: dev tools are not built in");
        return state;
    }
    if let Some((_, setup)) = spec(AppState::default)
        .scenes
        .iter()
        .find(|(scene, _)| *scene == name.trim())
    {
        setup(&mut state);
    }
    state
}

/// 构造应用；桌面 `run`、wasm `try_run` 与 iOS `view_app` 共用。
pub fn app() -> App<AppState> {
    let app = App::new(spec(initial_state))
        .on_open_url(on_open_url)
        .on_share(on_share);
    // 桌面窗口：启动时带上保存的置顶偏好，并在原生窗口创建/重建时记下句柄供设置页切换。
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    let app = app
        .window_options(window_options())
        .on_window(remember_window);
    // macOS 13+ 的 Intel 核显在 Rune 默认 CpuFirst::Auto 下留在 CpuPainter，画不出视频表面
    // （`cargo run` 默认带 cpu-boot，正好走这条路径）。这是播放器，画面优先：显式请求 GPU，
    // 窗口仍先以 CpuPainter 秒开，再在后台交接给 Metal；`RUNE_CPU_FIRST=only` 仍可强制纯 CPU。
    #[cfg(target_os = "macos")]
    let app = app.cpu_first(rune::CpuFirst::Gpu);
    app
}

/// 桌面应用的显示名：与 `rune.toml [bundle] name` 一致，Windows 安装器据此命名快捷方式。
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
#[cfg_attr(
    not(target_os = "windows"),
    allow(
        dead_code,
        reason = "只有 Windows 安装器命名快捷方式读它；测试在任意桌面平台校验与 rune.toml 一致"
    )
)]
const APP_NAME: &str = "Pholix";

/// 桌面应用的包标识：单实例守卫的名字，也是打包配置里的反向域名 ID。
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
const APP_ID: &str = "dev.pholix.app";

/// 启动桌面/移动端事件循环。
pub fn run() {
    #[cfg(not(target_arch = "wasm32"))]
    rune::url_schemes(["pholix"]);
    // 桌面单实例：重复启动时，链接交给已运行实例的 `on_open_url`，无链接的启动触发 Rune
    // 默认的重新打开（把最小化/隐藏的窗口恢复并把窗口带回前台）。已有进程保留全部页面
    // 状态，所以回到前台时仍停在原来的页面；次进程在此直接返回。macOS 打包应用也接上
    // socket，这样从命令行直接启动可执行文件时同样转发给已运行实例。
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    if !rune::single_instance_with(
        APP_ID,
        rune::SingleInstanceOptions::new().macos_bundled(true),
    ) {
        return;
    }
    app().run();
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    rune::release_instance();
}

#[cfg(test)]
mod tests;
