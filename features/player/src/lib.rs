//! `player` 页面：播放页的弹幕库手动搜索。
//!
//! 用播放元数据预填片名与集数；Enter 或「搜索」发起搜索，结果列表选中一条即
//! 切换当前弹幕源。本页只产出动作，请求与弹幕源切换由宿主完成。

use pholix_danmaku::search::ApiItem;
use pholix_ui::ListCursor;
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row, text, text_input};

/// 弹幕搜索页交给宿主的动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DanmakuSearchAction {
    /// 按关键词与集数搜索弹幕库；两者都已去掉首尾空白。
    Search { keyword: String, episode: String },
    /// 选中一条结果作为当前弹幕源。
    Select(ApiItem),
    /// 打开弹幕库地址设置。
    Settings,
}

/// 弹幕搜索页状态。
#[derive(Debug)]
pub struct DanmakuSearchState {
    keyword: TextEdit,
    episode: TextEdit,
    results: Vec<ApiItem>,
    cursor: ListCursor,
    loading: bool,
    note: String,
    /// 当前结果对应的输入；输入没变时 Enter 选中结果而不是重复搜索。
    searched: Option<(String, String)>,
    action: Option<DanmakuSearchAction>,
}

impl DanmakuSearchState {
    /// 用播放元数据预填片名与集数。
    #[must_use]
    pub fn new(keyword: &str, episode: &str) -> Self {
        Self {
            keyword: TextEdit::new(keyword),
            episode: TextEdit::new(episode),
            results: Vec::new(),
            cursor: ListCursor::new(0),
            loading: false,
            note: String::new(),
            searched: None,
            action: None,
        }
    }

    /// 去掉首尾空白后的关键词。
    #[must_use]
    pub fn keyword(&self) -> String {
        self.keyword.text.trim().to_owned()
    }

    /// 去掉首尾空白后的集数。
    #[must_use]
    pub fn episode(&self) -> String {
        self.episode.text.trim().to_owned()
    }

    #[must_use]
    pub fn note(&self) -> &str {
        &self.note
    }

    pub fn set_note(&mut self, note: impl Into<String>) {
        self.note = note.into();
    }

    #[must_use]
    pub fn loading(&self) -> bool {
        self.loading
    }

    #[must_use]
    pub fn results(&self) -> &[ApiItem] {
        &self.results
    }

    /// 开始一次搜索：清空旧结果并记录本次输入。
    pub fn begin_search(&mut self) {
        self.loading = true;
        self.note.clear();
        self.results.clear();
        self.cursor = ListCursor::new(0);
        self.searched = Some((self.keyword(), self.episode()));
    }

    /// 收下搜索结果；空结果提示「没有结果」。
    pub fn set_results(&mut self, items: Vec<ApiItem>) {
        self.loading = false;
        self.cursor = ListCursor::new(items.len());
        self.note = if items.is_empty() {
            pholix_ui::t!("search.empty").to_owned()
        } else {
            String::new()
        };
        self.results = items;
    }

    /// 搜索失败：清空结果并显示错误；下次 Enter 重新搜索。
    pub fn set_error(&mut self, message: &str) {
        self.loading = false;
        self.results.clear();
        self.cursor = ListCursor::new(0);
        self.searched = None;
        self.note = if message.trim().is_empty() {
            pholix_ui::t!("danmaku_search.failed").to_owned()
        } else {
            message.trim().to_owned()
        };
    }

    pub fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    /// 直接选中第几条结果；越界返回 `false`。
    pub fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    #[must_use]
    pub fn selected(&self) -> Option<&ApiItem> {
        self.cursor
            .selected()
            .and_then(|index| self.results.get(index))
    }

    /// 当前选中结果行的元素键。
    #[must_use]
    pub fn selection_key(&self) -> Option<String> {
        self.cursor
            .selected()
            .map(|index| format!("danmaku-result-{index}"))
    }

    #[must_use]
    pub fn take_action(&mut self) -> Option<DanmakuSearchAction> {
        self.action.take()
    }

    /// Enter / 「搜索」按钮：结果已对应当前输入时选中，否则发起搜索。
    pub fn submit(&mut self) -> bool {
        let terms = (self.keyword(), self.episode());
        if !self.results.is_empty() && self.searched.as_ref() == Some(&terms) {
            if let Some(item) = self.selected().cloned() {
                self.action = Some(DanmakuSearchAction::Select(item));
            }
            return true;
        }
        if terms.0.is_empty() {
            self.note = pholix_ui::t!("danmaku_search.keyword_required").to_owned();
            return true;
        }
        self.action = Some(DanmakuSearchAction::Search {
            keyword: terms.0,
            episode: terms.1,
        });
        true
    }

    fn input_key(state: &mut Self, event: &KeyEvent, _tx: &mut Tx) -> bool {
        match event.key {
            Key::Down => state.move_down(),
            Key::Up => state.move_up(),
            Key::Enter => state.submit(),
            _ => false,
        }
    }

    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        self.view_in::<Self>(theme, |state| Some(state))
    }

    /// 嵌入根状态（`AppState`）时使用：输入事件按 `access` 投影到本状态。
    #[must_use]
    pub fn view_in<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        let pal = theme.tv();
        let keyword = text_input(&self.keyword, pholix_ui::tv::caption_style().lh(24.0))
            .key("danmaku-keyword")
            .single_line()
            .w_full()
            .label(pholix_ui::t!("danmaku_search.keyword"))
            .color(pal.ink)
            .placeholder(
                pholix_ui::t!("danmaku_search.keyword_placeholder"),
                pal.ink_muted,
            )
            .on_edit_opt(move |root: &mut S| access(root).map(|state| &mut state.keyword))
            .on_input_key(move |root: &mut S, event: &KeyEvent, tx: &mut Tx| {
                access(root).is_some_and(|state| Self::input_key(state, event, tx))
            })
            .on_submit(move |root: &mut S, _tx: &mut Tx| {
                if let Some(state) = access(root) {
                    state.submit();
                }
            });
        let episode = text_input(&self.episode, pholix_ui::tv::caption_style().lh(24.0))
            .key("danmaku-episode")
            .single_line()
            .w_full()
            .label(pholix_ui::t!("danmaku_search.episode"))
            .color(pal.ink)
            .placeholder(
                pholix_ui::t!("danmaku_search.episode_placeholder"),
                pal.ink_muted,
            )
            .on_edit_opt(move |root: &mut S| access(root).map(|state| &mut state.episode))
            .on_input_key(move |root: &mut S, event: &KeyEvent, tx: &mut Tx| {
                access(root).is_some_and(|state| Self::input_key(state, event, tx))
            })
            .on_submit(move |root: &mut S, _tx: &mut Tx| {
                if let Some(state) = access(root) {
                    state.submit();
                }
            });
        let mut body = col()
            .key("danmaku-search")
            .w_full()
            .gap(8.0)
            .child(
                text(pholix_ui::t!("danmaku_search.help"))
                    .key("danmaku-search-help")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            )
            .child(
                text(pholix_ui::t!("danmaku_search.keyword"))
                    .key("danmaku-keyword-label")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            )
            .child(pholix_ui::field_box(keyword, theme))
            .child(
                text(pholix_ui::t!("danmaku_search.episode"))
                    .key("danmaku-episode-label")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            )
            .child(pholix_ui::field_box(episode, theme))
            .child(
                row()
                    .key("danmaku-search-actions")
                    .w_full()
                    .gap(8.0)
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("search.title"),
                        "danmaku-submit".to_owned(),
                        theme,
                        pholix_ui::Tap::DanmakuSearchSubmit,
                    ))
                    .child(pholix_ui::tap_button(
                        pholix_ui::t!("settings.danmaku_api"),
                        "danmaku-settings".to_owned(),
                        theme,
                        pholix_ui::Tap::DanmakuSearchSettings,
                    )),
            );
        if self.loading {
            body = body.child(
                text(pholix_ui::t!("search.loading"))
                    .key("danmaku-search-loading")
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        }
        if !self.note.is_empty() {
            body = body.child(
                text(self.note.clone())
                    .key("danmaku-search-note")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::badge_style())
                    .color(pal.ink_muted),
            );
        }
        let result_rows: Vec<El> = self
            .results
            .iter()
            .enumerate()
            .map(|(index, item)| {
                pholix_ui::tap_row(
                    item.label(),
                    self.cursor.selected() == Some(index),
                    format!("danmaku-result-{index}"),
                    theme,
                    pholix_ui::Tap::DanmakuResult(index),
                )
            })
            .collect();
        if !result_rows.is_empty() {
            body = body.child(pholix_ui::card_group("danmaku-results", result_rows, theme));
        }
        body = body.child(
            text(pholix_ui::t!("danmaku_search.footer"))
                .key("danmaku-search-footer")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::badge_style())
                .color(pal.ink_muted),
        );
        pholix_ui::page(pholix_ui::t!("danmaku_search.title"), theme, body)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言失败即失败")]

    use super::*;

    fn item(name: &str, url: &str) -> ApiItem {
        ApiItem {
            name: name.to_owned(),
            url: url.to_owned(),
        }
    }

    #[test]
    fn empty_keyword_reports_a_hint_instead_of_searching() {
        let mut state = DanmakuSearchState::new("  ", "第1集");
        assert!(state.submit());
        assert_eq!(state.take_action(), None);
        assert_eq!(
            state.note(),
            pholix_ui::t!("danmaku_search.keyword_required")
        );
    }

    #[test]
    fn submit_searches_then_selects_the_highlighted_result() {
        let mut state = DanmakuSearchState::new(" 影片 ", " 第1集 ");
        assert!(state.submit());
        assert_eq!(
            state.take_action(),
            Some(DanmakuSearchAction::Search {
                keyword: "影片".to_owned(),
                episode: "第1集".to_owned(),
            })
        );

        state.begin_search();
        assert!(state.loading());
        state.set_results(vec![item("A", "https://a"), item("B", "https://b")]);
        assert!(!state.loading());
        assert_eq!(state.note(), "");
        assert!(state.move_down());
        assert_eq!(state.selection_key().as_deref(), Some("danmaku-result-1"));
        assert!(state.submit());
        assert_eq!(
            state.take_action(),
            Some(DanmakuSearchAction::Select(item("B", "https://b")))
        );
    }

    #[test]
    fn editing_the_input_searches_again_and_empty_results_allow_retry() {
        let mut state = DanmakuSearchState::new("影片", "第1集");
        state.begin_search();
        state.set_results(Vec::new());
        assert_eq!(state.note(), pholix_ui::t!("search.empty"));
        assert!(state.submit());
        assert!(matches!(
            state.take_action(),
            Some(DanmakuSearchAction::Search { .. })
        ));

        state.begin_search();
        state.set_results(vec![item("A", "https://a")]);
        state.keyword = TextEdit::new("新片名");
        assert!(state.submit());
        assert_eq!(
            state.take_action(),
            Some(DanmakuSearchAction::Search {
                keyword: "新片名".to_owned(),
                episode: "第1集".to_owned(),
            })
        );
    }

    #[test]
    fn errors_clear_results_and_allow_retry() {
        let mut state = DanmakuSearchState::new("影片", "");
        state.begin_search();
        state.set_results(vec![item("A", "https://a")]);
        state.set_error("HTTP 500");
        assert_eq!(state.note(), "HTTP 500");
        assert!(state.results().is_empty());
        assert!(state.submit());
        assert!(matches!(
            state.take_action(),
            Some(DanmakuSearchAction::Search { .. })
        ));
        state.set_error("   ");
        assert_eq!(state.note(), pholix_ui::t!("danmaku_search.failed"));
    }
}
