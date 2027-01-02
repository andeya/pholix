//! 通用 Rune 播放器组件：底部控制坞、顶栏、手势 HUD 与舞台浮层。
//!
//! 整套组件只画界面、不持有播放器与业务状态：宿主把一帧数据包成 props 传入，实现
//! [`PlayerHost`] 收接 [`PlayerAction`]，任何 Rune 应用都能用同一套布局与交互做播放页。
//!
//! | 组件 | 入口 | 作用 |
//! |---|---|---|
//! | 底部控制坞 | [`chrome`] + [`PlayerChrome`] | 进度条、时间、主控、快捷开关与全屏/旋转 |
//! | 顶栏 | [`topbar`] + [`PlayerTopBar`] | 顶部渐变遮罩、返回、标题/副标题、投屏/信息/收藏/旋转/锁屏；锁定时只留解锁按钮 |
//! | 手势 HUD | [`hud`] + [`PlayerHud`] | 中央提示卡：轻提示、快进/快退目标、长按倍速、亮度/音量等级条 |
//! | 舞台浮层 | [`center_play`] / [`buffering`] | 暂停时中央播放键、缓冲 spinner + 文案 |
//! | 片头片尾标记 | [`PlayerSkipMarks`] + [`PlayerChrome::skip_marks`] | 进度条左右两端的小旗标按钮：点按记片头/片尾，长按开自定义时长浮层 |
//! | 弹幕层 | [`danmaku`] + [`PlayerDanmaku`] | 顶部/底部固定弹幕居中、滚动弹幕按预计算轨道横穿画面；字号/不透明度/边线可调 |
//! | 字幕层 | [`subtitle`] + [`PlayerSubtitle`] | 贴舞台下缘居中的字幕文字：字号/颜色/底条/描边阴影可调 |
//! | 错误面板 | [`error_panel`] + [`PlayerError`] | 错误/自动换源说明 + 重试 / 切换线路 / 返回按钮；换源中只留进度圈与返回 |
//! | 无画面提示 | [`no_picture`] + [`PlayerNoPicture`] | 无法显示视频画面时的居中标题/说明与可选缓冲进度 |
//! | 播放信息浮层 | [`info_sheet`] + [`PlayerInfoSheet`] | 底部滑入的标题栏 + 标签/值行列表 + 关闭按钮 |
//!
//! # 控制坞两种布局
//!
//! - `compact = false`（桌面 / 电视 / 宽屏）：单行底栏——进度条在上，下面依次是
//!   上一集 / 快退 / 播放 / 快进 / 下一集、时间、静音（悬停展开音量滑块）、倍速、字幕、
//!   弹幕、选集、线路、设置、全屏。
//! - `compact = true`（手机竖屏）：进度条独占一行；时间行左侧是时间，右侧是旋转与全屏
//!   两个图标按钮；主控行两侧是快退/快进 10 秒（直播为上一台/下一台），右侧只留字幕 /
//!   弹幕 / 选集 / 设置。
//!
//! 顶栏与手势 HUD 在两种布局下共用：手机顶栏隐藏信息与旋转按钮（信息保留在直播、旋转
//! 在底栏时间行），收藏星标只在宿主给了可收藏对象时出现。
//!
//! # 视觉约定
//!
//! 颜色全部取自 [`Theme::tv`] 的调色板（主操作实心主色圆，次控白色线性图标）；图标来自
//! [`crate::icons`] 的 24pt 网格矢量图标；按钮在悬停、按下时都有视觉反馈，均带无障碍
//! 角色与文案。
//!
//! # 示例
//!
//! ```no_run
//! use pholix_ui::player::{
//!     self, PlayerAction, PlayerCenterPlay, PlayerChrome, PlayerDanmaku, PlayerDanmakuItem,
//!     PlayerDanmakuStyle, PlayerError, PlayerErrorLabels, PlayerHost, PlayerHud, PlayerHudKind,
//!     PlayerInfoRow, PlayerInfoSheet, PlayerLabels, PlayerNoPicture, PlayerNoPictureLabels,
//!     PlayerSkipMarkLabels, PlayerSkipMarks, PlayerSubtitle, PlayerTopBar, PlayerTopBarLabels,
//! };
//! use pholix_ui::{Taps, Theme};
//! use rune::{Cx, Drag, El, Tx, col};
//!
//! struct Host;
//!
//! impl PlayerHost for Host {
//!     fn player_action(&mut self, action: PlayerAction, tx: &mut Tx) {
//!         // 把动作转发给自己的状态机，或换回自己的事件队列。
//!         let _ = (action, tx);
//!     }
//!     fn player_scrub_drag(&mut self, drag: &mut Drag, tx: &mut Tx) {
//!         let _ = (drag, tx);
//!     }
//!     fn player_volume_drag(&mut self, drag: &mut Drag, tx: &mut Tx) {
//!         let _ = (drag, tx);
//!     }
//! }
//!
//! fn view(host: &Host, _cx: &mut Cx<Host>) -> El {
//!     let _ = host;
//!     let taps = Taps::new();
//!     let theme = Theme::new(true, &taps);
//!     let labels = PlayerLabels {
//!         play: "播放", pause: "暂停", resume: "继续",
//!         prev: "上一集", next: "下一集", rewind: "快退 10 秒", forward: "快进 10 秒",
//!         mute: "静音", unmute: "取消静音", scrub: "进度", volume: "音量",
//!         subtitle: "字幕", danmaku: "弹幕", episodes: "选集", lines: "线路",
//!         more: "设置", less: "收起", fullscreen: "全屏", exit_fullscreen: "退出全屏",
//!         rotate: "旋转",
//!     };
//!     let mark_labels = PlayerSkipMarkLabels { opening: "设为片头", ending: "设为片尾" };
//!     let marks = PlayerSkipMarks {
//!         opening_active: false, ending_active: false,
//!         labels: &mark_labels,
//!     };
//!     let props = PlayerChrome {
//!         position: 12.0, duration: Some(120.0), buffered: Some(72.0), scrub_preview: None,
//!         scrub_hint: None,
//!         scrub_line: "00:12 / 02:00", playing: true, live: false, muted: false,
//!         volume: 0.8, volume_open: false, rate: 1.0, rate_label: "1x",
//!         subtitle_on: false, danmaku_on: false, has_episodes: true, has_lines: false,
//!         has_prev: false, has_next: true, fullscreen: false, more_open: false,
//!         skip_marks: Some(&marks),
//!         chapters: &[],
//!         compact: true, labels: &labels,
//!     };
//!     let top_labels = PlayerTopBarLabels {
//!         back: "返回", cast: "投屏", info: "播放信息",
//!         favorite_on: "已收藏", favorite_off: "收藏",
//!         rotate: "旋转", lock: "锁定", unlock: "解锁",
//!     };
//!     let top = PlayerTopBar {
//!         title: "示例影片", meta: "第 1 集 · 示例站点",
//!         compact: true, live: false, favorite: Some(false),
//!         pip: Some("PiP"), cast: Some("Cast"), locked: false,
//!         leading_inset: 0.0, trailing_inset: 0.0,
//!         labels: &top_labels,
//!     };
//!     let hud = PlayerHud {
//!         kind: PlayerHudKind::Seek,
//!         text: "快进 15 秒 · 01:30 / 02:00",
//!         level: None,
//!     };
//!     let items = [PlayerDanmakuItem {
//!         time: 0.0, mode: 1, size: 24.0, color: 0xff_ffff, text: "前排",
//!     }];
//!     let lanes = player::danmaku::lane_plan(&items, 8.0);
//!     let danmaku_style = PlayerDanmakuStyle {
//!         scale: 100, alpha: 100, seconds: 8.0,
//!         show_scroll: true, show_top: true, show_bottom: true,
//!         edge: 1, bold: false, family: None,
//!     };
//!     let danmaku = PlayerDanmaku {
//!         items: &items, lanes: &lanes, now: 2.0, stage_height: 600.0,
//!         style: &danmaku_style,
//!     };
//!     let subtitle = PlayerSubtitle {
//!         text: "示例字幕", size: 100, family: None,
//!         color: 0, background: false, edge: 1, bottom: 44.0,
//!     };
//!     let error_labels = PlayerErrorLabels {
//!         retry: "重试", switch_source: "切换线路", back: "返回",
//!     };
//!     let error = PlayerError {
//!         message: "播放失败", switching: false, can_switch_source: true,
//!         labels: &error_labels,
//!     };
//!     let notice_labels = PlayerNoPictureLabels {
//!         title: "无法显示画面", body: "当前仅支持音频播放", buffering: "缓冲中",
//!     };
//!     let notice = PlayerNoPicture {
//!         buffering: false, labels: &notice_labels,
//!     };
//!     let info_rows = [PlayerInfoRow {
//!         id: "title", label: "片名", value: "示例影片",
//!     }];
//!     let info = PlayerInfoSheet {
//!         title: "播放信息", close: "关闭", rows: &info_rows,
//!     };
//!     col()
//!         .key("player")
//!         .child(player::info_sheet::<Host>(&info, &theme))
//!         .child(player::no_picture(&notice, &theme))
//!         .child(player::error_panel::<Host>(&error, &theme))
//!         .child(player::subtitle(&subtitle))
//!         .child(player::danmaku(&danmaku))
//!         .child(player::topbar::<Host>(&top, &theme))
//!         .child(player::hud(&hud))
//!         .child(player::center_play::<Host>(&PlayerCenterPlay { label: "播放" }))
//!         .child(player::chrome::<Host>(&props, &theme))
//! }
//! ```

use rune::shape::{LineCap, Path, Shape};
use rune::{Color, Drag, El, TextStyle, Tx, canvas, col, el, row, text};

use crate::Theme;
use crate::icons;
use crate::tv::{self, PAGE_PAD, PAGE_PAD_COMPACT};

pub mod danmaku;
mod error;
mod hud;
mod info_sheet;
mod marks;
mod no_picture;
pub mod subtitle;
mod topbar;

pub use danmaku::{PlayerDanmaku, PlayerDanmakuItem, PlayerDanmakuStyle, danmaku};
pub use error::{PlayerError, PlayerErrorLabels, error_panel};
pub use hud::{
    PlayerBuffering, PlayerCenterPlay, PlayerHud, PlayerHudKind, buffering, center_play, hud,
};
pub use info_sheet::{PlayerInfoRow, PlayerInfoSheet, info_sheet};
pub use marks::{PlayerSkipMarkLabels, PlayerSkipMarks};
pub use no_picture::{PlayerNoPicture, PlayerNoPictureLabels, no_picture};
pub use subtitle::{PlayerSubtitle, subtitle};
pub use topbar::{PlayerTopBar, PlayerTopBarLabels, topbar};

/// 控制条发出的用户动作；宿主把它映射成自己的事件或直接改状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlayerAction {
    /// 播放 / 暂停。
    Toggle,
    /// 上一集（直播为上一台）。
    Prev,
    /// 下一集（直播为下一台）。
    Next,
    /// 相对当前进度快退/快进（秒，负数后退）。
    SeekBy(i32),
    /// 无障碍或点击轨道直接跳转（秒）。
    SeekTo(f64),
    /// 无障碍步进：一次总时长的 1/20。
    Step(i32),
    /// 切换静音。
    ToggleMute,
    /// 循环倍速档位。
    ToggleRate,
    /// 切换字幕开关。
    ToggleSubtitle,
    /// 切换弹幕开关。
    ToggleDanmaku,
    /// 打开选集浮层。
    OpenEpisodes,
    /// 打开线路浮层。
    OpenLines,
    /// 展开/收起「更多设置」面板。
    ToggleMore,
    /// 鼠标进入/离开音量区：桌面端原地展开或收起音量滑块。
    VolumeHover(bool),
    /// 进入（`true`）或退出（`false`）全屏。
    SetFullscreen(bool),
    /// 旋转画面/屏幕方向。
    Rotate,
    /// 返回：离开播放页或先收起最上层浮层，由宿主的返回栈决定。
    Back,
    /// 打开投屏面板。
    Cast,
    /// 进入/退出画中画。
    Pip,
    /// 打开播放信息浮层。
    Info,
    /// 切换收藏（顶栏星标）。
    Favorite,
    /// 锁定 / 解锁播放页控件。
    Lock,
    /// 片头标记：把当前进度设为片头。
    MarkOpening,
    /// 片尾标记：把当前进度设为片尾。
    MarkEnding,
    /// 打开片头/片尾自定义时长浮层（长按标记按钮）。
    OpenSkipSheet,
    /// 错误面板重试当前播放地址。
    Retry,
    /// 错误面板切换到下一条线路或搜索其他源。
    SwitchSource,
}

/// 宿主状态实现的动作接收器；组件不依赖宿主的具体状态类型。
pub trait PlayerHost: 'static {
    fn player_action(&mut self, action: PlayerAction, tx: &mut Tx);
    /// 进度条拖动：横向位置换算进度由宿主完成。
    fn player_scrub_drag(&mut self, drag: &mut Drag, tx: &mut Tx);
    /// 音量滑块拖动：横向位置换算音量由宿主完成。
    fn player_volume_drag(&mut self, drag: &mut Drag, tx: &mut Tx);
}

/// 控制条文案；由宿主按当前语言传入，组件本身不读 i18n 目录。
pub struct PlayerLabels<'a> {
    pub play: &'a str,
    pub pause: &'a str,
    pub resume: &'a str,
    pub prev: &'a str,
    pub next: &'a str,
    pub rewind: &'a str,
    pub forward: &'a str,
    pub mute: &'a str,
    pub unmute: &'a str,
    pub scrub: &'a str,
    pub volume: &'a str,
    pub subtitle: &'a str,
    pub danmaku: &'a str,
    pub episodes: &'a str,
    pub lines: &'a str,
    pub more: &'a str,
    pub less: &'a str,
    pub fullscreen: &'a str,
    pub exit_fullscreen: &'a str,
    pub rotate: &'a str,
}

/// 控制条一帧的输入数据。
pub struct PlayerChrome<'a> {
    /// 当前显示位置（秒）；拖动预览时宿主传预览位置。
    pub position: f64,
    /// 总时长（秒）；直播或未知为 `None`。
    pub duration: Option<f64>,
    /// 已加载/已缓冲到的位置（秒）；播放器没给缓冲进度时为 `None`，进度条上不画灰段。
    pub buffered: Option<f64>,
    /// 拖动预览位置；`Some` 时进度条加粗、圆点放大并亮起光晕。
    pub scrub_preview: Option<f64>,
    /// 拖动预览时悬在进度条上方的小字提示（如「快进 15 秒 · 01:30 / 02:00」）。
    pub scrub_hint: Option<&'a str>,
    /// 无障碍进度描述（如「00:12 / 01:23」）。
    pub scrub_line: &'a str,
    pub playing: bool,
    pub live: bool,
    pub muted: bool,
    /// 当前音量（0..1）；静音时宿主传 0。
    pub volume: f32,
    /// 桌面端音量滑块是否展开（悬停音量区时展开）。
    pub volume_open: bool,
    pub rate: f32,
    pub rate_label: &'a str,
    pub subtitle_on: bool,
    pub danmaku_on: bool,
    pub has_episodes: bool,
    pub has_lines: bool,
    /// 是否有上一集（或上一台）；没有时上一集按钮置灰不可点。
    pub has_prev: bool,
    /// 是否有下一集（或下一台）；没有时下一集按钮置灰不可点。
    pub has_next: bool,
    /// 当前是否全屏，决定全屏按钮文案与动作方向。
    pub fullscreen: bool,
    pub more_open: bool,
    /// 进度条两端的片头/片尾标记；`None` 时两端不画（直播或更多设置展开时）。
    pub skip_marks: Option<&'a PlayerSkipMarks<'a>>,
    /// 内嵌章节的起点（秒），在轨道上画成短竖刻度；首章（0 秒）不画。
    pub chapters: &'a [f64],
    pub compact: bool,
    pub labels: &'a PlayerLabels<'a>,
}

/// `mm:ss`；满 1 小时用 `h:mm:ss`（与播放页 HUD 的时间口径一致）。
fn clock(seconds: f64) -> String {
    let total = if seconds.is_finite() && seconds > 0.0 {
        seconds as u64
    } else {
        0
    };
    let (hours, minutes, secs) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

pub(super) fn press<S: PlayerHost>(action: PlayerAction) -> impl Fn(&mut S, &mut Tx) + 'static {
    move |state: &mut S, tx: &mut Tx| state.player_action(action, tx)
}

/// 玻璃胶囊按钮：44pt 触摸高度、`BLACK.alpha(0.54)` 底 + 36% 白描边、14pt/600 白字。
pub(super) fn glass_button<S: PlayerHost>(label: &str, key: &str, action: PlayerAction) -> El {
    el().key(key.to_owned())
        .h(44.0)
        .px(16.0)
        .radius(22.0)
        .fill(Color::BLACK.alpha(0.54))
        .hover(Color::WHITE.alpha(0.14))
        .press(Color::WHITE.alpha(0.22))
        .press_scale(crate::tv::PRESS_SCALE_SOFT)
        .border(1.0, Color::WHITE.alpha(tv::OVERLAY_STROKE_ALPHA))
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            text(label.to_owned())
                .font(TextStyle::new(14.0, 600.0))
                .color(Color::WHITE)
                .max_lines(1),
        )
        .on_press(press::<S>(action))
}

/// 圆形玻璃图标按钮：40pt 视觉圆（透明热区补到 44pt），用于浮层关闭等单个图标动作。
pub(super) fn glass_icon_button<S: PlayerHost>(
    label: &str,
    icon: El,
    key: &str,
    action: PlayerAction,
) -> El {
    el().key(key.to_owned())
        .w(40.0)
        .h(40.0)
        .radius(20.0)
        .hit_slop(tv::touch_slop(40.0))
        .fill(Color::BLACK.alpha(0.54))
        .hover(Color::WHITE.alpha(0.14))
        .press(Color::WHITE.alpha(0.22))
        .press_scale(crate::tv::PRESS_SCALE_ICON)
        .border(1.0, Color::WHITE.alpha(tv::OVERLAY_STROKE_ALPHA))
        .center()
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .child(icon)
        .on_press(press::<S>(action))
}

/// 底栏次控图标画布尺寸（24pt 网格）；按钮热区仍为 40pt。
const ICON_BOX: f32 = 24.0;

/// 上一集/下一集图标：圆角竖条 + 指向对应的圆角三角，贴合底栏的圆润气质。
fn skip_icon(back: bool, color: Color) -> El {
    let mut shape = Shape::new().view_box(ICON_BOX, ICON_BOX);
    let bar = if back {
        [5.8, 5.6, 2.4, 12.8]
    } else {
        [15.8, 5.6, 2.4, 12.8]
    };
    shape = shape.rounded_rect(bar, 1.2, color);
    let triangle = if back {
        "M9.6 10.8 Q8.3 12 9.6 13.2 L16.4 18.6 Q17.8 19.6 17.8 17.9 V6.1 Q17.8 4.4 16.4 5.4 Z"
    } else {
        "M14.4 10.8 Q15.7 12 14.4 13.2 L7.6 18.6 Q6.2 19.6 6.2 17.9 V6.1 Q6.2 4.4 7.6 5.4 Z"
    };
    shape = shape.fill_svg(triangle, color);
    canvas(shape).w(ICON_BOX).h(ICON_BOX).a11y_hidden()
}

/// 快退/快进 10 秒图标：顶部开口的环形箭头 + 中央「10」；比字体箭头更利落、
/// 一眼能和上一集/下一集区分开。
fn seek_icon(forward: bool, color: Color) -> El {
    let center = [12.0, 12.6];
    let radius = 7.5_f32;
    let gap = 0.62_f32;
    let up = std::f32::consts::FRAC_PI_2 * 3.0;
    let (start, end, tangent) = if forward {
        let start = up + gap - std::f32::consts::TAU;
        (start, up - gap, [-start.sin(), start.cos()])
    } else {
        let start = up - gap;
        (
            start,
            up + gap - std::f32::consts::TAU,
            [start.sin(), -start.cos()],
        )
    };
    let arc = Path::arc(center, radius, start, end);
    let mut shape =
        Shape::new()
            .view_box(ICON_BOX, ICON_BOX)
            .stroke_path(&arc, 1.9, LineCap::Round, color);
    let base = [
        center[0] + radius * start.cos(),
        center[1] + radius * start.sin(),
    ];
    let tip = [base[0] + tangent[0] * 4.2, base[1] + tangent[1] * 4.2];
    let back = [base[0] - tangent[0] * 0.9, base[1] - tangent[1] * 0.9];
    let normal = [-tangent[1] * 2.9, tangent[0] * 2.9];
    shape = shape.fill(
        vec![
            tip,
            [back[0] + normal[0], back[1] + normal[1]],
            [back[0] - normal[0], back[1] - normal[1]],
        ],
        color,
    );
    el().w(ICON_BOX)
        .h(ICON_BOX)
        .child(canvas(shape).w(ICON_BOX).h(ICON_BOX).a11y_hidden())
        .child(
            col().absolute(0.0, 0.0).w_full().h_full().center().child(
                text("10".to_owned())
                    .font(TextStyle::new(8.2, 800.0))
                    .color(color),
            ),
        )
}

/// 主播放键图标：圆角三角（播放）或双圆角竖条（暂停），与矢量次控同一笔触。
fn play_pause_icon(playing: bool, color: Color) -> El {
    let shape = if playing {
        Shape::new()
            .view_box(ICON_BOX, ICON_BOX)
            .rounded_rect([6.4, 5.0, 4.2, 14.0], 2.1, color)
            .rounded_rect([13.4, 5.0, 4.2, 14.0], 2.1, color)
    } else {
        Shape::new().view_box(ICON_BOX, ICON_BOX).fill_svg(
            "M7.6 6.9 Q7.6 5.4 8.9 6.2 L16.5 11.4 Q18.1 12 16.5 12.6 L8.9 17.8 Q7.6 18.6 7.6 17.1 Z",
            color,
        )
    };
    canvas(shape).w(ICON_BOX).h(ICON_BOX).a11y_hidden()
}

/// 底栏图标按钮：40pt 圆形视觉盒（透明热区补到 44pt），无常态底色，悬停出现半透明圆底。
///
/// `enabled=false` 时图标变灰且不挂点击处理（无上一集/下一集）。
fn icon_button<S: PlayerHost>(
    label: &str,
    icon: El,
    key: &str,
    action: PlayerAction,
    enabled: bool,
) -> El {
    let mut button = el()
        .key(key.to_owned())
        .w(40.0)
        .h(40.0)
        .radius(crate::tv::RADIUS_PILL)
        .hit_slop(crate::tv::touch_slop(40.0))
        .fill(Color::TRANSPARENT)
        .disabled(!enabled)
        .center()
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .help_above()
        .child(icon);
    if enabled {
        button = button
            .hover(Color::WHITE.alpha(0.16))
            .press(Color::WHITE.alpha(0.26))
            .press_scale(crate::tv::PRESS_SCALE_ICON)
            .on_press(press::<S>(action));
    }
    button
}

/// 次控图标颜色：可用为接近纯白，禁用时压暗到 0.28。
fn icon_tint(enabled: bool) -> Color {
    Color::WHITE.alpha(if enabled { 0.94 } else { 0.28 })
}

/// 弹幕开关图标：行业惯例的「弹」字标记。
fn danmaku_icon(color: Color) -> El {
    // 「弹」是图标字形：对辅助技术隐藏，由按钮 label「弹幕」统一命名。
    el().w(ICON_BOX).h(ICON_BOX).center().child(
        text("弹".to_owned())
            .font(TextStyle::new(16.0, 700.0))
            .color(color)
            .a11y_hidden()
            .max_lines(1),
    )
}

/// 主播放键：底栏唯一实心圆，桌面 56pt、手机 48pt。
fn primary_button<S: PlayerHost>(
    label: &str,
    playing: bool,
    key: &str,
    action: PlayerAction,
    compact: bool,
    theme: &Theme,
) -> El {
    let pal = theme.tv();
    let size = if compact { 48.0 } else { 56.0 };
    el().key(key.to_owned())
        .w(size)
        .h(size)
        .radius(size / 2.0)
        .fill(pal.primary)
        .hover(Color::WHITE.alpha(0.14))
        .press(Color::BLACK.alpha(0.12))
        .hover_brightness(1.05)
        .press_scale(crate::tv::PRESS_SCALE_ICON)
        .shadow(
            crate::tv::SHADOW_POPOVER.0,
            crate::tv::SHADOW_POPOVER.1,
            pal.primary.alpha(0.24),
        )
        .center()
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .help_above()
        .child(play_pause_icon(playing, pal.on_primary))
        .on_press(press::<S>(action))
}

/// 倍速等必须显示数值的文字按钮：无常态底色，激活态用主色加粗。
fn text_button<S: PlayerHost>(
    label: &str,
    key: &str,
    action: PlayerAction,
    active: bool,
    compact: bool,
    theme: &Theme,
) -> El {
    let pal = theme.tv();
    el().key(key.to_owned())
        .h(36.0)
        .px(if compact { 10.0 } else { 12.0 })
        .radius(crate::tv::RADIUS_PILL)
        .hit_slop(crate::tv::touch_slop(36.0))
        .fill(Color::TRANSPARENT)
        .hover(Color::WHITE.alpha(0.14))
        .press(Color::WHITE.alpha(0.22))
        .press_scale(crate::tv::PRESS_SCALE_SOFT)
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            text(label.to_owned())
                .font(TextStyle::new(
                    if compact { 13.0 } else { 13.5 },
                    if active { 700.0 } else { 500.0 },
                ))
                .color(if active {
                    pal.primary
                } else {
                    Color::WHITE.alpha(0.84)
                })
                .max_lines(1),
        )
        .on_press(press::<S>(action))
}

fn scrub<S: PlayerHost>(props: &PlayerChrome<'_>, theme: &Theme) -> El {
    let pal = theme.tv();
    let position = props.position;
    let duration = props.duration;
    let progress = duration
        .filter(|duration| *duration > 0.0)
        .map_or(0.0, |duration| (position / duration).clamp(0.0, 1.0)) as f32;
    let buffered = props
        .buffered
        .zip(duration.filter(|duration| *duration > 0.0))
        .map_or(0.0, |(buffered, duration)| {
            (buffered / duration).clamp(0.0, 1.0) as f32
        });
    let active = props.scrub_preview.is_some();
    let track_h = if active { 5.0 } else { 3.0 };
    let knob = if active { 12.0 } else { 10.0 };
    // 缓冲段（灰）铺在轨道上、主色进度下面：绝对定位不占行布局，宽度按轨道比例；
    // 播放器不给缓冲进度时整段不渲染，轨道保持原样。
    let mut track = row()
        .key("player-scrub-track")
        .w_full()
        .h(track_h)
        .radius(track_h / 2.0)
        .fill(Color::WHITE.alpha(0.20))
        .items_center();
    // 章节刻度：每个章节起点一道细竖线。Rune 的 absolute 只接 pt，分数位置用
    // "w_frac(起点/总长) 的透明占位 + justify_end 把刻度顶到占位末尾"表达——与下面放 knob 的
    // 手法相同；刻度画在缓冲段之上、进度段之下，已播放和未播放的章节都能看见。
    if let Some(duration) = duration.filter(|duration| *duration > 0.0) {
        for (index, start) in props.chapters.iter().enumerate() {
            let Some(fraction) = chapter_fraction(*start, duration) else {
                continue;
            };
            track = track.child(
                row()
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .items_center()
                    .child(el().w_frac(fraction).h_full())
                    .child(
                        el().key(format!("player-chapter-{index}"))
                            .w(2.0)
                            .h(track_h.max(5.0))
                            .radius(1.0)
                            .fill(Color::WHITE.alpha(0.55)),
                    ),
            );
        }
    }
    if buffered > 0.0 {
        track = track.child(
            el().key("player-scrub-buffered")
                .absolute(0.0, 0.0)
                .w_frac(buffered)
                .h_full()
                .radius(track_h / 2.0)
                .fill(Color::WHITE.alpha(0.40)),
        );
    }
    // 拖动预览时圆点放大并亮起主色光晕：光晕先画在下层，白色圆点盖在上面。
    let mut knob_el = el().key("player-scrub-knob").w(knob).h(knob).center();
    if active {
        let halo = knob * 2.2;
        knob_el = knob_el.child(
            el().key("player-scrub-knob-halo")
                .absolute(-(halo - knob) / 2.0, -(halo - knob) / 2.0)
                .w(halo)
                .h(halo)
                .radius(halo / 2.0)
                .fill(pal.primary.alpha(0.38)),
        );
    }
    knob_el = knob_el.child(
        el().key("player-scrub-knob-dot")
            .w(knob)
            .h(knob)
            .radius(knob / 2.0)
            .fill(Color::WHITE),
    );
    let track = track.child(
        row()
            .key("player-scrub-fill")
            .h_full()
            .w_frac(progress)
            .min_w(knob)
            .radius(track_h / 2.0)
            .fill(pal.primary)
            .justify_end()
            .items_center()
            .child(knob_el),
    );
    let mut hit = el()
        .key("player-scrub-hit")
        .w_full()
        .h(28.0)
        .center_y()
        .child(track);
    if let Some(hint) = props.scrub_hint {
        // 绝对定位的小字药丸浮在进度条正上方：不占底栏高度，松手即消失。
        hit = hit.child(
            el().key("player-scrub-hint")
                .absolute(0.0, -26.0)
                .w_full()
                .justify_center()
                .child(
                    el().px(10.0)
                        .py(3.0)
                        .radius(11.0)
                        .fill(Color::BLACK.alpha(0.72))
                        .child(
                            text(hint.to_owned())
                                .key("player-scrub-hint-text")
                                .font(TextStyle::new(12.0, 600.0))
                                .color(Color::WHITE)
                                .max_lines(1),
                        ),
                ),
        );
    }
    col()
        .key("player-scrub")
        .w_full()
        .hit_slop_xy(0.0, tv::touch_slop(28.0))
        .role("slider")
        .label(props.labels.scrub.to_owned())
        .range_value(position, 0.0, duration.unwrap_or(0.0).max(1e-6))
        .range_step(duration.map_or(1.0, |duration| (duration / 20.0).clamp(0.1, 5.0)))
        .a11y_value(props.scrub_line.to_owned())
        .on_step(|state: &mut S, steps: i32, tx: &mut Tx| {
            state.player_action(PlayerAction::Step(steps), tx);
        })
        .on_set_value(|state: &mut S, value: f64, tx: &mut Tx| {
            state.player_action(PlayerAction::SeekTo(value), tx);
        })
        .on_drag(|state: &mut S, drag: &mut Drag, tx: &mut Tx| {
            state.player_scrub_drag(drag, tx);
        })
        // 视觉轨道很细，但整条可拖热区放大到 28pt，桌面鼠标与手机触摸都够好点。
        .child(hit)
}

/// 章节起点在轨道上的位置（0..=1）；首章（起点 0）与越界起点不画。
fn chapter_fraction(start: f64, duration: f64) -> Option<f32> {
    if !start.is_finite() || start <= 0.0 || start >= duration {
        return None;
    }
    Some((start / duration) as f32)
}

/// 音量滑块：只在桌面端悬停音量区时原地展开，不常驻底栏。
fn volume_slider<S: PlayerHost>(props: &PlayerChrome<'_>) -> El {
    let volume = props.volume.clamp(0.0, 1.0);
    el().key("player-volume")
        .w(72.0)
        .h(24.0)
        .hit_slop(tv::touch_slop(24.0))
        .center_y()
        .focusable(true)
        .role("slider")
        .label(props.labels.volume.to_owned())
        .range_value(f64::from(volume), 0.0, 1.0)
        .range_step(0.05)
        .on_drag(|state: &mut S, drag: &mut Drag, tx: &mut Tx| {
            state.player_volume_drag(drag, tx);
        })
        .child(
            row()
                .key("player-volume-track")
                .w_full()
                .h(4.0)
                .radius(2.0)
                .fill(Color::WHITE.alpha(0.28))
                .items_center()
                .child(
                    row()
                        .key("player-volume-fill")
                        .h_full()
                        .w_frac(volume)
                        .min_w(8.0)
                        .radius(2.0)
                        .fill(Color::WHITE)
                        .justify_end()
                        .items_center()
                        .child(
                            el().key("player-volume-knob")
                                .w(12.0)
                                .h(12.0)
                                .radius(6.0)
                                .fill(Color::WHITE),
                        ),
                ),
        )
}

fn time_row(props: &PlayerChrome<'_>) -> El {
    let time = row()
        .key("player-time-row")
        .items_center()
        .gap(8.0)
        .center_y();
    if props.live {
        return time.child(
            text(format!("LIVE  {}", clock(props.position)))
                .key("player-scrub-text")
                .font(tv::label_style())
                .color(Color::WHITE.alpha(0.86)),
        );
    }
    let total = props.duration.map_or_else(|| "--:--".to_owned(), clock);
    time.child(
        text(clock(props.position))
            .key("player-scrub-text")
            .font(TextStyle::new(12.5, 600.0))
            .color(Color::WHITE.alpha(0.92)),
    )
    .child(
        text("/")
            .font(TextStyle::new(12.5, 500.0))
            .color(Color::WHITE.alpha(0.74)),
    )
    .child(
        text(total)
            .key("player-time-total")
            .font(TextStyle::new(12.5, 500.0))
            .color(Color::WHITE.alpha(0.80)),
    )
}

/// 渲染播放器底部控制条：全宽渐变工具条，与舞台同背景相连。
///
/// 桌面一行：进度条 → 主控（上一集/快退/播放/快进/下一集）+ 时间 → 右侧快捷开关；
/// 手机：时间单独一行左对齐，主控两侧是快退/快进 10 秒（直播为上一台/下一台），
/// 快捷开关只留字幕/弹幕/选集/设置。
pub fn chrome<S: PlayerHost>(props: &PlayerChrome<'_>, theme: &Theme) -> El {
    let compact = props.compact;
    let pad = if compact { PAGE_PAD_COMPACT } else { PAGE_PAD };
    let toggle_label = if props.playing {
        props.labels.pause
    } else if props.position <= 0.0 {
        props.labels.play
    } else {
        props.labels.resume
    };
    let seek_tint = icon_tint(true);
    let mut controls = row().key("player-controls").gap(4.0).items_center();
    // 手机点播：主控两侧是快退/快进 10 秒（与主流手机播放器一致）；直播没有可拖进度，
    // 两侧保留上一台/下一台。桌面与电视保留完整五键：上一集/快退/播放/快进/下一集。
    if compact && !props.live {
        controls = controls.child(icon_button::<S>(
            props.labels.rewind,
            seek_icon(false, seek_tint),
            "player-rewind",
            PlayerAction::SeekBy(-10),
            true,
        ));
    } else {
        controls = controls.child(icon_button::<S>(
            props.labels.prev,
            skip_icon(true, icon_tint(props.has_prev)),
            "player-prev",
            PlayerAction::Prev,
            props.has_prev,
        ));
        if !compact {
            controls = controls.child(icon_button::<S>(
                props.labels.rewind,
                seek_icon(false, seek_tint),
                "player-rewind",
                PlayerAction::SeekBy(-10),
                true,
            ));
        }
    }
    controls = controls.child(primary_button::<S>(
        toggle_label,
        props.playing,
        "player-toggle",
        PlayerAction::Toggle,
        compact,
        theme,
    ));
    if compact && !props.live {
        controls = controls.child(icon_button::<S>(
            props.labels.forward,
            seek_icon(true, seek_tint),
            "player-forward",
            PlayerAction::SeekBy(10),
            true,
        ));
    } else {
        if !compact {
            controls = controls.child(icon_button::<S>(
                props.labels.forward,
                seek_icon(true, seek_tint),
                "player-forward",
                PlayerAction::SeekBy(10),
                true,
            ));
        }
        controls = controls.child(icon_button::<S>(
            props.labels.next,
            skip_icon(false, icon_tint(props.has_next)),
            "player-next",
            PlayerAction::Next,
            props.has_next,
        ));
    }

    let mut actions = row().key("player-dock-actions").items_center().gap(4.0);
    let pal = theme.tv();
    let toggle_tint = |active: bool| {
        if active { pal.primary } else { icon_tint(true) }
    };
    if !compact {
        // 桌面音量区：喇叭图标 + 悬停原地展开的滑块（不悬停时不占位，底栏只有一条进度条）。
        let mut sound = row()
            .key("player-sound")
            .items_center()
            .gap(4.0)
            .child(icon_button::<S>(
                if props.muted {
                    props.labels.unmute
                } else {
                    props.labels.mute
                },
                icons::volume(props.muted, toggle_tint(props.muted)),
                "player-mute",
                PlayerAction::ToggleMute,
                true,
            ));
        if props.volume_open {
            sound = sound.child(volume_slider::<S>(props));
        }
        sound = sound.on_hover_change(|state: &mut S, hovered: bool, tx: &mut Tx| {
            state.player_action(PlayerAction::VolumeHover(hovered), tx);
        });
        actions = actions.child(sound);
    }
    if !props.live {
        if !compact {
            actions = actions.child(text_button::<S>(
                props.rate_label,
                "player-speed",
                PlayerAction::ToggleRate,
                (props.rate - 1.0).abs() > 0.01,
                compact,
                theme,
            ));
        }
        actions = actions
            .child(icon_button::<S>(
                props.labels.subtitle,
                icons::captions(ICON_BOX, toggle_tint(props.subtitle_on)),
                "player-subtitle-toggle",
                PlayerAction::ToggleSubtitle,
                true,
            ))
            .child(icon_button::<S>(
                props.labels.danmaku,
                danmaku_icon(toggle_tint(props.danmaku_on)),
                "player-danmaku-toggle",
                PlayerAction::ToggleDanmaku,
                true,
            ));
        if props.has_episodes {
            actions = actions.child(icon_button::<S>(
                props.labels.episodes,
                icons::episodes(ICON_BOX, icon_tint(true)),
                "player-episodes",
                PlayerAction::OpenEpisodes,
                true,
            ));
            if !compact {
                actions = actions.child(icon_button::<S>(
                    props.labels.lines,
                    icons::lines(ICON_BOX, icon_tint(true)),
                    "player-lines",
                    PlayerAction::OpenLines,
                    true,
                ));
            }
        }
        actions = actions.child(icon_button::<S>(
            if props.more_open {
                props.labels.less
            } else {
                props.labels.more
            },
            icons::sliders(ICON_BOX, toggle_tint(props.more_open)),
            "player-more",
            PlayerAction::ToggleMore,
            true,
        ));
    } else if compact {
        actions = actions.child(icon_button::<S>(
            if props.muted {
                props.labels.unmute
            } else {
                props.labels.mute
            },
            icons::volume(props.muted, toggle_tint(props.muted)),
            "player-mute",
            PlayerAction::ToggleMute,
            true,
        ));
    }
    if !compact {
        actions = actions.child(icon_button::<S>(
            if props.fullscreen {
                props.labels.exit_fullscreen
            } else {
                props.labels.fullscreen
            },
            icons::fullscreen(props.fullscreen, toggle_tint(props.fullscreen)),
            "player-fullscreen",
            PlayerAction::SetFullscreen(!props.fullscreen),
            true,
        ));
    }

    // 片头/片尾小旗贴在进度条左右两端，跟着控制坞一起显隐，不占舞台画面。
    let mut scrub_row = row()
        .key("player-scrub-row")
        .w_full()
        .items_center()
        .gap(if compact { 2.0 } else { 8.0 });
    if let Some(marks) = props.skip_marks {
        scrub_row = scrub_row.child(marks::opening_button::<S>(marks, theme));
    }
    scrub_row = scrub_row.child(el().grow(1.0).min_w(0.0).child(scrub::<S>(props, theme)));
    if let Some(marks) = props.skip_marks {
        scrub_row = scrub_row.child(marks::ending_button::<S>(marks, theme));
    }
    let mut dock = col()
        .key("player-dock")
        .w_full()
        .gap(if compact { 2.0 } else { 6.0 })
        .px(pad)
        .pt(if compact { 8.0 } else { 14.0 })
        .pb(if compact { 10.0 } else { 14.0 })
        .linear_gradient(
            std::f32::consts::PI,
            tv::scrim_gradient(&tv::SCRIM_PLAYER_DOCK),
        )
        .child(scrub_row);
    // 手机窄屏放不下主控旁的时间，单独一行：时间左对齐，右侧放旋转与全屏两个图标按钮
    // （手机竖屏底栏不再挤文字按钮，全屏/旋转始终可点）。
    if compact {
        dock = dock.child(
            row()
                .key("player-time-line")
                .w_full()
                .items_center()
                .gap(4.0)
                .child(time_row(props))
                .child(el().grow(1.0))
                .child(icon_button::<S>(
                    props.labels.rotate,
                    icons::rotate(
                        rune::memo::window_size().is_some_and(|(w, h)| w > h),
                        seek_tint,
                    ),
                    "player-rotate",
                    PlayerAction::Rotate,
                    true,
                ))
                .child(icon_button::<S>(
                    if props.fullscreen {
                        props.labels.exit_fullscreen
                    } else {
                        props.labels.fullscreen
                    },
                    icons::fullscreen(props.fullscreen, seek_tint),
                    "player-fullscreen",
                    PlayerAction::SetFullscreen(!props.fullscreen),
                    true,
                )),
        );
    }
    let mut controls_row = row()
        .key("player-controls-row")
        .w_full()
        .items_center()
        .gap(if compact { 4.0 } else { 8.0 })
        .child(controls);
    if !compact {
        controls_row = controls_row.child(time_row(props));
    }
    dock.child(controls_row.child(el().grow(1.0)).child(actions))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::Taps;

    #[derive(Default)]
    struct Host {
        actions: Rc<RefCell<Vec<PlayerAction>>>,
    }

    impl PlayerHost for Host {
        fn player_action(&mut self, action: PlayerAction, _tx: &mut Tx) {
            self.actions.borrow_mut().push(action);
        }
        fn player_scrub_drag(&mut self, _drag: &mut Drag, _tx: &mut Tx) {}
        fn player_volume_drag(&mut self, _drag: &mut Drag, _tx: &mut Tx) {}
    }

    fn labels() -> PlayerLabels<'static> {
        PlayerLabels {
            play: "播放",
            pause: "暂停",
            resume: "继续",
            prev: "上一集",
            next: "下一集",
            rewind: "快退",
            forward: "快进",
            mute: "静音",
            unmute: "取消静音",
            scrub: "进度",
            volume: "音量",
            subtitle: "字幕",
            danmaku: "弹幕",
            episodes: "选集",
            lines: "线路",
            more: "设置",
            less: "收起",
            fullscreen: "全屏",
            exit_fullscreen: "退出全屏",
            rotate: "旋转",
        }
    }

    fn chrome_of(compact: bool) -> El {
        let labels = labels();
        let props = PlayerChrome {
            position: 30.0,
            duration: Some(120.0),
            buffered: None,
            scrub_preview: None,
            scrub_hint: None,
            skip_marks: None,
            chapters: &[],
            scrub_line: "00:30 / 02:00",
            playing: true,
            live: false,
            muted: false,
            volume: 0.8,
            volume_open: false,
            rate: 1.0,
            rate_label: "1x",
            subtitle_on: true,
            danmaku_on: false,
            has_episodes: true,
            has_lines: true,
            has_prev: true,
            has_next: true,
            fullscreen: false,
            more_open: false,
            compact,
            labels: &labels,
        };
        let theme = Theme::new(true, &Taps::new());
        chrome::<Host>(&props, &theme)
    }

    #[test]
    fn clock_shows_hours_only_over_an_hour() {
        assert_eq!(clock(65.0), "01:05");
        assert_eq!(clock(60.0 * 82.0 + 14.0), "1:22:14");
        assert_eq!(clock(-3.0), "00:00");
        assert_eq!(clock(f64::NAN), "00:00");
    }

    #[test]
    fn chrome_emits_actions_for_every_control() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            chrome_of(false)
        }
        let host = Host::default();
        let actions = host.actions.clone();
        let mut rt = rune::Runtime::new(host, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for key in [
            "player-dock",
            "player-scrub",
            "player-scrub-track",
            "player-controls-row",
            "player-controls",
            "player-prev",
            "player-rewind",
            "player-toggle",
            "player-forward",
            "player-next",
            "player-dock-actions",
            "player-mute",
            "player-speed",
            "player-subtitle-toggle",
            "player-danmaku-toggle",
            "player-episodes",
            "player-lines",
            "player-more",
            "player-fullscreen",
            "player-scrub-text",
            "player-time-total",
        ] {
            assert!(rt.find(key).is_some(), "{key} 必须可定位");
        }
        assert!(
            rt.find("player-scrub-buffered").is_none(),
            "没有缓冲数据时不画灰色缓冲段"
        );
        for (key, expected) in [
            ("player-toggle", PlayerAction::Toggle),
            ("player-prev", PlayerAction::Prev),
            ("player-next", PlayerAction::Next),
            ("player-rewind", PlayerAction::SeekBy(-10)),
            ("player-forward", PlayerAction::SeekBy(10)),
            ("player-mute", PlayerAction::ToggleMute),
            ("player-speed", PlayerAction::ToggleRate),
            ("player-subtitle-toggle", PlayerAction::ToggleSubtitle),
            ("player-danmaku-toggle", PlayerAction::ToggleDanmaku),
            ("player-episodes", PlayerAction::OpenEpisodes),
            ("player-lines", PlayerAction::OpenLines),
            ("player-more", PlayerAction::ToggleMore),
            ("player-fullscreen", PlayerAction::SetFullscreen(true)),
        ] {
            rt.click(key);
            rt.frame(0.1);
            assert_eq!(actions.borrow().last().copied(), Some(expected), "{key}");
        }
    }

    #[test]
    fn scrub_paints_buffered_progress_in_gray_under_the_fill() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            let labels = labels();
            let props = PlayerChrome {
                position: 30.0,
                duration: Some(120.0),
                buffered: Some(90.0),
                scrub_preview: None,
                scrub_hint: None,
                skip_marks: None,
                chapters: &[],
                scrub_line: "00:30 / 02:00",
                playing: true,
                live: false,
                muted: false,
                volume: 0.8,
                volume_open: false,
                rate: 1.0,
                rate_label: "1x",
                subtitle_on: false,
                danmaku_on: false,
                has_episodes: false,
                has_lines: false,
                has_prev: false,
                has_next: false,
                fullscreen: false,
                more_open: false,
                compact: false,
                labels: &labels,
            };
            chrome::<Host>(&props, &Theme::new(true, &Taps::new()))
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        let elements = rt.elements();
        let index = |key: &str| {
            elements
                .iter()
                .position(|info| info.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{key} 必须可定位"))
        };
        let rect = |key: &str| {
            elements
                .iter()
                .find(|info| info.key.as_deref() == Some(key))
                .map(|info| info.rect)
                .unwrap_or_else(|| panic!("{key} 必须可定位"))
        };
        let track = rect("player-scrub-track");
        let buffered = rect("player-scrub-buffered");
        let fill = rect("player-scrub-fill");
        assert!(
            (buffered[0] - track[0]).abs() < 0.5,
            "缓冲段从左端开始：{buffered:?} 轨道 {track:?}"
        );
        assert!(
            (buffered[2] - track[2] * 0.75).abs() < 0.6,
            "缓冲段占 90/120 = 75%：{buffered:?} 轨道 {track:?}"
        );
        assert!((buffered[3] - track[3]).abs() < 0.01, "缓冲段与轨道同高");
        assert!(
            (fill[2] - track[2] * 0.25).abs() < 0.6,
            "主色进度仍占 30/120 = 25%"
        );
        assert!(
            index("player-scrub-buffered") < index("player-scrub-fill"),
            "灰色缓冲段画在主色进度下面"
        );
    }

    #[test]
    fn chapter_marks_sit_at_their_start_fraction_and_skip_the_first_chapter() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            let labels = labels();
            let props = PlayerChrome {
                position: 10.0,
                duration: Some(100.0),
                buffered: None,
                scrub_preview: None,
                scrub_hint: None,
                skip_marks: None,
                // 首章从 0 开始（不画）；第二章在 25%；越界的 100 和 NaN 也不画。
                chapters: &[0.0, 25.0, 100.0, f64::NAN],
                scrub_line: "00:10 / 01:40",
                playing: true,
                live: false,
                muted: false,
                volume: 0.8,
                volume_open: false,
                rate: 1.0,
                rate_label: "1x",
                subtitle_on: false,
                danmaku_on: false,
                has_episodes: false,
                has_lines: false,
                has_prev: false,
                has_next: false,
                fullscreen: false,
                more_open: false,
                compact: false,
                labels: &labels,
            };
            chrome::<Host>(&props, &Theme::new(true, &Taps::new()))
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        let elements = rt.elements();
        let keys: Vec<&str> = elements
            .iter()
            .filter_map(|info| info.key.as_deref())
            .collect();
        assert!(
            keys.contains(&"player-chapter-1") && !keys.contains(&"player-chapter-0"),
            "只画第二章：{keys:?}"
        );
        assert_eq!(
            keys.iter()
                .filter(|k| k.starts_with("player-chapter-"))
                .count(),
            1,
            "越界与 NaN 章节不画"
        );
        let rect = |key: &str| {
            elements
                .iter()
                .find(|info| info.key.as_deref() == Some(key))
                .map(|info| info.rect)
                .unwrap_or_else(|| panic!("{key} 必须可定位"))
        };
        let track = rect("player-scrub-track");
        let mark = rect("player-chapter-1");
        // 刻度是 2pt 宽，占位撑到 25% 后再放刻度：刻度左缘在 25% 处。
        assert!(
            (mark[0] - (track[0] + track[2] * 0.25)).abs() < 0.6,
            "第二章刻度在 25%：{mark:?} 轨道 {track:?}"
        );
        assert!(
            elements
                .iter()
                .position(|info| info.key.as_deref() == Some("player-chapter-1"))
                .unwrap()
                < elements
                    .iter()
                    .position(|info| info.key.as_deref() == Some("player-scrub-fill"))
                    .unwrap(),
            "刻度画在主色进度下面"
        );
    }

    #[test]
    fn scrub_preview_lights_the_knob_and_floats_a_small_hint() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            let labels = labels();
            let props = PlayerChrome {
                position: 60.0,
                duration: Some(120.0),
                buffered: Some(90.0),
                scrub_preview: Some(60.0),
                scrub_hint: Some("快进 15 秒 · 01:00 / 02:00"),
                skip_marks: None,
                chapters: &[],
                scrub_line: "00:60 / 02:00",
                playing: true,
                live: false,
                muted: false,
                volume: 0.8,
                volume_open: false,
                rate: 1.0,
                rate_label: "1x",
                subtitle_on: false,
                danmaku_on: false,
                has_episodes: false,
                has_lines: false,
                has_prev: false,
                has_next: false,
                fullscreen: false,
                more_open: false,
                compact: false,
                labels: &labels,
            };
            chrome::<Host>(&props, &Theme::new(true, &Taps::new()))
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        let elements = rt.elements();
        let rect = |key: &str| {
            elements
                .iter()
                .find(|info| info.key.as_deref() == Some(key))
                .map(|info| info.rect)
                .unwrap_or_else(|| panic!("{key} 必须可定位"))
        };
        let track = rect("player-scrub-track");
        let hint = rect("player-scrub-hint");
        assert!(
            hint[1] + hint[3] <= track[1] + 1.0,
            "小字提示悬在进度条上方：hint {hint:?} 轨道 {track:?}"
        );
        assert!(rt.find("player-scrub-knob-halo").is_some(), "圆点亮起光晕");
        assert!(rt.find("player-scrub-hint-text").is_some());
    }

    #[test]
    fn dock_icon_buttons_explain_themselves_on_hover() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            chrome_of(false)
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        let elements = rt.elements();
        for (key, label) in [
            ("player-mute", "静音"),
            ("player-subtitle-toggle", "字幕"),
            ("player-danmaku-toggle", "弹幕"),
            ("player-episodes", "选集"),
            ("player-lines", "线路"),
            ("player-more", "设置"),
            ("player-fullscreen", "全屏"),
            ("player-toggle", "暂停"),
        ] {
            let info = elements
                .iter()
                .find(|element| element.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{key} 必须可定位"));
            assert_eq!(
                info.help.as_deref(),
                Some(label),
                "{key} 应带悬停提示「{label}」"
            );
        }
        let (x, y) = rt.find("player-danmaku-toggle").expect("弹幕按钮可定位");
        rt.pointer_move(x, y);
        rt.frame(1.0 / 60.0);
        rt.frame(rt.help_delay + 0.1);
        assert_eq!(
            rt.help_tooltip().map(|(text, _)| text),
            Some("弹幕"),
            "鼠标悬停后显示「弹幕」提示"
        );
    }

    #[test]
    fn desktop_volume_slider_expands_only_when_open() {
        fn closed(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            chrome_of(false)
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            closed,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(
            rt.find("player-volume").is_none(),
            "不悬停时底栏不显示音量滑块"
        );
        assert!(rt.find("player-sound").is_some());

        fn open(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            let labels = labels();
            let props = PlayerChrome {
                position: 30.0,
                duration: Some(120.0),
                buffered: None,
                scrub_preview: None,
                scrub_hint: None,
                skip_marks: None,
                chapters: &[],
                scrub_line: "00:30 / 02:00",
                playing: true,
                live: false,
                muted: false,
                volume: 0.8,
                volume_open: true,
                rate: 1.0,
                rate_label: "1x",
                subtitle_on: true,
                danmaku_on: false,
                has_episodes: true,
                has_lines: true,
                has_prev: true,
                has_next: true,
                fullscreen: false,
                more_open: false,
                compact: false,
                labels: &labels,
            };
            chrome::<Host>(&props, &Theme::new(true, &Taps::new()))
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            open,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        for key in ["player-volume", "player-volume-track", "player-volume-knob"] {
            assert!(rt.find(key).is_some(), "展开后 {key} 可定位");
        }
    }

    #[test]
    fn compact_chrome_keeps_time_and_hides_desktop_only_controls() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            chrome_of(true)
        }
        let host = Host::default();
        let actions = host.actions.clone();
        let mut rt = rune::Runtime::new(host, view, (390.0, 844.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for key in [
            "player-rewind",
            "player-toggle",
            "player-forward",
            "player-time-line",
            "player-rotate",
            "player-fullscreen",
            "player-subtitle-toggle",
            "player-danmaku-toggle",
            "player-episodes",
            "player-more",
        ] {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} 必须可定位"));
            assert!(x < 390.0 && y < 844.0, "{key} 在手机首屏内");
        }
        assert!(rt.find("player-mute").is_none(), "手机静音收进设置面板");
        assert!(rt.find("player-speed").is_none(), "手机不显示倍速按钮");
        assert!(
            rt.find("player-prev").is_none(),
            "手机点播两侧是快退快进，不挤上一集"
        );
        assert!(rt.find("player-next").is_none(), "手机点播不挤下一集");
        assert!(rt.find("player-lines").is_none(), "手机线路进选集浮层");
        rt.click("player-rotate");
        rt.frame(0.05);
        assert_eq!(
            actions.borrow().last().copied(),
            Some(PlayerAction::Rotate),
            "手机底栏旋转按钮可用"
        );
        rt.click("player-fullscreen");
        rt.frame(0.08);
        assert_eq!(
            actions.borrow().last().copied(),
            Some(PlayerAction::SetFullscreen(true)),
            "手机底栏全屏按钮可用"
        );
        rt.click("player-rewind");
        rt.frame(0.1);
        assert_eq!(
            actions.borrow().last().copied(),
            Some(PlayerAction::SeekBy(-10))
        );
        rt.click("player-forward");
        rt.frame(0.2);
        assert_eq!(
            actions.borrow().last().copied(),
            Some(PlayerAction::SeekBy(10))
        );
    }

    #[test]
    fn compact_live_chrome_keeps_channel_switching() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            let labels = labels();
            let props = PlayerChrome {
                position: 0.0,
                duration: None,
                buffered: None,
                scrub_preview: None,
                scrub_hint: None,
                skip_marks: None,
                chapters: &[],
                scrub_line: "LIVE  00:00",
                playing: true,
                live: true,
                muted: false,
                volume: 0.8,
                volume_open: false,
                rate: 1.0,
                rate_label: "1x",
                subtitle_on: false,
                danmaku_on: false,
                has_episodes: false,
                has_lines: false,
                has_prev: true,
                has_next: true,
                fullscreen: false,
                more_open: false,
                compact: true,
                labels: &labels,
            };
            chrome::<Host>(&props, &Theme::new(true, &Taps::new()))
        }
        let host = Host::default();
        let actions = host.actions.clone();
        let mut rt = rune::Runtime::new(host, view, (390.0, 844.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for key in ["player-prev", "player-toggle", "player-next", "player-mute"] {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} 必须可定位"));
            assert!(x < 390.0 && y < 844.0, "{key} 在手机首屏内");
        }
        assert!(
            rt.find("player-rewind").is_none(),
            "直播没有可拖进度，手机不显示快退快进"
        );
        rt.click("player-prev");
        rt.frame(0.1);
        assert_eq!(actions.borrow().last().copied(), Some(PlayerAction::Prev));
    }

    #[test]
    fn disabled_prev_and_next_ignore_clicks() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            let labels = labels();
            let props = PlayerChrome {
                position: 0.0,
                duration: Some(120.0),
                buffered: None,
                scrub_preview: None,
                scrub_hint: None,
                skip_marks: None,
                chapters: &[],
                scrub_line: "00:00 / 02:00",
                playing: false,
                live: false,
                muted: false,
                volume: 0.8,
                volume_open: false,
                rate: 1.0,
                rate_label: "1x",
                subtitle_on: false,
                danmaku_on: false,
                has_episodes: true,
                has_lines: true,
                has_prev: false,
                has_next: false,
                fullscreen: true,
                more_open: false,
                compact: false,
                labels: &labels,
            };
            chrome::<Host>(&props, &Theme::new(true, &Taps::new()))
        }
        let host = Host::default();
        let actions = host.actions.clone();
        let mut rt = rune::Runtime::new(host, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("player-prev").is_some(), "禁用时按钮仍占位");
        assert!(rt.find("player-next").is_some(), "禁用时按钮仍占位");
        rt.click("player-prev");
        rt.click("player-next");
        rt.frame(0.1);
        assert!(
            actions.borrow().is_empty(),
            "没有上一集/下一集时点击不发动作"
        );
        rt.click("player-fullscreen");
        rt.frame(0.2);
        assert_eq!(
            actions.borrow().last().copied(),
            Some(PlayerAction::SetFullscreen(false)),
            "全屏时全屏按钮发出退出全屏"
        );
    }

    fn topbar_of(compact: bool, live: bool, favorite: Option<bool>, locked: bool) -> El {
        let labels = PlayerTopBarLabels {
            back: "返回",
            cast: "投屏",
            info: "播放信息",
            favorite_on: "已收藏",
            favorite_off: "收藏",
            rotate: "旋转",
            lock: "锁定",
            unlock: "解锁",
        };
        let props = PlayerTopBar {
            title: "测试片",
            meta: "第 1 集 · 测试站",
            compact,
            live,
            favorite,
            pip: Some("画中画"),
            cast: Some("投屏"),
            locked,
            leading_inset: 0.0,
            trailing_inset: 0.0,
            labels: &labels,
        };
        topbar::<Host>(&props, &Theme::new(true, &Taps::new()))
    }

    #[test]
    fn topbar_emits_actions_for_its_buttons() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            topbar_of(false, false, Some(false), false)
        }
        let host = Host::default();
        let actions = host.actions.clone();
        let mut rt = rune::Runtime::new(host, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for key in [
            "player-top-scrim",
            "player-topbar",
            "back",
            "player-title",
            "player-meta",
            "player-top-actions",
            "player-cast",
            "player-info",
            "player-favorite",
            "player-rotate",
            "player-lock",
        ] {
            assert!(rt.find(key).is_some(), "{key} 必须可定位");
        }
        for (key, expected) in [
            ("back", PlayerAction::Back),
            ("player-cast", PlayerAction::Cast),
            ("player-info", PlayerAction::Info),
            ("player-favorite", PlayerAction::Favorite),
            ("player-rotate", PlayerAction::Rotate),
            ("player-lock", PlayerAction::Lock),
        ] {
            rt.click(key);
            rt.frame(0.1);
            assert_eq!(actions.borrow().last().copied(), Some(expected), "{key}");
        }
    }

    #[test]
    fn topbar_clears_window_controls_at_both_edges() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            let labels = PlayerTopBarLabels {
                back: "返回",
                cast: "投屏",
                info: "播放信息",
                favorite_on: "已收藏",
                favorite_off: "收藏",
                rotate: "旋转",
                lock: "锁定",
                unlock: "解锁",
            };
            let props = PlayerTopBar {
                title: "测试片",
                meta: "第 1 集 · 测试站",
                compact: false,
                live: false,
                favorite: Some(false),
                pip: Some("画中画"),
                cast: Some("投屏"),
                locked: false,
                leading_inset: 67.0,
                trailing_inset: 12.0,
                labels: &labels,
            };
            topbar::<Host>(&props, &Theme::new(true, &Taps::new()))
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        let elements = rt.elements();
        let back = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("back"))
            .expect("返回按钮可定位");
        assert!(
            back.rect[0] >= 67.0,
            "返回按钮让开窗口左侧控件：{:?}",
            back.rect
        );
        let lock = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("player-lock"))
            .expect("锁定按钮可定位");
        assert!(
            lock.rect[0] + lock.rect[2] <= 960.0 - 12.0,
            "右侧动作让开窗口右侧控件：{:?}",
            lock.rect
        );
    }

    #[test]
    fn locked_topbar_clears_window_controls() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            let labels = PlayerTopBarLabels {
                back: "返回",
                cast: "投屏",
                info: "播放信息",
                favorite_on: "已收藏",
                favorite_off: "收藏",
                rotate: "旋转",
                lock: "锁定",
                unlock: "解锁",
            };
            let props = PlayerTopBar {
                title: "测试片",
                meta: "第 1 集 · 测试站",
                compact: false,
                live: false,
                favorite: Some(false),
                pip: Some("画中画"),
                cast: Some("投屏"),
                locked: true,
                leading_inset: 67.0,
                trailing_inset: 12.0,
                labels: &labels,
            };
            topbar::<Host>(&props, &Theme::new(true, &Taps::new()))
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        let elements = rt.elements();
        let unlock = elements
            .iter()
            .find(|element| element.key.as_deref() == Some("player-lock"))
            .expect("解锁按钮可定位");
        assert!(
            unlock.rect[0] + unlock.rect[2] <= 960.0 - 12.0,
            "解锁按钮让开窗口右侧控件：{:?}",
            unlock.rect
        );
    }

    #[test]
    fn compact_topbar_hides_desktop_only_buttons() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            topbar_of(true, false, Some(true), false)
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            view,
            (390.0, 844.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        for key in [
            "player-topbar",
            "back",
            "player-cast",
            "player-favorite",
            "player-lock",
        ] {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} 必须可定位"));
            assert!(x < 390.0 && y < 844.0, "{key} 在手机首屏内");
        }
        assert!(rt.find("player-info").is_none(), "手机顶栏收起信息按钮");
        assert!(rt.find("player-rotate").is_none(), "手机旋转在底栏时间行");

        fn live_view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            topbar_of(true, true, None, false)
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            live_view,
            (390.0, 844.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("player-info").is_some(), "直播紧凑顶栏保留信息按钮");
        assert!(
            rt.find("player-favorite").is_none(),
            "没有可收藏对象时不画星标"
        );
    }

    #[test]
    fn locked_topbar_shows_only_unlock_button() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            topbar_of(false, false, Some(true), true)
        }
        let host = Host::default();
        let actions = host.actions.clone();
        let mut rt = rune::Runtime::new(host, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("player-lock-bar").is_some(), "锁定只剩解锁条");
        assert!(rt.find("player-topbar").is_none(), "锁定时不画顶栏");
        assert!(rt.find("back").is_none(), "锁定时不画返回");
        rt.click("player-lock");
        rt.frame(0.1);
        assert_eq!(actions.borrow().last().copied(), Some(PlayerAction::Lock));
    }

    #[test]
    fn hud_renders_each_kind_with_stable_keys() {
        fn notice(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            hud(&PlayerHud {
                kind: PlayerHudKind::Notice,
                text: "已收藏",
                level: None,
            })
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            notice,
            (390.0, 844.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("player-hud").is_some());
        assert!(rt.find("player-hud-notice").is_some());
        assert!(rt.find("player-hud-notice-text").is_some());
        assert!(rt.find("player-hud-bar").is_none(), "纯文案不画等级条");

        fn brightness(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            hud(&PlayerHud {
                kind: PlayerHudKind::Brightness,
                text: "亮度 40%",
                level: Some(0.4),
            })
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            brightness,
            (390.0, 844.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("player-hud-brightness").is_some());
        assert!(rt.find("player-hud-brightness-text").is_some());
        assert!(rt.find("player-hud-bar").is_some());
        assert!(rt.find("player-hud-fill").is_some());

        fn seek(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            hud(&PlayerHud {
                kind: PlayerHudKind::Seek,
                text: "快进 15 秒 · 01:30 / 02:00",
                level: None,
            })
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            seek,
            (390.0, 844.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("player-hud-seek-text").is_some());

        fn speed(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            hud(&PlayerHud {
                kind: PlayerHudKind::Speed,
                text: "2x 倍速中",
                level: None,
            })
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            speed,
            (390.0, 844.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("player-hud-speed-text").is_some());

        fn volume(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            hud(&PlayerHud {
                kind: PlayerHudKind::Volume,
                text: "音量 80%",
                level: Some(0.8),
            })
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            volume,
            (390.0, 844.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("player-hud-volume-text").is_some());
        assert!(rt.find("player-hud-bar").is_some());
    }

    #[test]
    fn center_play_emits_toggle_and_buffering_shows_spinner() {
        fn center(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            center_play::<Host>(&PlayerCenterPlay { label: "播放" })
        }
        let host = Host::default();
        let actions = host.actions.clone();
        let mut rt = rune::Runtime::new(host, center, (390.0, 844.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("player-center-play").is_some());
        rt.click("player-center-play");
        rt.frame(0.1);
        assert_eq!(
            actions.borrow().last().copied(),
            Some(PlayerAction::Toggle),
            "中央播放键发出 Toggle"
        );

        fn loading(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            let theme = Theme::new(true, &Taps::new());
            buffering(
                &PlayerBuffering {
                    label: "正在缓冲…"
                },
                &theme,
            )
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            loading,
            (390.0, 844.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        for key in [
            "player-buffering",
            "player-buffering-text",
            "loading-spinner",
        ] {
            assert!(rt.find(key).is_some(), "{key} 必须可定位");
        }
    }

    fn chrome_with_marks(opening: bool, ending: bool) -> El {
        let labels = labels();
        let mark_labels = PlayerSkipMarkLabels {
            opening: "设为片头",
            ending: "设为片尾",
        };
        let marks = PlayerSkipMarks {
            opening_active: opening,
            ending_active: ending,
            labels: &mark_labels,
        };
        let props = PlayerChrome {
            position: 30.0,
            duration: Some(120.0),
            buffered: None,
            scrub_preview: None,
            scrub_hint: None,
            skip_marks: Some(&marks),
            chapters: &[],
            scrub_line: "00:30 / 02:00",
            playing: true,
            live: false,
            muted: false,
            volume: 0.8,
            volume_open: false,
            rate: 1.0,
            rate_label: "1x",
            subtitle_on: true,
            danmaku_on: false,
            has_episodes: true,
            has_lines: true,
            has_prev: true,
            has_next: true,
            fullscreen: false,
            more_open: false,
            compact: false,
            labels: &labels,
        };
        chrome::<Host>(&props, &Theme::new(true, &Taps::new()))
    }

    #[test]
    fn skip_marks_sit_at_the_ends_of_the_scrub_row_and_emit_actions() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            chrome_with_marks(true, false)
        }
        let host = Host::default();
        let actions = host.actions.clone();
        let mut rt = rune::Runtime::new(host, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for key in [
            "player-scrub-row",
            "player-mark-opening",
            "player-mark-ending",
            "player-scrub-track",
        ] {
            assert!(rt.find(key).is_some(), "{key} 必须可定位");
        }
        let (open_x, open_y) = rt.find("player-mark-opening").unwrap();
        let (track_x, track_y) = rt.find("player-scrub-track").unwrap();
        let (end_x, end_y) = rt.find("player-mark-ending").unwrap();
        assert!(
            open_x < track_x && track_x < end_x,
            "片头小旗在进度条左端、片尾小旗在右端"
        );
        assert!(
            (open_y - track_y).abs() < 8.0 && (end_y - track_y).abs() < 8.0,
            "两枚小旗与进度条同一行"
        );
        rt.click("player-mark-opening");
        rt.frame(0.1);
        assert_eq!(
            actions.borrow().last().copied(),
            Some(PlayerAction::MarkOpening)
        );
        rt.click("player-mark-ending");
        rt.frame(0.2);
        assert_eq!(
            actions.borrow().last().copied(),
            Some(PlayerAction::MarkEnding)
        );
        let (x, y) = rt.find("player-mark-ending").unwrap();
        rt.pointer_down(x, y);
        rt.frame(0.7);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert!(
            actions.borrow().contains(&PlayerAction::OpenSkipSheet),
            "长按标记按钮打开时长浮层"
        );
    }

    #[test]
    fn chrome_omits_skip_marks_when_host_gives_none() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            chrome_of(false)
        }
        let host = Host::default();
        let mut rt = rune::Runtime::new(host, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("player-mark-opening").is_none());
        assert!(rt.find("player-mark-ending").is_none());
    }

    fn danmaku_of() -> El {
        let items = [
            PlayerDanmakuItem {
                time: 0.0,
                mode: 1,
                size: 24.0,
                color: 0xff_ffff,
                text: "滚动弹幕",
            },
            PlayerDanmakuItem {
                time: 0.0,
                mode: 6,
                size: 24.0,
                color: 0xff_ffff,
                text: "反向弹幕",
            },
            PlayerDanmakuItem {
                time: 0.0,
                mode: 5,
                size: 24.0,
                color: 0xff_ffff,
                text: "顶部弹幕",
            },
            PlayerDanmakuItem {
                time: 0.0,
                mode: 4,
                size: 24.0,
                color: 0xff_ffff,
                text: "底部弹幕",
            },
        ];
        let lanes = danmaku::lane_plan(&items, 8.0);
        let style = PlayerDanmakuStyle {
            scale: 100,
            alpha: 100,
            seconds: 8.0,
            show_scroll: true,
            show_top: true,
            show_bottom: true,
            edge: 1,
            bold: false,
            family: None,
        };
        let props = PlayerDanmaku {
            items: &items,
            lanes: &lanes,
            now: 4.0,
            stage_height: 600.0,
            style: &style,
        };
        super::danmaku(&props)
    }

    #[test]
    fn danmaku_layer_spans_the_stage_and_renders_entries() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            col().key("stage").w(960.0).h(600.0).child(danmaku_of())
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        let (x, y) = rt
            .find("player-danmaku-layer")
            .unwrap_or_else(|| panic!("弹幕层可定位"));
        assert!(
            (x - 480.0).abs() < 1.0 && (y - 300.0).abs() < 1.0,
            "弹幕层铺满舞台"
        );
    }

    fn subtitle_of(background: bool) -> El {
        let props = PlayerSubtitle {
            text: "示例字幕",
            size: 100,
            family: None,
            color: 0,
            background,
            edge: 1,
            bottom: 44.0,
        };
        subtitle(&props)
    }

    #[test]
    fn subtitle_layer_renders_text_and_optional_background() {
        fn plain(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            col()
                .key("stage")
                .w(960.0)
                .h(600.0)
                .child(subtitle_of(false))
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            plain,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        let (x, _) = rt
            .find("player-subtitle-layer")
            .unwrap_or_else(|| panic!("字幕层可定位"));
        assert!((x - 480.0).abs() < 1.0, "字幕层水平居中");
        let (x, y) = rt
            .find("player-subtitle")
            .unwrap_or_else(|| panic!("字幕文字可定位"));
        assert!(
            (x - 480.0).abs() < 1.0 && y > 400.0 && y < 600.0,
            "字幕贴舞台下缘居中: ({x}, {y})"
        );
        assert!(rt.find("player-subtitle-bg").is_none(), "默认不加背景条");

        fn boxed(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            col()
                .key("stage")
                .w(960.0)
                .h(600.0)
                .child(subtitle_of(true))
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            boxed,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("player-subtitle-bg").is_some(), "开启背景后带底条");
        assert!(rt.find("player-subtitle").is_some());
    }

    fn error_panel_of(switching: bool) -> El {
        let labels = PlayerErrorLabels {
            retry: "重试",
            switch_source: "切换线路",
            back: "返回",
        };
        let props = PlayerError {
            message: "播放失败",
            switching,
            can_switch_source: true,
            labels: &labels,
        };
        error_panel::<Host>(&props, &Theme::new(true, &Taps::new()))
    }

    #[test]
    fn error_panel_emits_retry_switch_and_back_actions() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            col()
                .key("stage")
                .w(960.0)
                .h(600.0)
                .child(error_panel_of(false))
        }
        let host = Host::default();
        let actions = host.actions.clone();
        let mut rt = rune::Runtime::new(host, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for key in [
            "player-error-panel",
            "player-error-text",
            "player-retry",
            "player-switch-source",
            "player-error-back",
        ] {
            assert!(rt.find(key).is_some(), "{key} 必须可定位");
        }
        rt.click("player-retry");
        rt.frame(0.1);
        rt.click("player-switch-source");
        rt.frame(0.2);
        rt.click("player-error-back");
        rt.frame(0.3);
        assert_eq!(
            &*actions.borrow(),
            &[
                PlayerAction::Retry,
                PlayerAction::SwitchSource,
                PlayerAction::Back
            ]
        );
    }

    #[test]
    fn error_panel_switching_only_keeps_spinner_and_back() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            col()
                .key("stage")
                .w(960.0)
                .h(600.0)
                .child(error_panel_of(true))
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("loading-spinner").is_some(), "换源中显示进度圈");
        assert!(rt.find("player-retry").is_none());
        assert!(rt.find("player-switch-source").is_none());
        assert!(rt.find("player-error-back").is_some());
    }

    fn no_picture_of(buffering: bool) -> El {
        let labels = PlayerNoPictureLabels {
            title: "无法显示画面",
            body: "当前仅支持音频播放",
            buffering: "缓冲中",
        };
        let props = PlayerNoPicture {
            buffering,
            labels: &labels,
        };
        no_picture(&props, &Theme::new(true, &Taps::new()))
    }

    #[test]
    fn no_picture_notice_shows_buffering_only_when_buffering() {
        fn plain(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            col()
                .key("stage")
                .w(960.0)
                .h(600.0)
                .child(no_picture_of(false))
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            plain,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("player-no-picture").is_some());
        assert!(rt.find("player-no-picture-title").is_some());
        assert!(rt.find("player-no-picture-body").is_some());
        assert!(
            rt.find("player-buffering-text").is_none(),
            "未缓冲不画进度圈"
        );

        fn buffering(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            col()
                .key("stage")
                .w(960.0)
                .h(600.0)
                .child(no_picture_of(true))
        }
        let mut rt = rune::Runtime::new(
            Host::default(),
            buffering,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("player-buffering-text").is_some());
        assert!(rt.find("loading-spinner").is_some());
    }

    fn info_sheet_of() -> El {
        let rows = [
            PlayerInfoRow {
                id: "title",
                label: "片名",
                value: "示例影片",
            },
            PlayerInfoRow {
                id: "url",
                label: "地址",
                value: "https://example.com/1.m3u8",
            },
        ];
        let props = PlayerInfoSheet {
            title: "播放信息",
            close: "关闭",
            rows: &rows,
        };
        info_sheet::<Host>(&props, &Theme::new(true, &Taps::new()))
    }

    #[test]
    fn info_sheet_renders_rows_and_closes_with_back() {
        fn view(_host: &Host, _cx: &mut rune::Cx<Host>) -> El {
            info_sheet_of()
        }
        let host = Host::default();
        let actions = host.actions.clone();
        let mut rt = rune::Runtime::new(host, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for key in [
            "player-info-sheet",
            "player-info-header",
            "player-info-title",
            "player-info-close",
            "player-info-rows",
            "player-info-row-title",
            "player-info-row-url",
        ] {
            assert!(rt.find(key).is_some(), "{key} 必须可定位");
        }
        rt.click("player-info-close");
        rt.frame(0.1);
        assert_eq!(&*actions.borrow(), &[PlayerAction::Back]);
    }
}
