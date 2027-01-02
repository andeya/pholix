//! 设计系统、主题、焦点与通用组件；颜色/圆角/字号统一取 [`tv`] 的 token。

use std::sync::{Arc, Mutex};

use rune::{
    Align, Color, Cycle, DotCycle, DotCycleDot, El, SurfaceFit, TxHandler, col, el, row, text,
};

pub mod i18n;
pub mod icons;
pub mod player;
pub mod responsive;
pub mod sheet;
pub mod theme;
pub mod tv;

pub use sheet::{
    drawer, focus_ring, sheet, sheet_back, sheet_body, sheet_close, sheet_header, sheet_option_row,
    sheet_with_dismiss, titled_sheet,
};

/// 列表光标：越界移动被夹住，空列表保持 0。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListCursor {
    index: usize,
    len: usize,
}

impl ListCursor {
    #[must_use]
    pub fn new(len: usize) -> Self {
        Self { index: 0, len }
    }

    #[must_use]
    pub fn index(&self) -> usize {
        self.index
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// 重建列表：保留旧下标，超出新长度时夹到末尾。
    pub fn reset(&mut self, len: usize) {
        self.len = len;
        self.index = self.index.min(len.saturating_sub(1));
    }

    /// 下一个；已到末尾返回 `false`。
    pub fn move_next(&mut self) -> bool {
        if self.index + 1 >= self.len {
            return false;
        }
        self.index += 1;
        true
    }

    /// 上一个；已在开头返回 `false`。
    pub fn move_prev(&mut self) -> bool {
        if self.index == 0 {
            return false;
        }
        self.index -= 1;
        true
    }

    /// 直接选中某个下标；越界返回 `false`。
    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.len {
            return false;
        }
        self.index = index;
        true
    }

    /// 当前选中项在列表中的位置；空列表为 `None`。
    #[must_use]
    pub fn selected(&self) -> Option<usize> {
        (self.index < self.len).then_some(self.index)
    }
}

/// 子页面骨架：返回按钮 + 标题 + 内容，统一背景/间距。
///
/// 只有从上级进入的子页（分类、列表、详情、设置子页）用它；
/// 主导航直接到达的顶层页面用 [`tab_page`]，不显示返回按钮。
#[must_use]
pub fn page(title: &str, theme: &Theme, body: El) -> El {
    page_with_background(title, theme, body, None)
}

/// 顶层标签页骨架：标题 + 内容；桌面/手机由侧栏或底部导航管理，不显示返回按钮。
///
/// Android 电视/大屏没有可点击的侧栏，头部补返回按钮回到首页。
#[must_use]
pub fn tab_page(title: &str, theme: &Theme, body: El) -> El {
    let pal = theme.tv();
    let mut heading = row().w_full().items_center().gap(12.0);
    if responsive::uses_leanback_nav() {
        heading = heading.child(back_button(theme));
    }
    let header = header_frame(
        heading.key("page-title-row").child(
            text(title.to_owned())
                .key("page-title")
                .grow(1.0)
                .max_lines(1)
                .font(tv::page_title_style())
                .color(pal.ink),
        ),
    );
    let content = content_column().pt(0.0).child(body);
    page_root(theme, None, Some(header), content)
}

/// 与 [`page`] 相同，但在内容下方铺一张半透明壁纸。
#[must_use]
pub fn page_with_background(
    title: &str,
    theme: &Theme,
    body: El,
    wall: Option<&rune::Image>,
) -> El {
    let pal = theme.tv();
    let header = header_frame(
        row()
            .key("page-title-row")
            .w_full()
            .items_center()
            .gap(12.0)
            .child(back_button(theme))
            .child(
                text(title.to_owned())
                    .key("page-title")
                    .grow(1.0)
                    .max_lines(1)
                    .font(tv::page_title_style())
                    .color(pal.ink),
            ),
    );
    let content = content_column().pt(0.0).child(body);
    page_root(theme, wall, Some(header), content)
}

/// 返回按钮：40pt 圆形矢量图标按钮（透明热区补到 44pt），非 TV 平台用鼠标/触摸点返回。
#[must_use]
pub fn back_button(theme: &Theme) -> El {
    let pal = theme.tv();
    el().key("back")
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
        .label(crate::t!("app.back").to_owned())
        .help(crate::t!("app.back").to_owned())
        .child(icons::back(pal.ink))
        .on_press(theme.press(Tap::Back))
}

/// 空态/错误状态卡片的文案与外观参数。
#[derive(Debug, Clone, Copy)]
pub struct EmptyState<'a> {
    /// 元素键（沿用既有 `*-empty` 键，测试与布局取证靠它定位）。
    pub key: &'a str,
    /// 左上角符号（如 `∅`、`!`、`▶`）。
    pub icon: &'a str,
    /// 卡片标题。
    pub title: &'a str,
    /// 说明文字；空串不渲染。
    pub description: &'a str,
    /// 可选的补充提示；空串不渲染。
    pub hint: &'a str,
    /// 错误色图标与标题（常规空态为 `false`）。
    pub danger: bool,
}

const LOADING_FADE: &[(f32, f32)] = &[(0.0, 0.22), (0.5, 1.0), (1.0, 0.22)];

const LOADING_DOTS: &[DotCycleDot] = &[
    DotCycleDot {
        x: 24.0,
        y: 14.0,
        size: 4.0,
        radius: 2.0,
        still: 0.35,
        cycle: Some(Cycle {
            period: 1.0,
            phase: 0.0,
            stops: LOADING_FADE,
            still: 0.35,
            fps: 30.0,
        }),
    },
    DotCycleDot {
        x: 23.071,
        y: 21.071,
        size: 4.0,
        radius: 2.0,
        still: 0.35,
        cycle: Some(Cycle {
            period: 1.0,
            phase: 0.125,
            stops: LOADING_FADE,
            still: 0.35,
            fps: 30.0,
        }),
    },
    DotCycleDot {
        x: 18.0,
        y: 24.0,
        size: 4.0,
        radius: 2.0,
        still: 0.35,
        cycle: Some(Cycle {
            period: 1.0,
            phase: 0.25,
            stops: LOADING_FADE,
            still: 0.35,
            fps: 30.0,
        }),
    },
    DotCycleDot {
        x: 10.929,
        y: 21.071,
        size: 4.0,
        radius: 2.0,
        still: 0.35,
        cycle: Some(Cycle {
            period: 1.0,
            phase: 0.375,
            stops: LOADING_FADE,
            still: 0.35,
            fps: 30.0,
        }),
    },
    DotCycleDot {
        x: 6.0,
        y: 14.0,
        size: 4.0,
        radius: 2.0,
        still: 0.35,
        cycle: Some(Cycle {
            period: 1.0,
            phase: 0.5,
            stops: LOADING_FADE,
            still: 0.35,
            fps: 30.0,
        }),
    },
    DotCycleDot {
        x: 8.929,
        y: 6.929,
        size: 4.0,
        radius: 2.0,
        still: 0.35,
        cycle: Some(Cycle {
            period: 1.0,
            phase: 0.625,
            stops: LOADING_FADE,
            still: 0.35,
            fps: 30.0,
        }),
    },
    DotCycleDot {
        x: 14.0,
        y: 4.0,
        size: 4.0,
        radius: 2.0,
        still: 0.35,
        cycle: Some(Cycle {
            period: 1.0,
            phase: 0.75,
            stops: LOADING_FADE,
            still: 0.35,
            fps: 30.0,
        }),
    },
    DotCycleDot {
        x: 21.071,
        y: 6.929,
        size: 4.0,
        radius: 2.0,
        still: 0.35,
        cycle: Some(Cycle {
            period: 1.0,
            phase: 0.875,
            stops: LOADING_FADE,
            still: 0.35,
            fps: 30.0,
        }),
    },
];

/// 进行中指示器：一圈依次亮起的圆点，供加载页与异步占位复用。
#[must_use]
pub fn loading_indicator(theme: &Theme) -> El {
    let pal = theme.tv();
    el().key("loading-spinner")
        .w(32.0)
        .h(32.0)
        .dot_cycle(DotCycle {
            view: 32.0,
            color: pal.primary,
            fps: 30.0,
            dots: LOADING_DOTS,
            essential: true,
        })
}

/// 居中状态卡：徽记 + 标题 + 说明 + 可选提示 + 操作按钮；无边框，用留白与层次说话。
#[must_use]
pub fn empty_state(state: EmptyState<'_>, actions: Vec<El>, theme: &Theme) -> El {
    let pal = theme.tv();
    let icon_color = if state.danger {
        pal.danger
    } else {
        pal.primary
    };
    let title_color = if state.danger { pal.danger } else { pal.ink };
    let mut card = col()
        .key(state.key)
        .w_full()
        .max_w(460.0)
        .items_center()
        .gap(12.0)
        .px(24.0)
        .py(48.0)
        .child(
            el().w(64.0)
                .h(64.0)
                .radius(tv::RADIUS_SHEET)
                .fill(pal.fill_focus)
                .border(1.0, pal.stroke_soft)
                .center()
                .child(
                    text(state.icon.to_owned())
                        .key(format!("{}-icon", state.key))
                        .font(rune::TextStyle::new(26.0, 600.0))
                        .color(icon_color),
                ),
        )
        .child(
            text(state.title.to_owned())
                .key(format!("{}-title", state.key))
                .w_full()
                .wrap()
                .font(rune::TextStyle::new(20.0, 600.0))
                .color(title_color)
                .align(Align::Center),
        );
    if !state.description.trim().is_empty() {
        card = card.child(
            text(state.description.to_owned())
                .key(format!("{}-desc", state.key))
                .w_full()
                .wrap()
                .font(tv::label_style())
                .color(pal.ink_muted)
                .align(Align::Center),
        );
    }
    if !state.hint.trim().is_empty() {
        card = card.child(
            text(state.hint.to_owned())
                .key(format!("{}-hint", state.key))
                .w_full()
                .wrap()
                .font(tv::caption_style())
                .color(pal.ink_faint)
                .align(Align::Center),
        );
    }
    if !actions.is_empty() {
        card = card.child(
            row()
                .key(format!("{}-actions", state.key))
                .w_full()
                .flex_wrap()
                .justify_center()
                .gap(12.0)
                .pt(12.0)
                .children(actions),
        );
    }
    row().w_full().justify_center().child(card)
}

/// 无标题页面骨架：详情等把标题放进信息区的页面使用；背景、滚动与限宽同 [`page`]。
#[must_use]
pub fn page_bare(theme: &Theme, body: El) -> El {
    let back = back_button(theme);
    let header = header_frame(row().w_full().items_start().child(back));
    page_root(
        theme,
        None,
        Some(header),
        content_column().pt(0.0).child(body),
    )
}

/// 带 TV 工具栏的页面：40pt 标志 + 26pt 标题（手机 20pt）+ 可选右侧内容，支持壁纸。
#[must_use]
pub fn page_with_toolbar(
    theme: &Theme,
    logo: Option<&rune::Image>,
    title: &str,
    trailing: Option<El>,
    body: El,
    wall: Option<&rune::Image>,
) -> El {
    page_with_toolbar_titled(theme, logo, title, None, trailing, body, wall)
}

/// [`page_with_toolbar`] 的可点击标题版：标题本身是入口（首页用它切片源）。
#[must_use]
pub fn page_with_toolbar_titled(
    theme: &Theme,
    logo: Option<&rune::Image>,
    title: &str,
    title_tap: Option<Tap>,
    trailing: Option<El>,
    body: El,
    wall: Option<&rune::Image>,
) -> El {
    let toolbar = tv_toolbar_titled(theme, logo, title, title_tap, trailing);
    let header = header_frame(row().w_full().items_center().child(toolbar));
    page_root(
        theme,
        wall,
        Some(header),
        content_column().pt(0.0).child(body),
    )
}

/// 固定页头容器：与内容列同宽、同边距，滚动内容时保持可见。
fn header_frame(content: El) -> El {
    let class = responsive::current();
    let compact = class.uses_bottom_nav();
    let pad = if compact {
        tv::PAGE_PAD_COMPACT
    } else {
        tv::PAGE_PAD
    };
    row()
        .key("page-header")
        .w_full()
        .max_w(class.content_max_width())
        .px(pad)
        // 桌面 24pt：避开 macOS 全尺寸内容窗口顶部的交通灯并留 4pt 间隙。
        .pt(if compact { 16.0 } else { 24.0 })
        .pb(12.0)
        .items_center()
        .child(content)
}

/// 内容列：24pt 页边距（手机 16pt），限宽居中，分节间距手机 16pt / 桌面 24pt。
fn content_column() -> El {
    let class = responsive::current();
    let pad = if class.uses_bottom_nav() {
        tv::PAGE_PAD_COMPACT
    } else {
        tv::PAGE_PAD
    };
    col()
        .key("page-content")
        .w_full()
        .max_w(class.content_max_width())
        .gap(if class.uses_bottom_nav() {
            tv::PAGE_GAP
        } else {
            tv::SECTION_GAP
        })
        .px(pad)
        .pt(tv::SPACE_1)
        .pb(pad)
}

/// 页面根：页面底色 + 可选壁纸 + 可滚动内容区。
fn page_root(theme: &Theme, wall: Option<&rune::Image>, header: Option<El>, content: El) -> El {
    let pal = theme.tv();
    let mut root = col().w_full().h_full().fill(pal.screen);
    if let Some(wall) = wall {
        root = root
            .child(
                el().key("page-wall")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .pixels_fit(wall.pixels(), SurfaceFit::Fill)
                    .opacity(0.14),
            )
            .child(
                el().key("page-scrim")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .fill(pal.screen.alpha(if theme.is_dark() { 0.48 } else { 0.78 })),
            );
    }
    if let Some(header) = header {
        root = root.child(row().w_full().justify_center().child(header));
    }
    root.child(
        col()
            .key("page-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_center()
            .scroll(rune::ScrollSpec::default())
            .child(content),
    )
}

/// 工具栏：40pt 标志 + 26pt 标题（手机 20pt）+ 可选右侧内容。
#[must_use]
pub fn tv_toolbar(
    theme: &Theme,
    logo: Option<&rune::Image>,
    title: &str,
    trailing: Option<El>,
) -> El {
    tv_toolbar_titled(theme, logo, title, None, trailing)
}

/// 工具栏的标题可点击版：标题右侧加展开箭头，点击进入 `title_tap` 指向的入口。
#[must_use]
pub fn tv_toolbar_titled(
    theme: &Theme,
    logo: Option<&rune::Image>,
    title: &str,
    title_tap: Option<Tap>,
    trailing: Option<El>,
) -> El {
    let pal = theme.tv();
    // 手机页头右侧有「收藏 / 历史」图标：标题最多占工具栏一半，放不下时以 … 截断。
    let compact = responsive::current().uses_bottom_nav();
    let mut bar = row().key("page-toolbar").w_full().items_center().gap(12.0);
    if let Some(logo) = logo {
        bar = bar.child(
            el().key("home-logo")
                .w(tv::LOGO_SIZE)
                .h(tv::LOGO_SIZE)
                .radius(tv::RADIUS_ITEM)
                .continuous_corners()
                .pixels_fit(logo.pixels(), SurfaceFit::Fit),
        );
    }
    let title_text = text(title.to_owned())
        .key("page-title")
        .font(tv::page_title_style())
        .color(pal.ink)
        .truncate();
    bar = bar.child(match title_tap {
        // 标题既是页面名字也是入口：箭头紧贴文字，让「可点」这件事自己说出来。
        // 标题行只占自身宽度：工具栏与下方分类条共用左基线，标题不把右侧内容推到对岸；
        // 放不下时整行收缩、文字自己截断，箭头始终紧贴并可见。
        Some(tap) => {
            let title_row = row()
                .key("page-title-row")
                .shrink()
                .min_h(tv::TOUCH_MIN)
                .items_center()
                .gap(6.0);
            let title_row = if compact {
                title_row.max_w_frac(0.5)
            } else {
                title_row
            };
            title_row
                .child(title_text)
                .child(icons::chevron_down(tv::TOOLBAR_CHEVRON, pal.ink_muted))
                .role("button")
                .on_press(theme.press(tap))
        }
        None => title_text,
    });
    // 右侧内容靠右；没有右侧内容时标题留在左边，不拉伸。
    if let Some(trailing) = trailing {
        bar = bar
            .child(el().key("page-toolbar-spacer").grow(1.0))
            .child(trailing);
    }
    bar
}

/// 电视/大屏顶层入口标签：等宽铺满一行，按内容宽度伸缩，焦点由描边表达。
#[must_use]
pub fn leanback_tab(label: &str, selected: bool, key: String, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    el().key(key)
        .grow(1.0)
        .min_w(0.0)
        .h(72.0)
        .radius(tv::RADIUS_CARD)
        .fill(pal.item_fill(selected))
        .hover(pal.fill_hover)
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            text(label.to_owned())
                .font(rune::TextStyle::new(20.0, 600.0))
                .color(pal.ink)
                .max_lines(1),
        )
        .on_press(theme.press(tap))
}

/// 点播源卡片：首字徽记 + 源名 + 进入箭头，避免空封面占位与标题重复。
#[must_use]
pub fn source_card(title: &str, selected: bool, key: String, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    let label = if title.trim().is_empty() {
        "源"
    } else {
        title.trim()
    };
    let monogram = label
        .chars()
        .find(|ch| !ch.is_whitespace())
        .map_or_else(|| "源".to_owned(), |ch| ch.to_string());
    el().key(key)
        .h(84.0)
        .grow(1.0)
        .min_w(0.0)
        .px(16.0)
        .gap(12.0)
        .items_center()
        .radius(tv::RADIUS_CARD)
        .fill(pal.item_fill(selected))
        .hover(pal.fill_hover)
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .role("button")
        .label(label.to_owned())
        .child(
            el().w(44.0)
                .h(44.0)
                .radius(tv::RADIUS_CARD)
                .fill(pal.fill_focus)
                .center()
                .child(
                    text(monogram)
                        .font(rune::TextStyle::new(20.0, 700.0))
                        .color(pal.ink),
                ),
        )
        .child(
            text(label.to_owned())
                .grow(1.0)
                .min_w(0.0)
                .max_lines(1)
                .font(rune::TextStyle::new(16.0, 600.0))
                .color(pal.ink),
        )
        .child(
            text("›".to_owned())
                .font(rune::TextStyle::new(20.0, 600.0))
                .color(pal.ink_muted),
        )
        .on_press(theme.press(tap))
}

/// 菜单行：列表项（普通透明 / 选中加浓底 + 主色描边 + 悬停反馈）。
#[must_use]
pub fn menu_row(label: &str, selected: bool, key: String, theme: &Theme) -> El {
    let pal = theme.tv();
    col()
        .key(key)
        .w_full()
        .h(48.0)
        .px(16.0)
        .radius(tv::RADIUS_ITEM)
        .continuous_corners()
        .fill(if selected {
            pal.fill_focus
        } else {
            Color::TRANSPARENT
        })
        .hover(pal.fill_hover)
        .press(pal.fill_active)
        .press_scale(crate::tv::PRESS_SCALE_SURFACE)
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .justify_center()
        .child(
            text(label.to_owned())
                .font(tv::body_style())
                .color(pal.ink)
                .max_lines(1),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pholix_ui_theme(dark: bool) -> Theme {
        Theme::new(dark, &Taps::new())
    }

    /// 页头标题全站同字号：手机与桌面上，首页工具栏与子页页头的标题行高一致（同一串字、同一种字体），
    /// 且手机上明显小于桌面。
    #[test]
    fn page_headers_share_one_title_type() {
        fn toolbar(_: &(), _: &mut rune::Cx<()>) -> El {
            tv_toolbar_titled(
                &pholix_ui_theme(true),
                None,
                "标题字号",
                Some(Tap::Back),
                None,
            )
        }
        fn subpage(_: &(), _: &mut rune::Cx<()>) -> El {
            tab_page("标题字号", &pholix_ui_theme(true), el())
        }
        fn line_height(view: fn(&(), &mut rune::Cx<()>) -> El, size: (f32, f32)) -> f32 {
            let mut rt = rune::Runtime::new((), view, size, rune::Env::new(true, 2.0));
            rt.frame(0.0);
            rt.presented("page-title").expect("页头标题可见").0[3]
        }
        for size in [(390.0, 844.0), (1440.0, 900.0)] {
            let (toolbar, subpage) = (line_height(toolbar, size), line_height(subpage, size));
            assert!(toolbar > 0.0, "参照：{size:?} 下标题应有高度");
            assert_eq!(
                toolbar, subpage,
                "{size:?}：首页工具栏与子页页头标题应同字号"
            );
        }
        let (compact, desktop) = (
            line_height(toolbar, (390.0, 844.0)),
            line_height(toolbar, (1440.0, 900.0)),
        );
        assert!(
            compact < desktop,
            "手机页头标题应小于桌面：{compact} vs {desktop}"
        );
    }

    const PILL_LABELS: [&str; 10] = [
        "全部",
        "荐片｜多线",
        "木偶 ᕿ 海甸岛",
        "网盘集合(需dlp)",
        "混剪 避难所 - 每日更新",
        "OW(需科学)",
        "json 库(需似乎)",
        "皮皮虾 ⑦量子",
        "OK",
        "2024",
    ];
    /// 胶囊的估算宽度下限：不小于文字实际宽度（任何平台上都不会被压成省略号），也不浪费超过三成。
    #[test]
    fn pill_width_floor_covers_and_stays_close_to_the_measured_text() {
        for (weight, selected) in [(500.0, false), (700.0, true)] {
            let font = rune::TextStyle::new(14.0, weight);
            struct State {
                labels: &'static [&'static str],
                font: rune::TextStyle,
                selected: bool,
            }
            fn view(state: &State, _cx: &mut rune::Cx<State>) -> El {
                let theme = Theme::new(true, &Taps::new());
                let mut rows = col().w_full();
                for (index, label) in state.labels.iter().enumerate() {
                    rows = rows.child(
                        row()
                            .key(format!("pair-{index}"))
                            .gap(40.0)
                            .child(
                                text(*label)
                                    .key(format!("text-{index}"))
                                    .font(state.font)
                                    .max_lines(1),
                            )
                            .child(tap_chip(
                                label,
                                state.selected,
                                format!("chip-{index}"),
                                &theme,
                                Tap::HomeFilters,
                            )),
                    );
                }
                rows
            }
            let mut rt = rune::Runtime::new(
                State {
                    labels: &PILL_LABELS,
                    font,
                    selected,
                },
                view,
                (900.0, 900.0),
                rune::Env::new(true, 2.0),
            );
            rt.frame(0.0);
            for (index, label) in PILL_LABELS.iter().enumerate() {
                let ([_, _, text_w, _], _) = rt
                    .presented(&format!("text-{index}"))
                    .expect("文字应已布局");
                let ([_, _, chip_w, _], _) = rt
                    .presented(&format!("chip-{index}"))
                    .expect("胶囊应已布局");
                let floor = pill_width_floor(label, &font, 14.0);
                assert!(
                    floor >= text_w + 28.0 - 0.5,
                    "{label:?}（{weight}）：估算 {floor:.1} 小于文字 {text_w:.1} + 内边距"
                );
                assert!(
                    chip_w >= floor - 0.5,
                    "{label:?}（{weight}）：胶囊 {chip_w:.1} 小于估算下限 {floor:.1}"
                );
                assert!(
                    floor <= text_w * 1.3 + 30.0,
                    "{label:?}（{weight}）：估算 {floor:.1} 比文字 {text_w:.1} 宽出三成以上"
                );
            }
        }
    }

    #[test]
    fn page_scrolls_when_content_exceeds_the_viewport() {
        use rune::{Env, Runtime, TouchPhase};
        struct Rows;
        let mut rt = Runtime::new(
            Rows,
            |_: &Rows, _cx: &mut rune::Cx<Rows>| {
                let mut rows = col().w_full().gap(4.0);
                for index in 0..30 {
                    rows = rows.child(
                        col()
                            .key(format!("row-{index}"))
                            .w_full()
                            .h(40.0)
                            .child(text(format!("第 {index} 行"))),
                    );
                }
                page("长页面", &pholix_ui_theme(true), rows)
            },
            (960.0, 600.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        let (_, before) = rt.find("row-0").expect("row-0 应存在");
        rt.update(|_: &mut Rows, tx: &mut rune::Tx| tx.scroll_into_view("row-20"));
        rt.frame(0.2);
        let (_, revealed) = rt.find("row-20").expect("row-20 应存在");
        assert!(
            revealed < 600.0,
            "scroll_into_view 后 row-20 应在视口内，实际 {revealed}"
        );
        rt.touch(1, TouchPhase::Started, 480.0, 520.0, 0.0);
        rt.touch(1, TouchPhase::Moved, 480.0, 300.0, 0.05);
        rt.touch(1, TouchPhase::Ended, 480.0, 220.0, 0.1);
        for step in 0..20 {
            rt.frame(0.1 + f64::from(step) * 0.05);
        }
        let (_, after) = rt.find("row-0").expect("row-0 应存在");
        assert!(
            after < before - 20.0,
            "上滑必须滚动页面，row-0 从 {before} 移到 {after}"
        );
    }

    #[test]
    fn cursor_clamps_and_reports_moves() {
        let mut cursor = ListCursor::new(3);
        assert_eq!(cursor.selected(), Some(0));
        assert!(!cursor.move_prev());
        assert!(cursor.move_next());
        assert_eq!(cursor.index(), 1);
        cursor.reset(1);
        assert_eq!(cursor.index(), 0);
        cursor.reset(0);
        assert_eq!(cursor.selected(), None);
        assert!(!cursor.move_next());
        assert!(!cursor.move_prev());
    }

    #[test]
    fn back_button_and_empty_state_actions_queue_taps() {
        use rune::{Env, Runtime};
        struct Page {
            taps: Taps,
        }
        let mut rt = Runtime::new(
            Page { taps: Taps::new() },
            |state: &Page, _cx: &mut rune::Cx<Page>| {
                let theme = Theme::new(true, &state.taps);
                page(
                    "标题",
                    &theme,
                    empty_state(
                        EmptyState {
                            key: "empty-demo",
                            icon: "i",
                            title: "暂无内容",
                            description: "说明",
                            hint: "提示",
                            danger: false,
                        },
                        vec![tap_button(
                            "打开设置",
                            "empty-settings".to_owned(),
                            &theme,
                            Tap::OpenSettings,
                        )],
                        &theme,
                    ),
                )
            },
            (960.0, 600.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("back").is_some());
        assert!(rt.find("empty-demo").is_some());
        assert!(rt.find("empty-demo-title").is_some());
        rt.click("empty-settings");
        assert_eq!(rt.state.taps.drain(), vec![Tap::OpenSettings]);
        rt.click("back");
        assert_eq!(rt.state.taps.drain(), vec![Tap::Back]);
    }

    #[test]
    fn vod_card_exposes_badges_and_keeps_the_placeholder_keyless() {
        use rune::{Env, Runtime};
        struct Card;
        let mut rt = Runtime::new(
            Card,
            |_: &Card, _cx: &mut rune::Cx<Card>| {
                let theme = pholix_ui_theme(true);
                col().w_full().child(vod_card(
                    PosterCard {
                        title: "示例影片",
                        remark: Some("已完结"),
                        year: Some("2026"),
                        site: Some("站点甲"),
                        time: Some("12-28 14:30"),
                        cover: None,
                        delete: None,
                        favorite: Some(true),
                        favorite_tap: Some(Tap::CardFavorite(0)),
                        long_press: Some(Tap::GlobalSearch(0)),
                        play_tap: None,
                    },
                    true,
                    "vod-0".to_owned(),
                    &theme,
                    Tap::List(0),
                ))
            },
            (960.0, 600.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        for key in [
            "vod-0",
            "vod-0-year",
            "vod-0-site",
            "vod-0-time",
            "vod-0-remark",
            "vod-0-fav",
        ] {
            assert!(rt.find(key).is_some(), "TV 海报卡应渲染 {key}");
        }
        assert!(
            rt.find("vod-0-cover").is_none(),
            "无封面时不生成封面节点（沿用列表测试的约定）"
        );
    }

    #[test]
    fn resume_card_shows_progress_and_subtitle() {
        use rune::{Env, Runtime};
        struct Card;
        let mut rt = Runtime::new(
            Card,
            |_: &Card, _cx: &mut rune::Cx<Card>| {
                let theme = pholix_ui_theme(true);
                col().w_full().child(resume_card(
                    ResumeCard {
                        title: "示例影片",
                        subtitle: "第2集 · 剩余 12 分钟",
                        progress: 0.4,
                        site: None,
                        time: None,
                        cover: None,
                        width: None,
                        delete: None,
                    },
                    false,
                    "resume-0".to_owned(),
                    &theme,
                    Tap::HomeHistory(0),
                    Tap::HomeHistoryResume(0),
                ))
            },
            (960.0, 600.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        for key in [
            "resume-0",
            "resume-0-title",
            "resume-0-subtitle",
            "resume-0-progress",
        ] {
            assert!(rt.find(key).is_some(), "续播卡片应渲染 {key}");
        }
        assert!(rt.find("resume-0-cover").is_none(), "无封面时不留封面节点");
        // 没有进度时不画进度条。
        let mut rt = Runtime::new(
            Card,
            |_: &Card, _cx: &mut rune::Cx<Card>| {
                let theme = pholix_ui_theme(true);
                col().w_full().child(resume_card(
                    ResumeCard {
                        title: "示例影片",
                        subtitle: "",
                        progress: 0.0,
                        site: None,
                        time: None,
                        cover: None,
                        width: None,
                        delete: None,
                    },
                    true,
                    "resume-1".to_owned(),
                    &theme,
                    Tap::HomeHistory(1),
                    Tap::HomeHistoryResume(1),
                ))
            },
            (960.0, 600.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("resume-1").is_some());
        assert!(rt.find("resume-1-subtitle").is_none());
        assert!(rt.find("resume-1-progress").is_none(), "无进度不画进度条");
    }

    #[test]
    fn resume_card_shows_the_source_badge_only_when_present() {
        use rune::{Env, Runtime};
        struct Card {
            site: Option<&'static str>,
        }
        fn view(state: &Card, _cx: &mut rune::Cx<Card>) -> El {
            let theme = pholix_ui_theme(true);
            col().w_full().child(resume_card(
                ResumeCard {
                    title: "示例影片",
                    subtitle: "第2集",
                    progress: 0.4,
                    site: state.site,
                    time: None,
                    cover: None,
                    width: None,
                    delete: None,
                },
                false,
                "resume-0".to_owned(),
                &theme,
                Tap::HomeHistory(0),
                Tap::HomeHistoryResume(0),
            ))
        }
        let render = |site: Option<&'static str>| {
            let mut rt = Runtime::new(Card { site }, view, (960.0, 600.0), Env::new(true, 2.0));
            rt.frame(0.0);
            rt.find("resume-0-site").is_some()
        };
        assert!(render(Some("站点甲")), "有内容源时封面左上角画来源角标");
        assert!(!render(None), "无内容源时不画角标");
        assert!(!render(Some("")), "空内容源不画角标");
    }

    #[test]
    fn resume_card_shows_the_time_badge_only_when_present() {
        use rune::{Env, Runtime};
        struct Card {
            time: Option<&'static str>,
        }
        fn view(state: &Card, _cx: &mut rune::Cx<Card>) -> El {
            let theme = pholix_ui_theme(true);
            col().w_full().child(resume_card(
                ResumeCard {
                    title: "示例影片",
                    subtitle: "第2集",
                    progress: 0.4,
                    site: None,
                    time: state.time,
                    cover: None,
                    width: None,
                    delete: None,
                },
                false,
                "resume-0".to_owned(),
                &theme,
                Tap::HomeHistory(0),
                Tap::HomeHistoryResume(0),
            ))
        }
        let render = |time: Option<&'static str>| {
            let mut rt = Runtime::new(Card { time }, view, (960.0, 600.0), Env::new(true, 2.0));
            rt.frame(0.0);
            rt.find("resume-0-time").is_some()
        };
        assert!(render(Some("12-28 14:30")), "有记录时间时画时间角标");
        assert!(!render(None), "无记录时间时不画角标");
        assert!(!render(Some("")), "空记录时间不画角标");
    }

    #[test]
    fn card_delete_action_emits_only_delete() {
        use rune::{Env, Runtime};
        struct Card {
            taps: Taps,
        }
        fn view(state: &Card, _cx: &mut rune::Cx<Card>) -> El {
            let theme = Theme::new(true, &state.taps);
            col()
                .w_full()
                .child(resume_card(
                    ResumeCard {
                        title: "示例影片",
                        subtitle: "第2集",
                        progress: 0.4,
                        site: None,
                        time: None,
                        cover: None,
                        width: None,
                        delete: Some(CardAction {
                            tap: Tap::HistoryDeleteAt(0),
                            label: "移除",
                        }),
                    },
                    false,
                    "resume-0".to_owned(),
                    &theme,
                    Tap::HomeHistory(0),
                    Tap::HomeHistoryResume(0),
                ))
                .child(vod_card(
                    PosterCard {
                        title: "示例影片",
                        remark: None,
                        year: None,
                        site: None,
                        time: None,
                        cover: None,
                        delete: Some(CardAction {
                            tap: Tap::FavoriteDeleteAt(0),
                            label: "移除",
                        }),
                        favorite: None,
                        favorite_tap: None,
                        long_press: None,
                        play_tap: None,
                    },
                    false,
                    "fav-0".to_owned(),
                    &theme,
                    Tap::Favorite(0),
                ))
        }
        let mut rt = Runtime::new(
            Card { taps: Taps::new() },
            view,
            (960.0, 600.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("resume-0-delete").is_some());
        assert!(rt.find("fav-0-delete").is_some());
        rt.click("resume-0-delete");
        rt.click("fav-0-delete");
        assert_eq!(
            rt.state.taps.drain(),
            vec![Tap::HistoryDeleteAt(0), Tap::FavoriteDeleteAt(0)],
            "点行内删除只发删除动作，不打开卡片"
        );
    }

    #[test]
    fn card_star_toggles_favorite_and_long_press_searches() {
        use rune::{Env, Runtime};
        struct Card {
            taps: Taps,
        }
        fn view(state: &Card, _cx: &mut rune::Cx<Card>) -> El {
            let theme = Theme::new(true, &state.taps);
            col().w_full().child(vod_card(
                PosterCard {
                    title: "示例影片",
                    remark: None,
                    year: Some("2026"),
                    site: None,
                    time: None,
                    cover: None,
                    delete: None,
                    favorite: Some(false),
                    favorite_tap: Some(Tap::CardFavorite(0)),
                    long_press: Some(Tap::GlobalSearch(0)),
                    play_tap: None,
                },
                false,
                "vod-0".to_owned(),
                &theme,
                Tap::List(0),
            ))
        }
        let mut rt = Runtime::new(
            Card { taps: Taps::new() },
            view,
            (960.0, 600.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        rt.click("vod-0-fav");
        assert_eq!(
            rt.state.taps.drain(),
            vec![Tap::CardFavorite(0)],
            "点五角星只切换收藏，不打开卡片"
        );
        let (x, y) = rt.find("vod-0").expect("海报卡应可定位");
        rt.pointer_down(x, y);
        rt.frame(0.7);
        rt.pointer_up(x, y);
        rt.frame(0.05);
        assert_eq!(
            rt.state.taps.drain(),
            vec![Tap::GlobalSearch(0)],
            "长按卡片触发全局搜索"
        );
    }

    #[test]
    fn card_play_icon_emits_play_action_not_detail() {
        use rune::{Env, Runtime};
        struct Card {
            taps: Taps,
        }
        fn view(state: &Card, _cx: &mut rune::Cx<Card>) -> El {
            let theme = Theme::new(true, &state.taps);
            col().w_full().child(vod_card(
                PosterCard {
                    title: "示例影片",
                    remark: None,
                    year: Some("2026"),
                    site: None,
                    time: None,
                    cover: None,
                    delete: None,
                    favorite: Some(false),
                    favorite_tap: Some(Tap::CardFavorite(0)),
                    long_press: Some(Tap::GlobalSearch(0)),
                    play_tap: Some(Tap::CardPlay(0)),
                },
                false,
                "vod-0".to_owned(),
                &theme,
                Tap::List(0),
            ))
        }
        let mut rt = Runtime::new(
            Card { taps: Taps::new() },
            view,
            (960.0, 600.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        rt.click("vod-0-play");
        assert_eq!(
            rt.state.taps.drain(),
            vec![Tap::CardPlay(0)],
            "点封面上的播放图标只发播放动作，不打开详情"
        );
    }
}

/// 非 TV 平台主导航目标（桌面侧栏/手机底部导航共用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTarget {
    Home,
    Live,
    /// 我的：历史、收藏、内容源、设置。
    Me,
    /// 收藏：桌面侧栏二级入口；手机端归入底部「我的」。
    Favorites,
    /// 历史：桌面侧栏二级入口；手机端归入底部「我的」。
    History,
}

/// 主导航项（供侧栏与底部导航共用）。
const NAV_ITEMS: [NavTarget; 3] = [NavTarget::Home, NavTarget::Live, NavTarget::Me];

/// 桌面侧栏的二级入口：收藏 / 历史（手机端由页头快捷入口与「我的」承载）。
const LIBRARY_ITEMS: [NavTarget; 2] = [NavTarget::Favorites, NavTarget::History];

fn nav_label(target: NavTarget) -> &'static str {
    match target {
        NavTarget::Home => crate::t!("nav.home"),
        NavTarget::Live => crate::t!("nav.live"),
        NavTarget::Me => crate::t!("nav.me"),
        NavTarget::Favorites => crate::t!("nav.favorites"),
        NavTarget::History => crate::t!("nav.history"),
    }
}

fn nav_icon(target: NavTarget, selected: bool, pal: tv::Palette) -> El {
    let color = if selected { pal.primary } else { pal.ink_muted };
    match target {
        NavTarget::Home => icons::home(20.0, color),
        NavTarget::Live => icons::live(20.0, color),
        NavTarget::Me => icons::profile(20.0, color),
        NavTarget::Favorites => icons::star_at(selected, color, 19.0),
        NavTarget::History => icons::history(19.0, color),
    }
}

fn nav_key(target: NavTarget) -> &'static str {
    match target {
        NavTarget::Home => "nav-home",
        NavTarget::Live => "nav-live",
        NavTarget::Me => "nav-me",
        NavTarget::Favorites => "nav-favorites",
        NavTarget::History => "nav-history",
    }
}

/// 底部导航的选中判定：收藏/历史页没有自己的底座项，仍高亮「我的」。
fn bottom_nav_selected(target: NavTarget, active: Option<NavTarget>) -> bool {
    active == Some(target)
        || (target == NavTarget::Me
            && matches!(active, Some(NavTarget::Favorites | NavTarget::History)))
}

/// 侧栏单个导航行：透明常态、选中加浓底 + 主色图标与加重文字。
fn rail_item(target: NavTarget, selected: bool, theme: &Theme) -> El {
    let pal = theme.tv();
    el().key(nav_key(target).to_owned())
        .w_full()
        .h(44.0)
        .px(12.0)
        .gap(12.0)
        .items_center()
        .radius(tv::RADIUS_ITEM)
        .continuous_corners()
        .fill(if selected {
            pal.fill_focus
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected {
            pal.fill_focus
        } else {
            pal.fill_hover
        })
        .press(pal.fill_active)
        .press_scale(crate::tv::PRESS_SCALE_CARD)
        .role("button")
        .label(nav_label(target).to_owned())
        .child(nav_icon(target, selected, pal))
        .child(
            text(nav_label(target).to_owned())
                .font(rune::TextStyle::new(
                    16.0,
                    if selected { 600.0 } else { 500.0 },
                ))
                .color(if selected { pal.ink } else { pal.ink_muted })
                .max_lines(1),
        )
        .on_press(theme.press(Tap::Nav(target)))
}

/// 桌面/宽屏侧栏：品牌区 + 主导航入口；当前页用主色图标与加浓底表达。
///
/// `icon` 是应用品牌图标（圆角方形）；缺失时退回字母占位块（单测/尚未解码）。
#[must_use]
pub fn nav_rail(active: Option<NavTarget>, theme: &Theme, icon: Option<&rune::Image>) -> El {
    let pal = theme.tv();
    let sidebar_width = responsive::current().sidebar_width();
    let brand_tile = match icon {
        Some(image) => el()
            .key("nav-brand-icon")
            .w(36.0)
            .h(36.0)
            .radius(tv::RADIUS_ITEM)
            .continuous_corners()
            .pixels_fit(image.pixels(), SurfaceFit::Fill),
        None => el()
            .w(36.0)
            .h(36.0)
            .radius(tv::RADIUS_ITEM)
            .continuous_corners()
            .fill(pal.fill_focus)
            .center()
            .child(
                text("P".to_owned())
                    .font(rune::TextStyle::new(20.0, 700.0))
                    .color(pal.ink),
            ),
    };
    let brand = row()
        .key("nav-brand")
        .w_full()
        .items_center()
        .gap(tv::SPACE_3)
        .px(tv::SPACE_2)
        .pt(tv::SPACE_2)
        .pb(tv::SPACE_4)
        .child(brand_tile)
        .child(
            text("Pholix".to_owned())
                .font(rune::TextStyle::new(20.0, 700.0))
                .color(pal.ink),
        );
    let mut items = col().key("nav-rail-items").w_full().gap(4.0);
    for target in NAV_ITEMS {
        items = items.child(rail_item(target, active == Some(target), theme));
    }
    // 二级资料库入口：收藏 / 历史固定在「我的」下方，PC 全页面一键可达。
    let mut library = col().key("nav-library").w_full().gap(4.0).pt(8.0).child(
        el().key("nav-library-divider")
            .w_full()
            .h(1.0)
            .fill(pal.hairline),
    );
    for target in LIBRARY_ITEMS {
        library = library.child(rail_item(target, active == Some(target), theme));
    }
    col()
        .key("nav-rail")
        .w(sidebar_width)
        .h_full()
        .shrink()
        .fill(pal.sheet)
        .border_sides([0.0, 1.0, 0.0, 0.0], pal.hairline)
        .px(12.0)
        .py(16.0)
        .gap(12.0)
        .child(brand)
        .child(items)
        .child(library)
}

/// 手机/窄屏底部导航：三项等宽，当前页用主色图标与加重标签表达。
#[must_use]
pub fn bottom_nav(active: Option<NavTarget>, theme: &Theme) -> El {
    let pal = theme.tv();
    let mut items = row().key("bottom-nav-items").w_full().gap(4.0);
    for target in NAV_ITEMS {
        let selected = bottom_nav_selected(target, active);
        items = items.child(
            col()
                .key(nav_key(target).to_owned())
                .grow(1.0)
                .min_w(0.0)
                .h(56.0)
                .items_center()
                .justify_center()
                .gap(2.0)
                .radius(tv::RADIUS_ITEM)
                .fill(if selected {
                    pal.fill_focus
                } else {
                    Color::TRANSPARENT
                })
                .hover(if selected {
                    pal.fill_focus
                } else {
                    pal.fill_hover
                })
                .press(pal.fill_active)
                .role("button")
                .label(nav_label(target).to_owned())
                .child(nav_icon(target, selected, pal))
                .child(
                    text(nav_label(target).to_owned())
                        .font(rune::TextStyle::new(
                            10.0,
                            if selected { 700.0 } else { 500.0 },
                        ))
                        .color(if selected { pal.ink } else { pal.ink_faint })
                        .max_lines(1),
                )
                .on_press(theme.press(Tap::Nav(target))),
        );
    }
    col()
        .key("bottom-nav")
        .w_full()
        .h(64.0)
        .shrink()
        .fill(pal.sheet)
        .border_sides([1.0, 0.0, 0.0, 0.0], pal.hairline)
        .px(8.0)
        .pt(4.0)
        .pb(4.0)
        .child(items)
}

/// 入口点击动作；`AppState` 在 `poll` 里统一消费。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tap {
    Depot(usize),
    /// 首页推荐货架的海报：扁平下标。
    HomePoster(usize),
    /// 卡片左上角五角星：切换该条目的收藏（首页海报 / 列表 / 搜索结果）。
    CardFavorite(usize),
    /// 卡片封面上的播放图标：直接进入播放器（首页海报 / 列表 / 搜索 / 收藏）。
    CardPlay(usize),
    /// 长按卡片：按片名发起全局搜索（首页海报 / 列表 / 搜索结果）。
    GlobalSearch(usize),
    /// 首页最近观看卡片本身：打开该作品的详情页。
    HomeHistory(usize),
    /// 首页最近观看卡片上的播放角标：直接从上次进度续播。
    HomeHistoryResume(usize),
    /// 列表/首页分类网格底部的「加载更多」按钮：内容不足一屏时也能往下取。
    ListMore,
    /// 首页快捷导航（电视/大屏方向键条目）：搜索/直播/我的。
    HomeMenu(usize),
    /// 首页分类标签：0 推荐，其后依次是分类标签。
    HomeTab(usize),
    /// 首页页头标题：打开范围抽屉（全部片源 / 某个片源）。
    HomeScope,
    /// 范围抽屉里的一行：0 是「全部」，之后按启用中的片源顺序。
    HomeScopeSite(usize),
    /// 关闭首页的浮层（范围 / 筛选），不应用改动。
    HomeSheetClose,
    /// 标签条末尾的「筛选」：打开筛选抽屉。
    HomeFilters,
    /// 筛选抽屉：第 `row` 个条件选第 `value` 个值。
    HomeFilterValue(usize, usize),
    /// 筛选抽屉：第 `row` 个条件回到「全部」。
    HomeFilterClear(usize),
    /// 筛选抽屉的「重置」：所有条件回到「全部」。
    HomeFilterReset,
    /// 筛选抽屉的「确定」：按当前选择重新取分类内容。
    HomeFilterApply,
    /// 主导航（侧栏 / 底部导航）。
    Nav(NavTarget),
    /// 返回上一页/关闭当前浮层。
    Back,
    /// 全屏错误页：重试失败前的请求。
    ErrorRetry,
    /// 首页「管理片源」：进入片源启用/停用与状态页。
    OpenSources,
    /// 管理片源页：切换第几个片源的启用状态。
    SourceToggle(usize),
    /// 管理片源页：打开第几个已启用片源。
    SourceOpen(usize),
    /// 打开设置页。
    OpenSettings,
    /// 重新读取配置。
    ReloadConfig,
    /// 打开设置里的配置地址编辑页。
    OpenConfigUrl,
    /// 首页搜索入口：跳到搜索页。
    OpenSearch,
    /// 手机首页页眉快捷入口：打开收藏页。
    OpenFavorites,
    /// 手机首页页眉快捷入口：打开历史页。
    OpenHistory,
    /// 分类页顶部的片源切换：「全部」，首页聚合所有启用的片源。
    /// 「我的」页的入口行：历史/收藏/内容源/设置。
    MeRow(usize),
    /// 设置一级分组：第几个分组（播放与字幕/内容源/数据与同步/关于）。
    SettingsGroup(usize),
    /// 首页空态：从系统剪贴板读取配置地址并导入。
    PasteConfig,
    /// 直播源加载失败页：重试后台加载。
    LiveRetry,
    /// 详情页的「收藏 / 取消收藏」。
    DetailFavorite,
    /// 详情页简介展开/收起。
    DetailPlotToggle,
    /// 详情页线路下拉展开/收起。
    DetailLineMenu,
    /// 当前文本编辑页/密钥页/翻译服务编辑页的「保存」。
    SaveEdit,
    List(usize),
    /// 播放页下方的「暂停 / 继续」。
    PlayerToggle,
    /// 播放页下方的「上一集」。
    PlayerPrev,
    /// 播放页下方的「下一集」。
    PlayerNext,
    /// 播放页下方的逐帧步进（负数为后退）。
    PlayerStep(i32),
    /// 播放页的快退/快进：按秒相对跳转（负数后退）。
    PlayerSeekBy(i32),
    /// 播放页的倍速按钮：在常用档位之间循环。
    PlayerSpeed,
    PlayerSubtitle,
    PlayerDanmaku,
    PlayerScale,
    PlayerSlower,
    PlayerFaster,
    /// 播放页的静音切换。
    PlayerMute,
    /// 进入或退出系统画中画（仅 macOS/iOS/Web 支持）。
    PlayerPip,
    /// 在多条可用字幕轨之间循环。
    PlayerSubtitleTrack,
    /// 在多个插件弹幕源之间循环。
    PlayerDanmakuTrack,
    /// 在多条音频轨之间循环（Rune `Player::select_audio_track`）。
    PlayerAudioTrack,
    /// 播放页的「弹幕搜索」。
    PlayerDanmakuSearch,
    /// 从本地文件载入字幕。
    PlayerLocalSubtitle,
    /// 导出当前字幕为 SRT 文件。
    PlayerSubtitleExport,
    /// 用公共翻译服务翻译当前字幕并追加为一条本地轨道。
    PlayerSubtitleTranslate,
    /// 分享当前播放地址。
    PlayerShare,
    /// 播放页展开/收起高级设置。
    PlayerMore,
    /// 播放页右上角五角星：收藏 / 取消收藏当前作品。
    PlayerFavorite,
    /// 播放页右上角旋转：移动端切换横竖屏，桌面/Web 旋转画面 90°。
    PlayerRotate,
    /// 播放页右上角锁屏：锁定后隐藏控件并忽略画面手势，只留解锁按钮。
    PlayerLock,
    /// 播放页右上角：投屏当前剧集/频道。
    PlayerCast,
    /// 播放页右上角：播放信息浮层（开/关）。
    PlayerInfo,
    /// 播放页「更多设置」：直接选定画面比例（0 原始 / 1 填充 / 2 缩放）。
    PlayerScaleMode(u8),
    /// 播放页「更多设置」：定时关闭；`0` 关闭，其余为分钟数。
    PlayerSleep(u16),
    /// 播放页「更多设置」：直接选定倍速（0.1 为单位，`10` = 1.0x）。
    PlayerRate(u16),
    /// 播放页「更多设置」：长按倍速档位（0.1 为单位，`20` = 2.0x）。
    PlayerHoldSpeed(u16),
    /// 播放页「更多设置」：开关跳过静音。
    PlayerSkipSilence,
    /// 播放页「更多设置」：从头重播当前剧集。
    PlayerReplay,
    /// 播放页「更多设置」：播放模式（0 自动连播 / 1 单集循环 / 2 播完停止）。
    PlayerPlayMode(u8),
    /// 播放页遥控菜单：按自动连播 → 单集循环 → 播完停止循环切换。
    PlayerPlayModeNext,
    /// 播放页「字幕样式」浮层开关。
    PlayerSubtitleStyle,
    /// 字幕样式浮层：字号百分比（80/100/125/150/175）。
    SubtitleStyleSize(u8),
    /// 打开/关闭画质浮层。
    GradeOpen,
    /// 画质：第 `usize` 项（0 曝光 / 1 对比 / 2 饱和 / 3 色温）设为第 `u8` 档。
    Grade(usize, u8),
    /// 画质四项全部恢复标准。
    GradeReset,
    /// 字幕样式浮层：距底部像素（20/32/44/60/76）。
    SubtitleStyleBottom(u8),
    /// 字幕样式浮层：文字颜色档位（0 白 / 1 黄 / 2 绿 / 3 蓝）。
    SubtitleStyleColor(u8),
    /// 字幕样式浮层：半透明深色背景条开关。
    SubtitleStyleBackground(bool),
    /// 字幕样式浮层：边线样式（0 无 / 1 描边 / 2 阴影 / 3 描边+阴影）。
    SubtitleStyleEdge(u8),
    /// 字幕样式浮层：选择本地字体文件。
    SubtitleStyleFontPick,
    /// 字幕样式浮层：恢复内置字体。
    SubtitleStyleFontReset,
    /// 字幕样式浮层：恢复默认字号/位置/颜色/背景/边线。
    SubtitleStyleReset,
    /// 播放页「弹幕样式」浮层开关。
    PlayerDanmakuStyle,
    /// 弹幕样式浮层：字号百分比（80/100/125/150）。
    DanmakuStyleScale(u8),
    /// 弹幕样式浮层：不透明度百分比（40/60/80/100）。
    DanmakuStyleAlpha(u8),
    /// 弹幕样式浮层：滚动弹幕屏显秒数（4/6/8/10/12）。
    DanmakuStyleSeconds(u8),
    /// 弹幕样式浮层：显示开关；`0` 滚动、`1` 顶部、`2` 底部。
    DanmakuStyleShow(u8, bool),
    /// 弹幕样式浮层：边线样式（0 无 / 1 描边 / 2 阴影 / 3 描边+阴影）。
    DanmakuStyleEdge(u8),
    /// 弹幕样式浮层：文字加粗开关。
    DanmakuStyleBold(bool),
    /// 弹幕样式浮层：恢复默认字号/不透明度/屏显时长/显示范围/边线/加粗。
    DanmakuStyleReset,
    /// 播放页内错误层：重试当前剧集/频道。
    PlayerRetry,
    /// 播放页内错误层：换一个片源。
    PlayerSwitchSource,
    /// 字幕提前 0.5 秒。
    PlayerSubtitleEarlier,
    /// 字幕延后 0.5 秒。
    PlayerSubtitleLater,
    /// 播放页的「选集」。
    PlayerEpisodes,
    /// 播放页的「线路」。
    PlayerLines,
    /// 播放页「音轨翻译」入口。
    PlayerVoiceSubtitle,
    /// 音轨翻译面板：开始/停止。
    VoiceToggle,
    /// 音轨翻译面板：切换目标语言。
    VoiceLanguage,
    /// 把当前位置设为片头。
    PlayerOpening,
    /// 片头恢复自动。
    PlayerOpeningReset,
    /// 把当前位置设为片尾。
    PlayerEnding,
    /// 片尾恢复自动。
    PlayerEndingReset,
    /// 打开/收起片头片尾时长浮层（长按标记按钮或「更多设置」入口）。
    PlayerSkipSheet,
    /// 片头时长（秒）；`0` 表示关闭片头跳过。
    PlayerOpeningDuration(u16),
    /// 片尾时长（秒）；`0` 表示关闭片尾跳过。
    PlayerEndingDuration(u16),
    /// 片头时长浮层：应用手填的时长输入。
    PlayerOpeningApply,
    /// 片尾时长浮层：应用手填的时长输入。
    PlayerEndingApply,
    /// 选集倒序/正序切换。
    PlayerRevSort,
    /// 倒序播放/正序播放切换。
    PlayerRevPlay,
    /// 字幕站启用页的站点行。
    SubtitleService(usize),
    /// 翻译服务列表页的服务行。
    TranslationService(usize),
    /// 翻译服务编辑页的可选模型行。
    TranslationModel(usize),
    /// 翻译服务编辑页的「测试连接」按钮。
    TranslationTest,
    /// 翻译服务列表页的「自动排序」按钮。
    TranslationAutoSort,
    /// 翻译服务列表页的「上移」按钮。
    TranslationMoveUp,
    /// 翻译服务列表页的「下移」按钮。
    TranslationMoveDown,
    /// ChatGPT 账号页的已保存账号行。
    ChatGptProfile(usize),
    /// ChatGPT 账号页的「登录」按钮。
    ChatGptSignIn,
    /// ChatGPT 账号页的「取消登录」按钮。
    ChatGptCancel,
    /// ChatGPT 账号页的「退出登录」按钮。
    ChatGptSignOut,
    /// ChatGPT 账号页的「管理用量」按钮。
    ChatGptUsage,
    /// 弹幕搜索页的「搜索」按钮。
    DanmakuSearchSubmit,
    /// 弹幕搜索页的「弹幕库地址」按钮。
    DanmakuSearchSettings,
    /// 弹幕搜索页的结果行。
    DanmakuResult(usize),
    /// 投屏页的设备行。
    Cast(usize),
    /// 投屏控制：音量 -10。
    CastVolumeDown,
    /// 投屏控制：音量 +10。
    CastVolumeUp,
    /// 投屏控制：静音/恢复。
    CastMute,
    /// 投屏控制：后退 10 秒。
    CastSeekBack,
    /// 投屏控制：前进 10 秒。
    CastSeekForward,
    /// 投屏控制：停止播放。
    CastStop,
    /// 插件对话框的「复制」按钮（复制消息正文）。
    DialogCopy,
    /// 插件对话框里第几个输入项（文本聚焦或下拉切值）。
    DialogField(usize),
    /// 插件对话框里第几个按钮。
    DialogButton(usize),
    /// 网页登录页的「在外部浏览器打开」。
    WebExternal,
    /// 网页登录页的「完成登录」：读回 Cookie 并保存。
    WebComplete,
    /// 网页登录页的「返回」。
    WebClose,
    /// 更新页的「更新 / 安装 / 重试」按钮。
    UpdateConfirm,
    /// 更新页的「稍后 / 取消下载」按钮。
    UpdateCancel,
    Flag(usize),
    /// 详情页线路分组标题：折叠/展开第几个同名线路簇。
    LineGroup(usize),
    Episode(usize),
    /// 选集浮层的剧集范围页（每页 30 集）：只切换展示页，不改变当前选中集。
    EpisodeRange(usize),
    Live(usize),
    /// 直播分组标题：点一次切到下一组。
    LiveGroup,
    /// 直播分组侧栏：直接选中第几组（分组列）。
    LiveGroupAt(usize),
    /// 直播源标题：点一次切到下一个配置源。
    LiveSource,
    Search(usize),
    /// 历史页卡片：打开该作品的详情页。
    HistoryDetail(usize),
    /// 历史页卡片上的播放角标（以及 Enter）：直接从上次进度续播。
    History(usize),
    /// 历史页工具栏的「清空观看历史」图标按钮（需二次点击确认）。
    HistoryClear,
    /// 历史卡片右上角的行内删除：移除第几条并进入可撤销状态。
    HistoryDeleteAt(usize),
    Favorite(usize),
    /// 收藏页工具栏的「清空收藏」图标按钮（需二次点击确认）。
    FavoriteClear,
    /// 收藏卡片右上角的行内删除。
    FavoriteDeleteAt(usize),
    /// 撤销最近一次历史/收藏删除。
    LibraryUndo,
    /// 历史/收藏工具栏：切换正序/倒序。
    LibrarySort,
    /// 历史/收藏工具栏：切换按天/按月分组。
    LibraryGroup,
    /// 历史/收藏工具栏：清除搜索关键词。
    LibraryClearQuery,
    /// 节目单行。
    Epg(usize),
    Settings(usize),
    /// 插件管理页的插件行。
    Plugin(usize),
    /// 插件管理页的「详情」行：展开/收起来源地址。
    PluginDetail,
    /// 插件管理页的「清除选中缓存」。
    PluginClear,
}

/// 跨视图传递点击结果的队列；视图只入队，状态机负责执行。
#[derive(Debug, Clone, Default)]
pub struct Taps(Arc<Mutex<Vec<Tap>>>);

impl Taps {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 记一次点击；点击队列的锁已中毒时返回 `false`（此时进程里已有线程 panic，点击丢弃）。
    pub fn push(&self, tap: Tap) -> bool {
        match self.0.lock() {
            Ok(mut taps) => {
                taps.push(tap);
                true
            }
            Err(_) => false,
        }
    }

    /// 取走当前积压的点击。
    #[must_use]
    pub fn drain(&self) -> Vec<Tap> {
        self.0
            .lock()
            .map(|mut taps| std::mem::take(&mut *taps))
            .unwrap_or_default()
    }
}

/// 一个视图的主题上下文：外观（深/浅）、对应的 token 与点击队列。
///
/// 每个 `view()` 开头构造一次并传给各个原语，取代逐个传 `dark` / `taps`：
/// 调用处不再出现含义不明的布尔值，原语也不必各自重建 token。
#[derive(Debug, Clone)]
pub struct Theme {
    /// 是否深色外观；语义取用请用 [`Theme::is_dark`]。
    dark: bool,
    /// 点击入队队列（内部是 `Arc`，克隆只增加引用计数）。
    taps: Taps,
}

impl Theme {
    /// 按外观与点击队列构造视图上下文。
    #[must_use]
    pub fn new(dark: bool, taps: &Taps) -> Self {
        Self {
            dark,
            taps: taps.clone(),
        }
    }

    /// 是否深色外观。
    #[must_use]
    pub fn is_dark(&self) -> bool {
        self.dark
    }

    /// TV 视觉调色板：页面视觉的唯一颜色来源。
    #[must_use]
    pub fn tv(&self) -> tv::Palette {
        tv::Palette::new(self.dark)
    }

    /// 把一次点击排进队列并请求下一帧。
    #[must_use]
    pub fn press(&self, tap: Tap) -> TxHandler {
        let taps = self.taps.clone();
        TxHandler::any(move |tx| {
            taps.push(tap);
            tx.request_poll();
        })
    }

    /// 长按把一次点击排进队列（卡片长按全局搜索）；直接挂到 `on_long_press_handler`。
    #[must_use]
    pub fn long_press(&self, tap: Tap) -> rune::PointerHandler {
        let taps = self.taps.clone();
        rune::PointerHandler::any(move |_event, tx: &mut rune::Tx| {
            taps.push(tap);
            tx.request_poll();
        })
    }
}

/// 胶囊按钮的统一外观参数：高度、内边距、底色、悬停色、描边与文字。
struct PillSpec<'a> {
    label: &'a str,
    key: String,
    height: f32,
    px: f32,
    fill: Color,
    hover: Color,
    border: Option<Color>,
    font: rune::TextStyle,
    color: Color,
}

/// 胶囊宽度的下限，按字符估算而不靠文本测量。
///
/// Android 上含空格/ASCII/符号的标签，测量值比实际绘制窄两成左右：换行按测量值把三个胶囊排进一行，
/// 再按绘制值把它们压到行宽里，长标签就成了省略号。给胶囊一个不小于绘制宽度的 `min_w`，
/// 「排得下」与「画得下」才用同一个数。纯中日韩文字按 1em 计，与实测只差末尾 2pt 的余量。
fn pill_width_floor(label: &str, font: &rune::TextStyle, px: f32) -> f32 {
    let em: f32 = label
        .chars()
        .map(|c| match c {
            ' ' => 0.3,
            '0'..='9' => 0.62,
            'A'..='Z' => 0.65,
            'a'..='z' => 0.55,
            _ => 1.0,
        })
        .sum();
    let bold = if font.weight >= 600.0 { 1.05 } else { 1.0 };
    em * font.size * bold + font.tracking * label.chars().count() as f32 + 2.0 * px + 2.0
}

/// 构建胶囊按钮：统一圆角、居中、无障碍角色、单行截断与按压缩放。
fn pill(spec: PillSpec<'_>) -> El {
    let mut button = el()
        .key(spec.key)
        .h(spec.height)
        .min_w(pill_width_floor(spec.label, &spec.font, spec.px))
        .px(spec.px)
        .radius(tv::RADIUS_PILL)
        .hit_slop(tv::touch_slop(spec.height))
        .fill(spec.fill)
        .hover(spec.hover)
        .press(spec.hover)
        .press_scale(crate::tv::PRESS_SCALE_SOFT);
    if let Some(border) = spec.border {
        button = button.border(1.0, border);
    }
    button
        .center()
        .role("button")
        .label(spec.label.to_owned())
        .child(
            text(spec.label.to_owned())
                .font(spec.font)
                .color(spec.color)
                .max_lines(1),
        )
}

/// 不带点击回调的按钮外观；调用方需要直接改自身状态时用 `.on_press(..)` 补上。
#[must_use]
pub fn plain_button(label: &str, key: String, theme: &Theme) -> El {
    let pal = theme.tv();
    pill(PillSpec {
        label,
        key,
        height: 36.0,
        px: 16.0,
        fill: pal.fill_normal,
        hover: pal.fill_hover,
        border: Some(pal.stroke_control),
        font: rune::TextStyle::new(14.0, 500.0),
        color: pal.ink,
    })
}

/// 表单输入框外壳：给原生 `text_input` 一个可见的描边与 44pt 高度，让「这里可以输入」一眼可见。
/// 输入元素本身保留自己的 key、占位符与回调。
#[must_use]
pub fn field_box(input: El, theme: &Theme) -> El {
    field_box_state(input, theme, false)
}

/// 带焦点态的输入框外框：圆角矩形输入框，聚焦时换高亮描边。
#[must_use]
pub fn field_box_state(input: El, theme: &Theme, focused: bool) -> El {
    let pal = theme.tv();
    row()
        .w_full()
        .min_h(48.0)
        .px(16.0)
        .py(2.0)
        .radius(tv::RADIUS_CARD)
        .fill(if focused {
            pal.fill_focus
        } else {
            pal.fill_normal
        })
        .border(
            if focused { tv::FOCUS_STROKE } else { 1.0 },
            if focused {
                pal.stroke_focus
            } else {
                pal.stroke_control
            },
        )
        .items_center()
        // 输入元素自身 44pt 高（透明外框补足 4pt 到 48）：点按热区与无障碍目标都过 44pt；
        // 文本、占位文案与光标用 align_y 在 44pt 盒内垂直居中，否则默认顶对齐会明显偏上。
        .child(input.align_y(Align::Center).w_full().min_h(tv::TOUCH_MIN))
}

/// 按钮/胶囊：28pt 圆角、1dp 柔描边、14sp 文字。
#[must_use]
pub fn tap_button(label: &str, key: String, theme: &Theme, tap: Tap) -> El {
    plain_button(label, key, theme).on_press(theme.press(tap))
}

/// 分段选择里的一档：选中时实心主色、未选中时普通描边，用于画面比例、定时关闭这类
/// 互斥但只有两三档的设置。
#[must_use]
pub fn tap_button_selected(
    label: &str,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    let pal = theme.tv();
    let (fill, border, color) = if selected {
        (pal.primary, pal.primary, pal.on_primary)
    } else {
        (pal.fill_normal, pal.stroke_control, pal.ink)
    };
    pill(PillSpec {
        label,
        key,
        height: 36.0,
        px: 16.0,
        fill,
        hover: if selected {
            Color::WHITE.alpha(0.14)
        } else {
            pal.fill_hover
        },
        border: Some(border),
        font: rune::TextStyle::new(14.0, if selected { 700.0 } else { 500.0 }),
        color,
    })
    .on_press(theme.press(tap))
}

/// 破坏性操作按钮：危险色文字 + 普通描边，和主操作/普通按钮拉开层级。
#[must_use]
pub fn tap_button_danger(label: &str, key: String, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    pill(PillSpec {
        label,
        key,
        height: 36.0,
        px: 16.0,
        fill: Color::TRANSPARENT,
        hover: pal.danger.alpha(0.12),
        border: Some(pal.danger.alpha(0.36)),
        font: rune::TextStyle::new(14.0, 500.0),
        color: pal.danger,
    })
    .on_press(theme.press(tap))
}

/// 图标按钮：40pt 圆形矢量图标按钮（透明热区补到 44pt），用于工具栏里的单个图标操作。
#[must_use]
pub fn tap_icon_button(label: &str, icon: El, key: String, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    el().key(key)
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

/// 危险图标按钮：常态为透明底 + 危险色描边与图标；`armed=true` 时实心危险色底，
/// 提示需要再次点击确认才执行。
#[must_use]
pub fn tap_icon_button_danger(
    label: &str,
    icon: El,
    key: String,
    theme: &Theme,
    tap: Tap,
    armed: bool,
) -> El {
    let pal = theme.tv();
    let (fill, hover, press, border) = if armed {
        (
            pal.danger,
            Color::WHITE.alpha(0.14),
            Color::BLACK.alpha(0.12),
            pal.danger,
        )
    } else {
        (
            Color::TRANSPARENT,
            pal.danger.alpha(0.12),
            pal.danger.alpha(0.20),
            pal.danger.alpha(0.36),
        )
    };
    el().key(key)
        .w(40.0)
        .h(40.0)
        .radius(20.0)
        .hit_slop(tv::touch_slop(40.0))
        .fill(fill)
        .hover(hover)
        .press(press)
        .press_scale(crate::tv::PRESS_SCALE_ICON)
        .border(1.0, border)
        .center()
        .role("button")
        .label(label.to_owned())
        .help(label.to_owned())
        .child(icon)
        .on_press(theme.press(tap))
}

/// 主操作按钮：实心高对比底色 + 柔和主色光晕，一屏只放一个，放在页面/详情的首要动作位。
#[must_use]
pub fn tap_button_primary(label: &str, key: String, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    el().key(key)
        .h(44.0)
        .px(24.0)
        .radius(tv::RADIUS_PILL)
        .fill(pal.primary)
        .hover(Color::WHITE.alpha(0.14))
        .press(Color::BLACK.alpha(0.12))
        .hover_brightness(1.05)
        .press_scale(crate::tv::PRESS_SCALE_SOFT)
        .shadow(
            tv::SHADOW_POPOVER.0,
            tv::SHADOW_POPOVER.1,
            pal.primary.alpha(if pal.dark { 0.22 } else { 0.16 }),
        )
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            text(label.to_owned())
                .font(rune::TextStyle::new(14.0, 700.0))
                .color(pal.on_primary)
                .max_lines(1),
        )
        .on_press(theme.press(tap))
}

/// 可点击的菜单行：点击只入队，不直接改状态。
#[must_use]
pub fn tap_row(label: &str, selected: bool, key: String, theme: &Theme, tap: Tap) -> El {
    tap_row_h(label, selected, key, theme, tap, tv::TOUCH_MIN)
}

/// 带 32×48 封面的可点行；没有封面时与原菜单行一致。
#[must_use]
pub fn tap_row_with_cover(
    label: &str,
    cover: Option<&rune::Image>,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    tap_row_with_image(
        label,
        cover,
        (32.0, 48.0),
        SurfaceFit::Fill,
        selected,
        key,
        theme,
        tap,
    )
}

/// 带 48×36 台标的可点行；图标按比例落在方框内。
#[must_use]
pub fn tap_row_with_icon(
    label: &str,
    icon: Option<&rune::Image>,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    tap_row_with_image(
        label,
        icon,
        (48.0, 36.0),
        SurfaceFit::Fit,
        selected,
        key,
        theme,
        tap,
    )
}

#[allow(clippy::too_many_arguments, reason = "两个公开包装共用一套行布局")]
fn tap_row_with_image(
    label: &str,
    image: Option<&rune::Image>,
    size: (f32, f32),
    fit: SurfaceFit,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    let pal = theme.tv();
    let mut content = row().w_full().h_full().px(16.0).gap(12.0).items_center();
    if let Some(image) = image {
        content = content.child(
            el().key(format!("{key}-cover"))
                .w(size.0)
                .h(size.1)
                .radius(tv::RADIUS_ITEM)
                .a11y_hidden()
                .pixels_fit(image.pixels(), fit),
        );
    }
    content = content.child(
        text(label.to_owned())
            .font(tv::body_style())
            .color(pal.ink)
            .grow(1.0)
            .max_lines(1),
    );
    el().key(key)
        .w_full()
        .h(56.0)
        .radius(tv::RADIUS_ITEM)
        .continuous_corners()
        .fill(if selected {
            pal.fill_focus
        } else {
            Color::TRANSPARENT
        })
        .hover(pal.fill_hover)
        .press(pal.fill_active)
        .press_scale(crate::tv::PRESS_SCALE_SURFACE)
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .child(content)
        .on_press(theme.press(tap))
}

/// 指定行高的可点菜单行；设置页行数多时压缩到 `height`。
#[must_use]
pub fn tap_row_h(
    label: &str,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
    height: f32,
) -> El {
    menu_row(label, selected, key, theme)
        .h(height)
        .on_press(theme.press(tap))
}

/// 设置行的语义色：普通行，或需要小心的破坏性操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowTone {
    Normal,
    Danger,
}

/// 设置行：18sp 标签居左、16sp 当前值弱化靠右，选中行高亮描边。
#[must_use]
pub fn setting_row(
    label: &str,
    value: &str,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    setting_row_toned(label, value, selected, RowTone::Normal, key, theme, tap)
}

/// 带语义色的设置行：`RowTone::Danger` 把标签染成危险色，用于清空/恢复等不可逆操作。
///
/// 常态透明，放在 [`card_group`] 里成为分组列表；选中行用加浓底 + 主色描边。
#[must_use]
pub fn setting_row_toned(
    label: &str,
    value: &str,
    selected: bool,
    tone: RowTone,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    let pal = theme.tv();
    let label_color = match tone {
        RowTone::Normal => pal.ink,
        RowTone::Danger => pal.danger,
    };
    let value_color = match tone {
        RowTone::Normal => pal.ink_muted,
        RowTone::Danger => pal.danger,
    };
    let mut content = row()
        .w_full()
        .h_full()
        .px(16.0)
        .gap(12.0)
        .items_center()
        .child(
            text(label.to_owned())
                .font(rune::TextStyle::new(16.0, 500.0))
                .color(label_color)
                .grow(1.0)
                .max_lines(1),
        );
    if !value.is_empty() {
        content = content.child(
            text(value.to_owned())
                .font(tv::label_style())
                .color(value_color)
                .max_lines(1),
        );
    }
    el().key(key)
        .w_full()
        .h(56.0)
        .radius(tv::RADIUS_ITEM)
        .continuous_corners()
        .fill(if selected {
            pal.fill_focus
        } else {
            Color::TRANSPARENT
        })
        .hover(pal.fill_hover)
        .press(pal.fill_active)
        .press_scale(crate::tv::PRESS_SCALE_SURFACE)
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .child(content)
        .on_press(theme.press(tap))
}

/// 带前置矢量图标的导航行：图标瓷 + 标题 + 可选摘要 + 右尖括号。
#[allow(
    clippy::too_many_arguments,
    reason = "行构件：标签/摘要/图标/选中/语义色/键/主题/动作"
)]
#[must_use]
pub fn setting_row_icon(
    label: &str,
    value: &str,
    icon: El,
    selected: bool,
    tone: RowTone,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    let pal = theme.tv();
    let (label_color, value_color) = match tone {
        RowTone::Normal => (pal.ink, pal.ink_muted),
        RowTone::Danger => (pal.danger, pal.danger),
    };
    let mut content = row()
        .w_full()
        .h_full()
        .px(16.0)
        .gap(12.0)
        .items_center()
        .child(
            el().w(36.0)
                .h(36.0)
                .radius(tv::RADIUS_ITEM)
                .fill(pal.fill_normal)
                .center()
                .child(icon),
        )
        .child(
            text(label.to_owned())
                .font(rune::TextStyle::new(16.0, 500.0))
                .color(label_color)
                .grow(1.0)
                .max_lines(1),
        );
    if !value.is_empty() {
        content = content.child(
            text(value.to_owned())
                .font(tv::label_style())
                .color(value_color)
                .max_lines(1),
        );
    }
    content = content.child(icons::chevron_right(16.0, pal.ink_faint));
    el().key(key)
        .w_full()
        .h(56.0)
        .radius(tv::RADIUS_ITEM)
        .continuous_corners()
        .fill(if selected {
            pal.fill_focus
        } else {
            Color::TRANSPARENT
        })
        .hover(pal.fill_hover)
        .press(pal.fill_active)
        .press_scale(crate::tv::PRESS_SCALE_SURFACE)
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .child(content)
        .on_press(theme.press(tap))
}

/// 分组列表容器：抬升表面 + 圆角外框；行间用一条 8% 细线分隔。
#[must_use]
pub fn card_group(key: &str, rows: Vec<El>, theme: &Theme) -> El {
    let pal = theme.tv();
    let count = rows.len();
    let mut group = col()
        .key(key.to_owned())
        .w_full()
        .radius(tv::RADIUS_CARD)
        .continuous_corners()
        .fill(pal.surface)
        .border(1.0, pal.stroke_soft)
        .clip_rounded(tv::RADIUS_CARD)
        .py(tv::SPACE_1);
    for (index, row_el) in rows.into_iter().enumerate() {
        group = group.child(row_el);
        if index + 1 < count {
            group = group.child(
                row()
                    .w_full()
                    .h(1.0)
                    .px(16.0)
                    .child(el().w_full().h(1.0).fill(pal.hairline)),
            );
        }
    }
    group
}

/// 分节标题：大标题 + 可选右侧操作（「更多 / 加载下一页」）。
#[must_use]
pub fn section_header(key: &str, title: &str, trailing: Option<El>, theme: &Theme) -> El {
    let pal = theme.tv();
    let mut head = row()
        .w_full()
        .h(36.0)
        .items_center()
        .key(key.to_owned())
        .child(
            text(title.to_owned())
                .font(tv::section_style())
                .color(pal.ink),
        );
    if let Some(trailing) = trailing {
        head = head.child(el().grow(1.0)).child(trailing);
    }
    head
}

/// 单张海报卡的宽度上限：宽屏 6 列时卡片较窄，超过这个宽度会让封面显得过宽。
const CARD_MAX_WIDTH: f32 = 320.0;

/// 当前视口下 TV 海报卡的（卡片宽, 封面高）：按列数、页边距与 16pt 间距均分可用宽度，
/// 封面高由 TV 默认比例 0.75（宽/高）计算。
fn poster_metrics() -> (f32, f32) {
    let class = responsive::current();
    let window_w = rune::memo::window_size().map_or(960.0, |(w, _)| w);
    // 侧栏占用的宽度不属于内容区；不减掉就会在桌面把末列挤出可视范围。
    let width = (window_w - class.sidebar_width()).min(class.content_max_width());
    let pad = if class.uses_bottom_nav() {
        tv::PAGE_PAD_COMPACT
    } else {
        tv::PAGE_PAD
    };
    let columns = responsive::columns(class) as f32;
    let usable = (width - 2.0 * pad - tv::PAGE_GAP * (columns - 1.0)).max(64.0);
    let card_w = (usable / columns).clamp(96.0, CARD_MAX_WIDTH);
    let cover_h = (card_w / tv::POSTER_ASPECT).clamp(128.0, 480.0);
    (card_w, cover_h)
}

/// 卡片上的行内操作（如右上角移除单条）：动作与无障碍名称。
#[derive(Debug, Clone, Copy)]
pub struct CardAction<'a> {
    /// 点击后入队的动作。
    pub tap: Tap,
    /// 无障碍名称（如「从列表移除」）。
    pub label: &'a str,
}

/// 卡片右上角的行内操作按钮（如移除单条历史/收藏）。
fn card_delete_button(key: String, action: CardAction<'_>, theme: &Theme) -> El {
    let pal = theme.tv();
    el().key(key)
        .w(28.0)
        .h(28.0)
        .radius(14.0)
        .hit_slop(tv::touch_slop(28.0))
        .fill(Color::BLACK.alpha(0.68))
        .hover(Color::BLACK.alpha(0.88))
        .press(Color::BLACK.alpha(0.94))
        .press_scale(crate::tv::PRESS_SCALE_ICON)
        .border(1.0, pal.overlay_stroke)
        .center()
        .role("button")
        .label(action.label.to_owned())
        .help(action.label.to_owned())
        .child(icons::close(13.0, Color::WHITE.alpha(0.94)))
        .on_press(theme.press(action.tap))
}

/// 把行内操作按钮固定在卡片右上角，不挡住标题与进度条。
fn card_delete_row(key: String, action: CardAction<'_>, theme: &Theme) -> El {
    row()
        .absolute(0.0, 0.0)
        .w_full()
        .justify_end()
        .pt(8.0)
        .pr(8.0)
        .child(card_delete_button(key, action, theme))
}

/// TV 海报卡字段：标题、备注角标、年份/站点角标与封面。
#[derive(Debug, Clone, Copy)]
pub struct PosterCard<'a> {
    /// 卡片名称（名称条）。
    pub title: &'a str,
    /// 封面右下角备注角标（如「已完结」「更新至 12 集」）。
    pub remark: Option<&'a str>,
    /// 封面左上角年份角标（`year`）。
    pub year: Option<&'a str>,
    /// 封面左上角站点角标（`site`）。
    pub site: Option<&'a str>,
    /// 封面左下角记录时间角标（历史/收藏页用）；`None` 或不显示。
    pub time: Option<&'a str>,
    /// 封面图；缺失时留同尺寸底色块。
    pub cover: Option<&'a rune::Image>,
    /// 右上角行内操作（如移除单条收藏）；`None` 时不画按钮。
    pub delete: Option<CardAction<'a>>,
    /// 封面左上角五角星收藏角标：`Some(true)` 实心（已收藏），`Some(false)` 空心；
    /// `None` 不画星标。
    pub favorite: Option<bool>,
    /// 五角星点击动作（切换收藏）；`None` 时星标仅作状态显示。
    pub favorite_tap: Option<Tap>,
    /// 长按整张卡片的动作（全局搜索该片名）；`None` 不挂长按。
    pub long_press: Option<Tap>,
    /// 封面中央播放图标的动作（直接进播放器）；`None` 时图标只作装饰。
    pub play_tap: Option<Tap>,
}

/// 海报卡：3:4 封面 + 角标 + 封面下方片名；悬停浮起并浮出中央播放键。
#[must_use]
pub fn vod_card(card: PosterCard<'_>, selected: bool, key: String, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    let (card_width, cover_height) = poster_metrics();
    let cover_key = format!("{key}-cover");
    let cover_box = match card.cover {
        Some(image) => el()
            .key(cover_key)
            .w_full()
            .h(cover_height)
            .radius(tv::RADIUS_CARD)
            .continuous_corners()
            .a11y_hidden()
            .pixels_fit(image.pixels(), SurfaceFit::Fill),
        // 默认海报：深色渐变面 + 线性播放三角，任何主题下都看得出是待放的海报。
        None => el()
            .w_full()
            .h(cover_height)
            .radius(tv::RADIUS_CARD)
            .continuous_corners()
            .gradient(
                Color::srgb_u8(0x2c, 0x33, 0x46),
                Color::srgb_u8(0x12, 0x14, 0x1d),
            )
            .center()
            .child(
                col()
                    .items_center()
                    .gap(8.0)
                    .child(icons::play(Color::WHITE.alpha(0.64)))
                    .child(
                        el().w(24.0)
                            .h(2.0)
                            .radius(1.0)
                            .fill(Color::WHITE.alpha(0.22)),
                    ),
            ),
    };
    let mut stack = col()
        .w_full()
        .h(cover_height)
        .radius(tv::RADIUS_CARD)
        .continuous_corners()
        .clip_rounded(tv::RADIUS_CARD)
        .fill(pal.fill_normal)
        .shadow(tv::SHADOW_CARD.0, tv::SHADOW_CARD.1, pal.shadow)
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .child(cover_box);
    // 悬停层：底部渐变压暗 + 中央玻璃播放键；常态完全透明，指针悬停时淡入。
    let mut play_chip = el()
        .key(format!("{key}-play"))
        .w(44.0)
        .h(44.0)
        .radius(22.0)
        .fill(Color::BLACK.alpha(0.52))
        .border(1.0, pal.overlay_stroke)
        .center()
        .child(icons::play(Color::WHITE));
    if let Some(play_tap) = card
        .play_tap
        .filter(|_| crate::responsive::has_hover_pointer())
    {
        play_chip = play_chip
            .hit_slop(8.0)
            .hover(Color::WHITE.alpha(0.12))
            .press_scale(crate::tv::PRESS_SCALE_ICON)
            .role("button")
            .label(crate::t!("player.play").to_owned())
            .help(crate::t!("player.play").to_owned())
            .on_press(theme.press(play_tap));
    }
    stack = stack.child(
        col()
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .linear_gradient(
                std::f32::consts::PI,
                [(0.35, Color::TRANSPARENT), (1.0, Color::BLACK.alpha(0.58))],
            )
            .center()
            .child(play_chip)
            .group_opacity(0.0, 1.0),
    );
    let mut tags = row().absolute(8.0, 8.0).gap(4.0).items_center();
    let mut has_tags = false;
    if let Some(active) = card.favorite {
        let color = if active {
            Color::srgb_u8(0xff, 0xd1, 0x66)
        } else {
            pal.on_badge.alpha(0.9)
        };
        let star_label = if active {
            crate::t!("detail.favorite_on")
        } else {
            crate::t!("detail.favorite_off")
        }
        .to_owned();
        let mut star = el()
            .key(format!("{key}-fav"))
            .w(24.0)
            .h(24.0)
            .radius(12.0)
            .fill(pal.badge)
            .center()
            .child(icons::star_at(active, color, 13.0));
        if let Some(tap) = card.favorite_tap {
            star = star
                .hit_slop(12.0)
                .hover(Color::BLACK.alpha(0.9))
                .press_scale(crate::tv::PRESS_SCALE_ICON)
                .role("button")
                .label(star_label.clone())
                .help(star_label)
                .on_press(theme.press(tap));
        }
        tags = tags.child(star);
        has_tags = true;
    }
    if let Some(year) = card.year.filter(|value| !value.is_empty()) {
        tags = tags.child(card_badge(format!("{key}-year"), year, pal.badge_year, pal));
        has_tags = true;
    }
    if let Some(site) = card.site.filter(|value| !value.is_empty()) {
        tags = tags.child(card_badge(format!("{key}-site"), site, pal.badge_site, pal));
        has_tags = true;
    }
    if has_tags {
        stack = stack.child(tags);
    }
    if let Some(remark) = card.remark.filter(|value| !value.is_empty()) {
        let badge = card_badge(format!("{key}-remark"), remark, pal.badge, pal);
        stack = stack.child(
            col()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .justify_end()
                .items_end()
                .pr(8.0)
                .pb(8.0)
                .child(badge),
        );
    }
    if let Some(time) = card.time.filter(|value| !value.is_empty()) {
        let badge = card_badge(format!("{key}-time"), time, pal.badge, pal);
        stack = stack.child(
            col()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .justify_end()
                .items_start()
                .pl(8.0)
                .pb(8.0)
                .child(badge),
        );
    }
    if let Some(delete) = card.delete {
        stack = stack.child(card_delete_row(format!("{key}-delete"), delete, theme));
    }
    let name = col().w_full().px(2.0).pt(8.0).pb(2.0).child(
        text(card.title.to_owned())
            .w_full()
            .font(tv::card_name_style())
            .color(pal.ink)
            .max_lines(1),
    );
    let mut card_el = col()
        .key(key)
        .w(card_width)
        .hover_group()
        .hover_scale(crate::tv::HOVER_SCALE_CARD)
        .press_scale(crate::tv::PRESS_SCALE_CARD)
        .on_press(theme.press(tap))
        .child(stack)
        .child(name);
    if let Some(long_press) = card.long_press {
        card_el = card_el.on_long_press_handler(theme.long_press(long_press));
    }
    card_el
}

/// 单张海报卡（简化接口）：`subtitle` 作备注角标；需要年份/站点角标时用 [`vod_card`]。
#[allow(
    clippy::too_many_arguments,
    reason = "卡片需要标题/副题/封面/选中/键/主题/点击队列/动作"
)]
#[must_use]
pub fn poster_card(
    title: &str,
    subtitle: Option<&str>,
    cover: Option<&rune::Image>,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
) -> El {
    vod_card(
        PosterCard {
            title,
            remark: subtitle,
            year: None,
            site: None,
            time: None,
            cover,
            delete: None,
            favorite: None,
            favorite_tap: None,
            long_press: None,
            play_tap: None,
        },
        selected,
        key,
        theme,
        tap,
    )
}

/// 续播卡片字段：16:9 横图、标题、剧集/剩余时长副标题与观看进度。
#[derive(Debug, Clone, Copy)]
pub struct ResumeCard<'a> {
    /// 片名。
    pub title: &'a str,
    /// 副标题（剧集与剩余时长，如「第2集 · 剩余 12 分钟」）。
    pub subtitle: &'a str,
    /// 观看进度 0..1；不大于 0 时不画进度条。
    pub progress: f32,
    /// 封面图；缺失时用渐变占位。
    pub cover: Option<&'a rune::Image>,
    /// 内容源（站点名）角标，显示在封面左上角；`None` 或不显示。
    pub site: Option<&'a str>,
    /// 记录时间角标，与内容源并排显示在封面左上角；`None` 或不显示。
    pub time: Option<&'a str>,
    /// 卡片宽度；缺省按设备档位（手机 248 / 桌面 300）。
    pub width: Option<f32>,
    /// 右上角行内操作（如移除单条历史）；`None` 时不画按钮。
    pub delete: Option<CardAction<'a>>,
}

/// 续播卡片：16:9 横图铺满，底部渐变压暗放标题与副标题，底边一条观看进度条。
///
/// 与竖版海报卡区分开：首页「继续观看」和历史页都用它，一眼知道看到哪儿、还差多久。
#[must_use]
pub fn resume_card(
    card: ResumeCard<'_>,
    selected: bool,
    key: String,
    theme: &Theme,
    tap: Tap,
    play_tap: Tap,
) -> El {
    let pal = theme.tv();
    let width = card
        .width
        .unwrap_or(if responsive::current().uses_bottom_nav() {
            248.0
        } else {
            300.0
        });
    let height = width * 9.0 / 16.0;
    let cover = match card.cover {
        Some(image) => el()
            .key(format!("{key}-cover"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .radius(tv::RADIUS_CARD)
            .continuous_corners()
            .a11y_hidden()
            .pixels_fit(image.pixels(), SurfaceFit::Fill),
        None => el()
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .radius(tv::RADIUS_CARD)
            .gradient(
                Color::srgb_u8(0x2c, 0x33, 0x46),
                Color::srgb_u8(0x12, 0x14, 0x1d),
            )
            .center()
            .child(icons::play(Color::WHITE.alpha(0.6))),
    };
    let mut footer = col()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .justify_end()
        .px(16.0)
        .pb(12.0)
        .gap(4.0)
        .child(
            text(card.title.to_owned())
                .key(format!("{key}-title"))
                .w_full()
                .font(rune::TextStyle::new(16.0, 700.0))
                .color(Color::WHITE)
                .max_lines(1),
        );
    if !card.subtitle.is_empty() {
        footer = footer.child(
            text(card.subtitle.to_owned())
                .key(format!("{key}-subtitle"))
                .w_full()
                .font(tv::caption_style())
                .color(Color::WHITE.alpha(0.84))
                .max_lines(1),
        );
    }
    if card.progress > 0.0 {
        let progress = card.progress.clamp(0.0, 1.0);
        footer = footer.child(
            col().w_full().pt(4.0).child(
                row()
                    .key(format!("{key}-progress"))
                    .w_full()
                    .h(4.0)
                    .radius(2.0)
                    .fill(Color::WHITE.alpha(0.24))
                    .child(
                        row()
                            .h_full()
                            .w_frac(progress)
                            .min_w(4.0)
                            .radius(2.0)
                            .fill(pal.primary),
                    ),
            ),
        );
    }
    // 可见文案还包括封面上的来源/时间角标，无障碍名称按可见顺序拼全（WCAG 2.5.3）。
    let mut label = card.title.to_owned();
    if !card.subtitle.is_empty() {
        label.push(' ');
        label.push_str(card.subtitle);
    }
    if let Some(site) = card.site.filter(|value| !value.is_empty()) {
        label.push(' ');
        label.push_str(site);
    }
    if let Some(time) = card.time.filter(|value| !value.is_empty()) {
        label.push(' ');
        label.push_str(time);
    }
    // 角标是独立目标：点它立刻续播，点卡片其余地方进详情页。常显，不靠 hover 揭示——
    // 触屏上根本没有 hover，藏起来的按钮等于不存在。
    let play_chip = el()
        .key(format!("{key}-play"))
        .w(44.0)
        .h(44.0)
        .radius(22.0)
        .fill(Color::BLACK.alpha(0.5))
        .border(1.0, pal.overlay_stroke)
        .hover(Color::BLACK.alpha(0.68))
        .hit_slop(tv::touch_slop(44.0))
        .role("button")
        .label(t!("home.resume_play").to_owned())
        .on_press(theme.press(play_tap))
        .center()
        .child(icons::play(Color::WHITE));
    let mut frame = el()
        .key(format!("{key}-frame"))
        .w_full()
        .h(height)
        .radius(tv::RADIUS_CARD)
        .continuous_corners()
        .clip_rounded(tv::RADIUS_CARD)
        .fill(pal.fill_normal)
        .border(tv::Palette::focus_width(selected), pal.stroke_focus)
        .child(cover)
        .child(
            el().key(format!("{key}-scrim"))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .linear_gradient(std::f32::consts::PI, tv::scrim_gradient(&tv::SCRIM_CARD)),
        )
        .child(
            col()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .child(play_chip),
        )
        .child(footer);
    let mut tags = row().absolute(8.0, 8.0).gap(4.0);
    let mut has_tags = false;
    if let Some(site) = card.site.filter(|value| !value.is_empty()) {
        tags = tags.child(card_badge(format!("{key}-site"), site, pal.badge_site, pal));
        has_tags = true;
    }
    if let Some(time) = card.time.filter(|value| !value.is_empty()) {
        tags = tags.child(card_badge(format!("{key}-time"), time, pal.badge, pal));
        has_tags = true;
    }
    if has_tags {
        frame = frame.child(tags);
    }
    if let Some(delete) = card.delete {
        frame = frame.child(card_delete_row(format!("{key}-delete"), delete, theme));
    }
    el().key(key.clone())
        .w(width)
        .hover_group()
        .hover_scale(crate::tv::HOVER_SCALE_CARD)
        .press_scale(crate::tv::PRESS_SCALE_CARD)
        .shadow(tv::SHADOW_POSTER.0, tv::SHADOW_POSTER.1, pal.shadow)
        .role("button")
        .label(label)
        .on_press(theme.press(tap))
        .child(frame)
}

/// 封面角标：半透明底 + 白字单行。
fn card_badge(key: String, label: &str, fill: Color, pal: tv::Palette) -> El {
    el().key(key)
        .h(20.0)
        .px(8.0)
        .radius(tv::RADIUS_XS)
        .fill(fill)
        .center()
        .child(
            text(label.to_owned())
                .font(tv::badge_style())
                .color(pal.on_badge)
                .max_lines(1),
        )
}

/// 海报网格：把排好序的卡片按 `columns` 列分行（16dp 间距）。
#[must_use]
pub fn poster_grid(cards: Vec<El>, columns: usize) -> El {
    grid_of(cards, columns, tv::PAGE_GAP)
}

/// 通用网格：把 `items` 每行放 `columns` 个；末行的卡片等分拉伸铺满，不留空位末行的项拉伸铺满并整行居中，不补空位。
#[must_use]
pub fn grid_of(items: Vec<El>, columns: usize, gap: f32) -> El {
    let columns = columns.max(1);
    let mut rows = col().w_full().gap(gap);
    let mut r = row().w_full().justify_start().gap(gap);
    let mut count = 0usize;
    for item in items {
        r = r.child(item);
        count += 1;
        if count == columns {
            rows = rows.child(r);
            r = row().w_full().justify_start().gap(gap);
            count = 0;
        }
    }
    // 末行不补空位、不拉伸：列对齐与 TV 海报墙一致（左对齐，卡片宽度固定）。
    if count > 0 {
        rows = rows.child(r);
    }
    rows
}

/// 标签（线路、剧集、分类）：胶囊；选中态实心主色 + 加粗，与首页分类标签一致。
#[must_use]
pub fn tap_chip(label: &str, selected: bool, key: String, theme: &Theme, tap: Tap) -> El {
    let pal = theme.tv();
    pill(PillSpec {
        label,
        key,
        height: 36.0,
        px: 14.0,
        fill: if selected {
            pal.primary
        } else {
            pal.fill_normal
        },
        hover: if selected {
            Color::WHITE.alpha(0.12)
        } else {
            pal.fill_hover
        },
        border: Some(if selected {
            pal.primary
        } else {
            pal.stroke_control
        }),
        font: rune::TextStyle::new(14.0, if selected { 700.0 } else { 500.0 }),
        color: if selected { pal.on_primary } else { pal.ink },
    })
    .on_press(theme.press(tap))
}
