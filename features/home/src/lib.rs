//! `home` 页面：站点列表与键盘焦点；只依赖 `pholix-ui`、`pholix-core`。

use pholix_core::model::Site;
use pholix_ui::ListCursor;
use rune::tok::type_;
use rune::{El, col, el, row, text};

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
    pub fn view(&self, dark: bool, taps: &pholix_ui::Taps, menu: Option<usize>) -> El {
        let theme = pholix_ui::Theme::new(dark, taps);
        let bar = menu_bar(&theme, menu);
        let help = || {
            text(pholix_ui::t!("home.help"))
                .key("home-help")
                .w_full()
                .font(type_::LABEL)
                .color(theme.kit().c.text_muted)
                .wrap()
        };
        if self.sites.is_empty() {
            return pholix_ui::page_with_background(
                pholix_ui::t!("home.title"),
                &theme,
                col()
                    .w_full()
                    .gap(12.0)
                    .child(bar)
                    .child(
                        text(pholix_ui::t!("home.empty"))
                            .key("home-empty")
                            .w_full()
                            .wrap()
                            .font(type_::BODY)
                            .color(theme.kit().c.text_muted),
                    )
                    .child(help()),
                self.wall.as_ref(),
            );
        }
        let mut rows = col().w_full().gap(16.0).child(bar);
        if let Some(logo) = &self.logo {
            rows = rows.child(
                el().key("home-logo")
                    .w(56.0)
                    .h(56.0)
                    .radius(28.0)
                    .pixels_fit(logo.pixels(), rune::SurfaceFit::Fill),
            );
        }
        if let Some(notice) = &self.notice {
            rows = rows.child(
                text(notice.clone())
                    .key("home-notice")
                    .w_full()
                    .wrap()
                    .font(type_::LABEL)
                    .color(theme.kit().c.text_muted),
            );
        }
        let columns = pholix_ui::responsive::current_columns();
        let cards = self
            .sites
            .iter()
            .enumerate()
            .map(|(index, site)| {
                let label = if site.name.is_empty() {
                    site.key.clone()
                } else {
                    site.name.clone()
                };
                pholix_ui::poster_card(
                    &label,
                    None,
                    None,
                    Some(index) == self.cursor.selected(),
                    format!("site-{index}"),
                    &theme,
                    pholix_ui::Tap::Home(index),
                )
            })
            .collect();
        rows = rows.child(pholix_ui::poster_grid(cards, columns));
        pholix_ui::page_with_background(
            pholix_ui::t!("home.title"),
            &theme,
            rows.child(help()),
            self.wall.as_ref(),
        )
    }
}

/// 首页动作条：五项固定入口，横向排列，触屏可直接点。
fn menu_bar(theme: &pholix_ui::Theme, menu: Option<usize>) -> El {
    let k = theme.kit();
    // 窄屏下每个入口等分一行宽度，避免横向溢出。
    let compact = pholix_ui::responsive::current().uses_bottom_nav();
    let mut bar = row().w_full().gap(8.0).key("home-menu");
    for (index, label) in [
        pholix_ui::t!("home.menu_live"),
        pholix_ui::t!("home.menu_history"),
        pholix_ui::t!("home.menu_search"),
        pholix_ui::t!("home.menu_favorites"),
        pholix_ui::t!("home.menu_settings"),
    ]
    .into_iter()
    .enumerate()
    {
        let selected = menu == Some(index);
        bar = bar.child(
            el().key(format!("home-menu-{index}"))
                .h(36.0)
                .px(if compact { 4.0 } else { 16.0 })
                .grow(1.0)
                .shrink()
                .radius(18.0)
                .fill(if selected { k.c.bg_accent } else { k.c.bg_base })
                .center()
                .child(
                    text(label.to_owned())
                        .font(type_::LABEL)
                        .color(if selected {
                            k.c.submit_fg
                        } else {
                            k.c.text_base
                        }),
                )
                .on_press(theme.press(pholix_ui::Tap::HomeMenu(index))),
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
