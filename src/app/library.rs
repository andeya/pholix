//! 收藏/历史与节目单页面的状态机与渲染。
//!
//! 数据来源统一走 `pholix_store`；页面之间不互相持有引用。

use super::*;

impl HistoryState {
    pub(crate) fn new(records: Vec<pholix_store::model::HistoryRecord>) -> Self {
        let cursor = pholix_ui::ListCursor::new(records.len());
        let covers = vec![None; records.len()];
        Self {
            records,
            covers,
            cursor,
            delete_pending: None,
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

    /// 删除当前项并返回其 key。
    pub(crate) fn remove_selected(&mut self) -> Option<String> {
        let index = self.cursor.selected()?;
        if index >= self.records.len() {
            return None;
        }
        let record = self.records.remove(index);
        self.cursor.reset(self.records.len());
        Some(record.key)
    }

    pub(crate) fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    pub(crate) fn view(&self, theme: &pholix_ui::Theme) -> El {
        if self.records.is_empty() {
            return pholix_ui::tab_page(
                pholix_ui::t!("history.title"),
                theme,
                pholix_ui::empty_state(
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
                ),
            );
        }
        let pal = theme.tv();
        let mut body = col().key("history").gap(16.0);
        let cards = self
            .records
            .iter()
            .enumerate()
            .map(|(index, record)| {
                let name = record
                    .vod_name
                    .as_deref()
                    .unwrap_or(pholix_ui::t!("history.unknown"));
                let progress = format_seconds(record.position / 1000);
                pholix_ui::vod_card(
                    pholix_ui::PosterCard {
                        title: name,
                        remark: Some(&progress),
                        year: None,
                        site: None,
                        cover: self.covers.get(index).and_then(Option::as_ref),
                    },
                    self.cursor.selected() == Some(index),
                    format!("history-{index}"),
                    theme,
                    pholix_ui::Tap::History(index),
                )
            })
            .collect();
        body =
            body.child(pholix_ui::poster_grid(
                cards,
                pholix_ui::responsive::current_columns(),
            ))
            .child(row().w_full().justify_center().child(
                pholix_ui::tap_button_danger(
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
                ),
            ));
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

    /// 删除当前项并返回其 key。
    pub(crate) fn remove_selected(&mut self) -> Option<String> {
        let index = self.cursor.selected()?;
        if index >= self.records.len() {
            return None;
        }
        let record = self.records.remove(index);
        self.cursor.reset(self.records.len());
        Some(record.key)
    }

    pub(crate) fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    pub(crate) fn view(&self, theme: &pholix_ui::Theme) -> El {
        if self.records.is_empty() {
            return pholix_ui::tab_page(
                pholix_ui::t!("favorites.title"),
                theme,
                pholix_ui::empty_state(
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
                ),
            );
        }
        let pal = theme.tv();
        let mut body = col().key("favorites").gap(16.0);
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
                body = body.child(pholix_ui::section_header(
                    &format!("favorites-section-{}", record.kind),
                    if record.kind == 1 {
                        pholix_ui::t!("live.title")
                    } else {
                        pholix_ui::t!("favorites.section_vod")
                    },
                    None,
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
                    site: None,
                    cover: self.covers.get(index).and_then(Option::as_ref),
                },
                self.cursor.selected() == Some(index),
                format!("favorite-{index}"),
                theme,
                pholix_ui::Tap::Favorite(index),
            ));
        }
        body = flush(&mut section_cards, body, columns);
        body = body.child(
            row()
                .w_full()
                .justify_center()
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
                )),
        );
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
        for (index, row) in self.rows.iter().enumerate() {
            let status = if self.now_ms < row.start_ms {
                pholix_ui::t!("epg.not_started")
            } else if self.now_ms >= row.end_ms {
                if self.catchup.is_some() {
                    pholix_ui::t!("epg.catchup")
                } else {
                    pholix_ui::t!("epg.ended")
                }
            } else {
                pholix_ui::t!("epg.live")
            };
            let label = format!(
                "{}–{}  {}  {status}",
                pholix_live::epg::format_clock(row.start_ms),
                pholix_live::epg::format_clock(row.end_ms),
                row.title
            );
            body = body.child(pholix_ui::tap_row(
                &label,
                self.cursor.selected() == Some(index),
                format!("epg-{index}"),
                theme,
                pholix_ui::Tap::Epg(index),
            ));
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
                    .font(type_::LABEL)
                    .color(tok::theme(dark).text_secondary),
            )
        } else {
            body
        };
        pholix_ui::page(&title, theme, body)
    }
}
