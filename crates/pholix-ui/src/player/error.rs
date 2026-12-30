//! 舞台错误面板：错误说明 + 可选进度圈 + 重试 / 切换线路 / 返回。
//!
//! 换源在途（`switching`）时只显示进度圈与返回按钮；没有可换线路时隐藏
//! 「切换线路」。按钮动作经 [`PlayerAction`] 发给宿主，宿主不依赖本组件状态。

use rune::{Align, Color, El, TextStyle, col, el, row, text};

use super::{PlayerAction, PlayerHost, press};
use crate::Theme;
use crate::tv;

/// 错误面板按钮文案。
pub struct PlayerErrorLabels<'a> {
    pub retry: &'a str,
    pub switch_source: &'a str,
    pub back: &'a str,
}

/// 错误面板一帧输入。
pub struct PlayerError<'a> {
    /// 错误说明（多行居中）。
    pub message: &'a str,
    /// 正在自动切换线路：只显示进度圈与返回按钮。
    pub switching: bool,
    /// 是否提供「切换线路」按钮（无剧集详情、直播或候选已耗尽时隐藏）。
    pub can_switch_source: bool,
    pub labels: &'a PlayerErrorLabels<'a>,
}

/// 渲染错误面板（整块 key `player-error-panel`，不含外侧定位层）。
///
/// - 切换线路中只画 [`crate::loading_indicator`]（key `loading-spinner`）与返回；
/// - 正常错误画「重试」（[`PlayerAction::Retry`]）、可选「切换线路」
///   （[`PlayerAction::SwitchSource`]）与「返回」（[`PlayerAction::Back`]）；
/// - 文案 key `player-error-text`；按钮 key 依次为 `player-retry`、
///   `player-switch-source`、`player-error-back`。
pub fn error_panel<S: PlayerHost>(props: &PlayerError<'_>, theme: &Theme) -> El {
    let mut panel = col()
        .key("player-error-panel")
        .items_center()
        .gap(12.0)
        .px(24.0)
        .py(20.0)
        .max_w(520.0)
        .radius(tv::RADIUS_SHEET)
        .fill(Color::BLACK.alpha(0.72))
        .border(1.0, Color::WHITE.alpha(0.18));
    if props.switching {
        panel = panel.child(crate::loading_indicator(theme));
    }
    panel = panel.child(
        text(props.message.to_owned())
            .key("player-error-text")
            .w_full()
            .wrap()
            .font(TextStyle::new(16.0, 600.0))
            .color(Color::WHITE)
            .align(Align::Center),
    );
    let mut actions = row().key("player-error-actions").gap(10.0).items_center();
    if !props.switching {
        actions = actions.child(primary_button::<S>(
            props.labels.retry,
            "player-retry",
            theme,
            PlayerAction::Retry,
        ));
        if props.can_switch_source {
            actions = actions.child(glass_button::<S>(
                props.labels.switch_source,
                "player-switch-source",
                PlayerAction::SwitchSource,
            ));
        }
    }
    actions = actions.child(glass_button::<S>(
        props.labels.back,
        "player-error-back",
        PlayerAction::Back,
    ));
    panel.child(actions)
}

/// 玻璃态按钮（返回 / 切换线路）：半透明深底 + 亮描边，44pt 触摸高度。
fn glass_button<S: PlayerHost>(label: &str, key: &str, action: PlayerAction) -> El {
    el().key(key.to_owned())
        .h(44.0)
        .px(14.0)
        .radius(22.0)
        .fill(Color::BLACK.alpha(0.58))
        .border(1.0, Color::WHITE.alpha(0.36))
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

/// 主操作按钮（重试）：实心主色、44pt 高、22pt 全圆角。
fn primary_button<S: PlayerHost>(
    label: &str,
    key: &str,
    theme: &Theme,
    action: PlayerAction,
) -> El {
    let pal = theme.tv();
    el().key(key.to_owned())
        .h(44.0)
        .px(22.0)
        .radius(22.0)
        .fill(pal.primary)
        .hover(pal.primary.alpha(0.88))
        .press(pal.primary.alpha(0.88))
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            text(label.to_owned())
                .font(TextStyle::new(15.0, 700.0))
                .color(pal.on_primary)
                .max_lines(1),
        )
        .on_press(press::<S>(action))
}
