//! `live` 页面：分组与频道列表。

use pholix_live::model::{Channel, Live};
use pholix_ui::ListCursor;
use rune::{El, col, el, row, text};
use std::collections::BTreeSet;

/// 当前选中频道的节目单条目（第三列 `epgData`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramPreview {
    /// 起止时间，如 `19:00–20:00`。
    pub time: String,
    /// 节目名。
    pub title: String,
    /// 是否正在播出。
    pub live: bool,
}

/// 直播状态；隐藏分组（名字带 `_密码`）与空分组不进入列表。
#[derive(Debug, Default)]
pub struct LiveState {
    live: Live,
    groups: Vec<usize>,
    group_cursor: ListCursor,
    channel_cursor: ListCursor,
    favorites: BTreeSet<String>,
    now: std::collections::BTreeMap<String, String>,
    covers: Vec<Option<rune::Image>>,
    source: Option<(String, usize, usize)>,
    programs: Vec<ProgramPreview>,
}

impl LiveState {
    #[must_use]
    pub fn new(live: Live) -> Self {
        let groups: Vec<usize> = live
            .groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !group.is_hidden() && !group.channel.is_empty())
            .map(|(index, _)| index)
            .collect();
        let group_cursor = ListCursor::new(groups.len());
        let channel_cursor = ListCursor::new(
            groups
                .first()
                .map_or(0, |index| live.groups[*index].channel.len()),
        );
        let covers = vec![
            None;
            groups
                .first()
                .map_or(0, |index| live.groups[*index].channel.len())
        ];
        Self {
            live,
            groups,
            group_cursor,
            channel_cursor,
            favorites: BTreeSet::new(),
            now: std::collections::BTreeMap::new(),
            covers,
            source: None,
            programs: Vec::new(),
        }
    }

    #[must_use]
    pub fn live(&self) -> &Live {
        &self.live
    }

    /// 当前分组位置（从 1 起）与分组总数。
    #[must_use]
    pub fn group_position(&self) -> (usize, usize) {
        (
            self.group_cursor.selected().map_or(1, |index| index + 1),
            self.groups.len(),
        )
    }

    #[must_use]
    pub fn selected_group(&self) -> Option<&pholix_live::model::Group> {
        let index = *self.groups.get(self.group_cursor.selected()?)?;
        self.live.groups.get(index)
    }

    /// 当前频道行的元素键。
    #[must_use]
    pub fn selection_key(&self) -> Option<String> {
        self.channel_cursor
            .selected()
            .map(|index| format!("channel-{index}"))
    }

    pub fn selected_channel(&self) -> Option<&Channel> {
        self.selected_group().and_then(|group| {
            self.channel_cursor
                .selected()
                .and_then(|index| group.channel.get(index))
        })
    }

    /// 当前分组的频道，按页面行顺序。
    #[must_use]
    pub fn channels(&self) -> &[Channel] {
        self.selected_group()
            .map_or(&[], |group| group.channel.as_slice())
    }

    /// 当前频道的节目单（直播页 `epgData` 列）；由宿主按 EPG 刷新。
    pub fn set_programs(&mut self, programs: Vec<ProgramPreview>) {
        self.programs = programs;
    }

    #[must_use]
    pub fn programs(&self) -> &[ProgramPreview] {
        &self.programs
    }

    /// 多源配置的当前源（名称、序号、总数）；单源不调用。
    pub fn set_source(&mut self, name: &str, index: usize, total: usize) {
        if total > 1 {
            self.source = Some((name.to_owned(), index, total));
        }
    }

    /// 放下载完成的台标；越界或换组后的旧结果返回 `false`。
    pub fn set_cover(&mut self, index: usize, cover: rune::Image) -> bool {
        let Some(slot) = self.covers.get_mut(index) else {
            return false;
        };
        *slot = Some(cover);
        true
    }

    fn reset_covers(&mut self) {
        self.covers = vec![None; self.channels().len()];
    }

    /// 左右切分组；新分组的频道焦点回到第一个。
    pub fn move_group(&mut self, forward: bool) -> bool {
        let moved = if forward {
            self.group_cursor.move_next()
        } else {
            self.group_cursor.move_prev()
        };
        if moved {
            self.channel_cursor =
                ListCursor::new(self.selected_group().map_or(0, |group| group.channel.len()));
            self.reset_covers();
        }
        moved
    }

    /// 点击分组标题：切到下一组；只有一组时返回 `false`。
    pub fn move_group_forward(&mut self) -> bool {
        if self.groups.len() < 2 {
            return false;
        }
        if !self.group_cursor.move_next() {
            self.group_cursor.select(0);
        }
        self.channel_cursor =
            ListCursor::new(self.selected_group().map_or(0, |group| group.channel.len()));
        self.reset_covers();
        true
    }

    /// 分组侧栏：直接选中第 `position` 个可见分组；频道焦点回到第一个。
    pub fn select_group(&mut self, position: usize) -> bool {
        if !self.group_cursor.select(position) {
            return false;
        }
        self.channel_cursor =
            ListCursor::new(self.selected_group().map_or(0, |group| group.channel.len()));
        self.reset_covers();
        true
    }

    /// 点击频道选中；越界返回 `false`。
    pub fn select_channel(&mut self, index: usize) -> bool {
        self.channel_cursor.select(index)
    }

    pub fn move_channel(&mut self, forward: bool) -> bool {
        if forward {
            self.channel_cursor.move_next()
        } else {
            self.channel_cursor.move_prev()
        }
    }

    /// 播放页切台：组内移动；到边界时 `across` 跨到相邻非空分组，
    /// 否则在当前分组内环绕；只有一组且要求跨组时不动。
    pub fn step_channel(&mut self, forward: bool, across: bool) -> bool {
        let size = self.selected_group().map_or(0, |group| group.channel.len());
        if size == 0 {
            return false;
        }
        let position = self.channel_cursor.index();
        let boundary = if forward {
            position + 1 >= size
        } else {
            position == 0
        };
        if !boundary {
            return if forward {
                self.channel_cursor.move_next()
            } else {
                self.channel_cursor.move_prev()
            };
        }
        if !across {
            let target = if forward { 0 } else { size - 1 };
            return self.channel_cursor.select(target);
        }
        let count = self.groups.len();
        if count <= 1 {
            return false;
        }
        let start = self.group_cursor.index();
        for step in 1..=count {
            let index = if forward {
                (start + step) % count
            } else {
                (start + count - step % count) % count
            };
            let Some(group) = self.live.groups.get(self.groups[index]) else {
                continue;
            };
            if group.channel.is_empty() {
                continue;
            }
            self.group_cursor.select(index);
            self.channel_cursor = ListCursor::new(group.channel.len());
            if !forward {
                self.channel_cursor.select(group.channel.len() - 1);
            }
            self.reset_covers();
            return true;
        }
        false
    }

    /// 收藏的频道名；列表里用 ★ 前缀标记。
    pub fn set_favorites(&mut self, names: impl IntoIterator<Item = String>) {
        self.favorites = names.into_iter().collect();
    }

    /// 频道名 → 当前节目名；由 app 在拿到 EPG 后刷新。
    pub fn set_now(&mut self, now: std::collections::BTreeMap<String, String>) {
        self.now = now;
    }

    #[must_use]
    pub fn now_label(&self, channel: &str) -> Option<&str> {
        self.now.get(channel).map(String::as_str)
    }

    #[must_use]
    pub fn selected_channel_name(&self) -> Option<String> {
        self.selected_channel().map(|channel| channel.name.clone())
    }

    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let title = pholix_ui::t!("live.title").to_owned();
        let Some(group) = self.selected_group() else {
            return pholix_ui::tab_page(
                &title,
                theme,
                pholix_ui::empty_state(
                    pholix_ui::EmptyState {
                        key: "live-empty",
                        icon: "▷",
                        title: pholix_ui::t!("live.empty_title"),
                        description: pholix_ui::t!("live.empty_desc"),
                        hint: pholix_ui::t!("live.empty_hint"),
                        danger: false,
                    },
                    Vec::new(),
                    theme,
                ),
            );
        };
        let (position, total) = self.group_position();
        let label = if total > 1 {
            pholix_ui::tf!(
                "live.group_position",
                ("position", &position),
                ("total", &total),
                ("name", &group.name)
            )
        } else {
            group.name.clone()
        };
        let mut body = col().w_full().max_w(920.0).gap(16.0);
        // 顶部工具条：直播源 + 当前分组（胶囊，触屏直接点）。
        let mut bar = row().w_full().gap(8.0).items_center().key("live-bar");
        if let Some((name, index, total)) = &self.source {
            bar = bar.child(pholix_ui::tap_chip(
                &pholix_ui::tf!(
                    "live.source",
                    ("index", &(index + 1)),
                    ("total", total),
                    ("name", name)
                ),
                false,
                "live-source".to_owned(),
                theme,
                pholix_ui::Tap::LiveSource,
            ));
        }
        // 宽屏左侧已有分组列，顶部再放当前分组胶囊就是重复信息；窄屏没有分组列，胶囊是唯一入口。
        if pholix_ui::responsive::current().uses_bottom_nav() {
            bar = bar.child(pholix_ui::tap_chip(
                &label,
                true,
                "live-group".to_owned(),
                theme,
                pholix_ui::Tap::LiveGroup,
            ));
        }
        body = body.child(bar);
        let mut channels = col().w_full().gap(4.0);
        for (index, channel) in group.channel.iter().enumerate() {
            let number = if channel.number.is_empty() {
                format!("{:02}", index + 1)
            } else {
                channel.number.clone()
            };
            let mut label = if channel.name.is_empty() {
                number.clone()
            } else {
                format!("{number}  {}", channel.name)
            };
            if self.favorites.contains(&channel.name) {
                label.insert(0, '★');
            }
            if let Some(program) = self.now.get(&channel.name) {
                label.push_str("  ·  ");
                label.push_str(program);
            }
            channels = channels.child(pholix_ui::tap_row_with_icon(
                &label,
                self.covers.get(index).and_then(Option::as_ref),
                Some(index) == self.channel_cursor.selected(),
                format!("channel-{index}"),
                theme,
                pholix_ui::Tap::Live(index),
            ));
        }
        if pholix_ui::responsive::current().uses_bottom_nav() {
            body = body.child(channels);
        } else {
            // 左侧分组列 + 中间频道列 + 右侧节目单列。
            let mut groups = col().w(200.0).gap(4.0);
            for (position, index) in self.groups.iter().enumerate() {
                let Some(group) = self.live.groups.get(*index) else {
                    continue;
                };
                let selected = self.group_cursor.selected() == Some(position);
                groups = groups.child(
                    el().key(format!("live-group-{position}"))
                        .w_full()
                        .h(44.0)
                        .px(12.0)
                        .radius(pholix_ui::tv::RADIUS_ITEM)
                        .continuous_corners()
                        .fill(if selected {
                            pal.fill_focus
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .hover(pal.fill_hover)
                        .press(pal.fill_active)
                        .border(
                            pholix_ui::tv::Palette::focus_width(selected),
                            pal.stroke_focus,
                        )
                        .items_center()
                        .child(
                            text(group.name.clone())
                                .font(pholix_ui::tv::body_style())
                                .color(pal.ink)
                                .max_lines(1),
                        )
                        .on_press(theme.press(pholix_ui::Tap::LiveGroupAt(position))),
                );
            }
            let mut programs = col().w(280.0).gap(4.0);
            if self.programs.is_empty() {
                programs = programs.child(
                    text(pholix_ui::t!("live.program_empty"))
                        .key("live-programs-empty")
                        .w_full()
                        .wrap()
                        .font(pholix_ui::tv::label_style())
                        .color(pal.ink_muted),
                );
            }
            for (index, program) in self.programs.iter().enumerate() {
                programs = programs.child(
                    col()
                        .key(format!("live-program-{index}"))
                        .w_full()
                        .h(56.0)
                        .px(12.0)
                        .py(8.0)
                        .gap(2.0)
                        .radius(pholix_ui::tv::RADIUS_ITEM)
                        .continuous_corners()
                        .fill(if program.live {
                            pal.fill_focus
                        } else {
                            pal.fill_normal
                        })
                        .border(
                            pholix_ui::tv::Palette::focus_width(program.live),
                            pal.stroke_focus,
                        )
                        .child(
                            text(program.time.clone())
                                .font(pholix_ui::tv::label_style())
                                .color(pal.ink_muted)
                                .max_lines(1),
                        )
                        .child(
                            text(program.title.clone())
                                .font(pholix_ui::tv::body_style())
                                .color(pal.ink)
                                .max_lines(1),
                        ),
                );
            }
            body = body.child(
                row()
                    .w_full()
                    .gap(24.0)
                    .items_start()
                    .child(
                        col()
                            .w(200.0)
                            .gap(8.0)
                            .child(pholix_ui::section_header(
                                "live-groups-title",
                                pholix_ui::t!("live.groups"),
                                None,
                                theme,
                            ))
                            .child(groups),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(8.0)
                            .child(pholix_ui::section_header(
                                "live-channels-title",
                                pholix_ui::t!("live.channels"),
                                None,
                                theme,
                            ))
                            .child(channels),
                    )
                    .child(
                        col()
                            .w(280.0)
                            .gap(8.0)
                            .child(pholix_ui::section_header(
                                "live-programs-title",
                                pholix_ui::t!("live.programs"),
                                None,
                                theme,
                            ))
                            .child(programs),
                    ),
            );
        }
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("live.help"))
                    .key("live-help")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_faint),
            );
        }
        pholix_ui::tab_page(&title, theme, body)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;
    use pholix_live::model::Group;

    fn live() -> Live {
        Live {
            groups: vec![
                Group {
                    name: "央视".to_owned(),
                    channel: vec![
                        Channel {
                            name: "CCTV1".to_owned(),
                            ..Channel::default()
                        },
                        Channel {
                            name: "CCTV2".to_owned(),
                            ..Channel::default()
                        },
                    ],
                    pass: String::new(),
                },
                Group {
                    name: "隐藏".to_owned(),
                    pass: "x".to_owned(),
                    channel: vec![Channel::default()],
                },
                Group {
                    name: "卫视".to_owned(),
                    channel: vec![Channel {
                        name: "湖南".to_owned(),
                        ..Channel::default()
                    }],
                    pass: String::new(),
                },
            ],
            ..Live::default()
        }
    }

    #[test]
    fn step_channel_crosses_groups_or_wraps_within_the_group() {
        let mut state = LiveState::new(live());
        assert!(state.move_channel(true));
        assert_eq!(state.selected_channel_name().as_deref(), Some("CCTV2"));
        assert!(state.step_channel(true, false), "不跨组时组内环绕");
        assert_eq!(state.selected_channel_name().as_deref(), Some("CCTV1"));
        assert!(state.step_channel(false, false));
        assert_eq!(state.selected_channel_name().as_deref(), Some("CCTV2"));
        assert!(state.step_channel(true, true), "跨组跳过隐藏分组");
        assert_eq!(state.selected_channel_name().as_deref(), Some("湖南"));
        assert!(state.step_channel(true, true), "最后一组跨回第一组");
        assert_eq!(state.selected_channel_name().as_deref(), Some("CCTV1"));
        assert!(
            state.step_channel(false, true),
            "向前跨组选上一组最后一个频道"
        );
        assert_eq!(state.selected_channel_name().as_deref(), Some("湖南"));
    }

    #[test]
    fn favorites_mark_channels_by_name() {
        let mut state = LiveState::new(live());
        state.set_favorites(["CCTV1".to_owned()]);
        assert_eq!(state.selected_channel_name().as_deref(), Some("CCTV1"));
        let mut rt = rune::Runtime::new(
            state,
            |state: &LiveState, _cx: &mut rune::Cx<LiveState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("channel-0").is_some());
    }

    #[test]
    fn multiple_sources_get_a_switch_row() {
        let mut state = LiveState::new(live());
        state.set_source("备用源", 1, 3);
        let mut rt = rune::Runtime::new(
            state,
            |state: &LiveState, _cx: &mut rune::Cx<LiveState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("live-source").is_some());
    }

    #[test]
    fn channel_logos_render_and_stale_group_updates_are_ignored() {
        use std::sync::Arc;
        const PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15,
            0, 1, 5, 1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        let logo = rune::ImageCache::new(Arc::new(|| {})).load(PNG);
        let mut state = LiveState::new(live());
        assert!(!state.set_cover(2, logo.clone()), "本组只有两个频道");
        assert!(state.set_cover(0, logo));
        assert!(state.move_group(true));
        assert!(state.set_cover(0, rune::ImageCache::new(Arc::new(|| {})).load(PNG)));
        assert!(
            !state.set_cover(1, rune::ImageCache::new(Arc::new(|| {})).load(PNG)),
            "换组后旧下标越界"
        );
        let mut rt = rune::Runtime::new(
            state,
            |state: &LiveState, _cx: &mut rune::Cx<LiveState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("channel-0-cover").is_some());
    }

    #[test]
    fn hidden_groups_are_not_listed() {
        let state = LiveState::new(live());
        assert_eq!(state.groups.len(), 2);
        assert_eq!(state.selected_group().unwrap().name, "央视");
    }

    #[test]
    fn navigation_switches_group_and_resets_the_channel() {
        let mut state = LiveState::new(live());
        assert!(state.move_channel(true));
        assert_eq!(state.selected_channel().unwrap().name, "CCTV2");
        assert!(state.move_group(true));
        assert_eq!(state.selected_group().unwrap().name, "卫视");
        assert_eq!(state.selected_channel().unwrap().name, "湖南");
        assert!(!state.move_group(true));
    }

    #[test]
    fn tapping_the_group_title_wraps_to_the_first_group() {
        let mut state = LiveState::new(live());
        assert_eq!(state.group_position(), (1, 2));
        assert!(state.move_group_forward());
        assert_eq!(state.group_position(), (2, 2));
        assert_eq!(state.selected_group().unwrap().name, "卫视");
        assert!(state.move_group_forward(), "最后一组再点回到第一组");
        assert_eq!(state.group_position(), (1, 2));
        assert_eq!(state.selected_channel_name().as_deref(), Some("CCTV1"));
    }

    #[test]
    fn selecting_a_group_from_the_sidebar_resets_the_channel() {
        let mut state = LiveState::new(live());
        assert!(state.move_channel(true));
        assert!(state.select_group(1));
        assert_eq!(state.selected_group().unwrap().name, "卫视");
        assert_eq!(state.selected_channel_name().as_deref(), Some("湖南"));
        assert!(!state.select_group(9), "越界分组不变");
        assert_eq!(state.selected_group().unwrap().name, "卫视");
    }

    #[test]
    fn programs_column_renders_the_selected_channel_schedule() {
        let mut state = LiveState::new(live());
        state.set_programs(vec![
            ProgramPreview {
                time: "19:00–20:00".to_owned(),
                title: "新闻联播".to_owned(),
                live: true,
            },
            ProgramPreview {
                time: "20:00–21:00".to_owned(),
                title: "电视剧".to_owned(),
                live: false,
            },
        ]);
        assert_eq!(state.programs().len(), 2);
        let mut rt = rune::Runtime::new(
            state,
            |state: &LiveState, _cx: &mut rune::Cx<LiveState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("live-programs-title").is_some());
        assert!(rt.find("live-program-0").is_some());
        assert!(rt.find("live-program-1").is_some());
        assert!(rt.find("live-programs-empty").is_none());
    }

    #[test]
    fn sidebar_click_queues_a_group_tap() {
        fn view(
            state: &(LiveState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(LiveState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let state = (LiveState::new(live()), pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("live-group-1");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::LiveGroupAt(1)]);
    }

    #[test]
    fn wide_view_shows_the_group_sidebar() {
        let state = LiveState::new(live());
        let mut rt = rune::Runtime::new(
            state,
            |state: &LiveState, _cx: &mut rune::Cx<LiveState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("live-groups-title").is_some());
        assert!(rt.find("live-group-0").is_some());
        assert!(rt.find("live-group-1").is_some());
        assert!(
            rt.find("live-group").is_none(),
            "宽屏左侧已有分组列，顶部不再重复当前分组胶囊"
        );
    }

    #[test]
    fn group_title_click_queues_a_group_tap() {
        fn view(
            state: &(LiveState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(LiveState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let state = (LiveState::new(live()), pholix_ui::Taps::new());
        // 分组胶囊只在窄屏（无左侧分组列）渲染。
        let mut rt = rune::Runtime::new(state, view, (390.0, 844.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("live-group");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::LiveGroup]);
    }

    #[test]
    fn empty_state_renders_a_hint() {
        let state = LiveState::new(Live::default());
        let mut rt = rune::Runtime::new(
            state,
            |state: &LiveState, _cx: &mut rune::Cx<LiveState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("live-empty").is_some());
    }
}
