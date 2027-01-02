//! 底部整屏浮层组件：统一容器、头部、可滚动内容与选项行。
//!
//! 播放器的字幕样式、弹幕样式、播放信息、片头片尾时长与「更多设置」共用同一套
//! 视觉规格，避免每个浮层各写一遍定位、动效与头部布局。

use rune::{Curve, Easing, Edge, El, ScrollSpec, Transition, col, el, row, text};

use crate::{Tap, Theme, tv};

/// 底部滑入的整屏浮层：固定头部 + 内容区，只能用关闭按钮收起。
#[must_use]
pub fn sheet(key: &str, header: El, body: El, theme: &Theme) -> El {
    sheet_col(key, header, body, theme)
}

/// 同 [`sheet`]，但点浮层自身没有被子元素吃掉的空白处也会收起——用户不必先找到关闭按钮。
///
/// 子元素（按钮、选项行）自己处理点击，不会冒泡成「关闭」。
#[must_use]
pub fn sheet_with_dismiss(key: &str, header: El, body: El, theme: &Theme, dismiss: Tap) -> El {
    sheet_col(key, header, body, theme).on_press(theme.press(dismiss))
}

fn sheet_col(key: &str, header: El, body: El, theme: &Theme) -> El {
    let pal = theme.tv();
    col()
        .key(key.to_owned())
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(pal.screen)
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(16.0)
        .transition(Transition::move_edge(Edge::Bottom))
        .transition_motion(
            Curve::tween(tv::MOTION_SHEET_ENTER, Easing::EASE_OUT),
            Curve::tween(tv::MOTION_SHEET_EXIT, Easing::EASE_IN),
        )
        .child(header)
        .child(body)
}

/// 浮层头部的关闭按钮：40pt 圆形底 + 矢量叉号（透明热区补到 44pt），文案只做无障碍标签。
#[must_use]
pub fn sheet_close(label: &str, key: &str, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    sheet_icon_close(crate::icons::close(18.0, pal.ink), label, key, theme, tap)
}

/// 抽屉浮层：浮在页面上、不挤占主内容。竖屏从底部弹出（拇指够得到），
/// 横屏从右侧弹出（画面主体留在左边）。点抽屉外的空白处收起。
#[must_use]
pub fn drawer(key: &str, header: El, body: El, theme: &Theme) -> El {
    let pal = theme.tv();
    let (window_w, window_h) = rune::memo::window_size().unwrap_or((960.0, 600.0));
    let landscape = window_w > window_h;
    let margin = 12.0;
    // 横屏抽屉要放得下剧集表格的 44pt 触摸目标：420pt 会把格子压到 37pt
    // （无障碍审计会报 SmallTarget），按屏宽放宽到 520pt 封顶。
    let panel_w = if landscape {
        (window_w * 0.42).clamp(420.0, 520.0)
    } else {
        (window_w - margin * 2.0).max(0.0)
    };
    let panel = col()
        .key(key.to_owned())
        .w(panel_w)
        // 必须给定高度：只给 max_h 时，内部的 grow + scroll 正文会塌成 0 高。
        .h((window_h * 0.72).max(220.0))
        .gap(12.0)
        .px(20.0)
        .pt(12.0)
        .pb(20.0)
        .radius(tv::RADIUS_SHEET)
        .fill(pal.sheet)
        .border(1.0, pal.stroke_soft)
        .child(header)
        .child(body);
    // 半透明遮罩：抽屉是临时工具，画面仍要看得见。
    let layer = col()
        .key(format!("{key}-layer"))
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(rune::Color::BLACK.alpha(0.55))
        .px(margin)
        .py(margin);
    let layer = if landscape {
        layer.justify_center().items_end()
    } else {
        layer.justify_end().items_center()
    };
    layer.child(panel)
}

/// 浮层头部的返回按钮：40pt 圆形底 + 矢量返回箭头（透明热区补到 44pt）。
#[must_use]
pub fn sheet_back(label: &str, key: &str, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    sheet_icon_close(crate::icons::back_at(18.0, pal.ink), label, key, theme, tap)
}

fn sheet_icon_close(icon: El, label: &str, key: &str, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    el().key(key.to_owned())
        .w(40.0)
        .h(40.0)
        .radius(20.0)
        .hit_slop(tv::touch_slop(40.0))
        .fill(pal.fill_normal)
        .hover(pal.fill_hover)
        .press(pal.fill_active)
        .press_scale(crate::tv::PRESS_SCALE_ICON)
        .border(1.0, pal.stroke_control)
        .center()
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .child(icon)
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

/// 带标题的浮层骨架：标题、右上角关闭、可选的头部附加动作、可滚动正文。
/// 首页的范围/筛选抽屉与播放器的各个面板共用，标题、关闭按钮与标题 key 都按 `key` 派生
/// （`{key}-title`、`{key}-close`），无障碍审计与测试按这两个 key 定位。
#[must_use]
pub fn titled_sheet(
    key: &str,
    title: &str,
    close: Tap,
    trailing: Option<El>,
    body: El,
    theme: &Theme,
) -> El {
    let pal = theme.tv();
    let header = sheet_header(
        key,
        &format!("{key}-title"),
        title,
        sheet_close(
            crate::t!("app.close"),
            &format!("{key}-close"),
            theme,
            close,
        ),
        trailing,
        pal,
    );
    sheet(key, header, body, theme)
}

/// 键盘焦点框：把一行或一组内容包起来，聚焦时描边；内边距固定，焦点移动时布局不跳。
#[must_use]
pub fn focus_ring(key: &str, focused: bool, content: El, pal: tv::Palette) -> El {
    let ring = el()
        .key(key.to_owned())
        .w_full()
        .px(10.0)
        .py(10.0)
        .radius(tv::RADIUS_CARD);
    if focused {
        ring.border(tv::FOCUS_STROKE, pal.stroke_focus)
            .child(content)
    } else {
        ring.child(content)
    }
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
