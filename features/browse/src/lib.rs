//! `browse` 页面：站点分类的列表与键盘焦点。
//!
//! 分类来自站点首页载荷的 `class`；`type_id` 是请求分类内容的参数，
//! `type_name` 只用于显示。

use pholix_core::model::Category;
use pholix_ui::ListCursor;
use rune::tok::type_;
use rune::{El, col, text};

/// 分类浏览状态。
#[derive(Debug, Default)]
pub struct BrowseState {
    site_name: String,
    categories: Vec<Category>,
    cursor: ListCursor,
}

impl BrowseState {
    /// 只用名字构造分类（保留 2.3 的调用方式，`type_id` 与名字相同）。
    #[must_use]
    pub fn new(site_name: impl Into<String>, categories: Vec<String>) -> Self {
        let categories = categories
            .into_iter()
            .map(|name| Category {
                type_id: name.clone(),
                type_name: name,
                ..Category::default()
            })
            .collect();
        Self::with_categories(site_name, categories)
    }

    #[must_use]
    pub fn with_categories(site_name: impl Into<String>, categories: Vec<Category>) -> Self {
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

    #[must_use]
    pub fn categories(&self) -> &[Category] {
        &self.categories
    }

    pub fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    #[must_use]
    pub fn selected(&self) -> Option<&Category> {
        self.cursor
            .selected()
            .and_then(|index| self.categories.get(index))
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
            let label = if category.type_name.is_empty() {
                &category.type_id
            } else {
                &category.type_name
            };
            rows = rows.child(pholix_ui::menu_row(
                label,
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
    #![allow(clippy::unwrap_used, reason = "测试断言用 unwrap 失败即失败")]

    use super::*;

    #[test]
    fn selection_tracks_categories() {
        let mut state = BrowseState::new("站", vec!["电影".to_owned(), "剧集".to_owned()]);
        assert_eq!(state.selected().unwrap().type_id, "电影");
        assert!(state.move_down());
        assert_eq!(state.selected().unwrap().type_name, "剧集");
        assert!(!state.move_down());
        assert!(state.move_up());
    }

    #[test]
    fn ids_and_names_are_separate() {
        let state = BrowseState::with_categories(
            "站",
            vec![Category {
                type_id: "1".to_owned(),
                type_name: "电影".to_owned(),
                ..Category::default()
            }],
        );
        assert_eq!(state.selected().unwrap().type_id, "1");
    }
}
