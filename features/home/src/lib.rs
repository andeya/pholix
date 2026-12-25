//! `home` 页面：站点列表与键盘焦点；只依赖 `pholix-ui`、`pholix-core`。

use pholix_core::model::Site;
use pholix_ui::ListCursor;
use rune::{El, col, text};

/// 首页状态。
#[derive(Debug, Default)]
pub struct HomeState {
    sites: Vec<Site>,
    cursor: ListCursor,
    notice: Option<String>,
    wall: Option<rune::Image>,
    logo: Option<rune::Image>,
}

impl HomeState {
    #[must_use]
    pub fn new(sites: Vec<Site>) -> Self {
        // TV 首页同样跳过 `hide == 1` 的站点（`SiteAdapter`）。
        let sites: Vec<Site> = sites
            .into_iter()
            .filter(|site| site.hide != Some(1))
            .collect();
        let cursor = ListCursor::new(sites.len());
        Self {
            sites,
            cursor,
            notice: None,
            wall: None,
            logo: None,
        }
    }

    #[must_use]
    pub fn sites(&self) -> &[Site] {
        &self.sites
    }

    #[must_use]
    pub fn cursor(&self) -> ListCursor {
        self.cursor
    }

    /// 配置里的 `notice`；空串视为没有公告。
    pub fn set_notice(&mut self, notice: &str) {
        self.notice = (!notice.trim().is_empty()).then(|| notice.to_owned());
    }

    #[must_use]
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// 配置 `wallpaper` 解码后的背景；重复设置会替换旧图。
    pub fn set_wall(&mut self, wall: rune::Image) {
        self.wall = Some(wall);
    }

    /// 配置 `logo` 解码后的圆角标志。
    pub fn set_logo(&mut self, logo: rune::Image) {
        self.logo = Some(logo);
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
    pub fn view(&self, theme: &pholix_ui::Theme, menu: Option<usize>) -> El {
        let pal = theme.tv();
        let help = || {
            text(pholix_ui::t!("home.help"))
                .key("home-help")
                .w_full()
                .font(pholix_ui::tv::label_style())
                .color(pal.ink_muted)
                .wrap()
        };
        let mut rows = col().w_full().gap(16.0).child(menu_bar(theme, menu));
        if let Some(notice) = &self.notice {
            rows = rows.child(
                text(notice.clone())
                    .key("home-notice")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::label_style())
                    .color(pal.ink_muted),
            );
        }
        if self.sites.is_empty() {
            rows = rows.child(
                text(pholix_ui::t!("home.empty"))
                    .key("home-empty")
                    .w_full()
                    .wrap()
                    .font(pholix_ui::tv::body_style())
                    .color(pal.ink_muted),
            );
        } else {
            rows = rows
                .child(pholix_ui::section_header(
                    "home-sites-title",
                    pholix_ui::t!("home.section_sites"),
                    None,
                    theme,
                ))
                .child(site_grid(self, theme));
        }
        pholix_ui::page_with_toolbar(
            theme,
            self.logo.as_ref(),
            pholix_ui::t!("home.title"),
            None,
            rows.child(help()),
            self.wall.as_ref(),
        )
    }
}

/// 站点卡网格：首页把配置里的站点排成 TV 海报墙。
fn site_grid(state: &HomeState, theme: &pholix_ui::Theme) -> El {
    let columns = pholix_ui::responsive::current_columns();
    let cards = state
        .sites
        .iter()
        .enumerate()
        .map(|(index, site)| {
            let label = if site.name.is_empty() {
                site.key.clone()
            } else {
                site.name.clone()
            };
            let key = format!("site-{index}");
            pholix_ui::vod_card(
                pholix_ui::PosterCard {
                    title: &label,
                    remark: None,
                    year: None,
                    site: None,
                    cover: None,
                },
                Some(index) == state.cursor.selected(),
                key,
                theme,
                pholix_ui::Tap::Home(index),
            )
        })
        .collect();
    pholix_ui::poster_grid(cards, columns)
}

/// TV 首页功能入口：100×100 方块，宽屏一行五个，手机竖屏三列。
fn menu_bar(theme: &pholix_ui::Theme, menu: Option<usize>) -> El {
    let compact = pholix_ui::responsive::current().uses_bottom_nav();
    let tiles = [
        pholix_ui::t!("home.menu_live"),
        pholix_ui::t!("home.menu_history"),
        pholix_ui::t!("home.menu_search"),
        pholix_ui::t!("home.menu_favorites"),
        pholix_ui::t!("home.menu_settings"),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, label)| {
        pholix_ui::function_tile(
            label,
            menu == Some(index),
            format!("home-menu-{index}"),
            theme,
            pholix_ui::Tap::HomeMenu(index),
        )
    })
    .collect();
    col().key("home-menu").w_full().child(pholix_ui::grid_of(
        tiles,
        if compact { 3 } else { 5 },
        8.0,
    ))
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
    fn notice_is_kept_only_when_it_has_text() {
        let mut state = HomeState::new(vec![site("a", "A")]);
        state.set_notice("  ");
        assert_eq!(state.notice(), None);
        state.set_notice("维护通知");
        assert_eq!(state.notice(), Some("维护通知"));
    }

    #[test]
    fn hidden_sites_stay_out_of_the_list() {
        let mut hidden = site("b", "隐藏");
        hidden.hide = Some(1);
        let state = HomeState::new(vec![site("a", "A"), hidden, site("c", "C")]);
        assert_eq!(
            state
                .sites()
                .iter()
                .map(|s| s.key.as_str())
                .collect::<Vec<_>>(),
            ["a", "c"]
        );
        assert_eq!(state.cursor().len(), 2);
    }

    #[test]
    fn empty_state_has_no_selection() {
        let state = HomeState::new(Vec::new());
        assert!(state.selected().is_none());
        assert!(state.cursor().is_empty());
    }
}
