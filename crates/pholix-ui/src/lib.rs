//! 设计系统、主题、焦点与通用组件；唯一允许依赖 rune-kit 的领域 UI 层。

use std::sync::{Arc, Mutex};

use rune::{Align, Color, El, SurfaceFit, TxHandler, col, el, row, text};
use rune_kit::Kit;

pub mod i18n;
pub mod responsive;
pub mod theme;
pub mod tv;

/// 列表光标：越界移动被夹住，空列表保持 0。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListCursor {
    index: usize,
    len: usize,
}

impl ListCursor {
    #[must_use]
    pub fn new(len: usize) -> Self {
        Self { index: 0, len }
    }

    #[must_use]
    pub fn index(&self) -> usize {
        self.index
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// 重建列表：保留旧下标，超出新长度时夹到末尾。
    pub fn reset(&mut self, len: usize) {
        self.len = len;
        self.index = self.index.min(len.saturating_sub(1));
    }

    /// 下一个；已到末尾返回 `false`。
    pub fn move_next(&mut self) -> bool {
        if self.index + 1 >= self.len {
            return false;
        }
        self.index += 1;
        true
    }

    /// 上一个；已在开头返回 `false`。
    pub fn move_prev(&mut self) -> bool {
        if self.index == 0 {
            return false;
        }
        self.index -= 1;
        true
    }

    /// 直接选中某个下标；越界返回 `false`。
    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.len {
            return false;
        }
        self.index = index;
        true
    }

    /// 当前选中项在列表中的位置；空列表为 `None`。
    #[must_use]
    pub fn selected(&self) -> Option<usize> {
        (self.index < self.len).then_some(self.index)
    }
}

/// 页面骨架：标题 + 内容，统一背景/间距。
#[must_use]
pub fn page(title: &str, theme: &Theme, body: El) -> El {
    page_with_background(title, theme, body, None)
}

/// 与 [`page`] 相同，但在内容下方铺一张半透明壁纸。
#[must_use]
pub fn page_with_background(
    title: &str,

    theme: &Theme,

    body: El,

    wall: Option<&rune::Image>,
) -> El {
    let pal = theme.tv();
    let content = content_column()
        .child(
            text(title.to_owned())
                .key("page-title")
                .font(tv::title_style())
                .color(pal.ink),
        )
        .child(body);
    page_root(theme, wall, content)
}

/// 无标题页面骨架：详情等把标题放进信息区的页面使用；背景、滚动与限宽同 [`page`]。
#[must_use]
pub fn page_bare(theme: &Theme, body: El) -> El {
    page_root(theme, None, content_column().child(body))
}

/// 带 TV 工具栏的页面：48pt 标志 + 24sp 标题 + 可选右侧内容，支持壁纸。
#[must_use]
pub fn page_with_toolbar(
    theme: &Theme,
    logo: Option<&rune::Image>,
    title: &str,
    trailing: Option<El>,
    body: El,
    wall: Option<&rune::Image>,
) -> El {
    let toolbar = tv_toolbar(theme, logo, title, trailing);
    page_root(theme, wall, content_column().child(toolbar).child(body))
}

/// 内容列：TV 24dp 页边距（手机 16pt），限宽居中，纵向 16pt 间距。
fn content_column() -> El {
    let class = responsive::current();
    let pad = if class.uses_bottom_nav() {
        tv::PAGE_PAD_COMPACT
    } else {
        tv::PAGE_PAD
    };
    col()
        .key("page-content")
        .w_full()
        .max_w(class.content_max_width())
        .gap(tv::PAGE_GAP)
        .px(pad)
        .py(pad)
}

/// 页面根：页面底色 + 可选壁纸 + 可滚动内容区。
fn page_root(theme: &Theme, wall: Option<&rune::Image>, content: El) -> El {
    let mut root = col().w_full().h_full().fill(theme.tv().screen);
    if let Some(wall) = wall {
        root = root.child(
            el().key("page-wall")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .pixels_fit(wall.pixels(), SurfaceFit::Fill)
                .opacity(0.28),
        );
    }
    root.child(
        col()
            .key("page-scroll")
            .w_full()
            .h_full()
            .items_center()
            .scroll(rune::ScrollSpec::default())
            .child(content),
    )
}

/// TV 工具栏：48pt 标志 + 24sp 标题 + 可选右侧内容（TV `activity_home.xml`）。
#[must_use]
pub fn tv_toolbar(
    theme: &Theme,
    logo: Option<&rune::Image>,
    title: &str,
    trailing: Option<El>,
) -> El {
    let pal = theme.tv();
    let mut bar = row().key("page-toolbar").w_full().items_center().gap(12.0);
    if let Some(logo) = logo {
        bar = bar.child(
            el().key("home-logo")
                .w(tv::LOGO_SIZE)
                .h(tv::LOGO_SIZE)
                .radius(tv::RADIUS_CARD)
                .pixels_fit(logo.pixels(), SurfaceFit::Fit),
        );
    }
    bar = bar.child(
        text(title.to_owned())
            .key("page-title")
            .font(tv::title_style())
            .color(pal.ink)
            .grow(1.0)
            .max_lines(1),
    );
    if let Some(trailing) = trailing {
        bar = bar.child(trailing);
    }
    bar
}

/// 首页功能入口：TV `adapter_func.xml` 的 100×100 方块（18sp 文字 + 焦点描边）。
#[must_use]
pub fn function_tile(label: &str, selected: bool, key: String, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    el().key(key)
        .w(tv::TILE_SIZE)
        .h(tv::TILE_SIZE)
        .radius(tv::RADIUS_ITEM)
        .fill(pal.item_fill(selected))
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .center()
        .child(
            text(label.to_owned())
                .font(tv::setting_style())
                .color(pal.ink)
                .align(Align::Center)
                .max_lines(1),
        )
        .on_press(theme.press(tap))
}

/// 菜单行：TV 列表项（`black_20` 普通 / `black_40` + 1.5dp 白描边选中）。
#[must_use]
pub fn menu_row(label: &str, selected: bool, key: String, theme: &Theme) -> El {
    let pal = theme.tv();
    col()
        .key(key)
        .w_full()
        .h(44.0)
        .radius(tv::RADIUS_ITEM)
        .fill(pal.item_fill(selected))
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .center()
        .child(
            text(label.to_owned())
                .font(tv::body_style())
                .color(pal.ink)
                .max_lines(1),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pholix_ui_theme(dark: bool) -> Theme {
        Theme::new(dark, &Taps::new())
    }

    #[test]
    fn page_scrolls_when_content_exceeds_the_viewport() {
        use rune::{Env, Runtime, TouchPhase};
        struct Rows;
        let mut rt = Runtime::new(
            Rows,
            |_: &Rows, _cx: &mut rune::Cx<Rows>| {
                let mut rows = col().w_full().gap(4.0);
                for index in 0..30 {
                    rows = rows.child(
                        col()
                            .key(format!("row-{index}"))
                            .w_full()
                            .h(40.0)
                            .child(text(format!("第 {index} 行"))),
                    );
                }
                page("长页面", &pholix_ui_theme(true), rows)
            },
            (960.0, 600.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        let (_, before) = rt.find("row-0").expect("row-0 应存在");
        rt.update(|_: &mut Rows, tx: &mut rune::Tx| tx.scroll_into_view("row-20"));
        rt.frame(0.2);
        let (_, revealed) = rt.find("row-20").expect("row-20 应存在");
        assert!(
            revealed < 600.0,
            "scroll_into_view 后 row-20 应在视口内，实际 {revealed}"
        );
        rt.touch(1, TouchPhase::Started, 480.0, 520.0, 0.0);
        rt.touch(1, TouchPhase::Moved, 480.0, 300.0, 0.05);
        rt.touch(1, TouchPhase::Ended, 480.0, 220.0, 0.1);
        for step in 0..20 {
            rt.frame(0.1 + f64::from(step) * 0.05);
        }
        let (_, after) = rt.find("row-0").expect("row-0 应存在");
        assert!(
            after < before - 20.0,
            "上滑必须滚动页面，row-0 从 {before} 移到 {after}"
        );
    }

    #[test]
    fn cursor_clamps_and_reports_moves() {
        let mut cursor = ListCursor::new(3);
        assert_eq!(cursor.selected(), Some(0));
        assert!(!cursor.move_prev());
        assert!(cursor.move_next());
        assert_eq!(cursor.index(), 1);
        cursor.reset(1);
        assert_eq!(cursor.index(), 0);
        cursor.reset(0);
        assert_eq!(cursor.selected(), None);
        assert!(!cursor.move_next());
        assert!(!cursor.move_prev());
    }

    #[test]
    fn vod_card_exposes_badges_and_keeps_the_placeholder_keyless() {
        use rune::{Env, Runtime};
        struct Card;
        let mut rt = Runtime::new(
            Card,
            |_: &Card, _cx: &mut rune::Cx<Card>| {
                let theme = pholix_ui_theme(true);
                col().w_full().child(vod_card(
                    PosterCard {
                        title: "示例影片",
                        remark: Some("已完结"),
                        year: Some("2026"),
                        site: Some("站点甲"),
                        cover: None,
                    },
                    true,
                    "vod-0".to_owned(),
                    &theme,
                    Tap::List(0),
                ))
            },
            (960.0, 600.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        for key in ["vod-0", "vod-0-year", "vod-0-site", "vod-0-remark"] {
            assert!(rt.find(key).is_some(), "TV 海报卡应渲染 {key}");
        }
        assert!(
            rt.find("vod-0-cover").is_none(),
            "无封面时不生成封面节点（沿用列表测试的约定）"
        );
    }
}

/// 列表项点击产生的动作；`AppState` 在 `poll` 里统一消费。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tap {
    Depot(usize),
    Home(usize),
    /// 首页最近观看横条：点第几条直接续播。
    HomeHistory(usize),
    HomeMenu(usize),
    Category(usize),
    /// 分类筛选：第几个分类、第几个取值。
    Filter(usize, usize),
    List(usize),
    /// 列表底部的「加载下一页」。
    ListMore,
    /// 播放页下方的「暂停 / 继续」。
    PlayerToggle,
    /// 播放页下方的「上一集」。
    PlayerPrev,
    /// 播放页下方的「下一集」。
    PlayerNext,
    /// 播放页下方的逐帧步进（负数为后退）。
    PlayerStep(i32),
    PlayerSubtitle,
    PlayerDanmaku,
    PlayerScale,
    PlayerSlower,
    PlayerFaster,
    /// 播放页的静音切换。
    PlayerMute,
    /// 进入或退出系统画中画（仅 macOS/iOS/Web 支持）。
    PlayerPip,
    /// 在多条可用字幕轨之间循环。
    PlayerSubtitleTrack,
    /// 在多个插件弹幕源之间循环。
    PlayerDanmakuTrack,
    /// 播放页的「弹幕搜索」。
    PlayerDanmakuSearch,
    /// 从本地文件载入字幕。
    PlayerLocalSubtitle,
    /// 导出当前字幕为 SRT 文件。
    PlayerSubtitleExport,
    /// 用公共翻译服务翻译当前字幕并追加为一条本地轨道。
    PlayerSubtitleTranslate,
    /// 分享当前播放地址。
    PlayerShare,
    /// 字幕提前 0.5 秒。
    PlayerSubtitleEarlier,
    /// 字幕延后 0.5 秒。
    PlayerSubtitleLater,
    /// 播放页的「选集」。
    PlayerEpisodes,
    /// 播放页的「线路」。
    PlayerLines,
    /// 播放页的「音效」。
    PlayerAudioEffect,
    /// 播放页「音轨翻译」入口。
    PlayerVoiceSubtitle,
    /// 音轨翻译面板：开始/停止。
    VoiceToggle,
    /// 音轨翻译面板：切换目标语言。
    VoiceLanguage,
    /// 音效面板的行。
    AudioEffectRow(usize),
    /// 把当前位置设为片头。
    PlayerOpening,
    /// 片头恢复自动。
    PlayerOpeningReset,
    /// 把当前位置设为片尾。
    PlayerEnding,
    /// 片尾恢复自动。
    PlayerEndingReset,
    /// 选集倒序/正序切换。
    PlayerRevSort,
    /// 倒序播放/正序播放切换。
    PlayerRevPlay,
    /// 字幕站启用页的站点行。
    SubtitleService(usize),
    /// 翻译服务列表页的服务行。
    TranslationService(usize),
    /// 翻译服务编辑页的可选模型行。
    TranslationModel(usize),
    /// 翻译服务编辑页的「测试连接」按钮。
    TranslationTest,
    /// 翻译服务列表页的「自动排序」按钮。
    TranslationAutoSort,
    /// 翻译服务列表页的「上移」按钮。
    TranslationMoveUp,
    /// 翻译服务列表页的「下移」按钮。
    TranslationMoveDown,
    /// ChatGPT 账号页的已保存账号行。
    ChatGptProfile(usize),
    /// ChatGPT 账号页的「登录」按钮。
    ChatGptSignIn,
    /// ChatGPT 账号页的「取消登录」按钮。
    ChatGptCancel,
    /// ChatGPT 账号页的「退出登录」按钮。
    ChatGptSignOut,
    /// ChatGPT 账号页的「管理用量」按钮。
    ChatGptUsage,
    /// 弹幕搜索页的「搜索」按钮。
    DanmakuSearchSubmit,
    /// 弹幕搜索页的「弹幕库地址」按钮。
    DanmakuSearchSettings,
    /// 弹幕搜索页的结果行。
    DanmakuResult(usize),
    /// 投屏页的设备行。
    Cast(usize),
    /// 投屏控制：音量 -10。
    CastVolumeDown,
    /// 投屏控制：音量 +10。
    CastVolumeUp,
    /// 投屏控制：静音/恢复。
    CastMute,
    /// 投屏控制：后退 10 秒。
    CastSeekBack,
    /// 投屏控制：前进 10 秒。
    CastSeekForward,
    /// 投屏控制：停止播放。
    CastStop,
    /// 插件对话框的「复制」按钮（复制消息正文）。
    DialogCopy,
    /// 插件对话框里第几个输入项（文本聚焦或下拉切值）。
    DialogField(usize),
    /// 插件对话框里第几个按钮。
    DialogButton(usize),
    /// 网页登录页的「在外部浏览器打开」。
    WebExternal,
    /// 网页登录页的「返回」。
    WebClose,
    /// 更新页的「更新 / 安装 / 重试」按钮。
    UpdateConfirm,
    /// 更新页的「稍后 / 取消下载」按钮。
    UpdateCancel,
    Flag(usize),
    Episode(usize),
    Live(usize),
    /// 直播分组标题：点一次切到下一组。
    LiveGroup,
    /// 直播分组侧栏：直接选中第几组（TV `CustomLiveListView` 的分组列）。
    LiveGroupAt(usize),
    /// 直播源标题：点一次切到下一个配置源。
    LiveSource,
    Search(usize),
    History(usize),
    /// 历史页底部的「删除当前项」。
    HistoryDelete,
    Favorite(usize),
    /// 收藏页底部的「删除当前项」。
    FavoriteDelete,
    /// 节目单行。
    Epg(usize),
    Settings(usize),
    /// 插件管理页的插件行。
    Plugin(usize),
    /// 插件管理页的「清除选中缓存」。
    PluginClear,
}

/// 跨视图传递点击结果的队列；视图只入队，状态机负责执行。
#[derive(Debug, Clone, Default)]
pub struct Taps(Arc<Mutex<Vec<Tap>>>);

impl Taps {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 记一次点击；点击队列的锁已中毒时返回 `false`（此时进程里已有线程 panic，点击丢弃）。
    pub fn push(&self, tap: Tap) -> bool {
        match self.0.lock() {
            Ok(mut taps) => {
                taps.push(tap);
                true
            }
            Err(_) => false,
        }
    }

    /// 取走当前积压的点击。
    #[must_use]
    pub fn drain(&self) -> Vec<Tap> {
        self.0
            .lock()
            .map(|mut taps| std::mem::take(&mut *taps))
            .unwrap_or_default()
    }
}

/// 一个视图的主题上下文：外观（深/浅）、对应的 token 与点击队列。
///
/// 每个 `view()` 开头构造一次并传给各个原语，取代逐个传 `dark` / `taps`：
/// 调用处不再出现含义不明的布尔值，原语也不必各自重建 token。
#[derive(Debug, Clone)]
pub struct Theme {
    /// 是否深色外观；语义取用请用 [`Theme::is_dark`]。
    dark: bool,
    /// 与 `dark` 对应的 token 束。
    kit: Kit,
    /// 点击入队队列（内部是 `Arc`，克隆只增加引用计数）。
    taps: Taps,
}

impl Theme {
    /// 按外观与点击队列构造视图上下文。
    #[must_use]
    pub fn new(dark: bool, taps: &Taps) -> Self {
        Self {
            dark,
            kit: theme::kit(dark),
            taps: taps.clone(),
        }
    }

    /// 是否深色外观。
    #[must_use]
    pub fn is_dark(&self) -> bool {
        self.dark
    }

    /// 当前外观的 token 束。
    #[must_use]
    pub fn kit(&self) -> &Kit {
        &self.kit
    }

    /// TV 视觉调色板：页面视觉的唯一颜色来源。
    #[must_use]
    pub fn tv(&self) -> tv::Palette {
        tv::Palette::new(self.dark)
    }

    /// 把一次点击排进队列并请求下一帧。
    #[must_use]
    pub fn press(&self, tap: Tap) -> TxHandler {
        let taps = self.taps.clone();
        TxHandler::any(move |tx| {
            taps.push(tap);
            tx.request_poll();
        })
    }
}

/// TV 按钮/胶囊：28pt 圆角、1dp 柔描边、14sp 文字（TV `shape_button_normal.xml`）。
#[must_use]
pub fn tap_button(label: &str, key: String, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    el().key(key)
        .h(36.0)
        .px(14.0)
        .radius(tv::RADIUS_SHEET)
        .fill(pal.fill_normal)
        .border(1.0, pal.stroke_soft)
        .center()
        .child(
            text(label.to_owned())
                .font(tv::label_style())
                .color(pal.ink)
                .max_lines(1),
        )
        .on_press(theme.press(tap))
}

/// 可点击的菜单行：点击只入队，不直接改状态。
#[must_use]
pub fn tap_row(label: &str, selected: bool, key: String, theme: &Theme, tap: Tap) -> El {
    tap_row_h(label, selected, key, theme, tap, 40.0)
}

/// 带 32×48 封面的可点行；没有封面时与原菜单行一致。
#[must_use]
pub fn tap_row_with_cover(
    label: &str,
    cover: Option<&rune::Image>,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    tap_row_with_image(
        label,
        cover,
        (32.0, 48.0),
        SurfaceFit::Fill,
        selected,
        key,
        theme,
        tap,
    )
}

/// 带 48×36 台标的可点行（TV `adapter_channel.xml`）；图标按比例落在方框内。
#[must_use]
pub fn tap_row_with_icon(
    label: &str,
    icon: Option<&rune::Image>,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    tap_row_with_image(
        label,
        icon,
        (48.0, 36.0),
        SurfaceFit::Fit,
        selected,
        key,
        theme,
        tap,
    )
}

#[allow(clippy::too_many_arguments, reason = "两个公开包装共用一套行布局")]
fn tap_row_with_image(
    label: &str,
    image: Option<&rune::Image>,
    size: (f32, f32),
    fit: SurfaceFit,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    let pal = theme.tv();
    let mut content = row().w_full().h_full().px(12.0).gap(12.0).items_center();
    if let Some(image) = image {
        content = content.child(
            el().key(format!("{key}-cover"))
                .w(size.0)
                .h(size.1)
                .radius(tv::RADIUS_ITEM)
                .pixels_fit(image.pixels(), fit),
        );
    }
    content = content.child(
        text(label.to_owned())
            .font(tv::body_style())
            .color(pal.ink)
            .grow(1.0)
            .max_lines(1),
    );
    el().key(key)
        .w_full()
        .h(56.0)
        .radius(tv::RADIUS_ITEM)
        .fill(pal.item_fill(selected))
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .child(content)
        .on_press(theme.press(tap))
}

/// 指定行高的可点菜单行；设置页行数多时压缩到 `height`。
#[must_use]
pub fn tap_row_h(
    label: &str,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
    height: f32,
) -> El {
    menu_row(label, selected, key, theme)
        .h(height)
        .on_press(theme.press(tap))
}

/// TV 设置行（`activity_setting.xml`）：18sp 标签居左、16sp 当前值弱化靠右，选中行高亮描边。
#[must_use]
pub fn setting_row(
    label: &str,
    value: &str,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    let pal = theme.tv();
    let mut content = row()
        .w_full()
        .h_full()
        .px(12.0)
        .gap(12.0)
        .items_center()
        .child(
            text(label.to_owned())
                .font(tv::setting_style())
                .color(pal.ink)
                .grow(1.0)
                .max_lines(1),
        );
    if !value.is_empty() {
        content = content.child(
            text(value.to_owned())
                .font(tv::body_style())
                .color(pal.ink_muted)
                .max_lines(1),
        );
    }
    el().key(key)
        .w_full()
        .h(52.0)
        .radius(tv::RADIUS_ITEM)
        .fill(pal.item_fill(selected))
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .child(content)
        .on_press(theme.press(tap))
}

/// 分节标题：大标题 + 可选右侧操作（「更多 / 加载下一页」）。
#[must_use]
pub fn section_header(key: &str, title: &str, trailing: Option<El>, theme: &Theme) -> El {
    let pal = theme.tv();
    let mut head = row()
        .w_full()
        .h(36.0)
        .items_center()
        .key(key.to_owned())
        .child(
            text(title.to_owned())
                .font(tv::section_style())
                .color(pal.ink),
        );
    if let Some(trailing) = trailing {
        head = head.child(el().grow(1.0)).child(trailing);
    }
    head
}

/// 单张海报卡的宽度上限：宽屏 6 列时卡片较窄，超过这个宽度会让封面显得过宽。
const CARD_MAX_WIDTH: f32 = 320.0;

/// 当前视口下 TV 海报卡的（卡片宽, 封面高）：按列数、页边距与 16pt 间距均分可用宽度，
/// 封面高由 TV 默认比例 0.75（宽/高）计算。
fn poster_metrics() -> (f32, f32) {
    let class = responsive::current();
    let window_w = rune::memo::window_size().map_or(960.0, |(w, _)| w);
    let width = window_w.min(class.content_max_width());
    let pad = if class.uses_bottom_nav() {
        tv::PAGE_PAD_COMPACT
    } else {
        tv::PAGE_PAD
    };
    let columns = responsive::columns(class) as f32;
    let usable = (width - 2.0 * pad - tv::PAGE_GAP * (columns - 1.0)).max(64.0);
    let card_w = (usable / columns).clamp(96.0, CARD_MAX_WIDTH);
    let cover_h = (card_w / tv::POSTER_ASPECT).clamp(128.0, 480.0);
    (card_w, cover_h)
}

/// TV 海报卡字段：标题、备注角标、年份/站点角标与封面。
#[derive(Debug, Clone, Copy)]
pub struct PosterCard<'a> {
    /// 卡片名称（名称条）。
    pub title: &'a str,
    /// 封面右下角备注角标（如「已完结」「更新至 12 集」）。
    pub remark: Option<&'a str>,
    /// 封面左上角年份角标（TV `adapter_vod.xml` 的 `year`）。
    pub year: Option<&'a str>,
    /// 封面左上角站点角标（TV `adapter_vod.xml` 的 `site`）。
    pub site: Option<&'a str>,
    /// 封面图；缺失时留同尺寸底色块。
    pub cover: Option<&'a rune::Image>,
}

/// TV 海报卡（`adapter_vod.xml`）：3:4 封面 + 年份/站点/备注角标 + 底部名称条 + 焦点描边。
#[must_use]
pub fn vod_card(card: PosterCard<'_>, selected: bool, key: String, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    let (card_width, cover_height) = poster_metrics();
    let cover_key = format!("{key}-cover");
    let cover_box = match card.cover {
        Some(image) => el()
            .key(cover_key)
            .w_full()
            .h(cover_height)
            .radius(tv::RADIUS_CARD)
            .pixels_fit(image.pixels(), SurfaceFit::Fill),
        None => el()
            .w_full()
            .h(cover_height)
            .radius(tv::RADIUS_CARD)
            .fill(pal.fill_normal)
            .center()
            .px(8.0)
            .child(
                text(card.title.to_owned())
                    .w_full()
                    .font(tv::body_style())
                    .color(pal.ink_faint)
                    .align(Align::Center)
                    .max_lines(3),
            ),
    };
    let mut stack = col().w_full().h(cover_height).child(cover_box);
    let mut tags = row().absolute(6.0, 6.0).gap(4.0);
    let mut has_tags = false;
    if let Some(year) = card.year.filter(|value| !value.is_empty()) {
        tags = tags.child(card_badge(format!("{key}-year"), year, pal.badge_year, pal));
        has_tags = true;
    }
    if let Some(site) = card.site.filter(|value| !value.is_empty()) {
        tags = tags.child(card_badge(format!("{key}-site"), site, pal.badge_site, pal));
        has_tags = true;
    }
    if has_tags {
        stack = stack.child(tags);
    }
    if let Some(remark) = card.remark.filter(|value| !value.is_empty()) {
        let badge = card_badge(format!("{key}-remark"), remark, pal.badge, pal);
        stack = stack.child(
            col()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .justify_end()
                .items_end()
                .pr(6.0)
                .pb(6.0)
                .child(badge),
        );
    }
    let name = el()
        .w_full()
        .px(8.0)
        .py(6.0)
        .fill(pal.fill_normal)
        .center()
        .child(
            text(card.title.to_owned())
                .w_full()
                .font(tv::card_name_style())
                .color(pal.ink)
                .align(Align::Center)
                .max_lines(1),
        );
    col()
        .key(key)
        .w(card_width)
        .radius(tv::RADIUS_CARD)
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .on_press(theme.press(tap))
        .child(stack)
        .child(name)
}

/// 单张海报卡（简化接口）：`subtitle` 作备注角标；需要年份/站点角标时用 [`vod_card`]。
#[allow(
    clippy::too_many_arguments,
    reason = "卡片需要标题/副题/封面/选中/键/主题/点击队列/动作"
)]
#[must_use]
pub fn poster_card(
    title: &str,
    subtitle: Option<&str>,
    cover: Option<&rune::Image>,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    vod_card(
        PosterCard {
            title,
            remark: subtitle,
            year: None,
            site: None,
            cover,
        },
        selected,
        key,
        theme,
        tap,
    )
}

/// 封面角标：半透明底 + 白字单行（TV `shape_vod_remark/year/site.xml`）。
fn card_badge(key: String, label: &str, fill: Color, pal: tv::Palette) -> El {
    el().key(key)
        .px(6.0)
        .py(2.0)
        .radius(tv::RADIUS_ITEM)
        .fill(fill)
        .child(
            text(label.to_owned())
                .font(tv::badge_style())
                .color(pal.on_badge)
                .max_lines(1),
        )
}

/// 海报网格：把排好序的卡片按 `columns` 列分行（TV 16dp 间距）。
#[must_use]
pub fn poster_grid(cards: Vec<El>, columns: usize) -> El {
    grid_of(cards, columns, tv::PAGE_GAP)
}

/// 通用网格：把 `items` 每行放 `columns` 个；末行的卡片等分拉伸铺满，不留空位末行的项拉伸铺满并整行居中，不补空位。
#[must_use]
pub fn grid_of(items: Vec<El>, columns: usize, gap: f32) -> El {
    let columns = columns.max(1);
    let mut rows = col().w_full().gap(gap);
    let mut r = row().w_full().justify_start().gap(gap);
    let mut count = 0usize;
    for item in items {
        r = r.child(item);
        count += 1;
        if count == columns {
            rows = rows.child(r);
            r = row().w_full().justify_start().gap(gap);
            count = 0;
        }
    }
    // 末行不补空位、不拉伸：列对齐与 TV 海报墙一致（左对齐，卡片宽度固定）。
    if count > 0 {
        rows = rows.child(r);
    }
    rows
}

/// TV 标签（线路、剧集、分类）：4dp 圆角、`black_20/40` 填充、选中态 1.5dp 白描边。
#[must_use]
pub fn tap_chip(label: &str, selected: bool, key: String, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    el().key(key)
        .h(36.0)
        .px(12.0)
        .radius(tv::RADIUS_ITEM)
        .fill(pal.item_fill(selected))
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .center()
        .child(
            text(label.to_owned())
                .font(tv::body_style())
                .color(pal.ink)
                .max_lines(1),
        )
        .on_press(theme.press(tap))
}
