//! `list` 页面：分类下的影片列表。

use pholix_core::model::Vod;
use pholix_ui::ListCursor;
use rune::{El, col, row};

/// 列表状态；`title` 用于从分类返回时保持上下文。
#[derive(Debug, Default)]
pub struct ListState {
    title: String,
    items: Vec<Vod>,
    cursor: ListCursor,
    covers: Vec<Option<rune::Image>>,
    page: u32,
    pages: i64,
}

impl ListState {
    #[must_use]
    pub fn new(title: impl Into<String>, items: Vec<Vod>) -> Self {
        let cursor = ListCursor::new(items.len());
        let covers = vec![None; items.len()];
        Self {
            title: title.into(),
            items,
            cursor,
            covers,
            page: 1,
            pages: 0,
        }
    }

    #[must_use]
    pub fn items(&self) -> &[Vod] {
        &self.items
    }

    /// 追加下一页并保留光标位置。
    pub fn append(&mut self, items: Vec<Vod>) {
        self.items.extend(items);
        self.covers.resize(self.items.len(), None);
        self.cursor.reset(self.items.len());
    }

    /// 收下第 `index` 部影片的封面；越界或已换批时忽略。
    pub fn set_cover(&mut self, index: usize, cover: rune::Image) -> bool {
        let Some(slot) = self.covers.get_mut(index) else {
            return false;
        };
        *slot = Some(cover);
        true
    }

    /// 记录已加载页与站点声明的总页数；`pages <= 0` 表示未知。
    pub fn set_pages(&mut self, page: u32, pages: i64) {
        self.page = page;
        self.pages = pages;
    }

    /// 是否还有下一页；未知总页数时一直认为有。
    #[must_use]
    pub fn has_more(&self) -> bool {
        self.pages <= 0 || i64::from(self.page) < self.pages
    }

    pub fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    #[must_use]
    pub fn selected(&self) -> Option<&Vod> {
        self.cursor
            .selected()
            .and_then(|index| self.items.get(index))
    }

    /// 当前选中行的元素键；页面滚动到它保证遥控器选中项可见。
    #[must_use]
    pub fn selection_key(&self) -> Option<String> {
        self.cursor.selected().map(|index| format!("vod-{index}"))
    }

    #[must_use]
    /// 点击选中；越界返回 `false`。
    pub fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    /// 当前选中项下标。
    #[must_use]
    pub fn selected_index(&self) -> Option<usize> {
        self.cursor.selected()
    }

    /// 列表内容区（海报网格 + 加载更多 / 空态），不含页头；首页分类标签直接内嵌它。
    #[must_use]
    pub fn body(&self, theme: &pholix_ui::Theme) -> El {
        if self.items.is_empty() {
            return pholix_ui::empty_state(
                pholix_ui::EmptyState {
                    key: "list-empty",
                    icon: "▤",
                    title: pholix_ui::t!("list.empty_title"),
                    description: pholix_ui::t!("list.empty_desc"),
                    hint: pholix_ui::t!("list.empty"),
                    danger: false,
                },
                Vec::new(),
                theme,
            );
        }
        let columns = pholix_ui::responsive::current_columns();
        let cards = self
            .items
            .iter()
            .enumerate()
            .map(|(index, vod)| {
                let name = if vod.vod_name.is_empty() {
                    vod.vod_id.clone()
                } else {
                    vod.vod_name.clone()
                };
                let key = format!("vod-{index}");
                pholix_ui::vod_card(
                    pholix_ui::PosterCard {
                        title: &name,
                        remark: Some(&vod.vod_remarks),
                        year: Some(&vod.vod_year),
                        site: None,
                        cover: self.covers.get(index).and_then(Option::as_ref),
                    },
                    Some(index) == self.cursor.selected(),
                    key,
                    theme,
                    pholix_ui::Tap::List(index),
                )
            })
            .collect();
        let mut body = col()
            .w_full()
            .gap(16.0)
            .child(pholix_ui::poster_grid(cards, columns));
        if self.has_more() {
            body = body.child(row().w_full().justify_center().child(pholix_ui::tap_button(
                pholix_ui::t!("list.more"),
                "list-more".to_owned(),
                theme,
                pholix_ui::Tap::ListMore,
            )));
        }
        body
    }

    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        let mut title = if self.title.is_empty() {
            pholix_ui::t!("list.title").to_owned()
        } else {
            self.title.clone()
        };
        if self.pages > 0 {
            title = format!("{title} · {}/{}", self.page, self.pages);
        }
        pholix_ui::page(&title, theme, self.body(theme))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    fn vod(name: &str) -> Vod {
        Vod {
            vod_id: name.to_owned(),
            vod_name: name.to_owned(),
            ..Vod::default()
        }
    }

    #[test]
    fn selection_tracks_items() {
        let mut state = ListState::new("电影", vec![vod("A"), vod("B")]);
        assert_eq!(state.selected().unwrap().vod_name, "A");
        assert!(state.move_down());
        assert_eq!(state.selected().unwrap().vod_name, "B");
        assert!(!state.move_down());
    }

    #[test]
    fn append_keeps_cursor_and_tracks_pages() {
        let mut state = ListState::new("电影", vec![vod("A"), vod("B")]);
        state.set_pages(1, 2);
        assert!(state.move_down());
        assert!(state.has_more());
        state.append(vec![vod("C")]);
        assert_eq!(state.selected().unwrap().vod_name, "B");
        state.set_pages(2, 2);
        assert!(!state.has_more());
        assert_eq!(state.items().len(), 3);
    }

    #[test]
    fn more_row_shows_while_pages_remain_and_queues_a_tap() {
        fn view(
            state: &(ListState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(ListState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1))
        }
        let mut list = ListState::new("电影", vec![vod("A")]);
        list.set_pages(1, 2);
        let state = (list, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("list-more").is_some());
        rt.click("list-more");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::ListMore]);
        let mut last = ListState::new("电影", vec![vod("A")]);
        last.set_pages(2, 2);
        let mut rt = rune::Runtime::new(
            (last, pholix_ui::Taps::new()),
            view,
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("list-more").is_none(), "最后一页不再显示加载行");
    }

    #[test]
    fn covers_render_and_out_of_range_updates_are_ignored() {
        use std::sync::Arc;
        const PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15,
            0, 1, 5, 1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        let cover = rune::ImageCache::new(Arc::new(|| {})).load(PNG);
        let mut state = ListState::new("电影", vec![vod("A")]);
        assert!(!state.set_cover(2, cover.clone()));
        assert!(state.set_cover(0, cover));
        state.append(vec![vod("B")]);
        assert_eq!(state.items().len(), 2);
        let mut rt = rune::Runtime::new(
            state,
            |state: &ListState, _cx: &mut rune::Cx<ListState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("vod-0-cover").is_some());
        assert!(rt.find("vod-1-cover").is_none());
    }

    #[test]
    fn empty_list_renders_a_hint() {
        let state = ListState::new("空", Vec::new());
        let mut rt = rune::Runtime::new(
            state,
            |state: &ListState, _cx: &mut rune::Cx<ListState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("list-empty").is_some());
    }
}
