//! 收藏/历史与节目单页面的状态机与渲染。
//!
//! 数据来源统一走 `pholix_store`；页面之间不互相持有引用。

use super::*;

/// 观看进度 0..1；没有总时长或还没开始看时为 0（不画进度条）。
pub(crate) fn history_progress(record: &pholix_store::model::HistoryRecord) -> f32 {
    if record.duration <= 0 || record.position <= 0 {
        return 0.0;
    }
    (record.position as f32 / record.duration as f32).clamp(0.0, 1.0)
}

/// 续播卡片副标题：剧集名 + 剩余时长；都缺失时退回已看时长。
pub(crate) fn history_subtitle(record: &pholix_store::model::HistoryRecord) -> String {
    let episode = record
        .episode_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let remaining = (record.duration > 0 && record.position > 0).then(|| {
        let minutes = (record.duration - record.position).max(0) / 60_000;
        if minutes <= 0 {
            pholix_ui::t!("history.remaining_less").to_owned()
        } else {
            pholix_ui::tf!("history.remaining", ("minutes", &minutes.to_string()))
        }
    });
    let parts: Vec<&str> = episode.into_iter().chain(remaining.as_deref()).collect();
    if parts.is_empty() {
        format_seconds(record.position / 1000)
    } else {
        parts.join(" · ")
    }
}

impl HistoryState {
    pub(crate) fn new(records: Vec<pholix_store::model::HistoryRecord>) -> Self {
        let cursor = pholix_ui::ListCursor::new(records.len());
        let covers = vec![None; records.len()];
        Self {
            records,
            covers,
            cursor,
            delete_pending: None,
            undo: None,
        }
    }

    pub(crate) fn set_cover(&mut self, index: usize, cover: rune::Image) -> bool {
        let Some(slot) = self.covers.get_mut(index) else {
            return false;
        };
        *slot = Some(cover);
        true
    }

    pub(crate) fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub(crate) fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    pub(crate) fn selected(&self) -> Option<&pholix_store::model::HistoryRecord> {
        self.cursor
            .selected()
            .and_then(|index| self.records.get(index))
    }

    pub(crate) fn selection_key(&self) -> Option<String> {
        self.cursor
            .selected()
            .map(|index| format!("history-{index}"))
    }

    /// 删除第 `index` 条并返回被删记录与原下标；光标落在原位（末项则退到最后一项）。
    pub(crate) fn remove_at(
        &mut self,
        index: usize,
    ) -> Option<(pholix_store::model::HistoryRecord, usize)> {
        if index >= self.records.len() {
            return None;
        }
        let record = self.records.remove(index);
        if index < self.covers.len() {
            self.covers.remove(index);
        }
        self.cursor.reset(self.records.len());
        if !self.records.is_empty() {
            let _ = self.cursor.select(index.min(self.records.len() - 1));
        }
        self.delete_pending = None;
        Some((record, index))
    }

    /// 删除当前项并返回其 key（测试辅助）。
    #[cfg(test)]
    pub(crate) fn remove_selected(&mut self) -> Option<String> {
        let index = self.cursor.selected()?;
        self.remove_at(index).map(|(record, _)| record.key)
    }

    pub(crate) fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    /// 历史页：`sites` 用来把记录里的 `site_key` 解析成内容源标签。
    /// 历史以作品为粒度，不区分线路；同作品换线路/来源仍是同一条续播记录。
    pub(crate) fn view(&self, theme: &pholix_ui::Theme, sites: &[Site]) -> El {
        if self.records.is_empty() {
            let empty = pholix_ui::empty_state(
                pholix_ui::EmptyState {
                    key: "history-empty",
                    icon: "▶",
                    title: pholix_ui::t!("history.empty_title"),
                    description: pholix_ui::t!("history.empty_desc"),
                    hint: pholix_ui::t!("history.empty"),
                    danger: false,
                },
                Vec::new(),
                theme,
            );
            let body = if let Some(undo) = &self.undo {
                col()
                    .key("history-empty-wrap")
                    .w_full()
                    .gap(16.0)
                    .child(library_undo_bar(history_undo_message(undo), theme))
                    .child(empty)
            } else {
                empty
            };
            return pholix_ui::tab_page(pholix_ui::t!("history.title"), theme, body);
        }
        let pal = theme.tv();
        // 删除按钮放在海报墙上方：海报墙一长，底部按钮就滚出首屏、找不到。
        let delete = row()
            .w_full()
            .justify_end()
            .child(pholix_ui::tap_button_danger(
                if self.delete_pending.as_deref()
                    == self.selected().map(|record| record.key.as_str())
                {
                    pholix_ui::t!("settings.confirm_again")
                } else {
                    pholix_ui::t!("history.delete")
                },
                "history-delete".to_owned(),
                theme,
                pholix_ui::Tap::HistoryDelete,
            ));
        let mut body = col().key("history").gap(16.0);
        if let Some(undo) = &self.undo {
            body = body.child(library_undo_bar(history_undo_message(undo), theme));
        }
        body = body.child(delete);
        // 手机历史页一张卡占满内容宽；桌面用默认 300pt 横排。
        let card_width = pholix_ui::responsive::current().uses_bottom_nav().then(|| {
            rune::memo::window_size().map_or(358.0, |(width, _)| {
                (width - 2.0 * pholix_ui::tv::PAGE_PAD_COMPACT).max(160.0)
            })
        });
        let cards: Vec<El> = self
            .records
            .iter()
            .enumerate()
            .map(|(index, record)| {
                let name = record
                    .vod_name
                    .as_deref()
                    .unwrap_or(pholix_ui::t!("history.unknown"));
                let subtitle = history_subtitle(record);
                let site = record
                    .site_key
                    .as_deref()
                    .and_then(|key| sites.iter().find(|site| site.key == key))
                    .map(|site| site.name.as_str());
                pholix_ui::resume_card(
                    pholix_ui::ResumeCard {
                        title: name,
                        subtitle: &subtitle,
                        progress: history_progress(record),
                        cover: self.covers.get(index).and_then(Option::as_ref),
                        site,
                        width: card_width,
                        delete: Some(pholix_ui::CardAction {
                            tap: pholix_ui::Tap::HistoryDeleteAt(index),
                            label: pholix_ui::t!("library.delete_item"),
                        }),
                    },
                    self.cursor.selected() == Some(index),
                    format!("history-{index}"),
                    theme,
                    pholix_ui::Tap::History(index),
                )
            })
            .collect();
        body = body.child(row().w_full().flex_wrap().gap(16.0).children(cards));
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("history.help"))
                    .key("history-help")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_faint),
            );
        }
        pholix_ui::tab_page(pholix_ui::t!("history.title"), theme, body)
    }
}
impl FavoritesState {
    pub(crate) fn selection_key(&self) -> Option<String> {
        self.cursor
            .selected()
            .map(|index| format!("favorite-{index}"))
    }

    pub(crate) fn new(records: Vec<pholix_store::model::KeepRecord>) -> Self {
        let cursor = pholix_ui::ListCursor::new(records.len());
        let covers = vec![None; records.len()];
        Self {
            records,
            covers,
            cursor,
            delete_pending: None,
            undo: None,
        }
    }

    pub(crate) fn set_cover(&mut self, index: usize, cover: rune::Image) -> bool {
        let Some(slot) = self.covers.get_mut(index) else {
            return false;
        };
        *slot = Some(cover);
        true
    }

    pub(crate) fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub(crate) fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    pub(crate) fn selected(&self) -> Option<&pholix_store::model::KeepRecord> {
        self.cursor
            .selected()
            .and_then(|index| self.records.get(index))
    }

    /// 删除第 `index` 条并返回被删记录与原下标；光标落在原位（末项则退到最后一项）。
    pub(crate) fn remove_at(
        &mut self,
        index: usize,
    ) -> Option<(pholix_store::model::KeepRecord, usize)> {
        if index >= self.records.len() {
            return None;
        }
        let record = self.records.remove(index);
        if index < self.covers.len() {
            self.covers.remove(index);
        }
        self.cursor.reset(self.records.len());
        if !self.records.is_empty() {
            let _ = self.cursor.select(index.min(self.records.len() - 1));
        }
        self.delete_pending = None;
        Some((record, index))
    }

    pub(crate) fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    pub(crate) fn view(&self, theme: &pholix_ui::Theme) -> El {
        if self.records.is_empty() {
            let empty = pholix_ui::empty_state(
                pholix_ui::EmptyState {
                    key: "favorites-empty",
                    icon: "★",
                    title: pholix_ui::t!("favorites.empty_title"),
                    description: pholix_ui::t!("favorites.empty_desc"),
                    hint: pholix_ui::t!("favorites.empty"),
                    danger: false,
                },
                Vec::new(),
                theme,
            );
            let body = if let Some(undo) = &self.undo {
                col()
                    .key("favorites-empty-wrap")
                    .w_full()
                    .gap(16.0)
                    .child(library_undo_bar(favorite_undo_message(undo), theme))
                    .child(empty)
            } else {
                empty
            };
            return pholix_ui::tab_page(pholix_ui::t!("favorites.title"), theme, body);
        }
        let pal = theme.tv();
        // 删除按钮放在海报墙上方：收藏一多，底部按钮就滚出首屏、找不到。
        let delete = row()
            .w_full()
            .justify_end()
            .child(pholix_ui::tap_button_danger(
                if self.delete_pending.as_deref()
                    == self.selected().map(|record| record.key.as_str())
                {
                    pholix_ui::t!("settings.confirm_again")
                } else {
                    pholix_ui::t!("history.delete")
                },
                "favorites-delete".to_owned(),
                theme,
                pholix_ui::Tap::FavoriteDelete,
            ));
        let mut body = col().key("favorites").gap(16.0);
        if let Some(undo) = &self.undo {
            body = body.child(library_undo_bar(favorite_undo_message(undo), theme));
        }
        body = body.child(delete);
        let mut section = None;
        let mut section_cards = Vec::new();
        let columns = pholix_ui::responsive::current_columns();
        // 同一 kind 的收藏连续排列；换组时先把上一组落成海报墙，再写新分节标题。
        fn flush(cards: &mut Vec<El>, body: El, columns: usize) -> El {
            if cards.is_empty() {
                return body;
            }
            body.child(pholix_ui::poster_grid(std::mem::take(cards), columns))
        }
        for (index, record) in self.records.iter().enumerate() {
            if section != Some(record.kind) {
                body = flush(&mut section_cards, body, columns);
                section = Some(record.kind);
                body = body.child(favorites_section_label(
                    format!("favorites-section-{}", record.kind),
                    if record.kind == 1 {
                        pholix_ui::t!("live.title")
                    } else {
                        pholix_ui::t!("favorites.section_vod")
                    },
                    theme,
                ));
            }
            let name = record
                .vod_name
                .as_deref()
                .unwrap_or(pholix_ui::t!("history.unknown"));
            section_cards.push(pholix_ui::vod_card(
                pholix_ui::PosterCard {
                    title: name,
                    remark: None,
                    year: None,
                    site: record.site_name.as_deref(),
                    cover: self.covers.get(index).and_then(Option::as_ref),
                    delete: Some(pholix_ui::CardAction {
                        tap: pholix_ui::Tap::FavoriteDeleteAt(index),
                        label: pholix_ui::t!("library.delete_item"),
                    }),
                },
                self.cursor.selected() == Some(index),
                format!("favorite-{index}"),
                theme,
                pholix_ui::Tap::Favorite(index),
            ));
        }
        body = flush(&mut section_cards, body, columns);
        if pholix_ui::responsive::show_shortcuts() {
            body = body.child(
                text(pholix_ui::t!("favorites.help"))
                    .key("favorites-help")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_faint),
            );
        }
        pholix_ui::tab_page(pholix_ui::t!("favorites.title"), theme, body)
    }
}
/// 撤销条：左文右「撤销」按钮；删除后 6 秒内有效。
fn library_undo_bar(message: String, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    row()
        .key("library-undo")
        .w_full()
        .h(44.0)
        .px(14.0)
        .gap(12.0)
        .items_center()
        .radius(pholix_ui::tv::RADIUS_ITEM)
        .fill(pal.fill_normal)
        .child(
            text(message)
                .key("library-undo-text")
                .grow(1.0)
                .min_w(0.0)
                .font(pholix_ui::tv::body_style())
                .color(pal.ink)
                .max_lines(1),
        )
        .child(pholix_ui::tap_button(
            pholix_ui::t!("library.undo"),
            "library-undo-action".to_owned(),
            theme,
            pholix_ui::Tap::LibraryUndo,
        ))
}

fn history_undo_message(undo: &HistoryUndo) -> String {
    let title = undo
        .record
        .vod_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(pholix_ui::t!("history.unknown"));
    pholix_ui::tf!("library.undo_deleted", ("title", &title))
}

fn favorite_undo_message(undo: &FavoriteUndo) -> String {
    let title = undo
        .record
        .vod_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(pholix_ui::t!("history.unknown"));
    pholix_ui::tf!("library.undo_deleted", ("title", &title))
}

/// 收藏页的分组小标题：比页标题低一级，只做分类提示，不与「收藏」争层级。
fn favorites_section_label(key: String, title: &str, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    row().key(key).w_full().pt(4.0).child(
        text(title.to_owned())
            .font(rune::TextStyle::new(16.0, 600.0))
            .color(pal.ink_muted),
    )
}
/// 节目单行的时间状态：已结束弱化、正在播出强调、未开始常规。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EpgTone {
    Ended,
    Live,
    Upcoming,
}

/// 按当前时间给节目行分类；结束时刻算已结束，开始时刻算正在播出。
pub(crate) fn epg_tone(now_ms: i64, start_ms: i64, end_ms: i64) -> EpgTone {
    if now_ms >= end_ms {
        EpgTone::Ended
    } else if now_ms >= start_ms {
        EpgTone::Live
    } else {
        EpgTone::Upcoming
    }
}

/// 节目行的整体不透明度：已结束降低存在感，选中行保留可读性。
pub(crate) fn epg_row_opacity(tone: EpgTone, selected: bool) -> f32 {
    match tone {
        EpgTone::Ended if selected => 0.78,
        EpgTone::Ended => 0.52,
        _ => 1.0,
    }
}

impl EpgState {
    pub(crate) fn selection_key(&self) -> Option<String> {
        self.cursor.selected().map(|index| format!("epg-{index}"))
    }

    pub(crate) fn new(
        channel: pholix_live::model::Channel,
        catchup: Option<pholix_live::model::Catchup>,
        epg: Option<&pholix_live::epg::EpgChannel>,
        now_ms: i64,
    ) -> Self {
        let rows: Vec<EpgRow> = epg
            .map(|epg| {
                epg.programs
                    .iter()
                    .map(|program| EpgRow {
                        title: program.title.clone(),
                        start_ms: program.start_ms,
                        end_ms: program.end_ms,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let cursor = pholix_ui::ListCursor::new(rows.len());
        let mut state = Self {
            live_url: channel.urls.first().cloned().unwrap_or_default(),
            channel,
            catchup,
            rows,
            cursor,
            now_ms,
            pending: None,
        };
        if let Some(index) = state
            .rows
            .iter()
            .position(|row| row.start_ms <= now_ms && now_ms < row.end_ms)
        {
            let _ = state.cursor.select(index);
        }
        state
    }

    pub(crate) fn selected(&self) -> Option<&EpgRow> {
        self.cursor
            .selected()
            .and_then(|index| self.rows.get(index))
    }

    /// 频道级 EPG 到达后替换节目行；优先保留原选中节目，否则选中当前正在播的节目。
    pub(crate) fn apply_programs(&mut self, programs: Vec<pholix_live::epg::Program>) {
        self.now_ms = now_millis();
        let previous = self.selected().map(|row| (row.start_ms, row.title.clone()));
        self.rows = programs
            .into_iter()
            .map(|program| EpgRow {
                title: program.title,
                start_ms: program.start_ms,
                end_ms: program.end_ms,
            })
            .collect();
        self.cursor.reset(self.rows.len());
        let target = previous
            .and_then(|(start, title)| {
                self.rows
                    .iter()
                    .position(|row| row.start_ms == start && row.title == title)
            })
            .or_else(|| {
                self.rows
                    .iter()
                    .position(|row| row.start_ms <= self.now_ms && self.now_ms < row.end_ms)
            });
        if let Some(index) = target {
            let _ = self.cursor.select(index);
        }
    }

    pub(crate) fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub(crate) fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    pub(crate) fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    /// 已结束的节目需要时移模板；未配置时返回 `None`。
    pub(crate) fn catchup_url(&self, row: &EpgRow) -> Option<String> {
        let catchup = self.catchup.as_ref()?;
        if self.live_url.is_empty() {
            return None;
        }
        Some(catchup.format(&self.live_url, row.start_ms, row.end_ms))
    }

    pub(crate) fn view(&self, theme: &pholix_ui::Theme) -> El {
        let dark = theme.is_dark();
        let title = pholix_ui::tf!("epg.title", ("name", &self.channel.name));
        if self.rows.is_empty() {
            return pholix_ui::page(
                &title,
                theme,
                pholix_ui::empty_state(
                    pholix_ui::EmptyState {
                        key: "epg-empty",
                        icon: "▷",
                        title: pholix_ui::t!("epg.empty_title"),
                        description: pholix_ui::t!("epg.empty_desc"),
                        hint: pholix_ui::t!("app.epg_empty"),
                        danger: false,
                    },
                    Vec::new(),
                    theme,
                ),
            );
        }
        let mut body = col().key("epg").gap(6.0);
        let pal = theme.tv();
        for (index, program) in self.rows.iter().enumerate() {
            let tone = epg_tone(self.now_ms, program.start_ms, program.end_ms);
            let status = match tone {
                EpgTone::Upcoming => pholix_ui::t!("epg.not_started"),
                EpgTone::Ended if self.catchup.is_some() => pholix_ui::t!("epg.catchup"),
                EpgTone::Ended => pholix_ui::t!("epg.ended"),
                EpgTone::Live => pholix_ui::t!("epg.live"),
            };
            let time = format!(
                "{}–{}",
                pholix_live::epg::format_clock(program.start_ms),
                pholix_live::epg::format_clock(program.end_ms)
            );
            let selected = self.cursor.selected() == Some(index);
            let status_color = match tone {
                EpgTone::Live => pal.primary,
                EpgTone::Ended => pal.ink_faint,
                EpgTone::Upcoming => pal.ink_muted,
            };
            let fill = if selected {
                pal.fill_focus
            } else if tone == EpgTone::Live {
                pal.fill_active
            } else {
                pal.fill_normal
            };
            let title_color = if tone == EpgTone::Ended {
                pal.ink_muted
            } else {
                pal.ink
            };
            let status_style = if tone == EpgTone::Live {
                rune::TextStyle::new(14.0, 700.0)
            } else {
                pholix_ui::tv::label_style()
            };
            body = body.child(
                row()
                    .key(format!("epg-{index}"))
                    .w_full()
                    .h(44.0)
                    .px(16.0)
                    .gap(16.0)
                    .items_center()
                    .radius(pholix_ui::tv::RADIUS_ITEM)
                    .fill(fill)
                    .opacity(epg_row_opacity(tone, selected))
                    .border(
                        pholix_ui::tv::Palette::focus_width(selected),
                        pal.stroke_focus,
                    )
                    .role("button")
                    .label(format!("{time} {} {status}", program.title))
                    .child(
                        text(time)
                            .font(pholix_ui::tv::label_style())
                            .color(pal.ink_muted)
                            .max_lines(1),
                    )
                    .child(
                        text(program.title.clone())
                            .grow(1.0)
                            .min_w(0.0)
                            .font(pholix_ui::tv::body_style())
                            .color(title_color)
                            .max_lines(1),
                    )
                    .child(
                        text(status.to_owned())
                            .font(status_style)
                            .color(status_color)
                            .max_lines(1),
                    )
                    .on_press(theme.press(pholix_ui::Tap::Epg(index))),
            );
        }
        let body = if pholix_ui::responsive::show_shortcuts() {
            let help = if self.catchup.is_some() {
                pholix_ui::t!("epg.help_catchup")
            } else {
                pholix_ui::t!("epg.help")
            };
            body.child(
                text(help)
                    .key("epg-help")
                    .font(pholix_ui::tv::badge_style())
                    .color(pholix_ui::tv::Palette::new(dark).ink_muted),
            )
        } else {
            body
        };
        pholix_ui::page(&title, theme, body)
    }
}
