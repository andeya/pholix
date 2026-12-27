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
    /// 「详情」按钮：展开/收起完整简介。
    plot_expanded: bool,
    /// 上次观看的剧集与进度；有值时主按钮改为「继续播放」。
    resume: Option<ResumePoint>,
}

/// 续播定位：剧集展示名 + 毫秒进度。
#[derive(Debug, Clone, PartialEq, Eq)]
struct ResumePoint {
    episode: String,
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
            resume: None,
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
        self.resume = Some(ResumePoint {
            episode: self.flags[flag_index].episodes[episode_index].name.clone(),
            position_ms,
        });
        true
    }

    /// 续播进度（毫秒）；未定位到历史时为 `None`。
    #[must_use]
    pub fn resume_position_ms(&self) -> Option<i64> {
        self.resume.as_ref().map(|resume| resume.position_ms)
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
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("detail.picker_help"))
                    .key("picker-help")
                    .font(type_::LABEL)
                    .color(t.text_secondary),
            );
        }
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
        let playable = self
            .selected_flag()
            .is_some_and(|flag| !flag.episodes.is_empty());
        // 动作行：一个实心主 CTA（播放当前剧集）+ 次要动作（收藏/简介）。
        let favorite_label = if self.favorite {
            pholix_ui::t!("detail.favorite_on")
        } else {
            pholix_ui::t!("detail.favorite_off")
        };
        let play_label = if self.resume.is_some() {
            pholix_ui::t!("detail.resume")
        } else {
            pholix_ui::t!("detail.play_now")
        };
        let mut actions = row().w_full().gap(8.0);
        if playable {
            actions = actions.child(pholix_ui::tap_button_primary(
                play_label,
                "detail-play-action".to_owned(),
                theme,
                pholix_ui::Tap::Episode(self.episode_cursor.selected().unwrap_or(0)),
            ));
        }
        actions = actions.child(
            el().key("detail-favorite")
                .h(40.0)
                .px(14.0)
                .radius(pholix_ui::tv::RADIUS_SHEET)
                .fill(pal.fill_normal)
                .hover(pal.fill_hover)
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
        info = info.child(actions);
        if let Some(resume) = &self.resume {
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
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            );
        }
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
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            );
            // 简介开关是次级文字操作，跟在简介下方；不与「播放/收藏」挤在同一排主操作里。
            info = info.child(
                el().key("detail-plot-toggle")
                    .h(28.0)
                    .px(4.0)
                    .radius(8.0)
                    .role("button")
                    .child(
                        text(if self.plot_expanded {
                            pholix_ui::t!("detail.plot_collapse")
                        } else {
                            pholix_ui::t!("detail.plot_expand")
                        })
                        .font(pholix_ui::tv::label_style())
                        .color(pal.ink_muted),
                    )
                    .on_press(theme.press(pholix_ui::Tap::DetailPlotToggle)),
            );
        }
        // 左上 16:9 预览（点击播放当前选中剧集）。
        let compact = pholix_ui::responsive::current().uses_bottom_nav();
        let stage_width = if compact {
            rune::memo::window_size().map_or(358.0, |(width, _)| {
                (width - 2.0 * pholix_ui::tv::PAGE_PAD_COMPACT).max(160.0)
            })
        } else {
            400.0
        };
        let stage_height = stage_width * 9.0 / 16.0;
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
                    .pixels_fit(cover.pixels(), SurfaceFit::Fit),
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
        // 剧集是主信息；只有一条线路时完全不出现线路行，多条线路按次级信息放在剧集之后。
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
            let episode_chips: Vec<El> = flag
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
            // 剧集标签按内容宽度换行：手机不挤压长剧名，电视也不会留下大片空白列。
            body = body.child(row().w_full().flex_wrap().gap(8.0).children(episode_chips));
        }
        if self.flags.len() > 1 {
            let flag_chips: Vec<El> = self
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
            body = body.child(
                text(pholix_ui::t!("detail.lines"))
                    .key("flag-title")
                    .font(pholix_ui::tv::section_style())
                    .color(pal.ink),
            );
            body = body.child(
                row()
                    .key("detail-flags")
                    .w_full()
                    .flex_wrap()
                    .gap(8.0)
                    .children(flag_chips),
            );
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
        assert!(rt.find("flag-title").is_some(), "多线路时线路组有标题");
        assert!(rt.find("episode-1").is_some());
        let (_, episode_y) = rt.find("episode-1").unwrap();
        let (_, flag_y) = rt.find("flag-0").unwrap();
        assert!(
            episode_y < flag_y,
            "剧集是主信息，多条线路放在剧集之后（episode y={episode_y}, flag y={flag_y}）"
        );
    }

    #[test]
    fn single_line_detail_hides_the_line_row() {
        fn view(
            state: &(DetailState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(DetailState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let state = (
            DetailState::new(Vod {
                vod_name: "单线剧".to_owned(),
                vod_play_from: "线路A".to_owned(),
                vod_play_url: "第1集$https://a/1#第2集$https://a/2".to_owned(),
                ..Vod::default()
            }),
            pholix_ui::Taps::new(),
        );
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("episode-0").is_some());
        assert!(rt.find("flag-0").is_none(), "只有一条线路时不出现线路行");
        assert!(rt.find("flag-title").is_none());
        assert!(rt.find("detail-flags").is_none());
    }
}
