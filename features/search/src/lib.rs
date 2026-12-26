//! `search` 页面：关键词输入、TV 软键盘、搜索记录与跨站结果列表。
//!
//! 不自己发请求；搜索与打开结果通过 [`SearchAction`] 交回 app。
//! 键盘与记录点击在页面内部直接改输入框，再排一个 `Start` 动作。

use pholix_core::model::{Site, Vod};
use pholix_ui::ListCursor;
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, el, row, text, text_input};

/// TV `KeyboardAdapter` 的关键词上限：20 个字符（`length() > 19` 拒绝继续输入）。
const MAX_KEYWORD_CHARS: usize = 20;
/// TV `RecordAdapter` 的搜索记录上限：最近 9 条，去重后置顶。
pub const MAX_RECORDS: usize = 9;
/// TV 软键盘字符：A–Z + 0–9（TV 默认英文键盘）。
const KEYBOARD_CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
/// TV 注音键盘字符：`KeyboardAdapter.twList` 的 37 个注音符号 + 0–9。
const ZHUYIN_CHARS: &str =
    "ㄅㄆㄇㄈㄉㄊㄋㄌㄍㄎㄏㄐㄑㄒㄓㄔㄕㄖㄗㄘㄙㄧㄨㄩㄚㄛㄜㄝㄞㄟㄠㄡㄢㄣㄤㄥㄦ0123456789";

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
    /// 切换注音键盘并持久化（TV `KeyboardAdapter.toggle`）。
    Zhuyin(bool),
}

/// 搜索页状态。
#[derive(Debug)]
pub struct SearchState {
    input: TextEdit,
    hits: Vec<SearchHit>,
    cursor: ListCursor,
    action: Option<SearchAction>,
    loading: bool,
    /// 当前结果对应的关键词；`None` 表示结果由外部直接塞入（测试/旧路径）。
    searched: Option<String>,
    /// 搜索记录（TV `Setting.getKeyword`，最多 9 条、新的在前）。
    records: Vec<String>,
    /// 热词（输入为空）或联想词（输入非空）。
    words: Vec<String>,
    /// 当前 `words` 是否为联想词（true）还是热词（false）。
    words_suggest: bool,
    /// 注音键盘开关（TV `Setting.isZhuyin`）。
    zhuyin: bool,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            input: TextEdit::new(""),
            hits: Vec::new(),
            cursor: ListCursor::new(0),
            action: None,
            loading: false,
            searched: None,
            records: Vec::new(),
            words: Vec::new(),
            words_suggest: false,
            zhuyin: false,
        }
    }
}

impl SearchState {
    /// 用上一次的关键词重新打开页面。
    #[must_use]
    pub fn with_keyword(keyword: &str) -> Self {
        let mut state = Self::default();
        state.set_input(keyword);
        state
    }

    #[must_use]
    pub fn keyword(&self) -> &str {
        self.input.text.trim()
    }

    /// 灌入搜索记录（来自设置）；重复/空白记录被忽略。
    pub fn set_records(&mut self, records: impl IntoIterator<Item = String>) {
        self.records.clear();
        for record in records {
            let record = record.trim();
            if record.is_empty() || self.records.iter().any(|item| item == record) {
                continue;
            }
            self.records.push(record.to_owned());
            if self.records.len() >= MAX_RECORDS {
                break;
            }
        }
    }

    #[must_use]
    pub fn records(&self) -> &[String] {
        &self.records
    }

    /// 灌入热词/联想词；`suggest` 为 true 时标题显示「搜索建议」。
    pub fn set_words(&mut self, words: Vec<String>, suggest: bool) {
        self.words_suggest = suggest;
        self.words = words;
    }

    #[must_use]
    pub fn words(&self) -> &[String] {
        &self.words
    }

    #[must_use]
    pub fn words_suggest(&self) -> bool {
        self.words_suggest
    }

    /// 按设置初始化注音键盘状态（不产生动作）。
    pub fn set_zhuyin(&mut self, zhuyin: bool) {
        self.zhuyin = zhuyin;
    }

    #[must_use]
    pub fn zhuyin(&self) -> bool {
        self.zhuyin
    }

    /// 切换注音键盘并把新状态交给 app 持久化。
    fn toggle_zhuyin(&mut self) {
        self.zhuyin = !self.zhuyin;
        self.action = Some(SearchAction::Zhuyin(self.zhuyin));
    }

    /// 记一条搜索记录：去重、置顶、截到 9 条（TV `RecordAdapter.checkToAdd`）。
    pub fn record(&mut self, keyword: &str) {
        let keyword = keyword.trim();
        if keyword.is_empty() {
            return;
        }
        self.records.retain(|item| item != keyword);
        self.records.insert(0, keyword.to_owned());
        self.records.truncate(MAX_RECORDS);
    }

    pub fn set_loading(&mut self, loading: bool) {
        self.loading = loading;
    }

    /// 开始一次搜索：同步输入框、清空旧结果并记下本次关键词对应的结果。
    pub fn begin_search(&mut self, keyword: &str) {
        self.set_input(keyword);
        self.searched = Some(keyword.to_owned());
        self.loading = true;
        self.hits.clear();
        self.cursor = ListCursor::new(0);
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

    /// 结果是否对应当前输入框里的关键词。
    fn results_current(&self) -> bool {
        !self.hits.is_empty()
            && (self.searched.is_none() || self.searched.as_deref() == Some(self.keyword()))
    }

    fn submit(&mut self) {
        if self.results_current() {
            self.action = Some(SearchAction::Open(self.cursor.index()));
            return;
        }
        let keyword = self.keyword().to_owned();
        if keyword.is_empty() {
            return;
        }
        self.action = Some(SearchAction::Start(keyword));
    }

    /// 点击选中；越界返回 `false`。
    pub fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    /// 把输入框改成 `text` 并把光标放到末尾。
    fn set_input(&mut self, text: &str) {
        self.input.text = text.to_owned();
        self.input.anchor = self.input.text.len();
        self.input.focus = self.input.text.len();
    }

    /// 点击记录/热词：填入关键词并立即发起搜索（TV `SearchActivity.onItemClick`）。
    fn pick_word(&mut self, word: &str) {
        let word = word.trim();
        if word.is_empty() {
            return;
        }
        self.set_input(word);
        self.hits.clear();
        self.cursor = ListCursor::new(0);
        self.searched = None;
        self.action = Some(SearchAction::Start(word.to_owned()));
    }

    /// 把光标夹到文本长度内的字符边界。
    fn caret(&self) -> usize {
        let mut focus = self.input.focus.min(self.input.text.len());
        while focus > 0 && !self.input.text.is_char_boundary(focus) {
            focus -= 1;
        }
        focus
    }

    /// 在光标处插入一个字符；超过 20 个字符拒绝（TV `CustomKeyboard.onTextClick`）。
    fn type_char(&mut self, ch: char) {
        if self.input.text.chars().count() >= MAX_KEYWORD_CHARS {
            return;
        }
        let mut text = self.input.text.clone();
        let focus = self.caret();
        text.insert(focus, ch);
        self.input.text = text;
        self.input.focus = focus + ch.len_utf8();
        self.input.anchor = self.input.focus;
    }

    /// 删除光标前一个字符（TV `CustomKeyboard.onBackspace`）。
    fn backspace(&mut self) {
        let focus = self.caret();
        if focus == 0 {
            return;
        }
        let previous = self.input.text[..focus]
            .char_indices()
            .last()
            .map_or(0, |(index, _)| index);
        self.input.text.replace_range(previous..focus, "");
        self.input.focus = previous;
        self.input.anchor = previous;
    }

    /// 光标左/右移一个字符（TV `CustomKeyboard.onMoveLeft/onMoveRight`）。
    fn move_caret(&mut self, forward: bool) {
        let focus = self.caret();
        let next = if forward {
            self.input.text[focus..]
                .chars()
                .next()
                .map_or(focus, |ch| focus + ch.len_utf8())
        } else {
            self.input.text[..focus]
                .char_indices()
                .last()
                .map_or(0, |(index, _)| index)
        };
        self.input.focus = next;
        self.input.anchor = next;
    }

    fn clear_input(&mut self) {
        self.set_input("");
    }

    /// 输入框与软键盘同页：宽屏左栏为输入 + 键盘、右栏为结果/搜索记录；手机竖屏单栏。
    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        self.view_in::<Self>(theme, |state| Some(state))
    }

    /// 嵌入根状态（`AppState`）时使用：输入与软键盘点击按 `access` 投影到本状态。
    #[must_use]
    pub fn view_in<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        let pal = theme.tv();
        let compact = pholix_ui::responsive::current().uses_bottom_nav();
        let field = text_input(&self.input, pholix_ui::tv::setting_style().lh(26.0))
            .key("search-input")
            .single_line()
            .grow(1.0)
            .color(pal.ink)
            .placeholder(pholix_ui::t!("search.placeholder"), pal.ink_faint)
            .on_edit_opt(move |root: &mut S| access(root).map(|state| &mut state.input))
            .on_input_key(move |root: &mut S, event: &KeyEvent, _tx: &mut Tx| {
                let Some(state) = access(root) else {
                    return false;
                };
                match event.key {
                    Key::Down => state.move_down(),
                    Key::Up => state.move_up(),
                    Key::Enter => {
                        state.submit();
                        true
                    }
                    _ => false,
                }
            })
            .on_submit(move |root: &mut S, _tx: &mut Tx| {
                if let Some(state) = access(root) {
                    state.submit();
                }
            });
        let submit = el()
            .key("search-submit")
            .h(36.0)
            .px(14.0)
            .radius(pholix_ui::tv::RADIUS_SHEET)
            .fill(pal.fill_focus)
            .border(1.0, pal.stroke_soft)
            .center()
            .role("button")
            .label(pholix_ui::t!("search.title"))
            .child(
                text(pholix_ui::t!("search.title"))
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink)
                    .max_lines(1),
            )
            .on_press(move |root: &mut S, tx: &mut Tx| {
                if let Some(state) = access(root) {
                    state.submit();
                    tx.request_poll();
                }
            });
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
            .child(field)
            .child(submit);
        let results = self.results_view::<S>(theme, access);
        if compact {
            return pholix_ui::page(
                pholix_ui::t!("search.title"),
                theme,
                col().w_full().gap(12.0).child(search_bar).child(results),
            );
        }
        let left = col()
            .w(316.0)
            .gap(12.0)
            .child(search_bar)
            .child(self.keyboard_view::<S>(theme, access));
        let right = col().grow(1.0).min_w(0.0).child(results);
        pholix_ui::page(
            pholix_ui::t!("search.title"),
            theme,
            row()
                .w_full()
                .gap(24.0)
                .items_start()
                .child(left)
                .child(right),
        )
    }

    /// 右侧内容：加载中 / 当前结果 / 搜索记录与提示。
    fn results_view<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        let pal = theme.tv();
        if self.loading {
            return text(pholix_ui::t!("search.loading"))
                .key("search-loading")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::label_style())
                .color(pal.ink_muted);
        }
        if self.results_current() {
            return self.hits_view(theme);
        }
        // 当前关键词已经搜过一次且没有结果：显示空态。
        let searched_current =
            self.searched.as_deref() == Some(self.keyword()) && !self.input.text.trim().is_empty();
        if searched_current {
            return pholix_ui::empty_state(
                pholix_ui::EmptyState {
                    key: "search-empty",
                    icon: "?",
                    title: pholix_ui::t!("search.empty_title"),
                    description: pholix_ui::t!("search.empty_desc"),
                    hint: pholix_ui::t!("search.empty"),
                    danger: false,
                },
                Vec::new(),
                theme,
            );
        }
        let mut rows = col().w_full().gap(12.0);
        if !self.records.is_empty() {
            rows = rows
                .child(pholix_ui::section_header(
                    "search-records-title",
                    pholix_ui::t!("search.records"),
                    None,
                    theme,
                ))
                .child(self.records_view::<S>(theme, access));
        }
        if !self.words.is_empty() {
            rows = rows
                .child(pholix_ui::section_header(
                    "search-words-title",
                    if self.words_suggest {
                        pholix_ui::t!("search.suggest")
                    } else {
                        pholix_ui::t!("search.hot")
                    },
                    None,
                    theme,
                ))
                .child(self.words_view::<S>(theme, access));
        }
        rows.child(
            text(pholix_ui::t!("search.help"))
                .key("search-help")
                .w_full()
                .wrap()
                .font(pholix_ui::tv::label_style())
                .color(pal.ink_muted),
        )
    }

    fn hits_view(&self, theme: &pholix_ui::Theme) -> El {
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
        // 桌面侧栏会压缩右栏宽度：960pt 一列，宽屏与手机竖屏两列。
        let window_w = rune::memo::window_size().map_or(960.0, |(w, _)| w);
        let columns = if pholix_ui::responsive::current().uses_bottom_nav() || window_w >= 1120.0 {
            2
        } else {
            1
        };
        pholix_ui::poster_grid(cards, columns)
    }

    fn records_view<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        let mut chips = row().w_full().flex_wrap().gap(8.0).key("search-records");
        for (index, record) in self.records.iter().enumerate() {
            let word = record.clone();
            chips = chips.child(
                search_chip(record, format!("search-record-{index}"), theme).on_press(
                    move |root: &mut S, tx: &mut Tx| {
                        if let Some(state) = access(root) {
                            state.pick_word(&word);
                            tx.request_poll();
                        }
                    },
                ),
            );
        }
        chips
    }

    fn words_view<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        let mut chips = row().w_full().flex_wrap().gap(8.0).key("search-words");
        for (index, word) in self.words.iter().enumerate() {
            let text = word.clone();
            chips = chips.child(
                search_chip(word, format!("search-word-{index}"), theme).on_press(
                    move |root: &mut S, tx: &mut Tx| {
                        if let Some(state) = access(root) {
                            state.pick_word(&text);
                            tx.request_poll();
                        }
                    },
                ),
            );
        }
        chips
    }

    /// TV 软键盘（`CustomKeyboard` + `KeyboardAdapter`）：控制行 + 7 列字符网格。
    fn keyboard_view<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        let mut controls = row().w_full().flex_wrap().gap(6.0);
        controls = controls
            .child(search_key(
                "←",
                "search-key-left".to_owned(),
                theme,
                access,
                |state, tx| {
                    state.move_caret(false);
                    tx.request_poll();
                },
            ))
            .child(search_key(
                "→",
                "search-key-right".to_owned(),
                theme,
                access,
                |state, tx| {
                    state.move_caret(true);
                    tx.request_poll();
                },
            ))
            .child(search_key(
                "退格",
                "search-key-backspace".to_owned(),
                theme,
                access,
                |state, tx| {
                    state.backspace();
                    tx.request_poll();
                },
            ))
            .child(search_key(
                "清空",
                "search-key-clear".to_owned(),
                theme,
                access,
                |state, tx| {
                    state.clear_input();
                    tx.request_poll();
                },
            ))
            .child(search_key(
                "搜索",
                "search-key-submit".to_owned(),
                theme,
                access,
                |state, tx| {
                    state.submit();
                    tx.request_poll();
                },
            ))
            .child(search_key(
                if self.zhuyin { "ABC" } else { "注音" },
                "search-key-zhuyin".to_owned(),
                theme,
                access,
                |state, tx| {
                    state.toggle_zhuyin();
                    tx.request_poll();
                },
            ));
        let chars = if self.zhuyin {
            ZHUYIN_CHARS
        } else {
            KEYBOARD_CHARS
        };
        let keys: Vec<El> = chars
            .chars()
            .map(|ch| {
                search_key(
                    &ch.to_string(),
                    format!("search-key-{ch}"),
                    theme,
                    access,
                    move |state, tx| {
                        state.type_char(ch);
                        tx.request_poll();
                    },
                )
            })
            .collect();
        col()
            .key("search-keyboard")
            .w_full()
            .gap(8.0)
            .child(controls)
            .child(pholix_ui::grid_of(keys, 7, 6.0))
    }
}

/// 搜索记录标签：TV `selector_item_round` 的圆角胶囊。
fn search_chip(label: &str, key: String, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    el().key(key)
        .h(36.0)
        .px(14.0)
        .radius(pholix_ui::tv::RADIUS_SHEET)
        .fill(pal.fill_normal)
        .border(1.0, pal.stroke_soft)
        .center()
        .child(
            text(label.to_owned())
                .font(pholix_ui::tv::body_style())
                .color(pal.ink)
                .max_lines(1),
        )
}

/// 软键盘单键：40×40，TV `shape_keyboard_normal` 的 4dp 圆角与 `black_20` 底色。
fn search_key<S: 'static>(
    label: &str,
    key: String,
    theme: &pholix_ui::Theme,
    access: fn(&mut S) -> Option<&mut SearchState>,
    action: impl Fn(&mut SearchState, &mut Tx) + 'static,
) -> El {
    let pal = theme.tv();
    el().key(key)
        .h(40.0)
        .min_w(40.0)
        .px(if label.chars().count() > 1 { 10.0 } else { 0.0 })
        .radius(pholix_ui::tv::RADIUS_ITEM)
        .fill(pal.fill_normal)
        .border(1.0, pal.stroke_soft)
        .center()
        .child(
            text(label.to_owned())
                .font(pholix_ui::tv::body_style())
                .color(pal.ink)
                .max_lines(1),
        )
        .on_press(move |root: &mut S, tx: &mut Tx| {
            if let Some(state) = access(root) {
                action(state, tx);
            }
        })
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

    #[test]
    fn editing_after_results_searches_again() {
        let mut state = SearchState::default();
        state.begin_search("测试");
        state.set_hits(vec![hit("A")]);
        state.submit();
        assert_eq!(state.take_action(), Some(SearchAction::Open(0)));
        state.type_char('2');
        state.submit();
        assert_eq!(
            state.take_action(),
            Some(SearchAction::Start("测试2".to_owned()))
        );
    }

    #[test]
    fn keyboard_edits_at_the_caret_and_stops_at_twenty_chars() {
        let mut state = SearchState::default();
        for ch in ['A', 'B', 'C'] {
            state.type_char(ch);
        }
        state.move_caret(false);
        state.type_char('X');
        assert_eq!(state.input.text, "ABXC");
        state.backspace();
        assert_eq!(state.input.text, "ABC");
        let mut long = SearchState::default();
        for _ in 0..25 {
            long.type_char('A');
        }
        assert_eq!(long.input.text.chars().count(), MAX_KEYWORD_CHARS);
        long.clear_input();
        assert!(long.input.text.is_empty());
    }

    #[test]
    fn records_dedup_newest_first_and_cap_at_nine() {
        let mut state = SearchState::default();
        for item in ["一", "二", "三", "四", "五", "六", "七", "八", "九", "十"] {
            state.record(item);
        }
        assert_eq!(state.records().len(), MAX_RECORDS);
        assert_eq!(state.records()[0], "十");
        assert!(!state.records().iter().any(|item| item == "一"));
        state.record("五");
        assert_eq!(state.records()[0], "五");
        assert_eq!(
            state.records().iter().filter(|item| *item == "五").count(),
            1
        );
    }

    #[test]
    fn picking_a_record_searches_that_word() {
        let mut state = SearchState::default();
        state.set_records(["记录甲".to_owned(), "记录乙".to_owned()]);
        state.set_hits(vec![hit("A")]);
        state.pick_word("记录乙");
        assert_eq!(state.keyword(), "记录乙");
        assert!(state.hits().is_empty(), "点击记录后旧结果作废");
        assert_eq!(
            state.take_action(),
            Some(SearchAction::Start("记录乙".to_owned()))
        );
    }

    #[test]
    fn submit_button_starts_a_search_and_is_clickable() {
        fn view(state: &SearchState, _cx: &mut rune::Cx<SearchState>) -> El {
            state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
        }
        let mut rt = rune::Runtime::new(
            SearchState::with_keyword("测试"),
            view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("search-submit").is_some());
        rt.click("search-submit");
        rt.frame(0.1);
        assert_eq!(
            rt.state.take_action(),
            Some(SearchAction::Start("测试".to_owned()))
        );
    }

    #[test]
    fn words_render_and_clicking_searches_the_word() {
        let mut state = SearchState::default();
        state.set_words(vec!["热词甲".to_owned(), "热词乙".to_owned()], false);
        let mut rt = rune::Runtime::new(
            state,
            |state: &SearchState, _cx: &mut rune::Cx<SearchState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("search-words-title").is_some());
        assert!(rt.find("search-word-0").is_some());
        rt.click("search-word-1");
        assert_eq!(rt.state.keyword(), "热词乙");
        assert_eq!(
            rt.state.take_action(),
            Some(SearchAction::Start("热词乙".to_owned()))
        );
    }

    #[test]
    fn zhuyin_toggle_switches_keyboard_layout_and_emits_an_action() {
        let mut state = SearchState::default();
        state.set_words(Vec::new(), true);
        assert!(state.words_suggest());
        let mut rt = rune::Runtime::new(
            state,
            |state: &SearchState, _cx: &mut rune::Cx<SearchState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("search-key-A").is_some());
        rt.click("search-key-zhuyin");
        assert!(rt.state.zhuyin());
        assert_eq!(rt.state.take_action(), Some(SearchAction::Zhuyin(true)));
        rt.frame(0.1);
        assert!(rt.find("search-key-ㄅ").is_some());
        assert!(rt.find("search-key-A").is_none());
    }

    #[test]
    fn records_are_clickable_and_render_when_idle() {
        let mut state = SearchState::default();
        state.set_records(["记录甲".to_owned()]);
        let mut rt = rune::Runtime::new(
            state,
            |state: &SearchState, _cx: &mut rune::Cx<SearchState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("search-records-title").is_some());
        assert!(rt.find("search-record-0").is_some());
        rt.click("search-record-0");
        assert_eq!(rt.state.keyword(), "记录甲");
        assert_eq!(
            rt.state.take_action(),
            Some(SearchAction::Start("记录甲".to_owned()))
        );
    }

    #[test]
    fn wide_view_renders_keyboard_controls_and_character_keys() {
        let state = SearchState::default();
        let mut rt = rune::Runtime::new(
            state,
            |state: &SearchState, _cx: &mut rune::Cx<SearchState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("search-input").is_some());
        assert!(rt.find("search-keyboard").is_some());
        for key in [
            "search-key-A",
            "search-key-0",
            "search-key-backspace",
            "search-key-submit",
        ] {
            assert!(rt.find(key).is_some(), "软键盘应渲染 {key}");
        }
    }
}
