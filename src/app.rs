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
mod covers;
mod danmaku;
mod dialog;
mod dialog_session;
mod keys;
mod library;
mod live;
mod player;
mod poll;
mod services;
mod store;
mod subtitle;
mod subtitle_services;
// 字幕/翻译的网络层对 app 的其他子模块同样可见：这里做一次模块内再导出。
pub(crate) use subtitle_services::*;
// 本地落盘同样对子模块可见。
pub(crate) use store::*;

mod tap;
mod view;
mod web;

use keys::on_key;
#[cfg(not(target_arch = "wasm32"))]
use keys::{remote_media_key, remote_nav_key};
use poll::poll;
use view::{danmaku_lane_plan, danmaku_target, install_url, run_install, status_page, view};

use pholix_core::config::{ConfigDocument, Depot, VodConfig, parse_json};
use pholix_core::dialog::{DialogCommand, DialogOutcome, DialogSession};
use pholix_core::model::{Category, Danmaku, Parse, Result as VodResult, Site};
use pholix_feature_browse::BrowseState;
use pholix_feature_detail::{DetailState, PickerKind};
use pholix_feature_home::HomeState;
use pholix_feature_list::ListState;
use pholix_feature_live::LiveState;
use pholix_feature_player::{DanmakuSearchAction, DanmakuSearchState};
use pholix_feature_plugins::{PluginEntry, PluginsState};
use pholix_feature_search::{SearchAction, SearchState};
use pholix_feature_settings::{
    ChatGptAccountAction, ChatGptAccountState, Settings, SettingsAction, SettingsState,
    SubtitleKeysState, SubtitleServicesState, TextSettingKind, TextSettingState,
    TranslationServiceEditState, TranslationServicesAction, TranslationServicesState,
};
use pholix_platform::update::{InstallAction, ReleaseInfo};
use rune::tok::{self, type_};
use rune::{
    App, AppSpec, Color, Cx, Drag, El, Key, KeyEvent, MediaKey, MediaStream, Phase, Player,
    SurfaceFit, TextEdit, TextStyle, Tx, Waker, col, el, row, text, text_input,
};

use crate::catalog::{self, Loaded};
use crate::report;

/// 内置测试片段：四个色块循环，用来判定媒体后端是否可用。
const DEMO_CLIP: &[u8] = include_bytes!("../assets/media/rgbw.mp4");

/// 可解析的字幕轨格式：URL 必须是 http(s)，格式取 `format` 或扩展名。
/// 投屏历史解析结果：从 TV `History` JSON 取可直接起播的字段。
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct CastPlayback {
    title: String,
    artist: String,
    artwork: String,
    url: String,
    position_ms: i64,
    site_key: String,
}

/// 投屏历史 JSON：要求 `episodeUrl` 是可播放的 HTTP(S) 地址；其余字段缺省回退。
#[cfg(not(target_arch = "wasm32"))]
fn parse_cast_history(text: &str) -> Result<CastPlayback, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|_| pholix_ui::t!("cast.invalid_json").to_owned())?;
    let url = value
        .get("episodeUrl")
        .and_then(serde_json::Value::as_str)
        .map_or("", str::trim);
    if !playable_media_url(url) {
        return Err(pholix_ui::t!("cast.invalid_url").to_owned());
    }
    let text = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map_or("", str::trim)
            .to_owned()
    };
    let title = {
        let name = text("vodName");
        if name.is_empty() {
            pholix_ui::t!("cast.default_title").to_owned()
        } else {
            name
        }
    };
    let position_ms = value
        .get("position")
        .and_then(serde_json::Value::as_i64)
        .filter(|position| *position > 0)
        .unwrap_or(0);
    let site_key = value
        .get("key")
        .and_then(serde_json::Value::as_str)
        .and_then(|key| pholix_core::browse::parse_history_key(key))
        .map_or_else(String::new, |(site, _, _)| site.to_owned());
    Ok(CastPlayback {
        title,
        artist: text("vodRemarks"),
        artwork: text("vodPic"),
        url: url.to_owned(),
        position_ms,
        site_key,
    })
}

/// 投屏发送方名称：Device JSON 的 `name`，解析失败回退「局域网设备」。
#[cfg(not(target_arch = "wasm32"))]
fn cast_device_name(text: &str) -> String {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("name")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| pholix_ui::t!("cast.default_device").to_owned())
}

/// 播放地址校验：HTTP(S)、无空白/控制字符、≤4096 字节。
fn playable_media_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    url.len() <= 4096
        && !url.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        && (lower.starts_with("http://") || lower.starts_with("https://"))
}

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

/// 外部字体槽位：字幕与弹幕各自独立选择。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FontSlot {
    Subtitle,
    Danmaku,
}

impl FontSlot {
    fn label(self) -> &'static str {
        match self {
            Self::Subtitle => pholix_ui::t!("font.slot_subtitle"),
            Self::Danmaku => pholix_ui::t!("font.slot_danmaku"),
        }
    }
}

/// 文件名清洗：去掉路径分隔符、Windows 保留字符与控制字符；空则用 `fallback`。
fn sanitize_file_stem(text: &str, fallback: &str) -> String {
    let cleaned: String = text
        .chars()
        .filter(|ch| {
            !matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !ch.is_control()
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim();
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned.to_owned()
    }
}

/// 导出字幕的默认文件名（不含扩展名）。
fn subtitle_export_stem(title: &str) -> String {
    sanitize_file_stem(title, "subtitle")
}

/// 字体扩展名是否受支持（TTF/OTF/TTC/OTC）。
fn is_font_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".ttf", ".otf", ".ttc", ".otc"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// 落盘字体文件名：清洗主名、限制 48 字符，保留受支持的扩展名（未知按 `.ttf`）。
fn subtitle_font_file_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let lower = name.to_ascii_lowercase();
    let extension = [".ttf", ".otf", ".ttc", ".otc"]
        .iter()
        .find(|ext| lower.ends_with(*ext))
        .copied()
        .unwrap_or(".ttf");
    let stem: String = name[..name.len() - extension.len()]
        .chars()
        .take(48)
        .collect();
    format!("{}{extension}", sanitize_file_stem(&stem, "font"))
}

/// 字幕字体目录：数据目录下的 `fonts/`。
#[cfg(not(target_arch = "wasm32"))]
fn subtitle_font_dir() -> Option<std::path::PathBuf> {
    catalog::data_dir().map(|dir| dir.join("fonts"))
}

#[cfg(target_arch = "wasm32")]
fn subtitle_font_dir() -> Option<std::path::PathBuf> {
    None
}

/// 读取已保存的字幕字体字节；未设置、文件缺失或超限时返回 `None`。
#[cfg(not(target_arch = "wasm32"))]
fn load_subtitle_font(file: &str) -> Option<Vec<u8>> {
    read_subtitle_font(&subtitle_font_dir()?, file)
}

#[cfg(target_arch = "wasm32")]
fn load_subtitle_font(_file: &str) -> Option<Vec<u8>> {
    None
}

/// 从指定目录读取字体文件；文件名必须是受支持的字体扩展名。
#[cfg(not(target_arch = "wasm32"))]
fn read_subtitle_font(dir: &std::path::Path, file: &str) -> Option<Vec<u8>> {
    let file = file.trim();
    if file.is_empty() || !is_font_file(file) {
        return None;
    }
    let path = dir.join(file);
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_SUBTITLE_FONT_BYTES as u64 {
        return None;
    }
    std::fs::read(path).ok()
}

/// 把字体字节写入 `dir` 下的 `file`（覆盖同名）。
fn save_subtitle_font(
    dir: Option<&std::path::Path>,
    file: &str,
    bytes: &[u8],
) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let dir = dir.ok_or_else(|| pholix_ui::t!("font.err_no_data_dir").to_owned())?;
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        std::fs::write(dir.join(file), bytes).map_err(|error| error.to_string())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (dir, file, bytes);
        Err(pholix_ui::t!("font.err_save_unsupported").to_owned())
    }
}

/// 解析本地字幕文件：按扩展名选格式，BOM/UTF-8/GBK 解码。
fn local_subtitle(name: &str, bytes: &[u8]) -> Result<Vec<pholix_subtitle::Cue>, String> {
    let format = pholix_subtitle::Format::detect(name)
        .ok_or_else(|| pholix_ui::t!("subtitle.err_format").to_owned())?;
    if bytes.len() > MAX_LOCAL_SUBTITLE_BYTES {
        return Err(pholix_ui::t!("subtitle.err_too_large").to_owned());
    }
    let cues = pholix_subtitle::parse(&pholix_subtitle::decode(bytes), format)
        .map_err(|error| error.to_string())?;
    if cues.is_empty() {
        return Err(pholix_ui::t!("subtitle.err_empty").to_owned());
    }
    Ok(cues)
}

/// 当前页面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Home,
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
    /// 播放页的弹幕库手动搜索；媒体继续播放。
    DanmakuSearch,
    /// 软件更新页。
    Update,
}

/// 更新流程阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum UpdateStage {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Ready,
    Failed,
}

/// 更新线程发回的事件。
#[derive(Debug)]
pub(crate) enum UpdateEvent {
    Checked(Result<Option<ReleaseInfo>, String>),
    #[cfg(not(target_arch = "wasm32"))]
    Progress(u64, u64),
    Downloaded(Result<std::path::PathBuf, String>),
}

/// 应用内更新状态。
#[derive(Debug, Default)]
struct UpdateState {
    stage: UpdateStage,
    release: Option<ReleaseInfo>,
    rx: Option<Receiver<UpdateEvent>>,
    cancel: Option<Arc<AtomicBool>>,
    progress: (u64, u64),
    path: Option<std::path::PathBuf>,
    note: String,
    manual: bool,
    dismissed: bool,
}

/// 播放历史列表。
#[derive(Debug, Default)]
struct HistoryState {
    records: Vec<pholix_store::model::HistoryRecord>,
    covers: Vec<Option<rune::Image>>,
    cursor: pholix_ui::ListCursor,
}

/// 收藏列表。
#[derive(Debug, Default)]
struct FavoritesState {
    records: Vec<pholix_store::model::KeepRecord>,
    covers: Vec<Option<rune::Image>>,
    cursor: pholix_ui::ListCursor,
}

/// 直播节目单；`channel` 保留起播需要的地址/请求头，`catchup` 决定能否回看。
#[derive(Debug, Default)]
struct EpgState {
    channel: pholix_live::model::Channel,
    live_url: String,
    catchup: Option<pholix_live::model::Catchup>,
    rows: Vec<EpgRow>,
    cursor: pholix_ui::ListCursor,
    now_ms: i64,
    pending: Option<std::sync::mpsc::Receiver<Vec<pholix_live::epg::Program>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct EpgRow {
    title: String,
    start_ms: i64,
    end_ms: i64,
}

/// 后台发现 DLNA 渲染器：SSDP 搜索后逐个抓取设备描述。
#[cfg(not(target_arch = "wasm32"))]
fn spawn_cast_search(wake: Option<Waker>) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut devices = Vec::new();
        if let Ok(found) = pholix_dlna::search(Duration::from_secs(2))
            && let Ok(client) =
                pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        {
            for entry in found {
                let Ok(xml) = client.get_text(&entry.location) else {
                    continue;
                };
                let Some(av_control) = pholix_dlna::control_url(&xml, &entry.location) else {
                    continue;
                };
                let rendering_control = pholix_dlna::service_control_url(
                    &xml,
                    &entry.location,
                    pholix_dlna::RENDERING_CONTROL,
                );
                let name =
                    pholix_dlna::friendly_name(&xml).unwrap_or_else(|| entry.location.clone());
                devices.push(CastDevice {
                    name,
                    av_control,
                    rendering_control,
                });
            }
        }
        let _ = tx.send(CastMsg::Devices(devices));
        if let Some(wake) = wake {
            wake();
        }
    });
    rx
}

/// 后台发送 `SetAVTransportURI` 与 `Play`。
#[cfg(not(target_arch = "wasm32"))]
fn spawn_cast(
    device: CastDevice,
    uri: String,
    title: String,
    wake: Option<Waker>,
) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let status =
            match pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default()) {
                Ok(client) => {
                    let body = pholix_dlna::set_uri_body(&uri);
                    match soap_call(&client, &device.av_control, "SetAVTransportURI", &body)
                        .and_then(|()| {
                            soap_call(
                                &client,
                                &device.av_control,
                                "Play",
                                pholix_dlna::play_body(),
                            )
                        }) {
                        Ok(()) => {
                            let _ = tx.send(CastMsg::Started(device.clone()));
                            if let Some(control) = &device.rendering_control
                                && let Ok(text) = soap_call_text(
                                    &client,
                                    control,
                                    pholix_dlna::RENDERING_CONTROL,
                                    "GetVolume",
                                    pholix_dlna::get_volume_body(),
                                )
                                && let Some(volume) = pholix_dlna::parse_volume(&text)
                            {
                                let _ = tx.send(CastMsg::Volume(volume));
                            }
                            pholix_ui::tf!("cast.started", ("title", &title))
                        }
                        Err(error) => pholix_ui::tf!("cast.failed", ("error", &error)),
                    }
                }
                Err(error) => pholix_ui::tf!("cast.failed", ("error", &error)),
            };
        let _ = tx.send(CastMsg::Status(status));
        if let Some(wake) = wake {
            wake();
        }
    });
    rx
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_cast_volume(control: String, volume: u8, wake: Option<Waker>) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let status =
            match pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default()) {
                Ok(client) => match soap_call_text(
                    &client,
                    &control,
                    pholix_dlna::RENDERING_CONTROL,
                    "SetVolume",
                    &pholix_dlna::set_volume_body(volume),
                ) {
                    Ok(_) => {
                        let _ = tx.send(CastMsg::Volume(volume));
                        if volume == 0 {
                            pholix_ui::t!("cast.muted").to_owned()
                        } else {
                            pholix_ui::tf!("cast.volume_set", ("volume", &volume))
                        }
                    }
                    Err(error) => pholix_ui::tf!("cast.volume_failed", ("error", &error)),
                },
                Err(error) => pholix_ui::tf!("cast.volume_failed", ("error", &error)),
            };
        let _ = tx.send(CastMsg::Status(status));
        if let Some(wake) = wake {
            wake();
        }
    });
    rx
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_cast_seek(control: String, seconds: u64, wake: Option<Waker>) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let status =
            match pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default()) {
                Ok(client) => {
                    match soap_call(&client, &control, "Seek", &pholix_dlna::seek_body(seconds)) {
                        Ok(()) => {
                            pholix_ui::tf!("cast.seeked", ("time", &format_seconds(seconds as i64)))
                        }
                        Err(error) => pholix_ui::tf!("cast.seek_failed", ("error", &error)),
                    }
                }
                Err(error) => pholix_ui::tf!("cast.seek_failed", ("error", &error)),
            };
        let _ = tx.send(CastMsg::Status(status));
        if let Some(wake) = wake {
            wake();
        }
    });
    rx
}

/// 每 2 秒读一次远端进度；接收端被丢弃后线程自行退出。
#[cfg(not(target_arch = "wasm32"))]
fn spawn_cast_position(control: String, wake: Option<Waker>) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let Ok(client) =
            pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        else {
            return;
        };
        loop {
            let Ok(text) = soap_call_text(
                &client,
                &control,
                pholix_dlna::AV_TRANSPORT,
                "GetPositionInfo",
                pholix_dlna::get_position_info_body(),
            ) else {
                return;
            };
            let Some((position, duration)) = pholix_dlna::parse_position_info(&text) else {
                return;
            };
            if tx.send(CastMsg::Position { position, duration }).is_err() {
                return;
            }
            if let Some(wake) = &wake {
                wake();
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    });
    rx
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_cast_stop(control: String, wake: Option<Waker>) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let status =
            match pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default()) {
                Ok(client) => {
                    match soap_call(&client, &control, "Stop", pholix_dlna::stop_body()) {
                        Ok(()) => pholix_ui::t!("cast.stopped").to_owned(),
                        Err(error) => pholix_ui::tf!("cast.stop_failed", ("error", &error)),
                    }
                }
                Err(error) => pholix_ui::tf!("cast.stop_failed", ("error", &error)),
            };
        let _ = tx.send(CastMsg::Status(status));
        if let Some(wake) = wake {
            wake();
        }
    });
    rx
}

type SubtitleSearch = Box<
    dyn Fn(
            &pholix_subtitle::service::Query,
        ) -> Result<(Vec<pholix_subtitle::service::Item>, Option<u32>), String>
        + Send,
>;

/// 有分页的字幕站游标；`None` 表示没有更多。
#[derive(Debug, Clone)]
pub(crate) enum SubtitleCursor {
    SubtitleDb(pholix_subtitle::service::Query, u32),
    Assrt(pholix_subtitle::service::Query, u32),
}

type SubtitleMore = Option<SubtitleCursor>;

/// 一次在线字幕搜索的结果：字幕轨 + 下一页。
type SubtitleBatch = Result<(Vec<pholix_core::model::Sub>, SubtitleMore), String>;

/// 单条字幕轨拉取结果；zip 包返回包内全部文本轨，由宿主展开成多条轨道。
pub(crate) enum SubtitlePayload {
    Cues(Vec<pholix_subtitle::Cue>),
    /// OpenSubtitles 占位轨：解析出真实链接后顺带缓存，下次切换不再消耗下载配额。
    Resolved {
        placeholder: String,
        link: String,
        cues: Vec<pholix_subtitle::Cue>,
    },
    Archive {
        url: String,
        entries: Vec<pholix_subtitle::archive::Extracted>,
    },
    /// 翻译完成的字幕轨：目标语言与逐条译文（时间轴与原文一致）。
    Translated {
        target: String,
        cues: Vec<pholix_subtitle::Cue>,
        /// 成功服务对应的缓存键；测试/无配置时为 `None`。
        cache_key: Option<String>,
        /// ChatGPT 账号翻译后的最新账号状态（刷新令牌或作废时更新）。
        chatgpt: Option<pholix_subtitle::translate::chatgpt::AccountState>,
    },
    Failed(String),
}

/// 正在进行的字幕翻译：取消标志与进度（已完成/总数）。
#[derive(Debug, Default)]
pub(crate) struct TranslationTask {
    cancel: AtomicBool,
    progress: Mutex<(usize, usize)>,
}

impl TranslationTask {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn report(&self, done: usize, total: usize) {
        *self
            .progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = (done, total);
    }

    fn progress(&self) -> (usize, usize) {
        *self
            .progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// 其它站点只有一页；统一成「条目 + 下一页 offset」。
fn one_page(
    result: Result<Vec<pholix_subtitle::service::Item>, String>,
) -> Result<(Vec<pholix_subtitle::service::Item>, Option<u32>), String> {
    result.map(|items| (items, None))
}

/// 片名 + 剧集标签 → 字幕查询；标签无法识别时退回片名解析。
fn subtitle_query(keyword: &str, episode_label: &str) -> pholix_subtitle::service::Query {
    let query = pholix_subtitle::service::Query::from_keyword(keyword);
    if episode_label.trim().is_empty() {
        return query;
    }
    query
        .with_episode_input(episode_label)
        .unwrap_or_else(|_| query.clone())
}

/// 字幕站清单：按 TV 排序（中文名、免密优先）与设置里的启用开关筛选；免密站默认启用，
/// 付费站配置有效 token 才启用。ASSRT 有 token 走 API，没有 token 时退回免密镜像页。
fn subtitle_searches(settings: &Settings) -> Vec<(&'static str, SubtitleSearch)> {
    use pholix_subtitle::service::Service;

    let mut searches: Vec<(&'static str, SubtitleSearch)> = Vec::new();
    if settings.subtitle_service_enabled(Service::Shooter) {
        searches.push(("Shooter", Box::new(|query| one_page(search_shooter(query)))));
    }
    if settings.subtitle_service_enabled(Service::Assrt) {
        let token = settings.subtitle_token(Service::Assrt).trim().to_owned();
        if token.is_empty() {
            searches.push((
                "ASSRT",
                Box::new(|query| one_page(search_assrt_mirror(query))),
            ));
        } else {
            searches.push((
                "ASSRT",
                Box::new(move |query| search_assrt_page(query, &token, 0)),
            ));
        }
    }
    if settings.subtitle_service_enabled(Service::Xunlei) {
        searches.push(("迅雷", Box::new(|query| one_page(search_xunlei(query)))));
    }
    if settings.subtitle_service_enabled(Service::Gestdown) {
        searches.push((
            "Gestdown",
            Box::new(|query| one_page(search_gestdown(query))),
        ));
    }
    if settings.subtitle_service_enabled(Service::Subtis) {
        searches.push(("Subtis", Box::new(|query| one_page(search_subtis(query)))));
    }
    if settings.subtitle_service_enabled(Service::SubtitleDb) {
        searches.push((
            "SubtitleDB",
            Box::new(|query| search_subtitle_db_page(query, 0)),
        ));
    }
    if settings.subtitle_service_ready(Service::OpenSubtitles) {
        let key = settings
            .subtitle_token(Service::OpenSubtitles)
            .trim()
            .to_owned();
        searches.push((
            "OpenSubtitles",
            Box::new(move |query| one_page(search_open_subtitles(query, &key))),
        ));
    }
    if settings.subtitle_service_ready(Service::Subdl) {
        let key = settings.subtitle_token(Service::Subdl).trim().to_owned();
        searches.push((
            "SubDL",
            Box::new(move |query| one_page(search_subdl(query, &key))),
        ));
    }
    if settings.subtitle_service_ready(Service::SubSource) {
        let key = settings
            .subtitle_token(Service::SubSource)
            .trim()
            .to_owned();
        searches.push((
            "SubSource",
            Box::new(move |query| one_page(search_sub_source(query, &key))),
        ));
    }
    searches
}

/// 字幕站搜索：原生并行，浏览器单线程顺序执行。单站失败不影响其他站；结果按 URL 去重。
fn fetch_online_subtitles(
    query: pholix_subtitle::service::Query,
    settings: &Settings,
) -> SubtitleBatch {
    let searches = subtitle_searches(settings);
    if searches.is_empty() {
        return Err(pholix_ui::t!("subtitle.err_services_disabled").to_owned());
    }
    #[cfg(not(target_arch = "wasm32"))]
    let outcomes = std::thread::scope(|scope| {
        searches
            .into_iter()
            .map(|(name, search)| {
                let query = query.clone();
                let handle = scope.spawn(move || search(&query));
                (
                    name,
                    handle.join().unwrap_or_else(|_| {
                        Err(pholix_ui::t!("subtitle.err_thread_exited").to_owned())
                    }),
                )
            })
            .collect::<Vec<_>>()
    });
    #[cfg(target_arch = "wasm32")]
    let outcomes = searches
        .into_iter()
        .map(|(name, search)| (name, search(&query)))
        .collect::<Vec<_>>();

    let mut found = Vec::new();
    let mut errors = Vec::new();
    let mut more = None;
    let mut seen = std::collections::HashSet::new();
    for (name, outcome) in outcomes {
        match outcome {
            Ok((items, next)) => {
                if let Some(offset) = next {
                    more = Some(match name {
                        "ASSRT" => SubtitleCursor::Assrt(query.clone(), offset),
                        _ => SubtitleCursor::SubtitleDb(query.clone(), offset),
                    });
                }
                for item in items {
                    let sub = sub_from_item(item);
                    if sub.url.is_empty() || !seen.insert(sub.url.clone()) {
                        continue;
                    }
                    found.push(sub);
                }
            }
            Err(error) => {
                errors.push(pholix_ui::tf!(
                    "subtitle.err_site_error",
                    ("site", &name),
                    ("error", &error)
                ));
            }
        }
    }
    if found.is_empty() {
        return Err(if errors.is_empty() {
            pholix_ui::t!("subtitle.err_not_found").to_owned()
        } else {
            errors.join(pholix_ui::t!("app.error_separator"))
        });
    }
    Ok((found, more))
}

/// 复刻 TV `ImgUtil.getUrl`：封面尾部可带 `@Headers=`/`@Cookie=`/`@Referer=`/`@User-Agent=`。
/// 只接受绝对 HTTP(S) 地址或协议相对地址；相对路径没有可用基准，直接忽略。
fn cover_spec(value: &str) -> Option<(String, std::collections::BTreeMap<String, String>)> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let url = value.split('@').next().unwrap_or_default().trim();
    if url.is_empty() {
        return None;
    }
    let url = if let Some(rest) = url.strip_prefix("//") {
        format!("https://{rest}")
    } else if url.starts_with("http://") || url.starts_with("https://") {
        url.to_owned()
    } else {
        return None;
    };
    Some((url, cover_headers(value)))
}

/// 内嵌图片：`data:image/png;base64,…`；超过 8 MiB 或不是 base64 时忽略。
fn decode_data_uri(value: &str) -> Option<Vec<u8>> {
    pholix_core::data_uri::decode_image(value).map(|image| image.bytes)
}

fn cover_headers(value: &str) -> std::collections::BTreeMap<String, String> {
    let mut headers = std::collections::BTreeMap::new();
    if let Some(raw) = cover_param(value, "@Headers=")
        && let Ok(extra) = serde_json::from_str::<std::collections::BTreeMap<String, String>>(raw)
    {
        headers.extend(extra);
    }
    for (marker, name) in [
        ("@Cookie=", "Cookie"),
        ("@Referer=", "Referer"),
        ("@User-Agent=", "User-Agent"),
    ] {
        if let Some(raw) = cover_param(value, marker) {
            headers.insert(name.to_owned(), raw.to_owned());
        }
    }
    headers
}

fn cover_param<'a>(value: &'a str, marker: &str) -> Option<&'a str> {
    let rest = value.split_once(marker)?.1;
    Some(rest.split('@').next().unwrap_or_default())
}

/// 下载封面字节；站点 `header` 一并带上（不少图床校验 UA/Referer）。
#[cfg(not(target_arch = "wasm32"))]
fn spawn_cover(
    url: String,
    headers: std::collections::BTreeMap<String, String>,
    wake: Option<Waker>,
) -> Option<Receiver<Result<Vec<u8>, String>>> {
    let (tx, rx) = mpsc::channel();
    let cache_headers = headers.clone();
    std::thread::Builder::new()
        .name("pholix-cover".to_owned())
        .spawn(move || {
            let cached = cover_cache_slot(&url, &cache_headers)
                .and_then(|path| std::fs::read(path).ok())
                .filter(|bytes| is_image_bytes(bytes));
            let result = cached.map_or_else(
                || {
                    let result = fetch_cover_bytes(&url, headers);
                    if let Ok(bytes) = &result {
                        store_cover(&url, &cache_headers, bytes);
                    }
                    result
                },
                Ok,
            );
            let _ = tx.send(result);
            if let Some(wake) = wake {
                wake();
            }
        })
        .ok()?;
    Some(rx)
}

/// 封面缓存目录：与 JS 插件 `local` 复用 `PHOLIX_DATA_DIR`/用户数据目录。
#[cfg(not(target_arch = "wasm32"))]
fn cover_cache_dir() -> Option<std::path::PathBuf> {
    let root = if let Ok(path) = std::env::var("PHOLIX_DATA_DIR")
        && !path.trim().is_empty()
    {
        std::path::PathBuf::from(path)
    } else if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        std::path::PathBuf::from(home).join(".local/share/pholix")
    } else {
        std::path::PathBuf::from("/data/user/0/dev.pholix.app/files")
    };
    Some(root.join("covers"))
}

/// 缓存键含请求头：同一地址在不同站点 Referer 下可能返回不同图。
#[cfg(not(target_arch = "wasm32"))]
fn cover_cache_name(url: &str, headers: &std::collections::BTreeMap<String, String>) -> String {
    fn feed(hash: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *hash ^= u64::from(*byte);
            *hash = hash.wrapping_mul(0x100_0000_01b3);
        }
        *hash ^= 0;
        *hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    feed(&mut hash, url.as_bytes());
    for (name, value) in headers {
        feed(&mut hash, name.to_ascii_lowercase().as_bytes());
        feed(&mut hash, b"=");
        feed(&mut hash, value.as_bytes());
    }
    format!("{hash:016x}.img")
}

#[cfg(not(target_arch = "wasm32"))]
fn cover_cache_slot(
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
) -> Option<std::path::PathBuf> {
    let dir = cover_cache_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join(cover_cache_name(url, headers)))
}

#[cfg(not(target_arch = "wasm32"))]
fn is_image_bytes(bytes: &[u8]) -> bool {
    const PNG: &[u8] = &[137, 80, 78, 71, 13, 10, 26, 10];
    bytes.starts_with(PNG)
        || bytes.starts_with(&[0xff, 0xd8, 0xff])
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
        || bytes.starts_with(b"BM")
}

#[cfg(not(target_arch = "wasm32"))]
fn store_cover(url: &str, headers: &std::collections::BTreeMap<String, String>, bytes: &[u8]) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    if bytes.len() > 8 * 1024 * 1024 || !is_image_bytes(bytes) {
        return;
    }
    let Some(path) = cover_cache_slot(url, headers) else {
        return;
    };
    let temp = path.with_extension("part");
    if std::fs::write(&temp, bytes).is_ok() {
        let _ = std::fs::rename(&temp, &path);
    }
    static WRITES: AtomicUsize = AtomicUsize::new(0);
    if WRITES.fetch_add(1, Ordering::Relaxed).is_multiple_of(64) {
        prune_cover_cache(&path);
    }
}

/// 缓存上限 64 MiB / 512 张；按修改时间删最旧的 1/4。
#[cfg(not(target_arch = "wasm32"))]
fn prune_cover_cache(recent: &std::path::Path) {
    const MAX_BYTES: u64 = 64 * 1024 * 1024;
    const MAX_FILES: usize = 512;
    let Some(dir) = recent.parent() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, std::path::PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("img") {
                return None;
            }
            let meta = entry.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), path))
        })
        .collect();
    let total: u64 = files.iter().map(|(_, size, _)| *size).sum();
    if files.len() <= MAX_FILES && total <= MAX_BYTES {
        return;
    }
    files.sort_by_key(|(time, _, _)| *time);
    let target = files.len() * 3 / 4;
    for (_, _, path) in files.iter().take(files.len() - target.min(files.len())) {
        let _ = std::fs::remove_file(path);
    }
}

fn fetch_cover_bytes(
    url: &str,
    mut headers: std::collections::BTreeMap<String, String>,
) -> Result<Vec<u8>, String> {
    const MAX_COVER_BYTES: usize = 8 * 1024 * 1024;
    let config = pholix_net::http::ClientConfig {
        user_agent: pholix_net::user_agent(),
        ..pholix_net::http::ClientConfig::default()
    };
    let client = pholix_net::http::HttpClient::new(&config)
        .map_err(|error| pholix_ui::tf!("subtitle.err_cover_request", ("error", &error)))?;
    headers
        .entry("User-Agent".to_owned())
        .or_insert_with(|| config.user_agent.clone());
    headers
        .entry("Accept".to_owned())
        .or_insert_with(|| "image/*".to_owned());
    let mut request = pholix_net::http::Request::new(url);
    request.options.headers = headers;
    let response = client
        .execute(&request)
        .map_err(|error| pholix_ui::tf!("subtitle.err_cover_request", ("error", &error)))?;
    if !response.is_success() {
        return Err(pholix_ui::tf!(
            "subtitle.err_cover_http",
            ("status", &response.status)
        ));
    }
    if response.body.len() > MAX_COVER_BYTES {
        return Err(pholix_ui::t!("subtitle.err_cover_too_large").to_owned());
    }
    Ok(response.body)
}

#[cfg(target_arch = "wasm32")]
fn spawn_cover(
    url: String,
    headers: std::collections::BTreeMap<String, String>,
    wake: Option<Waker>,
) -> Option<Receiver<Result<Vec<u8>, String>>> {
    let (tx, rx) = mpsc::channel();
    let result = fetch_cover_bytes(&url, headers);
    tx.send(result).ok()?;
    if let Some(wake) = wake {
        wake();
    }
    Some(rx)
}

/// 翻译整份字幕：按设置页启用的服务顺序尝试，每个服务按能力批量翻译，
/// 全部失败返回最后一个错误；成功时同时返回命中的配置下标。
/// 一次翻译尝试的后端：普通服务配置或 ChatGPT 账号。
#[derive(Debug, Clone)]
pub(crate) enum TranslationBackend {
    Config(pholix_subtitle::translate::Config),
    ChatGpt(ChatGptSession),
}

/// ChatGPT 账号翻译会话；刷新或作废后的账号状态随任务返回。
#[derive(Debug, Clone)]
pub(crate) struct ChatGptSession {
    client_id: String,
    token: pholix_subtitle::translate::chatgpt::Token,
    account: pholix_subtitle::translate::chatgpt::AccountState,
    model: Option<String>,
}

impl TranslationBackend {
    fn service(&self) -> pholix_subtitle::translate::Service {
        match self {
            Self::Config(config) => config.service,
            Self::ChatGpt(_) => pholix_subtitle::translate::Service::ChatGpt,
        }
    }
}

/// 内存中保留的翻译缓存条数。
const TRANSLATION_CACHE_MEMORY: usize = 8;
/// 磁盘翻译缓存最多保留的文件数（TV `SubtitleTranslationCache.MAX_FILES`）。
#[cfg(not(target_arch = "wasm32"))]
const TRANSLATION_CACHE_FILES: usize = 32;
/// 单个翻译缓存文件上限（TV `SubtitleTranslationCache.MAX_FILE_BYTES`）。
#[cfg(not(target_arch = "wasm32"))]
const TRANSLATION_CACHE_MAX_BYTES: usize = 4 * 1024 * 1024;

/// 磁盘上的译文条目。
#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize, serde::Deserialize)]
struct CachedCue {
    start: f64,
    end: f64,
    text: String,
}

#[cfg(target_arch = "wasm32")]
fn read_translation_cache(_key: &str, _expected: usize) -> Option<Vec<pholix_subtitle::Cue>> {
    None
}

#[cfg(target_arch = "wasm32")]
fn write_translation_cache(_key: &str, _cues: &[pholix_subtitle::Cue]) {}

/// ChatGPT 账号翻译一批文本（TV `ChatGptSubtitleTranslation`）：逐条流式请求。
fn translate_texts_chatgpt(
    client: &pholix_net::http::HttpClient,
    session: &mut ChatGptSession,
    texts: &[String],
    language: &str,
    task: &TranslationTask,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate::chatgpt;

    if texts.is_empty() {
        return Ok(Vec::new());
    }
    refresh_chatgpt_token(client, session)?;
    if session.model.is_none() {
        let request = chatgpt::models_request(&session.token.access);
        let (status, body) = send_chatgpt_request(client, &request)?;
        if status == 401 {
            expire_chatgpt_token(session);
            return Err(chatgpt::AuthError::NotConnected.to_string());
        }
        if !(200..300).contains(&status) {
            return Err(chatgpt::error_for(status, &body).to_string());
        }
        session.model = Some(chatgpt::parse_models(&body).map_err(|error| error.to_string())?);
    }
    let model = session.model.clone().unwrap_or_default();
    let total = texts.len();
    let mut translated = Vec::with_capacity(total);
    for text in texts {
        ensure_not_cancelled(task)?;
        let request = chatgpt::translate_request(&session.token.access, &model, text, language);
        let (status, body) = send_chatgpt_request(client, &request)?;
        if status == 401 {
            expire_chatgpt_token(session);
            return Err(chatgpt::AuthError::NotConnected.to_string());
        }
        if !(200..300).contains(&status) {
            return Err(chatgpt::error_for(status, &body).to_string());
        }
        let result = chatgpt::parse_stream(&body).map_err(|error| error.to_string())?;
        if result.trim().is_empty() {
            return Err(pholix_ui::t!("translate.err_empty").to_owned());
        }
        translated.push(result);
        task.report(translated.len(), total);
    }
    Ok(translated)
}

/// 访问令牌剩余不足 1 分钟时刷新；刷新失效或缺少套餐权限时更新账号状态。
fn refresh_chatgpt_token(
    client: &pholix_net::http::HttpClient,
    session: &mut ChatGptSession,
) -> Result<(), String> {
    use pholix_subtitle::translate::chatgpt;

    let now_ms = u64::try_from(now_millis()).unwrap_or(0);
    if session.token.expiry_ms > now_ms.saturating_add(60_000) {
        return Ok(());
    }
    let request = pholix_subtitle::service::Request {
        method: pholix_subtitle::service::Method::Post,
        url: chatgpt::oauth_url("token"),
        headers: Vec::new(),
        body: Some(pholix_subtitle::service::RequestBody::Form(vec![
            ("grant_type".to_owned(), "refresh_token".to_owned()),
            ("client_id".to_owned(), session.client_id.clone()),
            ("resource".to_owned(), chatgpt::RESOURCE.to_owned()),
            ("refresh_token".to_owned(), session.token.refresh.clone()),
        ])),
    };
    let (status, body) = send_chatgpt_request(client, &request)?;
    if !(200..300).contains(&status) {
        let code = chatgpt::oauth_error_code(&body);
        if chatgpt::is_invalid_refresh(&code) {
            session.account.sign_in_required(&session.client_id, false);
            return Err(chatgpt::AuthError::NotConnected.to_string());
        }
        return Err(chatgpt::AuthError::OAuth { status, code }.to_string());
    }
    match chatgpt::parse_token_response(&body, &session.token.identity, now_ms)
        .map_err(|error| error.to_string())?
    {
        chatgpt::TokenGrant::Granted(token) => {
            session.account.refreshed(&session.client_id, token.clone());
            session.token = token;
            Ok(())
        }
        chatgpt::TokenGrant::PermissionMissing => {
            session.account.sign_in_required(&session.client_id, true);
            Err(chatgpt::AuthError::PermissionMissing.to_string())
        }
    }
}

/// 服务端拒绝访问令牌时清零过期时间，下次翻译强制刷新。
fn expire_chatgpt_token(session: &mut ChatGptSession) {
    if session
        .account
        .expire_access_token(&session.client_id, &session.token.access)
        .is_ok()
    {
        session.token.expiry_ms = 0;
    }
}

/// 发送 ChatGPT 账号请求（流式响应整段读入，超时放宽到 30 秒）。
fn send_chatgpt_request(
    client: &pholix_net::http::HttpClient,
    request: &pholix_subtitle::service::Request,
) -> Result<(u16, String), String> {
    use pholix_subtitle::service::Method;

    let mut options = pholix_net::options::RequestOptions {
        method: match request.method {
            Method::Get => "GET".to_owned(),
            Method::Post => "POST".to_owned(),
        },
        timeout_ms: 30_000,
        redirect: false,
        ..pholix_net::options::RequestOptions::default()
    };
    for (name, value) in &request.headers {
        options.headers.insert(name.clone(), value.clone());
    }
    if let Some(body) = &request.body {
        options
            .headers
            .insert("content-type".to_owned(), body.content_type().to_owned());
        options.body = Some(body.as_text());
    }
    let response = client
        .execute(&pholix_net::http::Request {
            url: request.url.clone(),
            options,
        })
        .map_err(|error| error.to_string())?;
    Ok((response.status, response.text()))
}

/// 翻译连通测试的例句（TV `SubtitleTranslationProbe.sample`）。
fn translation_probe_sample(language: &str) -> &'static str {
    if language == "en" {
        "早安。請把門關上。"
    } else {
        "Good morning. Please close the door."
    }
}

/// 用一句例句测试翻译配置（TV `SubtitleTranslationProbe.run`）。
fn probe_translation(
    config: &pholix_subtitle::translate::Config,
    text: &str,
    language: &str,
) -> Result<String, String> {
    use pholix_subtitle::translate;

    let request =
        translate::request_for(config, text, language).map_err(|error| error.to_string())?;
    let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| error.to_string())?;
    let body = send_translation_request(&client, config.service, &request)?;
    translate::parse_for(config, &body).map_err(|error| error.to_string())
}

/// 模型目录内存缓存容量（TV `TranslationModelCatalog.cache` 的 LruCache 大小）。
const MODEL_CATALOG_CAPACITY: usize = 16;

/// 模型目录快照：上次成功/失败时的模型列表与检查时间（TV `Snapshot`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ModelSnapshot {
    models: Vec<String>,
    checked_ms: i64,
    failed: bool,
}

/// 原生端持久化的模型目录快照（每个服务只保留最近一次成功的来源）。
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct StoredModelSnapshot {
    source: String,
    models: Vec<String>,
    checked_ms: i64,
}

/// 模型目录持久化文件：`<data>/translation-models.json`。
#[cfg(not(target_arch = "wasm32"))]
fn translation_models_path() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    catalog::data_dir().map(|dir| dir.join("translation-models.json"))
}

#[cfg(not(target_arch = "wasm32"))]
fn load_model_snapshots() -> std::collections::BTreeMap<String, StoredModelSnapshot> {
    let Some(path) = translation_models_path() else {
        return std::collections::BTreeMap::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return std::collections::BTreeMap::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// 读取某服务最近一次成功且来源一致的模型目录（TV `snapshot`）。
#[cfg(not(target_arch = "wasm32"))]
fn load_model_snapshot(
    service: pholix_subtitle::translate::Service,
    source: &str,
) -> Option<ModelSnapshot> {
    let stored = load_model_snapshots().remove(service.name())?;
    if stored.source != source {
        return None;
    }
    Some(ModelSnapshot {
        models: stored.models,
        checked_ms: stored.checked_ms,
        failed: false,
    })
}

#[cfg(target_arch = "wasm32")]
fn load_model_snapshot(
    _service: pholix_subtitle::translate::Service,
    _source: &str,
) -> Option<ModelSnapshot> {
    None
}

/// 保存某服务最近一次成功的模型目录（TV `saveSnapshot`）。
#[cfg(not(target_arch = "wasm32"))]
fn save_model_snapshot(
    service: pholix_subtitle::translate::Service,
    source: &str,
    models: &[String],
    checked_ms: i64,
) {
    let Some(path) = translation_models_path() else {
        return;
    };
    let mut all = load_model_snapshots();
    all.insert(
        service.name().to_owned(),
        StoredModelSnapshot {
            source: source.to_owned(),
            models: models.to_vec(),
            checked_ms,
        },
    );
    let Ok(text) = serde_json::to_string(&all) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, text);
}

#[cfg(target_arch = "wasm32")]
fn save_model_snapshot(
    _service: pholix_subtitle::translate::Service,
    _source: &str,
    _models: &[String],
    _checked_ms: i64,
) {
}

/// 拉取翻译服务的模型列表（最多 `MAX_PAGES` 页）；任一页失败即视为失败。
fn fetch_translation_models(
    config: &pholix_subtitle::translate::Config,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate::models;

    let Some(first) = models::models_url(config) else {
        return Ok(Vec::new());
    };
    let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| error.to_string())?;
    let mut collected = Vec::new();
    let mut next = Some(first.clone());
    let mut page = 1;
    while let Some(url) = next.take() {
        let request = models::models_request(config, &url);
        let (status, body) = send_subtitle_request(&client, &request)?;
        if !(200..300).contains(&status) {
            return Err(pholix_ui::tf!(
                "translate.err_models_http",
                ("status", &status)
            ));
        }
        if body.len() > models::MAX_RESPONSE_BYTES {
            return Err(pholix_ui::t!("translate.err_models_too_large").to_owned());
        }
        let parsed =
            models::parse_models_page(config, &first, page, &body).map_err(|e| e.to_string())?;
        for model in parsed.models {
            if !collected.contains(&model) {
                collected.push(model);
            }
        }
        next = parsed.next;
        page += 1;
        if page > models::MAX_PAGES {
            break;
        }
    }
    Ok(collected)
}

fn sub_from_item(item: pholix_subtitle::service::Item) -> pholix_core::model::Sub {
    let format = pholix_subtitle::Format::detect(&item.name)
        .or_else(|| pholix_subtitle::Format::detect(&item.url))
        .map(format_name)
        .unwrap_or_default()
        .to_owned();
    let url = if item.url.is_empty()
        && item.service == pholix_subtitle::service::Service::OpenSubtitles
        && item.id > 0
    {
        pholix_subtitle::service::open_subtitles_placeholder(item.id)
    } else {
        item.url
    };
    pholix_core::model::Sub {
        url,
        name: item.name,
        lang: item.language,
        format,
        flag: 0,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn soap_call(
    client: &pholix_net::http::HttpClient,
    control: &str,
    action: &str,
    body: &str,
) -> Result<(), String> {
    soap_call_text(client, control, pholix_dlna::AV_TRANSPORT, action, body).map(|_| ())
}

#[cfg(not(target_arch = "wasm32"))]
fn soap_call_text(
    client: &pholix_net::http::HttpClient,
    control: &str,
    service: &str,
    action: &str,
    body: &str,
) -> Result<String, String> {
    use pholix_net::http::Request;
    use pholix_net::options::RequestOptions;

    let mut options = RequestOptions {
        method: "POST".to_owned(),
        redirect: false,
        timeout_ms: 10_000,
        ..RequestOptions::default()
    };
    options.headers.insert(
        "Content-Type".to_owned(),
        "text/xml; charset=\"utf-8\"".to_owned(),
    );
    options.headers.insert(
        "SOAPAction".to_owned(),
        pholix_dlna::soap_action_for(service, action),
    );
    options.body = Some(pholix_dlna::envelope_for(service, action, body));
    let request = Request {
        url: control.to_owned(),
        options,
    };
    let response = client
        .execute(&request)
        .map_err(|error| error.to_string())?;
    let text = response.text();
    if let Some(reason) = pholix_dlna::fault(&text) {
        return Err(reason);
    }
    if !response.is_success() {
        return Err(format!("HTTP {}", response.status));
    }
    Ok(text)
}

/// Web 宿主暂时没有 UDP/局域网投屏。
#[cfg(target_arch = "wasm32")]
fn spawn_cast_volume(_control: String, _volume: u8, _wake: Option<Waker>) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(CastMsg::Status(
        pholix_ui::t!("cast.web_unsupported").to_owned(),
    ));
    rx
}

#[cfg(target_arch = "wasm32")]
fn spawn_cast_seek(_control: String, _seconds: u64, _wake: Option<Waker>) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(CastMsg::Status(
        pholix_ui::t!("cast.web_unsupported").to_owned(),
    ));
    rx
}

#[cfg(target_arch = "wasm32")]
fn spawn_cast_position(_control: String, _wake: Option<Waker>) -> Receiver<CastMsg> {
    mpsc::channel().1
}

#[cfg(target_arch = "wasm32")]
fn spawn_cast_stop(_control: String, _wake: Option<Waker>) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(CastMsg::Status(
        pholix_ui::t!("cast.web_unsupported").to_owned(),
    ));
    rx
}

#[cfg(target_arch = "wasm32")]
fn spawn_cast(
    _device: CastDevice,
    _uri: String,
    _title: String,
    _wake: Option<Waker>,
) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(CastMsg::Devices(Vec::new()));
    let _ = tx.send(CastMsg::Status(
        pholix_ui::t!("cast.web_unsupported").to_owned(),
    ));
    rx
}

#[cfg(target_arch = "wasm32")]
fn spawn_cast_search(_wake: Option<Waker>) -> Receiver<CastMsg> {
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(CastMsg::Status(
        pholix_ui::t!("cast.web_unsupported").to_owned(),
    ));
    rx
}

fn format_seconds(seconds: i64) -> String {
    let seconds = seconds.max(0);
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// `Waker` 不是 `Debug`；包一层只用于调试输出。
#[derive(Default)]
struct Wake(Option<Waker>);

#[cfg(not(target_arch = "wasm32"))]
struct LocalDb(Option<pholix_store::Database>);

#[cfg(target_arch = "wasm32")]
#[derive(Debug, Default)]
struct LocalDb;

#[cfg(not(target_arch = "wasm32"))]
impl fmt::Debug for LocalDb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalDb")
            .field("open", &self.0.is_some())
            .finish()
    }
}

impl LocalDb {
    #[cfg(not(target_arch = "wasm32"))]
    fn open() -> Self {
        let Some(path) = history_path() else {
            return Self(None);
        };
        Self(pholix_store::Database::open(&path).ok())
    }

    #[cfg(target_arch = "wasm32")]
    fn open() -> Self {
        Self
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn load(&self, key: &str) -> Option<pholix_store::model::HistoryRecord> {
        self.0.as_ref()?.history(key).ok().flatten()
    }

    #[cfg(target_arch = "wasm32")]
    fn load(&self, key: &str) -> Option<pholix_store::model::HistoryRecord> {
        web_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY)
            .into_iter()
            .find(|record| record.key == key)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn recent(&self) -> Option<Vec<pholix_store::model::HistoryRecord>> {
        let since = now_millis().saturating_sub(HISTORY_RETENTION_MS);
        self.0.as_ref()?.histories(0, since).ok()
    }

    #[cfg(target_arch = "wasm32")]
    fn recent(&self) -> Option<Vec<pholix_store::model::HistoryRecord>> {
        let since = now_millis().saturating_sub(HISTORY_RETENTION_MS);
        let mut records: Vec<_> =
            web_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY)
                .into_iter()
                .filter(|record| record.cid == 0 && record.create_time >= since)
                .collect();
        records.sort_by_key(|record| std::cmp::Reverse(record.create_time));
        records.truncate(60);
        Some(records)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn named(&self, name: &str) -> Vec<pholix_store::model::HistoryRecord> {
        self.0
            .as_ref()
            .and_then(|database| database.histories_named(0, name).ok())
            .unwrap_or_default()
    }

    #[cfg(target_arch = "wasm32")]
    fn named(&self, name: &str) -> Vec<pholix_store::model::HistoryRecord> {
        let mut records: Vec<_> =
            web_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY)
                .into_iter()
                .filter(|record| record.cid == 0 && record.vod_name.as_deref() == Some(name))
                .collect();
        records.sort_by_key(|record| std::cmp::Reverse(record.create_time));
        records
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn all_histories(&self) -> Vec<pholix_store::model::HistoryRecord> {
        self.0
            .as_ref()
            .and_then(|database| database.all_histories().ok())
            .unwrap_or_default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn all_vod_keeps(&self) -> Vec<pholix_store::model::KeepRecord> {
        self.0
            .as_ref()
            .and_then(|database| database.keeps().ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|record| record.kind == 0)
            .collect()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn keeps(&self, kind: i32) -> Option<Vec<pholix_store::model::KeepRecord>> {
        Some(
            self.0
                .as_ref()?
                .keeps()
                .ok()?
                .into_iter()
                .filter(|record| record.kind == kind)
                .collect(),
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn keeps(&self, kind: i32) -> Option<Vec<pholix_store::model::KeepRecord>> {
        let mut records: Vec<_> = web_records::<pholix_store::model::KeepRecord>(WEB_KEEPS_KEY)
            .into_iter()
            .filter(|record| record.kind == kind)
            .collect();
        records.sort_by_key(|record| std::cmp::Reverse(record.create_time));
        Some(records)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn is_favorite(&self, key: &str) -> bool {
        self.0
            .as_ref()
            .is_some_and(|database| database.keep(key).ok().flatten().is_some())
    }

    #[cfg(target_arch = "wasm32")]
    fn is_favorite(&self, key: &str) -> bool {
        web_records::<pholix_store::model::KeepRecord>(WEB_KEEPS_KEY)
            .iter()
            .any(|record| record.key == key)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn set_favorite(&self, record: &pholix_store::model::KeepRecord) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.save_keep(record);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn set_favorite(&self, record: &pholix_store::model::KeepRecord) {
        let mut records = web_records::<pholix_store::model::KeepRecord>(WEB_KEEPS_KEY);
        records.retain(|item| item.key != record.key);
        records.push(record.clone());
        web_store_records(WEB_KEEPS_KEY, &records);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn clear_favorite(&self, key: &str) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.delete_keep(key);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn clear_favorite(&self, key: &str) {
        self.delete_keep(key);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn delete_history(&self, key: &str) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.delete_history(0, key);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn delete_history(&self, key: &str) {
        let mut records = web_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY);
        records.retain(|record| !(record.cid == 0 && record.key == key));
        web_store_records(WEB_HISTORY_KEY, &records);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn delete_keep(&self, key: &str) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.delete_keep(key);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn delete_keep(&self, key: &str) {
        let mut records = web_records::<pholix_store::model::KeepRecord>(WEB_KEEPS_KEY);
        records.retain(|record| record.key != key);
        web_store_records(WEB_KEEPS_KEY, &records);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn clear_history(&self) {
        let Some(database) = self.0.as_ref() else {
            return;
        };
        let _ = database.clear_history();
    }

    #[cfg(target_arch = "wasm32")]
    fn clear_history(&self) {
        web_store_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY, &[]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn clear_favorites(&self) {
        let Some(database) = self.0.as_ref() else {
            return;
        };
        let _ = database.clear_keeps();
    }

    #[cfg(target_arch = "wasm32")]
    fn clear_favorites(&self) {
        web_store_records::<pholix_store::model::KeepRecord>(WEB_KEEPS_KEY, &[]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn sync_history(&self, records: &[pholix_store::model::HistoryRecord], force: bool) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.sync_history(records, force);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn sync_keeps(&self, records: &[pholix_store::model::KeepRecord], force: bool) {
        if let Some(database) = self.0.as_ref() {
            let _ = database.sync_keeps(records, force);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save(&self, record: &pholix_store::model::HistoryRecord) {
        if let Some(database) = &self.0 {
            let _ = database.save_history(record);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn save(&self, record: &pholix_store::model::HistoryRecord) {
        let mut records = web_records::<pholix_store::model::HistoryRecord>(WEB_HISTORY_KEY);
        records.retain(|item| item.key != record.key);
        records.push(record.clone());
        web_store_records(WEB_HISTORY_KEY, &records);
    }
}

/// Web 历史与收藏：`localStorage` 里的 JSON 数组，语义对齐 SQLite 表。
#[cfg(target_arch = "wasm32")]
const WEB_HISTORY_KEY: &str = "pholix.history";
#[cfg(target_arch = "wasm32")]
const WEB_KEEPS_KEY: &str = "pholix.keeps";

#[cfg(target_arch = "wasm32")]
fn web_records<T: serde::de::DeserializeOwned>(key: &str) -> Vec<T> {
    web_storage()
        .and_then(|storage| storage.get_item(key).ok().flatten())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
fn web_store_records<T: serde::Serialize>(key: &str, records: &[T]) {
    let Some(storage) = web_storage() else {
        return;
    };
    if let Ok(text) = serde_json::to_string(records) {
        let _ = storage.set_item(key, &text);
    }
}

/// 压缩包字幕：站点给的是 zip（SubDL/SubSource），需下载后解压。
fn is_zip_track(sub: &pholix_core::model::Sub) -> bool {
    sub.name.to_ascii_lowercase().ends_with(".zip")
        || sub.url.to_ascii_lowercase().ends_with(".zip")
}

/// 每次安装只生成一次的 DLNA UDN；缺 `uuid:` 前缀。
#[cfg(not(target_arch = "wasm32"))]
fn new_renderer_uuid() -> String {
    use std::hash::{BuildHasher, Hasher};

    let mut first = std::collections::hash_map::RandomState::new().build_hasher();
    first.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |value| value.as_nanos()),
    );
    first.write_u32(std::process::id());
    let seed = first.finish();
    let mut second = std::collections::hash_map::RandomState::new().build_hasher();
    second.write_u64(seed);
    format!("uuid:{seed:016x}-{:016x}", second.finish())
}

/// TV 遥控 `/remote` 的播放会话 key：每次起播生成 32 位小写十六进制。
#[cfg(not(target_arch = "wasm32"))]
fn new_media_key() -> String {
    use std::hash::{BuildHasher, Hasher};

    let mut first = std::collections::hash_map::RandomState::new().build_hasher();
    first.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |value| value.as_nanos()),
    );
    first.write_u32(std::process::id());
    let seed = first.finish();
    let mut second = std::collections::hash_map::RandomState::new().build_hasher();
    second.write_u64(seed);
    format!("{seed:016x}{:016x}", second.finish())
}

/// 毫秒时间戳；历史表与 TV 一致用 Unix 毫秒。
/// TV `Constant.HISTORY_TIME`：历史页只展示最近 60 天。
const HISTORY_RETENTION_MS: i64 = 60 * 24 * 60 * 60 * 1000;

/// wasm 没有系统时钟（`std::time::SystemTime` 直接 panic），改读浏览器 `Date`。
fn now_millis() -> i64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as i64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |value| {
                i64::try_from(value.as_millis()).unwrap_or(i64::MAX)
            })
    }
}

/// 数据库候选：显式环境变量，再用户数据目录，最后当前目录。
#[cfg(not(target_arch = "wasm32"))]
fn history_path() -> Option<std::path::PathBuf> {
    let mut paths = Vec::new();
    if let Ok(path) = std::env::var("PHOLIX_DB")
        && !path.trim().is_empty()
    {
        paths.push(std::path::PathBuf::from(path));
    }
    if let Ok(home) = std::env::var("HOME") {
        paths.push(
            std::path::PathBuf::from(home)
                .join(".local/share/pholix")
                .join("pholix.db"),
        );
    }
    paths.push(std::path::PathBuf::from(
        "/data/user/0/dev.pholix.app/files/pholix.db",
    ));
    paths.push(std::path::PathBuf::from("pholix.db"));
    paths.into_iter().find(|path| {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        pholix_store::Database::open(path).is_ok()
    })
}

impl fmt::Debug for Wake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Wake")
    }
}

/// Depot 配置列表：选中后下载并解析成 `VodConfig`。
#[derive(Debug, Default)]
struct DepotState {
    entries: Vec<Depot>,
    cursor: usize,
    pending: Option<Receiver<Result<ConfigDocument, String>>>,
    error: Option<String>,
}

impl DepotState {
    fn new(entries: Vec<Depot>) -> Self {
        Self {
            entries,
            ..Self::default()
        }
    }

    fn move_down(&mut self) -> bool {
        if self.cursor + 1 < self.entries.len() {
            self.cursor += 1;
            true
        } else {
            false
        }
    }

    fn move_up(&mut self) -> bool {
        if self.cursor > 0 {
            self.cursor -= 1;
            true
        } else {
            false
        }
    }

    fn select(&mut self, index: usize) -> bool {
        if index < self.entries.len() {
            self.cursor = index;
            true
        } else {
            false
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn selected(&self) -> Option<&Depot> {
        self.entries.get(self.cursor)
    }
}

/// 封面目标：详情页与三种列表。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoverSlot {
    Detail,
    List(usize),
    Live(usize),
    History(usize),
    Favorite(usize),
    /// 首页壁纸，不随页面切换丢弃。
    Wall,
    /// 首页配置标志，不随页面切换丢弃。
    Logo,
}

#[derive(Debug)]
struct CoverJob {
    slot: CoverSlot,
    url: String,
    headers: std::collections::BTreeMap<String, String>,
}

/// 下载代次 + 目标 + 字节接收端；代次不匹配说明结果已过期。
type CoverPending = (u64, CoverSlot, Receiver<Result<Vec<u8>, String>>);

/// 已解析并解码首帧的下一集；换集时直接接管，避免再次请求与冷启动解码。
#[derive(Debug)]
pub(crate) struct PreloadedVod {
    episode_url: String,
    flag: String,
    source: String,
    header: std::collections::BTreeMap<String, String>,
    /// type 4 站点的 `playerContent` 载荷；直链为空。
    result: Option<Box<VodResult>>,
    clip: Player,
}

/// 预取结果能否接管播放：目标必须是请求的这一集，且解码没有失败。
///
/// 失败的预取必须丢弃并回退到正常请求，这样播放器才能走重试/换线路。
fn accepts_preload(target: &PreloadedVod, episode_url: &str, flag: &str) -> bool {
    preload_matches(target, episode_url, flag)
        && !matches!(target.clip.state(), rune::PlayerState::Failed(_))
}

/// 预取结果是否就是请求的这一集（地址与线路都一致），不考虑解码状态。
fn preload_matches(target: &PreloadedVod, episode_url: &str, flag: &str) -> bool {
    target.episode_url == episode_url && target.flag == flag
}

/// 正在向 type 4 站点解析下一集；代次变化后结果丢弃。
#[derive(Debug)]
struct PreloadJob {
    epoch: u64,
    episode_url: String,
    flag: String,
    rx: Receiver<Loaded>,
}

/// 自动换源：搜索其他站，再拉详情并接续播放。
#[derive(Debug)]
pub(crate) enum FallbackStage {
    Search(Receiver<Loaded>),
    Detail {
        site: Box<Site>,
        /// 失败前的剧集名；新源按名字优先接同一集。
        episode: String,
        /// 发起换源时的历史键；用户手动换片后丢弃结果。
        from_key: String,
        rx: Receiver<Loaded>,
    },
}

/// 根状态：路由、各 feature 状态与自检播放器。
#[derive(Debug)]
pub struct AppState {
    screen: Screen,
    home: HomeState,
    home_menu: Option<usize>,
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
        target_os = "ios"
    ))]
    web_parse_probe: Option<(String, String)>,
    /// 配置 `flags`：这些线路的播放地址必须再走解析服务。
    config_flags: Vec<String>,
    /// 配置 `danmaku`：弹幕库搜索地址模板，设置页填写优先。
    config_danmaku: String,
    browse: BrowseState,
    list: Option<ListState>,
    detail: Option<DetailState>,
    picker: Option<PickerKind>,
    /// 递增后旧封面结果全部丢弃，避免换页后把图贴到新列表的同一下标。
    cover_epoch: u64,
    cover_queue: std::collections::VecDeque<CoverJob>,
    cover_pending: Option<CoverPending>,
    live: Option<LiveState>,
    /// 直播配置里的全部源；单源时长度为 1。
    live_sources: Vec<pholix_live::model::Live>,
    live_source: usize,
    current_site: Option<Site>,
    current_category: Option<Category>,
    pending: Option<Receiver<Loaded>>,
    list_page: u32,
    list_pages: i64,
    list_append: bool,
    taps: pholix_ui::Taps,
    error: Option<String>,
    /// 供网页遥控 `/log/info` 查看的最近日志；越旧越靠前，最多 [`LOG_CAPACITY`] 条。
    logs: std::collections::VecDeque<String>,
    player_title: String,
    /// 播放页「音效」面板（仅自解码 PCM 播放时可用）。
    audio_effect: pholix_feature_settings::audio::AudioEffectPanel,
    /// Episode name when it differs from the film title.
    player_artist: String,
    /// Episode label used as the subtitle season/episode input.
    player_episode_label: String,
    /// Current poster for the web remote; empty when unknown.
    player_artwork: String,
    player_from_live: bool,
    /// 需要外部应用接管的播放地址（`thunder://` 解码失败、`magnet:`、`tvbus://`）。
    pending_external_play: Option<String>,
    /// TV 遥控协议 `/remote` 的播放会话 key（32 位小写十六进制）；每次起播换新。
    #[cfg(not(target_arch = "wasm32"))]
    media_key: String,
    epg: Vec<pholix_live::epg::EpgChannel>,
    epg_state: Option<EpgState>,
    epg_pending: Option<Receiver<Vec<pholix_live::epg::EpgChannel>>>,
    epg_tick: f64,
    player_back: Screen,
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
    /// 弹幕库自动搜索（TV `DanmakuApi.search`）。
    danmaku_search: Option<Receiver<Result<Vec<pholix_danmaku::search::ApiItem>, String>>>,
    /// 发起搜索时的 `history_key + episode_url`；切集后丢弃旧结果。
    danmaku_search_key: Option<(String, String)>,
    /// 播放页手动弹幕搜索页（TV `DanmakuSearchDialog`）。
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
    /// 选集倒序（TV `History.revSort`）；详情剧集已按此顺序排列。
    rev_sort: bool,
    /// 倒序播放（TV `History.revPlay`）：下一集/预取方向反转。
    rev_play: bool,
    /// 当前直播频道使用的线路下标（TV `Channel.index`）。
    live_line: usize,
    /// 播放载荷 `position`（毫秒）；与历史/片头取大后起播。
    result_position_ms: i64,
    playback_failed: bool,
    /// 单集循环：播完自动从头重播，不再自动下一集。
    repeat_one: bool,
    /// 当前自动换源阶段；为空表示没有在搜索/拉详情。
    fallback_stage: Option<FallbackStage>,
    /// 自动换源搜索结果（已过滤），按顺序尝试。
    fallback_hits: Vec<catalog::SearchHit>,
    /// 已尝试过的 `站点键 + 影片 id`。
    fallback_failed: std::collections::BTreeSet<String>,
    /// 自动换源要接续的播放位置（毫秒）；换源成功起播时消费。
    fallback_resume_ms: i64,
    /// 触发搜索的片名；换片名时清空失败集合。
    fallback_keyword: String,
    /// 失败前的剧集名；所有候选源都按它接同一集。
    fallback_episode: String,
    tick: f64,
    wake: Wake,
    media: Option<Player>,
    /// 累计播放 15 秒后预取下一集。
    preloader: pholix_playback::preload::Preloader,
    preload_epoch: u64,
    preload_target: Option<PreloadedVod>,
    preload_job: Option<PreloadJob>,
    history_db: LocalDb,
    history_state: Option<HistoryState>,
    favorites_state: Option<FavoritesState>,
    search: Option<SearchState>,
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
    web_back: Screen,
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
    /// 从哪个页面进入更新页。
    update_back: Screen,
}

/// 投屏候选设备。
#[derive(Debug, Clone)]
struct CastDevice {
    name: String,
    av_control: String,
    rendering_control: Option<String>,
}

/// 投屏页后台线程的消息。
#[derive(Debug)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
enum CastMsg {
    Devices(Vec<CastDevice>),
    Started(CastDevice),
    Volume(u8),
    /// 远端 `GetPositionInfo`：已播放秒与总时长秒。
    Position {
        position: u64,
        duration: u64,
    },
    Status(String),
}

/// 插件 `openWeb` 打开的登录页；当前平台没有内嵌 WebView，只提供外部浏览器入口。
#[derive(Debug, Clone)]
struct WebState {
    url: String,
}

/// 正在运行的 DLNA 接收端及其命令观察状态。
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct DlnaReceive {
    host: pholix_dlna::host::Host,
    uri: String,
}

/// 投屏页状态。
#[derive(Debug, Default)]
struct CastState {
    devices: Vec<CastDevice>,
    cursor: pholix_ui::ListCursor,
    status: String,
    searching: bool,
    active: Option<CastDevice>,
    volume: u8,
    muted: bool,
    volume_before_mute: u8,
    position: u64,
    duration: u64,
}

impl CastState {
    fn selection_key(&self) -> Option<String> {
        self.cursor.selected().map(|index| format!("cast-{index}"))
    }

    fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    fn apply(&mut self, msg: CastMsg) {
        match msg {
            CastMsg::Devices(devices) => {
                self.searching = false;
                self.status = if devices.is_empty() {
                    pholix_ui::t!("cast.no_devices").to_owned()
                } else {
                    pholix_ui::tf!("cast.found_devices", ("count", &devices.len()))
                };
                self.cursor.reset(devices.len());
                self.devices = devices;
            }
            CastMsg::Started(device) => {
                self.searching = false;
                self.status = pholix_ui::tf!("cast.casting_to", ("name", &device.name));
                self.active = Some(device);
            }
            CastMsg::Volume(volume) => {
                self.volume = volume;
            }
            CastMsg::Position { position, duration } => {
                self.position = position;
                self.duration = duration;
            }
            CastMsg::Status(status) => {
                self.searching = false;
                self.status = status;
            }
        }
    }

    fn view(&self, theme: &pholix_ui::Theme) -> El {
        let dark = theme.is_dark();
        let t = tok::theme(dark);
        let mut body = col().key("cast").gap(6.0);
        for (index, device) in self.devices.iter().enumerate() {
            body = body.child(pholix_ui::tap_row(
                &device.name,
                self.cursor.selected() == Some(index),
                format!("cast-{index}"),
                theme,
                pholix_ui::Tap::Cast(index),
            ));
        }
        if let Some(active) = &self.active {
            let progress = if self.duration > 0 {
                pholix_ui::tf!(
                    "cast.remote_progress",
                    ("position", &format_seconds(self.position as i64)),
                    ("duration", &format_seconds(self.duration as i64))
                )
            } else {
                String::new()
            };
            let muted = if self.muted {
                pholix_ui::t!("cast.muted_suffix")
            } else {
                ""
            };
            body = body.child(
                text(pholix_ui::tf!(
                    "cast.active",
                    ("name", &active.name),
                    ("volume", &self.volume),
                    ("muted", &muted),
                    ("progress", &progress)
                ))
                .key("cast-active")
                .font(type_::LABEL)
                .color(t.text),
            );
            body = body.child(
                row()
                    .key("cast-controls")
                    .flex_wrap()
                    .gap(6.0)
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("cast.volume_down"),
                        "cast-volume-down".to_owned(),
                        theme,
                        pholix_ui::Tap::CastVolumeDown,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("cast.volume_up"),
                        "cast-volume-up".to_owned(),
                        theme,
                        pholix_ui::Tap::CastVolumeUp,
                    ))
                    .child(pholix_ui::tap_button(
                        if self.muted {
                            pholix_ui::t!("player.unmute")
                        } else {
                            pholix_ui::t!("player.mute")
                        },
                        "cast-mute".to_owned(),
                        theme,
                        pholix_ui::Tap::CastMute,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("cast.seek_back"),
                        "cast-seek-back".to_owned(),
                        theme,
                        pholix_ui::Tap::CastSeekBack,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("cast.seek_forward"),
                        "cast-seek-forward".to_owned(),
                        theme,
                        pholix_ui::Tap::CastSeekForward,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("cast.stop"),
                        "cast-stop".to_owned(),
                        theme,
                        pholix_ui::Tap::CastStop,
                    )),
            );
        }
        if !self.status.is_empty() {
            body = body.child(
                text(self.status.clone())
                    .key("cast-status")
                    .font(type_::LABEL)
                    .color(t.text_secondary),
            );
        }
        body = body.child(
            text(if self.searching {
                pholix_ui::t!("cast.searching")
            } else {
                pholix_ui::t!("cast.help")
            })
            .key("cast-help")
            .font(type_::LABEL)
            .color(t.text_secondary),
        );
        pholix_ui::page(pholix_ui::t!("cast.title"), theme, body)
    }
}

/// 插件对话框的输入类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DialogKind {
    Text,
    TextArea,
    Password,
    Number,
    Select,
    /// 多选：←→ 移动当前选项，Enter 勾选/取消；提交为字符串数组。
    MultiSelect,
}

/// 对话框里的一个输入项。
#[derive(Debug)]
struct DialogField {
    name: String,
    label: String,
    kind: DialogKind,
    edit: TextEdit,
    options: Vec<(String, String)>,
    /// `Select` 的当前值下标；`MultiSelect` 的当前高亮项。
    selected: usize,
    /// `MultiSelect` 的勾选状态，与 `options` 等长。
    checked: Vec<bool>,
    required: bool,
    /// 文本按码点、多选按项数；`0`/`usize::MAX` 表示不限。
    min: usize,
    max: usize,
    enabled: bool,
    /// 插件回调补丁写入的错误（TV `errors`）；空表示无错。
    error: Option<String>,
}

/// 补丁 `values` 解析后的新值。
enum DialogPatchValue {
    Text(String),
    Select(usize),
    Checked(Vec<bool>),
}

/// 对话框按钮。
#[derive(Debug, Clone)]
struct DialogButton {
    id: String,
    label: String,
    enabled: bool,
    /// 回调返回后是否关闭对话框（TV `button.close`，缺省 `true`）。
    close: bool,
    /// 点击前校验的输入项名单；`None` 表示全部启用输入项（TV 缺省）。
    validate: Option<Vec<String>>,
    /// 缺省「取消」按钮：直接以 `null` 结束，不校验也不回调（TV 负按钮）。
    dismiss: bool,
}

/// 回调式对话框的会话端。
struct DialogSessionState {
    commands: std::sync::mpsc::Sender<DialogCommand>,
    outcomes: std::sync::mpsc::Receiver<DialogOutcome>,
}

/// 对话框与插件线程的连接方式。
enum DialogLink {
    /// 无回调：提交后把结果直接发回插件线程（`None` 为取消）。
    Reply(std::sync::mpsc::Sender<Option<String>>),
    /// 回调式：按钮事件交给插件回调，补丁回写界面。
    Session(DialogSessionState),
}

/// `poll_session` 的进展。
enum DialogPoll {
    /// 没有新回执。
    Idle,
    /// 收到补丁并已应用，界面需要重绘。
    Updated,
    /// 对话框已关闭，恢复来源页面。
    Closed,
}

/// 插件 `host.dialog` 的界面状态；按钮提交后把 JSON 送回插件线程。
struct DialogState {
    title: String,
    message: String,
    /// 顶层的 base64 图片（TV `dialog.image`）；空表示不显示。
    image: Option<rune::Image>,
    /// 顶层的二维码内容（TV `dialog.qrcode`）；空表示不显示。
    qrcode: Option<rune::Image>,
    /// 二维码尺寸（TV `dialog.qrcodeSize`），补丁更新二维码时沿用。
    qrcode_size: u32,
    /// 消息是否附带「复制」按钮（TV `dialog.copyable`）。
    copyable: bool,
    fields: Vec<DialogField>,
    buttons: Vec<DialogButton>,
    cursor: usize,
    previous: Screen,
    cancelable: bool,
    error: Option<String>,
    /// `None` 表示对话框已结束（等待 UI 收起）。
    link: Option<DialogLink>,
    /// 正在等待插件回调的按钮下标（TV `action != null`）；期间禁用输入与按钮。
    action: Option<usize>,
}

/// TV `dialog.qrcodeSize`：整数 1..=220，缺省 220。
fn dialog_qr_size(object: &serde_json::Map<String, serde_json::Value>) -> Result<u32, String> {
    let Some(value) = object.get("qrcodeSize") else {
        return Ok(220);
    };
    let size = value
        .as_f64()
        .filter(|size| size.fract() == 0.0 && (1.0..=220.0).contains(size))
        .ok_or_else(|| pholix_ui::t!("dialog.err_qr_size").to_owned())?;
    Ok(size as u32)
}

/// 生成白底黑码位图；码位按 2x 像素渲染，避免高密度屏幕发虚。
fn qr_image(text: &str, size: u32) -> Result<rune::Image, String> {
    use qrcodegen::{QrCode, QrCodeEcc};
    let code = QrCode::encode_text(text, QrCodeEcc::Medium)
        .map_err(|_| pholix_ui::t!("dialog.err_qr_too_long").to_owned())?;
    let cache = rune::ImageCache::new(Arc::new(|| {}));
    const QUIET: u32 = 4;
    let modules = code.size() as u32 + QUIET * 2;
    let scale = (size * 2 / modules).max(1);
    let pixels = modules * scale;
    let mut rgba = vec![255_u8; (pixels * pixels * 4) as usize];
    for y in 0..code.size() as u32 {
        for x in 0..code.size() as u32 {
            if !code.get_module(x as i32, y as i32) {
                continue;
            }
            let start_x = (x + QUIET) * scale;
            let start_y = (y + QUIET) * scale;
            for py in start_y..start_y + scale {
                for px in start_x..start_x + scale {
                    let offset = ((py * pixels + px) * 4) as usize;
                    rgba[offset..offset + 4].copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
    }
    Ok(cache.rgba(pixels, pixels, rgba))
}

/// TV `dialog.image`：空串清空图片，否则必须是 base64 图片 data URI。
fn dialog_image(source: &str) -> Result<Option<rune::Image>, String> {
    if source.is_empty() {
        return Ok(None);
    }
    if !source.starts_with("data:image/") {
        return Err(pholix_ui::t!("dialog.err_image_uri").to_owned());
    }
    let bytes = decode_data_uri(source)
        .ok_or_else(|| pholix_ui::t!("dialog.err_image_decode").to_owned())?;
    Ok(Some(
        rune::ImageCache::new(Arc::new(|| {})).load(&bytes[..]),
    ))
}

/// 字段标题；停用时标注出来而不是隐藏。
fn dialog_field_label(field: &DialogField) -> String {
    if field.enabled {
        return field.label.clone();
    }
    pholix_ui::tf!("dialog.disabled", ("label", &field.label))
}

/// 多选项的一行文本：勾选位图 + 当前聚焦项的前缀。
fn dialog_multiselect_text(field: &DialogField) -> String {
    field
        .options
        .iter()
        .zip(&field.checked)
        .enumerate()
        .map(|(option, ((_, label), checked))| {
            let mark = if *checked { "☑" } else { "☐" };
            if option == field.selected {
                format!("▸{mark}{label}")
            } else {
                format!("{mark}{label}")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 字段的校验错误行；没有错误就原样返回。
fn dialog_field_error(body: El, field: &DialogField, index: usize, theme: &pholix_ui::Theme) -> El {
    let Some(error) = field.error.as_deref().filter(|error| !error.is_empty()) else {
        return body;
    };
    body.child(
        text(error.to_owned())
            .key(format!("dialog-field-error-{index}"))
            .font(type_::LABEL)
            .color(tok::theme(theme.is_dark()).indicator),
    )
}

/// 一个按钮行：执行中显示「处理中」，停用则标注。
fn dialog_button_row(
    dialog: &DialogState,
    index: usize,
    button: &DialogButton,
    theme: &pholix_ui::Theme,
) -> El {
    let label = if dialog.action == Some(index) {
        pholix_ui::t!("dialog.processing").to_owned()
    } else if button.enabled {
        button.label.clone()
    } else {
        pholix_ui::tf!("dialog.disabled", ("label", &button.label))
    };
    pholix_ui::tap_row(
        &label,
        dialog.cursor == dialog.fields.len() + index,
        format!("dialog-button-{index}"),
        theme,
        pholix_ui::Tap::DialogButton(index),
    )
}
/// 一个输入字段：名称唯一、类型合法、边界与初值可解析。
fn dialog_field(
    input: &serde_json::Value,
    names: &mut std::collections::BTreeSet<String>,
) -> Result<DialogField, String> {
    let item = input
        .as_object()
        .ok_or_else(|| pholix_ui::t!("dialog.err_field_object").to_owned())?;
    let name = item
        .get("name")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if name.is_empty() || !names.insert(name.clone()) {
        return Err(pholix_ui::t!("dialog.err_field_name").to_owned());
    }
    let label = item
        .get("label")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(&name)
        .to_owned();
    let kind = dialog_field_kind(item)?;
    let (min_key, max_key) = if kind == DialogKind::MultiSelect {
        ("minItems", "maxItems")
    } else {
        ("minLength", "maxLength")
    };
    let min = dialog_limit(item, min_key, 0)?;
    let max = dialog_limit(item, max_key, usize::MAX)?;
    if max < min {
        return Err(pholix_ui::tf!("dialog.err_field_bounds", ("name", &name)));
    }
    let options = dialog_field_options(item, kind, &name)?;
    let (selected, checked) = dialog_field_selection(item, kind, &options)?;
    let initial = item.get("value").cloned().unwrap_or_default();
    let initial = initial.as_str().unwrap_or_default();
    let edit = match kind {
        DialogKind::Password => TextEdit::new(initial).secure(),
        _ => TextEdit::new(initial),
    };
    Ok(DialogField {
        name,
        label,
        kind,
        edit,
        options,
        selected,
        checked,
        required: dialog_flag(item, "required", false)?,
        min,
        max,
        enabled: dialog_flag(item, "enabled", true)?,
        error: None,
    })
}

/// 字段类型；未知类型直接报错，不做降级猜测。
fn dialog_field_kind(
    item: &serde_json::Map<String, serde_json::Value>,
) -> Result<DialogKind, String> {
    let name = item
        .get("type")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("text");
    match name {
        "text" => Ok(DialogKind::Text),
        "textarea" => Ok(DialogKind::TextArea),
        "password" => Ok(DialogKind::Password),
        "number" | "phone" => Ok(DialogKind::Number),
        "select" => Ok(DialogKind::Select),
        "multiselect" => Ok(DialogKind::MultiSelect),
        other => Err(pholix_ui::tf!("dialog.err_field_kind", ("kind", &other))),
    }
}

/// `select`/`multiselect` 的可选值；其它类型没有选项。
fn dialog_field_options(
    item: &serde_json::Map<String, serde_json::Value>,
    kind: DialogKind,
    name: &str,
) -> Result<Vec<(String, String)>, String> {
    if !matches!(kind, DialogKind::Select | DialogKind::MultiSelect) {
        return Ok(Vec::new());
    }
    let items = item
        .get("options")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| pholix_ui::tf!("dialog.err_field_options_missing", ("name", &name)))?;
    if items.is_empty() {
        return Err(pholix_ui::t!("dialog.err_options_empty").to_owned());
    }
    let mut values = std::collections::BTreeSet::new();
    let mut options = Vec::with_capacity(items.len());
    for option in items {
        let value = option
            .get("value")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| pholix_ui::t!("dialog.err_option_value_missing").to_owned())?;
        if !values.insert(value) {
            return Err(pholix_ui::tf!(
                "dialog.err_option_value_duplicate",
                ("value", &value)
            ));
        }
        let label = option
            .get("label")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(value);
        if label.is_empty() {
            return Err(pholix_ui::t!("dialog.err_option_label_empty").to_owned());
        }
        options.push((value.to_owned(), label.to_owned()));
    }
    Ok(options)
}

/// 初值对应的选中项；多选返回勾选位图，单选返回下标。
fn dialog_field_selection(
    item: &serde_json::Map<String, serde_json::Value>,
    kind: DialogKind,
    options: &[(String, String)],
) -> Result<(usize, Vec<bool>), String> {
    let initial = item.get("value").cloned().unwrap_or_default();
    let checked = vec![false; options.len()];
    if kind == DialogKind::MultiSelect {
        return Ok((0, dialog_multiselect(&initial, options)?));
    }
    let initial = match &initial {
        serde_json::Value::Null => "",
        serde_json::Value::String(value) => value.as_str(),
        _ => return Err(pholix_ui::t!("dialog.err_value_string").to_owned()),
    };
    let index = options.iter().position(|(value, _)| value == initial);
    if index.is_none() && !initial.is_empty() && !options.is_empty() {
        return Err(pholix_ui::tf!(
            "dialog.err_unknown_option",
            ("value", &initial)
        ));
    }
    Ok((index.unwrap_or(0), checked))
}

/// 多选初值：必须是字符串数组，每项都对应已有选项且不重复。
fn dialog_multiselect(
    initial: &serde_json::Value,
    options: &[(String, String)],
) -> Result<Vec<bool>, String> {
    let mut checked = vec![false; options.len()];
    let values = match initial {
        serde_json::Value::Null => &[][..],
        serde_json::Value::Array(values) => values.as_slice(),
        _ => return Err(pholix_ui::t!("dialog.err_multiselect_array").to_owned()),
    };
    for value in values {
        let value = value
            .as_str()
            .ok_or_else(|| pholix_ui::t!("dialog.err_multiselect_array").to_owned())?;
        let index = options
            .iter()
            .position(|(option, _)| option == value)
            .ok_or_else(|| pholix_ui::tf!("dialog.err_unknown_value", ("value", &value)))?;
        if checked[index] {
            return Err(pholix_ui::tf!(
                "dialog.err_duplicate_value",
                ("value", &value)
            ));
        }
        checked[index] = true;
    }
    Ok(checked)
}

/// 一个按钮：id/label 必须非空且唯一，`close: false` 仅限回调对话框。
fn dialog_button(
    item: &serde_json::Value,
    callback: bool,
    names: &std::collections::BTreeSet<String>,
    ids: &mut std::collections::BTreeSet<String>,
) -> Result<DialogButton, String> {
    let item = item
        .as_object()
        .ok_or_else(|| pholix_ui::t!("dialog.err_button_object").to_owned())?;
    let id = item
        .get("id")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let label = item
        .get("label")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if id.is_empty() || label.is_empty() || !ids.insert(id.clone()) {
        return Err(pholix_ui::t!("dialog.err_button_id_label").to_owned());
    }
    let close = dialog_flag(item, "close", true)?;
    if !close && !callback {
        return Err(pholix_ui::t!("dialog.err_button_close").to_owned());
    }
    Ok(DialogButton {
        id,
        label,
        enabled: dialog_flag(item, "enabled", true)?,
        close,
        validate: dialog_validate(item, names)?,
        dismiss: false,
    })
}

/// 按钮的 `validate`：只允许引用已声明的字段名。
fn dialog_validate(
    item: &serde_json::Map<String, serde_json::Value>,
    names: &std::collections::BTreeSet<String>,
) -> Result<Option<Vec<String>>, String> {
    let Some(value) = item.get("validate") else {
        return Ok(None);
    };
    let entries = value
        .as_array()
        .ok_or_else(|| pholix_ui::t!("dialog.err_button_validate").to_owned())?;
    let mut list = Vec::with_capacity(entries.len());
    for entry in entries {
        let name = entry
            .as_str()
            .ok_or_else(|| pholix_ui::t!("dialog.err_button_validate").to_owned())?;
        if !names.contains(name) {
            return Err(pholix_ui::tf!(
                "dialog.err_button_validate_unknown",
                ("name", &name)
            ));
        }
        list.push(name.to_owned());
    }
    Ok(Some(list))
}

/// 缺省按钮：确定 + 取消（取消同时收起对话框）。
fn default_dialog_buttons() -> Vec<DialogButton> {
    vec![
        DialogButton {
            id: "ok".to_owned(),
            label: pholix_ui::t!("dialog.confirm").to_owned(),
            enabled: true,
            close: true,
            validate: None,
            dismiss: false,
        },
        DialogButton {
            id: "cancel".to_owned(),
            label: pholix_ui::t!("dialog.cancel").to_owned(),
            enabled: true,
            close: true,
            validate: None,
            dismiss: true,
        },
    ]
}

/// 对话框布尔字段：缺省取 `fallback`，非布尔值报错。
fn dialog_flag(
    object: &serde_json::Map<String, serde_json::Value>,
    name: &str,
    fallback: bool,
) -> Result<bool, String> {
    match object.get(name) {
        None | Some(serde_json::Value::Null) => Ok(fallback),
        Some(serde_json::Value::Bool(value)) => Ok(*value),
        Some(_) => Err(pholix_ui::tf!("dialog.err_flag", ("name", &name))),
    }
}

/// 对话框长度上限：缺省取 `fallback`，必须是 >= 0 的整数。
fn dialog_limit(
    object: &serde_json::Map<String, serde_json::Value>,
    name: &str,
    fallback: usize,
) -> Result<usize, String> {
    match object.get(name) {
        None => Ok(fallback),
        Some(value) => value
            .as_u64()
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| pholix_ui::tf!("dialog.err_limit", ("name", &name))),
    }
}

/// 插件线程发来的对话框请求；非回调对话框用 `reply` 回传结果，回调式对话框携带 `session`。
#[derive(Debug)]
struct DialogRequest {
    options: String,
    reply: Option<std::sync::mpsc::Sender<Option<String>>>,
    session: Option<DialogSession>,
}

/// 播放页拖动方向：一次手势只认一个轴。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragAxis {
    Seek,
    Volume,
}

impl Default for AppState {
    /// 启动时同步读取配置；读不到就显示空态，不阻塞首帧。
    fn default() -> Self {
        match load_config() {
            ConfigDocument::Vod(config) => {
                catalog::configure(&config);
                let mut home = HomeState::new(config.sites.clone());
                home.set_notice(&config.notice);
                let mut state = Self {
                    parses: config.parses.clone(),
                    config_flags: config.flags.clone(),
                    config_danmaku: config.danmaku.clone(),
                    ..Self::with_home(home)
                };
                state.remember_config(&config);
                state.queue_wall(&config.wallpaper);
                state.queue_logo(&config.logo);
                state
            }
            ConfigDocument::Depot(entries) => {
                let mut state = Self {
                    depot: Some(DepotState::new(entries)),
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
    let mut request = Player::request(source);
    for (name, value) in header {
        request = request.header(name.clone(), value.clone());
    }
    request.video()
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

/// DLNA 渲染器的一次只读快照。
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct CastSnapshot {
    uri: String,
    transport: pholix_dlna::renderer::TransportState,
    position: u64,
    duration: u64,
    volume: u8,
    muted: bool,
}

/// 锁住渲染器并取走一份状态；调用方随后可再锁一次回写。
#[cfg(not(target_arch = "wasm32"))]
fn read_cast_snapshot(
    renderer: &std::sync::Arc<std::sync::Mutex<pholix_dlna::renderer::Renderer>>,
) -> CastSnapshot {
    let renderer = renderer
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    CastSnapshot {
        uri: renderer.uri().to_owned(),
        transport: renderer.transport(),
        position: renderer.position(),
        duration: renderer.duration(),
        volume: renderer.volume(),
        muted: renderer.muted(),
    }
}

/// 远端播放态变化时让本机跟随；本机已在此状态则不动。
#[cfg(not(target_arch = "wasm32"))]
fn mirror_play_state(clip: &Player, transport: pholix_dlna::renderer::TransportState) -> bool {
    use pholix_dlna::renderer::TransportState;
    match transport {
        TransportState::Playing if !clip.is_playing() => {
            clip.play();
            true
        }
        TransportState::Paused | TransportState::Stopped if clip.is_playing() => {
            clip.pause();
            true
        }
        _ => false,
    }
}

/// 本机播放态折算成要推给远端的传输状态。
#[cfg(not(target_arch = "wasm32"))]
fn cast_transport_state(
    clip: &Player,
    transport: pholix_dlna::renderer::TransportState,
) -> pholix_dlna::renderer::TransportState {
    use pholix_dlna::renderer::TransportState;
    if clip.is_playing()
        || (transport == TransportState::Playing && clip.state() == rune::PlayerState::Loading)
    {
        TransportState::Playing
    } else if clip.state() == rune::PlayerState::Ended || transport == TransportState::Stopped {
        TransportState::Stopped
    } else {
        TransportState::Paused
    }
}

/// 状态对应的回写命令。
#[cfg(not(target_arch = "wasm32"))]
fn cast_transport_command(
    next: pholix_dlna::renderer::TransportState,
) -> pholix_dlna::renderer::Command {
    use pholix_dlna::renderer::{Command, TransportState};
    match next {
        TransportState::Playing => Command::Play,
        TransportState::Stopped | TransportState::NoMedia => Command::Stop,
        TransportState::Paused => Command::Pause,
    }
}

/// 配置候选：`PHOLIX_CONFIG` 优先，其次工作目录、共享存储与临时目录。
fn config_candidates() -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    if let Ok(path) = std::env::var("PHOLIX_CONFIG")
        && !path.trim().is_empty()
    {
        paths.push(path.into());
    }
    paths.push(std::path::PathBuf::from("config.json"));
    // iOS 沙盒：Home 目录在应用容器内，可写且随应用保留。
    if let Ok(home) = std::env::var("HOME") {
        let home = std::path::PathBuf::from(home);
        paths.push(home.join("Documents/config.json"));
        paths.push(home.join("Library/Application Support/config.json"));
    }
    // Android 模拟器/真机冒烟：包内 cwd 不可写，允许从共享存储或临时目录读取。
    paths.push(std::path::PathBuf::from(
        "/data/user/0/dev.pholix.app/files/config.json",
    ));
    paths.push(std::path::PathBuf::from(
        "/sdcard/Android/data/dev.pholix.app/files/config.json",
    ));
    paths.push(std::path::PathBuf::from("/sdcard/config.json"));
    paths.push(std::path::PathBuf::from(
        "/data/local/tmp/pholix-config.json",
    ));
    paths
}

/// 下载/读取子配置并解析；支持 http(s) 与本地路径。
fn fetch_config(url: &str) -> Result<ConfigDocument, String> {
    let text = if url.starts_with("http://") || url.starts_with("https://") {
        catalog::fetch_text(url)
            .ok_or_else(|| pholix_ui::tf!("config.download_failed", ("url", &url)))?
    } else {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = url.strip_prefix("file://").unwrap_or(url);
            std::fs::read_to_string(path)
                .map_err(|error| pholix_ui::tf!("config.read_failed", ("error", &error)))?
        }
        #[cfg(target_arch = "wasm32")]
        {
            return Err(pholix_ui::t!("config.web_local_unsupported").to_owned());
        }
    };
    parse_json(&text).map_err(|error| error.to_string())
}

/// 从 `Config` 表挑出与当前地址匹配的最新记录；地址为空或不是 http(s) 时不复用。
#[cfg(not(target_arch = "wasm32"))]
fn cached_config(records: &[pholix_store::model::ConfigRecord], url: &str) -> Option<VodConfig> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return None;
    }
    records
        .iter()
        .filter(|record| record.url.as_deref() == Some(url))
        .max_by_key(|record| record.time)
        .and_then(|record| record.json.as_deref())
        .and_then(|json| serde_json::from_str::<VodConfig>(json).ok())
}

/// `PHOLIX_CONFIG` 直接给 http(s) 地址时，当成只有一个候选的 Depot，交给选择页下载。
fn remote_depot(value: &str) -> Option<Depot> {
    let url = value.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return None;
    }
    Some(Depot {
        name: pholix_ui::t!("config.remote_name").to_owned(),
        url: url.to_owned(),
    })
}

/// 读本地配置；HTTP(S) 已在 `remote_depot` 处理。
fn read_config_file(value: &str) -> Option<String> {
    let path = value.strip_prefix("file://").unwrap_or(value);
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::read_to_string(path).ok()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = path;
        None
    }
}

fn load_config() -> ConfigDocument {
    let prefs = load_settings();
    if !prefs.user_agent.trim().is_empty() {
        apply_user_agent(&prefs.user_agent);
    }
    load_config_preferring(&prefs.config_url)
}

/// 按给定地址优先加载配置；`PHOLIX_CONFIG` 仍然最优先。
fn load_config_preferring(config_url: &str) -> ConfigDocument {
    #[cfg(target_arch = "wasm32")]
    if let Some(url) = web_config_url() {
        return fetch_config(&url).unwrap_or_else(|_| {
            ConfigDocument::Depot(vec![Depot {
                name: pholix_ui::t!("config.url_name").to_owned(),
                url,
            }])
        });
    }
    if let Ok(value) = std::env::var("PHOLIX_CONFIG")
        && let Some(depot) = remote_depot(&value)
    {
        return ConfigDocument::Depot(vec![depot]);
    }
    let url = config_url.trim();
    if !url.is_empty() {
        if let Some(depot) = remote_depot(url) {
            return ConfigDocument::Depot(vec![depot]);
        }
        if let Some(text) = read_config_file(url) {
            return parse_json(&text).unwrap_or_else(|_| ConfigDocument::Vod(Box::default()));
        }
    }
    let Some(text) = config_candidates()
        .into_iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
    else {
        return ConfigDocument::Vod(Box::default());
    };
    parse_json(&text).unwrap_or_else(|_| ConfigDocument::Vod(Box::default()))
}

/// 浏览器地址栏里的查询参数；其它平台没有地址栏。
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

/// ChatGPT 账号存储键（Web）。
#[cfg(target_arch = "wasm32")]
const WEB_CHATGPT_KEY: &str = "pholix.chatgpt";

/// ChatGPT 账号线程事件。
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) enum ChatGptEvent {
    /// 打开浏览器完成授权。
    Url(String),
    /// 登录结束：带回最新账号状态与结果。
    Done {
        account: pholix_subtitle::translate::chatgpt::AccountState,
        result: Result<(), String>,
    },
    /// 退出登录后吊销刷新令牌的结果。
    Revoked(bool),
}

/// 当前账号显示名；未登录返回 `None`。
fn chatgpt_active_label(
    state: &pholix_subtitle::translate::chatgpt::AccountState,
) -> Option<String> {
    let (client_id, _) = state.active()?;
    state
        .profiles()
        .into_iter()
        .find(|profile| profile.client_id == client_id)
        .map(|profile| profile.label)
        .or_else(|| Some(client_id.to_owned()))
}

/// 已保存账号列表（`client_id`、显示名）。
fn chatgpt_profile_pairs(
    state: &pholix_subtitle::translate::chatgpt::AccountState,
) -> Vec<(String, String)> {
    state
        .profiles()
        .into_iter()
        .map(|profile| (profile.client_id, profile.label))
        .collect()
}

/// 随机字节（OS 随机种子的 `RandomState` 哈希链）。
fn random_bytes(len: usize) -> Vec<u8> {
    use std::hash::{BuildHasher, Hasher};

    let mut out = Vec::with_capacity(len);
    let mut seed = u64::try_from(now_millis()).unwrap_or(0);
    while out.len() < len {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u64(seed);
        #[cfg(not(target_arch = "wasm32"))]
        hasher.write_u32(std::process::id());
        seed = hasher.finish();
        out.extend_from_slice(&seed.to_be_bytes());
    }
    out.truncate(len);
    out
}

/// base64url（无填充）随机串（PKCE 验证码 / OAuth state、nonce）。
#[cfg(not(target_arch = "wasm32"))]
fn random_token(len: usize) -> String {
    use base64::Engine as _;

    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes(len))
}

/// ChatGPT 账号的 host_id（`urn:uuid:` + 随机 UUID v4）。
fn new_chatgpt_host_id() -> String {
    let mut bytes = random_bytes(16);
    if let Some(first) = bytes.first_mut() {
        *first = (*first & 0x0f) | 0x40;
    }
    if let Some(sixth) = bytes.get_mut(6) {
        *sixth = (*sixth & 0x3f) | 0x80;
    }
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// 启动 ChatGPT 登录线程：本地回调监听 → 浏览器授权 → 换令牌 → 校验 ID token。
#[cfg(not(target_arch = "wasm32"))]
fn spawn_chatgpt_sign_in(
    account: pholix_subtitle::translate::chatgpt::AccountState,
    client_id: Option<String>,
    consent: bool,
    tx: mpsc::Sender<ChatGptEvent>,
) -> Arc<AtomicBool> {
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    std::thread::spawn(move || {
        let (account, result) =
            run_chatgpt_sign_in(&account, client_id.as_deref(), consent, &tx, &flag);
        let _ = tx.send(ChatGptEvent::Done { account, result });
    });
    cancel
}

#[cfg(not(target_arch = "wasm32"))]
fn run_chatgpt_sign_in(
    account: &pholix_subtitle::translate::chatgpt::AccountState,
    client_id: Option<&str>,
    consent: bool,
    tx: &mpsc::Sender<ChatGptEvent>,
    cancel: &AtomicBool,
) -> (
    pholix_subtitle::translate::chatgpt::AccountState,
    Result<(), String>,
) {
    match sign_in_flow(account, client_id, consent, tx, cancel) {
        Ok(signed_in) => signed_in,
        Err(error) => (account.clone(), Err(error)),
    }
}

/// OAuth 回调流程；任一步失败都整体回滚到原账号。
#[cfg(not(target_arch = "wasm32"))]
fn sign_in_flow(
    account: &pholix_subtitle::translate::chatgpt::AccountState,
    client_id: Option<&str>,
    consent: bool,
    tx: &mpsc::Sender<ChatGptEvent>,
    cancel: &AtomicBool,
) -> Result<
    (
        pholix_subtitle::translate::chatgpt::AccountState,
        Result<(), String>,
    ),
    String,
> {
    use pholix_subtitle::translate::chatgpt;

    let (listener, port) = bind_callback_listener()?;
    let redirect_uri = format!("http://127.0.0.1:{port}/auth/callback");
    let state = random_token(32);
    let nonce = random_token(32);
    let verifier = random_token(32);
    let url = chatgpt::authorize_url(
        &account.host_id,
        client_id,
        consent,
        &redirect_uri,
        &state,
        &nonce,
        &verifier,
    );
    let _ = tx.send(ChatGptEvent::Url(url));
    let code = wait_for_callback(&listener, &redirect_uri, &state, client_id, cancel)?;
    let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| error.to_string())?;
    let form = chatgpt::code_form(&code.client_id, &code.code, &verifier, &redirect_uri);
    let (status, token_body) = chatgpt_http(
        &client,
        &chatgpt::oauth_url("token"),
        Some((&form, "application/x-www-form-urlencoded")),
    )?;
    ensure_oauth_ok(status, &token_body)?;
    let (keys_status, jwks) = chatgpt_http(&client, &chatgpt::jwks_url(), None)?;
    if !(200..300).contains(&keys_status) {
        return Err(pholix_ui::tf!(
            "chatgpt.keys_failed",
            ("status", &keys_status)
        ));
    }
    let id_token = chatgpt::id_token(&token_body).map_err(|error| error.to_string())?;
    let now_ms = u64::try_from(now_millis()).unwrap_or(0);
    let identity = chatgpt::verify_id_token(&id_token, &jwks, &code.client_id, &nonce, now_ms)
        .map_err(|error| error.to_string())?;
    let grant = chatgpt::parse_token_response(&token_body, &id_token, now_ms)
        .map_err(|error| error.to_string())?;
    let (token, result) = match grant {
        chatgpt::TokenGrant::Granted(token) => (Some(token), Ok(())),
        chatgpt::TokenGrant::PermissionMissing => {
            (None, Err(pholix_ui::t!("chatgpt.no_permission").to_owned()))
        }
    };
    let mut next = account.clone();
    next.complete_sign_in(&code.client_id, &identity, token)
        .map_err(|error| error.to_string())?;
    Ok((next, result))
}

/// 本机回调端口：失败时统一报「监听失败」。
#[cfg(not(target_arch = "wasm32"))]
fn bind_callback_listener() -> Result<(std::net::TcpListener, u16), String> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| pholix_ui::tf!("chatgpt.listen_failed", ("error", &error)))?;
    let port = listener
        .local_addr()
        .map_err(|error| pholix_ui::tf!("chatgpt.listen_failed", ("error", &error)))?
        .port();
    Ok((listener, port))
}

/// 换 token 的响应必须是 2xx；否则按 OAuth 错误码还原失败原因。
#[cfg(not(target_arch = "wasm32"))]
fn ensure_oauth_ok(status: u16, body: &str) -> Result<(), String> {
    use pholix_subtitle::translate::chatgpt;
    if (200..300).contains(&status) {
        return Ok(());
    }
    Err(chatgpt::AuthError::OAuth {
        status,
        code: chatgpt::oauth_error_code(body),
    }
    .to_string())
}

#[cfg(not(target_arch = "wasm32"))]
fn wait_for_callback(
    listener: &std::net::TcpListener,
    redirect_uri: &str,
    expected_state: &str,
    client_id: Option<&str>,
    cancel: &AtomicBool,
) -> Result<pholix_subtitle::translate::chatgpt::CallbackCode, String> {
    use pholix_subtitle::translate::chatgpt::{self, CallbackError};

    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(pholix_ui::t!("chatgpt.cancelled").to_owned());
        }
        if std::time::Instant::now() >= deadline {
            return Err(pholix_ui::t!("chatgpt.timeout").to_owned());
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let line = read_callback_line(&mut stream);
                let outcome = line.map(|line| {
                    chatgpt::parse_callback(&line, redirect_uri, expected_state, client_id)
                });
                match outcome {
                    Some(Ok(Some(code))) => {
                        respond_callback(&mut stream, true);
                        return Ok(code);
                    }
                    Some(Ok(None)) => respond_callback(&mut stream, false),
                    Some(Err(CallbackError::Denied)) => {
                        respond_callback(&mut stream, false);
                        return Err(pholix_ui::t!("chatgpt.denied").to_owned());
                    }
                    Some(Err(CallbackError::Invalid)) => {
                        respond_callback(&mut stream, false);
                        return Err(pholix_ui::t!("chatgpt.invalid_callback").to_owned());
                    }
                    None => respond_callback(&mut stream, false),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(error) => return Err(pholix_ui::tf!("chatgpt.listen_failed", ("error", &error))),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_callback_line(stream: &mut std::net::TcpStream) -> Option<String> {
    use std::io::{BufRead, Read};

    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(2500)));
    let mut reader = std::io::BufReader::new((&mut *stream).take(16384));
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    Some(line.trim_end_matches(['\r', '\n']).to_owned())
}

#[cfg(not(target_arch = "wasm32"))]
fn respond_callback(stream: &mut std::net::TcpStream, accepted: bool) {
    use std::io::Write;

    let body = if accepted {
        "Continue in the app. You can close this page."
    } else {
        "This sign-in request was not accepted. Return to the app."
    };
    let status = if accepted {
        "200 OK"
    } else {
        "400 Bad Request"
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

#[cfg(not(target_arch = "wasm32"))]
fn chatgpt_http(
    client: &pholix_net::http::HttpClient,
    url: &str,
    form: Option<(&str, &str)>,
) -> Result<(u16, String), String> {
    let mut options = pholix_net::options::RequestOptions {
        method: if form.is_some() { "POST" } else { "GET" }.to_owned(),
        timeout_ms: 15_000,
        redirect: false,
        ..pholix_net::options::RequestOptions::default()
    };
    if let Some((body, content_type)) = form {
        options
            .headers
            .insert("content-type".to_owned(), content_type.to_owned());
        options.body = Some(body.to_owned());
    }
    let response = client
        .execute(&pholix_net::http::Request {
            url: url.to_owned(),
            options,
        })
        .map_err(|error| error.to_string())?;
    Ok((response.status, response.text()))
}

#[cfg(not(target_arch = "wasm32"))]
fn revoke_chatgpt_token(client_id: &str, refresh: &str) -> bool {
    let Ok(client) = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
    else {
        return false;
    };
    let form = pholix_subtitle::translate::chatgpt::revoke_form(client_id, refresh);
    let url = pholix_subtitle::translate::chatgpt::oauth_url("revoke");
    matches!(
        chatgpt_http(
            &client,
            &url,
            Some((&form, "application/x-www-form-urlencoded")),
        ),
        Ok((200, _))
    )
}

/// 解析成功的直播配置与默认选中源。
struct LiveLoad {
    config: pholix_live::config::LiveConfig,
    index: usize,
}

/// 直播 depot 的第一条子配置地址；非 depot JSON 返回 `None`。
fn live_depot_url(text: &str) -> Option<String> {
    let object: serde_json::Value = serde_json::from_str(text).ok()?;
    let urls = object.get("urls")?;
    let depots: Vec<pholix_core::config::Depot> = serde_json::from_value(urls.clone()).ok()?;
    depots
        .into_iter()
        .map(|depot| depot.url)
        .find(|url| !url.trim().is_empty())
}

/// 读取直播配置文本：http(s) 走网络，其余当本地路径。
fn read_live_text(source: &str) -> Option<String> {
    let fetch_source = catalog::convert_url(source);
    if fetch_source.starts_with("http://") || fetch_source.starts_with("https://") {
        catalog::fetch_text(&fetch_source)
    } else {
        std::fs::read_to_string(source).ok()
    }
}

/// 直播源文本：`api` 非空走 JS 插件 `liveContent(url)`，否则按 `live.url` 下载。
fn fetch_live_source(live: &pholix_live::model::Live) -> Option<String> {
    if !live.api.is_empty() {
        return catalog::live_content(live)
            .ok()
            .filter(|text| !text.is_empty());
    }
    let url = catalog::convert_url(&live.url);
    if url.starts_with("http://") || url.starts_with("https://") {
        catalog::fetch_text_with_headers(&url, &live.headers())
    } else {
        None
    }
}

/// 直播源：`PHOLIX_LIVE` 可为 URL 或本地路径；再回退到约定的本地文件。
fn load_live(config_url: &str) -> Option<LiveLoad> {
    let mut sources = Vec::new();
    if let Ok(source) = std::env::var("PHOLIX_LIVE") {
        sources.push(source);
    }
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(source) = web_query_param("live") {
            sources.push(source);
        }
        if let Some(source) = web_config_url() {
            sources.push(source);
        }
    }
    if !config_url.trim().is_empty() {
        sources.push(config_url.trim().to_owned());
    }
    sources.extend([
        "live.m3u".to_owned(),
        "live.json".to_owned(),
        "/sdcard/Android/data/dev.pholix.app/files/live.m3u".to_owned(),
        "/sdcard/Android/data/dev.pholix.app/files/live.json".to_owned(),
        "/sdcard/pholix-live.m3u".to_owned(),
        "/sdcard/pholix-live.json".to_owned(),
        "/data/local/tmp/pholix-live.m3u".to_owned(),
        "/data/local/tmp/pholix-live.json".to_owned(),
    ]);
    if let Ok(source) = std::env::var("PHOLIX_CONFIG") {
        sources.push(source);
    }
    sources.extend(["config.json".to_owned()]);
    let mut seen = std::collections::HashSet::new();
    sources.retain(|source| seen.insert(source.clone()));
    for source in sources {
        let mut source = source;
        let Some(mut text) = read_live_text(&source) else {
            continue;
        };
        // TV `LiveConfig.parseDepot`：直播配置也可以是 `urls` 列表，取第一条子配置。
        for _ in 0..3 {
            let Some(depot) = live_depot_url(&text) else {
                break;
            };
            let Some(next) = read_live_text(&depot) else {
                break;
            };
            source = depot;
            text = next;
        }
        let Some((mut config, index)) = live_from_text(&source, &text) else {
            continue;
        };
        // 先应用直播配置级网络设置，再下载内联地址与后续 EPG/台标。
        catalog::configure_live(&config);
        let live = &mut config.lives[index];
        if live.groups.is_empty()
            && let Some(inner) = fetch_live_source(live)
        {
            pholix_live::parser::parse_source(live, &inner);
        }
        if live.epg.is_empty() {
            // 部分直播配置只在顶层给 `epg`，选中源里没有。
            if let Ok(object) = serde_json::from_str::<serde_json::Value>(&text)
                && let Some(epg) = object.get("epg").and_then(serde_json::Value::as_str)
            {
                live.epg = epg.to_owned();
            }
        }
        if live.groups.is_empty() {
            continue;
        }
        return Some(LiveLoad { config, index });
    }
    catalog::configure_live(&pholix_live::config::LiveConfig::default());
    None
}

/// 直播配置文本：`lives` JSON 保留全部源与顶层网络字段，其余按 M3U/TXT 解析成单源。
fn live_from_text(source: &str, text: &str) -> Option<(pholix_live::config::LiveConfig, usize)> {
    if let Ok(object) = serde_json::from_str::<serde_json::Value>(text)
        && let Some(object) = object.as_object()
        && object.contains_key("lives")
    {
        let config = pholix_live::config::LiveConfig::from_object(
            object,
            object
                .get("spider")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default(),
        );
        let index = config.home.min(config.lives.len().saturating_sub(1));
        return (!config.lives.is_empty()).then_some((config, index));
    }
    let mut live = pholix_live::model::Live {
        name: source.to_owned(),
        url: source.to_owned(),
        ..pholix_live::model::Live::default()
    };
    pholix_live::parser::parse(&mut live, text);
    Some((
        pholix_live::config::LiveConfig {
            lives: vec![live],
            ..pholix_live::config::LiveConfig::default()
        },
        0,
    ))
}

/// EPG 地址：`PHOLIX_EPG` 优先，其次 M3U 的 `tvg-url`；逗号分隔。
///
/// 直播源自带的 EPG 只取不含 `{` 且含 `xml`/`gz` 的条目（TV `Live.getEpgXml`），
/// 模板地址留给频道级 EPG 展开。
fn epg_urls(live: &pholix_live::model::Live) -> Vec<String> {
    let env = std::env::var("PHOLIX_EPG").unwrap_or_default();
    if env.trim().is_empty() {
        parse_epg_urls(&live.epg, true)
    } else {
        parse_epg_urls(env.trim(), false)
    }
}

fn parse_epg_urls(source: &str, xml_only: bool) -> Vec<String> {
    source
        .split(',')
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .filter(|url| {
            !xml_only || (!url.contains('{') && (url.contains("xml") || url.contains("gz")))
        })
        .map(catalog::convert_url)
        .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
        .collect()
}

/// 频道级 EPG 地址：支持 `{date}` 模板（昨天/今天/明天），只保留 HTTP(S)。
fn channel_epg_urls(source: &str) -> Vec<String> {
    pholix_live::epg::expand_date_urls(source)
        .into_iter()
        .map(|url| catalog::convert_url(url.trim()))
        .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
        .collect()
}

/// TV `Channel.hasCatchup`：无时移配置且当前线路含 `/PLTV/` 时回退 PLTV 预设；
/// 配置了 `regex` 时只有当前线路匹配才可用。
fn live_catchup(
    channel: &pholix_live::model::Channel,
    live_catchup: Option<&pholix_live::model::Catchup>,
    url: &str,
) -> Option<pholix_live::model::Catchup> {
    let mut catchup = pholix_live::model::Catchup::decide(
        channel.catchup.clone().unwrap_or_default(),
        live_catchup.cloned().unwrap_or_default(),
    )
    .unwrap_or_default();
    if catchup.is_empty() && url.contains("/PLTV/") {
        catchup = pholix_live::model::Catchup::pltv();
    }
    if catchup.is_empty() {
        return None;
    }
    if catchup.regex.is_empty() || catchup.matches(url) {
        Some(catchup)
    } else {
        None
    }
}

/// 下载并匹配频道级 EPG；JSON 节目单没有频道 id 时直接取唯一频道。
#[cfg(not(target_arch = "wasm32"))]
fn load_channel_epg(
    urls: Vec<String>,
    tvg_id: String,
    tvg_name: String,
    name: String,
) -> Receiver<Vec<pholix_live::epg::Program>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let offset = pholix_live::epg::local_offset_minutes();
        let mut programs = Vec::new();
        for url in urls {
            if let Some(text) = catalog::fetch_text(&url)
                && let Some(channels) = pholix_live::epg::parse_auto(&text, offset)
            {
                let matched = pholix_live::epg::find_channel(&channels, &tvg_id, &tvg_name, &name)
                    .or_else(|| {
                        (channels.len() == 1
                            && channels[0].id.is_empty()
                            && channels[0].display_names.is_empty())
                        .then(|| &channels[0])
                    });
                if let Some(channel) = matched {
                    programs.extend(channel.programs.iter().cloned());
                }
            }
        }
        programs.sort_by_key(|program| program.start_ms);
        let _ = tx.send(programs);
    });
    rx
}

/// 浏览器单线程：就地下载并解析频道级 EPG。
#[cfg(target_arch = "wasm32")]
fn load_channel_epg(
    urls: Vec<String>,
    tvg_id: String,
    tvg_name: String,
    name: String,
) -> Receiver<Vec<pholix_live::epg::Program>> {
    let offset = pholix_live::epg::local_offset_minutes();
    let mut programs = Vec::new();
    for url in urls {
        if let Some(text) = catalog::fetch_text(&url)
            && let Some(channels) = pholix_live::epg::parse_auto(&text, offset)
        {
            let matched = pholix_live::epg::find_channel(&channels, &tvg_id, &tvg_name, &name)
                .or_else(|| {
                    (channels.len() == 1
                        && channels[0].id.is_empty()
                        && channels[0].display_names.is_empty())
                    .then(|| &channels[0])
                });
            if let Some(channel) = matched {
                programs.extend(channel.programs.iter().cloned());
            }
        }
    }
    programs.sort_by_key(|program| program.start_ms);
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = tx.send(programs);
    rx
}

#[cfg(not(target_arch = "wasm32"))]
fn load_epg(urls: Vec<String>) -> Receiver<Vec<pholix_live::epg::EpgChannel>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let offset = pholix_live::epg::local_offset_minutes();
        let mut channels = Vec::new();
        for url in urls {
            if let Some(xml) = catalog::fetch_text(&url)
                && let Some(mut parsed) = pholix_live::epg::parse(&xml, offset)
            {
                channels.append(&mut parsed);
            }
        }
        let _ = tx.send(channels);
    });
    rx
}

/// 浏览器单线程：就地解析后放进已完成的 channel。
#[cfg(target_arch = "wasm32")]
fn load_epg(urls: Vec<String>) -> Receiver<Vec<pholix_live::epg::EpgChannel>> {
    let offset = pholix_live::epg::local_offset_minutes();
    let mut channels = Vec::new();
    for url in urls {
        if let Some(xml) = catalog::fetch_text(&url)
            && let Some(mut parsed) = pholix_live::epg::parse(&xml, offset)
        {
            channels.append(&mut parsed);
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = tx.send(channels);
    rx
}

impl AppState {
    /// 打开播放页的线路/选集浮层；直播与纯投屏没有可选项。
    fn open_picker(&mut self, kind: PickerKind) -> bool {
        if self.player_from_live || self.player_back != Screen::Detail || self.detail.is_none() {
            return false;
        }
        self.picker = Some(kind);
        self.screen = Screen::Picker;
        true
    }

    /// 打开播放页「音效」面板；只有自解码 PCM 播放才可编辑。
    fn open_audio_effect(&mut self) -> bool {
        if self.media.is_none() {
            return false;
        }
        self.audio_effect.set_available(self.audio_pcm_available());
        self.screen = Screen::AudioEffect;
        true
    }

    /// 音效面板的左右键；改动立即落盘。
    fn audio_effect_step(&mut self, step: i32) -> bool {
        if !self.audio_effect.cycle(&mut self.settings, step) {
            return false;
        }
        save_settings(self.settings.settings());
        true
    }

    /// 音效面板的上下移动。
    fn audio_effect_move(&mut self, step: i32) -> bool {
        self.audio_effect.move_by(step, &self.settings)
    }

    /// 当前播放是否有自解码 PCM（音效的唯一生效路径）。
    ///
    /// 平台解码（`rune::Player`）没有 PCM 抽样点，音效入口因此禁用；自解码链路接上后
    /// 这里改成读播放会话的 PCM 状态。
    fn audio_pcm_available(&self) -> bool {
        false
    }

    /// 所有线路都失败后，搜索同名影片的其他源；返回是否发起了搜索。
    fn try_source_fallback(&mut self) -> bool {
        if self.fallback_stage.is_some() || self.screen != Screen::Player || self.player_from_live {
            return false;
        }
        let Some(detail) = self.detail.as_ref() else {
            return false;
        };
        let keyword = detail.vod().vod_name.trim().to_owned();
        if keyword.is_empty() {
            return false;
        }
        if self.fallback_keyword != keyword {
            self.fallback_keyword.clone_from(&keyword);
            self.fallback_failed.clear();
        }
        let sites: Vec<Site> = self
            .home
            .sites()
            .iter()
            .filter(|site| site.searchable != Some(0) && site.changeable != Some(0))
            .cloned()
            .collect();
        if sites.is_empty() {
            return false;
        }
        let Some(rx) = catalog::search_all(sites, keyword, self.wake.0.clone()) else {
            return false;
        };
        self.fallback_episode = detail
            .selected_episode()
            .map_or_else(String::new, |episode| episode.name.clone());
        self.fallback_resume_ms = self
            .media
            .as_ref()
            .map_or(0, |clip| resume_position_ms(clip.time(), clip.duration()));
        self.error = Some(pholix_ui::t!("player.all_lines_failed").to_owned());
        self.fallback_hits.clear();
        self.fallback_stage = Some(FallbackStage::Search(rx));
        true
    }

    /// 轮询自动换源：搜索结果 → 逐条拉详情 → 接续播放。
    fn poll_source_fallback(&mut self) -> bool {
        let Some(stage) = self.fallback_stage.take() else {
            return false;
        };
        match stage {
            FallbackStage::Search(rx) => self.poll_fallback_search(rx),
            FallbackStage::Detail {
                site,
                episode,
                from_key,
                rx,
            } => self.poll_fallback_detail(site, &episode, from_key, rx),
        }
    }

    /// 换源搜索的结果：命中就换片，失败就记错，空着就把通道放回。
    fn poll_fallback_search(&mut self, rx: Receiver<Loaded>) -> bool {
        match rx.try_recv() {
            Ok(Loaded::Search(hits)) => {
                if self.screen != Screen::Player {
                    return false;
                }
                let (site_key, vod_id) = self
                    .current_site
                    .as_ref()
                    .zip(self.detail.as_ref())
                    .map_or((String::new(), String::new()), |(site, detail)| {
                        (site.key.clone(), detail.vod().vod_id.clone())
                    });
                self.fallback_hits = source_fallback_hits(
                    hits,
                    &self.fallback_keyword,
                    &site_key,
                    &vod_id,
                    &self.fallback_failed,
                );
                self.next_fallback_source()
            }
            Ok(Loaded::Failed(message)) => {
                self.error = Some(pholix_ui::tf!(
                    "player.fallback_search_failed",
                    ("message", &message)
                ));
                true
            }
            Ok(_) => false,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.fallback_stage = Some(FallbackStage::Search(rx));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.error = Some(pholix_ui::t!("player.fallback_search_failed_plain").to_owned());
                true
            }
        }
    }

    /// 候选源详情：页面对得上就起播，否则继续下一个候选。
    fn poll_fallback_detail(
        &mut self,
        site: Box<Site>,
        episode: &str,
        from_key: String,
        rx: Receiver<Loaded>,
    ) -> bool {
        match rx.try_recv() {
            Ok(Loaded::Detail { vod, danmaku }) => {
                if self.screen != Screen::Player || self.history_key != from_key {
                    return false;
                }
                self.set_danmaku_sources(danmaku);
                self.play_fallback_detail(*vod, *site, episode)
            }
            Ok(Loaded::Failed(_)) | Ok(_) => self.next_fallback_source(),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.fallback_stage = Some(FallbackStage::Detail {
                    site,
                    episode: episode.to_owned(),
                    from_key,
                    rx,
                });
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.next_fallback_source(),
        }
    }

    /// 取下一部候选源并拉详情；候选耗尽时给出错误。
    fn next_fallback_source(&mut self) -> bool {
        while !self.fallback_hits.is_empty() {
            let hit = self.fallback_hits.remove(0);
            if hit.vod.vod_id.is_empty() {
                continue;
            }
            let key = source_key(&hit.site, &hit.vod.vod_id);
            if !self.fallback_failed.insert(key) {
                continue;
            }
            let Some(rx) = catalog::detail(
                hit.site.clone(),
                hit.vod.vod_id.clone(),
                self.wake.0.clone(),
            ) else {
                continue;
            };
            self.fallback_stage = Some(FallbackStage::Detail {
                site: Box::new(hit.site),
                episode: self.fallback_episode.clone(),
                from_key: self.history_key.clone(),
                rx,
            });
            self.error = Some(pholix_ui::tf!(
                "player.switching_source",
                ("name", &hit.vod.vod_name)
            ));
            return true;
        }
        self.error = Some(pholix_ui::t!("player.no_fallback_source").to_owned());
        true
    }

    /// 用新源详情接续播放；按剧集名选同集，失败则换下一个源。
    fn play_fallback_detail(
        &mut self,
        vod: pholix_core::model::Vod,
        site: Site,
        episode: &str,
    ) -> bool {
        let pic = vod.vod_pic.clone();
        let headers = site.header.clone();
        let mut detail = DetailState::new(vod);
        let Some((flag, index)) = fallback_episode_indices(detail.flags(), episode) else {
            return self.next_fallback_source();
        };
        if !detail.select_flag(flag) || !detail.select_episode(index) {
            return self.next_fallback_source();
        }
        self.current_site = Some(site);
        self.detail = Some(detail);
        self.reset_covers();
        self.enqueue_cover(CoverSlot::Detail, &pic, &headers);
        self.error = None;
        let resume = self.fallback_resume_ms;
        if self.play_selected() {
            true
        } else {
            self.result_position_ms = 0;
            self.fallback_resume_ms = resume;
            self.next_fallback_source()
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn send_playback_report(&self, _payload: String) {}

    #[cfg(target_arch = "wasm32")]
    fn search_more_subtitles_async(&mut self, cursor: SubtitleCursor) {
        let assrt_token = self
            .settings
            .settings()
            .subtitle_token(pholix_subtitle::service::Service::Assrt)
            .to_owned();
        let outcome = match cursor {
            SubtitleCursor::SubtitleDb(query, offset) => search_subtitle_db_page(&query, offset)
                .map(|(items, next)| {
                    (
                        items.into_iter().map(sub_from_item).collect(),
                        next.map(|next| SubtitleCursor::SubtitleDb(query, next)),
                    )
                }),
            SubtitleCursor::Assrt(query, offset) => search_assrt_page(&query, &assrt_token, offset)
                .map(|(items, next)| {
                    (
                        items.into_iter().map(sub_from_item).collect(),
                        next.map(|next| SubtitleCursor::Assrt(query, next)),
                    )
                }),
        };
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(outcome);
        self.subtitle_search = Some(rx);
    }

    #[cfg(target_arch = "wasm32")]
    fn search_subtitles_async(&mut self, query: pholix_subtitle::service::Query) {
        let settings = self.settings.settings();
        let batch = fetch_online_subtitles(query, &settings);
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(batch);
        self.subtitle_search = Some(rx);
    }

    #[cfg(target_arch = "wasm32")]
    fn fetch_subtitle_text(&mut self, url: String, format: pholix_subtitle::Format) {
        let key = self
            .settings
            .settings()
            .subtitle_token(pholix_subtitle::service::Service::SubSource)
            .to_owned();
        let cues = fetch_subtitle_bytes(&url, &key)
            .and_then(|bytes| {
                pholix_subtitle::parse(&String::from_utf8_lossy(&bytes), format)
                    .map_err(|error| error.to_string())
                    .map_err(|error| error.to_string())
            })
            .unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(SubtitlePayload::Cues(cues));
        self.subtitle_pending = Some(rx);
    }

    #[cfg(target_arch = "wasm32")]
    fn translate_subtitles(&mut self) {
        if self.subtitles.is_empty() {
            self.subtitle_note = pholix_ui::t!("translate.err_nothing_to_translate").to_owned();
            return;
        }
        let settings = self.settings.settings();
        let backends = translation_backends(&settings, &self.chatgpt_account);
        if backends.is_empty() {
            self.subtitle_note = pholix_ui::t!("translate.err_services_disabled").to_owned();
            return;
        }
        if self.translation_task.is_some() {
            self.subtitle_note = pholix_ui::t!("translate.in_progress").to_owned();
            return;
        }
        let cues = self.subtitles.clone();
        let language = subtitle_translate_language(&settings);
        if let Some(translated) = self.cached_translation(&cues, &language, &backends) {
            self.apply_translated_subtitle(&language, translated);
            self.subtitle_note = pholix_ui::tf!("translate.done_cached", ("language", &language));
            return;
        }
        let task = Arc::new(TranslationTask::default());
        self.translation_task = Some(Arc::clone(&task));
        self.translation_progress_shown = (0, 0);
        let mut chatgpt = None;
        let payload = match translate_backends(&cues, &language, &backends, &task, &mut chatgpt) {
            Ok((translated, index)) => {
                let cache_key = backends
                    .get(index)
                    .map(|backend| translation_backend_cache_key(backend, &language, &cues));
                SubtitlePayload::Translated {
                    target: language,
                    cues: translated,
                    cache_key,
                    chatgpt,
                }
            }
            Err(message) => {
                SubtitlePayload::Failed(pholix_ui::tf!("translate.failed", ("error", &message)))
            }
        };
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(payload);
        self.subtitle_pending = Some(rx);
        self.subtitle_note = pholix_ui::t!("translate.in_progress").to_owned();
    }

    #[cfg(target_arch = "wasm32")]
    fn fetch_subtitle_zip(&mut self, url: String) {
        let key = self
            .settings
            .settings()
            .subtitle_token(pholix_subtitle::service::Service::SubSource)
            .to_owned();
        let entries = fetch_subtitle_bytes(&url, &key)
            .ok()
            .and_then(|bytes| pholix_subtitle::archive::extract_all(&bytes).ok())
            .unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(SubtitlePayload::Archive {
            url: url.clone(),
            entries,
        });
        self.subtitle_pending = Some(rx);
    }

    #[cfg(target_arch = "wasm32")]
    fn fetch_open_subtitles_subtitle(
        &mut self,
        placeholder: String,
        file_id: u64,
        key: String,
        name: String,
    ) {
        let payload = match resolve_open_subtitles_link(file_id, &key, &name) {
            Ok(link) => {
                let cues = fetch_subtitle_bytes(&link, "")
                    .and_then(|bytes| {
                        pholix_subtitle::parse(
                            &pholix_subtitle::decode(&bytes),
                            pholix_subtitle::Format::Srt,
                        )
                        .map_err(|error| error.to_string())
                    })
                    .unwrap_or_default();
                SubtitlePayload::Resolved {
                    placeholder,
                    link,
                    cues,
                }
            }
            Err(message) => SubtitlePayload::Failed(message),
        };
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(payload);
        self.subtitle_pending = Some(rx);
    }

    /// 本机稳定设备标识；DLNA UDN 与 `/device` 扫描共用，首次生成后落盘。
    #[cfg(not(target_arch = "wasm32"))]
    fn ensure_device_uuid(&mut self) -> String {
        if self.settings.dlna_uuid().is_empty() {
            let uuid = new_renderer_uuid();
            self.settings.set_dlna_uuid(uuid.clone());
            save_settings(self.settings.settings());
            uuid
        } else {
            self.settings.dlna_uuid().to_owned()
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_cast_receive(&mut self) -> bool {
        false
    }

    /// 网页遥控截图：请求下一帧并回传 PNG 字节。
    #[cfg(not(target_arch = "wasm32"))]
    fn capture_screenshot(&mut self, tx: &mut Tx, request: pholix_remote::ScreenshotRequest) {
        tx.capture_frame(move |state: &mut Self, result, _tx: &mut Tx| match result {
            Ok(pixels) => match pixels.to_png() {
                Some(png) => request.reply(Ok(png)),
                None => {
                    state.push_log(pholix_ui::t!("remote.screenshot_encode_failed"));
                    request.reply(Err(
                        pholix_ui::t!("remote.screenshot_encode_error").to_owned()
                    ));
                }
            },
            Err(error) => {
                state.push_log(pholix_ui::tf!(
                    "remote.screenshot_failed",
                    ("error", &error)
                ));
                request.reply(Err(error.to_string()));
            }
        });
    }

    /// 接收局域网同步：解析 TV History/Keep JSON 数组并按主键合并进本地库。
    #[cfg(not(target_arch = "wasm32"))]
    fn apply_sync(&mut self, kind: pholix_remote::SyncKind, force: bool, targets: &str) -> bool {
        match kind {
            pholix_remote::SyncKind::History => {
                match serde_json::from_str::<Vec<pholix_store::model::HistoryRecord>>(targets) {
                    Ok(records) => {
                        let count = records
                            .iter()
                            .filter(|record| !record.key.is_empty())
                            .count();
                        self.history_db.sync_history(&records, force);
                        self.history_state = None;
                        self.push_log(pholix_ui::tf!(
                            "log.sync_receive_history",
                            ("count", &count),
                            (
                                "suffix",
                                &if force {
                                    pholix_ui::t!("remote.overwrite_suffix")
                                } else {
                                    ""
                                }
                            )
                        ));
                        true
                    }
                    Err(_) => {
                        self.set_error(pholix_ui::t!("remote.invalid_history"));
                        true
                    }
                }
            }
            pholix_remote::SyncKind::Keep => {
                match serde_json::from_str::<Vec<pholix_store::model::KeepRecord>>(targets) {
                    Ok(records) => {
                        let count = records
                            .iter()
                            .filter(|record| !record.key.is_empty())
                            .count();
                        self.history_db.sync_keeps(&records, force);
                        self.favorites_state = None;
                        self.push_log(pholix_ui::tf!(
                            "log.sync_receive_keep",
                            ("count", &count),
                            (
                                "suffix",
                                &if force {
                                    pholix_ui::t!("remote.overwrite_suffix")
                                } else {
                                    ""
                                }
                            )
                        ));
                        true
                    }
                    Err(_) => {
                        self.set_error(pholix_ui::t!("remote.invalid_keep"));
                        true
                    }
                }
            }
        }
    }

    /// 发送本机历史/收藏到局域网设备（TV `Action.sendSync`）。
    #[cfg(not(target_arch = "wasm32"))]
    fn send_sync(&mut self, kind: pholix_remote::SyncKind, force: bool, device: &str) -> bool {
        let Some((form, count)) = self.sync_send_form(kind) else {
            self.set_error(pholix_ui::t!("remote.invalid_sync"));
            return true;
        };
        let label = match kind {
            pholix_remote::SyncKind::History => pholix_ui::t!("remote.sync_history_label"),
            pholix_remote::SyncKind::Keep => pholix_ui::t!("favorites.title"),
        };
        self.push_log(pholix_ui::tf!(
            "log.sync_send",
            ("device", &device),
            ("label", &label),
            ("count", &count),
            (
                "suffix",
                &if force {
                    pholix_ui::t!("remote.overwrite_suffix")
                } else {
                    ""
                }
            )
        ));
        let wake = self.wake.0.clone();
        let target = device.to_owned();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = post_sync(&target, kind, force, &form);
            let _ = tx.send(result);
            if let Some(wake) = wake {
                wake();
            }
        });
        self.sync_send = Some(rx);
        true
    }

    /// 组装发送表单：历史带 `config` + `targets`，收藏带 `targets` + `configs`（cid 对齐配置 id）。
    #[cfg(not(target_arch = "wasm32"))]
    fn sync_send_form(
        &self,
        kind: pholix_remote::SyncKind,
    ) -> Option<(Vec<(String, String)>, usize)> {
        let mut config = self.sync_config_record();
        match kind {
            pholix_remote::SyncKind::History => {
                let records = self.history_db.all_histories();
                let count = records.len();
                let form = vec![
                    ("config".to_owned(), serde_json::to_string(&config).ok()?),
                    ("targets".to_owned(), serde_json::to_string(&records).ok()?),
                ];
                Some((form, count))
            }
            pholix_remote::SyncKind::Keep => {
                config.id = 1;
                let mut keeps = self.history_db.all_vod_keeps();
                for keep in &mut keeps {
                    keep.cid = 1;
                }
                let count = keeps.len();
                let form = vec![
                    ("targets".to_owned(), serde_json::to_string(&keeps).ok()?),
                    (
                        "configs".to_owned(),
                        serde_json::to_string(&vec![config]).ok()?,
                    ),
                ];
                Some((form, count))
            }
        }
    }

    /// 当前配置记录：优先库内同地址的 Config 行，否则按设置里的配置地址合成一条。
    #[cfg(not(target_arch = "wasm32"))]
    fn sync_config_record(&self) -> pholix_store::model::ConfigRecord {
        let url = self.settings.settings().config_url.trim().to_owned();
        let stored = self
            .history_db
            .0
            .as_ref()
            .and_then(|database| database.configs(0).ok())
            .and_then(|rows| {
                rows.iter()
                    .find(|row| row.url.as_deref() == Some(url.as_str()))
                    .or_else(|| rows.first())
                    .cloned()
            });
        stored.unwrap_or_else(|| pholix_store::model::ConfigRecord {
            id: 1,
            kind: 0,
            time: now_millis(),
            url: (!url.is_empty()).then_some(url),
            name: Some("Pholix".to_owned()),
            ..pholix_store::model::ConfigRecord::default()
        })
    }

    /// 接收局域网投屏：从 TV History JSON 取片名/地址/海报/进度直接起播，不切换当前站点配置。
    #[cfg(not(target_arch = "wasm32"))]
    fn apply_cast(&mut self, history: &str, device: &str) -> bool {
        let cast = match parse_cast_history(history) {
            Ok(cast) => cast,
            Err(message) => {
                self.set_error(message);
                return true;
            }
        };
        let from = cast_device_name(device);
        self.push_log(pholix_ui::tf!(
            "log.cast_receive",
            ("from", &from),
            ("title", &cast.title)
        ));
        let site = self
            .home
            .sites()
            .iter()
            .find(|site| !cast.site_key.is_empty() && site.key == cast.site_key)
            .cloned();
        let header = site
            .as_ref()
            .map_or_else(std::collections::BTreeMap::new, |site| site.header.clone());
        self.current_site = site;
        self.detail = None;
        self.player_title = cast.title;
        self.player_artist = cast.artist;
        self.player_episode_label.clear();
        self.player_artwork = cast.artwork;
        self.player_from_live = false;
        self.fallback_resume_ms = 0;
        self.result_position_ms = cast.position_ms;
        if self.screen != Screen::Player {
            self.player_back = self.screen;
        }
        self.screen = Screen::Player;
        self.history_key.clear();
        self.episode_url = cast.url.clone();
        self.skip_segments.clear();
        self.clear_preload();
        self.start_player(&cast.url, &header, true);
        true
    }

    /// 遥控端请求打开本机文件：只接受字幕扩展名并直接挂到当前播放页；APK 安装不在本平台能力内。
    #[cfg(not(target_arch = "wasm32"))]
    fn apply_remote_file(&mut self, path: &str) -> bool {
        if path.to_ascii_lowercase().ends_with(".apk") {
            self.set_error(pholix_ui::t!("remote.apk_unsupported"));
            return true;
        }
        if pholix_subtitle::Format::detect(path).is_none() {
            self.set_error(pholix_ui::t!("remote.file_subtitle_only"));
            return true;
        }
        if self.screen != Screen::Player {
            return false;
        }
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("remote")
            .to_owned();
        let bytes = match std::fs::metadata(path).and_then(|meta| {
            if meta.len() > MAX_LOCAL_SUBTITLE_BYTES as u64 {
                Err(std::io::Error::other(pholix_ui::t!(
                    "subtitle.err_too_large"
                )))
            } else {
                std::fs::read(path)
            }
        }) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.subtitle_note = pholix_ui::tf!("subtitle.err_read_failed", ("error", &error));
                self.push_log(pholix_ui::tf!(
                    "log.remote_subtitle_failed",
                    ("error", &error)
                ));
                return true;
            }
        };
        match local_subtitle(&name, &bytes) {
            Ok(cues) => {
                self.push_log(pholix_ui::tf!(
                    "log.remote_subtitle_loaded",
                    ("name", &name)
                ));
                self.apply_local_subtitle(name, cues);
                true
            }
            Err(error) => {
                self.subtitle_note = error;
                true
            }
        }
    }

    /// 遥控端刷新请求：按目标重载当前页面的数据源。
    #[cfg(not(target_arch = "wasm32"))]
    fn apply_refresh(&mut self, refresh: pholix_remote::Refresh) -> bool {
        use pholix_remote::Refresh;
        match refresh {
            Refresh::Home(site_key) => self.refresh_home(&site_key),
            Refresh::Live => self.refresh_live(),
            Refresh::Detail => self.refresh_detail(),
            Refresh::Player => self.refresh_player(),
            Refresh::Category => {
                if self.current_category.is_none() {
                    false
                } else {
                    self.open_selected_category()
                }
            }
            Refresh::Danmaku(path) => self.refresh_danmaku(path),
            Refresh::Subtitle(path) => self.refresh_subtitle(path),
        }
    }

    /// 远端要求刷新首页：换成目标站点并拉取首页载荷。
    #[cfg(not(target_arch = "wasm32"))]
    fn refresh_home(&mut self, site_key: &str) -> bool {
        let Some(site) = self.home_site_for(site_key) else {
            return false;
        };
        self.current_site = Some(site.clone());
        self.browse = BrowseState::default();
        self.list = None;
        self.error = None;
        self.screen = Screen::Browse;
        self.pending = catalog::home(site, self.wake.0.clone());
        true
    }

    /// 目标站点：指定 key 优先，空 key 时按当前页取选中站点。
    #[cfg(not(target_arch = "wasm32"))]
    fn home_site_for(&self, site_key: &str) -> Option<Site> {
        if !site_key.is_empty() {
            return self
                .home
                .sites()
                .iter()
                .find(|site| site.key == site_key)
                .cloned()
                .or_else(|| {
                    self.current_site
                        .clone()
                        .filter(|site| site.key == site_key)
                });
        }
        if self.screen == Screen::Home {
            self.home
                .selected()
                .cloned()
                .or_else(|| self.current_site.clone())
        } else {
            self.current_site
                .clone()
                .or_else(|| self.home.selected().cloned())
        }
    }

    /// 重载直播配置；本来就在直播页时重新进入。
    #[cfg(not(target_arch = "wasm32"))]
    fn refresh_live(&mut self) -> bool {
        let was_live = self.screen == Screen::Live;
        if !self.load_live_sources() {
            self.set_error(pholix_ui::t!("live.load_failed"));
            return true;
        }
        if was_live {
            return self.open_live();
        }
        true
    }

    /// 重载详情页数据。
    #[cfg(not(target_arch = "wasm32"))]
    fn refresh_detail(&mut self) -> bool {
        if self.screen != Screen::Detail {
            return false;
        }
        let (Some(site), Some(detail)) = (self.current_site.clone(), self.detail.as_ref()) else {
            return false;
        };
        let id = detail.vod().vod_id.clone();
        if id.is_empty() {
            return false;
        }
        self.error = None;
        self.pending = catalog::detail(site, id, self.wake.0.clone());
        self.pending.is_some()
    }

    /// 刷新当前播放：有选集就重起当前集，否则用已记录的地址。
    #[cfg(not(target_arch = "wasm32"))]
    fn refresh_player(&mut self) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        if self
            .detail
            .as_ref()
            .is_some_and(|detail| detail.selected_episode().is_some())
        {
            return self.play_selected();
        }
        let source = self.episode_url.clone();
        if source.is_empty() {
            return false;
        }
        let header = self.media_headers.clone();
        let preloadable = !self.player_from_live;
        self.error = None;
        self.start_player(&source, &header, preloadable);
        true
    }

    /// 远端指定弹幕地址：只接受插件或已支持的弹幕源。
    #[cfg(not(target_arch = "wasm32"))]
    fn refresh_danmaku(&mut self, path: String) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        if !is_danmaku_source(&path) {
            self.set_error(pholix_ui::t!("danmaku_search.err_unsupported"));
            return true;
        }
        self.danmaku_sources.clear();
        self.danmaku_tracks = vec![path.clone()];
        self.danmaku_index = 0;
        self.load_danmaku(&path);
        true
    }

    /// 远端指定字幕地址：格式不认识就直接报错。
    #[cfg(not(target_arch = "wasm32"))]
    fn refresh_subtitle(&mut self, path: String) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        let sub = pholix_core::model::Sub {
            url: path,
            ..pholix_core::model::Sub::default()
        };
        if track_format(&sub).is_none() && !is_zip_track(&sub) {
            self.set_error(pholix_ui::t!("subtitle.err_unsupported_url"));
            return true;
        }
        self.sub_tracks.push(sub);
        self.sub_index = self.sub_tracks.len() - 1;
        self.subtitle_on = true;
        self.subtitle_delay = 0.0;
        self.subtitle_note = pholix_ui::t!("subtitle.remote_loaded").to_owned();
        self.persist_play_prefs();
        self.fetch_subtitle();
        true
    }

    /// 接管外部地址（投屏、遥控推送、深链、分享）：清掉上一部影片的剧集/历史状态后起播。
    fn play_external(&mut self, source: &str, title: &str) {
        self.player_title = title.to_owned();
        self.player_artist.clear();
        self.player_episode_label.clear();
        self.player_artwork.clear();
        self.player_from_live = false;
        self.fallback_resume_ms = 0;
        self.result_position_ms = 0;
        if self.screen != Screen::Player {
            self.player_back = self.screen;
        }
        self.screen = Screen::Player;
        self.history_key.clear();
        self.episode_url.clear();
        self.skip_segments.clear();
        self.start_player(source, &std::collections::BTreeMap::new(), false);
    }

    #[cfg(target_arch = "wasm32")]
    fn pump_cast_receive(&mut self) -> bool {
        false
    }

    /// 导出整库备份；失败原因写回设置页提示。
    #[cfg(not(target_arch = "wasm32"))]
    fn export_backup(&mut self) -> bool {
        let Some(db) = self.history_db.0.as_ref() else {
            self.settings.set_note(pholix_ui::t!("backup.err_no_db"));
            return true;
        };
        let Some(dir) = backup_dir() else {
            self.settings.set_note(pholix_ui::t!("backup.err_no_dir"));
            return true;
        };
        match pholix_store::backup_file::save(
            db,
            &dir,
            &pholix_store::backup_file::today(),
            backup_prefs(self.settings.settings()),
        ) {
            Ok(path) => {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("");
                self.settings
                    .set_note(pholix_ui::tf!("backup.exported", ("name", &name)));
            }
            Err(error) => self
                .settings
                .set_note(pholix_ui::tf!("backup.failed", ("error", &error))),
        }
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn export_backup(&mut self) -> bool {
        self.settings
            .set_note(pholix_ui::t!("backup.web_unsupported"));
        true
    }

    /// 从最新备份恢复；当前页面数据在重启后刷新。
    #[cfg(not(target_arch = "wasm32"))]
    fn import_backup(&mut self) -> bool {
        let Some(db) = self.history_db.0.as_ref() else {
            self.settings
                .set_note(pholix_ui::t!("backup.restore_no_db"));
            return true;
        };
        let Some(dir) = backup_dir() else {
            self.settings
                .set_note(pholix_ui::t!("backup.restore_no_dir"));
            return true;
        };
        if let Some(root) = dir.parent() {
            let _ = pholix_store::backup_file::migrate_legacy(root, &dir);
        }
        let files = pholix_store::backup_file::files(&dir).unwrap_or_default();
        let Some(path) = files.first() else {
            self.settings.set_note(pholix_ui::t!("backup.none"));
            return true;
        };
        match pholix_store::backup_file::restore(db, path) {
            Ok(backup) => {
                self.history_state = None;
                self.favorites_state = None;
                self.settings.set_note(pholix_ui::tf!(
                    "backup.restored",
                    ("count", &backup.history.len())
                ));
            }
            Err(error) => self
                .settings
                .set_note(pholix_ui::tf!("backup.restore_failed", ("error", &error))),
        }
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn import_backup(&mut self) -> bool {
        self.settings
            .set_note(pholix_ui::t!("backup.web_unsupported"));
        true
    }

    /// 重新读取配置并切到对应入口；清掉旧站点状态。
    fn reload_config(&mut self) -> bool {
        self.depot = None;
        self.text_edit = None;
        let config_url = self.settings.settings().config_url;
        match load_config_preferring(&config_url) {
            ConfigDocument::Vod(config) => {
                self.adopt_config(*config);
            }
            ConfigDocument::Depot(entries) => {
                self.depot = Some(DepotState::new(entries));
                self.home = HomeState::new(Vec::new());
                self.screen = Screen::Home;
                self.error = None;
            }
        }
        true
    }

    #[cfg(target_arch = "wasm32")]
    fn start_update_action(&mut self, tx: &mut Tx) -> bool {
        self.open_update_page(tx)
    }

    /// 关闭更新页并回到进入前的页面；检查中关闭则不再自动弹回。
    fn close_update(&mut self) -> bool {
        if self.screen != Screen::Update {
            return false;
        }
        if self.update.stage == UpdateStage::Checking {
            self.update.dismissed = true;
            self.update.manual = false;
        }
        if self.update.stage == UpdateStage::Downloading {
            if let Some(cancel) = self.update.cancel.take() {
                cancel.store(true, Ordering::Relaxed);
            }
            self.update.rx = None;
            self.update.stage = UpdateStage::Available;
        }
        self.screen = self.update_back;
        true
    }

    fn handle_settings_action(&mut self) -> bool {
        let Some(action) = self.settings.take_action() else {
            return false;
        };
        match action {
            SettingsAction::Changed => self.apply_settings_changed(),
            SettingsAction::ReloadConfig
            | SettingsAction::ClearHistory
            | SettingsAction::ClearFavorites
            | SettingsAction::ExportBackup
            | SettingsAction::ImportBackup => self.handle_settings_maintenance(action),
            SettingsAction::ConfigUrl
            | SettingsAction::UserAgent
            | SettingsAction::DanmakuApiUrl => self.handle_settings_text(action),
            SettingsAction::SubtitleFont | SettingsAction::DanmakuFont => {
                self.handle_settings_font(action);
            }
            _ => self.handle_settings_page(action),
        }
        true
    }

    /// 设置改动落到播放器、弹幕轨道、字体与语言，并落盘。
    fn apply_settings_changed(&mut self) {
        let prefs = self.settings.settings();
        self.play_rate = prefs.speed;
        self.danmaku_on = prefs.danmaku;
        self.subtitle_on = prefs.subtitle;
        if let Some(clip) = self.media.as_ref() {
            clip.set_rate(prefs.speed);
        }
        self.danmaku_lanes = danmaku_lane_plan(&self.danmaku, f64::from(prefs.danmaku_seconds));
        if prefs.subtitle_font_file.is_empty() {
            self.subtitle_font_family = None;
        }
        if prefs.danmaku_font_file.is_empty() {
            self.danmaku_font_family = None;
        }
        pholix_ui::i18n::apply_language(&prefs.language);
        save_settings(prefs);
        self.sync_cast_receive();
        self.pump_cast_receive();
    }

    /// 数据维护类动作：重载配置、清空记录、备份导入导出。
    fn handle_settings_maintenance(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::ReloadConfig => {
                self.reload_config();
            }
            SettingsAction::ClearHistory => {
                self.history_db.clear_history();
                self.history_state = None;
            }
            SettingsAction::ClearFavorites => {
                self.history_db.clear_favorites();
                self.favorites_state = None;
            }
            SettingsAction::ExportBackup => {
                self.export_backup();
            }
            _ => {
                self.import_backup();
            }
        }
    }

    /// 文本类设置：打开对应的输入页。
    fn handle_settings_text(&mut self, action: SettingsAction) {
        let prefs = self.settings.settings();
        self.text_edit = Some(match action {
            SettingsAction::ConfigUrl => TextSettingState::config_url(&prefs.config_url),
            SettingsAction::UserAgent => TextSettingState::user_agent(self.settings.user_agent()),
            _ => TextSettingState::danmaku_api_url(&prefs.danmaku_api_url),
        });
    }

    /// 字体选择：把目标槽位交给系统文件选择。
    fn handle_settings_font(&mut self, action: SettingsAction) {
        self.pending_font_pick = Some(match action {
            SettingsAction::SubtitleFont => FontSlot::Subtitle,
            _ => FontSlot::Danmaku,
        });
    }

    /// 页面类动作：打开只有浏览、没有输入的子页。
    fn handle_settings_page(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::SubtitleKeys => {
                self.keys = Some(SubtitleKeysState::new(&self.settings.settings()));
                self.screen = Screen::Keys;
            }
            SettingsAction::SubtitleServices => {
                self.subtitle_services = Some(SubtitleServicesState::new(self.settings.settings()));
                self.screen = Screen::SubtitleServices;
            }
            SettingsAction::TranslationServices => {
                self.translation_services =
                    Some(TranslationServicesState::new(self.settings.settings()));
                self.sync_chatgpt_views();
                self.screen = Screen::TranslationServices;
            }
            SettingsAction::Plugins => self.open_plugins(),
            SettingsAction::Cast => {
                self.screen = Screen::Cast;
                self.cast.searching = true;
                self.cast.status.clear();
                self.cast_rx = Some(spawn_cast_search(self.wake.0.clone()));
                self.start_cast_poll();
            }
            _ => {
                self.check_update(true);
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn cast_url(&mut self) -> String {
        self.episode_url.clone()
    }

    /// 起一个远端进度轮询；重复调用会替换旧线程。
    fn start_cast_poll(&mut self) {
        let Some(device) = self.cast.active.clone() else {
            return;
        };
        self.cast_poll = Some(spawn_cast_position(device.av_control, self.wake.0.clone()));
    }
}

/// 弹幕横向行程（逻辑像素）：从右侧进入，到左侧完全离场。
/// 遥控日志最多保留的条数。
const LOG_CAPACITY: usize = 200;
const DANMAKU_TRAVEL: f32 = 1200.0;

/// 播放舞台高度；弹幕层与视频共用这个高度。
const PLAYER_STAGE_HEIGHT: f32 = 300.0;

/// 滚动弹幕的横坐标；`age` 为已出现的秒数。
/// 优先第一条能识别的插件弹幕源；都不识别时用播放地址。
fn is_danmaku_source(url: &str) -> bool {
    url.starts_with("spider://") || pholix_danmaku::Source::for_url(url).is_some()
}

/// 弹幕库搜索关键词：与 TV `DanmakuApi` 一样先繁转简（`Trans.t2s`）。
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

/// 滚动弹幕轨道数；舞台高 300pt，每行 30pt，留出顶部固定弹幕的空间。
const DANMAKU_LANES: usize = 7;
/// 两段滚动弹幕之间的最小水平间隔（逻辑像素）。
const DANMAKU_GAP: f32 = 24.0;
/// 同屏最多绘制条数；对齐 TV `DanmakuSetting.getMaxOnScreen` 默认值。
const DANMAKU_MAX_ON_SCREEN: usize = 150;

/// 把弹幕画在视频上方；顶部/底部固定弹幕居中，其余横向滚动。
#[derive(Debug, Clone, Copy)]
struct DanmakuView {
    scale: u8,
    alpha: u8,
    seconds: f64,
    show_scroll: bool,
    show_top: bool,
    show_bottom: bool,
    family: Option<tok::Family>,
}

/// 水平拖动满宽对应多少秒（短视频按总时长，长视频最多 180 秒）。
const DRAG_SEEK_SPAN: f64 = 180.0;

/// 水平拖动换算的目标时间；直播（无总时长）或零宽返回 `None`。
fn drag_seek_target(start: f64, dx: f32, width: f32, duration: Option<f64>) -> Option<f64> {
    let duration = duration.filter(|duration| *duration > 0.0)?;
    if width <= 0.0 {
        return None;
    }
    let span = duration.min(DRAG_SEEK_SPAN);
    let target = start + f64::from(dx) / f64::from(width) * span;
    Some(target.clamp(0.0, duration))
}

/// 进度条横向位置换算的播放时间。
fn scrub_target(x: f32, width: f32, duration: Option<f64>) -> Option<f64> {
    let duration = duration.filter(|duration| *duration > 0.0)?;
    if width <= 0.0 {
        return None;
    }
    Some(f64::from((x / width).clamp(0.0, 1.0)) * duration)
}

/// `mm:ss`，超过一小时用 `h:mm:ss`。
fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let (hours, minutes, secs) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

/// 垂直拖动换算的音量：满高为 0..1。
fn drag_volume_target(start: f32, dy: f32, height: f32) -> f32 {
    if height <= 0.0 {
        return start;
    }
    (start - dy / height).clamp(0.0, 1.0)
}

/// 播放页拖动：水平快进/快退（松手才 seek），垂直调音量。
/// 暂停或继续播放。
fn toggle_playback(state: &AppState) {
    if let Some(clip) = state.media.as_ref() {
        if clip.state() == rune::PlayerState::Playing {
            clip.pause();
        } else {
            clip.play();
        }
    }
}

/// TV `Result.needParse`：配置 `flags` 命中的线路即使返回了地址也交给解析服务。
fn needs_parse(play: &VodResult, flags: &[String]) -> bool {
    play.parse == Some(1)
        || play.jx == Some(1)
        || (play.play_url.is_empty() && flags.iter().any(|flag| flag == &play.flag))
}

/// 网页解析的 jxs：配置里所有非 type 1 的解析站地址，`;` 连接（TV 的 `Parse.getJxs`）。
///
/// 播放载荷点名了某个解析站（`jx_from`）时先取同名站；没有同名站再退回全部，
/// 与 type 1 服务的回落规则一致。
fn web_jxs(parses: &[Parse], jx_from: &str) -> Option<String> {
    let candidates = |named: bool| {
        parses
            .iter()
            .filter(|parse| parse.kind != Some(1))
            .filter(|parse| !parse.url.trim().is_empty())
            .filter(move |parse| !named || parse.name == jx_from)
            .map(|parse| parse.url.trim())
            .collect::<Vec<_>>()
    };
    let named = candidates(true);
    let urls = if named.is_empty() {
        candidates(false)
    } else {
        named
    };
    (!urls.is_empty()).then(|| urls.join(";"))
}

/// 播放页片头/片尾按钮文案：手写值显示时长，自动模式显示「自动」。
fn skip_label(label: &str, automatic: &str, value_ms: i64) -> String {
    if value_ms > 0 {
        format!("{label} {}", clock(value_ms as f64 / 1000.0))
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

/// 默认更新仓库（GitHub `owner/name`）；可用 `PHOLIX_UPDATE_REPO` 覆盖。
const DEFAULT_UPDATE_REPO: &str = "andeya/pholix";

/// 当前更新仓库。
fn update_repo() -> String {
    std::env::var("PHOLIX_UPDATE_REPO")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_UPDATE_REPO.to_owned())
}

/// 当前平台对应的更新资产名；可用 `PHOLIX_UPDATE_ASSET` 覆盖。
fn update_asset() -> String {
    if let Ok(asset) = std::env::var("PHOLIX_UPDATE_ASSET") {
        let asset = asset.trim();
        if !asset.is_empty() {
            return asset.to_owned();
        }
    }
    #[cfg(target_os = "android")]
    {
        return pholix_platform::update::apk_asset_name(android_abi());
    }
    #[cfg(target_os = "ios")]
    {
        return "Pholix-ios.zip".to_owned();
    }
    #[cfg(target_os = "macos")]
    {
        return "Pholix-macos.zip".to_owned();
    }
    #[cfg(target_os = "windows")]
    {
        return "Pholix-windows.zip".to_owned();
    }
    #[cfg(target_os = "linux")]
    {
        return "Pholix-linux.tar.gz".to_owned();
    }
    #[allow(unreachable_code)]
    "Pholix-web.zip".to_owned()
}

/// Android ABI 名（与 `rune-pkg` 产物一致）。
#[cfg(target_os = "android")]
fn android_abi() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64-v8a",
        "arm" => "armeabi-v7a",
        "x86_64" => "x86_64",
        "x86" => "x86",
        _ => "arm64-v8a",
    }
}

/// 更新包缓存目录。
#[cfg(not(target_arch = "wasm32"))]
fn update_dir() -> std::path::PathBuf {
    catalog::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("updates")
}

/// Key::PageDown 在各屏幕上的移动。
fn key_page_down(state: &mut AppState) -> bool {
    match state.screen {
        Screen::List => state.load_more(),
        Screen::Detail => state
            .detail
            .as_mut()
            .is_some_and(|detail| detail.move_episode(true)),
        Screen::Player => state.step_episode(true),
        _ => false,
    }
}

/// Key::PageUp 在各屏幕上的移动。
fn key_page_up(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Detail => state
            .detail
            .as_mut()
            .is_some_and(|detail| detail.move_episode(false)),
        Screen::Player => state.step_episode(false),
        _ => false,
    }
}

/// 播放偏好里可用单键翻转的两项。
#[derive(Clone, Copy)]
pub(crate) enum PlayPref {
    Subtitle,
    Danmaku,
}

fn toggle_play_pref(state: &mut AppState, pref: PlayPref) -> bool {
    let flag = match pref {
        PlayPref::Subtitle => &mut state.subtitle_on,
        PlayPref::Danmaku => &mut state.danmaku_on,
    };
    *flag = !*flag;
    state.persist_play_prefs();
    true
}

fn setup(state: &mut AppState, waker: Waker) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        ensure_proxy_server(state.spider_tx.clone());
        install_dialog_handler(state.dialog_tx.clone(), waker.clone());
        install_web_handler(state.web_tx.clone(), waker.clone());
        install_toast_handler();
    }
    state.wake = Wake(Some(waker));
}

/// 应用自定义 UA：原生客户端与插件 `getUserAgent` 同步；Web 只能记录（浏览器禁止改 UA 头）。
fn apply_user_agent(value: &str) {
    pholix_net::set_user_agent(value);
    #[cfg(not(target_arch = "wasm32"))]
    {
        static INSTALLED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        INSTALLED.get_or_init(|| {
            pholix_js::set_user_agent_handler(Some(Arc::new(pholix_net::user_agent)));
        });
    }
}

/// 把插件线程的 `host.dialog` 接到 UI：请求进队列，线程阻塞等待用户结果或回调指令。
#[cfg(not(target_arch = "wasm32"))]
fn install_dialog_handler(tx: mpsc::Sender<DialogRequest>, waker: Waker) {
    let tx = Arc::new(std::sync::Mutex::new(tx));
    let plain_tx = Arc::clone(&tx);
    let plain_waker = waker.clone();
    pholix_js::set_dialog_handler(Some(Arc::new(move |options: &str| {
        let (reply, response) = mpsc::channel();
        {
            let tx = plain_tx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if tx
                .send(DialogRequest {
                    options: options.to_owned(),
                    reply: Some(reply),
                    session: None,
                })
                .is_err()
            {
                return None;
            }
        }
        plain_waker();
        response.recv().ok().flatten()
    })));
    pholix_js::set_dialog_session_handler(Some(Arc::new(
        move |options: &str, _id: &str, session: DialogSession| {
            let tx = tx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if tx
                .send(DialogRequest {
                    options: options.to_owned(),
                    reply: None,
                    session: Some(session),
                })
                .is_err()
            {
                return false;
            }
            drop(tx);
            waker();
            true
        },
    )));
}

/// 把插件 `host.toast` 接到系统通知；通知不可用时保持只写日志缓冲。
#[cfg(not(target_arch = "wasm32"))]
fn install_toast_handler() {
    pholix_js::set_toast_handler(Some(Arc::new(|message: &str| {
        if pholix_platform::notify::available() {
            pholix_platform::notify::post(
                "pholix-plugin-toast",
                pholix_ui::t!("plugins.toast_title"),
                message,
            );
        }
    })));
}

/// 把插件线程的 `host.openWeb` 接到 UI：校验并投递登录页，立即返回是否受理。
#[cfg(not(target_arch = "wasm32"))]
fn install_web_handler(tx: mpsc::Sender<String>, waker: Waker) {
    let tx = Arc::new(std::sync::Mutex::new(tx));
    pholix_js::set_web_handler(Some(Arc::new(move |options: &str| {
        let Some(url) = pholix_js::web_url(options) else {
            return false;
        };
        let tx = tx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if tx.send(url).is_err() {
            return false;
        }
        drop(tx);
        waker();
        true
    })));
}

/// 遥控地址里的随机 token；只防误触，不代替局域网访问控制。
#[cfg(not(target_arch = "wasm32"))]
fn remote_token() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    format!("{nanos:x}{:x}", std::process::id())
}

/// `/spider-api` 调试接口的宿主：读取 JS 插件源码并创建 `JsSpider`。
#[cfg(not(target_arch = "wasm32"))]
struct SpiderDebugHost {
    play: mpsc::Sender<String>,
}

#[cfg(not(target_arch = "wasm32"))]
enum DebugSpider {
    Js(pholix_js::spider::JsSpider),
    Py(pholix_py::PySpider),
}

#[cfg(not(target_arch = "wasm32"))]
struct SpiderDebugInstance {
    spider: DebugSpider,
}

#[cfg(not(target_arch = "wasm32"))]
impl pholix_server::spider::SpiderInstance for SpiderDebugInstance {
    fn invoke(
        &mut self,
        method: &str,
        args: &str,
        timeout: std::time::Duration,
    ) -> Result<String, String> {
        match &self.spider {
            DebugSpider::Js(spider) => spider
                .invoke(method, args, Some(timeout))
                .map_err(|error| error.to_string()),
            // rustpython 无法中断执行，`timeout` 只对 JS 插件生效。
            DebugSpider::Py(spider) => spider
                .invoke(method, args)
                .map_err(|error| error.to_string()),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl pholix_server::spider::SpiderHost for SpiderDebugHost {
    fn root(&self) -> String {
        catalog::data_dir().map_or_else(String::new, |dir| dir.display().to_string())
    }

    fn history_root(&self) -> String {
        catalog::data_dir().map_or_else(String::new, |dir| {
            dir.join("cache")
                .join("spider-source-history")
                .display()
                .to_string()
        })
    }

    fn load(
        &self,
        api: &str,
        ext: &str,
        timeout: std::time::Duration,
    ) -> Result<pholix_server::spider::LoadedSpider, String> {
        let source = spider_debug_source(api)?;
        if pholix_server::spider::crawler_path(api).ends_with(".py") {
            let spider = pholix_py::PySpider::spawn(
                &source,
                pholix_py::PySpiderOptions {
                    api: api.to_owned(),
                    init: Some(catalog::convert_url(ext)),
                },
            )
            .map_err(|error| error.to_string())?;
            return Ok(pholix_server::spider::LoadedSpider::new(
                Box::new(SpiderDebugInstance {
                    spider: DebugSpider::Py(spider),
                }),
                pholix_server::spider::SpiderCancel::new(|| {}),
            ));
        }
        let url = catalog::convert_url(api);
        let spider = pholix_js::spider::JsSpider::spawn(
            &source,
            pholix_js::spider::JsSpiderOptions {
                site_key: String::new(),
                local_dir: catalog::data_dir(),
                init: Some(catalog::convert_url(ext)),
                url,
                timeout,
            },
        )
        .map_err(|error| error.to_string())?;
        let cancel = spider.cancel_token();
        Ok(pholix_server::spider::LoadedSpider::new(
            Box::new(SpiderDebugInstance {
                spider: DebugSpider::Js(spider),
            }),
            pholix_server::spider::SpiderCancel::new(move || cancel.cancel()),
        ))
    }

    fn play(&self, url: &str) -> bool {
        self.play.send(url.to_owned()).is_ok()
    }
}

/// 调试插件源码：`file://` 或绝对路径读本机文件，其余按 HTTP(S) 下载。
#[cfg(not(target_arch = "wasm32"))]
fn spider_debug_source(api: &str) -> Result<String, String> {
    let path = api
        .strip_prefix("file://")
        .or_else(|| api.starts_with('/').then_some(api));
    if let Some(path) = path {
        return std::fs::read_to_string(path)
            .map_err(|error| pholix_ui::tf!("plugins.read_source_failed", ("error", &error)));
    }
    catalog::fetch_text(&catalog::convert_url(api))
        .ok_or_else(|| pholix_ui::t!("plugins.download_source_failed").to_owned())
}

/// 启动 `/proxy` 服务并把基址交给 JS 宿主；进程内只启动一次。
#[cfg(not(target_arch = "wasm32"))]
fn ensure_proxy_server(spider_play: mpsc::Sender<String>) {
    use std::sync::{Arc, OnceLock};

    static SERVER: OnceLock<pholix_server::Server> = OnceLock::new();
    if SERVER.get().is_some() || !pholix_js::proxy_local_base().is_empty() {
        return;
    }
    let cache = Arc::new(pholix_server::cache::CacheStore::open(
        catalog::data_dir().map(|dir| dir.join("cache.json")),
    ));
    let images = Arc::new(pholix_server::image::ImageCache::new());
    let data_dir = catalog::data_dir();
    let ocr = data_dir
        .as_ref()
        .map(|dir| pholix_ocr::Engine::new(pholix_ocr::models_dir(dir)));
    let local = data_dir
        .clone()
        .map(pholix_server::local::LocalService::new);
    let uploads = data_dir.clone().map(|dir| {
        let storage = dir.join("cache").join("uploads");
        pholix_server::upload::UploadService::new(dir, storage)
    });
    let downloads = data_dir.map(pholix_server::download::DownloadManager::new);
    let spider_host: Arc<dyn pholix_server::spider::SpiderHost> =
        Arc::new(SpiderDebugHost { play: spider_play });
    let spider = Arc::new(pholix_server::spider::SpiderTestService::new(spider_host));
    let assets =
        pholix_server::local::StaticAssets::new(pholix_js::embedded_assets(), "index.html");
    let handler = Arc::new(
        move |request: pholix_server::Request| -> pholix_server::Response {
            if request.path == "/cache" {
                pholix_server::cache::handle(&request, &cache)
            } else if let Some(response) = local.as_ref().and_then(|local| local.handle(&request)) {
                response
            } else if let Some(response) = uploads
                .as_ref()
                .and_then(|uploads| uploads.handle(&request))
            {
                response
            } else if let Some(response) = pholix_server::parse::handle(&request) {
                response
            } else if let Some(response) = pholix_server::image::handle(&request, &images) {
                response
            } else if let Some(response) = pholix_server::ocr::handle(&request, ocr.as_ref()) {
                response
            } else if let Some(response) = pholix_server::log::handle(&request) {
                response
            } else if let Some(response) = pholix_server::tvbus::handle(&request) {
                response
            } else if let Some(response) = downloads
                .as_ref()
                .and_then(|downloads| downloads.handle(&request))
            {
                response
            } else if request.path == "/proxy" {
                catalog::handle_proxy(&request)
            } else if let Some(response) = spider.handle(&request) {
                response
            } else {
                assets.serve(&request)
            }
        },
    );
    if let Ok(server) = pholix_server::serve_on(("0.0.0.0", 0), handler) {
        let port = server.addr().port();
        let lan = pholix_dlna::host::local_ipv4();
        pholix_js::set_proxy_bases(
            format!("http://127.0.0.1:{port}/"),
            format!("http://{lan}:{port}/"),
        );
        let _ = SERVER.set(server);
    }
}

/// 换源续播位置：前 3 秒视为从头，片尾前 5 秒封顶，避免新源立即结束。
fn resume_position_ms(position: f64, duration: Option<f64>) -> i64 {
    if !position.is_finite() || position < 3.0 {
        return 0;
    }
    let limit = duration
        .filter(|value| value.is_finite() && *value > 0.0)
        .map_or(f64::INFINITY, |value| (value - 5.0).max(0.0));
    (position.min(limit).max(0.0) * 1000.0) as i64
}

/// 换源候选的稳定键：站点与影片 id 可能在不同站重复。
fn source_key(site: &Site, vod_id: &str) -> String {
    format!("{}\u{0}{vod_id}", site.key)
}

/// 过滤自动换源结果：片名完全一致、非当前片、未失败过。
fn source_fallback_hits(
    hits: Vec<catalog::SearchHit>,
    keyword: &str,
    current_site: &str,
    current_id: &str,
    failed: &std::collections::BTreeSet<String>,
) -> Vec<catalog::SearchHit> {
    hits.into_iter()
        .filter(|hit| hit.vod.vod_name == keyword)
        .filter(|hit| !(hit.site.key == current_site && hit.vod.vod_id == current_id))
        .filter(|hit| !failed.contains(&source_key(&hit.site, &hit.vod.vod_id)))
        .collect()
}

/// 新源里接同一集：先精确匹配剧集名，再包含匹配，最后取第一条非空线路的第一集。
fn fallback_episode_indices(
    flags: &[pholix_core::model::Flag],
    wanted: &str,
) -> Option<(usize, usize)> {
    if !wanted.is_empty() {
        for (flag, item) in flags.iter().enumerate() {
            if let Some(index) = item
                .episodes
                .iter()
                .position(|episode| episode.name == wanted)
            {
                return Some((flag, index));
            }
        }
        for (flag, item) in flags.iter().enumerate() {
            if let Some(index) = item
                .episodes
                .iter()
                .position(|episode| episode.name.contains(wanted))
            {
                return Some((flag, index));
            }
        }
    }
    flags
        .iter()
        .enumerate()
        .find(|(_, item)| !item.episodes.is_empty())
        .map(|(flag, _)| (flag, 0))
}

/// 深链 `pholix://play?url=<编码地址>&title=<编码标题>`；也接受直接打开的 http(s) 地址。
fn parse_open_url(url: &str) -> Result<(String, String), String> {
    let url = url.trim();
    if playable_media_url(url) {
        return Ok((
            url.to_owned(),
            pholix_ui::t!("app.external_title").to_owned(),
        ));
    }
    let Some(rest) = url
        .get(.."pholix://".len())
        .filter(|prefix| prefix.eq_ignore_ascii_case("pholix://"))
        .map(|_| &url["pholix://".len()..])
    else {
        return Err(pholix_ui::t!("app.link_unsupported").to_owned());
    };
    let (action, query) = rest.split_once('?').unwrap_or((rest, ""));
    if !action.trim_end_matches('/').eq_ignore_ascii_case("play") {
        return Err(pholix_ui::t!("app.link_action_unsupported").to_owned());
    }
    let params = pholix_core::query::parse_query(query);
    let target = params.get("url").map_or("", |value| value.trim());
    if !playable_media_url(target) {
        return Err(pholix_ui::t!("app.link_missing_url").to_owned());
    }
    let title = params
        .get("title")
        .map_or("", |value| value.trim())
        .chars()
        .filter(|ch| !ch.is_control())
        .take(100)
        .collect::<String>();
    let title = if title.is_empty() {
        pholix_ui::t!("app.share_title").to_owned()
    } else {
        title
    };
    Ok((target.to_owned(), title))
}

/// 从分享文本里取出第一个 http(s) 地址，去掉尾随标点与引号。
fn sniff_play_url(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let start = [lower.find("https://"), lower.find("http://")]
        .into_iter()
        .flatten()
        .min()?;
    let rest = &text[start..];
    let end = rest
        .find(|ch: char| {
            ch.is_whitespace()
                || matches!(
                    ch,
                    '"' | '\''
                        | '<'
                        | '>'
                        | '，'
                        | '。'
                        | '、'
                        | '；'
                        | '：'
                        | '！'
                        | '？'
                        | '）'
                        | '】'
                        | '」'
                )
        })
        .unwrap_or(rest.len());
    let candidate = rest[..end].trim_end_matches(|ch: char| {
        matches!(
            ch,
            ',' | '.'
                | ';'
                | ':'
                | '!'
                | '?'
                | ')'
                | ']'
                | '}'
                | '，'
                | '。'
                | '；'
                | '：'
                | '！'
                | '？'
                | '）'
                | '】'
                | '」'
        )
    });
    (candidate.len() > "https://".len()
        && candidate
            .split_once("://")
            .is_some_and(|(_, rest)| !rest.is_empty())
        && playable_media_url(candidate))
    .then(|| candidate.to_owned())
}

/// 系统把链接交给应用（`App::on_open_url`）：解析 `pholix://` 深链或 http(s) 地址并起播。
fn on_open_url(state: &mut AppState, url: &str, _tx: &mut Tx) {
    match parse_open_url(url) {
        Ok((target, title)) => {
            state.push_log(pholix_ui::tf!("log.deeplink", ("target", &target)));
            state.play_external(&target, &title);
        }
        Err(error) => state.set_error(pholix_ui::tf!("app.open_link_failed", ("error", &error))),
    }
}

/// 其他应用分享进来的内容（`App::on_share`）：取文本里的 http(s) 地址并起播。
fn on_share(state: &mut AppState, content: rune::SharedContent, _tx: &mut Tx) {
    let text = content.text.unwrap_or_default();
    let Some(url) = sniff_play_url(&text) else {
        if !content.files.is_empty() {
            state.set_error(pholix_ui::t!("app.share_files_unsupported"));
        } else {
            state.set_error(pholix_ui::t!("app.share_no_url"));
        }
        return;
    };
    let title = content
        .subject
        .map(|subject| {
            subject
                .chars()
                .filter(|ch| !ch.is_control())
                .take(100)
                .collect::<String>()
        })
        .filter(|subject| !subject.trim().is_empty())
        .unwrap_or_else(|| pholix_ui::t!("app.share_title").to_owned());
    state.push_log(pholix_ui::tf!("log.share", ("url", &url)));
    state.play_external(&url, &title);
}

fn spec(init: fn() -> AppState) -> AppSpec<AppState> {
    AppSpec {
        scenes: &[
            ("home", |_s: &mut AppState| {}),
            // 取证：真机/模拟器上验证系统 WebView 能挂进 `NativeView` 并拦到播放地址。
            // `PHOLIX_JXS` 指向解析站（拼在 `url` 前的绝对地址），首帧再启动（本地服务已起）。
            #[cfg(any(
                target_os = "macos",
                target_os = "windows",
                target_os = "linux",
                target_os = "ios"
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
                    vod_director: "导演".to_owned(),
                    vod_actor: "主演甲 / 主演乙".to_owned(),
                    vod_content: "详情页示例简介，用于检查封面、线路与剧集的布局。".to_owned(),
                    vod_play_from: "线路A$$$线路B".to_owned(),
                    vod_play_url:
                        "第1集$https://example.com/1.m3u8#第2集$https://example.com/2.m3u8$$$第1集$https://example.com/b1.m3u8"
                            .to_owned(),
                    ..pholix_core::model::Vod::default()
                });
                let cache = rune::ImageCache::new(Arc::new(|| {}));
                detail.set_cover(cache.load(&include_bytes!("../assets/icon-256.png")[..]));
                s.detail = Some(detail);
                s.screen = Screen::Detail;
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
            ("live", |s: &mut AppState| {
                s.open_live();
            }),
            ("media", |s: &mut AppState| {
                s.ensure_media();
            }),
            ("player", |s: &mut AppState| {
                s.ensure_media();
                s.screen = Screen::Player;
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
            ("config", |s: &mut AppState| {
                s.open_settings();
                s.settings.select(13);
                s.settings.activate();
                s.handle_settings_action();
            }),
            ("keys", |s: &mut AppState| {
                s.keys = Some(SubtitleKeysState::new(&s.settings.settings()));
                s.screen = Screen::Keys;
            }),
            ("ua", |s: &mut AppState| {
                s.open_settings();
                s.settings.select(26);
                s.settings.activate();
                s.handle_settings_action();
            }),
            ("history", |s: &mut AppState| {
                let record = |name: &str, position: i64| pholix_store::model::HistoryRecord {
                    key: format!("https://example.com/{name}"),
                    vod_name: Some(name.to_owned()),
                    position,
                    ..pholix_store::model::HistoryRecord::default()
                };
                s.history_state = Some(HistoryState::new(vec![
                    record("示例影片一", 1_840_000),
                    record("示例影片二", 30_000),
                    record("示例影片三", 0),
                ]));
                s.screen = Screen::History;
            }),
            ("favorites", |s: &mut AppState| {
                let keep = |kind: i32, site: &str, name: &str| pholix_store::model::KeepRecord {
                    key: format!("{site}/{name}"),
                    site_name: Some(site.to_owned()),
                    vod_name: Some(name.to_owned()),
                    kind,
                    ..pholix_store::model::KeepRecord::default()
                };
                s.favorites_state = Some(FavoritesState::new(vec![
                    keep(0, "站点甲", "示例影片一"),
                    keep(0, "站点乙", "示例影片二"),
                    keep(1, "", "CCTV1"),
                    keep(1, "", "CCTV2"),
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
                s.settings.select(25);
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
                });
                s.web_back = Screen::Home;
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
    if let Ok(name) = std::env::var("PHOLIX_SCENE")
        && let Some((_, setup)) = spec(AppState::default)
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
    App::new(spec(initial_state))
        .on_open_url(on_open_url)
        .on_share(on_share)
}

/// 启动桌面/移动端事件循环。
pub fn run() {
    #[cfg(not(target_arch = "wasm32"))]
    rune::url_schemes(["pholix"]);
    app().run();
}

#[cfg(test)]

#[cfg(test)]
mod tests;
