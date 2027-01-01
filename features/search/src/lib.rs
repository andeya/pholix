//! `search` 页面：关键词输入、TV 软键盘、搜索记录与跨站结果列表。
//!
//! 不自己发请求；搜索与打开结果通过 [`SearchAction`] 交回 app。
//! 键盘与记录点击在页面内部直接改输入框，再排一个 `Start` 动作。

use pholix_core::model::{Site, Vod};
use pholix_ui::ListCursor;
use rune::{Align, El, Key, KeyEvent, TextEdit, Tx, col, el, row, text, text_input};

/// 关键词上限：20 个字符（`length() > 19` 拒绝继续输入）。
const MAX_KEYWORD_CHARS: usize = 20;
/// 搜索记录上限：最近 9 条，去重后置顶。
pub const MAX_RECORDS: usize = 9;
/// TV 软键盘字符：A–Z + 0–9（TV 默认英文键盘）。
const KEYBOARD_CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
/// 注音键盘字符：37 个注音符号 + 0–9。
const ZHUYIN_CHARS: &str =
    "ㄅㄆㄇㄈㄉㄊㄋㄌㄍㄎㄏㄐㄑㄒㄓㄔㄕㄖㄗㄘㄙㄧㄨㄩㄚㄛㄜㄝㄞㄟㄠㄡㄢㄣㄤㄥㄦ0123456789";

/// 一条跨站搜索结果。
///
/// 同一片名在多个站点命中时合并为一条，`site` 保留首个片源，`sources` 记录可用片源数。
#[derive(Debug, Clone)]
pub struct SearchHit {
    pub site: Site,
    pub vod: Vod,
    pub sources: usize,
}

/// 页面交给 app 的动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchAction {
    /// 开始按关键词搜索。
    Start(String),
    /// 打开第几条结果。
    Open(usize),
    /// 切换注音键盘并持久化。
    Zhuyin(bool),
}

/// 搜索页状态。
#[derive(Debug)]
pub struct SearchState {
    input: TextEdit,
    hits: Vec<SearchHit>,
    /// 结果封面：按 [`title_key`] 索引，跨站合并与排序后仍对得上。
    covers: std::collections::HashMap<String, rune::Image>,
    cursor: ListCursor,
    action: Option<SearchAction>,
    loading: bool,
    /// 当前结果对应的关键词；`None` 表示结果由外部直接塞入（测试/旧路径）。
    searched: Option<String>,
    /// 搜索记录（最多 9 条、新的在前）。
    records: Vec<String>,
    /// 热词（输入为空）或联想词（输入非空）。
    words: Vec<String>,
    /// 当前 `words` 是否为联想词（true）还是热词（false）。
    words_suggest: bool,
    /// 注音键盘开关。
    zhuyin: bool,
    /// 已收藏作品的作品键；结果卡片左上角五角星按它显示实心/空心。
    favorites: std::collections::HashSet<String>,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            input: TextEdit::new(""),
            hits: Vec::new(),
            covers: std::collections::HashMap::new(),
            cursor: ListCursor::new(0),
            action: None,
            loading: false,
            searched: None,
            records: Vec::new(),
            words: Vec::new(),
            words_suggest: false,
            zhuyin: false,
            favorites: std::collections::HashSet::new(),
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

    /// 更新已收藏作品键（宿主在打开搜索或收藏变化后同步）。
    pub fn set_favorites(&mut self, keys: impl IntoIterator<Item = String>) {
        self.favorites = keys.into_iter().collect();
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

    /// 记一条搜索记录：去重、置顶、截到 9 条。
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
        self.covers.clear();
        self.cursor = ListCursor::new(0);
    }

    /// 用新结果替换列表：同名跨站命中合并为一条并累计片源数，
    /// 精确匹配关键词的片名排在前面；光标回到第一条。
    pub fn set_hits(&mut self, hits: Vec<SearchHit>) {
        self.hits.clear();
        self.covers.clear();
        self.merge_hits(hits);
        self.sort_hits();
        self.cursor = ListCursor::new(self.hits.len());
        self.loading = false;
    }

    /// 追加流式搜索的一批结果：同名合并进已有条目，尽量保持当前选中的片名。
    pub fn append_hits(&mut self, hits: Vec<SearchHit>) {
        let selected = self.selected().map(|hit| hit.vod.vod_name.clone());
        self.merge_hits(hits);
        self.sort_hits();
        let index = selected
            .and_then(|name| self.hits.iter().position(|hit| hit.vod.vod_name == name))
            .or(self.cursor.selected())
            .unwrap_or(0);
        self.cursor = ListCursor::new(self.hits.len());
        if !self.hits.is_empty() {
            self.cursor.select(index.min(self.hits.len() - 1));
        }
    }

    /// 所有站点都返回（或达到等待上限）：停止「仍在搜索」状态。
    pub fn finish_search(&mut self) {
        self.loading = false;
    }

    /// 是否仍在等待搜索结果（已有部分结果时仍为 `true`）。
    #[must_use]
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// 当前 `searched` 是否对应 `keyword`（用于丢弃过期流式结果）。
    #[must_use]
    pub fn is_query(&self, keyword: &str) -> bool {
        self.searched.as_deref() == Some(keyword)
    }

    fn merge_hits(&mut self, hits: Vec<SearchHit>) {
        // 先按归一化片名分桶，避免每条新结果都全量重算已有条目的 title_key。
        let mut by_key: std::collections::HashMap<String, Vec<usize>> =
            std::collections::HashMap::new();
        for (index, existing) in self.hits.iter().enumerate() {
            let key = pholix_core::work::title_key(&existing.vod.vod_name);
            if !key.is_empty() {
                by_key.entry(key).or_default().push(index);
            }
        }
        for mut hit in hits {
            hit.sources = hit.sources.max(1);
            let key = pholix_core::work::title_key(&hit.vod.vod_name);
            let year = pholix_core::work::year(&hit.vod);
            let matched = by_key.get(&key).and_then(|candidates| {
                candidates.iter().copied().find(|&index| {
                    pholix_core::work::years_compatible(
                        pholix_core::work::year(&self.hits[index].vod),
                        year,
                    )
                })
            });
            if let Some(index) = matched {
                let primary = &mut self.hits[index];
                primary.sources += hit.sources;
                if pholix_core::work::merge_vod(&mut primary.vod, &hit.vod) {
                    primary.site = hit.site;
                }
                continue;
            }
            let index = self.hits.len();
            self.hits.push(hit);
            if !key.is_empty() {
                by_key.entry(key).or_default().push(index);
            }
        }
    }

    fn sort_hits(&mut self) {
        let keyword = self
            .searched
            .as_deref()
            .unwrap_or_else(|| self.input.text.trim());
        let keyword = pholix_core::work::title_key(keyword);
        if keyword.is_empty() {
            return;
        }
        // 关键词只归一化一次，每条结果的排序键也只算一次。
        self.hits.sort_by_cached_key(|hit| {
            title_rank_key(&pholix_core::work::title_key(&hit.vod.vod_name), &keyword)
        });
    }

    #[must_use]
    pub fn hits(&self) -> &[SearchHit] {
        &self.hits
    }

    /// 写入一条结果的封面（键为 [`title_key`]）；合并/排序不改变命中键。
    pub fn set_cover(&mut self, key: &str, cover: rune::Image) {
        self.covers.insert(key.to_owned(), cover);
    }

    /// 该键是否已有封面（入队去重，避免重复下载）。
    #[must_use]
    pub fn has_cover(&self, key: &str) -> bool {
        self.covers.contains_key(key)
    }

    /// 一条结果的封面；没有时为 `None`（卡片显示占位）。
    #[must_use]
    pub fn cover_for(&self, name: &str) -> Option<&rune::Image> {
        self.covers.get(&title_key(name))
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

    /// 「搜索」按钮、输入法搜索键与软键盘搜索键：按输入框里的关键词发起搜索，返回是否发起。
    ///
    /// 结果已经是这个词时也重新搜索，不替用户打开某条结果：这几个键都只说了「搜」，
    /// 而触屏上没有可见的选中项，打开一条用户没点的结果只会像是按错了。
    /// 同一次搜索还在等首批结果时不重复发起。
    fn submit(&mut self) -> bool {
        if self.loading && self.searched.as_deref() == Some(self.keyword()) {
            return false;
        }
        let keyword = self.keyword().to_owned();
        if keyword.is_empty() {
            return false;
        }
        self.action = Some(SearchAction::Start(keyword));
        true
    }

    /// 遥控器/键盘的确认键（焦点不在输入框时）：结果对应当前关键词就打开选中的那条，
    /// 否则按 [`Self::submit`] 搜索。返回是否产生了动作。
    pub fn activate(&mut self) -> bool {
        if self.results_current() {
            self.action = Some(SearchAction::Open(self.cursor.index()));
            return true;
        }
        self.submit()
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

    /// 点击记录/热词：填入关键词并立即发起搜索。
    fn pick_word(&mut self, word: &str) {
        let word = word.trim();
        if word.is_empty() {
            return;
        }
        self.set_input(word);
        self.hits.clear();
        self.covers.clear();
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

    /// 在光标处插入一个字符；超过 20 个字符拒绝。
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

    /// 删除光标前一个字符。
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

    /// 光标左/右移一个字符。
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

    /// 输入框与内容同页：桌面搜索框在上、结果铺满内容区；手机单栏；
    /// 只有没有系统输入法的电视大屏才并排显示自绘软键盘。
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
        let in_app_keyboard = pholix_ui::responsive::needs_soft_keyboard();
        let field = self.input_field::<S>(pal, access, in_app_keyboard);
        let submit = el()
            .key("search-submit")
            .h(36.0)
            .px(16.0)
            .radius(pholix_ui::tv::RADIUS_ITEM)
            .hit_slop(pholix_ui::tv::touch_slop(36.0))
            .fill(pal.primary)
            .hover(rune::Color::WHITE.alpha(0.14))
            .press(rune::Color::BLACK.alpha(0.12))
            .press_scale(pholix_ui::tv::PRESS_SCALE_SOFT)
            .center()
            .role("button")
            .label(pholix_ui::t!("search.title"))
            .child(
                text(pholix_ui::t!("search.title"))
                    .font(rune::TextStyle::new(14.0, 700.0))
                    .color(pal.on_primary)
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
            .max_w(760.0)
            .h(52.0)
            .px(16.0)
            .gap(12.0)
            .items_center()
            .radius(pholix_ui::tv::RADIUS_CARD)
            .continuous_corners()
            .fill(pal.fill_normal)
            .hover(pal.fill_hover)
            .border(1.0, pal.stroke_control)
            .child(pholix_ui::icons::search(18.0, pal.ink_muted))
            .child(field)
            .child(submit);
        let results = self.results_view::<S>(theme, access);
        if compact {
            return pholix_ui::tab_page(
                pholix_ui::t!("search.title"),
                theme,
                col().w_full().gap(12.0).child(search_bar).child(results),
            );
        }
        if in_app_keyboard {
            let left = col()
                .w(316.0)
                .gap(12.0)
                .child(search_bar)
                .child(self.keyboard_view::<S>(theme, access));
            let right = col().grow(1.0).min_w(0.0).child(results);
            return pholix_ui::tab_page(
                pholix_ui::t!("search.title"),
                theme,
                row()
                    .w_full()
                    .gap(24.0)
                    .items_start()
                    .child(left)
                    .child(right),
            );
        }
        // 桌面/Web：有实体键盘，不占一栏放软键盘；搜索框全宽，结果按设备列数铺满。
        pholix_ui::tab_page(
            pholix_ui::t!("search.title"),
            theme,
            col().w_full().gap(16.0).child(search_bar).child(results),
        )
    }

    /// 搜索输入框：有系统输入法的端用可编辑的 `text_input`；
    /// 电视大屏没有系统输入法，输入框只负责展示文字（文字由页面内软键盘写入），
    /// 避免点按聚焦时触发 Android 系统 IME 盖住自绘软键盘。
    fn input_field<S: 'static>(
        &self,
        pal: pholix_ui::tv::Palette,
        access: fn(&mut S) -> Option<&mut Self>,
        in_app_keyboard: bool,
    ) -> El {
        let style = pholix_ui::tv::setting_style().lh(26.0);
        if in_app_keyboard {
            let empty = self.input.text.is_empty();
            let label = if empty {
                pholix_ui::t!("search.placeholder").to_owned()
            } else {
                self.input.text.clone()
            };
            return text(label)
                .key("search-input")
                .grow(1.0)
                .min_w(0.0)
                .font(style)
                .color(if empty { pal.ink_faint } else { pal.ink })
                .max_lines(1);
        }
        text_input(&self.input, style)
            .key("search-input")
            .single_line()
            // 输入框撑到 44pt 触控高度后，提示文案/光标/选区的垂直位置由 align_y 居中，
            // 否则默认顶对齐会让占位文案明显偏上。
            .align_y(Align::Center)
            .min_h(pholix_ui::tv::TOUCH_MIN)
            .grow(1.0)
            .label(pholix_ui::t!("search.placeholder"))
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
            })
    }

    /// 右侧内容：加载中 / 当前结果 / 搜索记录与提示。
    fn results_view<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        let pal = theme.tv();
        if self.loading && self.hits.is_empty() {
            return row()
                .w_full()
                .items_center()
                .gap(12.0)
                .child(pholix_ui::loading_indicator(theme))
                .child(
                    text(pholix_ui::t!("search.loading"))
                        .key("search-loading")
                        .grow(1.0)
                        .wrap()
                        .font(pholix_ui::tv::label_style())
                        .color(pal.ink_muted),
                );
        }
        if self.results_current() {
            let view = self.hits_view(theme);
            return if self.loading {
                view.child(
                    text(pholix_ui::t!("search.loading_more"))
                        .key("search-loading-more")
                        .w_full()
                        .wrap()
                        .font(pholix_ui::tv::label_style())
                        .color(pal.ink_muted),
                )
            } else {
                view
            };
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
        if self.records.is_empty() && self.words.is_empty() {
            rows = rows.child(
                text(pholix_ui::t!("search.help"))
                    .key("search-help")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            );
        }
        rows
    }

    fn hits_view(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let mut cards = Vec::new();
        for (index, hit) in self.hits.iter().enumerate() {
            let name = if hit.vod.vod_name.is_empty() {
                hit.vod.vod_id.as_str()
            } else {
                hit.vod.vod_name.as_str()
            };
            // 用户眼里是「几个片源」，不是站点名：单源不标角标，多源标片源数。
            let source_label = (hit.sources > 1)
                .then(|| pholix_ui::tf!("search.sources", ("count", &hit.sources)));
            let favorite = self
                .favorites
                .contains(&pholix_core::browse::work_key(&hit.vod));
            cards.push(pholix_ui::vod_card(
                pholix_ui::PosterCard {
                    title: name,
                    remark: Some(&hit.vod.vod_remarks),
                    year: Some(&hit.vod.vod_year),
                    site: source_label.as_deref(),
                    time: None,
                    cover: self.cover_for(name),
                    delete: None,
                    favorite: Some(favorite),
                    favorite_tap: Some(pholix_ui::Tap::CardFavorite(index)),
                    long_press: Some(pholix_ui::Tap::GlobalSearch(index)),
                    play_tap: Some(pholix_ui::Tap::CardPlay(index)),
                },
                self.cursor.selected() == Some(index),
                format!("search-{index}"),
                theme,
                pholix_ui::Tap::Search(index),
            ));
        }
        let count = pholix_ui::tf!("search.results_count", ("count", &self.hits.len()));
        let columns = pholix_ui::responsive::current_columns();
        col()
            .w_full()
            .gap(12.0)
            .child(
                text(count)
                    .key("search-results-count")
                    .w_full()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            )
            .child(pholix_ui::poster_grid(cards, columns))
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

    /// TV 软键盘：控制行 + 7 列字符网格。
    fn keyboard_view<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        access: fn(&mut S) -> Option<&mut Self>,
    ) -> El {
        // 电视 1080p 横屏可用高度有限：控制键压成一行、字符网格 8 列 5 行，
        // 整块软键盘（228dp）能放进搜索栏下方，底行字符不会被截在屏外。
        let mut controls = row().w_full().flex_wrap().gap(4.0);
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
            .child(pholix_ui::grid_of(keys, 8, 8.0))
    }
}

/// 搜索记录标签：`selector_item_round` 的圆角胶囊。
fn search_chip(label: &str, key: String, theme: &pholix_ui::Theme) -> El {
    let pal = theme.tv();
    el().key(key)
        .h(36.0)
        .px(16.0)
        .radius(pholix_ui::tv::RADIUS_PILL)
        .hit_slop(pholix_ui::tv::touch_slop(36.0))
        .fill(pal.fill_normal)
        .hover(pal.fill_hover)
        .press(pal.fill_active)
        .press_scale(pholix_ui::tv::PRESS_SCALE_SOFT)
        .border(1.0, pal.stroke_control)
        .center()
        .role("button")
        .label(label.to_owned())
        .child(
            text(label.to_owned())
                .font(pholix_ui::tv::label_style())
                .color(pal.ink)
                .max_lines(1),
        )
}

/// 软键盘单键：34dp 高，圆角胶囊底色。
fn search_key<S: 'static>(
    label: &str,
    key: String,
    theme: &pholix_ui::Theme,
    access: fn(&mut S) -> Option<&mut SearchState>,
    action: impl Fn(&mut SearchState, &mut Tx) + 'static,
) -> El {
    let pal = theme.tv();
    el().key(key)
        .h(36.0)
        .min_w(34.0)
        .px(if label.chars().count() > 1 { 8.0 } else { 0.0 })
        .radius(pholix_ui::tv::RADIUS_ITEM)
        .hit_slop(pholix_ui::tv::touch_slop(36.0))
        .fill(pal.fill_normal)
        .hover(pal.fill_hover)
        .border(1.0, pal.stroke_control)
        .center()
        .role("button")
        .label(label.to_owned())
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

/// 跨站合并键：与作品身份同一口径（全角半角、空白与常见标点归一、小写）。
/// app 的搜索封面也用它做槽位键，保证合并与排序后仍对得上。
pub fn title_key(name: &str) -> String {
    pholix_core::work::title_key(name)
}

/// 关键词命中排序：完全匹配 0、包含 1、其余 2；两者均为 [`title_key`] 归一化结果。
fn title_rank_key(name: &str, keyword: &str) -> u8 {
    if name == keyword {
        0
    } else if name.contains(keyword) {
        1
    } else {
        2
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
            sources: 1,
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
    fn activate_opens_the_selected_hit() {
        let mut state = SearchState::default();
        state.set_hits(vec![hit("A"), hit("B")]);
        assert!(state.move_down());
        assert!(state.activate());
        assert_eq!(state.take_action(), Some(SearchAction::Open(1)));
        assert_eq!(
            state.selected().map(|hit| hit.vod.vod_name.as_str()),
            Some("B")
        );
    }

    #[test]
    fn activate_searches_when_no_result_matches_the_keyword() {
        let mut state = SearchState::default();
        state.begin_search("旧词");
        state.set_hits(vec![hit("A")]);
        state.set_input("英雄");
        assert!(state.activate());
        assert_eq!(
            state.take_action(),
            Some(SearchAction::Start("英雄".to_owned()))
        );
    }

    #[test]
    fn submit_researches_even_when_results_are_current() {
        let mut state = SearchState::default();
        state.begin_search("测试");
        state.set_hits(vec![hit("A")]);
        assert!(state.submit());
        assert_eq!(
            state.take_action(),
            Some(SearchAction::Start("测试".to_owned())),
            "「搜索」只做搜索，不替用户打开某条结果"
        );
    }

    #[test]
    fn duplicate_titles_across_sites_merge_into_one_entry() {
        let mut state = SearchState::default();
        state.begin_search("剧名");
        let first = SearchHit {
            site: Site {
                key: "a".to_owned(),
                name: "甲站".to_owned(),
                ..Site::default()
            },
            vod: Vod {
                vod_name: "剧名".to_owned(),
                vod_pic: "a.jpg".to_owned(),
                ..Vod::default()
            },
            sources: 1,
        };
        let second = SearchHit {
            site: Site {
                key: "b".to_owned(),
                name: "乙站".to_owned(),
                ..Site::default()
            },
            vod: Vod {
                vod_name: " 剧名 ".to_owned(),
                vod_remarks: "HD".to_owned(),
                ..Vod::default()
            },
            sources: 1,
        };
        state.set_hits(vec![first, second]);
        assert_eq!(state.hits().len(), 1, "跨站同名结果应合并");
        let merged = &state.hits()[0];
        assert_eq!(merged.site.key, "a", "保留首个片源");
        assert_eq!(merged.sources, 2);
        assert_eq!(merged.vod.vod_pic, "a.jpg", "保留主结果已有字段");
        assert_eq!(merged.vod.vod_remarks, "HD", "补齐主结果缺失字段");
    }

    #[test]
    fn same_title_with_conflicting_years_stays_separate() {
        let mut state = SearchState::default();
        state.begin_search("剧名");
        let make = |site: &str, year: &str| SearchHit {
            site: Site {
                key: site.to_owned(),
                name: site.to_owned(),
                ..Site::default()
            },
            vod: Vod {
                vod_name: "剧名".to_owned(),
                vod_year: year.to_owned(),
                ..Vod::default()
            },
            sources: 1,
        };
        state.set_hits(vec![make("a", "2020"), make("b", "2024")]);
        assert_eq!(state.hits().len(), 2, "不同年份的同名作品分开");
        state.append_hits(vec![make("c", "")]);
        assert_eq!(state.hits()[0].sources, 2, "缺年份的来源并入已有作品");
    }

    #[test]
    fn richer_hit_becomes_the_primary_source() {
        let mut state = SearchState::default();
        state.begin_search("剧名");
        let bare = SearchHit {
            site: Site {
                key: "a".to_owned(),
                name: "甲站".to_owned(),
                ..Site::default()
            },
            vod: Vod {
                vod_name: "剧名".to_owned(),
                ..Vod::default()
            },
            sources: 1,
        };
        let rich = SearchHit {
            site: Site {
                key: "b".to_owned(),
                name: "乙站".to_owned(),
                ..Site::default()
            },
            vod: Vod {
                vod_name: "剧名".to_owned(),
                vod_pic: "b.jpg".to_owned(),
                vod_remarks: "HD".to_owned(),
                vod_actor: "主演".to_owned(),
                ..Vod::default()
            },
            sources: 1,
        };
        state.set_hits(vec![bare, rich]);
        assert_eq!(state.hits().len(), 1);
        let merged = &state.hits()[0];
        assert_eq!(merged.site.key, "b", "更全的来源成为主条目");
        assert_eq!(merged.vod.vod_pic, "b.jpg");
        assert_eq!(merged.sources, 2);
    }

    #[test]
    fn append_hits_merges_and_keeps_manual_selection() {
        let mut state = SearchState::default();
        state.begin_search("剧名");
        state.set_hits(vec![hit("剧名"), hit("另一部")]);
        assert!(state.move_down());
        assert_eq!(
            state.selected().map(|hit| hit.vod.vod_name.as_str()),
            Some("另一部")
        );
        state.append_hits(vec![SearchHit {
            site: Site {
                key: "b".to_owned(),
                name: "乙站".to_owned(),
                ..Site::default()
            },
            vod: Vod {
                vod_name: "剧名".to_owned(),
                ..Vod::default()
            },
            sources: 1,
        }]);
        assert_eq!(state.hits().len(), 2);
        assert_eq!(state.hits()[0].sources, 2);
        assert_eq!(
            state.selected().map(|hit| hit.vod.vod_name.as_str()),
            Some("另一部"),
            "追加批次不应打断用户当前选择"
        );
    }

    #[test]
    fn submit_is_ignored_while_the_same_query_is_loading() {
        let mut state = SearchState::default();
        state.begin_search("剧名");
        state.submit();
        assert_eq!(state.take_action(), None, "等待首批结果时不重复搜索");
    }

    #[test]
    fn streaming_hits_render_before_done() {
        fn render(state: SearchState) -> rune::Runtime<SearchState> {
            let mut rt = rune::Runtime::new(
                state,
                |state: &SearchState, _cx: &mut rune::Cx<SearchState>| {
                    state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
                },
                (960.0, 600.0),
                rune::Env::new(true, 2.0),
            );
            rt.frame(0.0);
            rt
        }
        let mut state = SearchState::default();
        state.begin_search("剧名");
        let mut rt = render(state);
        assert!(rt.find("search-loading").is_some());
        assert!(rt.find("search-0").is_none());

        let mut state = std::mem::take(&mut rt.state);
        state.append_hits(vec![hit("剧名")]);
        let mut rt = render(state);
        assert!(rt.find("search-0").is_some(), "首批结果应先上屏");
        assert!(
            rt.find("search-loading-more").is_some(),
            "仍有关键词在搜索时应提示继续加载"
        );

        let mut state = std::mem::take(&mut rt.state);
        state.finish_search();
        let rt = render(state);
        assert!(rt.find("search-loading-more").is_none());
        assert!(rt.find("search-0").is_some());
    }

    #[test]
    fn exact_title_matches_rank_before_partial_matches() {
        let mut state = SearchState::default();
        state.begin_search("三体");
        state.set_hits(vec![hit("三体 第二季"), hit("三体")]);
        let titles: Vec<&str> = state
            .hits()
            .iter()
            .map(|hit| hit.vod.vod_name.as_str())
            .collect();
        assert_eq!(titles, ["三体", "三体 第二季"]);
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
    fn editing_after_results_searches_the_new_keyword() {
        let mut state = SearchState::default();
        state.begin_search("测试");
        state.set_hits(vec![hit("A")]);
        state.type_char('2');
        assert!(state.submit());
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
    fn submit_button_researches_when_results_are_already_showing() {
        fn view(state: &SearchState, _cx: &mut rune::Cx<SearchState>) -> El {
            state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
        }
        let mut state = SearchState::default();
        state.begin_search("测试");
        state.set_hits(vec![hit("A"), hit("B")]);
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        rt.click("search-submit");
        rt.frame(0.1);
        assert_eq!(
            rt.state.take_action(),
            Some(SearchAction::Start("测试".to_owned())),
            "结果页上再点「搜索」仍是搜索，不是打开选中的结果"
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

    /// TV 软键盘是独立视图（只在 Android 大屏渲染）：单测直接挂它验证按键逻辑。
    fn keyboard_runtime(state: SearchState) -> rune::Runtime<SearchState> {
        rune::Runtime::new(
            state,
            |state: &SearchState, _cx: &mut rune::Cx<SearchState>| {
                let theme = pholix_ui::Theme::new(true, &pholix_ui::Taps::new());
                state.keyboard_view::<SearchState>(&theme, |state| Some(state))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        )
    }

    #[test]
    fn zhuyin_toggle_switches_keyboard_layout_and_emits_an_action() {
        let mut state = SearchState::default();
        state.set_words(Vec::new(), true);
        assert!(state.words_suggest());
        let mut rt = keyboard_runtime(state);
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
    fn tv_input_field_is_display_only_so_system_ime_stays_closed() {
        fn tv_field_view(state: &SearchState, _cx: &mut rune::Cx<SearchState>) -> El {
            let theme = pholix_ui::Theme::new(true, &pholix_ui::Taps::new());
            state.input_field::<SearchState>(theme.tv(), |state| Some(state), true)
        }
        let state = SearchState::default();
        let mut rt = rune::Runtime::new(
            state,
            tv_field_view,
            (300.0, 48.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("search-input").is_some());
        // 只读展示框不接收系统键盘输入，避免 Android 在电视模式弹出系统 IME。
        rt.click("search-input");
        rt.frame(0.1);
        rt.key(KeyEvent {
            key: Key::Text("x".to_owned()),
            mods: Default::default(),
        });
        rt.frame(0.2);
        assert!(
            rt.state.input.text.is_empty(),
            "只读展示框不应被系统键盘改写"
        );
        // 页面内软键盘写入的文字照常显示。
        rt.state.type_char('A');
        rt.frame(0.3);
        assert_eq!(rt.state.input.text, "A");
    }

    #[test]
    fn desktop_view_hides_the_tv_keyboard_and_shows_result_count() {
        let mut state = SearchState::default();
        state.set_hits(vec![hit("A"), hit("B")]);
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
        assert!(
            rt.find("search-keyboard").is_none(),
            "桌面有实体键盘，不应渲染 TV 软键盘"
        );
        assert!(rt.find("search-results-count").is_some());
        assert!(rt.find("search-0").is_some());
    }

    #[test]
    fn tv_keyboard_fits_a_1080p_tv_without_clipping_the_last_rows() {
        // 电视横屏（411dp 高）里搜索栏下方可用约 244dp；软键盘整体必须放得下。
        let state = SearchState::default();
        let mut rt = rune::Runtime::new(
            state,
            |state: &SearchState, _cx: &mut rune::Cx<SearchState>| {
                let theme = pholix_ui::Theme::new(true, &pholix_ui::Taps::new());
                state.keyboard_view::<SearchState>(&theme, |state| Some(state))
            },
            (316.0, 244.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        for key in ["search-key-submit", "search-key-A", "search-key-9"] {
            let (_, y) = rt.find(key).unwrap_or_else(|| panic!("软键盘应渲染 {key}"));
            assert!(y < 244.0, "{key} 应完整落在 244dp 可用高度内，实际 y={y}");
        }
    }

    #[test]
    fn tv_keyboard_renders_character_and_control_keys() {
        let mut rt = keyboard_runtime(SearchState::default());
        rt.frame(0.0);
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
