//! 底部整屏浮层组件：统一容器、头部、可滚动内容与选项行。
//!
//! 播放器的字幕样式、弹幕样式、播放信息、片头片尾时长与「更多设置」共用同一套
//! 视觉规格，避免每个浮层各写一遍定位、动效与头部布局。

use rune::{Color, Curve, Easing, Edge, El, ScrollSpec, TextStyle, Transition, col, el, row, text};

use crate::{Tap, Theme, tv};

/// 底部滑入的整屏浮层：固定头部 + 内容区。
#[must_use]
pub fn sheet(key: &str, header: El, body: El, theme: &Theme) -> El {
    let pal = theme.tv();
    col()
        .key(key.to_owned())
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(pal.screen)
        .px(24.0)
        .pt(16.0)
        .pb(20.0)
        .gap(14.0)
        .transition(Transition::move_edge(Edge::Bottom))
        .transition_motion(
            Curve::tween(0.22, Easing::EASE_OUT),
            Curve::tween(0.16, Easing::EASE_IN),
        )
        .child(header)
        .child(body)
}

/// 浮层头部的关闭/返回胶囊：玻璃底、44pt 触摸高度。
#[must_use]
pub fn sheet_close(label: &str, key: &str, theme: &Theme, tap: Tap) -> El {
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
        .on_press(theme.press(tap))
}

/// 浮层头部：关闭/返回按钮、标题与可选右侧操作。
#[must_use]
pub fn sheet_header(
    key: &str,
    title_key: &str,
    title: &str,
    close: El,
    trailing: Option<El>,
    pal: tv::Palette,
) -> El {
    let mut header = row()
        .key(key.to_owned())
        .w_full()
        .items_center()
        .gap(12.0)
        .child(close)
        .child(
            text(title.to_owned())
                .key(title_key.to_owned())
                .grow(1.0)
                .min_w(0.0)
                .max_lines(1)
                .font(tv::section_style())
                .color(pal.ink),
        );
    if let Some(trailing) = trailing {
        header = header.child(trailing);
    }
    header
}

/// 浮层内的可滚动内容列：吃满剩余高度，内容多时在浮层内滚动。
#[must_use]
pub fn sheet_body(key: &str, gap: f32) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(gap)
        .scroll(ScrollSpec::default())
}

/// 浮层选项行：左侧固定宽标签 + 右侧可换行选项。
#[must_use]
pub fn sheet_option_row(key: &str, label: &str, options: El, pal: tv::Palette) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .items_center()
        .gap(12.0)
        .child(
            text(label.to_owned())
                .w(96.0)
                .font(tv::badge_style())
                .color(pal.ink_muted),
        )
        .child(options.grow(1.0).min_w(0.0))
}
