//! `list` 页面：分类下的影片列表。

use pholix_core::model::Vod;
use pholix_ui::ListCursor;
use rune::tok::type_;
use rune::{El, col, text};

/// 列表状态；`title` 用于从分类返回时保持上下文。
#[derive(Debug, Default)]
pub struct ListState {
    title: String,
    items: Vec<Vod>,
    cursor: ListCursor,
}

impl ListState {
    #[must_use]
    pub fn new(title: impl Into<String>, items: Vec<Vod>) -> Self {
        let cursor = ListCursor::new(items.len());
        Self {
            title: title.into(),
            items,
            cursor,
        }
    }

    #[must_use]
    pub fn items(&self) -> &[Vod] {
        &self.items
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

    #[must_use]
    pub fn view(&self, dark: bool) -> El {
        let t = rune::tok::theme(dark);
        let title = if self.title.is_empty() {
            "列表".to_owned()
        } else {
            self.title.clone()
        };
        if self.items.is_empty() {
            return pholix_ui::page(
                &title,
                dark,
                text("该分类没有内容")
                    .key("list-empty")
                    .font(type_::BODY)
                    .color(t.text_secondary),
            );
        }
        let mut rows = col().w_full().gap(4.0);
        for (index, vod) in self.items.iter().enumerate() {
            let label = if vod.vod_name.is_empty() {
                &vod.vod_id
            } else {
                &vod.vod_name
            };
            let label = if vod.vod_remarks.is_empty() {
                label.clone()
            } else {
                format!("{label}  {}", vod.vod_remarks)
            };
            rows = rows.child(pholix_ui::menu_row(
                &label,
                Some(index) == self.cursor.selected(),
                format!("vod-{index}"),
                dark,
            ));
        }
        pholix_ui::page(&title, dark, rows)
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
    fn empty_list_renders_a_hint() {
        let state = ListState::new("空", Vec::new());
        let mut rt = rune::Runtime::new(
            state,
            |state: &ListState, _cx: &mut rune::Cx<ListState>| state.view(true),
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("list-empty").is_some());
    }
}
