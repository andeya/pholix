//! `browse` 页面：站点分类的列表与键盘焦点。
//!
//! 分类来自站点首页载荷的 `class`；`type_id` 是请求分类内容的参数，
//! `type_name` 只用于显示。

use std::collections::BTreeMap;

use pholix_core::model::{Category, Filter};
use pholix_ui::ListCursor;
use rune::{El, col};

/// 当前分类的筛选条件；`index` 指向已选值。
#[derive(Debug, Clone)]
pub struct SelectedFilter {
    pub filter: Filter,
    pub index: usize,
}

/// 分类浏览状态。
#[derive(Debug, Default)]
pub struct BrowseState {
    site_name: String,
    categories: Vec<Category>,
    cursor: ListCursor,
    filters: Vec<SelectedFilter>,
    filter_cursor: ListCursor,
    on_filters: bool,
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
        let filters = filters_of(categories.first());
        let filter_cursor = ListCursor::new(filters.len());
        Self {
            site_name: site_name.into(),
            categories,
            cursor,
            filters,
            filter_cursor,
            on_filters: false,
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

    /// 分类间移动；在最后一个分类上继续向下进入筛选行。
    pub fn move_down(&mut self) -> bool {
        if self.on_filters {
            return self.filter_cursor.move_next();
        }
        if self.cursor.selected() == Some(self.categories.len().saturating_sub(1))
            && !self.filters.is_empty()
        {
            self.on_filters = true;
            self.filter_cursor = ListCursor::new(self.filters.len());
            return true;
        }
        let moved = self.cursor.move_next();
        if moved {
            self.reload_filters();
        }
        moved
    }

    pub fn move_up(&mut self) -> bool {
        if self.on_filters {
            if self.filter_cursor.move_prev() {
                return true;
            }
            self.on_filters = false;
            return true;
        }
        let moved = self.cursor.move_prev();
        if moved {
            self.reload_filters();
        }
        moved
    }

    /// 左右切换当前筛选项的取值。
    pub fn move_value(&mut self, forward: bool) -> bool {
        if !self.on_filters {
            return false;
        }
        let Some(index) = self.filter_cursor.selected() else {
            return false;
        };
        let Some(selected) = self.filters.get_mut(index) else {
            return false;
        };
        let len = selected.filter.value.len();
        if len == 0 {
            return false;
        }
        let next = if forward {
            (selected.index + 1) % len
        } else {
            (selected.index + len - 1) % len
        };
        if next == selected.index {
            return false;
        }
        selected.index = next;
        true
    }

    /// 当前分类与筛选项，构造 `extend`；空值不发送。
    #[must_use]
    pub fn extend(&self) -> BTreeMap<String, String> {
        self.filters
            .iter()
            .filter_map(|selected| {
                let value = selected.filter.value.get(selected.index)?;
                (!value.v.is_empty() && !selected.filter.key.is_empty())
                    .then(|| (selected.filter.key.clone(), value.v.clone()))
            })
            .collect()
    }

    fn reload_filters(&mut self) {
        self.filters = filters_of(self.selected());
        self.filter_cursor = ListCursor::new(self.filters.len());
        self.on_filters = false;
    }

    /// 当前焦点行的元素键（筛选行或分类行）。
    #[must_use]
    pub fn selection_key(&self) -> Option<String> {
        if self.on_filters {
            return self
                .filter_cursor
                .selected()
                .map(|index| format!("filter-{index}"));
        }
        self.cursor
            .selected()
            .map(|index| format!("category-{index}"))
    }

    pub fn selected(&self) -> Option<&Category> {
        self.cursor
            .selected()
            .and_then(|index| self.categories.get(index))
    }

    #[must_use]
    /// 点击分类：选中并离开筛选行。
    pub fn select(&mut self, index: usize) -> bool {
        if !self.cursor.select(index) {
            return false;
        }
        self.on_filters = false;
        true
    }

    /// 点击筛选行：选中该行并切到下一个取值。
    pub fn cycle_filter(&mut self, index: usize) -> bool {
        if !self.filter_cursor.select(index) {
            return false;
        }
        self.on_filters = true;
        self.move_value(true)
    }

    /// 页面标题：单站点时带站点名；多站点由宿主在正文顶部放片源切换条，标题保持「分类」。
    #[must_use]
    pub fn title(&self) -> String {
        if self.site_name.is_empty() {
            pholix_ui::t!("browse.title").to_owned()
        } else {
            pholix_ui::tf!("browse.title_site", ("site", &self.site_name))
        }
    }

    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        let title = self.title();
        pholix_ui::page(&title, theme, self.body(theme))
    }

    /// 页面正文：分类网格与筛选行；宿主可在其上拼接片源切换条。
    #[must_use]
    pub fn body(&self, theme: &pholix_ui::Theme) -> El {
        if self.categories.is_empty() {
            return pholix_ui::empty_state(
                pholix_ui::EmptyState {
                    key: "browse-empty",
                    icon: "▦",
                    title: pholix_ui::t!("browse.empty_title"),
                    description: pholix_ui::t!("browse.empty_desc"),
                    hint: pholix_ui::t!("browse.empty"),
                    danger: false,
                },
                Vec::new(),
                theme,
            );
        }
        let mut rows = col().w_full().gap(12.0);
        let category_chips = self
            .categories
            .iter()
            .enumerate()
            .map(|(index, category)| {
                let label = if category.type_name.is_empty() {
                    &category.type_id
                } else {
                    &category.type_name
                };
                pholix_ui::tap_chip(
                    label,
                    Some(index) == self.cursor.selected(),
                    format!("category-{index}"),
                    theme,
                    pholix_ui::Tap::Category(index),
                )
            })
            .collect();
        rows = rows.child(pholix_ui::grid_of(category_chips, 4, 8.0));
        if !self.filters.is_empty() {
            let filter_chips = self
                .filters
                .iter()
                .enumerate()
                .map(|(index, selected)| {
                    let value = selected
                        .filter
                        .value
                        .get(selected.index)
                        .map_or("", |value| value.n.as_str());
                    let label = format!("{}  ·  {}", selected.filter.name, value);
                    pholix_ui::tap_chip(
                        &label,
                        self.on_filters && Some(index) == self.filter_cursor.selected(),
                        format!("filter-{index}"),
                        theme,
                        pholix_ui::Tap::Filter(self.cursor.selected().unwrap_or(0), index),
                    )
                })
                .collect();
            rows = rows.child(pholix_ui::grid_of(filter_chips, 3, 8.0));
        }
        rows
    }
}

/// 分类的筛选条件；`init` 命中某个值时作为初始选项。
fn filters_of(category: Option<&Category>) -> Vec<SelectedFilter> {
    category
        .into_iter()
        .flat_map(|category| &category.filters)
        .filter(|filter| !filter.value.is_empty())
        .map(|filter| {
            let index = filter
                .value
                .iter()
                .position(|value| !filter.init.is_empty() && value.v == filter.init)
                .unwrap_or(0);
            SelectedFilter {
                filter: filter.clone(),
                index,
            }
        })
        .collect()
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
    fn filters_move_values_and_build_extend() {
        let category = Category {
            type_id: "1".to_owned(),
            type_name: "电影".to_owned(),
            filters: vec![Filter {
                key: "area".to_owned(),
                name: "地区".to_owned(),
                init: "大陆".to_owned(),
                value: vec![
                    pholix_core::model::FilterValue {
                        n: "全部".to_owned(),
                        v: String::new(),
                    },
                    pholix_core::model::FilterValue {
                        n: "大陆".to_owned(),
                        v: "大陆".to_owned(),
                    },
                ],
            }],
            ..Category::default()
        };
        let mut state = BrowseState::with_categories("站", vec![category]);
        assert!(state.move_down(), "唯一分类再向下应进入筛选");
        assert_eq!(state.extend()["area"], "大陆");
        assert!(state.move_value(true), "循环到“全部”");
        assert!(state.extend().is_empty());
        assert!(state.move_up());
        assert!(state.move_down(), "回到唯一分类后仍可再进筛选");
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
