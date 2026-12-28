//! TV 视觉 token 与调色板：全产品颜色、圆角、字号与间距的单一来源。
//!
//! 取值依据：
//! - （black_XX / white_XX 透明度阶梯、#141218 底色）
//! - （4/8/28dp 圆角、1.5dp 白色焦点描边、12×8 内边距）
//! - （24dp 页边距、24sp 标题/分节、16/18sp 正文）
//! - （默认海报比例 0.75、列间距 16dp）
//!
//! 深色以的黑/白透明度阶梯为底，浅色为其反相变体；两套外观共用同一组语义角色：
//! - 文本：`ink` / `ink_muted` / `ink_faint`；
//! - 表面：`screen`（页面底）/ `sheet`（侧栏、导航、浮层）；
//! - 中性填充：`fill_normal` / `fill_hover` / `fill_active` / `fill_focus`（选中）；
//! - 描边：`stroke_soft`（常态）/ `stroke_focus`（选中与焦点，取品牌主色）；
//! - 品牌主色：`primary` / `on_primary`（主操作、选中标签与表格格、进度、加载指示）；
//! - 语义：`danger`（错误与破坏性操作）；
//! - 封面叠加：`badge*` / `on_badge` / `scrim_top`（始终压在画面/封面上，深浅一致）。
//!
//! 选中态的统一规则：中性加浓底（`fill_focus`）+ 主色描边（`stroke_focus`）；
//! 实心主色只用于主操作、选中标签/单元格与进度。

use rune::{Color, TextStyle};

/// 页面左右/上下边距（的 24dp）。
pub const PAGE_PAD: f32 = 24.0;
/// 手机竖屏边距（保留原设计系统的 16pt，避免窄屏被 24pt 挤爆）。
pub const PAGE_PAD_COMPACT: f32 = 16.0;
/// 页面内容与分节之间的纵向间距。
pub const PAGE_GAP: f32 = 16.0;
/// 小角标、封面小标签的圆角。
pub const RADIUS_XS: f32 = 6.0;
/// 行/列表项/菜单项圆角。
pub const RADIUS_ITEM: f32 = 8.0;
/// 卡片、封面、导航项、表格外框与面板圆角。
pub const RADIUS_CARD: f32 = 12.0;
/// 空态卡、底部浮层等大面板圆角。
pub const RADIUS_SHEET: f32 = 20.0;
/// 胶囊圆角：按钮、标签、输入框（高度的一半以上，实际渲染为两端半圆）。
pub const RADIUS_PILL: f32 = 999.0;
/// 焦点描边宽度（的 1.5dp）。
pub const FOCUS_STROKE: f32 = 1.5;
/// 默认海报比例：宽 / 高（`Style.rect().getRatio() == 0.75`，3:4 竖版）。
pub const POSTER_ASPECT: f32 = 0.75;
/// TV 首页工具栏标志（`` 48dp）。
pub const LOGO_SIZE: f32 = 48.0;

/// 深色外观的品牌主色：在 #141218 底上足够亮，配深色文字。
fn accent_dark() -> Color {
    Color::srgb_u8(0x8f, 0xa3, 0xff)
}

/// 深色主色上的文字色。
fn on_accent_dark() -> Color {
    Color::srgb_u8(0x10, 0x13, 0x2a)
}

/// 浅色外观的品牌主色：在 #f6f5f8 底上达到正文对比度，配白字。
fn accent_light() -> Color {
    Color::srgb_u8(0x44, 0x56, 0xe5)
}

/// 调色板：深色/浅色各一套，语义角色一致。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// 是否深色外观。
    pub dark: bool,
    /// 主文字。
    pub ink: Color,
    /// 次要文字（副标题、说明）。
    pub ink_muted: Color,
    /// 弱化文字（提示、表头、占位）。
    pub ink_faint: Color,
    /// 普通元素底色（行、标签、输入框）。
    pub fill_normal: Color,
    /// 指针悬停时的填充色（桌面/Web 鼠标反馈；触屏与遥控器不触发）。
    pub fill_hover: Color,
    /// 展开/按下态填充色。
    pub fill_active: Color,
    /// 选中但未实心强调的元素底色（行、导航项、标签）。
    pub fill_focus: Color,
    /// 普通描边（输入框、标签、卡片、表格外框）。
    pub stroke_soft: Color,
    /// 焦点/选中描边：品牌主色。
    pub stroke_focus: Color,
    /// 品牌主色：主操作按钮、选中标签与表格格、进度条、加载指示。
    pub primary: Color,
    /// 主色上的文字色。
    pub on_primary: Color,
    /// 错误/危险提示色（仅用于错误状态与破坏性操作）。
    pub danger: Color,
    /// 封面备注角标底色（压在画面上，深浅一致）。
    pub badge: Color,
    /// 年份角标底色。
    pub badge_year: Color,
    /// 站点/来源角标底色。
    pub badge_site: Color,
    /// 覆盖在封面/画面上的文字颜色（角标始终白字）。
    pub on_badge: Color,
    /// 侧栏、导航、浮层等表面底色。
    pub sheet: Color,
    /// 顶部遮罩（的 `black_90`）。
    pub scrim_top: Color,
    /// 页面底色（ #141218）。
    pub screen: Color,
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
                ink_muted: white.alpha(0.78),
                ink_faint: white.alpha(0.56),
                fill_normal: white.alpha(0.06),
                fill_hover: white.alpha(0.10),
                fill_active: white.alpha(0.14),
                fill_focus: white.alpha(0.12),
                stroke_soft: white.alpha(0.14),
                stroke_focus: accent_dark(),
                primary: accent_dark(),
                on_primary: on_accent_dark(),
                danger: Color::srgb_u8(0xff, 0x8a, 0x80),
                badge: black.alpha(0.62),
                badge_year: black.alpha(0.62),
                badge_site: black.alpha(0.58),
                on_badge: white,
                sheet: Color::srgb_u8(0x1c, 0x1b, 0x1f),
                scrim_top: black.alpha(0.90),
                screen: Color::srgb_u8(0x14, 0x12, 0x18),
            }
        } else {
            let ink = Color::srgb_u8(0x18, 0x16, 0x1c);
            let black = Color::BLACK;
            Self {
                dark,
                ink,
                ink_muted: ink.alpha(0.72),
                ink_faint: ink.alpha(0.56),
                fill_normal: black.alpha(0.04),
                fill_hover: black.alpha(0.07),
                fill_active: black.alpha(0.10),
                fill_focus: black.alpha(0.08),
                stroke_soft: ink.alpha(0.14),
                stroke_focus: accent_light(),
                primary: accent_light(),
                on_primary: Color::WHITE,
                danger: Color::srgb_u8(0xb3, 0x26, 0x1e),
                badge: black.alpha(0.72),
                badge_year: black.alpha(0.72),
                badge_site: black.alpha(0.64),
                on_badge: Color::WHITE,
                sheet: Color::WHITE,
                scrim_top: black.alpha(0.60),
                screen: Color::srgb_u8(0xf6, 0xf5, 0xf8),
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

/// 页面/工具栏标题：24sp 粗体。
#[must_use]
pub fn title_style() -> TextStyle {
    TextStyle::new(24.0, 700.0)
}

/// 分节标题（首页货架、详情「线路/剧集」、空态标题）：18sp 半粗，弱于页面标题。
#[must_use]
pub fn section_style() -> TextStyle {
    TextStyle::new(18.0, 600.0)
}

/// 正文/列表行：16sp。
#[must_use]
pub fn body_style() -> TextStyle {
    TextStyle::new(16.0, 400.0)
}

/// 说明文字：14sp。
#[must_use]
pub fn label_style() -> TextStyle {
    TextStyle::new(14.0, 400.0)
}

/// 小字说明（对话框正文、播放页面板说明）：13sp。
#[must_use]
pub fn caption_style() -> TextStyle {
    TextStyle::new(13.0, 400.0)
}

/// 时间分组标题（历史/收藏按天、按月分组）：14sp 半粗。
#[must_use]
pub fn group_style() -> TextStyle {
    TextStyle::new(14.0, 600.0)
}

/// 设置行标签：16sp，与正文同号、靠值弱化区分层级。
#[must_use]
pub fn setting_style() -> TextStyle {
    TextStyle::new(16.0, 400.0)
}

/// 海报名称条：15sp 半粗。
#[must_use]
pub fn card_name_style() -> TextStyle {
    TextStyle::new(15.0, 600.0)
}

/// 封面角标/表头小字：12sp。
#[must_use]
pub fn badge_style() -> TextStyle {
    TextStyle::new(12.0, 500.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_palette_uses_elevated_fills_and_the_brand_accent() {
        let tv = Palette::new(true);
        assert_eq!(tv.ink, Color::WHITE);
        assert_eq!(tv.fill_normal, Color::WHITE.alpha(0.06));
        assert!(tv.fill_focus.a > tv.fill_normal.a, "选中叠层应比普通更明显");
        assert_eq!(tv.primary, accent_dark());
        assert_eq!(tv.stroke_focus, tv.primary, "焦点描边取品牌主色");
        assert_eq!(Palette::focus_width(true), FOCUS_STROKE);
        assert_eq!(Palette::focus_width(false), 0.0);
    }

    #[test]
    fn light_palette_keeps_ink_and_focus_readable() {
        let tv = Palette::new(false);
        assert!(!tv.dark);
        assert_ne!(tv.ink, Color::WHITE);
        assert_eq!(tv.primary, accent_light());
        assert_eq!(tv.stroke_focus, tv.primary, "焦点描边取品牌主色");
        assert!(tv.fill_focus.a > tv.fill_normal.a, "选中叠层应比普通更明显");
        assert_eq!(tv.on_badge, Color::WHITE);
    }

    #[test]
    fn radius_scale_is_ordered() {
        const { assert!(RADIUS_XS < RADIUS_ITEM) };
        const { assert!(RADIUS_ITEM < RADIUS_CARD) };
        const { assert!(RADIUS_CARD < RADIUS_SHEET) };
        const { assert!(RADIUS_PILL > RADIUS_SHEET) };
    }
}
