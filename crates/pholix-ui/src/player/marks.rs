//! 进度条两端的小旗标按钮：点按把当前进度设为片头/片尾，长按打开自定义时长浮层。
//!
//! 只画两个 28pt 的透明圆按钮（无常态底色，悬停才浮出半透明白底），由 [`super::chrome`]
//! 摆在进度条左右两端，不占舞台画面；已手动设定的那一侧亮主色小旗。

use rune::{Color, El, PointerHandler, el};

use super::{PlayerAction, PlayerHost, press};
use crate::Theme;
use crate::icons;
use crate::tv;

/// 片头/片尾标记的文案。
pub struct PlayerSkipMarkLabels<'a> {
    pub opening: &'a str,
    pub ending: &'a str,
}

/// 片头/片尾标记一帧数据。
pub struct PlayerSkipMarks<'a> {
    /// 片头是否已手动设定（主色高亮态）。
    pub opening_active: bool,
    /// 片尾是否已手动设定（主色高亮态）。
    pub ending_active: bool,
    pub labels: &'a PlayerSkipMarkLabels<'a>,
}

/// 进度条左端的片头标记（key `player-mark-opening`）。
pub(super) fn opening_button<S: PlayerHost>(props: &PlayerSkipMarks<'_>, theme: &Theme) -> El {
    mark_button::<S>(
        props.labels.opening,
        icons::mark_opening,
        "player-mark-opening",
        props.opening_active,
        theme,
        PlayerAction::MarkOpening,
    )
}

/// 进度条右端的片尾标记（key `player-mark-ending`）。
pub(super) fn ending_button<S: PlayerHost>(props: &PlayerSkipMarks<'_>, theme: &Theme) -> El {
    mark_button::<S>(
        props.labels.ending,
        icons::mark_ending,
        "player-mark-ending",
        props.ending_active,
        theme,
        PlayerAction::MarkEnding,
    )
}

/// 单个片头/片尾标记按钮：未设定是低调的半透明白旗，设定后主色旗 + 淡主色圆底；
/// 长按任一个都进入自定义时长浮层。
fn mark_button<S: PlayerHost>(
    label: &str,
    icon: fn(Color) -> El,
    key: &str,
    active: bool,
    theme: &Theme,
    action: PlayerAction,
) -> El {
    let pal = theme.tv();
    let tint = if active {
        pal.primary
    } else {
        Color::WHITE.alpha(0.72)
    };
    let mut button = el()
        .key(key.to_owned())
        .w(28.0)
        .h(28.0)
        .radius(14.0)
        .hit_slop(tv::touch_slop(28.0))
        .fill(if active {
            pal.primary.alpha(0.16)
        } else {
            Color::TRANSPARENT
        })
        .hover(if active {
            pal.primary.alpha(0.24)
        } else {
            Color::WHITE.alpha(0.14)
        })
        .press(if active {
            pal.primary.alpha(0.32)
        } else {
            Color::WHITE.alpha(0.24)
        })
        .center()
        .press_scale(tv::PRESS_SCALE_ICON)
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .child(icon(tint))
        .on_press(press::<S>(action))
        .on_long_press_handler(PointerHandler::new::<S>(move |state, _event, tx| {
            state.player_action(PlayerAction::OpenSkipSheet, tx);
        }));
    if active {
        button = button.border(1.0, pal.primary.alpha(0.40));
    }
    button
}
