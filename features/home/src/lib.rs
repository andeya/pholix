//! `home` 页面：站点列表与键盘焦点；只依赖 `pholix-ui`、`pholix-core`。

use pholix_core::model::Site;
use pholix_ui::ListCursor;
use rune::{El, col, row, text};

/// 首页最近观看条目的显示数据；记录读取由宿主完成。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPreview {
    /// 片名。
    pub name: String,
    /// 进度/备注角标（如 `00:30`）。
    pub remark: String,
}

/// 首页状态。
#[derive(Debug, Default)]
pub struct HomeState {
    sites: Vec<Site>,
    cursor: ListCursor,
    notice: Option<String>,
    wall: Option<rune::Image>,
    logo: Option<rune::Image>,
    history: Vec<HistoryPreview>,
    history_covers: Vec<Option<rune::Image>>,
    clock: Option<String>,
    clock_frozen: bool,
    /// 最近一次配置加载失败的原因；空态页把它作为补充说明。
    config_error: Option<String>,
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
            history: Vec::new(),
            history_covers: Vec::new(),
            clock: None,
            clock_frozen: false,
            config_error: None,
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

    /// 最近观看（TV 首页 `home_history` 行）；替换列表时清空旧封面槽。
    pub fn set_history(&mut self, history: Vec<HistoryPreview>) {
        self.history_covers = vec![None; history.len()];
        self.history = history;
    }

    #[must_use]
    pub fn history(&self) -> &[HistoryPreview] {
        &self.history
    }

    /// 收下第 `index` 条历史封面；越界或换批后忽略。
    pub fn set_history_cover(&mut self, index: usize, cover: rune::Image) -> bool {
        let Some(slot) = self.history_covers.get_mut(index) else {
            return false;
        };
        *slot = Some(cover);
        true
    }

    /// 工具栏时钟文本（`HH:MM:SS`）；空串/未设置时不显示。
    pub fn set_clock(&mut self, clock: impl Into<String>) {
        let clock = clock.into();
        self.clock = (!clock.trim().is_empty()).then_some(clock);
    }

    #[must_use]
    pub fn clock(&self) -> Option<&str> {
        self.clock.as_deref()
    }

    /// 取证场景冻结时钟：`poll` 不再用系统时间覆盖（golden 需要确定像素）。
    pub fn freeze_clock(&mut self) {
        self.clock_frozen = true;
        if self.clock.is_none() {
            self.clock = Some("09:20:00".to_owned());
        }
    }

    #[must_use]
    pub fn clock_frozen(&self) -> bool {
        self.clock_frozen
    }

    /// 记录最近一次配置加载失败原因；空串清空。
    pub fn set_config_error(&mut self, error: Option<String>) {
        self.config_error = error.filter(|message| !message.trim().is_empty());
    }

    #[must_use]
    pub fn config_error(&self) -> Option<&str> {
        self.config_error.as_deref()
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
        if !self.history.is_empty() {
            rows = rows
                .child(pholix_ui::section_header(
                    "home-history-title",
                    pholix_ui::t!("home.section_history"),
                    None,
                    theme,
                ))
                .child(history_strip(self, theme));
        }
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
            let hint = self
                .config_error
                .as_deref()
                .unwrap_or(pholix_ui::t!("home.empty_hint"));
            rows = rows.child(pholix_ui::empty_state(
                pholix_ui::EmptyState {
                    key: "home-empty",
                    icon: "∅",
                    title: pholix_ui::t!("home.empty_title"),
                    description: pholix_ui::t!("home.empty"),
                    hint,
                    danger: self.config_error.is_some(),
                },
                vec![
                    pholix_ui::tap_button(
                        pholix_ui::t!("home.empty_action_config"),
                        "home-empty-config".to_owned(),
                        theme,
                        pholix_ui::Tap::OpenConfigUrl,
                    ),
                    pholix_ui::tap_button(
                        pholix_ui::t!("home.empty_action_reload"),
                        "home-empty-reload".to_owned(),
                        theme,
                        pholix_ui::Tap::ReloadConfig,
                    ),
                ],
                theme,
            ));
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
        let clock = self.clock.as_ref().map(|clock| {
            text(clock.clone())
                .key("home-clock")
                .font(pholix_ui::tv::title_style())
                .color(pal.ink)
        });
        pholix_ui::page_with_toolbar(
            theme,
            self.logo.as_ref(),
            pholix_ui::t!("home.title"),
            clock,
            rows.child(help()),
            self.wall.as_ref(),
        )
    }
}

/// 最近观看横条（TV 首页 `HistoryPresenter`）：横向滚动，点击直接续播。
fn history_strip(state: &HomeState, theme: &pholix_ui::Theme) -> El {
    let mut strip = row().key("home-history").w_full().gap(16.0).scroll_x();
    for (index, item) in state.history.iter().enumerate() {
        strip = strip.child(pholix_ui::vod_card(
            pholix_ui::PosterCard {
                title: &item.name,
                remark: Some(&item.remark),
                year: None,
                site: None,
                cover: state.history_covers.get(index).and_then(Option::as_ref),
            },
            false,
            format!("home-history-{index}"),
            theme,
            pholix_ui::Tap::HomeHistory(index),
        ));
    }
    strip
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

    #[test]
    fn empty_state_offers_clickable_config_and_reload_actions() {
        fn view(
            state: &(HomeState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(HomeState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1), None)
        }
        let mut home = HomeState::new(Vec::new());
        home.set_config_error(Some("解析失败".to_owned()));
        assert_eq!(home.config_error(), Some("解析失败"));
        let state = (home, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-empty").is_some());
        assert!(rt.find("home-empty-title").is_some());
        rt.click("home-empty-config");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::OpenConfigUrl]);
        rt.click("home-empty-reload");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::ReloadConfig]);
    }

    #[test]
    fn history_strip_and_clock_render() {
        fn view(
            state: &(HomeState, pholix_ui::Taps),
            _cx: &mut rune::Cx<(HomeState, pholix_ui::Taps)>,
        ) -> El {
            state.0.view(&pholix_ui::Theme::new(true, &state.1), None)
        }
        let mut home = HomeState::new(vec![site("a", "A")]);
        home.freeze_clock();
        home.set_history(vec![HistoryPreview {
            name: "示例影片".to_owned(),
            remark: "00:30".to_owned(),
        }]);
        assert_eq!(home.clock(), Some("09:20:00"));
        assert!(home.clock_frozen());
        let state = (home, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("home-clock").is_some());
        assert!(rt.find("home-history-title").is_some());
        assert!(rt.find("home-history-0").is_some());
        rt.click("home-history-0");
        assert_eq!(rt.state.1.drain(), vec![pholix_ui::Tap::HomeHistory(0)]);
    }

    #[test]
    fn history_covers_follow_the_slot_index() {
        use std::sync::Arc;
        const PNG: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4, 0, 0, 0, 181, 28, 12, 2,
            0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15, 0, 1, 5, 1, 1, 39, 24, 227,
            102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ];
        let mut home = HomeState::new(Vec::new());
        home.set_history(vec![HistoryPreview {
            name: "示例影片".to_owned(),
            remark: "00:30".to_owned(),
        }]);
        let cover = rune::ImageCache::new(Arc::new(|| {})).load(PNG);
        assert!(home.set_history_cover(0, cover));
        assert!(!home.set_history_cover(1, rune::ImageCache::new(Arc::new(|| {})).load(PNG)));
    }
}
