//! `browse` 页面：站点声明分类的列表与键盘焦点。

use pholix_ui::ListCursor;
use rune::tok::type_;
use rune::{El, col, text};

/// 分类浏览状态；分类字符串来自配置 `Site.categories`。
#[derive(Debug, Default)]
pub struct BrowseState {
    site_name: String,
    categories: Vec<String>,
    cursor: ListCursor,
}

impl BrowseState {
    #[must_use]
    pub fn new(site_name: impl Into<String>, categories: Vec<String>) -> Self {
        let cursor = ListCursor::new(categories.len());
        Self {
            site_name: site_name.into(),
            categories,
            cursor,
        }
    }

    #[must_use]
    pub fn site_name(&self) -> &str {
        &self.site_name
    }

    pub fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    #[must_use]
    pub fn selected(&self) -> Option<&str> {
        self.cursor
            .selected()
            .and_then(|index| self.categories.get(index))
            .map(String::as_str)
    }

    #[must_use]
    pub fn view(&self, dark: bool) -> El {
        let t = rune::tok::theme(dark);
        let title = if self.site_name.is_empty() {
            "分类".to_owned()
        } else {
            format!("分类 · {}", self.site_name)
        };
        if self.categories.is_empty() {
            return pholix_ui::page(
                &title,
                dark,
                text("该站点没有声明分类")
                    .key("browse-empty")
                    .font(type_::BODY)
                    .color(t.text_secondary),
            );
        }
        let mut rows = col().w_full().gap(4.0);
        for (index, category) in self.categories.iter().enumerate() {
            rows = rows.child(pholix_ui::menu_row(
                category,
                Some(index) == self.cursor.selected(),
                format!("category-{index}"),
                dark,
            ));
        }
        pholix_ui::page(&title, dark, rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_tracks_categories() {
        let mut state = BrowseState::new("站", vec!["电影".to_owned(), "剧集".to_owned()]);
        assert_eq!(state.selected(), Some("电影"));
        assert!(state.move_down());
        assert_eq!(state.selected(), Some("剧集"));
        assert!(!state.move_down());
        assert!(state.move_up());
    }
}
