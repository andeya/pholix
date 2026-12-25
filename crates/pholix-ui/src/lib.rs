//! 设计系统、主题、焦点与通用组件；唯一允许依赖 rune-kit 的领域 UI 层。

use std::sync::{Arc, Mutex};

use rune::tok::type_;
use rune::{El, SurfaceFit, TxHandler, col, el, row, text};
use rune_kit::Kit;

pub mod i18n;
pub mod responsive;
pub mod theme;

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
    let k = &theme.kit;
    let class = responsive::current();
    // 内容区限宽并居中：宽屏不拉成长条；手机竖屏贴边只留 16pt 边距。
    let pad = if class.uses_bottom_nav() { 16.0 } else { 24.0 };
    let content = col()
        .key("page-content")
        .w_full()
        .max_w(class.content_max_width())
        .gap(16.0)
        .px(pad)
        .py(pad)
        .child(
            text(title.to_owned())
                .key("page-title")
                .font(type_::TITLE)
                .color(k.c.text_base),
        )
        .child(body);
    let mut root = col().w_full().h_full().fill(k.c.page);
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

/// 菜单行：选中项用强调色背景，普通项透明。
#[must_use]
pub fn menu_row(label: &str, selected: bool, key: String, theme: &Theme) -> El {
    let k = &theme.kit;
    let (fill, color) = if selected {
        (k.c.bg_accent, k.c.submit_fg)
    } else {
        (k.c.bg_base, k.c.text_base)
    };
    col()
        .key(key)
        .w_full()
        .h(44.0)
        .radius(8.0)
        .fill(fill)
        .center()
        .child(text(label.to_owned()).font(type_::BODY).color(color))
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
}

/// 列表项点击产生的动作；`AppState` 在 `poll` 里统一消费。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tap {
    Depot(usize),
    Home(usize),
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

/// 紧凑按钮：一行放得下多个，用于播放控制等需要首屏可见的操作。
#[must_use]
pub fn tap_button(label: &str, key: String, theme: &Theme, tap: Tap) -> El {
    let k = &theme.kit;
    el().key(key)
        .h(36.0)
        .px(16.0)
        .radius(8.0)
        .fill(k.c.bg_accent)
        .center()
        .child(
            text(label.to_owned())
                .font(type_::BODY)
                .color(k.c.submit_fg),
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

/// 带 28×28 图标的可点行（直播频道台标）；图标按比例落在方框内。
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
        (28.0, 28.0),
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
    let k = &theme.kit;
    let (fill, color) = if selected {
        (k.c.bg_accent, k.c.submit_fg)
    } else {
        (k.c.bg_base, k.c.text_base)
    };
    let mut content = row().w_full().h_full().px(8.0).gap(8.0).items_center();
    if let Some(image) = image {
        content = content.child(
            el().key(format!("{key}-cover"))
                .w(size.0)
                .h(size.1)
                .radius(4.0)
                .pixels_fit(image.pixels(), fit),
        );
    }
    content = content.child(text(label.to_owned()).font(type_::BODY).color(color));
    el().key(key)
        .w_full()
        .h(56.0)
        .radius(6.0)
        .fill(fill)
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

/// 设置行（设计系统 `ListRow`）：标签在左、当前值弱化靠右；选中态由 `ListRow` 焦点样式呈现。
///
/// 替代原先把值用四个空格拼进标签的 `"名称    值"` 文本行。
#[must_use]
pub fn setting_row(
    label: &str,
    value: &str,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    let k = &theme.kit;
    let mut row = rune_kit::ListRow::new(label.to_owned())
        .key(key)
        .selected(selected);
    if !value.is_empty() {
        row = row.trailing_accessory(
            text(value.to_owned())
                .font(type_::LABEL)
                .color(k.c.text_muted),
        );
    }
    row.on_press(theme.press(tap)).build(k)
}

/// 分节标题：大标题 + 可选右侧操作（「更多 / 加载下一页」）。
#[must_use]
pub fn section_header(key: &str, title: &str, trailing: Option<El>, theme: &Theme) -> El {
    let k = &theme.kit;
    let mut head = row()
        .w_full()
        .h(32.0)
        .items_center()
        .key(key.to_owned())
        .child(
            text(title.to_owned())
                .font(rune::TextStyle::new(18.0, 600.0))
                .color(k.c.text_base),
        );
    if let Some(trailing) = trailing {
        head = head.child(el().grow(1.0)).child(trailing);
    }
    head
}

/// 单张海报卡的宽度上限：末行卡片拉伸铺满时，超过这个宽度会让 2:3 封面显得过宽。
const CARD_MAX_WIDTH: f32 = 320.0;

/// 单张海报卡（2:3 封面 + 标题 + 副标题）：列表 / 收藏 / 搜索的结果单元。
///
/// 选中态用焦点描边。封面缺失时留一块同尺寸底色块，保持卡片高度一致。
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
    let k = &theme.kit;
    let cover_key = format!("{key}-cover");
    let border = if selected {
        k.c.border_focus
    } else {
        k.c.bg_base
    };
    let mut card = col()
        .key(key)
        .grow(1.0)
        .min_w(0.0)
        .max_w(CARD_MAX_WIDTH)
        .max_w(CARD_MAX_WIDTH)
        .radius(12.0)
        .fill(k.c.bg_base)
        .border(if selected { 2.0 } else { 0.0 }, border)
        .px(8.0)
        .py(8.0)
        .gap(6.0);
    let art = match cover {
        Some(image) => el()
            .key(cover_key)
            .w_full()
            .h(200.0)
            .radius(8.0)
            .pixels_fit(image.pixels(), SurfaceFit::Fill),
        None => el().w_full().h(200.0).radius(8.0).fill(k.c.layer_02),
    };
    card = card.child(art);
    card = card.child(
        text(title.to_owned())
            .font(type_::LABEL)
            .color(k.c.text_base),
    );
    if let Some(subtitle) = subtitle.filter(|s| !s.is_empty()) {
        card = card.child(
            text(subtitle.to_owned())
                .font(type_::LABEL)
                .color(k.c.text_muted),
        );
    }
    card.on_press(theme.press(tap))
}

/// 海报网格：把排好序的卡片按 `columns` 列分行。
#[must_use]
pub fn poster_grid(cards: Vec<El>, columns: usize) -> El {
    grid_of(cards, columns, 12.0)
}

/// 通用网格：把 `items` 每行放 `columns` 个；末行的卡片等分拉伸铺满，不留空位末行的项拉伸铺满并整行居中，不补空位。
#[must_use]
pub fn grid_of(items: Vec<El>, columns: usize, gap: f32) -> El {
    let columns = columns.max(1);
    let mut rows = col().w_full().gap(gap);
    let mut r = row().w_full().justify_center().gap(gap);
    let mut count = 0usize;
    for item in items {
        r = r.child(item);
        count += 1;
        if count == columns {
            rows = rows.child(r);
            r = row().w_full().justify_center().gap(gap);
            count = 0;
        }
    }
    // 末行不补空位：剩下的卡片按等分拉伸，避免稀疏时右侧留大片空白；
    // 列对齐由固定列数决定，单行内容不足一整行时优先铺满。
    if count > 0 {
        rows = rows.child(r);
    }
    rows
}

/// 胶囊按钮/标签（线路、剧集、菜单项）：选中态用强调色填充。
#[must_use]
pub fn tap_chip(label: &str, selected: bool, key: String, theme: &Theme, tap: Tap) -> El {
    let k = &theme.kit;
    el().key(key)
        .h(34.0)
        .px(14.0)
        .radius(17.0)
        .fill(if selected { k.c.bg_accent } else { k.c.bg_base })
        .center()
        .child(
            text(label.to_owned())
                .font(type_::LABEL)
                .color(if selected {
                    k.c.submit_fg
                } else {
                    k.c.text_base
                }),
        )
        .on_press(theme.press(tap))
}
