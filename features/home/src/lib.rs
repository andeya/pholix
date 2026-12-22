//! `home` 页面：站点列表与键盘焦点；只依赖 `pholix-ui`、`pholix-core`。

use pholix_core::model::Site;
use pholix_ui::ListCursor;
use rune::tok::type_;
use rune::{El, col, row, text};

/// 首页状态。
#[derive(Debug, Default)]
pub struct HomeState {
    sites: Vec<Site>,
    cursor: ListCursor,
}

impl HomeState {
    #[must_use]
    pub fn new(sites: Vec<Site>) -> Self {
        let cursor = ListCursor::new(sites.len());
        Self { sites, cursor }
    }

    #[must_use]
    pub fn sites(&self) -> &[Site] {
        &self.sites
    }

    #[must_use]
    pub fn cursor(&self) -> ListCursor {
        self.cursor
    }

    pub fn move_down(&mut self) -> bool {
        self.cursor.move_next()
    }

    pub fn move_up(&mut self) -> bool {
        self.cursor.move_prev()
    }

    /// 点击选中；越界返回 `false`。
    pub fn select(&mut self, index: usize) -> bool {
        self.cursor.select(index)
    }

    #[must_use]
    pub fn selected(&self) -> Option<&Site> {
        self.cursor
            .selected()
            .and_then(|index| self.sites.get(index))
    }

    /// 空列表也要有明确提示，不能只渲染标题。
    #[must_use]
    pub fn view(&self, dark: bool, taps: &pholix_ui::Taps, menu: Option<usize>) -> El {
        let t = rune::tok::theme(dark);
        let bar = menu_bar(dark, taps, menu);
        if self.sites.is_empty() {
            return pholix_ui::page(
                "Pholix · 首页",
                dark,
                col().w_full().gap(8.0).child(bar).child(
                    text("未找到点播配置（设置 PHOLIX_CONFIG 指向 config.json）")
                        .key("home-empty")
                        .font(type_::BODY)
                        .color(t.text_secondary),
                ),
            );
        }
        let mut rows = col().w_full().gap(4.0).child(bar);
        for (index, site) in self.sites.iter().enumerate() {
            let label = if site.name.is_empty() {
                &site.key
            } else {
                &site.name
            };
            rows = rows.child(pholix_ui::tap_row(
                label,
                Some(index) == self.cursor.selected(),
                format!("site-{index}"),
                dark,
                taps,
                pholix_ui::Tap::Home(index),
            ));
        }
        pholix_ui::page("Pholix · 首页", dark, rows)
    }
}

/// 首页动作条：方向键聚焦后左右选择，Enter 进入；触屏可直接点。
fn menu_bar(dark: bool, taps: &pholix_ui::Taps, menu: Option<usize>) -> El {
    let t = rune::tok::theme(dark);
    let mut bar = row().w_full().gap(4.0).key("home-menu");
    for (index, label) in ["直播", "历史", "搜索", "收藏", "设置"]
        .into_iter()
        .enumerate()
    {
        let selected = menu == Some(index);
        let fill = if selected { t.indicator } else { t.bg };
        let color = if selected { t.bg } else { t.text_secondary };
        let taps = taps.clone();
        bar = bar.child(
            col()
                .key(format!("home-menu-{index}"))
                .h(32.0)
                .grow(1.0)
                .radius(6.0)
                .fill(fill)
                .center()
                .child(text(label).font(type_::LABEL).color(color))
                .on_press(rune::TxHandler::any(move |tx| {
                    taps.push(pholix_ui::Tap::HomeMenu(index));
                    tx.request_poll();
                })),
        );
    }
    bar
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(key: &str, name: &str) -> Site {
        Site {
            key: key.to_owned(),
            name: name.to_owned(),
            ..Site::default()
        }
    }

    #[test]
    fn cursor_moves_within_sites() {
        let mut state = HomeState::new(vec![site("a", "A"), site("b", "B")]);
        assert_eq!(state.selected().map(|s| s.key.as_str()), Some("a"));
        assert!(state.move_down());
        assert_eq!(state.selected().map(|s| s.key.as_str()), Some("b"));
        assert!(!state.move_down());
        assert!(state.move_up());
        assert_eq!(state.selected().map(|s| s.key.as_str()), Some("a"));
    }

    #[test]
    fn empty_state_has_no_selection() {
        let state = HomeState::new(Vec::new());
        assert!(state.selected().is_none());
        assert!(state.cursor().is_empty());
    }
}
