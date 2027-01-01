//! TV 视觉 token 与调色板：全产品颜色、圆角、字号、间距、投影与动效的单一来源。
//!
//! 设计参数不是「定理」，而是明确命名、可测试、按场景选用的行业常见做法：
//! - **间距**：4pt 基线、8pt 主节奏（2/4/8/12/16/24/32/48/64）；4/8 网格是 Apple HIG 与
//!   Material 的通行做法，长段留白取阶梯上端；
//! - **字号**：六级命名阶梯（角标 10 / 小字 12.5 / 标签 14 / 正文 16 / 分节 20 / 标题 26），
//!   行高 1.3–1.5 倍并取整到 0.5pt；相邻步长 1.12–1.30，是实用混合阶梯而非单一公式；
//! - **圆角**：8 / 12 / 16 / 24（`RADIUS_XS/ITEM/CARD/SHEET`）四档 4pt 栅格 + 无限胶囊；
//!   嵌套圆角按同心公式 `r内 = r外 − 内边距`（见 [`concentric`]），不靠逐级倍数；
//! - **比例**：封面 3:4（0.75）、舞台 16:9、圆形控件盒与图标 2:1（40/20）；
//! - **描边**：控件边界 `stroke_control` 对页面/表面 ≥3:1（WCAG 1.4.11），焦点描边 2pt 品牌主色；
//! - **投影与动效**：见 [`SHADOW_*`] 与 [`MOTION_*`] token，时长与缓动集中在底部常量。
//!
//! 24pt 页边距、26pt 页面标题、20pt 分节、16pt 正文；列间距 16pt。
//!
//! 深色以黑/白透明度阶梯为底，浅色为其反相变体；两套外观共用同一组语义角色：
//! - 文本：`ink` / `ink_muted` / `ink_faint`（对页面/卡片/侧栏 ≥4.5:1，WCAG 1.4.3）；
//! - 表面：`screen`（页面底）/ `sheet`（侧栏、导航、浮层）/ `surface`（卡片组）；
//! - 中性填充：`fill_normal` / `fill_hover` / `fill_active` / `fill_focus`（选中）；
//! - 描边：`stroke_soft`（装饰性边）/ `stroke_control`（可交互控件边界 ≥3:1）/
//!   `hairline`（更轻的分隔线）/ `stroke_focus`（选中与焦点）/ `overlay_stroke`（压在画面上的控件描边）；
//! - 品牌主色：`primary` / `on_primary`（主操作、选中标签与表格格、进度、加载指示）；
//! - 语义：`danger`（错误与破坏性操作）；
//! - 投影：`shadow`（卡片与浮层的柔和投影，偏移/模糊取 [`SHADOW_*`]）；
//! - 封面叠加：`badge*` / `on_badge` / `scrim_top`（始终压在画面/封面上，深浅一致）。
//!
//! 选中态的统一规则：中性加浓底（`fill_focus`）+ 主色描边（`stroke_focus`）；
//! 实心主色只用于主操作、选中标签/单元格与进度。
//!
//! 可点元素的最小热区见 [`TOUCH_MIN`]（44pt）：小于 44pt 的视觉控件用透明 `hit_slop`
//! 扩到 44pt，不改变布局与绘制（见 [`touch_slop`]）。

use rune::{Color, TextStyle};

/// 4pt 基线上的间距阶梯：2（光学微调）/4/8/12/16/24/32/48/64。
/// 4/8 网格与 8/16/24/32 主节奏对齐主流平台（Apple HIG、Material）的通行间距。
pub const SPACE_HALF: f32 = 2.0;
/// 4pt：紧邻图标与文字的最小间距。
pub const SPACE_1: f32 = 4.0;
/// 8pt：栅格主键线、紧凑控件间距。
pub const SPACE_2: f32 = 8.0;
/// 12pt：表单行与小组间距。
pub const SPACE_3: f32 = 12.0;
/// 16pt：标准内容间距。
pub const SPACE_4: f32 = 16.0;
/// 24pt：页面边距与分节间距。
pub const SPACE_5: f32 = 24.0;
/// 32pt：大块留白。
pub const SPACE_6: f32 = 32.0;
/// 48pt：页面级留白。
pub const SPACE_7: f32 = 48.0;
/// 64pt：空态与主视觉留白。
pub const SPACE_8: f32 = 64.0;
/// 页面左右/上下边距（24dp = 6×4）。
pub const PAGE_PAD: f32 = 24.0;
/// 手机竖屏边距（16pt，4×4，避免窄屏被 24pt 挤爆）。
pub const PAGE_PAD_COMPACT: f32 = 16.0;
/// 紧凑内容区与分节之间的纵向间距。
pub const PAGE_GAP: f32 = 16.0;
/// 桌面内容区与分节之间的纵向间距。
pub const SECTION_GAP: f32 = 24.0;
/// 小角标、封面小标签的圆角（8pt，4pt 栅格）。
/// 封面圆角 16 内缩 8 的角标取同心圆角 8（`concentric(RADIUS_CARD, 8)`）。
pub const RADIUS_XS: f32 = 8.0;
/// 行/列表项/菜单项圆角（12pt）；卡片组内缩 4 的选中行取同心圆角 12。
pub const RADIUS_ITEM: f32 = 12.0;
/// 卡片、封面、导航项、表格外框与面板圆角（16pt）。
pub const RADIUS_CARD: f32 = 16.0;
/// 底部浮层等大面板圆角（24pt）。
pub const RADIUS_SHEET: f32 = 24.0;
/// 胶囊圆角：按钮、标签、输入框（高度的一半以上，实际渲染为两端半圆）。
pub const RADIUS_PILL: f32 = 999.0;
/// 同心圆角公式：内层圆角 = 外层圆角 − 内边距（不小于 0）。
#[must_use]
pub const fn concentric(outer: f32, inset: f32) -> f32 {
    let r = outer - inset;
    if r > 0.0 { r } else { 0.0 }
}
/// 焦点/选中描边宽度（2pt，满足 WCAG 2.4.13 焦点外观的面积与 3:1 对比要求）。
pub const FOCUS_STROKE: f32 = 2.0;
/// 可点控件的最小触控热区边长（44pt，Apple HIG 的通行下限）。
pub const TOUCH_MIN: f32 = 44.0;
/// 视觉边长 `size` 的控件把指针热区补到 [`TOUCH_MIN`] 所需单边透明外扩量。
/// 配合 `El::hit_slop` / `El::hit_slop_xy` 使用：不改布局、绘制与无障碍边界。
#[must_use]
pub fn touch_slop(size: f32) -> f32 {
    ((TOUCH_MIN - size) * 0.5).max(0.0)
}
/// 压在画面/封面上的控件描边透明度（白 36%，对纯黑 ≥3:1）。
pub const OVERLAY_STROKE_ALPHA: f32 = 0.36;
/// 续播卡底部遮罩（`linear-gradient(π, …)`，自上而下）：`(位置, 黑色不透明度)`。
/// 标题/副标题只落在下段；按最坏情况（纯白封面）核算仍满足 WCAG AA。
pub const SCRIM_CARD: [(f32, f32); 3] = [(0.18, 0.0), (0.50, 0.55), (1.0, 0.94)];
/// 播放器顶栏遮罩：标题、元信息与按钮压在视频画面上，上重下轻。
pub const SCRIM_PLAYER_TOPBAR: [(f32, f32); 3] = [(0.0, 0.86), (0.62, 0.66), (1.0, 0.0)];
/// 播放器底栏遮罩：进度条、时间与主控压在视频画面上，下重上轻。
pub const SCRIM_PLAYER_DOCK: [(f32, f32); 4] =
    [(0.0, 0.28), (0.30, 0.62), (0.65, 0.84), (1.0, 0.95)];
/// 分段线性遮罩在位置 `t`（0 顶部 → 1 底部）的黑色不透明度。
#[must_use]
pub fn scrim_alpha_at(stops: &[(f32, f32)], t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let Some(&(first_t, first_a)) = stops.first() else {
        return 0.0;
    };
    if t <= first_t {
        return first_a;
    }
    for window in stops.windows(2) {
        let (t0, a0) = window[0];
        let (t1, a1) = window[1];
        if t <= t1 {
            let span = t1 - t0;
            return if span <= f32::EPSILON {
                a1
            } else {
                a0 + (a1 - a0) * (t - t0) / span
            };
        }
    }
    stops.last().map_or(first_a, |&(_, a)| a)
}
/// 把遮罩停靠点转成 `El::linear_gradient` 可用的黑色渐变色标。
#[must_use]
pub fn scrim_gradient(stops: &[(f32, f32)]) -> Vec<(f32, Color)> {
    stops
        .iter()
        .map(|&(pos, alpha)| (pos, Color::BLACK.alpha(alpha)))
        .collect()
}
/// 卡片投影：偏移 8 / 模糊 22。
pub const SHADOW_CARD: (f32, f32) = (8.0, 22.0);
/// 海报卡片投影：偏移 10 / 模糊 26。
pub const SHADOW_POSTER: (f32, f32) = (10.0, 26.0);
/// 主视觉投影：偏移 12 / 模糊 32。
pub const SHADOW_HERO: (f32, f32) = (12.0, 32.0);
/// 浮层/弹出投影：偏移 6 / 模糊 18。
pub const SHADOW_POPOVER: (f32, f32) = (6.0, 18.0);
/// 浮层入场时长（秒）：220ms，减速缓动。
pub const MOTION_SHEET_ENTER: f32 = 0.22;
/// 浮层出场时长（秒）：160ms，加速缓动。
pub const MOTION_SHEET_EXIT: f32 = 0.16;
/// 按压缩放：整行/大表面 0.995。
pub const PRESS_SCALE_SURFACE: f32 = 0.995;
/// 按压缩放：卡片与导航项 0.985。
pub const PRESS_SCALE_CARD: f32 = 0.985;
/// 按压缩放：按钮与胶囊 0.97。
pub const PRESS_SCALE_SOFT: f32 = 0.97;
/// 按压缩放：圆形图标按钮 0.92。
pub const PRESS_SCALE_ICON: f32 = 0.92;
/// 卡片悬停放大 1.02。
pub const HOVER_SCALE_CARD: f32 = 1.02;
/// 默认海报比例：宽 / 高（`Style.rect().getRatio() == 0.75`，3:4 竖版）。
pub const POSTER_ASPECT: f32 = 0.75;
/// 首页工具栏标志（40dp，与 40pt 圆形控件同高）。
pub const LOGO_SIZE: f32 = 40.0;
/// 可点标题右侧的展开箭头尺寸：与标题字高视觉齐平，不喧宾夺主。
pub const TOOLBAR_CHEVRON: f32 = 14.0;
/// 字号阶梯（六级命名）：角标 10sp。
pub const TYPE_BADGE: f32 = 10.0;
/// 小字说明 12.5sp（0.5pt 取整保留既有排版密度）。
pub const TYPE_CAPTION: f32 = 12.5;
/// 标签/说明 14sp。
pub const TYPE_LABEL: f32 = 14.0;
/// 正文 16sp（可读性基线）。
pub const TYPE_BODY: f32 = 16.0;
/// 分节标题 20sp。
pub const TYPE_SECTION: f32 = 20.0;
/// 页面标题 26sp。
pub const TYPE_TITLE: f32 = 26.0;

/// 深色外观的品牌主色：在 #0b0b0f 底上足够亮，配深色文字。
fn accent_dark() -> Color {
    Color::srgb_u8(0x8e, 0xa4, 0xff)
}

/// 深色主色上的文字色。
fn on_accent_dark() -> Color {
    Color::srgb_u8(0x0e, 0x11, 0x26)
}

/// 浅色外观的品牌主色：在 #f6f5f8 底上达到正文对比度，配白字。
fn accent_light() -> Color {
    Color::srgb_u8(0x40, 0x50, 0xe0)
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
    /// 装饰性描边（卡片外框、分隔、非交互面板）。
    pub stroke_soft: Color,
    /// 可交互控件边界（输入框、按钮、标签、分段控件）：对页面/表面 ≥3:1（WCAG 1.4.11）。
    pub stroke_control: Color,
    /// 焦点/选中描边：品牌主色（对页面/表面 ≥3:1）。
    pub stroke_focus: Color,
    /// 压在画面/封面上的控件描边（深浅一致，白 36%，对纯黑 ≥3:1）。
    pub overlay_stroke: Color,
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
    /// 卡片组/列表容器的抬升表面。
    pub surface: Color,
    /// 更轻的分隔线（表格内线、分组行间隔）。
    pub hairline: Color,
    /// 卡片与浮层的柔和投影色。
    pub shadow: Color,
    /// 顶部遮罩（`black_90`）。
    pub scrim_top: Color,
    /// 页面底色。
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
                ink_muted: white.alpha(0.70),
                ink_faint: white.alpha(0.52),
                fill_normal: white.alpha(0.055),
                fill_hover: white.alpha(0.10),
                fill_active: white.alpha(0.16),
                fill_focus: white.alpha(0.11),
                stroke_soft: white.alpha(0.10),
                stroke_control: white.alpha(0.36),
                stroke_focus: accent_dark(),
                overlay_stroke: white.alpha(OVERLAY_STROKE_ALPHA),
                primary: accent_dark(),
                on_primary: on_accent_dark(),
                danger: Color::srgb_u8(0xff, 0x7a, 0x70),
                badge: black.alpha(0.72),
                badge_year: black.alpha(0.58),
                badge_site: black.alpha(0.55),
                on_badge: white,
                sheet: Color::srgb_u8(0x14, 0x14, 0x1a),
                surface: Color::srgb_u8(0x1b, 0x1b, 0x23),
                hairline: white.alpha(0.075),
                shadow: black.alpha(0.45),
                scrim_top: black.alpha(0.92),
                screen: Color::srgb_u8(0x0b, 0x0b, 0x0f),
            }
        } else {
            let ink = Color::srgb_u8(0x17, 0x16, 0x1c);
            let black = Color::BLACK;
            Self {
                dark,
                ink,
                ink_muted: ink.alpha(0.74),
                ink_faint: ink.alpha(0.62),
                fill_normal: black.alpha(0.045),
                fill_hover: black.alpha(0.075),
                fill_active: black.alpha(0.11),
                fill_focus: black.alpha(0.075),
                stroke_soft: ink.alpha(0.10),
                stroke_control: ink.alpha(0.50),
                stroke_focus: accent_light(),
                overlay_stroke: Color::WHITE.alpha(OVERLAY_STROKE_ALPHA),
                primary: accent_light(),
                on_primary: Color::WHITE,
                danger: Color::srgb_u8(0xb3, 0x26, 0x1e),
                badge: black.alpha(0.72),
                badge_year: black.alpha(0.58),
                badge_site: black.alpha(0.55),
                on_badge: Color::WHITE,
                sheet: Color::WHITE,
                surface: Color::WHITE,
                hairline: ink.alpha(0.08),
                shadow: black.alpha(0.16),
                scrim_top: black.alpha(0.55),
                screen: Color::srgb_u8(0xf5, 0xf5, 0xf8),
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

/// 页面/工具栏标题：26sp 粗体，行高 34（1.31×）。
#[must_use]
pub fn title_style() -> TextStyle {
    TextStyle::new(TYPE_TITLE, 700.0).lh(34.0)
}

/// 分节标题（首页货架、详情「线路/剧集」、空态标题）：20sp 半粗，行高 28。
#[must_use]
pub fn section_style() -> TextStyle {
    TextStyle::new(TYPE_SECTION, 600.0).lh(28.0)
}

/// 正文/列表行：16sp，行高 24（1.5× 阅读比例）。
#[must_use]
pub fn body_style() -> TextStyle {
    TextStyle::new(TYPE_BODY, 400.0).lh(24.0)
}

/// 说明文字：14sp，行高 20。
#[must_use]
pub fn label_style() -> TextStyle {
    TextStyle::new(TYPE_LABEL, 400.0).lh(20.0)
}

/// 小字说明（对话框正文、播放页面板说明）：12.5sp，行高 18。
#[must_use]
pub fn caption_style() -> TextStyle {
    TextStyle::new(TYPE_CAPTION, 400.0).lh(18.0)
}

/// 时间分组标题（历史/收藏按天、按月分组）：14sp 半粗。
#[must_use]
pub fn group_style() -> TextStyle {
    TextStyle::new(TYPE_LABEL, 600.0).lh(20.0)
}

/// 设置行标签：16sp，与正文同号、靠值弱化区分层级。
#[must_use]
pub fn setting_style() -> TextStyle {
    TextStyle::new(TYPE_BODY, 400.0).lh(24.0)
}

/// 海报名称条：14sp 半粗，行高 20。
#[must_use]
pub fn card_name_style() -> TextStyle {
    TextStyle::new(TYPE_LABEL, 600.0).lh(20.0)
}

/// 封面角标/表头小字：10sp 半粗，行高 14。
#[must_use]
pub fn badge_style() -> TextStyle {
    TextStyle::new(TYPE_BADGE, 600.0).lh(14.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 线性 sRGB 通道编成 sRGB 传输值（WCAG 对比度按 sRGB 合成计算）。
    fn srgb_encode(v: f32) -> f32 {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    }

    /// sRGB 传输值解码回线性光。
    fn srgb_decode(v: f32) -> f32 {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }

    /// 把带透明度的 `fg` 按 sRGB 空间（8-bit 非 sRGB 目标的实际混合方式）叠在不透明 `bg` 上。
    fn over(fg: Color, bg: Color) -> Color {
        let a = fg.a.clamp(0.0, 1.0);
        let mix = |f: f32, b: f32| srgb_decode(srgb_encode(f) * a + srgb_encode(b) * (1.0 - a));
        Color {
            r: mix(fg.r, bg.r),
            g: mix(fg.g, bg.g),
            b: mix(fg.b, bg.b),
            a: 1.0,
        }
    }

    fn text_ratio(fg: Color, bg: Color) -> f32 {
        over(fg, bg).contrast(bg)
    }

    /// 控件边界画在「表面 + 常态填充」上：对比取边界与该下垫面之比。
    fn border_ratio(border: Color, fill: Color, bg: Color) -> f32 {
        let layer = over(fill, bg);
        over(border, layer).contrast(layer)
    }

    #[test]
    fn dark_palette_uses_elevated_fills_and_the_brand_accent() {
        let tv = Palette::new(true);
        assert_eq!(tv.ink, Color::WHITE);
        assert_eq!(tv.fill_normal, Color::WHITE.alpha(0.055));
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
    fn text_roles_meet_wcag_aa_on_every_surface_and_fill() {
        for dark in [true, false] {
            let pal = Palette::new(dark);
            let mode = if dark { "dark" } else { "light" };
            for (bg_name, bg) in [
                ("screen", pal.screen),
                ("sheet", pal.sheet),
                ("surface", pal.surface),
            ] {
                // 文本角色对页面/侧栏/卡片 ≥ 4.5:1（WCAG 1.4.3 AA）。
                for (name, fg) in [
                    ("ink", pal.ink),
                    ("ink_muted", pal.ink_muted),
                    ("ink_faint", pal.ink_faint),
                    ("primary", pal.primary),
                    ("danger", pal.danger),
                ] {
                    let ratio = text_ratio(fg, bg);
                    assert!(
                        ratio >= 4.5,
                        "{mode} {name} on {bg_name} 只有 {ratio:.2}:1，需要 ≥4.5"
                    );
                }
                // 常态/选中/悬停的填充叠层上，文本仍 ≥ 4.5:1。
                for (fill_name, fill) in [
                    ("fill_normal", pal.fill_normal),
                    ("fill_focus", pal.fill_focus),
                    ("fill_hover", pal.fill_hover),
                ] {
                    let layer = over(fill, bg);
                    for (name, fg) in [
                        ("ink", pal.ink),
                        ("ink_muted", pal.ink_muted),
                        ("ink_faint", pal.ink_faint),
                        ("primary", pal.primary),
                    ] {
                        let ratio = text_ratio(fg, layer);
                        assert!(
                            ratio >= 4.5,
                            "{mode} {name} on {bg_name}+{fill_name} 只有 {ratio:.2}:1，需要 ≥4.5"
                        );
                    }
                }
                // 按下态叠层：主/次文字仍达标（弱化小字不在按下态承担正文）。
                let active = over(pal.fill_active, bg);
                for (name, fg) in [("ink", pal.ink), ("ink_muted", pal.ink_muted)] {
                    let ratio = text_ratio(fg, active);
                    assert!(
                        ratio >= 4.5,
                        "{mode} {name} on {bg_name}+fill_active 只有 {ratio:.2}:1"
                    );
                }
            }
            let on_primary = pal.on_primary.contrast(pal.primary);
            assert!(
                on_primary >= 4.5,
                "{mode} on_primary 对 primary 只有 {on_primary:.2}:1"
            );
        }
    }

    #[test]
    fn control_borders_focus_and_overlay_stroke_reach_three_to_one() {
        for dark in [true, false] {
            let pal = Palette::new(dark);
            let mode = if dark { "dark" } else { "light" };
            for (bg_name, bg) in [
                ("screen", pal.screen),
                ("sheet", pal.sheet),
                ("surface", pal.surface),
            ] {
                // 普通控件边界对表面 ≥ 3:1（WCAG 1.4.11 非文本对比）。
                let boundary = border_ratio(pal.stroke_control, pal.fill_normal, bg);
                assert!(
                    boundary >= 3.0,
                    "{mode} stroke_control on {bg_name} 只有 {boundary:.2}:1"
                );
                // 焦点/选中描边对表面 ≥ 3:1。
                let focus = border_ratio(pal.stroke_focus, pal.fill_normal, bg);
                assert!(
                    focus >= 3.0,
                    "{mode} stroke_focus on {bg_name} 只有 {focus:.2}:1"
                );
            }
            // 压在画面上的控件描边对纯黑 ≥ 3:1。
            let overlay = text_ratio(pal.overlay_stroke, Color::BLACK);
            assert!(
                overlay >= 3.0,
                "{mode} overlay_stroke 对纯黑只有 {overlay:.2}:1"
            );
        }
    }

    #[test]
    fn spacing_scale_is_a_4pt_grid() {
        const { assert!(SPACE_HALF < SPACE_1) };
        for step in [
            SPACE_1, SPACE_2, SPACE_3, SPACE_4, SPACE_5, SPACE_6, SPACE_7, SPACE_8,
        ] {
            assert_eq!(step % 4.0, 0.0, "间距落在 4pt 基线：{step}");
        }
        const { assert!(SPACE_4 == PAGE_GAP) };
        const { assert!(SPACE_5 == PAGE_PAD) };
        const { assert!(SPACE_5 == SECTION_GAP) };
        const { assert!(PAGE_PAD_COMPACT <= PAGE_PAD) };
    }

    #[test]
    fn radius_scale_is_ordered_and_concentric() {
        const { assert!(RADIUS_XS < RADIUS_ITEM) };
        const { assert!(RADIUS_ITEM < RADIUS_CARD) };
        const { assert!(RADIUS_CARD < RADIUS_SHEET) };
        const { assert!(RADIUS_PILL > RADIUS_SHEET) };
        for r in [RADIUS_XS, RADIUS_ITEM, RADIUS_CARD, RADIUS_SHEET] {
            assert_eq!(r % 4.0, 0.0, "圆角落在 4pt 栅格：{r}");
        }
        // 嵌套圆角只用同心公式推导：卡片组 r16 内缩 4 → 行 r12；封面 r16 内缩 8 → 角标 r8。
        assert_eq!(concentric(RADIUS_CARD, SPACE_1), RADIUS_ITEM);
        assert_eq!(concentric(RADIUS_CARD, SPACE_2), RADIUS_XS);
        assert_eq!(concentric(RADIUS_SHEET, 0.0), RADIUS_SHEET);
        assert_eq!(
            concentric(RADIUS_ITEM, PAGE_PAD),
            0.0,
            "内边距大于外圆角时钳为 0"
        );
    }

    #[test]
    fn type_scale_is_named_and_ordered() {
        let sizes = [
            TYPE_BADGE,
            TYPE_CAPTION,
            TYPE_LABEL,
            TYPE_BODY,
            TYPE_SECTION,
            TYPE_TITLE,
        ];
        assert_eq!(sizes, [10.0, 12.5, 14.0, 16.0, 20.0, 26.0]);
        for pair in sizes.windows(2) {
            let step = pair[1] / pair[0];
            assert!(
                (1.1..=1.35).contains(&step),
                "相邻字号步长应在 1.1–1.35 之间：{} → {}（{step:.2}）",
                pair[0],
                pair[1]
            );
        }
        for (name, style) in [
            ("title", title_style()),
            ("section", section_style()),
            ("body", body_style()),
            ("label", label_style()),
            ("caption", caption_style()),
            ("badge", badge_style()),
        ] {
            let ratio = style.line_height / style.size;
            assert!(
                (1.25..=1.55).contains(&ratio),
                "{name} 行高比 {ratio:.2} 超出 1.25–1.55"
            );
        }
        assert_eq!(body_style().size, TYPE_BODY);
        assert_eq!(body_style().line_height, 24.0, "正文行高 1.5×");
    }

    #[test]
    fn touch_shadow_and_motion_tokens_are_consistent() {
        assert_eq!(TOUCH_MIN, 44.0);
        assert_eq!(touch_slop(44.0), 0.0);
        assert_eq!(touch_slop(52.0), 0.0, "大于热区下限不再扩");
        assert_eq!(touch_slop(40.0), 2.0);
        assert_eq!(touch_slop(36.0), 4.0);
        assert_eq!(touch_slop(28.0), 8.0);
        assert_eq!(touch_slop(24.0), 10.0);
        // 投影阶梯：高层偏移与模糊都不小于低层，模糊始终大于偏移。
        for (name, (y, blur)) in [
            ("popover", SHADOW_POPOVER),
            ("card", SHADOW_CARD),
            ("poster", SHADOW_POSTER),
            ("hero", SHADOW_HERO),
        ] {
            assert!(
                y > 0.0 && blur > y,
                "{name} 投影 ({y}, {blur}) 需 0 < 偏移 < 模糊"
            );
        }
        assert!(SHADOW_POPOVER.1 <= SHADOW_CARD.1);
        assert!(SHADOW_CARD.1 <= SHADOW_POSTER.1);
        assert!(SHADOW_POSTER.1 <= SHADOW_HERO.1);
        // 动效：出场快于入场，均在 100–300ms 的即时反馈区间。
        const { assert!(MOTION_SHEET_EXIT > 0.0) };
        const { assert!(MOTION_SHEET_ENTER > MOTION_SHEET_EXIT) };
        const { assert!(MOTION_SHEET_ENTER <= 0.3) };
        const { assert!(PRESS_SCALE_ICON < PRESS_SCALE_SOFT) };
        const { assert!(PRESS_SCALE_SOFT < PRESS_SCALE_CARD) };
        const { assert!(PRESS_SCALE_CARD < PRESS_SCALE_SURFACE) };
        const { assert!(PRESS_SCALE_SURFACE < 1.0) };
        const { assert!(HOVER_SCALE_CARD > 1.0 && HOVER_SCALE_CARD <= 1.05) };
    }
}
