//! `search` 页面：关键词输入与跨站结果列表；不自己发请求，只把动作交给 app。

use pholix_core::model::{Site, Vod};
use pholix_ui::ListCursor;
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row, text, text_input};

/// 一条跨站搜索结果。
#[derive(Debug, Clone)]
pub struct SearchHit {
    pub site: Site,
    pub vod: Vod,
}

/// 页面交给 app 的动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchAction {
    /// 开始按关键词搜索。
    Start(String),
    /// 打开第几条结果。
    Open(usize),
}

/// 搜索页状态。
#[derive(Debug)]
pub struct SearchState {
    input: TextEdit,
    hits: Vec<SearchHit>,
    cursor: ListCursor,
    action: Option<SearchAction>,
    loading: bool,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            input: TextEdit::new(""),
            hits: Vec::new(),
            cursor: ListCursor::new(0),
            action: None,
            loading: false,
        }
    }
}

impl SearchState {
    /// 用上一次的关键词重新打开页面。
    #[must_use]
    pub fn with_keyword(keyword: &str) -> Self {
        Self {
            input: TextEdit::new(keyword),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn keyword(&self) -> &str {
        self.input.text.trim()
    }

    pub fn set_loading(&mut self, loading: bool) {
        self.loading = loading;
    }

    /// 用新结果替换列表，光标回到第一条。
    pub fn set_hits(&mut self, hits: Vec<SearchHit>) {
        self.cursor = ListCursor::new(hits.len());
        self.hits = hits;
        self.loading = false;
    }

    #[must_use]
    pub fn hits(&self) -> &[SearchHit] {
        &self.hits
    }

    /// 当前选中结果行的元素键。
    #[must_use]
    pub fn selection_key(&self) -> Option<String> {
        self.cursor
            .selected()
            .map(|index| format!("search-{index}"))
    }

    pub fn selected(&self) -> Option<&SearchHit> {
        self.cursor
            .selected()
            .and_then(|index| self.hits.get(index))
    }

    pub fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    #[must_use]
    pub fn take_action(&mut self) -> Option<SearchAction> {
        self.action.take()
    }

    fn submit(&mut self) {
        self.action = Some(if self.hits.is_empty() {
            SearchAction::Start(self.keyword().to_owned())
        } else {
            SearchAction::Open(self.cursor.index())
        });
    }

    /// 点击选中；越界返回 `false`。
    pub fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    /// 输入框与结果同页；方向键移结果，Enter 先搜索再打开选中项。
    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let field = text_input(&self.input, pholix_ui::tv::setting_style().lh(26.0))
            .key("search-input")
            .single_line()
            .grow(1.0)
            .color(pal.ink)
            .placeholder(pholix_ui::t!("search.placeholder"), pal.ink_faint)
            .on_edit(|state: &mut Self| &mut state.input)
            .on_input_key(
                |state: &mut Self, event: &KeyEvent, _tx: &mut Tx| match event.key {
                    Key::Down => state.move_down(),
                    Key::Up => state.move_up(),
                    Key::Enter => {
                        state.submit();
                        true
                    }
                    _ => false,
                },
            )
            .on_submit(|state: &mut Self, _tx: &mut Tx| state.submit());
        let search_bar = row()
            .key("search-bar")
            .w_full()
            .h(48.0)
            .px(16.0)
            .gap(8.0)
            .items_center()
            .radius(24.0)
            .fill(pal.fill_normal)
            .border(1.0, pal.stroke_soft)
            .child(field);
        let mut rows = col().key("search").w_full().gap(8.0);
        if self.loading {
            rows = rows.child(
                text(pholix_ui::t!("search.loading"))
                    .key("search-loading")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            );
        } else if self.hits.is_empty() {
            rows = rows.child(
                text(pholix_ui::t!("search.empty"))
                    .key("search-empty")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            );
        }
        let mut cards = Vec::new();
        for (index, hit) in self.hits.iter().enumerate() {
            let name = if hit.vod.vod_name.is_empty() {
                hit.vod.vod_id.as_str()
            } else {
                hit.vod.vod_name.as_str()
            };
            cards.push(pholix_ui::vod_card(
                pholix_ui::PosterCard {
                    title: name,
                    remark: Some(&hit.vod.vod_remarks),
                    year: Some(&hit.vod.vod_year),
                    site: Some(&hit.site.name),
                    cover: None,
                },
                self.cursor.selected() == Some(index),
                format!("search-{index}"),
                theme,
                pholix_ui::Tap::Search(index),
            ));
        }
        pholix_ui::page(
            pholix_ui::t!("search.title"),
            theme,
            col()
                .w_full()
                .gap(12.0)
                .child(search_bar)
                .child(rows)
                .child(pholix_ui::poster_grid(
                    cards,
                    pholix_ui::responsive::current_columns(),
                )),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(name: &str) -> SearchHit {
        SearchHit {
            site: Site {
                key: "s".to_owned(),
                name: "站点".to_owned(),
                ..Site::default()
            },
            vod: Vod {
                vod_name: name.to_owned(),
                ..Vod::default()
            },
        }
    }

    #[test]
    fn submit_searches_before_results_exist() {
        let mut state = SearchState::with_keyword(" 英雄 ");
        state.submit();
        assert_eq!(
            state.take_action(),
            Some(SearchAction::Start("英雄".to_owned()))
        );
        assert_eq!(state.take_action(), None);
    }

    #[test]
    fn submit_opens_the_selected_hit() {
        let mut state = SearchState::default();
        state.set_hits(vec![hit("A"), hit("B")]);
        assert!(state.move_down());
        state.submit();
        assert_eq!(state.take_action(), Some(SearchAction::Open(1)));
        assert_eq!(
            state.selected().map(|hit| hit.vod.vod_name.as_str()),
            Some("B")
        );
    }

    #[test]
    fn new_hits_reset_the_cursor() {
        let mut state = SearchState::default();
        state.set_hits(vec![hit("A"), hit("B")]);
        assert!(state.move_down());
        state.set_hits(vec![hit("C")]);
        assert_eq!(
            state.selected().map(|hit| hit.vod.vod_name.as_str()),
            Some("C")
        );
    }
}
