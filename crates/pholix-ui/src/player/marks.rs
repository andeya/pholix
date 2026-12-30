//! 舞台右侧的片头/片尾标记：点按把当前进度设为片头/片尾，长按打开自定义时长浮层。
//!
//! 定位与底部控制坞同源：取舞台宽高，靠右 16pt、纵向居中（一对 40pt 按钮 + 8pt 间距
//! 的中心对齐舞台中线），距顶至少 64pt，避免极矮舞台压到顶栏。

use rune::{Color, El, PointerHandler, col, el};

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
    /// 舞台宽高（与 `window_size()` 同口径）。
    pub stage_width: f32,
    pub stage_height: f32,
    /// 片头是否已手动设定（高亮态）。
    pub opening_active: bool,
    /// 片尾是否已手动设定（高亮态）。
    pub ending_active: bool,
    pub labels: &'a PlayerSkipMarkLabels<'a>,
}

/// 渲染舞台右侧的片头/片尾标记（整组 key `player-skip-marks`）。
///
/// 两个 40pt 圆形玻璃按钮：点按分别发 [`PlayerAction::MarkOpening`] /
/// [`PlayerAction::MarkEnding`]，长按任一个都发一次 [`PlayerAction::OpenSkipSheet`]。
pub fn skip_marks<S: PlayerHost>(props: &PlayerSkipMarks<'_>, theme: &Theme) -> El {
    let top = (props.stage_height * 0.5 - 44.0).max(64.0);
    let left = (props.stage_width - 16.0 - 40.0).max(0.0);
    col()
        .key("player-skip-marks")
        .absolute(left, top)
        .gap(8.0)
        .child(mark_button::<S>(
            props.labels.opening,
            icons::skip_start,
            "player-mark-opening",
            props.opening_active,
            theme,
            PlayerAction::MarkOpening,
        ))
        .child(mark_button::<S>(
            props.labels.ending,
            icons::skip_end,
            "player-mark-ending",
            props.ending_active,
            theme,
            PlayerAction::MarkEnding,
        ))
}

/// 单个片头/片尾标记按钮：手动设定后主色高亮；长按进入自定义时长浮层。
fn mark_button<S: PlayerHost>(
    label: &str,
    icon: fn(Color) -> El,
    key: &str,
    active: bool,
    theme: &Theme,
    action: PlayerAction,
) -> El {
    let pal = theme.tv();
    let (fill, border, color) = if active {
        (pal.primary, pal.primary, pal.on_primary)
    } else {
        (
            Color::BLACK.alpha(0.42),
            Color::WHITE.alpha(tv::OVERLAY_STROKE_ALPHA),
            Color::WHITE,
        )
    };
    el().key(key.to_owned())
        .w(40.0)
        .h(40.0)
        .radius(20.0)
        .hit_slop(tv::touch_slop(40.0))
        .fill(fill)
        .hover(if active {
            pal.primary.alpha(0.88)
        } else {
            Color::WHITE.alpha(0.16)
        })
        .press(if active {
            pal.on_primary.alpha(0.12)
        } else {
            Color::WHITE.alpha(0.26)
        })
        .border(1.0, border)
        .center()
        .press_scale(crate::tv::PRESS_SCALE_ICON)
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .child(icon(color))
        .on_press(press::<S>(action))
        .on_long_press_handler(PointerHandler::new::<S>(move |state, _event, tx| {
            state.player_action(PlayerAction::OpenSkipSheet, tx);
        }))
}
