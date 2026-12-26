//! `detail` 页面：线路与剧集列表。

use pholix_core::model::{Episode, Flag, Vod};
use pholix_ui::ListCursor;
use rune::tok::type_;
use rune::{Color, El, SurfaceFit, col, el, row, text};

/// 详情状态；线路来自 `pholix_core::detail::flags`。
#[derive(Debug, Default)]
pub struct DetailState {
    vod: Vod,
    flags: Vec<Flag>,
    flag_cursor: ListCursor,
    episode_cursor: ListCursor,
    favorite: bool,
    cover: Option<rune::Image>,
    /// TV `VideoActivity` 的「详情」按钮：展开/收起完整简介。
    plot_expanded: bool,
}

impl DetailState {
    /// 标记是否已收藏；详情页只显示状态，开关由 app 处理。
    pub fn set_favorite(&mut self, favorite: bool) {
        self.favorite = favorite;
    }

    #[must_use]
    pub fn new(vod: Vod) -> Self {
        let flags = pholix_core::detail::flags(&vod);
        let flag_cursor = ListCursor::new(flags.len());
        let episode_cursor = ListCursor::new(flags.first().map_or(0, |flag| flag.episodes.len()));
        Self {
            vod,
            flags,
            flag_cursor,
            episode_cursor,
            favorite: false,
            cover: None,
            plot_expanded: false,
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

    /// 反转每条线路的剧集顺序（TV `History.revSort`）；当前选中项镜像到新下标。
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

    /// 点击线路；剧集焦点回到第一集。
    pub fn select_flag(&mut self, index: usize) -> bool {
        if !self.flag_cursor.select(index) {
            return false;
        }
        self.episode_cursor =
            ListCursor::new(self.selected_flag().map_or(0, |flag| flag.episodes.len()));
        true
    }

    /// 点击剧集；线路不变。
    pub fn select_episode(&mut self, index: usize) -> bool {
        self.episode_cursor.select(index)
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

    /// 上下换集；当前线路没有剧集时不移动。
    pub fn move_episode(&mut self, forward: bool) -> bool {
        if forward {
            self.episode_cursor.move_next()
        } else {
            self.episode_cursor.move_prev()
        }
    }

    /// 播放页的线路/选集浮层；复用详情页的行与点击动作。
    #[must_use]
    pub fn picker_view(&self, kind: PickerKind, theme: &pholix_ui::Theme) -> El {
        let dark = theme.is_dark();
        let t = rune::tok::theme(dark);
        let title = match kind {
            PickerKind::Flag => pholix_ui::t!("detail.picker_flag"),
            PickerKind::Episode => pholix_ui::t!("detail.picker_episode"),
        };
        let mut body = col().key("picker").w_full().gap(8.0);
        match kind {
            PickerKind::Flag => {
                for (index, flag) in self.flags.iter().enumerate() {
                    body = body.child(pholix_ui::tap_row(
                        flag.show_or_flag(),
                        Some(index) == self.flag_cursor.selected(),
                        format!("flag-{index}"),
                        theme,
                        pholix_ui::Tap::Flag(index),
                    ));
                }
            }
            PickerKind::Episode => match self.selected_flag() {
                Some(flag) if !flag.episodes.is_empty() => {
                    for (index, episode) in flag.episodes.iter().enumerate() {
                        body = body.child(pholix_ui::tap_row(
                            &episode.name,
                            Some(index) == self.episode_cursor.selected(),
                            format!("episode-{index}"),
                            theme,
                            pholix_ui::Tap::Episode(index),
                        ));
                    }
                }
                _ => {
                    body = body.child(
                        text(pholix_ui::t!("detail.picker_empty"))
                            .key("picker-empty")
                            .font(type_::BODY)
                            .color(t.text_secondary),
                    );
                }
            },
        }
        body = body.child(
            text(pholix_ui::t!("detail.picker_help"))
                .key("picker-help")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
        pholix_ui::page(title, theme, body)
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
        let mut info = col().gap(8.0).child(
            text(title)
                .key("page-title")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::title_style())
                .color(pal.ink),
        );
        // TV VideoActivity 的动作行：收藏/详情都是与选集同款的可聚焦标签。
        let favorite_label = if self.favorite {
            pholix_ui::t!("detail.favorite_on")
        } else {
            pholix_ui::t!("detail.favorite_off")
        };
        let mut actions = row().w_full().gap(8.0).child(
            el().key("detail-favorite")
                .h(36.0)
                .px(14.0)
                .radius(pholix_ui::tv::RADIUS_SHEET)
                .fill(pal.fill_normal)
                .border(1.0, pal.stroke_soft)
                .center()
                .role("button")
                .label(favorite_label)
                .child(
                    text(favorite_label)
                        .font(pholix_ui::tv::label_style())
                        .color(pal.ink),
                )
                .on_press(theme.press(pholix_ui::Tap::DetailFavorite)),
        );
        if !self.vod.vod_content.trim().is_empty() {
            actions = actions.child(
                el().key("detail-plot-toggle")
                    .h(36.0)
                    .px(14.0)
                    .radius(pholix_ui::tv::RADIUS_SHEET)
                    .fill(pal.fill_normal)
                    .border(1.0, pal.stroke_soft)
                    .center()
                    .child(
                        text(if self.plot_expanded {
                            pholix_ui::t!("detail.plot_collapse")
                        } else {
                            pholix_ui::t!("detail.plot_expand")
                        })
                        .font(pholix_ui::tv::label_style())
                        .color(pal.ink),
                    )
                    .on_press(theme.press(pholix_ui::Tap::DetailPlotToggle)),
            );
        }
        info = info.child(actions);
        if !self.vod.vod_remarks.is_empty() {
            info = info.child(
                text(self.vod.vod_remarks.clone())
                    .key("detail-remark")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::body_style())
                    .color(pal.ink_muted),
            );
        }
        if !meta.is_empty() {
            info = info.child(
                text(meta)
                    .key("detail-meta")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::body_style())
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
                    .font(pholix_ui::tv::body_style())
                    .color(pal.ink_muted),
            );
        }
        let plot = if self.plot_expanded {
            self.vod
                .vod_content
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            collapse_plot(&self.vod.vod_content, 160)
        };
        if !plot.is_empty() {
            info = info.child(
                text(plot)
                    .key("detail-plot")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            );
        }
        // TV `activity_video.xml`：左上 16:9 预览（点击播放当前选中剧集）。
        let compact = pholix_ui::responsive::current().uses_bottom_nav();
        let stage_width = if compact {
            rune::memo::window_size().map_or(358.0, |(width, _)| {
                (width - 2.0 * pholix_ui::tv::PAGE_PAD_COMPACT).max(160.0)
            })
        } else {
            400.0
        };
        let stage_height = stage_width * 9.0 / 16.0;
        let playable = self
            .selected_flag()
            .is_some_and(|flag| !flag.episodes.is_empty());
        let mut preview = el()
            .key("detail-preview")
            .w(stage_width)
            .h(stage_height)
            .radius(pholix_ui::tv::RADIUS_CARD)
            .fill(pal.fill_normal)
            .role("button")
            .label(pholix_ui::t!("detail.play"));
        if playable {
            preview = preview.on_press(theme.press(pholix_ui::Tap::Episode(
                self.episode_cursor.selected().unwrap_or(0),
            )));
        }
        if let Some(cover) = self.cover.as_ref() {
            preview = preview.child(
                el().key("detail-cover")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(pholix_ui::tv::RADIUS_CARD)
                    .pixels_fit(cover.pixels(), SurfaceFit::Fill),
            );
        }
        if playable {
            preview = preview.child(
                el().absolute(0.0, 0.0).w_full().h_full().center().child(
                    text("▶".to_owned())
                        .key("detail-play")
                        .font(rune::TextStyle::new(44.0, 700.0))
                        .color(Color::WHITE.alpha(0.92)),
                ),
            );
        }
        let header = if compact {
            col().w_full().gap(12.0).child(preview).child(info.w_full())
        } else {
            row()
                .w_full()
                .gap(24.0)
                .items_start()
                .child(preview)
                .child(info.grow(1.0).min_w(0.0))
        };
        let mut body = col().w_full().gap(16.0).child(header);
        let flag_chips = self
            .flags
            .iter()
            .enumerate()
            .map(|(index, flag)| {
                pholix_ui::tap_chip(
                    flag.show_or_flag(),
                    Some(index) == self.flag_cursor.selected(),
                    format!("flag-{index}"),
                    theme,
                    pholix_ui::Tap::Flag(index),
                )
            })
            .collect();
        body = body.child(pholix_ui::grid_of(flag_chips, 4, 8.0));
        body = body.child(
            text(pholix_ui::t!("detail.episodes"))
                .key("episode-title")
                .font(pholix_ui::tv::section_style())
                .color(pal.ink),
        );
        if let Some(flag) = self.selected_flag() {
            if flag.episodes.is_empty() {
                body = body.child(
                    text(pholix_ui::t!("detail.picker_empty"))
                        .key("episode-empty")
                        .font(pholix_ui::tv::body_style())
                        .color(pal.ink_muted),
                );
            }
            let episode_chips = flag
                .episodes
                .iter()
                .enumerate()
                .map(|(index, episode)| {
                    pholix_ui::tap_chip(
                        &episode.name,
                        Some(index) == self.episode_cursor.selected(),
                        format!("episode-{index}"),
                        theme,
                        pholix_ui::Tap::Episode(index),
                    )
                })
                .collect();
            body = body.child(pholix_ui::grid_of(episode_chips, 5, 8.0));
        }
        pholix_ui::page_bare(theme, body)
    }
}

/// 播放页弹出的选择器：线路或剧集。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Flag,
    Episode,
}

/// 简介压成一行并限长：长简介会把剧集挤出首屏，尽量一屏看到线路。
fn collapse_plot(content: &str, max_chars: usize) -> String {
    let joined = content.split_whitespace().collect::<Vec<_>>().join(" ");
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
        assert!(rt.find("flag-1").is_some());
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
        assert!(rt.find("flag-0").is_some());
        assert!(rt.find("episode-1").is_some());
    }
}
