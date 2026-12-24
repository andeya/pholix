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
enum FontSlot {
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
    let cues = pholix_subtitle::parse(&pholix_subtitle::decode(bytes), format)?;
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
enum UpdateEvent {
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

impl HistoryState {
    fn new(records: Vec<pholix_store::model::HistoryRecord>) -> Self {
        let cursor = pholix_ui::ListCursor::new(records.len());
        let covers = vec![None; records.len()];
        Self {
            records,
            covers,
            cursor,
        }
    }

    fn set_cover(&mut self, index: usize, cover: rune::Image) -> bool {
        let Some(slot) = self.covers.get_mut(index) else {
            return false;
        };
        *slot = Some(cover);
        true
    }

    fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    fn selected(&self) -> Option<&pholix_store::model::HistoryRecord> {
        self.cursor
            .selected()
            .and_then(|index| self.records.get(index))
    }

    fn selection_key(&self) -> Option<String> {
        self.cursor
            .selected()
            .map(|index| format!("history-{index}"))
    }

    /// 删除当前项并返回其 key。
    fn remove_selected(&mut self) -> Option<String> {
        let index = self.cursor.selected()?;
        if index >= self.records.len() {
            return None;
        }
        let record = self.records.remove(index);
        self.cursor.reset(self.records.len());
        Some(record.key)
    }

    fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    fn view(&self, theme: &pholix_ui::Theme) -> El {
        if self.records.is_empty() {
            return status_page(
                theme,
                pholix_ui::t!("history.title"),
                pholix_ui::t!("history.empty"),
                "history-empty",
            );
        }
        let cards = self
            .records
            .iter()
            .enumerate()
            .map(|(index, record)| {
                let name = record
                    .vod_name
                    .as_deref()
                    .unwrap_or(pholix_ui::t!("history.unknown"));
                let progress = format_seconds(record.position / 1000);
                pholix_ui::poster_card(
                    name,
                    Some(&progress),
                    self.covers.get(index).and_then(Option::as_ref),
                    self.cursor.selected() == Some(index),
                    format!("history-{index}"),
                    theme,
                    pholix_ui::Tap::History(index),
                )
            })
            .collect();
        let body = col()
            .key("history")
            .gap(12.0)
            .child(pholix_ui::poster_grid(
                cards,
                pholix_ui::responsive::current_columns(),
            ))
            .child(row().w_full().justify_center().child(pholix_ui::tap_button(
                pholix_ui::t!("history.delete"),
                "history-delete".to_owned(),
                theme,
                pholix_ui::Tap::HistoryDelete,
            )))
            .child(
                text(pholix_ui::t!("history.help"))
                    .key("history-help")
                    .w_full()
                    .wrap()
                    .font(type_::LABEL)
                    .color(theme.kit().c.text_muted),
            );
        pholix_ui::page(pholix_ui::t!("history.title"), theme, body)
    }
}

/// 收藏列表。
#[derive(Debug, Default)]
struct FavoritesState {
    records: Vec<pholix_store::model::KeepRecord>,
    covers: Vec<Option<rune::Image>>,
    cursor: pholix_ui::ListCursor,
}

impl FavoritesState {
    fn selection_key(&self) -> Option<String> {
        self.cursor
            .selected()
            .map(|index| format!("favorite-{index}"))
    }

    fn new(records: Vec<pholix_store::model::KeepRecord>) -> Self {
        let cursor = pholix_ui::ListCursor::new(records.len());
        let covers = vec![None; records.len()];
        Self {
            records,
            covers,
            cursor,
        }
    }

    fn set_cover(&mut self, index: usize, cover: rune::Image) -> bool {
        let Some(slot) = self.covers.get_mut(index) else {
            return false;
        };
        *slot = Some(cover);
        true
    }

    fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    fn selected(&self) -> Option<&pholix_store::model::KeepRecord> {
        self.cursor
            .selected()
            .and_then(|index| self.records.get(index))
    }

    /// 删除当前项并返回其 key。
    fn remove_selected(&mut self) -> Option<String> {
        let index = self.cursor.selected()?;
        if index >= self.records.len() {
            return None;
        }
        let record = self.records.remove(index);
        self.cursor.reset(self.records.len());
        Some(record.key)
    }

    fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    fn view(&self, theme: &pholix_ui::Theme) -> El {
        if self.records.is_empty() {
            return status_page(
                theme,
                pholix_ui::t!("favorites.title"),
                pholix_ui::t!("favorites.empty"),
                "favorites-empty",
            );
        }
        let mut body = col().key("favorites").gap(12.0);
        let mut section = None;
        let mut section_cards = Vec::new();
        let columns = pholix_ui::responsive::current_columns();
        // 同一 kind 的收藏连续排列；换组时先把上一组落成海报墙，再写新分节标题。
        fn flush(cards: &mut Vec<El>, body: El, columns: usize) -> El {
            if cards.is_empty() {
                return body;
            }
            body.child(pholix_ui::poster_grid(std::mem::take(cards), columns))
        }
        for (index, record) in self.records.iter().enumerate() {
            if section != Some(record.kind) {
                body = flush(&mut section_cards, body, columns);
                section = Some(record.kind);
                body = body.child(pholix_ui::section_header(
                    &format!("favorites-section-{}", record.kind),
                    if record.kind == 1 {
                        pholix_ui::t!("live.title")
                    } else {
                        pholix_ui::t!("favorites.section_vod")
                    },
                    None,
                    theme,
                ));
            }
            let name = record
                .vod_name
                .as_deref()
                .unwrap_or(pholix_ui::t!("history.unknown"));
            let site = record.site_name.as_deref().unwrap_or("");
            let subtitle = if record.kind == 1 || site.is_empty() {
                None
            } else {
                Some(site)
            };
            section_cards.push(pholix_ui::poster_card(
                name,
                subtitle,
                self.covers.get(index).and_then(Option::as_ref),
                self.cursor.selected() == Some(index),
                format!("favorite-{index}"),
                theme,
                pholix_ui::Tap::Favorite(index),
            ));
        }
        body = flush(&mut section_cards, body, columns);
        body = body.child(row().w_full().justify_center().child(pholix_ui::tap_button(
            pholix_ui::t!("history.delete"),
            "favorites-delete".to_owned(),
            theme,
            pholix_ui::Tap::FavoriteDelete,
        )));
        body = body.child(
            text(pholix_ui::t!("favorites.help"))
                .key("favorites-help")
                .w_full()
                .wrap()
                .font(type_::LABEL)
                .color(theme.kit().c.text_muted),
        );
        pholix_ui::page(pholix_ui::t!("favorites.title"), theme, body)
    }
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

impl EpgState {
    fn selection_key(&self) -> Option<String> {
        self.cursor.selected().map(|index| format!("epg-{index}"))
    }

    fn new(
        channel: pholix_live::model::Channel,
        catchup: Option<pholix_live::model::Catchup>,
        epg: Option<&pholix_live::epg::EpgChannel>,
        now_ms: i64,
    ) -> Self {
        let rows: Vec<EpgRow> = epg
            .map(|epg| {
                epg.programs
                    .iter()
                    .map(|program| EpgRow {
                        title: program.title.clone(),
                        start_ms: program.start_ms,
                        end_ms: program.end_ms,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let cursor = pholix_ui::ListCursor::new(rows.len());
        let mut state = Self {
            live_url: channel.urls.first().cloned().unwrap_or_default(),
            channel,
            catchup,
            rows,
            cursor,
            now_ms,
            pending: None,
        };
        if let Some(index) = state
            .rows
            .iter()
            .position(|row| row.start_ms <= now_ms && now_ms < row.end_ms)
        {
            let _ = state.cursor.select(index);
        }
        state
    }

    fn selected(&self) -> Option<&EpgRow> {
        self.cursor
            .selected()
            .and_then(|index| self.rows.get(index))
    }

    /// 频道级 EPG 到达后替换节目行；优先保留原选中节目，否则选中当前正在播的节目。
    fn apply_programs(&mut self, programs: Vec<pholix_live::epg::Program>) {
        self.now_ms = now_millis();
        let previous = self.selected().map(|row| (row.start_ms, row.title.clone()));
        self.rows = programs
            .into_iter()
            .map(|program| EpgRow {
                title: program.title,
                start_ms: program.start_ms,
                end_ms: program.end_ms,
            })
            .collect();
        self.cursor.reset(self.rows.len());
        let target = previous
            .and_then(|(start, title)| {
                self.rows
                    .iter()
                    .position(|row| row.start_ms == start && row.title == title)
            })
            .or_else(|| {
                self.rows
                    .iter()
                    .position(|row| row.start_ms <= self.now_ms && self.now_ms < row.end_ms)
            });
        if let Some(index) = target {
            let _ = self.cursor.select(index);
        }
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

    /// 已结束的节目需要时移模板；未配置时返回 `None`。
    fn catchup_url(&self, row: &EpgRow) -> Option<String> {
        let catchup = self.catchup.as_ref()?;
        if self.live_url.is_empty() {
            return None;
        }
        Some(catchup.format(&self.live_url, row.start_ms, row.end_ms))
    }

    fn view(&self, theme: &pholix_ui::Theme) -> El {
        let dark = theme.is_dark();
        let title = pholix_ui::tf!("epg.title", ("name", &self.channel.name));
        if self.rows.is_empty() {
            return status_page(theme, &title, pholix_ui::t!("app.epg_empty"), "epg-empty");
        }
        let mut body = col().key("epg").gap(6.0);
        for (index, row) in self.rows.iter().enumerate() {
            let status = if self.now_ms < row.start_ms {
                pholix_ui::t!("epg.not_started")
            } else if self.now_ms >= row.end_ms {
                if self.catchup.is_some() {
                    pholix_ui::t!("epg.catchup")
                } else {
                    pholix_ui::t!("epg.ended")
                }
            } else {
                pholix_ui::t!("epg.live")
            };
            let label = format!(
                "{}–{}  {}  {status}",
                pholix_live::epg::format_clock(row.start_ms),
                pholix_live::epg::format_clock(row.end_ms),
                row.title
            );
            body = body.child(pholix_ui::tap_row(
                &label,
                self.cursor.selected() == Some(index),
                format!("epg-{index}"),
                theme,
                pholix_ui::Tap::Epg(index),
            ));
        }
        let help = if self.catchup.is_some() {
            pholix_ui::t!("epg.help_catchup")
        } else {
            pholix_ui::t!("epg.help")
        };
        let body = body.child(
            text(help)
                .key("epg-help")
                .font(type_::LABEL)
                .color(tok::theme(dark).text_secondary),
        );
        pholix_ui::page(&title, theme, body)
    }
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
enum SubtitleCursor {
    SubtitleDb(pholix_subtitle::service::Query, u32),
    Assrt(pholix_subtitle::service::Query, u32),
}

type SubtitleMore = Option<SubtitleCursor>;

/// 一次在线字幕搜索的结果：字幕轨 + 下一页。
type SubtitleBatch = Result<(Vec<pholix_core::model::Sub>, SubtitleMore), String>;

/// 单条字幕轨拉取结果；zip 包返回包内全部文本轨，由宿主展开成多条轨道。
enum SubtitlePayload {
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
struct TranslationTask {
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

fn subtitle_client() -> Result<pholix_net::http::HttpClient, String> {
    pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| pholix_ui::tf!("subtitle.err_search_failed", ("error", &error)))
}

/// 字幕翻译目标语言：本地设置 → 配置 `targetLanguage` → 当前界面语言（TV `getTargetLanguage`）。
fn subtitle_translate_language(settings: &Settings) -> String {
    let local = settings.subtitle_translate_lang.trim();
    if let Some(language) = pholix_subtitle::translate::normalize_target_language(local) {
        return language.to_owned();
    }
    let configured = settings.config_translation.target_language.trim();
    if let Some(language) = pholix_subtitle::translate::normalize_target_language(configured) {
        return language.to_owned();
    }
    let locale = pholix_ui::i18n::current_locale();
    if locale.starts_with("zh-Hant") {
        "zh-TW".to_owned()
    } else if locale.starts_with("zh") {
        "zh-CN".to_owned()
    } else {
        "en".to_owned()
    }
}

fn search_shooter(
    query: &pholix_subtitle::service::Query,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) = send_subtitle_request(&client, &service::shooter_request(&query.title))?;
    Ok(service::parse_shooter(status, &text, &query.title)
        .map_err(|error| error.to_string())?
        .items)
}

fn search_xunlei(
    query: &pholix_subtitle::service::Query,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) = send_subtitle_request(&client, &service::xunlei_request(query))?;
    Ok(
        service::parse_xunlei(status, &text, &query.xunlei_keyword())
            .map_err(|error| error.to_string())?
            .items,
    )
}

fn search_subtitle_db_page(
    query: &pholix_subtitle::service::Query,
    offset: u32,
) -> Result<(Vec<pholix_subtitle::service::Item>, Option<u32>), String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) =
        send_subtitle_request(&client, &service::subtitle_db_request(query, offset, ""))?;
    let page = service::parse_subtitle_db(status, &text, offset, query)
        .map_err(|error| error.to_string())?;
    let next = (page.next_offset > 0).then_some(page.next_offset);
    Ok((page.items, next))
}

/// 字幕下载请求头：只有 SubSource 需要密钥。
#[cfg_attr(
    target_arch = "wasm32",
    allow(dead_code, reason = "wasm 暂未接入字幕下载")
)]
fn subtitle_download_headers(
    url: &str,
    subsource_key: &str,
) -> std::collections::BTreeMap<String, String> {
    let mut headers = std::collections::BTreeMap::new();
    if url.contains("api.subsource.net") && !subsource_key.trim().is_empty() {
        headers.insert("X-API-Key".to_owned(), subsource_key.trim().to_owned());
    }
    headers
}

/// 下载字幕正文；SubSource 的下载端点需要 `X-API-Key`。
fn fetch_subtitle_bytes(url: &str, subsource_key: &str) -> Result<Vec<u8>, String> {
    let client = subtitle_client()?;
    let options = pholix_net::options::RequestOptions {
        headers: subtitle_download_headers(url, subsource_key),
        ..pholix_net::options::RequestOptions::default()
    };
    client
        .execute(&pholix_net::http::Request {
            url: url.to_owned(),
            options,
        })
        .map(|response| response.body)
        .map_err(|error| error.to_string())
}

fn search_sub_source(
    query: &pholix_subtitle::service::Query,
    key: &str,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) =
        send_subtitle_request(&client, &service::sub_source_search_request(key, query))?;
    let Some(movie_id) = service::parse_sub_source_movies(status, &text, query)
        .map_err(|error| error.to_string())?
    else {
        return Ok(Vec::new());
    };
    let (status, text) =
        send_subtitle_request(&client, &service::sub_source_list_request(key, &movie_id))?;
    Ok(service::parse_sub_source(status, &text, query)
        .map_err(|error| error.to_string())?
        .items)
}

/// ASSRT 镜像站：按 host 顺序尝试，拿到第一条结果即停。
fn search_assrt_mirror(
    query: &pholix_subtitle::service::Query,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let mut error = pholix_ui::t!("subtitle.err_assrt_not_found").to_owned();
    for request in service::assrt_mirror_search_requests(&query.title) {
        match send_subtitle_request(&client, &request).and_then(|(status, text)| {
            service::parse_assrt_mirror(status, &text, &request.url)
                .map_err(|error| error.to_string())
        }) {
            Ok(page) if !page.items.is_empty() => return Ok(page.items),
            Ok(_) => {}
            Err(message) => error = message,
        }
    }
    Err(error)
}

/// 有 token 时走 ASSRT API：搜索页缺文件地址的条目再查详情补齐。
fn search_assrt_page(
    query: &pholix_subtitle::service::Query,
    token: &str,
    offset: u32,
) -> Result<(Vec<pholix_subtitle::service::Item>, Option<u32>), String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let mut last_error = pholix_ui::t!("subtitle.err_assrt_not_found").to_owned();
    for request in service::assrt_search_requests(token, query, offset) {
        match send_subtitle_request(&client, &request).and_then(|(status, text)| {
            service::parse_assrt_search(status, &text, offset).map_err(|error| error.to_string())
        }) {
            Ok(mut page) => {
                for index in 0..page.items.len().min(8) {
                    if !page.items[index].url.is_empty() {
                        continue;
                    }
                    if let Ok(detail) = fetch_assrt_detail(
                        &client,
                        token,
                        page.items[index].id,
                        &page.items[index].name,
                    ) {
                        page.items[index] = detail;
                    }
                }
                page.items.retain(|item| !item.url.is_empty());
                let next = (page.next_offset > 0).then_some(page.next_offset);
                return Ok((page.items, next));
            }
            Err(message) => last_error = message,
        }
    }
    // API 不可达时退回免密镜像页，至少还能拿到可直接下载的条目。
    search_assrt_mirror(query)
        .map(|items| (items, None))
        .map_err(|mirror| {
            if mirror.is_empty() {
                last_error
            } else {
                mirror
            }
        })
}

fn fetch_assrt_detail(
    client: &pholix_net::http::HttpClient,
    token: &str,
    id: u64,
    fallback_name: &str,
) -> Result<pholix_subtitle::service::Item, String> {
    use pholix_subtitle::service;
    let mut last_error = pholix_ui::t!("subtitle.err_assrt_detail_empty").to_owned();
    for request in service::assrt_detail_requests(token, id) {
        match send_subtitle_request(client, &request).and_then(|(status, text)| {
            service::parse_assrt_detail(status, &text, id, fallback_name)
                .map_err(|error| error.to_string())
        }) {
            Ok(page) => {
                if let Some(item) = page.items.into_iter().next() {
                    return Ok(item);
                }
            }
            Err(message) => last_error = message,
        }
    }
    Err(last_error)
}

fn search_gestdown(
    query: &pholix_subtitle::service::Query,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let Some(request) = service::gestdown_show_request(query) else {
        return Ok(Vec::new());
    };
    let client = subtitle_client()?;
    let (status, text) = send_subtitle_request(&client, &request)?;
    let Some(show_id) = service::parse_gestdown_shows(status, &text, &query.title)
        .map_err(|error| error.to_string())?
    else {
        return Ok(Vec::new());
    };
    let (status, text) = send_subtitle_request(
        &client,
        &service::gestdown_subtitle_request(&show_id, query),
    )?;
    Ok(service::parse_gestdown(status, &text, query)
        .map_err(|error| error.to_string())?
        .items)
}

fn search_subdl(
    query: &pholix_subtitle::service::Query,
    key: &str,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) = send_subtitle_request(&client, &service::subdl_request(key, query))?;
    Ok(service::parse_subdl(status, &text)
        .map_err(|error| error.to_string())?
        .items)
}

fn search_open_subtitles(
    query: &pholix_subtitle::service::Query,
    key: &str,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) =
        send_subtitle_request(&client, &service::open_subtitles_request(key, query))?;
    Ok(service::parse_open_subtitles(status, &text, query)
        .map_err(|error| error.to_string())?
        .items)
}

/// OpenSubtitles 下载接口：`file_id` → 真实 https 链接（TV `resolveOpenSubtitles`）。
fn resolve_open_subtitles_link(file_id: u64, key: &str, name: &str) -> Result<String, String> {
    use pholix_subtitle::service;
    let client = subtitle_client()?;
    let (status, text) = send_subtitle_request(
        &client,
        &service::open_subtitles_download_request(key, file_id),
    )?;
    let item = service::Item {
        id: file_id,
        name: name.to_owned(),
        url: String::new(),
        language: String::new(),
        service: service::Service::OpenSubtitles,
    };
    Ok(service::parse_open_subtitles_file(status, &text, &item)
        .map_err(|error| error.to_string())?
        .url)
}

fn search_subtis(
    query: &pholix_subtitle::service::Query,
) -> Result<Vec<pholix_subtitle::service::Item>, String> {
    use pholix_subtitle::service;
    if query.is_episode() {
        return Ok(Vec::new());
    }
    let client = subtitle_client()?;
    let (status, text) =
        send_subtitle_request(&client, &service::subtis_title_request(&query.title))?;
    let Some(slug) =
        service::parse_subtis_titles(status, &text).map_err(|error| error.to_string())?
    else {
        return Ok(Vec::new());
    };
    let (status, text) = send_subtitle_request(&client, &service::subtis_subtitle_request(&slug))?;
    Ok(service::parse_subtis(status, &text)
        .map_err(|error| error.to_string())?
        .items)
}

fn send_subtitle_response(
    client: &pholix_net::http::HttpClient,
    request: &pholix_subtitle::service::Request,
) -> Result<pholix_net::http::HttpResponse, String> {
    use pholix_subtitle::service::Method;

    let mut options = pholix_net::options::RequestOptions {
        method: match request.method {
            Method::Get => "GET".to_owned(),
            Method::Post => "POST".to_owned(),
        },
        timeout_ms: 8_000,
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
    client
        .execute(&pholix_net::http::Request {
            url: request.url.clone(),
            options,
        })
        .map_err(|error| error.to_string())
}

fn send_subtitle_request(
    client: &pholix_net::http::HttpClient,
    request: &pholix_subtitle::service::Request,
) -> Result<(u16, String), String> {
    let response = send_subtitle_response(client, request)?;
    Ok((response.status, response.text()))
}

/// 把非空字幕文本交给 `translate` 批量翻译，再按原下标填回；空文本与时间轴保持不变。
fn translate_cues_batched<F>(
    cues: &[pholix_subtitle::Cue],
    mut translate: F,
) -> Result<Vec<pholix_subtitle::Cue>, String>
where
    F: FnMut(&[String]) -> Result<Vec<String>, String>,
{
    let mut unique: Vec<String> = Vec::new();
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut slots: Vec<Option<usize>> = vec![None; cues.len()];
    for (index, cue) in cues.iter().enumerate() {
        let text = cue.text.trim();
        if text.is_empty() {
            continue;
        }
        let slot = if let Some(&slot) = seen.get(text) {
            slot
        } else {
            let slot = unique.len();
            unique.push(text.to_owned());
            seen.insert(text.to_owned(), slot);
            slot
        };
        slots[index] = Some(slot);
    }
    if unique.is_empty() {
        return Ok(cues.to_vec());
    }
    let translated = translate(&unique)?;
    if translated.len() != unique.len() {
        return Err(pholix_ui::t!("translate.err_count_mismatch").to_owned());
    }
    let mut result = cues.to_vec();
    for (index, slot) in slots.into_iter().enumerate() {
        if let Some(slot) = slot {
            result[index].text = translated[slot].clone();
        }
    }
    Ok(result)
}

/// 翻译任务已取消时提前结束请求。
fn ensure_not_cancelled(task: &TranslationTask) -> Result<(), String> {
    if task.cancelled() {
        Err(pholix_ui::t!("translate.err_cancelled").to_owned())
    } else {
        Ok(())
    }
}

/// 翻译整份字幕：按设置页启用的服务顺序尝试，每个服务按能力批量翻译，
/// 全部失败返回最后一个错误；成功时同时返回命中的配置下标。
/// 一次翻译尝试的后端：普通服务配置或 ChatGPT 账号。
#[derive(Debug, Clone)]
enum TranslationBackend {
    Config(pholix_subtitle::translate::Config),
    ChatGpt(ChatGptSession),
}

/// ChatGPT 账号翻译会话；刷新或作废后的账号状态随任务返回。
#[derive(Debug, Clone)]
struct ChatGptSession {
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

/// 按设置生成翻译后端顺序：已启用且已登录的 ChatGPT 账号按优先级插入普通服务列表。
fn translation_backends(
    settings: &Settings,
    account: &pholix_subtitle::translate::chatgpt::AccountState,
) -> Vec<TranslationBackend> {
    use pholix_subtitle::translate::Service;

    let mut backends: Vec<TranslationBackend> = settings
        .translation_configs()
        .into_iter()
        .map(TranslationBackend::Config)
        .collect();
    if settings.translation_service_enabled(Service::ChatGpt)
        && let Some((client_id, token)) = account.active()
    {
        let before: Vec<Service> = settings
            .translation_service_order()
            .into_iter()
            .take_while(|service| *service != Service::ChatGpt)
            .collect();
        let index = backends
            .iter()
            .take_while(|backend| before.contains(&backend.service()))
            .count();
        backends.insert(
            index,
            TranslationBackend::ChatGpt(ChatGptSession {
                client_id: client_id.to_owned(),
                token: token.clone(),
                account: account.clone(),
                model: None,
            }),
        );
    }
    backends
}

/// 按顺序尝试各后端；ChatGPT 会话刷新/作废后的账号状态写入 `account_out`。
fn translate_backends(
    cues: &[pholix_subtitle::Cue],
    language: &str,
    backends: &[TranslationBackend],
    task: &TranslationTask,
    account_out: &mut Option<pholix_subtitle::translate::chatgpt::AccountState>,
) -> Result<(Vec<pholix_subtitle::Cue>, usize), String> {
    if backends.is_empty() {
        return Err(pholix_ui::t!("translate.err_services_disabled").to_owned());
    }
    ensure_not_cancelled(task)?;
    let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| error.to_string())?;
    let mut last_error = pholix_ui::t!("translate.err_no_service").to_owned();
    for (index, backend) in backends.iter().enumerate() {
        ensure_not_cancelled(task)?;
        let result = match backend {
            TranslationBackend::Config(config) => translate_cues_batched(cues, |texts| {
                translate_texts(&client, config, texts, language, task)
            }),
            TranslationBackend::ChatGpt(session) => {
                let mut session = session.clone();
                let result = translate_cues_batched(cues, |texts| {
                    translate_texts_chatgpt(&client, &mut session, texts, language, task)
                });
                *account_out = Some(session.account.clone());
                result
            }
        };
        match result {
            Ok(translated) => return Ok((translated, index)),
            Err(error) => {
                ensure_not_cancelled(task)?;
                last_error = error;
            }
        }
    }
    Err(last_error)
}

/// 翻译缓存键：服务配置（服务名/地址/模型/密钥）+ 目标语言 + 原文时间轴与文本。
fn translation_cache_key(
    config: &pholix_subtitle::translate::Config,
    language: &str,
    cues: &[pholix_subtitle::Cue],
) -> String {
    let endpoint = config.url().map_or_else(String::new, |url| url.to_string());
    let model = config.model();
    translation_cache_key_parts(
        config.service.name(),
        &endpoint,
        &model,
        &config.key,
        language,
        cues,
    )
}

/// 后端对应的翻译缓存键；ChatGPT 账号按客户端 ID 区分。
fn translation_backend_cache_key(
    backend: &TranslationBackend,
    language: &str,
    cues: &[pholix_subtitle::Cue],
) -> String {
    match backend {
        TranslationBackend::Config(config) => translation_cache_key(config, language, cues),
        TranslationBackend::ChatGpt(session) => translation_cache_key_parts(
            pholix_subtitle::translate::Service::ChatGpt.name(),
            &session.client_id,
            "",
            "",
            language,
            cues,
        ),
    }
}

fn translation_cache_key_parts(
    service: &str,
    endpoint: &str,
    model: &str,
    key: &str,
    language: &str,
    cues: &[pholix_subtitle::Cue],
) -> String {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    for value in [service, endpoint, model, key, language] {
        hasher.update((value.len() as u64).to_be_bytes());
        hasher.update(value.as_bytes());
    }
    hasher.update((cues.len() as u64).to_be_bytes());
    for cue in cues {
        hasher.update(cue.start.to_bits().to_be_bytes());
        hasher.update(cue.end.to_bits().to_be_bytes());
        hasher.update((cue.text.len() as u64).to_be_bytes());
        hasher.update(cue.text.as_bytes());
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// 发一次翻译请求并检查状态码；429、DeepL 456 与 Google 挑战页映射为限流错误。
fn send_translation_request(
    client: &pholix_net::http::HttpClient,
    service: pholix_subtitle::translate::Service,
    request: &pholix_subtitle::service::Request,
) -> Result<String, String> {
    let response = send_subtitle_response(client, request)?;
    let status = response.status;
    let location = response.header("location").map(str::to_owned);
    if pholix_subtitle::translate::retry::is_rate_limited(
        service,
        status,
        location.as_deref(),
        &request.url,
    ) {
        return Err(pholix_subtitle::translate::Error::RateLimited.to_string());
    }
    if !(200..300).contains(&status) {
        return Err(pholix_ui::tf!("translate.err_http", ("status", &status)));
    }
    Ok(response.text())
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

/// 翻译缓存目录：与数据库同级的 `translation-cache/`。
#[cfg(not(target_arch = "wasm32"))]
fn translation_cache_dir() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    history_path().and_then(|path| path.parent().map(|parent| parent.join("translation-cache")))
}

#[cfg(not(target_arch = "wasm32"))]
fn read_translation_cache(key: &str, expected: usize) -> Option<Vec<pholix_subtitle::Cue>> {
    let dir = translation_cache_dir()?;
    let path = dir.join(format!("{key}.json"));
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > TRANSLATION_CACHE_MAX_BYTES as u64 {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    let cached: Vec<CachedCue> = serde_json::from_str(&text).ok()?;
    if cached.len() != expected {
        return None;
    }
    Some(
        cached
            .into_iter()
            .map(|cue| pholix_subtitle::Cue {
                start: cue.start,
                end: cue.end,
                text: cue.text,
            })
            .collect(),
    )
}

#[cfg(target_arch = "wasm32")]
fn read_translation_cache(_key: &str, _expected: usize) -> Option<Vec<pholix_subtitle::Cue>> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn write_translation_cache(key: &str, cues: &[pholix_subtitle::Cue]) {
    let Some(dir) = translation_cache_dir() else {
        return;
    };
    let cached: Vec<CachedCue> = cues
        .iter()
        .map(|cue| CachedCue {
            start: cue.start,
            end: cue.end,
            text: cue.text.clone(),
        })
        .collect();
    let Ok(text) = serde_json::to_string(&cached) else {
        return;
    };
    if text.len() > TRANSLATION_CACHE_MAX_BYTES || std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if std::fs::write(dir.join(format!("{key}.json")), text).is_err() {
        return;
    }
    trim_translation_cache(&dir);
}

#[cfg(target_arch = "wasm32")]
fn write_translation_cache(_key: &str, _cues: &[pholix_subtitle::Cue]) {}

/// 超过文件数上限时按修改时间删除最旧的缓存。
#[cfg(not(target_arch = "wasm32"))]
fn trim_translation_cache(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, path))
        })
        .collect();
    if files.len() <= TRANSLATION_CACHE_FILES {
        return;
    }
    let excess = files.len().saturating_sub(TRANSLATION_CACHE_FILES);
    files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, path) in files.into_iter().take(excess) {
        let _ = std::fs::remove_file(path);
    }
}

/// 按服务能力翻译一批文本（TV `translateSegments`）：DeepL/Custom 16 条一批，
/// Gemini 与官方 OpenAI 编号批量 8 条，其余逐条。
fn translate_texts(
    client: &pholix_net::http::HttpClient,
    config: &pholix_subtitle::translate::Config,
    texts: &[String],
    language: &str,
    task: &TranslationTask,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate::{self, Service};

    if texts.is_empty() {
        return Ok(Vec::new());
    }
    if config.service == Service::DeepL {
        return translate_deep_l(client, config, texts, language, task);
    }
    if config.service == Service::Custom {
        return translate_custom(client, config, texts, language, task);
    }
    if translate::uses_numbered_batches(config) {
        return translate_numbered(client, config, texts, language, task);
    }
    translate_one_by_one(client, config, texts, language, task)
}

/// DeepL：按服务返回的条数推进窗口。
fn translate_deep_l(
    client: &pholix_net::http::HttpClient,
    config: &pholix_subtitle::translate::Config,
    texts: &[String],
    language: &str,
    task: &TranslationTask,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate;

    let total = texts.len();
    let mut translated = Vec::with_capacity(total);
    let mut start = 0;
    while start < texts.len() {
        ensure_not_cancelled(task)?;
        let (request, count) = translate::deep_l_batch_request(config, &texts[start..], language)
            .map_err(|error| error.to_string())?;
        let body = send_translation_request(client, config.service, &request)?;
        let batch = translate::parse_deep_l(&body, count).map_err(|error| error.to_string())?;
        translated.extend(batch);
        start += count;
        task.report(translated.len(), total);
    }
    Ok(translated)
}

/// 自建服务：按配置的批量大小整块请求。
fn translate_custom(
    client: &pholix_net::http::HttpClient,
    config: &pholix_subtitle::translate::Config,
    texts: &[String],
    language: &str,
    task: &TranslationTask,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate;

    let total = texts.len();
    let mut translated = Vec::with_capacity(total);
    for chunk in texts.chunks(translate::batch_size(config)) {
        ensure_not_cancelled(task)?;
        let request = translate::subtitle_batch_request(config, chunk, language)
            .map_err(|error| error.to_string())?;
        let body = send_translation_request(client, config.service, &request)?;
        let batch =
            translate::parse_custom(&body, chunk.len()).map_err(|error| error.to_string())?;
        translated.extend(batch);
        task.report(translated.len(), total);
    }
    Ok(translated)
}

/// 带序号回包的批量服务：解析后按序号对位。
fn translate_numbered(
    client: &pholix_net::http::HttpClient,
    config: &pholix_subtitle::translate::Config,
    texts: &[String],
    language: &str,
    task: &TranslationTask,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate;

    let total = texts.len();
    let mut translated = Vec::with_capacity(total);
    for chunk in texts.chunks(translate::batch_size(config)) {
        ensure_not_cancelled(task)?;
        let request = translate::subtitle_batch_request(config, chunk, language)
            .map_err(|error| error.to_string())?;
        let body = send_translation_request(client, config.service, &request)?;
        let json = translate::parse_for(config, &body).map_err(|error| error.to_string())?;
        let batch =
            translate::parse_numbered(&json, chunk.len()).map_err(|error| error.to_string())?;
        translated.extend(batch);
        task.report(translated.len(), total);
    }
    Ok(translated)
}

/// 逐条请求：空结果视为失败，避免静默丢字幕。
fn translate_one_by_one(
    client: &pholix_net::http::HttpClient,
    config: &pholix_subtitle::translate::Config,
    texts: &[String],
    language: &str,
    task: &TranslationTask,
) -> Result<Vec<String>, String> {
    use pholix_subtitle::translate;

    let total = texts.len();
    let mut translated = Vec::with_capacity(total);
    for text in texts {
        ensure_not_cancelled(task)?;
        let request =
            translate::request_for(config, text, language).map_err(|error| error.to_string())?;
        let body = send_translation_request(client, config.service, &request)?;
        let result = translate::parse_for(config, &body).map_err(|error| error.to_string())?;
        if result.trim().is_empty() {
            return Err(pholix_ui::t!("translate.err_empty").to_owned());
        }
        translated.push(result);
        task.report(translated.len(), total);
    }
    Ok(translated)
}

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
struct ModelSnapshot {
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
enum CoverSlot {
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
struct PreloadedVod {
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
enum FallbackStage {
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

impl DialogField {
    /// 校验并解析补丁 `values` 里的一个值（TV `Input.checkValue`）。
    fn parse_patch_value(&self, value: &serde_json::Value) -> Result<DialogPatchValue, String> {
        match self.kind {
            DialogKind::MultiSelect => {
                let items = value
                    .as_array()
                    .ok_or_else(|| pholix_ui::t!("dialog.err_multiselect_array").to_owned())?;
                let mut values = std::collections::BTreeSet::new();
                for item in items {
                    let id = item
                        .as_str()
                        .filter(|id| !id.is_empty())
                        .ok_or_else(|| pholix_ui::t!("dialog.err_multiselect_unique").to_owned())?;
                    if !values.insert(id) {
                        return Err(pholix_ui::tf!("dialog.err_duplicate_value", ("value", &id)));
                    }
                    if !self.options.iter().any(|(option, _)| option == id) {
                        return Err(pholix_ui::tf!("dialog.err_unknown_value", ("value", &id)));
                    }
                }
                Ok(DialogPatchValue::Checked(
                    self.options
                        .iter()
                        .map(|(option, _)| values.contains(option.as_str()))
                        .collect(),
                ))
            }
            DialogKind::Select => {
                let text = value
                    .as_str()
                    .ok_or_else(|| pholix_ui::t!("dialog.err_value_string").to_owned())?;
                if text.is_empty() {
                    // TV 允许把下拉清空；pholix 的下拉始终选中一项，空值回到第一项。
                    return Ok(DialogPatchValue::Select(0));
                }
                let index = self
                    .options
                    .iter()
                    .position(|(option, _)| option == text)
                    .ok_or_else(|| pholix_ui::tf!("dialog.err_unknown_option", ("value", &text)))?;
                Ok(DialogPatchValue::Select(index))
            }
            _ => {
                let text = value
                    .as_str()
                    .ok_or_else(|| pholix_ui::t!("dialog.err_value_string").to_owned())?;
                Ok(DialogPatchValue::Text(text.to_owned()))
            }
        }
    }

    /// 复刻 TV `Input.validate`：必填优先，再查上下限；0 长度不触发上下限。
    fn validation_error(&self) -> Option<String> {
        let (length, empty) = match self.kind {
            DialogKind::MultiSelect => (
                self.checked.iter().filter(|checked| **checked).count(),
                !self.checked.iter().any(|checked| *checked),
            ),
            _ => (
                self.edit.text.chars().count(),
                self.edit.text.trim().is_empty(),
            ),
        };
        if self.required && empty {
            return Some(pholix_ui::tf!(
                "dialog.err_required",
                ("label", &self.label)
            ));
        }
        if self.max < self.min || length == 0 {
            return None;
        }
        let unit = if self.kind == DialogKind::MultiSelect {
            pholix_ui::t!("dialog.unit_items")
        } else {
            pholix_ui::t!("dialog.unit_chars")
        };
        if length < self.min {
            return Some(pholix_ui::tf!(
                "dialog.err_min",
                ("label", &self.label),
                ("min", &self.min),
                ("unit", &unit)
            ));
        }
        (length > self.max).then(|| {
            pholix_ui::tf!(
                "dialog.err_max",
                ("label", &self.label),
                ("max", &self.max),
                ("unit", &unit)
            )
        })
    }

    fn value_json(&self) -> serde_json::Value {
        match self.kind {
            DialogKind::Select => self
                .options
                .get(self.selected)
                .map_or_else(String::new, |(value, _)| value.clone())
                .into(),
            DialogKind::MultiSelect => self
                .options
                .iter()
                .zip(&self.checked)
                .filter(|(_, checked)| **checked)
                .map(|((value, _), _)| serde_json::Value::String(value.clone()))
                .collect(),
            _ => self.edit.text.clone().into(),
        }
    }

    fn cycle(&mut self, delta: isize) -> bool {
        if !self.enabled
            || !matches!(self.kind, DialogKind::Select | DialogKind::MultiSelect)
            || self.options.is_empty()
        {
            return false;
        }
        let len = self.options.len();
        self.selected = (self.selected + len).wrapping_add_signed(delta) % len;
        true
    }

    /// 多选行 Enter：翻转当前高亮项。
    fn toggle(&mut self) -> bool {
        if !self.enabled || self.kind != DialogKind::MultiSelect || self.options.is_empty() {
            return false;
        }
        if let Some(checked) = self.checked.get_mut(self.selected) {
            *checked = !*checked;
        }
        true
    }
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

impl fmt::Debug for DialogState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DialogState")
            .field("title", &self.title)
            .field("fields", &self.fields.len())
            .field("buttons", &self.buttons.len())
            .field("cursor", &self.cursor)
            .field("busy", &self.action.is_some())
            .finish_non_exhaustive()
    }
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

impl DialogState {
    /// TV 的「复制」：把消息正文写入系统剪贴板；回调处理中禁用。
    fn copy_message(&mut self, tx: &mut Tx) {
        if !self.copyable || self.message.is_empty() || self.action.is_some() {
            return;
        }
        tx.copy(self.message.clone());
    }

    /// 解析 CatVod dialog 选项；字段名必须非空且唯一。
    /// `callback` 表示对话框带插件回调（允许 `close: false` 按钮）。
    fn parse(options: &str, previous: Screen, callback: bool) -> Result<Self, String> {
        let value: serde_json::Value = serde_json::from_str(options)
            .map_err(|error| pholix_ui::tf!("dialog.err_json", ("error", &error)))?;
        let object = value
            .as_object()
            .ok_or_else(|| pholix_ui::t!("dialog.err_object").to_owned())?;
        let (fields, names) = Self::parse_fields(object)?;
        let buttons = Self::parse_buttons(object, callback, &names)?;
        let image = match object.get("image").and_then(serde_json::Value::as_str) {
            None => None,
            Some(value) => dialog_image(value)?,
        };
        let qrcode_size = dialog_qr_size(object)?;
        let qrcode = match object.get("qrcode").and_then(serde_json::Value::as_str) {
            None | Some("") => None,
            Some(text) => Some(qr_image(text, qrcode_size)?),
        };
        Ok(Self {
            title: object
                .get("title")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(pholix_ui::t!("dialog.default_title"))
                .to_owned(),
            message: object
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            image,
            qrcode,
            qrcode_size,
            copyable: dialog_flag(object, "copyable", false)?,
            fields,
            buttons,
            cursor: 0,
            previous,
            cancelable: dialog_flag(object, "cancelable", true)?,
            error: None,
            link: None,
            action: None,
        })
    }

    /// 输入字段列表；同时返回字段名集合供按钮 `validate` 引用。
    fn parse_fields(
        object: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<(Vec<DialogField>, std::collections::BTreeSet<String>), String> {
        let mut fields = Vec::new();
        let mut names = std::collections::BTreeSet::new();
        let Some(inputs) = object.get("inputs").and_then(serde_json::Value::as_array) else {
            return Ok((fields, names));
        };
        for input in inputs {
            fields.push(dialog_field(input, &mut names)?);
        }
        Ok((fields, names))
    }

    /// 按钮列表；缺省是「确定/取消」两个。
    fn parse_buttons(
        object: &serde_json::Map<String, serde_json::Value>,
        callback: bool,
        names: &std::collections::BTreeSet<String>,
    ) -> Result<Vec<DialogButton>, String> {
        let Some(items) = object.get("buttons").and_then(serde_json::Value::as_array) else {
            return Ok(default_dialog_buttons());
        };
        if !(1..=3).contains(&items.len()) {
            return Err(pholix_ui::t!("dialog.err_buttons_count").to_owned());
        }
        let mut buttons = Vec::with_capacity(items.len());
        let mut ids = std::collections::BTreeSet::new();
        for item in items {
            buttons.push(dialog_button(item, callback, names, &mut ids)?);
        }
        Ok(buttons)
    }

    fn total(&self) -> usize {
        self.fields.len() + self.buttons.len()
    }

    fn move_focus(&mut self, delta: isize) -> bool {
        let total = self.total();
        if total == 0 {
            return false;
        }
        let next = (self.cursor as isize + delta).rem_euclid(total as isize) as usize;
        self.cursor = next;
        true
    }

    fn busy(&self) -> bool {
        self.action.is_some()
    }

    /// 对话框已结束（等待 UI 收起）。
    fn finished(&self) -> bool {
        self.link.is_none()
    }

    fn select(&mut self, index: usize) -> bool {
        if index >= self.total() {
            return false;
        }
        self.cursor = index;
        if self.busy() {
            return true;
        }
        if let Some(field) = self.fields.get_mut(index)
            && field.kind == DialogKind::Select
            && field.enabled
        {
            return field.cycle(1);
        }
        true
    }

    /// Enter 在输入项上前进，在按钮上提交。
    fn activate(&mut self) -> bool {
        if self.busy() {
            return true;
        }
        if self.cursor < self.fields.len() {
            if self.fields[self.cursor].kind == DialogKind::MultiSelect {
                return self.fields[self.cursor].toggle();
            }
            self.move_focus(1)
        } else {
            self.submit()
        }
    }

    fn submit(&mut self) -> bool {
        if self.busy() {
            return true;
        }
        let Some(index) = self.cursor.checked_sub(self.fields.len()) else {
            return false;
        };
        let Some(button) = self.buttons.get(index).cloned() else {
            return false;
        };
        if !button.enabled {
            return true;
        }
        if button.dismiss {
            self.close_link(None);
            return true;
        }
        if !self.validate_fields(button.validate.as_deref()) {
            return true;
        }
        let event = self.result_json(button.id.clone());
        let callback = matches!(self.link, Some(DialogLink::Session(_)));
        if callback {
            let sent = match self.link.as_ref() {
                Some(DialogLink::Session(session)) => {
                    session.commands.send(DialogCommand::Action(event)).is_ok()
                }
                _ => false,
            };
            if !sent {
                // 插件线程已退出：直接收起对话框。
                self.link = None;
                return true;
            }
            self.action = Some(index);
        } else if self.link.is_some() {
            self.close_link(Some(event));
        }
        true
    }

    /// 按按钮的 `validate` 名单校验启用输入项；失败时聚焦第一个错误并返回 `false`。
    fn validate_fields(&mut self, names: Option<&[String]>) -> bool {
        self.error = None;
        let mut first = None;
        for (index, field) in self.fields.iter_mut().enumerate() {
            field.error = None;
            if !field.enabled {
                continue;
            }
            if let Some(names) = names
                && !names.iter().any(|name| name == &field.name)
            {
                continue;
            }
            if let Some(message) = field.validation_error()
                && first.is_none()
            {
                first = Some(index);
                self.error = Some(message);
            }
        }
        if let Some(index) = first {
            self.cursor = index;
            false
        } else {
            true
        }
    }

    fn cancel(&mut self) -> bool {
        self.close_link(None);
        true
    }

    /// 结束对话框：有回调则发 `Close`，否则把结果回传插件线程。
    fn close_link(&mut self, result: Option<String>) {
        match self.link.take() {
            Some(DialogLink::Reply(reply)) => {
                let _ = reply.send(result);
            }
            Some(DialogLink::Session(session)) => {
                let _ = session.commands.send(DialogCommand::Close(result));
            }
            None => {}
        }
        self.action = None;
    }

    /// 宿主判定对话框失败：把错误交给插件线程。
    fn fail_link(&mut self, message: String) {
        match self.link.take() {
            Some(DialogLink::Reply(reply)) => {
                let _ = reply.send(None);
            }
            Some(DialogLink::Session(session)) => {
                let _ = session.commands.send(DialogCommand::Fail(message));
            }
            None => {}
        }
        self.action = None;
    }

    /// 收下插件回调的回执并应用补丁。
    fn poll_session(&mut self) -> DialogPoll {
        loop {
            let outcome = match self.link.as_ref() {
                Some(DialogLink::Session(session)) => session.outcomes.try_recv(),
                _ => return DialogPoll::Idle,
            };
            match outcome {
                Ok(DialogOutcome::Patch(patch)) => {
                    let Some(index) = self.action else {
                        continue;
                    };
                    let Some(button) = self.buttons.get(index).cloned() else {
                        continue;
                    };
                    match self.apply_patch(&button, &patch) {
                        Ok(true) => return DialogPoll::Closed,
                        Ok(false) => return DialogPoll::Updated,
                        Err(message) => {
                            self.fail_link(message);
                            return DialogPoll::Closed;
                        }
                    }
                }
                Ok(DialogOutcome::Failed(_)) => {
                    // 插件回调抛错：插件线程已以异常结束，UI 只需收起对话框。
                    self.link = None;
                    self.action = None;
                    return DialogPoll::Closed;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return DialogPoll::Idle,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.link = None;
                    self.action = None;
                    return DialogPoll::Closed;
                }
            }
        }
    }

    /// 复刻 TV `SpiderDialog.applyUpdate`：应用插件回调补丁；返回 `true` 表示已关闭。
    fn apply_patch(&mut self, button: &DialogButton, patch: &str) -> Result<bool, String> {
        let value: serde_json::Value = serde_json::from_str(patch)
            .map_err(|error| pholix_ui::tf!("dialog.err_patch_json", ("error", &error)))?;
        let object = value
            .as_object()
            .ok_or_else(|| pholix_ui::t!("dialog.err_patch_object").to_owned())?;
        self.apply_patch_view(object)?;
        if let Some(values) = object.get("values") {
            self.apply_values(values)?;
        }
        if let Some(inputs) = object.get("inputs") {
            self.apply_input_states(inputs)?;
        }
        if let Some(buttons) = object.get("buttons") {
            self.apply_button_states(buttons)?;
        }
        self.action = None;
        self.apply_patch_outcome(button, object)
    }

    /// 补丁里的展现层字段：二维码、消息正文与图片。
    fn apply_patch_view(
        &mut self,
        object: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<(), String> {
        if let Some(qrcode) = object.get("qrcode") {
            let text = qrcode
                .as_str()
                .filter(|text| !text.trim().is_empty())
                .ok_or_else(|| pholix_ui::t!("dialog.err_qr_string").to_owned())?;
            self.qrcode = Some(qr_image(text, self.qrcode_size)?);
        }
        if let Some(message) = object.get("message") {
            let text = message
                .as_str()
                .ok_or_else(|| pholix_ui::t!("dialog.err_message_string").to_owned())?;
            self.message = text.to_owned();
        }
        if let Some(image) = object.get("image") {
            let source = image
                .as_str()
                .ok_or_else(|| pholix_ui::t!("dialog.err_image_string").to_owned())?;
            self.image = dialog_image(source)?;
        }
        Ok(())
    }

    /// 补丁的收尾：错误标记、是否关闭以及关闭时的回调结果。
    fn apply_patch_outcome(
        &mut self,
        button: &DialogButton,
        object: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<bool, String> {
        let invalid = match object.get("errors") {
            Some(errors) => self.apply_errors(errors)?,
            None => false,
        };
        let close = match object.get("close") {
            None => button.close,
            Some(value) => value
                .as_bool()
                .ok_or_else(|| pholix_ui::t!("dialog.err_close_bool").to_owned())?,
        };
        if !close || invalid {
            return Ok(false);
        }
        let result = self.result_json(button.id.clone());
        self.close_link(Some(result));
        Ok(true)
    }
    /// 补丁 `values`：先全部校验再写入，写入的输入项清空错误。
    fn apply_values(&mut self, value: &serde_json::Value) -> Result<(), String> {
        let object = value
            .as_object()
            .ok_or_else(|| pholix_ui::t!("dialog.err_values_object").to_owned())?;
        let mut updates = Vec::with_capacity(object.len());
        for (name, value) in object {
            let index = self
                .fields
                .iter()
                .position(|field| field.name == *name)
                .ok_or_else(|| pholix_ui::tf!("dialog.err_unknown_field", ("name", &name)))?;
            let parsed = self.fields[index].parse_patch_value(value)?;
            updates.push((index, parsed));
        }
        for (index, parsed) in updates {
            let field = &mut self.fields[index];
            match parsed {
                DialogPatchValue::Text(text) => field.edit.replace_text(text),
                DialogPatchValue::Select(selected) => field.selected = selected,
                DialogPatchValue::Checked(checked) => field.checked = checked,
            }
            field.error = None;
        }
        Ok(())
    }

    /// 补丁 `inputs`：启用/禁用输入项；未知或重复报错。
    fn apply_input_states(&mut self, value: &serde_json::Value) -> Result<(), String> {
        let items = value
            .as_array()
            .ok_or_else(|| pholix_ui::t!("dialog.err_inputs_array").to_owned())?;
        let mut updates = Vec::with_capacity(items.len());
        let mut seen = std::collections::BTreeSet::new();
        for item in items {
            let object = item
                .as_object()
                .ok_or_else(|| pholix_ui::t!("dialog.err_input_object").to_owned())?;
            let name = object
                .get("name")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| pholix_ui::t!("dialog.err_input_name_missing").to_owned())?;
            let index = self
                .fields
                .iter()
                .position(|field| field.name == name)
                .ok_or_else(|| pholix_ui::tf!("dialog.err_unknown_field", ("name", &name)))?;
            if !seen.insert(name.to_owned()) {
                return Err(pholix_ui::tf!(
                    "dialog.err_input_duplicate",
                    ("name", &name)
                ));
            }
            let enabled = dialog_flag(object, "enabled", self.fields[index].enabled)?;
            updates.push((index, enabled));
        }
        for (index, enabled) in updates {
            self.fields[index].enabled = enabled;
        }
        Ok(())
    }

    /// 补丁 `buttons`：启用/禁用按钮；未知或重复报错。
    fn apply_button_states(&mut self, value: &serde_json::Value) -> Result<(), String> {
        let items = value
            .as_array()
            .ok_or_else(|| pholix_ui::t!("dialog.err_buttons_array").to_owned())?;
        let mut updates = Vec::with_capacity(items.len());
        let mut seen = std::collections::BTreeSet::new();
        for item in items {
            let object = item
                .as_object()
                .ok_or_else(|| pholix_ui::t!("dialog.err_button_item_object").to_owned())?;
            let id = object
                .get("id")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| pholix_ui::t!("dialog.err_button_id_missing").to_owned())?;
            let index = self
                .buttons
                .iter()
                .position(|button| button.id == id)
                .ok_or_else(|| pholix_ui::tf!("dialog.err_unknown_button", ("id", &id)))?;
            if !seen.insert(id.to_owned()) {
                return Err(pholix_ui::tf!("dialog.err_button_duplicate", ("id", &id)));
            }
            let enabled = dialog_flag(object, "enabled", self.buttons[index].enabled)?;
            updates.push((index, enabled));
        }
        for (index, enabled) in updates {
            self.buttons[index].enabled = enabled;
        }
        Ok(())
    }

    /// 补丁 `errors`：写入输入项错误并聚焦第一个启用项；返回是否仍有错误。
    fn apply_errors(&mut self, value: &serde_json::Value) -> Result<bool, String> {
        let object = value
            .as_object()
            .ok_or_else(|| pholix_ui::t!("dialog.err_errors_object").to_owned())?;
        let mut updates = Vec::with_capacity(object.len());
        let mut first = None;
        let mut invalid = false;
        for (name, value) in object {
            let index = self
                .fields
                .iter()
                .position(|field| field.name == *name)
                .ok_or_else(|| pholix_ui::tf!("dialog.err_unknown_field", ("name", &name)))?;
            let message = match value {
                serde_json::Value::Null => None,
                serde_json::Value::String(text) if text.is_empty() => None,
                serde_json::Value::String(text) => Some(text.clone()),
                _ => {
                    return Err(pholix_ui::tf!("dialog.err_error_string", ("name", &name)));
                }
            };
            if message.is_some() {
                invalid = true;
                if self.fields[index].enabled && first.is_none() {
                    first = Some(index);
                }
            }
            updates.push((index, message));
        }
        for (index, message) in updates {
            self.fields[index].error = message;
        }
        if let Some(index) = first {
            self.cursor = index;
        }
        Ok(invalid)
    }

    /// ←→ 在聚焦的下拉/多选上移动选项；回调处理中禁用。
    fn cycle_focused(&mut self, delta: isize) -> bool {
        if self.busy() {
            return false;
        }
        let index = self.cursor;
        self.fields
            .get_mut(index)
            .is_some_and(|field| field.cycle(delta))
    }

    fn result_json(&self, button: String) -> String {
        let mut values = serde_json::Map::new();
        for field in &self.fields {
            values.insert(field.name.clone(), field.value_json());
        }
        let mut result = serde_json::Map::new();
        result.insert("button".to_owned(), serde_json::Value::String(button));
        result.insert("values".to_owned(), serde_json::Value::Object(values));
        serde_json::Value::Object(result).to_string()
    }

    fn view(&self, theme: &pholix_ui::Theme) -> El {
        let t = tok::theme(theme.is_dark());
        let mut body = self.view_header(col().key("dialog").gap(8.0), theme);
        for (index, field) in self.fields.iter().enumerate() {
            body = self.view_field(body, index, field, theme);
        }
        for (index, button) in self.buttons.iter().enumerate() {
            body = body.child(dialog_button_row(self, index, button, theme));
        }
        body = body.child(
            text(pholix_ui::t!("dialog.help"))
                .key("dialog-help")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
        pholix_ui::page(&self.title, theme, body)
    }

    /// 顶部：消息正文、复制入口、二维码、图片与错误行。
    fn view_header(&self, mut body: El, theme: &pholix_ui::Theme) -> El {
        let t = tok::theme(theme.is_dark());
        if !self.message.is_empty() {
            body = body.child(
                text(self.message.clone())
                    .key("dialog-message")
                    .font(type_::BODY)
                    .color(t.text),
            );
        }
        if self.copyable && !self.message.is_empty() {
            body = body.child(pholix_ui::tap_row(
                pholix_ui::t!("dialog.copy"),
                false,
                "dialog-copy".to_owned(),
                theme,
                pholix_ui::Tap::DialogCopy,
            ));
        }
        if let Some(qrcode) = &self.qrcode {
            body = body.child(
                el().key("dialog-qrcode").w(220.0).h(220.0).center().child(
                    el().w_full()
                        .h_full()
                        .pixels_fit(qrcode.pixels(), rune::SurfaceFit::Fit),
                ),
            );
        }
        if let Some(image) = &self.image {
            body = body.child(
                el().key("dialog-image")
                    .w_full()
                    .h(220.0)
                    .radius(8.0)
                    .pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
            );
        }
        if let Some(error) = &self.error {
            body = body.child(
                text(error.clone())
                    .key("dialog-error")
                    .font(type_::LABEL)
                    .color(t.indicator),
            );
        }
        body
    }

    /// 一个字段：多选与单选是行，其余是输入框；错误行跟随其后。
    fn view_field(
        &self,
        mut body: El,
        index: usize,
        field: &DialogField,
        theme: &pholix_ui::Theme,
    ) -> El {
        let label = dialog_field_label(field);
        if field.kind == DialogKind::MultiSelect {
            body = body.child(pholix_ui::tap_row(
                &pholix_ui::tf!(
                    "dialog.field_value",
                    ("label", &label),
                    ("value", &dialog_multiselect_text(field))
                ),
                self.cursor == index,
                format!("dialog-field-{index}"),
                theme,
                pholix_ui::Tap::DialogField(index),
            ));
            return dialog_field_error(body, field, index, theme);
        }
        if field.kind == DialogKind::Select {
            body = body.child(pholix_ui::tap_row(
                &pholix_ui::tf!(
                    "dialog.field_value",
                    ("label", &label),
                    (
                        "value",
                        &field
                            .options
                            .get(field.selected)
                            .map_or("", |(_, label)| label)
                    )
                ),
                self.cursor == index,
                format!("dialog-field-{index}"),
                theme,
                pholix_ui::Tap::DialogField(index),
            ));
            return dialog_field_error(body, field, index, theme);
        }
        let t = tok::theme(theme.is_dark());
        body = body.child(
            text(label)
                .key(format!("dialog-label-{index}"))
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
        let input = text_input(&field.edit, type_::BODY.lh(24.0))
            .key(format!("dialog-field-{index}"))
            .w_full()
            .disabled(self.busy())
            .color(t.text)
            .on_edit(move |state: &mut Self| &mut state.fields[index].edit)
            .on_input_key(
                |state: &mut Self, event: &KeyEvent, _tx: &mut Tx| match event.key {
                    Key::Down => state.move_focus(1),
                    Key::Up => state.move_focus(-1),
                    Key::Enter => state.activate(),
                    _ => false,
                },
            )
            .on_submit(|state: &mut Self, _tx: &mut Tx| {
                state.activate();
            });
        body = body.child(input);
        dialog_field_error(body, field, index, theme)
    }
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
    fn with_home(home: HomeState) -> Self {
        let prefs = load_settings();
        pholix_ui::i18n::apply_language(&prefs.language);
        let pending_subtitle_font = load_subtitle_font(&prefs.subtitle_font_file);
        let pending_danmaku_font = load_subtitle_font(&prefs.danmaku_font_file);
        if !prefs.user_agent.trim().is_empty() {
            apply_user_agent(&prefs.user_agent);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let (dialog_tx, dialog_rx) = mpsc::channel();
        #[cfg(target_arch = "wasm32")]
        let (_, dialog_rx) = mpsc::channel();
        #[cfg(not(target_arch = "wasm32"))]
        let (web_tx, web_rx) = mpsc::channel();
        #[cfg(target_arch = "wasm32")]
        let (_, web_rx) = mpsc::channel();
        #[cfg(not(target_arch = "wasm32"))]
        let (spider_tx, spider_rx) = mpsc::channel();
        #[cfg(target_arch = "wasm32")]
        let (_, spider_rx) = mpsc::channel();
        let (report_tx, report_rx) = mpsc::channel();
        let live_load = load_live(&prefs.config_url);
        let live_source = live_load.as_ref().map_or(0, |load| load.index);
        let live_sources = live_load.map(|load| load.config.lives).unwrap_or_default();
        let mut state = Self {
            screen: Screen::Home,
            home,
            home_menu: None,
            depot: None,
            parses: Vec::new(),
            web_parse: None,
            web_parse_header: std::collections::BTreeMap::new(),
            #[cfg(any(
                target_os = "macos",
                target_os = "windows",
                target_os = "linux",
                target_os = "ios"
            ))]
            web_parse_probe: None,
            config_flags: Vec::new(),
            config_danmaku: String::new(),
            browse: BrowseState::default(),
            list: None,
            detail: None,
            picker: None,
            cover_epoch: 0,
            cover_queue: std::collections::VecDeque::new(),
            cover_pending: None,
            live: live_sources.get(live_source).cloned().map(LiveState::new),
            live_sources,
            live_source,
            current_site: None,
            current_category: None,
            pending: None,
            list_page: 1,
            list_pages: 0,
            list_append: false,
            taps: pholix_ui::Taps::new(),
            error: None,
            logs: std::collections::VecDeque::new(),
            player_title: String::new(),
            player_artist: String::new(),
            player_episode_label: String::new(),
            player_artwork: String::new(),
            player_from_live: false,
            pending_external_play: None,
            #[cfg(not(target_arch = "wasm32"))]
            media_key: String::new(),
            epg: Vec::new(),
            epg_state: None,
            epg_pending: None,
            epg_tick: 0.0,
            player_back: Screen::Detail,
            play_rate: prefs.speed,
            subtitles: Vec::new(),
            sub_tracks: Vec::new(),
            sub_index: 0,
            subtitle_pending: None,
            translation_task: None,
            translation_progress_shown: (0, 0),
            translation_cache: Vec::new(),
            subtitle_search: None,
            subtitle_more: None,
            subtitle_note: String::new(),
            subtitle_font_family: None,
            danmaku_font_family: None,
            pending_subtitle_font,
            pending_danmaku_font,
            pending_font_pick: None,
            local_subtitles: std::collections::BTreeMap::new(),
            resolved_subtitles: std::collections::BTreeMap::new(),
            subtitle_delay: 0.0,
            subtitle_on: prefs.subtitle,
            playback_report: None,
            report_item: None,
            report_site: None,
            report_tx,
            report_rx,
            danmaku: Vec::new(),
            danmaku_lanes: Vec::new(),
            danmaku_sources: Vec::new(),
            danmaku_tracks: Vec::new(),
            danmaku_index: 0,
            danmaku_fallback: String::new(),
            danmaku_pending: None,
            danmaku_search: None,
            danmaku_search_key: None,
            danmaku_search_page: None,
            danmaku_manual: None,
            danmaku_stream: None,
            danmaku_on: prefs.danmaku,
            skip_segments: Vec::new(),
            skip_opening: pholix_playback::skip::TIME_UNSET,
            skip_ending: pholix_playback::skip::TIME_UNSET,
            history_scale: None,
            rev_sort: false,
            rev_play: false,
            live_line: 0,
            result_position_ms: 0,
            playback_failed: false,
            repeat_one: false,
            fallback_stage: None,
            fallback_hits: Vec::new(),
            fallback_failed: std::collections::BTreeSet::new(),
            fallback_resume_ms: 0,
            fallback_keyword: String::new(),
            fallback_episode: String::new(),
            tick: 0.0,
            wake: Wake::default(),
            media: None,
            preloader: pholix_playback::preload::Preloader::new(),
            preload_epoch: 0,
            preload_target: None,
            preload_job: None,
            history_db: LocalDb::open(),
            history_state: None,
            favorites_state: None,
            search: None,
            settings: SettingsState::new(prefs),
            audio_effect: pholix_feature_settings::audio::AudioEffectPanel::new(),
            plugins: None,
            keys: None,
            subtitle_services: None,
            translation_services: None,
            translation_edit: None,
            chatgpt_account: load_chatgpt_account(),
            chatgpt_page: None,
            chatgpt_rx: None,
            #[cfg(not(target_arch = "wasm32"))]
            chatgpt_cancel: None,
            pending_external_url: None,
            translation_models_rx: None,
            translation_models_source: None,
            translation_models_cache: Vec::new(),
            translation_probe_rx: None,
            translation_sort_rx: None,
            translation_sort_pending: 0,
            translation_sort_timings: Vec::new(),
            text_edit: None,
            history_key: String::new(),
            episode_url: String::new(),
            history_at: 0.0,
            drag_axis: None,
            drag_start_time: 0.0,
            drag_start_volume: 1.0,
            seek_preview: None,
            scrub_preview: None,
            cast: CastState::default(),
            cast_rx: None,
            cast_poll: None,
            #[cfg(not(target_arch = "wasm32"))]
            cast_proxy: None,
            media_headers: std::collections::BTreeMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            dlna_receive: None,
            #[cfg(not(target_arch = "wasm32"))]
            remote: None,
            #[cfg(not(target_arch = "wasm32"))]
            remote_rx: None,
            #[cfg(not(target_arch = "wasm32"))]
            remote_actions: None,
            #[cfg(not(target_arch = "wasm32"))]
            sync_send: None,
            #[cfg(not(target_arch = "wasm32"))]
            remote_status: Arc::new(Mutex::new(pholix_remote::Status::default())),
            web: None,
            web_back: Screen::Home,
            web_rx,
            #[cfg(not(target_arch = "wasm32"))]
            web_tx,
            spider_rx,
            #[cfg(not(target_arch = "wasm32"))]
            spider_tx,
            dialog: None,
            dialog_queue: std::collections::VecDeque::new(),
            dialog_rx,
            #[cfg(not(target_arch = "wasm32"))]
            dialog_tx,
            update: UpdateState::default(),
            update_back: Screen::Home,
        };
        state.sync_remote();
        state.apply_boot_live();
        #[cfg(not(target_arch = "wasm32"))]
        if !cfg!(test) && state.settings.settings().update {
            state.check_update(false);
        }
        state
    }

    /// 启动进入直播（TV `ConfigEvent.boot`）：全局设置或当前直播源的 `boot` 为真。
    fn apply_boot_live(&mut self) -> bool {
        let boot = self.settings.settings().boot_live
            || self
                .live_sources
                .get(self.live_source)
                .is_some_and(|live| live.boot);
        if boot && self.live.is_some() {
            self.open_live()
        } else {
            false
        }
    }

    /// 换页后旧封面必须失效：同一序号可能指向另一部影片。
    fn reset_covers(&mut self) {
        self.cover_epoch = self.cover_epoch.wrapping_add(1);
        self.cover_queue.clear();
        self.cover_pending = None;
    }

    /// 按页面顺序排队；站点请求头随任务带走。
    fn enqueue_cover(
        &mut self,
        slot: CoverSlot,
        pic: &str,
        headers: &std::collections::BTreeMap<String, String>,
    ) {
        if let Some(bytes) = decode_data_uri(pic) {
            self.set_cover(slot, bytes);
            return;
        }
        let converted = catalog::convert_url(pic);
        let Some((url, extra)) = cover_spec(&converted) else {
            return;
        };
        let mut headers = headers.clone();
        headers.extend(extra);
        self.cover_queue.push_back(CoverJob { slot, url, headers });
        self.start_next_cover();
    }

    /// 串行下载封面：一次一个，避免一页几十张图同时抢带宽。
    fn start_next_cover(&mut self) {
        if self.cover_pending.is_some() {
            return;
        }
        while let Some(job) = self.cover_queue.pop_front() {
            if let Some(rx) = spawn_cover(job.url, job.headers, self.wake.0.clone()) {
                self.cover_pending = Some((self.cover_epoch, job.slot, rx));
                return;
            }
        }
    }

    /// 列表封面从 `from` 开始排队；站点请求头统一带上。
    fn queue_list_covers(&mut self, from: usize) {
        let headers = self
            .current_site
            .as_ref()
            .map(|site| site.header.clone())
            .unwrap_or_default();
        let Some(list) = self.list.as_ref() else {
            return;
        };
        let pics: Vec<String> = list
            .items()
            .iter()
            .skip(from)
            .map(|vod| vod.vod_pic.clone())
            .collect();
        for (offset, pic) in pics.iter().enumerate() {
            self.enqueue_cover(CoverSlot::List(from + offset), pic, &headers);
        }
    }

    /// 首页壁纸：只认 http(s) 与 data URI，与封面共用串行下载队列。
    fn queue_wall(&mut self, wallpaper: &str) {
        if wallpaper.trim().is_empty() {
            return;
        }
        self.enqueue_cover(
            CoverSlot::Wall,
            wallpaper,
            &std::collections::BTreeMap::new(),
        );
    }

    /// 首页标志：与壁纸共用图片队列。
    fn queue_logo(&mut self, logo: &str) {
        if logo.trim().is_empty() {
            return;
        }
        self.enqueue_cover(CoverSlot::Logo, logo, &std::collections::BTreeMap::new());
    }

    /// 当前直播分组的台标入队；换组时先 `reset_covers` 丢弃旧结果。
    fn queue_live_covers(&mut self) {
        let Some(live) = self.live.as_ref() else {
            return;
        };
        let logos: Vec<String> = live
            .channels()
            .iter()
            .map(|channel| channel.logo.clone())
            .collect();
        for (index, logo) in logos.iter().enumerate() {
            self.enqueue_cover(
                CoverSlot::Live(index),
                logo,
                &std::collections::BTreeMap::new(),
            );
        }
    }

    /// 把字节解码成 Rune 图像并放进对应页面；目标页已离开时丢弃。
    fn set_cover(&mut self, slot: CoverSlot, bytes: Vec<u8>) -> bool {
        if !self.cover_visible(slot) {
            return false;
        }
        let waker: Waker = self
            .wake
            .0
            .clone()
            .unwrap_or_else(|| Arc::new(|| {}) as Waker);
        let image = rune::ImageCache::new(waker).load(bytes);
        self.store_cover(slot, image)
    }

    /// 只有当前页面的槽位才值得解码封面。
    fn cover_visible(&self, slot: CoverSlot) -> bool {
        match slot {
            CoverSlot::Detail => self.screen == Screen::Detail,
            CoverSlot::List(_) => self.screen == Screen::List,
            CoverSlot::Live(_) => self.screen == Screen::Live,
            CoverSlot::History(_) => self.screen == Screen::History,
            CoverSlot::Favorite(_) => self.screen == Screen::Favorites,
            CoverSlot::Wall | CoverSlot::Logo => true,
        }
    }

    /// 解码好的封面写进对应槽位。
    fn store_cover(&mut self, slot: CoverSlot, image: rune::Image) -> bool {
        match slot {
            CoverSlot::Detail => {
                let Some(detail) = self.detail.as_mut() else {
                    return false;
                };
                detail.set_cover(image);
                true
            }
            CoverSlot::List(index) => self
                .list
                .as_mut()
                .is_some_and(|list| list.set_cover(index, image)),
            CoverSlot::Live(index) => self
                .live
                .as_mut()
                .is_some_and(|live| live.set_cover(index, image)),
            CoverSlot::History(index) => self
                .history_state
                .as_mut()
                .is_some_and(|history| history.set_cover(index, image)),
            CoverSlot::Favorite(index) => self
                .favorites_state
                .as_mut()
                .is_some_and(|favorites| favorites.set_cover(index, image)),
            CoverSlot::Wall => {
                self.home.set_wall(image);
                true
            }
            CoverSlot::Logo => {
                self.home.set_logo(image);
                true
            }
        }
    }

    /// 按设置起停网页遥控；启动失败回写开关，避免页面显示已开启却连不上。
    #[cfg(not(target_arch = "wasm32"))]
    fn sync_remote(&mut self) {
        let enabled = self.settings.settings().remote_enabled;
        if enabled && self.remote.is_none() {
            let (tx, rx) = mpsc::channel();
            let (actions, action_rx) = mpsc::channel();
            let uuid = self.ensure_device_uuid();
            let device = pholix_remote::DeviceInfo::new(
                uuid,
                "Pholix",
                u8::from(cfg!(any(target_os = "android", target_os = "ios"))),
            );
            match pholix_remote::start(
                remote_token(),
                tx,
                actions,
                Arc::clone(&self.remote_status),
                device,
            ) {
                Ok(remote) => {
                    self.settings.set_note(pholix_ui::tf!(
                        "remote.started",
                        ("url", &remote.url()),
                        ("code", &remote.pairing_code())
                    ));
                    self.remote_rx = Some(rx);
                    self.remote_actions = Some(action_rx);
                    self.remote = Some(remote);
                }
                Err(error) => {
                    self.settings.set_remote_enabled(false);
                    self.settings
                        .set_note(pholix_ui::tf!("remote.start_failed", ("error", &error)));
                    save_settings(self.settings.settings());
                    return;
                }
            }
        }
        if let Some(remote) = self.remote.as_ref() {
            remote.set_enabled(enabled);
            if !enabled {
                self.settings.set_note(pholix_ui::t!("remote.closed"));
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_remote(&mut self) {}

    #[cfg(target_arch = "wasm32")]
    fn poll_remote(&mut self, _tx: &mut Tx) -> bool {
        false
    }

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

    /// 同步上传的结果通道。
    fn poll_sync_send(&mut self) -> bool {
        let Some(rx) = self.sync_send.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok(())) => {
                self.push_log(pholix_ui::t!("remote.sync_sent"));
                true
            }
            Ok(Err(error)) => {
                self.set_error(pholix_ui::tf!("remote.sync_send_failed", ("error", &error)));
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.sync_send = Some(rx);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.set_error(pholix_ui::t!("remote.sync_send_interrupted"));
                true
            }
        }
    }

    /// 远端回调（截图等）与 REST 动作通道。
    fn poll_remote_actions(&mut self, tx: &mut Tx) -> bool {
        let mut dirty = false;
        let mut actions = Vec::new();
        if let Some(rx) = self.remote_actions.as_ref() {
            while let Ok(action) = rx.try_recv() {
                actions.push(action);
            }
        }
        for action in actions {
            match action {
                pholix_remote::Action::Screenshot(request) => {
                    self.capture_screenshot(tx, request);
                    dirty = true;
                }
                other => dirty |= self.apply_remote_action(other),
            }
        }
        dirty
    }

    /// 一条遥控命令：先播放控制，再视图开关，最后映射成键盘事件。
    fn apply_remote_command(&mut self, command: &pholix_remote::Command, tx: &mut Tx) -> bool {
        if let Some(dirty) = self.remote_playback(command) {
            return dirty;
        }
        if let Some(dirty) = self.remote_view_switch(command) {
            return dirty;
        }
        let Some(key) = remote_nav_key(command).or_else(|| remote_media_key(command)) else {
            return false;
        };
        on_key(
            self,
            &KeyEvent {
                key,
                mods: Default::default(),
            },
            tx,
        )
    }

    /// 播放、跳转、倍速、音量；`None` 表示不是这类命令。
    fn remote_playback(&mut self, command: &pholix_remote::Command) -> Option<bool> {
        use pholix_remote::Command;
        Some(match command {
            Command::Play => self.with_media(|clip| clip.play()),
            Command::Pause => self.with_media(|clip| clip.pause()),
            Command::Stop => self.with_media(|clip| {
                clip.pause();
                clip.seek(0.0);
            }),
            Command::Replay => self.with_media(|clip| {
                clip.seek(0.0);
                clip.play();
            }),
            Command::Seek(millis) => self.with_media(|clip| {
                let target = (*millis as f64 / 1000.0).max(0.0);
                clip.seek(
                    clip.duration()
                        .map_or(target, |duration| target.min(duration)),
                );
            }),
            Command::Speed(percent) => self.remote_speed(*percent),
            Command::Volume(percent) => self.remote_volume(*percent),
            _ => return None,
        })
    }

    /// 字幕、弹幕、连播、缩放等开关；`None` 表示不是这类命令。
    fn remote_view_switch(&mut self, command: &pholix_remote::Command) -> Option<bool> {
        use pholix_remote::Command;
        Some(match command {
            Command::Subtitle(on) => self.set_play_pref(PlayPref::Subtitle, *on),
            Command::Danmaku(on) => self.set_play_pref(PlayPref::Danmaku, *on),
            Command::Repeat(on) => self.set_repeat_one(*on),
            Command::ToggleRepeat => self.set_repeat_one(!self.repeat_one),
            Command::NextSubtitle => self.cycle_subtitle(),
            Command::NextDanmaku => self.cycle_danmaku(),
            Command::Scale(mode) => {
                if self.scale_mode() == (*mode).min(2) {
                    false
                } else {
                    self.set_scale(*mode);
                    true
                }
            }
            _ => return None,
        })
    }

    /// 把域内倍速命令落地到播放器与设置。
    fn remote_speed(&mut self, percent: u16) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        let rate = f32::from(percent) / 100.0;
        clip.set_rate(rate);
        self.play_rate = rate;
        self.settings.set_speed(rate);
        self.record_speed(rate);
        self.persist_play_prefs();
        true
    }

    /// 把字幕/弹幕开关设成指定值；已经是目标值就不算脏。
    fn set_play_pref(&mut self, pref: PlayPref, on: bool) -> bool {
        let flag = match pref {
            PlayPref::Subtitle => &mut self.subtitle_on,
            PlayPref::Danmaku => &mut self.danmaku_on,
        };
        if *flag == on {
            return false;
        }
        *flag = on;
        self.persist_play_prefs();
        true
    }

    /// 音量同时写设置并落盘，有无播放器都生效。
    fn remote_volume(&mut self, percent: u8) -> bool {
        if let Some(clip) = self.media.as_ref() {
            clip.set_volume(f32::from(percent) / 100.0);
        }
        self.settings.set_volume(percent);
        save_settings(self.settings.settings());
        true
    }

    /// 有播放器才执行；没有就返回 `false`（命令仍算已消费）。
    fn with_media(&self, action: impl FnOnce(&Player)) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        action(clip);
        true
    }

    /// 追加一条按时间顺序的日志，超出容量丢弃最旧项。
    fn push_log(&mut self, line: impl Into<String>) {
        if self.logs.len() >= LOG_CAPACITY {
            self.logs.pop_front();
        }
        self.logs.push_back(line.into());
    }

    /// 设置用户可见错误，同时写一条日志，供遥控页回看。
    fn set_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.push_log(pholix_ui::tf!("log.error", ("message", &message)));
        self.error = Some(message);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn remote_snapshot(&self) -> pholix_remote::Status {
        let (playing, position, duration) = self.media.as_ref().map_or((false, 0.0, 0.0), |clip| {
            (
                clip.is_playing(),
                clip.time(),
                clip.duration().unwrap_or(0.0),
            )
        });
        let screen = format!("{:?}", self.screen);
        let title = if self.player_title.is_empty() {
            screen.clone()
        } else if self.player_artist.is_empty() || self.player_artist == self.player_title {
            self.player_title.clone()
        } else {
            format!("{} · {}", self.player_title, self.player_artist)
        };
        pholix_remote::Status {
            title,
            artist: self.player_artist.clone(),
            screen,
            artwork: self.player_artwork.clone(),
            url: self.episode_url.clone(),
            has_media: self.media.is_some(),
            playing,
            position,
            duration,
            volume: self
                .media
                .as_ref()
                .map_or(100.0, |clip| f64::from(clip.volume()) * 100.0),
            speed: self
                .media
                .as_ref()
                .map_or(1.0, |clip| f64::from(clip.rate())),
            subtitle: self.subtitle_on,
            danmaku: self.danmaku_on,
            repeat_one: self.repeat_one,
            scale: self.settings.scale_mode(),
            subtitle_track: self.subtitle_track_label().unwrap_or_default(),
            danmaku_track: self.danmaku_track_label().unwrap_or_default(),
            logs: self.logs.iter().cloned().collect(),
            media_key: if self.media.is_some() {
                self.media_key.clone()
            } else {
                String::new()
            },
            live: self.player_from_live,
        }
    }

    /// 收下插件 `openWeb` 请求并打开登录页；同一时间只显示一个，后者覆盖前者。
    fn poll_web(&mut self) -> bool {
        let mut dirty = false;
        while let Ok(url) = self.web_rx.try_recv() {
            if self.screen != Screen::Web {
                self.web_back = self.screen;
            }
            self.web = Some(WebState { url });
            self.screen = Screen::Web;
            dirty = true;
        }
        dirty
    }

    /// 收下 `/spider-api /play` 的播放地址并起播。
    fn poll_spider_play(&mut self) -> bool {
        let mut dirty = false;
        while let Ok(url) = self.spider_rx.try_recv() {
            self.push_log(pholix_ui::tf!("log.debug_play", ("url", &url)));
            self.play_external(&url, pholix_ui::t!("app.debug_title"));
            dirty = true;
        }
        dirty
    }

    /// 密钥页按 Enter 保存后回到设置页。
    fn poll_keys(&mut self) -> bool {
        let Some(keys) = self.keys.as_ref() else {
            return false;
        };
        if !keys.saved() {
            return false;
        }
        let (subdl, opensubtitles, subsource, assrt) = keys.values();
        self.keys = None;
        self.settings
            .set_subtitle_keys(subdl, opensubtitles, subsource, assrt);
        save_settings(self.settings.settings());
        self.settings.set_note(pholix_ui::tf!(
            "settings.keys_saved",
            (
                "count",
                &pholix_feature_settings::key_count(&self.settings.settings())
            )
        ));
        self.screen = Screen::Settings;
        true
    }

    /// 关闭网页登录页并回到来源页面。
    fn close_web(&mut self) -> bool {
        if self.screen != Screen::Web {
            return false;
        }
        self.web = None;
        self.screen = self.web_back;
        true
    }

    /// 用系统默认浏览器打开当前登录页。
    fn open_external_web(&mut self, tx: &mut Tx) -> bool {
        let Some(url) = self.web.as_ref().map(|web| web.url.clone()) else {
            return false;
        };
        if let Err(error) = tx.open_url(&url) {
            self.set_error(pholix_ui::tf!("app.open_browser_failed", ("error", &error)));
        }
        true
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

    fn open_next_dialog(&mut self) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        while let Some(request) = self.dialog_queue.pop_front() {
            let DialogRequest {
                options,
                reply,
                session,
            } = request;
            let link = match (reply, session) {
                (Some(reply), None) => DialogLink::Reply(reply),
                (None, Some(session)) => DialogLink::Session(DialogSessionState {
                    commands: session.commands,
                    outcomes: session.outcomes,
                }),
                _ => continue,
            };
            let callback = matches!(link, DialogLink::Session(_));
            match DialogState::parse(&options, self.screen, callback) {
                Ok(mut dialog) => {
                    dialog.link = Some(link);
                    self.dialog = Some(dialog);
                    self.screen = Screen::Dialog;
                    return true;
                }
                Err(error) => {
                    // 解析失败：无回调对话框按取消回 null；回调式对话框把错误抛回插件线程。
                    match link {
                        DialogLink::Reply(reply) => {
                            let _ = reply.send(None);
                        }
                        DialogLink::Session(session) => {
                            let _ = session.commands.send(DialogCommand::Fail(error));
                        }
                    }
                }
            }
        }
        false
    }

    /// 关闭当前对话框并恢复来源页面。
    fn finish_dialog(&mut self) -> bool {
        let Some(dialog) = self.dialog.take() else {
            return false;
        };
        self.screen = dialog.previous;
        self.open_next_dialog();
        true
    }

    /// 对话框里的 Enter：无回调对话框提交后立即关闭；回调式对话框等补丁决定。
    fn dialog_activate(&mut self) -> bool {
        if !self.dialog.as_mut().is_some_and(DialogState::activate) {
            return false;
        }
        if self.dialog.as_ref().is_some_and(DialogState::finished) {
            return self.finish_dialog();
        }
        true
    }

    fn dialog_select(&mut self, index: usize) -> bool {
        if !self
            .dialog
            .as_mut()
            .is_some_and(|dialog| dialog.select(index))
        {
            return false;
        }
        if index >= self.dialog.as_ref().map_or(0, |dialog| dialog.fields.len())
            && self.dialog.as_ref().is_some_and(DialogState::finished)
        {
            return self.finish_dialog();
        }
        true
    }

    /// Depot 结果落地；`Vod` 直接进首页，`Depot` 则替换候选列表。
    fn apply_config_document(&mut self, document: ConfigDocument) -> bool {
        match document {
            ConfigDocument::Vod(config) => {
                self.adopt_config(*config);
                true
            }
            ConfigDocument::Depot(entries) => {
                let Some(depot) = self.depot.as_mut() else {
                    return false;
                };
                depot.entries = entries;
                depot.cursor = 0;
                depot.error = None;
                true
            }
        }
    }

    fn adopt_config(&mut self, config: VodConfig) {
        catalog::configure(&config);
        self.remember_config(&config);
        self.settings.set_config_service(&config.service);
        self.parses = config.parses;
        self.config_flags = config.flags;
        self.config_danmaku = config.danmaku;
        self.home = HomeState::new(config.sites);
        self.home.set_notice(&config.notice);
        self.home_menu = None;
        self.queue_wall(&config.wallpaper);
        self.queue_logo(&config.logo);
        self.depot = None;
        self.current_site = None;
        self.current_category = None;
        self.screen = Screen::Home;
        self.error = None;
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

    /// 把当前配置写入 `Config` 表，整库备份才有可校验的配置。
    #[cfg(not(target_arch = "wasm32"))]
    fn remember_config(&self, config: &VodConfig) {
        let Some(db) = self.history_db.0.as_ref() else {
            return;
        };
        let Ok(json) = serde_json::to_string(config) else {
            return;
        };
        if json.is_empty() {
            return;
        }
        let url = self.settings.settings().config_url;
        let _ = db.save_config(&pholix_store::model::ConfigRecord {
            time: now_millis(),
            url: (!url.is_empty()).then_some(url),
            json: Some(json),
            name: Some(pholix_ui::t!("config.current").to_owned()),
            ..pholix_store::model::ConfigRecord::default()
        });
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

    /// 收下 Depot 子配置结果；返回状态是否变化。
    /// 频道级 EPG 后台下载结果：更新已打开的节目单行。
    fn poll_epg_state(&mut self) -> bool {
        let Some(epg) = self.epg_state.as_mut() else {
            return false;
        };
        let Some(rx) = epg.pending.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(programs) => {
                epg.apply_programs(programs);
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                epg.pending = Some(rx);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        }
    }

    fn poll_depot(&mut self) -> bool {
        let Some(depot) = self.depot.as_mut() else {
            return false;
        };
        let Some(rx) = depot.pending.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok(document)) => {
                let selected = self
                    .depot
                    .as_ref()
                    .and_then(|depot| depot.entries.get(depot.cursor))
                    .map(|entry| entry.url.clone());
                if let Some(url) = selected {
                    self.settings.set_config_url(url);
                    save_settings(self.settings.settings());
                }
                self.apply_config_document(document)
            }
            Ok(Err(message)) => {
                if let Some(depot) = self.depot.as_mut() {
                    depot.error = Some(message);
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                if let Some(depot) = self.depot.as_mut() {
                    depot.pending = Some(rx);
                }
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                if let Some(depot) = self.depot.as_mut() {
                    depot.error = Some(pholix_ui::t!("config.thread_exited").to_owned());
                }
                true
            }
        }
    }

    fn home_down(&mut self) -> bool {
        match self.home_menu {
            Some(index) if index + 1 < 5 => {
                self.home_menu = Some(index + 1);
                true
            }
            Some(_) => {
                self.home_menu = None;
                true
            }
            None => self.home.move_down(),
        }
    }

    fn home_up(&mut self) -> bool {
        match self.home_menu {
            Some(0) => false,
            Some(index) => {
                self.home_menu = Some(index - 1);
                true
            }
            None if self.home.cursor().index() == 0 => {
                self.home_menu = Some(4);
                true
            }
            None => self.home.move_up(),
        }
    }

    /// 首页动作条：`0` 直播、`1` 历史、`2` 搜索、`3` 收藏、`4` 设置。
    fn open_home_menu(&mut self, index: usize) -> bool {
        self.home_menu = None;
        match index {
            0 => self.open_live(),
            1 => self.open_history(),
            2 => self.open_search(),
            3 => self.open_favorites(),
            4 => self.open_settings(),
            _ => false,
        }
    }

    fn open_selected_site(&mut self) -> bool {
        self.home_menu = None;
        let Some(site) = self.home.selected().cloned() else {
            return false;
        };
        self.current_site = Some(site.clone());
        self.browse = BrowseState::default();
        self.error = None;
        self.screen = Screen::Browse;
        self.pending = catalog::home(site, self.wake.0.clone());
        true
    }

    fn open_selected_category(&mut self) -> bool {
        let (Some(site), Some(category)) =
            (self.current_site.clone(), self.current_category.clone())
        else {
            return false;
        };
        let extend = if site.kind == Some(1) || site.kind == Some(4) {
            self.browse.extend()
        } else {
            std::collections::BTreeMap::new()
        };
        self.list = None;
        self.error = None;
        self.screen = Screen::List;
        self.list_page = 1;
        self.list_pages = 0;
        self.list_append = false;
        self.pending = catalog::category(
            site,
            category.type_id,
            extend,
            "1".to_owned(),
            self.wake.0.clone(),
        );
        true
    }

    /// 列表页下一页；无更多、请求在途或不在列表页时返回 `false`。
    fn load_more(&mut self) -> bool {
        if self.screen != Screen::List
            || self.list_append
            || self.pending.is_some()
            || !self.list.as_ref().is_some_and(ListState::has_more)
        {
            return false;
        }
        let (Some(site), Some(category)) =
            (self.current_site.clone(), self.current_category.clone())
        else {
            return false;
        };
        let page = self.list_page + 1;
        self.pending = catalog::category(
            site,
            category.type_id,
            self.browse.extend(),
            page.to_string(),
            self.wake.0.clone(),
        );
        if self.pending.is_none() {
            return false;
        }
        self.list_page = page;
        self.list_append = true;
        true
    }

    fn open_selected_vod(&mut self) -> bool {
        let Some(site) = self.current_site.clone() else {
            return false;
        };
        let Some(id) = self
            .list
            .as_ref()
            .and_then(|list| list.selected())
            .map(|vod| vod.vod_id.clone())
        else {
            return false;
        };
        self.detail = None;
        self.reset_covers();
        self.error = None;
        self.screen = Screen::Detail;
        self.pending = catalog::detail(site, id, self.wake.0.clone());
        true
    }

    fn back(&mut self) -> bool {
        if self.screen == Screen::Settings && self.plugins.take().is_some() {
            return true;
        }
        if matches!(self.screen, Screen::Settings | Screen::DanmakuSearch)
            && self.text_edit.take().is_some()
        {
            return true;
        }
        self.error = None;
        if self.screen == Screen::Home && self.home_menu.take().is_some() {
            return true;
        }
        match self.screen {
            Screen::Home
            | Screen::Web
            | Screen::Dialog
            | Screen::Player
            | Screen::DanmakuSearch
            | Screen::Update => self.back_leave(),
            Screen::Picker
            | Screen::Keys
            | Screen::SubtitleServices
            | Screen::TranslationServiceEdit
            | Screen::ChatGptAccount
            | Screen::TranslationServices => self.back_overlay(),
            _ => self.back_page(),
        }
    }

    /// 普通页面的上一层：只改屏幕。
    fn back_page(&mut self) -> bool {
        self.screen = match self.screen {
            Screen::Browse => Screen::Home,
            Screen::List => Screen::Browse,
            Screen::Detail => Screen::List,
            Screen::Cast => Screen::Settings,
            Screen::Epg => Screen::Live,
            Screen::AudioEffect => Screen::Player,
            _ => Screen::Home,
        };
        true
    }

    /// 浮层页面：清掉浮层状态再回到宿主屏幕。
    fn back_overlay(&mut self) -> bool {
        match self.screen {
            Screen::Picker => {
                self.picker = None;
                self.screen = Screen::Player;
            }
            Screen::Keys => {
                self.keys = None;
                self.screen = Screen::Settings;
            }
            Screen::SubtitleServices => {
                self.subtitle_services = None;
                self.screen = Screen::Settings;
            }
            Screen::TranslationServiceEdit => {
                self.translation_edit = None;
                self.translation_probe_rx = None;
                self.screen = Screen::TranslationServices;
            }
            Screen::ChatGptAccount => {
                self.cancel_chatgpt_sign_in();
                self.chatgpt_page = None;
                self.screen = Screen::TranslationServices;
            }
            _ => {
                self.translation_services = None;
                self.translation_sort_rx = None;
                self.translation_sort_pending = 0;
                self.translation_sort_timings.clear();
                self.screen = Screen::Settings;
            }
        }
        true
    }

    /// 有额外收尾的页面：网页、弹窗、播放、搜索弹幕、更新。
    fn back_leave(&mut self) -> bool {
        match self.screen {
            Screen::Home => false,
            Screen::Web => self.close_web(),
            Screen::Update => self.close_update(),
            Screen::Dialog => {
                if let Some(dialog) = self.dialog.as_mut() {
                    if !dialog.cancelable {
                        return false;
                    }
                    dialog.cancel();
                }
                self.finish_dialog();
                true
            }
            Screen::DanmakuSearch => {
                self.danmaku_search_page = None;
                self.danmaku_manual = None;
                self.screen = Screen::Player;
                true
            }
            _ => {
                self.clear_preload();
                self.cancel_translation_task();
                if let Some(clip) = self.media.take() {
                    clip.pause();
                }
                self.screen = self.player_back;
                true
            }
        }
    }

    /// 后台任务完成；返回状态是否变化。
    fn apply_loaded(&mut self, loaded: Loaded) -> bool {
        self.pending = None;
        match loaded {
            Loaded::Page(page) => self.apply_loaded_page(*page),
            Loaded::Detail { vod, danmaku } => self.apply_loaded_detail(vod, danmaku),
            Loaded::Play(play) => self.apply_loaded_play(*play),
            Loaded::Parsed { url, header } => {
                if self.screen != Screen::Player {
                    return false;
                }
                self.start_player(&url, &header, false);
                true
            }
            Loaded::Search(hits) => {
                let Some(search) = self.search.as_mut() else {
                    return false;
                };
                search.set_hits(
                    hits.into_iter()
                        .map(|hit| pholix_feature_search::SearchHit {
                            site: hit.site,
                            vod: hit.vod,
                        })
                        .collect(),
                );
                self.screen == Screen::Search
            }
            Loaded::Failed(message) => {
                if let Some(search) = self.search.as_mut() {
                    search.set_loading(false);
                }
                if self.list_append {
                    self.list_append = false;
                    self.list_page = self.list_page.saturating_sub(1).max(1);
                }
                self.set_error(message);
                true
            }
        }
    }

    /// 首页/分类载荷：分类页换整页，列表页按追加标记合并或新建。
    fn apply_loaded_page(&mut self, page: VodResult) -> bool {
        match self.screen {
            Screen::Browse => {
                let Some(site) = self.current_site.clone() else {
                    return false;
                };
                self.browse = BrowseState::with_categories(site.name.clone(), page.categories);
                true
            }
            Screen::List => {
                self.list_pages = page.pagecount.unwrap_or(0);
                if self.list_append {
                    self.append_list_page(page);
                } else {
                    self.open_list_page(page);
                }
                true
            }
            _ => false,
        }
    }

    /// 翻页追加：空页时回退缩页数，保留已有列表。
    fn append_list_page(&mut self, page: VodResult) {
        self.list_append = false;
        if page.list.is_empty() {
            self.list_pages = i64::from(self.list_page);
        }
        let from = self.list.as_ref().map_or(0, |list| list.items().len());
        if let Some(list) = self.list.as_mut() {
            list.append(page.list);
            list.set_pages(self.list_page, self.list_pages);
        } else {
            let title = self
                .current_category
                .as_ref()
                .map_or_else(String::new, |category| category.type_name.clone());
            let mut list = ListState::new(title, page.list);
            list.set_pages(self.list_page, self.list_pages);
            self.list = Some(list);
        }
        self.queue_list_covers(from);
    }

    /// 换页：新建列表并重排封面。
    fn open_list_page(&mut self, page: VodResult) {
        let title = self
            .current_category
            .as_ref()
            .map_or_else(String::new, |category| category.type_name.clone());
        let mut list = ListState::new(title, page.list);
        list.set_pages(self.list_page, self.list_pages);
        self.list = Some(list);
        self.reset_covers();
        self.queue_list_covers(0);
    }

    /// 详情载荷：带收藏与倒序偏好建页，并排详情封面。
    fn apply_loaded_detail(
        &mut self,
        vod: Box<pholix_core::model::Vod>,
        danmaku: Vec<Danmaku>,
    ) -> bool {
        if self.screen != Screen::Detail {
            return false;
        }
        self.set_danmaku_sources(danmaku);
        let pic = vod.vod_pic.clone();
        let headers = self
            .current_site
            .as_ref()
            .map(|site| site.header.clone())
            .unwrap_or_default();
        let mut detail = DetailState::new(*vod);
        self.rev_sort = false;
        self.rev_play = false;
        if let Some(site) = self.current_site.as_ref() {
            let key = pholix_core::browse::history_key(&site.key, &detail.vod().vod_id, 0);
            detail.set_favorite(self.history_db.is_favorite(&key));
            if let Some(record) = self.history_db.load(&key) {
                self.rev_sort = record.rev_sort;
                self.rev_play = record.rev_play;
                if record.rev_sort {
                    detail.reverse_episodes();
                }
            }
        }
        self.detail = Some(detail);
        self.reset_covers();
        self.enqueue_cover(CoverSlot::Detail, &pic, &headers);
        true
    }

    /// 播放载荷：先取地址，再按需走解析，最后起播。
    fn apply_loaded_play(&mut self, play: VodResult) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        let Some(source) = play_source(&play) else {
            self.set_error(pholix_ui::t!("player.empty_url"));
            return true;
        };
        if needs_parse(&play, &self.config_flags) {
            self.start_parse_or_web(&source, &play);
            return true;
        }
        self.apply_play_metadata(&play);
        self.start_player(&source, &play.header, true);
        true
    }

    /// 需要解析的播放载荷：type 1 走 JSON 服务，其余交给系统 WebView 解析页。
    fn start_parse_or_web(&mut self, source: &str, play: &VodResult) {
        // 解析服务只替换播放地址；位置、跳过段、弹幕与元数据仍来自播放载荷。
        self.apply_play_metadata(play);
        let parse = self
            .parses
            .iter()
            .find(|parse| {
                parse.kind == Some(1) && (play.jx_from.is_empty() || parse.name == play.jx_from)
            })
            .or_else(|| self.parses.iter().find(|parse| parse.kind == Some(1)))
            .cloned();
        if let Some(parse) = parse {
            self.pending = catalog::parse_json(
                parse,
                source.to_owned(),
                play.header.clone(),
                self.wake.0.clone(),
            );
            return;
        }
        let Some(jxs) = web_jxs(&self.parses, &play.jx_from) else {
            self.set_error(pholix_ui::t!("config.no_parse"));
            return;
        };
        self.start_web_parse(&jxs, source, play);
    }

    fn selected_category(&mut self) {
        self.current_category = self.browse.selected().cloned();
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
struct CastSnapshot {
    uri: String,
    transport: pholix_dlna::renderer::TransportState,
    position: u64,
    duration: u64,
    volume: u8,
    muted: bool,
}

/// 锁住渲染器并取走一份状态；调用方随后可再锁一次回写。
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

/// 方向与动作键；`None` 表示不是这类命令。
fn remote_nav_key(command: &pholix_remote::Command) -> Option<Key> {
    use pholix_remote::Command;
    Some(match command {
        Command::Up => Key::Up,
        Command::Down => Key::Down,
        Command::Left => Key::Left,
        Command::Right => Key::Right,
        Command::Enter => Key::Enter,
        Command::Back => Key::Escape,
        Command::Menu => Key::ContextMenu,
        Command::Digit(digit) => Key::Text(digit.to_string()),
        _ => return None,
    })
}

/// 媒体键；`None` 表示不是这类命令。
fn remote_media_key(command: &pholix_remote::Command) -> Option<Key> {
    use pholix_remote::Command;
    Some(match command {
        Command::PlayPause => Key::Media(MediaKey::PlayPause),
        Command::Next => Key::Media(MediaKey::Next),
        Command::Previous => Key::Media(MediaKey::Previous),
        Command::FastForward => Key::Media(MediaKey::FastForward),
        Command::Rewind => Key::Media(MediaKey::Rewind),
        _ => return None,
    })
}

fn poll(state: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let mut dirty = poll_front(state, tx);
    dirty |= poll_services(state, tx);
    dirty |= poll_web_page(state);
    dirty |= poll_page_actions(state);
    dirty |= poll_cast_channels(state);
    dirty |= poll_epg_channels(state);
    dirty |= poll_covers(state);
    dirty |= poll_subtitles(state, now);
    dirty |= poll_danmaku(state);
    dirty |= poll_page_load(state);
    dirty |= poll_tick(state, now);
    dirty |= poll_playback(state, now);
    dirty
}

/// 每帧先处理外部起播请求、点击队列与字体注册；它们是用户动作的直接后果。
fn poll_front(state: &mut AppState, tx: &mut Tx) -> bool {
    let mut dirty = poll_external_play(state, tx);
    dirty |= poll_taps(state, tx);
    dirty |= poll_fonts(state, tx);
    dirty
}

/// 插件要求「用系统播放器打开」时的一次交接。
fn poll_external_play(state: &mut AppState, tx: &mut Tx) -> bool {
    let Some(url) = state.pending_external_play.take() else {
        return false;
    };
    let result = match pholix_platform::open_external(&url) {
        Ok(()) => Ok(()),
        Err(_) => tx.open_url(&url).map_err(|error| format!("{error}")),
    };
    match result {
        Ok(()) => state.push_log(pholix_ui::tf!("app.external_handoff", ("url", &url))),
        Err(error) => state.set_error(pholix_ui::tf!("app.open_link_failed", ("error", &error))),
    }
    true
}

fn poll_taps(state: &mut AppState, tx: &mut Tx) -> bool {
    let mut dirty = false;
    for tap in state.taps.drain() {
        dirty |= poll_tap(state, tap, tx);
    }
    dirty
}

/// 一条点击：屏幕专属的处理先于通用 `apply_tap`。
fn poll_tap(state: &mut AppState, tap: pholix_ui::Tap, tx: &mut Tx) -> bool {
    match (state.screen, tap) {
        (Screen::Web, pholix_ui::Tap::WebExternal) => state.open_external_web(tx),
        (Screen::Update, pholix_ui::Tap::UpdateConfirm) => state.update_confirm(tx),
        (Screen::Update, pholix_ui::Tap::UpdateCancel) => state.update_cancel(),
        (Screen::Dialog, pholix_ui::Tap::DialogCopy) => {
            if let Some(dialog) = state.dialog.as_mut() {
                dialog.copy_message(tx);
            }
            false
        }
        (_, pholix_ui::Tap::PlayerLocalSubtitle) => {
            state.pick_local_subtitle(tx);
            false
        }
        (_, pholix_ui::Tap::PlayerSubtitleExport) => {
            state.export_subtitle(tx);
            false
        }
        (_, pholix_ui::Tap::PlayerShare) => {
            state.share_playback(tx);
            false
        }
        _ => state.apply_tap(tap),
    }
}

/// 字幕/弹幕字体与系统字体选择。
fn poll_fonts(state: &mut AppState, tx: &mut Tx) -> bool {
    let mut dirty = false;
    if let Some(bytes) = state.pending_subtitle_font.take() {
        dirty |= register_font(state, tx, bytes, FontTarget::Subtitle);
    }
    if let Some(bytes) = state.pending_danmaku_font.take() {
        dirty |= register_font(state, tx, bytes, FontTarget::Danmaku);
    }
    if let Some(slot) = state.pending_font_pick.take() {
        state.pick_external_font(slot, tx);
        dirty = true;
    }
    dirty
}

/// 字体注册到指定目标；注册失败只记一条日志。
fn register_font(state: &mut AppState, tx: &mut Tx, bytes: Vec<u8>, target: FontTarget) -> bool {
    let families = tx.add_font(bytes);
    match families.first().cloned() {
        Some(family) => match target {
            FontTarget::Subtitle => state.subtitle_font_family = Some(family),
            FontTarget::Danmaku => state.danmaku_font_family = Some(family),
        },
        None => state.push_log(match target {
            FontTarget::Subtitle => pholix_ui::t!("font.register_failed_subtitle"),
            FontTarget::Danmaku => pholix_ui::t!("font.register_failed_danmaku"),
        }),
    }
    true
}

/// 字体注册的目标槽位。
#[derive(Clone, Copy)]
enum FontTarget {
    Subtitle,
    Danmaku,
}

/// 后台服务通道：远端、EPG、站点选择、快捷键、翻译、ChatGPT、更新、投屏、网页、弹窗。
fn poll_services(state: &mut AppState, tx: &mut Tx) -> bool {
    let mut dirty = false;
    dirty |= state.poll_remote(tx);
    dirty |= state.poll_epg_state();
    dirty |= state.poll_depot();
    dirty |= state.poll_keys();
    dirty |= state.poll_translation_models();
    dirty |= state.poll_translation_probe();
    dirty |= state.poll_translation_sort();
    dirty |= state.poll_translation_edit();
    dirty |= state.poll_chatgpt(tx);
    dirty |= state.poll_update();
    dirty |= state.poll_text_edit();
    dirty |= state.pump_cast_receive();
    dirty |= state.poll_web();
    dirty |= state.poll_spider_play();
    dirty |= state.poll_dialog();
    dirty |= state.poll_source_fallback();
    dirty
}

fn poll_web_page(state: &mut AppState) -> bool {
    let mut dirty = false;
    #[cfg(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_os = "ios"
    ))]
    if let Some((jxs, url)) = state
        .web_parse_probe
        .take()
        .filter(|_| !pholix_js::proxy_local_base().is_empty())
    {
        state.start_web_parse(&jxs, &url, &VodResult::default());
        dirty = true;
    }
    dirty |= state.poll_web_parse();
    if state.screen != Screen::Player && state.web_parse.is_some() {
        state.close_web_parse();
        dirty = true;
    }
    dirty
}

/// 搜索页与弹幕搜索页把选中项动作交回状态机执行。
fn poll_page_actions(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(action) = state.search.as_mut().and_then(SearchState::take_action) {
        dirty |= state.handle_search_action(action);
    }
    let action = state
        .danmaku_search_page
        .as_mut()
        .and_then(DanmakuSearchState::take_action);
    if let Some(action) = action {
        dirty |= state.handle_danmaku_search_action(action);
    }
    dirty
}

fn poll_cast_channels(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.cast_rx.take() {
        match rx.try_recv() {
            Ok(msg) => {
                let started = matches!(msg, CastMsg::Started(_));
                state.cast.apply(msg);
                if started {
                    state.start_cast_poll();
                }
                dirty = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.cast_rx = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.cast.searching = false;
                dirty = true;
            }
        }
    }
    if let Some(rx) = state.cast_poll.take() {
        match rx.try_recv() {
            Ok(msg) => {
                state.cast.apply(msg);
                dirty = true;
                state.cast_poll = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.cast_poll = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
        }
    }
    dirty
}

fn poll_epg_channels(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.epg_pending.take() {
        match rx.try_recv() {
            Ok(epg) => {
                state.epg = epg;
                state.refresh_epg_labels();
                dirty = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.epg_pending = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => dirty = true,
        }
    }
    dirty
}

/// 封面按槽位流水线：取回一张就填槽并启动下一张。
fn poll_covers(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some((epoch, slot, rx)) = state.cover_pending.take() {
        match rx.try_recv() {
            Ok(Ok(bytes)) => {
                if epoch == state.cover_epoch && state.set_cover(slot, bytes) {
                    dirty = true;
                }
            }
            Ok(Err(_)) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                state.cover_pending = Some((epoch, slot, rx));
            }
        }
        state.start_next_cover();
    }
    dirty
}

fn poll_subtitles(state: &mut AppState, now: f64) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.subtitle_pending.take() {
        match rx.try_recv() {
            Ok(payload) => dirty |= state.apply_subtitle_payload(payload),
            Err(std::sync::mpsc::TryRecvError::Empty) => state.subtitle_pending = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.cancel_translation_task();
                dirty = true;
            }
        }
    }
    dirty |= state.poll_translation_progress();
    state.poll_playback_report(now);
    if let Some(rx) = state.subtitle_search.take() {
        match rx.try_recv() {
            Ok(Ok((subs, more))) => {
                state.subtitle_more = more;
                state.accept_online_subtitles(subs);
                dirty = true;
            }
            Ok(Err(message)) => {
                state.subtitle_note = message;
                dirty = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.subtitle_search = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.subtitle_note = pholix_ui::t!("subtitle.err_search_cancelled").to_owned();
                dirty = true;
            }
        }
    }
    dirty
}

fn poll_danmaku(state: &mut AppState) -> bool {
    let mut dirty = poll_danmaku_retrieve(state);
    dirty |= poll_danmaku_search(state);
    dirty |= poll_danmaku_manual(state);
    dirty |= poll_danmaku_stream(state);
    dirty
}

/// 插件拉回的弹幕：按设置重算轨道后再替换当前列表。
fn poll_danmaku_retrieve(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.danmaku_pending.take() {
        match rx.try_recv() {
            Ok(entries) => {
                state.danmaku_lanes =
                    danmaku_lane_plan(&entries, f64::from(state.settings.danmaku_seconds()));
                state.danmaku = entries;
                dirty = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.danmaku_pending = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => dirty = true,
        }
    }
    dirty
}

fn poll_danmaku_search(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.danmaku_search.take() {
        match rx.try_recv() {
            Ok(result) => {
                state.apply_danmaku_search(result);
                dirty = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.danmaku_search = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.danmaku_search_key = None;
                dirty = true;
            }
        }
    }
    dirty
}

fn poll_danmaku_manual(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.danmaku_manual.take() {
        match rx.try_recv() {
            Ok(result) => {
                if state.screen == Screen::DanmakuSearch {
                    if let Some(page) = state.danmaku_search_page.as_mut() {
                        match result {
                            Ok(items) => page.set_results(items),
                            Err(message) => page.set_error(&message),
                        }
                    }
                    dirty = true;
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => state.danmaku_manual = Some(rx),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                if state.screen == Screen::DanmakuSearch {
                    if let Some(page) = state.danmaku_search_page.as_mut() {
                        page.set_error(pholix_ui::t!("danmaku_search.cancelled"));
                    }
                    dirty = true;
                }
            }
        }
    }
    dirty
}

/// 弹幕流：一次取空队列，时间戳对齐当前播放位置，超量时丢最旧。
fn poll_danmaku_stream(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = state.danmaku_stream.take() {
        let now = state.media.as_ref().map_or(0.0, Player::time);
        let mut incoming = Vec::new();
        let mut closed = false;
        loop {
            match rx.try_recv() {
                Ok(entries) => incoming.extend(entries),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    closed = true;
                    break;
                }
            }
        }
        if !closed {
            state.danmaku_stream = Some(rx);
        }
        if !incoming.is_empty() {
            for entry in &mut incoming {
                entry.time = now;
            }
            state.danmaku.append(&mut incoming);
            state.danmaku.retain(|entry| entry.time >= now - 120.0);
            if state.danmaku.len() > 2000 {
                let drop = state.danmaku.len() - 2000;
                state.danmaku.drain(..drop);
            }
            state.danmaku_lanes =
                danmaku_lane_plan(&state.danmaku, f64::from(state.settings.danmaku_seconds()));
            dirty = true;
        }
    }
    dirty
}

/// 页面加载结果与预加载任务。
fn poll_page_load(state: &mut AppState) -> bool {
    let mut dirty = false;
    if let Some(rx) = &state.pending {
        match rx.try_recv() {
            Ok(loaded) => dirty = state.apply_loaded(loaded),
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.pending = None;
                dirty = true;
            }
        }
    }
    if state.poll_preload_job() {
        dirty = true;
    }
    dirty
}

/// 定时重绘：直播每 60 秒重算节目名，播放页按弹幕密度定帧率。
fn poll_tick(state: &mut AppState, now: f64) -> bool {
    let mut dirty = false;
    // 直播页每分钟重算“正在播”，跨零点的节目名也会更新。
    if state.screen == Screen::Live && now - state.epg_tick >= 60.0 {
        state.epg_tick = now;
        if !state.epg.is_empty() {
            state.refresh_epg_labels();
            dirty = true;
        }
    }
    // 播放页的时间/状态标签需要稳定重绘；画面本身由媒体后端推送。
    // 弹幕滚动需要逐帧位置，只有确实有弹幕在屏时才提高到 30fps。
    let danmaku_step =
        if state.screen == Screen::Player && state.danmaku_on && !state.danmaku.is_empty() {
            1.0 / 30.0
        } else {
            0.5
        };
    if state.screen == Screen::Player && now - state.tick >= danmaku_step {
        state.tick = now;
        dirty = true;
    }
    dirty
}

/// 播放页每帧：跳过片头片尾、预加载、历史落盘、播毕续播、失败回退。
fn poll_playback(state: &mut AppState, now: f64) -> bool {
    let Some(snapshot) = playback_snapshot(state) else {
        return false;
    };
    let mut dirty = false;
    let time = match skip_target(state, &snapshot) {
        Some(target) => {
            if let Some(clip) = state.media.as_ref() {
                clip.seek(target);
            }
            dirty = true;
            target
        }
        None => snapshot.time,
    };
    if state.preload_tick(now, snapshot.playing) {
        dirty = true;
    }
    state.save_history(time, snapshot.duration, snapshot.ended, now);
    if snapshot.ended && poll_playback_end(state) {
        dirty = true;
    }
    if poll_playback_failure(state) {
        dirty = true;
    }
    dirty
}

/// 播放页这一刻的播放器状态；不在播放页或没有播放器时为 `None`。
struct PlaybackSnapshot {
    time: f64,
    duration: Option<f64>,
    ended: bool,
    playing: bool,
}

fn playback_snapshot(state: &AppState) -> Option<PlaybackSnapshot> {
    if state.screen != Screen::Player {
        return None;
    }
    let clip = state.media.as_ref()?;
    Some(PlaybackSnapshot {
        time: clip.time(),
        duration: clip.duration(),
        ended: matches!(clip.state(), rune::PlayerState::Ended),
        playing: clip.is_playing(),
    })
}

/// 命中片头/片尾段时给出要跳到的秒数；不跳时为 `None`。
fn skip_target(state: &AppState, snapshot: &PlaybackSnapshot) -> Option<f64> {
    let duration_ms = (snapshot.duration.unwrap_or_default() * 1000.0) as i64;
    let position_ms = (snapshot.time * 1000.0) as i64;
    let segment = pholix_playback::skip::active_for(
        &state.skip_segments,
        position_ms,
        state.skip_opening,
        state.skip_ending,
    )
    .or_else(|| {
        pholix_playback::skip::fixed_ending(state.skip_ending, duration_ms)
            .filter(|segment| segment.contains(position_ms))
    })?;
    let target = segment.end_or(duration_ms).max(0) as f64 / 1000.0;
    (target > snapshot.time).then_some(target)
}

/// 播完一集：单集循环、直播顺延、选集下一集。
fn poll_playback_end(state: &mut AppState) -> bool {
    if state.repeat_one {
        if let Some(clip) = state.media.as_ref() {
            let restart = if state.skip_opening > 0 {
                state.skip_opening as f64 / 1000.0
            } else {
                0.0
            };
            clip.seek(restart);
            clip.play();
        }
        return true;
    }
    if state.player_from_live {
        return state.play_next_live_program();
    }
    state.play_next_episode()
}

/// 播放失败：先记错，能自动换线/换集就清掉错误，否则换源搜索。
fn poll_playback_failure(state: &mut AppState) -> bool {
    if state.playback_failed {
        return false;
    }
    let Some(rune::PlayerState::Failed(message)) = state.media.as_ref().map(|clip| clip.state())
    else {
        return false;
    };
    state.playback_failed = true;
    state.error = Some(pholix_ui::tf!("player.failed", ("message", &message)));
    if state.player_from_live {
        if state.settings.settings().live_change && state.next_live_line() {
            state.error = None;
        }
        return true;
    }
    let next_line = state
        .detail
        .as_mut()
        .is_some_and(|detail| detail.move_flag(true))
        && state.play_selected();
    if next_line {
        state.error = None;
        return true;
    }
    state.try_source_fallback();
    true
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

/// 偏好文件：`PHOLIX_SETTINGS` 优先，否则与数据库同目录。
#[cfg(not(target_arch = "wasm32"))]
fn settings_path() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    if let Ok(path) = std::env::var("PHOLIX_SETTINGS")
        && !path.trim().is_empty()
    {
        return Some(path.into());
    }
    history_path().and_then(|path| path.parent().map(|parent| parent.join("settings.json")))
}

/// 备份目录：与数据库同级的 `backup/`。
#[cfg(not(target_arch = "wasm32"))]
fn backup_dir() -> Option<std::path::PathBuf> {
    history_path()?.parent().map(|parent| parent.join("backup"))
}

/// 把本机数据 POST 到目标设备（TV `Action.post`）：要求 200 且正文为 `OK`。
#[cfg(not(target_arch = "wasm32"))]
fn post_sync(
    device: &str,
    kind: pholix_remote::SyncKind,
    force: bool,
    form: &[(String, String)],
) -> Result<(), String> {
    let type_name = match kind {
        pholix_remote::SyncKind::History => "history",
        pholix_remote::SyncKind::Keep => "keep",
    };
    let mut url = format!("{device}/action?do=sync&mode=0&type={type_name}");
    if force {
        url.push_str("&force=true");
    }
    let client = pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
        .map_err(|error| error.to_string())?;
    let mut request = pholix_net::http::Request::new(url);
    request.options.method = "POST".to_owned();
    request.options.headers.insert(
        "Content-Type".to_owned(),
        "application/x-www-form-urlencoded".to_owned(),
    );
    request.options.body = Some(pholix_net::options::form_encode(form));
    let response = client
        .execute(&request)
        .map_err(|error| error.to_string())?;
    if !response.is_success() {
        return Err(format!("HTTP {}", response.status));
    }
    if response.text().trim() != "OK" {
        return Err(pholix_ui::t!("remote.invalid_sync_response").to_owned());
    }
    Ok(())
}

/// 把本地偏好映射成 TV 备份的 `prefers` 字段。/// 把本地偏好映射成 TV 备份的 `prefers` 字段。
#[cfg(not(target_arch = "wasm32"))]
fn backup_prefs(settings: Settings) -> std::collections::BTreeMap<String, serde_json::Value> {
    use serde_json::Value;
    let mut prefs = std::collections::BTreeMap::new();
    prefs.insert("danmaku".to_owned(), Value::Bool(settings.danmaku));
    prefs.insert("subtitle".to_owned(), Value::Bool(settings.subtitle));
    prefs.insert(
        "speed".to_owned(),
        serde_json::Number::from_f64(f64::from(settings.speed)).map_or(Value::Null, Value::Number),
    );
    prefs.insert(
        "cast_receive".to_owned(),
        Value::Bool(settings.cast_receive),
    );
    prefs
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

/// 读取偏好；缺失、损坏或倍速越界时回落默认值。
fn load_settings() -> Settings {
    #[cfg(target_arch = "wasm32")]
    {
        let Some(text) =
            web_storage().and_then(|storage| storage.get_item(WEB_SETTINGS_KEY).ok().flatten())
        else {
            return Settings::default();
        };
        let mut settings: Settings = serde_json::from_str(&text).unwrap_or_default();
        if !settings.speed.is_finite() || !(0.25..=4.0).contains(&settings.speed) {
            settings.speed = 1.0;
        }
        settings
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(text) = settings_path().and_then(|path| std::fs::read_to_string(path).ok()) else {
            return Settings::default();
        };
        let mut settings: Settings = serde_json::from_str(&text).unwrap_or_default();
        if !settings.speed.is_finite() || !(0.25..=4.0).contains(&settings.speed) {
            settings.speed = 1.0;
        }
        settings
    }
}

/// 写入偏好；无路径或写入失败时保持静默，下一轮启动回落默认值。
#[cfg(not(target_arch = "wasm32"))]
fn save_settings(settings: Settings) {
    let Some(path) = settings_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(&settings) {
        let _ = std::fs::write(path, text);
    }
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
enum ChatGptEvent {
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

#[cfg(not(target_arch = "wasm32"))]
fn chatgpt_account_path() -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    catalog::data_dir().map(|dir| dir.join("chatgpt-account.json"))
}

/// 读取保存的 ChatGPT 账号；缺失或损坏时新建并落盘固定 host_id。
fn load_chatgpt_account() -> pholix_subtitle::translate::chatgpt::AccountState {
    use pholix_subtitle::translate::chatgpt::AccountState;
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = chatgpt_account_path()
        && let Ok(text) = std::fs::read_to_string(path)
        && let Some(state) = AccountState::from_json(&text)
    {
        return state;
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(storage) = web_storage()
        && let Ok(Some(text)) = storage.get_item(WEB_CHATGPT_KEY)
        && let Some(state) = AccountState::from_json(&text)
    {
        return state;
    }
    let state = AccountState::new(&format!("urn:uuid:{}", new_chatgpt_host_id()));
    save_chatgpt_account(&state);
    state
}

fn save_chatgpt_account(state: &pholix_subtitle::translate::chatgpt::AccountState) {
    let text = state.to_json();
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path) = chatgpt_account_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let temp = path.with_extension("json.tmp");
        if std::fs::write(&temp, &text).is_ok() {
            let _ = std::fs::rename(&temp, path);
        }
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(storage) = web_storage() {
        let _ = storage.set_item(WEB_CHATGPT_KEY, &text);
    }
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
    /// 只创建一次播放器：场景可重复进入，重复 `play` 不会叠加解码线程。
    fn ensure_media(&mut self) {
        if self.media.is_some() {
            return;
        }
        let bytes: Arc<[u8]> = Arc::from(DEMO_CLIP);
        let clip = Player::stream(MediaStream::from_bytes(bytes, "video/mp4", "mp4"));
        clip.set_volume(f32::from(self.settings.volume()) / 100.0);
        clip.set_looping(true);
        clip.play();
        self.media = Some(clip);
    }

    /// 从详情页当前剧集起播；解析/JX 留给后续引擎选择。
    /// 当前页选中项的默认动作（Enter 或点击）。
    fn activate(&mut self) -> bool {
        match self.screen {
            Screen::Home | Screen::Browse | Screen::List => self.activate_browse(),
            Screen::Player
            | Screen::Detail
            | Screen::Picker
            | Screen::Live
            | Screen::Epg
            | Screen::AudioEffect => self.activate_playback(),
            Screen::Settings
            | Screen::SubtitleServices
            | Screen::TranslationServices
            | Screen::TranslationServiceEdit
            | Screen::ChatGptAccount
            | Screen::Keys => self.activate_services(),
            _ => self.activate_modal(),
        }
    }

    fn activate_browse(&mut self) -> bool {
        match self.screen {
            Screen::Home => match self.home_menu {
                Some(index) => self.open_home_menu(index),
                None => self.open_selected_site(),
            },
            Screen::Browse => {
                self.selected_category();
                self.open_selected_category()
            }
            _ => self.open_selected_vod(),
        }
    }

    fn activate_playback(&mut self) -> bool {
        match self.screen {
            Screen::Player => {
                let Some(clip) = self.media.as_ref() else {
                    return false;
                };
                if clip.state() == rune::PlayerState::Playing {
                    clip.pause();
                } else {
                    clip.play();
                }
                true
            }
            Screen::Detail | Screen::Picker => self.play_selected(),
            Screen::Live => self.play_channel(),
            Screen::Epg => self.play_epg_selected(),
            _ => self.audio_effect_step(1),
        }
    }

    fn activate_services(&mut self) -> bool {
        match self.screen {
            Screen::Settings => self.settings.activate() && self.handle_settings_action(),
            Screen::Keys => false,
            Screen::SubtitleServices => self.toggle_subtitle_service(),
            Screen::TranslationServices => self.activate_translation_service(),
            Screen::TranslationServiceEdit => self
                .translation_edit
                .as_mut()
                .is_some_and(TranslationServiceEditState::activate),
            _ => self.activate_chatgpt_account(),
        }
    }

    fn activate_modal(&mut self) -> bool {
        match self.screen {
            Screen::History => self.play_history(),
            Screen::Favorites => self.open_favorite(),
            Screen::Cast => self.cast_selected(),
            Screen::Dialog => self.dialog_activate(),
            Screen::DanmakuSearch => self
                .danmaku_search_page
                .as_mut()
                .is_some_and(DanmakuSearchState::submit),
            _ => false,
        }
    }

    /// 消费一次点击：按屏幕族分派，落到具体行。
    fn apply_tap(&mut self, tap: pholix_ui::Tap) -> bool {
        if self.screen == Screen::Settings && self.plugins.is_some() {
            match tap {
                pholix_ui::Tap::Plugin(index) => {
                    return self
                        .plugins
                        .as_mut()
                        .is_some_and(|plugins| plugins.select(index));
                }
                pholix_ui::Tap::PluginClear => return self.clear_selected_plugin(),
                _ => {}
            }
        }
        match self.screen {
            Screen::Home | Screen::Browse | Screen::List | Screen::Detail => self.tap_catalog(tap),
            Screen::Player | Screen::Picker | Screen::AudioEffect => self.tap_playback(tap),
            Screen::Live | Screen::Epg => self.tap_guide(tap),
            Screen::Search | Screen::DanmakuSearch => self.tap_find(tap),
            Screen::History | Screen::Favorites => self.tap_library(tap),
            Screen::Settings
            | Screen::SubtitleServices
            | Screen::TranslationServices
            | Screen::TranslationServiceEdit
            | Screen::ChatGptAccount => self.tap_services(tap),
            Screen::Cast | Screen::Dialog | Screen::Web => self.tap_modal(tap),
            _ => false,
        }
    }

    fn tap_catalog(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::Home => self.tap_home(tap),
            Screen::Browse => self.tap_browse(tap),
            Screen::List => self.tap_list(tap),
            Screen::Detail => self.tap_detail(tap),
            _ => false,
        }
    }

    fn tap_home(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Depot(index) => {
                self.depot.as_mut().is_some_and(|depot| depot.select(index)) && self.open_depot()
            }
            pholix_ui::Tap::Home(index) => self.home.select(index) && self.activate(),
            pholix_ui::Tap::HomeMenu(index) => self.open_home_menu(index),
            _ => false,
        }
    }

    fn tap_browse(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Category(index) => {
                let _ = self.browse.select(index);
                self.activate()
            }
            pholix_ui::Tap::Filter(category, filter) => {
                let _ = self.browse.select(category);
                self.browse.cycle_filter(filter)
            }
            _ => false,
        }
    }

    fn tap_list(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::ListMore => self.load_more(),
            pholix_ui::Tap::List(index) => {
                self.list.as_mut().is_some_and(|list| list.select(index)) && self.activate()
            }
            _ => false,
        }
    }

    fn tap_detail(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Flag(index) => self
                .detail
                .as_mut()
                .is_some_and(|detail| detail.select_flag(index)),
            pholix_ui::Tap::Episode(index) => {
                self.detail
                    .as_mut()
                    .is_some_and(|detail| detail.select_episode(index))
                    && self.activate()
            }
            _ => false,
        }
    }

    fn tap_playback(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::Picker => self.tap_picker(tap),
            Screen::AudioEffect => self.tap_audio_effect(tap),
            _ => self.tap_player(tap),
        }
    }

    fn tap_player(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::PlayerToggle
            | pholix_ui::Tap::PlayerPrev
            | pholix_ui::Tap::PlayerNext
            | pholix_ui::Tap::PlayerStep(_)
            | pholix_ui::Tap::PlayerFaster
            | pholix_ui::Tap::PlayerSlower => self.tap_transport(tap),
            pholix_ui::Tap::PlayerSubtitle
            | pholix_ui::Tap::PlayerSubtitleTrack
            | pholix_ui::Tap::PlayerSubtitleTranslate
            | pholix_ui::Tap::PlayerSubtitleEarlier
            | pholix_ui::Tap::PlayerSubtitleLater => self.tap_subtitle_row(tap),
            pholix_ui::Tap::PlayerDanmaku
            | pholix_ui::Tap::PlayerDanmakuTrack
            | pholix_ui::Tap::PlayerDanmakuSearch => self.tap_danmaku_row(tap),
            pholix_ui::Tap::PlayerOpening
            | pholix_ui::Tap::PlayerOpeningReset
            | pholix_ui::Tap::PlayerEnding
            | pholix_ui::Tap::PlayerEndingReset => self.tap_marks(tap),
            _ => self.tap_player_options(tap),
        }
    }

    fn tap_transport(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::PlayerToggle => {
                toggle_playback(self);
                true
            }
            pholix_ui::Tap::PlayerPrev => self.step_episode(false),
            pholix_ui::Tap::PlayerNext => self.step_episode(true),
            pholix_ui::Tap::PlayerStep(frames) => {
                let Some(clip) = self.media.as_ref() else {
                    return false;
                };
                clip.step(frames);
                true
            }
            pholix_ui::Tap::PlayerFaster => self.change_rate(0.25),
            pholix_ui::Tap::PlayerSlower => self.change_rate(-0.25),
            _ => false,
        }
    }

    fn tap_subtitle_row(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::PlayerSubtitle => toggle_play_pref(self, PlayPref::Subtitle),
            pholix_ui::Tap::PlayerSubtitleTrack => self.cycle_subtitle(),
            pholix_ui::Tap::PlayerSubtitleTranslate => {
                self.translate_subtitles();
                true
            }
            pholix_ui::Tap::PlayerSubtitleEarlier => {
                self.adjust_subtitle_delay(-0.5);
                true
            }
            pholix_ui::Tap::PlayerSubtitleLater => {
                self.adjust_subtitle_delay(0.5);
                true
            }
            _ => false,
        }
    }

    fn tap_danmaku_row(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::PlayerDanmaku => toggle_play_pref(self, PlayPref::Danmaku),
            pholix_ui::Tap::PlayerDanmakuTrack => self.cycle_danmaku(),
            pholix_ui::Tap::PlayerDanmakuSearch => self.open_danmaku_search(),
            _ => false,
        }
    }

    fn tap_marks(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::PlayerOpening => self.mark_opening(),
            pholix_ui::Tap::PlayerOpeningReset => self.reset_opening(),
            pholix_ui::Tap::PlayerEnding => self.mark_ending(),
            pholix_ui::Tap::PlayerEndingReset => self.reset_ending(),
            _ => false,
        }
    }

    fn tap_player_options(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::PlayerScale => self.cycle_scale(),
            pholix_ui::Tap::PlayerAudioEffect => self.open_audio_effect(),
            pholix_ui::Tap::PlayerMute => self.media.as_ref().is_some_and(|clip| {
                clip.set_muted(!clip.muted());
                true
            }),
            pholix_ui::Tap::PlayerPip => self.toggle_picture_in_picture(),
            pholix_ui::Tap::PlayerEpisodes => self.open_picker(PickerKind::Episode),
            pholix_ui::Tap::PlayerLines => self.open_picker(PickerKind::Flag),
            pholix_ui::Tap::PlayerRevSort => self.toggle_rev_sort(),
            pholix_ui::Tap::PlayerRevPlay => self.toggle_rev_play(),
            _ => false,
        }
    }

    fn tap_picker(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Flag(index) => {
                if let Some(detail) = self.detail.as_mut() {
                    let _ = detail.select_flag(index);
                }
            }
            pholix_ui::Tap::Episode(index) => {
                if let Some(detail) = self.detail.as_mut() {
                    let _ = detail.select_episode(index);
                }
            }
            _ => return false,
        }
        self.play_selected()
    }

    fn tap_audio_effect(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::AudioEffectRow(index) => {
                self.audio_effect.select(index, &self.settings) && self.audio_effect_step(1)
            }
            _ => false,
        }
    }

    fn tap_guide(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::Epg => self.tap_epg(tap),
            _ => self.tap_live(tap),
        }
    }

    fn tap_live(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::LiveSource => self.switch_live_source(1),
            pholix_ui::Tap::LiveGroup => {
                let moved = self
                    .live
                    .as_mut()
                    .is_some_and(LiveState::move_group_forward);
                if moved {
                    self.reset_covers();
                    self.queue_live_covers();
                }
                moved
            }
            pholix_ui::Tap::Live(index) => {
                self.live
                    .as_mut()
                    .is_some_and(|live| live.select_channel(index))
                    && self.activate()
            }
            _ => false,
        }
    }

    fn tap_epg(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Epg(index) => {
                self.epg_state.as_mut().is_some_and(|epg| epg.select(index))
                    && self.play_epg_selected()
            }
            _ => false,
        }
    }

    fn tap_find(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::DanmakuSearch => self.tap_danmaku_search(tap),
            _ => self.tap_search(tap),
        }
    }

    fn tap_search(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Search(index) => {
                if self
                    .search
                    .as_mut()
                    .is_some_and(|search| search.select(index))
                {
                    return self.handle_search_action(SearchAction::Open(index));
                }
                false
            }
            _ => false,
        }
    }

    fn tap_danmaku_search(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::DanmakuSearchSubmit => self
                .danmaku_search_page
                .as_mut()
                .is_some_and(DanmakuSearchState::submit),
            pholix_ui::Tap::DanmakuSearchSettings => self.open_danmaku_api_setting(),
            pholix_ui::Tap::DanmakuResult(index) => {
                let selected = self.danmaku_search_page.as_mut().and_then(|page| {
                    if page.select(index) {
                        page.selected().cloned()
                    } else {
                        None
                    }
                });
                selected.is_some_and(|item| self.select_manual_danmaku(&item))
            }
            _ => false,
        }
    }

    fn tap_library(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::Favorites => self.tap_favorites(tap),
            _ => self.tap_history(tap),
        }
    }

    fn tap_history(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::HistoryDelete => self.delete_selected(),
            pholix_ui::Tap::History(index) => {
                self.history_state
                    .as_mut()
                    .is_some_and(|history| history.select(index))
                    && self.activate()
            }
            _ => false,
        }
    }

    fn tap_favorites(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::FavoriteDelete => self.delete_selected(),
            pholix_ui::Tap::Favorite(index) => {
                self.favorites_state
                    .as_mut()
                    .is_some_and(|favorites| favorites.select(index))
                    && self.activate()
            }
            _ => false,
        }
    }

    fn tap_services(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::Settings => self.tap_settings(tap),
            Screen::SubtitleServices => self.tap_subtitle_services(tap),
            Screen::ChatGptAccount => self.tap_chatgpt(tap),
            _ => self.tap_translation(tap),
        }
    }

    fn tap_settings(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Settings(index) => self.settings.select(index) && self.activate(),
            _ => false,
        }
    }

    fn tap_subtitle_services(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::SubtitleService(index) => {
                if let Some(page) = self.subtitle_services.as_mut() {
                    page.select(index);
                }
                self.toggle_subtitle_service()
            }
            _ => false,
        }
    }

    fn tap_translation(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::TranslationService(index) => {
                if let Some(page) = self.translation_services.as_mut() {
                    page.select(index);
                }
                self.activate_translation_service()
            }
            pholix_ui::Tap::TranslationModel(index) => self
                .translation_edit
                .as_mut()
                .is_some_and(|edit| edit.select_model(index)),
            pholix_ui::Tap::TranslationTest => self.test_translation_service(),
            pholix_ui::Tap::TranslationAutoSort => self.start_translation_sort(),
            pholix_ui::Tap::TranslationMoveUp => self.move_translation_service(-1),
            pholix_ui::Tap::TranslationMoveDown => self.move_translation_service(1),
            _ => false,
        }
    }

    fn tap_chatgpt(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::ChatGptProfile(index) => {
                self.chatgpt_page
                    .as_mut()
                    .is_some_and(|page| page.sign_in_profile(index))
                    && self.handle_chatgpt_action()
            }
            pholix_ui::Tap::ChatGptSignIn => {
                self.chatgpt_page
                    .as_mut()
                    .is_some_and(ChatGptAccountState::sign_in_new)
                    && self.handle_chatgpt_action()
            }
            pholix_ui::Tap::ChatGptCancel => {
                self.chatgpt_page
                    .as_mut()
                    .is_some_and(ChatGptAccountState::cancel)
                    && self.handle_chatgpt_action()
            }
            pholix_ui::Tap::ChatGptSignOut => {
                self.chatgpt_page
                    .as_mut()
                    .is_some_and(ChatGptAccountState::sign_out)
                    && self.handle_chatgpt_action()
            }
            pholix_ui::Tap::ChatGptUsage => {
                self.chatgpt_page
                    .as_mut()
                    .is_some_and(ChatGptAccountState::open_usage)
                    && self.handle_chatgpt_action()
            }
            _ => false,
        }
    }

    fn tap_modal(&mut self, tap: pholix_ui::Tap) -> bool {
        match self.screen {
            Screen::Cast => self.tap_cast(tap),
            Screen::Web => self.tap_web(tap),
            _ => self.tap_dialog(tap),
        }
    }

    fn tap_cast(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::Cast(index) => self.cast.select(index) && self.cast_selected(),
            pholix_ui::Tap::CastVolumeDown => self.cast_volume(-10),
            pholix_ui::Tap::CastVolumeUp => self.cast_volume(10),
            pholix_ui::Tap::CastMute => self.cast_mute(),
            pholix_ui::Tap::CastSeekBack => self.cast_seek(-10),
            pholix_ui::Tap::CastSeekForward => self.cast_seek(10),
            pholix_ui::Tap::CastStop => self.cast_stop(),
            _ => false,
        }
    }

    fn tap_dialog(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::DialogField(index) => self.dialog_select(index),
            pholix_ui::Tap::DialogButton(index) => {
                self.dialog_select(
                    self.dialog
                        .as_ref()
                        .map_or(index, |dialog| dialog.fields.len())
                        + index,
                ) && self.dialog_activate()
            }
            _ => false,
        }
    }

    fn tap_web(&mut self, tap: pholix_ui::Tap) -> bool {
        match tap {
            pholix_ui::Tap::WebClose => self.close_web(),
            _ => false,
        }
    }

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
            FallbackStage::Search(rx) => match rx.try_recv() {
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
                    self.error =
                        Some(pholix_ui::t!("player.fallback_search_failed_plain").to_owned());
                    true
                }
            },
            FallbackStage::Detail {
                site,
                episode,
                from_key,
                rx,
            } => match rx.try_recv() {
                Ok(Loaded::Detail { vod, danmaku }) => {
                    if self.screen != Screen::Player || self.history_key != from_key {
                        return false;
                    }
                    self.set_danmaku_sources(danmaku);
                    self.play_fallback_detail(*vod, *site, &episode)
                }
                Ok(Loaded::Failed(_)) => self.next_fallback_source(),
                Ok(_) => self.next_fallback_source(),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.fallback_stage = Some(FallbackStage::Detail {
                        site,
                        episode,
                        from_key,
                        rx,
                    });
                    false
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.next_fallback_source(),
            },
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

    fn play_selected(&mut self) -> bool {
        // 用户手动选集/换线路时，丢弃在途的自动换源结果。
        self.fallback_stage = None;
        let Some(episode) = self
            .detail
            .as_ref()
            .and_then(DetailState::selected_episode)
            .cloned()
        else {
            return false;
        };
        if episode.url.is_empty() {
            return false;
        }
        let flag = self
            .detail
            .as_ref()
            .and_then(DetailState::selected_flag)
            .map_or_else(String::new, |flag| flag.flag.clone());
        let preloaded = self.take_preloaded(&episode.url, &flag);
        self.clear_preload();
        if let Some(old) = self.media.take() {
            old.pause();
        }
        self.error = None;
        self.apply_playback_metadata(None);
        self.player_from_live = false;
        // 自动换源会在这里交接待续位置；手动选集通常为 0。
        self.result_position_ms = std::mem::take(&mut self.fallback_resume_ms);
        self.player_back = Screen::Detail;
        self.screen = Screen::Player;
        self.episode_url.clone_from(&episode.url);
        self.history_key = self
            .current_site
            .as_ref()
            .zip(self.detail.as_ref())
            .map_or_else(String::new, |(site, detail)| {
                pholix_core::browse::history_key(&site.key, &detail.vod().vod_id, 0)
            });
        if let Some(preloaded) = preloaded {
            return self.start_preloaded(preloaded);
        }
        if let Some(site) = self.current_site.clone()
            && site.kind == Some(4)
        {
            self.pending = catalog::player(site, flag, episode.url.clone(), None);
            if self.pending.is_some() {
                return true;
            }
        }
        let header = self
            .current_site
            .as_ref()
            .map_or_else(std::collections::BTreeMap::new, |site| site.header.clone());
        self.start_player(&episode.url, &header, true);
        true
    }

    /// 删除历史或收藏的当前项。
    fn delete_selected(&mut self) -> bool {
        match self.screen {
            Screen::History => {
                let Some(key) = self
                    .history_state
                    .as_mut()
                    .and_then(HistoryState::remove_selected)
                else {
                    return false;
                };
                self.history_db.delete_history(&key);
                true
            }
            Screen::Favorites => {
                let Some(key) = self
                    .favorites_state
                    .as_mut()
                    .and_then(FavoritesState::remove_selected)
                else {
                    return false;
                };
                self.history_db.delete_keep(&key);
                true
            }
            _ => false,
        }
    }

    /// 字幕延迟 ±0.5s；夹在 ±30s，避免误按键后字幕彻底消失。
    fn adjust_subtitle_delay(&mut self, delta: f64) {
        let limit = pholix_subtitle::offset::MAX_OFFSET_MS as f64 / 1000.0;
        self.subtitle_delay = (self.subtitle_delay + delta).clamp(-limit, limit);
        self.subtitle_note.clear();
    }

    /// 当前时间应显示的字幕；关闭字幕时为空。
    fn subtitle_at(&self, time: f64) -> &str {
        if !self.subtitle_on {
            return "";
        }
        pholix_subtitle::active(&self.subtitles, time - self.subtitle_delay).unwrap_or_default()
    }

    /// 记录播放载荷里的字幕轨，并拉取第一条受支持的；失败静默。
    fn load_subtitles(&mut self, subs: &[pholix_core::model::Sub]) {
        self.local_subtitles.clear();
        self.resolved_subtitles.clear();
        self.sub_tracks = subs.to_vec();
        self.sub_index = self
            .sub_tracks
            .iter()
            .position(|sub| track_format(sub).is_some())
            .unwrap_or(0);
        self.fetch_subtitle();
    }

    /// 多条受支持字幕轨时给出「序号/总数」，供播放页按钮显示。
    fn subtitle_track_label(&self) -> Option<String> {
        let supported: Vec<usize> = self
            .sub_tracks
            .iter()
            .enumerate()
            .filter(|(_, sub)| track_format(sub).is_some())
            .map(|(index, _)| index)
            .collect();
        let position = supported
            .iter()
            .position(|index| *index == self.sub_index)?;
        (supported.len() > 1).then(|| {
            pholix_ui::tf!(
                "player.subtitle_track_n",
                ("index", &(position + 1)),
                ("total", &supported.len())
            )
        })
    }

    /// 切到下一条受支持的字幕轨；不足两条时返回 `false`。
    fn cycle_subtitle(&mut self) -> bool {
        let supported: Vec<usize> = self
            .sub_tracks
            .iter()
            .enumerate()
            .filter(|(_, sub)| track_format(sub).is_some())
            .map(|(index, _)| index)
            .collect();
        if supported.len() < 2 {
            return false;
        }
        let next = supported
            .iter()
            .position(|index| *index == self.sub_index)
            .map_or(0, |position| (position + 1) % supported.len());
        self.sub_index = supported[next];
        self.fetch_subtitle();
        true
    }

    /// 选择外部字体（字幕/弹幕）：读取字体文件后注册并落盘。
    fn pick_external_font(&mut self, slot: FontSlot, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: pholix_ui::tf!("font.pick_title", ("slot", &slot.label())),
            ..Default::default()
        }
        .filter(
            pholix_ui::t!("font.dialog_title"),
            &["ttf", "otf", "ttc", "otc"],
        );
        tx.pick_file(options, move |state: &mut Self, result, tx: &mut Tx| {
            let handle = match result {
                Ok(Some(handle)) => handle,
                Ok(None) => return,
                Err(error) => {
                    state.set_error(pholix_ui::tf!("font.err_pick_failed", ("error", &error)));
                    return;
                }
            };
            let name = handle.name().to_owned();
            if !is_font_file(&name) {
                state.set_error(pholix_ui::t!("font.err_unsupported_format"));
                return;
            }
            let bytes = match handle.read_bytes() {
                Ok(bytes) => bytes,
                Err(error) => {
                    state.set_error(pholix_ui::tf!("font.err_read_failed", ("error", &error)));
                    return;
                }
            };
            let dir = subtitle_font_dir();
            state.apply_external_font(slot, tx, &name, &bytes, dir.as_deref());
        });
    }

    /// 校验并注册外部字体：注册到 Rune、复制到 `dir` 并写入偏好。
    fn apply_external_font(
        &mut self,
        slot: FontSlot,
        tx: &mut Tx,
        name: &str,
        bytes: &[u8],
        dir: Option<&std::path::Path>,
    ) -> bool {
        if !is_font_file(name) {
            self.set_error(pholix_ui::t!("font.err_unsupported_format"));
            return false;
        }
        if bytes.is_empty() || bytes.len() > MAX_SUBTITLE_FONT_BYTES {
            self.set_error(pholix_ui::t!("font.err_empty_or_too_large"));
            return false;
        }
        let Some(family) = tx.add_font(bytes.to_vec()).first().cloned() else {
            self.set_error(pholix_ui::t!("font.err_unrecognized"));
            return false;
        };
        let file = subtitle_font_file_name(name);
        if let Err(error) = save_subtitle_font(dir, &file, bytes) {
            self.set_error(pholix_ui::tf!("font.err_save_failed", ("error", &error)));
            return false;
        }
        let mut prefs = self.settings.settings();
        let target = match slot {
            FontSlot::Subtitle => {
                prefs.subtitle_font_file = file.clone();
                &mut self.subtitle_font_family
            }
            FontSlot::Danmaku => {
                prefs.danmaku_font_file = file.clone();
                &mut self.danmaku_font_family
            }
        };
        *target = Some(family);
        self.settings.replace_settings(prefs.clone());
        save_settings(prefs);
        let note = pholix_ui::tf!("font.picked", ("slot", &slot.label()), ("file", &file));
        self.settings.set_note(note.clone());
        self.push_log(note);
        true
    }

    /// 从本地文件载入字幕：解析后作为最后一条轨道，并立即启用。
    fn pick_local_subtitle(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: pholix_ui::t!("subtitle.pick_title").to_owned(),
            ..Default::default()
        }
        .filter(
            pholix_ui::t!("subtitle.filter"),
            &["srt", "vtt", "ass", "ssa"],
        );
        tx.pick_file(options, |state: &mut Self, result, _tx: &mut Tx| {
            let handle = match result {
                Ok(Some(handle)) => handle,
                Ok(None) => return,
                Err(error) => {
                    state.subtitle_note = pholix_ui::tf!("font.err_pick_failed", ("error", &error));
                    return;
                }
            };
            let name = handle.name().to_owned();
            let bytes = match handle.read_bytes() {
                Ok(bytes) => bytes,
                Err(error) => {
                    state.subtitle_note =
                        pholix_ui::tf!("subtitle.err_read_failed", ("error", &error));
                    return;
                }
            };
            match local_subtitle(&name, &bytes) {
                Ok(cues) => state.apply_local_subtitle(name, cues),
                Err(error) => state.subtitle_note = error,
            }
        });
    }

    /// 把当前字幕序列化为 SRT 并经保存对话框写出。
    ///
    /// 桌面/Web 由宿主保存对话框选位置；Android 等无路径对话框平台会提示无法打开。
    fn export_subtitle(&mut self, tx: &mut Tx) {
        if self.subtitles.is_empty() {
            self.subtitle_note = pholix_ui::t!("subtitle.err_nothing_to_export").to_owned();
            return;
        }
        let srt = pholix_subtitle::format_srt(&self.subtitles);
        let options = rune::FileDialogOptions {
            title: pholix_ui::t!("player.export_subtitle").to_owned(),
            file_name: Some(format!("{}.srt", subtitle_export_stem(&self.player_title))),
            ..Default::default()
        }
        .filter(pholix_ui::t!("subtitle.export_filter"), &["srt"]);
        tx.pick_save_file(options, move |state: &mut Self, result, _tx: &mut Tx| {
            let handle = match result {
                Ok(Some(handle)) => handle,
                Ok(None) => return,
                Err(error) => {
                    state.subtitle_note =
                        pholix_ui::tf!("subtitle.err_save_dialog", ("error", &error));
                    return;
                }
            };
            match handle.write_bytes(srt.as_bytes()) {
                Ok(()) => {
                    let note = pholix_ui::tf!("subtitle.exported", ("name", &handle.name()));
                    state.subtitle_note = note.clone();
                    state.push_log(note);
                }
                Err(error) => {
                    state.subtitle_note =
                        pholix_ui::tf!("subtitle.err_export_failed", ("error", &error));
                }
            }
        });
    }

    /// 分享当前播放地址：调起系统分享面板，结果写状态行与日志。
    fn share_playback(&mut self, tx: &mut Tx) {
        if !playable_media_url(&self.episode_url) {
            self.subtitle_note = pholix_ui::t!("subtitle.err_nothing_to_share").to_owned();
            return;
        }
        let title = if self.player_title.is_empty() {
            "Pholix".to_owned()
        } else if self.player_artist.is_empty() || self.player_artist == self.player_title {
            self.player_title.clone()
        } else {
            format!("{} {}", self.player_title, self.player_artist)
        };
        let share = rune::Share::new()
            .title(title)
            .url(self.episode_url.clone());
        tx.share(
            share,
            "player-share",
            |state: &mut Self, result, _tx: &mut Tx| {
                let note = match result {
                    Ok(Some(target)) => {
                        pholix_ui::tf!("subtitle.shared", ("target", &target))
                    }
                    Ok(None) => pholix_ui::t!("subtitle.share_cancelled").to_owned(),
                    Err(error) => pholix_ui::tf!("subtitle.share_failed", ("error", &error)),
                };
                state.subtitle_note = note.clone();
                state.push_log(note);
            },
        );
    }

    /// 把解析好的本地字幕挂到轨道末尾；同名旧轨先移除。
    fn apply_local_subtitle(&mut self, name: String, cues: Vec<pholix_subtitle::Cue>) {
        let url = format!("local:{name}");
        self.sub_tracks.retain(|sub| !sub.url.starts_with("local:"));
        self.sub_tracks.push(pholix_core::model::Sub {
            url: url.clone(),
            name: name.clone(),
            format: String::new(),
            ..Default::default()
        });
        self.sub_index = self.sub_tracks.len() - 1;
        self.local_subtitles.clear();
        self.local_subtitles.insert(url, cues.clone());
        self.subtitles = cues;
        self.cancel_translation_task();
        self.subtitle_pending = None;
        self.subtitle_on = true;
        self.subtitle_delay = 0.0;
        self.subtitle_note = pholix_ui::tf!("subtitle.local_loaded", ("name", &name));
        self.persist_play_prefs();
    }

    /// zip 字幕解压完成：把压缩包轨就地展开成包内每条文本轨并选中第一条。
    ///
    /// 返回是否有界面变化；包内没有可解析字幕时保留压缩包轨并提示。
    fn apply_archive_subtitles(
        &mut self,
        url: &str,
        entries: Vec<pholix_subtitle::archive::Extracted>,
    ) -> bool {
        let Some(index) = self
            .sub_tracks
            .iter()
            .position(|sub| is_zip_track(sub) && sub.url == url)
        else {
            return false;
        };
        let mut tracks = Vec::new();
        let mut prepared: Vec<(String, Vec<pholix_subtitle::Cue>)> = Vec::new();
        for (offset, entry) in entries.into_iter().enumerate() {
            let Ok(cues) = pholix_subtitle::parse(&entry.text, entry.format) else {
                continue;
            };
            if cues.is_empty() {
                continue;
            }
            let track_url = format!("local:{url}#{offset}");
            tracks.push(pholix_core::model::Sub {
                url: track_url.clone(),
                name: entry.name,
                format: format_name(entry.format).to_owned(),
                ..Default::default()
            });
            prepared.push((track_url, cues));
        }
        if tracks.is_empty() {
            self.subtitle_note = pholix_ui::t!("subtitle.archive_empty").to_owned();
            self.cancel_translation_task();
            self.subtitle_pending = None;
            return true;
        }
        let count = tracks.len();
        let first = prepared
            .first()
            .map(|(_, cues)| cues.clone())
            .unwrap_or_default();
        self.local_subtitles.extend(prepared);
        self.sub_tracks.splice(index..=index, tracks);
        self.sub_index = index;
        self.subtitles = first;
        self.cancel_translation_task();
        self.subtitle_pending = None;
        self.subtitle_on = true;
        self.subtitle_delay = 0.0;
        self.subtitle_note = if count > 1 {
            pholix_ui::tf!("subtitle.archive_tracks", ("count", &count))
        } else {
            pholix_ui::tf!(
                "subtitle.track_loaded",
                ("name", &self.sub_tracks[index].name)
            )
        };
        self.persist_play_prefs();
        true
    }

    /// 拉取当前字幕轨；结果由 `poll` 收下。
    fn fetch_subtitle(&mut self) {
        self.subtitles.clear();
        self.cancel_translation_task();
        self.subtitle_pending = None;
        let Some(sub) = self.sub_tracks.get(self.sub_index) else {
            return;
        };
        if sub.url.starts_with("local:") {
            if let Some(cues) = self.local_subtitles.get(&sub.url) {
                self.subtitles = cues.clone();
            }
            return;
        }
        if let Some(file_id) = pholix_subtitle::service::open_subtitles_file_id(&sub.url) {
            if let Some(link) = self.resolved_subtitles.get(&sub.url).cloned() {
                self.fetch_subtitle_text(link, pholix_subtitle::Format::Srt);
            } else {
                let key = self
                    .settings
                    .settings()
                    .subtitle_token(pholix_subtitle::service::Service::OpenSubtitles)
                    .trim()
                    .to_owned();
                let placeholder = sub.url.clone();
                let name = sub.name.clone();
                self.fetch_open_subtitles_subtitle(placeholder, file_id, key, name);
            }
            return;
        }
        if is_zip_track(sub) {
            self.fetch_subtitle_zip(sub.url.clone());
            return;
        }
        let Some(format) = track_format(sub) else {
            return;
        };
        self.fetch_subtitle_text(sub.url.clone(), format);
    }

    /// 每帧采样播放器并发送状态变化/10 秒心跳；401/403 后不再上报。
    fn poll_playback_report(&mut self, now: f64) {
        while let Ok(reply) = self.report_rx.try_recv() {
            if matches!(reply, Ok(401 | 403))
                && let Some(reporter) = self.playback_report.as_mut()
            {
                reporter.deny();
            }
        }
        if self.screen != Screen::Player || self.media.is_none() {
            self.finish_playback_report();
            return;
        }
        if self.playback_report.is_none() {
            let (Some(item), Some(site)) = (self.report_item.clone(), self.report_site.clone())
            else {
                return;
            };
            if !pholix_spider::plain::is_spider(&site) {
                self.report_item = None;
                return;
            }
            self.playback_report = Some(report::Reporter::new(item, now));
        }
        let Some(sample) = self.report_sample() else {
            return;
        };
        let actions = match self.playback_report.as_mut() {
            Some(reporter) => reporter.update(now, &sample),
            None => return,
        };
        for action in actions {
            let Some(payload) = self
                .playback_report
                .as_ref()
                .map(|reporter| reporter.payload(&action))
            else {
                return;
            };
            self.send_playback_report(payload);
        }
    }

    /// 结束当前回报会话并发送 `stop`。
    fn finish_playback_report(&mut self) {
        let Some(mut reporter) = self.playback_report.take() else {
            return;
        };
        if let Some(sample) = self.report_sample()
            && let Some(action) = reporter.finish(&sample)
        {
            self.send_playback_report(reporter.payload(&action));
        }
        self.report_item = None;
        self.report_site = None;
    }

    fn report_sample(&self) -> Option<report::Sample> {
        let clip = self.media.as_ref()?;
        let state = clip.state();
        Some(report::Sample {
            position: clip.time(),
            duration: clip.duration(),
            playing: clip.is_playing(),
            buffering: matches!(state, rune::PlayerState::Loading),
            ended: matches!(state, rune::PlayerState::Ended),
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn send_playback_report(&self, payload: String) {
        let Some(site) = self.report_site.clone() else {
            return;
        };
        catalog::report(site, payload, self.report_tx.clone(), self.wake.0.clone());
    }

    #[cfg(target_arch = "wasm32")]
    fn send_playback_report(&self, _payload: String) {}

    /// 按 URL 去重后追加字幕轨，返回新增条数。
    fn merge_online_subtitles(&mut self, subs: Vec<pholix_core::model::Sub>) -> usize {
        let mut added = 0;
        for sub in subs {
            if sub.url.is_empty() || self.sub_tracks.iter().any(|known| known.url == sub.url) {
                continue;
            }
            self.sub_tracks.push(sub);
            added += 1;
        }
        added
    }

    /// 收下在线字幕：按 URL 去重后追加到字幕轨，并切到第一条新轨道。
    fn accept_online_subtitles(&mut self, subs: Vec<pholix_core::model::Sub>) {
        let added = self.merge_online_subtitles(subs);
        if added == 0 {
            self.subtitle_note = if self.subtitle_more.is_some() {
                pholix_ui::t!("subtitle.no_new_online_next").to_owned()
            } else {
                pholix_ui::t!("subtitle.no_new_online").to_owned()
            };
            return;
        }
        let more = if self.subtitle_more.is_some() {
            pholix_ui::t!("subtitle.next_page_suffix")
        } else {
            ""
        };
        self.subtitle_note =
            pholix_ui::tf!("subtitle.online_added", ("added", &added), ("more", &more));
        self.sub_index = self.sub_tracks.len() - added;
        self.subtitle_on = true;
        self.persist_play_prefs();
        self.fetch_subtitle();
    }

    /// 用当前片名搜索免密字幕站；结果由 `poll` 收下。
    fn search_subtitles(&mut self) {
        if self.subtitle_search.is_some() {
            return;
        }
        let keyword = self.player_title.trim().to_owned();
        if keyword.is_empty() {
            self.subtitle_note = pholix_ui::t!("subtitle.err_no_title").to_owned();
            return;
        }
        self.subtitle_note = pholix_ui::t!("subtitle.searching").to_owned();
        self.subtitle_more = None;
        self.search_subtitles_async(subtitle_query(&keyword, &self.player_episode_label));
    }

    /// 继续拉 SubtitleDB 的下一页；只在首轮结果给出 `next_offset` 后可用。
    fn search_more_subtitles(&mut self) {
        if self.subtitle_search.is_some() {
            return;
        }
        let Some(cursor) = self.subtitle_more.take() else {
            self.subtitle_note = pholix_ui::t!("subtitle.no_more_online").to_owned();
            return;
        };
        let offset = match &cursor {
            SubtitleCursor::SubtitleDb(_, offset) | SubtitleCursor::Assrt(_, offset) => *offset,
        };
        self.subtitle_note = pholix_ui::tf!("subtitle.loading_more", ("offset", &offset));
        self.search_more_subtitles_async(cursor);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn search_more_subtitles_async(&mut self, cursor: SubtitleCursor) {
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.0.clone();
        let assrt_token = self
            .settings
            .settings()
            .subtitle_token(pholix_subtitle::service::Service::Assrt)
            .to_owned();
        std::thread::spawn(move || {
            let outcome = match cursor {
                SubtitleCursor::SubtitleDb(query, offset) => {
                    search_subtitle_db_page(&query, offset).map(|(items, next)| {
                        (
                            items.into_iter().map(sub_from_item).collect(),
                            next.map(|next| SubtitleCursor::SubtitleDb(query, next)),
                        )
                    })
                }
                SubtitleCursor::Assrt(query, offset) => {
                    search_assrt_page(&query, &assrt_token, offset).map(|(items, next)| {
                        (
                            items.into_iter().map(sub_from_item).collect(),
                            next.map(|next| SubtitleCursor::Assrt(query, next)),
                        )
                    })
                }
            };
            let _ = tx.send(outcome);
            if let Some(waker) = waker {
                waker();
            }
        });
        self.subtitle_search = Some(rx);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn search_subtitles_async(&mut self, query: pholix_subtitle::service::Query) {
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.0.clone();
        let settings = self.settings.settings();
        std::thread::spawn(move || {
            let _ = tx.send(fetch_online_subtitles(query, &settings));
            if let Some(waker) = waker {
                waker();
            }
        });
        self.subtitle_search = Some(rx);
    }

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

    #[cfg(not(target_arch = "wasm32"))]
    fn fetch_subtitle_text(&mut self, url: String, format: pholix_subtitle::Format) {
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.0.clone();
        let key = self
            .settings
            .settings()
            .subtitle_token(pholix_subtitle::service::Service::SubSource)
            .to_owned();
        std::thread::spawn(move || {
            let cues = fetch_subtitle_bytes(&url, &key)
                .and_then(|bytes| {
                    pholix_subtitle::parse(&String::from_utf8_lossy(&bytes), format)
                        .map_err(|error| error.to_string())
                })
                .unwrap_or_default();
            let _ = tx.send(SubtitlePayload::Cues(cues));
            if let Some(waker) = waker {
                waker();
            }
        });
        self.subtitle_pending = Some(rx);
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
            })
            .unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(SubtitlePayload::Cues(cues));
        self.subtitle_pending = Some(rx);
    }

    /// 翻译当前字幕轨：目标语言取自设置；结果由 `poll` 追加为本地轨道。
    #[cfg(not(target_arch = "wasm32"))]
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
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.0.clone();
        std::thread::spawn(move || {
            let mut chatgpt = None;
            let payload = match translate_backends(&cues, &language, &backends, &task, &mut chatgpt)
            {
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
            let _ = tx.send(payload);
            if let Some(waker) = waker {
                waker();
            }
        });
        self.subtitle_pending = Some(rx);
        self.subtitle_note = pholix_ui::t!("translate.in_progress").to_owned();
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

    /// 取消正在进行的字幕翻译并清空进度。
    fn cancel_translation_task(&mut self) {
        if let Some(task) = self.translation_task.take() {
            task.cancel.store(true, Ordering::Relaxed);
        }
        self.translation_progress_shown = (0, 0);
    }

    /// 把翻译线程上报的进度写进状态行。
    fn poll_translation_progress(&mut self) -> bool {
        let Some(task) = self.translation_task.as_ref() else {
            return false;
        };
        let (done, total) = task.progress();
        if done == 0 || (done, total) == self.translation_progress_shown {
            return false;
        }
        self.translation_progress_shown = (done, total);
        self.subtitle_note =
            pholix_ui::tf!("translate.progress", ("done", &done), ("total", &total));
        true
    }

    /// 命中翻译缓存时直接返回译文；未命中返回 `None`。
    fn cached_translation(
        &mut self,
        cues: &[pholix_subtitle::Cue],
        language: &str,
        backends: &[TranslationBackend],
    ) -> Option<Vec<pholix_subtitle::Cue>> {
        for backend in backends {
            let key = translation_backend_cache_key(backend, language, cues);
            if let Some((_, cached)) = self
                .translation_cache
                .iter()
                .find(|(cached_key, _)| cached_key == &key)
            {
                return Some(cached.clone());
            }
            if let Some(cached) = read_translation_cache(&key, cues.len()) {
                self.remember_translation_cache(key, &cached);
                return Some(cached);
            }
        }
        None
    }

    /// 记录一条翻译缓存；内存只保留最近几条。
    fn remember_translation_cache(&mut self, key: String, cues: &[pholix_subtitle::Cue]) {
        self.translation_cache.retain(|(cached, _)| cached != &key);
        self.translation_cache.push((key, cues.to_vec()));
        if self.translation_cache.len() > TRANSLATION_CACHE_MEMORY {
            self.translation_cache.remove(0);
        }
    }

    /// 选中 zip 字幕时下载整包，解压全部文本轨交给 `apply_archive_subtitles` 展开。
    #[cfg(not(target_arch = "wasm32"))]
    fn fetch_subtitle_zip(&mut self, url: String) {
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.0.clone();
        let key = self
            .settings
            .settings()
            .subtitle_token(pholix_subtitle::service::Service::SubSource)
            .to_owned();
        std::thread::spawn(move || {
            let entries = fetch_subtitle_bytes(&url, &key)
                .ok()
                .and_then(|bytes| pholix_subtitle::archive::extract_all(&bytes).ok())
                .unwrap_or_default();
            let _ = tx.send(SubtitlePayload::Archive {
                url: url.clone(),
                entries,
            });
            if let Some(waker) = waker {
                waker();
            }
        });
        self.subtitle_pending = Some(rx);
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

    /// OpenSubtitles 占位轨：先用下载接口换链接再取正文；解析结果连同链接交给 `poll` 缓存。
    #[cfg(not(target_arch = "wasm32"))]
    fn fetch_open_subtitles_subtitle(
        &mut self,
        placeholder: String,
        file_id: u64,
        key: String,
        name: String,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = self.wake.0.clone();
        std::thread::spawn(move || {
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
            let _ = tx.send(payload);
            if let Some(waker) = waker {
                waker();
            }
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

    /// 收下一份字幕拉取结果；返回状态是否变化。
    fn apply_subtitle_payload(&mut self, payload: SubtitlePayload) -> bool {
        match payload {
            SubtitlePayload::Cues(cues) => {
                self.subtitles = cues;
                true
            }
            SubtitlePayload::Resolved {
                placeholder,
                link,
                cues,
            } => {
                self.resolved_subtitles.insert(placeholder, link);
                self.subtitles = cues;
                true
            }
            SubtitlePayload::Archive { url, entries } => {
                self.apply_archive_subtitles(&url, entries)
            }
            SubtitlePayload::Translated {
                target,
                cues,
                cache_key,
                chatgpt,
            } => {
                self.translation_task = None;
                self.translation_progress_shown = (0, 0);
                if let Some(account) = chatgpt {
                    self.chatgpt_account = account;
                    save_chatgpt_account(&self.chatgpt_account);
                    self.sync_chatgpt_views();
                }
                if let Some(key) = cache_key {
                    self.remember_translation_cache(key.clone(), &cues);
                    write_translation_cache(&key, &cues);
                }
                self.apply_translated_subtitle(&target, cues)
            }
            SubtitlePayload::Failed(message) => {
                self.translation_task = None;
                self.translation_progress_shown = (0, 0);
                self.subtitle_note = message;
                true
            }
        }
    }

    /// 把译文追加为一条本地字幕轨并选中；保留其它本地轨。
    fn apply_translated_subtitle(&mut self, target: &str, cues: Vec<pholix_subtitle::Cue>) -> bool {
        if cues.is_empty() {
            self.cancel_translation_task();
            self.subtitle_pending = None;
            self.subtitle_note = pholix_ui::t!("translate.err_empty").to_owned();
            return true;
        }
        let name = pholix_ui::tf!("translate.track_name", ("target", &target));
        let url = format!("local:translate-{target}.srt");
        self.sub_tracks.retain(|sub| sub.url != url);
        self.sub_tracks.push(pholix_core::model::Sub {
            url: url.clone(),
            name,
            format: "srt".to_owned(),
            ..Default::default()
        });
        self.sub_index = self.sub_tracks.len() - 1;
        self.local_subtitles.insert(url, cues.clone());
        self.subtitles = cues;
        self.cancel_translation_task();
        self.subtitle_pending = None;
        self.subtitle_on = true;
        self.subtitle_delay = 0.0;
        self.subtitle_note = pholix_ui::tf!("translate.done", ("target", &target));
        self.persist_play_prefs();
        true
    }

    /// 开网页解析：只在没有 type 1 服务、且配置里有 jxs 解析站时走到这里。
    fn start_web_parse(&mut self, jxs: &str, source: &str, play: &VodResult) {
        self.close_web_parse();
        match crate::webparse::WebParse::start(jxs, source) {
            Ok(job) => {
                self.web_parse = Some(job);
                self.web_parse_header = play.header.clone();
                self.apply_play_metadata(play);
            }
            Err(error) => {
                self.push_log(pholix_ui::tf!("log.error", ("message", &error.to_string())));
                self.set_error(pholix_ui::tf!(
                    "player.parse_unavailable",
                    ("reason", &error.to_string())
                ));
            }
        }
    }

    /// 每帧取一次网页解析结果：命中播放地址起播，超时关掉并提示。
    fn poll_web_parse(&mut self) -> bool {
        let Some(job) = self.web_parse.as_mut() else {
            return false;
        };
        if let Some(url) = job.poll() {
            let header = std::mem::take(&mut self.web_parse_header);
            self.push_log(pholix_ui::tf!("log.web_parse_hit", ("url", &url)));
            self.close_web_parse();
            self.start_player(&url, &header, false);
            return true;
        }
        if job.expired() {
            self.close_web_parse();
            self.set_error(pholix_ui::t!("player.parse_timeout"));
            return true;
        }
        false
    }

    /// 关掉网页解析（用户返回、超时或已拿到结果）。
    fn close_web_parse(&mut self) {
        if let Some(mut job) = self.web_parse.take() {
            job.close();
        }
        self.web_parse_header.clear();
    }

    /// 创建播放器；`headers` 只在非空时挂到每个媒体请求。
    fn start_player(
        &mut self,
        source: &str,
        header: &std::collections::BTreeMap<String, String>,
        preloadable: bool,
    ) {
        let (source, external) = resolve_play_source(source);
        if let Some(url) = external {
            self.pending_external_play = Some(url);
            return;
        }
        let Some(source) = source else {
            return;
        };
        let source = source.as_str();
        let clip = new_clip(source, header);
        self.start_player_clip(source, clip, header);
        self.begin_preload_watch(preloadable);
    }

    /// 接管已有播放器（预取命中或新建）；起播位置与偏好在这里统一应用。
    fn start_player_clip(
        &mut self,
        source: &str,
        clip: Player,
        header: &std::collections::BTreeMap<String, String>,
    ) {
        self.playback_failed = false;
        self.subtitle_note.clear();
        self.subtitle_more = None;
        self.subtitle_delay = 0.0;
        self.media_headers.clone_from(header);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.media_key = new_media_key();
        }
        if let Some(old) = self.media.take() {
            old.pause();
        }
        clip.set_muted(false);
        clip.set_volume(f32::from(self.settings.volume()) / 100.0);
        clip.set_looping(self.repeat_one);
        clip.play();
        self.skip_opening = pholix_playback::skip::TIME_UNSET;
        self.skip_ending = pholix_playback::skip::TIME_UNSET;
        self.history_scale = None;
        if self.detail.is_none() {
            self.rev_sort = false;
            self.rev_play = false;
        }
        let mut start = self.result_position_ms.max(0);
        let mut rate = if self.player_from_live {
            self.play_rate
        } else {
            self.settings.settings().speed
        };
        if !self.player_from_live
            && let Some(record) = self.history_db.load(&self.history_key)
        {
            if let Some(saved) = history_rate(record.speed) {
                rate = saved;
            }
            self.history_scale = history_scale(record.scale);
            self.rev_play = record.rev_play;
            self.skip_opening = record.opening;
            self.skip_ending = record.ending;
            let resume =
                pholix_playback::history::resume_ms(&record, &self.episode_url).unwrap_or(0);
            start = pholix_playback::skip::start_position_with_result(
                &self.skip_segments,
                record.opening,
                resume,
                start,
            );
        }
        self.play_rate = rate;
        clip.set_rate(rate);
        if start > 0 {
            clip.seek(start as f64 / 1000.0);
        }
        self.result_position_ms = 0;
        if !self.player_from_live {
            self.load_danmaku(source);
            self.start_danmaku_search();
        }
        self.media = Some(clip);
        self.error = None;
    }

    /// 清空预取：递增代次让在途结果失效，并释放已解码的播放器。
    fn clear_preload(&mut self) {
        self.preload_epoch = self.preload_epoch.wrapping_add(1);
        self.preloader.clear();
        self.preload_target = None;
        self.preload_job = None;
    }

    /// 下一集（线路名 + 地址）；直播、解析路径、末集与已选中地址不预取。
    fn next_preload_episode(&self) -> Option<(String, String)> {
        let detail = self.detail.as_ref()?;
        if self.player_from_live {
            return None;
        }
        let flag = detail.selected_flag()?.flag.clone();
        let current = detail.selected_episode()?;
        let next = detail.adjacent_episode(!self.rev_play)?;
        if next.url.is_empty()
            || next.url == current.url
            || next.selected
            || pholix_playback::SourceUrl::is_resolved(&next.url)
        {
            return None;
        }
        Some((next.url.clone(), flag))
    }

    /// 起播后开始 15 秒计时；`preloadable=false` 表示解析路径不能预取。
    fn begin_preload_watch(&mut self, preloadable: bool) {
        self.clear_preload();
        if !preloadable
            || self.player_from_live
            || !self.settings.settings().preload_next
            || self.next_preload_episode().is_none()
        {
            return;
        }
        self.preloader.update(false);
    }

    /// 播放进度推进；累计满 15 秒时触发一次预取。
    fn preload_tick(&mut self, now: f64, playing: bool) -> bool {
        if !self.preloader.is_waiting() {
            return false;
        }
        if !self.settings.settings().preload_next {
            self.clear_preload();
            return false;
        }
        let now_ms = (now * 1000.0) as i64;
        if !self.preloader.on_time_changed(playing, now_ms) {
            return false;
        }
        self.start_preload_next();
        true
    }

    /// 解析并预解码下一集：type 4 先请求 `playerContent`，其余直接建播放器。
    fn start_preload_next(&mut self) {
        let Some((episode_url, flag)) = self.next_preload_episode() else {
            self.preloader.clear();
            return;
        };
        let Some(site) = self.current_site.clone() else {
            self.preloader.clear();
            return;
        };
        if site.kind == Some(4) {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let Some(rx) =
                    catalog::player(site, flag.clone(), episode_url.clone(), self.wake.0.clone())
                else {
                    self.preloader.clear();
                    return;
                };
                self.preload_job = Some(PreloadJob {
                    epoch: self.preload_epoch,
                    episode_url,
                    flag,
                    rx,
                });
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = (flag, episode_url);
                self.preloader.clear();
            }
            return;
        }
        let clip = new_clip(&episode_url, &site.header);
        clip.preload();
        self.preload_target = Some(PreloadedVod {
            source: episode_url.clone(),
            episode_url,
            flag,
            header: site.header,
            result: None,
            clip,
        });
    }

    /// 收取 type 4 预取请求；代次不符或连接断开时丢弃。
    fn poll_preload_job(&mut self) -> bool {
        let Some(job) = self.preload_job.take() else {
            return false;
        };
        match job.rx.try_recv() {
            Ok(Loaded::Play(play)) => {
                self.accept_preload(*play, job.epoch, &job.episode_url, &job.flag);
                true
            }
            Ok(_) => {
                if job.epoch == self.preload_epoch {
                    self.clear_preload();
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.preload_job = Some(job);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                if job.epoch == self.preload_epoch {
                    self.clear_preload();
                }
                true
            }
        }
    }

    /// type 4 的预取结果：拒绝需要二次解析/空地址的载荷。
    fn accept_preload(&mut self, play: VodResult, epoch: u64, episode_url: &str, flag: &str) {
        if epoch != self.preload_epoch
            || self.screen != Screen::Player
            || !self.settings.settings().preload_next
        {
            return;
        }
        let Some((expected_url, expected_flag)) = self.next_preload_episode() else {
            self.clear_preload();
            return;
        };
        if expected_url != episode_url
            || expected_flag != flag
            || play.parse == Some(1)
            || !play.msg.is_empty()
        {
            self.clear_preload();
            return;
        }
        let Some(url) = play.url.as_ref() else {
            self.clear_preload();
            return;
        };
        let index = usize::try_from(url.position).unwrap_or_default();
        let source = url
            .values
            .get(index)
            .or_else(|| url.values.first())
            .map(|value| value.v.clone())
            .unwrap_or_default();
        if source.is_empty() {
            self.clear_preload();
            return;
        }
        let clip = new_clip(&source, &play.header);
        clip.preload();
        self.preload_target = Some(PreloadedVod {
            episode_url: episode_url.to_owned(),
            flag: flag.to_owned(),
            source,
            header: play.header.clone(),
            result: Some(Box::new(play)),
            clip,
        });
    }

    /// 取走与目标剧集/线路匹配且未失败的预取。
    fn take_preloaded(&mut self, episode_url: &str, flag: &str) -> Option<PreloadedVod> {
        let target = self.preload_target.take()?;
        accepts_preload(&target, episode_url, flag).then_some(target)
    }

    /// 接管预取播放器；type 4 载荷里的字幕/弹幕/跳过一并应用。
    fn start_preloaded(&mut self, preloaded: PreloadedVod) -> bool {
        if let Some(play) = preloaded.result.as_deref() {
            self.apply_play_metadata(play);
        }
        self.start_player_clip(&preloaded.source, preloaded.clip, &preloaded.header);
        self.begin_preload_watch(true);
        true
    }

    /// Refresh film/episode names from the current detail and optional payload.
    fn apply_playback_metadata(&mut self, result: Option<&VodResult>) {
        let Some((title, artist, episode_label, artwork)) =
            self.detail.as_ref().and_then(|detail| {
                let episode = detail.selected_episode()?;
                let metadata = pholix_playback::metadata::MediaMetadata::from_vod(
                    detail.vod(),
                    detail.selected_flag(),
                    episode,
                    result,
                );
                Some((
                    if metadata.title.is_empty() {
                        episode.name.clone()
                    } else {
                        metadata.title
                    },
                    metadata.artist,
                    metadata.episode_label,
                    metadata.artwork,
                ))
            })
        else {
            return;
        };
        self.player_title = title;
        self.player_artist = artist;
        self.player_episode_label = episode_label;
        self.player_artwork = artwork;
    }

    /// 播放载荷里与当前会话有关的字段。
    fn apply_play_metadata(&mut self, play: &VodResult) {
        self.push_log(pholix_ui::tf!("log.play", ("title", &self.player_title)));
        self.finish_playback_report();
        self.report_item = play.playback_report.clone();
        self.report_site = self.current_site.clone();
        self.load_subtitles(&play.subs);
        self.skip_segments = play
            .skip_segments
            .iter()
            .filter_map(pholix_playback::skip::Segment::from_model)
            .collect();
        self.set_danmaku_sources(play.danmaku.clone());
        self.rebuild_danmaku_tracks();
        self.result_position_ms = play.position.unwrap_or(0).max(0);
        self.apply_playback_metadata(Some(play));
    }

    /// 起播时拉弹幕；优先用插件下发的弹幕源，其次按播放地址识别平台。
    fn load_danmaku(&mut self, source: &str) {
        self.danmaku.clear();
        self.danmaku_lanes.clear();
        self.danmaku_pending = None;
        self.danmaku_stream = None;
        self.danmaku_fallback = source.to_owned();
        let target = self
            .danmaku_tracks
            .get(self.danmaku_index)
            .cloned()
            .unwrap_or_else(|| danmaku_target(&self.danmaku_sources, source).to_owned());
        #[cfg(not(target_arch = "wasm32"))]
        if target.starts_with("spider://") {
            self.danmaku_stream = catalog::live_danmaku(&target, self.wake.0.clone());
            return;
        }
        self.danmaku_pending = catalog::danmaku(target, self.wake.0.clone());
    }

    /// 记录插件下发的弹幕源；关闭「加载弹幕」时忽略（TV `Result.getDanmaku`）。
    fn set_danmaku_sources(&mut self, sources: Vec<Danmaku>) {
        if self.settings.settings().danmaku_load {
            self.danmaku_sources = sources;
        } else {
            self.danmaku_sources.clear();
        }
    }

    /// 按 `danmaku_sources` 顺序重建可识别的弹幕轨，并选中第一条。
    fn rebuild_danmaku_tracks(&mut self) {
        self.danmaku_tracks = self
            .danmaku_sources
            .iter()
            .map(|item| item.url.clone())
            .filter(|url| is_danmaku_source(url))
            .collect();
        self.danmaku_index = 0;
    }

    /// 有效弹幕库地址：设置页填写优先，其次配置里的 `danmaku`。
    fn effective_danmaku_api(&self) -> String {
        let prefs = self.settings.settings();
        pholix_danmaku::search::effective_api_url(&prefs.danmaku_api_url, &self.config_danmaku)
    }

    /// 起播时自动搜索弹幕库（TV `VodPlaybackMedia.searchDanmaku`）。
    fn start_danmaku_search(&mut self) {
        self.danmaku_search = None;
        self.danmaku_search_key = None;
        if self.player_from_live {
            return;
        }
        let prefs = self.settings.settings();
        if !prefs.danmaku_load || !prefs.danmaku_auto {
            return;
        }
        if self.current_site.as_ref().and_then(|site| site.danmaku) == Some(0) {
            return;
        }
        let api_url = self.effective_danmaku_api();
        if api_url.is_empty() || self.player_title.is_empty() {
            return;
        }
        let episode = self
            .detail
            .as_ref()
            .and_then(DetailState::selected_episode)
            .map(|episode| episode.name.clone())
            .unwrap_or_default();
        let (name, episode) = danmaku_search_terms(&self.player_title, &episode);
        let key = (self.history_key.clone(), self.episode_url.clone());
        let Some(rx) = catalog::search_danmaku(api_url, name, episode, self.wake.0.clone()) else {
            return;
        };
        self.danmaku_search_key = Some(key);
        self.danmaku_search = Some(rx);
    }

    /// 收下弹幕库搜索结果：只取首条可识别源；插件源优先时追加而不切换。
    fn apply_danmaku_search(
        &mut self,
        result: Result<Vec<pholix_danmaku::search::ApiItem>, String>,
    ) {
        let Some((history_key, episode_url)) = self.danmaku_search_key.take() else {
            return;
        };
        if self.screen != Screen::Player
            || self.player_from_live
            || self.history_key != history_key
            || self.episode_url != episode_url
        {
            return;
        }
        let Ok(items) = result else {
            return;
        };
        let Some(item) = items
            .into_iter()
            .find(|item| !item.is_empty() && is_danmaku_source(item.url.trim()))
        else {
            return;
        };
        let source = Danmaku {
            name: item.name.trim().to_owned(),
            url: item.url.trim().to_owned(),
        };
        if self.settings.settings().danmaku_spider_first && !self.danmaku_sources.is_empty() {
            if !self
                .danmaku_sources
                .iter()
                .any(|existing| existing.url == source.url)
            {
                self.danmaku_sources.push(source);
                self.rebuild_danmaku_tracks();
            }
            return;
        }
        self.danmaku_sources
            .retain(|existing| existing.url != source.url);
        self.danmaku_sources.insert(0, source);
        self.rebuild_danmaku_tracks();
        let fallback = self.danmaku_fallback.clone();
        self.load_danmaku(&fallback);
    }

    /// 打开播放页的手动弹幕搜索（TV `DanmakuSearchDialog`）；直播与无媒体时不开。
    fn open_danmaku_search(&mut self) -> bool {
        if self.screen != Screen::Player || self.player_from_live || self.media.is_none() {
            return false;
        }
        self.text_edit = None;
        self.danmaku_manual = None;
        self.danmaku_search_page = Some(DanmakuSearchState::new(
            &self.player_title,
            &self.player_artist,
        ));
        self.screen = Screen::DanmakuSearch;
        true
    }

    /// 执行弹幕搜索页交回的动作；返回状态是否变化。
    fn handle_danmaku_search_action(&mut self, action: DanmakuSearchAction) -> bool {
        match action {
            DanmakuSearchAction::Search { keyword, episode } => {
                self.start_manual_danmaku_search(&keyword, &episode)
            }
            DanmakuSearchAction::Select(item) => self.select_manual_danmaku(&item),
            DanmakuSearchAction::Settings => self.open_danmaku_api_setting(),
        }
    }

    /// 弹幕库地址设置：复用设置页的单行文本编辑，保存后回到弹幕搜索页。
    fn open_danmaku_api_setting(&mut self) -> bool {
        self.text_edit = Some(TextSettingState::danmaku_api_url(
            &self.settings.settings().danmaku_api_url,
        ));
        true
    }

    /// 发起手动弹幕库搜索：无地址时先打开地址设置，与 TV `DanmakuSearchDialog.search` 一致。
    fn start_manual_danmaku_search(&mut self, keyword: &str, episode: &str) -> bool {
        let keyword = keyword.trim();
        if keyword.is_empty() {
            if let Some(page) = self.danmaku_search_page.as_mut() {
                page.set_note(pholix_ui::t!("danmaku_search.keyword_required"));
            }
            return true;
        }
        let api_url = self.effective_danmaku_api();
        if api_url.is_empty() {
            if let Some(page) = self.danmaku_search_page.as_mut() {
                page.set_note(pholix_ui::t!("danmaku_search.err_no_api"));
            }
            return self.open_danmaku_api_setting();
        }
        let (name, episode) = danmaku_search_terms(keyword, episode.trim());
        let Some(rx) = catalog::search_danmaku(api_url, name, episode, self.wake.0.clone()) else {
            if let Some(page) = self.danmaku_search_page.as_mut() {
                page.set_note(pholix_ui::t!("danmaku_search.err_start"));
            }
            return true;
        };
        self.danmaku_manual = Some(rx);
        if let Some(page) = self.danmaku_search_page.as_mut() {
            page.begin_search();
        }
        true
    }

    /// 手动选中一条弹幕库结果：取消自动搜索，放到首位并切换过去（TV `setDanmaku`）。
    fn select_manual_danmaku(&mut self, item: &pholix_danmaku::search::ApiItem) -> bool {
        let url = item.url.trim();
        if url.is_empty() || !is_danmaku_source(url) {
            if let Some(page) = self.danmaku_search_page.as_mut() {
                page.set_note(pholix_ui::t!("danmaku_search.err_unsupported"));
            }
            return true;
        }
        self.danmaku_search = None;
        self.danmaku_search_key = None;
        self.danmaku_manual = None;
        let source = Danmaku {
            name: item.label().to_owned(),
            url: url.to_owned(),
        };
        self.danmaku_sources
            .retain(|existing| existing.url != source.url);
        self.danmaku_sources.insert(0, source);
        self.rebuild_danmaku_tracks();
        let fallback = self.danmaku_fallback.clone();
        self.load_danmaku(&fallback);
        self.danmaku_search_page = None;
        self.text_edit = None;
        self.screen = Screen::Player;
        true
    }

    /// 多条插件弹幕源时给出「序号/总数」，供播放页按钮显示。
    fn danmaku_track_label(&self) -> Option<String> {
        (self.danmaku_tracks.len() > 1).then(|| {
            pholix_ui::tf!(
                "player.danmaku_track_n",
                ("index", &(self.danmaku_index + 1)),
                ("total", &self.danmaku_tracks.len())
            )
        })
    }

    /// 切到下一个插件弹幕源；不足两个时返回 `false`。
    fn cycle_danmaku(&mut self) -> bool {
        if self.danmaku_tracks.len() < 2 {
            return false;
        }
        self.danmaku_index = (self.danmaku_index + 1) % self.danmaku_tracks.len();
        let source = self.danmaku_fallback.clone();
        self.load_danmaku(&source);
        true
    }

    /// 每两秒落一次历史；片尾把进度归零，下次从头播放。
    fn save_history(&mut self, time: f64, duration: Option<f64>, ended: bool, now: f64) {
        if self.player_from_live
            || self.history_key.is_empty()
            || self.settings.settings().incognito
            || now - self.history_at < 2.0
        {
            return;
        }
        self.history_at = now;
        let Some(detail) = self.detail.as_ref() else {
            return;
        };
        let vod = detail.vod();
        let position = if ended { 0 } else { (time * 1000.0) as i64 };
        let duration = duration.map_or(0, |value| (value * 1000.0) as i64);
        let mut record = self.history_db.load(&self.history_key).unwrap_or_default();
        if record.key.is_empty() {
            record.opening = pholix_playback::skip::TIME_UNSET;
            record.ending = pholix_playback::skip::TIME_UNSET;
        }
        record.key.clone_from(&self.history_key);
        record.vod_pic = Some(vod.vod_pic.clone());
        record.vod_name = Some(vod.vod_name.clone());
        record.vod_flag = detail.selected_flag().map(|flag| flag.flag.clone());
        record.vod_remarks = Some(vod.vod_remarks.clone());
        record.episode_url = Some(self.episode_url.clone());
        record.create_time = now_millis();
        record.position = position;
        record.duration = duration;
        self.merge_history(&mut record);
        self.history_db.save(&record);
    }

    /// 保存前合并同名历史（TV `History.merge`）：同名且时长差不超过 10 分钟的
    /// 旧记录把片头/片尾让给新记录后删除。
    fn merge_history(&mut self, record: &mut pholix_store::model::HistoryRecord) {
        let Some(name) = record.vod_name.as_deref() else {
            return;
        };
        let items = self.history_db.named(name);
        let merged = pholix_playback::history::merge_same_name(record, &items);
        if let Some(opening) = merged.opening {
            record.opening = opening;
        }
        if let Some(ending) = merged.ending {
            record.ending = ending;
        }
        for key in &merged.delete_keys {
            self.history_db.delete_history(key);
        }
    }

    /// 当前播放是否可写历史：只在点播播放页且有历史键时。
    fn can_record_history(&self) -> bool {
        self.screen == Screen::Player && !self.player_from_live && !self.history_key.is_empty()
    }

    /// 读改写当前历史记录；无痕模式只改内存，新记录补齐剧集信息。
    fn persist_history(&mut self, update: impl FnOnce(&mut pholix_store::model::HistoryRecord)) {
        if !self.can_record_history() || self.settings.settings().incognito {
            return;
        }
        let mut record = self.history_db.load(&self.history_key).unwrap_or_default();
        if record.key.is_empty() {
            record.opening = pholix_playback::skip::TIME_UNSET;
            record.ending = pholix_playback::skip::TIME_UNSET;
            if let Some(detail) = self.detail.as_ref() {
                let vod = detail.vod();
                record.vod_pic = Some(vod.vod_pic.clone());
                record.vod_name = Some(vod.vod_name.clone());
                record.vod_flag = detail.selected_flag().map(|flag| flag.flag.clone());
                record.vod_remarks = Some(vod.vod_remarks.clone());
                record.episode_url = Some(self.episode_url.clone());
            }
        }
        record.key.clone_from(&self.history_key);
        update(&mut record);
        self.history_db.save(&record);
    }

    /// 把当前片头/片尾写回历史。
    fn persist_skip_values(&mut self) {
        let (opening, ending) = (self.skip_opening, self.skip_ending);
        self.persist_history(|record| {
            record.opening = opening;
            record.ending = ending;
        });
    }

    /// 当前画面比例：历史手写值优先，否则用设置页默认。
    fn scale_mode(&self) -> u8 {
        self.history_scale
            .unwrap_or_else(|| self.settings.scale_mode())
    }

    /// 切换画面比例：点播有历史时写回该条历史，否则改全局默认。
    fn cycle_scale(&mut self) -> bool {
        let next = (self.scale_mode() + 1) % 3;
        self.set_scale(next);
        true
    }

    /// 写入画面比例（TV `VideoActivity.setScale`）。
    fn set_scale(&mut self, mode: u8) -> bool {
        let mode = mode.min(2);
        if self.can_record_history() {
            self.history_scale = Some(mode);
            self.persist_history(|record| record.scale = i32::from(mode));
        } else {
            self.history_scale = None;
            self.settings.set_scale_mode(mode);
            save_settings(self.settings.settings());
        }
        true
    }

    /// 把当前倍速写回历史（TV `VodPlaybackController.setSpeed`）。
    fn record_speed(&mut self, rate: f32) {
        if self.can_record_history() {
            self.persist_history(|record| record.speed = rate);
        }
    }

    /// 把当前播放位置设为片头（TV `onOpening`）。
    fn mark_opening(&mut self) -> bool {
        let Some((position, duration)) = self.media.as_ref().map(|clip| {
            (
                (clip.time() * 1000.0) as i64,
                (clip.duration().unwrap_or_default() * 1000.0) as i64,
            )
        }) else {
            return false;
        };
        self.set_opening(position, duration)
    }

    /// 校验并写入片头手写值；超出 TV 限制时提示并拒绝。
    fn set_opening(&mut self, position_ms: i64, duration_ms: i64) -> bool {
        if !self.can_record_history() {
            return false;
        }
        if !pholix_playback::skip::can_set_opening(position_ms, duration_ms) {
            self.subtitle_note = pholix_ui::t!("player.err_opening_position").to_owned();
            return false;
        }
        self.skip_opening = position_ms;
        self.persist_skip_values();
        let note = pholix_ui::tf!(
            "player.opening_set",
            ("time", &clock(position_ms as f64 / 1000.0))
        );
        self.push_log(note.clone());
        self.subtitle_note = note;
        true
    }

    /// 把当前播放位置到片尾的时长设为片尾（TV `onEnding`）。
    fn mark_ending(&mut self) -> bool {
        let Some((position, duration)) = self.media.as_ref().map(|clip| {
            (
                (clip.time() * 1000.0) as i64,
                (clip.duration().unwrap_or_default() * 1000.0) as i64,
            )
        }) else {
            return false;
        };
        self.set_ending(position, duration)
    }

    /// 校验并写入片尾手写值（存距片尾的毫秒数）。
    fn set_ending(&mut self, position_ms: i64, duration_ms: i64) -> bool {
        if !self.can_record_history() {
            return false;
        }
        if !pholix_playback::skip::can_set_ending(position_ms, duration_ms) {
            self.subtitle_note = pholix_ui::t!("player.err_ending_position").to_owned();
            return false;
        }
        let ending = duration_ms - position_ms;
        self.skip_ending = ending;
        self.persist_skip_values();
        let note = pholix_ui::tf!(
            "player.ending_set",
            ("time", &clock(ending as f64 / 1000.0))
        );
        self.push_log(note.clone());
        self.subtitle_note = note;
        true
    }

    /// 片头恢复自动跳过（TV `onOpeningReset`）。
    fn reset_opening(&mut self) -> bool {
        if !self.can_record_history() {
            return false;
        }
        self.skip_opening = pholix_playback::skip::AUTO_SKIP;
        self.persist_skip_values();
        self.push_log(pholix_ui::t!("player.opening_reset_done").to_owned());
        self.subtitle_note = pholix_ui::t!("player.opening_reset_done").to_owned();
        true
    }

    /// 片尾恢复自动跳过（TV `onEndingReset`）。
    fn reset_ending(&mut self) -> bool {
        if !self.can_record_history() {
            return false;
        }
        self.skip_ending = pholix_playback::skip::AUTO_SKIP;
        self.persist_skip_values();
        self.push_log(pholix_ui::t!("player.ending_reset_done").to_owned());
        self.subtitle_note = pholix_ui::t!("player.ending_reset_done").to_owned();
        true
    }

    /// 播放页切上/下一集并留在播放页；没有对应剧集时不动。
    fn step_episode(&mut self, next: bool) -> bool {
        if self.player_from_live {
            let forward = if self.settings.settings().live_invert {
                !next
            } else {
                next
            };
            return self.switch_live_channel(forward);
        }
        let forward = if self.rev_play { !next } else { next };
        let Some(detail) = self.detail.as_mut() else {
            return false;
        };
        if !detail.move_episode(forward) {
            return false;
        }
        self.play_selected()
    }

    /// 选集倒序开关（TV `onRevSort`）：立即反转当前详情剧集并写回历史。
    fn toggle_rev_sort(&mut self) -> bool {
        if self.player_from_live || self.screen != Screen::Player {
            return false;
        }
        let Some(detail) = self.detail.as_mut() else {
            return false;
        };
        self.rev_sort = !self.rev_sort;
        detail.reverse_episodes();
        let rev = self.rev_sort;
        self.persist_history(|record| record.rev_sort = rev);
        self.subtitle_note = if rev {
            pholix_ui::t!("player.episodes_sorted_desc")
        } else {
            pholix_ui::t!("player.episodes_sorted_asc")
        }
        .to_owned();
        true
    }

    /// 倒序播放开关（TV `onRevPlay`）：后续下一集/预取方向反转并写回历史。
    fn toggle_rev_play(&mut self) -> bool {
        if self.player_from_live || self.screen != Screen::Player {
            return false;
        }
        if self.detail.is_none() {
            return false;
        }
        self.rev_play = !self.rev_play;
        let rev = self.rev_play;
        self.persist_history(|record| record.rev_play = rev);
        self.subtitle_note = if rev {
            pholix_ui::t!("player.play_desc_on")
        } else {
            pholix_ui::t!("player.play_asc_on")
        }
        .to_owned();
        true
    }

    /// 直播换台（TV `moveChannel`）：组内移动；边界按设置跨组或组内环绕。
    fn switch_live_channel(&mut self, forward: bool) -> bool {
        let across = self.settings.settings().live_across;
        let Some(live) = self.live.as_mut() else {
            return false;
        };
        if !live.step_channel(forward, across) {
            return false;
        }
        let Some(channel) = live.selected_channel().cloned() else {
            return false;
        };
        self.start_channel_fresh(channel)
    }

    /// 当前直播频道切到下/上一条线路（TV `switchLine`），循环并提示线路序号。
    fn cycle_live_line(&mut self, next: bool) -> bool {
        if self.screen != Screen::Player || !self.player_from_live {
            return false;
        }
        let Some(channel) = self
            .live
            .as_ref()
            .and_then(LiveState::selected_channel)
            .cloned()
        else {
            return false;
        };
        let len = channel.urls.len();
        if len < 2 {
            return false;
        }
        let step = if next { 1 } else { len - 1 };
        self.live_line = (self.live_line + step) % len;
        let line = self.live_line;
        if !self.start_channel(channel) {
            return false;
        }
        self.subtitle_note =
            pholix_ui::tf!("player.live_line", ("index", &(line + 1)), ("total", &len));
        true
    }

    /// 直播播放失败后换到下一线路（TV `fallbackAfterError`，不循环；已到最后一条返回 `false`）。
    fn next_live_line(&mut self) -> bool {
        let Some(channel) = self
            .live
            .as_ref()
            .and_then(LiveState::selected_channel)
            .cloned()
        else {
            return false;
        };
        let len = channel.urls.len();
        if self.live_line + 1 >= len {
            return false;
        }
        self.live_line += 1;
        let line = self.live_line;
        if !self.start_channel(channel) {
            return false;
        }
        self.subtitle_note =
            pholix_ui::tf!("player.live_line", ("index", &(line + 1)), ("total", &len));
        true
    }

    /// 倍速步进，限制在 0.25x–4x。
    fn change_rate(&mut self, delta: f32) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        let rate = (clip.rate() + delta).clamp(0.25, 4.0);
        clip.set_rate(rate);
        self.play_rate = rate;
        self.settings.set_speed(rate);
        self.record_speed(rate);
        self.persist_play_prefs();
        true
    }

    /// 调音量并落盘；返回是否已开始播放。
    fn adjust_player_volume(&mut self, delta: f32) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        clip.set_volume((clip.volume() + delta).clamp(0.0, 1.0));
        self.persist_volume();
        true
    }

    fn persist_volume(&mut self) {
        let Some(clip) = self.media.as_ref() else {
            return;
        };
        self.settings
            .set_volume((clip.volume() * 100.0).round() as u8);
        save_settings(self.settings.settings());
    }

    /// 把播放页的开关写回偏好文件（倍速由 `change_rate`/遥控命令单独落盘）。
    fn persist_play_prefs(&mut self) {
        self.settings.set_playing(self.danmaku_on, self.subtitle_on);
        save_settings(self.settings.settings());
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

    /// 按偏好起停 DLNA 接收端；启动失败时把开关回写为关闭。
    #[cfg(not(target_arch = "wasm32"))]
    fn sync_cast_receive(&mut self) -> bool {
        let enabled = self.settings.settings().cast_receive;
        if !enabled {
            return self.dlna_receive.take().is_some();
        }
        if self.dlna_receive.is_some() {
            return false;
        }
        let renderer = Arc::new(Mutex::new(pholix_dlna::renderer::Renderer::default()));
        let ip = pholix_dlna::host::local_ipv4();
        let bind = std::net::SocketAddr::from(([0, 0, 0, 0], 0));
        let uuid = self.ensure_device_uuid();
        match pholix_dlna::host::start(Arc::clone(&renderer), "Pholix", &uuid, ip, bind) {
            Ok(host) => {
                self.error = None;
                self.dlna_receive = Some(DlnaReceive {
                    host,
                    uri: String::new(),
                });
                true
            }
            Err(error) => {
                self.settings.set_cast_receive(false);
                save_settings(self.settings.settings());
                self.set_error(pholix_ui::tf!(
                    "cast.receive_start_failed",
                    ("error", &error)
                ));
                true
            }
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

    /// 遥控端发起的带载荷动作：直接起播或带关键词进搜索页。
    #[cfg(not(target_arch = "wasm32"))]
    fn apply_remote_action(&mut self, action: pholix_remote::Action) -> bool {
        match action {
            // 截图需要 `Tx::capture_frame`，在 `poll_remote` 里先行分派。
            pholix_remote::Action::Screenshot(_) => false,
            pholix_remote::Action::Push(url) => {
                self.push_log(pholix_ui::tf!("log.remote_push", ("url", &url)));
                self.play_external(&url, pholix_ui::t!("app.push_title"));
                true
            }
            pholix_remote::Action::Search(word) => {
                self.search = Some(SearchState::with_keyword(&word));
                self.screen = Screen::Search;
                self.handle_search_action(SearchAction::Start(word))
            }
            pholix_remote::Action::Danmaku(payload) => self.inject_danmaku(&payload),
            pholix_remote::Action::Refresh(refresh) => self.apply_refresh(refresh),
            pholix_remote::Action::Setting { name, text } => {
                let Some(keys) = self.keys.as_mut() else {
                    return false;
                };
                if !keys.apply_setting(&name, &text) {
                    return false;
                }
                self.push_log(pholix_ui::tf!("log.remote_set_key", ("name", &name)));
                true
            }
            pholix_remote::Action::File(path) => self.apply_remote_file(&path),
            pholix_remote::Action::Cast { history, device } => self.apply_cast(&history, &device),
            pholix_remote::Action::Sync {
                kind,
                force,
                targets,
            } => self.apply_sync(kind, force, &targets),
            pholix_remote::Action::SyncSend {
                kind,
                force,
                device,
            } => self.send_sync(kind, force, &device),
        }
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

    /// 开关单集循环；同步到当前播放器，下一集起播沿用该状态。
    #[cfg(not(target_arch = "wasm32"))]
    fn set_repeat_one(&mut self, on: bool) -> bool {
        if self.repeat_one == on {
            return false;
        }
        self.repeat_one = on;
        if let Some(clip) = self.media.as_ref() {
            clip.set_looping(on);
        }
        true
    }

    /// 把遥控端发来的弹幕立即插入当前播放时间；没有播放器或不在播放页时忽略。
    #[cfg(not(target_arch = "wasm32"))]
    fn inject_danmaku(&mut self, payload: &str) -> bool {
        if self.screen != Screen::Player {
            return false;
        }
        let Some(now) = self.media.as_ref().map(Player::time) else {
            return false;
        };
        let Some(entry) = pholix_danmaku::parse_inline(payload) else {
            return false;
        };
        self.push_log(pholix_ui::tf!("log.remote_danmaku", ("text", &entry.text)));
        insert_inline_danmaku(&mut self.danmaku, entry, now);
        self.danmaku_lanes =
            danmaku_lane_plan(&self.danmaku, f64::from(self.settings.danmaku_seconds()));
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

    /// 把 DLNA 控制命令应用到本地播放器，并把实际进度回填给控制点。
    #[cfg(not(target_arch = "wasm32"))]
    fn pump_cast_receive(&mut self) -> bool {
        let Some(receive) = self.dlna_receive.as_ref() else {
            return false;
        };
        let renderer = receive.host.renderer();
        let snapshot = read_cast_snapshot(&renderer);
        let previous_uri = receive.uri.clone();
        let mut dirty = self.apply_cast_uri(&snapshot.uri, &previous_uri);
        if !snapshot.uri.is_empty() && self.media.is_some() {
            dirty |= self.mirror_cast_transport(&renderer, &snapshot);
        }
        if let Some(receive) = self.dlna_receive.as_ref() {
            receive.host.notify_events();
        }
        dirty
    }

    /// 远端换了片源：空地址即停止，否则按地址起播。
    fn apply_cast_uri(&mut self, uri: &str, previous_uri: &str) -> bool {
        if uri == previous_uri {
            return false;
        }
        if let Some(receive) = self.dlna_receive.as_mut() {
            receive.uri = uri.to_owned();
        }
        if uri.is_empty() {
            if let Some(clip) = self.media.as_ref() {
                clip.pause();
            }
        } else {
            self.play_external(uri, pholix_ui::t!("app.dlna_title"));
        }
        true
    }

    /// 本机播放器跟随远端：播放态、进度、音量与总时长双向同步。
    fn mirror_cast_transport(
        &mut self,
        renderer: &std::sync::Arc<std::sync::Mutex<pholix_dlna::renderer::Renderer>>,
        snapshot: &CastSnapshot,
    ) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        let mut dirty = false;
        dirty |= mirror_play_state(clip, snapshot.transport);
        if snapshot.position.abs_diff(clip.time().max(0.0) as u64) > 2 {
            clip.seek(snapshot.position as f64);
            dirty = true;
        }
        if (clip.volume() - f32::from(snapshot.volume) / 100.0).abs() > f32::EPSILON {
            clip.set_volume(f32::from(snapshot.volume) / 100.0);
            dirty = true;
        }
        if clip.muted() != snapshot.muted {
            clip.set_muted(snapshot.muted);
            dirty = true;
        }
        let actual = clip.time();
        let mut renderer = renderer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        renderer.set_duration(
            snapshot
                .duration
                .max(clip.duration().map_or(0, |value| value as u64)),
        );
        renderer.set_position(actual.max(0.0) as u64);
        let local_volume = (clip.volume() * 100.0).round().clamp(0.0, 100.0) as u8;
        if renderer.volume() != local_volume {
            let _ = renderer.apply(&pholix_dlna::renderer::Command::SetVolume(local_volume));
        }
        if renderer.muted() != clip.muted() {
            let _ = renderer.apply(&pholix_dlna::renderer::Command::SetMute(clip.muted()));
        }
        let next = cast_transport_state(clip, snapshot.transport);
        if renderer.transport() != next {
            let _ = renderer.apply(&cast_transport_command(next));
        }
        dirty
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

    fn open_settings(&mut self) -> bool {
        self.screen = Screen::Settings;
        self.text_edit = None;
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

    /// 配置地址页按 Enter 保存：写偏好并立即重载配置。
    /// 汇总 type 3 站点与磁盘缓存，打开插件管理页。
    fn open_plugins(&mut self) {
        self.text_edit = None;
        let entries: Vec<PluginEntry> = self
            .home
            .sites()
            .iter()
            .filter(|site| site.kind == Some(3))
            .map(|site| {
                let cache = catalog::plugin_cache(&site.api);
                PluginEntry {
                    name: if site.name.is_empty() {
                        site.key.clone()
                    } else {
                        site.name.clone()
                    },
                    key: site.key.clone(),
                    api: site.api.clone(),
                    cached: cache.cached,
                    fresh: cache.fresh,
                    size: cache.size,
                }
            })
            .collect();
        self.plugins = Some(PluginsState::new(entries, catalog::plugin_crashes(4)));
    }

    /// 清理选中插件的源码缓存；下次进入站点会重新下载。
    fn clear_selected_plugin(&mut self) -> bool {
        let Some(api) = self
            .plugins
            .as_ref()
            .and_then(PluginsState::selected)
            .map(|entry| entry.api.clone())
        else {
            return false;
        };
        let removed = catalog::clear_plugin(&api);
        if let Some(plugins) = self.plugins.as_mut() {
            plugins.mark_cleared();
            if !removed {
                plugins.set_note(pholix_ui::t!("plugins.no_cache"));
            }
        }
        true
    }

    fn poll_text_edit(&mut self) -> bool {
        let Some(edit) = self.text_edit.as_ref() else {
            return false;
        };
        if !edit.saved() {
            return false;
        }
        let kind = edit.kind();
        let value = edit.value();
        self.text_edit = None;
        match kind {
            TextSettingKind::ConfigUrl => {
                self.settings.set_config_url(value);
                save_settings(self.settings.settings());
                self.reload_config()
            }
            TextSettingKind::UserAgent => {
                self.settings.set_user_agent(value.clone());
                save_settings(self.settings.settings());
                apply_user_agent(&value);
                self.settings.set_note(if value.is_empty() {
                    pholix_ui::t!("settings.ua_reset")
                } else {
                    pholix_ui::t!("settings.ua_saved")
                });
                true
            }
            TextSettingKind::DanmakuApiUrl => {
                self.settings.set_danmaku_api_url(value.clone());
                save_settings(self.settings.settings());
                if self.screen == Screen::DanmakuSearch {
                    let (keyword, episode) = self.danmaku_search_page.as_ref().map_or_else(
                        || (String::new(), String::new()),
                        |page| (page.keyword(), page.episode()),
                    );
                    if !self.effective_danmaku_api().is_empty() && !keyword.is_empty() {
                        self.start_manual_danmaku_search(&keyword, &episode);
                    } else if let Some(page) = self.danmaku_search_page.as_mut() {
                        page.set_note(if value.is_empty() {
                            pholix_ui::t!("settings.danmaku_api_reset")
                        } else {
                            pholix_ui::t!("settings.danmaku_api_saved")
                        });
                    }
                    return true;
                }
                self.settings.set_note(if value.is_empty() {
                    pholix_ui::t!("settings.danmaku_api_reset")
                } else {
                    pholix_ui::t!("settings.danmaku_api_saved")
                });
                true
            }
        }
    }

    /// 执行设置页动作；返回状态是否变化。
    /// 切换当前字幕站开关并立即落盘。
    fn toggle_subtitle_service(&mut self) -> bool {
        let Some(page) = self.subtitle_services.as_mut() else {
            return false;
        };
        if !page.toggle_selected() {
            return false;
        }
        let settings = page.settings();
        self.settings.replace_settings(settings.clone());
        save_settings(settings);
        true
    }

    /// 把翻译服务列表页的开关变化写回设置并落盘。
    fn sync_translation_services_settings(&mut self) -> bool {
        let Some(page) = self.translation_services.as_ref() else {
            return false;
        };
        let settings = page.settings();
        self.settings.replace_settings(settings.clone());
        save_settings(settings);
        true
    }

    /// 把当前选中的翻译服务上移/下移一位并保存优先级。
    fn move_translation_service(&mut self, delta: isize) -> bool {
        let Some(page) = self.translation_services.as_mut() else {
            return false;
        };
        if !page.move_selected(delta) {
            return false;
        }
        self.sync_translation_services_settings()
    }

    /// Enter：切换免配置服务，或打开需配置服务的编辑页。
    fn activate_translation_service(&mut self) -> bool {
        let Some(page) = self.translation_services.as_mut() else {
            return false;
        };
        if !page.activate() {
            return false;
        }
        let Some(action) = page.take_action() else {
            return false;
        };
        match action {
            TranslationServicesAction::Changed => self.sync_translation_services_settings(),
            TranslationServicesAction::Edit(service) => {
                self.open_translation_edit(service);
                true
            }
            TranslationServicesAction::ChatGpt => {
                self.open_chatgpt_account();
                true
            }
        }
    }

    /// 打开翻译服务编辑页；有模型的服务先展示缓存列表，过期时后台刷新。
    fn open_translation_edit(&mut self, service: pholix_subtitle::translate::Service) {
        let setting = self.settings.settings().translation_setting(service);
        self.translation_edit = Some(TranslationServiceEditState::new(service, &setting));
        if service.has_model() {
            let config = self
                .settings
                .settings()
                .translation_config(service)
                .with_resolved_model();
            self.start_translation_models(config);
        }
        self.screen = Screen::TranslationServiceEdit;
    }

    /// 打开 ChatGPT 账号页。
    fn open_chatgpt_account(&mut self) {
        let mut page = ChatGptAccountState::new();
        page.set_account(
            chatgpt_active_label(&self.chatgpt_account),
            chatgpt_profile_pairs(&self.chatgpt_account),
        );
        self.chatgpt_page = Some(page);
        self.screen = Screen::ChatGptAccount;
    }

    /// 把账号状态同步到账号页与翻译服务列表页。
    fn sync_chatgpt_views(&mut self) {
        let active = chatgpt_active_label(&self.chatgpt_account);
        let profiles = chatgpt_profile_pairs(&self.chatgpt_account);
        if let Some(page) = self.chatgpt_page.as_mut() {
            page.set_account(active.clone(), profiles);
        }
        if let Some(page) = self.translation_services.as_mut() {
            page.set_chatgpt_account(active);
        }
    }

    /// Enter：账号页按状态触发登录/取消/退出。
    fn activate_chatgpt_account(&mut self) -> bool {
        let Some(page) = self.chatgpt_page.as_mut() else {
            return false;
        };
        let triggered = if page.signing_in() {
            page.cancel()
        } else if page.active().is_some() {
            page.sign_out()
        } else {
            page.sign_in_new()
        };
        triggered && self.handle_chatgpt_action()
    }

    /// 消费账号页动作：登录、取消、退出或打开用量页面。
    fn handle_chatgpt_action(&mut self) -> bool {
        let Some(action) = self
            .chatgpt_page
            .as_mut()
            .and_then(ChatGptAccountState::take_action)
        else {
            return false;
        };
        match action {
            ChatGptAccountAction::SignIn(client_id) => self.start_chatgpt_sign_in(client_id),
            ChatGptAccountAction::Cancel => self.cancel_chatgpt_sign_in(),
            ChatGptAccountAction::SignOut => self.start_chatgpt_sign_out(),
            ChatGptAccountAction::Usage => {
                self.pending_external_url =
                    Some(pholix_subtitle::translate::chatgpt::USAGE_URL.to_owned());
                true
            }
        }
    }

    /// 开始 ChatGPT 登录：原生端起本地回调监听并在浏览器打开授权页。
    fn start_chatgpt_sign_in(&mut self, client_id: Option<String>) -> bool {
        if self.chatgpt_page.is_none()
            || self
                .chatgpt_page
                .as_ref()
                .is_some_and(|page| page.signing_in() || page.signing_out())
        {
            return false;
        }
        let consent = match self.chatgpt_account.begin(client_id.as_deref()) {
            Ok(consent) => consent,
            Err(error) => {
                if let Some(page) = self.chatgpt_page.as_mut() {
                    page.set_note(error.to_string());
                }
                return true;
            }
        };
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (client_id, consent);
            if let Some(page) = self.chatgpt_page.as_mut() {
                page.set_note(pholix_ui::t!("chatgpt.sign_in_unsupported").to_owned());
            }
            true
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if cfg!(test) {
                if let Some(page) = self.chatgpt_page.as_mut() {
                    page.set_note(pholix_ui::t!("chatgpt.test_skip").to_owned());
                }
                return true;
            }
            if let Some(page) = self.chatgpt_page.as_mut() {
                page.set_signing_in(true);
                page.set_note(pholix_ui::t!("chatgpt.browser_opened").to_owned());
            }
            let (tx, rx) = mpsc::channel();
            self.chatgpt_rx = Some(rx);
            self.chatgpt_cancel = Some(spawn_chatgpt_sign_in(
                self.chatgpt_account.clone(),
                client_id,
                consent,
                tx,
            ));
            true
        }
    }

    /// 取消正在进行的登录。
    fn cancel_chatgpt_sign_in(&mut self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(cancel) = self.chatgpt_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.chatgpt_rx = None;
        if let Some(page) = self.chatgpt_page.as_mut() {
            page.set_signing_in(false);
            page.set_note(pholix_ui::t!("chatgpt.cancelled").to_owned());
        }
        true
    }

    /// 退出当前账号：本地立即清除令牌，原生端后台吊销刷新令牌。
    fn start_chatgpt_sign_out(&mut self) -> bool {
        let Some((client_id, _)) = self.chatgpt_account.active() else {
            return false;
        };
        let client_id = client_id.to_owned();
        let refresh = match self.chatgpt_account.sign_out(&client_id) {
            Ok(refresh) => refresh,
            Err(error) => {
                if let Some(page) = self.chatgpt_page.as_mut() {
                    page.set_note(error.to_string());
                }
                return true;
            }
        };
        save_chatgpt_account(&self.chatgpt_account);
        self.sync_chatgpt_views();
        if self
            .chatgpt_page
            .as_ref()
            .is_some_and(|page| page.signing_in() || page.signing_out())
        {
            return true;
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (client_id, refresh);
            if let Some(page) = self.chatgpt_page.as_mut() {
                page.set_note(pholix_ui::t!("chatgpt.signed_out").to_owned());
            }
            true
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if cfg!(test) {
                if let Some(page) = self.chatgpt_page.as_mut() {
                    page.set_note(pholix_ui::t!("chatgpt.signed_out").to_owned());
                }
                return true;
            }
            if let Some(page) = self.chatgpt_page.as_mut() {
                page.set_signing_out(true);
                page.set_note(pholix_ui::t!("chatgpt.signing_out").to_owned());
            }
            let (tx, rx) = mpsc::channel();
            self.chatgpt_rx = Some(rx);
            std::thread::spawn(move || {
                let revoked = revoke_chatgpt_token(&client_id, &refresh);
                let _ = tx.send(ChatGptEvent::Revoked(revoked));
            });
            true
        }
    }

    /// 处理 ChatGPT 账号线程事件：打开浏览器、登录结果与退出吊销结果。
    fn poll_chatgpt(&mut self, tx: &mut Tx) -> bool {
        let mut dirty = self.poll_pending_external_url(tx);
        loop {
            let next = self.chatgpt_rx.as_ref().map(Receiver::try_recv);
            let Some(next) = next else {
                break;
            };
            match next {
                Ok(event) => {
                    dirty |= self.apply_chatgpt_event(event, tx);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.chatgpt_rx = None;
                    dirty = true;
                    break;
                }
            }
        }
        dirty
    }

    /// 待打开的外部地址（登录成功后的跳转）。
    fn poll_pending_external_url(&mut self, tx: &mut Tx) -> bool {
        let Some(url) = self.pending_external_url.take() else {
            return false;
        };
        if let Err(error) = tx.open_url(&url)
            && let Some(page) = self.chatgpt_page.as_mut()
        {
            page.set_note(pholix_ui::tf!("app.open_browser_failed", ("error", &error)));
        }
        true
    }

    /// 一条账号事件：可能带着新登录信息，也可能是撤销结果。
    fn apply_chatgpt_event(&mut self, event: ChatGptEvent, tx: &mut Tx) -> bool {
        match event {
            ChatGptEvent::Url(url) => {
                if let Err(error) = tx.open_url(&url) {
                    self.cancel_chatgpt_sign_in();
                    if let Some(page) = self.chatgpt_page.as_mut() {
                        page.set_note(pholix_ui::tf!("app.open_browser_failed", ("error", &error)));
                    }
                }
                true
            }
            ChatGptEvent::Done { account, result } => {
                self.finish_chatgpt_sign_in(account, result);
                true
            }
            ChatGptEvent::Revoked(revoked) => {
                self.finish_chatgpt_revoke(revoked);
                true
            }
        }
    }

    /// 登录结束：落盘账号、刷新各视图并给出结果提示。
    fn finish_chatgpt_sign_in(
        &mut self,
        account: pholix_subtitle::translate::chatgpt::AccountState,
        result: Result<(), String>,
    ) {
        self.chatgpt_rx = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.chatgpt_cancel = None;
        }
        self.chatgpt_account = account;
        save_chatgpt_account(&self.chatgpt_account);
        self.sync_chatgpt_views();
        let label = chatgpt_active_label(&self.chatgpt_account);
        if let Some(page) = self.chatgpt_page.as_mut() {
            page.set_signing_in(false);
            page.set_note(match result {
                Ok(()) => pholix_ui::tf!(
                    "chatgpt.signed_in",
                    ("account", &label.unwrap_or_else(|| "ChatGPT".to_owned()))
                ),
                Err(message) => message,
            });
        }
    }

    /// 撤销结束：按是否真的撤销成功给出提示。
    fn finish_chatgpt_revoke(&mut self, revoked: bool) {
        self.chatgpt_rx = None;
        if let Some(page) = self.chatgpt_page.as_mut() {
            page.set_signing_out(false);
            page.set_note(
                if revoked {
                    pholix_ui::t!("chatgpt.signed_out")
                } else {
                    pholix_ui::t!("chatgpt.signed_out_revoke_failed")
                }
                .to_owned(),
            );
        }
    }

    /// 取模型目录快照：先查内存缓存（按指纹），再查原生磁盘（按服务最近一次成功结果）。
    fn model_snapshot(
        &self,
        service: pholix_subtitle::translate::Service,
        source: &str,
    ) -> ModelSnapshot {
        if let Some((_, snapshot)) = self
            .translation_models_cache
            .iter()
            .find(|(key, _)| key == source)
        {
            return snapshot.clone();
        }
        load_model_snapshot(service, source).unwrap_or_default()
    }

    /// 记入模型目录内存缓存，超出容量时丢弃最旧的条目。
    fn remember_model_snapshot(&mut self, source: String, snapshot: ModelSnapshot) {
        self.translation_models_cache
            .retain(|(key, _)| key != &source);
        self.translation_models_cache.push((source, snapshot));
        if self.translation_models_cache.len() > MODEL_CATALOG_CAPACITY {
            let excess = self.translation_models_cache.len() - MODEL_CATALOG_CAPACITY;
            self.translation_models_cache.drain(..excess);
        }
    }

    /// 先展示缓存的模型列表；缓存过期（成功 24h / 失败 15min）时后台拉取，
    /// 同一指纹已在拉取时直接复用。
    fn start_translation_models(&mut self, config: pholix_subtitle::translate::Config) {
        use pholix_subtitle::translate::models;

        let Some(url) = models::models_url(&config) else {
            return;
        };
        let source = models::fingerprint(&config, &url);
        let snapshot = self.model_snapshot(config.service, &source);
        if let Some(edit) = self.translation_edit.as_mut() {
            edit.set_models(snapshot.models.clone());
        }
        if models::is_fresh(snapshot.checked_ms, snapshot.failed, now_millis()) {
            return;
        }
        if self.translation_models_rx.is_some()
            && self.translation_models_source.as_ref() == Some(&(config.service, source.clone()))
        {
            if let Some(edit) = self.translation_edit.as_mut() {
                edit.set_models_loading(true);
            }
            return;
        }
        if cfg!(test) {
            return;
        }
        if let Some(edit) = self.translation_edit.as_mut() {
            edit.set_models_loading(true);
        }
        self.translation_models_rx = None;
        let (tx, rx) = mpsc::channel();
        self.translation_models_source = Some((config.service, source));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let waker = self.wake.0.clone();
            std::thread::spawn(move || {
                let result = fetch_translation_models(&config);
                let _ = tx.send(result);
                if let Some(waker) = waker {
                    waker();
                }
            });
        }
        #[cfg(target_arch = "wasm32")]
        {
            let result = fetch_translation_models(&config);
            let _ = tx.send(result);
        }
        self.translation_models_rx = Some(rx);
    }

    /// 对全部可用翻译服务并发测速，完成后按耗时重排优先级。
    fn start_translation_sort(&mut self) -> bool {
        let Some(page) = self.translation_services.as_ref() else {
            return false;
        };
        if page.sorting() {
            return false;
        }
        let settings = self.settings.settings();
        let ready: Vec<_> = settings
            .translation_service_order()
            .into_iter()
            .filter(|service| settings.translation_service_ready(*service))
            .map(|service| {
                (
                    service,
                    settings.translation_config(service).with_resolved_model(),
                )
            })
            .collect();
        if ready.is_empty() {
            if let Some(page) = self.translation_services.as_mut() {
                page.set_note(pholix_ui::t!("translate.no_probe_services"));
            }
            return true;
        }
        #[cfg(target_arch = "wasm32")]
        {
            if cfg!(test) {
                return true;
            }
            if let Some(page) = self.translation_services.as_mut() {
                page.set_note(String::new());
            }
            let language = subtitle_translate_language(&self.settings.settings());
            let sample = translation_probe_sample(&language).to_owned();
            let mut timings = Vec::with_capacity(ready.len());
            for (service, config) in ready {
                let start = wasm_now_ms();
                let ok = probe_translation(&config, &sample, &language).is_ok();
                let elapsed = (wasm_now_ms() - start).max(0.0);
                let elapsed = if elapsed.is_finite() {
                    elapsed.ceil() as u64
                } else {
                    0
                };
                timings.push((service, if ok { elapsed.max(1) } else { 0 }));
            }
            self.finish_translation_sort_with(timings);
            true
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(page) = self.translation_services.as_mut() else {
                return false;
            };
            page.set_sorting(true);
            page.set_note(String::new());
            if cfg!(test) {
                return true;
            }
            let language = subtitle_translate_language(&self.settings.settings());
            let sample = translation_probe_sample(&language).to_owned();
            let pending = ready.len();
            let (tx, rx) = mpsc::channel();
            let waker = self.wake.0.clone();
            for (service, config) in ready {
                let tx = tx.clone();
                let waker = waker.clone();
                let sample = sample.clone();
                let language = language.clone();
                std::thread::spawn(move || {
                    let start = std::time::Instant::now();
                    let ok = probe_translation(&config, &sample, &language).is_ok();
                    let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
                    let _ = tx.send((service, if ok { elapsed.max(1) } else { 0 }));
                    if let Some(waker) = waker {
                        waker();
                    }
                });
            }
            self.translation_sort_pending = pending;
            self.translation_sort_timings.clear();
            self.translation_sort_rx = Some(rx);
            true
        }
    }

    /// 收集测速结果；全部返回后按耗时重排并写回设置。
    fn poll_translation_sort(&mut self) -> bool {
        let mut dirty = false;
        if let Some(rx) = self.translation_sort_rx.as_ref() {
            loop {
                match rx.try_recv() {
                    Ok((service, elapsed)) => {
                        self.translation_sort_timings.push((service, elapsed));
                        self.translation_sort_pending =
                            self.translation_sort_pending.saturating_sub(1);
                        dirty = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.translation_sort_pending = 0;
                        dirty = true;
                        break;
                    }
                }
            }
            if self.translation_sort_pending == 0 {
                self.translation_sort_rx = None;
                self.finish_translation_sort();
                dirty = true;
            }
        }
        dirty
    }

    fn finish_translation_sort(&mut self) {
        let timings = std::mem::take(&mut self.translation_sort_timings);
        self.finish_translation_sort_with(timings);
    }

    fn finish_translation_sort_with(
        &mut self,
        timings: Vec<(pholix_subtitle::translate::Service, u64)>,
    ) {
        let mut settings = self.settings.settings();
        let applied = settings.apply_translation_probe_order(&timings);
        self.settings.replace_settings(settings.clone());
        if applied {
            save_settings(settings.clone());
        }
        if let Some(page) = self.translation_services.as_mut() {
            page.replace_settings(settings);
            page.set_sorting(false);
            page.set_note(if applied {
                pholix_ui::t!("translate.sorted_by_probe")
            } else {
                pholix_ui::t!("translate.sort_failed")
            });
        }
    }

    /// 测试当前编辑页的翻译配置；配置不完整时编辑页直接显示原因。
    fn test_translation_service(&mut self) -> bool {
        let Some(edit) = self.translation_edit.as_mut() else {
            return false;
        };
        let Some(config) = edit.start_test() else {
            return true;
        };
        let language = subtitle_translate_language(&self.settings.settings());
        let sample = translation_probe_sample(&language).to_owned();
        #[cfg(not(target_arch = "wasm32"))]
        {
            if cfg!(test) {
                return true;
            }
            let (tx, rx) = mpsc::channel();
            let waker = self.wake.0.clone();
            std::thread::spawn(move || {
                let result = probe_translation(&config, &sample, &language);
                let _ = tx.send(result);
                if let Some(waker) = waker {
                    waker();
                }
            });
            self.translation_probe_rx = Some(rx);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let result = probe_translation(&config, &sample, &language);
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(result);
            self.translation_probe_rx = Some(rx);
        }
        true
    }

    /// 翻译测试结果到达后写回编辑页。
    fn poll_translation_probe(&mut self) -> bool {
        let Some(rx) = self.translation_probe_rx.as_ref() else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(pholix_ui::t!("translate.test_interrupted").to_owned())
            }
        };
        self.translation_probe_rx = None;
        if let Some(edit) = self.translation_edit.as_mut() {
            edit.finish_test(result);
            return true;
        }
        false
    }

    /// 模型列表到达后记入缓存并填入编辑页；编辑页已关闭时只缓存。
    fn poll_translation_models(&mut self) -> bool {
        let Some(rx) = self.translation_models_rx.as_ref() else {
            return false;
        };
        match rx.try_recv() {
            Ok(result) => {
                self.translation_models_rx = None;
                let Some((service, source)) = self.translation_models_source.take() else {
                    return false;
                };
                let checked_ms = now_millis();
                let previous = self.model_snapshot(service, &source);
                let (snapshot, models) = match result {
                    Ok(models) => {
                        save_model_snapshot(service, &source, &models, checked_ms);
                        (
                            ModelSnapshot {
                                models: models.clone(),
                                checked_ms,
                                failed: false,
                            },
                            Some(models),
                        )
                    }
                    Err(_) => (
                        ModelSnapshot {
                            models: previous.models.clone(),
                            checked_ms,
                            failed: true,
                        },
                        None,
                    ),
                };
                let changed = snapshot.models != previous.models;
                self.remember_model_snapshot(source, snapshot);
                let Some(edit) = self.translation_edit.as_mut() else {
                    return false;
                };
                if edit.service() != service {
                    return false;
                }
                if changed && let Some(models) = models {
                    edit.set_models(models);
                } else {
                    edit.set_models_loading(false);
                }
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.translation_models_rx = None;
                self.translation_models_source = None;
                if let Some(edit) = self.translation_edit.as_mut() {
                    edit.set_models_loading(false);
                }
                true
            }
        }
    }

    /// 翻译服务编辑页保存后回到列表页并刷新状态。
    fn poll_translation_edit(&mut self) -> bool {
        let Some(edit) = self.translation_edit.as_ref() else {
            return false;
        };
        if !edit.saved() {
            return false;
        }
        let service = edit.service();
        let endpoint = edit.endpoint();
        let key = edit.key();
        let model = edit.model();
        self.translation_edit = None;
        self.translation_models_rx = None;
        self.translation_models_source = None;
        self.translation_probe_rx = None;
        let mut settings = self.settings.settings();
        settings.save_translation_setting(service, &endpoint, &key, &model);
        let ready = settings.translation_service_ready(service);
        self.settings.replace_settings(settings.clone());
        save_settings(settings.clone());
        if let Some(page) = self.translation_services.as_mut() {
            page.replace_settings(settings);
        }
        self.settings.set_note(pholix_ui::tf!(
            "settings.translation_saved",
            (
                "service",
                &pholix_feature_settings::translation_service_label(service)
            ),
            (
                "status",
                &if ready {
                    pholix_ui::t!("settings.translation_service_available")
                } else {
                    pholix_ui::t!("settings.translation_service_incomplete")
                }
            )
        ));
        self.screen = Screen::TranslationServices;
        true
    }

    /// 检查软件更新；`manual` 为真时立刻进入更新页展示检查结果。
    fn check_update(&mut self, manual: bool) -> bool {
        if matches!(
            self.update.stage,
            UpdateStage::Checking | UpdateStage::Downloading
        ) {
            return false;
        }
        self.update.manual = manual;
        self.update.dismissed = false;
        self.update.stage = UpdateStage::Checking;
        self.update.release = None;
        self.update.path = None;
        self.update.cancel = None;
        self.update.progress = (0, 0);
        self.update.note.clear();
        if manual {
            self.update_back = self.screen;
            self.screen = Screen::Update;
        }
        let repo = update_repo();
        let asset = update_asset();
        let version = env!("CARGO_PKG_VERSION").to_owned();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = mpsc::channel();
            self.update.rx = Some(rx);
            let wake = self.wake.0.clone();
            std::thread::spawn(move || {
                let result =
                    pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
                        .map_err(|error| error.to_string())
                        .and_then(|client| {
                            pholix_platform::update::check_releases(
                                &client, &repo, &version, &asset, true,
                            )
                        });
                let _ = tx.send(UpdateEvent::Checked(result));
                if let Some(wake) = wake {
                    wake();
                }
            });
            true
        }
        #[cfg(target_arch = "wasm32")]
        {
            let result =
                pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
                    .map_err(|error| error.to_string())
                    .and_then(|client| {
                        pholix_platform::update::check_releases(
                            &client, &repo, &version, &asset, true,
                        )
                    });
            self.apply_update_event(UpdateEvent::Checked(result))
        }
    }

    /// 应用更新线程事件；返回状态是否变化。
    fn apply_update_event(&mut self, event: UpdateEvent) -> bool {
        match event {
            UpdateEvent::Checked(Ok(Some(release))) => {
                self.update.release = Some(release);
                self.update.stage = UpdateStage::Available;
                self.update.note.clear();
                if !self.update.dismissed {
                    self.open_update_page_view();
                }
                true
            }
            UpdateEvent::Checked(Ok(None)) => {
                self.update.stage = UpdateStage::UpToDate;
                self.update.note.clear();
                let manual = self.update.manual;
                if manual {
                    self.open_update_page_view();
                }
                manual
            }
            UpdateEvent::Checked(Err(error)) => {
                self.update.stage = UpdateStage::Failed;
                self.update.note = pholix_ui::tf!("update.check_failed", ("error", &error));
                if self.update.manual {
                    self.open_update_page_view();
                } else {
                    let note = self.update.note.clone();
                    self.push_log(note);
                }
                true
            }
            #[cfg(not(target_arch = "wasm32"))]
            UpdateEvent::Progress(done, total) => {
                if self.update.stage != UpdateStage::Downloading {
                    return false;
                }
                self.update.progress = (done, total);
                true
            }
            UpdateEvent::Downloaded(Ok(path)) => {
                self.update.path = Some(path);
                self.update.stage = UpdateStage::Ready;
                self.update.cancel = None;
                self.announce_update_ready();
                true
            }
            UpdateEvent::Downloaded(Err(error)) => {
                self.update.stage = UpdateStage::Failed;
                self.update.cancel = None;
                self.update.note = pholix_ui::tf!("update.download_failed", ("error", &error));
                true
            }
        }
    }

    /// 需要让用户看到更新页时切过去，并记住返回的页面。
    fn open_update_page_view(&mut self) {
        if self.screen == Screen::Update {
            return;
        }
        self.update_back = self.screen;
        self.screen = Screen::Update;
    }

    /// 下载完成后：进度补满并弹系统通知。
    fn announce_update_ready(&mut self) {
        let Some(release) = self.update.release.as_ref() else {
            return;
        };
        self.update.progress = (release.package.size, release.package.size);
        if !pholix_platform::update::notifications_available() {
            return;
        }
        pholix_platform::update::notify_update(
            pholix_ui::t!("update.notify_title"),
            &pholix_ui::tf!("update.notify_body", ("version", &release.package.version)),
        );
    }

    /// 收下更新线程事件；返回状态是否变化。
    fn poll_update(&mut self) -> bool {
        let Some(rx) = self.update.rx.take() else {
            return false;
        };
        let mut events = Vec::new();
        let mut disconnected = false;
        loop {
            match rx.try_recv() {
                Ok(event) => events.push(event),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if !disconnected {
            self.update.rx = Some(rx);
        }
        let mut dirty = false;
        for event in events {
            dirty |= self.apply_update_event(event);
        }
        if disconnected
            && matches!(
                self.update.stage,
                UpdateStage::Checking | UpdateStage::Downloading
            )
        {
            let error = pholix_ui::t!("update.thread_exited").to_owned();
            let event = if self.update.stage == UpdateStage::Downloading {
                UpdateEvent::Downloaded(Err(error))
            } else {
                UpdateEvent::Checked(Err(error))
            };
            dirty |= self.apply_update_event(event);
        }
        dirty
    }

    /// 启动更新包下载（原生端）；Web 直接打开发布页。
    #[cfg(not(target_arch = "wasm32"))]
    fn start_update_download(&mut self) -> bool {
        let Some(release) = self.update.release.clone() else {
            return false;
        };
        if self.update.stage == UpdateStage::Downloading {
            return false;
        }
        self.update.stage = UpdateStage::Downloading;
        self.update.progress = (0, 0);
        self.update.path = None;
        self.update.note.clear();
        let cancel = Arc::new(AtomicBool::new(false));
        self.update.cancel = Some(Arc::clone(&cancel));
        let (tx, rx) = mpsc::channel();
        self.update.rx = Some(rx);
        let wake = self.wake.0.clone();
        let dir = update_dir();
        std::thread::spawn(move || {
            let result =
                pholix_net::http::HttpClient::new(&pholix_net::http::ClientConfig::default())
                    .map_err(|error| error.to_string())
                    .and_then(|client| {
                        let progress = tx.clone();
                        pholix_platform::update::download_package(
                            &client,
                            &release.package,
                            &dir,
                            |done, total| {
                                let _ = progress.send(UpdateEvent::Progress(done, total));
                            },
                            &cancel,
                        )
                    });
            let _ = tx.send(UpdateEvent::Downloaded(result));
            if let Some(wake) = wake {
                wake();
            }
        });
        true
    }

    /// 更新页主按钮：下载、安装或重试。
    fn update_confirm(&mut self, tx: &mut Tx) -> bool {
        match self.update.stage {
            UpdateStage::Available => self.start_update_action(tx),
            UpdateStage::Ready => self.install_update(tx),
            UpdateStage::Failed => self.check_update(self.update.manual),
            _ => false,
        }
    }

    /// 有新版时的主操作：原生直接下载，Web 端打开发布页。
    #[cfg(not(target_arch = "wasm32"))]
    fn start_update_action(&mut self, _tx: &mut Tx) -> bool {
        self.start_update_download()
    }

    #[cfg(target_arch = "wasm32")]
    fn start_update_action(&mut self, tx: &mut Tx) -> bool {
        self.open_update_page(tx)
    }

    /// Web 端：优先打开发布页，失败则记在更新说明里。
    #[cfg(target_arch = "wasm32")]
    fn open_update_page(&mut self, tx: &mut Tx) -> bool {
        let Some(release) = self.update.release.as_ref() else {
            return false;
        };
        let url = if release.page_url.is_empty() {
            release.package.url.clone()
        } else {
            release.page_url.clone()
        };
        if let Err(error) = tx.open_url(&url) {
            self.update.stage = UpdateStage::Failed;
            self.update.note =
                pholix_ui::tf!("app.open_browser_failed", ("error", &format!("{error}")));
        }
        true
    }

    /// 安装已下载的包；安装动作失败时退回浏览器打开。
    fn install_update(&mut self, tx: &mut Tx) -> bool {
        let page = self
            .update
            .release
            .as_ref()
            .map_or_else(String::new, |release| release.page_url.clone());
        let download = self
            .update
            .release
            .as_ref()
            .map_or_else(String::new, |release| release.package.url.clone());
        let action = pholix_platform::update::install_action(self.update.path.as_deref(), &page);
        let url = install_url(&action, &page, &download);
        if let Err(error) = run_install(&action, &url, tx) {
            self.update.note = match tx.open_url(&url) {
                Ok(()) => pholix_ui::tf!("app.open_link_failed", ("error", &error)),
                Err(url_error) => {
                    pholix_ui::tf!(
                        "app.open_browser_failed",
                        ("error", &format!("{url_error}"))
                    )
                }
            };
        }
        true
    }

    /// 取消下载或关闭更新页。
    fn update_cancel(&mut self) -> bool {
        if self.update.stage == UpdateStage::Downloading {
            if let Some(cancel) = self.update.cancel.take() {
                cancel.store(true, Ordering::Relaxed);
            }
            self.update.rx = None;
            self.update.stage = UpdateStage::Available;
            self.update.note = pholix_ui::t!("update.cancelled").to_owned();
            true
        } else {
            self.close_update()
        }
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

    /// 投屏页选中设备并发送当前剧集。
    fn cast_selected(&mut self) -> bool {
        let Some(device) = self
            .cast
            .cursor
            .selected()
            .and_then(|index| self.cast.devices.get(index))
            .cloned()
        else {
            return false;
        };
        if self.episode_url.is_empty() {
            self.cast.status = pholix_ui::t!("cast.no_episode").to_owned();
            return true;
        }
        if self.cast.searching {
            return false;
        }
        let uri = self.cast_url();
        self.cast.searching = true;
        self.cast.status = pholix_ui::tf!("cast.connecting_to", ("name", &device.name));
        let title = if self.player_artist.is_empty() {
            self.player_title.clone()
        } else {
            format!("{} {}", self.player_title, self.player_artist)
        };
        self.cast_rx = Some(spawn_cast(device, uri, title, self.wake.0.clone()));
        true
    }

    /// 投屏地址：优先走本地媒体代理，让渲染器继承请求头。
    #[cfg(not(target_arch = "wasm32"))]
    fn cast_url(&mut self) -> String {
        if self.cast_proxy.is_none() {
            match pholix_dlna::media::MediaProxy::start() {
                Ok(proxy) => self.cast_proxy = Some(proxy),
                Err(error) => {
                    self.cast.status = pholix_ui::tf!("cast.proxy_failed", ("error", &error));
                }
            }
        }
        match &self.cast_proxy {
            Some(proxy) => proxy.publish(&self.episode_url, &self.media_headers),
            None => self.episode_url.clone(),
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

    /// 调整投屏音量；设备没有 RenderingControl 时只提示。
    fn cast_volume(&mut self, delta: i16) -> bool {
        let Some(device) = self.cast.active.clone() else {
            return false;
        };
        let Some(control) = device.rendering_control.clone() else {
            self.cast.status = pholix_ui::t!("cast.no_volume_control").to_owned();
            return true;
        };
        let target = (i16::from(self.cast.volume) + delta).clamp(0, 100) as u8;
        self.cast.volume = target;
        self.cast.muted = target == 0;
        self.cast.searching = true;
        self.cast.status = pholix_ui::tf!("cast.setting_volume", ("volume", &target));
        self.cast_rx = Some(spawn_cast_volume(control, target, self.wake.0.clone()));
        true
    }

    /// 投屏静音开关；恢复时回到静音前的音量。
    fn cast_mute(&mut self) -> bool {
        let Some(device) = self.cast.active.clone() else {
            return false;
        };
        let Some(control) = device.rendering_control.clone() else {
            self.cast.status = pholix_ui::t!("cast.no_volume_control").to_owned();
            return true;
        };
        let target = if self.cast.muted || self.cast.volume == 0 {
            self.cast.volume_before_mute.max(10)
        } else {
            self.cast.volume_before_mute = self.cast.volume;
            0
        };
        self.cast.volume = target;
        self.cast.muted = target == 0;
        self.cast.searching = true;
        self.cast.status = if target == 0 {
            pholix_ui::t!("cast.muting").to_owned()
        } else {
            pholix_ui::tf!("cast.unmuting", ("volume", &target))
        };
        self.cast_rx = Some(spawn_cast_volume(control, target, self.wake.0.clone()));
        true
    }

    /// 按本地播放位置相对跳转投屏进度。
    fn cast_seek(&mut self, delta: i64) -> bool {
        let Some(device) = self.cast.active.clone() else {
            return false;
        };
        let current = if self.cast.duration > 0 {
            f64::from(u32::try_from(self.cast.position).unwrap_or(u32::MAX))
        } else {
            self.media.as_ref().map_or(0.0, |clip| clip.time())
        };
        let target = (current + delta as f64).max(0.0) as u64;
        self.cast.position = if self.cast.duration > 0 {
            target.min(self.cast.duration)
        } else {
            target
        };
        self.cast.searching = true;
        self.cast.status = pholix_ui::tf!("cast.seeking", ("time", &format_seconds(target as i64)));
        self.cast_rx = Some(spawn_cast_seek(
            device.av_control,
            target,
            self.wake.0.clone(),
        ));
        true
    }

    /// 停止投屏。
    fn cast_stop(&mut self) -> bool {
        let Some(device) = self.cast.active.clone() else {
            return false;
        };
        self.cast.searching = true;
        self.cast.status = pholix_ui::t!("cast.stopping").to_owned();
        self.cast_poll = None;
        self.cast.active = None;
        self.cast.position = 0;
        self.cast.duration = 0;
        self.cast_rx = Some(spawn_cast_stop(device.av_control, self.wake.0.clone()));
        true
    }

    /// 片尾自动下一集；没有下一集时留在播放页。
    fn play_next_episode(&mut self) -> bool {
        if self.player_from_live {
            return false;
        }
        let forward = !self.rev_play;
        let Some(detail) = self.detail.as_mut() else {
            return false;
        };
        if !detail.move_episode(forward) {
            return false;
        }
        self.play_selected()
    }

    /// 直播频道起播；切台先停旧播放器，避免叠加解码线程。
    fn play_channel(&mut self) -> bool {
        let Some(channel) = self
            .live
            .as_ref()
            .and_then(LiveState::selected_channel)
            .cloned()
        else {
            return false;
        };
        self.start_channel_fresh(channel)
    }

    /// 直播流结束（TV `LivePlaybackController.playNextProgram`）：当前频道有节目单
    /// 且支持回看时播下一个节目，否则重连当前频道。
    fn play_next_live_program(&mut self) -> bool {
        if !self.player_from_live {
            return false;
        }
        let Some(live) = self.live.as_ref() else {
            return false;
        };
        let Some(channel) = live.selected_channel().cloned() else {
            return false;
        };
        let current_url = channel
            .urls
            .get(self.live_line)
            .or_else(|| channel.urls.first())
            .cloned();
        let now = now_millis();
        let next = pholix_live::epg::find_channel(
            &self.epg,
            &channel.tvg_id,
            &channel.tvg_name,
            &channel.name,
        )
        .and_then(|epg| {
            let current = epg
                .programs
                .iter()
                .position(|program| program.start_ms <= now && now < program.end_ms)?;
            epg.programs.get(current + 1).cloned()
        });
        let catchup = live_catchup(
            &channel,
            live.live().catchup.as_ref(),
            current_url.as_deref().unwrap_or(""),
        );
        if let (Some(next), Some(catchup), Some(url)) = (next, catchup, current_url.as_ref()) {
            let target = catchup.format(url, next.start_ms, next.end_ms);
            if !target.is_empty() {
                let header = channel.headers();
                self.error = None;
                self.player_title = format!("{} · {}", channel.name, next.title);
                self.player_artist.clear();
                self.player_episode_label.clear();
                self.player_artwork.clear();
                self.player_from_live = true;
                self.screen = Screen::Player;
                self.start_player(&target, &header, false);
                return true;
            }
        }
        self.start_channel(channel)
    }

    /// 换到另一个频道时从第一条线路开始。
    fn start_channel_fresh(&mut self, channel: pholix_live::model::Channel) -> bool {
        self.live_line = 0;
        self.start_channel(channel)
    }

    fn start_channel(&mut self, channel: pholix_live::model::Channel) -> bool {
        let Some(url) = channel
            .urls
            .get(self.live_line)
            .or_else(|| channel.urls.first())
            .cloned()
        else {
            return false;
        };
        let header = channel.headers();
        let now = self
            .live
            .as_ref()
            .and_then(|live| live.now_label(&channel.name))
            .unwrap_or_default()
            .to_owned();
        self.error = None;
        self.player_title = channel.name;
        self.player_artist = now;
        self.player_episode_label.clear();
        self.player_artwork.clear();
        self.player_from_live = true;
        self.player_back = Screen::Live;
        // 直播不复用上一部影片的字幕轨与插件弹幕源。
        self.sub_tracks.clear();
        self.resolved_subtitles.clear();
        self.subtitles.clear();
        self.sub_index = 0;
        self.danmaku_sources.clear();
        self.danmaku_tracks.clear();
        self.danmaku_index = 0;
        self.screen = Screen::Player;
        self.start_player(&url, &header, false);
        true
    }

    /// 打开当前频道的节目单；没有 EPG 时也进页面并提示为空。
    fn open_epg(&mut self) -> bool {
        let Some(live) = self.live.as_ref() else {
            return false;
        };
        let Some(channel) = live.selected_channel().cloned() else {
            return false;
        };
        let current_url = channel
            .urls
            .get(self.live_line)
            .or_else(|| channel.urls.first())
            .map_or("", String::as_str);
        let catchup = live_catchup(&channel, live.live().catchup.as_ref(), current_url);
        let has_override = channel.epg.starts_with("http");
        let epg = if has_override {
            None
        } else {
            pholix_live::epg::find_channel(
                &self.epg,
                &channel.tvg_id,
                &channel.tvg_name,
                &channel.name,
            )
        };
        let mut state = EpgState::new(channel.clone(), catchup, epg, now_millis());
        if !current_url.is_empty() {
            state.live_url = current_url.to_owned();
        }
        if has_override {
            let urls = channel_epg_urls(&channel.epg);
            if !urls.is_empty() {
                state.pending = Some(load_channel_epg(
                    urls,
                    channel.tvg_id.clone(),
                    channel.tvg_name.clone(),
                    channel.name.clone(),
                ));
            }
        }
        self.epg_state = Some(state);
        self.screen = Screen::Epg;
        true
    }

    /// 播放节目单选中项：已结束走时移模板，正在播直接起播。
    fn play_epg_selected(&mut self) -> bool {
        let Some(epg) = self.epg_state.as_ref() else {
            return false;
        };
        let Some(row) = epg.selected().cloned() else {
            return false;
        };
        let now = now_millis();
        if row.start_ms > now || epg.live_url.is_empty() {
            return false;
        }
        let url = if let Some(url) = epg.catchup_url(&row) {
            url
        } else if now < row.end_ms {
            epg.live_url.clone()
        } else {
            return false;
        };
        let header = epg.channel.headers();
        self.error = None;
        self.player_title = format!("{} · {}", epg.channel.name, row.title);
        self.player_artist.clear();
        self.player_episode_label.clear();
        self.player_artwork.clear();
        self.player_from_live = true;
        self.player_back = Screen::Epg;
        self.live_line = 0;
        self.screen = Screen::Player;
        self.start_player(&url, &header, false);
        true
    }

    /// 收藏/取消收藏当前直播频道；返回状态是否变化。
    /// 进入或退出系统画中画；平台不支持时只提示，不改变播放状态。
    fn toggle_picture_in_picture(&mut self) -> bool {
        let Some(clip) = self.media.as_ref() else {
            return false;
        };
        if clip.is_picture_in_picture() {
            clip.exit_picture_in_picture();
            self.subtitle_note = pholix_ui::t!("player.pip_exited").to_owned();
        } else if clip.can_enter_picture_in_picture() {
            clip.request_picture_in_picture();
            self.subtitle_note = pholix_ui::t!("player.pip_entering").to_owned();
        } else {
            self.subtitle_note = pholix_ui::t!("player.pip_unsupported").to_owned();
        }
        true
    }

    fn toggle_live_favorite(&mut self) -> bool {
        let Some(live) = self.live.as_ref() else {
            return false;
        };
        let Some(name) = live.selected_channel_name() else {
            return false;
        };
        let favorite = !self.history_db.is_favorite(&name);
        if favorite {
            self.history_db
                .set_favorite(&pholix_store::model::KeepRecord {
                    key: name.clone(),
                    site_name: Some(pholix_ui::t!("live.title").to_owned()),
                    vod_name: Some(name.clone()),
                    create_time: now_millis(),
                    kind: 1,
                    ..pholix_store::model::KeepRecord::default()
                });
        } else {
            self.history_db.clear_favorite(&name);
        }
        self.favorites_state = None;
        if let Some(live) = self.live.as_mut() {
            let names = self
                .history_db
                .keeps(1)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|record| record.vod_name)
                .collect::<Vec<_>>();
            live.set_favorites(names);
        }
        favorite
    }

    /// 收藏页里的直播频道直接起播。
    fn play_live_favorite(&mut self, name: &str) -> bool {
        if self.live.is_none() {
            self.load_live_sources();
        }
        let channel = self.live.as_ref().and_then(|live| {
            live.live()
                .groups
                .iter()
                .flat_map(|group| group.channel.iter())
                .find(|channel| channel.name == name)
                .cloned()
        });
        channel.is_some_and(|channel| self.start_channel_fresh(channel))
    }

    /// 读取最近 60 条历史并切到历史页。
    fn open_history(&mut self) -> bool {
        let records = self.history_db.recent().unwrap_or_default();
        let pics: Vec<String> = records
            .iter()
            .map(|record| record.vod_pic.clone().unwrap_or_default())
            .collect();
        self.history_state = Some(HistoryState::new(records));
        self.screen = Screen::History;
        self.reset_covers();
        let headers = std::collections::BTreeMap::new();
        for (index, pic) in pics.iter().enumerate() {
            self.enqueue_cover(CoverSlot::History(index), pic, &headers);
        }
        true
    }

    /// 从历史直接起播；type 4 站点重新取一次 playerContent。
    fn play_history(&mut self) -> bool {
        let Some(record) = self
            .history_state
            .as_ref()
            .and_then(HistoryState::selected)
            .cloned()
        else {
            return false;
        };
        let Some((site_key, _vod_id, _cid)) = pholix_core::browse::parse_history_key(&record.key)
        else {
            return false;
        };
        let site = self
            .home
            .sites()
            .iter()
            .find(|site| site.key == site_key)
            .cloned();
        let Some(url) = record.episode_url.clone() else {
            return false;
        };
        if let Some(old) = self.media.take() {
            old.pause();
        }
        self.current_site = site.clone();
        self.history_key = record.key.clone();
        self.episode_url = url.clone();
        self.player_title = record
            .vod_name
            .unwrap_or_else(|| pholix_ui::t!("player.title").to_owned());
        self.player_artist = record.vod_remarks.unwrap_or_default();
        self.player_episode_label.clear();
        self.player_artwork = record.vod_pic.unwrap_or_default();
        self.player_from_live = false;
        self.player_back = Screen::History;
        self.error = None;
        self.screen = Screen::Player;
        if let Some(site) = site
            && site.kind == Some(4)
        {
            let flag = record.vod_flag.unwrap_or_default();
            self.pending = catalog::player(site, flag, url, None);
            return true;
        }
        let header = self
            .current_site
            .as_ref()
            .map_or_else(std::collections::BTreeMap::new, |site| site.header.clone());
        self.start_player(&url, &header, true);
        true
    }

    /// 搜索页保留上次关键词与结果。
    fn open_search(&mut self) -> bool {
        self.search.get_or_insert_with(SearchState::default);
        self.screen = Screen::Search;
        true
    }

    /// 执行搜索页交回的动作；返回状态是否变化。
    fn handle_search_action(&mut self, action: SearchAction) -> bool {
        match action {
            SearchAction::Start(keyword) => {
                if keyword.is_empty() {
                    return false;
                }
                let sites = self.home.sites().to_vec();
                let Some(search) = self.search.as_mut() else {
                    return false;
                };
                search.set_loading(true);
                let pending = catalog::search_all(sites, keyword, self.wake.0.clone());
                if pending.is_none() {
                    search.set_loading(false);
                    self.set_error(pholix_ui::t!("search.unavailable"));
                    return true;
                }
                self.pending = pending;
                true
            }
            SearchAction::Open(index) => {
                let Some(hit) = self
                    .search
                    .as_ref()
                    .and_then(|search| search.hits().get(index))
                    .cloned()
                else {
                    return false;
                };
                if hit.vod.vod_id.is_empty() {
                    return false;
                }
                self.current_site = Some(hit.site.clone());
                self.detail = None;
                self.reset_covers();
                self.screen = Screen::Detail;
                self.pending = catalog::detail(hit.site, hit.vod.vod_id, self.wake.0.clone());
                self.pending.is_some()
            }
        }
    }

    fn open_favorites(&mut self) -> bool {
        let mut records = self.history_db.keeps(0).unwrap_or_default();
        records.extend(self.history_db.keeps(1).unwrap_or_default());
        records.sort_by_key(|record| (record.kind, std::cmp::Reverse(record.create_time)));
        let pics: Vec<String> = records
            .iter()
            .map(|record| record.vod_pic.clone().unwrap_or_default())
            .collect();
        self.favorites_state = Some(FavoritesState::new(records));
        self.screen = Screen::Favorites;
        self.reset_covers();
        let headers = std::collections::BTreeMap::new();
        for (index, pic) in pics.iter().enumerate() {
            self.enqueue_cover(CoverSlot::Favorite(index), pic, &headers);
        }
        true
    }

    /// 收藏/取消收藏当前详情；返回状态是否变化。
    fn toggle_favorite(&mut self) -> bool {
        let (Some(detail), Some(site)) = (self.detail.as_ref(), self.current_site.as_ref()) else {
            return false;
        };
        let vod = detail.vod();
        if vod.vod_id.is_empty() {
            return false;
        }
        let key = pholix_core::browse::history_key(&site.key, &vod.vod_id, 0);
        let favorite = !self.history_db.is_favorite(&key);
        if favorite {
            self.history_db
                .set_favorite(&pholix_store::model::KeepRecord {
                    key,
                    site_name: Some(site.name.clone()),
                    vod_name: Some(vod.vod_name.clone()),
                    vod_pic: Some(vod.vod_pic.clone()),
                    create_time: now_millis(),
                    kind: 0,
                    cid: 0,
                });
        } else {
            self.history_db.clear_favorite(&key);
        }
        self.favorites_state = None;
        if let Some(detail) = self.detail.as_mut() {
            detail.set_favorite(favorite);
        }
        true
    }

    /// 打开收藏项：按 key 拆站点与影片 id，重新拉详情。
    fn open_favorite(&mut self) -> bool {
        let Some(record) = self
            .favorites_state
            .as_ref()
            .and_then(FavoritesState::selected)
            .cloned()
        else {
            return false;
        };
        if record.kind == 1 {
            let name = record.vod_name.unwrap_or(record.key);
            return self.play_live_favorite(&name);
        }
        let Some((site_key, vod_id, _cid)) = pholix_core::browse::parse_history_key(&record.key)
        else {
            return false;
        };
        let Some(site) = self
            .home
            .sites()
            .iter()
            .find(|site| site.key == site_key)
            .cloned()
        else {
            return false;
        };
        self.current_site = Some(site.clone());
        self.detail = None;
        self.reset_covers();
        self.error = None;
        self.screen = Screen::Detail;
        self.pending = catalog::detail(site, vod_id.to_owned(), self.wake.0.clone());
        self.pending.is_some()
    }

    /// 拿已解析的 EPG 重算每个频道“正在播”的节目名。
    fn refresh_epg_labels(&mut self) {
        if self.epg.is_empty() {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let now = now_millis();
        let mut labels = std::collections::BTreeMap::new();
        for group in &live.live().groups {
            for channel in &group.channel {
                if let Some(program) = pholix_live::epg::current_program(
                    &self.epg,
                    &channel.tvg_id,
                    &channel.tvg_name,
                    &channel.name,
                    now,
                ) {
                    labels.insert(channel.name.clone(), program.title.clone());
                }
            }
        }
        live.set_now(labels);
    }

    /// 首次进入直播时装载配置；启动时已装载则不重复读盘。
    fn load_live_sources(&mut self) -> bool {
        let config_url = self.settings.settings().config_url;
        let Some(load) = load_live(&config_url) else {
            return false;
        };
        self.live_sources = load.config.lives;
        self.live_source = load.index;
        self.live = self
            .live_sources
            .get(self.live_source)
            .cloned()
            .map(LiveState::new);
        self.epg.clear();
        self.epg_pending = None;
        true
    }

    fn apply_live_source_label(&mut self) {
        let total = self.live_sources.len();
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let Some(source) = self.live_sources.get(self.live_source) else {
            return;
        };
        let name = if source.name.is_empty() {
            source.url.as_str()
        } else {
            source.name.as_str()
        };
        live.set_source(name, self.live_source, total);
    }

    /// 切换直播配置源；未内联频道的源在首次切换时下载。
    fn switch_live_source(&mut self, step: i32) -> bool {
        let Some(index) = self.live_source_step(step) else {
            return false;
        };
        self.load_live_source_at(index);
        if self
            .live_sources
            .get(index)
            .is_none_or(|live| live.groups.is_empty())
        {
            return false;
        }
        self.live_source = index;
        self.live = Some(LiveState::new(self.live_sources[index].clone()));
        self.epg.clear();
        self.epg_pending = None;
        self.enter_live();
        true
    }

    /// 目标源下标；只有一个源或没变化时返回 None。
    fn live_source_step(&self, step: i32) -> Option<usize> {
        let total = self.live_sources.len();
        if total < 2 {
            return None;
        }
        let index = (self.live_source as i32 + step).rem_euclid(total as i32) as usize;
        (index != self.live_source).then_some(index)
    }

    /// 源配置若还没有内联频道，先取回文本并解析。
    fn load_live_source_at(&mut self, index: usize) {
        let Some(live) = self.live_sources.get_mut(index) else {
            return;
        };
        if !live.groups.is_empty() {
            return;
        }
        let name = live.name.clone();
        let epg = live.epg.clone();
        if let Some(text) = fetch_live_source(live) {
            pholix_live::parser::parse_source(live, &text);
            if live.name.is_empty() {
                live.name = name;
            }
            if live.epg.is_empty() {
                live.epg = epg;
            }
        }
    }

    /// 进入直播页：源标签、收藏台、EPG 与封面。
    fn enter_live(&mut self) {
        self.apply_live_source_label();
        self.load_live_favorites();
        self.queue_live_epg();
        self.refresh_epg_labels();
        self.epg_tick = 0.0;
        self.reset_covers();
        self.queue_live_covers();
    }

    /// 收藏的直播台名同步到当前源。
    fn load_live_favorites(&mut self) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let names = self
            .history_db
            .keeps(1)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|record| record.vod_name)
            .collect::<Vec<_>>();
        live.set_favorites(names);
    }

    /// EPG 尚未加载时按当前源排一次下载。
    fn queue_live_epg(&mut self) {
        if !self.epg.is_empty() || self.epg_pending.is_some() {
            return;
        }
        let Some(live) = self.live.as_ref() else {
            return;
        };
        let urls = epg_urls(live.live());
        if urls.is_empty() {
            return;
        }
        self.epg_pending = Some(load_epg(urls));
    }

    fn open_live(&mut self) -> bool {
        if self.live.is_none() {
            self.load_live_sources();
        }
        self.screen = Screen::Live;
        self.enter_live();
        true
    }
}

fn web_view(web: &WebState, theme: &pholix_ui::Theme) -> El {
    let dark = theme.is_dark();
    let t = tok::theme(dark);
    let body = col()
        .key("web")
        .w_full()
        .gap(12.0)
        .child(
            text(web.url.clone())
                .key("web-url")
                .font(type_::BODY)
                .color(t.text),
        )
        .child(
            text(pholix_ui::t!("app.web_hint"))
                .key("web-hint")
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .child(
            row()
                .key("web-actions")
                .gap(8.0)
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("app.web_external"),
                    "web-external".to_owned(),
                    theme,
                    pholix_ui::Tap::WebExternal,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("app.back"),
                    "web-close".to_owned(),
                    theme,
                    pholix_ui::Tap::WebClose,
                )),
        );
    pholix_ui::page(pholix_ui::t!("app.web_title"), theme, body)
}

fn status_page(theme: &pholix_ui::Theme, title: &str, message: &str, key: &str) -> El {
    pholix_ui::page(
        title,
        theme,
        text(message.to_owned())
            .key(key.to_owned())
            .font(type_::BODY)
            .color(theme.kit().c.text_muted),
    )
}

/// 主题设置：0 跟随系统、1 深色、2 浅色。
fn theme_dark(theme: u8, system_dark: bool) -> bool {
    match theme {
        1 => true,
        2 => false,
        _ => system_dark,
    }
}

fn loading(theme: &pholix_ui::Theme, title: &str) -> El {
    status_page(theme, title, pholix_ui::t!("app.loading"), "loading")
}

/// 应用根：在完整画布上铺页面背景，再按宿主的安全区（刘海/状态栏/底部横条）内缩内容，
/// 这样每个页面都不用各自处理 iOS 状态栏与 Web 端的环境变量。
fn view(state: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = theme_dark(state.settings.theme(), cx.system_dark());
    let [top, right, bottom, left] = cx.safe_area();
    let background = pholix_ui::theme::page_background(dark);
    col()
        .key("app-root")
        .w_full()
        .h_full()
        .fill(background)
        .pt(top)
        .pr(right)
        .pb(bottom)
        .pl(left)
        .child(view_body(state, cx))
}

fn view_body(state: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = theme_dark(state.settings.theme(), cx.system_dark());
    let t = tok::theme(dark);
    let theme = pholix_ui::Theme::new(dark, &state.taps);
    if let Some(dialog) = &state.dialog {
        return dialog.view(&theme);
    }
    if let Some(error) = &state.error {
        return status_page(
            &theme,
            pholix_ui::t!("app.load_failed"),
            error,
            "load-error",
        );
    }
    let mut root = match state.screen {
        Screen::Home
        | Screen::Browse
        | Screen::List
        | Screen::Detail
        | Screen::Live
        | Screen::Epg => catalog_view(state, &theme),
        Screen::History | Screen::Favorites | Screen::Search => library_view(state, &theme),
        Screen::Settings
        | Screen::AudioEffect
        | Screen::Keys
        | Screen::SubtitleServices
        | Screen::TranslationServices
        | Screen::TranslationServiceEdit
        | Screen::ChatGptAccount => settings_view(state, &theme),
        Screen::Cast | Screen::Web | Screen::Dialog => modal_view(state, &theme),
        _ => return special_view(state, dark, &theme),
    };
    if let Some(clip) = &state.media {
        root = root
            .child(
                el().key("media-video")
                    .w_full()
                    .h(320.0)
                    .radius(8.0)
                    .video(clip, SurfaceFit::Fit),
            )
            .child(
                text(pholix_ui::tf!(
                    "app.media_status",
                    ("state", &format!("{:?}", clip.state()))
                ))
                .key("media-status")
                .font(type_::LABEL)
                .color(t.text_secondary),
            );
    }
    root
}

/// 目录浏览链：首页、分类、列表、详情、直播、节目单。
fn catalog_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    match state.screen {
        Screen::Home => match &state.depot {
            Some(depot) => depot_view(depot, theme),
            None => state.home.view(theme, state.home_menu),
        },
        Screen::Browse if state.pending.is_some() => loading(theme, pholix_ui::t!("browse.title")),
        Screen::Browse => state.browse.view(theme),
        Screen::List => state.list.as_ref().map_or_else(
            || loading(theme, pholix_ui::t!("list.title")),
            |list| list.view(theme),
        ),
        Screen::Detail => state.detail.as_ref().map_or_else(
            || loading(theme, pholix_ui::t!("detail.title")),
            |detail| detail.view(theme),
        ),
        Screen::Live => state
            .live
            .as_ref()
            .map_or_else(|| LiveState::default().view(theme), |live| live.view(theme)),
        _ => state.epg_state.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("app.epg_title"),
                    pholix_ui::t!("app.epg_empty"),
                    "epg-empty",
                )
            },
            |epg| epg.view(theme),
        ),
    }
}

/// 历史、收藏与跨站搜索。
fn library_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    match state.screen {
        Screen::History => state.history_state.as_ref().map_or_else(
            || HistoryState::default().view(theme),
            |history| history.view(theme),
        ),
        Screen::Favorites => state.favorites_state.as_ref().map_or_else(
            || FavoritesState::default().view(theme),
            |favorites| favorites.view(theme),
        ),
        _ => state.search.as_ref().map_or_else(
            || SearchState::default().view(theme),
            |search| search.view(theme),
        ),
    }
}

/// 设置与其子页；缺数据时给出空态页而不是空白。
fn settings_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    match state.screen {
        Screen::Settings => {
            if let Some(plugins) = &state.plugins {
                plugins.view(theme)
            } else {
                state
                    .text_edit
                    .as_ref()
                    .map_or_else(|| state.settings.view(theme), |edit| edit.view(theme))
            }
        }
        Screen::AudioEffect => state.audio_effect.view(&state.settings, theme),
        Screen::Keys => state.keys.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("settings.subtitle_keys"),
                    "",
                    "keys-empty",
                )
            },
            |keys| keys.view(theme),
        ),
        Screen::SubtitleServices => state.subtitle_services.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("settings.subtitle_sites"),
                    "",
                    "subtitle-services-empty",
                )
            },
            |page| page.view(theme),
        ),
        Screen::TranslationServices => state.translation_services.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("settings.translation_services"),
                    "",
                    "translation-services-empty",
                )
            },
            |page| page.view(theme),
        ),
        Screen::TranslationServiceEdit => state.translation_edit.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("settings.translation_services"),
                    "",
                    "translation-edit-empty",
                )
            },
            |edit| edit.view(theme),
        ),
        _ => state.chatgpt_page.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("settings.chatgpt_title"),
                    "",
                    "chatgpt-account-empty",
                )
            },
            |page| page.view(theme),
        ),
    }
}

/// 投屏、内嵌网页与弹窗。
fn modal_view(state: &AppState, theme: &pholix_ui::Theme) -> El {
    match state.screen {
        Screen::Cast => state.cast.view(theme),
        Screen::Web => state.web.as_ref().map_or_else(
            || status_page(theme, pholix_ui::t!("app.web_title"), "", "web-empty"),
            |web| web_view(web, theme),
        ),
        _ => state.dialog.as_ref().map_or_else(
            || {
                status_page(
                    theme,
                    pholix_ui::t!("dialog.default_title"),
                    "",
                    "dialog-empty",
                )
            },
            |dialog| dialog.view(theme),
        ),
    }
}

/// 播放、更新、选集浮层与弹幕搜索：这些页面自己处理外框。
fn special_view(state: &AppState, dark: bool, theme: &pholix_ui::Theme) -> El {
    match state.screen {
        Screen::Player => match &state.web_parse {
            Some(job) => parse_view(job, dark),
            None => player_view(state, dark),
        },
        Screen::Update => update_view(state, dark),
        Screen::Picker => match (state.picker, state.detail.as_ref()) {
            (Some(kind), Some(detail)) => detail.picker_view(kind, theme),
            _ => loading(theme, pholix_ui::t!("player.title")),
        },
        _ => {
            if let Some(edit) = &state.text_edit {
                edit.view(theme)
            } else {
                state.danmaku_search_page.as_ref().map_or_else(
                    || {
                        status_page(
                            theme,
                            pholix_ui::t!("danmaku_search.title"),
                            "",
                            "danmaku-search-empty",
                        )
                    },
                    |page| page.view(theme),
                )
            }
        }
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

fn danmaku_target<'a>(sources: &'a [Danmaku], source: &'a str) -> &'a str {
    sources
        .iter()
        .map(|item| item.url.as_str())
        .find(|url| is_danmaku_source(url))
        .unwrap_or(source)
}

fn danmaku_x(age: f64, seconds: f64) -> f32 {
    let progress = (age / seconds.max(0.1)).clamp(0.0, 1.0) as f32;
    DANMAKU_TRAVEL.mul_add(-progress, DANMAKU_TRAVEL * 0.75)
}

/// 反向滚动弹幕的横坐标：与 `danmaku_x` 镜像，从左向右。
fn danmaku_reverse_x(age: f64, seconds: f64) -> f32 {
    let progress = (age / seconds.max(0.1)).clamp(0.0, 1.0) as f32;
    DANMAKU_TRAVEL.mul_add(progress, -DANMAKU_TRAVEL * 0.75)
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

/// 估算弹幕宽度：ASCII 按半角，其余按全角；只用于选轨，不参与绘制。
fn danmaku_text_width(entry: &pholix_danmaku::Entry) -> f32 {
    let size = entry.size.clamp(16.0, 32.0);
    entry
        .text
        .chars()
        .map(|ch| if ch.is_ascii() { 0.55 } else { 1.0 })
        .sum::<f32>()
        * size
}

/// 按出现顺序为每条滚动弹幕分配空轨道。
///
/// 一条弹幕只在「文字完全进入画面」前占用轨道；之后下一条可以紧跟其后进入，
/// 因此同一轨道可以连续承载多条。固定顶部/底部弹幕不占滚动轨道。
fn danmaku_lane_plan(entries: &[pholix_danmaku::Entry], seconds: f64) -> Vec<usize> {
    let mut free = [0.0_f64; DANMAKU_LANES];
    let speed = f64::from(DANMAKU_TRAVEL) / seconds.max(0.1);
    let mut lanes = Vec::with_capacity(entries.len());
    for entry in entries {
        if !matches!(entry.mode, 1 | 6) || entry.text.trim().is_empty() {
            lanes.push(0);
            continue;
        }
        let occupation = f64::from(danmaku_text_width(entry) + DANMAKU_GAP) / speed;
        let lane = (0..DANMAKU_LANES)
            .filter(|lane| free[*lane] <= entry.time)
            .min_by(|a, b| free[*a].total_cmp(&free[*b]))
            .unwrap_or_else(|| {
                (0..DANMAKU_LANES)
                    .min_by(|a, b| free[*a].total_cmp(&free[*b]))
                    .unwrap_or(0)
            });
        free[lane] = entry.time + occupation;
        lanes.push(lane);
    }
    lanes
}

/// 弹幕字号：源字号乘设置百分比，源字号先夹到 16..=32。
fn danmaku_style(size: f32, scale: u8, family: Option<tok::Family>) -> TextStyle {
    let percent = f32::from(scale.clamp(50, 200)) / 100.0;
    let style = TextStyle::new(size.clamp(16.0, 32.0) * percent, 600.0);
    match family {
        Some(family) => style.family(family),
        None => style,
    }
}

/// 弹幕不透明度：20%..=100%，越界夹取。
fn danmaku_opacity(alpha: u8) -> f32 {
    f32::from(alpha.clamp(20, 100)) / 100.0
}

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

/// 顶部固定弹幕第 `slot` 条的纵坐标；超过可用行数后叠在最后一行。
fn danmaku_fixed_top(slot: usize) -> f32 {
    12.0 + slot.min(DANMAKU_LANES - 1) as f32 * 30.0
}

/// 底部固定弹幕第 `slot` 条的纵坐标，从字幕上方往上叠。
fn danmaku_fixed_bottom(slot: usize, stage_height: f32) -> f32 {
    (stage_height - 36.0 - slot.min(DANMAKU_LANES - 1) as f32 * 30.0).max(12.0)
}

fn danmaku_layer(
    entries: &[pholix_danmaku::Entry],
    lanes: &[usize],
    now: f64,
    stage_height: f32,
    view: DanmakuView,
) -> El {
    let DanmakuView {
        scale,
        alpha,
        seconds,
        show_scroll,
        show_top,
        show_bottom,
        family,
    } = view;
    let mut layer = el()
        .key("player-danmaku-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full();
    let mut top_slot = 0;
    let mut bottom_slot = 0;
    let end = entries.partition_point(|entry| entry.time <= now);
    let start = entries[..end]
        .partition_point(|entry| entry.time < now - seconds)
        .max(end.saturating_sub(DANMAKU_MAX_ON_SCREEN));
    for (offset, entry) in entries[start..end].iter().enumerate() {
        let message = entry.text.trim();
        if message.is_empty() {
            continue;
        }
        let style = danmaku_style(entry.size, scale, family);
        let color = Color::srgb_u8(
            ((entry.color >> 16) & 0xff) as u8,
            ((entry.color >> 8) & 0xff) as u8,
            (entry.color & 0xff) as u8,
        )
        .alpha(danmaku_opacity(alpha));
        let line = text(message.to_owned()).font(style).color(color);
        layer = match entry.mode {
            5 if show_top => {
                let y = danmaku_fixed_top(top_slot);
                top_slot += 1;
                layer.child(el().absolute(0.0, y).w_full().center().child(line))
            }
            5 => layer,
            4 if show_bottom => {
                let y = danmaku_fixed_bottom(bottom_slot, stage_height);
                bottom_slot += 1;
                layer.child(el().absolute(0.0, y).w_full().center().child(line))
            }
            4 => layer,
            1 | 6 if show_scroll => {
                let lane = lanes.get(start + offset).copied().unwrap_or_default();
                let top = 12.0 + lane.min(DANMAKU_LANES - 1) as f32 * 30.0;
                let age = now - entry.time;
                let left = if entry.mode == 6 {
                    danmaku_reverse_x(age, seconds)
                } else {
                    danmaku_x(age, seconds)
                };
                layer.child(line.absolute(left, top))
            }
            _ => layer,
        };
    }
    layer
}

fn depot_view(depot: &DepotState, theme: &pholix_ui::Theme) -> El {
    let dark = theme.is_dark();
    let t = tok::theme(dark);
    if depot.pending.is_some() {
        return loading(theme, pholix_ui::t!("app.config"));
    }
    if depot.entries.is_empty() {
        return status_page(
            theme,
            pholix_ui::t!("app.config"),
            pholix_ui::t!("app.config_empty"),
            "depot-empty",
        );
    }
    let mut rows = col().key("depot").w_full().gap(4.0);
    for (index, entry) in depot.entries.iter().enumerate() {
        let label = if entry.name.is_empty() {
            &entry.url
        } else {
            &entry.name
        };
        rows = rows.child(pholix_ui::tap_row(
            label,
            index == depot.cursor,
            format!("depot-{index}"),
            theme,
            pholix_ui::Tap::Depot(index),
        ));
    }
    let message = depot
        .error
        .as_deref()
        .unwrap_or(pholix_ui::t!("app.depot_help"));
    let body = rows.child(
        text(message.to_owned())
            .key("depot-help")
            .font(type_::LABEL)
            .color(t.text_secondary),
    );
    pholix_ui::page(pholix_ui::t!("app.depot_title"), theme, body)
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

/// 播放进度文本：`00:12 ━━━●──── 10:00`；直播只显示 `LIVE`。
fn scrub_line(time: f64, duration: Option<f64>) -> String {
    const WIDTH: usize = 20;
    let Some(duration) = duration.filter(|duration| *duration > 0.0) else {
        return format!("LIVE  {}", clock(time));
    };
    let ratio = (time / duration).clamp(0.0, 1.0);
    let index = ((ratio * (WIDTH - 1) as f64).round() as usize).min(WIDTH - 1);
    let mut bar = String::new();
    for i in 0..WIDTH {
        bar.push(if i == index { '●' } else { '━' });
    }
    format!("{} {bar} {}", clock(time), clock(duration))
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

fn player_drag(state: &mut AppState, drag: &mut Drag, _tx: &mut Tx) {
    match drag.phase {
        Phase::Down => {
            state.drag_axis = None;
            state.seek_preview = None;
            let (time, volume) = state
                .media
                .as_ref()
                .map_or((0.0, 1.0), |clip| (clip.time(), clip.volume()));
            state.drag_start_time = time;
            state.drag_start_volume = volume;
        }
        Phase::Move => {
            if state.drag_axis.is_none() {
                if drag.dx.abs().max(drag.dy.abs()) < 8.0 {
                    return;
                }
                state.drag_axis = Some(if drag.dx.abs() >= drag.dy.abs() {
                    DragAxis::Seek
                } else {
                    DragAxis::Volume
                });
            }
            let Some(clip) = state.media.as_ref() else {
                return;
            };
            match state.drag_axis {
                Some(DragAxis::Seek) => {
                    state.seek_preview =
                        drag_seek_target(state.drag_start_time, drag.dx, drag.w, clip.duration());
                }
                Some(DragAxis::Volume) => {
                    clip.set_volume(drag_volume_target(state.drag_start_volume, drag.dy, drag.h));
                }
                None => {}
            }
        }
        Phase::Up => {
            let target = state.seek_preview.take();
            let axis = state.drag_axis.take();
            if drag.cancelled() {
                if axis == Some(DragAxis::Volume)
                    && let Some(clip) = state.media.as_ref()
                {
                    clip.set_volume(state.drag_start_volume);
                }
            } else if let Some(target) = target
                && let Some(clip) = state.media.as_ref()
            {
                clip.seek(target);
            }
            if axis == Some(DragAxis::Volume) {
                state.persist_volume();
            }
        }
    }
}

/// 进度条拖动：按下/移动用 `seek_fast` 预览，松手精确 seek。
fn player_scrub_drag(state: &mut AppState, drag: &mut Drag, _tx: &mut Tx) {
    let Some(clip) = state.media.as_ref() else {
        return;
    };
    let Some(target) = scrub_target(drag.x, drag.w, clip.duration()) else {
        return;
    };
    match drag.phase {
        Phase::Down => {
            clip.seek_fast(target);
            state.scrub_preview = Some(target);
        }
        Phase::Move => {
            clip.seek_fast(target);
            state.scrub_preview = Some(target);
        }
        Phase::Up => {
            state.scrub_preview = None;
            let final_time = if drag.cancelled() {
                clip.time()
            } else {
                target
            };
            clip.seek(final_time);
        }
    }
}

/// 字幕字号百分比到 Rune 文本样式；TV `SubtitleSetting` 的缩放档位。
///
/// `family` 为已注册的外部字体族名；`None` 用内置字体。
fn subtitle_style(size: u8, family: Option<&str>) -> TextStyle {
    let mut style = type_::BODY;
    style.size *= f32::from(size.clamp(50, 200)) / 100.0;
    if let Some(family) = family {
        style = style.family(tok::Family::intern(family));
    }
    style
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

fn scale_label(mode: u8) -> &'static str {
    match mode {
        1 => pholix_ui::t!("player.scale_stretch"),
        2 => pholix_ui::t!("player.scale_crop"),
        _ => pholix_ui::t!("player.scale_fit"),
    }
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

/// TV `scale` 三种模式到 Rune 画面适配的映射。
fn player_fit(mode: u8) -> SurfaceFit {
    match mode {
        1 => SurfaceFit::Stretch,
        2 => SurfaceFit::Fill,
        _ => SurfaceFit::Fit,
    }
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

/// 更新页：版本说明、进度/结果与操作按钮。
fn update_view(state: &AppState, dark: bool) -> El {
    let theme = pholix_ui::Theme::new(dark, &state.taps);
    let t = tok::theme(dark);
    let update = &state.update;
    let title = update_title(update);
    let mut body = col().w_full().gap(8.0);
    if let Some(release) = &update.release {
        let notes = if release.notes.is_empty() {
            pholix_ui::t!("update.note_empty").to_owned()
        } else {
            release.notes.clone()
        };
        body = body.child(
            text(notes)
                .key("update-notes")
                .w_full()
                .wrap()
                .font(type_::BODY)
                .color(t.text_secondary),
        );
    }
    let status = update_status(update);
    if !status.is_empty() {
        body = body.child(
            text(status)
                .key("update-status")
                .w_full()
                .wrap()
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
    }
    if !update.note.is_empty() {
        body = body.child(
            text(update.note.clone())
                .key("update-note")
                .w_full()
                .wrap()
                .font(type_::LABEL)
                .color(t.indicator),
        );
    }
    body = body.child(update_buttons(update, &theme));
    pholix_ui::page(&title, &theme, body)
}

/// 有可用版本时标题带上版本号。
fn update_title(update: &UpdateState) -> String {
    match (&update.release, update.stage) {
        (
            Some(release),
            UpdateStage::Available
            | UpdateStage::Downloading
            | UpdateStage::Ready
            | UpdateStage::Failed,
        ) => pholix_ui::tf!("update.new_version", ("version", &release.package.version)),
        _ => pholix_ui::t!("update.title").to_owned(),
    }
}

/// 更新阶段的一句话状态；下载中带百分比。
fn update_status(update: &UpdateState) -> String {
    match update.stage {
        UpdateStage::Idle => String::new(),
        UpdateStage::Checking => pholix_ui::t!("update.checking").to_owned(),
        UpdateStage::UpToDate => pholix_ui::t!("update.up_to_date").to_owned(),
        UpdateStage::Available => pholix_ui::t!("update.available").to_owned(),
        UpdateStage::Downloading => {
            let percent = update
                .progress
                .0
                .saturating_mul(100)
                .checked_div(update.progress.1)
                .unwrap_or(0);
            pholix_ui::tf!("update.downloading", ("percent", &percent))
        }
        UpdateStage::Ready => pholix_ui::t!("update.ready").to_owned(),
        UpdateStage::Failed => pholix_ui::t!("update.failed").to_owned(),
    }
}

/// 主按钮随阶段变化，取消按钮常驻。
fn update_buttons(update: &UpdateState, theme: &pholix_ui::Theme) -> El {
    let mut buttons = row().w_full().gap(8.0);
    if let Some(label) = update_confirm_label(update.stage) {
        buttons = buttons.child(pholix_ui::tap_button(
            label,
            "update-confirm".to_owned(),
            theme,
            pholix_ui::Tap::UpdateConfirm,
        ));
    }
    let cancel = if update.stage == UpdateStage::Downloading {
        pholix_ui::t!("update.cancel_download")
    } else {
        pholix_ui::t!("update.cancel")
    };
    buttons.child(pholix_ui::tap_button(
        cancel,
        "update-cancel".to_owned(),
        theme,
        pholix_ui::Tap::UpdateCancel,
    ))
}

/// 各阶段主按钮的文案；没有主操作时为 `None`。
fn update_confirm_label(stage: UpdateStage) -> Option<&'static str> {
    match stage {
        UpdateStage::Available => Some(pholix_ui::t!("update.confirm")),
        UpdateStage::Ready => Some(pholix_ui::t!("update.install")),
        UpdateStage::Failed => Some(pholix_ui::t!("update.retry")),
        _ => None,
    }
}

/// 安装动作的对外地址：动作自带地址优先，否则依次退回发布页与下载地址。
fn install_url(action: &InstallAction, page: &str, download: &str) -> String {
    if let InstallAction::OpenUrl(url) = action
        && !url.is_empty()
    {
        return url.clone();
    }
    if page.is_empty() {
        download.to_owned()
    } else {
        page.to_owned()
    }
}

/// 执行平台安装动作，错误统一成字符串。
fn run_install(action: &InstallAction, url: &str, tx: &mut Tx) -> Result<(), String> {
    match action {
        InstallAction::OpenPath(path) => tx.open_path(path).map_err(|error| format!("{error}")),
        InstallAction::InstallApk(path) => pholix_platform::install_package(path),
        InstallAction::OpenUrl(_) => tx.open_url(url).map_err(|error| format!("{error}")),
    }
}

/// 网页解析进行中的播放页：系统 WebView 铺满内容区，上面只有一行状态。
fn parse_view(job: &crate::webparse::WebParse, dark: bool) -> El {
    let t = tok::theme(dark);
    let mut page = col()
        .key("parse-page")
        .w_full()
        .h_full()
        .fill(t.bg)
        .gap(8.0)
        .px(16.0)
        .py(16.0)
        .child(
            text(pholix_ui::t!("player.parsing").to_owned())
                .font(type_::BODY)
                .color(t.text_secondary),
        );
    if let Some(overlay) = job.overlay() {
        page = page.child(
            el().key("parse-webview-host")
                .w_full()
                .h_full()
                .child(overlay),
        );
    }
    page
}

/// 播放页标题：曲名优先，有独立艺人时拼成「曲名 · 艺人」。
fn player_title(state: &AppState) -> String {
    if state.player_title.is_empty() {
        return pholix_ui::t!("player.title").to_owned();
    }
    if state.player_artist.is_empty() || state.player_artist == state.player_title {
        return state.player_title.clone();
    }
    format!("{} · {}", state.player_title, state.player_artist)
}

/// 播放页状态行：媒体状态、进度、音量、倍速，再叠加字幕与拖动提示。
fn player_status(state: &AppState, clip: &Player) -> String {
    let mut status = player_status_base(clip);
    if let Some(track) = player_subtitle_track(state) {
        status.push_str(&track);
    }
    if !state.subtitle_note.is_empty() {
        status.push_str(&format!(" · {}", state.subtitle_note));
    }
    if let Some(preview) = state.scrub_preview.or(state.seek_preview) {
        status.push_str(&format!("  → {preview:.0}s"));
    }
    status
}

fn player_status_base(clip: &Player) -> String {
    format!(
        "{:?}  {:.0}s / {}  {} {:.0}%  {:.2}x{}",
        clip.state(),
        clip.time(),
        clip.duration().map_or_else(
            || pholix_ui::t!("player.live").to_owned(),
            |value| format!("{value:.0}s")
        ),
        pholix_ui::t!("player.volume"),
        clip.volume() * 100.0,
        clip.rate(),
        if clip.muted() {
            format!("  {}", pholix_ui::t!("player.muted"))
        } else {
            String::new()
        }
    )
}

/// 当前字幕轨的名称与延迟，跟在状态行后面。
fn player_subtitle_track(state: &AppState) -> Option<String> {
    let sub = state
        .sub_tracks
        .get(state.sub_index)
        .filter(|_| state.subtitle_on && !state.subtitles.is_empty())?;
    if state.subtitle_delay.abs() < f64::EPSILON {
        return Some(format!(
            " · {}",
            pholix_ui::tf!("player.subtitle_track", ("name", &sub.name))
        ));
    }
    Some(format!(
        " · {}",
        pholix_ui::tf!(
            "player.subtitle_delay",
            ("name", &sub.name),
            ("delay", &format!("{:+.1}s", state.subtitle_delay))
        )
    ))
}

/// 选集/线路浮层入口；直播或非详情来源时没有。
fn player_picker_controls(state: &AppState, theme: &pholix_ui::Theme) -> Option<El> {
    (state.detail.is_some() && !state.player_from_live && state.player_back == Screen::Detail).then(
        || {
            row()
                .key("player-picker-controls")
                .flex_wrap()
                .w_full()
                .gap(8.0)
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("detail.picker_episode"),
                    "player-episodes".to_owned(),
                    theme,
                    pholix_ui::Tap::PlayerEpisodes,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.lines"),
                    "player-lines".to_owned(),
                    theme,
                    pholix_ui::Tap::PlayerLines,
                ))
                .child(pholix_ui::tap_button(
                    if state.rev_sort {
                        pholix_ui::t!("player.episodes_asc")
                    } else {
                        pholix_ui::t!("player.episodes_desc")
                    },
                    "player-rev-sort".to_owned(),
                    theme,
                    pholix_ui::Tap::PlayerRevSort,
                ))
                .child(pholix_ui::tap_button(
                    if state.rev_play {
                        pholix_ui::t!("player.play_asc")
                    } else {
                        pholix_ui::t!("player.play_desc")
                    },
                    "player-rev-play".to_owned(),
                    theme,
                    pholix_ui::Tap::PlayerRevPlay,
                ))
        },
    )
}
fn player_view(state: &AppState, dark: bool) -> El {
    let theme = pholix_ui::Theme::new(dark, &state.taps);
    let t = tok::theme(dark);
    let title = player_title(state);
    if state.pending.is_some() {
        return loading(&theme, pholix_ui::t!("player.title"));
    }
    let Some(clip) = state.media.as_ref() else {
        let message = state
            .error
            .as_deref()
            .unwrap_or(pholix_ui::t!("player.no_source"));
        return status_page(
            &theme,
            pholix_ui::t!("player.title"),
            message,
            "player-error",
        );
    };
    let status = player_status(state, clip);
    let subtitle = state.subtitle_at(clip.time()).to_owned();
    let fit = player_fit(state.scale_mode());
    let subtitle_style = subtitle_style(
        state.settings.subtitle_size(),
        state.subtitle_font_family.as_deref(),
    );
    let subtitle_top = (PLAYER_STAGE_HEIGHT
        - f32::from(state.settings.subtitle_bottom())
        - subtitle_style.line_px())
    .max(0.0);
    let picker_controls = player_picker_controls(state, &theme);
    let mut body = col()
        .key("player")
        .gap(8.0)
        .child(
            el().key("player-stage")
                .w_full()
                .h(PLAYER_STAGE_HEIGHT)
                .radius(8.0)
                .fill(Color::BLACK)
                .on_drag(player_drag)
                .child(el().key("player-video").w_full().h_full().video(clip, fit))
                .child(
                    el().key("player-subtitle-layer")
                        .absolute(0.0, subtitle_top)
                        .w_full()
                        .center()
                        .child(
                            text(subtitle)
                                .key("player-subtitle")
                                .font(subtitle_style)
                                .color(t.text),
                        ),
                )
                .child(if state.danmaku_on {
                    danmaku_layer(
                        &state.danmaku,
                        &state.danmaku_lanes,
                        clip.time(),
                        PLAYER_STAGE_HEIGHT,
                        DanmakuView {
                            scale: state.settings.danmaku_scale(),
                            alpha: state.settings.danmaku_alpha(),
                            seconds: f64::from(state.settings.danmaku_seconds()),
                            show_scroll: state.settings.danmaku_show_scroll(),
                            show_top: state.settings.danmaku_show_top(),
                            show_bottom: state.settings.danmaku_show_bottom(),
                            family: state
                                .danmaku_font_family
                                .as_deref()
                                .map(tok::Family::intern),
                        },
                    )
                } else {
                    el().key("player-danmaku-layer")
                }),
        )
        .child(
            el().key("player-scrub")
                .w_full()
                .h(24.0)
                .role("slider")
                .label(pholix_ui::t!("player.scrub_label"))
                .range_value(
                    state.scrub_preview.unwrap_or_else(|| clip.time()),
                    0.0,
                    clip.duration().unwrap_or(0.0).max(1e-6),
                )
                .range_step(
                    clip.duration()
                        .map_or(1.0, |duration| (duration / 20.0).clamp(0.1, 5.0)),
                )
                .a11y_value(scrub_line(
                    state.scrub_preview.unwrap_or_else(|| clip.time()),
                    clip.duration(),
                ))
                .on_step(|state: &mut AppState, steps: i32, _: &mut Tx| {
                    let Some(clip) = state.media.as_ref() else {
                        return;
                    };
                    let Some(duration) = clip.duration().filter(|duration| *duration > 0.0) else {
                        return;
                    };
                    let step = (duration / 20.0).clamp(0.1, 5.0);
                    clip.seek((clip.time() + f64::from(steps) * step).clamp(0.0, duration));
                })
                .on_set_value(|state: &mut AppState, value: f64, _: &mut Tx| {
                    if let Some(clip) = state.media.as_ref() {
                        clip.seek(value);
                    }
                })
                .on_drag(player_scrub_drag)
                .child(
                    text(scrub_line(
                        state.scrub_preview.unwrap_or_else(|| clip.time()),
                        clip.duration(),
                    ))
                    .key("player-scrub-text")
                    .font(type_::LABEL)
                    .color(t.text),
                ),
        )
        .child(
            row()
                .key("player-controls")
                .flex_wrap()
                .w_full()
                .gap(8.0)
                .child(pholix_ui::tap_button(
                    if state.player_from_live {
                        pholix_ui::t!("player.prev_channel")
                    } else {
                        pholix_ui::t!("player.prev_episode")
                    },
                    "player-prev".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerPrev,
                ))
                .child(pholix_ui::tap_button(
                    if clip.state() == rune::PlayerState::Playing {
                        pholix_ui::t!("player.pause")
                    } else {
                        pholix_ui::t!("player.resume")
                    },
                    "player-toggle".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerToggle,
                ))
                .child(pholix_ui::tap_button(
                    if state.player_from_live {
                        pholix_ui::t!("player.next_channel")
                    } else {
                        pholix_ui::t!("player.next_episode")
                    },
                    "player-next".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerNext,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.share"),
                    "player-share".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerShare,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.audio_effect"),
                    "player-audio-effect".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerAudioEffect,
                )),
        )
        .child({
            let mut switch_controls = row()
                .key("player-switch-controls")
                .flex_wrap()
                .w_full()
                .gap(8.0)
                .child(pholix_ui::tap_button(
                    if state.subtitle_on {
                        pholix_ui::t!("player.subtitle_on")
                    } else {
                        pholix_ui::t!("player.subtitle_off")
                    },
                    "player-subtitle-toggle".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerSubtitle,
                ))
                .child(pholix_ui::tap_button(
                    &state
                        .subtitle_track_label()
                        .unwrap_or_else(|| pholix_ui::t!("player.subtitle_tracks").to_owned()),
                    "player-subtitle-track".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerSubtitleTrack,
                ))
                .child(pholix_ui::tap_button(
                    if state.danmaku_on {
                        pholix_ui::t!("player.danmaku_on")
                    } else {
                        pholix_ui::t!("player.danmaku_off")
                    },
                    "player-danmaku-toggle".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerDanmaku,
                ))
                .child(pholix_ui::tap_button(
                    scale_label(state.scale_mode()),
                    "player-scale-toggle".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerScale,
                ))
                .child(pholix_ui::tap_button(
                    if state.media.as_ref().is_some_and(rune::Player::muted) {
                        pholix_ui::t!("player.unmute")
                    } else {
                        pholix_ui::t!("player.mute")
                    },
                    "player-mute".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerMute,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.slower"),
                    "player-slower".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerSlower,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.faster"),
                    "player-faster".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerFaster,
                ));
            if let Some(label) = state.danmaku_track_label() {
                switch_controls = switch_controls.child(pholix_ui::tap_button(
                    &label,
                    "player-danmaku-track".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerDanmakuTrack,
                ));
            }
            if !state.player_from_live {
                switch_controls = switch_controls.child(pholix_ui::tap_button(
                    pholix_ui::t!("danmaku_search.title"),
                    "player-danmaku-search".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerDanmakuSearch,
                ));
            }
            switch_controls
        })
        .child(
            row()
                .key("player-subtitle-controls")
                .flex_wrap()
                .w_full()
                .gap(8.0)
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.local_subtitle"),
                    "player-local-subtitle".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerLocalSubtitle,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.export_subtitle"),
                    "player-subtitle-export".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerSubtitleExport,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.translate_subtitle"),
                    "player-subtitle-translate".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerSubtitleTranslate,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.subtitle_earlier"),
                    "player-subtitle-earlier".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerSubtitleEarlier,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.subtitle_later"),
                    "player-subtitle-later".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerSubtitleLater,
                )),
        )
        .child(
            row()
                .key("player-skip-controls")
                .flex_wrap()
                .w_full()
                .gap(8.0)
                .child(pholix_ui::tap_button(
                    &skip_label(
                        pholix_ui::t!("player.opening"),
                        pholix_ui::t!("player.opening_auto"),
                        state.skip_opening,
                    ),
                    "player-opening".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerOpening,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.opening_reset"),
                    "player-opening-reset".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerOpeningReset,
                ))
                .child(pholix_ui::tap_button(
                    &skip_label(
                        pholix_ui::t!("player.ending"),
                        pholix_ui::t!("player.ending_auto"),
                        state.skip_ending,
                    ),
                    "player-ending".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerEnding,
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.ending_reset"),
                    "player-ending-reset".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerEndingReset,
                )),
        )
        .child(
            row()
                .key("player-frame-controls")
                .flex_wrap()
                .w_full()
                .gap(8.0)
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.prev_frame"),
                    "player-step-back".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerStep(-1),
                ))
                .child(pholix_ui::tap_button(
                    pholix_ui::t!("player.next_frame"),
                    "player-step-forward".to_owned(),
                    &theme,
                    pholix_ui::Tap::PlayerStep(1),
                ))
                .child(
                    if clip.can_enter_picture_in_picture() || clip.is_picture_in_picture() {
                        pholix_ui::tap_button(
                            if clip.is_picture_in_picture() {
                                pholix_ui::t!("player.exit_pip")
                            } else {
                                pholix_ui::t!("player.pip")
                            },
                            "player-pip".to_owned(),
                            &theme,
                            pholix_ui::Tap::PlayerPip,
                        )
                    } else {
                        el()
                    },
                ),
        )
        .child(
            text(title)
                .key("player-title")
                .w_full()
                .wrap()
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(
            text(status)
                .key("player-status")
                .w_full()
                .wrap()
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
    if let Some(controls) = picker_controls {
        body = body.child(controls);
    }
    body = body.child(
        text(pholix_ui::t!("player.help"))
            .key("player-help")
            .w_full()
            .wrap()
            .font(type_::LABEL)
            .color(t.text_secondary),
    );
    pholix_ui::page(pholix_ui::t!("player.title"), &theme, body)
}

fn on_key(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    let handled = on_key_inner(state, event, tx);
    if handled {
        reveal_selection(state, tx);
    }
    handled
}

/// 遥控器移动选中项后把它滚进视口；列表超过一屏时仍能看到焦点。
fn reveal_selection(state: &AppState, tx: &mut Tx) {
    let key = match state.screen {
        Screen::Home
        | Screen::Browse
        | Screen::List
        | Screen::Detail
        | Screen::Live
        | Screen::Epg => selection_key_pages(state),
        Screen::History | Screen::Favorites | Screen::Search => selection_key_library(state),
        Screen::Settings
        | Screen::SubtitleServices
        | Screen::TranslationServices
        | Screen::Cast => selection_key_services(state),
        _ => selection_key_overlay(state),
    };
    if let Some(key) = key {
        tx.scroll_into_view(key);
    }
}

fn selection_key_pages(state: &AppState) -> Option<String> {
    match state.screen {
        Screen::Home => match state.home_menu {
            Some(index) => Some(format!("home-menu-{index}")),
            None => state
                .home
                .cursor()
                .selected()
                .map(|index| format!("site-{index}")),
        },
        Screen::Browse => state.browse.selection_key(),
        Screen::List => state.list.as_ref().and_then(ListState::selection_key),
        Screen::Detail => state.detail.as_ref().and_then(DetailState::selection_key),
        Screen::Live => state.live.as_ref().and_then(LiveState::selection_key),
        _ => state.epg_state.as_ref().and_then(EpgState::selection_key),
    }
}

fn selection_key_library(state: &AppState) -> Option<String> {
    match state.screen {
        Screen::History => state
            .history_state
            .as_ref()
            .and_then(HistoryState::selection_key),
        Screen::Favorites => state
            .favorites_state
            .as_ref()
            .and_then(FavoritesState::selection_key),
        _ => state.search.as_ref().and_then(SearchState::selection_key),
    }
}

fn selection_key_services(state: &AppState) -> Option<String> {
    match state.screen {
        Screen::Settings => state
            .plugins
            .as_ref()
            .and_then(PluginsState::selection_key)
            .or_else(|| state.settings.selection_key()),
        Screen::SubtitleServices => state
            .subtitle_services
            .as_ref()
            .and_then(SubtitleServicesState::selection_key),
        Screen::TranslationServices => state
            .translation_services
            .as_ref()
            .and_then(TranslationServicesState::selection_key),
        _ => state.cast.selection_key(),
    }
}

fn selection_key_overlay(state: &AppState) -> Option<String> {
    match state.screen {
        Screen::Picker => match (state.picker, state.detail.as_ref()) {
            (Some(PickerKind::Flag), Some(detail)) => detail
                .selected_flag_index()
                .map(|index| format!("flag-{index}")),
            (Some(PickerKind::Episode), Some(detail)) => detail
                .selected_episode_index()
                .map(|index| format!("episode-{index}")),
            _ => None,
        },
        _ => state
            .danmaku_search_page
            .as_ref()
            .and_then(DanmakuSearchState::selection_key),
    }
}

/// 翻译服务列表的 Shift+↑/↓ 手动排序步长。
fn translation_reorder_delta(event: &KeyEvent) -> Option<isize> {
    if !event.mods.shift {
        return None;
    }
    match event.key {
        Key::Up => Some(-1),
        Key::Down => Some(1),
        _ => None,
    }
}

/// Key::Down 在各屏幕上的移动。
fn key_down(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Home
        | Screen::Browse
        | Screen::List
        | Screen::Detail
        | Screen::Live
        | Screen::Epg
        | Screen::Picker => key_down_pages(state),
        Screen::History | Screen::Favorites | Screen::Search | Screen::DanmakuSearch => {
            key_down_library(state)
        }
        Screen::Settings | Screen::AudioEffect | Screen::Dialog => key_down_settings(state),
        _ => key_down_rest(state),
    }
}

fn key_down_pages(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Home => state.home_down(),
        Screen::Browse => state.browse.move_down(),
        Screen::List => state.list.as_mut().is_some_and(ListState::move_down),
        Screen::Detail => state
            .detail
            .as_mut()
            .is_some_and(|detail| detail.move_episode(true)),
        Screen::Live => state
            .live
            .as_mut()
            .is_some_and(|live| live.move_channel(true)),
        Screen::Epg => state.epg_state.as_mut().is_some_and(EpgState::move_down),
        _ => match state.picker {
            Some(PickerKind::Episode) => state
                .detail
                .as_mut()
                .is_some_and(|detail| detail.move_episode(true)),
            Some(PickerKind::Flag) => state
                .detail
                .as_mut()
                .is_some_and(|detail| detail.move_flag(true)),
            None => false,
        },
    }
}

fn key_down_library(state: &mut AppState) -> bool {
    match state.screen {
        Screen::History => state
            .history_state
            .as_mut()
            .is_some_and(HistoryState::move_down),
        Screen::Favorites => state
            .favorites_state
            .as_mut()
            .is_some_and(FavoritesState::move_down),
        Screen::Search => state.search.as_mut().is_some_and(SearchState::move_down),
        _ => state
            .danmaku_search_page
            .as_mut()
            .is_some_and(DanmakuSearchState::move_down),
    }
}

fn key_down_settings(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Settings => state.settings.move_down(),
        Screen::AudioEffect => state.audio_effect_move(1),
        _ => state
            .dialog
            .as_mut()
            .is_some_and(|dialog| dialog.move_focus(1)),
    }
}

fn key_down_rest(state: &mut AppState) -> bool {
    match state.screen {
        Screen::SubtitleServices => state
            .subtitle_services
            .as_mut()
            .is_some_and(SubtitleServicesState::move_down),
        Screen::TranslationServices => state
            .translation_services
            .as_mut()
            .is_some_and(TranslationServicesState::move_down),
        Screen::Cast => state.cast.move_down(),
        Screen::Player => state.adjust_player_volume(-0.1),
        _ => false,
    }
}

/// Key::Up 在各屏幕上的移动。
fn key_up(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Home
        | Screen::Browse
        | Screen::List
        | Screen::Detail
        | Screen::Live
        | Screen::Epg
        | Screen::Picker => key_up_pages(state),
        Screen::History | Screen::Favorites | Screen::Search | Screen::DanmakuSearch => {
            key_up_library(state)
        }
        Screen::Settings | Screen::AudioEffect | Screen::Dialog => key_up_settings(state),
        _ => key_up_rest(state),
    }
}

fn key_up_pages(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Home => state.home_up(),
        Screen::Browse => state.browse.move_up(),
        Screen::List => state.list.as_mut().is_some_and(ListState::move_up),
        Screen::Detail => state
            .detail
            .as_mut()
            .is_some_and(|detail| detail.move_episode(false)),
        Screen::Live => state
            .live
            .as_mut()
            .is_some_and(|live| live.move_channel(false)),
        Screen::Epg => state.epg_state.as_mut().is_some_and(EpgState::move_up),
        _ => match state.picker {
            Some(PickerKind::Episode) => state
                .detail
                .as_mut()
                .is_some_and(|detail| detail.move_episode(false)),
            Some(PickerKind::Flag) => state
                .detail
                .as_mut()
                .is_some_and(|detail| detail.move_flag(false)),
            None => false,
        },
    }
}

fn key_up_library(state: &mut AppState) -> bool {
    match state.screen {
        Screen::History => state
            .history_state
            .as_mut()
            .is_some_and(HistoryState::move_up),
        Screen::Favorites => state
            .favorites_state
            .as_mut()
            .is_some_and(FavoritesState::move_up),
        Screen::Search => state.search.as_mut().is_some_and(SearchState::move_up),
        _ => state
            .danmaku_search_page
            .as_mut()
            .is_some_and(DanmakuSearchState::move_up),
    }
}

fn key_up_settings(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Settings => state.settings.move_up(),
        Screen::AudioEffect => state.audio_effect_move(-1),
        _ => state
            .dialog
            .as_mut()
            .is_some_and(|dialog| dialog.move_focus(-1)),
    }
}

fn key_up_rest(state: &mut AppState) -> bool {
    match state.screen {
        Screen::SubtitleServices => state
            .subtitle_services
            .as_mut()
            .is_some_and(SubtitleServicesState::move_up),
        Screen::TranslationServices => state
            .translation_services
            .as_mut()
            .is_some_and(TranslationServicesState::move_up),
        Screen::Cast => state.cast.move_up(),
        Screen::Player => state.adjust_player_volume(0.1),
        _ => false,
    }
}

/// Key::Right 在各屏幕上的移动。
fn key_right(state: &mut AppState) -> bool {
    key_horizontal(state, Dir::Next)
}

/// Key::Left 在各屏幕上的移动。
fn key_left(state: &mut AppState) -> bool {
    key_horizontal(state, Dir::Prev)
}

/// 左右方向；符号与命名只在这里定死，调用处只给方向。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dir {
    Next,
    Prev,
}

impl Dir {
    const fn is_next(self) -> bool {
        matches!(self, Dir::Next)
    }

    const fn step(self) -> i32 {
        match self {
            Dir::Next => 1,
            Dir::Prev => -1,
        }
    }

    const fn offset(self) -> isize {
        match self {
            Dir::Next => 1,
            Dir::Prev => -1,
        }
    }
}

fn key_horizontal(state: &mut AppState, dir: Dir) -> bool {
    match state.screen {
        Screen::Browse => key_horizontal_browse(state, dir),
        Screen::Detail | Screen::Picker => key_horizontal_flag(state, dir),
        Screen::Live => key_horizontal_live(state, dir),
        Screen::Settings | Screen::AudioEffect | Screen::TranslationServices | Screen::Dialog => {
            key_horizontal_settings(state, dir)
        }
        Screen::Player => key_horizontal_player(state, dir),
        _ => false,
    }
}

/// 分类页只有左键有作用：在筛选取值之间移动。
fn key_horizontal_browse(state: &mut AppState, dir: Dir) -> bool {
    if dir.is_next() {
        return false;
    }
    state.browse.move_value(false)
}

/// 详情与选集浮层的线路切换。
fn key_horizontal_flag(state: &mut AppState, dir: Dir) -> bool {
    if state.screen == Screen::Detail {
        return state
            .detail
            .as_mut()
            .is_some_and(|detail| detail.move_flag(dir.is_next()));
    }
    if state.picker != Some(PickerKind::Flag) {
        return false;
    }
    state
        .detail
        .as_mut()
        .is_some_and(|detail| detail.move_flag(dir.is_next()))
}

/// 直播分组切换后要重排封面。
fn key_horizontal_live(state: &mut AppState, dir: Dir) -> bool {
    let moved = state
        .live
        .as_mut()
        .is_some_and(|live| live.move_group(dir.is_next()));
    if moved {
        state.reset_covers();
        state.queue_live_covers();
    }
    moved
}

/// 设置族的取值循环。
fn key_horizontal_settings(state: &mut AppState, dir: Dir) -> bool {
    match state.screen {
        Screen::Settings => state.settings.cycle(dir.step()) && state.handle_settings_action(),
        Screen::AudioEffect => state.audio_effect_step(dir.step()),
        Screen::TranslationServices => {
            state
                .translation_services
                .as_mut()
                .is_some_and(|page| page.cycle(dir.step()))
                && state.sync_translation_services_settings()
        }
        _ => state
            .dialog
            .as_mut()
            .is_some_and(|dialog| dialog.cycle_focused(dir.offset())),
    }
}

/// 暂停时逐帧步进，播放时前后跳一分钟。
fn key_horizontal_player(state: &mut AppState, dir: Dir) -> bool {
    state.media.as_ref().is_some_and(|clip| {
        if !clip.is_playing() && !clip.is_audio() {
            clip.step(dir.step());
        } else {
            clip.seek((clip.time() + f64::from(dir.step()) * 60.0).max(0.0));
        }
        true
    })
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
fn on_key_inner(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> bool {
    if let Some(handled) = key_exclusive(state, event, tx) {
        return handled;
    }
    if let Some(handled) = key_player_overlay(state, event) {
        return handled;
    }
    match &event.key {
        Key::Down => key_down(state),
        Key::Up => key_up(state),
        Key::Right => key_right(state),
        Key::Left => key_left(state),
        Key::Enter => state.activate(),
        Key::Delete => state.delete_selected(),
        Key::Escape => state.back(),
        Key::PageDown => key_page_down(state),
        Key::PageUp => key_page_up(state),
        Key::Tab => key_tab(state),
        Key::Text(key) => key_text(state, key),
        _ => false,
    }
}

/// 独占屏幕（更新页、站点选择、插件、翻译服务排序）的按键。`None` 表示不归它们管。
fn key_exclusive(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    if let Some(handled) = key_update(state, event, tx) {
        return Some(handled);
    }
    if let Some(handled) = key_depot(state, event) {
        return Some(handled);
    }
    if let Some(handled) = key_plugins(state, event) {
        return Some(handled);
    }
    key_translation_order(state, event)
}

fn key_update(state: &mut AppState, event: &KeyEvent, tx: &mut Tx) -> Option<bool> {
    if state.screen != Screen::Update {
        return None;
    }
    match &event.key {
        Key::Enter => Some(state.update_confirm(tx)),
        Key::Escape => Some(state.close_update()),
        _ => None,
    }
}

fn key_depot(state: &mut AppState, event: &KeyEvent) -> Option<bool> {
    if state.screen != Screen::Home || state.depot.is_none() {
        return None;
    }
    match &event.key {
        Key::Down => Some(state.depot.as_mut().is_some_and(DepotState::move_down)),
        Key::Up => Some(state.depot.as_mut().is_some_and(DepotState::move_up)),
        Key::Enter => Some(state.open_depot()),
        _ => None,
    }
}

fn key_plugins(state: &mut AppState, event: &KeyEvent) -> Option<bool> {
    if state.screen != Screen::Settings || state.plugins.is_none() {
        return None;
    }
    match &event.key {
        Key::Down => Some(state.plugins.as_mut().is_some_and(PluginsState::move_down)),
        Key::Up => Some(state.plugins.as_mut().is_some_and(PluginsState::move_up)),
        Key::Enter | Key::Delete => Some(state.clear_selected_plugin()),
        Key::Escape => Some(state.back()),
        _ => None,
    }
}

fn key_translation_order(state: &mut AppState, event: &KeyEvent) -> Option<bool> {
    if state.screen != Screen::TranslationServices {
        return None;
    }
    let delta = translation_reorder_delta(event)?;
    state.move_translation_service(delta);
    Some(true)
}

/// 播放页叠加层：直播换线、媒体键。`None` 表示继续走通用分派。
fn key_player_overlay(state: &mut AppState, event: &KeyEvent) -> Option<bool> {
    if state.screen != Screen::Player {
        return None;
    }
    if state.player_from_live {
        match &event.key {
            Key::Left => return Some(state.cycle_live_line(false)),
            Key::Right => return Some(state.cycle_live_line(true)),
            Key::Media(MediaKey::Next | MediaKey::Previous)
                if state.step_episode(matches!(event.key, Key::Media(MediaKey::Next))) =>
            {
                return Some(true);
            }
            _ => {}
        }
    }
    let clip = state.media.as_ref()?;
    match &event.key {
        Key::Media(MediaKey::PlayPause) => {
            toggle_playback(state);
            Some(true)
        }
        Key::Media(MediaKey::Play) => {
            clip.play();
            Some(true)
        }
        Key::Media(MediaKey::Pause) => {
            clip.pause();
            Some(true)
        }
        Key::Media(MediaKey::Stop) => {
            clip.pause();
            clip.seek(0.0);
            Some(true)
        }
        Key::Media(MediaKey::Next | MediaKey::FastForward) => {
            clip.seek(clip.time() + 10.0);
            Some(true)
        }
        Key::Media(MediaKey::Previous | MediaKey::Rewind) => {
            clip.seek((clip.time() - 10.0).max(0.0));
            Some(true)
        }
        _ => None,
    }
}

fn key_tab(state: &mut AppState) -> bool {
    match state.screen {
        Screen::Live => state.switch_live_source(1),
        _ => false,
    }
}

/// 字符键按屏幕分派；未定义字符键快捷键的屏幕返回 `false`。
fn key_text(state: &mut AppState, key: &str) -> bool {
    match state.screen {
        Screen::Player => key_player_text(state, key),
        Screen::Home => key_home_text(state, key),
        Screen::Detail => key.eq_ignore_ascii_case("f") && state.toggle_favorite(),
        Screen::Live => key_live_text(state, key),
        _ => false,
    }
}

fn key_home_text(state: &mut AppState, key: &str) -> bool {
    match key.to_ascii_lowercase().as_str() {
        "l" => state.open_live(),
        "h" => state.open_history(),
        "s" => state.open_search(),
        "f" => state.open_favorites(),
        "g" => state.open_settings(),
        _ => false,
    }
}

fn key_live_text(state: &mut AppState, key: &str) -> bool {
    match key.to_ascii_lowercase().as_str() {
        "f" => state.toggle_live_favorite(),
        "e" => state.open_epg(),
        _ => false,
    }
}

/// 播放页字符键：节奏与跳转用符号，其余字母交给分组处理。
fn key_player_text(state: &mut AppState, key: &str) -> bool {
    match key {
        "[" => state.change_rate(-0.25),
        "]" => state.change_rate(0.25),
        "," => media_step(state, -1),
        "." => media_step(state, 1),
        "0" => media_seek(state, 0.0),
        _ => key_player_letter(state, key),
    }
}

fn key_player_letter(state: &mut AppState, key: &str) -> bool {
    match key.to_ascii_lowercase().as_str() {
        "s" | "n" | "c" | "z" | "x" | "v" | "d" | "b" => key_subtitle_controls(state, key),
        _ => key_play_options(state, key),
    }
}

fn key_subtitle_controls(state: &mut AppState, key: &str) -> bool {
    match key.to_ascii_lowercase().as_str() {
        "s" => {
            state.search_subtitles();
            true
        }
        "n" => {
            state.search_more_subtitles();
            true
        }
        "c" => state.cycle_subtitle(),
        "z" => subtitle_delay(state, -0.5),
        "x" => subtitle_delay(state, 0.5),
        "v" => toggle_play_pref(state, PlayPref::Subtitle),
        "d" => toggle_play_pref(state, PlayPref::Danmaku),
        "b" => state.open_danmaku_search(),
        _ => false,
    }
}

fn key_play_options(state: &mut AppState, key: &str) -> bool {
    match key.to_ascii_lowercase().as_str() {
        "a" => state.cycle_scale(),
        "p" => state.toggle_picture_in_picture(),
        "m" => toggle_mute(state),
        "e" => state.open_picker(PickerKind::Episode),
        "l" => state.open_picker(PickerKind::Flag),
        "o" => state.mark_opening(),
        "i" => state.mark_ending(),
        "r" => state.toggle_rev_sort(),
        "t" => state.toggle_rev_play(),
        _ => false,
    }
}

/// 播放偏好里可用单键翻转的两项。
#[derive(Clone, Copy)]
enum PlayPref {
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

fn subtitle_delay(state: &mut AppState, delta: f64) -> bool {
    state.adjust_subtitle_delay(delta);
    true
}

fn media_step(state: &AppState, delta: i32) -> bool {
    if let Some(clip) = state.media.as_ref() {
        clip.step(delta);
    }
    true
}

fn media_seek(state: &AppState, position: f64) -> bool {
    if let Some(clip) = state.media.as_ref() {
        clip.seek(position);
    }
    true
}

fn toggle_mute(state: &AppState) -> bool {
    let Some(clip) = state.media.as_ref() else {
        return false;
    };
    clip.set_muted(!clip.muted());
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
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use pholix_core::model::Vod;
    use rune::{Env, Runtime};

    fn site(key: &str, name: &str) -> Site {
        Site {
            key: key.to_owned(),
            name: name.to_owned(),
            ..Site::default()
        }
    }

    fn category(id: &str, name: &str) -> Category {
        Category {
            type_id: id.to_owned(),
            type_name: name.to_owned(),
            ..Category::default()
        }
    }

    /// 无回调对话框：把 `tx` 接成 Reply 通道。
    fn parse_dialog(
        options: &str,
        tx: mpsc::Sender<Option<String>>,
    ) -> Result<DialogState, String> {
        let mut dialog = DialogState::parse(options, Screen::Home, false)?;
        dialog.link = Some(DialogLink::Reply(tx));
        Ok(dialog)
    }

    /// 回调式对话框：返回对话框与 UI 侧通道（指令发送端、回执发送端）。
    fn session_dialog(
        options: &str,
    ) -> (
        DialogState,
        mpsc::Receiver<DialogCommand>,
        mpsc::Sender<DialogOutcome>,
    ) {
        let (command_tx, command_rx) = mpsc::channel();
        let (outcome_tx, outcome_rx) = mpsc::channel();
        let mut dialog = DialogState::parse(options, Screen::Home, true).unwrap();
        dialog.link = Some(DialogLink::Session(DialogSessionState {
            commands: command_tx,
            outcomes: outcome_rx,
        }));
        (dialog, command_rx, outcome_tx)
    }

    #[test]
    fn dialog_collects_field_values_into_the_button_result() {
        let (tx, rx) = mpsc::channel();
        let mut dialog = parse_dialog(
            r#"{"title":"登录","message":"输入账号","inputs":[{"name":"user","label":"账号","value":"a"},{"name":"quality","type":"select","value":"720p","options":[{"value":"720p","label":"高清"},{"value":"1080p","label":"超清"}]}],"buttons":[{"id":"ok","label":"确定"}]}"#,
            tx,
        )
        .unwrap();
        dialog.fields[0].edit = TextEdit::new("bob");
        assert_eq!(dialog.fields[1].value_json(), "720p");
        dialog.cursor = dialog.fields.len();
        assert!(dialog.submit());
        let result: serde_json::Value = serde_json::from_str(&rx.recv().unwrap().unwrap()).unwrap();
        assert_eq!(result["button"], "ok");
        assert_eq!(result["values"]["user"], "bob");
        assert_eq!(result["values"]["quality"], "720p");
    }

    #[test]
    fn dialog_multiselect_toggles_and_submits_an_array() {
        let (tx, rx) = mpsc::channel();
        let mut dialog = parse_dialog(
            r#"{"inputs":[{"name":"tags","label":"标签","type":"multiselect","value":["a"],"options":[{"value":"a","label":"甲"},{"value":"b","label":"乙"}]}],"buttons":[{"id":"ok","label":"确定"}]}"#,
            tx,
        )
        .unwrap();
        assert_eq!(dialog.fields[0].checked, [true, false]);
        dialog.cursor = 0;
        assert!(dialog.activate());
        assert_eq!(dialog.fields[0].checked, [false, false]);
        dialog.fields[0].selected = 1;
        assert!(dialog.activate());
        assert_eq!(dialog.fields[0].checked, [false, true]);
        assert_eq!(dialog.fields[0].value_json(), serde_json::json!(["b"]));
        dialog.cursor = dialog.fields.len();
        assert!(dialog.submit());
        let result: serde_json::Value = serde_json::from_str(&rx.recv().unwrap().unwrap()).unwrap();
        assert_eq!(result["values"]["tags"], serde_json::json!(["b"]));
    }

    #[test]
    fn dialog_custom_buttons_are_not_duplicated() {
        let (tx, _rx) = mpsc::channel();
        let dialog = parse_dialog(r#"{"buttons":[{"id":"ok","label":"确定"}]}"#, tx).unwrap();
        assert_eq!(dialog.buttons.len(), 1);
    }

    #[test]
    fn dialog_renders_base64_images_and_rejects_other_sources() {
        const PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15,
            0, 1, 5, 1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        use base64::Engine as _;
        let inline = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(PNG)
        );
        let (tx, _rx) = mpsc::channel();
        let dialog =
            parse_dialog(&format!(r#"{{"title":"扫码","image":"{inline}"}}"#), tx).unwrap();
        assert!(dialog.image.is_some());
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.dialog = Some(dialog);
        state.screen = Screen::Dialog;
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("dialog-image").is_some(), "图片节点应渲染");
        for bad in ["https://img/1.png", "data:image/svg+xml,<svg/>"] {
            let (tx, _rx) = mpsc::channel();
            assert!(
                parse_dialog(&format!(r#"{{"title":"扫码","image":"{bad}"}}"#), tx).is_err(),
                "{bad}"
            );
        }
        let (tx, _rx) = mpsc::channel();
        let empty = parse_dialog(r#"{"image":""}"#, tx).unwrap();
        assert!(empty.image.is_none());
    }

    #[test]
    fn dialog_copyable_copies_the_message() {
        let (tx, _rx) = mpsc::channel();
        let dialog = parse_dialog(
            r#"{"message":"口令 ABC123","copyable":true,"buttons":[{"id":"ok","label":"确定"}]}"#,
            tx,
        )
        .unwrap();
        assert!(dialog.copyable);
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.dialog = Some(dialog);
        state.screen = Screen::Dialog;
        let clipboard = rune::clipboard::memory();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.use_clipboard(&clipboard);
        rt.poll = Some(poll);
        rt.frame(0.0);
        assert!(rt.find("dialog-copy").is_some(), "copyable 应显示复制按钮");
        rt.click("dialog-copy");
        rt.frame(0.1);
        assert_eq!(
            clipboard.text().map(|text| text.to_string()).as_deref(),
            Some("口令 ABC123")
        );
        for options in [
            r#"{"message":"x","copyable":"yes"}"#,
            r#"{"message":"x","copyable":1}"#,
        ] {
            let (tx, _rx) = mpsc::channel();
            assert!(parse_dialog(options, tx).is_err(), "{options}");
        }
        let (tx, _rx) = mpsc::channel();
        let no_message = parse_dialog(r#"{"copyable":true}"#, tx).unwrap();
        assert!(no_message.copyable);
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.dialog = Some(no_message);
        state.screen = Screen::Dialog;
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("dialog-copy").is_none(), "无消息不显示复制按钮");
    }

    #[test]
    fn dialog_renders_qrcode_with_tv_limits() {
        let (tx, _rx) = mpsc::channel();
        let dialog = parse_dialog(
            r#"{"title":"扫码登录","qrcode":"https://example.com/login"}"#,
            tx,
        )
        .unwrap();
        assert!(dialog.qrcode.is_some(), "缺省 220 应生成二维码");
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.dialog = Some(dialog);
        state.screen = Screen::Dialog;
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("dialog-qrcode").is_some(), "二维码节点应渲染");
        for size in ["0", "221", "1.5", "\"220\"", "-1"] {
            let (tx, _rx) = mpsc::channel();
            let options = format!(r#"{{"qrcode":"a","qrcodeSize":{size}}}"#);
            assert!(
                parse_dialog(&options, tx).is_err(),
                "qrcodeSize={size} 必须拒绝"
            );
        }
        let (tx, _rx) = mpsc::channel();
        let small = parse_dialog(r#"{"qrcode":"a","qrcodeSize":1}"#, tx).unwrap();
        assert!(small.qrcode.is_some(), "1 也合法");
        let (tx, _rx) = mpsc::channel();
        let empty = parse_dialog(r#"{"qrcode":""}"#, tx).unwrap();
        assert!(empty.qrcode.is_none());
    }

    #[test]
    fn dialog_cancel_button_returns_null() {
        let (tx, rx) = mpsc::channel();
        let mut dialog = parse_dialog(r#"{"title":"确认"}"#, tx).unwrap();
        assert!(dialog.move_focus(1));
        assert!(dialog.submit());
        assert!(rx.recv().unwrap().is_none());
    }

    #[test]
    fn dialog_rejects_invalid_buttons_types_and_limits() {
        for options in [
            r#"{"buttons":[{"id":"a","label":"1"},{"id":"b","label":"2"},{"id":"c","label":"3"},{"id":"d","label":"4"}]}"#,
            r#"{"buttons":[]}"#,
            r#"{"inputs":[{"name":"x","type":"color"}]}"#,
            r#"{"inputs":[{"name":"x","minLength":3,"maxLength":2}]}"#,
            r#"{"inputs":[{"name":"x","type":"select","value":"z","options":[{"value":"a","label":"甲"}]}]}"#,
            r#"{"inputs":[{"name":"x","type":"select","options":[]}]}"#,
            r#"{"inputs":[{"name":"x","required":"yes"}]}"#,
            r#"{"buttons":[{"id":"ok","label":"确定","close":false}]}"#,
        ] {
            let (tx, _rx) = mpsc::channel();
            assert!(parse_dialog(options, tx).is_err(), "{options}");
        }
    }

    #[test]
    fn dialog_validation_blocks_submit_until_limits_are_met() {
        let (tx, rx) = mpsc::channel();
        let mut dialog = parse_dialog(
            r#"{"inputs":[{"name":"user","label":"账号","required":true,"minLength":3,"maxLength":5},{"name":"tags","label":"标签","type":"multiselect","required":true,"minItems":2,"maxItems":2,"options":[{"value":"a","label":"甲"},{"value":"b","label":"乙"},{"value":"c","label":"丙"}]}],"buttons":[{"id":"ok","label":"确定"}]}"#,
            tx,
        )
        .unwrap();
        dialog.cursor = dialog.fields.len();
        assert!(dialog.submit());
        assert!(rx.try_recv().is_err());
        assert_eq!(dialog.cursor, 0);
        assert_eq!(
            dialog.error.as_deref(),
            Some(pholix_ui::tf!("dialog.err_required", ("label", &"账号")).as_str())
        );
        dialog.fields[0].edit = TextEdit::new("ab");
        dialog.cursor = dialog.fields.len();
        assert!(dialog.submit());
        assert_eq!(
            dialog.error.as_deref(),
            Some(
                pholix_ui::tf!(
                    "dialog.err_min",
                    ("label", &"账号"),
                    ("min", &3),
                    ("unit", &pholix_ui::t!("dialog.unit_chars"))
                )
                .as_str()
            )
        );
        dialog.fields[0].edit = TextEdit::new("bob");
        dialog.cursor = dialog.fields.len();
        assert!(dialog.submit());
        assert_eq!(
            dialog.error.as_deref(),
            Some(pholix_ui::tf!("dialog.err_required", ("label", &"标签")).as_str())
        );
        dialog.fields[1].checked = vec![true, false, false];
        dialog.cursor = dialog.fields.len();
        assert!(dialog.submit());
        assert_eq!(
            dialog.error.as_deref(),
            Some(
                pholix_ui::tf!(
                    "dialog.err_min",
                    ("label", &"标签"),
                    ("min", &2),
                    ("unit", &pholix_ui::t!("dialog.unit_items"))
                )
                .as_str()
            )
        );
        dialog.fields[1].checked = vec![true, true, true];
        dialog.cursor = dialog.fields.len();
        assert!(dialog.submit());
        assert_eq!(
            dialog.error.as_deref(),
            Some(
                pholix_ui::tf!(
                    "dialog.err_max",
                    ("label", &"标签"),
                    ("max", &2),
                    ("unit", &pholix_ui::t!("dialog.unit_items"))
                )
                .as_str()
            )
        );
        dialog.fields[1].checked = vec![true, true, false];
        dialog.cursor = dialog.fields.len();
        assert!(dialog.submit());
        let result: serde_json::Value = serde_json::from_str(&rx.recv().unwrap().unwrap()).unwrap();
        assert_eq!(result["values"]["user"], "bob");
        assert_eq!(result["values"]["tags"], serde_json::json!(["a", "b"]));
    }

    #[test]
    fn dialog_disabled_button_and_field_are_inert() {
        let (tx, rx) = mpsc::channel();
        let mut dialog = parse_dialog(
            r#"{"inputs":[{"name":"user","label":"账号","value":"a","enabled":false},{"name":"quality","type":"select","enabled":false,"options":[{"value":"720p","label":"高清"},{"value":"1080p","label":"超清"}]}],"buttons":[{"id":"ok","label":"确定","enabled":false},{"id":"cancel","label":"取消"}]}"#,
            tx,
        )
        .unwrap();
        assert!(!dialog.fields[0].enabled);
        assert!(!dialog.fields[0].toggle());
        assert!(!dialog.fields[1].cycle(1));
        assert_eq!(dialog.fields[1].value_json(), "720p");
        dialog.cursor = dialog.fields.len();
        assert!(dialog.submit());
        assert!(rx.try_recv().is_err());
        dialog.cursor = dialog.fields.len() + 1;
        assert!(dialog.submit());
        // TV 里自定义按钮都走正常提交，只有缺省「取消」直接返回 null。
        let result: serde_json::Value = serde_json::from_str(&rx.recv().unwrap().unwrap()).unwrap();
        assert_eq!(result["button"], "cancel");
    }

    #[test]
    fn dialog_nonclosing_button_requires_callback_and_validates_a_subset() {
        let options = r#"{"inputs":[{"name":"code","label":"验证码","required":true}],"buttons":[{"id":"refresh","label":"刷新","close":false,"validate":[]},{"id":"ok","label":"确定"}]}"#;
        assert!(DialogState::parse(options, Screen::Home, false).is_err());
        let (mut dialog, commands, _outcomes) = session_dialog(options);
        // 刷新按钮的 validate 为空：不校验必填项，直接发事件。
        dialog.cursor = dialog.fields.len();
        assert!(dialog.submit());
        let DialogCommand::Action(event) = commands.try_recv().unwrap() else {
            panic!("expected action");
        };
        let event: serde_json::Value = serde_json::from_str(&event).unwrap();
        assert_eq!(event["button"], "refresh");
        assert!(dialog.busy());
        // 处理中重复提交无效，也不重复发事件。
        assert!(dialog.submit());
        assert!(commands.try_recv().is_err());
        // 确定按钮仍校验必填项。
        let (mut dialog, commands, _outcomes) = session_dialog(options);
        dialog.cursor = dialog.fields.len() + 1;
        assert!(dialog.submit());
        assert!(commands.try_recv().is_err());
        assert_eq!(dialog.cursor, 0);
        assert_eq!(
            dialog.error.as_deref(),
            Some(pholix_ui::tf!("dialog.err_required", ("label", &"验证码")).as_str())
        );
        // validate 引用未知输入项在解析时报错。
        let bad = r#"{"inputs":[{"name":"code"}],"buttons":[{"id":"ok","label":"确定","validate":["missing"]}]}"#;
        assert!(DialogState::parse(bad, Screen::Home, true).is_err());
    }

    #[test]
    fn dialog_callback_patch_updates_fields_and_closes_on_request() {
        let (mut dialog, commands, outcomes) = session_dialog(
            r#"{"title":"验证码","inputs":[{"name":"code","label":"验证码","required":true}],"buttons":[{"id":"refresh","label":"刷新","close":false,"validate":[]},{"id":"ok","label":"确定"}]}"#,
        );
        dialog.cursor = dialog.fields.len();
        assert!(dialog.submit());
        let DialogCommand::Action(event) = commands.try_recv().unwrap() else {
            panic!("expected action");
        };
        assert!(event.contains("refresh"));
        outcomes
            .send(DialogOutcome::Patch(
                r#"{"message":"已刷新","values":{"code":"1234"},"errors":{"code":null},"inputs":[{"name":"code","enabled":false}],"buttons":[{"id":"refresh","enabled":false}],"close":false}"#.to_owned(),
            ))
            .unwrap();
        assert!(matches!(dialog.poll_session(), DialogPoll::Updated));
        assert_eq!(dialog.message, "已刷新");
        assert_eq!(dialog.fields[0].edit.text, "1234");
        assert!(!dialog.fields[0].enabled);
        assert!(!dialog.buttons[0].enabled);
        assert!(!dialog.busy());
        assert!(!dialog.finished());
        // 确定：回调返回补丁，默认 close 关闭并带回当前值。
        dialog.cursor = dialog.fields.len() + 1;
        assert!(dialog.submit());
        let DialogCommand::Action(event) = commands.try_recv().unwrap() else {
            panic!("expected action");
        };
        let event: serde_json::Value = serde_json::from_str(&event).unwrap();
        assert_eq!(event["button"], "ok");
        assert_eq!(event["values"]["code"], "1234");
        outcomes
            .send(DialogOutcome::Patch("{}".to_owned()))
            .unwrap();
        assert!(matches!(dialog.poll_session(), DialogPoll::Closed));
        let DialogCommand::Close(Some(result)) = commands.try_recv().unwrap() else {
            panic!("expected close with result");
        };
        let result: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(result["button"], "ok");
        assert_eq!(result["values"]["code"], "1234");
        assert!(dialog.finished());
    }

    #[test]
    fn dialog_callback_errors_keep_the_dialog_open_and_bad_patches_fail() {
        let (mut dialog, commands, outcomes) = session_dialog(
            r#"{"inputs":[{"name":"code","label":"验证码","required":true}],"buttons":[{"id":"ok","label":"确定"}]}"#,
        );
        dialog.fields[0].edit = TextEdit::new("12");
        dialog.cursor = 1;
        assert!(dialog.submit());
        let _ = commands.try_recv().unwrap();
        outcomes
            .send(DialogOutcome::Patch(
                r#"{"errors":{"code":"验证码错误"},"close":true}"#.to_owned(),
            ))
            .unwrap();
        assert!(matches!(dialog.poll_session(), DialogPoll::Updated));
        assert_eq!(dialog.fields[0].error.as_deref(), Some("验证码错误"));
        assert_eq!(dialog.cursor, 0);
        assert!(!dialog.finished());
        // 补丁引用未知输入项：把错误交回插件并关闭对话框。
        dialog.cursor = 1;
        assert!(dialog.submit());
        let _ = commands.try_recv().unwrap();
        outcomes
            .send(DialogOutcome::Patch(
                r#"{"values":{"missing":"x"}}"#.to_owned(),
            ))
            .unwrap();
        assert!(matches!(dialog.poll_session(), DialogPoll::Closed));
        let DialogCommand::Fail(message) = commands.try_recv().unwrap() else {
            panic!("expected fail");
        };
        assert!(
            message.contains(&pholix_ui::tf!(
                "dialog.err_unknown_field",
                ("name", &"missing")
            )),
            "{message}"
        );
        assert!(dialog.finished());
    }

    #[test]
    fn dialog_callback_failure_and_cancel_close_the_session() {
        let (mut dialog, commands, outcomes) =
            session_dialog(r#"{"buttons":[{"id":"ok","label":"确定"}]}"#);
        dialog.cursor = 0;
        assert!(dialog.submit());
        let _ = commands.try_recv().unwrap();
        outcomes
            .send(DialogOutcome::Failed("boom".to_owned()))
            .unwrap();
        assert!(matches!(dialog.poll_session(), DialogPoll::Closed));
        assert!(dialog.finished());

        let (mut dialog, commands, _outcomes) =
            session_dialog(r#"{"buttons":[{"id":"ok","label":"确定"}]}"#);
        assert!(dialog.cancel());
        let DialogCommand::Close(None) = commands.try_recv().unwrap() else {
            panic!("expected cancel");
        };
        assert!(dialog.finished());
    }

    #[test]
    fn callback_dialog_patch_close_restores_the_previous_screen() {
        let (dialog, _commands, outcomes) =
            session_dialog(r#"{"buttons":[{"id":"ok","label":"确定"}]}"#);
        let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
        state.dialog = Some(dialog);
        state.screen = Screen::Dialog;
        assert!(state.dialog_activate());
        assert_eq!(state.screen, Screen::Dialog);
        outcomes
            .send(DialogOutcome::Patch("{}".to_owned()))
            .unwrap();
        assert!(state.poll_dialog());
        assert_eq!(state.screen, Screen::Home);
        assert!(state.dialog.is_none());
    }

    #[test]
    fn dialog_cancelable_false_is_recorded() {
        let (tx, _rx) = mpsc::channel();
        let dialog = parse_dialog(r#"{"title":"确认","cancelable":false}"#, tx).unwrap();
        assert!(!dialog.cancelable);
    }

    #[test]
    fn clicking_a_dialog_button_closes_it_and_restores_the_previous_screen() {
        let (tx, _rx) = mpsc::channel();
        let dialog = parse_dialog(
            r#"{"title":"确认","message":"继续吗","buttons":[{"id":"ok","label":"继续"}]}"#,
            tx,
        )
        .unwrap();
        let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
        state.dialog = Some(dialog);
        state.screen = Screen::Dialog;
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        assert!(rt.find("dialog-button-0").is_some());
        rt.click("dialog-button-0");
        rt.frame(0.1);
        rt.frame(0.2);
        assert_eq!(rt.state.screen, Screen::Home);
        assert!(rt.state.dialog.is_none());
    }

    #[test]
    fn live_source_row_switches_to_the_next_config_source() {
        fn live(name: &str, channel: &str) -> pholix_live::model::Live {
            pholix_live::model::Live {
                name: name.to_owned(),
                groups: vec![pholix_live::model::Group {
                    name: "组".to_owned(),
                    channel: vec![pholix_live::model::Channel {
                        name: channel.to_owned(),
                        ..pholix_live::model::Channel::default()
                    }],
                    pass: String::new(),
                }],
                ..pholix_live::model::Live::default()
            }
        }
        let first = live("主源", "CCTV1");
        let second = live("备用", "湖南");
        let mut state = AppState {
            screen: Screen::Live,
            live: Some(LiveState::new(first.clone())),
            live_sources: vec![first, second],
            ..AppState::default()
        };
        state.apply_live_source_label();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        assert!(rt.find("live-source").is_some());
        rt.click("live-source");
        rt.frame(0.1);
        rt.frame(0.2);
        assert_eq!(rt.state.live_source, 1);
        assert_eq!(
            rt.state
                .live
                .as_ref()
                .and_then(LiveState::selected_channel_name),
            Some("湖南".to_owned())
        );
    }

    #[test]
    fn home_renders_sites_and_opens_browse() {
        let state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        assert!(rt.find("page-title").is_some(), "标题必须可定位");
        assert!(rt.find("site-0").is_some(), "站点必须可定位");
        assert!(rt.find("home-help").is_some(), "首页快捷入口提示必须可定位");
        rt.click("site-0");
        rt.frame(0.1);
        rt.frame(0.2);
        assert_eq!(rt.state.screen, Screen::Browse, "点击站点应进入分类页");
    }

    #[test]
    fn stale_taps_do_not_replay_on_a_new_screen() {
        let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
        assert!(
            !state.apply_tap(pholix_ui::Tap::Category(0)),
            "Home 不接受分类点击"
        );
        assert!(state.apply_tap(pholix_ui::Tap::Home(0)));
        assert_eq!(state.screen, Screen::Browse);
        state.screen = Screen::List;
        assert!(
            !state.apply_tap(pholix_ui::Tap::Home(0)),
            "离开首页后，旧站点点击必须丢弃"
        );
        assert_eq!(state.screen, Screen::List);
    }

    #[test]
    fn cached_remote_config_matches_the_current_url_only() {
        use pholix_store::model::ConfigRecord;
        let config = VodConfig {
            sites: vec![pholix_core::model::Site {
                key: "a".to_owned(),
                ..pholix_core::model::Site::default()
            }],
            ..VodConfig::default()
        };
        let json = serde_json::to_string(&config).unwrap();
        let records = vec![
            ConfigRecord {
                url: Some("https://a.example/c.json".to_owned()),
                json: Some(json),
                time: 10,
                ..ConfigRecord::default()
            },
            ConfigRecord {
                url: Some("https://b.example/c.json".to_owned()),
                json: Some(r#"{"sites":[]}"#.to_owned()),
                time: 20,
                ..ConfigRecord::default()
            },
        ];
        let cached = cached_config(&records, " https://a.example/c.json ").unwrap();
        assert_eq!(cached.sites.len(), 1);
        assert_eq!(cached.sites[0].key, "a");
        assert!(cached_config(&records, "https://c.example/c.json").is_none());
        assert!(cached_config(&records, "config.json").is_none());
        assert!(cached_config(&records, "").is_none());
    }

    #[test]
    fn remote_config_urls_become_a_depot_entry() {
        assert_eq!(
            remote_depot(" https://a.example/config "),
            Some(Depot {
                name: pholix_ui::t!("config.remote_name").to_owned(),
                url: "https://a.example/config".to_owned(),
            })
        );
        assert!(remote_depot("/tmp/config.json").is_none());
        assert!(remote_depot("").is_none());
    }

    #[test]
    fn depot_lists_the_available_configs() {
        let state = AppState {
            depot: Some(DepotState::new(vec![Depot {
                name: "配置 A".to_owned(),
                url: "https://a.example/config".to_owned(),
            }])),
            ..AppState::default()
        };
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("depot-0").is_some());
    }

    #[test]
    fn depot_enter_loads_the_selected_config() {
        let path = std::env::temp_dir().join(format!(
            "pholix-depot-{}-{:?}.json",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(
            &path,
            r#"{"sites":[{"key":"a","name":"A","type":0,"api":"https://a.example"}]}"#,
        )
        .unwrap();
        let mut state = AppState {
            depot: Some(DepotState::new(vec![Depot {
                name: "本地".to_owned(),
                url: path.to_string_lossy().into_owned(),
            }])),
            ..AppState::default()
        };
        assert!(state.open_depot());
        for _ in 0..200 {
            if state.poll_depot() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(state.depot.is_none(), "载入成功后应退出配置列表");
        assert_eq!(state.home.sites().len(), 1);
        assert_eq!(state.home.sites()[0].name, "A");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn empty_home_renders_the_missing_config_hint() {
        let state = AppState::with_home(HomeState::new(Vec::new()));
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-empty").is_some());
        assert!(rt.find("home-help").is_some());
    }

    #[test]
    fn detail_enter_opens_the_player_screen() {
        use pholix_core::model::Vod;
        let mut state = AppState {
            screen: Screen::Detail,
            detail: Some(DetailState::new(Vod {
                vod_name: "测试电影".to_owned(),
                vod_play_from: "线路A".to_owned(),
                vod_play_url: "第1集$https://example.com/1.m3u8#第2集$https://example.com/2.m3u8"
                    .to_owned(),
                ..Vod::default()
            })),
            ..AppState::default()
        };
        assert!(state.play_selected(), "详情页 Enter 应起播当前剧集");
        assert_eq!(state.screen, Screen::Player);
        assert!(state.media.is_some(), "起播后必须挂载播放器");
        assert_eq!(state.player_title, "测试电影");
        assert_eq!(state.player_artist, "第1集");
        assert_eq!(state.player_episode_label, "第1集");
    }

    #[test]
    fn data_uri_covers_decode_base64_only() {
        use base64::Engine as _;
        const PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15,
            0, 1, 5, 1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        let encoded = base64::engine::general_purpose::STANDARD.encode(PNG);
        let inline = format!("data:image/png;base64,{encoded}");
        assert_eq!(decode_data_uri(&inline).as_deref(), Some(PNG));
        assert!(decode_data_uri("data:image/svg+xml,<svg/>").is_none());
        assert!(decode_data_uri("https://img/1.jpg").is_none());
    }

    #[test]
    fn subtitle_searches_honor_service_switches_and_tokens() {
        use pholix_subtitle::service::Service;
        let names = |settings: &Settings| {
            subtitle_searches(settings)
                .into_iter()
                .map(|(name, _)| name)
                .collect::<Vec<_>>()
        };
        let mut settings = Settings::default();
        assert_eq!(
            names(&settings),
            ["Shooter", "迅雷", "Gestdown", "Subtis", "SubtitleDB"]
        );
        settings.set_subtitle_service(Service::Shooter, false);
        assert_eq!(
            names(&settings),
            ["迅雷", "Gestdown", "Subtis", "SubtitleDB"]
        );
        settings.subdl_key = "key".to_owned();
        assert!(names(&settings).contains(&"SubDL"));
        settings.set_subtitle_service(Service::Subdl, false);
        assert!(!names(&settings).contains(&"SubDL"));
        settings.assrt_token = "token".to_owned();
        assert!(names(&settings).contains(&"ASSRT"));
        settings.opensubtitles_key = "os".to_owned();
        assert!(names(&settings).contains(&"OpenSubtitles"));
        settings.subsource_key = "密钥".to_owned();
        assert!(!names(&settings).contains(&"SubSource"));

        let from_config = Settings {
            config_subtitle_tokens: std::collections::BTreeMap::from([
                ("ASSRT".to_owned(), "cfg-assrt".to_owned()),
                ("SUBDL".to_owned(), "cfg-subdl".to_owned()),
                ("OPENSUBTITLES".to_owned(), "cfg-os".to_owned()),
                ("SUBSOURCE".to_owned(), "cfg-ss".to_owned()),
            ]),
            ..Settings::default()
        };
        assert_eq!(
            names(&from_config),
            [
                "Shooter",
                "ASSRT",
                "迅雷",
                "Gestdown",
                "Subtis",
                "SubtitleDB",
                "OpenSubtitles",
                "SubDL",
                "SubSource"
            ]
        );
        for service in Service::ALL {
            settings.set_subtitle_service(service, false);
        }
        assert!(subtitle_searches(&settings).is_empty());
        assert_eq!(
            fetch_online_subtitles(
                pholix_subtitle::service::Query::from_keyword("x"),
                &settings
            )
            .err()
            .as_deref(),
            Some(pholix_ui::t!("subtitle.err_services_disabled"))
        );
    }

    #[test]
    fn adopting_config_installs_subtitle_tokens() {
        use pholix_core::config::ServiceConfig;
        use pholix_subtitle::service::Service;

        let mut state = AppState::default();
        state.adopt_config(VodConfig {
            service: ServiceConfig {
                subtitle_tokens: std::collections::BTreeMap::from([(
                    "ASSRT".to_owned(),
                    "cfg-token".to_owned(),
                )]),
                ..ServiceConfig::default()
            },
            ..VodConfig::default()
        });
        let settings = state.settings.settings();
        assert_eq!(settings.subtitle_token(Service::Assrt), "cfg-token");
        assert!(settings.subtitle_service_ready(Service::Assrt));
    }

    #[test]
    fn live_epg_urls_skip_templates_and_non_xml_entries() {
        let urls = parse_epg_urls(
            " http://a.example/e.xml , http://b.example/?name={name} , http://c.example/guide.gz , file:///tmp/x.xml ",
            true,
        );
        assert_eq!(
            urls,
            ["http://a.example/e.xml", "http://c.example/guide.gz"]
        );
        let explicit = parse_epg_urls(
            "http://a.example/guide, http://b.example/?name={name}",
            false,
        );
        assert_eq!(
            explicit,
            ["http://a.example/guide", "http://b.example/?name={name}"]
        );
    }

    #[test]
    fn subtitle_query_uses_the_episode_label() {
        let query = subtitle_query("测试电影", "第2集");
        assert_eq!((query.season, query.episode), (Some(1), Some(2)));
        let query = subtitle_query("测试电影 S02E03", "第4集");
        assert_eq!(
            (query.season, query.episode),
            (Some(2), Some(4)),
            "输入没写季时保留片名里的季"
        );
        let query = subtitle_query("测试电影", "完整版");
        assert!(!query.is_episode(), "无法识别的标签退回电影查询");
    }

    #[test]
    fn live_depot_url_picks_the_first_child_config() {
        let text =
            r#"{"urls":[{"name":"A","url":""},{"name":"B","url":"https://b.example/live.json"}]}"#;
        assert_eq!(
            live_depot_url(text).as_deref(),
            Some("https://b.example/live.json")
        );
        assert_eq!(live_depot_url(r#"{"lives":[]}"#), None);
        assert_eq!(live_depot_url("not json"), None);
    }

    #[test]
    fn live_config_json_selects_the_home_source_and_m3u_still_parses() {
        let json = r#"{"sites":[{"key":"a","name":"A"}],"home":"B","headers":[{"host":"b.example","header":{"Referer":"https://ref.example"}}],"lives":[{"name":"A","url":"https://a.example/live.m3u"},{"name":"B","url":"https://b.example/live.m3u"}]}"#;
        let (config, index) = live_from_text("https://cfg.example/live.json", json).unwrap();
        assert_eq!(config.headers.len(), 1);
        assert_eq!(config.headers[0].host, "b.example");
        let lives = config.lives;
        assert_eq!(index, 1);
        assert_eq!(lives.len(), 2);
        let live = &lives[index];
        assert_eq!(live.name, "B");
        assert_eq!(live.url, "https://b.example/live.m3u");
        let playlist = "#EXTM3U\n#EXTINF:-1 group-title=\"央视\",CCTV-1\nhttp://x.example/1.m3u8\n";
        let (config, index) = live_from_text("live.m3u", playlist).unwrap();
        let lives = config.lives;
        let live = &lives[index];
        assert_eq!(live.groups.len(), 1);
        assert_eq!(live.groups[0].channel.len(), 1);
        assert_eq!(live.groups[0].channel[0].name, "CCTV-1");
    }

    #[test]
    fn epg_labels_the_channel_with_its_current_program() {
        use pholix_live::model::{Channel, Group, Live};
        let now = now_millis();
        let mut state = AppState {
            live: Some(LiveState::new(Live {
                groups: vec![Group {
                    name: "央视".to_owned(),
                    channel: vec![Channel {
                        name: "CCTV1".to_owned(),
                        tvg_id: "cctv1".to_owned(),
                        ..Channel::default()
                    }],
                    pass: String::new(),
                }],
                ..Live::default()
            })),
            epg: vec![pholix_live::epg::EpgChannel {
                id: "cctv1".to_owned(),
                programs: vec![pholix_live::epg::Program {
                    title: "新闻联播".to_owned(),
                    start_ms: now - 60_000,
                    end_ms: now + 60_000,
                }],
                ..pholix_live::epg::EpgChannel::default()
            }],
            ..AppState::default()
        };
        state.refresh_epg_labels();
        assert_eq!(
            state.live.as_ref().and_then(|live| live.now_label("CCTV1")),
            Some("新闻联播")
        );
    }

    #[test]
    fn epg_lists_programs_and_rewinds_finished_ones() {
        use pholix_live::model::{Catchup, Channel};
        let now = now_millis();
        let channel = Channel {
            name: "CCTV1".to_owned(),
            urls: vec!["https://example.com/live.m3u8".to_owned()],
            ..Channel::default()
        };
        let catchup = Catchup {
            kind: "default".to_owned(),
            source: "http://back/{utc:1}".to_owned(),
            ..Catchup::default()
        };
        let epg = pholix_live::epg::EpgChannel {
            id: "cctv1".to_owned(),
            programs: vec![
                pholix_live::epg::Program {
                    title: "早间新闻".to_owned(),
                    start_ms: now - 3_600_000,
                    end_ms: now - 1_800_000,
                },
                pholix_live::epg::Program {
                    title: "正在播出".to_owned(),
                    start_ms: now - 60_000,
                    end_ms: now + 60_000,
                },
            ],
            ..pholix_live::epg::EpgChannel::default()
        };
        let state = EpgState::new(channel, Some(catchup), Some(&epg), now);
        assert_eq!(state.rows.len(), 2);
        assert_eq!(
            state.selected().map(|row| row.title.as_str()),
            Some("正在播出")
        );
        let past = state.catchup_url(&state.rows[0]).unwrap();
        assert!(past.starts_with("http://back/"));
        assert!(past.ends_with(&(epg.programs[0].start_ms / 1000).to_string()));
        let current = state.catchup_url(&state.rows[1]).unwrap();
        assert!(current.ends_with(&(epg.programs[1].start_ms / 1000).to_string()));
    }

    #[test]
    fn live_catchup_falls_back_to_pltv_and_checks_regex() {
        use pholix_live::model::{Catchup, Channel};
        let channel = Channel::default();
        let pltv = live_catchup(&channel, None, "http://x/PLTV/1.m3u8").unwrap();
        assert_eq!(pltv.regex, "/PLTV/");
        assert!(live_catchup(&channel, None, "http://x/live.m3u8").is_none());
        let regex = Catchup {
            kind: "append".to_owned(),
            source: "?start={utc:1}".to_owned(),
            regex: "/only/".to_owned(),
            ..Catchup::default()
        };
        assert!(live_catchup(&channel, Some(&regex), "http://x/live.m3u8").is_none());
        assert!(live_catchup(&channel, Some(&regex), "http://x/only/1.m3u8").is_some());
    }

    #[test]
    fn channel_epg_programs_replace_rows_and_keep_selection() {
        use pholix_live::epg::Program;
        use pholix_live::model::Channel;
        let now = now_millis();
        let channel = Channel {
            name: "CCTV1".to_owned(),
            epg: "http://epg.example/{id}.xml".to_owned(),
            ..Channel::default()
        };
        let mut state = EpgState::new(channel, None, None, now);
        assert!(state.rows.is_empty());
        let programs = vec![
            Program {
                title: "早间新闻".to_owned(),
                start_ms: now - 7_200_000,
                end_ms: now - 3_600_000,
            },
            Program {
                title: "直播中".to_owned(),
                start_ms: now - 60_000,
                end_ms: now + 60_000,
            },
        ];
        state.apply_programs(programs.clone());
        assert_eq!(
            state.selected().map(|row| row.title.as_str()),
            Some("直播中")
        );
        assert!(state.select(0));
        state.apply_programs(programs);
        assert_eq!(
            state.selected().map(|row| row.title.as_str()),
            Some("早间新闻")
        );
    }

    #[test]
    fn open_epg_loads_a_channel_override_url_instead_of_live_epg() {
        use pholix_live::model::{Channel, Group, Live};
        let now = now_millis();
        let mut state = AppState {
            live: Some(LiveState::new(Live {
                groups: vec![Group {
                    name: "央视".to_owned(),
                    channel: vec![Channel {
                        name: "CCTV1".to_owned(),
                        urls: vec!["https://example.com/live.m3u8".to_owned()],
                        epg: "http://127.0.0.1:9/guide.xml".to_owned(),
                        ..Channel::default()
                    }],
                    ..Group::default()
                }],
                ..Live::default()
            })),
            epg: vec![pholix_live::epg::EpgChannel {
                id: String::new(),
                display_names: vec!["CCTV1".to_owned()],
                programs: vec![pholix_live::epg::Program {
                    title: "直播源 EPG".to_owned(),
                    start_ms: now - 60_000,
                    end_ms: now + 60_000,
                }],
                ..pholix_live::epg::EpgChannel::default()
            }],
            ..AppState::default()
        };
        assert!(state.open_epg());
        let epg = state.epg_state.as_ref().unwrap();
        assert!(epg.rows.is_empty());
        assert!(epg.pending.is_some());
        let urls = channel_epg_urls("http://epg.example/{date}/guide.xml");
        assert_eq!(urls.len(), 3);
        assert!(urls.iter().all(|url| !url.contains("{date}")));
        assert!(channel_epg_urls("file:///tmp/guide.xml").is_empty());
    }

    #[test]
    fn epg_refuses_a_finished_program_without_catchup() {
        use pholix_live::model::{Channel, Group, Live};
        let now = now_millis();
        let mut state = AppState {
            live: Some(LiveState::new(Live {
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
            })),
            epg: vec![pholix_live::epg::EpgChannel {
                id: String::new(),
                display_names: vec!["CCTV1".to_owned()],
                programs: vec![
                    pholix_live::epg::Program {
                        title: "已结束".to_owned(),
                        start_ms: now - 7_200_000,
                        end_ms: now - 3_600_000,
                    },
                    pholix_live::epg::Program {
                        title: "直播中".to_owned(),
                        start_ms: now - 60_000,
                        end_ms: now + 60_000,
                    },
                ],
                ..pholix_live::epg::EpgChannel::default()
            }],
            ..AppState::default()
        };
        assert!(state.open_epg());
        assert_eq!(state.screen, Screen::Epg);
        assert_eq!(
            state
                .epg_state
                .as_ref()
                .and_then(EpgState::selected)
                .map(|row| row.title.as_str()),
            Some("直播中")
        );
        let epg = state.epg_state.as_mut().unwrap();
        assert!(epg.select(0));
        assert!(!state.play_epg_selected(), "无时移的已结束节目不能播放");
        assert_eq!(state.screen, Screen::Epg);
        let epg = state.epg_state.as_mut().unwrap();
        assert!(epg.select(1));
        assert!(state.play_epg_selected());
        assert_eq!(state.screen, Screen::Player);
    }

    #[test]
    fn live_channel_favorite_round_trips_and_lists() {
        use pholix_live::model::{Channel, Group, Live};
        let database = pholix_store::Database::open_in_memory().unwrap();
        let mut state = AppState {
            live: Some(LiveState::new(Live {
                groups: vec![Group {
                    name: "央视".to_owned(),
                    channel: vec![Channel {
                        name: "CCTV1".to_owned(),
                        urls: vec!["https://example.com/live.m3u8".to_owned()],
                        ..Channel::default()
                    }],
                    pass: String::new(),
                }],
                ..Live::default()
            })),
            history_db: LocalDb(Some(database)),
            ..AppState::default()
        };
        assert!(state.toggle_live_favorite());
        assert_eq!(state.history_db.keeps(1).unwrap().len(), 1);
        assert!(state.open_favorites());
        assert_eq!(
            state
                .favorites_state
                .as_ref()
                .and_then(FavoritesState::selected)
                .map(|record| (record.kind, record.vod_name.clone())),
            Some((1, Some("CCTV1".to_owned())))
        );
        let mut state = state;
        assert!(!state.toggle_live_favorite(), "再次 F 应取消收藏");
        assert!(state.history_db.keeps(1).unwrap().is_empty());
    }

    #[test]
    fn player_rate_and_episode_steps_keep_playing() {
        use pholix_core::model::Vod;
        let mut state = AppState {
            screen: Screen::Detail,
            detail: Some(DetailState::new(Vod {
                vod_name: "测试电影".to_owned(),
                vod_play_from: "线路A".to_owned(),
                vod_play_url: "第1集$https://example.com/1.m3u8#第2集$https://example.com/2.m3u8"
                    .to_owned(),
                ..Vod::default()
            })),
            ..AppState::default()
        };
        assert!(state.play_selected());
        assert_eq!(state.episode_url, "https://example.com/1.m3u8");
        assert!(state.change_rate(0.25));
        assert!((state.play_rate - 1.25).abs() < f32::EPSILON);
        assert!(state.step_episode(true), "PageDown 应切到下一集");
        assert_eq!(state.screen, Screen::Player);
        assert_eq!(state.episode_url, "https://example.com/2.m3u8");
    }

    #[test]
    fn history_speed_and_scale_restore_on_play() {
        use pholix_core::model::Vod;
        use pholix_store::model::HistoryRecord;
        let database = pholix_store::Database::open_in_memory().unwrap();
        database
            .save_history(&HistoryRecord {
                key: "site@@@100@@@0".to_owned(),
                episode_url: Some("https://example.com/1.m3u8".to_owned()),
                speed: 1.5,
                scale: 2,
                ..HistoryRecord::default()
            })
            .unwrap();
        let mut state = AppState {
            screen: Screen::Detail,
            current_site: Some(site("site", "测试站")),
            detail: Some(DetailState::new(Vod {
                vod_id: "100".to_owned(),
                vod_name: "测试电影".to_owned(),
                vod_play_from: "线路A".to_owned(),
                vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
                ..Vod::default()
            })),
            history_db: LocalDb(Some(database)),
            settings: SettingsState::new(Settings {
                speed: 1.25,
                scale_mode: 0,
                ..Settings::default()
            }),
            ..AppState::default()
        };
        assert!(state.play_selected());
        assert!((state.play_rate - 1.5).abs() < f32::EPSILON);
        assert_eq!(state.scale_mode(), 2);
        assert!(
            (state.media.as_ref().unwrap().rate() - 1.5).abs() < f32::EPSILON,
            "播放器必须应用历史倍速"
        );
    }

    #[test]
    fn new_playback_uses_global_defaults_when_history_is_unset() {
        use pholix_core::model::Vod;
        let database = pholix_store::Database::open_in_memory().unwrap();
        let mut state = AppState {
            screen: Screen::Detail,
            current_site: Some(site("site", "测试站")),
            detail: Some(DetailState::new(Vod {
                vod_id: "100".to_owned(),
                vod_name: "测试电影".to_owned(),
                vod_play_from: "线路A".to_owned(),
                vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
                ..Vod::default()
            })),
            history_db: LocalDb(Some(database)),
            settings: SettingsState::new(Settings {
                speed: 1.5,
                scale_mode: 2,
                ..Settings::default()
            }),
            ..AppState::default()
        };
        assert!(state.play_selected());
        assert!((state.play_rate - 1.5).abs() < f32::EPSILON);
        assert_eq!(state.scale_mode(), 2);
        assert_eq!(state.history_scale, None);
    }

    #[test]
    fn speed_and_scale_changes_persist_to_history() {
        let database = pholix_store::Database::open_in_memory().unwrap();
        let mut state = AppState {
            screen: Screen::Player,
            history_db: LocalDb(Some(database)),
            history_key: "site@@@100@@@0".to_owned(),
            ..AppState::default()
        };
        state.ensure_media();
        assert!(state.change_rate(0.25));
        assert_eq!(state.history_db.load("site@@@100@@@0").unwrap().speed, 1.25);
        assert!(state.cycle_scale());
        assert_eq!(state.scale_mode(), 1);
        assert_eq!(state.history_db.load("site@@@100@@@0").unwrap().scale, 1);
        assert_eq!(
            state.settings.scale_mode(),
            0,
            "历史级画面比例不应改全局默认"
        );
    }

    #[test]
    fn history_rate_and_scale_ignore_unset_values() {
        assert_eq!(history_rate(0.0), None);
        assert_eq!(history_rate(f32::NAN), None);
        assert_eq!(history_rate(5.0), None);
        assert_eq!(history_rate(1.5), Some(1.5));
        assert_eq!(history_scale(-1), None);
        assert_eq!(history_scale(3), None);
        assert_eq!(history_scale(0), Some(0));
        assert_eq!(history_scale(2), Some(2));
    }

    #[test]
    fn detail_restores_rev_sort_and_rev_play_from_history() {
        use pholix_core::model::Vod;
        use pholix_store::model::HistoryRecord;
        let database = pholix_store::Database::open_in_memory().unwrap();
        database
            .save_history(&HistoryRecord {
                key: "site@@@100@@@0".to_owned(),
                rev_sort: true,
                rev_play: true,
                ..HistoryRecord::default()
            })
            .unwrap();
        let mut state = AppState {
            screen: Screen::Detail,
            current_site: Some(site("site", "测试站")),
            history_db: LocalDb(Some(database)),
            ..AppState::default()
        };
        assert!(state.apply_loaded(Loaded::Detail {
            vod: Box::new(Vod {
                vod_id: "100".to_owned(),
                vod_name: "测试电影".to_owned(),
                vod_play_from: "线路A".to_owned(),
                vod_play_url: "第1集$https://a/1#第2集$https://a/2#第3集$https://a/3".to_owned(),
                ..Vod::default()
            }),
            danmaku: Vec::new(),
        }));
        let detail = state.detail.as_ref().unwrap();
        assert!(state.rev_sort);
        assert!(state.rev_play);
        assert_eq!(detail.flags()[0].episodes[0].url, "https://a/3");
    }

    #[test]
    fn toggling_rev_sort_and_rev_play_persists_to_history() {
        use pholix_core::model::Vod;
        let database = pholix_store::Database::open_in_memory().unwrap();
        let mut state = AppState {
            screen: Screen::Player,
            history_db: LocalDb(Some(database)),
            history_key: "site@@@100@@@0".to_owned(),
            detail: Some(DetailState::new(Vod {
                vod_id: "100".to_owned(),
                vod_name: "测试电影".to_owned(),
                vod_play_from: "线路A".to_owned(),
                vod_play_url: "第1集$https://a/1#第2集$https://a/2#第3集$https://a/3".to_owned(),
                ..Vod::default()
            })),
            ..AppState::default()
        };
        state.detail.as_mut().unwrap().select_episode(0);
        assert!(state.toggle_rev_sort());
        assert!(state.rev_sort);
        assert_eq!(
            state.detail.as_ref().unwrap().selected_episode_index(),
            Some(2)
        );
        assert_eq!(
            state.detail.as_ref().unwrap().flags()[0].episodes[0].url,
            "https://a/3"
        );
        assert!(state.history_db.load("site@@@100@@@0").unwrap().rev_sort);
        assert!(state.toggle_rev_play());
        assert!(state.rev_play);
        assert!(
            state
                .subtitle_note
                .contains(pholix_ui::t!("player.play_desc_on"))
        );
        assert!(state.history_db.load("site@@@100@@@0").unwrap().rev_play);
        assert!(state.toggle_rev_play());
        assert!(!state.rev_play);
        assert!(
            state
                .subtitle_note
                .contains(pholix_ui::t!("player.play_asc_on"))
        );
    }

    #[test]
    fn rev_play_reverses_step_episode_and_preload() {
        use pholix_core::model::Vod;
        let database = pholix_store::Database::open_in_memory().unwrap();
        let mut state = AppState {
            screen: Screen::Player,
            current_site: Some(site("site", "测试站")),
            history_key: "site@@@100@@@0".to_owned(),
            history_db: LocalDb(Some(database)),
            detail: Some(DetailState::new(Vod {
                vod_id: "100".to_owned(),
                vod_name: "测试电影".to_owned(),
                vod_play_from: "线路A".to_owned(),
                vod_play_url: "第1集$https://a/1#第2集$https://a/2#第3集$https://a/3".to_owned(),
                ..Vod::default()
            })),
            ..AppState::default()
        };
        state.detail.as_mut().unwrap().select_episode(1);
        assert_eq!(
            state.next_preload_episode().map(|(url, _)| url),
            Some("https://a/3".to_owned())
        );
        assert!(state.toggle_rev_play());
        assert_eq!(
            state.next_preload_episode().map(|(url, _)| url),
            Some("https://a/1".to_owned())
        );
        assert!(state.step_episode(true), "倒序播放时下一集向上一集方向移动");
        assert_eq!(state.episode_url, "https://a/1");
        assert!(state.detail.as_mut().unwrap().select_episode(2));
        assert!(state.play_next_episode(), "播完自动下一集也按倒序方向");
        assert_eq!(state.episode_url, "https://a/2");
    }

    #[test]
    fn loading_a_config_makes_the_database_backupable() {
        let database = pholix_store::Database::open_in_memory().unwrap();
        let state = AppState {
            history_db: LocalDb(Some(database)),
            ..AppState::default()
        };
        state.remember_config(&VodConfig {
            sites: vec![Site {
                key: "demo".to_owned(),
                name: "演示".to_owned(),
                api: "https://example.com/api".to_owned(),
                ..Site::default()
            }],
            ..VodConfig::default()
        });
        let db = state.history_db.0.as_ref().unwrap();
        let backup = db.snapshot(std::collections::BTreeMap::new()).unwrap();
        assert!(backup.is_valid());
    }

    #[test]
    fn history_hides_records_older_than_sixty_days() {
        use pholix_store::model::HistoryRecord;
        let database = pholix_store::Database::open_in_memory().unwrap();
        for (key, create_time) in [("site@@@1@@@0", 0), ("site@@@2@@@0", now_millis())] {
            database
                .save_history(&HistoryRecord {
                    key: key.to_owned(),
                    vod_name: Some(key.to_owned()),
                    create_time,
                    ..HistoryRecord::default()
                })
                .unwrap();
        }
        let mut state = AppState {
            history_db: LocalDb(Some(database)),
            ..AppState::default()
        };
        assert!(state.open_history());
        let records = &state.history_state.as_ref().unwrap().records;
        assert_eq!(records.len(), 1, "超过 60 天的历史不再展示");
        assert_eq!(records[0].key, "site@@@2@@@0");
    }

    #[test]
    fn history_screen_plays_the_selected_record() {
        use pholix_store::model::HistoryRecord;
        let database = pholix_store::Database::open_in_memory().unwrap();
        database
            .save_history(&HistoryRecord {
                key: "site@@@100@@@0".to_owned(),
                vod_name: Some("测试电影".to_owned()),
                episode_url: Some("https://example.com/1.m3u8".to_owned()),
                position: 30,
                create_time: now_millis(),
                ..HistoryRecord::default()
            })
            .unwrap();
        let mut state = AppState {
            history_db: LocalDb(Some(database)),
            ..AppState::default()
        };
        assert!(state.open_history());
        assert_eq!(state.screen, Screen::History);
        assert_eq!(
            state
                .history_state
                .as_ref()
                .and_then(HistoryState::selected)
                .and_then(|record| record.vod_name.as_deref()),
            Some("测试电影")
        );
        assert!(state.play_history(), "历史项 Enter 应直接起播");
        assert_eq!(state.screen, Screen::Player);
        assert_eq!(state.history_key, "site@@@100@@@0");
        assert!(state.media.is_some());
    }

    #[test]
    fn home_menu_opens_features_and_escape_returns_to_sites() {
        let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
        state.home_menu = Some(2);
        assert!(state.open_home_menu(2));
        assert_eq!(state.screen, Screen::Search);
        assert!(state.back());
        assert_eq!(state.screen, Screen::Home);
        state.home_menu = Some(0);
        assert!(state.home_down());
        assert_eq!(state.home_menu, Some(1));
        assert!(state.home_up());
        assert_eq!(state.home_menu, Some(0));
        assert!(!state.home_up(), "首项向上不移动");
        state.home_menu = Some(4);
        assert!(state.home_down(), "最后一项向下回到站点列表");
        assert_eq!(state.home_menu, None);
    }

    #[test]
    fn live_player_title_carries_the_current_program() {
        use pholix_live::model::{Channel, Group, Live};
        let mut live = LiveState::new(Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: vec![Channel {
                    name: "CCTV1".to_owned(),
                    urls: vec!["https://example.com/cctv1.m3u8".to_owned()],
                    ..Channel::default()
                }],
                pass: String::new(),
            }],
            ..Live::default()
        });
        live.set_now([("CCTV1".to_owned(), "新闻联播".to_owned())].into());
        let mut state = AppState {
            live: Some(live),
            ..AppState::default()
        };
        assert!(state.play_channel());
        assert_eq!(state.player_title, "CCTV1");
        assert_eq!(state.player_artist, "新闻联播");
        assert_eq!(state.remote_snapshot().title, "CCTV1 · 新闻联播");
        assert_eq!(state.screen, Screen::Player);
    }

    #[test]
    fn remote_logs_keep_the_newest_entries() {
        let mut state = AppState::default();
        for index in 0..(LOG_CAPACITY + 5) {
            state.push_log(format!("line-{index}"));
        }
        let status = state.remote_snapshot();
        assert_eq!(status.logs.len(), LOG_CAPACITY);
        assert_eq!(status.logs.first().map(String::as_str), Some("line-5"));
        assert_eq!(
            status.logs.last().map(String::as_str),
            Some(format!("line-{}", LOG_CAPACITY + 4).as_str())
        );
        state.set_error("测试失败");
        assert_eq!(state.error.as_deref(), Some("测试失败"));
        assert_eq!(
            state.remote_snapshot().logs.last().map(String::as_str),
            Some(pholix_ui::tf!("log.error", ("message", &"测试失败")).as_str())
        );
    }

    #[test]
    fn media_key_is_32_hex_and_follows_playback() {
        use pholix_live::model::{Channel, Group, Live};
        let first = new_media_key();
        assert_eq!(first.len(), 32);
        assert!(
            first
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        );
        assert_ne!(first, new_media_key());
        let mut state = AppState::default();
        assert_eq!(state.remote_snapshot().media_key, "");
        let mut live = LiveState::new(Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: vec![Channel {
                    name: "CCTV1".to_owned(),
                    urls: vec!["https://example.com/cctv1.m3u8".to_owned()],
                    ..Channel::default()
                }],
                pass: String::new(),
            }],
            ..Live::default()
        });
        live.set_now([("CCTV1".to_owned(), "新闻联播".to_owned())].into());
        state.live = Some(live);
        assert!(state.play_channel());
        let snapshot = state.remote_snapshot();
        assert_eq!(snapshot.media_key, state.media_key);
        assert_eq!(snapshot.media_key.len(), 32);
        assert!(snapshot.live);
        assert!(snapshot.has_media);
    }

    #[test]
    fn remote_title_includes_the_episode() {
        let state = AppState {
            player_title: "漫长的季节".to_owned(),
            player_artist: "第1集".to_owned(),
            ..AppState::default()
        };
        assert_eq!(state.remote_snapshot().title, "漫长的季节 · 第1集");
    }

    #[test]
    fn cover_cache_keys_follow_url_and_headers() {
        let mut headers = std::collections::BTreeMap::new();
        headers.insert("Referer".to_owned(), "https://a".to_owned());
        let first = cover_cache_name("https://img/1.jpg", &headers);
        assert_eq!(
            first,
            cover_cache_name("https://img/1.jpg", &headers),
            "键必须稳定"
        );
        assert_ne!(first, cover_cache_name("https://img/2.jpg", &headers));
        headers.insert("Referer".to_owned(), "https://b".to_owned());
        assert_ne!(
            first,
            cover_cache_name("https://img/1.jpg", &headers),
            "头像/Referer 不同的图不能共用"
        );
    }

    #[test]
    fn cover_cache_accepts_only_image_bytes() {
        assert!(is_image_bytes(&[137, 80, 78, 71, 13, 10, 26, 10, 0]));
        assert!(is_image_bytes(&[0xff, 0xd8, 0xff, 0]));
        assert!(is_image_bytes(b"RIFF0000WEBP"));
        assert!(!is_image_bytes(b"<html>"));
        assert!(!is_image_bytes(&[]));
    }

    #[test]
    fn danmaku_style_follows_size_and_opacity() {
        assert!((danmaku_style(20.0, 100, None).size - 20.0).abs() < f32::EPSILON);
        assert!((danmaku_style(20.0, 150, None).size - 30.0).abs() < 1e-6);
        assert!((danmaku_style(8.0, 200, None).size - 32.0).abs() < 1e-6);
        assert!((danmaku_style(40.0, 50, None).size - 16.0).abs() < 1e-6);
        let family = tok::Family::intern("思源黑体");
        assert_eq!(danmaku_style(20.0, 100, Some(family)).family, family);
        assert!((danmaku_opacity(100) - 1.0).abs() < f32::EPSILON);
        assert!((danmaku_opacity(40) - 0.4).abs() < 1e-6);
        assert!((danmaku_opacity(0) - 0.2).abs() < 1e-6);
    }

    #[test]
    fn subtitle_style_follows_the_size_setting() {
        let normal = subtitle_style(100, None);
        assert!((normal.size - type_::BODY.size).abs() < f32::EPSILON);
        assert_eq!(normal.family, tok::Family::Sans);
        let large = subtitle_style(175, None);
        assert!((large.size - type_::BODY.size * 1.75).abs() < 1e-6);
        assert!((subtitle_style(200, None).size - type_::BODY.size * 2.0).abs() < 1e-6);
        assert!((subtitle_style(0, None).size - type_::BODY.size * 0.5).abs() < 1e-6);
        assert_eq!(large.weight, type_::BODY.weight);
        let custom = subtitle_style(100, Some("思源黑体"));
        assert_eq!(custom.family, tok::Family::Named("思源黑体"));
    }

    #[test]
    fn volume_keys_change_and_remember_the_level() {
        let mut state = AppState {
            screen: Screen::Player,
            ..AppState::default()
        };
        state.ensure_media();
        state.settings.set_volume(100);
        assert!(state.adjust_player_volume(-0.1));
        assert!((state.media.as_ref().unwrap().volume() - 0.9).abs() < 1e-6);
        assert_eq!(state.settings.volume(), 90);
        assert!(state.adjust_player_volume(0.5));
        assert_eq!(state.settings.volume(), 100);
    }

    #[test]
    fn configured_flags_force_parsing() {
        let mut play = VodResult {
            flag: "解析".to_owned(),
            ..VodResult::default()
        };
        let flags = ["解析".to_owned()];
        assert!(needs_parse(&play, &flags));
        play.play_url = "https://cdn.test/live.m3u8".to_owned();
        assert!(!needs_parse(&play, &flags));
        play.jx = Some(1);
        assert!(needs_parse(&play, &flags));
        let mut play = VodResult {
            parse: Some(1),
            ..VodResult::default()
        };
        assert!(needs_parse(&play, &[]));
        play.parse = None;
        assert!(!needs_parse(&play, &flags));
    }

    #[test]
    fn theme_setting_overrides_the_system_theme() {
        assert!(theme_dark(0, true));
        assert!(!theme_dark(0, false));
        assert!(theme_dark(1, false));
        assert!(!theme_dark(2, true));
        assert!(!theme_dark(9, false));
    }

    #[test]
    fn player_switch_buttons_toggle_and_adjust() {
        let mut state = AppState {
            screen: Screen::Player,
            subtitle_on: true,
            danmaku_on: true,
            ..AppState::default()
        };
        state.ensure_media();
        assert!(state.apply_tap(pholix_ui::Tap::PlayerSubtitle));
        assert!(!state.subtitle_on);
        assert!(state.apply_tap(pholix_ui::Tap::PlayerDanmaku));
        assert!(!state.danmaku_on);
        assert!(state.apply_tap(pholix_ui::Tap::PlayerScale));
        assert_eq!(state.settings.scale_mode(), 1);
        assert!(state.apply_tap(pholix_ui::Tap::PlayerFaster));
        assert!((state.play_rate - 1.25).abs() < f32::EPSILON);
        assert!(state.apply_tap(pholix_ui::Tap::PlayerSlower));
        assert!((state.play_rate - 1.0).abs() < f32::EPSILON);
        let was_muted = state.media.as_ref().unwrap().muted();
        assert!(state.apply_tap(pholix_ui::Tap::PlayerMute));
        assert_eq!(state.media.as_ref().unwrap().muted(), !was_muted);
        assert!(state.apply_tap(pholix_ui::Tap::PlayerMute));
        assert_eq!(state.media.as_ref().unwrap().muted(), was_muted);
        let clip = state.media.as_ref().unwrap();
        assert!((clip.rate() - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn scale_mode_maps_to_surface_fit() {
        assert_eq!(player_fit(0), SurfaceFit::Fit);
        assert_eq!(player_fit(1), SurfaceFit::Stretch);
        assert_eq!(player_fit(2), SurfaceFit::Fill);
        assert_eq!(player_fit(9), SurfaceFit::Fit, "越界退回适应");
    }

    #[test]
    fn player_picker_opens_episodes_and_returns_to_playback() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.detail = Some(DetailState::new(Vod {
            vod_name: "测试剧".to_owned(),
            vod_play_from: "线路A$$$线路B".to_owned(),
            vod_play_url: "第1集$https://a/1#第2集$https://a/2$$$第1集$https://b/1".to_owned(),
            ..Vod::default()
        }));
        state.player_back = Screen::Detail;
        state.screen = Screen::Player;
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        rt.update(|state: &mut AppState, tx: &mut Tx| {
            assert!(on_key(
                state,
                &KeyEvent {
                    key: Key::Text("e".to_owned()),
                    mods: Default::default(),
                },
                tx,
            ));
        });
        rt.frame(0.1);
        assert_eq!(rt.state.screen, Screen::Picker);
        assert!(rt.find("episode-1").is_some());
        rt.update(|state: &mut AppState, tx: &mut Tx| {
            assert!(on_key(
                state,
                &KeyEvent {
                    key: Key::Escape,
                    mods: Default::default(),
                },
                tx,
            ));
        });
        assert_eq!(rt.state.screen, Screen::Player);
        assert!(rt.state.open_picker(PickerKind::Flag));
        rt.frame(0.2);
        assert!(rt.find("flag-1").is_some(), "线路选择器列出所有线路");
    }

    #[test]
    fn cast_page_lists_devices_and_queues_a_tap() {
        fn view(
            state: &(CastState, pholix_ui::Taps),
            _cx: &mut Cx<(CastState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let device = CastDevice {
            name: "客厅电视".to_owned(),
            av_control: "http://10.0.0.8/avt".to_owned(),
            rendering_control: Some("http://10.0.0.8/rc".to_owned()),
        };
        let mut cast = CastState::default();
        cast.apply(CastMsg::Devices(vec![device.clone()]));
        assert_eq!(
            cast.status,
            pholix_ui::tf!("cast.found_devices", ("count", &1))
        );
        cast.apply(CastMsg::Started(device));
        assert_eq!(
            cast.active.as_ref().map(|device| device.name.as_str()),
            Some("客厅电视")
        );
        let mut rt = Runtime::new(
            (cast, pholix_ui::Taps::new()),
            view,
            (960.0, 600.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("cast-0").is_some());
        assert!(rt.find("cast-volume-up").is_some());
        assert!(rt.find("cast-seek-forward").is_some());
        rt.click("cast-0");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::Cast(0)]);
        rt.click("cast-volume-up");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::CastVolumeUp]);
    }

    #[test]
    fn cast_volume_without_rendering_control_stays_local() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        assert!(!state.cast_volume(10));
        state.cast.active = Some(CastDevice {
            name: "哑设备".to_owned(),
            av_control: "http://10.0.0.8/avt".to_owned(),
            rendering_control: None,
        });
        assert!(state.cast_volume(10));
        assert_eq!(state.cast.status, pholix_ui::t!("cast.no_volume_control"));
        assert_eq!(state.cast.volume, 0);
    }

    #[test]
    fn history_delete_row_removes_the_selected_record() {
        use pholix_store::model::HistoryRecord;
        let database = pholix_store::Database::open_in_memory().unwrap();
        for key in ["site@@@1@@@0", "site@@@2@@@0"] {
            database
                .save_history(&HistoryRecord {
                    key: key.to_owned(),
                    vod_name: Some(key.to_owned()),
                    create_time: now_millis(),
                    ..HistoryRecord::default()
                })
                .unwrap();
        }
        let mut state = AppState {
            history_db: LocalDb(Some(database)),
            ..AppState::default()
        };
        assert!(state.open_history());
        assert!(state.apply_tap(pholix_ui::Tap::HistoryDelete));
        assert_eq!(
            state
                .history_state
                .as_ref()
                .map(|history| history.records.len()),
            Some(1)
        );
        state.history_state = None;
        assert!(state.open_history());
        assert_eq!(
            state
                .history_state
                .as_ref()
                .map(|history| history.records.len()),
            Some(1)
        );
    }

    #[test]
    fn live_group_tap_switches_the_group() {
        let live = pholix_live::model::Live {
            groups: vec![
                pholix_live::model::Group {
                    name: "央视".to_owned(),
                    channel: vec![pholix_live::model::Channel::default()],
                    ..pholix_live::model::Group::default()
                },
                pholix_live::model::Group {
                    name: "卫视".to_owned(),
                    channel: vec![pholix_live::model::Channel::default()],
                    ..pholix_live::model::Group::default()
                },
            ],
            ..pholix_live::model::Live::default()
        };
        let mut state = AppState {
            screen: Screen::Live,
            live: Some(LiveState::new(live)),
            ..AppState::default()
        };
        assert!(state.apply_tap(pholix_ui::Tap::LiveGroup));
        assert_eq!(
            state
                .live
                .as_ref()
                .and_then(LiveState::selected_group)
                .map(|group| group.name.as_str()),
            Some("卫视")
        );
    }

    #[test]
    fn settings_screen_opens_navigates_and_returns() {
        let mut state = AppState::default();
        assert!(state.open_settings());
        assert_eq!(state.screen, Screen::Settings);
        assert!(state.settings.move_down());
        assert!(state.settings.move_down());
        assert!(state.settings.cycle(1));
        assert_eq!(state.settings.take_action(), Some(SettingsAction::Changed));
        assert!((state.settings.settings().speed - 1.25).abs() < f32::EPSILON);
        assert!(state.back());
        assert_eq!(state.screen, Screen::Home);
    }

    #[test]
    fn language_row_switches_locale_and_persists_preference() {
        let previous = pholix_ui::i18n::current_locale();
        let mut state = AppState {
            screen: Screen::Settings,
            ..AppState::default()
        };
        assert!(state.settings.select(42));
        assert!(state.settings.activate());
        assert!(state.handle_settings_action());
        assert_eq!(state.settings.settings().language, "zh-Hans");
        assert_eq!(pholix_ui::i18n::current_locale(), "zh-Hans");
        assert_eq!(
            pholix_ui::i18n::language_label(&state.settings.settings().language),
            "简体中文"
        );
        assert!(state.settings.cycle(1));
        assert!(state.handle_settings_action());
        assert_eq!(state.settings.settings().language, "zh-Hant");
        assert_eq!(pholix_ui::i18n::current_locale(), "zh-Hant");
        assert!(state.settings.cycle(1));
        assert!(state.handle_settings_action());
        assert_eq!(state.settings.settings().language, "en");
        assert_eq!(pholix_ui::i18n::current_locale(), "en");
        assert!(pholix_ui::i18n::set_locale(previous));
    }

    #[test]
    fn history_records_position_and_resets_at_the_end() {
        use pholix_core::model::Vod;
        let database = pholix_store::Database::open_in_memory().unwrap();
        let mut state = AppState {
            history_db: LocalDb(Some(database)),
            history_key: "site@@@100@@@0".to_owned(),
            episode_url: "https://example.com/1.m3u8".to_owned(),
            detail: Some(DetailState::new(Vod {
                vod_id: "100".to_owned(),
                vod_name: "测试电影".to_owned(),
                vod_play_from: "线路A".to_owned(),
                vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
                ..Vod::default()
            })),
            ..AppState::default()
        };
        state.save_history(42.5, Some(600.0), false, 10.0);
        let record = state.history_db.load("site@@@100@@@0").unwrap();
        assert_eq!(record.position, 42_500);
        assert_eq!(record.duration, 600_000);
        assert_eq!(record.vod_name.as_deref(), Some("测试电影"));

        state.save_history(600.0, Some(600.0), true, 20.0);
        let record = state.history_db.load("site@@@100@@@0").unwrap();
        assert_eq!(record.position, 0, "片尾应把进度归零，下次从头播放");
    }

    #[test]
    fn saving_history_merges_same_name_within_ten_minutes() {
        use pholix_core::model::Vod;
        let database = pholix_store::Database::open_in_memory().unwrap();
        database
            .save_history(&pholix_store::model::HistoryRecord {
                key: "old@@@99@@@0".to_owned(),
                vod_name: Some("测试电影".to_owned()),
                opening: 30_000,
                ending: 45_000,
                duration: 600_000,
                ..pholix_store::model::HistoryRecord::default()
            })
            .unwrap();
        database
            .save_history(&pholix_store::model::HistoryRecord {
                key: "far@@@98@@@0".to_owned(),
                vod_name: Some("测试电影".to_owned()),
                opening: 90_000,
                ending: 90_000,
                duration: 5_000_000,
                ..pholix_store::model::HistoryRecord::default()
            })
            .unwrap();
        let mut state = AppState {
            history_db: LocalDb(Some(database)),
            history_key: "site@@@100@@@0".to_owned(),
            episode_url: "https://example.com/1.m3u8".to_owned(),
            detail: Some(DetailState::new(Vod {
                vod_id: "100".to_owned(),
                vod_name: "测试电影".to_owned(),
                vod_play_from: "线路A".to_owned(),
                vod_play_url: "第1集$https://example.com/1.m3u8".to_owned(),
                ..Vod::default()
            })),
            ..AppState::default()
        };
        state.save_history(42.5, Some(600.0), false, 10.0);
        let record = state.history_db.load("site@@@100@@@0").unwrap();
        assert_eq!(record.opening, 30_000, "同名旧记录的片头应被继承");
        assert_eq!(record.ending, 45_000, "同名旧记录的片尾应被继承");
        assert!(
            state.history_db.load("old@@@99@@@0").is_none(),
            "被合并的同名记录应删除"
        );
        assert!(
            state.history_db.load("far@@@98@@@0").is_some(),
            "时长差超过 10 分钟的同名记录不应合并"
        );
    }

    #[test]
    fn subsource_downloads_carry_the_api_key_only_for_subsource() {
        let headers = subtitle_download_headers(
            "https://api.subsource.net/api/v1/subtitles/1/download",
            " k ",
        );
        assert_eq!(headers.get("X-API-Key").map(String::as_str), Some("k"));
        assert!(subtitle_download_headers("https://example.com/a.zip", "k").is_empty());
        assert!(subtitle_download_headers("https://api.subsource.net/x", " ").is_empty());
    }

    #[test]
    fn renderer_uuid_is_unique_with_a_uuid_prefix() {
        let first = new_renderer_uuid();
        let second = new_renderer_uuid();
        assert!(first.starts_with("uuid:"));
        assert_ne!(first, second);
    }

    #[test]
    fn cast_seek_uses_the_remote_position() {
        let mut state = AppState {
            cast: CastState {
                active: Some(CastDevice {
                    name: "客厅电视".to_owned(),
                    av_control: "http://127.0.0.1:9/avt".to_owned(),
                    rendering_control: None,
                }),
                position: 100,
                duration: 600,
                ..CastState::default()
            },
            ..AppState::default()
        };
        assert!(state.cast_seek(10));
        assert_eq!(state.cast.position, 110);
        assert!(state.cast_seek(10_000));
        assert_eq!(state.cast.position, 600, "不能越过远端总时长");
    }

    #[test]
    fn incognito_skips_history_writes() {
        let database = pholix_store::Database::open_in_memory().unwrap();
        let mut state = AppState {
            history_db: LocalDb(Some(database)),
            settings: SettingsState::new(Settings {
                incognito: true,
                ..Settings::default()
            }),
            history_key: "site@@@100@@@0".to_owned(),
            episode_url: "https://example.com/1.m3u8".to_owned(),
            ..AppState::default()
        };
        state.save_history(42.5, Some(600.0), false, 10.0);
        assert_eq!(
            state
                .history_db
                .0
                .as_ref()
                .unwrap()
                .histories(0, 0)
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn manual_opening_and_ending_persist_to_history() {
        let database = pholix_store::Database::open_in_memory().unwrap();
        let mut state = AppState {
            screen: Screen::Player,
            history_db: LocalDb(Some(database)),
            history_key: "site@@@100@@@0".to_owned(),
            ..AppState::default()
        };
        assert!(state.set_opening(30_000, 600_000));
        assert_eq!(state.skip_opening, 30_000);
        assert!(
            state
                .subtitle_note
                .contains(&pholix_ui::tf!("player.opening_set", ("time", &"00:30")))
        );
        let record = state.history_db.load("site@@@100@@@0").unwrap();
        assert_eq!(record.opening, 30_000);

        assert!(state.set_ending(540_000, 600_000));
        assert_eq!(state.skip_ending, 60_000);
        let record = state.history_db.load("site@@@100@@@0").unwrap();
        assert_eq!(record.ending, 60_000);

        assert!(!state.set_opening(0, 600_000));
        assert!(
            state
                .subtitle_note
                .contains(pholix_ui::t!("player.err_opening_position"))
        );
        assert!(
            !state.set_opening(400_000, 600_000),
            "10 分钟视频只能设 3 分钟内"
        );
        assert!(!state.set_ending(100_000, 600_000), "距片尾超过 3 分钟");
        assert_eq!(state.skip_opening, 30_000);
        assert_eq!(state.skip_ending, 60_000);

        assert!(state.reset_opening());
        assert_eq!(state.skip_opening, pholix_playback::skip::AUTO_SKIP);
        assert!(state.reset_ending());
        assert_eq!(state.skip_ending, pholix_playback::skip::AUTO_SKIP);
        let record = state.history_db.load("site@@@100@@@0").unwrap();
        assert_eq!(record.opening, pholix_playback::skip::AUTO_SKIP);
        assert_eq!(record.ending, pholix_playback::skip::AUTO_SKIP);

        state.screen = Screen::Home;
        assert!(!state.set_opening(30_000, 600_000));
        assert!(!state.reset_opening());
        assert!(!state.mark_opening());
    }

    #[test]
    fn manual_skip_values_stay_in_memory_when_incognito() {
        let database = pholix_store::Database::open_in_memory().unwrap();
        let mut state = AppState {
            screen: Screen::Player,
            history_db: LocalDb(Some(database)),
            history_key: "site@@@100@@@0".to_owned(),
            settings: SettingsState::new(Settings {
                incognito: true,
                ..Settings::default()
            }),
            ..AppState::default()
        };
        assert!(state.set_opening(30_000, 600_000));
        assert_eq!(state.skip_opening, 30_000);
        assert!(state.history_db.load("site@@@100@@@0").is_none());
    }

    #[test]
    fn skip_label_shows_auto_or_clock() {
        assert_eq!(
            skip_label(
                pholix_ui::t!("player.opening"),
                pholix_ui::t!("player.opening_auto"),
                -1
            ),
            pholix_ui::t!("player.opening_auto")
        );
        assert_eq!(
            skip_label(
                pholix_ui::t!("player.ending"),
                pholix_ui::t!("player.ending_auto"),
                0
            ),
            pholix_ui::t!("player.ending_auto")
        );
        assert_eq!(
            skip_label(
                pholix_ui::t!("player.opening"),
                pholix_ui::t!("player.opening_auto"),
                90_000
            ),
            format!("{} 01:30", pholix_ui::t!("player.opening"))
        );
        assert_eq!(
            skip_label(
                pholix_ui::t!("player.ending"),
                pholix_ui::t!("player.ending_auto"),
                3_725_000
            ),
            format!("{} 1:02:05", pholix_ui::t!("player.ending"))
        );
    }

    #[test]
    fn player_content_starts_the_selected_url() {
        use pholix_core::model::{FilterValue, Result as VodResult, Url as PlayUrl};
        let mut state = AppState {
            screen: Screen::Player,
            player_title: "测试电影".to_owned(),
            ..AppState::default()
        };
        let play = VodResult {
            url: Some(PlayUrl {
                values: vec![FilterValue {
                    n: "超清".to_owned(),
                    v: "https://example.com/4k.m3u8".to_owned(),
                }],
                position: 0,
            }),
            ..pholix_core::model::Result::default()
        };
        assert!(state.apply_loaded(Loaded::Play(Box::new(play))));
        assert!(state.media.is_some(), "playerContent 的地址应起播");
        assert!(state.error.is_none());
    }

    #[test]
    fn web_jxs_prefers_the_named_parse_site() {
        let parses = vec![
            Parse {
                name: "官方".to_owned(),
                kind: Some(0),
                url: "https://jx.example/?u=".to_owned(),
                ..Parse::default()
            },
            Parse {
                name: "备用".to_owned(),
                kind: Some(3),
                url: "https://jx2.example/?u=".to_owned(),
                ..Parse::default()
            },
            Parse {
                name: "服务".to_owned(),
                kind: Some(1),
                url: "https://json.example/j?url=".to_owned(),
                ..Parse::default()
            },
        ];
        assert_eq!(
            web_jxs(&parses, "备用").as_deref(),
            Some("https://jx2.example/?u="),
            "点名解析站时只取该站，且跳过 type 1"
        );
        assert_eq!(
            web_jxs(&parses, "不存在").as_deref(),
            Some("https://jx.example/?u=;https://jx2.example/?u="),
            "没有同名站时退回全部网页解析站"
        );
        assert_eq!(web_jxs(&parses[2..], ""), None, "只有 type 1 时没有 jxs");
        assert_eq!(web_jxs(&[], ""), None);
    }

    #[test]
    fn parse_flag_dispatches_to_the_json_service() {
        use pholix_core::model::{FilterValue, Result as VodResult, Url as PlayUrl};
        let mut state = AppState {
            screen: Screen::Player,
            parses: vec![Parse {
                name: "解析A".to_owned(),
                kind: Some(1),
                url: "https://p.example/j?url=".to_owned(),
                ..Parse::default()
            }],
            ..AppState::default()
        };
        let play = VodResult {
            url: Some(PlayUrl {
                values: vec![FilterValue {
                    n: "线路".to_owned(),
                    v: "https://example.com/watch/1".to_owned(),
                }],
                position: 0,
            }),
            parse: Some(1),
            jx_from: "解析A".to_owned(),
            position: Some(1500),
            skip_segments: vec![pholix_core::model::SkipSegment {
                kind: "opening".to_owned(),
                start: Some(1000),
                end: Some(2000),
            }],
            ..pholix_core::model::Result::default()
        };
        assert!(state.apply_loaded(Loaded::Play(Box::new(play))));
        assert!(state.pending.is_some(), "parse=1 应把请求交给解析服务");
        assert!(state.media.is_none());
        assert!(state.error.is_none());
        assert_eq!(state.result_position_ms, 1500);
        assert_eq!(state.skip_segments.len(), 1);

        let header = std::collections::BTreeMap::from([("X-Test".to_owned(), "1".to_owned())]);
        assert!(state.apply_loaded(Loaded::Parsed {
            url: "https://example.com/parsed.m3u8".to_owned(),
            header,
        }));
        assert!(state.media.is_some(), "解析结果应起播");
        assert_eq!(state.result_position_ms, 0, "解析后的起播应消费载荷位置");
        assert_eq!(state.skip_segments.len(), 1, "解析不应清掉载荷跳过段");
    }

    #[test]
    fn search_runs_and_opens_the_selected_hit() {
        use pholix_core::model::Vod;
        let site = site("a", "甲站");
        let mut state = AppState::with_home(HomeState::new(vec![site.clone()]));
        assert!(state.open_search());
        assert_eq!(state.screen, Screen::Search);
        assert!(state.handle_search_action(SearchAction::Start("测试".to_owned())));
        assert!(state.pending.is_some(), "搜索应在后台线程执行");

        assert!(state.apply_loaded(Loaded::Search(vec![catalog::SearchHit {
            site: site.clone(),
            vod: Vod {
                vod_id: "100".to_owned(),
                vod_name: "测试电影".to_owned(),
                ..Vod::default()
            },
        }])));
        let search = state.search.as_ref().unwrap();
        assert_eq!(search.hits().len(), 1);
        assert!(search.selected().is_some());

        assert!(state.handle_search_action(SearchAction::Open(0)));
        assert_eq!(state.screen, Screen::Detail);
        assert_eq!(
            state.current_site.as_ref().map(|site| site.key.as_str()),
            Some("a")
        );
    }

    #[test]
    fn favorite_toggles_and_lists_in_the_favorites_screen() {
        use pholix_core::model::Vod;
        let site = site("a", "甲站");
        let database = pholix_store::Database::open_in_memory().unwrap();
        let mut state = AppState {
            current_site: Some(site.clone()),
            detail: Some(DetailState::new(Vod {
                vod_id: "100".to_owned(),
                vod_name: "测试电影".to_owned(),
                ..Vod::default()
            })),
            history_db: LocalDb(Some(database)),
            ..AppState::with_home(HomeState::new(vec![site]))
        };
        assert!(state.toggle_favorite());
        assert!(state.history_db.is_favorite("a@@@100@@@0"));
        assert!(state.open_favorites());
        assert_eq!(state.screen, Screen::Favorites);
        assert_eq!(
            state
                .favorites_state
                .as_ref()
                .and_then(FavoritesState::selected)
                .and_then(|record| record.vod_name.as_deref()),
            Some("测试电影")
        );

        assert!(state.toggle_favorite());
        assert!(!state.history_db.is_favorite("a@@@100@@@0"));
        assert!(state.history_db.keeps(0).unwrap().is_empty());
    }

    #[test]
    fn live_enter_opens_the_player_screen() {
        use pholix_live::model::{Channel, Group, Live};
        let live = Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: vec![Channel {
                    name: "CCTV-1".to_owned(),
                    urls: vec!["https://example.com/live.m3u8".to_owned()],
                    ..Channel::default()
                }],
                ..Group::default()
            }],
            ..Live::default()
        };
        let mut state = AppState {
            screen: Screen::Live,
            live: Some(LiveState::new(live)),
            ..AppState::default()
        };
        assert!(state.play_channel(), "直播页 Enter 应起播当前频道");
        assert_eq!(state.screen, Screen::Player);
        assert_eq!(state.player_title, "CCTV-1");
        assert!(state.player_from_live);
    }

    #[test]
    fn live_channel_crosses_groups_and_cycles_lines() {
        use pholix_live::model::{Channel, Group, Live};
        let live = Live {
            groups: vec![
                Group {
                    name: "央视".to_owned(),
                    channel: vec![
                        Channel {
                            name: "CCTV1".to_owned(),
                            urls: vec![
                                "https://example.com/1a.m3u8".to_owned(),
                                "https://example.com/1b.m3u8".to_owned(),
                            ],
                            ..Channel::default()
                        },
                        Channel {
                            name: "CCTV2".to_owned(),
                            urls: vec!["https://example.com/2.m3u8".to_owned()],
                            ..Channel::default()
                        },
                    ],
                    ..Group::default()
                },
                Group {
                    name: "卫视".to_owned(),
                    channel: vec![Channel {
                        name: "湖南".to_owned(),
                        urls: vec!["https://example.com/hn.m3u8".to_owned()],
                        ..Channel::default()
                    }],
                    ..Group::default()
                },
            ],
            ..Live::default()
        };
        let mut state = AppState {
            screen: Screen::Live,
            live: Some(LiveState::new(live)),
            ..AppState::default()
        };
        assert!(state.play_channel());
        assert_eq!(state.live_line, 0);
        assert!(state.cycle_live_line(true));
        assert_eq!(state.live_line, 1);
        assert!(state.subtitle_note.contains(&pholix_ui::tf!(
            "player.live_line",
            ("index", &2),
            ("total", &2)
        )));
        assert!(state.cycle_live_line(true), "线路循环回第一条");
        assert_eq!(state.live_line, 0);

        assert!(state.step_episode(true));
        assert_eq!(state.player_title, "CCTV2");
        assert_eq!(state.live_line, 0, "换台后从第一条线路开始");
        assert!(state.step_episode(true), "默认跨到下一分组的第一个频道");
        assert_eq!(state.player_title, "湖南");

        state.settings = SettingsState::new(Settings {
            live_invert: true,
            ..Settings::default()
        });
        assert!(state.step_episode(true), "反转后下一台向上一组方向");
        assert_eq!(state.player_title, "CCTV2");

        state.settings = SettingsState::new(Settings {
            live_across: false,
            ..Settings::default()
        });
        assert!(state.step_episode(true), "不跨组时组内环绕");
        assert_eq!(state.player_title, "CCTV1");
    }

    #[test]
    fn live_stream_end_plays_the_next_program_or_reconnects() {
        use pholix_live::epg::{EpgChannel, Program};
        use pholix_live::model::{Catchup, Channel, Group, Live};
        let now = now_millis();
        let channel = Channel {
            name: "CCTV1".to_owned(),
            tvg_name: "CCTV1".to_owned(),
            urls: vec!["https://example.com/cctv1.m3u8".to_owned()],
            catchup: Some(Catchup {
                kind: "append".to_owned(),
                source: "?playseek={utc:yyyyMMddHHmmss}".to_owned(),
                ..Catchup::default()
            }),
            ..Channel::default()
        };
        let mut state = AppState {
            live: Some(LiveState::new(Live {
                groups: vec![Group {
                    name: "央视".to_owned(),
                    channel: vec![channel.clone()],
                    ..Group::default()
                }],
                ..Live::default()
            })),
            epg: vec![EpgChannel {
                id: "cctv1".to_owned(),
                display_names: vec!["CCTV1".to_owned()],
                icon: String::new(),
                programs: vec![
                    Program {
                        title: "新闻联播".to_owned(),
                        start_ms: now - 60_000,
                        end_ms: now + 60_000,
                    },
                    Program {
                        title: "下一档".to_owned(),
                        start_ms: now + 60_000,
                        end_ms: now + 120_000,
                    },
                ],
            }],
            ..AppState::default()
        };
        assert!(state.play_channel());
        assert_eq!(state.player_title, "CCTV1");
        assert!(state.play_next_live_program());
        assert_eq!(state.player_title, "CCTV1 · 下一档");
        assert_eq!(state.screen, Screen::Player);

        // 没有回看模板时只能重连当前频道。
        let mut fallback = AppState {
            live: Some(LiveState::new(Live {
                groups: vec![Group {
                    name: "央视".to_owned(),
                    channel: vec![Channel {
                        catchup: None,
                        ..channel
                    }],
                    ..Group::default()
                }],
                ..Live::default()
            })),
            epg: state.epg.clone(),
            ..AppState::default()
        };
        assert!(fallback.play_channel());
        assert!(fallback.play_next_live_program());
        assert_eq!(fallback.player_title, "CCTV1");
        assert!(fallback.media.is_some());
    }

    #[test]
    fn boot_live_opens_the_live_screen_from_setting_or_source_flag() {
        use pholix_live::model::{Channel, Group, Live};
        let make_live = |boot: bool| Live {
            name: "源".to_owned(),
            boot,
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
        };
        let mut state = AppState {
            live_sources: vec![make_live(false)],
            live_source: 0,
            live: Some(LiveState::new(make_live(false))),
            ..AppState::default()
        };
        assert!(!state.apply_boot_live());
        assert_eq!(state.screen, Screen::Home);
        state.settings = SettingsState::new(Settings {
            boot_live: true,
            ..Settings::default()
        });
        assert!(state.apply_boot_live());
        assert_eq!(state.screen, Screen::Live);

        let mut state = AppState {
            live_sources: vec![make_live(true)],
            live_source: 0,
            live: Some(LiveState::new(make_live(true))),
            ..AppState::default()
        };
        assert!(state.apply_boot_live(), "直播源 boot 标志也应进入直播页");
        assert_eq!(state.screen, Screen::Live);
    }

    #[test]
    fn live_failure_moves_to_the_next_line_only() {
        use pholix_live::model::{Channel, Group, Live};
        let live = Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: vec![Channel {
                    name: "CCTV1".to_owned(),
                    urls: vec![
                        "https://example.com/1a.m3u8".to_owned(),
                        "https://example.com/1b.m3u8".to_owned(),
                    ],
                    ..Channel::default()
                }],
                ..Group::default()
            }],
            ..Live::default()
        };
        let mut state = AppState {
            screen: Screen::Live,
            live: Some(LiveState::new(live)),
            ..AppState::default()
        };
        assert!(state.play_channel());
        assert!(state.next_live_line());
        assert_eq!(state.live_line, 1);
        assert!(state.subtitle_note.contains(&pholix_ui::tf!(
            "player.live_line",
            ("index", &2),
            ("total", &2)
        )));
        assert!(!state.next_live_line(), "最后一条线路不再循环");
    }

    #[test]
    fn moving_down_a_long_episode_list_scrolls_the_selection_into_view() {
        let episodes = (0..30)
            .map(|index| format!("第{index}集$https://a/{index}"))
            .collect::<Vec<_>>()
            .join("#");
        let mut state = AppState {
            screen: Screen::Detail,
            detail: Some(DetailState::new(pholix_core::model::Vod {
                vod_name: "长剧".to_owned(),
                vod_play_from: "线路A".to_owned(),
                vod_play_url: episodes,
                ..pholix_core::model::Vod::default()
            })),
            ..AppState::default()
        };
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        for step in 0..19 {
            rt.update(|state: &mut AppState, tx: &mut Tx| {
                on_key(
                    state,
                    &KeyEvent {
                        key: Key::Down,
                        mods: Default::default(),
                    },
                    tx,
                );
            });
            rt.frame(0.5 + f64::from(step) * 0.05);
        }
        let (_, y) = rt.find("episode-19").unwrap();
        assert!(y > 0.0 && y < 600.0, "选中剧集必须滚进首屏，实际 y={y}");
        state = rt.state;
        assert_eq!(
            state
                .detail
                .as_ref()
                .and_then(DetailState::selected_episode)
                .map(|episode| episode.name.as_str()),
            Some("第19集")
        );
    }

    #[test]
    fn vertical_drag_changes_the_player_volume() {
        use rune::TouchPhase;
        let mut state = AppState {
            screen: Screen::Player,
            ..AppState::default()
        };
        state.ensure_media();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        rt.touch(1, TouchPhase::Started, 480.0, 300.0, 0.0);
        rt.touch(1, TouchPhase::Moved, 480.0, 420.0, 0.02);
        rt.touch(1, TouchPhase::Ended, 480.0, 420.0, 0.04);
        rt.frame(0.05);
        let clip = rt.state.media.as_ref().unwrap();
        let volume = clip.volume();
        assert!(volume < 0.9, "向下拖动应降低音量，实际 {volume}");
        assert_ne!(
            clip.state(),
            rune::PlayerState::Ready,
            "拖动不应触发点击暂停"
        );
    }

    #[test]
    fn audio_effect_panel_explains_the_missing_pcm_path() {
        let mut state = AppState {
            screen: Screen::Player,
            ..AppState::default()
        };
        state.ensure_media();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(
            rt.find("player-audio-effect").is_some(),
            "播放页应有音效入口"
        );
        assert!(rt.state.apply_tap(pholix_ui::Tap::PlayerAudioEffect));
        rt.frame(0.1);
        assert_eq!(rt.state.screen, Screen::AudioEffect);
        assert!(
            rt.find("audio-effect-unsupported").is_some(),
            "平台解码路径应显示不支持音效"
        );
        assert!(!rt.state.audio_effect_step(1), "面板禁用时左右键不生效");
        assert_eq!(rt.state.settings.audio_preset(), 0);
        assert!(rt.state.back());
        assert_eq!(rt.state.screen, Screen::Player);
        rt.frame(0.2);
        assert!(rt.find("player-audio-effect").is_some(), "返回后仍在播放页");
    }

    #[test]
    fn player_toggle_row_pauses_and_resumes() {
        let mut state = AppState {
            screen: Screen::Player,
            ..AppState::default()
        };
        state.ensure_media();
        assert!(state.apply_tap(pholix_ui::Tap::PlayerToggle));
        let clip = state.media.as_ref().unwrap();
        assert_ne!(clip.state(), rune::PlayerState::Playing, "暂停后不再播放");
        assert!(state.apply_tap(pholix_ui::Tap::PlayerToggle));
        let clip = state.media.as_ref().unwrap();
        assert_ne!(clip.state(), rune::PlayerState::Ready, "再次点击继续播放");
    }

    #[test]
    fn player_controls_sit_inside_the_first_viewport() {
        let mut state = AppState {
            screen: Screen::Player,
            ..AppState::default()
        };
        state.ensure_media();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        for key in [
            "player-stage",
            "player-scrub",
            "player-scrub-text",
            "player-controls",
            "player-prev",
            "player-toggle",
            "player-next",
            "player-share",
            "player-switch-controls",
            "player-subtitle-toggle",
            "player-subtitle-track",
            "player-subtitle-controls",
            "player-local-subtitle",
            "player-subtitle-export",
            "player-subtitle-translate",
            "player-subtitle-earlier",
            "player-subtitle-later",
            "player-skip-controls",
            "player-opening",
            "player-opening-reset",
            "player-ending",
            "player-ending-reset",
            "player-danmaku-toggle",
            "player-danmaku-search",
            "player-scale-toggle",
            "player-slower",
            "player-faster",
            "player-mute",
        ] {
            assert!(rt.find(key).is_some(), "{key} 必须可定位");
        }
        for key in [
            "player-prev",
            "player-toggle",
            "player-next",
            "player-local-subtitle",
        ] {
            let (_, y) = rt.find(key).unwrap();
            assert!(y < 600.0, "{key} 在首屏内可见，实际 y={y}");
        }
        let (_, stage) = rt.find("player-stage").unwrap();
        let (_, subtitle) = rt.find("player-subtitle-layer").unwrap();
        assert!(
            subtitle > stage && subtitle < stage + PLAYER_STAGE_HEIGHT * 0.5,
            "字幕必须叠在视频画面下半部，stage 中心 {stage}，字幕 {subtitle}"
        );
    }

    #[test]
    fn media_scene_mounts_the_video_surface() {
        let mut state = AppState::default();
        state.ensure_media();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("media-video").is_some(), "视频表面必须可定位");
        assert!(rt.find("media-status").is_some(), "媒体状态必须可定位");
    }

    #[test]
    fn loaded_home_fills_browse_categories() {
        let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
        state.current_site = Some(site("a", "甲站"));
        state.screen = Screen::Browse;
        let page = pholix_core::model::Result {
            categories: vec![category("1", "电影")],
            ..pholix_core::model::Result::default()
        };
        assert!(state.apply_loaded(Loaded::Page(Box::new(page))));
        assert_eq!(state.browse.categories().len(), 1);
        assert_eq!(state.browse.selected().unwrap().type_id, "1");
    }

    #[test]
    fn browse_uses_server_filters_and_sends_them() {
        use pholix_core::model::{Category, Filter, FilterValue};
        let page = pholix_core::model::Result {
            categories: vec![Category {
                type_id: "1".to_owned(),
                type_name: "电影".to_owned(),
                filters: vec![Filter {
                    key: "area".to_owned(),
                    name: "地区".to_owned(),
                    init: "大陆".to_owned(),
                    value: vec![FilterValue {
                        n: "大陆".to_owned(),
                        v: "大陆".to_owned(),
                    }],
                }],
                ..Category::default()
            }],
            ..pholix_core::model::Result::default()
        };
        let mut state = AppState {
            screen: Screen::Browse,
            current_site: Some(site("a", "甲站")),
            ..AppState::default()
        };
        assert!(state.apply_loaded(Loaded::Page(Box::new(page))));
        assert!(state.browse.move_down());
        assert_eq!(state.browse.extend()["area"], "大陆");
    }

    #[test]
    fn drag_seek_maps_width_to_at_most_three_minutes() {
        assert_eq!(drag_seek_target(10.0, 0.0, 400.0, Some(60.0)), Some(10.0));
        assert_eq!(drag_seek_target(10.0, 200.0, 400.0, Some(60.0)), Some(40.0));
        assert_eq!(
            drag_seek_target(10.0, 400.0, 400.0, Some(3600.0)),
            Some(190.0)
        );
        assert_eq!(
            drag_seek_target(10.0, -400.0, 400.0, Some(3600.0)),
            Some(0.0)
        );
        assert_eq!(drag_seek_target(10.0, 100.0, 400.0, None), None);
        assert_eq!(drag_seek_target(10.0, 100.0, 0.0, Some(60.0)), None);
    }

    #[test]
    fn scrub_target_maps_horizontal_position_to_time() {
        assert_eq!(scrub_target(0.0, 400.0, Some(120.0)), Some(0.0));
        assert_eq!(scrub_target(100.0, 400.0, Some(120.0)), Some(30.0));
        assert_eq!(scrub_target(400.0, 400.0, Some(120.0)), Some(120.0));
        assert_eq!(scrub_target(500.0, 400.0, Some(120.0)), Some(120.0));
        assert_eq!(scrub_target(100.0, 400.0, None), None);
        assert_eq!(scrub_target(100.0, 0.0, Some(120.0)), None);
    }

    #[test]
    fn scrub_line_marks_position_and_clocks_time() {
        assert_eq!(
            scrub_line(30.0, Some(120.0)),
            "00:30 ━━━━━●━━━━━━━━━━━━━━ 02:00"
        );
        assert_eq!(scrub_line(3725.0, None), "LIVE  1:02:05");
        assert_eq!(scrub_line(0.0, Some(0.0)), "LIVE  00:00");
    }

    #[test]
    fn drag_volume_maps_height_to_zero_through_one() {
        assert!((drag_volume_target(0.5, 0.0, 400.0) - 0.5).abs() < f32::EPSILON);
        assert!((drag_volume_target(0.5, 100.0, 400.0) - 0.25).abs() < f32::EPSILON);
        assert!((drag_volume_target(0.5, -400.0, 400.0) - 1.0).abs() < f32::EPSILON);
        assert!((drag_volume_target(0.5, 400.0, 400.0) - 0.0).abs() < f32::EPSILON);
        assert!((drag_volume_target(0.5, 10.0, 0.0) - 0.5).abs() < f32::EPSILON);
    }

    #[test]
    fn danmaku_scrolls_from_right_to_left_inside_eight_seconds() {
        assert_eq!(danmaku_x(0.0, 8.0), DANMAKU_TRAVEL * 0.75);
        assert_eq!(danmaku_x(4.0, 8.0), DANMAKU_TRAVEL * 0.25);
        assert_eq!(danmaku_x(8.0, 8.0), -DANMAKU_TRAVEL * 0.25);
        assert_eq!(danmaku_x(100.0, 8.0), -DANMAKU_TRAVEL * 0.25);
        assert_eq!(
            danmaku_x(4.0, 4.0),
            -DANMAKU_TRAVEL * 0.25,
            "4 秒档在 4 秒时已完全离场"
        );
    }

    #[test]
    fn reverse_danmaku_mirrors_the_forward_travel() {
        assert_eq!(danmaku_reverse_x(0.0, 8.0), -DANMAKU_TRAVEL * 0.75);
        assert_eq!(danmaku_reverse_x(4.0, 8.0), -DANMAKU_TRAVEL * 0.25);
        assert_eq!(danmaku_reverse_x(8.0, 8.0), DANMAKU_TRAVEL * 0.25);
        assert_eq!(danmaku_reverse_x(100.0, 8.0), DANMAKU_TRAVEL * 0.25);
    }

    #[test]
    fn inline_danmaku_inserts_at_playback_time_and_prunes_old_entries() {
        let entry = |time: f64, text: &str| pholix_danmaku::Entry {
            time,
            mode: 1,
            size: 25.0,
            color: 0x00ff_ffff,
            text: text.to_owned(),
        };
        let mut entries = vec![entry(1.0, "旧"), entry(200.0, "未来")];
        let mut incoming = entry(0.0, "现在");
        incoming.mode = 5;
        insert_inline_danmaku(&mut entries, incoming, 130.0);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].text, "现在");
        assert_eq!(entries[0].time, 130.0);
        assert_eq!(entries[0].mode, 5);
        assert_eq!(entries[1].text, "未来");

        let mut many: Vec<_> = (0..2005)
            .map(|index| entry(100.0 + f64::from(index) * 0.001, "旧"))
            .collect();
        insert_inline_danmaku(&mut many, entry(0.0, "新"), 200.0);
        assert_eq!(many.len(), 2000);
        assert_eq!(many.last().map(|entry| entry.text.as_str()), Some("新"));
    }

    #[test]
    fn fixed_danmaku_stack_instead_of_overlapping() {
        assert_eq!(danmaku_fixed_top(0), 12.0);
        assert_eq!(danmaku_fixed_top(2), 72.0);
        assert_eq!(
            danmaku_fixed_top(DANMAKU_LANES + 3),
            danmaku_fixed_top(DANMAKU_LANES - 1)
        );
        assert_eq!(
            danmaku_fixed_bottom(0, PLAYER_STAGE_HEIGHT),
            PLAYER_STAGE_HEIGHT - 36.0
        );
        assert!(
            danmaku_fixed_bottom(1, PLAYER_STAGE_HEIGHT)
                < danmaku_fixed_bottom(0, PLAYER_STAGE_HEIGHT)
        );
        assert_eq!(danmaku_fixed_bottom(99, 60.0), 12.0);
    }

    #[test]
    fn danmaku_lanes_spread_simultaneous_messages_and_are_stable() {
        let entry = |time: f64, text: &str| pholix_danmaku::Entry {
            time,
            mode: 1,
            size: 24.0,
            color: 0xff_ff_ff,
            text: text.to_owned(),
        };
        let entries: Vec<_> = (0..DANMAKU_LANES)
            .map(|index| entry(0.0, &format!("弹幕{index}")))
            .collect();
        let lanes = danmaku_lane_plan(&entries, 8.0);
        let mut unique = lanes.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), DANMAKU_LANES, "同时出现应各占一行");
        assert_eq!(
            lanes,
            danmaku_lane_plan(&entries, 8.0),
            "同一输入轨道必须稳定"
        );
        assert_eq!(lanes[0], 0);
        assert_eq!(lanes[DANMAKU_LANES - 1], DANMAKU_LANES - 1);
    }

    #[test]
    fn fixed_danmaku_do_not_consume_scrolling_lanes_and_lanes_are_reused() {
        let entry = |time: f64, mode: u8| pholix_danmaku::Entry {
            time,
            mode,
            size: 24.0,
            color: 0xff_ff_ff,
            text: "测试".to_owned(),
        };
        let lanes = danmaku_lane_plan(&[entry(0.0, 5), entry(0.0, 1)], 8.0);
        assert_eq!(lanes[1], 0, "顶部固定弹幕不占滚动轨道");
        let mut entries: Vec<_> = (0..DANMAKU_LANES).map(|_| entry(0.0, 1)).collect();
        entries.extend((0..DANMAKU_LANES).map(|_| entry(10.0, 1)));
        let lanes = danmaku_lane_plan(&entries, 8.0);
        assert_eq!(
            &lanes[DANMAKU_LANES..DANMAKU_LANES * 2],
            &lanes[..DANMAKU_LANES],
            "空闲后应复用"
        );
    }

    #[test]
    fn tapping_a_flag_moves_the_detail_cursor() {
        let vod = pholix_core::model::Vod {
            vod_name: "测试剧".to_owned(),
            vod_play_from: "线路A$$$线路B".to_owned(),
            vod_play_url: "第1集$https://a/1$$$第1集$https://b/1".to_owned(),
            ..pholix_core::model::Vod::default()
        };
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.detail = Some(DetailState::new(vod));
        state.screen = Screen::Detail;
        assert!(state.apply_tap(pholix_ui::Tap::Flag(1)));
        assert_eq!(
            state.detail.as_ref().unwrap().selected_flag().unwrap().flag,
            "线路B"
        );
        state.taps.push(pholix_ui::Tap::Flag(0));
        assert_eq!(state.taps.drain(), vec![pholix_ui::Tap::Flag(0)]);
    }

    /// 测试用预取结果：固定一份直链与线路，`clip` 由测试自行决定状态。
    fn preloaded_sample(episode_url: &str, flag: &str) -> PreloadedVod {
        PreloadedVod {
            episode_url: episode_url.to_owned(),
            flag: flag.to_owned(),
            source: episode_url.to_owned(),
            header: Default::default(),
            result: None,
            clip: new_clip(episode_url, &Default::default()),
        }
    }

    #[test]
    fn a_failed_preload_is_discarded_and_only_the_requested_episode_is_taken() {
        let target = preloaded_sample("https://a/2.m3u8", "线路A");
        assert!(preload_matches(&target, "https://a/2.m3u8", "线路A"));
        assert!(
            !preload_matches(&target, "https://a/2.m3u8", "线路B"),
            "线路不同的预取不能接管"
        );
        assert!(
            !preload_matches(&target, "https://a/3.m3u8", "线路A"),
            "不是请求的这一集时不能接管"
        );
        // 解码失败态无法在测试环境注入（取决于宿主解码器），由 `accepts_preload` 的失败分支负责丢弃。
        assert!(accepts_preload(&target, "https://a/2.m3u8", "线路A"));
    }

    #[test]
    fn preload_waits_for_the_setting_and_targets_the_adjacent_episode() {
        let vod = pholix_core::model::Vod {
            vod_name: "测试剧".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://a/1.m3u8#第2集$https://a/2.m3u8".to_owned(),
            ..pholix_core::model::Vod::default()
        };
        let mut state = AppState {
            detail: Some(DetailState::new(vod)),
            current_site: Some(Site::default()),
            ..AppState::default()
        };
        assert_eq!(
            state.next_preload_episode(),
            Some(("https://a/2.m3u8".to_owned(), "线路A".to_owned()))
        );
        state.begin_preload_watch(true);
        assert!(!state.preloader.is_waiting(), "默认关闭预取");
        assert!(state.settings.select(14));
        assert!(state.settings.activate());
        assert_eq!(
            state.settings.take_action(),
            Some(SettingsAction::Changed),
            "预取开关应落盘"
        );
        state.begin_preload_watch(true);
        assert!(state.preloader.is_waiting());
        assert!(!state.preload_tick(0.0, true));
        assert!(!state.preload_tick(14.0, true), "未满 15 秒不触发");
        assert!(state.preload_tick(15.5, true), "累计满 15 秒触发");
        assert!(state.preload_target.is_some());
        assert!(state.preload_job.is_none());
        // 后端在测试环境里不会把假地址推进到失败态，失败分支由 `accepts_preload` 单独钉住；
        // 这里验证未失败的预取会被接管，且只接管请求的那一集。
        assert!(
            state.take_preloaded("https://a/2.m3u8", "线路B").is_none(),
            "线路不符的预取不能接管"
        );
        state.preload_target = Some(preloaded_sample("https://a/2.m3u8", "线路A"));
        assert!(
            state.take_preloaded("https://a/2.m3u8", "线路A").is_some(),
            "未失败的预取应被接管"
        );
        state.detail.as_mut().unwrap().select_episode(1);
        assert!(state.next_preload_episode().is_none(), "末集没有下一集");
        state.clear_preload();
        assert!(!state.preloader.is_waiting());
    }

    #[test]
    fn covers_only_apply_to_the_visible_page() {
        const PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15,
            0, 1, 5, 1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        let mut state = AppState {
            screen: Screen::List,
            list: Some(ListState::new(
                "电影",
                vec![pholix_core::model::Vod::default()],
            )),
            ..AppState::default()
        };
        assert!(state.set_cover(CoverSlot::List(0), PNG.to_vec()));
        state.screen = Screen::Home;
        assert!(!state.set_cover(CoverSlot::List(0), PNG.to_vec()));
        let epoch = state.cover_epoch;
        state.reset_covers();
        assert_eq!(state.cover_epoch, epoch + 1);
        assert!(state.cover_queue.is_empty());
    }

    #[test]
    fn removing_a_history_entry_clamps_the_cursor() {
        let record = |key: &str| pholix_store::model::HistoryRecord {
            key: key.to_owned(),
            ..pholix_store::model::HistoryRecord::default()
        };
        let mut state = HistoryState::new(vec![record("a"), record("b")]);
        assert!(state.move_down());
        assert_eq!(state.remove_selected().as_deref(), Some("b"));
        assert_eq!(state.selected().unwrap().key, "a");
        assert_eq!(state.remove_selected().as_deref(), Some("a"));
        assert!(state.remove_selected().is_none());
    }

    #[test]
    fn local_subtitles_decode_gbk_and_parse() {
        let srt = b"1\n00:00:01,000 --> 00:00:02,000\n\xc4\xe3\xba\xc3\n";
        let cues = local_subtitle("a.srt", srt).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "你好");
        assert!(local_subtitle("a.bin", srt).is_err(), "未知扩展名必须拒绝");
        let mut huge = Vec::new();
        huge.resize(MAX_LOCAL_SUBTITLE_BYTES + 1, b' ');
        assert!(local_subtitle("a.srt", &huge).is_err(), "超大文件必须拒绝");
    }

    #[test]
    fn picking_a_local_subtitle_attaches_and_enables_it() {
        let mut state = AppState {
            screen: Screen::Player,
            ..AppState::default()
        };
        state.ensure_media();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        rt.state.taps.push(pholix_ui::Tap::PlayerLocalSubtitle);
        rt.frame(0.1);
        assert!(rt.file_dialog_handles(), "必须弹出文件选择器");
        let srt = b"1\n00:00:01,000 --> 00:00:02,000\nlocal\n".to_vec();
        rt.resolve_file_dialog_handle(Some(rune::FileHandle::from_bytes("local.srt", srt)))
            .unwrap();
        rt.frame(0.2);
        assert_eq!(rt.state.subtitles.len(), 1);
        assert_eq!(rt.state.subtitles[0].text, "local");
        assert!(rt.state.subtitle_on);
        assert_eq!(rt.state.sub_tracks.last().unwrap().url, "local:local.srt");
    }

    #[test]
    fn exporting_the_current_subtitle_writes_srt_through_the_save_dialog() {
        let mut state = AppState {
            screen: Screen::Player,
            ..AppState::default()
        };
        state.player_title = "测试/电影".to_owned();
        state.subtitles = vec![pholix_subtitle::Cue {
            start: 1.0,
            end: 2.5,
            text: "第一句".to_owned(),
        }];
        state.ensure_media();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        rt.state.taps.push(pholix_ui::Tap::PlayerSubtitleExport);
        rt.frame(0.1);
        assert!(rt.file_dialog_handles(), "必须弹出保存对话框");
        assert_eq!(
            rt.file_dialog()
                .map(|(kind, options)| (kind, options.file_name.clone())),
            Some((rune::FileDialogKind::Save, Some("测试电影.srt".to_owned())))
        );
        let sink = rune::FileHandle::from_bytes("测试电影.srt", Vec::new());
        rt.resolve_file_dialog_handle(Some(sink.clone())).unwrap();
        rt.frame(0.2);
        assert_eq!(
            String::from_utf8(sink.read_bytes().unwrap()).unwrap(),
            "1\n00:00:01,000 --> 00:00:02,500\n第一句\n"
        );
        assert_eq!(
            rt.state.subtitle_note,
            pholix_ui::tf!("subtitle.exported", ("name", &"测试电影.srt"))
        );
        assert!(
            rt.state
                .logs
                .iter()
                .any(|line| line.contains(&pholix_ui::tf!(
                    "subtitle.exported",
                    ("name", &"测试电影.srt")
                ))),
            "导出成功要写日志"
        );
    }

    #[test]
    fn exporting_without_subtitles_notes_the_reason() {
        let mut state = AppState {
            screen: Screen::Player,
            ..AppState::default()
        };
        state.ensure_media();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        rt.state.taps.push(pholix_ui::Tap::PlayerSubtitleExport);
        rt.frame(0.1);
        assert!(!rt.file_dialog_handles(), "没有字幕时不弹保存对话框");
        assert_eq!(
            rt.state.subtitle_note,
            pholix_ui::t!("subtitle.err_nothing_to_export")
        );
    }

    #[test]
    fn subtitle_export_stem_strips_path_and_control_characters() {
        assert_eq!(subtitle_export_stem(" 测试:电影/01 "), "测试电影01");
        assert_eq!(subtitle_export_stem(".."), "subtitle");
        assert_eq!(subtitle_export_stem("a\nb"), "ab");
        assert_eq!(subtitle_export_stem(""), "subtitle");
    }

    #[test]
    fn remote_screenshot_forwards_capture_failures() {
        let state = AppState::default();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        let (reply_tx, reply_rx) = mpsc::channel();
        rt.update(|state: &mut AppState, tx: &mut Tx| {
            state.capture_screenshot(tx, pholix_remote::ScreenshotRequest::new(reply_tx));
        });
        let captures = rt.core_mut().take_frame_captures();
        assert_eq!(captures.len(), 1, "应排队一帧截图");
        rt.core_mut()
            .answer_frame_capture(captures[0].id, Err(rune::CaptureError::WindowClosed));
        rt.frame(0.1);
        assert_eq!(
            reply_rx.try_recv().unwrap(),
            Err("window closed before frame capture completed".to_owned())
        );
        assert!(
            rt.state
                .logs
                .iter()
                .any(|line| line.contains(&pholix_ui::tf!(
                    "remote.screenshot_failed",
                    ("error", &"window closed before frame capture completed")
                )))
        );
    }

    #[test]
    fn parse_open_url_handles_scheme_and_plain_links() {
        assert_eq!(
            parse_open_url(
                "pholix://play?url=https%3A%2F%2Fcdn.test%2Fa.m3u8&title=%E7%94%B5%E5%BD%B1"
            ),
            Ok(("https://cdn.test/a.m3u8".to_owned(), "电影".to_owned()))
        );
        assert_eq!(
            parse_open_url("PHOLIX://play/?url=https://cdn.test/a.m3u8"),
            Ok((
                "https://cdn.test/a.m3u8".to_owned(),
                pholix_ui::t!("app.share_title").to_owned()
            ))
        );
        assert_eq!(
            parse_open_url("https://cdn.test/a.m3u8"),
            Ok((
                "https://cdn.test/a.m3u8".to_owned(),
                pholix_ui::t!("app.external_title").to_owned()
            ))
        );
        assert_eq!(
            parse_open_url("pholix://play?url=https://cdn.test/a.m3u8&title=a%0Ab"),
            Ok(("https://cdn.test/a.m3u8".to_owned(), "ab".to_owned()))
        );
        assert!(parse_open_url("pholix://play").is_err());
        assert!(parse_open_url("pholix://play?url=ftp://cdn.test/a.m3u8").is_err());
        assert!(parse_open_url("pholix://search?word=x").is_err());
        assert!(parse_open_url("ftp://cdn.test/a.m3u8").is_err());
    }

    #[test]
    fn sniff_play_url_extracts_the_first_http_link() {
        assert_eq!(
            sniff_play_url("看这个 https://cdn.test/a.m3u8 很好看").as_deref(),
            Some("https://cdn.test/a.m3u8")
        );
        assert_eq!(
            sniff_play_url("链接：https://cdn.test/a.m3u8。").as_deref(),
            Some("https://cdn.test/a.m3u8")
        );
        assert_eq!(
            sniff_play_url("（http://cdn.test/b.mp4）").as_deref(),
            Some("http://cdn.test/b.mp4")
        );
        assert_eq!(sniff_play_url("没有链接"), None);
        assert_eq!(sniff_play_url("https://"), None);
    }

    #[test]
    fn spider_debug_play_urls_reach_the_player() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state
            .spider_tx
            .send("https://cdn.test/spider.m3u8".to_owned())
            .unwrap();
        assert!(state.poll_spider_play());
        assert_eq!(state.screen, Screen::Player);
        assert_eq!(state.player_title, pholix_ui::t!("app.debug_title"));
        assert!(state.media.is_some());
        assert!(state.logs.iter().any(|line| line.contains(&pholix_ui::tf!(
            "log.debug_play",
            ("url", &"https://cdn.test/spider.m3u8")
        ))));
        assert!(!state.poll_spider_play());
    }

    #[test]
    fn open_url_plays_the_link_in_the_player() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        let mut tx = Tx::default();
        on_open_url(
            &mut state,
            "pholix://play?url=https%3A%2F%2Fcdn.test%2Fa.m3u8&title=%E7%94%B5%E5%BD%B1",
            &mut tx,
        );
        assert_eq!(state.screen, Screen::Player);
        assert_eq!(state.player_title, "电影");
        assert!(state.media.is_some());
        assert!(state.logs.iter().any(|line| line.contains("深链")));
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        on_open_url(&mut state, "pholix://bad", &mut tx);
        assert_ne!(state.screen, Screen::Player);
        assert!(
            state
                .error
                .as_deref()
                .is_some_and(|error| error.starts_with("无法打开链接："))
        );
    }

    #[test]
    fn incoming_share_plays_the_first_url() {
        let mut content = rune::SharedContent::default();
        content.text = Some("推荐 https://cdn.test/share.m3u8 好看".to_owned());
        content.subject = Some("好片".to_owned());
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        let mut tx = Tx::default();
        on_share(&mut state, content, &mut tx);
        assert_eq!(state.screen, Screen::Player);
        assert_eq!(state.player_title, "好片");
        assert!(state.media.is_some());

        let mut content = rune::SharedContent::default();
        content.text = Some("没有地址".to_owned());
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        on_share(&mut state, content, &mut tx);
        assert_ne!(state.screen, Screen::Player);
        assert_eq!(
            state.error.as_deref(),
            Some(pholix_ui::t!("app.share_no_url"))
        );
    }

    #[test]
    fn sharing_the_current_playback_opens_the_share_sheet() {
        let mut state = AppState {
            screen: Screen::Player,
            player_title: "测试电影".to_owned(),
            player_artist: "第1集".to_owned(),
            episode_url: "https://cdn.test/1.m3u8".to_owned(),
            ..AppState::default()
        };
        state.ensure_media();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        rt.state.taps.push(pholix_ui::Tap::PlayerShare);
        rt.frame(0.1);
        let share = rt.core().share_json().expect("必须调起系统分享面板");
        assert_eq!(share["url"], "https://cdn.test/1.m3u8");
        assert_eq!(share["title"], "测试电影 第1集");
        rt.resolve_share(Ok(Some("Mail".to_owned()))).unwrap();
        rt.frame(0.2);
        assert_eq!(
            rt.state.subtitle_note,
            pholix_ui::tf!("subtitle.shared", ("target", &"Mail"))
        );
        assert!(
            rt.state
                .logs
                .iter()
                .any(|line| line.contains(&pholix_ui::tf!("subtitle.shared", ("target", &"Mail")))),
            "分享成功要写日志"
        );
    }

    #[test]
    fn sharing_without_a_playback_url_notes_the_reason() {
        let mut state = AppState {
            screen: Screen::Player,
            ..AppState::default()
        };
        state.ensure_media();
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        rt.state.taps.push(pholix_ui::Tap::PlayerShare);
        rt.frame(0.1);
        assert!(rt.core().share_json().is_none(), "没有地址时不弹分享面板");
        assert_eq!(
            rt.state.subtitle_note,
            pholix_ui::t!("subtitle.err_nothing_to_share")
        );
    }

    #[test]
    fn subtitle_font_file_name_keeps_supported_extension_and_sanitizes() {
        assert!(is_font_file("思源黑体.TTF"));
        assert!(is_font_file("a.otc"));
        assert!(!is_font_file("notes.txt"));
        assert_eq!(
            subtitle_font_file_name("C:\\字体\\思源 黑体.OTF"),
            "思源 黑体.otf"
        );
        assert_eq!(subtitle_font_file_name("..ttf"), "font.ttf");
        let long = format!("{}.ttf", "字".repeat(60));
        let cleaned = subtitle_font_file_name(&long);
        assert_eq!(cleaned.chars().count(), 48 + 4);
    }

    #[test]
    fn subtitle_font_bytes_are_read_from_the_font_directory() {
        let dir = std::env::temp_dir().join(format!(
            "pholix-font-read-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.ttf"), b"font-bytes").unwrap();
        assert_eq!(
            read_subtitle_font(&dir, "a.ttf").as_deref(),
            Some(b"font-bytes".as_slice())
        );
        assert!(read_subtitle_font(&dir, "missing.ttf").is_none());
        assert!(read_subtitle_font(&dir, "a.txt").is_none());
        assert!(read_subtitle_font(&dir, " ").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn applying_a_subtitle_font_registers_and_persists_it() {
        let Some(bytes) = [
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ]
        .iter()
        .find_map(|path| std::fs::read(path).ok()) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!(
            "pholix-font-apply-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let state = AppState::with_home(HomeState::new(Vec::new()));
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        let mut applied = false;
        rt.update(|state: &mut AppState, tx: &mut Tx| {
            applied = state.apply_external_font(
                FontSlot::Subtitle,
                tx,
                "测试 字体.ttf",
                &bytes,
                Some(&dir),
            );
        });
        assert!(applied);
        let family = rt.state.subtitle_font_family.clone().unwrap();
        assert!(!family.is_empty(), "注册字体后应得到字体族名");
        assert_eq!(
            rt.state.settings.settings().subtitle_font_file,
            "测试 字体.ttf"
        );
        assert_eq!(std::fs::read(dir.join("测试 字体.ttf")).unwrap(), bytes);
        assert!(
            rt.state
                .logs
                .iter()
                .any(|line| line.contains("已设置字幕字体")),
            "设置成功要写日志"
        );
        assert!(rt.state.settings.select(37));
        assert!(rt.state.settings.activate());
        assert!(rt.state.handle_settings_action());
        assert!(rt.state.subtitle_font_family.is_none());
        assert_eq!(rt.state.settings.settings().subtitle_font_file, "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn applying_a_danmaku_font_registers_and_resets_it() {
        let Some(bytes) = [
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ]
        .iter()
        .find_map(|path| std::fs::read(path).ok()) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!(
            "pholix-danmaku-font-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let state = AppState::with_home(HomeState::new(Vec::new()));
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        let mut applied = false;
        rt.update(|state: &mut AppState, tx: &mut Tx| {
            applied = state.apply_external_font(
                FontSlot::Danmaku,
                tx,
                "弹幕 字体.OTF",
                &bytes,
                Some(&dir),
            );
        });
        assert!(applied);
        assert!(rt.state.danmaku_font_family.is_some());
        assert!(rt.state.subtitle_font_family.is_none());
        assert_eq!(
            rt.state.settings.settings().danmaku_font_file,
            "弹幕 字体.otf"
        );
        assert_eq!(std::fs::read(dir.join("弹幕 字体.otf")).unwrap(), bytes);
        assert!(
            rt.state
                .logs
                .iter()
                .any(|line| line.contains("已设置弹幕字体")),
            "设置成功要写日志"
        );
        assert!(rt.state.settings.select(39));
        assert!(rt.state.settings.activate());
        assert!(rt.state.handle_settings_action());
        assert!(rt.state.danmaku_font_family.is_none());
        assert_eq!(rt.state.settings.settings().danmaku_font_file, "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn picking_a_subtitle_font_rejects_non_font_files() {
        let mut state = AppState {
            screen: Screen::Settings,
            ..AppState::default()
        };
        state.pending_font_pick = Some(FontSlot::Subtitle);
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);
        assert!(rt.file_dialog_handles(), "必须弹出字体选择器");
        rt.resolve_file_dialog_handle(Some(rune::FileHandle::from_bytes(
            "notes.txt",
            b"x".to_vec(),
        )))
        .unwrap();
        rt.frame(0.1);
        assert_eq!(
            rt.state.error.as_deref(),
            Some("不支持的字体文件（TTF/OTF/TTC/OTC）")
        );
        assert!(rt.state.subtitle_font_family.is_none());
    }

    #[test]
    fn switching_to_a_local_track_reuses_parsed_cues() {
        use pholix_core::model::Sub;
        use pholix_subtitle::Cue;
        let cues = vec![Cue {
            start: 1.0,
            end: 2.0,
            text: "本地".to_owned(),
        }];
        let mut state = AppState::with_home(HomeState::new(vec![site("a", "甲站")]));
        state
            .local_subtitles
            .insert("local:a.srt".to_owned(), cues.clone());
        state.sub_tracks = vec![Sub {
            url: "local:a.srt".to_owned(),
            name: "a.srt".to_owned(),
            ..Sub::default()
        }];
        state.sub_index = 0;
        state.fetch_subtitle();
        assert_eq!(state.subtitles, cues);
        assert_eq!(
            track_format(&state.sub_tracks[0]),
            Some(pholix_subtitle::Format::Srt)
        );
    }

    #[test]
    fn zip_archive_expands_into_selectable_subtitle_tracks() {
        use pholix_core::model::Sub;
        use pholix_subtitle::Format;
        use pholix_subtitle::archive::Extracted;
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.screen = Screen::Player;
        state.sub_tracks = vec![Sub {
            url: "https://dl.example/a.zip".to_owned(),
            name: "a.zip".to_owned(),
            ..Default::default()
        }];
        state.sub_index = 0;
        let entries = vec![
            Extracted {
                name: "en.srt".to_owned(),
                format: Format::Srt,
                text: "1\n00:00:01,000 --> 00:00:02,000\nEnglish\n".to_owned(),
            },
            Extracted {
                name: "zh.ass".to_owned(),
                format: Format::Ass,
                text: "Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,中文\n".to_owned(),
            },
            Extracted {
                name: "broken.vtt".to_owned(),
                format: Format::Vtt,
                text: "   \n".to_owned(),
            },
        ];
        assert!(state.apply_archive_subtitles("https://dl.example/a.zip", entries));
        assert_eq!(state.sub_tracks.len(), 2);
        assert_eq!(state.sub_tracks[0].name, "en.srt");
        assert_eq!(state.sub_tracks[0].format, "srt");
        assert_eq!(state.sub_tracks[1].name, "zh.ass");
        assert_eq!(state.sub_tracks[1].format, "ass");
        assert!(state.sub_tracks.iter().all(|sub| !is_zip_track(sub)));
        assert!(state.subtitles[0].text.contains("English"));
        assert!(
            state
                .subtitle_note
                .contains(&pholix_ui::tf!("subtitle.archive_tracks", ("count", &2)))
        );
        assert!(state.subtitle_on);
        assert!(state.cycle_subtitle());
        assert!(state.subtitles[0].text.contains("中文"));
        assert!(state.cycle_subtitle());
        assert!(state.subtitles[0].text.contains("English"));
        assert!(state.subtitle_pending.is_none());
        assert_eq!(
            state.subtitle_track_label(),
            Some(pholix_ui::tf!(
                "player.subtitle_track_n",
                ("index", &1),
                ("total", &2)
            ))
        );

        assert!(!state.apply_archive_subtitles("https://dl.example/a.zip", Vec::new()));
        assert!(!state.apply_archive_subtitles("https://dl.example/missing.zip", Vec::new()));
    }

    #[test]
    fn archive_without_playable_entries_keeps_the_zip_track() {
        use pholix_core::model::Sub;
        use pholix_subtitle::Format;
        use pholix_subtitle::archive::Extracted;
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.sub_tracks = vec![Sub {
            url: "https://dl.example/a.zip".to_owned(),
            name: "a.zip".to_owned(),
            ..Default::default()
        }];
        state.sub_index = 0;
        assert!(state.apply_archive_subtitles(
            "https://dl.example/a.zip",
            vec![Extracted {
                name: "empty.srt".to_owned(),
                format: Format::Srt,
                text: String::new(),
            }],
        ));
        assert_eq!(state.sub_tracks.len(), 1);
        assert!(is_zip_track(&state.sub_tracks[0]));
        assert_eq!(state.subtitle_note, pholix_ui::t!("subtitle.archive_empty"));
    }

    #[test]
    fn track_format_requires_http_and_a_known_extension() {
        use pholix_core::model::Sub;
        let mut sub = Sub {
            url: "https://s/a.srt".to_owned(),
            ..Sub::default()
        };
        assert_eq!(track_format(&sub), Some(pholix_subtitle::Format::Srt));
        sub.format = "ass".to_owned();
        assert_eq!(track_format(&sub), Some(pholix_subtitle::Format::Ass));
        sub.url = "file:///a.srt".to_owned();
        sub.format.clear();
        assert_eq!(track_format(&sub), None);
        sub.url = "local:a.srt".to_owned();
        assert_eq!(track_format(&sub), Some(pholix_subtitle::Format::Srt));
        sub.url = "https://s/a.bin".to_owned();
        assert_eq!(track_format(&sub), None);
        sub.url = "opensubtitles:5".to_owned();
        sub.format.clear();
        assert_eq!(track_format(&sub), Some(pholix_subtitle::Format::Srt));
        sub.url = "opensubtitles:0".to_owned();
        assert_eq!(track_format(&sub), None);
    }

    #[test]
    fn open_subtitles_items_use_lazy_placeholders() {
        use pholix_subtitle::service::{Item, Service};
        let item = Item {
            id: 5,
            name: "Show.srt".to_owned(),
            url: String::new(),
            language: "en".to_owned(),
            service: Service::OpenSubtitles,
        };
        let sub = sub_from_item(item);
        assert_eq!(sub.url, "opensubtitles:5");
        assert_eq!(sub.format, "srt");
        assert_eq!(sub.lang, "en");
        let other = Item {
            id: 7,
            name: "a.srt".to_owned(),
            url: String::new(),
            language: "en".to_owned(),
            service: Service::Subdl,
        };
        assert!(sub_from_item(other).url.is_empty());
    }

    #[test]
    fn apply_subtitle_payload_caches_resolved_links_and_reports_failures() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        assert!(state.apply_subtitle_payload(SubtitlePayload::Resolved {
            placeholder: "opensubtitles:5".to_owned(),
            link: "https://dl.example/a.srt".to_owned(),
            cues: vec![pholix_subtitle::Cue {
                start: 0.0,
                end: 1.0,
                text: "hi".to_owned(),
            }],
        }));
        assert_eq!(
            state
                .resolved_subtitles
                .get("opensubtitles:5")
                .map(String::as_str),
            Some("https://dl.example/a.srt")
        );
        assert_eq!(state.subtitles.len(), 1);
        assert!(state.apply_subtitle_payload(SubtitlePayload::Failed(
            "HTTP 429 请求过于频繁或超出配额".to_owned()
        )));
        assert!(state.subtitle_note.contains("429"));
    }

    #[test]
    fn translated_subtitle_appends_a_local_track_and_keeps_existing_ones() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.sub_tracks = vec![pholix_core::model::Sub {
            url: "local:旧字幕.srt".to_owned(),
            name: "旧字幕.srt".to_owned(),
            ..Default::default()
        }];
        state
            .local_subtitles
            .insert("local:旧字幕.srt".to_owned(), Vec::new());
        state.subtitle_on = false;
        state.subtitle_delay = 2.0;
        assert!(state.apply_subtitle_payload(SubtitlePayload::Translated {
            target: "zh-CN".to_owned(),
            cues: vec![pholix_subtitle::Cue {
                start: 1.0,
                end: 2.0,
                text: "你好".to_owned(),
            }],
            cache_key: None,
            chatgpt: None,
        }));
        assert_eq!(state.sub_tracks.len(), 2);
        assert_eq!(state.sub_index, 1);
        assert_eq!(state.sub_tracks[1].url, "local:translate-zh-CN.srt");
        assert_eq!(state.sub_tracks[1].name, "翻译（zh-CN）");
        assert_eq!(
            track_format(&state.sub_tracks[1]),
            Some(pholix_subtitle::Format::Srt)
        );
        assert!(state.local_subtitles.contains_key("local:旧字幕.srt"));
        assert!(
            state
                .local_subtitles
                .contains_key("local:translate-zh-CN.srt")
        );
        assert!(state.subtitle_on);
        assert!((state.subtitle_delay).abs() < f64::EPSILON);
        assert_eq!(state.subtitles[0].text, "你好");
        assert_eq!(
            state.subtitle_note,
            pholix_ui::tf!("translate.done", ("target", &"zh-CN"))
        );
        assert!(state.subtitle_pending.is_none());
    }

    #[test]
    fn translate_cues_keeps_blank_cues_and_preserves_timing() {
        let cues = vec![
            pholix_subtitle::Cue {
                start: 0.0,
                end: 1.0,
                text: "hello".to_owned(),
            },
            pholix_subtitle::Cue {
                start: 1.0,
                end: 2.0,
                text: "  ".to_owned(),
            },
        ];
        let mut seen = Vec::new();
        let translated = translate_cues_batched(&cues, |texts| {
            seen = texts.to_vec();
            Ok(texts.iter().map(|text| format!("[{text}]")).collect())
        })
        .unwrap();
        assert_eq!(seen, vec!["hello".to_owned()]);
        assert_eq!(translated[0].text, "[hello]");
        assert_eq!(translated[0].start, 0.0);
        assert_eq!(translated[0].end, 1.0);
        assert_eq!(translated[1].text, "  ");
        assert_eq!(translated[1].start, 1.0);
        assert_eq!(translated[1].end, 2.0);
        let error = translate_cues_batched(&cues, |_| Err("boom".to_owned())).unwrap_err();
        assert_eq!(error, "boom");
        let error = translate_cues_batched(&cues, |_| Ok(Vec::new())).unwrap_err();
        assert_eq!(error, pholix_ui::t!("translate.err_count_mismatch"));
        let blank = vec![pholix_subtitle::Cue {
            start: 0.0,
            end: 1.0,
            text: " ".to_owned(),
        }];
        let untouched = translate_cues_batched(&blank, |_| panic!("全空字幕不请求翻译")).unwrap();
        assert_eq!(untouched[0].text, " ");

        let repeated = vec![
            pholix_subtitle::Cue {
                start: 0.0,
                end: 1.0,
                text: " hello ".to_owned(),
            },
            pholix_subtitle::Cue {
                start: 1.0,
                end: 2.0,
                text: "hello".to_owned(),
            },
        ];
        let mut requested = Vec::new();
        let translated = translate_cues_batched(&repeated, |texts| {
            requested = texts.to_vec();
            Ok(texts.iter().map(|text| format!("[{text}]")).collect())
        })
        .unwrap();
        assert_eq!(requested, vec!["hello".to_owned()], "重复文本只翻译一次");
        assert_eq!(translated[0].text, "[hello]");
        assert_eq!(translated[1].text, "[hello]");
    }

    #[test]
    fn translation_task_reports_progress_and_cancels() {
        let mut state = AppState::default();
        let task = Arc::new(TranslationTask::default());
        state.translation_task = Some(Arc::clone(&task));
        task.report(1, 3);
        assert!(state.poll_translation_progress());
        assert_eq!(
            state.subtitle_note,
            pholix_ui::tf!("translate.progress", ("done", &1), ("total", &3))
        );
        assert!(!state.poll_translation_progress(), "相同进度不重复刷新");
        task.report(3, 3);
        assert!(state.poll_translation_progress());
        assert_eq!(
            state.subtitle_note,
            pholix_ui::tf!("translate.progress", ("done", &3), ("total", &3))
        );
        state.cancel_translation_task();
        assert!(task.cancelled());
        assert!(state.translation_task.is_none());
        assert_eq!(
            ensure_not_cancelled(&task).unwrap_err(),
            pholix_ui::t!("translate.err_cancelled")
        );
        assert!(!state.poll_translation_progress());
    }

    #[test]
    fn translate_subtitles_without_subtitles_explains_and_defaults_language() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.translate_subtitles();
        assert_eq!(
            state.subtitle_note,
            pholix_ui::t!("translate.err_nothing_to_translate")
        );
        let mut settings = Settings {
            subtitle_translate_lang: "  ".to_owned(),
            ..Settings::default()
        };
        settings.config_translation.target_language = "fr".to_owned();
        assert_eq!(subtitle_translate_language(&settings), "fr");
        settings.config_translation.target_language = "bogus".to_owned();
        assert_eq!(subtitle_translate_language(&settings), "zh-CN");
        settings.subtitle_translate_lang = "th".to_owned();
        assert_eq!(subtitle_translate_language(&settings), "th");
    }

    #[test]
    fn open_subtitles_tracks_reuse_the_cached_link() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 1024];
            let _ = socket.read(&mut buffer);
            let body = "1\n00:00:01,000 --> 00:00:02,000\n你好\n";
            let _ = socket.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
        });
        let placeholder = pholix_subtitle::service::open_subtitles_placeholder(5);
        let link = format!("http://{address}/a.srt");
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.sub_tracks = vec![pholix_core::model::Sub {
            url: placeholder.clone(),
            name: "Show.srt".to_owned(),
            format: "srt".to_owned(),
            ..pholix_core::model::Sub::default()
        }];
        state.resolved_subtitles.insert(placeholder, link);
        state.fetch_subtitle();
        let payload = state.subtitle_pending.take().unwrap().recv().unwrap();
        server.join().unwrap();
        assert!(state.apply_subtitle_payload(payload));
        assert_eq!(state.subtitles.len(), 1);
        assert!(state.subtitles[0].text.contains("你好"));
    }

    #[test]
    fn zip_tracks_are_detected_from_name_or_url() {
        use pholix_core::model::Sub;
        assert!(is_zip_track(&Sub {
            name: "release.zip".to_owned(),
            ..Sub::default()
        }));
        assert!(is_zip_track(&Sub {
            url: "https://dl.example/a.ZIP".to_owned(),
            ..Sub::default()
        }));
        assert!(!is_zip_track(&Sub {
            url: "https://example/a.srt".to_owned(),
            ..Sub::default()
        }));
    }

    #[test]
    fn online_subtitles_merge_by_url_and_ignore_empty_urls() {
        use pholix_core::model::Sub;
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.sub_tracks = vec![Sub {
            url: "https://s/a.srt".to_owned(),
            name: "已有".to_owned(),
            ..Sub::default()
        }];
        let added = state.merge_online_subtitles(vec![
            Sub {
                url: "https://s/a.srt".to_owned(),
                ..Sub::default()
            },
            Sub {
                url: String::new(),
                name: "空".to_owned(),
                ..Sub::default()
            },
            Sub {
                url: "https://s/b.ass".to_owned(),
                name: "新字幕".to_owned(),
                format: "ass".to_owned(),
                ..Sub::default()
            },
        ]);
        assert_eq!(added, 1);
        assert_eq!(state.sub_tracks.len(), 2);
        assert_eq!(state.sub_tracks[1].name, "新字幕");
    }

    #[test]
    fn danmaku_target_accepts_spider_sources() {
        let sources = vec![Danmaku {
            url: "spider://demo/42".to_owned(),
            ..Danmaku::default()
        }];
        assert_eq!(
            danmaku_target(&sources, "https://v.qq.com/x"),
            "spider://demo/42"
        );
    }

    #[test]
    fn danmaku_target_skips_unrecognized_plugin_sources() {
        let sources = vec![
            Danmaku {
                url: "https://unknown.test/feed".to_owned(),
                ..Danmaku::default()
            },
            Danmaku {
                url: "https://www.bilibili.com/video/BV1".to_owned(),
                ..Danmaku::default()
            },
        ];
        assert_eq!(
            danmaku_target(&sources, "https://v.qq.com/x"),
            "https://www.bilibili.com/video/BV1"
        );
        assert_eq!(
            danmaku_target(&sources[..1], "https://v.qq.com/x"),
            "https://v.qq.com/x"
        );
    }

    #[test]
    fn danmaku_sources_respect_the_load_switch() {
        use pholix_core::model::Danmaku;
        let source = Danmaku {
            name: "插件".to_owned(),
            url: "https://www.bilibili.com/video/BV1".to_owned(),
        };
        let mut state = AppState::default();
        state.set_danmaku_sources(vec![source.clone()]);
        assert!(
            state.danmaku_sources.is_empty(),
            "关闭「加载弹幕」时忽略插件下发的弹幕源"
        );
        state.settings = SettingsState::new(Settings {
            danmaku_load: true,
            ..Settings::default()
        });
        state.set_danmaku_sources(vec![source]);
        state.rebuild_danmaku_tracks();
        assert_eq!(state.danmaku_sources.len(), 1);
        assert_eq!(state.danmaku_tracks, vec![source_url()]);
    }

    fn source_url() -> String {
        "https://www.bilibili.com/video/BV1".to_owned()
    }

    #[test]
    fn danmaku_search_respects_spider_first_and_stale_episodes() {
        use pholix_danmaku::search::ApiItem;
        let plugin = pholix_core::model::Danmaku {
            name: "插件".to_owned(),
            url: "https://www.bilibili.com/video/BV1".to_owned(),
        };
        let mut state = AppState {
            screen: Screen::Player,
            history_key: "site@@@100@@@0".to_owned(),
            episode_url: "https://example.com/1.m3u8".to_owned(),
            settings: SettingsState::new(Settings {
                danmaku_load: true,
                danmaku_spider_first: true,
                ..Settings::default()
            }),
            danmaku_sources: vec![plugin],
            ..AppState::default()
        };
        state.rebuild_danmaku_tracks();
        state.config_danmaku = "https://api.test/s?name={name}".to_owned();
        assert_eq!(
            state.effective_danmaku_api(),
            "https://api.test/s?name={name}"
        );

        state.danmaku_search_key = Some((state.history_key.clone(), state.episode_url.clone()));
        state.apply_danmaku_search(Ok(vec![ApiItem {
            name: "弹幕库".to_owned(),
            url: "https://www.bilibili.com/video/BV2".to_owned(),
        }]));
        assert_eq!(state.danmaku_sources.len(), 2, "插件优先时追加搜索结果");
        assert_eq!(state.danmaku_tracks[0], source_url());
        assert_eq!(state.danmaku_index, 0, "插件源仍保持选中");

        state.danmaku_search_key = Some((
            state.history_key.clone(),
            "https://example.com/2.m3u8".to_owned(),
        ));
        state.apply_danmaku_search(Ok(vec![ApiItem {
            name: "过期".to_owned(),
            url: "https://www.bilibili.com/video/BV3".to_owned(),
        }]));
        assert_eq!(state.danmaku_sources.len(), 2, "切集后的旧结果应丢弃");

        state.settings = SettingsState::new(Settings {
            danmaku_load: true,
            danmaku_spider_first: false,
            ..Settings::default()
        });
        state.danmaku_search_key = Some((state.history_key.clone(), state.episode_url.clone()));
        state.apply_danmaku_search(Ok(vec![ApiItem {
            name: "弹幕库".to_owned(),
            url: "spider://missing/1".to_owned(),
        }]));
        assert_eq!(state.danmaku_sources[0].url, "spider://missing/1");
        assert_eq!(state.danmaku_tracks[0], "spider://missing/1");
        assert_eq!(state.danmaku_tracks.len(), 3);
    }

    #[test]
    fn danmaku_search_terms_convert_traditional_to_simplified() {
        assert_eq!(
            danmaku_search_terms("漢字轉換", "第1集"),
            ("汉字转换".to_owned(), "第1集".to_owned())
        );
        assert_eq!(
            danmaku_search_terms("测试电影", ""),
            ("测试电影".to_owned(), String::new())
        );
    }

    #[test]
    fn manual_danmaku_search_prefills_metadata_and_needs_media() {
        let mut state = AppState {
            screen: Screen::Player,
            player_title: "示例影片".to_owned(),
            player_artist: "第1集".to_owned(),
            ..AppState::default()
        };
        assert!(!state.open_danmaku_search(), "无媒体时不打开");
        state.ensure_media();
        assert!(state.open_danmaku_search());
        assert_eq!(state.screen, Screen::DanmakuSearch);
        let page = state.danmaku_search_page.as_ref().unwrap();
        assert_eq!(page.keyword(), "示例影片");
        assert_eq!(page.episode(), "第1集");

        state.screen = Screen::Player;
        state.player_from_live = true;
        assert!(!state.open_danmaku_search(), "直播不打开弹幕搜索");
    }

    #[test]
    fn manual_danmaku_search_opens_api_setting_when_missing() {
        let mut state = AppState {
            screen: Screen::DanmakuSearch,
            danmaku_search_page: Some(DanmakuSearchState::new("影片", "")),
            ..AppState::default()
        };
        assert!(
            state.handle_danmaku_search_action(DanmakuSearchAction::Search {
                keyword: "影片".to_owned(),
                episode: String::new(),
            })
        );
        assert_eq!(
            state.text_edit.as_ref().map(TextSettingState::kind),
            Some(TextSettingKind::DanmakuApiUrl)
        );
        assert_eq!(
            state
                .danmaku_search_page
                .as_ref()
                .map(DanmakuSearchState::note),
            Some("请先设置弹幕库地址")
        );
        assert!(state.back(), "Esc 先关地址编辑");
        assert_eq!(state.screen, Screen::DanmakuSearch);
        assert!(state.text_edit.is_none());
        assert!(state.back(), "再 Esc 回播放页");
        assert_eq!(state.screen, Screen::Player);
        assert!(state.danmaku_search_page.is_none());
    }

    #[test]
    fn selecting_a_manual_danmaku_source_switches_and_returns() {
        use pholix_danmaku::search::ApiItem;
        let mut state = AppState {
            screen: Screen::DanmakuSearch,
            danmaku_search_key: Some(("k".to_owned(), "u".to_owned())),
            danmaku_sources: vec![Danmaku {
                name: "插件".to_owned(),
                url: "https://www.bilibili.com/video/BV1".to_owned(),
            }],
            ..AppState::default()
        };
        state.rebuild_danmaku_tracks();
        let mut page = DanmakuSearchState::new("影片", "");
        page.set_results(vec![ApiItem {
            name: "弹幕库".to_owned(),
            url: "https://www.bilibili.com/video/BV2".to_owned(),
        }]);
        state.danmaku_search_page = Some(page);
        assert!(state.apply_tap(pholix_ui::Tap::DanmakuResult(0)));
        assert_eq!(state.screen, Screen::Player);
        assert!(state.danmaku_search.is_none(), "取消在途自动搜索");
        assert!(state.danmaku_search_key.is_none());
        assert!(state.danmaku_search_page.is_none());
        assert_eq!(state.danmaku_sources.len(), 2);
        assert_eq!(state.danmaku_sources[0].name, "弹幕库");
        assert_eq!(
            state.danmaku_sources[0].url,
            "https://www.bilibili.com/video/BV2"
        );
        assert_eq!(
            state.danmaku_tracks[0],
            "https://www.bilibili.com/video/BV2"
        );
        assert_eq!(state.danmaku_index, 0);
    }

    #[test]
    fn manual_danmaku_search_rejects_unrecognized_sources() {
        use pholix_danmaku::search::ApiItem;
        let mut state = AppState {
            screen: Screen::DanmakuSearch,
            danmaku_search_page: Some(DanmakuSearchState::new("影片", "")),
            ..AppState::default()
        };
        let item = ApiItem {
            name: "坏".to_owned(),
            url: "https://unknown.test/a".to_owned(),
        };
        assert!(state.select_manual_danmaku(&item));
        assert_eq!(state.screen, Screen::DanmakuSearch);
        assert_eq!(
            state
                .danmaku_search_page
                .as_ref()
                .map(DanmakuSearchState::note),
            Some(pholix_ui::t!("danmaku_search.err_unsupported"))
        );
    }

    #[test]
    fn manual_danmaku_search_queries_the_api_with_converted_terms() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 2048];
            let read = socket.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
            let body = r#"[{"name":"弹幕库","url":"https://www.bilibili.com/video/BV2"}]"#;
            let _ = socket.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
            request
        });
        let mut state = AppState {
            screen: Screen::DanmakuSearch,
            config_danmaku: format!("http://{address}/s?name={{name}}&episode={{episode}}"),
            danmaku_search_page: Some(DanmakuSearchState::new("漢字", "第1集")),
            ..AppState::default()
        };
        assert!(state.start_manual_danmaku_search("漢字", "第1集"));
        let rx = state.danmaku_manual.take().unwrap();
        let result = rx.recv().unwrap();
        let request = server.join().unwrap();
        assert!(
            request
                .starts_with("GET /s?name=%E6%B1%89%E5%AD%97&episode=%E7%AC%AC1%E9%9B%86 HTTP/1.1"),
            "{request}"
        );
        let items = result.unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "弹幕库");
        let page = state.danmaku_search_page.as_mut().unwrap();
        page.set_results(items);
        assert_eq!(page.results().len(), 1);
        assert!(!page.loading());
    }

    #[test]
    fn remote_tracks_cycle_plugin_danmaku_sources() {
        let mut state = AppState {
            danmaku_tracks: vec![
                "https://unknown.test/a".to_owned(),
                "https://unknown.test/b".to_owned(),
            ],
            ..AppState::default()
        };
        assert_eq!(
            state.remote_snapshot().danmaku_track,
            pholix_ui::tf!("player.danmaku_track_n", ("index", &1), ("total", &2))
        );
        assert_eq!(
            state.danmaku_track_label(),
            Some(pholix_ui::tf!(
                "player.danmaku_track_n",
                ("index", &1),
                ("total", &2)
            ))
        );
        state.screen = Screen::Player;
        assert!(state.apply_tap(pholix_ui::Tap::PlayerDanmakuTrack));
        assert_eq!(state.danmaku_index, 1);
        assert_eq!(
            state.remote_snapshot().danmaku_track,
            pholix_ui::tf!("player.danmaku_track_n", ("index", &2), ("total", &2))
        );
        assert!(state.cycle_danmaku());
        assert_eq!(state.danmaku_index, 0);
        state.danmaku_tracks.truncate(1);
        assert!(!state.cycle_danmaku(), "单源不应切换");
        assert_eq!(state.remote_snapshot().danmaku_track, "");
        assert!(state.danmaku_track_label().is_none());
    }

    #[test]
    fn remote_snapshot_reports_the_selected_subtitle_track() {
        use pholix_core::model::Sub;
        let mut state = AppState {
            sub_tracks: vec![
                Sub {
                    url: "https://s/a.srt".to_owned(),
                    name: "中".to_owned(),
                    ..Sub::default()
                },
                Sub {
                    url: "https://s/b.ass".to_owned(),
                    name: "英".to_owned(),
                    format: "ass".to_owned(),
                    ..Sub::default()
                },
            ],
            ..AppState::default()
        };
        assert_eq!(
            state.remote_snapshot().subtitle_track,
            pholix_ui::tf!("player.subtitle_track_n", ("index", &1), ("total", &2))
        );
        assert!(state.cycle_subtitle());
        assert_eq!(
            state.remote_snapshot().subtitle_track,
            pholix_ui::tf!("player.subtitle_track_n", ("index", &2), ("total", &2))
        );
        state.sub_tracks.clear();
        assert_eq!(state.remote_snapshot().subtitle_track, "");
    }

    #[test]
    fn live_playback_switches_channels() {
        use pholix_live::model::{Channel, Group, Live};
        let channels = ["CCTV1", "CCTV2"]
            .into_iter()
            .map(|name| Channel {
                name: name.to_owned(),
                urls: vec![format!("http://127.0.0.1:1/{name}.m3u8")],
                ..Channel::default()
            })
            .collect();
        let live = Live {
            groups: vec![Group {
                name: "央视".to_owned(),
                channel: channels,
                pass: String::new(),
            }],
            ..Live::default()
        };
        let mut state = AppState {
            screen: Screen::Player,
            player_from_live: true,
            live: Some(LiveState::new(live)),
            ..AppState::default()
        };
        state.ensure_media();
        assert_eq!(state.player_title, "");
        assert!(state.step_episode(true));
        assert_eq!(state.player_title, "CCTV2");
        assert!(state.step_episode(false));
        assert_eq!(state.player_title, "CCTV1");
        assert!(!state.step_episode(false), "到列表边界不再换台");
    }

    #[test]
    fn subtitle_track_label_counts_only_supported_tracks() {
        use pholix_core::model::Sub;
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.sub_tracks = vec![
            Sub {
                url: "https://s/a.srt".to_owned(),
                ..Sub::default()
            },
            Sub {
                url: "https://s/b.json".to_owned(),
                ..Sub::default()
            },
            Sub {
                url: "https://s/c.ass".to_owned(),
                ..Sub::default()
            },
        ];
        state.sub_index = 0;
        assert_eq!(
            state.subtitle_track_label(),
            Some(pholix_ui::tf!(
                "player.subtitle_track_n",
                ("index", &1),
                ("total", &2)
            ))
        );
        state.sub_index = 2;
        assert_eq!(
            state.subtitle_track_label(),
            Some(pholix_ui::tf!(
                "player.subtitle_track_n",
                ("index", &2),
                ("total", &2)
            ))
        );
        state.sub_tracks.truncate(1);
        assert!(state.subtitle_track_label().is_none());
    }

    #[test]
    fn cover_specs_parse_headers_and_reject_relative_paths() {
        let (url, headers) = cover_spec(" https://pic/a.jpg ").unwrap();
        assert_eq!(url, "https://pic/a.jpg");
        assert!(headers.is_empty());
        let (url, headers) = cover_spec("//pic/a.jpg").unwrap();
        assert_eq!(url, "https://pic/a.jpg");
        assert!(headers.is_empty());
        let (url, headers) = cover_spec("http://pic/a.jpg").unwrap();
        assert_eq!(url, "http://pic/a.jpg");
        assert!(headers.is_empty());
        let (url, headers) =
            cover_spec("https://pic/a.jpg@Referer=https://ref/@User-Agent=UA/@Cookie=k=v").unwrap();
        assert_eq!(url, "https://pic/a.jpg");
        assert_eq!(headers["Referer"], "https://ref/");
        assert_eq!(headers["User-Agent"], "UA/");
        assert_eq!(headers["Cookie"], "k=v");
        let (_, headers) =
            cover_spec(r#"https://pic/a.jpg@Headers={"X-A":"1","Referer":"https://h/"}"#).unwrap();
        assert_eq!(headers["X-A"], "1");
        assert_eq!(headers["Referer"], "https://h/");
        assert!(cover_spec("/relative/a.jpg").is_none());
        assert!(cover_spec("pic/a.jpg").is_none());
        assert!(cover_spec("").is_none());
    }

    #[test]
    fn online_subtitle_note_points_at_the_next_page() {
        use pholix_core::model::Sub;
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.subtitle_more = Some(SubtitleCursor::SubtitleDb(
            pholix_subtitle::service::Query::from_keyword("片名"),
            30,
        ));
        state.accept_online_subtitles(Vec::new());
        assert!(
            state
                .subtitle_note
                .contains(pholix_ui::t!("subtitle.next_page_suffix"))
        );
        state.accept_online_subtitles(vec![Sub {
            url: "https://s/a.srt".to_owned(),
            ..Sub::default()
        }]);
        assert!(state.subtitle_note.contains(&pholix_ui::tf!(
            "subtitle.online_added",
            ("added", &1),
            ("more", &"")
        )));
        assert!(
            state
                .subtitle_note
                .contains(pholix_ui::t!("subtitle.next_page_suffix"))
        );
        state.subtitle_more = None;
        state.subtitle_note.clear();
        state.accept_online_subtitles(Vec::new());
        assert!(
            !state
                .subtitle_note
                .contains(pholix_ui::t!("subtitle.next_page_suffix"))
        );
    }

    #[test]
    fn subtitle_line_follows_time_and_toggle() {
        let mut state = AppState {
            subtitles: vec![pholix_subtitle::Cue {
                start: 1.0,
                end: 2.0,
                text: "你好".to_owned(),
            }],
            ..AppState::default()
        };
        assert_eq!(state.subtitle_at(1.5), "你好");
        assert_eq!(state.subtitle_at(2.0), "");
        state.subtitle_on = false;
        assert_eq!(state.subtitle_at(1.5), "");
        state.subtitle_on = true;
        state.adjust_subtitle_delay(0.5);
        assert_eq!(state.subtitle_at(2.2), "你好");
        assert_eq!(state.subtitle_at(1.2), "");
        state.adjust_subtitle_delay(-1.0);
        assert_eq!(state.subtitle_at(0.6), "你好");
        assert_eq!(state.subtitle_at(2.2), "");
        state.adjust_subtitle_delay(1_000.0);
        assert_eq!(state.subtitle_delay, 300.0);
        state.adjust_subtitle_delay(-1_000.0);
        assert_eq!(state.subtitle_delay, -300.0);
    }

    #[test]
    fn next_page_appends_and_stops_at_pagecount() {
        use pholix_core::model::Vod;
        let mut state = AppState {
            screen: Screen::List,
            current_site: Some(site("a", "甲站")),
            ..AppState::default()
        };
        let first = pholix_core::model::Result {
            list: vec![Vod {
                vod_id: "1".to_owned(),
                vod_name: "甲".to_owned(),
                ..Vod::default()
            }],
            pagecount: Some(2),
            ..pholix_core::model::Result::default()
        };
        assert!(state.apply_loaded(Loaded::Page(Box::new(first))));
        assert!(state.list.as_ref().unwrap().has_more());
        assert!(!state.load_more(), "默认状态下没有 current_category");
        state.current_category = Some(pholix_core::model::Category {
            type_id: "1".to_owned(),
            type_name: "电影".to_owned(),
            ..pholix_core::model::Category::default()
        });
        let second = pholix_core::model::Result {
            list: vec![Vod {
                vod_id: "2".to_owned(),
                vod_name: "乙".to_owned(),
                ..Vod::default()
            }],
            pagecount: Some(2),
            ..pholix_core::model::Result::default()
        };
        state.list_page = 2;
        state.list_append = true;
        assert!(state.apply_loaded(Loaded::Page(Box::new(second))));
        let list = state.list.as_ref().unwrap();
        assert_eq!(list.items().len(), 2);
        assert!(!list.has_more());
    }

    #[test]
    fn loaded_detail_mounts_flags() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.screen = Screen::Detail;
        let vod = Vod {
            vod_name: "甲片".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://a/1".to_owned(),
            ..Vod::default()
        };
        assert!(state.apply_loaded(Loaded::Detail {
            vod: Box::new(vod),
            danmaku: Vec::new(),
        }));
        assert!(state.detail.is_some());
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("episode-0").is_some());
    }
    #[test]
    fn open_web_bridge_accepts_valid_options_and_rejects_others() {
        let (tx, rx) = mpsc::channel();
        install_web_handler(tx, Arc::new(|| {}));
        let engine = pholix_js::JsEngine::new().unwrap();
        assert_eq!(
            engine
                .eval_json(r#"__pholix_host.openWeb({url:"https://example.com/login"})"#)
                .unwrap(),
            "true"
        );
        assert_eq!(
            rx.try_recv().ok().as_deref(),
            Some("https://example.com/login")
        );
        assert_eq!(
            engine
                .eval_json(r#"__pholix_host.openWeb({url:"file:///tmp/x"})"#)
                .unwrap(),
            "false"
        );
        pholix_js::set_web_handler(None);
    }

    #[test]
    fn open_web_request_opens_the_login_page_and_closes_back_home() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state
            .web_tx
            .send("https://example.com/login".to_owned())
            .unwrap();
        assert!(state.poll_web());
        assert_eq!(state.screen, Screen::Web);
        assert_eq!(
            state.web.as_ref().map(|web| web.url.as_str()),
            Some("https://example.com/login")
        );
        assert!(state.apply_tap(pholix_ui::Tap::WebClose));
        assert_eq!(state.screen, Screen::Home);
        assert!(state.web.is_none());
    }
    #[test]
    fn configured_remote_url_loads_as_a_depot() {
        let config = load_config_preferring("https://example.com/config.json");
        assert!(
            matches!(config, ConfigDocument::Depot(entries) if entries.len() == 1 && entries[0].url.contains("example.com"))
        );
        let local = load_config_preferring("definitely-missing-config.json");
        assert!(matches!(local, ConfigDocument::Vod(_)));
    }

    #[test]
    fn source_fallback_keeps_only_exact_unseen_names() {
        let hits = vec![
            catalog::SearchHit {
                site: site("a", "A"),
                vod: Vod {
                    vod_id: "1".to_owned(),
                    vod_name: "剧名".to_owned(),
                    ..Vod::default()
                },
            },
            catalog::SearchHit {
                site: site("b", "B"),
                vod: Vod {
                    vod_id: "2".to_owned(),
                    vod_name: "剧名".to_owned(),
                    ..Vod::default()
                },
            },
            catalog::SearchHit {
                site: site("c", "C"),
                vod: Vod {
                    vod_id: "3".to_owned(),
                    vod_name: "剧名".to_owned(),
                    ..Vod::default()
                },
            },
            catalog::SearchHit {
                site: site("d", "D"),
                vod: Vod {
                    vod_id: "4".to_owned(),
                    vod_name: "剧名".to_owned(),
                    ..Vod::default()
                },
            },
            catalog::SearchHit {
                site: site("e", "E"),
                vod: Vod {
                    vod_id: "5".to_owned(),
                    vod_name: "剧名 第二季".to_owned(),
                    ..Vod::default()
                },
            },
        ];
        let mut failed = std::collections::BTreeSet::new();
        failed.insert(source_key(&site("d", "D"), "4"));
        let kept = source_fallback_hits(hits, "剧名", "a", "1", &failed);
        let keys: Vec<&str> = kept.iter().map(|hit| hit.site.key.as_str()).collect();
        assert_eq!(keys, ["b", "c"]);
    }

    #[test]
    fn fallback_episode_prefers_the_same_name_then_first_available() {
        let episode = |name: &str| pholix_core::model::Episode {
            name: name.to_owned(),
            url: format!("https://example.com/{name}"),
            ..pholix_core::model::Episode::default()
        };
        let flags = vec![
            pholix_core::model::Flag {
                flag: "空线路".to_owned(),
                ..pholix_core::model::Flag::default()
            },
            pholix_core::model::Flag {
                flag: "线路A".to_owned(),
                episodes: vec![episode("第1集"), episode("第2集")],
                ..pholix_core::model::Flag::default()
            },
            pholix_core::model::Flag {
                flag: "线路B".to_owned(),
                episodes: vec![episode("第2集 高清")],
                ..pholix_core::model::Flag::default()
            },
        ];
        assert_eq!(fallback_episode_indices(&flags, "第2集"), Some((1, 1)));
        assert_eq!(fallback_episode_indices(&flags, "高清"), Some((2, 0)));
        assert_eq!(fallback_episode_indices(&flags, ""), Some((1, 0)));
        assert_eq!(fallback_episode_indices(&flags[..1], ""), None);
    }

    #[test]
    fn remote_search_action_opens_the_search_page_with_the_word() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        assert!(
            state.apply_remote_action(pholix_remote::Action::Search(" 漫长的季节 ".to_owned()))
        );
        assert_eq!(state.screen, Screen::Search);
        assert_eq!(
            state.search.as_ref().map(SearchState::keyword),
            Some("漫长的季节")
        );
    }

    #[test]
    fn sync_action_accepts_empty_targets_and_reports_invalid_json() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        assert!(state.apply_remote_action(pholix_remote::Action::Sync {
            kind: pholix_remote::SyncKind::History,
            force: false,
            targets: "[]".to_owned(),
        }));
        assert!(
            state
                .logs
                .back()
                .is_some_and(|line| line.contains("接收历史 0 条"))
        );
        assert!(state.apply_remote_action(pholix_remote::Action::Sync {
            kind: pholix_remote::SyncKind::History,
            force: false,
            targets: "{}".to_owned(),
        }));
        assert_eq!(
            state.error.as_deref(),
            Some(pholix_ui::t!("remote.invalid_history"))
        );
        state.error = None;
        assert!(state.apply_remote_action(pholix_remote::Action::Sync {
            kind: pholix_remote::SyncKind::Keep,
            force: false,
            targets: "bad".to_owned(),
        }));
        assert_eq!(
            state.error.as_deref(),
            Some(pholix_ui::t!("remote.invalid_keep"))
        );
    }

    #[test]
    fn sync_send_form_carries_config_history_and_keeps() {
        use pholix_store::model::{ConfigRecord, HistoryRecord, KeepRecord};
        let database = pholix_store::Database::open_in_memory().unwrap();
        database
            .save_config(&ConfigRecord {
                kind: 0,
                time: 1,
                url: Some("http://cfg".to_owned()),
                name: Some("配置".to_owned()),
                ..ConfigRecord::default()
            })
            .unwrap();
        database
            .save_history(&HistoryRecord {
                key: "site@@@1@@@0".to_owned(),
                vod_name: Some("片".to_owned()),
                position: 42_500,
                duration: 600_000,
                cid: 0,
                ..HistoryRecord::default()
            })
            .unwrap();
        database
            .save_keep(&KeepRecord {
                key: "site@@@1@@@0".to_owned(),
                site_name: Some("站".to_owned()),
                kind: 0,
                cid: 0,
                ..KeepRecord::default()
            })
            .unwrap();
        let mut state = AppState {
            history_db: LocalDb(Some(database)),
            settings: SettingsState::new(Settings {
                config_url: "http://cfg".to_owned(),
                ..Settings::default()
            }),
            ..AppState::default()
        };
        let (form, count) = state
            .sync_send_form(pholix_remote::SyncKind::History)
            .unwrap();
        assert_eq!(count, 1);
        let form: std::collections::BTreeMap<_, _> = form.into_iter().collect();
        let config: serde_json::Value = serde_json::from_str(&form["config"]).unwrap();
        assert_eq!(config["url"], "http://cfg");
        assert_eq!(config["type"], 0);
        let targets: serde_json::Value = serde_json::from_str(&form["targets"]).unwrap();
        assert_eq!(targets[0]["key"], "site@@@1@@@0");
        assert_eq!(targets[0]["position"], 42_500);

        let (form, count) = state.sync_send_form(pholix_remote::SyncKind::Keep).unwrap();
        assert_eq!(count, 1);
        let form: std::collections::BTreeMap<_, _> = form.into_iter().collect();
        let configs: serde_json::Value = serde_json::from_str(&form["configs"]).unwrap();
        assert_eq!(configs[0]["id"], 1);
        let targets: serde_json::Value = serde_json::from_str(&form["targets"]).unwrap();
        assert_eq!(targets[0]["cid"], 1, "收藏 cid 必须对齐发送的配置 id");
        assert_eq!(targets[0]["type"], 0);

        state.settings = SettingsState::new(Settings::default());
        let (_, count) = state
            .sync_send_form(pholix_remote::SyncKind::History)
            .unwrap();
        assert_eq!(count, 1, "未设置配置地址时仍发送库内记录");
    }

    #[test]
    fn post_sync_posts_a_form_and_requires_an_ok_body() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 4096];
            loop {
                let read = socket.read(&mut buffer).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&request);
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if body.len() >= length {
                        break;
                    }
                }
            }
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK");
            tx.send(String::from_utf8_lossy(&request).into_owned())
                .unwrap();
        });
        let device = format!("http://{address}");
        let form = vec![
            ("config".to_owned(), "{}".to_owned()),
            ("targets".to_owned(), "[]".to_owned()),
        ];
        assert!(post_sync(&device, pholix_remote::SyncKind::History, true, &form).is_ok());
        let request = rx.recv().unwrap();
        server.join().unwrap();
        assert!(
            request.starts_with("POST /action?do=sync&mode=0&type=history&force=true HTTP/1.1"),
            "{request}"
        );
        assert!(
            request
                .to_ascii_lowercase()
                .contains("content-type: application/x-www-form-urlencoded"),
            "{request}"
        );
        assert!(
            request.contains("config=%7B%7D&targets=%5B%5D"),
            "{request}"
        );

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 1024];
            let _ = socket.read(&mut buffer);
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nNO");
        });
        let device = format!("http://{address}");
        assert!(post_sync(&device, pholix_remote::SyncKind::Keep, false, &form).is_err());
        server.join().unwrap();
    }

    #[test]
    fn cast_history_extracts_playback_fields_and_rejects_bad_urls() {
        let cast = parse_cast_history(
            r#"{"key":"site@@@vod@@@0","vodName":"片名","vodRemarks":"第2集","vodPic":"https://img/p.jpg","episodeUrl":"https://cdn.test/a.m3u8","position":42000}"#,
        )
        .unwrap();
        assert_eq!(cast.title, "片名");
        assert_eq!(cast.artist, "第2集");
        assert_eq!(cast.artwork, "https://img/p.jpg");
        assert_eq!(cast.url, "https://cdn.test/a.m3u8");
        assert_eq!(cast.position_ms, 42000);
        assert_eq!(cast.site_key, "site");
        let fallback = parse_cast_history(r#"{"episodeUrl":"https://cdn.test/b.m3u8"}"#).unwrap();
        assert_eq!(fallback.title, pholix_ui::t!("cast.default_title"));
        assert_eq!(fallback.position_ms, 0);
        assert!(parse_cast_history("not json").is_err());
        assert!(parse_cast_history(r#"{"episodeUrl":"file:///etc/passwd"}"#).is_err());
        assert!(parse_cast_history(r#"{"episodeUrl":"https://a/b c"}"#).is_err());
        assert_eq!(cast_device_name(r#"{"name":" 手机 "}"#), "手机");
        assert_eq!(
            cast_device_name("bad"),
            pholix_ui::t!("cast.default_device")
        );
    }

    #[test]
    fn remote_file_loads_a_local_subtitle_on_the_player_screen() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        let path =
            std::env::temp_dir().join(format!("pholix-remote-sub-{}.srt", std::process::id()));
        std::fs::write(&path, "1\n00:00:01,000 --> 00:00:03,000\n遥控字幕\n").unwrap();
        let text = path.to_string_lossy().into_owned();
        assert!(!state.apply_remote_file(&text));
        state.screen = Screen::Player;
        assert!(state.apply_remote_file(&text));
        assert_eq!(state.subtitles.len(), 1);
        assert!(state.subtitle_on);
        assert!(state.subtitle_note.contains(&pholix_ui::tf!(
            "subtitle.local_loaded",
            (
                "name",
                &format!("pholix-remote-sub-{}.srt", std::process::id())
            )
        )));
        let _ = std::fs::remove_file(&path);

        assert!(state.apply_remote_file("/tmp/app.apk"));
        assert_eq!(
            state.error.as_deref(),
            Some(pholix_ui::t!("remote.apk_unsupported"))
        );
        state.error = None;
        assert!(state.apply_remote_file("/tmp/notes.txt"));
        assert_eq!(
            state.error.as_deref(),
            Some(pholix_ui::t!("remote.file_subtitle_only"))
        );
    }

    #[test]
    fn remote_setting_fills_the_open_subtitle_keys_page() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        assert!(!state.apply_remote_action(pholix_remote::Action::Setting {
            name: "assrt".to_owned(),
            text: "tok".to_owned(),
        }));
        state.keys = Some(SubtitleKeysState::new(&state.settings.settings()));
        assert!(state.apply_remote_action(pholix_remote::Action::Setting {
            name: "ASSRT".to_owned(),
            text: " tok-1 ".to_owned(),
        }));
        let keys = state.keys.as_ref().unwrap();
        assert!(keys.saved());
        assert_eq!(keys.values().3, "tok-1");
        assert!(!state.apply_remote_action(pholix_remote::Action::Setting {
            name: "unknown".to_owned(),
            text: "x".to_owned(),
        }));
    }

    #[test]
    fn refresh_without_context_is_ignored() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        assert!(!state.apply_refresh(pholix_remote::Refresh::Home("missing".to_owned())));
        assert!(!state.apply_refresh(pholix_remote::Refresh::Detail));
        assert!(!state.apply_refresh(pholix_remote::Refresh::Player));
        assert!(!state.apply_refresh(pholix_remote::Refresh::Category));
        assert!(!state.apply_refresh(pholix_remote::Refresh::Danmaku(
            "https://example.com/1.xml".to_owned()
        )));
        assert!(!state.apply_refresh(pholix_remote::Refresh::Subtitle(
            "https://example.com/a.srt".to_owned()
        )));
    }

    #[test]
    fn refresh_home_selects_the_named_site_and_opens_browse() {
        let mut state =
            AppState::with_home(HomeState::new(vec![site("a", "甲站"), site("b", "乙站")]));
        assert!(state.apply_refresh(pholix_remote::Refresh::Home("b".to_owned())));
        assert_eq!(state.screen, Screen::Browse);
        assert_eq!(
            state.current_site.as_ref().map(|site| site.key.as_str()),
            Some("b")
        );
        assert!(state.pending.is_some());
    }

    #[test]
    fn refresh_rejects_unknown_danmaku_and_subtitle_sources_on_player() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        state.screen = Screen::Player;
        assert!(state.apply_refresh(pholix_remote::Refresh::Danmaku(
            "https://example.com/not-a-danmaku".to_owned()
        )));
        assert_eq!(
            state.error.as_deref(),
            Some(pholix_ui::t!("danmaku_search.err_unsupported"))
        );
        state.error = None;
        assert!(state.apply_refresh(pholix_remote::Refresh::Subtitle(
            "https://example.com/a.bin".to_owned()
        )));
        assert_eq!(
            state.error.as_deref(),
            Some(pholix_ui::t!("subtitle.err_unsupported_url"))
        );
    }

    #[test]
    fn repeat_one_toggles_once_per_state_change() {
        let mut state = AppState::with_home(HomeState::new(Vec::new()));
        assert!(state.set_repeat_one(true));
        assert!(state.repeat_one);
        assert!(!state.set_repeat_one(true));
        assert!(state.set_repeat_one(false));
        assert!(!state.repeat_one);
    }

    #[test]
    fn user_agent_override_is_applied_and_reset() {
        apply_user_agent("  Test/9  ");
        assert_eq!(pholix_net::user_agent(), "Test/9");
        apply_user_agent("   ");
        assert_eq!(pholix_net::user_agent(), pholix_net::DEFAULT_USER_AGENT);
    }

    #[test]
    fn fallback_resume_clamps_to_the_tail() {
        assert_eq!(resume_position_ms(f64::NAN, None), 0);
        assert_eq!(resume_position_ms(2.9, Some(600.0)), 0);
        assert_eq!(resume_position_ms(30.0, None), 30_000);
        assert_eq!(resume_position_ms(100.0, Some(60.0)), 55_000);
        assert_eq!(resume_position_ms(100.0, Some(3.0)), 0);
    }

    #[test]
    fn plugin_manager_lists_type_three_sites() {
        let mut state = AppState::with_home(HomeState::new(vec![
            Site {
                key: "js".to_owned(),
                name: "JS 站".to_owned(),
                api: "https://example.com/spider.js".to_owned(),
                kind: Some(3),
                ..Site::default()
            },
            site("json", "普通站"),
        ]));
        state.screen = Screen::Settings;
        state.open_plugins();
        let plugins = state.plugins.as_ref().unwrap();
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins.selection_key().as_deref(), Some("plugin-0"));
        let entry = plugins.selected().unwrap();
        assert_eq!(entry.name, "JS 站");
        assert_eq!(entry.api, "https://example.com/spider.js");
        assert!(state.back());
        assert!(state.plugins.is_none());
        assert_eq!(state.screen, Screen::Settings);
    }

    #[test]
    fn translation_services_screen_toggles_and_edits_services() {
        use pholix_subtitle::translate::Service;
        let mut state = AppState::default();
        assert!(state.settings.select(41));
        assert!(state.settings.activate());
        assert!(state.handle_settings_action());
        assert_eq!(state.screen, Screen::TranslationServices);
        let page = state.translation_services.as_ref().unwrap();
        assert_eq!(
            page.selection_key().as_deref(),
            Some("translation-service-0")
        );

        // Enter 在可配置服务上打开编辑页，Esc 直接返回不保存。
        assert!(state.activate());
        assert_eq!(state.screen, Screen::TranslationServiceEdit);
        assert_eq!(
            state.translation_edit.as_ref().unwrap().service(),
            Service::DeepL
        );
        assert!(state.back());
        assert_eq!(state.screen, Screen::TranslationServices);
        assert!(state.translation_edit.is_none());

        // 点击免配置服务切换开关并写回设置。
        assert!(state.apply_tap(pholix_ui::Tap::TranslationService(9)));
        assert!(
            !state
                .settings
                .settings()
                .translation_service_enabled(Service::MyMemory)
        );
        assert_eq!(
            state
                .translation_services
                .as_ref()
                .unwrap()
                .selection_key()
                .as_deref(),
            Some("translation-service-9")
        );

        // 编辑 Index Translate（只有模型字段）并保存，回列表页。
        assert!(state.apply_tap(pholix_ui::Tap::TranslationService(8)));
        assert_eq!(state.screen, Screen::TranslationServiceEdit);
        assert!(state.activate());
        assert!(state.poll_translation_edit());
        assert_eq!(state.screen, Screen::TranslationServices);
        assert!(state.translation_edit.is_none());
        assert!(
            state
                .settings
                .settings()
                .translation_service_ready(Service::IndexTranslate)
        );
        assert!(state.back());
        assert_eq!(state.screen, Screen::Settings);
    }

    #[test]
    fn translation_services_can_be_reordered_manually() {
        use pholix_subtitle::translate::Service;
        let mut state = AppState::default();
        assert!(state.settings.select(41));
        assert!(state.settings.activate());
        assert!(state.handle_settings_action());
        assert!(state.translation_services.as_mut().unwrap().select(1));
        assert!(state.apply_tap(pholix_ui::Tap::TranslationMoveUp));
        assert_eq!(
            state
                .settings
                .settings()
                .translation_service_order()
                .first()
                .copied(),
            Some(Service::Gemini)
        );
        assert_eq!(
            state
                .translation_services
                .as_ref()
                .unwrap()
                .selection_key()
                .as_deref(),
            Some("translation-service-0")
        );
        assert!(state.apply_tap(pholix_ui::Tap::TranslationMoveDown));
        assert_eq!(
            state.settings.settings().translation_service_order()[..2],
            [Service::DeepL, Service::Gemini]
        );
        let shift = rune::Mods::SHIFT;
        assert_eq!(
            translation_reorder_delta(&KeyEvent {
                key: Key::Up,
                mods: shift,
            }),
            Some(-1)
        );
        assert_eq!(
            translation_reorder_delta(&KeyEvent {
                key: Key::Down,
                mods: shift,
            }),
            Some(1)
        );
        assert_eq!(
            translation_reorder_delta(&KeyEvent {
                key: Key::Up,
                mods: rune::Mods::NONE,
            }),
            None
        );
    }

    #[test]
    fn saving_a_translation_service_edit_persists_and_refreshes_the_list() {
        use pholix_feature_settings::TranslationServiceSetting;
        use pholix_subtitle::translate::Service;
        let setting = TranslationServiceSetting {
            enabled: false,
            endpoint: String::new(),
            key: "secret:fx".to_owned(),
            model: String::new(),
        };
        let mut state = AppState {
            translation_services: Some(TranslationServicesState::new(Settings::default())),
            translation_edit: Some(TranslationServiceEditState::new(Service::DeepL, &setting)),
            screen: Screen::TranslationServiceEdit,
            ..AppState::default()
        };
        assert!(state.activate());
        assert!(state.activate());
        assert!(state.poll_translation_edit());
        assert_eq!(state.screen, Screen::TranslationServices);
        let settings = state.settings.settings();
        assert!(settings.translation_service_ready(Service::DeepL));
        assert_eq!(settings.translation_config(Service::DeepL).key, "secret:fx");
        assert!(
            state
                .translation_services
                .as_ref()
                .unwrap()
                .settings()
                .translation_service_ready(Service::DeepL)
        );
    }

    #[test]
    fn translation_models_arrive_and_fill_the_model_field() {
        use pholix_feature_settings::TranslationServiceSetting;
        use pholix_subtitle::translate::{Config, Service, models};
        let setting = TranslationServiceSetting::default();
        let config = Config::new(Service::Gemini, "", "g-key", "");
        let url = models::models_url(&config).unwrap();
        let source = models::fingerprint(&config, &url);
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(vec![
            "gemini-3.5-flash-lite".to_owned(),
            "gemini-3.8-flash".to_owned(),
        ]))
        .unwrap();
        let mut state = AppState {
            screen: Screen::TranslationServiceEdit,
            translation_edit: Some(TranslationServiceEditState::new(Service::Gemini, &setting)),
            translation_models_rx: Some(rx),
            translation_models_source: Some((Service::Gemini, source)),
            ..AppState::default()
        };
        assert!(state.poll_translation_models());
        assert!(state.translation_models_rx.is_none());
        assert_eq!(state.translation_edit.as_ref().unwrap().models().len(), 2);
        assert_eq!(state.translation_models_cache.len(), 1);
        assert!(state.apply_tap(pholix_ui::Tap::TranslationModel(1)));
        assert_eq!(
            state.translation_edit.as_ref().unwrap().model(),
            "gemini-3.8-flash"
        );
        assert!(!state.apply_tap(pholix_ui::Tap::TranslationModel(9)));
        assert!(state.back());
        assert_eq!(state.screen, Screen::TranslationServices);
    }

    #[test]
    fn translation_model_catalog_shows_cache_and_refreshes_after_expiry() {
        use pholix_subtitle::translate::{Service, models};
        let mut state = AppState::default();
        let mut settings = state.settings.settings();
        settings.save_translation_setting(Service::Gemini, "", "g-key", "");
        state.settings.replace_settings(settings);
        let config = state
            .settings
            .settings()
            .translation_config(Service::Gemini)
            .with_resolved_model();
        let url = models::models_url(&config).unwrap();
        let source = models::fingerprint(&config, &url);

        // 成功结果 24 小时内直接展示缓存，不再发起拉取。
        state.remember_model_snapshot(
            source.clone(),
            ModelSnapshot {
                models: vec!["gemini-3.8-flash".to_owned()],
                checked_ms: now_millis(),
                failed: false,
            },
        );
        state.open_translation_edit(Service::Gemini);
        assert_eq!(
            state.translation_edit.as_ref().unwrap().models(),
            ["gemini-3.8-flash"]
        );
        assert!(state.translation_models_rx.is_none());

        // 缓存过期时仍先展示旧列表；测试环境不发起网络请求。
        state.back();
        state.remember_model_snapshot(
            source.clone(),
            ModelSnapshot {
                models: vec!["gemini-3.5-flash-lite".to_owned()],
                checked_ms: 1,
                failed: false,
            },
        );
        state.open_translation_edit(Service::Gemini);
        assert_eq!(
            state.translation_edit.as_ref().unwrap().models(),
            ["gemini-3.5-flash-lite"]
        );
        assert!(state.translation_models_rx.is_none());

        // 拉取失败保留旧列表并记为失败，15 分钟内不重复请求。
        let (tx, rx) = mpsc::channel();
        tx.send(Err("网络错误".to_owned())).unwrap();
        state.translation_models_rx = Some(rx);
        state.translation_models_source = Some((Service::Gemini, source.clone()));
        assert!(state.poll_translation_models());
        assert_eq!(
            state.translation_edit.as_ref().unwrap().models(),
            ["gemini-3.5-flash-lite"]
        );
        let snapshot = state.model_snapshot(Service::Gemini, &source);
        assert!(snapshot.failed);
        assert_eq!(snapshot.models, ["gemini-3.5-flash-lite"]);
        state.back();
        state.open_translation_edit(Service::Gemini);
        assert!(state.translation_models_rx.is_none());
    }

    #[test]
    fn translation_cache_reuses_a_previous_translation() {
        use pholix_subtitle::translate::Service;
        let mut state = AppState::default();
        let cues = vec![pholix_subtitle::Cue {
            start: 1.0,
            end: 2.0,
            text: "hello".to_owned(),
        }];
        state.subtitles = cues.clone();
        let configs = state.settings.settings().translation_configs();
        let config = &configs[0];
        let key = translation_cache_key(config, "zh-CN", &cues);
        let translated = vec![pholix_subtitle::Cue {
            start: 1.0,
            end: 2.0,
            text: "你好".to_owned(),
        }];
        assert!(state.apply_subtitle_payload(SubtitlePayload::Translated {
            target: "zh-CN".to_owned(),
            cues: translated.clone(),
            cache_key: Some(key.clone()),
            chatgpt: None,
        }));
        assert_eq!(state.translation_cache.len(), 1);
        state.subtitles = cues.clone();
        state.sub_tracks.clear();
        state.translate_subtitles();
        assert!(state.subtitle_pending.is_none(), "命中缓存不再发请求");
        assert_eq!(state.subtitles[0].text, "你好");
        assert_eq!(
            state.subtitle_note,
            pholix_ui::tf!("translate.done_cached", ("language", &"zh-CN"))
        );
        assert_eq!(state.sub_tracks[0].url, "local:translate-zh-CN.srt");

        let other_language = translation_cache_key(config, "en", &cues);
        assert_ne!(other_language, key);
        let other_config = state
            .settings
            .settings()
            .translation_config(Service::MyMemory);
        assert_ne!(translation_cache_key(&other_config, "zh-CN", &cues), key);
    }

    #[test]
    fn translation_auto_sort_reorders_services_by_latency() {
        use pholix_subtitle::translate::Service;
        let mut state = AppState {
            screen: Screen::TranslationServices,
            translation_services: Some(TranslationServicesState::new(Settings::default())),
            ..AppState::default()
        };
        assert!(state.start_translation_sort());
        assert!(state.translation_services.as_ref().unwrap().sorting());
        assert!(
            state.translation_sort_rx.is_none(),
            "测试环境不发起网络测速"
        );
        let (tx, rx) = mpsc::channel();
        state.translation_sort_rx = Some(rx);
        state.translation_sort_pending = 2;
        tx.send((Service::MyMemory, 900)).unwrap();
        tx.send((Service::GoogleGtx, 120)).unwrap();
        assert!(state.poll_translation_sort());
        assert!(state.translation_sort_rx.is_none());
        assert!(!state.translation_services.as_ref().unwrap().sorting());
        assert_eq!(
            state
                .translation_services
                .as_ref()
                .unwrap()
                .ordered_services()[0],
            Service::GoogleGtx
        );
        let configs: Vec<_> = state
            .settings
            .settings()
            .translation_configs()
            .into_iter()
            .map(|config| config.service)
            .collect();
        assert_eq!(configs[0], Service::GoogleGtx);
        assert_eq!(configs[1], Service::MyMemory);
        assert!(state.back());
        assert_eq!(state.screen, Screen::Settings);
    }

    #[test]
    fn translation_probe_reports_results_on_the_edit_page() {
        use pholix_feature_settings::TranslationServiceSetting;
        use pholix_subtitle::translate::Service;
        let setting = TranslationServiceSetting {
            enabled: true,
            endpoint: String::new(),
            key: "key".to_owned(),
            model: String::new(),
        };
        let mut state = AppState {
            screen: Screen::TranslationServiceEdit,
            translation_edit: Some(TranslationServiceEditState::new(Service::Gemini, &setting)),
            ..AppState::default()
        };
        assert!(state.apply_tap(pholix_ui::Tap::TranslationTest));
        assert!(state.translation_edit.as_ref().unwrap().testing());
        let (tx, rx) = mpsc::channel();
        tx.send(Ok("Good morning.".to_owned())).unwrap();
        state.translation_probe_rx = Some(rx);
        assert!(state.poll_translation_probe());
        assert_eq!(
            state.translation_edit.as_ref().unwrap().test_result(),
            Some(&Ok("Good morning.".to_owned()))
        );
        assert!(!state.translation_edit.as_ref().unwrap().testing());

        let mut invalid = AppState {
            screen: Screen::TranslationServiceEdit,
            translation_edit: Some(TranslationServiceEditState::new(
                Service::DeepL,
                &TranslationServiceSetting::default(),
            )),
            ..AppState::default()
        };
        assert!(invalid.apply_tap(pholix_ui::Tap::TranslationTest));
        assert!(invalid.translation_probe_rx.is_none());
        assert!(matches!(
            invalid.translation_edit.as_ref().unwrap().test_result(),
            Some(Err(message))
                if message.contains(pholix_ui::t!("settings.translation_service_needs_key"))
        ));
        assert_eq!(translation_probe_sample("en"), "早安。請把門關上。");
        assert_eq!(
            translation_probe_sample("zh-CN"),
            "Good morning. Please close the door."
        );
    }

    #[test]
    fn translate_subtitles_requires_an_enabled_service() {
        use pholix_subtitle::translate::Service;
        let mut state = AppState::default();
        let mut settings = Settings::default();
        for service in Service::ALL {
            settings.set_translation_enabled(service, false);
        }
        state.settings.replace_settings(settings);
        state.subtitles = vec![pholix_subtitle::Cue {
            start: 0.0,
            end: 1.0,
            text: "hello".to_owned(),
        }];
        state.translate_subtitles();
        assert_eq!(
            state.subtitle_note,
            pholix_ui::t!("translate.err_services_disabled")
        );
        assert!(state.subtitle_pending.is_none());
        let mut account = None;
        let error = translate_backends(
            &state.subtitles,
            "zh-CN",
            &[],
            &TranslationTask::default(),
            &mut account,
        )
        .unwrap_err();
        assert_eq!(error, pholix_ui::t!("translate.err_services_disabled"));
    }
    #[test]
    fn chatgpt_account_page_opens_and_signs_out() {
        use pholix_subtitle::translate::Service;
        use pholix_subtitle::translate::chatgpt::{AccountState, Identity, Token};

        let mut state = AppState::default();
        assert!(state.settings.select(41));
        assert!(state.settings.activate());
        assert!(state.handle_settings_action());
        assert_eq!(state.screen, Screen::TranslationServices);
        let index = state
            .translation_services
            .as_ref()
            .unwrap()
            .ordered_services()
            .iter()
            .position(|service| *service == Service::ChatGpt)
            .unwrap();
        assert!(state.translation_services.as_mut().unwrap().select(index));
        assert!(
            state
                .translation_services
                .as_mut()
                .unwrap()
                .toggle_selected()
        );
        state.sync_translation_services_settings();
        assert_eq!(
            state
                .translation_services
                .as_ref()
                .unwrap()
                .service_status(Service::ChatGpt),
            pholix_ui::t!("settings.translation_service_not_signed_in")
        );
        assert!(state.activate());
        assert_eq!(state.screen, Screen::ChatGptAccount);

        // Enter on an empty account page starts sign-in; tests skip the network.
        assert!(state.activate());
        assert!(!state.chatgpt_page.as_ref().unwrap().signing_in());
        assert_eq!(state.chatgpt_page.as_ref().unwrap().active(), None);

        // An active account shows its label and enables the status in the list.
        let identity = Identity {
            subject: "user-1".to_owned(),
            email: "user@example.com".to_owned(),
        };
        let token = Token {
            access: "access-1".to_owned(),
            refresh: "refresh-1".to_owned(),
            identity: "id-token".to_owned(),
            expiry_ms: 100,
        };
        state.chatgpt_account = AccountState::new("urn:uuid:host");
        state
            .chatgpt_account
            .complete_sign_in("cid-1", &identity, Some(token))
            .unwrap();
        state.sync_chatgpt_views();
        assert_eq!(
            state.chatgpt_page.as_ref().unwrap().active(),
            Some("user@example.com")
        );
        assert_eq!(
            state
                .translation_services
                .as_ref()
                .unwrap()
                .service_status(Service::ChatGpt),
            "可用"
        );

        assert!(state.apply_tap(pholix_ui::Tap::ChatGptUsage));
        assert_eq!(
            state.pending_external_url.as_deref(),
            Some(pholix_subtitle::translate::chatgpt::USAGE_URL)
        );
        assert!(state.apply_tap(pholix_ui::Tap::ChatGptSignOut));
        assert_eq!(state.chatgpt_page.as_ref().unwrap().active(), None);
        assert!(state.chatgpt_account.active().is_none());
        assert_eq!(
            state
                .translation_services
                .as_ref()
                .unwrap()
                .service_status(Service::ChatGpt),
            pholix_ui::t!("settings.translation_service_not_signed_in")
        );

        // Cancelling a pending sign-in clears the flag and notes it.
        state.chatgpt_page.as_mut().unwrap().set_signing_in(true);
        assert!(state.apply_tap(pholix_ui::Tap::ChatGptCancel));
        assert!(!state.chatgpt_page.as_ref().unwrap().signing_in());
        assert!(state.chatgpt_rx.is_none());
        assert!(state.back());
        assert_eq!(state.screen, Screen::TranslationServices);
    }
    #[test]
    fn chatgpt_backend_follows_priority_and_updates_cache_key() {
        use pholix_subtitle::translate::Service;
        use pholix_subtitle::translate::chatgpt::{AccountState, Identity, Token};

        let mut settings = Settings::default();
        settings.set_translation_enabled(Service::ChatGpt, true);
        let mut account = AccountState::new("urn:uuid:host");
        let identity = Identity {
            subject: "user-1".to_owned(),
            email: "user@example.com".to_owned(),
        };
        let token = Token {
            access: "access-1".to_owned(),
            refresh: "refresh-1".to_owned(),
            identity: "id-token".to_owned(),
            expiry_ms: u64::MAX,
        };
        account
            .complete_sign_in("cid-1", &identity, Some(token))
            .unwrap();

        let backends = translation_backends(&settings, &account);
        let order: Vec<_> = backends.iter().map(TranslationBackend::service).collect();
        assert_eq!(
            order,
            vec![
                Service::ChatGpt,
                Service::GoogleGtx,
                Service::IndexTranslate,
                Service::MyMemory
            ]
        );

        settings.set_translation_priority(&[Service::GoogleGtx, Service::ChatGpt]);
        let backends = translation_backends(&settings, &account);
        let order: Vec<_> = backends.iter().map(TranslationBackend::service).collect();
        assert_eq!(
            order,
            vec![
                Service::GoogleGtx,
                Service::ChatGpt,
                Service::IndexTranslate,
                Service::MyMemory
            ]
        );

        let cues = vec![pholix_subtitle::Cue {
            start: 0.0,
            end: 1.0,
            text: "hello".to_owned(),
        }];
        let chatgpt_key = translation_backend_cache_key(&backends[1], "zh-CN", &cues);
        assert_eq!(
            chatgpt_key,
            translation_backend_cache_key(&backends[1], "zh-CN", &cues)
        );
        assert_ne!(
            chatgpt_key,
            translation_backend_cache_key(&backends[0], "zh-CN", &cues)
        );
        assert_eq!(chatgpt_key.len(), 64);

        settings.set_translation_enabled(Service::ChatGpt, false);
        assert_eq!(translation_backends(&settings, &account).len(), 3);
        settings.set_translation_enabled(Service::ChatGpt, true);
        account.sign_in_required("cid-1", false);
        assert_eq!(translation_backends(&settings, &account).len(), 3);
    }

    fn sample_release() -> ReleaseInfo {
        ReleaseInfo {
            package: pholix_core::update::UpdatePackage::new(
                "1.2.0",
                "https://example.com/pholix-app-arm64-v8a.apk",
                3,
                "",
            )
            .unwrap(),
            notes: "• 修复播放".to_owned(),
            page_url: "https://example.com/release".to_owned(),
        }
    }

    #[test]
    fn update_check_result_opens_page_and_install_opens_downloaded_package() {
        let mut state = AppState {
            screen: Screen::Settings,
            ..AppState::default()
        };
        assert!(state.apply_update_event(UpdateEvent::Checked(Ok(Some(sample_release())))));
        assert_eq!(state.screen, Screen::Update);
        assert_eq!(state.update.stage, UpdateStage::Available);
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("update-notes").is_some(), "更新说明应渲染");
        assert!(
            rt.find("update-confirm").is_some(),
            "可用更新应显示更新按钮"
        );
        assert!(rt.find("update-cancel").is_some(), "更新页应显示稍后按钮");
        let path = std::env::temp_dir().join("pholix-update-ready.apk");
        assert!(
            rt.state
                .apply_update_event(UpdateEvent::Downloaded(Ok(path.clone())))
        );
        assert_eq!(rt.state.update.stage, UpdateStage::Ready);
        rt.update(|state: &mut AppState, tx: &mut Tx| {
            state.update_confirm(tx);
        });
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        assert!(
            rt.take_path_requests()
                .iter()
                .any(|request| request.path == path),
            "桌面端应请求打开已下载的更新包"
        );
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        assert!(
            rt.take_url_requests()
                .iter()
                .any(|url| url == "https://example.com/release"),
            "移动端/Web 应打开发布页"
        );
        assert!(rt.state.update_cancel());
        assert_eq!(rt.state.screen, Screen::Settings);
    }

    #[test]
    fn update_manual_check_reports_up_to_date_and_failure_then_retries() {
        let mut state = AppState {
            screen: Screen::Update,
            update: UpdateState {
                manual: true,
                stage: UpdateStage::Checking,
                ..UpdateState::default()
            },
            update_back: Screen::Settings,
            ..AppState::default()
        };
        assert!(state.apply_update_event(UpdateEvent::Checked(Ok(None))));
        assert_eq!(state.update.stage, UpdateStage::UpToDate);
        assert_eq!(state.screen, Screen::Update);
        assert!(state.apply_update_event(UpdateEvent::Checked(Err("boom".to_owned()))));
        assert_eq!(state.update.stage, UpdateStage::Failed);
        assert_eq!(
            state.update.note,
            pholix_ui::tf!("update.check_failed", ("error", &"boom"))
        );
        assert!(state.close_update());
        assert_eq!(state.screen, Screen::Settings);
    }

    #[test]
    fn update_progress_and_cancel_update_page_state() {
        let mut state = AppState {
            screen: Screen::Update,
            update: UpdateState {
                stage: UpdateStage::Downloading,
                release: Some(sample_release()),
                progress: (0, 0),
                ..UpdateState::default()
            },
            update_back: Screen::Settings,
            ..AppState::default()
        };
        assert!(state.apply_update_event(UpdateEvent::Progress(1, 4)));
        assert_eq!(state.update.progress, (1, 4));
        assert!(state.update_cancel());
        assert_eq!(state.update.stage, UpdateStage::Available);
        assert_eq!(state.update.note, pholix_ui::t!("update.cancelled"));
        assert_eq!(state.screen, Screen::Update);
        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("update-confirm").is_some());
        assert!(rt.find("update-cancel").is_some());
    }

    /// 进程内的本地语料站点（`scripts/fixture-site/lib.rs`），只在测试下编译。
    #[allow(dead_code, unused_imports)]
    mod fixture_site {
        include!("../scripts/fixture-site/lib.rs");
    }

    fn fixture_assets() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")
    }

    /// 推进到 `pending` 清空或超时；返回是否清空。
    fn settle(rt: &mut Runtime<AppState>, label: &str) -> bool {
        for _ in 0..400 {
            rt.frame(0.05);
            if rt.state.pending.is_none() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        eprintln!("timed out waiting for {label}; error={:?}", rt.state.error);
        false
    }

    /// P0 端到端：真实 HTTP 语料站点 → 配置 → 站点 → 分类 → 列表 → 详情 → 播放地址。
    ///
    /// 覆盖 type 0（XML）与 type 4（JSON）两条解析路径；每一步同时断言语料站点
    /// 收到了对应请求，证明数据确实经过了网络而不是被场景注入。
    #[test]
    fn fixture_site_end_to_end() {
        let site = fixture_site::FixtureSite::start(&fixture_assets());
        let base = site.base_url();

        // 配置地址是一个远端 Depot 条目；Enter 载入后两个语料站点进入首页。
        let mut state = AppState {
            depot: Some(DepotState::new(vec![Depot {
                name: "语料".to_owned(),
                url: format!("{base}/config.json"),
            }])),
            ..AppState::default()
        };
        assert!(state.open_depot(), "打开配置列表应发起下载");
        for _ in 0..400 {
            if state.poll_depot() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(state.depot.is_none(), "配置载入后应退出配置列表");
        assert_eq!(state.home.sites().len(), 2, "语料配置应提供两个站点");
        assert!(site.requested("/config.json"), "配置应从语料站点下载");

        let mut rt = Runtime::new(state, view, (960.0, 600.0), Env::new(true, 2.0));
        rt.poll = Some(poll);
        rt.frame(0.0);

        // --- type 0（XML 站）---
        assert!(rt.find("site-0").is_some(), "首页应渲染站点 0");
        rt.click("site-0");
        rt.frame(0.1);
        rt.frame(0.2);
        assert_eq!(rt.state.screen, Screen::Browse, "点击站点应进入分类页");
        assert!(settle(&mut rt, "XML 站首页"), "XML 站首页应加载完成");
        assert!(site.requested("/xml/api"), "XML 站首页请求应到达语料站点");
        assert!(rt.find("category-0").is_some(), "分类页应渲染语料分类");

        rt.click("category-0");
        rt.frame(0.1);
        rt.frame(0.2);
        assert_eq!(rt.state.screen, Screen::List, "点击分类应进入列表页");
        assert!(settle(&mut rt, "XML 站列表"), "XML 站列表应加载完成");
        assert!(rt.find("vod-0").is_some(), "列表页应渲染语料影片");

        rt.click("vod-0");
        rt.frame(0.1);
        rt.frame(0.2);
        assert_eq!(rt.state.screen, Screen::Detail, "点击影片应进入详情页");
        assert!(settle(&mut rt, "XML 站详情"), "XML 站详情应加载完成");
        let detail = rt.state.detail.as_ref().expect("详情页应持有影片");
        assert_eq!(detail.vod().vod_name, "语料电影一");
        assert_eq!(detail.vod().vod_play_from, "线路A$$$线路B");
        assert!(
            rt.find("episode-0").is_some() && rt.find("flag-1").is_some(),
            "详情页应渲染剧集与两条线路"
        );
        assert!(site.requested("/cover.png"), "详情页封面应从语料站点下载");

        // 详情 Enter → 播放：type 0 直链直接交给播放器（无 playerContent 请求）。
        assert!(rt.state.play_selected(), "详情页 Enter 应起播");
        assert_eq!(rt.state.screen, Screen::Player);
        assert!(rt.state.media.is_some(), "起播后应挂载播放器");

        // --- type 4（JSON 站）---
        // 按真实路径返回首页（Player → Detail → List → Browse → Home）。
        for _ in 0..8 {
            if rt.state.screen == Screen::Home {
                break;
            }
            rt.state.back();
        }
        assert_eq!(rt.state.screen, Screen::Home, "应能返回首页");
        rt.frame(0.1);
        // 两张站点卡并排时第二张可能在 600pt 视口之外；`Runtime::find` 只能定位被绘制的
        // 元素。像用户一样按一次 ↓：`on_key` 会把获得焦点的卡片滚进视口。
        rt.update(|state: &mut AppState, tx: &mut Tx| {
            assert!(
                on_key(
                    state,
                    &KeyEvent {
                        key: Key::Down,
                        mods: Default::default(),
                    },
                    tx,
                ),
                "↓ 键在首页应被处理"
            );
        });
        rt.frame(0.1);
        rt.frame(0.2);
        assert_eq!(
            rt.state.home.cursor().selected(),
            Some(1),
            "↓ 键应把焦点移到站点 1"
        );
        assert!(rt.find("site-1").is_some(), "站点 1 应在获得焦点后滚进视口");
        rt.click("site-1");
        rt.frame(0.1);
        rt.frame(0.2);
        assert_eq!(rt.state.screen, Screen::Browse);
        assert!(settle(&mut rt, "JSON 站首页"), "JSON 站首页应加载完成");
        rt.click("category-1");
        rt.frame(0.1);
        rt.frame(0.2);
        assert_eq!(rt.state.screen, Screen::List);
        assert!(settle(&mut rt, "JSON 站列表"), "JSON 站列表应加载完成");
        rt.click("vod-0");
        rt.frame(0.1);
        rt.frame(0.2);
        assert_eq!(rt.state.screen, Screen::Detail);
        assert!(settle(&mut rt, "JSON 站详情"), "JSON 站详情应加载完成");
        let detail = rt.state.detail.as_ref().expect("JSON 站详情");
        assert_eq!(detail.vod().vod_name, "语料剧集一");
        assert_eq!(
            detail.vod().vod_play_from,
            "线路A$$$线路B",
            "JSON 站应解析出两条线路"
        );
        assert!(
            rt.find("episode-1").is_some(),
            "语料剧集一有两集，应渲染第二集"
        );

        assert!(rt.state.play_selected(), "JSON 站详情 Enter 应起播");
        assert!(settle(&mut rt, "JSON 站 playerContent"));
        assert!(
            rt.state.error.is_none(),
            "JSON 站起播不应报错: {:?}",
            rt.state.error
        );
    }
}
