//! 舞台中央的 HUD 与播控浮层：手势提示卡、中央播放键、缓冲指示。
//!
//! 文案由宿主格式化后传入（倒计时、倍速、百分比等属于业务/语言，组件不做文案拼接）。

use rune::{Color, El, col, el, row, text};

use super::{PlayerAction, PlayerHost, press};
use crate::Theme;
use crate::icons;
use crate::tv;

/// 手势 HUD 的类别：决定控件 key 与是否带 0..1 等级条。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerHudKind {
    /// 轻提示（收藏成功、设置生效等）。
    Notice,
    /// 横滑快进/快退的目标时间。
    Seek,
    /// 长按倍速。
    Speed,
    /// 亮度等级。
    Brightness,
    /// 音量等级。
    Volume,
}

impl PlayerHudKind {
    fn key(self) -> &'static str {
        match self {
            Self::Notice => "player-hud-notice",
            Self::Seek => "player-hud-seek",
            Self::Speed => "player-hud-speed",
            Self::Brightness => "player-hud-brightness",
            Self::Volume => "player-hud-volume",
        }
    }
}

/// 手势 HUD 的一帧输入。
pub struct PlayerHud<'a> {
    pub kind: PlayerHudKind,
    /// 已格式化的文案（如「快进 15 秒 · 01:30 / 02:00」）。
    pub text: &'a str,
    /// `Some(level)` 时在文案下方画 0..1 的细进度条（亮度/音量）。
    pub level: Option<f32>,
}

/// 舞台正中的手势 HUD：半透明深色卡片 + 文案，亮度/音量另画 0..1 等级条。
///
/// 整层是 `absolute(0, 0) w_full h_full` 的居中容器（key `player-hud`），卡片本身
/// 带类别 key（`player-hud-*`），宿主把它作为舞台子节点即可叠在画面上方。
///
/// 长按倍速例外：它是按住期间持续显示的状态，不是一闪而过的反馈，所以不居中、不铺卡片，
/// 只在左上角用小字标一下（见 [`speed_badge`]），不挡画面也不压字幕。
pub fn hud(props: &PlayerHud<'_>) -> El {
    if props.kind == PlayerHudKind::Speed {
        return speed_badge(props.text);
    }
    let key = props.kind.key();
    // 亮度/音量：画面侧边一根纵向亮条 + 百分比小字，无底色、无边框。
    // 只要有等级就走这个造型——它是连续反馈，不该在画面上开一块卡片。
    if let Some(level) = props.level {
        let gauge = col()
            .key(key)
            .items_center()
            .gap(10.0)
            .child(
                text(props.text.to_owned())
                    .key(format!("{key}-text"))
                    .font(tv::caption_style())
                    .color(Color::WHITE)
                    .text_shadow(1.0, 1.0, 2.0, Color::BLACK.alpha(0.85)),
            )
            .child(level_gauge(level));
        return side_layer(props.kind).child(gauge);
    }
    let card = col()
        .key(key)
        .items_center()
        .gap(12.0)
        .px(24.0)
        .py(16.0)
        .radius(tv::RADIUS_SHEET)
        .fill(Color::BLACK.alpha(0.72))
        .border(1.0, Color::WHITE.alpha(tv::OVERLAY_STROKE_ALPHA))
        .child(
            text(props.text.to_owned())
                .key(format!("{key}-text"))
                .font(tv::section_style())
                .color(Color::WHITE),
        );
    // 音量/亮度是左右拖动时的连续反馈：贴在对应那一侧、靠近操作的手，
    // 不压在画面正中挡住人物和字幕。其余提示（收藏成功等）仍居中。
    //
    // 侧向必须用横向容器：纵向容器的 justify_start 是「靠上」，
    // 会把卡片拉到顶部撑成一大块（真机上表现为灰卡压住标题、占地远超 1/3）。
    side_layer(props.kind).child(card)
}

/// 长按倍速提示：画面顶部居中一行小字（12.5sp），不带底色。
///
/// 居中而不是贴左上角：左上角是返回按钮的地盘，贴上去会被按钮压住看不见
/// （真机就踩过这个坑）。文案 key 仍是 `player-hud-speed-text`，
/// 外层 key 是 `player-hud-speed`。
fn speed_badge(label: &str) -> El {
    el().key("player-hud")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(
            row()
                .key("player-hud-speed")
                // 顶栏占顶部 12..84，压在它下面一点，任何布局都不与按钮打架。
                .absolute(0.0, super::topbar::TOPBAR_TOP + 60.0)
                .w_full()
                .justify_center()
                .child(
                    text(label.to_owned())
                        .key("player-hud-speed-text")
                        .font(tv::caption_style())
                        .color(Color::WHITE.alpha(0.9))
                        // 画面亮处也能看清：与字幕、弹幕同一套描影。
                        .text_shadow(1.0, 1.0, 2.0, Color::BLACK.alpha(0.85)),
                ),
        )
}

/// 侧向浮层的容器：亮度贴左、音量贴右，垂直居中；其余提示仍居中。
///
/// 必须用横向容器（row）：纵向容器的 `justify_start` 是「靠上」，
/// 会把内容拉到顶部撑成一大块（真机上表现为灰卡压住标题、占地远超 1/3）。
fn side_layer(kind: PlayerHudKind) -> El {
    let layer = row().key("player-hud").absolute(0.0, 0.0).w_full().h_full();
    match kind {
        PlayerHudKind::Brightness => layer.justify_start().items_center().pl(20.0),
        PlayerHudKind::Volume => layer.justify_end().items_center().pr(20.0),
        _ => layer.center(),
    }
}

/// 纵向等级条：4pt 宽、160pt 高的轨道，从底部向上填充——竖着看就是「剩多少」。
fn level_gauge(level: f32) -> El {
    col()
        .key("player-hud-bar")
        .w(4.0)
        .h(160.0)
        .radius(2.0)
        .fill(Color::WHITE.alpha(0.22))
        .justify_end()
        .child(
            row()
                .key("player-hud-fill")
                .w_full()
                .h_frac(level.clamp(0.0, 1.0))
                .radius(2.0)
                .fill(Color::WHITE),
        )
}

/// 中央播放键文案。
pub struct PlayerCenterPlay<'a> {
    pub label: &'a str,
}

/// 暂停在画面上时正中的 72pt 白色圆形播放键：点它切到播放。
pub fn center_play<S: PlayerHost>(props: &PlayerCenterPlay<'_>) -> El {
    el().key("player-center-play")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .child(
            el().w(72.0)
                .h(72.0)
                .radius(36.0)
                .fill(Color::WHITE.alpha(0.92))
                .hover_fill(Color::WHITE)
                .press_fill(Color::WHITE.alpha(0.82))
                .press_scale(crate::tv::PRESS_SCALE_ICON)
                .center()
                .role("button")
                .label(props.label.to_owned())
                .help(props.label.to_owned())
                .child(icons::play(Color::BLACK).w(36.0).h(36.0))
                .on_press(press::<S>(PlayerAction::Toggle)),
        )
}

/// 缓冲提示文案。
pub struct PlayerBuffering<'a> {
    pub label: &'a str,
}

/// 想播还没出帧时的居中缓冲层：主色点阵 spinner + 文案。
pub fn buffering(props: &PlayerBuffering<'_>, theme: &Theme) -> El {
    el().key("player-buffering")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .child(
            col()
                .items_center()
                .gap(12.0)
                .child(crate::loading_indicator(theme))
                .child(
                    text(props.label.to_owned())
                        .key("player-buffering-text")
                        .font(tv::label_style())
                        .color(Color::WHITE.alpha(0.86)),
                ),
        )
}
