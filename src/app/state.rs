//! 外壳页面状态：更新页、历史、收藏、节目单与 Depot/预加载槽位。
//!
//! 从 `app.rs` 拆出；对 `app` 内其它子模块经 `app.rs` 再导出可见。

use super::*;
use crate::app::library::LibraryFilter;

/// 更新流程阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum UpdateStage {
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
pub(crate) struct UpdateState {
    pub(crate) stage: UpdateStage,
    pub(crate) release: Option<ReleaseInfo>,
    pub(crate) rx: Option<Receiver<UpdateEvent>>,
    pub(crate) cancel: Option<Arc<AtomicBool>>,
    pub(crate) progress: (u64, u64),
    pub(crate) path: Option<std::path::PathBuf>,
    pub(crate) note: String,
    pub(crate) manual: bool,
    pub(crate) dismissed: bool,
}

/// 删除后撤销提示保留的时长（毫秒）。
pub(crate) const LIBRARY_UNDO_MS: i64 = 6_000;

/// 最近一次删除的历史记录，供撤销恢复。
#[derive(Debug, Clone)]
pub(crate) struct HistoryUndo {
    pub(crate) record: pholix_store::model::HistoryRecord,
    pub(crate) index: usize,
    pub(crate) at_ms: i64,
}

/// 最近一次删除的收藏记录，供撤销恢复。
#[derive(Debug, Clone)]
pub(crate) struct FavoriteUndo {
    pub(crate) record: pholix_store::model::KeepRecord,
    pub(crate) index: usize,
    pub(crate) at_ms: i64,
}

/// 播放历史列表。
#[derive(Debug, Default)]
pub(crate) struct HistoryState {
    pub(crate) records: Vec<pholix_store::model::HistoryRecord>,
    /// 打开页面时的站点快照：把 `site_key` 解析成内容源标签，也参与模糊搜索。
    pub(crate) sites: Vec<Site>,
    pub(crate) covers: Vec<Option<rune::Image>>,
    /// 光标下标指向「筛选排序后的可见列表」。
    pub(crate) cursor: pholix_ui::ListCursor,
    /// 搜索词、正倒序与按天/按月分组。
    pub(crate) filter: LibraryFilter,
    /// Del 键删除当前项的确认态：记录已进入「再次点击确认」的 key；换选或删除后失效。
    pub(crate) delete_pending: Option<String>,
    /// 工具栏清空按钮的确认态：第一次点击只置位，第二次点击才清空全部历史。
    pub(crate) clear_armed: bool,
    /// 最近一次删除的记录；超时或撤销后清空。
    pub(crate) undo: Option<HistoryUndo>,
}

/// 收藏列表。
#[derive(Debug, Default)]
pub(crate) struct FavoritesState {
    pub(crate) records: Vec<pholix_store::model::KeepRecord>,
    pub(crate) covers: Vec<Option<rune::Image>>,
    /// 光标下标指向「筛选排序后的可见列表」。
    pub(crate) cursor: pholix_ui::ListCursor,
    /// 搜索词、正倒序与按天/按月分组。
    pub(crate) filter: LibraryFilter,
    /// Del 键删除当前项的确认态：已进入「再次点击确认」的收藏 key。
    pub(crate) delete_pending: Option<String>,
    /// 工具栏清空按钮的确认态：第一次点击只置位，第二次点击才清空全部收藏。
    pub(crate) clear_armed: bool,
    /// 最近一次删除的收藏；超时或撤销后清空。
    pub(crate) undo: Option<FavoriteUndo>,
}

/// 直播节目单；`channel` 保留起播需要的地址/请求头，`catchup` 决定能否回看。
#[derive(Debug, Default)]
pub(crate) struct EpgState {
    pub(crate) channel: pholix_live::model::Channel,
    pub(crate) live_url: String,
    pub(crate) catchup: Option<pholix_live::model::Catchup>,
    pub(crate) rows: Vec<EpgRow>,
    pub(crate) cursor: pholix_ui::ListCursor,
    pub(crate) now_ms: i64,
    pub(crate) pending: Option<std::sync::mpsc::Receiver<Vec<pholix_live::epg::Program>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EpgRow {
    pub(crate) title: String,
    pub(crate) start_ms: i64,
    pub(crate) end_ms: i64,
}

/// Depot 配置列表：选中后下载并解析成 `VodConfig`。
#[derive(Debug, Default)]
pub(crate) struct DepotState {
    pub(crate) entries: Vec<Depot>,
    pub(crate) cursor: usize,
    pub(crate) pending: Option<Receiver<Result<ConfigDocument, String>>>,
    pub(crate) error: Option<String>,
}

impl DepotState {
    pub(crate) fn new(entries: Vec<Depot>) -> Self {
        Self {
            entries,
            ..Self::default()
        }
    }

    pub(crate) fn move_down(&mut self) -> bool {
        if self.cursor + 1 < self.entries.len() {
            self.cursor += 1;
            true
        } else {
            false
        }
    }

    pub(crate) fn move_up(&mut self) -> bool {
        if self.cursor > 0 {
            self.cursor -= 1;
            true
        } else {
            false
        }
    }

    pub(crate) fn select(&mut self, index: usize) -> bool {
        if index < self.entries.len() {
            self.cursor = index;
            true
        } else {
            false
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn selected(&self) -> Option<&Depot> {
        self.entries.get(self.cursor)
    }
}

/// 封面目标：详情页、列表与搜索结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CoverSlot {
    Detail,
    List(usize),
    Live(usize),
    History(usize),
    Favorite(usize),
    /// 搜索结果封面：键为片名归一化（[`pholix_feature_search::title_key`]）。
    Search(String),
    /// 首页最近观看横条；换批时旧下标结果丢弃。
    HomeHistory(usize),
    /// 首页推荐货架海报：扁平下标与 [`pholix_feature_home::HomeState`] 的货架顺序一致。
    HomeShelf(usize),
    /// 首页壁纸，不随页面切换丢弃。
    Wall,
}

#[derive(Debug)]
pub(crate) struct CoverJob {
    pub(crate) slot: CoverSlot,
    pub(crate) url: String,
    pub(crate) headers: std::collections::BTreeMap<String, String>,
}

/// 下载代次 + 目标 + 字节接收端；代次不匹配说明结果已过期。
pub(crate) type CoverPending = (u64, CoverSlot, Receiver<Result<Vec<u8>, String>>);

/// 已解析并解码首帧的下一集；换集时直接接管，避免再次请求与冷启动解码。
#[derive(Debug)]
pub(crate) struct PreloadedVod {
    pub(crate) episode_url: String,
    pub(crate) flag: String,
    pub(crate) source: String,
    pub(crate) header: std::collections::BTreeMap<String, String>,
    /// type 4 站点的 `playerContent` 载荷；直链为空。
    pub(crate) result: Option<Box<VodResult>>,
    pub(crate) clip: Player,
    /// 预取播放器使用的本地媒体中继会话；接管播放后交给 `AppState::media_playback`。
    pub(crate) playback: Option<MediaPlayback>,
}

/// 预取结果能否接管播放：目标必须是请求的这一集，且解码没有失败。
///
/// 失败的预取必须丢弃并回退到正常请求，这样播放器才能走重试/换线路。
pub(crate) fn accepts_preload(target: &PreloadedVod, episode_url: &str, flag: &str) -> bool {
    preload_matches(target, episode_url, flag)
        && !matches!(target.clip.state(), rune::PlayerState::Failed(_))
}

/// 预取结果是否就是请求的这一集（地址与线路都一致），不考虑解码状态。
pub(crate) fn preload_matches(target: &PreloadedVod, episode_url: &str, flag: &str) -> bool {
    target.episode_url == episode_url && target.flag == flag
}

/// 正在向 type 4 站点解析下一集；代次变化后结果丢弃。
#[derive(Debug)]
pub(crate) struct PreloadJob {
    pub(crate) epoch: u64,
    pub(crate) episode_url: String,
    pub(crate) flag: String,
    pub(crate) rx: Receiver<Loaded>,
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
