//! 舞台字幕层：贴舞台下缘居中的字幕文字，可加描边/阴影与半透明深色底条。
//!
//! 组件只画一帧字幕，不持有字幕轨或翻译状态；文案、字号档位、颜色档位、底条与
//! 边线都由宿主传入。

use rune::tok;
use rune::{Color, El, TextStyle, col, el, text};

use crate::tv;

/// 字幕层一帧的输入数据。
pub struct PlayerSubtitle<'a> {
    /// 字幕文本；空串时仍保留字幕节点，不占视觉空间。
    pub text: &'a str,
    /// 字号百分比 50..=200（相对 [`tv::caption_style`] 的字号）。
    pub size: u8,
    /// 已注册的外部字体族名；`None` 用内置字体。
    pub family: Option<&'a str>,
    /// 颜色档位：0 白、1 黄、2 绿、3 蓝。
    pub color: u8,
    /// 是否在文字外加半透明深色底条。
    pub background: bool,
    /// 边线档位：0 无、1 描边、2 阴影、3 描边+阴影。
    pub edge: u8,
    /// 字幕距舞台底部的留白（pt，夹到 0..=120）。
    pub bottom: f32,
}

/// 字幕字号百分比到 Rune 文本样式（缩放档位）。
///
/// `family` 为已注册的外部字体族名；`None` 用内置字体。
pub fn text_style(size: u8, family: Option<&str>) -> TextStyle {
    let mut style = tv::caption_style();
    style.size *= f32::from(size.clamp(50, 200)) / 100.0;
    if let Some(family) = family {
        style = style.family(tok::Family::intern(family));
    }
    style
}

/// 字幕文字颜色档位 → 颜色（0 白、1 黄、2 绿、3 蓝）。
pub fn text_color(index: u8) -> Color {
    match index {
        1 => Color::srgb_u8(0xff, 0xe0, 0x82),
        2 => Color::srgb_u8(0xaa, 0xff, 0xbe),
        3 => Color::srgb_u8(0xaa, 0xd7, 0xff),
        _ => Color::WHITE,
    }
}

/// 字幕层：绝对铺满舞台、贴底居中的字幕文字块（整层 key `player-subtitle-layer`）。
///
/// 文字节点 key `player-subtitle`；开启背景时外包一层 key `player-subtitle-bg` 的
/// 10×4pt 深色圆角底条。宿主把返回的 `El` 作为舞台子节点即可叠在画面上方。
pub fn subtitle(props: &PlayerSubtitle<'_>) -> El {
    let style = text_style(props.size, props.family);
    let mut label = text(props.text.to_owned())
        .key("player-subtitle")
        .font(style)
        .color(text_color(props.color));
    if props.edge == 1 || props.edge == 3 {
        label = label.text_stroke(2.0, Color::BLACK.alpha(0.9));
    }
    if props.edge == 2 || props.edge == 3 {
        label = label.text_shadow(1.5, 1.5, 3.0, Color::BLACK.alpha(0.85));
    }
    let content = if props.background {
        el().key("player-subtitle-bg")
            .px(12.0)
            .py(4.0)
            .radius(6.0)
            .fill(Color::BLACK.alpha(0.62))
            .child(label)
    } else {
        label
    };
    col()
        .key("player-subtitle-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_end()
        .items_center()
        .pb(props.bottom.clamp(0.0, 120.0))
        .child(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_follows_the_size_setting() {
        let normal = text_style(100, None);
        assert!((normal.size - tv::caption_style().size).abs() < f32::EPSILON);
        assert_eq!(normal.family, tok::Family::Sans);
        let large = text_style(175, None);
        assert!((large.size - tv::caption_style().size * 1.75).abs() < 1e-6);
        assert!((text_style(200, None).size - tv::caption_style().size * 2.0).abs() < 1e-6);
        assert!((text_style(0, None).size - tv::caption_style().size * 0.5).abs() < 1e-6);
        assert_eq!(large.weight, tv::caption_style().weight);
        let custom = text_style(100, Some("思源黑体"));
        assert_eq!(custom.family, tok::Family::Named("思源黑体"));
    }

    #[test]
    fn color_tiers_map_to_the_palette() {
        assert_eq!(text_color(0), Color::WHITE);
        assert_eq!(text_color(1), Color::srgb_u8(0xff, 0xe0, 0x82));
        assert_eq!(text_color(2), Color::srgb_u8(0xaa, 0xff, 0xbe));
        assert_eq!(text_color(3), Color::srgb_u8(0xaa, 0xd7, 0xff));
        assert_eq!(text_color(99), Color::WHITE, "越界回退白色");
    }
}
