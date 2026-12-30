//! 「我的」页面：历史、收藏、内容源、设置四个入口。
//!
//! 顶层导航只留 首页 / 直播 / 我的；搜索由首页搜索入口承担，其余入口收在这里。

use pholix_ui::ListCursor;
use rune::{El, el};

/// 我的页入口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeEntry {
    History,
    Favorites,
    Sources,
    Settings,
}

const ENTRIES: [MeEntry; 4] = [
    MeEntry::History,
    MeEntry::Favorites,
    MeEntry::Sources,
    MeEntry::Settings,
];

impl MeEntry {
    /// 行标题。
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            MeEntry::History => pholix_ui::t!("me.history"),
            MeEntry::Favorites => pholix_ui::t!("me.favorites"),
            MeEntry::Sources => pholix_ui::t!("me.sources"),
            MeEntry::Settings => pholix_ui::t!("me.settings"),
        }
    }

    /// 行键。
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            MeEntry::History => "me-history",
            MeEntry::Favorites => "me-favorites",
            MeEntry::Sources => "me-sources",
            MeEntry::Settings => "me-settings",
        }
    }

    /// 行在列表中的下标。
    #[must_use]
    pub fn index(self) -> usize {
        match self {
            MeEntry::History => 0,
            MeEntry::Favorites => 1,
            MeEntry::Sources => 2,
            MeEntry::Settings => 3,
        }
    }
}

/// 「我的」页概览：三个入口的实时数量。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MeSummary {
    /// 近 60 天的观看记录数。
    pub history: usize,
    /// 收藏总数（点播 + 直播）。
    pub favorites: usize,
    /// 当前启用的内容源数。
    pub sources: usize,
}

/// 我的页状态：焦点与入口摘要。
#[derive(Debug)]
pub struct MeState {
    cursor: ListCursor,
    summary: MeSummary,
}

impl Default for MeState {
    fn default() -> Self {
        Self {
            cursor: ListCursor::new(ENTRIES.len()),
            summary: MeSummary::default(),
        }
    }
}

impl MeState {
    /// 入口行右侧的摘要文案：数量；进入箭头由行组件统一绘制。
    fn entry_value(&self, entry: MeEntry) -> String {
        match entry {
            MeEntry::History => pholix_ui::tf!(
                "me.count_items",
                ("count", &self.summary.history.to_string())
            ),
            MeEntry::Favorites => pholix_ui::tf!(
                "me.count_items",
                ("count", &self.summary.favorites.to_string())
            ),
            MeEntry::Sources => pholix_ui::tf!(
                "me.count_sources",
                ("count", &self.summary.sources.to_string())
            ),
            MeEntry::Settings => String::new(),
        }
    }

    /// 入口行前置矢量图标。
    fn entry_icon(entry: MeEntry, pal: pholix_ui::tv::Palette) -> El {
        let color = pal.ink_muted;
        match entry {
            MeEntry::History => pholix_ui::icons::history(18.0, color),
            MeEntry::Favorites => pholix_ui::icons::star_at(true, color, 17.0),
            MeEntry::Sources => pholix_ui::icons::folder(18.0, color),
            MeEntry::Settings => pholix_ui::icons::sliders(18.0, color),
        }
    }

    /// 刷新入口摘要（打开「我的」或从子页返回时由 app 传入）。
    pub fn set_summary(&mut self, summary: MeSummary) {
        self.summary = summary;
    }

    /// 当前入口摘要。
    #[must_use]
    pub fn summary(&self) -> MeSummary {
        self.summary
    }

    /// 上移一行；到顶返回 `false`。
    pub fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    /// 下移一行；到底返回 `false`。
    pub fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    /// 点击选中第 `index` 行；越界返回 `false`。
    pub fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    /// 当前焦点行。
    #[must_use]
    pub fn selected(&self) -> Option<MeEntry> {
        self.cursor
            .selected()
            .and_then(|index| ENTRIES.get(index).copied())
    }

    /// 当前焦点行的滚动锚点键。
    #[must_use]
    pub fn selection_key(&self) -> Option<String> {
        self.selected()
            .map(|entry| format!("me-row-{}", entry.index()))
    }

    /// 渲染「我的」顶层页。
    #[must_use]
    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        let pal = theme.tv();
        let selected = self.cursor.selected();
        let rows = ENTRIES
            .into_iter()
            .map(|entry| {
                pholix_ui::setting_row_icon(
                    entry.label(),
                    &self.entry_value(entry),
                    Self::entry_icon(entry, pal),
                    selected == Some(entry.index()),
                    pholix_ui::RowTone::Normal,
                    entry.key().to_owned(),
                    theme,
                    pholix_ui::Tap::MeRow(entry.index()),
                )
            })
            .collect();
        pholix_ui::tab_page(
            pholix_ui::t!("me.title"),
            theme,
            el().w_full()
                .max_w(760.0)
                .child(pholix_ui::card_group("me-entries", rows, theme)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(
        state: &(MeState, pholix_ui::Taps),
        _cx: &mut rune::Cx<(MeState, pholix_ui::Taps)>,
    ) -> El {
        state.0.view(&pholix_ui::Theme::new(true, &state.1))
    }

    #[test]
    fn cursor_walks_entries_and_wraps_only_at_ends() {
        let mut state = MeState::default();
        assert_eq!(state.selected(), Some(MeEntry::History));
        assert!(state.move_down());
        assert_eq!(state.selected(), Some(MeEntry::Favorites));
        assert!(state.move_down());
        assert!(state.move_down());
        assert_eq!(state.selected(), Some(MeEntry::Settings));
        assert!(!state.move_down());
        assert!(state.move_up());
        assert_eq!(state.selected(), Some(MeEntry::Sources));
        assert_eq!(state.selection_key().as_deref(), Some("me-row-2"));
    }

    #[test]
    fn rows_render_and_emit_me_row_tap() {
        let state = (MeState::default(), pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, render, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("me-history").is_some());
        assert!(rt.find("me-sources").is_some());
        assert!(rt.find("me-settings").is_some());
        rt.click("me-sources");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::MeRow(2)]);
    }
}
