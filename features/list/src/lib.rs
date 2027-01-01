//! `list` 页面：分类下的影片列表。

use pholix_core::model::{Site, Vod};
use pholix_ui::ListCursor;
use rune::{El, Tx, col, el, row, text};

/// 列表条目的来源：主来源站点 + 同名合并后的全部来源（供详情页聚合线路）。
#[derive(Debug, Clone)]
pub struct ListOrigin {
    /// 主来源站点：当前展示数据与默认详情请求用它。
    pub site: Site,
    /// 同一作品的全部来源（按站点去重，至少包含主来源）。
    pub refs: Vec<pholix_core::work::SourceRef>,
}

impl ListOrigin {
    #[must_use]
    pub fn new(site: Site, vod_id: impl Into<String>) -> Self {
        let vod_id = vod_id.into();
        Self {
            site: site.clone(),
            refs: vec![pholix_core::work::SourceRef { site, vod_id }],
        }
    }

    /// 同名合并后的片源数。
    #[must_use]
    pub fn sources(&self) -> usize {
        self.refs.len().max(1)
    }

    fn add_ref(&mut self, site: &Site, vod_id: &str) {
        if vod_id.trim().is_empty()
            || self
                .refs
                .iter()
                .any(|existing| existing.site.key == site.key)
        {
            return;
        }
        self.refs.push(pholix_core::work::SourceRef {
            site: site.clone(),
            vod_id: vod_id.to_owned(),
        });
    }
}

/// 列表状态；`title` 用于从分类返回时保持上下文。
#[derive(Debug, Default)]
pub struct ListState {
    title: String,
    items: Vec<Vod>,
    origins: Vec<Option<ListOrigin>>,
    cursor: ListCursor,
    covers: Vec<Option<rune::Image>>,
    page: u32,
    pages: i64,
    /// 聚合列表的「还有更多」由聚合器决定，不再看页数。
    more: Option<bool>,
    /// 已收藏作品的作品键（`work_key`）；卡片左上角五角星按它显示实心/空心。
    favorites: std::collections::HashSet<String>,
}

impl ListState {
    #[must_use]
    pub fn new(title: impl Into<String>, items: Vec<Vod>) -> Self {
        let origins = vec![None; items.len()];
        let cursor = ListCursor::new(items.len());
        let covers = vec![None; items.len()];
        Self {
            title: title.into(),
            items,
            origins,
            cursor,
            covers,
            page: 1,
            pages: 0,
            more: None,
            favorites: std::collections::HashSet::new(),
        }
    }

    /// 带来源的列表：分类聚合结果每条都记着来自哪个站点、合并了几个片源。
    #[must_use]
    pub fn new_sourced(title: impl Into<String>, items: Vec<(Vod, ListOrigin)>) -> Self {
        let (items, origins): (Vec<Vod>, Vec<Option<ListOrigin>>) = items
            .into_iter()
            .map(|(vod, origin)| (vod, Some(origin)))
            .unzip();
        let cursor = ListCursor::new(items.len());
        let covers = vec![None; items.len()];
        Self {
            title: title.into(),
            items,
            origins,
            cursor,
            covers,
            page: 1,
            pages: 0,
            more: None,
            favorites: std::collections::HashSet::new(),
        }
    }

    /// 更新已收藏作品键（宿主在打开列表或收藏变化后同步）。
    pub fn set_favorites(&mut self, keys: impl IntoIterator<Item = String>) {
        self.favorites = keys.into_iter().collect();
    }

    #[must_use]
    pub fn items(&self) -> &[Vod] {
        &self.items
    }

    /// 第 `index` 条影片的来源；普通单站列表为 `None`。
    #[must_use]
    pub fn origin(&self, index: usize) -> Option<&ListOrigin> {
        self.origins.get(index).and_then(Option::as_ref)
    }

    /// 当前选中影片的来源。
    #[must_use]
    pub fn selected_origin(&self) -> Option<&ListOrigin> {
        self.cursor.selected().and_then(|index| self.origin(index))
    }

    /// 追加下一页并保留光标位置。
    pub fn append(&mut self, items: Vec<Vod>) {
        self.items.extend(items);
        self.origins.resize(self.items.len(), None);
        self.covers.resize(self.items.len(), None);
        self.cursor.reset(self.items.len());
    }

    /// 追加带来源的一页并保留光标位置。
    pub fn append_sourced(&mut self, items: Vec<(Vod, ListOrigin)>) {
        self.origins.resize(self.items.len(), None);
        for (vod, origin) in items {
            self.items.push(vod);
            self.origins.push(Some(origin));
        }
        self.covers.resize(self.items.len(), None);
        self.cursor.reset(self.items.len());
    }

    /// 同名影片在另一个站点再次命中：片源数加一，补齐缺失字段；
    /// 对方数据更全时换成对方当主条目，来源站点同步换成对方站点。
    pub fn merge_source(&mut self, index: usize, other: &Vod, other_site: &Site) -> bool {
        let (items, origins) = (&mut self.items, &mut self.origins);
        let (Some(item), Some(Some(origin))) = (items.get_mut(index), origins.get_mut(index))
        else {
            return false;
        };
        origin.add_ref(other_site, &other.vod_id);
        if pholix_core::work::merge_vod(item, other) {
            origin.site = other_site.clone();
        }
        true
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

    /// 聚合列表显式设置「还有更多」；单站列表仍按页数推断。
    pub fn set_has_more(&mut self, more: bool) {
        self.more = Some(more);
    }

    /// 是否还有下一页；未知总页数时一直认为有。
    #[must_use]
    pub fn has_more(&self) -> bool {
        self.more
            .unwrap_or(self.pages <= 0 || i64::from(self.page) < self.pages)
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

    /// 列表内容区（海报网格 + 自动加载哨兵 / 空态），不含页头；首页分类标签直接内嵌它。
    #[must_use]
    pub fn body(&self, theme: &pholix_ui::Theme) -> El {
        self.body_inner::<()>(theme, false, None)
    }

    /// 带自动加载回调的列表内容区：底部哨兵接近视口时回调 `on_more`。
    ///
    /// `loading` 为真时哨兵位置显示加载中占位；宿主自行防重入并决定是否发起下一页请求。
    #[must_use]
    pub fn body_with_more<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        loading: bool,
        on_more: impl Fn(&mut S, &mut Tx) + 'static,
    ) -> El {
        self.body_inner(theme, loading, Some(Box::new(on_more)))
    }

    fn body_inner<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        loading: bool,
        on_more: Option<MoreLoader<S>>,
    ) -> El {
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
                // 用户眼里是「几个来源」：单源不标角标，同名合并后标片源数。
                let source_label = self
                    .origin(index)
                    .filter(|origin| origin.sources() > 1)
                    .map(|origin| pholix_ui::tf!("list.sources", ("count", &origin.sources())));
                let favorite = self.favorites.contains(&pholix_core::browse::work_key(vod));
                pholix_ui::vod_card(
                    pholix_ui::PosterCard {
                        title: &name,
                        remark: Some(&vod.vod_remarks),
                        year: Some(&vod.vod_year),
                        site: source_label.as_deref(),
                        time: None,
                        cover: self.covers.get(index).and_then(Option::as_ref),
                        delete: None,
                        favorite: Some(favorite),
                        favorite_tap: Some(pholix_ui::Tap::CardFavorite(index)),
                        long_press: Some(pholix_ui::Tap::GlobalSearch(index)),
                        play_tap: Some(pholix_ui::Tap::CardPlay(index)),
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
            let footer = if loading {
                let pal = theme.tv();
                row()
                    .key("list-more")
                    .w_full()
                    .justify_center()
                    .items_center()
                    .gap(10.0)
                    .py(8.0)
                    .child(pholix_ui::loading_indicator(theme))
                    .child(
                        text(pholix_ui::t!("app.loading").to_owned())
                            .key("list-more-text")
                            .font(pholix_ui::tv::label_style())
                            .color(pal.ink_muted),
                    )
            } else {
                // 零高哨兵：只占滚动内容底部的位置，接近视口（含前瞻边距）时触发加载。
                el().key("list-more").w_full().h(0.0)
            };
            let footer = match on_more {
                Some(on_more) => footer.on_intersection(
                    rune::IntersectionSpec::new()
                        .root("page-scroll")
                        .root_margin([0.0, 0.0, MORE_LOOKAHEAD, 0.0]),
                    move |state: &mut S, entry: rune::IntersectionEntry, tx: &mut Tx| {
                        if entry.is_intersecting {
                            on_more(state, tx);
                        } else {
                            tx.live_only();
                        }
                    },
                ),
                None => footer,
            };
            body = body.child(footer);
            // 内容不足一屏时哨兵永远不会进入视口，显式按钮保证「还有下一页」始终可达。
            if !loading {
                body = body.child(col().w_full().items_center().pt(4.0).child(
                    pholix_ui::tap_button(
                        pholix_ui::t!("app.load_more"),
                        "list-more-button".to_owned(),
                        theme,
                        pholix_ui::Tap::ListMore,
                    ),
                ));
            }
        }
        body
    }

    pub fn view(&self, theme: &pholix_ui::Theme) -> El {
        pholix_ui::page(&self.view_title(), theme, self.body(theme))
    }

    /// 列表页（带自动加载回调）：底部哨兵接近视口时回调宿主加载下一页。
    #[must_use]
    pub fn view_with_more<S: 'static>(
        &self,
        theme: &pholix_ui::Theme,
        loading: bool,
        on_more: impl Fn(&mut S, &mut Tx) + 'static,
    ) -> El {
        pholix_ui::page(
            &self.view_title(),
            theme,
            self.body_with_more(theme, loading, on_more),
        )
    }

    fn view_title(&self) -> String {
        let mut title = if self.title.is_empty() {
            pholix_ui::t!("list.title").to_owned()
        } else {
            self.title.clone()
        };
        if self.pages > 0 {
            title = format!("{title} · {}/{}", self.page, self.pages);
        }
        title
    }
}

/// 自动加载哨兵的前瞻距离：距列表底部还有这么多点时就开始拉下一页。
const MORE_LOOKAHEAD: f32 = 160.0;

/// 自动加载回调：哨兵进入视口时由宿主发起下一页请求。
type MoreLoader<S> = Box<dyn Fn(&mut S, &mut Tx) + 'static>;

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
    fn scrolling_near_the_end_auto_loads_the_next_page() {
        type State = (ListState, usize, pholix_ui::Taps);
        fn view(state: &State, _cx: &mut rune::Cx<State>) -> El {
            let theme = pholix_ui::Theme::new(true, &state.2);
            state
                .0
                .view_with_more(&theme, false, |state: &mut State, _tx| {
                    state.1 += 1;
                })
        }
        let items = (0..36).map(|index| vod(&format!("V{index}"))).collect();
        let mut list = ListState::new("电影", items);
        list.set_pages(1, 2);
        let state = (list, 0, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert_eq!(rt.state.1, 0, "首屏离底部还远，不应触发加载");
        assert!(rt.find("list-more").is_some(), "未到末页时底部保留哨兵");
        assert!(
            rt.find("list-more-button").is_some(),
            "还有下一页时底部给显式按钮，内容不足一屏也能取"
        );
        rt.update(|_state: &mut State, tx: &mut Tx| {
            tx.scroll_to_y("page-scroll", 100000.0);
        });
        rt.frame(0.1);
        rt.frame(0.15);
        assert!(rt.state.1 >= 1, "滚到底部应自动触发加载下一页");
        let mut last = ListState::new("电影", vec![vod("A")]);
        last.set_pages(2, 2);
        let last_state = (last, 0, pholix_ui::Taps::new());
        let mut rt =
            rune::Runtime::new(last_state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("list-more").is_none(), "最后一页不再保留加载哨兵");
    }

    #[test]
    fn loading_footer_shows_spinner_while_more_is_in_flight() {
        type State = (ListState, pholix_ui::Taps);
        fn view(state: &State, _cx: &mut rune::Cx<State>) -> El {
            let theme = pholix_ui::Theme::new(true, &state.1);
            state
                .0
                .body_with_more(&theme, true, |_state: &mut State, _tx| {})
        }
        let mut list = ListState::new("电影", vec![vod("A")]);
        list.set_pages(1, 2);
        let state = (list, pholix_ui::Taps::new());
        let mut rt = rune::Runtime::new(state, view, (960.0, 600.0), rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("list-more").is_some());
        assert!(rt.find("list-more-text").is_some(), "加载中显示占位文案");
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

    fn site(key: &str) -> Site {
        Site {
            key: key.to_owned(),
            name: key.to_owned(),
            ..Site::default()
        }
    }

    fn origin(key: &str, sources: usize) -> ListOrigin {
        let mut origin = ListOrigin::new(site(key), format!("{key}-0"));
        for index in 1..sources {
            origin.add_ref(&site(&format!("{key}-{index}")), &format!("{key}-{index}"));
        }
        origin
    }

    #[test]
    fn sourced_items_merge_duplicates_and_badge_multiple_sources() {
        let mut state = ListState::new_sourced(
            "电影",
            vec![(vod("A"), origin("a", 1)), (vod("B"), origin("a", 1))],
        );
        assert_eq!(state.origin(0).unwrap().site.key, "a");
        assert!(state.merge_source(
            0,
            &Vod {
                vod_remarks: "HD".to_owned(),
                vod_year: "2026".to_owned(),
                ..vod("A")
            },
            &site("b"),
        ));
        assert!(!state.merge_source(5, &vod("X"), &site("b")), "越界不合并");
        assert_eq!(state.origin(0).unwrap().sources(), 2);
        assert_eq!(state.items()[0].vod_remarks, "HD");
        let refs: Vec<&str> = state
            .origin(0)
            .unwrap()
            .refs
            .iter()
            .map(|source| source.site.key.as_str())
            .collect();
        assert_eq!(refs, ["a", "b"], "全部来源都记下来供详情页聚合线路");
        assert_eq!(
            state.origin(0).unwrap().site.key,
            "b",
            "数据更全的来源成为主条目，站点同步切换"
        );
        state.append_sourced(vec![(vod("C"), origin("b", 3))]);
        assert_eq!(state.items().len(), 3);
        assert_eq!(state.origin(2).unwrap().site.key, "b");
        assert_eq!(state.selected_origin().unwrap().site.key, "b");
        let mut rt = rune::Runtime::new(
            state,
            |state: &ListState, _cx: &mut rune::Cx<ListState>| {
                state.view(&pholix_ui::Theme::new(true, &pholix_ui::Taps::new()))
            },
            (960.0, 600.0),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(rt.find("vod-0-site").is_some(), "两个片源才标来源角标");
        assert!(rt.find("vod-1-site").is_none(), "单源不标");
        assert!(rt.find("vod-2-site").is_some());
    }

    #[test]
    fn explicit_has_more_overrides_page_count() {
        let mut state = ListState::new_sourced("电影", vec![(vod("A"), origin("a", 1))]);
        state.set_pages(1, 1);
        assert!(!state.has_more());
        state.set_has_more(true);
        assert!(state.has_more(), "聚合列表由聚合器决定还有没有下一页");
        state.set_has_more(false);
        assert!(!state.has_more());
    }
}
