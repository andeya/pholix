//! TV 视觉 token 与调色板：从的风格资源提取，作为页面视觉的单一来源。
//!
//! 取值依据：
//! - （black_XX / white_XX 透明度阶梯、#141218 底色）
//! - （4/8/28dp 圆角、1.5dp 白色焦点描边、12×8 内边距）
//! - （24dp 页边距、24sp 标题/分节、16/18sp 正文）
//! - （默认海报比例 0.75、列间距 16dp）
//!
//! 只有深色主题；浅色主题沿用同一组透明度阶梯，把白色换成墨色、黑色换成浅灰叠层。

use rune::{Color, TextStyle};

/// 页面左右/上下边距（的 24dp）。
pub const PAGE_PAD: f32 = 24.0;
/// 手机竖屏边距（保留原设计系统的 16pt，避免窄屏被 24pt 挤爆）。
pub const PAGE_PAD_COMPACT: f32 = 16.0;
/// 页面内容与分节之间的纵向间距。
pub const PAGE_GAP: f32 = 16.0;
/// 行/标签/小方块圆角（的 4dp）。
pub const RADIUS_ITEM: f32 = 4.0;
/// 海报卡/封面/浮层圆角（的 8dp）。
pub const RADIUS_CARD: f32 = 8.0;
/// 播放器底部控制面板与按钮圆角（的 28dp）。
pub const RADIUS_SHEET: f32 = 28.0;
/// 焦点描边宽度（的 1.5dp）。
pub const FOCUS_STROKE: f32 = 1.5;
/// 默认海报比例：宽 / 高（`Style.rect().getRatio() == 0.75`，3:4 竖版）。
pub const POSTER_ASPECT: f32 = 0.75;
/// TV 首页工具栏标志（`` 48dp）。
pub const LOGO_SIZE: f32 = 48.0;

/// 风格调色板：深色用的黑/白透明度阶梯，浅色为其反相变体。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// 是否深色外观。
    pub dark: bool,
    /// 主文字（深色白色；浅色墨色）。
    pub ink: Color,
    /// 次要文字。
    pub ink_muted: Color,
    /// 弱化文字。
    pub ink_faint: Color,
    /// 普通元素底色（浅色 5% 墨色叠层）。
    pub fill_normal: Color,
    /// 聚焦/激活元素底色。
    pub fill_focus: Color,
    /// 选中但未聚焦入口的底色（的 `black_40`）。
    pub fill_active: Color,
    /// 焦点描边（浅色用墨色保证对比度）。
    pub stroke_focus: Color,
    /// 普通描边。
    pub stroke_soft: Color,
    /// 封面备注角标底色（的半透明黑）。
    pub badge: Color,
    /// 年份角标底色。
    pub badge_year: Color,
    /// 站点角标底色。
    pub badge_site: Color,
    /// 底部控制面板底色（的 `` 近似值）。
    pub sheet: Color,
    /// 顶部遮罩（的 `black_90`）。
    pub scrim_top: Color,
    /// 窗口底色（ #141218）。
    pub screen: Color,
    /// 覆盖在封面/画面上的文字颜色（角标始终白字）。
    pub on_badge: Color,
    /// 错误/危险提示色（深色柔和红，浅色深红；仅用于错误状态，不参与常规页面）。
    pub danger: Color,
    /// 指针悬停时的填充色（桌面/Web 鼠标反馈；触屏与遥控器不触发）。
    pub fill_hover: Color,
    /// 主操作按钮填充色（深色白底黑字，浅色墨底白字）。
    pub primary: Color,
    /// 主操作按钮文字色。
    pub on_primary: Color,
}

impl Palette {
    /// 按外观构造调色板；参数与 [`crate::Theme::new`] 一致。
    #[must_use]
    pub fn new(dark: bool) -> Self {
        if dark {
            let white = Color::WHITE;
            let black = Color::BLACK;
            Self {
                dark,
                ink: white,
                ink_muted: white.alpha(0.80),
                ink_faint: white.alpha(0.60),
                fill_normal: black.alpha(0.20),
                fill_focus: black.alpha(0.40),
                fill_active: black.alpha(0.40),
                stroke_focus: white,
                stroke_soft: white.alpha(0.30),
                badge: black.alpha(0.60),
                badge_year: black.alpha(0.60),
                badge_site: black.alpha(0.50),
                sheet: Color::srgb_u8(0x1c, 0x1b, 0x1f),
                scrim_top: black.alpha(0.90),
                screen: Color::srgb_u8(0x14, 0x12, 0x18),
                on_badge: white,
                danger: Color::srgb_u8(0xff, 0x8a, 0x80),
                fill_hover: white.alpha(0.10),
                primary: white,
                on_primary: Color::srgb_u8(0x14, 0x12, 0x18),
            }
        } else {
            let ink = Color::srgb_u8(0x18, 0x16, 0x1c);
            let black = Color::BLACK;
            Self {
                dark,
                ink,
                ink_muted: ink.alpha(0.72),
                ink_faint: ink.alpha(0.56),
                fill_normal: black.alpha(0.05),
                fill_focus: black.alpha(0.10),
                fill_active: black.alpha(0.12),
                stroke_focus: ink,
                stroke_soft: ink.alpha(0.24),
                badge: black.alpha(0.72),
                badge_year: black.alpha(0.72),
                badge_site: black.alpha(0.64),
                sheet: Color::WHITE,
                scrim_top: black.alpha(0.60),
                screen: Color::srgb_u8(0xf6, 0xf5, 0xf8),
                on_badge: Color::WHITE,
                danger: Color::srgb_u8(0xb3, 0x26, 0x1e),
                fill_hover: black.alpha(0.12),
                primary: ink,
                on_primary: Color::WHITE,
            }
        }
    }

    /// 普通/聚焦元素（行、标签、方块）的填充色。
    #[must_use]
    pub fn item_fill(self, selected: bool) -> Color {
        if selected {
            self.fill_focus
        } else {
            self.fill_normal
        }
    }

    /// 焦点描边宽度：选中才描边。
    #[must_use]
    pub fn focus_width(selected: bool) -> f32 {
        if selected { FOCUS_STROKE } else { 0.0 }
    }
}

/// 页面/工具栏标题：24sp。
#[must_use]
pub fn title_style() -> TextStyle {
    TextStyle::new(24.0, 700.0)
}

/// 分节标题：24sp。
#[must_use]
pub fn section_style() -> TextStyle {
    TextStyle::new(24.0, 600.0)
}

/// 正文/标签：16sp。
#[must_use]
pub fn body_style() -> TextStyle {
    TextStyle::new(16.0, 400.0)
}

/// 说明文字：14sp。
#[must_use]
pub fn label_style() -> TextStyle {
    TextStyle::new(14.0, 400.0)
}

/// 设置行标签：18sp。
#[must_use]
pub fn setting_style() -> TextStyle {
    TextStyle::new(18.0, 400.0)
}

/// 海报名称条：16sp 居中。
#[must_use]
pub fn card_name_style() -> TextStyle {
    TextStyle::new(16.0, 500.0)
}

/// 封面角标：14sp 单行；卡片较小时降为 12sp 保持不挤占封面。
#[must_use]
pub fn badge_style() -> TextStyle {
    TextStyle::new(12.0, 500.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_palette_matches_the_tv_transparency_ladder() {
        let tv = Palette::new(true);
        assert_eq!(tv.ink, Color::WHITE);
        assert_eq!(tv.fill_normal, Color::BLACK.alpha(0.20));
        assert_eq!(tv.fill_focus, Color::BLACK.alpha(0.40));
        assert_eq!(Palette::focus_width(true), FOCUS_STROKE);
        assert_eq!(Palette::focus_width(false), 0.0);
    }

    #[test]
    fn light_palette_keeps_ink_and_focus_readable() {
        let tv = Palette::new(false);
        assert!(!tv.dark);
        assert_ne!(tv.ink, Color::WHITE);
        assert_ne!(tv.stroke_focus, Color::WHITE);
        assert!(tv.fill_focus.a > tv.fill_normal.a, "聚焦叠层应比普通更明显");
        assert_eq!(tv.on_badge, Color::WHITE);
    }
}
