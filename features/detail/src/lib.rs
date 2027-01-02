//! `detail` 页面：线路与剧集列表。

use pholix_core::model::{Episode, Flag, Vod};
use pholix_core::work::SourceRef;
use pholix_ui::ListCursor;
use rune::{Color, El, SurfaceFit, col, el, row, text};

/// 选集浮层每页的剧集数：超过一页时显示「1-30 / 31-60」范围标签。
const PICKER_RANGE_SIZE: usize = 30;

/// 选集浮层剧集网格的列数：手机 5 列、平板/电视 8 列、桌面 10 列。
#[must_use]
pub fn picker_columns() -> usize {
    match pholix_ui::responsive::current() {
        pholix_ui::responsive::DeviceClass::Compact => 5,
        pholix_ui::responsive::DeviceClass::Medium => 8,
        pholix_ui::responsive::DeviceClass::Expanded => 10,
    }
}

/// 剧集范围分组的列数：手机 4 列、平板/电视 6 列、桌面 8 列。
///
/// 范围标签（如 `421-450`）比剧集名短，列数比剧集网格少，避免每格过窄。
#[must_use]
pub fn range_columns() -> usize {
    match pholix_ui::responsive::current() {
        pholix_ui::responsive::DeviceClass::Compact => 4,
        pholix_ui::responsive::DeviceClass::Medium => 6,
        pholix_ui::responsive::DeviceClass::Expanded => 8,
    }
}

/// 一组同名线路：`sources` 是簇内线路在 `flags` 里的下标。
#[derive(Debug, Clone)]
pub struct LineGroup {
    pub name: String,
    pub sources: Vec<usize>,
}

/// 线路聚类键：忽略大小写与空白；同名线路跨来源聚成一簇。
fn line_key(name: &str) -> String {
    name.chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// 详情状态；线路来自 `pholix_core::detail::flags`。
#[derive(Debug, Default)]
pub struct DetailState {
    vod: Vod,
    /// 主来源站点名（多来源线路里给主来源线路当来源标签）；单来源可为空。
    primary_source: String,
    flags: Vec<Flag>,
    /// 每条线路的来源；多来源聚合里非主来源线路为 `Some`，单来源为 `None`。
    flag_refs: Vec<Option<SourceRef>>,
    flag_cursor: ListCursor,
    episode_cursor: ListCursor,
    /// 选集浮层当前展示的剧集范围页（每页 [`PICKER_RANGE_SIZE`] 集）。
    episode_range: usize,
    favorite: bool,
    cover: Option<rune::Image>,
    /// 「详情」按钮：展开/收起完整简介。
    plot_expanded: bool,
    /// 上次观看的剧集与进度；有值时主按钮改为「继续播放」。
    resume: Option<ResumePoint>,
    /// 已折叠的线路簇（按 `line_key`）；默认全部展开。
    collapsed_groups: Vec<String>,
    /// 线路下拉是否展开；默认收起，只显示当前线路。
    line_menu_open: bool,
}

/// 续播定位：剧集展示名、剧集地址 + 毫秒进度。
///
/// 用地址判断续播点是否仍对应当前选中的剧集：换到别的剧集/线路后主按钮回到「立即播放」，
/// 切回原剧集又恢复「继续播放」。
#[derive(Debug, Clone, PartialEq, Eq)]
struct ResumePoint {
    episode: String,
    episode_url: String,
    position_ms: i64,
}

impl DetailState {
    /// 标记是否已收藏；详情页只显示状态，开关由 app 处理。
    pub fn set_favorite(&mut self, favorite: bool) {
        self.favorite = favorite;
    }

    #[must_use]
    pub fn new(vod: Vod) -> Self {
        let flags = pholix_core::detail::flags(&vod);
        let flag_refs = vec![None; flags.len()];
        let flag_cursor = ListCursor::new(flags.len());
        let episode_cursor = ListCursor::new(flags.first().map_or(0, |flag| flag.episodes.len()));
        Self {
            vod,
            primary_source: String::new(),
            flags,
            flag_refs,
            flag_cursor,
            episode_cursor,
            episode_range: 0,
            favorite: false,
            cover: None,
            plot_expanded: false,
            resume: None,
            collapsed_groups: Vec::new(),
            line_menu_open: false,
        }
    }

    /// 封面解码后的句柄；由 app 下载并交给 Rune 缓存。
    pub fn set_cover(&mut self, cover: rune::Image) {
        self.cover = Some(cover);
    }

    #[must_use]
    pub fn vod(&self) -> &Vod {
        &self.vod
    }

    #[must_use]
    pub fn is_favorite(&self) -> bool {
        self.favorite
    }

    /// 展开/收起简介；返回是否发生了变化。
    pub fn toggle_plot(&mut self) -> bool {
        self.plot_expanded = !self.plot_expanded;
        true
    }

    #[must_use]
    pub fn is_plot_expanded(&self) -> bool {
        self.plot_expanded
    }

    #[must_use]
    pub fn flags(&self) -> &[Flag] {
        &self.flags
    }

    /// 第 `index` 条线路的来源；主来源线路为 `None`。
    #[must_use]
    pub fn flag_source(&self, index: usize) -> Option<&SourceRef> {
        self.flag_refs.get(index).and_then(Option::as_ref)
    }

    /// 当前选中线路的来源。
    #[must_use]
    pub fn selected_flag_source(&self) -> Option<&SourceRef> {
        self.selected_flag_index()
            .and_then(|index| self.flag_source(index))
    }

    /// 作品共有几个来源（按站点去重）；单来源返回 1。
    #[must_use]
    pub fn source_count(&self) -> usize {
        let mut keys: Vec<&str> = Vec::new();
        for source in self.flag_refs.iter().flatten() {
            if !keys.contains(&source.site.key.as_str()) {
                keys.push(source.site.key.as_str());
            }
        }
        if keys.is_empty() { 1 } else { keys.len() + 1 }
    }

    /// 线路标签：名称后挂来源站点名（内容源就是线路的来源标签）。
    ///
    /// 其它来源用各自站点名，主来源用 [`Self::set_primary_source`] 记录的站点名；
    /// 站点名为空或与线路名相同（忽略大小写）时不重复追加。
    #[must_use]
    pub fn flag_label(&self, index: usize) -> String {
        let Some(flag) = self.flags.get(index) else {
            return String::new();
        };
        let name = flag.show_or_flag();
        let source = match self.flag_source(index) {
            Some(source) => source.site.name.trim(),
            None => self.primary_source.trim(),
        };
        if source.is_empty() || source.eq_ignore_ascii_case(name) {
            return name.to_owned();
        }
        format!("{name} · {source}")
    }

    /// 设置主来源站点名，主来源线路也显示来源标签。
    pub fn set_primary_source(&mut self, name: impl Into<String>) {
        self.primary_source = name.into();
    }

    /// 线路下拉是否展开。
    #[must_use]
    pub fn line_menu_open(&self) -> bool {
        self.line_menu_open
    }

    /// 展开/收起线路下拉；展开时把当前线路所在簇展开，保证当前线路在列表中可见。
    pub fn toggle_line_menu(&mut self) -> bool {
        self.line_menu_open = !self.line_menu_open;
        if self.line_menu_open
            && let Some(index) = self.flag_cursor.selected()
        {
            self.reveal_flag_group(index);
        }
        true
    }

    /// 收起线路下拉；原本就是收起状态时返回 `false`。
    pub fn close_line_menu(&mut self) -> bool {
        std::mem::take(&mut self.line_menu_open)
    }

    /// 线路聚类：按线路名把同名线路聚成一组，保持原顺序。
    #[must_use]
    pub fn line_groups(&self) -> Vec<LineGroup> {
        let mut groups: Vec<LineGroup> = Vec::new();
        for (index, flag) in self.flags.iter().enumerate() {
            let key = line_key(&flag.flag);
            if let Some(group) = groups.iter_mut().find(|group| line_key(&group.name) == key) {
                group.sources.push(index);
            } else {
                groups.push(LineGroup {
                    name: flag.show_or_flag().to_owned(),
                    sources: vec![index],
                });
            }
        }
        groups
    }

    /// 线路的来源站点名（用于表格「来源」列）：只认真实站点名，未记录时返回 `None`。
    #[must_use]
    pub fn source_tag(&self, index: usize) -> Option<String> {
        let name = match self.flag_source(index) {
            Some(source) => source.site.name.trim(),
            None => self.primary_source.trim(),
        };
        (!name.is_empty()).then(|| name.to_owned())
    }

    /// 第 `index` 个线路簇是否折叠；单来源簇不可折叠。
    #[must_use]
    pub fn line_group_collapsed(&self, index: usize) -> bool {
        self.line_groups().get(index).is_some_and(|group| {
            group.sources.len() > 1
                && self
                    .collapsed_groups
                    .iter()
                    .any(|key| *key == line_key(&group.name))
        })
    }

    /// 折叠/展开第 `index` 个线路簇；折叠时若选中线路在簇内，焦点落到簇内第一条。
    pub fn toggle_line_group(&mut self, index: usize) -> bool {
        let Some(group) = self.line_groups().get(index).cloned() else {
            return false;
        };
        if group.sources.len() < 2 {
            return false;
        }
        let key = line_key(&group.name);
        if let Some(position) = self.collapsed_groups.iter().position(|item| *item == key) {
            self.collapsed_groups.remove(position);
            return true;
        }
        self.collapsed_groups.push(key);
        if let Some(selected) = self.flag_cursor.selected()
            && group.sources.contains(&selected)
            && let Some(&first) = group.sources.first()
        {
            let _ = self.flag_cursor.select(first);
            self.episode_cursor =
                ListCursor::new(self.selected_flag().map_or(0, |flag| flag.episodes.len()));
            self.episode_range = 0;
        }
        true
    }

    /// 选中线路所在簇若被折叠则展开（键盘进入折叠簇时自动展开）。
    fn reveal_flag_group(&mut self, index: usize) {
        let Some(name) = self.flags.get(index).map(|flag| flag.flag.clone()) else {
            return;
        };
        let key = line_key(&name);
        self.collapsed_groups.retain(|item| *item != key);
    }

    /// 线路下拉：收起时只显示当前线路（线路名 + 来源标签 + 集数），展开后列出全部线路表格供切换。
    fn line_select_view(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let mut view = col().w_full().gap(8.0);
        let Some(index) = self
            .flag_cursor
            .selected()
            .filter(|index| *index < self.flags.len())
        else {
            return view;
        };
        let flag = &self.flags[index];
        let open = self.line_menu_open;
        let count = pholix_ui::tf!(
            "detail.picker_episode_count",
            ("count", &flag.episodes.len())
        );
        // 触发行的可见文案是线路名 + 来源 + 「共 N 集」，无障碍名称同步覆盖三者。
        let trigger_source = self
            .source_tag(index)
            .unwrap_or_else(|| pholix_ui::t!("detail.source_unknown").to_owned());
        let trigger_label = format!("{} {trigger_source} {count}", flag.show_or_flag());
        view = view.child(
            row()
                .key("detail-line-trigger")
                .w_full()
                .h(52.0)
                .items_center()
                .gap(12.0)
                .px(16.0)
                .radius(pholix_ui::tv::RADIUS_CARD)
                .continuous_corners()
                .fill(if open {
                    pal.fill_focus
                } else {
                    pal.fill_normal
                })
                .hover(pal.fill_hover)
                .press_scale(pholix_ui::tv::PRESS_SCALE_SURFACE)
                .border(
                    if open {
                        pholix_ui::tv::FOCUS_STROKE
                    } else {
                        1.0
                    },
                    if open {
                        pal.stroke_focus
                    } else {
                        pal.stroke_control
                    },
                )
                .role("button")
                .label(trigger_label)
                .on_press(theme.press(pholix_ui::Tap::DetailLineMenu))
                .child(
                    text(flag.show_or_flag().to_owned())
                        .font(rune::TextStyle::new(14.0, 600.0))
                        .color(pal.ink)
                        .max_lines(1),
                )
                .child(self.source_pill(index, false, true, pal))
                .child(el().grow(1.0).min_w(0.0))
                .child(
                    text(count)
                        .font(rune::TextStyle::new(12.5, 500.0))
                        .color(pal.ink_muted)
                        .max_lines(1),
                )
                .child(pholix_ui::icons::chevron_down(16.0, pal.ink_faint)),
        );
        if open {
            view = view.child(self.line_table_view(theme, pal).shadow(
                pholix_ui::tv::SHADOW_POPOVER.0,
                pholix_ui::tv::SHADOW_POPOVER.1,
                Color::BLACK.alpha(if pal.dark { 0.45 } else { 0.16 }),
            ));
        }
        view
    }

    /// 「线路与来源」表格：表头（线路 / 来源 / 集数）+ 同名线路簇标题行 + 线路行。
    ///
    /// 详情页展开的线路下拉与播放页线路/选集浮层共用；`pal` 由调用方指定（浮层始终深色）。
    fn line_table_view(&self, theme: &pholix_ui::Theme, pal: pholix_ui::tv::Palette) -> El {
        let mut table = table_frame("detail-flags", pal).child(
            row()
                .w_full()
                .h(32.0)
                .items_center()
                .fill(pal.fill_normal)
                .border_sides([0.0, 0.0, 1.0, 0.0], table_line(pal))
                .child(line_header_cell(
                    pholix_ui::t!("detail.col_line"),
                    1.6,
                    false,
                    false,
                    pal,
                ))
                .child(line_header_cell(
                    pholix_ui::t!("detail.col_source"),
                    1.4,
                    true,
                    false,
                    pal,
                ))
                .child(line_header_cell(
                    pholix_ui::t!("detail.col_episodes"),
                    0.6,
                    true,
                    true,
                    pal,
                )),
        );
        // 先收集要渲染的行，才能知道哪一行是最后一行（最后一行不画底边线，由外框收口）。
        enum Entry {
            Group {
                index: usize,
                label: String,
                collapsed: bool,
            },
            Line {
                index: usize,
            },
        }
        let mut entries: Vec<Entry> = Vec::new();
        for (group_index, group) in self.line_groups().iter().enumerate() {
            let clustered = group.sources.len() > 1;
            let collapsed = clustered && self.line_group_collapsed(group_index);
            if clustered {
                let label = if collapsed {
                    pholix_ui::tf!(
                        "detail.line_group_collapsed",
                        ("name", &group.name),
                        ("count", &group.sources.len())
                    )
                } else {
                    pholix_ui::tf!(
                        "detail.line_group_sources",
                        ("name", &group.name),
                        ("count", &group.sources.len())
                    )
                };
                entries.push(Entry::Group {
                    index: group_index,
                    label,
                    collapsed,
                });
            }
            if collapsed {
                continue;
            }
            for &index in &group.sources {
                entries.push(Entry::Line { index });
            }
        }
        let last = entries.len().saturating_sub(1);
        for (position, entry) in entries.into_iter().enumerate() {
            let bottom = if position == last { 0.0 } else { 1.0 };
            match entry {
                Entry::Group {
                    index,
                    label,
                    collapsed,
                } => {
                    let chevron = if collapsed {
                        pholix_ui::icons::chevron_right(14.0, pal.ink_faint)
                    } else {
                        pholix_ui::icons::chevron_down(14.0, pal.ink_faint)
                    };
                    table = table.child(
                        row()
                            .key(format!("flag-group-{index}"))
                            .w_full()
                            .h(pholix_ui::tv::TOUCH_MIN)
                            .items_center()
                            .gap(8.0)
                            .px(12.0)
                            .continuous_corners()
                            .radius(pholix_ui::tv::RADIUS_ITEM)
                            .hover(pal.fill_hover)
                            .press(pal.fill_active)
                            .press_scale(pholix_ui::tv::PRESS_SCALE_SURFACE)
                            .border_sides([0.0, 0.0, bottom, 0.0], pal.hairline)
                            .role("button")
                            .label(label.clone())
                            .on_press(theme.press(pholix_ui::Tap::LineGroup(index)))
                            .child(
                                text(label)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .max_lines(1)
                                    .font(rune::TextStyle::new(14.0, 600.0))
                                    .color(pal.ink_muted),
                            )
                            .child(chevron),
                    );
                }
                Entry::Line { index } => {
                    table = table.child(self.line_row_view(index, bottom == 0.0, theme, pal));
                }
            }
        }
        table
    }

    /// 线路表格的一行：线路名 / 来源标签 / 集数，整行可点选线路。
    fn line_row_view(
        &self,
        index: usize,
        last: bool,
        theme: &pholix_ui::Theme,
        pal: pholix_ui::tv::Palette,
    ) -> El {
        let Some(flag) = self.flags.get(index) else {
            return el();
        };
        let selected = Some(index) == self.flag_cursor.selected();
        let ink = if selected { pal.on_primary } else { pal.ink };
        let muted = if selected {
            // 主色底上的次要文字也要 ≥4.5:1（浅色主色 #4050e0 上 0.88 实测 5.1:1）。
            pal.on_primary.alpha(0.88)
        } else {
            pal.ink_muted
        };
        let bottom = if last { 0.0 } else { 1.0 };
        let row_fill = if selected {
            pal.primary
        } else {
            Color::TRANSPARENT
        };
        let row_hover = if selected {
            pal.primary
        } else {
            pal.fill_hover
        };
        let line_name = flag.show_or_flag().to_owned();
        let source_label = self
            .source_tag(index)
            .unwrap_or_else(|| pholix_ui::t!("detail.source_unknown").to_owned());
        let row_label = format!("{line_name} {source_label} {}", flag.episodes.len());
        let cell = |grow: f32, divider: bool| {
            let borders = [0.0, 0.0, 0.0, if divider { 1.0 } else { 0.0 }];
            row()
                .grow(grow)
                .min_w(0.0)
                .h(pholix_ui::tv::TOUCH_MIN)
                .items_center()
                .px(12.0)
                .border_sides(borders, table_line(pal))
        };
        row()
            .key(format!("flag-{index}"))
            .w_full()
            .h(pholix_ui::tv::TOUCH_MIN)
            .items_center()
            .fill(row_fill)
            .hover(row_hover)
            .border_sides([0.0, 0.0, bottom, 0.0], table_line(pal))
            .role("button")
            .label(row_label)
            .on_press(theme.press(pholix_ui::Tap::Flag(index)))
            .child(
                cell(1.6, false).child(
                    text(line_name)
                        .grow(1.0)
                        .min_w(0.0)
                        .max_lines(1)
                        .font(rune::TextStyle::new(
                            14.0,
                            if selected { 700.0 } else { 500.0 },
                        ))
                        .color(ink),
                ),
            )
            .child(
                cell(1.4, true)
                    .px(12.0)
                    .child(self.source_pill(index, selected, false, pal)),
            )
            .child(
                cell(0.6, true).justify_end().child(
                    text(flag.episodes.len().to_string())
                        .max_lines(1)
                        .font(rune::TextStyle::new(12.5, 500.0))
                        .color(muted),
                ),
            )
    }

    /// 线路的来源站点标签：未记录站点名时显示「未知来源」占位。
    ///
    /// `raised` 用在带底色的触发行上，胶囊底色比普通行稍深一层。
    fn source_pill(
        &self,
        index: usize,
        selected: bool,
        raised: bool,
        pal: pholix_ui::tv::Palette,
    ) -> El {
        let label = self
            .source_tag(index)
            .unwrap_or_else(|| pholix_ui::t!("detail.source_unknown").to_owned());
        let fill = if selected {
            // 选中行已铺主色，胶囊用中性加浓层：浅色压暗、深色提亮，两种外观都保住文字对比度。
            pal.fill_active
        } else if raised {
            pal.fill_active
        } else {
            pal.fill_normal
        };
        // 「未知来源」是正常文本：用 `ink_muted` 而不是 `ink_faint`——淡一档在有底色胶囊上
        // 达不到 WCAG 4.5:1（实测深色 #a2a2a4 on #3d3d40 = 4.23）。
        let ink = if selected {
            pal.on_primary
        } else {
            pal.ink_muted
        };
        let key = if raised {
            "detail-line-source".to_owned()
        } else {
            format!("flag-source-{index}")
        };
        el().key(key)
            .h(24.0)
            .px(8.0)
            .radius(pholix_ui::tv::RADIUS_PILL)
            .fill(fill)
            .center()
            .child(
                text(label)
                    .font(rune::TextStyle::new(12.5, 500.0))
                    .color(ink)
                    .max_lines(1),
            )
    }

    /// 并入另一个来源的线路：同名线路聚类相邻排列，每条线路挂来源站点；当前选中线路保持不变。
    pub fn add_source(&mut self, source: &SourceRef, vod: &Vod) -> bool {
        let selected = self.selected_flag_index().map(|index| {
            (
                self.flags[index].flag.to_lowercase(),
                self.flag_source(index).map(|item| item.site.key.clone()),
            )
        });
        let mut added = false;
        for flag in pholix_core::detail::flags(vod) {
            let key = line_key(&flag.flag);
            let duplicate = self.flags.iter().enumerate().any(|(index, existing)| {
                line_key(&existing.flag) == key
                    && self
                        .flag_source(index)
                        .is_some_and(|item| item.site.key == source.site.key)
            });
            if duplicate {
                continue;
            }
            // 同名线路聚成一簇：插在同名簇末尾；簇不存在时追加到末尾。
            let insert_at = self
                .flags
                .iter()
                .enumerate()
                .rposition(|(_, existing)| line_key(&existing.flag) == key)
                .map_or(self.flags.len(), |index| index + 1);
            self.flags.insert(insert_at, flag);
            self.flag_refs.insert(insert_at, Some(source.clone()));
            added = true;
        }
        if added
            && let Some((flag, site_key)) = selected
            && let Some(index) = self.flags.iter().enumerate().position(|(index, item)| {
                item.flag.to_lowercase() == flag
                    && self.flag_source(index).map(|item| item.site.key.clone()) == site_key
            })
        {
            let mut cursor = ListCursor::new(self.flags.len());
            let _ = cursor.select(index);
            self.flag_cursor = cursor;
            let episodes = self.selected_flag().map_or(0, |flag| flag.episodes.len());
            if self.episode_cursor.len() != episodes {
                self.episode_cursor = ListCursor::new(episodes);
                self.episode_range = 0;
            }
        }
        added
    }

    #[must_use]
    pub fn selected_flag(&self) -> Option<&Flag> {
        self.flag_cursor
            .selected()
            .and_then(|index| self.flags.get(index))
    }

    #[must_use]
    pub fn selected_episode(&self) -> Option<&Episode> {
        self.selected_flag().and_then(|flag| {
            self.episode_cursor
                .selected()
                .and_then(|index| flag.episodes.get(index))
        })
    }

    /// 当前线路下标；没有线路时 `None`。
    #[must_use]
    pub fn selected_flag_index(&self) -> Option<usize> {
        self.flag_cursor.selected()
    }

    /// 当前剧集下标；光标越界时 `None`。
    #[must_use]
    pub fn selected_episode_index(&self) -> Option<usize> {
        self.episode_cursor.selected()
    }

    /// 反转每条线路的剧集顺序；当前选中项镜像到新下标。
    pub fn reverse_episodes(&mut self) {
        for flag in &mut self.flags {
            flag.episodes.reverse();
        }
        let Some(index) = self.episode_cursor.selected() else {
            return;
        };
        let Some(len) = self.selected_flag().map(|flag| flag.episodes.len()) else {
            return;
        };
        if index < len {
            let _ = self.episode_cursor.select(len - 1 - index);
            self.follow_episode_range();
        }
    }

    /// 不移动光标的相邻剧集：供预取使用；越界夹到首/末集。
    #[must_use]
    pub fn adjacent_episode(&self, forward: bool) -> Option<&Episode> {
        let flag = self.selected_flag()?;
        let last = flag.episodes.len().checked_sub(1)?;
        let current = self.selected_episode_index().unwrap_or(0);
        let delta: i64 = if forward { 1 } else { -1 };
        let target = usize::try_from(
            (i64::try_from(current).ok()? + delta).clamp(0, i64::try_from(last).ok()?),
        )
        .ok()?;
        flag.episodes.get(target)
    }

    /// 点击线路；剧集焦点回到第一集，并收起线路下拉。
    pub fn select_flag(&mut self, index: usize) -> bool {
        let was_open = std::mem::take(&mut self.line_menu_open);
        if !self.flag_cursor.select(index) {
            // 点中的就是当前线路：只收起下拉也算一次变化。
            return was_open;
        }
        self.episode_cursor =
            ListCursor::new(self.selected_flag().map_or(0, |flag| flag.episodes.len()));
        self.episode_range = 0;
        self.reveal_flag_group(index);
        true
    }

    /// 点击剧集；线路不变。
    pub fn select_episode(&mut self, index: usize) -> bool {
        let moved = self.episode_cursor.select(index);
        if moved {
            self.follow_episode_range();
        }
        moved
    }

    /// 用历史记录定位上次观看的线路/剧集，并把主按钮切到「继续播放」。
    ///
    /// 优先匹配上次线路名，其次在所有线路里按 `episode_url` 查找；
    /// 进度无效或剧集已不存在时返回 `false`（按钮保持「立即播放」）。
    pub fn restore_resume(
        &mut self,
        flag_name: Option<&str>,
        episode_url: &str,
        position_ms: i64,
    ) -> bool {
        if episode_url.is_empty() || position_ms <= 0 {
            return false;
        }
        let preferred =
            flag_name.and_then(|name| self.flags.iter().position(|item| item.flag == name));
        let found = preferred
            .and_then(|index| {
                self.flags[index]
                    .episodes
                    .iter()
                    .position(|episode| episode.url == episode_url)
                    .map(|episode| (index, episode))
            })
            .or_else(|| {
                self.flags.iter().enumerate().find_map(|(index, item)| {
                    item.episodes
                        .iter()
                        .position(|episode| episode.url == episode_url)
                        .map(|episode| (index, episode))
                })
            });
        let Some((flag_index, episode_index)) = found else {
            return false;
        };
        self.flag_cursor.select(flag_index);
        self.episode_cursor = ListCursor::new(self.flags[flag_index].episodes.len());
        self.episode_cursor.select(episode_index);
        self.episode_range = 0;
        self.follow_episode_range();
        self.resume = Some(ResumePoint {
            episode: self.flags[flag_index].episodes[episode_index].name.clone(),
            episode_url: episode_url.to_owned(),
            position_ms,
        });
        true
    }

    /// 记录当前选中剧集的续播进度；进度无效或没有剧集时清掉续播提示。
    pub fn remember_resume(&mut self, position_ms: i64) -> bool {
        if position_ms <= 0 {
            return self.clear_resume();
        }
        let Some(episode) = self.selected_episode().cloned() else {
            return self.clear_resume();
        };
        if episode.url.is_empty() {
            return self.clear_resume();
        }
        let next = ResumePoint {
            episode: episode.name,
            episode_url: episode.url,
            position_ms,
        };
        if self.resume.as_ref() == Some(&next) {
            return false;
        }
        self.resume = Some(next);
        true
    }

    /// 清掉续播提示；没有续播点时返回 `false`。
    pub fn clear_resume(&mut self) -> bool {
        self.resume.take().is_some()
    }

    /// 当前选中剧集对应的续播点；选中的不是上次看的剧集时为 `None`。
    fn active_resume(&self) -> Option<&ResumePoint> {
        let resume = self.resume.as_ref()?;
        let selected = self.selected_episode()?;
        (selected.url == resume.episode_url && resume.position_ms > 0).then_some(resume)
    }

    /// 续播进度（毫秒）；当前选中剧集没有续播点时为 `None`。
    #[must_use]
    pub fn resume_position_ms(&self) -> Option<i64> {
        self.active_resume().map(|resume| resume.position_ms)
    }

    /// 左右换线路，剧集焦点回到第一集。
    pub fn move_flag(&mut self, forward: bool) -> bool {
        let moved = if forward {
            self.flag_cursor.move_next()
        } else {
            self.flag_cursor.move_prev()
        };
        if moved {
            self.episode_cursor =
                ListCursor::new(self.selected_flag().map_or(0, |flag| flag.episodes.len()));
            self.episode_range = 0;
            if let Some(index) = self.flag_cursor.selected() {
                self.reveal_flag_group(index);
            }
        }
        moved
    }

    /// 当前选中项的元素键（剧集优先，其次线路）。
    #[must_use]
    pub fn selection_key(&self) -> Option<String> {
        if let (Some(flag), Some(episode)) =
            (self.flag_cursor.selected(), self.episode_cursor.selected())
            && self
                .flags
                .get(flag)
                .is_some_and(|flag| !flag.episodes.is_empty())
        {
            return Some(format!("episode-{episode}"));
        }
        self.flag_cursor
            .selected()
            .map(|index| format!("flag-{index}"))
    }

    /// 当前选中剧集在 `forward` 方向是否还有相邻一集；首尾与空线路返回 `false`。
    #[must_use]
    pub fn has_adjacent_episode(&self, forward: bool) -> bool {
        let Some(flag) = self.selected_flag() else {
            return false;
        };
        let Some(current) = self.episode_cursor.selected() else {
            return false;
        };
        if current >= flag.episodes.len() {
            return false;
        }
        let target = if forward {
            current.checked_add(1)
        } else {
            current.checked_sub(1)
        };
        target.is_some_and(|index| index < flag.episodes.len())
    }

    /// 上下换集；当前线路没有剧集时不移动。
    pub fn move_episode(&mut self, forward: bool) -> bool {
        let moved = if forward {
            self.episode_cursor.move_next()
        } else {
            self.episode_cursor.move_prev()
        };
        if moved {
            self.follow_episode_range();
        }
        moved
    }

    /// 选集浮层网格里左右移动一集。
    pub fn move_episode_horizontal(&mut self, forward: bool) -> bool {
        self.move_episode(forward)
    }

    /// 选集浮层网格里上下移动一行（±列数）；越界夹到末集/首集，已在边界时不移动。
    pub fn move_episode_vertical(&mut self, forward: bool) -> bool {
        let Some(len) = self.selected_flag().map(|flag| flag.episodes.len()) else {
            return false;
        };
        let Some(current) = self.episode_cursor.selected().filter(|index| *index < len) else {
            return false;
        };
        let columns = picker_columns();
        let last = len.saturating_sub(1) as isize;
        let target = if forward {
            (current as isize + columns as isize).min(last)
        } else {
            (current as isize - columns as isize).max(0)
        };
        let Ok(target) = usize::try_from(target) else {
            return false;
        };
        if target == current || !self.episode_cursor.select(target) {
            return false;
        }
        self.follow_episode_range();
        true
    }

    /// 选集浮层当前展示的剧集范围页（0 起）。
    #[must_use]
    pub fn episode_range(&self) -> usize {
        self.episode_range
            .min(self.episode_range_count().saturating_sub(1))
    }

    /// 剧集范围页总数；没有剧集时按 1 页处理。
    #[must_use]
    pub fn episode_range_count(&self) -> usize {
        let len = self.selected_flag().map_or(0, |flag| flag.episodes.len());
        len.div_ceil(PICKER_RANGE_SIZE).max(1)
    }

    /// 切换选集浮层的展示范围页；不改变当前选中集。
    pub fn select_episode_range(&mut self, range: usize) -> bool {
        if range >= self.episode_range_count() || range == self.episode_range() {
            return false;
        }
        self.episode_range = range;
        true
    }

    /// 打开选集浮层前把展示范围对齐到当前剧集所在页。
    pub fn sync_episode_range(&mut self) {
        self.follow_episode_range();
    }

    fn follow_episode_range(&mut self) {
        let range = self
            .episode_cursor
            .selected()
            .map_or(0, |index| index / PICKER_RANGE_SIZE);
        self.episode_range = range.min(self.episode_range_count().saturating_sub(1));
    }

    /// 播放页的线路/选集浮层；复用详情页的行与点击动作。
    #[must_use]
    pub fn picker_view(&self, kind: PickerKind, theme: &pholix_ui::Theme) -> El {
        // 播放器固定深色，浮层跟随播放器用深色调色板，不受应用浅色主题影响。
        let pal = pholix_ui::tv::Palette::new(true);
        let compact = pholix_ui::responsive::current().uses_bottom_nav();
        let window_h = rune::memo::window_size().map_or(600.0, |(_, height)| height);
        let pad = if compact { 16.0 } else { 24.0 };
        let margin = if compact { 8.0 } else { 16.0 };
        let sheet_max_h = (window_h * if compact { 0.72 } else { 0.82 }).max(220.0);
        let body_max_h = (sheet_max_h - 148.0).max(140.0);

        let (title, subtitle) = match kind {
            PickerKind::Flag => (
                pholix_ui::t!("detail.picker_flag"),
                pholix_ui::tf!("detail.picker_flag_count", ("count", &self.flags.len())),
            ),
            PickerKind::Episode => {
                let count = self.selected_flag().map_or(0, |flag| flag.episodes.len());
                let subtitle = self.selected_flag().map_or_else(
                    || pholix_ui::tf!("detail.picker_episode_count", ("count", &count)),
                    |flag| {
                        format!(
                            "{} · {}",
                            flag.show_or_flag(),
                            pholix_ui::tf!("detail.picker_episode_count", ("count", &count))
                        )
                    },
                );
                (pholix_ui::t!("detail.picker_episode"), subtitle)
            }
        };

        // 选集/线路是「就地抽屉」而不是换页：竖屏从底部弹出（手指够得到），
        // 横屏从右侧弹出（不挡画面主体）。抽屉浮在画面上，不挤占视频画布。
        let (window_w, window_h) = rune::memo::window_size().unwrap_or((960.0, 600.0));
        let landscape = window_w > window_h;
        // 横屏抽屉要放得下 44pt 的剧集格子（无障碍触摸下限），按屏宽放宽、520 封顶。
        let drawer_w = if landscape {
            (window_w * 0.42).clamp(420.0, 520.0)
        } else {
            window_w
        };
        let mut sheet = col()
            .key("picker-sheet")
            .w(drawer_w)
            .max_h(sheet_max_h)
            .gap(12.0)
            .px(pad)
            .pt(12.0)
            .pb(pad)
            .radius(pholix_ui::tv::RADIUS_SHEET)
            .fill(pal.sheet)
            .border(1.0, pal.stroke_soft)
            .child(
                row()
                    .key("picker-header")
                    .w_full()
                    .items_center()
                    .gap(12.0)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(title.to_owned())
                                    .key("picker-title")
                                    .font(pholix_ui::tv::section_style())
                                    .color(pal.ink),
                            )
                            .child(
                                text(subtitle)
                                    .key("picker-subtitle")
                                    .font(pholix_ui::tv::badge_style())
                                    .color(pal.ink_faint)
                                    .max_lines(1),
                            ),
                    )
                    .child(picker_close_button(theme, pal)),
            );

        let mut body = col()
            .key("picker-body")
            .w_full()
            .max_h(body_max_h)
            .gap(12.0)
            .scroll(rune::ScrollSpec::default());
        // 选集/范围格统一 44pt 行高：整行都是可点目标，不用相邻重叠的热区扩展。
        let row_height = pholix_ui::tv::TOUCH_MIN;
        match kind {
            PickerKind::Flag => {
                if self.flags.is_empty() {
                    body = body.child(picker_empty(pal));
                } else {
                    // 浮层始终用深色表格，与详情页线路下拉同一套列与来源标签。
                    body = body.child(self.line_table_view(theme, pal).key("picker-lines"));
                }
            }
            PickerKind::Episode => {
                if self.flags.len() > 1 {
                    body = body.child(self.line_table_view(theme, pal).key("picker-lines"));
                }
                match self.selected_flag() {
                    Some(flag) if !flag.episodes.is_empty() => {
                        let range_count = self.episode_range_count();
                        let active = self.episode_range();
                        if range_count > 1 {
                            let cells: Vec<TableCell> = (0..range_count)
                                .map(|range| {
                                    let start = range * PICKER_RANGE_SIZE + 1;
                                    let end =
                                        ((range + 1) * PICKER_RANGE_SIZE).min(flag.episodes.len());
                                    TableCell {
                                        key: format!("episode-range-{range}"),
                                        label: format!("{start}-{end}"),
                                        selected: range == active,
                                        tap: pholix_ui::Tap::EpisodeRange(range),
                                    }
                                })
                                .collect();
                            body = body.child(table_grid(
                                "picker-ranges",
                                cells,
                                range_columns(),
                                pholix_ui::tv::TOUCH_MIN,
                                12.0,
                                theme,
                                pal,
                            ));
                        }
                        let start = active * PICKER_RANGE_SIZE;
                        let end = (start + PICKER_RANGE_SIZE).min(flag.episodes.len());
                        let cells: Vec<TableCell> = flag.episodes[start..end]
                            .iter()
                            .enumerate()
                            .map(|(offset, episode)| {
                                let index = start + offset;
                                let label = if episode.name.is_empty() {
                                    (index + 1).to_string()
                                } else {
                                    episode.name.clone()
                                };
                                TableCell {
                                    key: format!("episode-{index}"),
                                    label,
                                    selected: Some(index) == self.episode_cursor.selected(),
                                    tap: pholix_ui::Tap::Episode(index),
                                }
                            })
                            .collect();
                        body = body.child(table_grid(
                            "picker-grid",
                            cells,
                            picker_columns(),
                            row_height,
                            13.0,
                            theme,
                            pal,
                        ));
                    }
                    _ => {
                        body = body.child(picker_empty(pal));
                    }
                }
            }
        }
        sheet = sheet.child(body);
        if pholix_ui::responsive::show_shortcuts() {
            sheet = sheet.child(
                text(pholix_ui::t!("detail.picker_help"))
                    .key("picker-help")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_faint),
            );
        }
        let layer = col()
            .key("picker")
            .w_full()
            .h_full()
            // 半透明遮罩：仍能看见正在播的画面，抽屉只是临时工具。
            .fill(Color::BLACK.alpha(0.55))
            .px(margin)
            .py(margin);
        // 竖屏底下弹出、横屏右侧弹出——用同一个抽屉，只换对齐方向。
        let layer = if landscape {
            layer.justify_center().items_end()
        } else {
            layer.justify_end().items_center()
        };
        layer.child(sheet)
    }

    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let title = if self.vod.vod_name.is_empty() {
            pholix_ui::t!("detail.title").to_owned()
        } else {
            self.vod.vod_name.clone()
        };
        if self.flags.is_empty() {
            return pholix_ui::page(
                &title,
                theme,
                pholix_ui::empty_state(
                    pholix_ui::EmptyState {
                        key: "detail-empty",
                        icon: "▶",
                        title: pholix_ui::t!("detail.empty_title"),
                        description: pholix_ui::t!("detail.empty_desc"),
                        hint: "",
                        danger: false,
                    },
                    Vec::new(),
                    theme,
                ),
            );
        }
        let meta = [
            self.vod.vod_year.as_str(),
            self.vod.vod_area.as_str(),
            self.vod.type_name.as_str(),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let mut info = col().gap(12.0).child(
            text(title)
                .key("page-title")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::page_title_style())
                .color(pal.ink),
        );
        if !meta.is_empty() {
            info = info.child(
                text(meta)
                    .key("detail-meta")
                    .w_full()
                    .wrap()
                    .font(rune::TextStyle::new(12.5, 500.0))
                    .color(pal.ink_muted),
            );
        }
        if !self.vod.vod_remarks.is_empty() {
            info = info.child(
                row().w_full().items_center().child(
                    el().h(24.0)
                        .px(12.0)
                        .radius(pholix_ui::tv::RADIUS_XS)
                        .fill(pal.fill_focus)
                        .center()
                        .child(
                            text(self.vod.vod_remarks.clone())
                                .key("detail-remark")
                                .font(rune::TextStyle::new(12.5, 600.0))
                                .color(pal.ink)
                                .max_lines(1),
                        ),
                ),
            );
        }
        let playable = self
            .selected_flag()
            .is_some_and(|flag| !flag.episodes.is_empty());
        // 动作行：一个实心主 CTA（播放当前剧集）+ 次要动作（收藏）。
        let favorite_label = if self.favorite {
            pholix_ui::t!("detail.favorite_on")
        } else {
            pholix_ui::t!("detail.favorite_off")
        };
        let active_resume = self.active_resume();
        let play_label = if active_resume.is_some() {
            pholix_ui::t!("detail.resume")
        } else {
            pholix_ui::t!("detail.play_now")
        };
        let mut actions = row().w_full().gap(12.0);
        if playable {
            actions = actions.child(
                el().key("detail-play-action")
                    .h(44.0)
                    .px(24.0)
                    .radius(pholix_ui::tv::RADIUS_PILL)
                    .fill(pal.primary)
                    .hover(rune::Color::WHITE.alpha(0.14))
                    .press(rune::Color::BLACK.alpha(0.12))
                    .hover_brightness(1.05)
                    .press_scale(pholix_ui::tv::PRESS_SCALE_SOFT)
                    .shadow(
                        pholix_ui::tv::SHADOW_POPOVER.0,
                        pholix_ui::tv::SHADOW_POPOVER.1,
                        pal.primary.alpha(if pal.dark { 0.22 } else { 0.16 }),
                    )
                    .gap(8.0)
                    .items_center()
                    .center()
                    .role("button")
                    .label(play_label)
                    .child(pholix_ui::icons::play_at(17.0, pal.on_primary))
                    .child(
                        text(play_label)
                            .font(rune::TextStyle::new(14.0, 700.0))
                            .color(pal.on_primary)
                            .max_lines(1),
                    )
                    .on_press(theme.press(pholix_ui::Tap::Episode(
                        self.episode_cursor.selected().unwrap_or(0),
                    ))),
            );
        }
        actions = actions.child(
            el().key("detail-favorite")
                .h(44.0)
                .px(16.0)
                .radius(pholix_ui::tv::RADIUS_PILL)
                .fill(pal.fill_normal)
                .hover(pal.fill_hover)
                .press(pal.fill_active)
                .press_scale(pholix_ui::tv::PRESS_SCALE_SOFT)
                .border(1.0, pal.stroke_control)
                .gap(8.0)
                .items_center()
                .center()
                .role("button")
                .label(favorite_label)
                .child(pholix_ui::icons::star_at(
                    self.favorite,
                    if self.favorite {
                        pal.primary
                    } else {
                        pal.ink_muted
                    },
                    17.0,
                ))
                .child(
                    text(favorite_label)
                        .font(rune::TextStyle::new(14.0, 500.0))
                        .color(pal.ink)
                        .max_lines(1),
                )
                .on_press(theme.press(pholix_ui::Tap::DetailFavorite)),
        );
        info = info.child(actions);
        if let Some(resume) = active_resume {
            let time = format_clock(resume.position_ms);
            let note = if resume.episode.is_empty() {
                pholix_ui::tf!("detail.resume_note_time", ("time", &time))
            } else {
                pholix_ui::tf!(
                    "detail.resume_note",
                    ("episode", &resume.episode),
                    ("time", &time)
                )
            };
            info = info.child(
                text(note)
                    .key("detail-resume-note")
                    .w_full()
                    .wrap()
                    .font(rune::TextStyle::new(12.5, 500.0))
                    .color(pal.ink_muted),
            );
        }
        let people = [
            (
                pholix_ui::t!("detail.director"),
                self.vod.vod_director.as_str(),
            ),
            (pholix_ui::t!("detail.actor"), self.vod.vod_actor.as_str()),
        ]
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(label, value)| format!("{label} {value}"))
        .collect::<Vec<_>>()
        .join(" · ");
        if !people.is_empty() {
            info = info.child(
                text(people)
                    .key("detail-people")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            );
        }
        let plot = if self.plot_expanded {
            clean_plot(&self.vod.vod_content)
        } else {
            collapse_plot(&self.vod.vod_content, 160)
        };
        if !plot.is_empty() {
            info = info.child(
                text(plot)
                    .key("detail-plot")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style().lh(22.0))
                    .color(pal.ink_muted),
            );
            // 简介开关是次级文字操作，跟在简介下方；不与「播放/收藏」挤在同一排主操作里。
            info = info.child(
                el().key("detail-plot-toggle")
                    .h(32.0)
                    .radius(pholix_ui::tv::RADIUS_ITEM)
                    .hit_slop(pholix_ui::tv::touch_slop(32.0))
                    .role("button")
                    .press_scale(pholix_ui::tv::PRESS_SCALE_SOFT)
                    .child(
                        text(if self.plot_expanded {
                            pholix_ui::t!("detail.plot_collapse")
                        } else {
                            pholix_ui::t!("detail.plot_expand")
                        })
                        .font(rune::TextStyle::new(14.0, 600.0))
                        .color(pal.primary),
                    )
                    .on_press(theme.press(pholix_ui::Tap::DetailPlotToggle)),
            );
        }
        // 主视觉：桌面/平板用 3:4 海报卡；手机竖屏用 16:9 舞台，点按播放当前选中剧集。
        let compact = pholix_ui::responsive::current().uses_bottom_nav();
        let (stage_width, stage_height) = if compact {
            let width = rune::memo::window_size().map_or(358.0, |(width, _)| {
                (width - 2.0 * pholix_ui::tv::PAGE_PAD_COMPACT).max(160.0)
            });
            (width, width * 9.0 / 16.0)
        } else {
            (204.0, 272.0)
        };
        let poster_radius = pholix_ui::tv::RADIUS_CARD;
        let mut preview = el()
            .key("detail-preview")
            .w(stage_width)
            .h(stage_height)
            .radius(poster_radius)
            .continuous_corners()
            .clip_rounded(poster_radius)
            .fill(pal.fill_normal)
            .shadow(
                pholix_ui::tv::SHADOW_HERO.0,
                pholix_ui::tv::SHADOW_HERO.1,
                pal.shadow,
            )
            .border(1.0, pal.stroke_control)
            .role("button")
            .label(pholix_ui::t!("detail.play"))
            .help(pholix_ui::t!("detail.play"));
        if playable {
            preview = preview.on_press(theme.press(pholix_ui::Tap::Episode(
                self.episode_cursor.selected().unwrap_or(0),
            )));
        }
        if let Some(cover) = self.cover.as_ref() {
            preview = preview
                .child(
                    el().key("detail-cover")
                        .absolute(0.0, 0.0)
                        .w_full()
                        .h_full()
                        .pixels_fit(cover.pixels(), SurfaceFit::Fill),
                )
                .child(el().absolute(0.0, 0.0).w_full().h_full().linear_gradient(
                    std::f32::consts::PI,
                    [(0.45, Color::TRANSPARENT), (1.0, Color::BLACK.alpha(0.42))],
                ));
        } else {
            preview = preview.child(el().absolute(0.0, 0.0).w_full().h_full().gradient(
                Color::srgb_u8(0x2c, 0x33, 0x46),
                Color::srgb_u8(0x12, 0x14, 0x1d),
            ));
        }
        if playable {
            preview = preview.child(
                el().key("detail-play")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .center()
                    .child(
                        el().w(56.0)
                            .h(56.0)
                            .radius(28.0)
                            .fill(Color::BLACK.alpha(0.46))
                            .border(1.0, pal.overlay_stroke)
                            .center()
                            .child(pholix_ui::icons::play_at(24.0, Color::WHITE)),
                    ),
            );
        }
        let header = if compact {
            col().w_full().gap(16.0).child(preview).child(info.w_full())
        } else {
            row()
                .w_full()
                .gap(32.0)
                .items_start()
                .child(preview)
                .child(info.grow(1.0).min_w(0.0))
        };
        let mut body = col().w_full().max_w(980.0).gap(24.0).child(header);
        // 线路与来源：单线路也列出，来源站点标签与集数一目了然，且排在剧集之前保证首屏可见。
        body = body.child(
            col()
                .w_full()
                .gap(12.0)
                .child(
                    text(pholix_ui::t!("detail.lines"))
                        .key("flag-title")
                        .font(pholix_ui::tv::section_style())
                        .color(pal.ink),
                )
                .child(self.line_select_view(theme)),
        );
        // 剧集：范围分组与当前页剧集都用等宽紧凑表格网格，长剧集分页与选集浮层同一套 30 集范围。
        let mut episodes = col().w_full().gap(12.0).child(
            text(pholix_ui::t!("detail.episodes"))
                .key("episode-title")
                .font(pholix_ui::tv::section_style())
                .color(pal.ink),
        );
        if let Some(flag) = self.selected_flag() {
            if flag.episodes.is_empty() {
                episodes = episodes.child(
                    text(pholix_ui::t!("detail.picker_empty"))
                        .key("episode-empty")
                        .font(pholix_ui::tv::body_style())
                        .color(pal.ink_muted),
                );
            } else {
                let range_count = self.episode_range_count();
                let active = self.episode_range();
                if range_count > 1 {
                    let cells: Vec<TableCell> = (0..range_count)
                        .map(|range| {
                            let start = range * PICKER_RANGE_SIZE + 1;
                            let end = ((range + 1) * PICKER_RANGE_SIZE).min(flag.episodes.len());
                            TableCell {
                                key: format!("episode-range-{range}"),
                                label: format!("{start}-{end}"),
                                selected: range == active,
                                tap: pholix_ui::Tap::EpisodeRange(range),
                            }
                        })
                        .collect();
                    episodes = episodes.child(table_grid(
                        "detail-ranges",
                        cells,
                        range_columns(),
                        pholix_ui::tv::TOUCH_MIN,
                        12.0,
                        theme,
                        pal,
                    ));
                }
                let start = active * PICKER_RANGE_SIZE;
                let end = (start + PICKER_RANGE_SIZE).min(flag.episodes.len());
                let cells: Vec<TableCell> = flag.episodes[start..end]
                    .iter()
                    .enumerate()
                    .map(|(offset, episode)| {
                        let index = start + offset;
                        let label = if episode.name.is_empty() {
                            (index + 1).to_string()
                        } else {
                            episode.name.clone()
                        };
                        TableCell {
                            key: format!("episode-{index}"),
                            label,
                            selected: Some(index) == self.episode_cursor.selected(),
                            tap: pholix_ui::Tap::Episode(index),
                        }
                    })
                    .collect();
                episodes = episodes.child(table_grid(
                    "detail-episodes",
                    cells,
                    picker_columns(),
                    pholix_ui::tv::TOUCH_MIN,
                    13.0,
                    theme,
                    pal,
                ));
            }
        }
        body = body.child(episodes);
        pholix_ui::page_bare(theme, body)
    }
}

/// 表格细分隔线：比普通描边更轻，密集网格不显笨重。
fn table_line(pal: pholix_ui::tv::Palette) -> Color {
    pal.ink.alpha(if pal.dark { 0.085 } else { 0.08 })
}

/// 表格外框：圆角 + 细描边 + 圆角裁剪，内部行与单元格用细分隔线拼接。
fn table_frame(key: &str, pal: pholix_ui::tv::Palette) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .radius(pholix_ui::tv::RADIUS_CARD)
        .border(1.0, pal.stroke_soft)
        .clip_rounded(pholix_ui::tv::RADIUS_CARD)
}

/// 等宽网格表格的一格。
struct TableCell {
    key: String,
    label: String,
    selected: bool,
    tap: pholix_ui::Tap,
}

/// 紧凑表格网格：等宽单元格、细分隔线、固定行高；末行只画实际单元格，
/// 不足一行用无边框占位保持列对齐，不画空 cell 的边框与底色。
fn table_grid(
    key: &str,
    cells: Vec<TableCell>,
    columns: usize,
    row_height: f32,
    font_size: f32,
    theme: &pholix_ui::Theme,
    pal: pholix_ui::tv::Palette,
) -> El {
    let columns = columns.max(1);
    let basis = 1.0 / columns as f32;
    let row_count = cells.len().div_ceil(columns).max(1);
    let mut table = table_frame(key, pal);
    for row_index in 0..row_count {
        let mut line = row().w_full().h(row_height).items_center();
        let bottom = if row_index + 1 < row_count { 1.0 } else { 0.0 };
        for col_index in 0..columns {
            let Some(cell) = cells.get(row_index * columns + col_index) else {
                // 末行剩余列：只留无边框空位维持上方列宽，不画空 cell。
                line = line.child(
                    el().grow(1.0)
                        .flex_basis_frac(basis)
                        .min_w(0.0)
                        .h(row_height),
                );
                continue;
            };
            let borders = [0.0, 0.0, bottom, if col_index > 0 { 1.0 } else { 0.0 }];
            let selected = cell.selected;
            line = line.child(
                el().key(cell.key.clone())
                    .grow(1.0)
                    // 固定等分列宽：只靠 grow 时，标签字数不同（第1集 / 第25集）会把列宽带偏。
                    .flex_basis_frac(basis)
                    .min_w(0.0)
                    .h(row_height)
                    .px(8.0)
                    .center()
                    // 文字省略在布局里已经算好；这里再按格裁切，防止某些平台的文字绘制
                    // 不跟随省略、把整串字画到相邻格（Windows 上实测会）。
                    .clip_rounded(0.0)
                    .fill(if selected {
                        pal.primary
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(if selected {
                        pal.primary
                    } else {
                        pal.fill_hover
                    })
                    .border_sides(borders, table_line(pal))
                    .role("button")
                    .label(cell.label.clone())
                    .child(
                        text(cell.label.clone())
                            .font(rune::TextStyle::new(
                                font_size,
                                if selected { 700.0 } else { 500.0 },
                            ))
                            .color(if selected { pal.on_primary } else { pal.ink })
                            .truncate()
                            // 省略成 … 时，悬停显示完整剧集名（AppKit 式展开提示）。
                            .help_when_truncated(cell.label.clone()),
                    )
                    .on_press(theme.press(cell.tap)),
            );
        }
        table = table.child(line);
    }
    table
}

/// 线路表格表头的一列：弱化字号、可指定右对齐（集数列）。
fn line_header_cell(
    label: &str,
    grow: f32,
    divider: bool,
    align_end: bool,
    pal: pholix_ui::tv::Palette,
) -> El {
    let mut cell = row()
        .grow(grow)
        .min_w(0.0)
        .h(32.0)
        .items_center()
        .px(12.0)
        .border_sides(
            [0.0, 0.0, 0.0, if divider { 1.0 } else { 0.0 }],
            table_line(pal),
        );
    if align_end {
        cell = cell.justify_end();
    }
    cell.child(
        text(label.to_owned())
            .font(rune::TextStyle::new(12.5, 600.0))
            .color(pal.ink_faint)
            .max_lines(1),
    )
}

/// 选集浮层右上角关闭按钮：点一下回到播放页。
fn picker_close_button(theme: &pholix_ui::Theme, pal: pholix_ui::tv::Palette) -> El {
    el().key("picker-close")
        .w(36.0)
        .h(36.0)
        .radius(18.0)
        .hit_slop(pholix_ui::tv::touch_slop(36.0))
        .fill(pal.fill_normal)
        .hover(pal.fill_hover)
        .press(pal.fill_active)
        .press_scale(pholix_ui::tv::PRESS_SCALE_ICON)
        .border(1.0, pal.stroke_control)
        .center()
        .role("button")
        .label(pholix_ui::t!("detail.picker_close"))
        .help(pholix_ui::t!("detail.picker_close"))
        .child(pholix_ui::icons::close(18.0, pal.ink))
        .on_press(theme.press(pholix_ui::Tap::Back))
}

/// 选集浮层的空态：该线路没有剧集。
fn picker_empty(pal: pholix_ui::tv::Palette) -> El {
    text(pholix_ui::t!("detail.picker_empty"))
        .key("picker-empty")
        .font(pholix_ui::tv::caption_style())
        .color(pal.ink_faint)
}

/// 播放页弹出的选择器：线路或剧集。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Flag,
    Episode,
}

/// 毫秒进度格式化为 `mm:ss`，超过一小时用 `h:mm:ss`。
fn format_clock(position_ms: i64) -> String {
    let total = position_ms.max(0) / 1000;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// 片源简介常带网页标签和实体（如 `<p>&nbsp;`）；去掉标签、解常见实体、压成一行。
fn clean_plot(content: &str) -> String {
    let mut stripped = String::with_capacity(content.len());
    let mut in_tag = false;
    for ch in content.chars() {
        match ch {
            '<' => {
                in_tag = true;
                stripped.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            _ => stripped.push(ch),
        }
    }
    let decoded = decode_entities(&stripped);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 解 `&nbsp;`、`&amp;` 等常见 HTML 实体与十进制/十六进制数字实体。
fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find(';') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &after[..end];
        let decoded = match name {
            "nbsp" | "ensp" | "emsp" | "thinsp" => Some(' '),
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "ldquo" | "rdquo" => Some('"'),
            "lsquo" | "rsquo" => Some('\''),
            "middot" => Some('·'),
            "hellip" => Some('…'),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            _ => name
                .strip_prefix('#')
                .and_then(|number| {
                    if let Some(hex) = number
                        .strip_prefix('x')
                        .or_else(|| number.strip_prefix('X'))
                    {
                        u32::from_str_radix(hex, 16).ok()
                    } else {
                        number.parse::<u32>().ok()
                    }
                })
                .and_then(char::from_u32),
        };
        match decoded {
            Some(ch) => out.push(ch),
            None => {
                out.push('&');
                out.push_str(name);
                out.push(';');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// 简介压成一行并限长：长简介会把剧集挤出首屏，尽量一屏看到线路。
fn collapse_plot(content: &str, max_chars: usize) -> String {
    let joined = clean_plot(content);
    if joined.chars().count() <= max_chars {
        joined
    } else {
        let mut out: String = joined.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn vod() -> Vod {
        Vod {
            vod_name: "测试剧".to_owned(),
            vod_play_from: "线路A$$$线路B".to_owned(),
            vod_play_url: "第1集$https://a/1#第2集$https://a/2$$$第1集$https://b/1".to_owned(),
            ..Vod::default()
        }
    }

    #[test]
    fn flags_and_episodes_are_navigable() {
        let mut state = DetailState::new(vod());
        assert_eq!(state.flags().len(), 2);
        assert_eq!(state.selected_episode().unwrap().url, "https://a/1");
        assert!(state.move_episode(true));
        assert_eq!(state.selected_episode().unwrap().url, "https://a/2");
        assert!(!state.move_episode(true));
        assert!(state.move_flag(true));
        assert_eq!(state.selected_flag().unwrap().flag, "线路B");
        assert_eq!(state.selected_episode().unwrap().url, "https://b/1");
    }

    #[test]
    fn restore_resume_selects_the_last_watched_episode() {
        let mut state = DetailState::new(vod());
        assert!(state.restore_resume(Some("线路A"), "https://a/2", 30_000));
        assert_eq!(state.selected_episode().unwrap().name, "第2集");
        assert_eq!(state.resume_position_ms(), Some(30_000));
        assert_eq!(format_clock(30_000), "00:30");

        let mut other = DetailState::new(vod());
        assert!(!other.restore_resume(None, "https://missing", 30_000));
        assert!(other.resume_position_ms().is_none());

        // 上次线路名不匹配时仍按剧集地址在所有线路里查找。
        let mut moved = DetailState::new(vod());
        assert!(moved.restore_resume(Some("线路A"), "https://b/1", 5_000));
        assert_eq!(moved.selected_flag().unwrap().flag, "线路B");
        assert_eq!(moved.selected_episode().unwrap().url, "https://b/1");
    }

    #[test]
    fn resume_point_follows_the_selected_episode_and_can_be_remembered() {
        let mut state = DetailState::new(vod());
        assert!(state.restore_resume(Some("线路A"), "https://a/2", 30_000));
        assert_eq!(state.resume_position_ms(), Some(30_000));
        // 切到别的剧集：续播点不匹配当前选中项，主按钮回到「立即播放」。
        assert!(state.select_episode(0));
        assert!(state.resume_position_ms().is_none());
        // 在新剧集上记住进度：续播点改为当前剧集，原剧集不再显示续播。
        assert!(state.remember_resume(45_000));
        assert_eq!(state.resume_position_ms(), Some(45_000));
        assert!(state.select_episode(1));
        assert!(state.resume_position_ms().is_none());
        assert!(state.select_episode(0));
        assert_eq!(state.resume_position_ms(), Some(45_000));
        // 进度归零（播完/从头看）清掉续播提示。
        assert!(state.clear_resume());
        assert!(state.resume_position_ms().is_none());
        assert!(!state.remember_resume(0));
        assert!(state.resume_position_ms().is_none());
    }

    #[test]
    fn detail_view_marks_resume_cta_and_note() {
        fn view(
            state: &(DetailState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(DetailState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let mut detail = DetailState::new(vod());
        assert!(detail.restore_resume(Some("线路A"), "https://a/2", 30_000));
        let mut rt = rune::Runtime::new(
            (detail, pholix_ui::Taps::new()),
            view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("detail-play-action").is_some());
        assert!(rt.find("detail-resume-note").is_some());
        rt.click("detail-play-action");
        assert_eq!(
            rt.state.1.drain(),
            vec![pholix_ui::Tap::Episode(1)],
            "主按钮应播放续播剧集"
        );
    }

    #[test]
    fn reverse_episodes_mirrors_the_selected_index() {
        let mut state = DetailState::new(Vod {
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://a/1#第2集$https://a/2#第3集$https://a/3".to_owned(),
            ..Vod::default()
        });
        assert!(state.select_episode(0));
        assert_eq!(state.selected_episode().unwrap().url, "https://a/1");
        state.reverse_episodes();
        assert_eq!(state.selected_episode_index(), Some(2));
        assert_eq!(state.selected_episode().unwrap().url, "https://a/1");
        assert_eq!(state.flags()[0].episodes[0].url, "https://a/3");
        state.reverse_episodes();
        assert_eq!(state.selected_episode().unwrap().url, "https://a/1");
        assert_eq!(state.flags()[0].episodes[0].url, "https://a/1");
    }

    #[test]
    fn adjacent_episode_clamps_without_moving_the_cursor() {
        let mut state = DetailState::new(Vod {
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://a/1#第2集$https://a/2#第3集$https://a/3".to_owned(),
            ..Vod::default()
        });
        assert_eq!(state.adjacent_episode(true).unwrap().url, "https://a/2");
        assert_eq!(state.adjacent_episode(false).unwrap().url, "https://a/1");
        assert_eq!(state.selected_episode_index(), Some(0));
        assert!(state.select_episode(2));
        assert_eq!(state.adjacent_episode(true).unwrap().url, "https://a/3");
        assert_eq!(state.adjacent_episode(false).unwrap().url, "https://a/2");
        assert_eq!(state.selected_episode_index(), Some(2));
    }

    #[test]
    fn plot_and_people_are_shortened_into_one_line() {
        assert_eq!(collapse_plot("  a\n b  ", 10), "a b");
        assert_eq!(
            clean_plot("<p>&nbsp;少年 <b>修行</b>&amp; 成长&#65306;</p><br/>终成强者"),
            "少年 修行 & 成长： 终成强者",
        );
        assert_eq!(
            collapse_plot("一二三四五六", 4),
            "一二三四…",
            "按字符截断，不能切坏多字节"
        );
        let mut value = vod();
        value.vod_director = "张三".to_owned();
        value.vod_content = "长简介\n第二行".to_owned();
        let mut rt = rune::Runtime::new(
            DetailState::new(value),
            |state: &DetailState, _cx: &mut rune::Cx<DetailState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("detail-people").is_some());
        assert!(rt.find("detail-plot").is_some());
    }

    #[test]
    fn empty_detail_renders_a_hint() {
        let state = DetailState::new(Vod::default());
        let mut rt = rune::Runtime::new(
            state,
            |state: &DetailState, _cx: &mut rune::Cx<DetailState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("detail-empty").is_some());
    }

    #[test]
    fn view_shows_the_cover_when_available() {
        use std::sync::Arc;
        const PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15,
            0, 1, 5, 1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        let cover = rune::ImageCache::new(Arc::new(|| {})).load(PNG);
        assert_eq!(cover.wait().unwrap(), [1, 1], "封面应按 PNG 解码");
        let mut state = DetailState::new(vod());
        state.set_cover(cover);
        let mut rt = rune::Runtime::new(
            state,
            |state: &DetailState, _cx: &mut rune::Cx<DetailState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("detail-preview").is_some());
        assert!(rt.find("detail-cover").is_some());
        assert!(rt.find("detail-play").is_some());
    }

    #[test]
    fn picker_exposes_lines_and_episodes() {
        let mut rt = rune::Runtime::new(
            DetailState::new(vod()),
            |state: &DetailState, _cx: &mut rune::Cx<DetailState>| {
                state.picker_view(
                    PickerKind::Flag,
                    &pholix_ui::Theme::new(true, &pholix_ui::Taps::new()),
                )
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("picker-lines").is_some(), "线路浮层用线路表格");
        assert!(rt.find("flag-1").is_some());
        assert!(rt.find("flag-source-1").is_some(), "浮层线路行带来源标签");
        let mut rt = rune::Runtime::new(
            DetailState::new(vod()),
            |state: &DetailState, _cx: &mut rune::Cx<DetailState>| {
                state.picker_view(
                    PickerKind::Episode,
                    &pholix_ui::Theme::new(true, &pholix_ui::Taps::new()),
                )
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(
            rt.find("picker-lines").is_some(),
            "多线路时选集浮层带线路表格"
        );
        assert!(rt.find("flag-1").is_some());
        assert!(rt.find("picker-grid").is_some(), "选集浮层用剧集表格");
        assert!(rt.find("episode-1").is_some());
        assert!(rt.find("picker-help").is_some());
    }

    #[test]
    fn favorite_action_is_clickable_and_emits_a_tap() {
        fn view(
            state: &(DetailState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(DetailState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let state = (DetailState::new(vod()), pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("detail-favorite");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::DetailFavorite]);
    }

    #[test]
    fn plot_toggle_emits_a_tap_and_flips_the_state() {
        fn view(
            state: &(DetailState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(DetailState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let mut value = vod();
        value.vod_content = "长简介".repeat(60);
        let state = (DetailState::new(value), pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("detail-plot").is_some());
        assert!(rt.find("detail-plot-toggle").is_some());
        rt.click("detail-plot-toggle");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::DetailPlotToggle]);
        assert!(rt.state.0.toggle_plot());
        assert!(rt.state.0.is_plot_expanded());
        assert!(rt.state.0.toggle_plot());
        assert!(!rt.state.0.is_plot_expanded());
    }

    #[test]
    fn view_exposes_flags_and_episodes() {
        let state = DetailState::new(vod());
        let mut rt = rune::Runtime::new(
            state,
            |state: &DetailState, _cx: &mut rune::Cx<DetailState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("flag-title").is_some(), "线路区始终有标题");
        assert!(
            rt.find("detail-line-trigger").is_some(),
            "线路下拉触发器始终显示"
        );
        assert!(
            rt.find("detail-line-source").is_some(),
            "当前线路的来源标签可见"
        );
        assert!(rt.find("detail-flags").is_none(), "线路下拉默认收起");
        assert!(rt.find("flag-0").is_none(), "收起时不铺开全部线路");
        assert!(rt.find("episode-1").is_some());
        let (_, line_y) = rt.find("detail-line-trigger").unwrap();
        let (_, episode_y) = rt.find("episode-1").unwrap();
        assert!(
            line_y < episode_y,
            "线路下拉排在剧集之前（line y={line_y}, episode y={episode_y}）"
        );
    }

    #[test]
    fn line_dropdown_lists_all_lines_and_switches() {
        fn view(
            state: &(DetailState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(DetailState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let state = (DetailState::new(vod()), pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("detail-line-trigger");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::DetailLineMenu]);
        assert!(rt.state.0.toggle_line_menu());
        rt.invalidate();
        rt.frame(0.1);
        for key in [
            "detail-flags",
            "flag-0",
            "flag-1",
            "flag-source-0",
            "flag-source-1",
        ] {
            assert!(rt.find(key).is_some(), "展开后 {key} 必须可定位");
        }
        let (_, flag_y) = rt.find("flag-0").unwrap();
        let (_, episode_y) = rt.find("episode-1").unwrap();
        assert!(
            flag_y < episode_y,
            "展开的线路列表在剧集之前（flag y={flag_y}, episode y={episode_y}）"
        );
        rt.click("flag-1");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::Flag(1)]);
        assert!(rt.state.0.select_flag(1), "点选另一条线路切过去");
        assert!(!rt.state.0.line_menu_open(), "选择线路后自动收起下拉");
        rt.invalidate();
        rt.frame(0.2);
        assert!(rt.find("detail-flags").is_none(), "收起后不再铺开线路表格");
        assert!(rt.find("detail-line-trigger").is_some());
        assert!(rt.find("episode-0").is_some(), "换线路后剧集列表跟着更新");
    }

    #[test]
    fn single_line_detail_lists_the_line_and_source_tag() {
        fn view(
            state: &(DetailState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(DetailState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let mut detail = DetailState::new(Vod {
            vod_name: "单线剧".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://a/1#第2集$https://a/2".to_owned(),
            ..Vod::default()
        });
        assert_eq!(detail.source_tag(0), None, "未记录站点名时来源为空");
        detail.set_primary_source("甲站");
        assert_eq!(detail.source_tag(0).as_deref(), Some("甲站"));
        let state = (detail, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("episode-0").is_some());
        assert!(rt.find("flag-title").is_some());
        assert!(
            rt.find("detail-line-trigger").is_some(),
            "单线路也有线路下拉"
        );
        assert!(
            rt.find("detail-line-source").is_some(),
            "当前线路带来源标签"
        );
        assert!(rt.find("flag-0").is_none(), "默认收起不铺开线路列表");
        rt.click("detail-line-trigger");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::DetailLineMenu]);
        assert!(rt.state.0.toggle_line_menu());
        rt.invalidate();
        rt.frame(0.1);
        assert!(rt.find("flag-0").is_some(), "展开后列出单线路行");
        assert!(rt.find("flag-source-0").is_some(), "线路行带来源标签");
        rt.click("flag-0");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::Flag(0)]);
        assert!(rt.state.0.select_flag(0), "点当前线路只收起下拉也算变化");
        assert!(!rt.state.0.line_menu_open());
    }

    #[test]
    fn detail_line_table_enumerates_sources_and_collapses_clusters() {
        fn view(
            state: &(DetailState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(DetailState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        use pholix_core::model::Site;
        let mut detail = DetailState::new(Vod {
            vod_id: "a".to_owned(),
            vod_name: "同名".to_owned(),
            vod_play_from: "线路A$$$线路B".to_owned(),
            vod_play_url: "第1集$https://a/1.m3u8#第2集$https://a/2.m3u8$$$第1集$https://a/b.m3u8"
                .to_owned(),
            ..Vod::default()
        });
        detail.set_primary_source("甲站");
        assert!(detail.add_source(
            &SourceRef {
                site: Site {
                    key: "b".to_owned(),
                    name: "乙站".to_owned(),
                    ..Site::default()
                },
                vod_id: "b1".to_owned(),
            },
            &Vod {
                vod_id: "b1".to_owned(),
                vod_play_from: "线路A$$$线路C".to_owned(),
                vod_play_url: "第1集$https://b/1.m3u8$$$第1集$https://b/c.m3u8".to_owned(),
                ..Vod::default()
            },
        ));
        assert_eq!(detail.source_tag(0).as_deref(), Some("甲站"));
        assert_eq!(detail.source_tag(1).as_deref(), Some("乙站"));
        let mut detail = detail;
        assert!(detail.toggle_line_menu(), "先展开线路下拉");
        let state = (detail, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for key in [
            "flag-group-0",
            "flag-0",
            "flag-source-0",
            "flag-1",
            "flag-source-1",
            "flag-2",
            "flag-3",
        ] {
            assert!(rt.find(key).is_some(), "{key} 必须可定位");
        }
        assert!(rt.find("flag-group-1").is_none(), "单来源线路不出簇标题");
        rt.click("flag-group-0");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::LineGroup(0)]);
        assert!(rt.state.0.toggle_line_group(0));
        rt.invalidate();
        rt.frame(0.1);
        assert!(rt.find("flag-group-0").is_some(), "折叠后仍保留簇标题");
        assert!(rt.find("flag-0").is_none(), "折叠后簇内线路隐藏");
        assert!(rt.find("flag-2").is_some(), "其它线路仍显示");
        assert!(rt.state.0.select_flag(2));
        assert!(!rt.state.0.line_menu_open(), "选择线路后自动收起下拉");
    }

    #[test]
    fn line_dropdown_reveals_current_group_and_closes_cleanly() {
        use pholix_core::model::Site;
        let mut detail = DetailState::new(Vod {
            vod_id: "a".to_owned(),
            vod_name: "同名".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://a/1.m3u8".to_owned(),
            ..Vod::default()
        });
        assert!(detail.add_source(
            &SourceRef {
                site: Site {
                    key: "b".to_owned(),
                    name: "乙站".to_owned(),
                    ..Site::default()
                },
                vod_id: "b1".to_owned(),
            },
            &Vod {
                vod_id: "b1".to_owned(),
                vod_play_from: "线路A".to_owned(),
                vod_play_url: "第1集$https://b/1.m3u8".to_owned(),
                ..Vod::default()
            },
        ));
        assert!(!detail.line_menu_open(), "默认收起");
        assert!(detail.toggle_line_menu());
        assert!(detail.line_menu_open());
        assert!(detail.toggle_line_group(0), "展开状态下可折叠当前簇");
        assert!(detail.line_group_collapsed(0));
        assert!(detail.close_line_menu());
        assert!(!detail.line_menu_open());
        assert!(!detail.close_line_menu(), "已收起时关闭返回 false");
        assert!(detail.toggle_line_menu());
        assert!(
            !detail.line_group_collapsed(0),
            "重新展开下拉时自动展开当前线路所在簇"
        );
    }

    fn long_vod(count: usize) -> Vod {
        let episodes: Vec<String> = (1..=count)
            .map(|index| format!("第{index}集$https://a/{index}"))
            .collect();
        Vod {
            vod_name: "长剧".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: episodes.join("#"),
            ..Vod::default()
        }
    }

    #[test]
    fn picker_grid_pages_long_series_and_moves_by_columns() {
        let mut state = DetailState::new(long_vod(36));
        assert_eq!(state.episode_range_count(), 2);
        assert_eq!(state.episode_range(), 0);
        assert!(state.select_episode_range(1), "可以切到第二页");
        assert_eq!(state.selected_episode_index(), Some(0), "切页不改变选中集");
        assert!(!state.select_episode_range(2), "越界页不生效");
        assert!(!state.select_episode_range(1), "重复切同一页不生效");
        assert!(state.select_episode(31));
        assert_eq!(state.episode_range(), 1, "选中集所在页跟随光标");

        let columns = picker_columns();
        assert_eq!(columns, 8, "960×600 归入平板/电视类，8 列");
        let mut state = DetailState::new(long_vod(36));
        assert!(state.move_episode_vertical(true));
        assert_eq!(state.selected_episode_index(), Some(columns));
        assert!(state.move_episode_horizontal(true));
        assert_eq!(state.selected_episode_index(), Some(columns + 1));
        assert!(state.move_episode_vertical(false));
        assert_eq!(state.selected_episode_index(), Some(1));
        assert!(state.move_episode_vertical(false), "首行再向上夹到首集");
        assert_eq!(state.selected_episode_index(), Some(0));
        assert!(!state.move_episode_vertical(false), "已在首行不移动");
    }

    #[test]
    fn episode_grid_last_row_has_no_empty_cells() {
        fn view(
            state: &(DetailState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(DetailState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        // 30 集按 8 列排：前 3 行满列，末行 6 格；末行实际格宽必须与上方一致，
        // 不能因为补空 cell 而把末行拉宽。
        let state = (DetailState::new(long_vod(30)), pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        let columns = picker_columns();
        assert_eq!(columns, 8);
        let (x0, _) = rt.find("episode-0").unwrap();
        let (x1, _) = rt.find("episode-1").unwrap();
        let (x24, y24) = rt.find("episode-24").unwrap();
        let (x25, y25) = rt.find("episode-25").unwrap();
        assert!((y24 - y25).abs() < 0.5, "末行同排");
        assert!(
            ((x25 - x24) - (x1 - x0)).abs() < 0.5,
            "末行单元格与上方等宽对齐：{x24},{x25} vs {x0},{x1}"
        );
    }

    #[test]
    fn picker_renders_sheet_header_and_only_the_active_range() {
        fn view(
            state: &(DetailState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(DetailState, pholix_ui::Taps)>,
        ) -> El {
            state
                .0
                .picker_view(PickerKind::Episode, &pholix_ui::Theme::new(true, &state.1))
        }
        let mut state = DetailState::new(long_vod(36));
        assert!(state.select_episode(2));
        let state = (state, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        for key in [
            "picker-sheet",
            "picker-header",
            "picker-title",
            "picker-subtitle",
            "picker-close",
            "picker-ranges",
            "episode-range-0",
            "episode-range-1",
            "picker-grid",
            "episode-0",
            "episode-29",
            "picker-help",
        ] {
            assert!(rt.find(key).is_some(), "{key} 必须可定位");
        }
        assert!(rt.find("episode-30").is_none(), "第二页剧集先不渲染");
        assert!(
            rt.find("episode-0").is_some()
                && rt.find("episode-29").is_some()
                && rt.find("episode-30").is_none(),
            "只渲染当前范围页的 30 集"
        );
        // 浮层表格与详情页同一套等宽网格：960×600 归入 Medium，剧集 8 列、范围 6 列。
        let (_, ep0_y) = rt.find("episode-0").unwrap();
        let (_, ep7_y) = rt.find("episode-7").unwrap();
        let (_, ep8_y) = rt.find("episode-8").unwrap();
        assert!((ep0_y - ep7_y).abs() < 0.5, "前 8 集在同一行");
        assert!(ep8_y > ep0_y, "第 9 集换到下一行");
        let (_, range0_y) = rt.find("episode-range-0").unwrap();
        let (_, range1_y) = rt.find("episode-range-1").unwrap();
        assert!((range0_y - range1_y).abs() < 0.5, "两页范围同在一行");
        let (_, grid_y) = rt.find("picker-grid").unwrap();
        assert!(range0_y < grid_y, "范围表在剧集表上方");
        let mut state = DetailState::new(long_vod(36));
        assert!(state.select_episode_range(1));
        let state = (state, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("episode-30").is_some());
        assert!(rt.find("episode-35").is_some());
        assert!(rt.find("episode-0").is_none(), "切到第二页后不再渲染第一页");
    }

    #[test]
    fn add_source_clusters_same_line_names_and_tags_source() {
        use pholix_core::model::Site;
        let mut detail = DetailState::new(Vod {
            vod_id: "a".to_owned(),
            vod_name: "同名".to_owned(),
            vod_play_from: "线路A$$$线路B".to_owned(),
            vod_play_url: "第1集$https://a/1.m3u8$$$第1集$https://a/b.m3u8".to_owned(),
            ..Vod::default()
        });
        assert_eq!(detail.source_count(), 1);
        assert_eq!(detail.flag_label(0), "线路A");
        let source = SourceRef {
            site: Site {
                key: "b".to_owned(),
                name: "乙站".to_owned(),
                ..Site::default()
            },
            vod_id: "b1".to_owned(),
        };
        let other = Vod {
            vod_id: "b1".to_owned(),
            vod_name: "同名".to_owned(),
            vod_play_from: "线路A$$$线路C".to_owned(),
            vod_play_url: "第1集$https://b/1.m3u8$$$第1集$https://b/c.m3u8".to_owned(),
            ..Vod::default()
        };
        assert!(detail.add_source(&source, &other));
        let names: Vec<&str> = detail
            .flags()
            .iter()
            .map(|flag| flag.flag.as_str())
            .collect();
        assert_eq!(
            names,
            ["线路A", "线路A", "线路B", "线路C"],
            "同名线路聚类相邻，新线路追加在后"
        );
        assert_eq!(detail.flag_label(0), "线路A", "主来源线路不挂来源名");
        assert_eq!(
            detail.flag_label(1),
            "线路A · 乙站",
            "其它来源线路挂来源标签"
        );
        assert_eq!(detail.flag_label(2), "线路B");
        assert_eq!(
            detail.flag_source(1).map(|item| item.site.key.as_str()),
            Some("b")
        );
        assert_eq!(detail.source_count(), 2);
        assert!(
            !detail.add_source(&source, &other),
            "同来源同名线路不重复添加"
        );
        // 选中线路后并入新来源，选中项保持不变。
        assert!(detail.select_flag(3));
        let more = SourceRef {
            site: Site {
                key: "c".to_owned(),
                name: "丙站".to_owned(),
                ..Site::default()
            },
            vod_id: "c1".to_owned(),
        };
        let third = Vod {
            vod_id: "c1".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://c/1.m3u8".to_owned(),
            ..Vod::default()
        };
        assert!(detail.add_source(&more, &third));
        assert_eq!(
            detail.selected_flag().map(|flag| flag.flag.as_str()),
            Some("线路C"),
            "并入新来源后选中线路不跳"
        );
        let names: Vec<&str> = detail
            .flags()
            .iter()
            .map(|flag| flag.flag.as_str())
            .collect();
        assert_eq!(names, ["线路A", "线路A", "线路A", "线路B", "线路C"]);
        assert_eq!(detail.flag_label(2), "线路A · 丙站");
        assert_eq!(detail.flag_label(4), "线路C · 乙站");
        detail.set_primary_source("甲站");
        assert_eq!(detail.flag_label(0), "线路A · 甲站");
        assert_eq!(detail.flag_label(3), "线路B · 甲站");
        detail.set_primary_source("线路B");
        assert_eq!(detail.flag_label(3), "线路B", "站点名与线路名相同不重复");
    }

    #[test]
    fn single_source_lines_show_primary_site_label() {
        let mut detail = DetailState::new(Vod {
            vod_name: "单源".to_owned(),
            vod_play_from: "liangzi$$$lzm3u8".to_owned(),
            vod_play_url: "第1集$https://a/1.m3u8$$$第1集$https://b/1.m3u8".to_owned(),
            ..Vod::default()
        });
        assert_eq!(
            detail.flag_label(0),
            "liangzi",
            "未记录站点名时只显示线路名"
        );
        detail.set_primary_source("甲站");
        assert_eq!(detail.flag_label(0), "liangzi · 甲站");
        assert_eq!(detail.flag_label(1), "lzm3u8 · 甲站");
        detail.set_primary_source("  ");
        assert_eq!(detail.flag_label(0), "liangzi", "空白站点名不追加");
        detail.set_primary_source("LIANGZI");
        assert_eq!(detail.flag_label(0), "liangzi", "与线路名相同不重复");
    }

    #[test]
    fn adjacent_episode_reports_direction_availability() {
        let mut detail = DetailState::new(Vod {
            vod_name: "多集".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: "第1集$https://a/1.m3u8#第2集$https://a/2.m3u8#第3集$https://a/3.m3u8"
                .to_owned(),
            ..Vod::default()
        });
        assert!(!detail.has_adjacent_episode(false), "首集没有上一集");
        assert!(detail.has_adjacent_episode(true));
        assert!(detail.select_episode(1));
        assert!(detail.has_adjacent_episode(false));
        assert!(detail.has_adjacent_episode(true));
        assert!(detail.select_episode(2));
        assert!(detail.has_adjacent_episode(false));
        assert!(!detail.has_adjacent_episode(true), "末集没有下一集");
        let empty = DetailState::new(Vod::default());
        assert!(!empty.has_adjacent_episode(true));
        assert!(!empty.has_adjacent_episode(false));
    }

    #[test]
    fn long_series_pages_episodes_on_the_detail_page() {
        let episodes: Vec<String> = (1..=40)
            .map(|index| format!("第{index}集$https://a/{index}.m3u8"))
            .collect();
        let detail = DetailState::new(Vod {
            vod_id: "a".to_owned(),
            vod_name: "长剧".to_owned(),
            vod_play_from: "线路A".to_owned(),
            vod_play_url: episodes.join("#"),
            ..Vod::default()
        });
        let mut rt = rune::Runtime::new(
            detail,
            |state: &DetailState, _cx: &mut rune::Cx<DetailState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(
            rt.find("detail-line-trigger").is_some(),
            "单线路也显示线路下拉"
        );
        assert!(rt.find("detail-ranges").is_some(), "长剧集出范围分页");
        assert!(rt.find("detail-episodes").is_some());
        assert!(rt.find("episode-range-1").is_some());
        assert!(rt.find("episode-0").is_some());
        assert!(rt.find("episode-29").is_some());
        assert!(rt.find("episode-30").is_none(), "第二页剧集不在首屏铺开");
        // 960×600 归入 Medium，剧集表 8 列：同一行等高，第 9 集换到下一行。
        let (_, row0_y) = rt.find("episode-0").unwrap();
        let (_, row0_last_y) = rt.find("episode-7").unwrap();
        let (_, row1_y) = rt.find("episode-8").unwrap();
        assert!((row0_y - row0_last_y).abs() < 0.5, "前 8 集在同一行");
        assert!(row1_y > row0_y, "第 9 集换到下一行");
        assert!(rt.state.select_episode_range(1));
        rt.invalidate();
        rt.frame(0.1);
        assert!(rt.find("episode-30").is_some());
        assert!(rt.find("episode-39").is_some());
        assert!(rt.find("episode-0").is_none());
    }

    #[test]
    fn episode_table_uses_compact_columns_on_phone() {
        let detail = DetailState::new(long_vod(30));
        let mut rt = rune::Runtime::new(
            detail,
            |state: &DetailState, _cx: &mut rune::Cx<DetailState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (390.0, 844.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("episode-0").is_some());
        let (_, first_y) = rt.find("episode-0").unwrap();
        let (_, fifth_y) = rt.find("episode-4").unwrap();
        let (_, sixth_y) = rt.find("episode-5").unwrap();
        assert!((first_y - fifth_y).abs() < 0.5, "前 5 集在同一行");
        assert!(sixth_y > first_y, "第 6 集换到下一行");
    }

    #[test]
    fn picker_renders_group_heading_for_clustered_lines() {
        use pholix_core::model::Site;
        let mut detail = DetailState::new(Vod {
            vod_id: "a".to_owned(),
            vod_name: "同名".to_owned(),
            vod_play_from: "线路A$$$线路B".to_owned(),
            vod_play_url: "第1集$https://a/1.m3u8$$$第1集$https://a/b.m3u8".to_owned(),
            ..Vod::default()
        });
        assert!(detail.add_source(
            &SourceRef {
                site: Site {
                    key: "b".to_owned(),
                    name: "乙站".to_owned(),
                    ..Site::default()
                },
                vod_id: "b1".to_owned(),
            },
            &Vod {
                vod_id: "b1".to_owned(),
                vod_play_from: "线路A$$$线路C".to_owned(),
                vod_play_url: "第1集$https://b/1.m3u8$$$第1集$https://b/c.m3u8".to_owned(),
                ..Vod::default()
            },
        ));
        assert_eq!(detail.line_groups().len(), 3, "同名线路聚成一簇");
        let mut rt = rune::Runtime::new(
            detail,
            |state: &DetailState, _cx: &mut rune::Cx<DetailState>| {
                state.picker_view(
                    PickerKind::Flag,
                    &pholix_ui::Theme::new(true, &pholix_ui::Taps::new()),
                )
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("flag-group-0").is_some(), "多来源同名线路出组标题");
        assert!(rt.find("flag-group-1").is_none(), "单来源线路不出组标题");
        assert!(rt.find("flag-0").is_some());
        assert!(rt.find("flag-1").is_some());
        assert!(rt.find("flag-2").is_some());
        // 折叠多来源簇：组内 chip 隐藏、选中线路落到簇内第一条；单来源簇不可折叠。
        assert!(!rt.state.toggle_line_group(1), "单来源线路不可折叠");
        assert!(rt.state.toggle_line_group(0));
        assert!(rt.state.line_group_collapsed(0));
        assert_eq!(rt.state.selected_flag_index(), Some(0));
        rt.invalidate();
        rt.frame(0.1);
        assert!(rt.find("flag-group-0").is_some(), "折叠后仍保留组标题");
        assert!(rt.find("flag-0").is_none(), "折叠后簇内线路隐藏");
        assert!(rt.find("flag-2").is_some(), "其它线路仍显示");
        // 键盘进入折叠簇内线路时自动展开。
        assert!(rt.state.move_flag(true));
        assert!(!rt.state.line_group_collapsed(0), "进入折叠簇自动展开");
        rt.invalidate();
        rt.frame(0.2);
        assert!(rt.find("flag-1").is_some());
        assert!(rt.state.toggle_line_group(0));
        assert!(rt.state.toggle_line_group(0));
        assert!(!rt.state.line_group_collapsed(0), "再点一次恢复展开");
    }
}

#[cfg(test)]
mod layout_guards {
    use super::*;

    /// 剧集名很长（社区站常见）时，格子里的文字必须被省略在格内：横向溢出会压到相邻格，
    /// 在真机上表现为整行文字重影成"乱码"。用布局树直接量：每段剧集文字都完整落在某一格内。
    #[test]
    fn long_episode_labels_stay_inside_their_cells() {
        const COUNT: usize = 11;
        let episodes: Vec<String> = (1..=COUNT)
            .map(|index| format!("无名之辈2：这是很长的一集名字第{index}集$https://a/{index}"))
            .collect();
        let vod = Vod {
            vod_name: "好事BlingBling".to_owned(),
            vod_play_from: "优酷".to_owned(),
            vod_play_url: episodes.join("#"),
            ..Vod::default()
        };
        let state = (DetailState::new(vod), pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(
            state,
            |state: &(DetailState, pholix_ui::Taps),
             _cx: &mut rune::Cx<(DetailState, pholix_ui::Taps)>| {
                state.0.view(&pholix_ui::Theme::new(true, &state.1))
            },
            (1520.0, 800.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let cells: Vec<[f32; 4]> = (0..COUNT)
            .filter_map(|index| {
                rt.elements()
                    .into_iter()
                    .find(|el| el.key.as_deref() == Some(format!("episode-{index}").as_str()))
                    .map(|el| el.rect)
            })
            .collect();
        assert_eq!(cells.len(), COUNT, "每个剧集格都要可定位");
        let labels: Vec<[f32; 4]> = rt
            .elements()
            .into_iter()
            .filter(|el| {
                el.text
                    .as_deref()
                    .is_some_and(|text| text.starts_with("无名之辈2："))
            })
            .map(|el| el.rect)
            .collect();
        assert_eq!(labels.len(), COUNT, "每格一段剧集文字");
        for label in &labels {
            let inside = cells.iter().any(|cell| {
                let [x, _, w, _] = cell;
                label[0] >= *x - 0.5 && label[0] + label[2] <= *x + *w + 0.5
            });
            assert!(
                inside,
                "剧集文字 {label:?} 必须完整落在某一格内，不能溢出到相邻格"
            );
        }
    }
}

#[cfg(test)]
mod tooltip_guards {
    use super::*;

    /// 省略的剧集名必须带"截断才出现"的悬停提示，完整短名字不该平白多出提示。
    #[test]
    fn truncated_episode_labels_carry_a_hover_tooltip() {
        let names = ["20170708第1期", "短", "20170715第2期很长很长很长很长"];
        let episodes: Vec<String> = names.iter().map(|n| format!("{n}$https://a/x")).collect();
        let vod = Vod {
            vod_name: "综艺".to_owned(),
            vod_play_from: "线路".to_owned(),
            vod_play_url: episodes.join("#"),
            ..Vod::default()
        };
        let state = (DetailState::new(vod), pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(
            state,
            |state: &(DetailState, pholix_ui::Taps),
             _cx: &mut rune::Cx<(DetailState, pholix_ui::Taps)>| {
                state.0.view(&pholix_ui::Theme::new(true, &state.1))
            },
            (560.0, 700.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let helps: Vec<(String, Option<String>)> =
            rt.elements()
                .into_iter()
                .filter(|el| {
                    el.role == "text"
                        && el.text.as_deref().is_some_and(|t| {
                            names.iter().any(|n| t.starts_with(n) || n.starts_with(t))
                        })
                })
                .map(|el| (el.text.clone().unwrap_or_default(), el.help.clone()))
                .collect();
        assert!(!helps.is_empty(), "要能读到剧集文字");
        // 布局会省略的长名字：树里带完整名的 help（悬停/读屏都读全名）。
        let truncated = helps
            .iter()
            .find(|(text, _)| text == "20170708第1期")
            .expect("长名字要在树里");
        assert_eq!(
            truncated.1.as_deref(),
            Some("20170708第1期"),
            "被省略的名字必须带完整名的悬停提示：{helps:?}"
        );
        // 一格放得下的短名字不挂提示，免得每个格子都弹气泡。
        let short = helps
            .iter()
            .find(|(text, _)| text == "短")
            .expect("短名字要在树里");
        assert!(short.1.is_none(), "未省略的名字不该有提示：{helps:?}");
    }
}
