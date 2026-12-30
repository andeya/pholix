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
pub fn hud(props: &PlayerHud<'_>) -> El {
    let key = props.kind.key();
    let mut card = col()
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
    if let Some(level) = props.level {
        card = card.child(level_bar(level));
    }
    el().key("player-hud")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .child(card)
}

/// 亮度/音量等级条：180pt 轨道 + 0..1 白色填充。
fn level_bar(level: f32) -> El {
    row()
        .key("player-hud-bar")
        .w(180.0)
        .h(4.0)
        .radius(2.0)
        .fill(Color::WHITE.alpha(0.24))
        .child(
            row()
                .key("player-hud-fill")
                .h_full()
                .w_frac(level.clamp(0.0, 1.0))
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
