//! 播放页顶栏：顶部渐变遮罩 + 返回、标题/副标题与玻璃图标动作。
//!
//! 锁定时同一入口只画右上角解锁按钮（key `player-lock-bar`），不画标题与其它动作。

use rune::{Color, El, col, el, row, text};

use super::{PlayerAction, PlayerHost, press};
use crate::Theme;
use crate::icons;
use crate::tv;

/// 顶栏文案；由宿主按当前语言传入，组件本身不读 i18n 目录。
pub struct PlayerTopBarLabels<'a> {
    pub back: &'a str,
    pub cast: &'a str,
    pub info: &'a str,
    pub favorite_on: &'a str,
    pub favorite_off: &'a str,
    pub rotate: &'a str,
    pub lock: &'a str,
    pub unlock: &'a str,
}

/// 顶栏一帧的输入数据。
pub struct PlayerTopBar<'a> {
    /// 片名。
    pub title: &'a str,
    /// 副标题（如「第 1 集 · 站点名」）；空串不占位。
    pub meta: &'a str,
    /// 手机紧凑布局：隐藏信息与旋转按钮（旋转在底栏时间行，信息在「更多设置」）。
    pub compact: bool,
    /// 直播源：紧凑布局下仍保留信息按钮；直播不收藏，宿主传 `favorite: None`。
    pub live: bool,
    /// 收藏状态：`Some(true)` 已收藏（实心主色星），`Some(false)` 未收藏，`None` 不画星标。
    pub favorite: Option<bool>,
    /// 画中画按钮的文案；`None` 不画（平台不支持或正在画中画）。
    pub pip: Option<&'a str>,
    /// 投屏按钮的文案；`None` 不画（紧凑布局把投屏收进设置面板）。
    pub cast: Option<&'a str>,
    /// 锁定状态：只画右上角解锁按钮，其余全部隐藏。
    pub locked: bool,
    /// 窗口顶部两侧控件（macOS 交通灯、Windows 标题栏按钮等）占用的空间，
    /// 来自 `cx.chrome_insets()`；0 表示没有，全屏时也为 0。
    pub leading_inset: f32,
    pub trailing_inset: f32,
    pub labels: &'a PlayerTopBarLabels<'a>,
}

/// 顶栏连同顶部遮罩的高度。
const TOPBAR_H: f32 = 72.0;
/// 顶栏按钮距舞台上沿的内边距；舞台上其它贴顶的元素（如长按倍速小字）与它对齐。
pub const TOPBAR_TOP: f32 = 12.0;

/// 渲染播放页顶栏（`locked = true` 时为解锁条）。
pub fn topbar<S: PlayerHost>(props: &PlayerTopBar<'_>, theme: &Theme) -> El {
    if props.locked {
        return row()
            .key("player-lock-bar")
            .absolute(0.0, 0.0)
            .w_full()
            .pl(16.0 + props.leading_inset)
            .pr(16.0 + props.trailing_inset)
            .pt(TOPBAR_TOP)
            .justify_end()
            .child(glass_button::<S>(
                props.labels.unlock,
                icons::lock(true, Color::WHITE),
                "player-lock",
                PlayerAction::Lock,
            ));
    }
    let mut actions = row().key("player-top-actions").items_center().gap(8.0);
    if let Some(pip) = props.pip {
        actions = actions.child(glass_button::<S>(
            pip,
            icons::pip(Color::WHITE),
            "player-pip",
            PlayerAction::Pip,
        ));
    }
    if let Some(cast) = props.cast {
        actions = actions.child(glass_button::<S>(
            cast,
            icons::cast(Color::WHITE),
            "player-cast",
            PlayerAction::Cast,
        ));
    }
    // 手机竖屏顶栏给片名留空间：信息按钮收起（直播仍保留）；旋转与全屏在底栏时间行。
    if !props.compact || props.live {
        actions = actions.child(glass_button::<S>(
            props.labels.info,
            icons::info(Color::WHITE),
            "player-info",
            PlayerAction::Info,
        ));
    }
    if let Some(favorited) = props.favorite {
        let tint = if favorited {
            theme.tv().primary
        } else {
            Color::WHITE
        };
        actions = actions.child(glass_button::<S>(
            if favorited {
                props.labels.favorite_on
            } else {
                props.labels.favorite_off
            },
            icons::star(favorited, tint),
            "player-favorite",
            PlayerAction::Favorite,
        ));
    }
    if !props.compact {
        actions = actions.child(glass_button::<S>(
            props.labels.rotate,
            icons::rotate(
                rune::memo::window_size().is_some_and(|(w, h)| w > h),
                Color::WHITE,
            ),
            "player-rotate",
            PlayerAction::Rotate,
        ));
    }
    actions = actions.child(glass_button::<S>(
        props.labels.lock,
        icons::lock(false, Color::WHITE),
        "player-lock",
        PlayerAction::Lock,
    ));
    let mut heading = col()
        .key("player-heading")
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(props.title.to_owned())
                .key("player-title")
                .max_lines(1)
                .font(rune::TextStyle::new(16.0, 600.0))
                .color(Color::WHITE),
        );
    if !props.meta.is_empty() {
        heading = heading.child(
            text(props.meta.to_owned())
                .key("player-meta")
                .max_lines(1)
                .font(tv::badge_style())
                .color(Color::WHITE.alpha(0.86)),
        );
    }
    el().key("player-top-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h(TOPBAR_H)
        .linear_gradient(
            std::f32::consts::PI,
            tv::scrim_gradient(&tv::SCRIM_PLAYER_TOPBAR),
        )
        .child(
            row()
                .key("player-topbar")
                .w_full()
                // 父层固定 72pt 高（含渐变），行本身为 12pt 顶距 + 40pt 按钮（52pt），
                // 不让交叉轴拉伸把按钮整体下移。
                .h(52.0)
                .pl(16.0 + props.leading_inset)
                .pr(16.0 + props.trailing_inset)
                .pt(12.0)
                .gap(12.0)
                .items_center()
                .child(glass_button::<S>(
                    props.labels.back,
                    icons::back(Color::WHITE),
                    "back",
                    PlayerAction::Back,
                ))
                .child(heading)
                .child(actions),
        )
}

/// 舞台上的圆形玻璃图标按钮：40pt 玻璃底（透明热区补到 44pt）+ 矢量图标，悬停/按下有反馈。
fn glass_button<S: PlayerHost>(label: &str, icon: El, key: &str, action: PlayerAction) -> El {
    el().key(key.to_owned())
        .w(40.0)
        .h(40.0)
        .radius(20.0)
        .hit_slop(tv::touch_slop(40.0))
        .fill(Color::BLACK.alpha(0.38))
        .hover(Color::WHITE.alpha(0.16))
        .press(Color::WHITE.alpha(0.24))
        .press_scale(crate::tv::PRESS_SCALE_ICON)
        .border(1.0, Color::WHITE.alpha(tv::OVERLAY_STROKE_ALPHA))
        .center()
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .child(icon)
        .on_press(press::<S>(action))
}
